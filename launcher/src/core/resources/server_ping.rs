use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::Semaphore;

const DEFAULT_MC_PORT: u16 = 25565;
const PING_TIMEOUT: Duration = Duration::from_millis(3500);
const SRV_TIMEOUT: Duration = Duration::from_millis(1200);
const CACHE_TTL: Duration = Duration::from_secs(30);
const MAX_CONCURRENT_PINGS: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerPingStatus {
    Online {
        online: u32,
        max: u32,
        favicon_png: Option<Vec<u8>>,
    },
    Unavailable,
}

struct CachedPing {
    status: ServerPingStatus,
    fetched_at: Instant,
}

fn ping_cache() -> &'static Mutex<HashMap<String, CachedPing>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedPing>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn ping_semaphore() -> &'static Arc<Semaphore> {
    static SEM: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SEM.get_or_init(|| Arc::new(Semaphore::new(MAX_CONCURRENT_PINGS)))
}

/// Parses a Minecraft server address (`host`, `host:port`, `[ipv6]:port`) into `(host, port, explicit_port)`.
pub fn parse_server_address(raw: &str) -> Option<(String, u16, bool)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        if host.is_empty() {
            return None;
        }
        if let Some(port_str) = after.strip_prefix(':') {
            let port = port_str.parse::<u16>().ok()?;
            return Some((host.to_string(), port, true));
        }
        return Some((host.to_string(), DEFAULT_MC_PORT, false));
    }
    if let Some((host, port_str)) = trimmed.rsplit_once(':') {
        if !host.contains(':') {
            if let Ok(port) = port_str.parse::<u16>() {
                if !host.is_empty() {
                    return Some((host.to_string(), port, true));
                }
            }
        }
    }
    Some((trimmed.to_string(), DEFAULT_MC_PORT, false))
}

fn encode_varint(mut value: i32, out: &mut Vec<u8>) {
    let mut u = value as u32;
    loop {
        if (u & !0x7F) == 0 {
            out.push(u as u8);
            return;
        }
        out.push(((u & 0x7F) | 0x80) as u8);
        u >>= 7;
        value = u as i32;
        let _ = value;
    }
}

async fn read_varint<R: AsyncReadExt + Unpin>(reader: &mut R) -> std::io::Result<i32> {
    let mut num_read = 0u32;
    let mut result = 0i32;
    loop {
        let mut buf = [0u8; 1];
        reader.read_exact(&mut buf).await?;
        let read = buf[0];
        let value = (read & 0x7F) as i32;
        result |= value << (7 * num_read);
        num_read += 1;
        if num_read > 5 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "VarInt too big",
            ));
        }
        if (read & 0x80) == 0 {
            break;
        }
    }
    Ok(result)
}

fn system_dns_servers() -> Vec<SocketAddr> {
    let mut servers = Vec::new();
    #[cfg(unix)]
    if let Ok(content) = std::fs::read_to_string("/etc/resolv.conf") {
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("nameserver") {
                if let Ok(ip) = rest.trim().parse::<std::net::IpAddr>() {
                    servers.push(SocketAddr::new(ip, 53));
                }
            }
        }
    }
    if servers.is_empty() {
        if let Ok(addr) = "1.1.1.1:53".parse() {
            servers.push(addr);
        }
        if let Ok(addr) = "8.8.8.8:53".parse() {
            servers.push(addr);
        }
    }
    servers
}

fn build_dns_srv_query(qname: &str, tx_id: u16) -> Option<Vec<u8>> {
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&tx_id.to_be_bytes());
    pkt.extend_from_slice(&0x0100u16.to_be_bytes()); // standard query, recursion desired
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT = 1
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT
    pkt.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT

    for label in qname.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0); // root label
    pkt.extend_from_slice(&33u16.to_be_bytes()); // QTYPE = SRV (33)
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QCLASS = IN (1)
    Some(pkt)
}

fn read_dns_name(buf: &[u8], mut offset: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut jumped = false;
    let mut end_offset = offset;
    let mut depth = 0;

    while offset < buf.len() && depth < 32 {
        let len = buf[offset];
        if len == 0 {
            if !jumped {
                end_offset = offset + 1;
            }
            return Some((labels.join("."), end_offset));
        }
        if (len & 0xC0) == 0xC0 {
            if offset + 1 >= buf.len() {
                return None;
            }
            let ptr = (((len & 0x3F) as usize) << 8) | (buf[offset + 1] as usize);
            if !jumped {
                end_offset = offset + 2;
                jumped = true;
            }
            offset = ptr;
            depth += 1;
        } else {
            let l = len as usize;
            if offset + 1 + l > buf.len() {
                return None;
            }
            let part = std::str::from_utf8(&buf[offset + 1..offset + 1 + l]).ok()?;
            labels.push(part.to_string());
            offset += 1 + l;
        }
    }
    None
}

fn parse_dns_srv_response(buf: &[u8], expected_tx: u16) -> Option<(String, u16)> {
    if buf.len() < 12 {
        return None;
    }
    let tx = u16::from_be_bytes([buf[0], buf[1]]);
    if tx != expected_tx {
        return None;
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]);
    let ancount = u16::from_be_bytes([buf[6], buf[7]]);
    if ancount == 0 {
        return None;
    }

    let mut offset = 12;
    for _ in 0..qdcount {
        let (_, next) = read_dns_name(buf, offset)?;
        offset = next + 4; // QTYPE + QCLASS
        if offset > buf.len() {
            return None;
        }
    }

    let mut best: Option<(u16, String, u16)> = None;
    for _ in 0..ancount {
        let (_, next) = read_dns_name(buf, offset)?;
        if next + 10 > buf.len() {
            break;
        }
        let rtype = u16::from_be_bytes([buf[next], buf[next + 1]]);
        let rdlength = u16::from_be_bytes([buf[next + 8], buf[next + 9]]) as usize;
        let rdata_start = next + 10;
        let rdata_end = rdata_start + rdlength;
        if rdata_end > buf.len() {
            break;
        }
        if rtype == 33 && rdlength >= 7 {
            let priority = u16::from_be_bytes([buf[rdata_start], buf[rdata_start + 1]]);
            let port = u16::from_be_bytes([buf[rdata_start + 4], buf[rdata_start + 5]]);
            if let Some((target, _)) = read_dns_name(buf, rdata_start + 6) {
                if !target.is_empty()
                    && port > 0
                    && best.as_ref().map(|(p, _, _)| priority < *p).unwrap_or(true)
                {
                    best = Some((priority, target, port));
                }
            }
        }
        offset = rdata_end;
    }

    best.map(|(_, host, port)| (host, port))
}

async fn lookup_minecraft_srv(host: &str) -> Option<(String, u16)> {
    // Skip SRV for raw IP addresses or localhost
    if host.parse::<std::net::IpAddr>().is_ok() || host.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let qname = format!("_minecraft._tcp.{host}");
    let tx_id: u16 = 0x4352; // "CR"
    let query = build_dns_srv_query(&qname, tx_id)?;

    for dns in system_dns_servers().into_iter().take(2) {
        let bind_addr = if dns.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
        let Ok(sock) = UdpSocket::bind(bind_addr).await else {
            continue;
        };
        if tokio::time::timeout(SRV_TIMEOUT, sock.send_to(&query, dns))
            .await
            .is_err()
        {
            continue;
        }
        let mut resp = [0u8; 512];
        if let Ok(Ok((n, _))) = tokio::time::timeout(SRV_TIMEOUT, sock.recv_from(&mut resp)).await {
            if let Some(target) = parse_dns_srv_response(&resp[..n], tx_id) {
                return Some(target);
            }
        }
    }
    None
}

fn decode_base64_standard(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() || clean.len() > 700_000 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut i = 0;
    while i < clean.len() {
        let a = val(*clean.get(i)?)?;
        let b = val(*clean.get(i + 1)?)?;
        out.push((a << 2) | (b >> 4));
        if let Some(&c_byte) = clean.get(i + 2) {
            if c_byte != b'=' {
                let c = val(c_byte)?;
                out.push((b << 4) | (c >> 2));
                if let Some(&d_byte) = clean.get(i + 3) {
                    if d_byte != b'=' {
                        let d = val(d_byte)?;
                        out.push((c << 6) | d);
                    }
                }
            }
        }
        i += 4;
    }
    Some(out)
}

fn extract_favicon_png(v: &serde_json::Value) -> Option<Vec<u8>> {
    let raw = v.get("favicon")?.as_str()?.trim();
    let b64 = raw
        .strip_prefix("data:image/png;base64,")
        .or_else(|| raw.strip_prefix("data:image/png;base64"))?;
    let bytes = decode_base64_standard(b64)?;
    if bytes.len() > 512 * 1024 {
        return None;
    }
    // Validate PNG signature
    if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    Some(bytes)
}

fn parse_modern_status_json(json_str: &str) -> Option<ServerPingStatus> {
    let v: serde_json::Value = serde_json::from_str(json_str).ok()?;
    let players = v.get("players")?;
    let online = players.get("online")?.as_u64()? as u32;
    let max = players.get("max")?.as_u64()? as u32;
    let favicon_png = extract_favicon_png(&v);
    Some(ServerPingStatus::Online {
        online,
        max,
        favicon_png,
    })
}

fn parse_legacy_ping_payload(bytes: &[u8]) -> Option<ServerPingStatus> {
    if bytes.len() < 3 || bytes[0] != 0xFF {
        return None;
    }
    let char_len = u16::from_be_bytes([bytes[1], bytes[2]]) as usize;
    let utf16_bytes = &bytes[3..];
    if utf16_bytes.len() < char_len * 2 {
        return None;
    }
    let u16s: Vec<u16> = utf16_bytes[..char_len * 2]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_be_bytes(*c))
        .collect();
    let text = String::from_utf16(&u16s).ok()?;

    // 1.4 - 1.6 format: §1\0protocol\0version\0motd\0online\0max
    if let Some(rest) = text.strip_prefix("§1\0") {
        let parts: Vec<&str> = rest.split('\0').collect();
        if parts.len() >= 5 {
            let online = parts[3].parse::<u32>().ok()?;
            let max = parts[4].parse::<u32>().ok()?;
            return Some(ServerPingStatus::Online {
                online,
                max,
                favicon_png: None,
            });
        }
    }
    // 1.3 format: motd§online§max
    let parts: Vec<&str> = text.rsplitn(3, '§').collect();
    if parts.len() >= 2 {
        let max = parts[0].parse::<u32>().ok()?;
        let online = parts[1].parse::<u32>().ok()?;
        return Some(ServerPingStatus::Online {
            online,
            max,
            favicon_png: None,
        });
    }
    None
}

async fn ping_modern_slp(
    connect_host: &str,
    connect_port: u16,
    handshake_host: &str,
) -> Option<ServerPingStatus> {
    let mut stream = TcpStream::connect((connect_host, connect_port))
        .await
        .ok()?;
    let _ = stream.set_nodelay(true);

    // Handshake packet (Packet ID 0x00)
    let mut handshake_data = Vec::with_capacity(64);
    encode_varint(0x00, &mut handshake_data); // Packet ID
    encode_varint(767, &mut handshake_data); // Protocol version (modern generic)
    encode_varint(handshake_host.len() as i32, &mut handshake_data);
    handshake_data.extend_from_slice(handshake_host.as_bytes());
    handshake_data.extend_from_slice(&connect_port.to_be_bytes());
    encode_varint(1, &mut handshake_data); // Next state = Status (1)

    let mut frame = Vec::with_capacity(handshake_data.len() + 8);
    encode_varint(handshake_data.len() as i32, &mut frame);
    frame.extend_from_slice(&handshake_data);
    // Status Request packet (length 1, Packet ID 0x00)
    frame.push(1);
    frame.push(0);

    stream.write_all(&frame).await.ok()?;
    stream.flush().await.ok()?;

    let _pkt_len = read_varint(&mut stream).await.ok()?;
    let pkt_id = read_varint(&mut stream).await.ok()?;
    if pkt_id != 0x00 {
        return None;
    }
    let json_len = read_varint(&mut stream).await.ok()?;
    if json_len <= 0 || json_len > 262_144 {
        return None;
    }
    let mut json_buf = vec![0u8; json_len as usize];
    stream.read_exact(&mut json_buf).await.ok()?;
    let json_str = std::str::from_utf8(&json_buf).ok()?;
    parse_modern_status_json(json_str)
}

async fn ping_legacy_slp(connect_host: &str, connect_port: u16) -> Option<ServerPingStatus> {
    let mut stream = TcpStream::connect((connect_host, connect_port))
        .await
        .ok()?;
    let _ = stream.set_nodelay(true);
    stream.write_all(&[0xFE, 0x01]).await.ok()?;
    stream.flush().await.ok()?;

    let mut buf = Vec::with_capacity(512);
    let mut chunk = [0u8; 512];
    let n = stream.read(&mut chunk).await.ok()?;
    if n == 0 {
        return None;
    }
    buf.extend_from_slice(&chunk[..n]);
    parse_legacy_ping_payload(&buf)
}

/// Pings a single Minecraft server asynchronously with SRV support, modern + legacy fallback,
/// bounded concurrency, timeout, and 30-second TTL cache.
pub async fn ping_server(address: &str, force_refresh: bool) -> ServerPingStatus {
    let cache_key = address.trim().to_ascii_lowercase();
    if cache_key.is_empty() {
        return ServerPingStatus::Unavailable;
    }

    if !force_refresh {
        if let Ok(cache) = ping_cache().lock() {
            if let Some(entry) = cache.get(&cache_key) {
                if entry.fetched_at.elapsed() < CACHE_TTL {
                    return entry.status.clone();
                }
            }
        }
    }

    let Some((host, port, explicit_port)) = parse_server_address(address) else {
        return ServerPingStatus::Unavailable;
    };

    let Ok(_permit) = ping_semaphore().clone().acquire_owned().await else {
        return ServerPingStatus::Unavailable;
    };

    let (connect_host, connect_port) = if !explicit_port {
        if let Some((srv_host, srv_port)) = lookup_minecraft_srv(&host).await {
            (srv_host, srv_port)
        } else {
            (host.clone(), port)
        }
    } else {
        (host.clone(), port)
    };

    let status = match tokio::time::timeout(
        PING_TIMEOUT,
        ping_modern_slp(&connect_host, connect_port, &host),
    )
    .await
    {
        Ok(Some(st)) => st,
        _ => match tokio::time::timeout(PING_TIMEOUT, ping_legacy_slp(&connect_host, connect_port))
            .await
        {
            Ok(Some(st)) => st,
            _ => ServerPingStatus::Unavailable,
        },
    };

    if let Ok(mut cache) = ping_cache().lock() {
        cache.insert(
            cache_key,
            CachedPing {
                status: status.clone(),
                fetched_at: Instant::now(),
            },
        );
    }

    status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_custom_ports_and_ipv6_addresses() {
        assert_eq!(
            parse_server_address("play.example.com"),
            Some(("play.example.com".into(), 25565, false))
        );
        assert_eq!(
            parse_server_address("play.example.com:25570"),
            Some(("play.example.com".into(), 25570, true))
        );
        assert_eq!(
            parse_server_address("[::1]:25566"),
            Some(("::1".into(), 25566, true))
        );
        assert_eq!(parse_server_address("   "), None);
    }

    #[test]
    fn parses_modern_and_legacy_slp_responses() {
        let modern =
            r#"{"version":{"name":"1.21.4","protocol":769},"players":{"max":100,"online":24}}"#;
        assert_eq!(
            parse_modern_status_json(modern),
            Some(ServerPingStatus::Online {
                online: 24,
                max: 100,
                favicon_png: None,
            })
        );

        let zero = r#"{"players":{"max":20,"online":0}}"#;
        assert_eq!(
            parse_modern_status_json(zero),
            Some(ServerPingStatus::Online {
                online: 0,
                max: 20,
                favicon_png: None,
            })
        );

        let legacy_text = ["§1", "127", "1.5.2", "A Legacy Server", "7", "50"].join("\0");
        let utf16: Vec<u16> = legacy_text.encode_utf16().collect();
        let mut raw = vec![0xFF];
        raw.extend_from_slice(&(utf16.len() as u16).to_be_bytes());
        for u in utf16 {
            raw.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(
            parse_legacy_ping_payload(&raw),
            Some(ServerPingStatus::Online {
                online: 7,
                max: 50,
                favicon_png: None,
            })
        );
    }
}

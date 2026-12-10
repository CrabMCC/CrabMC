use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

pub(super) struct Reply {
    pub path: &'static str,
    pub request_contains: &'static str,
    pub status: u16,
    pub json: &'static str,
}

pub(super) fn serve(replies: Vec<Reply>) -> (reqwest::Url, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap())
        .parse()
        .unwrap();
    let server = tokio::task::spawn_blocking(move || {
        for reply in replies {
            let deadline = std::time::Instant::now() + Duration::from_secs(12);
            let (mut stream, _) = loop {
                match listener.accept() {
                    Ok(connection) => break connection,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("Expected request to {}: {error}", reply.path),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut headers = String::new();
            loop {
                assert!(reader.read_line(&mut headers).unwrap() > 0);
                if headers.ends_with("\r\n\r\n") {
                    break;
                }
            }
            assert_eq!(headers.split_whitespace().nth(1), Some(reply.path));
            let size = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap_or_default();
            let mut body = vec![0; size];
            reader.read_exact(&mut body).unwrap();
            assert!(
                headers
                    .to_ascii_lowercase()
                    .contains(reply.request_contains)
                    || std::str::from_utf8(&body)
                        .unwrap()
                        .contains(reply.request_contains),
                "Missing expected request content at {}",
                reply.path,
            );
            write!(stream,
                "HTTP/1.1 {} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.status, reply.json.len(), reply.json,
            ).unwrap();
        }
    });
    (url, server)
}

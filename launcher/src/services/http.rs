use crate::core::config::{DownloadSettings, ProxyMode, ProxySettings, ProxyType};
use crate::error::{LauncherError, Result};
use reqwest::{Client, Proxy, Url};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

const USER_AGENT: &str = concat!("Crab/", env!("CARGO_PKG_VERSION"));
const PROXY_TEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[derive(Clone, Default)]
struct ActiveProxyState {
    settings: ProxySettings,
    password: Option<String>,
}

fn active_proxy_state() -> &'static RwLock<ActiveProxyState> {
    static STATE: OnceLock<RwLock<ActiveProxyState>> = OnceLock::new();
    STATE.get_or_init(|| RwLock::new(ActiveProxyState::default()))
}

/// Updates the active proxy configuration immediately for all new HTTP requests
/// without disrupting in-progress downloads or requiring a launcher restart.
pub fn update_active_proxy(settings: &ProxySettings, password: Option<String>) {
    if let Ok(mut guard) = active_proxy_state().write() {
        guard.settings = settings.clone();
        guard.password = password.filter(|s| !s.is_empty());
    }
}

fn percent_encode_userinfo(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn build_manual_proxy_url(settings: &ProxySettings, password: Option<&str>) -> Option<Url> {
    let host = settings.host.trim();
    if host.is_empty() || settings.port == 0 {
        return None;
    }
    let scheme = match settings.proxy_type {
        ProxyType::Http => "http",
        ProxyType::Https => "https",
        ProxyType::Socks5 => "socks5h",
    };
    let host_part = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let auth_prefix = if settings.use_auth {
        let user = settings.username.as_deref().unwrap_or("").trim();
        if !user.is_empty() {
            let enc_user = percent_encode_userinfo(user);
            let enc_pass = percent_encode_userinfo(password.unwrap_or(""));
            format!("{enc_user}:{enc_pass}@")
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    let raw = format!("{scheme}://{auth_prefix}{host_part}:{}", settings.port);
    Url::parse(&raw).ok()
}

fn resolve_system_proxy_for_url(target: &Url) -> Option<Url> {
    // Respect NO_PROXY / no_proxy
    if let Some(host) = target.host_str() {
        let no_proxy = std::env::var("NO_PROXY")
            .or_else(|_| std::env::var("no_proxy"))
            .unwrap_or_default();
        for entry in no_proxy.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if entry == "*"
                || host.eq_ignore_ascii_case(entry)
                || host.to_ascii_lowercase().ends_with(&format!(
                    ".{}",
                    entry.trim_start_matches('.').to_ascii_lowercase()
                ))
            {
                return None;
            }
        }
    }

    let keys: &[&str] = match target.scheme() {
        "https" => &["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"],
        "http" => &["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"],
        _ => &["ALL_PROXY", "all_proxy"],
    };
    for key in keys {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                if let Ok(u) = Url::parse(trimmed) {
                    return Some(u);
                }
                if let Ok(u) = Url::parse(&format!("http://{trimmed}")) {
                    return Some(u);
                }
            }
        }
    }
    None
}

fn resolve_dynamic_proxy(target: &Url) -> Option<Url> {
    let state = active_proxy_state()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    match state.settings.mode {
        ProxyMode::None => None,
        ProxyMode::System => resolve_system_proxy_for_url(target),
        ProxyMode::Manual => build_manual_proxy_url(&state.settings, state.password.as_deref()),
    }
}

fn default_builder(downloads: &DownloadSettings) -> reqwest::ClientBuilder {
    Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(downloads.connect_timeout_secs.max(3)))
        .timeout(Duration::from_secs(60))
}

/// Cria o cliente HTTP padrão com timeouts adequados, User-Agent próprio e resolução dinâmica de proxy.
pub fn build_http_client() -> Result<Client> {
    Ok(default_builder(&DownloadSettings::default())
        .no_proxy()
        .proxy(Proxy::custom(resolve_dynamic_proxy))
        .build()?)
}

/// Usa a mesma configuração HTTP (incluindo proxy dinâmico) sem encaminhar requisições de autenticação por redirecionamentos.
pub fn build_auth_http_client() -> Result<Client> {
    Ok(default_builder(&DownloadSettings::default())
        .no_proxy()
        .proxy(Proxy::custom(resolve_dynamic_proxy))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

/// Cria um cliente HTTP dedicado respeitando timeout de conexão e configurações explícitas de proxy.
pub fn build_http_client_with_settings(
    downloads: &DownloadSettings,
    proxy: &ProxySettings,
) -> Result<Client> {
    build_http_client_with_credentials(downloads, proxy, None)
}

pub fn build_http_client_with_credentials(
    downloads: &DownloadSettings,
    proxy: &ProxySettings,
    password: Option<&str>,
) -> Result<Client> {
    let mut builder = default_builder(downloads);

    match proxy.mode {
        ProxyMode::None => {
            builder = builder.no_proxy();
        }
        ProxyMode::System => {}
        ProxyMode::Manual => {
            let proxy_url = build_manual_proxy_url(proxy, password).ok_or_else(|| {
                LauncherError::DownloadFailed {
                    url: "proxy".to_string(),
                    reason: "Invalid proxy address or port.".to_string(),
                }
            })?;
            let p = Proxy::all(proxy_url).map_err(|err| LauncherError::DownloadFailed {
                url: "proxy".to_string(),
                reason: format!(
                    "Invalid proxy configuration: {}",
                    sanitize_proxy_error(&err.to_string())
                ),
            })?;
            builder = builder.no_proxy().proxy(p);
        }
    }

    Ok(builder.build()?)
}

/// Tests connectivity using the specified proxy settings with full TLS validation.
/// Never falls back silently if the configured proxy fails, and never exposes credentials.
pub async fn test_proxy_connection(
    proxy: &ProxySettings,
    password: Option<&str>,
) -> std::result::Result<String, String> {
    let downloads = DownloadSettings {
        connect_timeout_secs: 10,
        ..DownloadSettings::default()
    };
    let client = build_http_client_with_credentials(&downloads, proxy, password)
        .map_err(|e| sanitize_proxy_error(&e.to_string()))?;

    let started = std::time::Instant::now();
    let resp = client
        .head(PROXY_TEST_URL)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .map_err(|e| sanitize_proxy_error(&e.to_string()))?;

    let elapsed_ms = started.elapsed().as_millis();
    if resp.status().is_success() {
        Ok(format!(
            "Connection successful (HTTP {}, {elapsed_ms}ms).",
            resp.status().as_u16()
        ))
    } else {
        Err(format!(
            "Proxy reached server, but received HTTP {}.",
            resp.status().as_u16()
        ))
    }
}

/// Strips any embedded `user:pass@` credentials from proxy error strings before logging or display.
pub fn sanitize_proxy_error(msg: &str) -> String {
    let mut out = msg.to_string();
    for scheme in ["http://", "https://", "socks5://", "socks5h://"] {
        let mut search_from = 0;
        while let Some(pos) = out[search_from..].find(scheme) {
            let start = search_from + pos + scheme.len();
            if let Some(at_rel) = out[start..].find('@') {
                let slash_rel = out[start..].find('/').unwrap_or(out.len() - start);
                if at_rel < slash_rel {
                    out.replace_range(start..start + at_rel + 1, "***@");
                    search_from = start + 4;
                    continue;
                }
            }
            search_from = start;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_manual_proxy_urls_for_http_https_and_socks5() {
        let mut s = ProxySettings {
            mode: ProxyMode::Manual,
            proxy_type: ProxyType::Http,
            host: "127.0.0.1".into(),
            port: 8080,
            use_auth: false,
            username: None,
        };
        assert_eq!(
            build_manual_proxy_url(&s, None).unwrap().as_str(),
            "http://127.0.0.1:8080/"
        );

        s.proxy_type = ProxyType::Https;
        assert_eq!(
            build_manual_proxy_url(&s, None).unwrap().as_str(),
            "https://127.0.0.1:8080/"
        );

        s.proxy_type = ProxyType::Socks5;
        s.use_auth = true;
        s.username = Some("alice".into());
        assert_eq!(
            build_manual_proxy_url(&s, Some("p@ss:1")).unwrap().as_str(),
            "socks5h://alice:p%40ss%3A1@127.0.0.1:8080"
        );
    }

    #[test]
    fn sanitizes_credentials_from_proxy_error_messages() {
        let raw = "error sending request via socks5h://alice:supersecret@proxy.local:1080/test";
        let clean = sanitize_proxy_error(raw);
        assert!(!clean.contains("supersecret"));
        assert!(!clean.contains("alice"));
        assert!(clean.contains("socks5h://***@proxy.local:1080/test"));
    }
}

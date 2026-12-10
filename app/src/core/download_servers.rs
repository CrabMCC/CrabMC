use crate::error::{LauncherError, Result};
use std::sync::{OnceLock, RwLock};

pub const DEFAULT_METADATA_SERVER_URL: &str = "https://piston-meta.mojang.com";
pub const DEFAULT_ASSETS_SERVER_URL: &str = "https://resources.download.minecraft.net";

const MOJANG_METADATA_HOSTS: &[&str] = &[
    "https://piston-meta.mojang.com",
    "https://launchermeta.mojang.com",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadServerKind {
    Metadata,
    Assets,
}

impl DownloadServerKind {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "metadata" => Some(Self::Metadata),
            "assets" => Some(Self::Assets),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Metadata => "Metadata Server",
            Self::Assets => "Assets Server",
        }
    }
}

#[derive(Clone, Default)]
struct DownloadServersState {
    metadata_base_url: Option<String>,
    assets_base_url: Option<String>,
}

fn state() -> &'static RwLock<DownloadServersState> {
    static STATE: OnceLock<RwLock<DownloadServersState>> = OnceLock::new();
    STATE.get_or_init(|| RwLock::new(DownloadServersState::default()))
}

/// Validates and normalizes a custom download server Base URL.
/// Returns `Ok(None)` when blank (meaning "use default server").
pub fn validate_base_url(raw: &str) -> Result<Option<String>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(LauncherError::InvalidMetadata(
            "Server URL cannot contain whitespace.".into(),
        ));
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| {
        LauncherError::InvalidMetadata(
            "Invalid server URL. Use a valid http:// or https:// base URL.".into(),
        )
    })?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return Err(LauncherError::InvalidMetadata(
            "Server URL must start with https:// or http://.".into(),
        ));
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(LauncherError::InvalidMetadata(
            "Server URL must include a valid host name.".into(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(LauncherError::InvalidMetadata(
            "Server URL cannot contain embedded credentials.".into(),
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(LauncherError::InvalidMetadata(
            "Server URL must be a base URL without query parameters or fragments.".into(),
        ));
    }
    let normalized = trimmed.trim_end_matches('/').to_string();
    Ok(Some(normalized))
}

/// Synchronizes the runtime download server overrides from persisted `LauncherConfig`.
pub fn apply_from_config(metadata: Option<&str>, assets: Option<&str>) {
    let meta_clean = metadata.and_then(|v| validate_base_url(v).ok().flatten());
    let assets_clean = assets.and_then(|v| validate_base_url(v).ok().flatten());
    if let Ok(mut guard) = state().write() {
        guard.metadata_base_url = meta_clean;
        guard.assets_base_url = assets_clean;
    }
}

pub fn custom_metadata_base_url() -> Option<String> {
    state()
        .read()
        .ok()
        .and_then(|g| g.metadata_base_url.clone())
}

pub fn custom_assets_base_url() -> Option<String> {
    state().read().ok().and_then(|g| g.assets_base_url.clone())
}

pub fn effective_metadata_base_url() -> String {
    custom_metadata_base_url().unwrap_or_else(|| DEFAULT_METADATA_SERVER_URL.to_string())
}

pub fn effective_manifest_url() -> String {
    format!(
        "{}/mc/game/version_manifest_v2.json",
        effective_metadata_base_url().trim_end_matches('/')
    )
}

pub fn effective_assets_base_url() -> String {
    custom_assets_base_url().unwrap_or_else(|| DEFAULT_ASSETS_SERVER_URL.to_string())
}

/// When a custom Metadata Server is configured, rewrites Mojang metadata URLs
/// (`piston-meta.mojang.com` / `launchermeta.mojang.com`) to the configured base URL,
/// keeping path structure and SHA-1 integrity verification intact.
pub fn rewrite_metadata_url(original: &str) -> String {
    let Some(custom_base) = custom_metadata_base_url() else {
        return original.to_string();
    };
    let custom = custom_base.trim_end_matches('/');
    for host in MOJANG_METADATA_HOSTS {
        if let Some(rest) = original.strip_prefix(host) {
            return format!("{custom}{rest}");
        }
    }
    original.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_normalizes_base_urls() {
        assert_eq!(validate_base_url("   ").unwrap(), None);
        assert_eq!(
            validate_base_url("https://mirror.example.com/meta///").unwrap(),
            Some("https://mirror.example.com/meta".to_string())
        );
        assert!(validate_base_url("ftp://mirror.example.com").is_err());
        assert!(validate_base_url("https://mirror.example.com?foo=1").is_err());
        assert!(validate_base_url("https://user:pass@mirror.example.com").is_err());
        assert!(validate_base_url("not a url").is_err());
    }

    #[test]
    fn rewrites_mojang_metadata_urls_only_when_override_is_set() {
        apply_from_config(None, None);
        let orig = "https://piston-meta.mojang.com/v1/packages/abc/1.21.1.json";
        assert_eq!(rewrite_metadata_url(orig), orig);
        assert_eq!(
            effective_manifest_url(),
            "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
        );

        apply_from_config(
            Some("https://bmclapi2.bangbang93.com/"),
            Some("https://bmclapi2.bangbang93.com/assets/"),
        );
        assert_eq!(
            rewrite_metadata_url(orig),
            "https://bmclapi2.bangbang93.com/v1/packages/abc/1.21.1.json"
        );
        assert_eq!(
            effective_manifest_url(),
            "https://bmclapi2.bangbang93.com/mc/game/version_manifest_v2.json"
        );
        assert_eq!(
            effective_assets_base_url(),
            "https://bmclapi2.bangbang93.com/assets"
        );
        apply_from_config(None, None);
    }
}

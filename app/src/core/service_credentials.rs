use crate::error::{LauncherError, Result};
use std::fmt;
use std::sync::{OnceLock, RwLock};

const KEYRING_SERVICE: &str = "org.crab.launcher";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceKind {
    CurseForge,
    Modrinth,
    Microsoft,
}

impl ServiceKind {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "curseforge" => Some(Self::CurseForge),
            "modrinth" => Some(Self::Modrinth),
            "microsoft" => Some(Self::Microsoft),
            _ => None,
        }
    }

    pub fn keyring_account(self) -> &'static str {
        match self {
            Self::CurseForge => "service.curseforge.api_key",
            Self::Modrinth => "service.modrinth.api_token",
            Self::Microsoft => "service.microsoft.client_id",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::CurseForge => "CurseForge",
            Self::Modrinth => "Modrinth",
            Self::Microsoft => "Microsoft",
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct ServiceCredentialsSnapshot {
    pub curseforge_api_key: Option<String>,
    pub modrinth_api_token: Option<String>,
    pub microsoft_client_id: Option<String>,
}

impl fmt::Debug for ServiceCredentialsSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn redact(value: &Option<String>) -> &'static str {
            if value.is_some() {
                "[REDACTED]"
            } else {
                "<default>"
            }
        }
        f.debug_struct("ServiceCredentialsSnapshot")
            .field("curseforge_api_key", &redact(&self.curseforge_api_key))
            .field("modrinth_api_token", &redact(&self.modrinth_api_token))
            .field("microsoft_client_id", &redact(&self.microsoft_client_id))
            .finish()
    }
}

#[derive(Default)]
struct CredentialsCache {
    snapshot: ServiceCredentialsSnapshot,
    loaded: bool,
}

fn cache() -> &'static RwLock<CredentialsCache> {
    static CACHE: OnceLock<RwLock<CredentialsCache>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(CredentialsCache::default()))
}

pub fn is_keyring_supported() -> bool {
    cfg!(any(
        target_os = "linux",
        target_os = "windows",
        target_os = "macos"
    ))
}

fn vault_error() -> LauncherError {
    LauncherError::Auth(
        "Could not access the system credential vault. Unlock it and try again.".into(),
    )
}

fn keyring_entry(kind: ServiceKind) -> Result<keyring::Entry> {
    if !is_keyring_supported() {
        return Err(vault_error());
    }
    keyring::Entry::new(KEYRING_SERVICE, kind.keyring_account()).map_err(|_| vault_error())
}

fn normalize_value(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn read_entry(kind: ServiceKind) -> Result<Option<String>> {
    let entry = keyring_entry(kind)?;
    match entry.get_secret() {
        Ok(bytes) => {
            if let Ok(text) = String::from_utf8(bytes) {
                Ok(normalize_value(&text))
            } else {
                match entry.get_password() {
                    Ok(pw) => Ok(normalize_value(&pw)),
                    Err(keyring::Error::NoEntry) => Ok(None),
                    Err(_) => Err(vault_error()),
                }
            }
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err(vault_error()),
    }
}

fn write_entry(kind: ServiceKind, value: Option<&str>) -> Result<()> {
    let entry = keyring_entry(kind)?;
    match value.and_then(normalize_value) {
        Some(clean) => entry
            .set_secret(clean.as_bytes())
            .map_err(|_| vault_error()),
        None => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(vault_error()),
        },
    }
}

fn set_cached(kind: ServiceKind, value: Option<String>) {
    if let Ok(mut guard) = cache().write() {
        match kind {
            ServiceKind::CurseForge => guard.snapshot.curseforge_api_key = value,
            ServiceKind::Modrinth => guard.snapshot.modrinth_api_token = value,
            ServiceKind::Microsoft => guard.snapshot.microsoft_client_id = value,
        }
        guard.loaded = true;
    }
}

/// Loads all custom service credentials from the OS keyring into the in-memory cache.
/// Safe to call from a background blocking thread at startup.
pub fn init_from_keyring() {
    if !is_keyring_supported() {
        return;
    }
    let snapshot = ServiceCredentialsSnapshot {
        curseforge_api_key: read_entry(ServiceKind::CurseForge).ok().flatten(),
        modrinth_api_token: read_entry(ServiceKind::Modrinth).ok().flatten(),
        microsoft_client_id: read_entry(ServiceKind::Microsoft).ok().flatten(),
    };
    if let Ok(mut guard) = cache().write() {
        guard.snapshot = snapshot;
        guard.loaded = true;
    }
}

/// Reads the current custom service credentials from the OS keyring and refreshes the cache.
pub fn load_snapshot() -> Result<ServiceCredentialsSnapshot> {
    let snapshot = ServiceCredentialsSnapshot {
        curseforge_api_key: read_entry(ServiceKind::CurseForge)?,
        modrinth_api_token: read_entry(ServiceKind::Modrinth)?,
        microsoft_client_id: read_entry(ServiceKind::Microsoft)?,
    };
    if let Ok(mut guard) = cache().write() {
        guard.snapshot = snapshot.clone();
        guard.loaded = true;
    }
    Ok(snapshot)
}

/// Saves a custom credential in the OS keyring (or clears it when empty) and updates the cache.
/// Never logs the credential value.
pub fn save(kind: ServiceKind, raw_value: &str) -> Result<bool> {
    let normalized = normalize_value(raw_value);
    write_entry(kind, normalized.as_deref())?;
    let is_custom = normalized.is_some();
    set_cached(kind, normalized);
    Ok(is_custom)
}

/// Removes a custom credential from the OS keyring and restores the launcher default.
pub fn reset(kind: ServiceKind) -> Result<()> {
    write_entry(kind, None)?;
    set_cached(kind, None);
    Ok(())
}

pub fn custom_curseforge_api_key() -> Option<String> {
    cache()
        .read()
        .ok()
        .and_then(|g| g.snapshot.curseforge_api_key.clone())
}

pub fn custom_modrinth_api_token() -> Option<String> {
    cache()
        .read()
        .ok()
        .and_then(|g| g.snapshot.modrinth_api_token.clone())
}

pub fn custom_microsoft_client_id() -> Option<String> {
    cache()
        .read()
        .ok()
        .and_then(|g| g.snapshot.microsoft_client_id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_format_never_exposes_credentials() {
        let snap = ServiceCredentialsSnapshot {
            curseforge_api_key: Some("cf-secret-123".into()),
            modrinth_api_token: Some("mrp_secret_456".into()),
            microsoft_client_id: Some("00000000-1111-2222-3333-444444444444".into()),
        };
        let rendered = format!("{snap:?}");
        assert!(!rendered.contains("cf-secret-123"));
        assert!(!rendered.contains("mrp_secret_456"));
        assert!(!rendered.contains("00000000-1111-2222-3333-444444444444"));
        assert!(rendered.contains("[REDACTED]"));
    }

    #[test]
    fn normalize_value_trims_and_treats_blank_as_default() {
        assert_eq!(normalize_value("   "), None);
        assert_eq!(normalize_value(""), None);
        assert_eq!(normalize_value("  abc123  "), Some("abc123".to_string()));
    }

    #[test]
    fn cache_override_and_clear_work() {
        set_cached(ServiceKind::Modrinth, Some("mrp_test_token".into()));
        assert_eq!(
            custom_modrinth_api_token().as_deref(),
            Some("mrp_test_token")
        );
        set_cached(ServiceKind::Modrinth, None);
        assert_eq!(custom_modrinth_api_token(), None);
    }
}

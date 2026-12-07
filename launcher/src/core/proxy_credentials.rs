use std::sync::{Mutex, OnceLock};

const KEYRING_SERVICE: &str = "crabmc-proxy";
const KEYRING_PASSWORD_USER: &str = "proxy-password";

fn cached_password() -> &'static Mutex<Option<Option<String>>> {
    static CACHE: OnceLock<Mutex<Option<Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn keyring_entry() -> Result<keyring::Entry, keyring::Error> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_PASSWORD_USER)
}

/// Loads the proxy password from the OS keyring (with in-memory caching). Never logged.
pub fn get_proxy_password() -> Option<String> {
    if let Ok(guard) = cached_password().lock() {
        if let Some(ref cached) = *guard {
            return cached.clone();
        }
    }
    let loaded = keyring_entry()
        .ok()
        .and_then(|e| e.get_password().ok())
        .filter(|s| !s.is_empty());
    if let Ok(mut guard) = cached_password().lock() {
        *guard = Some(loaded.clone());
    }
    loaded
}

/// Stores or clears the proxy password in the OS keyring and updates the memory cache.
pub fn set_proxy_password(password: Option<&str>) -> Result<(), String> {
    let normalized = password.map(str::to_string).filter(|s| !s.is_empty());
    if let Ok(mut guard) = cached_password().lock() {
        *guard = Some(normalized.clone());
    }
    let entry = keyring_entry().map_err(|e| format!("Keyring unavailable: {e}"))?;
    match normalized {
        Some(secret) => entry
            .set_password(&secret)
            .map_err(|e| format!("Failed to store proxy password in keyring: {e}")),
        None => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Failed to clear proxy password from keyring: {e}")),
        },
    }
}

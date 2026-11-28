use crate::error::{LauncherError, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const KEYRING_SERVICE: &str = "org.crab.launcher";

#[derive(Clone, Serialize, Deserialize)]
pub struct StoredTokens {
    pub ms_refresh_token: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mc_access_token: String,
}

pub trait TokenStore: Send + Sync {
    fn save_tokens(&self, account_id: &str, tokens: &StoredTokens) -> Result<()>;
    fn load_tokens(&self, account_id: &str) -> Result<Option<StoredTokens>>;
    fn delete_tokens(&self, account_id: &str) -> Result<()>;
    fn is_persistent(&self) -> bool;
}

#[derive(Default)]
pub struct OsTokenStore {
    sessions: Mutex<HashMap<String, StoredTokens>>,
    memory_only: bool,
}

fn vault_error() -> LauncherError {
    LauncherError::Auth(
        "Could not access the system credential vault. Unlock it and try again.".into(),
    )
}

fn entry(account_id: &str) -> Result<keyring::Entry> {
    if !cfg!(any(
        target_os = "linux",
        target_os = "windows",
        target_os = "macos"
    )) {
        return Err(vault_error());
    }
    keyring::Entry::new(KEYRING_SERVICE, account_id).map_err(|_| vault_error())
}

impl OsTokenStore {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn in_memory() -> Arc<Self> {
        Arc::new(Self {
            memory_only: true,
            ..Self::default()
        })
    }
}

impl TokenStore for OsTokenStore {
    fn save_tokens(&self, account_id: &str, tokens: &StoredTokens) -> Result<()> {
        let mut sessions = self.sessions.lock().map_err(|_| vault_error())?;
        if !self.memory_only {
            // Só a credencial de renovação precisa sobreviver ao reinício do launcher.
            let payload = serde_json::to_vec(&StoredTokens {
                ms_refresh_token: tokens.ms_refresh_token.clone(),
                mc_access_token: String::new(),
            })?;
            entry(account_id)?
                .set_secret(&payload)
                .map_err(|_| vault_error())?;
        }
        sessions.insert(account_id.to_owned(), tokens.clone());
        Ok(())
    }

    fn load_tokens(&self, account_id: &str) -> Result<Option<StoredTokens>> {
        let sessions = self.sessions.lock().map_err(|_| vault_error())?;
        if let Some(tokens) = sessions.get(account_id) {
            return Ok(Some(tokens.clone()));
        }
        if self.memory_only {
            return Ok(None);
        }
        let entry = entry(account_id)?;
        match entry.get_secret() {
            Ok(secret) => {
                // Versões anteriores gravavam JSON pelo método de senha nativo.
                let tokens = serde_json::from_slice(&secret).or_else(|_| {
                    entry
                        .get_password()
                        .ok()
                        .and_then(|value| serde_json::from_str(&value).ok())
                        .ok_or_else(vault_error)
                })?;
                Ok(Some(tokens))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(vault_error()),
        }
    }

    fn delete_tokens(&self, account_id: &str) -> Result<()> {
        let mut sessions = self.sessions.lock().map_err(|_| vault_error())?;
        if !self.memory_only {
            match entry(account_id)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(_) => return Err(vault_error()),
            }
        }
        sessions.remove(account_id);
        Ok(())
    }

    fn is_persistent(&self) -> bool {
        !self.memory_only
            && cfg!(any(
                target_os = "linux",
                target_os = "windows",
                target_os = "macos"
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an unlocked system credential vault"]
    fn native_vault_persists_refresh_tokens_and_removes_them() {
        let id = format!("test-{}", uuid::Uuid::new_v4());
        let first = OsTokenStore::new();
        first
            .save_tokens(
                &id,
                &StoredTokens {
                    ms_refresh_token: "test-refresh".into(),
                    mc_access_token: "test-minecraft".into(),
                },
            )
            .unwrap();

        let reopened = OsTokenStore::new();
        let restored = reopened.load_tokens(&id);
        reopened.delete_tokens(&id).unwrap();
        let restored = restored.unwrap().unwrap();
        assert_eq!(restored.ms_refresh_token, "test-refresh");
        assert!(restored.mc_access_token.is_empty());
        assert!(reopened.load_tokens(&id).unwrap().is_none());
    }
}

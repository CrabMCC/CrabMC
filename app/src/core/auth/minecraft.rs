use crate::core::auth::account::{
    AccountKind, AccountStatus, AccountsFile, LaunchCredentials, MinecraftAccount,
    offline_player_uuid, validate_offline_username_with_options,
};
use crate::core::auth::microsoft::{
    DeviceCodeResponse, MicrosoftTokenResponse, TOKEN_URL, decode, effective_client_id,
    poll_device_code_token, refresh_at, send, start_device_code_flow,
};
use crate::core::auth::token_store::{StoredTokens, TokenStore};
use crate::core::auth::xbox::{XstsToken, authenticate_xbox_and_xsts};
use crate::error::{LauncherError, Result};
use crate::platform::paths::AppPaths;
use crate::services::storage::{read_json, write_json_atomic};
use chrono::{Duration, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

const MC_LOGIN_URL: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const MC_ENTITLEMENTS_URL: &str = "https://api.minecraftservices.com/entitlements/mcstore";
const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct McLoginRequest {
    identity_token: String,
}

#[derive(Deserialize)]
struct McLoginResponse {
    access_token: String,
    expires_in: i64,
}

#[derive(Deserialize)]
struct EntitlementsResponse {
    #[serde(default)]
    items: Vec<EntitlementItem>,
}

#[derive(Deserialize)]
struct EntitlementItem {
    name: String,
}

#[derive(Deserialize)]
struct ProfileResponse {
    id: String,
    name: String,
    #[serde(default)]
    skins: Vec<ProfileSkin>,
    #[serde(default)]
    capes: Vec<ProfileSkin>,
}

#[derive(Deserialize)]
struct ProfileSkin {
    url: String,
    #[serde(default)]
    state: String,
}

/// Gerencia contas Microsoft/Minecraft, verificação de licença e renovação de sessão.
#[derive(Clone)]
pub struct AccountManager {
    client: Client,
    paths: AppPaths,
    token_store: Arc<dyn TokenStore>,
    changes: Arc<Mutex<()>>,
    #[cfg(test)]
    endpoint_override: Option<reqwest::Url>,
}

impl AccountManager {
    pub fn new(client: Client, paths: AppPaths, token_store: Arc<dyn TokenStore>) -> Self {
        Self {
            client,
            paths,
            token_store,
            changes: Arc::default(),
            #[cfg(test)]
            endpoint_override: None,
        }
    }

    fn endpoint(&self, official: &'static str) -> reqwest::Url {
        let url = reqwest::Url::parse(official).expect("valid Microsoft/Minecraft endpoint");
        #[cfg(test)]
        if let Some(server) = &self.endpoint_override {
            return server.join(url.path()).expect("mock endpoint");
        }
        url
    }

    pub fn is_token_store_persistent(&self) -> bool {
        self.token_store.is_persistent()
    }

    pub(crate) fn http_client(&self) -> &Client {
        &self.client
    }

    /// Ensures a valid Minecraft Services access token for a Microsoft account,
    /// renewing expired sessions automatically and never logging tokens.
    pub(crate) async fn ensure_microsoft_access_token(
        &self,
        account_id: &str,
        force_refresh: bool,
    ) -> Result<(MinecraftAccount, String)> {
        let _lock = self.changes.lock().await;
        let mut accounts = self.read_accounts().await?;
        let index = accounts
            .iter()
            .position(|a| a.id == account_id)
            .ok_or_else(|| {
                LauncherError::Auth("The selected account is no longer available.".into())
            })?;
        if accounts[index].kind != AccountKind::Microsoft {
            return Err(LauncherError::Auth(
                "Skin management is only available for Microsoft accounts.".into(),
            ));
        }
        let result = self
            .refresh_session(&mut accounts[index], force_refresh)
            .await;
        self.save_accounts(&accounts).await?;
        let access_token = result?;
        Ok((accounts[index].clone(), access_token))
    }

    /// Persists updated skin/cape URLs from Minecraft Services and refreshes the account's cached avatar.
    pub(crate) async fn apply_profile_state_to_account(
        &self,
        account_id: &str,
        profile: &crate::core::auth::skins::MinecraftProfileState,
    ) -> Result<()> {
        let (uuid, skin_url) = {
            let _lock = self.changes.lock().await;
            let mut accounts = self.read_accounts().await?;
            let Some(account) = accounts.iter_mut().find(|a| a.id == account_id) else {
                return Ok(());
            };
            if !profile.username.trim().is_empty() {
                account.username = profile.username.clone();
            }
            account.skin_url = profile.active_skin_url.clone();
            account.cape_url = profile.active_cape_url();
            account.status = AccountStatus::Authenticated;
            let uuid = account.uuid.clone();
            let skin_url = account.skin_url.clone();
            self.save_accounts(&accounts).await?;
            (uuid, skin_url)
        };
        if let Some(url) = skin_url {
            self.cache_avatar(&uuid, &url).await;
        }
        Ok(())
    }

    pub async fn request_device_code(
        &self,
        cancel: &CancellationToken,
    ) -> Result<DeviceCodeResponse> {
        let client_id = effective_client_id();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(LauncherError::Cancelled),
            result = start_device_code_flow(&self.client, &client_id) => result,
        }
    }

    pub async fn await_device_sign_in(
        &self,
        device: &DeviceCodeResponse,
        cancel: &CancellationToken,
    ) -> Result<MicrosoftTokenResponse> {
        let client_id = effective_client_id();
        poll_device_code_token(&self.client, &client_id, device, cancel).await
    }

    pub async fn load_accounts(&self) -> Vec<MinecraftAccount> {
        match self.read_accounts().await {
            Ok(accounts) => accounts,
            Err(err) => {
                warn!("Could not read accounts.json: {err}");
                Vec::new()
            }
        }
    }

    async fn read_accounts(&self) -> Result<Vec<MinecraftAccount>> {
        match read_json::<AccountsFile>(&self.paths.accounts_file()).await {
            Ok(file) => Ok(file.accounts),
            Err(LauncherError::Io { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                Ok(Vec::new())
            }
            Err(error) => Err(error),
        }
    }

    pub async fn save_accounts(&self, accounts: &[MinecraftAccount]) -> Result<()> {
        let file = AccountsFile {
            accounts: accounts.to_vec(),
        };
        write_json_atomic(&self.paths.accounts_file(), &file).await
    }

    /// Completa a cadeia Xbox Live -> XSTS -> Minecraft Services -> Entitlement -> Profile
    /// a partir de um token OAuth Microsoft válido.
    pub async fn complete_microsoft_login(
        &self,
        ms_access_token: &str,
        ms_refresh_token: &str,
        cancel: &CancellationToken,
        progress: impl Fn(&'static str),
    ) -> Result<MinecraftAccount> {
        progress("Signing in to Microsoft...");
        if ms_refresh_token.is_empty() {
            return Err(LauncherError::Auth(
                "Microsoft did not provide a renewable session. Please sign in again.".into(),
            ));
        }
        let (mut account, tokens) = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            session = self.exchange_session(ms_access_token, ms_refresh_token, &progress) => session?,
        };
        let _lock = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            lock = self.changes.lock() => lock,
        };
        let mut accounts = self.read_accounts().await?;
        if cancel.is_cancelled() {
            return Err(LauncherError::Cancelled);
        }
        let existing = accounts
            .iter()
            .position(|a| a.kind == AccountKind::Microsoft && same_uuid(&a.uuid, &account.uuid));
        let previous = if let Some(index) = existing {
            self.stored_tokens(&accounts[index].id).await?
        } else {
            None
        };
        if let Some(index) = existing {
            let old = &accounts[index];
            account.id.clone_from(&old.id);
            account.is_default = old.is_default;
            account.created_at = old.created_at;
            accounts[index] = account.clone();
        } else {
            account.is_default = accounts.is_empty();
            accounts.push(account.clone());
        }
        if cancel.is_cancelled() {
            return Err(LauncherError::Cancelled);
        }
        progress("Saving account...");
        self.store_tokens(&account.id, &tokens).await?;
        let result = if cancel.is_cancelled() {
            Err(LauncherError::Cancelled)
        } else {
            self.save_accounts(&accounts).await
        };
        if let Err(error) = result {
            if let Some(previous) = previous {
                self.store_tokens(&account.id, &previous).await?;
            } else {
                self.delete_tokens(&account.id).await?;
            }
            return Err(error);
        }
        Ok(account)
    }

    async fn exchange_session(
        &self,
        ms_access_token: &str,
        ms_refresh_token: &str,
        progress: &impl Fn(&'static str),
    ) -> Result<(MinecraftAccount, StoredTokens)> {
        let xsts = authenticate_xbox_and_xsts(&self.client, ms_access_token, progress, |url| {
            self.endpoint(url)
        })
        .await?;
        progress("Authenticating with Minecraft Services...");
        let mc_login = self.login_minecraft_with_xbox(&xsts).await?;
        if mc_login.expires_in <= 0 || mc_login.access_token.is_empty() {
            return Err(LauncherError::Auth(
                "Minecraft Services returned an invalid session.".into(),
            ));
        }
        let expires_at = Utc::now() + Duration::seconds(mc_login.expires_in.min(86_400));
        self.verify_minecraft_entitlement(&mc_login.access_token)
            .await?;
        progress("Retrieving Minecraft profile...");
        let profile = self.fetch_minecraft_profile(&mc_login.access_token).await?;
        let uuid = uuid::Uuid::parse_str(&profile.id)
            .map_err(|_| LauncherError::Auth("Minecraft returned an invalid profile UUID.".into()))?
            .simple()
            .to_string();
        let skin_url = active_texture(profile.skins);
        let cape_url = active_texture(profile.capes);
        if let Some(url) = &skin_url {
            self.cache_avatar(&uuid, url).await;
        }
        let account = MinecraftAccount {
            id: uuid.clone(),
            username: profile.name,
            uuid,
            kind: AccountKind::Microsoft,
            xuid: xsts.xuid,
            skin_url,
            cape_url,
            local_skin_id: None,
            local_skin_variant: None,
            local_cape_id: None,
            is_default: false,
            status: AccountStatus::Authenticated,
            created_at: Some(Utc::now()),
            token_expires_at: Some(expires_at),
        };
        Ok((
            account,
            StoredTokens {
                ms_refresh_token: ms_refresh_token.to_owned(),
                mc_access_token: mc_login.access_token,
            },
        ))
    }

    /// Cria um perfil offline local com UUID determinístico do Minecraft,
    /// sem gerar tokens Microsoft fictícios.
    pub async fn create_offline_account(&self, raw_username: &str) -> Result<MinecraftAccount> {
        self.create_offline_account_with_options(raw_username, false)
            .await
    }

    /// Cria um perfil offline local com opção de ignorar restrições convencionais de username.
    pub async fn create_offline_account_with_options(
        &self,
        raw_username: &str,
        allow_invalid: bool,
    ) -> Result<MinecraftAccount> {
        let username = validate_offline_username_with_options(raw_username, allow_invalid)?;
        let _lock = self.changes.lock().await;
        let mut accounts = self.read_accounts().await?;

        if accounts
            .iter()
            .any(|a| a.username.eq_ignore_ascii_case(&username))
        {
            return Err(LauncherError::Auth(format!(
                "An account named '{username}' already exists."
            )));
        }

        let is_default = accounts.is_empty();
        let uuid = offline_player_uuid(&username);
        let account = MinecraftAccount {
            id: uuid::Uuid::new_v4().to_string(),
            username,
            uuid,
            kind: AccountKind::Offline,
            xuid: None,
            skin_url: None,
            cape_url: None,
            local_skin_id: None,
            local_skin_variant: None,
            local_cape_id: None,
            is_default,
            status: AccountStatus::Authenticated,
            created_at: Some(Utc::now()),
            token_expires_at: None,
        };

        accounts.push(account.clone());
        self.save_accounts(&accounts).await?;
        info!("Created offline account '{}'", account.username);
        Ok(account)
    }

    /// Renomeia exclusivamente uma conta offline, preservando seu ID, skins, capas,
    /// preferências e associações com instâncias. Nunca permite renomear contas Microsoft.
    pub async fn rename_offline_account(
        &self,
        account_id: &str,
        raw_username: &str,
        allow_invalid: bool,
    ) -> Result<MinecraftAccount> {
        let username = validate_offline_username_with_options(raw_username, allow_invalid)?;
        let _lock = self.changes.lock().await;
        let mut accounts = self.read_accounts().await?;

        if accounts
            .iter()
            .any(|a| a.id != account_id && a.username.eq_ignore_ascii_case(&username))
        {
            return Err(LauncherError::Auth(format!(
                "An account named '{username}' already exists."
            )));
        }

        let Some(account) = accounts.iter_mut().find(|a| a.id == account_id) else {
            return Err(LauncherError::Auth(
                "The selected account is no longer available.".into(),
            ));
        };
        if account.kind != AccountKind::Offline {
            return Err(LauncherError::Auth(
                "Microsoft accounts cannot be renamed.".into(),
            ));
        }

        account.username = username.clone();
        account.uuid = offline_player_uuid(&username);
        let updated = account.clone();
        self.save_accounts(&accounts).await?;
        info!(
            "Renamed offline account '{}' -> '{}'",
            updated.id, updated.username
        );
        Ok(updated)
    }

    /// Seleciona a conta padrão para execução do jogo.
    pub async fn set_default_account(&self, account_id: &str) -> Result<Vec<MinecraftAccount>> {
        let _lock = self.changes.lock().await;
        let mut accounts = self.read_accounts().await?;
        if !account_id.is_empty() && !accounts.iter().any(|account| account.id == account_id) {
            return Err(LauncherError::Auth(
                "The selected account is no longer available.".into(),
            ));
        }
        for acc in &mut accounts {
            acc.is_default = acc.id == account_id;
        }
        self.save_accounts(&accounts).await?;
        Ok(accounts)
    }

    /// Remove uma conta e apaga seus tokens do armazenamento seguro.
    pub async fn remove_account(&self, account_id: &str) -> Result<Vec<MinecraftAccount>> {
        let _lock = self.changes.lock().await;
        let previous = self.read_accounts().await?;
        let Some(removed) = previous.iter().find(|account| account.id == account_id) else {
            return Ok(previous);
        };
        let mut accounts = previous.clone();
        accounts.retain(|account| account.id != account_id);
        if removed.is_default && !accounts.is_empty() {
            accounts[0].is_default = true;
        }
        let backup = if removed.kind == AccountKind::Microsoft {
            let backup = self.stored_tokens(account_id).await?;
            self.delete_tokens(account_id).await?;
            backup
        } else {
            None
        };
        if let Err(error) = self.save_accounts(&accounts).await {
            if let Some(backup) = backup {
                self.store_tokens(account_id, &backup).await?;
            }
            return Err(error);
        }
        Ok(accounts)
    }

    /// Garante credenciais válidas para lançamento.
    /// Contas offline retornam sessão local sem acessar serviços da Microsoft.
    pub async fn resolve_launch_credentials(
        &self,
        _client_id: Option<&str>,
    ) -> Result<LaunchCredentials> {
        self.resolve_account_credentials(None).await
    }

    pub async fn resolve_account_credentials(
        &self,
        account_id: Option<&str>,
    ) -> Result<LaunchCredentials> {
        let _lock = self.changes.lock().await;
        let mut accounts = self.read_accounts().await?;
        let index = match account_id {
            Some(id) => accounts.iter().position(|a| a.id == id),
            None => accounts
                .iter()
                .position(|a| a.is_default)
                .or_else(|| (!accounts.is_empty()).then_some(0)),
        }
        .ok_or_else(|| {
            LauncherError::Auth(
                "No account selected. Add an offline or Microsoft account first.".to_string(),
            )
        })?;
        let account = &accounts[index];

        if account.kind == AccountKind::Offline {
            return Ok(LaunchCredentials {
                username: account.username.clone(),
                uuid: account.uuid.clone(),
                access_token: "0".to_string(),
                xuid: "0".to_string(),
                user_type: "legacy".to_string(),
                is_offline: true,
            });
        }

        let result = self.refresh_session(&mut accounts[index], false).await;
        self.save_accounts(&accounts).await?;
        let access_token = result?;
        let updated = &accounts[index];
        Ok(LaunchCredentials {
            username: updated.username.clone(),
            uuid: updated.uuid.clone(),
            access_token,
            xuid: updated.xuid.clone().unwrap_or_default(),
            user_type: "msa".to_string(),
            is_offline: false,
        })
    }

    pub async fn refresh_accounts(&self, selected: &str) -> Result<Vec<String>> {
        let _lock = self.changes.lock().await;
        let mut accounts = self.read_accounts().await?;
        let mut errors = Vec::new();
        for account in accounts.iter_mut().filter(|a| {
            a.kind == AccountKind::Microsoft && (selected.is_empty() || a.id == selected)
        }) {
            if let Err(error) = self.refresh_session(account, true).await {
                errors.push(format!("{}: {error}", account.username));
            }
        }
        self.save_accounts(&accounts).await?;
        Ok(errors)
    }

    async fn refresh_session(&self, account: &mut MinecraftAccount, force: bool) -> Result<String> {
        let result = self.renew(account, force).await;
        account.status = match &result {
            Ok(_) => AccountStatus::Authenticated,
            Err(LauncherError::AuthSignInRequired) => AccountStatus::Expired,
            Err(_) => AccountStatus::Error,
        };
        result
    }

    async fn renew(&self, account: &mut MinecraftAccount, force: bool) -> Result<String> {
        let mut stored = self
            .stored_tokens(&account.id)
            .await?
            .ok_or(LauncherError::AuthSignInRequired)?;
        if !force
            && account.status == AccountStatus::Authenticated
            && !account.is_token_expired()
            && !stored.mc_access_token.is_empty()
        {
            return Ok(stored.mc_access_token);
        }
        if stored.ms_refresh_token.is_empty() {
            return Err(LauncherError::AuthSignInRequired);
        }
        let client_id = effective_client_id();
        let refreshed = refresh_at(
            &self.client,
            &client_id,
            &stored.ms_refresh_token,
            self.endpoint(TOKEN_URL).as_str(),
        )
        .await?;
        stored.ms_refresh_token = refreshed
            .refresh_token
            .filter(|value| !value.is_empty())
            .unwrap_or(stored.ms_refresh_token);
        let (updated, tokens) = self
            .exchange_session(&refreshed.access_token, &stored.ms_refresh_token, &|_| {})
            .await?;
        if !same_uuid(&updated.uuid, &account.uuid) {
            return Err(LauncherError::Auth("The renewed session belongs to a different Minecraft profile. Please sign in again.".into()));
        }
        self.store_tokens(&account.id, &tokens).await?;
        account.username = updated.username;
        account.uuid = updated.uuid;
        account.skin_url = updated.skin_url;
        account.cape_url = updated.cape_url;
        account.token_expires_at = updated.token_expires_at;
        account.xuid = updated.xuid;
        Ok(tokens.mc_access_token)
    }

    async fn store_tokens(&self, id: &str, tokens: &StoredTokens) -> Result<()> {
        let (store, id, tokens) = (self.token_store.clone(), id.to_owned(), tokens.clone());
        vault_task(move || store.save_tokens(&id, &tokens)).await
    }

    async fn stored_tokens(&self, id: &str) -> Result<Option<StoredTokens>> {
        let (store, id) = (self.token_store.clone(), id.to_owned());
        vault_task(move || store.load_tokens(&id)).await
    }

    async fn delete_tokens(&self, id: &str) -> Result<()> {
        let (store, id) = (self.token_store.clone(), id.to_owned());
        vault_task(move || store.delete_tokens(&id)).await
    }

    pub async fn refresh_cached_avatars(&self) -> bool {
        let mut updated = false;
        for account in self.load_accounts().await {
            if account.kind == AccountKind::Microsoft
                && let Some(texture) = &account.skin_url
            {
                updated |= self.cache_avatar(&account.uuid, texture).await;
            }
        }
        updated
    }

    async fn cache_avatar(&self, uuid: &str, texture: &str) -> bool {
        let path = avatar_path(&self.paths, uuid, texture);
        if tokio::fs::metadata(&path)
            .await
            .is_ok_and(|metadata| metadata.len() == AVATAR_BYTES as u64)
        {
            return false;
        }
        let Ok(mut url) = reqwest::Url::parse(texture) else {
            return false;
        };
        if url.host_str() != Some("textures.minecraft.net") || url.set_scheme("https").is_err() {
            return false;
        }
        let Ok(mut response) = self
            .client
            .get(url)
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await
        else {
            return false;
        };
        if !response.status().is_success() {
            return false;
        }
        let mut bytes = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if bytes.len() + chunk.len() <= 256 * 1024 => {
                    bytes.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                _ => return false,
            }
        }
        let result = tokio::task::spawn_blocking(move || -> Option<()> {
            let mut reader = image::ImageReader::with_format(
                std::io::Cursor::new(bytes),
                image::ImageFormat::Png,
            );
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(1024);
            limits.max_image_height = Some(1024);
            reader.limits(limits);
            let skin = reader.decode().ok()?.into_rgba8();
            if skin.width() < 64
                || !skin.width().is_multiple_of(64)
                || (skin.height() != skin.width() && skin.height() * 2 != skin.width())
            {
                return None;
            }
            let face = skin_head(&skin);
            let parent = path.parent()?;
            std::fs::create_dir_all(parent).ok()?;
            let mut file = tempfile::NamedTempFile::new_in(parent).ok()?;
            std::io::Write::write_all(&mut file, face.as_raw()).ok()?;
            file.persist(path).ok()?;
            Some(())
        })
        .await;
        let updated = matches!(result, Ok(Some(())));
        if !updated {
            tracing::debug!("Minecraft account skin avatar unavailable.");
        }
        updated
    }

    pub async fn publish_snapshot(
        &self,
        publish: impl FnOnce(Vec<MinecraftAccount>, HashMap<String, Vec<u8>>),
    ) {
        let _lock = self.changes.lock().await;
        let accounts = self.load_accounts().await;
        let avatars = self.load_avatars(&accounts).await;
        publish(accounts, avatars);
    }

    /// Persists local skin, model variant, and cape selection for an offline account (client-side only,
    /// zero network requests) and updates its cached 8x8 head avatar.
    pub async fn apply_offline_skin_and_cape(
        &self,
        account_id: &str,
        local_skin_id: Option<String>,
        variant: crate::core::auth::skins::SkinVariant,
        local_cape_id: Option<String>,
        skin_png_bytes: Option<&[u8]>,
    ) -> Result<()> {
        let _lock = self.changes.lock().await;
        let mut accounts = self.read_accounts().await?;
        let Some(account) = accounts.iter_mut().find(|a| a.id == account_id) else {
            return Err(LauncherError::Auth(
                "The selected account is no longer available.".into(),
            ));
        };
        if account.kind != AccountKind::Offline {
            return Err(LauncherError::Auth(
                "Local offline skins can only be applied to offline accounts.".into(),
            ));
        }
        account.local_skin_id = local_skin_id.clone();
        account.local_skin_variant = local_skin_id
            .as_ref()
            .map(|_| variant.api_value().to_string());
        account.local_cape_id = local_skin_id.as_ref().and(local_cape_id);
        let acc_id = account.id.clone();
        self.save_accounts(&accounts).await?;

        let av_path = offline_avatar_path(&self.paths, &acc_id);
        if let Some(bytes) = skin_png_bytes {
            let bytes_owned = bytes.to_vec();
            let _ = tokio::task::spawn_blocking(move || -> Option<()> {
                let skin = crate::core::auth::skins::validate_skin_png(&bytes_owned).ok()?;
                let face = skin_head(&skin);
                let parent = av_path.parent()?;
                std::fs::create_dir_all(parent).ok()?;
                let mut file = tempfile::NamedTempFile::new_in(parent).ok()?;
                std::io::Write::write_all(&mut file, face.as_raw()).ok()?;
                file.persist(av_path).ok()?;
                Some(())
            })
            .await;
        } else if av_path.exists() {
            let _ = tokio::fs::remove_file(&av_path).await;
        }
        Ok(())
    }

    async fn load_avatars(&self, accounts: &[MinecraftAccount]) -> HashMap<String, Vec<u8>> {
        let mut avatars = HashMap::new();
        for account in accounts {
            if account.kind == AccountKind::Offline {
                if account.local_skin_id.is_some() {
                    let path = offline_avatar_path(&self.paths, &account.id);
                    if let Ok(pixels) = tokio::fs::read(path).await
                        && pixels.len() == AVATAR_BYTES
                    {
                        avatars.insert(account.id.clone(), pixels);
                    }
                }
            } else if let Some(texture) = &account.skin_url {
                let path = avatar_path(&self.paths, &account.uuid, texture);
                if let Ok(pixels) = tokio::fs::read(path).await
                    && pixels.len() == AVATAR_BYTES
                {
                    avatars.insert(account.id.clone(), pixels);
                }
            }
        }
        avatars
    }

    async fn login_minecraft_with_xbox(&self, xsts: &XstsToken) -> Result<McLoginResponse> {
        let req = McLoginRequest {
            identity_token: format!("XBL3.0 x={};{}", xsts.user_hash, xsts.token),
        };
        let resp = send(
            self.client.post(self.endpoint(MC_LOGIN_URL)).json(&req),
            "Minecraft Services login",
        )
        .await?;
        if matches!(resp.status().as_u16(), 401 | 403) {
            return Err(LauncherError::Auth("Minecraft Services denied access. CrabMC's application ID may still be awaiting Mojang approval.".into()));
        }
        if !resp.status().is_success() {
            return Err(LauncherError::Auth(format!(
                "Minecraft Services login failed (HTTP {})",
                resp.status()
            )));
        }
        decode(resp, "Minecraft Services login").await
    }

    async fn verify_minecraft_entitlement(&self, mc_access_token: &str) -> Result<()> {
        let resp = send(
            self.client
                .get(self.endpoint(MC_ENTITLEMENTS_URL))
                .bearer_auth(mc_access_token),
            "Minecraft ownership check",
        )
        .await?;
        if !resp.status().is_success() {
            return Err(LauncherError::Auth(format!(
                "Failed to verify Minecraft ownership (HTTP {})",
                resp.status()
            )));
        }
        let body: EntitlementsResponse = decode(resp, "Minecraft ownership check").await?;
        let owns_game = body
            .items
            .iter()
            .any(|item| item.name == "product_minecraft" || item.name == "game_minecraft");
        if !owns_game {
            return Err(LauncherError::Auth(
                "This Microsoft account does not own Minecraft: Java Edition.".to_string(),
            ));
        }
        Ok(())
    }

    async fn fetch_minecraft_profile(&self, mc_access_token: &str) -> Result<ProfileResponse> {
        let resp = send(
            self.client
                .get(self.endpoint(MC_PROFILE_URL))
                .bearer_auth(mc_access_token),
            "Minecraft profile",
        )
        .await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(LauncherError::Auth("No Minecraft: Java Edition profile found. Create your Java profile on minecraft.net and try again.".into()));
        }
        if !resp.status().is_success() {
            return Err(LauncherError::Auth(format!(
                "Failed to fetch Minecraft profile (HTTP {})",
                resp.status()
            )));
        }
        decode(resp, "Minecraft profile").await
    }
}

fn avatar_path(paths: &AppPaths, uuid: &str, texture: &str) -> std::path::PathBuf {
    let mut hash = Sha1::new();
    hash.update(b"skin-head-v3:");
    hash.update(uuid.as_bytes());
    hash.update(texture.as_bytes());
    let file = format!("{:x}.rgba", hash.finalize());
    paths.cache_dir.join("account-avatars").join(file)
}

fn offline_avatar_path(paths: &AppPaths, account_id: &str) -> std::path::PathBuf {
    let mut hash = Sha1::new();
    hash.update(b"offline-skin-head-v3:");
    hash.update(account_id.as_bytes());
    let file = format!("{:x}.rgba", hash.finalize());
    paths.cache_dir.join("account-avatars").join(file)
}

/// Fixed square output size (in pixels) for extracted 2D account head avatars.
pub const AVATAR_SIZE: u32 = 32;
/// Byte length of an RGBA8 `AVATAR_SIZE x AVATAR_SIZE` cached account avatar.
pub const AVATAR_BYTES: usize = (AVATAR_SIZE * AVATAR_SIZE * 4) as usize;

/// Extracts the 2D front head (with optional hat overlay) from a standard `64x64`,
/// legacy `64x32`, or HD (`128x128`+) Minecraft skin PNG, resized to a crisp
/// `AVATAR_SIZE x AVATAR_SIZE` square using Nearest Neighbor filtering.
pub fn extract_skin_head_avatar(skin: &image::RgbaImage) -> image::RgbaImage {
    let scale = (skin.width() / 64).max(1);
    let head_size = 8 * scale;
    let mut face =
        image::imageops::crop_imm(skin, 8 * scale, 8 * scale, head_size, head_size).to_image();
    for pixel in face.pixels_mut() {
        pixel.0[3] = 255;
    }

    if skin.height() >= 32 * scale && skin.width() >= 48 * scale {
        let hat =
            image::imageops::crop_imm(skin, 40 * scale, 8 * scale, head_size, head_size).to_image();
        // Ignore completely opaque hat regions (alpha == 255 everywhere), which occur on
        // legacy/broken skins saved without transparency and would otherwise cover the face.
        if hat.pixels().any(|p| p.0[3] < 255) {
            image::imageops::overlay(&mut face, &hat, 0, 0);
        }
    }

    image::imageops::resize(
        &face,
        AVATAR_SIZE,
        AVATAR_SIZE,
        image::imageops::FilterType::Nearest,
    )
}

fn skin_head(skin: &image::RgbaImage) -> image::RgbaImage {
    extract_skin_head_avatar(skin)
}

async fn vault_task<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| LauncherError::Auth("The system credential vault operation failed.".into()))?
}

fn active_texture(textures: Vec<ProfileSkin>) -> Option<String> {
    textures
        .into_iter()
        .find(|texture| texture.state.eq_ignore_ascii_case("ACTIVE"))
        .map(|texture| texture.url)
}

fn same_uuid(a: &str, b: &str) -> bool {
    uuid::Uuid::parse_str(a).is_ok_and(|a| uuid::Uuid::parse_str(b).is_ok_and(|b| a == b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::auth::test_http::{Reply, serve};
    use crate::core::auth::token_store::OsTokenStore;

    fn reply(
        path: &'static str,
        request_contains: &'static str,
        status: u16,
        json: &'static str,
    ) -> Reply {
        Reply {
            path,
            request_contains,
            status,
            json,
        }
    }

    fn xbox_chain() -> Vec<Reply> {
        vec![
            reply(
                "/user/authenticate",
                "\"RpsTicket\":\"d=ms-access\"",
                200,
                r#"{"Token":"xbl","DisplayClaims":{"xui":[{"uhs":"hash"}]}}"#,
            ),
            reply(
                "/xsts/authorize",
                "\"RelyingParty\":\"rp://api.minecraftservices.com/\"",
                200,
                r#"{"Token":"xsts","DisplayClaims":{"xui":[{"uhs":"hash","xid":"12345"}]}}"#,
            ),
        ]
    }

    fn chain(profile: &'static str) -> Vec<Reply> {
        let mut replies = xbox_chain();
        replies.extend([
            reply(
                "/authentication/login_with_xbox",
                "XBL3.0 x=hash;xsts",
                200,
                r#"{"access_token":"mc-access","expires_in":3600}"#,
            ),
            reply(
                "/entitlements/mcstore",
                "authorization: bearer mc-access",
                200,
                r#"{"items":[{"name":"game_minecraft"}]}"#,
            ),
            reply(
                "/minecraft/profile",
                "authorization: bearer mc-access",
                200,
                profile,
            ),
        ]);
        replies
    }

    const FIRST: &str = r#"{"id":"00000000000000000000000000000001","name":"First",
        "capes":[{"state":"ACTIVE","url":"https://textures.minecraft.net/texture/cape"}]}"#;
    const FIRST_RENAMED: &str = r#"{"id":"00000000-0000-0000-0000-000000000001","name":"Renamed"}"#;
    const SECOND: &str = r#"{"id":"00000000000000000000000000000002","name":"Second"}"#;

    #[tokio::test]
    async fn microsoft_accounts_deduplicate_refresh_and_keep_offline_accounts() {
        let mut replies = chain(FIRST);
        replies.extend(chain(SECOND));
        replies.extend(chain(FIRST_RENAMED));
        replies.push(reply(
            "/consumers/oauth2/v2.0/token",
            "refresh_token=old-refresh",
            200,
            r#"{"access_token":"ms-access","refresh_token":"rotated-refresh","expires_in":3600}"#,
        ));
        replies.extend(chain(FIRST_RENAMED));
        replies.push(reply(
            "/consumers/oauth2/v2.0/token",
            "refresh_token=rotated-refresh",
            400,
            r#"{"error":"invalid_grant"}"#,
        ));
        let (base, server) = serve(replies);
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(dir.path());
        let store = OsTokenStore::in_memory();
        let client = Client::builder().no_proxy().build().unwrap();
        let mut manager = AccountManager::new(client, paths.clone(), store.clone());
        manager.endpoint_override = Some(base);
        let cancel = CancellationToken::new();
        let offline = manager.create_offline_account("LocalPlayer").await.unwrap();
        let first = manager
            .complete_microsoft_login("ms-access", "old-refresh", &cancel, |_| {})
            .await
            .unwrap();
        assert!(first.cape_url.is_some());
        let second = manager
            .complete_microsoft_login("ms-access", "other-refresh", &cancel, |_| {})
            .await
            .unwrap();
        manager.set_default_account(&first.id).await.unwrap();
        let duplicate = manager
            .complete_microsoft_login("ms-access", "old-refresh", &cancel, |_| {})
            .await
            .unwrap();
        assert_eq!(duplicate.id, first.id);
        assert!(duplicate.is_default);
        assert_eq!(manager.load_accounts().await.len(), 3);

        let mut accounts = manager.load_accounts().await;
        accounts
            .iter_mut()
            .find(|a| a.id == first.id)
            .unwrap()
            .token_expires_at = Some(Utc::now() - Duration::seconds(1));
        manager.save_accounts(&accounts).await.unwrap();
        let online = manager.resolve_launch_credentials(None).await.unwrap();
        assert_eq!(online.username, "Renamed");
        assert_eq!(online.uuid, first.uuid);
        assert_eq!(online.access_token, "mc-access");
        assert_eq!(online.xuid, "12345");
        assert_eq!(online.user_type, "msa");
        assert!(!online.is_offline);
        assert_eq!(manager.refresh_accounts(&first.id).await.unwrap().len(), 1);
        assert_eq!(
            manager
                .load_accounts()
                .await
                .iter()
                .find(|a| a.id == first.id)
                .unwrap()
                .status,
            AccountStatus::Expired
        );

        let local = manager
            .resolve_account_credentials(Some(&offline.id))
            .await
            .unwrap();
        assert!(local.is_offline);
        assert_eq!(local.access_token, "0");
        assert_eq!(local.uuid, offline_player_uuid("LocalPlayer"));
        let metadata = tokio::fs::read_to_string(paths.accounts_file())
            .await
            .unwrap();
        for secret in ["mc-access", "rotated-refresh", "other-refresh", "ms-access"] {
            assert!(!metadata.contains(secret));
        }
        manager.set_default_account("").await.unwrap();
        manager.remove_account(&first.id).await.unwrap();
        assert!(store.load_tokens(&first.id).unwrap().is_none());
        assert!(store.load_tokens(&second.id).unwrap().is_some());
        assert!(manager.load_accounts().await.iter().all(|a| !a.is_default));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn approval_and_license_failures_do_not_create_accounts() {
        let mut replies = xbox_chain();
        replies.push(reply(
            "/authentication/login_with_xbox",
            "XBL3.0 x=hash;xsts",
            403,
            r#"{"errorMessage":"untrusted-server-message"}"#,
        ));
        replies.extend(xbox_chain());
        replies.extend([
            reply(
                "/authentication/login_with_xbox",
                "XBL3.0 x=hash;xsts",
                200,
                r#"{"access_token":"mc-access","expires_in":3600}"#,
            ),
            reply(
                "/entitlements/mcstore",
                "authorization: bearer mc-access",
                200,
                r#"{"items":[]}"#,
            ),
        ]);
        let (base, server) = serve(replies);
        let dir = tempfile::tempdir().unwrap();
        let client = Client::builder().no_proxy().build().unwrap();
        let mut manager = AccountManager::new(
            client,
            AppPaths::from_root(dir.path()),
            OsTokenStore::in_memory(),
        );
        manager.endpoint_override = Some(base);
        let cancel = CancellationToken::new();
        let denied = manager
            .complete_microsoft_login("ms-access", "refresh", &cancel, |_| {})
            .await
            .unwrap_err();
        assert!(denied.to_string().contains("Mojang approval"));
        assert!(!denied.to_string().contains("untrusted-server-message"));
        let unlicensed = manager
            .complete_microsoft_login("ms-access", "refresh", &cancel, |_| {})
            .await
            .unwrap_err();
        assert!(unlicensed.to_string().contains("does not own"));
        assert!(manager.load_accounts().await.is_empty());
        server.await.unwrap();
    }

    #[test]
    fn extract_skin_head_avatar_supports_standard_legacy_opaque_hat_and_hd_skins() {
        // 1. Standard 64x64 with transparent hat overlay (green face, red hat pixel at (40, 8))
        let mut std_skin = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
        for y in 8..16 {
            for x in 8..16 {
                std_skin.put_pixel(x, y, image::Rgba([20, 200, 40, 255]));
            }
        }
        std_skin.put_pixel(40, 8, image::Rgba([220, 30, 30, 255]));
        let std_av = extract_skin_head_avatar(&std_skin);
        assert_eq!(std_av.dimensions(), (AVATAR_SIZE, AVATAR_SIZE));
        assert_eq!(std_av.get_pixel(0, 0).0, [220, 30, 30, 255]);
        assert_eq!(
            std_av.get_pixel(AVATAR_SIZE - 1, AVATAR_SIZE - 1).0,
            [20, 200, 40, 255]
        );

        // 2. Legacy 64x32 with 100% opaque black hat region — hat must be ignored
        let mut legacy = image::RgbaImage::from_pixel(64, 32, image::Rgba([0, 0, 0, 255]));
        for y in 8..16 {
            for x in 8..16 {
                legacy.put_pixel(x, y, image::Rgba([240, 200, 160, 255]));
            }
        }
        let legacy_av = extract_skin_head_avatar(&legacy);
        assert_eq!(legacy_av.dimensions(), (AVATAR_SIZE, AVATAR_SIZE));
        assert_eq!(legacy_av.get_pixel(0, 0).0, [240, 200, 160, 255]);

        // 3. HD 128x128 (scale = 2): face at (16..32, 16..32), hat at (80..96, 16..32)
        let mut hd_skin = image::RgbaImage::from_pixel(128, 128, image::Rgba([0, 0, 0, 0]));
        for y in 16..32 {
            for x in 16..32 {
                hd_skin.put_pixel(x, y, image::Rgba([40, 120, 240, 255]));
            }
        }
        hd_skin.put_pixel(80, 16, image::Rgba([250, 220, 10, 255]));
        let hd_av = extract_skin_head_avatar(&hd_skin);
        assert_eq!(hd_av.dimensions(), (AVATAR_SIZE, AVATAR_SIZE));
        assert_eq!(hd_av.get_pixel(0, 0).0, [250, 220, 10, 255]);
        assert_eq!(
            hd_av.get_pixel(AVATAR_SIZE - 1, AVATAR_SIZE - 1).0,
            [40, 120, 240, 255]
        );
    }
}

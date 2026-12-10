use crate::core::auth::account::{AccountKind, MinecraftAccount};
use crate::core::auth::minecraft::AccountManager;
use crate::error::{LauncherError, Result};
use crate::platform::paths::AppPaths;
use crate::services::storage::{read_json, write_json_atomic};
use chrono::{DateTime, Utc};
use image::RgbaImage;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use sha1::{Digest as Sha1Digest, Sha1};
use sha2::Sha256;
use std::collections::HashSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";
const MC_SKINS_URL: &str = "https://api.minecraftservices.com/minecraft/profile/skins";
const MC_ACTIVE_SKIN_URL: &str = "https://api.minecraftservices.com/minecraft/profile/skins/active";
const MC_ACTIVE_CAPE_URL: &str = "https://api.minecraftservices.com/minecraft/profile/capes/active";
const MOJANG_USERNAME_URL: &str = "https://api.mojang.com/users/profiles/minecraft";
const MOJANG_SESSION_PROFILE_URL: &str =
    "https://sessionserver.mojang.com/session/minecraft/profile";

/// Maximum accepted skin/cape image file size (512 KiB).
const MAX_TEXTURE_BYTES: usize = 512 * 1024;
/// Maximum allowed Minecraft skin upload size (24 KiB is Mojang's typical limit for standard PNGs,
/// though slightly larger unoptimized 64x64 RGBA PNGs up to 128 KiB can occur).
const MAX_UPLOAD_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkinVariant {
    #[default]
    Classic,
    Slim,
}

impl SkinVariant {
    pub fn api_value(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Slim => "slim",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Slim => "Slim",
        }
    }

    pub fn from_api(raw: &str) -> Self {
        if raw.eq_ignore_ascii_case("slim") {
            Self::Slim
        } else {
            Self::Classic
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapeInfo {
    pub id: String,
    pub alias: String,
    pub url: String,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinecraftProfileState {
    pub uuid: String,
    pub username: String,
    pub active_skin_id: Option<String>,
    pub active_skin_url: Option<String>,
    pub active_skin_variant: SkinVariant,
    pub capes: Vec<CapeInfo>,
}

impl MinecraftProfileState {
    pub fn active_cape(&self) -> Option<&CapeInfo> {
        self.capes.iter().find(|c| c.active)
    }

    pub fn active_cape_url(&self) -> Option<String> {
        self.active_cape().map(|c| c.url.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalSkinEntry {
    pub id: String,
    pub name: String,
    /// Filename inside `AppPaths::skins_dir()`.
    pub file_name: String,
    #[serde(default)]
    pub variant: SkinVariant,
    #[serde(default)]
    pub cape_id: Option<String>,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SkinLibraryFile {
    #[serde(default)]
    skins: Vec<LocalSkinEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalCapeEntry {
    pub id: String,
    pub name: String,
    /// Filename inside `paths.data_dir.join("capes")`.
    pub file_name: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CapeLibraryFile {
    #[serde(default)]
    capes: Vec<LocalCapeEntry>,
}

#[derive(Debug, Deserialize)]
struct FullProfileResponse {
    id: String,
    name: String,
    #[serde(default)]
    skins: Vec<FullProfileSkin>,
    #[serde(default)]
    capes: Vec<FullProfileCape>,
}

#[derive(Debug, Deserialize)]
struct FullProfileSkin {
    #[serde(default)]
    id: String,
    #[serde(default)]
    state: String,
    url: String,
    #[serde(default)]
    variant: String,
}

#[derive(Debug, Deserialize)]
struct FullProfileCape {
    id: String,
    #[serde(default)]
    state: String,
    url: String,
    #[serde(default)]
    alias: String,
}

#[derive(Debug, Deserialize)]
struct MojangUserResponse {
    id: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct SessionProfileResponse {
    #[serde(default)]
    properties: Vec<SessionProperty>,
}

#[derive(Debug, Deserialize)]
struct SessionProperty {
    name: String,
    value: String,
}

#[derive(Debug, Deserialize)]
struct DecodedTexturesPayload {
    #[serde(default)]
    textures: DecodedTexturesMap,
}

#[derive(Debug, Default, Deserialize)]
struct DecodedTexturesMap {
    #[serde(rename = "SKIN")]
    skin: Option<DecodedSkinTexture>,
}

#[derive(Debug, Deserialize)]
struct DecodedSkinTexture {
    url: String,
    #[serde(default)]
    metadata: Option<DecodedSkinMetadata>,
}

#[derive(Debug, Deserialize)]
struct DecodedSkinMetadata {
    model: Option<String>,
}

/// Validates raw PNG bytes as a legal Minecraft skin (`64x64` or legacy `64x32`).
pub fn validate_skin_png(bytes: &[u8]) -> Result<RgbaImage> {
    if bytes.is_empty() {
        return Err(LauncherError::Auth("The skin file is empty.".into()));
    }
    if bytes.len() > MAX_TEXTURE_BYTES {
        return Err(LauncherError::Auth(
            "The skin file is too large (maximum 512 KiB).".into(),
        ));
    }
    if !bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Err(LauncherError::Auth(
            "Invalid skin format. Only PNG files are supported.".into(),
        ));
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|_| LauncherError::Auth("Could not decode the PNG skin image.".into()))?
        .into_rgba8();

    if img.width() != 64 || !matches!(img.height(), 32 | 64) {
        return Err(LauncherError::Auth(format!(
            "Invalid skin dimensions ({}x{}). Minecraft skins must be 64x64 or 64x32 pixels.",
            img.width(),
            img.height()
        )));
    }
    Ok(img)
}

/// Validates and decodes a Minecraft cape PNG texture (standard `64x32` or 2:1 HD multiples).
pub fn decode_cape_png(bytes: &[u8]) -> Result<RgbaImage> {
    if bytes.is_empty() || bytes.len() > MAX_TEXTURE_BYTES {
        return Err(LauncherError::Auth("Invalid cape texture size.".into()));
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|_| LauncherError::Auth("Could not decode the cape texture.".into()))?
        .into_rgba8();
    if img.width() < 64 || img.height() < 32 {
        return Err(LauncherError::Auth(
            "Invalid cape texture dimensions.".into(),
        ));
    }
    Ok(img)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Manages local skins stored in `AppPaths::skins_dir()` and disk caches for remote textures.
#[derive(Clone)]
pub struct SkinLibrary {
    paths: AppPaths,
}

impl SkinLibrary {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    pub fn skins_dir(&self) -> PathBuf {
        self.paths.skins_dir()
    }

    fn index_file(&self) -> PathBuf {
        self.skins_dir().join("library.json")
    }

    pub fn skin_file_path(&self, entry: &LocalSkinEntry) -> PathBuf {
        self.skins_dir().join(&entry.file_name)
    }

    fn remote_skin_cache_path(&self, url: &str) -> PathBuf {
        let mut hash = Sha1::new();
        hash.update(b"remote-skin-v1:");
        hash.update(url.as_bytes());
        self.paths
            .cache_dir
            .join("skins")
            .join(format!("{:x}.png", hash.finalize()))
    }

    fn remote_cape_cache_path(&self, url: &str) -> PathBuf {
        let mut hash = Sha1::new();
        hash.update(b"remote-cape-v1:");
        hash.update(url.as_bytes());
        self.paths
            .cache_dir
            .join("capes")
            .join(format!("{:x}.png", hash.finalize()))
    }

    /// Loads the local skin library, synchronizing with `.png` files present in `skins_dir()`.
    pub async fn load_entries(&self) -> Result<Vec<LocalSkinEntry>> {
        let dir = self.skins_dir();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|source| LauncherError::Io {
                path: dir.clone(),
                source,
            })?;

        let mut stored = match read_json::<SkinLibraryFile>(&self.index_file()).await {
            Ok(file) => file.skins,
            Err(LauncherError::Io { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                Vec::new()
            }
            Err(_) => Vec::new(),
        };

        let mut changed = false;

        // Keep only entries whose file still exists on disk and update missing metadata.
        let mut valid_entries = Vec::with_capacity(stored.len());
        let mut known_files = HashSet::new();
        for mut entry in stored.drain(..) {
            let path = dir.join(&entry.file_name);
            let Ok(bytes) = tokio::fs::read(&path).await else {
                changed = true;
                continue;
            };
            if entry.sha256.is_empty() || entry.width == 0 || entry.height == 0 {
                match validate_skin_png(&bytes) {
                    Ok(img) => {
                        entry.sha256 = sha256_hex(&bytes);
                        entry.width = img.width();
                        entry.height = img.height();
                        changed = true;
                    }
                    _ => {
                        changed = true;
                        continue;
                    }
                }
            }
            known_files.insert(entry.file_name.clone());
            valid_entries.push(entry);
        }

        // Discover any manually added `.png` files in `skins_dir()`.
        let mut rd = tokio::fs::read_dir(&dir)
            .await
            .map_err(|source| LauncherError::Io {
                path: dir.clone(),
                source,
            })?;
        while let Ok(Some(item)) = rd.next_entry().await {
            let path = item.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !ext.eq_ignore_ascii_case("png") {
                continue;
            }
            let Some(file_name) = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToOwned::to_owned)
            else {
                continue;
            };
            if known_files.contains(&file_name) {
                continue;
            }
            if let Ok(bytes) = tokio::fs::read(&path).await
                && let Ok(img) = validate_skin_png(&bytes)
            {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Skin")
                    .to_string();
                valid_entries.push(LocalSkinEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: stem,
                    file_name: file_name.clone(),
                    variant: SkinVariant::Classic,
                    cape_id: None,
                    sha256: sha256_hex(&bytes),
                    width: img.width(),
                    height: img.height(),
                    created_at: Some(Utc::now()),
                });
                known_files.insert(file_name);
                changed = true;
            }
        }

        if changed {
            let _ = self.save_entries(&valid_entries).await;
        }
        Ok(valid_entries)
    }

    async fn save_entries(&self, entries: &[LocalSkinEntry]) -> Result<()> {
        let file = SkinLibraryFile {
            skins: entries.to_vec(),
        };
        write_json_atomic(&self.index_file(), &file).await
    }

    /// Imports a PNG file from disk into the local skin library.
    pub async fn import_from_file(&self, source_path: &Path) -> Result<LocalSkinEntry> {
        let bytes = tokio::fs::read(source_path)
            .await
            .map_err(|source| LauncherError::Io {
                path: source_path.to_path_buf(),
                source,
            })?;
        let default_name = source_path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Imported Skin");
        self.save_skin_bytes(default_name, &bytes, SkinVariant::Classic)
            .await
    }

    /// Imports a skin from either an HTTP(S) image URL or a Minecraft player username.
    pub async fn import_from_url_or_username(
        &self,
        client: &Client,
        raw_input: &str,
        cancel: &CancellationToken,
    ) -> Result<LocalSkinEntry> {
        let trimmed = raw_input.trim();
        if trimmed.is_empty() {
            return Err(LauncherError::Auth(
                "Enter a skin image URL or a Minecraft username.".into(),
            ));
        }

        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            let url = reqwest::Url::parse(trimmed)
                .map_err(|_| LauncherError::Auth("The provided skin URL is invalid.".into()))?;
            let bytes = download_texture_bytes(client, url.as_str(), cancel).await?;
            let derived_name = url
                .path_segments()
                .and_then(|mut segs| segs.next_back())
                .and_then(|seg| seg.strip_suffix(".png").or(Some(seg)))
                .filter(|s| !s.trim().is_empty() && s.len() <= 32)
                .unwrap_or("Imported Skin");
            return self
                .save_skin_bytes(derived_name, &bytes, SkinVariant::Classic)
                .await;
        }

        // Treat as Minecraft username
        if !(3..=16).contains(&trimmed.len())
            || !trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(LauncherError::Auth(
                "Enter a valid HTTP(S) URL or a Minecraft username (3-16 characters).".into(),
            ));
        }

        let user_url = format!("{MOJANG_USERNAME_URL}/{trimmed}");
        let user_resp = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            resp = client.get(&user_url).timeout(std::time::Duration::from_secs(10)).send() => {
                resp.map_err(|err| LauncherError::Auth(format!("Could not reach Mojang API: {err}")))?
            }
        };
        if user_resp.status() == StatusCode::NOT_FOUND
            || user_resp.status() == StatusCode::NO_CONTENT
        {
            return Err(LauncherError::Auth(format!(
                "Minecraft player '{trimmed}' was not found."
            )));
        }
        if !user_resp.status().is_success() {
            return Err(LauncherError::Auth(format!(
                "Failed to look up player '{trimmed}' (HTTP {}).",
                user_resp.status()
            )));
        }
        let user: MojangUserResponse = user_resp
            .json()
            .await
            .map_err(|_| LauncherError::Auth("Invalid response from Mojang user lookup.".into()))?;

        let session_url = format!("{MOJANG_SESSION_PROFILE_URL}/{}", user.id);
        let session_resp = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            resp = client.get(&session_url).timeout(std::time::Duration::from_secs(10)).send() => {
                resp.map_err(|err| LauncherError::Auth(format!("Could not fetch player profile: {err}")))?
            }
        };
        if !session_resp.status().is_success() {
            return Err(LauncherError::Auth(format!(
                "Failed to fetch skin for '{}' (HTTP {}).",
                user.name,
                session_resp.status()
            )));
        }
        let session: SessionProfileResponse = session_resp.json().await.map_err(|_| {
            LauncherError::Auth("Invalid response from Mojang session server.".into())
        })?;

        let textures_b64 = session
            .properties
            .into_iter()
            .find(|p| p.name == "textures")
            .map(|p| p.value)
            .ok_or_else(|| {
                LauncherError::Auth(format!("Player '{}' has no custom skin.", user.name))
            })?;
        let decoded = decode_base64(&textures_b64).ok_or_else(|| {
            LauncherError::Auth("Could not decode Mojang texture metadata.".into())
        })?;
        let payload: DecodedTexturesPayload = serde_json::from_slice(&decoded).map_err(|_| {
            LauncherError::Auth("Invalid texture metadata returned by Mojang.".into())
        })?;
        let skin_tex = payload.textures.skin.ok_or_else(|| {
            LauncherError::Auth(format!(
                "Player '{}' does not have a custom skin.",
                user.name
            ))
        })?;

        let variant = skin_tex
            .metadata
            .as_ref()
            .and_then(|m| m.model.as_deref())
            .map(SkinVariant::from_api)
            .unwrap_or(SkinVariant::Classic);

        let skin_url = normalize_mojang_texture_url(&skin_tex.url);
        let bytes = download_texture_bytes(client, &skin_url, cancel).await?;
        self.save_skin_bytes(&user.name, &bytes, variant).await
    }

    /// Saves validated PNG bytes into `skins_dir()` and registers them in `library.json`.
    pub async fn save_skin_bytes(
        &self,
        raw_name: &str,
        bytes: &[u8],
        variant: SkinVariant,
    ) -> Result<LocalSkinEntry> {
        let img = validate_skin_png(bytes)?;
        let hash = sha256_hex(bytes);
        let dir = self.skins_dir();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|source| LauncherError::Io {
                path: dir.clone(),
                source,
            })?;

        let mut entries = self.load_entries().await?;
        let clean_name = sanitize_display_name(raw_name);
        let file_name = unique_file_name(&dir, &clean_name);
        let dest = dir.join(&file_name);

        let bytes_owned = bytes.to_vec();
        let dest_clone = dest.clone();
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            let parent = dest_clone.parent().unwrap_or_else(|| Path::new("."));
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            std::io::Write::write_all(&mut tmp, &bytes_owned)?;
            tmp.persist(&dest_clone).map_err(|e| e.error)?;
            Ok(())
        })
        .await
        .map_err(|_| LauncherError::Auth("Could not write skin file.".into()))?
        .map_err(|source| LauncherError::Io { path: dest, source })?;

        let entry = LocalSkinEntry {
            id: uuid::Uuid::new_v4().to_string(),
            name: clean_name,
            file_name,
            variant,
            cape_id: None,
            sha256: hash,
            width: img.width(),
            height: img.height(),
            created_at: Some(Utc::now()),
        };
        entries.push(entry.clone());
        self.save_entries(&entries).await?;
        Ok(entry)
    }

    pub async fn rename_skin(&self, skin_id: &str, new_name: &str) -> Result<Vec<LocalSkinEntry>> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(LauncherError::Auth("Skin name cannot be empty.".into()));
        }
        let mut entries = self.load_entries().await?;
        let Some(entry) = entries.iter_mut().find(|e| e.id == skin_id) else {
            return Err(LauncherError::Auth("Selected skin was not found.".into()));
        };
        entry.name = trimmed.chars().take(64).collect();
        self.save_entries(&entries).await?;
        Ok(entries)
    }

    pub async fn set_skin_variant(
        &self,
        skin_id: &str,
        variant: SkinVariant,
    ) -> Result<Vec<LocalSkinEntry>> {
        let mut entries = self.load_entries().await?;
        if let Some(entry) = entries.iter_mut().find(|e| e.id == skin_id) {
            entry.variant = variant;
            self.save_entries(&entries).await?;
        }
        Ok(entries)
    }

    pub async fn set_skin_cape(
        &self,
        skin_id: &str,
        cape_id: Option<String>,
    ) -> Result<Vec<LocalSkinEntry>> {
        let mut entries = self.load_entries().await?;
        if let Some(entry) = entries.iter_mut().find(|e| e.id == skin_id) {
            entry.cape_id = cape_id;
            self.save_entries(&entries).await?;
        }
        Ok(entries)
    }

    pub async fn remove_skin(&self, skin_id: &str) -> Result<Vec<LocalSkinEntry>> {
        let mut entries = self.load_entries().await?;
        let Some(pos) = entries.iter().position(|e| e.id == skin_id) else {
            return Ok(entries);
        };
        let removed = entries.remove(pos);
        let path = self.skin_file_path(&removed);
        if path.exists() {
            let _ = tokio::fs::remove_file(&path).await;
        }
        self.save_entries(&entries).await?;
        Ok(entries)
    }

    /// Reads PNG bytes for a remote skin URL, using disk cache under `cache_dir/skins/`.
    pub async fn fetch_cached_remote_skin(
        &self,
        client: &Client,
        url: &str,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>> {
        let normalized = normalize_mojang_texture_url(url);
        let cache_path = self.remote_skin_cache_path(&normalized);
        if let Ok(bytes) = tokio::fs::read(&cache_path).await
            && validate_skin_png(&bytes).is_ok()
        {
            return Ok(bytes);
        }
        let bytes = download_texture_bytes(client, &normalized, cancel).await?;
        let _ = validate_skin_png(&bytes)?;
        write_cache_atomic(&cache_path, &bytes).await;
        Ok(bytes)
    }

    /// Reads PNG bytes for a remote cape URL, using disk cache under `cache_dir/capes/`.
    pub async fn fetch_cached_cape(
        &self,
        client: &Client,
        url: &str,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>> {
        let normalized = normalize_mojang_texture_url(url);
        let cache_path = self.remote_cape_cache_path(&normalized);
        if let Ok(bytes) = tokio::fs::read(&cache_path).await
            && decode_cape_png(&bytes).is_ok()
        {
            return Ok(bytes);
        }
        let bytes = download_texture_bytes(client, &normalized, cancel).await?;
        let _ = decode_cape_png(&bytes)?;
        write_cache_atomic(&cache_path, &bytes).await;
        Ok(bytes)
    }
}

/// Minecraft Services API operations for skins and capes, backed by `AccountManager`.
impl AccountManager {
    /// Fetches the full Minecraft profile (active skin, variant, and all available capes),
    /// automatically refreshing expired tokens when needed, and updates local account metadata + avatar cache.
    pub async fn fetch_profile_skins_and_capes(
        &self,
        account_id: &str,
        cancel: &CancellationToken,
    ) -> Result<MinecraftProfileState> {
        let (account, token) = self
            .ensure_microsoft_access_token(account_id, false)
            .await?;
        let result = self.get_full_profile_with_token(&token, cancel).await;
        let profile = match result {
            Err(LauncherError::AuthSignInRequired) => {
                let (_, fresh) = self.ensure_microsoft_access_token(account_id, true).await?;
                self.get_full_profile_with_token(&fresh, cancel).await?
            }
            other => other?,
        };
        let state = profile_to_state(profile, &account);
        self.apply_profile_state_to_account(account_id, &state)
            .await?;
        Ok(state)
    }

    /// Uploads a PNG skin and model variant (`classic` or `slim`) to Minecraft Services.
    pub async fn upload_account_skin(
        &self,
        account_id: &str,
        png_bytes: &[u8],
        variant: SkinVariant,
        cancel: &CancellationToken,
    ) -> Result<MinecraftProfileState> {
        let _ = validate_skin_png(png_bytes)?;
        if png_bytes.len() > MAX_UPLOAD_BYTES {
            return Err(LauncherError::Auth(
                "Skin PNG is too large to upload to Minecraft Services.".into(),
            ));
        }

        let (account, token) = self
            .ensure_microsoft_access_token(account_id, false)
            .await?;
        let attempt = self
            .post_skin_multipart(&token, png_bytes, variant, cancel)
            .await;
        let profile = match attempt {
            Err(LauncherError::AuthSignInRequired) => {
                let (_, fresh) = self.ensure_microsoft_access_token(account_id, true).await?;
                self.post_skin_multipart(&fresh, png_bytes, variant, cancel)
                    .await?
            }
            other => other?,
        };
        let state = profile_to_state(profile, &account);
        self.apply_profile_state_to_account(account_id, &state)
            .await?;
        Ok(state)
    }

    /// Restores the account's active skin to Mojang's default skin.
    pub async fn reset_account_skin(
        &self,
        account_id: &str,
        cancel: &CancellationToken,
    ) -> Result<MinecraftProfileState> {
        let (_, token) = self
            .ensure_microsoft_access_token(account_id, false)
            .await?;
        let attempt = self.delete_active_skin(&token, cancel).await;
        match attempt {
            Err(LauncherError::AuthSignInRequired) => {
                let (_, fresh) = self.ensure_microsoft_access_token(account_id, true).await?;
                self.delete_active_skin(&fresh, cancel).await?;
            }
            other => other?,
        }
        self.fetch_profile_skins_and_capes(account_id, cancel).await
    }

    /// Equips one of the account's capes by ID, or removes the active cape if `cape_id` is `None`.
    pub async fn set_account_cape(
        &self,
        account_id: &str,
        cape_id: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<MinecraftProfileState> {
        let (account, token) = self
            .ensure_microsoft_access_token(account_id, false)
            .await?;
        let attempt = self.update_active_cape(&token, cape_id, cancel).await;
        let maybe_profile = match attempt {
            Err(LauncherError::AuthSignInRequired) => {
                let (_, fresh) = self.ensure_microsoft_access_token(account_id, true).await?;
                self.update_active_cape(&fresh, cape_id, cancel).await?
            }
            other => other?,
        };
        if let Some(profile) = maybe_profile {
            let state = profile_to_state(profile, &account);
            self.apply_profile_state_to_account(account_id, &state)
                .await?;
            Ok(state)
        } else {
            self.fetch_profile_skins_and_capes(account_id, cancel).await
        }
    }

    async fn get_full_profile_with_token(
        &self,
        mc_access_token: &str,
        cancel: &CancellationToken,
    ) -> Result<FullProfileResponse> {
        let req = self
            .http_client()
            .get(MC_PROFILE_URL)
            .bearer_auth(mc_access_token)
            .timeout(std::time::Duration::from_secs(15));
        let resp = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            res = req.send() => res.map_err(|err| map_network_error("fetch Minecraft profile", err))?,
        };
        check_mc_services_status(resp.status(), "fetch Minecraft profile")?;
        resp.json::<FullProfileResponse>()
            .await
            .map_err(|_| LauncherError::Auth("Invalid response from Minecraft Services.".into()))
    }

    async fn post_skin_multipart(
        &self,
        mc_access_token: &str,
        png_bytes: &[u8],
        variant: SkinVariant,
        cancel: &CancellationToken,
    ) -> Result<FullProfileResponse> {
        let boundary = format!("----CrabSkinBoundary{}", uuid::Uuid::new_v4().simple());
        let body = build_skin_multipart_body(&boundary, variant.api_value(), png_bytes);
        let content_type = format!("multipart/form-data; boundary={boundary}");

        let req = self
            .http_client()
            .post(MC_SKINS_URL)
            .bearer_auth(mc_access_token)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(body)
            .timeout(std::time::Duration::from_secs(20));
        let resp = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            res = req.send() => res.map_err(|err| map_network_error("upload skin", err))?,
        };
        check_mc_services_status(resp.status(), "upload skin")?;
        resp.json::<FullProfileResponse>()
            .await
            .map_err(|_| LauncherError::Auth("Invalid response after uploading skin.".into()))
    }

    async fn delete_active_skin(
        &self,
        mc_access_token: &str,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let req = self
            .http_client()
            .delete(MC_ACTIVE_SKIN_URL)
            .bearer_auth(mc_access_token)
            .timeout(std::time::Duration::from_secs(15));
        let resp = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            res = req.send() => res.map_err(|err| map_network_error("reset skin", err))?,
        };
        check_mc_services_status(resp.status(), "reset skin")?;
        Ok(())
    }

    async fn update_active_cape(
        &self,
        mc_access_token: &str,
        cape_id: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Option<FullProfileResponse>> {
        let req = match cape_id {
            Some(id) => self
                .http_client()
                .put(MC_ACTIVE_CAPE_URL)
                .bearer_auth(mc_access_token)
                .json(&serde_json::json!({ "capeId": id }))
                .timeout(std::time::Duration::from_secs(15)),
            None => self
                .http_client()
                .delete(MC_ACTIVE_CAPE_URL)
                .bearer_auth(mc_access_token)
                .timeout(std::time::Duration::from_secs(15)),
        };
        let resp = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            res = req.send() => res.map_err(|err| map_network_error("update cape", err))?,
        };
        check_mc_services_status(resp.status(), "update cape")?;
        if resp.status() == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        Ok(resp.json::<FullProfileResponse>().await.ok())
    }
}

fn build_skin_multipart_body(boundary: &str, variant: &str, png_bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(png_bytes.len() + 256);
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Disposition: form-data; name=\"variant\"\r\n\r\n");
    body.extend_from_slice(variant.as_bytes());
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: image/png\r\n\r\n");
    body.extend_from_slice(png_bytes);
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

fn check_mc_services_status(status: StatusCode, action: &str) -> Result<()> {
    if status.is_success() {
        return Ok(());
    }
    match status {
        StatusCode::UNAUTHORIZED => Err(LauncherError::AuthSignInRequired),
        StatusCode::FORBIDDEN => Err(LauncherError::Auth(format!(
            "Permission denied when trying to {action}. Please verify your Microsoft account permissions."
        ))),
        StatusCode::TOO_MANY_REQUESTS => Err(LauncherError::Auth(
            "Too many requests to Minecraft Services. Please wait a moment and try again.".into(),
        )),
        StatusCode::BAD_REQUEST => Err(LauncherError::Auth(format!(
            "Minecraft Services rejected the request to {action} (HTTP 400)."
        ))),
        _ => Err(LauncherError::Auth(format!(
            "Failed to {action} (HTTP {status})."
        ))),
    }
}

fn map_network_error(action: &str, err: reqwest::Error) -> LauncherError {
    if err.is_timeout() {
        LauncherError::Auth(format!(
            "Connection timed out while trying to {action}. Check your internet connection."
        ))
    } else if err.is_connect() {
        LauncherError::Auth(format!(
            "Could not connect to Minecraft Services to {action}. Check your internet connection."
        ))
    } else {
        LauncherError::Auth(format!("Network error while trying to {action}."))
    }
}

fn profile_to_state(
    profile: FullProfileResponse,
    fallback: &MinecraftAccount,
) -> MinecraftProfileState {
    let active_skin = profile
        .skins
        .iter()
        .find(|s| s.state.eq_ignore_ascii_case("ACTIVE"))
        .or_else(|| profile.skins.first());

    let active_skin_id = active_skin
        .map(|s| s.id.clone())
        .filter(|id| !id.is_empty());
    let active_skin_url = active_skin.map(|s| normalize_mojang_texture_url(&s.url));
    let active_skin_variant = active_skin
        .map(|s| SkinVariant::from_api(&s.variant))
        .unwrap_or(SkinVariant::Classic);

    let capes = profile
        .capes
        .into_iter()
        .map(|c| CapeInfo {
            id: c.id,
            alias: if c.alias.trim().is_empty() {
                "Cape".to_string()
            } else {
                c.alias
            },
            url: normalize_mojang_texture_url(&c.url),
            active: c.state.eq_ignore_ascii_case("ACTIVE"),
        })
        .collect();

    MinecraftProfileState {
        uuid: if profile.id.is_empty() {
            fallback.uuid.clone()
        } else {
            profile.id
        },
        username: if profile.name.is_empty() {
            fallback.username.clone()
        } else {
            profile.name
        },
        active_skin_id,
        active_skin_url,
        active_skin_variant,
        capes,
    }
}

fn normalize_mojang_texture_url(raw: &str) -> String {
    if let Ok(mut url) = reqwest::Url::parse(raw) {
        if url.host_str() == Some("textures.minecraft.net") && url.scheme() == "http" {
            let _ = url.set_scheme("https");
        }
        return url.into();
    }
    raw.to_string()
}

async fn download_texture_bytes(
    client: &Client,
    url: &str,
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    let req = client.get(url).timeout(std::time::Duration::from_secs(12));
    let mut resp = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
        res = req.send() => res.map_err(|err| map_network_error("download texture", err))?,
    };
    if !resp.status().is_success() {
        return Err(LauncherError::Auth(format!(
            "Failed to download texture (HTTP {}).",
            resp.status()
        )));
    }
    let mut bytes = Vec::new();
    loop {
        let chunk = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            c = resp.chunk() => c.map_err(|_| LauncherError::Auth("Connection interrupted while downloading texture.".into()))?,
        };
        match chunk {
            Some(data) => {
                if bytes.len() + data.len() > MAX_TEXTURE_BYTES {
                    return Err(LauncherError::Auth(
                        "The downloaded image exceeds the maximum allowed size (512 KiB).".into(),
                    ));
                }
                bytes.extend_from_slice(&data);
            }
            None => break,
        }
    }
    Ok(bytes)
}

async fn write_cache_atomic(path: &Path, bytes: &[u8]) {
    let path = path.to_path_buf();
    let bytes = bytes.to_vec();
    let _ = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            std::io::Write::write_all(&mut tmp, &bytes)?;
            tmp.persist(&path).map_err(|e| e.error)?;
        }
        Ok(())
    })
    .await;
}

fn sanitize_display_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "Skin".to_string()
    } else {
        cleaned
    }
}

fn unique_file_name(dir: &Path, display_name: &str) -> String {
    let slug: String = display_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    let base = if slug.trim_matches('_').is_empty() {
        "skin".to_string()
    } else {
        slug
    };
    let candidate = format!("{base}.png");
    if !dir.join(&candidate).exists() {
        return candidate;
    }
    for n in 2..=9999 {
        let numbered = format!("{base}-{n}.png");
        if !dir.join(&numbered).exists() {
            return numbered;
        }
    }
    format!("{base}-{}.png", uuid::Uuid::new_v4().simple())
}

/// Minimal RFC 4648 base64 decoder (for Mojang sessionserver `textures` property).
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

pub fn is_valid_microsoft_account(account: &MinecraftAccount) -> bool {
    account.kind == AccountKind::Microsoft && !account.uuid.trim().is_empty()
}

/// Manages local custom cape PNGs stored in `paths.data_dir.join("capes")` for offline accounts.
#[derive(Clone)]
pub struct CapeLibrary {
    paths: AppPaths,
}

impl CapeLibrary {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    pub fn capes_dir(&self) -> PathBuf {
        self.paths.data_dir.join("capes")
    }

    fn index_file(&self) -> PathBuf {
        self.capes_dir().join("library.json")
    }

    pub fn cape_file_path(&self, entry: &LocalCapeEntry) -> PathBuf {
        self.capes_dir().join(&entry.file_name)
    }

    pub async fn load_entries(&self) -> Result<Vec<LocalCapeEntry>> {
        let dir = self.capes_dir();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|source| LauncherError::Io {
                path: dir.clone(),
                source,
            })?;

        let mut stored = match read_json::<CapeLibraryFile>(&self.index_file()).await {
            Ok(file) => file.capes,
            Err(LauncherError::Io { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                Vec::new()
            }
            Err(_) => Vec::new(),
        };

        let mut changed = false;
        let mut valid = Vec::with_capacity(stored.len());
        let mut known_files = HashSet::new();

        for mut entry in stored.drain(..) {
            let path = dir.join(&entry.file_name);
            let Ok(bytes) = tokio::fs::read(&path).await else {
                changed = true;
                continue;
            };
            if entry.sha256.is_empty() || entry.width == 0 || entry.height == 0 {
                match decode_cape_png(&bytes) {
                    Ok(img) => {
                        entry.sha256 = sha256_hex(&bytes);
                        entry.width = img.width();
                        entry.height = img.height();
                        changed = true;
                    }
                    _ => {
                        changed = true;
                        continue;
                    }
                }
            }
            known_files.insert(entry.file_name.clone());
            valid.push(entry);
        }

        let mut rd = tokio::fs::read_dir(&dir)
            .await
            .map_err(|source| LauncherError::Io {
                path: dir.clone(),
                source,
            })?;
        while let Ok(Some(item)) = rd.next_entry().await {
            let path = item.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !ext.eq_ignore_ascii_case("png") {
                continue;
            }
            let Some(file_name) = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToOwned::to_owned)
            else {
                continue;
            };
            if known_files.contains(&file_name) {
                continue;
            }
            if let Ok(bytes) = tokio::fs::read(&path).await
                && let Ok(img) = decode_cape_png(&bytes)
            {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Cape")
                    .to_string();
                valid.push(LocalCapeEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: stem,
                    file_name: file_name.clone(),
                    sha256: sha256_hex(&bytes),
                    width: img.width(),
                    height: img.height(),
                    created_at: Some(Utc::now()),
                });
                known_files.insert(file_name);
                changed = true;
            }
        }

        if changed {
            let _ = self.save_entries(&valid).await;
        }
        Ok(valid)
    }

    async fn save_entries(&self, entries: &[LocalCapeEntry]) -> Result<()> {
        let file = CapeLibraryFile {
            capes: entries.to_vec(),
        };
        write_json_atomic(&self.index_file(), &file).await
    }

    pub async fn import_from_file(&self, source_path: &Path) -> Result<LocalCapeEntry> {
        let bytes = tokio::fs::read(source_path)
            .await
            .map_err(|source| LauncherError::Io {
                path: source_path.to_path_buf(),
                source,
            })?;
        let img = decode_cape_png(&bytes)?;
        let hash = sha256_hex(&bytes);
        let dir = self.capes_dir();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|source| LauncherError::Io {
                path: dir.clone(),
                source,
            })?;

        let mut entries = self.load_entries().await?;
        let raw_name = source_path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Imported Cape");
        let clean_name = sanitize_display_name(raw_name);
        let file_name = unique_file_name(&dir, &clean_name);
        let dest = dir.join(&file_name);

        let bytes_owned = bytes.clone();
        let dest_clone = dest.clone();
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            let parent = dest_clone.parent().unwrap_or_else(|| Path::new("."));
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            std::io::Write::write_all(&mut tmp, &bytes_owned)?;
            tmp.persist(&dest_clone).map_err(|e| e.error)?;
            Ok(())
        })
        .await
        .map_err(|_| LauncherError::Auth("Could not write cape file.".into()))?
        .map_err(|source| LauncherError::Io { path: dest, source })?;

        let entry = LocalCapeEntry {
            id: uuid::Uuid::new_v4().to_string(),
            name: clean_name,
            file_name,
            sha256: hash,
            width: img.width(),
            height: img.height(),
            created_at: Some(Utc::now()),
        };
        entries.push(entry.clone());
        self.save_entries(&entries).await?;
        Ok(entry)
    }
}

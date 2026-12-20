use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use image::RgbaImage;
use serde::Deserialize;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::error::{LauncherError, Result};
use crate::platform::paths::AppPaths;

const MOSAICARY_API_BASE: &str = "https://mosaicary.com/api/skins";
pub const MOSAICARY_CREDIT_URL: &str = "https://mosaicary.com/skins";
pub const MOSAICARY_PAGE_SIZE: u32 = 24;
pub const MAX_CONCURRENT_THUMB_FETCHES: usize = 4;
pub const MAX_MEMORY_THUMB_ENTRIES: usize = 48;
pub const MAX_MEMORY_SKIN_ENTRIES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MosaicaryQuery {
    pub search: String,
    pub sort: String,
    pub arms: String,
    pub category: String,
    pub size: String,
    pub page: u32,
    pub per: u32,
}

impl Default for MosaicaryQuery {
    fn default() -> Self {
        Self {
            search: String::new(),
            sort: "popular".to_string(),
            arms: String::new(),
            category: String::new(),
            size: "64".to_string(),
            page: 1,
            per: MOSAICARY_PAGE_SIZE,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct MosaicarySkinItem {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub by: Option<String>,
    pub picture: String,
    pub png: String,
    #[serde(default)]
    pub page: String,
    #[serde(default = "default_arms")]
    pub arms: String,
    #[serde(default = "default_dim")]
    pub width: u32,
    #[serde(default = "default_dim")]
    pub height: u32,
    #[serde(default)]
    pub hd: bool,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub likes: u64,
    #[serde(default)]
    pub downloads: u64,
}

fn default_arms() -> String {
    "classic".to_string()
}

fn default_dim() -> u32 {
    64
}

#[derive(Debug, Clone)]
pub struct MosaicaryPage {
    pub total: u64,
    pub page: u32,
    pub pages: u32,
    pub has_next: bool,
    pub skins: Vec<MosaicarySkinItem>,
}

#[derive(Debug, Deserialize)]
struct MosaicaryApiResponse {
    #[serde(default)]
    total: u64,
    #[serde(default = "default_page")]
    page: u32,
    #[serde(default)]
    pages: u32,
    #[serde(default)]
    next: Option<String>,
    #[serde(default)]
    skins: Vec<MosaicarySkinItem>,
}

fn default_page() -> u32 {
    1
}

/// Strictly bounded LRU cache for decoded thumbnails or raw skin textures.
pub struct BoundedImageCache<T> {
    capacity: usize,
    entries: HashMap<String, T>,
    order: VecDeque<String>,
}

impl<T> BoundedImageCache<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: HashMap::with_capacity(capacity.min(64)),
            order: VecDeque::with_capacity(capacity.min(64)),
        }
    }

    pub fn get(&mut self, key: &str) -> Option<&T> {
        if self.entries.contains_key(key) {
            if let Some(pos) = self.order.iter().position(|k| k == key) {
                self.order.remove(pos);
            }
            self.order.push_back(key.to_string());
            self.entries.get(key)
        } else {
            None
        }
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn insert(&mut self, key: String, value: T) {
        if self.entries.contains_key(&key) {
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
        } else if self.entries.len() >= self.capacity
            && let Some(oldest) = self.order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, value);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.order.clear();
        self.order.shrink_to_fit();
    }
}

pub struct MosaicaryClient {
    http: reqwest::Client,
    paths: AppPaths,
    thumb_semaphore: Arc<Semaphore>,
}

impl MosaicaryClient {
    pub fn new(http: reqwest::Client, paths: AppPaths) -> Self {
        Self {
            http,
            paths,
            thumb_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_THUMB_FETCHES)),
        }
    }

    fn thumb_cache_dir(&self) -> PathBuf {
        self.paths.cache_dir.join("mosaicary").join("thumbs")
    }

    fn skin_cache_dir(&self) -> PathBuf {
        self.paths.cache_dir.join("mosaicary").join("skins")
    }

    fn safe_cache_key(id: &str) -> String {
        id.chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(64)
            .collect()
    }

    pub async fn fetch_catalogue(
        &self,
        query: &MosaicaryQuery,
        cancel: &CancellationToken,
    ) -> Result<MosaicaryPage> {
        if cancel.is_cancelled() {
            return Err(LauncherError::Cancelled);
        }

        let mut url = reqwest::Url::parse(MOSAICARY_API_BASE)
            .map_err(|e| LauncherError::Auth(format!("Invalid Mosaicary URL: {e}")))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("page", &query.page.max(1).to_string());
            pairs.append_pair("per", &query.per.clamp(1, 48).to_string());
            if !query.sort.is_empty() {
                pairs.append_pair("sort", &query.sort);
            }
            let trimmed_q = query.search.trim();
            if !trimmed_q.is_empty() {
                pairs.append_pair("q", trimmed_q);
            }
            if !query.arms.is_empty() {
                pairs.append_pair("arms", &query.arms);
            }
            if !query.category.is_empty() {
                pairs.append_pair("category", &query.category);
            }
            if !query.size.is_empty() {
                pairs.append_pair("size", &query.size);
            }
        }

        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            res = self.http.get(url).send() => res.map_err(|e| LauncherError::Auth(format!("Mosaicary request failed: {e}")))?,
        };

        let status = resp.status();
        if !status.is_success() {
            if status.as_u16() == 429 {
                return Err(LauncherError::Auth(
                    "Mosaicary rate limit reached. Please wait a moment and try again.".into(),
                ));
            }
            return Err(LauncherError::Auth(format!(
                "Mosaicary API returned HTTP {}",
                status.as_u16()
            )));
        }

        let parsed: MosaicaryApiResponse = tokio::select! {
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            res = resp.json() => res.map_err(|e| LauncherError::Auth(format!("Failed to parse Mosaicary response: {e}")))?,
        };

        Ok(MosaicaryPage {
            total: parsed.total,
            page: parsed.page,
            pages: parsed.pages,
            has_next: parsed.next.is_some() && parsed.page < parsed.pages,
            skins: parsed.skins,
        })
    }

    /// Fetches and decodes a static thumbnail image (`picture`), using disk cache + semaphore.
    pub async fn fetch_thumbnail(
        &self,
        skin_id: &str,
        url: &str,
        cancel: &CancellationToken,
    ) -> Result<RgbaImage> {
        if cancel.is_cancelled() {
            return Err(LauncherError::Cancelled);
        }

        let _permit = tokio::select! {
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            p = self.thumb_semaphore.clone().acquire_owned() => p.map_err(|_| LauncherError::Cancelled)?,
        };

        let cache_dir = self.thumb_cache_dir();
        let cache_file = cache_dir.join(format!("{}.png", Self::safe_cache_key(skin_id)));

        let bytes = if let Ok(cached) = tokio::fs::read(&cache_file).await
            && !cached.is_empty()
        {
            cached
        } else {
            let resp = tokio::select! {
                _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
                res = self.http.get(url).send() => res.map_err(|e| LauncherError::Auth(format!("Thumbnail request failed: {e}")))?,
            };
            if !resp.status().is_success() {
                return Err(LauncherError::Auth(format!(
                    "Thumbnail HTTP {}",
                    resp.status().as_u16()
                )));
            }
            let data = tokio::select! {
                _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
                res = resp.bytes() => res.map_err(|e| LauncherError::Auth(format!("Thumbnail read failed: {e}")))?,
            };
            let vec = data.to_vec();
            let _ = tokio::fs::create_dir_all(&cache_dir).await;
            let _ = tokio::fs::write(&cache_file, &vec).await;
            vec
        };

        if cancel.is_cancelled() {
            return Err(LauncherError::Cancelled);
        }

        // Decode and downscale to a compact thumbnail (max 128px) on a blocking thread
        tokio::task::spawn_blocking(move || -> Result<RgbaImage> {
            let dyn_img = image::load_from_memory(&bytes)
                .map_err(|e| LauncherError::Auth(format!("Thumbnail decode failed: {e}")))?;
            let resized = if dyn_img.width() > 128 || dyn_img.height() > 128 {
                dyn_img.thumbnail(128, 128)
            } else {
                dyn_img
            };
            Ok(resized.to_rgba8())
        })
        .await
        .map_err(|_| LauncherError::Cancelled)?
    }

    /// Fetches raw skin PNG bytes (for the single 3D preview and downloading to Skin Library).
    pub async fn fetch_skin_png(
        &self,
        skin_id: &str,
        url: &str,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>> {
        if cancel.is_cancelled() {
            return Err(LauncherError::Cancelled);
        }

        let cache_dir = self.skin_cache_dir();
        let cache_file = cache_dir.join(format!("{}.png", Self::safe_cache_key(skin_id)));

        if let Ok(cached) = tokio::fs::read(&cache_file).await
            && !cached.is_empty()
        {
            return Ok(cached);
        }

        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            res = self.http.get(url).send() => res.map_err(|e| LauncherError::Auth(format!("Skin PNG request failed: {e}")))?,
        };
        if !resp.status().is_success() {
            return Err(LauncherError::Auth(format!(
                "Skin PNG HTTP {}",
                resp.status().as_u16()
            )));
        }
        let data = tokio::select! {
            _ = cancel.cancelled() => return Err(LauncherError::Cancelled),
            res = resp.bytes() => res.map_err(|e| LauncherError::Auth(format!("Skin PNG read failed: {e}")))?,
        };
        let vec = data.to_vec();
        let _ = tokio::fs::create_dir_all(&cache_dir).await;
        let _ = tokio::fs::write(&cache_file, &vec).await;
        Ok(vec)
    }
}

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use futures_util::stream::{self, StreamExt};
use reqwest::Client;
use serde::Deserialize;
use sha1::{Digest, Sha1};
use tokio::io::AsyncWriteExt;

use crate::{
    core::{
        components::model::{ModloaderKind, ModloaderSpec},
        mods::platform::ModProjectDetails,
    },
    error::{LauncherError, Result},
};

const FTB_API_BASE: &str = "https://api.feed-the-beast.com/v1/modpacks";
const FTB_USER_AGENT: &str = concat!("CrabMC/", env!("CARGO_PKG_VERSION"));
const FTB_CACHE_TTL: Duration = Duration::from_secs(300);
const FTB_MAX_PACK_CACHE: usize = 64;
const FTB_MAX_ID_CACHE: usize = 16;

type FtbIdCacheMap = HashMap<String, (Instant, Vec<u64>)>;
type FtbPackCacheMap = HashMap<u64, (Instant, FtbPackSummary)>;

fn ftb_id_cache() -> &'static Mutex<FtbIdCacheMap> {
    static CACHE: OnceLock<Mutex<FtbIdCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn ftb_pack_cache() -> &'static Mutex<FtbPackCacheMap> {
    static CACHE: OnceLock<Mutex<FtbPackCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Releases in-memory FTB catalog and pack metadata caches when the catalog window closes.
pub fn clear_memory_caches() {
    if let Ok(mut guard) = ftb_id_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
    if let Ok(mut guard) = ftb_pack_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
}

#[derive(Debug, Clone)]
pub struct FtbPackSummary {
    pub id: u64,
    pub name: String,
    pub synopsis: String,
    pub description: String,
    pub author: String,
    pub installs: u64,
    pub icon_url: Option<String>,
    pub homepage_url: String,
    pub versions: Vec<FtbVersionSummary>,
}

#[derive(Debug, Clone)]
pub struct FtbVersionSummary {
    pub id: u64,
    pub name: String,
    pub release_type: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct FtbVersionManifest {
    pub pack_id: u64,
    pub version_id: u64,
    pub name: String,
    pub minecraft_version: String,
    pub modloader: Option<ModloaderSpec>,
    pub files: Vec<FtbManifestFile>,
}

#[derive(Debug, Clone)]
pub struct FtbManifestFile {
    pub rel_path: String,
    pub name: String,
    pub url: String,
    pub sha1: Option<String>,
    pub size: u64,
    pub curseforge_file_id: Option<u64>,
    pub curseforge_project_id: Option<u64>,
}

#[derive(Deserialize)]
struct FtbSearchResponse {
    #[serde(default)]
    packs: Vec<u64>,
}

#[derive(Deserialize)]
struct FtbPackResponse {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    synopsis: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    installs: u64,
    #[serde(default)]
    authors: Vec<FtbAuthor>,
    #[serde(default)]
    art: Vec<FtbArt>,
    #[serde(default)]
    versions: Vec<FtbVersionRef>,
}

#[derive(Deserialize)]
struct FtbAuthor {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct FtbArt {
    #[serde(default)]
    url: String,
    #[serde(rename = "type", default)]
    kind: String,
}

#[derive(Deserialize)]
struct FtbVersionRef {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    targets: Vec<FtbTarget>,
}

#[derive(Deserialize)]
struct FtbTarget {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(rename = "type", default)]
    kind: String,
}

#[derive(Deserialize)]
struct FtbVersionDetailResponse {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    targets: Vec<FtbTarget>,
    #[serde(default)]
    files: Vec<FtbFileEntry>,
}

#[derive(Deserialize)]
struct FtbFileEntry {
    #[serde(default)]
    path: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    sha1: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    serveronly: bool,
    #[serde(default)]
    curseforge: Option<FtbCurseForgeRef>,
}

#[derive(Deserialize)]
struct FtbCurseForgeRef {
    project: u64,
    file: u64,
}

fn ftb_err(msg: impl std::fmt::Display) -> LauncherError {
    LauncherError::Launch(format!("FTB API: {msg}"))
}

async fn get_json<T: for<'de> Deserialize<'de>>(client: &Client, url: &str) -> Result<T> {
    let resp = client
        .get(url)
        .header(reqwest::header::USER_AGENT, FTB_USER_AGENT)
        .send()
        .await
        .map_err(|e| ftb_err(e.without_url()))?
        .error_for_status()
        .map_err(|e| ftb_err(e.without_url()))?;
    resp.json::<T>().await.map_err(|e| ftb_err(e.without_url()))
}

pub async fn fetch_pack(client: &Client, pack_id: u64) -> Result<FtbPackSummary> {
    if let Ok(guard) = ftb_pack_cache().lock()
        && let Some((ts, cached)) = guard.get(&pack_id)
        && ts.elapsed() < FTB_CACHE_TTL
    {
        return Ok(cached.clone());
    }
    let url = format!("{FTB_API_BASE}/public/modpack/{pack_id}");
    let raw: FtbPackResponse = get_json(client, &url).await?;
    let icon_url = raw
        .art
        .iter()
        .find(|a| a.kind.eq_ignore_ascii_case("square") && !a.url.is_empty())
        .or_else(|| raw.art.iter().find(|a| !a.url.is_empty()))
        .map(|a| a.url.clone());
    let author = raw
        .authors
        .first()
        .map(|a| a.name.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "FTB Team".to_string());
    let mut versions: Vec<FtbVersionSummary> = raw
        .versions
        .into_iter()
        .map(|v| {
            let mut game_versions = Vec::new();
            let mut loaders = Vec::new();
            for t in &v.targets {
                if t.name.eq_ignore_ascii_case("minecraft") || t.kind.eq_ignore_ascii_case("game") {
                    if !t.version.is_empty() {
                        game_versions.push(t.version.clone());
                    }
                } else if t.kind.eq_ignore_ascii_case("modloader") && !t.name.is_empty() {
                    loaders.push(t.name.to_ascii_lowercase());
                }
            }
            FtbVersionSummary {
                id: v.id,
                name: if v.name.is_empty() {
                    format!("v{}", v.id)
                } else {
                    v.name
                },
                release_type: if v.kind.is_empty() {
                    "release".to_string()
                } else {
                    v.kind.to_ascii_lowercase()
                },
                game_versions,
                loaders,
            }
        })
        .collect();
    versions.sort_by_key(|a| std::cmp::Reverse(a.id));

    let summary = FtbPackSummary {
        id: raw.id,
        name: raw.name,
        synopsis: raw.synopsis,
        description: raw.description,
        author,
        installs: raw.installs,
        icon_url,
        homepage_url: format!("https://www.feed-the-beast.com/modpacks/{}", raw.id),
        versions,
    };
    if let Ok(mut guard) = ftb_pack_cache().lock() {
        guard.retain(|_, (ts, _)| ts.elapsed() < FTB_CACHE_TTL);
        if guard.len() >= FTB_MAX_PACK_CACHE
            && let Some(oldest_key) = guard.iter().min_by_key(|(_, (ts, _))| *ts).map(|(k, _)| *k)
        {
            guard.remove(&oldest_key);
        }
        guard.insert(pack_id, (Instant::now(), summary.clone()));
    }
    Ok(summary)
}

async fn fetch_catalog_ids(client: &Client, query: &str) -> Result<Vec<u64>> {
    let key = query.trim().to_ascii_lowercase();
    if let Ok(guard) = ftb_id_cache().lock()
        && let Some((ts, ids)) = guard.get(&key)
        && ts.elapsed() < FTB_CACHE_TTL
    {
        return Ok(ids.clone());
    }

    let url = if key.is_empty() {
        format!("{FTB_API_BASE}/public/modpack/popular/installs/500")
    } else {
        let mut parsed = reqwest::Url::parse(&format!("{FTB_API_BASE}/public/modpack/search/500"))
            .map_err(ftb_err)?;
        parsed.query_pairs_mut().append_pair("term", query.trim());
        parsed.to_string()
    };

    let resp: FtbSearchResponse = get_json(client, &url).await?;
    let mut seen = HashSet::with_capacity(resp.packs.len());
    let mut deduped = Vec::with_capacity(resp.packs.len());
    for id in resp.packs {
        if seen.insert(id) {
            deduped.push(id);
        }
    }

    if let Ok(mut guard) = ftb_id_cache().lock() {
        guard.retain(|_, (ts, _)| ts.elapsed() < FTB_CACHE_TTL);
        if guard.len() >= FTB_MAX_ID_CACHE
            && let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest_key);
        }
        guard.insert(key, (Instant::now(), deduped.clone()));
    }
    Ok(deduped)
}

pub async fn search_modpacks(
    client: &Client,
    query: &str,
    offset: usize,
    limit: usize,
) -> Result<(Vec<FtbPackSummary>, usize)> {
    let all_ids = fetch_catalog_ids(client, query).await?;
    let total = all_ids.len();
    let slice: Vec<u64> = all_ids.into_iter().skip(offset).take(limit).collect();

    let results: Vec<Option<FtbPackSummary>> = stream::iter(slice)
        .map(|id| {
            let c = client.clone();
            async move { fetch_pack(&c, id).await.ok() }
        })
        .buffered(6)
        .collect()
        .await;

    let packs: Vec<FtbPackSummary> = results.into_iter().flatten().collect();
    Ok((packs, total))
}

pub async fn fetch_project_details(client: &Client, pack_id: &str) -> Result<ModProjectDetails> {
    let id: u64 = pack_id
        .trim()
        .parse()
        .map_err(|_| ftb_err("Invalid FTB modpack ID"))?;
    let pack = fetch_pack(client, id).await?;
    let body = if pack.description.trim().is_empty() {
        pack.synopsis.clone()
    } else {
        pack.description.clone()
    };
    Ok(ModProjectDetails {
        body_markdown: body,
        issues_url: None,
        source_url: None,
        discord_url: None,
        wiki_url: None,
    })
}

pub async fn fetch_version_manifest(
    client: &Client,
    pack_id: u64,
    version_id: u64,
) -> Result<FtbVersionManifest> {
    let url = format!("{FTB_API_BASE}/public/modpack/{pack_id}/{version_id}");
    let raw: FtbVersionDetailResponse = get_json(client, &url).await?;

    let mut minecraft_version = String::new();
    let mut modloader: Option<ModloaderSpec> = None;
    for t in &raw.targets {
        let name_lower = t.name.to_ascii_lowercase();
        if name_lower == "minecraft" || t.kind.eq_ignore_ascii_case("game") {
            minecraft_version = t.version.clone();
        } else if t.kind.eq_ignore_ascii_case("modloader") {
            let kind = match name_lower.as_str() {
                "forge" => Some(ModloaderKind::Forge),
                "neoforge" => Some(ModloaderKind::NeoForge),
                "fabric" => Some(ModloaderKind::Fabric),
                "quilt" => Some(ModloaderKind::Quilt),
                _ => None,
            };
            if let Some(kind) = kind {
                modloader = Some(ModloaderSpec {
                    kind,
                    version: t.version.clone(),
                });
            }
        }
    }

    if minecraft_version.is_empty() {
        return Err(ftb_err(
            "FTB modpack version manifest does not specify a Minecraft version.",
        ));
    }

    let files = raw
        .files
        .into_iter()
        .filter(|f| !f.serveronly && !f.name.is_empty())
        .map(|f| {
            let clean_dir = f
                .path
                .trim_start_matches("./")
                .trim_start_matches('/')
                .trim_end_matches('/');
            let rel_path = if clean_dir.is_empty() {
                f.name.clone()
            } else {
                format!("{clean_dir}/{}", f.name)
            };
            FtbManifestFile {
                rel_path,
                name: f.name,
                url: f.url,
                sha1: (!f.sha1.trim().is_empty()).then_some(f.sha1),
                size: f.size,
                curseforge_file_id: f.curseforge.as_ref().map(|c| c.file),
                curseforge_project_id: f.curseforge.as_ref().map(|c| c.project),
            }
        })
        .collect();

    Ok(FtbVersionManifest {
        pack_id,
        version_id: raw.id,
        name: raw.name,
        minecraft_version,
        modloader,
        files,
    })
}

pub async fn download_ftb_file(
    client: &Client,
    url: &str,
    expected_sha1: Option<&str>,
    dest: &Path,
) -> Result<()> {
    let parsed = reqwest::Url::parse(url).map_err(ftb_err)?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err(ftb_err("Unsupported FTB file URL scheme."));
    }
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(ftb_err)?;
    }
    let mut resp = client
        .get(parsed)
        .header(reqwest::header::USER_AGENT, FTB_USER_AGENT)
        .send()
        .await
        .map_err(|e| ftb_err(e.without_url()))?
        .error_for_status()
        .map_err(|e| ftb_err(e.without_url()))?;

    let tmp_path = dest.with_extension("crabtmp");
    let mut file = tokio::fs::File::create(&tmp_path).await.map_err(ftb_err)?;
    let mut hasher = Sha1::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| ftb_err(e.without_url()))? {
        if expected_sha1.is_some() {
            hasher.update(&chunk);
        }
        file.write_all(&chunk).await.map_err(ftb_err)?;
    }
    file.flush().await.map_err(ftb_err)?;
    drop(file);

    if let Some(expected) = expected_sha1 {
        let actual = format!("{:x}", hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected.trim()) {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(ftb_err(format!(
                "SHA-1 mismatch for {}: expected {}, got {}",
                dest.display(),
                expected,
                actual
            )));
        }
    }

    tokio::fs::rename(&tmp_path, dest).await.map_err(ftb_err)?;
    Ok(())
}

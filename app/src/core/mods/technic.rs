use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use futures_util::stream::{self, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Deserializer};
use tokio::io::AsyncWriteExt;

use crate::{
    core::mods::platform::ModProjectDetails,
    error::{LauncherError, Result},
};

const TECHNIC_API_BASE: &str = "https://api.technicpack.net";
const TECHNIC_BUILD_PARAM: &str = "crabmc";
const TECHNIC_USER_AGENT: &str = concat!("CrabMC/", env!("CARGO_PKG_VERSION"));
const TECHNIC_CACHE_TTL: Duration = Duration::from_secs(300);
const TECHNIC_MAX_PACK_CACHE: usize = 64;
const TECHNIC_MAX_SEARCH_CACHE: usize = 16;

type TechnicSearchCacheMap = HashMap<String, (Instant, Vec<TechnicSearchEntry>)>;
type TechnicPackCacheMap = HashMap<String, (Instant, TechnicPackSummary)>;

fn technic_search_cache() -> &'static Mutex<TechnicSearchCacheMap> {
    static CACHE: OnceLock<Mutex<TechnicSearchCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn technic_pack_cache() -> &'static Mutex<TechnicPackCacheMap> {
    static CACHE: OnceLock<Mutex<TechnicPackCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Releases in-memory Technic search and modpack metadata caches when the catalog window closes.
pub fn clear_memory_caches() {
    if let Ok(mut guard) = technic_search_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
    if let Ok(mut guard) = technic_pack_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

#[derive(Debug, Clone)]
pub struct TechnicPackSummary {
    pub slug: String,
    pub display_name: String,
    pub author: String,
    pub description: String,
    pub minecraft: String,
    pub version: String,
    pub downloads: u64,
    pub icon_url: Option<String>,
    pub homepage_url: String,
    pub direct_zip_url: Option<String>,
    pub solder_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TechnicBuildInfo {
    pub build_id: String,
    pub label: String,
    pub is_recommended: bool,
    pub direct_zip_url: Option<String>,
    pub solder_url: Option<String>,
    pub minecraft: String,
}

#[derive(Debug, Clone)]
pub struct TechnicSolderBuild {
    pub minecraft: String,
    pub forge: Option<String>,
    pub mods: Vec<TechnicSolderMod>,
}

#[derive(Debug, Clone)]
pub struct TechnicSolderMod {
    pub name: String,
    pub version: String,
    pub md5: Option<String>,
    pub url: String,
}

#[derive(Deserialize)]
struct TechnicApiError {
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize)]
struct TechnicSearchResponse {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    modpacks: Vec<TechnicSearchEntry>,
}

#[derive(Clone, Deserialize)]
struct TechnicSearchEntry {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    slug: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    name: String,
    #[serde(rename = "iconUrl", default)]
    icon_url: Option<String>,
}

#[derive(Deserialize)]
struct TechnicPackDetailResponse {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    name: String,
    #[serde(
        rename = "displayName",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    display_name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    user: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    description: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    version: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    minecraft: String,
    #[serde(default)]
    solder: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    installs: u64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    downloads: u64,
    #[serde(default)]
    icon: Option<TechnicMediaAsset>,
    #[serde(rename = "platformUrl", default)]
    platform_url: Option<String>,
}

#[derive(Deserialize)]
struct TechnicMediaAsset {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    url: String,
}

#[derive(Deserialize)]
struct SolderPackResponse {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    recommended: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    builds: Vec<String>,
}

#[derive(Deserialize)]
struct SolderBuildResponse {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    minecraft: String,
    #[serde(default)]
    forge: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    mods: Vec<SolderModEntry>,
}

#[derive(Deserialize)]
struct SolderModEntry {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    version: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    md5: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    url: String,
}

fn technic_err(msg: impl std::fmt::Display) -> LauncherError {
    LauncherError::Launch(format!("Technic API: {msg}"))
}

fn decode_technic_json<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T> {
    if let Ok(err_body) = serde_json::from_slice::<TechnicApiError>(bytes)
        && let Some(msg) = err_body.error.filter(|s| !s.trim().is_empty())
    {
        return Err(technic_err(msg));
    }
    serde_json::from_slice::<T>(bytes)
        .map_err(|e| technic_err(format!("invalid JSON payload ({e})")))
}

async fn get_json<T: for<'de> Deserialize<'de>>(client: &Client, url: &str) -> Result<T> {
    let resp = client
        .get(url)
        .header(reqwest::header::USER_AGENT, TECHNIC_USER_AGENT)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|e| technic_err(e.without_url()))?;

    let status = resp.status();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    if !status.is_success() {
        return Err(technic_err(format!("HTTP {}", status.as_u16())));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| technic_err(e.without_url()))?;

    if !content_type.is_empty()
        && !content_type.contains("json")
        && !bytes
            .iter()
            .skip_while(|b| b.is_ascii_whitespace())
            .take(1)
            .eq(b"{")
    {
        return Err(technic_err(format!(
            "unexpected non-JSON response ({content_type})"
        )));
    }

    decode_technic_json(&bytes)
}

pub async fn fetch_pack(client: &Client, slug: &str) -> Result<TechnicPackSummary> {
    let clean_slug = slug.trim();
    if clean_slug.is_empty()
        || !clean_slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(technic_err("Invalid Technic modpack slug."));
    }
    let cache_key = clean_slug.to_ascii_lowercase();
    if let Ok(guard) = technic_pack_cache().lock()
        && let Some((ts, cached)) = guard.get(&cache_key)
        && ts.elapsed() < TECHNIC_CACHE_TTL
    {
        return Ok(cached.clone());
    }
    let url = format!("{TECHNIC_API_BASE}/modpack/{clean_slug}?build={TECHNIC_BUILD_PARAM}");
    let raw: TechnicPackDetailResponse = get_json(client, &url).await?;
    let slug_out = if raw.name.is_empty() {
        clean_slug.to_string()
    } else {
        raw.name
    };
    let display_name = if raw.display_name.is_empty() {
        slug_out.clone()
    } else {
        raw.display_name
    };
    let icon_url = raw
        .icon
        .map(|i| i.url)
        .filter(|u| !u.trim().is_empty() && u.starts_with("http"));
    let homepage_url = raw
        .platform_url
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| format!("https://www.technicpack.net/modpack/{slug_out}"));
    let direct_zip_url = raw.url.filter(|u| !u.trim().is_empty());
    let solder_url = raw
        .solder
        .filter(|u| !u.trim().is_empty())
        .map(|u| u.trim_end_matches('/').to_string());

    let summary = TechnicPackSummary {
        slug: slug_out,
        display_name,
        author: raw.user,
        description: raw.description,
        minecraft: raw.minecraft,
        version: raw.version,
        downloads: raw.installs.max(raw.downloads),
        icon_url,
        homepage_url,
        direct_zip_url,
        solder_url,
    };
    if let Ok(mut guard) = technic_pack_cache().lock() {
        guard.retain(|_, (ts, _)| ts.elapsed() < TECHNIC_CACHE_TTL);
        if guard.len() >= TECHNIC_MAX_PACK_CACHE
            && let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest_key);
        }
        guard.insert(cache_key, (Instant::now(), summary.clone()));
    }
    Ok(summary)
}

async fn fetch_search_entries(client: &Client, query: &str) -> Result<Vec<TechnicSearchEntry>> {
    let trimmed = query.trim();
    let cache_key = trimmed.to_ascii_lowercase();
    if let Ok(guard) = technic_search_cache().lock()
        && let Some((ts, cached)) = guard.get(&cache_key)
        && ts.elapsed() < TECHNIC_CACHE_TTL
    {
        return Ok(cached.clone());
    }

    let url = if trimmed.is_empty() {
        format!("{TECHNIC_API_BASE}/trending?build={TECHNIC_BUILD_PARAM}")
    } else {
        let mut parsed =
            reqwest::Url::parse(&format!("{TECHNIC_API_BASE}/search")).map_err(technic_err)?;
        parsed
            .query_pairs_mut()
            .append_pair("q", trimmed)
            .append_pair("build", TECHNIC_BUILD_PARAM)
            .append_pair("limit", "50");
        parsed.to_string()
    };

    let resp: TechnicSearchResponse = get_json(client, &url).await?;
    let mut seen = HashSet::with_capacity(resp.modpacks.len());
    let valid_entries: Vec<TechnicSearchEntry> = resp
        .modpacks
        .into_iter()
        .filter(|e| {
            let s = e.slug.trim();
            !s.is_empty() && seen.insert(s.to_ascii_lowercase())
        })
        .collect();

    if let Ok(mut guard) = technic_search_cache().lock() {
        guard.retain(|_, (ts, _)| ts.elapsed() < TECHNIC_CACHE_TTL);
        if guard.len() >= TECHNIC_MAX_SEARCH_CACHE
            && let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest_key);
        }
        guard.insert(cache_key, (Instant::now(), valid_entries.clone()));
    }
    Ok(valid_entries)
}

pub async fn search_modpacks(
    client: &Client,
    query: &str,
    offset: usize,
    limit: usize,
) -> Result<(Vec<TechnicPackSummary>, usize)> {
    let valid_entries = fetch_search_entries(client, query).await?;
    let total = valid_entries.len();
    let entries: Vec<TechnicSearchEntry> =
        valid_entries.into_iter().skip(offset).take(limit).collect();

    let fetched: Vec<TechnicPackSummary> = stream::iter(entries)
        .map(|entry| {
            let c = client.clone();
            async move {
                let fallback_icon = entry
                    .icon_url
                    .filter(|u| !u.trim().is_empty() && u.starts_with("http"));
                match fetch_pack(&c, &entry.slug).await {
                    Ok(mut pack) => {
                        if pack.icon_url.is_none() {
                            pack.icon_url = fallback_icon;
                        }
                        pack
                    }
                    Err(_) => TechnicPackSummary {
                        slug: entry.slug.clone(),
                        display_name: if entry.name.is_empty() {
                            entry.slug.clone()
                        } else {
                            entry.name
                        },
                        author: String::new(),
                        description: String::new(),
                        minecraft: String::new(),
                        version: String::new(),
                        downloads: 0,
                        icon_url: fallback_icon,
                        homepage_url: format!("https://www.technicpack.net/modpack/{}", entry.slug),
                        direct_zip_url: None,
                        solder_url: None,
                    },
                }
            }
        })
        .buffered(6)
        .collect()
        .await;

    Ok((fetched, total))
}

pub async fn fetch_project_details(client: &Client, slug: &str) -> Result<ModProjectDetails> {
    let pack = fetch_pack(client, slug).await?;
    Ok(ModProjectDetails {
        body_markdown: pack.description,
        issues_url: None,
        source_url: None,
        discord_url: None,
        wiki_url: None,
    })
}

pub async fn fetch_builds(client: &Client, slug: &str) -> Result<Vec<TechnicBuildInfo>> {
    let pack = fetch_pack(client, slug).await?;
    if let Some(solder) = pack.solder_url.as_deref() {
        let url = format!("{solder}/modpack/{}", pack.slug);
        if let Ok(solder_pack) = get_json::<SolderPackResponse>(client, &url).await {
            let mut builds: Vec<TechnicBuildInfo> = solder_pack
                .builds
                .into_iter()
                .rev()
                .filter(|b| !b.trim().is_empty())
                .map(|b| {
                    let is_rec =
                        !solder_pack.recommended.is_empty() && b == solder_pack.recommended;
                    let label = if is_rec {
                        format!("{b} (Recommended)")
                    } else {
                        b.clone()
                    };
                    TechnicBuildInfo {
                        build_id: b,
                        label,
                        is_recommended: is_rec,
                        direct_zip_url: None,
                        solder_url: Some(solder.to_string()),
                        minecraft: pack.minecraft.clone(),
                    }
                })
                .collect();
            if let Some(rec_idx) = builds.iter().position(|b| b.is_recommended) {
                let rec = builds.remove(rec_idx);
                builds.insert(0, rec);
            }
            if !builds.is_empty() {
                return Ok(builds);
            }
        }
    }

    if let Some(zip_url) = pack.direct_zip_url {
        let ver = if pack.version.is_empty() {
            "Latest".to_string()
        } else {
            pack.version
        };
        return Ok(vec![TechnicBuildInfo {
            build_id: ver.clone(),
            label: ver,
            is_recommended: true,
            direct_zip_url: Some(zip_url),
            solder_url: None,
            minecraft: pack.minecraft,
        }]);
    }

    Err(technic_err(
        "This Technic modpack does not expose a downloadable archive or Solder build.",
    ))
}

pub async fn fetch_solder_build(
    client: &Client,
    solder_url: &str,
    slug: &str,
    build: &str,
) -> Result<TechnicSolderBuild> {
    let base = solder_url.trim_end_matches('/');
    let url = format!("{base}/modpack/{slug}/{build}");
    let raw: SolderBuildResponse = get_json(client, &url).await?;
    let mods = raw
        .mods
        .into_iter()
        .filter(|m| !m.url.trim().is_empty())
        .map(|m| TechnicSolderMod {
            name: m.name,
            version: m.version,
            md5: (!m.md5.trim().is_empty()).then_some(m.md5),
            url: m.url,
        })
        .collect();
    Ok(TechnicSolderBuild {
        minecraft: raw.minecraft,
        forge: raw.forge.filter(|f| !f.trim().is_empty()),
        mods,
    })
}

pub async fn download_technic_archive(client: &Client, url: &str, dest: &Path) -> Result<()> {
    let parsed = reqwest::Url::parse(url).map_err(technic_err)?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err(technic_err("Unsupported Technic download URL scheme."));
    }
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(technic_err)?;
    }
    let mut resp = client
        .get(parsed)
        .header(reqwest::header::USER_AGENT, TECHNIC_USER_AGENT)
        .send()
        .await
        .map_err(|e| technic_err(e.without_url()))?
        .error_for_status()
        .map_err(|e| technic_err(e.without_url()))?;

    let tmp_path = dest.with_extension("crabtmp");
    let mut file = tokio::fs::File::create(&tmp_path)
        .await
        .map_err(technic_err)?;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| technic_err(e.without_url()))?
    {
        file.write_all(&chunk).await.map_err(technic_err)?;
    }
    file.flush().await.map_err(technic_err)?;
    drop(file);
    tokio::fs::rename(&tmp_path, dest)
        .await
        .map_err(technic_err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_trending_response_with_null_icon_url() {
        let payload = br#"{"modpacks":[
            {"id":"786294","name":"The Classic Pack","slug":"tc-redux","iconUrl":"https://cdn.technicpack.net/786294.png"},
            {"id":"999","name":"Null Icon Pack","slug":"null-icon-pack","iconUrl":null}
        ]}"#;
        let parsed: TechnicSearchResponse = decode_technic_json(payload).unwrap();
        assert_eq!(parsed.modpacks.len(), 2);
        assert_eq!(parsed.modpacks[0].slug, "tc-redux");
        assert!(parsed.modpacks[1].icon_url.is_none());
    }

    #[test]
    fn decodes_modpack_detail_with_null_url_and_installs() {
        let payload = br#"{
            "id": 552547,
            "name": "tekkitmain",
            "displayName": "Tekkit",
            "user": "sct",
            "url": null,
            "platformUrl": "https://www.technicpack.net/modpack/tekkitmain.552547",
            "minecraft": "1.6.4",
            "installs": 3742489,
            "description": "Tekkit pack",
            "version": "1.0",
            "solder": "https://solder.technicpack.net/api/",
            "icon": {"url": "https://cdn.technicpack.net/icon.png"}
        }"#;
        let parsed: TechnicPackDetailResponse = decode_technic_json(payload).unwrap();
        assert_eq!(parsed.display_name, "Tekkit");
        assert_eq!(parsed.installs, 3742489);
        assert!(parsed.url.is_none());
        assert_eq!(
            parsed.solder.as_deref(),
            Some("https://solder.technicpack.net/api/")
        );
    }

    #[test]
    fn decodes_solder_build_with_null_forge() {
        let payload = br#"{
            "minecraft": "1.6.4",
            "forge": null,
            "mods": [{"name":"ae","version":"1.0","md5":null,"url":"https://example.com/ae.zip"}]
        }"#;
        let parsed: SolderBuildResponse = decode_technic_json(payload).unwrap();
        assert_eq!(parsed.minecraft, "1.6.4");
        assert!(parsed.forge.is_none());
        assert_eq!(parsed.mods.len(), 1);
        assert_eq!(parsed.mods[0].md5, "");
    }

    #[test]
    fn surfaces_technic_api_error_object() {
        let payload = br#"{"error":"Modpack does not exist"}"#;
        let err = decode_technic_json::<TechnicPackDetailResponse>(payload)
            .err()
            .unwrap();
        assert!(err.to_string().contains("Modpack does not exist"));
    }
}

use crate::core::components::model::ModloaderKind;
use crate::core::mods::platform::{
    ContentKind, ModDependency, ModProjectDetails, ModProvider, ModRemoteVersion, ModSearchResult,
    ModSortBy, SearchFilters, CRAB_USER_AGENT, CURSEFORGE_API_BASE,
};
use crate::error::{LauncherError, Result};
use reqwest::Client;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const CURSEFORGE_GAME_ID_MINECRAFT: u32 = 432;
pub const CURSEFORGE_CLASS_MODPACKS: u32 = 4471;

const CACHE_TTL: Duration = Duration::from_secs(300);
const MAX_CACHE_ENTRIES: usize = 256;

/// Returns the CurseForge Core API key, prioritizing a custom key saved in the system keyring
/// (Settings -> Services), then runtime environment (`CURSEFORGE_API_KEY` / `CRAB_CURSEFORGE_API_KEY`),
/// and finally compile-time `option_env!("CURSEFORGE_API_KEY")`. Never logs the key.
pub fn api_key() -> Option<String> {
    if let Some(custom) = crate::core::service_credentials::custom_curseforge_api_key() {
        return Some(custom);
    }
    for var in ["CURSEFORGE_API_KEY", "CRAB_CURSEFORGE_API_KEY"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    option_env!("CURSEFORGE_API_KEY")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Returns `true` when a CurseForge API key is configured.
pub fn is_configured() -> bool {
    api_key().is_some()
}

fn require_api_key() -> Result<String> {
    api_key().ok_or_else(|| {
        LauncherError::InvalidMetadata(
            "CurseForge is currently unavailable (CURSEFORGE_API_KEY is not configured).".into(),
        )
    })
}

/// Maps `ModloaderKind` to CurseForge's `ModLoaderType` enum.
pub fn loader_type(loader: Option<ModloaderKind>) -> Option<u32> {
    match loader {
        Some(ModloaderKind::Forge) => Some(1),
        Some(ModloaderKind::LiteLoader) => Some(3),
        Some(ModloaderKind::Fabric) => Some(4),
        Some(ModloaderKind::Quilt) => Some(5),
        Some(ModloaderKind::NeoForge) => Some(6),
        None => None,
    }
}

/// Maps a lowercase loader slug (e.g. `"fabric"`, `"neoforge"`) to CurseForge `ModLoaderType`.
pub fn loader_type_from_slug(slug: &str) -> Option<u32> {
    match slug.to_ascii_lowercase().as_str() {
        "forge" => Some(1),
        "liteloader" => Some(3),
        "fabric" => Some(4),
        "quilt" => Some(5),
        "neoforge" => Some(6),
        _ => None,
    }
}

/// Maps shared UI category slugs to CurseForge category IDs for Mods / Modpacks / Packs.
pub fn category_id_for_slug(class_id: u32, slug: &str) -> Option<u32> {
    let s = slug.to_ascii_lowercase();
    if class_id == CURSEFORGE_CLASS_MODPACKS {
        return match s.as_str() {
            "adventure" => Some(4475),
            "combat" => Some(4483),
            "challenging" => Some(4479),
            "magic" => Some(4473),
            "multiplayer" => Some(4484),
            "quests" => Some(4478),
            "technology" => Some(4472),
            "lightweight" | "optimization" => Some(4481),
            _ => None,
        };
    }
    if class_id == 6 {
        return match s.as_str() {
            "adventure" => Some(422),
            "magic" => Some(419),
            "technology" => Some(412),
            "optimization" => Some(6814),
            "library" => Some(421),
            "decoration" => Some(424),
            "worldgen" => Some(406),
            "food" => Some(436),
            "equipment" => Some(434),
            "mobs" => Some(411),
            "storage" => Some(420),
            "utility" => Some(5191),
            _ => None,
        };
    }
    None
}

/// Sends a GET request to CurseForge Core v1 with polite HTTP 429 retry-once handling.
async fn cf_get_json<T: for<'de> Deserialize<'de>>(
    client: &Client,
    url: &str,
    params: &[(&str, String)],
    api_key: &str,
) -> Result<T> {
    for attempt in 0..2 {
        let resp = client
            .get(url)
            .header("x-api-key", api_key)
            .header(reqwest::header::ACCEPT, "application/json")
            .header(reqwest::header::USER_AGENT, CRAB_USER_AGENT)
            .query(params)
            .send()
            .await?;

        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt == 0 {
            let wait_secs = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(1)
                .min(3);
            tokio::time::sleep(Duration::from_secs(wait_secs)).await;
            continue;
        }

        if resp.status() == reqwest::StatusCode::FORBIDDEN
            || resp.status() == reqwest::StatusCode::UNAUTHORIZED
        {
            return Err(LauncherError::InvalidMetadata(
                "CurseForge API authentication failed. Verify your CURSEFORGE_API_KEY.".into(),
            ));
        }

        let resp = resp.error_for_status()?;
        return Ok(resp.json::<T>().await?);
    }

    Err(LauncherError::InvalidMetadata(
        "CurseForge API rate limit exceeded. Please try again in a moment.".into(),
    ))
}

#[derive(Debug, Clone, Deserialize)]
struct CfPagination {
    #[serde(rename = "totalCount", default)]
    total_count: usize,
}

#[derive(Debug, Clone, Deserialize)]
struct CfSearchResp {
    data: Vec<CfMod>,
    pagination: Option<CfPagination>,
}

#[derive(Debug, Clone, Deserialize)]
struct CfSingleModResp {
    data: CfMod,
}

#[derive(Debug, Clone, Deserialize)]
struct CfStringResp {
    data: String,
}

#[derive(Debug, Clone, Deserialize)]
struct CfMod {
    id: u64,
    slug: String,
    name: String,
    summary: String,
    #[serde(rename = "downloadCount", default)]
    download_count: u64,
    #[serde(default)]
    authors: Vec<CfAuthor>,
    logo: Option<CfLogo>,
    links: Option<CfLinks>,
}

#[derive(Debug, Clone, Deserialize)]
struct CfAuthor {
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct CfLogo {
    url: Option<String>,
    #[serde(rename = "thumbnailUrl")]
    thumbnail_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct CfLinks {
    #[serde(rename = "websiteUrl")]
    website_url: Option<String>,
    #[serde(rename = "wikiUrl")]
    wiki_url: Option<String>,
    #[serde(rename = "issuesUrl")]
    issues_url: Option<String>,
    #[serde(rename = "sourceUrl")]
    source_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CfFileInfo {
    pub id: u64,
    #[serde(rename = "modId")]
    pub mod_id: u64,
    #[serde(rename = "displayName")]
    pub display_name: String,
    #[serde(rename = "fileName")]
    pub file_name: String,
    #[serde(rename = "downloadUrl")]
    pub download_url: Option<String>,
    #[serde(rename = "fileLength", default)]
    pub file_length: u64,
    #[serde(rename = "fileDate", default)]
    pub file_date: String,
    #[serde(rename = "gameVersions", default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub hashes: Vec<CfHash>,
    #[serde(default)]
    pub dependencies: Vec<CfDep>,
}

impl CfFileInfo {
    /// Returns SHA1 hash (`algo == 1`) when provided by CurseForge.
    pub fn sha1(&self) -> Option<String> {
        self.hashes
            .iter()
            .find(|h| h.algo == 1)
            .map(|h| h.value.clone())
    }

    /// Official CurseForge file webpage for manual download when author disabled third-party distribution.
    pub fn manual_download_url(&self, slug: Option<&str>, url_segment: &str) -> String {
        if let Some(s) = slug.filter(|s| !s.is_empty()) {
            format!(
                "https://www.curseforge.com/minecraft/{url_segment}/{s}/files/{}",
                self.id
            )
        } else {
            format!(
                "https://www.curseforge.com/projects/{}/files/{}",
                self.mod_id, self.id
            )
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CfHash {
    pub value: String,
    pub algo: u32, // 1 = SHA1, 2 = MD5
}

#[derive(Debug, Clone, Deserialize)]
pub struct CfDep {
    #[serde(rename = "modId")]
    pub mod_id: u64,
    #[serde(rename = "relationType")]
    pub relation_type: u32, // 3 = RequiredDependency
}

/// Paginated, filtered CurseForge content search (Mods, Resource Packs, Shaders).
#[allow(clippy::too_many_arguments)]
pub async fn search_content_filtered_paged(
    client: &Client,
    kind: ContentKind,
    query: &str,
    filters: &SearchFilters,
    sort: ModSortBy,
    offset: usize,
    installed_ids: &HashSet<String>,
) -> Result<(Vec<ModSearchResult>, usize)> {
    let key = require_api_key()?;
    let class_id: u32 = kind.curseforge_class_id().parse().unwrap_or(6);
    let clamped_offset = offset.min(9950);

    let mut params: Vec<(&str, String)> = vec![
        ("gameId", CURSEFORGE_GAME_ID_MINECRAFT.to_string()),
        ("classId", class_id.to_string()),
        ("sortField", sort.curseforge_sort_field().to_string()),
        ("sortOrder", "desc".into()),
        ("pageSize", "25".into()),
        ("index", clamped_offset.to_string()),
    ];
    if !query.trim().is_empty() {
        params.push(("searchFilter", query.trim().to_string()));
    }
    if let Some(ref gv) = filters.game_version {
        let trimmed = gv.trim();
        if !trimmed.is_empty() {
            params.push(("gameVersion", trimmed.to_string()));
        }
    }
    if kind.uses_modloader_filter() {
        if let Some(first_loader) = filters.loaders.first() {
            if let Some(lt) = loader_type_from_slug(first_loader) {
                params.push(("modLoaderType", lt.to_string()));
            }
        }
    }
    if let Some(first_cat) = filters.categories.first() {
        if let Some(cat_id) = category_id_for_slug(class_id, first_cat) {
            params.push(("categoryId", cat_id.to_string()));
        }
    }

    let parsed: CfSearchResp = cf_get_json(
        client,
        &format!("{CURSEFORGE_API_BASE}/mods/search"),
        &params,
        &key,
    )
    .await?;

    let total_hits = parsed
        .pagination
        .map(|p| p.total_count)
        .unwrap_or(parsed.data.len());
    let cf_seg = kind.curseforge_url_segment();

    let mut items: Vec<ModSearchResult> = parsed
        .data
        .into_iter()
        .map(|m| {
            let pid = m.id.to_string();
            let installed = installed_ids.contains(&pid);
            let author = m
                .authors
                .first()
                .map(|a| a.name.clone())
                .unwrap_or_default();
            let icon_url = m
                .logo
                .as_ref()
                .and_then(|l| l.thumbnail_url.clone().or_else(|| l.url.clone()));
            let homepage_url = m.links.and_then(|l| l.website_url).unwrap_or_else(|| {
                format!("https://www.curseforge.com/minecraft/{cf_seg}/{}", m.slug)
            });
            ModSearchResult {
                provider: ModProvider::CurseForge,
                project_id: pid,
                slug: m.slug,
                title: m.name,
                description: m.summary,
                author,
                downloads: m.download_count,
                icon_url,
                homepage_url,
                installed,
            }
        })
        .collect();

    if filters.hide_installed {
        items.retain(|item| !item.installed);
    }

    Ok((items, total_hits))
}

/// Searches CurseForge Modpacks (`classId=4471`) with pagination, filters, and sort.
#[allow(clippy::too_many_arguments)]
pub async fn search_modpacks_filtered_paged(
    client: &Client,
    query: &str,
    game_version: Option<&str>,
    loaders: &[String],
    categories: &[String],
    sort: ModSortBy,
    offset: usize,
) -> Result<(Vec<ModSearchResult>, usize)> {
    let key = require_api_key()?;
    let clamped_offset = offset.min(9950);

    let mut params: Vec<(&str, String)> = vec![
        ("gameId", CURSEFORGE_GAME_ID_MINECRAFT.to_string()),
        ("classId", CURSEFORGE_CLASS_MODPACKS.to_string()),
        ("sortField", sort.curseforge_sort_field().to_string()),
        ("sortOrder", "desc".into()),
        ("pageSize", "20".into()),
        ("index", clamped_offset.to_string()),
    ];
    if !query.trim().is_empty() {
        params.push(("searchFilter", query.trim().to_string()));
    }
    if let Some(gv) = game_version.map(str::trim).filter(|s| !s.is_empty()) {
        params.push(("gameVersion", gv.to_string()));
    }
    if let Some(first_loader) = loaders.first() {
        if let Some(lt) = loader_type_from_slug(first_loader) {
            params.push(("modLoaderType", lt.to_string()));
        }
    }
    if let Some(first_cat) = categories.first() {
        if let Some(cat_id) = category_id_for_slug(CURSEFORGE_CLASS_MODPACKS, first_cat) {
            params.push(("categoryId", cat_id.to_string()));
        }
    }

    let parsed: CfSearchResp = cf_get_json(
        client,
        &format!("{CURSEFORGE_API_BASE}/mods/search"),
        &params,
        &key,
    )
    .await?;

    let total_hits = parsed
        .pagination
        .map(|p| p.total_count)
        .unwrap_or(parsed.data.len());

    let items = parsed
        .data
        .into_iter()
        .map(|m| {
            let author = m
                .authors
                .first()
                .map(|a| a.name.clone())
                .unwrap_or_default();
            let icon_url = m
                .logo
                .as_ref()
                .and_then(|l| l.thumbnail_url.clone().or_else(|| l.url.clone()));
            let homepage_url = m.links.and_then(|l| l.website_url).unwrap_or_else(|| {
                format!("https://www.curseforge.com/minecraft/modpacks/{}", m.slug)
            });
            ModSearchResult {
                provider: ModProvider::CurseForge,
                project_id: m.id.to_string(),
                slug: m.slug,
                title: m.name,
                description: m.summary,
                author,
                downloads: m.download_count,
                icon_url,
                homepage_url,
                installed: false,
            }
        })
        .collect();

    Ok((items, total_hits))
}

/// Fetches compatible files/versions for a CurseForge project.
/// Preserves author distribution restrictions: when `downloadUrl` is `None`, the version is still
/// returned with an empty `download_url` and `manual_download_url = Some(...)` so callers can
/// guide the user to the official CurseForge page instead of bypassing restrictions.
pub async fn fetch_versions(
    client: &Client,
    project_id: &str,
    mc_version: &str,
    loader: Option<ModloaderKind>,
    url_segment: &str,
) -> Result<Vec<ModRemoteVersion>> {
    let key = require_api_key()?;
    let mut params: Vec<(&str, String)> = vec![("pageSize", "25".into())];
    if !mc_version.trim().is_empty() {
        params.push(("gameVersion", mc_version.trim().to_string()));
    }
    if let Some(lt) = loader_type(loader) {
        params.push(("modLoaderType", lt.to_string()));
    }

    #[derive(Deserialize)]
    struct CfFilesResp {
        data: Vec<CfFileInfo>,
    }

    let parsed: CfFilesResp = cf_get_json(
        client,
        &format!("{CURSEFORGE_API_BASE}/mods/{project_id}/files"),
        &params,
        &key,
    )
    .await?;

    let mut out = Vec::with_capacity(parsed.data.len());
    for f in parsed.data {
        let sha1 = f.sha1();
        let manual_url = if f.download_url.is_none() {
            Some(f.manual_download_url(None, url_segment))
        } else {
            None
        };
        let loaders: Vec<String> = f
            .game_versions
            .iter()
            .filter_map(|v| match v.to_ascii_lowercase().as_str() {
                "fabric" => Some("fabric".to_string()),
                "forge" => Some("forge".to_string()),
                "neoforge" => Some("neoforge".to_string()),
                "quilt" => Some("quilt".to_string()),
                _ => None,
            })
            .collect();
        let game_versions: Vec<String> = f
            .game_versions
            .iter()
            .filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))
            .cloned()
            .collect();
        let required_dependencies = f
            .dependencies
            .into_iter()
            .filter(|d| d.relation_type == 3)
            .map(|d| ModDependency {
                provider: ModProvider::CurseForge,
                project_id: d.mod_id.to_string(),
                version_id: None,
            })
            .collect();

        out.push(ModRemoteVersion {
            provider: ModProvider::CurseForge,
            project_id: project_id.to_string(),
            version_id: f.id.to_string(),
            version_number: f.display_name.clone(),
            name: f.display_name,
            file_name: f.file_name,
            download_url: f.download_url.unwrap_or_default(),
            manual_download_url: manual_url,
            sha1,
            file_size: Some(f.file_length),
            game_versions,
            loaders,
            required_dependencies,
        });
    }
    Ok(out)
}

/// Fetches rich project details + HTML description (converted to Markdown) with TTL caching.
pub async fn fetch_project_details(client: &Client, project_id: &str) -> Result<ModProjectDetails> {
    static DETAILS_CACHE: OnceLock<Mutex<HashMap<String, (Instant, ModProjectDetails)>>> =
        OnceLock::new();
    let cache = DETAILS_CACHE.get_or_init(|| Mutex::new(HashMap::new()));

    if let Ok(guard) = cache.lock() {
        if let Some((ts, cached)) = guard.get(project_id) {
            if ts.elapsed() < CACHE_TTL {
                return Ok(cached.clone());
            }
        }
    }

    let key = require_api_key()?;
    let mod_url = format!("{CURSEFORGE_API_BASE}/mods/{project_id}");
    let desc_url = format!("{CURSEFORGE_API_BASE}/mods/{project_id}/description");

    let (mod_res, desc_res) = tokio::join!(
        cf_get_json::<CfSingleModResp>(client, &mod_url, &[], &key),
        cf_get_json::<CfStringResp>(client, &desc_url, &[], &key),
    );

    let m = mod_res?.data;
    let body = desc_res
        .map(|d| html_to_markdown(&d.data))
        .unwrap_or_else(|_| m.summary.clone());

    let links = m.links;
    let details = ModProjectDetails {
        body_markdown: body,
        issues_url: links.as_ref().and_then(|l| l.issues_url.clone()),
        source_url: links.as_ref().and_then(|l| l.source_url.clone()),
        discord_url: None,
        wiki_url: links.as_ref().and_then(|l| l.wiki_url.clone()),
    };

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_CACHE_ENTRIES {
            guard.clear();
        }
        guard.insert(project_id.to_string(), (Instant::now(), details.clone()));
    }

    Ok(details)
}

/// Batch-fetches CurseForge file metadata via `POST /v1/mods/files` (used for modpack `manifest.json`).
/// Chunks requests in batches of 50 to stay well within API limits.
pub async fn fetch_files_batch(
    client: &Client,
    file_ids: &[u64],
) -> Result<HashMap<u64, CfFileInfo>> {
    if file_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let key = require_api_key()?;

    #[derive(serde::Serialize)]
    struct BatchReq<'a> {
        #[serde(rename = "fileIds")]
        file_ids: &'a [u64],
    }
    #[derive(Deserialize)]
    struct BatchResp {
        data: Vec<CfFileInfo>,
    }

    let mut out = HashMap::with_capacity(file_ids.len());
    for chunk in file_ids.chunks(50) {
        for attempt in 0..2 {
            let resp = client
                .post(format!("{CURSEFORGE_API_BASE}/mods/files"))
                .header("x-api-key", &key)
                .header(reqwest::header::ACCEPT, "application/json")
                .header(reqwest::header::USER_AGENT, CRAB_USER_AGENT)
                .json(&BatchReq { file_ids: chunk })
                .send()
                .await?;

            if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt == 0 {
                let wait_secs = resp
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(1)
                    .min(3);
                tokio::time::sleep(Duration::from_secs(wait_secs)).await;
                continue;
            }

            let resp = resp.error_for_status()?;
            let parsed: BatchResp = resp.json().await?;
            for f in parsed.data {
                out.insert(f.id, f);
            }
            break;
        }
    }

    Ok(out)
}

/// Converts CurseForge HTML project descriptions into clean Markdown compatible with `rich_text::parse_rich_description`.
pub fn html_to_markdown(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let bytes = html.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(end_rel) = html[i..].find('>') {
                let tag_raw = &html[i + 1..i + end_rel];
                let tag_trim = tag_raw.trim();
                let lower = tag_trim.to_ascii_lowercase();

                if lower.starts_with("h1") || lower.starts_with("h2") {
                    out.push_str("\n## ");
                } else if lower.starts_with("h3") || lower.starts_with("h4") {
                    out.push_str("\n### ");
                } else if lower.starts_with("/h1")
                    || lower.starts_with("/h2")
                    || lower.starts_with("/h3")
                    || lower.starts_with("/h4")
                    || lower.starts_with("/p")
                    || lower.starts_with("/div")
                {
                    out.push_str("\n\n");
                } else if lower.starts_with("br") {
                    out.push('\n');
                } else if lower.starts_with("hr") {
                    out.push_str("\n---\n");
                } else if lower.starts_with("li") {
                    out.push_str("\n- ");
                } else if lower.starts_with("img") {
                    if let Some(src) = extract_html_attr(tag_trim, "src") {
                        out.push_str(&format!("\n![]({src})\n"));
                    }
                } else if lower.starts_with("a ") || lower == "a" {
                    // Convert simple `<a href="...">text</a>` into `[text](url)`
                    if let Some(href) = extract_html_attr(tag_trim, "href") {
                        if let Some(close_rel) =
                            html[i + end_rel + 1..].to_ascii_lowercase().find("</a>")
                        {
                            let inner_raw = &html[i + end_rel + 1..i + end_rel + 1 + close_rel];
                            let inner_text = strip_html_tags(inner_raw).trim().to_string();
                            if !inner_text.is_empty() && href.starts_with("http") {
                                out.push_str(&format!("[{inner_text}]({href})"));
                            } else if !inner_text.is_empty() {
                                out.push_str(&inner_text);
                            }
                            i = i + end_rel + 1 + close_rel + 4;
                            continue;
                        }
                    }
                }
                i += end_rel + 1;
                continue;
            }
        }
        let ch = html[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    decode_html_entities(&out)
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn extract_html_attr(tag: &str, attr: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle_dq = format!("{attr}=\"");
    if let Some(pos) = lower.find(&needle_dq) {
        let start = pos + needle_dq.len();
        if let Some(end) = tag[start..].find('"') {
            return Some(tag[start..start + end].trim().to_string());
        }
    }
    let needle_sq = format!("{attr}='");
    if let Some(pos) = lower.find(&needle_sq) {
        let start = pos + needle_sq.len();
        if let Some(end) = tag[start..].find('\'') {
            return Some(tag[start..start + end].trim().to_string());
        }
    }
    None
}

fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        if ch == '<' {
            in_tag = true;
        } else if ch == '>' {
            in_tag = false;
        } else if !in_tag {
            out.push(ch);
        }
    }
    decode_html_entities(&out)
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}

/// Official CurseForge MurmurHash2 (seed = 1) file fingerprint used by
/// `POST /v1/fingerprints/432` to identify CurseForge project/file IDs without inventing them.
/// Strips ASCII whitespace bytes (`0x09`, `0x0A`, `0x0D`, `0x20`) before hashing per CurseForge spec.
pub fn compute_curseforge_fingerprint(bytes: &[u8]) -> u32 {
    const M: u32 = 0x5bd1_e995;
    const R: u32 = 24;
    const SEED: u32 = 1;

    let filtered: Vec<u8> = bytes
        .iter()
        .copied()
        .filter(|&b| !matches!(b, 0x09 | 0x0A | 0x0D | 0x20))
        .collect();

    let mut h: u32 = SEED ^ (filtered.len() as u32);
    let (chunks, rem) = filtered.as_chunks::<4>();
    for chunk in chunks {
        let mut k = u32::from_le_bytes(*chunk);
        k = k.wrapping_mul(M);
        k ^= k >> R;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M);
        h ^= k;
    }
    match rem.len() {
        3 => {
            h ^= u32::from(rem[2]) << 16;
            h ^= u32::from(rem[1]) << 8;
            h ^= u32::from(rem[0]);
            h = h.wrapping_mul(M);
        }
        2 => {
            h ^= u32::from(rem[1]) << 8;
            h ^= u32::from(rem[0]);
            h = h.wrapping_mul(M);
        }
        1 => {
            h ^= u32::from(rem[0]);
            h = h.wrapping_mul(M);
        }
        _ => {}
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    h
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurseForgeFingerprintMatch {
    pub project_id: u64,
    pub file_id: u64,
    pub is_available: bool,
    pub has_download_url: bool,
}

#[derive(Debug, Deserialize)]
struct CfFingerprintsEnvelope {
    data: CfFingerprintsData,
}

#[derive(Debug, Deserialize)]
struct CfFingerprintsData {
    #[serde(default, rename = "exactMatches")]
    exact_matches: Vec<CfFingerprintMatchItem>,
}

#[derive(Debug, Deserialize)]
struct CfFingerprintMatchItem {
    #[serde(default)]
    id: u64,
    file: CfFingerprintFile,
}

#[derive(Debug, Deserialize)]
struct CfFingerprintFile {
    id: u64,
    #[serde(rename = "modId")]
    mod_id: u64,
    #[serde(default, rename = "fileFingerprint")]
    file_fingerprint: u32,
    #[serde(default = "default_true_cf", rename = "isAvailable")]
    is_available: bool,
    #[serde(default, rename = "downloadUrl")]
    download_url: Option<String>,
}

fn default_true_cf() -> bool {
    true
}

/// Queries the official CurseForge Core API (`POST /v1/fingerprints/432`) to resolve exact
/// `(projectID, fileID)` matches for a batch of MurmurHash2 fingerprints.
/// Returns an empty map if no API key is configured or `fingerprints` is empty.
pub async fn lookup_fingerprints(
    client: &Client,
    fingerprints: &[u32],
) -> Result<HashMap<u32, CurseForgeFingerprintMatch>> {
    if fingerprints.is_empty() {
        return Ok(HashMap::new());
    }
    let Some(key) = api_key() else {
        return Ok(HashMap::new());
    };
    let url = format!("{CURSEFORGE_API_BASE}/fingerprints/{CURSEFORGE_GAME_ID_MINECRAFT}");
    let resp = client
        .post(&url)
        .header("User-Agent", CRAB_USER_AGENT)
        .header("Accept", "application/json")
        .header("x-api-key", key)
        .json(&serde_json::json!({ "fingerprints": fingerprints }))
        .send()
        .await
        .map_err(|err| {
            LauncherError::InvalidMetadata(format!("CurseForge fingerprint lookup failed: {err}"))
        })?;
    if !resp.status().is_success() {
        return Err(LauncherError::InvalidMetadata(format!(
            "CurseForge fingerprint lookup returned HTTP {}.",
            resp.status()
        )));
    }
    let parsed: CfFingerprintsEnvelope = resp.json().await.map_err(|err| {
        LauncherError::InvalidMetadata(format!("CurseForge fingerprint decode failed: {err}"))
    })?;
    let mut matches = HashMap::new();
    for item in parsed.data.exact_matches {
        let project_id = if item.file.mod_id > 0 {
            item.file.mod_id
        } else {
            item.id
        };
        if project_id == 0 || item.file.id == 0 {
            continue;
        }
        matches.insert(
            item.file.file_fingerprint,
            CurseForgeFingerprintMatch {
                project_id,
                file_id: item.file.id,
                is_available: item.file.is_available,
                has_download_url: item
                    .file
                    .download_url
                    .as_deref()
                    .is_some_and(|u| !u.trim().is_empty()),
            },
        );
    }
    Ok(matches)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_to_markdown_preserves_headings_links_and_bullets() {
        let html = "<h2>Features</h2><p>Fast &amp; clean.<br>Line 2</p><ul><li>One</li><li><a href=\"https://example.com\">Docs</a></li></ul>";
        let md = html_to_markdown(html);
        assert!(md.contains("## Features"));
        assert!(md.contains("Fast & clean."));
        assert!(md.contains("- One"));
        assert!(md.contains("[Docs](https://example.com)"));
    }

    #[test]
    fn loader_and_category_mappings_match_curseforge_spec() {
        assert_eq!(loader_type(Some(ModloaderKind::Forge)), Some(1));
        assert_eq!(loader_type(Some(ModloaderKind::Fabric)), Some(4));
        assert_eq!(loader_type(Some(ModloaderKind::Quilt)), Some(5));
        assert_eq!(loader_type(Some(ModloaderKind::NeoForge)), Some(6));
        assert_eq!(
            category_id_for_slug(CURSEFORGE_CLASS_MODPACKS, "magic"),
            Some(4473)
        );
        assert_eq!(category_id_for_slug(6, "technology"), Some(412));
    }

    #[test]
    fn restricted_file_generates_official_manual_download_url() {
        let f = CfFileInfo {
            id: 5544332,
            mod_id: 123456,
            display_name: "Example 1.0".into(),
            file_name: "example-1.0.jar".into(),
            download_url: None,
            file_length: 1024,
            file_date: String::new(),
            game_versions: vec!["1.21.1".into(), "Fabric".into()],
            hashes: vec![CfHash {
                value: "deadbeef".into(),
                algo: 1,
            }],
            dependencies: vec![],
        };
        assert_eq!(f.sha1().as_deref(), Some("deadbeef"));
        assert_eq!(
            f.manual_download_url(Some("example-mod"), "mc-mods"),
            "https://www.curseforge.com/minecraft/mc-mods/example-mod/files/5544332"
        );
        assert_eq!(
            f.manual_download_url(None, "mc-mods"),
            "https://www.curseforge.com/projects/123456/files/5544332"
        );
    }

    #[test]
    fn curseforge_fingerprint_strips_whitespace_deterministically() {
        let a = compute_curseforge_fingerprint(b"hello world\r\n\t!");
        let b = compute_curseforge_fingerprint(b"helloworld!");
        assert_eq!(a, b);
        assert_ne!(a, 0);
    }
}

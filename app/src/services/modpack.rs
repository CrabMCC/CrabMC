use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use chrono::Utc;
use futures_util::{StreamExt, TryStreamExt, stream};
use reqwest::Client;
use serde::Deserialize;
use sha1::{Digest, Sha1};
use zip::ZipArchive;

use crate::{
    core::{
        components::model::ModloaderKind,
        mods::platform::{
            InstalledModRecord, ModIndex, ModProvider, ModSortBy, fetch_and_cache_mod_icon,
        },
    },
    error::{LauncherError, Result},
};

const ARCHIVE_LIMIT: u64 = 1024 * 1024 * 1024;
const ICON_LIMIT: u64 = 4 * 1024 * 1024;
const MODRINTH_API_BASE: &str = "https://api.modrinth.com/v2";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    CrabZip,
    Modrinth,
    CurseForge,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::CrabZip | Self::CurseForge => "zip",
            Self::Modrinth => "mrpack",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::CrabZip => "crab",
            Self::Modrinth => "modrinth",
            Self::CurseForge => "curseforge",
        }
    }

    pub fn from_id(raw: &str) -> Self {
        match raw.trim() {
            "modrinth" => Self::Modrinth,
            "curseforge" => Self::CurseForge,
            _ => Self::CrabZip,
        }
    }
}

/// Entry written to CurseForge `manifest.json` `"files"` array during export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurseForgeExportFile {
    pub project_id: u64,
    pub file_id: u64,
    pub required: bool,
}

/// Result of resolving selected instance mods against local `ModIndex` and the CurseForge
/// Fingerprint API before writing a CurseForge modpack ZIP.
#[derive(Debug, Clone, Default)]
pub struct CurseForgeExportResolution {
    /// Relative paths (e.g. `"mods/jei.jar"`) matched to authentic CurseForge `(projectID, fileID)`.
    /// These files are written into `manifest.json` `"files"` and omitted from `overrides/`.
    pub matched_mods: HashMap<String, CurseForgeExportFile>,
    /// Selected mod paths under `mods/` that could not be matched to CurseForge (local or other providers).
    pub unidentified_mods: Vec<String>,
    /// Matched CurseForge mod paths whose author disabled third-party distribution (`downloadUrl == null`).
    pub restricted_mods: Vec<String>,
}

pub struct ExportFile {
    pub path: String,
    pub size: u64,
    pub included: bool,
}

pub fn export_files(game: &Path, format: ExportFormat) -> Result<Vec<ExportFile>> {
    let mut files = Vec::new();
    let mut directories = vec![(game.to_path_buf(), String::new())];
    while let Some((directory, prefix)) = directories.pop() {
        let entries = match std::fs::read_dir(&directory) {
            Err(err) if directory == game && err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(files);
            }
            result => result.map_err(error)?,
        };
        for entry in entries {
            let entry = entry.map_err(error)?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.')
                || matches!(
                    name,
                    "session.lock" | "usercache.json" | "usernamecache.json"
                )
            {
                continue;
            }
            let relative = format!("{prefix}{name}");
            if safe_path(&relative).is_err() {
                continue;
            }
            let kind = entry.file_type().map_err(error)?;
            if kind.is_dir() {
                directories.push((entry.path(), format!("{relative}/")));
            } else if kind.is_file() {
                let category = relative.split('/').next().unwrap_or_default();
                let personal = matches!(
                    category,
                    "saves"
                        | "screenshots"
                        | "logs"
                        | "crash-reports"
                        | "backups"
                        | "servers.dat"
                        | "servers.dat_old"
                        | "options.txt"
                );
                let redistributed = matches!(category, "mods" | "resourcepacks" | "shaderpacks");
                let excluded_by_format = match format {
                    ExportFormat::CrabZip => false,
                    ExportFormat::Modrinth => redistributed,
                    // For CurseForge, include `mods/` by default so recognized CurseForge mods
                    // are automatically mapped into `manifest.json` `files[]`; keep resource/shader packs unchecked.
                    ExportFormat::CurseForge => matches!(category, "resourcepacks" | "shaderpacks"),
                };
                files.push(ExportFile {
                    path: relative,
                    size: entry.metadata().map_err(error)?.len(),
                    included: !(personal || excluded_by_format),
                });
            }
        }
    }
    files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// Resolves selected `mods/` files for a CurseForge export using:
/// 1. Local `ModIndex` (`.minecraft/mods/.crab-mods-index.json`) for mods installed from CurseForge.
/// 2. Official CurseForge MurmurHash2 Fingerprint API (`POST /v1/fingerprints/432`) for remaining `.jar` files.
///
/// Never invents project or file IDs; unidentified and restricted mods are reported cleanly.
pub async fn resolve_curseforge_export_mods(
    client: &Client,
    game: &Path,
    selected: &[String],
    cancellation: &tokio_util::sync::CancellationToken,
) -> Result<CurseForgeExportResolution> {
    let mut resolution = CurseForgeExportResolution::default();
    let mods_dir = game.join("mods");
    let index = ModIndex::load(&mods_dir);

    let mut pending_fingerprints: Vec<(String, u32, bool)> = Vec::new();
    for rel_path in selected {
        if cancellation.is_cancelled() {
            return Err(LauncherError::Cancelled);
        }
        let Some(file_name) = rel_path.strip_prefix("mods/") else {
            continue;
        };
        // Ignore nested directories inside mods/ or non-jar files
        if file_name.contains('/') {
            continue;
        }
        let is_disabled = file_name.ends_with(".disabled");
        let base_name = file_name.trim_end_matches(".disabled");
        if !base_name.to_ascii_lowercase().ends_with(".jar") {
            continue;
        }

        // Stage 1: Check local ModIndex for authentic CurseForge metadata
        if let Some(rec) = index.find_by_file(file_name) {
            if rec.provider == ModProvider::CurseForge {
                if let (Ok(pid), Ok(fid)) =
                    (rec.project_id.parse::<u64>(), rec.version_id.parse::<u64>())
                    && pid > 0
                    && fid > 0
                {
                    resolution.matched_mods.insert(
                        rel_path.clone(),
                        CurseForgeExportFile {
                            project_id: pid,
                            file_id: fid,
                            required: !is_disabled,
                        },
                    );
                    continue;
                }
            } else {
                // Known non-CurseForge provider (e.g., Modrinth) — still allow fingerprint lookup
                // in case the exact same JAR is published on CurseForge.
            }
        }

        let full_path = game.join(safe_path(rel_path)?);
        if full_path.is_file() {
            if let Ok(bytes) = tokio::fs::read(&full_path).await {
                let fp = crate::core::mods::curseforge::compute_curseforge_fingerprint(&bytes);
                pending_fingerprints.push((rel_path.clone(), fp, !is_disabled));
            } else {
                resolution.unidentified_mods.push(rel_path.clone());
            }
        }
    }

    // Stage 2: Official CurseForge Fingerprint API lookup (in batches of 64)
    if !pending_fingerprints.is_empty() && crate::core::mods::curseforge::is_configured() {
        let mut all_matches = HashMap::new();
        for batch in pending_fingerprints.chunks(64) {
            if cancellation.is_cancelled() {
                return Err(LauncherError::Cancelled);
            }
            let fps: Vec<u32> = batch.iter().map(|(_, fp, _)| *fp).collect();
            if let Ok(found) =
                crate::core::mods::curseforge::lookup_fingerprints(client, &fps).await
            {
                all_matches.extend(found);
            }
        }
        for (rel_path, fp, required) in pending_fingerprints {
            if let Some(m) = all_matches.get(&fp) {
                resolution.matched_mods.insert(
                    rel_path.clone(),
                    CurseForgeExportFile {
                        project_id: m.project_id,
                        file_id: m.file_id,
                        required,
                    },
                );
                if !m.has_download_url || !m.is_available {
                    resolution.restricted_mods.push(rel_path);
                }
            } else {
                resolution.unidentified_mods.push(rel_path);
            }
        }
    } else {
        for (rel_path, _, _) in pending_fingerprints {
            resolution.unidentified_mods.push(rel_path);
        }
    }

    Ok(resolution)
}

#[derive(Debug, Clone, Default)]
pub struct ExportMetadata {
    pub name: String,
    pub version: String,
    pub author: String,
    pub summary: String,
    pub optional_files: std::collections::BTreeSet<String>,
}

pub fn export_instance(
    instance: &crate::core::instance::InstanceMetadata,
    game: &Path,
    format: ExportFormat,
    selected: &[String],
    destination: &Path,
    progress: impl FnMut(usize, Option<&str>),
    cancellation: &tokio_util::sync::CancellationToken,
) -> Result<()> {
    let empty_cf = CurseForgeExportResolution::default();
    let empty_meta = ExportMetadata::default();
    export_instance_with_options(
        instance,
        game,
        format,
        selected,
        &empty_cf,
        &empty_meta,
        destination,
        progress,
        cancellation,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn export_instance_with_curseforge(
    instance: &crate::core::instance::InstanceMetadata,
    game: &Path,
    format: ExportFormat,
    selected: &[String],
    cf_resolution: &CurseForgeExportResolution,
    destination: &Path,
    progress: impl FnMut(usize, Option<&str>),
    cancellation: &tokio_util::sync::CancellationToken,
) -> Result<()> {
    let empty_meta = ExportMetadata::default();
    export_instance_with_options(
        instance,
        game,
        format,
        selected,
        cf_resolution,
        &empty_meta,
        destination,
        progress,
        cancellation,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn export_instance_with_options(
    instance: &crate::core::instance::InstanceMetadata,
    game: &Path,
    format: ExportFormat,
    selected: &[String],
    cf_resolution: &CurseForgeExportResolution,
    export_meta: &ExportMetadata,
    destination: &Path,
    mut progress: impl FnMut(usize, Option<&str>),
    cancellation: &tokio_util::sync::CancellationToken,
) -> Result<()> {
    let loader = instance.modloader_spec.as_ref();
    if !safe_version(&instance.minecraft_version)
        || loader.is_some_and(|l| !safe_version(&l.version))
    {
        return Err(error("Missing or invalid Minecraft/modloader version."));
    }
    let pack_name = if export_meta.name.trim().is_empty() {
        instance.name.as_str()
    } else {
        export_meta.name.trim()
    };
    let pack_version = if export_meta.version.trim().is_empty() {
        "1.0.0"
    } else {
        export_meta.version.trim()
    };
    let pack_author = export_meta.author.trim();
    let pack_summary = export_meta.summary.trim();
    let (metadata, prefix) = match format {
        ExportFormat::CrabZip => {
            let mut components = vec![serde_json::json!({
                "uid": "net.minecraft", "version": instance.minecraft_version,
            })];
            if let Some(loader) = loader {
                components.push(
                    serde_json::json!({ "uid": loader.kind.uid(), "version": loader.version }),
                );
            }
            (
                vec![
                    (
                        "instance.cfg",
                        format!(
                            "[General]\nname={}\n",
                            instance.name.replace(['\n', '\r'], " ")
                        )
                        .into_bytes(),
                    ),
                    (
                        "mmc-pack.json",
                        serde_json::to_vec_pretty(&serde_json::json!({
                            "formatVersion": 1, "components": components,
                        }))?,
                    ),
                ],
                ".minecraft/",
            )
        }
        ExportFormat::Modrinth => {
            let mut dependencies =
                BTreeMap::from([("minecraft", instance.minecraft_version.as_str())]);
            if let Some(loader) = loader {
                let key = match loader.kind {
                    ModloaderKind::Fabric => "fabric-loader",
                    ModloaderKind::Quilt => "quilt-loader",
                    ModloaderKind::Forge => "forge",
                    ModloaderKind::NeoForge => "neoforge",
                    ModloaderKind::LiteLoader => {
                        return Err(error(
                            "LiteLoader is not supported by the Modrinth pack format.",
                        ));
                    }
                };
                dependencies.insert(key, &loader.version);
            }
            let mut index_obj = serde_json::json!({
                "formatVersion": 1,
                "game": "minecraft",
                "versionId": pack_version,
                "name": pack_name,
                "dependencies": dependencies,
                "files": [],
            });
            if !pack_summary.is_empty()
                && let Some(map) = index_obj.as_object_mut()
            {
                map.insert(
                    "summary".to_string(),
                    serde_json::Value::String(pack_summary.to_string()),
                );
            }
            (
                vec![(
                    "modrinth.index.json",
                    serde_json::to_vec_pretty(&index_obj)?,
                )],
                "overrides/",
            )
        }
        ExportFormat::CurseForge => {
            let mut mod_loaders = Vec::new();
            if let Some(loader) = loader {
                let loader_prefix = match loader.kind {
                    ModloaderKind::Forge => "forge",
                    ModloaderKind::NeoForge => "neoforge",
                    ModloaderKind::Fabric => "fabric",
                    ModloaderKind::Quilt => "quilt",
                    ModloaderKind::LiteLoader => {
                        return Err(error(
                            "LiteLoader is not supported by the CurseForge pack format.",
                        ));
                    }
                };
                mod_loaders.push(serde_json::json!({
                    "id": format!("{loader_prefix}-{}", loader.version),
                    "primary": true,
                }));
            }
            let mut manifest_files: Vec<(&String, &CurseForgeExportFile)> =
                cf_resolution.matched_mods.iter().collect();
            manifest_files.sort_unstable_by_key(|(_, f)| (f.project_id, f.file_id));
            let files_json: Vec<serde_json::Value> = manifest_files
                .into_iter()
                .map(|(path, f)| {
                    let is_optional = export_meta.optional_files.contains(path);
                    serde_json::json!({
                        "projectID": f.project_id,
                        "fileID": f.file_id,
                        "required": f.required && !is_optional,
                    })
                })
                .collect();
            (
                vec![(
                    "manifest.json",
                    serde_json::to_vec_pretty(&serde_json::json!({
                        "minecraft": {
                            "version": instance.minecraft_version,
                            "modLoaders": mod_loaders,
                        },
                        "manifestType": "minecraftModpack",
                        "manifestVersion": 1,
                        "name": pack_name,
                        "version": pack_version,
                        "author": pack_author,
                        "files": files_json,
                        "overrides": "overrides",
                    }))?,
                )],
                "overrides/",
            )
        }
    };
    let parent = destination
        .parent()
        .ok_or_else(|| error("Invalid export destination."))?;
    let game = if game.exists() {
        Some(game.canonicalize().map_err(error)?)
    } else {
        None
    };
    if let Some(game) = &game
        && parent.canonicalize().map_err(error)?.starts_with(game)
    {
        return Err(error(
            "Choose a destination outside the instance game folder.",
        ));
    }

    let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(error)?;
    let mut zip = zip::ZipWriter::new(temporary.as_file_mut());
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, contents) in metadata {
        zip.start_file(name, options).map_err(error)?;
        zip.write_all(&contents).map_err(error)?;
    }
    let mut total = 0;
    let mut buffer = vec![0; 128 * 1024];
    for (index, path) in selected.iter().enumerate() {
        progress(index, Some(path));
        // CurseForge-matched mods live in `manifest.json` `"files"` and must NOT be duplicated in `overrides/`.
        if matches!(format, ExportFormat::CurseForge)
            && cf_resolution.matched_mods.contains_key(path)
        {
            continue;
        }
        let root = game
            .as_ref()
            .ok_or_else(|| error("The instance game folder is missing."))?;
        let source = root.join(safe_path(path)?);
        if source.canonicalize().map_err(error)? != source || !source.is_file() {
            return Err(error(
                "An export file changed or points to a symbolic link.",
            ));
        }
        let limit = 4 * ARCHIVE_LIMIT - total;
        let file = File::open(&source).map_err(error)?;
        if file.metadata().map_err(error)?.len() > limit {
            return Err(error("Selected instance files exceed 4 GiB."));
        }
        zip.start_file(format!("{prefix}{path}"), options)
            .map_err(error)?;
        let mut source = file.take(limit + 1);
        let mut copied = 0;
        loop {
            if cancellation.is_cancelled() {
                return Err(LauncherError::Cancelled);
            }
            let count = source.read(&mut buffer).map_err(error)?;
            if count == 0 {
                break;
            }
            zip.write_all(&buffer[..count]).map_err(error)?;
            copied += count as u64;
        }
        if copied > limit {
            return Err(error("Selected instance files exceed 4 GiB."));
        }
        total += copied;
    }
    progress(selected.len(), None);
    if cancellation.is_cancelled() {
        return Err(LauncherError::Cancelled);
    }
    zip.finish().map_err(error)?;
    if temporary.as_file().metadata().map_err(error)?.len() > ARCHIVE_LIMIT {
        return Err(error("Modpack archive exceeds 1 GiB."));
    }
    temporary.as_file().sync_all().map_err(error)?;
    if cancellation.is_cancelled() {
        return Err(LauncherError::Cancelled);
    }
    temporary.persist(destination).map_err(error)?;
    Ok(())
}

fn error(message: impl ToString) -> LauncherError {
    LauncherError::Launch(message.to_string())
}

fn default_provider_modrinth() -> ModProvider {
    ModProvider::Modrinth
}

#[derive(Clone, Deserialize)]
pub struct Project {
    #[serde(default = "default_provider_modrinth")]
    pub provider: ModProvider,
    pub project_id: String,
    #[serde(default)]
    pub slug: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub downloads: u64,
    pub icon_url: Option<String>,
}

impl Project {
    pub fn homepage_url(&self) -> String {
        match self.provider {
            ModProvider::CurseForge => {
                if self.slug.is_empty() {
                    format!("https://www.curseforge.com/projects/{}", self.project_id)
                } else {
                    format!(
                        "https://www.curseforge.com/minecraft/modpacks/{}",
                        self.slug
                    )
                }
            }
            ModProvider::Ftb => {
                format!(
                    "https://www.feed-the-beast.com/modpacks/{}",
                    self.project_id
                )
            }
            ModProvider::Technic => {
                format!("https://www.technicpack.net/modpack/{}", self.project_id)
            }
            _ => {
                if self.slug.is_empty() {
                    format!("https://modrinth.com/modpack/{}", self.project_id)
                } else {
                    format!("https://modrinth.com/modpack/{}", self.slug)
                }
            }
        }
    }
}

#[derive(Clone, Default)]
pub struct PackSearchFilters {
    pub game_version: Option<String>,
    pub loaders: Vec<String>,
    pub categories: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct StageProgress {
    pub stage: String,
    pub completed_files: usize,
    pub total_files: usize,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub current_file: String,
    pub indeterminate: bool,
}

#[derive(Clone, Deserialize)]
pub struct Release {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version_number: String,
    #[serde(default)]
    pub version_type: String,
    #[serde(default)]
    pub changelog: Option<String>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    files: Vec<ReleaseFile>,
}

#[derive(Clone, Deserialize)]
struct ReleaseFile {
    url: String,
    filename: String,
    primary: bool,
    hashes: Hashes,
}

impl Release {
    pub fn archive(&self) -> Option<(&str, &str)> {
        let mut files = self
            .files
            .iter()
            .filter(|f| f.filename.ends_with(".mrpack") || f.filename.ends_with(".zip"));
        let first = files.next()?;
        let file = if first.primary {
            first
        } else {
            files.find(|f| f.primary).unwrap_or(first)
        };
        Some((&file.url, &file.hashes.sha1))
    }

    pub fn display_label(&self) -> String {
        let base = if !self.name.trim().is_empty() {
            self.name.trim()
        } else {
            self.version_number.trim()
        };
        let suffix = self.game_versions.first().map(|v| v.as_str()).unwrap_or("");
        if suffix.is_empty() || base.contains(suffix) {
            base.to_string()
        } else {
            format!("{base} ({suffix})")
        }
    }

    pub fn update_dropdown_label(&self, is_current: bool) -> String {
        let base = self.display_label();
        let kind = if self.version_type.trim().is_empty() {
            "release"
        } else {
            self.version_type.trim()
        };
        if is_current {
            format!("{base} — [{kind}] (Current)")
        } else {
            format!("{base} — [{kind}]")
        }
    }
}

pub async fn search_filtered_paged(
    client: &Client,
    query: &str,
    filters: &PackSearchFilters,
    sort: ModSortBy,
    offset: usize,
) -> Result<(Vec<Project>, usize)> {
    #[derive(Deserialize)]
    struct Results {
        hits: Vec<Project>,
        #[serde(default)]
        total_hits: usize,
    }
    let mut facets: Vec<Vec<String>> = vec![vec!["project_type:modpack".to_string()]];
    if let Some(mc) = filters
        .game_version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        facets.push(vec![format!("versions:{mc}")]);
    }
    if !filters.loaders.is_empty() {
        facets.push(
            filters
                .loaders
                .iter()
                .map(|l| format!("categories:{l}"))
                .collect(),
        );
    }
    for cat in &filters.categories {
        facets.push(vec![format!("categories:{cat}")]);
    }
    let facets_json = serde_json::to_string(&facets).map_err(error)?;
    let results = crate::core::mods::platform::modrinth_request(
        client.get(format!("{MODRINTH_API_BASE}/search")),
    )
    .query(&[
        ("query", query),
        ("index", sort.modrinth_index()),
        ("limit", "25"),
        ("offset", &offset.to_string()),
        ("facets", &facets_json),
    ])
    .send()
    .await
    .map_err(|err| error(err.without_url()))?
    .error_for_status()
    .map_err(|err| error(err.without_url()))?
    .json::<Results>()
    .await
    .map_err(error)?;
    Ok((results.hits, results.total_hits))
}

pub async fn search(client: &Client, query: &str) -> Result<Vec<Project>> {
    search_filtered_paged(
        client,
        query,
        &PackSearchFilters::default(),
        ModSortBy::Relevance,
        0,
    )
    .await
    .map(|(hits, _)| hits)
}

pub async fn search_by_provider_paged(
    client: &Client,
    provider: ModProvider,
    query: &str,
    filters: &PackSearchFilters,
    sort: ModSortBy,
    offset: usize,
) -> Result<(Vec<Project>, usize)> {
    match provider {
        ModProvider::CurseForge => {
            let (hits, total) = crate::core::mods::curseforge::search_modpacks_filtered_paged(
                client,
                query,
                filters.game_version.as_deref(),
                &filters.loaders,
                &filters.categories,
                sort,
                offset,
            )
            .await?;
            let projects = hits
                .into_iter()
                .map(|m| Project {
                    provider: ModProvider::CurseForge,
                    project_id: m.project_id,
                    slug: m.slug,
                    title: m.title,
                    description: m.description,
                    author: m.author,
                    downloads: m.downloads,
                    icon_url: m.icon_url,
                })
                .collect();
            Ok((projects, total))
        }
        ModProvider::Ftb => {
            let (packs, total) =
                crate::core::mods::ftb::search_modpacks(client, query, offset, 20).await?;
            let projects = packs
                .into_iter()
                .map(|p| Project {
                    provider: ModProvider::Ftb,
                    project_id: p.id.to_string(),
                    slug: p.id.to_string(),
                    title: p.name,
                    description: p.synopsis,
                    author: p.author,
                    downloads: p.installs,
                    icon_url: p.icon_url,
                })
                .collect();
            Ok((projects, total))
        }
        ModProvider::Technic => {
            let (packs, total) =
                crate::core::mods::technic::search_modpacks(client, query, offset, 20).await?;
            let projects = packs
                .into_iter()
                .map(|p| Project {
                    provider: ModProvider::Technic,
                    project_id: p.slug.clone(),
                    slug: p.slug,
                    title: p.display_name,
                    description: p.description,
                    author: p.author,
                    downloads: p.downloads,
                    icon_url: p.icon_url,
                })
                .collect();
            Ok((projects, total))
        }
        _ => search_filtered_paged(client, query, filters, sort, offset).await,
    }
}

pub async fn releases_by_provider(
    client: &Client,
    provider: ModProvider,
    id: &str,
) -> Result<Vec<Release>> {
    match provider {
        ModProvider::CurseForge => {
            let versions =
                crate::core::mods::curseforge::fetch_versions(client, id, "", None, "modpacks")
                    .await?;
            let out = versions
                .into_iter()
                .filter(|v| !v.download_url.is_empty())
                .map(|v| Release {
                    id: v.version_id,
                    name: v.name,
                    version_number: v.version_number,
                    version_type: "release".to_string(),
                    changelog: None,
                    game_versions: v.game_versions,
                    loaders: v.loaders,
                    files: vec![ReleaseFile {
                        url: v.download_url,
                        filename: v.file_name,
                        primary: true,
                        hashes: Hashes {
                            sha1: v.sha1.unwrap_or_default(),
                        },
                    }],
                })
                .collect();
            Ok(out)
        }
        ModProvider::Ftb => {
            let pack_id: u64 = id
                .trim()
                .parse()
                .map_err(|_| error("Invalid FTB modpack ID."))?;
            let pack = crate::core::mods::ftb::fetch_pack(client, pack_id).await?;
            let out = pack
                .versions
                .into_iter()
                .map(|v| Release {
                    id: v.id.to_string(),
                    name: v.name.clone(),
                    version_number: v.name,
                    version_type: v.release_type,
                    changelog: None,
                    game_versions: v.game_versions,
                    loaders: v.loaders,
                    files: vec![ReleaseFile {
                        url: format!("ftb://{pack_id}/{}", v.id),
                        filename: format!("ftb-{pack_id}-{}.zip", v.id),
                        primary: true,
                        hashes: Hashes {
                            sha1: String::new(),
                        },
                    }],
                })
                .collect();
            Ok(out)
        }
        ModProvider::Technic => {
            let builds = crate::core::mods::technic::fetch_builds(client, id).await?;
            let out = builds
                .into_iter()
                .map(|b| Release {
                    id: b.build_id.clone(),
                    name: b.label,
                    version_number: b.build_id.clone(),
                    version_type: if b.is_recommended {
                        "release".to_string()
                    } else {
                        "beta".to_string()
                    },
                    changelog: None,
                    game_versions: if b.minecraft.is_empty() {
                        Vec::new()
                    } else {
                        vec![b.minecraft]
                    },
                    loaders: Vec::new(),
                    files: vec![ReleaseFile {
                        url: b
                            .direct_zip_url
                            .unwrap_or_else(|| format!("technic://{id}/{}", b.build_id)),
                        filename: format!("technic-{id}-{}.zip", b.build_id),
                        primary: true,
                        hashes: Hashes {
                            sha1: String::new(),
                        },
                    }],
                })
                .collect();
            Ok(out)
        }
        _ => releases(client, id).await,
    }
}

pub async fn releases(client: &Client, id: &str) -> Result<Vec<Release>> {
    if !id.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err(error("Invalid Modrinth project ID."));
    }
    let releases = crate::core::mods::platform::modrinth_request(
        client.get(format!("{MODRINTH_API_BASE}/project/{id}/version")),
    )
    .send()
    .await
    .map_err(|err| error(err.without_url()))?
    .error_for_status()
    .map_err(|err| error(err.without_url()))?
    .json::<Vec<Release>>()
    .await
    .map_err(error)?;
    Ok(releases
        .into_iter()
        .filter(|r| r.archive().is_some())
        .collect())
}

#[derive(Clone, Deserialize)]
struct Hashes {
    sha1: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    #[serde(default)]
    name: String,
    game: String,
    format_version: u32,
    dependencies: BTreeMap<String, String>,
    files: Vec<PackFile>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackFile {
    path: String,
    downloads: Vec<String>,
    hashes: Hashes,
    file_size: u64,
    env: Option<Environment>,
}

#[derive(Clone, Deserialize)]
struct Environment {
    client: String,
}

fn default_cf_required() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
pub struct CurseForgeManifestFile {
    #[serde(rename = "projectID")]
    pub project_id: u64,
    #[serde(rename = "fileID")]
    pub file_id: u64,
    #[serde(default = "default_cf_required")]
    pub required: bool,
}

#[derive(Deserialize)]
struct CurseForgeManifest {
    #[serde(rename = "manifestType", default)]
    manifest_type: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    overrides: String,
    minecraft: CurseForgeMinecraftSpec,
    #[serde(default)]
    files: Vec<CurseForgeManifestFile>,
}

#[derive(Deserialize)]
struct CurseForgeMinecraftSpec {
    version: String,
    #[serde(rename = "modLoaders", default)]
    mod_loaders: Vec<CurseForgeModLoader>,
}

#[derive(Deserialize)]
struct CurseForgeModLoader {
    id: String,
    #[serde(default)]
    primary: bool,
}

pub struct Pack {
    pub name: String,
    pub minecraft: String,
    pub loader: Option<(ModloaderKind, String)>,
    pub icon: Option<Vec<u8>>,
    pub custom_jar_entry: Option<String>,
    pub jar_mod_entries: Vec<String>,
    pub metadata_entries: Vec<(String, String)>,
    files: Vec<PackFile>,
    curseforge_files: Vec<CurseForgeManifestFile>,
    override_prefixes: [String; 2],
}

fn safe_path(raw: &str) -> Result<PathBuf> {
    if raw.is_empty()
        || raw.contains(['\\', ':'])
        || raw
            .split('/')
            .any(|part| part.is_empty() || matches!(part, "." | ".."))
    {
        return Err(error("Unsafe path in modpack."));
    }
    Ok(raw.into())
}

fn safe_version(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !matches!(value, "." | "..")
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
}

fn archive(path: &Path) -> Result<ZipArchive<File>> {
    let metadata = std::fs::metadata(path).map_err(error)?;
    if !metadata.is_file() {
        return Err(error("Select a modpack archive file."));
    }
    if metadata.len() > ARCHIVE_LIMIT {
        return Err(error("Modpack archive exceeds 1 GiB."));
    }
    let file = File::open(path).map_err(error)?;
    ZipArchive::new(file).map_err(error)
}

fn entry(zip: &mut ZipArchive<File>, name: &str, limit: u64) -> Result<Option<Vec<u8>>> {
    match zip.by_name(name) {
        Ok(file) => {
            if file.size() > limit {
                return Err(error("Modpack metadata or icon is too large."));
            }
            let mut data = Vec::new();
            file.take(limit + 1).read_to_end(&mut data).map_err(error)?;
            if data.len() as u64 > limit {
                return Err(error("Modpack entry is too large."));
            }
            Ok(Some(data))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(err) => Err(error(err)),
    }
}

pub fn inspect(path: &Path) -> Result<Pack> {
    let mut zip = archive(path)?;
    let archive_name = path
        .file_stem()
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("Imported Instance");
    let modrinth_index = zip
        .file_names()
        .filter(|name| {
            (*name == "modrinth.index.json" || name.ends_with("/modrinth.index.json"))
                && safe_path(name).is_ok()
        })
        .min_by_key(|name| name.matches('/').count())
        .map(str::to_owned);
    if let Some(index_path) = modrinth_index {
        let raw = entry(&mut zip, &index_path, 8 * 1024 * 1024)?
            .ok_or_else(|| error("Missing modrinth.index.json."))?;
        let prefix = index_path
            .strip_suffix("modrinth.index.json")
            .unwrap_or_default();
        let mut index: Index = serde_json::from_slice(&raw).map_err(error)?;
        if index.game != "minecraft" || index.format_version != 1 {
            return Err(error("Unsupported Modrinth pack format."));
        }
        let minecraft = index.dependencies.remove("minecraft").unwrap_or_default();
        let mut loader = None;
        for (key, version) in index.dependencies {
            let kind = match key.as_str() {
                "fabric-loader" => ModloaderKind::Fabric,
                "quilt-loader" => ModloaderKind::Quilt,
                "forge" => ModloaderKind::Forge,
                "neoforge" => ModloaderKind::NeoForge,
                _ => return Err(error(format!("Unsupported dependency: {key}"))),
            };
            if loader.replace((kind, version)).is_some() {
                return Err(error("Multiple modloaders are not supported."));
            }
        }
        let overrides = format!("{prefix}overrides/");
        let client_overrides = format!("{prefix}client-overrides/");
        let icon = pack_icon(
            &mut zip,
            &[prefix, &client_overrides, &overrides],
            &["icon", "logo"],
        )?;
        return validate(Pack {
            name: if index.name.trim().is_empty() {
                archive_name.to_owned()
            } else {
                index.name.trim().to_owned()
            },
            minecraft,
            loader,
            icon,
            custom_jar_entry: None,
            jar_mod_entries: Vec::new(),
            metadata_entries: Vec::new(),
            files: index.files,
            curseforge_files: Vec::new(),
            override_prefixes: [overrides, client_overrides],
        });
    }

    // CurseForge modpack ZIP (`manifest.json` with `manifestType == "minecraftModpack"`)
    let cf_manifest_path = zip
        .file_names()
        .filter(|name| {
            (*name == "manifest.json" || name.ends_with("/manifest.json"))
                && safe_path(name).is_ok()
        })
        .min_by_key(|name| name.matches('/').count())
        .map(str::to_owned);
    if let Some(manifest_path) = cf_manifest_path
        && let Some(raw) = entry(&mut zip, &manifest_path, 8 * 1024 * 1024)?
        && let Ok(manifest) = serde_json::from_slice::<CurseForgeManifest>(&raw)
        && manifest.manifest_type == "minecraftModpack"
        && !manifest.minecraft.version.trim().is_empty()
    {
        let prefix = manifest_path
            .strip_suffix("manifest.json")
            .unwrap_or_default();
        let chosen_loader = manifest
            .minecraft
            .mod_loaders
            .iter()
            .find(|l| l.primary)
            .or_else(|| manifest.minecraft.mod_loaders.first());
        let loader = chosen_loader.and_then(|l| parse_curseforge_loader(&l.id));
        let overrides_dir = manifest.overrides.trim().trim_matches('/');
        let overrides_prefix = if overrides_dir.is_empty() {
            format!("{prefix}overrides/")
        } else {
            format!("{prefix}{overrides_dir}/")
        };
        let icon = pack_icon(&mut zip, &[prefix, &overrides_prefix], &["icon", "logo"])?;
        return validate(Pack {
            name: if manifest.name.trim().is_empty() {
                archive_name.to_owned()
            } else {
                manifest.name.trim().to_owned()
            },
            minecraft: manifest.minecraft.version.trim().to_owned(),
            loader,
            icon,
            custom_jar_entry: None,
            jar_mod_entries: Vec::new(),
            metadata_entries: Vec::new(),
            files: Vec::new(),
            curseforge_files: manifest.files,
            override_prefixes: [overrides_prefix, String::new()],
        });
    }

    #[derive(Deserialize)]
    struct Components {
        components: Vec<Component>,
    }
    #[derive(Deserialize)]
    struct Component {
        uid: String,
        version: Option<String>,
    }
    let config = zip
        .file_names()
        .find(|name| *name == "instance.cfg" || name.ends_with("/instance.cfg"))
        .map(str::to_owned)
        .ok_or_else(|| {
            error("Unsupported archive. Use a Modrinth pack or a Prism/MultiMC instance export.")
        })?;
    let prefix = config
        .strip_suffix("instance.cfg")
        .unwrap_or_default()
        .to_owned();
    let raw =
        entry(&mut zip, &config, 1024 * 1024)?.ok_or_else(|| error("Missing instance.cfg."))?;
    let config_text = String::from_utf8_lossy(&raw);
    let setting = |key: &str| {
        config_text
            .lines()
            .filter_map(|line| line.split_once('='))
            .find(|(k, _)| {
                k.trim()
                    .trim_start_matches('\u{feff}')
                    .eq_ignore_ascii_case(key)
            })
            .map(|(_, v)| v.trim())
    };
    let name = setting("name")
        .filter(|s| !s.is_empty())
        .unwrap_or(archive_name)
        .to_owned();
    let raw = entry(&mut zip, &format!("{prefix}mmc-pack.json"), 1024 * 1024)?
        .ok_or_else(|| error("Missing mmc-pack.json."))?;
    let components: Components = serde_json::from_slice(&raw).map_err(error)?;
    let mut minecraft = String::new();
    let mut loader = None;
    let mut has_custom_jar_component = false;
    let mut custom_jar_uids: Vec<String> = Vec::new();
    let mut jar_mod_uids: Vec<String> = Vec::new();
    let all_names: Vec<String> = zip.file_names().map(str::to_owned).collect();

    for component in components.components {
        if component.uid == "net.minecraft" {
            minecraft = component.version.unwrap_or_default();
        } else if let Some(kind) = [
            ModloaderKind::Fabric,
            ModloaderKind::Forge,
            ModloaderKind::NeoForge,
            ModloaderKind::Quilt,
            ModloaderKind::LiteLoader,
        ]
        .into_iter()
        .find(|kind| kind.uid() == component.uid)
        {
            if loader
                .replace((kind, component.version.unwrap_or_default()))
                .is_some()
            {
                return Err(error("Multiple modloaders are not supported."));
            }
        } else if matches!(
            component.uid.as_str(),
            "customjar" | "org.multimc.customjar" | "org.prismlauncher.customjar"
        ) || component.uid.starts_with("customjar.")
        {
            has_custom_jar_component = true;
            custom_jar_uids.push(component.uid);
        } else if component.uid.starts_with("org.multimc.onesix.jarmod.")
            || component.uid.starts_with("custom.jarmod.")
            || component.uid.starts_with("jarmod.")
        {
            jar_mod_uids.push(component.uid);
        } else {
            let patch_path = format!("{prefix}patches/{}.json", component.uid);
            let known_aux = matches!(
                component.uid.as_str(),
                "org.lwjgl"
                    | "org.lwjgl3"
                    | "net.minecraft.launchwrapper"
                    | "net.fabricmc.intermediary"
                    | "org.quiltmc.hashed"
                    | "com.mumfrey.liteloader"
            );
            if !known_aux && !all_names.iter().any(|n| n == &patch_path) {
                return Err(error(format!(
                    "Unsupported instance component: {}",
                    component.uid
                )));
            }
        }
    }

    // Resolve custom Minecraft JAR (customjar) e JAR mods a partir de patches/*.json, libraries/ e jarmods/.
    let mut custom_jar_entry: Option<String> = None;
    let mut jar_mod_entries: Vec<String> = Vec::new();
    if has_custom_jar_component {
        for uid in &custom_jar_uids {
            let patch_name = format!("{prefix}patches/{uid}.json");
            if let Some(patch_bytes) = entry(&mut zip, &patch_name, 1024 * 1024)?
                && let Some(jar_path) = resolve_patch_jar_entry(&patch_bytes, &prefix, &all_names)
            {
                custom_jar_entry = Some(jar_path);
                break;
            }
        }
        if custom_jar_entry.is_none() {
            let libs_prefix = format!("{prefix}libraries/");
            let jarmods_prefix = format!("{prefix}jarmods/");
            custom_jar_entry = all_names
                .iter()
                .find(|name| {
                    (name.starts_with(&libs_prefix) || name.starts_with(&jarmods_prefix))
                        && name.to_ascii_lowercase().ends_with(".jar")
                })
                .cloned();
        }
    }

    // Coleta JAR mods explícitos (patches/*.json de jarmods ou arquivos em jarmods/*.jar).
    for uid in &jar_mod_uids {
        let patch_name = format!("{prefix}patches/{uid}.json");
        if let Some(patch_bytes) = entry(&mut zip, &patch_name, 1024 * 1024)?
            && let Some(jar_path) = resolve_patch_jar_entry(&patch_bytes, &prefix, &all_names)
            && custom_jar_entry.as_deref() != Some(jar_path.as_str())
            && !jar_mod_entries.contains(&jar_path)
        {
            jar_mod_entries.push(jar_path);
        }
    }
    let jarmods_prefix = format!("{prefix}jarmods/");
    for name in &all_names {
        if name.starts_with(&jarmods_prefix)
            && !name.ends_with('/')
            && (name.to_ascii_lowercase().ends_with(".jar")
                || name.to_ascii_lowercase().ends_with(".zip"))
            && custom_jar_entry.as_deref() != Some(name.as_str())
            && !jar_mod_entries.contains(name)
        {
            jar_mod_entries.push(name.clone());
        }
    }

    // Preserva patches/*.json, mmc-pack.json e instance.cfg no diretório raiz da instância importada.
    let patches_prefix = format!("{prefix}patches/");
    let mut metadata_entries: Vec<(String, String)> = Vec::new();
    for name in &all_names {
        if name.ends_with('/') {
            continue;
        }
        let rel = if name == &config {
            Some("instance.cfg".to_string())
        } else if name == &format!("{prefix}mmc-pack.json") {
            Some("mmc-pack.json".to_string())
        } else if let Some(patch_rel) = name.strip_prefix(&patches_prefix) {
            if !patch_rel.is_empty() {
                Some(format!("patches/{patch_rel}"))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(dest_rel) = rel
            && safe_path(&dest_rel).is_ok()
        {
            metadata_entries.push((name.clone(), dest_rel));
        }
    }

    let icons_folder = format!("{prefix}icons/");
    let mc_dot = format!("{prefix}.minecraft/");
    let mc_plain = format!("{prefix}minecraft/");
    let mut icon_names: Vec<String> = Vec::with_capacity(4);
    if let Some(raw_key) = setting("iconKey") {
        let trimmed = raw_key.trim();
        let stripped = trimmed
            .strip_suffix(".png")
            .or_else(|| trimmed.strip_suffix(".jpg"))
            .or_else(|| trimmed.strip_suffix(".jpeg"))
            .or_else(|| trimmed.strip_suffix(".webp"))
            .unwrap_or(trimmed);
        if safe_version(stripped) {
            icon_names.push(stripped.to_owned());
        }
    }
    icon_names.push("icon".to_owned());
    icon_names.push("logo".to_owned());
    let icon_name_refs: Vec<&str> = icon_names.iter().map(String::as_str).collect();
    let mut icon = pack_icon(
        &mut zip,
        &[&prefix, &icons_folder, &mc_dot, &mc_plain],
        &icon_name_refs,
    )?;
    if icon.is_none() {
        icon = fallback_icons_dir_image(&mut zip, &icons_folder, &all_names)?;
    }
    validate(Pack {
        name,
        minecraft,
        loader,
        icon,
        custom_jar_entry,
        jar_mod_entries,
        metadata_entries,
        files: Vec::new(),
        curseforge_files: Vec::new(),
        override_prefixes: [mc_dot, mc_plain],
    })
}

fn parse_curseforge_loader(id: &str) -> Option<(ModloaderKind, String)> {
    let trimmed = id.trim();
    if let Some(v) = trimmed.strip_prefix("forge-") {
        return Some((ModloaderKind::Forge, v.to_string()));
    }
    if let Some(v) = trimmed.strip_prefix("fabric-") {
        return Some((ModloaderKind::Fabric, v.to_string()));
    }
    if let Some(v) = trimmed.strip_prefix("neoforge-") {
        return Some((ModloaderKind::NeoForge, v.to_string()));
    }
    if let Some(v) = trimmed.strip_prefix("quilt-") {
        return Some((ModloaderKind::Quilt, v.to_string()));
    }
    None
}

fn resolve_patch_jar_entry(
    patch_bytes: &[u8],
    prefix: &str,
    all_names: &[String],
) -> Option<String> {
    let val: serde_json::Value = serde_json::from_slice(patch_bytes).ok()?;
    let mut candidates: Vec<&str> = Vec::new();
    if let Some(fname) = val
        .get("mainJar")
        .and_then(|v| v.get("MMC-filename"))
        .and_then(|v| v.as_str())
    {
        candidates.push(fname);
    }
    for array_key in ["jarMods", "libraries"] {
        if let Some(arr) = val.get(array_key).and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(fname) = item.get("MMC-filename").and_then(|v| v.as_str()) {
                    candidates.push(fname);
                }
            }
        }
    }
    for fname in candidates {
        let clean = fname.trim_start_matches('/');
        for folder in ["libraries/", "jarmods/", ""] {
            let full = format!("{prefix}{folder}{clean}");
            if all_names.iter().any(|n| n == &full) {
                return Some(full);
            }
        }
    }
    None
}

fn fallback_icons_dir_image(
    zip: &mut ZipArchive<File>,
    icons_folder: &str,
    all_names: &[String],
) -> Result<Option<Vec<u8>>> {
    for name in all_names {
        if !name.starts_with(icons_folder) || name.ends_with('/') {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".webp"))
        {
            continue;
        }
        if let Some(bytes) = entry(zip, name, ICON_LIMIT)?
            && image::guess_format(&bytes).is_ok()
        {
            return Ok(Some(bytes));
        }
    }
    Ok(None)
}

fn pack_icon(
    zip: &mut ZipArchive<File>,
    folders: &[&str],
    names: &[&str],
) -> Result<Option<Vec<u8>>> {
    for name in names {
        for folder in folders {
            for extension in ["png", "jpg", "jpeg", "webp"] {
                if let Some(bytes) = entry(zip, &format!("{folder}{name}.{extension}"), ICON_LIMIT)?
                    && image::guess_format(&bytes).is_ok()
                {
                    return Ok(Some(bytes));
                }
            }
        }
    }
    Ok(None)
}

fn validate(pack: Pack) -> Result<Pack> {
    if !safe_version(&pack.minecraft) || pack.loader.as_ref().is_some_and(|(_, v)| !safe_version(v))
    {
        return Err(error("Missing or invalid Minecraft/modloader version."));
    }
    Ok(pack)
}

pub async fn download(
    client: &Client,
    url: &str,
    limit: u64,
    hash: Option<&str>,
    dest: &Path,
) -> Result<()> {
    let url = reqwest::Url::parse(url).map_err(error)?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || !matches!(
            url.host_str(),
            Some("cdn.modrinth.com" | "github.com" | "raw.githubusercontent.com" | "gitlab.com")
        )
    {
        return Err(error("Unsupported modpack download host."));
    }
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|err| error(err.without_url()))?
        .error_for_status()
        .map_err(|err| error(err.without_url()))?;
    let mut file = tokio::fs::File::create(dest).await.map_err(error)?;
    let mut digest = Sha1::new();
    let mut length = 0;
    use tokio::io::AsyncWriteExt;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| error(err.without_url()))?
    {
        length += chunk.len() as u64;
        if length > limit {
            return Err(error("Modpack download exceeds its size limit."));
        }
        if hash.is_some() {
            digest.update(&chunk);
        }
        file.write_all(&chunk).await.map_err(error)?;
    }
    file.flush().await.map_err(error)?;
    if hash
        .is_some_and(|expected| !format!("{:x}", digest.finalize()).eq_ignore_ascii_case(expected))
    {
        return Err(error("Modpack download checksum mismatch."));
    }
    Ok(())
}

pub async fn stage(
    client: &Client,
    pack: &Pack,
    source: PathBuf,
    game: PathBuf,
) -> Result<Vec<String>> {
    stage_with_progress(client, pack, source, game, |_| {}).await
}

pub async fn stage_with_progress<F>(
    client: &Client,
    pack: &Pack,
    source: PathBuf,
    game: PathBuf,
    on_progress: F,
) -> Result<Vec<String>>
where
    F: Fn(StageProgress) + Send + Sync + 'static,
{
    tokio::fs::create_dir_all(&game).await.map_err(error)?;
    let mut total_bytes = 0u64;
    let mut paths = std::collections::HashSet::new();
    let mut files = Vec::new();
    let mut tracked_files = Vec::new();
    let mut restricted_missing: Vec<(String, String)> = Vec::new();
    let mut cf_mod_records: Vec<InstalledModRecord> = Vec::new();

    // Resolve CurseForge manifest files in batches when installing a CurseForge modpack.
    if !pack.curseforge_files.is_empty() {
        let required_entries: Vec<&CurseForgeManifestFile> = pack
            .curseforge_files
            .iter()
            .filter(|f| f.required)
            .collect();
        let file_ids: Vec<u64> = required_entries.iter().map(|f| f.file_id).collect();
        on_progress(StageProgress {
            stage: format!("Resolving {} CurseForge modpack files...", file_ids.len()),
            completed_files: 0,
            total_files: file_ids.len(),
            downloaded_bytes: 0,
            total_bytes: 0,
            current_file: String::new(),
            indeterminate: true,
        });
        let resolved = crate::core::mods::curseforge::fetch_files_batch(client, &file_ids).await?;
        for entry in required_entries {
            let Some(info) = resolved.get(&entry.file_id) else {
                restricted_missing.push((
                    format!("project-{} / file-{}", entry.project_id, entry.file_id),
                    format!(
                        "https://www.curseforge.com/projects/{}/files/{}",
                        entry.project_id, entry.file_id
                    ),
                ));
                continue;
            };
            let rel_str = format!("mods/{}", info.file_name);
            let rel = safe_path(&rel_str)?;
            let target = game.join(&rel);
            if !paths.insert(target.clone()) {
                continue;
            }
            if let Some(ref url) = info.download_url {
                total_bytes = total_bytes.saturating_add(info.file_length);
                if total_bytes > 4 * ARCHIVE_LIMIT {
                    return Err(error("Modpack downloads exceed 4 GiB."));
                }
                tracked_files.push(rel_str.clone());
                cf_mod_records.push(InstalledModRecord {
                    provider: ModProvider::CurseForge,
                    project_id: info.mod_id.to_string(),
                    version_id: info.id.to_string(),
                    version_number: info.display_name.clone(),
                    file_name: info.file_name.clone(),
                    title: info.display_name.clone(),
                    homepage_url: format!("https://www.curseforge.com/projects/{}", info.mod_id),
                    author: String::new(),
                    description: String::new(),
                    sha1: info.sha1(),
                    installed_at: Utc::now(),
                });
                files.push((
                    PackFile {
                        path: rel_str,
                        downloads: vec![url.clone()],
                        hashes: Hashes {
                            sha1: info.sha1().unwrap_or_default(),
                        },
                        file_size: info.file_length,
                        env: None,
                    },
                    target,
                ));
            } else if target.is_file() {
                // User already manually downloaded & placed this author-restricted file.
                tracked_files.push(rel_str);
            } else {
                restricted_missing.push((
                    info.file_name.clone(),
                    info.manual_download_url(None, "mc-mods"),
                ));
            }
        }
    }

    for file in &pack.files {
        if file.env.as_ref().is_some_and(|e| e.client != "required") {
            continue;
        }
        let rel = safe_path(&file.path)?;
        let target = game.join(&rel);
        if !paths.insert(target.clone()) {
            return Err(error(format!("Duplicate modpack file: {}", file.path)));
        }
        total_bytes = total_bytes.saturating_add(file.file_size);
        if total_bytes > 4 * ARCHIVE_LIMIT {
            return Err(error("Modpack downloads exceed 4 GiB."));
        }
        tracked_files.push(file.path.clone());
        files.push((file.clone(), target));
    }
    let total_files = files.len();
    let completed = Arc::new(AtomicUsize::new(0));
    let downloaded = Arc::new(AtomicU64::new(0));
    let on_progress = Arc::new(on_progress);

    if total_files > 0 {
        on_progress(StageProgress {
            stage: format!("Downloading modpack components (0/{total_files})..."),
            completed_files: 0,
            total_files,
            downloaded_bytes: 0,
            total_bytes,
            current_file: String::new(),
            indeterminate: false,
        });
    }

    let progress_cb = Arc::clone(&on_progress);
    let completed_ref = Arc::clone(&completed);
    let downloaded_ref = Arc::clone(&downloaded);
    stream::iter(files.into_iter().map(move |(file, target)| {
        let completed_c = Arc::clone(&completed_ref);
        let downloaded_c = Arc::clone(&downloaded_ref);
        let progress_c = Arc::clone(&progress_cb);
        async move {
            tokio::fs::create_dir_all(
                target
                    .parent()
                    .ok_or_else(|| error("Invalid modpack path."))?,
            )
            .await
            .map_err(error)?;
            let mut last = error("Modpack file does not have any download mirrors.");
            for url in &file.downloads {
                match download(
                    client,
                    url,
                    file.file_size,
                    if file.hashes.sha1.is_empty() {
                        None
                    } else {
                        Some(&file.hashes.sha1)
                    },
                    &target,
                )
                .await
                {
                    Ok(()) => {
                        let done = completed_c.fetch_add(1, Ordering::Relaxed) + 1;
                        let bytes = downloaded_c.fetch_add(file.file_size, Ordering::Relaxed)
                            + file.file_size;
                        let current = Path::new(&file.path)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(&file.path)
                            .to_string();
                        progress_c(StageProgress {
                            stage: format!(
                                "Downloading modpack components ({done}/{total_files})..."
                            ),
                            completed_files: done,
                            total_files,
                            downloaded_bytes: bytes,
                            total_bytes,
                            current_file: current,
                            indeterminate: false,
                        });
                        return Ok(());
                    }
                    Err(err) => last = err,
                }
            }
            Err(error(format!("{}: {last}", file.path)))
        }
    }))
    .buffer_unordered(crate::services::download::DEFAULT_MAX_CONCURRENT_DOWNLOADS)
    .try_collect::<Vec<()>>()
    .await?;

    on_progress(StageProgress {
        stage: "Extracting modpack overrides...".to_string(),
        completed_files: total_files,
        total_files,
        downloaded_bytes: total_bytes,
        total_bytes,
        current_file: String::new(),
        indeterminate: true,
    });

    let prefixes = pack.override_prefixes.clone();
    let custom_jar_entry = pack.custom_jar_entry.clone();
    let jar_mod_entries = pack.jar_mod_entries.clone();
    let metadata_entries = pack.metadata_entries.clone();
    let mc_version_for_manifest = pack.minecraft.clone();
    let loader_for_manifest = pack.loader.clone();
    let mods_dir_for_cf = game.join("mods");
    let override_files = tokio::task::spawn_blocking(move || -> Result<Vec<String>> {
        let mut zip = archive(&source)?;
        let mut total = 0u64;
        let mut extracted = Vec::new();
        for prefix in prefixes {
            if prefix.is_empty() {
                continue;
            }
            for i in 0..zip.len() {
                let file = zip.by_index(i).map_err(error)?;
                let Some(relative) = file.name().strip_prefix(&prefix).map(str::to_owned) else {
                    continue;
                };
                if file.is_dir() {
                    continue;
                }
                let dest = game.join(safe_path(&relative)?);
                if file.is_symlink() {
                    return Err(error("Symbolic links are not supported in modpacks."));
                }
                let size = file.size();
                total = total.saturating_add(size);
                if total > 4 * ARCHIVE_LIMIT {
                    return Err(error("Extracted modpack exceeds 4 GiB."));
                }
                std::fs::create_dir_all(
                    dest.parent()
                        .ok_or_else(|| error("Invalid modpack path."))?,
                )
                .map_err(error)?;
                let mut output = File::create(&dest).map_err(error)?;
                if std::io::copy(&mut file.take(size + 1), &mut output).map_err(error)? != size {
                    return Err(error("Invalid modpack entry size."));
                }
                extracted.push(relative);
            }
        }

        // Extrai metadados originais (instance.cfg, mmc-pack.json, patches/*.json) e registra
        // customjar / jarmods no InstanceComponentManifest da instância.
        if let Some(instance_root) = game.parent() {
            for (zip_name, dest_rel) in metadata_entries {
                if let Ok(file) = zip.by_name(&zip_name) {
                    if file.is_dir() || file.is_symlink() {
                        continue;
                    }
                    let dest = instance_root.join(safe_path(&dest_rel)?);
                    if let Some(parent) = dest.parent() {
                        std::fs::create_dir_all(parent).map_err(error)?;
                    }
                    let size = file.size().min(16 * 1024 * 1024);
                    let mut output = File::create(&dest).map_err(error)?;
                    let _ = std::io::copy(&mut file.take(size), &mut output).map_err(error)?;
                }
            }

            let has_jar_components = custom_jar_entry.is_some() || !jar_mod_entries.is_empty();
            if has_jar_components {
                use crate::core::components::manager::{
                    ComponentManifest, ManagedComponent, ManagedComponentKind,
                };
                let mut comps = vec![
                    ManagedComponent {
                        uid: "org.lwjgl".into(),
                        name: "LWJGL".into(),
                        version: "Auto".into(),
                        kind: ManagedComponentKind::Lwjgl,
                        enabled: true,
                        customized: false,
                        required: true,
                        local_file: None,
                    },
                    ManagedComponent {
                        uid: "net.minecraft".into(),
                        name: "Minecraft".into(),
                        version: mc_version_for_manifest.clone(),
                        kind: ManagedComponentKind::Minecraft,
                        enabled: true,
                        customized: false,
                        required: true,
                        local_file: None,
                    },
                ];
                if let Some((kind, ver)) = &loader_for_manifest {
                    comps.push(ManagedComponent {
                        uid: format!("loader.{}", kind.short_name().to_lowercase()),
                        name: kind.label().to_string(),
                        version: ver.clone(),
                        kind: ManagedComponentKind::Modloader,
                        enabled: true,
                        customized: false,
                        required: false,
                        local_file: None,
                    });
                }
                let mut manifest = ComponentManifest {
                    schema_version: 1,
                    components: comps,
                };
                let tmp_jar_dir = instance_root.join(".crab-import-jars");
                std::fs::create_dir_all(&tmp_jar_dir).map_err(error)?;

                if let Some(jar_zip_name) = custom_jar_entry
                    && let Ok(file) = zip.by_name(&jar_zip_name)
                    && !file.is_dir()
                    && !file.is_symlink()
                {
                    let fname = Path::new(&jar_zip_name)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("custom-minecraft.jar");
                    let tmp_jar = tmp_jar_dir.join(fname);
                    let size = file.size();
                    total = total.saturating_add(size);
                    if total > 4 * ARCHIVE_LIMIT {
                        return Err(error("Extracted modpack exceeds 4 GiB."));
                    }
                    let mut output = File::create(&tmp_jar).map_err(error)?;
                    if std::io::copy(&mut file.take(size + 1), &mut output).map_err(error)? != size
                    {
                        return Err(error("Invalid custom JAR entry size."));
                    }
                    manifest.replace_minecraft_jar(instance_root, &tmp_jar)?;
                }

                for mod_zip_name in jar_mod_entries {
                    if let Ok(file) = zip.by_name(&mod_zip_name)
                        && !file.is_dir()
                        && !file.is_symlink()
                    {
                        let fname = Path::new(&mod_zip_name)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("jarmod.jar");
                        let tmp_jar = tmp_jar_dir.join(fname);
                        let size = file.size();
                        total = total.saturating_add(size);
                        if total > 4 * ARCHIVE_LIMIT {
                            return Err(error("Extracted modpack exceeds 4 GiB."));
                        }
                        let mut output = File::create(&tmp_jar).map_err(error)?;
                        if std::io::copy(&mut file.take(size + 1), &mut output).map_err(error)?
                            != size
                        {
                            return Err(error("Invalid jar mod entry size."));
                        }
                        manifest.add_jar_mod(instance_root, &tmp_jar)?;
                    }
                }

                let _ = std::fs::remove_dir_all(&tmp_jar_dir);
                manifest.save(instance_root)?;
            }
        }
        Ok(extracted)
    })
    .await
    .map_err(error)??;
    if !cf_mod_records.is_empty() {
        let _ = std::fs::create_dir_all(&mods_dir_for_cf);
        let mut idx = ModIndex::load(&mods_dir_for_cf);
        for rec in cf_mod_records {
            idx.upsert(rec);
        }
        let _ = idx.save(&mods_dir_for_cf);
    }

    if !restricted_missing.is_empty() {
        let list = restricted_missing
            .iter()
            .take(8)
            .map(|(name, url)| format!("• {name}: {url}"))
            .collect::<Vec<_>>()
            .join("\n");
        let extra = if restricted_missing.len() > 8 {
            format!("\n... and {} more", restricted_missing.len() - 8)
        } else {
            String::new()
        };
        return Err(error(format!(
            "CurseForge authors disabled third-party downloads for {} required file(s). Download them manually into the instance's mods folder:\n{list}{extra}",
            restricted_missing.len()
        )));
    }

    tracked_files.extend(override_files);
    tracked_files.sort();
    tracked_files.dedup();
    Ok(tracked_files)
}

fn is_protected_user_path(relative: &str) -> bool {
    relative == "servers.dat"
        || relative == "options.txt"
        || relative.starts_with("saves/")
        || relative.starts_with("screenshots/")
        || relative.starts_with("logs/")
}

/// Aplica os arquivos preparados de uma atualização de modpack na pasta `.minecraft` da instância,
/// removendo arquivos obsoletos do modpack anterior sem apagar mundos, screenshots ou servidores do usuário.
pub async fn sync_staged_update(
    staged_game: PathBuf,
    target_game: PathBuf,
    previous_managed: Vec<String>,
    new_managed: Vec<String>,
) -> Result<()> {
    tokio::task::spawn_blocking(move || -> Result<()> {
        let new_set: std::collections::HashSet<&str> =
            new_managed.iter().map(String::as_str).collect();

        for old_rel in &previous_managed {
            if new_set.contains(old_rel.as_str()) || is_protected_user_path(old_rel) {
                continue;
            }
            let Ok(rel) = safe_path(old_rel) else {
                continue;
            };
            let candidate = target_game.join(rel);
            if candidate.is_file() {
                let _ = std::fs::remove_file(&candidate);
            }
        }

        for rel_str in &new_managed {
            let rel = safe_path(rel_str)?;
            let src = staged_game.join(&rel);
            if !src.is_file() {
                continue;
            }
            let dst = target_game.join(&rel);
            // Preserva options.txt e saves já existentes do usuário durante atualização.
            if is_protected_user_path(rel_str) && dst.exists() {
                continue;
            }
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent).map_err(error)?;
            }
            std::fs::copy(&src, &dst).map_err(error)?;
        }

        // Remove do ModIndex entradas cujos arquivos não existem mais após a atualização.
        let mods_dir = target_game.join("mods");
        if mods_dir.is_dir() {
            let mut index = ModIndex::load(&mods_dir);
            let before = index.mods.len();
            index.mods.retain(|rec| {
                let base = rec.file_name.trim_end_matches(".disabled");
                mods_dir.join(base).exists() || mods_dir.join(format!("{base}.disabled")).exists()
            });
            if index.mods.len() != before {
                let _ = index.save(&mods_dir);
            }
        }

        Ok(())
    })
    .await
    .map_err(error)?
}

/// Enriquece `.minecraft/mods/.crab-mods-index.json` e o cache de ícones consultando
/// os hashes SHA-1 dos arquivos `.jar` instalados na API em lote do Modrinth.
/// Funciona tanto para modpacks do Modrinth quanto para arquivos importados localmente.
pub async fn enrich_installed_mods_metadata(
    client: &Client,
    mods_dir: &Path,
    cache_dir: &Path,
) -> usize {
    if !mods_dir.is_dir() {
        return 0;
    }

    let mods_dir_owned = mods_dir.to_path_buf();
    let hash_to_files: HashMap<String, Vec<String>> = tokio::task::spawn_blocking(move || {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        let Ok(entries) = std::fs::read_dir(&mods_dir_owned) else {
            return map;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !name.ends_with(".jar") && !name.ends_with(".jar.disabled") {
                continue;
            }
            if let Ok(mut f) = File::open(&path) {
                let mut hasher = Sha1::new();
                let mut buf = [0u8; 16384];
                let mut ok = true;
                loop {
                    match f.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => hasher.update(&buf[..n]),
                        Err(_) => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    let digest = format!("{:x}", hasher.finalize());
                    map.entry(digest).or_default().push(name.to_string());
                }
            }
        }
        map
    })
    .await
    .unwrap_or_default();

    if hash_to_files.is_empty() {
        return 0;
    }

    #[derive(Deserialize)]
    struct MrVersionMatch {
        id: String,
        project_id: String,
        #[serde(default)]
        version_number: String,
    }
    #[derive(Deserialize)]
    struct MrProjectSummary {
        id: String,
        #[serde(default)]
        slug: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        icon_url: Option<String>,
    }

    let hashes: Vec<String> = hash_to_files.keys().cloned().collect();
    let mut matched_versions: HashMap<String, MrVersionMatch> = HashMap::new();
    for chunk in hashes.chunks(100) {
        let body = serde_json::json!({
            "hashes": chunk,
            "algorithm": "sha1",
        });
        if let Ok(resp) = crate::core::mods::platform::modrinth_request(
            client.post(format!("{MODRINTH_API_BASE}/version_files")),
        )
        .json(&body)
        .send()
        .await
            && let Ok(ok_resp) = resp.error_for_status()
            && let Ok(parsed) = ok_resp.json::<HashMap<String, MrVersionMatch>>().await
        {
            matched_versions.extend(parsed);
        }
    }

    if matched_versions.is_empty() {
        return 0;
    }

    let mut project_ids: Vec<String> = matched_versions
        .values()
        .map(|v| v.project_id.clone())
        .collect();
    project_ids.sort();
    project_ids.dedup();

    let mut projects: HashMap<String, MrProjectSummary> = HashMap::new();
    for chunk in project_ids.chunks(100) {
        let Ok(ids_json) = serde_json::to_string(chunk) else {
            continue;
        };
        if let Ok(resp) = crate::core::mods::platform::modrinth_request(
            client.get(format!("{MODRINTH_API_BASE}/projects")),
        )
        .query(&[("ids", ids_json)])
        .send()
        .await
            && let Ok(ok_resp) = resp.error_for_status()
            && let Ok(list) = ok_resp.json::<Vec<MrProjectSummary>>().await
        {
            for proj in list {
                projects.insert(proj.id.clone(), proj);
            }
        }
    }

    // Baixa e armazena os ícones em cache em paralelo para carregamento instantâneo na lista de Mods.
    let icon_jobs: Vec<(String, String)> = projects
        .values()
        .filter_map(|p| {
            p.icon_url
                .as_deref()
                .filter(|u| !u.trim().is_empty())
                .map(|u| (p.id.clone(), u.to_string()))
        })
        .collect();
    let cache_dir_owned = cache_dir.to_path_buf();
    stream::iter(icon_jobs.into_iter().map(|(pid, url)| {
        let cache = cache_dir_owned.clone();
        async move {
            let _ =
                fetch_and_cache_mod_icon(client, &cache, ModProvider::Modrinth, &pid, &url).await;
        }
    }))
    .buffer_unordered(crate::services::download::DEFAULT_MAX_CONCURRENT_DOWNLOADS)
    .collect::<Vec<()>>()
    .await;

    let mut index = ModIndex::load(mods_dir);
    let mut updated = 0usize;
    for (hash, version) in &matched_versions {
        let Some(files) = hash_to_files.get(hash) else {
            continue;
        };
        let proj = projects.get(&version.project_id);
        let title = proj
            .map(|p| p.title.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| version.project_id.clone());
        let description = proj.map(|p| p.description.clone()).unwrap_or_default();
        let homepage_url = proj
            .map(|p| {
                if p.slug.is_empty() {
                    format!("https://modrinth.com/mod/{}", p.id)
                } else {
                    format!("https://modrinth.com/mod/{}", p.slug)
                }
            })
            .unwrap_or_else(|| format!("https://modrinth.com/mod/{}", version.project_id));

        for file_name in files {
            index.upsert(InstalledModRecord {
                provider: ModProvider::Modrinth,
                project_id: version.project_id.clone(),
                version_id: version.id.clone(),
                version_number: version.version_number.clone(),
                file_name: file_name.clone(),
                title: title.clone(),
                homepage_url: homepage_url.clone(),
                author: String::new(),
                description: description.clone(),
                sha1: Some(hash.clone()),
                installed_at: Utc::now(),
            });
            updated += 1;
        }
    }

    if updated > 0 {
        let _ = index.save(mods_dir);
    }
    updated
}

pub async fn download_archive(client: &Client, url: &str, hash: &str, dest: &Path) -> Result<()> {
    download(client, url, ARCHIVE_LIMIT, Some(hash), dest).await
}

pub async fn download_icon(client: &Client, url: &str, dest: &Path) -> Result<()> {
    let parsed = reqwest::Url::parse(url).map_err(error)?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err(error("Unsupported icon URL scheme."));
    }
    let mut response = client
        .get(parsed)
        .send()
        .await
        .map_err(|err| error(err.without_url()))?
        .error_for_status()
        .map_err(|err| error(err.without_url()))?;
    let mut file = tokio::fs::File::create(dest).await.map_err(error)?;
    let mut length = 0u64;
    use tokio::io::AsyncWriteExt;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| error(err.without_url()))?
    {
        length += chunk.len() as u64;
        if length > ICON_LIMIT {
            return Err(error("Icon download exceeds size limit."));
        }
        file.write_all(&chunk).await.map_err(error)?;
    }
    file.flush().await.map_err(error)?;
    Ok(())
}

fn extract_zip_safely(archive_path: &Path, target_dir: &Path) -> Result<Vec<String>> {
    let file = File::open(archive_path).map_err(error)?;
    let mut zip = ZipArchive::new(file).map_err(error)?;
    let mut extracted = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(error)?;
        let raw_name = entry.name().replace('\\', "/");
        if entry.is_dir() || raw_name.ends_with('/') {
            continue;
        }
        let rel = match safe_path(&raw_name) {
            Ok(p) => p,
            Err(_) => continue,
        };
        let out_path = target_dir.join(&rel);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(error)?;
        }
        let mut out_file = File::create(&out_path).map_err(error)?;
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).map_err(error)?;
        out_file.write_all(&buf).map_err(error)?;
        extracted.push(rel.to_string_lossy().replace('\\', "/"));
    }
    Ok(extracted)
}

pub async fn stage_ftb_version_with_progress<F>(
    client: &Client,
    pack_id: u64,
    version_id: u64,
    game_dir: PathBuf,
    on_progress: F,
) -> Result<(String, Option<(ModloaderKind, String)>, Vec<String>)>
where
    F: Fn(StageProgress) + Send + Sync + 'static,
{
    tokio::fs::create_dir_all(&game_dir).await.map_err(error)?;
    let on_progress = Arc::new(on_progress);
    on_progress(StageProgress {
        stage: "Fetching FTB modpack version manifest...".into(),
        completed_files: 0,
        total_files: 0,
        downloaded_bytes: 0,
        total_bytes: 0,
        current_file: String::new(),
        indeterminate: true,
    });

    let manifest =
        crate::core::mods::ftb::fetch_version_manifest(client, pack_id, version_id).await?;

    // Resolve any CurseForge-hosted files in batches without bypassing distribution rules.
    let cf_file_ids: Vec<u64> = manifest
        .files
        .iter()
        .filter(|f| f.url.trim().is_empty())
        .filter_map(|f| f.curseforge_file_id)
        .collect();
    let mut cf_urls: HashMap<u64, String> = HashMap::new();
    if !cf_file_ids.is_empty() {
        let resolved =
            crate::core::mods::curseforge::fetch_files_batch(client, &cf_file_ids).await?;
        for (file_id, item) in resolved {
            if let Some(url) = item.download_url.filter(|u| !u.trim().is_empty()) {
                cf_urls.insert(file_id, url);
            }
        }
    }

    let mut jobs: Vec<(String, String, Option<String>, u64)> = Vec::new();
    let mut restricted_count = 0usize;
    for f in &manifest.files {
        let rel = safe_path(&f.rel_path)?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let resolved_url = if !f.url.trim().is_empty() {
            Some(f.url.clone())
        } else if let Some(cf_id) = f.curseforge_file_id {
            cf_urls.get(&cf_id).cloned()
        } else {
            None
        };
        match resolved_url {
            Some(u) => jobs.push((rel_str, u, f.sha1.clone(), f.size)),
            None => restricted_count += 1,
        }
    }

    if restricted_count > 0 && jobs.is_empty() {
        return Err(error(format!(
            "FTB modpack requires {restricted_count} file(s) whose third-party distribution is restricted."
        )));
    }

    let total_files = jobs.len();
    let total_bytes: u64 = jobs.iter().map(|j| j.3).sum();
    let completed = Arc::new(AtomicUsize::new(0));
    let downloaded_bytes = Arc::new(AtomicU64::new(0));
    let tracked: Vec<String> = jobs.iter().map(|j| j.0.clone()).collect();

    stream::iter(jobs)
        .map(|(rel_path, url, sha1, size)| {
            let client = client.clone();
            let dest = game_dir.join(&rel_path);
            let completed = Arc::clone(&completed);
            let downloaded_bytes = Arc::clone(&downloaded_bytes);
            let on_progress = Arc::clone(&on_progress);
            async move {
                crate::core::mods::ftb::download_ftb_file(&client, &url, sha1.as_deref(), &dest)
                    .await?;
                let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                let bytes = downloaded_bytes.fetch_add(size, Ordering::Relaxed) + size;
                on_progress(StageProgress {
                    stage: format!("Downloading FTB files ({done}/{total_files})..."),
                    completed_files: done,
                    total_files,
                    downloaded_bytes: bytes,
                    total_bytes,
                    current_file: rel_path,
                    indeterminate: false,
                });
                Ok::<(), LauncherError>(())
            }
        })
        .buffer_unordered(6)
        .try_collect::<Vec<()>>()
        .await?;

    let loader_tuple = manifest.modloader.map(|m| (m.kind, m.version));
    Ok((manifest.minecraft_version, loader_tuple, tracked))
}

pub async fn stage_technic_build_with_progress<F>(
    client: &Client,
    slug: &str,
    build_id: &str,
    game_dir: PathBuf,
    on_progress: F,
) -> Result<(String, Option<(ModloaderKind, String)>, Vec<String>)>
where
    F: Fn(StageProgress) + Send + Sync + 'static,
{
    tokio::fs::create_dir_all(&game_dir).await.map_err(error)?;
    let on_progress = Arc::new(on_progress);
    on_progress(StageProgress {
        stage: "Fetching Technic modpack metadata...".into(),
        completed_files: 0,
        total_files: 0,
        downloaded_bytes: 0,
        total_bytes: 0,
        current_file: String::new(),
        indeterminate: true,
    });

    let builds = crate::core::mods::technic::fetch_builds(client, slug).await?;
    let selected = builds
        .into_iter()
        .find(|b| b.build_id == build_id)
        .ok_or_else(|| error("Selected Technic modpack build was not found."))?;

    let temp_dir = tempfile::tempdir().map_err(error)?;
    let mut tracked_files = Vec::new();
    let mut mc_version = selected.minecraft.clone();
    let mut loader_tuple: Option<(ModloaderKind, String)> = None;

    if let Some(solder_url) = selected.solder_url.as_deref() {
        let solder_build =
            crate::core::mods::technic::fetch_solder_build(client, solder_url, slug, build_id)
                .await?;
        if !solder_build.minecraft.trim().is_empty() {
            mc_version = solder_build.minecraft;
        }
        if let Some(forge_ver) = solder_build.forge {
            loader_tuple = Some((ModloaderKind::Forge, forge_ver));
        }

        let total_files = solder_build.mods.len();
        let completed = Arc::new(AtomicUsize::new(0));
        let temp_root = temp_dir.path().to_path_buf();

        let extracted_batches: Vec<Vec<String>> =
            stream::iter(solder_build.mods.into_iter().enumerate())
                .map(|(idx, mod_entry)| {
                    let client = client.clone();
                    let archive_path = temp_root.join(format!("solder-{idx}.zip"));
                    let game_dir = game_dir.clone();
                    let completed = Arc::clone(&completed);
                    let on_progress = Arc::clone(&on_progress);
                    async move {
                        crate::core::mods::technic::download_technic_archive(
                            &client,
                            &mod_entry.url,
                            &archive_path,
                        )
                        .await?;
                        let ap = archive_path.clone();
                        let gd = game_dir.clone();
                        let extracted =
                            tokio::task::spawn_blocking(move || extract_zip_safely(&ap, &gd))
                                .await
                                .map_err(|e| error(e.to_string()))??;
                        let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                        on_progress(StageProgress {
                            stage: format!(
                                "Installing Technic Solder packages ({done}/{total_files})..."
                            ),
                            completed_files: done,
                            total_files,
                            downloaded_bytes: 0,
                            total_bytes: 0,
                            current_file: format!("{} {}", mod_entry.name, mod_entry.version),
                            indeterminate: false,
                        });
                        Ok::<Vec<String>, LauncherError>(extracted)
                    }
                })
                .buffer_unordered(4)
                .try_collect()
                .await?;

        for batch in extracted_batches {
            tracked_files.extend(batch);
        }
    } else if let Some(zip_url) = selected.direct_zip_url.as_deref() {
        on_progress(StageProgress {
            stage: "Downloading Technic modpack archive...".into(),
            completed_files: 0,
            total_files: 1,
            downloaded_bytes: 0,
            total_bytes: 0,
            current_file: slug.to_string(),
            indeterminate: true,
        });
        let archive_path = temp_dir.path().join("technic-pack.zip");
        crate::core::mods::technic::download_technic_archive(client, zip_url, &archive_path)
            .await?;
        on_progress(StageProgress {
            stage: "Extracting Technic modpack archive...".into(),
            completed_files: 0,
            total_files: 1,
            downloaded_bytes: 0,
            total_bytes: 0,
            current_file: slug.to_string(),
            indeterminate: true,
        });
        let ap = archive_path.clone();
        let gd = game_dir.clone();
        tracked_files = tokio::task::spawn_blocking(move || extract_zip_safely(&ap, &gd))
            .await
            .map_err(|e| error(e.to_string()))??;
    } else {
        return Err(error(
            "Selected Technic modpack build has no downloadable source.",
        ));
    }

    if mc_version.trim().is_empty() {
        return Err(error(
            "Technic modpack metadata did not specify a Minecraft version.",
        ));
    }

    Ok((mc_version, loader_tuple, tracked_files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::version::VersionType, platform::paths::AppPaths,
        services::instance_manager::InstanceManager,
    };
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for (name, contents) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(contents).unwrap();
        }
        zip.finish().unwrap();
    }

    const INDEX: &[u8] = br#"{
        "name":"Test Pack","game":"minecraft","formatVersion":1,
        "dependencies":{"minecraft":"1.20.1","fabric-loader":"0.16.10"},"files":[]
    }"#;

    #[test]
    fn curseforge_manifest_inspect_supports_fabric_forge_and_neoforge() {
        let tmp = tempfile::tempdir().unwrap();
        let cases = [
            (
                "cf-fabric.zip",
                "1.21.1",
                "fabric-0.16.10",
                ModloaderKind::Fabric,
                "0.16.10",
            ),
            (
                "cf-forge.zip",
                "1.20.1",
                "forge-47.3.0",
                ModloaderKind::Forge,
                "47.3.0",
            ),
            (
                "cf-neoforge.zip",
                "1.21.1",
                "neoforge-21.1.72",
                ModloaderKind::NeoForge,
                "21.1.72",
            ),
        ];
        for (file_name, mc, loader_id, expected_kind, expected_ver) in cases {
            let bundle = tmp.path().join(file_name);
            let manifest = format!(
                r#"{{
                    "minecraft": {{
                        "version": "{mc}",
                        "modLoaders": [{{ "id": "{loader_id}", "primary": true }}]
                    }},
                    "manifestType": "minecraftModpack",
                    "manifestVersion": 1,
                    "name": "CF Pack {mc}",
                    "version": "1.0.0",
                    "author": "Tester",
                    "overrides": "overrides",
                    "files": [
                        {{ "projectID": 238222, "fileID": 5101366, "required": true }}
                    ]
                }}"#
            );
            make_zip(
                &bundle,
                &[
                    ("manifest.json", manifest.as_bytes()),
                    ("overrides/options.txt", b"fov:0.0\n"),
                ],
            );
            let pack = inspect(&bundle).unwrap();
            assert_eq!(pack.name, format!("CF Pack {mc}"));
            assert_eq!(pack.minecraft, mc);
            assert_eq!(pack.loader, Some((expected_kind, expected_ver.to_string())));
            assert_eq!(pack.curseforge_files.len(), 1);
            assert_eq!(pack.curseforge_files[0].project_id, 238222);
            assert_eq!(pack.curseforge_files[0].file_id, 5101366);
        }
    }

    #[test]
    fn zip_metadata_loads_the_prism_icon_from_the_icons_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = tmp.path().join("Imported Pack.zip");
        let mut icon = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba([24, 48, 72, 255]))
            .write_to(&mut icon, image::ImageFormat::Png)
            .unwrap();
        make_zip(
            &bundle,
            &[
                (
                    "pack/instance.cfg",
                    b"[General]\nName = The Modpack\niconKey=crest\n",
                ),
                (
                    "pack/mmc-pack.json",
                    br#"{"components":[{"uid":"net.minecraft","version":"1.20.1"}]}"#,
                ),
                ("pack/icons/crest.png", icon.get_ref()),
            ],
        );

        let pack = inspect(&bundle).unwrap();
        assert_eq!(pack.name, "The Modpack");
        assert_eq!(pack.icon.as_deref(), Some(icon.get_ref().as_slice()));
    }

    #[test]
    fn exports_selected_files_and_importable_metadata_in_both_formats() {
        use crate::core::{
            components::model::ModloaderSpec, instance::InstanceMetadata, version::VersionType,
        };

        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        for folder in ["config", "mods", "saves"] {
            std::fs::create_dir_all(game.join(folder)).unwrap();
            std::fs::write(game.join(folder).join("example"), folder).unwrap();
        }
        std::fs::write(game.join("saves/session.lock"), b"lock").unwrap();
        let mut instance =
            InstanceMetadata::new("Example", "1.20.1", VersionType::Release, "example").unwrap();
        instance.modloader_spec = Some(ModloaderSpec {
            kind: ModloaderKind::Fabric,
            version: "0.16.10".into(),
        });

        for (format, prefix) in [
            (ExportFormat::CrabZip, ".minecraft"),
            (ExportFormat::Modrinth, "client-overrides"),
        ] {
            let files = export_files(&game, format).unwrap();
            assert_eq!(files.len(), 3);
            assert!(files[0].included);
            assert_eq!(files[1].included, matches!(format, ExportFormat::CrabZip));
            assert!(!files[2].included);

            let destination = tmp.path().join(format!("pack.{}", format.extension()));
            let mut milestones = Vec::new();
            export_instance(
                &instance,
                &game,
                format,
                &["config/example".into()],
                &destination,
                |completed, file| milestones.push((completed, file.map(str::to_owned))),
                &Default::default(),
            )
            .unwrap();
            assert_eq!(milestones, [(0, Some("config/example".into())), (1, None)]);
            let pack = inspect(&destination).unwrap();
            assert_eq!(pack.name, instance.name);
            assert_eq!(pack.minecraft, instance.minecraft_version);
            assert_eq!(pack.loader, Some((ModloaderKind::Fabric, "0.16.10".into())));

            let mut zip = archive(&destination).unwrap();
            assert_eq!(
                entry(&mut zip, &format!("{prefix}/config/example"), 100)
                    .unwrap()
                    .unwrap(),
                b"config"
            );
            assert!(
                entry(&mut zip, &format!("{prefix}/mods/example"), 100)
                    .unwrap()
                    .is_none()
            );
            let original = std::fs::read(&destination).unwrap();
            assert!(
                export_instance(
                    &instance,
                    &game,
                    format,
                    &["config/deleted".into()],
                    &destination,
                    |_, _| {},
                    &Default::default(),
                )
                .is_err()
            );
            let cancellation = tokio_util::sync::CancellationToken::new();
            assert!(matches!(
                export_instance(
                    &instance,
                    &game,
                    format,
                    &["config/example".into()],
                    &destination,
                    |_, _| cancellation.cancel(),
                    &cancellation,
                ),
                Err(LauncherError::Cancelled)
            ));
            assert_eq!(std::fs::read(destination).unwrap(), original);
        }
    }

    #[tokio::test]
    async fn modpack_import_persists_name_icon_and_client_overrides() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(tmp.path());
        let manager = InstanceManager::new(paths.clone());
        std::fs::create_dir_all(paths.instances_dir()).unwrap();
        let zip = tmp.path().join("test.mrpack");
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(1, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        make_zip(
            &zip,
            &[
                ("modrinth.index.json", INDEX),
                ("icon.png", png.get_ref()),
                ("overrides/config/options.txt", b"base"),
                ("client-overrides/config/options.txt", b"client"),
                ("server-overrides/server.properties", b"server"),
            ],
        );
        let pack = inspect(&zip).unwrap();
        assert_eq!(pack.loader, Some((ModloaderKind::Fabric, "0.16.10".into())));
        let staging = tempfile::tempdir_in(paths.instances_dir()).unwrap();
        let source = staging.path().join("instance");
        let managed_files = stage(&Client::new(), &pack, zip, source.join(".minecraft"))
            .await
            .unwrap();
        assert!(managed_files.iter().any(|p| p == "config/options.txt"));
        let instance = manager
            .publish_import(
                &source,
                &pack.name,
                &pack.minecraft,
                VersionType::Release,
                None,
                None,
                None,
                pack.icon.as_deref(),
            )
            .await
            .unwrap();
        let stored = InstanceManager::new(paths.clone())
            .find_by_id(&instance.id)
            .await
            .unwrap();
        assert_eq!(stored.name, "Test Pack");
        let key = stored.icon_key.unwrap();
        assert!(paths.icons_dir().join(&key).is_file());
        let game = paths.instance_game_dir(&stored.dir_name);
        assert_eq!(
            std::fs::read(game.join("config/options.txt")).unwrap(),
            b"client"
        );
        assert!(!game.join("server.properties").exists());
        manager
            .rename_managed_icon(&key, "Renamed Pack Icon")
            .unwrap();
        assert!(
            manager
                .list_managed_icons_with_names()
                .iter()
                .any(|(id, name, _)| id == &key && name == "Renamed Pack Icon")
        );
        assert_eq!(manager.delete_managed_icon(&key).await.unwrap(), 1);
        assert!(
            manager
                .find_by_id(&instance.id)
                .await
                .unwrap()
                .icon_key
                .is_none()
        );
        assert!(!paths.icons_dir().join(key).exists());
    }

    #[tokio::test]
    async fn modpack_rejects_archive_paths_outside_the_game_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("bad.zip");
        make_zip(
            &zip,
            &[
                ("modrinth.index.json", INDEX),
                ("overrides/../outside.txt", b"outside"),
            ],
        );
        let pack = inspect(&zip).unwrap();
        assert!(
            stage(&Client::new(), &pack, zip, tmp.path().join("game"))
                .await
                .is_err()
        );
        assert!(!tmp.path().join("outside.txt").exists());
    }

    #[tokio::test]
    async fn modpack_import_reads_nested_prism_instance() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("prism.zip");
        make_zip(
            &zip,
            &[
                ("Export/instance.cfg", b"name=Prism Export"),
                (
                    "Export/mmc-pack.json",
                    br#"{"components":[{"uid":"net.minecraft","version":"1.20.1"}]}"#,
                ),
                ("Export/.minecraft/mods/example.jar", b"mod contents"),
            ],
        );
        let pack = inspect(&zip).unwrap();
        assert_eq!(pack.name, "Prism Export");
        let game = tmp.path().join("game");
        stage(&Client::new(), &pack, zip, game.clone())
            .await
            .unwrap();
        assert_eq!(
            std::fs::read(game.join("mods/example.jar")).unwrap(),
            b"mod contents"
        );
    }

    #[tokio::test]
    async fn sync_staged_update_replaces_obsolete_mods_and_preserves_user_saves() {
        let tmp = tempfile::tempdir().unwrap();
        let staged = tmp.path().join("staged");
        let target = tmp.path().join("target");
        std::fs::create_dir_all(target.join("mods")).unwrap();
        std::fs::create_dir_all(target.join("saves/MyWorld")).unwrap();
        std::fs::create_dir_all(staged.join("mods")).unwrap();

        std::fs::write(target.join("mods/old.jar"), b"old").unwrap();
        std::fs::write(target.join("saves/MyWorld/level.dat"), b"world").unwrap();
        std::fs::write(target.join("options.txt"), b"user-options").unwrap();
        std::fs::write(staged.join("mods/new.jar"), b"new").unwrap();
        std::fs::write(staged.join("options.txt"), b"pack-options").unwrap();

        sync_staged_update(
            staged,
            target.clone(),
            vec!["mods/old.jar".into(), "saves/MyWorld/level.dat".into()],
            vec!["mods/new.jar".into(), "options.txt".into()],
        )
        .await
        .unwrap();

        assert!(!target.join("mods/old.jar").exists());
        assert_eq!(std::fs::read(target.join("mods/new.jar")).unwrap(), b"new");
        assert_eq!(
            std::fs::read(target.join("saves/MyWorld/level.dat")).unwrap(),
            b"world"
        );
        assert_eq!(
            std::fs::read(target.join("options.txt")).unwrap(),
            b"user-options"
        );
    }

    #[tokio::test]
    async fn prism_import_supports_customjar_component_and_icon() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("customjar-pack.zip");
        // 1x1 PNG mínimo válido
        let mut png_bytes = Vec::new();
        {
            let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 100, 50, 255]));
            img.write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        }
        make_zip(
            &zip,
            &[
                ("instance.cfg", b"name=Custom Alpha\niconKey=alpha_icon\n"),
                (
                    "mmc-pack.json",
                    br#"{"components":[{"uid":"net.minecraft","version":"b1.7.3"},{"uid":"customjar","cachedName":"Custom JAR"}]}"#,
                ),
                (
                    "patches/customjar.json",
                    br#"{"uid":"customjar","mainJar":{"MMC-filename":"custom-b1.7.3.jar","MMC-hint":"local"}}"#,
                ),
                ("libraries/custom-b1.7.3.jar", b"PK\x03\x04fake-custom-jar"),
                ("icons/alpha_icon.png", png_bytes.as_slice()),
                (".minecraft/options.txt", b"fov:0.5\n"),
            ],
        );

        let pack = inspect(&zip).expect("customjar pack should inspect cleanly");
        assert_eq!(pack.name, "Custom Alpha");
        assert_eq!(pack.minecraft, "b1.7.3");
        assert_eq!(
            pack.custom_jar_entry.as_deref(),
            Some("libraries/custom-b1.7.3.jar")
        );
        assert!(
            pack.icon.is_some(),
            "original instance icon should be extracted"
        );

        let instance_root = tmp.path().join("staged-instance");
        let game = instance_root.join(".minecraft");
        stage(&Client::new(), &pack, zip, game.clone())
            .await
            .unwrap();

        assert!(instance_root.join("patches/customjar.json").is_file());
        assert!(instance_root.join("jarmods/custom-b1.7.3.jar").is_file());
        let raw_manifest = std::fs::read_to_string(
            crate::core::components::manager::ComponentManifest::path_for(&instance_root),
        )
        .expect("components.json should be created");
        let manifest: crate::core::components::manager::ComponentManifest =
            serde_json::from_str(&raw_manifest).expect("valid components.json");
        assert!(manifest.components.iter().any(|c| {
            c.kind == crate::core::components::manager::ManagedComponentKind::CustomJar
                && c.enabled
                && c.local_file.as_deref() == Some("jarmods/custom-b1.7.3.jar")
        }));
    }

    #[test]
    fn exports_curseforge_zip_with_official_manifest_and_overrides() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("instance/.minecraft");
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::create_dir_all(game.join("config")).unwrap();
        std::fs::write(game.join("mods/jei.jar"), b"fake-jei-jar").unwrap();
        std::fs::write(game.join("mods/local-mod.jar"), b"fake-local-jar").unwrap();
        std::fs::write(game.join("config/test.toml"), b"enabled = true\n").unwrap();

        let mut instance = crate::core::instance::InstanceMetadata::new(
            "CF Pack",
            "1.20.1",
            crate::core::version::VersionType::Release,
            "cf-pack",
        )
        .unwrap();
        instance.modloader_spec = Some(crate::core::components::model::ModloaderSpec {
            kind: ModloaderKind::Forge,
            version: "47.2.0".into(),
        });

        let mut cf_res = CurseForgeExportResolution::default();
        cf_res.matched_mods.insert(
            "mods/jei.jar".into(),
            CurseForgeExportFile {
                project_id: 238222,
                file_id: 5101366,
                required: true,
            },
        );
        cf_res.unidentified_mods.push("mods/local-mod.jar".into());

        let dest = tmp.path().join("cf-pack.zip");
        let selected = vec![
            "mods/jei.jar".to_string(),
            "mods/local-mod.jar".to_string(),
            "config/test.toml".to_string(),
        ];
        export_instance_with_curseforge(
            &instance,
            &game,
            ExportFormat::CurseForge,
            &selected,
            &cf_res,
            &dest,
            |_, _| {},
            &tokio_util::sync::CancellationToken::new(),
        )
        .unwrap();

        let mut archive = ZipArchive::new(File::open(&dest).unwrap()).unwrap();
        let mut manifest_raw = String::new();
        archive
            .by_name("manifest.json")
            .unwrap()
            .read_to_string(&mut manifest_raw)
            .unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&manifest_raw).unwrap();
        assert_eq!(manifest["manifestType"], "minecraftModpack");
        assert_eq!(manifest["manifestVersion"], 1);
        assert_eq!(manifest["minecraft"]["version"], "1.20.1");
        assert_eq!(manifest["minecraft"]["modLoaders"][0]["id"], "forge-47.2.0");
        assert_eq!(manifest["files"].as_array().unwrap().len(), 1);
        assert_eq!(manifest["files"][0]["projectID"], 238222);
        assert_eq!(manifest["files"][0]["fileID"], 5101366);
        assert_eq!(manifest["overrides"], "overrides");
        // CurseForge-matched mod must NOT be duplicated into overrides/
        assert!(archive.by_name("overrides/mods/jei.jar").is_err());
        // Config and explicitly selected local mod live in overrides/
        assert!(archive.by_name("overrides/config/test.toml").is_ok());
        assert!(archive.by_name("overrides/mods/local-mod.jar").is_ok());
    }
}

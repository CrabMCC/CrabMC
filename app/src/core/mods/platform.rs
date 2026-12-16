use crate::core::components::model::ModloaderKind;
use crate::error::{LauncherError, Result};
use crate::services::download::{DownloadManager, DownloadRequest};
use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

pub const MODRINTH_API_BASE: &str = "https://api.modrinth.com/v2";
pub const CURSEFORGE_API_BASE: &str = "https://api.curseforge.com/v1";
pub const CRAB_USER_AGENT: &str = concat!(
    "CrabMC/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/CrabMCC/CrabMC)"
);

/// Tipo de conteúdo gerenciado pelo downloader unificado (Mods, Resource Packs, Shaders).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentKind {
    Mod,
    ResourcePack,
    ShaderPack,
}

impl ContentKind {
    pub fn from_id(id: &str) -> Self {
        match id {
            "resourcepacks" | "resourcepack" => Self::ResourcePack,
            "shaderpacks" | "shader" => Self::ShaderPack,
            _ => Self::Mod,
        }
    }

    pub fn as_id(self) -> &'static str {
        match self {
            Self::Mod => "mods",
            Self::ResourcePack => "resourcepacks",
            Self::ShaderPack => "shaderpacks",
        }
    }

    pub fn window_title(self) -> &'static str {
        match self {
            Self::Mod => "Download Mods",
            Self::ResourcePack => "Download Resource Packs",
            Self::ShaderPack => "Download Shaders",
        }
    }

    pub fn modrinth_project_type(self) -> &'static str {
        match self {
            Self::Mod => "mod",
            Self::ResourcePack => "resourcepack",
            Self::ShaderPack => "shader",
        }
    }

    pub fn modrinth_url_segment(self) -> &'static str {
        match self {
            Self::Mod => "mod",
            Self::ResourcePack => "resourcepack",
            Self::ShaderPack => "shader",
        }
    }

    /// CurseForge classId: 6=Mods, 12=Resource Packs, 6552=Shaders.
    pub fn curseforge_class_id(self) -> &'static str {
        match self {
            Self::Mod => "6",
            Self::ResourcePack => "12",
            Self::ShaderPack => "6552",
        }
    }

    pub fn curseforge_url_segment(self) -> &'static str {
        match self {
            Self::Mod => "mc-mods",
            Self::ResourcePack => "texture-packs",
            Self::ShaderPack => "shaders",
        }
    }

    /// Filtros de modloader (Fabric/Forge/NeoForge) só se aplicam a mods.
    pub fn uses_modloader_filter(self) -> bool {
        matches!(self, Self::Mod)
    }
}

/// Filtros de pesquisa do Content Downloader (Categories, Modloaders, Versions, Environments, Hide Installed).
#[derive(Debug, Clone, Default)]
pub struct SearchFilters {
    pub categories: Vec<String>,
    pub loaders: Vec<String>,
    pub game_version: Option<String>,
    pub client_side: bool,
    pub server_side: bool,
    pub hide_installed: bool,
}

/// Provedor de origem de um mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModProvider {
    Modrinth,
    CurseForge,
    Ftb,
    Technic,
    Local,
}

impl ModProvider {
    pub fn label(self) -> &'static str {
        match self {
            Self::Modrinth => "Modrinth",
            Self::CurseForge => "CurseForge",
            Self::Ftb => "FTB",
            Self::Technic => "Technic",
            Self::Local => "Local",
        }
    }
}

/// Ordenação suportada na busca de mods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModSortBy {
    Relevance,
    Downloads,
    Updated,
    Newest,
}

impl ModSortBy {
    pub fn from_id(id: &str) -> Self {
        match id {
            "downloads" => Self::Downloads,
            "updated" => Self::Updated,
            "newest" => Self::Newest,
            _ => Self::Relevance,
        }
    }

    pub fn modrinth_index(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
            Self::Downloads => "downloads",
            Self::Updated => "updated",
            Self::Newest => "newest",
        }
    }

    /// CurseForge sortField: 1=Featured, 2=Popularity, 3=LastUpdated, 6=TotalDownloads, 11=ReleasedDate
    pub fn curseforge_sort_field(self) -> u32 {
        match self {
            Self::Relevance => 2,
            Self::Downloads => 6,
            Self::Updated => 3,
            Self::Newest => 11,
        }
    }
}

/// Resultado resumido de busca de mod no Modrinth ou CurseForge.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModSearchResult {
    pub provider: ModProvider,
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub downloads: u64,
    pub icon_url: Option<String>,
    pub homepage_url: String,
    pub installed: bool,
}

/// Dependência obrigatória de uma versão de mod.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModDependency {
    pub provider: ModProvider,
    pub project_id: String,
    pub version_id: Option<String>,
}

/// Versão remota baixável de um mod.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModRemoteVersion {
    pub provider: ModProvider,
    pub project_id: String,
    pub version_id: String,
    pub version_number: String,
    pub name: String,
    pub file_name: String,
    pub download_url: String,
    #[serde(default)]
    pub manual_download_url: Option<String>,
    pub sha1: Option<String>,
    pub file_size: Option<u64>,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub required_dependencies: Vec<ModDependency>,
}

/// Metadados persistidos de um mod instalado para permitir Check for Updates, Change Version e View Homepage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledModRecord {
    pub provider: ModProvider,
    pub project_id: String,
    pub version_id: String,
    pub version_number: String,
    pub file_name: String,
    pub title: String,
    pub homepage_url: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    pub sha1: Option<String>,
    pub installed_at: DateTime<Utc>,
}

/// Índice local de metadados de mods em `.minecraft/mods/.crab-mods-index.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModIndex {
    pub mods: Vec<InstalledModRecord>,
}

impl ModIndex {
    pub fn path_for(mods_dir: &Path) -> PathBuf {
        mods_dir.join(".crab-mods-index.json")
    }

    pub fn load(mods_dir: &Path) -> Self {
        let path = Self::path_for(mods_dir);
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, mods_dir: &Path) -> Result<()> {
        std::fs::create_dir_all(mods_dir).map_err(|source| LauncherError::Io {
            path: mods_dir.to_path_buf(),
            source,
        })?;
        let path = Self::path_for(mods_dir);
        let tmp = mods_dir.join(".crab-mods-index.json.tmp");
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(&tmp, json).map_err(|source| LauncherError::Io {
            path: tmp.clone(),
            source,
        })?;
        std::fs::rename(&tmp, &path).map_err(|source| LauncherError::Io { path, source })
    }

    pub fn upsert(&mut self, record: InstalledModRecord) {
        if let Some(existing) = self.mods.iter_mut().find(|m| {
            m.file_name == record.file_name
                || (m.provider == record.provider && m.project_id == record.project_id)
        }) {
            *existing = record;
        } else {
            self.mods.push(record);
        }
    }

    pub fn remove_by_file(&mut self, file_name: &str) {
        let base = file_name.trim_end_matches(".disabled");
        self.mods
            .retain(|m| m.file_name.trim_end_matches(".disabled") != base);
    }

    pub fn find_by_file(&self, file_name: &str) -> Option<&InstalledModRecord> {
        let base = file_name.trim_end_matches(".disabled");
        self.mods
            .iter()
            .find(|m| m.file_name.trim_end_matches(".disabled") == base)
    }

    pub fn installed_project_ids(&self, provider: ModProvider) -> HashSet<String> {
        self.mods
            .iter()
            .filter(|m| m.provider == provider)
            .map(|m| m.project_id.clone())
            .collect()
    }

    /// Retorna apenas os `project_id`s cujos arquivos `.jar` (ou `.jar.disabled`) existem de fato
    /// no diretório `mods/` da instância atual, eliminando falsos positivos de `[installed]`.
    pub fn installed_project_ids_verified(
        &self,
        mods_dir: &Path,
        provider: ModProvider,
    ) -> HashSet<String> {
        self.mods
            .iter()
            .filter(|m| m.provider == provider)
            .filter(|m| {
                let base = m.file_name.trim_end_matches(".disabled");
                mods_dir.join(base).exists() || mods_dir.join(format!("{base}.disabled")).exists()
            })
            .map(|m| m.project_id.clone())
            .collect()
    }
}

/// Retorna a chave da API do CurseForge (delega para `curseforge::api_key()`).
pub fn curseforge_api_key() -> Option<String> {
    crate::core::mods::curseforge::api_key()
}

/// Anexa o `User-Agent` padrão e, quando configurado pelo usuário em Settings → Services,
/// o cabeçalho opcional `Authorization` do Modrinth. Consultas públicas continuam funcionando
/// normalmente sem token.
pub fn modrinth_request(req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    let req = req.header(reqwest::header::USER_AGENT, CRAB_USER_AGENT);
    if let Some(token) = crate::core::service_credentials::custom_modrinth_api_token() {
        req.header(reqwest::header::AUTHORIZATION, token)
    } else {
        req
    }
}

/// Busca conteúdo de forma unificada para qualquer provedor suportado (Modrinth, CurseForge, ...).
#[allow(clippy::too_many_arguments)]
pub async fn search_content_filtered_paged(
    client: &Client,
    provider: ModProvider,
    kind: ContentKind,
    query: &str,
    filters: &SearchFilters,
    sort: ModSortBy,
    offset: usize,
    installed_ids: &HashSet<String>,
) -> Result<(Vec<ModSearchResult>, usize)> {
    match provider {
        ModProvider::Modrinth => {
            search_modrinth_filtered_paged(
                client,
                kind,
                query,
                filters,
                sort,
                offset,
                installed_ids,
            )
            .await
        }
        ModProvider::CurseForge => {
            crate::core::mods::curseforge::search_content_filtered_paged(
                client,
                kind,
                query,
                filters,
                sort,
                offset,
                installed_ids,
            )
            .await
        }
        ModProvider::Local | ModProvider::Ftb | ModProvider::Technic => Ok((Vec::new(), 0)),
    }
}

/// Busca versões compatíveis de forma unificada para qualquer provedor suportado.
pub async fn fetch_content_versions(
    client: &Client,
    provider: ModProvider,
    kind: ContentKind,
    project_id: &str,
    mc_version: &str,
    loader: Option<ModloaderKind>,
) -> Result<Vec<ModRemoteVersion>> {
    match provider {
        ModProvider::Modrinth => {
            fetch_modrinth_versions(client, project_id, mc_version, loader).await
        }
        ModProvider::CurseForge => {
            crate::core::mods::curseforge::fetch_versions(
                client,
                project_id,
                mc_version,
                loader,
                kind.curseforge_url_segment(),
            )
            .await
        }
        ModProvider::Local | ModProvider::Ftb | ModProvider::Technic => Ok(Vec::new()),
    }
}

/// Busca detalhes e descrição rica de um projeto de forma unificada para qualquer provedor suportado.
pub async fn fetch_project_details(
    client: &Client,
    provider: ModProvider,
    project_id: &str,
) -> Result<ModProjectDetails> {
    match provider {
        ModProvider::Modrinth => fetch_modrinth_project_details(client, project_id).await,
        ModProvider::CurseForge => {
            crate::core::mods::curseforge::fetch_project_details(client, project_id).await
        }
        ModProvider::Ftb => crate::core::mods::ftb::fetch_project_details(client, project_id).await,
        ModProvider::Technic => {
            crate::core::mods::technic::fetch_project_details(client, project_id).await
        }
        ModProvider::Local => Ok(ModProjectDetails::default()),
    }
}

fn modrinth_loader_slug(loader: Option<ModloaderKind>) -> Option<&'static str> {
    match loader {
        Some(ModloaderKind::Fabric) => Some("fabric"),
        Some(ModloaderKind::Forge) => Some("forge"),
        Some(ModloaderKind::NeoForge) => Some("neoforge"),
        Some(ModloaderKind::Quilt) => Some("quilt"),
        Some(ModloaderKind::LiteLoader) => Some("liteloader"),
        None => None,
    }
}

/// Busca conteúdo na API oficial Modrinth v2 com filtros avançados (`SearchFilters`) e paginação (`offset`).
#[allow(clippy::too_many_arguments)]
pub async fn search_modrinth_filtered_paged(
    client: &Client,
    kind: ContentKind,
    query: &str,
    filters: &SearchFilters,
    sort: ModSortBy,
    offset: usize,
    installed_ids: &HashSet<String>,
) -> Result<(Vec<ModSearchResult>, usize)> {
    let mut facets: Vec<Vec<String>> = vec![vec![format!(
        "project_type:{}",
        kind.modrinth_project_type()
    )]];
    if let Some(mc_version) = filters.game_version.as_deref()
        && !mc_version.is_empty()
    {
        facets.push(vec![format!("versions:{mc_version}")]);
    }
    if kind.uses_modloader_filter() && !filters.loaders.is_empty() {
        facets.push(
            filters
                .loaders
                .iter()
                .map(|l| format!("categories:{}", l.to_lowercase()))
                .collect(),
        );
    }
    if !filters.categories.is_empty() {
        facets.push(
            filters
                .categories
                .iter()
                .map(|c| format!("categories:{}", c.to_lowercase()))
                .collect(),
        );
    }
    if filters.client_side {
        facets.push(vec![
            "client_side:required".to_string(),
            "client_side:optional".to_string(),
        ]);
    }
    if filters.server_side {
        facets.push(vec![
            "server_side:required".to_string(),
            "server_side:optional".to_string(),
        ]);
    }
    let facets_json = serde_json::to_string(&facets)?;
    let offset_str = offset.to_string();

    let resp = modrinth_request(client.get(format!("{MODRINTH_API_BASE}/search")))
        .query(&[
            ("query", query),
            ("facets", facets_json.as_str()),
            ("index", sort.modrinth_index()),
            ("offset", offset_str.as_str()),
            ("limit", "25"),
        ])
        .send()
        .await?
        .error_for_status()?;

    #[derive(Deserialize)]
    struct MrSearchResp {
        hits: Vec<MrHit>,
        #[serde(default)]
        total_hits: usize,
    }
    #[derive(Deserialize)]
    struct MrHit {
        project_id: String,
        slug: String,
        title: String,
        description: String,
        author: String,
        downloads: u64,
        icon_url: Option<String>,
    }

    let parsed: MrSearchResp = resp.json().await?;
    let total = parsed.total_hits;
    let url_seg = kind.modrinth_url_segment();
    let mut items: Vec<ModSearchResult> = parsed
        .hits
        .into_iter()
        .map(|h| {
            let installed = installed_ids.contains(&h.project_id);
            ModSearchResult {
                provider: ModProvider::Modrinth,
                homepage_url: format!("https://modrinth.com/{url_seg}/{}", h.slug),
                project_id: h.project_id,
                slug: h.slug,
                title: h.title,
                description: h.description,
                author: h.author,
                downloads: h.downloads,
                icon_url: h.icon_url,
                installed,
            }
        })
        .collect();
    if filters.hide_installed {
        items.retain(|item| !item.installed);
    }
    Ok((items, total))
}

/// Busca conteúdo (Mods, Resource Packs ou Shaders) na API oficial Modrinth v2 com paginação (`offset`).
#[allow(clippy::too_many_arguments)]
pub async fn search_modrinth_content_paged(
    client: &Client,
    kind: ContentKind,
    query: &str,
    mc_version: &str,
    loader: Option<ModloaderKind>,
    sort: ModSortBy,
    offset: usize,
    installed_ids: &HashSet<String>,
) -> Result<(Vec<ModSearchResult>, usize)> {
    let filters = SearchFilters {
        categories: Vec::new(),
        loaders: modrinth_loader_slug(loader)
            .map(|s| vec![s.to_string()])
            .unwrap_or_default(),
        game_version: if mc_version.is_empty() {
            None
        } else {
            Some(mc_version.to_string())
        },
        client_side: false,
        server_side: false,
        hide_installed: false,
    };
    search_modrinth_filtered_paged(client, kind, query, &filters, sort, offset, installed_ids).await
}

/// Busca mods na API oficial Modrinth v2 com suporte a paginação (`offset`), retornando `(hits, total_hits)`.
pub async fn search_modrinth_paged(
    client: &Client,
    query: &str,
    mc_version: &str,
    loader: Option<ModloaderKind>,
    sort: ModSortBy,
    offset: usize,
    installed_ids: &HashSet<String>,
) -> Result<(Vec<ModSearchResult>, usize)> {
    search_modrinth_content_paged(
        client,
        ContentKind::Mod,
        query,
        mc_version,
        loader,
        sort,
        offset,
        installed_ids,
    )
    .await
}

/// Busca mods na API oficial Modrinth v2 filtrando automaticamente por versão do Minecraft e modloader.
pub async fn search_modrinth(
    client: &Client,
    query: &str,
    mc_version: &str,
    loader: Option<ModloaderKind>,
    sort: ModSortBy,
    installed_ids: &HashSet<String>,
) -> Result<Vec<ModSearchResult>> {
    search_modrinth_paged(client, query, mc_version, loader, sort, 0, installed_ids)
        .await
        .map(|(hits, _)| hits)
}

/// Busca versões compatíveis de um projeto no Modrinth v2.
pub async fn fetch_modrinth_versions(
    client: &Client,
    project_id: &str,
    mc_version: &str,
    loader: Option<ModloaderKind>,
) -> Result<Vec<ModRemoteVersion>> {
    let mut params: Vec<(&str, String)> = Vec::new();
    if !mc_version.is_empty() {
        params.push(("game_versions", serde_json::to_string(&[mc_version])?));
    }
    if let Some(l) = modrinth_loader_slug(loader) {
        params.push(("loaders", serde_json::to_string(&[l])?));
    }

    let resp =
        modrinth_request(client.get(format!("{MODRINTH_API_BASE}/project/{project_id}/version")))
            .query(&params)
            .send()
            .await?
            .error_for_status()?;

    #[derive(Deserialize)]
    struct MrVersion {
        id: String,
        project_id: String,
        name: String,
        version_number: String,
        game_versions: Vec<String>,
        loaders: Vec<String>,
        files: Vec<MrFile>,
        #[serde(default)]
        dependencies: Vec<MrDep>,
    }
    #[derive(Deserialize)]
    struct MrFile {
        url: String,
        filename: String,
        primary: bool,
        size: u64,
        #[serde(default)]
        hashes: HashMap<String, String>,
    }
    #[derive(Deserialize)]
    struct MrDep {
        project_id: Option<String>,
        version_id: Option<String>,
        dependency_type: String,
    }

    let raw: Vec<MrVersion> = resp.json().await?;
    let mut out = Vec::new();
    for v in raw {
        let Some(file) = v
            .files
            .iter()
            .find(|f| f.primary)
            .or_else(|| v.files.first())
        else {
            continue;
        };
        let required_dependencies = v
            .dependencies
            .into_iter()
            .filter(|d| d.dependency_type == "required")
            .filter_map(|d| {
                d.project_id.map(|pid| ModDependency {
                    provider: ModProvider::Modrinth,
                    project_id: pid,
                    version_id: d.version_id,
                })
            })
            .collect();
        out.push(ModRemoteVersion {
            provider: ModProvider::Modrinth,
            project_id: v.project_id,
            version_id: v.id,
            version_number: v.version_number,
            name: v.name,
            file_name: file.filename.clone(),
            download_url: file.url.clone(),
            manual_download_url: None,
            sha1: file.hashes.get("sha1").cloned(),
            file_size: Some(file.size),
            game_versions: v.game_versions,
            loaders: v.loaders,
            required_dependencies,
        });
    }
    Ok(out)
}

/// Busca conteúdo (Mods, Resource Packs ou Shaders) na API oficial CurseForge Core v1.
pub async fn search_curseforge_content(
    client: &Client,
    kind: ContentKind,
    query: &str,
    mc_version: &str,
    loader: Option<ModloaderKind>,
    sort: ModSortBy,
    installed_ids: &HashSet<String>,
) -> Result<Vec<ModSearchResult>> {
    let mut filters = SearchFilters::default();
    if !mc_version.is_empty() {
        filters.game_version = Some(mc_version.to_string());
    }
    if let Some(l) = loader {
        let slug = match l {
            ModloaderKind::Fabric => "fabric",
            ModloaderKind::Forge => "forge",
            ModloaderKind::NeoForge => "neoforge",
            ModloaderKind::Quilt => "quilt",
            ModloaderKind::LiteLoader => "liteloader",
        };
        filters.loaders.push(slug.to_string());
    }
    let (items, _) = crate::core::mods::curseforge::search_content_filtered_paged(
        client,
        kind,
        query,
        &filters,
        sort,
        0,
        installed_ids,
    )
    .await?;
    Ok(items)
}

/// Busca mods na API oficial CurseForge Core v1.
pub async fn search_curseforge(
    client: &Client,
    query: &str,
    mc_version: &str,
    loader: Option<ModloaderKind>,
    sort: ModSortBy,
    installed_ids: &HashSet<String>,
) -> Result<Vec<ModSearchResult>> {
    search_curseforge_content(
        client,
        ContentKind::Mod,
        query,
        mc_version,
        loader,
        sort,
        installed_ids,
    )
    .await
}

/// Busca versões/arquivos compatíveis de um mod no CurseForge Core v1.
pub async fn fetch_curseforge_versions(
    client: &Client,
    project_id: &str,
    mc_version: &str,
    loader: Option<ModloaderKind>,
) -> Result<Vec<ModRemoteVersion>> {
    crate::core::mods::curseforge::fetch_versions(client, project_id, mc_version, loader, "mc-mods")
        .await
}

/// Resolve dependências obrigatórias (1 nível + deduplicação) que ainda não estejam instaladas.
pub async fn resolve_required_dependencies(
    client: &Client,
    selected: &[ModRemoteVersion],
    mc_version: &str,
    loader: Option<ModloaderKind>,
    already_installed: &HashSet<String>,
) -> Vec<ModRemoteVersion> {
    let mut seen: HashSet<String> = already_installed.clone();
    for v in selected {
        seen.insert(v.project_id.clone());
    }
    let mut resolved = Vec::new();
    for v in selected {
        for dep in &v.required_dependencies {
            if seen.contains(&dep.project_id) {
                continue;
            }
            seen.insert(dep.project_id.clone());
            let versions = match dep.provider {
                ModProvider::Modrinth => {
                    fetch_modrinth_versions(client, &dep.project_id, mc_version, loader)
                        .await
                        .ok()
                }
                ModProvider::CurseForge => {
                    fetch_curseforge_versions(client, &dep.project_id, mc_version, loader)
                        .await
                        .ok()
                }
                ModProvider::Local | ModProvider::Ftb | ModProvider::Technic => None,
            };
            if let Some(list) = versions
                && let Some(best) = dep
                    .version_id
                    .as_deref()
                    .and_then(|vid| list.iter().find(|item| item.version_id == vid))
                    .or_else(|| list.first())
            {
                resolved.push(best.clone());
            }
        }
    }
    resolved
}

/// Baixa um conteúdo com reporte real de bytes baixados e grava seus metadados no índice local.
#[allow(clippy::too_many_arguments)]
pub async fn download_and_record_content_with_progress<F>(
    download_manager: &DownloadManager,
    target_dir: &Path,
    version: &ModRemoteVersion,
    title: &str,
    homepage_url: &str,
    author: &str,
    description: &str,
    cancel: &CancellationToken,
    on_bytes: F,
) -> Result<PathBuf>
where
    F: Fn(u64) + Send + Sync,
{
    let dest = target_dir.join(&version.file_name);
    if version.download_url.trim().is_empty() {
        let manual = version
            .manual_download_url
            .as_deref()
            .unwrap_or(homepage_url);
        return Err(LauncherError::InvalidMetadata(format!(
            "The author of '{title}' disabled third-party downloads for '{}'. Download it manually from: {manual}",
            version.file_name
        )));
    }
    let req = DownloadRequest {
        url: version.download_url.clone(),
        destination: dest.clone(),
        expected_sha1: version.sha1.clone(),
        expected_size: version.file_size,
    };
    download_manager
        .download_file(&req, cancel, on_bytes)
        .await?;

    let mut index = ModIndex::load(target_dir);
    index.upsert(InstalledModRecord {
        provider: version.provider,
        project_id: version.project_id.clone(),
        version_id: version.version_id.clone(),
        version_number: version.version_number.clone(),
        file_name: version.file_name.clone(),
        title: title.to_string(),
        homepage_url: homepage_url.to_string(),
        author: author.to_string(),
        description: description.to_string(),
        sha1: version.sha1.clone(),
        installed_at: Utc::now(),
    });
    index.save(target_dir)?;
    Ok(dest)
}

/// Baixa um conteúdo (mod, resource pack ou shader pack) e grava seus metadados no índice local.
#[allow(clippy::too_many_arguments)]
pub async fn download_and_record_content(
    download_manager: &DownloadManager,
    target_dir: &Path,
    version: &ModRemoteVersion,
    title: &str,
    homepage_url: &str,
    author: &str,
    description: &str,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    download_and_record_content_with_progress(
        download_manager,
        target_dir,
        version,
        title,
        homepage_url,
        author,
        description,
        cancel,
        |_| {},
    )
    .await
}

/// Baixa um mod usando o `DownloadManager` existente e grava seus metadados em `.crab-mods-index.json`.
pub async fn download_and_record_mod(
    download_manager: &DownloadManager,
    mods_dir: &Path,
    version: &ModRemoteVersion,
    title: &str,
    homepage_url: &str,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    download_and_record_content(
        download_manager,
        mods_dir,
        version,
        title,
        homepage_url,
        "",
        "",
        cancel,
    )
    .await
}

/// Detalhes completos de um projeto (Markdown body + links externos).
#[derive(Debug, Clone, Default)]
pub struct ModProjectDetails {
    pub body_markdown: String,
    pub issues_url: Option<String>,
    pub source_url: Option<String>,
    pub discord_url: Option<String>,
    pub wiki_url: Option<String>,
}

/// Busca a descrição completa em Markdown e links externos de um projeto no Modrinth v2.
pub async fn fetch_modrinth_project_details(
    client: &Client,
    project_id: &str,
) -> Result<ModProjectDetails> {
    let resp = modrinth_request(client.get(format!("{MODRINTH_API_BASE}/project/{project_id}")))
        .send()
        .await?
        .error_for_status()?;

    #[derive(Deserialize)]
    struct MrProject {
        #[serde(default)]
        body: String,
        issues_url: Option<String>,
        source_url: Option<String>,
        discord_url: Option<String>,
        wiki_url: Option<String>,
    }

    let p: MrProject = resp.json().await?;
    Ok(ModProjectDetails {
        body_markdown: p.body,
        issues_url: p.issues_url.filter(|s| !s.trim().is_empty()),
        source_url: p.source_url.filter(|s| !s.trim().is_empty()),
        discord_url: p.discord_url.filter(|s| !s.trim().is_empty()),
        wiki_url: p.wiki_url.filter(|s| !s.trim().is_empty()),
    })
}

/// Baixa, decodifica (PNG, JPEG, WebP, GIF) e armazena em cache local como `.png` canônico
/// para garantir carregamento 100% confiável no Slint.
pub async fn fetch_and_cache_mod_icon(
    client: &Client,
    cache_dir: &Path,
    provider: ModProvider,
    project_id: &str,
    icon_url: &str,
) -> Option<PathBuf> {
    let safe_id: String = project_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let key = format!("{}-{}", provider.label().to_lowercase(), safe_id);
    fetch_and_cache_remote_image_sized(client, &cache_dir.join("mod-icons"), &key, icon_url, 96)
        .await
}

/// Baixa qualquer imagem remota (ícone ou banner de descrição), decodifica via `image` crate
/// (suportando WebP/JPEG/PNG/GIF), redimensiona proporcionalmente dentro do limite seguro e salva como `.png` em cache local.
pub async fn fetch_and_cache_remote_image(
    client: &Client,
    dir: &Path,
    cache_key: &str,
    url: &str,
) -> Option<PathBuf> {
    fetch_and_cache_remote_image_sized(client, dir, cache_key, url, 640).await
}

// One budget for remote catalog images across providers and windows. Keep the
// permit through blocking decode, even if its calling task is cancelled.
const REMOTE_IMAGE_PARALLELISM: usize = 3;
const REMOTE_IMAGE_DOWNLOAD_BYTES: usize = 8 * 1024 * 1024;
static REMOTE_IMAGE_SLOTS: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| {
        std::sync::Arc::new(tokio::sync::Semaphore::new(REMOTE_IMAGE_PARALLELISM))
    });
static REMOTE_IMAGE_KEYS: [tokio::sync::Mutex<()>; 64] =
    [const { tokio::sync::Mutex::const_new(()) }; 64];

async fn fetch_and_cache_remote_image_sized(
    client: &Client,
    dir: &Path,
    cache_key: &str,
    url: &str,
    max_dim: u32,
) -> Option<PathBuf> {
    if url.trim().is_empty() {
        return None;
    }
    let dest = dir.join(format!("{cache_key}.png"));
    if tokio::fs::try_exists(&dest).await.ok()? {
        return Some(dest);
    }
    let stripe = std::hash::BuildHasher::hash_one(
        &std::hash::BuildHasherDefault::<std::collections::hash_map::DefaultHasher>::default(),
        &dest,
    ) as usize
        % REMOTE_IMAGE_KEYS.len();
    let key = REMOTE_IMAGE_KEYS[stripe].lock().await;
    if tokio::fs::try_exists(&dest).await.ok()? {
        return Some(dest);
    }
    let permit = REMOTE_IMAGE_SLOTS.clone().acquire_owned().await.ok()?;
    tokio::fs::create_dir_all(dir).await.ok()?;
    let mut response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, CRAB_USER_AGENT)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    if response
        .content_length()
        .is_some_and(|len| len > REMOTE_IMAGE_DOWNLOAD_BYTES as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > REMOTE_IMAGE_DOWNLOAD_BYTES - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    tokio::task::spawn_blocking(move || {
        let (_permit, _key) = (permit, key);
        let thumbnail = decode_remote_thumbnail(&bytes, max_dim)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dest.parent()?).ok()?;
        thumbnail
            .write_to(tmp.as_file_mut(), image::ImageFormat::Png)
            .ok()?;
        tmp.persist(&dest).ok()?;
        Some(dest)
    })
    .await
    .ok()
    .flatten()
}

fn decode_remote_thumbnail(bytes: &[u8], max_dim: u32) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    #[cfg(feature = "backend-qt")]
    if reader.format() == Some(image::ImageFormat::Jpeg)
        && let Some(pixels) = crate::platform::desktop_bridge::read_scaled_jpeg(bytes, max_dim)
        && let Some(image) =
            image::RgbaImage::from_raw(pixels.width(), pixels.height(), pixels.as_bytes().to_vec())
    {
        return Some(image::DynamicImage::ImageRgba8(image));
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    Some(if image.width() > max_dim || image.height() > max_dim {
        image.resize(max_dim, max_dim, image::imageops::FilterType::Lanczos3)
    } else {
        image
    })
}

/// Converte Markdown de projeto em texto limpo estruturado para exibição no painel de detalhes.
pub fn render_markdown_plain(md: &str) -> String {
    let mut lines = Vec::new();
    for raw in md.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            lines.push(String::new());
            continue;
        }
        // Ignora tags HTML puras de layout/badges mantendo legibilidade
        if trimmed.starts_with('<') && trimmed.ends_with('>') {
            continue;
        }
        // Remove imagens markdown `![alt](url)`
        let cleaned = if trimmed.starts_with("![") {
            continue;
        } else if let Some(h) = trimmed.strip_prefix("### ") {
            format!("▸ {h}")
        } else if let Some(h) = trimmed.strip_prefix("## ") {
            h.to_uppercase()
        } else if let Some(h) = trimmed.strip_prefix("# ") {
            h.to_uppercase()
        } else if let Some(b) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            format!("• {b}")
        } else {
            trimmed.to_string()
        };
        let cleaned = cleaned.replace("**", "").replace("__", "").replace('`', "");
        lines.push(cleaned);
    }
    lines.join("\n")
}

/// Exporta a lista de mods instalados em formato Markdown legível.
pub fn export_mods_list_markdown(
    instance_name: &str,
    mods: &[(String, String, String, bool)], // (name, version, provider, enabled)
) -> String {
    let mut out = format!("# Installed Mods — {instance_name}\n\n");
    out.push_str("| Status | Name | Version | Provider |\n| :--- | :--- | :--- | :--- |\n");
    for (name, ver, prov, enabled) in mods {
        let status = if *enabled { "Enabled" } else { "Disabled" };
        out.push_str(&format!("| {status} | {name} | {ver} | {prov} |\n"));
    }
    out
}

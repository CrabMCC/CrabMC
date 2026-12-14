use super::*;
use crab_launcher::core::components::model::ModloaderSpec;
use crab_launcher::core::instance::ManagedModpackInfo;
use crab_launcher::core::mods::platform::{
    ModProvider, ModSortBy, fetch_and_cache_mod_icon, fetch_and_cache_remote_image,
    fetch_project_details,
};
use crab_launcher::core::mods::rich_text::{RichBlock, parse_rich_description};
use crab_launcher::services::modpack::{self, PackSearchFilters, Project, Release, StageProgress};
use std::{
    collections::HashSet,
    io::Cursor,
    ops::Range,
    path::{Path, PathBuf},
    sync::Mutex,
};

const PACK_ICON_EDGE: u32 = 96;
const PACK_ICON_BYTES: usize = PACK_ICON_EDGE as usize * PACK_ICON_EDGE as usize * 4;
const PACK_ICON_BUDGET: usize = 1024 * 1024;
const PACK_ICON_OVERSCAN: usize = 2;

const PACK_LOADERS: &[(&str, &str)] = &[
    ("fabric", "Fabric"),
    ("neoforge", "NeoForge"),
    ("forge", "Forge"),
    ("quilt", "Quilt"),
];

const PACK_CATEGORIES: &[(&str, &str)] = &[
    ("adventure", "Adventure"),
    ("challenging", "Challenging"),
    ("combat", "Combat"),
    ("kitchen-sink", "Kitchen Sink"),
    ("lightweight", "Lightweight"),
    ("magic", "Magic"),
    ("multiplayer", "Multiplayer"),
    ("optimization", "Optimization"),
    ("quests", "Quests"),
    ("technology", "Technology"),
];

struct PackBrowserState {
    results: Vec<Project>,
    total_hits: usize,
    offset: usize,
    sort: ModSortBy,
    selected_loaders: HashSet<String>,
    selected_categories: HashSet<String>,
    generation: i32,
    detail_request: u64,
    icon_request: u64,
    viewport: (usize, usize),
    icon_rows: Range<usize>,
    search_task: Option<CatalogTask>,
    detail_task: Option<CatalogTask>,
    icon_task: Option<CatalogTask>,
    detail_images: Vec<(usize, String)>,
    detail_image_tasks: Vec<CatalogTask>,
}

impl Default for PackBrowserState {
    fn default() -> Self {
        Self {
            results: Vec::new(),
            total_hits: 0,
            offset: 0,
            sort: ModSortBy::Relevance,
            selected_loaders: HashSet::new(),
            selected_categories: HashSet::new(),
            generation: 0,
            detail_request: 0,
            icon_request: 0,
            viewport: (0, 10),
            icon_rows: 0..0,
            search_task: None,
            detail_task: None,
            icon_task: None,
            detail_images: Vec::new(),
            detail_image_tasks: Vec::new(),
        }
    }
}

impl PackBrowserState {
    fn clear_results(&mut self, generation: i32) {
        self.generation = generation;
        self.search_task.take();
        self.clear_detail();
        self.icon_task.take();
        self.results = Vec::new();
        self.total_hits = 0;
        self.offset = 0;
        self.viewport = (0, 10);
        self.icon_rows = 0..0;
    }
    fn clear_detail(&mut self) {
        self.detail_task.take();
        self.detail_images.clear();
        self.detail_image_tasks.clear();
        self.detail_request = self.detail_request.wrapping_add(1);
    }
}

fn begin(win: &AddInstanceWindow) -> i32 {
    let request = win.get_pack_request().wrapping_add(1);
    win.set_pack_request(request);
    win.set_error_message("".into());
    request
}

fn clear_selection(win: &AddInstanceWindow) {
    win.set_pack_ready(false);
    win.set_has_pack_icon(false);
    win.set_pack_icon(Image::default());
    win.set_pack_icon_url("".into());
    win.set_pack_project("".into());
    win.set_pack_release("".into());
    win.set_pack_release_label("Select a version".into());
    win.set_pack_detail_title("".into());
    win.set_pack_detail_author("".into());
    win.set_pack_description("".into());
    win.set_pack_detail_body("".into());
    win.set_pack_detail_blocks(ModelRc::default());
    win.set_pack_detail_homepage("".into());
    win.set_pack_detail_issues_url("".into());
    win.set_pack_detail_source_url("".into());
    win.set_pack_detail_discord_url("".into());
    win.set_pack_detail_wiki_url("".into());
    win.set_pack_releases(ModelRc::default());
}

fn sync_filter_models(win: &AddInstanceWindow, state: &PackBrowserState) {
    let loaders: Vec<FilterOptionItem> = PACK_LOADERS
        .iter()
        .map(|(id, label)| FilterOptionItem {
            id: (*id).into(),
            label: (*label).into(),
            checked: state.selected_loaders.contains(*id),
        })
        .collect();
    let categories: Vec<FilterOptionItem> = PACK_CATEGORIES
        .iter()
        .map(|(id, label)| FilterOptionItem {
            id: (*id).into(),
            label: (*label).into(),
            checked: state.selected_categories.contains(*id),
        })
        .collect();
    win.set_pack_filter_modloaders(ModelRc::from(Rc::new(VecModel::from(loaders))));
    win.set_pack_filter_categories(ModelRc::from(Rc::new(VecModel::from(categories))));
}

fn provider_for_source(source: i32) -> Option<ModProvider> {
    match source {
        2 => Some(ModProvider::Modrinth),
        3 => Some(ModProvider::CurseForge),
        4 => Some(ModProvider::Ftb),
        5 => Some(ModProvider::Technic),
        _ => None,
    }
}

fn pack_row(project: &Project) -> PackResultItem {
    PackResultItem {
        id: project.project_id.as_str().into(),
        title: project.title.as_str().into(),
        description: project.description.as_str().into(),
        author: project.author.as_str().into(),
        homepage_url: project.homepage_url().into(),
        icon_url: project.icon_url.as_deref().unwrap_or_default().into(),
        ..Default::default()
    }
}

pub(super) fn pack_icon_rows(first: usize, count: usize, total: usize) -> Range<usize> {
    let start = first.saturating_sub(PACK_ICON_OVERSCAN).min(total);
    let end = first
        .saturating_add(count)
        .saturating_add(PACK_ICON_OVERSCAN)
        .min(start + PACK_ICON_BUDGET / PACK_ICON_BYTES)
        .min(total);
    start..end
}

async fn load_pack_pixels(
    path: PathBuf,
    edge: u32,
) -> Option<SharedPixelBuffer<slint::Rgba8Pixel>> {
    tokio::task::spawn_blocking(move || {
        let mut reader = image::ImageReader::open(&path).ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(32 * 1024 * 1024);
        reader.limits(limits);
        let decoded = match reader.decode() {
            Ok(img) => img,
            Err(_) => {
                let _ = std::fs::remove_file(&path);
                return None;
            }
        };
        let bounded = if decoded.width() > edge || decoded.height() > edge {
            decoded.resize(edge, edge, image::imageops::FilterType::Lanczos3)
        } else {
            decoded
        };
        let rgba = bounded.into_rgba8();
        Some(SharedPixelBuffer::clone_from_slice(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
        ))
    })
    .await
    .ok()
    .flatten()
}

type IconJob = (usize, ModProvider, String, String);

pub(super) fn visible_icon_jobs(
    rows: Range<usize>,
    first: usize,
    count: usize,
    job: impl FnMut(usize) -> Option<IconJob>,
) -> Vec<IconJob> {
    let mut indices: Vec<_> = rows.collect();
    // Load on-screen rows first, followed by a small scroll margin.
    indices.sort_by_key(|&index| !(first..first.saturating_add(count)).contains(&index));
    indices.into_iter().filter_map(job).collect()
}

pub(super) async fn load_visible_icons(
    jobs: Vec<IconJob>,
    client: &Client,
    cache: &Path,
    mut deliver: impl FnMut(usize, SharedPixelBuffer<slint::Rgba8Pixel>),
) {
    use futures_util::{StreamExt, stream};
    let images = stream::iter(
        jobs.into_iter()
            .map(|(index, provider, id, url)| async move {
                let path = fetch_and_cache_mod_icon(client, cache, provider, &id, &url).await?;
                Some((index, load_pack_pixels(path, PACK_ICON_EDGE).await?))
            }),
    )
    .buffer_unordered(3);
    futures_util::pin_mut!(images);
    while let Some(image) = images.next().await {
        if let Some((index, pixels)) = image {
            deliver(index, pixels);
        }
    }
}

fn request_pack_icons(
    win: &AddInstanceWindow,
    svc: &Services,
    browser: &Arc<Mutex<PackBrowserState>>,
    first: usize,
    count: usize,
) {
    let model = win.get_pack_results();
    let Some(rows) = model.as_any().downcast_ref::<VecModel<PackResultItem>>() else {
        return;
    };
    let Ok(mut state) = browser.lock() else {
        return;
    };
    state.viewport = (first, count);
    let wanted = pack_icon_rows(first, count, rows.row_count());
    let visible_end = first.saturating_add(count).min(rows.row_count());
    if state.icon_rows == wanted
        || (state.icon_rows.start <= first && state.icon_rows.end >= visible_end)
    {
        return;
    }
    state.icon_task.take();
    for index in std::mem::replace(&mut state.icon_rows, wanted.clone()) {
        if !wanted.contains(&index)
            && let Some(mut row) = rows.row_data(index)
            && row.has_icon
        {
            row.icon = Image::default();
            row.has_icon = false;
            rows.set_row_data(index, row);
        }
    }
    let jobs = visible_icon_jobs(wanted, first, count, |index| {
        let row = rows.row_data(index)?;
        (!row.has_icon).then_some(())?;
        let project = state.results.get(index)?;
        let url = project.icon_url.as_ref().filter(|url| !url.is_empty())?;
        Some((
            index,
            project.provider,
            project.project_id.clone(),
            url.clone(),
        ))
    });
    state.icon_request = state.icon_request.wrapping_add(1);
    let icon_request = state.icon_request;
    let request = state.generation;
    if jobs.is_empty() {
        return;
    }
    let weak = win.as_weak();
    let client = svc.http_client.clone();
    let cache = svc.paths.cache_dir.clone();
    let browser_weak = Arc::downgrade(browser);
    state.icon_task = Some(CatalogTask(svc.rt.spawn(async move {
        load_visible_icons(jobs, &client, &cache, move |index, pixels| {
            let weak = weak.clone();
            let browser = browser_weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(win) = latest(&weak, request) else {
                    return;
                };
                let current = browser.upgrade().is_some_and(|browser| {
                    browser
                        .lock()
                        .ok()
                        .is_some_and(|state| state.icon_request == icon_request)
                });
                if !current {
                    return;
                }
                let model = win.get_pack_results();
                if let Some(rows) = model.as_any().downcast_ref::<VecModel<PackResultItem>>()
                    && let Some(mut row) = rows.row_data(index)
                {
                    row.icon = Image::from_rgba8(pixels);
                    row.has_icon = true;
                    rows.set_row_data(index, row);
                }
            });
        })
        .await;
    })));
}

pub(super) fn decode_icon(bytes: &[u8]) -> Option<image::RgbaImage> {
    let format = image::guess_format(bytes).ok()?;
    if !matches!(
        format,
        image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
    ) {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    Some(reader.decode().ok()?.into_rgba8())
}

fn latest(window: &Weak<AddInstanceWindow>, request: i32) -> Option<AddInstanceWindow> {
    window.upgrade().filter(|w| w.get_pack_request() == request)
}

fn latest_pack_detail(
    window: &Weak<AddInstanceWindow>,
    request: i32,
    browser: &std::sync::Weak<Mutex<PackBrowserState>>,
    detail_request: u64,
) -> Option<AddInstanceWindow> {
    let browser = browser.upgrade()?;
    let state = browser.lock().ok()?;
    (state.detail_request == detail_request).then_some(())?;
    latest(window, request)
}

fn sort_from_id(id: &str) -> (ModSortBy, &'static str) {
    match id {
        "downloads" => (ModSortBy::Downloads, "Sort by Downloads"),
        "updated" => (ModSortBy::Updated, "Sort by Updated"),
        "newest" => (ModSortBy::Newest, "Sort by Newest"),
        _ => (ModSortBy::Relevance, "Sort by Relevance"),
    }
}

fn search(
    win: &AddInstanceWindow,
    svc: &Services,
    browser: &Arc<Mutex<PackBrowserState>>,
    append: bool,
) {
    let Some(provider) = provider_for_source(win.get_active_source()) else {
        return;
    };
    if win.get_is_creating() {
        return;
    }
    let request = if append {
        win.get_pack_request()
    } else {
        let req = begin(win);
        clear_selection(win);
        win.set_instance_name("".into());
        req
    };

    let (filters, sort, offset) = {
        let Ok(mut st) = browser.lock() else {
            return;
        };
        if !append {
            st.clear_results(request);
        }
        let mc_ver = win.get_pack_mc_version_filter().trim().to_string();
        let filters = PackSearchFilters {
            game_version: (!mc_ver.is_empty()).then_some(mc_ver),
            loaders: st.selected_loaders.iter().cloned().collect(),
            categories: st.selected_categories.iter().cloned().collect(),
        };
        (filters, st.sort, st.offset)
    };

    if append {
        win.set_pack_loading_more(true);
    } else {
        win.set_pack_searching(true);
        win.set_pack_loading_more(false);
        win.set_pack_can_load_more(false);
        win.set_pack_message(match provider {
            ModProvider::CurseForge => localization::message("Searching CurseForge..."),
            ModProvider::Ftb => localization::message("Searching FTB..."),
            ModProvider::Technic => localization::message("Searching Technic..."),
            _ => localization::message("Searching Modrinth..."),
        });
        win.set_pack_results(ModelRc::default());
    }

    let query = win.get_pack_query().to_string();
    let weak = win.as_weak();
    let client = svc.http_client.clone();
    let browser_weak = Arc::downgrade(browser);
    let worker = svc.rt.spawn(async move {
        let result =
            modpack::search_by_provider_paged(&client, provider, &query, &filters, sort, offset)
                .await;
        let _ = slint::invoke_from_event_loop(move || {
            let (Some(win), Some(browser)) = (latest(&weak, request), browser_weak.upgrade())
            else {
                return;
            };
            win.set_pack_searching(false);
            win.set_pack_loading_more(false);
            let (new_rows, can_more, first, count) = match result {
                Ok((hits, total_hits)) => {
                    let Ok(mut state) = browser.lock() else {
                        return;
                    };
                    let mut existing: HashSet<_> =
                        state.results.iter().map(|p| p.project_id.clone()).collect();
                    // The API offset counts returned records, including overlapping results.
                    state.offset += hits.len();
                    let mut new_rows = Vec::new();
                    for hit in hits {
                        if existing.insert(hit.project_id.clone()) {
                            new_rows.push(pack_row(&hit));
                            state.results.push(hit);
                        }
                    }
                    state.total_hits = total_hits;
                    let can_more = state.offset < state.total_hits && !new_rows.is_empty();
                    (new_rows, can_more, state.viewport.0, state.viewport.1)
                }
                Err(err) => {
                    win.set_pack_message("".into());
                    win.set_error_message(localization::message(&err.to_string()));
                    return;
                }
            };
            win.set_pack_can_load_more(can_more);
            let model = win.get_pack_results();
            if append && let Some(rows) = model.as_any().downcast_ref::<VecModel<PackResultItem>>()
            {
                for row in new_rows {
                    rows.push(row);
                }
            } else {
                win.set_pack_message(if new_rows.is_empty() {
                    localization::message("No modpacks found.")
                } else {
                    "".into()
                });
                win.set_pack_results(ModelRc::from(Rc::new(VecModel::from(new_rows))));
            }
            win.invoke_pack_viewport_changed(first as i32, count as i32);
        });
    });
    if let Ok(mut state) = browser.lock() {
        state.search_task = Some(CatalogTask(worker));
    } else {
        worker.abort();
    }
}

fn inspect(
    win: &AddInstanceWindow,
    svc: &Services,
    browser: &Mutex<PackBrowserState>,
    browse: bool,
) {
    if win.get_is_creating() || win.get_pack_loading() || win.get_active_source() != 1 {
        return;
    }
    let request = begin(win);
    win.set_pack_loading(true);
    win.set_pack_message(localization::message("Reading modpack..."));
    let current_path = win.get_pack_path().to_string();
    let weak = win.as_weak();
    let worker = svc.rt.spawn(async move {
        let result = tokio::task::spawn_blocking(move || -> Result<_> {
            let path = if browse {
                crab_launcher::platform::pick_modpack_file()?
            } else {
                Some(PathBuf::from(current_path.trim()))
            };
            let Some(path) = path else { return Ok(None) };
            let pack = modpack::inspect(&path)?;
            let icon = pack.icon.as_deref().and_then(decode_icon).map(|buffer| {
                SharedPixelBuffer::clone_from_slice(
                    buffer.as_raw(),
                    buffer.width(),
                    buffer.height(),
                )
            });
            Ok(Some((path, pack, icon)))
        })
        .await
        .map_err(|e| LauncherError::Launch(e.to_string()))
        .and_then(|r| r);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(win) = latest(&weak, request) else {
                return;
            };
            win.set_pack_loading(false);
            win.set_pack_message("".into());
            match result {
                Ok(Some((path, pack, icon))) => {
                    win.set_pack_path(path.to_string_lossy().as_ref().into());
                    if !win.get_user_edited_name() || win.get_instance_name().trim().is_empty() {
                        win.set_instance_name(pack.name.as_str().into());
                    }
                    win.set_has_pack_icon(icon.is_some());
                    win.set_pack_icon(icon.map(Image::from_rgba8).unwrap_or_default());
                    win.set_pack_message(
                        format!(
                            "Minecraft {}{}",
                            pack.minecraft,
                            pack.loader
                                .as_ref()
                                .map(|(kind, version)| format!(" · {kind} {version}"))
                                .unwrap_or_default()
                        )
                        .into(),
                    );
                    win.set_pack_ready(true);
                }
                Ok(None) => {}
                Err(err) => win.set_error_message(localization::message(&err.to_string())),
            }
        });
    });
    if let Ok(mut state) = browser.lock() {
        state.search_task = Some(CatalogTask(worker));
    } else {
        worker.abort();
    }
}

async fn fetch_icon(client: &Client, url: &str, folder: &Path) -> Option<Vec<u8>> {
    if url.is_empty() {
        return None;
    }
    let path = folder.join("project-icon");
    if let Err(err) = modpack::download_icon(client, url, &path).await {
        tracing::warn!("Failed to download modpack icon: {err}");
        return None;
    }
    tokio::fs::read(path).await.ok()
}

fn update_task_progress_for_modpack(op_id: u64, progress: &StageProgress) {
    let stage = progress.stage.clone();
    let current = progress.current_file.clone();
    let indeterminate = progress.indeterminate;
    let completed = progress.completed_files;
    let total = progress.total_files;
    let downloaded = progress.downloaded_bytes;
    let total_bytes = progress.total_bytes;

    let stage_lower = stage.to_ascii_lowercase();
    let slot_idx: usize = if stage_lower.contains("archive") || stage_lower.contains("fetch") {
        0
    } else if stage_lower.contains("extract")
        || stage_lower.contains("stage")
        || stage_lower.contains("read")
    {
        1
    } else if stage_lower.contains("apply")
        || stage_lower.contains("sync")
        || stage_lower.contains("index")
        || stage_lower.contains("enrich")
        || stage_lower.contains("final")
    {
        3
    } else {
        2
    };

    let ratio = if !indeterminate && total > 0 {
        if total_bytes > 0 {
            (downloaded as f32 / total_bytes as f32).clamp(0.0, 1.0)
        } else {
            (completed as f32 / total as f32).clamp(0.0, 1.0)
        }
    } else {
        0.0
    };
    let mut parts = Vec::new();
    if !indeterminate && total > 0 {
        parts.push(format!("{completed}/{total} files"));
        if total_bytes > 0 {
            parts.push(format!(
                "{} / {}",
                format_bytes(downloaded),
                format_bytes(total_bytes)
            ));
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    let detail = if parts.is_empty() {
        Some(stage.clone())
    } else {
        Some(parts.join("  •  "))
    };
    let status_txt = if indeterminate {
        match slot_idx {
            0 => "Resolving...".to_string(),
            1 => "Extracting...".to_string(),
            3 => "Verifying...".to_string(),
            _ => "Running".to_string(),
        }
    } else {
        format!("{:.0}%", ratio * 100.0)
    };
    task_progress_ui::advance_to_slot(op_id, slot_idx, status_txt, ratio, detail, indeterminate);
}

#[allow(clippy::too_many_arguments)]
async fn import(
    svc: &Services,
    op_id: u64,
    source: i32,
    local: PathBuf,
    project: String,
    project_title: String,
    project_homepage: String,
    release: String,
    icon_url: String,
    name: String,
    group: AddInstanceGroup,
) -> Result<(InstanceMetadata, Option<(ModloaderKind, String)>)> {
    let root = svc.paths.instances_dir();
    tokio::fs::create_dir_all(&root)
        .await
        .map_err(|e| LauncherError::Launch(format!("Could not prepare instances folder: {e}")))?;
    let temporary = tempfile::Builder::new()
        .prefix(".crab-import-")
        .tempdir_in(&root)
        .map_err(|e| LauncherError::Launch(format!("Could not stage modpack: {e}")))?;
    let staging = temporary.path().join("instance");

    let game_dir = staging.join(".minecraft");
    let (
        pack_minecraft,
        pack_name_fallback,
        pack_loader,
        pack_icon_bytes,
        managed_files,
        resolved_release_name,
    ) = match provider_for_source(source) {
        Some(ModProvider::Ftb) => {
            let pack_id: u64 = project
                .trim()
                .parse()
                .map_err(|_| LauncherError::Launch("Invalid FTB modpack ID.".into()))?;
            let version_id: u64 = release
                .trim()
                .parse()
                .map_err(|_| LauncherError::Launch("Invalid FTB version ID.".into()))?;
            let (mc_ver, loader, files) = modpack::stage_ftb_version_with_progress(
                &svc.http_client,
                pack_id,
                version_id,
                game_dir.clone(),
                move |p| {
                    update_task_progress_for_modpack(op_id, &p);
                },
            )
            .await?;
            (
                mc_ver,
                project_title.clone(),
                loader,
                None::<Vec<u8>>,
                files,
                Some(release.clone()),
            )
        }
        Some(ModProvider::Technic) => {
            let (mc_ver, loader, files) = modpack::stage_technic_build_with_progress(
                &svc.http_client,
                &project,
                &release,
                game_dir.clone(),
                move |p| {
                    update_task_progress_for_modpack(op_id, &p);
                },
            )
            .await?;
            (
                mc_ver,
                project_title.clone(),
                loader,
                None::<Vec<u8>>,
                files,
                Some(release.clone()),
            )
        }
        provider_opt => {
            let (source_path, rel_name) = if let Some(provider) = provider_opt {
                let provider_label = provider.label();
                update_task_progress_for_modpack(
                    op_id,
                    &StageProgress {
                        stage: format!("Downloading modpack archive from {provider_label}..."),
                        completed_files: 0,
                        total_files: 0,
                        downloaded_bytes: 0,
                        total_bytes: 0,
                        current_file: String::new(),
                        indeterminate: true,
                    },
                );
                let releases =
                    modpack::releases_by_provider(&svc.http_client, provider, &project).await?;
                let selected_rel = releases.iter().find(|r| r.id == release).ok_or_else(|| {
                    LauncherError::Launch(format!(
                        "This {provider_label} version no longer offers a modpack archive."
                    ))
                })?;
                let (url, hash) = selected_rel.archive().ok_or_else(|| {
                    LauncherError::Launch(format!(
                        "This {provider_label} version no longer offers a modpack archive."
                    ))
                })?;
                let rel_label = selected_rel.display_label();
                let ext = if provider == ModProvider::CurseForge {
                    "zip"
                } else {
                    "mrpack"
                };
                let path = temporary.path().join(format!("pack.{ext}"));
                modpack::download_archive(&svc.http_client, url, hash, &path).await?;
                (path, Some(rel_label))
            } else {
                (local, None)
            };

            let path = source_path.clone();
            let pack = tokio::task::spawn_blocking(move || modpack::inspect(&path))
                .await
                .map_err(|e| LauncherError::Launch(e.to_string()))??;
            let files = modpack::stage_with_progress(
                &svc.http_client,
                &pack,
                source_path,
                game_dir.clone(),
                move |p| {
                    update_task_progress_for_modpack(op_id, &p);
                },
            )
            .await?;
            (
                pack.minecraft,
                pack.name,
                pack.loader,
                pack.icon,
                files,
                rel_name,
            )
        }
    };

    let version_type = svc
        .state
        .lock()
        .ok()
        .and_then(|s| {
            s.versions
                .iter()
                .find(|v| v.id == pack_minecraft)
                .map(|v| v.version_type)
        })
        .unwrap_or(VersionType::Release);

    let remote_icon = fetch_icon(&svc.http_client, &icon_url, temporary.path()).await;

    // Enriquece o ModIndex e baixa ícones dos mods instalados via hash SHA-1 em lote.
    update_task_progress_for_modpack(
        op_id,
        &StageProgress {
            stage: "Fetching mod metadata and icons...".into(),
            completed_files: 0,
            total_files: 0,
            downloaded_bytes: 0,
            total_bytes: 0,
            current_file: String::new(),
            indeterminate: true,
        },
    );
    let mods_dir = game_dir.join("mods");
    let _ =
        modpack::enrich_installed_mods_metadata(&svc.http_client, &mods_dir, &svc.paths.cache_dir)
            .await;

    let icon = remote_icon
        .as_deref()
        .filter(|bytes| decode_icon(bytes).is_some())
        .or_else(|| {
            pack_icon_bytes
                .as_deref()
                .filter(|bytes| decode_icon(bytes).is_some())
        });
    let spec = pack_loader.as_ref().map(|(kind, version)| ModloaderSpec {
        kind: *kind,
        version: version.clone(),
    });
    // Instâncias instaladas via Modrinth, CurseForge, FTB ou Technic recebem a aba de gerenciamento Modpack.
    let modpack_info = provider_for_source(source).map(|provider| ManagedModpackInfo {
        provider: provider.label().to_string(),
        pack_name: if project_title.trim().is_empty() {
            pack_name_fallback.clone()
        } else {
            project_title
        },
        pack_id: project,
        version_id: release,
        version_name: resolved_release_name.unwrap_or_else(|| pack_minecraft.clone()),
        homepage_url: project_homepage,
        managed_files,
    });
    let group = group.resolve(svc).await?;
    let instance = svc
        .instance_manager
        .publish_import(
            &staging,
            &name,
            &pack_minecraft,
            version_type,
            group,
            spec,
            modpack_info,
            icon,
        )
        .await?;
    Ok((instance, pack_loader))
}

fn rich_blocks_to_ui(blocks: Vec<RichBlock>) -> Vec<DescriptionBlockItem> {
    blocks
        .into_iter()
        .map(|blk| match blk {
            RichBlock::Heading(t) => DescriptionBlockItem {
                kind: "heading".into(),
                text: t.into(),
                url: "".into(),
                image: Image::default(),
                has_image: false,
            },
            RichBlock::Subheading(t) => DescriptionBlockItem {
                kind: "subheading".into(),
                text: t.into(),
                url: "".into(),
                image: Image::default(),
                has_image: false,
            },
            RichBlock::Paragraph(t) => DescriptionBlockItem {
                kind: "paragraph".into(),
                text: t.into(),
                url: "".into(),
                image: Image::default(),
                has_image: false,
            },
            RichBlock::Bullet(t) => DescriptionBlockItem {
                kind: "bullet".into(),
                text: t.into(),
                url: "".into(),
                image: Image::default(),
                has_image: false,
            },
            RichBlock::Link { label, url } => DescriptionBlockItem {
                kind: "link".into(),
                text: label.into(),
                url: url.into(),
                image: Image::default(),
                has_image: false,
            },
            RichBlock::Image { link_url, alt, .. } => DescriptionBlockItem {
                kind: "image".into(),
                text: alt.into(),
                url: link_url.unwrap_or_default().into(),
                image: Image::default(),
                has_image: false,
            },
            RichBlock::Separator => DescriptionBlockItem {
                kind: "separator".into(),
                text: "".into(),
                url: "".into(),
                image: Image::default(),
                has_image: false,
            },
        })
        .collect()
}

pub(super) fn wire(
    main: &MainWindow,
    add: &AddInstanceWindow,
    svc: &Services,
    slot: &AddInstanceSlot,
) {
    {
        let aw = add.as_weak();
        super::window_sizes::on_file_drop(add.window(), move |ev| {
            let Some(win) = aw.upgrade() else { return };
            if win.get_is_creating() {
                return;
            }
            match ev {
                super::window_sizes::FileDropEvent::Hovered => {
                    if win.get_active_source() == 1 {
                        win.set_pack_drag_hover(true);
                    }
                }
                super::window_sizes::FileDropEvent::Cancelled => {
                    win.set_pack_drag_hover(false);
                }
                super::window_sizes::FileDropEvent::Dropped(path) => {
                    win.set_pack_drag_hover(false);
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase());
                    if matches!(ext.as_deref(), Some("zip" | "mrpack")) {
                        if win.get_active_source() != 1 {
                            win.invoke_source_changed(1);
                        }
                        win.set_pack_path(SharedString::from(path.to_string_lossy().as_ref()));
                        win.invoke_inspect_pack();
                    } else if win.get_active_source() == 1 {
                        win.set_error_message(localization::message(
                            "Unsupported file format. Drop a .mrpack or .zip archive.",
                        ));
                    }
                }
            }
        });
    }
    let browser = Arc::new(Mutex::new(PackBrowserState::default()));
    if let Ok(state) = browser.lock() {
        sync_filter_models(add, &state);
    }
    {
        let weak = add.as_weak();
        let slot = Rc::downgrade(slot);
        let browser = Arc::clone(&browser);
        add.on_cancel_clicked(move || {
            let (Some(win), Some(slot)) = (weak.upgrade(), slot.upgrade()) else {
                return;
            };
            if win.get_is_creating() {
                return;
            }
            let request = begin(&win);
            if let Ok(mut state) = browser.lock() {
                state.clear_results(request);
            }
            clear_selection(&win);
            win.set_pack_results(ModelRc::default());
            win.set_selected_icon_preview(slint::Image::default());
            crab_launcher::core::mods::ftb::clear_memory_caches();
            crab_launcher::core::mods::technic::clear_memory_caches();
            crab_launcher::core::mods::curseforge::clear_memory_caches();
            close_dialog(&win, &slot, "add_instance_component_destroyed");
        });
    }
    {
        let weak = add.as_weak();
        add.window().on_close_requested(move || {
            if let Some(win) = weak.upgrade() {
                win.invoke_cancel_clicked();
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
    {
        let weak = add.as_weak();
        let svc = svc.clone();
        let browser = Arc::clone(&browser);
        add.on_pack_viewport_changed(move |first, count| {
            if let Some(win) = weak.upgrade() {
                request_pack_icons(
                    &win,
                    &svc,
                    &browser,
                    first.max(0) as usize,
                    count.max(1) as usize,
                );
            }
        });
    }
    {
        let weak = add.as_weak();
        let svc = svc.clone();
        let browser = Arc::clone(&browser);
        add.on_source_changed(move |source| {
            let Some(win) = weak.upgrade() else { return };
            let request = begin(&win);
            if let Ok(mut state) = browser.lock() {
                state.clear_results(request);
            }
            clear_selection(&win);
            win.set_active_source(source);
            win.set_pack_loading(false);
            win.set_pack_searching(false);
            win.set_pack_loading_more(false);
            win.set_pack_can_load_more(false);
            win.set_pack_message("".into());
            win.set_pack_path("".into());
            win.set_pack_query("".into());
            win.set_pack_results(ModelRc::default());
            win.set_instance_name(if source == 0 {
                win.get_selected_version_id()
            } else {
                "".into()
            });
            win.set_user_edited_name(false);
            if source >= 2 {
                if let Ok(st) = browser.lock() {
                    sync_filter_models(&win, &st);
                }
                search(&win, &svc, &browser, false);
            }
        });
    }
    for browse in [false, true] {
        let weak = add.as_weak();
        let svc = svc.clone();
        let browser = Arc::clone(&browser);
        let callback = move || {
            if let Some(win) = weak.upgrade() {
                inspect(&win, &svc, &browser, browse);
            }
        };
        if browse {
            add.on_browse_pack(callback);
        } else {
            add.on_inspect_pack(callback);
        }
    }
    {
        let weak = add.as_weak();
        let browser = Arc::clone(&browser);
        add.on_pack_path_edited(move || {
            if let Some(win) = weak.upgrade() {
                let request = begin(&win);
                if let Ok(mut state) = browser.lock() {
                    state.clear_results(request);
                }
                clear_selection(&win);
                win.set_pack_loading(false);
                win.set_pack_message("".into());
            }
        });
    }
    {
        let weak = add.as_weak();
        let svc = svc.clone();
        let browser = Arc::clone(&browser);
        add.on_search_packs(move || {
            if let Some(win) = weak.upgrade() {
                search(&win, &svc, &browser, false);
            }
        });
    }
    {
        let weak = add.as_weak();
        let svc = svc.clone();
        let browser = Arc::clone(&browser);
        add.on_pack_load_more(move || {
            if let Some(win) = weak.upgrade() {
                search(&win, &svc, &browser, true);
            }
        });
    }
    {
        let weak = add.as_weak();
        let svc = svc.clone();
        let browser = Arc::clone(&browser);
        add.on_pack_sort_changed(move |sort_id| {
            let Some(win) = weak.upgrade() else { return };
            let (sort, label) = sort_from_id(sort_id.as_str());
            win.set_pack_sort_id(sort_id);
            win.set_pack_sort_label(label.into());
            if let Ok(mut st) = browser.lock() {
                st.sort = sort;
            }
            search(&win, &svc, &browser, false);
        });
    }
    {
        let weak = add.as_weak();
        let svc = svc.clone();
        let browser = Arc::clone(&browser);
        add.on_pack_filters_changed(move || {
            if let Some(win) = weak.upgrade() {
                search(&win, &svc, &browser, false);
            }
        });
    }
    {
        let weak = add.as_weak();
        let svc = svc.clone();
        let browser = Arc::clone(&browser);
        add.on_pack_toggle_filter_loader(move |id| {
            let Some(win) = weak.upgrade() else { return };
            if let Ok(mut st) = browser.lock() {
                let k = id.to_string();
                if !st.selected_loaders.remove(&k) {
                    st.selected_loaders.insert(k);
                }
                sync_filter_models(&win, &st);
            }
            search(&win, &svc, &browser, false);
        });
    }
    {
        let weak = add.as_weak();
        let svc = svc.clone();
        let browser = Arc::clone(&browser);
        add.on_pack_toggle_filter_category(move |id| {
            let Some(win) = weak.upgrade() else { return };
            if let Ok(mut st) = browser.lock() {
                let k = id.to_string();
                if !st.selected_categories.remove(&k) {
                    st.selected_categories.insert(k);
                }
                sync_filter_models(&win, &st);
            }
            search(&win, &svc, &browser, false);
        });
    }
    {
        let weak = add.as_weak();
        let svc = svc.clone();
        let browser = Arc::clone(&browser);
        add.on_pack_reset_filters(move || {
            let Some(win) = weak.upgrade() else { return };
            win.set_pack_mc_version_filter("".into());
            if let Ok(mut st) = browser.lock() {
                st.selected_loaders.clear();
                st.selected_categories.clear();
                sync_filter_models(&win, &st);
            }
            search(&win, &svc, &browser, false);
        });
    }
    {
        add.on_open_pack_url(move |url| {
            if url.starts_with("https://") || url.starts_with("http://") {
                let _ = open::that(url.as_str());
            }
        });
    }
    {
        let weak = add.as_weak();
        let svc = svc.clone();
        let browser = Arc::clone(&browser);
        add.on_select_pack(move |project_id| {
            let Some(win) = weak.upgrade() else { return };
            let pid = project_id.to_string();
            let Some((hit, detail_req)) = browser.lock().ok().and_then(|mut st| {
                let hit = st.results.iter().find(|p| p.project_id == pid).cloned()?;
                st.clear_detail();
                Some((hit, st.detail_request))
            }) else {
                return;
            };

            let search_req = win.get_pack_request();
            win.set_pack_ready(false);
            win.set_pack_project(hit.project_id.as_str().into());
            win.set_instance_name(hit.title.as_str().into());
            win.set_pack_detail_title(hit.title.as_str().into());
            win.set_pack_detail_author(hit.author.as_str().into());
            win.set_pack_description(hit.description.as_str().into());
            win.set_pack_detail_body("".into());
            win.set_pack_detail_blocks(ModelRc::default());
            win.set_pack_detail_homepage(hit.homepage_url().into());
            win.set_pack_detail_issues_url("".into());
            win.set_pack_detail_source_url("".into());
            win.set_pack_detail_discord_url("".into());
            win.set_pack_detail_wiki_url("".into());
            win.set_pack_icon_url(hit.icon_url.as_deref().unwrap_or_default().into());
            win.set_pack_releases(ModelRc::default());
            win.set_pack_release("".into());
            win.set_pack_release_label("Loading versions...".into());
            win.set_pack_loading(true);
            win.set_error_message("".into());

            let rows = win.get_pack_results();
            let cached_row = (0..rows.row_count()).find_map(|index| {
                rows.row_data(index)
                    .filter(|row| row.id == project_id && row.has_icon)
            });
            let needs_icon = cached_row.is_none();
            win.set_has_pack_icon(!needs_icon);
            win.set_pack_icon(cached_row.map(|row| row.icon).unwrap_or_default());

            let client = svc.http_client.clone();
            let cache_dir = svc.paths.cache_dir.clone();
            let weak = weak.clone();
            let browser_weak = Arc::downgrade(&browser);

            let worker = svc.rt.spawn(async move {
                let icon_url = hit.icon_url.clone().unwrap_or_default();
                let icon_task = async {
                    if needs_icon && !icon_url.is_empty() {
                        let path = fetch_and_cache_mod_icon(
                            &client,
                            &cache_dir,
                            hit.provider,
                            &hit.project_id,
                            &icon_url,
                        )
                        .await?;
                        load_pack_pixels(path, PACK_ICON_EDGE).await
                    } else {
                        None
                    }
                };
                let details_task = fetch_project_details(&client, hit.provider, &hit.project_id);
                let releases_task =
                    modpack::releases_by_provider(&client, hit.provider, &hit.project_id);
                let (details_res, releases, cached_icon_path) =
                    tokio::join!(details_task, releases_task, icon_task);

                let details_opt = details_res.ok();
                let blocks = details_opt
                    .as_ref()
                    .map(|details| parse_rich_description(&details.body_markdown));
                let mut images = Vec::new();
                if let Some(blocks) = &blocks {
                    for (index, block) in blocks.iter().enumerate() {
                        if let RichBlock::Image { image_url, .. } = block {
                            images.push((index, image_url.clone()));
                            if images.len() == 6 {
                                break;
                            }
                        }
                    }
                }

                let weak_ui = weak.clone();
                let browser_ui = browser_weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(win) =
                        latest_pack_detail(&weak_ui, search_req, &browser_ui, detail_req)
                    else {
                        return;
                    };
                    win.set_pack_loading(false);
                    if let Some(pixels) = cached_icon_path {
                        win.set_pack_icon(Image::from_rgba8(pixels));
                        win.set_has_pack_icon(true);
                    }
                    if let Some(d) = details_opt {
                        win.set_pack_detail_body(render_markdown_plain(&d.body_markdown).into());
                        win.set_pack_detail_issues_url(d.issues_url.unwrap_or_default().into());
                        win.set_pack_detail_source_url(d.source_url.unwrap_or_default().into());
                        win.set_pack_detail_discord_url(d.discord_url.unwrap_or_default().into());
                        win.set_pack_detail_wiki_url(d.wiki_url.unwrap_or_default().into());
                        if let Some(blocks) = blocks {
                            let mut rows = rich_blocks_to_ui(blocks);
                            for (index, _) in &images {
                                rows[*index].kind = "image-pending".into();
                            }
                            if let Some(browser) = browser_ui.upgrade()
                                && let Ok(mut state) = browser.lock()
                            {
                                state.detail_images = images;
                            }
                            win.set_pack_detail_blocks(ModelRc::from(Rc::new(VecModel::from(
                                rows,
                            ))));
                        }
                    }
                    match releases {
                        Ok(releases) if !releases.is_empty() => {
                            let first_id = releases[0].id.clone();
                            let first_label = releases[0].display_label();
                            win.set_pack_release(first_id.into());
                            win.set_pack_release_label(first_label.into());
                            win.set_pack_releases(ModelRc::from(Rc::new(VecModel::from(
                                releases
                                    .into_iter()
                                    .map(|r| DropdownOption {
                                        label: r.display_label().into(),
                                        id: r.id.into(),
                                        enabled: true,
                                        ..Default::default()
                                    })
                                    .collect::<Vec<_>>(),
                            ))));
                            win.set_pack_ready(true);
                        }
                        Ok(_) => {
                            win.set_pack_release_label(localization::message(
                                "No installable versions",
                            ));
                            win.set_pack_message(localization::message(
                                "No installable releases found.",
                            ));
                        }
                        Err(err) => {
                            win.set_pack_release_label("Failed to load versions".into());
                            win.set_error_message(localization::message(&err.to_string()));
                        }
                    }
                });
            });
            if let Ok(mut state) = browser.lock() {
                state.detail_task = Some(CatalogTask(worker));
            } else {
                worker.abort();
            }
        });
    }
    {
        let weak = add.as_weak();
        let browser = Arc::clone(&browser);
        let svc = svc.clone();
        add.on_pack_detail_image_visible(move |row| {
            let Some(win) = weak.upgrade() else { return };
            let Ok(mut state) = browser.lock() else {
                return;
            };
            let index = row as usize;
            let Some(pos) = state.detail_images.iter().position(|(i, _)| *i == index) else {
                return;
            };
            let (_, url) = state.detail_images.swap_remove(pos);
            let model = win.get_pack_detail_blocks();
            if let Some(rows) = model
                .as_any()
                .downcast_ref::<VecModel<DescriptionBlockItem>>()
                && let Some(mut row) = rows.row_data(index)
            {
                row.kind = "image-loading".into();
                rows.set_row_data(index, row);
            }

            let request = win.get_pack_request();
            let detail_request = state.detail_request;
            let browser_weak = Arc::downgrade(&browser);
            let weak = weak.clone();
            let client = svc.http_client.clone();
            let img_dir = svc.paths.cache_dir.join("mod-images");
            state
                .detail_image_tasks
                .push(CatalogTask(svc.rt.spawn(async move {
                    use std::hash::BuildHasher;
                    let hash = std::hash::BuildHasherDefault::<std::hash::DefaultHasher>::default();
                    let key = format!("pack-{:016x}", hash.hash_one(&url));
                    let pixels =
                        match fetch_and_cache_remote_image(&client, &img_dir, &key, &url).await {
                            Some(path) => load_pack_pixels(path, 640).await,
                            None => None,
                        };
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(win) =
                            latest_pack_detail(&weak, request, &browser_weak, detail_request)
                        else {
                            return;
                        };
                        let model = win.get_pack_detail_blocks();
                        if let Some(rows) = model
                            .as_any()
                            .downcast_ref::<VecModel<DescriptionBlockItem>>()
                            && let Some(mut row) = rows.row_data(index)
                        {
                            row.kind = "image".into();
                            row.has_image = pixels.is_some();
                            row.image = pixels.map(Image::from_rgba8).unwrap_or_default();
                            rows.set_row_data(index, row);
                        }
                    });
                })));
        });
    }
    {
        let weak = add.as_weak();
        add.on_select_pack_release(move |id| {
            if let Some(win) = weak.upgrade()
                && let Some(option) = win.get_pack_releases().iter().find(|o| o.id == id)
            {
                win.set_pack_release(id);
                win.set_pack_release_label(option.label);
            }
        });
    }
    add.on_copy_error_details(|text| {
        let _ = copy_text_to_clipboard(&text);
    });

    {
        let weak = add.as_weak();
        let main = main.as_weak();
        let svc = svc.clone();
        add.on_install_pack(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_creating() || !win.get_pack_ready() || win.get_pack_loading() {
                return;
            }
            let name = match validate_instance_name(&win.get_instance_name()) {
                Ok(name) => name,
                Err(err) => {
                    win.set_error_message(localization::message(&err.to_string()));
                    return;
                }
            };
            let group = match AddInstanceGroup::from_window(&win) {
                Ok(group) => group,
                Err(err) => {
                    win.set_error_message(localization::message(&err.to_string()));
                    return;
                }
            };
            win.set_is_creating(true);
            win.set_error_message("".into());
            let source = win.get_active_source();
            let local = PathBuf::from(win.get_pack_path().as_str().trim());
            let project = win.get_pack_project().to_string();
            let project_title = win.get_pack_detail_title().to_string();
            let project_homepage = win.get_pack_detail_homepage().to_string();
            let release = win.get_pack_release().to_string();
            let icon = win.get_pack_icon_url().to_string();

            let title_display = name.clone();
            let op_id = task_progress_ui::begin_session(
                localization::template("Installing Modpack: {0}", &[&title_display]).to_string(),
                "modpack",
                true,
                vec![
                    task_progress_ui::TaskSlotSpec::running(
                        "mp-archive",
                        "Fetch & Prepare Modpack Archive",
                        match source {
                            3 => "CurseForge",
                            4 => "FTB",
                            5 => "Technic",
                            _ => "Modrinth",
                        },
                        "Resolving...",
                    ),
                    task_progress_ui::TaskSlotSpec::queued(
                        "mp-extract",
                        "Extract & Stage Pack Files",
                        "libraries",
                    ),
                    task_progress_ui::TaskSlotSpec::queued(
                        "mp-files",
                        "Download Modpack Mods & Assets",
                        "modloader",
                    ),
                    task_progress_ui::TaskSlotSpec::queued(
                        "mp-apply",
                        "Finalize Instance & Mod Index",
                        "verify",
                    ),
                ],
            );

            let (svc, weak, main) = (svc.clone(), weak.clone(), main.clone());
            let rt = svc.rt.clone();
            rt.spawn(async move {
                match import(
                    &svc,
                    op_id,
                    source,
                    local,
                    project,
                    project_title,
                    project_homepage,
                    release,
                    icon,
                    name,
                    group,
                )
                .await
                {
                    Ok((instance, loader)) => {
                        let id = instance.id.clone();
                        let inst_name = instance.name.clone();
                        let cfg = svc.state.lock().ok().map(|mut state| {
                            state.instances.insert(0, instance);
                            state.config.last_selected_instance = Some(id.clone());
                            state.config.clone()
                        });
                        super::notify_user(
                            &svc.state,
                            &localization::message("Modpack Installation Complete"),
                            &inst_name,
                            crab_launcher::platform::notifications::NotificationKind::Success,
                        );
                        if let Some(cfg) = cfg
                            && let Err(err) = save_config(&svc.paths, &cfg).await
                        {
                            tracing::warn!("Failed to save the selected instance: {err}");
                        }
                        let selected = id.clone();
                        let state = svc.state.clone();
                        let main_ui = main.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak.upgrade() {
                                win.set_is_creating(false);
                                win.invoke_cancel_clicked();
                            }
                            if let Some(win) = main_ui.upgrade() {
                                refresh_main_ui(&win, &state, Some(&selected));
                            }
                        });
                        start_instance_installation_with_loader(&main, &svc, id, loader);
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        super::notify_user(
                            &svc.state,
                            &localization::message("Modpack Installation Failed"),
                            &msg,
                            crab_launcher::platform::notifications::NotificationKind::Error,
                        );
                        let _ = slint::invoke_from_event_loop(move || {
                            with_task_progress_op(op_id, |tp| {
                                tp.set_task_state("Failed".into());
                                tp.set_error_message(localization::message(&msg));
                                tp.set_indeterminate(false);
                                tp.set_is_finished(true);
                            });
                            if let Some(win) = weak.upgrade() {
                                win.set_is_creating(false);
                                win.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }
}

#[derive(Default)]
struct EditModpackState {
    instance_id: String,
    pack_id: String,
    releases: Vec<Release>,
    request_seq: u64,
}

fn apply_changelog_to_edit(win: &EditInstanceWindow, changelog: Option<&str>) {
    let raw = changelog.map(str::trim).unwrap_or("");
    if raw.is_empty() {
        win.set_modpack_changelog_plain("".into());
        win.set_modpack_changelog_blocks(ModelRc::default());
        return;
    }
    let parsed: Vec<RichBlock> = parse_rich_description(raw)
        .into_iter()
        .filter(|b| !matches!(b, RichBlock::Image { .. }))
        .collect();
    win.set_modpack_changelog_plain(render_markdown_plain(raw).into());
    win.set_modpack_changelog_blocks(ModelRc::from(Rc::new(VecModel::from(rich_blocks_to_ui(
        parsed,
    )))));
}

pub(super) fn populate_edit_modpack_tab(win: &EditInstanceWindow, inst: &InstanceMetadata) {
    if let Some(mp) = inst
        .modpack
        .as_ref()
        .filter(|m| m.provider.eq_ignore_ascii_case("modrinth"))
    {
        win.set_has_modpack(true);
        win.set_modpack_provider(mp.provider.as_str().into());
        win.set_modpack_name(mp.pack_name.as_str().into());
        win.set_modpack_id(mp.pack_id.as_str().into());
        win.set_modpack_version_id(mp.version_id.as_str().into());
        win.set_modpack_version_name(mp.version_name.as_str().into());
        let homepage = if mp.homepage_url.trim().is_empty() {
            format!("https://modrinth.com/modpack/{}", mp.pack_id)
        } else {
            mp.homepage_url.clone()
        };
        win.set_modpack_homepage_url(homepage.into());
        win.set_modpack_selected_version_id(mp.version_id.as_str().into());
        win.set_modpack_selected_version_label(localization::template(
            "{0} (Current)",
            &[&mp.version_name],
        ));
        win.set_modpack_version_options(ModelRc::default());
        win.set_modpack_changelog_plain("".into());
        win.set_modpack_changelog_blocks(ModelRc::default());
        win.set_modpack_loading_versions(false);
        win.set_modpack_updating(false);
    } else {
        win.set_has_modpack(false);
        win.set_modpack_provider("".into());
        win.set_modpack_name("".into());
        win.set_modpack_id("".into());
        win.set_modpack_version_id("".into());
        win.set_modpack_version_name("".into());
        win.set_modpack_homepage_url("".into());
        win.set_modpack_version_options(ModelRc::default());
        win.set_modpack_selected_version_id("".into());
        win.set_modpack_selected_version_label("".into());
        win.set_modpack_changelog_plain("".into());
        win.set_modpack_changelog_blocks(ModelRc::default());
        win.set_modpack_loading_versions(false);
        win.set_modpack_updating(false);
        if win.get_active_page() == 9 {
            win.set_active_page(0);
        }
    }
}

async fn run_modpack_update(
    svc: &Services,
    op_id: u64,
    instance_id: &str,
    existing_mp: ManagedModpackInfo,
    remote_release: Option<Release>,
    local_archive: Option<PathBuf>,
) -> Result<(InstanceMetadata, Option<(ModloaderKind, String)>)> {
    let current_inst = svc.instance_manager.find_by_id(instance_id).await?;
    let root = svc.paths.instances_dir();
    tokio::fs::create_dir_all(&root)
        .await
        .map_err(|e| LauncherError::Launch(format!("Could not prepare instances folder: {e}")))?;
    let temporary = tempfile::Builder::new()
        .prefix(".crab-import-")
        .tempdir_in(&root)
        .map_err(|e| LauncherError::Launch(format!("Could not stage modpack update: {e}")))?;

    let (source_path, next_version_id, next_version_name) = if let Some(rel) = remote_release {
        update_task_progress_for_modpack(
            op_id,
            &StageProgress {
                stage: "Downloading modpack update from Modrinth...".into(),
                completed_files: 0,
                total_files: 0,
                downloaded_bytes: 0,
                total_bytes: 0,
                current_file: String::new(),
                indeterminate: true,
            },
        );
        let (url, hash) = rel.archive().ok_or_else(|| {
            LauncherError::Launch("This Modrinth version does not offer a modpack archive.".into())
        })?;
        let path = temporary.path().join("update.mrpack");
        modpack::download_archive(&svc.http_client, url, hash, &path).await?;
        (path, rel.id.clone(), rel.display_label())
    } else if let Some(local) = local_archive {
        let label = local
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Local File")
            .to_string();
        (
            local,
            format!("local-{}", chrono::Utc::now().timestamp()),
            label,
        )
    } else {
        return Err(LauncherError::Launch(
            "No modpack update source selected.".into(),
        ));
    };

    let path_for_inspect = source_path.clone();
    let pack = tokio::task::spawn_blocking(move || modpack::inspect(&path_for_inspect))
        .await
        .map_err(|e| LauncherError::Launch(e.to_string()))??;
    let version_type = svc
        .state
        .lock()
        .ok()
        .and_then(|s| {
            s.versions
                .iter()
                .find(|v| v.id == pack.minecraft)
                .map(|v| v.version_type)
        })
        .unwrap_or(VersionType::Release);

    let staged_game = temporary.path().join(".minecraft");
    let new_managed_files = modpack::stage_with_progress(
        &svc.http_client,
        &pack,
        source_path,
        staged_game.clone(),
        move |p| update_task_progress_for_modpack(op_id, &p),
    )
    .await?;

    update_task_progress_for_modpack(
        op_id,
        &StageProgress {
            stage: "Applying modpack files to instance...".into(),
            completed_files: 0,
            total_files: 0,
            downloaded_bytes: 0,
            total_bytes: 0,
            current_file: String::new(),
            indeterminate: true,
        },
    );

    let target_game = svc.paths.instance_game_dir(&current_inst.dir_name);
    modpack::sync_staged_update(
        staged_game,
        target_game.clone(),
        existing_mp.managed_files.clone(),
        new_managed_files.clone(),
    )
    .await?;

    update_task_progress_for_modpack(
        op_id,
        &StageProgress {
            stage: "Refreshing mod metadata and icons...".into(),
            completed_files: 0,
            total_files: 0,
            downloaded_bytes: 0,
            total_bytes: 0,
            current_file: String::new(),
            indeterminate: true,
        },
    );
    let mods_dir = target_game.join("mods");
    let _ =
        modpack::enrich_installed_mods_metadata(&svc.http_client, &mods_dir, &svc.paths.cache_dir)
            .await;

    let spec = pack.loader.as_ref().map(|(kind, version)| ModloaderSpec {
        kind: *kind,
        version: version.clone(),
    });
    let updated_mp = ManagedModpackInfo {
        provider: existing_mp.provider,
        pack_name: existing_mp.pack_name,
        pack_id: existing_mp.pack_id,
        version_id: next_version_id,
        version_name: next_version_name,
        homepage_url: existing_mp.homepage_url,
        managed_files: new_managed_files,
    };

    let updated = svc
        .instance_manager
        .apply_modpack_update(instance_id, &pack.minecraft, version_type, spec, updated_mp)
        .await?;

    // Atualiza components.json para refletir nova versão de Minecraft/modloader na aba Version.
    let inst_dir = svc.paths.instance_dir(&updated.dir_name);
    let comp_path = inst_dir.join("components.json");
    if comp_path.is_file() {
        let _ = tokio::fs::remove_file(&comp_path).await;
    }
    let _ = ComponentManifest::load_or_init(&inst_dir, &updated);

    Ok((updated, pack.loader))
}

fn load_modpack_releases_for_edit(
    win: &EditInstanceWindow,
    svc: &Services,
    edit_state: &Arc<Mutex<EditModpackState>>,
) {
    if !win.get_has_modpack() {
        return;
    }
    let inst_id = win.get_instance_id().to_string();
    let pack_id = win.get_modpack_id().to_string();
    let current_ver_id = win.get_modpack_version_id().to_string();
    if pack_id.is_empty() {
        return;
    }

    let req_seq = {
        let Ok(mut st) = edit_state.lock() else {
            return;
        };
        if st.instance_id == inst_id && st.pack_id == pack_id && !st.releases.is_empty() {
            let selected = win.get_modpack_selected_version_id().to_string();
            let chosen = st
                .releases
                .iter()
                .find(|r| r.id == selected)
                .or_else(|| st.releases.iter().find(|r| r.id == current_ver_id))
                .or_else(|| st.releases.first());
            if let Some(rel) = chosen {
                apply_changelog_to_edit(win, rel.changelog.as_deref());
            }
            return;
        }
        st.instance_id = inst_id.clone();
        st.pack_id = pack_id.clone();
        st.releases.clear();
        st.request_seq = st.request_seq.wrapping_add(1);
        st.request_seq
    };

    let provider_str = win.get_modpack_provider().to_string();
    let provider = if provider_str.eq_ignore_ascii_case("CurseForge") {
        ModProvider::CurseForge
    } else if provider_str.eq_ignore_ascii_case("FTB") {
        ModProvider::Ftb
    } else if provider_str.eq_ignore_ascii_case("Technic") {
        ModProvider::Technic
    } else {
        ModProvider::Modrinth
    };
    win.set_modpack_loading_versions(true);
    let weak = win.as_weak();
    let client = svc.http_client.clone();
    let edit_state = Arc::clone(edit_state);
    svc.rt.spawn(async move {
        let res = modpack::releases_by_provider(&client, provider, &pack_id).await;
        let _ = slint::invoke_from_event_loop(move || {
            let Ok(mut st) = edit_state.lock() else {
                return;
            };
            if st.request_seq != req_seq {
                return;
            }
            let Some(win) = weak.upgrade() else { return };
            win.set_modpack_loading_versions(false);
            match res {
                Ok(releases) if !releases.is_empty() => {
                    let current_id = win.get_modpack_version_id().to_string();
                    let opts: Vec<DropdownOption> = releases
                        .iter()
                        .map(|r| DropdownOption {
                            id: r.id.as_str().into(),
                            label: r.update_dropdown_label(r.id == current_id).into(),
                            enabled: true,
                            ..Default::default()
                        })
                        .collect();
                    let initial = releases
                        .iter()
                        .find(|r| r.id == current_id)
                        .unwrap_or(&releases[0]);
                    win.set_modpack_selected_version_id(initial.id.as_str().into());
                    win.set_modpack_selected_version_label(
                        initial
                            .update_dropdown_label(initial.id == current_id)
                            .into(),
                    );
                    apply_changelog_to_edit(&win, initial.changelog.as_deref());
                    win.set_modpack_version_options(ModelRc::from(Rc::new(VecModel::from(opts))));
                    st.releases = releases;
                }
                Ok(_) => {
                    win.set_modpack_version_options(ModelRc::default());
                    win.set_modpack_changelog_plain("".into());
                    win.set_modpack_changelog_blocks(ModelRc::default());
                }
                Err(err) => {
                    win.set_error_message(localization::message(&format!(
                        "Failed to load modpack versions: {err}"
                    )));
                }
            }
        });
    });
}

pub(super) fn wire_edit_modpack(main: &MainWindow, edit: &EditInstanceWindow, svc: &Services) {
    let edit_state = Arc::new(Mutex::new(EditModpackState::default()));

    {
        let weak = edit.as_weak();
        let svc = svc.clone();
        let edit_state = Arc::clone(&edit_state);
        edit.on_modpack_tab_opened(move || {
            if let Some(win) = weak.upgrade() {
                load_modpack_releases_for_edit(&win, &svc, &edit_state);
            }
        });
    }

    {
        let weak = edit.as_weak();
        let edit_state = Arc::clone(&edit_state);
        edit.on_modpack_version_selected(move |vid| {
            let Some(win) = weak.upgrade() else { return };
            let current_id = win.get_modpack_version_id().to_string();
            let chosen = edit_state
                .lock()
                .ok()
                .and_then(|st| st.releases.iter().find(|r| r.id == vid.as_str()).cloned());
            if let Some(rel) = chosen {
                win.set_modpack_selected_version_id(vid);
                win.set_modpack_selected_version_label(
                    rel.update_dropdown_label(rel.id == current_id).into(),
                );
                apply_changelog_to_edit(&win, rel.changelog.as_deref());
            }
        });
    }

    {
        edit.on_modpack_open_url_clicked(move |url| {
            if url.starts_with("https://") || url.starts_with("http://") {
                let _ = open::that(url.as_str());
            }
        });
    }

    // Update Pack (via versão selecionada do Modrinth)
    {
        let main_weak = main.as_weak();
        let edit_weak = edit.as_weak();
        let svc = svc.clone();
        let edit_state = Arc::clone(&edit_state);
        edit.on_modpack_update_clicked(move || {
            let Some(win) = edit_weak.upgrade() else {
                return;
            };
            if win.get_is_running() || win.get_modpack_updating() {
                return;
            }
            let inst_id = win.get_instance_id().to_string();
            let target_vid = win.get_modpack_selected_version_id().to_string();
            if target_vid.is_empty() || target_vid == win.get_modpack_version_id().as_str() {
                return;
            }
            let Some(release) = edit_state
                .lock()
                .ok()
                .and_then(|st| st.releases.iter().find(|r| r.id == target_vid).cloned())
            else {
                return;
            };
            let existing_mp = svc.state.lock().ok().and_then(|g| {
                g.instances
                    .iter()
                    .find(|i| i.id == inst_id)
                    .and_then(|i| i.modpack.clone())
            });
            let Some(existing_mp) = existing_mp else {
                return;
            };

            win.set_modpack_updating(true);
            win.set_error_message("".into());
            win.set_status_message(localization::message("Updating modpack..."));

            let pack_name = existing_mp.pack_name.clone();
            let op_id = task_progress_ui::begin_session(
                localization::template("Updating Modpack: {0}", &[&pack_name]).to_string(),
                "modpack",
                true,
                vec![
                    task_progress_ui::TaskSlotSpec::running(
                        "mp-archive",
                        "Download Updated Modpack Archive",
                        "Modrinth",
                        "Resolving...",
                    ),
                    task_progress_ui::TaskSlotSpec::queued(
                        "mp-extract",
                        "Extract & Stage Update",
                        "libraries",
                    ),
                    task_progress_ui::TaskSlotSpec::queued(
                        "mp-files",
                        "Download Updated Mods & Assets",
                        "modloader",
                    ),
                    task_progress_ui::TaskSlotSpec::queued(
                        "mp-apply",
                        "Sync Files & Preserve Saves",
                        "verify",
                    ),
                ],
            );

            let svc_c = svc.clone();
            let edit_weak_c = edit_weak.clone();
            let main_weak_c = main_weak.clone();
            let edit_state_c = Arc::clone(&edit_state);
            svc.rt.spawn(async move {
                match run_modpack_update(&svc_c, op_id, &inst_id, existing_mp, Some(release), None)
                    .await
                {
                    Ok((updated, loader)) => {
                        if let Ok(mut g) = svc_c.state.lock()
                            && let Some(slot) = g.instances.iter_mut().find(|i| i.id == updated.id)
                        {
                            *slot = updated.clone();
                        }
                        if let Ok(mut st) = edit_state_c.lock() {
                            st.releases.clear();
                        }
                        let updated_id = updated.id.clone();
                        let svc_ui = svc_c.clone();
                        let edit_ui = edit_weak_c.clone();
                        let main_ui = main_weak_c.clone();
                        let edit_state_ui = Arc::clone(&edit_state_c);
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = edit_ui.upgrade() {
                                populate_edit_instance_window(&w, &svc_ui, &updated_id);
                                w.set_active_page(9);
                                w.set_status_message(localization::message(
                                    "Modpack updated successfully.",
                                ));
                                load_modpack_releases_for_edit(&w, &svc_ui, &edit_state_ui);
                            }
                            if let Some(m) = main_ui.upgrade() {
                                refresh_main_ui(&m, &svc_ui.state, Some(&updated_id));
                            }
                        });
                        start_instance_installation_with_loader(
                            &main_weak_c,
                            &svc_c,
                            updated.id,
                            loader,
                        );
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        super::notify_user(
                            &svc_c.state,
                            &localization::message("Modpack Installation Failed"),
                            &msg,
                            crab_launcher::platform::notifications::NotificationKind::Error,
                        );
                        let _ = slint::invoke_from_event_loop(move || {
                            with_task_progress_op(op_id, |tp| {
                                tp.set_task_state("Failed".into());
                                tp.set_error_message(localization::message(&msg));
                                tp.set_indeterminate(false);
                                tp.set_is_finished(true);
                            });
                            if let Some(w) = edit_weak_c.upgrade() {
                                w.set_modpack_updating(false);
                                w.set_status_message("".into());
                                w.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }

    // Update From File (arquivo .mrpack ou .zip local)
    {
        let main_weak = main.as_weak();
        let edit_weak = edit.as_weak();
        let svc = svc.clone();
        let edit_state = Arc::clone(&edit_state);
        edit.on_modpack_update_from_file_clicked(move || {
            let Some(win) = edit_weak.upgrade() else {
                return;
            };
            if win.get_is_running() || win.get_modpack_updating() {
                return;
            }
            let inst_id = win.get_instance_id().to_string();
            let existing_mp = svc.state.lock().ok().and_then(|g| {
                g.instances
                    .iter()
                    .find(|i| i.id == inst_id)
                    .and_then(|i| i.modpack.clone())
            });
            let Some(existing_mp) = existing_mp else {
                return;
            };

            let svc_c = svc.clone();
            let edit_weak_c = edit_weak.clone();
            let main_weak_c = main_weak.clone();
            let edit_state_c = Arc::clone(&edit_state);
            svc.rt.spawn(async move {
                let picked =
                    tokio::task::spawn_blocking(crab_launcher::platform::pick_modpack_file)
                        .await
                        .map_err(|e| LauncherError::Launch(e.to_string()))
                        .and_then(|r| r);

                let local_path = match picked {
                    Ok(Some(p)) => p,
                    Ok(None) => return,
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = edit_weak_c.upgrade() {
                                w.set_error_message(localization::message(&msg));
                            }
                        });
                        return;
                    }
                };

                let pack_name = existing_mp.pack_name.clone();
                let edit_ui_start = edit_weak_c.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = edit_ui_start.upgrade() {
                        w.set_modpack_updating(true);
                        w.set_error_message("".into());
                        w.set_status_message(localization::message(
                            "Updating modpack from file...",
                        ));
                    }
                });
                let op_id = task_progress_ui::begin_session(
                    localization::template("Updating Modpack: {0}", &[&pack_name]).to_string(),
                    "modpack",
                    true,
                    vec![
                        task_progress_ui::TaskSlotSpec::running(
                            "mp-archive",
                            "Read Local Modpack Archive",
                            "metadata",
                            "Checking...",
                        ),
                        task_progress_ui::TaskSlotSpec::queued(
                            "mp-extract",
                            "Extract & Stage Update",
                            "libraries",
                        ),
                        task_progress_ui::TaskSlotSpec::queued(
                            "mp-files",
                            "Download Updated Mods & Assets",
                            "modloader",
                        ),
                        task_progress_ui::TaskSlotSpec::queued(
                            "mp-apply",
                            "Sync Files & Preserve Saves",
                            "verify",
                        ),
                    ],
                );

                match run_modpack_update(
                    &svc_c,
                    op_id,
                    &inst_id,
                    existing_mp,
                    None,
                    Some(local_path),
                )
                .await
                {
                    Ok((updated, loader)) => {
                        if let Ok(mut g) = svc_c.state.lock()
                            && let Some(slot) = g.instances.iter_mut().find(|i| i.id == updated.id)
                        {
                            *slot = updated.clone();
                        }
                        if let Ok(mut st) = edit_state_c.lock() {
                            st.releases.clear();
                        }
                        let updated_id = updated.id.clone();
                        let svc_ui = svc_c.clone();
                        let edit_ui = edit_weak_c.clone();
                        let main_ui = main_weak_c.clone();
                        let edit_state_ui = Arc::clone(&edit_state_c);
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = edit_ui.upgrade() {
                                populate_edit_instance_window(&w, &svc_ui, &updated_id);
                                w.set_active_page(9);
                                w.set_status_message(localization::message(
                                    "Modpack updated from file.",
                                ));
                                load_modpack_releases_for_edit(&w, &svc_ui, &edit_state_ui);
                            }
                            if let Some(m) = main_ui.upgrade() {
                                refresh_main_ui(&m, &svc_ui.state, Some(&updated_id));
                            }
                        });
                        start_instance_installation_with_loader(
                            &main_weak_c,
                            &svc_c,
                            updated.id,
                            loader,
                        );
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        super::notify_user(
                            &svc_c.state,
                            &localization::message("Modpack Installation Failed"),
                            &msg,
                            crab_launcher::platform::notifications::NotificationKind::Error,
                        );
                        let _ = slint::invoke_from_event_loop(move || {
                            with_task_progress_op(op_id, |tp| {
                                tp.set_task_state("Failed".into());
                                tp.set_error_message(localization::message(&msg));
                                tp.set_indeterminate(false);
                                tp.set_is_finished(true);
                            });
                            if let Some(w) = edit_weak_c.upgrade() {
                                w.set_modpack_updating(false);
                                w.set_status_message("".into());
                                w.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }
}

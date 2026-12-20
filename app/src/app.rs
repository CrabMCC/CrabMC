use crab_launcher::core::auth::account::{
    AccountKind, LaunchCredentials, MinecraftAccount, offline_player_uuid,
};
use crab_launcher::core::auth::microsoft::generate_qr_matrix;
use crab_launcher::core::auth::minecraft::AccountManager;
use crab_launcher::core::auth::token_store::OsTokenStore;
use crab_launcher::core::components::manager::{ComponentManifest, build_patched_client_jar};
use crab_launcher::core::components::model::ModloaderKind;
use crab_launcher::core::components::profile::{LoaderProfile, compose_version_metadata};
use crab_launcher::core::config::{
    InstanceGridSpacing, InstanceIconSize, InstanceSortBy, InterfaceFont, LaunchBehavior,
    LauncherConfig, SidebarPosition, StatusBarPosition, ToolbarPosition,
    detect_conflicting_jvm_args, validate_memory_for_java_arch,
};
use crab_launcher::core::groups::{GroupManager, InstanceGroup};
use crab_launcher::core::icon_packs::{
    DEFAULT_ICON_PACK_ID, discover_icon_packs, import_icon_pack_zip,
};
use crab_launcher::core::installation::installer::InstanceInstaller;
use crab_launcher::core::installation::progress::{InstallProgress, InstallStage, format_bytes};
use crab_launcher::core::instance::{
    EffectiveInstanceSettings, InstallationStatus, InstanceMetadata, InstanceOverrides,
    sort_instances_in_place, validate_instance_name,
};
use crab_launcher::core::java::discovery::discover_java_runtimes;
use crab_launcher::core::java::installer::{
    JavaInstallProgress, install_java_build_with_progress, install_temurin_runtime,
};
use crab_launcher::core::java::providers::{
    AvailableJavaBuild, JavaPackageType, JavaProviderKind, fetch_provider_builds,
};
use crab_launcher::core::java::resolver::{
    JavaMajorRange, required_java_major, select_compatible_runtime,
};
use crab_launcher::core::java::runtime::{
    JavaRuntime, probe_java_executable, probe_java_for_major, test_jvm_arguments,
};
use crab_launcher::core::jvm_presets::JvmPresetStore;
use crab_launcher::core::launch::command_builder::build_launch_command;
use crab_launcher::core::launch::console::{ConsoleBuffer, LogLevel};
use crab_launcher::core::launch::planner::{
    build_launch_plan_detailed, build_launch_summary, ensure_legacy_fullscreen_option,
    prepare_legacy_assets, verify_required_files_incremental,
};
use crab_launcher::core::launch::process::{ProcessEvent, ProcessManager};
use crab_launcher::core::launch::supervisor::{
    ProcessExitKind, SupervisorLaunchSpec, spawn_supervised_launch,
};
use crab_launcher::core::manifest::ManifestSource;
use crab_launcher::core::minecraft::libraries::TargetPlatform;
use crab_launcher::core::minecraft::metadata::VersionMetadata;
use crab_launcher::core::modloaders::installer::{
    ModloaderInstallProgress, install_modloader_with_progress, remove_modloader,
};
use crab_launcher::core::modloaders::provider::{AvailableLoaderVersion, fetch_loader_versions};
use crab_launcher::core::mods::manager::{
    import_local_mod, list_local_mods, remove_local_mod, toggle_local_mod,
};
use crab_launcher::core::mods::platform::{
    ContentKind, ModIndex, ModProvider, ModRemoteVersion, ModSearchResult, ModSortBy,
    SearchFilters, download_and_record_content_with_progress, export_mods_list_markdown,
    fetch_and_cache_remote_image, fetch_content_versions, fetch_curseforge_versions,
    fetch_modrinth_versions, fetch_project_details, render_markdown_plain,
    resolve_required_dependencies, search_content_filtered_paged,
};
use crab_launcher::core::mods::rich_text::{RichBlock, parse_rich_description};
use crab_launcher::core::resources::logs::{
    delete_session_log, list_session_logs, logs_dir, read_log_lines,
};
use crab_launcher::core::resources::packs::{
    LocalPackInfo, PackCompatibility, check_resource_pack_compatibility, has_known_shader_mod,
    import_pack, list_packs, remove_pack, shader_packs_dir, texture_packs_dir,
};
use crab_launcher::core::resources::screenshots::{
    delete_screenshot, list_screenshots, rename_screenshot, screenshots_dir,
};
use crab_launcher::core::resources::servers::{MinecraftServerEntry, load_servers, save_servers};
use crab_launcher::core::resources::worlds::{
    LocalWorldInfo, backup_world_copy, delete_world, export_world_zip, import_world_zip,
    list_worlds, read_world_seed, rename_world, reset_world_icon, saves_dir,
};
use crab_launcher::core::themes::loader::{
    discover_and_load_themes, import_theme_zip, inspect_theme_zip, load_theme_by_id,
};
use crab_launcher::core::themes::model::{ResolvedTheme, RgbaColor, ThemeEffect};
use crab_launcher::core::tweaks::model::{PerformanceTweaks, SystemCapabilities};
use crab_launcher::core::tweaks::resolver::resolve_performance_tweaks;
use crab_launcher::core::version::{MinecraftVersion, VersionType};
use crab_launcher::error::{LauncherError, Result};
use crab_launcher::platform::paths::AppPaths;
use crab_launcher::platform::system_info::{
    detect_available_memory_mib, detect_native_monitor_resolution, detect_system_memory_mib,
    format_mib_display, format_system_info_report_from_caps,
};
use crab_launcher::platform::{
    detect_system_capabilities, open_in_file_manager, open_mangohud_config, pick_icon_file,
    pick_java_executable,
};
use crab_launcher::services::download::{DEFAULT_MAX_CONCURRENT_DOWNLOADS, DownloadManager};
use crab_launcher::services::http::{build_auth_http_client, build_http_client};
use std::time::{Duration, Instant};
#[path = "app/accounts/mod.rs"]
mod accounts;
#[path = "app/export_instance_ui.rs"]
mod export_instance_ui;
#[path = "app/icon_pack_ui.rs"]
mod icon_pack_ui;
#[path = "app/jvm_presets_ui.rs"]
mod jvm_presets_ui;
mod localization;
#[path = "app/modpack_ui.rs"]
mod modpack_ui;
#[path = "app/news_ui.rs"]
mod news_ui;
#[path = "app/notes_ui.rs"]
mod notes_ui;
mod pinned_java_ui;
#[path = "app/proxy_settings_ui.rs"]
mod proxy_settings_ui;
#[path = "app/services_settings_ui.rs"]
mod services_settings_ui;
#[path = "app/setup_ui.rs"]
mod setup_ui;
#[path = "app/task_progress_ui.rs"]
mod task_progress_ui;
#[path = "app/tools_settings_ui.rs"]
mod tools_settings_ui;
#[path = "app/update_ui.rs"]
mod update_ui;
#[path = "app/window_positioning.rs"]
mod window_positioning;
#[path = "app/window_sizes.rs"]
mod window_sizes;
use crab_launcher::services::instance_manager::InstanceManager;
use crab_launcher::services::manifest_service::ManifestService;
use crab_launcher::services::storage::{ensure_base_directories, read_json, save_config};
use reqwest::Client;
use slint::Model;
use slint::{
    ComponentHandle, Image, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString, VecModel, Weak,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;
use tracing::{Instrument, error, info};

slint::include_modules!();

fn apply_interface_language(language: &str) {
    let language = if language == "pt-BR" { "pt-BR" } else { "en" };
    localization::select(language);
    if let Err(error) = slint::select_bundled_translation(language) {
        error!("Could not select interface language {language}: {error:?}");
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SelectJavaTarget {
    Pinned(u32),
    GlobalSettings,
    EditInstance,
    InstanceOverride(String),
}

#[derive(Clone)]
struct InstanceJavaCatalog {
    minecraft_version: String,
    loader: Option<ModloaderKind>,
}

#[derive(PartialEq, Eq)]
enum CloseConsoleState {
    Inactive,
    GameRunning,
    GameFinished,
}

struct AppState {
    instances: Vec<InstanceMetadata>,
    groups: Vec<InstanceGroup>,
    versions: Vec<MinecraftVersion>,
    latest_release: Option<String>,
    manifest_loaded: bool,
    config: LauncherConfig,
    jvm_presets: JvmPresetStore,
    java_runtimes: Vec<JavaRuntime>,
    java_catalog: Vec<AvailableJavaBuild>,
    instance_java_catalog: Option<InstanceJavaCatalog>,
    java_catalog_request: u64,
    loader_catalog: Vec<AvailableLoaderVersion>,
    add_loader_cache: HashMap<(ModloaderKind, String), Vec<AvailableLoaderVersion>>,
    select_icon_for_add: bool,
    select_icon_group_id: Option<String>,
    themes: Vec<ResolvedTheme>,
    themes_loaded: bool,
    accounts: Vec<MinecraftAccount>,
    account_avatars: HashMap<String, Vec<u8>>,
    native_resolution: Option<(u32, u32)>,
    capabilities: SystemCapabilities,
    capabilities_ready: bool,
    java_discovery_done: bool,
    select_java_target: SelectJavaTarget,
    select_java_range: Option<JavaMajorRange>,
    select_java_request: u64,
    last_launch_summary_text: String,
    active_installs: HashMap<String, CancellationToken>,
    active_install_cancel: Option<CancellationToken>,
    focused_install_id: Option<String>,
    running_instances: HashSet<String>,
    session_starts: HashMap<String, std::time::Instant>,
    console_buffers: HashMap<String, ConsoleBuffer>,
    focused_console_id: Option<String>,
    console_open: bool,
    console_refresh_pending: bool,
    close_console_state: CloseConsoleState,
    auth_cancel: Option<CancellationToken>,
}

impl AppState {
    fn new(capabilities: SystemCapabilities) -> Self {
        Self {
            instances: Vec::new(),
            groups: Vec::new(),
            versions: Vec::new(),
            latest_release: None,
            manifest_loaded: false,
            config: LauncherConfig::default(),
            jvm_presets: JvmPresetStore::default(),
            java_runtimes: Vec::new(),
            java_catalog: Vec::new(),
            instance_java_catalog: None,
            java_catalog_request: 0,
            loader_catalog: Vec::new(),
            add_loader_cache: HashMap::new(),
            select_icon_for_add: false,
            select_icon_group_id: None,
            themes: Vec::new(),
            themes_loaded: false,
            accounts: Vec::new(),
            account_avatars: HashMap::new(),
            native_resolution: None,
            capabilities,
            capabilities_ready: false,
            java_discovery_done: false,
            select_java_target: SelectJavaTarget::EditInstance,
            select_java_range: None,
            select_java_request: 0,
            last_launch_summary_text: String::new(),
            active_installs: HashMap::new(),
            active_install_cancel: None,
            focused_install_id: None,
            running_instances: HashSet::new(),
            session_starts: HashMap::new(),
            console_buffers: HashMap::new(),
            focused_console_id: None,
            console_open: false,
            console_refresh_pending: false,
            close_console_state: CloseConsoleState::Inactive,
            auth_cancel: None,
        }
    }
}

thread_local! {
    static MAIN_WIN: std::cell::RefCell<Option<Weak<MainWindow>>> =
        const { std::cell::RefCell::new(None) };
    static TASK_PROGRESS_WIN: std::cell::RefCell<Option<Weak<TaskProgressWindow>>> =
        const { std::cell::RefCell::new(None) };
    static REVIEW_MODS_WIN: std::cell::RefCell<Option<Weak<ReviewModsWindow>>> =
        const { std::cell::RefCell::new(None) };
    static JAVA_INCOMPAT_WIN: std::cell::RefCell<Option<Weak<JavaIncompatibleWindow>>> =
        const { std::cell::RefCell::new(None) };
    static INSUFFICIENT_MEM_WIN: std::cell::RefCell<Option<Weak<InsufficientMemoryWindow>>> =
        const { std::cell::RefCell::new(None) };
    static MANAGE_JVM_PRESETS_WIN: std::cell::RefCell<Option<Weak<ManageJvmPresetsWindow>>> =
        const { std::cell::RefCell::new(None) };
    static PENDING_MEM_WARNING_LAUNCH: std::cell::RefCell<Option<(String, bool, LaunchMode)>> =
        const { std::cell::RefCell::new(None) };
    static RENAME_FOLDER_WIN: std::cell::RefCell<Option<Weak<RenameFolderConfirmWindow>>> =
        const { std::cell::RefCell::new(None) };
    static LAUNCH_OFFLINE_WIN: std::cell::RefCell<Option<Weak<LaunchOfflineWindow>>> =
        const { std::cell::RefCell::new(None) };
    static SETUP_WIN: std::cell::RefCell<Option<Weak<FirstRunSetupWindow>>> =
        const { std::cell::RefCell::new(None) };
    static PERSISTENT_CLIPBOARD: std::cell::RefCell<Option<arboard::Clipboard>> =
        const { std::cell::RefCell::new(None) };
}

/// Copia texto para o clipboard mantendo a instância `arboard::Clipboard` viva no processo
/// (evita perda imediata da seleção em X11/Wayland) com fallback para `wl-copy` sob Wayland.
fn copy_text_to_clipboard(text: &str) -> bool {
    let copied = PERSISTENT_CLIPBOARD.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = arboard::Clipboard::new().ok();
        }
        if let Some(cb) = slot.as_mut() {
            if cb.set_text(text.to_string()).is_ok() {
                return true;
            }
            // Se o display reconectou ou falhou, tenta recriar o handle uma vez.
            if let Ok(mut fresh) = arboard::Clipboard::new() {
                let ok = fresh.set_text(text.to_string()).is_ok();
                *slot = Some(fresh);
                return ok;
            }
        }
        false
    });
    if copied {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            && let Ok(mut child) = std::process::Command::new("wl-copy")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            return true;
        }
    }
    false
}

/// Codifica um caminho absoluto em URI `file:///...` compatível com `text/uri-list`.
#[cfg(target_os = "linux")]
fn path_to_file_uri(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy();
    let mut encoded = String::with_capacity(raw.len() + 16);
    encoded.push_str("file://");
    for b in raw.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(*b as char);
            }
            _ => encoded.push_str(&format!("%{:02X}", b)),
        }
    }
    encoded
}

/// Copia um arquivo para a área de transferência como URI de arquivo (para colar em gerenciadores
/// de arquivos, Discord, etc.), com fallback seguro para o caminho em texto persistente.
fn copy_file_to_clipboard(path: &std::path::Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        let uri_list = format!("{}\r\n", path_to_file_uri(path));
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            && let Ok(mut child) = std::process::Command::new("wl-copy")
                .args(["--type", "text/uri-list"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            && let Some(mut stdin) = child.stdin.take()
            && stdin.write_all(uri_list.as_bytes()).is_ok()
        {
            return true;
        }
        if let Ok(mut child) = std::process::Command::new("xclip")
            .args(["-selection", "clipboard", "-t", "text/uri-list"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            && let Some(mut stdin) = child.stdin.take()
            && stdin.write_all(uri_list.as_bytes()).is_ok()
        {
            return true;
        }
    }
    copy_text_to_clipboard(&path.to_string_lossy())
}

/// Copia os pixels de uma imagem para o clipboard mantendo a seleção viva no Linux/Wayland.
fn copy_image_to_clipboard(path: &std::path::Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            && let Ok(raw_png) = std::fs::read(path)
        {
            let is_png = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("png"))
                .unwrap_or(false);
            if is_png
                && let Ok(mut child) = std::process::Command::new("wl-copy")
                    .args(["--type", "image/png"])
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                && let Some(mut stdin) = child.stdin.take()
                && stdin.write_all(&raw_png).is_ok()
            {
                return true;
            }
        }
    }
    let Ok(img) = image::open(path) else {
        return false;
    };
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    let raw = rgba.into_raw();
    PERSISTENT_CLIPBOARD.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = arboard::Clipboard::new().ok();
        }
        if let Some(cb) = slot.as_mut() {
            let data = arboard::ImageData {
                width: width as usize,
                height: height as usize,
                bytes: std::borrow::Cow::Owned(raw),
            };
            return cb.set_image(data).is_ok();
        }
        false
    })
}

#[derive(Clone)]
enum LaunchMode {
    Normal,
    AsAccount(String),
    Offline(LaunchCredentials),
    Demo,
    WithProfiler(crab_launcher::core::tools::ProfilerKind),
}

fn format_utc_as_local(dt: chrono::DateTime<chrono::Utc>) -> String {
    dt.with_timezone(&chrono::Local)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

fn sync_launch_offline_window(
    win: &LaunchOfflineWindow,
    state: &Arc<Mutex<AppState>>,
    preferred_account_id: Option<&str>,
) {
    let accounts: Vec<OfflineAccountEntry> = state
        .lock()
        .ok()
        .map(|g| {
            g.accounts
                .iter()
                .filter(|a| a.kind == AccountKind::Offline)
                .map(|a| OfflineAccountEntry {
                    id: SharedString::from(&a.id),
                    username: SharedString::from(&a.username),
                    is_default: a.is_default,
                    avatar: account_avatar(&g, a),
                })
                .collect()
        })
        .unwrap_or_default();

    let current_sel = win.get_selected_account_id().to_string();
    let next_sel = preferred_account_id
        .and_then(|pid| accounts.iter().find(|a| a.id.as_str() == pid))
        .or_else(|| accounts.iter().find(|a| a.id.as_str() == current_sel))
        .or_else(|| accounts.iter().find(|a| a.is_default))
        .or_else(|| accounts.first())
        .map(|a| a.id.clone())
        .unwrap_or_default();

    win.set_offline_accounts(ModelRc::from(Rc::new(VecModel::from(accounts))));
    win.set_selected_account_id(next_sel);
}

fn classify_status_kind(msg: &str) -> &'static str {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("fail")
        || lower.contains("error")
        || lower.contains("crash")
        || lower.contains("cannot")
        || lower.contains("unable")
        || lower.contains("invalid")
        || lower.contains("incompatible")
        || lower.contains("missing")
        || lower.contains("denied")
    {
        "error"
    } else if lower.contains("already running")
        || lower.contains("warning")
        || lower.contains("cancel")
        || lower.contains("expired")
        || lower.contains("unavailable")
    {
        "warning"
    } else if lower.contains("downloading") || lower.contains("installing") {
        "downloading"
    } else if lower.contains("loading")
        || lower.contains("fetching")
        || lower.contains("checking")
        || lower.contains("refreshing")
        || lower.contains("authenticating")
        || lower.contains("preparing")
        || lower.contains("starting")
        || lower.contains("stopping")
        || lower.contains("repairing")
        || lower.contains("updating")
        || lower.contains("verifying")
        || lower.contains("creating")
        || lower.contains("copying")
    {
        "busy"
    } else if lower.contains("running") || lower.contains("launched") {
        "running"
    } else if lower == "ready"
        || lower.contains("saved")
        || lower.contains("created")
        || lower.contains("added")
        || lower.contains("renamed")
        || lower.contains("copied")
        || lower.contains("deleted")
        || lower.contains("removed")
        || lower.contains("completed")
        || lower.contains("installed")
        || lower.contains("applied")
        || lower.contains("updated")
        || lower.contains("reset")
    {
        "success"
    } else {
        "info"
    }
}

thread_local! {
    static MAIN_STATUS_TIMER: std::cell::RefCell<slint::Timer> =
        std::cell::RefCell::new(slint::Timer::default());
    static MAIN_STATUS_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn is_transient_status_kind(kind: &str) -> bool {
    matches!(kind, "success" | "info" | "warning" | "error")
}

fn apply_main_status(win: &MainWindow, msg: impl Into<String>) {
    let text = msg.into();
    let kind = classify_status_kind(&text);
    win.set_status_kind(SharedString::from(kind));
    win.set_status_text(localization::message(&text));

    let next_gen = MAIN_STATUS_GEN.with(|g| {
        let v = g.get().wrapping_add(1);
        g.set(v);
        v
    });
    if !text.trim().is_empty() && is_transient_status_kind(kind) {
        let weak = win.as_weak();
        MAIN_STATUS_TIMER.with(|timer| {
            timer.borrow().start(
                slint::TimerMode::SingleShot,
                Duration::from_secs(10),
                move || {
                    let current = MAIN_STATUS_GEN.with(|g| g.get());
                    if current != next_gen {
                        return;
                    }
                    if let Some(w) = weak.upgrade()
                        && !w.get_install_active()
                        && is_transient_status_kind(w.get_status_kind().as_str())
                    {
                        w.set_status_text(SharedString::new());
                    }
                },
            );
        });
    } else {
        MAIN_STATUS_TIMER.with(|timer| timer.borrow().stop());
    }
}

static ACTIVE_TASK_OP_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn next_task_op_id() -> u64 {
    crab_launcher::services::download::set_global_download_paused(false);
    TASK_PAUSED.store(false, std::sync::atomic::Ordering::SeqCst);
    ACTIVE_TASK_OP_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
}

fn with_task_progress<F: FnOnce(&TaskProgressWindow)>(f: F) {
    TASK_PROGRESS_WIN.with(|cell| {
        if let Some(weak) = cell.borrow().as_ref()
            && let Some(w) = weak.upgrade()
        {
            f(&w);
        }
    });
}

#[allow(dead_code)]
fn with_task_progress_op<F: FnOnce(&TaskProgressWindow)>(op_id: u64, f: F) {
    if ACTIVE_TASK_OP_ID.load(std::sync::atomic::Ordering::SeqCst) != op_id {
        return;
    }
    with_task_progress(f);
}

fn center_window_over(child: &slint::Window, parent: &slint::Window) {
    window_positioning::position_modal_over_parent_before_show(child, parent, 440.0, 260.0);
}

fn ensure_all_themes_loaded(svc: &Services) {
    let already_loaded = svc.state.lock().map(|g| g.themes_loaded).unwrap_or(false);
    if already_loaded {
        return;
    }
    let themes = discover_and_load_themes(&svc.paths.themes_dir());
    if let Ok(mut guard) = svc.state.lock() {
        guard.themes = themes;
        guard.themes_loaded = true;
    }
}

thread_local! {
    static UNSAVED_SETTINGS_DIALOG: std::cell::RefCell<Option<Rc<UnsavedSettingsWindow>>> =
        const { std::cell::RefCell::new(None) };
}

#[allow(dead_code)]
fn confirm_settings_close(
    parent: &slint::Window,
    discard: impl Fn() + 'static,
    save: impl Fn() + 'static,
) {
    let Ok(dialog) = UnsavedSettingsWindow::new() else {
        discard();
        return;
    };
    let dialog = Rc::new(dialog);
    window_sizes::remember(dialog.window(), "unsaved-settings");
    UNSAVED_SETTINGS_DIALOG.with(|cell| {
        *cell.borrow_mut() = Some(Rc::clone(&dialog));
    });
    let release_dialog = || {
        UNSAVED_SETTINGS_DIALOG.with(|cell| {
            if let Some(d) = cell.borrow_mut().take() {
                window_sizes::forget(d.window());
            }
        });
    };
    let weak = dialog.as_weak();
    dialog.on_cancel(move || {
        if let Some(w) = weak.upgrade() {
            window_sizes::hide(w.window());
        }
        release_dialog();
    });
    let weak = dialog.as_weak();
    dialog.on_discard(move || {
        if let Some(w) = weak.upgrade() {
            window_sizes::hide(w.window());
        }
        release_dialog();
        discard();
    });
    let weak = dialog.as_weak();
    dialog.on_save(move || {
        if let Some(w) = weak.upgrade() {
            window_sizes::hide(w.window());
        }
        release_dialog();
        save();
    });
    center_window_over(dialog.window(), parent);
    let _ = dialog.show();
}

// Slint evaluates conditionals during tree traversal. Flush the hidden tree
// after the originating callback returns so its handlers can unwind first.
fn discard_hidden_dialog_content(win: &(impl ComponentHandle + 'static)) {
    let weak = win.as_weak();
    let _ = weak.upgrade_in_event_loop(|win| {
        if !win.window().is_visible() {
            let window =
                slint::private_unstable_api::re_exports::WindowInner::from_pub(win.window());
            window.close_all_popups();
            window.ensure_tree_instantiated();
        }
    });
}

fn release_global_settings_transient_resources(win: &SettingsWindow) {
    win.set_content_mounted(false);
    discard_hidden_dialog_content(win);
    win.set_default_account_avatar(slint::Image::default());
    win.set_icon_packs(ModelRc::default());
    win.set_themes(ModelRc::default());
    win.set_accounts(ModelRc::default());
    win.set_java_runtimes(ModelRc::default());
    win.set_interface_font_options(ModelRc::default());
    win.set_language_options(ModelRc::default());
    win.set_java_provider_options(ModelRc::default());
    win.set_resolution_preset_options(ModelRc::default());
    win.set_memory_preset_options(ModelRc::default());
    win.set_theme_dropdown_options(ModelRc::default());
    win.set_icon_pack_dropdown_options(ModelRc::default());
    win.set_font_dropdown_options(ModelRc::default());
}

fn release_edit_instance_transient_resources(win: &EditInstanceWindow) {
    win.invoke_close_content_catalog();
    win.set_content_mounted(false);
    discard_hidden_dialog_content(win);
    win.set_mods_request(win.get_mods_request().wrapping_add(1));
    win.set_resources_request(win.get_resources_request().wrapping_add(1));
    win.set_mods_loading(false);
    win.set_mods_error(SharedString::new());
    win.set_texture_packs_loading(false);
    win.set_texture_packs_error(SharedString::new());
    win.set_shader_packs_loading(false);
    win.set_shader_packs_error(SharedString::new());
    EDIT_MOD_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
    EDIT_RESOURCE_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
    crab_launcher::core::resources::server_ping::clear_memory_cache();
    win.set_instance_icon(slint::Image::default());
    win.set_selected_mod_icon(slint::Image::default());
    win.set_selected_texture_pack_icon(slint::Image::default());
    win.set_selected_shader_pack_icon(slint::Image::default());
    win.set_account_override_icon(slint::Image::default());
    win.set_mods(ModelRc::default());
    win.set_texture_packs(ModelRc::default());
    win.set_shader_packs(ModelRc::default());
    win.set_worlds(ModelRc::default());
    win.set_servers(ModelRc::default());
    win.set_screenshots(ModelRc::default());
    win.set_session_logs(ModelRc::default());
    win.set_session_log_lines(ModelRc::default());
    win.set_notes_preview_blocks(ModelRc::default());
    win.set_components(ModelRc::default());
    win.set_available_mc_versions(ModelRc::default());
    win.set_modpack_version_options(ModelRc::default());
    win.set_modpack_changelog_blocks(ModelRc::default());
    win.set_account_override_options(ModelRc::default());
    win.set_accounts(ModelRc::default());
}

fn request_global_settings_close(win: &SettingsWindow) {
    if !win.get_has_unsaved_changes() {
        window_sizes::hide(win.window());
        release_global_settings_transient_resources(win);
        return;
    }
    win.invoke_ok_clicked();
}

fn request_instance_settings_close(win: &EditInstanceWindow) {
    if !win.get_has_unsaved_changes() {
        window_sizes::hide(win.window());
        release_edit_instance_transient_resources(win);
        return;
    }
    win.invoke_ok_clicked();
}

#[derive(Default)]
struct BroadcasterInner {
    icon_packs_dir: PathBuf,
    active_theme: Option<ResolvedTheme>,
    active_font: Option<InterfaceFont>,
    active_icon_pack_id: Option<String>,
    enable_ui_animations: bool,
    enable_blur_effects: bool,
    enable_glass_overlays: bool,
    enable_hover_outlines: bool,
    enable_hover_gradients: bool,
    enable_tooltips: bool,
    tooltips_rounded_corners: bool,
    show_context_menu_icons: bool,
    show_context_menu_shortcuts: bool,
    context_menu_rounded_corners: bool,
    label_rounded_corners: bool,
    enable_theme_wallpapers: bool,
    native_dialog_icons: Option<[Image; 4]>,
    wallpaper_opacity_pct: u32,
    setup: Option<Weak<FirstRunSetupWindow>>,
    unsaved_settings: Option<Weak<UnsavedSettingsWindow>>,
    main: Option<Weak<MainWindow>>,
    add: Option<Weak<AddInstanceWindow>>,
    settings: Option<Weak<SettingsWindow>>,
    ms_auth: Option<Weak<MicrosoftAuthWindow>>,
    ms_auth_progress: Option<Weak<MicrosoftAuthProgressWindow>>,
    skin_manager: Option<Weak<SkinManagerWindow>>,
    skin_downloader: Option<Weak<SkinDownloaderWindow>>,
    skin_manager_progress: Option<Weak<TaskProgressWindow>>,
    skin_manager_confirm: Option<Weak<ConfirmDialogWindow>>,
    skin_manager_local_skins_warning: Option<Weak<LocalSkinsWarningWindow>>,
    install_java: Option<Weak<InstallJavaWindow>>,
    install_loader: Option<Weak<InstallLoaderWindow>>,
    change_group: Option<Weak<ChangeGroupWindow>>,
    select_java: Option<Weak<SelectJavaWindow>>,
    edit: Option<Weak<EditInstanceWindow>>,
    console: Option<Weak<ConsoleWindow>>,
    launch_summary: Option<Weak<LaunchSummaryWindow>>,
    select_icon: Option<Weak<SelectIconWindow>>,
    task_progress: Option<Weak<TaskProgressWindow>>,
    download_mods: Option<Weak<DownloadModsWindow>>,
    change_version: Option<Weak<ChangeVersionWindow>>,
    remove_account: Option<Weak<RemoveAccountWindow>>,
    confirm_dialog: Option<Weak<ConfirmDialogWindow>>,
    text_input_dialog: Option<Weak<TextInputDialogWindow>>,
    server_dialog: Option<Weak<ServerDialogWindow>>,
    add_offline_account: Option<Weak<AddOfflineAccountWindow>>,
    copy_instance: Option<Weak<CopyInstanceWindow>>,
    news: Option<Weak<NewsWindow>>,
    export_instance: Option<Weak<ExportInstanceWindow>>,
    export_progress: Option<Weak<TaskProgressWindow>>,
    launcher_update: Option<Weak<LauncherUpdateWindow>>,
    launcher_update_check: Option<Weak<LauncherUpdateCheckWindow>>,
    launcher_update_progress: Option<Weak<TaskProgressWindow>>,
    about_launcher: Option<Weak<AboutLauncherWindow>>,
    review_mods: Option<Weak<ReviewModsWindow>>,
    check_updates: Option<Weak<CheckUpdatesWindow>>,
    verify_dependencies: Option<Weak<VerifyDependenciesWindow>>,
    rename_folder_confirm: Option<Weak<RenameFolderConfirmWindow>>,
    java_incompatible: Option<Weak<JavaIncompatibleWindow>>,
    insufficient_memory: Option<Weak<InsufficientMemoryWindow>>,
    manage_jvm_presets: Option<Weak<ManageJvmPresetsWindow>>,
    launch_offline: Option<Weak<LaunchOfflineWindow>>,
}

#[cfg(all(feature = "backend-qt", target_os = "linux"))]
fn load_modern_linux_dialog_icon(freedesktop_name: &str) -> Option<Image> {
    let mut base_dirs: Vec<PathBuf> = Vec::with_capacity(3);
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.trim().is_empty()
    {
        base_dirs.push(PathBuf::from(xdg).join("icons"));
    } else if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        base_dirs.push(PathBuf::from(home).join(".local/share/icons"));
    }
    base_dirs.push(PathBuf::from("/usr/local/share/icons"));
    base_dirs.push(PathBuf::from("/usr/share/icons"));

    const REL_DIRS: &[&str] = &[
        "breeze-dark/status/64",
        "breeze/status/64",
        "Papirus-Dark/64x64/status",
        "Papirus/64x64/status",
    ];
    let file_name = format!("{freedesktop_name}.svg");
    for base in &base_dirs {
        for rel in REL_DIRS {
            let candidate = base.join(rel).join(&file_name);
            if candidate.is_file()
                && let Ok(img) = Image::load_from_path(&candidate)
            {
                return Some(img);
            }
        }
    }
    None
}

thread_local! {
    static ACTIVE_THEMES: std::cell::RefCell<Option<ThemeBroadcaster>> =
        const { std::cell::RefCell::new(None) };
    static RESULT_DIALOG: std::cell::RefCell<Option<ConfirmDialogWindow>> =
        const { std::cell::RefCell::new(None) };
    static THEME_IMPORT_PREVIEW: std::cell::RefCell<Option<ThemeImportPreviewWindow>> =
        const { std::cell::RefCell::new(None) };
}

fn estimate_dialog_size(message: &str) -> (f32, f32) {
    let char_len = message.chars().count();
    let width: f32 = if char_len <= 90 {
        380.0
    } else if char_len <= 220 {
        430.0
    } else {
        480.0
    };
    let chars_per_line = ((width - 110.0) / 7.2).max(34.0) as usize;
    let wrapped_lines: usize = message
        .lines()
        .map(|l| l.chars().count().div_ceil(chars_per_line).max(1))
        .sum::<usize>()
        .max(1);
    let height = (96.0 + (wrapped_lines as f32) * 20.0).clamp(124.0, 420.0);
    (width, height)
}

fn show_result_dialog(owner: &slint::Window, title: &str, message: &str, variant: &str) {
    let Ok(dlg) = ConfirmDialogWindow::new() else {
        return;
    };
    ACTIVE_THEMES.with(|slot| {
        if let Some(themes) = slot.borrow().as_ref() {
            themes.apply_cached_to_theme(&dlg.global::<Theme>(), true);
        }
    });
    dlg.set_compact(true);
    dlg.set_window_title(SharedString::from(format!("{title} — CrabMC")));
    dlg.set_message(SharedString::from(message));
    dlg.set_confirm_label(localization::message("OK"));
    dlg.set_confirm_variant(SharedString::from(variant));
    dlg.set_confirm_icon(SharedString::new());
    dlg.set_show_cancel(false);

    let dismiss = |w: &Weak<ConfirmDialogWindow>| {
        if let Some(win) = w.upgrade() {
            window_sizes::hide(win.window());
        }
        RESULT_DIALOG.with(|slot| {
            slot.borrow_mut().take();
        });
    };
    {
        let w = dlg.as_weak();
        dlg.on_confirmed(move || dismiss(&w));
    }
    {
        let w = dlg.as_weak();
        dlg.on_cancelled(move || dismiss(&w));
    }
    {
        let w = dlg.as_weak();
        dlg.window().on_close_requested(move || {
            dismiss(&w);
            slint::CloseRequestResponse::KeepWindowShown
        });
    }

    let (modal_w, modal_h) = estimate_dialog_size(message);
    dlg.set_dialog_width(modal_w);
    dlg.set_dialog_height(modal_h);
    window_positioning::show_modal_over(dlg.window(), owner, modal_w, modal_h);
    RESULT_DIALOG.with(|slot| {
        *slot.borrow_mut() = Some(dlg);
    });
}

fn show_action_dialog(
    owner: &slint::Window,
    title: &str,
    message: &str,
    confirm_label: &str,
    variant: &str,
    on_confirm: impl FnOnce() + 'static,
) {
    let Ok(dlg) = ConfirmDialogWindow::new() else {
        return;
    };
    ACTIVE_THEMES.with(|slot| {
        if let Some(themes) = slot.borrow().as_ref() {
            themes.apply_cached_to_theme(&dlg.global::<Theme>(), true);
        }
    });
    dlg.set_compact(true);
    dlg.set_window_title(SharedString::from(format!("{title} — CrabMC")));
    dlg.set_message(SharedString::from(message));
    dlg.set_confirm_label(SharedString::from(confirm_label));
    dlg.set_confirm_variant(SharedString::from(variant));
    dlg.set_confirm_icon(SharedString::new());
    dlg.set_show_cancel(true);

    let on_confirm = Rc::new(std::cell::RefCell::new(Some(on_confirm)));
    let dismiss = |w: &Weak<ConfirmDialogWindow>| {
        if let Some(win) = w.upgrade() {
            window_sizes::hide(win.window());
        }
        RESULT_DIALOG.with(|slot| {
            slot.borrow_mut().take();
        });
    };
    {
        let w = dlg.as_weak();
        let cb = Rc::clone(&on_confirm);
        dlg.on_confirmed(move || {
            dismiss(&w);
            if let Some(f) = cb.borrow_mut().take() {
                f();
            }
        });
    }
    {
        let w = dlg.as_weak();
        dlg.on_cancelled(move || dismiss(&w));
    }
    {
        let w = dlg.as_weak();
        dlg.window().on_close_requested(move || {
            dismiss(&w);
            slint::CloseRequestResponse::KeepWindowShown
        });
    }

    let (modal_w, modal_h) = estimate_dialog_size(message);
    dlg.set_dialog_width(modal_w);
    dlg.set_dialog_height(modal_h);
    window_positioning::show_modal_over(dlg.window(), owner, modal_w, modal_h);
    RESULT_DIALOG.with(|slot| {
        *slot.borrow_mut() = Some(dlg);
    });
}

fn show_restart_required_dialog(owner: &slint::Window, title: &str, message: &str) {
    let Ok(dlg) = ConfirmDialogWindow::new() else {
        return;
    };
    ACTIVE_THEMES.with(|slot| {
        if let Some(themes) = slot.borrow().as_ref() {
            themes.apply_cached_to_theme(&dlg.global::<Theme>(), true);
        }
    });
    dlg.set_compact(true);
    dlg.set_window_title(SharedString::from(format!("{title} — CrabMC")));
    dlg.set_message(SharedString::from(message));
    dlg.set_confirm_label(SharedString::from("Restart"));
    dlg.set_cancel_label(SharedString::from("Later"));
    dlg.set_confirm_variant(SharedString::from("info"));
    dlg.set_confirm_icon(SharedString::new());
    dlg.set_show_cancel(true);

    let dismiss = |w: &Weak<ConfirmDialogWindow>| {
        if let Some(win) = w.upgrade() {
            window_sizes::hide(win.window());
        }
        RESULT_DIALOG.with(|slot| {
            slot.borrow_mut().take();
        });
    };
    {
        let w = dlg.as_weak();
        dlg.on_confirmed(move || {
            dismiss(&w);
            if let Ok(exe) = std::env::current_exe() {
                let args: Vec<_> = std::env::args_os().skip(1).collect();
                let _ = std::process::Command::new(exe)
                    .env_remove("QT_WAYLAND_DECORATION")
                    .args(args)
                    .spawn();
            }
            let _ = slint::quit_event_loop();
        });
    }
    {
        let w = dlg.as_weak();
        dlg.on_cancelled(move || dismiss(&w));
    }
    {
        let w = dlg.as_weak();
        dlg.window().on_close_requested(move || {
            dismiss(&w);
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
    window_positioning::show_modal_over(dlg.window(), owner, 380.0, 128.0);
    RESULT_DIALOG.with(|slot| {
        *slot.borrow_mut() = Some(dlg);
    });
}

fn notify_user(
    state: &Arc<Mutex<AppState>>,
    title: &str,
    body: &str,
    kind: crab_launcher::platform::notifications::NotificationKind,
) {
    let enabled = state
        .lock()
        .map(|g| g.config.general.enable_system_notifications)
        .unwrap_or(true);
    crab_launcher::platform::notifications::send_system_notification(enabled, title, body, kind);
}

fn load_native_qt_dialog_icons() -> Option<[Image; 4]> {
    #[cfg(feature = "backend-qt")]
    {
        use crab_launcher::platform::desktop_bridge::{StandardDialogIcon, standard_dialog_icon};
        let load = |kind: StandardDialogIcon, freedesktop_name: &str| -> Option<Image> {
            #[cfg(target_os = "linux")]
            if let Some(img) = load_modern_linux_dialog_icon(freedesktop_name) {
                return Some(img);
            }
            #[cfg(not(target_os = "linux"))]
            let _ = freedesktop_name;
            standard_dialog_icon(kind, 96)
        };
        let warn = load(StandardDialogIcon::Warning, "dialog-warning")?;
        let info = load(StandardDialogIcon::Information, "dialog-information")?;
        let crit = load(StandardDialogIcon::Critical, "dialog-error")?;
        let quest = load(StandardDialogIcon::Question, "dialog-question")?;
        Some([warn, info, crit, quest])
    }
    #[cfg(not(feature = "backend-qt"))]
    {
        None
    }
}

#[derive(Clone)]
struct ThemeBroadcaster {
    inner: Rc<std::cell::RefCell<BroadcasterInner>>,
}

impl ThemeBroadcaster {
    fn new(icon_packs_dir: PathBuf) -> Self {
        Self {
            inner: Rc::new(std::cell::RefCell::new(BroadcasterInner {
                icon_packs_dir,
                enable_ui_animations: true,
                enable_blur_effects: true,
                enable_glass_overlays: true,
                enable_hover_outlines: true,
                enable_hover_gradients: true,
                enable_tooltips: true,
                tooltips_rounded_corners: true,
                show_context_menu_icons: true,
                show_context_menu_shortcuts: true,
                context_menu_rounded_corners: true,
                label_rounded_corners: true,
                enable_theme_wallpapers: true,
                native_dialog_icons: load_native_qt_dialog_icons(),
                wallpaper_opacity_pct: 100,
                ..Default::default()
            })),
        }
    }

    fn set_main(&self, main: Weak<MainWindow>) {
        if crate::NATIVE_POPUPS.get() == Some(&true) {
            crab_launcher::platform::desktop_bridge::install_app_event_filters();
            if let Some(win) = main.upgrade() {
                crab_launcher::platform::desktop_bridge::register_window(win.window());
            }
        }
        self.inner.borrow_mut().main = Some(main);
    }

    fn set_setup(&self, setup: Weak<FirstRunSetupWindow>) {
        self.inner.borrow_mut().setup = Some(setup);
    }

    fn set_skin_manager(&self, win: Weak<SkinManagerWindow>) {
        self.inner.borrow_mut().skin_manager = Some(win);
    }

    fn set_skin_downloader(&self, win: Weak<SkinDownloaderWindow>) {
        self.inner.borrow_mut().skin_downloader = Some(win);
    }

    fn clear_skin_downloader(&self) {
        self.inner.borrow_mut().skin_downloader = None;
    }

    fn set_skin_manager_progress(&self, win: Weak<TaskProgressWindow>) {
        self.inner.borrow_mut().skin_manager_progress = Some(win);
    }

    fn set_skin_manager_confirm(&self, win: Weak<ConfirmDialogWindow>) {
        self.inner.borrow_mut().skin_manager_confirm = Some(win);
    }

    fn set_skin_manager_local_skins_warning(&self, win: Weak<LocalSkinsWarningWindow>) {
        self.inner.borrow_mut().skin_manager_local_skins_warning = Some(win);
    }

    fn set_news(&self, win: Weak<NewsWindow>) {
        self.inner.borrow_mut().news = Some(win);
    }

    fn apply_cached_to_theme(&self, global: &Theme, apply_wallpaper_opacity: bool) {
        let inner = self.inner.borrow();
        if let Some(ref theme) = inner.active_theme {
            apply_theme_to_global(global, theme);
        }
        if let Some(font) = inner.active_font {
            global.set_font_family(SharedString::from(font.family()));
            global.set_font_weight(font.weight());
        }
        if let Some(ref pack_id) = inner.active_icon_pack_id {
            icon_pack_ui::apply_icon_pack_to_global(global, pack_id, &inner.icon_packs_dir);
        }
        global.set_enable_ui_animations(inner.enable_ui_animations);
        global.set_enable_blur_effects(inner.enable_blur_effects);
        global.set_enable_glass_overlays(inner.enable_glass_overlays);
        global.set_enable_hover_outlines(inner.enable_hover_outlines);
        global.set_enable_hover_gradients(inner.enable_hover_gradients);
        global.set_enable_tooltips(inner.enable_tooltips);
        global.set_tooltips_rounded_corners(inner.tooltips_rounded_corners);
        global.set_context_menu_show_icons(inner.show_context_menu_icons);
        global.set_context_menu_show_shortcuts(inner.show_context_menu_shortcuts);
        global.set_context_menu_rounded_corners(inner.context_menu_rounded_corners);
        global.set_label_rounded_corners(inner.label_rounded_corners);
        global.set_enable_theme_wallpapers(inner.enable_theme_wallpapers);
        if let Some([warn, info, crit, quest]) = &inner.native_dialog_icons {
            global.set_has_native_dialog_icons(true);
            global.set_dialog_icon_warning(warn.clone());
            global.set_dialog_icon_info(info.clone());
            global.set_dialog_icon_critical(crit.clone());
            global.set_dialog_icon_question(quest.clone());
        } else {
            global.set_has_native_dialog_icons(false);
        }
        if apply_wallpaper_opacity {
            global.set_wallpaper_opacity((inner.wallpaper_opacity_pct.min(100) as f32) / 100.0);
        }
    }

    fn apply(&self, theme: &ResolvedTheme) {
        if CUSTOM_DECORATIONS.get() == Some(&true) {
            let rgb = |c: RgbaColor| u32::from_be_bytes([255, c.r, c.g, c.b]);
            crab_launcher::platform::desktop_bridge::apply_decorations(
                rgb(theme.bg_secondary),
                rgb(theme.text_primary),
            );
        }
        self.inner.borrow_mut().active_theme = Some(theme.clone());
        self.for_each_theme(|global| apply_theme_to_global(global, theme));
        #[cfg(all(target_os = "windows", feature = "backend-qt"))]
        if crate::NATIVE_POPUPS.get() == Some(&true) {
            let background = theme.bg_primary;
            let luminance = 2126 * u32::from(background.r)
                + 7152 * u32::from(background.g)
                + 722 * u32::from(background.b);
            crab_launcher::platform::desktop_bridge::set_dark_title_bars(luminance < 128 * 10_000);
        }
    }

    fn apply_font(&self, font: InterfaceFont) {
        self.inner.borrow_mut().active_font = Some(font);
        let family = SharedString::from(font.family());
        let weight = font.weight();
        self.for_each_theme(|global| {
            global.set_font_family(family.clone());
            global.set_font_weight(weight);
        });
    }

    fn apply_custom_font_family(&self, family: &str, weight: i32) {
        let fam = SharedString::from(family);
        self.for_each_theme(|global| {
            global.set_font_family(fam.clone());
            global.set_font_weight(weight);
        });
    }

    // Cada janela Slint mantém sua própria instância do global Theme.
    fn for_each_theme(&self, apply: impl Fn(&Theme)) {
        let inner = self.inner.borrow();
        macro_rules! apply_to_windows {
            ($($window:ident),+ $(,)?) => {
                $(if let Some(window) = inner.$window.as_ref().and_then(|w| w.upgrade()) {
                    apply(&window.global::<Theme>());
                })+
            };
        }
        apply_to_windows!(
            setup,
            unsaved_settings,
            main,
            add,
            settings,
            ms_auth,
            ms_auth_progress,
            skin_manager,
            skin_downloader,
            skin_manager_progress,
            skin_manager_confirm,
            skin_manager_local_skins_warning,
            install_java,
            install_loader,
            change_group,
            select_java,
            edit,
            console,
            launch_summary,
            select_icon,
            task_progress,
            download_mods,
            change_version,
            remove_account,
            confirm_dialog,
            text_input_dialog,
            server_dialog,
            add_offline_account,
            copy_instance,
            news,
            export_instance,
            export_progress,
            launcher_update,
            launcher_update_check,
            launcher_update_progress,
            about_launcher,
            review_mods,
            check_updates,
            verify_dependencies,
            rename_folder_confirm,
            java_incompatible,
            insufficient_memory,
            manage_jvm_presets,
            launch_offline,
        );
    }

    /// Aplica o Icon Pack ativo a TODAS as janelas Slint registradas imediatamente.
    fn apply_icon_pack(&self, pack_id: &str) {
        self.inner.borrow_mut().active_icon_pack_id = Some(pack_id.to_string());
        let dir = self.inner.borrow().icon_packs_dir.clone();
        self.for_each_theme(|global| {
            icon_pack_ui::apply_icon_pack_to_global(global, pack_id, &dir)
        });
    }

    /// Aplica imediatamente preferências granulares de efeitos visuais e opacidade do wallpaper.
    #[allow(clippy::too_many_arguments)]
    fn apply_visual_effects(
        &self,
        enable_ui_animations: bool,
        enable_blur_effects: bool,
        enable_glass_overlays: bool,
        enable_hover_outlines: bool,
        enable_hover_gradients: bool,
        enable_theme_wallpapers: bool,
        wallpaper_opacity_pct: u32,
    ) {
        {
            let mut inner = self.inner.borrow_mut();
            inner.enable_ui_animations = enable_ui_animations;
            inner.enable_blur_effects = enable_blur_effects;
            inner.enable_glass_overlays = enable_glass_overlays;
            inner.enable_hover_outlines = enable_hover_outlines;
            inner.enable_hover_gradients = enable_hover_gradients;
            inner.enable_theme_wallpapers = enable_theme_wallpapers;
            inner.wallpaper_opacity_pct = wallpaper_opacity_pct;
        }
        let opacity = (wallpaper_opacity_pct.min(100) as f32) / 100.0;
        self.for_each_theme(|t| {
            t.set_enable_ui_animations(enable_ui_animations);
            t.set_enable_blur_effects(enable_blur_effects);
            t.set_enable_glass_overlays(enable_glass_overlays);
            t.set_enable_hover_outlines(enable_hover_outlines);
            t.set_enable_hover_gradients(enable_hover_gradients);
            t.set_enable_theme_wallpapers(enable_theme_wallpapers);
            t.set_wallpaper_opacity(opacity);
        });
    }

    fn apply_tooltips_prefs(&self, enabled: bool, rounded: bool) {
        {
            let mut inner = self.inner.borrow_mut();
            inner.enable_tooltips = enabled;
            inner.tooltips_rounded_corners = rounded;
        }
        self.for_each_theme(|t| {
            t.set_enable_tooltips(enabled);
            t.set_tooltips_rounded_corners(rounded);
        });
    }

    fn apply_context_menu_prefs(&self, show_icons: bool, show_shortcuts: bool, rounded: bool) {
        {
            let mut inner = self.inner.borrow_mut();
            inner.show_context_menu_icons = show_icons;
            inner.show_context_menu_shortcuts = show_shortcuts;
            inner.context_menu_rounded_corners = rounded;
        }
        self.for_each_theme(|t| {
            t.set_context_menu_show_icons(show_icons);
            t.set_context_menu_show_shortcuts(show_shortcuts);
            t.set_context_menu_rounded_corners(rounded);
        });
    }

    fn apply_label_rounded_corners(&self, rounded: bool) {
        self.inner.borrow_mut().label_rounded_corners = rounded;
        self.for_each_theme(|t| {
            t.set_label_rounded_corners(rounded);
        });
    }
}

#[derive(Clone)]
struct Services {
    rt: Handle,
    paths: AppPaths,
    http_client: Client,
    instance_manager: InstanceManager,
    group_manager: GroupManager,
    manifest_service: ManifestService,
    download_manager: DownloadManager,
    installer: InstanceInstaller,
    account_manager: AccountManager,
    settings_window: Arc<Mutex<Weak<SettingsWindow>>>,
    process_manager: ProcessManager,
    state: Arc<Mutex<AppState>>,
}

impl Services {
    fn settings_window(&self) -> Weak<SettingsWindow> {
        self.settings_window
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    fn set_settings_window(&self, weak: Weak<SettingsWindow>) {
        if let Ok(mut g) = self.settings_window.lock() {
            *g = weak;
        }
    }
}

struct DialogSession<T: ComponentHandle>(T);

// Take the old owner immediately, but unwind the native callback before
// dropping its component. A reopen cannot be mistaken for the old session.
fn dispose_owned<T: ComponentHandle + 'static>(owner: &mut Option<T>, event: &'static str) {
    if let Some(window) = owner.as_ref()
        && window_sizes::hide_for_disposal(window.window())
        && let Some(window) = owner.take()
    {
        let session = DialogSession(window);
        let _ = slint::spawn_local(async move {
            let weak = session.0.as_weak();
            drop(session);
            if weak.upgrade().is_none() {
                crate::startup_diagnostics::log_memory_snapshot(event);
            } else {
                tracing::warn!(event, "Closed dialog still has a strong owner");
            }
        });
    }
}

impl<T: ComponentHandle> Drop for DialogSession<T> {
    fn drop(&mut self) {
        if self.0.window().is_visible() {
            let _ = self.0.hide();
        }
        window_sizes::forget(self.0.window());
    }
}

type DialogSlot<T> = Rc<std::cell::RefCell<Option<DialogSession<T>>>>;
type WeakDialogSlot<T> = std::rc::Weak<std::cell::RefCell<Option<DialogSession<T>>>>;
type AddInstanceSlot = DialogSlot<AddInstanceWindow>;
type ContentCatalogSlot = DialogSlot<DownloadModsWindow>;
type SelectIconWindowFactory = Rc<dyn Fn() -> Option<Rc<SelectIconWindow>>>;

thread_local! {
    static BENCH_TIMER: std::cell::RefCell<Option<Rc<slint::Timer>>> = const { std::cell::RefCell::new(None) };
    static CONSOLE: DialogSlot<ConsoleWindow> = DialogSlot::default();
    static ADD_INSTANCE: AddInstanceSlot = AddInstanceSlot::default();
}

#[allow(dead_code)]
struct SecondaryWindowSet {
    settings: Rc<SettingsWindow>,
    setup: DialogSlot<FirstRunSetupWindow>,
    ms_auth: Rc<MicrosoftAuthWindow>,
    ms_auth_progress: Rc<MicrosoftAuthProgressWindow>,
    install_java: Rc<InstallJavaWindow>,
    install_loader: Rc<InstallLoaderWindow>,
    change_group: Rc<ChangeGroupWindow>,
    select_java: Rc<SelectJavaWindow>,
    edit: Rc<EditInstanceWindow>,
    launch_summary: Rc<LaunchSummaryWindow>,
    select_icon: Rc<SelectIconWindow>,
    task_progress: Rc<TaskProgressWindow>,
    download_mods: ContentCatalogSlot,
    change_version: Rc<ChangeVersionWindow>,
    remove_account: Rc<RemoveAccountWindow>,
    add_offline_account: Rc<AddOfflineAccountWindow>,
    review_mods: Rc<ReviewModsWindow>,
    rename_folder_confirm: Rc<RenameFolderConfirmWindow>,
    java_incompatible: Rc<JavaIncompatibleWindow>,
    insufficient_memory: Rc<InsufficientMemoryWindow>,
    manage_jvm_presets: Rc<ManageJvmPresetsWindow>,
    launch_offline: Rc<LaunchOfflineWindow>,
    check_updates: Rc<CheckUpdatesWindow>,
    verify_dependencies: Rc<VerifyDependenciesWindow>,
}

impl SecondaryWindowSet {
    fn has_any_visible_window(&self) -> bool {
        let windows: [&slint::Window; 22] = [
            self.settings.window(),
            self.ms_auth.window(),
            self.ms_auth_progress.window(),
            self.install_java.window(),
            self.install_loader.window(),
            self.change_group.window(),
            self.select_java.window(),
            self.edit.window(),
            self.launch_summary.window(),
            self.select_icon.window(),
            self.task_progress.window(),
            self.change_version.window(),
            self.remove_account.window(),
            self.add_offline_account.window(),
            self.review_mods.window(),
            self.rename_folder_confirm.window(),
            self.java_incompatible.window(),
            self.insufficient_memory.window(),
            self.manage_jvm_presets.window(),
            self.launch_offline.window(),
            self.check_updates.window(),
            self.verify_dependencies.window(),
        ];
        windows.into_iter().any(slint::Window::is_visible)
            || self
                .download_mods
                .borrow()
                .as_ref()
                .is_some_and(|session| session.0.window().is_visible())
            || self
                .setup
                .borrow()
                .as_ref()
                .is_some_and(|w| w.0.window().is_visible())
    }
}

impl Drop for SecondaryWindowSet {
    fn drop(&mut self) {
        self.edit.invoke_close_content_catalog();
        self.download_mods.borrow_mut().take();
        let windows: [&slint::Window; 22] = [
            self.settings.window(),
            self.ms_auth.window(),
            self.ms_auth_progress.window(),
            self.install_java.window(),
            self.install_loader.window(),
            self.change_group.window(),
            self.select_java.window(),
            self.edit.window(),
            self.launch_summary.window(),
            self.select_icon.window(),
            self.task_progress.window(),
            self.change_version.window(),
            self.remove_account.window(),
            self.add_offline_account.window(),
            self.review_mods.window(),
            self.rename_folder_confirm.window(),
            self.java_incompatible.window(),
            self.insufficient_memory.window(),
            self.manage_jvm_presets.window(),
            self.launch_offline.window(),
            self.check_updates.window(),
            self.verify_dependencies.window(),
        ];
        for win in windows {
            window_sizes::forget(win);
            let _ = win.hide();
        }
        self.setup.borrow_mut().take();
        TASK_PROGRESS_WIN.with(|c| *c.borrow_mut() = None);
        REVIEW_MODS_WIN.with(|c| *c.borrow_mut() = None);
        JAVA_INCOMPAT_WIN.with(|c| *c.borrow_mut() = None);
        INSUFFICIENT_MEM_WIN.with(|c| *c.borrow_mut() = None);
        MANAGE_JVM_PRESETS_WIN.with(|c| *c.borrow_mut() = None);
        LAUNCH_OFFLINE_WIN.with(|c| *c.borrow_mut() = None);
        RENAME_FOLDER_WIN.with(|c| *c.borrow_mut() = None);
        SETUP_WIN.with(|c| *c.borrow_mut() = None);
        EDIT_MOD_CACHE.with(|c| *c.borrow_mut() = None);
        EDIT_RESOURCE_CACHE.with(|c| *c.borrow_mut() = None);
    }
}

fn init_secondary_windows(
    main_window: &Rc<MainWindow>,
    existing_setup: Option<Rc<FirstRunSetupWindow>>,
    theme_broadcaster: &ThemeBroadcaster,
    services: &Services,
    started_at: Instant,
) -> SecondaryWindowSet {
    use crate::startup_diagnostics::stage;
    let _initialization = stage("ui.secondary_windows").entered();
    let components = stage("ui.create_slint_components").entered();
    let t_init = Instant::now();
    let settings_window = Rc::new(SettingsWindow::new().expect("Failed to create SettingsWindow"));
    services.set_settings_window(settings_window.as_weak());

    let setup_window = existing_setup;

    let ms_auth_window =
        Rc::new(MicrosoftAuthWindow::new().expect("Failed to create MicrosoftAuthWindow"));
    let ms_auth_progress = Rc::new(
        MicrosoftAuthProgressWindow::new().expect("Failed to create MicrosoftAuthProgressWindow"),
    );
    let install_java_window =
        Rc::new(InstallJavaWindow::new().expect("Failed to create InstallJavaWindow"));
    let install_loader_window =
        Rc::new(InstallLoaderWindow::new().expect("Failed to create InstallLoaderWindow"));
    let change_group_window =
        Rc::new(ChangeGroupWindow::new().expect("Failed to create ChangeGroupWindow"));
    let select_java_window =
        Rc::new(SelectJavaWindow::new().expect("Failed to create SelectJavaWindow"));
    let edit_window =
        Rc::new(EditInstanceWindow::new().expect("Failed to create EditInstanceWindow"));
    let launch_summary_window =
        Rc::new(LaunchSummaryWindow::new().expect("Failed to create LaunchSummaryWindow"));
    let select_icon_window =
        Rc::new(SelectIconWindow::new().expect("Failed to create SelectIconWindow"));
    let task_progress_window =
        Rc::new(TaskProgressWindow::new().expect("Failed to create TaskProgressWindow"));
    let content_catalog = ContentCatalogSlot::default();
    let change_version_window =
        Rc::new(ChangeVersionWindow::new().expect("Failed to create ChangeVersionWindow"));
    let remove_account_window =
        Rc::new(RemoveAccountWindow::new().expect("Failed to create RemoveAccountWindow"));
    let add_offline_account_window =
        Rc::new(AddOfflineAccountWindow::new().expect("Failed to create AddOfflineAccountWindow"));
    let review_mods_window =
        Rc::new(ReviewModsWindow::new().expect("Failed to create ReviewModsWindow"));
    let rename_folder_confirm_window = Rc::new(
        RenameFolderConfirmWindow::new().expect("Failed to create RenameFolderConfirmWindow"),
    );
    let java_incompatible_window =
        Rc::new(JavaIncompatibleWindow::new().expect("Failed to create JavaIncompatibleWindow"));
    let insufficient_memory_window = Rc::new(
        InsufficientMemoryWindow::new().expect("Failed to create InsufficientMemoryWindow"),
    );
    let manage_jvm_presets_window =
        Rc::new(ManageJvmPresetsWindow::new().expect("Failed to create ManageJvmPresetsWindow"));
    let launch_offline_window =
        Rc::new(LaunchOfflineWindow::new().expect("Failed to create LaunchOfflineWindow"));
    JAVA_INCOMPAT_WIN.with(|c| *c.borrow_mut() = Some(java_incompatible_window.as_weak()));
    INSUFFICIENT_MEM_WIN.with(|c| *c.borrow_mut() = Some(insufficient_memory_window.as_weak()));
    MANAGE_JVM_PRESETS_WIN.with(|c| *c.borrow_mut() = Some(manage_jvm_presets_window.as_weak()));
    LAUNCH_OFFLINE_WIN.with(|c| *c.borrow_mut() = Some(launch_offline_window.as_weak()));
    RENAME_FOLDER_WIN.with(|c| *c.borrow_mut() = Some(rename_folder_confirm_window.as_weak()));
    let check_updates_window =
        Rc::new(CheckUpdatesWindow::new().expect("Failed to create CheckUpdatesWindow"));
    let verify_dependencies_window = Rc::new(
        VerifyDependenciesWindow::new().expect("Failed to create VerifyDependenciesWindow"),
    );

    drop(components);
    let sizing = stage("ui.register_window_sizes_and_callbacks").entered();
    for (window, key) in [
        (edit_window.window(), "edit-instance"),
        (install_java_window.window(), "install-java"),
        (install_loader_window.window(), "install-loader"),
        (select_java_window.window(), "select-java"),
        (select_icon_window.window(), "select-icon"),
        (change_group_window.window(), "change-group"),
        (ms_auth_window.window(), "microsoft-login"),
        (ms_auth_progress.window(), "microsoft-auth-progress"),
        (launch_offline_window.window(), "launch-offline"),
        (task_progress_window.window(), "task-progress"),
        (change_version_window.window(), "change-version"),
        (review_mods_window.window(), "review-mods"),
        (check_updates_window.window(), "check-updates"),
        (verify_dependencies_window.window(), "verify-dependencies"),
        (remove_account_window.window(), "remove-account"),
        (add_offline_account_window.window(), "add-offline-account"),
        (rename_folder_confirm_window.window(), "rename-folder"),
        (java_incompatible_window.window(), "java-incompatible"),
        (insufficient_memory_window.window(), "insufficient-memory"),
        (manage_jvm_presets_window.window(), "manage-jvm-presets"),
    ] {
        let _window = stage(key).entered();
        window_sizes::remember(window, key);
    }
    window_sizes::remember(launch_summary_window.window(), "launch-summary");
    window_sizes::remember(settings_window.window(), "settings");

    let weak = settings_window.as_weak();
    settings_window.on_escape_requested(move || {
        let Some(window) = weak.upgrade() else {
            return false;
        };
        if window.global::<DropdownState>().get_open() {
            return false;
        }
        window_sizes::hide(window.window());
        release_global_settings_transient_resources(&window);
        true
    });
    let weak = edit_window.as_weak();
    edit_window.on_escape_requested(move || {
        let Some(window) = weak.upgrade() else {
            return false;
        };
        if window.global::<DropdownState>().get_open() {
            return false;
        }
        window_sizes::hide(window.window());
        release_edit_instance_transient_resources(&window);
        true
    });

    {
        let tp_weak = task_progress_window.as_weak();
        TASK_PROGRESS_WIN.with(|cell| {
            *cell.borrow_mut() = Some(tp_weak.clone());
        });
        task_progress_window.on_hide_clicked(move || {
            if let Some(w) = tp_weak.upgrade() {
                window_sizes::hide(w.window());
            }
        });
    }
    {
        let tp_weak = task_progress_window.as_weak();
        task_progress_window.on_pause_clicked(move || {
            TASK_PAUSED.store(true, std::sync::atomic::Ordering::SeqCst);
            crab_launcher::services::download::set_global_download_paused(true);
            if let Some(w) = tp_weak.upgrade() {
                w.set_is_paused(true);
                w.set_task_state("Paused".into());
                let items = w.get_download_items();
                for i in 0..items.row_count() {
                    if let Some(mut row) = items.row_data(i) {
                        let st = row.status.as_str();
                        if st != "Queued"
                            && st != "Done"
                            && st != "Cached"
                            && st != "Failed"
                            && st != "Cancelled"
                        {
                            row.status = SharedString::from("Paused");
                            items.set_row_data(i, row);
                        }
                    }
                }
            }
        });
    }
    {
        let tp_weak = task_progress_window.as_weak();
        task_progress_window.on_resume_clicked(move || {
            TASK_PAUSED.store(false, std::sync::atomic::Ordering::SeqCst);
            crab_launcher::services::download::set_global_download_paused(false);
            if let Some(w) = tp_weak.upgrade() {
                w.set_is_paused(false);
                w.set_task_state(SharedString::from("Running"));
                let items = w.get_download_items();
                for i in 0..items.row_count() {
                    if let Some(mut row) = items.row_data(i)
                        && row.status.as_str() == "Paused"
                    {
                        row.status = if row.progress > 0.0 {
                            SharedString::from(format!("{:.0}%", row.progress * 100.0))
                        } else {
                            SharedString::from("Running")
                        };
                        items.set_row_data(i, row);
                    }
                }
            }
        });
    }
    {
        let tp_weak = task_progress_window.as_weak();
        let svc = services.clone();
        task_progress_window.on_abort_confirmed(move || {
            TASK_PAUSED.store(false, std::sync::atomic::Ordering::SeqCst);
            crab_launcher::services::download::set_global_download_paused(false);
            if let Ok(mut g) = svc.state.lock() {
                if let Some(token) = g.active_install_cancel.take() {
                    token.cancel();
                }
                for (_, token) in g.active_installs.drain() {
                    token.cancel();
                }
            }
            if let Some(w) = tp_weak.upgrade() {
                w.set_is_paused(false);
                w.set_is_cancelling(true);
                w.set_task_state("Cancelling...".into());
            }
        });
    }

    {
        let weak = settings_window.as_weak();
        settings_window.window().on_close_requested(move || {
            if let Some(win) = weak.upgrade() {
                request_global_settings_close(&win);
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
        let weak = edit_window.as_weak();
        edit_window.window().on_close_requested(move || {
            if let Some(win) = weak.upgrade() {
                request_instance_settings_close(&win);
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
    // Registra todas as janelas secundárias no ThemeBroadcaster e sincroniza o tema/fonte/ícones ativos.
    {
        let mut inner = theme_broadcaster.inner.borrow_mut();
        inner.setup = setup_window.as_ref().map(|w| w.as_weak());
        inner.unsaved_settings = None;
        inner.settings = Some(settings_window.as_weak());
        inner.ms_auth = Some(ms_auth_window.as_weak());
        inner.ms_auth_progress = Some(ms_auth_progress.as_weak());
        inner.install_java = Some(install_java_window.as_weak());
        inner.install_loader = Some(install_loader_window.as_weak());
        inner.change_group = Some(change_group_window.as_weak());
        inner.select_java = Some(select_java_window.as_weak());
        inner.edit = Some(edit_window.as_weak());
        inner.launch_summary = Some(launch_summary_window.as_weak());
        inner.select_icon = Some(select_icon_window.as_weak());
        inner.task_progress = Some(task_progress_window.as_weak());
        inner.download_mods = None;
        inner.change_version = Some(change_version_window.as_weak());
        inner.remove_account = Some(remove_account_window.as_weak());
        inner.add_offline_account = Some(add_offline_account_window.as_weak());
        inner.review_mods = Some(review_mods_window.as_weak());
        inner.check_updates = Some(check_updates_window.as_weak());
        inner.verify_dependencies = Some(verify_dependencies_window.as_weak());
        inner.rename_folder_confirm = Some(rename_folder_confirm_window.as_weak());
        inner.java_incompatible = Some(java_incompatible_window.as_weak());
        inner.insufficient_memory = Some(insufficient_memory_window.as_weak());
        inner.manage_jvm_presets = Some(manage_jvm_presets_window.as_weak());
        inner.launch_offline = Some(launch_offline_window.as_weak());
    }

    drop(sizing);
    let appearance = stage("ui.apply_secondary_themes_fonts_icons").entered();
    theme_broadcaster.apply_cached_to_theme(&settings_window.global::<Theme>(), true);
    if let Some(setup_window) = &setup_window {
        theme_broadcaster.apply_cached_to_theme(&setup_window.global::<Theme>(), true);
    }
    theme_broadcaster.apply_cached_to_theme(&ms_auth_window.global::<Theme>(), true);
    theme_broadcaster.apply_cached_to_theme(&ms_auth_progress.global::<Theme>(), true);
    for apply_target in [
        &install_java_window.global::<Theme>(),
        &install_loader_window.global::<Theme>(),
        &change_group_window.global::<Theme>(),
        &select_java_window.global::<Theme>(),
        &edit_window.global::<Theme>(),
        &launch_summary_window.global::<Theme>(),
        &select_icon_window.global::<Theme>(),
        &task_progress_window.global::<Theme>(),
        &change_version_window.global::<Theme>(),
        &remove_account_window.global::<Theme>(),
        &add_offline_account_window.global::<Theme>(),
        &review_mods_window.global::<Theme>(),
        &check_updates_window.global::<Theme>(),
        &verify_dependencies_window.global::<Theme>(),
        &rename_folder_confirm_window.global::<Theme>(),
        &java_incompatible_window.global::<Theme>(),
        &insufficient_memory_window.global::<Theme>(),
        &manage_jvm_presets_window.global::<Theme>(),
        &launch_offline_window.global::<Theme>(),
    ] {
        theme_broadcaster.apply_cached_to_theme(apply_target, false);
    }
    drop(appearance);

    settings_window.set_app_version(display_version().into());
    settings_window.set_data_dir_display(SharedString::from(
        services.paths.data_dir.to_string_lossy().as_ref(),
    ));
    settings_window.set_config_dir_display(SharedString::from(
        services.paths.config_dir.to_string_lossy().as_ref(),
    ));
    settings_window.set_cache_dir_display(SharedString::from(
        services.paths.cache_dir.to_string_lossy().as_ref(),
    ));
    if !services.account_manager.is_token_store_persistent() {
        settings_window.set_accounts_error_message(localization::message(
            "Microsoft accounts require a supported system credential vault.",
        ));
    }

    let _callbacks = stage("ui.connect_application_callbacks").entered();
    wire_main_callbacks(
        main_window,
        &settings_window,
        &edit_window,
        &change_group_window,
        &launch_summary_window,
        &select_icon_window,
        services,
    );
    accounts::skin_manager_ui::wire_settings(&settings_window);
    wire_settings_callbacks(
        main_window,
        &settings_window,
        &install_java_window,
        &select_java_window,
        theme_broadcaster,
        services,
    );
    services_settings_ui::wire(&settings_window, services);
    tools_settings_ui::wire_tools_settings_callbacks(
        &settings_window,
        main_window,
        &edit_window,
        services,
    );
    proxy_settings_ui::wire_proxy_settings_callbacks(&settings_window, services);
    notes_ui::wire_notes_callbacks(&edit_window, services);
    {
        let sw = settings_window.as_weak();
        settings_window.on_copy_feedback_clicked(move |msg| {
            let _ = copy_text_to_clipboard(msg.as_str());
            if let Some(win) = sw.upgrade() {
                win.set_error_message(SharedString::new());
                win.set_status_message(localization::message("Error message copied."));
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        edit_window.on_copy_feedback_clicked(move |msg| {
            let _ = copy_text_to_clipboard(msg.as_str());
            if let Some(win) = ew.upgrade() {
                win.set_error_message(SharedString::new());
                win.set_status_message(localization::message("Error message copied."));
            }
        });
    }
    if let Ok(g) = services.state.lock() {
        tools_settings_ui::populate_tools_ui(&settings_window, &g.config.tools);
        proxy_settings_ui::populate_proxy_ui(&settings_window, &g.config.proxy);
        tools_settings_ui::sync_tools_availability(
            Some(main_window),
            Some(&edit_window),
            &g.config.tools,
        );
    }
    wire_install_java_callbacks(&settings_window, &install_java_window, services);
    wire_microsoft_auth_callbacks(
        main_window,
        &settings_window,
        &ms_auth_window,
        &ms_auth_progress,
        services,
    );
    wire_edit_instance_callbacks(
        main_window,
        &edit_window,
        &settings_window,
        &install_java_window,
        &install_loader_window,
        &change_group_window,
        &select_java_window,
        services,
    );
    wire_select_java_callbacks(
        main_window,
        &settings_window,
        &edit_window,
        &select_java_window,
        services,
    );
    let pre_wizard_config: Rc<std::cell::RefCell<Option<LauncherConfig>>> =
        Rc::new(std::cell::RefCell::new(None));
    let setup_slot = DialogSlot::<FirstRunSetupWindow>::default();
    if let Some(setup_window) = &setup_window {
        *setup_slot.borrow_mut() = Some(DialogSession(setup_window.clone_strong()));
        setup_ui::wire_setup_callbacks(
            &setup_slot,
            main_window,
            setup_window,
            &settings_window,
            &install_java_window,
            &add_offline_account_window,
            theme_broadcaster,
            services,
            Rc::clone(&pre_wizard_config),
        );
    }
    setup_ui::wire_run_setup_again(
        main_window,
        Rc::clone(&setup_slot),
        &settings_window,
        &install_java_window,
        &add_offline_account_window,
        theme_broadcaster,
        services,
        pre_wizard_config,
    );

    // Instance Renaming — janela de confirmação "Ask what to do" (Rename Folder / Keep Folder / Cancel)
    {
        let mw = main_window.as_weak();
        let rfcw = rename_folder_confirm_window.as_weak();
        let svc = services.clone();
        let do_rename = move |id: SharedString, new_name: SharedString, rename_folder: bool| {
            let id_str = id.to_string();
            let name_str = new_name.to_string();
            let mw = mw.clone();
            let rfcw = rfcw.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                match svc
                    .instance_manager
                    .rename_instance_with_folder(&id_str, &name_str, rename_folder)
                    .await
                {
                    Ok(updated) => {
                        if let Ok(mut g) = svc.state.lock()
                            && let Some(item) = g.instances.iter_mut().find(|i| i.id == id_str)
                        {
                            *item = updated;
                        }
                        let state = svc.state.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = rfcw.upgrade() {
                                window_sizes::hide(w.window());
                            }
                            if let Some(main) = mw.upgrade() {
                                refresh_main_ui(&main, &state, Some(&id_str));
                            }
                        });
                    }
                    Err(err) => {
                        let msg = format!("Rename failed: {err}");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = rfcw.upgrade() {
                                window_sizes::hide(w.window());
                            }
                            if let Some(main) = mw.upgrade() {
                                apply_main_status(&main, msg);
                            }
                        });
                    }
                }
            });
        };
        let do_rename_yes = do_rename.clone();
        rename_folder_confirm_window.on_rename_folder_clicked(move |id, new_name| {
            do_rename_yes(id, new_name, true);
        });
        rename_folder_confirm_window.on_keep_folder_clicked(move |id, new_name| {
            do_rename(id, new_name, false);
        });
        let rfcw_c = rename_folder_confirm_window.as_weak();
        rename_folder_confirm_window.on_cancel_clicked(move || {
            if let Some(w) = rfcw_c.upgrade() {
                window_sizes::hide(w.window());
            }
        });
    }

    // Java Compatibility Check — janela independente de aviso de incompatibilidade
    {
        let jiw = java_incompatible_window.as_weak();
        let sjw = select_java_window.as_weak();
        let svc = services.clone();
        java_incompatible_window.on_select_compatible_java_clicked(move |inst_id| {
            if let Some(sj) = sjw.upgrade() {
                sj.set_error_message(SharedString::new());
                sj.set_search_query(SharedString::new());
                sj.set_selected_path(SharedString::new());
                let id = inst_id.to_string();
                prepare_java_picker(
                    &sj,
                    &svc,
                    SelectJavaTarget::InstanceOverride(id.clone()),
                    Some(&id),
                );
                match jiw.upgrade() {
                    Some(w) => {
                        window_positioning::show_modal_over(sj.window(), w.window(), 680.0, 440.0);
                        window_sizes::hide(w.window());
                    }
                    _ => {
                        let _ = sj.show();
                    }
                }
            }
        });
    }
    {
        let jiw = java_incompatible_window.as_weak();
        let mw = main_window.as_weak();
        let svc = services.clone();
        java_incompatible_window.on_download_java_clicked(move |inst_id, major| {
            if let Some(w) = jiw.upgrade() {
                window_sizes::hide(w.window());
            }
            let req_major = (major as u32).max(8);
            let iid = inst_id.to_string();
            let mw = mw.clone();
            let svc = svc.clone();
            let cancel = CancellationToken::new();
            if let Ok(mut g) = svc.state.lock() {
                g.active_install_cancel = Some(cancel.clone());
            }
            let op_id = task_progress_ui::begin_session(
                format!("Installing Java {req_major}"),
                "java",
                true,
                vec![
                    task_progress_ui::TaskSlotSpec::running(
                        "java-download",
                        format!("Adoptium Temurin Java {req_major}"),
                        "java-adoptium",
                        "Running",
                    ),
                    task_progress_ui::TaskSlotSpec::queued(
                        "java-verify",
                        "Verify & Register Runtime",
                        "verify",
                    ),
                ],
            );
            let rt = svc.rt.clone();
            rt.spawn(async move {
                match install_temurin_runtime(req_major, &svc.paths, &svc.download_manager, &cancel)
                    .await
                {
                    Ok(installed) => {
                        task_progress_ui::advance_to_slot(
                            op_id,
                            1,
                            "Verifying...",
                            0.0,
                            None,
                            true,
                        );
                        let custom_paths = svc
                            .state
                            .lock()
                            .ok()
                            .map(|g| g.config.java.custom_paths.clone())
                            .unwrap_or_default();
                        let runtimes = discover_java_runtimes(&svc.paths, &custom_paths).await;
                        if let Ok(mut g) = svc.state.lock() {
                            g.java_runtimes = runtimes;
                            g.java_discovery_done = true;
                            g.active_install_cancel = None;
                        }
                        task_progress_ui::finish_session(op_id, Ok(()));
                        let new_path = installed.path.to_string_lossy().into_owned();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(m) = mw.upgrade() {
                                apply_main_status(
                                    &m,
                                    format!(
                                        "Installed Java {req_major} ({new_path}). Launching..."
                                    ),
                                );
                            }
                            start_launch_flow_with_options(&mw, &svc, iid, true);
                        });
                    }
                    Err(err) => {
                        let is_cancelled = matches!(err, LauncherError::Cancelled);
                        let msg = if is_cancelled {
                            "Java installation cancelled.".to_string()
                        } else {
                            err.to_string()
                        };
                        if let Ok(mut g) = svc.state.lock() {
                            g.active_install_cancel = None;
                        }
                        task_progress_ui::finish_session(op_id, Err((is_cancelled, msg)));
                    }
                }
            });
        });
    }
    {
        let jiw = java_incompatible_window.as_weak();
        let mw = main_window.as_weak();
        let svc = services.clone();
        java_incompatible_window.on_launch_anyway_clicked(move |inst_id| {
            if let Some(w) = jiw.upgrade() {
                window_sizes::hide(w.window());
            }
            start_launch_flow_with_options(&mw, &svc, inst_id.to_string(), true);
        });
    }
    {
        let jiw = java_incompatible_window.as_weak();
        let mw = main_window.as_weak();
        java_incompatible_window.on_cancel_clicked(move || {
            if let Some(w) = jiw.upgrade() {
                window_sizes::hide(w.window());
            }
            if let Some(m) = mw.upgrade() {
                apply_main_status(&m, "Launch cancelled.");
            }
        });
    }
    // Insufficient Memory warning dialog
    {
        let imw = insufficient_memory_window.as_weak();
        let mw = main_window.as_weak();
        let svc = services.clone();
        insufficient_memory_window.on_launch_anyway_clicked(move || {
            if let Some(w) = imw.upgrade() {
                window_sizes::hide(w.window());
            }
            let pending = PENDING_MEM_WARNING_LAUNCH.with(|c| c.borrow_mut().take());
            if let Some((inst_id, skip_java, mode)) = pending {
                start_launch_flow_internal(&mw, &svc, inst_id, skip_java, true, mode);
            }
        });
    }
    {
        let imw = insufficient_memory_window.as_weak();
        let mw = main_window.as_weak();
        insufficient_memory_window.on_cancel_clicked(move || {
            PENDING_MEM_WARNING_LAUNCH.with(|c| *c.borrow_mut() = None);
            if let Some(w) = imw.upgrade() {
                window_sizes::hide(w.window());
            }
            if let Some(m) = mw.upgrade() {
                apply_main_status(&m, "Launch cancelled.");
            }
        });
    }
    // Manage JVM Presets window
    {
        let sync_all_preset_dropdowns = {
            let sw = settings_window.as_weak();
            let ew = edit_window.as_weak();
            let svc = services.clone();
            move || {
                if let Ok(g) = svc.state.lock() {
                    if let Some(s) = sw.upgrade() {
                        jvm_presets_ui::sync_settings_preset_dropdown(
                            &s,
                            &g.jvm_presets,
                            &g.java_runtimes,
                        );
                    }
                    if let Some(e) = ew.upgrade() {
                        let global_manual = (!g.config.java.auto_select)
                            .then_some(g.config.java.manual_path.as_deref())
                            .flatten();
                        jvm_presets_ui::sync_edit_preset_dropdown(
                            &e,
                            &g.jvm_presets,
                            &g.java_runtimes,
                            global_manual,
                        );
                    }
                }
            }
        };

        {
            let mpw = manage_jvm_presets_window.as_weak();
            let svc = services.clone();
            manage_jvm_presets_window.on_preset_selected(move |id| {
                let Some(win) = mpw.upgrade() else { return };
                win.set_status_message(SharedString::new());
                win.set_status_is_error(false);
                if let Ok(g) = svc.state.lock()
                    && let Some(p) = g.jvm_presets.find_by_id(id.as_str())
                {
                    jvm_presets_ui::apply_preset_to_editor(&win, p);
                }
            });
        }
        {
            let mpw = manage_jvm_presets_window.as_weak();
            manage_jvm_presets_window.on_new_preset_clicked(move || {
                let Some(win) = mpw.upgrade() else { return };
                win.set_is_creating_new(true);
                win.set_selected_id(SharedString::new());
                win.set_selected_is_builtin(false);
                win.set_edit_name(SharedString::new());
                win.set_edit_description(SharedString::new());
                win.set_edit_min_java(SharedString::new());
                win.set_edit_max_java(SharedString::new());
                win.set_edit_jvm_args(SharedString::new());
                win.set_status_message(SharedString::new());
                win.set_status_is_error(false);
            });
        }
        {
            let mpw = manage_jvm_presets_window.as_weak();
            let svc = services.clone();
            let sync = sync_all_preset_dropdowns.clone();
            manage_jvm_presets_window.on_save_preset_clicked(
                move |id, name, desc, min_j, max_j, args| {
                    let Some(win) = mpw.upgrade() else { return };
                    let min_java = match jvm_presets_ui::parse_optional_java_major(
                        min_j.as_str(),
                        "minimum Java version",
                    ) {
                        Ok(v) => v,
                        Err(e) => {
                            win.set_status_message(SharedString::from(e));
                            win.set_status_is_error(true);
                            return;
                        }
                    };
                    let max_java = match jvm_presets_ui::parse_optional_java_major(
                        max_j.as_str(),
                        "maximum Java version",
                    ) {
                        Ok(v) => v,
                        Err(e) => {
                            win.set_status_message(SharedString::from(e));
                            win.set_status_is_error(true);
                            return;
                        }
                    };
                    let result = svc.state.lock().ok().map(|mut g| {
                        let res = if id.trim().is_empty() {
                            g.jvm_presets.create_custom(
                                name.to_string(),
                                Some(desc.to_string()),
                                min_java,
                                max_java,
                                args.to_string(),
                            )
                        } else {
                            g.jvm_presets.update_custom(
                                id.as_str(),
                                name.to_string(),
                                Some(desc.to_string()),
                                min_java,
                                max_java,
                                args.to_string(),
                            )
                        };
                        match res {
                            Ok(saved) => match g.jvm_presets.save_custom(&svc.paths) {
                                Err(err) => Err(err.to_string()),
                                _ => {
                                    let java_major = jvm_presets_ui::resolve_effective_java_major(
                                        (!g.config.java.auto_select)
                                            .then_some(g.config.java.manual_path.as_deref())
                                            .flatten(),
                                        &g.java_runtimes,
                                    );
                                    Ok((saved.id, g.jvm_presets.clone(), java_major))
                                }
                            },
                            Err(err) => Err(err.to_string()),
                        }
                    });
                    match result {
                        Some(Ok((saved_id, store_snap, java_major))) => {
                            jvm_presets_ui::populate_manage_presets_window(
                                &win,
                                &store_snap,
                                java_major,
                                Some(&saved_id),
                            );
                            win.set_status_message(localization::message("Preset saved."));
                            win.set_status_is_error(false);
                            sync();
                        }
                        Some(Err(err)) => {
                            win.set_status_message(SharedString::from(err));
                            win.set_status_is_error(true);
                        }
                        None => {}
                    }
                },
            );
        }
        {
            let mpw = manage_jvm_presets_window.as_weak();
            let svc = services.clone();
            let sync = sync_all_preset_dropdowns.clone();
            manage_jvm_presets_window.on_duplicate_preset_clicked(move |id| {
                let Some(win) = mpw.upgrade() else { return };
                let result =
                    svc.state
                        .lock()
                        .ok()
                        .map(|mut g| match g.jvm_presets.duplicate(id.as_str()) {
                            Ok(dup) => match g.jvm_presets.save_custom(&svc.paths) {
                                Err(err) => Err(err.to_string()),
                                _ => {
                                    let java_major = jvm_presets_ui::resolve_effective_java_major(
                                        (!g.config.java.auto_select)
                                            .then_some(g.config.java.manual_path.as_deref())
                                            .flatten(),
                                        &g.java_runtimes,
                                    );
                                    Ok((dup.id, g.jvm_presets.clone(), java_major))
                                }
                            },
                            Err(err) => Err(err.to_string()),
                        });
                match result {
                    Some(Ok((new_id, store_snap, java_major))) => {
                        jvm_presets_ui::populate_manage_presets_window(
                            &win,
                            &store_snap,
                            java_major,
                            Some(&new_id),
                        );
                        win.set_status_message(localization::message("Preset duplicated."));
                        win.set_status_is_error(false);
                        sync();
                    }
                    Some(Err(err)) => {
                        win.set_status_message(SharedString::from(err));
                        win.set_status_is_error(true);
                    }
                    None => {}
                }
            });
        }
        {
            let mpw = manage_jvm_presets_window.as_weak();
            let svc = services.clone();
            let sync = sync_all_preset_dropdowns.clone();
            manage_jvm_presets_window.on_delete_preset_clicked(move |id| {
                let Some(win) = mpw.upgrade() else { return };
                let deleted_id = id.to_string();
                let cleanup = svc.state.lock().ok().map(|mut g| {
                    match g.jvm_presets.delete_custom(&deleted_id) {
                        Ok(true) => {
                            if let Err(err) = g.jvm_presets.save_custom(&svc.paths) {
                                return Err(err.to_string());
                            }
                            let mut cfg_to_save = None;
                            if g.config.minecraft.jvm_preset_id.as_deref()
                                == Some(deleted_id.as_str())
                            {
                                g.config.minecraft.jvm_preset_id = None;
                                cfg_to_save = Some(g.config.clone());
                            }
                            let mut affected_instances = Vec::new();
                            for inst in &mut g.instances {
                                if inst.overrides.jvm_preset_id.as_deref()
                                    == Some(deleted_id.as_str())
                                {
                                    inst.overrides.jvm_preset_id = None;
                                    affected_instances
                                        .push((inst.id.clone(), inst.overrides.clone()));
                                }
                            }
                            let java_major = jvm_presets_ui::resolve_effective_java_major(
                                (!g.config.java.auto_select)
                                    .then_some(g.config.java.manual_path.as_deref())
                                    .flatten(),
                                &g.java_runtimes,
                            );
                            Ok((
                                g.jvm_presets.clone(),
                                java_major,
                                cfg_to_save,
                                affected_instances,
                            ))
                        }
                        Ok(false) => Err("Preset not found.".to_string()),
                        Err(err) => Err(err.to_string()),
                    }
                });
                match cleanup {
                    Some(Ok((store_snap, java_major, cfg_to_save, affected_instances))) => {
                        jvm_presets_ui::populate_manage_presets_window(
                            &win,
                            &store_snap,
                            java_major,
                            None,
                        );
                        win.set_status_message(localization::message("Preset deleted."));
                        win.set_status_is_error(false);
                        sync();
                        if cfg_to_save.is_some() || !affected_instances.is_empty() {
                            let svc_bg = svc.clone();
                            svc.rt.spawn(async move {
                                if let Some(cfg) = cfg_to_save {
                                    let _ = save_config(&svc_bg.paths, &cfg).await;
                                }
                                for (inst_id, overrides) in affected_instances {
                                    let _ = svc_bg
                                        .instance_manager
                                        .update_instance_settings(&inst_id, overrides)
                                        .await;
                                }
                            });
                        }
                    }
                    Some(Err(err)) => {
                        win.set_status_message(SharedString::from(err));
                        win.set_status_is_error(true);
                    }
                    None => {}
                }
            });
        }
        {
            let mpw = manage_jvm_presets_window.as_weak();
            let svc = services.clone();
            let sync = sync_all_preset_dropdowns.clone();
            manage_jvm_presets_window.on_restore_native_clicked(move || {
                let Some(win) = mpw.upgrade() else { return };
                if let Ok(mut g) = svc.state.lock() {
                    g.jvm_presets.restore_native_presets();
                    let java_major = jvm_presets_ui::resolve_effective_java_major(
                        (!g.config.java.auto_select)
                            .then_some(g.config.java.manual_path.as_deref())
                            .flatten(),
                        &g.java_runtimes,
                    );
                    jvm_presets_ui::populate_manage_presets_window(
                        &win,
                        &g.jvm_presets,
                        java_major,
                        None,
                    );
                }
                win.set_status_message(localization::message("Native presets restored."));
                win.set_status_is_error(false);
                sync();
            });
        }
        {
            let mpw = manage_jvm_presets_window.as_weak();
            manage_jvm_presets_window.on_close_clicked(move || {
                if let Some(win) = mpw.upgrade() {
                    window_sizes::hide(win.window());
                }
            });
        }
    }
    // Launch Offline (janela independente com todas as contas offline)
    {
        let main_weak = main_window.as_weak();
        let lo_win = Rc::downgrade(&launch_offline_window);
        let svc = services.clone();
        main_window.on_launch_offline_requested(move |id| {
            let Some(lo_win) = lo_win.upgrade() else {
                return;
            };
            let id_str = id.to_string();
            let inst_name = svc
                .state
                .lock()
                .ok()
                .and_then(|g| {
                    g.instances
                        .iter()
                        .find(|i| i.id == id_str)
                        .map(|i| i.name.clone())
                })
                .unwrap_or_default();
            lo_win.set_instance_id(SharedString::from(id_str));
            lo_win.set_instance_name(SharedString::from(inst_name));
            lo_win.set_error_message(SharedString::new());
            sync_launch_offline_window(&lo_win, &svc.state, None);
            match main_weak.upgrade() {
                Some(p) => {
                    window_positioning::show_modal_over(lo_win.window(), p.window(), 400.0, 360.0);
                }
                _ => {
                    let _ = lo_win.show();
                }
            }
        });
    }
    {
        let main_weak = main_window.as_weak();
        let lo_weak = launch_offline_window.as_weak();
        let svc = services.clone();
        launch_offline_window.on_launch_with_account(move |inst_id, acc_id| {
            let acc_opt = svc.state.lock().ok().and_then(|g| {
                g.accounts
                    .iter()
                    .find(|a| a.id == acc_id.as_str() && a.kind == AccountKind::Offline)
                    .cloned()
            });
            let Some(acc) = acc_opt else {
                if let Some(w) = lo_weak.upgrade() {
                    w.set_error_message(localization::message(
                        "Selected offline account is no longer available.",
                    ));
                    sync_launch_offline_window(&w, &svc.state, None);
                }
                return;
            };
            let creds = LaunchCredentials {
                username: acc.username,
                uuid: acc.uuid,
                access_token: "0".to_string(),
                xuid: "0".to_string(),
                user_type: "legacy".to_string(),
                is_offline: true,
            };
            if let Some(w) = lo_weak.upgrade() {
                window_sizes::hide(w.window());
            }
            start_launch_flow_with_mode(
                &main_weak,
                &svc,
                inst_id.to_string(),
                false,
                LaunchMode::Offline(creds),
            );
        });
    }
    {
        let ow = Rc::downgrade(&add_offline_account_window);
        let lo_weak = launch_offline_window.as_weak();
        launch_offline_window.on_add_offline_account_clicked(move || {
            let Some(ow) = ow.upgrade() else { return };
            ow.set_is_rename_mode(false);
            ow.set_account_id(SharedString::new());
            ow.set_username(SharedString::new());
            ow.set_allow_invalid_usernames(false);
            ow.set_username_valid(false);
            ow.set_error_message(SharedString::new());
            match lo_weak.upgrade() {
                Some(p) => {
                    window_positioning::show_modal_over(ow.window(), p.window(), 400.0, 226.0);
                }
                _ => {
                    let _ = ow.show();
                }
            }
            ow.invoke_focus_username();
        });
    }
    {
        let lo_weak = launch_offline_window.as_weak();
        launch_offline_window.on_cancel_clicked(move || {
            if let Some(w) = lo_weak.upgrade() {
                window_sizes::hide(w.window());
            }
        });
    }
    wire_change_group_callbacks(main_window, &edit_window, &change_group_window, services);
    {
        let window = change_group_window.as_weak();
        let main_weak = main_window.as_weak();
        let state = services.state.clone();
        main_window.on_manage_groups_clicked(move || {
            let Some(window) = window.upgrade() else {
                return;
            };
            window.set_manage_mode(true);
            window.set_search_query(SharedString::new());
            if populate_change_group_window(&window, &state, "") {
                match main_weak.upgrade() {
                    Some(p) => {
                        window_positioning::show_modal_over(
                            window.window(),
                            p.window(),
                            420.0,
                            440.0,
                        );
                    }
                    _ => {
                        let _ = window.show();
                    }
                }
            }
        });
    }
    wire_install_loader_callbacks(main_window, &edit_window, &install_loader_window, services);
    wire_launch_summary_callbacks(&launch_summary_window, services);
    ADD_INSTANCE
        .with(|slot| wire_select_icon_callbacks(main_window, slot, &select_icon_window, services));
    wire_download_mods_callbacks(
        &edit_window,
        &content_catalog,
        &check_updates_window,
        &verify_dependencies_window,
        theme_broadcaster,
        services,
    );
    // Servers -> Join: inicia a instância diretamente
    {
        let ew = edit_window.as_weak();
        let mw = main_window.as_weak();
        edit_window.on_join_server_clicked(move |_ip| {
            if let (Some(e), Some(m)) = (ew.upgrade(), mw.upgrade()) {
                let id = e.get_instance_id();
                if !id.is_empty() {
                    m.invoke_launch_instance_clicked(id);
                }
            }
        });
    }
    wire_rename_change_version_and_settings_accounts(
        main_window,
        &settings_window,
        &edit_window,
        &change_version_window,
        &remove_account_window,
        theme_broadcaster,
        services,
    );
    wire_native_dialog_windows(
        main_window,
        &settings_window,
        &edit_window,
        &change_group_window,
        &select_icon_window,
        &content_catalog,
        &add_offline_account_window,
        &review_mods_window,
        services,
        theme_broadcaster,
    );

    info!(
        "[startup] +{:>5}ms | step={:>4}ms | lazy_init_secondary_windows (post-first-frame)",
        started_at.elapsed().as_millis(),
        t_init.elapsed().as_millis()
    );

    SecondaryWindowSet {
        settings: settings_window,
        setup: setup_slot,
        ms_auth: ms_auth_window,
        ms_auth_progress,
        install_java: install_java_window,
        install_loader: install_loader_window,
        change_group: change_group_window,
        select_java: select_java_window,
        edit: edit_window,
        launch_summary: launch_summary_window,
        select_icon: select_icon_window,
        task_progress: task_progress_window,
        download_mods: content_catalog,
        change_version: change_version_window,
        remove_account: remove_account_window,
        add_offline_account: add_offline_account_window,
        review_mods: review_mods_window,
        rename_folder_confirm: rename_folder_confirm_window,
        java_incompatible: java_incompatible_window,
        insufficient_memory: insufficient_memory_window,
        manage_jvm_presets: manage_jvm_presets_window,
        launch_offline: launch_offline_window,
        check_updates: check_updates_window,
        verify_dependencies: verify_dependencies_window,
    }
}

fn set_desktop_app_id() {
    #[cfg(target_os = "linux")]
    if let Err(error) = slint::set_xdg_app_id(crab_launcher::platform::desktop::APP_ID) {
        tracing::warn!("Could not register the CrabMC desktop app ID: {error}");
    }
}

fn request_shutdown() {
    if let Err(error) = slint::quit_event_loop() {
        tracing::warn!(%error, "Could not stop the launcher event loop");
    }
}

fn run_launcher_event_loop(
    services: &Services,
    secondary: &std::cell::RefCell<Option<SecondaryWindowSet>>,
    main: &std::cell::RefCell<Option<Rc<MainWindow>>>,
    config_fallback: Option<&LauncherConfig>,
) -> Result<()> {
    let event_loop = slint::run_event_loop_until_quit();
    BENCH_TIMER.with(|slot| slot.borrow_mut().take());
    let config = {
        let mut state = services
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for (_, cancel) in state.active_installs.drain() {
            cancel.cancel();
        }
        for cancel in [state.active_install_cancel.take(), state.auth_cancel.take()]
            .into_iter()
            .flatten()
        {
            cancel.cancel();
        }
        state.config.clone()
    };
    update_ui::shutdown();
    accounts::skin_downloader_ui::close();
    accounts::skin_manager_ui::shutdown();
    CONSOLE.with(|slot| slot.borrow_mut().take());
    ADD_INSTANCE.with(|slot| {
        if let Some(session) = slot.borrow_mut().take() {
            let _ = session.0.hide();
        }
    });
    let windows = secondary.borrow_mut().take();
    drop(windows);
    let window = main.borrow_mut().take();
    if let Some(window) = window {
        window_sizes::hide(window.window());
    }
    crab_launcher::services::storage::flush_config_on_shutdown(
        &services.paths,
        &config,
        config_fallback,
    )?;
    event_loop.map_err(|error| LauncherError::Launch(error.to_string()))
}

/// Inicializa o CrabMC com carregamento rápido da janela inicial, lazy loading
/// das janelas secundárias pós-primeiro-frame e tarefas de background não bloqueantes.
static CUSTOM_DECORATIONS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub fn run(
    rt: Handle,
    started_at: Instant,
    paths: AppPaths,
    startup_config: (LauncherConfig, bool, bool),
) -> Result<()> {
    let log_step = |name: &str, t: Instant| {
        info!(
            "[startup] +{:>5}ms | step={:>4}ms | {name}",
            started_at.elapsed().as_millis(),
            t.elapsed().as_millis()
        );
    };

    // Startup reads config once before Qt selects a Wayland decoration plugin.
    let t = Instant::now();
    let _window_sizes = window_sizes::Session::open(paths.config_dir.join("window-sizes.json"));
    let (config, config_needs_persist, config_unreadable) = startup_config;
    let _ = CUSTOM_DECORATIONS.set(
        cfg!(target_os = "linux")
            && config.appearance.custom_launcher_decorations
            && crate::NATIVE_POPUPS.get() == Some(&true)
            && crab_launcher::platform::desktop_bridge::is_qt_bridge_available(),
    );
    let config_fallback = config_unreadable.then(|| config.clone());
    crab_launcher::core::download_servers::apply_from_config(
        config.downloads.metadata_server_url.as_deref(),
        config.downloads.assets_server_url.as_deref(),
    );
    let show_first_run_setup = !config.setup.completed;
    let resume_step = (config.setup.last_step as i32).clamp(0, 5);
    log_step("paths_and_config_sync", t);

    // 2. Carrega apenas o tema ativo antes do primeiro frame (o catálogo completo carrega em background)
    let t = Instant::now();
    let active_theme = load_theme_by_id(&config.appearance.theme_id, &paths.themes_dir());
    let active_icon_pack_id = config.appearance.icon_pack_id.clone();
    log_step("load_active_theme", t);

    // 3. Inicializa serviços leves sem subprocessos bloqueantes (capabilities e Java vão para background)
    let t = Instant::now();
    let http_client = build_http_client()?;
    let instance_manager = InstanceManager::new(paths.clone());
    let group_manager = GroupManager::new(paths.clone());
    let manifest_service = ManifestService::new(http_client.clone(), paths.clone());
    let download_manager =
        DownloadManager::new(http_client.clone(), DEFAULT_MAX_CONCURRENT_DOWNLOADS);
    let installer = InstanceInstaller::new(
        paths.clone(),
        manifest_service.clone(),
        instance_manager.clone(),
        download_manager.clone(),
        DEFAULT_MAX_CONCURRENT_DOWNLOADS,
    );
    let token_store = OsTokenStore::new();
    let account_manager =
        AccountManager::new(build_auth_http_client()?, paths.clone(), token_store);
    let process_manager = ProcessManager::new();
    let mut initial_state = AppState::new(SystemCapabilities::placeholder());
    initial_state.jvm_presets = JvmPresetStore::load(&paths);
    let state = Arc::new(Mutex::new(initial_state));
    let services = Services {
        rt: rt.clone(),
        paths: paths.clone(),
        http_client,
        instance_manager,
        group_manager,
        manifest_service,
        download_manager,
        installer,
        account_manager,
        settings_window: Arc::new(Mutex::new(Weak::default())),
        process_manager,
        state,
    };
    log_step("services_init", t);

    // 4. Carrega metadados locais rápidos (grupos, instâncias e contas sem bloquear em avatares/Java)
    let t = Instant::now();
    let (groups, instances, initial_accounts) = {
        rt.block_on(async {
            let ((groups, instances), accounts) = tokio::join!(
                async {
                    if show_first_run_setup {
                        return (Vec::new(), Vec::new());
                    }
                    tokio::join!(
                        services
                            .group_manager
                            .load()
                            .instrument(crate::startup_diagnostics::stage("disk.load_groups")),
                        async {
                            services
                                .instance_manager
                                .list_instances()
                                .await
                                .unwrap_or_default()
                        }
                        .instrument(crate::startup_diagnostics::stage("disk.load_instances")),
                    )
                },
                services.account_manager.load_accounts().instrument(
                    crate::startup_diagnostics::stage("disk.load_accounts_without_vault")
                )
            );
            (groups, instances, accounts)
        })
    };
    let selected_id = config
        .last_selected_instance
        .clone()
        .filter(|id| instances.iter().any(|i| &i.id == id))
        .or_else(|| instances.first().map(|i| i.id.clone()));

    let cfg_snapshot = config.clone();
    if let Ok(mut guard) = services.state.lock() {
        guard.config = config;
        guard.groups = groups;
        guard.instances = instances;
        guard.accounts = initial_accounts;
        guard.themes = vec![active_theme.clone()];
    }
    log_step("load_local_metadata", t);

    // 5. Cria apenas a janela inicial visível (1 janela em vez de 31) e a centraliza ANTES de exibir
    let theme_broadcaster = ThemeBroadcaster::new(paths.icon_packs_dir());
    ACTIVE_THEMES.with(|slot| *slot.borrow_mut() = Some(theme_broadcaster.clone()));
    let secondary_holder: Rc<std::cell::RefCell<Option<SecondaryWindowSet>>> =
        Rc::new(std::cell::RefCell::new(None));
    let main_holder: Rc<std::cell::RefCell<Option<Rc<MainWindow>>>> =
        Rc::new(std::cell::RefCell::new(None));
    let t_win = Instant::now();
    if show_first_run_setup {
        let setup_window =
            Rc::new(FirstRunSetupWindow::new().expect("Failed to create FirstRunSetupWindow"));
        set_desktop_app_id();
        apply_interface_language(&cfg_snapshot.language);
        window_sizes::remember(setup_window.window(), "first-run");
        let setup_state = Arc::clone(&services.state);
        setup_window.window().on_close_requested(move || {
            if setup_state
                .lock()
                .is_ok_and(|state| !state.config.setup.completed)
                && !MAIN_WIN.with(|slot| {
                    slot.borrow()
                        .as_ref()
                        .and_then(Weak::upgrade)
                        .is_some_and(|window| window.window().is_visible())
                })
            {
                request_shutdown();
            }
            slint::CloseRequestResponse::HideWindow
        });
        SETUP_WIN.with(|c| *c.borrow_mut() = Some(setup_window.as_weak()));
        theme_broadcaster.set_setup(setup_window.as_weak());
        theme_broadcaster.apply(&active_theme);
        theme_broadcaster.apply_font(cfg_snapshot.appearance.interface_font);
        theme_broadcaster.apply_icon_pack(&active_icon_pack_id);
        theme_broadcaster.apply_visual_effects(
            cfg_snapshot.appearance.enable_ui_animations,
            cfg_snapshot.appearance.enable_blur_effects,
            cfg_snapshot.appearance.enable_glass_overlays,
            cfg_snapshot.appearance.enable_hover_outlines,
            cfg_snapshot.appearance.enable_hover_gradients,
            cfg_snapshot.appearance.enable_theme_wallpapers,
            cfg_snapshot.appearance.wallpaper_opacity,
        );
        theme_broadcaster.apply_tooltips_prefs(
            cfg_snapshot.appearance.enable_tooltips,
            cfg_snapshot.appearance.tooltips_rounded_corners,
        );
        theme_broadcaster.apply_context_menu_prefs(
            cfg_snapshot.appearance.show_context_menu_icons,
            cfg_snapshot.appearance.show_context_menu_shortcuts,
            cfg_snapshot.appearance.context_menu_rounded_corners,
        );
        theme_broadcaster
            .apply_label_rounded_corners(cfg_snapshot.appearance.label_rounded_corners);
        setup_window.set_current_step(resume_step);
        setup_ui::sync_setup_window(&setup_window, &services);
        log_step("FirstRunSetupWindow::new+sync", t_win);

        // Registra inicialização lazy da MainWindow + janelas secundárias após o 1º frame do Setup.
        let setup_for_lazy = Rc::clone(&setup_window);
        let main_holder_lazy = Rc::clone(&main_holder);
        let sec_holder_lazy = Rc::clone(&secondary_holder);
        let tb_lazy = theme_broadcaster.clone();
        let svc_lazy = services.clone();
        let cfg_lazy = cfg_snapshot.clone();
        schedule_secondary_windows(
            setup_window.window(),
            "FirstRunSetupWindow",
            started_at,
            &rt,
            move || {
                let main_win = Rc::new(MainWindow::new().expect("Failed to create MainWindow"));
                MAIN_WIN.with(|c| *c.borrow_mut() = Some(main_win.as_weak()));
                configure_main_window(&main_win, &cfg_lazy, &tb_lazy, &svc_lazy, None);
                accounts::skin_manager_ui::wire(&main_win, &tb_lazy, &svc_lazy);
                wire_console_entry(&main_win, &tb_lazy, &svc_lazy);
                wire_copy_instance(&main_win, &tb_lazy, &svc_lazy);
                export_instance_ui::wire(&main_win, &tb_lazy, &svc_lazy);
                news_ui::wire(&main_win, &tb_lazy, &svc_lazy);
                update_ui::wire(&main_win, &tb_lazy, &svc_lazy);
                wire_launcher_about(&main_win, &tb_lazy, &svc_lazy.rt);
                main_win.on_copy_error_details(|text| {
                    let _ = copy_text_to_clipboard(&text);
                });
                let setup = Some(setup_for_lazy);
                *main_holder_lazy.borrow_mut() = Some(Rc::clone(&main_win));
                wire_independent_add_entry(
                    &main_win,
                    &sec_holder_lazy,
                    &tb_lazy,
                    &svc_lazy,
                    started_at,
                );
                let secondary =
                    init_secondary_windows(&main_win, setup, &tb_lazy, &svc_lazy, started_at);
                *sec_holder_lazy.borrow_mut() = Some(secondary);
            },
        );

        let t_show = Instant::now();
        window_positioning::show_centered_on_screen(
            setup_window.window(),
            "setup",
            580.0,
            680.0,
            None,
        );
        log_step("FirstRunSetupWindow::show", t_show);

        drop(setup_window);
        spawn_background_startup_tasks(
            &services,
            &main_holder,
            cfg_snapshot,
            config_needs_persist,
            started_at,
        );
        info!(
            "[startup] +{:>5}ms | entering slint event loop",
            started_at.elapsed().as_millis()
        );
        return run_launcher_event_loop(
            &services,
            &secondary_holder,
            &main_holder,
            config_fallback.as_ref(),
        );
    }

    let main_window = Rc::new(MainWindow::new().expect("Failed to create MainWindow"));
    set_desktop_app_id();
    apply_interface_language(&cfg_snapshot.language);
    MAIN_WIN.with(|c| *c.borrow_mut() = Some(main_window.as_weak()));
    *main_holder.borrow_mut() = Some(Rc::clone(&main_window));
    configure_main_window(
        &main_window,
        &cfg_snapshot,
        &theme_broadcaster,
        &services,
        selected_id.as_deref(),
    );
    log_step("MainWindow::new+sync", t_win);

    // Conecta janelas auxiliares 100% lazy por módulo e ações diretas exatamente uma vez por instância da MainWindow.
    accounts::skin_manager_ui::wire(&main_window, &theme_broadcaster, &services);
    wire_console_entry(&main_window, &theme_broadcaster, &services);
    wire_copy_instance(&main_window, &theme_broadcaster, &services);
    export_instance_ui::wire(&main_window, &theme_broadcaster, &services);
    news_ui::wire(&main_window, &theme_broadcaster, &services);
    update_ui::wire(&main_window, &theme_broadcaster, &services);
    wire_launcher_about(&main_window, &theme_broadcaster, &services.rt);
    main_window.on_copy_error_details(|text| {
        let _ = copy_text_to_clipboard(&text);
    });

    // Conecta os entry points lazy na MainWindow imediatamente (0 janelas secundárias criadas no startup).
    // As janelas secundárias são instanciadas sob demanda apenas na primeira interação que precisar delas,
    // e descartadas automaticamente após inatividade quando todas estiverem ocultas.
    wire_main_lazy_entry_points(
        &main_window,
        &secondary_holder,
        &theme_broadcaster,
        &services,
        started_at,
    );
    let _eviction_timer = arm_secondary_idle_eviction(
        &main_window,
        &secondary_holder,
        &theme_broadcaster,
        &services,
        started_at,
    );

    // Monitora o primeiro frame (e executa benchmark de ciclos se CRAB_BENCH_CYCLES estiver definido).
    {
        let main_weak = main_window.as_weak();
        let sec_holder_bench = Rc::clone(&secondary_holder);
        let tb_bench = theme_broadcaster.clone();
        let svc_bench = services.clone();
        schedule_secondary_windows(
            main_window.window(),
            "MainWindow",
            started_at,
            &rt,
            move || {
                crate::startup_diagnostics::log_memory_snapshot("main_window_idle_no_secondaries");
                if let Some(cycles) = std::env::var("CRAB_BENCH_CYCLES")
                    .ok()
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .filter(|&n| n > 0)
                    && let Some(main_win) = main_weak.upgrade()
                {
                    run_window_lifecycle_benchmark(
                        Rc::new(main_win),
                        sec_holder_bench,
                        tb_bench,
                        svc_bench,
                        started_at,
                        cycles,
                    );
                }
            },
        );
    }

    let t_show = Instant::now();
    window_positioning::show_centered_on_screen(main_window.window(), "main", 1060.0, 660.0, None);
    log_step("MainWindow::show", t_show);

    spawn_background_startup_tasks(
        &services,
        &main_holder,
        cfg_snapshot,
        config_needs_persist,
        started_at,
    );

    info!(
        "[startup] +{:>5}ms | entering slint event loop",
        started_at.elapsed().as_millis()
    );
    run_launcher_event_loop(
        &services,
        &secondary_holder,
        &main_holder,
        config_fallback.as_ref(),
    )
}

fn ensure_secondary_windows_initialized(
    main_window: &Rc<MainWindow>,
    secondary_holder: &Rc<std::cell::RefCell<Option<SecondaryWindowSet>>>,
    theme_broadcaster: &ThemeBroadcaster,
    services: &Services,
    started_at: Instant,
) {
    if secondary_holder.borrow().is_some() {
        return;
    }
    let secondary =
        init_secondary_windows(main_window, None, theme_broadcaster, services, started_at);
    *secondary_holder.borrow_mut() = Some(secondary);
    crate::startup_diagnostics::log_memory_snapshot("secondary_windows_created_on_demand");
}

fn wire_main_lazy_entry_points(
    main_window: &Rc<MainWindow>,
    secondary_holder: &Rc<std::cell::RefCell<Option<SecondaryWindowSet>>>,
    theme_broadcaster: &ThemeBroadcaster,
    services: &Services,
    started_at: Instant,
) {
    main_window.on_make_instance_drag_data(|id| {
        let mut data = slint::DataTransfer::default();
        if !id.is_empty() {
            data.set_plain_text("CrabMC instance".into());
            data.set_user_data(Rc::new(id));
        }
        data
    });
    main_window.on_instance_drag_id(|data| {
        data.user_data()
            .and_then(|value| value.downcast::<SharedString>().ok())
            .map(|id| (*id).clone())
            .unwrap_or_default()
    });
    #[cfg(feature = "backend-qt")]
    {
        let themes = theme_broadcaster.clone();
        main_window.on_render_instance_drag_preview(move |name, icon, has_icon, icon_px| {
            let Ok(preview) = InstanceDragPreview::new() else {
                return Image::default();
            };
            themes.apply_cached_to_theme(&preview.global::<Theme>(), false);
            preview.set_instance_name(name);
            preview.set_instance_icon(icon);
            preview.set_has_custom_icon(has_icon);
            preview.set_icon_px(icon_px);
            preview.window().set_size(slint::LogicalSize::new(
                preview.get_preview_width(),
                preview.get_preview_height(),
            ));
            crab_launcher::platform::desktop_bridge::snapshot_transparent(preview.window())
                .unwrap_or_default()
        });
    }

    // IMPORTANTE: Nunca chamar `ensure_secondary_windows_initialized` de forma síncrona dentro de um
    // callback da `MainWindow`, pois `init_secondary_windows` registra os handlers reais nos mesmos
    // callbacks da `MainWindow` e o Slint dispara panic (`Callback Handler set while called`).
    // Tanto a inicialização sob demanda quanto o replay do callback são adiados para a próxima
    // iteração do event loop via `Timer::single_shot(Duration::ZERO, ...)`.
    macro_rules! lazy_cb_0 {
        ($on:ident, $invoke:ident) => {{
            let mw = main_window.as_weak();
            let holder = Rc::clone(secondary_holder);
            let tb = theme_broadcaster.clone();
            let svc = services.clone();
            main_window.$on(move || {
                let mw = mw.clone();
                let holder = Rc::clone(&holder);
                let tb = tb.clone();
                let svc = svc.clone();
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    let Some(main_win) = mw.upgrade() else {
                        return;
                    };
                    let main_rc = Rc::new(main_win);
                    ensure_secondary_windows_initialized(&main_rc, &holder, &tb, &svc, started_at);
                    main_rc.$invoke();
                });
            });
        }};
    }
    macro_rules! lazy_cb_1 {
        ($on:ident, $invoke:ident) => {{
            let mw = main_window.as_weak();
            let holder = Rc::clone(secondary_holder);
            let tb = theme_broadcaster.clone();
            let svc = services.clone();
            main_window.$on(move |a| {
                let mw = mw.clone();
                let holder = Rc::clone(&holder);
                let tb = tb.clone();
                let svc = svc.clone();
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    let Some(main_win) = mw.upgrade() else {
                        return;
                    };
                    let main_rc = Rc::new(main_win);
                    ensure_secondary_windows_initialized(&main_rc, &holder, &tb, &svc, started_at);
                    main_rc.$invoke(a);
                });
            });
        }};
    }
    macro_rules! lazy_cb_2 {
        ($on:ident, $invoke:ident) => {{
            let mw = main_window.as_weak();
            let holder = Rc::clone(secondary_holder);
            let tb = theme_broadcaster.clone();
            let svc = services.clone();
            main_window.$on(move |a, b| {
                let mw = mw.clone();
                let holder = Rc::clone(&holder);
                let tb = tb.clone();
                let svc = svc.clone();
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    let Some(main_win) = mw.upgrade() else {
                        return;
                    };
                    let main_rc = Rc::new(main_win);
                    ensure_secondary_windows_initialized(&main_rc, &holder, &tb, &svc, started_at);
                    main_rc.$invoke(a, b);
                });
            });
        }};
    }
    macro_rules! lazy_cb_3 {
        ($on:ident, $invoke:ident) => {{
            let mw = main_window.as_weak();
            let holder = Rc::clone(secondary_holder);
            let tb = theme_broadcaster.clone();
            let svc = services.clone();
            main_window.$on(move |a, b, c| {
                let mw = mw.clone();
                let holder = Rc::clone(&holder);
                let tb = tb.clone();
                let svc = svc.clone();
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    let Some(main_win) = mw.upgrade() else {
                        return;
                    };
                    let main_rc = Rc::new(main_win);
                    ensure_secondary_windows_initialized(&main_rc, &holder, &tb, &svc, started_at);
                    main_rc.$invoke(a, b, c);
                });
            });
        }};
    }
    #[allow(unused_macros)]
    macro_rules! lazy_cb_4 {
        ($on:ident, $invoke:ident) => {{
            let mw = main_window.as_weak();
            let holder = Rc::clone(secondary_holder);
            let tb = theme_broadcaster.clone();
            let svc = services.clone();
            main_window.$on(move |a, b, c, d| {
                let mw = mw.clone();
                let holder = Rc::clone(&holder);
                let tb = tb.clone();
                let svc = svc.clone();
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    let Some(main_win) = mw.upgrade() else {
                        return;
                    };
                    let main_rc = Rc::new(main_win);
                    ensure_secondary_windows_initialized(&main_rc, &holder, &tb, &svc, started_at);
                    main_rc.$invoke(a, b, c, d);
                });
            });
        }};
    }
    macro_rules! lazy_cb_4 {
        ($on:ident, $invoke:ident) => {{
            let mw = main_window.as_weak();
            let holder = Rc::clone(secondary_holder);
            let tb = theme_broadcaster.clone();
            let svc = services.clone();
            main_window.$on(move |a, b, c, d| {
                let mw = mw.clone();
                let holder = Rc::clone(&holder);
                let tb = tb.clone();
                let svc = svc.clone();
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    let Some(main_win) = mw.upgrade() else {
                        return;
                    };
                    let main_rc = Rc::new(main_win);
                    ensure_secondary_windows_initialized(&main_rc, &holder, &tb, &svc, started_at);
                    main_rc.$invoke(a, b, c, d);
                });
            });
        }};
    }

    lazy_cb_0!(on_settings_clicked, invoke_settings_clicked);
    lazy_cb_0!(on_accounts_clicked, invoke_accounts_clicked);
    lazy_cb_0!(on_manage_groups_clicked, invoke_manage_groups_clicked);
    lazy_cb_0!(
        on_refresh_instances_clicked,
        invoke_refresh_instances_clicked
    );
    lazy_cb_0!(on_cancel_install_clicked, invoke_cancel_install_clicked);
    lazy_cb_0!(
        on_request_add_offline_account_dialog,
        invoke_request_add_offline_account_dialog
    );
    wire_independent_add_entry(
        main_window,
        secondary_holder,
        theme_broadcaster,
        services,
        started_at,
    );
    lazy_cb_1!(on_open_system_folder, invoke_open_system_folder);
    lazy_cb_1!(on_select_account, invoke_select_account);
    lazy_cb_1!(on_select_account_by_index, invoke_select_account_by_index);
    lazy_cb_1!(on_cycle_account, invoke_cycle_account);
    lazy_cb_1!(on_create_offline_account, invoke_create_offline_account);
    lazy_cb_1!(on_launch_instance_clicked, invoke_launch_instance_clicked);
    lazy_cb_1!(on_launch_offline_requested, invoke_launch_offline_requested);
    lazy_cb_1!(on_launch_demo_clicked, invoke_launch_demo_clicked);
    lazy_cb_1!(
        on_launch_with_jprofiler_clicked,
        invoke_launch_with_jprofiler_clicked
    );
    lazy_cb_1!(
        on_launch_with_visualvm_clicked,
        invoke_launch_with_visualvm_clicked
    );
    lazy_cb_1!(on_stop_instance_clicked, invoke_stop_instance_clicked);
    lazy_cb_1!(on_confirm_stop_instance, invoke_confirm_stop_instance);
    lazy_cb_1!(
        on_view_launch_config_clicked,
        invoke_view_launch_config_clicked
    );
    lazy_cb_1!(on_install_instance_clicked, invoke_install_instance_clicked);
    lazy_cb_1!(on_repair_instance_clicked, invoke_repair_instance_clicked);
    lazy_cb_1!(on_edit_instance_clicked, invoke_edit_instance_clicked);
    lazy_cb_1!(on_change_icon_clicked, invoke_change_icon_clicked);
    lazy_cb_1!(on_change_group_clicked, invoke_change_group_clicked);
    lazy_cb_1!(on_open_folder_clicked, invoke_open_folder_clicked);
    lazy_cb_1!(on_delete_confirmed, invoke_delete_confirmed);
    lazy_cb_1!(on_toggle_group_collapsed, invoke_toggle_group_collapsed);
    lazy_cb_1!(on_move_group_up, invoke_move_group_up);
    lazy_cb_1!(on_move_group_down, invoke_move_group_down);
    lazy_cb_1!(
        on_change_group_icon_clicked,
        invoke_change_group_icon_clicked
    );
    lazy_cb_1!(
        on_remove_group_icon_clicked,
        invoke_remove_group_icon_clicked
    );
    lazy_cb_1!(on_delete_group_clicked, invoke_delete_group_clicked);
    lazy_cb_2!(
        on_rename_instance_committed,
        invoke_rename_instance_committed
    );
    lazy_cb_2!(on_move_instance_to_group, invoke_move_instance_to_group);
    lazy_cb_2!(
        on_request_delete_instance_dialog,
        invoke_request_delete_instance_dialog
    );
    lazy_cb_2!(
        on_request_delete_group_dialog,
        invoke_request_delete_group_dialog
    );
    lazy_cb_2!(on_group_dialog_confirmed, invoke_group_dialog_confirmed);
    lazy_cb_4!(on_layout_saved, invoke_layout_saved);
    lazy_cb_3!(on_request_group_dialog, invoke_request_group_dialog);
    lazy_cb_4!(on_toolbar_prefs_changed, invoke_toolbar_prefs_changed);
}

/// Controls optional idle eviction of `SecondaryWindowSet`.
/// With `winit-software` as the default renderer (v0.1.8+), hidden Slint windows hold zero
/// OpenGL/GPU contexts and minimal memory, so evicting all 29 secondary windows every 30s
/// caused recurring cold starts and micro-stutters on Windows and Linux without meaningful RAM
/// savings. Default is now disabled (`None`); explicit `CRAB_SECONDARY_EVICT_DELAY_MS=<ms>`
/// remains supported for memory lifecycle benchmarks.
fn secondary_evict_delay_ms() -> Option<u64> {
    match std::env::var("CRAB_SECONDARY_EVICT_DELAY_MS") {
        Ok(val) if val.eq_ignore_ascii_case("never") || val.eq_ignore_ascii_case("off") => None,
        Ok(val) => val.trim().parse::<u64>().ok(),
        Err(_) => None,
    }
}

fn arm_secondary_idle_eviction(
    main_window: &Rc<MainWindow>,
    secondary_holder: &Rc<std::cell::RefCell<Option<SecondaryWindowSet>>>,
    theme_broadcaster: &ThemeBroadcaster,
    services: &Services,
    started_at: Instant,
) -> Option<slint::Timer> {
    let delay_ms = secondary_evict_delay_ms()?;
    let timer = slint::Timer::default();
    let mw = main_window.as_weak();
    let holder = Rc::clone(secondary_holder);
    let tb = theme_broadcaster.clone();
    let svc = services.clone();
    let idle_since: Rc<std::cell::Cell<Option<Instant>>> = Rc::new(std::cell::Cell::new(None));
    let check_interval = std::time::Duration::from_millis((delay_ms / 3).clamp(500, 10_000));
    timer.start(slint::TimerMode::Repeated, check_interval, move || {
        let should_evict = {
            let borrowed = holder.borrow();
            let Some(sec) = borrowed.as_ref() else {
                idle_since.set(None);
                return;
            };
            let has_active_bg = svc
                .state
                .lock()
                .map(|g| {
                    g.active_install_cancel.is_some()
                        || !g.active_installs.is_empty()
                        || g.auth_cancel.is_some()
                        || !g.console_buffers.is_empty()
                })
                .unwrap_or(true);
            let has_visible_dialog = {
                let themes = tb.inner.borrow();
                themes
                    .confirm_dialog
                    .as_ref()
                    .and_then(Weak::upgrade)
                    .is_some_and(|w| w.window().is_visible())
                    || themes
                        .text_input_dialog
                        .as_ref()
                        .and_then(Weak::upgrade)
                        .is_some_and(|w| w.window().is_visible())
                    || themes
                        .server_dialog
                        .as_ref()
                        .and_then(Weak::upgrade)
                        .is_some_and(|w| w.window().is_visible())
            };
            if sec.has_any_visible_window() || has_visible_dialog || has_active_bg {
                idle_since.set(None);
                false
            } else {
                let start = idle_since.get().unwrap_or_else(|| {
                    let now = Instant::now();
                    idle_since.set(Some(now));
                    now
                });
                start.elapsed().as_millis() as u64 >= delay_ms
            }
        };
        if should_evict {
            idle_since.set(None);
            let settings = holder.borrow().as_ref().map(|set| set.settings.as_weak());
            *holder.borrow_mut() = None;
            if settings.and_then(|weak| weak.upgrade()).is_none() {
                crate::startup_diagnostics::log_memory_snapshot("settings_component_destroyed");
            }
            if let Some(main_win) = mw.upgrade() {
                wire_main_lazy_entry_points(&Rc::new(main_win), &holder, &tb, &svc, started_at);
            }
            crate::startup_diagnostics::log_memory_snapshot("secondary_windows_evicted_idle");
        }
    });
    Some(timer)
}

fn run_window_lifecycle_benchmark(
    main_window: Rc<MainWindow>,
    secondary_holder: Rc<std::cell::RefCell<Option<SecondaryWindowSet>>>,
    theme_broadcaster: ThemeBroadcaster,
    services: Services,
    started_at: Instant,
    total_cycles: usize,
) {
    let step = Rc::new(std::cell::Cell::new(0usize));
    let timer = Rc::new(slint::Timer::default());
    let timer_ref = Rc::downgrade(&timer);
    let step_ref = Rc::clone(&step);
    let total_steps = total_cycles * 2 + 4;
    crate::startup_diagnostics::log_memory_snapshot("bench_start");
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(250),
        move || {
            let s = step_ref.get();
            step_ref.set(s + 1);
            if s < total_cycles * 2 {
                let cycle = s / 2 + 1;
                if s.is_multiple_of(2) {
                    // Exercita diretamente os callbacks reais da MainWindow (incluindo o caminho lazy
                    // no 1º ciclo e após evicção), garantindo ausência de reentrância de callbacks.
                    match cycle % 4 {
                        1 => main_window.invoke_settings_clicked(),
                        2 => main_window.invoke_add_instance_clicked(SharedString::new()),
                        3 => main_window.invoke_accounts_clicked(),
                        _ if cycle.is_multiple_of(8) => {
                            main_window.invoke_open_console_clicked("benchmark".into())
                        }
                        _ => main_window.invoke_request_add_offline_account_dialog(),
                    }
                } else {
                    if let Some(sec) = secondary_holder.borrow().as_ref() {
                        if sec.settings.window().is_visible() {
                            request_global_settings_close(&sec.settings);
                        }
                        if sec.add_offline_account.window().is_visible() {
                            window_sizes::hide(sec.add_offline_account.window());
                        }
                    }
                    if let Some(console) = visible_console() {
                        console.invoke_close_requested();
                    }
                    let add = ADD_INSTANCE
                        .with(|slot| slot.borrow().as_ref().map(|session| session.0.as_weak()));
                    if let Some(add) = add.and_then(|weak| weak.upgrade())
                        && add.window().is_visible()
                    {
                        add.invoke_cancel_clicked();
                    }
                    if cycle == 1 || cycle == total_cycles / 2 || cycle == total_cycles {
                        crate::startup_diagnostics::log_memory_snapshot(if cycle == 1 {
                            "bench_cycle_1_closed"
                        } else if cycle == total_cycles {
                            "bench_cycle_last_closed"
                        } else {
                            "bench_cycle_mid_closed"
                        });
                    }
                }
            } else if s == total_cycles * 2 {
                *secondary_holder.borrow_mut() = None;
                wire_main_lazy_entry_points(
                    &main_window,
                    &secondary_holder,
                    &theme_broadcaster,
                    &services,
                    started_at,
                );
                crate::startup_diagnostics::log_memory_snapshot("bench_after_evict");
            } else if s == total_cycles * 2 + 1 {
                // Reabre Settings via callback lazy APÓS evicção completa para validar re-inicialização limpa.
                main_window.invoke_settings_clicked();
            } else if s == total_cycles * 2 + 2 {
                if let Some(sec) = secondary_holder.borrow().as_ref() {
                    request_global_settings_close(&sec.settings);
                }
                crate::startup_diagnostics::log_memory_snapshot("bench_after_reopen_post_evict");
            } else if s >= total_steps {
                if let Some(timer) = timer_ref.upgrade() {
                    timer.stop();
                }
                let _ = slint::quit_event_loop();
            }
        },
    );
    BENCH_TIMER.with(|slot| *slot.borrow_mut() = Some(timer));
}

fn schedule_secondary_windows(
    window: &slint::Window,
    label: &'static str,
    started_at: Instant,
    runtime: &Handle,
    initialize: impl FnOnce() + 'static,
) {
    use crate::startup_diagnostics::monitor;
    let pending = Rc::new(std::cell::RefCell::new(Some(initialize)));
    let after_frame = Rc::clone(&pending);
    let frame_runtime = runtime.clone();
    let notifier = window.set_rendering_notifier(move |state, _| {
        if matches!(state, slint::RenderingState::AfterRendering)
            && let Some(initialize) = after_frame.borrow_mut().take()
        {
            info!(
                "[startup] +{:>5}ms | FIRST_FRAME_RENDERED ({label})",
                started_at.elapsed().as_millis()
            );
            monitor(&frame_runtime, label, true, started_at);
            slint::Timer::single_shot(std::time::Duration::ZERO, initialize);
        }
    });
    // O renderizador por software não oferece notificações de frame.
    if notifier.is_err()
        && let Some(initialize) = pending.borrow_mut().take()
    {
        let runtime = runtime.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            monitor(&runtime, label, false, started_at);
            initialize();
        });
    }
}

fn display_version() -> &'static str {
    crab_launcher::core::version::display_launcher_version()
}

fn launcher_notices() -> slint::StyledText {
    const NOTICES: &str = include_str!("../../THIRD_PARTY_NOTICES.md");

    // O StyledText do Slint não aceita títulos nem regras horizontais do Markdown.
    let mut markdown = String::with_capacity(NOTICES.len());
    for line in NOTICES.lines() {
        if line == "---" {
            continue;
        }
        if let Some(heading) = line.strip_prefix("## ").or_else(|| line.strip_prefix("# ")) {
            markdown.push_str("**");
            markdown.push_str(heading);
            markdown.push_str("**");
        } else {
            markdown.push_str(line);
        }
        markdown.push('\n');
    }

    slint::StyledText::from_markdown(&markdown).unwrap_or_else(|error| {
        tracing::warn!("Could not format third-party notices: {error}");
        slint::StyledText::from_plain_text(NOTICES)
    })
}

fn wire_launcher_about(main: &MainWindow, themes: &ThemeBroadcaster, rt: &Handle) {
    let parent = main.as_weak();
    let notices_rt = rt.clone();
    let rt = rt.clone();
    let open_github = move || {
        let parent = parent.clone();
        rt.spawn_blocking(move || {
            if let Err(error) = open::that("https://github.com/CrabMCC/CrabMC") {
                tracing::warn!("Could not open CrabMC's repository: {error}");
                set_status(&parent, "Could not open the GitHub repository.");
            }
        });
    };
    main.on_open_launcher_github(open_github.clone());

    let parent = main.as_weak();
    let themes = themes.clone();
    let dialog = DialogSlot::<AboutLauncherWindow>::default();
    main.on_open_launcher_about(move || {
        let Some(main) = parent.upgrade() else { return };
        let current = dialog.borrow().as_ref().map(|session| session.0.as_weak());
        if let Some(window) = current.and_then(|weak| weak.upgrade())
            && window_positioning::present_if_visible(window.window())
        {
            return;
        }
        {
            let window = match AboutLauncherWindow::new() {
                Ok(window) => window,
                Err(error) => {
                    tracing::warn!("Could not create About CrabMC: {error}");
                    apply_main_status(&main, "Could not open About CrabMC.");
                    return;
                }
            };
            themes.apply_cached_to_theme(&window.global::<Theme>(), false);
            themes.inner.borrow_mut().about_launcher = Some(window.as_weak());
            window_sizes::remember(window.window(), "about-launcher");
            window.set_version(display_version().into());
            window.set_license("GPL-3.0-only".into());
            window.set_license_text(include_str!("../../LICENSE").into());
            window.set_build_date(env!("CRAB_BUILD_DATE").into());
            window.set_release_channel(localization::message(env!("CRAB_RELEASE_CHANNEL")));
            let qt_ver = crab_launcher::platform::desktop_bridge::qt_runtime_version();
            window.set_qt_version(qt_ver.into());
            let tech = if qt_ver != "Unavailable" && qt_ver != "Unknown" {
                format!("Rust + Slint + Qt {qt_ver}")
            } else {
                "Rust + Slint".to_string()
            };
            window.set_technologies(tech.into());
            window.set_notices(launcher_notices());
            window.on_open_github(open_github.clone());
            let qt_rt = notices_rt.clone();
            window.on_open_qt_licensing(move || {
                qt_rt.spawn_blocking(move || {
                    if let Err(error) = open::that("https://www.qt.io/licensing/") {
                        tracing::warn!("Could not open Qt licensing page: {error}");
                    }
                });
            });
            let rt = notices_rt.clone();
            window.on_open_notice_link(move |url| {
                rt.spawn_blocking(move || {
                    if let Err(error) = open::that(url.as_str()) {
                        tracing::warn!("Could not open a third-party notice link: {error}");
                    }
                });
            });
            let weak = window.as_weak();
            let slot = Rc::downgrade(&dialog);
            window.on_close_clicked(move || {
                if let (Some(window), Some(slot)) = (weak.upgrade(), slot.upgrade()) {
                    close_dialog(&window, &slot, "about_component_destroyed");
                }
            });
            let weak = window.as_weak();
            window.window().on_close_requested(move || {
                if let Some(window) = weak.upgrade() {
                    window.invoke_close_clicked();
                }
                slint::CloseRequestResponse::KeepWindowShown
            });
            *dialog.borrow_mut() = Some(DialogSession(window.clone_strong()));
            window_positioning::show_modal_over(window.window(), main.window(), 480.0, 468.0);
        }
    });
}

fn configure_main_window(
    main_window: &MainWindow,
    cfg: &LauncherConfig,
    theme_broadcaster: &ThemeBroadcaster,
    svc: &Services,
    selected_id: Option<&str>,
) {
    use slint::private_unstable_api::re_exports::{ChangeTracker, WindowInner};

    wire_instance_selection(main_window, svc);
    let main_close_weak = main_window.as_weak();
    main_window.window().on_close_requested(move || {
        if let Some(mw) = main_close_weak.upgrade() {
            window_sizes::capture_window(mw.window());
        }
        request_shutdown();
        slint::CloseRequestResponse::HideWindow
    });

    thread_local! {
        static AMBIENT_ACTIVATION: ChangeTracker = ChangeTracker::default();
    }
    let occluded = Rc::new(std::cell::Cell::new(false));
    AMBIENT_ACTIVATION.with(|tracker| {
        tracker.init(
            (main_window.as_weak(), occluded.clone()),
            |(weak, _)| {
                weak.upgrade()
                    .is_some_and(|main| WindowInner::from_pub(main.window()).active())
            },
            |(weak, occluded), active| {
                if let Some(main) = weak.upgrade() {
                    main.set_ambient_active(
                        *active && main.window().is_visible() && !occluded.get(),
                    );
                }
            },
        );
    });
    let weak = main_window.as_weak();
    window_sizes::remember_with_observer(main_window.window(), "main", move |window, event| {
        use slint::winit_030::winit::event::WindowEvent;
        if let WindowEvent::Occluded(value) = event {
            occluded.set(*value);
            if let Some(main) = weak.upgrade() {
                main.set_ambient_active(
                    !value && window.is_visible() && WindowInner::from_pub(window).active(),
                );
            }
        }
    });
    crab_launcher::services::http::update_active_proxy(
        &cfg.proxy,
        crab_launcher::core::proxy_credentials::get_proxy_password(),
    );
    theme_broadcaster.set_main(main_window.as_weak());
    if let Some(active_theme) = svc
        .state
        .lock()
        .ok()
        .and_then(|g| {
            g.themes
                .iter()
                .find(|t| t.id == cfg.appearance.theme_id)
                .cloned()
        })
        .or_else(|| {
            svc.state
                .lock()
                .ok()
                .and_then(|g| g.themes.first().cloned())
        })
    {
        theme_broadcaster.apply(&active_theme);
    }
    theme_broadcaster.apply_font(cfg.appearance.interface_font);
    theme_broadcaster.apply_icon_pack(&cfg.appearance.icon_pack_id);
    theme_broadcaster.apply_visual_effects(
        cfg.appearance.enable_ui_animations,
        cfg.appearance.enable_blur_effects,
        cfg.appearance.enable_glass_overlays,
        cfg.appearance.enable_hover_outlines,
        cfg.appearance.enable_hover_gradients,
        cfg.appearance.enable_theme_wallpapers,
        cfg.appearance.wallpaper_opacity,
    );
    theme_broadcaster.apply_tooltips_prefs(
        cfg.appearance.enable_tooltips,
        cfg.appearance.tooltips_rounded_corners,
    );
    theme_broadcaster.apply_context_menu_prefs(
        cfg.appearance.show_context_menu_icons,
        cfg.appearance.show_context_menu_shortcuts,
        cfg.appearance.context_menu_rounded_corners,
    );
    theme_broadcaster.apply_label_rounded_corners(cfg.appearance.label_rounded_corners);

    main_window.set_app_version(display_version().into());
    main_window.set_show_status_bar(cfg.appearance.show_status_bar);
    main_window.set_status_bar_show_instance_info(cfg.appearance.status_bar_show_instance_info);
    main_window.set_status_bar_show_playtime(cfg.appearance.status_bar_show_playtime);
    main_window.set_status_bar_show_last_played(cfg.appearance.status_bar_show_last_played);
    main_window.set_show_news_toolbar(cfg.appearance.show_news_toolbar);
    main_window.set_show_toolbar_labels(cfg.appearance.show_toolbar_labels);
    main_window.set_compact_toolbar(cfg.appearance.compact_toolbar);
    main_window.set_toolbar_position(SharedString::from(cfg.layout.toolbar_position.as_str()));
    main_window.set_sidebar_position(SharedString::from(cfg.layout.sidebar_position.as_str()));
    main_window
        .set_status_bar_position(SharedString::from(cfg.layout.status_bar_position.as_str()));
    main_window.set_news_toolbar_position(SharedString::from(
        cfg.layout.news_toolbar_position.as_str(),
    ));
    apply_grid_appearance(main_window, cfg);
    refresh_main_ui(main_window, &svc.state, selected_id);
    apply_main_status(main_window, "Ready");
}

fn spawn_background_startup_tasks(
    services: &Services,
    main_holder: &Rc<std::cell::RefCell<Option<Rc<MainWindow>>>>,
    cfg_snapshot: LauncherConfig,
    config_needs_persist: bool,
    started_at: Instant,
) {
    use crate::startup_diagnostics::stage;
    let main_weak_opt = main_holder.borrow().as_ref().map(|m| m.as_weak());

    // 1. Diretórios base, persistência inicial/migrada de config.json e integração desktop Linux
    {
        let svc = services.clone();
        let cfg = cfg_snapshot.clone();
        services.rt.spawn(
            async move {
                if let Err(err) = ensure_base_directories(&svc.paths).await {
                    error!("Failed to initialize base directories: {err}");
                }
                if config_needs_persist && let Err(err) = save_config(&svc.paths, &cfg).await {
                    tracing::warn!("Failed to persist initial/migrated config.json: {err}");
                }
                let _ = tokio::task::spawn_blocking(|| {
                    let _ = crab_launcher::platform::desktop::ensure_linux_desktop_integration(
                        include_bytes!("../../package/linux/org.crablauncher.Crab.png"),
                        include_bytes!("../resources/branding/app-icons/logo-icon.svg"),
                    );
                })
                .await;
            }
            .instrument(stage("bg.prepare_directories_and_desktop")),
        );
    }

    // 2. Catálogo completo de temas (14+ temas oficiais + customizados) em background
    {
        let svc = services.clone();
        services.rt.spawn(
            async move {
                let themes_dir = svc.paths.themes_dir();
                if let Ok(themes) =
                    tokio::task::spawn_blocking(move || discover_and_load_themes(&themes_dir)).await
                {
                    if let Ok(mut guard) = svc.state.lock() {
                        guard.themes = themes;
                        guard.themes_loaded = true;
                    }
                    let state = svc.state.clone();
                    let _ = svc.settings_window().upgrade_in_event_loop(move |win| {
                        if win.window().is_visible() {
                            populate_themes_list(&win, &state);
                        }
                    });
                }
            }
            .instrument(stage("bg.discover_themes")),
        );
    }

    // 3. Avatares de contas em cache (sem bloquear o primeiro frame)
    {
        let svc = services.clone();
        let main_weak = main_weak_opt.clone();
        services.rt.spawn(
            async move {
                reload_account_state(&svc).await;
                update_account_avatar_views(svc.clone(), main_weak.clone());
                if svc.account_manager.refresh_cached_avatars().await {
                    reload_account_state(&svc).await;
                    update_account_avatar_views(svc, main_weak);
                }
            }
            .instrument(stage("bg.load_local_account_avatars")),
        );
    }

    // 4. Detecção de capacidades do sistema (GPU, Vulkan, GameMode -s, MangoHud, resolução) em background
    {
        services
            .rt
            .spawn_blocking(crab_launcher::core::service_credentials::init_from_keyring);
    }
    {
        let svc = services.clone();
        services.rt.spawn(
            async move {
                let t = Instant::now();
                let result = tokio::task::spawn_blocking(|| {
                    let caps =
                        stage("bg.probe_system_capabilities").in_scope(detect_system_capabilities);
                    let native_res = stage("bg.probe_monitor_resolution")
                        .in_scope(detect_native_monitor_resolution);
                    (caps, native_res)
                })
                .await;
                if let Ok((caps, native_res)) = result {
                    info!(
                        "[startup] +{:>5}ms | step={:>4}ms | bg detect_system_capabilities",
                        started_at.elapsed().as_millis(),
                        t.elapsed().as_millis()
                    );
                    if let Ok(mut guard) = svc.state.lock() {
                        guard.capabilities = caps.clone();
                        guard.capabilities_ready = true;
                        guard.native_resolution = native_res;
                    }
                    let sw_weak = svc.settings_window();
                    let _ = slint::invoke_from_event_loop(move || {
                        let _update = stage("ui.apply_system_capabilities").entered();
                        if let Some(sw) = sw_weak.upgrade().filter(|sw| sw.window().is_visible()) {
                            apply_capabilities_to_settings(&sw, &caps);
                        }
                    });
                }
            }
            .instrument(stage("bg.system_profile")),
        );
    }

    // 5. Detecção de instalações Java em background (nunca bloqueia a exibição da UI)
    {
        let svc = services.clone();
        let custom_paths = cfg_snapshot.java.custom_paths.clone();
        services.rt.spawn(
            async move {
                let t = Instant::now();
                let runtimes = discover_java_runtimes(&svc.paths, &custom_paths).await;
                let count = runtimes.len();
                info!(
                "[startup] +{:>5}ms | step={:>4}ms | bg discover_java_runtimes ({count} runtimes)",
                started_at.elapsed().as_millis(),
                t.elapsed().as_millis()
            );
                if let Ok(mut guard) = svc.state.lock() {
                    guard.java_runtimes = runtimes;
                    guard.java_discovery_done = true;
                }
                let sw_weak = svc.settings_window();
                let svc_ui = svc.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let _update = stage("ui.apply_java_discovery").entered();
                    if let Some(sw) = sw_weak.upgrade()
                        && sw.window().is_visible() {
                            populate_java_list(&sw, &svc_ui.state);
                        }
                    SETUP_WIN.with(|cell| {
                        if let Some(setup) = cell.borrow().as_ref().and_then(|w| w.upgrade())
                            && setup.window().is_visible() && setup.get_current_step() >= 3 {
                                setup_ui::sync_setup_window(&setup, &svc_ui);
                            }
                    });
                });
            }
            .instrument(stage("bg.java_discovery")),
        );
    }
}

fn wire_independent_add_entry(
    main_window: &Rc<MainWindow>,
    secondary_holder: &Rc<std::cell::RefCell<Option<SecondaryWindowSet>>>,
    themes: &ThemeBroadcaster,
    svc: &Services,
    started_at: Instant,
) {
    let main_weak = main_window.as_weak();
    let holder = Rc::downgrade(secondary_holder);
    let factory_themes = themes.clone();
    let factory_services = svc.clone();
    let icon_picker: SelectIconWindowFactory = Rc::new(move || {
        let main = Rc::new(main_weak.upgrade()?);
        let holder = holder.upgrade()?;
        ensure_secondary_windows_initialized(
            &main,
            &holder,
            &factory_themes,
            &factory_services,
            started_at,
        );
        holder
            .borrow()
            .as_ref()
            .map(|windows| Rc::clone(&windows.select_icon))
    });
    ADD_INSTANCE.with(|slot| wire_add_instance_entry(main_window, slot, icon_picker, themes, svc));
}

fn wire_add_instance_entry(
    main_window: &MainWindow,
    slot: &AddInstanceSlot,
    select_icon: SelectIconWindowFactory,
    themes: &ThemeBroadcaster,
    svc: &Services,
) {
    let main_weak = main_window.as_weak();
    let slot = Rc::downgrade(slot);
    let themes = themes.clone();
    let svc = svc.clone();
    main_window.on_add_instance_clicked(move |group_id| {
        let _opening = crate::startup_diagnostics::window_open("Add Instance").entered();
        let (Some(slot), Some(main)) = (slot.upgrade(), main_weak.upgrade()) else {
            return;
        };
        if slot.borrow().is_some() {
            let existing = slot.borrow().as_ref().map(|session| session.0.as_weak());
            if let Some(win) = existing.and_then(|weak| weak.upgrade())
                && !window_positioning::present_if_visible(win.window())
                && win.get_is_creating()
            {
                window_positioning::show_modal_over(win.window(), main.window(), 720.0, 720.0);
            }
            // A hidden, closing session can be replaced immediately.
            if slot
                .borrow()
                .as_ref()
                .is_some_and(|session| session.0.window().is_visible())
            {
                return;
            }
        }
        let add_win = match AddInstanceWindow::new() {
            Ok(win) => win,
            Err(err) => {
                tracing::warn!(%err, "Could not create Add Instance");
                return;
            }
        };
        window_sizes::remember(add_win.window(), "create-instance");
        themes.apply_cached_to_theme(&add_win.global::<Theme>(), true);
        themes.inner.borrow_mut().add = Some(add_win.as_weak());
        wire_add_window_callbacks(&main, &add_win, Rc::clone(&select_icon), &svc);
        modpack_ui::wire(&main, &add_win, &svc, &slot);
        wire_add_instance_group(&add_win, &svc);
        *slot.borrow_mut() = Some(DialogSession(add_win.clone_strong()));
        let already_loaded = svc.state.lock().map(|g| g.manifest_loaded).unwrap_or(false);
        if already_loaded {
            refresh_filtered_versions(&add_win, &svc.state, true);
        } else {
            trigger_manifest_fetch(&main_weak, &add_win.as_weak(), &svc);
        }
        let icons_dir = svc.paths.icons_dir();
        let mut group_opts = vec![DropdownOption {
            id: SharedString::new(),
            label: localization::message("Ungrouped"),
            detail: SharedString::new(),
            icon: Image::default(),
            has_icon: false,
            enabled: true,
        }];
        if let Ok(g) = svc.state.lock() {
            for gr in &g.groups {
                let (icon, has_icon) =
                    load_instance_icon_image(gr.icon_key.as_deref(), Some(&icons_dir));
                group_opts.push(DropdownOption {
                    id: SharedString::from(&gr.id),
                    label: SharedString::from(&gr.name),
                    detail: SharedString::new(),
                    icon,
                    has_icon,
                    enabled: true,
                });
            }
        }
        let selected = group_opts
            .iter()
            .find(|option| option.id == group_id)
            .unwrap_or(&group_opts[0]);
        add_win.set_selected_group_id(selected.id.clone());
        add_win.set_selected_group_label(if selected.id.is_empty() {
            SharedString::new()
        } else {
            selected.label.clone()
        });
        add_win.set_group_name_edited(false);
        add_win.set_group_options(ModelRc::from(Rc::new(VecModel::from(group_opts))));
        window_positioning::show_modal_over(add_win.window(), main.window(), 720.0, 720.0);
    });
}

fn wire_add_instance_group(win: &AddInstanceWindow, svc: &Services) {
    // AddInstanceWindow -> Group dropdown
    {
        let aw = win.as_weak();
        let svc = svc.clone();
        win.on_group_selected(move |gid| {
            if let Some(window) = aw.upgrade() {
                let label = svc
                    .state
                    .lock()
                    .ok()
                    .and_then(|state| {
                        state
                            .groups
                            .iter()
                            .find(|group| group.id == gid.as_str())
                            .map(|group| group.name.clone())
                    })
                    .unwrap_or_default();
                window.set_selected_group_id(gid);
                window.set_selected_group_label(label.into());
                window.set_group_name_edited(false);
            }
        });
    }
}

fn close_dialog<T: ComponentHandle + 'static>(
    win: &T,
    slot: &DialogSlot<T>,
    destroyed_event: &'static str,
) {
    window_sizes::hide_for_disposal(win.window());
    discard_dialog_if_hidden(win, slot, destroyed_event);
}

fn discard_dialog_if_hidden<T: ComponentHandle + 'static>(
    win: &T,
    slot: &DialogSlot<T>,
    destroyed_event: &'static str,
) {
    let window = win.as_weak();
    let slot = Rc::downgrade(slot);
    let _ = slint::spawn_local(async move {
        let (Some(slot), Some(win)) = (slot.upgrade(), window.upgrade()) else {
            return;
        };
        let current = slot
            .borrow()
            .as_ref()
            .is_some_and(|session| std::ptr::eq(session.0.window(), win.window()));
        if current && !win.window().is_visible() {
            slint::private_unstable_api::re_exports::WindowInner::from_pub(win.window())
                .close_all_popups();
            slot.borrow_mut().take();
            drop(win);
            if window.upgrade().is_none() {
                crate::startup_diagnostics::log_memory_snapshot(destroyed_event);
            } else {
                tracing::warn!(destroyed_event, "Dialog component retained after close");
            }
        }
    });
}

// Selection only needs the main model. Keep these handlers through secondary teardown.
fn wire_instance_selection(main_window: &MainWindow, svc: &Services) {
    let main_weak = main_window.as_weak();
    main_window.on_select_adjacent_instance(move |direction| {
        let Some(window) = main_weak.upgrade() else {
            return;
        };
        let visible: Vec<_> = if window.get_has_groups() {
            window
                .get_group_sections()
                .iter()
                .filter(|section| !section.collapsed)
                .flat_map(|section| {
                    section
                        .instances
                        .iter()
                        .map(|item| item.id)
                        .collect::<Vec<_>>()
                })
                .collect()
        } else {
            window.get_instances().iter().map(|item| item.id).collect()
        };
        let selected = window.get_selected_instance_id();
        let next = match visible.iter().position(|id| id == &selected) {
            Some(index) if direction > 0 => visible.get(index + 1),
            Some(index) => index.checked_sub(1).and_then(|index| visible.get(index)),
            None if direction > 0 => visible.first(),
            None => visible.last(),
        };
        if let Some(id) = next {
            window.invoke_select_instance(id.clone());
        }
        window.invoke_focus_shortcuts();
    });
    let main_weak = main_window.as_weak();
    main_window.on_navigate_instance_grid(move |direction, columns| {
        let Some(window) = main_weak.upgrade() else {
            return;
        };
        let cols = columns.max(1) as usize;
        let mut rows: Vec<Vec<String>> = Vec::new();
        if window.get_has_groups() {
            for section in window.get_group_sections().iter() {
                if section.collapsed {
                    continue;
                }
                let ids: Vec<String> = section.instances.iter().map(|i| i.id.to_string()).collect();
                for chunk in ids.chunks(cols) {
                    rows.push(chunk.to_vec());
                }
            }
        } else {
            let ids: Vec<String> = window
                .get_instances()
                .iter()
                .map(|i| i.id.to_string())
                .collect();
            for chunk in ids.chunks(cols) {
                rows.push(chunk.to_vec());
            }
        }
        let selected = window.get_selected_instance_id().to_string();
        if let Some(target_id) = navigate_instance_grid_target(&rows, &selected, direction.as_str())
        {
            window.invoke_select_instance(SharedString::from(target_id));
        }
        window.invoke_focus_shortcuts();
    });
    let main_weak = main_window.as_weak();
    let svc = svc.clone();
    let timer = slint::Timer::default();
    main_window.on_select_instance(move |id| {
        let id_str = id.to_string();
        if let Ok(mut guard) = svc.state.lock() {
            guard.config.last_selected_instance = Some(id_str.clone());
        }
        if let Some(win) = main_weak.upgrade() {
            refresh_selection_ui(&win, &svc.state, Some(&id_str));
            win.invoke_focus_shortcuts();
        }
        let svc = svc.clone();
        timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(140),
            move || {
                let svc = svc.clone();
                svc.rt.clone().spawn(async move {
                    let config = svc.state.lock().ok().map(|state| state.config.clone());
                    if let Some(config) = config
                        && let Err(err) = save_config(&svc.paths, &config).await
                    {
                        tracing::warn!(%err, "Could not save the selected instance");
                    }
                });
            },
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn wire_main_callbacks(
    main_window: &MainWindow,
    settings_window: &Rc<SettingsWindow>,
    edit_window: &Rc<EditInstanceWindow>,
    change_group_window: &Rc<ChangeGroupWindow>,
    launch_summary_window: &Rc<LaunchSummaryWindow>,
    select_icon_window: &Rc<SelectIconWindow>,
    svc: &Services,
) {
    // Toolbar Context Menu Preferences (persiste imediatamente em config.json)
    {
        let svc = svc.clone();
        main_window.on_toolbar_prefs_changed(
            move |show_status_bar, show_news_toolbar, show_labels, compact| {
                let cfg_opt = svc.state.lock().ok().map(|mut g| {
                    g.config.appearance.show_status_bar = show_status_bar;
                    g.config.appearance.show_news_toolbar = show_news_toolbar;
                    g.config.appearance.show_toolbar_labels = show_labels;
                    g.config.appearance.compact_toolbar = compact;
                    g.config.clone()
                });
                if let Some(cfg) = cfg_opt {
                    let paths = svc.paths.clone();
                    svc.rt.spawn(async move {
                        let _ = save_config(&paths, &cfg).await;
                    });
                }
            },
        );
    }

    // Layout Customization Mode persistence (independente dos temas)
    {
        let svc = svc.clone();
        main_window.on_layout_saved(move |tb_pos, sb_pos, st_pos, news_pos| {
            let cfg_opt = svc.state.lock().ok().map(|mut g| {
                g.config.layout.toolbar_position = ToolbarPosition::from_str_opt(&tb_pos);
                g.config.layout.sidebar_position = SidebarPosition::from_str_opt(&sb_pos);
                g.config.layout.status_bar_position = StatusBarPosition::from_str_opt(&st_pos);
                g.config.layout.news_toolbar_position = StatusBarPosition::from_str_opt(&news_pos);
                g.config.clone()
            });
            if let Some(cfg) = cfg_opt {
                let paths = svc.paths.clone();
                svc.rt.spawn(async move {
                    let _ = save_config(&paths, &cfg).await;
                });
            }
        });
    }

    // Settings
    {
        let settings_win = Rc::downgrade(settings_window);
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_settings_clicked(move || {
            let Some(settings_win) = settings_win.upgrade() else {
                return;
            };
            let _opening = crate::startup_diagnostics::window_open("Settings").entered();
            if window_positioning::present_if_visible(settings_win.window()) {
                return;
            }
            settings_win.set_content_mounted(true);
            settings_win.set_active_tab(0);
            populate_settings_window(&settings_win, &svc.state);
            sync_settings_accounts_ui(&settings_win, &svc);
            sync_settings_icon_packs_ui_async(&settings_win, &svc);
            match main_weak.upgrade() {
                Some(p) => {
                    window_positioning::show_modal_over(
                        settings_win.window(),
                        p.window(),
                        820.0,
                        720.0,
                    );
                }
                _ => {
                    let _ = settings_win.show();
                }
            }
        });
    }

    // Manage Accounts (abre diretamente Settings -> Accounts)
    {
        let settings_win = Rc::downgrade(settings_window);
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_accounts_clicked(move || {
            let Some(settings_win) = settings_win.upgrade() else {
                return;
            };
            let _opening = crate::startup_diagnostics::window_open("Settings: Accounts").entered();
            if window_positioning::present_if_visible(settings_win.window()) {
                settings_win.set_active_tab(6);
                sync_settings_accounts_ui(&settings_win, &svc);
                return;
            }
            settings_win.set_content_mounted(true);
            settings_win.set_active_tab(6);
            populate_settings_window(&settings_win, &svc.state);
            sync_settings_accounts_ui(&settings_win, &svc);
            sync_settings_icon_packs_ui_async(&settings_win, &svc);
            match main_weak.upgrade() {
                Some(p) => {
                    window_positioning::show_modal_over(
                        settings_win.window(),
                        p.window(),
                        820.0,
                        720.0,
                    );
                }
                _ => {
                    let _ = settings_win.show();
                }
            }
        });
    }

    // Open System Folder (menu Folders da toolbar)
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_open_system_folder(move |key| {
            let dir = match key.as_str() {
                "launcher" => svc.paths.data_dir.clone(),
                "instances" => svc.paths.instances_dir(),
                "libraries" => svc.paths.libraries_dir(),
                "assets" => svc.paths.assets_dir(),
                "runtimes" => svc.paths.runtimes_dir(),
                "instance-icons" => svc.paths.icons_dir(),
                "icon-packs" => svc.paths.icon_packs_dir(),
                "downloads" => svc.paths.downloads_dir(),
                "mods-cache" => svc.paths.mods_cache_dir(),
                "themes" => svc.paths.themes_dir(),
                "logs" => svc.paths.logs_dir(),
                _ => svc.paths.data_dir.clone(),
            };
            let main_weak = main_weak.clone();
            svc.rt.spawn_blocking(move || {
                let result = std::fs::create_dir_all(&dir)
                    .map_err(|err| err.to_string())
                    .and_then(|()| open_in_file_manager(&dir).map_err(|err| err.to_string()));
                if let Err(err) = result {
                    set_status(&main_weak, format!("Failed to open folder: {err}"));
                }
            });
        });
    }

    // Select Account (menu suspenso Account Selector da toolbar)
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_select_account(move |id| {
            let id_str = id.to_string();
            let focus_weak = main_weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(main) = focus_weak.upgrade() {
                    main.invoke_focus_shortcuts();
                }
            });
            let main_weak = main_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let result = svc.account_manager.set_default_account(&id_str).await;
                if let Err(error) = &result {
                    set_status(&main_weak, error.to_string());
                }
                let settings = svc.settings_window();
                publish_account_change(svc, main_weak, settings, result.map(|_| String::new()))
                    .await;
            });
        });
    }

    // Create Offline Account
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_create_offline_account(move |username| {
            let raw = username.to_string();
            let main_weak = main_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                match svc.account_manager.create_offline_account(&raw).await {
                    Ok(created) => {
                        reload_account_state(&svc).await;
                        let state = svc.state.clone();
                        let uname = created.username;
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(main) = main_weak.upgrade() {
                                main.set_show_offline_account_dialog(false);
                                main.set_offline_account_error(SharedString::new());
                                update_active_account_label(&main, &state);
                                apply_main_status(
                                    &main,
                                    format!("Added offline account '{uname}'."),
                                );
                            }
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(main) = main_weak.upgrade() {
                                main.set_offline_account_error(SharedString::from(msg));
                            }
                        });
                    }
                }
            });
        });
    }

    // Refresh instances
    {
        let main_weak = main_window.as_weak();
        let svc_refresh = svc.clone();
        main_window.on_refresh_instances_clicked(move || {
            let main_weak = main_weak.clone();
            let svc = svc_refresh.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let reloaded = svc.instance_manager.list_instances().await;
                match reloaded {
                    Ok(instances) => {
                        if let Ok(mut guard) = svc.state.lock() {
                            guard.instances = instances;
                        }
                        let state = svc.state.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(main) = main_weak.upgrade() {
                                let selected = main.get_selected_instance_id().to_string();
                                refresh_main_ui(
                                    &main,
                                    &state,
                                    (!selected.is_empty()).then_some(selected.as_str()),
                                );
                                apply_main_status(&main, "Instances refreshed.");
                                main.invoke_focus_shortcuts();
                            }
                        });
                    }
                    Err(err) => {
                        let msg = format!("Failed to refresh instances: {err}");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(main) = main_weak.upgrade() {
                                apply_main_status(&main, msg);
                                main.invoke_focus_shortcuts();
                            }
                        });
                    }
                }
            });
        });
    }

    // Launch Instance
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_launch_instance_clicked(move |id| {
            start_launch_flow(&main_weak, &svc, id.to_string());
        });
    }

    // Launch As (one-shot com conta escolhida sem alterar conta global nem override da instância)
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_launch_as_clicked(move |id, account_id| {
            start_launch_flow_with_mode(
                &main_weak,
                &svc,
                id.to_string(),
                false,
                LaunchMode::AsAccount(account_id.to_string()),
            );
        });
    }

    // Launch Demo (ativa modo Demo oficial do Minecraft com `--demo` / `is_demo_user`)
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_launch_demo_clicked(move |id| {
            start_launch_flow_with_mode(&main_weak, &svc, id.to_string(), false, LaunchMode::Demo);
        });
    }
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_launch_with_jprofiler_clicked(move |id| {
            start_launch_flow_with_mode(
                &main_weak,
                &svc,
                id.to_string(),
                false,
                LaunchMode::WithProfiler(crab_launcher::core::tools::ProfilerKind::JProfiler),
            );
        });
    }
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_launch_with_visualvm_clicked(move |id| {
            start_launch_flow_with_mode(
                &main_weak,
                &svc,
                id.to_string(),
                false,
                LaunchMode::WithProfiler(crab_launcher::core::tools::ProfilerKind::VisualVm),
            );
        });
    }

    // Stop Game (respeita Confirm Before Stopping Minecraft)
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_stop_instance_clicked(move |id| {
            let id_str = id.to_string();
            let (confirm, name) = svc
                .state
                .lock()
                .ok()
                .map(|g| {
                    let inst_name = g
                        .instances
                        .iter()
                        .find(|i| i.id == id_str)
                        .map(|i| i.name.clone())
                        .unwrap_or_else(|| "Minecraft".to_string());
                    (g.config.minecraft.confirm_before_stopping, inst_name)
                })
                .unwrap_or((false, "Minecraft".to_string()));

            if confirm {
                if let Some(win) = main_weak.upgrade() {
                    win.set_stop_confirm_instance_id(SharedString::from(id_str));
                    win.set_stop_confirm_instance_name(SharedString::from(name));
                    win.set_show_stop_confirm_dialog(true);
                }
            } else if svc.process_manager.stop_instance(&id_str) {
                set_status(&main_weak, "Stopping Minecraft...");
            }
        });
    }

    // Confirm Stop Game
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_confirm_stop_instance(move |id| {
            if svc.process_manager.stop_instance(&id) {
                set_status(&main_weak, "Stopping Minecraft...");
            }
        });
    }

    // View Launch Configuration (usa exatamente os mesmos resolvedores do Launch Engine)
    {
        let ls_win = Rc::downgrade(launch_summary_window);
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_view_launch_config_clicked(move |id| {
            let Some(ls_win) = ls_win.upgrade() else {
                return;
            };
            if populate_launch_summary_window(&ls_win, &svc, &id) {
                match main_weak.upgrade() {
                    Some(p) => {
                        window_positioning::show_centered_over(
                            ls_win.window(),
                            p.window(),
                            640.0,
                            490.0,
                        );
                    }
                    _ => {
                        let _ = ls_win.show();
                    }
                }
            }
        });
    }

    // Install / Repair Instance
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_install_instance_clicked(move |id| {
            start_instance_installation(&main_weak, &svc, id.to_string());
        });
    }

    // Edit Instance
    {
        let edit_win = Rc::downgrade(edit_window);
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_edit_instance_clicked(move |id| {
            let Some(edit_win) = edit_win.upgrade() else {
                return;
            };
            let _opening = crate::startup_diagnostics::window_open("Edit Instance").entered();
            if edit_win.get_instance_id() == id
                && window_positioning::present_if_visible(edit_win.window())
            {
                return;
            }
            let id_str = id.to_string();
            notes_ui::flush_instance_notes(&edit_win, &svc);
            edit_win.set_active_page(0);
            if populate_edit_instance_window(&edit_win, &svc, &id_str) {
                edit_win.set_content_mounted(true);
                match main_weak.upgrade() {
                    Some(p) => {
                        window_positioning::show_modal_over(
                            edit_win.window(),
                            p.window(),
                            980.0,
                            740.0,
                        );
                    }
                    _ => {
                        let _ = edit_win.show();
                    }
                }
            }
        });
    }

    // Change Icon (abre janela dedicada SelectIconWindow para instância existente)
    {
        let si_win = Rc::downgrade(select_icon_window);
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_change_icon_clicked(move |id| {
            let Some(si_win) = si_win.upgrade() else {
                return;
            };
            if let Ok(mut g) = svc.state.lock() {
                g.select_icon_for_add = false;
                g.select_icon_group_id = None;
            }
            if populate_select_icon_window(&si_win, &svc, &id) {
                match main_weak.upgrade() {
                    Some(p) => {
                        window_positioning::show_modal_over(
                            si_win.window(),
                            p.window(),
                            600.0,
                            480.0,
                        );
                    }
                    _ => {
                        let _ = si_win.show();
                    }
                }
            }
        });
    }

    // Change / Remove Group Icon (reutiliza SelectIconWindow)
    {
        let si_win = Rc::downgrade(select_icon_window);
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_change_group_icon_clicked(move |group_id| {
            let Some(si_win) = si_win.upgrade() else {
                return;
            };
            let gid = group_id.to_string();
            let group_info = svc.state.lock().ok().and_then(|mut g| {
                g.select_icon_for_add = false;
                g.select_icon_group_id = Some(gid.clone());
                g.groups
                    .iter()
                    .find(|grp| grp.id == gid)
                    .map(|grp| (grp.name.clone(), grp.icon_key.clone().unwrap_or_default()))
            });
            let Some((group_name, current_key)) = group_info else {
                return;
            };
            si_win.set_search_query(SharedString::new());
            populate_select_icon_window_for_key(&si_win, &svc, "", &group_name, &current_key);
            match main_weak.upgrade() {
                Some(p) => {
                    window_positioning::show_modal_over(si_win.window(), p.window(), 600.0, 480.0);
                }
                _ => {
                    let _ = si_win.show();
                }
            }
        });
    }
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_remove_group_icon_clicked(move |group_id| {
            let gid = group_id.to_string();
            let main_weak = main_weak.clone();
            let svc = svc.clone();
            svc.rt.spawn(async move {
                if let Ok(updated) = svc.group_manager.set_icon_key(&gid, None).await {
                    if let Ok(mut g) = svc.state.lock()
                        && let Some(grp) = g.groups.iter_mut().find(|grp| grp.id == gid)
                    {
                        *grp = updated;
                    }
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(main) = main_weak.upgrade() {
                            refresh_main_ui(&main, &svc.state, None);
                        }
                    });
                }
            });
        });
    }

    // Drag & Drop de instância para outro grupo (ou sem grupo quando group_id == "")
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_move_instance_to_group(move |inst_id, group_id| {
            let id = inst_id.to_string();
            let gid = {
                let s = group_id.to_string();
                if s.is_empty() { None } else { Some(s) }
            };
            let main_weak = main_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                if let Ok(updated) = svc.instance_manager.set_instance_group(&id, gid).await {
                    if let Ok(mut guard) = svc.state.lock()
                        && let Some(item) = guard.instances.iter_mut().find(|i| i.id == id)
                    {
                        *item = updated;
                    }
                    let state = svc.state.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(main) = main_weak.upgrade() {
                            refresh_main_ui(&main, &state, Some(&id));
                        }
                    });
                }
            });
        });
    }

    // Native DnD: reordenar instância manualmente dentro do grupo (ou movendo entre grupos)
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_reorder_instance_manual(
            move |source_id, target_id, target_group_id, insert_after| {
                let src = source_id.to_string();
                let dst = target_id.to_string();
                if src.is_empty() || dst.is_empty() || src == dst {
                    return;
                }
                let gid = {
                    let s = target_group_id.to_string();
                    if s.is_empty() { None } else { Some(s) }
                };
                let main_weak = main_weak.clone();
                let svc = svc.clone();
                let rt = svc.rt.clone();
                rt.spawn(async move {
                    let needs_group_change = svc
                        .state
                        .lock()
                        .ok()
                        .and_then(|g| {
                            g.instances
                                .iter()
                                .find(|i| i.id == src)
                                .map(|i| i.group_id != gid)
                        })
                        .unwrap_or(false);
                    if needs_group_change
                        && let Ok(updated) =
                            svc.instance_manager.set_instance_group(&src, gid).await
                        && let Ok(mut guard) = svc.state.lock()
                        && let Some(item) = guard.instances.iter_mut().find(|i| i.id == src)
                    {
                        *item = updated;
                    }

                    let cfg_to_save = svc.state.lock().ok().and_then(|mut guard| {
                        if guard.config.general.sort_by != InstanceSortBy::Manual {
                            return None;
                        }
                        let all_ids: Vec<String> =
                            guard.instances.iter().map(|i| i.id.clone()).collect();
                        for id in &all_ids {
                            if !guard.config.general.manual_order.contains(id) {
                                guard.config.general.manual_order.push(id.clone());
                            }
                        }
                        let order = &mut guard.config.general.manual_order;
                        if let Some(src_pos) = order.iter().position(|id| id == &src) {
                            let item = order.remove(src_pos);
                            if let Some(dst_pos) = order.iter().position(|id| id == &dst) {
                                let insert_idx = if insert_after { dst_pos + 1 } else { dst_pos };
                                order.insert(insert_idx.min(order.len()), item);
                            } else {
                                order.push(item);
                            }
                        }
                        Some(guard.config.clone())
                    });

                    if let Some(cfg) = cfg_to_save {
                        let _ = save_config(&svc.paths, &cfg).await;
                    }

                    let state = svc.state.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(main) = main_weak.upgrade() {
                            refresh_main_ui(&main, &state, Some(&src));
                        }
                    });
                });
            },
        );
    }

    // Change Group (abre janela dedicada ChangeGroupWindow)
    {
        let cg_win = Rc::downgrade(change_group_window);
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_change_group_clicked(move |id| {
            let Some(cg_win) = cg_win.upgrade() else {
                return;
            };
            if populate_change_group_window(&cg_win, &svc.state, &id) {
                match main_weak.upgrade() {
                    Some(p) => {
                        cg_win.set_instance_icon(p.get_selected_instance_icon());
                        cg_win.set_has_instance_icon(p.get_selected_instance_has_icon());
                        window_positioning::show_modal_over(
                            cg_win.window(),
                            p.window(),
                            420.0,
                            440.0,
                        );
                    }
                    _ => {
                        let _ = cg_win.show();
                    }
                }
            }
        });
    }

    // Cancel Install
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_cancel_install_clicked(move || {
            if let Ok(guard) = svc.state.lock()
                && let Some(id) = &guard.focused_install_id
                && let Some(token) = guard.active_installs.get(id)
            {
                token.cancel();
            }
            set_status(&main_weak, "Cancelling installation...");
        });
    }

    // Open Folder
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_open_folder_clicked(move |id| {
            let id_str = id.to_string();
            let main_weak = main_weak.clone();
            let im = svc.instance_manager.clone();
            svc.rt.spawn(async move {
                match im.instance_folder(&id_str).await {
                    Ok(folder) => {
                        let main_weak_inner = main_weak.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            if let Err(err) = open_in_file_manager(&folder) {
                                set_status(
                                    &main_weak_inner,
                                    format!("Failed to open folder: {err}"),
                                );
                            }
                        })
                        .await;
                    }
                    Err(err) => set_status(&main_weak, format!("Failed to locate folder: {err}")),
                }
            });
        });
    }

    // Delete Instance
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_delete_confirmed(move |id| {
            let id_str = id.to_string();
            let main_weak = main_weak.clone();
            let svc = svc.clone();
            if let Ok(mut guard) = svc.state.lock()
                && let Some(token) = guard.active_installs.remove(&id_str)
            {
                token.cancel();
            }
            svc.process_manager.stop_instance(&id_str);
            svc.rt.spawn(async move {
                match svc.instance_manager.delete_instance(&id_str).await {
                    Ok(()) => {
                        let (next_selected, cfg) = match svc.state.lock() {
                            Ok(mut guard) => {
                                guard.instances.retain(|i| i.id != id_str);
                                let next = guard.instances.first().map(|i| i.id.clone());
                                guard.config.last_selected_instance = next.clone();
                                (next, guard.config.clone())
                            }
                            _ => (None, LauncherConfig::default()),
                        };
                        let _ = save_config(&svc.paths, &cfg).await;
                        let state = svc.state.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = main_weak.upgrade() {
                                refresh_main_ui(&win, &state, next_selected.as_deref());
                                apply_main_status(&win, "Instance deleted");
                            }
                        });
                    }
                    Err(err) => set_status(&main_weak, format!("Failed to delete instance: {err}")),
                }
            });
        });
    }

    // Group Create / Rename
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_group_dialog_confirmed(move |target_id, name| {
            let target = target_id.to_string();
            let name_str = name.to_string();
            let main_weak = main_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = if target.is_empty() {
                    svc.group_manager.create_group(&name_str).await.map(|_| ())
                } else {
                    svc.group_manager
                        .rename_group(&target, &name_str)
                        .await
                        .map(|_| ())
                };
                match res {
                    Ok(()) => {
                        let groups = svc.group_manager.load().await;
                        let selected = svc.state.lock().ok().and_then(|mut g| {
                            g.groups = groups;
                            g.config.last_selected_instance.clone()
                        });
                        let state = svc.state.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = main_weak.upgrade() {
                                refresh_main_ui(&win, &state, selected.as_deref());
                            }
                        });
                    }
                    Err(err) => {
                        set_status(&main_weak, format!("Failed to save group: {err}"));
                    }
                }
            });
        });
    }

    // Toggle Group Collapsed
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_toggle_group_collapsed(move |group_id| {
            let gid = group_id.to_string();
            let new_state = svc.state.lock().ok().and_then(|mut g| {
                let grp = g.groups.iter_mut().find(|x| x.id == gid)?;
                grp.collapsed = !grp.collapsed;
                Some((grp.collapsed, g.config.last_selected_instance.clone()))
            });
            if let Some((collapsed, selected)) = new_state {
                if let Some(win) = main_weak.upgrade() {
                    refresh_main_ui(&win, &svc.state, selected.as_deref());
                }
                let gm = svc.group_manager.clone();
                svc.rt.spawn(async move {
                    let _ = gm.set_collapsed(&gid, collapsed).await;
                });
            }
        });
    }

    // Move Group Up / Down
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_move_group_up(move |group_id| {
            move_group_order(&main_weak, &svc, group_id.to_string(), true);
        });
    }
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_move_group_down(move |group_id| {
            move_group_order(&main_weak, &svc, group_id.to_string(), false);
        });
    }

    // Delete Group (moves its instances to Ungrouped without touching files)
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_delete_group_clicked(move |group_id| {
            let gid = group_id.to_string();
            let main_weak = main_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                if svc.group_manager.delete_group(&gid).await.is_ok() {
                    let _ = svc.instance_manager.clear_group_from_instances(&gid).await;
                    let groups = svc.group_manager.load().await;
                    let instances = svc
                        .instance_manager
                        .list_instances()
                        .await
                        .unwrap_or_default();
                    let selected = svc.state.lock().ok().and_then(|mut g| {
                        g.groups = groups;
                        g.instances = instances;
                        g.config.last_selected_instance.clone()
                    });
                    let state = svc.state.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = main_weak.upgrade() {
                            refresh_main_ui(&win, &state, selected.as_deref());
                            win.set_status_text(localization::message(
                                "Group deleted; instances moved to Ungrouped.",
                            ));
                        }
                    });
                }
            });
        });
    }
}

fn move_group_order(main_weak: &Weak<MainWindow>, svc: &Services, gid: String, up: bool) {
    let main_weak = main_weak.clone();
    let svc = svc.clone();
    svc.rt.spawn(async move {
        if let Ok(groups) = svc.group_manager.move_group(&gid, up).await {
            let selected = svc.state.lock().ok().and_then(|mut g| {
                g.groups = groups;
                g.config.last_selected_instance.clone()
            });
            let state = svc.state.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = main_weak.upgrade() {
                    refresh_main_ui(&win, &state, selected.as_deref());
                }
            });
        }
    });
}

enum AddInstanceGroup {
    Existing(Option<String>),
    Named(String),
}

impl AddInstanceGroup {
    fn from_window(window: &AddInstanceWindow) -> Result<Self> {
        if window.get_group_name_edited() {
            let text = window.get_selected_group_label();
            if text.trim().is_empty() {
                return Ok(Self::Existing(None));
            }
            return crab_launcher::core::groups::validate_group_name(&text).map(Self::Named);
        }

        let id = window.get_selected_group_id().to_string();
        Ok(Self::Existing((!id.is_empty()).then_some(id)))
    }

    async fn resolve(self, svc: &Services) -> Result<Option<String>> {
        match self {
            Self::Existing(id) => Ok(id),
            Self::Named(name) => {
                let group = svc.group_manager.get_or_create_group(&name).await?;
                let id = group.id.clone();
                if let Ok(mut state) = svc.state.lock()
                    && !state.groups.iter().any(|entry| entry.id == id)
                {
                    state.groups.push(group);
                }
                Ok(Some(id))
            }
        }
    }
}

fn wire_add_window_callbacks(
    main_window: &MainWindow,
    add_window: &AddInstanceWindow,
    select_icon: SelectIconWindowFactory,
    svc: &Services,
) {
    // Change Icon no Add Instance (reutiliza SelectIconWindow)
    {
        let add_weak = add_window.as_weak();
        let svc = svc.clone();
        add_window.on_change_icon_clicked(move || {
            let Some(si_win) = select_icon() else { return };
            if let Ok(mut g) = svc.state.lock() {
                g.select_icon_for_add = true;
                g.select_icon_group_id = None;
            }
            let current_key = add_weak
                .upgrade()
                .map(|w| w.get_selected_icon_key().to_string())
                .unwrap_or_default();
            populate_select_icon_window_for_key(&si_win, &svc, "", "New Instance", &current_key);
            match add_weak.upgrade() {
                Some(p) => {
                    window_positioning::show_modal_over(si_win.window(), p.window(), 600.0, 480.0);
                }
                _ => {
                    let _ = si_win.show();
                }
            }
        });
    }

    // Modloader selection & Minecraft version change -> busca assíncrona com cache
    {
        let add_weak = add_window.as_weak();
        let svc = svc.clone();
        add_window.on_version_selected(move |mc_ver| {
            if let Some(w) = add_weak.upgrade() {
                let ml_idx = w.get_selected_modloader();
                if let Some(kind) = modloader_kind_from_add_idx(ml_idx) {
                    trigger_add_loader_fetch(&add_weak, &svc, kind, mc_ver.to_string());
                }
            }
        });
    }
    {
        let add_weak = add_window.as_weak();
        let svc = svc.clone();
        add_window.on_modloader_changed(move |ml_idx| {
            let Some(w) = add_weak.upgrade() else { return };
            w.set_loader_search_query(SharedString::new());
            if ml_idx == 0 {
                w.set_selected_loader_version(SharedString::new());
                w.set_loader_loading(false);
                w.set_loader_status_text(SharedString::new());
                w.set_loader_versions(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));
                return;
            }
            let mc_ver = w.get_selected_version_id().to_string();
            if mc_ver.is_empty() {
                w.set_loader_status_text(localization::message(
                    "Select a Minecraft version first.",
                ));
                return;
            }
            if let Some(kind) = modloader_kind_from_add_idx(ml_idx) {
                trigger_add_loader_fetch(&add_weak, &svc, kind, mc_ver);
            }
        });
    }
    {
        let add_weak = add_window.as_weak();
        let svc = svc.clone();
        add_window.on_refresh_modloaders(move || {
            let Some(w) = add_weak.upgrade() else { return };
            let ml_idx = w.get_selected_modloader();
            let mc_ver = w.get_selected_version_id().to_string();
            if mc_ver.is_empty() {
                w.set_loader_status_text(localization::message(
                    "Select a Minecraft version first.",
                ));
                return;
            }
            if let Some(kind) = modloader_kind_from_add_idx(ml_idx) {
                trigger_add_loader_fetch(&add_weak, &svc, kind, mc_ver);
            }
        });
    }
    {
        let add_weak = add_window.as_weak();
        let svc = svc.clone();
        add_window.on_loader_search_changed(move || {
            let Some(w) = add_weak.upgrade() else { return };
            let Some(kind) = modloader_kind_from_add_idx(w.get_selected_modloader()) else {
                return;
            };
            let mc_ver = w.get_selected_version_id().to_string();
            if let Some(list) = svc
                .state
                .lock()
                .ok()
                .and_then(|g| g.add_loader_cache.get(&(kind, mc_ver.clone())).cloned())
            {
                apply_add_loader_versions(&w, kind, &mc_ver, &list);
            }
        });
    }
    {
        let add_weak = add_window.as_weak();
        add_window.on_loader_version_selected(move |ver| {
            if let Some(w) = add_weak.upgrade() {
                w.set_selected_loader_version(ver);
            }
        });
    }

    {
        let add_weak = add_window.as_weak();
        let state = svc.state.clone();
        add_window.on_filters_changed(move || {
            if let Some(win) = add_weak.upgrade() {
                refresh_filtered_versions(&win, &state, false);
            }
        });
    }
    {
        let main_weak = main_window.as_weak();
        let add_weak = add_window.as_weak();
        let svc = svc.clone();
        add_window.on_refresh_versions(move || {
            trigger_manifest_fetch(&main_weak, &add_weak, &svc);
        });
    }
    {
        let main_weak = main_window.as_weak();
        let add_weak = add_window.as_weak();
        let svc = svc.clone();
        add_window.on_create_clicked(move || {
            let Some(add_win) = add_weak.upgrade() else {
                return;
            };
            let raw_name = add_win.get_instance_name().to_string();
            let selected_version_id = add_win.get_selected_version_id().to_string();
            if add_win.get_is_creating() {
                return;
            }
            let group = match AddInstanceGroup::from_window(&add_win) {
                Ok(group) => group,
                Err(err) => {
                    add_win.set_error_message(localization::message(&err.to_string()));
                    return;
                }
            };
            let selected_icon_key = {
                let k = add_win.get_selected_icon_key().to_string();
                if k.is_empty() {
                    None
                } else {
                    Some(k)
                }
            };
            let selected_loader: Option<(ModloaderKind, String)> =
                modloader_kind_from_add_idx(add_win.get_selected_modloader()).and_then(|kind| {
                    let lv = add_win.get_selected_loader_version().to_string();
                    if lv.is_empty() {
                        None
                    } else {
                        Some((kind, lv))
                    }
                });

            if let Err(err) = validate_instance_name(&raw_name) {
                add_win.set_error_message(localization::message(&err.to_string()));
                return;
            }
            if selected_version_id.trim().is_empty() {
                add_win
                    .set_error_message(localization::message("Please select a Minecraft version."));
                return;
            }
            if add_win.get_selected_modloader() != 0 && selected_loader.is_none() {
                add_win.set_error_message(localization::message(
                    "Please select a compatible modloader version.",
                ));
                return;
            }

            let version_type = svc
                .state
                .lock()
                .ok()
                .and_then(|guard| {
                    guard
                        .versions
                        .iter()
                        .find(|v| v.id == selected_version_id)
                        .map(|v| v.version_type)
                })
                .unwrap_or(VersionType::Release);

            add_win.set_error_message(SharedString::new());
            add_win.set_is_creating(true);

            let main_weak = main_weak.clone();
            let add_weak = add_weak.clone();
            let rt = svc.rt.clone();
            let svc = svc.clone();

            rt.spawn(async move {
                let result = async {
                    let group_id = group.resolve(&svc).await?;
                    svc.instance_manager.create_instance_with_icon(
                        &raw_name,
                        &selected_version_id,
                        version_type,
                        group_id,
                        selected_icon_key,
                    ).await
                }.await;
                match result {
                    Ok(mut created) => {
                        let download_on_creation = svc
                            .state
                            .lock()
                            .map(|g| g.config.general.download_game_files_on_creation)
                            .unwrap_or(true);

                        if !download_on_creation
                            && let Some((kind, loader_ver)) = selected_loader.as_ref()
                                && let Ok(with_loader) = svc
                                    .instance_manager
                                    .set_modloader(
                                        &created.id,
                                        Some(
                                            crab_launcher::core::components::model::ModloaderSpec {
                                                kind: *kind,
                                                version: loader_ver.clone(),
                                            },
                                        ),
                                    )
                                    .await
                                {
                                    created = with_loader;
                                }

                        let cfg = match svc.state.lock() { Ok(mut guard) => {
                            guard.instances.insert(0, created.clone());
                            guard.config.last_selected_instance = Some(created.id.clone());
                            guard.config.clone()
                        } _ => {
                            LauncherConfig::default()
                        }};
                        let _ = save_config(&svc.paths, &cfg).await;

                        let created_id = created.id.clone();
                        let created_name = created.name.clone();
                        let main_weak_ui = main_weak.clone();
                        let state = svc.state.clone();
                        let status_msg = if download_on_creation {
                            format!("Created '{created_name}'. Starting installation...")
                        } else {
                            format!(
                                "Created '{created_name}'. Game files will be downloaded on first launch."
                            )
                        };

                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = add_weak.upgrade() {
                                win.set_is_creating(false);
                                win.invoke_cancel_clicked();
                            }
                            if let Some(main) = main_weak_ui.upgrade() {
                                refresh_main_ui(&main, &state, Some(&created_id));
                                apply_main_status(&main, status_msg);
                            }
                        });

                        if download_on_creation {
                            start_instance_installation_with_loader(
                                &main_weak,
                                &svc,
                                created.id,
                                selected_loader,
                            );
                        }
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = add_weak.upgrade() {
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

#[allow(clippy::too_many_arguments)]
fn wire_settings_callbacks(
    main_window: &MainWindow,
    settings_window: &Rc<SettingsWindow>,
    install_java_window: &Rc<InstallJavaWindow>,
    select_java_window: &Rc<SelectJavaWindow>,
    theme_broadcaster: &ThemeBroadcaster,
    svc: &Services,
) {
    pinned_java_ui::wire(settings_window, select_java_window, svc);

    // A interface muda depois que a preferência é salva.
    {
        let sw = settings_window.as_weak();
        let state = svc.state.clone();
        settings_window.on_language_selected(move |lang_id| {
            if let Some(win) = sw.upgrade() {
                win.set_language(lang_id);
                win.invoke_save_clicked();
                if let Ok((language, capabilities)) = state
                    .lock()
                    .map(|state| (state.config.language.clone(), state.capabilities.clone()))
                {
                    win.set_language(language.as_str().into());
                    apply_capabilities_to_settings(&win, &capabilities);
                }
            }
        });
    }

    // Preferred Java Provider dropdown (aplica e persiste imediatamente)
    {
        let sw = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_java_provider_selected(move |prov_id| {
            let (idx, label) = match prov_id.as_str() {
                "adoptium" => (1, "Eclipse Adoptium"),
                "azul" => (2, "Azul Zulu"),
                "semeru" => (3, "IBM Semeru"),
                _ => (0, "Mojang"),
            };
            if let Some(win) = sw.upgrade() {
                win.set_java_preferred_provider(idx);
                win.set_java_provider_id(prov_id);
                win.set_java_provider_label(SharedString::from(label));
            }
            let cfg_opt = svc.state.lock().ok().map(|mut g| {
                g.config.java.preferred_provider = JavaProviderKind::from_index(idx);
                g.config.clone()
            });
            if let Some(cfg) = cfg_opt {
                let paths = svc.paths.clone();
                svc.rt.spawn(async move {
                    let _ = save_config(&paths, &cfg).await;
                });
            }
        });
    }

    // Resolution Preset dropdown
    {
        let sw = settings_window.as_weak();
        let state = svc.state.clone();
        settings_window.on_resolution_preset_selected(move |preset_id| {
            let Some(win) = sw.upgrade() else { return };
            let native = state.lock().ok().and_then(|g| g.native_resolution);
            let pid = preset_id.to_string();
            if let Some((w, h)) = apply_resolution_preset(&pid, native) {
                win.set_window_width(SharedString::from(w.to_string()));
                win.set_window_height(SharedString::from(h.to_string()));
            }
            let (id, label) = resolution_preset_display(&pid, native);
            win.set_resolution_preset_id(SharedString::from(id));
            win.set_resolution_preset_label(SharedString::from(label));
            win.invoke_save_clicked();
        });
    }
    {
        let sw = settings_window.as_weak();
        let state = svc.state.clone();
        settings_window.on_resolution_fields_edited(move || {
            let Some(win) = sw.upgrade() else { return };
            let native = state.lock().ok().and_then(|g| g.native_resolution);
            let w: u32 = win.get_window_width().trim().parse().unwrap_or(0);
            let h: u32 = win.get_window_height().trim().parse().unwrap_or(0);
            let (id, label) = match_resolution_preset(w, h, native);
            win.set_resolution_preset_id(SharedString::from(id));
            win.set_resolution_preset_label(SharedString::from(label));
            win.invoke_save_clicked();
        });
    }

    // Memory Preset dropdown
    {
        let sw = settings_window.as_weak();
        settings_window.on_memory_preset_selected(move |preset_id| {
            let Some(win) = sw.upgrade() else { return };
            let pid = preset_id.to_string();
            if let Ok(mib) = pid.parse::<u32>() {
                win.set_max_memory_mb(SharedString::from(mib.to_string()));
                let min_mb: u32 = win.get_min_memory_mb().trim().parse().unwrap_or(512);
                if min_mb > mib {
                    win.set_min_memory_mb(SharedString::from(mib.min(512).to_string()));
                }
                let (id, label) = match_memory_preset(mib);
                win.set_memory_preset_id(SharedString::from(id));
                win.set_memory_preset_label(SharedString::from(label));
                win.set_memory_warning(SharedString::from(memory_warning_text(
                    mib,
                    detect_system_memory_mib(),
                    detect_available_memory_mib(),
                )));
            } else {
                win.set_memory_preset_id(SharedString::from("custom"));
                win.set_memory_preset_label(localization::message("Custom"));
            }
        });
    }
    {
        let sw = settings_window.as_weak();
        settings_window.on_memory_fields_edited(move || {
            let Some(win) = sw.upgrade() else { return };
            let max_mb: u32 = win.get_max_memory_mb().trim().parse().unwrap_or(0);
            let (id, label) = match_memory_preset(max_mb);
            win.set_memory_preset_id(SharedString::from(id));
            win.set_memory_preset_label(SharedString::from(label));
            win.set_memory_warning(SharedString::from(memory_warning_text(
                max_mb,
                detect_system_memory_mib(),
                detect_available_memory_mib(),
            )));
        });
    }

    {
        let sw = settings_window.as_weak();
        settings_window.on_jvm_args_edited(move || {
            let Some(win) = sw.upgrade() else { return };
            win.set_use_default_jvm_args(false);
            let conflicts = detect_conflicting_jvm_args(&win.get_jvm_args());
            win.set_jvm_conflict_warning(SharedString::from(if conflicts.is_empty() {
                String::new()
            } else {
                format!(
                    "Conflicting memory flags detected ({}): managed by Crab's Memory fields.",
                    conflicts.join(", ")
                )
            }));
        });
    }
    {
        let sw = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_jvm_preset_selected(move |preset_id| {
            let Some(win) = sw.upgrade() else { return };
            let id_str = preset_id.trim().to_string();
            win.set_jvm_preset_warning(SharedString::new());
            win.set_show_preset_overwrite_confirm(false);
            if id_str.is_empty() {
                win.set_jvm_preset_id(SharedString::new());
                win.set_jvm_preset_label(localization::message("Custom"));
                win.set_use_default_jvm_args(false);
                win.set_has_unsaved_changes(true);
                return;
            }
            let Ok(g) = svc.state.lock() else { return };
            let Some(preset) = g.jvm_presets.find_by_id(&id_str).cloned() else {
                return;
            };
            let manual = (!win.get_java_auto_select())
                .then(|| win.get_java_manual_path().to_string())
                .filter(|s| !s.trim().is_empty());
            let java_major =
                jvm_presets_ui::resolve_effective_java_major(manual.as_deref(), &g.java_runtimes);
            if !preset.is_compatible_with_java(java_major) {
                win.set_jvm_preset_warning(SharedString::from(format!(
                    "Preset '{}' requires {} and is incompatible with the selected Java runtime.",
                    preset.name,
                    preset.java_range_label()
                )));
                return;
            }
            let cur_id = win.get_jvm_preset_id().to_string();
            let cur_args = win.get_jvm_args().to_string();
            if jvm_presets_ui::has_custom_unmatched_args(&g.jvm_presets, &cur_id, &cur_args) {
                win.set_pending_preset_id(SharedString::from(&preset.id));
                win.set_pending_preset_name(SharedString::from(&preset.name));
                win.set_show_preset_overwrite_confirm(true);
                return;
            }
            win.set_jvm_preset_id(SharedString::from(&preset.id));
            win.set_jvm_preset_label(SharedString::from(&preset.name));
            win.set_jvm_args(SharedString::from(&preset.jvm_args));
            win.set_use_default_jvm_args(preset.jvm_args.trim().is_empty());
            win.set_jvm_conflict_warning(SharedString::new());
            win.set_has_unsaved_changes(true);
        });
    }
    {
        let sw = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_confirm_jvm_preset_overwrite(move || {
            let Some(win) = sw.upgrade() else { return };
            let pending_id = win.get_pending_preset_id().to_string();
            win.set_show_preset_overwrite_confirm(false);
            win.set_pending_preset_id(SharedString::new());
            win.set_pending_preset_name(SharedString::new());
            let Ok(g) = svc.state.lock() else { return };
            if let Some(preset) = g.jvm_presets.find_by_id(&pending_id) {
                win.set_jvm_preset_id(SharedString::from(&preset.id));
                win.set_jvm_preset_label(SharedString::from(&preset.name));
                win.set_jvm_args(SharedString::from(&preset.jvm_args));
                win.set_use_default_jvm_args(preset.jvm_args.trim().is_empty());
                win.set_jvm_conflict_warning(SharedString::new());
                win.set_has_unsaved_changes(true);
            }
        });
    }
    {
        let sw = settings_window.as_weak();
        settings_window.on_cancel_jvm_preset_overwrite(move || {
            if let Some(win) = sw.upgrade() {
                win.set_show_preset_overwrite_confirm(false);
                win.set_pending_preset_id(SharedString::new());
                win.set_pending_preset_name(SharedString::new());
            }
        });
    }
    {
        let sw = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_manage_jvm_presets_clicked(move || {
            let Some(parent) = sw.upgrade() else { return };
            let manual = (!parent.get_java_auto_select())
                .then(|| parent.get_java_manual_path().to_string())
                .filter(|s| !s.trim().is_empty());
            let (store_snap, java_major) = match svc.state.lock() {
                Ok(g) => (
                    g.jvm_presets.clone(),
                    jvm_presets_ui::resolve_effective_java_major(
                        manual.as_deref(),
                        &g.java_runtimes,
                    ),
                ),
                Err(_) => return,
            };
            MANAGE_JVM_PRESETS_WIN.with(|cell| {
                if let Some(mpw) = cell.borrow().as_ref().and_then(|w| w.upgrade()) {
                    let cur_id = parent.get_jvm_preset_id().to_string();
                    mpw.set_status_message(SharedString::new());
                    mpw.set_status_is_error(false);
                    jvm_presets_ui::populate_manage_presets_window(
                        &mpw,
                        &store_snap,
                        java_major,
                        (!cur_id.is_empty()).then_some(cur_id.as_str()),
                    );
                    window_positioning::show_modal_over(
                        mpw.window(),
                        parent.window(),
                        780.0,
                        520.0,
                    );
                }
            });
        });
    }

    // Detect Java (abre SelectJavaWindow mirando Global Settings)
    {
        let sj_win = Rc::downgrade(select_java_window);
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_detect_java_selector_clicked(move || {
            let Some(sj_win) = sj_win.upgrade() else {
                return;
            };
            prepare_java_picker(&sj_win, &svc, SelectJavaTarget::GlobalSettings, None);
            match sw_weak.upgrade() {
                Some(p) => {
                    window_positioning::show_modal_over(sj_win.window(), p.window(), 680.0, 440.0);
                }
                _ => {
                    let _ = sj_win.show();
                }
            }
        });
    }

    // Browse Java Executable
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_browse_java_clicked(move || {
            let settings_weak = settings_weak.clone();
            svc.rt.spawn_blocking(move || match pick_java_executable() {
                Ok(Some(path)) => {
                    let s = path.to_string_lossy().into_owned();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = settings_weak.upgrade() {
                            w.set_java_auto_select(false);
                            w.set_java_manual_path(SharedString::from(s));
                        }
                    });
                }
                Ok(None) => {}
                Err(err) => {
                    let msg = err.to_string();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = settings_weak.upgrade() {
                            w.set_java_status_message(localization::message(&msg));
                        }
                    });
                }
            });
        });
    }

    // Open Java Runtime Folder
    {
        settings_window.on_open_java_runtime_folder_clicked(move |path_str| {
            let p = PathBuf::from(path_str.to_string().trim());
            let folder = p
                .parent()
                .map(|parent| {
                    if parent.file_name().and_then(|n| n.to_str()) == Some("bin") {
                        parent.parent().unwrap_or(parent)
                    } else {
                        parent
                    }
                })
                .unwrap_or(&p);
            if folder.exists() {
                let _ = open_in_file_manager(folder);
            }
        });
    }

    // Remove Managed Java Runtime
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_remove_managed_java_clicked(move |path_str| {
            let p = PathBuf::from(path_str.to_string().trim());
            let runtimes_root = svc.paths.runtimes_dir();
            let Some(w) = settings_weak.upgrade() else {
                return;
            };
            if !p.starts_with(&runtimes_root) {
                show_result_dialog(
                    w.window(),
                    "Cannot Remove Runtime",
                    "This Java runtime is system-installed or externally managed and cannot be removed by CrabMC.",
                    "warning",
                );
                return;
            }
            // Encontra o diretório raiz imediato do runtime gerenciado sob `runtimes/`
            let managed_dir = p
                .strip_prefix(&runtimes_root)
                .ok()
                .and_then(|rel| rel.components().next())
                .map(|c| runtimes_root.join(c));
            let Some(dir_to_remove) = managed_dir else {
                return;
            };
            let settings_weak = settings_weak.clone();
            let svc = svc.clone();
            let dir_display = dir_to_remove.display().to_string();
            show_action_dialog(
                w.window(),
                "Remove Java Runtime",
                &format!(
                    "Are you sure you want to remove this CrabMC-managed Java runtime?\n\n{dir_display}"
                ),
                "Remove",
                "danger",
                move || {
                    let rt = svc.rt.clone();
                    rt.spawn(async move {
                        let res = tokio::fs::remove_dir_all(&dir_to_remove).await;
                        let custom = svc
                            .state
                            .lock()
                            .map(|g| g.config.java.custom_paths.clone())
                            .unwrap_or_default();
                        let runtimes = discover_java_runtimes(&svc.paths, &custom).await;
                        if let Ok(mut g) = svc.state.lock() {
                            g.java_runtimes = runtimes;
                            if g.config.java.manual_path.as_deref()
                                == Some(p.to_string_lossy().as_ref())
                            {
                                g.config.java.manual_path = None;
                            }
                        }
                        let msg = match res {
                            Ok(()) => "Removed managed Java runtime.".to_string(),
                            Err(err) => format!("Failed to remove managed runtime: {err}"),
                        };
                        let state = svc.state.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = settings_weak.upgrade() {
                                w.set_java_manual_path(SharedString::new());
                                populate_java_list(&w, &state);
                                w.set_java_status_message(localization::message(&msg));
                            }
                        });
                    });
                },
            );
        });
    }

    // Test JVM Arguments
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_test_jvm_args_clicked(move |java_path, min_s, max_s, raw_args| {
            let min_mb: u32 = min_s.trim().parse().unwrap_or(512);
            let max_mb: u32 = max_s.trim().parse().unwrap_or(2048);
            let raw = raw_args.to_string();
            let manual = java_path.trim().to_string();

            let conflicts = detect_conflicting_jvm_args(&raw);
            if let Some(w) = settings_weak.upgrade() {
                if conflicts.is_empty() {
                    w.set_jvm_conflict_warning(SharedString::new());
                } else {
                    w.set_jvm_conflict_warning(SharedString::from(format!(
                        "Conflicting memory flags detected ({}): managed by Crab's Memory fields.",
                        conflicts.join(", ")
                    )));
                }
            }

            let target_java = if !manual.is_empty() {
                Some(PathBuf::from(manual))
            } else {
                svc.state
                    .lock()
                    .ok()
                    .and_then(|g| g.java_runtimes.first().map(|r| r.path.clone()))
            };

            let Some(exec) = target_java else {
                if let Some(w) = settings_weak.upgrade() {
                    let msg = localization::message("No Java runtime available to test arguments.");
                    show_result_dialog(
                        w.window(),
                        &localization::message("Test Arguments"),
                        &msg,
                        "warning",
                    );
                }
                return;
            };

            let settings_weak = settings_weak.clone();
            svc.rt.spawn(async move {
                let (ok, msg) = match test_jvm_arguments(&exec, min_mb, max_mb, &raw).await {
                    Ok(ok_msg) => (true, ok_msg),
                    Err(err) => (false, err.to_string()),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = settings_weak.upgrade() {
                        show_result_dialog(
                            w.window(),
                            &localization::message("Test Arguments"),
                            &msg,
                            if ok { "success" } else { "error" },
                        );
                    }
                });
            });
        });
    }

    // Copy JVM Arguments
    {
        let settings_weak = settings_window.as_weak();
        settings_window.on_copy_jvm_args_clicked(move |args| {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(args.trim().to_string());
            }
            if let Some(w) = settings_weak.upgrade() {
                w.set_status_message(localization::message("Copied JVM arguments to clipboard."));
            }
        });
    }

    // Open Logs Folder
    {
        let svc = svc.clone();
        settings_window.on_open_logs_folder_clicked(move || {
            let dir = svc.paths.logs_dir();
            svc.rt.spawn_blocking(move || {
                let _ = std::fs::create_dir_all(&dir);
                let _ = open_in_file_manager(&dir);
            });
        });
    }

    // Copy Latest Log
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        settings_window.on_copy_latest_log_clicked(move || {
            let text_opt = svc.state.lock().ok().and_then(|g| {
                let id = g
                    .focused_console_id
                    .as_ref()
                    .or(g.config.last_selected_instance.as_ref())?;
                if let Some(buf) = g.console_buffers.get(id) {
                    let t = buf.to_plain_text();
                    if !t.is_empty() {
                        return Some(t);
                    }
                }
                let inst = g.instances.iter().find(|i| &i.id == id)?;
                let p = svc
                    .paths
                    .instance_game_dir(&inst.dir_name)
                    .join("logs")
                    .join("crab-latest.log");
                std::fs::read_to_string(p).ok()
            });
            match text_opt {
                Some(txt) if !txt.is_empty() => {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let _ = cb.set_text(txt);
                    }
                    set_status(&main_weak, "Copied latest log to clipboard.");
                }
                _ => set_status(&main_weak, "No recent Minecraft log available to copy."),
            }
        });
    }

    // Open MangoHud Configuration
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_open_mangohud_config_clicked(move || {
            let settings_weak = settings_weak.clone();
            svc.rt.spawn_blocking(move || {
                let feedback = match open_mangohud_config() {
                    Ok(path) => format!("Opened MangoHud config: {}", path.display()),
                    Err(err) => err.to_string(),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = settings_weak.upgrade() {
                        w.set_tweaks_feedback(SharedString::from(feedback));
                    }
                });
            });
        });
    }

    // Refresh System Information (atualiza cache de capacidades sob demanda)
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_refresh_system_info_clicked(move || {
            let settings_weak = settings_weak.clone();
            let svc = svc.clone();
            svc.rt.spawn_blocking(move || {
                let caps = detect_system_capabilities();
                if let Ok(mut g) = svc.state.lock() {
                    g.capabilities = caps.clone();
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = settings_weak.upgrade() {
                        apply_capabilities_to_settings(&w, &caps);
                        w.set_tweaks_feedback(localization::message(
                            "System information refreshed.",
                        ));
                    }
                });
            });
        });
    }

    // Open Install Java window
    {
        let ij_win = Rc::downgrade(install_java_window);
        let svc = svc.clone();
        let settings = settings_window.as_weak();
        settings_window.on_open_install_java_clicked(move || {
            let Some(ij_win) = ij_win.upgrade() else {
                return;
            };
            if let Some(settings) = settings.upgrade() {
                open_java_catalog(&ij_win, settings.window(), &svc, None);
            }
        });
    }

    // Copy System Information
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        settings_window.on_copy_system_info_clicked(move || {
            let report = svc
                .state
                .lock()
                .map(|g| format_system_info_report_from_caps(&g.capabilities))
                .unwrap_or_default();
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(report);
            }
            set_status(&main_weak, "System information copied to clipboard.");
        });
    }

    // Apply Theme (dinamicamente em TODAS as janelas registradas + persistência em config.json)
    {
        let settings_weak = settings_window.as_weak();
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        settings_window.on_apply_theme_clicked(move |theme_id| {
            let tid = theme_id.to_string();
            let found = svc.state.lock().ok().and_then(|mut g| {
                let th = g.themes.iter().find(|t| t.id == tid)?.clone();
                g.config.appearance.theme_id = th.id.clone();
                Some((th, g.config.clone()))
            });
            if let Some((theme, cfg)) = found {
                broadcaster.apply(&theme);
                if let Some(sw) = settings_weak.upgrade() {
                    sw.set_error_message(SharedString::new());
                    populate_themes_list(&sw, &svc.state);
                }
                let paths = svc.paths.clone();
                let sw_err = settings_weak.clone();
                svc.rt.spawn(async move {
                    if let Err(error) = save_config(&paths, &cfg).await {
                        let _ = sw_err.upgrade_in_event_loop(move |window| {
                            window.set_error_message(
                                format!("Could not save the theme preference: {error}").into(),
                            );
                        });
                    }
                });
            }
        });
    }

    {
        let broadcaster = theme_broadcaster.clone();
        let settings = settings_window.as_weak();
        let svc = svc.clone();
        let saves = Arc::new(tokio::sync::Mutex::new(()));
        settings_window.on_interface_font_selected(move |index| {
            let Some(&font) = InterfaceFont::ALL.get(index as usize) else {
                return;
            };
            let Ok(mut state) = svc.state.lock() else {
                return;
            };
            state.config.appearance.interface_font = font;
            drop(state);
            broadcaster.apply_font(font);
            if let Some(window) = settings.upgrade() {
                window.set_selected_interface_font(index);
                window.set_active_font_label(font.label().into());
                window.set_error_message(SharedString::new());
            }

            let (svc, saves, settings) = (svc.clone(), saves.clone(), settings.clone());
            svc.rt.clone().spawn(async move {
                let _save = saves.lock().await;
                let Ok(config) = svc.state.lock().map(|state| state.config.clone()) else {
                    return;
                };
                if let Err(error) = save_config(&svc.paths, &config).await {
                    let _ = settings.upgrade_in_event_loop(move |window| {
                        window.set_error_message(
                            format!("Could not save the font preference: {error}").into(),
                        );
                    });
                }
            });
        });
    }
    {
        let settings = settings_window.as_weak();
        settings_window.on_reset_interface_font_clicked(move || {
            if let Some(window) = settings.upgrade() {
                window.invoke_interface_font_selected(InterfaceFont::default() as i32);
            }
        });
    }

    update_ui::wire_preference(settings_window, svc);

    // Select Font (built-in or custom .ttf/.otf in <data_dir>/fonts)
    {
        let settings = settings_window.as_weak();
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        settings_window.on_font_selected(move |font_id| {
            let id_str = font_id.to_string();
            let cfg_opt = if let Some(custom_name) = id_str.strip_prefix("custom:") {
                let family = custom_name.to_string();
                broadcaster.apply_custom_font_family(&family, 400);
                if let Some(win) = settings.upgrade() {
                    win.set_active_font_id(SharedString::from(&id_str));
                    win.set_active_font_label(SharedString::from(&family));
                }
                svc.state.lock().ok().map(|mut g| {
                    g.config.appearance.custom_font_family = Some(family);
                    g.config.clone()
                })
            } else {
                let idx = id_str.parse::<i32>().unwrap_or(0);
                let font = InterfaceFont::ALL
                    .get(idx.max(0) as usize)
                    .copied()
                    .unwrap_or_default();
                broadcaster.apply_font(font);
                if let Some(win) = settings.upgrade() {
                    win.set_selected_interface_font(idx);
                    win.set_active_font_id(SharedString::from(idx.to_string()));
                    win.set_active_font_label(font.label().into());
                }
                svc.state.lock().ok().map(|mut g| {
                    g.config.appearance.interface_font = font;
                    g.config.appearance.custom_font_family = None;
                    g.config.clone()
                })
            };
            if let Some(cfg) = cfg_opt {
                let paths = svc.paths.clone();
                svc.rt.spawn(async move {
                    let _ = save_config(&paths, &cfg).await;
                });
            }
        });
    }

    // Open Fonts Folder
    {
        let svc = svc.clone();
        settings_window.on_open_fonts_folder_clicked(move || {
            let dir = svc.paths.data_dir.join("fonts");
            svc.rt.spawn_blocking(move || {
                let _ = std::fs::create_dir_all(&dir);
                let _ = open_in_file_manager(&dir);
            });
        });
    }

    // Reload All Appearance Resources (Themes, Icon Packs, Fonts) with fallback when removed
    {
        let settings_weak = settings_window.as_weak();
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        settings_window.on_reload_appearance_resources_clicked(move || {
            let themes = discover_and_load_themes(&svc.paths.themes_dir());
            icon_pack_ui::clear_icon_cache();
            let packs = discover_icon_packs(&svc.paths.icon_packs_dir());
            let custom_fonts = discover_custom_fonts(&svc.paths);

            let mut config_changed = false;
            let mut active_theme_resolved: Option<ResolvedTheme> = None;
            let mut active_pack_id = DEFAULT_ICON_PACK_ID.to_string();
            let mut active_font_fallback: Option<InterfaceFont> = None;
            let cfg_to_save = svc.state.lock().ok().map(|mut g| {
                g.themes = themes;
                if !g
                    .themes
                    .iter()
                    .any(|t| t.id == g.config.appearance.theme_id)
                {
                    g.config.appearance.theme_id = "crab-light".to_string();
                    config_changed = true;
                }
                active_theme_resolved = g
                    .themes
                    .iter()
                    .find(|t| t.id == g.config.appearance.theme_id)
                    .cloned();

                if !packs
                    .iter()
                    .any(|p| p.id == g.config.appearance.icon_pack_id)
                {
                    g.config.appearance.icon_pack_id = DEFAULT_ICON_PACK_ID.to_string();
                    config_changed = true;
                }
                active_pack_id = g.config.appearance.icon_pack_id.clone();

                if let Some(ref custom_font) = g.config.appearance.custom_font_family
                    && !custom_fonts.iter().any(|f| f == custom_font)
                {
                    g.config.appearance.custom_font_family = None;
                    active_font_fallback = Some(g.config.appearance.interface_font);
                    config_changed = true;
                }
                g.config.clone()
            });

            if let Some(resolved) = active_theme_resolved {
                broadcaster.apply(&resolved);
            }
            broadcaster.apply_icon_pack(&active_pack_id);
            if let Some(fallback_font) = active_font_fallback {
                broadcaster.apply_font(fallback_font);
            }

            if let Some(sw) = settings_weak.upgrade() {
                populate_themes_list(&sw, &svc.state);
                sync_settings_icon_packs_ui(&sw, &svc);
                populate_fonts_dropdown(&sw, &svc.state, &svc.paths);
                sw.set_error_message(SharedString::new());
                sw.set_status_message(localization::message(
                    "Reloaded themes, icon packs, and fonts.",
                ));
            }
            if config_changed && let Some(cfg) = cfg_to_save {
                let paths = svc.paths.clone();
                svc.rt.spawn(async move {
                    let _ = save_config(&paths, &cfg).await;
                });
            }
        });
    }

    // Import Font (.ttf / .otf)
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_import_font_clicked(move || {
            let fonts_dir = svc.paths.data_dir.join("fonts");
            let settings_weak = settings_weak.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(
                    move || -> std::result::Result<Option<String>, String> {
                        let Some(src) = pick_file_with_filter(
                            "Import Font",
                            "Font (*.ttf *.otf) | *.ttf *.otf",
                        ) else {
                            return Ok(None);
                        };
                        let Some(file_name) = src.file_name().and_then(|n| n.to_str()) else {
                            return Err("Invalid font filename.".into());
                        };
                        std::fs::create_dir_all(&fonts_dir).map_err(|e| e.to_string())?;
                        let dest = fonts_dir.join(file_name);
                        std::fs::copy(&src, &dest).map_err(|e| e.to_string())?;
                        Ok(Some(file_name.to_string()))
                    },
                )
                .await;
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(win) = settings_weak.upgrade() else {
                        return;
                    };
                    match res {
                        Ok(Ok(Some(name))) => {
                            win.set_error_message(SharedString::new());
                            win.set_status_message(localization::template(
                                "Imported font: {0}",
                                &[&name],
                            ));
                            win.invoke_reload_appearance_resources_clicked();
                        }
                        Ok(Ok(None)) => {}
                        Ok(Err(err)) => {
                            win.set_error_message(localization::message(&err));
                        }
                        Err(err) => {
                            win.set_error_message(localization::message(&err.to_string()));
                        }
                    }
                });
            });
        });
    }

    // Open Themes Folder
    {
        let svc = svc.clone();
        settings_window.on_open_themes_folder_clicked(move || {
            let dir = svc.paths.themes_dir();
            svc.rt.spawn_blocking(move || {
                let _ = std::fs::create_dir_all(&dir);
                let _ = open_in_file_manager(&dir);
            });
        });
    }

    // Import Theme (.zip)
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_import_theme_clicked(move || {
            let dest_dir = svc.paths.themes_dir();
            let settings_weak = settings_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let Some(src) =
                        pick_file_with_filter("Import Theme ZIP", "ZIP (*.zip) | *.zip")
                    else {
                        return Ok(None);
                    };
                    inspect_theme_zip(&src, &dest_dir).map(|preview| Some((src, preview)))
                })
                .await;
                match res {
                    Ok(Ok(Some((src, preview)))) => {
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(sw) = settings_weak.upgrade() else {
                                return;
                            };
                            let Ok(dlg) = ThemeImportPreviewWindow::new() else {
                                return;
                            };
                            ACTIVE_THEMES.with(|slot| {
                                if let Some(themes) = slot.borrow().as_ref() {
                                    themes.apply_cached_to_theme(&dlg.global::<Theme>(), false);
                                }
                            });

                            dlg.set_theme_name(SharedString::from(&preview.name));
                            let mut meta_parts = Vec::new();
                            if !preview.author.trim().is_empty() {
                                meta_parts.push(format!("by {}", preview.author.trim()));
                            }
                            if !preview.version.trim().is_empty() {
                                meta_parts.push(format!("v{}", preview.version.trim()));
                            }
                            dlg.set_theme_subtitle(SharedString::from(meta_parts.join(" · ")));
                            dlg.set_swatch0(to_slint_color(preview.palette[0]));
                            dlg.set_swatch1(to_slint_color(preview.palette[1]));
                            dlg.set_swatch2(to_slint_color(preview.palette[2]));
                            dlg.set_swatch3(to_slint_color(preview.palette[3]));
                            dlg.set_swatch4(to_slint_color(preview.palette[4]));
                            dlg.set_swatch5(to_slint_color(preview.palette[5]));

                            let has_preview = if let Some(rgba) = preview.preview_image {
                                dlg.set_preview_image(slint::Image::from_rgba8(
                                    slint::SharedPixelBuffer::clone_from_slice(
                                        rgba.as_raw(),
                                        rgba.width(),
                                        rgba.height(),
                                    ),
                                ));
                                true
                            } else {
                                dlg.set_preview_image(slint::Image::default());
                                false
                            };
                            dlg.set_has_preview(has_preview);

                            let close_preview = || {
                                THEME_IMPORT_PREVIEW.with(|slot| {
                                    if let Some(win) = slot.borrow_mut().take() {
                                        win.set_preview_image(slint::Image::default());
                                        window_sizes::hide(win.window());
                                    }
                                });
                            };

                            dlg.on_cancelled(move || close_preview());
                            dlg.window().on_close_requested(move || {
                                close_preview();
                                slint::CloseRequestResponse::KeepWindowShown
                            });

                            {
                                let settings_weak = settings_weak.clone();
                                let svc = svc.clone();
                                let theme_name = preview.name.clone();
                                dlg.on_import_confirmed(move || {
                                    close_preview();
                                    let dest_dir = svc.paths.themes_dir();
                                    let src = src.clone();
                                    let settings_weak = settings_weak.clone();
                                    let svc = svc.clone();
                                    let theme_name = theme_name.clone();
                                    svc.rt.clone().spawn(async move {
                                        let import_res = tokio::task::spawn_blocking(move || {
                                            import_theme_zip(&src, &dest_dir)
                                        })
                                        .await;
                                        match import_res {
                                            Ok(Ok(imported_id)) => {
                                                let themes = discover_and_load_themes(
                                                    &svc.paths.themes_dir(),
                                                );
                                                if let Ok(mut g) = svc.state.lock() {
                                                    g.themes = themes;
                                                }
                                                let _ = slint::invoke_from_event_loop(move || {
                                                    if let Some(sw) = settings_weak.upgrade() {
                                                        populate_themes_list(&sw, &svc.state);
                                                        sw.invoke_apply_theme_clicked(
                                                            SharedString::from(&imported_id),
                                                        );
                                                        sw.set_error_message(SharedString::new());
                                                        sw.set_status_message(
                                                            localization::template(
                                                                "Imported theme: {0}",
                                                                &[&theme_name],
                                                            ),
                                                        );
                                                    }
                                                });
                                            }
                                            Ok(Err(err)) => {
                                                let _ = slint::invoke_from_event_loop(move || {
                                                    if let Some(sw) = settings_weak.upgrade() {
                                                        sw.set_error_message(
                                                            localization::message(&err),
                                                        );
                                                    }
                                                });
                                            }
                                            Err(err) => {
                                                let msg = err.to_string();
                                                let _ = slint::invoke_from_event_loop(move || {
                                                    if let Some(sw) = settings_weak.upgrade() {
                                                        sw.set_error_message(
                                                            localization::message(&msg),
                                                        );
                                                    }
                                                });
                                            }
                                        }
                                    });
                                });
                            }

                            let modal_h = if has_preview { 344.0 } else { 172.0 };
                            window_positioning::show_modal_over(
                                dlg.window(),
                                sw.window(),
                                396.0,
                                modal_h,
                            );
                            THEME_IMPORT_PREVIEW.with(|slot| {
                                *slot.borrow_mut() = Some(dlg);
                            });
                        });
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(err)) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(sw) = settings_weak.upgrade() {
                                sw.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(sw) = settings_weak.upgrade() {
                                sw.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }

    // Refresh Themes
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_refresh_themes_clicked(move || {
            let themes = discover_and_load_themes(&svc.paths.themes_dir());
            if let Ok(mut g) = svc.state.lock() {
                g.themes = themes;
            }
            if let Some(sw) = settings_weak.upgrade() {
                populate_themes_list(&sw, &svc.state);
            }
        });
    }

    // Auto-detect Java
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_auto_detect_java(move || {
            let settings_weak = settings_weak.clone();
            let svc = svc.clone();
            if let Some(win) = settings_weak.upgrade() {
                win.set_java_busy(true);
                win.set_java_status_message(localization::message(
                    "Scanning Java installations...",
                ));
            }
            svc.rt.spawn(async move {
                let custom = svc
                    .state
                    .lock()
                    .map(|g| g.config.java.custom_paths.clone())
                    .unwrap_or_default();
                let runtimes = discover_java_runtimes(&svc.paths, &custom).await;
                let count = runtimes.len();
                if let Ok(mut guard) = svc.state.lock() {
                    guard.java_runtimes = runtimes;
                }
                let state = svc.state.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = settings_weak.upgrade() {
                        win.set_java_busy(false);
                        populate_java_list(&win, &state);
                        win.set_java_status_message(localization::template(
                            "Detected {0} Java runtime(s).",
                            &[&count],
                        ));
                    }
                });
            });
        });
    }

    // Add Java Installation
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_add_java_clicked(move |path_str| {
            let p = PathBuf::from(path_str.to_string().trim());
            let settings_weak = settings_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                match probe_java_executable(&p, false).await {
                    Ok(rt) => {
                        let cfg = match svc.state.lock() {
                            Ok(mut guard) => {
                                let s = p.to_string_lossy().into_owned();
                                if !guard.config.java.custom_paths.contains(&s) {
                                    guard.config.java.custom_paths.push(s);
                                }
                                if !guard.java_runtimes.iter().any(|r| r.path == rt.path) {
                                    guard.java_runtimes.push(rt.clone());
                                }
                                guard.config.clone()
                            }
                            _ => LauncherConfig::default(),
                        };
                        let _ = save_config(&svc.paths, &cfg).await;
                        let state = svc.state.clone();
                        let label = rt.display_label();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = settings_weak.upgrade() {
                                populate_java_list(&win, &state);
                                win.set_java_status_message(localization::template(
                                    "Added {0}",
                                    &[&label],
                                ));
                            }
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = settings_weak.upgrade() {
                                win.set_java_status_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }

    // Download Java
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_download_java_clicked(move |major| {
            let major = major.max(8) as u32;
            let settings_weak = settings_weak.clone();
            let svc = svc.clone();
            if let Some(win) = settings_weak.upgrade() {
                win.set_java_busy(true);
                win.set_java_status_message(localization::template(
                    "Downloading Eclipse Temurin Java {0}...",
                    &[&major],
                ));
            }
            svc.rt.spawn(async move {
                let cancel = CancellationToken::new();
                match install_temurin_runtime(major, &svc.paths, &svc.download_manager, &cancel)
                    .await
                {
                    Ok(rt) => {
                        let label = rt.display_label();
                        if let Ok(mut guard) = svc.state.lock() {
                            guard.java_runtimes.retain(|r| r.path != rt.path);
                            guard.java_runtimes.insert(0, rt);
                        }
                        let state = svc.state.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = settings_weak.upgrade() {
                                win.set_java_busy(false);
                                populate_java_list(&win, &state);
                                win.set_java_status_message(localization::template(
                                    "Installed {0}",
                                    &[&label],
                                ));
                            }
                        });
                    }
                    Err(err) => {
                        let msg = format!("Java download failed: {err}");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = settings_weak.upgrade() {
                                win.set_java_busy(false);
                                win.set_java_status_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }

    // Test Java
    {
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_test_java_clicked(move |path_str| {
            let p = PathBuf::from(path_str.to_string().trim());
            let settings_weak = settings_weak.clone();
            svc.rt.spawn(async move {
                let (ok, msg) = match probe_java_executable(&p, false).await {
                    Ok(rt) => (true, format!("Java OK: {}", rt.display_label())),
                    Err(err) => (false, format!("Java test failed: {err}")),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = settings_weak.upgrade() {
                        show_result_dialog(
                            win.window(),
                            &localization::message("Test Settings"),
                            &msg,
                            if ok { "success" } else { "error" },
                        );
                    }
                });
            });
        });
    }

    // Settings -> Browse custom folder & Reset Folder Paths
    {
        let sw = settings_window.as_weak();
        settings_window.on_browse_folder_clicked(move |key| {
            let sw_clone = sw.clone();
            let key_str = key.to_string();
            std::thread::spawn(move || {
                let title = localization::message("Select Folder");
                let picked = crab_launcher::platform::pick_folder(title.as_str())
                    .ok()
                    .flatten()
                    .map(|p| p.to_string_lossy().into_owned());
                if let Some(dir) = picked {
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = sw_clone.upgrade() {
                            let val = SharedString::from(dir);
                            match key_str.as_str() {
                                "instances" => w.set_folder_instances(val),
                                "mods" => w.set_folder_mods(val),
                                "icons" => w.set_folder_icons(val),
                                "runtimes" => w.set_folder_java_runtimes(val),
                                "skins" => w.set_folder_skins(val),
                                "downloads" => w.set_folder_downloads(val),
                                _ => {}
                            }
                            w.invoke_save_clicked();
                        }
                    });
                }
            });
        });
    }
    {
        let sw = settings_window.as_weak();
        settings_window.on_reset_folder_paths_clicked(move || {
            if let Some(w) = sw.upgrade() {
                w.set_folder_instances(SharedString::new());
                w.set_folder_mods(SharedString::new());
                w.set_folder_icons(SharedString::new());
                w.set_folder_java_runtimes(SharedString::new());
                w.set_folder_skins(SharedString::new());
                w.set_folder_downloads(SharedString::new());
                w.invoke_save_clicked();
            }
        });
    }

    // Save Settings (Apply = salva sem fechar; OK = salva e só fecha se salvar sem erro)
    {
        let main_weak = main_window.as_weak();
        let settings_weak = settings_window.as_weak();
        let svc = svc.clone();
        let persist_global_settings = move |close_on_success: bool| {
            let Some(win) = settings_weak.upgrade() else {
                return;
            };
            if close_on_success && !win.get_has_unsaved_changes() {
                window_sizes::hide(win.window());
                release_global_settings_transient_resources(&win);
                return;
            }
            if win.get_pinned_java_busy() {
                win.set_error_message(localization::message(
                    "Wait for pinned Java validation to finish.",
                ));
                return;
            }
            let min_mem: u32 = match win.get_min_memory_mb().trim().parse() {
                Ok(v) => v,
                Err(_) => {
                    win.set_error_message(localization::message("Invalid minimum RAM value."));
                    return;
                }
            };
            let max_mem: u32 = match win.get_max_memory_mb().trim().parse() {
                Ok(v) => v,
                Err(_) => {
                    win.set_error_message(localization::message("Invalid maximum RAM value."));
                    return;
                }
            };
            let permgen_mem: u32 = match win.get_permgen_mb().trim().parse() {
                Ok(v) => v,
                Err(_) => {
                    win.set_error_message(localization::message("Invalid PermGen value."));
                    return;
                }
            };
            let width: u32 = match win.get_window_width().trim().parse() {
                Ok(v) => v,
                Err(_) => {
                    win.set_error_message(localization::message("Invalid window width."));
                    return;
                }
            };
            let height: u32 = match win.get_window_height().trim().parse() {
                Ok(v) => v,
                Err(_) => {
                    win.set_error_message(localization::message("Invalid window height."));
                    return;
                }
            };
            let console_font_size: u32 = match win.get_console_font_size().trim().parse() {
                Ok(v) => v,
                Err(_) => {
                    win.set_error_message(localization::message("Invalid console font size."));
                    return;
                }
            };
            let console_line_spacing: u32 = match win.get_console_line_spacing().trim().parse() {
                Ok(v) => v,
                Err(_) => {
                    win.set_error_message(localization::message("Invalid console line spacing."));
                    return;
                }
            };
            let console_max_lines: usize = match win.get_console_max_lines().trim().parse() {
                Ok(v) => v,
                Err(_) => {
                    win.set_error_message(localization::message(
                        "Invalid maximum visible log lines.",
                    ));
                    return;
                }
            };
            let max_dl: usize = match win.get_max_concurrent_downloads().trim().parse() {
                Ok(v) => v,
                Err(_) => {
                    win.set_error_message(localization::message(
                        "Invalid concurrent downloads value.",
                    ));
                    return;
                }
            };

            let mut updated = svc
                .state
                .lock()
                .map(|g| g.config.clone())
                .unwrap_or_default();
            let previous_language = updated.language.clone();
            updated.language = win.get_language().to_string();
            updated.general.confirm_instance_delete = win.get_confirm_instance_delete();
            updated.general.automatically_check_for_updates =
                win.get_automatically_check_for_updates();
            updated.general.rename_folder_policy = match win.get_rename_folder_policy() {
                0 => crab_launcher::core::config::RenameFolderPolicy::Ask,
                1 => crab_launcher::core::config::RenameFolderPolicy::Always,
                _ => crab_launcher::core::config::RenameFolderPolicy::Never,
            };
            updated.folders.instances_dir = win.get_folder_instances().to_string();
            updated.folders.mods_dir = win.get_folder_mods().to_string();
            updated.folders.icons_dir = win.get_folder_icons().to_string();
            updated.folders.java_runtimes_dir = win.get_folder_java_runtimes().to_string();
            updated.folders.skins_dir = win.get_folder_skins().to_string();
            updated.folders.downloads_dir = win.get_folder_downloads().to_string();
            if let Ok(v) = win.get_console_history_limit().trim().parse::<u32>() {
                updated.console.log_history_limit = v.clamp(100, 1_000_000);
            } else {
                win.set_error_message(localization::message("Invalid console log history limit."));
                return;
            }
            updated.console.stop_logging_on_overflow = win.get_console_stop_on_overflow();
            if let Ok(v) = win.get_concurrent_task_limit().trim().parse::<u32>() {
                updated.tasks.concurrent_task_limit = v.clamp(1, 64);
            } else {
                win.set_error_message(localization::message("Invalid concurrent task limit."));
                return;
            }
            if let Ok(v) = win.get_concurrent_download_limit().trim().parse::<u32>() {
                updated.tasks.concurrent_download_limit = v.clamp(1, 32);
            } else {
                win.set_error_message(localization::message("Invalid concurrent download limit."));
                return;
            }
            if let Ok(v) = win.get_retry_limit().trim().parse::<u32>() {
                updated.tasks.retry_limit = v.min(10);
            } else {
                win.set_error_message(localization::message("Invalid retry limit."));
                return;
            }
            if let Ok(v) = win.get_http_timeout_secs().trim().parse::<u32>() {
                updated.tasks.http_timeout_secs = v.clamp(5, 600);
            } else {
                win.set_error_message(localization::message("Invalid HTTP timeout value."));
                return;
            }
            updated.general.confirm_group_delete = win.get_confirm_group_delete();
            updated.general.launch_on_double_click = win.get_launch_on_double_click();
            updated.general.download_game_files_on_creation =
                win.get_download_game_files_on_creation();
            updated.general.enable_system_notifications = win.get_enable_system_notifications();
            updated.services.mosaicary_enabled = win.get_service_mosaicary_enabled();
            accounts::skin_manager_ui::sync_mosaicary_enabled(updated.services.mosaicary_enabled);
            updated.java.auto_select = win.get_java_auto_select();
            updated.java.auto_download = win.get_java_auto_download();
            updated.java.preferred_provider =
                JavaProviderKind::from_index(win.get_java_preferred_provider());
            let manual = win.get_java_manual_path().trim().to_string();
            updated.java.manual_path = if manual.is_empty() {
                None
            } else {
                Some(manual)
            };

            // Minecraft — General
            updated.minecraft.window_width = width;
            updated.minecraft.window_height = height;
            updated.minecraft.start_fullscreen = win.get_start_fullscreen();
            updated.minecraft.use_custom_resolution = win.get_use_custom_resolution();
            updated.minecraft.on_launch_behavior =
                LaunchBehavior::from_index(win.get_on_launch_behavior());
            updated.minecraft.reopen_on_exit = win.get_reopen_on_exit();
            updated.minecraft.reopen_on_crash = win.get_reopen_on_crash();
            updated.minecraft.reopen_on_kill = win.get_reopen_on_kill();
            updated.minecraft.check_java_compatibility = win.get_check_java_compatibility();
            updated.minecraft.warn_incompatible_java = win.get_warn_incompatible_java();
            updated.minecraft.verify_before_launch = win.get_verify_before_launch();
            updated.minecraft.auto_repair_missing = win.get_auto_repair_missing();
            updated.minecraft.allow_multiple_instances = win.get_allow_multiple_instances();
            updated.minecraft.confirm_before_stopping = win.get_confirm_before_stopping();

            // Java — Memory & Arguments
            updated.minecraft.min_memory_mb = min_mem;
            updated.minecraft.max_memory_mb = max_mem;
            updated.minecraft.permgen_mb = permgen_mem;
            updated.minecraft.warn_insufficient_memory = win.get_warn_insufficient_memory();
            updated.minecraft.use_default_jvm_args = win.get_use_default_jvm_args();
            updated.minecraft.jvm_args = win.get_jvm_args().trim().to_string();
            updated.minecraft.jvm_preset_id = {
                let pid = win.get_jvm_preset_id().trim().to_string();
                (!pid.is_empty()).then_some(pid)
            };

            // Appearance — Other (Instance Grid + Visual Effects & Wallpaper)
            updated.appearance.icon_size = InstanceIconSize::from_index(win.get_grid_icon_size());
            updated.appearance.grid_spacing =
                InstanceGridSpacing::from_index(win.get_grid_spacing());
            updated.appearance.show_instance_name = win.get_grid_show_name();
            updated.appearance.show_mc_version = win.get_grid_show_version();
            updated.appearance.hide_sidebar_version_and_modloader =
                win.get_hide_sidebar_version_and_modloader();
            updated.appearance.label_rounded_corners = win.get_label_rounded_corners();
            ACTIVE_THEMES.with(|slot| {
                if let Some(t) = slot.borrow().as_ref() {
                    t.apply_label_rounded_corners(updated.appearance.label_rounded_corners);
                }
            });
            updated.appearance.enable_ui_animations = win.get_enable_ui_animations();
            updated.appearance.enable_blur_effects = win.get_enable_blur_effects();
            updated.appearance.enable_glass_overlays = win.get_enable_glass_overlays();
            updated.appearance.enable_hover_outlines = win.get_enable_hover_outlines();
            updated.appearance.enable_hover_gradients = win.get_enable_hover_gradients();
            updated.appearance.enable_tooltips = win.get_enable_tooltips();
            updated.appearance.tooltips_rounded_corners = win.get_tooltips_rounded_corners();
            updated.appearance.status_bar_show_instance_info =
                win.get_status_bar_show_instance_info();
            updated.appearance.status_bar_show_playtime = win.get_status_bar_show_playtime();
            updated.appearance.status_bar_show_last_played = win.get_status_bar_show_last_played();
            updated.appearance.custom_launcher_decorations = win.get_custom_launcher_decorations();
            updated.appearance.enable_theme_wallpapers = win.get_enable_theme_wallpapers();
            updated.appearance.use_custom_mc_window_title = win.get_use_custom_mc_window_title();
            updated.appearance.use_instance_icon_as_window_icon =
                win.get_use_instance_icon_as_window_icon();
            updated.appearance.wallpaper_opacity = win
                .get_wallpaper_opacity_text()
                .trim()
                .parse::<u32>()
                .unwrap_or(100)
                .min(100);
            updated.general.sort_by = InstanceSortBy::from_index(win.get_grid_sort_by());

            // Minecraft — Console
            updated.minecraft.show_console_on_launch = win.get_show_console_on_launch();
            updated.minecraft.show_console_on_crash = win.get_show_console_on_crash();
            updated.minecraft.close_console_on_exit = win.get_close_console_on_exit();
            updated.minecraft.console_autoscroll = win.get_console_autoscroll();
            updated.minecraft.console_word_wrap = win.get_console_word_wrap();
            updated.minecraft.confirm_before_clearing_console =
                win.get_confirm_before_clearing_console();
            let font_fam = win.get_console_font_family().trim().to_string();
            updated.minecraft.console_font_family = if font_fam.is_empty() {
                "JetBrains Mono".to_string()
            } else {
                font_fam
            };
            updated.minecraft.console_font_size = console_font_size;
            updated.minecraft.console_line_spacing = console_line_spacing;
            updated.minecraft.console_use_theme_font = false;
            updated.minecraft.console_colorize_levels = win.get_console_colorize_levels();
            updated.minecraft.console_show_timestamps = win.get_console_show_timestamps();
            updated.minecraft.console_max_lines = console_max_lines;
            updated.minecraft.preserve_complete_logs = win.get_preserve_complete_logs();

            // Minecraft — Tweaks
            let opt_path = |s: SharedString| {
                let t = s.trim();
                (!t.is_empty()).then(|| t.to_string())
            };
            updated.minecraft.tweaks = PerformanceTweaks {
                enable_gamemode: win.get_enable_gamemode(),
                enable_mangohud: win.get_enable_mangohud(),
                use_discrete_gpu: win.get_use_discrete_gpu(),
                use_zink: win.get_use_zink(),
                windows_high_performance_mode: win.get_windows_high_performance_mode(),
                windows_process_priority:
                    crab_launcher::core::tweaks::model::WindowsProcessPriority::from_id(
                        win.get_windows_process_priority().as_str(),
                    ),
                legacy_online_fixes: win.get_legacy_online_fixes(),
                local_skins: win.get_local_skins(),
                use_system_glfw: win.get_use_system_glfw(),
                system_glfw_path: opt_path(win.get_system_glfw_path()),
                use_system_openal: win.get_use_system_openal(),
                system_openal_path: opt_path(win.get_system_openal_path()),
                use_system_sdl: win.get_use_system_sdl(),
                system_sdl_path: opt_path(win.get_system_sdl_path()),
            };

            updated.downloads.max_concurrent = max_dl;

            if let Err(err) = updated.validate() {
                win.set_error_message(localization::message(&err.to_string()));
                return;
            }

            // Persiste atomicamente em disco ANTES de confirmar sucesso ou fechar a janela.
            if let Err(err) = svc.rt.block_on(save_config(&svc.paths, &updated)) {
                win.set_error_message(SharedString::from(format!(
                    "Failed to save settings: {err}"
                )));
                return;
            }

            svc.download_manager.apply_task_settings(
                updated.tasks.concurrent_download_limit as usize,
                updated.tasks.retry_limit,
                updated.tasks.http_timeout_secs as u64,
            );

            win.set_error_message(SharedString::new());
            win.set_has_unsaved_changes(false);
            if let Ok(mut guard) = svc.state.lock() {
                guard.config = updated.clone();
            }
            if updated.language != previous_language {
                apply_interface_language(&updated.language);
            }
            if let Some(main) = main_weak.upgrade() {
                apply_grid_appearance(&main, &updated);
                let sel = updated.last_selected_instance.clone();
                refresh_main_ui(&main, &svc.state, sel.as_deref());
                apply_main_status(&main, "Settings saved.");
            }
            if let Some(cw) = visible_console() {
                apply_console_appearance(&cw, &updated);
            }
            if close_on_success {
                window_sizes::hide(win.window());
                release_global_settings_transient_resources(&win);
            }
        };
        let persist_apply = persist_global_settings.clone();
        settings_window.on_save_clicked(move || persist_apply(false));
        settings_window.on_ok_clicked(move || persist_global_settings(true));
    }

    {
        let settings_weak = settings_window.as_weak();
        settings_window.on_close_clicked(move || {
            if let Some(win) = settings_weak.upgrade() {
                request_global_settings_close(&win);
            }
        });
    }
}

fn render_qr_pixels(content: &str) -> Option<SharedPixelBuffer<Rgb8Pixel>> {
    let (width, modules) = generate_qr_matrix(content).ok()?;
    let quiet = 4usize;
    let total = width + quiet * 2;
    let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(total as u32, total as u32);
    let pixels = buf.make_mut_slice();

    for y in 0..total {
        for x in 0..total {
            let is_dark = if x >= quiet && y >= quiet && x < quiet + width && y < quiet + width {
                modules[(y - quiet) * width + (x - quiet)]
            } else {
                false
            };
            pixels[y * total + x] = if is_dark {
                Rgb8Pixel::new(20, 20, 20)
            } else {
                Rgb8Pixel::new(255, 255, 255)
            };
        }
    }
    Some(buf)
}

fn wire_microsoft_auth_callbacks(
    main_window: &MainWindow,
    settings_window: &Rc<SettingsWindow>,
    ms_auth_window: &Rc<MicrosoftAuthWindow>,
    progress_window: &MicrosoftAuthProgressWindow,
    svc: &Services,
) {
    // Add Microsoft Account (abre janela dedicada com QR Code local e Device Code Flow)
    {
        let main_weak = main_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let auth_weak = ms_auth_window.as_weak();
        let progress_weak = progress_window.as_weak();
        let svc = svc.clone();
        settings_window.on_add_microsoft_account_clicked(move || {
            let Some(auth_win) = auth_weak.upgrade() else {
                return;
            };
            auth_win.set_user_code(SharedString::new());
            auth_win.set_verification_url(SharedString::new());
            auth_win.set_has_qr(false);
            auth_win.set_copied_feedback(false);
            auth_win.set_error_message(SharedString::new());

            let cancel = CancellationToken::new();
            if let Ok(mut guard) = svc.state.lock()
                && let Some(old) = guard.auth_cancel.replace(cancel.clone())
            {
                old.cancel();
            }
            if let Some(progress) = progress_weak.upgrade() {
                progress.set_error_message(SharedString::new());
                if progress.window().is_visible() {
                    window_sizes::hide(progress.window());
                }
            }

            if let Some(sw) = sw_weak.upgrade() {
                sw.set_accounts_error_message(SharedString::new());
            }
            auth_win.set_status_message(localization::message("Requesting sign-in code..."));
            let setup_owner = SETUP_WIN.with(|cell| cell.borrow().clone()).filter(|weak| {
                weak.upgrade()
                    .is_some_and(|setup| setup.window().is_visible())
            });
            let settings_owner = sw_weak
                .upgrade()
                .filter(|settings| settings.window().is_visible());
            let main_owner = main_weak.upgrade();
            let setup = setup_owner.as_ref().and_then(Weak::upgrade);
            let owner = setup
                .as_ref()
                .map(ComponentHandle::window)
                .or_else(|| settings_owner.as_ref().map(ComponentHandle::window))
                .or_else(|| main_owner.as_ref().map(ComponentHandle::window));
            if let Some(owner) = owner {
                window_positioning::show_modal_over(auth_win.window(), owner, 440.0, 550.0);
            } else {
                window_positioning::set_dialog_owner(auth_win.window(), None);
                let _ = auth_win.show();
            }
            let settings_owner = settings_owner.map(|settings| settings.as_weak());
            let main_owner = main_owner.map(|main| main.as_weak());

            let main_weak = main_weak.clone();
            let auth_weak = auth_weak.clone();
            let progress_weak = progress_weak.clone();
            let sw_weak = sw_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();

            rt.spawn(async move {
                let result = async {
                    let device = svc.account_manager.request_device_code(&cancel).await?;
                    let code = device.user_code.clone();
                    let qr_url = device.qr_target_url().to_owned();
                    let qr = render_qr_pixels(&qr_url);
                    let weak = auth_weak.clone();
                    let pending = cancel.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if !pending.is_cancelled()
                            && let Some(aw) = weak.upgrade()
                        {
                            aw.set_user_code(code.into());
                            aw.set_verification_url(qr_url.as_str().into());
                            if let Some(pixels) = qr {
                                aw.set_qr_image(Image::from_rgb8(pixels));
                                aw.set_has_qr(true);
                            }
                            // Não exibir spinner nem texto de espera na janela do QR Code;
                            // a autorização segue sendo aguardada silenciosamente em segundo plano.
                            aw.set_status_message(SharedString::new());
                        }
                    });
                    let tokens = svc
                        .account_manager
                        .await_device_sign_in(&device, &cancel)
                        .await?;
                    let weak = auth_weak.clone();
                    let progress = progress_weak.clone();
                    let pending = cancel.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if pending.is_cancelled() {
                            return;
                        }
                        if let (Some(auth), Some(progress)) = (weak.upgrade(), progress.upgrade())
                            && auth.window().is_visible()
                        {
                            progress.set_error_message(SharedString::new());
                            progress.set_stage_text(localization::message(
                                "Signing in to Microsoft...",
                            ));
                            let setup = setup_owner.and_then(|owner| owner.upgrade());
                            let settings = settings_owner.and_then(|owner| owner.upgrade());
                            let main = main_owner.and_then(|owner| owner.upgrade());
                            let owner = setup
                                .as_ref()
                                .map(ComponentHandle::window)
                                .or_else(|| settings.as_ref().map(ComponentHandle::window))
                                .or_else(|| main.as_ref().map(ComponentHandle::window));
                            window_positioning::position_over_parent_before_show(
                                progress.window(),
                                auth.window(),
                                390.0,
                                205.0,
                            );
                            window_positioning::set_dialog_owner(progress.window(), owner);
                            let _ = progress.show();
                            window_sizes::hide(auth.window());
                        }
                    });
                    svc.account_manager
                        .complete_microsoft_login(
                            &tokens.access_token,
                            tokens.refresh_token.as_deref().unwrap_or_default(),
                            &cancel,
                            |step| {
                                let weak = progress_weak.clone();
                                let pending = cancel.clone();
                                let _ = slint::invoke_from_event_loop(move || {
                                    if !pending.is_cancelled()
                                        && let Some(progress) = weak.upgrade()
                                    {
                                        progress.set_stage_text(localization::message(step));
                                    }
                                });
                            },
                        )
                        .await
                }
                .await;
                match result {
                    Ok(_) => {
                        reload_account_state(&svc).await;
                        let state = svc.state.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if !cancel.is_cancelled() {
                                if let Some(progress) =
                                    progress_weak.upgrade().filter(|w| w.window().is_visible())
                                {
                                    window_sizes::hide(progress.window());
                                }
                                if let Some(aw) =
                                    auth_weak.upgrade().filter(|w| w.window().is_visible())
                                {
                                    window_sizes::hide(aw.window());
                                }
                            }
                            if let Some(sw) = sw_weak.upgrade() {
                                sw.set_accounts_error_message(SharedString::new());
                                sync_settings_accounts_ui(&sw, &svc);
                            }
                            if let Some(main) = main_weak.upgrade() {
                                update_active_account_label(&main, &state);
                            }
                            let setup = SETUP_WIN
                                .with(|cell| cell.borrow().as_ref().and_then(Weak::upgrade));
                            if let Some(setup) = setup
                                && let Ok(state) = state.lock()
                            {
                                setup_ui::sync_setup_accounts(&setup, &state);
                            }
                        });
                    }
                    Err(LauncherError::Cancelled) => {}
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if !cancel.is_cancelled() {
                                match progress_weak.upgrade().filter(|w| w.window().is_visible()) {
                                    Some(progress) => {
                                        progress.set_error_message(localization::message(&msg));
                                    }
                                    _ => {
                                        if let Some(aw) = auth_weak.upgrade() {
                                            aw.set_status_message(SharedString::new());
                                            aw.set_verification_url(SharedString::new());
                                            aw.set_user_code(SharedString::new());
                                            aw.set_error_message(localization::message(&msg));
                                        }
                                    }
                                }
                            }
                        });
                    }
                }
            });
        });
    }

    // Callbacks da janela MicrosoftAuthWindow
    {
        let auth_weak = ms_auth_window.as_weak();
        ms_auth_window.on_copy_code_clicked(move |code| {
            if let Some(aw) = auth_weak.upgrade() {
                aw.set_copied_feedback(copy_text_to_clipboard(code.as_str()));
            }
        });
    }

    {
        let svc = svc.clone();
        let auth_weak = ms_auth_window.as_weak();
        ms_auth_window.on_open_browser_clicked(move |url| {
            let u = url.to_string();
            let weak = auth_weak.clone();
            let pending = svc.state.lock().ok().and_then(|state| state.auth_cancel.clone());
            svc.rt.spawn_blocking(move || {
                if open::that(u).is_err() {
                    let _ = slint::invoke_from_event_loop(move || {
                        if pending.is_some_and(|token| !token.is_cancelled())
                            && let Some(aw) = weak.upgrade() {
                                aw.set_status_message(localization::message("Could not open the browser. Scan the QR code or visit microsoft.com/link."));
                            }
                    });
                }
            });
        });
    }

    let state = svc.state.clone();
    let cancel_auth = move || {
        if let Ok(mut guard) = state.lock()
            && let Some(token) = guard.auth_cancel.take()
        {
            token.cancel();
        }
    };
    {
        let auth_weak = ms_auth_window.as_weak();
        let cancel_auth = cancel_auth.clone();
        ms_auth_window.on_cancel_clicked(move || {
            cancel_auth();
            if let Some(aw) = auth_weak.upgrade() {
                window_sizes::hide(aw.window());
            }
        });
    }
    {
        let cancel_auth = cancel_auth.clone();
        ms_auth_window.window().on_close_requested(move || {
            cancel_auth();
            slint::CloseRequestResponse::HideWindow
        });
    }
    {
        let progress = progress_window.as_weak();
        let cancel_auth = cancel_auth.clone();
        progress_window.on_cancel_clicked(move || {
            cancel_auth();
            if let Some(window) = progress.upgrade() {
                window_sizes::hide(window.window());
            }
        });
    }
    progress_window.window().on_close_requested(move || {
        cancel_auth();
        slint::CloseRequestResponse::HideWindow
    });
}

#[allow(clippy::too_many_arguments)]
fn wire_edit_instance_callbacks(
    main_window: &MainWindow,
    edit_window: &Rc<EditInstanceWindow>,
    settings_window: &Rc<SettingsWindow>,
    install_java_window: &Rc<InstallJavaWindow>,
    install_loader_window: &Rc<InstallLoaderWindow>,
    change_group_window: &Rc<ChangeGroupWindow>,
    select_java_window: &Rc<SelectJavaWindow>,
    svc: &Services,
) {
    // Callbacks das abas estendidas (Texture Packs, Shader Packs, Worlds, Servers)
    wire_edit_resources_callbacks(edit_window, svc);
    wire_edit_components_callbacks(main_window, edit_window, install_loader_window, svc);

    // Resolution Preset dropdown (instância)
    {
        let ew = edit_window.as_weak();
        let state = svc.state.clone();
        edit_window.on_resolution_preset_selected(move |preset_id| {
            let Some(win) = ew.upgrade() else { return };
            let native = state.lock().ok().and_then(|g| g.native_resolution);
            let pid = preset_id.to_string();
            if let Some((w, h)) = apply_resolution_preset(&pid, native) {
                win.set_window_width(SharedString::from(w.to_string()));
                win.set_window_height(SharedString::from(h.to_string()));
            }
            let (id, label) = resolution_preset_display(&pid, native);
            win.set_resolution_preset_id(SharedString::from(id));
            win.set_resolution_preset_label(SharedString::from(label));
        });
    }
    {
        let ew = edit_window.as_weak();
        let state = svc.state.clone();
        edit_window.on_resolution_fields_edited(move || {
            let Some(win) = ew.upgrade() else { return };
            let native = state.lock().ok().and_then(|g| g.native_resolution);
            let w: u32 = win.get_window_width().trim().parse().unwrap_or(0);
            let h: u32 = win.get_window_height().trim().parse().unwrap_or(0);
            let (id, label) = match_resolution_preset(w, h, native);
            win.set_resolution_preset_id(SharedString::from(id));
            win.set_resolution_preset_label(SharedString::from(label));
        });
    }

    // Memory Preset dropdown (instância)
    {
        let ew = edit_window.as_weak();
        edit_window.on_memory_preset_selected(move |preset_id| {
            let Some(win) = ew.upgrade() else { return };
            let pid = preset_id.to_string();
            if let Ok(mib) = pid.parse::<u32>() {
                win.set_max_memory_mb(SharedString::from(mib.to_string()));
                let min_mb: u32 = win.get_min_memory_mb().trim().parse().unwrap_or(512);
                if min_mb > mib {
                    win.set_min_memory_mb(SharedString::from(mib.min(512).to_string()));
                }
                let (id, label) = match_memory_preset(mib);
                win.set_memory_preset_id(SharedString::from(id));
                win.set_memory_preset_label(SharedString::from(label));
                win.set_memory_warning(SharedString::from(memory_warning_text(
                    mib,
                    detect_system_memory_mib(),
                    detect_available_memory_mib(),
                )));
            } else {
                win.set_memory_preset_id(SharedString::from("custom"));
                win.set_memory_preset_label(localization::message("Custom"));
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        edit_window.on_memory_fields_edited(move || {
            let Some(win) = ew.upgrade() else { return };
            let max_mb: u32 = win.get_max_memory_mb().trim().parse().unwrap_or(0);
            let (id, label) = match_memory_preset(max_mb);
            win.set_memory_preset_id(SharedString::from(id));
            win.set_memory_preset_label(SharedString::from(label));
            win.set_memory_warning(SharedString::from(memory_warning_text(
                max_mb,
                detect_system_memory_mib(),
                detect_available_memory_mib(),
            )));
        });
    }

    {
        let ew = edit_window.as_weak();
        edit_window.on_jvm_args_edited(move || {
            let Some(win) = ew.upgrade() else { return };
            win.set_use_default_jvm_args(false);
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_jvm_preset_selected(move |preset_id| {
            let Some(win) = ew.upgrade() else { return };
            let id_str = preset_id.trim().to_string();
            win.set_jvm_preset_warning(SharedString::new());
            win.set_show_preset_overwrite_confirm(false);
            if id_str.is_empty() {
                win.set_jvm_preset_id(SharedString::new());
                win.set_jvm_preset_label(localization::message("Custom"));
                win.set_use_default_jvm_args(false);
                win.set_has_unsaved_changes(true);
                return;
            }
            let Ok(g) = svc.state.lock() else { return };
            let Some(preset) = g.jvm_presets.find_by_id(&id_str).cloned() else {
                return;
            };
            let manual = if win.get_override_java() {
                let p = win.get_java_path().to_string();
                (!p.trim().is_empty()).then_some(p)
            } else {
                (!g.config.java.auto_select)
                    .then_some(g.config.java.manual_path.clone())
                    .flatten()
            };
            let java_major =
                jvm_presets_ui::resolve_effective_java_major(manual.as_deref(), &g.java_runtimes);
            if !preset.is_compatible_with_java(java_major) {
                win.set_jvm_preset_warning(SharedString::from(format!(
                    "Preset '{}' requires {} and is incompatible with the selected Java runtime.",
                    preset.name,
                    preset.java_range_label()
                )));
                return;
            }
            let cur_id = win.get_jvm_preset_id().to_string();
            let cur_args = win.get_jvm_args().to_string();
            if jvm_presets_ui::has_custom_unmatched_args(&g.jvm_presets, &cur_id, &cur_args) {
                win.set_pending_preset_id(SharedString::from(&preset.id));
                win.set_pending_preset_name(SharedString::from(&preset.name));
                win.set_show_preset_overwrite_confirm(true);
                return;
            }
            win.set_jvm_preset_id(SharedString::from(&preset.id));
            win.set_jvm_preset_label(SharedString::from(&preset.name));
            win.set_jvm_args(SharedString::from(&preset.jvm_args));
            win.set_use_default_jvm_args(preset.jvm_args.trim().is_empty());
            win.set_has_unsaved_changes(true);
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_confirm_jvm_preset_overwrite(move || {
            let Some(win) = ew.upgrade() else { return };
            let pending_id = win.get_pending_preset_id().to_string();
            win.set_show_preset_overwrite_confirm(false);
            win.set_pending_preset_id(SharedString::new());
            win.set_pending_preset_name(SharedString::new());
            let Ok(g) = svc.state.lock() else { return };
            if let Some(preset) = g.jvm_presets.find_by_id(&pending_id) {
                win.set_jvm_preset_id(SharedString::from(&preset.id));
                win.set_jvm_preset_label(SharedString::from(&preset.name));
                win.set_jvm_args(SharedString::from(&preset.jvm_args));
                win.set_use_default_jvm_args(preset.jvm_args.trim().is_empty());
                win.set_has_unsaved_changes(true);
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        edit_window.on_cancel_jvm_preset_overwrite(move || {
            if let Some(win) = ew.upgrade() {
                win.set_show_preset_overwrite_confirm(false);
                win.set_pending_preset_id(SharedString::new());
                win.set_pending_preset_name(SharedString::new());
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_manage_jvm_presets_clicked(move || {
            let Some(parent) = ew.upgrade() else { return };
            let (store_snap, java_major) = match svc.state.lock() {
                Ok(g) => {
                    let manual = if parent.get_override_java() {
                        let p = parent.get_java_path().to_string();
                        (!p.trim().is_empty()).then_some(p)
                    } else {
                        (!g.config.java.auto_select)
                            .then_some(g.config.java.manual_path.clone())
                            .flatten()
                    };
                    (
                        g.jvm_presets.clone(),
                        jvm_presets_ui::resolve_effective_java_major(
                            manual.as_deref(),
                            &g.java_runtimes,
                        ),
                    )
                }
                Err(_) => return,
            };
            MANAGE_JVM_PRESETS_WIN.with(|cell| {
                if let Some(mpw) = cell.borrow().as_ref().and_then(|w| w.upgrade()) {
                    let cur_id = parent.get_jvm_preset_id().to_string();
                    mpw.set_status_message(SharedString::new());
                    mpw.set_status_is_error(false);
                    jvm_presets_ui::populate_manage_presets_window(
                        &mpw,
                        &store_snap,
                        java_major,
                        (!cur_id.is_empty()).then_some(cur_id.as_str()),
                    );
                    window_positioning::show_modal_over(
                        mpw.window(),
                        parent.window(),
                        780.0,
                        520.0,
                    );
                }
            });
        });
    }
    // Detect Java (abre SelectJavaWindow mirando EditInstance)
    {
        let sj_win = Rc::downgrade(select_java_window);
        let ew_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_detect_java_clicked(move || {
            let Some(sj_win) = sj_win.upgrade() else {
                return;
            };
            if let Some(p) = ew_weak.upgrade() {
                prepare_java_picker(
                    &sj_win,
                    &svc,
                    SelectJavaTarget::EditInstance,
                    Some(&p.get_instance_id()),
                );
                window_positioning::show_modal_over(sj_win.window(), p.window(), 680.0, 440.0);
            }
        });
    }

    // Browse Java Executable (instância)
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_browse_java_clicked(move || {
            let edit_weak = edit_weak.clone();
            svc.rt.spawn_blocking(move || match pick_java_executable() {
                Ok(Some(path)) => {
                    let s = path.to_string_lossy().into_owned();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = edit_weak.upgrade() {
                            w.set_java_path(SharedString::from(s));
                        }
                    });
                }
                Ok(None) => {}
                Err(err) => {
                    let msg = err.to_string();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = edit_weak.upgrade() {
                            w.set_java_test_result(SharedString::from(msg));
                        }
                    });
                }
            });
        });
    }

    // Test JVM Arguments (instância)
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_test_jvm_args_clicked(move |java_path, min_s, max_s, raw_args| {
            let min_mb: u32 = min_s.trim().parse().unwrap_or(512);
            let max_mb: u32 = max_s.trim().parse().unwrap_or(2048);
            let raw = raw_args.to_string();
            let manual = java_path.trim().to_string();
            let target_java = if !manual.is_empty() {
                Some(PathBuf::from(manual))
            } else {
                svc.state
                    .lock()
                    .ok()
                    .and_then(|g| g.java_runtimes.first().map(|r| r.path.clone()))
            };
            let Some(exec) = target_java else {
                if let Some(w) = edit_weak.upgrade() {
                    let msg = localization::message("No Java runtime available to test arguments.");
                    show_result_dialog(
                        w.window(),
                        &localization::message("Test Arguments"),
                        &msg,
                        "warning",
                    );
                }
                return;
            };
            let edit_weak = edit_weak.clone();
            svc.rt.spawn(async move {
                let (ok, msg) = match test_jvm_arguments(&exec, min_mb, max_mb, &raw).await {
                    Ok(ok_msg) => (true, ok_msg),
                    Err(err) => (false, err.to_string()),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = edit_weak.upgrade() {
                        show_result_dialog(
                            w.window(),
                            &localization::message("Test Arguments"),
                            &msg,
                            if ok { "success" } else { "error" },
                        );
                    }
                });
            });
        });
    }

    // Copy JVM Arguments (instância)
    {
        let edit_weak = edit_window.as_weak();
        edit_window.on_copy_jvm_args_clicked(move |args| {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(args.trim().to_string());
            }
            if let Some(w) = edit_weak.upgrade() {
                w.set_status_message(localization::message("Copied JVM arguments to clipboard."));
            }
        });
    }

    // Open MangoHud Configuration (instância)
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_mangohud_config_clicked(move || {
            let edit_weak = edit_weak.clone();
            svc.rt.spawn_blocking(move || {
                if let Err(err) = open_mangohud_config() {
                    let msg = err.to_string();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = edit_weak.upgrade() {
                            w.set_error_message(localization::message(&msg));
                        }
                    });
                }
            });
        });
    }

    // Reset to Global (limpa todas as sobrescritas da instância e recarrega os valores globais efetivos)
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_reset_to_global_clicked(move || {
            let Some(w) = edit_weak.upgrade() else {
                return;
            };
            let global_mc = svc
                .state
                .lock()
                .map(|g| g.config.minecraft.clone())
                .unwrap_or_default();
            w.set_override_window(false);
            w.set_window_width(SharedString::from(global_mc.window_width.to_string()));
            w.set_window_height(SharedString::from(global_mc.window_height.to_string()));
            w.set_start_fullscreen(global_mc.start_fullscreen);
            w.set_use_custom_resolution(global_mc.use_custom_resolution);
            w.set_override_launcher_behavior(false);
            w.set_on_launch_behavior(global_mc.on_launch_behavior.to_index());
            w.set_reopen_on_exit(global_mc.reopen_on_exit);
            w.set_reopen_on_crash(global_mc.reopen_on_crash);
            w.set_reopen_on_kill(global_mc.reopen_on_kill);
            w.set_override_java(false);
            w.set_override_memory(false);
            w.set_min_memory_mb(SharedString::from(global_mc.min_memory_mb.to_string()));
            w.set_max_memory_mb(SharedString::from(global_mc.max_memory_mb.to_string()));
            w.set_permgen_mb(SharedString::from(global_mc.permgen_mb.to_string()));
            if let Ok(g) = svc.state.lock() {
                let global_java = (!g.config.java.auto_select)
                    .then_some(g.config.java.manual_path.as_deref())
                    .flatten();
                w.set_permgen_supported(is_permgen_supported_for_java(
                    global_java,
                    &g.java_runtimes,
                ));
            }
            w.set_override_jvm_args(false);
            w.set_use_default_jvm_args(global_mc.use_default_jvm_args);
            w.set_jvm_args(SharedString::from(&global_mc.jvm_args));
            w.set_override_console(false);
            w.set_show_console_on_launch(global_mc.show_console_on_launch);
            w.set_show_console_on_crash(global_mc.show_console_on_crash);
            w.set_close_console_on_exit(global_mc.close_console_on_exit);
            w.set_override_tweaks(false);
            w.set_enable_gamemode(global_mc.tweaks.enable_gamemode);
            w.set_enable_mangohud(global_mc.tweaks.enable_mangohud);
            w.set_use_discrete_gpu(global_mc.tweaks.use_discrete_gpu);
            w.set_use_zink(global_mc.tweaks.use_zink);
            w.set_windows_high_performance_mode(global_mc.tweaks.windows_high_performance_mode);
            w.set_windows_process_priority(SharedString::from(
                global_mc.tweaks.windows_process_priority.id(),
            ));
            w.set_local_skins(global_mc.tweaks.local_skins);
            w.set_override_native_libraries(false);
            w.set_use_system_glfw(global_mc.tweaks.use_system_glfw);
            w.set_system_glfw_path(SharedString::from(
                global_mc.tweaks.system_glfw_path.as_deref().unwrap_or(""),
            ));
            w.set_use_system_openal(global_mc.tweaks.use_system_openal);
            w.set_system_openal_path(SharedString::from(
                global_mc.tweaks.system_openal_path.as_deref().unwrap_or(""),
            ));
            w.set_use_system_sdl(global_mc.tweaks.use_system_sdl);
            w.set_system_sdl_path(SharedString::from(
                global_mc.tweaks.system_sdl_path.as_deref().unwrap_or(""),
            ));
            w.set_override_legacy_tweaks(false);
            w.set_legacy_online_fixes(global_mc.tweaks.legacy_online_fixes);
            w.set_override_account(false);
            if let Ok(g) = svc.state.lock() {
                sync_edit_account_override_dropdown(&w, &g, None);
            }
        });
    }

    // Account override dropdown selection
    {
        let ew = edit_window.as_weak();
        let svc_nl = svc.clone();
        edit_window.on_override_native_libraries_toggled(move |enabled| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Ok(g) = svc_nl.state.lock() else { return };
            let src = if enabled {
                g.instances
                    .iter()
                    .find(|i| i.id == id)
                    .and_then(|i| i.overrides.tweaks.as_ref())
                    .unwrap_or(&g.config.minecraft.tweaks)
            } else {
                &g.config.minecraft.tweaks
            };
            w.set_use_system_glfw(src.use_system_glfw);
            w.set_system_glfw_path(SharedString::from(
                src.system_glfw_path.as_deref().unwrap_or(""),
            ));
            w.set_use_system_openal(src.use_system_openal);
            w.set_system_openal_path(SharedString::from(
                src.system_openal_path.as_deref().unwrap_or(""),
            ));
            w.set_use_system_sdl(src.use_system_sdl);
            w.set_system_sdl_path(SharedString::from(
                src.system_sdl_path.as_deref().unwrap_or(""),
            ));
        });
    }
    {
        let ew = edit_window.as_weak();
        let rt = svc.rt.clone();
        edit_window.on_browse_native_lib(move |kind| {
            let ew = ew.clone();
            let kind_str = kind.to_string();
            rt.spawn_blocking(move || {
                let (title, exts): (&str, &[&str]) = if cfg!(target_os = "windows") {
                    match kind_str.as_str() {
                        "glfw" => ("Select GLFW Library (glfw3.dll)", &["dll"]),
                        "openal" => ("Select OpenAL Library (OpenAL32.dll)", &["dll"]),
                        _ => ("Select SDL Library (SDL3.dll / SDL2.dll)", &["dll"]),
                    }
                } else {
                    match kind_str.as_str() {
                        "glfw" => ("Select GLFW Shared Library (libglfw.so)", &["so"]),
                        "openal" => ("Select OpenAL Shared Library (libopenal.so)", &["so"]),
                        _ => (
                            "Select SDL Shared Library (libSDL3.so / libSDL2.so)",
                            &["so"],
                        ),
                    }
                };
                if let Ok(Some(path)) =
                    crab_launcher::platform::pick_open_file(title, "Shared Libraries", exts)
                {
                    let path_str = path.to_string_lossy().into_owned();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = ew.upgrade() {
                            match kind_str.as_str() {
                                "glfw" => w.set_system_glfw_path(SharedString::from(path_str)),
                                "openal" => w.set_system_openal_path(SharedString::from(path_str)),
                                _ => w.set_system_sdl_path(SharedString::from(path_str)),
                            }
                            w.set_has_unsaved_changes(true);
                        }
                    });
                }
            });
        });
    }
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_account_override_selected(move |selected_id| {
            let Some(w) = edit_weak.upgrade() else {
                return;
            };
            if let Ok(g) = svc.state.lock() {
                sync_edit_account_override_dropdown(&w, &g, Some(selected_id.as_str()));
            }
        });
    }

    // Open Global Settings
    {
        let sw = Rc::downgrade(settings_window);
        let ew_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_global_settings_clicked(move || {
            let Some(sw) = sw.upgrade() else { return };
            let _opening = crate::startup_diagnostics::window_open("Settings").entered();
            sw.set_content_mounted(true);
            populate_settings_window(&sw, &svc.state);
            sync_settings_accounts_ui(&sw, &svc);
            sync_settings_icon_packs_ui_async(&sw, &svc);
            match ew_weak.upgrade() {
                Some(p) => {
                    window_positioning::show_modal_over(sw.window(), p.window(), 820.0, 720.0);
                }
                _ => {
                    let _ = sw.show();
                }
            }
        });
    }

    // Change Group
    {
        let edit_weak = edit_window.as_weak();
        let cg_win = Rc::downgrade(change_group_window);
        let svc = svc.clone();
        edit_window.on_change_group_clicked(move || {
            let Some(cg_win) = cg_win.upgrade() else {
                return;
            };
            if let Some(ew) = edit_weak.upgrade()
                && populate_change_group_window(&cg_win, &svc.state, &ew.get_instance_id())
            {
                cg_win.set_instance_icon(ew.get_instance_icon());
                cg_win.set_has_instance_icon(ew.get_has_instance_icon());
                window_positioning::show_modal_over(cg_win.window(), ew.window(), 420.0, 440.0);
            }
        });
    }

    // Open Java Downloader
    {
        let ij_win = Rc::downgrade(install_java_window);
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_java_downloader_clicked(move || {
            let Some(ij_win) = ij_win.upgrade() else {
                return;
            };
            let Some(edit) = edit_weak.upgrade() else {
                return;
            };
            let Some((instance, _)) = find_instance_by_id(&svc, &edit.get_instance_id()) else {
                edit.set_error_message(localization::message(
                    "Could not find the instance to resolve its Java requirements.",
                ));
                return;
            };
            open_java_catalog(
                &ij_win,
                edit.window(),
                &svc,
                Some(InstanceJavaCatalog {
                    minecraft_version: instance.minecraft_version,
                    loader: instance.modloader_spec.map(|spec| spec.kind),
                }),
            );
        });
    }

    // Test Java Settings
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_test_java_clicked(move |path_str| {
            let p = PathBuf::from(path_str.to_string().trim());
            let edit_weak = edit_weak.clone();
            svc.rt.spawn(async move {
                let (ok, msg) = match probe_java_executable(&p, false).await {
                    Ok(rt) => (true, format!("Java OK: {}", rt.display_label())),
                    Err(err) => (false, format!("Java test failed: {err}")),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = edit_weak.upgrade() {
                        show_result_dialog(
                            w.window(),
                            &localization::message("Test Settings"),
                            &msg,
                            if ok { "success" } else { "error" },
                        );
                    }
                });
            });
        });
    }

    // Install Loader...
    {
        let edit_weak = edit_window.as_weak();
        let il_win = Rc::downgrade(install_loader_window);
        let svc = svc.clone();
        edit_window.on_install_loader_clicked(move || {
            let Some(il_win) = il_win.upgrade() else {
                return;
            };
            let Some(ew) = edit_weak.upgrade() else {
                return;
            };
            let id = ew.get_instance_id().to_string();
            let inst_info = svc.state.lock().ok().and_then(|g| {
                g.instances
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| (i.name.clone(), i.minecraft_version.clone()))
            });
            let Some((name, mc_ver)) = inst_info else {
                return;
            };
            il_win.set_instance_id(SharedString::from(&id));
            il_win.set_instance_name(SharedString::from(name));
            il_win.set_minecraft_version(SharedString::from(&mc_ver));
            il_win.set_selected_loader(0);
            il_win.set_selected_version_index(-1);
            il_win.set_error_message(SharedString::new());
            il_win.set_status_message(SharedString::new());
            match edit_weak.upgrade() {
                Some(ew) => {
                    window_positioning::show_modal_over(il_win.window(), ew.window(), 760.0, 500.0);
                }
                _ => {
                    let _ = il_win.show();
                }
            }
            trigger_loader_catalog_fetch(&il_win.as_weak(), &svc, ModloaderKind::Fabric, mc_ver);
        });
    }

    // Remove Loader
    {
        let main_weak = main_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_remove_loader_clicked(move || {
            let Some(ew) = edit_weak.upgrade() else {
                return;
            };
            let id = ew.get_instance_id().to_string();
            let main_weak = main_weak.clone();
            let edit_weak = edit_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                if let Err(err) = remove_modloader(&id, &svc.paths, &svc.instance_manager).await {
                    let msg = err.to_string();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = edit_weak.upgrade() {
                            w.set_error_message(localization::message(&msg));
                        }
                    });
                    return;
                }
                if let Ok(list) = svc.instance_manager.list_instances().await
                    && let Ok(mut g) = svc.state.lock()
                {
                    g.instances = list;
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = edit_weak.upgrade() {
                        populate_edit_instance_window(&w, &svc, &id);
                    }
                    if let Some(main) = main_weak.upgrade() {
                        refresh_main_ui(&main, &svc.state, Some(&id));
                    }
                });
            });
        });
    }

    // Open .minecraft folder
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_mc_folder_clicked(move || {
            let Some(ew) = edit_weak.upgrade() else {
                return;
            };
            let id = ew.get_instance_id().to_string();
            let dir = svc.state.lock().ok().and_then(|g| {
                g.instances
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| svc.paths.instance_game_dir(&i.dir_name))
            });
            if let Some(d) = dir {
                svc.rt.spawn_blocking(move || {
                    let _ = open_in_file_manager(&d);
                });
            }
        });
    }

    // Repair / Reload
    {
        let main_weak = main_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_repair_clicked(move || {
            if let Some(ew) = edit_weak.upgrade() {
                start_instance_installation(&main_weak, &svc, ew.get_instance_id().to_string());
            }
        });
    }
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_reload_version_clicked(move || {
            if let Some(ew) = edit_weak.upgrade() {
                let id = ew.get_instance_id().to_string();
                populate_edit_instance_window(&ew, &svc, &id);
            }
        });
    }

    // Mods: Add / Toggle / Remove / Open Folder / Refresh
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_add_mod_clicked(move |src_path| {
            let Some(ew) = edit_weak.upgrade() else {
                return;
            };
            let id = ew.get_instance_id().to_string();
            let mods_dir = svc.state.lock().ok().and_then(|g| {
                g.instances
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| svc.paths.instance_game_dir(&i.dir_name).join("mods"))
            });
            let Some(mods_dir) = mods_dir else {
                return;
            };
            let src = PathBuf::from(src_path.to_string().trim());
            let edit_weak = edit_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = import_local_mod(&mods_dir, &src).await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = edit_weak.upgrade() {
                        match res {
                            Ok(_) => populate_edit_instance_window(&w, &svc, &id),
                            Err(err) => {
                                w.set_error_message(localization::message(&err.to_string()));
                                false
                            }
                        };
                    }
                });
            });
        });
    }
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_toggle_mod_clicked(move |file_name| {
            let Some(ew) = edit_weak.upgrade() else {
                return;
            };
            let id = ew.get_instance_id().to_string();
            let mods_dir = svc.state.lock().ok().and_then(|g| {
                g.instances
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| svc.paths.instance_game_dir(&i.dir_name).join("mods"))
            });
            let Some(mods_dir) = mods_dir else {
                return;
            };
            let fname = file_name.to_string();
            let edit_weak = edit_weak.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                if let Ok(new_fname) = toggle_local_mod(&mods_dir, &fname).await {
                    let new_enabled = !new_fname.ends_with(".disabled");
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(w) = edit_weak.upgrade() else { return };
                        let model = w.get_mods();
                        for idx in 0..model.row_count() {
                            if let Some(mut item) = model.row_data(idx)
                                && item.file_name.as_str() == fname
                            {
                                item.file_name = SharedString::from(&new_fname);
                                item.enabled = new_enabled;
                                model.set_row_data(idx, item);
                                break;
                            }
                        }
                        if w.get_selected_mod_file().as_str() == fname {
                            w.set_selected_mod_file(SharedString::from(&new_fname));
                        }
                        EDIT_MOD_CACHE.with(|cache| {
                            if let Some(snapshot) = cache.borrow_mut().as_mut() {
                                for entry in &mut snapshot.entries {
                                    if entry.metadata.file_name == fname {
                                        entry.metadata.file_name = new_fname.clone();
                                        entry.metadata.enabled = new_enabled;
                                        break;
                                    }
                                }
                            }
                        });
                    });
                }
            });
        });
    }
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_remove_mod_clicked(move |file_name| {
            let Some(ew) = edit_weak.upgrade() else {
                return;
            };
            let id = ew.get_instance_id().to_string();
            let mods_dir = svc.state.lock().ok().and_then(|g| {
                g.instances
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| svc.paths.instance_game_dir(&i.dir_name).join("mods"))
            });
            let Some(mods_dir) = mods_dir else {
                return;
            };
            let fname = file_name.to_string();
            let edit_weak = edit_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let _ = remove_local_mod(&mods_dir, &fname).await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = edit_weak.upgrade() {
                        w.set_selected_mod_file(SharedString::new());
                        populate_edit_instance_window(&w, &svc, &id);
                    }
                });
            });
        });
    }
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_mods_folder_clicked(move || {
            let Some(ew) = edit_weak.upgrade() else {
                return;
            };
            let id = ew.get_instance_id().to_string();
            let dir = svc.state.lock().ok().and_then(|g| {
                g.instances
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| svc.paths.instance_game_dir(&i.dir_name).join("mods"))
            });
            if let Some(d) = dir {
                svc.rt.spawn_blocking(move || {
                    let _ = open_in_file_manager(&d);
                });
            }
        });
    }
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_refresh_mods_clicked(move || {
            if let Some(ew) = edit_weak.upgrade() {
                let id = ew.get_instance_id().to_string();
                if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                    refresh_edit_mods_ui(&ew, &svc, &inst);
                }
            }
        });
    }

    // Stop na barra inferior / Close com aviso de alterações não salvas
    modpack_ui::wire_edit_modpack(main_window, edit_window, svc);
    {
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_stop_clicked(move || {
            if let Some(ew) = edit_weak.upgrade() {
                svc.process_manager.stop_instance(&ew.get_instance_id());
            }
        });
    }
    {
        let edit_weak = edit_window.as_weak();
        edit_window.on_cancel_clicked(move || {
            if let Some(win) = edit_weak.upgrade() {
                request_instance_settings_close(&win);
            }
        });
    }

    {
        let main_weak = main_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let launch_svc = svc.clone();
        let svc = svc.clone();
        let persist_edit_settings = move |close_on_success: bool| -> bool {
            let Some(win) = edit_weak.upgrade() else {
                return false;
            };
            if close_on_success && !win.get_has_unsaved_changes() {
                window_sizes::hide(win.window());
                release_edit_instance_transient_resources(&win);
                return true;
            }
            let id = win.get_instance_id().to_string();
            let min_mem: Option<u32> = win.get_min_memory_mb().trim().parse().ok();
            let max_mem: Option<u32> = win.get_max_memory_mb().trim().parse().ok();
            let permgen_mem: Option<u32> = win.get_permgen_mb().trim().parse().ok();
            if win.get_override_memory() {
                let (Some(mn), Some(mx)) = (min_mem, max_mem) else {
                    win.set_error_message(localization::message("Invalid memory values."));
                    return false;
                };
                if mn < 128 || mx < mn {
                    win.set_error_message(localization::message(
                        "Minimum RAM must be at least 128 MiB and not exceed maximum RAM.",
                    ));
                    return false;
                }
            }

            let win_w: Option<u32> = win.get_window_width().trim().parse().ok();
            let win_h: Option<u32> = win.get_window_height().trim().parse().ok();
            if win.get_override_window() && win.get_use_custom_resolution() {
                let (Some(w), Some(h)) = (win_w, win_h) else {
                    win.set_error_message(localization::message("Invalid window dimensions."));
                    return false;
                };
                if w < 320 || h < 240 {
                    win.set_error_message(localization::message(
                        "Window resolution must be at least 320x240.",
                    ));
                    return false;
                }
            }

            let overrides = InstanceOverrides {
                override_java: win.get_override_java(),
                java_path: {
                    let s = win.get_java_path().trim().to_string();
                    if s.is_empty() { None } else { Some(s) }
                },
                override_memory: win.get_override_memory(),
                min_memory_mb: min_mem,
                max_memory_mb: max_mem,
                permgen_mb: permgen_mem,
                override_jvm_args: win.get_override_jvm_args(),
                use_default_jvm_args: Some(win.get_use_default_jvm_args()),
                jvm_args: Some(win.get_jvm_args().trim().to_string()),
                jvm_preset_id: {
                    let pid = win.get_jvm_preset_id().trim().to_string();
                    (!pid.is_empty()).then_some(pid)
                },
                override_window: win.get_override_window(),
                window_width: win_w,
                window_height: win_h,
                start_fullscreen: Some(win.get_start_fullscreen()),
                use_custom_resolution: Some(win.get_use_custom_resolution()),
                override_launcher_behavior: win.get_override_launcher_behavior(),
                on_launch_behavior: Some(LaunchBehavior::from_index(win.get_on_launch_behavior())),
                reopen_on_exit: Some(win.get_reopen_on_exit()),
                reopen_on_crash: Some(win.get_reopen_on_crash()),
                reopen_on_kill: Some(win.get_reopen_on_kill()),
                override_console: win.get_override_console(),
                show_console_on_launch: Some(win.get_show_console_on_launch()),
                show_console_on_crash: Some(win.get_show_console_on_crash()),
                close_console_on_exit: Some(win.get_close_console_on_exit()),
                override_tweaks: win.get_override_tweaks(),
                tweaks: {
                    let prev_nl = svc.state.lock().ok().and_then(|g| {
                        g.instances
                            .iter()
                            .find(|i| i.id == id)
                            .and_then(|i| i.overrides.tweaks.clone())
                    });
                    let ov_nl = win.get_override_native_libraries();
                    Some(PerformanceTweaks {
                        enable_gamemode: win.get_enable_gamemode(),
                        enable_mangohud: win.get_enable_mangohud(),
                        use_discrete_gpu: win.get_use_discrete_gpu(),
                        use_zink: win.get_use_zink(),
                        windows_high_performance_mode: win.get_windows_high_performance_mode(),
                        windows_process_priority:
                            crab_launcher::core::tweaks::model::WindowsProcessPriority::from_id(
                                win.get_windows_process_priority().as_str(),
                            ),
                        legacy_online_fixes: win.get_legacy_online_fixes(),
                        local_skins: win.get_local_skins(),
                        use_system_glfw: if ov_nl {
                            win.get_use_system_glfw()
                        } else {
                            prev_nl.as_ref().is_some_and(|p| p.use_system_glfw)
                        },
                        system_glfw_path: if ov_nl {
                            let s = win.get_system_glfw_path().trim().to_string();
                            (!s.is_empty()).then_some(s)
                        } else {
                            prev_nl.as_ref().and_then(|p| p.system_glfw_path.clone())
                        },
                        use_system_openal: if ov_nl {
                            win.get_use_system_openal()
                        } else {
                            prev_nl.as_ref().is_some_and(|p| p.use_system_openal)
                        },
                        system_openal_path: if ov_nl {
                            let s = win.get_system_openal_path().trim().to_string();
                            (!s.is_empty()).then_some(s)
                        } else {
                            prev_nl.as_ref().and_then(|p| p.system_openal_path.clone())
                        },
                        use_system_sdl: if ov_nl {
                            win.get_use_system_sdl()
                        } else {
                            prev_nl.as_ref().is_some_and(|p| p.use_system_sdl)
                        },
                        system_sdl_path: if ov_nl {
                            let s = win.get_system_sdl_path().trim().to_string();
                            (!s.is_empty()).then_some(s)
                        } else {
                            prev_nl.as_ref().and_then(|p| p.system_sdl_path.clone())
                        },
                    })
                },
                override_legacy_tweaks: win.get_override_legacy_tweaks(),
                legacy_online_fixes: Some(win.get_legacy_online_fixes()),
                local_skins: Some(win.get_local_skins()),
                override_native_libraries: win.get_override_native_libraries(),
                override_account: win.get_override_account(),
                account_id: {
                    let s = win.get_account_override_id().trim().to_string();
                    if s.is_empty() { None } else { Some(s) }
                },
            };

            win.set_error_message(SharedString::new());
            let persist_edit = {
                let id = id.clone();
                let svc = svc.clone();
                svc.rt.block_on(
                    svc.instance_manager
                        .update_instance_settings(&id, overrides),
                )
            };
            match persist_edit {
                Ok(updated) => {
                    if let Ok(mut guard) = svc.state.lock()
                        && let Some(item) = guard.instances.iter_mut().find(|i| i.id == id)
                    {
                        *item = updated.clone();
                    }
                    win.set_error_message(SharedString::new());
                    win.set_has_unsaved_changes(false);
                    if let Some(main) = main_weak.upgrade() {
                        refresh_main_ui(&main, &svc.state, Some(&updated.id));
                        apply_main_status(&main, format!("Saved settings for '{}'", updated.name));
                    }
                    if close_on_success {
                        window_sizes::hide(win.window());
                        release_edit_instance_transient_resources(&win);
                    }
                    true
                }
                Err(err) => {
                    win.set_error_message(localization::message(&err.to_string()));
                    false
                }
            }
        };
        let apply_edit = persist_edit_settings.clone();
        edit_window.on_save_clicked(move || {
            let _ = apply_edit(false);
        });
        let ok_edit = persist_edit_settings.clone();
        edit_window.on_ok_clicked(move || {
            let _ = ok_edit(true);
        });

        let launch_edit_weak = edit_window.as_weak();
        let launch_main_weak = main_window.as_weak();
        let launch_persist = persist_edit_settings.clone();
        let launch_svc_normal = launch_svc.clone();
        edit_window.on_launch_clicked(move || {
            let Some(win) = launch_edit_weak.upgrade() else {
                return;
            };
            let inst_id = win.get_instance_id().to_string();
            if inst_id.is_empty() {
                return;
            }
            if win.get_has_unsaved_changes() {
                if !launch_persist(true) {
                    return;
                }
            } else {
                window_sizes::hide(win.window());
                release_edit_instance_transient_resources(&win);
            }
            start_launch_flow(&launch_main_weak, &launch_svc_normal, inst_id);
        });

        let offline_edit_weak = edit_window.as_weak();
        let offline_main_weak = main_window.as_weak();
        let offline_persist = persist_edit_settings.clone();
        edit_window.on_launch_offline_clicked(move || {
            let Some(win) = offline_edit_weak.upgrade() else {
                return;
            };
            let inst_id = win.get_instance_id().to_string();
            if inst_id.is_empty() {
                return;
            }
            if win.get_has_unsaved_changes() {
                if !offline_persist(true) {
                    return;
                }
            } else {
                window_sizes::hide(win.window());
                release_edit_instance_transient_resources(&win);
            }
            if let Some(main) = offline_main_weak.upgrade() {
                main.invoke_launch_offline_requested(SharedString::from(inst_id));
            }
        });

        let demo_edit_weak = edit_window.as_weak();
        let demo_main_weak = main_window.as_weak();
        let demo_persist = persist_edit_settings;
        edit_window.on_launch_demo_clicked(move || {
            let Some(win) = demo_edit_weak.upgrade() else {
                return;
            };
            let inst_id = win.get_instance_id().to_string();
            if inst_id.is_empty() {
                return;
            }
            if win.get_has_unsaved_changes() {
                if !demo_persist(true) {
                    return;
                }
            } else {
                window_sizes::hide(win.window());
                release_edit_instance_transient_resources(&win);
            }
            start_launch_flow_with_mode(
                &demo_main_weak,
                &launch_svc,
                inst_id,
                false,
                LaunchMode::Demo,
            );
        });
    }
    {
        let ew = edit_window.as_weak();
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        edit_window.on_launch_as_clicked(move |account_id| {
            let Some(win) = ew.upgrade() else { return };
            let inst_id = win.get_instance_id().to_string();
            if inst_id.is_empty() {
                return;
            }
            window_sizes::hide(win.window());
            release_edit_instance_transient_resources(&win);
            start_launch_flow_with_mode(
                &main_weak,
                &svc,
                inst_id,
                false,
                LaunchMode::AsAccount(account_id.to_string()),
            );
        });
    }
    {
        let ew = edit_window.as_weak();
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        edit_window.on_launch_with_jprofiler_clicked(move || {
            let Some(win) = ew.upgrade() else { return };
            let inst_id = win.get_instance_id().to_string();
            if inst_id.is_empty() {
                return;
            }
            window_sizes::hide(win.window());
            release_edit_instance_transient_resources(&win);
            start_launch_flow_with_mode(
                &main_weak,
                &svc,
                inst_id,
                false,
                LaunchMode::WithProfiler(crab_launcher::core::tools::ProfilerKind::JProfiler),
            );
        });
    }
    {
        let ew = edit_window.as_weak();
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        edit_window.on_launch_with_visualvm_clicked(move || {
            let Some(win) = ew.upgrade() else { return };
            let inst_id = win.get_instance_id().to_string();
            if inst_id.is_empty() {
                return;
            }
            window_sizes::hide(win.window());
            release_edit_instance_transient_resources(&win);
            start_launch_flow_with_mode(
                &main_weak,
                &svc,
                inst_id,
                false,
                LaunchMode::WithProfiler(crab_launcher::core::tools::ProfilerKind::VisualVm),
            );
        });
    }
}

fn visible_console() -> Option<ConsoleWindow> {
    CONSOLE.with(|slot| {
        let slot = slot.borrow();
        let window = &slot.as_ref()?.0;
        window.window().is_visible().then(|| window.clone_strong())
    })
}

fn wire_console_entry(main: &MainWindow, themes: &ThemeBroadcaster, svc: &Services) {
    let parent = main.as_weak();
    let themes = themes.clone();
    let svc = svc.clone();
    main.on_open_console_clicked(move |id| {
        let Some(main) = parent.upgrade() else { return };
        let window = if let Some(window) = visible_console() {
            window
        } else {
            let window = match ConsoleWindow::new() {
                Ok(window) => window,
                Err(err) => {
                    apply_main_status(&main, err.to_string());
                    return;
                }
            };
            themes.apply_cached_to_theme(&window.global::<Theme>(), false);
            themes.inner.borrow_mut().console = Some(window.as_weak());
            if let Ok(state) = svc.state.lock() {
                apply_console_appearance(&window, &state.config);
            }
            window_sizes::remember(window.window(), "console");
            wire_console_callbacks(&main, &window, &svc);
            let weak = window.as_weak();
            let state = svc.state.clone();
            window.on_close_requested(move || {
                if let Some(window) = weak.upgrade() {
                    CONSOLE.with(|slot| close_dialog(&window, slot, "console_component_destroyed"));
                    if let Ok(mut state) = state.lock() {
                        state.console_open = window.window().is_visible();
                    }
                }
                quit_when_console_done(&state);
            });
            let weak = window.as_weak();
            window.window().on_close_requested(move || {
                if let Some(window) = weak.upgrade() {
                    window.invoke_close_requested();
                }
                slint::CloseRequestResponse::KeepWindowShown
            });
            CONSOLE.with(|slot| *slot.borrow_mut() = Some(DialogSession(window.clone_strong())));
            window
        };
        if let Ok(mut state) = svc.state.lock() {
            state.focused_console_id = Some(id.to_string());
            state.console_open = true;
        }
        refresh_console_window(&window, &svc.state, id.as_str());
        if main.window().is_visible() {
            window_positioning::show_centered_over(window.window(), main.window(), 840.0, 540.0);
        } else {
            window_positioning::show_centered_on_screen(
                window.window(),
                "console",
                840.0,
                540.0,
                None,
            );
        }
    });
}

fn wire_console_callbacks(
    main_window: &MainWindow,
    console_window: &ConsoleWindow,
    svc: &Services,
) {
    {
        let cw = console_window.as_weak();
        let state = svc.state.clone();
        console_window.on_search_changed(move |_| {
            if let Some(win) = cw.upgrade() {
                let id = state
                    .lock()
                    .ok()
                    .and_then(|g| g.focused_console_id.clone())
                    .unwrap_or_default();
                refresh_console_window(&win, &state, &id);
            }
        });
    }

    {
        let cw = console_window.as_weak();
        let state = svc.state.clone();
        console_window.on_copy_log_clicked(move || {
            let text = state
                .lock()
                .ok()
                .and_then(|g| {
                    let id = g.focused_console_id.as_ref()?;
                    g.console_buffers.get(id).map(|b| b.to_plain_text())
                })
                .unwrap_or_default();
            if copy_text_to_clipboard(&text)
                && let Some(win) = cw.upgrade()
            {
                win.set_copied_feedback(true);
            }
        });
    }

    {
        let cw = console_window.as_weak();
        let state = svc.state.clone();
        console_window.on_clear_clicked(move || {
            let id = match state.lock() {
                Ok(mut g) => {
                    let id = g.focused_console_id.clone().unwrap_or_default();
                    if let Some(buf) = g.console_buffers.get_mut(&id) {
                        buf.clear();
                    }
                    id
                }
                _ => String::new(),
            };
            if let Some(win) = cw.upgrade() {
                refresh_console_window(&win, &state, &id);
            }
        });
    }

    {
        let svc = svc.clone();
        console_window.on_open_log_folder_clicked(move || {
            let id = svc
                .state
                .lock()
                .ok()
                .and_then(|g| g.focused_console_id.clone());
            if let Some(id) = id {
                let im = svc.instance_manager.clone();
                let paths = svc.paths.clone();
                svc.rt.spawn(async move {
                    if let Ok(inst) = im.find_by_id(&id).await {
                        let logs_dir = paths.instance_game_dir(&inst.dir_name).join("logs");
                        let _ = tokio::task::spawn_blocking(move || {
                            let _ = std::fs::create_dir_all(&logs_dir);
                            let _ = open_in_file_manager(&logs_dir);
                        })
                        .await;
                    }
                });
            }
        });
    }

    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        console_window.on_stop_game_clicked(move || {
            let id_opt = svc
                .state
                .lock()
                .ok()
                .and_then(|g| g.focused_console_id.clone());
            if let Some(id) = id_opt {
                match main_weak.upgrade() {
                    Some(main) => {
                        main.invoke_stop_instance_clicked(SharedString::from(id));
                    }
                    _ => {
                        svc.process_manager.stop_instance(&id);
                    }
                }
            }
        });
    }
}

fn wire_launch_summary_callbacks(summary_window: &Rc<LaunchSummaryWindow>, svc: &Services) {
    {
        let sw = summary_window.as_weak();
        let state = svc.state.clone();
        summary_window.on_copy_clicked(move || {
            let text = state
                .lock()
                .map(|g| g.last_launch_summary_text.clone())
                .unwrap_or_default();
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(text);
            }
            if let Some(win) = sw.upgrade() {
                win.set_copy_feedback(localization::message(
                    "Launch configuration copied to clipboard.",
                ));
            }
        });
    }
    {
        let sw = summary_window.as_weak();
        summary_window.on_close_clicked(move || {
            if let Some(win) = sw.upgrade() {
                window_sizes::hide(win.window());
            }
        });
    }
}

fn start_launch_flow(main_weak: &Weak<MainWindow>, svc: &Services, instance_id: String) {
    start_launch_flow_with_mode(main_weak, svc, instance_id, false, LaunchMode::Normal);
}

fn start_launch_flow_with_options(
    main_weak: &Weak<MainWindow>,
    svc: &Services,
    instance_id: String,
    skip_java_compat_check: bool,
) {
    start_launch_flow_with_mode(
        main_weak,
        svc,
        instance_id,
        skip_java_compat_check,
        LaunchMode::Normal,
    );
}

fn start_launch_flow_with_mode(
    main_weak: &Weak<MainWindow>,
    svc: &Services,
    instance_id: String,
    skip_java_compat_check: bool,
    launch_mode: LaunchMode,
) {
    start_launch_flow_internal(
        main_weak,
        svc,
        instance_id,
        skip_java_compat_check,
        false,
        launch_mode,
    );
}

fn start_launch_flow_internal(
    main_weak: &Weak<MainWindow>,
    svc: &Services,
    instance_id: String,
    skip_java_compat_check: bool,
    skip_memory_warning: bool,
    launch_mode: LaunchMode,
) {
    // Nunca permite duas execuções simultâneas da mesma instância.
    if svc.process_manager.is_running(&instance_id) {
        return;
    }

    let allow_multiple = svc
        .state
        .lock()
        .map(|g| g.config.minecraft.allow_multiple_instances)
        .unwrap_or(true);
    if !allow_multiple && svc.process_manager.any_running() {
        set_status(
            main_weak,
            "Another instance is already running. Enable 'Allow multiple different instances' in Settings to run more than one.",
        );
        return;
    }

    let main_weak = main_weak.clone();
    let account_id = match &launch_mode {
        LaunchMode::AsAccount(explicit_id) => Some(explicit_id.clone()),
        _ => svc.state.lock().ok().and_then(|state| {
            state
                .accounts
                .iter()
                .find(|a| a.is_default)
                .or_else(|| state.accounts.first())
                .map(|a| a.id.clone())
        }),
    };
    let svc = svc.clone();
    let rt = svc.rt.clone();

    rt.spawn(async move {
        let launch_cancel = CancellationToken::new();
        if let Ok(mut g) = svc.state.lock() {
            g.active_install_cancel = Some(launch_cancel.clone());
        }

        set_status(&main_weak, "Checking installation...");
        let instance = match svc.instance_manager.find_by_id(&instance_id).await {
            Ok(i) => i,
            Err(err) => {
                if let Ok(mut g) = svc.state.lock() {
                    g.active_install_cancel = None;
                }
                set_status(&main_weak, format!("Launch failed: {err}"));
                return;
            }
        };

        let launch_op_id = task_progress_ui::begin_session(
            format!("Launching {}", instance.name),
            "launch",
            false,
            vec![
                task_progress_ui::TaskSlotSpec::running(
                    "launch-verify",
                    "Verify Game Files & Assets",
                    "verify",
                    "Checking...",
                ),
                task_progress_ui::TaskSlotSpec::queued(
                    "launch-java",
                    "Prepare Java Runtime",
                    "java",
                ),
                task_progress_ui::TaskSlotSpec::queued(
                    "launch-auth",
                    "Authenticate & Build Launch Plan",
                    "auth",
                ),
                task_progress_ui::TaskSlotSpec::queued(
                    "launch-start",
                    "Start Minecraft Process",
                    "launch",
                ),
            ],
        );

        let fail_launch = |main_weak: &Weak<MainWindow>, svc: &Services, msg: String| {
            if let Ok(mut g) = svc.state.lock() {
                g.active_install_cancel = None;
            }
            let is_cancelled = msg.to_ascii_lowercase().contains("cancel");
            set_status(main_weak, format!("Launch failed: {msg}"));
            task_progress_ui::finish_session(launch_op_id, Err((is_cancelled, msg)));
        };
        let update_launch_step = |step: u32, stage: String, _overall: f32, indeterminate: bool| {
            let slot_idx = step.saturating_sub(1) as usize;
            let status_txt = if indeterminate {
                match slot_idx {
                    0 => "Checking...",
                    1 => "Resolving...",
                    2 => "Running",
                    _ => "Starting...",
                }
            } else {
                "Running"
            };
            task_progress_ui::advance_to_slot(
                launch_op_id,
                slot_idx,
                status_txt,
                0.0,
                Some(stage),
                indeterminate,
            );
        };

        let (config, mut runtimes, mut caps, caps_ready) = svc
            .state
            .lock()
            .map(|g| {
                (
                    g.config.clone(),
                    g.java_runtimes.clone(),
                    g.capabilities.clone(),
                    g.capabilities_ready,
                )
            })
            .unwrap_or_else(|_| {
                (
                    LauncherConfig::default(),
                    Vec::new(),
                    SystemCapabilities::placeholder(),
                    false,
                )
            });

        let effective = EffectiveInstanceSettings::resolve(&config, &instance.overrides);
        let account_id = if let LaunchMode::AsAccount(explicit_id) = &launch_mode {
            Some(explicit_id.clone())
        } else {
            effective
                .account_id
                .as_ref()
                .filter(|id| {
                    svc.state
                        .lock()
                        .ok()
                        .is_some_and(|g| g.accounts.iter().any(|a| a.id == **id))
                })
                .cloned()
                .or(account_id)
        };
        if !caps_ready && effective.tweaks.any_enabled()
            && let Ok(detected) = tokio::task::spawn_blocking(detect_system_capabilities).await {
                caps = detected.clone();
                if let Ok(mut g) = svc.state.lock() {
                    g.capabilities = detected;
                    g.capabilities_ready = true;
                }
            }

        // 1. Garante que a instalação está presente com progresso real na TaskProgressWindow
        if instance.installation.status != InstallationStatus::Installed {
            if let Err(err) = svc
                .installer
                .install_instance(&instance_id, launch_cancel.clone(), move |p: InstallProgress| {
                    let _ = slint::invoke_from_event_loop(move || {
                        let ratio = if !p.indeterminate && p.total_files > 0 {
                            if p.total_bytes > 0 {
                                (p.downloaded_bytes as f32 / p.total_bytes as f32).clamp(0.0, 1.0)
                            } else {
                                (p.completed_files as f32 / p.total_files as f32).clamp(0.0, 1.0)
                            }
                        } else {
                            0.0
                        };
                        let overall = 0.10 + ratio * 0.40;
                        with_task_progress(|tp| {
                            tp.set_task_stage(SharedString::from(&p.message));
                            tp.set_indeterminate(p.indeterminate);
                            tp.set_overall_progress(overall);
                            tp.set_overall_percent_text(SharedString::from(format!(
                                "{:.0}%",
                                overall * 100.0
                            )));
                            if !p.indeterminate && p.total_files > 0 {
                                tp.set_progress(ratio);
                                tp.set_percent_text(SharedString::from(format!(
                                    "{:.0}%",
                                    ratio * 100.0
                                )));
                                tp.set_files_text(SharedString::from(format!(
                                    "{}/{} files",
                                    p.completed_files, p.total_files
                                )));
                                if p.total_bytes > 0 {
                                    tp.set_bytes_text(SharedString::from(format!(
                                        "{} / {}",
                                        format_bytes(p.downloaded_bytes),
                                        format_bytes(p.total_bytes)
                                    )));
                                    tp.set_speed_text(SharedString::from(format!(
                                        "{}/s",
                                        format_bytes(p.bytes_per_sec)
                                    )));
                                }
                            }
                        });
                    });
                })
                .await
            {
                fail_launch(&main_weak, &svc, err.to_string());
                return;
            }
            if let Some(spec) = instance.modloader_spec.clone() {
                let loader_profile_path = svc
                    .paths
                    .instance_dir(&instance.dir_name)
                    .join("loader-profile.json");
                if !loader_profile_path.exists() {
                    let java_exec = svc
                        .state
                        .lock()
                        .ok()
                        .and_then(|g| g.java_runtimes.first().map(|r| r.path.clone()));
                    if let Err(err) = install_modloader_with_progress(
                        &instance_id,
                        spec.kind,
                        &spec.version,
                        java_exec.as_deref(),
                        &svc.paths,
                        &svc.http_client,
                        &svc.download_manager,
                        &svc.instance_manager,
                        &launch_cancel,
                        move |mp: ModloaderInstallProgress| {
                            let _ = slint::invoke_from_event_loop(move || {
                                with_task_progress(|tp| {
                                    tp.set_task_stage(SharedString::from(&mp.stage));
                                });
                            });
                        },
                    )
                    .await
                    {
                        fail_launch(&main_weak, &svc, err.to_string());
                        return;
                    }
                }
            }
            if let Ok(reloaded) = svc.instance_manager.find_by_id(&instance_id).await
                && let Ok(mut g) = svc.state.lock()
                    && let Some(item) = g.instances.iter_mut().find(|i| i.id == instance_id) {
                        *item = reloaded;
                    }
        }
        if launch_cancel.is_cancelled() {
            fail_launch(&main_weak, &svc, "Launch cancelled.".to_string());
            return;
        }
        update_launch_step(
            2,
            "Checking libraries, assets & Java runtime...".to_string(),
            0.55,
            true,
        );

        // 2. Carrega metadados da versão e compõe com modloader (Fabric/Forge/NeoForge) se instalado
        let version_json = svc
            .paths
            .version_metadata_file(&instance.minecraft_version);
        let base_meta: VersionMetadata = match read_json(&version_json).await {
            Ok(v) => v,
            Err(err) => {
                set_status(&main_weak, format!("Launch failed: {err}"));
                return;
            }
        };
        let loader_profile_path = svc
            .paths
            .instance_dir(&instance.dir_name)
            .join("loader-profile.json");
        let loader_profile: Option<LoaderProfile> = if loader_profile_path.exists() {
            read_json(&loader_profile_path).await.ok()
        } else {
            None
        };
        let version_meta = compose_version_metadata(&base_meta, loader_profile.as_ref());

        let platform = TargetPlatform::current();
        if effective.verify_before_launch {
            let missing = verify_required_files_incremental(&version_meta, &svc.paths, &platform);
            if !missing.is_empty() {
                if effective.auto_repair_missing {
                    set_status(
                        &main_weak,
                        format!("Repairing {} missing file(s)...", missing.len()),
                    );
                    let cancel = CancellationToken::new();
                    if let Err(err) = svc
                        .installer
                        .install_instance(&instance_id, cancel, |_| {})
                        .await
                    {
                        set_status(&main_weak, format!("Auto-repair failed: {err}"));
                        return;
                    }
                } else {
                    set_status(
                        &main_weak,
                        format!(
                            "Launch blocked: {} required game file(s) missing. Run Repair or enable Auto-Repair.",
                            missing.len()
                        ),
                    );
                    return;
                }
            }
        }

        // 3. Resolve runtime Java compatível e valida compatibilidade / arquitetura
        set_status(&main_weak, "Resolving Java runtime...");
        let required_major = required_java_major(&version_meta);
        let loader = instance.modloader_spec.as_ref().map(|loader| loader.kind);
        let pin_major = JavaMajorRange::for_instance(required_major, loader).minimum();
        let mut rejected_pin = None;
        let mut pin_warning = None;
        let mut pinned_runtime = None;
        // Pins participate in automatic selection. Explicit Java paths keep their existing priority.
        if effective.manual_java_path.is_none()
            && let Some(path) = config.java.pinned_installations.get(&pin_major)
        {
            let path = PathBuf::from(path);
            let result = probe_java_for_major(&path, pin_major).await.and_then(|runtime| {
                validate_memory_for_java_arch(
                    effective.min_memory_mb,
                    effective.max_memory_mb,
                    &runtime.arch,
                )?;
                Ok(runtime)
            });
            match result {
                Ok(runtime) => pinned_runtime = Some(runtime),
                Err(error) => {
                    let warning = localization::template(
                        "Pinned Java {0} could not be used. Falling back to automatic Java selection: {1}",
                        &[&pin_major, &error],
                    ).to_string();
                    tracing::warn!(%warning);
                    set_status(&main_weak, warning.clone());
                    pin_warning = Some(warning);
                    rejected_pin = Some(tokio::fs::canonicalize(&path).await.unwrap_or(path));
                }
            }
        }

        let java_exec = if let Some(manual) = &effective.manual_java_path {
            PathBuf::from(manual)
        } else if let Some(runtime) = &pinned_runtime {
            runtime.path.clone()
        } else {
            if runtimes.is_empty() || rejected_pin.is_some() {
                runtimes = discover_java_runtimes(&svc.paths, &config.java.custom_paths).await;
            }
            if let Some(path) = &rejected_pin {
                runtimes.retain(|runtime| &runtime.path != path);
            }
            if let Some(found) = select_compatible_runtime(&runtimes, required_major) {
                found.path.clone()
            } else if config.java.auto_download {
                set_status(&main_weak, format!("Downloading Java {required_major}..."));
                let cancel = CancellationToken::new();
                match install_temurin_runtime(
                    required_major,
                    &svc.paths,
                    &svc.download_manager,
                    &cancel,
                )
                .await
                {
                    Ok(rt) => rt.path,
                    Err(err) => {
                        let failure = format!("Launch failed: {err}");
                        let status = match &pin_warning {
                            Some(warning) => format!("{failure} {warning}"),
                            None => failure,
                        };
                        set_status(&main_weak, status);
                        return;
                    }
                }
            } else {
                let failure = format!(
                    "Launch failed: Java {required_major} required. Configure or download Java in Settings."
                );
                let status = match &pin_warning {
                    Some(warning) => format!("{failure} {warning}"),
                    None => failure,
                };
                set_status(&main_weak, status);
                return;
            }
        };

        if effective.check_java_compatibility && !skip_java_compat_check {
            let probed = match pinned_runtime {
                Some(runtime) => Some(runtime),
                None => probe_java_executable(&java_exec, false).await.ok(),
            };
            if let Some(ref p) = probed
                && let Err(mem_err) = validate_memory_for_java_arch(
                    effective.min_memory_mb,
                    effective.max_memory_mb,
                    &p.arch,
                ) {
                    set_status(&main_weak, format!("Launch failed: {mem_err}"));
                    return;
                }

            let compat = crab_launcher::core::java::resolver::evaluate_java_compatibility(
                &instance.minecraft_version,
                required_major,
                instance.modloader_spec.as_ref().map(|m| m.kind),
                probed.as_ref(),
            );
            match compat {
                crab_launcher::core::java::resolver::JavaCompatibilityStatus::Compatible => {}
                crab_launcher::core::java::resolver::JavaCompatibilityStatus::Incompatible {
                    required_major: rec_major,
                    recommended_label,
                    reason,
                }
                | crab_launcher::core::java::resolver::JavaCompatibilityStatus::Unknown {
                    required_major: rec_major,
                    recommended_label,
                    reason,
                } => {
                    let cur_java_label = probed
                        .as_ref()
                        .map(|p| {
                            format!(
                                "Java {} ({}) — {}",
                                p.major_version,
                                p.version,
                                p.path.display()
                            )
                        })
                        .unwrap_or_else(|| format!("Unknown ({})", java_exec.display()));
                    let modloader_lbl = instance
                        .modloader_spec
                        .as_ref()
                        .map(|m| format!("{} {}", m.kind.short_name(), m.version))
                        .unwrap_or_else(|| "Vanilla".to_string());
                    let inst_id_c = instance.id.clone();
                    let inst_name_c = instance.name.clone();
                    let mc_ver_c = instance.minecraft_version.clone();
                    let main_weak_c = main_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        with_task_progress(|tp| {
                            window_sizes::hide(tp.window());
                        });
                        JAVA_INCOMPAT_WIN.with(|cell| {
                            if let Some(jiw) = cell.borrow().as_ref().and_then(|w| w.upgrade()) {
                                jiw.set_instance_id(SharedString::from(inst_id_c));
                                jiw.set_instance_name(SharedString::from(inst_name_c));
                                jiw.set_mc_version(SharedString::from(mc_ver_c));
                                jiw.set_modloader_label(SharedString::from(modloader_lbl));
                                jiw.set_current_java(SharedString::from(cur_java_label));
                                jiw.set_recommended_java(SharedString::from(recommended_label));
                                jiw.set_recommended_major(rec_major as i32);
                                jiw.set_reason(SharedString::from(reason));
                                if let Some(main) = main_weak_c.upgrade() {
                                    center_window_over(jiw.window(), main.window());
                                }
                                let _ = jiw.show();
                            }
                        });
                    });
                    return;
                }
            }
        }

        if config.minecraft.warn_insufficient_memory && !skip_memory_warning {
            let configured_max_mib = effective.effective_max_memory_mib();
            let avail_opt = tokio::task::spawn_blocking(detect_available_memory_mib)
                .await
                .ok()
                .flatten();
            if let Some(avail) = avail_opt
                && configured_max_mib as u64 > avail {
                    if let Ok(mut g) = svc.state.lock() {
                        g.active_install_cancel = None;
                    }
                    let inst_id_c = instance.id.clone();
                    let inst_name_c = instance.name.clone();
                    let cfg_text = format!(
                        "{} MiB ({:.1} GiB)",
                        configured_max_mib,
                        configured_max_mib as f64 / 1024.0
                    );
                    let avail_text = format!("{} MiB ({:.1} GiB)", avail, avail as f64 / 1024.0);
                    let mode_c = launch_mode.clone();
                    let main_weak_c = main_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        with_task_progress(|tp| {
                            window_sizes::hide(tp.window());
                        });
                        PENDING_MEM_WARNING_LAUNCH.with(|cell| {
                            *cell.borrow_mut() =
                                Some((inst_id_c, skip_java_compat_check, mode_c));
                        });
                        INSUFFICIENT_MEM_WIN.with(|cell| {
                            if let Some(imw) = cell.borrow().as_ref().and_then(|w| w.upgrade()) {
                                imw.set_instance_name(SharedString::from(inst_name_c));
                                imw.set_configured_memory_text(SharedString::from(cfg_text));
                                imw.set_available_memory_text(SharedString::from(avail_text));
                                if let Some(main) = main_weak_c.upgrade() {
                                    center_window_over(imw.window(), main.window());
                                }
                                let _ = imw.show();
                            }
                        });
                    });
                    return;
                }
        }

        // 4. Autenticação (Normal / Offline escolhido / Demo / Profiler / Direct Shortcut)
        let is_demo_launch = matches!(launch_mode, LaunchMode::Demo);
        let requested_profiler = match &launch_mode {
            LaunchMode::WithProfiler(kind) => Some(*kind),
            _ => None,
        };
        let creds = match launch_mode {
            LaunchMode::Normal | LaunchMode::AsAccount(_) | LaunchMode::WithProfiler(_) => {
                set_status(&main_weak, "Authenticating...");
                update_launch_step(
                    3,
                    "Authenticating & building launch plan...".to_string(),
                    0.72,
                    true,
                );
                let credentials = resolve_launch_account(&svc, &main_weak, account_id.as_deref()).await;
                match credentials {
                    Ok(c) => c,
                    Err(err) => {
                        fail_launch(&main_weak, &svc, err.to_string());
                        return;
                    }
                }
            }
            LaunchMode::Offline(offline_creds) => {
                set_status(
                    &main_weak,
                    format!("Launching offline as {}...", offline_creds.username),
                );
                update_launch_step(
                    3,
                    format!("Preparing offline launch ({})...", offline_creds.username),
                    0.72,
                    true,
                );
                offline_creds
            }
            LaunchMode::Demo => {
                set_status(&main_weak, "Preparing demo mode launch...");
                update_launch_step(3, "Preparing Minecraft Demo launch...".to_string(), 0.72, true);
                match resolve_launch_account(&svc, &main_weak, account_id.as_deref()).await {
                    Ok(c) => c,
                    Err(_) => LaunchCredentials {
                        username: "Player".to_string(),
                        uuid: offline_player_uuid("Player"),
                        access_token: "0".to_string(),
                        xuid: "0".to_string(),
                        user_type: "legacy".to_string(),
                        is_offline: true,
                    },
                }
            }
        };

        // 5. Constrói LaunchPlan e LaunchCommand centralizado (com wrappers Linux e env)
        set_status(&main_weak, "Preparing launch...");
        let effective_java_major: Option<u32> = {
            let cached = svc.state.lock().ok().and_then(|g| {
                g.java_runtimes
                    .iter()
                    .find(|r| r.path == java_exec)
                    .map(|r| r.major_version)
            });
            match cached {
                Some(m) => Some(m),
                None => probe_java_executable(&java_exec, false)
                    .await
                    .ok()
                    .map(|p| p.major_version),
            }
        };
        let mut plan = match build_launch_plan_detailed(
            &instance,
            &version_meta,
            java_exec,
            effective_java_major,
            &creds,
            &effective,
            &svc.paths,
            &platform,
            is_demo_launch,
        ) {
            Ok(p) => p,
            Err(err) => {
                fail_launch(&main_weak, &svc, err.to_string());
                return;
            }
        };
        plan.warnings.extend(pin_warning.iter().cloned());

        if let Err(err) = prepare_legacy_assets(&version_meta, &svc.paths, &plan.game_dir) {
            fail_launch(&main_weak, &svc, err.to_string());
            return;
        }

        if plan.apply_legacy_fullscreen_in_options
            && let Err(err) = ensure_legacy_fullscreen_option(&plan.game_dir) {
                plan.warnings.push(format!(
                    "Could not set legacy fullscreen in options.txt: {err}"
                ));
            }

        // Integração de Profilers (JProfiler / VisualVM)
        let mut visualvm_path_to_attach: Option<String> = None;
        let mut jprofiler_gui_to_spawn: Option<PathBuf> = None;
        if let Some(profiler_kind) = requested_profiler {
            let tools_cfg = svc
                .state
                .lock()
                .ok()
                .map(|g| g.config.tools.clone())
                .unwrap_or_default();
            match profiler_kind {
                crab_launcher::core::tools::ProfilerKind::JProfiler => {
                    let raw = tools_cfg.jprofiler_path.as_deref().unwrap_or("");
                    match crab_launcher::core::tools::jprofiler_agent_jvm_arg(
                        raw,
                        crab_launcher::core::tools::DEFAULT_JPROFILER_PORT,
                    ) {
                        Ok(agent_arg) => {
                            plan.jvm_args.insert(0, agent_arg);
                            jprofiler_gui_to_spawn =
                                crab_launcher::core::tools::resolve_jprofiler_gui(raw);
                        }
                        Err(err) => {
                            let mw = main_weak.clone();
                            let tools_sync = tools_cfg.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                tools_settings_ui::sync_tools_availability(
                                    mw.upgrade().as_ref(),
                                    None,
                                    &tools_sync,
                                );
                            });
                            fail_launch(&main_weak, &svc, err.to_string());
                            return;
                        }
                    }
                }
                crab_launcher::core::tools::ProfilerKind::VisualVm => {
                    let raw = tools_cfg.visualvm_path.as_deref().unwrap_or("");
                    if crab_launcher::core::tools::resolve_visualvm_executable(raw).is_none() {
                        let mw = main_weak.clone();
                        let tools_sync = tools_cfg.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            tools_settings_ui::sync_tools_availability(
                                mw.upgrade().as_ref(),
                                None,
                                &tools_sync,
                            );
                        });
                        fail_launch(
                            &main_weak,
                            &svc,
                            "VisualVM executable was not found or is no longer accessible."
                                .to_string(),
                        );
                        return;
                    }
                    visualvm_path_to_attach = Some(raw.to_string());
                }
            }
        }

        let resolved_tweaks =
            resolve_performance_tweaks(&effective.tweaks, &caps, plan.is_legacy_lwjgl);
        let command = build_launch_command(&plan, &resolved_tweaks);

        // O supervisor sem interface só é usado quando a sessão não precisa do console ao vivo.
        if effective.on_launch_behavior == LaunchBehavior::Close && !effective.show_console_on_launch {
            let launcher_exe = match std::env::var_os("APPIMAGE")
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .map(Ok)
                .unwrap_or_else(std::env::current_exe)
            {
                Ok(p) => p,
                Err(err) => {
                    set_status(
                        &main_weak,
                        format!("Launch failed: could not locate Crab executable for supervisor: {err}"),
                    );
                    return;
                }
            };

            let spec = SupervisorLaunchSpec {
                instance_id: instance_id.clone(),
                instance_name: instance.name.clone(),
                command,
                log_file_path: plan.game_dir.join("logs").join("crab-latest.log"),
                sensitive_values: plan.sensitive_values.clone(),
                reopen_on_exit: effective.reopen_on_exit,
                reopen_on_crash: effective.reopen_on_crash,
                reopen_on_kill: effective.reopen_on_kill,
                launcher_executable: launcher_exe,
                reopen_lock_dir: svc.paths.cache_dir.join("supervisor"),
                instance_metadata_path: Some(
                    svc.paths.instance_metadata_file(&instance.dir_name),
                ),
            };

            set_status(&main_weak, "Starting supervised Minecraft process...");
            match spawn_supervised_launch(&spec).await {
                Ok(pid) => {
                    let (use_title, use_icon) = svc
                        .state
                        .lock()
                        .map(|g| {
                            (
                                g.config.appearance.use_custom_mc_window_title,
                                g.config.appearance.use_instance_icon_as_window_icon,
                            )
                        })
                        .unwrap_or((false, false));
                    if use_title || use_icon {
                        let icon_path = if use_icon {
                            resolve_instance_icon_disk_path(
                                instance.icon_key.as_deref(),
                                &svc.paths,
                            )
                        } else {
                            None
                        };
                        crab_launcher::platform::window_customization::spawn_window_customization(
                            crab_launcher::platform::window_customization::WindowCustomizationSpec {
                                pid,
                                custom_title: use_title
                                    .then(|| format!("CrabMC: {}", instance.name)),
                                icon_path,
                            },
                        );
                    }
                    if let Some(gui) = jprofiler_gui_to_spawn.take() {
                        let _ = std::process::Command::new(gui).spawn();
                    }
                    if let Some(vvm_path) = visualvm_path_to_attach.take() {
                        let _ = crab_launcher::core::tools::attach_visualvm(&vvm_path, pid);
                    }
                    // Supervisor confirmou que o Minecraft iniciou com sucesso; encerra a GUI.
                    let _ = slint::invoke_from_event_loop(request_shutdown);
                }
                Err(err) => {
                    // Se o lançamento falhar, mantém a interface gráfica aberta com o erro.
                    set_status(&main_weak, format!("Launch failed: {err}"));
                }
            }
            return;
        }

        // O gerenciador mantém a sessão e a captura de logs enquanto o console estiver disponível.
        set_status(&main_weak, "Starting Minecraft...");
        update_launch_step(4, "Starting Minecraft process...".to_string(), 0.92, true);
        let _ = svc.instance_manager.record_last_played(&instance_id).await;
        if let Ok(mut g) = svc.state.lock() {
            g.active_install_cancel = None;
        }
        let max_lines = effective.console_max_lines.max(100);
        if let Ok(mut guard) = svc.state.lock() {
            guard.running_instances.insert(instance_id.clone());
            guard
                .console_buffers
                .insert(instance_id.clone(), ConsoleBuffer::new(max_lines));
            if !guard.console_open {
                guard.focused_console_id = Some(instance_id.clone());
            }
        }

        let show_console = effective.show_console_on_launch;
        let launch_behavior = effective.on_launch_behavior;
        let main_weak_ev = main_weak.clone();
        let state_ev = svc.state.clone();
        let im_ev = svc.instance_manager.clone();
        let rt_ev = svc.rt.clone();
        let reopen_exit = effective.reopen_on_exit;
        let reopen_crash = effective.reopen_on_crash;
        let reopen_kill = effective.reopen_on_kill;
        let show_console_crash = effective.show_console_on_crash;
        let close_console_exit = effective.close_console_on_exit;

        if let Ok(mut guard) = svc.state.lock() {
            guard
                .session_starts
                .insert(instance_id.clone(), std::time::Instant::now());
        }

        match svc
            .process_manager
            .spawn_command(plan, command, effective.preserve_complete_logs, move |event| {
                match event {
                    ProcessEvent::Started { instance_id } => {
                        task_progress_ui::finish_session(launch_op_id, Ok(()));
                        let main = main_weak_ev.clone();
                        let state = state_ev.clone();
                        let pin_warning = pin_warning.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            let main = main.upgrade();
                            if let Some(main) = &main {
                                refresh_main_ui(main, &state, Some(&instance_id));
                                apply_main_status(main, pin_warning.as_deref().unwrap_or("Running."));
                            }
                            if show_console && let Some(main) = &main {
                                main.invoke_open_console_clicked(instance_id.as_str().into());
                                if matches!(launch_behavior, LaunchBehavior::Hide | LaunchBehavior::Close)
                                    && let Some(console) = visible_console()
                                {
                                    window_positioning::set_owner(console.window(), None);
                                }
                            }
                            if let Some(main) = main {
                                match launch_behavior {
                                    LaunchBehavior::KeepOpen => {}
                                    LaunchBehavior::Minimize => main.window().set_minimized(true),
                                    LaunchBehavior::Hide => {
                                        main.set_ambient_active(false);
                                        window_sizes::hide(main.window());
                                    }
                                    LaunchBehavior::Close => {
                                        if let Ok(mut state) = state.lock() {
                                            state.close_console_state = CloseConsoleState::GameRunning;
                                        }
                                        main.set_ambient_active(false);
                                        window_sizes::hide(main.window());
                                    }
                                }
                            }
                        });
                    }
                    ProcessEvent::Log {
                        instance_id,
                        level,
                        line,
                    } => {
                        if let Ok(mut guard) = state_ev.lock() {
                            let buf = guard
                                .console_buffers
                                .entry(instance_id.clone())
                                .or_insert_with(|| ConsoleBuffer::new(max_lines));
                            buf.push(level, line);
                            // Keep process history independent of the visual model. A single
                            // pending refresh consumes all lines received before dispatch.
                            if !guard.console_open || guard.console_refresh_pending
                                || guard.focused_console_id.as_deref() != Some(instance_id.as_str())
                            {
                                return;
                            }
                            guard.console_refresh_pending = true;
                        }
                        let st = state_ev.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            let id = st.lock().ok().and_then(|mut state| {
                                state.console_refresh_pending = false;
                                state.focused_console_id.clone()
                            });
                            if let (Some(win), Some(id)) = (visible_console(), id) {
                                refresh_console_window(&win, &st, &id);
                            }
                        });
                    }
                    ProcessEvent::Exited {
                        instance_id,
                        exit_code: _,
                        exit_kind,
                    } => {
                        let msg = exit_kind.status_message();
                        let log_lvl = if exit_kind.is_crash() {
                            LogLevel::Error
                        } else {
                            LogLevel::Info
                        };
                        if exit_kind.is_crash() {
                            notify_user(
                                &state_ev,
                                &localization::message("Minecraft Exited Unexpectedly"),
                                &msg,
                                crab_launcher::platform::notifications::NotificationKind::Error,
                            );
                        }
                        let elapsed_secs = match state_ev.lock() { Ok(mut guard) => {
                            guard.running_instances.remove(&instance_id);
                            if let Some(buf) = guard.console_buffers.get_mut(&instance_id) {
                                buf.push(log_lvl, msg.clone());
                            }
                            guard
                                .session_starts
                                .remove(&instance_id)
                                .map(|s| s.elapsed().as_secs())
                        } _ => {
                            None
                        }};

                        // Registra tempo real de jogo somente para sessões que iniciaram com sucesso
                        if let Some(secs) = elapsed_secs {
                            let im_play = im_ev.clone();
                            let st_play = state_ev.clone();
                            let id_play = instance_id.clone();
                            let mw_play = main_weak_ev.clone();
                            rt_ev.spawn(async move {
                                if let Ok(updated) = im_play.record_playtime_session(&id_play, secs).await {
                                    if let Ok(mut g) = st_play.lock()
                                        && let Some(item) = g.instances.iter_mut().find(|i| i.id == id_play) {
                                            *item = updated;
                                        }
                                    let _ = slint::invoke_from_event_loop(move || {
                                        if let Some(main) = mw_play.upgrade() {
                                            refresh_main_ui(&main, &st_play, Some(&id_play));
                                        }
                                    });
                                }
                            });
                        }
                        let should_restore =
                            exit_kind.should_reopen(reopen_exit, reopen_crash, reopen_kill);
                        let mw = main_weak_ev.clone();
                        let st = state_ev.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if launch_behavior == LaunchBehavior::Close
                                && let Ok(mut state) = st.lock() {
                                    state.close_console_state = if should_restore {
                                        CloseConsoleState::Inactive
                                    } else {
                                        CloseConsoleState::GameFinished
                                    };
                                }
                            if let Some(main) = mw.upgrade() {
                                refresh_main_ui(&main, &st, Some(&instance_id));
                                apply_main_status(&main, &msg);
                                if should_restore {
                                    match launch_behavior {
                                        LaunchBehavior::Minimize => {
                                            main.window().set_minimized(false);
                                        }
                                        LaunchBehavior::Hide | LaunchBehavior::Close => {
                                            let _ = main.show();
                                        }
                                        _ => {}
                                    }
                                } else if launch_behavior == LaunchBehavior::Hide {
                                    // Se o launcher estava oculto e não deve reabrir, encerra o loop
                                    // caso nenhuma outra instância esteja em execução.
                                    let any_left = st
                                        .lock()
                                        .map(|g| !g.running_instances.is_empty())
                                        .unwrap_or(false);
                                    if !any_left {
                                        request_shutdown();
                                    }
                                }
                            }
                            if exit_kind.is_crash() && show_console_crash {
                                if let Some(main) = mw.upgrade() {
                                    main.invoke_open_console_clicked(instance_id.as_str().into());
                                }
                            } else if let Some(win) = visible_console()
                                && st.lock().is_ok_and(|state| state.focused_console_id.as_deref() == Some(instance_id.as_str()))
                            {
                                if exit_kind == ProcessExitKind::Normal && close_console_exit {
                                    win.invoke_close_requested();
                                } else {
                                    refresh_console_window(&win, &st, &instance_id);
                                }
                            }
                            if visible_console().is_none() {
                                quit_when_console_done(&st);
                            }
                        });
                    }
                }
            })
            .await
        {
            Ok(pid_opt) => {
                if let Some(pid) = pid_opt {
                    let (use_title, use_icon) = svc
                        .state
                        .lock()
                        .map(|g| {
                            (
                                g.config.appearance.use_custom_mc_window_title,
                                g.config.appearance.use_instance_icon_as_window_icon,
                            )
                        })
                        .unwrap_or((false, false));
                    if use_title || use_icon {
                        let icon_path = if use_icon {
                            resolve_instance_icon_disk_path(
                                instance.icon_key.as_deref(),
                                &svc.paths,
                            )
                        } else {
                            None
                        };
                        crab_launcher::platform::window_customization::spawn_window_customization(
                            crab_launcher::platform::window_customization::WindowCustomizationSpec {
                                pid,
                                custom_title: use_title
                                    .then(|| format!("CrabMC: {}", instance.name)),
                                icon_path,
                            },
                        );
                    }
                }
                if let Some(gui) = jprofiler_gui_to_spawn.take() {
                    svc.rt.spawn_blocking(move || {
                        let _ = std::process::Command::new(gui).spawn();
                    });
                }
                if let (Some(vvm_path), Some(pid)) = (visualvm_path_to_attach.take(), pid_opt) {
                    svc.rt.spawn_blocking(move || {
                        let _ = crab_launcher::core::tools::attach_visualvm(&vvm_path, pid);
                    });
                }
            }
            Err(err) => {
                if let Ok(mut guard) = svc.state.lock() {
                    guard.running_instances.remove(&instance_id);
                    guard.session_starts.remove(&instance_id);
                }
                // Falha ao iniciar: restaura janela principal se estava minimizada/oculta
                let mw = main_weak.clone();
                let err_text = format!("Launch failed: {err}");
                task_progress_ui::finish_session(launch_op_id, Err((false, err_text.clone())));
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(main) = mw.upgrade() {
                        main.window().set_minimized(false);
                        let _ = main.show();
                        apply_main_status(&main, err_text);
                    }
                });
            }
        }
    });
}

fn quit_when_console_done(state: &Arc<Mutex<AppState>>) {
    if state.lock().is_ok_and(|state| {
        state.close_console_state == CloseConsoleState::GameFinished
            && state.running_instances.is_empty()
    }) {
        request_shutdown();
    }
}

fn start_instance_installation(main_weak: &Weak<MainWindow>, svc: &Services, instance_id: String) {
    start_instance_installation_with_loader(main_weak, svc, instance_id, None);
}

fn start_instance_installation_with_loader(
    main_weak: &Weak<MainWindow>,
    svc: &Services,
    instance_id: String,
    modloader: Option<(ModloaderKind, String)>,
) {
    let _op_id = next_task_op_id();
    let cancel = CancellationToken::new();

    let mc_version_label = match svc.state.lock() {
        Ok(mut guard) => {
            if guard.active_installs.contains_key(&instance_id) {
                return;
            }
            guard
                .active_installs
                .insert(instance_id.clone(), cancel.clone());
            guard.active_install_cancel = Some(cancel.clone());
            guard.focused_install_id = Some(instance_id.clone());
            let mut mc_ver = String::new();
            if let Some(inst) = guard.instances.iter_mut().find(|i| i.id == instance_id) {
                mc_ver = inst.minecraft_version.clone();
                inst.set_installation_status(InstallationStatus::Installing, None);
            }
            let selected_id = guard.config.last_selected_instance.clone();
            let main_weak_ui = main_weak.clone();
            let state = svc.state.clone();
            drop(guard);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = main_weak_ui.upgrade() {
                    refresh_main_ui(&win, &state, selected_id.as_deref());
                    win.set_install_active(true);
                    win.set_install_indeterminate(true);
                    win.set_install_operation_text(localization::message(
                        "Resolving version metadata...",
                    ));
                    win.set_install_files_text(SharedString::new());
                    win.set_install_transfer_text(SharedString::new());
                }
            });
            mc_ver
        }
        _ => String::new(),
    };

    let main_weak = main_weak.clone();
    let svc = svc.clone();

    let has_loader = modloader.is_some();
    let total_components: i32 = if has_loader { 7 } else { 6 };
    let loader_row_label = modloader
        .as_ref()
        .map(|(k, v)| format!("{} {}", k.label(), v));
    let client_row_label = if mc_version_label.is_empty() {
        "Minecraft Client".to_string()
    } else {
        format!("Minecraft {mc_version_label} Client")
    };

    let progress_owner = main_weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        let make_row = |id: &str, name: String, provider: &str, status: &str| DownloadTaskRow {
            id: SharedString::from(id),
            name: SharedString::from(name),
            provider: SharedString::from(provider),
            icon: Image::default(),
            has_icon: false,
            progress: 0.0,
            status: SharedString::from(status),
            bytes_text: SharedString::new(),
        };
        let mut initial_rows = vec![
            make_row(
                "metadata",
                "Version Metadata".into(),
                "metadata",
                "Resolving...",
            ),
            make_row(
                "verify",
                "Local File Verification".into(),
                "verify",
                "Queued",
            ),
            make_row("client", client_row_label, "client", "Queued"),
            make_row(
                "libraries",
                "Java & LWJGL Libraries".into(),
                "libraries",
                "Queued",
            ),
            make_row("assets", "Game Assets".into(), "assets", "Queued"),
            make_row("natives", "Native Libraries".into(), "natives", "Queued"),
        ];
        if let Some(lbl) = loader_row_label {
            initial_rows.push(make_row("modloader", lbl, "modloader", "Queued"));
        }
        with_task_progress(|tp| {
            tp.set_task_title(localization::message("Installing Instance"));
            tp.set_task_kind(SharedString::from("minecraft"));
            tp.set_task_stage(localization::message("Resolving version metadata..."));
            tp.set_step_text(localization::template(
                "Installing component 1 of {0}",
                &[&total_components],
            ));
            tp.set_task_state(SharedString::from("Running"));
            tp.set_overall_progress(0.0);
            tp.set_overall_percent_text(SharedString::from("0%"));
            tp.set_progress(0.0);
            tp.set_percent_text(SharedString::from("0%"));
            tp.set_files_text(SharedString::new());
            tp.set_bytes_text(SharedString::new());
            tp.set_speed_text(SharedString::new());
            tp.set_eta_text(SharedString::new());
            tp.set_error_message(SharedString::new());
            tp.set_indeterminate(false);
            tp.set_can_pause(true);
            tp.set_is_paused(false);
            tp.set_is_cancelling(false);
            tp.set_completed_count(0);
            tp.set_total_count(total_components);
            tp.set_download_items(ModelRc::from(Rc::new(VecModel::from(initial_rows))));
            tp.set_elapsed_seconds(0);
            tp.set_is_finished(false);
            let owner = progress_owner.upgrade();
            window_positioning::set_owner(tp.window(), owner.as_ref().map(ComponentHandle::window));
            let _ = tp.show();
        });
    });

    svc.rt.spawn(async move {
        let progress_weak = main_weak.clone();
        let res = svc
            .installer
            .install_instance(&instance_id, cancel.clone(), move |p: InstallProgress| {
                let weak = progress_weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let ratio = if !p.indeterminate && p.total_files > 0 {
                        if p.total_bytes > 0 {
                            (p.downloaded_bytes as f32 / p.total_bytes as f32).clamp(0.0, 1.0)
                        } else {
                            (p.completed_files as f32 / p.total_files as f32).clamp(0.0, 1.0)
                        }
                    } else {
                        0.0
                    };
                    let paused_now = TASK_PAUSED.load(std::sync::atomic::Ordering::Relaxed);
                    let active_idx: usize = match p.stage {
                        InstallStage::ResolvingMetadata => 0,
                        InstallStage::CheckingLocalFiles => 1,
                        InstallStage::DownloadingClient => 2,
                        InstallStage::DownloadingLibraries => 3,
                        InstallStage::DownloadingAssets => 4,
                        InstallStage::ExtractingNatives => 5,
                        InstallStage::Verifying | InstallStage::Complete => 6,
                    };

                    with_task_progress(|tp| {
                        let items = tp.get_download_items();
                        let count = items.row_count();
                        if count > 0 {
                            let mark_done_until = active_idx.min(count);
                            for idx in 0..mark_done_until {
                                if let Some(mut row) = items.row_data(idx)
                                    && (row.progress < 1.0 || row.status.as_str() == "Queued")
                                {
                                    let was_queued = row.status.as_str() == "Queued";
                                    row.progress = 1.0;
                                    row.status = SharedString::from(if was_queued {
                                        "Cached"
                                    } else {
                                        "Done"
                                    });
                                    items.set_row_data(idx, row);
                                }
                            }
                            if active_idx < count
                                && let Some(mut row) = items.row_data(active_idx)
                            {
                                row.progress = if p.indeterminate { 0.0 } else { ratio };
                                row.status = if paused_now {
                                    SharedString::from("Paused")
                                } else if p.indeterminate {
                                    SharedString::from(match p.stage {
                                        InstallStage::ResolvingMetadata => "Resolving...",
                                        InstallStage::CheckingLocalFiles => "Checking...",
                                        InstallStage::ExtractingNatives => "Extracting...",
                                        _ => "Running",
                                    })
                                } else if ratio >= 1.0 {
                                    SharedString::from("Done")
                                } else {
                                    SharedString::from(format!("{:.0}%", ratio * 100.0))
                                };
                                if !p.indeterminate && p.total_files > 0 {
                                    let mut detail =
                                        format!("{}/{} files", p.completed_files, p.total_files);
                                    if p.total_bytes > 0 {
                                        detail.push_str(&format!(
                                            "  •  {} / {}",
                                            format_bytes(p.downloaded_bytes),
                                            format_bytes(p.total_bytes)
                                        ));
                                        if p.bytes_per_sec > 0 {
                                            detail.push_str(&format!(
                                                "  •  {}/s",
                                                format_bytes(p.bytes_per_sec)
                                            ));
                                        }
                                    }
                                    row.bytes_text = SharedString::from(detail);
                                }
                                items.set_row_data(active_idx, row);
                            }
                            let done_so_far = mark_done_until as i32;
                            let step_num = (active_idx as i32 + 1).min(total_components);
                            let overall = ((done_so_far as f32
                                + if p.indeterminate { 0.35 } else { ratio })
                                / (total_components as f32))
                                .clamp(0.0, 0.99);
                            tp.set_completed_count(done_so_far);
                            tp.set_step_text(localization::template(
                                "Installing component {0} of {1}",
                                &[&step_num, &total_components],
                            ));
                            tp.set_overall_progress(overall);
                            tp.set_overall_percent_text(SharedString::from(format!(
                                "{:.0}%",
                                overall * 100.0
                            )));
                        }
                        tp.set_task_stage(SharedString::from(&p.message));
                    });
                    if let Some(win) = weak.upgrade() {
                        win.set_install_active(true);
                        win.set_install_operation_text(SharedString::from(&p.message));
                        win.set_install_indeterminate(p.indeterminate);
                        if !p.indeterminate && p.total_files > 0 {
                            win.set_install_progress(ratio);
                            win.set_install_files_text(SharedString::from(format!(
                                "{}/{} files",
                                p.completed_files, p.total_files
                            )));
                            if p.total_bytes > 0 {
                                win.set_install_transfer_text(SharedString::from(format!(
                                    "{} / {} • {}/s",
                                    format_bytes(p.downloaded_bytes),
                                    format_bytes(p.total_bytes),
                                    format_bytes(p.bytes_per_sec)
                                )));
                            }
                        }
                    }
                });
            })
            .await;

        let final_res = match res {
            Ok(()) => {
                if cancel.is_cancelled() {
                    Err(LauncherError::Cancelled)
                } else if let Some((kind, loader_ver)) = modloader {
                    set_status(
                        &main_weak,
                        format!("Installing {} {}...", kind.label(), loader_ver),
                    );
                    let stage_msg = format!("Installing {} {}...", kind.label(), loader_ver);
                    let _ = slint::invoke_from_event_loop(move || {
                        with_task_progress(|tp| {
                            let items = tp.get_download_items();
                            for idx in 0..6.min(items.row_count()) {
                                if let Some(mut row) = items.row_data(idx)
                                    && row.progress < 1.0
                                {
                                    let was_queued = row.status.as_str() == "Queued";
                                    row.progress = 1.0;
                                    row.status = SharedString::from(if was_queued {
                                        "Cached"
                                    } else {
                                        "Done"
                                    });
                                    items.set_row_data(idx, row);
                                }
                            }
                            if let Some(mut row) = items.row_data(6) {
                                row.status = SharedString::from("Resolving...");
                                row.progress = 0.0;
                                items.set_row_data(6, row);
                            }
                            tp.set_task_kind(SharedString::from("modloader"));
                            tp.set_completed_count(6);
                            tp.set_step_text(localization::template(
                                "Installing component 7 of {0}",
                                &[&total_components],
                            ));
                            tp.set_task_stage(SharedString::from(stage_msg));
                            let overall = 6.0 / (total_components as f32);
                            tp.set_overall_progress(overall);
                            tp.set_overall_percent_text(SharedString::from(format!(
                                "{:.0}%",
                                overall * 100.0
                            )));
                        });
                    });
                    let java_exec = svc
                        .state
                        .lock()
                        .ok()
                        .and_then(|g| g.java_runtimes.first().map(|r| r.path.clone()));
                    match install_modloader_with_progress(
                        &instance_id,
                        kind,
                        &loader_ver,
                        java_exec.as_deref(),
                        &svc.paths,
                        &svc.http_client,
                        &svc.download_manager,
                        &svc.instance_manager,
                        &cancel,
                        move |mp: ModloaderInstallProgress| {
                            let _ = slint::invoke_from_event_loop(move || {
                                let paused_now =
                                    TASK_PAUSED.load(std::sync::atomic::Ordering::Relaxed);
                                with_task_progress(|tp| {
                                    tp.set_task_stage(SharedString::from(&mp.stage));
                                    let r = if !mp.indeterminate && mp.total_files > 0 {
                                        (mp.completed_files as f32 / mp.total_files as f32)
                                            .clamp(0.0, 1.0)
                                    } else {
                                        0.0
                                    };
                                    let items = tp.get_download_items();
                                    if let Some(mut row) = items.row_data(6) {
                                        row.progress = r;
                                        row.status = if paused_now {
                                            SharedString::from("Paused")
                                        } else if mp.indeterminate {
                                            SharedString::from("Running")
                                        } else if r >= 1.0 {
                                            SharedString::from("Done")
                                        } else {
                                            SharedString::from(format!("{:.0}%", r * 100.0))
                                        };
                                        if !mp.indeterminate && mp.total_files > 0 {
                                            row.bytes_text = SharedString::from(format!(
                                                "{}/{} files",
                                                mp.completed_files, mp.total_files
                                            ));
                                        }
                                        items.set_row_data(6, row);
                                    }
                                    let overall = ((6.0 + if mp.indeterminate { 0.3 } else { r })
                                        / (total_components as f32))
                                        .clamp(0.0, 0.99);
                                    tp.set_overall_progress(overall);
                                    tp.set_overall_percent_text(SharedString::from(format!(
                                        "{:.0}%",
                                        overall * 100.0
                                    )));
                                });
                            });
                        },
                    )
                    .await
                    {
                        Ok(_) => Ok(()),
                        Err(LauncherError::Cancelled) => {
                            let _ = svc
                                .instance_manager
                                .update_installation_status(
                                    &instance_id,
                                    InstallationStatus::Incomplete,
                                    Some("Installation was cancelled.".to_string()),
                                )
                                .await;
                            Err(LauncherError::Cancelled)
                        }
                        Err(err) => {
                            let _ = svc
                                .instance_manager
                                .update_installation_status(
                                    &instance_id,
                                    InstallationStatus::Failed,
                                    Some(format!("Modloader install failed: {err}")),
                                )
                                .await;
                            Err(err)
                        }
                    }
                } else {
                    Ok(())
                }
            }
            Err(err) => Err(err),
        };

        let (tp_state, tp_ok, is_cancelled) = match &final_res {
            Ok(()) => ("Completed", true, false),
            Err(LauncherError::Cancelled) => ("Cancelled", false, true),
            Err(_) => ("Failed", false, false),
        };
        let status_msg = match &final_res {
            Ok(()) => "Installation complete.".to_string(),
            Err(LauncherError::Cancelled) => "Installation cancelled.".to_string(),
            Err(err) => format!("Installation failed: {err}"),
        };
        let tp_stage = status_msg.clone();
        let _ = slint::invoke_from_event_loop(move || {
            with_task_progress(|tp| {
                let items = tp.get_download_items();
                let count = items.row_count();
                for idx in 0..count {
                    if let Some(mut row) = items.row_data(idx) {
                        if tp_ok {
                            if row.progress < 1.0 {
                                let was_queued = row.status.as_str() == "Queued";
                                row.progress = 1.0;
                                row.status =
                                    SharedString::from(if was_queued { "Cached" } else { "Done" });
                                items.set_row_data(idx, row);
                            }
                        } else if row.status.as_str() != "Done"
                            && row.status.as_str() != "Cached"
                            && row.status.as_str() != "Queued"
                        {
                            row.status = SharedString::from(if is_cancelled {
                                "Cancelled"
                            } else {
                                "Failed"
                            });
                            items.set_row_data(idx, row);
                        }
                    }
                }
                tp.set_task_state(SharedString::from(tp_state));
                tp.set_task_stage(SharedString::from(&tp_stage));
                tp.set_indeterminate(false);
                tp.set_is_paused(false);
                tp.set_is_cancelling(false);
                tp.set_is_finished(true);
                if tp_ok {
                    tp.set_completed_count(total_components);
                    tp.set_overall_progress(1.0);
                    tp.set_overall_percent_text(SharedString::from("100%"));
                    tp.set_progress(1.0);
                    tp.set_percent_text(SharedString::from("100%"));
                    tp.set_error_message(SharedString::new());
                    window_sizes::hide(tp.window());
                } else {
                    tp.set_error_message(SharedString::from(tp_stage));
                }
            });
        });

        let refreshed = svc.instance_manager.list_instances().await.ok();

        let (selected_id, any_active) = match svc.state.lock() {
            Ok(mut guard) => {
                guard.active_installs.remove(&instance_id);
                guard.active_install_cancel = None;
                if guard.focused_install_id.as_deref() == Some(&instance_id) {
                    guard.focused_install_id = guard.active_installs.keys().next().cloned();
                }
                if let Some(list) = refreshed {
                    guard.instances = list;
                }
                (
                    guard.config.last_selected_instance.clone(),
                    !guard.active_installs.is_empty(),
                )
            }
            _ => (None, false),
        };

        let state = svc.state.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(win) = main_weak.upgrade() {
                refresh_main_ui(&win, &state, selected_id.as_deref());
                if !any_active {
                    win.set_install_active(false);
                }
                apply_main_status(&win, status_msg);
            }
        });
    });
}

fn trigger_manifest_fetch(
    main_weak: &Weak<MainWindow>,
    add_weak: &Weak<AddInstanceWindow>,
    svc: &Services,
) {
    if let Some(win) = add_weak.upgrade() {
        win.set_is_loading(true);
        win.set_error_message(SharedString::new());
        win.set_notice_message(SharedString::new());
    }
    set_status(main_weak, "Fetching Minecraft version manifest...");

    let main_weak = main_weak.clone();
    let add_weak = add_weak.clone();
    let svc = svc.clone();

    svc.rt.spawn(async move {
        match svc.manifest_service.fetch_or_cached().await {
            Ok(loaded) => {
                let versions = loaded.manifest.all_versions();
                let latest_release = Some(loaded.manifest.latest.release.clone());
                let source = loaded.source;

                if let Ok(mut guard) = svc.state.lock() {
                    guard.versions = versions;
                    guard.latest_release = latest_release;
                    guard.manifest_loaded = true;
                }

                let state = svc.state.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = add_weak.upgrade() {
                        win.set_is_loading(false);
                        match source {
                            ManifestSource::Network => win.set_notice_message(SharedString::new()),
                            ManifestSource::CacheFallback => {
                                win.set_notice_message(localization::message(
                                    "Offline mode: showing cached Minecraft versions.",
                                ));
                            }
                        }
                        refresh_filtered_versions(&win, &state, true);
                    }
                    if let Some(main) = main_weak.upgrade() {
                        let status = match source {
                            ManifestSource::Network => "Ready",
                            ManifestSource::CacheFallback => {
                                "Using cached Minecraft versions (offline)"
                            }
                        };
                        apply_main_status(&main, status);
                    }
                });
            }
            Err(err) => {
                let msg = err.to_string();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = add_weak.upgrade() {
                        win.set_is_loading(false);
                        win.set_error_message(localization::message(&msg));
                    }
                    if let Some(main) = main_weak.upgrade() {
                        apply_main_status(&main, "Failed to fetch Minecraft versions");
                    }
                });
            }
        }
    });
}

fn refresh_filtered_versions(
    add_win: &AddInstanceWindow,
    state: &Arc<Mutex<AppState>>,
    select_default_release: bool,
) {
    let query = add_win.get_search_query().to_string().to_lowercase();
    let show_releases = add_win.get_show_releases();
    let show_snapshots = add_win.get_show_snapshots();
    let show_betas = add_win.get_show_betas();
    let show_alphas = add_win.get_show_alphas();
    let current_selected = add_win.get_selected_version_id().to_string();

    let (filtered, latest_release) = match state.lock() {
        Ok(guard) => {
            let latest_rel = guard.latest_release.clone();
            let items: Vec<VersionItem> = guard
                .versions
                .iter()
                .filter(|v| match v.version_type {
                    VersionType::Release => show_releases,
                    VersionType::Snapshot => show_snapshots,
                    VersionType::OldBeta => show_betas,
                    VersionType::OldAlpha => show_alphas,
                    _ => false,
                })
                .filter(|v| query.is_empty() || v.id.to_lowercase().contains(&query))
                .map(|v| VersionItem {
                    recommended: latest_rel.as_deref() == Some(v.id.as_str()),
                    id: SharedString::from(&v.id),
                    version_type: localization::message(v.version_type.label()),
                    release_date: SharedString::from(v.formatted_release_date()),
                    is_snapshot: v.version_type == VersionType::Snapshot,
                })
                .collect();
            (items, latest_rel)
        }
        Err(_) => (Vec::new(), None),
    };

    let next_selected = if select_default_release {
        latest_release
            .filter(|id| filtered.iter().any(|item| item.id.as_str() == id))
            .or_else(|| filtered.first().map(|item| item.id.to_string()))
            .unwrap_or_default()
    } else if filtered
        .iter()
        .any(|item| item.id.as_str() == current_selected)
    {
        current_selected
    } else {
        filtered
            .first()
            .map(|item| item.id.to_string())
            .unwrap_or_default()
    };

    add_win.set_versions(ModelRc::from(Rc::new(VecModel::from(filtered))));
    add_win.set_selected_version_id(SharedString::from(&next_selected));
    if add_win.get_active_source() == 0
        && !add_win.get_user_edited_name()
        && !next_selected.is_empty()
    {
        add_win.set_instance_name(SharedString::from(&next_selected));
    }
}

fn refresh_main_ui(win: &MainWindow, state: &Arc<Mutex<AppState>>, selected_id: Option<&str>) {
    let Ok(guard) = state.lock() else {
        return;
    };

    let icons_dir = AppPaths::resolve().map(|p| p.icons_dir()).ok();
    let group_map: HashMap<&str, &str> = guard
        .groups
        .iter()
        .map(|g| (g.id.as_str(), g.name.as_str()))
        .collect();

    let to_ui_item = |inst: &InstanceMetadata| -> InstanceItem {
        let gname = inst
            .group_id
            .as_deref()
            .and_then(|gid| group_map.get(gid).copied())
            .unwrap_or("Ungrouped");
        let modloader_str = inst
            .modloader_spec
            .as_ref()
            .map(|s| format!("{} {}", s.kind.short_name(), s.version))
            .unwrap_or_default();
        let modloader_kind_str = inst
            .modloader_spec
            .as_ref()
            .map(|s| match s.kind {
                ModloaderKind::Fabric => "fabric",
                ModloaderKind::Forge => "forge",
                ModloaderKind::NeoForge => "neoforge",
                ModloaderKind::Quilt => "quilt",
                ModloaderKind::LiteLoader => "liteloader",
            })
            .unwrap_or("");
        let (custom_icon, has_custom_icon) =
            load_instance_icon_image(inst.icon_key.as_deref(), icons_dir.as_deref());
        let playtime_text = if inst.playtime.total_playtime_secs > 0 {
            inst.playtime.formatted_total()
        } else {
            String::new()
        };
        let last_played_text = inst
            .last_played
            .map(format_utc_as_local)
            .unwrap_or_default();

        InstanceItem {
            id: SharedString::from(&inst.id),
            name: SharedString::from(&inst.name),
            minecraft_version: SharedString::from(&inst.minecraft_version),
            version_type: localization::message(inst.version_type.label()),
            modloader: SharedString::from(modloader_str),
            modloader_kind: SharedString::from(modloader_kind_str),
            custom_icon,
            has_custom_icon,
            playtime_text: SharedString::from(playtime_text),
            last_played_text: SharedString::from(last_played_text),
            group_id: SharedString::from(inst.group_id.as_deref().unwrap_or("")),
            group_name: SharedString::from(gname),
            install_status_code: SharedString::from(inst.installation.status.code()),
            install_status_label: localization::message(inst.installation.status.label()),
            install_error: SharedString::from(
                inst.installation.last_error.as_deref().unwrap_or(""),
            ),
            is_running: guard.running_instances.contains(&inst.id),
        }
    };

    let mut sorted_instances = guard.instances.clone();
    sort_instances_in_place(
        &mut sorted_instances,
        guard.config.general.sort_by,
        &guard.config.general.manual_order,
    );

    // Share the decoded Slint images between flat rows, groups and selection.
    let all_items: Vec<InstanceItem> = sorted_instances.iter().map(to_ui_item).collect();

    let has_groups = !guard.groups.is_empty();
    win.set_has_groups(has_groups);

    if has_groups {
        let mut sections: Vec<GroupSectionItem> = Vec::new();
        for g in &guard.groups {
            let group_instances: Vec<InstanceItem> = sorted_instances
                .iter()
                .zip(&all_items)
                .filter(|(i, _)| i.group_id.as_deref() == Some(g.id.as_str()))
                .map(|(_, item)| item.clone())
                .collect();
            let (custom_icon, has_custom_icon) =
                load_instance_icon_image(g.icon_key.as_deref(), icons_dir.as_deref());
            sections.push(GroupSectionItem {
                id: SharedString::from(&g.id),
                name: SharedString::from(&g.name),
                collapsed: g.collapsed,
                is_ungrouped: false,
                custom_icon,
                has_custom_icon,
                instances: ModelRc::from(Rc::new(VecModel::from(group_instances))),
            });
        }

        // Instâncias sem grupo ou com group_id órfão vão para "Ungrouped".
        let ungrouped: Vec<InstanceItem> = sorted_instances
            .iter()
            .zip(&all_items)
            .filter(|(i, _)| {
                i.group_id
                    .as_deref()
                    .map(|gid| !group_map.contains_key(gid))
                    .unwrap_or(true)
            })
            .map(|(_, item)| item.clone())
            .collect();
        if !ungrouped.is_empty() {
            sections.push(GroupSectionItem {
                id: SharedString::new(),
                name: localization::message("Ungrouped"),
                collapsed: false,
                is_ungrouped: true,
                custom_icon: Image::default(),
                has_custom_icon: false,
                instances: ModelRc::from(Rc::new(VecModel::from(ungrouped))),
            });
        }
        win.set_group_sections(ModelRc::from(Rc::new(VecModel::from(sections))));
    } else {
        win.set_group_sections(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));
    }

    win.set_instances(ModelRc::from(Rc::new(VecModel::from(all_items))));
    drop(guard);
    refresh_selection_ui(win, state, selected_id);
    update_active_account_label(win, state);
}

fn refresh_selection_ui(win: &MainWindow, state: &Arc<Mutex<AppState>>, selected_id: Option<&str>) {
    let Ok(guard) = state.lock() else {
        return;
    };
    let selected = selected_id.and_then(|id| guard.instances.iter().find(|i| i.id == id));
    match selected {
        Some(inst) => {
            let gname = inst
                .group_id
                .as_deref()
                .and_then(|gid| guard.groups.iter().find(|g| g.id == gid))
                .map(|g| g.name.as_str())
                .unwrap_or("Ungrouped");
            let modloader_str = inst
                .modloader_spec
                .as_ref()
                .map(|s| format!("{} {}", s.kind.short_name(), s.version))
                .unwrap_or_default();
            let modloader_kind_str = inst
                .modloader_spec
                .as_ref()
                .map(|s| match s.kind {
                    ModloaderKind::Fabric => "fabric",
                    ModloaderKind::Forge => "forge",
                    ModloaderKind::NeoForge => "neoforge",
                    ModloaderKind::Quilt => "quilt",
                    ModloaderKind::LiteLoader => "liteloader",
                })
                .unwrap_or("");
            let (custom_icon, has_custom_icon) = win
                .get_instances()
                .iter()
                .find(|row| row.id.as_str() == inst.id.as_str())
                .map(|row| (row.custom_icon, row.has_custom_icon))
                .unwrap_or_default();
            let playtime_str = if inst.playtime.total_playtime_secs > 0 {
                inst.playtime.formatted_total()
            } else {
                String::new()
            };
            let last_played_str = inst
                .last_played
                .map(format_utc_as_local)
                .unwrap_or_default();

            win.set_selected_instance_id(SharedString::from(&inst.id));
            win.set_selected_instance_name(SharedString::from(&inst.name));
            win.set_selected_instance_version(SharedString::from(&inst.minecraft_version));
            win.set_selected_instance_modloader(SharedString::from(modloader_str));
            win.set_selected_instance_modloader_kind(SharedString::from(modloader_kind_str));
            win.set_selected_instance_playtime(SharedString::from(playtime_str));
            win.set_selected_instance_last_played(SharedString::from(last_played_str));
            win.set_selected_instance_last_session(
                inst.last_played
                    .map(|date| {
                        date.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M:%S %:z")
                            .to_string()
                    })
                    .unwrap_or_default()
                    .into(),
            );
            win.set_selected_instance_icon(custom_icon);
            win.set_selected_instance_has_icon(has_custom_icon);
            win.set_selected_instance_type(localization::message(inst.version_type.label()));
            win.set_selected_instance_group_name(SharedString::from(gname));
            win.set_selected_instance_status_code(SharedString::from(
                inst.installation.status.code(),
            ));
            win.set_selected_instance_status_label(localization::message(
                inst.installation.status.label(),
            ));
            win.set_selected_instance_error(SharedString::from(
                inst.installation.last_error.as_deref().unwrap_or(""),
            ));
            win.set_selected_instance_running(guard.running_instances.contains(&inst.id));
        }
        None => {
            win.set_selected_instance_id(SharedString::new());
            win.set_selected_instance_name(SharedString::new());
            win.set_selected_instance_version(SharedString::new());
            win.set_selected_instance_modloader(SharedString::new());
            win.set_selected_instance_modloader_kind(SharedString::new());
            win.set_selected_instance_playtime(SharedString::new());
            win.set_selected_instance_last_played(SharedString::new());
            win.set_selected_instance_last_session(SharedString::new());
            win.set_selected_instance_has_icon(false);
            win.set_selected_instance_type(SharedString::new());
            win.set_selected_instance_group_name(localization::message("Ungrouped"));
            win.set_selected_instance_status_code(SharedString::from("not_installed"));
            win.set_selected_instance_status_label(localization::message("Not installed"));
            win.set_selected_instance_error(SharedString::new());
            win.set_selected_instance_running(false);
        }
    }
}

fn update_active_account_label(win: &MainWindow, state: &Arc<Mutex<AppState>>) {
    if let Ok(guard) = state.lock() {
        let active = guard
            .accounts
            .iter()
            .find(|a| a.is_default)
            .or_else(|| guard.accounts.first());

        match active {
            Some(acc) => {
                win.set_has_active_account(true);
                win.set_active_account_name(SharedString::from(&acc.username));
                win.set_active_account_avatar(account_avatar(&guard, acc));
                win.set_active_account_offline(acc.kind == AccountKind::Offline);
            }
            None => {
                win.set_has_active_account(false);
                win.set_active_account_name(SharedString::new());
                win.set_active_account_avatar(Image::default());
                win.set_active_account_offline(false);
            }
        }

        win.set_accounts(account_items(&guard));
    }
}

fn apply_console_appearance(win: &ConsoleWindow, cfg: &LauncherConfig) {
    win.set_autoscroll(cfg.minecraft.console_autoscroll);
    win.set_word_wrap(cfg.minecraft.console_word_wrap);
    win.set_show_timestamps(cfg.minecraft.console_show_timestamps);
    win.set_colorize_levels(cfg.minecraft.console_colorize_levels);
    win.set_use_theme_font(false);
    win.set_custom_font_family(SharedString::from(&cfg.minecraft.console_font_family));
    let sz = cfg.minecraft.console_font_size as f32;
    win.set_console_font_size(sz);
    win.set_base_font_size(sz);
    win.set_line_spacing(cfg.minecraft.console_line_spacing as f32);
    win.set_confirm_before_clear(cfg.minecraft.confirm_before_clearing_console);
}

fn apply_capabilities_to_settings(win: &SettingsWindow, caps: &SystemCapabilities) {
    let total_mib = detect_system_memory_mib();
    let avail_mib = detect_available_memory_mib();
    let total_str = format_mib_display(total_mib);
    let avail_str = format_mib_display(avail_mib);

    win.set_is_linux(cfg!(target_os = "linux"));
    win.set_is_windows(cfg!(target_os = "windows"));
    win.set_system_ram_display(SharedString::from(&total_str));
    win.set_system_avail_ram_display(SharedString::from(&avail_str));
    win.set_system_ram_total_mib(total_mib.unwrap_or(16384) as i32);

    win.set_gamemode_available(caps.gamemode.is_available());
    win.set_gamemode_status(localization::message(&caps.gamemode.short_label()));
    win.set_mangohud_available(caps.mangohud.is_available());
    win.set_mangohud_status(localization::message(&caps.mangohud.short_label()));
    win.set_mangohud_has_config(caps.mangohud_config_path.is_some());
    win.set_discrete_gpu_available(caps.gpu.has_discrete_gpu());
    win.set_gpu_detail(SharedString::from(&caps.gpu.detail));
    win.set_zink_available(caps.zink.is_available());
    win.set_zink_status(localization::message(&caps.zink.short_label()));

    win.set_sys_os(SharedString::from(&caps.os_name));
    win.set_sys_arch(SharedString::from(&caps.cpu_arch));
    win.set_sys_ram(SharedString::from(format!(
        "{total_str} (Available: {avail_str})"
    )));
    win.set_sys_gpu(SharedString::from(caps.gpu.primary_adapter_label()));
    win.set_sys_session(SharedString::from(&caps.display_session));
    win.set_sys_gamemode(localization::message(&caps.gamemode.short_label()));
    win.set_sys_mangohud(localization::message(&caps.mangohud.short_label()));
    win.set_sys_vulkan(SharedString::from(&caps.vulkan_detail));
    let report = format_system_info_report_from_caps(caps);
    let localized = report
        .lines()
        .map(|line| localization::message(line).to_string())
        .collect::<Vec<_>>()
        .join("\n");
    win.set_system_info_text(localized.into());
}

fn populate_settings_window(win: &SettingsWindow, state: &Arc<Mutex<AppState>>) {
    win.set_has_unsaved_changes(false);
    win.set_error_message(SharedString::new());
    if let Ok(guard) = state.lock() {
        let cfg = &guard.config;
        win.set_selected_interface_font(cfg.appearance.interface_font as i32);
        win.set_active_font_label(cfg.appearance.interface_font.label().into());
        win.set_interface_font_options(ModelRc::new(VecModel::from(
            InterfaceFont::ALL
                .map(|font| InterfaceFontOption {
                    label: font.label().into(),
                    family: font.family().into(),
                    weight: font.weight(),
                })
                .to_vec(),
        )));
        drop(guard);
        if let Ok(paths) = AppPaths::resolve() {
            populate_fonts_dropdown(win, state, &paths);
        }
        let Ok(guard) = state.lock() else { return };
        let cfg = &guard.config;
        win.set_language(SharedString::from(&cfg.language));
        win.set_language_options(ModelRc::from(Rc::new(VecModel::from(
            build_language_options(),
        ))));
        win.set_confirm_instance_delete(cfg.general.confirm_instance_delete);
        win.set_automatically_check_for_updates(cfg.general.automatically_check_for_updates);
        win.set_rename_folder_policy(match cfg.general.rename_folder_policy {
            crab_launcher::core::config::RenameFolderPolicy::Ask => 0,
            crab_launcher::core::config::RenameFolderPolicy::Always => 1,
            crab_launcher::core::config::RenameFolderPolicy::Never => 2,
        });
        win.set_folder_instances(SharedString::from(&cfg.folders.instances_dir));
        win.set_folder_mods(SharedString::from(&cfg.folders.mods_dir));
        win.set_folder_icons(SharedString::from(&cfg.folders.icons_dir));
        win.set_folder_java_runtimes(SharedString::from(&cfg.folders.java_runtimes_dir));
        win.set_folder_skins(SharedString::from(&cfg.folders.skins_dir));
        win.set_folder_downloads(SharedString::from(&cfg.folders.downloads_dir));
        win.set_console_history_limit(SharedString::from(
            cfg.console.log_history_limit.to_string(),
        ));
        win.set_console_stop_on_overflow(cfg.console.stop_logging_on_overflow);
        win.set_concurrent_task_limit(SharedString::from(
            cfg.tasks.concurrent_task_limit.to_string(),
        ));
        win.set_concurrent_download_limit(SharedString::from(
            cfg.tasks.concurrent_download_limit.to_string(),
        ));
        win.set_retry_limit(SharedString::from(cfg.tasks.retry_limit.to_string()));
        win.set_http_timeout_secs(SharedString::from(cfg.tasks.http_timeout_secs.to_string()));
        win.set_confirm_group_delete(cfg.general.confirm_group_delete);
        win.set_launch_on_double_click(cfg.general.launch_on_double_click);
        win.set_download_game_files_on_creation(cfg.general.download_game_files_on_creation);
        win.set_enable_system_notifications(cfg.general.enable_system_notifications);
        win.set_service_mosaicary_enabled(cfg.services.mosaicary_enabled);

        // Java
        pinned_java_ui::sync(win, &cfg.java);
        win.set_java_auto_select(cfg.java.auto_select);
        win.set_java_auto_download(cfg.java.auto_download);
        let (provider_idx, provider_id, provider_lbl) = match cfg.java.preferred_provider {
            JavaProviderKind::Mojang => (0, "mojang", "Mojang"),
            JavaProviderKind::Adoptium => (1, "adoptium", "Eclipse Adoptium"),
            JavaProviderKind::Azul => (2, "azul", "Azul Zulu"),
            JavaProviderKind::Semeru => (3, "semeru", "IBM Semeru"),
        };
        win.set_java_preferred_provider(provider_idx);
        win.set_java_provider_options(ModelRc::from(Rc::new(VecModel::from(
            build_java_provider_options(),
        ))));
        win.set_java_provider_id(SharedString::from(provider_id));
        win.set_java_provider_label(SharedString::from(provider_lbl));
        let manual_str = cfg.java.manual_path.as_deref().unwrap_or("");
        win.set_java_manual_path(SharedString::from(manual_str));
        let selected_summary = if cfg.java.auto_select {
            localization::message("Automatic (compatible with Minecraft version and modloader)")
                .to_string()
        } else if let Some(rt) = guard
            .java_runtimes
            .iter()
            .find(|r| r.path.to_string_lossy() == manual_str)
        {
            rt.display_label()
        } else if !manual_str.is_empty() {
            manual_str.to_string()
        } else {
            "Not configured".to_string()
        };
        win.set_java_selected_summary(SharedString::from(selected_summary));

        // Minecraft — General
        win.set_window_width(SharedString::from(cfg.minecraft.window_width.to_string()));
        win.set_window_height(SharedString::from(cfg.minecraft.window_height.to_string()));
        win.set_start_fullscreen(cfg.minecraft.start_fullscreen);
        win.set_use_custom_resolution(cfg.minecraft.use_custom_resolution);
        let res_opts = build_resolution_preset_options(guard.native_resolution);
        let (res_id, res_lbl) = match_resolution_preset(
            cfg.minecraft.window_width,
            cfg.minecraft.window_height,
            guard.native_resolution,
        );
        win.set_resolution_preset_options(ModelRc::from(Rc::new(VecModel::from(res_opts))));
        win.set_resolution_preset_id(SharedString::from(res_id));
        win.set_resolution_preset_label(SharedString::from(res_lbl));
        win.set_on_launch_behavior(cfg.minecraft.on_launch_behavior.to_index());
        win.set_reopen_on_exit(cfg.minecraft.reopen_on_exit);
        win.set_reopen_on_crash(cfg.minecraft.reopen_on_crash);
        win.set_reopen_on_kill(cfg.minecraft.reopen_on_kill);
        win.set_check_java_compatibility(cfg.minecraft.check_java_compatibility);
        win.set_warn_incompatible_java(cfg.minecraft.warn_incompatible_java);
        win.set_verify_before_launch(cfg.minecraft.verify_before_launch);
        win.set_auto_repair_missing(cfg.minecraft.auto_repair_missing);
        win.set_allow_multiple_instances(cfg.minecraft.allow_multiple_instances);
        win.set_confirm_before_stopping(cfg.minecraft.confirm_before_stopping);

        // Minecraft — Java
        win.set_min_memory_mb(SharedString::from(cfg.minecraft.min_memory_mb.to_string()));
        win.set_max_memory_mb(SharedString::from(cfg.minecraft.max_memory_mb.to_string()));
        win.set_permgen_mb(SharedString::from(cfg.minecraft.permgen_mb.to_string()));
        let global_java_for_permgen = (!cfg.java.auto_select)
            .then_some(cfg.java.manual_path.as_deref())
            .flatten();
        win.set_permgen_supported(is_permgen_supported_for_java(
            global_java_for_permgen,
            &guard.java_runtimes,
        ));
        let total_mib = detect_system_memory_mib();
        let avail_mib = detect_available_memory_mib();
        let mem_opts = build_memory_preset_options(total_mib, avail_mib);
        let (mem_id, mem_lbl) = match_memory_preset(cfg.minecraft.max_memory_mb);
        win.set_memory_preset_options(ModelRc::from(Rc::new(VecModel::from(mem_opts))));
        win.set_memory_preset_id(SharedString::from(mem_id));
        win.set_memory_preset_label(SharedString::from(mem_lbl));
        win.set_memory_warning(SharedString::from(memory_warning_text(
            cfg.minecraft.max_memory_mb,
            total_mib,
            avail_mib,
        )));
        win.set_warn_insufficient_memory(cfg.minecraft.warn_insufficient_memory);
        win.set_use_default_jvm_args(cfg.minecraft.use_default_jvm_args);
        win.set_jvm_args(SharedString::from(&cfg.minecraft.jvm_args));
        win.set_jvm_preset_id(SharedString::from(
            cfg.minecraft.jvm_preset_id.as_deref().unwrap_or(""),
        ));
        win.set_jvm_preset_warning(SharedString::new());
        win.set_show_preset_overwrite_confirm(false);
        jvm_presets_ui::sync_settings_preset_dropdown(
            win,
            &guard.jvm_presets,
            &guard.java_runtimes,
        );

        // Appearance — Other (Instance Grid + Visual Effects & Wallpaper)
        win.set_grid_icon_size(cfg.appearance.icon_size.to_index());
        win.set_grid_spacing(cfg.appearance.grid_spacing.to_index());
        win.set_grid_show_name(cfg.appearance.show_instance_name);
        win.set_grid_show_version(cfg.appearance.show_mc_version);
        win.set_hide_sidebar_version_and_modloader(
            cfg.appearance.hide_sidebar_version_and_modloader,
        );
        win.set_enable_ui_animations(cfg.appearance.enable_ui_animations);
        win.set_enable_blur_effects(cfg.appearance.enable_blur_effects);
        win.set_enable_glass_overlays(cfg.appearance.enable_glass_overlays);
        win.set_enable_hover_outlines(cfg.appearance.enable_hover_outlines);
        win.set_enable_hover_gradients(cfg.appearance.enable_hover_gradients);
        win.set_enable_tooltips(cfg.appearance.enable_tooltips);
        win.set_tooltips_rounded_corners(cfg.appearance.tooltips_rounded_corners);
        win.set_status_bar_show_instance_info(cfg.appearance.status_bar_show_instance_info);
        win.set_status_bar_show_playtime(cfg.appearance.status_bar_show_playtime);
        win.set_status_bar_show_last_played(cfg.appearance.status_bar_show_last_played);
        win.set_show_context_menu_icons(cfg.appearance.show_context_menu_icons);
        win.set_show_context_menu_shortcuts(cfg.appearance.show_context_menu_shortcuts);
        win.set_context_menu_rounded_corners(cfg.appearance.context_menu_rounded_corners);
        win.set_label_rounded_corners(cfg.appearance.label_rounded_corners);
        win.set_enable_theme_wallpapers(cfg.appearance.enable_theme_wallpapers);
        win.set_use_custom_mc_window_title(cfg.appearance.use_custom_mc_window_title);
        win.set_show_launcher_decorations(
            cfg!(target_os = "linux")
                && crate::NATIVE_POPUPS.get() == Some(&true)
                && crab_launcher::platform::desktop_bridge::is_qt_bridge_available(),
        );
        win.set_custom_launcher_decorations(cfg.appearance.custom_launcher_decorations);
        win.set_use_instance_icon_as_window_icon(cfg.appearance.use_instance_icon_as_window_icon);
        win.set_wallpaper_opacity_text(SharedString::from(
            cfg.appearance.wallpaper_opacity.min(100).to_string(),
        ));
        win.set_grid_sort_by(cfg.general.sort_by.to_index());
        let conflicts = detect_conflicting_jvm_args(&cfg.minecraft.jvm_args);
        win.set_jvm_conflict_warning(SharedString::from(if conflicts.is_empty() {
            String::new()
        } else {
            format!(
                "Conflicting memory flags detected ({}): managed by Crab's Memory fields.",
                conflicts.join(", ")
            )
        }));
        win.set_jvm_test_result(SharedString::new());

        // Minecraft — Console
        win.set_show_console_on_launch(cfg.minecraft.show_console_on_launch);
        win.set_show_console_on_crash(cfg.minecraft.show_console_on_crash);
        win.set_close_console_on_exit(cfg.minecraft.close_console_on_exit);
        win.set_console_autoscroll(cfg.minecraft.console_autoscroll);
        win.set_console_word_wrap(cfg.minecraft.console_word_wrap);
        win.set_confirm_before_clearing_console(cfg.minecraft.confirm_before_clearing_console);
        win.set_console_font_family(SharedString::from(&cfg.minecraft.console_font_family));
        win.set_console_font_size(SharedString::from(
            cfg.minecraft.console_font_size.to_string(),
        ));
        win.set_console_line_spacing(SharedString::from(
            cfg.minecraft.console_line_spacing.to_string(),
        ));
        win.set_console_use_theme_font(cfg.minecraft.console_use_theme_font);
        win.set_console_colorize_levels(cfg.minecraft.console_colorize_levels);
        win.set_console_show_timestamps(cfg.minecraft.console_show_timestamps);
        win.set_console_max_lines(SharedString::from(
            cfg.minecraft.console_max_lines.to_string(),
        ));
        win.set_preserve_complete_logs(cfg.minecraft.preserve_complete_logs);

        // Minecraft — Tweaks
        win.set_enable_gamemode(cfg.minecraft.tweaks.enable_gamemode);
        win.set_enable_mangohud(cfg.minecraft.tweaks.enable_mangohud);
        win.set_use_discrete_gpu(cfg.minecraft.tweaks.use_discrete_gpu);
        win.set_use_zink(cfg.minecraft.tweaks.use_zink);
        win.set_windows_high_performance_mode(cfg.minecraft.tweaks.windows_high_performance_mode);
        win.set_windows_process_priority(SharedString::from(
            cfg.minecraft.tweaks.windows_process_priority.id(),
        ));
        win.set_legacy_online_fixes(cfg.minecraft.tweaks.legacy_online_fixes);
        win.set_local_skins(cfg.minecraft.tweaks.local_skins);
        win.set_use_system_glfw(cfg.minecraft.tweaks.use_system_glfw);
        win.set_system_glfw_path(SharedString::from(
            cfg.minecraft
                .tweaks
                .system_glfw_path
                .as_deref()
                .unwrap_or(""),
        ));
        win.set_detected_glfw_path(SharedString::from(
            crab_launcher::core::tweaks::native_libs::auto_detect_native_lib(
                crab_launcher::core::tweaks::native_libs::NativeLibKind::Glfw,
            )
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        ));
        win.set_use_system_openal(cfg.minecraft.tweaks.use_system_openal);
        win.set_system_openal_path(SharedString::from(
            cfg.minecraft
                .tweaks
                .system_openal_path
                .as_deref()
                .unwrap_or(""),
        ));
        win.set_detected_openal_path(SharedString::from(
            crab_launcher::core::tweaks::native_libs::auto_detect_native_lib(
                crab_launcher::core::tweaks::native_libs::NativeLibKind::OpenAl,
            )
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        ));
        win.set_use_system_sdl(cfg.minecraft.tweaks.use_system_sdl);
        win.set_system_sdl_path(SharedString::from(
            cfg.minecraft
                .tweaks
                .system_sdl_path
                .as_deref()
                .unwrap_or(""),
        ));
        win.set_detected_sdl_path(SharedString::from(
            crab_launcher::core::tweaks::native_libs::auto_detect_native_lib(
                crab_launcher::core::tweaks::native_libs::NativeLibKind::Sdl,
            )
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        ));
        win.set_tweaks_feedback(SharedString::new());
        apply_capabilities_to_settings(win, &guard.capabilities);

        // Downloads
        win.set_max_concurrent_downloads(SharedString::from(
            cfg.downloads.max_concurrent.to_string(),
        ));
        win.set_error_message(SharedString::new());
    }
    populate_java_list(win, state);
    populate_themes_list(win, state);
}

fn discover_custom_fonts(paths: &AppPaths) -> Vec<String> {
    let dir = paths.data_dir.join("fonts");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_font = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf"));
        if !is_font {
            continue;
        }
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            let clean = stem.replace(['_', '-'], " ").trim().to_string();
            if !clean.is_empty() && !names.iter().any(|n| n == &clean) {
                names.push(clean);
            }
        }
    }
    names.sort_unstable();
    names
}

fn populate_fonts_dropdown(win: &SettingsWindow, state: &Arc<Mutex<AppState>>, paths: &AppPaths) {
    let custom_fonts = discover_custom_fonts(paths);
    let mut options: Vec<DropdownOption> = InterfaceFont::ALL
        .iter()
        .enumerate()
        .map(|(idx, font)| DropdownOption {
            id: SharedString::from(idx.to_string()),
            label: SharedString::from(font.label()),
            detail: SharedString::from(font.family()),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        })
        .collect();
    for name in &custom_fonts {
        options.push(DropdownOption {
            id: SharedString::from(format!("custom:{name}")),
            label: SharedString::from(name),
            detail: localization::message("Custom"),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        });
    }
    win.set_font_dropdown_options(ModelRc::from(Rc::new(VecModel::from(options))));
    if let Ok(guard) = state.lock() {
        let cfg = &guard.config.appearance;
        if let Some(ref custom) = cfg.custom_font_family {
            win.set_active_font_id(SharedString::from(format!("custom:{custom}")));
            win.set_active_font_label(SharedString::from(custom));
        } else {
            let idx = cfg.interface_font as i32;
            win.set_selected_interface_font(idx);
            win.set_active_font_id(SharedString::from(idx.to_string()));
            win.set_active_font_label(cfg.interface_font.label().into());
        }
    }
}

fn populate_themes_list(win: &SettingsWindow, state: &Arc<Mutex<AppState>>) {
    if let Ok(guard) = state.lock() {
        let active_id = &guard.config.appearance.theme_id;
        let items: Vec<ThemeItem> = guard
            .themes
            .iter()
            .map(|t| ThemeItem {
                id: SharedString::from(&t.id),
                name: SharedString::from(&t.name),
                author: SharedString::from(&t.author),
                version: SharedString::from(&t.version),
                description: SharedString::from(&t.description),
                is_builtin: t.is_builtin,
                is_active: &t.id == active_id,
                swatch_bg: to_slint_color(t.bg_primary),
                swatch_surface: to_slint_color(t.bg_secondary),
                swatch_border: to_slint_color(t.border),
                swatch_accent: to_slint_color(t.accent),
                swatch_text: to_slint_color(t.text_primary),
                swatch_text_sec: to_slint_color(t.text_secondary),
            })
            .collect();
        let active_label = guard
            .themes
            .iter()
            .find(|t| &t.id == active_id)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| active_id.clone());
        let dropdown_opts: Vec<DropdownOption> = guard
            .themes
            .iter()
            .map(|t| DropdownOption {
                id: SharedString::from(&t.id),
                label: SharedString::from(&t.name),
                detail: SharedString::from(if t.is_builtin { "Official" } else { "Custom" }),
                enabled: true,
                icon: Image::default(),
                has_icon: false,
            })
            .collect();
        win.set_themes(ModelRc::from(Rc::new(VecModel::from(items))));
        win.set_theme_dropdown_options(ModelRc::from(Rc::new(VecModel::from(dropdown_opts))));
        win.set_selected_theme_id(SharedString::from(active_id));
        win.set_active_theme_label(SharedString::from(active_label));
    }
}

fn to_slint_color(c: RgbaColor) -> slint::Color {
    slint::Color::from_argb_u8(c.a, c.r, c.g, c.b)
}

fn apply_theme_to_global(theme_global: &Theme, resolved: &ResolvedTheme) {
    let qt = crate::NATIVE_POPUPS.get().copied().unwrap_or(false);
    theme_global.set_native_popups(qt);
    theme_global.set_x11_frame(
        CUSTOM_DECORATIONS.get() == Some(&true)
            && crab_launcher::platform::desktop_bridge::uses_x11_frame(),
    );
    theme_global.set_explicit_window_icon(
        !qt || !crab_launcher::platform::desktop_bridge::is_qt_bridge_available(),
    );
    let stars: Vec<_> = resolved
        .effects
        .iter()
        .map(|effect| match effect {
            ThemeEffect::Stars(stars) => AmbientStars {
                spacing: (100_000.0 / stars.density as f32).sqrt(),
                color: to_slint_color(
                    RgbaColor::parse_hex(&stars.color).unwrap_or(resolved.text_primary),
                ),
                min_size: stars.min_size as f32,
                max_size: stars.max_size as f32,
                min_opacity: stars.min_opacity as f32 / 100.0,
                max_opacity: stars.max_opacity as f32 / 100.0,
                min_period: stars.min_duration_ms.div_ceil(80) as i32,
                max_period: stars.max_duration_ms.div_ceil(80) as i32,
            },
        })
        .collect();
    if stars.is_empty() {
        theme_global.set_ambient_stars(ModelRc::default());
    } else {
        theme_global.set_ambient_stars(ModelRc::new(VecModel::from(stars)));
    }

    let bg = resolved.bg_primary;
    let luma = 0.2126 * f32::from(bg.r) + 0.7152 * f32::from(bg.g) + 0.0722 * f32::from(bg.b);
    theme_global.set_is_light_theme(luma > 128.0);
    theme_global.set_bg_primary(to_slint_color(resolved.bg_primary));
    theme_global.set_bg_secondary(to_slint_color(resolved.bg_secondary));
    theme_global.set_bg_interactive(to_slint_color(resolved.bg_interactive));
    theme_global.set_bg_interactive_hover(to_slint_color(resolved.bg_interactive_hover));
    theme_global.set_bg_interactive_pressed(to_slint_color(resolved.bg_interactive_pressed));
    theme_global.set_border(to_slint_color(resolved.border));
    theme_global.set_border_subtle(to_slint_color(resolved.border_subtle));
    theme_global.set_accent(to_slint_color(resolved.accent));
    theme_global.set_accent_hover(to_slint_color(resolved.accent_hover));
    theme_global.set_accent_pressed(to_slint_color(resolved.accent_pressed));
    theme_global.set_accent_muted(to_slint_color(resolved.accent_muted));
    theme_global.set_text_on_accent(to_slint_color(resolved.text_on_accent));
    theme_global.set_text_primary(to_slint_color(resolved.text_primary));
    theme_global.set_text_secondary(to_slint_color(resolved.text_secondary));
    theme_global.set_text_disabled(to_slint_color(resolved.text_disabled));
    theme_global.set_danger(to_slint_color(resolved.danger));
    theme_global.set_success(to_slint_color(resolved.success));
    theme_global.set_warning_text(to_slint_color(resolved.warning_text));
    theme_global.set_repair_accent(to_slint_color(resolved.repair_accent));
    theme_global.set_console_bg(to_slint_color(resolved.console_bg));
    theme_global.set_adaptive_status_colors(resolved.adaptive_status_colors);
    let is_vice = resolved.id == "vice";
    theme_global.set_is_vice_theme(is_vice);
    if let Some(ref dir) = resolved.source_dir {
        let wp_path = dir.join("wallpaper.png");
        let wp_img = if wp_path.is_file() {
            slint::Image::load_from_path(&wp_path).unwrap_or_default()
        } else {
            slint::Image::default()
        };
        let blur_path = dir.join("wallpaper-blurred.png");
        let blur_img = if blur_path.is_file() {
            slint::Image::load_from_path(&blur_path).unwrap_or_default()
        } else {
            slint::Image::default()
        };
        theme_global.set_theme_wallpaper(wp_img);
        theme_global.set_theme_wallpaper_blurred(blur_img);
    } else {
        theme_global.set_theme_wallpaper(slint::Image::default());
        theme_global.set_theme_wallpaper_blurred(slint::Image::default());
    }
    theme_global.set_chrome_bg(to_slint_color(resolved.bg_secondary));
    theme_global.set_radius_sm(resolved.border_radius as f32);
    theme_global.set_radius_md((resolved.border_radius + 1) as f32);
}

fn detect_java_provider_key(rt: &JavaRuntime) -> &'static str {
    let hay = format!(
        "{} {}",
        rt.vendor.to_ascii_lowercase(),
        rt.path.to_string_lossy().to_ascii_lowercase()
    );
    if hay.contains("adoptium") || hay.contains("temurin") || hay.contains("eclipse") {
        "adoptium"
    } else if hay.contains("azul") || hay.contains("zulu") {
        "azul"
    } else if hay.contains("ibm") || hay.contains("semeru") || hay.contains("openj9") {
        "ibm"
    } else if hay.contains("mojang") || hay.contains("java-runtime-") || hay.contains("minecraft") {
        "mojang"
    } else {
        "other"
    }
}

fn prepare_java_picker(
    window: &SelectJavaWindow,
    svc: &Services,
    target: SelectJavaTarget,
    instance_id: Option<&str>,
) {
    let (request, catalog) = {
        let Ok(mut state) = svc.state.lock() else {
            return;
        };
        window.set_pinned_major(match target {
            SelectJavaTarget::Pinned(major) => major as i32,
            _ => 0,
        });
        state.select_java_target = target;
        state.select_java_range = None;
        state.select_java_request += 1;
        let instance = instance_id
            .and_then(|id| state.instances.iter().find(|instance| instance.id == id))
            .map(|instance| {
                (
                    instance.version_type,
                    InstanceJavaCatalog {
                        minecraft_version: instance.minecraft_version.clone(),
                        loader: instance.modloader_spec.as_ref().map(|loader| loader.kind),
                    },
                )
            });
        let catalog = match instance {
            Some((VersionType::OldAlpha | VersionType::OldBeta, catalog)) => {
                state.select_java_range = Some(JavaMajorRange::for_instance(8, catalog.loader));
                None
            }
            Some((_, catalog)) => Some(catalog),
            None => None,
        };
        (state.select_java_request, catalog)
    };
    populate_select_java_window(window, &svc.state);
    let Some(catalog) = catalog else { return };
    let weak = window.as_weak();
    let svc = svc.clone();
    svc.rt.clone().spawn(async move {
        let range = match instance_java_range(&svc, &catalog).await {
            Ok(range) => range,
            Err(err) => {
                tracing::warn!(%err, "Could not determine Java compatibility for the picker");
                return;
            }
        };
        let _ = weak.upgrade_in_event_loop(move |window| {
            {
                let Ok(mut state) = svc.state.lock() else {
                    return;
                };
                if state.select_java_request != request {
                    return;
                }
                state.select_java_range = Some(range);
            }
            populate_select_java_window(&window, &svc.state);
        });
    });
}

fn populate_select_java_window(win: &SelectJavaWindow, state: &Arc<Mutex<AppState>>) {
    let query = win.get_search_query().to_string().to_lowercase();
    if let Ok(guard) = state.lock() {
        let recommended = guard.select_java_range.and_then(|range| {
            guard
                .java_runtimes
                .iter()
                .filter(|runtime| range.contains(runtime.major_version))
                .min_by_key(|runtime| (runtime.major_version, !runtime.is_managed))
                .map(|runtime| &runtime.path)
        });
        let items: Vec<JavaRuntimeItem> = guard
            .java_runtimes
            .iter()
            .filter(|rt| {
                !matches!(guard.select_java_target, SelectJavaTarget::Pinned(major) if rt.major_version != major)
            })
            .filter(|rt| {
                query.is_empty()
                    || rt.display_label().to_lowercase().contains(&query)
                    || rt.path.to_string_lossy().to_lowercase().contains(&query)
            })
            .map(|rt| JavaRuntimeItem {
                path: SharedString::from(rt.path.to_string_lossy().as_ref()),
                label: SharedString::from(rt.display_label()),
                major: rt.major_version as i32,
                provider_key: SharedString::from(detect_java_provider_key(rt)),
                recommended: recommended == Some(&rt.path),
            })
            .collect();
        win.set_runtimes(ModelRc::from(Rc::new(VecModel::from(items))));
    }
}

fn wire_select_java_callbacks(
    main_window: &MainWindow,
    settings_window: &Rc<SettingsWindow>,
    edit_window: &Rc<EditInstanceWindow>,
    sj_window: &Rc<SelectJavaWindow>,
    svc: &Services,
) {
    {
        let sj_weak = sj_window.as_weak();
        let state = svc.state.clone();
        sj_window.on_search_changed(move |_| {
            if let Some(w) = sj_weak.upgrade() {
                populate_select_java_window(&w, &state);
            }
        });
    }
    {
        let sj_weak = sj_window.as_weak();
        let svc = svc.clone();
        sj_window.on_refresh_clicked(move || {
            if let Some(w) = sj_weak.upgrade() {
                w.set_is_scanning(true);
            }
            let sj_weak = sj_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let custom = svc
                    .state
                    .lock()
                    .map(|g| g.config.java.custom_paths.clone())
                    .unwrap_or_default();
                let runtimes = discover_java_runtimes(&svc.paths, &custom).await;
                if let Ok(mut g) = svc.state.lock() {
                    g.java_runtimes = runtimes;
                }
                let state = svc.state.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = sj_weak.upgrade() {
                        w.set_is_scanning(false);
                        populate_select_java_window(&w, &state);
                    }
                });
            });
        });
    }
    {
        let settings_weak = settings_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let sj_weak = sj_window.as_weak();
        let main = main_window.as_weak();
        let svc = svc.clone();
        sj_window.on_select_clicked(move |path| {
            let target = svc
                .state
                .lock()
                .map(|g| g.select_java_target.clone())
                .unwrap_or(SelectJavaTarget::EditInstance);
            match target {
                SelectJavaTarget::Pinned(major) => {
                    if let Some(window) = settings_weak.upgrade() {
                        pinned_java_ui::pin_selected(&window, &svc, major, path);
                    }
                }
                SelectJavaTarget::GlobalSettings => {
                    if let Some(sw) = settings_weak.upgrade() {
                        sw.set_java_auto_select(false);
                        sw.set_java_manual_path(path.clone());
                        let label = svc
                            .state
                            .lock()
                            .ok()
                            .and_then(|g| {
                                g.java_runtimes
                                    .iter()
                                    .find(|r| r.path.to_string_lossy() == path.as_str())
                                    .map(|r| r.display_label())
                            })
                            .unwrap_or_else(|| path.to_string());
                        sw.set_java_selected_summary(SharedString::from(label));
                        if let Ok(g) = svc.state.lock() {
                            sw.set_permgen_supported(is_permgen_supported_for_java(
                                Some(path.as_str()),
                                &g.java_runtimes,
                            ));
                            jvm_presets_ui::sync_settings_preset_dropdown(
                                &sw,
                                &g.jvm_presets,
                                &g.java_runtimes,
                            );
                        }
                    }
                }
                SelectJavaTarget::EditInstance => {
                    if let Some(ew) = edit_weak.upgrade() {
                        ew.set_java_path(path.clone());
                        ew.set_has_unsaved_changes(true);
                        if let Ok(g) = svc.state.lock() {
                            ew.set_permgen_supported(is_permgen_supported_for_java(
                                Some(path.as_str()),
                                &g.java_runtimes,
                            ));
                            let global_manual = (!g.config.java.auto_select)
                                .then_some(g.config.java.manual_path.as_deref())
                                .flatten();
                            jvm_presets_ui::sync_edit_preset_dropdown(
                                &ew,
                                &g.jvm_presets,
                                &g.java_runtimes,
                                global_manual,
                            );
                        }
                    }
                }
                SelectJavaTarget::InstanceOverride(id) => {
                    let Some(window) = sj_weak.upgrade() else {
                        return;
                    };
                    if window.get_is_saving() || path.is_empty() {
                        return;
                    }
                    window.set_is_saving(true);
                    window.set_error_message(SharedString::new());
                    let (svc, picker, main) = (svc.clone(), sj_weak.clone(), main.clone());
                    let path = path.to_string();
                    svc.rt.clone().spawn(async move {
                        let result = svc.instance_manager.set_instance_java(&id, path).await;
                        let _ = picker.upgrade_in_event_loop(move |window| {
                            window.set_is_saving(false);
                            match result {
                                Ok(updated) => {
                                    if let Ok(mut state) = svc.state.lock()
                                        && let Some(instance) = state
                                            .instances
                                            .iter_mut()
                                            .find(|instance| instance.id == id)
                                    {
                                        instance.overrides.override_java =
                                            updated.overrides.override_java;
                                        instance.overrides.java_path = updated.overrides.java_path;
                                        instance.updated_at = updated.updated_at;
                                    }
                                    if let Some(main) = main.upgrade() {
                                        apply_main_status(
                                            &main,
                                            "Java runtime updated for the instance.",
                                        );
                                    }
                                    window_sizes::hide(window.window());
                                }
                                Err(error) => window
                                    .set_error_message(localization::message(&error.to_string())),
                            }
                        });
                    });
                    return;
                }
            }
            if let Some(w) = sj_weak.upgrade() {
                window_sizes::hide(w.window());
            }
        });
    }
    {
        let sj_weak = sj_window.as_weak();
        sj_window.on_cancel_clicked(move || {
            if let Some(w) = sj_weak.upgrade() {
                window_sizes::hide(w.window());
            }
        });
    }
}

fn populate_java_list(win: &SettingsWindow, state: &Arc<Mutex<AppState>>) {
    if let Ok(guard) = state.lock() {
        let items: Vec<JavaRuntimeItem> = guard
            .java_runtimes
            .iter()
            .map(|rt| JavaRuntimeItem {
                path: SharedString::from(rt.path.to_string_lossy().as_ref()),
                label: SharedString::from(rt.display_label()),
                major: rt.major_version as i32,
                provider_key: SharedString::from(detect_java_provider_key(rt)),
                recommended: false,
            })
            .collect();
        win.set_java_runtimes(ModelRc::from(Rc::new(VecModel::from(items))));
    }
}

fn populate_edit_instance_window(
    win: &EditInstanceWindow,
    svc: &Services,
    instance_id: &str,
) -> bool {
    win.set_has_unsaved_changes(false);
    win.set_error_message(SharedString::new());
    let Ok(guard) = svc.state.lock() else {
        return false;
    };
    let Some(inst) = guard
        .instances
        .iter()
        .find(|i| i.id == instance_id)
        .cloned()
    else {
        return false;
    };
    let is_running = guard.running_instances.contains(instance_id);
    let global_cfg = guard.config.clone();
    let global_mc = guard.config.minecraft.clone();
    let caps = guard.capabilities.clone();
    drop(guard);

    let same_instance = win.get_instance_id() == instance_id;
    if !same_instance {
        EDIT_RESOURCE_CACHE.with(|cache| cache.borrow_mut().take());
        EDIT_MOD_CACHE.with(|cache| cache.borrow_mut().take());
        win.set_texture_packs(ModelRc::default());
        win.set_shader_packs(ModelRc::default());
        win.set_worlds(ModelRc::default());
        win.set_servers(ModelRc::default());
        win.set_has_shader_mod(false);
        win.set_mods(ModelRc::default());
        win.set_selected_mod_file(SharedString::new());
        win.set_selected_log_file(SharedString::new());
    }
    win.set_instance_id(SharedString::from(&inst.id));

    // Ícone da instância para a aba Version + recursos locais (packs, worlds, servers)
    let (inst_icon_img, has_inst_icon) =
        load_instance_icon_image(inst.icon_key.as_deref(), Some(&svc.paths.icons_dir()));
    win.set_use_instance_window_icon(cfg!(target_os = "windows"));
    win.set_instance_icon(inst_icon_img);
    win.set_has_instance_icon(has_inst_icon);
    modpack_ui::populate_edit_modpack_tab(win, &inst);

    // Popula componentes persistidos em `<instance_dir>/components.json` (respeitando ordem e customizações)
    let inst_dir = svc.paths.instance_dir(&inst.dir_name);
    let comp_manifest = ComponentManifest::load_or_init(&inst_dir, &inst);
    let comps: Vec<ComponentItem> = comp_manifest
        .components
        .iter()
        .map(|c| ComponentItem {
            uid: SharedString::from(&c.uid),
            name: SharedString::from(&c.name),
            version: SharedString::from(&c.version),
            status: SharedString::from(if c.customized {
                "Customized"
            } else {
                c.kind.label()
            }),
            required: c.required,
        })
        .collect();
    win.set_components(ModelRc::from(Rc::new(VecModel::from(comps))));
    if let Some(spec) = inst
        .modloader_spec
        .as_ref()
        .filter(|spec| spec.kind == ModloaderKind::Fabric)
    {
        let spec = spec.clone();
        let mc_version = inst.minecraft_version.clone();
        let id = inst.id.clone();
        let weak = win.as_weak();
        let svc = svc.clone();
        svc.rt.clone().spawn(async move {
            let path = inst_dir.join("loader-profile.json");
            let profile: LoaderProfile = match read_json(&path).await {
                Ok(profile) => profile,
                Err(LauncherError::Io { source, .. })
                    if source.kind() == std::io::ErrorKind::NotFound =>
                {
                    return;
                }
                Err(error) => {
                    tracing::warn!("Could not read Fabric component profile: {error}");
                    return;
                }
            };
            if profile
                .inherits_from
                .as_deref()
                .is_some_and(|version| version != mc_version)
            {
                return;
            }
            let Some(version) = profile.fabric_intermediary_version().map(str::to_owned) else {
                return;
            };
            let _ = weak.upgrade_in_event_loop(move |win| {
                if win.get_instance_id().as_str() != id
                    || !find_instance_by_id(&svc, &id).is_some_and(|(current, _)| {
                        current.minecraft_version == mc_version
                            && current.modloader_spec.as_ref() == Some(&spec)
                    })
                {
                    return;
                }
                let mut components: Vec<_> = win.get_components().iter().collect();
                let uid = "net.fabricmc.intermediary";
                if components
                    .iter()
                    .any(|component| component.uid.as_str() == uid)
                {
                    return;
                }
                let position = components
                    .iter()
                    .position(|component| {
                        matches!(
                            component.uid.as_str(),
                            "loader.fabric" | "net.fabricmc.fabric-loader"
                        )
                    })
                    .unwrap_or(components.len());
                components.insert(
                    position,
                    ComponentItem {
                        uid: uid.into(),
                        name: "Intermediary Mappings".into(),
                        version: version.into(),
                        status: "Mappings".into(),
                        required: true,
                    },
                );
                win.set_components(ModelRc::from(Rc::new(VecModel::from(components))));
            });
        });
    }
    win.set_has_modloader(inst.modloader_spec.is_some());
    win.set_is_running(is_running);

    let total_mib = detect_system_memory_mib();
    let avail_mib = detect_available_memory_mib();
    let ram_display = format_mib_display(total_mib);
    let avail_display = format_mib_display(avail_mib);
    let effective = EffectiveInstanceSettings::resolve(&global_cfg, &inst.overrides);

    win.set_instance_name(SharedString::from(&inst.name));
    win.set_system_ram_display(SharedString::from(ram_display));
    win.set_system_avail_ram_display(SharedString::from(avail_display));
    win.set_system_ram_total_mib(total_mib.unwrap_or(16384) as i32);
    win.set_java_test_result(SharedString::new());
    win.set_jvm_test_result(SharedString::new());
    win.set_show_reset_confirm(false);

    // General: Window + Launcher Behavior (exibe valores globais efetivos quando override está desmarcado)
    win.set_override_window(inst.overrides.override_window);
    win.set_window_width(SharedString::from(effective.window_width.to_string()));
    win.set_window_height(SharedString::from(effective.window_height.to_string()));
    win.set_start_fullscreen(effective.start_fullscreen);
    win.set_use_custom_resolution(effective.use_custom_resolution);
    let native_res = svc.state.lock().ok().and_then(|g| g.native_resolution);
    let res_opts = build_resolution_preset_options(native_res);
    let (res_id, res_lbl) =
        match_resolution_preset(effective.window_width, effective.window_height, native_res);
    win.set_resolution_preset_options(ModelRc::from(Rc::new(VecModel::from(res_opts))));
    win.set_resolution_preset_id(SharedString::from(res_id));
    win.set_resolution_preset_label(SharedString::from(res_lbl));

    win.set_override_launcher_behavior(inst.overrides.override_launcher_behavior);
    win.set_on_launch_behavior(effective.on_launch_behavior.to_index());
    win.set_reopen_on_exit(effective.reopen_on_exit);
    win.set_reopen_on_crash(effective.reopen_on_crash);
    win.set_reopen_on_kill(effective.reopen_on_kill);

    // Java
    win.set_override_java(inst.overrides.override_java);
    win.set_java_path(SharedString::from(if inst.overrides.override_java {
        inst.overrides.java_path.as_deref().unwrap_or("")
    } else {
        global_cfg.java.manual_path.as_deref().unwrap_or("")
    }));
    win.set_override_memory(inst.overrides.override_memory);
    win.set_min_memory_mb(SharedString::from(effective.min_memory_mb.to_string()));
    win.set_max_memory_mb(SharedString::from(effective.max_memory_mb.to_string()));
    win.set_permgen_mb(SharedString::from(effective.permgen_mb.to_string()));
    let permgen_supported = svc
        .state
        .lock()
        .ok()
        .map(|g| {
            is_permgen_supported_for_java(effective.manual_java_path.as_deref(), &g.java_runtimes)
        })
        .unwrap_or(false);
    win.set_permgen_supported(permgen_supported);
    let mem_opts = build_memory_preset_options(total_mib, avail_mib);
    let (mem_id, mem_lbl) = match_memory_preset(effective.max_memory_mb);
    win.set_memory_preset_options(ModelRc::from(Rc::new(VecModel::from(mem_opts))));
    win.set_memory_preset_id(SharedString::from(mem_id));
    win.set_memory_preset_label(SharedString::from(mem_lbl));
    win.set_memory_warning(SharedString::from(memory_warning_text(
        effective.max_memory_mb,
        total_mib,
        avail_mib,
    )));
    win.set_override_jvm_args(inst.overrides.override_jvm_args);
    win.set_use_default_jvm_args(effective.use_default_jvm_args);
    win.set_jvm_args(SharedString::from(if inst.overrides.override_jvm_args {
        inst.overrides
            .jvm_args
            .as_deref()
            .unwrap_or(&global_mc.jvm_args)
    } else {
        &global_mc.jvm_args
    }));
    win.set_jvm_preset_id(SharedString::from(
        effective.jvm_preset_id.as_deref().unwrap_or(""),
    ));
    win.set_jvm_preset_warning(SharedString::new());
    win.set_show_preset_overwrite_confirm(false);
    if let Ok(g) = svc.state.lock() {
        let global_manual = (!g.config.java.auto_select)
            .then_some(g.config.java.manual_path.as_deref())
            .flatten();
        jvm_presets_ui::sync_edit_preset_dropdown(
            win,
            &g.jvm_presets,
            &g.java_runtimes,
            global_manual,
        );
    }
    // Console
    win.set_override_console(inst.overrides.override_console);
    win.set_show_console_on_launch(effective.show_console_on_launch);
    win.set_show_console_on_crash(effective.show_console_on_crash);
    win.set_close_console_on_exit(effective.close_console_on_exit);

    // Tweaks
    win.set_is_linux(cfg!(target_os = "linux"));
    win.set_is_windows(cfg!(target_os = "windows"));
    win.set_override_tweaks(inst.overrides.override_tweaks);
    win.set_enable_gamemode(effective.tweaks.enable_gamemode);
    win.set_enable_mangohud(effective.tweaks.enable_mangohud);
    win.set_use_discrete_gpu(effective.tweaks.use_discrete_gpu);
    win.set_use_zink(effective.tweaks.use_zink);
    win.set_windows_high_performance_mode(effective.tweaks.windows_high_performance_mode);
    win.set_windows_process_priority(SharedString::from(
        effective.tweaks.windows_process_priority.id(),
    ));
    win.set_local_skins(effective.tweaks.local_skins);
    win.set_override_native_libraries(inst.overrides.override_native_libraries);
    win.set_use_system_glfw(effective.tweaks.use_system_glfw);
    win.set_system_glfw_path(SharedString::from(
        effective.tweaks.system_glfw_path.as_deref().unwrap_or(""),
    ));
    win.set_detected_glfw_path(SharedString::from(
        crab_launcher::core::tweaks::native_libs::auto_detect_native_lib(
            crab_launcher::core::tweaks::native_libs::NativeLibKind::Glfw,
        )
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default(),
    ));
    win.set_use_system_openal(effective.tweaks.use_system_openal);
    win.set_system_openal_path(SharedString::from(
        effective.tweaks.system_openal_path.as_deref().unwrap_or(""),
    ));
    win.set_detected_openal_path(SharedString::from(
        crab_launcher::core::tweaks::native_libs::auto_detect_native_lib(
            crab_launcher::core::tweaks::native_libs::NativeLibKind::OpenAl,
        )
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default(),
    ));
    win.set_use_system_sdl(effective.tweaks.use_system_sdl);
    win.set_system_sdl_path(SharedString::from(
        effective.tweaks.system_sdl_path.as_deref().unwrap_or(""),
    ));
    win.set_detected_sdl_path(SharedString::from(
        crab_launcher::core::tweaks::native_libs::auto_detect_native_lib(
            crab_launcher::core::tweaks::native_libs::NativeLibKind::Sdl,
        )
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default(),
    ));
    let lwjgl3_supported = crab_launcher::core::tweaks::native_libs::is_lwjgl3_minecraft_version(
        &inst.minecraft_version,
    );
    let sdl_supported = {
        let meta_path = svc.paths.version_metadata_file(&inst.minecraft_version);
        std::fs::read_to_string(&meta_path)
            .ok()
            .and_then(|s| serde_json::from_str::<VersionMetadata>(&s).ok())
            .map(|vm| {
                let (l3, sdl) =
                    crab_launcher::core::tweaks::native_libs::detect_version_native_lib_support(
                        &vm,
                    );
                l3 && sdl
            })
            .unwrap_or(false)
    };
    win.set_native_lwjgl3_supported(lwjgl3_supported);
    win.set_native_sdl_supported(sdl_supported);
    win.set_override_legacy_tweaks(inst.overrides.override_legacy_tweaks);
    win.set_legacy_online_fixes(effective.tweaks.legacy_online_fixes);
    if let Ok(g) = svc.state.lock() {
        let valid_override = inst.overrides.override_account
            && inst
                .overrides
                .account_id
                .as_deref()
                .is_some_and(|id| g.accounts.iter().any(|a| a.id == id));
        win.set_override_account(valid_override);
        let chosen_id = if valid_override {
            inst.overrides.account_id.as_deref()
        } else {
            None
        };
        sync_edit_account_override_dropdown(win, &g, chosen_id);
    }
    win.set_gamemode_available(caps.gamemode.is_available());
    win.set_gamemode_status(localization::message(&caps.gamemode.short_label()));
    win.set_mangohud_available(caps.mangohud.is_available());
    win.set_mangohud_status(localization::message(&caps.mangohud.short_label()));
    win.set_discrete_gpu_available(caps.gpu.has_discrete_gpu());
    win.set_gpu_detail(SharedString::from(&caps.gpu.detail));
    win.set_zink_available(caps.zink.is_available());
    win.set_zink_status(localization::message(&caps.zink.short_label()));

    win.set_error_message(SharedString::new());
    if same_instance {
        let active_page = win.get_active_page();
        EDIT_MOD_CACHE.with(|cache| cache.borrow_mut().take());
        EDIT_RESOURCE_CACHE.with(|cache| cache.borrow_mut().take());
        if active_page == 1 {
            refresh_edit_mods_ui(win, svc, &inst);
        } else if matches!(active_page, 2 | 3) {
            refresh_edit_resources_ui(win, svc, &inst);
        }
    }
    true
}

fn refresh_edit_content_tab(
    win: &EditInstanceWindow,
    svc: &Services,
    inst: &InstanceMetadata,
    kind: ContentKind,
) {
    if !win.window().is_visible() || win.get_instance_id().as_str() != inst.id.as_str() {
        return;
    }
    match kind {
        ContentKind::Mod => {
            EDIT_MOD_CACHE.with(|cache| cache.borrow_mut().take());
            if win.get_active_page() == 1 {
                refresh_edit_mods_ui(win, svc, inst);
            }
        }
        ContentKind::ResourcePack | ContentKind::ShaderPack => {
            EDIT_RESOURCE_CACHE.with(|cache| cache.borrow_mut().take());
            if matches!(win.get_active_page(), 2 | 3 | 4 | 5) {
                refresh_edit_resources_ui(win, svc, inst);
            }
        }
    }
}

fn sync_edit_account_override_dropdown(
    win: &EditInstanceWindow,
    state: &AppState,
    selected_id: Option<&str>,
) {
    let theme = win.global::<Theme>();
    let offline_fallback = theme.get_offline_account_avatar();
    let user_fallback = theme.get_icon_user();

    let account_items: Vec<AccountItem> = state
        .accounts
        .iter()
        .map(|acc| AccountItem {
            id: SharedString::from(&acc.id),
            username: SharedString::from(&acc.username),
            kind: SharedString::from(
                if acc.kind == crab_launcher::core::auth::account::AccountKind::Offline {
                    "Offline"
                } else {
                    "Microsoft"
                },
            ),
            status: SharedString::new(),
            is_default: acc.is_default,
            avatar: account_avatar(state, acc),
        })
        .collect();
    win.set_accounts(ModelRc::from(Rc::new(VecModel::from(account_items))));

    let options: Vec<DropdownOption> = state
        .accounts
        .iter()
        .map(|acc| {
            let av = account_avatar(state, acc);
            let icon = if av.size().width > 0 {
                av
            } else if acc.kind == crab_launcher::core::auth::account::AccountKind::Offline {
                offline_fallback.clone()
            } else {
                user_fallback.clone()
            };
            DropdownOption {
                id: SharedString::from(&acc.id),
                label: SharedString::from(&acc.username),
                detail: SharedString::from(acc.kind.label()),
                enabled: true,
                icon,
                has_icon: true,
            }
        })
        .collect();

    win.set_has_accounts(!options.is_empty());

    let selected_idx = selected_id
        .and_then(|id| options.iter().position(|o| o.id.as_str() == id))
        .or_else(|| state.accounts.iter().position(|a| a.is_default))
        .unwrap_or(0);

    if let Some(opt) = options.get(selected_idx) {
        win.set_account_override_id(opt.id.clone());
        win.set_account_override_label(opt.label.clone());
        win.set_account_override_icon(opt.icon.clone());
        win.set_account_override_has_icon(opt.has_icon);
        win.set_account_override_index(selected_idx as i32);
    } else {
        win.set_account_override_id(SharedString::new());
        win.set_account_override_label(localization::message("No account"));
        win.set_account_override_icon(Image::default());
        win.set_account_override_has_icon(false);
        win.set_account_override_index(0);
    }
    win.set_account_override_options(ModelRc::new(VecModel::from(options)));
}

struct EditModSnapshot {
    metadata: crab_launcher::core::mods::metadata::LocalMod,
    last_modified: String,
    icon: Option<EditIconPixels>,
}

struct EditMods {
    index: ModIndex,
    entries: Vec<EditModSnapshot>,
}

thread_local! {
    static EDIT_MOD_CACHE: std::cell::RefCell<Option<EditMods>> =
        const { std::cell::RefCell::new(None) };
}

fn refresh_edit_mods_ui(win: &EditInstanceWindow, svc: &Services, inst: &InstanceMetadata) {
    let request = win.get_mods_request().wrapping_add(1);
    win.set_mods_request(request);
    win.set_mods_loading(true);
    win.set_mods_error(SharedString::new());
    let weak = win.as_weak();
    let id = inst.id.clone();
    let mods_dir = svc.paths.instance_game_dir(&inst.dir_name).join("mods");
    let cache_dir = svc.paths.cache_dir.join("mod-icons");
    let expected_loader = inst.modloader_spec.as_ref().map(|s| s.kind);
    svc.rt.spawn_blocking(move || {
        let _scan = crate::startup_diagnostics::stage("bg.edit_instance_mods").entered();
        let index = ModIndex::load(&mods_dir);
        let mods: Vec<_> = list_local_mods(&mods_dir, expected_loader)
            .into_iter()
            .map(|m| {
                let rec = index.find_by_file(&m.file_name);
                let last_modified = std::fs::metadata(mods_dir.join(&m.file_name))
                    .and_then(|md| md.modified())
                    .ok()
                    .map(|st| {
                        let dt: chrono::DateTime<chrono::Local> = st.into();
                        dt.format("%Y-%m-%d").to_string()
                    })
                    .unwrap_or_default();
                let icon = rec
                    .and_then(|record| {
                        let safe_id: String = record
                            .project_id
                            .chars()
                            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                            .collect();
                        let path = cache_dir.join(format!(
                            "{}-{}.png",
                            record.provider.label().to_lowercase(),
                            safe_id
                        ));
                        image::open(path).ok().map(|image| image.into_rgba8())
                    })
                    .or_else(|| m.icon_bytes.as_deref().and_then(modpack_ui::decode_icon));
                EditModSnapshot {
                    metadata: m,
                    last_modified,
                    icon: icon.map(rgba_pixels),
                }
            })
            .collect();
        let _ = weak.upgrade_in_event_loop(move |win| {
            if win.get_instance_id() != id || win.get_mods_request() != request {
                return;
            }
            let snapshot = EditMods {
                index,
                entries: mods,
            };
            apply_edit_mods(&win, &snapshot);
            win.set_mods_loading(false);
            EDIT_MOD_CACHE.with(|cache| *cache.borrow_mut() = Some(snapshot));
        });
    });
}

fn apply_edit_mods(win: &EditInstanceWindow, snapshot: &EditMods) {
    let _apply = crate::startup_diagnostics::stage("ui.edit_instance_mods").entered();
    let query = win.get_mod_search_query().to_lowercase();
    let mods: Vec<_> = snapshot
        .entries
        .iter()
        .filter(|entry| query.is_empty() || entry.metadata.name.to_lowercase().contains(&query))
        .map(|entry| {
            let m = &entry.metadata;
            let rec = snapshot.index.find_by_file(&m.file_name);
            let unknown = m.warning.as_deref() == Some("Unknown mod metadata");
            let name = rec
                .filter(|_| unknown)
                .map(|r| r.title.as_str())
                .filter(|title| !title.is_empty())
                .unwrap_or(&m.name);
            let version = rec
                .filter(|_| m.version == "Unknown")
                .map(|r| r.version_number.as_str())
                .filter(|v| !v.is_empty())
                .unwrap_or(&m.version);
            let author = rec
                .map(|r| r.author.as_str())
                .filter(|a| !a.is_empty())
                .unwrap_or(&m.author);
            let description = rec
                .map(|r| r.description.as_str())
                .filter(|d| !d.is_empty())
                .unwrap_or(&m.description);
            let warning = if rec.is_some() && unknown {
                ""
            } else {
                m.warning.as_deref().unwrap_or("")
            };
            let has_icon = entry.icon.is_some();
            let icon = entry
                .icon
                .clone()
                .map(Image::from_rgba8)
                .unwrap_or_default();
            LocalModItem {
                file_name: m.file_name.as_str().into(),
                name: name.into(),
                version: version.into(),
                loader: m.loader.map(|l| l.short_name()).unwrap_or("Unknown").into(),
                last_modified: entry.last_modified.as_str().into(),
                provider: rec.map(|r| r.provider.label()).unwrap_or("Local").into(),
                homepage_url: rec.map(|r| r.homepage_url.as_str()).unwrap_or("").into(),
                author: author.into(),
                description: description.into(),
                icon,
                has_icon,
                enabled: m.enabled,
                selected: false,
                warning: warning.into(),
            }
        })
        .collect();
    let prev_selected = win.get_selected_mod_file();
    let chosen = if !prev_selected.is_empty() {
        mods.iter()
            .find(|m| m.file_name == prev_selected)
            .or_else(|| mods.first())
    } else {
        mods.first()
    };
    if let Some(first) = chosen {
        win.set_selected_mod_file(first.file_name.clone());
        win.set_selected_mod_name(first.name.clone());
        win.set_selected_mod_author(first.author.clone());
        win.set_selected_mod_description(first.description.clone());
        win.set_selected_mod_url(first.homepage_url.clone());
        win.set_selected_mod_provider(first.provider.clone());
        win.set_selected_mod_icon(first.icon.clone());
        win.set_selected_mod_has_icon(first.has_icon);
    } else {
        win.set_selected_mod_file(SharedString::new());
    }
    win.set_mods(ModelRc::new(VecModel::from(mods)));
}

type EditIconPixels = SharedPixelBuffer<slint::Rgba8Pixel>;

fn rgba_pixels(image: image::RgbaImage) -> EditIconPixels {
    SharedPixelBuffer::clone_from_slice(image.as_raw(), image.width(), image.height())
}

fn populate_launch_summary_window(
    win: &LaunchSummaryWindow,
    svc: &Services,
    instance_id: &str,
) -> bool {
    let Ok(guard) = svc.state.lock() else {
        return false;
    };
    let Some(inst) = guard
        .instances
        .iter()
        .find(|i| i.id == instance_id)
        .cloned()
    else {
        return false;
    };
    let config = guard.config.clone();
    let runtimes = guard.java_runtimes.clone();
    let caps = guard.capabilities.clone();
    drop(guard);

    let effective = EffectiveInstanceSettings::resolve(&config, &inst.overrides);
    let version_json = svc.paths.version_metadata_file(&inst.minecraft_version);
    let base_meta: Option<VersionMetadata> = std::fs::read(&version_json)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let loader_profile_path = svc
        .paths
        .instance_dir(&inst.dir_name)
        .join("loader-profile.json");
    let loader_profile: Option<LoaderProfile> = if loader_profile_path.exists() {
        std::fs::read(&loader_profile_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
    } else {
        None
    };
    let composed_meta = base_meta
        .as_ref()
        .map(|bm| compose_version_metadata(bm, loader_profile.as_ref()));

    let required_major = composed_meta
        .as_ref()
        .map(required_java_major)
        .unwrap_or(17);

    let pinned = composed_meta.as_ref().and_then(|meta| {
        let loader = inst.modloader_spec.as_ref().map(|spec| spec.kind);
        let major = JavaMajorRange::for_instance(required_java_major(meta), loader).minimum();
        config
            .java
            .pinned_installations
            .get(&major)
            .map(|path| (major, path))
    });

    let (java_label, java_path) = if let Some(manual) = &effective.manual_java_path {
        let p = PathBuf::from(manual);
        let lbl = runtimes
            .iter()
            .find(|r| r.path == p)
            .map(|r| r.display_label())
            .unwrap_or_else(|| manual.clone());
        (lbl, Some(p))
    } else if let Some((major, path)) = pinned {
        (
            localization::template("Pinned Java {0}", &[&major]).to_string(),
            Some(PathBuf::from(path)),
        )
    } else if let Some(found) = select_compatible_runtime(&runtimes, required_major) {
        (
            format!("Auto: {}", found.display_label()),
            Some(found.path.clone()),
        )
    } else {
        (
            format!("Auto (Java {required_major} required — will download/select on launch)"),
            None,
        )
    };

    let platform = TargetPlatform::current();
    let summary = build_launch_summary(
        &inst,
        composed_meta.as_ref(),
        &effective,
        &java_label,
        java_path,
        &caps,
        &svc.paths,
        &platform,
    );

    if let Ok(mut guard) = svc.state.lock() {
        guard.last_launch_summary_text = summary.plain_text.clone();
    }

    let items: Vec<LaunchSummaryRowItem> = summary
        .rows
        .into_iter()
        .map(|r| LaunchSummaryRowItem {
            label: localization::message(&r.label),
            value: localization::message(&r.value),
            source: localization::message(&r.source),
        })
        .collect();

    win.set_instance_name(SharedString::from(summary.instance_name));
    win.set_rows(ModelRc::from(Rc::new(VecModel::from(items))));
    win.set_warnings_text(SharedString::from(summary.warnings.join("\n")));
    win.set_copy_feedback(SharedString::new());
    true
}

fn refresh_console_window(win: &ConsoleWindow, state: &Arc<Mutex<AppState>>, instance_id: &str) {
    let query = win.get_search_query().to_string().to_lowercase();
    let icons_dir = AppPaths::resolve().map(|p| p.icons_dir()).ok();
    if let Ok(guard) = state.lock() {
        let inst_opt = guard.instances.iter().find(|i| i.id == instance_id);
        let name = inst_opt.map(|i| i.name.as_str()).unwrap_or("Minecraft");
        let (inst_icon, has_icon) = load_instance_icon_image(
            inst_opt.and_then(|i| i.icon_key.as_deref()),
            icons_dir.as_deref(),
        );
        let is_running = guard.running_instances.contains(instance_id);
        win.set_instance_name(SharedString::from(name));
        win.set_instance_icon(inst_icon);
        win.set_has_instance_icon(has_icon);
        win.set_is_running(is_running);
        win.set_process_status(SharedString::from(if is_running {
            "Running"
        } else {
            "Stopped"
        }));

        let lines: Vec<ConsoleLogLine> = guard
            .console_buffers
            .get(instance_id)
            .map(|buf| {
                buf.entries()
                    .iter()
                    .filter(|e| query.is_empty() || e.message.to_lowercase().contains(&query))
                    .map(|e| ConsoleLogLine {
                        timestamp: SharedString::from(&e.timestamp),
                        level: SharedString::from(e.level.code()),
                        message: SharedString::from(&e.message),
                    })
                    .collect()
            })
            .unwrap_or_default();
        win.set_lines(ModelRc::from(Rc::new(VecModel::from(lines))));
        win.invoke_follow_log();
    }
}

fn set_status(main_weak: &Weak<MainWindow>, message: impl Into<String>) {
    let msg = message.into();
    let main_weak = main_weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(win) = main_weak.upgrade() {
            if let Some(rest) = msg.strip_prefix("Launch failed:") {
                let detail = rest.trim();
                let summary = detail.lines().next().unwrap_or(detail).trim();
                win.set_launch_error_message(localization::template(
                    "Launch failed: {0}",
                    &[&summary],
                ));
                win.set_launch_error_details(SharedString::from(msg.as_str()));
            } else {
                win.set_launch_error_message(SharedString::new());
                win.set_launch_error_details(SharedString::new());
            }
            apply_main_status(&win, msg);
        }
    });
}

fn wire_install_java_callbacks(
    settings_window: &Rc<SettingsWindow>,
    ij_window: &Rc<InstallJavaWindow>,
    svc: &Services,
) {
    {
        let ij_weak = ij_window.as_weak();
        let svc = svc.clone();
        ij_window.on_provider_changed(move |idx| {
            trigger_java_catalog_fetch(&ij_weak, &svc, JavaProviderKind::from_index(idx));
        });
    }
    {
        let ij_weak = ij_window.as_weak();
        let state = svc.state.clone();
        ij_window.on_major_selected(move |_| {
            if let Some(win) = ij_weak.upgrade() {
                refresh_install_java_ui(&win, &state, false);
            }
        });
    }
    {
        let ij_weak = ij_window.as_weak();
        let state = svc.state.clone();
        ij_window.on_filters_changed(move || {
            if let Some(win) = ij_weak.upgrade() {
                refresh_install_java_ui(&win, &state, false);
            }
        });
    }
    {
        let ij_weak = ij_window.as_weak();
        let state = svc.state.clone();
        ij_window.on_sort_column_clicked(move |col| {
            if let Some(win) = ij_weak.upgrade() {
                if win.get_sort_column() == col {
                    win.set_sort_ascending(!win.get_sort_ascending());
                } else {
                    win.set_sort_column(col);
                    win.set_sort_ascending(matches!(col, 1 | 3 | 4));
                }
                refresh_install_java_ui(&win, &state, false);
            }
        });
    }
    {
        let ij_weak = ij_window.as_weak();
        let svc = svc.clone();
        ij_window.on_refresh_clicked(move || {
            let idx = ij_weak
                .upgrade()
                .map(|w| w.get_selected_provider())
                .unwrap_or(0);
            trigger_java_catalog_fetch(&ij_weak, &svc, JavaProviderKind::from_index(idx));
        });
    }
    {
        let ij_weak = ij_window.as_weak();
        let state = svc.state.clone();
        ij_window.on_cancel_clicked(move || {
            if let Ok(mut g) = state.lock() {
                g.java_catalog_request = g.java_catalog_request.wrapping_add(1);
            }
            if let Some(win) = ij_weak.upgrade() {
                win.set_is_loading(false);
                window_sizes::hide(win.window());
            }
        });
    }
    {
        let ij_weak = ij_window.as_weak();
        let state = svc.state.clone();
        ij_window.window().on_close_requested(move || {
            if let Ok(mut g) = state.lock() {
                g.java_catalog_request = g.java_catalog_request.wrapping_add(1);
            }
            if let Some(win) = ij_weak.upgrade() {
                win.set_is_loading(false);
                window_sizes::hide(win.window());
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
    {
        let settings_weak = settings_window.as_weak();
        let ij_weak = ij_window.as_weak();
        let svc = svc.clone();
        ij_window.on_download_clicked(move |idx| {
            let build = svc
                .state
                .lock()
                .ok()
                .and_then(|g| g.java_catalog.get(idx as usize).cloned());
            let Some(build) = build else {
                return;
            };
            if let Some(win) = ij_weak.upgrade() {
                win.set_is_installing(true);
                win.set_status_message(localization::template(
                    "Installing {0} {1}...",
                    &[&build.distribution, &build.full_version],
                ));
            }
            let settings_weak = settings_weak.clone();
            let ij_weak = ij_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let cancel = CancellationToken::new();
                if let Ok(mut g) = svc.state.lock() {
                    g.active_install_cancel = Some(cancel.clone());
                }
                let provider_slot_key = match build.provider {
                    JavaProviderKind::Mojang => "java-mojang",
                    JavaProviderKind::Adoptium => "java-adoptium",
                    JavaProviderKind::Azul => "java-azul",
                    JavaProviderKind::Semeru => "java-ibm",
                };
                let op_id = task_progress_ui::begin_session(
                    format!("Installing {} {}", build.distribution, build.full_version),
                    "java",
                    true,
                    vec![
                        task_progress_ui::TaskSlotSpec::running(
                            "java-dl",
                            format!("Download {} {}", build.distribution, build.full_version),
                            provider_slot_key,
                            "Running",
                        ),
                        task_progress_ui::TaskSlotSpec::queued(
                            "java-extract",
                            "Extract & Verify Java Runtime",
                            "verify",
                        ),
                    ],
                );
                let res = install_java_build_with_progress(
                    &build,
                    &svc.paths,
                    &svc.http_client,
                    &svc.download_manager,
                    &cancel,
                    move |jp: JavaInstallProgress| {
                        let slot_idx = jp.step.saturating_sub(1) as usize;
                        let ratio = if !jp.indeterminate {
                            if jp.total_bytes > 0 {
                                (jp.downloaded_bytes as f32 / jp.total_bytes as f32).clamp(0.0, 1.0)
                            } else if jp.total_files > 0 {
                                (jp.completed_files as f32 / jp.total_files as f32).clamp(0.0, 1.0)
                            } else {
                                0.0
                            }
                        } else {
                            0.0
                        };
                        let mut parts = Vec::new();
                        if jp.total_files > 1 {
                            parts.push(format!("{}/{} files", jp.completed_files, jp.total_files));
                        }
                        if jp.total_bytes > 0 {
                            parts.push(format!(
                                "{} / {}",
                                format_bytes(jp.downloaded_bytes),
                                format_bytes(jp.total_bytes)
                            ));
                            if jp.bytes_per_sec > 0 {
                                parts.push(format!("{}/s", format_bytes(jp.bytes_per_sec)));
                            }
                        }
                        let detail = if parts.is_empty() {
                            Some(jp.stage.clone())
                        } else {
                            Some(parts.join("  •  "))
                        };
                        let status_txt = if jp.indeterminate {
                            if slot_idx == 0 {
                                "Running".to_string()
                            } else {
                                "Extracting...".to_string()
                            }
                        } else {
                            format!("{:.0}%", ratio * 100.0)
                        };
                        task_progress_ui::advance_to_slot(
                            op_id,
                            slot_idx,
                            status_txt,
                            ratio,
                            detail,
                            jp.indeterminate,
                        );
                    },
                )
                .await;
                if let Ok(mut g) = svc.state.lock() {
                    g.active_install_cancel = None;
                }
                match &res {
                    Ok(rt) => {
                        task_progress_ui::finish_session(op_id, Ok(()));
                        notify_user(
                            &svc.state,
                            &localization::message("Java Installation Complete"),
                            &rt.display_label(),
                            crab_launcher::platform::notifications::NotificationKind::Success,
                        );
                    }
                    Err(LauncherError::Cancelled) => task_progress_ui::finish_session(
                        op_id,
                        Err((true, "Java installation cancelled.".to_string())),
                    ),
                    Err(e) => {
                        let msg = format!("Java installation failed: {e}");
                        task_progress_ui::finish_session(op_id, Err((false, msg.clone())));
                        notify_user(
                            &svc.state,
                            &localization::message("Java Installation Failed"),
                            &msg,
                            crab_launcher::platform::notifications::NotificationKind::Error,
                        );
                    }
                }
                match res {
                    Ok(rt) => {
                        let label = rt.display_label();
                        if let Ok(mut guard) = svc.state.lock() {
                            guard.java_runtimes.retain(|r| r.path != rt.path);
                            guard.java_runtimes.insert(0, rt);
                        }
                        let state = svc.state.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = ij_weak.upgrade() {
                                win.set_is_installing(false);
                                win.set_status_message(localization::template(
                                    "Installed {0}",
                                    &[&label],
                                ));
                                window_sizes::hide(win.window());
                            }
                            if let Some(sw) = settings_weak.upgrade() {
                                populate_java_list(&sw, &state);
                                sw.set_java_status_message(localization::template(
                                    "Installed {0}",
                                    &[&label],
                                ));
                            }
                            SETUP_WIN.with(|cell| {
                                if let Some(setup) =
                                    cell.borrow().as_ref().and_then(|w| w.upgrade())
                                {
                                    setup_ui::sync_setup_window(&setup, &svc);
                                    setup.set_java_status_message(localization::template(
                                        "Installed {0}",
                                        &[&label],
                                    ));
                                }
                            });
                        });
                    }
                    Err(err) => {
                        let msg = format!("Install failed: {err}");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = ij_weak.upgrade() {
                                win.set_is_installing(false);
                                win.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }
}

fn open_java_catalog(
    win: &InstallJavaWindow,
    owner: &slint::Window,
    svc: &Services,
    instance: Option<InstanceJavaCatalog>,
) {
    let Ok(mut state) = svc.state.lock() else {
        return;
    };
    state.instance_java_catalog = instance;
    drop(state);
    win.set_selected_provider(0);
    win.set_major_search(SharedString::new());
    win.set_build_search(SharedString::new());
    trigger_java_catalog_fetch(&win.as_weak(), svc, JavaProviderKind::Mojang);
    window_positioning::show_modal_over(win.window(), owner, 900.0, 560.0);
}

async fn instance_java_range(
    svc: &Services,
    target: &InstanceJavaCatalog,
) -> Result<JavaMajorRange> {
    let version = &target.minecraft_version;
    let metadata: VersionMetadata = match read_json(&svc.paths.version_metadata_file(version)).await
    {
        Ok(metadata) => metadata,
        Err(_) => {
            let url = svc.state.lock().ok().and_then(|state| {
                state
                    .versions
                    .iter()
                    .find(|entry| &entry.id == version)
                    .map(|entry| entry.url.clone())
            });
            let url = match url {
                Some(url) if !url.is_empty() => url,
                _ => svc
                    .manifest_service
                    .fetch_or_cached()
                    .await?
                    .manifest
                    .find_version(version)
                    .map(|entry| entry.url.clone())
                    .ok_or_else(|| {
                        LauncherError::InvalidMetadata(format!(
                            "Could not find Minecraft {version} metadata."
                        ))
                    })?,
            };
            svc.http_client
                .get(url)
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?
        }
    };
    Ok(JavaMajorRange::for_instance(
        required_java_major(&metadata),
        target.loader,
    ))
}

fn trigger_java_catalog_fetch(
    ij_weak: &Weak<InstallJavaWindow>,
    svc: &Services,
    provider: JavaProviderKind,
) {
    let Some(win) = ij_weak.upgrade() else { return };
    let (request, target) = {
        let Ok(mut state) = svc.state.lock() else {
            return;
        };
        state.java_catalog_request = state.java_catalog_request.wrapping_add(1);
        state.java_catalog.clear();
        (
            state.java_catalog_request,
            state.instance_java_catalog.clone(),
        )
    };
    win.set_is_loading(true);
    win.set_has_available_builds(false);
    win.set_error_message(SharedString::new());
    win.set_selected_build_index(-1);
    win.set_preferred_build_index(-1);
    win.set_preferred_major(0);
    win.set_status_message(localization::template(
        "Loading {0} catalog...",
        &[&provider.label()],
    ));
    refresh_install_java_ui(&win, &svc.state, true);
    let ij_weak = ij_weak.clone();
    let svc = svc.clone();
    svc.rt.clone().spawn(async move {
        let result = async {
            let range = match &target {
                Some(target) => Some(instance_java_range(&svc, target).await?),
                None => None,
            };
            let mut builds = fetch_provider_builds(&svc.http_client, provider).await?;
            if let Some(range) = range {
                builds.retain(|build| range.contains(build.major_version));
            }
            Ok::<_, LauncherError>((builds, range.map(JavaMajorRange::minimum)))
        }
        .await;
        let _ = ij_weak.upgrade_in_event_loop(move |win| {
            let Ok(mut state) = svc.state.lock() else {
                return;
            };
            if request != state.java_catalog_request {
                return;
            }
            win.set_is_loading(false);
            match result {
                Ok((builds, preferred)) => {
                    let count = builds.len();
                    state.java_catalog = builds;
                    win.set_has_available_builds(count > 0);
                    let preferred = preferred
                        .and_then(|required| {
                            state
                                .java_catalog
                                .iter()
                                .map(|build| build.major_version)
                                .filter(|major| *major >= required)
                                .min()
                        })
                        .unwrap_or(0) as i32;
                    win.set_preferred_major(preferred);
                    win.set_selected_major(preferred);
                    win.set_status_message(localization::template(
                        "{0} build(s) available.",
                        &[&count],
                    ));
                    if count == 0 && target.is_some() {
                        win.set_error_message(localization::message(
                            "This provider has no compatible builds for the instance.",
                        ));
                    }
                }
                Err(error) => {
                    win.set_status_message(localization::message("Could not load Java builds."));
                    win.set_error_message(localization::message(&error.to_string()));
                }
            }
            drop(state);
            refresh_install_java_ui(&win, &svc.state, false);
        });
    });
}

fn refresh_install_java_ui(
    win: &InstallJavaWindow,
    state: &Arc<Mutex<AppState>>,
    reset_major: bool,
) {
    let major_query = win.get_major_search().to_string().to_lowercase();
    let build_query = win.get_build_search().to_string().to_lowercase();
    let want_jre = win.get_filter_jre();
    let want_jdk = win.get_filter_jdk();
    let only_rec = win.get_filter_recommended();

    let Ok(guard) = state.lock() else {
        return;
    };

    let mut by_major = std::collections::BTreeMap::<_, (bool, bool)>::new();
    for build in &guard.java_catalog {
        let recommendation = by_major.entry(build.major_version as i32).or_default();
        recommendation.0 |= build.is_recommended;
        recommendation.1 |= build.is_recommended
            && match build.package_type {
                JavaPackageType::Jre => want_jre,
                JavaPackageType::Jdk => want_jdk,
            };
    }
    let majors: Vec<_> = by_major
        .into_iter()
        .rev()
        .filter(|(major, (_, recommended_package))| {
            (!only_rec || *recommended_package)
                && (major_query.is_empty() || major.to_string().contains(&major_query))
        })
        .map(|(major, (is_recommended, _))| JavaMajorItem {
            major,
            is_recommended,
        })
        .collect();
    let selected_major = [win.get_preferred_major(), win.get_selected_major()]
        .into_iter()
        .find(|candidate| !reset_major && majors.iter().any(|item| item.major == *candidate))
        .or_else(|| majors.first().map(|item| item.major))
        .unwrap_or(0);

    let mut items: Vec<JavaBuildItem> = guard
        .java_catalog
        .iter()
        .enumerate()
        .filter(|(_, b)| b.major_version as i32 == selected_major)
        .filter(|(_, b)| match b.package_type {
            JavaPackageType::Jre => want_jre,
            JavaPackageType::Jdk => want_jdk,
        })
        .filter(|(_, b)| !only_rec || b.is_recommended)
        .filter(|(_, b)| {
            build_query.is_empty()
                || b.full_version.to_lowercase().contains(&build_query)
                || b.build_number
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&build_query)
                || b.arch.to_lowercase().contains(&build_query)
                || b.package_type.label().to_lowercase().contains(&build_query)
        })
        .map(|(idx, b)| JavaBuildItem {
            index: idx as i32,
            version: SharedString::from(&b.full_version),
            build: SharedString::from(b.build_number.as_deref().unwrap_or("-")),
            released: SharedString::from(b.release_date.as_deref().unwrap_or("-")),
            pkg_type: SharedString::from(b.package_type.label()),
            arch: SharedString::from(&b.arch),
            is_recommended: b.is_recommended,
        })
        .collect();

    let sort_col = win.get_sort_column();
    let sort_asc = win.get_sort_ascending();
    items.sort_by(|a, b| {
        let ord = match sort_col {
            1 => a.build.as_str().cmp(b.build.as_str()),
            2 => a.released.as_str().cmp(b.released.as_str()),
            3 => a.pkg_type.as_str().cmp(b.pkg_type.as_str()),
            4 => a.arch.as_str().cmp(b.arch.as_str()),
            _ => a.version.as_str().cmp(b.version.as_str()),
        };
        if sort_asc { ord } else { ord.reverse() }
    });

    let selected_build = items
        .iter()
        .find(|item| item.index == win.get_preferred_build_index())
        .map_or(-1, |item| item.index);
    win.set_selected_build_index(selected_build);
    win.set_major_versions(ModelRc::from(Rc::new(VecModel::from(majors))));
    win.set_selected_major(selected_major);
    win.set_builds(ModelRc::from(Rc::new(VecModel::from(items))));
}

fn wire_install_loader_callbacks(
    main_window: &MainWindow,
    edit_window: &Rc<EditInstanceWindow>,
    il_window: &Rc<InstallLoaderWindow>,
    svc: &Services,
) {
    {
        let il_weak = il_window.as_weak();
        let svc = svc.clone();
        il_window.on_loader_changed(move |idx| {
            let Some(kind) = ModloaderKind::from_index(idx) else {
                return;
            };
            let mc_ver = il_weak
                .upgrade()
                .map(|w| w.get_minecraft_version().to_string())
                .unwrap_or_default();
            trigger_loader_catalog_fetch(&il_weak, &svc, kind, mc_ver);
        });
    }
    {
        let il_weak = il_window.as_weak();
        let state = svc.state.clone();
        il_window.on_filters_changed(move || {
            if let Some(w) = il_weak.upgrade() {
                refresh_install_loader_ui(&w, &state);
            }
        });
    }
    {
        let il_weak = il_window.as_weak();
        let svc = svc.clone();
        il_window.on_refresh_clicked(move || {
            let Some(w) = il_weak.upgrade() else {
                return;
            };
            let Some(kind) = ModloaderKind::from_index(w.get_selected_loader()) else {
                return;
            };
            trigger_loader_catalog_fetch(
                &il_weak,
                &svc,
                kind,
                w.get_minecraft_version().to_string(),
            );
        });
    }
    {
        let il_weak = il_window.as_weak();
        il_window.on_cancel_clicked(move || {
            if let Some(w) = il_weak.upgrade() {
                window_sizes::hide(w.window());
            }
        });
    }
    {
        let main_weak = main_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let il_weak = il_window.as_weak();
        let svc = svc.clone();
        il_window.on_install_clicked(move |idx| {
            let Some(w) = il_weak.upgrade() else {
                return;
            };
            let instance_id = w.get_instance_id().to_string();
            let chosen = svc
                .state
                .lock()
                .ok()
                .and_then(|g| g.loader_catalog.get(idx as usize).cloned());
            let Some(chosen) = chosen else {
                return;
            };

            w.set_is_installing(true);
            w.set_error_message(SharedString::new());
            w.set_status_message(localization::template(
                "Installing {0} {1}...",
                &[&chosen.loader.label(), &chosen.version],
            ));

            let java_exec = svc
                .state
                .lock()
                .ok()
                .and_then(|g| g.java_runtimes.first().map(|r| r.path.clone()));

            let main_weak = main_weak.clone();
            let edit_weak = edit_weak.clone();
            let il_weak = il_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();

            rt.spawn(async move {
                let cancel = CancellationToken::new();
                if let Ok(mut g) = svc.state.lock() {
                    g.active_install_cancel = Some(cancel.clone());
                }
                let is_forge_like = matches!(
                    chosen.loader,
                    ModloaderKind::Forge | ModloaderKind::NeoForge
                );
                let mut slots = vec![
                    task_progress_ui::TaskSlotSpec::running(
                        "loader-profile",
                        format!("Fetch {} {} Profile", chosen.loader.label(), chosen.version),
                        "metadata",
                        "Resolving...",
                    ),
                    task_progress_ui::TaskSlotSpec::queued(
                        "loader-libs",
                        format!("Download {} Libraries", chosen.loader.short_name()),
                        "libraries",
                    ),
                ];
                if is_forge_like {
                    slots.push(task_progress_ui::TaskSlotSpec::queued(
                        "loader-proc",
                        format!("Run {} Install Processors", chosen.loader.short_name()),
                        "modloader",
                    ));
                }
                let op_id = task_progress_ui::begin_session(
                    format!("Installing {} {}", chosen.loader.label(), chosen.version),
                    "modloader",
                    true,
                    slots,
                );
                let res = install_modloader_with_progress(
                    &instance_id,
                    chosen.loader,
                    &chosen.version,
                    java_exec.as_deref(),
                    &svc.paths,
                    &svc.http_client,
                    &svc.download_manager,
                    &svc.instance_manager,
                    &cancel,
                    move |mp: ModloaderInstallProgress| {
                        let slot_idx = mp.step.saturating_sub(1) as usize;
                        let frac = if !mp.indeterminate && mp.total_files > 0 {
                            (mp.completed_files as f32 / mp.total_files as f32).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let detail = if !mp.indeterminate && mp.total_files > 0 {
                            Some(format!(
                                "{}  •  {}/{} files",
                                mp.stage, mp.completed_files, mp.total_files
                            ))
                        } else {
                            Some(mp.stage.clone())
                        };
                        let status_txt = if mp.indeterminate {
                            "Running".to_string()
                        } else {
                            format!("{:.0}%", frac * 100.0)
                        };
                        task_progress_ui::advance_to_slot(
                            op_id,
                            slot_idx,
                            status_txt,
                            frac,
                            detail,
                            mp.indeterminate,
                        );
                    },
                )
                .await;
                if let Ok(mut g) = svc.state.lock() {
                    g.active_install_cancel = None;
                }
                match &res {
                    Ok(_) => task_progress_ui::finish_session(op_id, Ok(())),
                    Err(LauncherError::Cancelled) => task_progress_ui::finish_session(
                        op_id,
                        Err((true, "Modloader installation cancelled.".to_string())),
                    ),
                    Err(e) => task_progress_ui::finish_session(
                        op_id,
                        Err((false, format!("Modloader installation failed: {e}"))),
                    ),
                }

                match res {
                    Ok(spec) => {
                        if let Ok(list) = svc.instance_manager.list_instances().await
                            && let Ok(mut g) = svc.state.lock()
                        {
                            g.instances = list;
                        }
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(il) = il_weak.upgrade() {
                                il.set_is_installing(false);
                                window_sizes::hide(il.window());
                            }
                            if let Some(ew) = edit_weak.upgrade() {
                                populate_edit_instance_window(&ew, &svc, &instance_id);
                            }
                            if let Some(main) = main_weak.upgrade() {
                                refresh_main_ui(&main, &svc.state, Some(&instance_id));
                                apply_main_status(
                                    &main,
                                    format!("Installed {} {}.", spec.kind.label(), spec.version),
                                );
                            }
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(il) = il_weak.upgrade() {
                                il.set_is_installing(false);
                                il.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }
}

fn trigger_loader_catalog_fetch(
    il_weak: &Weak<InstallLoaderWindow>,
    svc: &Services,
    kind: ModloaderKind,
    mc_version: String,
) {
    if let Some(w) = il_weak.upgrade() {
        w.set_is_loading(true);
        w.set_error_message(SharedString::new());
        w.set_selected_version_index(-1);
        w.set_status_message(localization::template(
            "Loading {0} versions for {1}...",
            &[&kind.short_name(), &mc_version],
        ));
    }
    let il_weak = il_weak.clone();
    let svc = svc.clone();
    svc.rt.spawn(async move {
        match fetch_loader_versions(&svc.http_client, kind, &mc_version).await {
            Ok(list) => {
                if let Ok(mut g) = svc.state.lock() {
                    g.loader_catalog = list;
                }
                let state = svc.state.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = il_weak.upgrade() {
                        w.set_is_loading(false);
                        refresh_install_loader_ui(&w, &state);
                    }
                });
            }
            Err(err) => {
                let msg = err.to_string();
                if let Ok(mut g) = svc.state.lock() {
                    g.loader_catalog.clear();
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = il_weak.upgrade() {
                        w.set_is_loading(false);
                        w.set_versions(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));
                        w.set_error_message(localization::message(&msg));
                    }
                });
            }
        }
    });
}

fn refresh_install_loader_ui(win: &InstallLoaderWindow, state: &Arc<Mutex<AppState>>) {
    let query = win.get_search_query().to_string().to_lowercase();
    let show_exp = win.get_show_experimental();
    let recommended_only = win.get_recommended_only();

    let Ok(guard) = state.lock() else {
        return;
    };

    let items: Vec<LoaderVersionItem> = guard
        .loader_catalog
        .iter()
        .enumerate()
        .filter(|(_, v)| !recommended_only || v.recommended)
        .filter(|(_, v)| show_exp || v.stable || v.recommended)
        .filter(|(_, v)| query.is_empty() || v.version.to_lowercase().contains(&query))
        .map(|(idx, v)| LoaderVersionItem {
            index: idx as i32,
            version: SharedString::from(&v.version),
            release_type: SharedString::from(if v.stable { "Stable" } else { "Experimental" }),
            status: SharedString::from(if v.recommended {
                "Recommended"
            } else {
                "Compatible"
            }),
            recommended: v.recommended,
        })
        .collect();

    let count = items.len();
    let default_idx = items
        .iter()
        .find(|i| i.recommended)
        .or_else(|| items.first())
        .map(|i| i.index)
        .unwrap_or(-1);

    win.set_versions(ModelRc::from(Rc::new(VecModel::from(items))));
    win.set_selected_version_index(default_idx);
    if !win.get_is_loading() && !win.get_is_installing() && win.get_error_message().is_empty() {
        win.set_status_message(localization::template(
            "{0} compatible version(s)",
            &[&count],
        ));
    }
}

fn populate_change_group_window(
    win: &ChangeGroupWindow,
    state: &Arc<Mutex<AppState>>,
    instance_id: &str,
) -> bool {
    if !instance_id.is_empty() {
        win.set_manage_mode(false);
    }
    let query = win.get_search_query().to_string().to_lowercase();
    let Ok(guard) = state.lock() else {
        return false;
    };
    let inst = guard.instances.iter().find(|i| i.id == instance_id);
    if inst.is_none() && !win.get_manage_mode() {
        return false;
    }

    let icons_dir = AppPaths::resolve().map(|p| p.icons_dir()).ok();
    let mut opts = Vec::new();
    if !win.get_manage_mode()
        && (query.is_empty() || "no group".contains(&query) || "ungrouped".contains(&query))
    {
        opts.push(GroupOption {
            id: SharedString::new(),
            name: SharedString::from("No Group"),
            icon: Image::default(),
            has_icon: false,
        });
    }
    for g in &guard.groups {
        if query.is_empty() || g.name.to_lowercase().contains(&query) {
            let (icon, has_icon) =
                load_instance_icon_image(g.icon_key.as_deref(), icons_dir.as_deref());
            opts.push(GroupOption {
                id: SharedString::from(&g.id),
                name: SharedString::from(&g.name),
                icon,
                has_icon,
            });
        }
    }

    win.set_instance_id(SharedString::from(instance_id));
    if let Some(inst) = inst {
        win.set_instance_name(SharedString::from(&inst.name));
        win.set_selected_group_id(SharedString::from(inst.group_id.as_deref().unwrap_or("")));
    }
    win.set_groups(ModelRc::from(Rc::new(VecModel::from(opts))));
    win.set_error_message(SharedString::new());
    true
}

fn wire_change_group_callbacks(
    main_window: &MainWindow,
    edit_window: &Rc<EditInstanceWindow>,
    cg_window: &Rc<ChangeGroupWindow>,
    svc: &Services,
) {
    {
        let cg_weak = cg_window.as_weak();
        let state = svc.state.clone();
        cg_window.on_search_changed(move |_| {
            if let Some(w) = cg_weak.upgrade() {
                let id = w.get_instance_id().to_string();
                let current_sel = w.get_selected_group_id();
                populate_change_group_window(&w, &state, &id);
                w.set_selected_group_id(current_sel);
            }
        });
    }
    {
        let main_weak = main_window.as_weak();
        let cg_weak = cg_window.as_weak();
        let svc = svc.clone();
        cg_window.on_create_group_clicked(move |name| {
            let name_str = name.to_string();
            let main_weak = main_weak.clone();
            let cg_weak = cg_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                match svc.group_manager.create_group(&name_str).await {
                    Ok(created) => {
                        let groups = svc.group_manager.load().await;
                        let selected_inst = svc.state.lock().ok().and_then(|mut g| {
                            g.groups = groups;
                            g.config.last_selected_instance.clone()
                        });
                        let new_gid = created.id;
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = cg_weak.upgrade() {
                                let id = w.get_instance_id().to_string();
                                populate_change_group_window(&w, &svc.state, &id);
                                w.set_selected_group_id(SharedString::from(&new_gid));
                            }
                            if let Some(main) = main_weak.upgrade() {
                                refresh_main_ui(&main, &svc.state, selected_inst.as_deref());
                            }
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = cg_weak.upgrade() {
                                w.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }
    {
        let main_weak = main_window.as_weak();
        let cg_weak = cg_window.as_weak();
        let svc = svc.clone();
        cg_window.on_rename_group_clicked(move |group_id, new_name| {
            let gid = group_id.to_string();
            let name_str = new_name.to_string();
            let main_weak = main_weak.clone();
            let cg_weak = cg_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                match svc.group_manager.rename_group(&gid, &name_str).await {
                    Ok(_) => {
                        let groups = svc.group_manager.load().await;
                        if let Ok(mut guard) = svc.state.lock() {
                            guard.groups = groups;
                        }
                        let state = svc.state.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = cg_weak.upgrade() {
                                let inst_id = w.get_instance_id().to_string();
                                let sel = w.get_selected_group_id();
                                populate_change_group_window(&w, &state, &inst_id);
                                w.set_selected_group_id(sel);
                            }
                            if let Some(main) = main_weak.upgrade() {
                                refresh_main_ui(&main, &state, None);
                            }
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = cg_weak.upgrade() {
                                w.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }
    {
        let main_weak = main_window.as_weak();
        let cg_weak = cg_window.as_weak();
        let svc = svc.clone();
        cg_window.on_delete_group_clicked(move |group_id| {
            let gid = group_id.to_string();
            let main_weak = main_weak.clone();
            let cg_weak = cg_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                if svc.group_manager.delete_group(&gid).await.is_ok() {
                    let groups = svc.group_manager.load().await;
                    if let Ok(mut guard) = svc.state.lock() {
                        guard.groups = groups;
                        for inst in &mut guard.instances {
                            if inst.group_id.as_deref() == Some(gid.as_str()) {
                                inst.group_id = None;
                            }
                        }
                    }
                    let state = svc.state.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = cg_weak.upgrade() {
                            let inst_id = w.get_instance_id().to_string();
                            populate_change_group_window(&w, &state, &inst_id);
                        }
                        if let Some(main) = main_weak.upgrade() {
                            refresh_main_ui(&main, &state, None);
                        }
                    });
                }
            });
        });
    }
    {
        let main_weak = main_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let cg_weak = cg_window.as_weak();
        let svc = svc.clone();
        cg_window.on_apply_clicked(move |inst_id, group_id| {
            let id = inst_id.to_string();
            let gid = {
                let s = group_id.to_string();
                if s.is_empty() { None } else { Some(s) }
            };
            let main_weak = main_weak.clone();
            let edit_weak = edit_weak.clone();
            let cg_weak = cg_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                if let Ok(updated) = svc.instance_manager.set_instance_group(&id, gid).await {
                    if let Ok(mut guard) = svc.state.lock()
                        && let Some(item) = guard.instances.iter_mut().find(|i| i.id == id)
                    {
                        *item = updated;
                    }
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = cg_weak.upgrade() {
                            window_sizes::hide(w.window());
                        }
                        if let Some(ew) = edit_weak.upgrade()
                            && ew.get_instance_id().as_str() == id
                        {
                            populate_edit_instance_window(&ew, &svc, &id);
                        }
                        if let Some(main) = main_weak.upgrade() {
                            refresh_main_ui(&main, &svc.state, Some(&id));
                        }
                    });
                }
            });
        });
    }
    {
        let cg_weak = cg_window.as_weak();
        cg_window.on_cancel_clicked(move || {
            if let Some(w) = cg_weak.upgrade() {
                window_sizes::hide(w.window());
            }
        });
    }
}

fn apply_grid_appearance(win: &MainWindow, cfg: &LauncherConfig) {
    let icon_px = match cfg.appearance.icon_size {
        InstanceIconSize::Small => 36.0,
        InstanceIconSize::Medium => 44.0,
        InstanceIconSize::Large => 54.0,
    };
    let gap_px = match cfg.appearance.grid_spacing {
        InstanceGridSpacing::Compact => 4.0,
        InstanceGridSpacing::Normal => 10.0,
        InstanceGridSpacing::Spacious => 18.0,
    };
    win.set_grid_icon_px(icon_px);
    win.set_grid_gap(gap_px);
    win.set_grid_show_name(cfg.appearance.show_instance_name);
    win.set_grid_show_version(cfg.appearance.show_mc_version);
    win.set_manual_sort_enabled(cfg.general.sort_by == InstanceSortBy::Manual);
    win.set_hide_sidebar_version_and_modloader(cfg.appearance.hide_sidebar_version_and_modloader);
    win.set_status_bar_show_instance_info(cfg.appearance.status_bar_show_instance_info);
    win.set_status_bar_show_playtime(cfg.appearance.status_bar_show_playtime);
    win.set_status_bar_show_last_played(cfg.appearance.status_bar_show_last_played);
    let t = win.global::<Theme>();
    t.set_enable_ui_animations(cfg.appearance.enable_ui_animations);
    t.set_enable_blur_effects(cfg.appearance.enable_blur_effects);
    t.set_enable_glass_overlays(cfg.appearance.enable_glass_overlays);
    t.set_enable_hover_outlines(cfg.appearance.enable_hover_outlines);
    t.set_enable_hover_gradients(cfg.appearance.enable_hover_gradients);
    t.set_enable_tooltips(cfg.appearance.enable_tooltips);
    t.set_tooltips_rounded_corners(cfg.appearance.tooltips_rounded_corners);
    t.set_context_menu_show_icons(cfg.appearance.show_context_menu_icons);
    t.set_context_menu_show_shortcuts(cfg.appearance.show_context_menu_shortcuts);
    t.set_context_menu_rounded_corners(cfg.appearance.context_menu_rounded_corners);
    t.set_label_rounded_corners(cfg.appearance.label_rounded_corners);
    t.set_enable_theme_wallpapers(cfg.appearance.enable_theme_wallpapers);
    t.set_wallpaper_opacity((cfg.appearance.wallpaper_opacity.min(100) as f32) / 100.0);
}

fn resolve_instance_icon_disk_path(icon_key: Option<&str>, paths: &AppPaths) -> Option<PathBuf> {
    let key = icon_key.unwrap_or("grass").trim();
    let key = if key.is_empty() { "grass" } else { key };
    if !key.contains('/') && !key.contains('\\') && !key.contains("..") {
        let icons_dir = paths.icons_dir();
        let custom = icons_dir.join(key);
        if custom.is_file() {
            return Some(custom);
        }
        for ext in ["png", "jpg", "jpeg", "webp"] {
            let candidate = icons_dir.join(format!("{key}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(&(bkey, _, _, data)) = BUILTIN_INSTANCE_ICONS.iter().find(|entry| entry.0 == key) {
        let cache_dir = paths.cache_dir.join("instance-icons");
        let _ = std::fs::create_dir_all(&cache_dir);
        let out_path = cache_dir.join(format!("{bkey}.png"));
        if !out_path.is_file() {
            let _ = std::fs::write(&out_path, data);
        }
        if out_path.is_file() {
            return Some(out_path);
        }
    }
    None
}

fn load_instance_icon_image(
    icon_key: Option<&str>,
    icons_dir: Option<&std::path::Path>,
) -> (Image, bool) {
    if let Some(image) = icon_key.and_then(builtin_instance_icon) {
        return (image, true);
    }
    if let (Some(key), Some(dir)) = (icon_key, icons_dir)
        && !key.trim().is_empty()
        && !key.contains('/')
        && !key.contains('\\')
        && !key.contains("..")
    {
        let p = dir.join(key);
        if p.is_file()
            && let Some(img) = load_icon_thumbnail_from_path(&p, 128)
        {
            return (img, true);
        }
    }
    (Image::default(), false)
}

type BuiltinIcon = (&'static str, &'static str, &'static str, &'static [u8]);
const BUILTIN_INSTANCE_ICONS: &[BuiltinIcon] =
    include!(concat!(env!("OUT_DIR"), "/instance_icons.rs"));

const MAX_MANAGED_ICON_CACHE_ENTRIES: usize = 64;

#[derive(Hash, PartialEq, Eq, Clone)]
struct ManagedIconCacheKey {
    path: PathBuf,
    file_len: u64,
    mtime_nanos: u128,
    max_dim: u32,
}

thread_local! {
    static BUILTIN_ICON_CACHE: std::cell::RefCell<HashMap<&'static str, Option<Image>>> =
        std::cell::RefCell::new(HashMap::new());
    static MANAGED_ICON_CACHE: std::cell::RefCell<Vec<(ManagedIconCacheKey, Option<Image>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn clear_builtin_icon_cache() {
    BUILTIN_ICON_CACHE.with(|images| {
        let mut guard = images.borrow_mut();
        guard.clear();
        guard.shrink_to_fit();
    });
}

fn clear_managed_icon_thumbnails() {
    MANAGED_ICON_CACHE.with(|cache| {
        let mut guard = cache.borrow_mut();
        guard.retain(|(k, _)| k.max_dim > 96);
        guard.shrink_to_fit();
    });
}

/// Rasterizes an SVG once into a bounded, antialiased RGBA8 `SharedPixelBuffer` (`<= max_dim`).
/// Prevents Slint from retaining complex SVG DOM trees or re-rasterizing SVGs on every size/tint/repaint.
fn rasterize_svg_bounded(data: &[u8], max_dim: u32) -> Option<Image> {
    const MAX_SVG_BYTES: usize = 4 * 1024 * 1024;
    if data.is_empty() || data.len() > MAX_SVG_BYTES {
        return None;
    }
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(data, &opt).ok()?;
    let src = tree.size();
    let src_w = src.width();
    let src_h = src.height();
    if !src_w.is_finite() || !src_h.is_finite() || src_w <= 0.0 || src_h <= 0.0 {
        return None;
    }
    let scale = max_dim as f32 / src_w.max(src_h);
    let dst_w = (src_w * scale).round().clamp(1.0, max_dim as f32) as u32;
    let dst_h = (src_h * scale).round().clamp(1.0, max_dim as f32) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(dst_w, dst_h)?;
    let transform =
        resvg::tiny_skia::Transform::from_scale(dst_w as f32 / src_w, dst_h as f32 / src_h);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    // `tiny-skia` renders premultiplied RGBA8; unpremultiply for `slint::Image::from_rgba8`.
    let mut rgba = pixmap.take();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        if a > 0 && a < 255 {
            let af = 255.0 / f32::from(a);
            px[0] = (f32::from(px[0]) * af).round().min(255.0) as u8;
            px[1] = (f32::from(px[1]) * af).round().min(255.0) as u8;
            px[2] = (f32::from(px[2]) * af).round().min(255.0) as u8;
        }
    }
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, dst_w, dst_h);
    Some(Image::from_rgba8(buf))
}

/// Selects and decodes the highest-quality resolution frame from a multi-size `.ico` file
/// for the requested `target_dim` (preferring the smallest frame `>= target_dim`, or the largest
/// available frame, breaking ties by highest bits-per-pixel).
fn decode_best_ico_entry(data: &[u8], target_dim: u32) -> Option<image::DynamicImage> {
    if data.len() < 6 {
        return None;
    }
    let reserved = u16::from_le_bytes([data[0], data[1]]);
    let ico_type = u16::from_le_bytes([data[2], data[3]]);
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    if reserved != 0 || ico_type != 1 || count == 0 || data.len() < 6 + count * 16 {
        return None;
    }

    let mut best: Option<(usize, u32, u16, usize, usize)> = None;
    for i in 0..count {
        let off = 6 + i * 16;
        let w = if data[off] == 0 {
            256
        } else {
            u32::from(data[off])
        };
        let h = if data[off + 1] == 0 {
            256
        } else {
            u32::from(data[off + 1])
        };
        let dim = w.max(h);
        let bpp = u16::from_le_bytes([data[off + 6], data[off + 7]]);
        let size =
            u32::from_le_bytes([data[off + 8], data[off + 9], data[off + 10], data[off + 11]])
                as usize;
        let img_offset = u32::from_le_bytes([
            data[off + 12],
            data[off + 13],
            data[off + 14],
            data[off + 15],
        ]) as usize;
        if size == 0
            || img_offset
                .checked_add(size)
                .is_none_or(|end| end > data.len())
        {
            continue;
        }
        let is_better = match best {
            None => true,
            Some((_, best_dim, best_bpp, _, _)) => {
                let cur_ge = dim >= target_dim;
                let best_ge = best_dim >= target_dim;
                match (cur_ge, best_ge) {
                    (true, false) => true,
                    (false, true) => false,
                    (true, true) => dim < best_dim || (dim == best_dim && bpp > best_bpp),
                    (false, false) => dim > best_dim || (dim == best_dim && bpp > best_bpp),
                }
            }
        };
        if is_better {
            best = Some((off, dim, bpp, img_offset, size));
        }
    }

    let (entry_off, _, _, img_offset, size) = best?;
    let payload = &data[img_offset..img_offset + size];
    // Modern ICO frames are frequently PNG-encoded directly.
    if payload.starts_with(b"\x89PNG\r\n\x1a\n") {
        return image::load_from_memory_with_format(payload, image::ImageFormat::Png).ok();
    }
    // Re-wrap the selected BMP/DIB frame as a single-entry ICO so `image`'s ICO decoder uses it.
    let mut single_ico = Vec::with_capacity(22 + size);
    single_ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    single_ico.extend_from_slice(&data[entry_off..entry_off + 12]);
    single_ico.extend_from_slice(&22u32.to_le_bytes());
    single_ico.extend_from_slice(payload);
    image::load_from_memory_with_format(&single_ico, image::ImageFormat::Ico).ok()
}

fn decode_bounded_icon_bytes(data: &[u8], format: &str, max_dim: u32) -> Option<Image> {
    if format.eq_ignore_ascii_case("svg") {
        return rasterize_svg_bounded(data, max_dim);
    }
    let decoded = if format.eq_ignore_ascii_case("ico") {
        decode_best_ico_entry(data, max_dim).or_else(|| image::load_from_memory(data).ok())
    } else {
        image::load_from_memory(data).ok()
    };
    if let Some(img) = decoded {
        let resized = if img.width() > max_dim || img.height() > max_dim {
            img.resize(max_dim, max_dim, image::imageops::FilterType::Lanczos3)
        } else {
            img
        };
        let rgba = resized.to_rgba8();
        let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
        );
        return Some(Image::from_rgba8(buf));
    }
    Image::load_from_data(data, Some(format)).ok()
}

fn load_icon_thumbnail_from_path(path: &std::path::Path, max_dim: u32) -> Option<Image> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let key = ManagedIconCacheKey {
        path: path.to_path_buf(),
        file_len: meta.len(),
        mtime_nanos,
        max_dim,
    };
    if let Some(cached) = MANAGED_ICON_CACHE.with(|cache| {
        let mut guard = cache.borrow_mut();
        if let Some(pos) = guard.iter().position(|(k, _)| *k == key) {
            let entry = guard.remove(pos);
            let img = entry.1.clone();
            guard.push(entry);
            return Some(img);
        }
        None
    }) {
        return cached;
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = std::fs::read(path).ok()?;
    let decoded = decode_bounded_icon_bytes(&bytes, &ext, max_dim);

    MANAGED_ICON_CACHE.with(|cache| {
        let mut guard = cache.borrow_mut();
        // Drop stale versions of the same (path, max_dim) if the file was replaced on disk.
        guard.retain(|(k, _)| !(k.path == key.path && k.max_dim == key.max_dim));
        if guard.len() >= MAX_MANAGED_ICON_CACHE_ENTRIES {
            guard.remove(0);
        }
        guard.push((key, decoded.clone()));
    });

    decoded
}

fn builtin_instance_icon(key: &str) -> Option<Image> {
    let &(key, _, format, data) = BUILTIN_INSTANCE_ICONS.iter().find(|entry| entry.0 == key)?;
    BUILTIN_ICON_CACHE.with(|images| {
        images
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                decode_bounded_icon_bytes(data, format, 128).or_else(|| {
                    tracing::warn!(%key, "Could not decode the built-in instance icon");
                    None
                })
            })
            .clone()
    })
}

fn release_select_icon_transient_resources(win: &SelectIconWindow) {
    win.set_icons(ModelRc::default());
    win.set_search_query(SharedString::new());
    win.set_error_message(SharedString::new());
    clear_builtin_icon_cache();
    clear_managed_icon_thumbnails();
}
fn build_language_options() -> Vec<DropdownOption> {
    const SUPPORTED_LANGUAGES: &[(&str, &str)] =
        &[("en", "English"), ("pt-BR", "Português (Brasil)")];
    SUPPORTED_LANGUAGES
        .iter()
        .map(|(id, label)| DropdownOption {
            id: SharedString::from(*id),
            label: SharedString::from(*label),
            detail: SharedString::new(),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        })
        .collect()
}

fn language_display_label(lang_id: &str) -> &'static str {
    match lang_id {
        "pt-BR" => "Português (Brasil)",
        _ => "English",
    }
}

fn build_java_provider_options() -> Vec<DropdownOption> {
    vec![
        DropdownOption {
            id: "mojang".into(),
            label: "Mojang".into(),
            detail: "Official".into(),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        },
        DropdownOption {
            id: "adoptium".into(),
            label: "Eclipse Adoptium".into(),
            detail: "Temurin".into(),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        },
        DropdownOption {
            id: "azul".into(),
            label: "Azul Zulu".into(),
            detail: "OpenJDK".into(),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        },
        DropdownOption {
            id: "semeru".into(),
            label: "IBM Semeru".into(),
            detail: "OpenJ9".into(),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        },
    ]
}

fn build_resolution_preset_options(native: Option<(u32, u32)>) -> Vec<DropdownOption> {
    let mut opts = vec![
        DropdownOption {
            id: "854x480".into(),
            label: "854 × 480".into(),
            detail: localization::message("Default"),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        },
        DropdownOption {
            id: "1280x720".into(),
            label: "1280 × 720 — HD".into(),
            detail: "16:9".into(),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        },
        DropdownOption {
            id: "1600x900".into(),
            label: "1600 × 900 — HD+".into(),
            detail: "16:9".into(),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        },
        DropdownOption {
            id: "1920x1080".into(),
            label: "1920 × 1080 — Full HD".into(),
            detail: "16:9".into(),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        },
        DropdownOption {
            id: "2560x1440".into(),
            label: "2560 × 1440 — QHD".into(),
            detail: "16:9".into(),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        },
        DropdownOption {
            id: "3840x2160".into(),
            label: "3840 × 2160 — 4K UHD".into(),
            detail: "16:9".into(),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        },
    ];
    match native {
        Some((w, h)) => opts.push(DropdownOption {
            id: "native".into(),
            label: "Native Resolution".into(),
            detail: format!("{w}×{h}").into(),
            enabled: true,
            icon: Image::default(),
            has_icon: false,
        }),
        None => opts.push(DropdownOption {
            id: "native".into(),
            label: "Native Resolution".into(),
            detail: "Unavailable".into(),
            enabled: false,
            icon: Image::default(),
            has_icon: false,
        }),
    }
    opts.push(DropdownOption {
        id: "custom".into(),
        label: localization::message("Custom"),
        detail: String::new().into(),
        enabled: true,
        icon: Image::default(),
        has_icon: false,
    });
    opts
}

fn apply_resolution_preset(id: &str, native: Option<(u32, u32)>) -> Option<(u32, u32)> {
    match id {
        "854x480" => Some((854, 480)),
        "1280x720" => Some((1280, 720)),
        "1600x900" => Some((1600, 900)),
        "1920x1080" => Some((1920, 1080)),
        "2560x1440" => Some((2560, 1440)),
        "3840x2160" => Some((3840, 2160)),
        "native" => native,
        _ => None,
    }
}

fn resolution_preset_display(id: &str, native: Option<(u32, u32)>) -> (String, String) {
    match id {
        "854x480" => ("854x480".into(), "854 × 480".into()),
        "1280x720" => ("1280x720".into(), "1280 × 720 — HD".into()),
        "1600x900" => ("1600x900".into(), "1600 × 900 — HD+".into()),
        "1920x1080" => ("1920x1080".into(), "1920 × 1080 — Full HD".into()),
        "2560x1440" => ("2560x1440".into(), "2560 × 1440 — QHD".into()),
        "3840x2160" => ("3840x2160".into(), "3840 × 2160 — 4K UHD".into()),
        "native" => (
            "native".into(),
            native
                .map(|(w, h)| format!("Native Resolution ({w}×{h})"))
                .unwrap_or_else(|| "Native Resolution".into()),
        ),
        _ => ("custom".into(), "Custom".into()),
    }
}

fn match_resolution_preset(w: u32, h: u32, native: Option<(u32, u32)>) -> (String, String) {
    match (w, h) {
        (854, 480) => resolution_preset_display("854x480", native),
        (1280, 720) => resolution_preset_display("1280x720", native),
        (1600, 900) => resolution_preset_display("1600x900", native),
        (1920, 1080) => resolution_preset_display("1920x1080", native),
        (2560, 1440) => resolution_preset_display("2560x1440", native),
        (3840, 2160) => resolution_preset_display("3840x2160", native),
        _ if native == Some((w, h)) => resolution_preset_display("native", native),
        _ => ("custom".into(), "Custom".into()),
    }
}

fn build_memory_preset_options(
    total_mib: Option<u64>,
    avail_mib: Option<u64>,
) -> Vec<DropdownOption> {
    let presets: &[(u32, &str)] = &[
        (1024, "1 GiB — 1024 MiB"),
        (2048, "2 GiB — 2048 MiB"),
        (3072, "3 GiB — 3072 MiB"),
        (4096, "4 GiB — 4096 MiB"),
        (6144, "6 GiB — 6144 MiB"),
        (8192, "8 GiB — 8192 MiB"),
        (12288, "12 GiB — 12288 MiB"),
        (16384, "16 GiB — 16384 MiB"),
    ];
    let mut opts = Vec::new();
    for (mib, label) in presets {
        let exceeds_total = total_mib.map(|t| (*mib as u64) >= t).unwrap_or(false);
        let low_headroom = total_mib
            .map(|t| t.saturating_sub(*mib as u64) < 1024)
            .unwrap_or(false)
            || avail_mib.map(|a| (*mib as u64) > a).unwrap_or(false);
        let detail = if exceeds_total {
            "Exceeds RAM"
        } else if low_headroom {
            "Low OS headroom"
        } else {
            ""
        };
        opts.push(DropdownOption {
            id: mib.to_string().into(),
            label: (*label).into(),
            detail: localization::message(detail),
            enabled: !exceeds_total,
            icon: Image::default(),
            has_icon: false,
        });
    }
    opts.push(DropdownOption {
        id: "custom".into(),
        label: localization::message("Custom"),
        detail: String::new().into(),
        enabled: true,
        icon: Image::default(),
        has_icon: false,
    });
    opts
}

fn is_permgen_supported_for_java(manual_path: Option<&str>, runtimes: &[JavaRuntime]) -> bool {
    if let Some(p) = manual_path.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(rt) = runtimes.iter().find(|r| r.path.to_string_lossy() == p) {
            return rt.major_version <= 7;
        }
        let lower = p.to_ascii_lowercase();
        return lower.contains("jdk1.7")
            || lower.contains("jre7")
            || lower.contains("java-7")
            || lower.contains("java7")
            || lower.contains("jdk1.6")
            || lower.contains("jre6")
            || lower.contains("java-6");
    }
    runtimes
        .first()
        .map(|r| r.major_version <= 7)
        .unwrap_or(false)
}

fn match_memory_preset(max_mb: u32) -> (String, String) {
    match max_mb {
        1024 => ("1024".into(), "1 GiB — 1024 MiB".into()),
        2048 => ("2048".into(), "2 GiB — 2048 MiB".into()),
        3072 => ("3072".into(), "3 GiB — 3072 MiB".into()),
        4096 => ("4096".into(), "4 GiB — 4096 MiB".into()),
        6144 => ("6144".into(), "6 GiB — 6144 MiB".into()),
        8192 => ("8192".into(), "8 GiB — 8192 MiB".into()),
        12288 => ("12288".into(), "12 GiB — 12288 MiB".into()),
        16384 => ("16384".into(), "16 GiB — 16384 MiB".into()),
        _ => ("custom".into(), "Custom".into()),
    }
}

fn memory_warning_text(max_mb: u32, total_mib: Option<u64>, avail_mib: Option<u64>) -> String {
    if let Some(total) = total_mib {
        if max_mb as u64 >= total {
            return format!(
                "Warning: {max_mb} MiB exceeds or equals total physical RAM ({total} MiB)."
            );
        }
        if total.saturating_sub(max_mb as u64) < 1024 {
            return format!(
                "Warning: Allocating {max_mb} MiB leaves less than 1 GiB for the operating system."
            );
        }
    }
    if let Some(avail) = avail_mib
        && max_mb as u64 > avail
    {
        return format!("Note: {max_mb} MiB exceeds currently available RAM ({avail} MiB).");
    }
    String::new()
}

fn populate_select_icon_window(win: &SelectIconWindow, svc: &Services, instance_id: &str) -> bool {
    let inst_info = svc.state.lock().ok().and_then(|g| {
        g.instances
            .iter()
            .find(|i| i.id == instance_id)
            .map(|i| (i.name.clone(), i.icon_key.clone().unwrap_or_default()))
    });
    let Some((inst_name, current_key)) = inst_info else {
        return false;
    };
    populate_select_icon_window_for_key(win, svc, instance_id, &inst_name, &current_key);
    true
}

fn populate_select_icon_window_for_key(
    win: &SelectIconWindow,
    svc: &Services,
    instance_id: &str,
    inst_name: &str,
    current_key: &str,
) {
    let query = win.get_search_query().to_string().to_lowercase();
    let mut items = Vec::new();
    if query.is_empty() || "default".contains(&query) || "cube".contains(&query) {
        items.push(SelectableIconItem {
            key: SharedString::new(),
            label: SharedString::from("Default"),
            preview: Image::default(),
            is_default: true,
            is_managed: false,
        });
    }

    for &(key, label, ..) in BUILTIN_INSTANCE_ICONS {
        if !query.is_empty() && !label.to_lowercase().contains(&query) {
            continue;
        }
        if let Some(preview) = builtin_instance_icon(key) {
            items.push(SelectableIconItem {
                key: key.into(),
                label: label.into(),
                preview,
                is_default: false,
                is_managed: false,
            });
        }
    }

    for (fname, display_name, path) in svc.instance_manager.list_managed_icons_with_names() {
        if !query.is_empty()
            && !display_name.to_lowercase().contains(&query)
            && !fname.to_lowercase().contains(&query)
        {
            continue;
        }
        if let Some(img) = load_icon_thumbnail_from_path(&path, 96) {
            items.push(SelectableIconItem {
                key: SharedString::from(&fname),
                label: SharedString::from(&display_name),
                preview: img,
                is_default: false,
                is_managed: true,
            });
        }
    }

    win.set_instance_id(SharedString::from(instance_id));
    win.set_instance_name(SharedString::from(inst_name));
    win.set_selected_key(SharedString::from(current_key));
    win.set_icons(ModelRc::from(Rc::new(VecModel::from(items))));
    win.set_error_message(SharedString::new());
}

fn refresh_icon_selector(win: &SelectIconWindow, svc: &Services) {
    populate_select_icon_window_for_key(
        win,
        svc,
        &win.get_instance_id(),
        &win.get_instance_name(),
        &win.get_selected_key(),
    );
}

fn modloader_kind_from_add_idx(idx: i32) -> Option<ModloaderKind> {
    match idx {
        1 => Some(ModloaderKind::Fabric),
        2 => Some(ModloaderKind::Forge),
        3 => Some(ModloaderKind::NeoForge),
        4 => Some(ModloaderKind::Quilt),
        5 => Some(ModloaderKind::LiteLoader),
        _ => None,
    }
}

fn trigger_add_loader_fetch(
    add_weak: &Weak<AddInstanceWindow>,
    svc: &Services,
    kind: ModloaderKind,
    mc_version: String,
) {
    // Verifica cache em memória antes de consultar a rede
    let cached = svc
        .state
        .lock()
        .ok()
        .and_then(|g| g.add_loader_cache.get(&(kind, mc_version.clone())).cloned());
    if let Some(list) = cached {
        if let Some(w) = add_weak.upgrade() {
            apply_add_loader_versions(&w, kind, &mc_version, &list);
        }
        return;
    }

    if let Some(w) = add_weak.upgrade() {
        w.set_loader_loading(true);
        w.set_selected_loader_version(SharedString::new());
        w.set_loader_status_text(localization::template(
            "Loading {0} versions for {1}...",
            &[&kind.short_name(), &mc_version],
        ));
        w.set_loader_versions(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));
    }

    let add_weak = add_weak.clone();
    let svc = svc.clone();
    let rt = svc.rt.clone();
    rt.spawn(async move {
        let res = fetch_loader_versions(&svc.http_client, kind, &mc_version).await;
        match res {
            Ok(list) => {
                if let Ok(mut g) = svc.state.lock() {
                    g.add_loader_cache
                        .insert((kind, mc_version.clone()), list.clone());
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = add_weak.upgrade()
                        && modloader_kind_from_add_idx(w.get_selected_modloader()) == Some(kind)
                        && w.get_selected_version_id().as_str() == mc_version
                    {
                        apply_add_loader_versions(&w, kind, &mc_version, &list);
                    }
                });
            }
            Err(err) => {
                let msg = format!("Failed to load {} versions: {err}", kind.short_name());
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = add_weak.upgrade() {
                        w.set_loader_loading(false);
                        w.set_selected_loader_version(SharedString::new());
                        w.set_loader_status_text(localization::message(&msg));
                    }
                });
            }
        }
    });
}

fn apply_add_loader_versions(
    win: &AddInstanceWindow,
    kind: ModloaderKind,
    mc_version: &str,
    list: &[AvailableLoaderVersion],
) {
    win.set_loader_loading(false);
    if list.is_empty() {
        win.set_loader_versions(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));
        win.set_selected_loader_version(SharedString::new());
        win.set_loader_status_text(SharedString::from(format!(
            "{} is not available for Minecraft {mc_version}.",
            kind.short_name()
        )));
        return;
    }

    let query = win.get_loader_search_query().to_string().to_lowercase();
    let items: Vec<AddLoaderVersionItem> = list
        .iter()
        .filter(|v| query.is_empty() || v.version.to_lowercase().contains(&query))
        .map(|v| {
            let tag = if v.recommended {
                "Recommended"
            } else if v.stable {
                "Stable"
            } else {
                "Experimental"
            };
            AddLoaderVersionItem {
                version: SharedString::from(&v.version),
                status_label: SharedString::from(tag),
                recommended: v.recommended,
                stable: v.stable,
            }
        })
        .collect();

    let current = win.get_selected_loader_version().to_string();
    let next_ver = if items.iter().any(|i| i.version.as_str() == current) {
        current
    } else {
        items
            .iter()
            .find(|i| i.recommended)
            .or_else(|| items.first())
            .map(|i| i.version.to_string())
            .unwrap_or_default()
    };

    win.set_loader_versions(ModelRc::from(Rc::new(VecModel::from(items))));
    win.set_selected_loader_version(SharedString::from(&next_ver));
    win.set_loader_status_text(SharedString::new());
}

fn wire_select_icon_callbacks(
    main_window: &MainWindow,
    add: &AddInstanceSlot,
    si_window: &Rc<SelectIconWindow>,
    svc: &Services,
) {
    {
        let si_weak = si_window.as_weak();
        let svc = svc.clone();
        si_window.on_search_changed(move |_| {
            if let Some(w) = si_weak.upgrade() {
                refresh_icon_selector(&w, &svc);
            }
        });
    }
    {
        let main_weak = main_window.as_weak();
        let si_weak = si_window.as_weak();
        let svc = svc.clone();
        si_window.on_import_icon_clicked(move || {
            let Some(w) = si_weak.upgrade() else { return };
            let inst_id = w.get_instance_id().to_string();
            let main_weak = main_weak.clone();
            let si_weak = si_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let picked = tokio::task::spawn_blocking(pick_icon_file).await;
                match picked {
                    Ok(Ok(Some(path))) => {
                        if inst_id.is_empty() {
                            let imported = svc.instance_manager.import_managed_icon(&path).await;
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(sw) = si_weak.upgrade().filter(|sw| {
                                    sw.window().is_visible() && sw.get_instance_id().is_empty()
                                }) {
                                    match imported {
                                        Ok(key) => {
                                            sw.set_search_query(SharedString::new());
                                            sw.set_selected_key(key.into());
                                            refresh_icon_selector(&sw, &svc);
                                        }
                                        Err(err) => sw.set_error_message(localization::message(
                                            &err.to_string(),
                                        )),
                                    }
                                }
                            });
                            return;
                        }
                        match svc
                            .instance_manager
                            .import_instance_icon(&inst_id, &path)
                            .await
                        {
                            Ok(updated) => {
                                if let Ok(mut g) = svc.state.lock()
                                    && let Some(item) =
                                        g.instances.iter_mut().find(|i| i.id == inst_id)
                                {
                                    *item = updated;
                                }
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(sw) = si_weak.upgrade() {
                                        populate_select_icon_window(&sw, &svc, &inst_id);
                                    }
                                    if let Some(main) = main_weak.upgrade() {
                                        refresh_main_ui(&main, &svc.state, Some(&inst_id));
                                    }
                                });
                            }
                            Err(err) => {
                                let msg = err.to_string();
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(sw) = si_weak.upgrade() {
                                        sw.set_error_message(localization::message(&msg));
                                    }
                                });
                            }
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(err)) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(sw) = si_weak.upgrade() {
                                sw.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                    Err(_) => {}
                }
            });
        });
    }
    {
        let svc = svc.clone();
        si_window.on_open_icons_folder_clicked(move || {
            let dir = svc.paths.icons_dir();
            svc.rt.spawn_blocking(move || {
                let _ = std::fs::create_dir_all(&dir);
                let _ = open_in_file_manager(&dir);
            });
        });
    }
    {
        let main_weak = main_window.as_weak();
        let si_weak = si_window.as_weak();
        let svc = svc.clone();
        si_window.on_reset_default_clicked(move || {
            if let Some(w) = si_weak.upgrade() {
                let id = w.get_instance_id().to_string();
                if id.is_empty() {
                    w.invoke_apply_clicked(SharedString::new());
                    return;
                }
                let main_weak = main_weak.clone();
                let si_weak = si_weak.clone();
                let svc = svc.clone();
                svc.rt.spawn(async move {
                    if let Ok(updated) = svc.instance_manager.set_instance_icon_key(&id, None).await
                    {
                        if let Ok(mut g) = svc.state.lock()
                            && let Some(item) = g.instances.iter_mut().find(|i| i.id == id)
                        {
                            *item = updated;
                        }
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(sw) = si_weak.upgrade() {
                                window_sizes::hide(sw.window());
                                release_select_icon_transient_resources(&sw);
                            }
                            if let Some(main) = main_weak.upgrade() {
                                refresh_main_ui(&main, &svc.state, Some(&id));
                            }
                        });
                    }
                });
            }
        });
    }
    {
        let main_weak = main_window.as_weak();
        let add = Rc::downgrade(add);
        let si_weak = si_window.as_weak();
        let svc = svc.clone();
        si_window.on_apply_clicked(move |key| {
            let Some(w) = si_weak.upgrade() else { return };
            let (for_add, group_id) = svc
                .state
                .lock()
                .map(|g| (g.select_icon_for_add, g.select_icon_group_id.clone()))
                .unwrap_or((false, None));
            if for_add {
                if let Some(slot) = add.upgrade()
                    && let Some(session) = slot.borrow().as_ref()
                {
                    let aw = &session.0;
                    let k = key.to_string();
                    let (img, has) = load_instance_icon_image(
                        if k.is_empty() { None } else { Some(k.as_str()) },
                        Some(&svc.paths.icons_dir()),
                    );
                    aw.set_selected_icon_key(SharedString::from(k));
                    aw.set_selected_icon_preview(img);
                    aw.set_has_selected_icon(has);
                }
                window_sizes::hide(w.window());
                release_select_icon_transient_resources(&w);
                return;
            }

            if let Some(gid) = group_id {
                let icon_key = if key.is_empty() {
                    None
                } else {
                    Some(key.to_string())
                };
                let main_weak = main_weak.clone();
                let si_weak = si_weak.clone();
                let svc = svc.clone();
                svc.rt.spawn(async move {
                    if let Ok(updated) = svc.group_manager.set_icon_key(&gid, icon_key).await {
                        if let Ok(mut g) = svc.state.lock() {
                            if let Some(grp) = g.groups.iter_mut().find(|grp| grp.id == gid) {
                                *grp = updated;
                            }
                            g.select_icon_group_id = None;
                        }
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(sw) = si_weak.upgrade() {
                                window_sizes::hide(sw.window());
                                release_select_icon_transient_resources(&sw);
                            }
                            if let Some(main) = main_weak.upgrade() {
                                refresh_main_ui(&main, &svc.state, None);
                            }
                        });
                    }
                });
                return;
            }

            let id = w.get_instance_id().to_string();
            let icon_key = if key.is_empty() {
                None
            } else {
                Some(key.to_string())
            };
            let main_weak = main_weak.clone();
            let si_weak = si_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                if let Ok(updated) = svc
                    .instance_manager
                    .set_instance_icon_key(&id, icon_key)
                    .await
                {
                    if let Ok(mut g) = svc.state.lock()
                        && let Some(item) = g.instances.iter_mut().find(|i| i.id == id)
                    {
                        *item = updated;
                    }
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(sw) = si_weak.upgrade() {
                            window_sizes::hide(sw.window());
                            release_select_icon_transient_resources(&sw);
                        }
                        if let Some(main) = main_weak.upgrade() {
                            refresh_main_ui(&main, &svc.state, Some(&id));
                        }
                    });
                }
            });
        });
    }
    // Request Delete Icon (verifica uso por instâncias e abre diálogo de confirmação)
    {
        let si_weak = si_window.as_weak();
        let svc = svc.clone();
        si_window.on_request_delete_icon(move |key, label| {
            let k = key.to_string();
            if k.is_empty() {
                return;
            }
            let display = svc
                .instance_manager
                .list_managed_icons_with_names()
                .into_iter()
                .find(|(fk, _, _)| fk == &k)
                .map(|(_, d, _)| d)
                .unwrap_or_else(|| label.to_string());
            let usage = svc
                .state
                .lock()
                .map(|g| {
                    g.instances
                        .iter()
                        .filter(|i| i.icon_key.as_deref() == Some(k.as_str()))
                        .count()
                })
                .unwrap_or(0);
            if let Some(w) = si_weak.upgrade() {
                w.invoke_request_delete_icon_dialog(k.into(), display.into(), usage as i32);
            }
        });
    }

    // Confirm Delete Icon (substitui por padrão em todas as instâncias e remove arquivo gerenciado)
    {
        let main_weak = main_window.as_weak();
        let si_weak = si_window.as_weak();
        let add = Rc::downgrade(add);
        let svc = svc.clone();
        si_window.on_confirm_delete_icon(move |key| {
            let k = key.to_string();
            let Some(w) = si_weak.upgrade() else { return };
            let inst_id = w.get_instance_id().to_string();
            let main_weak = main_weak.clone();
            let si_weak = si_weak.clone();
            let add_weak = add
                .upgrade()
                .and_then(|slot| slot.borrow().as_ref().map(|session| session.0.as_weak()));
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                match svc.instance_manager.delete_managed_icon(&k).await {
                    Ok(_) => {
                        if let Ok(mut g) = svc.state.lock() {
                            for instance in &mut g.instances {
                                if instance.icon_key.as_deref() == Some(k.as_str()) {
                                    instance.icon_key = None;
                                }
                            }
                        }
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(add) = add_weak.and_then(|weak| weak.upgrade())
                                && add.get_selected_icon_key().as_str() == k
                            {
                                add.set_selected_icon_key("".into());
                                add.set_has_selected_icon(false);
                            }
                            if let Some(sw) = si_weak.upgrade() {
                                if sw.get_selected_key().as_str() == k {
                                    sw.set_selected_key(SharedString::new());
                                }
                                refresh_icon_selector(&sw, &svc);
                            }
                            if let Some(main) = main_weak.upgrade() {
                                refresh_main_ui(
                                    &main,
                                    &svc.state,
                                    (!inst_id.is_empty()).then_some(inst_id.as_str()),
                                );
                            }
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(sw) = si_weak.upgrade() {
                                sw.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }

    // Rename Icon (mantém identificador interno estável, atualiza nome legível)
    {
        let si_weak = si_window.as_weak();
        let svc = svc.clone();
        si_window.on_rename_icon_confirmed(move |key, new_name| {
            let weak = si_weak.clone();
            let services = svc.clone();
            svc.rt.spawn_blocking(move || {
                let result = services
                    .instance_manager
                    .rename_managed_icon(&key, &new_name);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(win) = weak.upgrade() else { return };
                    match result {
                        Ok(()) => refresh_icon_selector(&win, &services),
                        Err(err) => win.set_error_message(localization::message(&err.to_string())),
                    }
                });
            });
        });
    }

    {
        let si_weak = si_window.as_weak();
        si_window.on_cancel_clicked(move || {
            if let Some(w) = si_weak.upgrade() {
                window_sizes::hide(w.window());
                release_select_icon_transient_resources(&w);
            }
        });
    }
    {
        let si_weak = si_window.as_weak();
        si_window.window().on_close_requested(move || {
            if let Some(w) = si_weak.upgrade() {
                window_sizes::hide(w.window());
                release_select_icon_transient_resources(&w);
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
}

fn find_instance_by_id(svc: &Services, id: &str) -> Option<(InstanceMetadata, bool)> {
    svc.state.lock().ok().and_then(|g| {
        let inst = g.instances.iter().find(|i| i.id == id)?.clone();
        let running = g.running_instances.contains(id);
        Some((inst, running))
    })
}

fn decode_base64_bytes(input: &str) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(input.len() * 3 / 4);
    let mut val: u32 = 0;
    let mut bits: i32 = -8;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let d = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        val = (val << 6) | (d as u32);
        bits += 6;
        if bits >= 0 {
            buf.push(((val >> bits) & 0xFF) as u8);
            bits -= 8;
        }
    }
    Some(buf)
}

fn load_pack_icon(
    cache_dir: &std::path::Path,
    rec: Option<&crab_launcher::core::mods::platform::InstalledModRecord>,
    icon_png: Option<&[u8]>,
) -> Option<image::RgbaImage> {
    if let Some(r) = rec {
        let icon_file = cache_dir.join("mod-icons").join(format!(
            "{}-{}.png",
            r.provider.label().to_lowercase(),
            r.project_id
        ));
        if let Ok(image) = image::open(&icon_file) {
            return Some(image.into_rgba8());
        }
    }
    icon_png
        .and_then(|bytes| image::load_from_memory(bytes).ok())
        .map(|image| image.into_rgba8())
}

struct ScannedPacks {
    index: ModIndex,
    entries: Vec<(LocalPackInfo, Option<EditIconPixels>)>,
}

impl ScannedPacks {
    fn load(dir: &std::path::Path, cache_dir: &std::path::Path) -> Self {
        let index = ModIndex::load(dir);
        let entries = list_packs(dir)
            .into_iter()
            .map(|mut pack| {
                let icon = load_pack_icon(
                    cache_dir,
                    index.find_by_file(&pack.file_name),
                    pack.icon_png.take().as_deref(),
                );
                (pack, icon.map(rgba_pixels))
            })
            .collect();
        Self { index, entries }
    }
}

struct EditResources {
    textures: ScannedPacks,
    shaders: ScannedPacks,
    has_shader_mod: bool,
    worlds: Vec<(LocalWorldInfo, String, Option<EditIconPixels>)>,
    servers: Vec<(MinecraftServerEntry, Option<EditIconPixels>)>,
}

thread_local! {
    static EDIT_RESOURCE_CACHE: std::cell::RefCell<Option<(String, EditResources)>> =
        const { std::cell::RefCell::new(None) };
}

fn refresh_edit_resources_ui(win: &EditInstanceWindow, svc: &Services, inst: &InstanceMetadata) {
    if win.get_instance_id() != inst.id.as_str() {
        return;
    }
    let request = win.get_resources_request().wrapping_add(1);
    win.set_resources_request(request);
    win.set_texture_packs_loading(true);
    win.set_texture_packs_error(SharedString::new());
    win.set_shader_packs_loading(true);
    win.set_shader_packs_error(SharedString::new());
    let weak = win.as_weak();
    let id = inst.id.clone();
    let version = inst.minecraft_version.clone();
    let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
    let cache_dir = svc.paths.cache_dir.clone();
    svc.rt.spawn_blocking(move || {
        let _scan = crate::startup_diagnostics::stage("bg.edit_instance_resources").entered();
        let textures = ScannedPacks::load(&texture_packs_dir(&mc_dir, &version), &cache_dir);
        let shaders = ScannedPacks::load(&shader_packs_dir(&mc_dir), &cache_dir);
        let worlds = list_worlds(&mc_dir)
            .into_iter()
            .map(|mut world| {
                let icon = world
                    .icon_png
                    .take()
                    .and_then(|bytes| image::load_from_memory(&bytes).ok())
                    .map(|image| image.into_rgba8());
                let date = if world.last_played_ms > 0 {
                    chrono::DateTime::from_timestamp_millis(world.last_played_ms)
                        .map(|date| date.with_timezone(&chrono::Local))
                } else {
                    std::fs::metadata(world.path.join("level.dat"))
                        .and_then(|m| m.modified())
                        .ok()
                        .map(chrono::DateTime::from)
                };
                let last_modified = date
                    .map(|date| date.format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_default();
                (world, last_modified, icon.map(rgba_pixels))
            })
            .collect();
        let servers = load_servers(&mc_dir)
            .unwrap_or_default()
            .into_iter()
            .map(|server| {
                let icon = server
                    .icon_base64
                    .as_deref()
                    .and_then(decode_base64_bytes)
                    .and_then(|bytes| image::load_from_memory(&bytes).ok())
                    .map(|image| image.into_rgba8());
                (server, icon.map(rgba_pixels))
            })
            .collect();
        let resources = EditResources {
            textures,
            shaders,
            has_shader_mod: has_known_shader_mod(&mc_dir),
            worlds,
            servers,
        };
        let _ = weak.upgrade_in_event_loop(move |win| {
            if win.get_instance_id() == id && win.get_resources_request() == request {
                apply_edit_resources(&win, &version, &resources);
                win.set_texture_packs_loading(false);
                win.set_shader_packs_loading(false);
                EDIT_RESOURCE_CACHE.with(|cache| {
                    *cache.borrow_mut() = Some((version, resources));
                });
            }
        });
    });
}

fn apply_edit_resources(win: &EditInstanceWindow, version: &str, resources: &EditResources) {
    let _apply = crate::startup_diagnostics::stage("ui.edit_instance_resources").entered();
    // Texture Packs / Resource Packs
    let tp_q = win.get_texture_pack_search().to_string().to_lowercase();
    let ScannedPacks {
        index: tp_index,
        entries: textures,
    } = &resources.textures;
    let tp_items: Vec<PackItem> = textures
        .iter()
        .filter(|(p, _)| {
            let rec = tp_index.find_by_file(&p.file_name);
            let name = rec
                .map(|r| r.title.as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or(p.display_name.as_str());
            tp_q.is_empty()
                || name.to_lowercase().contains(&tp_q)
                || p.file_name.to_lowercase().contains(&tp_q)
        })
        .map(|(p, image)| {
            let rec = tp_index.find_by_file(&p.file_name);
            let display_name = rec
                .map(|r| r.title.as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or(p.display_name.as_str())
                .to_string();
            let version_or_format = match (
                rec.map(|r| r.version_number.as_str())
                    .filter(|v| !v.is_empty()),
                p.pack_format_display.as_str(),
            ) {
                (Some(v), "") => v.to_string(),
                (Some(v), fmt) => format!("{v} ({fmt})"),
                (None, fmt) if !fmt.is_empty() => fmt.to_string(),
                _ => "—".to_string(),
            };
            let provider = rec.map(|r| r.provider.label()).unwrap_or("Local");
            let homepage_url = rec.map(|r| r.homepage_url.as_str()).unwrap_or("");
            let author = rec.map(|r| r.author.as_str()).unwrap_or("");
            let description = if !p.description.is_empty() {
                p.description.as_str()
            } else {
                rec.map(|r| r.description.as_str()).unwrap_or("")
            };
            let has_icon = image.is_some();
            let icon = image.clone().map(Image::from_rgba8).unwrap_or_default();
            let (incompatible, incompatibility_reason) = match check_resource_pack_compatibility(
                p.pack_format,
                p.supported_formats,
                version,
            ) {
                PackCompatibility::Incompatible { reason } => (true, reason),
                PackCompatibility::Compatible | PackCompatibility::Unknown => {
                    (false, String::new())
                }
            };
            PackItem {
                file_name: SharedString::from(&p.file_name),
                display_name: SharedString::from(display_name),
                version_or_format: SharedString::from(version_or_format),
                last_modified: SharedString::from(&p.last_modified),
                provider: SharedString::from(provider),
                homepage_url: SharedString::from(homepage_url),
                author: SharedString::from(author),
                description: SharedString::from(description),
                size_display: SharedString::from(format_bytes(p.size_bytes)),
                icon,
                has_icon,
                enabled: p.enabled,
                selected: false,
                incompatible,
                incompatibility_reason: SharedString::from(incompatibility_reason),
            }
        })
        .collect();
    win.set_texture_packs(ModelRc::from(Rc::new(VecModel::from(tp_items))));

    // Shader Packs
    let sp_q = win.get_shader_pack_search().to_string().to_lowercase();
    let ScannedPacks {
        index: sp_index,
        entries: shaders,
    } = &resources.shaders;
    let sp_items: Vec<PackItem> = shaders
        .iter()
        .filter(|(p, _)| {
            let rec = sp_index.find_by_file(&p.file_name);
            let name = rec
                .map(|r| r.title.as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or(p.display_name.as_str());
            sp_q.is_empty()
                || name.to_lowercase().contains(&sp_q)
                || p.file_name.to_lowercase().contains(&sp_q)
        })
        .map(|(p, image)| {
            let base_file = p
                .file_name
                .strip_suffix(".disabled")
                .unwrap_or(&p.file_name);
            let rec = sp_index
                .find_by_file(&p.file_name)
                .or_else(|| sp_index.find_by_file(base_file));
            let display_name = rec
                .map(|r| r.title.as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or(p.display_name.as_str())
                .to_string();
            let version_or_format = rec
                .map(|r| r.version_number.as_str())
                .filter(|v| !v.is_empty())
                .unwrap_or("—");
            let provider = rec.map(|r| r.provider.label()).unwrap_or("Local");
            let homepage_url = rec.map(|r| r.homepage_url.as_str()).unwrap_or("");
            let author = rec.map(|r| r.author.as_str()).unwrap_or("");
            let description = rec
                .map(|r| r.description.as_str())
                .filter(|d| !d.is_empty())
                .unwrap_or(p.description.as_str());
            let has_icon = image.is_some();
            let icon = image.clone().map(Image::from_rgba8).unwrap_or_default();
            PackItem {
                file_name: SharedString::from(&p.file_name),
                display_name: SharedString::from(display_name),
                version_or_format: SharedString::from(version_or_format),
                last_modified: SharedString::from(&p.last_modified),
                provider: SharedString::from(provider),
                homepage_url: SharedString::from(homepage_url),
                author: SharedString::from(author),
                description: SharedString::from(description),
                size_display: SharedString::from(format_bytes(p.size_bytes)),
                icon,
                has_icon,
                enabled: p.enabled,
                selected: false,
                incompatible: false,
                incompatibility_reason: SharedString::new(),
            }
        })
        .collect();
    win.set_has_shader_mod(resources.has_shader_mod);
    win.set_shader_packs(ModelRc::from(Rc::new(VecModel::from(sp_items))));

    // Worlds (com ícone real icon.png e última modificação)
    let w_q = win.get_world_search().to_string().to_lowercase();
    let w_items: Vec<WorldItem> = resources
        .worlds
        .iter()
        .filter(|(w, _, _)| w_q.is_empty() || w.display_name.to_lowercase().contains(&w_q))
        .map(|(w, last_modified, image)| {
            let has_icon = image.is_some();
            let icon = image.clone().map(Image::from_rgba8).unwrap_or_default();
            WorldItem {
                folder_name: SharedString::from(&w.folder_name),
                display_name: SharedString::from(&w.display_name),
                mc_version: SharedString::from(&w.mc_version),
                game_mode: SharedString::from(&w.game_mode),
                last_modified: SharedString::from(last_modified),
                size_display: SharedString::from(format_bytes(w.size_bytes)),
                icon,
                has_icon,
            }
        })
        .collect();
    win.set_worlds(ModelRc::from(Rc::new(VecModel::from(w_items))));

    // Servers (servers.dat NBT com ícone real decodificado de base64)
    let srv_items: Vec<ServerItem> = resources
        .servers
        .iter()
        .enumerate()
        .map(|(idx, (s, image))| {
            let has_icon = image.is_some();
            let icon = image.clone().map(Image::from_rgba8).unwrap_or_default();
            ServerItem {
                index: idx as i32,
                name: SharedString::from(&s.name),
                ip: SharedString::from(&s.ip),
                icon,
                has_icon,
                ping_status: "pending".into(),
                player_count_text: SharedString::new(),
            }
        })
        .collect();
    win.set_servers(ModelRc::from(Rc::new(VecModel::from(srv_items))));
}

fn pick_zip_dialog(title: &str, save_mode: bool) -> Option<PathBuf> {
    let localized = localization::message(title);
    if save_mode {
        crab_launcher::platform::pick_save_file(
            localized.as_str(),
            "ZIP archives (*.zip)",
            &["zip"],
            None,
        )
        .ok()
        .flatten()
    } else {
        crab_launcher::platform::pick_open_file(
            localized.as_str(),
            "ZIP archives (*.zip)",
            &["zip"],
        )
        .ok()
        .flatten()
    }
}

fn wire_edit_resources_callbacks(edit_window: &Rc<EditInstanceWindow>, svc: &Services) {
    let weak = edit_window.as_weak();
    edit_window.on_filter_local_mods(move || {
        let Some(win) = weak.upgrade() else { return };
        EDIT_MOD_CACHE.with(|cache| {
            if let Some(snapshot) = cache.borrow().as_ref() {
                apply_edit_mods(&win, snapshot);
            }
        });
    });

    let weak = edit_window.as_weak();
    edit_window.on_filter_local_resources(move || {
        let Some(win) = weak.upgrade() else { return };
        EDIT_RESOURCE_CACHE.with(|cache| {
            if let Some((version, resources)) = cache.borrow().as_ref() {
                apply_edit_resources(&win, version, resources);
            }
        });
    });

    // Refresh helpers
    let server_ping_gen = Arc::new(std::sync::atomic::AtomicU64::new(0));
    for kind in 0..4 {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        let ping_gen = Arc::clone(&server_ping_gen);
        let handler = move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                refresh_edit_resources_ui(&w, &svc, &inst);
                if kind == 3 {
                    let r#gen = ping_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    let ew_ping = ew.clone();
                    let ping_gen_async = Arc::clone(&ping_gen);
                    let rt_ping = svc.rt.clone();
                    // Aguarda o scan local de servers.dat popular o modelo e então consulta cada servidor assincronamente
                    let game_dir = svc.paths.instance_game_dir(&inst.dir_name);
                    rt_ping.spawn(async move {
                        let servers = tokio::task::spawn_blocking(move || {
                            load_servers(&game_dir).unwrap_or_default()
                        })
                        .await
                        .unwrap_or_default();
                        for (idx, srv) in servers.into_iter().enumerate() {
                            let ip = srv.ip.clone();
                            let ew_item = ew_ping.clone();
                            let gen_ref = Arc::clone(&ping_gen_async);
                            tokio::spawn(async move {
                                let status = crab_launcher::core::resources::server_ping::ping_server(
                                    &ip,
                                    false,
                                )
                                .await;
                                if gen_ref.load(std::sync::atomic::Ordering::SeqCst) != r#gen {
                                    return;
                                }
                                let _ = slint::invoke_from_event_loop(move || {
                                    if gen_ref.load(std::sync::atomic::Ordering::SeqCst) != r#gen {
                                        return;
                                    }
                                    let Some(win) = ew_item.upgrade() else { return };
                                    if win.get_active_page() != 5 {
                                        return;
                                    }
                                    let model = win.get_servers();
                                    if let Some(mut item) = model.row_data(idx)
                                        && item.ip.as_str() == ip.as_str() {
                                            match status {
                                                crab_launcher::core::resources::server_ping::ServerPingStatus::Online { online, max, favicon_png } => {
                                                    item.ping_status = "online".into();
                                                    item.player_count_text = SharedString::from(format!("{online}/{max}"));
                                                    if let Some(png_bytes) = favicon_png
                                                        && let Ok(dyn_img) = image::load_from_memory(&png_bytes) {
                                                            let rgba = dyn_img.to_rgba8();
                                                            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                                                                rgba.as_raw(),
                                                                rgba.width(),
                                                                rgba.height(),
                                                            );
                                                            item.icon = Image::from_rgba8(buf);
                                                            item.has_icon = true;
                                                        }
                                                }
                                                crab_launcher::core::resources::server_ping::ServerPingStatus::Unavailable => {
                                                    item.ping_status = "unavailable".into();
                                                    item.player_count_text = SharedString::new();
                                                }
                                            }
                                            model.set_row_data(idx, item);
                                        }
                                });
                            });
                        }
                    });
                }
            }
        };
        match kind {
            0 => edit_window.on_refresh_texture_packs_clicked(handler),
            1 => edit_window.on_refresh_shader_packs_clicked(handler),
            2 => edit_window.on_refresh_worlds_clicked(handler),
            _ => edit_window.on_refresh_servers_clicked(handler),
        }
    }

    // Texture Packs & Shader Packs: Enable/Disable individual e em lote (multi-seleção)
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_toggle_pack_clicked(move |kind, file_name| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, is_running)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let game_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let dir = if kind.as_str() == "resourcepacks" {
                texture_packs_dir(&game_dir, &inst.minecraft_version)
            } else {
                shader_packs_dir(&game_dir)
            };
            let fname = file_name.to_string();
            let enable = fname.ends_with(".disabled");
            let path = dir.join(&fname);
            match crab_launcher::core::resources::packs::toggle_pack_enabled(
                &path, &dir, enable, is_running,
            ) {
                Ok(new_path) => {
                    w.set_error_message(SharedString::new());
                    let new_fname = new_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&fname)
                        .to_string();
                    let is_rp = kind.as_str() == "resourcepacks";
                    let model = if is_rp {
                        w.get_texture_packs()
                    } else {
                        w.get_shader_packs()
                    };
                    for idx in 0..model.row_count() {
                        if let Some(mut item) = model.row_data(idx)
                            && item.file_name.as_str() == fname
                        {
                            item.file_name = SharedString::from(&new_fname);
                            item.enabled = enable;
                            model.set_row_data(idx, item);
                            break;
                        }
                    }
                    if is_rp && w.get_selected_texture_pack().as_str() == fname {
                        w.set_selected_texture_pack(SharedString::from(&new_fname));
                    } else if !is_rp && w.get_selected_shader_pack().as_str() == fname {
                        w.set_selected_shader_pack(SharedString::from(&new_fname));
                    }
                    EDIT_RESOURCE_CACHE.with(|cache| {
                        if let Some((_, resources)) = cache.borrow_mut().as_mut() {
                            let entries = if is_rp {
                                &mut resources.textures.entries
                            } else {
                                &mut resources.shaders.entries
                            };
                            for (p, _) in entries {
                                if p.file_name == fname {
                                    p.file_name = new_fname.clone();
                                    p.path = new_path.clone();
                                    p.enabled = enable;
                                    break;
                                }
                            }
                        }
                    });
                }
                Err(err) => w.set_error_message(SharedString::from(err.to_string())),
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_content_set_enabled_selected(move |kind, enable| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, is_running)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let game_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let dir = if kind.as_str() == "resourcepacks" {
                texture_packs_dir(&game_dir, &inst.minecraft_version)
            } else {
                shader_packs_dir(&game_dir)
            };
            let model = if kind.as_str() == "resourcepacks" {
                w.get_texture_packs()
            } else {
                w.get_shader_packs()
            };
            let mut targets: Vec<String> = (0..model.row_count())
                .filter_map(|i| model.row_data(i))
                .filter(|item| item.selected)
                .map(|item| item.file_name.to_string())
                .collect();
            if targets.is_empty() {
                let fallback = if kind.as_str() == "resourcepacks" {
                    w.get_selected_texture_pack().to_string()
                } else {
                    w.get_selected_shader_pack().to_string()
                };
                if !fallback.is_empty() {
                    targets.push(fallback);
                }
            }
            let is_rp = kind.as_str() == "resourcepacks";
            let mut updated_pairs: Vec<(String, String, PathBuf)> = Vec::new();
            for fname in targets {
                let path = dir.join(&fname);
                match crab_launcher::core::resources::packs::toggle_pack_enabled(
                    &path, &dir, enable, is_running,
                ) {
                    Ok(new_path) => {
                        let new_fname = new_path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or(&fname)
                            .to_string();
                        updated_pairs.push((fname, new_fname, new_path));
                    }
                    Err(err) => {
                        w.set_error_message(SharedString::from(err.to_string()));
                        break;
                    }
                }
            }
            for (old_fname, new_fname, new_path) in updated_pairs {
                for idx in 0..model.row_count() {
                    if let Some(mut item) = model.row_data(idx)
                        && item.file_name.as_str() == old_fname
                    {
                        item.file_name = SharedString::from(&new_fname);
                        item.enabled = enable;
                        model.set_row_data(idx, item);
                        break;
                    }
                }
                if is_rp && w.get_selected_texture_pack().as_str() == old_fname {
                    w.set_selected_texture_pack(SharedString::from(&new_fname));
                } else if !is_rp && w.get_selected_shader_pack().as_str() == old_fname {
                    w.set_selected_shader_pack(SharedString::from(&new_fname));
                }
                EDIT_RESOURCE_CACHE.with(|cache| {
                    if let Some((_, resources)) = cache.borrow_mut().as_mut() {
                        let entries = if is_rp {
                            &mut resources.textures.entries
                        } else {
                            &mut resources.shaders.entries
                        };
                        for (p, _) in entries {
                            if p.file_name == old_fname {
                                p.file_name = new_fname.clone();
                                p.path = new_path.clone();
                                p.enabled = enable;
                                break;
                            }
                        }
                    }
                });
            }
        });
    }

    // Texture Packs: Import / Remove / Open Folder
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_import_texture_pack_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let dest = texture_packs_dir(
                &svc.paths.instance_game_dir(&inst.dir_name),
                &inst.minecraft_version,
            );
            let ew = ew.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let Some(src) = pick_zip_dialog("Import Texture Pack", false) else {
                        return Ok(false);
                    };
                    import_pack(&src, &dest).map(|_| true)
                })
                .await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = ew.upgrade() {
                        match res {
                            Ok(Ok(true)) => {
                                w.set_error_message(SharedString::new());
                                refresh_edit_resources_ui(&w, &svc, &inst);
                            }
                            Ok(Err(e)) => w.set_error_message(SharedString::from(e.to_string())),
                            _ => {}
                        }
                    }
                });
            });
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_remove_texture_pack_clicked(move |fname| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let dir = texture_packs_dir(
                &svc.paths.instance_game_dir(&inst.dir_name),
                &inst.minecraft_version,
            );
            let target = dir.join(fname.as_str());
            match remove_pack(&target, &dir) {
                Err(e) => {
                    w.set_error_message(SharedString::from(e.to_string()));
                }
                _ => {
                    let mut idx = ModIndex::load(&dir);
                    idx.remove_by_file(fname.as_str());
                    let _ = idx.save(&dir);
                    w.set_selected_texture_pack(SharedString::new());
                    refresh_edit_resources_ui(&w, &svc, &inst);
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_texture_packs_folder_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let dir = texture_packs_dir(
                    &svc.paths.instance_game_dir(&inst.dir_name),
                    &inst.minecraft_version,
                );
                let _ = std::fs::create_dir_all(&dir);
                let _ = open_in_file_manager(&dir);
            }
        });
    }

    // Shader Packs: Import / Remove / Open Folder
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_import_shader_pack_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let dest = shader_packs_dir(&svc.paths.instance_game_dir(&inst.dir_name));
            let ew = ew.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let Some(src) = pick_zip_dialog("Import Shader Pack", false) else {
                        return Ok(false);
                    };
                    import_pack(&src, &dest).map(|_| true)
                })
                .await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = ew.upgrade() {
                        match res {
                            Ok(Ok(true)) => {
                                w.set_error_message(SharedString::new());
                                refresh_edit_resources_ui(&w, &svc, &inst);
                            }
                            Ok(Err(e)) => w.set_error_message(SharedString::from(e.to_string())),
                            _ => {}
                        }
                    }
                });
            });
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_remove_shader_pack_clicked(move |fname| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let dir = shader_packs_dir(&svc.paths.instance_game_dir(&inst.dir_name));
            let target = dir.join(fname.as_str());
            match remove_pack(&target, &dir) {
                Err(e) => {
                    w.set_error_message(SharedString::from(e.to_string()));
                }
                _ => {
                    let mut idx = ModIndex::load(&dir);
                    idx.remove_by_file(fname.as_str());
                    let _ = idx.save(&dir);
                    w.set_selected_shader_pack(SharedString::new());
                    refresh_edit_resources_ui(&w, &svc, &inst);
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_shader_packs_folder_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let dir = shader_packs_dir(&svc.paths.instance_game_dir(&inst.dir_name));
                let _ = std::fs::create_dir_all(&dir);
                let _ = open_in_file_manager(&dir);
            }
        });
    }

    // Worlds: Import / Export / Backup / Rename / Delete / Open Folder
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_import_world_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let ew = ew.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let Some(src) = pick_zip_dialog("Import World ZIP", false) else {
                        return Ok(false);
                    };
                    import_world_zip(&src, &mc_dir).map(|_| true)
                })
                .await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = ew.upgrade() {
                        match res {
                            Ok(Ok(true)) => {
                                w.set_error_message(SharedString::new());
                                refresh_edit_resources_ui(&w, &svc, &inst);
                            }
                            Ok(Err(e)) => w.set_error_message(SharedString::from(e.to_string())),
                            _ => {}
                        }
                    }
                });
            });
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_export_world_clicked(move |folder| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let world_dir =
                saves_dir(&svc.paths.instance_game_dir(&inst.dir_name)).join(folder.as_str());
            let ew = ew.clone();
            svc.rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let Some(dest) = pick_zip_dialog("Export World ZIP", true) else {
                        return Ok(());
                    };
                    export_world_zip(&world_dir, &dest)
                })
                .await;
                if let Ok(Err(e)) = res {
                    let msg = e.to_string();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = ew.upgrade() {
                            w.set_error_message(localization::message(&msg));
                        }
                    });
                }
            });
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_backup_world_clicked(move |folder| {
            let folder_str = folder.trim().to_string();
            if folder_str.is_empty() {
                return;
            }
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            w.set_error_message(SharedString::new());
            w.set_status_message(SharedString::from(format!(
                "Backing up world '{}'...",
                folder_str
            )));
            let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let world_dir = saves_dir(&mc_dir).join(&folder_str);
            let ew = ew.clone();
            let svc_bg = svc.clone();
            let inst_bg = inst.clone();
            svc.rt.spawn(async move {
                let res =
                    tokio::task::spawn_blocking(move || backup_world_copy(&world_dir, &mc_dir))
                        .await;
                match res {
                    Ok(Ok(dest)) => {
                        let backup_folder = dest
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| format!("{folder_str} (Backup)"));
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = ew.upgrade() {
                                w.set_error_message(SharedString::new());
                                w.set_status_message(SharedString::from(format!(
                                    "Backup created: {}",
                                    backup_folder
                                )));
                                refresh_edit_resources_ui(&w, &svc_bg, &inst_bg);
                            }
                        });
                    }
                    Ok(Err(e)) => {
                        let msg = format!("World backup failed: {e}");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = ew.upgrade() {
                                w.set_status_message(SharedString::new());
                                w.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                    Err(e) => {
                        let msg = format!("World backup task error: {e}");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = ew.upgrade() {
                                w.set_status_message(SharedString::new());
                                w.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_world_datapacks_clicked(move |folder| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let dp_dir = saves_dir(&svc.paths.instance_game_dir(&inst.dir_name))
                    .join(folder.as_str())
                    .join("datapacks");
                let _ = std::fs::create_dir_all(&dp_dir);
                let _ = open_in_file_manager(&dp_dir);
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_reset_world_icon_clicked(move |folder| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let world_dir =
                saves_dir(&svc.paths.instance_game_dir(&inst.dir_name)).join(folder.as_str());
            match reset_world_icon(&world_dir) {
                Ok(true) => {
                    w.set_status_message(localization::message("World icon reset."));
                    refresh_edit_resources_ui(&w, &svc, &inst);
                }
                Ok(false) => {
                    w.set_status_message(localization::message(
                        "World already uses the default icon.",
                    ));
                }
                Err(e) => w.set_error_message(SharedString::from(e.to_string())),
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_copy_world_seed_clicked(move |folder| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let world_dir =
                saves_dir(&svc.paths.instance_game_dir(&inst.dir_name)).join(folder.as_str());
            match read_world_seed(&world_dir) {
                Ok(seed) => {
                    let seed_str = seed.to_string();
                    match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(&seed_str)) {
                        Ok(()) => {
                            w.set_error_message(SharedString::new());
                            w.set_status_message(SharedString::from(format!(
                                "Seed copied to clipboard: {seed_str}"
                            )));
                        }
                        Err(e) => w.set_error_message(SharedString::from(format!(
                            "Failed to copy seed: {e}"
                        ))),
                    }
                }
                Err(e) => w.set_error_message(SharedString::from(e.to_string())),
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_rename_world_clicked(move |folder, new_name| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, running)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let world_dir =
                saves_dir(&svc.paths.instance_game_dir(&inst.dir_name)).join(folder.as_str());
            match rename_world(&world_dir, &new_name, running) {
                Err(e) => {
                    w.set_error_message(SharedString::from(e.to_string()));
                }
                _ => {
                    w.set_error_message(SharedString::new());
                    refresh_edit_resources_ui(&w, &svc, &inst);
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_delete_world_clicked(move |folder| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, running)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let world_dir = saves_dir(&mc_dir).join(folder.as_str());
            match delete_world(&world_dir, &mc_dir, running) {
                Err(e) => {
                    w.set_error_message(SharedString::from(e.to_string()));
                }
                _ => {
                    w.set_selected_world_folder(SharedString::new());
                    refresh_edit_resources_ui(&w, &svc, &inst);
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_world_folder_clicked(move |folder| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let world_dir =
                    saves_dir(&svc.paths.instance_game_dir(&inst.dir_name)).join(folder.as_str());
                let _ = open_in_file_manager(&world_dir);
            }
        });
    }

    // Servers (servers.dat NBT): Add / Edit / Remove / Move Up / Move Down
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_add_server_clicked(move |name, ip| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, running)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let mut list = load_servers(&mc_dir).unwrap_or_default();
            list.push(MinecraftServerEntry::new(name.to_string(), ip.to_string()));
            match save_servers(&mc_dir, &list, running) {
                Err(e) => {
                    w.set_error_message(SharedString::from(e.to_string()));
                }
                _ => {
                    w.set_error_message(SharedString::new());
                    refresh_edit_resources_ui(&w, &svc, &inst);
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_edit_server_clicked(move |idx, name, ip| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, running)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let mut list = load_servers(&mc_dir).unwrap_or_default();
            if let Some(entry) = list.get_mut(idx as usize) {
                entry.name = name.to_string();
                entry.ip = ip.to_string();
                match save_servers(&mc_dir, &list, running) {
                    Err(e) => {
                        w.set_error_message(SharedString::from(e.to_string()));
                    }
                    _ => {
                        refresh_edit_resources_ui(&w, &svc, &inst);
                    }
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_remove_server_clicked(move |idx| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, running)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let mut list = load_servers(&mc_dir).unwrap_or_default();
            if (idx as usize) < list.len() {
                list.remove(idx as usize);
                match save_servers(&mc_dir, &list, running) {
                    Err(e) => {
                        w.set_error_message(SharedString::from(e.to_string()));
                    }
                    _ => {
                        w.set_selected_server_index(-1);
                        refresh_edit_resources_ui(&w, &svc, &inst);
                    }
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_move_server_up_clicked(move |idx| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, running)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let mut list = load_servers(&mc_dir).unwrap_or_default();
            let i = idx as usize;
            if i > 0 && i < list.len() {
                list.swap(i, i - 1);
                if save_servers(&mc_dir, &list, running).is_ok() {
                    w.set_selected_server_index((i - 1) as i32);
                    refresh_edit_resources_ui(&w, &svc, &inst);
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_move_server_down_clicked(move |idx| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, running)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let mut list = load_servers(&mc_dir).unwrap_or_default();
            let i = idx as usize;
            if i + 1 < list.len() {
                list.swap(i, i + 1);
                if save_servers(&mc_dir, &list, running).is_ok() {
                    w.set_selected_server_index((i + 1) as i32);
                    refresh_edit_resources_ui(&w, &svc, &inst);
                }
            }
        });
    }
}

struct CatalogTask(tokio::task::JoinHandle<()>);

impl Drop for CatalogTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Default)]
struct DownloadModsSession {
    results: Vec<ModSearchResult>,
    total_hits: usize,
    versions: Vec<ModRemoteVersion>,
    queue: Vec<(ModSearchResult, ModRemoteVersion)>,
    resolved_plan: Vec<(String, ModRemoteVersion, String, bool)>, // (title, version, homepage, is_dep)
    filters: SearchFilters,
    search_task: Option<CatalogTask>,
    details_task: Option<CatalogTask>,
    icon_task: Option<CatalogTask>,
    viewport: (usize, usize),
    icon_rows: std::ops::Range<usize>,
    icon_request: u64,
}

fn release_content_catalog(win: &DownloadModsWindow, session: &Mutex<DownloadModsSession>) {
    CONTENT_SESSION_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    CONTENT_SEARCH_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut session) = session.lock() {
        *session = DownloadModsSession::default();
    }
    win.set_selected_project_id(SharedString::new());
    win.set_results(ModelRc::default());
    win.set_detail_title(SharedString::new());
    win.set_detail_description(SharedString::new());
    win.set_detail_body(SharedString::new());
    win.set_detail_blocks(ModelRc::default());
    win.set_version_options(ModelRc::default());
    win.set_review_items(ModelRc::default());
    win.set_queued_count(0);
    win.set_show_review_modal(false);
    win.set_is_searching(false);
    win.set_is_loading_more(false);
    win.set_can_load_more(false);
    crab_launcher::core::mods::curseforge::clear_memory_caches();
}

fn default_filters_for_instance(inst: &InstanceMetadata, kind: ContentKind) -> SearchFilters {
    let loaders = if kind.uses_modloader_filter() {
        inst.modloader_spec
            .as_ref()
            .map(|s| vec![s.kind.short_name().to_lowercase()])
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    SearchFilters {
        categories: Vec::new(),
        loaders,
        game_version: Some(inst.minecraft_version.clone()),
        client_side: false,
        server_side: false,
        hide_installed: false,
    }
}

fn format_filter_summary(filters: &SearchFilters, kind: ContentKind) -> String {
    let mut parts = Vec::new();
    if let Some(v) = filters.game_version.as_deref()
        && !v.is_empty()
    {
        parts.push(format!("Minecraft {v}"));
    }
    if kind.uses_modloader_filter() && !filters.loaders.is_empty() {
        parts.push(filters.loaders.join("/"));
    }
    if !filters.categories.is_empty() {
        parts.push(format!("{} cat.", filters.categories.len()));
    }
    if filters.client_side {
        parts.push("Client".into());
    }
    if filters.server_side {
        parts.push("Server".into());
    }
    if filters.hide_installed {
        parts.push("Hide Installed".into());
    }
    if parts.is_empty() {
        "All Filters".into()
    } else {
        parts.join(" • ")
    }
}

fn format_downloads(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn trigger_mod_platform_search(
    dm_weak: &Weak<DownloadModsWindow>,
    session: &Arc<Mutex<DownloadModsSession>>,
    svc: &Services,
) {
    trigger_mod_platform_search_page(dm_weak, session, svc, false);
}

fn content_target_dir(svc: &Services, inst: &InstanceMetadata, kind: ContentKind) -> PathBuf {
    let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
    match kind {
        ContentKind::Mod => mc_dir.join("mods"),
        ContentKind::ResourcePack => texture_packs_dir(&mc_dir, &inst.minecraft_version),
        ContentKind::ShaderPack => shader_packs_dir(&mc_dir),
    }
}

static TASK_PAUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CONTENT_SEARCH_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static CONTENT_SESSION_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn sync_downloader_filter_panel(
    dm_win: &DownloadModsWindow,
    filters: &SearchFilters,
    kind: ContentKind,
) {
    dm_win.set_show_modloaders(kind.uses_modloader_filter());
    dm_win.set_mc_version_filter(SharedString::from(
        filters.game_version.as_deref().unwrap_or(""),
    ));
    dm_win.set_filter_client_side(filters.client_side);
    dm_win.set_filter_server_side(filters.server_side);
    dm_win.set_hide_installed(filters.hide_installed);
    let cats: Vec<FilterOptionItem> = categories_for_kind(kind)
        .iter()
        .map(|(id, label)| FilterOptionItem {
            id: SharedString::from(*id),
            label: SharedString::from(*label),
            checked: filters.categories.iter().any(|c| c == id),
        })
        .collect();
    dm_win.set_filter_categories(ModelRc::from(Rc::new(VecModel::from(cats))));
    let loaders: Vec<FilterOptionItem> = [
        ("fabric", "Fabric"),
        ("forge", "Forge"),
        ("neoforge", "NeoForge"),
        ("quilt", "Quilt"),
        ("liteloader", "LiteLoader"),
    ]
    .iter()
    .map(|(id, label)| FilterOptionItem {
        id: SharedString::from(*id),
        label: SharedString::from(*label),
        checked: filters.loaders.iter().any(|l| l == id),
    })
    .collect();
    dm_win.set_filter_modloaders(ModelRc::from(Rc::new(VecModel::from(loaders))));
}

fn open_content_downloader(
    dm_win: &DownloadModsWindow,
    owner: &slint::Window,
    session: &Arc<Mutex<DownloadModsSession>>,
    svc: &Services,
    inst: &InstanceMetadata,
    kind: ContentKind,
    initial_query: &str,
) {
    window_positioning::set_dialog_owner(dm_win.window(), Some(owner));
    let default_filters = default_filters_for_instance(inst, kind);
    let summary = format_filter_summary(&default_filters, kind);
    sync_downloader_filter_panel(dm_win, &default_filters, kind);
    if let Ok(mut g) = session.lock() {
        *g = DownloadModsSession {
            filters: default_filters,
            ..Default::default()
        };
    }
    dm_win.set_instance_id(SharedString::from(&inst.id));
    dm_win.set_instance_name(SharedString::from(&inst.name));
    dm_win.set_content_title(localization::message(kind.window_title()));
    dm_win.set_content_kind(SharedString::from(kind.as_id()));
    dm_win.set_filter_summary(SharedString::from(summary));
    dm_win.set_show_filters_panel(false);
    dm_win.set_active_provider(0);
    dm_win.set_search_query(SharedString::from(initial_query));
    dm_win.set_selected_project_id(SharedString::new());
    dm_win.set_queued_count(0);
    dm_win.set_show_review_modal(false);
    dm_win.set_status_message(SharedString::new());
    dm_win.set_error_message(SharedString::new());
    dm_win.set_content_mounted(true);
    window_positioning::show_modal_over(dm_win.window(), owner, 1020.0, 680.0);
    trigger_mod_platform_search(&dm_win.as_weak(), session, svc);
}

fn trigger_mod_platform_search_page(
    dm_weak: &Weak<DownloadModsWindow>,
    session: &Arc<Mutex<DownloadModsSession>>,
    svc: &Services,
    append: bool,
) {
    let Some(w) = dm_weak.upgrade() else { return };
    if append && (w.get_is_loading_more() || w.get_is_searching() || !w.get_can_load_more()) {
        return;
    }
    let inst_id = w.get_instance_id().to_string();
    let Some((inst, _)) = find_instance_by_id(svc, &inst_id) else {
        return;
    };
    let kind = ContentKind::from_id(w.get_content_kind().as_str());
    let provider = if w.get_active_provider() == 1 {
        ModProvider::CurseForge
    } else {
        ModProvider::Modrinth
    };
    let query = w.get_search_query().to_string();
    let sort = ModSortBy::from_id(w.get_sort_id().as_str());
    let filters = session
        .lock()
        .map(|g| g.filters.clone())
        .unwrap_or_else(|_| default_filters_for_instance(&inst, kind));
    let target_dir = content_target_dir(svc, &inst, kind);
    let offset = if append {
        session.lock().map(|g| g.results.len()).unwrap_or(0)
    } else {
        0
    };

    if append {
        w.set_is_loading_more(true);
    } else {
        if let Ok(mut state) = session.lock() {
            state.search_task.take();
            state.details_task.take();
            state.icon_task.take();
            state.results = Vec::new();
            state.icon_rows = 0..0;
            state.viewport = (0, 10);
        }
        w.set_results(ModelRc::default());
        w.set_selected_project_id(SharedString::new());
        w.set_detail_blocks(ModelRc::default());
        w.set_version_options(ModelRc::default());
        w.set_is_searching(true);
        w.set_error_message(SharedString::new());
    }

    let req_gen = CONTENT_SEARCH_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let dm_weak = dm_weak.clone();
    let session_weak = Arc::downgrade(session);
    let client = svc.http_client.clone();
    let worker = svc.rt.spawn(async move {
        let Ok(installed_ids) = tokio::task::spawn_blocking(move || {
            ModIndex::load(&target_dir).installed_project_ids_verified(&target_dir, provider)
        })
        .await
        else {
            return;
        };
        let res = search_content_filtered_paged(
            &client,
            provider,
            kind,
            &query,
            &filters,
            sort,
            offset,
            &installed_ids,
        )
        .await;

        let _ = slint::invoke_from_event_loop(move || {
            // Descarta resultados de requisições obsoletas
            if CONTENT_SEARCH_GEN.load(std::sync::atomic::Ordering::SeqCst) != req_gen {
                return;
            }
            let (Some(w), Some(session)) = (dm_weak.upgrade(), session_weak.upgrade()) else {
                return;
            };
            if !w.window().is_visible() {
                return;
            }
            w.set_is_searching(false);
            w.set_is_loading_more(false);
            match res {
                Ok((hits, total_hits)) => {
                    let queued_ids: std::collections::HashSet<String> = session
                        .lock()
                        .map(|g| g.queue.iter().map(|(m, _)| m.project_id.clone()).collect())
                        .unwrap_or_default();
                    let new_items: Vec<RemoteModListItem> = hits
                        .iter()
                        .map(|h| RemoteModListItem {
                            project_id: SharedString::from(&h.project_id),
                            title: SharedString::from(&h.title),
                            description: SharedString::from(&h.description),
                            author: SharedString::from(&h.author),
                            downloads_display: SharedString::from(format_downloads(h.downloads)),
                            homepage_url: SharedString::from(&h.homepage_url),
                            icon: Image::default(),
                            installed: h.installed,
                            selected_for_download: queued_ids.contains(&h.project_id),
                        })
                        .collect();

                    let total_loaded = match session.lock() {
                        Ok(mut g) => {
                            if append {
                                g.results.extend(hits);
                            } else {
                                g.results = hits;
                            }
                            g.total_hits = total_hits;
                            g.results.len()
                        }
                        _ => new_items.len(),
                    };

                    let existing = w.get_results();
                    if append
                        && let Some(rows) = existing
                            .as_any()
                            .downcast_ref::<VecModel<RemoteModListItem>>()
                    {
                        for row in new_items {
                            rows.push(row);
                        }
                    } else {
                        w.set_results(ModelRc::from(Rc::new(VecModel::from(new_items))));
                    }
                    w.set_can_load_more(total_loaded < total_hits);
                    let (first, count) = session.lock().map(|g| g.viewport).unwrap_or((0, 10));
                    w.invoke_result_viewport_changed(first as i32, count as i32);
                }
                Err(err) => {
                    if !append {
                        w.set_results(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));
                    }
                    w.set_can_load_more(false);
                    w.set_error_message(localization::message(&err.to_string()));
                }
            }
        });
    });
    if let Ok(mut state) = session.lock() {
        state.search_task = Some(CatalogTask(worker));
    } else {
        worker.abort();
    }
}

fn request_content_catalog_icons(
    win: &DownloadModsWindow,
    session: &Arc<Mutex<DownloadModsSession>>,
    svc: &Services,
    first: usize,
    count: usize,
) {
    let model = win.get_results();
    let Some(rows) = model.as_any().downcast_ref::<VecModel<RemoteModListItem>>() else {
        return;
    };
    let Ok(mut state) = session.lock() else {
        return;
    };
    state.viewport = (first, count);
    let wanted = modpack_ui::pack_icon_rows(first, count, rows.row_count());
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
            && row.icon.size().width > 0
        {
            row.icon = Image::default();
            rows.set_row_data(index, row);
        }
    }
    let jobs = modpack_ui::visible_icon_jobs(wanted, first, count, |index| {
        let row = rows.row_data(index)?;
        (row.icon.size().width == 0).then_some(())?;
        let hit = state.results.get(index)?;
        let url = hit.icon_url.as_ref().filter(|url| !url.is_empty())?;
        Some((index, hit.provider, hit.project_id.clone(), url.clone()))
    });
    state.icon_request = state.icon_request.wrapping_add(1);
    let icon_request = state.icon_request;
    let generation = CONTENT_SEARCH_GEN.load(std::sync::atomic::Ordering::SeqCst);
    if jobs.is_empty() {
        return;
    }
    let weak = win.as_weak();
    let session = Arc::downgrade(session);
    let client = svc.http_client.clone();
    let cache = svc.paths.cache_dir.clone();
    state.icon_task = Some(CatalogTask(svc.rt.spawn(async move {
        modpack_ui::load_visible_icons(jobs, &client, &cache, move |index, pixels| {
            let weak = weak.clone();
            let session = session.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if CONTENT_SEARCH_GEN.load(std::sync::atomic::Ordering::SeqCst) != generation {
                    return;
                }
                let current = session.upgrade().is_some_and(|session| {
                    session
                        .lock()
                        .ok()
                        .is_some_and(|state| state.icon_request == icon_request)
                });
                if !current {
                    return;
                }
                let Some(win) = weak.upgrade() else { return };
                let model = win.get_results();
                if let Some(rows) = model.as_any().downcast_ref::<VecModel<RemoteModListItem>>()
                    && let Some(mut row) = rows.row_data(index)
                {
                    row.icon = Image::from_rgba8(pixels);
                    rows.set_row_data(index, row);
                }
            });
        })
        .await;
    })));
}

struct PendingUpdateItem {
    id: String,
    old_file_name: String,
    title: String,
    homepage_url: String,
    author: String,
    description: String,
    version: ModRemoteVersion,
    selected: bool,
}

struct PendingDependencyItem {
    id: String,
    title: String,
    homepage_url: String,
    version: ModRemoteVersion,
    selected: bool,
}

fn categories_for_kind(kind: ContentKind) -> &'static [(&'static str, &'static str)] {
    match kind {
        ContentKind::Mod => &[
            ("adventure", "Adventure"),
            ("decoration", "Decoration"),
            ("equipment", "Equipment"),
            ("food", "Food"),
            ("game-mechanics", "Game Mechanics"),
            ("library", "Library"),
            ("magic", "Magic"),
            ("management", "Management"),
            ("optimization", "Optimization"),
            ("storage", "Storage"),
            ("technology", "Technology"),
            ("transportation", "Transportation"),
            ("utility", "Utility"),
            ("worldgen", "Worldgen"),
        ],
        ContentKind::ResourcePack => &[
            ("16x", "16x"),
            ("32x", "32x"),
            ("64x", "64x"),
            ("128x", "128x"),
            ("combat", "Combat"),
            ("gui", "GUI"),
            ("models", "Models"),
            ("realistic", "Realistic"),
            ("simplistic", "Simplistic"),
            ("vanilla-like", "Vanilla-like"),
        ],
        ContentKind::ShaderPack => &[
            ("cartoon", "Cartoon"),
            ("fantasy", "Fantasy"),
            ("path-tracing", "Path Tracing"),
            ("realistic", "Realistic"),
            ("semi-realistic", "Semi-Realistic"),
            ("vanilla-like", "Vanilla-like"),
        ],
    }
}

struct ContentBatchItem {
    title: String,
    version: ModRemoteVersion,
    homepage_url: String,
    author: String,
    description: String,
    old_file_name: Option<String>,
}

/// Executa o download e instalação de uma fila de Mods, Texture Packs ou Shader Packs
/// utilizando a janela padronizada `TaskProgressWindow` (`Please wait...`) com velocidade real,
/// progresso individual/global, Pause/Resume, Cancelamento limpo e atualização imediata da aba ativa.
#[allow(clippy::too_many_arguments)]
fn run_content_install_batch<F>(
    owner: Option<&slint::Window>,
    window_title: &str,
    kind: ContentKind,
    inst: InstanceMetadata,
    items: Vec<ContentBatchItem>,
    ew: Weak<EditInstanceWindow>,
    svc: &Services,
    on_complete: F,
) where
    F: FnOnce(usize, Option<String>) + Send + 'static,
{
    if items.is_empty() {
        return;
    }
    let total = items.len();
    let cache_dir = svc.paths.cache_dir.clone();
    let slots: Vec<task_progress_ui::TaskSlotSpec> = items
        .iter()
        .map(|item| {
            let prov = item.version.provider.label();
            let icon_file = cache_dir.join("mod-icons").join(format!(
                "{}-{}.png",
                prov.to_lowercase(),
                item.version.project_id
            ));
            let icon_path = icon_file.is_file().then_some(icon_file);
            task_progress_ui::TaskSlotSpec::waiting(
                item.version.project_id.clone(),
                item.title.clone(),
                prov,
                icon_path,
            )
        })
        .collect();

    let task_kind = match kind {
        ContentKind::Mod => "mods",
        ContentKind::ResourcePack => "resourcepacks",
        ContentKind::ShaderPack => "shaderpacks",
    };
    let op_id = task_progress_ui::begin_session_on_ui(owner, window_title, task_kind, true, slots);

    let cancel = CancellationToken::new();
    if let Ok(mut st) = svc.state.lock() {
        st.active_install_cancel = Some(cancel.clone());
    }

    let target_dir = content_target_dir(svc, &inst, kind);
    let dm = svc.download_manager.clone();
    let svc_clone = svc.clone();
    let rt = svc.rt.clone();

    rt.spawn(async move {
        let mut ok_count = 0usize;
        let mut last_err: Option<String> = None;
        let mut was_cancelled = false;

        for (idx, item) in items.into_iter().enumerate() {
            while TASK_PAUSED.load(std::sync::atomic::Ordering::Relaxed) && !cancel.is_cancelled() {
                tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            }
            if cancel.is_cancelled() {
                was_cancelled = true;
                last_err = Some("Download aborted by user.".to_string());
                break;
            }

            let step = idx + 1;
            let step_text =
                localization::template("Executing task {0} of {1}", &[&step, &total]).to_string();
            task_progress_ui::update_slot(
                op_id,
                idx,
                Some(step_text),
                "Downloading",
                0.0,
                None,
                None,
            );

            let total_size = item.version.file_size.unwrap_or(0);
            let started = std::time::Instant::now();
            let last_emit = std::sync::Arc::new(std::sync::Mutex::new((
                std::time::Instant::now()
                    .checked_sub(std::time::Duration::from_millis(200))
                    .unwrap_or_else(std::time::Instant::now),
                0u64,
            )));
            let last_emit_cb = last_emit.clone();

            let res = download_and_record_content_with_progress(
                &dm,
                &target_dir,
                &item.version,
                &item.title,
                &item.homepage_url,
                &item.author,
                &item.description,
                &cancel,
                move |bytes| {
                    let now = std::time::Instant::now();
                    let should_emit = if let Ok(mut guard) = last_emit_cb.lock() {
                        if now.duration_since(guard.0).as_millis() >= 80
                            || (total_size > 0 && bytes >= total_size)
                        {
                            guard.0 = now;
                            guard.1 = bytes;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if !should_emit {
                        return;
                    }
                    let elapsed_secs = started.elapsed().as_secs_f64().max(0.05);
                    let bps = (bytes as f64 / elapsed_secs) as u64;
                    let speed_str = if bps > 0 {
                        format!("{}/s", format_bytes(bps))
                    } else {
                        String::new()
                    };
                    let detail = if total_size > 0 {
                        if speed_str.is_empty() {
                            format!("{} / {}", format_bytes(bytes), format_bytes(total_size))
                        } else {
                            format!(
                                "{} / {}  •  {}",
                                format_bytes(bytes),
                                format_bytes(total_size),
                                speed_str
                            )
                        }
                    } else if speed_str.is_empty() {
                        format_bytes(bytes)
                    } else {
                        format!("{}  •  {}", format_bytes(bytes), speed_str)
                    };
                    let frac = if total_size > 0 {
                        (bytes as f32 / total_size as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    task_progress_ui::update_slot(
                        op_id,
                        idx,
                        None,
                        "Downloading",
                        frac,
                        Some(detail),
                        Some(speed_str),
                    );
                },
            )
            .await;

            match res {
                Ok(_) => {
                    if let Some(old_name) = item.old_file_name.as_deref()
                        && old_name != item.version.file_name
                    {
                        let _ = std::fs::remove_file(target_dir.join(old_name));
                    }
                    ok_count += 1;
                    let final_detail = if total_size > 0 {
                        Some(format_bytes(total_size))
                    } else {
                        None
                    };
                    task_progress_ui::update_slot(
                        op_id,
                        idx,
                        None,
                        "Done",
                        1.0,
                        final_detail,
                        Some(String::new()),
                    );
                }
                Err(LauncherError::Cancelled) => {
                    was_cancelled = true;
                    last_err = Some("Download aborted by user.".to_string());
                    let _ = std::fs::remove_file(target_dir.join(&item.version.file_name));
                    task_progress_ui::update_slot(
                        op_id,
                        idx,
                        None,
                        "Cancelled",
                        0.0,
                        None,
                        Some(String::new()),
                    );
                    break;
                }
                Err(e) => {
                    let msg = e.to_string();
                    last_err = Some(msg.clone());
                    task_progress_ui::update_slot(
                        op_id,
                        idx,
                        None,
                        "Failed",
                        0.0,
                        Some(msg),
                        Some(String::new()),
                    );
                }
            }
        }

        if let Some(ref err) = last_err {
            task_progress_ui::finish_session(op_id, Err((was_cancelled, err.clone())));
        } else {
            task_progress_ui::finish_session(op_id, Ok(()));
        }

        let _ = slint::invoke_from_event_loop(move || {
            on_complete(ok_count, last_err);
            if ok_count > 0
                && let Some(e) = ew.upgrade()
            {
                refresh_edit_content_tab(&e, &svc_clone, &inst, kind);
            }
        });
    });
}

fn open_check_updates_window(
    ew: &Weak<EditInstanceWindow>,
    cu_win: &Rc<CheckUpdatesWindow>,
    pending_updates: &Arc<Mutex<(String, ContentKind, Vec<PendingUpdateItem>)>>,
    req_counter: &Arc<std::sync::atomic::AtomicU64>,
    svc: &Services,
    kind: ContentKind,
    selected_files: Option<Vec<String>>,
) {
    use std::sync::atomic::Ordering;

    let Some(w) = ew.upgrade() else { return };
    let id = w.get_instance_id().to_string();
    let Some((inst, _)) = find_instance_by_id(svc, &id) else {
        return;
    };
    let req_id = req_counter.fetch_add(1, Ordering::SeqCst) + 1;
    let label = match kind {
        ContentKind::Mod => "Mods",
        ContentKind::ResourcePack => "Resource Packs",
        ContentKind::ShaderPack => "Shader Packs",
    };
    cu_win.set_heading_title(localization::template("Check for Updates — {0}", &[&label]));
    cu_win.set_is_checking(true);
    cu_win.set_has_error(false);
    cu_win.set_selected_count(0);
    cu_win.set_status_text(localization::message("Checking for updates..."));
    cu_win.set_updates(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));
    center_window_over(cu_win.window(), w.window());
    let _ = cu_win.show();

    let target_dir = content_target_dir(svc, &inst, kind);
    let index = ModIndex::load(&target_dir);
    let records: Vec<_> = match selected_files {
        Some(ref files) if !files.is_empty() => {
            let wanted: std::collections::HashSet<&str> = files
                .iter()
                .map(|f| f.trim_end_matches(".disabled"))
                .collect();
            index
                .mods
                .iter()
                .filter(|rec| wanted.contains(rec.file_name.trim_end_matches(".disabled")))
                .cloned()
                .collect()
        }
        _ => index.mods.clone(),
    };
    if records.is_empty() {
        cu_win.set_is_checking(false);
        cu_win.set_has_error(false);
        cu_win.set_selected_count(0);
        cu_win.set_status_text(SharedString::from(
            if selected_files.as_ref().is_some_and(|f| !f.is_empty()) {
                format!(
                    "No Modrinth/CurseForge metadata found for the selected {}.",
                    label.to_lowercase()
                )
            } else {
                format!(
                    "No Modrinth/CurseForge metadata found for installed {}.",
                    label.to_lowercase()
                )
            },
        ));
        return;
    }

    let mc_ver = inst.minecraft_version.clone();
    let loader = if kind.uses_modloader_filter() {
        inst.modloader_spec.as_ref().map(|s| s.kind)
    } else {
        None
    };
    let client = svc.http_client.clone();
    let cache_dir = svc.paths.cache_dir.clone();
    let cu_weak = cu_win.as_weak();
    let pending_updates = pending_updates.clone();
    let req_counter = req_counter.clone();
    let inst_id = inst.id.clone();
    let rt = svc.rt.clone();

    rt.spawn(async move {
        let mut found: Vec<(PendingUpdateItem, Option<PathBuf>)> = Vec::new();
        let mut remote_attempts = 0usize;
        let mut remote_errors = 0usize;
        let mut last_error: Option<String> = None;

        for rec in &records {
            if req_counter.load(Ordering::SeqCst) != req_id {
                return;
            }
            let versions = match rec.provider {
                ModProvider::Modrinth => {
                    remote_attempts += 1;
                    match fetch_modrinth_versions(&client, &rec.project_id, &mc_ver, loader).await {
                        Ok(list) => Some(list),
                        Err(err) => {
                            remote_errors += 1;
                            last_error = Some(err.to_string());
                            None
                        }
                    }
                }
                ModProvider::CurseForge => {
                    remote_attempts += 1;
                    match fetch_curseforge_versions(&client, &rec.project_id, &mc_ver, loader).await
                    {
                        Ok(list) => Some(list),
                        Err(err) => {
                            remote_errors += 1;
                            last_error = Some(err.to_string());
                            None
                        }
                    }
                }
                ModProvider::Local | ModProvider::Ftb | ModProvider::Technic => None,
            };
            if let Some(latest) = versions.and_then(|v| v.into_iter().next())
                && latest.version_id != rec.version_id
            {
                let icon_file = cache_dir.join("mod-icons").join(format!(
                    "{}-{}.png",
                    rec.provider.label().to_lowercase(),
                    rec.project_id
                ));
                let icon_path = icon_file.is_file().then_some(icon_file);
                found.push((
                    PendingUpdateItem {
                        id: rec.project_id.clone(),
                        old_file_name: rec.file_name.clone(),
                        title: if rec.title.is_empty() {
                            rec.file_name.clone()
                        } else {
                            rec.title.clone()
                        },
                        homepage_url: rec.homepage_url.clone(),
                        author: rec.author.clone(),
                        description: rec.description.clone(),
                        version: latest,
                        selected: true,
                    },
                    icon_path,
                ));
            }
        }

        if req_counter.load(Ordering::SeqCst) != req_id {
            return;
        }
        let single_mod_name = (kind == ContentKind::Mod && records.len() == 1).then(|| {
            let rec = &records[0];
            if rec.title.is_empty() {
                rec.file_name.clone()
            } else {
                rec.title.clone()
            }
        });
        let all_failed = remote_attempts > 0 && remote_errors == remote_attempts;
        let count = found.len();
        let _ = slint::invoke_from_event_loop(move || {
            if req_counter.load(Ordering::SeqCst) != req_id {
                return;
            }
            let Some(cu) = cu_weak.upgrade() else {
                return;
            };
            let ui_items: Vec<UpdateCandidateItem> = found
                .iter()
                .map(|(item, ipath)| {
                    let (icon, has_icon) = ipath
                        .as_ref()
                        .and_then(|p| Image::load_from_path(p).ok())
                        .map(|img| (img, true))
                        .unwrap_or_else(|| (Image::default(), false));
                    let installed_ver = records
                        .iter()
                        .find(|r| r.project_id == item.id)
                        .map(|r| r.version_number.as_str())
                        .unwrap_or("—");
                    UpdateCandidateItem {
                        id: SharedString::from(&item.id),
                        name: SharedString::from(&item.title),
                        installed_version: SharedString::from(installed_ver),
                        available_version: SharedString::from(&item.version.version_number),
                        provider: SharedString::from(item.version.provider.label()),
                        selected: item.selected,
                        icon,
                        has_icon,
                    }
                })
                .collect();

            if let Ok(mut g) = pending_updates.lock() {
                *g = (
                    inst_id,
                    kind,
                    found.into_iter().map(|(item, _)| item).collect(),
                );
            }
            cu.set_is_checking(false);
            cu.set_selected_count(count as i32);
            cu.set_updates(ModelRc::from(Rc::new(VecModel::from(ui_items))));
            if all_failed {
                cu.set_has_error(true);
                cu.set_status_text(localization::message(
                    last_error
                        .as_deref()
                        .unwrap_or("Could not check for updates."),
                ));
            } else {
                cu.set_has_error(false);
                if count == 0 {
                    if let Some(mod_name) = single_mod_name {
                        cu.set_status_text(localization::template(
                            "The mod \"{0}\" is up to date.",
                            &[&mod_name],
                        ));
                    } else {
                        cu.set_status_text(SharedString::from(format!(
                            "All tracked {} are up to date.",
                            label.to_lowercase()
                        )));
                    }
                } else if let Some(mod_name) = single_mod_name {
                    cu.set_status_text(localization::template(
                        "The mod \"{0}\" has available updates.",
                        &[&mod_name],
                    ));
                } else {
                    cu.set_status_text(localization::template(
                        "{0} update(s) available.",
                        &[&count],
                    ));
                }
            }
        });
    });
}

fn wire_download_mods_callbacks(
    edit_window: &Rc<EditInstanceWindow>,
    slot: &ContentCatalogSlot,
    check_updates_window: &Rc<CheckUpdatesWindow>,
    verify_deps_window: &Rc<VerifyDependenciesWindow>,
    themes: &ThemeBroadcaster,
    svc: &Services,
) {
    let catalog = Rc::downgrade(slot);
    edit_window.on_close_content_catalog(move || {
        let current = catalog
            .upgrade()
            .and_then(|slot| slot.borrow().as_ref().map(|session| session.0.as_weak()));
        if let Some(win) = current.and_then(|weak| weak.upgrade()) {
            win.invoke_close_clicked();
        }
    });
    let pending_updates: Arc<Mutex<(String, ContentKind, Vec<PendingUpdateItem>)>> =
        Arc::new(Mutex::new((String::new(), ContentKind::Mod, Vec::new())));
    let pending_deps: Arc<Mutex<(String, Vec<PendingDependencyItem>)>> =
        Arc::new(Mutex::new((String::new(), Vec::new())));
    let check_updates_req = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let verify_deps_req = Arc::new(std::sync::atomic::AtomicU64::new(0));

    // CheckUpdatesWindow wiring
    {
        let cu_weak = check_updates_window.as_weak();
        let pending = pending_updates.clone();
        check_updates_window.on_toggle_item(move |id| {
            let id_s = id.to_string();
            let mut selected_count = 0i32;
            if let Ok(mut g) = pending.lock() {
                if let Some(item) = g.2.iter_mut().find(|x| x.id == id_s) {
                    item.selected = !item.selected;
                }
                selected_count = g.2.iter().filter(|x| x.selected).count() as i32;
            }
            if let Some(cu) = cu_weak.upgrade() {
                let model = cu.get_updates();
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i)
                        && row.id == id
                    {
                        row.selected = !row.selected;
                        model.set_row_data(i, row);
                        break;
                    }
                }
                cu.set_selected_count(selected_count);
            }
        });
    }
    {
        let cu_weak = check_updates_window.as_weak();
        let req = check_updates_req.clone();
        check_updates_window.on_cancelled(move || {
            req.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if let Some(cu) = cu_weak.upgrade() {
                cu.set_is_checking(false);
                window_sizes::hide(cu.window());
            }
        });
    }
    {
        let cu_weak = check_updates_window.as_weak();
        let req = check_updates_req.clone();
        check_updates_window.window().on_close_requested(move || {
            req.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if let Some(cu) = cu_weak.upgrade() {
                cu.set_is_checking(false);
                window_sizes::hide(cu.window());
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
    {
        let cu_weak = check_updates_window.as_weak();
        let ew = edit_window.as_weak();
        let pending = pending_updates.clone();
        let svc = svc.clone();
        check_updates_window.on_install_selected(move || {
            let (inst_id, kind, selected_items) = {
                let Ok(g) = pending.lock() else { return };
                let items: Vec<PendingUpdateItem> =
                    g.2.iter()
                        .filter(|x| x.selected)
                        .map(|x| PendingUpdateItem {
                            id: x.id.clone(),
                            old_file_name: x.old_file_name.clone(),
                            title: x.title.clone(),
                            homepage_url: x.homepage_url.clone(),
                            author: x.author.clone(),
                            description: x.description.clone(),
                            version: x.version.clone(),
                            selected: true,
                        })
                        .collect();
                (g.0.clone(), g.1, items)
            };
            if selected_items.is_empty() {
                return;
            }
            let Some((inst, _)) = find_instance_by_id(&svc, &inst_id) else {
                return;
            };
            if let Some(cu) = cu_weak.upgrade() {
                window_sizes::hide(cu.window());
            }
            let batch: Vec<ContentBatchItem> = selected_items
                .into_iter()
                .map(|item| ContentBatchItem {
                    title: item.title,
                    version: item.version,
                    homepage_url: item.homepage_url,
                    author: item.author,
                    description: item.description,
                    old_file_name: Some(item.old_file_name),
                })
                .collect();
            let owner = ew.upgrade();
            run_content_install_batch(
                owner.as_ref().map(ComponentHandle::window),
                "Installing Updates",
                kind,
                inst,
                batch,
                ew.clone(),
                &svc,
                |_, _| {},
            );
        });
    }

    // VerifyDependenciesWindow wiring (Mods)
    {
        let ew = edit_window.as_weak();
        let vd_win = Rc::downgrade(verify_deps_window);
        let pending_deps = pending_deps.clone();
        let req_counter = verify_deps_req.clone();
        let svc = svc.clone();
        edit_window.on_verify_dependencies_clicked(move || {
            use std::sync::atomic::Ordering;
            let Some(vd_win) = vd_win.upgrade() else {
                return;
            };
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            if inst.modloader_spec.is_none() {
                return;
            }
            let req_id = req_counter.fetch_add(1, Ordering::SeqCst) + 1;
            vd_win.set_is_checking(true);
            vd_win.set_has_error(false);
            vd_win.set_selected_count(0);
            vd_win.set_status_text(localization::message("Verifying dependencies..."));
            vd_win.set_issues(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));
            center_window_over(vd_win.window(), w.window());
            let _ = vd_win.show();

            let mods_dir = content_target_dir(&svc, &inst, ContentKind::Mod);
            let index = ModIndex::load(&mods_dir);
            if index.mods.is_empty() {
                vd_win.set_is_checking(false);
                vd_win.set_has_error(false);
                vd_win.set_selected_count(0);
                vd_win.set_status_text(localization::message(
                    "No Modrinth/CurseForge metadata found for installed mods.",
                ));
                return;
            }
            let mc_ver = inst.minecraft_version.clone();
            let loader = inst.modloader_spec.as_ref().map(|s| s.kind);
            let client = svc.http_client.clone();
            let cache_dir = svc.paths.cache_dir.clone();
            let vd_weak = vd_win.as_weak();
            let pending_deps = pending_deps.clone();
            let req_counter = req_counter.clone();
            let inst_id = inst.id.clone();
            let rt = svc.rt.clone();

            rt.spawn(async move {
                let mut installed_ids =
                    index.installed_project_ids_verified(&mods_dir, ModProvider::Modrinth);
                installed_ids.extend(
                    index.installed_project_ids_verified(&mods_dir, ModProvider::CurseForge),
                );

                let mut required_by_map: HashMap<String, Vec<String>> = HashMap::new();
                let mut missing_versions: HashMap<String, ModRemoteVersion> = HashMap::new();
                let mut remote_attempts = 0usize;
                let mut remote_errors = 0usize;
                let mut last_error: Option<String> = None;

                for rec in &index.mods {
                    if req_counter.load(Ordering::SeqCst) != req_id {
                        return;
                    }
                    let versions = match rec.provider {
                        ModProvider::Modrinth => {
                            remote_attempts += 1;
                            match fetch_modrinth_versions(&client, &rec.project_id, &mc_ver, loader)
                                .await
                            {
                                Ok(list) => Some(list),
                                Err(err) => {
                                    remote_errors += 1;
                                    last_error = Some(err.to_string());
                                    None
                                }
                            }
                        }
                        ModProvider::CurseForge => {
                            remote_attempts += 1;
                            match fetch_curseforge_versions(
                                &client,
                                &rec.project_id,
                                &mc_ver,
                                loader,
                            )
                            .await
                            {
                                Ok(list) => Some(list),
                                Err(err) => {
                                    remote_errors += 1;
                                    last_error = Some(err.to_string());
                                    None
                                }
                            }
                        }
                        ModProvider::Local | ModProvider::Ftb | ModProvider::Technic => None,
                    };
                    let Some(ver) = versions.and_then(|list| {
                        list.iter()
                            .find(|v| v.version_id == rec.version_id)
                            .cloned()
                            .or_else(|| list.into_iter().next())
                    }) else {
                        continue;
                    };
                    let parent_name = if rec.title.is_empty() {
                        rec.file_name.clone()
                    } else {
                        rec.title.clone()
                    };
                    for dep in &ver.required_dependencies {
                        if req_counter.load(Ordering::SeqCst) != req_id {
                            return;
                        }
                        if installed_ids.contains(&dep.project_id) {
                            continue;
                        }
                        required_by_map
                            .entry(dep.project_id.clone())
                            .or_default()
                            .push(parent_name.clone());
                        if !missing_versions.contains_key(&dep.project_id) {
                            let dep_vers = match dep.provider {
                                ModProvider::Modrinth => fetch_modrinth_versions(
                                    &client,
                                    &dep.project_id,
                                    &mc_ver,
                                    loader,
                                )
                                .await
                                .ok(),
                                ModProvider::CurseForge => fetch_curseforge_versions(
                                    &client,
                                    &dep.project_id,
                                    &mc_ver,
                                    loader,
                                )
                                .await
                                .ok(),
                                ModProvider::Local | ModProvider::Ftb | ModProvider::Technic => {
                                    None
                                }
                            };
                            if let Some(best) = dep_vers.and_then(|l| l.into_iter().next()) {
                                missing_versions.insert(dep.project_id.clone(), best);
                            }
                        }
                    }
                }

                if req_counter.load(Ordering::SeqCst) != req_id {
                    return;
                }
                let mut found: Vec<(PendingDependencyItem, String, Option<PathBuf>)> = Vec::new();
                for (pid, ver) in missing_versions {
                    let req_by = required_by_map
                        .get(&pid)
                        .map(|v| v.join(", "))
                        .unwrap_or_default();
                    let icon_file = cache_dir.join("mod-icons").join(format!(
                        "{}-{}.png",
                        ver.provider.label().to_lowercase(),
                        pid
                    ));
                    let icon_path = icon_file.is_file().then_some(icon_file);
                    let homepage = match ver.provider {
                        ModProvider::Modrinth => format!("https://modrinth.com/mod/{pid}"),
                        _ => String::new(),
                    };
                    found.push((
                        PendingDependencyItem {
                            id: pid,
                            title: ver.name.clone(),
                            homepage_url: homepage,
                            version: ver,
                            selected: true,
                        },
                        req_by,
                        icon_path,
                    ));
                }

                let single_mod_name = (index.mods.len() == 1).then(|| {
                    let rec = &index.mods[0];
                    if rec.title.is_empty() {
                        rec.file_name.clone()
                    } else {
                        rec.title.clone()
                    }
                });
                let all_failed = remote_attempts > 0 && remote_errors == remote_attempts;
                let count = found.len();
                let _ = slint::invoke_from_event_loop(move || {
                    if req_counter.load(Ordering::SeqCst) != req_id {
                        return;
                    }
                    let Some(vd) = vd_weak.upgrade() else {
                        return;
                    };
                    let ui_items: Vec<DependencyIssueItem> = found
                        .iter()
                        .map(|(item, req_by, ipath)| {
                            let (icon, has_icon) = ipath
                                .as_ref()
                                .and_then(|p| Image::load_from_path(p).ok())
                                .map(|img| (img, true))
                                .unwrap_or_else(|| (Image::default(), false));
                            DependencyIssueItem {
                                id: SharedString::from(&item.id),
                                name: SharedString::from(&item.title),
                                version: SharedString::from(&item.version.version_number),
                                status: SharedString::from("Missing"),
                                required_by: SharedString::from(req_by),
                                provider: SharedString::from(item.version.provider.label()),
                                selected: item.selected,
                                icon,
                                has_icon,
                            }
                        })
                        .collect();

                    if let Ok(mut g) = pending_deps.lock() {
                        *g = (
                            inst_id,
                            found.into_iter().map(|(item, _, _)| item).collect(),
                        );
                    }
                    vd.set_is_checking(false);
                    vd.set_selected_count(count as i32);
                    vd.set_issues(ModelRc::from(Rc::new(VecModel::from(ui_items))));
                    if all_failed {
                        vd.set_has_error(true);
                        vd.set_status_text(localization::message(
                            last_error
                                .as_deref()
                                .unwrap_or("Could not verify dependencies."),
                        ));
                    } else {
                        vd.set_has_error(false);
                        if count == 0 {
                            if let Some(mod_name) = single_mod_name {
                                vd.set_status_text(localization::template(
                                    "The mod \"{0}\" has no missing dependencies.",
                                    &[&mod_name],
                                ));
                            } else {
                                vd.set_status_text(localization::message(
                                    "All required mod dependencies are satisfied.",
                                ));
                            }
                        } else if let Some(mod_name) = single_mod_name {
                            vd.set_status_text(localization::template(
                                "The mod \"{0}\" has {1} missing required dependency(ies).",
                                &[&mod_name, &count],
                            ));
                        } else {
                            vd.set_status_text(localization::template(
                                "{0} missing required dependency(ies) found.",
                                &[&count],
                            ));
                        }
                    }
                });
            });
        });
    }
    {
        let vd_weak = verify_deps_window.as_weak();
        let pending = pending_deps.clone();
        verify_deps_window.on_toggle_item(move |id| {
            let id_s = id.to_string();
            let mut selected_count = 0i32;
            if let Ok(mut g) = pending.lock() {
                if let Some(item) = g.1.iter_mut().find(|x| x.id == id_s) {
                    item.selected = !item.selected;
                }
                selected_count = g.1.iter().filter(|x| x.selected).count() as i32;
            }
            if let Some(vd) = vd_weak.upgrade() {
                let model = vd.get_issues();
                for i in 0..model.row_count() {
                    if let Some(mut row) = model.row_data(i)
                        && row.id == id
                    {
                        row.selected = !row.selected;
                        model.set_row_data(i, row);
                        break;
                    }
                }
                vd.set_selected_count(selected_count);
            }
        });
    }
    {
        let vd_weak = verify_deps_window.as_weak();
        let req = verify_deps_req.clone();
        verify_deps_window.on_cancelled(move || {
            req.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if let Some(vd) = vd_weak.upgrade() {
                vd.set_is_checking(false);
                window_sizes::hide(vd.window());
            }
        });
    }
    {
        let vd_weak = verify_deps_window.as_weak();
        let req = verify_deps_req.clone();
        verify_deps_window.window().on_close_requested(move || {
            req.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if let Some(vd) = vd_weak.upgrade() {
                vd.set_is_checking(false);
                window_sizes::hide(vd.window());
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
    {
        let vd_weak = verify_deps_window.as_weak();
        let ew = edit_window.as_weak();
        let pending = pending_deps.clone();
        let svc = svc.clone();
        verify_deps_window.on_install_selected(move || {
            let (inst_id, selected_items) = {
                let Ok(g) = pending.lock() else { return };
                let items: Vec<PendingDependencyItem> =
                    g.1.iter()
                        .filter(|x| x.selected)
                        .map(|x| PendingDependencyItem {
                            id: x.id.clone(),
                            title: x.title.clone(),
                            homepage_url: x.homepage_url.clone(),
                            version: x.version.clone(),
                            selected: true,
                        })
                        .collect();
                (g.0.clone(), items)
            };
            if selected_items.is_empty() {
                return;
            }
            let Some((inst, _)) = find_instance_by_id(&svc, &inst_id) else {
                return;
            };
            if let Some(vd) = vd_weak.upgrade() {
                window_sizes::hide(vd.window());
            }
            let batch: Vec<ContentBatchItem> = selected_items
                .into_iter()
                .map(|item| ContentBatchItem {
                    title: item.title,
                    version: item.version,
                    homepage_url: item.homepage_url,
                    author: String::new(),
                    description: String::new(),
                    old_file_name: None,
                })
                .collect();
            let owner = ew.upgrade();
            run_content_install_batch(
                owner.as_ref().map(ComponentHandle::window),
                "Installing Dependencies",
                ContentKind::Mod,
                inst,
                batch,
                ew.clone(),
                &svc,
                |_, _| {},
            );
        });
    }

    // EditInstanceWindow -> abrir Downloader Unificado (Mods, Resource Packs, Shaders)
    for kind in [
        ContentKind::Mod,
        ContentKind::ResourcePack,
        ContentKind::ShaderPack,
    ] {
        let ew = edit_window.as_weak();
        let slot = Rc::downgrade(slot);
        let themes = themes.clone();
        let svc = svc.clone();
        let handler = move || {
            let Some(w) = ew.upgrade() else { return };
            let inst_id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &inst_id) else {
                return;
            };
            if kind == ContentKind::Mod && inst.modloader_spec.is_none() {
                let ew_inner = w.as_weak();
                show_action_dialog(
                    w.window(),
                    &localization::message("Modloader Required"),
                    &localization::message(
                        "This instance has no modloader (Fabric, Forge, NeoForge or Quilt). Install a modloader before downloading mods.",
                    ),
                    &localization::message("Install Loader"),
                    "warning",
                    move || {
                        if let Some(ew) = ew_inner.upgrade() {
                            ew.invoke_install_loader_clicked();
                        }
                    },
                );
                return;
            }
            if kind == ContentKind::ShaderPack && !w.get_has_shader_mod() {
                let ew_inner = w.as_weak();
                let slot_inner = slot.clone();
                let themes_inner = themes.clone();
                let svc_inner = svc.clone();
                show_action_dialog(
                    w.window(),
                    &localization::message("Shader Compatibility Notice"),
                    &localization::message(
                        "No recognized shader mod (such as Iris or Oculus) was detected in this instance. Shaders may not work until a compatible shader mod is installed. Continue to shader downloads?",
                    ),
                    &localization::message("OK"),
                    "warning",
                    move || {
                        if let (Some(ew), Some(slot)) = (ew_inner.upgrade(), slot_inner.upgrade()) {
                            present_content_catalog(
                                &slot,
                                &ew,
                                &themes_inner,
                                &svc_inner,
                                &inst,
                                kind,
                                "",
                            );
                        }
                    },
                );
                return;
            }
            if let Some(slot) = slot.upgrade() {
                present_content_catalog(&slot, &w, &themes, &svc, &inst, kind, "");
            }
        };
        match kind {
            ContentKind::Mod => edit_window.on_download_mods_clicked(handler),
            ContentKind::ResourcePack => edit_window.on_download_texture_packs_clicked(handler),
            ContentKind::ShaderPack => edit_window.on_download_shader_packs_clicked(handler),
        }
    }

    // EditInstanceWindow -> Check for Updates (Mods: selecionados ou todos; Resource/Shader Packs: todos)
    {
        let ew = edit_window.as_weak();
        let cu_win = Rc::clone(check_updates_window);
        let pending = pending_updates.clone();
        let req = check_updates_req.clone();
        let svc = svc.clone();
        edit_window.on_check_mod_updates_clicked(move || {
            let selected = ew.upgrade().and_then(|w| {
                let model = w.get_mods();
                let mut files: Vec<String> = (0..model.row_count())
                    .filter_map(|i| model.row_data(i))
                    .filter(|r| r.selected)
                    .map(|r| r.file_name.to_string())
                    .collect();
                if files.is_empty() {
                    let single = w.get_selected_mod_file().to_string();
                    if !single.is_empty() {
                        files.push(single);
                    }
                }
                (!files.is_empty()).then_some(files)
            });
            open_check_updates_window(
                &ew,
                &cu_win,
                &pending,
                &req,
                &svc,
                ContentKind::Mod,
                selected,
            );
        });
    }
    {
        let ew = edit_window.as_weak();
        let cu_win = Rc::clone(check_updates_window);
        let pending = pending_updates.clone();
        let req = check_updates_req.clone();
        let svc = svc.clone();
        edit_window.on_check_all_mod_updates_clicked(move || {
            open_check_updates_window(&ew, &cu_win, &pending, &req, &svc, ContentKind::Mod, None);
        });
    }
    for kind in [ContentKind::ResourcePack, ContentKind::ShaderPack] {
        let ew = edit_window.as_weak();
        let cu_win = Rc::clone(check_updates_window);
        let pending = pending_updates.clone();
        let req = check_updates_req.clone();
        let svc = svc.clone();
        let handler =
            move || open_check_updates_window(&ew, &cu_win, &pending, &req, &svc, kind, None);
        match kind {
            ContentKind::ResourcePack => edit_window.on_check_texture_pack_updates_clicked(handler),
            ContentKind::ShaderPack => edit_window.on_check_shader_pack_updates_clicked(handler),
            ContentKind::Mod => unreachable!(),
        }
    }

    // EditInstanceWindow -> Change Version (abre downloader unificado focado no item)
    for kind in [
        ContentKind::Mod,
        ContentKind::ResourcePack,
        ContentKind::ShaderPack,
    ] {
        let ew = edit_window.as_weak();
        let slot = Rc::downgrade(slot);
        let themes = themes.clone();
        let svc = svc.clone();
        let handler = move |fname: SharedString| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let target_dir = content_target_dir(&svc, &inst, kind);
            let idx = ModIndex::load(&target_dir);
            let search_term = idx
                .find_by_file(fname.as_str())
                .map(|r| r.title.clone())
                .unwrap_or_else(|| {
                    fname
                        .trim_end_matches(".disabled")
                        .trim_end_matches(".jar")
                        .trim_end_matches(".zip")
                        .to_string()
                });
            if let Some(slot) = slot.upgrade() {
                present_content_catalog(&slot, &w, &themes, &svc, &inst, kind, &search_term);
            }
        };
        match kind {
            ContentKind::Mod => edit_window.on_change_mod_version_clicked(handler),
            ContentKind::ResourcePack => {
                edit_window.on_change_texture_pack_version_clicked(handler)
            }
            ContentKind::ShaderPack => edit_window.on_change_shader_pack_version_clicked(handler),
        }
    }

    // EditInstanceWindow -> View Homepage (Resource Packs e Shaders)
    for kind in [ContentKind::ResourcePack, ContentKind::ShaderPack] {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        let handler = move |fname: SharedString| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let target_dir = content_target_dir(&svc, &inst, kind);
            let idx = ModIndex::load(&target_dir);
            if let Some(rec) = idx.find_by_file(fname.as_str())
                && !rec.homepage_url.is_empty()
            {
                let _ = open::that(&rec.homepage_url);
                return;
            }
            w.set_error_message(localization::message(
                "No homepage URL recorded for this local pack.",
            ));
        };
        match kind {
            ContentKind::ResourcePack => edit_window.on_view_texture_pack_homepage_clicked(handler),
            ContentKind::ShaderPack => edit_window.on_view_shader_pack_homepage_clicked(handler),
            ContentKind::Mod => {}
        }
    }

    // EditInstanceWindow -> Add File (.jar via zenity)
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_add_mod_file_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mods_dir = svc.paths.instance_game_dir(&inst.dir_name).join("mods");
            let ew = ew.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let title = localization::message("Add Mod JAR");
                    let src = crab_launcher::platform::pick_open_file(
                        title.as_str(),
                        "Mod JAR (*.jar)",
                        &["jar"],
                    )
                    .ok()
                    .flatten()?;
                    let fname = src.file_name()?;
                    let _ = std::fs::create_dir_all(&mods_dir);
                    std::fs::copy(&src, mods_dir.join(fname)).ok()?;
                    Some(())
                })
                .await;
                if let Ok(Some(())) = res {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = ew.upgrade() {
                            populate_edit_instance_window(&w, &svc, &id);
                        }
                    });
                }
            });
        });
    }

    // EditInstanceWindow -> View Homepage / Export List / Open Configs Folder
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_view_mod_homepage_clicked(move |fname| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mods_dir = svc.paths.instance_game_dir(&inst.dir_name).join("mods");
            let idx = ModIndex::load(&mods_dir);
            if let Some(rec) = idx.find_by_file(fname.as_str())
                && !rec.homepage_url.is_empty()
            {
                let _ = open::that(&rec.homepage_url);
                return;
            }
            w.set_error_message(localization::message(
                "No homepage URL recorded for this local mod.",
            ));
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_export_mods_list_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mods_dir = svc.paths.instance_game_dir(&inst.dir_name).join("mods");
            let idx = ModIndex::load(&mods_dir);
            let rows: Vec<(String, String, String, bool)> =
                list_local_mods(&mods_dir, inst.modloader_spec.as_ref().map(|s| s.kind))
                    .into_iter()
                    .map(|m| {
                        let prov = idx
                            .find_by_file(&m.file_name)
                            .map(|r| r.provider.label().to_string())
                            .unwrap_or_else(|| "Local".into());
                        (m.name, m.version, prov, m.enabled)
                    })
                    .collect();
            let md = export_mods_list_markdown(&inst.name, &rows);
            let out_path = svc
                .paths
                .instance_game_dir(&inst.dir_name)
                .join("mods-list.md");
            if std::fs::write(&out_path, md).is_ok() {
                let _ = open_in_file_manager(&out_path);
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_configs_folder_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let cfg_dir = svc.paths.instance_game_dir(&inst.dir_name).join("config");
                let _ = std::fs::create_dir_all(&cfg_dir);
                let _ = open_in_file_manager(&cfg_dir);
            }
        });
    }
}

fn present_content_catalog(
    slot: &ContentCatalogSlot,
    edit: &EditInstanceWindow,
    themes: &ThemeBroadcaster,
    svc: &Services,
    inst: &InstanceMetadata,
    kind: ContentKind,
    query: &str,
) {
    let current = slot.borrow().as_ref().map(|session| session.0.as_weak());
    if let Some(win) = current.and_then(|weak| weak.upgrade()) {
        if win.get_instance_id().as_str() == inst.id
            && win.get_content_kind().as_str() == kind.as_id()
            && query.is_empty()
            && window_positioning::present_if_visible(win.window())
        {
            return;
        }
        win.invoke_close_clicked();
    }
    let win = match DownloadModsWindow::new() {
        Ok(win) => win,
        Err(err) => {
            tracing::warn!(%err, "Could not create content catalog");
            return;
        }
    };
    window_sizes::remember(win.window(), "download-content");
    themes.apply_cached_to_theme(&win.global::<Theme>(), true);
    themes.inner.borrow_mut().download_mods = Some(win.as_weak());
    let session = Arc::new(Mutex::new(DownloadModsSession::default()));
    wire_content_catalog(edit, &win, slot, &session, svc);
    *slot.borrow_mut() = Some(DialogSession(win.clone_strong()));
    open_content_downloader(&win, edit.window(), &session, svc, inst, kind, query);
}

fn wire_content_catalog(
    edit_window: &EditInstanceWindow,
    dm_window: &DownloadModsWindow,
    slot: &ContentCatalogSlot,
    session: &Arc<Mutex<DownloadModsSession>>,
    svc: &Services,
) {
    {
        let weak = dm_window.as_weak();
        let svc = svc.clone();
        let session = session.clone();
        dm_window.on_result_viewport_changed(move |first, count| {
            if let Some(w) = weak.upgrade() {
                request_content_catalog_icons(
                    &w,
                    &session,
                    &svc,
                    first.max(0) as usize,
                    count.max(1) as usize,
                );
            }
        });
    }
    // Painel lateral retrátil de filtros integrado ao DownloadModsWindow (aplicação imediata)
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_toggle_filter_category(move |cid| {
            let cid_s = cid.to_string();
            if let Ok(mut g) = session.lock() {
                if let Some(pos) = g.filters.categories.iter().position(|c| c == &cid_s) {
                    g.filters.categories.remove(pos);
                } else {
                    g.filters.categories.push(cid_s);
                }
            }
            if let Some(dm) = dm_weak.upgrade() {
                let model = dm.get_filter_categories();
                for i in 0..model.row_count() {
                    if let Some(mut item) = model.row_data(i)
                        && item.id == cid
                    {
                        item.checked = !item.checked;
                        model.set_row_data(i, item);
                        break;
                    }
                }
            }
            trigger_mod_platform_search(&dm_weak, &session, &svc);
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_toggle_filter_modloader(move |lid| {
            let lid_s = lid.to_string();
            if let Ok(mut g) = session.lock() {
                if let Some(pos) = g.filters.loaders.iter().position(|l| l == &lid_s) {
                    g.filters.loaders.remove(pos);
                } else {
                    g.filters.loaders.push(lid_s);
                }
            }
            if let Some(dm) = dm_weak.upgrade() {
                let model = dm.get_filter_modloaders();
                for i in 0..model.row_count() {
                    if let Some(mut item) = model.row_data(i)
                        && item.id == lid
                    {
                        item.checked = !item.checked;
                        model.set_row_data(i, item);
                        break;
                    }
                }
            }
            trigger_mod_platform_search(&dm_weak, &session, &svc);
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_filters_changed(move || {
            let Some(dm) = dm_weak.upgrade() else { return };
            let ver = dm.get_mc_version_filter().trim().to_string();
            if let Ok(mut g) = session.lock() {
                g.filters.game_version = if ver.is_empty() { None } else { Some(ver) };
                g.filters.client_side = dm.get_filter_client_side();
                g.filters.server_side = dm.get_filter_server_side();
                g.filters.hide_installed = dm.get_hide_installed();
            }
            trigger_mod_platform_search(&dm_weak, &session, &svc);
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_reset_filters_clicked(move || {
            let Some(dm) = dm_weak.upgrade() else { return };
            let inst_id = dm.get_instance_id().to_string();
            let kind = ContentKind::from_id(dm.get_content_kind().as_str());
            let defaults = find_instance_by_id(&svc, &inst_id)
                .map(|(inst, _)| default_filters_for_instance(&inst, kind))
                .unwrap_or_default();
            sync_downloader_filter_panel(&dm, &defaults, kind);
            if let Ok(mut g) = session.lock() {
                g.filters = defaults;
            }
            trigger_mod_platform_search(&dm_weak, &session, &svc);
        });
    }

    // DownloadModsWindow callbacks
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_provider_changed(move |_| {
            trigger_mod_platform_search(&dm_weak, &session, &svc);
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_search_edited(move || {
            let r#gen = CONTENT_SEARCH_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            let dm_weak = dm_weak.clone();
            let session = session.clone();
            let rt = svc.rt.clone();
            let svc = svc.clone();
            rt.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                if CONTENT_SEARCH_GEN.load(std::sync::atomic::Ordering::SeqCst) != r#gen {
                    return;
                }
                let _ = slint::invoke_from_event_loop(move || {
                    trigger_mod_platform_search(&dm_weak, &session, &svc);
                });
            });
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_search_triggered(move || {
            trigger_mod_platform_search(&dm_weak, &session, &svc);
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_load_more_triggered(move || {
            trigger_mod_platform_search_page(&dm_weak, &session, &svc, true);
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_sort_changed(move |sid| {
            if let Some(w) = dm_weak.upgrade() {
                let lbl = match sid.as_str() {
                    "downloads" => "Sort by Downloads",
                    "updated" => "Sort by Updated",
                    "newest" => "Sort by Newest",
                    _ => "Sort by Relevance",
                };
                w.set_sort_id(sid);
                w.set_sort_label(SharedString::from(lbl));
            }
            trigger_mod_platform_search(&dm_weak, &session, &svc);
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_mod_selected(move |pid| {
            let Some(w) = dm_weak.upgrade() else { return };
            let inst_id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &inst_id) else {
                return;
            };
            let hit_opt = session.lock().ok().and_then(|g| {
                g.results
                    .iter()
                    .find(|r| r.project_id == pid.as_str())
                    .cloned()
            });
            let Some(hit) = hit_opt else { return };
            let queued = session
                .lock()
                .map(|g| g.queue.iter().any(|(m, _)| m.project_id == hit.project_id))
                .unwrap_or(false);
            w.set_detail_title(SharedString::from(&hit.title));
            w.set_detail_author(SharedString::from(&hit.author));
            w.set_detail_description(SharedString::from(&hit.description));
            w.set_detail_body(localization::message("Loading project details..."));
            w.set_detail_homepage(SharedString::from(&hit.homepage_url));
            w.set_detail_issues_url(SharedString::new());
            w.set_detail_source_url(SharedString::new());
            w.set_detail_discord_url(SharedString::new());
            w.set_detail_wiki_url(SharedString::new());
            w.set_detail_installed(hit.installed);
            w.set_detail_queued(queued);
            w.set_selected_version_label(localization::message("Loading versions..."));
            w.set_version_options(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));

            let kind = ContentKind::from_id(w.get_content_kind().as_str());
            let mc_ver = inst.minecraft_version.clone();
            let loader = if kind.uses_modloader_filter() {
                inst.modloader_spec.as_ref().map(|s| s.kind)
            } else {
                None
            };
            let client = svc.http_client.clone();
            let cache_dir = svc.paths.cache_dir.clone();
            let dm_weak = dm_weak.clone();
            let session = session.clone();
            let rt = svc.rt.clone();
            let generation = CONTENT_SESSION_GEN.load(std::sync::atomic::Ordering::SeqCst);
            let owner = session.clone();
            let worker = rt.spawn(async move {
                let details_opt = fetch_project_details(&client, hit.provider, &hit.project_id)
                    .await
                    .ok();
                let rich_blocks_with_imgs = if let Some(ref d) = details_opt {
                    let parsed = parse_rich_description(&d.body_markdown);
                    let img_dir = cache_dir.join("mod-images");
                    let mut img_count = 0usize;
                    let mut out = Vec::with_capacity(parsed.len());
                    for blk in parsed {
                        let cached_path = match &blk {
                            RichBlock::Image { image_url, .. } if img_count < 6 => {
                                img_count += 1;
                                let key = format!("{}-img-{}", hit.project_id, img_count);
                                fetch_and_cache_remote_image(&client, &img_dir, &key, image_url)
                                    .await
                            }
                            _ => None,
                        };
                        out.push((blk, cached_path));
                    }
                    Some(out)
                } else {
                    None
                };
                let res = fetch_content_versions(
                    &client,
                    hit.provider,
                    kind,
                    &hit.project_id,
                    &mc_ver,
                    loader,
                )
                .await;
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(w) = dm_weak.upgrade() else { return };
                    if !w.window().is_visible()
                        || w.get_selected_project_id().as_str() != hit.project_id
                        || CONTENT_SESSION_GEN.load(std::sync::atomic::Ordering::SeqCst)
                            != generation
                    {
                        return;
                    }
                    if let Some(d) = details_opt {
                        w.set_detail_body(SharedString::from(render_markdown_plain(
                            &d.body_markdown,
                        )));
                        w.set_detail_issues_url(SharedString::from(
                            d.issues_url.unwrap_or_default(),
                        ));
                        w.set_detail_source_url(SharedString::from(
                            d.source_url.unwrap_or_default(),
                        ));
                        w.set_detail_discord_url(SharedString::from(
                            d.discord_url.unwrap_or_default(),
                        ));
                        w.set_detail_wiki_url(SharedString::from(d.wiki_url.unwrap_or_default()));
                        if let Some(blocks) = rich_blocks_with_imgs {
                            let ui_blocks: Vec<DescriptionBlockItem> = blocks
                                .into_iter()
                                .map(|(blk, img_path)| match blk {
                                    RichBlock::Heading(t) => DescriptionBlockItem {
                                        kind: SharedString::from("heading"),
                                        text: SharedString::from(t),
                                        url: SharedString::new(),
                                        image: Image::default(),
                                        has_image: false,
                                    },
                                    RichBlock::Subheading(t) => DescriptionBlockItem {
                                        kind: SharedString::from("subheading"),
                                        text: SharedString::from(t),
                                        url: SharedString::new(),
                                        image: Image::default(),
                                        has_image: false,
                                    },
                                    RichBlock::Paragraph(t) => DescriptionBlockItem {
                                        kind: SharedString::from("paragraph"),
                                        text: SharedString::from(t),
                                        url: SharedString::new(),
                                        image: Image::default(),
                                        has_image: false,
                                    },
                                    RichBlock::Bullet(t) => DescriptionBlockItem {
                                        kind: SharedString::from("bullet"),
                                        text: SharedString::from(t),
                                        url: SharedString::new(),
                                        image: Image::default(),
                                        has_image: false,
                                    },
                                    RichBlock::Link { label, url } => DescriptionBlockItem {
                                        kind: SharedString::from("link"),
                                        text: SharedString::from(label),
                                        url: SharedString::from(url),
                                        image: Image::default(),
                                        has_image: false,
                                    },
                                    RichBlock::Image { link_url, alt, .. } => {
                                        let (img, has) = img_path
                                            .and_then(|p| Image::load_from_path(&p).ok())
                                            .map(|i| (i, true))
                                            .unwrap_or_else(|| (Image::default(), false));
                                        DescriptionBlockItem {
                                            kind: SharedString::from("image"),
                                            text: SharedString::from(alt),
                                            url: SharedString::from(link_url.unwrap_or_default()),
                                            image: img,
                                            has_image: has,
                                        }
                                    }
                                    RichBlock::Separator => DescriptionBlockItem {
                                        kind: SharedString::from("separator"),
                                        text: SharedString::new(),
                                        url: SharedString::new(),
                                        image: Image::default(),
                                        has_image: false,
                                    },
                                })
                                .collect();
                            w.set_detail_blocks(ModelRc::from(Rc::new(VecModel::from(ui_blocks))));
                        }
                    } else {
                        w.set_detail_body(SharedString::from(&hit.description));
                        w.set_detail_blocks(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));
                    }
                    if let Ok(versions) = res {
                        let opts: Vec<DropdownOption> = versions
                            .iter()
                            .map(|v| DropdownOption {
                                id: SharedString::from(&v.version_id),
                                label: SharedString::from(&v.version_number),
                                detail: SharedString::new(),
                                enabled: true,
                                icon: Image::default(),
                                has_icon: false,
                            })
                            .collect();
                        let first_id = versions
                            .first()
                            .map(|v| v.version_id.clone())
                            .unwrap_or_default();
                        let first_lbl = versions
                            .first()
                            .map(|v| v.version_number.clone())
                            .unwrap_or_else(|| "No compatible versions".into());
                        if let Ok(mut g) = session.lock() {
                            g.versions = versions;
                        }
                        w.set_version_options(ModelRc::from(Rc::new(VecModel::from(opts))));
                        w.set_selected_version_id(SharedString::from(&first_id));
                        w.set_selected_version_label(SharedString::from(&first_lbl));
                    }
                });
            });
            if let Ok(mut state) = owner.lock() {
                state.details_task = Some(CatalogTask(worker));
            } else {
                worker.abort();
            }
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        dm_window.on_version_selected(move |vid| {
            if let Some(w) = dm_weak.upgrade()
                && let Ok(g) = session.lock()
                && let Some(v) = g.versions.iter().find(|x| x.version_id == vid.as_str())
            {
                w.set_selected_version_label(SharedString::from(&v.version_number));
            }
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_toggle_queue_clicked(move |pid| {
            let Some(w) = dm_weak.upgrade() else { return };
            let vid = w.get_selected_version_id().to_string();
            let pid_str = pid.to_string();
            let (already_removed, hit_opt, matched_ver, queued_len) = {
                let Ok(mut g) = session.lock() else { return };
                if let Some(pos) = g.queue.iter().position(|(m, _)| m.project_id == pid_str) {
                    g.queue.remove(pos);
                    (true, None, None, g.queue.len())
                } else {
                    let hit = g.results.iter().find(|r| r.project_id == pid_str).cloned();
                    // Somente usa versão já carregada se pertencer estritamente ao mesmo project_id
                    let ver = g
                        .versions
                        .iter()
                        .find(|v| v.project_id == pid_str && v.version_id == vid)
                        .or_else(|| g.versions.iter().find(|v| v.project_id == pid_str))
                        .cloned();
                    if let (Some(h), Some(v)) = (&hit, &ver) {
                        g.queue.push((h.clone(), v.clone()));
                    }
                    (false, hit, ver, g.queue.len())
                }
            };

            if already_removed {
                if w.get_selected_project_id().as_str() == pid_str {
                    w.set_detail_queued(false);
                }
                w.set_queued_count(queued_len as i32);
                let results_rc = w.get_results();
                for i in 0..results_rc.row_count() {
                    if let Some(mut item) = results_rc.row_data(i)
                        && item.project_id == pid
                    {
                        item.selected_for_download = false;
                        results_rc.set_row_data(i, item);
                        break;
                    }
                }
                return;
            }

            if matched_ver.is_some() {
                if w.get_selected_project_id().as_str() == pid_str {
                    w.set_detail_queued(true);
                }
                w.set_queued_count(queued_len as i32);
                let results_rc = w.get_results();
                for i in 0..results_rc.row_count() {
                    if let Some(mut item) = results_rc.row_data(i)
                        && item.project_id == pid
                    {
                        item.selected_for_download = true;
                        results_rc.set_row_data(i, item);
                        break;
                    }
                }
                return;
            }

            // Se o usuário marcou a checkbox diretamente na lista sem selecionar o item antes,
            // busca assincronamente a versão compatível específica daquele project_id
            let Some(hit) = hit_opt else { return };
            let inst_id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &inst_id) else {
                return;
            };
            let kind = ContentKind::from_id(w.get_content_kind().as_str());
            let mc_ver = inst.minecraft_version.clone();
            let loader = if kind.uses_modloader_filter() {
                inst.modloader_spec.as_ref().map(|s| s.kind)
            } else {
                None
            };
            let client = svc.http_client.clone();
            let dm_weak = dm_weak.clone();
            let session = session.clone();
            let rt = svc.rt.clone();
            let generation = CONTENT_SESSION_GEN.load(std::sync::atomic::Ordering::SeqCst);
            rt.spawn(async move {
                let versions = fetch_content_versions(
                    &client,
                    hit.provider,
                    kind,
                    &hit.project_id,
                    &mc_ver,
                    loader,
                )
                .await
                .ok();
                if let Some(best) = versions.and_then(|v| v.into_iter().next()) {
                    let pid_clone = hit.project_id.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = dm_weak.upgrade()
                            && w.window().is_visible()
                            && CONTENT_SESSION_GEN.load(std::sync::atomic::Ordering::SeqCst)
                                == generation
                        {
                            let new_len = {
                                let Ok(mut session) = session.lock() else {
                                    return;
                                };
                                if !session.queue.iter().any(|(m, _)| m.project_id == pid_clone) {
                                    session.queue.push((hit, best));
                                }
                                session.queue.len()
                            };
                            w.set_queued_count(new_len as i32);
                            if w.get_selected_project_id().as_str() == pid_clone {
                                w.set_detail_queued(true);
                            }
                            let results_rc = w.get_results();
                            for i in 0..results_rc.row_count() {
                                if let Some(mut item) = results_rc.row_data(i)
                                    && item.project_id.as_str() == pid_clone
                                {
                                    item.selected_for_download = true;
                                    results_rc.set_row_data(i, item);
                                    break;
                                }
                            }
                        }
                    });
                }
            });
        });
    }
    {
        dm_window.on_open_homepage_clicked(move |url| {
            let _ = open::that(url.as_str());
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_review_clicked(move || {
            let Some(w) = dm_weak.upgrade() else { return };
            let inst_id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &inst_id) else {
                return;
            };
            let queue_snapshot = session.lock().map(|g| g.queue.clone()).unwrap_or_default();
            if queue_snapshot.is_empty() {
                return;
            }
            let kind = ContentKind::from_id(w.get_content_kind().as_str());
            let mc_ver = inst.minecraft_version.clone();
            let loader = if kind.uses_modloader_filter() {
                inst.modloader_spec.as_ref().map(|s| s.kind)
            } else {
                None
            };
            let target_dir = content_target_dir(&svc, &inst, kind);
            let idx = ModIndex::load(&target_dir);
            let mut installed_ids = idx.installed_project_ids(ModProvider::Modrinth);
            installed_ids.extend(idx.installed_project_ids(ModProvider::CurseForge));

            let client = svc.http_client.clone();
            let cache_dir_ui = svc.paths.cache_dir.clone();
            let dm_weak = dm_weak.clone();
            let session = session.clone();
            let rt = svc.rt.clone();
            let generation = CONTENT_SESSION_GEN.load(std::sync::atomic::Ordering::SeqCst);
            rt.spawn(async move {
                let selected_versions: Vec<ModRemoteVersion> =
                    queue_snapshot.iter().map(|(_, v)| v.clone()).collect();
                let deps = resolve_required_dependencies(
                    &client,
                    &selected_versions,
                    &mc_ver,
                    loader,
                    &installed_ids,
                )
                .await;

                let mut plan = Vec::new();
                let mut ui_items = Vec::new();
                for (m, v) in queue_snapshot {
                    ui_items.push(ReviewModItem {
                        title: SharedString::from(&m.title),
                        version_number: SharedString::from(&v.version_number),
                        file_name: SharedString::from(&v.file_name),
                        is_dependency: false,
                    });
                    plan.push((m.title, v, m.homepage_url, false));
                }
                for d in deps {
                    ui_items.push(ReviewModItem {
                        title: SharedString::from(&d.name),
                        version_number: SharedString::from(&d.version_number),
                        file_name: SharedString::from(&d.file_name),
                        is_dependency: true,
                    });
                    plan.push((d.name.clone(), d, String::new(), true));
                }
                let plan_for_ui: Vec<(String, String, String, String, bool)> = plan
                    .iter()
                    .map(|(title, ver, _, is_dep)| {
                        (
                            title.clone(),
                            ver.version_number.clone(),
                            ver.provider.label().to_string(),
                            ver.project_id.clone(),
                            *is_dep,
                        )
                    })
                    .collect();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = dm_weak.upgrade()
                        && w.window().is_visible()
                        && CONTENT_SESSION_GEN.load(std::sync::atomic::Ordering::SeqCst)
                            == generation
                    {
                        if let Ok(mut g) = session.lock() {
                            g.resolved_plan = plan;
                        }
                        w.set_review_items(ModelRc::from(Rc::new(VecModel::from(ui_items))));
                        w.set_show_review_modal(true);
                        REVIEW_MODS_WIN.with(|cell| {
                            if let Some(rw) = cell.borrow().as_ref().and_then(|x| x.upgrade()) {
                                let items: Vec<ReviewItemEntry> = plan_for_ui
                                    .iter()
                                    .map(|(title, version, provider, pid, is_dep)| {
                                        let icon_file = cache_dir_ui.join("mod-icons").join(
                                            format!("{}-{}.png", provider.to_lowercase(), pid),
                                        );
                                        let (icon, has_icon) = if icon_file.is_file() {
                                            Image::load_from_path(&icon_file)
                                                .map(|img| (img, true))
                                                .unwrap_or_else(|_| (Image::default(), false))
                                        } else {
                                            (Image::default(), false)
                                        };
                                        ReviewItemEntry {
                                            title: SharedString::from(title),
                                            version: SharedString::from(version),
                                            provider: SharedString::from(provider),
                                            is_dependency: *is_dep,
                                            icon,
                                            has_icon,
                                        }
                                    })
                                    .collect();
                                rw.set_review_items(ModelRc::from(Rc::new(VecModel::from(items))));
                                rw.set_is_installing(false);
                                center_window_over(rw.window(), w.window());
                                let _ = rw.show();
                            }
                        });
                    }
                });
            });
        });
    }
    {
        let ew = edit_window.as_weak();
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let svc = svc.clone();
        dm_window.on_confirm_download_clicked(move || {
            let Some(w) = dm_weak.upgrade() else { return };
            let inst_id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &inst_id) else {
                return;
            };
            let plan = session
                .lock()
                .map(|g| g.resolved_plan.clone())
                .unwrap_or_default();
            if plan.is_empty() {
                return;
            }
            let kind = ContentKind::from_id(w.get_content_kind().as_str());
            let meta_by_pid: std::collections::HashMap<String, (String, String)> = session
                .lock()
                .map(|g| {
                    g.queue
                        .iter()
                        .map(|(m, _)| {
                            (
                                m.project_id.clone(),
                                (m.author.clone(), m.description.clone()),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            w.set_is_downloading(true);
            w.set_status_message(localization::message("Downloading selected content..."));

            let window_title = kind.window_title();
            let batch: Vec<ContentBatchItem> = plan
                .into_iter()
                .map(|(title, ver, homepage, _)| {
                    let (author, description) = meta_by_pid
                        .get(&ver.project_id)
                        .cloned()
                        .unwrap_or_default();
                    ContentBatchItem {
                        title,
                        version: ver,
                        homepage_url: homepage,
                        author,
                        description,
                        old_file_name: None,
                    }
                })
                .collect();

            let dm_weak = dm_weak.clone();
            let session = session.clone();
            let svc_done = svc.clone();
            let generation = CONTENT_SESSION_GEN.load(std::sync::atomic::Ordering::SeqCst);
            run_content_install_batch(
                Some(w.window()),
                window_title,
                kind,
                inst,
                batch,
                ew.clone(),
                &svc,
                move |ok_count, last_err| {
                    if let Some(w) = dm_weak.upgrade() {
                        w.set_is_downloading(false);
                        if w.window().is_visible()
                            && CONTENT_SESSION_GEN.load(std::sync::atomic::Ordering::SeqCst)
                                == generation
                        {
                            if let Ok(mut g) = session.lock() {
                                g.queue.clear();
                                g.resolved_plan.clear();
                            }
                            w.set_show_review_modal(false);
                            w.set_queued_count(0);
                            if let Some(err) = last_err {
                                w.set_error_message(localization::message(&err));
                                notify_user(
                                    &svc_done.state,
                                    &localization::message("Content Download Failed"),
                                    &err,
                                    crab_launcher::platform::notifications::NotificationKind::Error,
                                );
                            } else {
                                let done_msg = localization::template(
                                    "Downloaded {0} item(s) successfully.",
                                    &[&ok_count],
                                );
                                w.set_status_message(done_msg.clone());
                                notify_user(
                                    &svc_done.state,
                                    &localization::message("Content Download Complete"),
                                    done_msg.as_str(),
                                    crab_launcher::platform::notifications::NotificationKind::Success,
                                );
                                w.invoke_close_clicked();
                            }
                        }
                    }
                },
            );
        });
    }
    {
        let dm_weak = dm_window.as_weak();
        let session = session.clone();
        let slot = Rc::downgrade(slot);
        dm_window.on_close_clicked(move || {
            if let (Some(w), Some(slot)) = (dm_weak.upgrade(), slot.upgrade()) {
                REVIEW_MODS_WIN.with(|cell| {
                    if let Some(review) = cell.borrow().as_ref().and_then(Weak::upgrade)
                        && review.window().is_visible()
                    {
                        review.invoke_cancelled();
                    }
                });
                if let Ok(mut state) = session.lock() {
                    state.search_task.take();
                    state.details_task.take();
                    state.icon_task.take();
                }
                release_content_catalog(&w, &session);
                close_dialog(&w, &slot, "content_catalog_component_destroyed");
            }
        });
        let dm_weak = dm_window.as_weak();
        dm_window.window().on_close_requested(move || {
            if let Some(w) = dm_weak.upgrade() {
                w.invoke_close_clicked();
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
}

fn pick_file_with_filter(title: &str, filter: &str) -> Option<PathBuf> {
    let localized = localization::message(title);
    let (label, exts): (&str, Vec<&str>) = match filter.split_once('|') {
        Some((lbl, pattern)) => {
            let parsed = pattern
                .split_whitespace()
                .filter_map(|tok| tok.strip_prefix("*."))
                .filter(|ext| !ext.is_empty())
                .collect();
            (lbl.trim(), parsed)
        }
        None => (filter.trim(), Vec::new()),
    };
    crab_launcher::platform::pick_open_file(localized.as_str(), label, &exts)
        .ok()
        .flatten()
}

fn wire_edit_components_callbacks(
    main_window: &MainWindow,
    edit_window: &Rc<EditInstanceWindow>,
    _install_loader_window: &Rc<InstallLoaderWindow>,
    svc: &Services,
) {
    // Move Up / Move Down / Remove / Customize / Edit / Revert
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_move_component_up_clicked(move |uid| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
            if m.move_up(uid.as_str()) {
                let _ = m.save(&inst_dir);
                populate_edit_instance_window(&w, &svc, &id);
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_move_component_down_clicked(move |uid| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
            if m.move_down(uid.as_str()) {
                let _ = m.save(&inst_dir);
                populate_edit_instance_window(&w, &svc, &id);
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_remove_component_clicked(move |uid| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
            match m.remove(&inst_dir, uid.as_str()) {
                Ok(true) => {
                    let _ = m.save(&inst_dir);
                    w.set_selected_component_uid(SharedString::new());
                    populate_edit_instance_window(&w, &svc, &id);
                }
                Err(e) => w.set_error_message(SharedString::from(e.to_string())),
                _ => {}
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_customize_component_clicked(move |uid| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
            match m.customize(&inst_dir, uid.as_str()) {
                Ok(_) => {
                    let _ = m.save(&inst_dir);
                    populate_edit_instance_window(&w, &svc, &id);
                }
                Err(e) => w.set_error_message(SharedString::from(e.to_string())),
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_edit_component_clicked(move |uid| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
            if let Ok(path) = m.customize(&inst_dir, uid.as_str()) {
                let _ = m.save(&inst_dir);
                let tools_cfg = svc
                    .state
                    .lock()
                    .ok()
                    .map(|g| g.config.tools.clone())
                    .unwrap_or_default();
                svc.rt.spawn_blocking(move || {
                    let _ = crab_launcher::core::tools::open_file_in_text_editor(&path, &tools_cfg);
                });
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_revert_component_clicked(move |uid| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
            if m.revert(&inst_dir, uid.as_str()).is_ok() {
                let _ = m.save(&inst_dir);
                populate_edit_instance_window(&w, &svc, &id);
            }
        });
    }

    // Change Version -> abre seletor de versões do Minecraft (não Install Loader)
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_change_component_version_clicked(move |_| {
            let Some(w) = ew.upgrade() else { return };
            let versions: Vec<SharedString> = svc
                .state
                .lock()
                .map(|g| {
                    g.versions
                        .iter()
                        .map(|v| SharedString::from(&v.id))
                        .collect()
                })
                .unwrap_or_default();
            w.set_available_mc_versions(ModelRc::from(Rc::new(VecModel::from(versions))));
            w.set_show_change_mc_version_dialog(true);
        });
    }
    {
        let main_weak = main_window.as_weak();
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_change_mc_version_confirmed(move |new_ver| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let ver_str = new_ver.to_string();
            if let Ok(mut g) = svc.state.lock()
                && let Some(inst) = g.instances.iter_mut().find(|i| i.id == id)
            {
                inst.minecraft_version = ver_str.clone();
                let inst_dir = svc.paths.instance_dir(&inst.dir_name);
                let m = ComponentManifest::load_or_init(&inst_dir, inst);
                let _ = m.save(&inst_dir);
                let _ = std::fs::write(
                    svc.paths.instance_metadata_file(&inst.dir_name),
                    serde_json::to_string_pretty(inst).unwrap_or_default(),
                );
            }
            populate_edit_instance_window(&w, &svc, &id);
            if let Some(main) = main_weak.upgrade() {
                refresh_main_ui(&main, &svc.state, Some(&id));
            }
        });
    }

    // Screenshots callbacks (grid assíncrono, duplo clique, Copy Image, Copy File, Rename, Delete, Open Folder)
    {
        let weak = edit_window.as_weak();
        let svc_tabs = svc.clone();
        edit_window.on_release_inactive_tab_models(move |page| {
            let Some(w) = weak.upgrade() else { return };
            if page != 6 {
                w.set_screenshots(ModelRc::default());
            }
            if page != 7 {
                w.set_session_logs(ModelRc::default());
                w.set_session_log_lines(ModelRc::default());
            }
            let id = w.get_instance_id().to_string();
            if id.is_empty() {
                return;
            }
            if page == 1 {
                let needs_load = EDIT_MOD_CACHE.with(|cache| cache.borrow().is_none());
                if needs_load && let Some((inst, _)) = find_instance_by_id(&svc_tabs, &id) {
                    refresh_edit_mods_ui(&w, &svc_tabs, &inst);
                }
            } else if matches!(page, 2 | 3 | 4 | 5) {
                let needs_load = EDIT_RESOURCE_CACHE.with(|cache| cache.borrow().is_none());
                if needs_load && let Some((inst, _)) = find_instance_by_id(&svc_tabs, &id) {
                    refresh_edit_resources_ui(&w, &svc_tabs, &inst);
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_refresh_screenshots_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let ew = ew.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let list = tokio::task::spawn_blocking(move || {
                    list_screenshots(&mc_dir)
                        .into_iter()
                        .map(|info| {
                            let thumbnail = image::open(&info.path)
                                .ok()
                                .map(|image| rgba_pixels(image.thumbnail(768, 432).into_rgba8()));
                            (info, thumbnail)
                        })
                        .collect::<Vec<_>>()
                })
                .await
                .unwrap_or_default();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = ew.upgrade()
                        && w.window().is_visible()
                        && w.get_instance_id().as_str() == id
                        && w.get_active_page() == 6
                    {
                        let items: Vec<ScreenshotItem> = list
                            .into_iter()
                            .map(|(s, thumbnail)| ScreenshotItem {
                                file_name: SharedString::from(s.file_name),
                                display_name: SharedString::from(s.display_name),
                                has_thumbnail: thumbnail.is_some(),
                                thumbnail: thumbnail.map(Image::from_rgba8).unwrap_or_default(),
                            })
                            .collect();
                        w.set_screenshots(ModelRc::from(Rc::new(VecModel::from(items))));
                    }
                });
            });
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_screenshot_clicked(move |fname| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let p = screenshots_dir(&svc.paths.instance_game_dir(&inst.dir_name))
                    .join(fname.as_str());
                let _ = open::that(&p);
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_copy_screenshot_image_clicked(move |fname| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let p = screenshots_dir(&svc.paths.instance_game_dir(&inst.dir_name))
                    .join(fname.as_str());
                if copy_image_to_clipboard(&p) {
                    w.set_error_message(SharedString::new());
                    w.set_status_message(localization::message(
                        "Screenshot image copied to clipboard.",
                    ));
                } else {
                    w.set_error_message(localization::message(
                        "Could not copy screenshot image to clipboard.",
                    ));
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_copy_screenshot_file_clicked(move |fname| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let p = screenshots_dir(&svc.paths.instance_game_dir(&inst.dir_name))
                    .join(fname.as_str());
                if copy_file_to_clipboard(&p) {
                    w.set_error_message(SharedString::new());
                    w.set_status_message(localization::message(
                        "Screenshot file copied to clipboard.",
                    ));
                } else {
                    w.set_error_message(localization::message(
                        "Could not copy screenshot file to clipboard.",
                    ));
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_rename_screenshot_clicked(move |old_name, new_stem| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
                match rename_screenshot(&mc_dir, old_name.as_str(), new_stem.as_str()) {
                    Ok(new_path) => {
                        w.set_error_message(SharedString::new());
                        if let Some(new_fname) = new_path.file_name().and_then(|n| n.to_str()) {
                            w.set_selected_screenshot_file(SharedString::from(new_fname));
                        }
                        if let Some(new_stem) = new_path.file_stem().and_then(|s| s.to_str()) {
                            w.set_selected_screenshot_display(SharedString::from(new_stem));
                        }
                        w.set_status_message(localization::message("Screenshot renamed."));
                        w.invoke_refresh_screenshots_clicked();
                    }
                    Err(e) => w.set_error_message(SharedString::from(e.to_string())),
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_delete_screenshot_clicked(move |fname| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
                match delete_screenshot(&mc_dir, fname.as_str()) {
                    Ok(()) => {
                        w.set_selected_screenshot_file(SharedString::new());
                        w.set_selected_screenshot_display(SharedString::new());
                        w.invoke_refresh_screenshots_clicked();
                    }
                    Err(e) => w.set_error_message(SharedString::from(e.to_string())),
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_screenshots_folder_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let dir = screenshots_dir(&svc.paths.instance_game_dir(&inst.dir_name));
                let _ = std::fs::create_dir_all(&dir);
                let _ = open_in_file_manager(&dir);
            }
        });
    }

    // Add to Minecraft.jar / Replace Minecraft.jar / Add Agents / Add Empty / Import Components
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_add_to_mc_jar_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let base_jar = svc.paths.version_jar_file(&inst.minecraft_version);
            let ew = ew.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let Some(src) = pick_file_with_filter(
                        "Add to Minecraft.jar",
                        "JAR/ZIP (*.jar *.zip) | *.jar *.zip",
                    ) else {
                        return Ok(false);
                    };
                    let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
                    m.add_jar_mod(&inst_dir, &src)?;
                    m.save(&inst_dir)?;
                    if base_jar.is_file() {
                        let _ = build_patched_client_jar(&base_jar, &inst_dir, &m);
                    }
                    Ok::<bool, crab_launcher::error::LauncherError>(true)
                })
                .await;
                if let Ok(Ok(true)) = res {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = ew.upgrade() {
                            populate_edit_instance_window(&w, &svc, &id);
                        }
                    });
                }
            });
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_replace_mc_jar_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let ew = ew.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let Some(src) =
                        pick_file_with_filter("Replace Minecraft.jar", "JAR (*.jar) | *.jar")
                    else {
                        return Ok(false);
                    };
                    let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
                    m.replace_minecraft_jar(&inst_dir, &src)?;
                    m.save(&inst_dir)?;
                    Ok::<bool, crab_launcher::error::LauncherError>(true)
                })
                .await;
                if let Ok(Ok(true)) = res {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = ew.upgrade() {
                            populate_edit_instance_window(&w, &svc, &id);
                        }
                    });
                }
            });
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_add_agents_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let ew = ew.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let Some(src) =
                        pick_file_with_filter("Add Java Agent", "Java Agent JAR (*.jar) | *.jar")
                    else {
                        return Ok(false);
                    };
                    let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
                    m.add_java_agent(&inst_dir, &src)?;
                    m.save(&inst_dir)?;
                    Ok::<bool, crab_launcher::error::LauncherError>(true)
                })
                .await;
                if let Ok(Ok(true)) = res {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = ew.upgrade() {
                            populate_edit_instance_window(&w, &svc, &id);
                        }
                    });
                }
            });
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_add_empty_component_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
            let next_n = m.components.len() + 1;
            if m.add_empty_component(&inst_dir, &format!("Custom Component {next_n}"))
                .is_ok()
            {
                let _ = m.save(&inst_dir);
                populate_edit_instance_window(&w, &svc, &id);
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_import_components_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let ew = ew.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let Some(src) =
                        pick_file_with_filter("Import Component JSON", "JSON (*.json) | *.json")
                    else {
                        return Ok(false);
                    };
                    let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
                    m.import_component_json(&inst_dir, &src)?;
                    m.save(&inst_dir)?;
                    Ok::<bool, crab_launcher::error::LauncherError>(true)
                })
                .await;
                if let Ok(Ok(true)) = res {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = ew.upgrade() {
                            populate_edit_instance_window(&w, &svc, &id);
                        }
                    });
                }
            });
        });
    }

    // Logs tab callbacks (histórico por sessão, busca, copiar, exportar, excluir, abrir pasta)
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_refresh_logs_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
            let sessions = list_session_logs(&mc_dir);
            let selected = w.get_selected_log_file();
            let selected_name = sessions
                .iter()
                .find(|session| session.file_name == selected.as_str())
                .or_else(|| sessions.first())
                .map(|s| s.file_name.clone())
                .unwrap_or_default();
            let items: Vec<SessionLogItem> = sessions
                .into_iter()
                .map(|s| SessionLogItem {
                    file_name: SharedString::from(s.file_name),
                    timestamp: SharedString::from(s.timestamp),
                    size_display: SharedString::from(format_bytes(s.size_bytes)),
                })
                .collect();
            w.set_session_logs(ModelRc::from(Rc::new(VecModel::from(items))));
            if !selected_name.is_empty() {
                w.set_selected_log_file(SharedString::from(&selected_name));
                w.invoke_select_log_file(SharedString::from(&selected_name));
            } else {
                w.set_selected_log_file(SharedString::new());
                w.set_session_log_lines(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_select_log_file(move |fname| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let path = logs_dir(&svc.paths.instance_game_dir(&inst.dir_name)).join(fname.as_str());
            let q = w.get_log_search_query().to_string();
            let lines: Vec<SessionLogLine> = read_log_lines(&path, &q)
                .into_iter()
                .map(|l| SessionLogLine {
                    text: SharedString::from(l.text),
                    level: SharedString::from(l.level),
                })
                .collect();
            w.set_session_log_lines(ModelRc::from(Rc::new(VecModel::from(lines))));
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_copy_log_clicked(move |fname| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let path =
                    logs_dir(&svc.paths.instance_game_dir(&inst.dir_name)).join(fname.as_str());
                if let Ok(content) = std::fs::read_to_string(&path)
                    && let Ok(mut cb) = arboard::Clipboard::new()
                {
                    let _ = cb.set_text(content);
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_export_log_clicked(move |fname| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let src =
                    logs_dir(&svc.paths.instance_game_dir(&inst.dir_name)).join(fname.as_str());
                let rt = svc.rt.clone();
                rt.spawn(async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        let title = localization::message("Export Log");
                        let default_name = src.file_name().and_then(|n| n.to_str());
                        let dst = crab_launcher::platform::pick_save_file(
                            title.as_str(),
                            "Log files (*.log *.txt)",
                            &["log", "txt"],
                            default_name,
                        )
                        .ok()
                        .flatten()?;
                        std::fs::copy(&src, &dst).ok()?;
                        Some(())
                    })
                    .await;
                });
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_delete_log_clicked(move |fname| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let mc_dir = svc.paths.instance_game_dir(&inst.dir_name);
                match delete_session_log(&mc_dir, fname.as_str()) {
                    Ok(()) => w.invoke_refresh_logs_clicked(),
                    Err(e) => w.set_error_message(SharedString::from(e.to_string())),
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_logs_folder_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            if let Some((inst, _)) = find_instance_by_id(&svc, &id) {
                let dir = logs_dir(&svc.paths.instance_game_dir(&inst.dir_name));
                let _ = std::fs::create_dir_all(&dir);
                let _ = open_in_file_manager(&dir);
            }
        });
    }

    // Open Libraries / Download All
    {
        let svc = svc.clone();
        edit_window.on_open_libraries_folder_clicked(move || {
            let dir = svc.paths.libraries_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = open_in_file_manager(&dir);
        });
    }
    {
        let main_weak = main_window.as_weak();
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_download_all_clicked(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            start_instance_installation(&main_weak, &svc, id);
        });
    }
}

fn sync_settings_icon_packs_ui(win: &SettingsWindow, svc: &Services) {
    let active_id = svc
        .state
        .lock()
        .map(|g| g.config.appearance.icon_pack_id.clone())
        .unwrap_or_else(|_| DEFAULT_ICON_PACK_ID.to_string());
    let icon_packs_dir = svc.paths.icon_packs_dir();
    let packs = discover_icon_packs(&icon_packs_dir);
    let active_label = packs
        .iter()
        .find(|p| p.id == active_id)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| active_id.clone());
    let dropdown_opts: Vec<DropdownOption> = packs
        .iter()
        .map(|p| {
            let cube = icon_pack_ui::load_pack_cube_icon(&p.id, &icon_packs_dir);
            DropdownOption {
                id: SharedString::from(&p.id),
                label: SharedString::from(&p.name),
                detail: SharedString::from(&p.author),
                enabled: true,
                has_icon: cube.is_some(),
                icon: cube.unwrap_or_default(),
            }
        })
        .collect();
    let items: Vec<IconPackItem> = packs
        .into_iter()
        .map(|p| IconPackItem {
            is_active: p.id == active_id,
            id: SharedString::from(p.id),
            name: SharedString::from(p.name),
            author: SharedString::from(p.author),
        })
        .collect();
    win.set_active_icon_pack_id(SharedString::from(&active_id));
    win.set_active_icon_pack_label(SharedString::from(active_label));
    win.set_icon_packs(ModelRc::from(Rc::new(VecModel::from(items))));
    win.set_icon_pack_dropdown_options(ModelRc::from(Rc::new(VecModel::from(dropdown_opts))));
}

/// Discovers icon packs on a background worker thread so opening Settings never stalls
/// the UI thread with synchronous directory scans or image decoding, then updates the model.
fn sync_settings_icon_packs_ui_async(win: &SettingsWindow, svc: &Services) {
    let weak = win.as_weak();
    let dir = svc.paths.icon_packs_dir();
    let active_id = svc
        .state
        .lock()
        .map(|g| g.config.appearance.icon_pack_id.clone())
        .unwrap_or_else(|_| DEFAULT_ICON_PACK_ID.to_string());
    win.set_active_icon_pack_id(SharedString::from(&active_id));
    svc.rt.clone().spawn_blocking(move || {
        let packs = discover_icon_packs(&dir);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(win) = weak.upgrade() else { return };
            if !win.get_content_mounted() {
                return;
            }
            let active_label = packs
                .iter()
                .find(|p| p.id == active_id)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| active_id.clone());
            let dropdown_opts: Vec<DropdownOption> = packs
                .iter()
                .map(|p| {
                    let cube = icon_pack_ui::load_pack_cube_icon(&p.id, &dir);
                    DropdownOption {
                        id: SharedString::from(&p.id),
                        label: SharedString::from(&p.name),
                        detail: SharedString::from(&p.author),
                        enabled: true,
                        has_icon: cube.is_some(),
                        icon: cube.unwrap_or_default(),
                    }
                })
                .collect();
            let items: Vec<IconPackItem> = packs
                .into_iter()
                .map(|p| IconPackItem {
                    is_active: p.id == active_id,
                    id: SharedString::from(p.id),
                    name: SharedString::from(p.name),
                    author: SharedString::from(p.author),
                })
                .collect();
            win.set_active_icon_pack_id(SharedString::from(&active_id));
            win.set_active_icon_pack_label(SharedString::from(active_label));
            win.set_icon_packs(ModelRc::from(Rc::new(VecModel::from(items))));
            win.set_icon_pack_dropdown_options(ModelRc::from(Rc::new(VecModel::from(
                dropdown_opts,
            ))));
        });
    });
}

async fn publish_account_change(
    svc: Services,
    main: Weak<MainWindow>,
    settings: Weak<SettingsWindow>,
    result: crab_launcher::error::Result<String>,
) {
    let message = result.unwrap_or_else(|error| error.to_string());
    reload_account_state(&svc).await;
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(win) = settings.upgrade() {
            win.set_accounts_error_message(message.into());
            sync_settings_accounts_ui(&win, &svc);
        }
        if let Some(win) = main.upgrade() {
            update_active_account_label(&win, &svc.state);
        }
    });
}

async fn reload_account_state(svc: &Services) {
    svc.account_manager
        .publish_snapshot(|accounts, avatars| {
            if let Ok(mut state) = svc.state.lock() {
                state.accounts = accounts;
                state.account_avatars = avatars;
            }
        })
        .await;
}

fn update_account_avatar_views(svc: Services, main: Option<Weak<MainWindow>>) {
    let settings = svc.settings_window();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(win) = main.as_ref().and_then(Weak::upgrade) {
            update_active_account_label(&win, &svc.state);
        }
        if let Some(win) = settings.upgrade().filter(|win| win.window().is_visible()) {
            sync_settings_accounts_ui(&win, &svc);
        }
        SETUP_WIN.with(|cell| {
            if let Some(win) = cell.borrow().as_ref().and_then(Weak::upgrade)
                && let Ok(state) = svc.state.lock()
            {
                win.set_accounts(account_items(&state));
            }
        });
        LAUNCH_OFFLINE_WIN.with(|cell| {
            if let Some(win) = cell
                .borrow()
                .as_ref()
                .and_then(Weak::upgrade)
                .filter(|win| win.window().is_visible())
            {
                sync_launch_offline_window(&win, &svc.state, None);
            }
        });
    });
}

async fn resolve_launch_account(
    svc: &Services,
    main: &Weak<MainWindow>,
    account_id: Option<&str>,
) -> Result<LaunchCredentials> {
    let result = svc
        .account_manager
        .resolve_account_credentials(account_id)
        .await;
    let feedback = result
        .as_ref()
        .err()
        .map(ToString::to_string)
        .unwrap_or_default();
    publish_account_change(
        svc.clone(),
        main.clone(),
        svc.settings_window(),
        Ok(feedback),
    )
    .await;
    result
}

fn account_avatar(state: &AppState, account: &MinecraftAccount) -> Image {
    use crab_launcher::core::auth::minecraft::{AVATAR_BYTES, AVATAR_SIZE};
    state
        .account_avatars
        .get(&account.id)
        .filter(|pixels| pixels.len() == AVATAR_BYTES)
        .map(|pixels| {
            Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
                pixels,
                AVATAR_SIZE,
                AVATAR_SIZE,
            ))
        })
        .unwrap_or_default()
}

fn account_items(state: &AppState) -> ModelRc<AccountItem> {
    let items: Vec<AccountItem> = state
        .accounts
        .iter()
        .map(|a| AccountItem {
            id: SharedString::from(&a.id),
            username: SharedString::from(&a.username),
            kind: SharedString::from(a.kind.label()),
            status: SharedString::from(
                if a.status == crab_launcher::core::auth::account::AccountStatus::Authenticated
                    && a.is_token_expired()
                {
                    "Refresh needed"
                } else {
                    a.status.label()
                },
            ),
            is_default: a.is_default,
            avatar: account_avatar(state, a),
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn sync_settings_accounts_ui(win: &SettingsWindow, svc: &Services) {
    let Ok(guard) = svc.state.lock() else {
        return;
    };
    win.set_accounts(account_items(&guard));
    if let Some(default_acc) = guard.accounts.iter().find(|a| a.is_default) {
        let avatar = account_avatar(&guard, default_acc);
        let has_avatar = guard
            .account_avatars
            .get(&default_acc.id)
            .is_some_and(|p| p.len() == crab_launcher::core::auth::minecraft::AVATAR_BYTES);
        win.set_default_account_avatar(avatar);
        win.set_default_account_has_avatar(has_avatar);
        win.set_default_account_is_offline(
            default_acc.kind == crab_launcher::core::auth::account::AccountKind::Offline,
        );
    } else {
        win.set_default_account_avatar(Image::default());
        win.set_default_account_has_avatar(false);
        win.set_default_account_is_offline(false);
    }
    let selected_id = win.get_selected_account_id().to_string();
    if let Some(selected) = guard.accounts.iter().find(|a| a.id == selected_id) {
        let is_offline = selected.kind == crab_launcher::core::auth::account::AccountKind::Offline;
        win.set_selected_account_can_manage_skins(
            is_offline || crab_launcher::core::auth::skins::is_valid_microsoft_account(selected),
        );
        win.set_selected_account_is_offline(is_offline);
    } else {
        win.set_selected_account_id(SharedString::new());
        win.set_selected_account_can_manage_skins(false);
        win.set_selected_account_is_offline(false);
    }
}

fn populate_change_version_rows(
    cv_win: &ChangeVersionWindow,
    svc: &Services,
    cached_loader_rows: &[ChangeVersionRow],
) {
    let uid = cv_win.get_component_uid().to_string();
    let installed = cv_win.get_installed_version().to_string();
    let q = cv_win.get_search_query().to_string().to_lowercase();

    let rows: Vec<ChangeVersionRow> = if uid == "net.minecraft" {
        let show_rel = cv_win.get_filter_releases();
        let show_snap = cv_win.get_filter_snapshots();
        let show_betas = cv_win.get_filter_betas();
        let show_alphas = cv_win.get_filter_alphas();
        svc.state
            .lock()
            .map(|g| {
                g.versions
                    .iter()
                    .filter(|v| match v.version_type {
                        VersionType::Release => show_rel,
                        VersionType::Snapshot => show_snap,
                        VersionType::OldBeta => show_betas,
                        VersionType::OldAlpha => show_alphas,
                        VersionType::Unknown => false,
                    })
                    .filter(|v| q.is_empty() || v.id.to_lowercase().contains(&q))
                    .map(|v| ChangeVersionRow {
                        version: SharedString::from(&v.id),
                        version_type: localization::message(v.version_type.label()),
                        released: SharedString::from(v.formatted_release_date()),
                        is_installed: v.id == installed,
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else if uid == "org.lwjgl" {
        [
            "Auto",
            "3.3.3",
            "3.3.2",
            "3.3.1",
            "3.2.2",
            "2.9.4-nightly-20150209",
        ]
        .into_iter()
        .filter(|v| q.is_empty() || v.to_lowercase().contains(&q))
        .map(|v| ChangeVersionRow {
            version: SharedString::from(v),
            version_type: SharedString::from("Library"),
            released: SharedString::new(),
            is_installed: v == installed,
        })
        .collect()
    } else {
        let show_exp = cv_win.get_filter_experimental();
        cached_loader_rows
            .iter()
            .filter(|r| show_exp || r.version_type.as_str() != "Experimental")
            .filter(|r| q.is_empty() || r.version.to_lowercase().contains(&q))
            .cloned()
            .collect()
    };

    cv_win.set_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
}

#[allow(clippy::too_many_arguments)]
fn wire_rename_change_version_and_settings_accounts(
    main_window: &MainWindow,
    settings_window: &Rc<SettingsWindow>,
    edit_window: &Rc<EditInstanceWindow>,
    cv_window: &Rc<ChangeVersionWindow>,
    remove_account_window: &Rc<RemoveAccountWindow>,
    theme_broadcaster: &ThemeBroadcaster,
    svc: &Services,
) {
    // Account Selector Mouse Scroll (circular, com cooldown contra jitter)
    {
        let main_weak = main_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        let last_scroll = Rc::new(std::cell::Cell::new(Option::<Instant>::None));
        main_window.on_cycle_account(move |delta| {
            if delta == 0 {
                return;
            }
            let now = Instant::now();
            if let Some(prev) = last_scroll.get()
                && now.duration_since(prev) < Duration::from_millis(140)
            {
                return;
            }
            last_scroll.set(Some(now));
            let next_id = svc.state.lock().ok().and_then(|g| {
                let len = g.accounts.len();
                if len <= 1 {
                    return None;
                }
                let cur = g.accounts.iter().position(|a| a.is_default).unwrap_or(0) as isize;
                let step = if delta > 0 { 1isize } else { -1isize };
                let target = (cur + step).rem_euclid(len as isize) as usize;
                g.accounts.get(target).map(|a| a.id.clone())
            });
            let Some(account_id) = next_id else { return };
            if let Ok(mut g) = svc.state.lock() {
                for a in &mut g.accounts {
                    a.is_default = a.id == account_id;
                }
            }
            if let Some(main) = main_weak.upgrade() {
                update_active_account_label(&main, &svc.state);
                main.invoke_focus_shortcuts();
            }
            if let Some(sw) = sw_weak.upgrade() {
                sync_settings_accounts_ui(&sw, &svc);
            }
            let svc_bg = svc.clone();
            svc.rt.spawn(async move {
                let _ = svc_bg
                    .account_manager
                    .set_default_account(&account_id)
                    .await;
            });
        });
    }
    // 0. Account Shortcuts (Ctrl+1..9, Ctrl+0 -> 1ª..10ª conta)
    {
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_select_account_by_index(move |idx| {
            if idx < 0 {
                return;
            }
            let acc_id_opt = svc
                .state
                .lock()
                .ok()
                .and_then(|g| g.accounts.get(idx as usize).map(|a| a.id.clone()));
            if let (Some(acc_id), Some(main)) = (acc_id_opt, main_weak.upgrade()) {
                main.invoke_select_account(SharedString::from(acc_id));
                main.invoke_focus_shortcuts();
            }
        });
    }

    // 0B. RemoveAccountWindow (confirmação unificada para AccountsWindow e Settings -> Accounts)
    {
        let raw_open = Rc::downgrade(remove_account_window);
        let sw_open = settings_window.as_weak();
        let svc_open = svc.clone();
        let open_remove_dialog = move |account_id: SharedString| {
            let Some(raw_open) = raw_open.upgrade() else {
                return;
            };
            let aid = account_id.to_string();
            let info = svc_open.state.lock().ok().and_then(|g| {
                g.accounts.iter().find(|a| a.id == aid).map(|a| {
                    (
                        a.id.clone(),
                        a.username.clone(),
                        a.kind.label(),
                        account_avatar(&g, a),
                    )
                })
            });
            if let Some((id, username, kind_label, avatar)) = info {
                raw_open.set_account_id(SharedString::from(id));
                raw_open.set_account_username(SharedString::from(username));
                raw_open.set_account_type(SharedString::from(kind_label));
                raw_open.set_account_avatar(avatar);
                match sw_open.upgrade() {
                    Some(sw) => {
                        window_positioning::show_modal_over(
                            raw_open.window(),
                            sw.window(),
                            420.0,
                            224.0,
                        );
                    }
                    _ => {
                        let _ = raw_open.show();
                    }
                }
            }
        };
        settings_window.on_remove_account_clicked(move |id| {
            open_remove_dialog(id);
        });
    }
    {
        let raw = Rc::downgrade(remove_account_window);
        remove_account_window.on_cancel_clicked(move || {
            let Some(raw) = raw.upgrade() else { return };
            window_sizes::hide(raw.window());
        });
    }
    {
        let raw = Rc::downgrade(remove_account_window);
        let main_weak = main_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        remove_account_window.on_confirm_remove(move |account_id| {
            let Some(raw) = raw.upgrade() else { return };
            window_sizes::hide(raw.window());
            let aid = account_id.to_string();
            let main_weak = main_weak.clone();
            let sw_weak = sw_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let result = svc.account_manager.remove_account(&aid).await;
                publish_account_change(svc, main_weak, sw_weak, result.map(|_| String::new()))
                    .await;
            });
        });
    }
    // 1. Renomeação inline (F2, menu de contexto ou clique no nome da barra lateral).
    // Respeita RenameFolderPolicy (Ask / Always / Never), preservando sempre o ID interno.
    {
        let main_weak = main_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        main_window.on_rename_instance_committed(move |id, new_name| {
            let id_str = id.to_string();
            let name_str = new_name.trim().to_string();
            if name_str.is_empty() {
                return;
            }
            if let Err(err) = validate_instance_name(&name_str) {
                if let Some(main) = main_weak.upgrade() {
                    apply_main_status(&main, err.to_string());
                }
                return;
            }
            let (is_running, policy, old_name, old_dir) = svc
                .state
                .lock()
                .ok()
                .map(|g| {
                    let running = g.running_instances.contains(&id_str);
                    let pol = g.config.general.rename_folder_policy;
                    let (oname, odir) = g
                        .instances
                        .iter()
                        .find(|i| i.id == id_str)
                        .map(|i| (i.name.clone(), i.dir_name.clone()))
                        .unwrap_or_default();
                    (running, pol, oname, odir)
                })
                .unwrap_or((
                    false,
                    crab_launcher::core::config::RenameFolderPolicy::Never,
                    String::new(),
                    String::new(),
                ));

            if old_name == name_str {
                return;
            }
            if is_running {
                if let Some(main) = main_weak.upgrade() {
                    apply_main_status(
                        &main,
                        "Cannot rename an instance while it is running. Stop the game first.",
                    );
                }
                return;
            }

            if policy == crab_launcher::core::config::RenameFolderPolicy::Ask {
                let target_dir = crab_launcher::core::instance::sanitize_dir_name(&name_str);
                if target_dir != old_dir {
                    RENAME_FOLDER_WIN.with(|cell| {
                        if let Some(rfc) = cell.borrow().as_ref().and_then(|w| w.upgrade()) {
                            rfc.set_instance_id(SharedString::from(&id_str));
                            rfc.set_old_name(SharedString::from(&old_name));
                            rfc.set_new_name(SharedString::from(&name_str));
                            rfc.set_current_folder(SharedString::from(&old_dir));
                            rfc.set_target_folder(SharedString::from(&target_dir));
                            if let Some(main) = main_weak.upgrade() {
                                center_window_over(rfc.window(), main.window());
                            }
                            let _ = rfc.show();
                        }
                    });
                    return;
                }
            }

            let rename_folder = policy == crab_launcher::core::config::RenameFolderPolicy::Always;
            let main_weak = main_weak.clone();
            let edit_weak = edit_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                match svc
                    .instance_manager
                    .rename_instance_with_folder(&id_str, &name_str, rename_folder)
                    .await
                {
                    Ok(updated) => {
                        let new_display = updated.name.clone();
                        if let Ok(mut g) = svc.state.lock()
                            && let Some(item) = g.instances.iter_mut().find(|i| i.id == id_str) {
                                *item = updated;
                            }
                        let state = svc.state.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(main) = main_weak.upgrade() {
                                refresh_main_ui(&main, &state, Some(&id_str));
                            }
                            if let Some(ew) = edit_weak.upgrade()
                                && ew.get_instance_id().as_str() == id_str {
                                    ew.set_instance_name(SharedString::from(&new_display));
                                }
                        });
                    }
                    Err(e) => {
                        let msg = format!("Rename failed: {e}");
                        tracing::error!(instance_id = %id_str, error = %e, "Instance rename failed");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(main) = main_weak.upgrade() {
                                apply_main_status(&main, msg);
                            }
                        });
                    }
                }
            });
        });
    }

    // 2. Settings -> Accounts tab (reutiliza AccountManager e sincroniza com MainWindow & AccountsWindow)
    {
        let main_weak = main_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_refresh_accounts_clicked(move || {
            let Some(sw) = sw_weak.upgrade() else { return };
            let selected = sw.get_selected_account_id().to_string();
            sw.set_accounts_error_message(SharedString::new());
            sw.set_accounts_refreshing(true);
            let (svc, main, settings) = (svc.clone(), main_weak.clone(), sw_weak.clone());
            svc.rt.clone().spawn(async move {
                let result =
                    svc.account_manager.refresh_accounts(&selected).await.map(
                        |errors| match errors.as_slice() {
                            [] => String::new(),
                            [error] => error.clone(),
                            [first, rest @ ..] => format!(
                                "{first} ({} other accounts could not be refreshed.)",
                                rest.len()
                            ),
                        },
                    );
                let refresh_window = settings.clone();
                publish_account_change(svc, main, settings, result).await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(window) = refresh_window.upgrade() {
                        window.set_accounts_refreshing(false);
                    }
                });
            });
        });
    }
    {
        let main_weak = main_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_add_offline_account_clicked(move |username| {
            let uname = username.to_string();
            let main_weak = main_weak.clone();
            let sw_weak = sw_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                match svc.account_manager.create_offline_account(&uname).await {
                    Ok(_) => {
                        reload_account_state(&svc).await;
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(sw) = sw_weak.upgrade() {
                                sw.set_accounts_error_message(SharedString::new());
                                sync_settings_accounts_ui(&sw, &svc);
                            }
                            if let Some(main) = main_weak.upgrade() {
                                refresh_main_ui(&main, &svc.state, None);
                            }
                        });
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(sw) = sw_weak.upgrade() {
                                sw.set_accounts_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }
    {
        let main_weak = main_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_set_default_account_clicked(move |acc_id| {
            let id = acc_id.to_string();
            let main_weak = main_weak.clone();
            let sw_weak = sw_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let result = svc.account_manager.set_default_account(&id).await;
                publish_account_change(svc, main_weak, sw_weak, result.map(|_| String::new()))
                    .await;
            });
        });
    }
    {
        let main_weak = main_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_no_default_account_clicked(move || {
            let (svc, main, settings) = (svc.clone(), main_weak.clone(), sw_weak.clone());
            svc.rt.clone().spawn(async move {
                let result = svc.account_manager.set_default_account("").await;
                publish_account_change(svc, main, settings, result.map(|_| String::new())).await;
            });
        });
    }

    // 2C. Settings -> Appearance -> Visual Effects & Wallpaper + Window Customization (Click & Apply imediato)
    {
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        settings_window.on_visual_effects_changed(
            move |ui_anim, blur_fx, glass_ov, hover_out, hover_grad, wallpapers, opacity_text| {
                let opacity = opacity_text.trim().parse::<u32>().unwrap_or(100).min(100);
                broadcaster.apply_visual_effects(
                    ui_anim, blur_fx, glass_ov, hover_out, hover_grad, wallpapers, opacity,
                );
                let cfg_opt = svc.state.lock().ok().map(|mut g| {
                    g.config.appearance.enable_ui_animations = ui_anim;
                    g.config.appearance.enable_blur_effects = blur_fx;
                    g.config.appearance.enable_glass_overlays = glass_ov;
                    g.config.appearance.enable_hover_outlines = hover_out;
                    g.config.appearance.enable_hover_gradients = hover_grad;
                    g.config.appearance.enable_theme_wallpapers = wallpapers;
                    g.config.appearance.wallpaper_opacity = opacity;
                    g.config.clone()
                });
                if let Some(cfg) = cfg_opt {
                    let paths = svc.paths.clone();
                    let rt = svc.rt.clone();
                    rt.spawn(async move {
                        let _ = save_config(&paths, &cfg).await;
                    });
                }
            },
        );
    }
    {
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_custom_launcher_decorations_toggled(move |enabled| {
            let cfg_opt = svc.state.lock().ok().map(|mut g| {
                g.config.appearance.custom_launcher_decorations = enabled;
                g.config.clone()
            });
            if let Some(cfg) = cfg_opt {
                let paths = svc.paths.clone();
                let rt = svc.rt.clone();
                rt.spawn(async move {
                    let _ = save_config(&paths, &cfg).await;
                });
            }
            if let Some(sw) = sw_weak.upgrade() {
                show_restart_required_dialog(
                    sw.window(),
                    "Restart Required",
                    "Changes to custom launcher title bars will take effect after restarting CrabMC.",
                );
            }
        });
    }
    {
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        settings_window.on_tooltips_prefs_changed(move |enabled, rounded| {
            broadcaster.apply_tooltips_prefs(enabled, rounded);
            let cfg_opt = svc.state.lock().ok().map(|mut g| {
                g.config.appearance.enable_tooltips = enabled;
                g.config.appearance.tooltips_rounded_corners = rounded;
                g.config.clone()
            });
            if let Some(cfg) = cfg_opt {
                let paths = svc.paths.clone();
                let rt = svc.rt.clone();
                rt.spawn(async move {
                    let _ = save_config(&paths, &cfg).await;
                });
            }
        });
    }
    {
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        settings_window.on_status_bar_prefs_changed(
            move |show_instance_info, show_playtime, show_last_played| {
                if let Some(main) = broadcaster
                    .inner
                    .borrow()
                    .main
                    .as_ref()
                    .and_then(|w| w.upgrade())
                {
                    main.set_status_bar_show_instance_info(show_instance_info);
                    main.set_status_bar_show_playtime(show_playtime);
                    main.set_status_bar_show_last_played(show_last_played);
                }
                let cfg_opt = svc.state.lock().ok().map(|mut g| {
                    g.config.appearance.status_bar_show_instance_info = show_instance_info;
                    g.config.appearance.status_bar_show_playtime = show_playtime;
                    g.config.appearance.status_bar_show_last_played = show_last_played;
                    g.config.clone()
                });
                if let Some(cfg) = cfg_opt {
                    let paths = svc.paths.clone();
                    let rt = svc.rt.clone();
                    rt.spawn(async move {
                        let _ = save_config(&paths, &cfg).await;
                    });
                }
            },
        );
    }
    {
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_custom_launcher_decorations_toggled(move |enabled| {
            let cfg_opt = svc.state.lock().ok().map(|mut g| {
                g.config.appearance.custom_launcher_decorations = enabled;
                g.config.clone()
            });
            if let Some(cfg) = cfg_opt {
                let paths = svc.paths.clone();
                let rt = svc.rt.clone();
                rt.spawn(async move {
                    let _ = save_config(&paths, &cfg).await;
                });
            }
            if let Some(sw) = sw_weak.upgrade() {
                show_restart_required_dialog(
                    sw.window(),
                    "Restart Required",
                    "Changes to custom launcher title bars will take effect after restarting CrabMC.",
                );
            }
        });
    }
    {
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        settings_window.on_context_menu_prefs_changed(
            move |show_icons, show_shortcuts, rounded| {
                broadcaster.apply_context_menu_prefs(show_icons, show_shortcuts, rounded);
                let cfg_opt = svc.state.lock().ok().map(|mut g| {
                    g.config.appearance.show_context_menu_icons = show_icons;
                    g.config.appearance.show_context_menu_shortcuts = show_shortcuts;
                    g.config.appearance.context_menu_rounded_corners = rounded;
                    g.config.clone()
                });
                if let Some(cfg) = cfg_opt {
                    let paths = svc.paths.clone();
                    let rt = svc.rt.clone();
                    rt.spawn(async move {
                        let _ = save_config(&paths, &cfg).await;
                    });
                }
            },
        );
    }
    {
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_custom_launcher_decorations_toggled(move |enabled| {
            let cfg_opt = svc.state.lock().ok().map(|mut g| {
                g.config.appearance.custom_launcher_decorations = enabled;
                g.config.clone()
            });
            if let Some(cfg) = cfg_opt {
                let paths = svc.paths.clone();
                let rt = svc.rt.clone();
                rt.spawn(async move {
                    let _ = save_config(&paths, &cfg).await;
                });
            }
            if let Some(sw) = sw_weak.upgrade() {
                show_restart_required_dialog(
                    sw.window(),
                    "Restart Required",
                    "Changes to custom launcher title bars will take effect after restarting CrabMC.",
                );
            }
        });
    }
    {
        let sw_weak = settings_window.as_weak();
        let rt = svc.rt.clone();
        settings_window.on_browse_native_lib(move |kind| {
            let sw = sw_weak.clone();
            let kind_str = kind.to_string();
            rt.spawn_blocking(move || {
                let (title, exts): (&str, &[&str]) = if cfg!(target_os = "windows") {
                    match kind_str.as_str() {
                        "glfw" => ("Select GLFW Library (glfw3.dll)", &["dll"]),
                        "openal" => ("Select OpenAL Library (OpenAL32.dll)", &["dll"]),
                        _ => ("Select SDL Library (SDL3.dll / SDL2.dll)", &["dll"]),
                    }
                } else {
                    match kind_str.as_str() {
                        "glfw" => ("Select GLFW Shared Library (libglfw.so)", &["so"]),
                        "openal" => ("Select OpenAL Shared Library (libopenal.so)", &["so"]),
                        _ => (
                            "Select SDL Shared Library (libSDL3.so / libSDL2.so)",
                            &["so"],
                        ),
                    }
                };
                if let Ok(Some(path)) =
                    crab_launcher::platform::pick_open_file(title, "Shared Libraries", exts)
                {
                    let path_str = path.to_string_lossy().into_owned();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = sw.upgrade() {
                            match kind_str.as_str() {
                                "glfw" => w.set_system_glfw_path(SharedString::from(path_str)),
                                "openal" => w.set_system_openal_path(SharedString::from(path_str)),
                                _ => w.set_system_sdl_path(SharedString::from(path_str)),
                            }
                            w.set_has_unsaved_changes(true);
                        }
                    });
                }
            });
        });
    }
    {
        let svc = svc.clone();
        settings_window.on_window_customization_changed(move |custom_title, custom_icon| {
            let cfg_opt = svc.state.lock().ok().map(|mut g| {
                g.config.appearance.use_custom_mc_window_title = custom_title;
                g.config.appearance.use_instance_icon_as_window_icon = custom_icon;
                g.config.clone()
            });
            if let Some(cfg) = cfg_opt {
                let paths = svc.paths.clone();
                let rt = svc.rt.clone();
                rt.spawn(async move {
                    let _ = save_config(&paths, &cfg).await;
                });
            }
        });
    }

    // 2B. Settings -> Appearance -> Icons (Icon Packs: Lucide, Lucide Dark, Phosphor, Tabler, Fluent, custom ZIPs)
    {
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_refresh_icon_packs_clicked(move || {
            icon_pack_ui::clear_icon_cache();
            if let Some(sw) = sw_weak.upgrade() {
                sync_settings_icon_packs_ui(&sw, &svc);
            }
        });
    }
    {
        let sw_weak = settings_window.as_weak();
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        settings_window.on_icon_pack_selected(move |pack_id| {
            let pid = pack_id.to_string();
            let cfg_opt = svc.state.lock().ok().map(|mut g| {
                g.config.appearance.icon_pack_id = pid.clone();
                g.config.clone()
            });
            broadcaster.apply_icon_pack(&pid);
            if let Some(sw) = sw_weak.upgrade() {
                sw.set_error_message(SharedString::new());
                sync_settings_icon_packs_ui(&sw, &svc);
            }
            if let Some(cfg) = cfg_opt {
                let paths = svc.paths.clone();
                let sw_err = sw_weak.clone();
                let rt = svc.rt.clone();
                rt.spawn(async move {
                    if let Err(error) = save_config(&paths, &cfg).await {
                        let _ = sw_err.upgrade_in_event_loop(move |window| {
                            window.set_error_message(
                                format!("Could not save the icon pack preference: {error}").into(),
                            );
                        });
                    }
                });
            }
        });
    }
    {
        let sw_weak = settings_window.as_weak();
        settings_window.on_reset_icon_pack_clicked(move || {
            if let Some(sw) = sw_weak.upgrade() {
                sw.invoke_icon_pack_selected(SharedString::from(DEFAULT_ICON_PACK_ID));
            }
        });
    }
    {
        let svc = svc.clone();
        settings_window.on_open_icon_packs_folder_clicked(move || {
            let dir = svc.paths.icon_packs_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = open_in_file_manager(&dir);
        });
    }
    {
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_import_icon_pack_clicked(move || {
            let dest_dir = svc.paths.icon_packs_dir();
            let sw_weak = sw_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let Some(src) =
                        pick_file_with_filter("Import Icon Pack ZIP", "ZIP (*.zip) | *.zip")
                    else {
                        return Ok(None);
                    };
                    let name = src
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("icon-pack.zip")
                        .to_string();
                    import_icon_pack_zip(&src, &dest_dir).map(|_| Some(name))
                })
                .await;
                match res {
                    Ok(Ok(Some(name))) => {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(sw) = sw_weak.upgrade() {
                                sync_settings_icon_packs_ui(&sw, &svc);
                                sw.set_error_message(SharedString::new());
                                sw.set_status_message(localization::template(
                                    "Imported icon pack: {0}",
                                    &[&name],
                                ));
                            }
                        });
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(err)) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(sw) = sw_weak.upgrade() {
                                sw.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(sw) = sw_weak.upgrade() {
                                sw.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }

    // 3. Universal ChangeVersionWindow (Minecraft, LWJGL, Fabric, Forge, NeoForge)
    let cv_loader_cache: Arc<Mutex<Vec<ChangeVersionRow>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let ew = edit_window.as_weak();
        let cv = Rc::downgrade(cv_window);
        let cache = cv_loader_cache.clone();
        let svc = svc.clone();
        edit_window.on_change_component_version_clicked(move |uid| {
            let Some(cv) = cv.upgrade() else { return };
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let manifest = ComponentManifest::load_or_init(&inst_dir, &inst);
            let Some(comp) = manifest.components.iter().find(|c| c.uid == uid.as_str()) else {
                return;
            };
            let uid_str = comp.uid.clone();
            let is_mc = uid_str == "net.minecraft";
            let is_loader = uid_str.starts_with("loader.");

            cv.set_instance_id(SharedString::from(&inst.id));
            cv.set_component_uid(SharedString::from(&uid_str));
            cv.set_component_name(SharedString::from(&comp.name));
            cv.set_installed_version(SharedString::from(&comp.version));
            cv.set_selected_version(SharedString::from(&comp.version));
            cv.set_search_query(SharedString::new());
            cv.set_show_mc_filters(is_mc);
            cv.set_show_loader_filter(is_loader);
            cv.set_error_message(SharedString::new());
            cv.set_conflict_warning(SharedString::from(
                if is_mc && inst.modloader_spec.is_some() {
                    "Warning: Changing Minecraft version may require updating or reinstalling your modloader and mods."
                } else {
                    ""
                },
            ));
            window_positioning::show_modal_over(cv.window(), w.window(), 560.0, 520.0);

            if is_loader {
                let kind = match uid_str.as_str() {
                    "loader.fabric" => Some(ModloaderKind::Fabric),
                    "loader.forge" => Some(ModloaderKind::Forge),
                    "loader.neoforge" => Some(ModloaderKind::NeoForge),
                    "loader.quilt" => Some(ModloaderKind::Quilt),
                    "loader.liteloader" => Some(ModloaderKind::LiteLoader),
                    _ => None,
                };
                if let Some(k) = kind {
                    cv.set_is_loading(true);
                    let cv_weak = cv.as_weak();
                    let cache = cache.clone();
                    let client = svc.http_client.clone();
                    let mc_ver = inst.minecraft_version.clone();
                    let installed = comp.version.clone();
                    let svc_c = svc.clone();
                    let rt = svc.rt.clone();
                    rt.spawn(async move {
                        let res = fetch_loader_versions(&client, k, &mc_ver).await;
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(cw) = cv_weak.upgrade() else { return };
                            cw.set_is_loading(false);
                            match res {
                                Ok(list) => {
                                    let rows: Vec<ChangeVersionRow> = list
                                        .into_iter()
                                        .map(|v| ChangeVersionRow {
                                            is_installed: v.version == installed,
                                            version: SharedString::from(v.version),
                                            version_type: SharedString::from(if v.recommended {
                                                "Recommended"
                                            } else if v.stable {
                                                "Stable"
                                            } else {
                                                "Experimental"
                                            }),
                                            released: SharedString::new(),
                                        })
                                        .collect();
                                    if let Ok(mut g) = cache.lock() {
                                        *g = rows.clone();
                                    }
                                    populate_change_version_rows(&cw, &svc_c, &rows);
                                }
                                Err(e) => {
                                    cw.set_error_message(SharedString::from(e.to_string()));
                                }
                            }
                        });
                    });
                }
            } else if is_mc {
                let needs_manifest = svc
                    .state
                    .lock()
                    .map(|g| g.versions.is_empty())
                    .unwrap_or(true);
                if needs_manifest {
                    cv.set_is_loading(true);
                    let cv_weak = cv.as_weak();
                    let svc_c = svc.clone();
                    svc.rt.spawn(async move {
                        let res = svc_c.manifest_service.fetch_or_cached().await;
                        let _ = slint::invoke_from_event_loop(move || {
                            let Some(cw) = cv_weak.upgrade() else { return };
                            cw.set_is_loading(false);
                            match res {
                                Ok(loaded) => {
                                    if let Ok(mut g) = svc_c.state.lock() {
                                        g.versions = loaded.manifest.all_versions();
                                        g.latest_release =
                                            Some(loaded.manifest.latest.release.clone());
                                        g.manifest_loaded = true;
                                    }
                                    populate_change_version_rows(&cw, &svc_c, &[]);
                                }
                                Err(e) => {
                                    cw.set_error_message(SharedString::from(e.to_string()));
                                }
                            }
                        });
                    });
                } else {
                    cv.set_is_loading(false);
                    populate_change_version_rows(&cv, &svc, &[]);
                }
            } else {
                cv.set_is_loading(false);
                populate_change_version_rows(&cv, &svc, &[]);
            }
        });
    }
    {
        let cv_weak = cv_window.as_weak();
        let cache = cv_loader_cache.clone();
        let svc = svc.clone();
        cv_window.on_filters_changed(move || {
            if let Some(cw) = cv_weak.upgrade() {
                let rows = cache.lock().map(|g| g.clone()).unwrap_or_default();
                populate_change_version_rows(&cw, &svc, &rows);
            }
        });
    }
    {
        let cv_weak = cv_window.as_weak();
        let cache = cv_loader_cache.clone();
        let svc = svc.clone();
        cv_window.on_refresh_clicked(move || {
            if let Some(cw) = cv_weak.upgrade() {
                let rows = cache.lock().map(|g| g.clone()).unwrap_or_default();
                populate_change_version_rows(&cw, &svc, &rows);
            }
        });
    }
    {
        let main_weak = main_window.as_weak();
        let ew = edit_window.as_weak();
        let cv_weak = cv_window.as_weak();
        let svc = svc.clone();
        cv_window.on_apply_clicked(move |inst_id, comp_uid, new_ver| {
            let id = inst_id.to_string();
            let uid = comp_uid.to_string();
            let ver = new_ver.to_string();
            if let Ok(mut g) = svc.state.lock()
                && let Some(inst) = g.instances.iter_mut().find(|i| i.id == id)
            {
                let inst_dir = svc.paths.instance_dir(&inst.dir_name);
                let mut m = ComponentManifest::load_or_init(&inst_dir, inst);
                if uid == "net.minecraft" {
                    inst.minecraft_version = ver.clone();
                } else if uid.starts_with("loader.")
                    && let Some(ref mut spec) = inst.modloader_spec
                {
                    spec.version = ver.clone();
                }
                if let Some(c) = m.components.iter_mut().find(|c| c.uid == uid) {
                    c.version = ver.clone();
                }
                let _ = m.save(&inst_dir);
                let _ = std::fs::write(
                    svc.paths.instance_metadata_file(&inst.dir_name),
                    serde_json::to_string_pretty(inst).unwrap_or_default(),
                );
            }
            if let Some(cw) = cv_weak.upgrade() {
                window_sizes::hide(cw.window());
            }
            if let Some(w) = ew.upgrade() {
                populate_edit_instance_window(&w, &svc, &id);
            }
            if let Some(main) = main_weak.upgrade() {
                refresh_main_ui(&main, &svc.state, Some(&id));
            }
        });
    }
    {
        let cv_weak = cv_window.as_weak();
        cv_window.on_cancel_clicked(move || {
            if let Some(cw) = cv_weak.upgrade() {
                window_sizes::hide(cw.window());
            }
        });
    }
}

fn wire_copy_instance(main_window: &MainWindow, themes: &ThemeBroadcaster, svc: &Services) {
    // Copy Instance
    {
        let main_weak = main_window.as_weak();
        let themes = themes.clone();
        let svc = svc.clone();
        main_window.on_copy_instance_confirmed(
            move |src_id, new_name, saves, config, rpacks, screens| {
                let src = src_id.to_string();
                let name = new_name.to_string();
                let main_weak = main_weak.clone();
                let copy_weak = themes
                    .inner
                    .borrow()
                    .copy_instance
                    .clone()
                    .unwrap_or_default();
                let svc = svc.clone();
                let group_id = svc.state.lock().ok().and_then(|g| {
                    g.instances
                        .iter()
                        .find(|i| i.id == src)
                        .and_then(|i| i.group_id.clone())
                });
                svc.rt.spawn(async move {
                    match svc
                        .instance_manager
                        .copy_instance(&src, &name, group_id, saves, config, rpacks, screens)
                        .await
                    {
                        Ok(created) => {
                            let created_id = created.id.clone();
                            let created_name = created.name.clone();
                            if let Ok(mut guard) = svc.state.lock() {
                                guard.instances.insert(0, created);
                                guard.config.last_selected_instance = Some(created_id.clone());
                            }
                            let state = svc.state.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(dialog) = copy_weak.upgrade() {
                                    dialog.set_busy(false);
                                    dialog.invoke_cancel_clicked();
                                }
                                if let Some(win) = main_weak.upgrade() {
                                    refresh_main_ui(&win, &state, Some(&created_id));
                                    apply_main_status(
                                        &win,
                                        format!("Copied instance to '{created_name}'."),
                                    );
                                }
                            });
                        }
                        Err(err) => {
                            let msg = err.to_string();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(dialog) = copy_weak.upgrade() {
                                    dialog.set_busy(false);
                                    dialog.set_error_message(localization::message(&msg));
                                }
                            });
                        }
                    }
                });
            },
        );
    }

    let themes = themes.clone();
    let parent = main_window.as_weak();
    let services = svc.clone();
    let create = dialog_factory(
        "copy-instance",
        CopyInstanceWindow::new,
        move |win, slot| {
            themes.apply_cached_to_theme(&win.global::<Theme>(), false);
            themes.inner.borrow_mut().copy_instance = Some(win.as_weak());
            let weak = win.as_weak();
            win.window().on_close_requested(move || {
                if let Some(win) = weak.upgrade() {
                    win.invoke_cancel_clicked();
                }
                slint::CloseRequestResponse::KeepWindowShown
            });
            if let Some(main) = parent.upgrade() {
                wire_copy_actions(win, slot, &main, &services);
            }
        },
    );
    {
        let main_weak = main_window.as_weak();
        let svc_copy_open = svc.clone();
        main_window.on_request_copy_instance_dialog(move |id, name| {
            let Some(cw) = create() else { return };
            if cw.get_busy() {
                return;
            }
            let icons_dir = svc_copy_open.paths.icons_dir();
            let (src_icon_key, src_group_id, groups_list) = match svc_copy_open.state.lock() {
                Ok(g) => {
                    let inst = g.instances.iter().find(|i| i.id == id.as_str());
                    (
                        inst.and_then(|i| i.icon_key.clone()),
                        inst.and_then(|i| i.group_id.clone()),
                        g.groups.clone(),
                    )
                }
                Err(_) => (None, None, Vec::new()),
            };
            let (src_icon, has_src_icon) =
                load_instance_icon_image(src_icon_key.as_deref(), Some(&icons_dir));
            let mut group_opts = vec![DropdownOption {
                id: SharedString::new(),
                label: localization::message("Ungrouped"),
                detail: SharedString::new(),
                icon: Image::default(),
                has_icon: false,
                enabled: true,
            }];
            for gr in &groups_list {
                let (g_icon, g_has_icon) =
                    load_instance_icon_image(gr.icon_key.as_deref(), Some(&icons_dir));
                group_opts.push(DropdownOption {
                    id: SharedString::from(&gr.id),
                    label: SharedString::from(&gr.name),
                    detail: SharedString::new(),
                    icon: g_icon,
                    has_icon: g_has_icon,
                    enabled: true,
                });
            }
            let target_gid = src_group_id.as_deref().unwrap_or("");
            let selected_grp = group_opts
                .iter()
                .find(|o| o.id.as_str() == target_gid)
                .unwrap_or(&group_opts[0]);

            cw.set_source_instance_id(id);
            cw.set_source_icon(src_icon);
            cw.set_has_source_icon(has_src_icon);
            cw.set_new_name(localization::template("{0} Copy", &[&name]));
            cw.set_selected_group_id(selected_grp.id.clone());
            cw.set_selected_group_label(selected_grp.label.clone());
            cw.set_selected_group_icon(selected_grp.icon.clone());
            cw.set_has_selected_group_icon(selected_grp.has_icon);
            cw.set_group_options(ModelRc::from(Rc::new(VecModel::from(group_opts))));
            cw.set_keep_playtime(false);
            cw.set_copy_saves(true);
            cw.set_copy_game_options(true);
            cw.set_copy_texture_packs(true);
            cw.set_copy_screenshots(false);
            cw.set_copy_shader_packs(true);
            cw.set_copy_servers(true);
            cw.set_copy_mods(true);
            cw.set_error_message(SharedString::new());
            if let Some(p) = main_weak.upgrade() {
                window_positioning::show_modal_over(cw.window(), p.window(), 460.0, 360.0);
            }
            cw.invoke_focus_name();
        });
    }
}

fn wire_copy_actions(
    copy_win: &CopyInstanceWindow,
    slot: WeakDialogSlot<CopyInstanceWindow>,
    main_window: &MainWindow,
    svc: &Services,
) {
    {
        let cw = copy_win.as_weak();
        let svc_grp = svc.clone();
        copy_win.on_group_selected(move |gid| {
            if let Some(cw) = cw.upgrade() {
                cw.set_selected_group_id(gid.clone());
                let icons_dir = svc_grp.paths.icons_dir();
                let (label, icon, has_icon) = if gid.is_empty() {
                    (localization::message("Ungrouped"), Image::default(), false)
                } else {
                    svc_grp
                        .state
                        .lock()
                        .ok()
                        .and_then(|g| {
                            g.groups.iter().find(|gr| gr.id == gid.as_str()).map(|gr| {
                                let (ic, has_ic) = load_instance_icon_image(
                                    gr.icon_key.as_deref(),
                                    Some(&icons_dir),
                                );
                                (SharedString::from(&gr.name), ic, has_ic)
                            })
                        })
                        .unwrap_or_else(|| {
                            (localization::message("Ungrouped"), Image::default(), false)
                        })
                };
                cw.set_selected_group_label(label);
                cw.set_selected_group_icon(icon);
                cw.set_has_selected_group_icon(has_icon);
            }
        });
    }
    {
        let cw = copy_win.as_weak();
        copy_win.on_cancel_clicked(move || {
            if let (Some(cw), Some(slot)) = (cw.upgrade(), slot.upgrade())
                && !cw.get_busy()
            {
                close_dialog(&cw, &slot, "copy_component_destroyed");
            }
        });
    }
    {
        let cw = copy_win.as_weak();
        let main_weak = main_window.as_weak();
        let svc_copy = svc.clone();
        copy_win.on_confirm_copy(move || {
            let Some(cw_win) = cw.upgrade() else {
                return;
            };
            if cw_win.get_busy() {
                return;
            }
            let src_id = cw_win.get_source_instance_id().to_string();
            let new_name = cw_win.get_new_name().trim().to_string();
            if new_name.is_empty() {
                cw_win.set_error_message(localization::message("Instance name cannot be empty."));
                return;
            }
            let gid_raw = cw_win.get_selected_group_id().trim().to_string();
            let group_id = (!gid_raw.is_empty()).then_some(gid_raw);
            let opts = crab_launcher::services::instance_manager::CopyInstanceOptions {
                keep_playtime: cw_win.get_keep_playtime(),
                copy_saves: cw_win.get_copy_saves(),
                copy_game_options: cw_win.get_copy_game_options(),
                copy_texture_packs: cw_win.get_copy_texture_packs(),
                copy_screenshots: cw_win.get_copy_screenshots(),
                copy_shader_packs: cw_win.get_copy_shader_packs(),
                copy_servers: cw_win.get_copy_servers(),
                copy_mods: cw_win.get_copy_mods(),
            };
            cw_win.set_busy(true);
            cw_win.set_error_message(SharedString::new());

            let cw_weak = cw.clone();
            let mw_weak = main_weak.clone();
            let svc_c = svc_copy.clone();
            svc_copy.rt.spawn(async move {
                let res = svc_c
                    .instance_manager
                    .copy_instance_with_options(&src_id, &new_name, group_id, &opts)
                    .await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(cw_u) = cw_weak.upgrade() {
                        cw_u.set_busy(false);
                        match res {
                            Ok(created) => {
                                let new_id = created.id.clone();
                                if let Ok(mut g) = svc_c.state.lock() {
                                    g.instances.push(created);
                                }
                                cw_u.invoke_cancel_clicked();
                                if let Some(main) = mw_weak.upgrade() {
                                    refresh_main_ui(&main, &svc_c.state, Some(&new_id));
                                    apply_main_status(
                                        &main,
                                        format!("Copied instance '{new_name}'."),
                                    );
                                }
                            }
                            Err(err) => {
                                cw_u.set_error_message(SharedString::from(err.to_string()));
                            }
                        }
                    }
                });
            });
        });
    }
}

fn dialog_factory<T: ComponentHandle + 'static>(
    size_key: &'static str,
    create: impl Fn() -> std::result::Result<T, slint::PlatformError> + 'static,
    wire: impl Fn(&T, WeakDialogSlot<T>) + 'static,
) -> Rc<dyn Fn() -> Option<T>> {
    let slot = DialogSlot::<T>::default();
    Rc::new(move || {
        let current = slot.borrow().as_ref().map(|session| session.0.as_weak());
        if let Some(window) = current.and_then(|weak| weak.upgrade())
            && window.window().is_visible()
        {
            return Some(window);
        }
        let window = match create() {
            Ok(window) => window,
            Err(err) => {
                tracing::warn!(%err, size_key, "Could not create dialog");
                return None;
            }
        };
        window_sizes::remember(window.window(), size_key);
        wire(&window, Rc::downgrade(&slot));
        // The caller may reject the action before showing the dialog. Drop an
        // unused session on the next dispatch, just as on explicit close.
        *slot.borrow_mut() = Some(DialogSession(window.clone_strong()));
        discard_dialog_if_hidden(&window, &slot, "unused_dialog_component_destroyed");
        Some(window)
    })
}

#[allow(clippy::too_many_arguments)]
fn wire_native_dialog_windows(
    main_window: &MainWindow,
    settings_window: &Rc<SettingsWindow>,
    edit_window: &Rc<EditInstanceWindow>,
    change_group_window: &Rc<ChangeGroupWindow>,
    select_icon_window: &Rc<SelectIconWindow>,
    content_catalog: &ContentCatalogSlot,
    offline_win: &Rc<AddOfflineAccountWindow>,
    review_win: &Rc<ReviewModsWindow>,
    svc: &Services,
    themes: &ThemeBroadcaster,
) {
    type ConfirmAction = Rc<std::cell::RefCell<Option<Box<dyn FnOnce()>>>>;
    type InputAction = Rc<std::cell::RefCell<Option<Box<dyn FnOnce(String)>>>>;
    type ServerAction = Rc<std::cell::RefCell<Option<Box<dyn FnOnce(String, String)>>>>;

    let confirm_action: ConfirmAction = Rc::new(std::cell::RefCell::new(None));
    let input_action: InputAction = Rc::new(std::cell::RefCell::new(None));
    let server_action: ServerAction = Rc::new(std::cell::RefCell::new(None));

    let confirm_win = {
        let action = Rc::clone(&confirm_action);
        let themes = themes.clone();
        dialog_factory(
            "confirm-dialog",
            ConfirmDialogWindow::new,
            move |confirm_win, slot| {
                themes.apply_cached_to_theme(&confirm_win.global::<Theme>(), true);
                themes.inner.borrow_mut().confirm_dialog = Some(confirm_win.as_weak());
                {
                    let cw = confirm_win.as_weak();
                    let slot = slot.clone();
                    let act = Rc::clone(&action);
                    confirm_win.on_confirmed(move || {
                        let Some(cw) = cw.upgrade() else { return };
                        cw.set_confirm_icon(SharedString::new());
                        if let Some(slot) = slot.upgrade() {
                            close_dialog(&cw, &slot, "confirm_dialog_component_destroyed");
                        }
                        let action = act.borrow_mut().take();
                        if let Some(f) = action {
                            f();
                        }
                    });
                }
                {
                    let cw = confirm_win.as_weak();
                    let slot = slot.clone();
                    let act = Rc::clone(&action);
                    confirm_win.on_cancelled(move || {
                        let Some(cw) = cw.upgrade() else { return };
                        *act.borrow_mut() = None;
                        cw.set_confirm_icon(SharedString::new());
                        if let Some(slot) = slot.upgrade() {
                            close_dialog(&cw, &slot, "confirm_dialog_component_destroyed");
                        }
                    });
                }

                let weak = confirm_win.as_weak();
                confirm_win.window().on_close_requested(move || {
                    if let Some(window) = weak.upgrade() {
                        window.invoke_cancelled();
                    }
                    slint::CloseRequestResponse::KeepWindowShown
                });
            },
        )
    };

    let input_win = {
        let action = Rc::clone(&input_action);
        let themes = themes.clone();
        dialog_factory(
            "text-input-dialog",
            TextInputDialogWindow::new,
            move |input_win, slot| {
                themes.apply_cached_to_theme(&input_win.global::<Theme>(), true);
                themes.inner.borrow_mut().text_input_dialog = Some(input_win.as_weak());
                {
                    let iw = input_win.as_weak();
                    let slot = slot.clone();
                    let act = Rc::clone(&action);
                    input_win.on_confirmed(move |val| {
                        let Some(iw) = iw.upgrade() else { return };
                        if let Some(slot) = slot.upgrade() {
                            close_dialog(&iw, &slot, "text_input_dialog_component_destroyed");
                        }
                        let action = act.borrow_mut().take();
                        if let Some(f) = action {
                            f(val.to_string());
                        }
                    });
                }
                {
                    let iw = input_win.as_weak();
                    let slot = slot.clone();
                    let act = Rc::clone(&action);
                    input_win.on_cancelled(move || {
                        let Some(iw) = iw.upgrade() else { return };
                        *act.borrow_mut() = None;
                        if let Some(slot) = slot.upgrade() {
                            close_dialog(&iw, &slot, "text_input_dialog_component_destroyed");
                        }
                    });
                }

                let weak = input_win.as_weak();
                input_win.window().on_close_requested(move || {
                    if let Some(window) = weak.upgrade() {
                        window.invoke_cancelled();
                    }
                    slint::CloseRequestResponse::KeepWindowShown
                });
            },
        )
    };

    let server_win = {
        let action = Rc::clone(&server_action);
        let themes = themes.clone();
        dialog_factory(
            "server-dialog",
            ServerDialogWindow::new,
            move |server_win, slot| {
                themes.apply_cached_to_theme(&server_win.global::<Theme>(), true);
                themes.inner.borrow_mut().server_dialog = Some(server_win.as_weak());
                {
                    let sw = server_win.as_weak();
                    let slot = slot.clone();
                    let act = Rc::clone(&action);
                    server_win.on_confirmed(move |name, addr| {
                        let Some(sw) = sw.upgrade() else { return };
                        if let Some(slot) = slot.upgrade() {
                            close_dialog(&sw, &slot, "server_dialog_component_destroyed");
                        }
                        let action = act.borrow_mut().take();
                        if let Some(f) = action {
                            f(name.to_string(), addr.to_string());
                        }
                    });
                }
                {
                    let sw = server_win.as_weak();
                    let slot = slot.clone();
                    let act = Rc::clone(&action);
                    server_win.on_cancelled(move || {
                        let Some(sw) = sw.upgrade() else { return };
                        *act.borrow_mut() = None;
                        if let Some(slot) = slot.upgrade() {
                            close_dialog(&sw, &slot, "server_dialog_component_destroyed");
                        }
                    });
                }

                let weak = server_win.as_weak();
                server_win.window().on_close_requested(move || {
                    if let Some(window) = weak.upgrade() {
                        window.invoke_cancelled();
                    }
                    slint::CloseRequestResponse::KeepWindowShown
                });
            },
        )
    };

    // Repair Instance -> ConfirmDialogWindow
    {
        let cw = Rc::clone(&confirm_win);
        let act = Rc::clone(&confirm_action);
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_repair_instance_clicked(move |id| {
            let Some(cw) = cw() else { return };
            let id_str = id.to_string();
            let instance_name = svc
                .state
                .lock()
                .ok()
                .and_then(|g| {
                    g.instances
                        .iter()
                        .find(|inst| inst.id == id_str)
                        .map(|inst| inst.name.clone())
                })
                .unwrap_or_else(|| id_str.clone());

            cw.set_window_title(localization::message("Repair Instance — CrabMC"));
            cw.set_heading(localization::message("Repair Instance"));
            cw.set_message(localization::template(
                "Repair \"{0}\"?\n\nCrabMC will verify and re-download missing or corrupted Minecraft client files, libraries, assets, and natives. Your worlds, mods, saves, and configuration files will not be deleted.",
                &[&instance_name],
            ));
            cw.set_confirm_label(localization::message("Repair"));
            cw.set_confirm_variant("primary".into());
            cw.set_confirm_icon("wrench".into());

            let main_weak_inner = main_weak.clone();
            let svc_inner = svc.clone();
            *act.borrow_mut() = Some(Box::new(move || {
                start_instance_installation(&main_weak_inner, &svc_inner, id_str);
            }));

            let Some(p) = main_weak.upgrade() else {
                let _ = cw.show();
                return;
            };
            window_positioning::show_modal_over(cw.window(), p.window(), 440.0, 224.0);
        });
    }

    // Worlds -> Open with MCEdit (warning about modern Minecraft versions + backup recommendation)
    {
        let cw = Rc::clone(&confirm_win);
        let act = Rc::clone(&confirm_action);
        let ew = edit_window.as_weak();
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_world_in_mcedit_clicked(move |folder_name| {
            let Some(cw) = cw() else { return };
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, is_running)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            if is_running {
                w.set_error_message(localization::message(
                    "Stop Minecraft before opening a world in MCEdit.",
                ));
                return;
            }
            let tools_cfg = svc
                .state
                .lock()
                .ok()
                .map(|g| g.config.tools.clone())
                .unwrap_or_default();
            let raw_mcedit = tools_cfg.mcedit_path.clone().unwrap_or_default();
            if crab_launcher::core::tools::resolve_mcedit_executable(&raw_mcedit).is_none() {
                tools_settings_ui::sync_tools_availability(
                    main_weak.upgrade().as_ref(),
                    Some(&w),
                    &tools_cfg,
                );
                w.set_error_message(localization::message(
                    "MCEdit executable was not found or is no longer accessible.",
                ));
                return;
            }

            let world_dir = svc
                .paths
                .instance_game_dir(&inst.dir_name)
                .join("saves")
                .join(folder_name.as_str());
            let world_label = folder_name.to_string();

            cw.set_window_title(localization::message("Open with MCEdit — CrabMC"));
            cw.set_heading(localization::message("Open World with MCEdit"));
            cw.set_message(localization::template(
                "Open \"{0}\" with MCEdit?\n\nMCEdit has limited or no compatibility with modern Minecraft world formats (1.13+) and may corrupt chunks. Creating a backup before editing is strongly recommended.",
                &[&world_label],
            ));
            cw.set_confirm_label(localization::message("Open MCEdit"));
            cw.set_confirm_variant("primary".into());
            cw.set_confirm_icon(SharedString::new());

            let rt = svc.rt.clone();
            let ew_err = ew.clone();
            *act.borrow_mut() = Some(Box::new(move || {
                rt.spawn(async move {
                    let res = tokio::task::spawn_blocking(move || {
                        crab_launcher::core::tools::launch_mcedit(&raw_mcedit, &world_dir)
                    })
                    .await
                    .unwrap_or_else(|e| {
                        Err(crab_launcher::error::LauncherError::InvalidMetadata(
                            e.to_string(),
                        ))
                    });
                    if let Err(err) = res {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = ew_err.upgrade() {
                                win.set_error_message(SharedString::from(err.to_string()));
                            }
                        });
                    }
                });
            }));

            window_positioning::show_modal_over(cw.window(), w.window(), 450.0, 232.0);
        });
    }

    // AddOfflineAccountWindow (criação e renomeação de contas offline)
    {
        let ow = offline_win.as_weak();
        offline_win.on_input_changed(move |raw, allow_invalid| {
            let Some(ow) = ow.upgrade() else { return };
            let input = raw.to_string();
            let effective = if allow_invalid {
                input
            } else {
                let sanitized: String = input
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .take(16)
                    .collect();
                if sanitized != input {
                    ow.set_username(SharedString::from(&sanitized));
                }
                sanitized
            };
            match crab_launcher::core::auth::account::validate_offline_username_with_options(
                &effective,
                allow_invalid,
            ) {
                Ok(_) => {
                    ow.set_username_valid(true);
                    ow.set_error_message(SharedString::new());
                }
                Err(err) => {
                    ow.set_username_valid(false);
                    if effective.is_empty() {
                        ow.set_error_message(SharedString::new());
                    } else {
                        let msg = match err {
                            crab_launcher::error::LauncherError::Auth(m) => m,
                            other => other.to_string(),
                        };
                        ow.set_error_message(localization::message(&msg));
                    }
                }
            }
        });
    }
    {
        let ow = offline_win.as_weak();
        let main_weak = main_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        offline_win.on_create_clicked(move |username, allow_invalid| {
            let Some(ow) = ow.upgrade() else { return };
            let uname = username.to_string();
            let is_rename = ow.get_is_rename_mode();
            let rename_id = ow.get_account_id().to_string();
            let ow_weak = ow.as_weak();
            let main_weak = main_weak.clone();
            let sw_weak = sw_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let res = if is_rename {
                    svc.account_manager
                        .rename_offline_account(&rename_id, &uname, allow_invalid)
                        .await
                } else {
                    svc.account_manager
                        .create_offline_account_with_options(&uname, allow_invalid)
                        .await
                };
                match res {
                    Ok(account) => {
                        let account_id = account.id;
                        reload_account_state(&svc).await;
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = ow_weak.upgrade() {
                                w.set_error_message(SharedString::new());
                                w.set_username(SharedString::new());
                                w.set_is_rename_mode(false);
                                w.set_account_id(SharedString::new());
                                w.set_allow_invalid_usernames(false);
                                w.set_username_valid(false);
                                window_sizes::hide(w.window());
                            }
                            if let Some(sw) = sw_weak.upgrade() {
                                sync_settings_accounts_ui(&sw, &svc);
                            }
                            LAUNCH_OFFLINE_WIN.with(|cell| {
                                if let Some(lo) = cell.borrow().as_ref().and_then(|w| w.upgrade()) {
                                    sync_launch_offline_window(&lo, &svc.state, Some(&account_id));
                                }
                            });
                            if let Some(main) = main_weak.upgrade() {
                                refresh_main_ui(&main, &svc.state, None);
                            }
                            SETUP_WIN.with(|cell| {
                                if let Some(setup) =
                                    cell.borrow().as_ref().and_then(|w| w.upgrade())
                                {
                                    setup_ui::sync_setup_window(&setup, &svc);
                                }
                            });
                        });
                    }
                    Err(err) => {
                        let msg = match err {
                            crab_launcher::error::LauncherError::Auth(m) => m,
                            other => other.to_string(),
                        };
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = ow_weak.upgrade() {
                                w.set_error_message(localization::message(&msg));
                            }
                        });
                    }
                }
            });
        });
    }
    {
        let ow = offline_win.as_weak();
        offline_win.on_cancel_clicked(move || {
            let Some(ow) = ow.upgrade() else { return };
            window_sizes::hide(ow.window());
        });
    }
    {
        let ow = Rc::downgrade(offline_win);
        let main_weak = main_window.as_weak();
        main_window.on_request_add_offline_account_dialog(move || {
            let Some(ow) = ow.upgrade() else { return };
            ow.set_is_rename_mode(false);
            ow.set_account_id(SharedString::new());
            ow.set_username(SharedString::new());
            ow.set_allow_invalid_usernames(false);
            ow.set_username_valid(false);
            ow.set_error_message(SharedString::new());
            match main_weak.upgrade() {
                Some(p) => {
                    window_positioning::show_modal_over(ow.window(), p.window(), 400.0, 226.0);
                }
                _ => {
                    let _ = ow.show();
                }
            }
            ow.invoke_focus_username();
        });
    }
    {
        let ow = Rc::downgrade(offline_win);
        let sw_weak = settings_window.as_weak();
        settings_window.on_request_add_offline_account_dialog(move || {
            let Some(ow) = ow.upgrade() else { return };
            ow.set_is_rename_mode(false);
            ow.set_account_id(SharedString::new());
            ow.set_username(SharedString::new());
            ow.set_allow_invalid_usernames(false);
            ow.set_username_valid(false);
            ow.set_error_message(SharedString::new());
            match sw_weak.upgrade() {
                Some(p) => {
                    window_positioning::show_modal_over(ow.window(), p.window(), 400.0, 226.0);
                }
                _ => {
                    let _ = ow.show();
                }
            }
            ow.invoke_focus_username();
        });
    }
    {
        let ow = Rc::downgrade(offline_win);
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_request_rename_offline_account_dialog(move |account_id| {
            let Some(ow) = ow.upgrade() else { return };
            let id = account_id.to_string();
            let current_name = svc.state.lock().ok().and_then(|g| {
                g.accounts
                    .iter()
                    .find(|a| a.id == id && a.kind == AccountKind::Offline)
                    .map(|a| a.username.clone())
            });
            let Some(current_name) = current_name else {
                return;
            };
            ow.set_is_rename_mode(true);
            ow.set_account_id(SharedString::from(id));
            ow.set_username(SharedString::from(&current_name));
            ow.set_allow_invalid_usernames(false);
            ow.set_error_message(SharedString::new());
            ow.invoke_input_changed(SharedString::from(current_name), false);
            match sw_weak.upgrade() {
                Some(p) => {
                    window_positioning::show_modal_over(ow.window(), p.window(), 400.0, 226.0);
                }
                _ => {
                    let _ = ow.show();
                }
            }
            ow.invoke_focus_username();
        });
    }

    // MainWindow native dialogs: Delete Instance, Create/Rename Group, Delete Group, Stop Game
    {
        let cw = Rc::clone(&confirm_win);
        let act = Rc::clone(&confirm_action);
        let main_weak = main_window.as_weak();
        main_window.on_request_delete_instance_dialog(move |id, name| {
            let Some(cw) = cw() else { return };
            cw.set_window_title(localization::message("Delete Instance — CrabMC"));
            cw.set_heading(localization::template("Delete '{0}'?", &[&name]));
            cw.set_message(localization::message("This permanently deletes the instance directory, worlds, mods, and configs. Shared versions and libraries are preserved."));
            cw.set_confirm_label(localization::message("Delete"));
            cw.set_confirm_variant(SharedString::from("danger"));
            let mw = main_weak.clone();
            *act.borrow_mut() = Some(Box::new(move || {
                if let Some(m) = mw.upgrade() {
                    m.invoke_delete_confirmed(id);
                }
            }));
            if let Some(p) = main_weak.upgrade() {
                center_window_over(cw.window(), p.window());
            }
            let _ = cw.show();
        });
    }
    {
        let iw = Rc::clone(&input_win);
        let act = Rc::clone(&input_action);
        let main_weak = main_window.as_weak();
        main_window.on_request_group_dialog(move |title, target_id, initial| {
            let Some(iw) = iw() else { return };
            let title = localization::message(&title);
            iw.set_window_title(format!("{title} — CrabMC").into());
            iw.set_heading(title);
            iw.set_subtitle(localization::message(
                "Organize your instances into groups.",
            ));
            iw.set_input_text(initial);
            iw.set_placeholder(localization::message("Group name..."));
            iw.set_confirm_label(localization::message(if target_id.is_empty() {
                "Create"
            } else {
                "Rename"
            }));
            iw.set_error_message(SharedString::new());
            let mw = main_weak.clone();
            *act.borrow_mut() = Some(Box::new(move |val| {
                if let Some(m) = mw.upgrade() {
                    m.invoke_group_dialog_confirmed(target_id, SharedString::from(val));
                }
            }));
            if let Some(p) = main_weak.upgrade() {
                center_window_over(iw.window(), p.window());
            }
            let _ = iw.show();
            iw.invoke_focus_input();
        });
    }
    {
        let cw = Rc::clone(&confirm_win);
        let act = Rc::clone(&confirm_action);
        let main_weak = main_window.as_weak();
        main_window.on_request_delete_group_dialog(move |gid, gname| {
            let Some(cw) = cw() else { return };
            cw.set_window_title(localization::message("Delete Group — CrabMC"));
            cw.set_heading(localization::template("Delete Group '{0}'?", &[&gname]));
            cw.set_message(localization::message("All instances in this group will be moved to Ungrouped. No instance files will be deleted."));
            cw.set_confirm_label(localization::message("Delete Group"));
            cw.set_confirm_variant(SharedString::from("danger"));
            let mw = main_weak.clone();
            *act.borrow_mut() = Some(Box::new(move || {
                if let Some(m) = mw.upgrade() {
                    m.invoke_delete_group_clicked(gid);
                }
            }));
            if let Some(p) = main_weak.upgrade() {
                center_window_over(cw.window(), p.window());
            }
            let _ = cw.show();
        });
    }
    {
        let cw = Rc::clone(&confirm_win);
        let act = Rc::clone(&confirm_action);
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        main_window.on_stop_instance_clicked(move |id| {
            let Some(cw) = cw() else { return };
            let id_str = id.to_string();
            let (confirm, name) = svc
                .state
                .lock()
                .ok()
                .map(|g| {
                    let inst_name = g
                        .instances
                        .iter()
                        .find(|i| i.id == id_str)
                        .map(|i| i.name.clone())
                        .unwrap_or_else(|| "Minecraft".to_string());
                    (g.config.minecraft.confirm_before_stopping, inst_name)
                })
                .unwrap_or((false, "Minecraft".to_string()));
            if confirm {
                cw.set_window_title(localization::message("Stop Minecraft — CrabMC"));
                cw.set_heading(localization::message("Stop Minecraft?"));
                cw.set_message(localization::template(
                    "Force stopping '{0}' may cause unsaved world progress to be lost.",
                    &[&name],
                ));
                cw.set_confirm_label(localization::message("Stop Game"));
                cw.set_confirm_variant(SharedString::from("danger"));
                let mw = main_weak.clone();
                let id_for_cb = SharedString::from(&id_str);
                *act.borrow_mut() = Some(Box::new(move || {
                    if let Some(m) = mw.upgrade() {
                        m.invoke_confirm_stop_instance(id_for_cb);
                    }
                }));
                if let Some(p) = main_weak.upgrade() {
                    center_window_over(cw.window(), p.window());
                }
                let _ = cw.show();
            } else if svc.process_manager.stop_instance(&id_str) {
                set_status(&main_weak, "Stopping Minecraft...");
            }
        });
    }

    // EditInstanceWindow native dialogs & Mod Details link
    {
        edit_window.on_open_url_clicked(move |url| {
            let _ = crab_launcher::platform::open_url(url.as_str());
        });
    }
    {
        let iw = Rc::clone(&input_win);
        let act = Rc::clone(&input_action);
        let ew_weak = edit_window.as_weak();
        edit_window.on_request_rename_world_dialog(move |folder| {
            let Some(iw) = iw() else { return };
            iw.set_window_title(localization::message("Rename World — CrabMC"));
            iw.set_heading(localization::message("Rename World"));
            iw.set_subtitle(localization::message("Enter a new name for this world."));
            iw.set_input_text(folder.clone());
            iw.set_placeholder(localization::message("World name..."));
            iw.set_confirm_label(localization::message("Rename"));
            iw.set_error_message(SharedString::new());
            let ew = ew_weak.clone();
            *act.borrow_mut() = Some(Box::new(move |val| {
                if let Some(w) = ew.upgrade() {
                    w.invoke_rename_world_clicked(folder, SharedString::from(val));
                }
            }));
            if let Some(p) = ew_weak.upgrade() {
                center_window_over(iw.window(), p.window());
            }
            let _ = iw.show();
            iw.invoke_focus_input();
        });
    }
    {
        let cw = Rc::clone(&confirm_win);
        let act = Rc::clone(&confirm_action);
        let ew_weak = edit_window.as_weak();
        edit_window.on_request_delete_world_dialog(move |folder| {
            let Some(cw) = cw() else { return };
            cw.set_window_title(localization::message("Delete World — CrabMC"));
            cw.set_heading(localization::template("Delete World '{0}'?", &[&folder]));
            cw.set_message(localization::message(
                "Permanently delete this world folder? This cannot be undone.",
            ));
            cw.set_confirm_label(localization::message("Delete"));
            cw.set_confirm_variant(SharedString::from("danger"));
            let ew = ew_weak.clone();
            *act.borrow_mut() = Some(Box::new(move || {
                if let Some(w) = ew.upgrade() {
                    w.invoke_delete_world_clicked(folder);
                }
            }));
            if let Some(p) = ew_weak.upgrade() {
                center_window_over(cw.window(), p.window());
            }
            let _ = cw.show();
        });
    }
    {
        let cw = Rc::clone(&confirm_win);
        let act = Rc::clone(&confirm_action);
        let ew_weak = edit_window.as_weak();
        edit_window.on_request_delete_screenshot_dialog(move |file, display| {
            let Some(cw) = cw() else { return };
            let label = if display.is_empty() {
                file.as_str()
            } else {
                display.as_str()
            };
            cw.set_window_title(localization::message("Delete Screenshot — CrabMC"));
            cw.set_heading(localization::message("Delete Screenshot"));
            cw.set_message(localization::template(
                "Are you sure you want to permanently delete screenshot \"{0}\"? This action cannot be undone.",
                &[&label],
            ));
            cw.set_confirm_label(localization::message("Delete"));
            cw.set_confirm_variant(SharedString::from("danger"));
            let ew = ew_weak.clone();
            *act.borrow_mut() = Some(Box::new(move || {
                if let Some(w) = ew.upgrade() {
                    w.invoke_delete_screenshot_clicked(file);
                }
            }));
            if let Some(p) = ew_weak.upgrade() {
                center_window_over(cw.window(), p.window());
            }
            let _ = cw.show();
        });
    }
    {
        let iw = Rc::clone(&input_win);
        let act = Rc::clone(&input_action);
        let ew_weak = edit_window.as_weak();
        edit_window.on_request_rename_screenshot_dialog(move |file| {
            let Some(iw) = iw() else { return };
            iw.set_window_title(localization::message("Rename Screenshot — CrabMC"));
            iw.set_heading(localization::message("Rename Screenshot"));
            iw.set_subtitle(localization::message(
                "Enter a new filename for this screenshot (extension is preserved).",
            ));
            let stem = std::path::Path::new(file.as_str())
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(file.as_str());
            iw.set_input_text(SharedString::from(stem));
            iw.set_placeholder(localization::message("Screenshot name..."));
            iw.set_confirm_label(localization::message("Rename"));
            iw.set_error_message(SharedString::new());
            let ew = ew_weak.clone();
            *act.borrow_mut() = Some(Box::new(move |val| {
                if let Some(w) = ew.upgrade() {
                    w.invoke_rename_screenshot_clicked(file, SharedString::from(val));
                }
            }));
            if let Some(p) = ew_weak.upgrade() {
                center_window_over(iw.window(), p.window());
            }
            let _ = iw.show();
            iw.invoke_focus_input();
        });
    }
    {
        let sw = Rc::clone(&server_win);
        let act = Rc::clone(&server_action);
        let ew_weak = edit_window.as_weak();
        edit_window.on_request_server_dialog(move |is_edit, idx, name, addr| {
            let Some(sw) = sw() else { return };
            sw.set_server_name(name);
            sw.set_server_address(addr);
            sw.set_error_message(SharedString::new());
            let ew = ew_weak.clone();
            *act.borrow_mut() = Some(Box::new(move |n, a| {
                if let Some(w) = ew.upgrade() {
                    if is_edit {
                        w.invoke_edit_server_clicked(
                            idx,
                            SharedString::from(n),
                            SharedString::from(a),
                        );
                    } else {
                        w.invoke_add_server_clicked(SharedString::from(n), SharedString::from(a));
                    }
                }
            }));
            if let Some(p) = ew_weak.upgrade() {
                center_window_over(sw.window(), p.window());
            }
            let _ = sw.show();
            sw.invoke_focus_name();
        });
    }

    // ChangeGroupWindow Rename Group -> TextInputDialogWindow
    {
        let iw = Rc::clone(&input_win);
        let act = Rc::clone(&input_action);
        let cgw_weak = change_group_window.as_weak();
        change_group_window.on_request_rename_group_dialog(move |gid, gname| {
            let Some(iw) = iw() else { return };
            iw.set_window_title(localization::message("Rename Group — CrabMC"));
            iw.set_heading(localization::message("Rename Group"));
            iw.set_subtitle(localization::message(
                "Enter a new display name for this group.",
            ));
            iw.set_input_text(gname);
            iw.set_placeholder(localization::message("Group name..."));
            iw.set_confirm_label(localization::message("Rename"));
            iw.set_error_message(SharedString::new());
            let cgw = cgw_weak.clone();
            *act.borrow_mut() = Some(Box::new(move |val| {
                if let Some(w) = cgw.upgrade() {
                    w.invoke_rename_group_clicked(gid, SharedString::from(val));
                }
            }));
            if let Some(p) = cgw_weak.upgrade() {
                center_window_over(iw.window(), p.window());
            }
            let _ = iw.show();
            iw.invoke_focus_input();
        });
    }

    // SelectIconWindow Delete Icon -> ConfirmDialogWindow (Rename Icon agora é inline)
    {
        let cw = Rc::clone(&confirm_win);
        let act = Rc::clone(&confirm_action);
        let siw_weak = select_icon_window.as_weak();
        select_icon_window.on_request_delete_icon_dialog(move |icon_id, icon_name, usage| {
            let Some(cw) = cw() else { return };
            cw.set_window_title(localization::message("Delete Icon — CrabMC"));
            cw.set_heading(localization::template("Delete Icon '{0}'?", &[&icon_name]));
            cw.set_message(if usage > 0 {
                localization::template(
                    "This icon is currently used by {0} instance(s). They will revert to the default icon.",
                    &[&usage],
                )
            } else {
                localization::message("Delete this custom icon from CrabMC?")
            });
            cw.set_confirm_label(localization::message("Delete"));
            cw.set_confirm_variant(SharedString::from("danger"));
            let siw = siw_weak.clone();
            *act.borrow_mut() = Some(Box::new(move || {
                if let Some(w) = siw.upgrade() {
                    w.invoke_confirm_delete_icon(icon_id);
                }
            }));
            if let Some(p) = siw_weak.upgrade() {
                center_window_over(cw.window(), p.window());
            }
            let _ = cw.show();
        });
    }

    // Servers -> Delete com confirmação nativa
    {
        let cw = Rc::clone(&confirm_win);
        let act = Rc::clone(&confirm_action);
        let ew = edit_window.as_weak();
        edit_window.on_request_delete_server_dialog(move |idx, name| {
            let Some(cw) = cw() else { return };
            let label = if name.trim().is_empty() {
                "this server".to_string()
            } else {
                format!("'{name}'")
            };
            cw.set_window_title(localization::message("Delete Server — CrabMC"));
            cw.set_heading(localization::message("Delete Server"));
            cw.set_message(localization::template(
                "Remove {0} from servers.dat?",
                &[&label],
            ));
            cw.set_confirm_label(localization::message("Delete"));
            cw.set_confirm_variant(SharedString::from("danger"));
            let ew_inner = ew.clone();
            *act.borrow_mut() = Some(Box::new(move || {
                if let Some(e) = ew_inner.upgrade() {
                    e.invoke_remove_server_clicked(idx);
                }
            }));
            if let Some(e) = ew.upgrade() {
                center_window_over(cw.window(), e.window());
            }
            let _ = cw.show();
        });
    }

    // Seleção múltipla e atalhos de teclado (Mods, Texture Packs, Shader Packs)
    #[derive(Default)]
    struct ListSelection {
        selected: HashSet<usize>,
        anchor: Option<usize>,
        cursor: Option<usize>,
    }
    let sel_state: Rc<std::cell::RefCell<HashMap<String, ListSelection>>> =
        Rc::new(std::cell::RefCell::new(HashMap::new()));

    fn sync_content_selection_ui(
        e: &EditInstanceWindow,
        kind: &str,
        sel: &HashSet<usize>,
        cursor: Option<usize>,
    ) {
        match kind {
            "mods" => {
                let model = e.get_mods();
                let count = model.row_count();
                for i in 0..count {
                    if let Some(mut row) = model.row_data(i) {
                        let is_sel = sel.contains(&i);
                        if row.selected != is_sel {
                            row.selected = is_sel;
                            model.set_row_data(i, row);
                        }
                    }
                }
                match cursor.and_then(|c| model.row_data(c)) {
                    Some(ci) => {
                        e.set_selected_mod_file(ci.file_name);
                        e.set_selected_mod_name(ci.name);
                        e.set_selected_mod_author(ci.author);
                        e.set_selected_mod_description(ci.description);
                        e.set_selected_mod_url(ci.homepage_url);
                        e.set_selected_mod_provider(ci.provider);
                        e.set_selected_mod_icon(ci.icon);
                        e.set_selected_mod_has_icon(ci.has_icon);
                    }
                    _ => {
                        if sel.is_empty() {
                            e.set_selected_mod_file(SharedString::new());
                        }
                    }
                }
            }
            "resourcepacks" => {
                let model = e.get_texture_packs();
                let count = model.row_count();
                for i in 0..count {
                    if let Some(mut row) = model.row_data(i) {
                        let is_sel = sel.contains(&i);
                        if row.selected != is_sel {
                            row.selected = is_sel;
                            model.set_row_data(i, row);
                        }
                    }
                }
                match cursor.and_then(|c| model.row_data(c)) {
                    Some(ci) => {
                        e.set_selected_texture_pack(ci.file_name);
                        e.set_selected_texture_pack_name(ci.display_name);
                        e.set_selected_texture_pack_author(ci.author);
                        e.set_selected_texture_pack_description(ci.description);
                        e.set_selected_texture_pack_url(ci.homepage_url);
                        e.set_selected_texture_pack_provider(ci.provider);
                        e.set_selected_texture_pack_icon(ci.icon);
                        e.set_selected_texture_pack_has_icon(ci.has_icon);
                    }
                    _ => {
                        if sel.is_empty() {
                            e.set_selected_texture_pack(SharedString::new());
                        }
                    }
                }
            }
            "shaderpacks" => {
                let model = e.get_shader_packs();
                let count = model.row_count();
                for i in 0..count {
                    if let Some(mut row) = model.row_data(i) {
                        let is_sel = sel.contains(&i);
                        if row.selected != is_sel {
                            row.selected = is_sel;
                            model.set_row_data(i, row);
                        }
                    }
                }
                match cursor.and_then(|c| model.row_data(c)) {
                    Some(ci) => {
                        e.set_selected_shader_pack(ci.file_name);
                        e.set_selected_shader_pack_name(ci.display_name);
                        e.set_selected_shader_pack_author(ci.author);
                        e.set_selected_shader_pack_description(ci.description);
                        e.set_selected_shader_pack_url(ci.homepage_url);
                        e.set_selected_shader_pack_provider(ci.provider);
                        e.set_selected_shader_pack_icon(ci.icon);
                        e.set_selected_shader_pack_has_icon(ci.has_icon);
                    }
                    _ => {
                        if sel.is_empty() {
                            e.set_selected_shader_pack(SharedString::new());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    {
        let ew = edit_window.as_weak();
        let state = Rc::clone(&sel_state);
        edit_window.on_content_item_clicked(move |kind, idx, ctrl, shift| {
            let Some(e) = ew.upgrade() else { return };
            let idx = idx.max(0) as usize;
            let k = kind.to_string();
            let mut map = state.borrow_mut();
            let entry = map.entry(k.clone()).or_default();
            if shift {
                let anchor = entry.anchor.unwrap_or(idx);
                entry.selected.clear();
                let (lo, hi) = if anchor <= idx {
                    (anchor, idx)
                } else {
                    (idx, anchor)
                };
                for i in lo..=hi {
                    entry.selected.insert(i);
                }
                entry.cursor = Some(idx);
            } else if ctrl {
                if !entry.selected.remove(&idx) {
                    entry.selected.insert(idx);
                }
                entry.anchor = Some(idx);
                entry.cursor = Some(idx);
            } else {
                entry.selected.clear();
                entry.selected.insert(idx);
                entry.anchor = Some(idx);
                entry.cursor = Some(idx);
            }
            sync_content_selection_ui(&e, &k, &entry.selected, entry.cursor);
        });
    }
    {
        let ew = edit_window.as_weak();
        let state = Rc::clone(&sel_state);
        edit_window.on_content_select_all(move |kind| {
            let Some(e) = ew.upgrade() else { return };
            let k = kind.to_string();
            let count = match k.as_str() {
                "mods" => e.get_mods().row_count(),
                "resourcepacks" => e.get_texture_packs().row_count(),
                "shaderpacks" => e.get_shader_packs().row_count(),
                _ => 0,
            };
            let mut map = state.borrow_mut();
            let entry = map.entry(k.clone()).or_default();
            entry.selected = (0..count).collect();
            if count > 0 && entry.cursor.is_none() {
                entry.cursor = Some(0);
                entry.anchor = Some(0);
            }
            sync_content_selection_ui(&e, &k, &entry.selected, entry.cursor);
        });
    }
    {
        let ew = edit_window.as_weak();
        let state = Rc::clone(&sel_state);
        edit_window.on_content_clear_selection(move |kind| {
            let Some(e) = ew.upgrade() else { return };
            let k = kind.to_string();
            let mut map = state.borrow_mut();
            let entry = map.entry(k.clone()).or_default();
            entry.selected.clear();
            entry.anchor = None;
            entry.cursor = None;
            sync_content_selection_ui(&e, &k, &entry.selected, None);
        });
    }
    {
        let ew = edit_window.as_weak();
        let state = Rc::clone(&sel_state);
        edit_window.on_content_navigate(move |kind, delta, shift| {
            let Some(e) = ew.upgrade() else { return };
            let k = kind.to_string();
            let count = match k.as_str() {
                "mods" => e.get_mods().row_count(),
                "resourcepacks" => e.get_texture_packs().row_count(),
                "shaderpacks" => e.get_shader_packs().row_count(),
                _ => 0,
            };
            if count == 0 {
                return;
            }
            let mut map = state.borrow_mut();
            let entry = map.entry(k.clone()).or_default();
            let cur = entry.cursor.unwrap_or(0) as i32;
            let next = (cur + delta).clamp(0, (count - 1) as i32) as usize;
            if shift {
                let anchor = entry.anchor.unwrap_or(cur.max(0) as usize);
                entry.anchor = Some(anchor);
                entry.selected.clear();
                let (lo, hi) = if anchor <= next {
                    (anchor, next)
                } else {
                    (next, anchor)
                };
                for i in lo..=hi {
                    entry.selected.insert(i);
                }
                entry.cursor = Some(next);
            } else {
                entry.selected.clear();
                entry.selected.insert(next);
                entry.anchor = Some(next);
                entry.cursor = Some(next);
            }
            sync_content_selection_ui(&e, &k, &entry.selected, entry.cursor);
        });
    }
    {
        let cw = Rc::clone(&confirm_win);
        let act = Rc::clone(&confirm_action);
        let ew = edit_window.as_weak();
        let state = Rc::clone(&sel_state);
        edit_window.on_content_delete_selected(move |kind| {
            let Some(cw) = cw() else { return };
            let Some(e) = ew.upgrade() else { return };
            let k = kind.to_string();
            let files: Vec<SharedString> = {
                let map = state.borrow();
                let indices: Vec<usize> = map
                    .get(&k)
                    .map(|s| {
                        let mut v: Vec<usize> = s.selected.iter().copied().collect();
                        v.sort_unstable();
                        v
                    })
                    .unwrap_or_default();
                match k.as_str() {
                    "mods" => {
                        let m = e.get_mods();
                        let mut out: Vec<SharedString> = indices
                            .into_iter()
                            .filter_map(|i| m.row_data(i).map(|r| r.file_name))
                            .collect();
                        if out.is_empty() && !e.get_selected_mod_file().is_empty() {
                            out.push(e.get_selected_mod_file());
                        }
                        out
                    }
                    "resourcepacks" => {
                        let m = e.get_texture_packs();
                        let mut out: Vec<SharedString> = indices
                            .into_iter()
                            .filter_map(|i| m.row_data(i).map(|r| r.file_name))
                            .collect();
                        if out.is_empty() && !e.get_selected_texture_pack().is_empty() {
                            out.push(e.get_selected_texture_pack());
                        }
                        out
                    }
                    "shaderpacks" => {
                        let m = e.get_shader_packs();
                        let mut out: Vec<SharedString> = indices
                            .into_iter()
                            .filter_map(|i| m.row_data(i).map(|r| r.file_name))
                            .collect();
                        if out.is_empty() && !e.get_selected_shader_pack().is_empty() {
                            out.push(e.get_selected_shader_pack());
                        }
                        out
                    }
                    _ => Vec::new(),
                }
            };
            if files.is_empty() {
                return;
            }
            let count = files.len();
            let label = match k.as_str() {
                "mods" => "mod(s)",
                "resourcepacks" => "resource pack(s)",
                _ => "shader pack(s)",
            };
            cw.set_window_title(localization::message("Delete Selected — CrabMC"));
            cw.set_heading(localization::template("Delete {0} {1}", &[&count, &label]));
            cw.set_message(localization::template(
                "Permanently delete {0} selected {1} from this instance?",
                &[&count, &label],
            ));
            cw.set_confirm_label(localization::message("Delete"));
            cw.set_confirm_variant(SharedString::from("danger"));
            let ew_inner = ew.clone();
            let state_inner = Rc::clone(&state);
            *act.borrow_mut() = Some(Box::new(move || {
                if let Some(e) = ew_inner.upgrade() {
                    for f in &files {
                        match k.as_str() {
                            "mods" => e.invoke_remove_mod_clicked(f.clone()),
                            "resourcepacks" => e.invoke_remove_texture_pack_clicked(f.clone()),
                            "shaderpacks" => e.invoke_remove_shader_pack_clicked(f.clone()),
                            _ => {}
                        }
                    }
                    if let Some(entry) = state_inner.borrow_mut().get_mut(&k) {
                        entry.selected.clear();
                        entry.anchor = None;
                        entry.cursor = None;
                    }
                }
            }));
            center_window_over(cw.window(), e.window());
            let _ = cw.show();
        });
    }
    {
        let ew = edit_window.as_weak();
        let state = Rc::clone(&sel_state);
        edit_window.on_content_toggle_selected_mods(move || {
            let Some(e) = ew.upgrade() else { return };
            let files: Vec<SharedString> = {
                let map = state.borrow();
                let mut indices: Vec<usize> = map
                    .get("mods")
                    .map(|s| s.selected.iter().copied().collect())
                    .unwrap_or_default();
                indices.sort_unstable();
                let m = e.get_mods();
                let mut out: Vec<SharedString> = indices
                    .into_iter()
                    .filter_map(|i| m.row_data(i).map(|r| r.file_name))
                    .collect();
                if out.is_empty() && !e.get_selected_mod_file().is_empty() {
                    out.push(e.get_selected_mod_file());
                }
                out
            };
            for f in files {
                e.invoke_toggle_mod_clicked(f);
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_open_content_file_location(move |kind, _file_name| {
            let Some(e) = ew.upgrade() else { return };
            let id = e.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let dir = content_target_dir(&svc, &inst, ContentKind::from_id(kind.as_str()));
            let _ = std::fs::create_dir_all(&dir);
            let _ = open_in_file_manager(&dir);
        });
    }
    {
        let iw = Rc::clone(&input_win);
        let act = Rc::clone(&input_action);
        let ew_weak = edit_window.as_weak();
        edit_window.on_request_rename_content_dialog(move |kind, file_name| {
            let Some(iw) = iw() else { return };
            let k = kind.to_string();
            let raw = file_name.to_string();
            let stem = raw.strip_suffix(".zip").unwrap_or(&raw).to_string();
            let (win_title, heading, subtitle) = if k == "shaderpacks" {
                (
                    "Rename Shader Pack — CrabMC",
                    "Rename Shader Pack",
                    "Enter a new name for this shader pack.",
                )
            } else {
                (
                    "Rename Texture Pack — CrabMC",
                    "Rename Texture Pack",
                    "Enter a new name for this texture pack.",
                )
            };
            iw.set_window_title(localization::message(win_title));
            iw.set_heading(localization::message(heading));
            iw.set_subtitle(localization::message(subtitle));
            iw.set_input_text(SharedString::from(&stem));
            iw.set_placeholder(localization::message("New name..."));
            iw.set_confirm_label(localization::message("Rename"));
            iw.set_error_message(SharedString::new());
            let ew = ew_weak.clone();
            *act.borrow_mut() = Some(Box::new(move |val| {
                if let Some(w) = ew.upgrade() {
                    w.invoke_rename_content_clicked(kind, file_name, SharedString::from(val));
                }
            }));
            if let Some(p) = ew_weak.upgrade() {
                center_window_over(iw.window(), p.window());
            }
            let _ = iw.show();
            iw.invoke_focus_input();
        });
    }
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_rename_content_clicked(move |kind, old_name, new_name| {
            let Some(e) = ew.upgrade() else { return };
            let trimmed = new_name.trim();
            if trimmed.is_empty()
                || trimmed.contains('/')
                || trimmed.contains('\\')
                || trimmed.contains("..")
            {
                e.set_error_message(localization::message("Invalid file name."));
                return;
            }
            let id = e.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let ck = ContentKind::from_id(kind.as_str());
            let dir = content_target_dir(&svc, &inst, ck);
            let old_str = old_name.to_string();
            let old_path = dir.join(&old_str);
            if !old_path.exists() {
                e.set_error_message(localization::message("File no longer exists."));
                return;
            }
            let final_name = if old_str.ends_with(".zip") && !trimmed.ends_with(".zip") {
                format!("{trimmed}.zip")
            } else {
                trimmed.to_string()
            };
            if final_name == old_str {
                return;
            }
            let new_path = dir.join(&final_name);
            if new_path.exists() {
                e.set_error_message(localization::message(
                    "A file with that name already exists.",
                ));
                return;
            }
            if let Err(err) = std::fs::rename(&old_path, &new_path) {
                e.set_error_message(SharedString::from(format!("Could not rename: {err}")));
                return;
            }
            let mut idx = ModIndex::load(&dir);
            if let Some(mut rec) = idx.find_by_file(&old_str).cloned() {
                idx.remove_by_file(&old_str);
                rec.file_name = final_name.clone();
                idx.upsert(rec);
                let _ = idx.save(&dir);
            }
            e.set_error_message(SharedString::new());
            match ck {
                ContentKind::ShaderPack => {
                    e.set_selected_shader_pack(SharedString::from(&final_name));
                    e.invoke_refresh_shader_packs_clicked();
                }
                _ => {
                    e.set_selected_texture_pack(SharedString::from(&final_name));
                    e.invoke_refresh_texture_packs_clicked();
                }
            }
        });
    }
    {
        let ew = edit_window.as_weak();
        edit_window.on_copy_server_address_clicked(move |address| {
            let Some(e) = ew.upgrade() else { return };
            let addr = address.to_string();
            if addr.is_empty() {
                return;
            }
            match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(&addr)) {
                Ok(()) => {
                    e.set_error_message(SharedString::new());
                    e.set_status_message(localization::template(
                        "Server address copied: {0}",
                        &[&addr],
                    ));
                }
                Err(err) => {
                    e.set_error_message(SharedString::from(format!(
                        "Could not copy address: {err}"
                    )));
                }
            }
        });
    }

    // ReviewModsWindow (janela nativa para revisão de mods selecionados no DownloadModsWindow)
    REVIEW_MODS_WIN.with(|cell| {
        *cell.borrow_mut() = Some(review_win.as_weak());
    });
    {
        let rw = review_win.as_weak();
        review_win.on_cancelled(move || {
            let Some(rw) = rw.upgrade() else { return };
            window_sizes::hide(rw.window());
            rw.set_review_items(ModelRc::default());
        });
    }
    {
        let rw = review_win.as_weak();
        let catalog = Rc::downgrade(content_catalog);
        review_win.on_confirm_install(move || {
            let Some(rw) = rw.upgrade() else { return };
            window_sizes::hide(rw.window());
            rw.set_review_items(ModelRc::default());
            let current = catalog
                .upgrade()
                .and_then(|slot| slot.borrow().as_ref().map(|session| session.0.as_weak()));
            if let Some(dm) = current.and_then(|weak| weak.upgrade()) {
                dm.invoke_confirm_download_clicked();
            }
        });
    }
}

/// Computes the next instance ID for 2D arrow-key navigation across visual grid rows.
///
/// Each element in `rows` represents a visual row of visible instance IDs (already
/// excluding collapsed groups and chunked by the current column count).
fn navigate_instance_grid_target(
    rows: &[Vec<String>],
    current_id: &str,
    direction: &str,
) -> Option<String> {
    if rows.is_empty() {
        return None;
    }
    let pos = rows
        .iter()
        .enumerate()
        .find_map(|(r, row)| row.iter().position(|id| id == current_id).map(|c| (r, c)));
    let Some((r, c)) = pos else {
        return match direction {
            "left" | "up" => rows.last().and_then(|row| row.last()).cloned(),
            _ => rows.first().and_then(|row| row.first()).cloned(),
        };
    };
    match direction {
        "left" => {
            if c > 0 {
                Some(rows[r][c - 1].clone())
            } else if r > 0 {
                rows[r - 1].last().cloned()
            } else {
                None
            }
        }
        "right" => {
            if c + 1 < rows[r].len() {
                Some(rows[r][c + 1].clone())
            } else if r + 1 < rows.len() {
                rows[r + 1].first().cloned()
            } else {
                None
            }
        }
        "up" => {
            if r > 0 {
                let prev = &rows[r - 1];
                prev.get(c.min(prev.len().saturating_sub(1))).cloned()
            } else {
                None
            }
        }
        "down" => {
            if r + 1 < rows.len() {
                let next = &rows[r + 1];
                next.get(c.min(next.len().saturating_sub(1))).cloned()
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod grid_navigation_tests {
    use super::navigate_instance_grid_target;

    fn rows(data: &[&[&str]]) -> Vec<Vec<String>> {
        data.iter()
            .map(|r| r.iter().map(|s| (*s).to_string()).collect())
            .collect()
    }

    #[test]
    fn flat_grid_navigation_moves_in_all_directions() {
        let grid = rows(&[&["a", "b", "c"], &["d", "e"]]);
        assert_eq!(
            navigate_instance_grid_target(&grid, "b", "left").as_deref(),
            Some("a")
        );
        assert_eq!(
            navigate_instance_grid_target(&grid, "b", "right").as_deref(),
            Some("c")
        );
        assert_eq!(
            navigate_instance_grid_target(&grid, "c", "right").as_deref(),
            Some("d")
        );
        assert_eq!(
            navigate_instance_grid_target(&grid, "d", "left").as_deref(),
            Some("c")
        );
        assert_eq!(
            navigate_instance_grid_target(&grid, "c", "down").as_deref(),
            Some("e")
        );
        assert_eq!(
            navigate_instance_grid_target(&grid, "e", "up").as_deref(),
            Some("b")
        );
        assert_eq!(navigate_instance_grid_target(&grid, "a", "up"), None);
        assert_eq!(navigate_instance_grid_target(&grid, "d", "down"), None);
    }

    #[test]
    fn missing_selection_picks_first_or_last() {
        let grid = rows(&[&["g1_a", "g1_b"], &["g2_a"]]);
        assert_eq!(
            navigate_instance_grid_target(&grid, "", "down").as_deref(),
            Some("g1_a")
        );
        assert_eq!(
            navigate_instance_grid_target(&grid, "", "up").as_deref(),
            Some("g2_a")
        );
    }
}

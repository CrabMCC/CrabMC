use crate::app::{
    ConfirmDialogWindow, DropdownOption, LocalSkinsWarningWindow, MainWindow, Services,
    SettingsWindow, SkinLibraryItem, SkinManagerWindow, TaskProgressWindow, Theme,
    ThemeBroadcaster, dispose_owned, localization, pick_file_with_filter, reload_account_state,
    save_config, update_account_avatar_views, window_positioning, window_sizes,
};
use crab_launcher::core::auth::account::AccountKind;
use crab_launcher::core::auth::skin_renderer::{
    PreviewCamera, RenderedFrame, SkinPreviewRenderer, placeholder_mannequin_skin,
    render_cape_thumbnail, render_skin_card_thumbnail, shortest_angle_delta_deg,
};
use crab_launcher::core::auth::skins::{
    CapeLibrary, LocalCapeEntry, LocalSkinEntry, MinecraftProfileState, SkinLibrary, SkinVariant,
    decode_cape_png, is_valid_microsoft_account, sha256_hex, validate_skin_png,
};
use crab_launcher::error::LauncherError;
use image::RgbaImage;
use slint::{
    ComponentHandle, Image, ModelRc, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel,
    Weak,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

const PREVIEW_WIDTH: u32 = 300;
const PREVIEW_HEIGHT: u32 = 360;
const CAMERA_TRANSITION_MS: f32 = 440.0;

thread_local! {
    static SKIN_MANAGER: RefCell<Option<SkinManagerUi>> = const { RefCell::new(None) };
}

pub(in crate::app) fn shutdown() {
    if let Some(mut ui) = SKIN_MANAGER.with(|slot| slot.borrow_mut().take()) {
        ui.cancel_camera_transition();
        ui.cancel_active_op();
        for window in [
            ui.window.as_ref().map(ComponentHandle::window),
            ui.progress.as_ref().map(ComponentHandle::window),
            ui.confirm_delete.as_ref().map(ComponentHandle::window),
            ui.local_skins_warning.as_ref().map(ComponentHandle::window),
        ]
        .into_iter()
        .flatten()
        {
            let _ = window.hide();
        }
    }
}

struct CameraTransition {
    start: PreviewCamera,
    target_yaw: f32,
    target_pitch: f32,
    started_at: Instant,
    duration_ms: f32,
}

struct SkinManagerUi {
    main: Weak<MainWindow>,
    settings: Weak<SettingsWindow>,
    themes: ThemeBroadcaster,
    services: Services,
    window: Option<SkinManagerWindow>,
    progress: Option<TaskProgressWindow>,
    confirm_delete: Option<ConfirmDialogWindow>,
    pending_delete_skin_id: Option<String>,
    local_skins_warning: Option<LocalSkinsWarningWindow>,
    pending_warning_account: Option<(String, bool)>,

    account_id: String,
    account_username: String,
    account_kind: AccountKind,
    profile: Option<MinecraftProfileState>,
    active_skin_sha256: Option<String>,
    active_skin_image: Option<RgbaImage>,
    equipped_local_skin_id: Option<String>,
    equipped_local_cape_id: Option<String>,
    equipped_variant: SkinVariant,
    local_skins: Vec<LocalSkinEntry>,
    local_skin_images: HashMap<String, RgbaImage>,
    local_capes: Vec<LocalCapeEntry>,
    cape_images: HashMap<String, RgbaImage>,

    selected_skin_id: Option<String>,
    selected_variant: SkinVariant,
    selected_cape_id: Option<String>,
    preview_elytra: bool,
    camera: PreviewCamera,
    camera_transition: Option<CameraTransition>,
    camera_timer: Timer,
    active_op: Option<CancellationToken>,
    fetching_initial_profile: bool,
    session: CancellationToken,
}

fn with_ui(f: impl FnOnce(&mut SkinManagerUi)) {
    SKIN_MANAGER.with(|cell| {
        if let Some(ui) = cell.borrow_mut().as_mut() {
            f(ui);
        }
    });
}

pub(crate) fn wire(main: &MainWindow, themes: &ThemeBroadcaster, services: &Services) {
    SKIN_MANAGER.with(|cell| {
        *cell.borrow_mut() = Some(SkinManagerUi {
            main: main.as_weak(),
            settings: Weak::default(),
            themes: themes.clone(),
            services: services.clone(),
            window: None,
            progress: None,
            confirm_delete: None,
            pending_delete_skin_id: None,
            local_skins_warning: None,
            pending_warning_account: None,
            account_id: String::new(),
            account_username: String::new(),
            account_kind: AccountKind::Microsoft,
            profile: None,
            active_skin_sha256: None,
            active_skin_image: None,
            equipped_local_skin_id: None,
            equipped_local_cape_id: None,
            equipped_variant: SkinVariant::Classic,
            local_skins: Vec::new(),
            local_skin_images: HashMap::new(),
            local_capes: Vec::new(),
            cape_images: HashMap::new(),
            selected_skin_id: None,
            selected_variant: SkinVariant::Classic,
            selected_cape_id: None,
            preview_elytra: false,
            camera: PreviewCamera::default(),
            camera_transition: None,
            camera_timer: Timer::default(),
            active_op: None,
            fetching_initial_profile: false,
            session: CancellationToken::new(),
        });
    });

    let services_for_main = services.clone();
    main.on_manage_skins_clicked(move || {
        let active_id = services_for_main.state.lock().ok().and_then(|g| {
            g.accounts
                .iter()
                .find(|a| a.is_default)
                .or_else(|| g.accounts.first())
                .map(|a| a.id.clone())
        });
        if let Some(id) = active_id {
            with_ui(|ui| ui.open_for_account(&id, false));
        }
    });
}

use super::skin_downloader_ui;

pub(crate) fn sync_mosaicary_enabled(enabled: bool) {
    if !enabled {
        skin_downloader_ui::close();
    }
    with_ui(|ui| {
        if let Some(win) = &ui.window {
            win.set_mosaicary_enabled(enabled);
        }
    });
}

pub(crate) fn on_external_skin_downloaded(entry: LocalSkinEntry, img: RgbaImage) {
    with_ui(|ui| {
        let id = entry.id.clone();
        ui.local_skin_images.insert(id.clone(), img);
        ui.local_skins.retain(|s| s.id != id);
        ui.local_skins.push(entry);
        ui.selected_skin_id = Some(id);
        ui.sync_library_model();
        ui.sync_selection_ui();
        ui.render_preview();
    });
}

pub(crate) fn wire_settings(settings: &SettingsWindow) {
    with_ui(|ui| ui.settings = settings.as_weak());
    settings.on_manage_skins_clicked(move |account_id| {
        let id = account_id.to_string();
        with_ui(|ui| ui.open_for_account(&id, true));
    });
}

impl SkinManagerUi {
    fn ensure_window(&mut self) -> bool {
        if self.window.is_none() {
            let win = match SkinManagerWindow::new() {
                Ok(w) => w,
                Err(error) => {
                    tracing::error!("Could not create SkinManagerWindow: {error}");
                    return false;
                }
            };
            self.themes.set_skin_manager(win.as_weak());
            self.themes
                .apply_cached_to_theme(&win.global::<Theme>(), false);
            window_sizes::remember(win.window(), "skin-manager");
            wire_window_callbacks(&win);
            self.window = Some(win);
        }

        true
    }

    fn ensure_progress(&mut self) {
        if self.progress.is_none()
            && let Ok(progress) = TaskProgressWindow::new()
        {
            self.themes.set_skin_manager_progress(progress.as_weak());
            self.themes
                .apply_cached_to_theme(&progress.global::<Theme>(), false);
            progress.set_task_kind(SharedString::from("account-skin"));
            progress.on_abort_confirmed(|| {
                with_ui(|ui| ui.cancel_active_op());
            });
            progress.on_hide_clicked(|| {
                with_ui(|ui| ui.hide_progress());
            });
            progress.window().on_close_requested(|| {
                with_ui(Self::cancel_active_op);
                slint::CloseRequestResponse::KeepWindowShown
            });
            self.progress = Some(progress);
        }
    }

    fn ensure_confirmation(&mut self) {
        if self.confirm_delete.is_none()
            && let Ok(confirm) = ConfirmDialogWindow::new()
        {
            self.themes.set_skin_manager_confirm(confirm.as_weak());
            self.themes
                .apply_cached_to_theme(&confirm.global::<Theme>(), false);
            confirm.on_confirmed(|| {
                with_ui(|ui| ui.confirm_remove_skin());
            });
            confirm.on_cancelled(|| {
                with_ui(|ui| ui.cancel_remove_skin());
            });
            confirm.window().on_close_requested(|| {
                with_ui(Self::cancel_remove_skin);
                slint::CloseRequestResponse::KeepWindowShown
            });
            self.confirm_delete = Some(confirm);
        }
    }

    fn ensure_local_skins_warning(&mut self) -> bool {
        if self.local_skins_warning.is_none() {
            let Ok(warn_win) = LocalSkinsWarningWindow::new() else {
                return false;
            };
            self.themes
                .set_skin_manager_local_skins_warning(warn_win.as_weak());
            self.themes
                .apply_cached_to_theme(&warn_win.global::<Theme>(), false);
            warn_win.on_confirmed(|| {
                with_ui(|ui| ui.confirm_enable_local_skins_and_open());
            });
            warn_win.on_cancelled(|| {
                with_ui(|ui| ui.cancel_local_skins_warning());
            });
            warn_win.window().on_close_requested(|| {
                with_ui(Self::cancel_local_skins_warning);
                slint::CloseRequestResponse::KeepWindowShown
            });
            self.local_skins_warning = Some(warn_win);
        }
        true
    }

    fn show_from_origin(
        &self,
        window: &slint::Window,
        from_settings: bool,
        width: f32,
        height: f32,
    ) {
        let settings = self.settings.upgrade().filter(|_| from_settings);
        let main = self.main.upgrade();
        if let Some(owner) = settings
            .as_ref()
            .map(ComponentHandle::window)
            .or_else(|| main.as_ref().map(ComponentHandle::window))
        {
            window_positioning::show_modal_over(window, owner, width, height);
        } else {
            window_positioning::set_dialog_owner(window, None);
            let _ = window.show();
        }
    }

    fn show_local_skins_warning(&mut self, account_id: String, from_settings: bool) {
        if !self.ensure_local_skins_warning() {
            return;
        }
        self.pending_warning_account = Some((account_id, from_settings));
        if let Some(warn_win) = &self.local_skins_warning {
            warn_win.set_enable_checked(false);
            self.show_from_origin(warn_win.window(), from_settings, 440.0, 212.0);
        }
    }

    fn cancel_local_skins_warning(&mut self) {
        self.pending_warning_account = None;
        dispose_owned(
            &mut self.local_skins_warning,
            "skin_warning_component_destroyed",
        );
    }

    fn confirm_enable_local_skins_and_open(&mut self) {
        if let Some(warn_win) = &self.local_skins_warning {
            if !warn_win.get_enable_checked() {
                return;
            }
            dispose_owned(
                &mut self.local_skins_warning,
                "skin_warning_component_destroyed",
            );
        }
        let Some((account_id, from_settings)) = self.pending_warning_account.take() else {
            return;
        };

        // Habilita Crab Local Skins globalmente e persiste atomicamente em config.json.
        let cfg_opt = self.services.state.lock().ok().map(|mut g| {
            g.config.minecraft.tweaks.local_skins = true;
            g.config.clone()
        });
        if let Some(sw) = self.settings.upgrade() {
            sw.set_local_skins(true);
        }
        if let Some(cfg) = cfg_opt {
            let paths = self.services.paths.clone();
            self.services.rt.clone().spawn(async move {
                let _ = save_config(&paths, &cfg).await;
            });
        }

        self.open_for_account(&account_id, from_settings);
    }

    fn open_for_account(&mut self, account_id: &str, from_settings: bool) {
        let account_info = self.services.state.lock().ok().and_then(|g| {
            let view_mode = g.config.appearance.skin_library_view_mode.clone();
            let local_skins_enabled = g.config.minecraft.tweaks.local_skins;
            g.accounts
                .iter()
                .find(|a| {
                    a.id == account_id
                        && (a.kind == AccountKind::Offline || is_valid_microsoft_account(a))
                })
                .map(|a| {
                    (
                        a.id.clone(),
                        a.username.clone(),
                        a.kind,
                        a.local_skin_id.clone(),
                        a.local_skin_variant.clone(),
                        a.local_cape_id.clone(),
                        view_mode,
                        local_skins_enabled,
                    )
                })
        });
        let Some((
            id,
            username,
            kind,
            local_skin_id,
            local_skin_variant,
            local_cape_id,
            view_mode,
            local_skins_enabled,
        )) = account_info
        else {
            return;
        };

        if kind == AccountKind::Offline && !local_skins_enabled {
            self.show_local_skins_warning(id, from_settings);
            return;
        }

        if !self.ensure_window() {
            return;
        }

        self.session.cancel();
        self.session = CancellationToken::new();
        let is_offline = kind == AccountKind::Offline;
        self.cancel_active_op();
        self.cancel_camera_transition();
        self.pending_delete_skin_id = None;
        self.account_id = id.clone();
        self.account_username = username.clone();
        self.account_kind = kind;
        self.profile = None;
        self.active_skin_sha256 = None;
        self.active_skin_image = None;
        self.equipped_local_skin_id = if is_offline { local_skin_id } else { None };
        self.equipped_local_cape_id = if is_offline { local_cape_id } else { None };
        self.local_capes.clear();
        self.cape_images.clear();
        self.selected_skin_id = None;
        self.selected_cape_id = None;
        self.selected_variant = if is_offline {
            local_skin_variant
                .as_deref()
                .map(SkinVariant::from_api)
                .unwrap_or(SkinVariant::Classic)
        } else {
            SkinVariant::Classic
        };
        self.equipped_variant = self.selected_variant;
        self.preview_elytra = false;
        self.camera = PreviewCamera::default();

        if let Some(win) = &self.window {
            let normalized_mode = if view_mode == "grid" { "grid" } else { "list" };
            let mosaicary_enabled = self
                .services
                .state
                .lock()
                .map(|g| g.config.services.mosaicary_enabled)
                .unwrap_or(true);
            win.set_is_offline_account(is_offline);
            win.set_mosaicary_enabled(mosaicary_enabled);
            win.set_preview_elytra(false);
            win.set_library_view_mode(SharedString::from(normalized_mode));
            win.set_notice_text(SharedString::new());
            win.set_notice_kind(SharedString::from("info"));
            win.set_show_import_bar(false);
            win.set_import_input(SharedString::new());
            win.set_editing_skin_id(SharedString::new());
            win.set_editing_skin_name(SharedString::new());
            win.set_selected_variant(SharedString::from(self.selected_variant.label()));
            win.set_can_apply_skin(false);
            win.set_can_equip_cape(false);
            win.set_has_capes(false);
            win.set_has_cape_preview(false);
            win.set_equipped_cape_id(SharedString::new());
            win.set_selected_cape_id(SharedString::new());
            win.set_selected_cape_label(localization::message("No Cape"));
            win.set_selected_cape_icon(win.global::<Theme>().get_icon_x());
            win.set_selected_skin_id(SharedString::new());
            win.set_selected_skin_name(SharedString::new());

            self.show_from_origin(win.window(), from_settings, 826.0, 550.0);
        }

        self.render_preview();
        if is_offline {
            self.load_offline_library();
        } else {
            self.load_profile_and_library();
        }
    }

    fn set_library_view_mode(&self, mode: String) {
        let normalized = if mode == "grid" { "grid" } else { "list" }.to_string();
        if let Ok(mut state) = self.services.state.lock() {
            state.config.appearance.skin_library_view_mode = normalized;
            let config = state.config.clone();
            drop(state);
            let paths = self.services.paths.clone();
            self.services.rt.clone().spawn(async move {
                let _ = save_config(&paths, &config).await;
            });
        }
    }

    fn show_notice(&self, kind: &str, message: SharedString) {
        if let Some(win) = &self.window {
            // Reset text first so re-showing a notice restarts the auto-hide timer cleanly
            win.set_notice_text(SharedString::new());
            win.set_notice_kind(SharedString::from(kind));
            win.set_notice_text(message);
        }
    }

    fn close(&mut self) {
        skin_downloader_ui::close();
        self.fetching_initial_profile = false;
        self.session.cancel();
        self.cancel_active_op();
        self.cancel_camera_transition();
        self.cancel_remove_skin();
        dispose_owned(&mut self.window, "skin_manager_component_destroyed");

        self.profile = None;
        self.active_skin_sha256 = None;
        self.active_skin_image = None;
        self.local_skins.clear();
        self.local_skins.shrink_to_fit();
        self.local_skin_images.clear();
        self.local_skin_images.shrink_to_fit();
        self.local_capes.clear();
        self.local_capes.shrink_to_fit();
        self.cape_images.clear();
        self.cape_images.shrink_to_fit();
    }

    fn clear_notice(&self) {
        if let Some(win) = &self.window {
            win.set_notice_text(SharedString::new());
        }
    }

    fn animate_camera_to(&mut self, target_yaw: f32, target_pitch: f32) {
        let disable_effects = self
            .window
            .as_ref()
            .is_some_and(|w| w.global::<Theme>().get_disable_special_effects());

        let yaw_diff = shortest_angle_delta_deg(self.camera.yaw_deg, target_yaw).abs();
        let pitch_diff = (target_pitch - self.camera.pitch_deg).abs();
        if yaw_diff < 0.25 && pitch_diff < 0.25 {
            self.cancel_camera_transition();
            return;
        }

        if disable_effects {
            self.cancel_camera_transition();
            self.camera.yaw_deg = target_yaw;
            self.camera.pitch_deg = target_pitch;
            self.render_preview();
            return;
        }

        self.camera_transition = Some(CameraTransition {
            start: self.camera,
            target_yaw,
            target_pitch,
            started_at: Instant::now(),
            duration_ms: CAMERA_TRANSITION_MS,
        });
        self.camera_timer
            .start(TimerMode::Repeated, Duration::from_millis(16), || {
                with_ui(|ui| ui.step_camera_transition());
            });
    }

    fn step_camera_transition(&mut self) {
        let Some(ref tr) = self.camera_transition else {
            self.camera_timer.stop();
            return;
        };
        let elapsed_ms = tr.started_at.elapsed().as_secs_f32() * 1000.0;
        let raw_t = (elapsed_ms / tr.duration_ms).clamp(0.0, 1.0);
        // Smooth cubic ease-out
        let eased_t = 1.0 - (1.0 - raw_t).powi(3);
        self.camera = PreviewCamera::lerp_angles(tr.start, tr.target_yaw, tr.target_pitch, eased_t);
        self.render_preview();

        if raw_t >= 1.0 {
            self.camera_transition = None;
            self.camera_timer.stop();
        }
    }

    fn cancel_camera_transition(&mut self) {
        self.camera_transition = None;
        self.camera_timer.stop();
    }

    fn show_progress(&mut self, title: &str, step: &str) -> CancellationToken {
        self.cancel_active_op();
        let cancel = CancellationToken::new();
        self.active_op = Some(cancel.clone());
        self.ensure_progress();

        if let Some(win) = &self.window {
            win.set_busy(true);
            self.clear_notice();
        }

        if let Some(progress) = &self.progress {
            progress.set_task_title(localization::message(title));
            progress.set_step_text(localization::message(step));
            progress.set_error_message(SharedString::new());
            progress.set_is_finished(false);
            progress.set_elapsed_seconds(0);
            if let Some(win) = &self.window {
                window_positioning::show_modal_over(progress.window(), win.window(), 340.0, 156.0);
            } else {
                let _ = progress.show();
            }
        }
        cancel
    }

    fn finish_progress(&mut self) {
        self.fetching_initial_profile = false;
        self.active_op = None;
        if let Some(win) = &self.window {
            win.set_busy(false);
        }
        self.hide_progress();
    }

    fn hide_progress(&mut self) {
        if let Some(progress) = &self.progress {
            let _ = progress.hide();
        }
        let _ = slint::invoke_from_event_loop(|| {
            with_ui(|ui| {
                if ui.active_op.is_none() {
                    dispose_owned(&mut ui.progress, "skin_progress_component_destroyed");
                }
            });
        });
    }

    fn cancel_active_op(&mut self) {
        let close_skin_manager = self.fetching_initial_profile;
        self.fetching_initial_profile = false;
        if let Some(token) = self.active_op.take() {
            token.cancel();
        }
        if let Some(win) = &self.window {
            win.set_busy(false);
        }
        self.hide_progress();
        if close_skin_manager {
            self.close();
        }
    }

    fn request_remove_skin(&mut self, skin_id: String) {
        let Some(entry) = self.local_skins.iter().find(|s| s.id == skin_id) else {
            return;
        };
        let skin_name = entry.name.clone();
        self.ensure_confirmation();
        self.pending_delete_skin_id = Some(skin_id);

        if let Some(confirm) = &self.confirm_delete {
            confirm.set_window_title(localization::message("Remove Skin — CrabMC"));
            confirm.set_heading(localization::message("Remove Skin"));
            confirm.set_message(localization::template(
                "Are you sure you want to remove '{0}' from your local skin library?",
                &[&skin_name],
            ));
            confirm.set_confirm_label(localization::message("Remove"));
            confirm.set_confirm_variant(SharedString::from("danger"));
            if let Some(win) = &self.window {
                window_positioning::show_modal_over(confirm.window(), win.window(), 400.0, 176.0);
            } else {
                let _ = confirm.show();
            }
        }
    }

    fn confirm_remove_skin(&mut self) {
        dispose_owned(
            &mut self.confirm_delete,
            "skin_confirmation_component_destroyed",
        );
        if let Some(skin_id) = self.pending_delete_skin_id.take() {
            self.remove_skin(skin_id);
        }
    }

    fn cancel_remove_skin(&mut self) {
        self.pending_delete_skin_id = None;
        dispose_owned(
            &mut self.confirm_delete,
            "skin_confirmation_component_destroyed",
        );
    }

    fn load_offline_library(&mut self) {
        let session = self.session.clone();
        let account_id = self.account_id.clone();
        let services = self.services.clone();

        services.rt.clone().spawn(async move {
            let skin_library = SkinLibrary::new(services.paths.clone());
            let cape_library = CapeLibrary::new(services.paths.clone());

            let entries: Vec<LocalSkinEntry> =
                skin_library.load_entries().await.unwrap_or_default();
            let mut decoded_locals: HashMap<String, RgbaImage> = HashMap::new();
            for entry in &entries {
                let path = skin_library.skin_file_path(entry);
                if let Ok(bytes) = tokio::fs::read(&path).await
                    && let Ok(img) = validate_skin_png(&bytes)
                {
                    decoded_locals.insert(entry.id.clone(), img);
                }
            }

            let capes: Vec<LocalCapeEntry> = cape_library.load_entries().await.unwrap_or_default();
            let mut decoded_capes: HashMap<String, RgbaImage> = HashMap::new();
            for cape in &capes {
                let path = cape_library.cape_file_path(cape);
                if let Ok(bytes) = tokio::fs::read(&path).await
                    && let Ok(img) = decode_cape_png(&bytes)
                {
                    decoded_capes.insert(cape.id.clone(), img);
                }
            }

            let _ = slint::invoke_from_event_loop(move || {
                with_ui(|ui| {
                    if session.is_cancelled()
                        || ui.account_id != account_id
                        || ui.account_kind != AccountKind::Offline
                    {
                        return;
                    }
                    ui.local_skins = entries;
                    ui.local_skin_images = decoded_locals;
                    ui.local_capes = capes;
                    ui.cape_images = decoded_capes;

                    if let Some(ref equipped_id) = ui.equipped_local_skin_id.clone() {
                        if let Some(matched) = ui.local_skins.iter().find(|s| s.id == *equipped_id)
                        {
                            ui.selected_skin_id = Some(matched.id.clone());
                            ui.active_skin_image = ui.local_skin_images.get(&matched.id).cloned();
                            if matched.cape_id.is_some() {
                                ui.selected_cape_id = matched.cape_id.clone();
                            } else {
                                ui.selected_cape_id = ui.equipped_local_cape_id.clone();
                            }
                        } else {
                            ui.selected_cape_id = ui.equipped_local_cape_id.clone();
                        }
                    } else {
                        ui.selected_cape_id = ui.equipped_local_cape_id.clone();
                    }

                    // Ensure selected_cape_id still exists in local_capes
                    if let Some(ref cid) = ui.selected_cape_id
                        && !ui.local_capes.iter().any(|c| c.id == *cid)
                    {
                        ui.selected_cape_id = None;
                    }

                    ui.sync_library_model();
                    ui.sync_capes_model();
                    ui.sync_selection_ui();
                    ui.render_preview();
                });
            });
        });
    }

    fn import_cape_png_file(&mut self) {
        if self.account_kind != AccountKind::Offline {
            return;
        }
        let services = self.services.clone();
        let session = self.session.clone();
        let account_id = self.account_id.clone();

        services.rt.clone().spawn(async move {
            let picked = tokio::task::spawn_blocking(|| {
                pick_file_with_filter("Import Cape PNG", "PNG Images|*.png")
            })
            .await
            .ok()
            .flatten();

            let Some(path) = picked else {
                return;
            };

            let cape_library = CapeLibrary::new(services.paths.clone());
            let result = async {
                let entry = cape_library.import_from_file(&path).await?;
                let cape_path = cape_library.cape_file_path(&entry);
                let bytes =
                    tokio::fs::read(&cape_path)
                        .await
                        .map_err(|source| LauncherError::Io {
                            path: cape_path,
                            source,
                        })?;
                let img = decode_cape_png(&bytes)?;
                Ok::<_, LauncherError>((entry, img))
            }
            .await;

            let _ = slint::invoke_from_event_loop(move || {
                with_ui(|ui| {
                    if session.is_cancelled()
                        || ui.account_id != account_id
                        || ui.account_kind != AccountKind::Offline
                    {
                        return;
                    }
                    match result {
                        Ok((entry, img)) => {
                            let cape_id = entry.id.clone();
                            let cape_name = entry.name.clone();
                            ui.cape_images.insert(cape_id.clone(), img);
                            if !ui.local_capes.iter().any(|c| c.id == cape_id) {
                                ui.local_capes.push(entry);
                            }
                            ui.selected_cape_id = Some(cape_id);
                            ui.sync_capes_model();
                            ui.sync_selection_ui();
                            ui.render_preview();
                            ui.animate_camera_to(
                                PreviewCamera::BACK_YAW,
                                PreviewCamera::BACK_PITCH,
                            );
                            ui.show_notice(
                                "success",
                                localization::template("Imported cape '{0}'.", &[&cape_name]),
                            );
                        }
                        Err(error) => {
                            ui.show_notice("error", SharedString::from(error.to_string()));
                        }
                    }
                });
            });
        });
    }

    fn load_profile_and_library(&mut self) {
        let cancel = self.show_progress("Loading Minecraft Profile", "Fetching skin and capes...");
        self.fetching_initial_profile = true;
        let session = self.session.clone();
        let account_id = self.account_id.clone();
        let services = self.services.clone();

        services.rt.clone().spawn(async move {
            let library = SkinLibrary::new(services.paths.clone());
            let entries_res = library.load_entries().await;

            let mut decoded_locals: HashMap<String, RgbaImage> = HashMap::new();
            let entries = match entries_res {
                Ok(list) => {
                    for entry in &list {
                        let path = library.skin_file_path(entry);
                        if let Ok(bytes) = tokio::fs::read(&path).await
                            && let Ok(img) = validate_skin_png(&bytes)
                        {
                            decoded_locals.insert(entry.id.clone(), img);
                        }
                    }
                    list
                }
                Err(_) => Vec::new(),
            };

            let profile_res = services
                .account_manager
                .fetch_profile_skins_and_capes(&account_id, &cancel)
                .await;

            let mut active_skin_img: Option<RgbaImage> = None;
            let mut active_skin_hash: Option<String> = None;
            let mut cape_imgs: HashMap<String, RgbaImage> = HashMap::new();

            if let Ok(ref profile) = profile_res {
                if let Some(ref skin_url) = profile.active_skin_url
                    && let Ok(bytes) = library
                        .fetch_cached_remote_skin(&services.http_client, skin_url, &cancel)
                        .await
                {
                    active_skin_hash = Some(sha256_hex(&bytes));
                    if let Ok(img) = validate_skin_png(&bytes) {
                        active_skin_img = Some(img);
                    }
                }
                for cape in &profile.capes {
                    if cancel.is_cancelled() {
                        break;
                    }
                    if let Ok(bytes) = library
                        .fetch_cached_cape(&services.http_client, &cape.url, &cancel)
                        .await
                        && let Ok(img) = decode_cape_png(&bytes)
                    {
                        cape_imgs.insert(cape.id.clone(), img);
                    }
                }
                reload_account_state(&services).await;
            }

            let _ = slint::invoke_from_event_loop(move || {
                with_ui(|ui| {
                    if session.is_cancelled() || ui.account_id != account_id {
                        return;
                    }
                    ui.finish_progress();
                    ui.local_skins = entries;
                    ui.local_skin_images = decoded_locals;
                    ui.cape_images = cape_imgs;
                    ui.active_skin_image = active_skin_img;
                    ui.active_skin_sha256 = active_skin_hash;

                    match profile_res {
                        Ok(profile) => {
                            ui.selected_variant = profile.active_skin_variant;
                            ui.selected_cape_id = profile.active_cape().map(|c| c.id.clone());
                            ui.profile = Some(profile);
                            if let Some(ref hash) = ui.active_skin_sha256
                                && let Some(matched) =
                                    ui.local_skins.iter().find(|s| s.sha256 == *hash)
                            {
                                ui.selected_skin_id = Some(matched.id.clone());
                                if matched.cape_id.is_some() {
                                    ui.selected_cape_id = matched.cape_id.clone();
                                }
                            }
                            ui.refresh_account_header_avatar();
                            update_account_avatar_views(ui.services.clone(), Some(ui.main.clone()));
                        }
                        Err(LauncherError::Cancelled) => {}
                        Err(error) => {
                            ui.show_notice("error", SharedString::from(error.to_string()));
                        }
                    }

                    ui.sync_library_model();
                    ui.sync_capes_model();
                    ui.sync_selection_ui();
                    ui.render_preview();
                });
            });
        });
    }

    fn import_png_file(&mut self) {
        let services = self.services.clone();
        let session = self.session.clone();
        let account_id = self.account_id.clone();

        services.rt.clone().spawn(async move {
            let picked = tokio::task::spawn_blocking(|| {
                pick_file_with_filter("Import Skin PNG", "PNG Images|*.png")
            })
            .await
            .ok()
            .flatten();

            let Some(path) = picked else {
                return;
            };

            let library = SkinLibrary::new(services.paths.clone());
            let result = async {
                let entry = library.import_from_file(&path).await?;
                let bytes = tokio::fs::read(library.skin_file_path(&entry))
                    .await
                    .map_err(|source| LauncherError::Io {
                        path: library.skin_file_path(&entry),
                        source,
                    })?;
                let img = validate_skin_png(&bytes)?;
                Ok::<_, LauncherError>((entry, img))
            }
            .await;

            let _ = slint::invoke_from_event_loop(move || {
                with_ui(|ui| {
                    if session.is_cancelled() || ui.account_id != account_id {
                        return;
                    }
                    match result {
                        Ok((entry, img)) => {
                            let id = entry.id.clone();
                            let name = entry.name.clone();
                            ui.local_skin_images.insert(id.clone(), img);
                            ui.local_skins.push(entry);
                            ui.selected_skin_id = Some(id);
                            ui.sync_library_model();
                            ui.sync_selection_ui();
                            ui.render_preview();
                            ui.animate_camera_to(
                                PreviewCamera::FRONT_YAW,
                                PreviewCamera::FRONT_PITCH,
                            );
                            ui.show_notice(
                                "success",
                                localization::template("Imported skin '{0}'.", &[&name]),
                            );
                        }
                        Err(error) => {
                            ui.show_notice("error", SharedString::from(error.to_string()));
                        }
                    }
                });
            });
        });
    }

    fn import_remote_skin(&mut self, raw_input: String) {
        let cancel = self.show_progress("Importing Skin", "Downloading skin texture...");
        let services = self.services.clone();
        let session = self.session.clone();
        let account_id = self.account_id.clone();

        services.rt.clone().spawn(async move {
            let library = SkinLibrary::new(services.paths.clone());
            let result = async {
                let entry = library
                    .import_from_url_or_username(&services.http_client, &raw_input, &cancel)
                    .await?;
                let bytes = tokio::fs::read(library.skin_file_path(&entry))
                    .await
                    .map_err(|source| LauncherError::Io {
                        path: library.skin_file_path(&entry),
                        source,
                    })?;
                let img = validate_skin_png(&bytes)?;
                Ok::<_, LauncherError>((entry, img))
            }
            .await;

            let _ = slint::invoke_from_event_loop(move || {
                with_ui(|ui| {
                    if session.is_cancelled() || ui.account_id != account_id {
                        return;
                    }
                    ui.finish_progress();
                    match result {
                        Ok((entry, img)) => {
                            let id = entry.id.clone();
                            let name = entry.name.clone();
                            ui.selected_variant = entry.variant;
                            ui.local_skin_images.insert(id.clone(), img);
                            ui.local_skins.push(entry);
                            ui.selected_skin_id = Some(id);
                            if let Some(win) = &ui.window {
                                win.set_show_import_bar(false);
                                win.set_import_input(SharedString::new());
                            }
                            ui.sync_library_model();
                            ui.sync_selection_ui();
                            ui.render_preview();
                            ui.animate_camera_to(
                                PreviewCamera::FRONT_YAW,
                                PreviewCamera::FRONT_PITCH,
                            );
                            ui.show_notice(
                                "success",
                                localization::template("Imported skin '{0}'.", &[&name]),
                            );
                        }
                        Err(LauncherError::Cancelled) => {}
                        Err(error) => {
                            ui.show_notice("error", SharedString::from(error.to_string()));
                        }
                    }
                });
            });
        });
    }

    fn rename_skin(&mut self, skin_id: String, new_name: String) {
        let services = self.services.clone();
        let session = self.session.clone();
        let account_id = self.account_id.clone();

        services.rt.clone().spawn(async move {
            let library = SkinLibrary::new(services.paths.clone());
            let result = library.rename_skin(&skin_id, &new_name).await;
            let _ = slint::invoke_from_event_loop(move || {
                with_ui(|ui| {
                    if session.is_cancelled() || ui.account_id != account_id {
                        return;
                    }
                    match result {
                        Ok(updated) => {
                            ui.local_skins = updated;
                            if let Some(win) = &ui.window {
                                win.set_editing_skin_id(SharedString::new());
                                win.set_editing_skin_name(SharedString::new());
                            }
                            ui.sync_library_model();
                            ui.sync_selection_ui();
                            ui.show_notice("success", localization::message("Skin renamed."));
                        }
                        Err(error) => {
                            ui.show_notice("error", SharedString::from(error.to_string()));
                        }
                    }
                });
            });
        });
    }

    fn remove_skin(&mut self, skin_id: String) {
        let removed_name = self
            .local_skins
            .iter()
            .find(|s| s.id == skin_id)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let services = self.services.clone();
        let session = self.session.clone();
        let account_id = self.account_id.clone();

        services.rt.clone().spawn(async move {
            let library = SkinLibrary::new(services.paths.clone());
            let result = library.remove_skin(&skin_id).await;
            let _ = slint::invoke_from_event_loop(move || {
                with_ui(|ui| {
                    if session.is_cancelled() || ui.account_id != account_id {
                        return;
                    }
                    match result {
                        Ok(updated) => {
                            ui.local_skins = updated;
                            ui.local_skin_images.remove(&skin_id);
                            if ui.selected_skin_id.as_deref() == Some(skin_id.as_str()) {
                                ui.selected_skin_id = None;
                            }
                            if let Some(win) = &ui.window
                                && win.get_editing_skin_id().as_str() == skin_id
                            {
                                win.set_editing_skin_id(SharedString::new());
                                win.set_editing_skin_name(SharedString::new());
                            }
                            ui.sync_library_model();
                            ui.sync_selection_ui();
                            ui.render_preview();
                            if !removed_name.is_empty() {
                                ui.show_notice(
                                    "info",
                                    localization::template("Removed skin '{0}'.", &[&removed_name]),
                                );
                            }
                        }
                        Err(error) => {
                            ui.show_notice("error", SharedString::from(error.to_string()));
                        }
                    }
                });
            });
        });
    }

    fn equip_cape_locally(&mut self) {
        let Some(skin_id) = self.selected_skin_id.clone() else {
            return;
        };
        let chosen = self.selected_cape_id.clone();
        if let Some(entry) = self.local_skins.iter_mut().find(|s| s.id == skin_id) {
            entry.cape_id = chosen.clone();
        }
        let paths = self.services.paths.clone();
        let chosen_for_save = chosen.clone();
        self.services.rt.clone().spawn(async move {
            let library = SkinLibrary::new(paths);
            let _ = library.set_skin_cape(&skin_id, chosen_for_save).await;
        });
        self.sync_capes_model();
        self.sync_selection_ui();
        if chosen.is_some() {
            self.show_notice(
                "success",
                localization::message("Cape associated with this skin."),
            );
        } else {
            self.show_notice(
                "info",
                localization::message("Removed cape from this skin."),
            );
        }
    }

    fn apply_selected_skin(&mut self) {
        if !self.has_pending_changes() {
            return;
        }
        let Some(skin_id) = self.selected_skin_id.clone() else {
            return;
        };
        let Some(entry) = self.local_skins.iter().find(|s| s.id == skin_id).cloned() else {
            return;
        };

        let variant = self.selected_variant;
        let desired_cape_id = self.selected_cape_id.clone();

        if self.account_kind == AccountKind::Offline {
            let services = self.services.clone();
            let session = self.session.clone();
            let account_id = self.account_id.clone();

            services.rt.clone().spawn(async move {
                let library = SkinLibrary::new(services.paths.clone());
                let path = library.skin_file_path(&entry);
                let result = async {
                    let bytes = tokio::fs::read(&path)
                        .await
                        .map_err(|source| LauncherError::Io { path, source })?;
                    let img = validate_skin_png(&bytes)?;
                    let _ = library.set_skin_variant(&entry.id, variant).await;
                    let _ = library
                        .set_skin_cape(&entry.id, desired_cape_id.clone())
                        .await;
                    services
                        .account_manager
                        .apply_offline_skin_and_cape(
                            &account_id,
                            Some(entry.id.clone()),
                            variant,
                            desired_cape_id.clone(),
                            Some(&bytes),
                        )
                        .await?;
                    reload_account_state(&services).await;
                    Ok::<_, LauncherError>((entry.id, desired_cape_id, img))
                }
                .await;

                let _ = slint::invoke_from_event_loop(move || {
                    with_ui(|ui| {
                        if session.is_cancelled() || ui.account_id != account_id {
                            return;
                        }
                        match result {
                            Ok((applied_skin_id, applied_cape_id, img)) => {
                                if let Some(entry) =
                                    ui.local_skins.iter_mut().find(|s| s.id == applied_skin_id)
                                {
                                    entry.variant = variant;
                                    entry.cape_id = applied_cape_id.clone();
                                }
                                ui.equipped_local_skin_id = Some(applied_skin_id);
                                ui.equipped_local_cape_id = applied_cape_id;
                                ui.equipped_variant = variant;
                                ui.active_skin_image = Some(img);
                                ui.refresh_account_header_avatar();
                                update_account_avatar_views(
                                    ui.services.clone(),
                                    Some(ui.main.clone()),
                                );
                                ui.sync_library_model();
                                ui.sync_capes_model();
                                ui.sync_selection_ui();
                                ui.render_preview();
                                ui.close();
                            }
                            Err(error) => {
                                ui.show_notice("error", SharedString::from(error.to_string()));
                            }
                        }
                    });
                });
            });
            return;
        }

        let has_capes = self.profile.as_ref().is_some_and(|p| !p.capes.is_empty());
        let current_equipped_cape = self
            .profile
            .as_ref()
            .and_then(|p| p.active_cape())
            .map(|c| c.id.clone());
        let should_update_cape = has_capes && desired_cape_id != current_equipped_cape;

        let cancel = self.show_progress("Applying Skin", "Uploading skin to Minecraft Services...");
        let services = self.services.clone();
        let session = self.session.clone();
        let account_id = self.account_id.clone();

        services.rt.clone().spawn(async move {
            let library = SkinLibrary::new(services.paths.clone());
            let path = library.skin_file_path(&entry);
            let result = async {
                let bytes = tokio::fs::read(&path)
                    .await
                    .map_err(|source| LauncherError::Io { path, source })?;
                let hash = sha256_hex(&bytes);
                let img = validate_skin_png(&bytes)?;
                let mut profile = services
                    .account_manager
                    .upload_account_skin(&account_id, &bytes, variant, &cancel)
                    .await?;
                let _ = library.set_skin_variant(&entry.id, variant).await;
                let _ = library
                    .set_skin_cape(&entry.id, desired_cape_id.clone())
                    .await;
                if should_update_cape {
                    profile = services
                        .account_manager
                        .set_account_cape(&account_id, desired_cape_id.as_deref(), &cancel)
                        .await?;
                }
                reload_account_state(&services).await;
                Ok::<_, LauncherError>((profile, hash, img))
            }
            .await;

            let _ = slint::invoke_from_event_loop(move || {
                with_ui(|ui| {
                    if session.is_cancelled() || ui.account_id != account_id {
                        return;
                    }
                    ui.finish_progress();
                    match result {
                        Ok((profile, hash, img)) => {
                            if let Some(ref sel_id) = ui.selected_skin_id
                                && let Some(entry) =
                                    ui.local_skins.iter_mut().find(|s| s.id == *sel_id)
                            {
                                entry.variant = profile.active_skin_variant;
                                entry.cape_id = profile.active_cape().map(|c| c.id.clone());
                            }
                            ui.selected_variant = profile.active_skin_variant;
                            ui.selected_cape_id = profile.active_cape().map(|c| c.id.clone());
                            ui.profile = Some(profile);
                            ui.active_skin_sha256 = Some(hash);
                            ui.active_skin_image = Some(img);
                            ui.refresh_account_header_avatar();
                            update_account_avatar_views(ui.services.clone(), Some(ui.main.clone()));
                            ui.sync_library_model();
                            ui.sync_capes_model();
                            ui.sync_selection_ui();
                            ui.render_preview();
                            ui.close();
                        }
                        Err(LauncherError::Cancelled) => {}
                        Err(error) => {
                            ui.show_notice("error", SharedString::from(error.to_string()));
                        }
                    }
                });
            });
        });
    }

    fn reset_default_skin(&mut self) {
        if self.account_kind == AccountKind::Offline {
            let services = self.services.clone();
            let session = self.session.clone();
            let account_id = self.account_id.clone();

            services.rt.clone().spawn(async move {
                let result = async {
                    services
                        .account_manager
                        .apply_offline_skin_and_cape(
                            &account_id,
                            None,
                            SkinVariant::Classic,
                            None,
                            None,
                        )
                        .await?;
                    reload_account_state(&services).await;
                    Ok::<_, LauncherError>(())
                }
                .await;

                let _ = slint::invoke_from_event_loop(move || {
                    with_ui(|ui| {
                        if session.is_cancelled() || ui.account_id != account_id {
                            return;
                        }
                        match result {
                            Ok(()) => {
                                ui.selected_variant = SkinVariant::Classic;
                                ui.equipped_variant = SkinVariant::Classic;
                                ui.equipped_local_skin_id = None;
                                ui.equipped_local_cape_id = None;
                                ui.active_skin_image = None;
                                ui.selected_skin_id = None;
                                ui.selected_cape_id = None;
                                ui.refresh_account_header_avatar();
                                update_account_avatar_views(
                                    ui.services.clone(),
                                    Some(ui.main.clone()),
                                );
                                ui.sync_library_model();
                                ui.sync_capes_model();
                                ui.sync_selection_ui();
                                ui.render_preview();
                                ui.animate_camera_to(
                                    PreviewCamera::FRONT_YAW,
                                    PreviewCamera::FRONT_PITCH,
                                );
                                ui.show_notice(
                                    "success",
                                    localization::message("Restored default Minecraft skin."),
                                );
                            }
                            Err(error) => {
                                ui.show_notice("error", SharedString::from(error.to_string()));
                            }
                        }
                    });
                });
            });
            return;
        }

        let cancel = self.show_progress("Restoring Default Skin", "Updating Minecraft profile...");
        let services = self.services.clone();
        let session = self.session.clone();
        let account_id = self.account_id.clone();

        services.rt.clone().spawn(async move {
            let library = SkinLibrary::new(services.paths.clone());
            let result = async {
                let profile = services
                    .account_manager
                    .reset_account_skin(&account_id, &cancel)
                    .await?;
                let mut active_img = None;
                let mut active_hash = None;
                if let Some(ref url) = profile.active_skin_url
                    && let Ok(bytes) = library
                        .fetch_cached_remote_skin(&services.http_client, url, &cancel)
                        .await
                {
                    active_hash = Some(sha256_hex(&bytes));
                    active_img = validate_skin_png(&bytes).ok();
                }
                reload_account_state(&services).await;
                Ok::<_, LauncherError>((profile, active_hash, active_img))
            }
            .await;

            let _ = slint::invoke_from_event_loop(move || {
                with_ui(|ui| {
                    if session.is_cancelled() || ui.account_id != account_id {
                        return;
                    }
                    ui.finish_progress();
                    match result {
                        Ok((profile, hash, img)) => {
                            ui.selected_variant = profile.active_skin_variant;
                            ui.profile = Some(profile);
                            ui.active_skin_sha256 = hash;
                            ui.active_skin_image = img;
                            ui.selected_skin_id = None;
                            ui.refresh_account_header_avatar();
                            update_account_avatar_views(ui.services.clone(), Some(ui.main.clone()));
                            ui.sync_library_model();
                            ui.sync_selection_ui();
                            ui.render_preview();
                            ui.animate_camera_to(
                                PreviewCamera::FRONT_YAW,
                                PreviewCamera::FRONT_PITCH,
                            );
                            ui.show_notice(
                                "success",
                                localization::message("Restored default Minecraft skin."),
                            );
                        }
                        Err(LauncherError::Cancelled) => {}
                        Err(error) => {
                            ui.show_notice("error", SharedString::from(error.to_string()));
                        }
                    }
                });
            });
        });
    }

    fn open_skins_folder(&self) {
        let dir = self.services.paths.skins_dir();
        self.services.rt.clone().spawn(async move {
            let _ = tokio::fs::create_dir_all(&dir).await;
            let _ = tokio::task::spawn_blocking(move || open::that(&dir)).await;
        });
    }

    fn refresh_account_header_avatar(&self) {
        // Internal header was removed; account avatars are updated across launcher windows via update_account_avatar_views.
    }

    fn sync_library_model(&self) {
        let Some(win) = &self.window else {
            return;
        };
        let is_offline = self.account_kind == AccountKind::Offline;
        let equipped_hash = self.active_skin_sha256.as_deref();
        let equipped_local_id = self.equipped_local_skin_id.as_deref();
        let items: Vec<SkinLibraryItem> = self
            .local_skins
            .iter()
            .map(|entry| {
                let thumb = self
                    .local_skin_images
                    .get(&entry.id)
                    .map(|img| {
                        frame_to_slint_image(&render_skin_card_thumbnail(img, entry.variant))
                    })
                    .unwrap_or_default();
                let is_equipped = if is_offline {
                    equipped_local_id.is_some_and(|id| id == entry.id)
                } else {
                    equipped_hash.is_some_and(|h| !h.is_empty() && h == entry.sha256)
                };
                SkinLibraryItem {
                    id: SharedString::from(&entry.id),
                    name: SharedString::from(&entry.name),
                    variant: SharedString::from(entry.variant.label()),
                    is_equipped,
                    thumbnail: thumb,
                }
            })
            .collect();
        win.set_skins(ModelRc::from(Rc::new(VecModel::from(items))));
    }

    fn sync_capes_model(&self) {
        let Some(win) = &self.window else {
            return;
        };
        let is_offline = self.account_kind == AccountKind::Offline;
        let no_cape_icon = win.global::<Theme>().get_icon_x();
        let mut options = Vec::new();
        options.push(DropdownOption {
            id: SharedString::new(),
            label: localization::message("No Cape"),
            detail: SharedString::new(),
            enabled: true,
            icon: no_cape_icon.clone(),
            has_icon: true,
        });

        let (has_capes, equipped_id): (bool, &str) = if is_offline {
            let eq = self.equipped_local_cape_id.as_deref().unwrap_or("");
            for cape in &self.local_capes {
                let cape_icon = self
                    .cape_images
                    .get(&cape.id)
                    .map(|img| frame_to_slint_image(&render_cape_thumbnail(img)))
                    .unwrap_or_default();
                let has_icon = cape_icon.size().width > 0;
                options.push(DropdownOption {
                    id: SharedString::from(&cape.id),
                    label: SharedString::from(&cape.name),
                    detail: if !eq.is_empty() && eq == cape.id {
                        localization::message("Equipped")
                    } else {
                        SharedString::new()
                    },
                    enabled: true,
                    icon: cape_icon,
                    has_icon,
                });
            }
            (!self.local_capes.is_empty(), eq)
        } else {
            let capes = self
                .profile
                .as_ref()
                .map(|p| p.capes.as_slice())
                .unwrap_or(&[]);
            let eq = capes
                .iter()
                .find(|c| c.active)
                .map(|c| c.id.as_str())
                .unwrap_or("");
            for cape in capes {
                let cape_icon = self
                    .cape_images
                    .get(&cape.id)
                    .map(|img| frame_to_slint_image(&render_cape_thumbnail(img)))
                    .unwrap_or_default();
                let has_icon = cape_icon.size().width > 0;
                options.push(DropdownOption {
                    id: SharedString::from(&cape.id),
                    label: SharedString::from(&cape.alias),
                    detail: if cape.active {
                        localization::message("Equipped")
                    } else {
                        SharedString::new()
                    },
                    enabled: true,
                    icon: cape_icon,
                    has_icon,
                });
            }
            (!capes.is_empty(), eq)
        };

        let sel_id = self.selected_cape_id.as_deref().unwrap_or("");
        let sel_idx = options
            .iter()
            .position(|o| o.id.as_str() == sel_id)
            .unwrap_or(0);
        let sel_label = options
            .get(sel_idx)
            .map(|o| o.label.clone())
            .unwrap_or_else(|| localization::message("No Cape"));
        let sel_icon = options
            .get(sel_idx)
            .map(|o| o.icon.clone())
            .unwrap_or(no_cape_icon);

        win.set_has_capes(has_capes);
        win.set_cape_options(ModelRc::from(Rc::new(VecModel::from(options))));
        win.set_equipped_cape_id(SharedString::from(equipped_id));
        win.set_selected_cape_id(SharedString::from(sel_id));
        win.set_selected_cape_index(sel_idx as i32);
        win.set_selected_cape_label(sel_label);
        win.set_selected_cape_icon(sel_icon);

        if let Some(cape_img) = self
            .selected_cape_id
            .as_deref()
            .and_then(|id| self.cape_images.get(id))
        {
            let thumb = render_cape_thumbnail(cape_img);
            win.set_cape_preview_image(frame_to_slint_image(&thumb));
            win.set_has_cape_preview(true);
        } else {
            win.set_cape_preview_image(Image::default());
            win.set_has_cape_preview(false);
        }
    }

    fn has_pending_changes(&self) -> bool {
        let Some(skin_id) = self.selected_skin_id.as_deref() else {
            return false;
        };
        let Some(entry) = self.local_skins.iter().find(|s| s.id == skin_id) else {
            return false;
        };
        if self.account_kind == AccountKind::Offline {
            let skin_changed = self.equipped_local_skin_id.as_deref() != Some(entry.id.as_str());
            let variant_changed = self.selected_variant != self.equipped_variant;
            let cape_changed = self.selected_cape_id != self.equipped_local_cape_id;
            skin_changed || variant_changed || cape_changed
        } else {
            let Some(profile) = self.profile.as_ref() else {
                return false;
            };
            let skin_changed = self.active_skin_sha256.as_deref() != Some(entry.sha256.as_str());
            let variant_changed = self.selected_variant != profile.active_skin_variant;
            let applied_cape = profile.active_cape().map(|c| c.id.as_str());
            let cape_changed = self.selected_cape_id.as_deref() != applied_cape;
            skin_changed || variant_changed || cape_changed
        }
    }

    fn can_equip_cape(&self) -> bool {
        let Some(skin_id) = self.selected_skin_id.as_deref() else {
            return false;
        };
        let Some(entry) = self.local_skins.iter().find(|s| s.id == skin_id) else {
            return false;
        };
        let has_any_cape_option = self.account_kind == AccountKind::Offline
            || self.profile.as_ref().is_some_and(|p| !p.capes.is_empty());
        has_any_cape_option && entry.cape_id != self.selected_cape_id
    }

    fn sync_selection_ui(&self) {
        let Some(win) = &self.window else {
            return;
        };
        let sel_id = self.selected_skin_id.as_deref().unwrap_or("");
        let sel_name = self
            .local_skins
            .iter()
            .find(|e| e.id == sel_id)
            .map(|e| e.name.as_str())
            .unwrap_or("");
        win.set_selected_skin_id(SharedString::from(sel_id));
        win.set_selected_skin_name(SharedString::from(sel_name));
        win.set_selected_variant(SharedString::from(self.selected_variant.label()));
        win.set_can_apply_skin(self.has_pending_changes());
        win.set_can_equip_cape(self.can_equip_cape());
    }

    fn render_preview(&self) {
        let Some(win) = &self.window else {
            return;
        };
        let fallback;
        let skin_img: &RgbaImage = if let Some(img) = self
            .selected_skin_id
            .as_deref()
            .and_then(|id| self.local_skin_images.get(id))
        {
            img
        } else if let Some(ref active) = self.active_skin_image {
            active
        } else {
            fallback = placeholder_mannequin_skin();
            &fallback
        };

        let cape_img = self
            .selected_cape_id
            .as_deref()
            .and_then(|id| self.cape_images.get(id));

        let frame = SkinPreviewRenderer::render(
            PREVIEW_WIDTH,
            PREVIEW_HEIGHT,
            skin_img,
            self.selected_variant,
            cape_img,
            self.preview_elytra,
            self.camera,
        );
        win.set_preview_image(frame_to_slint_image(&frame));
        win.set_has_preview(true);
    }
}

fn wire_window_callbacks(win: &SkinManagerWindow) {
    win.on_preview_drag(|dx, dy| {
        with_ui(|ui| {
            ui.cancel_camera_transition();
            ui.camera.orbit(dx, dy);
            ui.render_preview();
        });
    });

    win.on_preview_zoom(|delta| {
        with_ui(|ui| {
            ui.cancel_camera_transition();
            ui.camera.adjust_zoom(delta);
            ui.render_preview();
        });
    });

    win.on_preview_reset_clicked(|| {
        with_ui(|ui| {
            ui.camera.zoom = PreviewCamera::DEFAULT_ZOOM;
            ui.render_preview();
            ui.animate_camera_to(PreviewCamera::FRONT_YAW, PreviewCamera::FRONT_PITCH);
        });
    });

    win.on_preview_elytra_toggled(|enabled| {
        with_ui(|ui| {
            ui.preview_elytra = enabled;
            ui.render_preview();
            if enabled {
                ui.animate_camera_to(PreviewCamera::BACK_YAW, PreviewCamera::BACK_PITCH);
            }
        });
    });

    win.on_variant_changed(|variant_str| {
        with_ui(|ui| {
            let variant = SkinVariant::from_api(variant_str.as_str());
            ui.selected_variant = variant;
            if let Some(skin_id) = ui.selected_skin_id.clone() {
                if let Some(entry) = ui.local_skins.iter_mut().find(|s| s.id == skin_id) {
                    entry.variant = variant;
                }
                let paths = ui.services.paths.clone();
                ui.services.rt.clone().spawn(async move {
                    let library = SkinLibrary::new(paths);
                    let _ = library.set_skin_variant(&skin_id, variant).await;
                });
                ui.sync_library_model();
            }
            ui.sync_selection_ui();
            ui.render_preview();
        });
    });

    win.on_cape_selected(|cape_id| {
        with_ui(|ui| {
            let id = cape_id.to_string();
            let chosen = if id.is_empty() { None } else { Some(id) };
            let has_cape = chosen.is_some();
            ui.selected_cape_id = chosen;
            ui.sync_capes_model();
            ui.sync_selection_ui();
            ui.render_preview();
            if has_cape {
                ui.animate_camera_to(PreviewCamera::BACK_YAW, PreviewCamera::BACK_PITCH);
            }
        });
    });

    win.on_equip_cape_clicked(|| {
        with_ui(|ui| ui.equip_cape_locally());
    });

    win.on_select_skin_clicked(|skin_id| {
        with_ui(|ui| {
            let id = skin_id.to_string();
            if let Some(entry) = ui.local_skins.iter().find(|s| s.id == id).cloned() {
                ui.selected_skin_id = Some(id);
                ui.selected_variant = entry.variant;
                ui.selected_cape_id = entry.cape_id;
                ui.sync_capes_model();
                ui.sync_selection_ui();
                ui.render_preview();
                ui.animate_camera_to(PreviewCamera::FRONT_YAW, PreviewCamera::FRONT_PITCH);
            }
        });
    });

    win.on_view_mode_changed(|mode| {
        with_ui(|ui| ui.set_library_view_mode(mode.to_string()));
    });

    win.on_import_png_clicked(|| {
        with_ui(|ui| ui.import_png_file());
    });

    win.on_import_cape_clicked(|| {
        with_ui(|ui| ui.import_cape_png_file());
    });

    win.on_import_remote_submitted(|input| {
        let trimmed = input.trim().to_string();
        if !trimmed.is_empty() {
            with_ui(|ui| ui.import_remote_skin(trimmed));
        }
    });

    win.on_rename_skin_submitted(|skin_id, new_name| {
        with_ui(|ui| ui.rename_skin(skin_id.to_string(), new_name.to_string()));
    });

    win.on_remove_skin_clicked(|skin_id| {
        with_ui(|ui| ui.request_remove_skin(skin_id.to_string()));
    });

    win.on_reset_default_skin_clicked(|| {
        with_ui(|ui| ui.reset_default_skin());
    });

    win.on_open_skins_folder_clicked(|| {
        with_ui(|ui| ui.open_skins_folder());
    });

    win.on_download_skins_clicked(|| {
        with_ui(|ui| {
            let owner = ui.window.as_ref().map(ComponentHandle::window);
            skin_downloader_ui::open(owner, ui.services.clone(), ui.themes.clone());
        });
    });

    win.on_apply_skin_clicked(|| {
        with_ui(|ui| ui.apply_selected_skin());
    });

    win.on_notice_dismissed(|| {
        with_ui(|ui| ui.clear_notice());
    });

    win.on_close_clicked(|| with_ui(SkinManagerUi::close));
    win.window().on_close_requested(|| {
        with_ui(SkinManagerUi::close);
        slint::CloseRequestResponse::KeepWindowShown
    });
}

fn frame_to_slint_image(frame: &RenderedFrame) -> Image {
    if frame.width == 0
        || frame.height == 0
        || frame.rgba.len() != (frame.width * frame.height * 4) as usize
    {
        return Image::default();
    }
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
        &frame.rgba,
        frame.width,
        frame.height,
    ))
}

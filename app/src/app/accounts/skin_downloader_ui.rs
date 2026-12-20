use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use image::RgbaImage;
use slint::{
    ComponentHandle, Image, ModelRc, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel,
};
use tokio_util::sync::CancellationToken;

use crate::app::{
    Services, SkinDownloaderCard, SkinDownloaderRow, SkinDownloaderWindow, Theme, ThemeBroadcaster,
    dispose_owned, localization, window_positioning, window_sizes,
};
use crab_launcher::core::auth::mosaicary::{
    BoundedImageCache, MAX_MEMORY_SKIN_ENTRIES, MAX_MEMORY_THUMB_ENTRIES, MOSAICARY_CREDIT_URL,
    MOSAICARY_PAGE_SIZE, MosaicaryClient, MosaicaryQuery, MosaicarySkinItem,
};
use crab_launcher::core::auth::skin_renderer::{
    PreviewCamera, RenderedFrame, SkinPreviewRenderer, shortest_angle_delta_deg,
};
use crab_launcher::core::auth::skins::{SkinLibrary, SkinVariant, validate_skin_png};
use crab_launcher::error::LauncherError;

use super::skin_manager_ui;

const COLS: usize = 4;
const ROW_HEIGHT_PX: f32 = 172.0;
const PREFETCH_ROWS: usize = 2;
const PREVIEW_W: u32 = 260;
const PREVIEW_H: u32 = 280;
const CAMERA_TRANSITION_MS: f32 = 320.0;

struct CameraTransition {
    start: PreviewCamera,
    target_yaw: f32,
    target_pitch: f32,
    started_at: Instant,
    duration_ms: f32,
}

thread_local! {
    /// Lazily initialized only when the user opens the Skin Downloader,
    /// and completely dropped (`None`) when closed.
    static SKIN_DOWNLOADER: RefCell<Option<SkinDownloaderUi>> = const { RefCell::new(None) };
}

struct SkinDownloaderUi {
    services: Services,
    themes: ThemeBroadcaster,
    mosaicary: Arc<MosaicaryClient>,
    window: Option<SkinDownloaderWindow>,

    session: CancellationToken,
    query_generation: u64,
    query: MosaicaryQuery,
    total_results: u64,
    has_more: bool,
    loading: bool,
    loading_more: bool,

    items: Vec<MosaicarySkinItem>,
    thumb_cache: BoundedImageCache<Image>,
    in_flight_thumbs: HashSet<String>,
    skin_cache: BoundedImageCache<RgbaImage>,
    downloaded_ids: HashSet<String>,

    last_viewport_y: f32,
    last_viewport_height: f32,

    selected_id: Option<String>,
    camera: PreviewCamera,
    camera_transition: Option<CameraTransition>,
    camera_timer: Timer,
}

fn with_downloader(f: impl FnOnce(&mut SkinDownloaderUi)) {
    SKIN_DOWNLOADER.with(|cell| {
        if let Some(ui) = cell.borrow_mut().as_mut() {
            f(ui);
        }
    });
}

pub(crate) fn open(owner: Option<&slint::Window>, services: Services, themes: ThemeBroadcaster) {
    let mosaicary_enabled = services
        .state
        .lock()
        .map(|g| g.config.services.mosaicary_enabled)
        .unwrap_or(true);
    if !mosaicary_enabled {
        return;
    }

    let already_open = SKIN_DOWNLOADER.with(|cell| cell.borrow().is_some());
    if already_open {
        with_downloader(|ui| {
            if let Some(win) = &ui.window {
                let _ = win.show();
            }
        });
        return;
    }

    let Ok(win) = SkinDownloaderWindow::new() else {
        tracing::error!("Could not create SkinDownloaderWindow");
        return;
    };

    themes.set_skin_downloader(win.as_weak());
    themes.apply_cached_to_theme(&win.global::<Theme>(), false);
    window_sizes::remember(win.window(), "skin-downloader");
    wire_callbacks(&win);

    if let Some(parent) = owner {
        window_positioning::show_modal_over(win.window(), parent, 1000.0, 640.0);
    } else {
        window_positioning::set_dialog_owner(win.window(), None);
        let _ = win.show();
    }

    let mosaicary = Arc::new(MosaicaryClient::new(
        services.http_client.clone(),
        services.paths.clone(),
    ));

    let ui = SkinDownloaderUi {
        services,
        themes,
        mosaicary,
        window: Some(win),
        session: CancellationToken::new(),
        query_generation: 0,
        query: MosaicaryQuery::default(),
        total_results: 0,
        has_more: false,
        loading: false,
        loading_more: false,
        items: Vec::new(),
        thumb_cache: BoundedImageCache::new(MAX_MEMORY_THUMB_ENTRIES),
        in_flight_thumbs: HashSet::new(),
        skin_cache: BoundedImageCache::new(MAX_MEMORY_SKIN_ENTRIES),
        downloaded_ids: HashSet::new(),
        last_viewport_y: 0.0,
        last_viewport_height: 460.0,
        selected_id: None,
        camera: PreviewCamera::default(),
        camera_transition: None,
        camera_timer: Timer::default(),
    };

    SKIN_DOWNLOADER.with(|cell| {
        *cell.borrow_mut() = Some(ui);
    });

    with_downloader(|ui| ui.start_search(true));
}

pub(crate) fn close() {
    let existing = SKIN_DOWNLOADER.with(|cell| cell.borrow_mut().take());
    if let Some(mut ui) = existing {
        ui.session.cancel();
        ui.camera_transition = None;
        ui.camera_timer.stop();
        if let Some(win) = &ui.window {
            win.set_rows(ModelRc::new(VecModel::<SkinDownloaderRow>::default()));
            win.set_preview_image(Image::default());
        }
        dispose_owned(&mut ui.window, "skin_downloader_component_destroyed");
        ui.themes.clear_skin_downloader();
        ui.thumb_cache.clear();
        ui.skin_cache.clear();
        ui.items.clear();
        ui.items.shrink_to_fit();
        ui.in_flight_thumbs.clear();
        ui.in_flight_thumbs.shrink_to_fit();
        ui.downloaded_ids.clear();
        ui.downloaded_ids.shrink_to_fit();
    }
}

fn wire_callbacks(win: &SkinDownloaderWindow) {
    win.on_search_submitted(|q| {
        let query_str = q.to_string();
        with_downloader(|ui| {
            ui.query.search = query_str;
            ui.start_search(true);
        });
    });

    win.on_filters_changed(|sort, category, arms| {
        let sort = sort.to_string();
        let category = category.to_string();
        let arms = arms.to_string();
        with_downloader(|ui| {
            ui.query.sort = sort;
            ui.query.category = category;
            ui.query.arms = arms;
            ui.start_search(true);
        });
    });

    win.on_retry_clicked(|| {
        with_downloader(|ui| ui.start_search(true));
    });

    win.on_load_more_clicked(|| {
        with_downloader(|ui| ui.load_next_page());
    });

    win.on_viewport_changed(|vy, vh| {
        with_downloader(|ui| {
            ui.last_viewport_y = vy;
            ui.last_viewport_height = vh.max(120.0);
            ui.ensure_visible_thumbnails();
            ui.maybe_auto_paginate();
        });
    });

    win.on_card_selected(|id| {
        let id = id.to_string();
        with_downloader(|ui| ui.select_skin(&id));
    });

    win.on_preview_drag(|dx, dy| {
        with_downloader(|ui| {
            ui.cancel_camera_transition();
            ui.camera.orbit(dx, dy);
            ui.render_selected_preview();
        });
    });

    win.on_preview_zoom(|delta| {
        with_downloader(|ui| {
            ui.cancel_camera_transition();
            ui.camera.adjust_zoom(delta);
            ui.render_selected_preview();
        });
    });

    win.on_preview_reset_clicked(|| {
        with_downloader(|ui| {
            ui.camera.zoom = PreviewCamera::DEFAULT_ZOOM;
            ui.render_selected_preview();
            ui.animate_camera_to(PreviewCamera::FRONT_YAW, PreviewCamera::FRONT_PITCH);
        });
    });

    win.on_download_selected_clicked(|| {
        with_downloader(|ui| {
            if let Some(id) = ui.selected_id.clone() {
                ui.download_skin_by_id(&id);
            }
        });
    });

    win.on_download_skin_by_id(|id| {
        let id = id.to_string();
        with_downloader(|ui| ui.download_skin_by_id(&id));
    });

    win.on_open_skin_page_clicked(|url| {
        let url = url.to_string();
        if url.starts_with("https://") {
            let _ = open::that_detached(&url);
        }
    });

    win.on_open_credit_clicked(|| {
        let _ = open::that_detached(MOSAICARY_CREDIT_URL);
    });

    win.on_notice_dismissed(|| {
        with_downloader(|ui| {
            if let Some(win) = &ui.window {
                win.set_notice_text(SharedString::new());
            }
        });
    });

    win.on_close_clicked(|| {
        let _ = slint::invoke_from_event_loop(close);
    });

    win.window().on_close_requested(|| {
        let _ = slint::invoke_from_event_loop(close);
        slint::CloseRequestResponse::KeepWindowShown
    });
}

impl SkinDownloaderUi {
    fn start_search(&mut self, reset: bool) {
        if reset {
            self.query_generation = self.query_generation.wrapping_add(1);
            self.query.page = 1;
            self.query.per = MOSAICARY_PAGE_SIZE;
            self.items.clear();
            self.in_flight_thumbs.clear();
            self.total_results = 0;
            self.has_more = false;
            self.loading = true;
            self.loading_more = false;
            self.last_viewport_y = 0.0;
            self.sync_rows_model();
            if let Some(win) = &self.window {
                win.set_loading(true);
                win.set_loading_more(false);
                win.set_has_more(false);
                win.set_error_message(SharedString::new());
                win.set_status_text(localization::message("Loading skins..."));
            }
        }
        self.fetch_current_page();
    }

    fn load_next_page(&mut self) {
        if self.loading || self.loading_more || !self.has_more {
            return;
        }
        self.query.page += 1;
        self.loading_more = true;
        if let Some(win) = &self.window {
            win.set_loading_more(true);
        }
        self.fetch_current_page();
    }

    fn fetch_current_page(&self) {
        let query = self.query.clone();
        let query_gen = self.query_generation;
        let session = self.session.clone();
        let client = self.mosaicary.clone();

        self.services.rt.clone().spawn(async move {
            let res = client.fetch_catalogue(&query, &session).await;
            let _ = slint::invoke_from_event_loop(move || {
                with_downloader(|ui| {
                    if session.is_cancelled() || ui.query_generation != query_gen {
                        return;
                    }
                    ui.loading = false;
                    ui.loading_more = false;
                    if let Some(win) = &ui.window {
                        win.set_loading(false);
                        win.set_loading_more(false);
                    }

                    match res {
                        Ok(page) => {
                            ui.total_results = page.total;
                            ui.has_more = page.has_next;
                            let mut seen: HashSet<String> =
                                ui.items.iter().map(|s| s.id.clone()).collect();
                            for item in page.skins {
                                if seen.insert(item.id.clone()) {
                                    ui.items.push(item);
                                }
                            }
                            ui.sync_rows_model();
                            if let Some(win) = &ui.window {
                                win.set_has_more(ui.has_more);
                                win.set_error_message(SharedString::new());
                                win.set_status_text(SharedString::from(format!(
                                    "Showing {} of {} skins",
                                    ui.items.len(),
                                    ui.total_results
                                )));
                            }
                            ui.ensure_visible_thumbnails();
                        }
                        Err(LauncherError::Cancelled) => {}
                        Err(err) => {
                            if let Some(win) = &ui.window {
                                win.set_error_message(SharedString::from(err.to_string()));
                                win.set_status_text(SharedString::new());
                            }
                        }
                    }
                });
            });
        });
    }

    fn sync_rows_model(&mut self) {
        let Some(win) = &self.window else {
            return;
        };
        let mut rows = Vec::with_capacity(self.items.len().div_ceil(COLS));
        for chunk in self.items.chunks(COLS) {
            let card_at = |idx: usize,
                           thumb_cache: &mut BoundedImageCache<Image>,
                           downloaded: &HashSet<String>| {
                if let Some(item) = chunk.get(idx) {
                    let cached = thumb_cache.get(&item.id).cloned();
                    SkinDownloaderCard {
                        id: SharedString::from(&item.id),
                        name: SharedString::from(&item.name),
                        by: SharedString::from(item.by.as_deref().unwrap_or("")),
                        arms: SharedString::from(&item.arms),
                        page_url: SharedString::from(&item.page),
                        has_thumbnail: cached.is_some(),
                        thumbnail: cached.unwrap_or_default(),
                        downloaded: downloaded.contains(&item.id),
                    }
                } else {
                    empty_card()
                }
            };
            let item0 = card_at(0, &mut self.thumb_cache, &self.downloaded_ids);
            let item1 = card_at(1, &mut self.thumb_cache, &self.downloaded_ids);
            let item2 = card_at(2, &mut self.thumb_cache, &self.downloaded_ids);
            let item3 = card_at(3, &mut self.thumb_cache, &self.downloaded_ids);
            rows.push(SkinDownloaderRow {
                count: chunk.len() as i32,
                item0,
                item1,
                item2,
                item3,
            });
        }
        win.set_rows(ModelRc::new(VecModel::from(rows)));
    }

    fn visible_row_range(&self) -> (usize, usize) {
        let total_rows = self.items.len().div_ceil(COLS);
        if total_rows == 0 {
            return (0, 0);
        }
        let scroll_top = (-self.last_viewport_y).max(0.0);
        let first_visible = (scroll_top / ROW_HEIGHT_PX).floor() as usize;
        let visible_count = ((self.last_viewport_height / ROW_HEIGHT_PX).ceil() as usize).max(2);
        let start = first_visible.saturating_sub(PREFETCH_ROWS);
        let end = (first_visible + visible_count + PREFETCH_ROWS).min(total_rows);
        (start, end)
    }

    fn maybe_auto_paginate(&mut self) {
        if self.loading || self.loading_more || !self.has_more {
            return;
        }
        let total_rows = self.items.len().div_ceil(COLS);
        let (_, end_row) = self.visible_row_range();
        if total_rows > 0 && end_row + 2 >= total_rows {
            self.load_next_page();
        }
    }

    fn ensure_visible_thumbnails(&mut self) {
        let (start_row, end_row) = self.visible_row_range();
        let start_idx = start_row * COLS;
        let end_idx = (end_row * COLS).min(self.items.len());
        if start_idx >= end_idx {
            return;
        }

        let query_gen = self.query_generation;
        for idx in start_idx..end_idx {
            let item = &self.items[idx];
            if self.thumb_cache.contains(&item.id) || self.in_flight_thumbs.contains(&item.id) {
                continue;
            }
            self.in_flight_thumbs.insert(item.id.clone());
            let id = item.id.clone();
            let url = item.picture.clone();
            let session = self.session.clone();
            let client = self.mosaicary.clone();

            self.services.rt.clone().spawn(async move {
                let res = client.fetch_thumbnail(&id, &url, &session).await;
                let _ = slint::invoke_from_event_loop(move || {
                    with_downloader(|ui| {
                        ui.in_flight_thumbs.remove(&id);
                        if session.is_cancelled() || ui.query_generation != query_gen {
                            return;
                        }
                        if let Ok(rgba) = res {
                            let img = rgba_to_slint_image(&rgba);
                            ui.thumb_cache.insert(id.clone(), img);
                            ui.sync_rows_model();
                        }
                    });
                });
            });
        }
    }

    fn select_skin(&mut self, skin_id: &str) {
        let Some(item) = self.items.iter().find(|s| s.id == skin_id).cloned() else {
            return;
        };
        self.selected_id = Some(item.id.clone());
        self.camera = PreviewCamera::default();

        if let Some(win) = &self.window {
            win.set_selected_id(SharedString::from(&item.id));
            win.set_selected_name(SharedString::from(&item.name));
            win.set_selected_by(SharedString::from(item.by.as_deref().unwrap_or("")));
            let model_label = if item.arms.eq_ignore_ascii_case("slim") {
                "Slim"
            } else {
                "Classic"
            };
            win.set_selected_arms(SharedString::from(model_label));
            win.set_selected_stats(SharedString::from(format!(
                "{} • {}×{} • {} downloads",
                model_label, item.width, item.height, item.downloads
            )));
            win.set_selected_page_url(SharedString::from(&item.page));
            win.set_selected_downloaded(self.downloaded_ids.contains(&item.id));
        }

        if self.skin_cache.contains(&item.id) {
            self.render_selected_preview();
            return;
        }

        if let Some(win) = &self.window {
            win.set_preview_loading(true);
        }

        let id = item.id.clone();
        let png_url = item.png.clone();
        let session = self.session.clone();
        let client = self.mosaicary.clone();

        self.services.rt.clone().spawn(async move {
            let res = client.fetch_skin_png(&id, &png_url, &session).await;
            let decoded = match res {
                Ok(bytes) => tokio::task::spawn_blocking(move || validate_skin_png(&bytes))
                    .await
                    .ok()
                    .and_then(|r| r.ok()),
                Err(_) => None,
            };
            let _ = slint::invoke_from_event_loop(move || {
                with_downloader(|ui| {
                    if session.is_cancelled() {
                        return;
                    }
                    if let Some(win) = &ui.window {
                        win.set_preview_loading(false);
                    }
                    if let Some(img) = decoded {
                        ui.skin_cache.insert(id.clone(), img);
                        if ui.selected_id.as_deref() == Some(id.as_str()) {
                            ui.render_selected_preview();
                        }
                    }
                });
            });
        });
    }

    fn render_selected_preview(&mut self) {
        let Some(id) = self.selected_id.clone() else {
            return;
        };
        let variant = if self
            .items
            .iter()
            .find(|s| s.id == id)
            .is_some_and(|s| s.arms.eq_ignore_ascii_case("slim"))
        {
            SkinVariant::Slim
        } else {
            SkinVariant::Classic
        };
        let Some(skin_img) = self.skin_cache.get(&id) else {
            return;
        };
        let frame = SkinPreviewRenderer::render(
            PREVIEW_W,
            PREVIEW_H,
            skin_img,
            variant,
            None,
            false,
            self.camera,
        );
        if let Some(win) = &self.window {
            win.set_preview_image(frame_to_slint_image(&frame));
        }
    }

    fn cancel_camera_transition(&mut self) {
        self.camera_transition = None;
        self.camera_timer.stop();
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
            self.render_selected_preview();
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
                with_downloader(|ui| ui.step_camera_transition());
            });
    }

    fn step_camera_transition(&mut self) {
        let Some(ref tr) = self.camera_transition else {
            self.camera_timer.stop();
            return;
        };
        let elapsed = tr.started_at.elapsed().as_secs_f32() * 1000.0;
        let t = (elapsed / tr.duration_ms).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        let dyaw = shortest_angle_delta_deg(tr.start.yaw_deg, tr.target_yaw);
        let dpitch = tr.target_pitch - tr.start.pitch_deg;
        self.camera.yaw_deg = (tr.start.yaw_deg + dyaw * ease).rem_euclid(360.0);
        self.camera.pitch_deg = tr.start.pitch_deg + dpitch * ease;
        self.render_selected_preview();
        if t >= 1.0 {
            self.cancel_camera_transition();
        }
    }

    fn download_skin_by_id(&mut self, id: &str) {
        let Some(item) = self.items.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        if let Some(win) = &self.window {
            win.set_downloading(true);
        }

        let variant = if item.arms.eq_ignore_ascii_case("slim") {
            SkinVariant::Slim
        } else {
            SkinVariant::Classic
        };
        let session = self.session.clone();
        let client = self.mosaicary.clone();
        let paths = self.services.paths.clone();

        self.services.rt.clone().spawn(async move {
            let result = async {
                let bytes = client.fetch_skin_png(&item.id, &item.png, &session).await?;
                let img = tokio::task::spawn_blocking({
                    let bytes = bytes.clone();
                    move || validate_skin_png(&bytes)
                })
                .await
                .map_err(|_| LauncherError::Cancelled)??;
                let library = SkinLibrary::new(paths);
                let entry = library.save_skin_bytes(&item.name, &bytes, variant).await?;
                Ok::<_, LauncherError>((entry, img))
            }
            .await;

            let _ = slint::invoke_from_event_loop(move || {
                with_downloader(|ui| {
                    if session.is_cancelled() {
                        return;
                    }
                    if let Some(win) = &ui.window {
                        win.set_downloading(false);
                    }
                    match result {
                        Ok((entry, img)) => {
                            ui.downloaded_ids.insert(item.id.clone());
                            if let Some(win) = &ui.window {
                                if ui.selected_id.as_deref() == Some(item.id.as_str()) {
                                    win.set_selected_downloaded(true);
                                }
                                win.set_notice_kind(SharedString::from("success"));
                                win.set_notice_text(localization::template(
                                    "Added '{0}' to your Skin Library.",
                                    &[&entry.name],
                                ));
                            }
                            ui.sync_rows_model();
                            skin_manager_ui::on_external_skin_downloaded(entry, img);
                        }
                        Err(LauncherError::Cancelled) => {}
                        Err(err) => {
                            if let Some(win) = &ui.window {
                                win.set_notice_kind(SharedString::from("error"));
                                win.set_notice_text(SharedString::from(err.to_string()));
                            }
                        }
                    }
                });
            });
        });
    }
}

fn empty_card() -> SkinDownloaderCard {
    SkinDownloaderCard {
        id: SharedString::new(),
        name: SharedString::new(),
        by: SharedString::new(),
        arms: SharedString::new(),
        page_url: SharedString::new(),
        thumbnail: Image::default(),
        has_thumbnail: false,
        downloaded: false,
    }
}

fn rgba_to_slint_image(rgba: &RgbaImage) -> Image {
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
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

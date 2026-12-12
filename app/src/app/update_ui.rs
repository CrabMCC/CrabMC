use super::*;
use crab_launcher::services::updates::{self, Package, PreparedUpdate, Update, UpdateError};
use std::cell::RefCell;
use std::io::Write;
use std::process::ChildStdin;
use std::result::Result;

thread_local! {
    static UPDATER: RefCell<Option<UpdateUi>> = const { RefCell::new(None) };
    static UPDATE_EXIT_PIPE: RefCell<Option<ChildStdin>> = const { RefCell::new(None) };
}

pub(super) fn shutdown() {
    if let Some(mut ui) = UPDATER.with(|slot| slot.borrow_mut().take()) {
        for token in [ui.check.take(), ui.download.take()].into_iter().flatten() {
            token.cancel();
        }
        for window in [
            ui.dialog.as_ref().map(ComponentHandle::window),
            ui.check_window.as_ref().map(ComponentHandle::window),
            ui.progress.as_ref().map(ComponentHandle::window),
        ]
        .into_iter()
        .flatten()
        {
            let _ = window.hide();
        }
    }
}

struct UpdateUi {
    main: Weak<MainWindow>,
    themes: ThemeBroadcaster,
    services: Services,
    dialog: Option<LauncherUpdateWindow>,
    check_window: Option<LauncherUpdateCheckWindow>,
    progress: Option<TaskProgressWindow>,
    check: Option<CancellationToken>,
    checked_this_startup: bool,
    manual_check: bool,
    download: Option<CancellationToken>,
    update: Option<Update>,
    package: Option<Package>,
    manual_file: Option<PathBuf>,
}

fn with_ui(f: impl FnOnce(&mut UpdateUi)) {
    UPDATER.with(|cell| {
        if let Some(ui) = cell.borrow_mut().as_mut() {
            f(ui);
        }
    });
}

pub(super) fn wire_preference(settings: &SettingsWindow, services: &Services) {
    let window = settings.as_weak();
    let services = services.clone();
    let saves = Arc::new(tokio::sync::Mutex::new(()));
    settings.on_automatically_check_for_updates_changed(move |enabled| {
        let Ok(mut state) = services.state.lock() else {
            return;
        };
        state.config.general.automatically_check_for_updates = enabled;
        drop(state);
        let (saves, services, window) = (saves.clone(), services.clone(), window.clone());
        services.rt.clone().spawn(async move {
            let _save = saves.lock().await;
            let Ok(config) = services.state.lock().map(|state| state.config.clone()) else {
                return;
            };
            let result = save_config(&services.paths, &config).await;
            let _ = window.upgrade_in_event_loop(move |window| match result {
                Ok(()) => window.set_error_message(SharedString::new()),
                Err(error) => {
                    tracing::warn!("Could not save automatic updates preference: {error}");
                    window.set_error_message(localization::message(
                        "Could not save the automatic updates preference.",
                    ));
                }
            });
        });
    });
}

pub(super) fn wire(main: &MainWindow, themes: &ThemeBroadcaster, services: &Services) {
    UPDATER.with(|cell| {
        *cell.borrow_mut() = Some(UpdateUi {
            main: main.as_weak(),
            themes: themes.clone(),
            services: services.clone(),
            dialog: None,
            check_window: None,
            progress: None,
            check: None,
            checked_this_startup: false,
            manual_check: false,
            download: None,
            update: None,
            package: None,
            manual_file: None,
        });
    });
    main.on_search_launcher_updates(|| with_ui(|ui| ui.check(true)));
    // Este ponto já acontece após o primeiro frame; o atraso também deixa o primeiro uso livre.
    slint::Timer::single_shot(std::time::Duration::from_secs(2), || {
        let _startup = crate::startup_diagnostics::stage("ui.automatic_update_dispatch").entered();
        with_ui(|ui| {
            if let Some(file) = std::env::var_os("CRAB_UPDATE_FAILED") {
                tracing::error!(
                    "Launcher update failed: {}",
                    std::env::var("CRAB_UPDATE_ERROR").unwrap_or_default()
                );
                // SAFETY: `CRAB_UPDATE_FAILED` and `CRAB_UPDATE_ERROR` are only consumed once
                // on the main UI thread during startup failure recovery; clearing them prevents
                // leaking stale update diagnostics to child Minecraft processes.
                unsafe {
                    std::env::remove_var("CRAB_UPDATE_FAILED");
                    std::env::remove_var("CRAB_UPDATE_ERROR");
                }
                ui.show_manual_file(file.into(), true);
                return;
            }
            let enabled = ui
                .services
                .state
                .lock()
                .is_ok_and(|state| state.config.general.automatically_check_for_updates);
            if enabled
                && !ui.checked_this_startup
                && ui
                    .main
                    .upgrade()
                    .is_some_and(|main| main.window().is_visible())
            {
                ui.check(false);
            }
        });
    });
}

impl UpdateUi {
    fn ensure_dialog(&mut self) -> bool {
        if self.dialog.is_some() {
            return true;
        }
        let window = match LauncherUpdateWindow::new() {
            Ok(window) => window,
            Err(error) => {
                tracing::error!("Could not open update window: {error}");
                return false;
            }
        };
        self.themes
            .apply_cached_to_theme(&window.global::<Theme>(), false);
        self.themes.inner.borrow_mut().launcher_update = Some(window.as_weak());
        window.set_current_version(display_version().trim_start_matches('v').into());
        window.on_dismiss(|| with_ui(UpdateUi::dismiss));
        window.window().on_close_requested(|| {
            with_ui(UpdateUi::dismiss);
            slint::CloseRequestResponse::KeepWindowShown
        });
        window.on_release_notes(|| {
            with_ui(|ui| {
                if let Some(update) = &ui.update {
                    ui.open(update.release_notes().into());
                }
            });
        });
        window.on_show_file(|| {
            with_ui(|ui| {
                if let Some(folder) = ui.manual_file.as_deref().and_then(std::path::Path::parent) {
                    ui.open(folder.to_path_buf());
                }
            });
        });
        window.on_update_now(|| with_ui(UpdateUi::start_download));
        self.dialog = Some(window);
        true
    }

    fn open(&self, path: PathBuf) {
        let main = self.main.clone();
        self.services.rt.spawn_blocking(move || {
            if let Err(error) = open::that(path) {
                tracing::warn!("Could not open launcher update link or folder: {error}");
                let _ = main.upgrade_in_event_loop(|main| {
                    apply_main_status(&main, "Could not open the update link or folder.");
                });
            }
        });
    }

    fn show(&self) {
        if let (Some(dialog), Some(main)) = (&self.dialog, self.main.upgrade()) {
            window_positioning::show_centered_over(
                dialog.window(),
                main.window(),
                460.0,
                dialog.get_dialog_height(),
            );
        }
    }

    fn dismiss(&mut self) {
        if self.download.is_some() {
            return;
        }
        dispose_owned(&mut self.dialog, "update_component_destroyed");
        self.update = None;
        self.package = None;
        self.manual_file = None;
    }

    fn show_check(&mut self) -> bool {
        if self.check_window.is_none() {
            let window = match LauncherUpdateCheckWindow::new() {
                Ok(window) => window,
                Err(error) => {
                    tracing::error!("Could not open update check window: {error}");
                    return false;
                }
            };
            self.themes
                .apply_cached_to_theme(&window.global::<Theme>(), false);
            self.themes.inner.borrow_mut().launcher_update_check = Some(window.as_weak());
            window.on_cancel(|| with_ui(UpdateUi::cancel_check));
            window.window().on_close_requested(|| {
                with_ui(UpdateUi::cancel_check);
                slint::CloseRequestResponse::KeepWindowShown
            });
            self.check_window = Some(window);
        }
        if let (Some(window), Some(main)) = (&self.check_window, self.main.upgrade()) {
            window_positioning::show_centered_over(
                window.window(),
                main.window(),
                380.0,
                window.get_dialog_height(),
            );
        }
        true
    }

    fn cancel_check(&mut self) {
        if let Some(check) = &self.check {
            check.cancel();
        }
        dispose_owned(&mut self.check_window, "update_check_component_destroyed");
    }

    fn check(&mut self, manual: bool) {
        if self.download.is_some() {
            if let Some(progress) = &self.progress {
                window_positioning::present_if_visible(progress.window());
            }
            return;
        }
        if self.dialog.as_ref().is_some_and(|dialog| {
            dialog.get_available() && window_positioning::present_if_visible(dialog.window())
        }) {
            return;
        }
        if manual {
            if !self.show_check() {
                return;
            }
            self.dismiss();
            self.manual_check = true;
        }
        if self.check.is_some() {
            return;
        }
        let cancel = CancellationToken::new();
        self.checked_this_startup = true;
        self.check = Some(cancel.clone());
        let client = self.services.http_client.clone();
        self.services.rt.spawn(async move {
            use tracing::Instrument;
            let result = tokio::select! {
                biased;
                _ = cancel.cancelled() => Err(UpdateError::Cancelled),
                result = updates::check(&client).instrument(crate::startup_diagnostics::stage("bg.github_update_request")) => result.map(|update| {
                    update.map(|update| {
                        let package = update.package();
                        (update, package)
                    })
                }),
            };
            let _ = slint::invoke_from_event_loop(move || with_ui(|ui| ui.checked(result)));
        });
    }

    fn checked(&mut self, result: Result<Option<(Update, Option<Package>)>, UpdateError>) {
        let cancelled = self.check.take().is_some_and(|token| token.is_cancelled());
        let manual = std::mem::take(&mut self.manual_check);
        if cancelled {
            if self
                .check_window
                .as_ref()
                .is_some_and(|dialog| dialog.window().is_visible())
            {
                self.check(true);
            }
            return;
        }
        dispose_owned(&mut self.check_window, "update_check_component_destroyed");
        match result {
            Ok(Some((update, package))) => {
                if !self.ensure_dialog() {
                    return;
                }
                self.package = package;
                let dialog = self.dialog.as_ref().unwrap();
                dialog.set_available(true);
                dialog.set_up_to_date(false);
                dialog.set_manual_file(false);
                dialog.set_can_download(self.package.is_some());
                dialog.set_new_version(update.version.to_string().into());
                dialog.set_heading(localization::message("A new update is available!"));
                dialog.set_description(localization::message(if self.package.is_some() {
                    "A new version of CrabMC is ready to download and install."
                } else {
                    "No matching package was found. See the release notes for installation options."
                }));
                self.update = Some(update);
                self.show();
            }
            Ok(None) if manual => self.show_message(
                "You're up to date!",
                localization::message("You already have the latest version of CrabMC."),
                true,
            ),
            Err(error) if manual => {
                self.show_message("Could not check for updates", error_message(&error), false);
            }
            _ => {}
        }
    }

    fn show_message(&mut self, heading: &str, description: SharedString, up_to_date: bool) {
        if !self.ensure_dialog() {
            return;
        }
        let dialog = self.dialog.as_ref().unwrap();
        dialog.set_available(false);
        dialog.set_up_to_date(up_to_date);
        dialog.set_manual_file(false);
        dialog.set_heading(localization::message(heading));
        dialog.set_description(description);
        self.show();
    }

    fn show_manual_file(&mut self, file: PathBuf, failed: bool) {
        if !self.ensure_dialog() {
            return;
        }
        let dialog = self.dialog.as_ref().unwrap();
        dialog.set_available(false);
        dialog.set_up_to_date(false);
        dialog.set_manual_file(true);
        dialog.set_heading(localization::message(if failed {
            "The update could not be installed"
        } else {
            "The update is ready to install"
        }));
        dialog.set_description(localization::template(
            "Install the verified download manually: {0}",
            &[&file.display().to_string()],
        ));
        self.manual_file = Some(file);
        self.show();
    }

    fn start_download(&mut self) {
        let (Some(update), Some(package), Some(dialog)) =
            (self.update.clone(), self.package.clone(), &self.dialog)
        else {
            return;
        };
        if self.download.is_some() {
            return;
        }
        let progress = match TaskProgressWindow::new() {
            Ok(progress) => progress,
            Err(error) => {
                tracing::error!("Could not create launcher update progress: {error}");
                dialog
                    .set_description(localization::message("Could not open the download window."));
                return;
            }
        };
        let cancel = CancellationToken::new();
        self.themes
            .apply_cached_to_theme(&progress.global::<Theme>(), false);
        self.themes.inner.borrow_mut().launcher_update_progress = Some(progress.as_weak());
        progress.set_task_title(localization::message("Downloading CrabMC"));
        progress.set_step_text(localization::message(
            "Downloading and verifying the update...",
        ));
        progress.set_can_pause(false);
        progress.set_total_count(1);
        progress.set_download_items(ModelRc::new(VecModel::from(vec![DownloadTaskRow {
            id: "launcher-update".into(),
            name: package.asset.name.as_str().into(),
            provider: "GitHub Releases".into(),
            status: "Running".into(),
            ..Default::default()
        }])));
        let close = cancel.clone();
        let weak = progress.as_weak();
        progress.on_abort_confirmed(move || {
            close.cancel();
            if let Some(progress) = weak.upgrade() {
                progress.set_is_cancelling(true);
            }
        });
        progress.on_hide_clicked(|| {
            with_ui(|ui| {
                if let Some(progress) = &ui.progress {
                    let _ = progress.hide();
                }
            })
        });
        let close = cancel.clone();
        progress.window().on_close_requested(move || {
            close.cancel();
            slint::CloseRequestResponse::KeepWindowShown
        });
        dialog.set_busy(true);
        window_positioning::show_centered_over(progress.window(), dialog.window(), 580.0, 390.0);
        let weak = progress.as_weak();
        self.progress = Some(progress);
        self.download = Some(cancel.clone());

        let services = self.services.clone();
        self.services.rt.spawn(async move {
            let mut paths = services.paths.clone();
            if let Ok(state) = services.state.lock() {
                paths.apply_folder_settings(&state.config.folders);
            }
            let directory = paths.downloads_dir();
            let result = updates::download(
                &services.http_client,
                &update,
                &package,
                &directory,
                cancel.clone(),
                move |received, total, speed| {
                    let _ = weak.upgrade_in_event_loop(move |progress| {
                        let fraction = received as f32 / total.max(1) as f32;
                        progress.set_overall_progress(fraction);
                        progress
                            .set_overall_percent_text(format!("{:.0}%", fraction * 100.0).into());
                        let rows = progress.get_download_items();
                        if let Some(mut row) = rows.row_data(0) {
                            row.progress = fraction;
                            row.bytes_text = format!(
                                "{} / {}  ·  {}/s",
                                format_bytes(received),
                                format_bytes(total),
                                format_bytes(speed)
                            )
                            .into();
                            rows.set_row_data(0, row);
                        }
                    });
                },
            )
            .await;
            let result = match result {
                Ok(file) if !cancel.is_cancelled() => {
                    let allow_restart = services.state.lock().is_ok_and(|state| {
                        state.running_instances.is_empty() && state.active_installs.is_empty()
                    });
                    tokio::task::spawn_blocking(move || {
                        updates::prepare(file, package, update.version, allow_restart)
                    })
                    .await
                    .map_err(|error| UpdateError::Io(std::io::Error::other(error)))
                    .and_then(|result| result.map_err(UpdateError::from))
                }
                Ok(_) => Err(UpdateError::Cancelled),
                Err(err) => Err(err),
            };
            let _ = slint::invoke_from_event_loop(move || with_ui(|ui| ui.downloaded(result)));
        });
    }

    fn downloaded(&mut self, result: Result<PreparedUpdate, UpdateError>) {
        let cancelled = self
            .download
            .take()
            .is_some_and(|cancel| cancel.is_cancelled());
        dispose_owned(&mut self.progress, "update_progress_component_destroyed");
        if let Some(dialog) = &self.dialog {
            dialog.set_busy(false);
        }
        match result {
            Ok(PreparedUpdate::Restart(mut pipe, path)) => {
                let can_restart = self.services.state.lock().is_ok_and(|state| {
                    state.running_instances.is_empty() && state.active_installs.is_empty()
                });
                if cancelled {
                    let _ = pipe.write_all(b"cancel\n");
                } else if can_restart && pipe.write_all(b"install\n").is_ok() {
                    UPDATE_EXIT_PIPE.with(|cell| *cell.borrow_mut() = Some(pipe));
                    request_shutdown();
                } else {
                    self.show_manual_file(path, false);
                }
            }
            Ok(PreparedUpdate::Manual(path)) => {
                if cancelled {
                    let state = self.services.rt.clone();
                    state.spawn_blocking(move || {
                        let _ = std::fs::remove_file(&path);
                        if let Some(folder) = path.parent() {
                            let _ = std::fs::remove_dir(folder);
                        }
                    });
                } else {
                    self.show_manual_file(path, false);
                }
            }
            Err(error) if !cancelled => {
                tracing::warn!("Launcher update download failed: {error}");
                if let Some(dialog) = &self.dialog {
                    dialog.set_description(error_message(&error));
                }
            }
            _ => {}
        }
    }
}

fn error_message(error: &UpdateError) -> SharedString {
    match error {
        UpdateError::Connection(_) => {
            localization::message("Could not connect to GitHub Releases.")
        }
        UpdateError::NotFound => localization::message(
            "The GitHub Release or update package could not be found (HTTP 404).",
        ),
        UpdateError::HttpStatus(code) => localization::template(
            "GitHub Releases returned an unexpected error (HTTP {0}).",
            &[&code.to_string()],
        ),
        UpdateError::InvalidResponse(_) => {
            localization::message("GitHub Releases returned an invalid response.")
        }
        UpdateError::RateLimit => {
            localization::message("GitHub's request limit was reached. Please try again later.")
        }
        UpdateError::Integrity => {
            localization::message("The update failed its SHA-256 integrity check.")
        }
        UpdateError::Cancelled => localization::message("The update was cancelled."),
        UpdateError::Io(_) => localization::message("Could not prepare or install the update."),
    }
}

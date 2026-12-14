use super::*;
use crab_launcher::core::config::JavaSettings;
use crab_launcher::core::java::runtime::probe_java_for_major;
use std::path::Path;

const MAJORS: [u32; 4] = [8, 17, 21, 25];

pub(super) fn sync(window: &SettingsWindow, java: &JavaSettings) {
    let path = |major| {
        java.pinned_installations
            .get(&major)
            .map(|path| SharedString::from(path.as_str()))
            .unwrap_or_default()
    };
    window.set_pinned_java_8(path(8));
    window.set_pinned_java_17(path(17));
    window.set_pinned_java_21(path(21));
    window.set_pinned_java_25(path(25));
}

enum PinInput {
    Path(String),
    Browse,
}

pub(super) fn wire(settings: &Rc<SettingsWindow>, picker: &Rc<SelectJavaWindow>, svc: &Services) {
    {
        let weak = settings.as_weak();
        let svc = svc.clone();
        settings.on_pinned_java_path_submitted(move |major, path| {
            if let Some(window) = weak.upgrade() {
                change_pin(
                    &window,
                    &svc,
                    major as u32,
                    PinInput::Path(path.to_string()),
                );
            }
        });
    }
    {
        let weak = settings.as_weak();
        let svc = svc.clone();
        settings.on_pinned_java_browse(move |major| {
            if let Some(window) = weak.upgrade() {
                change_pin(&window, &svc, major as u32, PinInput::Browse);
            }
        });
    }
    {
        let weak = settings.as_weak();
        let picker = Rc::clone(picker);
        let svc = svc.clone();
        settings.on_pinned_java_detect(move |major| {
            let Some(window) = weak.upgrade() else { return };
            if window.get_pinned_java_busy() || !MAJORS.contains(&(major as u32)) {
                return;
            }
            picker.set_search_query(SharedString::new());
            picker.set_selected_path(SharedString::new());
            picker.set_error_message(SharedString::new());
            prepare_java_picker(&picker, &svc, SelectJavaTarget::Pinned(major as u32), None);
            window_positioning::show_modal_over(picker.window(), window.window(), 680.0, 440.0);
            if !picker.get_is_scanning() {
                picker.invoke_refresh_clicked();
            }
        });
    }
    {
        let weak = settings.as_weak();
        let svc = svc.clone();
        settings.on_pinned_java_test(move || {
            let Some(window) = weak.upgrade() else { return };
            if window.get_pinned_java_busy() {
                return;
            }
            let Ok(state) = svc.state.lock() else { return };
            let paths = state.config.java.pinned_installations.clone();
            drop(state);
            if paths.is_empty() {
                super::show_result_dialog(
                    window.window(),
                    &localization::message("Test Settings"),
                    &localization::message("No Java installations are pinned."),
                    "info",
                );
                return;
            }
            window.set_pinned_java_busy(true);
            let weak = weak.clone();
            svc.rt.spawn(async move {
                let mut sorted_paths: Vec<(u32, String)> = paths
                    .into_iter()
                    .filter(|(major, _)| MAJORS.contains(major))
                    .collect();
                sorted_paths.sort_by_key(|(major, _)| *major);
                let checks = futures_util::future::join_all(sorted_paths.into_iter().map(
                    |(major, path)| async move {
                        (major, probe_java_for_major(Path::new(&path), major).await)
                    },
                ))
                .await;
                let _ = weak.upgrade_in_event_loop(move |window| {
                    window.set_pinned_java_busy(false);
                    let mut failed = false;
                    let mut lines = Vec::new();
                    for (major, result) in checks {
                        match result {
                            Ok(runtime) => {
                                lines.push(format!("Java {major}: {}", runtime.display_label()))
                            }
                            Err(error) => {
                                failed = true;
                                lines.push(format!("Java {major}: {error}"));
                            }
                        }
                    }
                    super::show_result_dialog(
                        window.window(),
                        &localization::message("Test Settings"),
                        &lines.join("\n"),
                        if failed { "error" } else { "success" },
                    );
                });
            });
        });
    }
}

pub(super) fn pin_selected(
    window: &SettingsWindow,
    svc: &Services,
    major: u32,
    path: SharedString,
) {
    change_pin(window, svc, major, PinInput::Path(path.to_string()));
}

fn status(window: &SettingsWindow, message: SharedString, error: bool) {
    window.set_pinned_java_error(error);
    window.set_pinned_java_status(message);
}

fn change_pin(window: &SettingsWindow, svc: &Services, major: u32, input: PinInput) {
    if window.get_pinned_java_busy() || !MAJORS.contains(&major) {
        return;
    }
    window.set_pinned_java_busy(true);
    status(
        window,
        localization::message("Validating pinned Java installations…"),
        false,
    );
    let weak = window.as_weak();
    let svc = svc.clone();
    svc.rt.clone().spawn(async move {
        let result = update_pin(&svc, major, input).await;
        let _ = weak.upgrade_in_event_loop(move |window| {
            window.set_pinned_java_busy(false);
            if let Ok(state) = svc.state.lock() {
                sync(&window, &state.config.java);
            }
            match result {
                Ok(Some(true)) => status(
                    &window,
                    localization::template("Java {0} pinned.", &[&major]),
                    false,
                ),
                Ok(Some(false)) => status(
                    &window,
                    localization::template("Java {0} unpinned.", &[&major]),
                    false,
                ),
                Ok(None) => status(&window, SharedString::new(), false),
                Err(error) => status(
                    &window,
                    localization::template("Could not pin Java {0}: {1}", &[&major, &error]),
                    true,
                ),
            }
        });
    });
}

async fn update_pin(
    svc: &Services,
    major: u32,
    input: PinInput,
) -> std::result::Result<Option<bool>, String> {
    let path = match input {
        PinInput::Path(path) if path.trim().is_empty() => None,
        PinInput::Path(path) => Some(PathBuf::from(path.trim())),
        PinInput::Browse => match tokio::task::spawn_blocking(pick_java_executable).await {
            Ok(Ok(Some(path))) => Some(path),
            Ok(Ok(None)) => return Ok(None),
            Ok(Err(error)) => return Err(error.to_string()),
            Err(error) => return Err(error.to_string()),
        },
    };
    let path = if let Some(path) = path {
        let path = std::path::absolute(path).map_err(|error| error.to_string())?;
        probe_java_for_major(&path, major)
            .await
            .map_err(|error| error.to_string())?;
        Some(path.to_string_lossy().into_owned())
    } else {
        None
    };
    let has_pin = path.is_some();
    let mut config = svc
        .state
        .lock()
        .map_err(|error| error.to_string())?
        .config
        .clone();
    if let Some(path) = path {
        config.java.pinned_installations.insert(major, path);
    } else {
        config.java.pinned_installations.remove(&major);
    }
    save_config(&svc.paths, &config)
        .await
        .map_err(|error| error.to_string())?;
    svc.state
        .lock()
        .map_err(|error| error.to_string())?
        .config
        .java
        .pinned_installations = config.java.pinned_installations;
    Ok(Some(has_pin))
}

use super::{
    DownloadTaskRow, ExportEntry, ExportInstanceWindow, MainWindow, Model, ModelRc, Services,
    SharedString, TaskProgressWindow, Theme, ThemeBroadcaster, VecModel, apply_main_status,
    find_instance_by_id, format_bytes, localization, window_positioning,
};
use crab_launcher::error::LauncherError;
use crab_launcher::services::modpack::{
    CurseForgeExportResolution, ExportFile, ExportFormat, ExportMetadata, export_files,
    export_instance_with_options, resolve_curseforge_export_mods,
};
use slint::{CloseRequestResponse, ComponentHandle};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use std::{
    collections::BTreeSet,
    ops::Range,
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Selection {
    files: Vec<ExportFile>,
    expanded: BTreeSet<String>,
    optional: BTreeSet<String>,
    rows: Vec<Range<usize>>,
}

impl Selection {
    fn visible_rows(&mut self) -> Vec<ExportEntry> {
        let mut rows = Vec::new();
        self.rows.clear();
        let mut index = 0;
        while index < self.files.len() {
            let file = &self.files[index];
            if let Some((folder, _)) = file.path.split_once('/') {
                let prefix = format!("{folder}/");
                let end = index
                    + self.files[index..].partition_point(|file| file.path.starts_with(&prefix));
                let range = index..end;
                let expanded = self.expanded.contains(folder);
                rows.push(export_row(
                    folder,
                    &self.files[range.clone()],
                    true,
                    expanded,
                    false,
                    &self.optional,
                ));
                self.rows.push(range);
                if expanded {
                    for file_index in index..end {
                        let file = &self.files[file_index];
                        rows.push(export_row(
                            &file.path[prefix.len()..],
                            std::slice::from_ref(file),
                            false,
                            false,
                            true,
                            &self.optional,
                        ));
                        self.rows.push(file_index..file_index + 1);
                    }
                }
                index = end;
            } else {
                rows.push(export_row(
                    &file.path,
                    std::slice::from_ref(file),
                    false,
                    false,
                    false,
                    &self.optional,
                ));
                self.rows.push(index..index + 1);
                index += 1;
            }
        }
        rows
    }

    fn refresh(&mut self, window: &ExportInstanceWindow) {
        let rows = self.visible_rows();
        let model = window.get_entries();
        if model.row_count() == rows.len() {
            for (index, row) in rows.into_iter().enumerate() {
                if model.row_data(index).as_ref() != Some(&row) {
                    model.set_row_data(index, row);
                }
            }
        } else {
            window.set_entries(ModelRc::new(VecModel::from(rows)));
        }
    }
}

fn export_row(
    name: &str,
    files: &[ExportFile],
    folder: bool,
    expanded: bool,
    nested: bool,
    optional: &BTreeSet<String>,
) -> ExportEntry {
    let count = files.iter().filter(|file| file.included).count();
    let size = files
        .iter()
        .fold(0u64, |total, file| total.saturating_add(file.size));
    let can_optional = !folder
        && files.len() == 1
        && files[0].path.starts_with("mods/")
        && files[0].path.ends_with(".jar");
    let is_optional = can_optional && optional.contains(&files[0].path);
    ExportEntry {
        path: name.into(),
        size_label: format_bytes(size).into(),
        included: count == files.len(),
        mixed: count > 0 && count < files.len(),
        folder,
        expanded,
        nested,
        can_optional,
        optional: is_optional,
    }
}

pub(super) fn wire(main: &MainWindow, themes: &ThemeBroadcaster, svc: &Services) {
    let themes = themes.clone();
    let svc = svc.clone();
    let main_weak = main.as_weak();
    let dialog = super::DialogSlot::<ExportInstanceWindow>::default();
    main.on_request_export_instance(move |id, format_id| {
        let Some(main) = main_weak.upgrade() else {
            return;
        };
        let Some((instance, false)) = find_instance_by_id(&svc, &id) else {
            return;
        };
        if let Some(current) = dialog.borrow().as_ref()
            && (current.0.get_busy() || window_positioning::present_if_visible(current.0.window()))
        {
            return;
        }
        let selection = Arc::new(Mutex::new(Selection::default()));
        let window = {
            let window = match ExportInstanceWindow::new() {
                Ok(window) => window,
                Err(err) => {
                    apply_main_status(&main, err.to_string());
                    return;
                }
            };
            themes.apply_cached_to_theme(&window.global::<Theme>(), false);
            super::window_sizes::remember(window.window(), "export-instance");
            themes.inner.borrow_mut().export_instance = Some(window.as_weak());
            connect(&window, &dialog, &main, &svc, &selection, themes.clone());
            *dialog.borrow_mut() = Some(super::DialogSession(window.clone_strong()));
            window
        };
        window.set_instance_id(id);
        window.set_instance_name(SharedString::from(&instance.name));
        window.set_export_format(SharedString::from(
            ExportFormat::from_id(format_id.as_str()).id(),
        ));
        window.set_ready(false);
        window.set_busy(true);
        window.set_entries(ModelRc::default());
        window.set_pack_name(SharedString::from(&instance.name));
        window.set_pack_version(SharedString::from("1.0.0"));
        window.set_pack_author(SharedString::new());
        window.set_pack_summary(SharedString::new());
        window.set_status(localization::message("Reading instance files…"));
        let is_pack = format_id == "modrinth" || format_id == "curseforge";
        window_positioning::show_centered_over(
            window.window(),
            main.window(),
            640.0,
            if is_pack { 560.0 } else { 480.0 },
        );

        let weak = window.as_weak();
        let game = svc.paths.instance_game_dir(&instance.dir_name);
        let format = format(&window);
        let selection = selection.clone();
        svc.rt.spawn_blocking(move || {
            let result = export_files(&game, format);
            let _ = weak.upgrade_in_event_loop(move |window| {
                window.set_busy(false);
                match result {
                    Ok(files) => {
                        let mut selection = selection.lock().unwrap();
                        *selection = Selection {
                            files,
                            ..Selection::default()
                        };
                        selection.refresh(&window);
                        window.set_status(SharedString::new());
                        window.set_ready(true);
                    }
                    Err(err) => window.set_status(localization::message(&err.to_string())),
                }
            });
        });
    });
}

fn format(window: &ExportInstanceWindow) -> ExportFormat {
    ExportFormat::from_id(window.get_export_format().as_str())
}

fn connect(
    window: &ExportInstanceWindow,
    dialog: &super::DialogSlot<ExportInstanceWindow>,
    main: &MainWindow,
    svc: &Services,
    selection: &Arc<Mutex<Selection>>,
    themes: ThemeBroadcaster,
) {
    let weak = window.as_weak();
    window.window().on_close_requested(move || {
        if let Some(window) = weak.upgrade() {
            window.invoke_cancel_clicked();
        }
        CloseRequestResponse::KeepWindowShown
    });
    let weak = window.as_weak();
    let slot = std::rc::Rc::downgrade(dialog);
    window.on_cancel_clicked(move || {
        if let (Some(window), Some(slot)) = (weak.upgrade(), slot.upgrade())
            && !window.get_busy()
        {
            super::close_dialog(&window, &slot, "export_component_destroyed");
        }
    });
    let weak = window.as_weak();
    let choices = selection.clone();
    window.on_toggle_entry(move |index, included| {
        if let Some(window) = weak.upgrade() {
            let mut choices = choices.lock().unwrap();
            if let Some(range) = choices.rows.get(index as usize).cloned() {
                for file in &mut choices.files[range] {
                    file.included = included;
                }
                choices.refresh(&window);
            }
        }
    });
    let weak = window.as_weak();
    let choices = selection.clone();
    window.on_toggle_optional(move |index, opt| {
        if let Some(window) = weak.upgrade() {
            let mut choices = choices.lock().unwrap();
            if let Some(range) = choices.rows.get(index as usize).cloned()
                && range.len() == 1
            {
                let path = choices.files[range.start].path.clone();
                if opt {
                    choices.optional.insert(path);
                } else {
                    choices.optional.remove(&path);
                }
                choices.refresh(&window);
            }
        }
    });
    let weak = window.as_weak();
    let choices = selection.clone();
    window.on_toggle_folder(move |folder| {
        if let Some(window) = weak.upgrade() {
            let mut choices = choices.lock().unwrap();
            if !choices.expanded.remove(folder.as_str()) {
                choices.expanded.insert(folder.to_string());
            }
            choices.refresh(&window);
        }
    });
    let weak = window.as_weak();
    let choices = selection.clone();
    window.on_toggle_all(move |included| {
        if let Some(window) = weak.upgrade() {
            let mut choices = choices.lock().unwrap();
            for file in &mut choices.files {
                file.included = included;
            }
            choices.refresh(&window);
        }
    });
    let weak = window.as_weak();
    let main_weak = main.as_weak();
    let svc = svc.clone();
    let selection = selection.clone();
    let mut progress_session = None;
    window.on_save_clicked(move || {
        let Some(window) = weak.upgrade() else { return };
        if window.get_busy() || !window.get_ready() {
            return;
        }
        let Some((instance, false)) = find_instance_by_id(&svc, &window.get_instance_id()) else {
            window.set_status(localization::message("Stop the instance before exporting."));
            return;
        };
        let progress = match TaskProgressWindow::new() {
            Ok(progress) => progress,
            Err(err) => {
                window.set_status(localization::message(&err.to_string()));
                return;
            }
        };
        themes.apply_cached_to_theme(&progress.global::<Theme>(), false);
        super::window_sizes::remember(progress.window(), "export-progress");
        themes.inner.borrow_mut().export_progress = Some(progress.as_weak());
        let progress = progress_session
            .insert(super::DialogSession(progress))
            .0
            .as_weak();
        let format = format(&window);
        let extension = format.extension();
        let default_name = format!("{}.{}", instance.dir_name, extension);
        let title = localization::message("Export Instance");
        let filter = match format {
            ExportFormat::Modrinth => localization::message("Modrinth (.mrpack)"),
            ExportFormat::CurseForge => localization::message("CurseForge (.zip)"),
            ExportFormat::CrabZip => localization::message("CrabMC (.zip)"),
        };
        let title = title.to_string();
        let filter = filter.to_string();
        let (selected, optional_files) = {
            let guard = selection.lock().unwrap();
            let sel = guard
                .files
                .iter()
                .filter(|file| file.included)
                .map(|file| file.path.clone())
                .collect::<Vec<_>>();
            (sel, guard.optional.clone())
        };
        let export_meta = ExportMetadata {
            name: window.get_pack_name().to_string(),
            version: window.get_pack_version().to_string(),
            author: window.get_pack_author().to_string(),
            summary: window.get_pack_summary().to_string(),
            optional_files,
        };
        let game = svc.paths.instance_game_dir(&instance.dir_name);
        window.set_busy(true);
        window.set_status(SharedString::new());
        let weak = weak.clone();
        let main_weak = main_weak.clone();
        let state = svc.state.clone();
        let http_client = svc.http_client.clone();
        let rt_handle = svc.rt.clone();
        svc.rt.spawn_blocking(move || {
            let result: Result<Option<(PathBuf, Option<String>)>, String> = (|| {
                let Some(destination) =
                    choose_destination(&title, &filter, extension, &default_name)?
                else {
                    return Ok(None);
                };
                let available = state.lock().is_ok_and(|state| {
                    state.instances.iter().any(|item| item.id == instance.id)
                        && !state.running_instances.contains(&instance.id)
                        && !state.active_installs.contains_key(&instance.id)
                });
                if !available {
                    return Err("The instance is no longer available for export.".into());
                }
                let total = selected.len();
                let cancellation = CancellationToken::new();
                let cancel = cancellation.clone();
                let parent = weak.clone();
                let name = instance.name.clone();
                let _ = progress.upgrade_in_event_loop(move |progress| {
                    let Some(parent) = parent.upgrade() else {
                        return;
                    };
                    start_progress(&progress, &parent, &name, total, cancel);
                });

                let cf_resolution = if matches!(format, ExportFormat::CurseForge) {
                    let _ = progress.upgrade_in_event_loop(move |progress| {
                        progress
                            .set_step_text(localization::message("Identifying CurseForge mods…"));
                    });
                    match rt_handle.block_on(resolve_curseforge_export_mods(
                        &http_client,
                        &game,
                        &selected,
                        &cancellation,
                    )) {
                        Ok(res) => res,
                        Err(LauncherError::Cancelled) => {
                            let _ = progress.upgrade_in_event_loop(|progress| {
                                progress.set_is_finished(true);
                                super::window_sizes::hide(progress.window());
                            });
                            return Ok(None);
                        }
                        Err(err) => {
                            let _ = progress.upgrade_in_event_loop(|progress| {
                                progress.set_is_finished(true);
                                super::window_sizes::hide(progress.window());
                            });
                            return Err(err.to_string());
                        }
                    }
                } else {
                    CurseForgeExportResolution::default()
                };

                let mut last_update = None;
                let result = export_instance_with_options(
                    &instance,
                    &game,
                    format,
                    &selected,
                    &cf_resolution,
                    &export_meta,
                    &destination,
                    |completed, path| {
                        if path.is_some()
                            && last_update.is_some_and(|last: Instant| {
                                last.elapsed() < Duration::from_millis(100)
                            })
                        {
                            return;
                        }
                        last_update = Some(Instant::now());
                        let path = path.map(str::to_owned);
                        let _ = progress.upgrade_in_event_loop(move |progress| {
                            update_progress(&progress, completed, total, path.as_deref());
                        });
                    },
                    &cancellation,
                );
                let _ = progress.upgrade_in_event_loop(|progress| {
                    progress.set_is_finished(true);
                    super::window_sizes::hide(progress.window());
                });
                match result {
                    Ok(()) => {
                        let summary_note = if matches!(format, ExportFormat::CurseForge) {
                            let matched = cf_resolution.matched_mods.len();
                            let unid = cf_resolution.unidentified_mods.len();
                            let restricted = cf_resolution.restricted_mods.len();
                            let mut parts = Vec::new();
                            parts.push(format!("{matched} CurseForge manifest mod(s)"));
                            if unid > 0 {
                                parts.push(format!(
                                    "{unid} unidentified mod(s) bundled in overrides"
                                ));
                            }
                            if restricted > 0 {
                                parts.push(format!(
                                    "{restricted} mod(s) with restricted third-party download"
                                ));
                            }
                            Some(parts.join(", "))
                        } else {
                            None
                        };
                        Ok(Some((destination, summary_note)))
                    }
                    Err(LauncherError::Cancelled) => Ok(None),
                    Err(err) => Err(err.to_string()),
                }
            })();
            let _ = weak.upgrade_in_event_loop(move |window| {
                window.set_busy(false);
                match result {
                    Ok(Some((destination, note))) => {
                        window.invoke_cancel_clicked();
                        if let Some(main) = main_weak.upgrade() {
                            let base = localization::template(
                                "Exported instance to {0}.",
                                &[&destination.display().to_string()],
                            )
                            .to_string();
                            let msg = match note {
                                Some(detail) => format!("{base} ({detail})"),
                                None => base,
                            };
                            apply_main_status(&main, msg);
                        }
                    }
                    Ok(None) => {}
                    Err(err) => window.set_status(localization::message(&err)),
                }
            });
        });
    });
}

fn start_progress(
    progress: &TaskProgressWindow,
    parent: &ExportInstanceWindow,
    name: &str,
    total: usize,
    cancellation: CancellationToken,
) {
    progress.set_task_title(localization::message("Export Instance"));
    progress.set_step_text(localization::message("Exporting instance…"));
    progress.set_task_state("Running".into());
    progress.set_can_pause(false);
    progress.set_elapsed_seconds(0);
    progress.set_is_finished(false);
    progress.set_is_cancelling(false);
    progress.set_total_count(total as i32);
    progress.set_download_items(ModelRc::new(VecModel::from(vec![DownloadTaskRow {
        id: "export".into(),
        name: name.into(),
        ..Default::default()
    }])));
    update_progress(progress, 0, total, Some(""));
    let weak = progress.as_weak();
    progress.on_abort_confirmed(move || {
        cancellation.cancel();
        if let Some(progress) = weak.upgrade() {
            progress.set_is_cancelling(true);
        }
    });
    progress
        .window()
        .on_close_requested(|| CloseRequestResponse::KeepWindowShown);
    window_positioning::show_centered_over(progress.window(), parent.window(), 580.0, 390.0);
}

fn update_progress(
    progress: &TaskProgressWindow,
    completed: usize,
    total: usize,
    path: Option<&str>,
) {
    let fraction = if total == 0 {
        0.0
    } else {
        completed as f32 / total as f32
    };
    let fraction = fraction.min(0.99);
    let percent = format!("{:.0}%", fraction * 100.0);
    progress.set_completed_count(completed as i32);
    progress.set_overall_progress(fraction);
    progress.set_overall_percent_text(percent.into());
    let rows = progress.get_download_items();
    if let Some(mut row) = rows.row_data(0) {
        row.progress = fraction;
        row.status = if path.is_some() {
            "Running".into()
        } else {
            localization::message("Finalizing archive…")
        };
        row.bytes_text = path.unwrap_or_default().into();
        rows.set_row_data(0, row);
    }
}

fn choose_destination(
    title: &str,
    filter: &str,
    extension: &str,
    default_name: &str,
) -> Result<Option<PathBuf>, String> {
    let Some(mut path) =
        crab_launcher::platform::pick_save_file(title, filter, &[extension], Some(default_name))
            .map_err(|err| err.to_string())?
    else {
        return Ok(None);
    };
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
    {
        let mut name = path
            .file_name()
            .ok_or("Invalid export destination.")?
            .to_os_string();
        name.push(format!(".{extension}"));
        path.set_file_name(name);
        if path.exists() {
            return Err("Enter the full filename to replace an existing archive.".into());
        }
    }
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_keep_individual_selections_when_collapsed() {
        let mut selection = Selection {
            files: [
                ("config/alpha.txt", true),
                ("config/nested/beta.txt", false),
                ("options.txt", true),
            ]
            .into_iter()
            .map(|(path, included)| ExportFile {
                path: path.into(),
                size: 1,
                included,
            })
            .collect(),
            ..Default::default()
        };
        let rows = selection.visible_rows();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].folder && rows[0].mixed);
        assert_eq!(selection.rows[0], 0..2);

        selection.expanded.insert("config".into());
        let rows = selection.visible_rows();
        assert_eq!(rows.len(), 4);
        assert!(rows[1].included && !rows[2].included);
        assert_eq!(rows[2].path.as_str(), "nested/beta.txt");
        selection.expanded.clear();
        assert!(selection.visible_rows()[0].mixed);
    }
}

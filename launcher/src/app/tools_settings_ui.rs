use super::*;
use crab_launcher::core::config::ToolsSettings;
use crab_launcher::core::tools::{
    check_jprofiler, check_mcedit, check_text_editor, check_visualvm, is_jprofiler_available,
    is_mcedit_available, is_visualvm_available, JPROFILER_URL, MCEDIT_URL, VISUALVM_URL,
};

/// Populates the Global Settings -> Tools tab UI from `ToolsSettings`.
pub(super) fn populate_tools_ui(sw: &SettingsWindow, tools: &ToolsSettings) {
    let jp = tools.jprofiler_path.clone().unwrap_or_default();
    let jp_check = check_jprofiler(&jp);
    sw.set_tool_jprofiler_path(SharedString::from(&jp));
    sw.set_tool_jprofiler_valid(jp_check.valid);
    sw.set_tool_jprofiler_status(if jp.trim().is_empty() {
        SharedString::new()
    } else if jp_check.valid {
        localization::message("Configured")
    } else {
        localization::message(&jp_check.message)
    });

    let vvm = tools.visualvm_path.clone().unwrap_or_default();
    let vvm_check = check_visualvm(&vvm);
    sw.set_tool_visualvm_path(SharedString::from(&vvm));
    sw.set_tool_visualvm_valid(vvm_check.valid);
    sw.set_tool_visualvm_status(if vvm.trim().is_empty() {
        SharedString::new()
    } else if vvm_check.valid {
        localization::message("Configured")
    } else {
        localization::message(&vvm_check.message)
    });

    let mc = tools.mcedit_path.clone().unwrap_or_default();
    let mc_check = check_mcedit(&mc);
    sw.set_tool_mcedit_path(SharedString::from(&mc));
    sw.set_tool_mcedit_valid(mc_check.valid);
    sw.set_tool_mcedit_status(if mc.trim().is_empty() {
        SharedString::new()
    } else if mc_check.valid {
        localization::message("Configured")
    } else {
        localization::message(&mc_check.message)
    });

    let te = tools.text_editor.clone().unwrap_or_default();
    let te_check = check_text_editor(&te);
    sw.set_tool_text_editor_path(SharedString::from(&te));
    sw.set_tool_text_editor_valid(te_check.valid);
    sw.set_tool_text_editor_status(if te.trim().is_empty() {
        SharedString::new()
    } else if te_check.valid {
        localization::message("Configured")
    } else {
        localization::message(&te_check.message)
    });
    sw.set_tool_use_system_text_editor(tools.use_system_text_editor);
}

/// Immediately updates Launch dropdown profiler availability and Worlds MCEdit availability
/// across `MainWindow` and `EditInstanceWindow`.
pub(super) fn sync_tools_availability(
    main_win: Option<&MainWindow>,
    edit_win: Option<&EditInstanceWindow>,
    tools: &ToolsSettings,
) {
    let jp_ok = is_jprofiler_available(tools);
    let vvm_ok = is_visualvm_available(tools);
    let mcedit_ok = is_mcedit_available(tools);

    if let Some(mw) = main_win {
        mw.set_jprofiler_available(jp_ok);
        mw.set_visualvm_available(vvm_ok);
    }
    if let Some(ew) = edit_win {
        ew.set_jprofiler_available(jp_ok);
        ew.set_visualvm_available(vvm_ok);
        ew.set_mcedit_available(mcedit_ok);
    }
}

fn persist_tools_and_sync(
    sw_weak: &Weak<SettingsWindow>,
    main_weak: &Weak<MainWindow>,
    edit_weak: &Weak<EditInstanceWindow>,
    svc: &Services,
    updater: impl FnOnce(&mut ToolsSettings),
) {
    let cfg_opt = svc.state.lock().ok().map(|mut g| {
        updater(&mut g.config.tools);
        g.config.clone()
    });
    if let Some(cfg) = cfg_opt {
        if let Some(sw) = sw_weak.upgrade() {
            populate_tools_ui(&sw, &cfg.tools);
        }
        sync_tools_availability(
            main_weak.upgrade().as_ref(),
            edit_weak.upgrade().as_ref(),
            &cfg.tools,
        );
        let paths = svc.paths.clone();
        svc.rt.spawn(async move {
            let _ = save_config(&paths, &cfg).await;
        });
    }
}

pub(super) fn wire_tools_settings_callbacks(
    settings_window: &SettingsWindow,
    main_window: &MainWindow,
    edit_window: &EditInstanceWindow,
    svc: &Services,
) {
    // Tools tab opened -> re-check tool availability on disk
    {
        let sw_weak = settings_window.as_weak();
        let main_weak = main_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        settings_window.on_tools_tab_opened(move || {
            let tools = svc
                .state
                .lock()
                .ok()
                .map(|g| g.config.tools.clone())
                .unwrap_or_default();
            if let Some(sw) = sw_weak.upgrade() {
                populate_tools_ui(&sw, &tools);
            }
            sync_tools_availability(
                main_weak.upgrade().as_ref(),
                edit_weak.upgrade().as_ref(),
                &tools,
            );
        });
    }

    // Path edited (Click & Apply)
    {
        let sw_weak = settings_window.as_weak();
        let main_weak = main_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        settings_window.on_tool_path_changed(move |tool_id, raw| {
            let trimmed = raw.trim().to_string();
            let opt = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
            let id = tool_id.to_string();
            persist_tools_and_sync(
                &sw_weak,
                &main_weak,
                &edit_weak,
                &svc,
                move |tools| match id.as_str() {
                    "jprofiler" => tools.jprofiler_path = opt,
                    "visualvm" => tools.visualvm_path = opt,
                    "mcedit" => tools.mcedit_path = opt,
                    "text-editor" => tools.text_editor = opt,
                    _ => {}
                },
            );
        });
    }

    // Use system default text editor toggled
    {
        let sw_weak = settings_window.as_weak();
        let main_weak = main_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        settings_window.on_tool_use_system_editor_toggled(move |use_sys| {
            persist_tools_and_sync(&sw_weak, &main_weak, &edit_weak, &svc, move |tools| {
                tools.use_system_text_editor = use_sys;
            });
        });
    }

    // Browse button
    {
        let sw_weak = settings_window.as_weak();
        let main_weak = main_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        settings_window.on_tool_browse_clicked(move |tool_id| {
            let id = tool_id.to_string();
            let sw_weak = sw_weak.clone();
            let main_weak = main_weak.clone();
            let edit_weak = edit_weak.clone();
            let svc = svc.clone();
            let rt = svc.rt.clone();
            rt.spawn(async move {
                let picked = tokio::task::spawn_blocking(move || {
                    if id == "jprofiler" {
                        crab_launcher::platform::pick_folder("Select JProfiler Directory")
                            .ok()
                            .flatten()
                            .or_else(|| {
                                crab_launcher::platform::pick_open_file(
                                    "Select JProfiler Executable",
                                    "All files (*)",
                                    &[],
                                )
                                .ok()
                                .flatten()
                            })
                    } else {
                        let title = match id.as_str() {
                            "visualvm" => "Select VisualVM Executable",
                            "mcedit" => "Select MCEdit Executable",
                            _ => "Select Text Editor Executable",
                        };
                        crab_launcher::platform::pick_open_file(title, "All files (*)", &[])
                            .ok()
                            .flatten()
                    }
                })
                .await
                .ok()
                .flatten();

                if let Some(path) = picked {
                    let path_str = path.to_string_lossy().to_string();
                    let id_copy = tool_id.to_string();
                    let _ = slint::invoke_from_event_loop(move || {
                        persist_tools_and_sync(
                            &sw_weak,
                            &main_weak,
                            &edit_weak,
                            &svc,
                            move |tools| match id_copy.as_str() {
                                "jprofiler" => tools.jprofiler_path = Some(path_str),
                                "visualvm" => tools.visualvm_path = Some(path_str),
                                "mcedit" => tools.mcedit_path = Some(path_str),
                                "text-editor" => tools.text_editor = Some(path_str),
                                _ => {}
                            },
                        );
                    });
                }
            });
        });
    }

    // Check button
    {
        let sw_weak = settings_window.as_weak();
        let main_weak = main_window.as_weak();
        let edit_weak = edit_window.as_weak();
        let svc = svc.clone();
        settings_window.on_tool_check_clicked(move |tool_id| {
            let Some(sw) = sw_weak.upgrade() else {
                return;
            };
            let id = tool_id.to_string();
            let res = match id.as_str() {
                "jprofiler" => {
                    let r = check_jprofiler(sw.get_tool_jprofiler_path().as_str());
                    sw.set_tool_jprofiler_valid(r.valid);
                    sw.set_tool_jprofiler_status(SharedString::from(&r.message));
                    r
                }
                "visualvm" => {
                    let r = check_visualvm(sw.get_tool_visualvm_path().as_str());
                    sw.set_tool_visualvm_valid(r.valid);
                    sw.set_tool_visualvm_status(SharedString::from(&r.message));
                    r
                }
                "mcedit" => {
                    let r = check_mcedit(sw.get_tool_mcedit_path().as_str());
                    sw.set_tool_mcedit_valid(r.valid);
                    sw.set_tool_mcedit_status(SharedString::from(&r.message));
                    r
                }
                "text-editor" => {
                    let r = check_text_editor(sw.get_tool_text_editor_path().as_str());
                    sw.set_tool_text_editor_valid(r.valid);
                    sw.set_tool_text_editor_status(SharedString::from(&r.message));
                    r
                }
                _ => return,
            };
            if res.valid {
                sw.set_error_message(SharedString::new());
                sw.set_status_message(SharedString::from(&res.message));
            } else {
                sw.set_status_message(SharedString::new());
                sw.set_error_message(SharedString::from(&res.message));
            }
            if let Ok(g) = svc.state.lock() {
                sync_tools_availability(
                    main_weak.upgrade().as_ref(),
                    edit_weak.upgrade().as_ref(),
                    &g.config.tools,
                );
            }
        });
    }

    // Open official website link
    {
        let svc = svc.clone();
        settings_window.on_tool_open_url_clicked(move |tool_id| {
            let url = match tool_id.as_str() {
                "jprofiler" => JPROFILER_URL,
                "visualvm" => VISUALVM_URL,
                "mcedit" => MCEDIT_URL,
                _ => return,
            };
            svc.rt.spawn_blocking(move || {
                let _ = open::that(url);
            });
        });
    }
}

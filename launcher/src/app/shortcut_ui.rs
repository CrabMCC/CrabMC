use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};

use crab_launcher::platform::shortcut::{
    create_instance_shortcut, resolve_shortcut_target_path, ShortcutDestination, ShortcutSpec,
};

use super::{
    apply_main_status, load_instance_icon_image, localization, resolve_instance_icon_disk_path,
    window_positioning, window_sizes, ConfirmDialogWindow, CreateShortcutWindow, DropdownOption,
    MainWindow, Services, Theme, ThemeBroadcaster,
};

pub(super) fn wire(main_window: &MainWindow, broadcaster: &ThemeBroadcaster, svc: &Services) {
    let dialog_slot: Rc<RefCell<Option<Rc<CreateShortcutWindow>>>> = Rc::new(RefCell::new(None));
    let confirm_slot: Rc<RefCell<Option<Rc<ConfirmDialogWindow>>>> = Rc::new(RefCell::new(None));
    let pending_spec: Rc<RefCell<Option<ShortcutSpec>>> = Rc::new(RefCell::new(None));

    let mw_weak = main_window.as_weak();
    let tb = broadcaster.clone();
    let svc = svc.clone();

    main_window.on_create_shortcut_clicked(move |instance_id| {
        let id_str = instance_id.trim().to_string();
        if id_str.is_empty() {
            return;
        }

        let (instance_opt, accounts_list) = match svc.state.lock() {
            Ok(g) => (
                g.instances.iter().find(|i| i.id == id_str).cloned(),
                g.accounts.clone(),
            ),
            Err(_) => return,
        };
        let Some(instance) = instance_opt else {
            return;
        };

        let win = {
            let mut slot = dialog_slot.borrow_mut();
            if let Some(existing) = slot.as_ref() {
                Rc::clone(existing)
            } else {
                let created = match CreateShortcutWindow::new() {
                    Ok(w) => Rc::new(w),
                    Err(err) => {
                        tracing::error!("Failed to create CreateShortcutWindow: {err}");
                        return;
                    }
                };
                tb.apply_cached_to_theme(&created.global::<Theme>(), false);
                tb.set_create_shortcut(created.as_weak());
                window_sizes::remember(created.window(), "create-shortcut");

                // Browse custom directory
                {
                    let dw = created.as_weak();
                    let rt = svc.rt.clone();
                    created.on_browse_dir_clicked(move || {
                        let dw = dw.clone();
                        rt.spawn_blocking(move || {
                            if let Ok(Some(folder)) = crab_launcher::platform::pick_folder(
                                "Select Shortcut Destination Folder",
                            ) {
                                let path_str = folder.to_string_lossy().to_string();
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(w) = dw.upgrade() {
                                        w.set_custom_dir_path(SharedString::from(path_str));
                                    }
                                });
                            }
                        });
                    });
                }

                // Account dropdown selection
                {
                    let dw = created.as_weak();
                    let svc_acc = svc.clone();
                    created.on_account_selected(move |acc_id| {
                        if let Some(w) = dw.upgrade() {
                            w.set_selected_account_id(acc_id.clone());
                            let label = svc_acc
                                .state
                                .lock()
                                .ok()
                                .and_then(|g| {
                                    g.accounts
                                        .iter()
                                        .find(|a| a.id == acc_id.as_str())
                                        .map(|a| a.username.clone())
                                })
                                .unwrap_or_else(|| acc_id.to_string());
                            w.set_selected_account_label(SharedString::from(label));
                        }
                    });
                }

                // Cancel
                {
                    let dw = created.as_weak();
                    created.on_cancel_clicked(move || {
                        if let Some(w) = dw.upgrade() {
                            window_sizes::hide(w.window());
                        }
                    });
                }

                // Create Shortcut (with overwrite confirmation if target exists)
                {
                    let dw = created.as_weak();
                    let mw = mw_weak.clone();
                    let svc_create = svc.clone();
                    let tb_confirm = tb.clone();
                    let confirm_slot = Rc::clone(&confirm_slot);
                    let pending_spec = Rc::clone(&pending_spec);

                    created.on_create_clicked(move || {
                        let Some(w) = dw.upgrade() else {
                            return;
                        };
                        w.set_error_message(SharedString::new());

                        let inst_id = w.get_instance_id().trim().to_string();
                        let inst_name = w.get_instance_name().trim().to_string();
                        let shortcut_name = w.get_shortcut_name().trim().to_string();
                        if shortcut_name.is_empty() {
                            w.set_error_message(localization::message(
                                "Shortcut name cannot be empty.",
                            ));
                            return;
                        }

                        let destination = if w.get_save_to_mode() == 1 {
                            let dir_str = w.get_custom_dir_path().trim().to_string();
                            if dir_str.is_empty() {
                                w.set_error_message(localization::message(
                                    "Please choose a destination folder.",
                                ));
                                return;
                            }
                            ShortcutDestination::CustomDir(PathBuf::from(dir_str))
                        } else {
                            ShortcutDestination::Desktop
                        };

                        let account_id = if w.get_override_account() {
                            let id = w.get_selected_account_id().trim().to_string();
                            (!id.is_empty()).then_some(id)
                        } else {
                            None
                        };

                        let server_address = if w.get_join_server() {
                            let addr = w.get_server_address().trim().to_string();
                            if addr.is_empty() {
                                w.set_error_message(localization::message(
                                    "Please enter a server address.",
                                ));
                                return;
                            }
                            Some(addr)
                        } else {
                            None
                        };

                        let icon_key = svc_create.state.lock().ok().and_then(|g| {
                            g.instances
                                .iter()
                                .find(|i| i.id == inst_id)
                                .and_then(|i| i.icon_key.clone())
                        });
                        let icon_source_path =
                            resolve_instance_icon_disk_path(icon_key.as_deref(), &svc_create.paths);

                        let spec = ShortcutSpec {
                            shortcut_name,
                            instance_id: inst_id,
                            instance_name: inst_name,
                            destination,
                            account_id,
                            server_address,
                            icon_source_path,
                            icon_cache_dir: svc_create.paths.cache_dir.join("shortcut-icons"),
                        };

                        let target_path = match resolve_shortcut_target_path(
                            &spec.shortcut_name,
                            &spec.destination,
                        ) {
                            Ok(p) => p,
                            Err(err) => {
                                w.set_error_message(SharedString::from(err.to_string()));
                                return;
                            }
                        };

                        if target_path.exists() {
                            *pending_spec.borrow_mut() = Some(spec);
                            let confirm = {
                                let mut cslot = confirm_slot.borrow_mut();
                                if let Some(existing) = cslot.as_ref() {
                                    Rc::clone(existing)
                                } else {
                                    let Ok(cw) = ConfirmDialogWindow::new() else {
                                        return;
                                    };
                                    let cw = Rc::new(cw);
                                    tb_confirm.apply_cached_to_theme(&cw.global::<Theme>(), false);
                                    let cw_weak_cancel = cw.as_weak();
                                    let ps_cancel = Rc::clone(&pending_spec);
                                    cw.on_cancelled(move || {
                                        *ps_cancel.borrow_mut() = None;
                                        if let Some(c) = cw_weak_cancel.upgrade() {
                                            window_sizes::hide(c.window());
                                        }
                                    });

                                    let cw_weak_ok = cw.as_weak();
                                    let ps_ok = Rc::clone(&pending_spec);
                                    let dw_ok = dw.clone();
                                    let mw_ok = mw.clone();
                                    let rt_ok = svc_create.rt.clone();
                                    cw.on_confirmed(move || {
                                        if let Some(c) = cw_weak_ok.upgrade() {
                                            window_sizes::hide(c.window());
                                        }
                                        if let Some(spec) = ps_ok.borrow_mut().take() {
                                            execute_create_shortcut(
                                                spec,
                                                dw_ok.clone(),
                                                mw_ok.clone(),
                                                &rt_ok,
                                            );
                                        }
                                    });
                                    *cslot = Some(Rc::clone(&cw));
                                    cw
                                }
                            };
                            confirm.set_window_title(localization::message("Overwrite Shortcut?"));
                            confirm.set_message(SharedString::from(format!(
                                "A shortcut already exists at:\n{}\n\nDo you want to overwrite it?",
                                target_path.display()
                            )));
                            confirm.set_confirm_label(localization::message("Overwrite"));
                            window_positioning::show_centered_over(
                                confirm.window(),
                                w.window(),
                                420.0,
                                190.0,
                            );
                            return;
                        }

                        execute_create_shortcut(spec, dw.clone(), mw.clone(), &svc_create.rt);
                    });
                }

                *slot = Some(Rc::clone(&created));
                created
            }
        };

        let (icon_img, has_icon) =
            load_instance_icon_image(instance.icon_key.as_deref(), Some(&svc.paths.icons_dir()));
        win.set_instance_id(SharedString::from(&instance.id));
        win.set_instance_name(SharedString::from(&instance.name));
        win.set_instance_icon(icon_img);
        win.set_has_instance_icon(has_icon);
        win.set_shortcut_name(SharedString::from(&instance.name));
        win.set_save_to_mode(0);
        win.set_save_to_id(SharedString::from("desktop"));
        win.set_save_to_label(localization::message("Desktop"));
        win.set_custom_dir_path(SharedString::new());
        win.set_override_account(false);
        win.set_join_server(false);
        win.set_server_address(SharedString::new());
        win.set_error_message(SharedString::new());

        let account_opts: Vec<DropdownOption> = accounts_list
            .iter()
            .map(|a| DropdownOption {
                id: SharedString::from(&a.id),
                label: SharedString::from(&a.username),
                detail: SharedString::new(),
                enabled: true,
                icon: Image::default(),
                has_icon: false,
            })
            .collect();
        if let Some(first) = accounts_list
            .iter()
            .find(|a| a.is_default)
            .or_else(|| accounts_list.first())
        {
            win.set_selected_account_id(SharedString::from(&first.id));
            win.set_selected_account_label(SharedString::from(&first.username));
        } else {
            win.set_selected_account_id(SharedString::new());
            win.set_selected_account_label(localization::message("No account"));
        }
        win.set_account_options(ModelRc::new(VecModel::from(account_opts)));

        if let Some(mw) = mw_weak.upgrade() {
            window_positioning::show_centered_over(win.window(), mw.window(), 500.0, 450.0);
        } else {
            window_positioning::show_centered_on_screen(
                win.window(),
                "create-shortcut",
                500.0,
                450.0,
                None,
            );
        }
    });
}

fn execute_create_shortcut(
    spec: ShortcutSpec,
    dw: slint::Weak<CreateShortcutWindow>,
    mw: slint::Weak<MainWindow>,
    rt: &tokio::runtime::Handle,
) {
    rt.spawn_blocking(move || {
        let res = create_instance_shortcut(&spec);
        let _ = slint::invoke_from_event_loop(move || match res {
            Ok(created) => {
                if let Some(w) = dw.upgrade() {
                    window_sizes::hide(w.window());
                }
                if let Some(main) = mw.upgrade() {
                    apply_main_status(
                        &main,
                        format!("Shortcut created: {}", created.path.display()),
                    );
                }
            }
            Err(err) => {
                if let Some(w) = dw.upgrade() {
                    w.set_error_message(SharedString::from(err.to_string()));
                }
            }
        });
    });
}

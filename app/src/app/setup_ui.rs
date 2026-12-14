use super::*;

pub(super) fn sync_setup_window(win: &FirstRunSetupWindow, svc: &Services) {
    let step = win.get_current_step();
    let needs_appearance_models = step == 2;

    if step == 1 || win.get_language_options().row_count() == 0 {
        let language_options: Vec<SetupLanguageOption> = build_language_options()
            .into_iter()
            .map(|opt| SetupLanguageOption {
                id: opt.id,
                label: opt.label,
            })
            .collect();
        win.set_language_options(ModelRc::from(Rc::new(VecModel::from(language_options))));
    }

    if needs_appearance_models {
        ensure_all_themes_loaded(svc);
        if win.get_interface_font_options().row_count() == 0 {
            let font_options: Vec<InterfaceFontOption> = InterfaceFont::ALL
                .map(|font| InterfaceFontOption {
                    label: font.label().into(),
                    family: font.family().into(),
                    weight: font.weight(),
                })
                .to_vec();
            win.set_interface_font_options(ModelRc::from(Rc::new(VecModel::from(font_options))));
        }
    }

    let packs = if needs_appearance_models || step == 5 {
        Some(discover_icon_packs(&svc.paths.icon_packs_dir()))
    } else {
        None
    };

    if let Ok(guard) = svc.state.lock() {
        let cfg = &guard.config;
        let lang_id = cfg.language.as_str();
        win.set_selected_language(SharedString::from(lang_id));
        win.set_selected_language_label(SharedString::from(language_display_label(lang_id)));

        let active_theme_id = cfg.appearance.theme_id.as_str();
        let theme_name = guard
            .themes
            .iter()
            .find(|t| t.id == active_theme_id)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| active_theme_id.to_string());
        if needs_appearance_models {
            let theme_items: Vec<ThemeItem> = guard
                .themes
                .iter()
                .map(|t| ThemeItem {
                    id: SharedString::from(&t.id),
                    name: SharedString::from(&t.name),
                    author: SharedString::from(&t.author),
                    version: SharedString::from(&t.version),
                    description: SharedString::from(&t.description),
                    is_builtin: t.is_builtin,
                    is_active: t.id == active_theme_id,
                    swatch_bg: to_slint_color(t.bg_primary),
                    swatch_surface: to_slint_color(t.bg_secondary),
                    swatch_border: to_slint_color(t.border),
                    swatch_accent: to_slint_color(t.accent),
                    swatch_text: to_slint_color(t.text_primary),
                    swatch_text_sec: to_slint_color(t.text_secondary),
                })
                .collect();
            win.set_themes(ModelRc::from(Rc::new(VecModel::from(theme_items))));
        }
        win.set_selected_theme_id(SharedString::from(active_theme_id));
        win.set_selected_theme_name(SharedString::from(theme_name));

        let active_pack_id = cfg.appearance.icon_pack_id.as_str();
        if let Some(packs) = packs {
            let pack_name = packs
                .iter()
                .find(|p| p.id == active_pack_id)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| active_pack_id.to_string());
            win.set_selected_icon_pack_name(SharedString::from(pack_name));
            if needs_appearance_models {
                let pack_items: Vec<IconPackItem> = packs
                    .into_iter()
                    .map(|p| IconPackItem {
                        is_active: p.id == active_pack_id,
                        id: SharedString::from(p.id),
                        name: SharedString::from(p.name),
                        author: SharedString::from(p.author),
                    })
                    .collect();
                win.set_icon_packs(ModelRc::from(Rc::new(VecModel::from(pack_items))));
                win.set_icon_pack_preview_images(icon_pack_ui::build_preview_images(
                    active_pack_id,
                    &svc.paths.icon_packs_dir(),
                ));
            }
        }
        win.set_active_icon_pack_id(SharedString::from(active_pack_id));

        win.set_selected_interface_font(cfg.appearance.interface_font as i32);
        win.set_selected_font_name(SharedString::from(cfg.appearance.interface_font.label()));

        let manual_path = cfg.java.manual_path.as_deref().unwrap_or("");
        let java_mode = if cfg.java.auto_select {
            0
        } else if !manual_path.is_empty() {
            1
        } else {
            2
        };
        win.set_java_mode(java_mode);
        win.set_selected_java_path(SharedString::from(manual_path));

        let java_items: Vec<JavaRuntimeItem> = guard
            .java_runtimes
            .iter()
            .map(|rt| JavaRuntimeItem {
                recommended: false,
                path: SharedString::from(rt.path.to_string_lossy().as_ref()),
                label: SharedString::from(rt.display_label()),
                major: rt.major_version as i32,
                provider_key: SharedString::from(detect_java_provider_key(rt)),
            })
            .collect();
        win.set_java_runtimes(ModelRc::from(Rc::new(VecModel::from(java_items))));

        let java_summary = if cfg.java.auto_select {
            localization::message("Automatic (Recommended)")
        } else if let Some(rt) = guard
            .java_runtimes
            .iter()
            .find(|rt| rt.path.to_string_lossy() == manual_path)
        {
            SharedString::from(rt.display_label())
        } else if !manual_path.is_empty() {
            SharedString::from(manual_path)
        } else {
            localization::message("Configure later")
        };
        win.set_summary_java_label(java_summary);

        sync_setup_accounts(win, &guard);
    }
}

pub(super) fn sync_setup_accounts(win: &FirstRunSetupWindow, state: &AppState) {
    win.set_accounts(account_items(state));
    let account_summary = state
        .accounts
        .iter()
        .find(|account| account.is_default)
        .or_else(|| state.accounts.first())
        .map(|account| {
            SharedString::from(format!("{} ({})", account.username, account.kind.label()))
        })
        .unwrap_or_else(|| localization::message("Configure later"));
    win.set_summary_account_label(account_summary);
}

fn persist_config_change(
    setup_weak: Weak<FirstRunSetupWindow>,
    svc: Services,
    mutate: impl FnOnce(&mut LauncherConfig) + Send + 'static,
) {
    let cfg_opt = svc.state.lock().ok().map(|mut guard| {
        mutate(&mut guard.config);
        guard.config.clone()
    });
    let Some(cfg) = cfg_opt else {
        return;
    };
    let rt = svc.rt.clone();
    rt.spawn(async move {
        if let Err(err) = save_config(&svc.paths, &cfg).await {
            let msg = format!("Failed to save settings: {err}");
            let _ = setup_weak.upgrade_in_event_loop(move |win| {
                win.set_error_message(localization::message(&msg));
            });
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn wire_setup_callbacks(
    slot: &DialogSlot<FirstRunSetupWindow>,
    main_window: &MainWindow,
    setup_window: &FirstRunSetupWindow,
    settings_window: &SettingsWindow,
    install_java_window: &Rc<InstallJavaWindow>,
    offline_window: &Rc<AddOfflineAccountWindow>,
    theme_broadcaster: &ThemeBroadcaster,
    svc: &Services,
    pre_wizard_config: Rc<std::cell::RefCell<Option<LauncherConfig>>>,
) {
    let owner = Rc::downgrade(slot);
    let weak = setup_window.as_weak();
    setup_window.on_dispose_wizard(move || {
        if let (Some(window), Some(slot)) = (weak.upgrade(), owner.upgrade()) {
            close_dialog(&window, &slot, "setup_component_destroyed");
        }
    });
    // Fechar a janela durante o primeiro uso encerra o app mantendo o progresso salvo para retomar depois.
    // Ao cancelar um "Run Setup Again" (quando setup.completed já era true), restaura a configuração
    // anterior ao assistente para garantir que cancelar não altere preferências existentes.
    {
        let main_weak = main_window.as_weak();
        let setup_weak = setup_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        let pre_cfg = Rc::clone(&pre_wizard_config);
        setup_window.window().on_close_requested(move || {
            let snapshot = pre_cfg.borrow_mut().take();
            if let Some(prev_cfg) = snapshot {
                let prev_theme = svc.state.lock().ok().and_then(|mut g| {
                    g.config = prev_cfg.clone();
                    g.themes
                        .iter()
                        .find(|t| t.id == prev_cfg.appearance.theme_id)
                        .cloned()
                });
                apply_interface_language(&prev_cfg.language);
                if let Some(th) = prev_theme {
                    broadcaster.apply(&th);
                }
                broadcaster.apply_icon_pack(&prev_cfg.appearance.icon_pack_id);
                broadcaster.apply_font(prev_cfg.appearance.interface_font);
                let paths = svc.paths.clone();
                svc.rt.clone().spawn(async move {
                    let _ = save_config(&paths, &prev_cfg).await;
                });
                if let Some(sw) = sw_weak.upgrade() {
                    populate_settings_window(&sw, &svc.state);
                }
                if let Some(w) = setup_weak.upgrade() {
                    w.invoke_dispose_wizard();
                }
                if let Some(main) = main_weak.upgrade() {
                    refresh_main_ui(&main, &svc.state, None);
                }
                return slint::CloseRequestResponse::HideWindow;
            }
            let completed = svc
                .state
                .lock()
                .map(|g| g.config.setup.completed)
                .unwrap_or(true);
            if completed {
                if let Some(w) = setup_weak.upgrade() {
                    w.invoke_dispose_wizard();
                }
                if let Some(main) = main_weak.upgrade() {
                    window_positioning::show_centered_on_screen(
                        main.window(),
                        "main",
                        1060.0,
                        660.0,
                        None,
                    );
                }
                slint::CloseRequestResponse::HideWindow
            } else {
                let _ = slint::quit_event_loop();
                slint::CloseRequestResponse::HideWindow
            }
        });
    }

    // Persiste a etapa atual para retomada em caso de interrupção
    {
        let setup_weak = setup_window.as_weak();
        let svc = svc.clone();
        setup_window.on_step_changed(move |step| {
            let clamped = step.clamp(0, 5) as u8;
            if let Some(win) = setup_weak.upgrade() {
                win.set_error_message(SharedString::new());
                if clamped >= 2 {
                    sync_setup_window(&win, &svc);
                }
            }
            persist_config_change(setup_weak.clone(), svc.clone(), move |cfg| {
                cfg.setup.last_step = clamped;
            });
        });
    }

    // Etapa 1: Language
    {
        let setup_weak = setup_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let main_weak = main_window.as_weak();
        let svc = svc.clone();
        setup_window.on_language_selected(move |lang_id| {
            let lid = lang_id.to_string();
            apply_interface_language(&lid);
            persist_config_change(setup_weak.clone(), svc.clone(), {
                let lid = lid.clone();
                move |cfg| {
                    cfg.language = lid;
                }
            });
            if let Some(win) = setup_weak.upgrade() {
                sync_setup_window(&win, &svc);
            }
            if let Some(sw) = sw_weak.upgrade() {
                populate_settings_window(&sw, &svc.state);
            }
            if let Some(main) = main_weak.upgrade() {
                refresh_main_ui(&main, &svc.state, None);
            }
        });
    }

    // Etapa 2: Appearance — Themes
    {
        let setup_weak = setup_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        setup_window.on_theme_selected(move |theme_id| {
            let tid = theme_id.to_string();
            let theme_opt = svc
                .state
                .lock()
                .ok()
                .and_then(|g| g.themes.iter().find(|t| t.id == tid).cloned());
            if let Some(theme) = theme_opt {
                broadcaster.apply(&theme);
                persist_config_change(setup_weak.clone(), svc.clone(), move |cfg| {
                    cfg.appearance.theme_id = theme.id;
                });
                if let Some(win) = setup_weak.upgrade() {
                    sync_setup_window(&win, &svc);
                }
                if let Some(sw) = sw_weak.upgrade() {
                    populate_themes_list(&sw, &svc.state);
                }
            }
        });
    }

    // Etapa 2: Appearance — Icon Packs
    {
        let setup_weak = setup_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        setup_window.on_icon_pack_selected(move |pack_id| {
            let pid = pack_id.to_string();
            broadcaster.apply_icon_pack(&pid);
            persist_config_change(setup_weak.clone(), svc.clone(), move |cfg| {
                cfg.appearance.icon_pack_id = pid;
            });
            if let Some(win) = setup_weak.upgrade() {
                sync_setup_window(&win, &svc);
            }
            if let Some(sw) = sw_weak.upgrade() {
                sync_settings_icon_packs_ui(&sw, &svc);
            }
        });
    }
    {
        let setup_weak = setup_window.as_weak();
        let svc = svc.clone();
        setup_window.on_icon_pack_preview_requested(move |pack_id| {
            if let Some(win) = setup_weak.upgrade() {
                win.set_icon_pack_preview_images(icon_pack_ui::build_preview_images(
                    pack_id.as_str(),
                    &svc.paths.icon_packs_dir(),
                ));
            }
        });
    }

    // Etapa 2: Appearance — Fonts
    {
        let setup_weak = setup_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let broadcaster = theme_broadcaster.clone();
        let svc = svc.clone();
        setup_window.on_interface_font_selected(move |index| {
            let Some(&font) = InterfaceFont::ALL.get(index as usize) else {
                return;
            };
            broadcaster.apply_font(font);
            persist_config_change(setup_weak.clone(), svc.clone(), move |cfg| {
                cfg.appearance.interface_font = font;
            });
            if let Some(win) = setup_weak.upgrade() {
                sync_setup_window(&win, &svc);
            }
            if let Some(sw) = sw_weak.upgrade() {
                sw.set_selected_interface_font(index);
            }
        });
    }

    // Etapa 3: Java
    {
        let setup_weak = setup_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        setup_window.on_java_mode_selected(move |mode| {
            let first_detected = svc.state.lock().ok().and_then(|g| {
                g.java_runtimes
                    .first()
                    .map(|r| r.path.to_string_lossy().into_owned())
            });
            persist_config_change(setup_weak.clone(), svc.clone(), move |cfg| match mode {
                0 => {
                    cfg.java.auto_select = true;
                    cfg.java.auto_download = true;
                    cfg.java.manual_path = None;
                }
                1 => {
                    cfg.java.auto_select = false;
                    if cfg.java.manual_path.as_deref().unwrap_or("").is_empty() {
                        cfg.java.manual_path = first_detected;
                    }
                }
                _ => {
                    cfg.java.auto_select = false;
                    cfg.java.auto_download = false;
                    cfg.java.manual_path = None;
                }
            });
            if let Some(win) = setup_weak.upgrade() {
                sync_setup_window(&win, &svc);
            }
            if let Some(sw) = sw_weak.upgrade() {
                populate_settings_window(&sw, &svc.state);
            }
        });
    }
    {
        let setup_weak = setup_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        setup_window.on_java_runtime_selected(move |path| {
            let path_str = path.to_string();
            persist_config_change(setup_weak.clone(), svc.clone(), move |cfg| {
                cfg.java.auto_select = false;
                cfg.java.manual_path = Some(path_str);
            });
            if let Some(win) = setup_weak.upgrade() {
                sync_setup_window(&win, &svc);
            }
            if let Some(sw) = sw_weak.upgrade() {
                populate_settings_window(&sw, &svc.state);
            }
        });
    }
    {
        let setup_weak = setup_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        setup_window.on_detect_java_clicked(move || {
            let setup_weak = setup_weak.clone();
            let sw_weak = sw_weak.clone();
            let svc = svc.clone();
            if let Some(win) = setup_weak.upgrade() {
                win.set_java_busy(true);
                win.set_java_status_message(localization::message(
                    "Scanning Java installations...",
                ));
            }
            svc.rt.clone().spawn(async move {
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
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = setup_weak.upgrade() {
                        win.set_java_busy(false);
                        sync_setup_window(&win, &svc);
                        win.set_java_status_message(localization::template(
                            "Detected {0} Java runtime(s).",
                            &[&count],
                        ));
                    }
                    if let Some(sw) = sw_weak.upgrade() {
                        populate_java_list(&sw, &svc.state);
                    }
                });
            });
        });
    }
    {
        let ij_win = Rc::clone(install_java_window);
        let setup_weak = setup_window.as_weak();
        let svc = svc.clone();
        setup_window.on_open_install_java_clicked(move || {
            if let Some(setup) = setup_weak.upgrade() {
                open_java_catalog(&ij_win, setup.window(), &svc, None);
            }
        });
    }

    // Etapa 4: Account (reutiliza fluxos Microsoft e Offline já existentes)
    {
        let sw_weak = settings_window.as_weak();
        let setup_weak = setup_window.as_weak();
        let svc = svc.clone();
        setup_window.on_add_microsoft_account_clicked(move || {
            if !svc.account_manager.is_token_store_persistent() {
                if let Some(win) = setup_weak.upgrade() {
                    win.set_error_message(localization::message(
                        "Microsoft accounts require a supported system credential vault.",
                    ));
                }
                return;
            }
            if let Some(sw) = sw_weak.upgrade() {
                sw.invoke_add_microsoft_account_clicked();
            }
        });
    }
    {
        let ow = Rc::clone(offline_window);
        let setup_weak = setup_window.as_weak();
        setup_window.on_add_offline_account_clicked(move || {
            ow.set_username(SharedString::new());
            ow.set_error_message(SharedString::new());
            match setup_weak.upgrade() {
                Some(setup) => {
                    window_positioning::show_modal_over(ow.window(), setup.window(), 400.0, 226.0);
                }
                _ => {
                    let _ = ow.show();
                }
            }
            ow.invoke_focus_username();
        });
    }

    // Skip nas etapas opcionais (Java / Account)
    {
        let setup_weak = setup_window.as_weak();
        let svc = svc.clone();
        setup_window.on_skip_clicked(move || {
            let Some(win) = setup_weak.upgrade() else {
                return;
            };
            let current = win.get_current_step();
            let next = (current + 1).min(5);
            win.set_current_step(next);
            win.set_error_message(SharedString::new());
            // Skip na etapa 3 mantém a estratégia selecionada ou limpa se for configurar depois;
            // por padrão o skip só avança para a próxima etapa preservando o que o usuário escolheu.
            persist_config_change(setup_weak.clone(), svc.clone(), move |cfg| {
                cfg.setup.last_step = next as u8;
            });
            sync_setup_window(&win, &svc);
        });
    }

    // Etapa 5: Finish — marca o assistente como concluído e abre a janela principal
    {
        let main_weak = main_window.as_weak();
        let setup_weak = setup_window.as_weak();
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        let pre_cfg = Rc::clone(&pre_wizard_config);
        setup_window.on_finish_clicked(move || {
            // Confirmado pelo usuário: descarta o snapshot de cancelamento e mantém as alterações.
            pre_cfg.borrow_mut().take();
            let cfg_opt = svc.state.lock().ok().map(|mut guard| {
                guard.config.setup.completed = true;
                guard.config.setup.last_step = 5;
                guard.config.clone()
            });
            let Some(cfg) = cfg_opt else {
                return;
            };
            let setup_weak = setup_weak.clone();
            let main_weak = main_weak.clone();
            let sw_weak = sw_weak.clone();
            let svc = svc.clone();
            svc.rt.clone().spawn(async move {
                match save_config(&svc.paths, &cfg).await {
                    Ok(()) => {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(setup) = setup_weak.upgrade() {
                                setup.invoke_dispose_wizard();
                            }
                            if let Some(sw) = sw_weak.upgrade() {
                                populate_settings_window(&sw, &svc.state);
                            }
                            if let Some(main) = main_weak.upgrade() {
                                refresh_main_ui(&main, &svc.state, None);
                                apply_main_status(&main, "Ready");
                                window_positioning::show_centered_on_screen(
                                    main.window(),
                                    "main",
                                    1060.0,
                                    660.0,
                                    None,
                                );
                            }
                        });
                    }
                    Err(err) => {
                        let msg = format!("Failed to save settings: {err}");
                        let _ = setup_weak.upgrade_in_event_loop(move |win| {
                            win.set_error_message(localization::message(&msg));
                        });
                    }
                }
            });
        });
    }

    // (Run Setup Again é registrado separadamente via `wire_run_setup_again` para funcionar
    // mesmo quando o assistente de primeiro uso não foi criado na inicialização.)
}

/// Registra sempre o botão `Settings -> General -> Run Setup Again`, instanciando
/// `FirstRunSetupWindow` sob demanda quando necessário e preservando configurações em caso de cancelamento.
#[allow(clippy::too_many_arguments)]
pub(super) fn wire_run_setup_again(
    main_window: &MainWindow,
    setup_slot: DialogSlot<FirstRunSetupWindow>,
    settings_window: &Rc<SettingsWindow>,
    install_java_window: &Rc<InstallJavaWindow>,
    offline_window: &Rc<AddOfflineAccountWindow>,
    theme_broadcaster: &ThemeBroadcaster,
    svc: &Services,
    pre_wizard_config: Rc<std::cell::RefCell<Option<LauncherConfig>>>,
) {
    let main_weak = main_window.as_weak();
    let sw_ref = settings_window.as_weak();
    let ij_ref = Rc::clone(install_java_window);
    let aoa_ref = Rc::clone(offline_window);
    let tb = theme_broadcaster.clone();
    let svc = svc.clone();

    settings_window.on_run_setup_again_clicked(move || {
        let Some(sw_ref) = sw_ref.upgrade() else {
            return;
        };
        window_sizes::hide(sw_ref.window());

        // Salva snapshot da configuração atual para restaurar caso o usuário cancele/feche o assistente.
        if let Ok(guard) = svc.state.lock() {
            *pre_wizard_config.borrow_mut() = Some(guard.config.clone());
        }

        let win = {
            let mut slot = setup_slot.borrow_mut();
            if let Some(existing) = slot.as_ref() {
                existing.0.clone_strong()
            } else {
                let created =
                    FirstRunSetupWindow::new().expect("Failed to create FirstRunSetupWindow");
                window_sizes::remember(created.window(), "first-run");
                SETUP_WIN.with(|c| *c.borrow_mut() = Some(created.as_weak()));
                tb.set_setup(created.as_weak());
                tb.apply_cached_to_theme(&created.global::<Theme>(), true);
                if let Some(main_win) = main_weak.upgrade() {
                    wire_setup_callbacks(
                        &setup_slot,
                        &main_win,
                        &created,
                        &sw_ref,
                        &ij_ref,
                        &aoa_ref,
                        &tb,
                        &svc,
                        Rc::clone(&pre_wizard_config),
                    );
                }
                *slot = Some(DialogSession(created.clone_strong()));
                created
            }
        };

        win.set_current_step(0);
        win.set_appearance_subtab(0);
        win.set_error_message(SharedString::new());
        win.set_java_status_message(SharedString::new());
        win.set_account_status_message(SharedString::new());
        sync_setup_window(&win, &svc);
        window_positioning::show_centered_on_screen(win.window(), "setup", 580.0, 680.0, None);
    });
}

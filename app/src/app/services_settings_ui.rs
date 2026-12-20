use super::{Services, SettingsWindow, localization};
use crab_launcher::core::download_servers::{self, DownloadServerKind};
use crab_launcher::core::service_credentials::{self, ServiceCredentialsSnapshot, ServiceKind};
use crab_launcher::services::storage::save_config;
use slint::ComponentHandle;

const ALLOWED_SERVICE_URLS: &[&str] = &[
    "https://console.curseforge.com/",
    "https://modrinth.com/settings/pats",
    "https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade",
    "https://mosaicary.com/",
    "https://mosaicary.com/skins",
];

fn apply_snapshot(win: &SettingsWindow, snap: &ServiceCredentialsSnapshot) {
    win.set_service_curseforge_key(
        snap.curseforge_api_key
            .as_deref()
            .unwrap_or_default()
            .into(),
    );
    win.set_service_curseforge_custom(snap.curseforge_api_key.is_some());

    win.set_service_modrinth_token(
        snap.modrinth_api_token
            .as_deref()
            .unwrap_or_default()
            .into(),
    );
    win.set_service_modrinth_custom(snap.modrinth_api_token.is_some());

    win.set_service_microsoft_client_id(
        snap.microsoft_client_id
            .as_deref()
            .unwrap_or_default()
            .into(),
    );
    win.set_service_microsoft_custom(snap.microsoft_client_id.is_some());
}

fn apply_download_servers(win: &SettingsWindow, svc: &Services) {
    let (meta, assets) = svc
        .state
        .lock()
        .ok()
        .map(|g| {
            (
                g.config.downloads.metadata_server_url.clone(),
                g.config.downloads.assets_server_url.clone(),
            )
        })
        .unwrap_or((None, None));
    win.set_service_metadata_server_url(meta.as_deref().unwrap_or_default().into());
    win.set_service_metadata_server_custom(meta.is_some());
    win.set_service_assets_server_url(assets.as_deref().unwrap_or_default().into());
    win.set_service_assets_server_custom(assets.is_some());
}

pub(super) fn wire(settings_window: &SettingsWindow, svc: &Services) {
    settings_window.set_service_keyring_available(service_credentials::is_keyring_supported());
    apply_download_servers(settings_window, svc);

    // Carrega credenciais do keyring em background ao abrir a aba Services.
    {
        let sw = settings_window.as_weak();
        let svc_open = svc.clone();
        let rt = svc.rt.clone();
        settings_window.on_services_tab_opened(move || {
            if let Some(win) = sw.upgrade() {
                apply_download_servers(&win, &svc_open);
            }
            let sw = sw.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(service_credentials::load_snapshot).await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = sw.upgrade() {
                        match res {
                            Ok(Ok(snap)) => {
                                apply_snapshot(&win, &snap);
                            }
                            Ok(Err(err)) => {
                                win.set_service_status_message(localization::message(
                                    &err.to_string(),
                                ));
                                win.set_service_status_is_error(true);
                            }
                            Err(_) => {}
                        }
                    }
                });
            });
        });
    }

    // Salva credencial personalizada no keyring do sistema (ou restaura o padrão se vazio).
    {
        let sw = settings_window.as_weak();
        let rt = svc.rt.clone();
        settings_window.on_save_service_credential(move |service_id, raw_value| {
            let Some(kind) = ServiceKind::from_id(service_id.as_str()) else {
                return;
            };
            let value = raw_value.to_string();
            let sw = sw.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let is_custom = service_credentials::save(kind, &value)?;
                    let snap = service_credentials::load_snapshot()?;
                    Ok::<_, crab_launcher::error::LauncherError>((is_custom, snap))
                })
                .await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = sw.upgrade() {
                        match res {
                            Ok(Ok((is_custom, snap))) => {
                                apply_snapshot(&win, &snap);
                                let msg = if is_custom {
                                    localization::template(
                                        "{0} custom credential saved securely.",
                                        &[&kind.display_name()],
                                    )
                                } else {
                                    localization::template(
                                        "{0} restored to launcher default.",
                                        &[&kind.display_name()],
                                    )
                                };
                                win.set_service_status_message(msg);
                                win.set_service_status_is_error(false);
                            }
                            Ok(Err(err)) => {
                                win.set_service_status_message(localization::message(
                                    &err.to_string(),
                                ));
                                win.set_service_status_is_error(true);
                            }
                            Err(_) => {}
                        }
                    }
                });
            });
        });
    }

    // Restaura a configuração padrão do launcher para o serviço selecionado.
    {
        let sw = settings_window.as_weak();
        let rt = svc.rt.clone();
        settings_window.on_reset_service_credential(move |service_id| {
            let Some(kind) = ServiceKind::from_id(service_id.as_str()) else {
                return;
            };
            let sw = sw.clone();
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    service_credentials::reset(kind)?;
                    service_credentials::load_snapshot()
                })
                .await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = sw.upgrade() {
                        match res {
                            Ok(Ok(snap)) => {
                                apply_snapshot(&win, &snap);
                                win.set_service_status_message(localization::template(
                                    "{0} restored to launcher default.",
                                    &[&kind.display_name()],
                                ));
                                win.set_service_status_is_error(false);
                            }
                            Ok(Err(err)) => {
                                win.set_service_status_message(localization::message(
                                    &err.to_string(),
                                ));
                                win.set_service_status_is_error(true);
                            }
                            Err(_) => {}
                        }
                    }
                });
            });
        });
    }

    // Salva URL personalizada de servidor de download (com validação e persistência imediata).
    {
        let sw = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_save_download_server(move |server_id, raw_url| {
            let Some(kind) = DownloadServerKind::from_id(server_id.as_str()) else {
                return;
            };
            let Some(win) = sw.upgrade() else { return };
            let validated = match download_servers::validate_base_url(raw_url.as_str()) {
                Ok(v) => v,
                Err(err) => {
                    win.set_service_status_message(localization::message(&err.to_string()));
                    win.set_service_status_is_error(true);
                    return;
                }
            };
            let is_custom = validated.is_some();
            let cfg_to_save = svc.state.lock().ok().map(|mut g| {
                match kind {
                    DownloadServerKind::Metadata => {
                        g.config.downloads.metadata_server_url = validated.clone();
                    }
                    DownloadServerKind::Assets => {
                        g.config.downloads.assets_server_url = validated.clone();
                    }
                }
                download_servers::apply_from_config(
                    g.config.downloads.metadata_server_url.as_deref(),
                    g.config.downloads.assets_server_url.as_deref(),
                );
                g.config.clone()
            });
            apply_download_servers(&win, &svc);
            let msg = if is_custom {
                localization::template("{0} URL saved.", &[&kind.display_name()])
            } else {
                localization::template("{0} restored to default URL.", &[&kind.display_name()])
            };
            win.set_service_status_message(msg);
            win.set_service_status_is_error(false);
            if let Some(cfg) = cfg_to_save {
                let paths = svc.paths.clone();
                svc.rt.spawn(async move {
                    let _ = save_config(&paths, &cfg).await;
                });
            }
        });
    }

    // Restaura a URL padrão do servidor de download selecionado.
    {
        let sw = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_reset_download_server(move |server_id| {
            let Some(kind) = DownloadServerKind::from_id(server_id.as_str()) else {
                return;
            };
            let Some(win) = sw.upgrade() else { return };
            let cfg_to_save = svc.state.lock().ok().map(|mut g| {
                match kind {
                    DownloadServerKind::Metadata => {
                        g.config.downloads.metadata_server_url = None;
                    }
                    DownloadServerKind::Assets => {
                        g.config.downloads.assets_server_url = None;
                    }
                }
                download_servers::apply_from_config(
                    g.config.downloads.metadata_server_url.as_deref(),
                    g.config.downloads.assets_server_url.as_deref(),
                );
                g.config.clone()
            });
            apply_download_servers(&win, &svc);
            win.set_service_status_message(localization::template(
                "{0} restored to default URL.",
                &[&kind.display_name()],
            ));
            win.set_service_status_is_error(false);
            if let Some(cfg) = cfg_to_save {
                let paths = svc.paths.clone();
                svc.rt.spawn(async move {
                    let _ = save_config(&paths, &cfg).await;
                });
            }
        });
    }

    // Abre apenas URLs oficiais permitidas dos provedores de serviço.
    {
        let sw = settings_window.as_weak();
        let rt = svc.rt.clone();
        settings_window.on_open_service_url(move |url| {
            let url_str = url.to_string();
            if !ALLOWED_SERVICE_URLS.contains(&url_str.as_str()) {
                return;
            }
            let sw = sw.clone();
            rt.spawn_blocking(move || {
                if let Err(err) = open::that(&url_str) {
                    tracing::warn!("Could not open service documentation URL: {err}");
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = sw.upgrade() {
                            win.set_service_status_message(localization::message(
                                "Could not open the external link.",
                            ));
                            win.set_service_status_is_error(true);
                        }
                    });
                }
            });
        });
    }
}

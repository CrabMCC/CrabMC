use super::*;
use crab_launcher::core::config::{ProxyMode, ProxySettings, ProxyType};
use crab_launcher::core::proxy_credentials::{get_proxy_password, set_proxy_password};
use crab_launcher::services::http::{test_proxy_connection, update_active_proxy};

fn proxy_connection_type_id(settings: &ProxySettings) -> &'static str {
    match settings.mode {
        ProxyMode::System => "system",
        ProxyMode::None => "none",
        ProxyMode::Manual => match settings.proxy_type {
            ProxyType::Http => "http",
            ProxyType::Https => "https",
            ProxyType::Socks5 => "socks5",
        },
    }
}

fn apply_connection_type_id(settings: &mut ProxySettings, id: &str) {
    match id {
        "none" => settings.mode = ProxyMode::None,
        "http" => {
            settings.mode = ProxyMode::Manual;
            settings.proxy_type = ProxyType::Http;
        }
        "https" => {
            settings.mode = ProxyMode::Manual;
            settings.proxy_type = ProxyType::Https;
        }
        "socks5" => {
            settings.mode = ProxyMode::Manual;
            settings.proxy_type = ProxyType::Socks5;
        }
        _ => settings.mode = ProxyMode::System,
    }
}

pub(super) fn populate_proxy_ui(sw: &SettingsWindow, settings: &ProxySettings) {
    let pw = get_proxy_password().unwrap_or_default();
    sw.set_proxy_connection_type(SharedString::from(proxy_connection_type_id(settings)));
    sw.set_proxy_host(SharedString::from(&settings.host));
    sw.set_proxy_port(SharedString::from(settings.port.to_string()));
    sw.set_proxy_use_auth(settings.use_auth);
    sw.set_proxy_username(SharedString::from(
        settings.username.as_deref().unwrap_or(""),
    ));
    sw.set_proxy_password(SharedString::from(&pw));
}

fn read_proxy_from_ui(sw: &SettingsWindow) -> (ProxySettings, Option<String>) {
    let mut settings = ProxySettings::default();
    apply_connection_type_id(&mut settings, sw.get_proxy_connection_type().as_str());
    settings.host = sw.get_proxy_host().trim().to_string();
    settings.port = sw.get_proxy_port().trim().parse::<u16>().unwrap_or(8080);
    settings.use_auth = sw.get_proxy_use_auth();
    let user = sw.get_proxy_username().trim().to_string();
    settings.username = if user.is_empty() { None } else { Some(user) };
    let pw_raw = sw.get_proxy_password().to_string();
    let pw = if pw_raw.is_empty() {
        None
    } else {
        Some(pw_raw)
    };
    (settings, pw)
}

pub(super) fn wire_proxy_settings_callbacks(settings_window: &SettingsWindow, svc: &Services) {
    // Tab opened -> hydrate fields from config + keyring
    {
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_proxy_tab_opened(move || {
            if let (Some(sw), Ok(g)) = (sw_weak.upgrade(), svc.state.lock()) {
                populate_proxy_ui(&sw, &g.config.proxy);
            }
        });
    }

    // Any proxy field changed -> Click & Apply (persist config + keyring + update active dynamic proxy immediately)
    {
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_proxy_settings_changed(move || {
            let Some(sw) = sw_weak.upgrade() else {
                return;
            };
            let (proxy_cfg, pw) = read_proxy_from_ui(&sw);
            update_active_proxy(&proxy_cfg, pw.clone());

            let cfg_opt = svc.state.lock().ok().map(|mut g| {
                g.config.proxy = proxy_cfg;
                g.config.clone()
            });
            let paths = svc.paths.clone();
            let sw_err = sw_weak.clone();
            svc.rt.spawn(async move {
                let pw_res = tokio::task::spawn_blocking(move || set_proxy_password(pw.as_deref()))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                if let Some(cfg) = cfg_opt {
                    let _ = save_config(&paths, &cfg).await;
                }
                if let Err(err) = pw_res {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = sw_err.upgrade() {
                            win.set_error_message(SharedString::from(err));
                        }
                    });
                }
            });
        });
    }

    // Test Connection button
    {
        let sw_weak = settings_window.as_weak();
        let svc = svc.clone();
        settings_window.on_proxy_test_connection_clicked(move || {
            let Some(sw) = sw_weak.upgrade() else {
                return;
            };
            if sw.get_proxy_testing() {
                return;
            }
            let (proxy_cfg, pw) = read_proxy_from_ui(&sw);
            sw.set_proxy_testing(true);
            sw.set_proxy_test_message(localization::message("Testing proxy connection..."));
            sw.set_proxy_test_is_error(false);

            let sw_async = sw_weak.clone();
            svc.rt.spawn(async move {
                let res = test_proxy_connection(&proxy_cfg, pw.as_deref()).await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = sw_async.upgrade() {
                        win.set_proxy_testing(false);
                        match res {
                            Ok(msg) => {
                                win.set_proxy_test_is_error(false);
                                win.set_proxy_test_message(SharedString::from(&msg));
                                win.set_error_message(SharedString::new());
                                win.set_status_message(SharedString::from(msg));
                            }
                            Err(err) => {
                                win.set_proxy_test_is_error(true);
                                win.set_proxy_test_message(SharedString::from(&err));
                                win.set_status_message(SharedString::new());
                                win.set_error_message(SharedString::from(err));
                            }
                        }
                    }
                });
            });
        });
    }
}

use slint::{CloseRequestResponse, ComponentHandle};

#[cfg(windows)]
use slint::winit_030::{
    winit::{
        platform::windows::{CornerPreference, WindowExtWindows},
        window::Window,
    },
    WinitWindowAccessor,
};

use super::MainWindow;

pub(super) const CUSTOM_TITLEBAR_SUPPORTED: bool =
    cfg!(any(target_os = "windows", target_os = "linux"));

/// On Windows, switching a live OpenGL/FemtoVG HWND between undecorated (`WS_POPUP` +
/// DWM extended shadow frame) and native (`WS_CAPTION`) desyncs Win32 non-client/client
/// metrics and can display both title bars simultaneously. Persist the preference and
/// apply it cleanly on next startup instead.
pub(super) const DECORATION_TOGGLE_REQUIRES_RESTART: bool = cfg!(target_os = "windows");

/// Applies the decoration preference to `MainWindow`.
/// Returns `true` if a launcher restart is required for the visual change to take effect.
pub(super) fn set_native_decorations(window: &MainWindow, use_native: bool) -> bool {
    let custom = CUSTOM_TITLEBAR_SUPPORTED && !use_native;
    if DECORATION_TOGGLE_REQUIRES_RESTART {
        return window.get_custom_titlebar() != custom;
    }

    window.set_custom_titlebar(custom);

    #[cfg(windows)]
    let _ = window.window().with_winit_window(|native| {
        native.set_undecorated_shadow(custom);
        apply_corner_preference(native, custom);
    });

    false
}

#[cfg(windows)]
fn apply_corner_preference(window: &Window, custom: bool) {
    // O DWM mantém cantos retos quando a janela está maximizada ou encaixada.
    window.set_corner_preference(if custom {
        CornerPreference::Round
    } else {
        CornerPreference::Default
    });
}

pub(super) fn configure(window: &MainWindow, use_native: bool) {
    let custom = CUSTOM_TITLEBAR_SUPPORTED && !use_native;
    window.set_custom_titlebar(custom);

    window.window().on_close_requested(|| {
        if let Err(error) = slint::quit_event_loop() {
            tracing::warn!(%error, "Could not close the launcher");
            return CloseRequestResponse::KeepWindowShown;
        }
        CloseRequestResponse::HideWindow
    });

    let weak = window.as_weak();
    window.on_close_window(move || {
        if let Some(window) = weak.upgrade() {
            if let Err(error) = window
                .window()
                .dispatch_event_with_result(slint::platform::WindowEvent::CloseRequested)
            {
                tracing::warn!(%error, "Could not dispatch the main window close request");
            }
        }
    });

    let weak = window.as_weak();
    window.on_minimize_window(move || {
        if let Some(window) = weak.upgrade() {
            window.window().set_minimized(true);
        }
    });

    let weak = window.as_weak();
    window.on_toggle_maximize_window(move || {
        if let Some(window) = weak.upgrade() {
            let surface = window.window();
            surface.set_maximized(!surface.is_maximized());
        }
    });

    #[cfg(windows)]
    {
        // A janela Win32 pode só ser criada na primeira exibição.
        // Aplica sombra sem bordas apenas quando a barra de título customizada está ativa.
        let weak = window.as_weak();
        if let Err(error) = slint::spawn_local(async move {
            if let Some(window) = weak.upgrade() {
                if let Ok(native) = window.window().winit_window().await {
                    let custom = window.get_custom_titlebar();
                    native.set_undecorated_shadow(custom);
                    apply_corner_preference(&native, custom);
                }
            }
        }) {
            tracing::debug!(%error, "Could not initialize the undecorated window shadow");
        }
    }
}

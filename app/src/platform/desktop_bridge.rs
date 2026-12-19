//! Independent C++/Qt 6 native desktop bridge for CrabMC.
//!
//! Provides native Qt 6 window ownership, modality, centering, offscreen
//! snapshots, popup/submenu/tooltip handling, discrete wheel normalization,
//! standard dialog icons, scaled JPEG decoding, Windows DWM dark title bars,
//! and Windows high-refresh-rate pacing — completely independent of upstream
//! `i-slint-backend-qt` with graceful no-op fallbacks on Winit/non-Qt builds.

/// Native input blocking for a Qt top-level window.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WindowModality {
    #[default]
    NonModal,
    WindowModal,
    ApplicationModal,
}

/// Standard semantic dialog icons queried from Qt's active `QStyle`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StandardDialogIcon {
    Warning,
    Information,
    Critical,
    Question,
}

/// Returns `true` when the native Qt 6 desktop bridge was compiled and linked.
pub const fn is_qt_bridge_available() -> bool {
    cfg!(all(feature = "backend-qt", not(crab_no_qt_bridge)))
}

#[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
fn window_id(window: &slint::Window) -> u64 {
    window as *const slint::Window as usize as u64
}

#[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
fn ensure_bound(window: &slint::Window) -> u64 {
    let id = window_id(window);
    unsafe {
        if ffi::crab_qt_is_window_bound(id) {
            return id;
        }
    }
    if !window.is_visible() {
        // Upstream `i-slint-backend-qt` sets `QWidget::move(pos)` synchronously
        // in logical pixels for hidden top-level widgets without creating a
        // native surface or contacting the compositor. Use a unique sentinel
        // coordinate to identify the exact `QWidget*` among any number of
        // hidden windows, then immediately restore its previous position.
        let scale = window.scale_factor().max(1.0);
        let prev_phys = window.position();
        let restore_x = (prev_phys.x as f32 / scale).round() as i32;
        let restore_y = (prev_phys.y as f32 / scale).round() as i32;
        let probe_x: i32 = -31337;
        let probe_y: i32 = -31337;
        window.set_position(slint::PhysicalPosition::new(probe_x, probe_y));
        let bound =
            unsafe { ffi::crab_qt_bind_window_by_pos(id, probe_x, probe_y, restore_x, restore_y) };
        if bound {
            return id;
        }
        window.set_position(prev_phys);
    }
    unsafe {
        ffi::crab_qt_register_window(id, window.is_visible());
    }
    id
}

#[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
mod ffi {
    use std::ffi::{c_char, c_int};

    unsafe extern "C" {
        pub(super) fn crab_qt_runtime_version() -> *const c_char;
        pub(super) fn crab_qt_install_app_filters();
        #[cfg(target_os = "linux")]
        pub(super) fn crab_qt_apply_decorations(bg: u32, fg: u32);
        #[cfg(target_os = "linux")]
        pub(super) fn crab_qt_uses_x11_frame() -> bool;
        pub(super) fn crab_qt_is_window_bound(window_id: u64) -> bool;
        pub(super) fn crab_qt_bind_window_by_pos(
            window_id: u64,
            probe_x: c_int,
            probe_y: c_int,
            restore_x: c_int,
            restore_y: c_int,
        ) -> bool;
        pub(super) fn crab_qt_register_window(window_id: u64, expect_visible: bool) -> bool;
        pub(super) fn crab_qt_set_window_owner(
            window_id: u64,
            owner_id: u64,
            owner_visible: bool,
        ) -> bool;
        pub(super) fn crab_qt_set_window_modality(window_id: u64, modality: c_int) -> bool;
        pub(super) fn crab_qt_center_on_owner_before_show(window_id: u64) -> bool;
        pub(super) fn crab_qt_snapshot_transparent(
            window_id: u64,
            out_width: *mut c_int,
            out_height: *mut c_int,
        ) -> *mut u8;
        pub(super) fn crab_qt_standard_dialog_icon(
            kind: c_int,
            size_px: c_int,
            out_width: *mut c_int,
            out_height: *mut c_int,
        ) -> *mut u8;
        pub(super) fn crab_qt_read_scaled_jpeg(
            data: *const u8,
            len: usize,
            max_edge: c_int,
            out_width: *mut c_int,
            out_height: *mut c_int,
        ) -> *mut u8;
        pub(super) fn crab_qt_free_buffer(ptr: *mut u8);
        #[cfg(target_os = "windows")]
        pub(super) fn crab_qt_set_dark_title_bars(dark: bool);
    }
}

/// Returns the actual Qt runtime version (`qVersion()`), or `"Unavailable"` when
/// the native Qt bridge is not linked.
pub fn qt_runtime_version() -> &'static str {
    #[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
    {
        let ptr = unsafe { ffi::crab_qt_runtime_version() };
        if ptr.is_null() {
            "Unknown"
        } else {
            unsafe { std::ffi::CStr::from_ptr(ptr) }
                .to_str()
                .unwrap_or("Unknown")
        }
    }
    #[cfg(not(all(feature = "backend-qt", not(crab_no_qt_bridge))))]
    {
        "Unavailable"
    }
}

/// Installs idempotent application-level Qt event filters on `qApp`.
/// Must be called on the Qt GUI thread once a Qt window has initialized `qApp`.
pub fn install_app_event_filters() {
    #[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
    unsafe {
        ffi::crab_qt_install_app_filters();
    }
}

/// Explicitly registers a Slint window with the native Qt bridge.
pub fn register_window(window: &slint::Window) -> bool {
    #[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
    {
        let id = ensure_bound(window);
        unsafe { ffi::crab_qt_is_window_bound(id) }
    }
    #[cfg(not(all(feature = "backend-qt", not(crab_no_qt_bridge))))]
    {
        let _ = window;
        false
    }
}

/// Sets or clears the native transient owner of a Slint top-level window.
pub fn set_window_owner(window: &slint::Window, owner: Option<&slint::Window>) -> bool {
    #[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
    unsafe {
        let child_id = ensure_bound(window);
        let (owner_id, owner_vis) = owner
            .map(|o| (ensure_bound(o), o.is_visible()))
            .unwrap_or((0, false));
        ffi::crab_qt_set_window_owner(child_id, owner_id, owner_vis)
    }
    #[cfg(not(all(feature = "backend-qt", not(crab_no_qt_bridge))))]
    {
        let _ = (window, owner);
        false
    }
}

/// Sets native Qt modality independently of ownership.
pub fn set_window_modality(window: &slint::Window, modality: WindowModality) -> bool {
    #[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
    unsafe {
        let child_id = ensure_bound(window);
        let mode = match modality {
            WindowModality::NonModal => 0,
            WindowModality::WindowModal => 1,
            WindowModality::ApplicationModal => 2,
        };
        ffi::crab_qt_set_window_modality(child_id, mode)
    }
    #[cfg(not(all(feature = "backend-qt", not(crab_no_qt_bridge))))]
    {
        let _ = (window, modality);
        false
    }
}

/// Positions an owned Qt dialog centered over its owner at presentation.
pub fn center_on_owner_before_show(window: &slint::Window) -> bool {
    #[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
    unsafe {
        let child_id = ensure_bound(window);
        ffi::crab_qt_center_on_owner_before_show(child_id)
    }
    #[cfg(not(all(feature = "backend-qt", not(crab_no_qt_bridge))))]
    {
        let _ = window;
        false
    }
}

/// Renders a Slint window into a transparent image without showing it.
pub fn snapshot_transparent(window: &slint::Window) -> Option<slint::Image> {
    #[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
    {
        let child_id = ensure_bound(window);
        let mut width = 0;
        let mut height = 0;
        let ptr = unsafe { ffi::crab_qt_snapshot_transparent(child_id, &mut width, &mut height) };
        if ptr.is_null() || width <= 0 || height <= 0 {
            if !ptr.is_null() {
                unsafe { ffi::crab_qt_free_buffer(ptr) };
            }
            return None;
        }
        let byte_len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        let slice = unsafe { std::slice::from_raw_parts(ptr, byte_len) };
        let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            slice,
            width as u32,
            height as u32,
        );
        unsafe { ffi::crab_qt_free_buffer(ptr) };
        Some(slint::Image::from_rgba8(buffer))
    }
    #[cfg(not(all(feature = "backend-qt", not(crab_no_qt_bridge))))]
    {
        let _ = window;
        None
    }
}

/// Returns a HiDPI-ready transparent RGBA image for a Qt standard message box icon
/// (`QStyle::SP_MessageBox*`), or `None` when Qt is unavailable.
pub fn standard_dialog_icon(kind: StandardDialogIcon, size_px: u32) -> Option<slint::Image> {
    #[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
    {
        let sp_id = match kind {
            StandardDialogIcon::Warning => 0,
            StandardDialogIcon::Information => 1,
            StandardDialogIcon::Critical => 2,
            StandardDialogIcon::Question => 3,
        };
        let mut width = 0;
        let mut height = 0;
        let ptr = unsafe {
            ffi::crab_qt_standard_dialog_icon(
                sp_id,
                size_px.clamp(16, 256) as std::ffi::c_int,
                &mut width,
                &mut height,
            )
        };
        if ptr.is_null() || width <= 0 || height <= 0 {
            if !ptr.is_null() {
                unsafe { ffi::crab_qt_free_buffer(ptr) };
            }
            return None;
        }
        let byte_len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        let slice = unsafe { std::slice::from_raw_parts(ptr, byte_len) };
        let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            slice,
            width as u32,
            height as u32,
        );
        unsafe { ffi::crab_qt_free_buffer(ptr) };
        Some(slint::Image::from_rgba8(buffer))
    }
    #[cfg(not(all(feature = "backend-qt", not(crab_no_qt_bridge))))]
    {
        let _ = (kind, size_px);
        None
    }
}

/// Decodes a bounded JPEG with codec-level scaling via Qt's `QImageReader`, or
/// returns `None` when Qt or its JPEG plugin is unavailable.
pub fn read_scaled_jpeg(
    bytes: &[u8],
    max_edge: u32,
) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    #[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
    {
        if bytes.is_empty() || max_edge == 0 {
            return None;
        }
        let mut width = 0;
        let mut height = 0;
        let ptr = unsafe {
            ffi::crab_qt_read_scaled_jpeg(
                bytes.as_ptr(),
                bytes.len(),
                max_edge.min(i32::MAX as u32) as std::ffi::c_int,
                &mut width,
                &mut height,
            )
        };
        if ptr.is_null() || width <= 0 || height <= 0 {
            if !ptr.is_null() {
                unsafe { ffi::crab_qt_free_buffer(ptr) };
            }
            return None;
        }
        let byte_len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        let slice = unsafe { std::slice::from_raw_parts(ptr, byte_len) };
        let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            slice,
            width as u32,
            height as u32,
        );
        unsafe { ffi::crab_qt_free_buffer(ptr) };
        Some(buffer)
    }
    #[cfg(not(all(feature = "backend-qt", not(crab_no_qt_bridge))))]
    {
        let _ = (bytes, max_edge);
        None
    }
}

/// Applies the Windows native DWM dark/light caption theme to current and future
/// Qt top-level windows. Must be called on the Qt GUI thread.
#[cfg(target_os = "windows")]
pub fn set_dark_title_bars(dark: bool) {
    #[cfg(all(feature = "backend-qt", not(crab_no_qt_bridge)))]
    unsafe {
        ffi::crab_qt_set_dark_title_bars(dark);
    }
    #[cfg(not(all(feature = "backend-qt", not(crab_no_qt_bridge))))]
    {
        let _ = dark;
    }
}

/// On Linux GNOME sessions without an explicit `QT_QPA_PLATFORMTHEME` override,
/// sets `QT_QPA_PLATFORMTHEME=generic` before Qt initializes `QApplication` so
/// Qt never loads `qgnomeplatform` or pulls GTK3 into the process.
///
/// Must be called early in `main()` before spawning background threads.
#[cfg(target_os = "linux")]
pub fn configure_linux_qt_platform_theme() {
    if std::env::var_os("QT_QPA_PLATFORMTHEME").is_some() {
        return;
    }
    let is_gnome = std::env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .is_some_and(|val| {
            val.split(':')
                .any(|part| part.eq_ignore_ascii_case("GNOME"))
        });
    if is_gnome {
        // SAFETY: Called once at process startup in `main()` before any threads exist.
        unsafe {
            std::env::set_var("QT_QPA_PLATFORMTHEME", "generic");
        }
    }
}

/// Called on the Qt GUI thread after constructing the initial window.
pub fn apply_decorations(bg: u32, fg: u32) {
    #[cfg(all(target_os = "linux", feature = "backend-qt", not(crab_no_qt_bridge)))]
    unsafe {
        ffi::crab_qt_apply_decorations(bg, fg)
    }
    #[cfg(not(all(target_os = "linux", feature = "backend-qt", not(crab_no_qt_bridge))))]
    let _ = (bg, fg);
}

pub fn uses_x11_frame() -> bool {
    #[cfg(all(target_os = "linux", feature = "backend-qt", not(crab_no_qt_bridge)))]
    unsafe {
        return ffi::crab_qt_uses_x11_frame();
    }
    #[cfg(not(all(target_os = "linux", feature = "backend-qt", not(crab_no_qt_bridge))))]
    false
}

#ifndef CRAB_NATIVE_DESKTOP_H
#define CRAB_NATIVE_DESKTOP_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/// Returns the runtime Qt version string (`qVersion()`), never null when Qt is linked.
const char *crab_qt_runtime_version(void);

/// Installs idempotent application-level Qt event filters (wheel normalization,
/// native popup/submenu/tooltip handling, modal pre-show centering, deferred
/// deletion flushing, and Windows high-refresh-rate pacing).
/// Safe to call multiple times on the Qt GUI thread once `qApp` exists.
void crab_qt_install_app_filters(void);

#ifdef __linux__
void crab_qt_apply_decorations(uint32_t bg, uint32_t fg);
bool crab_qt_uses_x11_frame(void);
#endif

/// Returns true if `window_id` is already bound to a live `QWidget`.
bool crab_qt_is_window_bound(uint64_t window_id);

/// Deterministically binds `window_id` to the exact top-level non-popup `QWidget`
/// currently positioned at `(probe_x, probe_y)`, then restores its position to
/// `(restore_x, restore_y)`. Used for hidden Slint windows so eagerly created
/// windows are never confused regardless of `QApplication::topLevelWidgets()` order.
bool crab_qt_bind_window_by_pos(
    uint64_t window_id,
    int probe_x,
    int probe_y,
    int restore_x,
    int restore_y
);

/// Registers a Slint top-level window's underlying `QWidget` under `window_id`
/// using `QApplication::topLevelWidgets()` diff tracking (no title matching).
/// `expect_visible`: true when the window is already visible, false when hidden.
bool crab_qt_register_window(uint64_t window_id, bool expect_visible);

/// Sets or clears the native transient owner of `window_id` before or after show.
/// `owner_id == 0` clears the owner. Rejects cycles and popup/tooltip windows.
bool crab_qt_set_window_owner(uint64_t window_id, uint64_t owner_id, bool owner_visible);

/// Sets native Qt modality (`0 = NonModal`, `1 = WindowModal`, `2 = ApplicationModal`)
/// on `window_id` without hide/remap flickering when called before show.
bool crab_qt_set_window_modality(uint64_t window_id, int modality);

/// Marks `window_id` to be centered over its registered owner when presented on
/// X11/Windows (Wayland compositor handles placement via transient parent).
bool crab_qt_center_on_owner_before_show(uint64_t window_id);

/// Renders a registered (possibly hidden) Qt window into a tightly packed RGBA8
/// buffer allocated with `malloc`. Caller must free with `crab_qt_free_buffer`.
uint8_t *crab_qt_snapshot_transparent(uint64_t window_id, int *out_width, int *out_height);

/// Queries a Qt standard message box icon (`QStyle::SP_MessageBox*`) and returns
/// a tightly packed RGBA8 buffer allocated with `malloc`. Caller must free with
/// `crab_qt_free_buffer`. Must be called on the Qt GUI thread.
/// `kind`: 0 = Warning, 1 = Information, 2 = Critical, 3 = Question.
uint8_t *crab_qt_standard_dialog_icon(int kind, int size_px, int *out_width, int *out_height);

/// Decodes a JPEG byte slice with codec-level downscaling so the longest edge does
/// not exceed `max_edge`, returning a tightly packed RGBA8 buffer allocated with
/// `malloc`. Caller must free with `crab_qt_free_buffer`.
uint8_t *crab_qt_read_scaled_jpeg(
    const uint8_t *data,
    size_t len,
    int max_edge,
    int *out_width,
    int *out_height
);

/// Frees a buffer previously returned by `crab_qt_standard_dialog_icon`,
/// `crab_qt_read_scaled_jpeg`, or `crab_qt_snapshot_transparent`.
void crab_qt_free_buffer(uint8_t *ptr);

/// Applies the Windows native DWM dark/light caption theme to all current and future
/// top-level Qt windows. No-op on non-Windows platforms. Must be called on the GUI thread.
void crab_qt_set_dark_title_bars(bool dark);

#ifdef __cplusplus
}
#endif

#endif // CRAB_NATIVE_DESKTOP_H

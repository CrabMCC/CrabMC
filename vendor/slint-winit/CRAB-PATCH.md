# Local Slint Winit patch

Source: `i-slint-backend-winit` 1.19.0 from crates.io. This repository uses the GPL-3.0-only option. The upstream revision is recorded in `.cargo_vcs_info.json`.

1. **Deferred Win32 window creation**: `SharedBackendData::create_inactive_windows` defers hidden Win32 windows, using the same lifecycle as the existing Wayland branch. When shown, the adapter saves visibility in the pending attributes and registers itself for creation. Pending sizing, positioning and callback registration still use the Slint adapter.
2. **Idle GPU/window suspension on hide (Windows & X11)**: In `WinitWindowAdapter::set_visibility(WindowVisibility::Hidden)`, instead of permanently retaining native OS windows and OpenGL/FemtoVG contexts & swapchains for hidden secondary windows, a single-shot idle timer (default 5000 ms, configurable via `CRAB_WINDOW_SUSPEND_DELAY_MS=<ms|never>`) calls `WinitWindowAdapter::suspend()` (`renderer.suspend()` / `clear_graphics_context()` + drops the native winit window). Reopening within the grace period cancels the timer for instant reopen; staying hidden releases GPU/WGL/GLX/softbuffer memory back to the OS. Wayland continues to suspend immediately on hide.
3. **Cross-platform startup/window-open diagnostics**: Native-window, GL display/context/surface/make_current, FemtoVG attach, first-frame, and idle-suspend spans are emitted under `target: "crab_launcher::startup"` only when `CRAB_STARTUP_LOG` is set (zero overhead otherwise).

Re-evaluate this patch when upgrading Slint.

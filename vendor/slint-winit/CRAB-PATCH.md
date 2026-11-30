# Local Slint Winit patch

Source: `i-slint-backend-winit` 1.19.0 from crates.io. This repository uses the GPL-3.0-only option. The upstream revision is recorded in `.cargo_vcs_info.json`.

`SharedBackendData::create_inactive_windows` defers hidden Win32 windows, using the same lifecycle as the existing Wayland branch. When shown, the adapter saves visibility in the pending attributes and registers itself for creation. Pending sizing, positioning and callback registration still use the Slint adapter. Linux's window creation policy is unchanged.

The Windows native-window and renderer spans are consumed by the launcher's optional `CRAB_STARTUP_LOG` diagnostic. Re-evaluate this patch when upgrading Slint.

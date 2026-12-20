use serde::{Deserialize, Serialize};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::{BufReader, ErrorKind},
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread::JoinHandle,
    time::Duration,
};
use winit::event::WindowEvent;

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct SavedGeometry {
    pub width: f32,
    pub height: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub maximized: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(untagged)]
enum StoredEntry {
    Full(SavedGeometry),
    LegacySize((f32, f32)),
}

impl From<StoredEntry> for SavedGeometry {
    fn from(entry: StoredEntry) -> Self {
        match entry {
            StoredEntry::Full(g) => g,
            StoredEntry::LegacySize((width, height)) => Self {
                width,
                height,
                x: None,
                y: None,
                maximized: false,
            },
        }
    }
}

type Geometries = BTreeMap<String, SavedGeometry>;
type GeometryUpdate = (&'static str, SavedGeometry);
type FileDropHandler = Box<dyn Fn(FileDropEvent)>;

pub(super) enum FileDropEvent {
    Hovered,
    Cancelled,
    Dropped(PathBuf),
}

struct Store {
    geometries: Geometries,
    windows: BTreeMap<usize, &'static str>,
    file_drops: BTreeMap<usize, FileDropHandler>,
    writer: Sender<GeometryUpdate>,
}

thread_local! {
    static STORE: RefCell<Option<Store>> = const { RefCell::new(None) };
}

pub(super) struct Session(Option<JoinHandle<()>>);

impl Session {
    pub(super) fn open(path: PathBuf) -> Self {
        let geometries: Geometries = match std::fs::File::open(&path) {
            Ok(file) => {
                serde_json::from_reader::<_, BTreeMap<String, StoredEntry>>(BufReader::new(file))
                    .map(|map| map.into_iter().map(|(k, v)| (k, v.into())).collect())
                    .unwrap_or_else(|err| {
                        tracing::warn!(%err, "Could not read window geometry");
                        Geometries::new()
                    })
            }
            Err(err) => {
                if err.kind() != ErrorKind::NotFound {
                    tracing::warn!(%err, "Could not open window geometry");
                }
                Geometries::new()
            }
        };
        let snapshot = geometries.clone();
        let (writer, receiver) = mpsc::channel::<GeometryUpdate>();
        let worker = std::thread::spawn(move || {
            let mut geometries = snapshot;
            while let Ok((key, geom)) = receiver.recv() {
                geometries.insert(key.into(), geom);
                let disconnected = loop {
                    match receiver.recv_timeout(Duration::from_millis(250)) {
                        Ok((key, geom)) => {
                            geometries.insert(key.into(), geom);
                        }
                        Err(RecvTimeoutError::Timeout) => break false,
                        Err(RecvTimeoutError::Disconnected) => break true,
                    }
                };
                if let Err(err) = write_geometries(&path, &geometries) {
                    tracing::warn!(%err, "Could not save window geometry");
                }
                if disconnected {
                    break;
                }
            }
        });
        STORE.with(|store| {
            *store.borrow_mut() = Some(Store {
                geometries,
                windows: BTreeMap::new(),
                file_drops: BTreeMap::new(),
                writer,
            });
        });
        Self(Some(worker))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        STORE.with(|store| store.borrow_mut().take());
        if let Some(worker) = self.0.take() {
            let _ = worker.join();
        }
    }
}

fn write_geometries(path: &Path, geometries: &Geometries) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(file.as_file_mut(), geometries)?;
    file.persist(path)?;
    Ok(())
}

pub(super) fn remember(window: &slint::Window, key: &'static str) {
    register(window, key, |_, _| {});
}

pub(super) fn remember_with_observer(
    window: &slint::Window,
    key: &'static str,
    observer: impl Fn(&slint::Window, &WindowEvent) + 'static,
) {
    register(window, key, observer);
}

pub(super) fn on_file_drop(window: &slint::Window, handler: impl Fn(FileDropEvent) + 'static) {
    STORE.with(|store| {
        if let Some(store) = store.borrow_mut().as_mut() {
            store
                .file_drops
                .insert(std::ptr::from_ref(window) as usize, Box::new(handler));
        }
    });
}

fn dispatch_file_drop(window: &slint::Window, event: FileDropEvent) {
    let key = std::ptr::from_ref(window) as usize;
    STORE.with(|store| {
        if let Some(handler) = store.borrow().as_ref().and_then(|s| s.file_drops.get(&key)) {
            handler(event);
        }
    });
}

fn register(
    window: &slint::Window,
    key: &'static str,
    observer: impl Fn(&slint::Window, &WindowEvent) + 'static,
) {
    STORE.with(|store| {
        if let Some(store) = store.borrow_mut().as_mut() {
            store
                .windows
                .insert(std::ptr::from_ref(window) as usize, key);
        }
    });
    restore(window);
    apply_min_size(window);

    window.on_winit_window_event(move |window, event| {
        observer(window, event);
        match event {
            WindowEvent::Focused(true) => apply_min_size(window),
            WindowEvent::Resized(size) if window.is_visible() => {
                apply_min_size(window);
                capture(window, key, Some(*size));
            }
            WindowEvent::CloseRequested => capture(window, key, None),
            WindowEvent::HoveredFile(_) => {
                dispatch_file_drop(window, FileDropEvent::Hovered);
            }
            WindowEvent::HoveredFileCancelled => {
                dispatch_file_drop(window, FileDropEvent::Cancelled);
            }
            WindowEvent::DroppedFile(path) => {
                dispatch_file_drop(window, FileDropEvent::Dropped(path.clone()));
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

/// Authoritative minimum logical inner sizes `(width, height)` enforced at the native
/// winit/OS window level so essential footers and controls (OK, Cancel, Close, Launch, Apply)
/// can never be clipped or hidden on X11, Wayland, or Windows.
pub(super) fn min_size_for_key(key: &str) -> Option<(f32, f32)> {
    match key {
        "main" => Some((780.0, 480.0)),
        "settings" => Some((740.0, 540.0)),
        "edit-instance" => Some((840.0, 560.0)),
        "create-instance" => Some((700.0, 620.0)),
        "skin-manager" => Some((680.0, 440.0)),
        "console" => Some((680.0, 420.0)),
        "download-content" => Some((780.0, 540.0)),
        "install-java" => Some((640.0, 460.0)),
        "install-loader" => Some((520.0, 400.0)),
        "select-java" => Some((560.0, 400.0)),
        "select-icon" => Some((560.0, 420.0)),
        "change-group" => Some((380.0, 360.0)),
        "change-version" => Some((520.0, 440.0)),
        "export-instance" => Some((540.0, 420.0)),
        "review-mods" => Some((620.0, 440.0)),
        "check-updates" => Some((600.0, 440.0)),
        "verify-dependencies" => Some((600.0, 440.0)),
        "launch-summary" => Some((520.0, 400.0)),
        "launch-offline" => Some((420.0, 320.0)),
        "first-run" => Some((520.0, 620.0)),
        "microsoft-login" => Some((380.0, 420.0)),
        "about-launcher" => Some((380.0, 360.0)),
        "accounts" => Some((520.0, 360.0)),
        "copy-instance" => Some((400.0, 320.0)),
        "add-offline-account" => Some((360.0, 214.0)),
        "remove-account" => Some((380.0, 214.0)),
        "server-dialog" => Some((350.0, 214.0)),
        "confirm-dialog" => Some((360.0, 168.0)),
        "text-input-dialog" => Some((340.0, 164.0)),
        "task-progress" | "export-progress" => Some((380.0, 240.0)),
        "unsaved-settings" => Some((420.0, 192.0)),
        "rename-folder" => Some((410.0, 214.0)),
        "java-incompatible" => Some((520.0, 290.0)),
        "insufficient-memory" => Some((460.0, 265.0)),
        "manage-jvm-presets" => Some((660.0, 440.0)),
        "microsoft-auth-progress" => Some((360.0, 190.0)),
        _ => None,
    }
}

pub(super) fn max_size_for_key(key: &str) -> Option<(f32, f32)> {
    match key {
        "skin-manager" => Some((1440.0, 1000.0)),
        "copy-instance" => Some((600.0, 520.0)),
        _ => None,
    }
}

fn clamp_to_min_size(key: &str, width: f32, height: f32) -> (f32, f32) {
    let (mut w, mut h) = match min_size_for_key(key) {
        Some((min_w, min_h)) => (width.max(min_w), height.max(min_h)),
        None => (width, height),
    };
    if let Some((max_w, max_h)) = max_size_for_key(key) {
        w = w.min(max_w);
        h = h.min(max_h);
    }
    (w, h)
}

fn should_disable_maximize(key: &str) -> bool {
    !matches!(
        key,
        "main"
            | "settings"
            | "edit-instance"
            | "create-instance"
            | "skin-manager"
            | "console"
            | "download-content"
    )
}

/// Applies the native OS minimum inner size (`WM_NORMAL_HINTS` / `xdg_toplevel.set_min_size` /
/// `WM_GETMINMAXINFO`) and compact-dialog button constraints to the underlying winit window.
pub(super) fn apply_min_size(window: &slint::Window) {
    let Some(key) = key_for(window) else { return };
    let Some((min_w, min_h)) = min_size_for_key(key) else {
        return;
    };
    let disable_max = should_disable_maximize(key);
    let max_size = max_size_for_key(key);
    let clamped_target = window
        .with_winit_window(|native| {
            native.set_min_inner_size(Some(winit::dpi::LogicalSize::new(
                f64::from(min_w),
                f64::from(min_h),
            )));
            if let Some((max_w, max_h)) = max_size {
                native.set_max_inner_size(Some(winit::dpi::LogicalSize::new(
                    f64::from(max_w),
                    f64::from(max_h),
                )));
            }
            if disable_max {
                native.set_enabled_buttons(
                    winit::window::WindowButtons::CLOSE | winit::window::WindowButtons::MINIMIZE,
                );
            }
            if native.is_maximized()
                || native.is_minimized() == Some(true)
                || native.fullscreen().is_some()
            {
                return None;
            }
            let current = native.inner_size().to_logical::<f32>(native.scale_factor());
            if current.width > 0.0
                && current.height > 0.0
                && (current.width + 0.5 < min_w || current.height + 0.5 < min_h)
            {
                Some((current.width.max(min_w), current.height.max(min_h)))
            } else {
                None
            }
        })
        .flatten();
    if let Some((w, h)) = clamped_target {
        window.set_size(slint::LogicalSize::new(w, h));
    }
}

fn key_for(window: &slint::Window) -> Option<&'static str> {
    STORE.with(|store| {
        store
            .borrow()
            .as_ref()?
            .windows
            .get(&(std::ptr::from_ref(window) as usize))
            .copied()
    })
}

pub(super) fn capture_window(window: &slint::Window) {
    if window.is_visible()
        && let Some(key) = key_for(window)
    {
        capture(window, key, None);
    }
}

fn capture(window: &slint::Window, key: &'static str, size: Option<winit::dpi::PhysicalSize<u32>>) {
    let is_wayland = super::window_positioning::is_wayland_session();
    let previous = saved_geometry(key);

    // Prefer native winit metadata when running on Winit, and fall back cleanly
    // to Slint's cross-backend Window API (used on Qt).
    let captured = window
        .with_winit_window(|native| {
            if native.is_minimized() == Some(true) || native.fullscreen().is_some() {
                return None;
            }
            let maximized = native.is_maximized() && !should_disable_maximize(key);
            if maximized {
                let prev = previous.unwrap_or(SavedGeometry {
                    width: min_size_for_key(key).map_or(800.0, |(w, _)| w),
                    height: min_size_for_key(key).map_or(600.0, |(_, h)| h),
                    x: None,
                    y: None,
                    maximized: true,
                });
                return Some(SavedGeometry {
                    maximized: true,
                    ..prev
                });
            }
            let logical = size
                .unwrap_or_else(|| native.inner_size())
                .to_logical::<f32>(native.scale_factor());
            if !valid_size(logical.width, logical.height) {
                return None;
            }
            let (width, height) = clamp_to_min_size(key, logical.width, logical.height);
            let (x, y) = if is_wayland {
                (None, None)
            } else {
                native
                    .outer_position()
                    .ok()
                    .map_or((None, None), |p| (Some(p.x), Some(p.y)))
            };
            Some(SavedGeometry {
                width,
                height,
                x,
                y,
                maximized: false,
            })
        })
        .unwrap_or_else(|| {
            if window.is_minimized() || window.is_fullscreen() {
                return None;
            }
            let maximized = window.is_maximized() && !should_disable_maximize(key);
            if maximized {
                let prev = previous.unwrap_or(SavedGeometry {
                    width: min_size_for_key(key).map_or(800.0, |(w, _)| w),
                    height: min_size_for_key(key).map_or(600.0, |(_, h)| h),
                    x: None,
                    y: None,
                    maximized: true,
                });
                return Some(SavedGeometry {
                    maximized: true,
                    ..prev
                });
            }
            let scale = window.scale_factor().max(1.0);
            let phys = window.size();
            let logical_w = phys.width as f32 / scale;
            let logical_h = phys.height as f32 / scale;
            if !valid_size(logical_w, logical_h) {
                return None;
            }
            let (width, height) = clamp_to_min_size(key, logical_w, logical_h);
            let (x, y) = if is_wayland {
                (None, None)
            } else {
                let pos = window.position();
                (Some(pos.x), Some(pos.y))
            };
            Some(SavedGeometry {
                width,
                height,
                x,
                y,
                maximized: false,
            })
        });

    let Some(geom) = captured else { return };
    STORE.with(|store| {
        if let Some(store) = store.borrow_mut().as_mut()
            && store.geometries.get(key) != Some(&geom)
        {
            store.geometries.insert(key.into(), geom);
            let _ = store.writer.send((key, geom));
        }
    });
}

pub(super) fn restore(window: &slint::Window) -> bool {
    if let Some(key) = key_for(window)
        && let Some(geom) = saved_geometry(key)
    {
        let (width, height) = clamp_to_min_size(key, geom.width, geom.height);
        window.set_size(slint::LogicalSize::new(width, height));
        if !super::window_positioning::is_wayland_session()
            && let (Some(sx), Some(sy)) = (geom.x, geom.y)
            && let Some(area) = super::window_positioning::query_work_area(Some((sx, sy)))
        {
            let scale = area.scale_factor.max(1.0);
            let pw = (width * scale).round() as i32;
            let ph = (height * scale).round() as i32;
            let (cx, cy) = super::window_positioning::clamp_to_work_area(sx, sy, pw, ph, area);
            window.set_position(slint::PhysicalPosition::new(cx, cy));
        }
        if geom.maximized && !should_disable_maximize(key) {
            window.set_maximized(true);
        }
        return true;
    }
    false
}

pub(super) fn forget(window: &slint::Window) {
    let _ = STORE.try_with(|store| {
        if let Some(store) = store.borrow_mut().as_mut() {
            let id = std::ptr::from_ref(window) as usize;
            store.windows.remove(&id);
            store.file_drops.remove(&id);
        }
    });
}

pub(super) fn hide(window: &slint::Window) {
    if hide_for_disposal(window) {
        restore(window);
    }
}

pub(super) fn hide_for_disposal(window: &slint::Window) -> bool {
    if window.is_visible()
        && let Some(key) = key_for(window)
    {
        capture(window, key, None);
    }
    match window.hide() {
        Ok(()) => {
            crate::startup_diagnostics::log_memory_snapshot("window_hide");
            true
        }
        Err(err) => {
            tracing::warn!(%err, "Could not hide the window");
            false
        }
    }
}

pub(super) fn saved_geometry(key: &str) -> Option<SavedGeometry> {
    STORE
        .with(|store| store.borrow().as_ref()?.geometries.get(key).copied())
        .filter(|g| valid_size(g.width, g.height))
        .map(|g| {
            let (width, height) = clamp_to_min_size(key, g.width, g.height);
            SavedGeometry { width, height, ..g }
        })
}

pub(super) fn saved_size(key: &str) -> Option<(f32, f32)> {
    saved_geometry(key).map(|g| (g.width, g.height))
}

pub(super) fn saved_position(key: &str) -> Option<(i32, i32)> {
    if super::window_positioning::is_wayland_session() {
        return None;
    }
    saved_geometry(key).and_then(|g| g.x.zip(g.y))
}

fn valid_size(width: f32, height: f32) -> bool {
    (100.0..=16384.0).contains(&width) && (100.0..=16384.0).contains(&height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flushes_latest_sizes_on_exit_and_restores_them_next_session() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("window-sizes.json");
        let session = Session::open(path.clone());
        STORE.with(|store| {
            let store = store.borrow();
            let writer = &store.as_ref().unwrap().writer;
            writer
                .send((
                    "settings",
                    SavedGeometry {
                        width: 820.0,
                        height: 720.0,
                        x: Some(100),
                        y: Some(120),
                        maximized: false,
                    },
                ))
                .unwrap();
            writer
                .send((
                    "settings",
                    SavedGeometry {
                        width: 880.0,
                        height: 760.0,
                        x: Some(160),
                        y: Some(140),
                        maximized: true,
                    },
                ))
                .unwrap();
            writer
                .send((
                    "console",
                    SavedGeometry {
                        width: 900.0,
                        height: 550.0,
                        x: None,
                        y: None,
                        maximized: false,
                    },
                ))
                .unwrap();
        });
        drop(session);

        let _session = Session::open(path);
        assert_eq!(saved_size("settings"), Some((880.0, 760.0)));
        assert_eq!(
            saved_geometry("settings"),
            Some(SavedGeometry {
                width: 880.0,
                height: 760.0,
                x: Some(160),
                y: Some(140),
                maximized: true,
            })
        );
        assert_eq!(saved_size("console"), Some((900.0, 550.0)));
        assert!(saved_size("main").is_none());
    }

    #[test]
    fn saved_sizes_are_clamped_to_minimum_window_dimensions() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("window-sizes.json");
        // Verify legacy `[width, height]` JSON format migrates cleanly too.
        std::fs::write(
            &path,
            r#"{"skin-manager":[300.0,200.0],"edit-instance":[400.0,300.0]}"#,
        )
        .unwrap();

        let _session = Session::open(path);
        assert_eq!(saved_size("skin-manager"), Some((680.0, 440.0)));
        assert_eq!(saved_size("edit-instance"), Some((840.0, 560.0)));
    }
}

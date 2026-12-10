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
use winit::{
    event::{ElementState, WindowEvent},
    keyboard::{Key, NamedKey},
};

type Sizes = BTreeMap<String, (f32, f32)>;
type Resize = (&'static str, (f32, f32));
type Escape = Box<dyn Fn(&slint::Window) -> bool>;
type FileDropHandler = Box<dyn Fn(FileDropEvent)>;

pub(super) enum FileDropEvent {
    Hovered,
    Cancelled,
    Dropped(PathBuf),
}

struct Store {
    sizes: Sizes,
    windows: BTreeMap<usize, &'static str>,
    file_drops: BTreeMap<usize, FileDropHandler>,
    writer: Sender<Resize>,
}

thread_local! {
    static STORE: RefCell<Option<Store>> = const { RefCell::new(None) };
}

pub(super) struct Session(Option<JoinHandle<()>>);

impl Session {
    pub(super) fn open(path: PathBuf) -> Self {
        let sizes = match std::fs::File::open(&path) {
            Ok(file) => serde_json::from_reader(BufReader::new(file)).unwrap_or_else(|err| {
                tracing::warn!(%err, "Could not read window sizes");
                Sizes::new()
            }),
            Err(err) => {
                if err.kind() != ErrorKind::NotFound {
                    tracing::warn!(%err, "Could not open window sizes");
                }
                Sizes::new()
            }
        };
        let snapshot = sizes.clone();
        let (writer, receiver) = mpsc::channel::<Resize>();
        let worker = std::thread::spawn(move || {
            let mut sizes = snapshot;
            while let Ok((key, size)) = receiver.recv() {
                sizes.insert(key.into(), size);
                let disconnected = loop {
                    match receiver.recv_timeout(Duration::from_millis(250)) {
                        Ok((key, size)) => {
                            sizes.insert(key.into(), size);
                        }
                        Err(RecvTimeoutError::Timeout) => break false,
                        Err(RecvTimeoutError::Disconnected) => break true,
                    }
                };
                if let Err(err) = write_sizes(&path, &sizes) {
                    tracing::warn!(%err, "Could not save window sizes");
                }
                if disconnected {
                    break;
                }
            }
        });
        STORE.with(|store| {
            *store.borrow_mut() = Some(Store {
                sizes,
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

fn write_sizes(path: &Path, sizes: &Sizes) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(file.as_file_mut(), sizes)?;
    file.persist(path)?;
    Ok(())
}

pub(super) fn remember(window: &slint::Window, key: &'static str) {
    register(window, key, None, |_, _| {});
}

pub(super) fn remember_with_escape(
    window: &slint::Window,
    key: &'static str,
    escape: impl Fn(&slint::Window) -> bool + 'static,
) {
    register(window, key, Some(Box::new(escape)), |_, _| {});
}

pub(super) fn remember_with_observer(
    window: &slint::Window,
    key: &'static str,
    observer: impl Fn(&slint::Window, &WindowEvent) + 'static,
) {
    register(window, key, None, observer);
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
    escape: Option<Escape>,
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
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && event.logical_key == Key::Named(NamedKey::Escape)
                    && escape.as_ref().is_some_and(|handle| handle(window)) =>
            {
                return EventResult::PreventDefault;
            }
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

fn capture(window: &slint::Window, key: &'static str, size: Option<winit::dpi::PhysicalSize<u32>>) {
    let size = window
        .with_winit_window(|native| {
            if native.is_maximized()
                || native.is_minimized() == Some(true)
                || native.fullscreen().is_some()
            {
                return None;
            }
            let size = size
                .unwrap_or_else(|| native.inner_size())
                .to_logical::<f32>(native.scale_factor());
            valid_size(size.width, size.height).then_some(clamp_to_min_size(
                key,
                size.width,
                size.height,
            ))
        })
        .flatten();
    let Some(size) = size else { return };
    STORE.with(|store| {
        if let Some(store) = store.borrow_mut().as_mut()
            && store.sizes.get(key) != Some(&size)
        {
            store.sizes.insert(key.into(), size);
            let _ = store.writer.send((key, size));
        }
    });
}

pub(super) fn restore(window: &slint::Window) {
    if let Some(key) = key_for(window)
        && let Some((width, height)) = saved_size(key)
    {
        let (width, height) = clamp_to_min_size(key, width, height);
        window.set_size(slint::LogicalSize::new(width, height));
    }
}

pub(super) fn forget(window: &slint::Window) {
    STORE.with(|store| {
        if let Some(store) = store.borrow_mut().as_mut() {
            store.windows.remove(&(std::ptr::from_ref(window) as usize));
        }
    });
}

pub(super) fn hide(window: &slint::Window) {
    if window.is_visible()
        && let Some(key) = key_for(window)
    {
        capture(window, key, None);
    }
    match window.hide() {
        Ok(()) => {
            restore(window);
            crate::startup_diagnostics::log_memory_snapshot("window_hide");
        }
        Err(err) => tracing::warn!(%err, "Could not hide the window"),
    }
}

pub(super) fn saved_size(key: &str) -> Option<(f32, f32)> {
    STORE
        .with(|store| store.borrow().as_ref()?.sizes.get(key).copied())
        .filter(|&(width, height)| valid_size(width, height))
        .map(|(width, height)| clamp_to_min_size(key, width, height))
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
            writer.send(("settings", (820.0, 720.0))).unwrap();
            writer.send(("settings", (880.0, 760.0))).unwrap();
            writer.send(("console", (900.0, 550.0))).unwrap();
        });
        drop(session);

        let _session = Session::open(path);
        assert_eq!(saved_size("settings"), Some((880.0, 760.0)));
        assert_eq!(saved_size("console"), Some((900.0, 550.0)));
        assert!(saved_size("main").is_none());
    }

    #[test]
    fn saved_sizes_are_clamped_to_minimum_window_dimensions() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("window-sizes.json");
        let session = Session::open(path.clone());
        STORE.with(|store| {
            let store = store.borrow();
            let writer = &store.as_ref().unwrap().writer;
            writer.send(("skin-manager", (300.0, 200.0))).unwrap();
            writer.send(("edit-instance", (400.0, 300.0))).unwrap();
        });
        drop(session);

        let _session = Session::open(path);
        assert_eq!(saved_size("skin-manager"), Some((680.0, 440.0)));
        assert_eq!(saved_size("edit-instance"), Some((840.0, 560.0)));
    }
}

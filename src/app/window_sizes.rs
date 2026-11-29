use slint::winit_030::{winit, EventResult, WinitWindowAccessor};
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

struct Store {
    sizes: Sizes,
    windows: BTreeMap<usize, &'static str>,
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
    register(window, key, None);
}

pub(super) fn remember_with_escape(
    window: &slint::Window,
    key: &'static str,
    escape: impl Fn(&slint::Window) -> bool + 'static,
) {
    register(window, key, Some(Box::new(escape)));
}

fn register(window: &slint::Window, key: &'static str, escape: Option<Escape>) {
    STORE.with(|store| {
        if let Some(store) = store.borrow_mut().as_mut() {
            store
                .windows
                .insert(std::ptr::from_ref(window) as usize, key);
        }
    });
    restore(window);

    window.on_winit_window_event(move |window, event| {
        match event {
            WindowEvent::Resized(size) if window.is_visible() => capture(window, key, Some(*size)),
            WindowEvent::CloseRequested => capture(window, key, None),
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && event.logical_key == Key::Named(NamedKey::Escape)
                    && escape.as_ref().is_some_and(|handle| handle(window)) =>
            {
                return EventResult::PreventDefault;
            }
            _ => {}
        }
        EventResult::Propagate
    });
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
            valid_size(size.width, size.height).then_some((size.width, size.height))
        })
        .flatten();
    let Some(size) = size else { return };
    STORE.with(|store| {
        if let Some(store) = store.borrow_mut().as_mut() {
            if store.sizes.get(key) != Some(&size) {
                store.sizes.insert(key.into(), size);
                let _ = store.writer.send((key, size));
            }
        }
    });
}

pub(super) fn restore(window: &slint::Window) {
    if let Some((width, height)) = key_for(window).and_then(saved_size) {
        window.set_size(slint::LogicalSize::new(width, height));
    }
}

pub(super) fn hide(window: &slint::Window) {
    if window.is_visible() {
        if let Some(key) = key_for(window) {
            capture(window, key, None);
        }
    }
    match window.hide() {
        Ok(()) => restore(window),
        Err(err) => tracing::warn!(%err, "Could not hide the window"),
    }
}

pub(super) fn saved_size(key: &str) -> Option<(f32, f32)> {
    STORE
        .with(|store| store.borrow().as_ref()?.sizes.get(key).copied())
        .filter(|&(width, height)| valid_size(width, height))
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
}

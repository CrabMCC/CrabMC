use std::path::{Path, PathBuf};
use tracing::debug;

#[derive(Debug, Clone)]
pub struct WindowCustomizationSpec {
    pub pid: u32,
    pub custom_title: Option<String>,
    pub icon_path: Option<PathBuf>,
}

/// Spawns an asynchronous, bounded, non-blocking OS window customization task
/// for a launched Minecraft process. Never blocks or delays Minecraft, and logs
/// failures only to diagnostic logs.
pub fn spawn_window_customization(spec: WindowCustomizationSpec) {
    if spec.custom_title.is_none() && spec.icon_path.is_none() {
        return;
    }
    std::thread::Builder::new()
        .name("crab-win-custom".into())
        .spawn(move || {
            apply_window_customization_blocking(&spec);
        })
        .ok();
}

#[cfg(target_os = "linux")]
fn collect_process_tree_pids(root_pid: u32) -> Vec<u32> {
    let mut pids = vec![root_pid];
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return pids;
    };
    let mut children_map: std::collections::HashMap<u32, Vec<u32>> =
        std::collections::HashMap::new();
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let stat_path = entry.path().join("stat");
        if let Ok(stat) = std::fs::read_to_string(stat_path) {
            if let Some(rparen) = stat.rfind(')') {
                let fields: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
                if let Some(ppid) = fields.get(1).and_then(|s| s.parse::<u32>().ok()) {
                    children_map.entry(ppid).or_default().push(pid);
                }
            }
        }
    }
    let mut idx = 0;
    while idx < pids.len() {
        let cur = pids[idx];
        idx += 1;
        if let Some(kids) = children_map.get(&cur) {
            for &kid in kids {
                if !pids.contains(&kid) {
                    pids.push(kid);
                }
            }
        }
    }
    pids
}

#[cfg(target_os = "linux")]
fn load_x11_argb_icon(path: &Path) -> Option<Vec<u32>> {
    let img = image::open(path).ok()?;
    let resized = img.resize_exact(64, 64, image::imageops::FilterType::Lanczos3);
    let rgba = resized.to_rgba8();
    let mut data = Vec::with_capacity(2 + (64 * 64));
    data.push(64);
    data.push(64);
    for px in rgba.pixels() {
        let [r, g, b, a] = px.0;
        let argb = ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
        data.push(argb);
    }
    Some(data)
}

#[cfg(target_os = "linux")]
fn apply_window_customization_blocking(spec: &WindowCustomizationSpec) {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode, Window};
    use x11rb::wrapper::ConnectionExt as WrapperConnectionExt;

    let Ok((conn, screen_num)) = x11rb::connect(None) else {
        debug!("Window customization skipped: no X11/XWayland display connection available");
        return;
    };
    let root = conn.setup().roots[screen_num].root;

    let Some(net_wm_pid) = conn
        .intern_atom(false, b"_NET_WM_PID")
        .ok()
        .and_then(|c| c.reply().ok())
    else {
        return;
    };
    let Some(net_wm_name) = conn
        .intern_atom(false, b"_NET_WM_NAME")
        .ok()
        .and_then(|c| c.reply().ok())
    else {
        return;
    };
    let Some(utf8_string) = conn
        .intern_atom(false, b"UTF8_STRING")
        .ok()
        .and_then(|c| c.reply().ok())
    else {
        return;
    };
    let Some(net_wm_icon) = conn
        .intern_atom(false, b"_NET_WM_ICON")
        .ok()
        .and_then(|c| c.reply().ok())
    else {
        return;
    };

    let icon_data = spec.icon_path.as_deref().and_then(load_x11_argb_icon);
    let mut found_window: Option<Window> = None;

    // Poll up to ~45s for Minecraft to map its top-level X11/XWayland window
    for _attempt in 0..120 {
        let pids = collect_process_tree_pids(spec.pid);
        if let Some(win) = find_x11_window_for_pids(&conn, root, net_wm_pid.atom, &pids) {
            found_window = Some(win);
            if let Some(ref title) = spec.custom_title {
                let _ = conn.change_property8(
                    PropMode::REPLACE,
                    win,
                    AtomEnum::WM_NAME,
                    AtomEnum::STRING,
                    title.as_bytes(),
                );
                let _ = conn.change_property8(
                    PropMode::REPLACE,
                    win,
                    net_wm_name.atom,
                    utf8_string.atom,
                    title.as_bytes(),
                );
            }
            if let Some(ref argb) = icon_data {
                let _ = conn.change_property32(
                    PropMode::REPLACE,
                    win,
                    net_wm_icon.atom,
                    AtomEnum::CARDINAL,
                    argb,
                );
            }
            let _ = conn.flush();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(350));
    }

    // Re-apply title a few times after startup in case Minecraft resets its window title
    if let (Some(win), Some(ref title)) = (found_window, &spec.custom_title) {
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            let _ = conn.change_property8(
                PropMode::REPLACE,
                win,
                AtomEnum::WM_NAME,
                AtomEnum::STRING,
                title.as_bytes(),
            );
            let _ = conn.change_property8(
                PropMode::REPLACE,
                win,
                net_wm_name.atom,
                utf8_string.atom,
                title.as_bytes(),
            );
            let _ = conn.flush();
        }
    }
}

#[cfg(target_os = "linux")]
fn find_x11_window_for_pids<C: x11rb::connection::Connection>(
    conn: &C,
    root: x11rb::protocol::xproto::Window,
    pid_atom: x11rb::protocol::xproto::Atom,
    target_pids: &[u32],
) -> Option<x11rb::protocol::xproto::Window> {
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, MapState};

    let mut stack = vec![root];
    while let Some(win) = stack.pop() {
        if win != root {
            if let Ok(cookie) = conn.get_property(false, win, pid_atom, AtomEnum::CARDINAL, 0, 1) {
                if let Ok(reply) = cookie.reply() {
                    if let Some(mut vals) = reply.value32() {
                        if let Some(pid) = vals.next() {
                            if target_pids.contains(&pid) {
                                if let Some(attr) = conn
                                    .get_window_attributes(win)
                                    .ok()
                                    .and_then(|c| c.reply().ok())
                                {
                                    if attr.map_state == MapState::VIEWABLE {
                                        return Some(win);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(tree) = conn.query_tree(win).ok().and_then(|c| c.reply().ok()) {
            stack.extend(tree.children);
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn apply_window_customization_blocking(spec: &WindowCustomizationSpec) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
        SendMessageW, SetWindowTextW, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, WM_SETICON,
    };

    struct FindCtx {
        target_pid: u32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut FindCtx);
        if IsWindowVisible(hwnd).as_bool() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == ctx.target_pid {
                ctx.found = Some(hwnd);
                return BOOL(0);
            }
        }
        BOOL(1)
    }

    let png_bytes: Option<Vec<u8>> = spec.icon_path.as_deref().and_then(|p| {
        let img = image::open(p).ok()?;
        let resized = img.resize_exact(64, 64, image::imageops::FilterType::Lanczos3);
        let mut cursor = std::io::Cursor::new(Vec::new());
        resized
            .write_to(&mut cursor, image::ImageFormat::Png)
            .ok()?;
        Some(cursor.into_inner())
    });

    let title_wide: Option<Vec<u16>> = spec.custom_title.as_deref().map(|t| {
        OsStr::new(t)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    });

    let mut found_hwnd: Option<HWND> = None;
    for _ in 0..120 {
        let mut ctx = FindCtx {
            target_pid: spec.pid,
            found: None,
        };
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut FindCtx as isize));
        }
        if let Some(hwnd) = ctx.found {
            found_hwnd = Some(hwnd);
            if let Some(ref w) = title_wide {
                unsafe {
                    let _ = SetWindowTextW(hwnd, windows::core::PCWSTR(w.as_ptr()));
                }
            }
            if let Some(ref png) = png_bytes {
                unsafe {
                    if let Ok(hicon) =
                        CreateIconFromResourceEx(png, true, 0x00030000, 64, 64, LR_DEFAULTCOLOR)
                    {
                        let _ = SendMessageW(
                            hwnd,
                            WM_SETICON,
                            WPARAM(ICON_BIG as usize),
                            LPARAM(hicon.0 as isize),
                        );
                        let _ = SendMessageW(
                            hwnd,
                            WM_SETICON,
                            WPARAM(ICON_SMALL as usize),
                            LPARAM(hicon.0 as isize),
                        );
                    }
                }
            }
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(350));
    }

    if let (Some(hwnd), Some(ref w)) = (found_hwnd, &title_wide) {
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            unsafe {
                let _ = SetWindowTextW(hwnd, windows::core::PCWSTR(w.as_ptr()));
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn apply_window_customization_blocking(_spec: &WindowCustomizationSpec) {
    debug!("Window customization is not supported on this OS; using default Minecraft window");
}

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
fn collect_windows_process_tree_pids(root_pid: u32) -> Vec<u32> {
    use std::collections::HashMap;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut pids = vec![root_pid];
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                children
                    .entry(entry.th32ParentProcessID)
                    .or_default()
                    .push(entry.th32ProcessID);
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);

        let mut idx = 0;
        while idx < pids.len() {
            let cur = pids[idx];
            idx += 1;
            if let Some(kids) = children.get(&cur) {
                for &kid in kids {
                    if !pids.contains(&kid) {
                        pids.push(kid);
                    }
                }
            }
        }
    }
    pids
}

#[cfg(target_os = "windows")]
fn encode_png_icon(img: &image::DynamicImage, size: u32) -> Option<Vec<u8>> {
    let resized = img.resize_exact(size, size, image::imageops::FilterType::Lanczos3);
    let mut cursor = std::io::Cursor::new(Vec::new());
    resized
        .write_to(&mut cursor, image::ImageFormat::Png)
        .ok()?;
    Some(cursor.into_inner())
}

#[cfg(target_os = "windows")]
fn apply_window_customization_blocking(spec: &WindowCustomizationSpec) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, DestroyIcon, EnumWindows, GetWindow, GetWindowLongW,
        GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible, SendMessageTimeoutW,
        SetWindowTextW, GWL_EXSTYLE, GW_OWNER, HICON, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR,
        SMTO_ABORTIFHUNG, WM_SETICON, WM_SETTEXT, WS_EX_TOOLWINDOW,
    };

    struct FindCtx<'a> {
        target_pids: &'a [u32],
        found: Option<HWND>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut FindCtx<'_>);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if !ctx.target_pids.contains(&pid) {
            return BOOL(1);
        }
        // Skip owned popups / tool windows / zero-sized hidden helper windows.
        let owner = GetWindow(hwnd, GW_OWNER).unwrap_or(HWND(std::ptr::null_mut()));
        if !owner.0.is_null() {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w < 100 || h < 100 {
                return BOOL(1);
            }
        }
        ctx.found = Some(hwnd);
        BOOL(0)
    }

    let decoded_img = spec.icon_path.as_deref().and_then(|p| image::open(p).ok());
    let icon_big_png = decoded_img.as_ref().and_then(|i| encode_png_icon(i, 32));
    let icon_small_png = decoded_img.as_ref().and_then(|i| encode_png_icon(i, 16));

    let hicon_big: Option<HICON> = icon_big_png.as_deref().and_then(|png| unsafe {
        CreateIconFromResourceEx(png, true, 0x00030000, 32, 32, LR_DEFAULTCOLOR).ok()
    });
    let hicon_small: Option<HICON> = icon_small_png.as_deref().and_then(|png| unsafe {
        CreateIconFromResourceEx(png, true, 0x00030000, 16, 16, LR_DEFAULTCOLOR).ok()
    });

    let title_wide: Option<Vec<u16>> = spec.custom_title.as_deref().map(|t| {
        OsStr::new(t)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    });

    let apply_once = |hwnd: HWND| {
        if let Some(ref w) = title_wide {
            unsafe {
                let mut res = 0usize;
                let sent = SendMessageTimeoutW(
                    hwnd,
                    WM_SETTEXT,
                    WPARAM(0),
                    LPARAM(w.as_ptr() as isize),
                    SMTO_ABORTIFHUNG,
                    1000,
                    Some(&mut res),
                );
                if sent.0 == 0 {
                    let _ = SetWindowTextW(hwnd, windows::core::PCWSTR(w.as_ptr()));
                }
            }
        }
        if let Some(hbig) = hicon_big {
            unsafe {
                let mut res = 0usize;
                let _ = SendMessageTimeoutW(
                    hwnd,
                    WM_SETICON,
                    WPARAM(ICON_BIG as usize),
                    LPARAM(hbig.0 as isize),
                    SMTO_ABORTIFHUNG,
                    1000,
                    Some(&mut res),
                );
            }
        }
        if let Some(hsmall) = hicon_small {
            unsafe {
                let mut res = 0usize;
                let _ = SendMessageTimeoutW(
                    hwnd,
                    WM_SETICON,
                    WPARAM(ICON_SMALL as usize),
                    LPARAM(hsmall.0 as isize),
                    SMTO_ABORTIFHUNG,
                    1000,
                    Some(&mut res),
                );
            }
        }
    };

    let mut found_hwnd: Option<HWND> = None;
    for _ in 0..150 {
        let pids = collect_windows_process_tree_pids(spec.pid);
        let mut ctx = FindCtx {
            target_pids: &pids,
            found: None,
        };
        unsafe {
            let _ = EnumWindows(
                Some(enum_proc),
                LPARAM(&mut ctx as *mut FindCtx<'_> as isize),
            );
        }
        if let Some(hwnd) = ctx.found {
            found_hwnd = Some(hwnd);
            apply_once(hwnd);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(350));
    }

    // Re-apply periodically while the window is initializing so Minecraft/GLFW
    // title and icon resets during startup are overridden reliably.
    if let Some(hwnd) = found_hwnd {
        for _ in 0..16 {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            let alive = unsafe { IsWindow(hwnd).as_bool() };
            if !alive {
                break;
            }
            apply_once(hwnd);
        }
        // Keep HICON handles alive until the Minecraft window actually closes so Windows
        // never loses the icon handle; check lazily and clean up once the window is gone.
        if hicon_big.is_some() || hicon_small.is_some() {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let alive = unsafe { IsWindow(hwnd).as_bool() };
                if !alive {
                    break;
                }
            }
        }
    }

    if let Some(h) = hicon_big {
        unsafe {
            let _ = DestroyIcon(h);
        }
    }
    if let Some(h) = hicon_small {
        unsafe {
            let _ = DestroyIcon(h);
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn apply_window_customization_blocking(_spec: &WindowCustomizationSpec) {
    debug!("Window customization is not supported on this OS; using default Minecraft window");
}

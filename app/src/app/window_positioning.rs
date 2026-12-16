use slint::winit_030::{WinitWindowAccessor, winit::window::UserAttentionType};
use std::cell::RefCell;
use std::collections::HashSet;

/// Área útil física (em pixels) de um monitor, excluindo barra de tarefas / painéis do sistema.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale_factor: f32,
}

thread_local! {
    /// Registra janelas principais já exibidas na sessão para não sobrescrever posições
    /// ajustadas pelo usuário (ex.: ao ocultar e reabrir a janela via "Hide Launcher").
    static POSITIONED_TOP_LEVEL: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
}

/// Retorna `true` em sessões Wayland nativas no Linux, onde o compositor controla
/// o posicionamento global das janelas pelo protocolo.
pub(super) fn is_wayland_session() -> bool {
    #[cfg(target_os = "linux")]
    {
        let on_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let forced_x11 = std::env::var("WINIT_UNIX_BACKEND")
            .map(|v| v.eq_ignore_ascii_case("x11"))
            .unwrap_or(false);
        on_wayland && !forced_x11
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Calcula a posição física centralizada dentro da área útil do monitor, sem jamais
/// empurrar janelas para fora da área visível (incluindo monitores com coordenadas negativas).
pub(super) fn compute_centered_in_work_area(
    area: WorkArea,
    window_width: i32,
    window_height: i32,
) -> (i32, i32) {
    let w = window_width.max(1);
    let h = window_height.max(1);
    let raw_x = area.x + (area.width - w) / 2;
    let raw_y = area.y + (area.height - h) / 2;
    clamp_to_work_area(raw_x, raw_y, w, h, area)
}

/// Calcula a posição física de uma janela filha centralizada sobre a janela pai,
/// restringindo o resultado à área útil do monitor da janela pai quando disponível.
pub(super) fn compute_centered_over_parent(
    parent_x: i32,
    parent_y: i32,
    parent_width: i32,
    parent_height: i32,
    child_width: i32,
    child_height: i32,
    work_area: Option<WorkArea>,
) -> (i32, i32) {
    let cw = child_width.max(1);
    let ch = child_height.max(1);
    let raw_x = parent_x + (parent_width - cw) / 2;
    let raw_y = parent_y + (parent_height - ch) / 2;
    match work_area {
        Some(area) => clamp_to_work_area(raw_x, raw_y, cw, ch, area),
        None => (raw_x, raw_y),
    }
}

pub(super) fn clamp_to_work_area(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    area: WorkArea,
) -> (i32, i32) {
    let max_x = area.x + (area.width - width).max(0);
    let max_y = area.y + (area.height - height).max(0);
    (x.clamp(area.x, max_x), y.clamp(area.y, max_y))
}

/// Centraliza uma janela de topo (`MainWindow`, `FirstRunSetupWindow`) na área útil do monitor
/// ativo ANTES de exibi-la (evitando saltos visuais), respeitando Wayland e posições já definidas.
pub(super) fn position_on_screen_before_show(
    win: &slint::Window,
    key: &'static str,
    logical_width: f32,
    logical_height: f32,
    saved_position: Option<(i32, i32)>,
) {
    if is_wayland_session() {
        return;
    }

    let already_positioned = POSITIONED_TOP_LEVEL.with(|set| set.borrow().contains(key));
    if already_positioned {
        return;
    }

    if let Some((sx, sy)) = saved_position
        && let Some(area) = query_work_area(Some((sx, sy)))
    {
        let scale = area.scale_factor.max(1.0);
        let pw = (logical_width * scale).round() as i32;
        let ph = (logical_height * scale).round() as i32;
        let (cx, cy) = clamp_to_work_area(sx, sy, pw, ph, area);
        win.set_position(slint::PhysicalPosition::new(cx, cy));
        POSITIONED_TOP_LEVEL.with(|set| {
            set.borrow_mut().insert(key);
        });
        return;
    }

    if let Some(area) = query_work_area(None) {
        let scale = area.scale_factor.max(1.0);
        // Inclui altura aproximada da barra de título nativa para centralizar o quadro externo.
        let frame_h_extra = (32.0 * scale).round() as i32;
        let pw = (logical_width * scale).round() as i32;
        let ph = (logical_height * scale).round() as i32 + frame_h_extra;
        let (x, y) = compute_centered_in_work_area(area, pw, ph);
        win.set_position(slint::PhysicalPosition::new(x, y));
        POSITIONED_TOP_LEVEL.with(|set| {
            set.borrow_mut().insert(key);
        });
    }
}

/// Adapta um tamanho lógico desejado `(desired_w, desired_h)` à área útil física do monitor
/// (considerando DPI e altura aproximada da barra de título nativa), garantindo que a janela
/// nunca abra maior do que o espaço visível da tela.
pub(super) fn fit_logical_size_to_work_area(
    desired_w: f32,
    desired_h: f32,
    work_area: Option<WorkArea>,
) -> (f32, f32) {
    let Some(area) = work_area else {
        return (desired_w, desired_h);
    };
    let scale = area.scale_factor.max(1.0);
    let avail_w = (area.width as f32 / scale - 24.0).max(320.0);
    // Reserva margem para barra de título nativa (~36px) + respiro vertical (~24px)
    let avail_h = (area.height as f32 / scale - 60.0).max(260.0);
    (desired_w.min(avail_w), desired_h.min(avail_h))
}

/// Updates native ownership independently of window position and modality.
pub(super) fn set_owner(window: &slint::Window, owner: Option<&slint::Window>) {
    if crate::NATIVE_POPUPS.get() == Some(&true) {
        crab_launcher::platform::desktop_bridge::set_window_owner(window, owner);
    }
}

/// Configures a dialog for presentation with its immediate owner.
pub(super) fn set_dialog_owner(window: &slint::Window, owner: Option<&slint::Window>) {
    set_owner(window, owner);
    if crate::NATIVE_POPUPS.get() == Some(&true) {
        use crab_launcher::platform::desktop_bridge::{WindowModality, set_window_modality};
        let modality = if owner.is_some() {
            WindowModality::WindowModal
        } else {
            WindowModality::NonModal
        };
        set_window_modality(window, modality);
    }
}

pub(super) fn position_modal_over_parent_before_show(
    child: &slint::Window,
    parent: &slint::Window,
    logical_width: f32,
    logical_height: f32,
) {
    set_dialog_owner(child, Some(parent));
    if !present_if_visible(child) {
        position_hidden_over_parent(child, parent, logical_width, logical_height);
    }
}

/// Centraliza uma janela secundária ou diálogo sobre a janela pai ANTES de exibi-la,
/// considerando DPI, múltiplos monitores e área útil do monitor da janela pai.
pub(super) fn position_over_parent_before_show(
    child: &slint::Window,
    parent: &slint::Window,
    fallback_logical_width: f32,
    fallback_logical_height: f32,
) {
    set_owner(child, Some(parent));
    if !present_if_visible(child) {
        position_hidden_over_parent(
            child,
            parent,
            fallback_logical_width,
            fallback_logical_height,
        );
    }
}

fn position_hidden_over_parent(
    child: &slint::Window,
    parent: &slint::Window,
    fallback_logical_width: f32,
    fallback_logical_height: f32,
) {
    super::window_sizes::restore(child);
    let current = child.size();
    if (current.width == 0 || current.height == 0)
        && fallback_logical_width > 0.0
        && fallback_logical_height > 0.0
    {
        child.set_size(slint::LogicalSize::new(
            fallback_logical_width,
            fallback_logical_height,
        ));
    }
    if crate::NATIVE_POPUPS.get() == Some(&true)
        && crab_launcher::platform::desktop_bridge::center_on_owner_before_show(child)
    {
        return;
    }
    if is_wayland_session() {
        return;
    }

    let (parent_x, parent_y, parent_w, parent_h, scale) = read_window_outer_rect(parent);
    let parent_center = (parent_x + parent_w / 2, parent_y + parent_h / 2);
    let work_area = query_work_area(Some(parent_center));

    // Garante que o tamanho inicial/restaurado caiba na área útil lógica do monitor ativo
    // (essencial em telas 720p/768p ou escalas 125%–200%).
    let current_size = child.size();
    let child_scale = if child.scale_factor() > 0.0 {
        child.scale_factor()
    } else {
        scale
    }
    .max(1.0);
    let desired_w = if current_size.width > 0 {
        current_size.width as f32 / child_scale
    } else {
        fallback_logical_width
    };
    let desired_h = if current_size.height > 0 {
        current_size.height as f32 / child_scale
    } else {
        fallback_logical_height
    };
    let (fitted_w, fitted_h) = fit_logical_size_to_work_area(desired_w, desired_h, work_area);
    if (fitted_w - desired_w).abs() > 0.5 || (fitted_h - desired_h).abs() > 0.5 {
        child.set_size(slint::LogicalSize::new(fitted_w, fitted_h));
    }

    let (child_w, child_h) = read_child_outer_size(child, fitted_w, fitted_h, scale);
    let (x, y) = compute_centered_over_parent(
        parent_x, parent_y, parent_w, parent_h, child_w, child_h, work_area,
    );
    child.set_position(slint::PhysicalPosition::new(x, y));
}

/// Posiciona a janela secundária centralizada sobre `parent` e a exibe imediatamente.
pub(super) fn show_centered_over(
    child: &slint::Window,
    parent: &slint::Window,
    logical_width: f32,
    logical_height: f32,
) {
    set_owner(child, Some(parent));
    show_positioned_over(child, parent, logical_width, logical_height);
}

pub(super) fn show_modal_over(
    child: &slint::Window,
    parent: &slint::Window,
    logical_width: f32,
    logical_height: f32,
) {
    set_dialog_owner(child, Some(parent));
    show_positioned_over(child, parent, logical_width, logical_height);
}

fn show_positioned_over(
    child: &slint::Window,
    parent: &slint::Window,
    logical_width: f32,
    logical_height: f32,
) {
    if present_if_visible(child) {
        return;
    }
    position_hidden_over_parent(child, parent, logical_width, logical_height);
    let _ = child.show();
    super::window_sizes::apply_min_size(child);
}

pub(super) fn present_if_visible(window: &slint::Window) -> bool {
    let visible = window.is_visible();
    window
        .with_winit_window(|native| {
            let minimized = native.is_minimized() == Some(true);
            if !visible && !minimized {
                return false;
            }
            if minimized {
                native.set_minimized(false);
            }
            if is_wayland_session() {
                native.request_user_attention(Some(UserAttentionType::Informational));
            } else {
                native.focus_window();
            }
            true
        })
        .unwrap_or(visible)
}

/// Posiciona a janela de topo centralizada no monitor ativo (quando ainda não posicionada) e a exibe.
pub(super) fn show_centered_on_screen(
    win: &slint::Window,
    key: &'static str,
    logical_width: f32,
    logical_height: f32,
    saved_position: Option<(i32, i32)>,
) {
    set_owner(win, None);
    if present_if_visible(win) {
        return;
    }
    super::window_sizes::restore(win);
    let (logical_width, logical_height) =
        super::window_sizes::saved_size(key).unwrap_or((logical_width, logical_height));
    let effective_pos = saved_position.or_else(|| super::window_sizes::saved_position(key));
    position_on_screen_before_show(win, key, logical_width, logical_height, effective_pos);
    let _ = win.show();
    super::window_sizes::apply_min_size(win);
}

fn read_window_outer_rect(win: &slint::Window) -> (i32, i32, i32, i32, f32) {
    let winit_rect = win.with_winit_window(|w| {
        let pos = w.outer_position().ok()?;
        let size = w.outer_size();
        let scale = w.scale_factor() as f32;
        if size.width > 0 && size.height > 0 {
            Some((
                pos.x,
                pos.y,
                size.width as i32,
                size.height as i32,
                scale.max(1.0),
            ))
        } else {
            None
        }
    });

    if let Some(Some(rect)) = winit_rect {
        return rect;
    }

    let pos = win.position();
    let size = win.size();
    let scale = win.scale_factor().max(1.0);
    let w = if size.width > 0 {
        size.width as i32
    } else {
        (1060.0 * scale).round() as i32
    };
    let h = if size.height > 0 {
        size.height as i32
    } else {
        (660.0 * scale).round() as i32
    };
    (pos.x, pos.y, w, h, scale)
}

fn read_child_outer_size(
    child: &slint::Window,
    fallback_logical_width: f32,
    fallback_logical_height: f32,
    parent_scale: f32,
) -> (i32, i32) {
    let winit_size = child.with_winit_window(|w| {
        let size = w.outer_size();
        if size.width > 0 && size.height > 0 {
            Some((size.width as i32, size.height as i32))
        } else {
            None
        }
    });
    if let Some(Some(size)) = winit_size {
        return size;
    }

    let size = child.size();
    let scale = if child.scale_factor() > 0.0 {
        child.scale_factor()
    } else {
        parent_scale
    }
    .max(1.0);

    let frame_h_extra = (32.0 * scale).round() as i32;
    let w = if size.width > 0 {
        size.width as i32
    } else {
        (fallback_logical_width * scale).round() as i32
    };
    let h = if size.height > 0 {
        size.height as i32 + frame_h_extra
    } else {
        (fallback_logical_height * scale).round() as i32 + frame_h_extra
    };
    (w, h)
}

/// Consulta a área útil do monitor que contém `target_point` (ou o monitor ativo do cursor/primário).
pub(super) fn query_work_area(target_point: Option<(i32, i32)>) -> Option<WorkArea> {
    #[cfg(target_os = "windows")]
    {
        windows_impl::query_work_area(target_point)
    }
    #[cfg(target_os = "linux")]
    {
        if is_wayland_session() {
            return None;
        }
        linux_x11_impl::query_work_area(target_point)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = target_point;
        None
    }
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use super::WorkArea;
    use std::ffi::c_void;

    const MONITOR_DEFAULTTOPRIMARY: u32 = 1;
    const MONITOR_DEFAULTTONEAREST: u32 = 2;
    const MDT_EFFECTIVE_DPI: u32 = 0;
    const LOGPIXELSX: i32 = 88;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct MonitorInfo {
        cb_size: u32,
        rc_monitor: Rect,
        rc_work: Rect,
        dw_flags: u32,
    }

    type HMonitor = *mut c_void;
    type HModule = *mut c_void;
    type Hdc = *mut c_void;
    type GetDpiForMonitorFn = unsafe extern "system" fn(HMonitor, u32, *mut u32, *mut u32) -> i32;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCursorPos(lp_point: *mut Point) -> i32;
        fn MonitorFromPoint(pt: Point, dw_flags: u32) -> HMonitor;
        fn GetMonitorInfoW(h_monitor: HMonitor, lpmi: *mut MonitorInfo) -> i32;
        fn GetDC(hwnd: *mut c_void) -> Hdc;
        fn ReleaseDC(hwnd: *mut c_void, hdc: Hdc) -> i32;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn GetDeviceCaps(hdc: Hdc, index: i32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const u8) -> HModule;
        fn GetProcAddress(h_module: HModule, lp_proc_name: *const u8) -> *const c_void;
    }

    pub(super) fn query_work_area(target_point: Option<(i32, i32)>) -> Option<WorkArea> {
        unsafe {
            let pt = match target_point {
                Some((x, y)) => Point { x, y },
                None => {
                    let mut cursor = Point { x: 0, y: 0 };
                    if GetCursorPos(&mut cursor) != 0 {
                        cursor
                    } else {
                        Point { x: 0, y: 0 }
                    }
                }
            };

            let mut monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            if monitor.is_null() {
                monitor = MonitorFromPoint(Point { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            }
            if monitor.is_null() {
                return None;
            }

            let mut info = MonitorInfo {
                cb_size: std::mem::size_of::<MonitorInfo>() as u32,
                rc_monitor: Rect::default(),
                rc_work: Rect::default(),
                dw_flags: 0,
            };
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }

            let width = (info.rc_work.right - info.rc_work.left).max(1);
            let height = (info.rc_work.bottom - info.rc_work.top).max(1);
            let scale_factor = query_monitor_scale_factor(monitor);

            Some(WorkArea {
                x: info.rc_work.left,
                y: info.rc_work.top,
                width,
                height,
                scale_factor,
            })
        }
    }

    unsafe fn query_monitor_scale_factor(monitor: HMonitor) -> f32 {
        // Resolve `GetDpiForMonitor` uma única vez em `shcore.dll` para evitar `LoadLibraryA`
        // repetido (e vazamento de handle) na thread principal ao abrir janelas secundárias.
        static GET_DPI_FOR_MONITOR: std::sync::OnceLock<Option<GetDpiForMonitorFn>> =
            std::sync::OnceLock::new();
        let func = *GET_DPI_FOR_MONITOR.get_or_init(|| unsafe {
            let shcore = LoadLibraryA(b"shcore.dll\0".as_ptr());
            if shcore.is_null() {
                return None;
            }
            let sym = GetProcAddress(shcore, b"GetDpiForMonitor\0".as_ptr());
            if sym.is_null() {
                return None;
            }
            Some(std::mem::transmute::<*const c_void, GetDpiForMonitorFn>(
                sym,
            ))
        });
        if let Some(func) = func {
            let mut dpi_x: u32 = 96;
            let mut dpi_y: u32 = 96;
            if unsafe { func(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } == 0
                && dpi_x >= 48
            {
                return (dpi_x as f32 / 96.0).max(1.0);
            }
        }

        let hdc = unsafe { GetDC(std::ptr::null_mut()) };
        if !hdc.is_null() {
            let dpi = unsafe { GetDeviceCaps(hdc, LOGPIXELSX) };
            let _ = unsafe { ReleaseDC(std::ptr::null_mut(), hdc) };
            if dpi >= 48 {
                return (dpi as f32 / 96.0).max(1.0);
            }
        }
        1.0
    }
}

#[cfg(target_os = "linux")]
mod linux_x11_impl {
    use super::WorkArea;
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::ConnectionExt as RandrExt;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};

    #[derive(Clone, Copy)]
    struct Rect {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    }

    impl Rect {
        fn contains(self, px: i32, py: i32) -> bool {
            px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
        }

        fn intersect(self, other: Rect) -> Option<Rect> {
            let x1 = self.x.max(other.x);
            let y1 = self.y.max(other.y);
            let x2 = (self.x + self.w).min(other.x + other.w);
            let y2 = (self.y + self.h).min(other.y + other.h);
            if x2 > x1 && y2 > y1 {
                Some(Rect {
                    x: x1,
                    y: y1,
                    w: x2 - x1,
                    h: y2 - y1,
                })
            } else {
                None
            }
        }
    }

    pub(super) fn query_work_area(target_point: Option<(i32, i32)>) -> Option<WorkArea> {
        let (conn, screen_num) = x11rb::connect(None).ok()?;
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;
        let scale_factor = detect_x11_scale_factor(&conn, root);

        let focus_point = target_point.or_else(|| {
            conn.query_pointer(root)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| (r.root_x as i32, r.root_y as i32))
        });

        let net_workarea = query_net_workarea(&conn, root);
        let monitors = query_randr_monitors(&conn, root);

        let chosen_monitor = if !monitors.is_empty() {
            focus_point
                .and_then(|(px, py)| monitors.iter().copied().find(|m| m.contains(px, py)))
                .or_else(|| monitors.first().copied())
        } else {
            None
        };

        let rect = match (chosen_monitor, net_workarea) {
            (Some(mon), Some(wa)) => mon.intersect(wa).unwrap_or(mon),
            (Some(mon), None) => mon,
            (None, Some(wa)) => wa,
            (None, None) => Rect {
                x: 0,
                y: 0,
                w: screen.width_in_pixels as i32,
                h: screen.height_in_pixels as i32,
            },
        };

        Some(WorkArea {
            x: rect.x,
            y: rect.y,
            width: rect.w.max(1),
            height: rect.h.max(1),
            scale_factor,
        })
    }

    fn query_net_workarea<C: Connection>(conn: &C, root: u32) -> Option<Rect> {
        let atom = conn
            .intern_atom(false, b"_NET_WORKAREA")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let reply = conn
            .get_property(false, root, atom, AtomEnum::CARDINAL, 0, 4)
            .ok()?
            .reply()
            .ok()?;
        let vals: Vec<u32> = reply.value32()?.take(4).collect();
        if vals.len() == 4 && vals[2] > 0 && vals[3] > 0 {
            Some(Rect {
                x: vals[0] as i32,
                y: vals[1] as i32,
                w: vals[2] as i32,
                h: vals[3] as i32,
            })
        } else {
            None
        }
    }

    fn query_randr_monitors<C: Connection>(conn: &C, root: u32) -> Vec<Rect> {
        let Ok(res_cookie) = conn.randr_get_screen_resources_current(root) else {
            return Vec::new();
        };
        let Ok(res) = res_cookie.reply() else {
            return Vec::new();
        };
        let primary_output = conn
            .randr_get_output_primary(root)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.output)
            .unwrap_or(0);

        let mut primary_rect = None;
        let mut others = Vec::new();

        for output in res.outputs {
            let Ok(out_info) = conn
                .randr_get_output_info(output, res.config_timestamp)
                .map(|c| c.reply())
            else {
                continue;
            };
            let Ok(out_info) = out_info else { continue };
            if out_info.crtc == 0 {
                continue;
            }
            let Ok(crtc_cookie) = conn.randr_get_crtc_info(out_info.crtc, res.config_timestamp)
            else {
                continue;
            };
            let Ok(crtc) = crtc_cookie.reply() else {
                continue;
            };
            if crtc.width == 0 || crtc.height == 0 {
                continue;
            }
            let rect = Rect {
                x: crtc.x as i32,
                y: crtc.y as i32,
                w: crtc.width as i32,
                h: crtc.height as i32,
            };
            if output == primary_output {
                primary_rect = Some(rect);
            } else {
                others.push(rect);
            }
        }

        let mut ordered = Vec::new();
        if let Some(p) = primary_rect {
            ordered.push(p);
        }
        ordered.extend(others);
        ordered
    }

    fn detect_x11_scale_factor<C: Connection>(conn: &C, root: u32) -> f32 {
        for var in ["SLINT_SCALE_FACTOR", "GDK_SCALE", "QT_SCALE_FACTOR"] {
            if let Ok(raw) = std::env::var(var)
                && let Ok(val) = raw.trim().parse::<f32>()
                && (0.5..=8.0).contains(&val)
            {
                return val;
            }
        }
        if let Ok(cookie) = conn.get_property(
            false,
            root,
            AtomEnum::RESOURCE_MANAGER,
            AtomEnum::STRING,
            0,
            16 * 1024,
        ) && let Ok(reply) = cookie.reply()
            && let Ok(text) = std::str::from_utf8(&reply.value)
        {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("Xft.dpi:")
                    && let Ok(dpi) = rest.trim().parse::<f32>()
                    && dpi >= 48.0
                {
                    return (dpi / 96.0).max(1.0);
                }
            }
        }
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centers_window_inside_standard_work_area_with_taskbar() {
        let area = WorkArea {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032, // 1080p menos barra de tarefas de 48px
            scale_factor: 1.0,
        };
        let (x, y) = compute_centered_in_work_area(area, 1060, 692);
        assert_eq!((x, y), (430, 170));
    }

    #[test]
    fn supports_negative_multimonitor_coordinates_without_clamping_to_zero() {
        let left_monitor = WorkArea {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1040,
            scale_factor: 1.0,
        };
        let (x, y) = compute_centered_in_work_area(left_monitor, 1060, 660);
        assert_eq!(x, -1920 + (1920 - 1060) / 2);
        assert_eq!(y, (1040 - 660) / 2);
        assert!(x < 0);
    }

    #[test]
    fn centers_dialog_over_parent_and_clamps_inside_work_area_on_hidpi() {
        let area = WorkArea {
            x: 0,
            y: 40, // painel superior de 40px
            width: 2560,
            height: 1400,
            scale_factor: 1.5,
        };
        // Janela pai perto da borda direita
        let (x, y) = compute_centered_over_parent(2200, 100, 600, 400, 900, 600, Some(area));
        assert_eq!(x, 2560 - 900);
        assert_eq!(y, 40);
    }

    #[test]
    fn oversized_window_clamps_to_top_left_of_work_area() {
        let area = WorkArea {
            x: 100,
            y: 50,
            width: 800,
            height: 600,
            scale_factor: 1.0,
        };
        let (x, y) = compute_centered_in_work_area(area, 1060, 720);
        assert_eq!((x, y), (100, 50));
    }

    #[test]
    fn fits_logical_window_size_to_compact_scaled_display() {
        // 1366x768 @ 125% DPI -> logical work area ~ 1092x582
        let area = WorkArea {
            x: 0,
            y: 0,
            width: 1366,
            height: 728,
            scale_factor: 1.25,
        };
        let (w, h) = fit_logical_size_to_work_area(880.0, 600.0, Some(area));
        assert_eq!(w, 880.0);
        assert!(
            (520.0..=523.0).contains(&h),
            "expected fitted height ~522.4, got {h}"
        );
    }
}

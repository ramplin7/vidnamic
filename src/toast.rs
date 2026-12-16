//! Aviso flotante (toast) en la esquina superior derecha del vídeo, con el
//! estilo oscuro de Windows 11 que usa RustyFiles: esquinas redondeadas,
//! fondo gris oscuro, botón de acento azul claro.
//!
//! Es una ventana emergente propiedad de la principal, así que siempre queda
//! encima del vídeo (también a pantalla completa) y se oculta al minimizar.

use std::cell::RefCell;
use std::ffi::c_void;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::win::wide;

const CLASS_NAME: &str = "VidnamicToast";
/// Mensaje que recibe la ventana principal cuando se pulsa un botón.
pub const WM_TOAST_ACTION: u32 = WM_APP + 10;
pub const ACTION_UPDATE: usize = 1;
const WM_MOUSELEAVE: u32 = 0x02A3;

// Medidas a 96 ppp.
const W: i32 = 380;
const H: i32 = 104;
const MARGIN: i32 = 16;

#[derive(Clone)]
pub enum State {
    /// Hay una versión nueva (etiqueta).
    Available(String),
    /// Descargando e instalando.
    Installing(String),
    /// Falló la actualización (mensaje).
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Button {
    Primary,
    Secondary,
}

struct Toast {
    hwnd: HWND,
    owner: HWND,
    state: State,
    hover: Option<Button>,
}

thread_local! {
    static TOAST: RefCell<Option<Toast>> = const { RefCell::new(None) };
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

fn scale(hwnd: HWND, v: i32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) } as i32;
    v * if dpi > 0 { dpi } else { 96 } / 96
}

fn texts(state: &State) -> (String, String, Option<&'static str>, &'static str) {
    let cur = crate::update::CURRENT;
    match state {
        State::Available(tag) => (
            "Nueva versión disponible".into(),
            format!("Vidnamic {tag} · tienes v{cur}"),
            Some("Actualizar"),
            "Más tarde",
        ),
        State::Installing(tag) => (
            format!("Instalando Vidnamic {tag}…"),
            "Se reabrirá en el mismo punto del vídeo".into(),
            None,
            "Ocultar",
        ),
        State::Failed(msg) => ("No se pudo actualizar".into(), msg.clone(), Some("Reintentar"), "Cerrar"),
    }
}

/// Rectángulos de los botones (en píxeles del cliente).
fn button_rects(hwnd: HWND, has_primary: bool) -> (Option<RECT>, RECT) {
    let s = |v| scale(hwnd, v);
    let (w, h) = (s(W), s(H));
    let (bh, y) = (s(30), h - s(16) - s(30));
    let secondary = RECT { left: w - s(16) - s(96), top: y, right: w - s(16), bottom: y + bh };
    let primary = has_primary.then(|| RECT {
        left: secondary.left - s(8) - s(110),
        top: y,
        right: secondary.left - s(8),
        bottom: y + bh,
    });
    (primary, secondary)
}

fn hit(hwnd: HWND, state: &State, x: i32, y: i32) -> Option<Button> {
    let has_primary = texts(state).2.is_some();
    let (p, s) = button_rects(hwnd, has_primary);
    let inside = |r: &RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    if p.as_ref().is_some_and(inside) {
        Some(Button::Primary)
    } else if inside(&s) {
        Some(Button::Secondary)
    } else {
        None
    }
}

fn register_class() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let class = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: GetModuleHandleW(std::ptr::null()),
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);
    });
}

/// Muestra el aviso (o cambia su contenido si ya está visible).
pub fn show(owner: HWND, state: State) {
    let existing = TOAST.with(|t| {
        let mut t = t.borrow_mut();
        match t.as_mut() {
            Some(toast) => {
                toast.state = state.clone();
                toast.hover = None;
                Some(toast.hwnd)
            }
            None => None,
        }
    });
    if let Some(hwnd) = existing {
        unsafe {
            InvalidateRect(hwnd, std::ptr::null(), 1);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        return;
    }

    register_class();
    let class = wide(CLASS_NAME);
    let empty = wide("");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            empty.as_ptr(),
            WS_POPUP,
            0,
            0,
            W,
            H,
            owner,
            std::ptr::null_mut(),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return;
    }
    unsafe {
        // Esquinas redondeadas con sombra (Windows 11) y modo oscuro.
        let round: i32 = DWMWCP_ROUND;
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &round as *const _ as *const c_void, 4);
        let dark: i32 = 1;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &dark as *const _ as *const c_void, 4);
    }
    TOAST.with(|t| *t.borrow_mut() = Some(Toast { hwnd, owner, state, hover: None }));
    reposition();
    unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
}

pub fn hide() {
    if let Some(hwnd) = TOAST.with(|t| t.borrow_mut().take().map(|t| t.hwnd)) {
        unsafe { DestroyWindow(hwnd) };
    }
}

pub fn current_state() -> Option<State> {
    TOAST.with(|t| t.borrow().as_ref().map(|t| t.state.clone()))
}

/// Coloca el aviso en la esquina superior derecha del área de vídeo.
pub fn reposition() {
    let Some((hwnd, owner)) = TOAST.with(|t| t.borrow().as_ref().map(|t| (t.hwnd, t.owner))) else {
        return;
    };
    unsafe {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(owner, &mut rc);
        let mut pt = POINT { x: rc.right, y: rc.top };
        ClientToScreen(owner, &mut pt);
        let (w, h, m) = (scale(owner, W), scale(owner, H), scale(owner, MARGIN));
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            pt.x - w - m,
            pt.y + m,
            w,
            h,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
        );
    }
}

fn font(hwnd: HWND, px: i32, weight: i32) -> HFONT {
    let face = wide("Segoe UI Variable Text");
    unsafe {
        CreateFontW(
            -scale(hwnd, px),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            DEFAULT_PITCH as u32,
            face.as_ptr(),
        )
    }
}

unsafe fn draw_text(hdc: HDC, text: &str, rc: &mut RECT, flags: u32) {
    let w = wide(text);
    DrawTextW(hdc, w.as_ptr(), -1, rc, flags);
}

unsafe fn paint(hwnd: HWND) {
    let Some((state, hover)) = TOAST.with(|t| t.borrow().as_ref().map(|t| (t.state.clone(), t.hover))) else {
        return;
    };
    let (title, subtitle, primary, secondary) = texts(&state);
    let s = |v| scale(hwnd, v);

    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut rc);

    let bg = CreateSolidBrush(rgb(43, 43, 43));
    FillRect(hdc, &rc, bg);
    DeleteObject(bg as _);

    // Franja de acento a la izquierda, como las notificaciones de Windows 11.
    let accent = CreateSolidBrush(rgb(96, 205, 255));
    let bar = RECT { left: 0, top: s(14), right: s(3), bottom: s(40) };
    FillRect(hdc, &bar, accent);
    DeleteObject(accent as _);

    SetBkMode(hdc, TRANSPARENT as _);
    let f_title = font(hwnd, 14, 600);
    let f_body = font(hwnd, 12, 400);

    let old = SelectObject(hdc, f_title as _);
    SetTextColor(hdc, rgb(255, 255, 255));
    let mut r = RECT { left: s(16), top: s(12), right: rc.right - s(16), bottom: s(34) };
    draw_text(hdc, &title, &mut r, DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

    SelectObject(hdc, f_body as _);
    SetTextColor(hdc, rgb(200, 200, 200));
    let mut r = RECT { left: s(16), top: s(34), right: rc.right - s(16), bottom: s(54) };
    draw_text(hdc, &subtitle, &mut r, DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

    let null_pen = GetStockObject(NULL_PEN);
    let old_pen = SelectObject(hdc, null_pen);
    let (p_rect, s_rect) = button_rects(hwnd, primary.is_some());
    let radius = s(8);
    let button = |r: RECT, label: &str, fill: COLORREF, text: COLORREF| {
        let b = CreateSolidBrush(fill);
        let ob = SelectObject(hdc, b as _);
        RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
        SelectObject(hdc, ob);
        DeleteObject(b as _);
        SetTextColor(hdc, text);
        let mut r = r;
        draw_text(hdc, label, &mut r, DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX);
    };
    if let (Some(r), Some(label)) = (p_rect, primary) {
        let fill = if hover == Some(Button::Primary) { rgb(86, 185, 230) } else { rgb(96, 205, 255) };
        button(r, label, fill, rgb(0, 0, 0));
    }
    let fill = if hover == Some(Button::Secondary) { rgb(70, 70, 70) } else { rgb(58, 58, 58) };
    button(s_rect, secondary, fill, rgb(255, 255, 255));

    SelectObject(hdc, old_pen);
    SelectObject(hdc, old);
    DeleteObject(f_title as _);
    DeleteObject(f_body as _);
    EndPaint(hwnd, &ps);
}

fn coords(lparam: LPARAM) -> (i32, i32) {
    ((lparam & 0xFFFF) as i16 as i32, ((lparam >> 16) & 0xFFFF) as i16 as i32)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE => {
            let (x, y) = coords(lparam);
            let changed = TOAST.with(|t| {
                let mut t = t.borrow_mut();
                let Some(toast) = t.as_mut() else { return false };
                let h = hit(hwnd, &toast.state, x, y);
                let changed = h != toast.hover;
                toast.hover = h;
                changed
            });
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut tme);
            if changed {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_MOUSELEAVE => {
            TOAST.with(|t| {
                if let Some(toast) = t.borrow_mut().as_mut() {
                    toast.hover = None;
                }
            });
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = coords(lparam);
            let Some((state, owner)) = TOAST.with(|t| t.borrow().as_ref().map(|t| (t.state.clone(), t.owner)))
            else {
                return 0;
            };
            match hit(hwnd, &state, x, y) {
                Some(Button::Primary) => {
                    PostMessageW(owner, WM_TOAST_ACTION, ACTION_UPDATE, 0);
                }
                Some(Button::Secondary) => hide(),
                None => {}
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

//! Ventana de Ajustes (Windows). El contenido y el dibujo están en
//! `settings_ui`; aquí solo hay ventana, ratón y pintar el resultado.
//!
//! Los cambios se aplican al momento: cada cambio se manda a la ventana
//! principal, que lo guarda en config.ini y lo aplica a la barra y a mpv.

use std::cell::RefCell;
use std::ffi::c_void;

use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::settings_ui::{self, Fonts, HitBox, Key, Part, Value, View};
use crate::theme::Theme;
use crate::ui::Font;
use crate::win::wide;

const CLASS_NAME: &str = "VidnamicSettings";

/// A la ventana principal: lparam = Box<Theme> con los ajustes nuevos.
pub const WM_SETTINGS_CHANGED: u32 = WM_APP + 40;
/// A la ventana principal: wparam = acción.
pub const WM_SETTINGS_ACTION: u32 = WM_APP + 41;
pub const ACTION_CHECK_UPDATES: usize = 1;
pub const ACTION_OPEN_CONFIG: usize = 2;
pub const ACTION_MAKE_DEFAULT: usize = 3;
const WM_MOUSELEAVE: u32 = 0x02A3;

struct Settings {
    hwnd: HWND,
    owner: HWND,
    theme: Theme,
    regular: Font,
    bold: Font,
    section: usize,
    scroll: f32,
    content_h: f32,
    hover: Option<(Option<Key>, Part)>,
    drag: Option<HitBox>,
    hits: Vec<HitBox>,
    status: String,
}

thread_local! {
    static SETTINGS: RefCell<Option<Settings>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Settings) -> R) -> Option<R> {
    SETTINGS.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

fn scale_of(hwnd: HWND) -> f32 {
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => 1.0,
        d => d as f32 / 96.0,
    }
}

/// Abre la ventana (o la trae al frente si ya está abierta).
pub fn open(owner: HWND, theme: Theme) {
    if let Some(hwnd) = with(|s| s.hwnd) {
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
        return;
    }
    let (Some(regular), Some(bold)) = (Font::load_system(), Font::load_system_bold()) else { return };
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let class = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: LoadIconW(hinstance, 1 as _),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);
        let s = scale_of(owner);
        let title = wide("Ajustes de Vidnamic");
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (920.0 * s) as i32,
            (680.0 * s) as i32,
            owner,
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        let dark: i32 = 1;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &dark as *const _ as *const c_void, 4);
        // Fondo Mica de Windows 11 en la barra de título.
        let backdrop: i32 = 2; // DWMSBT_MAINWINDOW
        DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE as u32, &backdrop as *const _ as *const c_void, 4);
        SETTINGS.with(|st| {
            *st.borrow_mut() = Some(Settings {
                hwnd,
                owner,
                theme,
                regular,
                bold,
                section: 0,
                scroll: 0.0,
                content_h: 0.0,
                hover: None,
                drag: None,
                hits: Vec::new(),
                status: "Al día".into(),
            })
        });
        ShowWindow(hwnd, SW_SHOWNORMAL);
    }
}

/// Mensaje de estado de las actualizaciones (lo muestra la sección).
pub fn set_status(text: &str) {
    with(|s| {
        s.status = text.into();
        unsafe { InvalidateRect(s.hwnd, std::ptr::null(), 0) };
    });
}

/// La configuración ha cambiado por otra vía (menú, config.ini).
pub fn set_theme(theme: &Theme) {
    with(|s| {
        if &s.theme != theme {
            s.theme = theme.clone();
            unsafe { InvalidateRect(s.hwnd, std::ptr::null(), 0) };
        }
    });
}

impl Settings {
    fn change(&mut self, key: Key, v: Value) {
        match key {
            Key::CheckUpdates => {
                self.status = "Buscando…".into();
                unsafe { PostMessageW(self.owner, WM_SETTINGS_ACTION, ACTION_CHECK_UPDATES, 0) };
            }
            Key::OpenConfig => unsafe {
                PostMessageW(self.owner, WM_SETTINGS_ACTION, ACTION_OPEN_CONFIG, 0);
            },
            Key::MakeDefault => unsafe {
                PostMessageW(self.owner, WM_SETTINGS_ACTION, ACTION_MAKE_DEFAULT, 0);
            },
            _ => {
                let n = settings_ui::apply(&self.theme, key, v);
                if n == self.theme {
                    return;
                }
                self.theme = n.clone();
                let ptr = Box::into_raw(Box::new(n)) as LPARAM;
                if unsafe { PostMessageW(self.owner, WM_SETTINGS_CHANGED, 0, ptr) } == 0 {
                    drop(unsafe { Box::from_raw(ptr as *mut Theme) });
                }
            }
        }
        self.invalidate();
    }

    fn invalidate(&self) {
        unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 0) };
    }

    fn hit(&self, x: f32, y: f32) -> Option<HitBox> {
        self.hits.iter().rev().find(|h| h.contains(x, y)).copied()
    }

    unsafe fn paint(&mut self) {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(self.hwnd, &mut ps);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(self.hwnd, &mut rc);
        let (w, h) = ((rc.right - rc.left).max(1) as u32, (rc.bottom - rc.top).max(1) as u32);
        if let Some(mut pm) = Pixmap::new(w, h) {
            let view = View {
                theme: &self.theme,
                section: self.section,
                scroll: self.scroll,
                hover: self.hover,
                scale: scale_of(self.hwnd),
                version: crate::update::CURRENT,
                status: &self.status,
            };
            let (hits, content_h) = settings_ui::render(&mut pm, &view, &Fonts { regular: &self.regular, bold: &self.bold });
            self.hits = hits;
            self.content_h = content_h;
            // RGBA -> BGRA (sin transparencias: alfa 255).
            let mut bgra = pm.take();
            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w as i32;
            bi.bmiHeader.biHeight = -(h as i32);
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB;
            SetDIBitsToDevice(hdc, 0, 0, w, h, 0, 0, 0, h, bgra.as_ptr() as *const c_void, &bi, DIB_RGB_COLORS);
        }
        EndPaint(self.hwnd, &ps);
    }

    fn scroll_by(&mut self, dy: f32) {
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(self.hwnd, &mut rc) };
        let max = (self.content_h - rc.bottom as f32).max(0.0);
        let n = (self.scroll + dy).clamp(0.0, max);
        if n != self.scroll {
            self.scroll = n;
            self.invalidate();
        }
    }
}

fn coords(lparam: LPARAM) -> (f32, f32) {
    ((lparam & 0xFFFF) as i16 as f32, ((lparam >> 16) & 0xFFFF) as i16 as f32)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            if with(|s| s.paint()).is_none() {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            with(|s| {
                s.scroll_by(0.0);
                s.invalidate();
            });
            0
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(lparam as *mut MINMAXINFO);
            let s = scale_of(hwnd);
            info.ptMinTrackSize = POINT { x: (720.0 * s) as i32, y: (480.0 * s) as i32 };
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = coords(lparam);
            with(|s| {
                if let Some(d) = s.drag {
                    if let (Some(key), Some(v)) = (d.key, d.slider_value(x)) {
                        s.change(key, Value::Number(v));
                    }
                    return;
                }
                let hover = s.hit(x, y).map(|h| (h.key, h.part));
                if hover != s.hover {
                    s.hover = hover;
                    s.invalidate();
                }
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
            });
            0
        }
        WM_MOUSELEAVE => {
            with(|s| {
                if s.hover.take().is_some() {
                    s.invalidate();
                }
            });
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = coords(lparam);
            with(|s| {
                let Some(h) = s.hit(x, y) else { return };
                match (h.part, h.key) {
                    (Part::Nav(i), _) => {
                        s.section = i;
                        s.scroll = 0.0;
                        s.invalidate();
                    }
                    (Part::Slider { .. }, Some(key)) => {
                        s.drag = Some(h);
                        SetCapture(hwnd);
                        s.change(key, h.click_value(x));
                    }
                    (_, Some(key)) => s.change(key, h.click_value(x)),
                    _ => {}
                }
            });
            0
        }
        WM_LBUTTONUP => {
            with(|s| {
                if s.drag.take().is_some() {
                    ReleaseCapture();
                }
            });
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as i16 as f32;
            with(|s| s.scroll_by(-delta / 120.0 * 60.0 * scale_of(hwnd)));
            0
        }
        WM_KEYDOWN if wparam == VK_ESCAPE as usize => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            SETTINGS.with(|s| s.borrow_mut().take());
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

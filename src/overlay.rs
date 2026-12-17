//! Ventana de la barra de controles.
//!
//! Es una ventana emergente "layered" (transparencia por píxel) propiedad de
//! la principal y pegada a la parte de abajo del vídeo. El vídeo sigue yendo
//! por la vía más rápida (mpv → D3D11 en su propia ventana) y la barra se
//! compone encima con DWM, así que dibujar la barra nunca frena el vídeo.
//!
//! - Solo se redibuja cuando cambia algo visible (ver `ui::Snapshot`).
//! - Aparecer/ocultar anima solo la opacidad y la posición de la ventana, sin
//!   volver a pintar ni un píxel.
//! - La fuente se carga en un hilo aparte al arrancar.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use tiny_skia::Pixmap;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::theme::Theme;
use crate::preview;
use crate::ui::{self, Font, Hit, Layout, PlayerState, Pointer, Snapshot, Thumb};
use crate::win::wide;

const CLASS_NAME: &str = "VidnamicControls";

/// Mensaje a la ventana principal: wparam = acción, lparam = valor.
pub const WM_OVERLAY_ACTION: u32 = WM_APP + 20;
pub const ACT_TOGGLE_PAUSE: usize = 1;
/// lparam = milisegundos.
pub const ACT_SEEK_FAST: usize = 2;
/// lparam = milisegundos.
pub const ACT_SEEK_EXACT: usize = 3;
/// lparam = volumen 0..=100.
pub const ACT_VOLUME: usize = 4;
pub const ACT_TOGGLE_MUTE: usize = 5;
pub const ACT_CYCLE_SUB: usize = 6;
pub const ACT_MENU: usize = 7;
pub const ACT_FULLSCREEN: usize = 8;
/// lparam = paso de volumen (+/-).
pub const ACT_VOLUME_STEP: usize = 9;
pub const ACT_FRAME_BACK: usize = 10;
pub const ACT_FRAME_FORWARD: usize = 11;
pub const ACT_PREV_VIDEO: usize = 12;
pub const ACT_NEXT_VIDEO: usize = 13;

const WM_FONT_READY: u32 = WM_APP + 21;
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_POLL: usize = 1;
const TIMER_ANIM: usize = 2;
const POLL_MS: u32 = 50;
const ANIM_FRAME_MS: u32 = 8;
/// Desplazamiento vertical de la animación (px a 100 %).
const SLIDE: f32 = 10.0;

struct Overlay {
    hwnd: HWND,
    owner: HWND,
    theme: Theme,
    font: Option<Font>,
    state: PlayerState,
    pointer: Pointer,
    idle: bool,
    layout: Option<Layout>,
    snapshot: Option<Snapshot>,
    pixmap: Option<Pixmap>,
    /// Fondo ya pintado (sombra y panel): se copia en cada repintado.
    base: Option<Pixmap>,
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u8,
    bitmap_size: (u32, u32),
    origin: (i32, i32),
    // Animación.
    shown: bool,
    alpha: f32,
    anim_from: f32,
    anim_start: Option<Instant>,
    /// Último movimiento del ratón dentro del vídeo.
    last_mouse: Instant,
    /// Última vez que se pidió enseñar la barra sin ratón (teclado, pausa…).
    last_poke: Option<Instant>,
    /// Desde cuándo ya no hace falta la barra (para un pequeño margen).
    unwanted_since: Option<Instant>,
    last_cursor: POINT,
    /// Cursor oculto en este punto (vuelve en cuanto se mueve).
    cursor_hidden_at: Option<POINT>,
    // Vista previa.
    thumb: Option<Thumb>,
    thumb_generation: u64,
    thumb_requested: f64,
    /// Tira precargada: (segundo, imagen, id), ordenada por segundo.
    story: Vec<(f64, Rc<Pixmap>, u64)>,
    /// Último fotograma pedido por el ratón: (segundo, imagen, id).
    live: Option<(f64, Rc<Pixmap>, u64)>,
    /// Segundo bajo el ratón en la barra de progreso.
    hover_t: Option<f64>,
    /// Tras soltar la barra, a dónde se ha saltado (para no "rebotar" al
    /// tiempo anterior mientras mpv llega al fotograma).
    seek_hold: Option<(f64, Instant)>,
}

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Overlay) -> R) -> Option<R> {
    OVERLAY.with(|o| o.try_borrow_mut().ok().and_then(|mut o| o.as_mut().map(f)))
}

fn scale_of(hwnd: HWND) -> f32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        dpi as f32 / 96.0
    }
}

pub fn create(owner: HWND, theme: Theme) {
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let class = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);
        let empty = wide("");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            empty.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            owner,
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        OVERLAY.with(|o| {
            *o.borrow_mut() = Some(Overlay {
                hwnd,
                owner,
                theme,
                font: None,
                state: PlayerState { volume: 100.0, ..Default::default() },
                pointer: Pointer::default(),
                idle: true,
                layout: None,
                snapshot: None,
                pixmap: None,
                base: None,
                dc,
                bitmap: std::ptr::null_mut(),
                bits: std::ptr::null_mut(),
                bitmap_size: (0, 0),
                origin: (0, 0),
                shown: false,
                alpha: 0.0,
                anim_from: 0.0,
                anim_start: None,
                last_mouse: Instant::now(),
                last_poke: None,
                unwanted_since: None,
                last_cursor: POINT { x: 0, y: 0 },
                cursor_hidden_at: None,
                thumb: None,
                thumb_generation: 0,
                thumb_requested: -1.0,
                story: Vec::new(),
                live: None,
                hover_t: None,
                seek_hold: None,
            })
        });
        SetTimer(hwnd, TIMER_POLL, POLL_MS, None);
        preview::set_target(hwnd);

        // La fuente (unos cientos de KB) se lee fuera del hilo de la interfaz.
        let target = hwnd as isize;
        std::thread::spawn(move || {
            if let Some(font) = Font::load_system() {
                let ptr = Box::into_raw(Box::new(font)) as LPARAM;
                if PostMessageW(target as HWND, WM_FONT_READY, 0, ptr) == 0 {
                    drop(Box::from_raw(ptr as *mut Font));
                }
            }
        });
    }
}

pub fn destroy() {
    if let Some(o) = OVERLAY.with(|o| o.borrow_mut().take()) {
        unsafe {
            DestroyWindow(o.hwnd);
            if !o.bitmap.is_null() {
                DeleteObject(o.bitmap as _);
            }
            DeleteDC(o.dc);
        }
    }
}

/// Cambia el estado mostrado; redibuja solo si cambia algo visible.
pub fn update_state(f: impl FnOnce(&mut PlayerState)) {
    with(|o| {
        f(&mut o.state);
        o.redraw(false);
    });
}

/// Tiempo de reproducción que llega de mpv. Mientras arrastras (y justo
/// después de soltar) manda la posición del ratón, así la barra no parpadea.
pub fn set_time(t: f64) {
    with(|o| {
        if o.pointer.dragging == Some(Hit::Seek) {
            return;
        }
        if let Some((target, since)) = o.seek_hold {
            if (t - target).abs() > 0.25 && since.elapsed() < Duration::from_millis(1500) {
                return;
            }
            o.seek_hold = None;
        }
        o.state.time = t;
        o.redraw(false);
    });
}

/// El archivo ha cambiado: la miniatura anterior ya no vale.
pub fn reset_preview() {
    with(|o| {
        o.thumb = None;
        o.thumb_requested = -1.0;
        o.story.clear();
        o.live = None;
    });
}

/// Enseña la barra un momento (por ejemplo, al pausar o saltar con el teclado).
pub fn poke() {
    with(|o| {
        o.last_poke = Some(Instant::now());
        o.unwanted_since = None;
        o.set_shown(true);
    });
}

/// El ratón se ha movido sobre el vídeo: responder ya, sin esperar al sondeo.
pub fn mouse_activity() {
    with(|o| o.poll());
}

/// ¿Hay que ocultar el cursor? (el ratón lleva quieto un rato sobre el vídeo).
pub fn cursor_hidden() -> bool {
    with(|o| {
        let mut pt = POINT { x: 0, y: 0 };
        unsafe { GetCursorPos(&mut pt) };
        o.cursor_hidden_at.is_some_and(|h| h.x == pt.x && h.y == pt.y)
    })
    .unwrap_or(false)
}

pub fn set_idle(idle: bool) {
    with(|o| {
        o.idle = idle;
        if idle {
            o.set_shown(false);
        }
    });
}

pub fn set_theme(theme: Theme) {
    with(|o| {
        if o.theme != theme {
            o.theme = theme;
            o.layout = None;
            o.redraw(true);
        }
    });
}

pub fn theme() -> Option<Theme> {
    with(|o| o.theme.clone())
}

/// La ventana principal se ha movido o ha cambiado de tamaño (incluido entrar
/// o salir de pantalla completa).
pub fn reposition() {
    with(|o| {
        o.layout = None;
        if o.shown {
            o.raise_if_active();
        }
        o.redraw(true);
    });
}

impl Overlay {
    /// Sube la barra por encima del vídeo solo si el reproductor es la
    /// ventana activa: así nunca tapa Ajustes ni otras aplicaciones.
    fn raise_if_active(&self) {
        unsafe {
            if GetForegroundWindow() != self.owner {
                return;
            }
            SetWindowPos(
                self.hwnd,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }

    fn post(&self, action: usize, value: isize) {
        unsafe { PostMessageW(self.owner, WM_OVERLAY_ACTION, action, value) };
    }

    fn owner_client_screen(&self) -> RECT {
        unsafe {
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(self.owner, &mut rc);
            let mut tl = POINT { x: rc.left, y: rc.top };
            let mut br = POINT { x: rc.right, y: rc.bottom };
            ClientToScreen(self.owner, &mut tl);
            ClientToScreen(self.owner, &mut br);
            RECT { left: tl.x, top: tl.y, right: br.x, bottom: br.y }
        }
    }

    fn ensure_layout(&mut self) -> bool {
        if self.layout.is_some() {
            return true;
        }
        let rc = self.owner_client_screen();
        let width = (rc.right - rc.left).max(0) as u32;
        if width < 50 {
            return false;
        }
        let l = ui::layout(&self.theme, width, scale_of(self.owner));
        self.origin = (rc.left, rc.bottom - l.height as i32);
        if self.bitmap_size != (l.width, l.height) {
            self.alloc_bitmap(l.width, l.height);
        }
        self.pixmap = Pixmap::new(l.width, l.height);
        self.base = Pixmap::new(l.width, l.height).map(|mut b| {
            ui::render_base(&mut b, &self.theme, &l);
            b
        });
        // Las miniaturas se generan justo al tamaño en que se ven: siempre
        // nítidas y todas con la misma calidad.
        if preview::set_box(ui::thumb_box(&self.theme, &l)) {
            self.story.clear();
            self.live = None;
            self.thumb = None;
            self.thumb_requested = -1.0;
        }
        self.snapshot = None;
        self.layout = Some(l);
        true
    }

    fn alloc_bitmap(&mut self, w: u32, h: u32) {
        unsafe {
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap as _);
            }
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w as i32;
            bi.bmiHeader.biHeight = -(h as i32); // de arriba abajo
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB;
            let mut bits: *mut c_void_ptr = std::ptr::null_mut();
            let bmp = CreateDIBSection(self.dc, &bi, DIB_RGB_COLORS, &mut bits as *mut _ as *mut _, std::ptr::null_mut(), 0);
            self.bitmap = bmp;
            self.bits = bits as *mut u8;
            self.bitmap_size = if bmp.is_null() { (0, 0) } else { (w, h) };
            if !bmp.is_null() {
                SelectObject(self.dc, bmp as _);
            }
        }
    }

    /// Vuelve a pintar si hace falta y sube el resultado a la ventana.
    fn redraw(&mut self, force: bool) {
        if !self.shown && self.alpha <= 0.0 {
            // Invisible: no gastar nada; se pintará al aparecer.
            self.snapshot = None;
            return;
        }
        if !self.ensure_layout() {
            return;
        }
        let l = self.layout.as_ref().unwrap();
        let snap = ui::snapshot(&self.theme, l, &self.state, &self.pointer, self.thumb.as_ref());
        if !force && self.snapshot.as_ref() == Some(&snap) {
            return;
        }
        let Some(pm) = self.pixmap.as_mut() else { return };
        match self.base.as_ref() {
            Some(base) => {
                pm.data_mut().copy_from_slice(base.data());
                ui::render_content(pm, &self.theme, l, &self.state, &self.pointer, self.font.as_ref(), self.thumb.as_ref());
            }
            None => ui::render(pm, &self.theme, l, &self.state, &self.pointer, self.font.as_ref(), self.thumb.as_ref()),
        }
        // RGBA premultiplicado (tiny-skia) -> BGRA premultiplicado (GDI).
        if !self.bits.is_null() {
            let dst = unsafe { std::slice::from_raw_parts_mut(self.bits, pm.data().len()) };
            for (d, s) in dst.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = s[3];
            }
        }
        self.snapshot = Some(snap);
        self.present(true);
    }

    /// Sube la imagen (o solo la opacidad/posición si `content` es falso).
    fn present(&self, content: bool) {
        let Some(l) = self.layout.as_ref() else { return };
        let eased = ease_out(self.alpha);
        let slide = ((1.0 - eased) * SLIDE * scale_of(self.owner)) as i32;
        let dst = POINT { x: self.origin.0, y: self.origin.1 + slide };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (eased * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            if content {
                let size = SIZE { cx: l.width as i32, cy: l.height as i32 };
                let src = POINT { x: 0, y: 0 };
                UpdateLayeredWindow(self.hwnd, std::ptr::null_mut(), &dst, &size, self.dc, &src, 0, &blend, ULW_ALPHA);
            } else {
                UpdateLayeredWindow(
                    self.hwnd,
                    std::ptr::null_mut(),
                    &dst,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    &blend,
                    ULW_ALPHA,
                );
            }
        }
    }

    fn set_shown(&mut self, shown: bool) {
        let shown = shown && !self.idle;
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        if shown {
            self.redraw(true);
            unsafe {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.raise_if_active();
            }
        }
        if self.theme.animation_ms == 0 {
            self.alpha = if shown { 1.0 } else { 0.0 };
            self.finish_anim();
        } else {
            self.anim_from = self.alpha;
            self.anim_start = Some(Instant::now());
            unsafe { SetTimer(self.hwnd, TIMER_ANIM, ANIM_FRAME_MS, None) };
        }
    }

    fn step_anim(&mut self) {
        let Some(start) = self.anim_start else { return };
        let target = if self.shown { 1.0 } else { 0.0 };
        let total = self.theme.animation_ms.max(1) as f32;
        let t = (start.elapsed().as_secs_f32() * 1000.0 / total).min(1.0);
        self.alpha = self.anim_from + (target - self.anim_from) * t;
        if t >= 1.0 {
            self.finish_anim();
        } else {
            self.present(false);
        }
    }

    fn finish_anim(&mut self) {
        self.anim_start = None;
        unsafe { KillTimer(self.hwnd, TIMER_ANIM) };
        if self.shown {
            self.present(false);
        } else {
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            self.pointer = Pointer::default();
            self.snapshot = None;
        }
    }

    /// Cada 50 ms (y en cada movimiento del ratón): decide si la barra y el
    /// cursor se ven, como en los reproductores de escritorio habituales:
    ///
    /// - Normal: mover el ratón la enseña; se oculta tras `hide_after_ms` sin
    ///   moverlo o al salir de la ventana.
    /// - "Al bajar el ratón": solo la franja de la barra la enseña, y se
    ///   queda mientras el ratón esté ahí (aunque esté quieto).
    /// - Nunca se oculta con el ratón encima ni mientras arrastras, ni en
    ///   pausa si así está configurado.
    fn poll(&mut self) {
        let now = Instant::now();
        let mut pt = POINT { x: 0, y: 0 };
        unsafe { GetCursorPos(&mut pt) };
        let rc = self.owner_client_screen();
        // Dentro del vídeo y sin otra ventana encima (Ajustes, otra app…).
        let inside = pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom && {
            let top = unsafe { GetAncestor(WindowFromPoint(pt), GA_ROOT) };
            top == self.owner || top == self.hwnd
        };
        let moved = pt.x != self.last_cursor.x || pt.y != self.last_cursor.y;
        self.last_cursor = pt;
        if moved {
            self.cursor_hidden_at = None;
            if inside {
                self.last_mouse = now;
            }
        }
        let minimized = unsafe { IsIconic(self.owner) } != 0;
        let hide_after = Duration::from_millis(self.theme.hide_after_ms.max(300) as u64);
        let dragging = self.pointer.dragging.is_some();
        let over_bar = self.pointer.hover.is_some() || dragging;
        let paused_keep = self.state.paused && self.theme.keep_visible_paused;
        let poked = self.last_poke.is_some_and(|t| t.elapsed() < hide_after);
        let mouse = if self.theme.reveal_bottom {
            let s = scale_of(self.owner);
            let reach = self.layout.as_ref().map(|l| l.panel_reach()).unwrap_or(110.0 * s);
            inside && pt.y as f32 >= rc.bottom as f32 - reach - 24.0 * s
        } else {
            inside && self.last_mouse.elapsed() < hide_after
        };
        let want = !minimized && (dragging || over_bar || paused_keep || poked || mouse);
        if want {
            self.unwanted_since = None;
            self.set_shown(true);
        } else if self.shown {
            // Al salir de la franja, un margen corto para que no parpadee al rozar el borde.
            let grace = if self.theme.reveal_bottom && inside { 350 } else { 0 };
            let since = *self.unwanted_since.get_or_insert(now);
            if since.elapsed() >= Duration::from_millis(grace) {
                self.set_shown(false);
            }
        }
        // Cursor: se oculta con el ratón quieto sobre el vídeo en reproducción.
        let hide_cursor = inside
            && !self.idle
            && !self.state.paused
            && !over_bar
            && !minimized
            && self.last_mouse.elapsed() >= hide_after
            && unsafe { GetAncestor(WindowFromPoint(pt), GA_ROOT) } == self.owner;
        if hide_cursor && self.cursor_hidden_at.is_none() {
            self.cursor_hidden_at = Some(pt);
            unsafe { SetCursor(std::ptr::null_mut()) };
        }
    }

    fn mouse_move(&mut self, x: f32, y: f32) {
        let Some(l) = self.layout.as_ref() else { return };
        let hover = ui::hit_test(l, x, y);
        let t = ui::seek_fraction(l, x) * self.state.duration;
        let step = (self.state.duration / l.width.max(1) as f64).max(0.25);
        let vol = (ui::volume_fraction(l, x) * 100.0).round();
        self.last_mouse = Instant::now();
        self.pointer.hover = hover;
        self.pointer.x = Some(x);
        if self.theme.thumbnails
            && self.state.duration > 0.0
            && (hover == Some(Hit::Seek) || self.pointer.dragging == Some(Hit::Seek))
        {
            self.hover_t = Some(t);
            // Al instante, la miniatura más cercana que ya tengamos.
            self.pick_thumb();
            // Y pedir la del punto exacto (no si apenas se ha movido).
            if (t - self.thumb_requested).abs() >= step {
                self.thumb_requested = t;
                preview::request(t);
            }
        } else {
            self.hover_t = None;
        }
        match self.pointer.dragging {
            Some(Hit::Seek) => {
                let ms = self.seek_ms(x);
                self.state.time = ms as f64 / 1000.0;
                self.post(ACT_SEEK_FAST, ms);
            }
            Some(Hit::Volume) => {
                let v = vol;
                self.state.volume = v;
                self.state.muted = false;
                self.post(ACT_VOLUME, v as isize);
            }
            _ => {}
        }
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.hwnd,
            dwHoverTime: 0,
        };
        unsafe { TrackMouseEvent(&mut tme) };
        self.redraw(false);
    }

    /// Elige qué miniatura enseñar para el punto bajo el ratón: la pedida
    /// (si es de ese punto) o la más cercana de la tira. Cambiar de una a otra
    /// solo cambia un puntero: no se decodifica ni se copia nada.
    fn pick_thumb(&mut self) {
        let Some(t) = self.hover_t else { return };
        let dur = self.state.duration.max(1.0);
        // Distancia entre miniaturas de la tira (lo que se considera "cerca").
        let spacing = if self.story.len() > 1 { dur / self.story.len() as f64 } else { dur };
        let live_near = self.live.as_ref().filter(|(lt, _, _)| (lt - t).abs() <= (spacing / 2.0).max(0.6));
        let nearest = if self.story.is_empty() {
            None
        } else {
            let i = self.story.partition_point(|(st, _, _)| *st < t);
            let a = i.checked_sub(1).map(|j| &self.story[j]);
            let b = self.story.get(i);
            match (a, b) {
                (Some(a), Some(b)) => Some(if (t - a.0).abs() <= (b.0 - t).abs() { a } else { b }),
                (a, b) => a.or(b),
            }
        };
        // La pedida gana si está igual o más cerca que la de la tira.
        let choice = match (live_near, nearest) {
            (Some(l), Some(n)) => Some(if (l.0 - t).abs() <= (n.0 - t).abs() + 0.05 { l } else { n }),
            (l, n) => l.or(n).or(self.live.as_ref()),
        };
        if let Some((_, pm, id)) = choice {
            if self.thumb.as_ref().map(|th| th.generation) != Some(*id) {
                self.thumb = Some(Thumb { pixmap: pm.clone(), generation: *id });
            }
        }
    }

    fn seek_ms(&self, x: f32) -> isize {
        let l = self.layout.as_ref().unwrap();
        (ui::seek_fraction(l, x) * self.state.duration * 1000.0) as isize
    }

    fn button_down(&mut self, x: f32, y: f32) {
        let Some(l) = self.layout.as_ref() else { return };
        match ui::hit_test(l, x, y) {
            Some(Hit::Play) => {
                self.state.paused = !self.state.paused;
                self.post(ACT_TOGGLE_PAUSE, 0);
            }
            Some(Hit::PrevVideo) if self.state.has_prev => self.post(ACT_PREV_VIDEO, 0),
            Some(Hit::NextVideo) if self.state.has_next => self.post(ACT_NEXT_VIDEO, 0),
            Some(Hit::FrameBack) => self.post(ACT_FRAME_BACK, 0),
            Some(Hit::FrameForward) => self.post(ACT_FRAME_FORWARD, 0),
            Some(Hit::Seek) if self.state.duration > 0.0 => {
                self.pointer.dragging = Some(Hit::Seek);
                unsafe { SetCapture(self.hwnd) };
                let ms = self.seek_ms(x);
                self.state.time = ms as f64 / 1000.0;
                self.post(ACT_SEEK_FAST, ms);
            }
            Some(Hit::Volume) => {
                self.pointer.dragging = Some(Hit::Volume);
                unsafe { SetCapture(self.hwnd) };
                self.mouse_move(x, y);
            }
            Some(Hit::Mute) => {
                self.state.muted = !self.state.muted;
                self.post(ACT_TOGGLE_MUTE, 0);
            }
            Some(Hit::Subtitles) => self.post(ACT_CYCLE_SUB, 0),
            Some(Hit::Menu) => self.post(ACT_MENU, 0),
            Some(Hit::Fullscreen) => self.post(ACT_FULLSCREEN, 0),
            _ => {}
        }
        self.redraw(false);
    }

    fn button_up(&mut self, x: f32) {
        if self.pointer.dragging == Some(Hit::Seek) {
            let ms = self.seek_ms(x);
            self.state.time = ms as f64 / 1000.0;
            self.seek_hold = Some((self.state.time, Instant::now()));
            self.post(ACT_SEEK_EXACT, ms);
        }
        if self.pointer.dragging.take().is_some() {
            unsafe { ReleaseCapture() };
        }
        self.redraw(false);
    }
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[allow(non_camel_case_types)]
type c_void_ptr = std::ffi::c_void;

fn coords(lparam: LPARAM) -> (f32, f32) {
    ((lparam & 0xFFFF) as i16 as f32, ((lparam >> 16) & 0xFFFF) as i16 as f32)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            match wparam {
                TIMER_POLL => with(|o| o.poll()),
                TIMER_ANIM => with(|o| o.step_anim()),
                _ => None,
            };
            0
        }
        preview::WM_PREVIEW_FRAME => {
            let f = *Box::from_raw(lparam as *mut preview::Frame);
            with(|o| {
                if f.generation != preview::generation() {
                    return; // de un vídeo anterior
                }
                let size = tiny_skia::IntSize::from_wh(f.width, f.height);
                let Some(pm) = size.and_then(|s| Pixmap::from_vec(f.rgba, s)) else { return };
                o.thumb_generation += 1;
                let entry = (f.time, Rc::new(pm), o.thumb_generation);
                match f.kind {
                    preview::Kind::Story => {
                        let i = o.story.partition_point(|(t, _, _)| *t < entry.0);
                        o.story.insert(i, entry);
                    }
                    preview::Kind::Live => o.live = Some(entry),
                }
                if o.hover_t.is_some() {
                    o.pick_thumb();
                    o.redraw(false);
                }
            });
            0
        }
        WM_FONT_READY => {
            let font = *Box::from_raw(lparam as *mut Font);
            with(|o| {
                o.font = Some(font);
                o.redraw(true);
            });
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE => {
            let (x, y) = coords(lparam);
            with(|o| o.mouse_move(x, y));
            0
        }
        WM_MOUSELEAVE => {
            with(|o| {
                if o.pointer.dragging.is_none() {
                    o.pointer.hover = None;
                    o.pointer.x = None;
                    o.redraw(false);
                }
            });
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = coords(lparam);
            with(|o| o.button_down(x, y));
            0
        }
        WM_LBUTTONUP => {
            let (x, _) = coords(lparam);
            with(|o| o.button_up(x));
            0
        }
        WM_RBUTTONUP => {
            with(|o| o.post(ACT_MENU, 0));
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as i16;
            with(|o| o.post(ACT_VOLUME_STEP, if delta > 0 { 5 } else { -5 }));
            0
        }
        WM_CAPTURECHANGED => {
            with(|o| o.pointer.dragging = None);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

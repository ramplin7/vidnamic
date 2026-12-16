//! Miniaturas para la vista previa de la barra de progreso.
//!
//! Un segundo libmpv, sin ventana ni audio, abre el mismo archivo en un hilo
//! aparte y pinta fotogramas pequeños con el renderizador por software. No
//! toca al reproductor principal, así que la reproducción no se resiente.
//!
//! - Se arranca la primera vez que pasas el ratón por la barra, no al abrir.
//! - Primero enseña el fotograma clave más cercano (instantáneo) y, si el
//!   ratón se para, lo cambia por el fotograma exacto de ese instante.
//! - Si llegan muchas peticiones seguidas solo atiende la última.

use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::mpsc::{channel, Receiver, Sender};

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::mpv::{self, Mpv};

/// Ancho de las miniaturas en píxeles reales (se escalan al pintarlas).
const WIDTH: i32 = 384;
/// Si en este tiempo no llega otra petición, se busca el fotograma exacto.
const REFINE_AFTER: std::time::Duration = std::time::Duration::from_millis(60);

/// Mensaje a la ventana de la barra: lparam = Box<Frame>.
pub const WM_PREVIEW_FRAME: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 30;

pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// RGBA, alfa 255.
    pub rgba: Vec<u8>,
}

enum Req {
    Load(String),
    At(f64),
}

struct Worker {
    tx: Sender<Req>,
}

thread_local! {
    static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) };
    static PATH: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Ventana que recibe las miniaturas.
    static TARGET: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

pub fn set_target(hwnd: HWND) {
    TARGET.with(|t| t.set(hwnd as isize));
}

/// El reproductor principal ha abierto otro archivo.
pub fn set_path(path: Option<String>) {
    PATH.with(|p| *p.borrow_mut() = path.clone());
    WORKER.with(|w| {
        if let (Some(w), Some(p)) = (w.borrow().as_ref(), path) {
            let _ = w.tx.send(Req::Load(p));
        }
    });
}

/// Pide la miniatura del segundo `t`.
pub fn request(t: f64) {
    let Some(path) = PATH.with(|p| p.borrow().clone()) else { return };
    WORKER.with(|w| {
        let mut w = w.borrow_mut();
        if w.is_none() {
            let (tx, rx) = channel();
            let target = TARGET.with(|t| t.get());
            let _ = tx.send(Req::Load(path));
            std::thread::Builder::new()
                .name("vidnamic-preview".into())
                .spawn(move || run(rx, target))
                .ok();
            *w = Some(Worker { tx });
        }
        if let Some(w) = w.as_ref() {
            let _ = w.tx.send(Req::At(t));
        }
    });
}

fn run(rx: Receiver<Req>, target: isize) {
    let Some(mpv) = Mpv::create() else { return };
    let opts = [
        ("config", "no"),
        ("load-scripts", "no"),
        ("ytdl", "no"),
        ("vo", "libmpv"),
        ("aid", "no"),
        ("sid", "no"),
        ("pause", "yes"),
        ("idle", "yes"),
        ("keep-open", "always"),
        ("hr-seek", "yes"),
        ("hr-seek-framedrop", "no"),
        // Decodificación por software: una miniatura de 384 px es rápida y
        // el fotograma sale siempre limpio (la GPU + copia a veces lo rompe).
        ("hwdec", "no"),
        ("cache", "no"),
        ("demuxer-readahead-secs", "0"),
        // Sin atajos que estropeen la imagen: el fotograma debe ser el real.
        ("vd-lavc-skiploopfilter", "nonref"),
        ("vd-lavc-threads", "4"),
        ("sws-scaler", "fast-bilinear"),
        ("osd-level", "0"),
        ("save-position-on-quit", "no"),
    ];
    for (k, v) in opts {
        let _ = mpv.set_option(k, v);
    }
    if mpv.initialize().is_err() {
        return;
    }
    let sw = CString::new("sw").unwrap();
    let mut params = [
        mpv::mpv_render_param { kind: mpv::RENDER_PARAM_API_TYPE, data: sw.as_ptr() as *mut c_void },
        mpv::mpv_render_param { kind: mpv::RENDER_PARAM_INVALID, data: std::ptr::null_mut() },
    ];
    let mut ctx: *mut mpv::mpv_render_context = std::ptr::null_mut();
    if unsafe { mpv::mpv_render_context_create(&mut ctx, mpv.raw(), params.as_mut_ptr()) } < 0 {
        return;
    }

    let mut loaded = false;
    let mut stash: Option<Req> = None;
    loop {
        let first = match stash.take() {
            Some(r) => r,
            None => match rx.recv() {
                Ok(r) => r,
                Err(_) => break,
            },
        };
        // Quedarse con lo último: el último archivo y el último segundo pedidos.
        let mut load = None;
        let mut at = None;
        for req in std::iter::once(first).chain(rx.try_iter()) {
            match req {
                Req::Load(p) => {
                    load = Some(p);
                    at = None;
                }
                Req::At(t) => at = Some(t),
            }
        }
        if let Some(p) = load {
            mpv.command(&["loadfile", &p]);
            loaded = wait_for(&mpv, mpv::EVENT_PLAYBACK_RESTART, 3.0);
        }
        let (Some(t), true) = (at, loaded) else { continue };
        // 1) Fotograma clave: respuesta inmediata mientras el ratón se mueve.
        mpv.command(&["seek", &format!("{t:.3}"), "absolute+keyframes"]);
        if !wait_for(&mpv, mpv::EVENT_PLAYBACK_RESTART, 1.0) {
            continue;
        }
        send(target, render(&mpv, ctx));
        let pos: f64 = mpv.get_property("time-pos").and_then(|p| p.parse().ok()).unwrap_or(-1.0);
        if (pos - t).abs() < 0.02 {
            continue; // ya es el fotograma exacto
        }
        // 2) Fotograma exacto, si no se ha pedido otro mientras tanto.
        match rx.recv_timeout(REFINE_AFTER) {
            Ok(next) => {
                stash = Some(next);
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        mpv.command(&["seek", &format!("{t:.3}"), "absolute+exact"]);
        if wait_for(&mpv, mpv::EVENT_PLAYBACK_RESTART, 2.0) {
            send(target, render(&mpv, ctx));
        }
    }
    unsafe { mpv::mpv_render_context_free(ctx) };
}

fn send(target: isize, frame: Option<Frame>) {
    if let Some(frame) = frame {
        let ptr = Box::into_raw(Box::new(frame)) as LPARAM;
        if unsafe { PostMessageW(target as HWND, WM_PREVIEW_FRAME, 0, ptr) } == 0 {
            drop(unsafe { Box::from_raw(ptr as *mut Frame) });
        }
    }
}

/// Espera a un evento concreto (ignorando el resto) hasta `timeout` segundos.
fn wait_for(mpv: &Mpv, id: c_int, timeout: f64) -> bool {
    let start = std::time::Instant::now();
    loop {
        let left = timeout - start.elapsed().as_secs_f64();
        if left <= 0.0 {
            return false;
        }
        match mpv.wait_event_id(left) {
            e if e == id => return true,
            mpv::EVENT_SHUTDOWN => return false,
            _ => {}
        }
    }
}

fn render(mpv: &Mpv, ctx: *mut mpv::mpv_render_context) -> Option<Frame> {
    let dw: f64 = mpv.get_property("dwidth")?.parse().ok()?;
    let dh: f64 = mpv.get_property("dheight")?.parse().ok()?;
    if dw <= 0.0 || dh <= 0.0 {
        return None;
    }
    let w = WIDTH;
    let h = ((w as f64 * dh / dw).round() as i32).clamp(16, 400);
    // Esperar a que el fotograma esté listo para pintar.
    let start = std::time::Instant::now();
    while unsafe { mpv::mpv_render_context_update(ctx) } & mpv::RENDER_UPDATE_FRAME == 0 {
        if start.elapsed().as_millis() > 400 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let mut size: [c_int; 2] = [w, h];
    let format = CString::new("rgb0").unwrap();
    let mut stride: usize = w as usize * 4;
    let mut buf = vec![0u8; stride * h as usize];
    let mut params = [
        mpv::mpv_render_param { kind: mpv::RENDER_PARAM_SW_SIZE, data: size.as_mut_ptr() as *mut c_void },
        mpv::mpv_render_param { kind: mpv::RENDER_PARAM_SW_FORMAT, data: format.as_ptr() as *mut c_char as *mut c_void },
        mpv::mpv_render_param { kind: mpv::RENDER_PARAM_SW_STRIDE, data: &mut stride as *mut usize as *mut c_void },
        mpv::mpv_render_param { kind: mpv::RENDER_PARAM_SW_POINTER, data: buf.as_mut_ptr() as *mut c_void },
        mpv::mpv_render_param { kind: mpv::RENDER_PARAM_INVALID, data: std::ptr::null_mut() },
    ];
    if unsafe { mpv::mpv_render_context_render(ctx, params.as_mut_ptr()) } < 0 {
        return None;
    }
    for px in buf.chunks_exact_mut(4) {
        px[3] = 255;
    }
    Some(Frame { width: w as u32, height: h as u32, rgba: buf })
}

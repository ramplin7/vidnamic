//! Miniaturas para la vista previa de la barra de progreso.
//!
//! Un segundo libmpv, sin ventana ni audio, abre el mismo archivo en un hilo
//! aparte y pinta fotogramas pequeños con el renderizador por software. No
//! toca al reproductor principal, así que la reproducción no se resiente.
//!
//! - Se arranca la primera vez que pasas el ratón por la barra, no al abrir.
//! - Al abrir un vídeo prepara en segundo plano una tira de miniaturas
//!   repartidas por todo el vídeo (como el "storyboard" de YouTube): al
//!   pasar el ratón se enseña al instante la más cercana, sin esperar a
//!   decodificar nada, así que la vista previa va fluida.
//! - Además pide el fotograma del punto exacto; si el ratón se para, lo
//!   cambia por el fotograma exacto de ese instante.
//! - Las peticiones del ratón tienen prioridad sobre la tira, y si llegan
//!   muchas seguidas solo atiende la última.

use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::mpv::{self, Mpv};

/// Caja en la que caben las miniaturas, en píxeles reales: la barra la fija
/// al tamaño en que se pintan (así no se escalan y salen nítidas).
static BOX_W: AtomicI32 = AtomicI32::new(210);
static BOX_H: AtomicI32 = AtomicI32::new(126);
/// Espera tras abrir un vídeo antes de preparar su tira.
const START_DELAY: std::time::Duration = std::time::Duration::from_millis(2500);
/// Giro del vídeo (grados), para girar también las miniaturas.
static ROTATION: AtomicI32 = AtomicI32::new(0);
/// Cuántas miniaturas tiene la tira como máximo (una cada 2 s en vídeos cortos).
const STORY_MAX: usize = 150;
/// Si en este tiempo no llega otra petición, se busca el fotograma exacto.
const REFINE_AFTER: std::time::Duration = std::time::Duration::from_millis(60);

/// Mensaje a la ventana de la barra: lparam = Box<Frame>.
pub const WM_PREVIEW_FRAME: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 30;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Pedida por el ratón.
    Live,
    /// De la tira precargada.
    Story,
}

pub struct Frame {
    pub kind: Kind,
    /// Segundo real del fotograma.
    pub time: f64,
    /// Archivo al que pertenece (para descartar las de un vídeo anterior).
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    /// RGBA, alfa 255.
    pub rgba: Vec<u8>,
}

enum Req {
    Load(String, u64),
    At(f64),
    /// Ha cambiado el tamaño de las miniaturas: rehacer la tira (con este
    /// número de generación).
    Resize(u64),
    /// Giro del vídeo (grados) y nuevo número de generación.
    Rotate(i32, u64),
}

/// Gira las miniaturas como el vídeo (las que había ya no valen).
pub fn set_rotation(deg: i32) {
    ROTATION.store(deg, Ordering::Relaxed);
    GENERATION.with(|g| g.set(g.get() + 1));
    let g = generation();
    WORKER.with(|wk| {
        if let Some(wk) = wk.borrow().as_ref() {
            let _ = wk.tx.send(Req::Rotate(deg, g));
        }
    });
}

/// Fija el tamaño de las miniaturas. Devuelve verdadero si ha cambiado (las
/// que hubiera ya no valen).
pub fn set_box((w, h): (i32, i32)) -> bool {
    let (w, h) = (w.clamp(48, 720), h.clamp(32, 480));
    if BOX_W.swap(w, Ordering::Relaxed) == w && BOX_H.swap(h, Ordering::Relaxed) == h {
        return false;
    }
    BOX_H.store(h, Ordering::Relaxed);
    GENERATION.with(|g| g.set(g.get() + 1));
    let g = generation();
    WORKER.with(|wk| {
        if let Some(wk) = wk.borrow().as_ref() {
            let _ = wk.tx.send(Req::Resize(g));
        }
    });
    true
}

struct Worker {
    tx: Sender<Req>,
}

thread_local! {
    static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) };
    static PATH: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Ventana que recibe las miniaturas.
    static TARGET: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    /// Número de archivo abierto (cambia con cada vídeo).
    static GENERATION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Número del archivo actual; las miniaturas con otro número son viejas.
pub fn generation() -> u64 {
    GENERATION.with(|g| g.get())
}

fn ensure_worker(w: &mut Option<Worker>) {
    if w.is_none() {
        let (tx, rx) = channel();
        let target = TARGET.with(|t| t.get());
        std::thread::Builder::new()
            .name("vidnamic-preview".into())
            .spawn(move || run(rx, target))
            .ok();
        *w = Some(Worker { tx });
    }
}

pub fn set_target(hwnd: HWND) {
    TARGET.with(|t| t.set(hwnd as isize));
}

/// El reproductor principal ha abierto otro archivo: se empieza a preparar
/// su tira de miniaturas en segundo plano.
pub fn set_path(path: Option<String>, enabled: bool) {
    let g = GENERATION.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    PATH.with(|p| *p.borrow_mut() = path.clone());
    let Some(p) = path else { return };
    if !enabled {
        return;
    }
    WORKER.with(|w| {
        let mut w = w.borrow_mut();
        ensure_worker(&mut w);
        if let Some(w) = w.as_ref() {
            let _ = w.tx.send(Req::Load(p, g));
        }
    });
}

/// Pide la miniatura del segundo `t`.
pub fn request(t: f64) {
    let Some(path) = PATH.with(|p| p.borrow().clone()) else { return };
    WORKER.with(|w| {
        let mut w = w.borrow_mut();
        if w.is_none() {
            ensure_worker(&mut w);
            if let Some(w) = w.as_ref() {
                let _ = w.tx.send(Req::Load(path, generation()));
            }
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
        // Pocos hilos: la tira nunca debe frenar al vídeo que se está viendo.
        ("vd-lavc-threads", "2"),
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

    // Prioridad baja: la tira nunca debe quitarle CPU al vídeo.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }

    let mut loaded = false;
    let mut gen = 0u64;
    let mut stash: Option<Req> = None;
    // Tira pendiente: posiciones que faltan por preparar.
    let mut story: Vec<f64> = Vec::new();
    loop {
        // Siguiente petición: primero las del ratón; si no hay ninguna,
        // seguir con la tira; si no queda tira, esperar.
        let first = match stash.take() {
            Some(r) => Some(r),
            None if loaded && !story.is_empty() => match rx.try_recv() {
                Ok(r) => Some(r),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(r) => Some(r),
                Err(_) => break,
            },
        };
        let Some(first) = first else {
            // Una miniatura más de la tira.
            let t = story.remove(0);
            mpv.command(&["seek", &format!("{t:.3}"), "absolute+keyframes"]);
            if wait_for(&mpv, mpv::EVENT_PLAYBACK_RESTART, 1.0) {
                let pos = time_pos(&mpv).unwrap_or(t);
                send(target, render(&mpv, ctx, Kind::Story, pos, gen));
            }
            continue;
        };
        // Quedarse con lo último: el último archivo y el último segundo pedidos.
        let mut load = None;
        let mut at = None;
        let mut resize = None;
        for req in std::iter::once(first).chain(rx.try_iter()) {
            match req {
                Req::Load(p, g) => {
                    load = Some((p, g));
                    at = None;
                }
                Req::At(t) => at = Some(t),
                Req::Resize(g) => resize = Some(g),
                Req::Rotate(deg, g) => {
                    mpv.set_property("video-rotate", &deg.to_string());
                    resize = Some(g);
                }
            }
        }
        if let (Some((p, g)), None) = (load.as_ref(), at) {
            // Recién abierto y sin pedir aún ninguna miniatura: dejar que el
            // reproductor arranque primero (disco y CPU para él). Si mientras
            // tanto pasas el ratón por la barra, se empieza al momento.
            let (mut p, mut g) = (p.clone(), *g);
            let deadline = std::time::Instant::now() + START_DELAY;
            loop {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                match rx.recv_timeout(left) {
                    Ok(Req::Load(np, ng)) => {
                        p = np;
                        g = ng;
                    }
                    Ok(Req::At(t)) => {
                        at = Some(t);
                        break;
                    }
                    Ok(Req::Resize(ng)) | Ok(Req::Rotate(_, ng)) => resize = Some(ng),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
            load = Some((p, g));
        }
        if let Some((p, g)) = load {
            gen = gen.max(g);
            mpv.command(&["loadfile", &p]);
            mpv.set_property("video-rotate", &ROTATION.load(Ordering::Relaxed).to_string());
            loaded = wait_for(&mpv, mpv::EVENT_PLAYBACK_RESTART, 3.0);
            story = if loaded { story_positions(&mpv) } else { Vec::new() };
        }
        if let Some(g) = resize {
            gen = gen.max(g);
            story = if loaded { story_positions(&mpv) } else { Vec::new() };
        }
        let (Some(t), true) = (at, loaded) else { continue };
        // 1) Fotograma clave: respuesta inmediata mientras el ratón se mueve.
        mpv.command(&["seek", &format!("{t:.3}"), "absolute+keyframes"]);
        if !wait_for(&mpv, mpv::EVENT_PLAYBACK_RESTART, 1.0) {
            continue;
        }
        let pos = time_pos(&mpv).unwrap_or(-1.0);
        send(target, render(&mpv, ctx, Kind::Live, pos, gen));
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
            send(target, render(&mpv, ctx, Kind::Live, t, gen));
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

fn time_pos(mpv: &Mpv) -> Option<f64> {
    mpv.get_property("time-pos")?.parse().ok()
}

/// Posiciones de la tira, repartidas por todo el vídeo. Se preparan en un
/// orden que primero cubre el vídeo a grandes saltos y luego rellena, para
/// que enseguida haya una miniatura razonable en cualquier punto.
fn story_positions(mpv: &Mpv) -> Vec<f64> {
    let dur: f64 = mpv.get_property("duration").and_then(|d| d.parse().ok()).unwrap_or(0.0);
    if dur <= 0.0 {
        return Vec::new();
    }
    let n = ((dur / 2.0) as usize).clamp(1, STORY_MAX);
    let mut order: Vec<usize> = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    let mut step = n.next_power_of_two();
    while step >= 1 {
        for i in (0..n).step_by(step) {
            if !seen[i] {
                seen[i] = true;
                order.push(i);
            }
        }
        step /= 2;
    }
    order.into_iter().map(|i| (i as f64 + 0.5) * dur / n as f64).collect()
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

fn render(mpv: &Mpv, ctx: *mut mpv::mpv_render_context, kind: Kind, time: f64, generation: u64) -> Option<Frame> {
    let dw: f64 = mpv.get_property("video-out-params/dw")?.parse().ok()?;
    let dh: f64 = mpv.get_property("video-out-params/dh")?.parse().ok()?;
    // Vídeos girados (móvil en vertical, o girados por el usuario): el
    // tamaño viene sin girar.
    let rot: i32 = mpv.get_property("video-out-params/rotate").and_then(|r| r.parse().ok()).unwrap_or(0);
    let (dw, dh) = if rot.rem_euclid(180) == 90 { (dh, dw) } else { (dw, dh) };
    if dw <= 0.0 || dh <= 0.0 {
        return None;
    }
    // Encajar en la caja con la forma del vídeo (horizontal o vertical).
    let (bw, bh) = (BOX_W.load(Ordering::Relaxed) as f64, BOX_H.load(Ordering::Relaxed) as f64);
    let (w, h) = if dw / dh >= bw / bh { (bw, bw * dh / dw) } else { (bh * dw / dh, bh) };
    let (w, h) = ((w.round() as i32).max(16), (h.round() as i32).max(16));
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
    Some(Frame { kind, time, generation, width: w as u32, height: h as u32, rgba: buf })
}

//! Ventana Win32 mínima que aloja a libmpv.
//!
//! No hay framework de UI: una ventana nativa negra que aparece al instante,
//! y libmpv pinta el vídeo dentro con D3D11. La barra de controles
//! (overlay.rs), el ratón y los atajos de teclado (keys.rs) los gestiona
//! Vidnamic: la ventana de mpv está deshabilitada en modo incrustado, así que
//! toda la entrada llega a esta ventana.

use std::cell::RefCell;
use std::ffi::{c_void, OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{CreateMutexW, OpenProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::keys::{self, Action};
use crate::mpv::{self, Event, Mpv};
use crate::overlay::{self, WM_OVERLAY_ACTION};
use crate::theme::{Color, Theme};
use crate::toast::{self, ACTION_UPDATE, WM_TOAST_ACTION};
use crate::update;

const CLASS_NAME: &str = "VidnamicWindow";
const APP_NAME: &str = "Vidnamic";
const WM_MPV_WAKEUP: u32 = WM_APP + 1;
/// lparam: Box<String> con la etiqueta de la versión nueva.
const WM_UPDATE_AVAILABLE: u32 = WM_APP + 2;
/// lparam: Box<Result<update::Ready, String>> con el resultado de prepararla.
const WM_UPDATE_DONE: u32 = WM_APP + 3;
const TIMER_CONFIG: usize = 1;
const TIMER_UPDATES: usize = 2;
/// Mientras la app sigue abierta, volver a mirar si hay versión nueva.
const UPDATE_RECHECK_MS: u32 = 4 * 60 * 60 * 1000;
/// Búsqueda manual sin novedades: lparam sin usar.
const WM_UPDATE_NONE: u32 = WM_APP + 4;
/// Retraso antes de consultar GitHub, para no competir con el primer fotograma.
const UPDATE_CHECK_DELAY_MS: u64 = 3000;
/// Carácter de Intro en WM_SYSCHAR (Alt+Intro).
const VK_RETURN_CHAR: usize = 0x0D;
/// lparam: Box<Siblings> con el vídeo anterior y siguiente de la carpeta.
const WM_SIBLINGS: u32 = WM_APP + 6;
/// wparam: cuántos formatos abre ya Vidnamic tras intentar ponerse predeterminado.
const WM_DEFAULTS_DONE: u32 = WM_APP + 5;
const COPYDATA_OPEN: usize = 0x5644_4E01; // "VDN" + 1

struct State {
    mpv: Mpv,
    fullscreen: bool,
    placement: WINDOWPLACEMENT,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// Última modificación conocida de config.ini (para recargarlo al guardar).
    static CONFIG_MTIME: std::cell::Cell<Option<std::time::SystemTime>> = const { std::cell::Cell::new(None) };
    static SPEED: std::cell::Cell<f64> = const { std::cell::Cell::new(1.0) };
    static LAST_TIME: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    /// Salto en curso al arrastrar y el siguiente pendiente (solo se manda uno
    /// a la vez para que cada fotograma pedido llegue a pintarse).
    static SEEK_BUSY: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    static SEEK_PENDING: std::cell::Cell<Option<(f64, bool)>> = const { std::cell::Cell::new(None) };
    static PRECISE_SEEK: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// No hay vídeo cargado.
    static IDLE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Versión que ofrece el aviso de actualización.
    static PENDING_UPDATE: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Tecla -> acción (se rehace al cambiar los atajos en Ajustes).
    static KEYMAP: RefCell<std::collections::BTreeMap<String, Action>> = const { RefCell::new(std::collections::BTreeMap::new()) };
    static VOLUME: std::cell::Cell<f64> = const { std::cell::Cell::new(100.0) };
    static PAUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MUTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static EOF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FULLSCREEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Archivo abierto y sus vecinos en la carpeta.
    static CURRENT: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Recién abierto: comprobar que no se ha reanudado justo al final.
    static RESUME_CHECK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Giro añadido por el usuario (grados, sentido horario).
    static ROTATION: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    static NEIGHBOURS: RefCell<(Option<PathBuf>, Option<PathBuf>)> = const { RefCell::new((None, None)) };
}

fn time_and_duration(m: &Mpv) -> Option<(f64, f64)> {
    let t = m.get_property("time-pos")?.parse().ok()?;
    let d = m.get_property("duration")?.parse().ok()?;
    Some((t, d))
}

/// ¿Está en los últimos segundos? (entonces no tiene sentido "continuar
/// donde lo dejaste").
fn near_end(t: f64, d: f64) -> bool {
    d > 0.0 && t >= d - (d * 0.02).clamp(3.0, 15.0)
}

/// Un vídeo que se cerró ya terminado se guardaba con la posición del final
/// y, al abrirlo otra vez, empezaba terminado (pantalla quieta, "no carga").
/// Si se reanuda al final, empezar desde el principio.
fn check_resumed_at_end() {
    if !RESUME_CHECK.with(|r| r.replace(false)) {
        return;
    }
    with_mpv(|m| {
        if let Some((t, d)) = time_and_duration(m) {
            if near_end(t, d) {
                m.command_async(&["seek", "0", "absolute+exact"]);
                m.set_property("pause", "no");
            }
        }
    });
}

/// Gira el vídeo (en la GPU, sin coste) y también las miniaturas.
fn set_rotation(deg: i32, show: bool) {
    let deg = deg.rem_euclid(360);
    ROTATION.with(|r| r.set(deg));
    with_mpv(|m| m.set_property("video-rotate", &deg.to_string()));
    crate::preview::set_rotation(deg);
    overlay::reset_preview();
    if show {
        osd(if deg == 0 { "Sin girar".into() } else { format!("Girado {deg}°") }.as_str());
    }
}

struct Siblings {
    path: String,
    prev: Option<PathBuf>,
    next: Option<PathBuf>,
}

/// Busca en segundo plano los vídeos vecinos (la carpeta puede estar en red).
fn find_siblings(hwnd: HWND, path: Option<String>) {
    CURRENT.with(|c| *c.borrow_mut() = path.clone());
    NEIGHBOURS.with(|n| *n.borrow_mut() = (None, None));
    overlay::update_state(|s| {
        s.has_prev = false;
        s.has_next = false;
    });
    let Some(path) = path.filter(|p| !p.contains("://")) else { return };
    let target = hwnd as isize;
    std::thread::spawn(move || {
        let (prev, next) = crate::folder::siblings(std::path::Path::new(&path));
        let ptr = Box::into_raw(Box::new(Siblings { path, prev, next })) as LPARAM;
        if unsafe { PostMessageW(target as HWND, WM_SIBLINGS, 0, ptr) } == 0 {
            drop(unsafe { Box::from_raw(ptr as *mut Siblings) });
        }
    });
}

fn siblings_found(s: Siblings) {
    if CURRENT.with(|c| c.borrow().as_deref() != Some(s.path.as_str())) {
        return; // ya se ha abierto otro vídeo
    }
    let (p, n) = (s.prev.is_some(), s.next.is_some());
    NEIGHBOURS.with(|x| *x.borrow_mut() = (s.prev, s.next));
    overlay::update_state(|st| {
        st.has_prev = p;
        st.has_next = n;
    });
}

/// Abre el vídeo anterior (-1) o siguiente (+1) de la carpeta.
fn open_neighbour(dir: i32) {
    let target = NEIGHBOURS.with(|n| {
        let n = n.borrow();
        if dir < 0 { n.0.clone() } else { n.1.clone() }
    });
    match target {
        Some(p) => {
            let name = p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
            open_path(&p.into_os_string());
            osd(&name);
        }
        None if dir < 0 => osd("Es el primer vídeo de la carpeta"),
        None => osd("Es el último vídeo de la carpeta"),
    }
}

pub(crate) fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

fn error_box(msg: &str) {
    let (text, title) = (wide(msg), wide(APP_NAME));
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
}

/// Argumentos: `vidnamic [archivo]` o, tras actualizar,
/// `vidnamic --after-update <pid> [archivo]`.
/// Si viene `--after-update`, espera a que el proceso anterior termine (y
/// guarde la posición) antes de seguir.
fn parse_args() -> Option<PathBuf> {
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--after-update") {
        if let Some(pid) = args.get(1).and_then(|p| p.to_str()?.parse::<u32>().ok()) {
            const SYNCHRONIZE: u32 = 0x0010_0000;
            unsafe {
                let h = OpenProcess(SYNCHRONIZE, 0, pid);
                if !h.is_null() {
                    WaitForSingleObject(h, 10_000);
                    CloseHandle(h);
                }
            }
        }
        args.drain(..args.len().min(2));
    }
    file_arg(args.into_iter().next()?)
}

/// Ruta absoluta (la segunda instancia puede tener otro directorio de trabajo).
fn file_arg(arg: OsString) -> Option<PathBuf> {
    let p = PathBuf::from(arg);
    // Las URL (http://, etc.) se pasan tal cual.
    if p.to_string_lossy().contains("://") {
        return Some(p);
    }
    std::path::absolute(&p).ok().or(Some(p))
}

pub fn run() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

    let file = parse_args();

    // Instancia única: si ya hay una ventana abierta, le pasamos el archivo y salimos.
    let mutex_name = wide("Local\\Vidnamic.Instance");
    let _mutex = unsafe { CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr()) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS && forward_to_existing(file.as_deref()) {
        return;
    }

    let hwnd = match create_window() {
        Some(h) => h,
        None => return error_box("No se pudo crear la ventana."),
    };

    // La ventana ya es visible: a partir de aquí todo lo lento ocurre en los hilos de mpv.
    let theme = load_config();
    KEYMAP.with(|k| *k.borrow_mut() = keys::keymap(&theme.shortcuts));
    crate::menu::enable_dark_menus();
    overlay::create(hwnd, theme.clone());
    unsafe { SetTimer(hwnd, TIMER_CONFIG, 1000, None) };
    let mpv = match init_mpv(hwnd, &theme) {
        Ok(m) => m,
        Err(e) => return error_box(&format!("No se pudo iniciar libmpv:\n{e}")),
    };
    if let Some(f) = &file {
        mpv.command_async(&["loadfile", &f.to_string_lossy()]);
    }
    if theme.auto_update {
        start_update_check(hwnd);
    } else {
        update::cleanup_old();
    }
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            mpv,
            fullscreen: false,
            placement: unsafe { std::mem::zeroed() },
        })
    });

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn forward_to_existing(file: Option<&std::path::Path>) -> bool {
    let class = wide(CLASS_NAME);
    // La primera instancia puede estar creando su ventana justo ahora.
    for _ in 0..50 {
        let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        if !hwnd.is_null() {
            if let Some(f) = file {
                let data: Vec<u16> = f.as_os_str().encode_wide().collect();
                let cds = COPYDATASTRUCT {
                    dwData: COPYDATA_OPEN,
                    cbData: (data.len() * 2) as u32,
                    lpData: data.as_ptr() as *mut c_void,
                };
                unsafe { SendMessageW(hwnd, WM_COPYDATA, 0, &cds as *const _ as LPARAM) };
            }
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
            }
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

fn create_window() -> Option<HWND> {
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let class = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: LoadIconW(hinstance, 1 as _),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: GetStockObject(BLACK_BRUSH) as HBRUSH,
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        if RegisterClassExW(&wc) == 0 {
            return None;
        }
        let title = wide(APP_NAME);
        let hwnd = CreateWindowExW(
            WS_EX_ACCEPTFILES,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1280,
            720,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return None;
        }
        // Barra de título oscura, como RustyFiles y el resto de Windows 11 en modo oscuro.
        let dark: i32 = 1;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &dark as *const _ as *const c_void, 4);
        ShowWindow(hwnd, SW_SHOWNORMAL);
        UpdateWindow(hwnd);
        Some(hwnd)
    }
}

fn init_mpv(hwnd: HWND, theme: &Theme) -> Result<Mpv, String> {
    let mpv = Mpv::create().ok_or("mpv_create devolvió NULL")?;
    mpv.set_option_i64("wid", hwnd as i64)?;

    // Arranque rápido: no leer mpv.conf del usuario, no sondear
    // youtube-dl/yt-dlp y no cargar los scripts Lua de mpv (su barra, consola
    // y estadísticas): la barra y los atajos son de Vidnamic.
    mpv.set_option("config", "no")?;
    mpv.set_option("ytdl", "no")?;
    mpv.set_option("load-scripts", "no")?;
    // Guardar los shaders compilados: sin esto, D3D11 los compila al abrir
    // cada vídeo (lo que más tarda en salir el primer fotograma).
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let dir = PathBuf::from(local).join(APP_NAME).join("cache");
        let _ = std::fs::create_dir_all(&dir);
        let dir = dir.to_string_lossy();
        let _ = mpv.set_option("gpu-shader-cache-dir", &dir);
        let _ = mpv.set_option("icc-cache-dir", &dir);
    }

    // Vídeo en la GPU.
    mpv.set_option("vo", "gpu-next")?;
    mpv.set_option("gpu-api", "d3d11")?;
    mpv.set_option("hwdec", "auto-safe")?;

    // Fluidez: sincronizar el vídeo con el refresco de la pantalla.
    for (k, v) in smoothness_options(theme) {
        mpv.set_option(k, v)?;
    }

    // Interfaz: la barra de controles la dibuja Vidnamic (overlay.rs) y el
    // teclado y el ratón los gestiona esta ventana; de mpv solo usamos los
    // mensajes en pantalla.
    mpv.set_option("osc", "no")?;
    mpv.set_option("osd-bar", "no")?;
    mpv.set_option("osd-font", "Segoe UI")?;
    mpv.set_option("osd-font-size", "30")?;
    mpv.set_option("input-default-bindings", "no")?;
    mpv.set_option("input-vo-keyboard", "no")?;
    mpv.set_option("cursor-autohide", "no")?;

    // Comportamiento de reproductor de escritorio.
    mpv.set_option("idle", "yes")?;
    mpv.set_option("force-window", "yes")?;
    mpv.set_option("keep-open", "yes")?;

    // Recordar la posición de cada vídeo.
    mpv.set_option("save-position-on-quit", if theme.remember_position { "yes" } else { "no" })?;
    PRECISE_SEEK.with(|p| p.set(theme.precise_seek));
    // Saltos precisos también con el teclado.
    mpv.set_option("hr-seek", "yes")?;
    // Capturas (tecla S) en Imágenes\Vidnamic.
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let dir = PathBuf::from(profile).join("Pictures").join(APP_NAME);
        let dir = dir.to_string_lossy();
        if mpv.set_option("screenshot-dir", &dir).is_err() {
            let _ = mpv.set_option("screenshot-directory", &dir);
        }
        let _ = mpv.set_option("screenshot-format", "png");
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let dir = PathBuf::from(appdata).join(APP_NAME).join("watch_later");
        let dir = dir.to_string_lossy();
        if mpv.set_option("watch-later-dir", &dir).is_err() {
            mpv.set_option("watch-later-directory", &dir)?; // mpv antiguo
        }
    }

    mpv.initialize()?;
    mpv.observe("media-title", mpv::FORMAT_STRING);
    mpv.observe("fullscreen", mpv::FORMAT_FLAG);
    mpv.observe("idle-active", mpv::FORMAT_FLAG);
    for p in ["time-pos", "duration", "volume", "demuxer-cache-time", "speed"] {
        mpv.observe(p, mpv::FORMAT_DOUBLE);
    }
    mpv.observe("pause", mpv::FORMAT_FLAG);
    mpv.observe("mute", mpv::FORMAT_FLAG);
    mpv.observe("sid", mpv::FORMAT_STRING);
    mpv.observe("path", mpv::FORMAT_STRING);
    mpv.observe("eof-reached", mpv::FORMAT_FLAG);
    // Por si alguna versión de mpv deja su ventana habilitada y se queda con
    // el ratón: mismas acciones que en `wndproc`.
    for (key, cmd) in MOUSE_FALLBACK {
        mpv.command(&["keybind", key, cmd]);
    }
    mpv.set_wakeup_callback(on_mpv_wakeup, hwnd);
    Ok(mpv)
}

/// Se llama desde un hilo de mpv: solo avisa al hilo de la UI.
extern "C" fn on_mpv_wakeup(hwnd: *mut c_void) {
    unsafe { PostMessageW(hwnd, WM_MPV_WAKEUP, 0, 0) };
}

fn with_mpv(f: impl FnOnce(&Mpv)) {
    STATE.with(|s| {
        if let Ok(s) = s.try_borrow() {
            if let Some(st) = s.as_ref() {
                f(&st.mpv);
            }
        }
    });
}

fn open_path(path: &OsString) {
    let p = path.to_string_lossy().into_owned();
    with_mpv(|m| m.command_async(&["loadfile", &p]));
}

fn handle_mpv_events(hwnd: HWND) {
    // Vaciar la cola primero y actuar después, para no reentrar en el estado.
    let mut events = Vec::new();
    with_mpv(|m| {
        while let Some(ev) = m.poll_event() {
            events.push(ev);
        }
    });
    for ev in events {
        match ev {
            Event::Shutdown => unsafe {
                DestroyWindow(hwnd);
            },
            Event::PropertyString(name, value) if name == "media-title" => {
                let title = match value {
                    Some(t) if !t.is_empty() => format!("{t} — {APP_NAME}"),
                    _ => APP_NAME.to_string(),
                };
                let w = wide(title);
                unsafe { SetWindowTextW(hwnd, w.as_ptr()) };
            }
            Event::PropertyFlag(name, on) if name == "fullscreen" => {
                set_fullscreen(hwnd, on);
                overlay::update_state(|s| s.fullscreen = on);
                overlay::reposition();
                overlay::poke();
                unsafe {
                    SetForegroundWindow(hwnd);
                    SetFocus(hwnd);
                }
            }
            Event::PropertyFlag(name, idle) if name == "idle-active" => {
                IDLE.with(|i| i.set(idle));
                show_idle_hint(idle);
                overlay::set_idle(idle);
            }
            Event::PropertyFlag(name, eof) if name == "eof-reached" => EOF.with(|e| e.set(eof)),
            Event::PropertyFlag(name, paused) if name == "pause" => {
                PAUSED.with(|p| p.set(paused));
                overlay::update_state(|s| s.paused = paused);
                overlay::poke();
            }
            Event::PropertyFlag(name, muted) if name == "mute" => {
                MUTED.with(|x| x.set(muted));
                overlay::update_state(|s| s.muted = muted);
            }
            Event::PropertyString(name, value) if name == "sid" => {
                let on = value.is_some_and(|v| v != "no" && v != "false");
                overlay::update_state(|s| s.subtitles_on = on);
            }
            Event::PropertyDouble(name, value) => {
                let v = value.unwrap_or(0.0);
                match name.as_str() {
                    "time-pos" => {
                        // Un salto (teclado, doble clic…) enseña la barra un momento.
                        if (v - LAST_TIME.with(|t| t.replace(v))).abs() > 2.0 {
                            overlay::poke();
                        }
                        overlay::set_time(v);
                    }
                    "duration" => overlay::update_state(|s| s.duration = v),
                    "demuxer-cache-time" => overlay::update_state(|s| s.buffered = v),
                    "volume" => {
                        VOLUME.with(|x| x.set(v));
                        overlay::update_state(|s| s.volume = v);
                    }
                    "speed" => SPEED.with(|s| s.set(if v > 0.0 { v } else { 1.0 })),
                    _ => {}
                }
            }
            Event::PlaybackRestart => {
                seek_done();
                check_resumed_at_end();
            }
            Event::PropertyString(name, value) if name == "path" => {
                overlay::reset_preview();
                let thumbs = overlay::theme().is_some_and(|t| t.thumbnails);
                crate::preview::set_path(value.clone(), thumbs);
                RESUME_CHECK.with(|r| r.set(true));
                // El giro es de cada vídeo: el siguiente empieza sin girar.
                if ROTATION.with(|r| r.get()) != 0 {
                    set_rotation(0, false);
                }
                find_siblings(hwnd, value);
            }
            Event::ClientMessage(args) => match args.first().map(String::as_str) {
                Some("vidnamic-open") => open_dialog(hwnd),
                Some("vidnamic-menu") => show_menu(hwnd),
                Some("vidnamic-settings") => open_settings(hwnd),
                Some("vidnamic-click") => video_click(hwnd),
                Some("vidnamic-dblclick") => video_double_click(),
                Some("vidnamic-volume") => {
                    if let Some(step) = args.get(1).and_then(|v| v.parse().ok()) {
                        change_volume(step);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

/// Pantalla completa sin bordes, gestionada por nosotros porque mpv no puede
/// cambiar el tamaño de una ventana que no es suya.
fn set_fullscreen(hwnd: HWND, on: bool) {
    FULLSCREEN.with(|f| f.set(on));
    let mut placement: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
    let already = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let st = s.as_mut().unwrap();
        let already = st.fullscreen == on;
        st.fullscreen = on;
        if !already && !on {
            placement = st.placement;
        }
        already
    });
    if already {
        return;
    }
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        if on {
            let mut saved: WINDOWPLACEMENT = std::mem::zeroed();
            saved.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            GetWindowPlacement(hwnd, &mut saved);
            STATE.with(|s| s.borrow_mut().as_mut().unwrap().placement = saved);

            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
            let r = mi.rcMonitor;
            SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW as isize));
            SetWindowPos(
                hwnd,
                HWND_TOP,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
        } else {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_OVERLAPPEDWINDOW as isize);
            SetWindowPlacement(hwnd, &placement);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
        }
    }
}

fn config_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(APP_NAME).join("config.ini")
}

fn config_mtime() -> Option<std::time::SystemTime> {
    std::fs::metadata(config_path()).and_then(|m| m.modified()).ok()
}

fn load_config() -> Theme {
    let t = Theme::load(&config_path());
    CONFIG_MTIME.with(|c| c.set(config_mtime()));
    t
}

fn smoothness_options(theme: &Theme) -> [(&'static str, &'static str); 3] {
    let high = theme.smoothness == "alta";
    [
        ("video-sync", "display-resample"),
        ("interpolation", if high { "yes" } else { "no" }),
        ("tscale", "oversample"),
    ]
}

/// Aplica un tema: barra, fluidez y, si `save`, lo guarda en config.ini.
fn apply_theme(theme: Theme, save: bool) {
    if save {
        let _ = theme.save(&config_path());
        CONFIG_MTIME.with(|c| c.set(config_mtime()));
    }
    PRECISE_SEEK.with(|p| p.set(theme.precise_seek));
    KEYMAP.with(|k| *k.borrow_mut() = keys::keymap(&theme.shortcuts));
    with_mpv(|m| {
        for (k, v) in smoothness_options(&theme) {
            m.set_property(k, v);
        }
        m.set_property("save-position-on-quit", if theme.remember_position { "yes" } else { "no" });
    });
    crate::settings::set_theme(&theme);
    overlay::set_theme(theme);
}

fn open_settings(hwnd: HWND) {
    if let Some(theme) = overlay::theme() {
        crate::settings::open(hwnd, theme);
    }
}

/// Ponerse como reproductor predeterminado de todos los formatos, en un hilo
/// aparte (son unas decenas de claves del registro).
fn make_default(hwnd: HWND) {
    let target = hwnd as isize;
    std::thread::spawn(move || {
        let n = crate::defaults::make_default();
        unsafe { PostMessageW(target as HWND, WM_DEFAULTS_DONE, n, 0) };
    });
}

fn defaults_done(hwnd: HWND, n: usize) {
    let total = crate::defaults::VIDEO_EXTS.len();
    if n >= total {
        crate::settings::set_default_status(&format!("Listo: Vidnamic abre los {total} formatos de vídeo"));
        osd("Vidnamic es tu reproductor predeterminado");
    } else {
        // Windows 11 reciente solo acepta el cambio desde Configuración:
        // abrimos la ficha de Vidnamic, donde un botón lo hace de una vez.
        crate::settings::set_default_status(&format!(
            "Windows pide confirmarlo: pulsa \"Establecer como predeterminado\" en la ventana que se ha abierto ({n}/{total})"
        ));
        open_default_apps(hwnd);
    }
}

/// Ficha de Vidnamic en Configuración > Aplicaciones predeterminadas: en
/// Windows 11 el botón de arriba la pone para todos los formatos de una vez.
fn open_default_apps(hwnd: HWND) {
    let uri = wide(format!("ms-settings:defaultapps?registeredAppUser={APP_NAME}"));
    let verb = wide("open");
    unsafe { ShellExecuteW(hwnd, verb.as_ptr(), uri.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}

fn open_config_file(hwnd: HWND) {
    let path = wide(config_path());
    let verb = wide("open");
    unsafe { ShellExecuteW(hwnd, verb.as_ptr(), path.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}

/// Ratón en la ventana de mpv (solo si mpv la deja habilitada).
const MOUSE_FALLBACK: &[(&str, &str)] = &[
    ("MBTN_LEFT", "script-message vidnamic-click"),
    ("MBTN_LEFT_DBL", "script-message vidnamic-dblclick"),
    ("MBTN_RIGHT", "script-message vidnamic-menu"),
    ("WHEEL_UP", "script-message vidnamic-volume 5"),
    ("WHEEL_DOWN", "script-message vidnamic-volume -5"),
];

fn osd(text: &str) {
    with_mpv(|m| m.command(&["show-text", text, "1200"]));
}

/// Reproducir/pausar. Al final del vídeo, "reproducir" vuelve a empezar
/// (como YouTube o el reproductor de Windows) en vez de no hacer nada.
fn toggle_pause() {
    if IDLE.with(|i| i.get()) {
        return;
    }
    if EOF.with(|e| e.get()) && PAUSED.with(|p| p.get()) {
        with_mpv(|m| {
            m.command_async(&["seek", "0", "absolute+exact"]);
            m.set_property("pause", "no");
        });
    } else {
        with_mpv(|m| m.command_async(&["cycle", "pause"]));
    }
}

/// Al terminar, mpv se queda en pausa en el último fotograma. Si desde ahí
/// vuelves atrás (barra, teclado), seguir reproduciendo como YouTube en vez
/// de quedarse parado en el fotograma ("como que no carga").
fn resume_if_ended() {
    if EOF.with(|e| e.get()) && PAUSED.with(|p| p.get()) {
        with_mpv(|m| m.set_property("pause", "no"));
    }
}

fn seek_relative(secs: f64) {
    if IDLE.with(|i| i.get()) {
        return;
    }
    if secs < 0.0 {
        resume_if_ended();
    }
    with_mpv(|m| m.command_async(&["seek", &secs.to_string(), "relative+exact"]));
    overlay::poke();
}

fn change_volume(step: f64) {
    let v = (VOLUME.with(|x| x.get()) + step).clamp(0.0, 100.0).round();
    VOLUME.with(|x| x.set(v));
    with_mpv(|m| {
        m.set_property("mute", "no");
        m.set_property("volume", &v.to_string());
    });
    overlay::update_state(|s| {
        s.volume = v;
        s.muted = false;
    });
    osd(&format!("Volumen {v:.0} %"));
}

fn change_speed(factor: Option<f64>) {
    let s = match factor {
        Some(f) => (SPEED.with(|s| s.get()) * f).clamp(0.1, 8.0),
        None => 1.0,
    };
    // Redondear a centésimas para que 1.1 * 1/1.1 vuelva a ser 1.
    let s = (s * 100.0).round() / 100.0;
    SPEED.with(|x| x.set(s));
    with_mpv(|m| m.set_property("speed", &s.to_string()));
    osd(&format!("Velocidad {s:.2}×"));
}

/// Clic en el vídeo: pausa al instante (sin esperar a ver si es doble clic).
fn video_click(hwnd: HWND) {
    if IDLE.with(|i| i.get()) {
        open_dialog(hwnd);
    } else {
        toggle_pause();
    }
}

/// Doble clic: deshace la pausa del primer clic y cambia a pantalla completa.
fn video_double_click() {
    if !IDLE.with(|i| i.get()) {
        toggle_pause();
        with_mpv(|m| m.command_async(&["cycle", "fullscreen"]));
    }
}

fn run_action(hwnd: HWND, a: Action) {
    use Action::*;
    match a {
        PlayPause => toggle_pause(),
        Back5 => seek_relative(-5.0),
        Forward5 => seek_relative(5.0),
        Back1 => seek_relative(-1.0),
        Forward1 => seek_relative(1.0),
        Back10 => seek_relative(-10.0),
        Forward10 => seek_relative(10.0),
        Back60 => seek_relative(-60.0),
        Forward60 => seek_relative(60.0),
        FramePrev => with_mpv(|m| m.command_async(&["frame-back-step"])),
        FrameNext => with_mpv(|m| m.command_async(&["frame-step"])),
        VolumeUp => change_volume(5.0),
        VolumeDown => change_volume(-5.0),
        Mute => {
            let muted = !MUTED.with(|x| x.get());
            with_mpv(|m| m.set_property("mute", if muted { "yes" } else { "no" }));
            osd(if muted { "Silenciado" } else { "Sonido activado" });
        }
        Fullscreen => with_mpv(|m| m.command_async(&["cycle", "fullscreen"])),
        ExitFullscreen => {
            if FULLSCREEN.with(|f| f.get()) {
                with_mpv(|m| m.set_property("fullscreen", "no"));
            }
        }
        Start => {
            resume_if_ended();
            with_mpv(|m| m.command_async(&["seek", "0", "absolute+exact"]));
            overlay::poke();
        }
        SpeedDown => change_speed(Some(1.0 / 1.1)),
        SpeedUp => change_speed(Some(1.1)),
        SpeedReset => change_speed(None),
        NextSubtitle => with_mpv(|m| m.command_async(&["cycle", "sub"])),
        ToggleSubtitles => with_mpv(|m| m.command_async(&["cycle", "sub-visibility"])),
        NextAudio => with_mpv(|m| m.command_async(&["cycle", "audio"])),
        RotateRight => set_rotation(ROTATION.with(|r| r.get()) + 90, true),
        RotateLeft => set_rotation(ROTATION.with(|r| r.get()) - 90, true),
        PrevVideo => open_neighbour(-1),
        NextVideo => open_neighbour(1),
        Screenshot => with_mpv(|m| {
            m.command_async(&["screenshot"]);
            m.command(&["show-text", "Captura guardada en Imágenes › Vidnamic", "1500"]);
        }),
        Open => open_dialog(hwnd),
        Settings => open_settings(hwnd),
        Quit => unsafe {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        },
    }
}

/// WM_KEYDOWN / WM_SYSKEYDOWN. Devuelve falso si la tecla no es un atajo
/// (para que Windows haga lo suyo, como Alt+F4).
fn handle_key(hwnd: HWND, vk: u16, repeat: bool) -> bool {
    let Some(name) = keys::name_from_vk(vk) else { return false };
    if let Some(a) = KEYMAP.with(|k| k.borrow().get(&name).copied()) {
        if !repeat || keys::def(a).repeat {
            run_action(hwnd, a);
        }
        return true;
    }
    // 0…9: ir al 0 %…90 % del vídeo.
    if name.len() == 1 && name.as_bytes()[0].is_ascii_digit() && !IDLE.with(|i| i.get()) {
        let pct = (name.as_bytes()[0] - b'0') as u32 * 10;
        resume_if_ended();
        with_mpv(|m| m.command_async(&["seek", &pct.to_string(), "absolute-percent+exact"]));
        overlay::poke();
        return true;
    }
    false
}

/// Cada segundo: si config.ini ha cambiado en disco, recargarlo.
fn check_config() {
    let now = config_mtime();
    if now.is_some() && now != CONFIG_MTIME.with(|c| c.get()) {
        apply_theme(load_config(), false);
        with_mpv(|m| m.command(&["show-text", "Configuración aplicada", "1200"]));
    }
}

fn show_menu(hwnd: HWND) {
    use crate::menu::{self, Choice};
    let Some(mut theme) = overlay::theme() else { return };
    let cur = menu::Current {
        preset: &theme.preset.clone(),
        accent: theme.accent.to_hex(),
        speed: SPEED.with(|s| s.get()),
        show_remaining: theme.show_remaining,
        smooth: theme.smoothness == "alta",
        has_prev: NEIGHBOURS.with(|n| n.borrow().0.is_some()),
        has_next: NEIGHBOURS.with(|n| n.borrow().1.is_some()),
        rotation: ROTATION.with(|r| r.get()),
    };
    let Some(choice) = menu::show(hwnd, &cur) else { return };
    match choice {
        Choice::Open => open_dialog(hwnd),
        Choice::PrevVideo => open_neighbour(-1),
        Choice::NextVideo => open_neighbour(1),
        Choice::Settings => open_settings(hwnd),
        Choice::Preset(p) => apply_theme(theme.with_preset(p), true),
        Choice::Accent(hex) => {
            theme.accent = Color::parse(hex).unwrap_or(theme.accent);
            apply_theme(theme, true);
        }
        Choice::Speed(s) => with_mpv(|m| m.set_property("speed", &s.to_string())),
        Choice::NextSubtitle => with_mpv(|m| m.command(&["cycle", "sub"])),
        Choice::SubtitlesOff => with_mpv(|m| m.set_property("sid", "no")),
        Choice::Rotate(deg) => set_rotation(deg, true),
        Choice::NextAudio => with_mpv(|m| m.command(&["cycle", "audio"])),
        Choice::ToggleRemaining => {
            theme.show_remaining = !theme.show_remaining;
            apply_theme(theme, true);
        }
        Choice::ToggleSmooth => {
            theme.smoothness = if theme.smoothness == "alta" { "normal".into() } else { "alta".into() };
            let msg = if theme.smoothness == "alta" { "Fluidez alta" } else { "Fluidez normal" };
            apply_theme(theme, true);
            with_mpv(|m| m.command(&["show-text", msg, "1200"]));
        }
        Choice::EditConfig => open_config_file(hwnd),
        Choice::CheckUpdates => {
            with_mpv(|m| m.command(&["show-text", "Buscando actualizaciones…", "3000"]));
            check_updates(hwnd, true, 0);
        }
        Choice::About => with_mpv(|m| {
            m.command(&["show-text", &format!("Vidnamic v{}", crate::update::CURRENT), "2000"])
        }),
    }
}

/// Salto desde la barra. Mientras se arrastra se manda un salto cada vez y
/// el siguiente espera a que mpv muestre el fotograma del anterior; así cada
/// posición se ve exacta y no se acumulan saltos atrasados.
fn request_seek(t: f64, final_: bool) {
    let busy = SEEK_BUSY.with(|b| b.get()).is_some_and(|since| since.elapsed().as_millis() < 700);
    if busy && !final_ {
        SEEK_PENDING.with(|p| p.set(Some((t, false))));
        return;
    }
    if final_ {
        resume_if_ended();
    }
    let mode = if final_ || PRECISE_SEEK.with(|p| p.get()) { "absolute+exact" } else { "absolute+keyframes" };
    SEEK_PENDING.with(|p| p.set(None));
    SEEK_BUSY.with(|b| b.set(Some(std::time::Instant::now())));
    with_mpv(|m| m.command_async(&["seek", &format!("{t:.3}"), mode]));
}

fn seek_done() {
    SEEK_BUSY.with(|b| b.set(None));
    if let Some((t, f)) = SEEK_PENDING.with(|p| p.take()) {
        request_seek(t, f);
    }
}

fn overlay_action(hwnd: HWND, action: usize, value: isize) {
    use crate::overlay::*;
    let secs = |ms: isize| ms as f64 / 1000.0;
    match action {
        ACT_TOGGLE_PAUSE => with_mpv(|m| m.command(&["cycle", "pause"])),
        ACT_SEEK_FAST => request_seek(secs(value), false),
        ACT_SEEK_EXACT => request_seek(secs(value), true),
        ACT_PREV_VIDEO => open_neighbour(-1),
        ACT_NEXT_VIDEO => open_neighbour(1),
        ACT_FRAME_BACK => with_mpv(|m| m.command(&["frame-back-step"])),
        ACT_FRAME_FORWARD => with_mpv(|m| m.command(&["frame-step"])),
        ACT_VOLUME => with_mpv(|m| {
            m.set_property("mute", "no");
            m.set_property("volume", &value.to_string());
        }),
        ACT_VOLUME_STEP => change_volume(value as f64),
        ACT_TOGGLE_MUTE => with_mpv(|m| m.command(&["cycle", "mute"])),
        ACT_CYCLE_SUB => with_mpv(|m| m.command(&["cycle", "sub"])),
        ACT_FULLSCREEN => with_mpv(|m| m.command(&["cycle", "fullscreen"])),
        ACT_MENU => show_menu(hwnd),
        _ => {}
    }
}

/// Pantalla de inicio cuando no hay vídeo.
fn show_idle_hint(idle: bool) {
    with_mpv(|m| {
        if idle {
            m.command(&[
                "show-text",
                "Vidnamic\n\nArrastra un vídeo aquí, haz clic o pulsa Ctrl+O para abrir",
                "2147483647",
            ]);
        } else {
            m.command(&["show-text", "", "1"]);
        }
    });
}

/// Diálogo "Abrir" de Windows.
fn open_dialog(hwnd: HWND) {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let filter: Vec<u16> = "Vídeos\0*.mp4;*.m4v;*.mkv;*.mk3d;*.webm;*.avi;*.mov;*.qt;*.wmv;*.flv;*.mpg;*.mpeg;*.m2v;*.ts;*.m2t;*.m2ts;*.mts;*.3gp;*.3g2;*.ogv;*.ogm;*.vob;*.divx;*.asf;*.rm;*.rmvb;*.f4v;*.hevc;*.h265;*.265;*.h264;*.264;*.mxf;*.y4m\0Todos los archivos\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut buf = vec![0u16; 32768];
    let title = wide("Abrir vídeo");
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER;
    if unsafe { GetOpenFileNameW(&mut ofn) } != 0 {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        open_path(&OsString::from_wide(&buf[..len]));
    }
}

fn start_update_check(hwnd: HWND) {
    if std::env::var_os("VIDNAMIC_NO_UPDATE").is_some() {
        return;
    }
    update::cleanup_old();
    check_updates(hwnd, false, UPDATE_CHECK_DELAY_MS);
    unsafe { SetTimer(hwnd, TIMER_UPDATES, UPDATE_RECHECK_MS, None) };
}

/// Consulta GitHub en un hilo aparte. Si `manual`, también avisa cuando no
/// hay nada nuevo.
fn check_updates(hwnd: HWND, manual: bool, delay_ms: u64) {
    let hwnd = hwnd as isize; // HWND no es Send; se pasa como número.
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        match update::check() {
            Some(tag) => {
                let ptr = Box::into_raw(Box::new(tag)) as LPARAM;
                if unsafe { PostMessageW(hwnd as HWND, WM_UPDATE_AVAILABLE, 0, ptr) } == 0 {
                    drop(unsafe { Box::from_raw(ptr as *mut String) });
                }
            }
            None if manual => unsafe {
                PostMessageW(hwnd as HWND, WM_UPDATE_NONE, 0, 0);
            },
            None => {}
        }
    });
}

fn start_update_install(hwnd: HWND) {
    let Some(tag) = PENDING_UPDATE.with(|p| p.borrow().clone()) else { return };
    toast::show(hwnd, toast::State::Installing(tag.clone()));
    let hwnd = hwnd as isize;
    std::thread::spawn(move || {
        let result: Box<Result<update::Ready, String>> = Box::new(update::apply(&tag));
        let ptr = Box::into_raw(result) as LPARAM;
        if unsafe { PostMessageW(hwnd as HWND, WM_UPDATE_DONE, 0, ptr) } == 0 {
            drop(unsafe { Box::from_raw(ptr as *mut Result<update::Ready, String>) });
        }
    });
}

/// Abre la versión nueva (o su instalador) en el mismo vídeo y cierra esta;
/// al cerrar, mpv guarda la posición y la nueva continúa desde ahí.
fn relaunch(hwnd: HWND, ready: update::Ready) {
    let mut path = None;
    with_mpv(|m| path = m.get_property("path"));
    let mut cmd;
    match ready {
        update::Ready::Relaunch(exe) => {
            cmd = std::process::Command::new(exe);
            cmd.arg("--after-update").arg(std::process::id().to_string());
            if let Some(p) = path {
                cmd.arg(p);
            }
        }
        update::Ready::RunInstaller(setup) => {
            // /SILENT muestra solo la barra de progreso; el instalador cierra
            // esta instancia si sigue abierta y reabre el vídeo al terminar.
            cmd = std::process::Command::new(setup);
            cmd.args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE=1"]);
            if let Some(p) = path {
                cmd.arg(format!("/OPEN={p}"));
            }
        }
    }
    match cmd.spawn() {
        Ok(_) => with_mpv(|m| m.command_async(&["quit"])),
        Err(e) => toast::show(hwnd, toast::State::Failed(format!("no se pudo reabrir: {e}"))),
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MPV_WAKEUP => {
            handle_mpv_events(hwnd);
            0
        }
        WM_UPDATE_AVAILABLE => {
            let tag = *Box::from_raw(lparam as *mut String);
            crate::settings::set_status(&format!("Hay una versión nueva: {tag}"));
            PENDING_UPDATE.with(|p| *p.borrow_mut() = Some(tag.clone()));
            toast::show(hwnd, toast::State::Available(tag));
            0
        }
        WM_TOAST_ACTION if wparam == ACTION_UPDATE => {
            if !matches!(toast::current_state(), Some(toast::State::Installing(_))) {
                start_update_install(hwnd);
            }
            0
        }
        WM_UPDATE_DONE => {
            match *Box::from_raw(lparam as *mut Result<update::Ready, String>) {
                Ok(ready) => relaunch(hwnd, ready),
                Err(e) => toast::show(hwnd, toast::State::Failed(e)),
            }
            0
        }
        WM_OVERLAY_ACTION => {
            overlay_action(hwnd, wparam, lparam);
            0
        }
        WM_TIMER if wparam == TIMER_UPDATES => {
            // No interrumpir si ya hay un aviso o una instalación en marcha.
            let auto = overlay::theme().is_some_and(|t| t.auto_update);
            if auto && toast::current_state().is_none() {
                check_updates(hwnd, false, 0);
            }
            0
        }
        WM_SIBLINGS => {
            siblings_found(*Box::from_raw(lparam as *mut Siblings));
            0
        }
        WM_DEFAULTS_DONE => {
            defaults_done(hwnd, wparam);
            0
        }
        WM_UPDATE_NONE => {
            let msg = format!("Tienes la última versión (v{})", update::CURRENT);
            with_mpv(|m| m.command(&["show-text", &msg, "2500"]));
            crate::settings::set_status("Tienes la última versión");
            0
        }
        crate::settings::WM_SETTINGS_CHANGED => {
            let theme = *Box::from_raw(lparam as *mut Theme);
            apply_theme(theme, true);
            0
        }
        crate::settings::WM_SETTINGS_ACTION => {
            match wparam {
                crate::settings::ACTION_CHECK_UPDATES => check_updates(hwnd, true, 0),
                crate::settings::ACTION_OPEN_CONFIG => open_config_file(hwnd),
                crate::settings::ACTION_MAKE_DEFAULT => make_default(hwnd),
                _ => {}
            }
            0
        }
        WM_TIMER if wparam == TIMER_CONFIG => {
            check_config();
            0
        }
        WM_MOVE | WM_SIZE => {
            toast::reposition();
            overlay::reposition();
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_COPYDATA => {
            let cds = &*(lparam as *const COPYDATASTRUCT);
            if cds.dwData == COPYDATA_OPEN && !cds.lpData.is_null() {
                let units = std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2);
                open_path(&OsString::from_wide(units));
            }
            1
        }
        WM_DROPFILES => {
            let hdrop = wparam as HDROP;
            let len = DragQueryFileW(hdrop, 0, std::ptr::null_mut(), 0);
            if len > 0 {
                let mut buf = vec![0u16; len as usize + 1];
                DragQueryFileW(hdrop, 0, buf.as_mut_ptr(), buf.len() as u32);
                buf.truncate(len as usize);
                open_path(&OsString::from_wide(&buf));
            }
            DragFinish(hdrop);
            0
        }
        WM_ACTIVATE => {
            if wparam != 0 {
                SetFocus(hwnd);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let repeat = lparam & (1 << 30) != 0;
            if handle_key(hwnd, wparam as u16, repeat) {
                0
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        // Con Alt pulsado, que Windows no pite por la tecla.
        WM_SYSCHAR if KEYMAP.with(|k| !k.borrow().is_empty()) && wparam == VK_RETURN_CHAR => 0,
        WM_LBUTTONDOWN => {
            video_click(hwnd);
            0
        }
        WM_LBUTTONDBLCLK => {
            video_double_click();
            0
        }
        WM_RBUTTONUP => {
            show_menu(hwnd);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as i16;
            change_volume(if delta > 0 { 5.0 } else { -5.0 });
            0
        }
        WM_MOUSEMOVE => {
            overlay::mouse_activity();
            0
        }
        WM_SETCURSOR if (lparam & 0xFFFF) as u32 == HTCLIENT && overlay::cursor_hidden() => {
            SetCursor(std::ptr::null_mut());
            1
        }
        WM_CLOSE => {
            // "quit" guarda la posición; mpv responde con SHUTDOWN y entonces cerramos.
            // Si el vídeo ya ha terminado, no guardarla: la próxima vez empieza de cero.
            let mut sent = false;
            with_mpv(|m| {
                let ended = EOF.with(|e| e.get()) || time_and_duration(m).is_some_and(|(t, d)| near_end(t, d));
                if ended {
                    m.set_property("save-position-on-quit", "no");
                    m.command(&["delete-watch-later-config"]);
                }
                m.command_async(&["quit"]);
                sent = true;
            });
            if !sent {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            toast::hide();
            overlay::destroy();
            STATE.with(|s| s.borrow_mut().take()); // mpv_terminate_destroy
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

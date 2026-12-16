//! Ventana Win32 mínima que aloja a libmpv.
//!
//! No hay framework de UI: una ventana nativa negra que aparece al instante,
//! y libmpv pinta el vídeo dentro con D3D11. Los controles en pantalla (OSC)
//! y los atajos de teclado son los de mpv.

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
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::mpv::{self, Event, Mpv};
use crate::toast::{self, ACTION_UPDATE, WM_TOAST_ACTION};
use crate::update;

const CLASS_NAME: &str = "VidnamicWindow";
const APP_NAME: &str = "Vidnamic";
const WM_MPV_WAKEUP: u32 = WM_APP + 1;
/// lparam: Box<String> con la etiqueta de la versión nueva.
const WM_UPDATE_AVAILABLE: u32 = WM_APP + 2;
/// lparam: Box<Result<update::Ready, String>> con el resultado de prepararla.
const WM_UPDATE_DONE: u32 = WM_APP + 3;
/// Retraso antes de consultar GitHub, para no competir con el primer fotograma.
const UPDATE_CHECK_DELAY_MS: u64 = 3000;
const COPYDATA_OPEN: usize = 0x5644_4E01; // "VDN" + 1

struct State {
    mpv: Mpv,
    fullscreen: bool,
    placement: WINDOWPLACEMENT,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// No hay vídeo cargado.
    static IDLE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Versión que ofrece el aviso de actualización.
    static PENDING_UPDATE: RefCell<Option<String>> = const { RefCell::new(None) };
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
    let mpv = match init_mpv(hwnd) {
        Ok(m) => m,
        Err(e) => return error_box(&format!("No se pudo iniciar libmpv:\n{e}")),
    };
    if let Some(f) = &file {
        mpv.command_async(&["loadfile", &f.to_string_lossy()]);
    }
    start_update_check(hwnd);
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
            style: CS_HREDRAW | CS_VREDRAW,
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

fn init_mpv(hwnd: HWND) -> Result<Mpv, String> {
    let mpv = Mpv::create().ok_or("mpv_create devolvió NULL")?;
    mpv.set_option_i64("wid", hwnd as i64)?;

    // Arranque rápido: no leer mpv.conf del usuario y no sondear
    // youtube-dl/yt-dlp (lo más lento del arranque de mpv). Los scripts
    // integrados (la barra de controles) sí se cargan.
    mpv.set_option("config", "no")?;
    mpv.set_option("ytdl", "no")?;

    // Vídeo en la GPU.
    mpv.set_option("vo", "gpu-next")?;
    mpv.set_option("gpu-api", "d3d11")?;
    mpv.set_option("hwdec", "auto-safe")?;

    // Interfaz: barra de controles inferior (play/pausa, barra de progreso,
    // tiempo, volumen, subtítulos, pantalla completa) que aparece al mover
    // el ratón, y atajos estándar de mpv.
    mpv.set_option("osc", "yes")?;
    mpv.set_option(
        "script-opts",
        "osc-layout=bottombar,osc-seekbarstyle=bar,osc-hidetimeout=1500,osc-fadeduration=150,\
         osc-deadzonesize=0,osc-minmousemove=1,osc-idlescreen=no,osc-windowcontrols=no,\
         osc-boxalpha=60,osc-timetotal=yes",
    )?;
    mpv.set_option("osd-font", "Segoe UI")?;
    mpv.set_option("osd-font-size", "30")?;
    mpv.set_option("osd-bar", "yes")?;
    mpv.set_option("input-default-bindings", "yes")?;
    mpv.set_option("input-vo-keyboard", "yes")?;
    mpv.set_option("cursor-autohide", "1000")?;

    // Comportamiento de reproductor de escritorio.
    mpv.set_option("idle", "yes")?;
    mpv.set_option("force-window", "yes")?;
    mpv.set_option("keep-open", "yes")?;

    // Recordar la posición de cada vídeo.
    mpv.set_option("save-position-on-quit", "yes")?;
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
    // Atajos propios: Ctrl+O abre un vídeo; clic pausa (o abre si no hay vídeo).
    mpv.command(&["keybind", "ctrl+o", "script-message vidnamic-open"]);
    mpv.command(&["keybind", "MBTN_LEFT", "script-message vidnamic-click"]);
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
            Event::PropertyFlag(name, on) if name == "fullscreen" => set_fullscreen(hwnd, on),
            Event::PropertyFlag(name, idle) if name == "idle-active" => {
                IDLE.with(|i| i.set(idle));
                show_idle_hint(idle);
            }
            Event::ClientMessage(args) => match args.first().map(String::as_str) {
                Some("vidnamic-open") => open_dialog(hwnd),
                Some("vidnamic-click") => {
                    if IDLE.with(|i| i.get()) {
                        open_dialog(hwnd);
                    } else {
                        with_mpv(|m| m.command(&["cycle", "pause"]));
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
    let filter: Vec<u16> = "Vídeos\0*.mp4;*.m4v;*.mkv;*.webm;*.avi;*.mov;*.wmv;*.flv;*.mpg;*.mpeg;*.m2v;*.ts;*.m2ts;*.mts;*.3gp;*.3g2;*.ogv;*.vob;*.divx;*.asf;*.rm;*.rmvb;*.f4v;*.hevc\0Todos los archivos\0*.*\0\0"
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
    let hwnd = hwnd as isize; // HWND no es Send; se pasa como número.
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(UPDATE_CHECK_DELAY_MS));
        if let Some(tag) = update::check() {
            let ptr = Box::into_raw(Box::new(tag)) as LPARAM;
            if unsafe { PostMessageW(hwnd as HWND, WM_UPDATE_AVAILABLE, 0, ptr) } == 0 {
                drop(unsafe { Box::from_raw(ptr as *mut String) });
            }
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

fn focus_video(hwnd: HWND) {
    unsafe {
        let child = GetWindow(hwnd, GW_CHILD);
        if !child.is_null() {
            SetFocus(child);
        }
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
        WM_MOVE | WM_SIZE => {
            toast::reposition();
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
        WM_SETFOCUS | WM_ACTIVATE => {
            focus_video(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            // "quit" guarda la posición; mpv responde con SHUTDOWN y entonces cerramos.
            let mut sent = false;
            with_mpv(|m| {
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
            STATE.with(|s| s.borrow_mut().take()); // mpv_terminate_destroy
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

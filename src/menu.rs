//! Menú del clic derecho (y del botón ⋯ de la barra): estilo, color,
//! velocidad, pistas y ajustes, en modo oscuro como el resto de Windows 11.

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::theme::{ACCENTS, PRESETS};
use crate::win::wide;

pub enum Choice {
    Settings,
    Open,
    PrevVideo,
    NextVideo,
    Preset(&'static str),
    Accent(&'static str),
    Speed(f64),
    NextSubtitle,
    SubtitlesOff,
    NextAudio,
    /// Grados absolutos (0, 90, 180, 270).
    Rotate(i32),
    ToggleRemaining,
    ToggleSmooth,
    EditConfig,
    CheckUpdates,
    About,
}

const SPEEDS: &[f64] = &[0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// Menús oscuros (API no documentada de uxtheme que usan el Bloc de notas,
/// el Explorador y casi todas las apps modernas). Si no existe, se ignora.
pub fn enable_dark_menus() {
    unsafe {
        let name = wide("uxtheme.dll");
        let lib = LoadLibraryW(name.as_ptr());
        if lib.is_null() {
            return;
        }
        // 135 = SetPreferredAppMode(AllowDark = 1), 136 = FlushMenuThemes.
        if let Some(set_mode) = GetProcAddress(lib, 135 as *const u8) {
            let set_mode: extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            set_mode(1);
        }
        if let Some(flush) = GetProcAddress(lib, 136 as *const u8) {
            let flush: extern "system" fn() = std::mem::transmute(flush);
            flush();
        }
    }
}

pub struct Current<'a> {
    pub preset: &'a str,
    pub accent: String,
    pub speed: f64,
    pub show_remaining: bool,
    pub smooth: bool,
    pub has_prev: bool,
    pub has_next: bool,
    pub rotation: i32,
}

/// Muestra el menú en la posición del ratón y devuelve la opción elegida.
pub fn show(owner: HWND, cur: &Current) -> Option<Choice> {
    unsafe {
        let root = CreatePopupMenu();
        let add = |m: HMENU, id: usize, text: &str, checked: bool| {
            let w = wide(text);
            let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
            AppendMenuW(m, flags, id, w.as_ptr());
        };
        let sub = |m: HMENU, child: HMENU, text: &str| {
            let w = wide(text);
            AppendMenuW(m, MF_POPUP, child as usize, w.as_ptr());
        };
        let sep = |m: HMENU| {
            AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        };

        add(root, 1, "Abrir vídeo…\tCtrl+O", false);
        let nav = |m: HMENU, id: usize, text: &str, on: bool| {
            let w = wide(text);
            AppendMenuW(m, MF_STRING | if on { MF_ENABLED } else { MF_GRAYED }, id, w.as_ptr());
        };
        nav(root, 3, "Vídeo anterior de la carpeta\tRe Pág", cur.has_prev);
        nav(root, 4, "Vídeo siguiente de la carpeta\tAv Pág", cur.has_next);
        add(root, 2, "Ajustes…\tCtrl+,", false);
        sep(root);

        let styles = CreatePopupMenu();
        for (i, p) in PRESETS.iter().enumerate() {
            add(styles, 100 + i, crate::theme::preset_label(p), cur.preset == *p);
        }
        sub(root, styles, "Estilo");

        let accents = CreatePopupMenu();
        for (i, (name, hex)) in ACCENTS.iter().enumerate() {
            add(accents, 200 + i, name, cur.accent.eq_ignore_ascii_case(hex));
        }
        sub(root, accents, "Color");

        let speeds = CreatePopupMenu();
        for (i, s) in SPEEDS.iter().enumerate() {
            let label = if *s == 1.0 { "Normal".to_string() } else { format!("{s}×") };
            add(speeds, 300 + i, &label, (cur.speed - s).abs() < 0.01);
        }
        sub(root, speeds, "Velocidad");

        let tracks = CreatePopupMenu();
        add(tracks, 400, "Siguiente subtítulo\tC", false);
        add(tracks, 401, "Quitar subtítulos", false);
        add(tracks, 402, "Siguiente pista de audio\tA", false);
        sub(root, tracks, "Pistas");

        let rot = CreatePopupMenu();
        for (i, (deg, label)) in [(0, "Sin girar"), (90, "90° a la derecha\tR"), (180, "180°"), (270, "90° a la izquierda\tMayús+R")]
            .iter()
            .enumerate()
        {
            add(rot, 700 + i, label, cur.rotation == *deg);
        }
        sub(root, rot, "Girar vídeo");

        sep(root);
        add(root, 500, "Mostrar tiempo restante", cur.show_remaining);
        add(root, 501, "Fluidez alta (interpolar fotogramas)", cur.smooth);
        add(root, 502, "Editar configuración…", false);
        sep(root);
        add(root, 601, "Buscar actualizaciones", false);
        add(root, 600, &format!("Vidnamic v{}", crate::update::CURRENT), false);

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(owner);
        let id = TrackPopupMenu(root, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, 0, owner, std::ptr::null());
        DestroyMenu(root); // destruye también los submenús
        let id = id as usize;
        Some(match id {
            1 => Choice::Open,
            2 => Choice::Settings,
            3 => Choice::PrevVideo,
            4 => Choice::NextVideo,
            100..=199 => Choice::Preset(PRESETS.get(id - 100)?),
            200..=299 => Choice::Accent(ACCENTS.get(id - 200)?.1),
            300..=399 => Choice::Speed(*SPEEDS.get(id - 300)?),
            400 => Choice::NextSubtitle,
            401 => Choice::SubtitlesOff,
            402 => Choice::NextAudio,
            700..=703 => Choice::Rotate((id as i32 - 700) * 90),
            500 => Choice::ToggleRemaining,
            501 => Choice::ToggleSmooth,
            502 => Choice::EditConfig,
            600 => Choice::About,
            601 => Choice::CheckUpdates,
            _ => return None,
        })
    }
}

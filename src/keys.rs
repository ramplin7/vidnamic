//! Atajos de teclado editables.
//!
//! Vidnamic recibe el teclado él mismo (no mpv), así que los atajos
//! funcionan siempre, tenga el foco donde lo tenga dentro de la ventana, y se
//! pueden cambiar desde Ajustes. Los nombres de tecla son internos y en
//! inglés ("Ctrl+Left", "Space", ","); para mostrarlos se traducen.

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Action {
    PlayPause,
    Back5,
    Forward5,
    Back1,
    Forward1,
    Back10,
    Forward10,
    Back60,
    Forward60,
    FramePrev,
    FrameNext,
    VolumeUp,
    VolumeDown,
    Mute,
    Fullscreen,
    ExitFullscreen,
    Start,
    SpeedDown,
    SpeedUp,
    SpeedReset,
    NextSubtitle,
    ToggleSubtitles,
    NextAudio,
    Screenshot,
    PrevVideo,
    NextVideo,
    RotateRight,
    RotateLeft,
    Open,
    Settings,
    Quit,
}

pub struct Def {
    pub action: Action,
    /// Clave en config.ini (`atajo.<id>`).
    pub id: &'static str,
    pub label: &'static str,
    pub defaults: &'static [&'static str],
    /// Se repite al mantener pulsada la tecla.
    pub repeat: bool,
}

const fn d(action: Action, id: &'static str, label: &'static str, defaults: &'static [&'static str], repeat: bool) -> Def {
    Def { action, id, label, defaults, repeat }
}

pub const DEFS: &[Def] = &[
    d(Action::PlayPause, "reproducir", "Reproducir / pausar", &["Space", "K", "MediaPlayPause"], false),
    d(Action::Back5, "atras5", "Retroceder 5 s", &["Left"], true),
    d(Action::Forward5, "adelante5", "Avanzar 5 s", &["Right"], true),
    d(Action::Back1, "atras1", "Retroceder 1 s", &["Shift+Left"], true),
    d(Action::Forward1, "adelante1", "Avanzar 1 s", &["Shift+Right"], true),
    d(Action::Back10, "atras10", "Retroceder 10 s", &["J"], true),
    d(Action::Forward10, "adelante10", "Avanzar 10 s", &["L"], true),
    d(Action::Back60, "atras60", "Retroceder 1 min", &["Ctrl+Left"], true),
    d(Action::Forward60, "adelante60", "Avanzar 1 min", &["Ctrl+Right"], true),
    d(Action::FramePrev, "fotograma_anterior", "Fotograma anterior", &[","], true),
    d(Action::FrameNext, "fotograma_siguiente", "Fotograma siguiente", &["."], true),
    d(Action::VolumeUp, "subir_volumen", "Subir volumen", &["Up"], true),
    d(Action::VolumeDown, "bajar_volumen", "Bajar volumen", &["Down"], true),
    d(Action::Mute, "silenciar", "Silenciar", &["M", "MediaMute"], false),
    d(Action::Fullscreen, "pantalla_completa", "Pantalla completa", &["F", "Enter", "F11", "Alt+Enter"], false),
    d(Action::ExitFullscreen, "salir_pantalla_completa", "Salir de pantalla completa", &["Esc"], false),
    d(Action::Start, "inicio", "Volver al principio", &["Home"], false),
    d(Action::SpeedDown, "mas_lento", "Más lento", &["-", "["], true),
    d(Action::SpeedUp, "mas_rapido", "Más rápido", &["+", "]"], true),
    d(Action::SpeedReset, "velocidad_normal", "Velocidad normal", &["Backspace", "="], false),
    d(Action::NextSubtitle, "siguiente_subtitulo", "Cambiar subtítulos", &["C"], false),
    d(Action::ToggleSubtitles, "ocultar_subtitulos", "Mostrar / ocultar subtítulos", &["V"], false),
    d(Action::NextAudio, "siguiente_audio", "Cambiar pista de audio", &["A"], false),
    d(Action::Screenshot, "captura", "Captura de pantalla", &["S"], false),
    d(Action::PrevVideo, "video_anterior", "Vídeo anterior de la carpeta", &["PageUp", "Shift+P"], false),
    d(Action::NextVideo, "video_siguiente", "Vídeo siguiente de la carpeta", &["PageDown", "Shift+N"], false),
    d(Action::RotateRight, "girar_derecha", "Girar 90° a la derecha", &["R"], false),
    d(Action::RotateLeft, "girar_izquierda", "Girar 90° a la izquierda", &["Shift+R"], false),
    d(Action::Open, "abrir", "Abrir vídeo", &["Ctrl+O"], false),
    d(Action::Settings, "ajustes", "Ajustes", &["Ctrl+,"], false),
    d(Action::Quit, "salir", "Salir", &["Q", "Ctrl+W"], false),
];

pub fn def(a: Action) -> &'static Def {
    DEFS.iter().find(|d| d.action == a).unwrap()
}

/// Teclas de cada acción: las personalizadas o, si no hay, las de fábrica.
pub fn keys_for(custom: &BTreeMap<String, Vec<String>>, a: Action) -> Vec<String> {
    let d = def(a);
    custom.get(d.id).cloned().unwrap_or_else(|| d.defaults.iter().map(|s| s.to_string()).collect())
}

/// Tabla tecla -> acción para el reproductor.
pub fn keymap(custom: &BTreeMap<String, Vec<String>>) -> BTreeMap<String, Action> {
    let mut m = BTreeMap::new();
    for d in DEFS {
        for k in keys_for(custom, d.action) {
            m.insert(k, d.action);
        }
    }
    m
}

/// Cambia una tecla de `a`: `slot` es la posición (o el final para añadir
/// una nueva) y `None` la quita. La tecla deja de hacer cualquier otra cosa.
pub fn set_key(custom: &mut BTreeMap<String, Vec<String>>, a: Action, slot: usize, key: Option<&str>) {
    if let Some(k) = key {
        for d in DEFS.iter().filter(|d| d.action != a) {
            let mut ks = keys_for(custom, d.action);
            if ks.iter().any(|x| x == k) {
                ks.retain(|x| x != k);
                custom.insert(d.id.into(), ks);
            }
        }
    }
    let mut ks = keys_for(custom, a);
    match key {
        Some(k) if slot < ks.len() => ks[slot] = k.to_string(),
        Some(k) => ks.push(k.to_string()),
        None if slot < ks.len() => {
            ks.remove(slot);
        }
        None => {}
    }
    let mut seen = std::collections::BTreeSet::new();
    ks.retain(|k| seen.insert(k.clone()));
    custom.insert(def(a).id.into(), ks);
}

/// Nombre para mostrar: "Ctrl+Left" -> "Ctrl + ←".
pub fn display(key: &str) -> String {
    let mut rest = key;
    let mut parts = Vec::new();
    for (prefix, shown) in [("Ctrl+", "Ctrl"), ("Alt+", "Alt"), ("Shift+", "Mayús")] {
        if let Some(r) = rest.strip_prefix(prefix) {
            if !r.is_empty() {
                parts.push(shown.to_string());
                rest = r;
            }
        }
    }
    let base = match rest {
        "Space" => "Espacio",
        "Enter" => "Intro",
        "Left" => "←",
        "Right" => "→",
        "Up" => "↑",
        "Down" => "↓",
        "Backspace" => "Retroceso",
        "Home" => "Inicio",
        "End" => "Fin",
        "Delete" => "Supr",
        "PageUp" => "Re Pág",
        "PageDown" => "Av Pág",
        "MediaPlayPause" => "Tecla multimedia",
        "MediaMute" => "Tecla silencio",
        other => other,
    };
    parts.push(base.to_string());
    parts.join(" + ")
}

#[cfg(windows)]
pub use win::name_from_vk;

#[cfg(windows)]
mod win {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

    fn down(vk: VIRTUAL_KEY) -> bool {
        unsafe { GetKeyState(vk as i32) as u16 & 0x8000 != 0 }
    }

    /// Nombre de una pulsación (con modificadores) a partir de WM_KEYDOWN.
    pub fn name_from_vk(vk: u16) -> Option<String> {
        let base: String = match vk {
            VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN | VK_LSHIFT | VK_RSHIFT | VK_LCONTROL | VK_RCONTROL
            | VK_LMENU | VK_RMENU | VK_CAPITAL => return None,
            VK_SPACE => "Space".into(),
            VK_RETURN => "Enter".into(),
            VK_ESCAPE => "Esc".into(),
            VK_LEFT => "Left".into(),
            VK_RIGHT => "Right".into(),
            VK_UP => "Up".into(),
            VK_DOWN => "Down".into(),
            VK_HOME => "Home".into(),
            VK_END => "End".into(),
            VK_PRIOR => "PageUp".into(),
            VK_NEXT => "PageDown".into(),
            VK_BACK => "Backspace".into(),
            VK_TAB => "Tab".into(),
            VK_DELETE => "Delete".into(),
            VK_INSERT => "Insert".into(),
            VK_ADD => "+".into(),
            VK_SUBTRACT => "-".into(),
            VK_MULTIPLY => "*".into(),
            VK_DIVIDE => "/".into(),
            VK_DECIMAL => ".".into(),
            VK_MEDIA_PLAY_PAUSE => "MediaPlayPause".into(),
            VK_VOLUME_MUTE => "MediaMute".into(),
            v if (VK_F1..=VK_F24).contains(&v) => format!("F{}", v - VK_F1 + 1),
            v if (VK_NUMPAD0..=VK_NUMPAD9).contains(&v) => ((b'0' + (v - VK_NUMPAD0) as u8) as char).to_string(),
            v if (0x30..=0x39).contains(&v) || (0x41..=0x5A).contains(&v) => (v as u8 as char).to_string(),
            v => {
                // Signos de puntuación según la distribución del teclado (",", ".", "+", "-"…).
                let ch = unsafe { MapVirtualKeyW(v as u32, MAPVK_VK_TO_CHAR) } & 0x7FFF;
                char::from_u32(ch).filter(|c| !c.is_control())?.to_uppercase().to_string()
            }
        };
        let mut s = String::new();
        if down(VK_CONTROL) {
            s.push_str("Ctrl+");
        }
        if down(VK_MENU) {
            s.push_str("Alt+");
        }
        // Mayús solo cuenta con teclas que no son signos (Mayús+, suele dar otro signo).
        let is_symbol = base.chars().count() == 1 && !base.chars().all(|c| c.is_ascii_alphanumeric());
        if down(VK_SHIFT) && !is_symbol {
            s.push_str("Shift+");
        }
        s.push_str(&base);
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapa_por_defecto() {
        let m = keymap(&BTreeMap::new());
        assert_eq!(m.get("Space"), Some(&Action::PlayPause));
        assert_eq!(m.get("K"), Some(&Action::PlayPause));
        assert_eq!(m.get("Ctrl+Left"), Some(&Action::Back60));
        assert_eq!(m.get(","), Some(&Action::FramePrev));
    }

    #[test]
    fn cambiar_una_tecla() {
        let mut c = BTreeMap::new();
        set_key(&mut c, Action::PlayPause, 3, Some("P"));
        assert_eq!(keys_for(&c, Action::PlayPause), vec!["Space", "K", "MediaPlayPause", "P"]);
        set_key(&mut c, Action::PlayPause, 1, None);
        assert_eq!(keys_for(&c, Action::PlayPause), vec!["Space", "MediaPlayPause", "P"]);
        set_key(&mut c, Action::Mute, 0, Some("Space"));
        assert_eq!(keys_for(&c, Action::Mute), vec!["Space", "MediaMute"]);
        assert_eq!(keys_for(&c, Action::PlayPause), vec!["MediaPlayPause", "P"]);
    }

    #[test]
    fn nombres_visibles() {
        assert_eq!(display("Ctrl+Left"), "Ctrl + ←");
        assert_eq!(display("Space"), "Espacio");
        assert_eq!(display("+"), "+");
        assert_eq!(display(","), ",");
    }
}

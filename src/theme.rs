//! Temas de la interfaz y archivo de configuración.
//!
//! La configuración vive en `%APPDATA%\Vidnamic\config.ini`, un archivo de
//! texto `clave = valor` que se puede editar a mano; Vidnamic lo relee solo
//! al guardarlo. El menú del clic derecho también lo modifica.

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self { a: (self.a as f32 * a.clamp(0.0, 1.0)).round() as u8, ..self }
    }

    /// `#RRGGBB` o `#RRGGBBAA`.
    pub fn parse(s: &str) -> Option<Self> {
        let h = s.trim().trim_start_matches('#');
        let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
        match h.len() {
            6 => Some(Self::rgb(byte(0)?, byte(2)?, byte(4)?)),
            8 => Some(Self { r: byte(0)?, g: byte(2)?, b: byte(4)?, a: byte(6)? }),
            _ => None,
        }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarStyle {
    /// Píldora flotante con esquinas redondeadas, separada del borde.
    Floating,
    /// Barra a todo el ancho con degradado, estilo cine.
    Full,
    /// Solo una línea de progreso fina y los controles justos.
    Minimal,
}

impl BarStyle {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "flotante" => Some(Self::Floating),
            "barra" | "completa" => Some(Self::Full),
            "minimal" | "minimalista" => Some(Self::Minimal),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Floating => "flotante",
            Self::Full => "barra",
            Self::Minimal => "minimal",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub preset: String,
    pub style: BarStyle,
    pub accent: Color,
    pub background: Color,
    pub background_opacity: f32,
    pub text: Color,
    /// Radio de las esquinas (píxeles a 100 % de escala).
    pub radius: f32,
    /// Grosor de la barra de progreso.
    pub seek_height: f32,
    /// Duración de las animaciones (0 las desactiva).
    pub animation_ms: u32,
    /// Tiempo sin mover el ratón antes de ocultar la barra.
    pub hide_after_ms: u32,
    /// La barra sigue visible mientras el vídeo está en pausa.
    pub keep_visible_paused: bool,
    /// Mostrar el tiempo restante en lugar de la duración total.
    pub show_remaining: bool,
    /// Fluidez del vídeo: "normal" o "alta" (interpolación de fotogramas).
    pub smoothness: String,
    /// Mostrar los controles solo al acercar el ratón a la parte de abajo.
    pub reveal_bottom: bool,
    /// Botones para avanzar/retroceder fotograma a fotograma.
    pub frame_buttons: bool,
    /// Miniatura del vídeo al pasar por la barra de progreso.
    pub thumbnails: bool,
    /// Al arrastrar, ir al fotograma exacto (si no, al fotograma clave más cercano).
    pub precise_seek: bool,
    /// Buscar actualizaciones automáticamente.
    pub auto_update: bool,
    /// Recordar en qué punto se quedó cada vídeo.
    pub remember_position: bool,
    /// Tamaño de la miniatura: 0 pequeña, 1 mediana, 2 grande.
    pub thumb_size: u8,
    /// Atajos cambiados por el usuario (id de acción -> teclas).
    pub shortcuts: BTreeMap<String, Vec<String>>,
}

pub const PRESETS: &[&str] = &["vidnamic", "fluent", "minimal", "cine", "oled", "neon"];

pub fn preset_label(p: &str) -> &'static str {
    match p {
        "vidnamic" => "Vidnamic",
        "fluent" => "Fluent",
        "minimal" => "Minimal",
        "cine" => "Cine",
        "oled" => "OLED",
        "neon" => "Neón",
        _ => "Personalizado",
    }
}

pub const ACCENTS: &[(&str, &str)] = &[
    ("Amarillo", "#FFC400"),
    ("Azul", "#60CDFF"),
    ("Violeta", "#B388FF"),
    ("Verde", "#4ADE80"),
    ("Naranja", "#FF9F43"),
    ("Rosa", "#FF6B9A"),
    ("Blanco", "#FFFFFF"),
];

impl Default for Theme {
    fn default() -> Self {
        Self::preset("vidnamic")
    }
}

impl Theme {
    pub fn preset(name: &str) -> Self {
        let base = Theme {
            preset: "vidnamic".into(),
            style: BarStyle::Floating,
            accent: Color::rgb(0xFF, 0xC4, 0x00),
            background: Color::rgb(0x0E, 0x0E, 0x0E),
            background_opacity: 0.9,
            text: Color::rgb(0xFF, 0xFF, 0xFF),
            radius: 14.0,
            seek_height: 4.0,
            animation_ms: 180,
            hide_after_ms: 1500,
            keep_visible_paused: true,
            show_remaining: false,
            smoothness: "normal".into(),
            reveal_bottom: false,
            frame_buttons: true,
            thumbnails: true,
            precise_seek: true,
            auto_update: true,
            remember_position: true,
            thumb_size: 1,
            shortcuts: BTreeMap::new(),
        };
        match name.trim().to_lowercase().as_str() {
            "fluent" => Theme {
                preset: "fluent".into(),
                accent: Color::rgb(0x60, 0xCD, 0xFF),
                background: Color::rgb(0x20, 0x20, 0x20),
                background_opacity: 0.86,
                ..base
            },
            "minimal" => Theme {
                preset: "minimal".into(),
                style: BarStyle::Minimal,
                background: Color::rgb(0, 0, 0),
                background_opacity: 0.55,
                seek_height: 3.0,
                animation_ms: 140,
                ..base
            },
            "cine" => Theme {
                preset: "cine".into(),
                style: BarStyle::Full,
                accent: Color::rgb(0xFF, 0xB4, 0x3B),
                background: Color::rgb(0, 0, 0),
                background_opacity: 0.8,
                radius: 0.0,
                seek_height: 5.0,
                animation_ms: 240,
                ..base
            },
            "oled" => Theme {
                preset: "oled".into(),
                accent: Color::rgb(0xFF, 0xFF, 0xFF),
                background: Color::rgb(0, 0, 0),
                background_opacity: 0.94,
                frame_buttons: false,
                radius: 10.0,
                ..base
            },
            "neon" => Theme {
                preset: "neon".into(),
                accent: Color::rgb(0xB3, 0x88, 0xFF),
                background: Color::rgb(0x14, 0x10, 0x24),
                background_opacity: 0.9,
                radius: 18.0,
                seek_height: 5.0,
                ..base
            },
            _ => base,
        }
    }

    /// Cambia solo la apariencia a la de un preset y conserva el resto de
    /// ajustes (comportamiento de los controles, reproducción, etc.).
    pub fn with_preset(&self, name: &str) -> Self {
        let p = Theme::preset(name);
        Theme {
            preset: p.preset,
            style: p.style,
            accent: p.accent,
            background: p.background,
            background_opacity: p.background_opacity,
            text: p.text,
            radius: p.radius,
            seek_height: p.seek_height,
            animation_ms: p.animation_ms,
            ..self.clone()
        }
    }

    /// Lee `clave = valor`. Primero aplica el `estilo_base` (preset) y luego
    /// cualquier clave suelta encima, así se puede partir de un preset y
    /// cambiar solo el color, por ejemplo.
    pub fn parse(text: &str) -> Self {
        let pairs: Vec<(String, String)> = text
            .lines()
            .map(|l| {
                // En los atajos ";" y "#" pueden ser teclas: no tratarlos como comentario.
                if l.trim_start().starts_with("atajo.") {
                    l.trim()
                } else {
                    l.split(['#', ';']).next().unwrap_or("").trim()
                }
            })
            .filter_map(|l| {
                let (k, v) = l.split_once('=')?;
                Some((k.trim().to_lowercase(), v.trim().to_string()))
            })
            .collect();
        // El '#' de los colores choca con los comentarios: releer esas líneas.
        let raw = |key: &str| {
            text.lines().find_map(|l| {
                let (k, v) = l.split_once('=')?;
                (k.trim().eq_ignore_ascii_case(key)).then(|| v.split_whitespace().next().unwrap_or("").to_string())
            })
        };

        let preset = pairs.iter().find(|(k, _)| k == "tema").map(|(_, v)| v.as_str()).unwrap_or("vidnamic");
        let mut t = Theme::preset(preset);
        let num = |v: &str| v.replace(',', ".").parse::<f32>().ok();
        let yes = |v: &str| matches!(v.to_lowercase().as_str(), "si" | "sí" | "yes" | "true" | "1");

        for (k, v) in &pairs {
            match k.as_str() {
                "estilo" => t.style = BarStyle::parse(v).unwrap_or(t.style),
                "opacidad_fondo" => t.background_opacity = num(v).unwrap_or(t.background_opacity).clamp(0.0, 1.0),
                "radio" => t.radius = num(v).unwrap_or(t.radius).clamp(0.0, 40.0),
                "grosor_progreso" => t.seek_height = num(v).unwrap_or(t.seek_height).clamp(1.0, 12.0),
                "animacion_ms" => t.animation_ms = num(v).map(|n| n as u32).unwrap_or(t.animation_ms).min(2000),
                "ocultar_tras_ms" => {
                    t.hide_after_ms = num(v).map(|n| n as u32).unwrap_or(t.hide_after_ms).clamp(300, 60_000)
                }
                "visible_en_pausa" => t.keep_visible_paused = yes(v),
                "tiempo_restante" => t.show_remaining = yes(v),
                "fluidez" => t.smoothness = v.to_lowercase(),
                "mostrar_controles" => t.reveal_bottom = v.eq_ignore_ascii_case("abajo"),
                "botones_fotograma" => t.frame_buttons = yes(v),
                "miniaturas" => t.thumbnails = yes(v),
                "busqueda_precisa" => t.precise_seek = yes(v),
                "actualizar_auto" => t.auto_update = yes(v),
                "recordar_posicion" => t.remember_position = yes(v),
                "tamano_miniatura" => {
                    t.thumb_size = match v.to_lowercase().as_str() {
                        "pequena" | "pequeña" => 0,
                        "grande" => 2,
                        _ => 1,
                    }
                }
                k if k.starts_with("atajo.") => {
                    let id = &k["atajo.".len()..];
                    if crate::keys::DEFS.iter().any(|d| d.id == id) {
                        t.shortcuts.insert(id.to_string(), v.split_whitespace().map(String::from).collect());
                    }
                }
                _ => {}
            }
        }
        for (key, slot) in [("acento", &mut t.accent), ("fondo", &mut t.background), ("texto", &mut t.text)] {
            if let Some(c) = raw(key).as_deref().and_then(Color::parse) {
                *slot = c;
            }
        }
        t
    }

    pub fn to_ini(&self) -> String {
        let yn = |b: bool| if b { "si" } else { "no" };
        let mut shortcuts = String::from("; atajos de teclado (teclas separadas por espacios; vacío = sin atajo)\n");
        for d in crate::keys::DEFS {
            if let Some(keys) = self.shortcuts.get(d.id) {
                shortcuts.push_str(&format!("atajo.{} = {}\n", d.id, keys.join(" ")));
            }
        }
        format!(
            "\
; Configuración de Vidnamic. Guarda el archivo y los cambios se aplican al momento.
;
; Lo más cómodo es cambiarla desde Ajustes (clic derecho > Ajustes…).
; tema: vidnamic, fluent, minimal, cine, oled, neon. Las demás claves se aplican encima.
tema = {}
; estilo de la barra: flotante, barra, minimal
estilo = {}
; colores en formato #RRGGBB
acento = {}
fondo = {}
texto = {}
; opacidad del fondo de la barra, de 0 a 1
opacidad_fondo = {:.2}
; radio de las esquinas y grosor de la barra de progreso, en píxeles
radio = {}
grosor_progreso = {}
; duración de las animaciones (0 = sin animaciones) y tiempo hasta ocultar la barra
animacion_ms = {}
ocultar_tras_ms = {}
visible_en_pausa = {}
tiempo_restante = {}
; fluidez del vídeo: normal (sincronizado con la pantalla) o alta (además interpola fotogramas)
fluidez = {}
; mostrar los controles al mover el ratón (mover) o solo al bajarlo (abajo)
mostrar_controles = {}
botones_fotograma = {}
miniaturas = {}
; al arrastrar la barra, ir al fotograma exacto
busqueda_precisa = {}
actualizar_auto = {}
recordar_posicion = {}
; tamaño de la miniatura: pequena, mediana, grande
tamano_miniatura = {}
{}",
            self.preset,
            self.style.name(),
            self.accent.to_hex(),
            self.background.to_hex(),
            self.text.to_hex(),
            self.background_opacity,
            self.radius,
            self.seek_height,
            self.animation_ms,
            self.hide_after_ms,
            yn(self.keep_visible_paused),
            yn(self.show_remaining),
            self.smoothness,
            if self.reveal_bottom { "abajo" } else { "mover" },
            yn(self.frame_buttons),
            yn(self.thumbnails),
            yn(self.precise_seek),
            yn(self.auto_update),
            yn(self.remember_position),
            ["pequena", "mediana", "grande"][self.thumb_size.min(2) as usize],
            shortcuts,
        )
    }

    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(_) => {
                let t = Self::default();
                let _ = t.save(path);
                t
            }
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_ini())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        let mut t = Theme::preset("cine");
        t.accent = Color::rgb(1, 2, 3);
        t.show_remaining = true;
        t.thumb_size = 2;
        t.shortcuts.insert("reproducir".into(), vec!["P".into(), ",".into(), ";".into()]);
        t.shortcuts.insert("silenciar".into(), vec![]);
        assert_eq!(Theme::parse(&t.to_ini()), t);
    }

    #[test]
    fn preset_mas_claves() {
        let t = Theme::parse("tema = oled\nacento = #FF0000 ; rojo\nradio = 4\n");
        assert_eq!(t.preset, "oled");
        assert_eq!(t.accent, Color::rgb(255, 0, 0));
        assert_eq!(t.radius, 4.0);
        assert_eq!(t.background, Color::rgb(0, 0, 0));
    }

    #[test]
    fn valores_raros_no_rompen() {
        let t = Theme::parse("estilo = ???\nacento = azul\nopacidad_fondo = 7\natajo.nada = X\n");
        assert!(t.shortcuts.is_empty());
        assert_eq!(t.style, BarStyle::Floating);
        assert_eq!(t.background_opacity, 1.0);
    }
}

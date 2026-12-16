//! Ventana de Ajustes: contenido, disposición y dibujo.
//!
//! Sin dependencias de Windows (se puede probar y generar capturas en
//! cualquier sistema). El estilo sigue a Windows 11 / RustyFiles: barra
//! lateral con secciones, tarjetas oscuras y controles redondeados, con el
//! color de acento del tema.

use tiny_skia::{Color as SkColor, Pixmap, Stroke, Transform};

use crate::theme::{preset_label, BarStyle, Color, Theme, ACCENTS, PRESETS};
use crate::ui::{fill_circle, fill_rrect, paint, polygon, rrect, Font};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Appearance,
    Controls,
    Playback,
    Shortcuts,
    About,
}

pub const SECTIONS: &[(Section, &str)] = &[
    (Section::Appearance, "Apariencia"),
    (Section::Controls, "Controles"),
    (Section::Playback, "Reproducción"),
    (Section::Shortcuts, "Atajos de teclado"),
    (Section::About, "General"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Preset,
    Style,
    Accent,
    Opacity,
    Radius,
    SeekHeight,
    Animation,
    Reveal,
    PausedKeep,
    HideAfter,
    Remaining,
    FrameButtons,
    Thumbnails,
    Precise,
    Smooth,
    Remember,
    AutoUpdate,
    CheckUpdates,
    OpenConfig,
    MakeDefault,
    Info,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Index(usize),
    Number(f32),
    Press,
}

/// Atajos de teclado: tecla(s) mostradas y descripción.
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Espacio · K", "Reproducir / pausar"),
    ("← →", "Retroceder / avanzar 5 s"),
    ("Mayús + ← →", "Retroceder / avanzar 1 s"),
    ("Ctrl + ← →", "Retroceder / avanzar 1 min"),
    ("J · L", "Retroceder / avanzar 10 s"),
    (", · .", "Fotograma anterior / siguiente"),
    ("↑ ↓ · Rueda", "Subir / bajar volumen"),
    ("M", "Silenciar"),
    ("F · Intro · Doble clic", "Pantalla completa"),
    ("Esc", "Salir de pantalla completa"),
    ("0 … 9", "Ir al 0 %, 10 % … 90 % del vídeo"),
    ("Inicio", "Volver al principio"),
    ("[ ]  ·  Retroceso", "Velocidad −/+ · velocidad normal"),
    ("C · V", "Cambiar / ocultar subtítulos"),
    ("A", "Cambiar pista de audio"),
    ("S", "Captura de pantalla (Imágenes\\Vidnamic)"),
    ("Ctrl + O", "Abrir vídeo"),
    ("Ctrl + ,", "Ajustes"),
    ("Clic derecho", "Menú"),
    ("Q · Ctrl + W", "Salir (recuerda la posición)"),
];

enum Control {
    Toggle(bool),
    Chips { options: Vec<String>, selected: Option<usize> },
    Slider { min: f32, max: f32, step: f32, value: f32, label: String },
    Swatches { colors: Vec<Color>, selected: Option<usize> },
    Button(String),
    Keys(String),
    Text(String),
}

struct Row {
    key: Key,
    label: String,
    desc: Option<String>,
    control: Control,
}

fn row(key: Key, label: &str, desc: Option<&str>, control: Control) -> Row {
    Row { key, label: label.into(), desc: desc.map(Into::into), control }
}

fn chips(options: &[&str], selected: Option<usize>) -> Control {
    Control::Chips { options: options.iter().map(|s| s.to_string()).collect(), selected }
}

fn rows(section: Section, t: &Theme, version: &str, status: &str) -> Vec<Row> {
    match section {
        Section::Appearance => vec![
            row(
                Key::Preset,
                "Tema",
                Some("Combinación de colores y forma de la barra"),
                chips(
                    &PRESETS.iter().map(|p| preset_label(p)).collect::<Vec<_>>(),
                    PRESETS.iter().position(|p| *p == t.preset),
                ),
            ),
            row(
                Key::Style,
                "Estilo de la barra",
                None,
                chips(
                    &["Flotante", "Barra", "Minimal"],
                    Some(match t.style {
                        BarStyle::Floating => 0,
                        BarStyle::Full => 1,
                        BarStyle::Minimal => 2,
                    }),
                ),
            ),
            row(
                Key::Accent,
                "Color de acento",
                None,
                Control::Swatches {
                    colors: ACCENTS.iter().filter_map(|(_, h)| Color::parse(h)).collect(),
                    selected: ACCENTS.iter().position(|(_, h)| Color::parse(h) == Some(t.accent)),
                },
            ),
            row(
                Key::Opacity,
                "Opacidad del fondo",
                None,
                Control::Slider {
                    min: 0.0,
                    max: 100.0,
                    step: 1.0,
                    value: t.background_opacity * 100.0,
                    label: format!("{:.0} %", t.background_opacity * 100.0),
                },
            ),
            row(
                Key::Radius,
                "Esquinas redondeadas",
                None,
                Control::Slider { min: 0.0, max: 30.0, step: 1.0, value: t.radius, label: format!("{:.0} px", t.radius) },
            ),
            row(
                Key::SeekHeight,
                "Grosor de la barra de progreso",
                None,
                Control::Slider {
                    min: 1.0,
                    max: 10.0,
                    step: 1.0,
                    value: t.seek_height,
                    label: format!("{:.0} px", t.seek_height),
                },
            ),
            row(
                Key::Animation,
                "Animaciones",
                Some("Duración al aparecer y ocultar los controles"),
                Control::Slider {
                    min: 0.0,
                    max: 600.0,
                    step: 10.0,
                    value: t.animation_ms as f32,
                    label: if t.animation_ms == 0 { "No".into() } else { format!("{} ms", t.animation_ms) },
                },
            ),
        ],
        Section::Controls => vec![
            row(
                Key::Reveal,
                "Mostrar los controles",
                None,
                chips(&["Al mover el ratón", "Al bajar el ratón"], Some(t.reveal_bottom as usize)),
            ),
            row(
                Key::PausedKeep,
                "Con el vídeo en pausa",
                Some("Si los ocultas, aparecen al mover el ratón"),
                chips(&["Mantener visibles", "Ocultar"], Some(!t.keep_visible_paused as usize)),
            ),
            row(
                Key::HideAfter,
                "Ocultar tras",
                Some("Tiempo sin mover el ratón"),
                Control::Slider {
                    min: 0.5,
                    max: 8.0,
                    step: 0.5,
                    value: t.hide_after_ms as f32 / 1000.0,
                    label: format!("{:.1} s", t.hide_after_ms as f32 / 1000.0),
                },
            ),
            row(Key::Remaining, "Mostrar tiempo restante", Some("En lugar de la duración total"), Control::Toggle(t.show_remaining)),
            row(Key::FrameButtons, "Botones fotograma a fotograma", Some("También con las teclas , y ."), Control::Toggle(t.frame_buttons)),
            row(
                Key::Thumbnails,
                "Miniatura al pasar por la barra",
                Some("Vista previa del fotograma al mover o arrastrar"),
                Control::Toggle(t.thumbnails),
            ),
        ],
        Section::Playback => vec![
            row(
                Key::Precise,
                "Búsqueda precisa al arrastrar",
                Some("Muestra el fotograma exacto. Desactívalo en equipos muy lentos"),
                Control::Toggle(t.precise_seek),
            ),
            row(
                Key::Smooth,
                "Fluidez alta",
                Some("Interpola fotogramas para un movimiento más suave"),
                Control::Toggle(t.smoothness == "alta"),
            ),
            row(Key::Remember, "Recordar posición", Some("Continuar cada vídeo donde lo dejaste"), Control::Toggle(t.remember_position)),
        ],
        Section::Shortcuts => SHORTCUTS.iter().map(|(k, d)| row(Key::Info, d, None, Control::Keys(k.to_string()))).collect(),
        Section::About => vec![
            row(
                Key::MakeDefault,
                "Reproductor predeterminado",
                Some("Abre Configuración: pulsa \"Establecer como predeterminado\" y Vidnamic abrirá todos tus vídeos"),
                Control::Button("Hacer predeterminado".into()),
            ),
            row(Key::Info, "Versión instalada", Some(status), Control::Text(format!("v{version}"))),
            row(Key::CheckUpdates, "Buscar actualizaciones", None, Control::Button("Buscar ahora".into())),
            row(
                Key::AutoUpdate,
                "Buscar actualizaciones automáticamente",
                Some("Al abrir Vidnamic y cada 4 horas"),
                Control::Toggle(t.auto_update),
            ),
            row(
                Key::OpenConfig,
                "Archivo de configuración",
                Some("Para editar los ajustes a mano"),
                Control::Button("Abrir".into()),
            ),
        ],
    }
}

/// Aplica un cambio de la ventana de Ajustes al tema.
pub fn apply(t: &Theme, key: Key, v: Value) -> Theme {
    let mut n = t.clone();
    match (key, v) {
        (Key::Preset, Value::Index(i)) => return PRESETS.get(i).map(|p| t.with_preset(p)).unwrap_or(n),
        (Key::Style, Value::Index(i)) => {
            n.style = [BarStyle::Floating, BarStyle::Full, BarStyle::Minimal].get(i).copied().unwrap_or(n.style)
        }
        (Key::Accent, Value::Index(i)) => {
            n.accent = ACCENTS.get(i).and_then(|(_, h)| Color::parse(h)).unwrap_or(n.accent)
        }
        (Key::Opacity, Value::Number(x)) => n.background_opacity = (x / 100.0).clamp(0.0, 1.0),
        (Key::Radius, Value::Number(x)) => n.radius = x,
        (Key::SeekHeight, Value::Number(x)) => n.seek_height = x,
        (Key::Animation, Value::Number(x)) => n.animation_ms = x as u32,
        (Key::Reveal, Value::Index(i)) => n.reveal_bottom = i == 1,
        (Key::PausedKeep, Value::Index(i)) => n.keep_visible_paused = i == 0,
        (Key::HideAfter, Value::Number(x)) => n.hide_after_ms = (x * 1000.0) as u32,
        (Key::Remaining, Value::Bool(b)) => n.show_remaining = b,
        (Key::FrameButtons, Value::Bool(b)) => n.frame_buttons = b,
        (Key::Thumbnails, Value::Bool(b)) => n.thumbnails = b,
        (Key::Precise, Value::Bool(b)) => n.precise_seek = b,
        (Key::Smooth, Value::Bool(b)) => n.smoothness = if b { "alta".into() } else { "normal".into() },
        (Key::Remember, Value::Bool(b)) => n.remember_position = b,
        (Key::AutoUpdate, Value::Bool(b)) => n.auto_update = b,
        _ => {}
    }
    n
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Nav(usize),
    Toggle(bool),
    Chip(usize),
    Swatch(usize),
    Slider { x0: f32, w: f32, min: f32, max: f32, step: f32 },
    Button,
}

#[derive(Clone, Copy, Debug)]
pub struct HitBox {
    pub key: Option<Key>,
    pub part: Part,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl HitBox {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// Valor de un deslizador según la posición del ratón.
    pub fn slider_value(&self, x: f32) -> Option<f32> {
        if let Part::Slider { x0, w, min, max, step } = self.part {
            let f = ((x - x0) / w).clamp(0.0, 1.0);
            let v = min + f * (max - min);
            Some(((v / step).round() * step).clamp(min, max))
        } else {
            None
        }
    }

    /// El valor que produce un clic en esta zona.
    pub fn click_value(&self, x: f32) -> Value {
        match self.part {
            Part::Toggle(on) => Value::Bool(!on),
            Part::Chip(i) | Part::Swatch(i) => Value::Index(i),
            Part::Slider { .. } => Value::Number(self.slider_value(x).unwrap_or(0.0)),
            Part::Button | Part::Nav(_) => Value::Press,
        }
    }
}

pub struct View<'a> {
    pub theme: &'a Theme,
    pub section: usize,
    pub scroll: f32,
    pub hover: Option<(Option<Key>, Part)>,
    pub scale: f32,
    pub version: &'a str,
    pub status: &'a str,
}

pub struct Fonts<'a> {
    pub regular: &'a Font,
    pub bold: &'a Font,
}

// Paleta neutra oscura (como Windows 11 en modo oscuro).
const BG: Color = Color::rgb(0x14, 0x14, 0x14);
const SIDEBAR: Color = Color::rgb(0x0D, 0x0D, 0x0D);
const CARD: Color = Color::rgb(0x1F, 0x1F, 0x1F);
const LINE: Color = Color::rgb(0x2A, 0x2A, 0x2A);
const CONTROL: Color = Color::rgb(0x2D, 0x2D, 0x2D);
const CONTROL_HOVER: Color = Color::rgb(0x38, 0x38, 0x38);
const TEXT: Color = Color::rgb(0xF2, 0xF2, 0xF2);
const TEXT2: Color = Color::rgb(0x9E, 0x9E, 0x9E);

fn on_accent(accent: Color) -> Color {
    let lum = 0.299 * accent.r as f32 + 0.587 * accent.g as f32 + 0.114 * accent.b as f32;
    if lum > 140.0 {
        Color::rgb(0, 0, 0)
    } else {
        Color::rgb(255, 255, 255)
    }
}

/// Logo: cuadrado negro redondeado con el "play" amarillo y estelas.
pub fn draw_logo(pm: &mut Pixmap, x: f32, y: f32, size: f32) {
    let yellow = Color::rgb(0xFF, 0xC4, 0x00);
    fill_rrect(pm, x, y, size, size, size * 0.24, Color::rgb(0x0A, 0x0A, 0x0A));
    if let Some(path) = rrect(x + 0.5, y + 0.5, size - 1.0, size - 1.0, size * 0.24) {
        let st = Stroke { width: 1.0, ..Default::default() };
        pm.stroke_path(&path, &paint(Color::rgb(255, 255, 255).with_alpha(0.12)), &st, Transform::identity(), None);
    }
    let (cx, cy, h) = (x + size * 0.56, y + size * 0.5, size * 0.46);
    polygon(pm, &[(cx - h * 0.43, cy - h / 2.0), (cx - h * 0.43, cy + h / 2.0), (cx + h * 0.5, cy)], yellow);
    for (dy, l, a) in [(-0.12, 0.13, 0.55), (0.0, 0.19, 0.85), (0.12, 0.13, 0.55)] {
        let yy = cy + dy * size;
        let x2 = cx - h * 0.43 - size * 0.05;
        let t = size * 0.04;
        fill_rrect(pm, x2 - l * size, yy - t / 2.0, l * size, t, t / 2.0, yellow.with_alpha(a));
    }
}

/// Dibuja la ventana entera (si `pm` no es `None`) y devuelve las zonas
/// clicables y el alto total del contenido (para el desplazamiento).
pub fn render(pm: &mut Pixmap, v: &View, f: &Fonts) -> (Vec<HitBox>, f32) {
    let s = v.scale;
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let accent = v.theme.accent;
    let mut hits = Vec::new();
    pm.fill(SkColor::from_rgba8(BG.r, BG.g, BG.b, 255));

    let hovered = |key: Option<Key>, part: Part| v.hover == Some((key, part));

    // Contenido.
    let side_w = 220.0 * s;
    let cx0 = side_w + 32.0 * s;
    let card_w = (w - cx0 - 32.0 * s).max(200.0 * s);
    let mut y = 36.0 * s - v.scroll;
    let (section, title) = SECTIONS[v.section.min(SECTIONS.len() - 1)];
    f.bold.draw(pm, title, cx0, y + 24.0 * s, 26.0 * s, TEXT);
    y += 56.0 * s;

    let items = rows(section, v.theme, v.version, v.status);
    let pad = 20.0 * s;
    let right = cx0 + card_w - pad;
    let card_top = y;
    // Primero medir las filas para dibujar la tarjeta detrás.
    let label_size = 14.5 * s;
    let desc_size = 12.5 * s;
    let chip_h = 30.0 * s;
    let chip_size = 13.0 * s;
    let chip_pad = 14.0 * s;
    let chip_gap = 6.0 * s;
    let mut heights = Vec::new();
    for r in &items {
        let mut rh = if r.desc.is_some() { 68.0 } else { 56.0 } * s;
        if let Control::Chips { options, .. } = &r.control {
            let total: f32 = options.iter().map(|o| f.regular.measure(o, chip_size) + 2.0 * chip_pad + chip_gap).sum();
            let label_w = f.regular.measure(&r.label, label_size).max(
                r.desc.as_ref().map(|d| f.regular.measure(d, desc_size)).unwrap_or(0.0),
            );
            if total > card_w - 2.0 * pad - label_w - 24.0 * s {
                rh += chip_h + 14.0 * s;
            }
        }
        heights.push(rh);
    }
    let card_h: f32 = heights.iter().sum();
    fill_rrect(pm, cx0, card_top, card_w, card_h, 10.0 * s, CARD);

    for (i, (r, rh)) in items.iter().zip(&heights).enumerate() {
        let top = y;
        if i > 0 {
            fill_rrect(pm, cx0 + pad, top, card_w - 2.0 * pad, 1.0, 0.0, LINE);
        }
        let wrapped = matches!(r.control, Control::Chips { .. })
            && *rh > if r.desc.is_some() { 68.0 } else { 56.0 } * s + 1.0;
        let head_h = if wrapped { rh - chip_h - 14.0 * s } else { *rh };
        let mid = top + head_h / 2.0;
        let label_y = if r.desc.is_some() { mid - 3.0 * s } else { mid + label_size * 0.36 };
        f.regular.draw(pm, &r.label, cx0 + pad, label_y, label_size, TEXT);
        if let Some(d) = &r.desc {
            f.regular.draw(pm, d, cx0 + pad, mid + 16.0 * s, desc_size, TEXT2);
        }
        let key = Some(r.key);
        match &r.control {
            Control::Toggle(on) => {
                let (tw, th) = (44.0 * s, 22.0 * s);
                let (tx, ty) = (right - tw, mid - th / 2.0);
                if *on {
                    fill_rrect(pm, tx, ty, tw, th, th / 2.0, accent);
                    fill_circle(pm, tx + tw - th / 2.0, mid, th * 0.3, on_accent(accent));
                } else {
                    fill_rrect(pm, tx, ty, tw, th, th / 2.0, TEXT2);
                    fill_rrect(pm, tx + 1.0 * s, ty + 1.0 * s, tw - 2.0 * s, th - 2.0 * s, th / 2.0 - s, CARD);
                    let k = if hovered(key, Part::Toggle(false)) { 0.3 } else { 0.24 };
                    fill_circle(pm, tx + th / 2.0, mid, th * k, TEXT2);
                }
                hits.push(HitBox { key, part: Part::Toggle(*on), x: tx - 6.0 * s, y: ty - 6.0 * s, w: tw + 12.0 * s, h: th + 12.0 * s });
            }
            Control::Chips { options, selected } => {
                let widths: Vec<f32> = options.iter().map(|o| f.regular.measure(o, chip_size) + 2.0 * chip_pad).collect();
                let total: f32 = widths.iter().sum::<f32>() + chip_gap * (options.len().saturating_sub(1)) as f32;
                let (mut x, cy) = if wrapped {
                    (cx0 + pad, top + head_h + chip_h / 2.0 - 4.0 * s)
                } else {
                    (right - total, mid)
                };
                for (j, (o, cw)) in options.iter().zip(&widths).enumerate() {
                    let sel = *selected == Some(j);
                    let hov = hovered(key, Part::Chip(j));
                    let bg = if sel { accent } else if hov { CONTROL_HOVER } else { CONTROL };
                    fill_rrect(pm, x, cy - chip_h / 2.0, *cw, chip_h, chip_h / 2.0, bg);
                    let fg = if sel { on_accent(accent) } else { TEXT };
                    f.regular.draw(pm, o, x + chip_pad, cy + chip_size * 0.36, chip_size, fg);
                    hits.push(HitBox { key, part: Part::Chip(j), x, y: cy - chip_h / 2.0, w: *cw, h: chip_h });
                    x += cw + chip_gap;
                }
            }
            Control::Swatches { colors, selected } => {
                let r_ = 13.0 * s;
                let gap = 10.0 * s;
                let mut x = right - colors.len() as f32 * (2.0 * r_ + gap) + gap;
                for (j, c) in colors.iter().enumerate() {
                    let ccx = x + r_;
                    if *selected == Some(j) {
                        fill_circle(pm, ccx, mid, r_ + 4.0 * s, TEXT);
                        fill_circle(pm, ccx, mid, r_ + 2.0 * s, CARD);
                    } else if hovered(key, Part::Swatch(j)) {
                        fill_circle(pm, ccx, mid, r_ + 3.0 * s, LINE);
                    }
                    fill_circle(pm, ccx, mid, r_, *c);
                    hits.push(HitBox { key, part: Part::Swatch(j), x, y: mid - r_ - 4.0 * s, w: 2.0 * r_, h: 2.0 * r_ + 8.0 * s });
                    x += 2.0 * r_ + gap;
                }
            }
            Control::Slider { min, max, step, value, label } => {
                let vw = 64.0 * s;
                let tw = 220.0 * s;
                let tx = right - vw - tw;
                let frac = ((value - min) / (max - min)).clamp(0.0, 1.0);
                let th = 4.0 * s;
                fill_rrect(pm, tx, mid - th / 2.0, tw, th, th / 2.0, LINE);
                fill_rrect(pm, tx, mid - th / 2.0, tw * frac, th, th / 2.0, accent);
                let part = Part::Slider { x0: tx, w: tw, min: *min, max: *max, step: *step };
                let kr = if hovered(key, part) { 9.0 } else { 8.0 } * s;
                fill_circle(pm, tx + tw * frac, mid, kr, CONTROL_HOVER);
                fill_circle(pm, tx + tw * frac, mid, kr * 0.55, accent);
                let lw = f.regular.measure(label, 13.0 * s);
                f.regular.draw(pm, label, right - lw, mid + 13.0 * s * 0.36, 13.0 * s, TEXT2);
                hits.push(HitBox { key, part, x: tx - 10.0 * s, y: mid - 14.0 * s, w: tw + 20.0 * s, h: 28.0 * s });
            }
            Control::Button(text) => {
                let bw = f.regular.measure(text, 13.5 * s) + 32.0 * s;
                let bh = 32.0 * s;
                let bx = right - bw;
                let bg = if hovered(key, Part::Button) { CONTROL_HOVER } else { CONTROL };
                fill_rrect(pm, bx, mid - bh / 2.0, bw, bh, 6.0 * s, bg);
                f.regular.draw(pm, text, bx + 16.0 * s, mid + 13.5 * s * 0.36, 13.5 * s, TEXT);
                hits.push(HitBox { key, part: Part::Button, x: bx, y: mid - bh / 2.0, w: bw, h: bh });
            }
            Control::Keys(keys) => {
                // Cada grupo separado por " · " es una "tecla".
                let groups: Vec<&str> = keys.split(" · ").collect();
                let size = 12.5 * s;
                let kh = 26.0 * s;
                let widths: Vec<f32> = groups.iter().map(|g| f.regular.measure(g, size) + 18.0 * s).collect();
                let total: f32 = widths.iter().sum::<f32>() + 8.0 * s * (groups.len() - 1) as f32;
                let mut x = right - total;
                for (g, kw) in groups.iter().zip(&widths) {
                    fill_rrect(pm, x, mid - kh / 2.0 + 1.5 * s, *kw, kh, 6.0 * s, Color::rgb(0x12, 0x12, 0x12));
                    fill_rrect(pm, x, mid - kh / 2.0, *kw, kh, 6.0 * s, CONTROL);
                    f.regular.draw(pm, g, x + 9.0 * s, mid + size * 0.36, size, TEXT);
                    x += kw + 8.0 * s;
                }
            }
            Control::Text(t) => {
                let tw = f.bold.measure(t, 14.0 * s);
                f.bold.draw(pm, t, right - tw, mid + 14.0 * s * 0.36, 14.0 * s, accent);
            }
        }
        y += rh;
    }
    let content_h = y + v.scroll + 40.0 * s;

    // Barra lateral (encima del contenido para que no lo tape al desplazar).
    fill_rrect(pm, 0.0, 0.0, side_w, h, 0.0, SIDEBAR);
    draw_logo(pm, 20.0 * s, 26.0 * s, 30.0 * s);
    f.bold.draw(pm, "Vidnamic", 60.0 * s, 47.0 * s, 18.0 * s, TEXT);
    let mut ny = 92.0 * s;
    for (i, (_, name)) in SECTIONS.iter().enumerate() {
        let (nx, nw, nh) = (12.0 * s, side_w - 24.0 * s, 38.0 * s);
        let sel = i == v.section;
        if sel {
            fill_rrect(pm, nx, ny, nw, nh, 6.0 * s, Color::rgb(0x22, 0x22, 0x22));
            fill_rrect(pm, nx, ny + nh / 2.0 - 8.0 * s, 3.0 * s, 16.0 * s, 1.5 * s, accent);
        } else if hovered(None, Part::Nav(i)) {
            fill_rrect(pm, nx, ny, nw, nh, 6.0 * s, Color::rgb(0x19, 0x19, 0x19));
        }
        f.regular.draw(pm, name, nx + 16.0 * s, ny + nh / 2.0 + 14.0 * s * 0.36, 14.0 * s, if sel { TEXT } else { TEXT2 });
        hits.push(HitBox { key: None, part: Part::Nav(i), x: nx, y: ny, w: nw, h: nh });
        ny += nh + 4.0 * s;
    }
    let ver = format!("v{}", v.version);
    f.regular.draw(pm, &ver, 24.0 * s, h - 22.0 * s, 12.0 * s, TEXT2);

    (hits, content_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aplicar_cambios() {
        let t = Theme::default();
        let n = apply(&t, Key::Preset, Value::Index(PRESETS.iter().position(|p| *p == "cine").unwrap()));
        assert_eq!(n.preset, "cine");
        assert_eq!(n.thumbnails, t.thumbnails);
        let n = apply(&t, Key::Reveal, Value::Index(1));
        assert!(n.reveal_bottom);
        let n = apply(&t, Key::PausedKeep, Value::Index(1));
        assert!(!n.keep_visible_paused);
        let n = apply(&t, Key::HideAfter, Value::Number(2.5));
        assert_eq!(n.hide_after_ms, 2500);
    }

    #[test]
    fn deslizador_redondea() {
        let hb = HitBox {
            key: Some(Key::Radius),
            part: Part::Slider { x0: 100.0, w: 200.0, min: 0.0, max: 30.0, step: 1.0 },
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        };
        assert_eq!(hb.slider_value(200.0), Some(15.0));
        assert_eq!(hb.slider_value(-50.0), Some(0.0));
    }

    /// Capturas de cada sección en target/previews (cargo test -- --ignored).
    #[test]
    #[ignore]
    fn capturas_ajustes() {
        let regular = Font::load_system().unwrap();
        let bold = Font::load_system_bold().unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/previews");
        std::fs::create_dir_all(&dir).unwrap();
        let t = Theme::default();
        for (i, _) in SECTIONS.iter().enumerate() {
            let mut pm = Pixmap::new(900, 640).unwrap();
            let view = View {
                theme: &t,
                section: i,
                scroll: 0.0,
                hover: None,
                scale: 1.0,
                version: "0.3.0",
                status: "Tienes la última versión",
            };
            render(&mut pm, &view, &Fonts { regular: &regular, bold: &bold });
            pm.save_png(dir.join(format!("ajustes-{i}.png"))).unwrap();
        }
    }
}

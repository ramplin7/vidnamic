//! Barra de controles dibujada por Vidnamic.
//!
//! Este módulo no depende de Windows: calcula la disposición, responde a
//! "¿qué hay en este punto?" y pinta la barra en un `Pixmap` RGBA con
//! tiny-skia (antialiasing por software, muy rápido para el tamaño de una
//! barra). La ventana de Windows solo copia el resultado a pantalla.
//!
//! Para que vaya fluido se redibuja únicamente cuando cambia algo visible
//! (ver [`Snapshot`]) y las animaciones de aparecer/ocultar no redibujan:
//! cambian la opacidad de la ventana entera.

use ab_glyph::{Font as _, FontVec, PxScale, ScaleFont};
use tiny_skia::{
    Color as SkColor, FillRule, FilterQuality, GradientStop, LineCap, LinearGradient, Paint, PathBuilder, Pattern,
    Pixmap, Point, Rect, SpreadMode, Stroke, Transform,
};

use crate::theme::{BarStyle, Color, Theme};

/// Hueco encima de la barra para el globo con el tiempo al pasar por el progreso.
const TOOLTIP_SPACE: f32 = 40.0;
/// Ancho de la miniatura (px a 100 %) según el tamaño elegido en Ajustes.
pub fn thumb_width(theme: &Theme) -> f32 {
    match theme.thumb_size {
        0 => 128.0,
        2 => 224.0,
        _ => 168.0,
    }
}

/// Alto máximo de la miniatura respecto a su ancho (vídeos verticales).
const THUMB_MAX_ASPECT: f32 = 0.6;

/// Escala de la barra: la de Windows (DPI) ajustada al tamaño de la ventana,
/// para que no tape media pantalla en ventanas pequeñas ni se quede diminuta
/// en monitores grandes.
pub fn ui_scale(width: u32, dpi_scale: f32) -> f32 {
    let logical = width as f32 / dpi_scale.max(0.5);
    let k = if logical < 900.0 {
        (logical / 900.0).max(0.8)
    } else if logical > 1920.0 {
        (logical / 1920.0).min(1.25)
    } else {
        1.0
    };
    dpi_scale * k
}

/// Fotograma pequeño para la vista previa de la barra de progreso.
pub struct Thumb {
    /// Compartida con la caché de miniaturas (cambiar de una a otra no copia píxeles).
    pub pixmap: std::rc::Rc<Pixmap>,
    /// Contador que cambia con cada miniatura nueva (para saber si repintar).
    pub generation: u64,
}

pub struct Font(FontVec);

impl Font {
    /// Segoe UI en Windows; en otros sistemas (vistas previas, tests), DejaVu.
    pub fn load_system() -> Option<Self> {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let candidates = [
            format!("{windir}\\Fonts\\segoeui.ttf"),
            format!("{windir}\\Fonts\\arial.ttf"),
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(),
        ];
        candidates
            .iter()
            .find_map(|p| std::fs::read(p).ok().and_then(|d| FontVec::try_from_vec(d).ok()))
            .map(Font)
    }

    /// Versión seminegrita para títulos; si no existe, la normal.
    pub fn load_system_bold() -> Option<Self> {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let candidates = [
            format!("{windir}\\Fonts\\seguisb.ttf"),
            format!("{windir}\\Fonts\\segoeuib.ttf"),
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".into(),
        ];
        candidates
            .iter()
            .find_map(|p| std::fs::read(p).ok().and_then(|d| FontVec::try_from_vec(d).ok()))
            .map(Font)
            .or_else(Self::load_system)
    }

    pub fn measure(&self, text: &str, px: f32) -> f32 {
        let f = self.0.as_scaled(PxScale::from(px));
        let mut w = 0.0;
        let mut prev = None;
        for ch in text.chars() {
            let id = f.glyph_id(ch);
            if let Some(p) = prev {
                w += f.kern(p, id);
            }
            w += f.h_advance(id);
            prev = Some(id);
        }
        w
    }

    /// Pinta `text` con la línea base en `y`. Devuelve el ancho.
    pub fn draw(&self, pixmap: &mut Pixmap, text: &str, x: f32, y: f32, px: f32, color: Color) -> f32 {
        let f = self.0.as_scaled(PxScale::from(px));
        let (pw, ph) = (pixmap.width() as i32, pixmap.height() as i32);
        let data = pixmap.data_mut();
        let mut caret = x;
        let mut prev = None;
        for ch in text.chars() {
            let id = f.glyph_id(ch);
            if let Some(p) = prev {
                caret += f.kern(p, id);
            }
            let glyph = id.with_scale_and_position(PxScale::from(px), ab_glyph::point(caret, y));
            if let Some(outline) = self.0.outline_glyph(glyph) {
                let b = outline.px_bounds();
                outline.draw(|gx, gy, cov| {
                    let (px_, py_) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                    if px_ < 0 || py_ < 0 || px_ >= pw || py_ >= ph {
                        return;
                    }
                    let i = ((py_ * pw + px_) * 4) as usize;
                    let a = cov.clamp(0.0, 1.0) * color.a as f32 / 255.0;
                    let inv = 1.0 - a;
                    let src = [color.r, color.g, color.b];
                    for c in 0..3 {
                        data[i + c] = (src[c] as f32 * a + data[i + c] as f32 * inv).round() as u8;
                    }
                    data[i + 3] = (255.0 * a + data[i + 3] as f32 * inv).round() as u8;
                });
            }
            caret += f.h_advance(id);
            prev = Some(id);
        }
        caret - x
    }
}

/// Estado del reproductor que se muestra en la barra.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerState {
    pub time: f64,
    pub duration: f64,
    pub buffered: f64,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
    pub fullscreen: bool,
    pub subtitles_on: bool,
    /// Hay un vídeo anterior / siguiente en la carpeta.
    pub has_prev: bool,
    pub has_next: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Play,
    FrameBack,
    FrameForward,
    PrevVideo,
    NextVideo,
    Seek,
    Mute,
    Volume,
    Subtitles,
    Menu,
    Fullscreen,
    /// Fondo de la barra (no hace nada, pero no deja pasar el clic al vídeo).
    Panel,
}

/// Interacción del ratón con la barra.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pointer {
    pub hover: Option<Hit>,
    pub x: Option<f32>,
    pub dragging: Option<Hit>,
}

#[derive(Clone, Copy, Debug)]
struct R {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl R {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
}

pub struct Layout {
    pub width: u32,
    pub height: u32,
    scale: f32,
    panel: R,
    seek: R,
    play: R,
    prev: R,
    next: R,
    frame_back: R,
    frame_fwd: R,
    time_x: f32,
    row_cy: f32,
    mute: R,
    volume: R,
    subs: R,
    menu: R,
    fullscreen: R,
}

/// Alto de la ventana de la barra (incluye el hueco del globo de tiempo).
pub fn overlay_height(theme: &Theme, scale: f32) -> u32 {
    let (panel_h, margin) = panel_metrics(theme);
    let space = if theme.thumbnails { thumb_width(theme) * THUMB_MAX_ASPECT + 36.0 } else { TOOLTIP_SPACE };
    ((space + panel_h + margin) * scale).ceil() as u32
}

fn panel_metrics(theme: &Theme) -> (f32, f32) {
    match theme.style {
        BarStyle::Floating => (76.0, 20.0),
        BarStyle::Full => (104.0, 0.0),
        BarStyle::Minimal => (70.0, 0.0),
    }
}

/// `scale` es la escala de Windows (DPI); aquí se adapta al ancho.
pub fn layout(theme: &Theme, width: u32, scale: f32) -> Layout {
    let s = ui_scale(width, scale);
    let height = overlay_height(theme, s);
    let (panel_h, margin) = panel_metrics(theme);
    let w = width as f32;
    let panel = match theme.style {
        BarStyle::Floating => {
            let pw = (w - 48.0 * s).min(920.0 * s).max(320.0 * s).min(w);
            R { x: (w - pw) / 2.0, y: height as f32 - (panel_h + margin) * s, w: pw, h: panel_h * s }
        }
        _ => R { x: 0.0, y: height as f32 - panel_h * s, w, h: panel_h * s },
    };
    let (pad, seek_y, row_y, btn) = match theme.style {
        BarStyle::Floating => (18.0, 18.0, 50.0, 34.0),
        BarStyle::Full => (28.0, 44.0, 78.0, 38.0),
        BarStyle::Minimal => (20.0, 30.0, 54.0, 30.0),
    };
    let (pad, btn) = (pad * s, btn * s);
    let seek = R { x: panel.x + pad, y: panel.y + seek_y * s - 9.0 * s, w: panel.w - 2.0 * pad, h: 18.0 * s };
    let row_cy = panel.y + row_y * s;
    let b = |x: f32| R { x, y: row_cy - btn / 2.0, w: btn, h: btn };
    let small = R { w: btn * 0.82, h: btn * 0.82, y: row_cy - btn * 0.41, x: 0.0 };
    // Vídeo anterior · play · vídeo siguiente.
    let prev = R { x: panel.x + pad - 8.0 * s, ..small };
    let play = b(prev.x + prev.w + 2.0 * s);
    let next = R { x: play.x + play.w + 2.0 * s, ..small };
    let (frame_back, frame_fwd) = if theme.frame_buttons {
        let fb = R { x: next.x + next.w + 6.0 * s, ..small };
        (fb, R { x: fb.x + fb.w, ..small })
    } else {
        (R { x: next.x + next.w, w: 0.0, ..small }, R { x: next.x + next.w, w: 0.0, ..small })
    };
    let gap = 4.0 * s;
    let fullscreen = b(panel.x + panel.w - pad + 8.0 * s - btn);
    let menu = b(fullscreen.x - gap - btn);
    let subs = b(menu.x - gap - btn);
    let vol_w = if panel.w > 560.0 * s { 88.0 * s } else { 0.0 };
    let volume = R { x: subs.x - 10.0 * s - vol_w, y: row_cy - 9.0 * s, w: vol_w, h: 18.0 * s };
    let mute = b(volume.x - 4.0 * s - btn);
    Layout {
        width,
        height,
        scale: s,
        panel,
        seek,
        play,
        prev,
        next,
        frame_back,
        frame_fwd,
        time_x: frame_fwd.x + frame_fwd.w + 10.0 * s,
        row_cy,
        mute,
        volume,
        subs,
        menu,
        fullscreen,
    }
}

/// Tamaño máximo de la miniatura en píxeles reales (ancho, alto).
pub fn thumb_box(theme: &Theme, l: &Layout) -> (i32, i32) {
    let w = thumb_width(theme) * l.scale;
    (w.round() as i32, (w * THUMB_MAX_ASPECT).round() as i32)
}

impl Layout {
    /// Distancia desde el borde inferior de la ventana hasta lo alto del panel.
    pub fn panel_reach(&self) -> f32 {
        self.height as f32 - self.panel.y
    }
}

pub fn hit_test(l: &Layout, x: f32, y: f32) -> Option<Hit> {
    let items = [
        (l.seek, Hit::Seek),
        (l.play, Hit::Play),
        (l.prev, Hit::PrevVideo),
        (l.next, Hit::NextVideo),
        (l.frame_back, Hit::FrameBack),
        (l.frame_fwd, Hit::FrameForward),
        (l.mute, Hit::Mute),
        (l.volume, Hit::Volume),
        (l.subs, Hit::Subtitles),
        (l.menu, Hit::Menu),
        (l.fullscreen, Hit::Fullscreen),
    ];
    items
        .iter()
        .find(|(r, _)| r.w > 0.0 && r.contains(x, y))
        .map(|(_, h)| *h)
        .or_else(|| l.panel.contains(x, y).then_some(Hit::Panel))
}

pub fn seek_fraction(l: &Layout, x: f32) -> f64 {
    ((x - l.seek.x) / l.seek.w).clamp(0.0, 1.0) as f64
}

pub fn volume_fraction(l: &Layout, x: f32) -> f64 {
    if l.volume.w <= 0.0 {
        return 0.0;
    }
    ((x - l.volume.x) / l.volume.w).clamp(0.0, 1.0) as f64
}

pub fn format_time(t: f64) -> String {
    let t = if t.is_finite() { t.max(0.0) as u64 } else { 0 };
    let (h, m, s) = (t / 3600, t / 60 % 60, t % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Lo que se ve en pantalla. Si no cambia, no hace falta redibujar: así el
/// tiempo de reproducción (que mpv notifica en cada fotograma) solo provoca
/// un repintado cuando cambia el segundo o se mueve un píxel la barra.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    time_text: String,
    progress_px: i32,
    buffered_px: i32,
    volume_px: i32,
    paused: bool,
    muted: bool,
    fullscreen: bool,
    subtitles_on: bool,
    nav: (bool, bool),
    pointer: Pointer,
    width: u32,
    thumb: u64,
}

fn time_label(theme: &Theme, st: &PlayerState) -> String {
    if st.duration > 0.0 && theme.show_remaining {
        format!("-{}", format_time(st.duration - st.time))
    } else if st.duration > 0.0 {
        format!("{} / {}", format_time(st.time), format_time(st.duration))
    } else {
        format_time(st.time)
    }
}

pub fn snapshot(theme: &Theme, l: &Layout, st: &PlayerState, p: &Pointer, thumb: Option<&Thumb>) -> Snapshot {
    let frac = |v: f64| if st.duration > 0.0 { (v / st.duration).clamp(0.0, 1.0) } else { 0.0 };
    Snapshot {
        time_text: time_label(theme, st),
        progress_px: (frac(st.time) * l.seek.w as f64) as i32,
        buffered_px: (frac(st.buffered) * l.seek.w as f64) as i32,
        volume_px: ((st.volume / 100.0).clamp(0.0, 1.0) * l.volume.w as f64) as i32,
        paused: st.paused,
        muted: st.muted,
        fullscreen: st.fullscreen,
        subtitles_on: st.subtitles_on,
        nav: (st.has_prev, st.has_next),
        pointer: *p,
        width: l.width,
        thumb: thumb.map(|t| t.generation).unwrap_or(0),
    }
}

fn sk(c: Color) -> SkColor {
    SkColor::from_rgba8(c.r, c.g, c.b, c.a)
}

pub(crate) fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(sk(c));
    p.anti_alias = true;
    p
}

pub(crate) fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r <= 0.01 {
        return Some(PathBuilder::from_rect(Rect::from_xywh(x, y, w, h)?));
    }
    let k = 0.552_284_8 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

pub(crate) fn fill_rrect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
    if w <= 0.0 || h <= 0.0 || c.a == 0 {
        return;
    }
    if let Some(path) = rrect(x, y, w, h, r) {
        pm.fill_path(&path, &paint(c), FillRule::Winding, Transform::identity(), None);
    }
}

pub(crate) fn fill_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, c: Color) {
    if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
        pm.fill_path(&path, &paint(c), FillRule::Winding, Transform::identity(), None);
    }
}

pub(crate) fn stroke(pm: &mut Pixmap, path: Option<tiny_skia::Path>, width: f32, c: Color) {
    if let Some(path) = path {
        let st = Stroke { width, line_cap: LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
        pm.stroke_path(&path, &paint(c), &st, Transform::identity(), None);
    }
}

pub(crate) fn polygon(pm: &mut Pixmap, pts: &[(f32, f32)], c: Color) {
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for p in &pts[1..] {
        pb.line_to(p.0, p.1);
    }
    pb.close();
    if let Some(path) = pb.finish() {
        pm.fill_path(&path, &paint(c), FillRule::Winding, Transform::identity(), None);
    }
}

/// Pinta la barra completa. `pm` debe medir `l.width` × `l.height`.
pub fn render(
    pm: &mut Pixmap,
    theme: &Theme,
    l: &Layout,
    st: &PlayerState,
    p: &Pointer,
    font: Option<&Font>,
    thumb: Option<&Thumb>,
) {
    render_base(pm, theme, l);
    render_content(pm, theme, l, st, p, font, thumb);
}

/// Fondo de la barra (sombra, panel). No depende del ratón ni del tiempo:
/// la barra lo guarda y lo copia en cada repintado en vez de redibujarlo.
pub fn render_base(pm: &mut Pixmap, theme: &Theme, l: &Layout) {
    let s = l.scale;
    pm.fill(SkColor::TRANSPARENT);
    let bg = theme.background.with_alpha(theme.background_opacity);
    let panel = l.panel;

    // Fondo.
    match theme.style {
        BarStyle::Floating => {
            // Sombra suave: unas capas casi transparentes cada vez más grandes.
            for i in 1..=6 {
                let e = i as f32 * 2.0 * s;
                fill_rrect(
                    pm,
                    panel.x - e,
                    panel.y - e + 4.0 * s,
                    panel.w + 2.0 * e,
                    panel.h + 2.0 * e,
                    theme.radius * s + e,
                    Color { r: 0, g: 0, b: 0, a: (14 - i * 2) as u8 },
                );
            }
            fill_rrect(pm, panel.x, panel.y, panel.w, panel.h, theme.radius * s, bg);
            if let Some(path) = rrect(panel.x + 0.5, panel.y + 0.5, panel.w - 1.0, panel.h - 1.0, theme.radius * s) {
                let st = Stroke { width: 1.0, ..Default::default() };
                pm.stroke_path(&path, &paint(Color::rgb(255, 255, 255).with_alpha(0.08)), &st, Transform::identity(), None);
            }
        }
        BarStyle::Full | BarStyle::Minimal => {
            let top = sk(bg.with_alpha(0.0));
            let mid = sk(bg.with_alpha(if theme.style == BarStyle::Full { 0.75 } else { 0.5 }));
            let bot = sk(bg);
            let shader = LinearGradient::new(
                Point::from_xy(0.0, panel.y),
                Point::from_xy(0.0, panel.y + panel.h),
                vec![GradientStop::new(0.0, top), GradientStop::new(0.45, mid), GradientStop::new(1.0, bot)],
                SpreadMode::Pad,
                Transform::identity(),
            );
            if let (Some(shader), Some(rect)) = (shader, Rect::from_xywh(panel.x, panel.y, panel.w, panel.h)) {
                let paint = Paint { shader, anti_alias: false, ..Default::default() };
                pm.fill_rect(rect, &paint, Transform::identity(), None);
            }
        }
    }
    // Los píxeles 100 % transparentes dejan pasar el clic al vídeo; el fondo
    // de la barra se marca con alfa 1 para que la barra entera sea clicable.
    if theme.style != BarStyle::Floating {
        fill_rrect(pm, panel.x, panel.y, panel.w, panel.h, 0.0, Color { r: 0, g: 0, b: 0, a: 1 });
    }
}

/// Todo lo que cambia (progreso, botones, tiempo, miniatura), encima de un
/// `pm` que ya tiene el fondo de `render_base`.
pub fn render_content(
    pm: &mut Pixmap,
    theme: &Theme,
    l: &Layout,
    st: &PlayerState,
    p: &Pointer,
    font: Option<&Font>,
    thumb: Option<&Thumb>,
) {
    let s = l.scale;
    let txt = theme.text;
    let dim = txt.with_alpha(0.7);

    // Barra de progreso.
    let seek_active = p.hover == Some(Hit::Seek) || p.dragging == Some(Hit::Seek);
    let th = theme.seek_height * s * if seek_active { 1.5 } else { 1.0 };
    let (sx, sw, scy) = (l.seek.x, l.seek.w, l.seek.cy());
    let frac = |v: f64| if st.duration > 0.0 { (v / st.duration).clamp(0.0, 1.0) as f32 } else { 0.0 };
    fill_rrect(pm, sx, scy - th / 2.0, sw, th, th / 2.0, txt.with_alpha(0.22));
    fill_rrect(pm, sx, scy - th / 2.0, sw * frac(st.buffered), th, th / 2.0, txt.with_alpha(0.22));
    if let (Some(x), true) = (p.x, seek_active) {
        let hx = (x - sx).clamp(0.0, sw);
        fill_rrect(pm, sx, scy - th / 2.0, hx, th, th / 2.0, txt.with_alpha(0.18));
    }
    let px = sw * frac(st.time);
    fill_rrect(pm, sx, scy - th / 2.0, px, th, th / 2.0, theme.accent);
    let knob = if seek_active { 7.0 } else { 5.0 } * s;
    if theme.style != BarStyle::Minimal || seek_active {
        fill_circle(pm, sx + px, scy, knob, theme.accent);
        fill_circle(pm, sx + px, scy, knob * 0.45, Color::rgb(255, 255, 255).with_alpha(0.9));
    }

    // Botones.
    let hover_bg = |pm: &mut Pixmap, r: R, hit: Hit| {
        if p.hover == Some(hit) {
            fill_circle(pm, r.cx(), r.cy(), r.w / 2.0, txt.with_alpha(0.12));
        }
    };
    let icon = 9.0 * s;

    // Play / pausa.
    hover_bg(pm, l.play, Hit::Play);
    let (cx, cy) = (l.play.cx(), l.play.cy());
    if st.paused {
        polygon(pm, &[(cx - icon * 0.55, cy - icon), (cx - icon * 0.55, cy + icon), (cx + icon * 0.95, cy)], txt);
    } else {
        fill_rrect(pm, cx - icon * 0.75, cy - icon * 0.9, icon * 0.5, icon * 1.8, icon * 0.15, txt);
        fill_rrect(pm, cx + icon * 0.25, cy - icon * 0.9, icon * 0.5, icon * 1.8, icon * 0.15, txt);
    }

    // Vídeo anterior / siguiente de la carpeta: ⏮ ⏭ (apagados si no hay).
    for (r, hit, dir, on) in [(l.prev, Hit::PrevVideo, -1.0f32, st.has_prev), (l.next, Hit::NextVideo, 1.0, st.has_next)] {
        if on {
            hover_bg(pm, r, hit);
        }
        let c = if on { txt } else { txt.with_alpha(0.3) };
        let (cx, cy) = (r.cx(), r.cy());
        let k = icon * 0.6;
        for off in [-0.55f32, 0.45] {
            let x0 = cx + dir * off * k;
            polygon(pm, &[(x0 - dir * k * 0.5, cy - k * 0.8), (x0 - dir * k * 0.5, cy + k * 0.8), (x0 + dir * k * 0.5, cy)], c);
        }
        fill_rrect(pm, cx + dir * k * 0.98 - k * 0.12, cy - k * 0.8, k * 0.24, 1.6 * k, k * 0.08, c);
    }

    // Fotograma a fotograma.
    for (r, hit, dir) in [(l.frame_back, Hit::FrameBack, -1.0f32), (l.frame_fwd, Hit::FrameForward, 1.0)] {
        if r.w <= 0.0 {
            continue;
        }
        hover_bg(pm, r, hit);
        let (cx, cy) = (r.cx(), r.cy());
        let k = icon * 0.62;
        // Triángulo + barra: |◀  ▶|
        polygon(pm, &[(cx - dir * k * 0.55, cy - k), (cx - dir * k * 0.55, cy + k), (cx + dir * k * 0.75, cy)], dim);
        fill_rrect(pm, cx + dir * k * 0.8 - k * 0.14, cy - k, k * 0.28, 2.0 * k, k * 0.1, dim);
    }

    // Tiempo.
    if let Some(f) = font {
        let size = 13.5 * s;
        f.draw(pm, &time_label(theme, st), l.time_x, l.row_cy + size * 0.36, size, dim);
    }

    // Volumen.
    hover_bg(pm, l.mute, Hit::Mute);
    let (cx, cy) = (l.mute.cx() - 3.0 * s, l.mute.cy());
    let u = icon / 9.0;
    polygon(
        pm,
        &[
            (cx - 7.0 * u, cy - 3.5 * u),
            (cx - 3.0 * u, cy - 3.5 * u),
            (cx + 2.0 * u, cy - 8.0 * u),
            (cx + 2.0 * u, cy + 8.0 * u),
            (cx - 3.0 * u, cy + 3.5 * u),
            (cx - 7.0 * u, cy + 3.5 * u),
        ],
        txt,
    );
    if st.muted || st.volume <= 0.0 {
        let mut pb = PathBuilder::new();
        pb.move_to(cx + 6.0 * u, cy - 4.0 * u);
        pb.line_to(cx + 12.0 * u, cy + 4.0 * u);
        pb.move_to(cx + 12.0 * u, cy - 4.0 * u);
        pb.line_to(cx + 6.0 * u, cy + 4.0 * u);
        stroke(pm, pb.finish(), 1.8 * s, txt);
    } else {
        let waves = if st.volume > 66.0 { 2 } else { 1 };
        for i in 0..waves {
            let r = (6.0 + i as f32 * 4.5) * u;
            let mut pb = PathBuilder::new();
            let a = 0.85f32;
            pb.move_to(cx + 2.0 * u + r * a.cos(), cy - r * a.sin());
            pb.quad_to(cx + 2.0 * u + r * 1.25, cy, cx + 2.0 * u + r * a.cos(), cy + r * a.sin());
            stroke(pm, pb.finish(), 1.6 * s, txt);
        }
    }
    if l.volume.w > 0.0 {
        let vol_active = p.hover == Some(Hit::Volume) || p.dragging == Some(Hit::Volume);
        let vh = 3.0 * s * if vol_active { 1.4 } else { 1.0 };
        let (vx, vw, vcy) = (l.volume.x, l.volume.w, l.volume.cy());
        let vf = if st.muted { 0.0 } else { (st.volume / 100.0).clamp(0.0, 1.0) as f32 };
        fill_rrect(pm, vx, vcy - vh / 2.0, vw, vh, vh / 2.0, txt.with_alpha(0.25));
        fill_rrect(pm, vx, vcy - vh / 2.0, vw * vf, vh, vh / 2.0, theme.accent);
        if vol_active {
            fill_circle(pm, vx + vw * vf, vcy, 6.0 * s, theme.accent);
        }
    }

    // Subtítulos.
    hover_bg(pm, l.subs, Hit::Subtitles);
    let (cx, cy) = (l.subs.cx(), l.subs.cy());
    let sub_col = if st.subtitles_on { txt } else { dim };
    stroke(pm, rrect(cx - 9.0 * u, cy - 6.5 * u, 18.0 * u, 13.0 * u, 3.0 * u), 1.6 * s, sub_col);
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 5.0 * u, cy + 1.5 * u);
    pb.line_to(cx + 1.0 * u, cy + 1.5 * u);
    pb.move_to(cx + 3.5 * u, cy + 1.5 * u);
    pb.line_to(cx + 5.0 * u, cy + 1.5 * u);
    pb.move_to(cx - 5.0 * u, cy - 2.0 * u);
    pb.line_to(cx - 3.0 * u, cy - 2.0 * u);
    pb.move_to(cx - 0.5 * u, cy - 2.0 * u);
    pb.line_to(cx + 5.0 * u, cy - 2.0 * u);
    stroke(pm, pb.finish(), 1.6 * s, sub_col);
    if st.subtitles_on {
        fill_rrect(pm, cx - 5.0 * u, cy + 9.5 * u, 10.0 * u, 2.0 * u, u, theme.accent);
    }

    // Menú (tres puntos).
    hover_bg(pm, l.menu, Hit::Menu);
    for i in -1..=1 {
        fill_circle(pm, l.menu.cx() + i as f32 * 5.5 * u, l.menu.cy(), 1.7 * u, txt);
    }

    // Pantalla completa.
    hover_bg(pm, l.fullscreen, Hit::Fullscreen);
    let (cx, cy) = (l.fullscreen.cx(), l.fullscreen.cy());
    let (o, k) = (7.5 * u, 4.0 * u);
    let mut pb = PathBuilder::new();
    for (sx_, sy_) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let (x, y) = (cx + sx_ * o, cy + sy_ * o);
        if st.fullscreen {
            // Esquinas hacia dentro: salir de pantalla completa.
            pb.move_to(x - sx_ * k, y);
            pb.line_to(x - sx_ * k, y - sy_ * k);
            pb.line_to(x, y - sy_ * k);
        } else {
            pb.move_to(x, y - sy_ * k);
            pb.line_to(x, y);
            pb.line_to(x - sx_ * k, y);
        }
    }
    stroke(pm, pb.finish(), 1.8 * s, txt);

    // Vista previa al pasar por la barra de progreso: miniatura + tiempo.
    if let (Some(x), true, Some(f)) = (p.x, seek_active && st.duration > 0.0, font) {
        let t = seek_fraction(l, x) * st.duration;
        let label = format_time(t);
        let size = 12.5 * s;
        let lw = f.measure(&label, size) + 16.0 * s;
        let lh = 24.0 * s;
        let mut label_y = l.seek.y - lh - 8.0 * s;
        if let (true, Some(th_img)) = (theme.thumbnails, thumb) {
            let (iw, ih) = (th_img.pixmap.width() as f32, th_img.pixmap.height() as f32);
            let w = thumb_width(theme) * s;
            let h = (w * ih / iw).min(w * THUMB_MAX_ASPECT);
            let w = h * iw / ih;
            // Generada a este mismo tamaño: pintarla píxel a píxel, sin
            // reescalar ni posiciones fraccionarias (que la emborronan).
            let (w, h) = if (w - iw).abs() <= 2.0 && (h - ih).abs() <= 2.0 { (iw, ih) } else { (w, h) };
            let tx = (x - w / 2.0).clamp(4.0 * s, l.width as f32 - w - 4.0 * s).round();
            let ty = (l.seek.y - h - 14.0 * s).round();
            let r = 8.0 * s;
            fill_rrect(pm, tx - 1.0, ty - 1.0, w + 2.0, h + 2.0, r + 1.0, Color { r: 0, g: 0, b: 0, a: 140 });
            if let Some(path) = rrect(tx, ty, w, h, r) {
                let shader = Pattern::new(
                    Pixmap::as_ref(&th_img.pixmap),
                    SpreadMode::Pad,
                    FilterQuality::Bilinear,
                    1.0,
                    Transform::from_row(w / iw, 0.0, 0.0, h / ih, tx, ty),
                );
                let paint = Paint { shader, anti_alias: true, ..Default::default() };
                pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                let st = Stroke { width: 1.0 * s, ..Default::default() };
                pm.stroke_path(&path, &self::paint(Color::rgb(255, 255, 255).with_alpha(0.18)), &st, Transform::identity(), None);
            }
            label_y = ty + h - lh - 6.0 * s;
        }
        let lx = (x - lw / 2.0).clamp(2.0, l.width as f32 - lw - 2.0);
        fill_rrect(pm, lx, label_y, lw, lh, lh / 2.0, theme.background.with_alpha(0.92));
        f.draw(pm, &label, lx + 8.0 * s, label_y + lh / 2.0 + size * 0.36, size, txt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiempos() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(65.4), "1:05");
        assert_eq!(format_time(3725.0), "1:02:05");
        assert_eq!(format_time(f64::NAN), "0:00");
    }

    #[test]
    fn zonas_de_clic() {
        let t = Theme::default();
        let l = layout(&t, 1280, 1.0);
        assert_eq!(hit_test(&l, l.play.cx(), l.play.cy()), Some(Hit::Play));
        assert_eq!(hit_test(&l, l.seek.cx(), l.seek.cy()), Some(Hit::Seek));
        assert_eq!(hit_test(&l, l.fullscreen.cx(), l.fullscreen.cy()), Some(Hit::Fullscreen));
        assert_eq!(hit_test(&l, 1.0, 1.0), None);
        assert!((seek_fraction(&l, l.seek.cx()) - 0.5).abs() < 1e-3);
    }

    #[test]
    fn snapshot_ignora_cambios_invisibles() {
        let t = Theme::default();
        let l = layout(&t, 1280, 1.0);
        let mut st = PlayerState { duration: 3600.0, time: 10.0, ..Default::default() };
        let a = snapshot(&t, &l, &st, &Pointer::default(), None);
        st.time = 10.01;
        assert_eq!(a, snapshot(&t, &l, &st, &Pointer::default(), None));
        st.time = 11.0;
        assert_ne!(a, snapshot(&t, &l, &st, &Pointer::default(), None));
    }

    /// Genera capturas de cada tema en target/previews (cargo test -- --ignored).
    #[test]
    #[ignore]
    fn capturas() {
        let font = Font::load_system();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/previews");
        std::fs::create_dir_all(&dir).unwrap();
        // Miniatura de prueba: un degradado con un "sol".
        let thumb = {
            let mut pm = Pixmap::new(320, 180).unwrap();
            let shader = LinearGradient::new(
                Point::from_xy(0.0, 0.0),
                Point::from_xy(0.0, 180.0),
                vec![
                    GradientStop::new(0.0, SkColor::from_rgba8(255, 140, 60, 255)),
                    GradientStop::new(1.0, SkColor::from_rgba8(40, 20, 80, 255)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            )
            .unwrap();
            pm.fill_rect(Rect::from_xywh(0.0, 0.0, 320.0, 180.0).unwrap(), &Paint { shader, ..Default::default() }, Transform::identity(), None);
            fill_circle(&mut pm, 220.0, 70.0, 30.0, Color::rgb(255, 230, 150));
            Some(Thumb { pixmap: std::rc::Rc::new(pm), generation: 1 })
        };
        for preset in crate::theme::PRESETS {
            let t = Theme::preset(preset);
            let l = layout(&t, 1280, 1.25);
            let mut pm = Pixmap::new(l.width, l.height).unwrap();
            let st = PlayerState {
                time: 1234.0,
                duration: 5400.0,
                buffered: 1700.0,
                paused: true,
                volume: 80.0,
                subtitles_on: true,
                has_next: true,
                ..Default::default()
            };
            let p = Pointer { hover: Some(Hit::Seek), x: Some(l.seek.x + l.seek.w * 0.62), dragging: None };
            render(&mut pm, &t, &l, &st, &p, font.as_ref(), thumb.as_ref());
            pm.save_png(dir.join(format!("{preset}.png"))).unwrap();
        }
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// Coste de repintar la barra al mover el ratón (cargo test --release -- --ignored medir).
    #[test]
    #[ignore]
    fn medir() {
        let font = Font::load_system();
        let t = Theme::default();
        let l = layout(&t, 2560, 1.25);
        let mut pm = Pixmap::new(l.width, l.height).unwrap();
        let st = PlayerState { duration: 3600.0, time: 100.0, volume: 70.0, ..Default::default() };
        let thumb = Thumb { pixmap: std::rc::Rc::new(Pixmap::new(262, 147).unwrap()), generation: 1 };
        let n = 200;
        let start = std::time::Instant::now();
        let mut dst = vec![0u8; pm.data().len()];
        for i in 0..n {
            let p = Pointer { hover: Some(Hit::Seek), x: Some(100.0 + i as f32 * 5.0), dragging: None };
            render(&mut pm, &t, &l, &st, &p, font.as_ref(), Some(&thumb));
            for (d, s) in dst.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = s[3];
            }
        }
        eprintln!("{}x{}: {:.2} ms por repintado", l.width, l.height, start.elapsed().as_secs_f64() * 1000.0 / n as f64);
        let start = std::time::Instant::now();
        for _ in 0..n {
            pm.fill(SkColor::TRANSPARENT);
        }
        eprintln!("fill: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0 / n as f64);
        let start = std::time::Instant::now();
        for i in 0..n {
            let p = Pointer { hover: Some(Hit::Seek), x: Some(100.0 + i as f32 * 5.0), dragging: None };
            render(&mut pm, &t, &l, &st, &p, font.as_ref(), None);
        }
        eprintln!("sin miniatura: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0 / n as f64);
        let start = std::time::Instant::now();
        for i in 0..n {
            let p = Pointer { hover: Some(Hit::Seek), x: Some(100.0 + i as f32 * 5.0), dragging: None };
            render(&mut pm, &t, &l, &st, &p, None, None);
        }
        eprintln!("sin texto: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0 / n as f64);
        let start = std::time::Instant::now();
        for _ in 0..n {
            for (d, s) in dst.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = s[3];
            }
        }
        eprintln!("copia: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0 / n as f64);
        let mut base = Pixmap::new(l.width, l.height).unwrap();
        render_base(&mut base, &t, &l);
        let start = std::time::Instant::now();
        for i in 0..n {
            let p = Pointer { hover: Some(Hit::Seek), x: Some(100.0 + i as f32 * 5.0), dragging: None };
            pm.data_mut().copy_from_slice(base.data());
            render_content(&mut pm, &t, &l, &st, &p, font.as_ref(), Some(&thumb));
        }
        eprintln!("con fondo guardado: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0 / n as f64);
    }
}

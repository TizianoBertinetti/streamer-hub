//! Las dos paletas de uplifto_ui (`app/uplifto_ui/theme.py`): papel y tinta, y laca negra y bermellón.
//! Las pantallas usan los colores por su nombre (`pal().ink`), nunca un hex suelto.

use creamui_theme::{Color, ColorScheme, Theme};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Texto general, títulos, links y registros (`FONT_STACKS` de uplifto_ui).
pub const F_UI: &str = "Segoe UI";
pub const F_DISPLAY: &str = "Century, Georgia";
pub const F_MONO: &str = "Consolas";
pub const F_TERMINAL: &str = "MS Gothic, Consolas";

pub const TRANSPARENT: Color = Color::rgba(0, 0, 0, 0);

/// Los tamaños de texto de Ajustes → Apariencia.
pub const TEXT_SCALES: [(f32, &str); 4] = [(0.9, "Más chico"), (1.0, "Normal"), (1.15, "Grande"), (1.3, "Muy grande")];

const fn hex(rgb: u32) -> Color {
    Color::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub struct Palette {
    pub paper: Color,
    pub sidebar: Color,
    pub panel: Color,
    pub panel_head: Color,
    pub field: Color,
    pub field_ro: Color,
    pub hover: Color,
    pub line: Color,
    pub line_strong: Color,
    pub ruled: Color,
    pub ink: Color,
    pub ink_2: Color,
    pub ink_3: Color,
    pub ink_off: Color,
    pub shu: Color,
    pub shu_hover: Color,
    pub shu_press: Color,
    pub shu_edge: Color,
    pub shu_text: Color,
    pub on_shu: Color,
    pub ai: Color,
    pub select_bg: Color,
    pub key_edge: Color,
    pub key_press: Color,
    pub ok_ink: Color,
    pub ok_bg: Color,
    pub ok_dot: Color,
    pub warn_ink: Color,
    pub warn_bg: Color,
    pub warn_dot: Color,
    pub err_ink: Color,
    pub err_bg: Color,
    pub err_dot: Color,
    pub idle_ink: Color,
    pub idle_bg: Color,
    pub idle_dot: Color,
    pub console_bg: Color,
    pub console_ink: Color,
    pub preview_bg: Color,
}

static LIGHT: Palette = Palette {
    paper: hex(0xF2EEE6),
    sidebar: hex(0xE8E2D6),
    panel: hex(0xFCFAF6),
    panel_head: hex(0xF5F1E9),
    field: hex(0xFFFEFB),
    field_ro: hex(0xF3EFE7),
    hover: hex(0xECE6DB),
    line: hex(0xDED7CA),
    line_strong: hex(0xC3BAA9),
    ruled: hex(0xEDE8DF),
    ink: hex(0x23211D),
    ink_2: hex(0x5F594F),
    ink_3: hex(0x6F685C),
    ink_off: hex(0xA39C8F),
    shu: hex(0xC8402B),
    shu_hover: hex(0xB53924),
    shu_press: hex(0x9E311E),
    shu_edge: hex(0x842819),
    shu_text: hex(0xB23A26),
    on_shu: hex(0xFFF9F2),
    ai: hex(0x2D4C74),
    select_bg: hex(0xDCE3EC),
    key_edge: hex(0xB4AA98),
    key_press: hex(0xEAE4D9),
    ok_ink: hex(0x2E6B45),
    ok_bg: hex(0xE1EDE2),
    ok_dot: hex(0x3E8C58),
    warn_ink: hex(0x86590D),
    warn_bg: hex(0xF6EACB),
    warn_dot: hex(0xD29A20),
    err_ink: hex(0xA1291E),
    err_bg: hex(0xF7E0DB),
    err_dot: hex(0xCC3B2C),
    idle_ink: hex(0x6A6358),
    idle_bg: hex(0xECE7DE),
    idle_dot: hex(0xA9A091),
    console_bg: hex(0x23211D),
    console_ink: hex(0xE6DFD2),
    preview_bg: hex(0x1D1C1A),
};

static DARK: Palette = Palette {
    paper: hex(0x1B1A18),
    sidebar: hex(0x151413),
    panel: hex(0x232220),
    panel_head: hex(0x1F1E1C),
    field: hex(0x181715),
    field_ro: hex(0x1E1D1B),
    hover: hex(0x2B2926),
    line: hex(0x35322D),
    line_strong: hex(0x4A463F),
    ruled: hex(0x292724),
    ink: hex(0xECE6DA),
    ink_2: hex(0xABA395),
    ink_3: hex(0x958D80),
    ink_off: hex(0x6A645A),
    shu: hex(0xC9452E),
    shu_hover: hex(0xD65239),
    shu_press: hex(0xA93A26),
    shu_edge: hex(0x7E2A1B),
    shu_text: hex(0xE06A50),
    on_shu: hex(0xFFF6EE),
    ai: hex(0x8EA8CB),
    select_bg: hex(0x2B3646),
    key_edge: hex(0x0D0C0B),
    key_press: hex(0x34322E),
    ok_ink: hex(0x8DC29C),
    ok_bg: hex(0x1E2B22),
    ok_dot: hex(0x5DAA74),
    warn_ink: hex(0xDDB35F),
    warn_bg: hex(0x30281A),
    warn_dot: hex(0xD7A030),
    err_ink: hex(0xEC8D7C),
    err_bg: hex(0x3A211C),
    err_dot: hex(0xDD5840),
    idle_ink: hex(0xABA395),
    idle_bg: hex(0x2A2825),
    idle_dot: hex(0x6E675D),
    console_bg: hex(0x121110),
    console_ink: hex(0xDDD6C8),
    preview_bg: hex(0x0F0E0D),
};

static IS_DARK: AtomicBool = AtomicBool::new(true);
/// Los bits del `f32` de la escala; 1.0 al arrancar.
static TEXT_SCALE: AtomicU32 = AtomicU32::new(0x3F80_0000);

/// La paleta del tema activo.
pub fn pal() -> &'static Palette {
    if IS_DARK.load(Ordering::Relaxed) {
        &DARK
    } else {
        &LIGHT
    }
}

pub fn set_dark(dark: bool) {
    IS_DARK.store(dark, Ordering::Relaxed);
}

pub fn is_dark() -> bool {
    IS_DARK.load(Ordering::Relaxed)
}

pub fn text_scale() -> f32 {
    f32::from_bits(TEXT_SCALE.load(Ordering::Relaxed))
}

pub fn set_text_scale(scale: f32) {
    TEXT_SCALE.store(scale.clamp(0.8, 1.5).to_bits(), Ordering::Relaxed);
}

/// Un tamaño de letra con la escala elegida en Apariencia.
pub fn fs(size: f32) -> f32 {
    size * text_scale()
}

/// El tema de CreamUI para los controles propios (listas desplegables, barras de scroll).
pub fn uplifto() -> Theme {
    let p = pal();
    let mut theme = if is_dark() { Theme::dark() } else { Theme::light() };
    theme.font_family = F_UI;
    theme.text_scale = text_scale();
    theme.typography.body = fs(13.0);
    theme.colors = ColorScheme {
        surface: p.paper,
        surface_elevated: p.panel,
        surface_hover: p.hover,
        accent: p.shu,
        accent_hover: p.shu_hover,
        accent_pressed: p.shu_press,
        selection_background: p.shu,
        selection_text: p.on_shu,
        text_primary: p.ink,
        text_secondary: p.ink_2,
        text_disabled: p.ink_off,
        border: p.line,
        border_strong: p.line_strong,
        danger: p.err_dot,
        warning: p.warn_dot,
        success: p.ok_dot,
    };
    // Sobrio: esquinas casi rectas, nada de píldoras.
    theme.radius_small = 2.0;
    theme.radius_medium = 2.0;
    theme.radius_large = 2.0;
    theme.button_radius = 2.0;
    theme.input_radius = 2.0;
    theme.card_radius = 2.0;
    theme.tabs_radius = 0.0;
    theme.tab_radius = 0.0;
    theme.sidebar_radius = 0.0;
    theme.sidebar_item_radius = 0.0;
    theme
}

/// CreamUI busca la negrita por el nombre del archivo y en Windows se llama `segoeuib.ttf`: sin esto,
/// toda la negrita sale regular.
pub fn register_fonts() {
    let fonts = std::env::var("WINDIR").map_or_else(|_| r"C:\Windows".into(), std::path::PathBuf::from).join("Fonts");
    if let Err(e) = creamui_fonts::register_file(F_UI, creamui_fonts::FontWeight::Bold, fonts.join("segoeuib.ttf")) {
        tracing::warn!("No se pudo cargar Segoe UI Bold: {e}");
    }
}

/// `#rrggbb` del usuario (Kick lo manda); si no se entiende, tinta.
pub fn parse_hex(hex: &str) -> Color {
    let h = hex.trim().trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    match (h.len(), byte(0), byte(2), byte(4)) {
        (6 | 8, Some(r), Some(g), Some(b)) => Color::rgb(r, g, b),
        _ => pal().ink,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_colores_hex_o_cae_en_tinta() {
        let c = parse_hex("#E9113C");
        assert_eq!((c.r, c.g, c.b), (0xE9, 0x11, 0x3C));
        let ink = pal().ink;
        let c = parse_hex("rojo");
        assert_eq!((c.r, c.g, c.b), (ink.r, ink.g, ink.b));
        let c = parse_hex("#fff");
        assert_eq!((c.r, c.g, c.b), (ink.r, ink.g, ink.b));
    }

    #[test]
    fn las_paletas_son_las_de_uplifto_ui() {
        assert_eq!((LIGHT.paper.r, LIGHT.paper.g, LIGHT.paper.b), (0xF2, 0xEE, 0xE6));
        assert_eq!((DARK.shu_text.r, DARK.shu_text.g, DARK.shu_text.b), (0xE0, 0x6A, 0x50));
    }
}

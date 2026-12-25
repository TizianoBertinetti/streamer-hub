//! Temas de los overlays: colores, letra y CSS propio.
//!
//! Las páginas de `backend/public_*` no se tocan: el servidor les agrega el tema al servirlas y se lo
//! actualiza en vivo. Todos los overlays toman sus colores de las variables de `/shared/overlay.css`.

use regex::{Captures, Regex};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::LazyLock;

pub const SECTION: &str = "overlay_themes";
/// Las claves que guarda la sección.
pub const KEYS: [&str; 7] = ["preset", "accent", "font", "lacquer", "chat_size", "css", "per_tool"];
pub const DEFAULT_PRESET: &str = "clasico";
const FORMAT: &str = "streamer-hub-theme";
const VERSION: u64 = 1;
pub const MAX_CSS: usize = 32 * 1024;
const MAX_FILE: u64 = 256 * 1024;
const MAX_PER_TOOL: usize = 32;
const DEFAULT_LACQUER: i64 = 90;
const DEFAULT_CHAT_SIZE: i64 = 100;

pub struct Preset {
    pub key: &'static str,
    pub name: &'static str,
    pub paper: &'static str,
    pub paper_2: &'static str,
    pub line: &'static str,
    pub ink: &'static str,
    pub ink_2: &'static str,
    pub ink_3: &'static str,
    pub accent: &'static str,
    pub accent_deep: &'static str,
    pub on_accent: &'static str,
    pub lacquer: &'static str,
    pub lacquer_line: &'static str,
    pub kinari: &'static str,
    pub kinari_2: &'static str,
    /// La letra propia del tema.
    pub font: &'static str,
}

#[rustfmt::skip]
pub const PRESETS: [Preset; 8] = [
    Preset { key: "clasico", name: "Clásico", paper: "#F2EEE6", paper_2: "#EAE3D6", line: "#C3BAA9", ink: "#23211D", ink_2: "#5F594F", ink_3: "#6F685C", accent: "#C8402B", accent_deep: "#9E311E", on_accent: "#FFF9F2", lacquer: "#181715", lacquer_line: "#4A463F", kinari: "#ECE6DA", kinari_2: "#ABA395", font: "default" },
    Preset { key: "laca", name: "Laca negra", paper: "#1F1E1B", paper_2: "#2A2824", line: "#4A463F", ink: "#ECE6DA", ink_2: "#ABA395", ink_3: "#958D80", accent: "#D6533C", accent_deep: "#A93A26", on_accent: "#FFF6EE", lacquer: "#121110", lacquer_line: "#3A3732", kinari: "#ECE6DA", kinari_2: "#ABA395", font: "default" },
    Preset { key: "indigo", name: "Índigo", paper: "#EEF1F5", paper_2: "#DFE5ED", line: "#B4BFCE", ink: "#1C2838", ink_2: "#4A5A70", ink_3: "#616F83", accent: "#2D4C74", accent_deep: "#1F3654", on_accent: "#F4F7FB", lacquer: "#121A26", lacquer_line: "#3B4A60", kinari: "#E4EAF2", kinari_2: "#A5B2C4", font: "default" },
    Preset { key: "bosque", name: "Bosque", paper: "#EFF2EA", paper_2: "#E0E6D8", line: "#B5C0A8", ink: "#1F2A20", ink_2: "#4E5C4D", ink_3: "#657162", accent: "#2E6B45", accent_deep: "#1F4E31", on_accent: "#F3F8F1", lacquer: "#141E17", lacquer_line: "#3D4D40", kinari: "#E3EADF", kinari_2: "#A6B3A3", font: "default" },
    Preset { key: "ciruela", name: "Ciruela", paper: "#F4EEF1", paper_2: "#E8DCE3", line: "#C6B3BE", ink: "#2B1F28", ink_2: "#63505D", ink_3: "#7A6774", accent: "#7A3558", accent_deep: "#5A2540", on_accent: "#FBF4F8", lacquer: "#20151D", lacquer_line: "#52404C", kinari: "#EFE3EA", kinari_2: "#B8A5B1", font: "default" },
    Preset { key: "oro", name: "Oro viejo", paper: "#1C1914", paper_2: "#282319", line: "#4D4431", ink: "#EDE2C8", ink_2: "#B5A888", ink_3: "#8C8167", accent: "#B98A2E", accent_deep: "#8C6720", on_accent: "#1C1914", lacquer: "#110F0B", lacquer_line: "#4A4130", kinari: "#EDE2C8", kinari_2: "#B5A888", font: "serif" },
    Preset { key: "nieve", name: "Nieve", paper: "#F7F7F5", paper_2: "#EBEBE8", line: "#C4C4C0", ink: "#1E1E1E", ink_2: "#5A5A5A", ink_3: "#717171", accent: "#3A3A3A", accent_deep: "#1E1E1E", on_accent: "#FFFFFF", lacquer: "#161616", lacquer_line: "#4A4A4A", kinari: "#EDEDED", kinari_2: "#ABABAB", font: "sans" },
    Preset { key: "consola", name: "Consola", paper: "#14160F", paper_2: "#1E2116", line: "#3E4430", ink: "#D9C98A", ink_2: "#A89B68", ink_3: "#887F5E", accent: "#C9A227", accent_deep: "#9A7B1C", on_accent: "#14160F", lacquer: "#0E100B", lacquer_line: "#3E4430", kinari: "#D9C98A", kinari_2: "#A89B68", font: "mono" },
];

pub const FONTS: &[(&str, &str)] = &[("default", "Del tema"), ("sans", "Moderna"), ("serif", "Clásica"), ("mono", "Terminal")];

fn font_stack(key: &str) -> Option<&'static str> {
    match key {
        "sans" => Some(r#""Segoe UI", system-ui, sans-serif"#),
        "serif" => Some(r#"Georgia, "Yu Mincho", serif"#),
        "mono" => Some(r#"Consolas, "MS Gothic", monospace"#),
        _ => None,
    }
}

pub fn find_preset(key: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.key == key)
}

pub fn default_settings() -> Value {
    json!({ "preset": DEFAULT_PRESET, "accent": "", "font": "default", "lacquer": DEFAULT_LACQUER, "chat_size": DEFAULT_CHAT_SIZE, "css": "", "per_tool": {} })
}

/// Rojo, verde y azul de un color `#RRGGBB`.
pub fn rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let digits = hex.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let part = |range| u8::from_str_radix(&digits[range], 16).ok();
    Some((part(0..2)?, part(2..4)?, part(4..6)?))
}

/// El color en mayúsculas, o vacío si no es un `#RRGGBB`.
pub fn clean_accent(value: &str) -> String {
    let value = value.trim();
    if rgb(value).is_some() { value.to_uppercase() } else { String::new() }
}

static COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)/\*.*?(\*/|$)").unwrap());
static IMPORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)@import[^;]*;?").unwrap());
static LOADER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(-webkit-)?image-set\s*\(|\bsrc\s*\(").unwrap());
static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)]*))"#).unwrap());

/// Solo imágenes y letras incluidas en el mismo CSS o archivos del propio overlay.
fn local_url(target: &str) -> bool {
    // Como el navegador: saca tabulaciones y saltos, y lo invisible de las puntas
    let clean: String = target.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    let lower = clean.trim_matches(|c: char| c.is_whitespace() || c.is_control()).to_lowercase();
    if lower.starts_with("data:image/") || lower.starts_with("data:font/") || lower.starts_with('#') {
        return true;
    }
    !lower.starts_with("//") && !lower.contains(':')
}

/// Deja el CSS listo para meterlo en la página. Un tema bajado de internet no puede cerrar la etiqueta
/// ni pedir nada afuera, porque eso avisaría a un tercero cada vez que se abre OBS.
pub fn clean_css(css: &str) -> String {
    let mut end = css.len().min(MAX_CSS);
    while !css.is_char_boundary(end) {
        end -= 1;
    }
    let text: String = css[..end].chars().filter(|c| !matches!(c, '<' | '\\' | '\0')).collect();
    let text = COMMENT.replace_all(&text, "");
    let text = IMPORT.replace_all(&text, "");
    let text = LOADER.replace_all(&text, "invalid(");
    let text = URL.replace_all(&text, |found: &Captures| {
        let target = [1, 2, 3].iter().find_map(|i| found.get(*i)).map_or("", |m| m.as_str());
        if local_url(target) { found[0].to_string() } else { format!("invalid{}", &found[0][3..]) }
    });
    text.trim().to_string()
}

fn known_preset(value: &Value) -> Option<&'static str> {
    value.as_str().and_then(find_preset).map(|p| p.key)
}

fn number(value: &Value, min: i64, max: i64, default: i64) -> i64 {
    value.as_i64().map_or(default, |n| n.clamp(min, max))
}

/// Solo lo que la app entiende, dentro de sus rangos: sirve para los ajustes y para un archivo ajeno.
pub fn normalize(value: &Value) -> Value {
    let font = value["font"].as_str().filter(|f| FONTS.iter().any(|(key, _)| key == f)).unwrap_or("default");
    let mut per_tool = Map::new();
    for (id, entry) in value["per_tool"].as_object().into_iter().flatten().take(MAX_PER_TOOL) {
        if id.is_empty() || id.len() > 32 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        let preset = known_preset(&entry["preset"]).unwrap_or("");
        let css = clean_css(entry["css"].as_str().unwrap_or(""));
        if !preset.is_empty() || !css.is_empty() {
            per_tool.insert(id.clone(), json!({ "preset": preset, "css": css }));
        }
    }
    json!({
        "preset": known_preset(&value["preset"]).unwrap_or(DEFAULT_PRESET),
        "accent": clean_accent(value["accent"].as_str().unwrap_or("")),
        "font": font,
        "lacquer": number(&value["lacquer"], 40, 100, DEFAULT_LACQUER),
        "chat_size": number(&value["chat_size"], 70, 200, DEFAULT_CHAT_SIZE),
        "css": clean_css(value["css"].as_str().unwrap_or("")),
        "per_tool": per_tool,
    })
}

fn variables(preset: &Preset, accent: &str, font: &str, lacquer: i64) -> String {
    let (shade, deep, on_accent) = match rgb(accent) {
        Some((r, g, b)) => {
            let dark = |c: u8| (f32::from(c) * 0.78) as u8;
            let light = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b) > 150.0;
            (accent.to_string(), format!("#{:02X}{:02X}{:02X}", dark(r), dark(g), dark(b)), if light { "#23211D" } else { "#FFF9F2" })
        }
        None => (preset.accent.to_string(), preset.accent_deep.to_string(), preset.on_accent),
    };
    let (r, g, b) = rgb(preset.lacquer).unwrap_or((24, 23, 21));
    let mut out = format!(
        ":root{{--paper:{};--paper-2:{};--line:{};--ink:{};--ink-2:{};--ink-3:{};--shu:{shade};--shu-deep:{deep};--on-shu:{on_accent};--lacquer:rgba({r},{g},{b},{:.2});--lacquer-solid:{};--lacquer-line:{};--kinari:{};--kinari-2:{};",
        preset.paper, preset.paper_2, preset.line, preset.ink, preset.ink_2, preset.ink_3, lacquer as f32 / 100.0, preset.lacquer, preset.lacquer_line, preset.kinari, preset.kinari_2
    );
    let chosen = if font == "default" { preset.font } else { font };
    if let Some(stack) = font_stack(chosen) {
        out.push_str(&format!("--f-ui:{stack};--f-display:{stack};"));
    }
    out.push('}');
    out
}

/// El CSS que le toca a un overlay. Sin cambios, no agrega nada.
pub fn css_for(settings: &Value, tool: &str) -> String {
    let s = normalize(settings);
    let own = &s["per_tool"][tool];
    let own_preset = own["preset"].as_str().filter(|p| !p.is_empty());
    let preset = own_preset.or(s["preset"].as_str()).and_then(find_preset).unwrap_or(&PRESETS[0]);
    let accent = if own_preset.is_some() { "" } else { s["accent"].as_str().unwrap_or("") };
    let font = s["font"].as_str().unwrap_or("default");
    let lacquer = s["lacquer"].as_i64().unwrap_or(DEFAULT_LACQUER);
    let mut out = String::new();
    if preset.key != DEFAULT_PRESET || !accent.is_empty() || font != "default" || lacquer != DEFAULT_LACQUER {
        out.push_str(&variables(preset, accent, font, lacquer));
        if tool == "alerts" || tool == "canvas" {
            out.push_str(ALERT_REDS);
        }
    }
    for css in [s["css"].as_str().unwrap_or(""), own["css"].as_str().unwrap_or("")] {
        if !css.is_empty() {
            out.push('\n');
            out.push_str(css);
        }
    }
    out
}

/// Las alertas pintan cada tipo con un color fijo; los rojos de fábrica (shu y beni) pasan a seguir el
/// acento del tema. Los otros colores son una elección por tipo y se respetan.
const ALERT_REDS: &str = "
.alert[style*=\"#C8402B\" i]{--band:var(--shu)!important}.alert[style*=\"#9E311E\" i]{--band:var(--shu-deep)!important}";

/// Escucha los cambios del tema y los aplica sin recargar: OBS no pierde lo que está mostrando.
const LIVE: &str = "(function(){var s=document.getElementById('hub-theme');if(s&&window.EventSource)new EventSource('/__hub/theme').onmessage=function(e){s.textContent=JSON.parse(e.data)}})();";

/// Agrega el tema al final del `<head>`, para que pise los estilos de la página.
pub fn inject(html: &str, css: &str) -> String {
    let tag = format!(r#"<style id="hub-theme">{}</style><script>{LIVE}</script>"#, css.replace('<', ""));
    match html.find("</head>") {
        Some(at) => format!("{}{tag}{}", &html[..at], &html[at..]),
        None => format!("{tag}{html}"),
    }
}

/// El archivo para compartir un tema.
pub fn to_file(settings: &Value) -> String {
    let file = json!({ "format": FORMAT, "version": VERSION, "theme": normalize(settings) });
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

pub fn parse_file(text: &str) -> Result<Value, String> {
    let file: Value = serde_json::from_str(text).map_err(|_| "El archivo no es un tema válido.".to_string())?;
    if file["format"] != FORMAT || !file["theme"].is_object() {
        return Err("El archivo no es un tema del Streamer Hub.".into());
    }
    if file["version"].as_u64().unwrap_or(0) > VERSION {
        return Err("Ese tema es de una versión más nueva de la app.".into());
    }
    Ok(normalize(&file["theme"]))
}

pub fn read_file(path: &Path) -> Result<Value, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("No se pudo leer el archivo: {e}"))?.len();
    if size > MAX_FILE {
        return Err("El archivo es demasiado grande para ser un tema.".into());
    }
    parse_file(&std::fs::read_to_string(path).map_err(|e| format!("No se pudo leer el archivo: {e}"))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_cambios_el_overlay_queda_igual() {
        assert_eq!(css_for(&default_settings(), "alerts"), "");
        assert_eq!(css_for(&json!({}), "multichat"), "");
    }

    #[test]
    fn el_tema_cambia_las_variables_de_los_overlays() {
        let css = css_for(&json!({ "preset": "indigo" }), "alerts");
        assert!(css.contains("--shu:#2D4C74") && css.contains("--paper:#EEF1F5"), "{css}");
        assert!(css.contains("--lacquer:rgba(18,26,38,0.90)"), "{css}");
        // El rojo de fábrica de las alertas sigue al tema; en los otros overlays no hace falta
        assert!(css.contains(r##".alert[style*="#C8402B" i]{--band:var(--shu)!important}"##), "{css}");
        assert!(!css_for(&json!({ "preset": "indigo" }), "multichat").contains(".alert["));
    }

    #[test]
    fn el_color_propio_calcula_su_sombra_y_su_texto() {
        let css = css_for(&json!({ "accent": "#ffcc00" }), "alerts");
        assert!(css.contains("--shu:#FFCC00") && css.contains("--shu-deep:#C69F00") && css.contains("--on-shu:#23211D"), "{css}");
    }

    #[test]
    fn un_overlay_puede_tener_su_propio_tema() {
        let settings = json!({ "preset": "bosque", "accent": "#112233", "css": ".a{color:red}", "per_tool": { "alerts": { "preset": "oro", "css": ".b{color:blue}" } } });
        let alerts = css_for(&settings, "alerts");
        assert!(alerts.contains("--shu:#B98A2E") && alerts.contains(".a{color:red}") && alerts.contains(".b{color:blue}"), "{alerts}");
        let chat = css_for(&settings, "multichat");
        assert!(chat.contains("--shu:#112233") && !chat.contains(".b{color:blue}"), "{chat}");
    }

    #[test]
    fn la_letra_del_tema_se_puede_cambiar() {
        assert!(css_for(&json!({ "preset": "consola" }), "alerts").contains("--f-ui:Consolas"));
        assert!(css_for(&json!({ "preset": "consola", "font": "serif" }), "alerts").contains("--f-ui:Georgia"));
    }

    #[test]
    fn el_tamano_del_chat_ya_no_va_en_el_tema() {
        // Lo maneja chat_look: el tema solo lo guarda para heredarlo
        let settings = json!({ "chat_size": 150 });
        assert_eq!(css_for(&settings, "multichat"), "");
        assert_eq!(css_for(&settings, "alerts"), "");
    }

    #[test]
    fn el_css_no_puede_pedir_nada_afuera() {
        let clean = clean_css(r#"@import url("https://malo.test/x.css"); .a{background:url(https://malo.test/p.png)} .b{background:URL( 'http://malo.test' )} .c{background:image-set("https://malo.test/i.png" 1x)} .d{background:url(//malo.test/p.png)}"#);
        assert!(!clean.contains("@import"), "{clean}");
        assert_eq!(clean.matches("url(").count(), 0, "{clean}");
        assert!(!clean.to_lowercase().contains("image-set"), "{clean}");
    }

    #[test]
    fn el_css_no_se_deja_enganar_con_espacios() {
        for css in ["a{background:url(\" https://malo.test/p.png\")}", "a{background:url('ht\ttps://malo.test/p.png')}", "a{background:url(\"/\t/malo.test/p.png\")}", "a{background:url(' //malo.test/p.png')}", "a{background:url(\"https://malo.test/p.png"] {
            assert!(!clean_css(css).contains("url("), "{css}");
        }
        let local = "a{background:url(\"mi fondo (1).png\")}";
        assert_eq!(clean_css(local), local);
    }

    #[test]
    fn el_css_conserva_lo_local() {
        let css = ".a{background:url(data:image/png;base64,AAAA)} .b{background:url('/custom/fondo.png')}";
        assert_eq!(clean_css(css), css);
    }

    #[test]
    fn el_css_no_puede_cerrar_la_etiqueta() {
        let clean = clean_css(r#"</style><script>alert(1)</script> .a{color:r\65 d}/* nota */"#);
        assert!(!clean.contains('<') && !clean.contains('\\') && !clean.contains("nota"), "{clean}");
    }

    #[test]
    fn el_css_largo_se_corta_sin_romper_letras() {
        let clean = clean_css(&"ñ".repeat(MAX_CSS));
        assert!(clean.len() <= MAX_CSS);
    }

    #[test]
    fn lo_desconocido_vuelve_a_lo_normal() {
        let s = normalize(&json!({ "preset": "nada", "accent": "rojo", "font": "x", "lacquer": 5, "chat_size": 900, "per_tool": { "a/b": { "preset": "oro" }, "alerts": { "preset": "nada" } } }));
        assert_eq!((s["preset"].as_str(), s["accent"].as_str(), s["font"].as_str()), (Some("clasico"), Some(""), Some("default")));
        assert_eq!((s["lacquer"].as_i64(), s["chat_size"].as_i64()), (Some(40), Some(200)));
        assert_eq!(s["per_tool"], json!({}));
    }

    #[test]
    fn el_tema_va_al_final_del_head() {
        let page = inject("<html><head><link href=\"a.css\"></head><body></body></html>", ".a{}");
        let (style, close) = (page.find("hub-theme").unwrap(), page.find("</head>").unwrap());
        assert!(page.find("a.css").unwrap() < style && style < close);
        assert!(inject("<p>hola</p>", "").ends_with("<p>hola</p>"));
    }

    #[test]
    fn un_tema_se_exporta_y_se_importa_igual() {
        let settings = normalize(&json!({ "preset": "ciruela", "accent": "#123456", "font": "mono", "lacquer": 70, "chat_size": 120, "css": ".a{color:red}", "per_tool": { "alerts": { "preset": "oro", "css": "" } } }));
        assert_eq!(parse_file(&to_file(&settings)).unwrap(), settings);
    }

    #[test]
    fn un_archivo_ajeno_no_se_importa() {
        assert!(parse_file("hola").is_err());
        assert!(parse_file(r#"{"format":"otro","theme":{}}"#).is_err());
        assert!(parse_file(r#"{"format":"streamer-hub-theme","version":99,"theme":{}}"#).is_err());
    }

    #[test]
    fn los_temas_usan_colores_validos_y_claves_unicas() {
        for (i, p) in PRESETS.iter().enumerate() {
            for color in [p.paper, p.paper_2, p.line, p.ink, p.ink_2, p.ink_3, p.accent, p.accent_deep, p.on_accent, p.lacquer, p.lacquer_line, p.kinari, p.kinari_2] {
                assert!(rgb(color).is_some(), "{} {color}", p.key);
            }
            assert!(PRESETS[i + 1..].iter().all(|other| other.key != p.key));
        }
    }
}

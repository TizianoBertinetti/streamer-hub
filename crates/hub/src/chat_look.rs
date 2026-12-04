//! Cómo se ve el chat en OBS (`docs/specs/001-chat-nuevo.md`).
//!
//! Se guarda en la sección `chat_look` de los ajustes y llega al overlay como el evento `chat_look`.
//! Todo lo que entra se recorta a sus rangos: un archivo roto o ajeno deja los valores iniciales,
//! que son los del chat de antes.

use serde_json::{json, Map, Value};

pub const SECTION: &str = "chat_look";
/// El evento de Socket.IO que lleva las opciones al overlay.
pub const EVENT: &str = "chat_look";

/// Las partes de un mensaje, en el orden inicial. El texto siempre se muestra.
pub const PARTS: [(&str, &str); 4] = [("platform", "Plataforma"), ("badges", "Insignias"), ("name", "Nombre"), ("text", "Mensaje")];

pub const KEEP: &[(&str, &str)] = &[("fade", "Se desvanecen"), ("stay", "Quedan")];
pub const LAYOUTS: &[(&str, &str)] = &[("inline", "En un renglón"), ("stacked", "Nombre arriba")];
pub const OUTLINES: &[(&str, &str)] = &[("thick", "Grueso"), ("thin", "Fino"), ("shadow", "Sombra"), ("none", "Ninguno")];
pub const BACKGROUNDS: &[(&str, &str)] = &[("none", "Transparente"), ("box", "Recuadro")];
pub const ENTERS: &[(&str, &str)] = &[("slide", "Deslizar"), ("fade", "Aparecer"), ("none", "Ninguna")];
pub const DIRECTIONS: &[(&str, &str)] = &[("bottom", "Nuevos abajo"), ("top", "Nuevos arriba")];
/// Las mismas letras que Temas; «default» es la del tema.
pub const FONTS: &[(&str, &str)] = crate::overlay_theme::FONTS;

/// (clave, mínimo, máximo, inicial)
pub const NUMBERS: [(&str, i64, i64, i64); 8] = [
    ("seconds", 5, 600, 20),
    ("fade_ms", 0, 3000, 500),
    ("max", 5, 100, 100),
    ("size", 70, 200, 100),
    ("gap", 0, 24, 6),
    ("box_opacity", 0, 100, 60),
    ("alert_seconds", 3, 60, 10),
    ("reply_chars", 20, 200, 80),
];

const CHOICES: [(&str, &[(&str, &str)]); 7] =
    [("keep", KEEP), ("layout", LAYOUTS), ("outline", OUTLINES), ("background", BACKGROUNDS), ("enter", ENTERS), ("direction", DIRECTIONS), ("font", FONTS)];

/// (clave, inicial)
pub const SWITCHES: [(&str, bool); 4] = [("show_platform", true), ("show_badges", true), ("show_reply", true), ("alerts", true)];

/// Los valores de antes. `chat_size` es el tamaño que estaba en Temas, si se había cambiado.
pub fn default_settings(chat_size: Option<i64>) -> Value {
    let mut out = Map::new();
    for (key, choices) in CHOICES {
        out.insert(key.into(), json!(choices[0].0));
    }
    for (key, _, _, default) in NUMBERS {
        out.insert(key.into(), json!(default));
    }
    for (key, default) in SWITCHES {
        out.insert(key.into(), json!(default));
    }
    out.insert("parts".into(), json!(PARTS.map(|(key, _)| key)));
    if let Some(size) = chat_size {
        out.insert("size".into(), json!(size.clamp(70, 200)));
    }
    Value::Object(out)
}

/// Un orden válido: cada parte una vez, sin claves desconocidas; lo que falte va al final.
fn clean_parts(value: &Value) -> Vec<&'static str> {
    let mut parts: Vec<&'static str> = Vec::new();
    for item in value.as_array().into_iter().flatten().filter_map(Value::as_str) {
        if let Some((key, _)) = PARTS.iter().find(|(key, _)| *key == item) {
            if !parts.contains(key) {
                parts.push(key);
            }
        }
    }
    for (key, _) in PARTS {
        if !parts.contains(&key) {
            parts.push(key);
        }
    }
    parts
}

/// Solo lo que el overlay entiende, dentro de sus rangos.
pub fn normalize(value: &Value, defaults: &Value) -> Value {
    let mut out = Map::new();
    for (key, choices) in CHOICES {
        let chosen = value[key].as_str().filter(|v| choices.iter().any(|(k, _)| k == v));
        out.insert(key.into(), json!(chosen.unwrap_or_else(|| defaults[key].as_str().unwrap_or(choices[0].0))));
    }
    for (key, min, max, _) in NUMBERS {
        let number = value[key].as_i64().or_else(|| value[key].as_f64().map(|n| n.round() as i64));
        out.insert(key.into(), json!(number.map_or_else(|| defaults[key].as_i64().unwrap_or(min), |n| n.clamp(min, max))));
    }
    for (key, default) in SWITCHES {
        out.insert(key.into(), json!(value[key].as_bool().unwrap_or(default)));
    }
    let parts = if value["parts"].is_array() { &value["parts"] } else { &defaults["parts"] };
    out.insert("parts".into(), json!(clean_parts(parts)));
    Value::Object(out)
}

/// Sube o baja una parte del mensaje.
pub fn move_part(parts: &Value, key: &str, up: bool) -> Value {
    let mut list = clean_parts(parts);
    if let Some(i) = list.iter().position(|k| *k == key) {
        let j = if up { i.checked_sub(1) } else { Some(i + 1).filter(|j| *j < list.len()) };
        if let Some(j) = j {
            list.swap(i, j);
        }
    }
    json!(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_valores_iniciales_son_los_del_chat_de_antes() {
        let look = normalize(&json!({}), &default_settings(None));
        assert_eq!(look["keep"], "fade");
        assert_eq!(look["seconds"], 20);
        assert_eq!(look["fade_ms"], 500);
        assert_eq!(look["max"], 100);
        assert_eq!(look["alert_seconds"], 10);
        assert_eq!(look["outline"], "thick");
        assert_eq!(look["parts"], json!(["platform", "badges", "name", "text"]));
    }

    #[test]
    fn hereda_el_tamano_que_estaba_en_temas() {
        assert_eq!(normalize(&json!({}), &default_settings(Some(130)))["size"], 130);
        assert_eq!(normalize(&json!({ "size": 90 }), &default_settings(Some(130)))["size"], 90);
    }

    #[test]
    fn un_valor_roto_o_ajeno_no_pasa() {
        let defaults = default_settings(None);
        let look = normalize(&json!({ "seconds": -4, "max": 9999, "keep": "<script>", "font": 3, "show_reply": "si", "otro": 1, "gap": 7.6 }), &defaults);
        assert_eq!(look["seconds"], 5);
        assert_eq!(look["max"], 100);
        assert_eq!(look["keep"], "fade");
        assert_eq!(look["font"], "default");
        assert_eq!(look["show_reply"], true);
        assert_eq!(look["gap"], 8);
        assert!(look.get("otro").is_none());
    }

    #[test]
    fn el_orden_de_las_partes_siempre_esta_completo() {
        let look = normalize(&json!({ "parts": ["text", "x", "text", "name"] }), &default_settings(None));
        assert_eq!(look["parts"], json!(["text", "name", "platform", "badges"]));
        let parts = json!(["platform", "badges", "name", "text"]);
        assert_eq!(move_part(&parts, "name", true), json!(["platform", "name", "badges", "text"]));
        assert_eq!(move_part(&parts, "platform", true), parts);
        assert_eq!(move_part(&parts, "text", false), parts);
    }
}

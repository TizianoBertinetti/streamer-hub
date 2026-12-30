//! La ayuda de cada herramienta, para mostrar en la ventana.

use crate::ayuda_textos::sheet;
use serde_json::{json, Value};

/// Un bloque de una hoja de ayuda.
pub enum Doc {
    Heading(&'static str),
    Text(&'static str),
    Steps(&'static [&'static str]),
    Bullets(&'static [&'static str]),
    Note(&'static str),
}

/// La clave de la hoja de cada pantalla.
fn sheet_key(screen: &str) -> &str {
    match screen {
        "chat" => "multichat",
        "voces" => "tts",
        "personajes" => "aichar",
        "alertas" => "alerts",
        "video" => "videoshare",
        "sonando" => "nowplaying",
        "comunidad" => "community",
        "extensible" => "subathon",
        "puntos" => "points",
        "comandos" => "commands",
        "temas" => "themes",
        other => other,
    }
}

pub fn view(screen: &str) -> Value {
    let blocks = sheet(sheet_key(screen)).unwrap_or_default().iter().map(|doc| match doc {
        Doc::Heading(text) => json!({ "tipo": "titulo", "texto": text }),
        Doc::Text(text) => json!({ "tipo": "texto", "texto": text }),
        Doc::Note(text) => json!({ "tipo": "nota", "texto": text }),
        Doc::Steps(items) => json!({ "tipo": "pasos", "items": items }),
        Doc::Bullets(items) => json!({ "tipo": "lista", "items": items }),
    });
    Value::Array(blocks.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_herramienta_tiene_su_hoja() {
        for key in ["chat", "voces", "personajes", "alertas", "video", "emotes", "sonando", "comunidad", "extensible", "chaos", "kickplays", "puntos", "clipper", "comandos", "temas"] {
            assert!(view(key).as_array().is_some_and(|blocks| blocks.len() >= 4), "{key}");
        }
        assert_eq!(view("ajustes"), json!([]));
    }
}

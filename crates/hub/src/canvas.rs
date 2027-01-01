//! El lienzo: las herramientas con overlay, más textos e imágenes, en una sola fuente de OBS.
//!
//! La escena se guarda en la sección `canvas` de los ajustes y llega a la página como el evento `canvas`.
//! Viene del editor web, así que todo pasa por [`normalize`]: lo que no se entiende se descarta.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const SECTION: &str = "canvas";
/// El evento de Socket.IO que lleva la escena a la página.
pub const EVENT: &str = "canvas";
/// El evento que le dice a la página en qué puerto quedó cada herramienta, para montar sus overlays.
pub const TOOLS_EVENT: &str = "canvas_tools";
pub const VERSION: i64 = 1;
pub const WIDTH: i64 = 1920;
pub const HEIGHT: i64 = 1080;

/// (tipo, cuántos como máximo). Las herramientas van una sola vez, como en OBS. `goals` y `leaderboard`
/// son páginas aparte de Votaciones y metas.
pub const KINDS: [(&str, usize); 15] = [
    ("chat", 1),
    ("alerts", 1),
    ("videoshare", 1),
    ("emotes", 1),
    ("nowplaying", 1),
    ("community", 1),
    ("goals", 1),
    ("leaderboard", 1),
    ("subathon", 1),
    ("aichar", 1),
    ("chaos", 1),
    ("kickplays", 1),
    ("casino", 1),
    ("text", 20),
    ("image", 20),
];

pub const ALIGNS: &[&str] = &["left", "center", "right"];
pub const FITS: &[&str] = &["contain", "cover"];
pub const TEXT_CHARS: usize = 300;
pub const IMAGE_TYPES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
pub const IMAGE_BYTES: u64 = 10 * 1024 * 1024;

/// Una escena vacía.
pub fn empty() -> Value {
    json!({ "version": VERSION, "items": [] })
}

/// La escena para empezar: chat abajo a la izquierda y alertas arriba al centro.
pub fn starter() -> Value {
    json!({ "version": VERSION, "items": [
        { "id": "chat", "kind": "chat", "x": 40, "y": 480, "w": 560, "h": 560 },
        { "id": "alerts", "kind": "alerts", "x": 560, "y": 40, "w": 800, "h": 360 },
    ] })
}

/// Dónde se guardan las imágenes de la escena (datos de la app).
pub fn image_dir(store: &Path) -> PathBuf {
    store.join("canvas")
}

/// Un nombre de imagen propio: letras, números y guiones, con una extensión de imagen.
pub fn is_image_name(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else { return false };
    (1..=64).contains(&stem.len())
        && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && IMAGE_TYPES.contains(&ext)
}

fn int(value: &Value, min: i64, max: i64, default: i64) -> i64 {
    value.as_i64().or_else(|| value.as_f64().filter(|n| n.is_finite()).map(|n| n.round() as i64)).map_or(default, |n| n.clamp(min, max))
}

fn choice(value: &Value, options: &[&'static str]) -> &'static str {
    value.as_str().and_then(|v| options.iter().find(|o| **o == v)).copied().unwrap_or(options[0])
}

fn keys(options: &[(&'static str, &str)]) -> Vec<&'static str> {
    options.iter().map(|(key, _)| *key).collect()
}

fn color(value: &Value) -> String {
    let ok = value.as_str().filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()));
    ok.map_or_else(|| "#ffffff".into(), str::to_ascii_lowercase)
}

fn props(kind: &str, value: &Value) -> Option<Value> {
    Some(match kind {
        "text" => {
            let text: String = value["text"].as_str().unwrap_or("Texto").chars().filter(|c| !c.is_control() || *c == '\n').take(TEXT_CHARS).collect();
            json!({
                "text": text,
                "font": choice(&value["font"], &keys(crate::overlay_theme::FONTS)),
                "size": int(&value["size"], 8, 300, 48),
                "color": color(&value["color"]),
                "outline": choice(&value["outline"], &keys(crate::chat_look::OUTLINES)),
                "align": choice(&value["align"], ALIGNS),
            })
        }
        // Una imagen sin archivo propio no sirve: se descarta
        "image" => {
            let file = value["file"].as_str().filter(|name| is_image_name(name))?;
            json!({ "file": file, "opacity": int(&value["opacity"], 0, 100, 100), "fit": choice(&value["fit"], FITS) })
        }
        _ => json!({}),
    })
}

fn item(value: &Value) -> Option<(String, &'static str, Value)> {
    let kind = KINDS.iter().map(|(kind, _)| *kind).find(|kind| value["kind"].as_str() == Some(*kind))?;
    let id = value["id"].as_str().filter(|id| (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))?;
    let w = int(&value["w"], 20, WIDTH, 400);
    let h = int(&value["h"], 20, HEIGHT, 300);
    // Se puede salir en parte de la escena, pero no entero
    let x = int(&value["x"], 1 - w, WIDTH - 1, 0);
    let y = int(&value["y"], 1 - h, HEIGHT - 1, 0);
    let out = json!({
        "id": id, "kind": kind, "x": x, "y": y, "w": w, "h": h,
        "hidden": value["hidden"].as_bool().unwrap_or(false),
        "locked": value["locked"].as_bool().unwrap_or(false),
        "props": props(kind, &value["props"])?,
    });
    Some((id.to_string(), kind, out))
}

/// Solo lo que la página entiende, dentro de sus límites. El orden de la lista es el de las capas.
pub fn normalize(value: &Value) -> Value {
    let mut ids: Vec<String> = Vec::new();
    let mut counts: Map<String, Value> = Map::new();
    let mut items = Vec::new();
    for raw in value["items"].as_array().into_iter().flatten() {
        let Some((id, kind, clean)) = item(raw) else { continue };
        let count = counts.get(kind).and_then(Value::as_u64).unwrap_or(0) as usize;
        let max = KINDS.iter().find(|(k, _)| *k == kind).map_or(0, |(_, max)| *max);
        if count >= max || ids.contains(&id) {
            continue;
        }
        counts.insert(kind.into(), json!(count + 1));
        ids.push(id);
        items.push(clean);
    }
    json!({ "version": VERSION, "items": items })
}

/// Copia una imagen elegida a la carpeta del lienzo con un nombre propio y lo devuelve.
pub fn import_image(store: &Path, source: &Path) -> Result<String, String> {
    let ext = source.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).filter(|e| IMAGE_TYPES.contains(&e.as_str()));
    let ext = ext.ok_or("La imagen tiene que ser PNG, JPG, GIF o WebP.")?;
    let size = std::fs::metadata(source).map_err(|e| format!("No se pudo leer la imagen: {e}"))?.len();
    if size > IMAGE_BYTES {
        return Err("La imagen pesa más de 10 MB.".into());
    }
    let dir = image_dir(store);
    std::fs::create_dir_all(&dir).map_err(|e| format!("No se pudo crear la carpeta del lienzo: {e}"))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let name = format!("img-{stamp:x}.{ext}");
    std::fs::copy(source, dir.join(&name)).map_err(|e| format!("No se pudo copiar la imagen: {e}"))?;
    Ok(name)
}

/// Aparta en `_archive/lienzo` las imágenes que la escena ya no usa: si los ajustes se dañaron o se restauró una copia
/// sin lienzo, la escena llega vacía y borrarlas sería perderlas. Corre al arrancar, no al guardar: mientras el editor está abierto,
/// deshacer puede volver a traer una imagen borrada. Solo toca archivos con nombre propio del lienzo.
pub fn prune_images(store: &Path, scene: &Value) -> usize {
    let used: Vec<&str> = scene["items"].as_array().into_iter().flatten().filter_map(|item| item["props"]["file"].as_str()).collect();
    let Ok(entries) = std::fs::read_dir(image_dir(store)) else { return 0 };
    let archive = store.join("_archive").join("lienzo");
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_file = entry.file_type().is_ok_and(|t| t.is_file());
        if is_file && is_image_name(&name) && !used.contains(&name.as_str()) {
            let moved = std::fs::create_dir_all(&archive).and_then(|()| std::fs::rename(entry.path(), archive.join(&name)));
            removed += usize::from(moved.is_ok());
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_escena_rota_queda_vacia() {
        assert_eq!(normalize(&json!(null)), empty());
        assert_eq!(normalize(&json!({ "items": "x" })), empty());
        assert_eq!(normalize(&json!({ "version": 99, "items": [{ "kind": "nada", "id": "a" }] })), empty());
    }

    #[test]
    fn la_escena_de_inicio_es_valida() {
        assert_eq!(normalize(&starter())["items"].as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn posiciones_y_tamanos_dentro_de_la_escena() {
        let scene = normalize(&json!({ "items": [{ "id": "a", "kind": "chat", "x": -5000, "y": 99999, "w": 5, "h": 1e9 }] }));
        let item = &scene["items"][0];
        assert_eq!(item["w"], 20);
        assert_eq!(item["h"], HEIGHT);
        assert_eq!(item["x"], -19);
        assert_eq!(item["y"], HEIGHT - 1);
        assert_eq!(item["hidden"], false);
    }

    #[test]
    fn un_solo_chat_y_ids_unicos() {
        let scene = normalize(&json!({ "items": [
            { "id": "a", "kind": "chat" }, { "id": "b", "kind": "chat" },
            { "id": "a", "kind": "text" }, { "id": "c d", "kind": "text" }, { "kind": "text" },
            { "id": "e", "kind": "alerts" },
        ] }));
        let ids: Vec<&str> = scene["items"].as_array().into_iter().flatten().filter_map(|i| i["id"].as_str()).collect();
        assert_eq!(ids, ["a", "e"]);
    }

    #[test]
    fn cada_herramienta_entra_una_sola_vez() {
        let tools: Vec<&str> = KINDS.iter().map(|(kind, _)| *kind).filter(|k| !["text", "image"].contains(k)).collect();
        let twice: Vec<Value> = tools.iter().chain(&tools).enumerate().map(|(i, kind)| json!({ "id": format!("e{i}"), "kind": kind })).collect();
        let scene = normalize(&json!({ "items": twice }));
        let kinds: Vec<&str> = scene["items"].as_array().into_iter().flatten().filter_map(|i| i["kind"].as_str()).collect();
        assert_eq!(kinds, tools);
    }

    /// Una escena guardada antes de sumar las herramientas abre igual.
    #[test]
    fn una_escena_vieja_no_cambia() {
        let old = json!({ "version": 1, "items": [
            { "id": "chat", "kind": "chat", "x": 40, "y": 480, "w": 560, "h": 560, "hidden": false, "locked": true, "props": {} },
            { "id": "alerts", "kind": "alerts", "x": 560, "y": 40, "w": 800, "h": 360, "hidden": true, "locked": false, "props": {} },
            { "id": "i", "kind": "image", "x": -10, "y": 0, "w": 300, "h": 200, "hidden": false, "locked": false,
              "props": { "file": "img-1.png", "opacity": 80, "fit": "cover" } },
        ] });
        assert_eq!(normalize(&old), old);
    }

    #[test]
    fn hasta_veinte_textos() {
        let items: Vec<Value> = (0..30).map(|i| json!({ "id": format!("t{i}"), "kind": "text" })).collect();
        assert_eq!(normalize(&json!({ "items": items }))["items"].as_array().map(Vec::len), Some(20));
    }

    #[test]
    fn el_texto_se_recorta_y_sus_opciones_se_validan() {
        let long = "a".repeat(500);
        let scene = normalize(&json!({ "items": [{ "id": "t", "kind": "text", "props": {
            "text": format!("{long}\u{0}"), "font": "<b>", "size": 9999, "color": "red", "outline": "thin", "align": "right"
        } }] }));
        let props = &scene["items"][0]["props"];
        assert_eq!(props["text"].as_str().map(str::len), Some(TEXT_CHARS));
        assert_eq!(props["font"], "default");
        assert_eq!(props["size"], 300);
        assert_eq!(props["color"], "#ffffff");
        assert_eq!(props["outline"], "thin");
        assert_eq!(props["align"], "right");
    }

    #[test]
    fn una_imagen_solo_con_un_nombre_propio() {
        for bad in ["../hub_settings.json", "C:\\x.png", "a/b.png", "x.svg", ".png", "x.png/"] {
            let scene = normalize(&json!({ "items": [{ "id": "i", "kind": "image", "props": { "file": bad } }] }));
            assert_eq!(scene, empty(), "{bad}");
        }
        let scene = normalize(&json!({ "items": [{ "id": "i", "kind": "image", "props": { "file": "img-1a.png", "opacity": 140 } }] }));
        assert_eq!(scene["items"][0]["props"], json!({ "file": "img-1a.png", "opacity": 100, "fit": "contain" }));
    }

    #[test]
    fn importar_una_imagen() {
        let dir = std::env::temp_dir().join(format!("hub-canvas-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("Foto Mía.PNG");
        std::fs::write(&source, b"png").unwrap();
        let name = import_image(&dir, &source).unwrap();
        assert!(is_image_name(&name), "{name}");
        assert!(image_dir(&dir).join(&name).exists());
        std::fs::write(dir.join("x.exe"), b"x").unwrap();
        assert!(import_image(&dir, &dir.join("x.exe")).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn al_arrancar_se_apartan_las_imagenes_que_no_se_usan() {
        let dir = std::env::temp_dir().join(format!("hub-canvas-prune-{}", std::process::id()));
        let images = image_dir(&dir);
        std::fs::create_dir_all(&images).unwrap();
        for name in ["img-1.png", "img-2.png", "otro.txt"] {
            std::fs::write(images.join(name), b"x").unwrap();
        }
        let scene = normalize(&json!({ "items": [{ "id": "i", "kind": "image", "props": { "file": "img-1.png" } }] }));
        assert_eq!(prune_images(&dir, &scene), 1);
        assert!(images.join("img-1.png").exists());
        assert!(!images.join("img-2.png").exists());
        assert!(dir.join("_archive/lienzo/img-2.png").exists(), "se aparta, no se borra");
        assert!(images.join("otro.txt").exists(), "lo que no es del lienzo no se toca");
        assert_eq!(prune_images(&dir.join("no-existe"), &scene), 0);
        std::fs::remove_dir_all(&dir).ok();
    }
}

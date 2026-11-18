//! Copia de seguridad de los ajustes, en el mismo formato que `app/backup.py`.
//!
//! Lleva los ajustes (sin claves) y los usuarios de cada plataforma. Al importar una copia hecha por
//! la app en Python solo se restauran esos dos archivos: lo demás (emotes, puntos, sonidos) sigue
//! perteneciendo a esa app, que nunca se modifica.

use crate::store::Store;
use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const APP_ID: &str = "streamer-hub";
const FORMAT_VERSION: i64 = 1;
const MANIFEST: &str = "manifest.json";
const SETTINGS_ENTRY: &str = "hub_settings.json";
const CONFIG_ENTRY: &str = "backend/config.json";
const KNOWN_FILES: [&str; 4] = [SETTINGS_ENTRY, CONFIG_ENTRY, "emotes_cache.json", "points.json"];
const CUSTOM_DIR: &str = "backend/public_alerts/custom";
const CHARS_DIR: &str = "backend/public_aichar/chars";
const MEDIA_EXT: [&str; 11] = ["png", "jpg", "jpeg", "gif", "webp", "mp3", "wav", "ogg", "m4a", "webm", "mp4"];
const LIVE2D_EXT: [&str; 2] = ["json", "moc3"];
/// Las claves nunca van en la copia: el .zip se comparte o se sube a la nube.
const SECRET_KEYS: [&str; 4] = ["obs_password", "aichar.gemini_key", "aichar.openai_key", "kick_relay.session"];
/// Ningún archivo de ajustes real llega a esto: frena un .zip armado para llenar la memoria.
const MAX_JSON_BYTES: u64 = 32 * 1024 * 1024;

const NOT_A_BACKUP: &str = "El archivo no es una copia de seguridad de Streamer Hub.";

/// Lo que se muestra antes de importar.
#[derive(Debug, Clone, PartialEq)]
pub struct BackupInfo {
    pub created: String,
    pub files: Vec<String>,
}

/// Nombre sugerido para guardar la copia.
pub fn default_file_name() -> String {
    format!("streamer-hub-ajustes-{}.zip", chrono::Local::now().format("%Y%m%d"))
}

fn secret_parent<'a>(data: &'a mut Value, key: &'a str) -> Option<(&'a mut Value, &'a str)> {
    match key.split_once('.') {
        Some((section, last)) => data.get_mut(section).filter(|s| s.is_object()).map(|s| (s, last)),
        None => Some((data, key)),
    }
}

fn without_secrets(mut data: Value) -> Value {
    for key in SECRET_KEYS {
        if let Some((parent, last)) = secret_parent(&mut data, key) {
            if let Some(map) = parent.as_object_mut() {
                map.remove(last);
            }
        }
    }
    data
}

/// Las claves que ya había en esta PC se conservan al importar.
fn keep_secrets(mut data: Value, current: &Value) -> Value {
    for key in SECRET_KEYS {
        let value = match key.split_once('.') {
            Some((section, last)) => current.get(section).and_then(|s| s.get(last)),
            None => current.get(key),
        };
        let Some(value) = value.cloned() else { continue };
        match key.split_once('.') {
            Some((section, last)) => {
                if !data[section].is_object() {
                    data[section] = json!({});
                }
                data[section][last] = value;
            }
            None => data[key] = value,
        }
    }
    data
}

/// Solo las rutas conocidas, sin trucos (`..`, rutas absolutas, barras invertidas).
fn allowed(name: &str) -> bool {
    if name.contains('\\') || name.starts_with('/') || name.contains(':') {
        return false;
    }
    let parts: Vec<&str> = name.split('/').collect();
    if parts.iter().any(|p| matches!(*p, "" | "." | "..")) {
        return false;
    }
    if KNOWN_FILES.contains(&name) {
        return true;
    }
    let extension = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_lowercase());
    let media = MEDIA_EXT.contains(&extension.as_str());
    if name.starts_with(&format!("{CHARS_DIR}/")) {
        return parts.len() > CHARS_DIR.split('/').count() + 1 && (media || LIVE2D_EXT.contains(&extension.as_str()));
    }
    name.starts_with(&format!("{CUSTOM_DIR}/")) && parts.len() == CUSTOM_DIR.split('/').count() + 1 && media
}

/// Escribe el .zip en un archivo aparte y recién al final reemplaza. Devuelve cuántos archivos guardó.
pub fn export_backup(store: &Store, dest: &Path) -> Result<usize, String> {
    let fail = |e: &dyn std::fmt::Display| format!("No se pudo guardar la copia: {e}");
    let temp = dest.with_extension("zip.tmp");
    let write = || -> Result<(), String> {
        let mut zip = ZipWriter::new(File::create(&temp).map_err(|e| fail(&e))?);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let entries = [(SETTINGS_ENTRY, without_secrets(store.settings())), (CONFIG_ENTRY, store.config())];
        for (name, value) in &entries {
            let text = serde_json::to_string_pretty(value).map_err(|e| fail(&e))?;
            zip.start_file(*name, options).map_err(|e| fail(&e))?;
            zip.write_all(text.as_bytes()).map_err(|e| fail(&e))?;
        }
        let manifest = json!({
            "app": APP_ID,
            "format": FORMAT_VERSION,
            "created": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            "files": [SETTINGS_ENTRY, CONFIG_ENTRY],
        });
        zip.start_file(MANIFEST, options).map_err(|e| fail(&e))?;
        zip.write_all(manifest.to_string().as_bytes()).map_err(|e| fail(&e))?;
        zip.finish().map_err(|e| fail(&e))?;
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    crate::store::replace_file(&temp, dest).map_err(|e| fail(&e))?;
    Ok(2)
}

fn read_json(zip: &mut ZipArchive<File>, name: &str) -> Result<Value, String> {
    let damaged = || format!("{name} está dañado dentro de la copia.");
    let entry = zip.by_name(name).map_err(|_| damaged())?;
    let mut text = String::new();
    entry.take(MAX_JSON_BYTES + 1).read_to_string(&mut text).map_err(|_| damaged())?;
    if text.len() as u64 > MAX_JSON_BYTES {
        return Err(damaged());
    }
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| damaged())
}

fn open(path: &Path) -> Result<ZipArchive<File>, String> {
    let file = File::open(path).map_err(|_| NOT_A_BACKUP.to_string())?;
    ZipArchive::new(file).map_err(|_| NOT_A_BACKUP.to_string())
}

/// Revisa el .zip sin tocar nada.
pub fn read_backup(path: &Path) -> Result<BackupInfo, String> {
    let mut zip = open(path)?;
    let manifest = read_json(&mut zip, MANIFEST).map_err(|_| NOT_A_BACKUP.to_string())?;
    if manifest["app"] != APP_ID {
        return Err(NOT_A_BACKUP.into());
    }
    if manifest["format"].as_i64().unwrap_or(0) > FORMAT_VERSION {
        return Err("La copia es de una versión más nueva de la app.".into());
    }
    let names: Result<Vec<String>, _> = zip.file_names().map(|name| name.map(|n| n.into_owned())).collect();
    let names = names.map_err(|_| NOT_A_BACKUP.to_string())?;
    let files: Vec<String> = names.into_iter().filter(|n| n != MANIFEST && !n.ends_with('/')).collect();
    let bad: Vec<&str> = files.iter().map(String::as_str).filter(|n| !allowed(n)).take(3).collect();
    if !bad.is_empty() {
        return Err(format!("La copia tiene archivos que no corresponden: {}", bad.join(", ")));
    }
    let mut useful = 0;
    for name in [SETTINGS_ENTRY, CONFIG_ENTRY] {
        if files.iter().any(|f| f == name) {
            if !read_json(&mut zip, name)?.is_object() {
                return Err(format!("{name} está dañado dentro de la copia."));
            }
            useful += 1;
        }
    }
    if useful == 0 {
        return Err("La copia no trae ajustes para restaurar.".into());
    }
    Ok(BackupInfo { created: manifest["created"].as_str().unwrap_or("?").to_string(), files })
}

/// Restaura la copia. Devuelve la carpeta donde quedó lo que había antes.
pub fn import_backup(store: &Store, path: &Path) -> Result<PathBuf, String> {
    let info = read_backup(path)?;
    let mut zip = open(path)?;
    let has = |name: &str| info.files.iter().any(|f| f == name);
    let settings = if has(SETTINGS_ENTRY) {
        Some(keep_secrets(without_secrets(read_json(&mut zip, SETTINGS_ENTRY)?), &store.settings()))
    } else {
        None
    };
    let config = if has(CONFIG_ENTRY) { Some(read_json(&mut zip, CONFIG_ENTRY)?) } else { None };
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let archive = store.dir().join("_archive").join(format!("antes_de_importar_{stamp}"));
    store.restore(settings, config, &archive)?;
    Ok(archive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn folder() -> PathBuf {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("hub_backup_{}_{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn store_in(root: &Path, name: &str) -> Store {
        Store::open_at(root.join(name), &root.join("sin_python")).unwrap()
    }

    fn zip_with(path: &Path, entries: &[(&str, &str)]) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for (name, text) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    const MANIFEST_OK: &str = r#"{"app":"streamer-hub","format":1,"created":"2026-01-02 03:04:05"}"#;

    #[test]
    fn la_copia_no_lleva_claves_y_se_restaura_conservando_las_de_esta_pc() {
        let root = folder();
        let origin = store_in(&root, "origen");
        origin.set_value("obs_password", json!("secreto")).unwrap();
        origin.set_in_section("aichar", "gemini_key", json!("clave")).unwrap();
        origin.set_in_section("tts", "cooldown", json!(9)).unwrap();
        origin.update_config(|c| c["kickUsername"] = json!("ana")).unwrap();
        let path = root.join("copia.zip");
        assert_eq!(export_backup(&origin, &path).unwrap(), 2);

        let mut zip = open(&path).unwrap();
        let saved = read_json(&mut zip, SETTINGS_ENTRY).unwrap();
        assert!(saved.get("obs_password").is_none());
        assert!(saved["aichar"].get("gemini_key").is_none());

        let target = store_in(&root, "destino");
        target.set_value("obs_password", json!("la_mia")).unwrap();
        target.set_in_section("tts", "cooldown", json!(1)).unwrap();
        let archive = import_backup(&target, &path).unwrap();
        assert_eq!(target.settings()["tts"]["cooldown"], 9);
        assert_eq!(target.settings()["obs_password"], "la_mia");
        assert_eq!(target.config()["kickUsername"], "ana");
        let before: Value = serde_json::from_str(&std::fs::read_to_string(archive.join(SETTINGS_ENTRY)).unwrap()).unwrap();
        assert_eq!(before["tts"]["cooldown"], 1);

        // Lo restaurado queda en disco, no solo en memoria
        assert_eq!(store_in(&root, "destino").settings()["tts"]["cooldown"], 9);
    }

    #[test]
    fn rechaza_lo_que_no_es_una_copia() {
        let root = folder();
        let path = root.join("x.zip");
        std::fs::write(&path, "no soy un zip").unwrap();
        assert_eq!(read_backup(&path).unwrap_err(), NOT_A_BACKUP);
        zip_with(&path, &[("manifest.json", r#"{"app":"otra"}"#), (SETTINGS_ENTRY, "{}")]);
        assert_eq!(read_backup(&path).unwrap_err(), NOT_A_BACKUP);
        zip_with(&path, &[("manifest.json", r#"{"app":"streamer-hub","format":99}"#), (SETTINGS_ENTRY, "{}")]);
        assert!(read_backup(&path).unwrap_err().contains("más nueva"));
    }

    #[test]
    fn rechaza_rutas_peligrosas_y_json_danados() {
        let root = folder();
        let path = root.join("x.zip");
        zip_with(&path, &[("manifest.json", MANIFEST_OK), (SETTINGS_ENTRY, "{}"), ("../../malo.exe", "x")]);
        assert!(read_backup(&path).unwrap_err().contains("no corresponden"));
        zip_with(&path, &[("manifest.json", MANIFEST_OK), (SETTINGS_ENTRY, "{ roto")]);
        assert!(read_backup(&path).unwrap_err().contains("dañado"));
        zip_with(&path, &[("manifest.json", MANIFEST_OK), ("points.json", "{}")]);
        assert!(read_backup(&path).unwrap_err().contains("no trae ajustes"));
    }

    #[test]
    fn una_copia_de_la_app_en_python_restaura_solo_los_ajustes() {
        let root = folder();
        let path = root.join("python.zip");
        zip_with(
            &path,
            &[
                ("manifest.json", MANIFEST_OK),
                (SETTINGS_ENTRY, r#"{"dark_mode":true}"#),
                (CONFIG_ENTRY, r#"{"twitchUsername":"beto"}"#),
                ("points.json", "{}"),
                ("backend/public_alerts/custom/sonido.mp3", "audio"),
            ],
        );
        let target = store_in(&root, "destino");
        assert_eq!(read_backup(&path).unwrap().created, "2026-01-02 03:04:05");
        import_backup(&target, &path).unwrap();
        assert_eq!(target.settings()["dark_mode"], true);
        assert_eq!(target.config()["twitchUsername"], "beto");
        assert!(!target.dir().join("points.json").exists());
    }

    #[test]
    fn solo_acepta_las_rutas_del_formato() {
        assert!(allowed("backend/public_aichar/chars/ana/modelo.moc3"));
        assert!(allowed("backend/public_alerts/custom/a.PNG"));
        assert!(!allowed("backend/public_alerts/custom/a.html"));
        assert!(!allowed("backend/public_alerts/custom/sub/a.png"));
        assert!(!allowed("backend/public_aichar/chars/suelto.png"));
        assert!(!allowed("backend\\config.json"));
        assert!(!allowed("C:/config.json"));
    }
}

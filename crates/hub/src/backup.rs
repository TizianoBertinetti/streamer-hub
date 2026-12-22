//! Copia de seguridad: los ajustes (sin claves), los usuarios de cada plataforma y los archivos que se cargaron en
//! cada herramienta (`docs/specs/003-copia-con-archivos.md`).
//!
//! También lee las copias de la app en Python (formato 1): de ellas restaura los ajustes y los sonidos y personajes,
//! que van a las mismas carpetas. Lo demás (emotes, puntos) se ignora y la app en Python nunca se modifica.

use crate::store::Store;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const APP_ID: &str = "streamer-hub";
const FORMAT_VERSION: i64 = 2;
const MANIFEST: &str = "manifest.json";
const SETTINGS_ENTRY: &str = "hub_settings.json";
const CONFIG_ENTRY: &str = "backend/config.json";
/// Vienen en las copias de la app en Python: se aceptan y se ignoran.
const IGNORED_FILES: [&str; 2] = ["emotes_cache.json", "points.json"];
const ALERT_EXT: [&str; 8] = ["wav", "mp3", "ogg", "png", "jpg", "jpeg", "gif", "webp"];
const IMAGE_EXT: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
const LIVE2D_FILE_EXT: [&str; 9] = ["json", "moc3", "png", "jpg", "jpeg", "webp", "wav", "mp3", "ogg"];
/// Las extensiones que aceptaba la app en Python, solo para sus copias.
const MEDIA_EXT: [&str; 11] = ["png", "jpg", "jpeg", "gif", "webp", "mp3", "wav", "ogg", "m4a", "webm", "mp4"];
const LIVE2D_EXT: [&str; 2] = ["json", "moc3"];
/// Subcarpetas dentro de `live2d/` (copias nuevas) y dentro de cada personaje (copias de Python).
const LIVE2D_DEPTH: usize = 6;
const LEGACY_DEPTH: usize = 8;
/// Más hondo que esto no se recorre al exportar.
const WALK_DEPTH: usize = 10;
/// Las claves nunca van en la copia: el .zip se comparte o se sube a la nube.
const SECRET_KEYS: [&str; 4] = ["obs_password", "aichar.gemini_key", "aichar.openai_key", "kick_relay.session"];
/// A dónde se mandan esas claves: al importar valen los de esta PC, así una copia ajena no puede desviarlas.
const DESTINATION_KEYS: [&str; 3] = ["obs_host", "aichar.openai_base", "kick_relay.url"];
/// Ningún archivo de ajustes real llega a esto: frena un .zip armado para llenar la memoria.
const MAX_JSON_BYTES: u64 = 32 * 1024 * 1024;
const MB: u64 = 1024 * 1024;
const TEMP_PREFIX: &str = "_import_tmp_";

const NOT_A_BACKUP: &str = "El archivo no es una copia de seguridad de Streamer Hub.";

#[derive(Debug, Clone, Copy)]
struct Limits {
    file: u64,
    total: u64,
    entries: usize,
}

const LIMITS: Limits = Limits { file: 100 * MB, total: 1024 * MB, entries: 5000 };

/// Las herramientas que guardan archivos propios en los datos de la app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Alerts,
    Characters,
    Badges,
    Canvas,
}

impl Tool {
    const ALL: [Tool; 4] = [Tool::Alerts, Tool::Characters, Tool::Badges, Tool::Canvas];

    /// Su carpeta relativa a los datos de la app, con `/`: la misma que usa cada módulo.
    fn folder(self) -> String {
        let root = Path::new("");
        let dir = match self {
            Tool::Alerts => crate::alerts::custom_dir(root),
            Tool::Characters => crate::aichar::public_dir(root).join("chars"),
            Tool::Badges => crate::chat_style::badge_dir(root),
            Tool::Canvas => crate::canvas::image_dir(root),
        };
        dir.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
    }

    /// Si un archivo (`rest` = lo que sigue a la carpeta) es de los que la herramienta guarda.
    fn accepts(self, rest: &[&str], legacy: bool) -> bool {
        let Some(file) = rest.last() else { return false };
        let ext = file.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
        let ext = ext.as_str();
        match (self, legacy) {
            (Tool::Alerts, false) => rest.len() == 1 && ALERT_EXT.contains(&ext),
            (Tool::Alerts, true) => rest.len() == 1 && MEDIA_EXT.contains(&ext),
            (Tool::Characters, false) => match rest {
                [_, _] => IMAGE_EXT.contains(&ext),
                [_, "live2d", inner @ ..] => (1..=LIVE2D_DEPTH).contains(&inner.len()) && LIVE2D_FILE_EXT.contains(&ext),
                _ => false,
            },
            (Tool::Characters, true) => (2..=LEGACY_DEPTH).contains(&rest.len()) && (MEDIA_EXT.contains(&ext) || LIVE2D_EXT.contains(&ext)),
            (Tool::Badges, false) => rest.len() == 1 && crate::chat_style::BADGE_EXT.contains(&ext),
            (Tool::Canvas, false) => rest.len() == 1 && crate::canvas::is_image_name(file),
            // La app en Python no tenía insignias propias ni lienzo
            (Tool::Badges | Tool::Canvas, true) => false,
        }
    }
}

/// Qué es cada entrada del .zip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    Settings,
    Config,
    Ignored,
    File(Tool),
}

/// Lo que se muestra antes de importar.
#[derive(Debug, Clone, PartialEq)]
pub struct BackupInfo {
    pub created: String,
    pub files: Vec<String>,
    /// Formato de la copia: 1 = app en Python o versiones viejas, 2 = con archivos.
    pub format: i64,
    /// Lo que pesan los archivos sin comprimir.
    pub bytes: u64,
}

impl BackupInfo {
    fn tool_files(&self, tool: Tool) -> impl Iterator<Item = &String> {
        let legacy = self.format < 2;
        self.files.iter().filter(move |f| classify(f, legacy) == Some(Entry::File(tool)))
    }

    /// «ajustes, 12 sonidos e imágenes de alertas, 2 personajes… (85 MB)», para confirmar antes de importar.
    pub fn summary(&self) -> String {
        let mut parts = vec!["ajustes".to_string()];
        let count = |tool| self.tool_files(tool).count();
        let prefix = format!("{}/", Tool::Characters.folder());
        let characters: HashSet<&str> =
            self.tool_files(Tool::Characters).filter_map(|f| f.strip_prefix(&prefix)?.split('/').next()).collect();
        let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
        let alerts = count(Tool::Alerts);
        if alerts > 0 {
            parts.push(plural(alerts, "sonido o imagen de alertas", "sonidos e imágenes de alertas"));
        }
        if !characters.is_empty() {
            parts.push(plural(characters.len(), "personaje", "personajes"));
        }
        let badges = count(Tool::Badges);
        if badges > 0 {
            parts.push(plural(badges, "insignia", "insignias"));
        }
        let canvas = count(Tool::Canvas);
        if canvas > 0 {
            parts.push(plural(canvas, "imagen del lienzo", "imágenes del lienzo"));
        }
        let text = parts.join(", ");
        if self.bytes > 0 {
            format!("{text} ({})", size_text(self.bytes))
        } else {
            text
        }
    }
}

/// Lo que dejó la exportación.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportReport {
    /// Archivos guardados, contando los dos de ajustes.
    pub files: usize,
    /// Archivos de las herramientas que no se guardaron (extensión fuera de lista, enlaces, demasiado grandes).
    pub skipped: Vec<String>,
}

impl ExportReport {
    /// «a.html, b.mp4 y 3 más», o nada si no quedó nada afuera.
    pub fn skipped_text(&self) -> Option<String> {
        if self.skipped.is_empty() {
            return None;
        }
        let names: Vec<&str> = self.skipped.iter().take(3).map(|s| s.rsplit('/').next().unwrap_or(s)).collect();
        let rest = self.skipped.len().saturating_sub(names.len());
        let list = names.join(", ");
        Some(if rest > 0 { format!("{list} y {rest} más") } else { list })
    }
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1024 * MB && bytes.is_multiple_of(1024 * MB) {
        format!("{} GB", bytes / (1024 * MB))
    } else if bytes >= MB {
        format!("{} MB", bytes.div_ceil(MB))
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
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

/// Las claves que ya había en esta PC se conservan al importar, y los destinos nunca salen de la copia.
fn keep_secrets(mut data: Value, current: &Value) -> Value {
    for key in DESTINATION_KEYS {
        if let Some((parent, last)) = secret_parent(&mut data, key) {
            if let Some(map) = parent.as_object_mut() {
                map.remove(last);
            }
        }
    }
    for key in SECRET_KEYS.into_iter().chain(DESTINATION_KEYS) {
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

/// Un tramo de ruta que Windows guarda tal cual: sin `..`, sin caracteres prohibidos, sin nombres de dispositivo.
fn safe_component(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = matches!(stem.get(..3), Some("COM" | "LPT"))
        && stem.get(3..).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit() || matches!(n, "¹" | "²" | "³"));
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered;
    !part.is_empty()
        && part.len() <= 255
        && !part.ends_with(['.', ' '])
        && !part.chars().any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\\'))
        && !device
}

/// Solo las rutas de la lista blanca, sin trucos (`..`, rutas absolutas, barras invertidas, `:`).
fn classify(name: &str, legacy: bool) -> Option<Entry> {
    let parts: Vec<&str> = name.split('/').collect();
    if !parts.iter().all(|p| safe_component(p)) {
        return None;
    }
    match name {
        SETTINGS_ENTRY => return Some(Entry::Settings),
        CONFIG_ENTRY => return Some(Entry::Config),
        n if IGNORED_FILES.contains(&n) => return Some(Entry::Ignored),
        _ => {}
    }
    Tool::ALL.into_iter().find_map(|tool| {
        let folder = tool.folder();
        let rest: Vec<&str> = name.strip_prefix(folder.as_str())?.strip_prefix('/')?.split('/').collect();
        tool.accepts(&rest, legacy).then_some(Entry::File(tool))
    })
}

/// Si algún tramo de `name` dentro de `dir` es un enlace o un junction (podría llevar la escritura afuera).
fn linked(dir: &Path, name: &str) -> bool {
    let mut path = dir.to_path_buf();
    name.split('/').any(|part| {
        path.push(part);
        std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink())
    })
}

/// Recorre una carpeta sin seguir enlaces: devuelve (nombre en el .zip, ruta, tamaño) y anota lo que se saltea.
fn walk(dir: &Path, name: &str, depth: usize, found: &mut Vec<(String, PathBuf, u64)>, skipped: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Some(file_name) = entry.file_name().to_str().map(str::to_string) else {
            skipped.push(format!("{name}/{}", entry.file_name().to_string_lossy()));
            continue;
        };
        let child = format!("{name}/{file_name}");
        let path = entry.path();
        // `is_symlink` también marca los junctions de Windows
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => skipped.push(child),
            Ok(meta) if meta.is_dir() && depth < WALK_DEPTH => walk(&path, &child, depth + 1, found, skipped),
            Ok(meta) if meta.is_file() => found.push((child, path, meta.len())),
            _ => skipped.push(child),
        }
    }
}

/// Los archivos de las herramientas que entran en la copia, y los que quedan afuera.
/// Los archivos que van en la copia (nombre en el .zip y ruta) y los nombres de los que quedan afuera.
type Collected = (Vec<(String, PathBuf)>, Vec<String>);

fn collect_files(dir: &Path, limits: Limits) -> Result<Collected, String> {
    let mut found = Vec::new();
    let mut skipped = Vec::new();
    for tool in Tool::ALL {
        let folder = tool.folder();
        if linked(dir, &folder) {
            skipped.push(folder);
            continue;
        }
        walk(&dir.join(&folder), &folder, 0, &mut found, &mut skipped);
    }
    let mut kept = Vec::new();
    let mut total = 0;
    for (name, path, size) in found {
        if !matches!(classify(&name, false), Some(Entry::File(_))) || size > limits.file {
            skipped.push(name);
            continue;
        }
        total += size;
        kept.push((name, path));
    }
    if total > limits.total {
        return Err(format!("Los archivos de las herramientas pesan más de {}: no entran en la copia.", size_text(limits.total)));
    }
    if kept.len() > limits.entries {
        return Err(format!("Hay más de {} archivos en las herramientas: no entran en la copia.", limits.entries));
    }
    Ok((kept, skipped))
}

/// Escribe el .zip en un archivo aparte y recién al final reemplaza.
pub fn export_backup(store: &Store, dest: &Path) -> Result<ExportReport, String> {
    export_with(store, dest, LIMITS)
}

fn export_with(store: &Store, dest: &Path, limits: Limits) -> Result<ExportReport, String> {
    let fail = |e: &dyn std::fmt::Display| format!("No se pudo guardar la copia: {e}");
    let (files, skipped) = collect_files(store.dir(), limits)?;
    let temp = dest.with_extension("zip.tmp");
    let write = || -> Result<(), String> {
        let mut zip = ZipWriter::new(File::create(&temp).map_err(|e| fail(&e))?);
        let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        // Imágenes y sonidos ya vienen comprimidos
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let entries = [(SETTINGS_ENTRY, without_secrets(store.settings())), (CONFIG_ENTRY, store.config())];
        for (name, value) in &entries {
            let text = serde_json::to_string_pretty(value).map_err(|e| fail(&e))?;
            zip.start_file(*name, packed).map_err(|e| fail(&e))?;
            zip.write_all(text.as_bytes()).map_err(|e| fail(&e))?;
        }
        for (name, path) in &files {
            let text_like = name.ends_with(".json") || name.ends_with(".moc3");
            zip.start_file(name.as_str(), if text_like { packed } else { stored }).map_err(|e| fail(&e))?;
            let mut source = File::open(path).map_err(|e| fail(&e))?.take(limits.file);
            std::io::copy(&mut source, &mut zip).map_err(|e| fail(&e))?;
        }
        let mut names = vec![SETTINGS_ENTRY.to_string(), CONFIG_ENTRY.to_string()];
        names.extend(files.iter().map(|(name, _)| name.clone()));
        let manifest = json!({
            "app": APP_ID,
            "format": FORMAT_VERSION,
            "created": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            "files": names,
        });
        zip.start_file(MANIFEST, packed).map_err(|e| fail(&e))?;
        zip.write_all(manifest.to_string().as_bytes()).map_err(|e| fail(&e))?;
        zip.finish().map_err(|e| fail(&e))?;
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    crate::store::replace_file(&temp, dest).map_err(|e| fail(&e))?;
    Ok(ExportReport { files: files.len() + 2, skipped })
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
    read_with(path, LIMITS)
}

fn read_with(path: &Path, limits: Limits) -> Result<BackupInfo, String> {
    let mut zip = open(path)?;
    let manifest = read_json(&mut zip, MANIFEST).map_err(|_| NOT_A_BACKUP.to_string())?;
    if manifest["app"] != APP_ID {
        return Err(NOT_A_BACKUP.into());
    }
    let format = manifest["format"].as_i64().unwrap_or(0);
    if format > FORMAT_VERSION {
        return Err("La copia es de una versión más nueva de la app.".into());
    }
    let legacy = format < 2;
    let too_many = || format!("La copia tiene más de {} archivos.", limits.entries);
    // Además de los archivos: el manifiesto, los dos de ajustes y los ignorados
    if zip.len() > limits.entries + 3 + IGNORED_FILES.len() {
        return Err(too_many());
    }
    let mut seen = HashSet::new();
    let mut bad = Vec::new();
    let mut files = Vec::new();
    let (mut bytes, mut count) = (0u64, 0usize);
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(|_| NOT_A_BACKUP.to_string())?;
        let name = entry.name().map_err(|_| NOT_A_BACKUP.to_string())?.into_owned();
        // Windows no distingue mayúsculas: dos nombres así serían el mismo archivo
        if !seen.insert(name.to_lowercase()) {
            bad.push(name);
            continue;
        }
        if name == MANIFEST || (entry.is_dir() && !entry.is_symlink()) {
            continue;
        }
        let kind = if entry.is_symlink() || entry.enclosed_name().is_none() { None } else { classify(&name, legacy) };
        match kind {
            None => bad.push(name),
            Some(Entry::File(_)) => {
                if entry.size() > limits.file {
                    return Err(format!("La copia tiene un archivo de más de {}: {name}", size_text(limits.file)));
                }
                bytes += entry.size();
                count += 1;
                files.push(name);
            }
            Some(_) => files.push(name),
        }
    }
    if !bad.is_empty() {
        let shown: Vec<&str> = bad.iter().map(String::as_str).take(3).collect();
        return Err(format!("La copia tiene archivos que no corresponden: {}", shown.join(", ")));
    }
    if count > limits.entries {
        return Err(too_many());
    }
    if bytes > limits.total {
        return Err(format!("Los archivos de la copia pesan más de {}.", size_text(limits.total)));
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
    Ok(BackupInfo { created: manifest["created"].as_str().unwrap_or("?").to_string(), files, format, bytes })
}

/// Extrae los archivos a una carpeta temporal, contando lo que se lee de verdad (el encabezado puede mentir).
fn extract(zip: &mut ZipArchive<File>, files: &[&str], temp: &Path, limits: Limits) -> Result<(), String> {
    let damaged = |name: &str| format!("{name} está dañado dentro de la copia.");
    let fail = |e: std::io::Error| format!("No se pudo leer la copia: {e}");
    let mut total = 0u64;
    for name in files {
        let entry = zip.by_name(name).map_err(|_| damaged(name))?;
        if entry.is_symlink() {
            return Err(format!("La copia tiene archivos que no corresponden: {name}"));
        }
        let target = temp.join(name);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(fail)?;
        }
        let mut out = File::create(&target).map_err(fail)?;
        let copied = std::io::copy(&mut entry.take(limits.file + 1), &mut out).map_err(|_| damaged(name))?;
        total += copied;
        if copied > limits.file {
            return Err(format!("La copia tiene un archivo de más de {}: {name}", size_text(limits.file)));
        }
        if total > limits.total {
            return Err(format!("Los archivos de la copia pesan más de {}.", size_text(limits.total)));
        }
    }
    Ok(())
}

/// Un archivo ya movido a su lugar, para poder deshacerlo.
struct Moved {
    name: String,
    existed: bool,
}

fn rollback(dir: &Path, archive: &Path, moved: &[Moved]) {
    for item in moved.iter().rev() {
        let dest = dir.join(&item.name);
        if item.existed {
            let _ = std::fs::copy(archive.join(&item.name), &dest);
        } else {
            let _ = std::fs::remove_file(&dest);
        }
    }
}

/// Guarda en `archive` lo que se va a reemplazar y mueve cada archivo a su lugar. Si algo falla, deshace lo movido.
fn move_into(dir: &Path, temp: &Path, archive: &Path, files: &[&str]) -> Result<Vec<Moved>, String> {
    let fail = |e: std::io::Error| format!("No se pudieron restaurar los archivos: {e}");
    for name in files {
        let dest = dir.join(name);
        if dest.is_file() {
            let saved = archive.join(name);
            if let Some(parent) = saved.parent() {
                std::fs::create_dir_all(parent).map_err(fail)?;
            }
            std::fs::copy(&dest, saved).map_err(fail)?;
        }
    }
    let mut moved = Vec::new();
    for name in files {
        let dest = dir.join(name);
        let existed = dest.is_file();
        let step = dest.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| crate::store::replace_file(&temp.join(name), &dest));
        if let Err(e) = step {
            rollback(dir, archive, &moved);
            return Err(fail(e));
        }
        moved.push(Moved { name: name.to_string(), existed });
    }
    Ok(moved)
}

/// Borra las carpetas temporales que haya dejado una importación cortada.
fn clean_temps(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink());
        if is_dir && entry.file_name().to_string_lossy().starts_with(TEMP_PREFIX) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Restaura la copia. Devuelve la carpeta donde quedó lo que había antes.
pub fn import_backup(store: &Store, path: &Path) -> Result<PathBuf, String> {
    import_with(store, path, LIMITS)
}

fn import_with(store: &Store, path: &Path, limits: Limits) -> Result<PathBuf, String> {
    let info = read_with(path, limits)?;
    let legacy = info.format < 2;
    let mut zip = open(path)?;
    let has = |name: &str| info.files.iter().any(|f| f == name);
    let settings = if has(SETTINGS_ENTRY) {
        Some(keep_secrets(without_secrets(read_json(&mut zip, SETTINGS_ENTRY)?), &store.settings()))
    } else {
        None
    };
    let config = if has(CONFIG_ENTRY) { Some(read_json(&mut zip, CONFIG_ENTRY)?) } else { None };
    let files: Vec<&str> =
        info.files.iter().map(String::as_str).filter(|f| matches!(classify(f, legacy), Some(Entry::File(_)))).collect();
    let dir = store.dir();
    if let Some(name) = files.iter().find(|f| linked(dir, f)) {
        return Err(format!("No se puede restaurar {name}: su carpeta es un enlace a otro lugar."));
    }
    clean_temps(dir);
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let temp = dir.join(format!("{TEMP_PREFIX}{stamp}"));
    let archive = dir.join("_archive").join(format!("antes_de_importar_{stamp}"));
    // Primero los archivos y al final los ajustes: así nunca apuntan a algo que todavía no está
    let moved = extract(&mut zip, &files, &temp, limits).and_then(|()| move_into(dir, &temp, &archive, &files));
    let result = moved.and_then(|moved| {
        store.restore(settings, config, &archive).inspect_err(|_| rollback(dir, &archive, &moved))
    });
    let _ = std::fs::remove_dir_all(&temp);
    result.map(|()| archive)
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
            zip.start_file(*name, SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    fn put(dir: &Path, name: &str, text: &str) {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap()
    }

    /// Cambia un campo de 4 bytes de la entrada `name` en el directorio central del .zip.
    fn patch_central(path: &Path, name: &str, field: usize, value: u32) {
        let mut bytes = std::fs::read(path).unwrap();
        let at = (0..bytes.len() - 46).find(|&i| bytes[i..i + 4] == *b"PK\x01\x02" && bytes[i + 46..].starts_with(name.as_bytes())).unwrap();
        bytes[at + field..at + field + 4].copy_from_slice(&value.to_le_bytes());
        std::fs::write(path, bytes).unwrap();
    }

    /// Un junction de Windows (no pide permisos de administrador).
    fn junction(link: &Path, target: &Path) -> bool {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .is_ok_and(|o| o.status.success())
    }

    const MANIFEST_OK: &str = r#"{"app":"streamer-hub","format":1,"created":"2026-01-02 03:04:05"}"#;
    const MANIFEST_V2: &str = r#"{"app":"streamer-hub","format":2,"created":"2026-01-02 03:04:05"}"#;
    const TINY: Limits = Limits { file: 10, total: 25, entries: 3 };

    const TOOL_FILES: [&str; 6] = [
        "backend/public_alerts/custom/sonido_follow_a.mp3",
        "backend/public_aichar/chars/ana/idle_1_a.png",
        "backend/public_aichar/chars/ana/live2d/modelo.model3.json",
        "backend/public_aichar/chars/ana/live2d/tex/t.png",
        "backend/public/custom/badge_vip_a.png",
        "canvas/logo-1.webp",
    ];

    #[test]
    fn la_copia_no_lleva_claves_y_se_restaura_conservando_las_de_esta_pc() {
        let root = folder();
        let origin = store_in(&root, "origen");
        origin.set_value("obs_password", json!("secreto")).unwrap();
        origin.set_in_section("aichar", "gemini_key", json!("clave")).unwrap();
        origin.set_in_section("tts", "cooldown", json!(9)).unwrap();
        origin.update_config(|c| c["kickUsername"] = json!("ana")).unwrap();
        let path = root.join("copia.zip");
        assert_eq!(export_backup(&origin, &path).unwrap().files, 2);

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
    fn importar_no_cambia_a_donde_se_mandan_las_claves() {
        let copy = json!({
            "obs_host": "ajeno",
            "aichar": { "openai_base": "https://ajeno.example", "provider": "openai" },
            "kick_relay": { "url": "https://ajeno.example" },
        });
        let restored = keep_secrets(copy.clone(), &json!({ "kick_relay": { "url": "https://mio.example" } }));
        assert_eq!(restored["kick_relay"]["url"], "https://mio.example");
        assert!(restored["aichar"].get("openai_base").is_none());
        assert!(restored.get("obs_host").is_none());
        assert_eq!(restored["aichar"]["provider"], "openai");

        let restored = keep_secrets(copy, &json!({}));
        assert!(restored["kick_relay"].get("url").is_none());
    }

    #[test]
    fn exporta_e_importa_los_archivos_de_todas_las_herramientas() {
        let root = folder();
        let origin = store_in(&root, "origen");
        for name in TOOL_FILES {
            put(origin.dir(), name, &format!("datos de {name}"));
        }
        let path = root.join("copia.zip");
        let report = export_backup(&origin, &path).unwrap();
        assert_eq!(report.files, 2 + TOOL_FILES.len());
        assert_eq!(report.skipped_text(), None);

        let info = read_backup(&path).unwrap();
        assert_eq!(info.format, 2);
        assert!(info.summary().starts_with("ajustes, 1 sonido o imagen de alertas, 1 personaje, 1 insignia, 1 imagen del lienzo ("));

        let target = store_in(&root, "destino");
        put(target.dir(), TOOL_FILES[0], "el sonido de antes");
        put(target.dir(), "canvas/propia.png", "no viene en la copia");
        let archive = import_backup(&target, &path).unwrap();
        for name in TOOL_FILES {
            assert_eq!(read(target.dir(), name), format!("datos de {name}"));
        }
        // Lo reemplazado queda guardado; lo que no venía en la copia no se toca
        assert_eq!(read(&archive, TOOL_FILES[0]), "el sonido de antes");
        assert_eq!(read(target.dir(), "canvas/propia.png"), "no viene en la copia");
        assert!(!std::fs::read_dir(target.dir()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(TEMP_PREFIX)));
    }

    #[test]
    fn exportar_deja_afuera_lo_que_no_es_de_las_herramientas() {
        let root = folder();
        let origin = store_in(&root, "origen");
        let dir = origin.dir().to_path_buf();
        put(&dir, "canvas/a.png", "ok");
        put(&dir, "canvas/pagina.html", "<script>");
        put(&dir, "canvas/grande.png", "demasiado grande");
        put(&dir, "backend/public_aichar/speech/voz.wav", "audio generado");
        put(&dir, "backend/public_aichar/chars/ana/notas.txt", "x");
        put(&dir, "points.json", "{}");
        put(&dir, "chat_history.json", "[]");
        let outside = root.join("afuera");
        put(&outside, "secreto.png", "x");
        std::fs::create_dir_all(dir.join("backend/public")).unwrap();
        let linked = junction(&dir.join("backend/public/custom"), &outside);

        let path = root.join("copia.zip");
        let report = export_with(&origin, &path, Limits { file: 10, ..LIMITS }).unwrap();
        assert_eq!(report.files, 3);
        let mut skipped = report.skipped.clone();
        skipped.sort();
        let mut expected = vec!["backend/public_aichar/chars/ana/notas.txt", "canvas/grande.png", "canvas/pagina.html"];
        if linked {
            expected.insert(0, "backend/public/custom");
        }
        assert_eq!(skipped, expected);
        let names: Vec<String> = open(&path).unwrap().file_names().map(|n| n.unwrap().into_owned()).collect();
        assert!(names.contains(&"canvas/a.png".to_string()));
        assert!(!names.iter().any(|n| n.contains("points") || n.contains("chat_history") || n.contains("speech") || n.contains("secreto")));
        assert_eq!(
            ExportReport { files: 0, skipped: vec!["a/x.html".into(), "b.mp4".into(), "c".into(), "d".into()] }.skipped_text().unwrap(),
            "x.html, b.mp4, c y 1 más"
        );

        assert!(export_with(&origin, &path, Limits { total: 1, ..LIMITS }).unwrap_err().contains("pesan más de"));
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
        let malas = [
            "../../malo.exe",
            "canvas/../hub_settings.json",
            "/canvas/a.png",
            "C:/canvas/a.png",
            "canvas\\a.png",
            "canvas/a.png:flujo",
            "canvas/CON.png",
            "backend/public/custom/nul.png",
            "backend/public_aichar/chars/ana./a.png",
            "backend/public_aichar/chars/ana /a.png",
            "canvas/a.html",
            "canvas/a.svg",
            "backend/public_aichar/chars/ana/live2d/1/2/3/4/5/6/7.json",
            "backend/public_aichar/chars/ana/x/a.png",
            "_archive/a.png",
        ];
        for mala in malas {
            zip_with(&path, &[("manifest.json", MANIFEST_V2), (SETTINGS_ENTRY, "{}"), (mala, "x")]);
            assert!(read_backup(&path).unwrap_err().contains("no corresponden"), "{mala}");
        }
        // Repetidos al ignorar mayúsculas
        zip_with(&path, &[("manifest.json", MANIFEST_V2), (SETTINGS_ENTRY, "{}"), ("canvas/a.png", "x"), ("canvas/A.png", "y")]);
        assert!(read_backup(&path).unwrap_err().contains("no corresponden"));
        // Un enlace dentro del .zip
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        for (name, text) in [("manifest.json", MANIFEST_V2), (SETTINGS_ENTRY, "{}")] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.add_symlink("canvas/a.png", "C:/Windows/win.ini", SimpleFileOptions::default()).unwrap();
        zip.finish().unwrap();
        assert!(read_backup(&path).unwrap_err().contains("no corresponden"));

        zip_with(&path, &[("manifest.json", MANIFEST_OK), (SETTINGS_ENTRY, "{ roto")]);
        assert!(read_backup(&path).unwrap_err().contains("dañado"));
        zip_with(&path, &[("manifest.json", MANIFEST_OK), ("points.json", "{}")]);
        assert!(read_backup(&path).unwrap_err().contains("no trae ajustes"));
    }

    #[test]
    fn respeta_los_limites_de_tamano_y_cantidad() {
        let root = folder();
        let target = store_in(&root, "destino");
        let path = root.join("x.zip");
        zip_with(&path, &[("manifest.json", MANIFEST_V2), (SETTINGS_ENTRY, "{}"), ("canvas/a.png", "12345678901")]);
        assert!(read_with(&path, TINY).unwrap_err().contains("archivo de más de"));
        zip_with(&path, &[("manifest.json", MANIFEST_V2), (SETTINGS_ENTRY, "{}"), ("canvas/a.png", "1234567890"), ("canvas/b.png", "1234567890"), ("canvas/c.png", "123456")]);
        assert!(read_with(&path, TINY).unwrap_err().contains("pesan más de"));
        let many: Vec<(String, &str)> = (0..4).map(|i| (format!("canvas/{i}.png"), "x")).collect();
        let mut entries = vec![("manifest.json", MANIFEST_V2), (SETTINGS_ENTRY, "{}")];
        entries.extend(many.iter().map(|(n, t)| (n.as_str(), *t)));
        zip_with(&path, &entries);
        assert!(read_with(&path, TINY).unwrap_err().contains("más de 3 archivos"));

        // El encabezado dice 1 byte pero trae 40: se corta al extraer y no se toca nada
        zip_with(&path, &[("manifest.json", MANIFEST_V2), (SETTINGS_ENTRY, r#"{"dark_mode":true}"#), ("canvas/a.png", &"x".repeat(40))]);
        patch_central(&path, "canvas/a.png", 24, 1);
        assert!(import_with(&target, &path, TINY).is_err());
        assert!(!target.dir().join("canvas/a.png").exists());
        assert_ne!(target.settings()["dark_mode"], true);
    }

    #[test]
    fn si_algo_falla_al_restaurar_queda_todo_como_estaba() {
        let root = folder();
        let target = store_in(&root, "destino");
        let dir = target.dir().to_path_buf();
        let path = root.join("x.zip");

        // El último archivo está dañado (CRC que no coincide): falla al extraer
        put(&dir, "canvas/a.png", "viejo");
        zip_with(&path, &[("manifest.json", MANIFEST_V2), (SETTINGS_ENTRY, r#"{"dark_mode":true}"#), ("canvas/a.png", "nuevo"), ("canvas/b.png", "roto")]);
        patch_central(&path, "canvas/b.png", 16, 0xDEAD_BEEF);
        assert!(import_backup(&target, &path).unwrap_err().contains("dañado"));
        assert_eq!(read(&dir, "canvas/a.png"), "viejo");
        assert!(!dir.join("canvas/b.png").exists());
        assert_ne!(target.settings()["dark_mode"], true);
        assert!(!std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(TEMP_PREFIX)));

        // Falla al mover el segundo (en su lugar hay una carpeta): el primero vuelve a como estaba
        std::fs::create_dir_all(dir.join("canvas/b.png/adentro")).unwrap();
        zip_with(&path, &[("manifest.json", MANIFEST_V2), (SETTINGS_ENTRY, r#"{"dark_mode":true}"#), ("canvas/a.png", "nuevo"), ("canvas/c.png", "nuevo"), ("canvas/b.png", "nuevo")]);
        assert!(import_backup(&target, &path).is_err());
        assert_eq!(read(&dir, "canvas/a.png"), "viejo");
        assert!(!dir.join("canvas/c.png").exists());
        assert_ne!(target.settings()["dark_mode"], true);
    }

    #[test]
    fn no_escribe_a_traves_de_un_enlace() {
        let root = folder();
        let target = store_in(&root, "destino");
        let outside = root.join("afuera");
        std::fs::create_dir_all(&outside).unwrap();
        if !junction(&target.dir().join("canvas"), &outside) {
            return; // Sin junctions en este sistema
        }
        let path = root.join("x.zip");
        zip_with(&path, &[("manifest.json", MANIFEST_V2), (SETTINGS_ENTRY, r#"{"dark_mode":true}"#), ("canvas/a.png", "x")]);
        assert!(import_backup(&target, &path).unwrap_err().contains("enlace"));
        assert!(!outside.join("a.png").exists());
        assert_ne!(target.settings()["dark_mode"], true);
    }

    #[test]
    fn una_copia_de_la_app_en_python_restaura_ajustes_sonidos_y_personajes() {
        let root = folder();
        let path = root.join("python.zip");
        zip_with(
            &path,
            &[
                ("manifest.json", MANIFEST_OK),
                (SETTINGS_ENTRY, r#"{"dark_mode":true}"#),
                (CONFIG_ENTRY, r#"{"twitchUsername":"beto"}"#),
                ("points.json", "{}"),
                ("emotes_cache.json", "{}"),
                ("backend/public_alerts/custom/sonido.m4a", "audio"),
                ("backend/public_aichar/chars/ana/modelo/a.moc3", "modelo"),
            ],
        );
        let target = store_in(&root, "destino");
        let info = read_backup(&path).unwrap();
        assert_eq!(info.created, "2026-01-02 03:04:05");
        assert_eq!(info.format, 1);
        import_backup(&target, &path).unwrap();
        assert_eq!(target.settings()["dark_mode"], true);
        assert_eq!(target.config()["twitchUsername"], "beto");
        assert_eq!(read(target.dir(), "backend/public_alerts/custom/sonido.m4a"), "audio");
        assert_eq!(read(target.dir(), "backend/public_aichar/chars/ana/modelo/a.moc3"), "modelo");
        assert!(!target.dir().join("points.json").exists());
        assert!(!target.dir().join("emotes_cache.json").exists());

        // Las insignias y el lienzo no existían en la app en Python
        zip_with(&path, &[("manifest.json", MANIFEST_OK), (SETTINGS_ENTRY, "{}"), ("canvas/a.png", "x")]);
        assert!(read_backup(&path).unwrap_err().contains("no corresponden"));
    }

    #[test]
    fn solo_acepta_las_rutas_del_formato() {
        let file = |tool| Some(Entry::File(tool));
        assert_eq!(classify("backend/public_aichar/chars/ana/modelo.moc3", true), file(Tool::Characters));
        assert_eq!(classify("backend/public_aichar/chars/ana/live2d/modelo.moc3", false), file(Tool::Characters));
        assert_eq!(classify("backend/public_aichar/chars/ana/modelo.moc3", false), None);
        assert_eq!(classify("backend/public_alerts/custom/a.PNG", false), file(Tool::Alerts));
        assert_eq!(classify("backend/public_alerts/custom/a.mp4", true), file(Tool::Alerts));
        assert_eq!(classify("backend/public_alerts/custom/a.mp4", false), None);
        assert_eq!(classify("backend/public_alerts/custom/a.html", true), None);
        assert_eq!(classify("backend/public_alerts/custom/sub/a.png", false), None);
        assert_eq!(classify("backend/public_aichar/chars/suelto.png", false), None);
        assert_eq!(classify("canvas/Mal nombre.png", false), None);
        assert_eq!(classify("canvas/COM1.png", false), None);
        assert_eq!(classify("canvas/com1x.png", false), file(Tool::Canvas));
        assert_eq!(classify("backend\\config.json", false), None);
        assert_eq!(classify("C:/config.json", false), None);
        assert_eq!(classify("points.json", false), Some(Entry::Ignored));
        assert_eq!(classify("chat_history.json", false), None);
    }
}

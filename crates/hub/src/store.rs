//! Los ajustes propios de la versión en Rust, en `%APPDATA%\Streamer Hub\rust`.
//!
//! Si la app se corre con `HUB_BACKEND` apuntando al `backend` de la app en Python, la primera vez copia sus ajustes
//! (`hub_settings.json` y `backend/config.json`) y desde ahí usa los propios: la app en Python nunca se toca. La app
//! instalada no la encuentra sola: se pasa con una copia de seguridad (Ajustes → Importar).

use crate::sync::LockExt;
use serde_json::{json, Value};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

const SETTINGS_FILE: &str = "hub_settings.json";
const CONFIG_FILE: &str = "config.json";

/// Un archivo de ajustes y lo que tiene adentro.
///
/// Leer no copia ni espera al disco: se entrega el valor compartido. Los cambios van de a uno, y recién cuando el
/// archivo quedó escrito pasan a ser lo que se lee.
#[derive(Debug)]
struct Document {
    path: PathBuf,
    current: Mutex<Arc<Value>>,
    saving: Mutex<()>,
}

impl Document {
    fn new(path: PathBuf, value: Value) -> Self {
        Document { path, current: Mutex::new(Arc::new(value)), saving: Mutex::new(()) }
    }

    fn get(&self) -> Arc<Value> {
        self.current.locked().clone()
    }

    /// Aplica un cambio y lo guarda. Si no cambió nada no se toca el disco; si no se pudo escribir, queda lo de antes.
    fn update(&self, change: impl FnOnce(&mut Value)) -> Result<(), String> {
        let turn = self.saving.locked();
        let current = self.get();
        let mut next = Value::clone(&current);
        change(&mut next);
        if next == *current {
            return Ok(());
        }
        self.write(&turn, next)
    }

    fn write(&self, _turn: &MutexGuard<'_, ()>, value: Value) -> Result<(), String> {
        write_object(&self.path, &value)?;
        *self.current.locked() = Arc::new(value);
        Ok(())
    }
}

#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
    settings: Document,
    config: Document,
}

fn read_object(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok().filter(Value::is_object)
}

fn backup_path(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

/// La carpeta de los datos de la app: `HUB_DATA_DIR` o, si no, la de siempre en `%APPDATA%`.
pub fn data_dir() -> PathBuf {
    std::env::var_os("HUB_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        base.join("Streamer Hub").join("rust")
    })
}

/// Reemplaza `dest` por `temp`. Windows puede tener la carpeta de datos redirigida a otra ubicación
/// (pasa si la app se abre desde un programa empaquetado): ahí renombrar falla y hay que copiar.
pub fn replace_file(temp: &Path, dest: &Path) -> std::io::Result<()> {
    finish_replace(std::fs::rename(temp, dest), temp, dest)
}

fn finish_replace(moved: std::io::Result<()>, temp: &Path, dest: &Path) -> std::io::Result<()> {
    match moved {
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            std::fs::copy(temp, dest)?;
            let _ = std::fs::remove_file(temp);
            Ok(())
        }
        other => other,
    }
}

/// Escribe en un archivo aparte y recién al final reemplaza: un corte de luz no deja el ajuste a medias.
fn write_object(path: &Path, value: &Value) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("No se pudo guardar {}: {e}", path.display());
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.tmp");
    // Sin `sync_all`, un corte de luz puede dejar renombrado un archivo que todavía estaba vacío
    let mut file = std::fs::File::create(&temp).map_err(fail)?;
    file.write_all(text.as_bytes()).and_then(|()| file.sync_all()).map_err(fail)?;
    drop(file);
    if path.is_file() {
        std::fs::copy(path, backup_path(path)).map_err(fail)?;
    }
    replace_file(&temp, path).map_err(fail)
}

/// El archivo propio; si está dañado, su copia anterior; si no hay ninguno, el de la app en Python.
fn load_or_import(path: &Path, source: &Path) -> Result<Value, String> {
    if let Some(value) = read_object(path) {
        return Ok(value);
    }
    if path.is_file() {
        // Se conserva el dañado para poder revisarlo
        let _ = replace_file(path, &path.with_extension("json.danado"));
    }
    let value = read_object(&backup_path(path)).or_else(|| read_object(source)).unwrap_or_else(|| json!({}));
    write_object(path, &value)?;
    Ok(value)
}

/// El estado guardado de una herramienta; si está dañado, su copia anterior. El segundo valor avisa que estaba dañado
/// (el archivo queda aparte, como `.json.danado`).
pub(crate) fn load_state(path: &Path) -> (Option<Value>, bool) {
    if let Some(value) = read_object(path) {
        return (Some(value), false);
    }
    if !path.is_file() {
        return (None, false);
    }
    let _ = replace_file(path, &path.with_extension("json.danado"));
    let value = read_object(&backup_path(path));
    // Se guarda ya: si se cierra sin cambios, la próxima vez no habría archivo y se empezaría de cero
    if let Some(value) = &value {
        let _ = write_object(path, value);
    }
    (value, true)
}

/// Guarda el estado de una herramienta, dejando el anterior como `.json.bak`.
pub(crate) fn save_state(path: &Path, value: &Value) -> Result<(), String> {
    write_object(path, value)
}

/// El grupo `key` de los ajustes; si no está, se crea vacío.
pub(crate) fn object_at<'a>(value: &'a mut Value, key: &str) -> &'a mut Value {
    if !value[key].is_object() {
        value[key] = json!({});
    }
    &mut value[key]
}

impl Store {
    /// `HUB_DATA_DIR` cambia la carpeta (para pruebas).
    pub fn open(backend_dir: &Path) -> Result<Self, String> {
        Self::open_at(data_dir(), backend_dir)
    }

    pub fn open_at(dir: PathBuf, backend_dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("No se pudo crear {}: {e}", dir.display()))?;
        let (settings_path, config_path) = (dir.join(SETTINGS_FILE), dir.join(CONFIG_FILE));
        let settings = load_or_import(&settings_path, &backend_dir.join("..").join(SETTINGS_FILE))?;
        let config = load_or_import(&config_path, &backend_dir.join(CONFIG_FILE))?;
        Ok(Store { dir, settings: Document::new(settings_path, settings), config: Document::new(config_path, config) })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn settings(&self) -> Arc<Value> {
        self.settings.get()
    }

    pub fn config(&self) -> Arc<Value> {
        self.config.get()
    }

    /// Cambia los ajustes de una sola vez: lo que se lee adentro del cambio no lo puede pisar otro.
    pub fn update_settings(&self, change: impl FnOnce(&mut Value)) -> Result<(), String> {
        self.settings.update(change)
    }

    /// Cambia una clave dentro de una sección de los ajustes (por ej. `tts` → `user_voices`).
    pub fn set_in_section(&self, section: &str, key: &str, value: Value) -> Result<(), String> {
        self.set_many_in_section(section, vec![(key, value)])
    }

    /// Como `set_in_section` con varias claves: el archivo se escribe una sola vez.
    pub fn set_many_in_section(&self, section: &str, values: Vec<(&str, Value)>) -> Result<(), String> {
        self.update_settings(|settings| {
            let group = object_at(settings, section);
            for (key, value) in values {
                group[key] = value;
            }
        })
    }

    /// Cambia una clave suelta de los ajustes (por ej. `dark_mode`).
    pub fn set_value(&self, key: &str, value: Value) -> Result<(), String> {
        self.update_settings(|settings| settings[key] = value)
    }

    /// Reemplaza los ajustes por los de una copia, guardando antes lo que había en `archive`.
    pub fn restore(&self, settings: Option<Value>, config: Option<Value>, archive: &Path) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("No se pudo guardar lo que había antes: {e}");
        std::fs::create_dir_all(archive).map_err(fail)?;
        for name in [SETTINGS_FILE, CONFIG_FILE] {
            let current = self.dir.join(name);
            if current.is_file() {
                std::fs::copy(&current, archive.join(name)).map_err(fail)?;
            }
        }
        let (settings_turn, config_turn) = (self.settings.saving.locked(), self.config.saving.locked());
        let before = self.settings();
        if let Some(value) = settings {
            self.settings.write(&settings_turn, value)?;
        }
        if let Some(value) = config {
            if let Err(e) = self.config.write(&config_turn, value) {
                // Los ajustes ya eran los de la copia: se vuelve atrás para no dejar una mezcla
                let _ = self.settings.write(&settings_turn, Value::clone(&before));
                return Err(e);
            }
        }
        Ok(())
    }

    /// Si no se puede guardar, lo que hay en memoria queda como estaba.
    pub fn update_config(&self, change: impl FnOnce(&mut Value)) -> Result<(), String> {
        self.config.update(change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// Una carpeta como la de la app en Python, y otra vacía para los datos propios.
    fn folders() -> (PathBuf, PathBuf, PathBuf) {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("hub_store_{}_{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let backend = root.join("python").join("backend");
        std::fs::create_dir_all(&backend).unwrap();
        std::fs::write(root.join("python").join(SETTINGS_FILE), r#"{"tts":{"cooldown":5},"deck":{"x":1}}"#).unwrap();
        std::fs::write(backend.join(CONFIG_FILE), "\u{feff}{\"kickUsername\":\"ana\"}").unwrap();
        (root.clone(), backend, root.join("datos"))
    }

    #[test]
    fn importa_una_vez_sin_tocar_la_app_en_python() {
        let (root, backend, data) = folders();
        let original = std::fs::read(root.join("python").join(SETTINGS_FILE)).unwrap();
        let store = Store::open_at(data.clone(), &backend).unwrap();
        assert_eq!(store.config()["kickUsername"], "ana");
        store.set_in_section("tts", "cooldown", json!(9)).unwrap();
        assert_eq!(std::fs::read(root.join("python").join(SETTINGS_FILE)).unwrap(), original);

        // Lo que cambie después la app en Python ya no pisa lo propio
        std::fs::write(root.join("python").join(SETTINGS_FILE), r#"{"tts":{"cooldown":77}}"#).unwrap();
        let again = Store::open_at(data, &backend).unwrap();
        assert_eq!(again.settings()["tts"]["cooldown"], 9);
    }

    #[test]
    fn guardar_una_clave_conserva_todo_lo_demas() {
        let (_, backend, data) = folders();
        let store = Store::open_at(data.clone(), &backend).unwrap();
        store.set_in_section("tts", "user_voices", json!({ "kick:ana": "Helena" })).unwrap();
        store.set_in_section("nuevo", "a", json!(1)).unwrap();
        let saved = Store::open_at(data, &backend).unwrap().settings();
        assert_eq!((saved["tts"]["cooldown"].as_i64(), saved["deck"]["x"].as_i64()), (Some(5), Some(1)));
        assert_eq!((saved["tts"]["user_voices"]["kick:ana"].as_str(), saved["nuevo"]["a"].as_i64()), (Some("Helena"), Some(1)));
    }

    #[test]
    fn un_archivo_danado_vuelve_a_la_copia_anterior() {
        let (_, backend, data) = folders();
        let store = Store::open_at(data.clone(), &backend).unwrap();
        store.update_config(|c| c["kickUsername"] = json!("beto")).unwrap();
        store.update_config(|c| c["kickUsername"] = json!("caro")).unwrap();
        std::fs::write(data.join(CONFIG_FILE), "{ roto").unwrap();
        let store = Store::open_at(data.clone(), &backend).unwrap();
        assert_eq!(store.config()["kickUsername"], "beto");
        assert_eq!(std::fs::read_to_string(data.join("config.json.danado")).unwrap(), "{ roto");
    }

    #[test]
    fn si_no_se_puede_renombrar_copia_y_limpia() {
        let (root, _, _) = folders();
        let (temp, dest) = (root.join("nuevo.tmp"), root.join("nuevo.json"));
        std::fs::write(&temp, "nuevo").unwrap();
        std::fs::write(&dest, "viejo").unwrap();
        let moved = Err(std::io::Error::from(std::io::ErrorKind::CrossesDevices));
        finish_replace(moved, &temp, &dest).unwrap();
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "nuevo");
        assert!(!temp.exists());
    }

    #[test]
    fn otro_error_al_renombrar_no_se_disimula() {
        let (root, _, _) = folders();
        let (temp, dest) = (root.join("nuevo.tmp"), root.join("nuevo.json"));
        std::fs::write(&temp, "nuevo").unwrap();
        let moved = Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert!(finish_replace(moved, &temp, &dest).is_err());
        assert!(temp.exists() && !dest.exists());
    }

    #[test]
    fn sin_app_en_python_arranca_vacio() {
        let (root, _, data) = folders();
        let store = Store::open_at(data, &root.join("no_existe")).unwrap();
        assert_eq!(*store.settings(), json!({}));
    }

    #[test]
    fn guardar_lo_mismo_no_escribe_el_disco() {
        let (_, backend, data) = folders();
        let store = Store::open_at(data.clone(), &backend).unwrap();
        std::fs::remove_file(data.join(SETTINGS_FILE)).unwrap();
        store.set_in_section("tts", "cooldown", json!(5)).unwrap();
        assert!(!data.join(SETTINGS_FILE).exists());
        store.set_in_section("tts", "cooldown", json!(6)).unwrap();
        assert_eq!(read_object(&data.join(SETTINGS_FILE)).unwrap()["tts"]["cooldown"], 6);
    }

    #[test]
    fn si_no_se_puede_guardar_queda_lo_de_antes() {
        let (_, backend, data) = folders();
        let store = Store::open_at(data.clone(), &backend).unwrap();
        // Una carpeta en el lugar del temporal: no se puede crear el archivo
        std::fs::create_dir_all(data.join("hub_settings.json.tmp")).unwrap();
        assert!(store.set_in_section("tts", "cooldown", json!(9)).is_err());
        assert_eq!(store.settings()["tts"]["cooldown"], 5);
    }

    #[test]
    fn varios_hilos_guardando_no_se_pisan() {
        let (_, backend, data) = folders();
        let store = Store::open_at(data.clone(), &backend).unwrap();
        std::thread::scope(|scope| {
            for thread in 0..4 {
                let store = &store;
                scope.spawn(move || (0..5).for_each(|i| store.set_in_section("prueba", &format!("{thread}_{i}"), json!(i)).unwrap()));
            }
        });
        assert_eq!(store.settings()["prueba"].as_object().unwrap().len(), 20);
        assert_eq!(*store.settings(), read_object(&data.join(SETTINGS_FILE)).unwrap());
    }
}

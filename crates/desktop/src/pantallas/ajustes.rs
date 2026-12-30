//! Ajustes de la app: perfil, arranque, copia de seguridad, puertos y versión.

use crate::orders::{Net, NetCommand};
use crate::signal::Signal;
use crate::win;
use hub::backup;
use hub::config::Config;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

static BACKUP_BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
pub struct Ajustes {
    config: Arc<Config>,
    net: Net,
    /// Cómo terminó la última copia de seguridad.
    backup: Signal<Value>,
}

/// Deja un texto en el portapapeles.
pub fn copy(text: &str) -> Result<(), String> {
    arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)).map_err(|e| format!("No se pudo copiar: {e}"))
}

/// Abre una dirección o una carpeta con lo que tenga Windows.
pub fn open(target: impl AsRef<std::ffi::OsStr>) {
    let _ = std::process::Command::new("explorer").arg(target).spawn();
}

impl Ajustes {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        Ajustes { config, net, backup: Signal::new(Value::Null) }
    }

    /// El link del overlay de una herramienta.
    pub fn overlay_url(&self, id: &str) -> String {
        self.config.tools.iter().find(|t| t.id == id).map(|t| format!("http://127.0.0.1:{}{}", t.port, t.tool.obs_path)).unwrap_or_default()
    }

    /// La primera vez, si todavía no hay ningún usuario cargado.
    pub fn should_welcome(&self) -> bool {
        if self.config.store.settings()["welcomed"].as_bool().unwrap_or(false) {
            return false;
        }
        if let Err(e) = self.config.store.set_value("welcomed", true.into()) {
            tracing::warn!("{e}");
        }
        let accounts = self.config.accounts();
        [accounts.kick, accounts.tiktok, accounts.twitch, accounts.youtube].iter().all(String::is_empty)
    }

    pub fn backup_notice(&self, ok: bool, text: String) {
        self.backup.set(json!({ "bien": ok, "texto": text }));
    }

    pub fn save_profile(&self, user: &str) -> Result<(), String> {
        let user = user.trim().trim_start_matches('@').to_string();
        if user.is_empty() {
            return Err("Escribí tu usuario de Kick.".into());
        }
        self.config.store.set_value("kick_profile", user.clone().into())?;
        let _ = self.net.send(NetCommand::FetchProfile(user));
        Ok(())
    }

    fn policy(&self) -> Option<PathBuf> {
        let dir = &self.config.backend_dir;
        [dir.join("POLITICA_DE_DATOS.md"), dir.join("..").join("POLITICA_DE_DATOS.md")].into_iter().find(|p| p.is_file())
    }

    pub fn view(&self) -> Value {
        let saved = self.config.store.settings();
        json!({
            "perfil": self.config.kick_profile(),
            "version": env!("CARGO_PKG_VERSION"),
            "avisar_versiones": hub::update::enabled(&saved),
            "con_windows": win::autostart_enabled(),
            "otra_copia": win::autostart_elsewhere(),
            "minimizada": saved["start_minimized"].as_bool().unwrap_or(false),
            "bandeja": saved["tray"].as_bool().unwrap_or(false),
            "datos": self.config.store.dir(),
            "politica": self.policy().is_some(),
            "copia": self.backup.get(),
            "puertos": self.config.tools.iter().map(|t| json!({
                "id": t.id, "nombre": t.tool.name, "puerto": self.config.saved_port(t), "original": t.tool.default_port, "link": self.overlay_url(&t.id),
            })).collect::<Vec<_>>(),
        })
    }

    pub fn act(&self, name: &str, args: &Value) -> Result<Value, String> {
        let on = args["valor"].as_bool().unwrap_or(false);
        match name {
            "perfil" => self.save_profile(args["usuario"].as_str().unwrap_or(""))?,
            "avisar_versiones" => self.config.store.set_value(hub::update::SETTING, on.into())?,
            "minimizada" => self.config.store.set_value("start_minimized", on.into())?,
            "bandeja" => {
                self.config.store.set_value("tray", on.into())?;
                win::set_tray(on);
            }
            "con_windows" => {
                if !win::set_autostart(on) {
                    return Err("Windows no dejó cambiar el inicio automático.".into());
                }
            }
            "exportar" => self.run_backup(export_backup),
            "importar" => self.run_backup(import_backup),
            "puertos" => return self.save_ports(args),
            "registro" => open(self.config.store.dir().join("logs")),
            "politica" => {
                if let Some(path) = self.policy() {
                    open(std::path::absolute(&path).unwrap_or(path));
                }
            }
            "descargas" => open(hub::update::RELEASES_URL),
            _ => return Err(format!("Acción desconocida: {name}")),
        }
        crate::signal::mark();
        Ok(Value::Null)
    }

    /// Devuelve si algo cambió: los puertos nuevos valen al abrir la app de nuevo.
    fn save_ports(&self, args: &Value) -> Result<Value, String> {
        let list = args["puertos"].as_array().ok_or("Faltan los puertos")?;
        let ports: Result<Vec<(String, u16)>, String> = list
            .iter()
            .map(|p| {
                let port = p["puerto"].as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(|| format!("El puerto de {} no sirve.", p["nombre"].as_str().unwrap_or("una herramienta")))?;
                Ok((p["id"].as_str().unwrap_or("").to_string(), port))
            })
            .collect();
        self.config.save_ports(&ports?).map(Value::from)
    }

    /// Los diálogos van en su propio hilo, para no frenar el de las herramientas.
    fn run_backup(&self, work: fn(&Arc<Config>) -> Option<(bool, String)>) {
        if BACKUP_BUSY.swap(true, Ordering::SeqCst) {
            return;
        }
        let (config, net) = (self.config.clone(), self.net.clone());
        std::thread::spawn(move || {
            let result = work(&config);
            BACKUP_BUSY.store(false, Ordering::SeqCst);
            if let Some((ok, text)) = result {
                let _ = net.send(NetCommand::BackupNotice(ok, text));
            }
        });
    }
}

fn export_backup(config: &Arc<Config>) -> Option<(bool, String)> {
    let path = rfd::FileDialog::new()
        .set_title("Exportar ajustes")
        .set_file_name(backup::default_file_name())
        .add_filter("Copia de Streamer Hub", &["zip"])
        .save_file()?;
    Some(match backup::export_backup(&config.store, &path) {
        Ok(report) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let left = report.skipped_text().map(|list| format!(". Quedaron afuera: {list}")).unwrap_or_default();
            (true, format!("Copia guardada ({} archivos): {name}{left}", report.files))
        }
        Err(e) => (false, format!("{e}")),
    })
}

fn import_backup(config: &Arc<Config>) -> Option<(bool, String)> {
    let path = rfd::FileDialog::new().set_title("Importar ajustes").add_filter("Copia de Streamer Hub", &["zip"]).pick_file()?;
    let info = match backup::read_backup(&path) {
        Ok(info) => info,
        Err(e) => return Some((false, format!("{e}"))),
    };
    let answer = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Importar ajustes")
        .set_description(format!(
            "Se van a reemplazar tus ajustes por los de la copia del {}.

Trae: {}. Los archivos con el mismo nombre se reemplazan; los demás quedan como están.

Lo que tenés ahora queda guardado en la carpeta _archive. La app se va a cerrar para aplicarlos: después abrila de nuevo.",
            info.created,
            info.summary()
        ))
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    if answer != rfd::MessageDialogResult::Yes {
        return None;
    }
    // Primero se cierra, que guarda lo de esta sesión, y recién ahí se reemplaza: al revés, lo viejo pisaría a lo importado
    let config = config.clone();
    let closing = win::close_and(move || {
        let (title, text) = match backup::import_backup(&config.store, &path) {
            Ok(_) => ("Ajustes importados", "Listo. Abrí la app de nuevo para usarlos.".to_string()),
            Err(e) => ("Importar ajustes", format!("No se pudo importar: {e}. Tus ajustes siguen como estaban.")),
        };
        rfd::MessageDialog::new().set_title(title).set_description(text).show();
    });
    (!closing).then(|| (false, "No se pudo cerrar la app para importar. Probá de nuevo.".to_string()))
}

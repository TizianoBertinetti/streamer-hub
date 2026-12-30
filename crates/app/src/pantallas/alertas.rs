//! Alertas: ajustes del overlay, alertas de prueba, personalización por evento y donaciones externas.

use crate::app::App;
use crate::mailbox::Mailbox;
use crate::orders::{Net, NetCommand};
use crate::signal::{push_lines, Signal};
use hub::alert_sources::{SourceEvent, SourceOrder, SOURCES};
use hub::alerts::{clean_alert_setting, clean_alert_type, sample_event, Alert};
use hub::config::Config;
use hub::summary::{local_time, now_secs};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Tipo, nombre, sello y color por defecto.
const TYPES: [(&str, &str, &str, &str); 8] = [
    ("follow", "Follow", "F", "ai"),
    ("sub", "Suscripción", "S", "shu"),
    ("resub", "Resub", "R", "beni"),
    ("gift", "Regalo", "G", "kin"),
    ("bits", "Bits", "B", "tokiwa"),
    ("donation", "Donación (Super Chat)", "D", "murasaki"),
    ("raid", "Raid", "A", "shu"),
    ("other", "Otros / canjes", "i", "sumi"),
];
const COLORS: [(&str, &str); 7] = [
    ("shu", "Bermellón"),
    ("beni", "Carmín"),
    ("ai", "Índigo"),
    ("tokiwa", "Verde pino"),
    ("kin", "Oro"),
    ("murasaki", "Violeta"),
    ("sumi", "Tinta"),
];
const PLATFORMS: [(&str, &str); 4] = [("twitch", "Twitch"), ("tiktok", "TikTok"), ("kick", "Kick"), ("youtube", "YouTube")];
const POSITIONS: [(&str, &str); 3] = [("top", "Arriba"), ("center", "Centro"), ("bottom", "Abajo")];
const STYLES: [(&str, &str); 2] = [("washi", "Papel"), ("urushi", "Laca")];
const ANIMATIONS: [(&str, &str); 3] = [("stamp", "Sellado"), ("fade", "Aparece"), ("slide", "De costado")];
const WITH_MINIMUM: [&str; 3] = ["gift", "bits", "donation"];
const SOUND_EXT: [&str; 3] = ["wav", "mp3", "ogg"];
const IMAGE_EXT: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
const MAX_FILE_MB: u64 = 15;
const MAX_LOG: usize = 300;
const MAX_DONATIONS: usize = 100;
const WHERE: [&str; 2] = [
    "En streamlabs.com: Ajustes, Ajustes de API, API Tokens, «Your Socket API Token».",
    "En streamelements.com: tu cuenta (arriba a la derecha), Canales, Mostrar secretos, «JWT Token».",
];

/// Qué archivo se está eligiendo en el diálogo.
#[derive(Clone, Copy)]
enum Media {
    GeneralSound,
    Sound(&'static str),
    Image(&'static str),
}

#[derive(Clone)]
pub struct Alertas {
    config: Arc<Config>,
    net: Net,
    settings: Signal<Value>,
    sources: Signal<BTreeMap<&'static str, (&'static str, String, bool)>>,
    donations: Signal<Vec<String>>,
    log: Signal<Vec<String>>,
    error: Signal<Option<String>>,
    media_pick: Mailbox<(Media, PathBuf)>,
}

fn find_kind(key: &str) -> Option<&'static str> {
    TYPES.iter().find(|(k, ..)| *k == key).map(|(k, ..)| *k)
}

fn find_platform(key: &str) -> Option<&'static str> {
    PLATFORMS.iter().find(|(k, _)| *k == key).map(|(k, _)| *k)
}

fn find_source(key: &str) -> Option<&'static str> {
    SOURCES.iter().find(|(k, _)| *k == key).map(|(k, _)| *k)
}

fn source_class(state: &str) -> &'static str {
    match state {
        "ok" => "bien",
        "warn" => "aviso",
        "error" => "error",
        _ => "apagado",
    }
}

impl Alertas {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let settings = config.alerts_config();
        Alertas {
            config,
            net,
            settings: Signal::new(settings),
            sources: Signal::new(BTreeMap::new()),
            donations: Signal::new(Vec::new()),
            log: Signal::new(Vec::new()),
            error: Signal::new(None),
            media_pick: Mailbox::default(),
        }
    }

    /// Novedades de Streamlabs y StreamElements.
    pub fn on_source(&self, event: SourceEvent) {
        match event {
            SourceEvent::Status(source, state, text, saved) => self.sources.update(|all| {
                all.insert(source, (state, text, saved));
            }),
            SourceEvent::Donation(item) => {
                let name = SOURCES.iter().find(|(key, _)| *key == item.source).map_or(item.source, |(_, name)| name);
                let extra = if item.message.is_empty() { String::new() } else { format!(" — {}", item.message) };
                let time = local_time(now_secs(), "%H:%M");
                let line = format!("[{time}] {name}: {} donó {}{extra}", item.username, item.amount_text);
                push_lines(&self.donations, [line], MAX_DONATIONS);
            }
        }
    }

    /// Anota una alerta recibida en el registro de actividad.
    pub fn feed_alert(&self, alert: &Alert) {
        let time = local_time(now_secs(), "%H:%M:%S");
        let extra = if alert.message.is_empty() { String::new() } else { format!(" — {}", alert.message) };
        let line = format!("[{time}] {} ({}): {}{extra}", alert.username, alert.platform, alert.title);
        push_lines(&self.log, [line], MAX_LOG);
    }

    /// Un sonido o una imagen elegidos en el diálogo de archivos.
    pub fn sync(&self) {
        let Some((media, path)) = self.media_pick.take() else { return };
        let folder = hub::alerts::custom_dir(self.config.store.dir());
        let (prefix, allowed) = match media {
            Media::GeneralSound => ("sonido".to_string(), &SOUND_EXT[..]),
            Media::Sound(kind) => (format!("sonido_{kind}"), &SOUND_EXT[..]),
            Media::Image(kind) => (format!("imagen_{kind}"), &IMAGE_EXT[..]),
        };
        let result = match hub::chat_style::copy_custom(&path, &folder, &prefix, allowed, MAX_FILE_MB) {
            Ok(file) => match media {
                Media::GeneralSound => self.save("sound_file", json!(file)),
                Media::Sound(kind) => self.saved(self.config.set_alert_type("sounds", kind, json!(file))),
                Media::Image(kind) => self.saved(self.config.set_alert_type("images", kind, json!(file))),
            },
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            self.error.set(Some(e));
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        let _ = self.save("enabled", json!(enabled));
    }

    pub fn enabled(&self) -> bool {
        self.settings.get()["enabled"].as_bool().unwrap_or(true)
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        if self.enabled() {
            ("bien", "Prendido")
        } else {
            ("apagado", "Apagado")
        }
    }

    pub fn view(&self, _app: &App) -> Value {
        let sources_map = self.sources.get();
        let sources: Vec<Value> = SOURCES
            .iter()
            .enumerate()
            .map(|(i, (key, name))| {
                let (state, text, saved) = sources_map.get(key).cloned().unwrap_or(("idle", "Desconectado".to_string(), false));
                json!({
                    "clave": key,
                    "nombre": name,
                    "clase": source_class(state),
                    "texto": text,
                    "guardada": saved,
                    "donde": WHERE.get(i).copied().unwrap_or(""),
                })
            })
            .collect();
        let types: Vec<Value> = TYPES
            .iter()
            .map(|(key, name, seal, color)| {
                json!({
                    "clave": key,
                    "nombre": name,
                    "sello": seal,
                    "color": color,
                    "con_minimo": WITH_MINIMUM.contains(key),
                })
            })
            .collect();
        json!({
            "ajustes": self.settings.get(),
            "tipos": types,
            "colores": COLORS,
            "plataformas": PLATFORMS,
            "posiciones": POSITIONS,
            "estilos": STYLES,
            "animaciones": ANIMATIONS,
            "fuentes": sources,
            "donaciones": self.donations.get(),
            "registro": self.log.get(),
            "error": self.error.get(),
        })
    }

    pub fn act(&self, _app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "ajuste" => self.set_general(args).map(|()| Value::Null),
            "tipo" => self.set_kind(args).map(|()| Value::Null),
            "elegir_archivo" => self.pick_from(args).map(|()| Value::Null),
            "probar" => self.send_test(args).map(|()| Value::Null),
            "fuente_token" => self.set_source_token(args).map(|()| Value::Null),
            "fuente_desconectar" => self.disconnect_source(args).map(|()| Value::Null),
            "fuente_probar" => self.test_source(args).map(|()| Value::Null),
            "limpiar" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn saved(&self, result: Result<(), String>) -> Result<(), String> {
        result?;
        self.settings.set(self.config.alerts_config());
        self.error.set(None);
        let _ = self.net.send(NetCommand::AlertsChanged);
        Ok(())
    }

    fn save(&self, key: &str, value: Value) -> Result<(), String> {
        self.saved(self.config.set_alert(key, value))
    }

    fn set_general(&self, args: &Value) -> Result<(), String> {
        let key = args["clave"].as_str().ok_or("Falta el ajuste.")?;
        if args["grupo"].as_str() == Some("platforms") {
            let platform = find_platform(key).ok_or("Plataforma desconocida.")?;
            let enabled = args["valor"].as_bool().ok_or("El valor no sirve.")?;
            let mut next = self.settings.get()["platforms"].clone();
            if !next.is_object() {
                next = json!({});
            }
            next[platform] = json!(enabled);
            return self.save("platforms", next);
        }
        let cleaned = clean_alert_setting(key, &args["valor"]).ok_or_else(|| format!("El valor de «{key}» no sirve."))?;
        self.save(key, cleaned)
    }

    fn set_kind(&self, args: &Value) -> Result<(), String> {
        let kind = find_kind(args["tipo"].as_str().unwrap_or("")).ok_or("Tipo de alerta desconocido.")?;
        let group = args["grupo"].as_str().ok_or("Falta el campo a cambiar.")?;
        let cleaned = clean_alert_type(group, &args["valor"]).ok_or_else(|| {
            if group == "images" {
                "La imagen tiene que ser un archivo elegido o un link https://.".to_string()
            } else {
                "El valor no sirve.".to_string()
            }
        })?;
        self.saved(self.config.set_alert_type(group, kind, cleaned))
    }

    fn pick_from(&self, args: &Value) -> Result<(), String> {
        let media = match args["cual"].as_str() {
            Some("sonido_general") => Media::GeneralSound,
            Some("sonido") => Media::Sound(find_kind(args["tipo"].as_str().unwrap_or("")).ok_or("Tipo de alerta desconocido.")?),
            Some("imagen") => Media::Image(find_kind(args["tipo"].as_str().unwrap_or("")).ok_or("Tipo de alerta desconocido.")?),
            _ => return Err("No se indicó qué archivo elegir.".to_string()),
        };
        self.pick_media(media);
        Ok(())
    }

    fn pick_media(&self, media: Media) {
        let mail = self.media_pick.clone();
        std::thread::spawn(move || {
            let (title, name, allowed) = match media {
                Media::Image(_) => ("Elegir imagen o GIF", "Imágenes", &IMAGE_EXT[..]),
                _ => ("Elegir sonido", "Sonidos", &SOUND_EXT[..]),
            };
            if let Some(path) = rfd::FileDialog::new().set_title(title).add_filter(name, allowed).pick_file() {
                mail.put((media, path));
            }
        });
    }

    fn send_test(&self, args: &Value) -> Result<(), String> {
        let kind = find_kind(args["tipo"].as_str().unwrap_or("sub")).unwrap_or("sub");
        let platform = find_platform(args["plataforma"].as_str().unwrap_or("twitch")).unwrap_or("twitch");
        let user = args["usuario"].as_str().unwrap_or("ViewerEstrella");
        let amount = args["cantidad"].as_u64().unwrap_or(5).clamp(1, 10_000) as u32;
        let message = args["mensaje"].as_str().unwrap_or("");
        let event = sample_event(kind, platform, user, amount, message);
        let _ = self.net.send(NetCommand::TestAlert(event));
        Ok(())
    }

    fn set_source_token(&self, args: &Value) -> Result<(), String> {
        let key = find_source(args["fuente"].as_str().unwrap_or("")).ok_or("Fuente desconocida.")?;
        let token = args["token"].as_str().unwrap_or("").trim().to_string();
        if token.is_empty() {
            return Err("Pegá el token primero.".to_string());
        }
        let _ = self.net.send(NetCommand::AlertSource(SourceOrder::SetToken(key, token)));
        Ok(())
    }

    fn disconnect_source(&self, args: &Value) -> Result<(), String> {
        let key = find_source(args["fuente"].as_str().unwrap_or("")).ok_or("Fuente desconocida.")?;
        let _ = self.net.send(NetCommand::AlertSource(SourceOrder::SetToken(key, String::new())));
        Ok(())
    }

    fn test_source(&self, args: &Value) -> Result<(), String> {
        let key = find_source(args["fuente"].as_str().unwrap_or("")).ok_or("Fuente desconocida.")?;
        let _ = self.net.send(NetCommand::AlertSource(SourceOrder::Test(key)));
        Ok(())
    }
}

//! Herramientas con fuente para OBS (`backend/tools.json`) y ajustes de plataformas y puertos, que se
//! guardan en `store` (la primera vez salen de la app en Python, que nunca se modifica).

use crate::events::ChatMessage;
use crate::store::{object_at, Store};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub name: String,
    pub default_port: u16,
    pub public_dir: String,
    pub obs_path: String,
}

/// Una herramienta ya resuelta: id, datos y el puerto que le toca.
#[derive(Debug, Clone)]
pub struct ToolPort {
    pub id: String,
    pub tool: Tool,
    pub port: u16,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub store: Arc<Store>,
    pub backend_dir: PathBuf,
    pub tools: Vec<ToolPort>,
    /// Corrimiento de puertos de prueba (`HUB_PORT_OFFSET`): no se guarda.
    pub port_offset: u16,
    /// Los avisos de herramientas que cambiaron de puerto al abrir, para el registro.
    pub moved: Vec<String>,
}

/// El canal de cada plataforma.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Accounts {
    pub kick: String,
    pub tiktok: String,
    pub twitch: String,
    pub youtube: String,
}

const MAX_ACCOUNT_LEN: usize = 100;
const MAX_FILTER_LEN: usize = 2000;
const MAX_HISTORY_MINUTES: f64 = 720.0;

/// Qué mensajes no se dibujan en el chat: los comandos, el TTS y los juegos los siguen leyendo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatFilters {
    pub hide_commands: bool,
    /// Separados por coma.
    pub hidden_users: String,
    /// Separadas por coma.
    pub hidden_words: String,
}

/// Los filtros ya separados, para revisar muchos mensajes seguidos.
pub struct HiddenChat {
    hide_commands: bool,
    users: Vec<String>,
    words: Vec<String>,
}

impl ChatFilters {
    pub fn prepare(&self) -> HiddenChat {
        let list = |text: &str| -> Vec<String> { text.split(',').map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect() };
        HiddenChat {
            hide_commands: self.hide_commands,
            users: list(&self.hidden_users).iter().map(|u| u.trim_start_matches('@').to_string()).collect(),
            words: list(&self.hidden_words),
        }
    }
}

impl HiddenChat {
    /// Igual a `isHidden` del overlay del MultiChat.
    pub fn hides(&self, message: &ChatMessage) -> bool {
        if self.hide_commands && message.kind.as_deref() != Some("reward") && message.message.trim_start().starts_with('!') {
            return true;
        }
        let user = message.username.to_lowercase();
        if self.users.contains(&user) {
            return true;
        }
        let text = message.message.to_lowercase();
        self.words.iter().any(|w| text.contains(w.as_str()))
    }
}

/// Como `sanitizeConfigUpdate` de config_schema.js.
fn clean_account(platform: &str, value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.chars().count() > MAX_ACCOUNT_LEN {
        return Err(format!("{platform}: el nombre es demasiado largo."));
    }
    if value.chars().any(|c| c.is_control() || c == '<' || c == '>') {
        return Err(format!("{platform}: el nombre tiene caracteres no permitidos."));
    }
    Ok(value.to_string())
}

/// Cada puerto en rango y sin repetir. `ports`: (nombre de la herramienta, puerto).
fn check_ports(ports: &[(&str, u16)]) -> Result<(), String> {
    for (i, (name, port)) in ports.iter().enumerate() {
        if *port < 1024 {
            return Err(format!("{name}: el puerto tiene que ser 1024 o mayor."));
        }
        if let Some((other, _)) = ports[i + 1..].iter().find(|(_, p)| p == port) {
            return Err(format!("{name} y {other} no pueden usar el mismo puerto ({port})."));
        }
    }
    Ok(())
}

impl Config {
    /// `backend_dir` es la carpeta `backend/` (tools.json, config.json y las public_*).
    /// `port_offset` corre todos los puertos (para probar al lado de la app en Python).
    pub fn load(backend_dir: &Path, port_offset: u16) -> Result<Self, String> {
        Self::load_in(crate::store::data_dir(), backend_dir, port_offset)
    }

    /// Como `load`, con los datos en esa carpeta.
    pub fn load_in(data_dir: PathBuf, backend_dir: &Path, port_offset: u16) -> Result<Self, String> {
        let tools_text = std::fs::read_to_string(backend_dir.join("tools.json"))
            .map_err(|e| format!("No se pudo leer tools.json: {e}"))?;
        // BTreeMap pierde el orden del archivo; serde_json::Map con preserve_order no hace falta:
        // el orden se toma del puerto por defecto, que es el del índice.
        let tools: BTreeMap<String, Tool> =
            serde_json::from_str(&tools_text).map_err(|e| format!("tools.json no es válido: {e}"))?;
        let store = Arc::new(Store::open_at(data_dir, backend_dir)?);
        let raw = store.config();

        let mut resolved: Vec<ToolPort> = tools
            .into_iter()
            .map(|(id, tool)| {
                let port = tool_port(&raw, &id, tool.default_port).saturating_add(port_offset);
                ToolPort { id, tool, port }
            })
            .collect();
        resolved.sort_by_key(|t| t.tool.default_port);
        let moved = move_clashes(&mut resolved, |id| has_own_port(&raw, id));
        check_unique_ports(&resolved)?;
        Ok(Config { store, backend_dir: backend_dir.to_path_buf(), tools: resolved, port_offset, moved })
    }

    pub fn ports(&self) -> Vec<u16> {
        self.tools.iter().map(|t| t.port).collect()
    }

    /// config.json entero: el overlay del MultiChat lo pide en /api/config.
    pub fn raw(&self) -> Arc<Value> {
        self.store.config()
    }

    pub fn accounts(&self) -> Accounts {
        Accounts {
            kick: self.kick_username(),
            tiktok: self.tiktok_username(),
            twitch: self.twitch_username(),
            youtube: self.youtube_id(),
        }
    }

    /// Guarda los canales y devuelve cómo quedaron.
    pub fn save_accounts(&self, accounts: &Accounts) -> Result<Accounts, String> {
        let clean = Accounts {
            kick: clean_account("Kick", &crate::kick::channel_name(&accounts.kick))?,
            tiktok: clean_account("TikTok", accounts.tiktok.trim().trim_start_matches('@'))?,
            twitch: clean_account("Twitch", &accounts.twitch)?,
            youtube: clean_account("YouTube", &accounts.youtube)?,
        };
        self.store.update_config(|config| {
            config["kickUsername"] = clean.kick.clone().into();
            config["tiktokUsername"] = clean.tiktok.clone().into();
            config["twitchUsername"] = clean.twitch.clone().into();
            config["youtubeId"] = clean.youtube.clone().into();
        })?;
        Ok(clean)
    }

    /// El puerto guardado de una herramienta, sin el corrimiento de prueba.
    pub fn saved_port(&self, tool: &ToolPort) -> u16 {
        tool_port(&self.raw(), &tool.id, tool.tool.default_port)
    }

    /// Guarda los puertos si son válidos y están libres. Devuelve si cambió alguno.
    pub fn save_ports(&self, ports: &[(String, u16)]) -> Result<bool, String> {
        let name_of = |id: &str| self.tools.iter().find(|t| t.id == id).map_or_else(|| id.to_string(), |t| t.tool.name.clone());
        let names: Vec<String> = ports.iter().map(|(id, _)| name_of(id)).collect();
        let named: Vec<(&str, u16)> = names.iter().zip(ports).map(|(name, (_, port))| (name.as_str(), *port)).collect();
        check_ports(&named)?;
        let changed = ports.iter().any(|(id, port)| self.tools.iter().any(|t| t.id == *id && self.saved_port(t) != *port));
        if !changed {
            return Ok(false);
        }
        for (id, port) in ports {
            let effective = port.saturating_add(self.port_offset);
            let ours = self.tools.iter().any(|t| t.port == effective);
            if !ours && std::net::TcpListener::bind(("127.0.0.1", effective)).is_err() {
                return Err(format!("{}: otro programa está usando el puerto {port}. Elegí otro.", name_of(id)));
            }
        }
        self.store.update_config(|config| {
            if !config["ports"].is_object() {
                config["ports"] = serde_json::json!({});
            }
            for (id, port) in ports {
                config["ports"][id.as_str()] = (*port).into();
            }
        })?;
        Ok(true)
    }

    /// El usuario de la barra lateral: el de Ajustes → Perfil de Kick. Es aparte del canal que lee el
    /// Chat (cambiar el canal no cambia el perfil); si nunca se eligió, es el del Chat.
    pub fn kick_profile(&self) -> String {
        self.store.settings()["kick_profile"].as_str().map(str::trim).filter(|p| !p.is_empty()).map_or_else(|| self.kick_username(), str::to_string)
    }

    pub fn kick_username(&self) -> String {
        self.raw().get("kickUsername").and_then(Value::as_str).unwrap_or("").trim().to_string()
    }

    pub fn chat_filters(&self) -> ChatFilters {
        let raw = self.raw();
        let filters = &raw["chatFilters"];
        let text = |key: &str| filters.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        ChatFilters {
            hide_commands: filters.get("hideCommands").and_then(Value::as_bool).unwrap_or(false),
            hidden_users: text("hiddenUsers"),
            hidden_words: text("hiddenWords"),
        }
    }

    /// Como `/api/chat-filters` de server.js. Devuelve cómo quedaron.
    pub fn save_chat_filters(&self, filters: &ChatFilters, minutes: f64) -> Result<(ChatFilters, f64), String> {
        let cut = |text: &str| text.trim().chars().take(MAX_FILTER_LEN).collect::<String>();
        let clean = ChatFilters {
            hide_commands: filters.hide_commands,
            hidden_users: cut(&filters.hidden_users),
            hidden_words: cut(&filters.hidden_words),
        };
        let minutes = minutes.clamp(0.0, MAX_HISTORY_MINUTES);
        self.store.update_config(|config| {
            config["chatFilters"] = serde_json::json!({
                "hideCommands": clean.hide_commands,
                "hiddenUsers": clean.hidden_users,
                "hiddenWords": clean.hidden_words,
            });
            config["chatHistoryMinutes"] = minutes.into();
        })?;
        Ok((clean, minutes))
    }

    /// Cómo se ve el chat en OBS. Si nunca se eligió un tamaño, vale el que estaba en Temas.
    pub fn chat_look(&self) -> Value {
        let theme = self.section(crate::overlay_theme::SECTION, &crate::overlay_theme::default_settings());
        let size = theme["chat_size"].as_i64().filter(|size| *size != 100);
        let defaults = crate::chat_look::default_settings(size);
        crate::chat_look::normalize(&self.section(crate::chat_look::SECTION, &serde_json::json!({})), &defaults)
    }

    /// La escena del lienzo, ya validada.
    pub fn canvas(&self) -> Value {
        crate::canvas::normalize(&self.store.settings()[crate::canvas::SECTION])
    }

    /// Guarda la escena que manda el editor y devuelve la que quedó.
    pub fn save_canvas(&self, scene: &Value) -> Result<Value, String> {
        let clean = crate::canvas::normalize(scene);
        self.store.set_value(crate::canvas::SECTION, clean.clone())?;
        Ok(clean)
    }

    /// Insignias del chat (`chatStyle` de config.json).
    pub fn chat_style(&self) -> crate::chat_style::ChatStyle {
        crate::chat_style::ChatStyle::from_value(&self.raw()["chatStyle"])
    }

    pub fn save_chat_style(&self, style: &crate::chat_style::ChatStyle) -> Result<(), String> {
        self.store.update_config(|config| config["chatStyle"] = style.to_value())
    }

    /// Lo que se escribió en «Resaltar menciones de».
    pub fn mention_keyword(&self) -> String {
        self.raw().get("mentionKeyword").and_then(Value::as_str).unwrap_or("").trim().to_string()
    }

    pub fn save_mention_keyword(&self, keyword: &str) -> Result<String, String> {
        let clean = clean_account("Menciones", keyword)?;
        self.store.update_config(|config| config["mentionKeyword"] = clean.clone().into())?;
        Ok(clean)
    }

    /// Las palabras que resaltan un mensaje en el chat de la app.
    pub fn mention_words(&self) -> Vec<String> {
        let accounts = self.accounts();
        crate::chat_style::mention_words(&self.mention_keyword(), &[&accounts.kick, &accounts.twitch, &accounts.tiktok])
    }

    pub fn chat_history_minutes(&self) -> f64 {
        self.raw().get("chatHistoryMinutes").and_then(Value::as_f64).unwrap_or(30.0)
    }

    pub fn youtube_id(&self) -> String {
        self.raw().get("youtubeId").and_then(Value::as_str).unwrap_or("").trim().to_string()
    }

    pub fn tiktok_username(&self) -> String {
        self.raw().get("tiktokUsername").and_then(Value::as_str).unwrap_or("").trim().trim_start_matches('@').to_string()
    }

    pub fn twitch_username(&self) -> String {
        self.raw().get("twitchUsername").and_then(Value::as_str).unwrap_or("").trim().to_string()
    }

    /// Una sección de los ajustes sobre sus valores de fábrica.
    pub fn section(&self, name: &str, defaults: &Value) -> Value {
        let settings = self.store.settings();
        // «games.casino»: una sección dentro de otra
        with_defaults(defaults, name.split('.').fold(&*settings, |group, key| &group[key]))
    }

    pub fn set_section_value(&self, name: &str, key: &str, value: Value) -> Result<(), String> {
        let Some((parent, child)) = name.split_once('.') else {
            return self.store.set_in_section(name, key, value);
        };
        self.store.update_settings(|settings| object_at(object_at(settings, parent), child)[key] = value)
    }

    /// La primera vez que se edita, los valores de fábrica pasan a estar guardados.
    fn ensure_alerts(&self) -> Result<(), String> {
        if self.store.settings().get("alerts").is_some_and(Value::is_object) {
            return Ok(());
        }
        self.store.set_value("alerts", self.alerts_config())
    }

    /// Guarda un ajuste general del overlay de Alertas.
    pub fn set_alert(&self, key: &str, value: Value) -> Result<(), String> {
        let clean = crate::alerts::clean_alert_setting(key, &value).ok_or_else(|| format!("Ajuste no válido: {key}"))?;
        self.ensure_alerts()?;
        self.store.set_in_section("alerts", key, clean)
    }

    /// Guarda lo de un tipo de evento (`seals`, `colors`, `texts`...).
    pub fn set_alert_type(&self, group: &str, kind: &str, value: Value) -> Result<(), String> {
        let clean = crate::alerts::clean_alert_type(group, &value).ok_or_else(|| format!("Ajuste no válido: {group}"))?;
        self.ensure_alerts()?;
        self.store.update_settings(|settings| object_at(object_at(settings, "alerts"), group)[kind] = clean)
    }

    /// Sección `alerts` de los ajustes, como `getAlertsConfig`.
    pub fn alerts_config(&self) -> Value {
        alerts_from_settings(Some(&self.store.settings()))
    }
}

impl Config {
    /// Sección `tts` de los ajustes sobre los valores de fábrica.
    pub fn tts_settings(&self) -> Value {
        crate::tts::merge_settings(self.store.settings().get("tts"))
    }
}

fn alerts_from_settings(settings: Option<&Value>) -> Value {
    match settings.and_then(|s| s.get("alerts")).filter(|a| a.is_object()) {
        Some(alerts) => {
            let mut alerts = alerts.clone();
            if !alerts["enabled"].is_boolean() {
                alerts["enabled"] = Value::Bool(true);
            }
            alerts
        }
        None => serde_json::json!({
            "enabled": true, "duration": 5, "volume": 80, "sound_enabled": true,
            "sound_file": "alert.wav", "min_gift_amount": 1, "min_bits_amount": 1,
            "types": { "follow": true, "sub": true, "resub": true, "gift": true,
                       "bits": true, "raid": true, "other": true },
            "platforms": { "kick": true, "tiktok": true, "twitch": true, "youtube": true }
        }),
    }
}

/// Puerto elegido por el usuario (`ports.<id>`), el `port` suelto del formato viejo (solo el
/// MultiChat) o el de tools.json.
/// Si la persona eligió el puerto de esa herramienta.
fn has_own_port(raw: &Value, id: &str) -> bool {
    raw["ports"][id].is_u64() || (id == "multichat" && raw["port"].is_u64())
}

/// Una herramienta nueva puede traer de fábrica un puerto que ya elegiste para otra: se corre la nueva y se avisa.
fn move_clashes(tools: &mut [ToolPort], own: impl Fn(&str) -> bool) -> Vec<String> {
    let mut notes = Vec::new();
    for i in 0..tools.len() {
        let port = tools[i].port;
        if own(&tools[i].id) || !tools.iter().any(|t| t.id != tools[i].id && t.port == port) {
            continue;
        }
        let Some(free) = (port.saturating_add(1)..u16::MAX).find(|p| tools.iter().all(|t| t.port != *p)) else { continue };
        tools[i].port = free;
        notes.push(format!("△ {}: el puerto {port} ya lo usa otra herramienta, así que pasó al {free}. Si la tenés en OBS, copiá de nuevo su link.", tools[i].tool.name));
    }
    notes
}

fn tool_port(raw: &Value, id: &str, default: u16) -> u16 {
    let chosen = raw.get("ports").and_then(|p| p.get(id)).and_then(Value::as_u64);
    let legacy = if id == "multichat" { raw.get("port").and_then(Value::as_u64) } else { None };
    chosen
        .or(legacy)
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p > 0)
        .unwrap_or(default)
}

/// Dos herramientas en el mismo puerto no pueden convivir.
fn check_unique_ports(tools: &[ToolPort]) -> Result<(), String> {
    for (i, a) in tools.iter().enumerate() {
        if let Some(b) = tools[i + 1..].iter().find(|b| b.port == a.port) {
            return Err(format!(
                "{} y {} tienen el mismo puerto ({}). Cambialo en Ajustes.",
                a.tool.name, b.tool.name, a.port
            ));
        }
    }
    Ok(())
}

/// Lo guardado sobre lo de fábrica. En un grupo guardado antes de sumar una opción, lo que falta sale de fábrica.
fn with_defaults(defaults: &Value, saved: &Value) -> Value {
    let mut merged = defaults.clone();
    if let (Some(base), Some(saved)) = (merged.as_object_mut(), saved.as_object()) {
        for (key, value) in saved {
            match (base.get_mut(key).and_then(Value::as_object_mut), value.as_object()) {
                (Some(group), Some(own)) => group.extend(own.clone()),
                _ => {
                    base.insert(key.clone(), value.clone());
                }
            }
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn los_filtros_ocultan_lo_mismo_que_el_overlay() {
        use crate::events::Platform;
        let message = |user: &str, text: &str| ChatMessage::plain(Platform::Kick, user.into(), "#fff".into(), text.into(), vec![]);
        let filters = ChatFilters { hide_commands: true, hidden_users: "@NightBot, otro".into(), hidden_words: "spam, compra ya".into() }.prepare();
        assert!(filters.hides(&message("ana", "  !tts hola")));
        assert!(filters.hides(&message("nightbot", "hola")));
        assert!(filters.hides(&message("ana", "Es SPAM total")));
        assert!(!filters.hides(&message("ana", "hola!")));
        let reward = ChatMessage { kind: Some("reward".into()), ..message("ana", "!canje") };
        assert!(!filters.hides(&reward));
        assert!(!ChatFilters::default().prepare().hides(&message("ana", "!tts")));
    }

    #[test]
    fn a_un_grupo_guardado_antes_le_llegan_las_opciones_nuevas() {
        let defaults = json!({ "auto": true, "editor": { "style": "karaoke", "auto": true }, "regions": {}, "list": [1] });
        let saved = json!({ "auto": false, "editor": { "style": "box" }, "regions": { "kick:ana": 1 }, "list": [] });
        assert_eq!(with_defaults(&defaults, &saved), json!({ "auto": false, "editor": { "style": "box", "auto": true }, "regions": { "kick:ana": 1 }, "list": [] }));
        assert_eq!(with_defaults(&defaults, &Value::Null), defaults);
    }

    #[test]
    fn puerto_elegido_viejo_o_por_defecto() {
        let raw = json!({ "ports": { "alerts": 4002 }, "port": 4000 });
        assert_eq!(tool_port(&raw, "alerts", 3002), 4002);
        assert_eq!(tool_port(&raw, "multichat", 3000), 4000);
        assert_eq!(tool_port(&raw, "casino", 3006), 3006);
        assert_eq!(tool_port(&json!({ "ports": { "casino": 0 } }), "casino", 3006), 3006);
    }

    #[test]
    fn ajustes_de_alertas_o_los_de_fabrica() {
        let settings = json!({ "alerts": { "duration": 9 }, "tts": { "x": 1 } });
        let a = alerts_from_settings(Some(&settings));
        assert_eq!(a["duration"], 9);
        assert_eq!(a["enabled"], true);
        assert!(a.get("tts").is_none());
        let a = alerts_from_settings(Some(&json!({ "alerts": { "enabled": false } })));
        assert_eq!(a["enabled"], false);
        let a = alerts_from_settings(None);
        assert_eq!((a["duration"].as_u64(), a["types"]["raid"].as_bool()), (Some(5), Some(true)));
    }

    #[test]
    fn cuentas_limpias_o_rechazadas() {
        assert_eq!(clean_account("Kick", "  uplifto ").unwrap(), "uplifto");
        assert_eq!(clean_account("Kick", "").unwrap(), "");
        assert!(clean_account("Kick", "<script>").unwrap_err().contains("no permitidos"));
        assert!(clean_account("Kick", "a\nb").is_err());
        assert!(clean_account("TikTok", &"x".repeat(101)).unwrap_err().contains("demasiado largo"));
    }

    #[test]
    fn puertos_en_rango_y_sin_repetir() {
        assert!(check_ports(&[("Chat", 3000), ("Alertas", 3002)]).is_ok());
        assert!(check_ports(&[("Chat", 80)]).unwrap_err().contains("1024"));
        assert!(check_ports(&[("Chat", 3000), ("Alertas", 3000)]).unwrap_err().contains("Chat y Alertas"));
    }

    #[test]
    fn rechaza_puertos_repetidos() {
        let tool = |name: &str| Tool {
            name: name.into(),
            default_port: 1,
            public_dir: "p".into(),
            obs_path: "/".into(),
        };
        let tools = vec![
            ToolPort { id: "a".into(), tool: tool("A"), port: 3000 },
            ToolPort { id: "b".into(), tool: tool("B"), port: 3000 },
        ];
        let err = check_unique_ports(&tools).unwrap_err();
        assert!(err.contains("A y B"), "{err}");
    }
}

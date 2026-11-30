//! Cómo se ve el chat de la app: insignias y menciones, igual que `backend/public/script.js`.

use crate::events::ChatMessage;
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Insignias que se pueden cambiar por una imagen propia.
pub const BADGE_ROLES: [(&str, &str); 4] = [("broadcaster", "Streamer"), ("moderator", "Moderador"), ("vip", "VIP"), ("subscriber", "Suscriptor")];
pub const BADGE_EXT: [&str; 5] = ["png", "gif", "webp", "jpg", "jpeg"];
const MAX_BADGE_MB: u64 = 2;

#[derive(Debug, Clone, PartialEq)]
pub struct ChatStyle {
    pub show_levels: bool,
    pub only_chosen: bool,
    /// rol -> `custom/<archivo>`.
    pub custom: BTreeMap<String, String>,
}

impl Default for ChatStyle {
    fn default() -> Self {
        ChatStyle { show_levels: true, only_chosen: true, custom: BTreeMap::new() }
    }
}

fn valid_custom(path: &str) -> bool {
    path.strip_prefix("custom/").is_some_and(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)))
}

impl ChatStyle {
    /// Como `sanitizeChatStyle` de config_schema.js.
    pub fn from_value(value: &Value) -> Self {
        let custom = BADGE_ROLES
            .iter()
            .filter_map(|(role, _)| value["customBadges"][*role].as_str().filter(|p| valid_custom(p)).map(|p| (role.to_string(), p.to_string())))
            .collect();
        ChatStyle { show_levels: value["showLevels"].as_bool() != Some(false), only_chosen: value["onlyChosenBadges"].as_bool() != Some(false), custom }
    }

    pub fn to_value(&self) -> Value {
        serde_json::json!({ "showLevels": self.show_levels, "onlyChosenBadges": self.only_chosen, "customBadges": self.custom })
    }

    /// Las insignias de un mensaje que hay que dibujar, en orden y sin repetir la imagen de un rol.
    pub fn badges(&self, badges: &[Value]) -> Vec<Badge> {
        let mut shown: Vec<&Value> = badges
            .iter()
            .filter(|b| b.is_object())
            .filter(|b| !(self.only_chosen && b["selected"].as_bool() == Some(false)))
            .filter(|b| self.show_levels || !is_level(b))
            .collect();
        shown.sort_by_key(|b| b["sort_order"].as_i64().unwrap_or(0));
        let mut out = Vec::new();
        let mut used: Vec<&str> = Vec::new();
        for badge in shown {
            let role = role_of(badge);
            if let Some(path) = self.custom.get(role) {
                if !used.contains(&role) {
                    out.push(Badge::Custom(path.clone()));
                    used.push(role);
                }
                continue;
            }
            // Streamer, mod y VIP llevan los mismos íconos en todas las plataformas
            if matches!(role, "broadcaster" | "moderator" | "vip") {
                if !used.contains(&role) {
                    out.push(Badge::Icon(role.to_string()));
                    used.push(role);
                }
                continue;
            }
            let text = (role == "subscriber").then_some("SUB");
            match (text, badge["image_url"].as_str()) {
                (Some(text), _) => out.push(Badge::Text(text)),
                (None, Some(url)) if url.starts_with("https://") => out.push(Badge::Image(url.to_string())),
                _ => {}
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Badge {
    Text(&'static str),
    /// Streamer, mod o VIP, de cualquier plataforma: `broadcaster`, `moderator` o `vip`.
    Icon(String),
    /// Una imagen de internet.
    Image(String),
    /// `custom/<archivo>`.
    Custom(String),
}

fn is_level(badge: &Value) -> bool {
    badge["name"] == "level" || !badge["metadata"]["level"].is_null()
}

fn role_of(badge: &Value) -> &'static str {
    if badge["badge_type"] == "subscriber" {
        return "subscriber";
    }
    match badge["type"].as_str().unwrap_or("") {
        "broadcaster" | "broadcaster_twitch" | "owner_youtube" => "broadcaster",
        "moderator" | "moderator_tiktok" | "moderator_twitch" | "moderator_youtube" => "moderator",
        "vip" | "vip_twitch" => "vip",
        "subscriber" | "subscriber_twitch" | "subscriber_youtube" | "subscriber_tiktok" => "subscriber",
        _ => "",
    }
}

/// Las palabras que resaltan un mensaje; si no se cargó ninguna, los nombres de las cuentas.
pub fn mention_words(keyword: &str, accounts: &[&str]) -> Vec<String> {
    let joined = accounts.iter().filter(|a| !a.is_empty()).copied().collect::<Vec<_>>().join(",");
    let raw = if keyword.trim().is_empty() { joined.as_str() } else { keyword };
    let mut words: Vec<String> = Vec::new();
    for word in raw.split(',').map(|w| w.trim().trim_start_matches('@').to_lowercase()).filter(|w| !w.is_empty()) {
        if !words.contains(&word) {
            words.push(word);
        }
    }
    words
}

/// Busca las menciones en los mensajes.
#[derive(Debug, Clone)]
pub struct Mentions(Option<Regex>);

impl Mentions {
    pub fn new(words: &[String]) -> Self {
        if words.is_empty() {
            return Mentions(None);
        }
        let any = words.iter().map(|w| regex::escape(w)).collect::<Vec<_>>().join("|");
        Mentions(Regex::new(&format!(r"(?i)(^|\s)@?({any})([^0-9A-Za-z_]|$)")).ok())
    }

    pub fn hits(&self, message: &ChatMessage) -> bool {
        self.0.as_ref().is_some_and(|r| r.is_match(&message.message))
    }
}

/// Deja un nombre de archivo seguro.
pub fn safe_name(base: &str) -> String {
    let mut out = String::new();
    for c in base.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let clean: String = out.trim_matches('_').chars().take(40).collect();
    if clean.is_empty() {
        "imagen".to_string()
    } else {
        clean
    }
}

/// Copia un archivo elegido a `folder` y devuelve `custom/<archivo>`.
pub fn copy_custom(path: &Path, folder: &Path, prefix: &str, allowed: &[&str], max_mb: u64) -> Result<String, String> {
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !allowed.contains(&extension.as_str()) {
        return Err(format!("Ese formato no sirve: tiene que ser {}.", allowed.join(", ").to_uppercase()));
    }
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > max_mb * 1024 * 1024 {
        return Err(format!("El archivo pesa más de {max_mb} MB."));
    }
    let base = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = format!("{prefix}_{}.{extension}", safe_name(&base));
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    std::fs::copy(path, folder.join(&name)).map_err(|e| e.to_string())?;
    Ok(format!("custom/{name}"))
}

/// La carpeta de las insignias propias, dentro de los datos de la app.
pub fn badge_dir(store: &Path) -> PathBuf {
    store.join("backend").join("public").join("custom")
}

pub fn copy_badge(path: &Path, store: &Path, role: &str) -> Result<String, String> {
    copy_custom(path, &badge_dir(store), &format!("badge_{role}"), &BADGE_EXT, MAX_BADGE_MB)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Platform;
    use serde_json::json;

    fn chat(text: &str) -> ChatMessage {
        ChatMessage::plain(Platform::Kick, "ana".into(), "#fff".into(), text.into(), vec![])
    }

    #[test]
    fn resalta_las_menciones_como_el_overlay() {
        let hits = Mentions::new(&mention_words("", &["Uplifto", "", "otro"]));
        assert!(hits.hits(&chat("hola @UPLIFTO!")) && hits.hits(&chat("uplifto")) && hits.hits(&chat("che otro, mirá")));
        assert!(!hits.hits(&chat("upliftos")) && !hits.hits(&chat("xuplifto")));
        assert!(!Mentions::new(&[]).hits(&chat("uplifto")));
    }

    #[test]
    fn las_palabras_propias_reemplazan_a_las_cuentas() {
        assert_eq!(mention_words(" @Jefe, jefe ,capo", &["uplifto"]), ["jefe", "capo"]);
    }

    #[test]
    fn oculta_las_insignias_que_el_usuario_no_eligio() {
        let badges = [json!({ "type": "vip", "selected": false }), json!({ "type": "moderator", "sort_order": 2 }), json!({ "type": "subscriber_twitch", "sort_order": 1 })];
        let style = ChatStyle::default();
        assert_eq!(style.badges(&badges), [Badge::Text("SUB"), Badge::Icon("moderator".into())]);
        let all = ChatStyle { only_chosen: false, ..ChatStyle::default() };
        assert_eq!(all.badges(&badges).len(), 3);
    }

    #[test]
    fn mod_y_vip_usan_el_mismo_icono_en_todas_las_plataformas() {
        let badges = [json!({ "type": "moderator_twitch" }), json!({ "type": "vip_twitch" }), json!({ "type": "owner_youtube" }), json!({ "type": "moderator_tiktok" })];
        let icons = ["moderator", "vip", "broadcaster"].map(|r| Badge::Icon(r.into()));
        assert_eq!(ChatStyle::default().badges(&badges), icons);
    }

    #[test]
    fn el_nivel_se_puede_ocultar() {
        let badges = [json!({ "name": "level", "image_url": "https://x.test/l.png" }), json!({ "metadata": { "level": 3 }, "image_url": "https://x.test/m.png" })];
        assert_eq!(ChatStyle::default().badges(&badges).len(), 2);
        assert!(ChatStyle { show_levels: false, ..ChatStyle::default() }.badges(&badges).is_empty());
    }

    #[test]
    fn la_imagen_propia_va_una_sola_vez_por_rol() {
        let style = ChatStyle::from_value(&json!({ "customBadges": { "subscriber": "custom/badge_sub.png", "vip": "../malo.png", "otro": "custom/x.png" } }));
        assert_eq!(style.custom.len(), 1);
        let badges = [json!({ "type": "subscriber" }), json!({ "badge_type": "subscriber" })];
        assert_eq!(style.badges(&badges), [Badge::Custom("custom/badge_sub.png".into())]);
    }

    #[test]
    fn por_defecto_se_ven_niveles_y_solo_las_elegidas() {
        let style = ChatStyle::from_value(&json!({}));
        assert!(style.show_levels && style.only_chosen);
        assert_eq!(ChatStyle::from_value(&style.to_value()), style);
    }

    #[test]
    fn copia_solo_formatos_permitidos() {
        let dir = std::env::temp_dir().join(format!("hub_badge_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("Mi insignia!.PNG");
        std::fs::write(&source, b"x").unwrap();
        assert_eq!(copy_badge(&source, &dir, "vip").unwrap(), "custom/badge_vip_Mi_insignia.png");
        assert!(badge_dir(&dir).join("badge_vip_Mi_insignia.png").is_file());
        let bad = dir.join("virus.exe");
        std::fs::write(&bad, b"x").unwrap();
        assert!(copy_badge(&bad, &dir, "vip").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

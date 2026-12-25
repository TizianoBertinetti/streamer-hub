//! Lo que circula por el bus. Los nombres de campo son los mismos que usan los overlays
//! (`backend/public*/`), así que se serializan tal cual hacia Socket.IO.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Kick,
    Tiktok,
    Twitch,
    Youtube,
}

impl Platform {
    pub const ALL: [Platform; 4] = [Platform::Kick, Platform::Tiktok, Platform::Twitch, Platform::Youtube];

    /// El nombre en minúsculas que usan los ajustes y los overlays.
    pub fn key(self) -> &'static str {
        match self {
            Platform::Kick => "kick",
            Platform::Tiktok => "tiktok",
            Platform::Twitch => "twitch",
            Platform::Youtube => "youtube",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Platform::Kick => "Kick",
            Platform::Tiktok => "TikTok",
            Platform::Twitch => "Twitch",
            Platform::Youtube => "YouTube",
        }
    }
}

/// `chat_message`: un mensaje del chat ya normalizado.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub platform: Platform,
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Value>,
    pub color: String,
    pub message: String,
    /// Las insignias se pasan como llegan (Kick manda objetos con `type`, `text`, `count`).
    #[serde(default)]
    pub badges: Vec<Value>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reward_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_input: Option<String>,
    /// Emotes propios de la plataforma: nombre -> url (Twitch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_emotes: Option<std::collections::BTreeMap<String, String>>,
    /// El mensaje al que contesta, si es una respuesta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<Reply>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Reply {
    pub username: String,
    pub message: String,
}

impl Reply {
    /// Sin saber a quién se contesta no hay nada que mostrar.
    pub fn new(username: Option<&str>, message: Option<&str>) -> Option<Reply> {
        let username = username.filter(|u| !u.is_empty())?.to_string();
        Some(Reply { username, message: message.unwrap_or("").to_string() })
    }
}

impl ChatMessage {
    /// Mensaje común, sin canje ni emotes propios.
    pub fn plain(platform: Platform, username: String, color: String, message: String, badges: Vec<Value>) -> Self {
        ChatMessage {
            platform,
            username,
            user_id: None,
            color,
            message,
            badges,
            kind: None,
            reward_title: None,
            user_input: None,
            native_emotes: None,
            reply_to: None,
        }
    }
}

/// Errores por plataforma ("" = sin problema): la app los muestra al lado del estado.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PlatformErrors {
    pub kick: String,
    pub tiktok: String,
    pub twitch: String,
    pub youtube: String,
}

/// `platform_status`: qué plataformas están conectadas.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlatformStatus {
    pub kick: bool,
    pub tiktok: bool,
    pub twitch: bool,
    pub youtube: bool,
    pub errors: PlatformErrors,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kick_user_id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kick_chatroom_id: Option<Value>,
    /// El canal que se lee por la conexión pública (`None`: llega por el relay).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kick_channel: Option<String>,
}

impl PlatformStatus {
    pub fn set(&mut self, platform: Platform, connected: bool, error: impl Into<String>) {
        let mut error: String = error.into();
        error.truncate(error.char_indices().nth(160).map(|(i, _)| i).unwrap_or(error.len()));
        let (flag, slot) = match platform {
            Platform::Kick => (&mut self.kick, &mut self.errors.kick),
            Platform::Tiktok => (&mut self.tiktok, &mut self.errors.tiktok),
            Platform::Twitch => (&mut self.twitch, &mut self.errors.twitch),
            Platform::Youtube => (&mut self.youtube, &mut self.errors.youtube),
        };
        *flag = connected;
        *slot = error;
    }

    pub fn is_connected(&self, platform: Platform) -> bool {
        match platform {
            Platform::Kick => self.kick,
            Platform::Tiktok => self.tiktok,
            Platform::Twitch => self.twitch,
            Platform::Youtube => self.youtube,
        }
    }

    pub fn error(&self, platform: Platform) -> &str {
        match platform {
            Platform::Kick => &self.errors.kick,
            Platform::Tiktok => &self.errors.tiktok,
            Platform::Twitch => &self.errors.twitch,
            Platform::Youtube => &self.errors.youtube,
        }
    }
}

/// Lo que recibe la app de escritorio (en el mismo proceso, sin Socket.IO).
#[derive(Debug, Clone)]
pub enum HubEvent {
    /// Si existe ese canal de Kick (`None`: no se pudo saber).
    KickProbe(String, Option<bool>),
    Chat(ChatMessage),
    /// Alerta ya normalizada y si también se avisa en el chat.
    Alert(crate::alerts::Alert, bool),
    Status(PlatformStatus),
    Log(String),
    /// Respondió 7TV: (número de carga, resultado por fuente).
    Emotes(u64, Vec<crate::emotes::SourceResult>),
    /// Volvió un trabajo de los Personajes IA.
    AiChar(crate::aichar::AiEvent),
    /// Novedades de las fuentes de video del Clipper.
    Clip(crate::clipper::ClipEvent),
    /// Cómo va la bajada de una voz neuronal.
    Neural(crate::tts_external::NeuralEvent),
    /// Novedades de la cuenta de Kick para escribir y moderar.
    KickAccount(crate::kick_account::AccountEvent),
    /// Novedades de Streamlabs y StreamElements.
    AlertSource(crate::alert_sources::SourceEvent),
    /// Llegó una imagen pedida por la ventana (`None`: no se pudo bajar).
    Image(String, Option<std::sync::Arc<Vec<u8>>>),
    /// La foto de perfil del canal de Kick.
    ProfilePic(String),
    /// Novedades del micrófono de los Personajes IA.
    Mic(crate::mic::MicEvent),
    /// Novedades de OBS.
    Obs(crate::obs::ObsEvent),
    /// Se apretó una hotkey global del Control Deck.
    Hotkey(crate::hotkeys::HotkeyEvent),
    /// Novedades de la conexión con el juego del Chaos Mod.
    Chaos(crate::chaos::link::LinkEvent),
    /// Terminó una búsqueda de VideoShare.
    Video(crate::videoshare::JobResult),
    /// Un overlay de OBS avisó algo (por ejemplo, que terminó un video).
    Overlay(&'static str, Value),
    /// Lo que se está reproduciendo en Windows.
    Media(Vec<crate::nowplaying::Session>),
    /// Pasó un cuarto de segundo: para los juegos con animaciones cortas.
    FastTick,
    /// El reproductor del Clipper tiene algo nuevo para dibujar.
    VideoTick,
    /// Pasó un segundo: para los contadores de las herramientas.
    Tick,
    /// Si el servidor local pudo arrancar.
    Server(bool),
    /// Puertos de overlays que no se pudieron abrir (los demás andan).
    PortProblems(Vec<String>),
    /// Hay una versión más nueva publicada.
    NewVersion(String),
    /// Resultado de una copia de seguridad: (salió bien, texto).
    BackupNotice(bool, String),
    /// Cómo está la cola del Texto a voz.
    #[cfg(windows)]
    Tts(crate::tts_service::TtsState),
    /// Una línea del registro del Texto a voz.
    TtsLog(String),
}

/// Color estable por nombre, igual a `stringToColor` de server.js (para quien no eligió color).
pub fn string_to_color(s: &str) -> String {
    if s.is_empty() {
        return "#ffffff".into();
    }
    // JS opera con enteros de 32 bits con signo y unidades UTF-16.
    let mut hash: i32 = 0;
    for unit in s.encode_utf16() {
        hash = (unit as i32).wrapping_add(hash.wrapping_shl(5).wrapping_sub(hash));
    }
    let mut color = String::from("#");
    for i in 0..3 {
        let value = (hash >> (i * 8)) & 0xFF;
        color.push_str(&format!("{value:02x}"));
    }
    color
}

/// El canal solo, aunque se haya pegado «@canal», «#canal» o el enlace entero (`host`: «kick.com»).
pub fn channel_name(text: &str, host: &str) -> String {
    let text = text.trim();
    let start = text.to_ascii_lowercase().find(host).map_or(0, |i| i + host.len());
    let name = text[start..].trim_start_matches(['/', '@', '#']);
    name.split(['/', '?', '#']).next().unwrap_or("").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_canal_se_puede_pegar_como_enlace() {
        for text in ["Mi_Canal", " @Mi_Canal ", "https://kick.com/Mi_Canal", "https://www.KICK.com/Mi_Canal/", "kick.com/Mi_Canal/videos?x=1#y", "kick.com/@Mi_Canal", "#Mi_Canal"] {
            assert_eq!(channel_name(text, "kick.com"), "Mi_Canal", "{text}");
        }
        assert_eq!(channel_name("https://kick.com/", "kick.com"), "");
        assert_eq!(channel_name("ñandú", "kick.com"), "ñandú");
    }

    #[test]
    fn color_igual_al_de_node() {
        // Valores calculados con stringToColor de backend/server.js
        assert_eq!(string_to_color(""), "#ffffff");
        assert_eq!(string_to_color("tizi"), "#645436");
        assert_eq!(string_to_color("ñandú_gamer"), "#35d148");
        assert_eq!(string_to_color("Kaori"), "#b0a94e");
        assert_eq!(string_to_color("a_very_long_username_123456789"), "#c4d990");
    }

    #[test]
    fn chat_message_con_los_nombres_de_los_overlays() {
        let msg = ChatMessage {
            user_id: Some(42.into()),
            kind: Some("reward".into()),
            reward_title: Some("Hidratarse".into()),
            ..ChatMessage::plain(Platform::Kick, "tizi".into(), "#fff".into(), "hola".into(), vec![])
        };
        let v = serde_json::to_value(&msg).unwrap();
        assert_eq!(v["platform"], "kick");
        assert_eq!(v["userId"], 42);
        assert_eq!(v["type"], "reward");
        assert_eq!(v["rewardTitle"], "Hidratarse");
        assert!(v.get("userInput").is_none());
        assert!(v.get("nativeEmotes").is_none());
    }

    #[test]
    fn el_error_se_corta_en_160_caracteres() {
        let mut st = PlatformStatus::default();
        st.set(Platform::Kick, false, "ñ".repeat(300));
        assert_eq!(st.errors.kick.chars().count(), 160);
        assert!(!st.kick);
    }
}

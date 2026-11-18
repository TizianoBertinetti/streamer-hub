//! Eventos de Kick (subs, regalos, raids, follows y KICKs) -> alertas. Port de `kick_events.js`.
//!
//! Kick no documenta su canal de Pusher: los nombres y campos salen de lo que mandan
//! `chatrooms.<id>.v2` y `channel.<id>`. Los eventos que no se reconocen se anotan en el registro
//! (ver [`KickEvents::unknown`]) para poder ajustarlos si Kick los cambia.

use crate::alerts::AlertInput;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Eventos que ya maneja kick.rs o que no son alertas.
const IGNORED: &[&str] = &[
    "App\\Events\\ChatMessageEvent",
    "RewardRedeemedEvent",
    "App\\Events\\MessageDeletedEvent",
    "App\\Events\\UserBannedEvent",
    "App\\Events\\UserUnbannedEvent",
    "App\\Events\\PinnedMessageCreatedEvent",
    "App\\Events\\PinnedMessageDeletedEvent",
    "App\\Events\\PollUpdateEvent",
    "App\\Events\\PollDeleteEvent",
    "App\\Events\\ChatroomUpdatedEvent",
    "App\\Events\\ChatroomClearEvent",
    "App\\Events\\GiftsLeaderboardUpdated",
    "App\\Events\\LuckyUsersWhoGotGiftSubscriptionsEvent",
    "App\\Events\\StreamerIsLive",
    "App\\Events\\StopStreamBroadcast",
    "App\\Events\\LivestreamUpdated",
    "App\\Events\\ChannelSubscriptionEvent",
];

const HANDLED: &[&str] = &[
    "App\\Events\\SubscriptionEvent",
    "App\\Events\\GiftedSubscriptionsEvent",
    "App\\Events\\StreamHostEvent",
    "App\\Events\\FollowersUpdated",
    "KicksGifted",
    "App\\Events\\KicksGifted",
];

/// Los que recibieron un regalo no generan además su propia alerta de sub.
const GIFT_WINDOW: Duration = Duration::from_secs(15);

/// Una alerta y si también va como aviso al chat.
pub type KickAlert = (AlertInput, bool);

/// Traductor con estado propio, para no repetir alertas (una instancia por conexión).
pub struct KickEvents {
    followed: HashSet<String>,
    gifted_to: HashMap<String, Instant>,
}

/// `{username}`, `{slug}` o el texto directo.
fn user_of(v: &Value) -> String {
    match v {
        Value::Object(o) => o
            .get("username")
            .or_else(|| o.get("slug"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

/// El primero de los campos que tenga algo.
fn first<'a>(d: &'a Value, keys: &[&str]) -> &'a Value {
    keys.iter()
        .map(|k| &d[*k])
        .find(|v| !v.is_null() && v.as_str() != Some(""))
        .unwrap_or(&Value::Null)
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

impl Default for KickEvents {
    fn default() -> Self {
        Self::new()
    }
}

impl KickEvents {
    pub fn new() -> Self {
        KickEvents { followed: HashSet::new(), gifted_to: HashMap::new() }
    }

    pub fn to_alerts(&mut self, name: &str, d: &Value) -> Vec<KickAlert> {
        self.translate_at(name, d, Instant::now())
    }

    fn translate_at(&mut self, name: &str, d: &Value, now: Instant) -> Vec<KickAlert> {
        let alert = |kind, username: String, amount: Option<f64>, title: String| AlertInput {
            kind,
            platform: "kick",
            username,
            amount,
            title,
            ..Default::default()
        };
        match name {
            "App\\Events\\SubscriptionEvent" => {
                let username = user_of(first(d, &["username", "user"]));
                if self.gifted_to.get(&username.to_lowercase()).is_some_and(|until| *until > now) {
                    return vec![];
                }
                let months = num(&d["months"]).max(1.0).floor();
                if months > 1.0 {
                    vec![(alert("resub", username, Some(months), format!("¡{months} meses de suscripción!")), true)]
                } else {
                    vec![(alert("sub", username, None, "¡Se suscribió en Kick!".into()), true)]
                }
            }
            "App\\Events\\GiftedSubscriptionsEvent" => {
                let users: Vec<String> =
                    d["gifted_usernames"].as_array().map(|a| a.iter().map(user_of).collect()).unwrap_or_default();
                let n = if users.is_empty() { num(&d["quantity"]).max(1.0).floor() } else { users.len() as f64 };
                let until = now + GIFT_WINDOW;
                for u in &users {
                    self.gifted_to.insert(u.to_lowercase(), until);
                }
                self.gifted_to.retain(|_, t| *t > now);
                let mut gifter = user_of(first(d, &["gifter_username", "username"]));
                if gifter.is_empty() {
                    gifter = "Anónimo".into();
                }
                let title = match (n as u64, users.first()) {
                    (1, Some(to)) if !to.is_empty() => format!("¡Regaló una suscripción a {to}!"),
                    _ => format!("¡Regaló {n} suscripciones a la comunidad!"),
                };
                vec![(alert("gift", gifter, Some(n), title), true)]
            }
            "App\\Events\\StreamHostEvent" => {
                let n = num(&d["number_viewers"]).max(0.0).floor();
                let mut a = alert("raid", user_of(&d["host_username"]), Some(n), format!("¡Raid de {n} espectadores!"));
                a.message = d["optional_message"].as_str().unwrap_or("").to_string();
                vec![(a, true)]
            }
            "App\\Events\\FollowersUpdated" => {
                let username = user_of(&d["username"]);
                if username.is_empty() || d["followed"] == Value::Bool(false) {
                    return vec![];
                }
                // Un follow por persona y conexión (follow/unfollow repetido)
                if !self.followed.insert(username.to_lowercase()) {
                    return vec![];
                }
                vec![(alert("follow", username, None, "¡Comenzó a seguir en Kick!".into()), false)]
            }
            "KicksGifted" | "App\\Events\\KicksGifted" => {
                let gift = &d["gift"];
                let raw = if num(&gift["amount"]) != 0.0 { num(&gift["amount"]) } else { num(&d["amount"]) };
                let amount = raw.max(1.0).floor();
                let title = match gift["name"].as_str().filter(|s| !s.is_empty()) {
                    Some(name) => format!("¡Envió {name}!"),
                    None => format!("¡Envió {amount} KICKs!"),
                };
                let mut a = alert("donation", user_of(first(d, &["sender", "username"])), Some(amount), title);
                a.amount_text = format!("{amount} KICKs");
                a.message = d["message"].as_str().unwrap_or("").to_string();
                vec![(a, true)]
            }
            _ => vec![],
        }
    }

    /// Eventos de Kick que no se reconocen ni se ignoran a propósito (para el registro).
    pub fn unknown(name: &str) -> bool {
        !name.starts_with("pusher") && !IGNORED.contains(&name) && !HANDLED.contains(&name)
    }
}

/// Línea del registro para un evento sin manejar, con el contenido recortado a 200 caracteres.
pub fn format_unknown(name: &str, data: Option<&Value>) -> String {
    let raw = match data {
        None => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    };
    let snippet: String = raw.chars().take(200).collect();
    if snippet.is_empty() {
        format!("[Kick] Evento sin manejar: {name}")
    } else {
        format!("[Kick] Evento sin manejar: {name} {snippet}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(k: &mut KickEvents, name: &str, d: Value) -> KickAlert {
        let mut v = k.to_alerts(name, &d);
        assert_eq!(v.len(), 1, "{name}");
        v.remove(0)
    }

    #[test]
    fn sub_y_resub() {
        let mut k = KickEvents::new();
        let (a, chat) = one(&mut k, "App\\Events\\SubscriptionEvent", json!({ "username": "tizi", "months": 1 }));
        assert_eq!((a.kind, a.title.as_str(), chat), ("sub", "¡Se suscribió en Kick!", true));
        let (a, _) = one(&mut k, "App\\Events\\SubscriptionEvent", json!({ "username": "tizi", "months": "6" }));
        assert_eq!((a.kind, a.amount, a.title.as_str()), ("resub", Some(6.0), "¡6 meses de suscripción!"));
    }

    #[test]
    fn el_regalado_no_genera_su_propia_alerta_de_sub() {
        let mut k = KickEvents::new();
        let now = Instant::now();
        let gift = json!({ "gifter_username": "Pepe", "gifted_usernames": ["Ana", "Luis"] });
        let v = k.translate_at("App\\Events\\GiftedSubscriptionsEvent", &gift, now);
        assert_eq!(v[0].0.title, "¡Regaló 2 suscripciones a la comunidad!");
        assert_eq!(v[0].0.username, "Pepe");
        let sub = json!({ "username": "ana" });
        assert!(k.translate_at("App\\Events\\SubscriptionEvent", &sub, now + Duration::from_secs(5)).is_empty());
        // Pasada la ventana, vuelve a contar
        assert_eq!(k.translate_at("App\\Events\\SubscriptionEvent", &sub, now + Duration::from_secs(16)).len(), 1);
    }

    #[test]
    fn regalo_a_una_persona_y_regalo_anonimo() {
        let mut k = KickEvents::new();
        let (a, _) = one(&mut k, "App\\Events\\GiftedSubscriptionsEvent", json!({ "username": "Pepe", "gifted_usernames": ["Ana"] }));
        assert_eq!(a.title, "¡Regaló una suscripción a Ana!");
        let (a, _) = one(&mut k, "App\\Events\\GiftedSubscriptionsEvent", json!({ "quantity": 5 }));
        assert_eq!((a.username.as_str(), a.amount), ("Anónimo", Some(5.0)));
    }

    #[test]
    fn raid_con_mensaje() {
        let mut k = KickEvents::new();
        let d = json!({ "host_username": { "username": "westcol" }, "number_viewers": 1200, "optional_message": "vamos" });
        let (a, _) = one(&mut k, "App\\Events\\StreamHostEvent", d);
        assert_eq!((a.username.as_str(), a.amount, a.message.as_str()), ("westcol", Some(1200.0), "vamos"));
        assert_eq!(a.title, "¡Raid de 1200 espectadores!");
    }

    #[test]
    fn un_follow_por_persona_y_sin_aviso_en_el_chat() {
        let mut k = KickEvents::new();
        let (a, chat) = one(&mut k, "App\\Events\\FollowersUpdated", json!({ "username": "Ana", "followed": true }));
        assert_eq!((a.kind, chat), ("follow", false));
        assert!(k.to_alerts("App\\Events\\FollowersUpdated", &json!({ "username": "ana" })).is_empty());
        assert!(k.to_alerts("App\\Events\\FollowersUpdated", &json!({ "username": "Otro", "followed": false })).is_empty());
    }

    #[test]
    fn kicks_como_donacion() {
        let mut k = KickEvents::new();
        let d = json!({ "sender": { "username": "Ana" }, "gift": { "amount": 100, "name": "Rayo" }, "message": "hola" });
        let (a, _) = one(&mut k, "KicksGifted", d);
        assert_eq!((a.kind, a.amount_text.as_str(), a.title.as_str()), ("donation", "100 KICKs", "¡Envió Rayo!"));
        let (a, _) = one(&mut k, "App\\Events\\KicksGifted", json!({ "username": "B", "amount": 5 }));
        assert_eq!(a.title, "¡Envió 5 KICKs!");
    }

    #[test]
    fn eventos_desconocidos() {
        assert!(KickEvents::unknown("App\\Events\\StrangeEvent"));
        assert!(!KickEvents::unknown("App\\Events\\ChatMessageEvent"));
        assert!(!KickEvents::unknown("pusher:pong"));
        assert!(!KickEvents::unknown("KicksGifted"));
    }

    #[test]
    fn format_unknown_recorta_a_200() {
        let line = format_unknown("App\\Events\\StrangeEvent", Some(&json!({ "text": "x".repeat(300) })));
        let payload = line.strip_prefix("[Kick] Evento sin manejar: App\\Events\\StrangeEvent ").unwrap();
        assert_eq!(payload.chars().count(), 200);
    }

    #[test]
    fn format_unknown_objetos_textos_y_vacios() {
        assert_eq!(
            format_unknown("App\\Events\\Small", Some(&json!({ "foo": "bar" }))),
            "[Kick] Evento sin manejar: App\\Events\\Small {\"foo\":\"bar\"}"
        );
        assert_eq!(
            format_unknown("App\\Events\\SmallStr", Some(&json!("raw string payload"))),
            "[Kick] Evento sin manejar: App\\Events\\SmallStr raw string payload"
        );
        assert_eq!(format_unknown("App\\Events\\None", Some(&Value::Null)), "[Kick] Evento sin manejar: App\\Events\\None null");
        assert_eq!(format_unknown("App\\Events\\Empty", None), "[Kick] Evento sin manejar: App\\Events\\Empty");
    }
}

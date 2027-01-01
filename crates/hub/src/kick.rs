//! Chat de Kick por Pusher (sin cuenta), como `connectKick` en server.js.
//!
//! 1. `GET kick.com/api/v1/channels/<usuario>` da el id del canal y del chatroom.
//! 2. Se le pide a Kick la clave vigente de Pusher (cambia cada tanto); si falla, la última conocida.
//! 3. WebSocket a Pusher, suscripción a `chatrooms.<id>.v2` (mensajes) y `chatroom_<id>` (canjes).
//!
//! Las alertas (subs, regalos, raids, follows, KICKs) salen de kick_events.rs.
//! Con sesión en el relay oficial, el chat llega por `kick_account::spawn_relay_chat`.

use crate::alerts::AlertInput;
use crate::bus::Bus;
use crate::events::{string_to_color, ChatMessage, Reply, Platform};
use crate::kick_events::{format_unknown, KickEvents};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)";
const FALLBACK_KEY: &str = "34bf7a0ff419a2a775b9";
const FALLBACK_CLUSTER: &str = "us2";

#[derive(Debug)]
enum KickError {
    /// El canal no existe: no tiene sentido reintentar.
    NoChannel,
    Other(String),
}

/// Conecta y reconecta solo (5 s, duplicando hasta 1 min). Abortar el handle corta la conexión.
pub fn spawn(bus: Bus, username: String) -> JoinHandle<()> {
    tokio::spawn(async move {
        let username = channel_name(&username);
        if username.is_empty() {
            return;
        }
        let http = reqwest::Client::builder()
            .user_agent(UA)
            .timeout(Duration::from_secs(15))
            .build()
            .expect("cliente HTTP");
        let mut delay = Duration::from_secs(5);
        loop {
            bus.set_platform(Platform::Kick, false, "");
            match run(&bus, &http, &username, &mut delay).await {
                Err(KickError::NoChannel) => {
                    bus.set_platform(
                        Platform::Kick,
                        false,
                        format!("No existe el canal «{username}». Revisá el usuario."),
                    );
                    bus.log(format!("× [Kick] No existe el canal «{username}»"));
                    return;
                }
                Err(KickError::Other(e)) => {
                    let secs = delay.as_secs();
                    bus.set_platform(Platform::Kick, false, format!("{e}. Reintenta en {secs} s."));
                    bus.log(format!("△ [Kick] {e}. Reintentando en {secs} s"));
                }
                Ok(()) => bus.log("△ [Kick] Se cortó la conexión; reconectando"),
            }
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(60));
        }
    })
}

/// El canal tal como se puede comparar: acepta «@Nombre» o el link, y Kick cambia `_` por `-` en el link.
fn comparable(channel: &str) -> String {
    channel_name(channel).to_lowercase().replace('_', "-")
}

/// El nombre del canal, aunque hayan pegado el link o puesto una arroba.
pub fn channel_name(channel: &str) -> String {
    let channel = channel.split(['?', '#']).next().unwrap_or("").trim().trim_end_matches('/');
    channel.rsplit('/').next().unwrap_or("").trim_start_matches('@').to_string()
}

/// Se está leyendo por la conexión pública un canal que no es de ninguna de las cuentas conectadas.
/// Sin saber el nombre de la cuenta (o sin canal escrito) no se da por ajeno.
pub fn is_foreign(channel: &str, accounts: &[&str]) -> bool {
    let channel = comparable(channel);
    let mut known = accounts.iter().map(|a| comparable(a)).filter(|a| !a.is_empty()).peekable();
    !channel.is_empty() && known.peek().is_some() && known.all(|a| a != channel)
}

struct Channel {
    channel_id: Value,
    chatroom_id: Value,
    user_id: Value,
}

async fn channel_info(http: &reqwest::Client, username: &str) -> Result<Channel, KickError> {
    let url = format!("https://kick.com/api/v1/channels/{username}");
    let res = http
        .get(&url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| KickError::Other(format!("No se pudo leer el canal ({e})")))?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(KickError::NoChannel);
    }
    if !res.status().is_success() {
        return Err(KickError::Other(format!("Kick respondió {} al pedir el canal", res.status())));
    }
    let data: Value = res
        .json()
        .await
        .map_err(|e| KickError::Other(format!("Respuesta del canal ilegible ({e})")))?;
    let chatroom_id = data["chatroom"]["id"].clone();
    if chatroom_id.is_null() {
        return Err(KickError::Other("El canal no trae chatroom".into()));
    }
    Ok(Channel { channel_id: data["id"].clone(), chatroom_id, user_id: data["user_id"].clone() })
}

/// La foto de perfil de un canal, para la barra lateral.
pub async fn profile_pic(username: &str) -> Option<String> {
    let http = reqwest::Client::builder().user_agent(UA).timeout(Duration::from_secs(15)).build().ok()?;
    let data: Value = http.get(format!("https://kick.com/api/v1/channels/{username}")).header("Accept", "application/json").send().await.ok()?.json().await.ok()?;
    data["user"]["profile_pic"].as_str().filter(|url| url.starts_with("https://")).map(str::to_string)
}

/// Si existe ese canal de Kick. `None`: Kick no contestó algo claro.
pub async fn channel_exists(username: &str) -> Option<bool> {
    let http = reqwest::Client::builder().user_agent(UA).timeout(Duration::from_secs(15)).build().ok()?;
    let response = http.get(format!("https://kick.com/api/v1/channels/{}", channel_name(username))).header("Accept", "application/json").send().await.ok()?;
    match response.status().as_u16() {
        200..=299 => Some(true),
        404 => Some(false),
        _ => None,
    }
}

/// La clave vigente del chat, como la pide la web de Kick; si falla, la última conocida.
async fn pusher_credentials(http: &reqwest::Client, channel_id: &Value) -> (String, String) {
    let id = channel_id.to_string().trim_matches('"').to_string();
    let url = format!("https://web.kick.com/api/v1/realtime/channels/{id}/chat/connection");
    let client_id = format!("{:032x}", rand::random::<u128>());
    let body = json!({
        "client": { "id": client_id, "type": "web" },
        "capabilities": { "accepted_providers": [{ "provider": "pusher" }] }
    });
    let found = async {
        let res = http.post(&url).header("Accept", "application/json").json(&body).send().await.ok()?;
        let data: Value = res.json().await.ok()?;
        let conn = data["data"]["connections"]
            .as_array()?
            .iter()
            .find(|c| c["provider"] == "pusher")?
            .clone();
        let key = conn["credentials"]["app_key"].as_str()?.to_string();
        let cluster = conn["credentials"]["cluster"].as_str()?.to_string();
        Some((key, cluster))
    }
    .await;
    found.unwrap_or_else(|| (FALLBACK_KEY.into(), FALLBACK_CLUSTER.into()))
}

/// La dirección del chat con la clave vigente.
pub(crate) async fn chat_url(http: &reqwest::Client, channel_id: &Value) -> String {
    let (key, cluster) = pusher_credentials(http, channel_id).await;
    format!("wss://ws-{cluster}.pusher.com/app/{key}?protocol=7&client=js&version=8.4.0&flash=false")
}

async fn run(
    bus: &Bus,
    http: &reqwest::Client,
    username: &str,
    delay: &mut Duration,
) -> Result<(), KickError> {
    let ch = channel_info(http, username).await?;
    let url = chat_url(http, &ch.channel_id).await;
    let (ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .map_err(|e| KickError::Other(format!("No se pudo abrir el chat ({e})")))?;
    let (mut tx, mut rx) = ws.split();

    let chatroom = ch.chatroom_id.to_string().trim_matches('"').to_string();
    let chat_channel = format!("chatrooms.{chatroom}.v2");
    let mut channels = vec![chat_channel.clone(), format!("chatroom_{chatroom}")];
    // Follows y KICKs llegan por el canal del canal (no del chat)
    if !ch.channel_id.is_null() {
        let id = ch.channel_id.to_string().trim_matches('"').to_string();
        channels.push(format!("channel.{id}"));
        channels.push(format!("channel_{id}"));
    }
    let mut events = KickEvents::new();
    let mut unknown_logged: HashSet<String> = HashSet::new();
    for channel in channels {
        let sub = json!({ "event": "pusher:subscribe", "data": { "auth": "", "channel": channel } });
        tx.send(Message::text(sub.to_string()))
            .await
            .map_err(|e| KickError::Other(format!("No se pudo suscribir ({e})")))?;
    }

    // Pusher corta si no hay tráfico en activity_timeout (120 s): se le manda un ping antes.
    let mut keepalive = tokio::time::interval(Duration::from_secs(60));
    keepalive.tick().await;
    // Después de suspender la PC o reiniciar el router, enviar no falla y no llega nada más: si ni los pongs
    // llegan, se vuelve a conectar
    let mut heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            _ = keepalive.tick() => {
                if heard.elapsed() > Duration::from_secs(150) {
                    return Err(KickError::Other("El chat dejó de responder".into()));
                }
                let ping = json!({ "event": "pusher:ping", "data": {} }).to_string();
                if tx.send(Message::text(ping)).await.is_err() {
                    return Ok(());
                }
            }
            frame = rx.next() => {
                heard = tokio::time::Instant::now();
                let text = match frame {
                    Some(Ok(Message::Text(t))) => t.to_string(),
                    Some(Ok(Message::Ping(p))) => { let _ = tx.send(Message::Pong(p)).await; continue; }
                    Some(Ok(Message::Close(_))) | None => return Ok(()),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(KickError::Other(format!("Se cortó el chat ({e})"))),
                };
                let Some((event, channel, data)) = parse_frame(&text) else { continue };
                match event.as_str() {
                    "pusher:ping" => {
                        let pong = json!({ "event": "pusher:pong", "data": {} }).to_string();
                        let _ = tx.send(Message::text(pong)).await;
                    }
                    "pusher:error" => {
                        let detail = data["message"].as_str().unwrap_or("sin detalle").to_string();
                        return Err(KickError::Other(format!("El chat de Kick rechazó la conexión ({detail})")));
                    }
                    "pusher_internal:subscription_succeeded" if channel == chat_channel => {
                        *delay = Duration::from_secs(5);
                        bus.update_status(|st| {
                            st.set(Platform::Kick, true, "");
                            st.kick_user_id = Some(ch.user_id.clone());
                            st.kick_chatroom_id = Some(ch.chatroom_id.clone());
                        });
                        bus.log(format!("○ [Kick] Conectado al chat de {username}"));
                    }
                    _ => {
                        if let Some(msg) = chat_from_event(&event, &data) {
                            bus.chat(msg);
                        }
                        if event == "RewardRedeemedEvent" {
                            if let Some(alert) = reward_alert(&data) {
                                bus.alert(alert, false);
                            }
                        }
                        // Subs, regalos, raids, follows y KICKs -> alertas
                        for (alert, chat) in events.to_alerts(&event, &data) {
                            bus.alert(alert, chat);
                        }
                        if KickEvents::unknown(&event) && unknown_logged.insert(event.clone()) {
                            bus.log(format!("※ {}", format_unknown(&event, Some(&data))));
                        }
                    }
                }
            }
        }
    }
}

/// Un mensaje de Pusher: `{event, channel, data}`, con `data` a veces como texto JSON.
fn parse_frame(text: &str) -> Option<(String, String, Value)> {
    let frame: Value = serde_json::from_str(text).ok()?;
    let event = frame["event"].as_str()?.to_string();
    let channel = frame["channel"].as_str().unwrap_or("").to_string();
    let data = match &frame["data"] {
        Value::String(s) => serde_json::from_str(s).unwrap_or(Value::String(s.clone())),
        other => other.clone(),
    };
    Some((event, channel, data))
}

/// Un canje también va al overlay de Alertas (sin aviso en el chat: ya aparece como mensaje).
fn reward_alert(data: &Value) -> Option<AlertInput> {
    let username = data["username"].as_str()?.to_string();
    let title = data["reward_title"].as_str().unwrap_or("");
    Some(AlertInput {
        kind: "other",
        platform: "kick",
        username,
        title: format!("¡Canjeó {title}!"),
        message: data["user_input"].as_str().unwrap_or("").to_string(),
        ..Default::default()
    })
}

/// Mensajes y canjes del chat, con los mismos campos que armaba server.js.
/// `metadata` de una respuesta en el chat público; a veces viene como texto con JSON.
fn reply_of(data: &Value) -> Option<Reply> {
    if data["type"] != "reply" {
        return None;
    }
    let parsed = data["metadata"].as_str().and_then(|text| serde_json::from_str::<Value>(text).ok());
    let metadata = parsed.as_ref().unwrap_or(&data["metadata"]);
    Reply::new(metadata["original_sender"]["username"].as_str(), metadata["original_message"]["content"].as_str())
}

fn chat_from_event(event: &str, data: &Value) -> Option<ChatMessage> {
    match event {
        "App\\Events\\ChatMessageEvent" => {
            let sender = &data["sender"];
            let username = sender["username"].as_str()?.to_string();
            let identity = &sender["identity"];
            let color = identity["color"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| string_to_color(&username));
            let mut badges: Vec<Value> = identity["badges"].as_array().cloned().unwrap_or_default();
            badges.extend(identity["badges_v2"].as_array().cloned().unwrap_or_default());
            Some(ChatMessage {
                platform: Platform::Kick,
                user_id: sender.get("id").cloned(),
                color,
                message: data["content"].as_str().unwrap_or("").to_string(),
                badges,
                username,
                kind: None,
                reward_title: None,
                user_input: None,
                native_emotes: None,
                reply_to: reply_of(data),
            })
        }
        "RewardRedeemedEvent" => {
            let username = data["username"].as_str()?.to_string();
            let title = data["reward_title"].as_str().unwrap_or("").to_string();
            let input = data["user_input"].as_str().unwrap_or("").to_string();
            let color = data["reward_background_color"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| string_to_color(&username));
            Some(ChatMessage {
                platform: Platform::Kick,
                user_id: None,
                color,
                message: if input.is_empty() { format!("*Canje: {title}*") } else { input.clone() },
                badges: vec![],
                username,
                kind: Some("reward".into()),
                reward_title: Some(title),
                user_input: Some(input),
                native_emotes: None,
                reply_to: None,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distingue_el_canal_propio_de_uno_ajeno() {
        for own in ["Mi_Canal", "@mi_canal", "https://kick.com/mi-canal/", ""] {
            assert!(!is_foreign(own, &["mi_canal"]), "{own}");
        }
        assert!(is_foreign("otro", &["", "mi_canal"]));
        assert!(!is_foreign("otro", &["", ""]), "sin saber la cuenta no se da por ajeno");
    }

    #[test]
    fn lee_a_quien_contesta_una_respuesta() {
        let metadata = json!({ "original_sender": { "username": "ana" }, "original_message": { "content": "hola" } });
        for value in [metadata.clone(), json!(metadata.to_string())] {
            let reply = reply_of(&json!({ "type": "reply", "metadata": value })).expect("respuesta");
            assert_eq!((reply.username.as_str(), reply.message.as_str()), ("ana", "hola"));
        }
        assert!(reply_of(&json!({ "type": "message", "metadata": metadata })).is_none());
    }

    #[test]
    fn lee_un_mensaje_del_chat_con_data_como_texto() {
        let inner = json!({
            "content": "hola [emote:37226:KEKW]",
            "sender": { "id": 7, "username": "tizi",
                        "identity": { "color": "#E9113C", "badges": [{ "type": "moderator", "text": "Mod" }] } }
        });
        let frame = json!({ "event": "App\\Events\\ChatMessageEvent", "channel": "chatrooms.1.v2",
                            "data": inner.to_string() })
        .to_string();
        let (event, channel, data) = parse_frame(&frame).unwrap();
        assert_eq!(channel, "chatrooms.1.v2");
        let msg = chat_from_event(&event, &data).unwrap();
        assert_eq!(msg.username, "tizi");
        assert_eq!(msg.message, "hola [emote:37226:KEKW]");
        assert_eq!(msg.color, "#E9113C");
        assert_eq!(msg.user_id, Some(json!(7)));
        assert_eq!(msg.badges[0]["type"], "moderator");
    }

    #[test]
    fn sin_color_usa_el_mismo_que_node() {
        let data = json!({ "content": "x", "sender": { "username": "Kaori", "identity": { "color": "" } } });
        let msg = chat_from_event("App\\Events\\ChatMessageEvent", &data).unwrap();
        assert_eq!(msg.color, "#b0a94e");
    }

    #[test]
    fn un_canje_sin_texto_se_anuncia() {
        let data = json!({ "username": "el_pibe", "reward_title": "Hidratarse", "user_input": "" });
        let msg = chat_from_event("RewardRedeemedEvent", &data).unwrap();
        assert_eq!(msg.message, "*Canje: Hidratarse*");
        assert_eq!(msg.kind.as_deref(), Some("reward"));
    }

    #[test]
    fn ignora_eventos_desconocidos_o_rotos() {
        assert!(chat_from_event("App\\Events\\Otra", &json!({})).is_none());
        assert!(chat_from_event("App\\Events\\ChatMessageEvent", &json!({ "sender": {} })).is_none());
        assert!(parse_frame("no es json").is_none());
    }
}

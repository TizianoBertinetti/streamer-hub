//! Chat y alertas de TikTok LIVE, como hacía server.js con tiktok-live-connector 2.x:
//!
//! 1. `tiktok.com/api-live/user/room` da el `roomId` y si está en vivo (si falla, se prueba con el
//!    `SIGI_STATE` de la página del directo, que suele quedar detrás de un desafío anti-bots).
//! 2. Euler Stream (`api.eulerstream.com`, el servidor de firmas que ya usaba la librería) devuelve
//!    firmada la conexión al WebSocket: un `FetchResult` en protobuf con el servidor, el cursor y
//!    una cookie.
//! 3. WebSocket a ese servidor: se entra a la sala (`im_enter_room`), se manda un latido cada 10 s
//!    y se confirma (`ack`) cada lote que lo pide. Los mensajes llegan en protobuf, a veces gzip.
//!
//! Corrige lo que server.js leía con nombres de la versión 1 de la librería: `giftName`,
//! `giftPictureUrl` y `profilePictureUrl` ya no existían, así que las alertas de regalos decían
//! «¡Envió 1x undefined!» y salían sin imagen.

use crate::alerts::AlertInput;
use crate::bus::Bus;
use crate::events::{channel_name, string_to_color, ChatMessage, Platform};
use crate::tiktok_proto as pb;
use futures_util::{SinkExt, StreamExt};
use prost::Message as _;
use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

use crate::BROWSER_UA as UA;
const SIGN_SERVER: &str = "https://api.eulerstream.com";
/// Cómo se identifica ante Euler Stream (el mismo nombre que usaba la librería de Node).
const SIGN_CLIENT: &str = "ttlive-node";

#[derive(Debug)]
enum TikTokError {
    /// No está en vivo: reintento lento.
    Offline(String),
    Other(String),
}

/// Reintentos como en server.js: 30 s, duplicando hasta 5 min.
pub fn spawn(bus: Bus, username: String) -> JoinHandle<()> {
    tokio::spawn(async move {
        let username = normalize_user(&username);
        if username.is_empty() {
            return;
        }
        let http = reqwest::Client::builder()
            .user_agent(UA)
            .timeout(Duration::from_secs(20))
            .build()
            .expect("cliente HTTP");
        let mut delay = Duration::from_secs(30);
        // Vale para todas las reconexiones: cada una vuelve a traer los últimos mensajes, con sus regalos
        let mut seen: Seen<i64> = Seen::default();
        loop {
            bus.set_platform(Platform::Tiktok, false, "");
            let reason = match run(&bus, &http, &username, &mut delay, &mut seen).await {
                Ok(()) => "Directo finalizado".to_string(),
                Err(TikTokError::Offline(m) | TikTokError::Other(m)) => m,
            };
            let secs = delay.as_secs();
            bus.set_platform(Platform::Tiktok, false, format!("{reason}. Reintenta en {secs} s."));
            bus.log(format!("△ [TikTok] {reason}. Reintentando en {secs} s"));
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(300));
        }
    })
}

/// `@usuario`, `usuario` o el link entero -> `usuario`.
pub fn normalize_user(input: &str) -> String {
    channel_name(input, "tiktok.com")
}

#[derive(Debug, PartialEq)]
pub struct Room {
    pub room_id: String,
    pub live: bool,
}

/// `roomId` y estado (2 = en vivo) del JSON `SIGI_STATE` de la página del directo.
pub fn room_from_page(html: &str) -> Option<Room> {
    const OPEN: &str = "<script id=\"SIGI_STATE\" type=\"application/json\">";
    let start = html.find(OPEN)? + OPEN.len();
    let end = start + html[start..].find("</script>")?;
    let state: Value = serde_json::from_str(&html[start..end]).ok()?;
    let user = &state["LiveRoom"]["liveRoomUserInfo"]["user"];
    let room_id = match &user["roomId"] {
        Value::String(s) if !s.is_empty() => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    Some(Room { room_id, live: user["status"].as_i64() == Some(2) })
}

/// `roomId` y estado de la respuesta de `api-live/user/room`.
pub fn room_from_api(data: &Value) -> Option<Room> {
    let user = &data["data"]["user"];
    let room_id = match &user["roomId"] {
        Value::String(s) if !s.is_empty() => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    Some(Room { room_id, live: user["status"].as_i64() == Some(2) })
}

/// `nombre=valor` de un Set-Cookie (sin atributos).
pub fn cookie_pair(set_cookie: &str) -> Option<String> {
    let pair = set_cookie.split(';').next()?.trim();
    let (name, _) = pair.split_once('=')?;
    (!name.is_empty()).then(|| pair.to_string())
}

/// URL del WebSocket con los mismos parámetros que mandaba la librería.
pub fn ws_url(fetch: &pb::FetchResult, room_id: &str) -> String {
    let browser_version = UA.trim_start_matches("Mozilla/");
    let last_rtt = format!("{:.3}", 100.0 + rand::random::<f64>() * 100.0);
    let mut params: Vec<(String, String)> = [
        ("version_code", "180800"),
        ("aid", "1988"),
        ("app_language", "en"),
        ("app_name", "tiktok_web"),
        ("browser_platform", "Win32"),
        ("browser_language", "en-US"),
        ("browser_name", "Mozilla"),
        ("browser_version", browser_version),
        ("browser_online", "true"),
        ("cookie_enabled", "true"),
        ("tz_name", "America/New_York"),
        ("device_platform", "web"),
        ("identity", "audience"),
        ("live_id", "12"),
        ("webcast_language", "en"),
        ("ws_direct", "0"),
        ("sup_ws_ds_opt", "1"),
        ("update_version_code", "2.0.0"),
        ("did_rule", "3"),
        ("screen_height", "1080"),
        ("screen_width", "1920"),
        ("heartbeat_duration", "0"),
        ("resp_content_type", "protobuf"),
        ("history_comment_count", "6"),
        ("client_enter", "1"),
        ("last_rtt", &last_rtt),
        ("compress", "gzip"),
        ("room_id", room_id),
        ("internal_ext", &fetch.internal_ext),
        ("cursor", &fetch.cursor),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let mut route: Vec<_> = fetch.route_params.iter().filter(|(_, v)| !v.is_empty()).collect();
    // Las firmas (X-Bogus, X-Gnarly) van al final, como las manda TikTok: si quedan antes que
    // otro parámetro, el chat responde 200 en vez de abrirse.
    route.sort_by_key(|(k, _)| (k.starts_with("X-"), k.as_str()));
    for (k, v) in route {
        params.retain(|(pk, _)| pk != k);
        params.push((k.clone(), v.clone()));
    }
    let query: Vec<String> = params.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect();
    format!("{}?{}&version_code=270000", fetch.push_server, query.join("&"))
}

/// Escapado de URL para valores de la query (como URLSearchParams).
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn frame(payload_type: &str, payload: Vec<u8>, log_id: i64) -> Vec<u8> {
    pb::PushFrame {
        log_id,
        payload_encoding: "pb".into(),
        payload_type: payload_type.into(),
        payload,
        ..Default::default()
    }
    .encode_to_vec()
}

fn enter_room_frame(room_id: i64) -> Vec<u8> {
    let enter = pb::ImEnterRoom {
        room_id,
        live_id: 12,
        identity: "audience".into(),
        enter_unique_id: rand::random::<i64>().abs(),
        filter_welcome_msg: "0".into(),
        ..Default::default()
    };
    frame("im_enter_room", enter.encode_to_vec(), 0)
}

fn heartbeat_frame(room_id: i64, seq: i64) -> Vec<u8> {
    frame("hb", pb::HeartBeat { room_id, send_packet_seq_id: seq }.encode_to_vec(), 0)
}

/// Un frame del WebSocket: el lote de mensajes (descomprimido si vino en gzip) y su log_id.
pub fn decode_frame(bytes: &[u8]) -> Option<(pb::FetchResult, i64)> {
    let frame = pb::PushFrame::decode(bytes).ok()?;
    if frame.payload_encoding != "pb" || frame.payload.is_empty() {
        return None;
    }
    let payload = if frame.payload.starts_with(&[0x1f, 0x8b, 0x08]) {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&frame.payload[..]).read_to_end(&mut out).ok()?;
        out
    } else {
        frame.payload
    };
    Some((pb::FetchResult::decode(&payload[..]).ok()?, frame.log_id))
}

async fn find_room(http: &reqwest::Client, username: &str) -> Result<(Room, Vec<String>), TikTokError> {
    let api = format!(
        "https://www.tiktok.com/api-live/user/room/?aid=1988&app_name=tiktok_web&device_platform=web_pc&uniqueId={}&sourceType=54",
        encode(username)
    );
    if let Ok(res) = http.get(&api).send().await {
        let cookies: Vec<String> =
            res.headers().get_all("set-cookie").iter().filter_map(|v| v.to_str().ok()).filter_map(cookie_pair).collect();
        if let Ok(data) = res.json::<Value>().await {
            if data["message"] == "user_not_found" {
                return Err(TikTokError::Offline(format!("No existe el usuario «{username}» en TikTok")));
            }
            if let Some(room) = room_from_api(&data) {
                if !room.live {
                    return Err(TikTokError::Offline(format!("«{username}» no está en vivo")));
                }
                return Ok((room, cookies));
            }
        }
    }
    let res = http
        .get(format!("https://www.tiktok.com/@{username}/live"))
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await
        .map_err(|e| TikTokError::Other(format!("No se pudo abrir TikTok ({e})")))?;
    let cookies: Vec<String> = res
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(cookie_pair)
        .collect();
    let html = res.text().await.map_err(|e| TikTokError::Other(format!("No se pudo leer TikTok ({e})")))?;
    let room = room_from_page(&html).ok_or_else(|| {
        TikTokError::Offline(format!("No se encontró la sala de «{username}» (¿existe el usuario o TikTok pide captcha?)"))
    })?;
    if !room.live {
        return Err(TikTokError::Offline(format!("«{username}» no está en vivo")));
    }
    Ok((room, cookies))
}

/// Pide a Euler Stream la conexión firmada.
async fn signed_connection(http: &reqwest::Client, room_id: &str) -> Result<(pb::FetchResult, Option<String>, String), TikTokError> {
    let url = format!(
        "{SIGN_SERVER}/webcast/rooms/{}/connect?client={}&user_agent={}&client_enter=true&platform=web",
        encode(room_id),
        SIGN_CLIENT,
        encode(UA)
    );
    let res = http
        .get(&url)
        .header("Accept", "application/protobuf,application/json")
        .send()
        .await
        .map_err(|e| TikTokError::Other(format!("No se pudo hablar con el servidor de firmas ({e})")))?;
    let status = res.status();
    let header = |name: &str| res.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let cookie = header("x-set-tt-cookie").and_then(|c: String| cookie_pair(c.as_str()));
    let room = header("x-room-id").unwrap_or_else(|| room_id.to_string());
    let body = res.bytes().await.map_err(|e| TikTokError::Other(format!("Respuesta de firmas cortada ({e})")))?;
    match status.as_u16() {
        200 => {}
        429 => return Err(TikTokError::Other("El servidor de firmas de TikTok está saturado (demasiadas conexiones)".into())),
        402 => return Err(TikTokError::Other("El servidor de firmas pide una cuenta paga para esto".into())),
        s => {
            let detail: String = String::from_utf8_lossy(&body).chars().take(120).collect();
            return Err(TikTokError::Other(format!("El servidor de firmas respondió {s}: {detail}")));
        }
    }
    let fetch = pb::FetchResult::decode(&body[..])
        .map_err(|e| TikTokError::Other(format!("Respuesta de firmas ilegible ({e})")))?;
    if fetch.cursor.is_empty() || fetch.push_server.is_empty() {
        return Err(TikTokError::Other("El servidor de firmas no devolvió la conexión".into()));
    }
    Ok((fetch, cookie, room))
}

async fn connect_ws(
    fetch: &pb::FetchResult,
    room_id: &str,
    cookies: &[String],
) -> Result<tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>, TikTokError> {
    let mut request = ws_url(fetch, room_id)
        .into_client_request()
        .map_err(|e| TikTokError::Other(format!("URL del chat inválida ({e})")))?;
    let headers = request.headers_mut();
    headers.insert("User-Agent", HeaderValue::from_static(UA));
    if let Ok(v) = HeaderValue::from_str(&cookies.join("; ")) {
        headers.insert("Cookie", v);
    }
    let (ws, _) = tokio::time::timeout(Duration::from_secs(20), tokio_tungstenite::connect_async(request))
        .await
        .map_err(|_| TikTokError::Other("TikTok tardó demasiado en abrir el chat".into()))?
        .map_err(|e| TikTokError::Other(format!("TikTok rechazó el chat ({e})")))?;
    Ok(ws)
}

fn is_stream_end(message: &pb::BaseMessage) -> bool {
    if message.method != "WebcastControlMessage" {
        return false;
    }
    pb::ControlMessage::decode(&message.payload[..])
        .is_ok_and(|control| control.action == 3 || control.action == 4)
}

async fn run(bus: &Bus, http: &reqwest::Client, username: &str, delay: &mut Duration, seen: &mut Seen<i64>) -> Result<(), TikTokError> {
    let (room, mut cookies) = find_room(http, username).await?;
    let (fetch, sign_cookie, room_id) = signed_connection(http, &room.room_id).await?;
    cookies.extend(sign_cookie);
    let room_num: i64 = room_id.parse().unwrap_or(0);

    let ws = connect_ws(&fetch, &room_id, &cookies).await?;
    let (mut tx, mut rx) = ws.split();
    tx.send(Message::binary(enter_room_frame(room_num)))
        .await
        .map_err(|e| TikTokError::Other(format!("No se pudo entrar a la sala ({e})")))?;

    *delay = Duration::from_secs(30);
    bus.set_platform(Platform::Tiktok, true, "");
    bus.log(format!("○ [TikTok] Conectado al directo de {username}"));
    // Lo que trajo la conexión inicial (los últimos comentarios)
    for message in fetch.messages.iter().filter(|m| m.msg_id == 0 || seen.first_time(m.msg_id)) {
        for out in translate(message) {
            out.emit(bus);
        }
    }

    let mut heartbeat = tokio::time::interval(Duration::from_secs(10));
    heartbeat.tick().await;
    let mut seq = 1;
    // Un directo manda datos de la sala cada pocos segundos, aunque nadie escriba: el silencio es un corte
    let mut heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            _ = heartbeat.tick() => {
                if heard.elapsed() > Duration::from_secs(120) {
                    return Err(TikTokError::Other("El chat dejó de responder".into()));
                }
                if tx.send(Message::binary(heartbeat_frame(room_num, seq))).await.is_err() {
                    return Err(TikTokError::Other("Se cortó el chat".into()));
                }
                seq += 1;
            }
            incoming = rx.next() => {
                heard = tokio::time::Instant::now();
                let bytes = match incoming {
                    Some(Ok(Message::Binary(b))) => b,
                    Some(Ok(Message::Ping(p))) => { let _ = tx.send(Message::Pong(p)).await; continue; }
                    Some(Ok(Message::Close(_))) | None => return Err(TikTokError::Other("TikTok cerró el chat".into())),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(TikTokError::Other(format!("Se cortó el chat ({e})"))),
                };
                let Some((result, log_id)) = decode_frame(&bytes) else { continue };
                if result.need_ack && log_id != 0 && !result.internal_ext.is_empty() {
                    let _ = tx.send(Message::binary(frame("ack", result.internal_ext.as_bytes().to_vec(), log_id))).await;
                }
                for message in result.messages.iter().filter(|m| m.msg_id == 0 || seen.first_time(m.msg_id)) {
                    if is_stream_end(message) {
                        return Ok(());
                    }
                    for out in translate(message) {
                        out.emit(bus);
                    }
                }
            }
        }
    }
}

/// Los últimos ids de mensaje vistos: la conexión inicial y el primer lote del WebSocket traen
/// los mismos comentarios recientes.
#[derive(Default)]
pub struct Seen<T> {
    order: std::collections::VecDeque<T>,
    ids: std::collections::HashSet<T>,
}

impl<T: Clone + Eq + std::hash::Hash> Seen<T> {
    const MAX: usize = 2000;

    /// true si es nuevo.
    pub fn first_time(&mut self, id: T) -> bool {
        if !self.ids.insert(id.clone()) {
            return false;
        }
        self.order.push_back(id);
        if self.order.len() > Self::MAX {
            if let Some(old) = self.order.pop_front() {
                self.ids.remove(&old);
            }
        }
        true
    }
}

pub enum Out {
    Chat(ChatMessage),
    Alert(AlertInput, bool),
}

impl Out {
    fn emit(self, bus: &Bus) {
        match self {
            Out::Chat(m) => bus.chat(m),
            Out::Alert(a, chat) => bus.alert(a, chat),
        }
    }
}

fn name_of(user: Option<&pb::User>) -> String {
    match user {
        Some(u) if !u.display_id.is_empty() => u.display_id.clone(),
        Some(u) if !u.nickname.is_empty() => u.nickname.clone(),
        _ => "Alguien".into(),
    }
}

fn first_url(image: Option<&pb::ImageModel>) -> String {
    image.and_then(|i| i.url_list.first()).cloned().unwrap_or_default()
}

fn translate_chat(payload: &[u8]) -> Vec<Out> {
    let Ok(chat) = pb::ChatMessage::decode(payload) else { return vec![] };
    let username = name_of(chat.user.as_ref());
    let identity = chat.user_identity.unwrap_or_default();
    let mut badges = Vec::new();
    if chat.user.as_ref().is_some_and(|u| u.user_role == 1) || identity.is_moderator_of_anchor {
        badges.push(json!({ "type": "moderator_tiktok" }));
    }
    if identity.is_subscriber_of_anchor {
        badges.push(json!({ "type": "subscriber_tiktok" }));
    }
    let color = string_to_color(&username);
    vec![Out::Chat(ChatMessage::plain(Platform::Tiktok, username, color, chat.content, badges))]
}

fn translate_gift(payload: &[u8]) -> Vec<Out> {
    let Ok(g) = pb::GiftMessage::decode(payload) else { return vec![] };
    let gift = g.gift.unwrap_or_default();
    // Combo en curso: se anuncia una sola vez, cuando termina
    if gift.r#type == 1 && g.repeat_end == 0 {
        return vec![];
    }
    let count = g.repeat_count.max(1);
    let name = if gift.name.is_empty() { "un regalo".to_string() } else { gift.name.clone() };
    vec![Out::Alert(
        AlertInput {
            kind: "gift",
            platform: "tiktok",
            username: name_of(g.user.as_ref()),
            amount: Some(f64::from(count)),
            title: format!("¡Envió {count}x {name}!"),
            image_url: first_url(gift.image.as_ref()),
            ..Default::default()
        },
        true,
    )]
}

fn translate_social(payload: &[u8]) -> Vec<Out> {
    let Ok(s) = pb::SocialMessage::decode(payload) else { return vec![] };
    let key = s.common.and_then(|c| c.display_text).map(|t| t.key).unwrap_or_default();
    if !key.contains("follow") {
        return vec![];
    }
    vec![Out::Alert(
        AlertInput {
            kind: "follow",
            platform: "tiktok",
            username: name_of(s.user.as_ref()),
            title: "¡Comenzó a seguir en TikTok!".into(),
            image_url: first_url(s.user.as_ref().and_then(|u| u.avatar_thumb.as_ref())),
            ..Default::default()
        },
        false,
    )]
}

fn translate_sub(payload: &[u8]) -> Vec<Out> {
    let Ok(s) = pb::SubNotifyMessage::decode(payload) else { return vec![] };
    vec![Out::Alert(
        AlertInput {
            kind: "sub",
            platform: "tiktok",
            username: name_of(s.user.as_ref()),
            title: "¡Se suscribió en TikTok!".into(),
            image_url: first_url(s.user.as_ref().and_then(|u| u.avatar_thumb.as_ref())),
            ..Default::default()
        },
        true,
    )]
}

/// Un mensaje de TikTok -> chat y/o alertas (como los manejadores de server.js).
pub fn translate(message: &pb::BaseMessage) -> Vec<Out> {
    let payload = &message.payload[..];
    match message.method.as_str() {
        "WebcastChatMessage" => translate_chat(payload),
        "WebcastGiftMessage" => translate_gift(payload),
        "WebcastSocialMessage" => translate_social(payload),
        "WebcastSubNotifyMessage" => translate_sub(payload),
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn user(display: &str) -> Option<pb::User> {
        Some(pb::User {
            display_id: display.into(),
            nickname: "Apodo".into(),
            avatar_thumb: Some(pb::ImageModel { url_list: vec!["https://p16/avatar.webp".into()] }),
            ..Default::default()
        })
    }

    fn base(method: &str, payload: Vec<u8>) -> pb::BaseMessage {
        pb::BaseMessage { method: method.into(), payload, msg_id: 0 }
    }

    #[test]
    fn no_repite_mensajes_ya_vistos() {
        let mut seen = Seen::default();
        assert!(seen.first_time(10) && seen.first_time(11));
        assert!(!seen.first_time(10));
        for id in 100..(100 + Seen::<i64>::MAX as i64) {
            seen.first_time(id);
        }
        // El 10 ya salió de la ventana
        assert!(seen.first_time(10));
    }

    fn alert(out: Vec<Out>) -> (AlertInput, bool) {
        match out.into_iter().next() {
            Some(Out::Alert(a, chat)) => (a, chat),
            _ => panic!("esperaba alerta"),
        }
    }

    #[test]
    fn usuario_desde_link_o_arroba() {
        assert_eq!(normalize_user("@ana"), "ana");
        assert_eq!(normalize_user("https://www.tiktok.com/@ana/live"), "ana");
        assert_eq!(normalize_user(" ana "), "ana");
        assert_eq!(normalize_user("https://www.tiktok.com/@ana/live?lang=es"), "ana");
        assert_eq!(normalize_user("tiktok.com/@ana"), "ana");
    }

    #[test]
    fn sala_desde_sigi_state() {
        let html = r#"<html><script id="SIGI_STATE" type="application/json">{"LiveRoom":{"liveRoomUserInfo":{"user":{"roomId":"7571234567890","status":2}}}}</script></html>"#;
        assert_eq!(room_from_page(html), Some(Room { room_id: "7571234567890".into(), live: true }));
        let offline = html.replace("\"status\":2", "\"status\":4");
        assert!(!room_from_page(&offline).unwrap().live);
        assert!(room_from_page("<html>captcha</html>").is_none());
    }

    #[test]
    fn sala_desde_la_api() {
        let data = json!({ "data": { "user": { "roomId": "7707094769855515406", "status": 2 } } });
        assert_eq!(room_from_api(&data), Some(Room { room_id: "7707094769855515406".into(), live: true }));
        let off = json!({ "data": { "user": { "roomId": "77", "status": 4 } } });
        assert!(!room_from_api(&off).unwrap().live);
        assert!(room_from_api(&json!({ "data": null, "message": "user_not_found" })).is_none());
    }

    #[test]
    fn cookies_sin_atributos() {
        assert_eq!(cookie_pair("ttwid=1%7Cabc; Path=/; Domain=tiktok.com; HttpOnly").as_deref(), Some("ttwid=1%7Cabc"));
        assert_eq!(cookie_pair("=sin_nombre").as_deref(), None);
    }

    #[test]
    fn url_del_websocket_con_cursor_y_parametros_de_ruta() {
        let fetch = pb::FetchResult {
            cursor: "c1".into(),
            internal_ext: "a:b|c".into(),
            push_server: "wss://webcast.tiktok.com/webcast/im/push/v2/".into(),
            route_params: [("client_enter", "0"), ("vacio", ""), ("X-Gnarly", "g"), ("wrss", "w"), ("X-Bogus", "b")].map(|(k, v)| (k.to_string(), v.to_string())).into(),
            ..Default::default()
        };
        let url = ws_url(&fetch, "75712");
        assert!(url.starts_with("wss://webcast.tiktok.com/webcast/im/push/v2/?version_code=180800&aid=1988"));
        assert!(url.contains("&room_id=75712&internal_ext=a%3Ab%7Cc&cursor=c1"));
        assert!(url.contains("&client_enter=0") && !url.contains("client_enter=1") && !url.contains("vacio"));
        assert!(url.ends_with("&wrss=w&X-Bogus=b&X-Gnarly=g&version_code=270000"), "{url}");
    }

    #[test]
    fn frames_de_entrada_latido_y_ack() {
        let f = pb::PushFrame::decode(&heartbeat_frame(75712, 3)[..]).unwrap();
        assert_eq!((f.payload_type.as_str(), f.payload_encoding.as_str()), ("hb", "pb"));
        let hb = pb::HeartBeat::decode(&f.payload[..]).unwrap();
        assert_eq!((hb.room_id, hb.send_packet_seq_id), (75712, 3));
        let f = pb::PushFrame::decode(&enter_room_frame(75712)[..]).unwrap();
        let enter = pb::ImEnterRoom::decode(&f.payload[..]).unwrap();
        assert_eq!((f.payload_type.as_str(), enter.room_id, enter.identity.as_str()), ("im_enter_room", 75712, "audience"));
        let f = pb::PushFrame::decode(&frame("ack", b"ext".to_vec(), 99)[..]).unwrap();
        assert_eq!((f.payload_type.as_str(), f.log_id, f.payload.as_slice()), ("ack", 99, &b"ext"[..]));
    }

    #[test]
    fn frame_comprimido_con_gzip() {
        let result = pb::FetchResult {
            messages: vec![base("WebcastChatMessage", pb::ChatMessage { user: user("ana"), content: "hola".into(), ..Default::default() }.encode_to_vec())],
            need_ack: true,
            internal_ext: "ext".into(),
            ..Default::default()
        };
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&result.encode_to_vec()).unwrap();
        let bytes = pb::PushFrame { log_id: 7, payload_encoding: "pb".into(), payload_type: "msg".into(), payload: gz.finish().unwrap(), ..Default::default() }.encode_to_vec();
        let (decoded, log_id) = decode_frame(&bytes).unwrap();
        assert_eq!((log_id, decoded.need_ack, decoded.messages.len()), (7, true, 1));
    }

    #[test]
    fn chat_con_insignias() {
        let msg = pb::ChatMessage {
            user: Some(pb::User { user_role: 1, ..user("ana").unwrap() }),
            content: "hola tiktok".into(),
            user_identity: Some(pb::UserIdentity { is_subscriber_of_anchor: true, ..Default::default() }),
        };
        let out = translate(&base("WebcastChatMessage", msg.encode_to_vec()));
        let Some(Out::Chat(m)) = out.into_iter().next() else { panic!("esperaba chat") };
        assert_eq!((m.username.as_str(), m.message.as_str()), ("ana", "hola tiktok"));
        assert_eq!(m.color, string_to_color("ana"));
        let kinds: Vec<_> = m.badges.iter().map(|b| b["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, vec!["moderator_tiktok", "subscriber_tiktok"]);
    }

    #[test]
    fn regalos_con_nombre_e_imagen_y_combos_una_vez() {
        let rosa = pb::Gift {
            name: "Rosa".into(),
            r#type: 1,
            image: Some(pb::ImageModel { url_list: vec!["https://p16/rosa.webp".into()] }),
            ..Default::default()
        };
        let mut g = pb::GiftMessage { repeat_count: 5, user: user("ana"), repeat_end: 0, gift: Some(rosa), ..Default::default() };
        assert!(translate(&base("WebcastGiftMessage", g.encode_to_vec())).is_empty());
        g.repeat_end = 1;
        let (a, chat) = alert(translate(&base("WebcastGiftMessage", g.encode_to_vec())));
        assert_eq!((a.title.as_str(), a.amount, a.image_url.as_str(), chat), ("¡Envió 5x Rosa!", Some(5.0), "https://p16/rosa.webp", true));
    }

    #[test]
    fn follows_y_subs() {
        let follow = pb::SocialMessage {
            common: Some(pb::Common { display_text: Some(pb::Text { key: "pm_mt_msg_viewer_follow".into() }), ..Default::default() }),
            user: user("ana"),
        };
        let (a, chat) = alert(translate(&base("WebcastSocialMessage", follow.encode_to_vec())));
        assert_eq!((a.kind, a.image_url.as_str(), chat), ("follow", "https://p16/avatar.webp", false));
        let share = pb::SocialMessage {
            common: Some(pb::Common { display_text: Some(pb::Text { key: "pm_mt_msg_viewer_share".into() }), ..Default::default() }),
            user: user("ana"),
        };
        assert!(translate(&base("WebcastSocialMessage", share.encode_to_vec())).is_empty());
        let sub = pb::SubNotifyMessage { user: user("ana"), sub_month: 2 };
        assert_eq!(alert(translate(&base("WebcastSubNotifyMessage", sub.encode_to_vec()))).0.title, "¡Se suscribió en TikTok!");
    }
}

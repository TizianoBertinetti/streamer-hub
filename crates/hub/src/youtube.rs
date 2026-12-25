//! Chat de YouTube sin API key, como la librería `youtube-chat` que usaba server.js:
//!
//! 1. La página `/@canal/live` (o `/channel/<id>/live`) da el id del directo, la clave pública de
//!    innertube, la versión del cliente web y el primer `continuation`.
//! 2. Cada segundo y medio, `POST youtubei/v1/live_chat/get_live_chat` con el `continuation`
//!    devuelve los mensajes nuevos y el siguiente `continuation`.
//!
//! Corrige dos cosas del original: `youtube-chat` marca `isMembership` en **cualquier mensaje de un
//! miembro** (tiene su insignia), y server.js lo usaba para la alerta de "se hizo miembro", que
//! entonces salía con cada mensaje; acá la alerta sale solo con `liveChatMembershipItemRenderer`.
//! Y la insignia de miembro, que server.js buscaba en un campo que la librería no tenía, ahora se ve.

use crate::alerts::AlertInput;
use crate::bus::Bus;
use crate::events::{string_to_color, ChatMessage, Platform};
use crate::tiktok::Seen;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::task::JoinHandle;

use crate::BROWSER_UA as UA;
const POLL: Duration = Duration::from_millis(1500);

/// Reintentos como en server.js: 30 s, duplicando hasta 5 min.
pub fn spawn(bus: Bus, id: String) -> JoinHandle<()> {
    tokio::spawn(async move {
        let id = id.trim().to_string();
        if id.is_empty() {
            return;
        }
        let http = reqwest::Client::builder()
            .user_agent(UA)
            .timeout(Duration::from_secs(15))
            .build()
            .expect("cliente HTTP");
        let mut delay = Duration::from_secs(30);
        let mut history = History::since(SystemTime::now());
        loop {
            bus.set_platform(Platform::Youtube, false, "");
            let reason = match run(&bus, &http, &id, &mut delay, &mut history).await {
                Ok(()) => "Directo finalizado".to_string(),
                Err(e) => e,
            };
            let secs = delay.as_secs();
            bus.set_platform(Platform::Youtube, false, format!("{reason}. Reintenta en {secs} s."));
            bus.log(format!("△ [YouTube] {reason}. Reintentando en {secs} s"));
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(300));
        }
    })
}

/// `@handle` (con o sin @) o un id de canal `UC…`.
pub fn live_url(id: &str) -> String {
    if id.starts_with("UC") && id.len() == 24 && !id.contains('@') {
        format!("https://www.youtube.com/channel/{id}/live")
    } else {
        format!("https://www.youtube.com/@{}/live", id.trim_start_matches('@'))
    }
}

#[derive(Debug, PartialEq)]
pub struct LiveOptions {
    pub live_id: String,
    pub api_key: String,
    pub client_version: String,
    pub continuation: String,
}

/// Lo primero que aparece entre comillas después de `"<clave>":`.
fn quoted_after<'a>(page: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let start = page.find(&needle)? + needle.len();
    let rest = page[start..].trim_start().strip_prefix('"')?;
    Some(&rest[..rest.find('"')?])
}

pub fn options_from_page(page: &str) -> Result<LiveOptions, String> {
    const CANONICAL: &str = "<link rel=\"canonical\" href=\"https://www.youtube.com/watch?v=";
    let live_id = page
        .find(CANONICAL)
        .map(|i| &page[i + CANONICAL.len()..])
        .and_then(|r| r.find('"').map(|end| r[..end].to_string()))
        .ok_or("No hay un directo en vivo en este canal")?;
    if page.contains("\"isReplay\":true") {
        return Err(format!("El directo {live_id} ya terminó"));
    }
    let api_key = quoted_after(page, "INNERTUBE_API_KEY").ok_or("YouTube cambió la página (falta la clave)")?;
    let client_version = quoted_after(page, "clientVersion")
        .filter(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .ok_or("YouTube cambió la página (falta la versión)")?;
    let continuation = quoted_after(page, "continuation").ok_or("El directo no tiene chat en vivo")?;
    Ok(LiveOptions {
        live_id,
        api_key: api_key.to_string(),
        client_version: client_version.to_string(),
        continuation: continuation.to_string(),
    })
}

async fn fetch_live_options(http: &reqwest::Client, id: &str) -> Result<LiveOptions, String> {
    let page = http
        .get(live_url(id))
        .header("Accept-Language", "es-AR,es;q=0.9,en;q=0.8")
        .send()
        .await
        .map_err(|e| format!("No se pudo abrir el canal ({e})"))?;
    if page.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(format!("No existe el canal «{id}»"));
    }
    let page = page.text().await.map_err(|e| format!("No se pudo leer el canal ({e})"))?;
    options_from_page(&page)
}

async fn run(bus: &Bus, http: &reqwest::Client, id: &str, delay: &mut Duration, history: &mut History) -> Result<(), String> {
    let mut opts = fetch_live_options(http, id).await?;
    *delay = Duration::from_secs(30);
    bus.set_platform(Platform::Youtube, true, "");
    bus.log(format!("○ [YouTube] Conectado al chat del directo {}", opts.live_id));

    let url = format!("https://www.youtube.com/youtubei/v1/live_chat/get_live_chat?key={}", opts.api_key);
    let mut failures = 0;
    loop {
        let body = json!({
            "context": { "client": { "clientVersion": opts.client_version, "clientName": "WEB" } },
            "continuation": opts.continuation,
        });
        let data = match http.post(&url).json(&body).send().await {
            Ok(res) if res.status().is_success() => res.json::<Value>().await.ok(),
            _ => None,
        };
        let Some(data) = data else {
            failures += 1;
            if failures >= 5 {
                return Err("YouTube dejó de responder".into());
            }
            tokio::time::sleep(POLL).await;
            continue;
        };
        failures = 0;
        let Some((items, next)) = parse_chat(&data) else {
            // Sin continuation: el chat se cerró (terminó el directo)
            return Ok(());
        };
        for item in history.fresh(items) {
            emit(bus, item);
        }
        opts.continuation = next;
        tokio::time::sleep(POLL).await;
    }
}

/// Cada conexión empieza con el historial reciente del chat: sin esto, reconectar repetiría
/// alertas, votos y mensajes.
struct History {
    seen: Seen<String>,
    /// Cuándo se empezó a leer el canal, en microsegundos. Solo vale para la primera tanda:
    /// después alcanza con `seen`, y así no molesta un reloj mal puesto.
    since: Option<u64>,
}

impl History {
    fn since(start: SystemTime) -> Self {
        let micros = start.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64);
        History { seen: Seen::default(), since: Some(micros) }
    }

    fn fresh(&mut self, items: Vec<ChatItem>) -> Vec<ChatItem> {
        let since = self.since.take().unwrap_or(0);
        items
            .into_iter()
            .filter(|i| (i.id.is_empty() || self.seen.first_time(i.id.clone())) && i.timestamp.is_none_or(|t| t >= since))
            .collect()
    }
}

#[allow(clippy::needless_update)] // en los Chaos, AlertInput no tiene más campos que estos
fn emit(bus: &Bus, item: ChatItem) {
    let mut msg = ChatMessage::plain(
        Platform::Youtube,
        item.author.clone(),
        string_to_color(&item.author),
        item.text.clone(),
        item.badges,
    );
    msg.native_emotes = Some(item.emotes);
    bus.chat(msg);
    if let Some(sc) = item.superchat {
        let image_url = sc.sticker.map(|s| if s.starts_with("//") { format!("https:{s}") } else { s });
        let title = if image_url.is_some() { "¡Envió un Super Sticker!" } else { "¡Envió un Super Chat!" };
        let amount = parse_money(&sc.amount);
        bus.alert(
            AlertInput {
                kind: "donation",
                platform: "youtube",
                username: item.author,
                amount: Some(if amount > 0.0 { amount } else { 1.0 }),
                amount_text: sc.amount,
                title: title.into(),
                message: item.text.trim().to_string(),
                image_url: image_url.unwrap_or_default(),
                ..Default::default()
            },
            true,
        );
    } else if let Some(text) = item.anniversary {
        let months: String = text.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
        bus.alert(
            AlertInput {
                kind: "resub",
                platform: "youtube",
                username: item.author,
                amount: Some(months.parse().unwrap_or(1.0)),
                title: text,
                message: item.text.trim().to_string(),
                ..Default::default()
            },
            true,
        );
    } else if item.new_member {
        bus.alert(
            AlertInput {
                kind: "sub",
                platform: "youtube",
                username: item.author,
                title: "¡Se hizo miembro del canal!".into(),
                ..Default::default()
            },
            true,
        );
    }
}

#[derive(Debug, PartialEq)]
pub struct SuperChat {
    pub amount: String,
    pub sticker: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct ChatItem {
    pub id: String,
    /// Microsegundos desde 1970.
    pub timestamp: Option<u64>,
    pub author: String,
    pub text: String,
    pub emotes: BTreeMap<String, String>,
    pub badges: Vec<Value>,
    pub superchat: Option<SuperChat>,
    pub new_member: bool,
    /// «Miembro durante 6 meses»: lo comparte quien ya era miembro.
    pub anniversary: Option<String>,
}

/// Los mensajes nuevos y el próximo `continuation` (None si el chat se cerró).
pub fn parse_chat(data: &Value) -> Option<(Vec<ChatItem>, String)> {
    let cont = &data["continuationContents"]["liveChatContinuation"];
    let next = &cont["continuations"][0];
    let next = next["invalidationContinuationData"]["continuation"]
        .as_str()
        .or_else(|| next["timedContinuationData"]["continuation"].as_str())?
        .to_string();
    let items = cont["actions"].as_array().map(|a| a.iter().filter_map(parse_action).collect()).unwrap_or_default();
    Some((items, next))
}

fn last_thumbnail(v: &Value) -> Option<String> {
    v["thumbnails"].as_array()?.last()?["url"].as_str().map(str::to_string)
}

/// El texto de un `simpleText` o de sus `runs`.
fn joined_text(v: &Value) -> String {
    match v["simpleText"].as_str() {
        Some(text) => text.to_string(),
        None => v["runs"].as_array().into_iter().flatten().filter_map(|r| r["text"].as_str()).collect(),
    }
}

fn parse_action(action: &Value) -> Option<ChatItem> {
    let item = &action["addChatItemAction"]["item"];
    let (renderer, kind) = [
        "liveChatTextMessageRenderer",
        "liveChatPaidMessageRenderer",
        "liveChatPaidStickerRenderer",
        "liveChatMembershipItemRenderer",
    ]
    .iter()
    .find_map(|k| item.get(*k).map(|r| (r, *k)))?;

    let runs = renderer["message"]["runs"]
        .as_array()
        .or_else(|| renderer["headerSubtext"]["runs"].as_array())
        .cloned()
        .unwrap_or_default();
    let mut text = String::new();
    let mut emotes = BTreeMap::new();
    for run in &runs {
        if let Some(t) = run["text"].as_str() {
            text.push_str(t);
        } else if let Some(emoji) = run.get("emoji") {
            let custom = emoji["isCustomEmoji"].as_bool().unwrap_or(false);
            let name = if custom {
                emoji["shortcuts"][0].as_str().unwrap_or("")
            } else {
                emoji["emojiId"].as_str().unwrap_or("")
            };
            if !name.is_empty() {
                text.push_str(&format!(" {name} "));
                if custom {
                    if let Some(url) = emoji["image"]["thumbnails"][0]["url"].as_str() {
                        emotes.insert(name.to_string(), url.to_string());
                    }
                }
            }
        }
    }

    let mut badges = Vec::new();
    for entry in renderer["authorBadges"].as_array().into_iter().flatten() {
        let badge = &entry["liveChatAuthorBadgeRenderer"];
        let kind = if badge.get("customThumbnail").is_some() {
            Some("subscriber_youtube")
        } else {
            match badge["icon"]["iconType"].as_str() {
                Some("OWNER") => Some("owner_youtube"),
                Some("MODERATOR") => Some("moderator_youtube"),
                _ => None,
            }
        };
        if let Some(kind) = kind {
            badges.push(json!({ "type": kind }));
        }
    }

    let superchat = renderer["purchaseAmountText"]["simpleText"].as_str().map(|amount| SuperChat {
        amount: amount.to_string(),
        sticker: renderer.get("sticker").and_then(last_thumbnail),
    });

    let member = kind == "liveChatMembershipItemRenderer";
    let anniversary = member.then(|| joined_text(&renderer["headerPrimaryText"])).filter(|t| !t.is_empty());

    Some(ChatItem {
        id: renderer["id"].as_str().unwrap_or("").to_string(),
        timestamp: renderer["timestampUsec"].as_str().and_then(|t| t.parse().ok()),
        author: renderer["authorName"]["simpleText"].as_str().unwrap_or("").to_string(),
        text,
        emotes,
        badges,
        superchat,
        new_member: member && anniversary.is_none(),
        anniversary,
    })
}

/// "ARS 1.000,50" / "$5.00" / "€ 5,00" -> número. Uno o dos dígitos después del último separador
/// son decimales; tres, miles. Port de `parseMoney` de server.js.
pub fn parse_money(text: &str) -> f64 {
    let t: String = text.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',').collect();
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    match t.rfind(['.', ',']) {
        Some(dec) if (1..=2).contains(&(t.len() - dec - 1)) => {
            format!("{}.{}", digits(&t[..dec]), &t[dec + 1..]).parse().unwrap_or(0.0)
        }
        _ => digits(&t).parse().unwrap_or(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_de_canal() {
        assert_eq!(live_url("@ibai"), "https://www.youtube.com/@ibai/live");
        assert_eq!(live_url("ibai"), "https://www.youtube.com/@ibai/live");
        assert_eq!(live_url("UCaY_-ksFSQtTGk0y1HA_3YQ"), "https://www.youtube.com/channel/UCaY_-ksFSQtTGk0y1HA_3YQ/live");
    }

    #[test]
    fn opciones_de_la_pagina_del_directo() {
        let page = r#"<html><link rel="canonical" href="https://www.youtube.com/watch?v=abc123XYZ"><script>
            ytcfg.set({"INNERTUBE_API_KEY":"AIzaKEY","INNERTUBE_CONTEXT":{"client":{"clientVersion":"2.20261117.01.00"}}});
            var x = {"continuation":"0ofMyAN"};</script>"#;
        let o = options_from_page(page).unwrap();
        assert_eq!(o.live_id, "abc123XYZ");
        assert_eq!(o.api_key, "AIzaKEY");
        assert_eq!(o.client_version, "2.20261117.01.00");
        assert_eq!(o.continuation, "0ofMyAN");
    }

    #[test]
    fn sin_directo_o_ya_terminado() {
        assert!(options_from_page("<html>canal sin directo</html>").unwrap_err().contains("No hay un directo"));
        let replay = r#"<link rel="canonical" href="https://www.youtube.com/watch?v=v1">"isReplay":true"#;
        assert!(options_from_page(replay).unwrap_err().contains("ya terminó"));
    }

    fn response(actions: Value) -> Value {
        json!({ "continuationContents": { "liveChatContinuation": {
            "continuations": [{ "invalidationContinuationData": { "continuation": "NEXT" } }],
            "actions": actions
        }}})
    }

    #[test]
    fn mensaje_con_emojis_insignias_y_miembro() {
        let data = response(json!([{ "addChatItemAction": { "item": { "liveChatTextMessageRenderer": {
            "authorName": { "simpleText": "Ana" },
            "message": { "runs": [
                { "text": "hola" },
                { "emoji": { "emojiId": "😀", "shortcuts": [":grinning:"], "image": { "thumbnails": [{ "url": "https://e/1" }] } } },
                { "emoji": { "emojiId": "UCx/abc", "isCustomEmoji": true, "shortcuts": [":yt_kekw:"],
                             "image": { "thumbnails": [{ "url": "https://yt3/kekw" }] } } }
            ]},
            "authorBadges": [
                { "liveChatAuthorBadgeRenderer": { "customThumbnail": { "thumbnails": [] }, "tooltip": "Miembro (6 meses)" } },
                { "liveChatAuthorBadgeRenderer": { "icon": { "iconType": "MODERATOR" } } }
            ]
        }}}}]));
        let (items, next) = parse_chat(&data).unwrap();
        assert_eq!(next, "NEXT");
        let it = &items[0];
        assert_eq!(it.author, "Ana");
        assert_eq!(it.text, "hola 😀  :yt_kekw: ");
        assert_eq!(it.emotes[":yt_kekw:"], "https://yt3/kekw");
        let kinds: Vec<_> = it.badges.iter().map(|b| b["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, vec!["subscriber_youtube", "moderator_youtube"]);
        // Un miembro que escribe NO es un miembro nuevo
        assert!(!it.new_member && it.superchat.is_none());
    }

    #[test]
    fn super_chat_super_sticker_y_miembro_nuevo() {
        let data = response(json!([
            { "addChatItemAction": { "item": { "liveChatPaidMessageRenderer": {
                "authorName": { "simpleText": "Rico" }, "purchaseAmountText": { "simpleText": "ARS 1.000,50" },
                "message": { "runs": [{ "text": "gracias" }] } }}}},
            { "addChatItemAction": { "item": { "liveChatPaidStickerRenderer": {
                "authorName": { "simpleText": "Sticky" }, "purchaseAmountText": { "simpleText": "$5.00" },
                "sticker": { "thumbnails": [{ "url": "//chico" }, { "url": "//grande" }] } }}}},
            { "addChatItemAction": { "item": { "liveChatMembershipItemRenderer": {
                "authorName": { "simpleText": "Nuevo" }, "headerSubtext": { "runs": [{ "text": "¡Te damos la bienvenida!" }] } }}}},
            { "addLiveChatTickerItemAction": {} }
        ]));
        let (items, _) = parse_chat(&data).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].superchat, Some(SuperChat { amount: "ARS 1.000,50".into(), sticker: None }));
        assert_eq!(items[1].superchat.as_ref().unwrap().sticker.as_deref(), Some("//grande"));
        assert!(items[2].new_member);
        assert_eq!(items[2].text, "¡Te damos la bienvenida!");
    }

    #[test]
    fn el_aniversario_no_es_un_miembro_nuevo() {
        let data = response(json!([{ "addChatItemAction": { "item": { "liveChatMembershipItemRenderer": {
            "authorName": { "simpleText": "Fiel" },
            "headerPrimaryText": { "runs": [{ "text": "Miembro durante " }, { "text": "6" }, { "text": " meses" }] },
            "headerSubtext": { "simpleText": "Capos" }, "message": { "runs": [{ "text": "aguante" }] } }}}}]));
        let (items, _) = parse_chat(&data).unwrap();
        assert!(!items[0].new_member);
        assert_eq!(items[0].anniversary.as_deref(), Some("Miembro durante 6 meses"));
        assert_eq!(items[0].text, "aguante");
    }

    #[test]
    fn el_historial_no_se_repite_al_reconectar() {
        let item = |id: &str, secs: u64| {
            let data = response(json!([{ "addChatItemAction": { "item": { "liveChatTextMessageRenderer": {
                "id": id, "timestampUsec": (secs * 1_000_000).to_string(), "authorName": { "simpleText": "Ana" } }}}}]));
            parse_chat(&data).unwrap().0.remove(0)
        };
        let ids = |items: Vec<ChatItem>| items.into_iter().map(|i| i.id).collect::<Vec<_>>();
        let mut history = History::since(UNIX_EPOCH + Duration::from_secs(100));
        // Al empezar llega lo que se escribió antes de abrir la app
        assert_eq!(ids(history.fresh(vec![item("a", 90), item("b", 101)])), ["b"]);
        // Reconexión: se repite lo de antes y se suma lo que llegó durante el corte
        assert_eq!(ids(history.fresh(vec![item("a", 90), item("b", 101), item("c", 95)])), ["c"]);
        assert_eq!(ids(history.fresh(vec![item("", 95), item("", 95)])).len(), 2);
    }

    #[test]
    fn sin_continuation_el_chat_se_cerro() {
        assert!(parse_chat(&json!({ "continuationContents": { "liveChatContinuation": { "actions": [] } } })).is_none());
        let timed = json!({ "continuationContents": { "liveChatContinuation": {
            "continuations": [{ "timedContinuationData": { "continuation": "T" } }] } } });
        assert_eq!(parse_chat(&timed).unwrap().1, "T");
    }

    #[test]
    fn montos_con_distintas_monedas() {
        assert_eq!(parse_money("ARS 1.000,50"), 1000.5);
        assert_eq!(parse_money("$5.00"), 5.0);
        assert_eq!(parse_money("€ 5,00"), 5.0);
        assert_eq!(parse_money("¥1,000"), 1000.0);
        assert_eq!(parse_money("$1,234.56"), 1234.56);
        assert_eq!(parse_money("MX$50"), 50.0);
        assert_eq!(parse_money(""), 0.0);
    }
}

//! Alertas importadas: donaciones de Streamlabs y propinas de StreamElements (`app/alert_sources.py`).
//!
//! Solo se importan donaciones: los follows, subs y demás ya los lee cada plataforma. Los tokens quedan
//! cifrados en `alert_sources.json`, fuera de los ajustes y de las copias de seguridad.

use crate::sync::LockExt;
use crate::alerts::AlertInput;
use crate::bus::Bus;
use crate::events::HubEvent;
use crate::kick_account::encode;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

pub const SOURCES: [(&str, &str); 2] = [("streamlabs", "Streamlabs"), ("streamelements", "StreamElements")];
const STREAMLABS_URL: &str = "wss://sockets.streamlabs.com/socket.io/?EIO=3&transport=websocket&token=";
const STREAMELEMENTS_URL: &str = "wss://astro.streamelements.com/";
const FILE: &str = "alert_sources.json";
const SEEN: usize = 200;

/// Una donación lista para mostrar.
#[derive(Debug, Clone, PartialEq)]
pub struct Donation {
    pub source: &'static str,
    pub username: String,
    pub amount: f64,
    pub amount_text: String,
    pub message: String,
    pub id: String,
}

impl Donation {
    pub fn alert(&self) -> AlertInput {
        AlertInput {
            kind: "donation",
            platform: self.source,
            username: self.username.clone(),
            amount: Some(self.amount),
            amount_text: self.amount_text.clone(),
            title: format!("¡Donó {}!", self.amount_text),
            message: self.message.clone(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone)]
pub enum SourceOrder {
    /// Guarda el token y conecta; vacío: desconecta y lo olvida.
    SetToken(&'static str, String),
    Test(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SourceEvent {
    /// Fuente, estado («ok», «warn», «error» o «idle»), texto y si tiene token guardado.
    Status(&'static str, &'static str, String, bool),
    Donation(Donation),
}

/// 4.2, "USD" -> "USD 4.20" (sin decimales si es un número redondo).
pub fn money(amount: f64, currency: &str) -> String {
    let text = if amount.fract() == 0.0 { format!("{amount:.0}") } else { format!("{amount:.2}") };
    format!("{currency} {text}").trim().to_string()
}

fn number(value: &Value) -> f64 {
    value.as_f64().or_else(|| value.as_str().and_then(|s| s.trim().parse().ok())).filter(|n: &f64| n.is_finite()).unwrap_or(0.0)
}

fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

struct Fields<'a> {
    user: &'a Value,
    amount: &'a Value,
    currency: &'a Value,
    message: &'a Value,
    shown: &'a Value,
    id: &'a Value,
}

fn donation(source: &'static str, f: Fields) -> Donation {
    let value = number(f.amount);
    let shown = Some(text(f.shown)).filter(|t| !t.is_empty()).unwrap_or_else(|| money(value, &text(f.currency)));
    let event = text(f.id);
    Donation {
        source,
        username: Some(text(f.user)).filter(|u| !u.is_empty()).unwrap_or_else(|| "Alguien".to_string()),
        amount: value,
        amount_text: shown,
        message: text(f.message),
        id: if event.is_empty() { String::new() } else { format!("{source}:{event}") },
    }
}

fn first<'a>(item: &'a Value, keys: &[&str]) -> &'a Value {
    keys.iter().map(|k| &item[*k]).find(|v| !v.is_null() && v.as_str() != Some("")).unwrap_or(&Value::Null)
}

/// El objeto de un `event` de Streamlabs -> donaciones (las demás alertas se ignoran).
pub fn parse_streamlabs(payload: &Value) -> Vec<Donation> {
    if payload["type"] != "donation" {
        return Vec::new();
    }
    let items = payload["message"].as_array().map_or(&[][..], Vec::as_slice);
    items
        .iter()
        .filter(|item| item.is_object())
        .map(|item| {
            let id = first(item, &["id", "_id"]);
            let id = if id.is_null() { &payload["event_id"] } else { id };
            let fields = Fields { user: first(item, &["name", "from"]), amount: &item["amount"], currency: &item["currency"], message: &item["message"], shown: first(item, &["formatted_amount", "formattedAmount"]), id };
            donation("streamlabs", fields)
        })
        .collect()
}

/// Un mensaje de Astro -> la propina (si es del tema `channel.tips` y se cobró).
pub fn parse_streamelements(message: &Value) -> Vec<Donation> {
    if message["type"] != "message" || message["topic"] != "channel.tips" {
        return Vec::new();
    }
    let data = &message["data"];
    let tip = &data["donation"];
    let charged = data["status"].is_null() || data["status"] == "success";
    if !charged || !tip.is_object() {
        return Vec::new();
    }
    let id = if data["_id"].is_null() { &message["id"] } else { &data["_id"] };
    vec![donation("streamelements", Fields { user: &tip["user"]["username"], amount: &tip["amount"], currency: &tip["currency"], message: &tip["message"], shown: &Value::Null, id })]
}

/// Lo que dice un paquete de Engine.IO 3.
#[derive(Debug, PartialEq)]
pub enum Packet {
    Open(f64),
    Connected,
    Rejected,
    Event(Vec<Donation>),
    Other,
}

pub fn parse_packet(raw: &str) -> Packet {
    if let Some(rest) = raw.strip_prefix("42") {
        let parsed: Value = serde_json::from_str(rest).unwrap_or_default();
        return if parsed[0] == "event" { Packet::Event(parse_streamlabs(&parsed[1])) } else { Packet::Other };
    }
    if raw.starts_with("40") {
        return Packet::Connected;
    }
    if raw.starts_with("44") {
        return Packet::Rejected;
    }
    if let Some(rest) = raw.strip_prefix('0') {
        let parsed: Value = serde_json::from_str(rest).unwrap_or_default();
        return Packet::Open((parsed["pingInterval"].as_f64().unwrap_or(25_000.0) / 1000.0).max(5.0));
    }
    Packet::Other
}

/// Al reconectar pueden repetir la última: no se muestra dos veces.
#[derive(Debug, Default)]
pub struct Seen(VecDeque<String>);

impl Seen {
    pub fn is_new(&mut self, id: &str) -> bool {
        if id.is_empty() {
            return true;
        }
        if self.0.iter().any(|seen| seen == id) {
            return false;
        }
        self.0.push_back(id.to_string());
        while self.0.len() > SEEN {
            self.0.pop_front();
        }
        true
    }
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

fn load(dir: &Path) -> HashMap<String, String> {
    serde_json::from_value(crate::secret::load_json(&path(dir))).unwrap_or_default()
}

fn publish(bus: &Bus, seen: &Mutex<Seen>, found: Vec<Donation>) {
    for item in found {
        if seen.locked().is_new(&item.id) {
            bus.alert(item.alert(), true);
            bus.send_app(HubEvent::AlertSource(SourceEvent::Donation(item)));
        }
    }
}

type Status<'a> = &'a (dyn Fn(&'static str, String) + Send + Sync);

/// Atiende Streamlabs hasta que se corta. `Ok(Some(texto))`: el token fue rechazado.
async fn streamlabs(token: &str, bus: &Bus, seen: &Mutex<Seen>, status: Status<'_>) -> Result<Option<String>, String> {
    let (socket, _) = tokio_tungstenite::connect_async(format!("{STREAMLABS_URL}{}", encode(token))).await.map_err(|e| e.to_string())?;
    let (mut tx, mut rx) = socket.split();
    let mut ping = tokio::time::interval(Duration::from_secs(25));
    ping.tick().await;
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            _ = ping.tick() => {
                if heard.elapsed() > SILENCE {
                    return Err("dejó de responder".to_string());
                }
                tx.send(Message::text("2")).await.map_err(|e| e.to_string())?;
            }
            frame = rx.next() => { heard = Instant::now(); match frame {
                Some(Ok(Message::Text(raw))) => match parse_packet(raw.as_str()) {
                    Packet::Open(seconds) => {
                        ping = tokio::time::interval(Duration::from_secs_f64(seconds));
                        ping.tick().await;
                    }
                    Packet::Connected => status("ok", "Conectado".to_string()),
                    Packet::Rejected => return Ok(Some("Streamlabs rechazó el token: copialo de nuevo.".to_string())),
                    Packet::Event(found) => publish(bus, seen, found),
                    Packet::Other => {}
                },
                Some(Ok(Message::Close(_))) | None => return Err("se cortó".to_string()),
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e.to_string()),
            } }
        }
    }
}

/// Sin nada en este tiempo, la conexión se da por muerta (contestan cada ping).
const SILENCE: Duration = Duration::from_secs(80);

/// Atiende StreamElements hasta que se corta.
async fn streamelements(token: &str, bus: &Bus, seen: &Mutex<Seen>, status: Status<'_>) -> Result<Option<String>, String> {
    let (socket, _) = tokio_tungstenite::connect_async(STREAMELEMENTS_URL).await.map_err(|e| e.to_string())?;
    let (mut tx, mut rx) = socket.split();
    let subscribe = json!({ "type": "subscribe", "nonce": "tips", "data": { "topic": "channel.tips", "token": token, "token_type": "jwt" } });
    tx.send(Message::text(subscribe.to_string())).await.map_err(|e| e.to_string())?;
    let mut ping = tokio::time::interval(Duration::from_secs(30));
    ping.tick().await;
    let mut heard = Instant::now();
    loop {
        let frame = tokio::select! {
            _ = ping.tick() => {
                // Una conexión muerta (wifi, suspensión) no avisa: se nota porque no contesta
                if heard.elapsed() > SILENCE {
                    return Err("dejó de responder".to_string());
                }
                tx.send(Message::Ping(Default::default())).await.map_err(|e| e.to_string())?;
                continue;
            }
            frame = rx.next() => match frame {
                Some(frame) => frame,
                None => break,
            },
        };
        heard = Instant::now();
        match frame.map_err(|e| e.to_string())? {
            Message::Text(raw) => {
                let Ok(message) = serde_json::from_str::<Value>(raw.as_str()) else { continue };
                if message["type"] == "response" {
                    let error = &message["error"];
                    if !error.is_null() && error.as_str() != Some("") {
                        return Ok(Some("StreamElements rechazó el token: copiá de nuevo el JWT.".to_string()));
                    }
                    status("ok", "Conectado".to_string());
                }
                publish(bus, seen, parse_streamelements(&message));
            }
            Message::Ping(payload) => tx.send(Message::Pong(payload)).await.map_err(|e| e.to_string())?,
            Message::Close(_) => break,
            _ => {}
        }
    }
    Err("se cortó".to_string())
}

fn worker(source: &'static str, token: String, bus: Bus, seen: Arc<Mutex<Seen>>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let notify = bus.clone();
        let connected = AtomicBool::new(false);
        let status = |state: &'static str, content: String| {
            if state == "ok" {
                connected.store(true, Ordering::Relaxed);
            }
            notify.send_app(HubEvent::AlertSource(SourceEvent::Status(source, state, content, true)));
        };
        let mut delay = 5;
        loop {
            status("idle", "Conectando…".to_string());
            let result = if source == "streamlabs" { streamlabs(&token, &bus, &seen, &status).await } else { streamelements(&token, &bus, &seen, &status).await };
            if connected.swap(false, Ordering::Relaxed) {
                delay = 5;
            }
            match result {
                Ok(Some(rejected)) => {
                    status("error", rejected);
                    return;
                }
                Ok(None) => delay = 5,
                Err(e) => {
                    let short: String = e.chars().take(90).collect();
                    status("warn", format!("Sin conexión ({short}). Reintenta en {delay} s."));
                }
            }
            tokio::time::sleep(Duration::from_secs(delay)).await;
            delay = (delay * 2).min(120);
        }
    })
}

/// Arranca las fuentes con token guardado y atiende las órdenes de la ventana.
pub fn spawn(dir: PathBuf, bus: Bus) -> UnboundedSender<SourceOrder> {
    let (orders, mut incoming) = unbounded_channel::<SourceOrder>();
    tokio::spawn(async move {
        let mut tokens = load(&dir);
        let seen = Arc::new(Mutex::new(Seen::default()));
        let mut workers: HashMap<&'static str, JoinHandle<()>> = HashMap::new();
        for (source, _) in SOURCES {
            match tokens.get(source) {
                Some(token) if !token.is_empty() => {
                    workers.insert(source, worker(source, token.clone(), bus.clone(), seen.clone()));
                }
                _ => bus.send_app(HubEvent::AlertSource(SourceEvent::Status(source, "idle", "Desconectado".to_string(), false))),
            }
        }
        while let Some(order) = incoming.recv().await {
            match order {
                SourceOrder::Test(source) => {
                    let sample = Donation { source, username: "UsuarioDePrueba".to_string(), amount: 5.0, amount_text: money(5.0, "USD"), message: "¡Gracias por el stream!".to_string(), id: String::new() };
                    bus.alert(AlertInput { test: true, ..sample.alert() }, true);
                    bus.send_app(HubEvent::AlertSource(SourceEvent::Donation(sample)));
                }
                SourceOrder::SetToken(source, token) => {
                    if let Some(task) = workers.remove(source) {
                        task.abort();
                    }
                    let token: String = token.split_whitespace().collect();
                    if token.is_empty() {
                        tokens.remove(source);
                        bus.send_app(HubEvent::AlertSource(SourceEvent::Status(source, "idle", "Desconectado".to_string(), false)));
                    } else {
                        tokens.insert(source.to_string(), token.clone());
                        workers.insert(source, worker(source, token, bus.clone(), seen.clone()));
                    }
                    let saved = serde_json::to_value(&tokens).unwrap_or_default();
                    if let Err(e) = crate::secret::save_json(&path(&dir), &saved) {
                        bus.log(format!("× [Alertas] {e}"));
                    }
                }
            }
        }
    });
    orders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_monto_se_escribe_como_en_la_app_original() {
        assert_eq!(money(4.2, "USD"), "USD 4.20");
        assert_eq!(money(5.0, "ARS"), "ARS 5");
        assert_eq!(money(5.0, ""), "5");
    }

    #[test]
    fn lee_las_donaciones_de_streamlabs() {
        let payload = json!({ "type": "donation", "event_id": "ev1", "message": [
            { "name": "Ana", "amount": "4.20", "currency": "USD", "message": "hola", "_id": "abc" },
            { "from": "Beto", "amount": 10, "currency": "ARS", "formatted_amount": "$10" }
        ]});
        let found = parse_streamlabs(&payload);
        assert_eq!((found[0].username.as_str(), found[0].amount_text.as_str(), found[0].id.as_str()), ("Ana", "USD 4.20", "streamlabs:abc"));
        assert_eq!((found[1].username.as_str(), found[1].amount_text.as_str(), found[1].id.as_str()), ("Beto", "$10", "streamlabs:ev1"));
        assert!(parse_streamlabs(&json!({ "type": "follow", "message": [{ "name": "x" }] })).is_empty());
    }

    #[test]
    fn lee_las_propinas_de_streamelements() {
        let tip = json!({ "type": "message", "topic": "channel.tips", "id": "m1", "data": { "status": "success", "_id": "t1", "donation": { "user": { "username": "Ana" }, "amount": 3, "currency": "EUR", "message": "dale" } } });
        let found = parse_streamelements(&tip);
        assert_eq!((found[0].amount_text.as_str(), found[0].id.as_str()), ("EUR 3", "streamelements:t1"));
        let failed = json!({ "type": "message", "topic": "channel.tips", "data": { "status": "failed", "donation": { "amount": 3 } } });
        assert!(parse_streamelements(&failed).is_empty());
        assert!(parse_streamelements(&json!({ "type": "response" })).is_empty());
    }

    #[test]
    fn entiende_los_paquetes_de_engine_io() {
        assert_eq!(parse_packet(r#"0{"pingInterval":10000}"#), Packet::Open(10.0));
        assert_eq!(parse_packet(r#"0{"pingInterval":1000}"#), Packet::Open(5.0));
        assert_eq!(parse_packet("40"), Packet::Connected);
        assert_eq!(parse_packet(r#"44{"message":"no"}"#), Packet::Rejected);
        assert_eq!(parse_packet("3"), Packet::Other);
        let event = r#"42["event",{"type":"donation","message":[{"name":"Ana","amount":1,"currency":"USD"}]}]"#;
        assert!(matches!(parse_packet(event), Packet::Event(found) if found.len() == 1));
    }

    #[test]
    fn la_misma_donacion_no_entra_dos_veces() {
        let mut seen = Seen::default();
        assert!(seen.is_new("a") && !seen.is_new("a") && seen.is_new("") && seen.is_new(""));
        (0..SEEN).for_each(|n| {
            seen.is_new(&n.to_string());
        });
        assert!(seen.is_new("a"));
    }

    #[test]
    fn la_alerta_sale_como_donacion() {
        let found = parse_streamlabs(&json!({ "type": "donation", "message": [{ "name": "Ana", "amount": 2, "currency": "USD" }] }));
        let alert = found[0].alert();
        assert_eq!((alert.kind, alert.platform, alert.title.as_str()), ("donation", "streamlabs", "¡Donó USD 2!"));
    }
}

//! La cuenta de Kick para escribir y moderar (`app/kick_api.py` y `app/kick_relay_client.py`), y el chat
//! por el relay oficial (`backend/kick_relay.js` y `backend/kick_official.js`).
//!
//! Dos formas de conectar: el relay (un botón, si está publicado) o una app propia de Kick con OAuth y
//! PKCE. Si hay sesión en el relay se usa esa. Todo queda cifrado en `kick_account.json`, fuera de las
//! copias de seguridad.

use crate::alerts::AlertInput;
use crate::bus::Bus;
use crate::events::{string_to_color, ChatMessage, Reply, HubEvent, Platform};
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::{self, Message};

pub const REDIRECT_PORT: u16 = 38475;
pub const REDIRECT: &str = "http://localhost:38475";
pub const MAX_MESSAGE: usize = 500;
const SCOPES: &str = "user:read chat:write moderation:ban";
const AUTH_URL: &str = "https://id.kick.com/oauth/authorize";
const TOKEN_URL: &str = "https://id.kick.com/oauth/token";
const API: &str = "https://api.kick.com/public/v1";
const FILE: &str = "kick_account.json";
/// La dirección del relay publicado (repo RelayOficial). Se puede pisar con `kick_relay.url` en los ajustes.
pub const RELAY_URL: &str = "https://relay-oficial.tizianob.workers.dev";
const LOGIN_SECONDS: u64 = 300;
/// Pedidos de la sesión al relay después de la vuelta del navegador, uno cada 2 segundos.
const CLAIM_TRIES: u32 = 15;
const GIFT_WINDOW: f64 = 15.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AccountData {
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
    pub name: String,
    pub relay_session: String,
    pub relay_name: String,
}

/// Lo que la ventana necesita saber. Nunca lleva claves.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AccountState {
    pub client_id: String,
    pub has_secret: bool,
    pub own_connected: bool,
    pub own_name: String,
    pub relay_available: bool,
    pub relay_connected: bool,
    pub relay_name: String,
}

impl AccountState {
    /// Hay alguna cuenta con la que escribir.
    pub fn connected(&self) -> bool {
        self.relay_connected || self.own_connected
    }
}

#[derive(Debug, Clone)]
pub enum AccountOrder {
    Connect { client_id: String, client_secret: String },
    Disconnect,
    RelayLogin,
    RelayLogout,
    Send(String),
    /// Una respuesta automática de un bot: si no hay cuenta conectada, se descarta.
    Say(String),
    Ban { user: Value, name: String, minutes: Option<u32> },
    Unban { user: Value, name: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum AccountEvent {
    State(AccountState),
    Own(Result<String, String>),
    Relay(Result<String, String>),
    Sent(Result<(), String>),
    Moderated(Result<String, String>),
}

fn account_path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

pub fn load(dir: &Path) -> AccountData {
    serde_json::from_value(crate::secret::load_json(&account_path(dir))).unwrap_or_default()
}

fn relay_base(url: &str) -> String {
    let url = if url.trim().is_empty() { RELAY_URL } else { url.trim() };
    url.trim_end_matches('/').to_string()
}

/// (dirección, sesión) si el chat tiene que llegar por el relay.
pub fn relay_session(dir: &Path, url: &str) -> Option<(String, String)> {
    let base = relay_base(url);
    let session = load(dir).relay_session;
    (!base.is_empty() && !session.is_empty()).then_some((base, session))
}

/// Codifica un valor para una URL o un formulario.
pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        match (hex, bytes[i]) {
            (Some(value), _) => {
                out.push(value);
                i += 3;
            }
            (None, b'+') => {
                out.push(b' ');
                i += 1;
            }
            (None, other) => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn form(fields: &[(&str, &str)]) -> String {
    fields.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&")
}

/// El desafío PKCE de un verificador.
pub fn challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub(crate) fn random_token() -> String {
    let bytes: [u8; 32] = rand::random();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn auth_url(client_id: &str, state: &str, verifier: &str) -> String {
    let query = form(&[
        ("client_id", client_id),
        ("redirect_uri", REDIRECT),
        ("response_type", "code"),
        ("scope", SCOPES),
        ("state", state),
        ("code_challenge", &challenge(verifier)),
        ("code_challenge_method", "S256"),
    ]);
    format!("{AUTH_URL}?{query}")
}

/// `GET /?code=..&state=.. HTTP/1.1` -> (code, state, error).
pub fn parse_callback(request: &str) -> Option<(String, String, String)> {
    let target = request.lines().next()?.split_whitespace().nth(1)?;
    let query = target.split_once('?')?.1;
    let value = |key: &str| query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| decode(v))).unwrap_or_default();
    Some((value("code"), value("state"), value("error")))
}

/// Como lo manda Kick: sin saltos ni espacios de más y sin pasarse del largo.
pub fn clean_message(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_MESSAGE).collect()
}

fn id_number(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
}

pub fn ban_body(broadcaster: i64, user: i64, minutes: Option<u32>) -> Value {
    let mut body = json!({ "broadcaster_user_id": broadcaster, "user_id": user });
    if let Some(minutes) = minutes.filter(|m| *m > 0) {
        body["duration"] = minutes.clamp(1, 10_080).into();
    }
    body
}

fn http_error(status: u16, message: &str) -> String {
    let why = match status {
        401 => "el permiso venció: volvé a conectar la cuenta",
        403 => "esa cuenta no tiene permiso para hacerlo en este canal",
        404 => "no se encontró el canal o el usuario",
        429 => "demasiados pedidos seguidos: esperá un momento",
        _ if message.is_empty() => "error",
        _ => message,
    };
    format!("Kick respondió {status}: {why}.")
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

struct Shared {
    dir: PathBuf,
    data: AccountData,
    access: (String, f64),
    relay_url: String,
    http: reqwest::Client,
    bus: Bus,
    relay_changed: UnboundedSender<Option<(String, String)>>,
}

type Handle = Arc<Mutex<Shared>>;

impl Shared {
    fn state(&self) -> AccountState {
        let available = !self.relay_url.is_empty();
        AccountState {
            client_id: self.data.client_id.clone(),
            has_secret: !self.data.client_secret.is_empty(),
            own_connected: !self.data.client_id.is_empty() && !self.data.client_secret.is_empty() && !self.data.refresh_token.is_empty(),
            own_name: self.data.name.clone(),
            relay_available: available,
            relay_connected: available && !self.data.relay_session.is_empty(),
            relay_name: self.data.relay_name.clone(),
        }
    }

    fn save(&self) {
        let saved = serde_json::to_value(&self.data).map_err(|e| e.to_string()).and_then(|value| crate::secret::save_json(&account_path(&self.dir), &value));
        if let Err(e) = saved {
            self.bus.log(format!("× [Kick] {e}"));
        }
    }

    fn announce(&self) {
        self.bus.send_app(HubEvent::KickAccount(AccountEvent::State(self.state())));
    }
}

fn emit(bus: &Bus, event: AccountEvent) {
    bus.send_app(HubEvent::KickAccount(event));
}

async fn token_request(handle: &Handle, fields: &[(&str, &str)]) -> Result<Value, String> {
    let (http, id, secret) = {
        let shared = handle.lock().await;
        (shared.http.clone(), shared.data.client_id.clone(), shared.data.client_secret.clone())
    };
    let mut all = fields.to_vec();
    all.extend([("client_id", id.as_str()), ("client_secret", secret.as_str())]);
    let response = http
        .post(TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form(&all))
        .send()
        .await
        .map_err(|e| format!("No se pudo hablar con Kick: {e}"))?;
    let status = response.status().as_u16();
    let parsed: Value = response.json().await.unwrap_or_default();
    if status == 200 {
        return Ok(parsed);
    }
    let refreshing = fields.iter().any(|(k, v)| *k == "grant_type" && *v == "refresh_token");
    if refreshing && matches!(status, 400 | 401) {
        let mut shared = handle.lock().await;
        shared.data.refresh_token.clear();
        shared.save();
        shared.announce();
        return Err("Kick venció el permiso: volvé a conectar la cuenta.".to_string());
    }
    Err(format!("Kick rechazó la conexión ({status}): revisá el Client ID, el Secret y la Redirect URL."))
}

async fn store_tokens(handle: &Handle, tokens: &Value) -> String {
    let access = tokens["access_token"].as_str().unwrap_or("").to_string();
    let mut shared = handle.lock().await;
    if let Some(refresh) = tokens["refresh_token"].as_str().filter(|t| !t.is_empty()) {
        shared.data.refresh_token = refresh.to_string();
    }
    shared.access = (access.clone(), now() + tokens["expires_in"].as_f64().unwrap_or(0.0) - 60.0);
    shared.save();
    access
}

/// Renovar de a uno: Kick puede cambiar el permiso en cada renovación, y un segundo pedido con el viejo lo daría por vencido.
static RENEWING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn access_token(handle: &Handle, force: bool) -> Result<String, String> {
    let before = handle.lock().await.access.0.clone();
    let _turn = RENEWING.lock().await;
    let refresh = {
        let shared = handle.lock().await;
        // Si otro pedido lo renovó mientras se esperaba el turno, ya sirve
        let fresh = !force || shared.access.0 != before;
        if fresh && !shared.access.0.is_empty() && now() < shared.access.1 {
            return Ok(shared.access.0.clone());
        }
        shared.data.refresh_token.clone()
    };
    if refresh.is_empty() {
        return Err("No hay ninguna cuenta de Kick conectada.".to_string());
    }
    let tokens = token_request(handle, &[("grant_type", "refresh_token"), ("refresh_token", &refresh)]).await?;
    Ok(store_tokens(handle, &tokens).await)
}

/// Un pedido a la API oficial con la app propia (si el permiso venció, lo renueva una vez).
async fn own_call(handle: &Handle, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let http = handle.lock().await.http.clone();
    let url = format!("{API}{path}");
    let mut last = (0, Value::Null);
    for force in [false, true] {
        let token = access_token(handle, force).await?;
        let mut request = http.request(method.clone(), &url).bearer_auth(token).header("Accept", "application/json");
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(|e| format!("No se pudo hablar con Kick: {e}"))?;
        let status = response.status().as_u16();
        last = (status, response.json().await.unwrap_or_default());
        if status != 401 {
            break;
        }
    }
    let (status, parsed) = last;
    if status >= 300 {
        return Err(http_error(status, parsed["message"].as_str().unwrap_or("")));
    }
    Ok(parsed["data"].clone())
}

async fn relay_post(handle: &Handle, path: &str, payload: &Value, session: &str) -> Result<Value, String> {
    let (http, base) = {
        let shared = handle.lock().await;
        (shared.http.clone(), shared.relay_url.clone())
    };
    let response = http
        .post(format!("{base}{path}"))
        .bearer_auth(session)
        .json(payload)
        .send()
        .await
        .map_err(|e| format!("No se pudo hablar con el relay de Kick: {e}"))?;
    if response.status().as_u16() == 401 {
        return Err("La sesión de Kick venció: volvé a conectar.".to_string());
    }
    response.json().await.map_err(|e| format!("El relay respondió algo ilegible: {e}"))
}

/// Un pedido a Kick con la cuenta activa: el relay si hay sesión; si no, la app propia.
async fn api(handle: &Handle, method: reqwest::Method, path: &str, body: Value) -> Result<Value, String> {
    let session = {
        let shared = handle.lock().await;
        shared.state().relay_connected.then(|| shared.data.relay_session.clone())
    };
    let Some(session) = session else {
        return own_call(handle, method, path, Some(&body)).await;
    };
    let payload = json!({ "method": method.as_str(), "path": format!("/public/v1{path}"), "body": body });
    let result = relay_post(handle, "/kick", &payload, &session).await?;
    if result["ok"].as_bool() != Some(true) {
        return Err(format!("Kick no lo aceptó: {}.", result["error"].as_str().unwrap_or("error")));
    }
    Ok(result["data"].clone())
}

async fn broadcaster(handle: &Handle) -> Result<i64, String> {
    let status = handle.lock().await.bus.status();
    status.kick_user_id.as_ref().and_then(id_number).ok_or_else(|| "Todavía no se conectó el chat de Kick (falta el canal).".to_string())
}

async fn send(handle: &Handle, text: &str) -> Result<(), String> {
    let text = clean_message(text);
    if text.is_empty() {
        return Err("El mensaje está vacío.".to_string());
    }
    let id = broadcaster(handle).await?;
    let data = api(handle, reqwest::Method::POST, "/chat", json!({ "type": "user", "content": text, "broadcaster_user_id": id })).await?;
    if data["is_sent"].as_bool() == Some(false) {
        return Err("Kick no envió el mensaje.".to_string());
    }
    Ok(())
}

async fn moderate(handle: &Handle, method: reqwest::Method, user: &Value, minutes: Option<u32>) -> Result<(), String> {
    let id = broadcaster(handle).await?;
    let user = id_number(user).ok_or("Falta el usuario.")?;
    api(handle, method, "/moderation/bans", ban_body(id, user, minutes)).await.map(|_| ())
}

pub(crate) fn open_browser(url: &str) {
    let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
}

/// Espera la vuelta del navegador en el puerto local. Devuelve el código.
pub(crate) async fn wait_callback(listener: tokio::net::TcpListener, state: &str) -> Result<String, String> {
    let wait = async {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { continue };
            let mut buffer = vec![0u8; 4096];
            // El navegador puede abrir una conexión de más y no mandar nada
            let read = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buffer)).await.map_or(0, |r| r.unwrap_or(0));
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            let Some((code, _, error)) = parse_callback(&request).filter(|(_, got, _)| got == state) else {
                let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                continue;
            };
            let page = if code.is_empty() { "<h2>No se dio el permiso.</h2><p>Podés cerrar esta pestaña.</p>" } else { "<h2>Listo.</h2><p>Ya podés cerrar esta pestaña y volver a Streamer Hub.</p>" };
            let body = format!("<html><body style='font-family:sans-serif;margin:3em'>{page}</body></html>");
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(body.as_bytes()).await;
            return if !code.is_empty() {
                Ok(code)
            } else if error.is_empty() {
                Err("No se dio el permiso.".to_string())
            } else {
                Err(format!("No se dio el permiso ({error})."))
            };
        }
    };
    tokio::time::timeout(Duration::from_secs(LOGIN_SECONDS), wait).await.map_err(|_| "Se terminó el tiempo para dar el permiso.".to_string())?
}

async fn connect_own(handle: &Handle, client_id: String, client_secret: String) -> Result<String, String> {
    let (client_id, client_secret) = (client_id.trim().to_string(), client_secret.trim().to_string());
    {
        let mut shared = handle.lock().await;
        if client_id != shared.data.client_id {
            // Otra app: la cuenta conectada ya no sirve
            shared.data.refresh_token.clear();
            shared.data.name.clear();
            shared.data.client_secret.clear();
            shared.access = (String::new(), 0.0);
        }
        shared.data.client_id = client_id;
        if !client_secret.is_empty() {
            shared.data.client_secret = client_secret;
        }
        if shared.data.client_id.is_empty() || shared.data.client_secret.is_empty() {
            return Err("Faltan el Client ID o el Client Secret de tu app de Kick.".to_string());
        }
        shared.save();
    }
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", REDIRECT_PORT))
        .await
        .map_err(|_| format!("El puerto {REDIRECT_PORT} está ocupado por otro programa: cerralo y probá de nuevo."))?;
    let (verifier, state) = (random_token(), random_token());
    let id = handle.lock().await.data.client_id.clone();
    open_browser(&auth_url(&id, &state, &verifier));
    let code = wait_callback(listener, &state).await?;
    let tokens = token_request(handle, &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", REDIRECT), ("code_verifier", &verifier)]).await?;
    store_tokens(handle, &tokens).await;
    if handle.lock().await.data.refresh_token.is_empty() {
        return Err("Kick no devolvió un permiso duradero: probá conectar de nuevo.".to_string());
    }
    let users = own_call(handle, reqwest::Method::GET, "/users", None).await.unwrap_or_default();
    let name = users[0]["name"].as_str().unwrap_or("").to_string();
    let mut shared = handle.lock().await;
    shared.data.name = name.clone();
    shared.save();
    Ok(name)
}

async fn relay_login(handle: &Handle) -> Result<String, String> {
    let (http, base) = {
        let shared = handle.lock().await;
        (shared.http.clone(), shared.relay_url.clone())
    };
    if base.is_empty() {
        return Err("El relay de Kick todavía no está publicado.".to_string());
    }
    // El relay manda el navegador a este puerto con un código: sin él no entrega la sesión
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let pair = random_token();
    open_browser(&format!("{base}/login?pair={pair}&puerto={port}"));
    let code = wait_callback(listener, &pair).await?;
    let claim = format!("{base}/pair/{pair}?code={}", encode(&code));
    // El relay guarda el resultado en KV, que puede tardar unos segundos en verse
    for _ in 0..CLAIM_TRIES {
        if let Ok(response) = http.get(&claim).send().await {
            let result: Value = response.json().await.unwrap_or_default();
            if result["ok"].as_bool() == Some(true) {
                let session = result["session"].as_str().unwrap_or("").to_string();
                let name = result["user"]["name"].as_str().unwrap_or("").to_string();
                let mut shared = handle.lock().await;
                shared.data.relay_session = session.clone();
                shared.data.relay_name = name.clone();
                shared.save();
                let _ = shared.relay_changed.send(Some((base, session)));
                return Ok(name);
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Err("El relay no entregó la sesión: probá conectar de nuevo.".to_string())
}

async fn relay_logout(handle: &Handle) {
    let session = {
        let mut shared = handle.lock().await;
        let session = std::mem::take(&mut shared.data.relay_session);
        shared.data.relay_name.clear();
        shared.save();
        let _ = shared.relay_changed.send(None);
        session
    };
    if !session.is_empty() {
        // Si el relay ya no la tenía, igual queda cerrada acá
        let _ = relay_post(handle, "/logout", &json!({}), &session).await;
    }
}

async fn run_order(handle: Handle, order: AccountOrder) {
    let bus = handle.lock().await.bus.clone();
    match order {
        AccountOrder::Connect { client_id, client_secret } => {
            let result = connect_own(&handle, client_id, client_secret).await;
            emit(&bus, AccountEvent::Own(result));
        }
        AccountOrder::Disconnect => {
            let mut shared = handle.lock().await;
            shared.data.refresh_token.clear();
            shared.data.name.clear();
            shared.access = (String::new(), 0.0);
            shared.save();
        }
        AccountOrder::RelayLogin => {
            let result = relay_login(&handle).await;
            emit(&bus, AccountEvent::Relay(result));
        }
        AccountOrder::RelayLogout => relay_logout(&handle).await,
        AccountOrder::Send(text) => {
            let result = send(&handle, &text).await;
            emit(&bus, AccountEvent::Sent(result));
        }
        AccountOrder::Say(text) => {
            let connected = handle.lock().await.state().connected();
            if connected {
                if let Err(e) = send(&handle, &text).await {
                    bus.log(format!("△ [Kick] No se pudo responder en el chat: {e}"));
                }
            }
        }
        AccountOrder::Ban { user, name, minutes } => {
            let done = match minutes {
                Some(m) => format!("{name} suspendido por {m} min."),
                None => format!("{name} baneado."),
            };
            let result = moderate(&handle, reqwest::Method::POST, &user, minutes).await.map(|()| done);
            emit(&bus, AccountEvent::Moderated(result));
        }
        AccountOrder::Unban { user, name } => {
            let result = moderate(&handle, reqwest::Method::DELETE, &user, None).await.map(|()| format!("A {name} se le quitó el ban."));
            emit(&bus, AccountEvent::Moderated(result));
        }
    }
    handle.lock().await.announce();
}

/// Arranca el servicio. `relay_changed` avisa cuándo el chat tiene que pasar al relay o volver a Pusher.
pub fn spawn(dir: PathBuf, relay_url: &str, bus: Bus, relay_changed: UnboundedSender<Option<(String, String)>>) -> UnboundedSender<AccountOrder> {
    let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().expect("cliente HTTP");
    let data = load(&dir);
    let handle = Arc::new(Mutex::new(Shared { dir, data, access: (String::new(), 0.0), relay_url: relay_base(relay_url), http, bus, relay_changed }));
    let (orders, mut incoming) = unbounded_channel::<AccountOrder>();
    tokio::spawn(async move {
        handle.lock().await.announce();
        let mut login: Option<JoinHandle<()>> = None;
        while let Some(order) = incoming.recv().await {
            // Un segundo intento de conectar reemplaza al que quedó esperando al navegador, y le libera el puerto
            if matches!(order, AccountOrder::Connect { .. } | AccountOrder::RelayLogin) {
                if let Some(previous) = login.take() {
                    previous.abort();
                    let _ = previous.await;
                }
                login = Some(tokio::spawn(run_order(handle.clone(), order)));
            } else {
                tokio::spawn(run_order(handle.clone(), order));
            }
        }
    });
    orders
}

/// Traduce los eventos oficiales de Kick a lo que usa el Hub (`kick_official.js`).
#[derive(Debug, Default)]
pub struct Official {
    followed: HashSet<String>,
    gifted: HashMap<String, f64>,
}

#[derive(Debug, Default)]
pub struct Translated {
    pub chat: Option<ChatMessage>,
    pub alerts: Vec<(AlertInput, bool)>,
}

fn name_of(user: &Value) -> String {
    user["username"].as_str().or_else(|| user["channel_slug"].as_str()).unwrap_or("").to_string()
}

impl Official {
    pub fn translate(&mut self, kind: &str, d: &Value, now: f64) -> Translated {
        let mut out = Translated::default();
        let alert = |kind: &'static str, username: String, title: String| AlertInput { kind, platform: "kick", username, title, ..Default::default() };
        match kind {
            "chat.message.sent" => {
                let sender = &d["sender"];
                let username = name_of(sender);
                let color = sender["identity"]["username_color"].as_str().filter(|c| !c.is_empty()).map_or_else(|| string_to_color(&username), str::to_string);
                let badges = sender["identity"]["badges"].as_array().cloned().unwrap_or_default();
                let parent = &d["replies_to"];
                let reply_to = Reply::new(parent["sender"]["username"].as_str(), parent["content"].as_str());
                out.chat = Some(ChatMessage { user_id: sender.get("user_id").cloned(), reply_to, ..ChatMessage::plain(Platform::Kick, username, color, d["content"].as_str().unwrap_or("").to_string(), badges) });
            }
            "channel.followed" => {
                let username = name_of(&d["follower"]);
                if !username.is_empty() && self.followed.insert(username.to_lowercase()) {
                    out.alerts.push((alert("follow", username, "¡Comenzó a seguir en Kick!".to_string()), false));
                }
            }
            "channel.subscription.new" | "channel.subscription.renewal" => {
                let username = name_of(&d["subscriber"]);
                if self.gifted.get(&username.to_lowercase()).is_some_and(|until| *until > now) {
                    return out;
                }
                let months = d["duration"].as_f64().unwrap_or(1.0).max(1.0);
                if kind.ends_with("renewal") || months > 1.0 {
                    out.alerts.push((AlertInput { amount: Some(months), ..alert("resub", username, format!("¡{months} meses de suscripción!")) }, true));
                } else {
                    out.alerts.push((alert("sub", username, "¡Se suscribió en Kick!".to_string()), true));
                }
            }
            "channel.subscription.gifts" => {
                let giftees: Vec<String> = d["giftees"].as_array().into_iter().flatten().map(name_of).filter(|n| !n.is_empty()).collect();
                let count = giftees.len().max(1);
                for giftee in &giftees {
                    self.gifted.insert(giftee.to_lowercase(), now + GIFT_WINDOW);
                }
                self.gifted.retain(|_, until| *until > now);
                let anonymous = d["gifter"]["is_anonymous"].as_bool().unwrap_or(false);
                let gifter = Some(name_of(&d["gifter"])).filter(|n| !anonymous && !n.is_empty()).unwrap_or_else(|| "Anónimo".to_string());
                let title = match giftees.first() {
                    Some(one) if count == 1 => format!("¡Regaló una suscripción a {one}!"),
                    _ => format!("¡Regaló {count} suscripciones a la comunidad!"),
                };
                out.alerts.push((AlertInput { amount: Some(count as f64), ..alert("gift", gifter, title) }, true));
            }
            "kicks.gifted" => {
                let gift = &d["gift"];
                let amount = gift["amount"].as_f64().unwrap_or(1.0).max(1.0);
                let title = gift["name"].as_str().filter(|n| !n.is_empty()).map_or_else(|| format!("¡Envió {amount} KICKs!"), |n| format!("¡Envió {n}!"));
                let message = gift["message"].as_str().unwrap_or("").to_string();
                out.alerts.push((AlertInput { amount: Some(amount), amount_text: format!("{amount} KICKs"), message, ..alert("donation", name_of(&d["sender"]), title) }, true));
            }
            "channel.reward.redemption.updated" if d["status"] == "pending" => {
                let username = name_of(&d["redeemer"]);
                let title = d["reward"]["title"].as_str().unwrap_or("una recompensa").to_string();
                let input = d["user_input"].as_str().unwrap_or("").to_string();
                let message = if input.is_empty() { format!("*Canje: {title}*") } else { input.clone() };
                out.chat = Some(ChatMessage {
                    kind: Some("reward".to_string()),
                    reward_title: Some(title.clone()),
                    user_input: Some(input.clone()),
                    ..ChatMessage::plain(Platform::Kick, username.clone(), string_to_color(&username), message, vec![])
                });
                out.alerts.push((AlertInput { message: input, ..alert("other", username, format!("¡Canjeó {title}!")) }, false));
            }
            _ => {}
        }
        out
    }
}

/// La dirección del WebSocket del relay.
pub fn relay_ws_url(base: &str, session: &str, since: u64) -> String {
    let base = base.trim_end_matches('/').replacen("http", "ws", 1);
    let mut url = format!("{base}/ws?session={}", encode(session));
    if since > 0 {
        url.push_str(&format!("&since={since}"));
    }
    url
}

/// Fallos seguidos del relay antes de leer el chat por la conexión pública (unos 15 segundos).
const RELAY_TRIES: u32 = 3;

/// La lectura pública mientras no hay relay. Se corta al soltarla.
struct Backup(JoinHandle<()>);

impl Drop for Backup {
    fn drop(&mut self) {
        self.0.abort();
    }
}

enum RelayEnd {
    Retry(String),
    Closed(String),
}

async fn relay_run(bus: &Bus, base: &str, session: &str, official: &mut Official, since: &mut u64, delay: &mut Duration, backup: &mut Option<Backup>) -> RelayEnd {
    // Lo que ya se leyó por la conexión pública no se vuelve a pedir: repetiría mensajes y alertas
    if backup.is_some() && bus.status().is_connected(Platform::Kick) {
        *since = chrono::Utc::now().timestamp_millis().unsigned_abs();
    }
    let (socket, _) = match tokio_tungstenite::connect_async(relay_ws_url(base, session, *since)).await {
        Ok(pair) => pair,
        Err(tungstenite::Error::Http(response)) if response.status().as_u16() == 401 => {
            return RelayEnd::Closed("La sesión de Kick ya no vale: volvé a conectar en Chat → Escribir y moderar.".to_string());
        }
        Err(e) => return RelayEnd::Retry(e.to_string()),
    };
    let (mut tx, mut rx) = socket.split();
    *delay = Duration::from_secs(2);
    *backup = None;
    bus.set_platform(Platform::Kick, true, "");
    bus.log("○ [Kick] Conectado por el relay oficial");
    let mut ping = tokio::time::interval(Duration::from_secs(25));
    ping.tick().await;
    loop {
        tokio::select! {
            _ = ping.tick() => {
                if tx.send(Message::text("ping")).await.is_err() {
                    return RelayEnd::Retry("se cortó".to_string());
                }
            }
            frame = rx.next() => match frame {
                Some(Ok(Message::Text(text))) if text.as_str() != "pong" => {
                    let Ok(message) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                    let Some(kind) = message["type"].as_str() else { continue };
                    *since = (*since).max(message["at"].as_u64().unwrap_or(0));
                    if kind == "relay.hello" {
                        let user = message["data"]["user"]["id"].clone();
                        if !user.is_null() {
                            bus.update_status(|st| st.kick_user_id = Some(user));
                        }
                        continue;
                    }
                    let result = official.translate(kind, &message["data"], now());
                    if let Some(chat) = result.chat {
                        bus.chat(chat);
                    }
                    for (alert, in_chat) in result.alerts {
                        bus.alert(alert, in_chat);
                    }
                }
                Some(Ok(Message::Close(frame))) => {
                    let code = frame.map_or(0, |f| u16::from(f.code));
                    if matches!(code, 4001 | 1008) {
                        return RelayEnd::Closed("La sesión de Kick se cerró: volvé a conectar en Chat → Escribir y moderar.".to_string());
                    }
                    return RelayEnd::Retry("se cortó".to_string());
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => return RelayEnd::Retry(e.to_string()),
                None => return RelayEnd::Retry("se cortó".to_string()),
            }
        }
    }
}

/// Chat y eventos de Kick por el relay: reconecta solo y pide lo que pasó mientras estaba cortado. Si el relay no
/// vuelve, mientras tanto lee `channel` por la conexión pública.
pub fn spawn_relay_chat(bus: Bus, base: String, session: String, channel: String) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut official = Official::default();
        let (mut since, mut delay) = (0, Duration::from_secs(2));
        let (mut backup, mut fails) = (None, 0);
        bus.log("※ [Kick] Conectando por el relay oficial");
        loop {
            match relay_run(&bus, &base, &session, &mut official, &mut since, &mut delay, &mut backup).await {
                RelayEnd::Closed(why) => {
                    bus.set_platform(Platform::Kick, false, why.clone());
                    bus.log(format!("× [Kick] {why}"));
                    emit(&bus, AccountEvent::Relay(Err(why)));
                    if channel.is_empty() {
                        return;
                    }
                    // Leer el chat no necesita la sesión: sigue por la conexión pública hasta que se vuelva a conectar
                    bus.log("※ [Kick] Mientras tanto, el chat se lee por la conexión pública");
                    let _backup = backup.unwrap_or_else(|| Backup(crate::kick::spawn(bus.clone(), channel.clone())));
                    return std::future::pending().await;
                }
                // El estado que se muestra es el de la conexión pública
                RelayEnd::Retry(_) if backup.is_some() => {}
                RelayEnd::Retry(why) => {
                    // `delay` vuelve a 2 s solo cuando el relay llegó a conectar
                    fails = if delay == Duration::from_secs(2) { 1 } else { fails + 1 };
                    let secs = delay.as_secs();
                    bus.set_platform(Platform::Kick, false, format!("Sin conexión con el relay de Kick: reintenta en {secs} s."));
                    bus.log(format!("△ [Kick] Relay: {why}"));
                    if fails >= RELAY_TRIES && !channel.is_empty() {
                        bus.log("※ [Kick] El relay no responde: mientras vuelve, el chat se lee por la conexión pública");
                        backup = Some(Backup(crate::kick::spawn(bus.clone(), channel.clone())));
                    }
                }
            }
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(60));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_desafio_pkce_es_el_del_estandar() {
        // Ejemplo del RFC 7636, apéndice B
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn lee_la_vuelta_del_navegador() {
        let (code, state, error) = parse_callback("GET /?code=a%2Fb&state=xyz HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        assert_eq!((code.as_str(), state.as_str(), error.as_str()), ("a/b", "xyz", ""));
        let (code, _, error) = parse_callback("GET /?error=access_denied&state=xyz HTTP/1.1").unwrap();
        assert_eq!((code.as_str(), error.as_str()), ("", "access_denied"));
        assert!(parse_callback("GET /favicon.ico HTTP/1.1").is_none());
    }

    #[tokio::test]
    async fn la_vuelta_ignora_un_state_ajeno() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let waiting = tokio::spawn(async move { wait_callback(listener, "mio").await });
        for (query, status) in [("state=ajeno&code=malo", "400"), ("state=mio&code=bueno", "200")] {
            let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
            stream.write_all(format!("GET /?{query} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).await.unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            assert!(answer.starts_with(&format!("HTTP/1.1 {status}")), "{answer}");
        }
        assert_eq!(waiting.await.unwrap().unwrap(), "bueno");
    }

    #[test]
    fn el_link_de_permiso_lleva_todo_codificado() {
        let url = auth_url("mi app", "st", "ver");
        assert!(url.starts_with("https://id.kick.com/oauth/authorize?client_id=mi%20app&redirect_uri=http%3A%2F%2Flocalhost%3A38475"));
        assert!(url.contains("scope=user%3Aread%20chat%3Awrite%20moderation%3Aban"));
        assert!(url.contains("code_challenge_method=S256"));
    }

    #[test]
    fn el_mensaje_se_limpia_y_se_corta() {
        assert_eq!(clean_message("  hola \n  chat "), "hola chat");
        assert_eq!(clean_message(&"ñ".repeat(600)).chars().count(), MAX_MESSAGE);
    }

    #[test]
    fn la_suspension_tiene_tope_y_el_ban_no_lleva_duracion() {
        assert_eq!(ban_body(1, 2, Some(99_999))["duration"], 10_080);
        assert!(ban_body(1, 2, None).get("duration").is_none());
    }

    #[test]
    fn los_regalados_no_avisan_dos_veces() {
        let mut k = Official::default();
        let gifts = json!({ "gifter": { "username": "ana" }, "giftees": [{ "username": "Beto" }, { "username": "caro" }] });
        let out = k.translate("channel.subscription.gifts", &gifts, 100.0);
        assert_eq!(out.alerts[0].0.title, "¡Regaló 2 suscripciones a la comunidad!");
        let sub = json!({ "subscriber": { "username": "beto" }, "duration": 1 });
        assert!(k.translate("channel.subscription.new", &sub, 105.0).alerts.is_empty());
        assert_eq!(k.translate("channel.subscription.new", &sub, 200.0).alerts[0].0.kind, "sub");
    }

    #[test]
    fn el_mensaje_oficial_trae_el_usuario_para_moderar() {
        let mut k = Official::default();
        let data = json!({ "content": "hola", "sender": { "username": "ana", "user_id": 7, "identity": { "username_color": "#123456", "badges": [{ "type": "vip" }] } } });
        let chat = k.translate("chat.message.sent", &data, 0.0).chat.unwrap();
        assert_eq!((chat.user_id, chat.color.as_str(), chat.badges.len()), (Some(json!(7)), "#123456", 1));
    }

    #[test]
    fn un_follow_repetido_no_vuelve_a_sonar() {
        let mut k = Official::default();
        let data = json!({ "follower": { "username": "Ana" } });
        assert_eq!(k.translate("channel.followed", &data, 0.0).alerts.len(), 1);
        assert!(k.translate("channel.followed", &data, 1.0).alerts.is_empty());
    }

    #[test]
    fn el_canje_solo_avisa_cuando_esta_pendiente() {
        let mut k = Official::default();
        let done = json!({ "status": "accepted", "redeemer": { "username": "ana" } });
        assert!(k.translate("channel.reward.redemption.updated", &done, 0.0).chat.is_none());
        let pending = json!({ "status": "pending", "redeemer": { "username": "ana" }, "reward": { "title": "Hidratarse" } });
        let out = k.translate("channel.reward.redemption.updated", &pending, 0.0);
        assert_eq!(out.chat.unwrap().message, "*Canje: Hidratarse*");
    }

    #[tokio::test]
    async fn el_respaldo_se_corta_al_soltarlo() {
        let (alive, mut watch) = unbounded_channel::<()>();
        let backup = Backup(tokio::spawn(async move {
            let _alive = alive;
            std::future::pending::<()>().await;
        }));
        tokio::task::yield_now().await;
        drop(backup);
        assert!(tokio::time::timeout(Duration::from_secs(5), watch.recv()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn sin_relay_pasa_a_la_conexion_publica() {
        let bus = Bus::new();
        let mut events = bus.subscribe();
        // Un puerto donde no escucha nadie
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let task = Backup(spawn_relay_chat(bus, format!("http://127.0.0.1:{port}"), "x".into(), "canal de prueba".into()));
        let mut fails = 0;
        loop {
            match events.recv().await.unwrap() {
                HubEvent::Log(line) if line.contains("Relay:") => fails += 1,
                HubEvent::Log(line) if line.contains("conexión pública") => break,
                _ => {}
            }
        }
        drop(task);
        assert_eq!(fails, RELAY_TRIES);
    }

    #[test]
    fn la_direccion_del_relay_pasa_a_websocket() {
        assert_eq!(relay_ws_url("https://relay.test/", "abc", 0), "wss://relay.test/ws?session=abc");
        assert_eq!(relay_ws_url("https://relay.test", "abc", 42), "wss://relay.test/ws?session=abc&since=42");
    }
}

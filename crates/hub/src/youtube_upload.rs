//! Subir clips a YouTube con la API oficial (`app/youtube_upload.py`).
//!
//! Hace falta un proyecto propio de Google Cloud con un ID de cliente de tipo «App de escritorio». La
//! autorización queda cifrada en `youtube.json`, fuera de los ajustes y de las copias de seguridad.

use crate::kick_account::{challenge, encode, open_browser, random_token, wait_callback};
use serde_json::{json, Value};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
const API: &str = "https://www.googleapis.com";
const SCOPES: &str = "https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.readonly";
const FILE: &str = "youtube.json";
/// Múltiplo de 256 KB, como pide YouTube.
const CHUNK: usize = 8 * 1024 * 1024;
const CATEGORY_GAMING: &str = "20";
pub const PRIVACY: [(&str, &str); 3] = [("private", "Privado"), ("unlisted", "No listado"), ("public", "Público")];

/// Lo que la ventana necesita saber. Nunca lleva claves.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct YouTubeState {
    pub has_client: bool,
    pub connected: bool,
    pub channel: String,
}

/// El JSON que baja Google Cloud -> (ID, secreto).
pub fn read_client(text: &str) -> Result<(String, String), String> {
    let data: Value = serde_json::from_str(text).map_err(|e| format!("No se pudo leer el archivo: {e}"))?;
    let installed = &data["installed"];
    if !installed.is_object() {
        return Err(if data["web"].is_object() { "Ese ID de cliente es de tipo «Aplicación web»: creá uno de tipo «App de escritorio».".to_string() } else { "No parece el archivo de credenciales de Google Cloud.".to_string() });
    }
    match (installed["client_id"].as_str(), installed["client_secret"].as_str()) {
        (Some(id), Some(secret)) if !id.is_empty() && !secret.is_empty() => Ok((id.to_string(), secret.to_string())),
        _ => Err("Al archivo le falta el ID o el secreto del cliente.".to_string()),
    }
}

/// El texto de un error de la API.
pub fn error_text(status: u16, body: &Value) -> String {
    let error = &body["error"];
    let reason = error["errors"][0]["reason"].as_str().unwrap_or("");
    if matches!(reason, "quotaExceeded" | "uploadLimitExceeded" | "rateLimitExceeded") {
        return "YouTube: se llegó al límite de subidas por hoy.".to_string();
    }
    if status == 401 || error == "invalid_grant" {
        return "YouTube venció el permiso: volvé a conectar la cuenta.".to_string();
    }
    let message = error["message"].as_str().or(error.as_str()).unwrap_or(reason);
    format!("YouTube respondió {status}: {message}")
}

/// Título y descripción de un clip para YouTube.
pub fn video_text(clip: &Value, settings: &Value) -> (String, String) {
    let title = [clip["title"].as_str(), clip["edit"]["title"].as_str(), clip["talk"]["title"].as_str(), clip["name"].as_str()].into_iter().flatten().map(str::trim).find(|t| !t.is_empty()).unwrap_or("Clip").to_string();
    let mut description = settings["description"].as_str().unwrap_or("").trim().to_string();
    let mut append = |line: String| {
        if !description.is_empty() {
            description.push_str("\n\n");
        }
        description.push_str(&line);
    };
    if let (Some(name), Some(slug)) = (clip["source_name"].as_str().filter(|n| !n.is_empty()), clip["source"].as_str().and_then(|s| s.strip_prefix("kick:"))) {
        append(format!("Stream de {name} en kick.com/{slug}"));
    }
    if settings["shorts_tag"].as_bool().unwrap_or(true) && !format!("{title}{description}").to_lowercase().contains("#shorts") {
        if !description.is_empty() {
            description.push_str("\n\n");
        }
        description.push_str("#Shorts");
    }
    // YouTube rechaza el video entero si el texto trae < o >
    let plain = |text: &str| text.replace(['<', '>'], "");
    (plain(&title).chars().take(100).collect(), plain(&description))
}

/// El último byte que ya tiene YouTube, de un encabezado `Range: bytes=0-1234`.
pub fn received_from(range: &str) -> u64 {
    range.rsplit_once('-').and_then(|(_, last)| last.trim().parse::<u64>().ok()).map_or(0, |last| last + 1)
}

struct Inner {
    path: PathBuf,
    data: Value,
    access: (String, f64),
    http: reqwest::Client,
}

fn now() -> f64 {
    crate::summary::now_secs()
}

/// La cuenta conectada y las subidas.
#[derive(Clone)]
pub struct YouTube(Arc<Mutex<Inner>>);

impl YouTube {
    pub fn new(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let data = crate::secret::load_json(&path);
        // Sin seguir redirecciones: la subida usa el código 308 para decir cuánto recibió
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(180)).build().expect("cliente HTTP");
        YouTube(Arc::new(Mutex::new(Inner { path, data, access: (String::new(), 0.0), http })))
    }

    pub async fn state(&self) -> YouTubeState {
        let inner = self.0.lock().await;
        let text = |key: &str| inner.data[key].as_str().unwrap_or("").to_string();
        let has_client = !text("client_id").is_empty() && !text("client_secret").is_empty();
        YouTubeState { has_client, connected: has_client && !text("refresh_token").is_empty(), channel: text("channel") }
    }

    fn save(inner: &Inner) -> Result<(), String> {
        crate::secret::save_json(&inner.path, &inner.data)
    }

    /// Guarda las credenciales del archivo elegido.
    pub async fn set_client(&self, file: &Path) -> Result<(), String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("No se pudo leer el archivo: {e}"))?;
        let (id, secret) = read_client(&text)?;
        let mut inner = self.0.lock().await;
        if inner.data["client_id"].as_str() != Some(id.as_str()) {
            // Otro proyecto: la cuenta conectada ya no sirve
            inner.data = json!({});
            inner.access = (String::new(), 0.0);
        }
        inner.data["client_id"] = json!(id);
        inner.data["client_secret"] = json!(secret);
        Self::save(&inner)
    }

    async fn token_request(&self, fields: &[(&str, &str)]) -> Result<Value, String> {
        let (http, id, secret) = {
            let inner = self.0.lock().await;
            (inner.http.clone(), inner.data["client_id"].as_str().unwrap_or("").to_string(), inner.data["client_secret"].as_str().unwrap_or("").to_string())
        };
        let mut all = fields.to_vec();
        all.extend([("client_id", id.as_str()), ("client_secret", secret.as_str())]);
        let body = all.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&");
        let response = http.post(TOKEN_URL).header("Content-Type", "application/x-www-form-urlencoded").body(body).send().await.map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let parsed: Value = response.json().await.unwrap_or_default();
        if status == 200 {
            return Ok(parsed);
        }
        if parsed["error"] == "invalid_grant" {
            let mut inner = self.0.lock().await;
            inner.data["refresh_token"] = json!("");
            let _ = Self::save(&inner);
        }
        Err(error_text(status, &parsed))
    }

    async fn access_token(&self, force: bool) -> Result<String, String> {
        let refresh = {
            let inner = self.0.lock().await;
            if !force && !inner.access.0.is_empty() && now() < inner.access.1 {
                return Ok(inner.access.0.clone());
            }
            inner.data["refresh_token"].as_str().unwrap_or("").to_string()
        };
        if refresh.is_empty() {
            return Err("No hay ninguna cuenta de YouTube conectada.".to_string());
        }
        let tokens = self.token_request(&[("grant_type", "refresh_token"), ("refresh_token", &refresh)]).await?;
        let token = tokens["access_token"].as_str().unwrap_or("").to_string();
        self.0.lock().await.access = (token.clone(), now() + tokens["expires_in"].as_f64().unwrap_or(3600.0) - 60.0);
        Ok(token)
    }

    /// Abre el navegador, espera el permiso y guarda la cuenta. Devuelve el nombre del canal.
    pub async fn connect(&self) -> Result<String, String> {
        if !self.state().await.has_client {
            return Err("Primero elegí el archivo de credenciales de Google Cloud.".to_string());
        }
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| e.to_string())?;
        let redirect = format!("http://127.0.0.1:{}", listener.local_addr().map_err(|e| e.to_string())?.port());
        let (verifier, state) = (random_token(), random_token());
        let id = self.0.lock().await.data["client_id"].as_str().unwrap_or("").to_string();
        let query = [("client_id", id.as_str()), ("redirect_uri", &redirect), ("response_type", "code"), ("scope", SCOPES), ("access_type", "offline"), ("prompt", "consent"), ("state", &state), ("code_challenge", &challenge(&verifier)), ("code_challenge_method", "S256")]
            .iter()
            .map(|(k, v)| format!("{k}={}", encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        open_browser(&format!("{AUTH_URL}?{query}"));
        let code = wait_callback(listener, &state).await?;
        let tokens = self.token_request(&[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", &redirect), ("code_verifier", &verifier)]).await?;
        let refresh = tokens["refresh_token"].as_str().filter(|t| !t.is_empty()).ok_or("Google no devolvió un permiso duradero: probá conectar de nuevo.")?.to_string();
        {
            let mut inner = self.0.lock().await;
            inner.data["refresh_token"] = json!(refresh);
            inner.access = (tokens["access_token"].as_str().unwrap_or("").to_string(), now() + tokens["expires_in"].as_f64().unwrap_or(3600.0) - 60.0);
        }
        let channel = self.channel_name().await;
        let mut inner = self.0.lock().await;
        inner.data["channel"] = json!(channel);
        Self::save(&inner)?;
        Ok(channel)
    }

    async fn channel_name(&self) -> String {
        let Ok(token) = self.access_token(false).await else { return String::new() };
        let http = self.0.lock().await.http.clone();
        let Ok(response) = http.get(format!("{API}/youtube/v3/channels?part=snippet&mine=true")).bearer_auth(token).send().await else { return String::new() };
        let data: Value = response.json().await.unwrap_or_default();
        data["items"][0]["snippet"]["title"].as_str().unwrap_or("").to_string()
    }

    pub async fn disconnect(&self) {
        let (http, token) = {
            let mut inner = self.0.lock().await;
            let token = inner.data["refresh_token"].as_str().unwrap_or("").to_string();
            inner.data["refresh_token"] = json!("");
            inner.data["channel"] = json!("");
            inner.access = (String::new(), 0.0);
            let _ = Self::save(&inner);
            (inner.http.clone(), token)
        };
        if !token.is_empty() {
            let _ = http.post(REVOKE_URL).header("Content-Type", "application/x-www-form-urlencoded").body(format!("token={}", encode(&token))).send().await;
        }
    }

    /// Cuánto del archivo ya tiene YouTube, para seguir después de un corte.
    async fn received(&self, http: &reqwest::Client, session: &str, size: u64) -> u64 {
        let Ok(token) = self.access_token(false).await else { return 0 };
        let Ok(response) = http.put(session).bearer_auth(token).header("Content-Range", format!("bytes */{size}")).header("Content-Length", "0").send().await else { return 0 };
        if response.status().as_u16() != 308 {
            return 0;
        }
        response.headers().get("range").and_then(|r| r.to_str().ok()).map_or(0, received_from)
    }

    /// Sube un video de a pedazos. Devuelve su id.
    pub async fn upload(&self, path: &Path, title: &str, description: &str, privacy: &str, cancel: &AtomicBool, progress: impl Fn(f64)) -> Result<String, String> {
        let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        let http = self.0.lock().await.http.clone();
        let meta = json!({
            "snippet": { "title": title, "description": description.chars().take(5000).collect::<String>(), "categoryId": CATEGORY_GAMING },
            "status": { "privacyStatus": privacy, "selfDeclaredMadeForKids": false },
        });
        let mut started = None;
        for force in [false, true] {
            let token = self.access_token(force).await?;
            let response = http
                .post(format!("{API}/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status"))
                .bearer_auth(token)
                .header("X-Upload-Content-Type", "video/mp4")
                .header("X-Upload-Content-Length", size.to_string())
                .json(&meta)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if response.status().as_u16() != 401 {
                started = Some(response);
                break;
            }
        }
        let started = started.ok_or("YouTube venció el permiso: volvé a conectar la cuenta.")?;
        let status = started.status().as_u16();
        let Some(session) = started.headers().get("location").and_then(|l| l.to_str().ok()).map(str::to_string).filter(|_| status == 200) else {
            return Err(error_text(status, &started.json().await.unwrap_or_default()));
        };
        let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let (mut sent, mut fails) = (0u64, 0u32);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelado.".to_string());
            }
            file.seek(SeekFrom::Start(sent)).map_err(|e| e.to_string())?;
            let mut chunk = vec![0u8; CHUNK];
            let mut filled = 0;
            while filled < CHUNK {
                let read = file.read(&mut chunk[filled..]).map_err(|e| e.to_string())?;
                if read == 0 {
                    break;
                }
                filled += read;
            }
            chunk.truncate(filled);
            let range = if filled == 0 { format!("bytes */{size}") } else { format!("bytes {sent}-{}/{size}", sent + filled as u64 - 1) };
            let token = self.access_token(false).await?;
            let result = http.put(&session).bearer_auth(token).header("Content-Range", range).body(chunk).send().await;
            let response = match result {
                Ok(response) => response,
                Err(_) if fails < 4 => {
                    fails += 1;
                    tokio::time::sleep(Duration::from_secs(u64::from(2 * fails))).await;
                    sent = self.received(&http, &session, size).await;
                    continue;
                }
                Err(_) => return Err("Se cortó la conexión con YouTube.".to_string()),
            };
            let status = response.status().as_u16();
            match status {
                200 | 201 => {
                    progress(1.0);
                    let data: Value = response.json().await.map_err(|e| e.to_string())?;
                    return data["id"].as_str().map(str::to_string).ok_or_else(|| "YouTube no devolvió el video.".to_string());
                }
                308 => {
                    sent = response.headers().get("range").and_then(|r| r.to_str().ok()).map_or(0, received_from);
                    fails = 0;
                    progress(sent as f64 / size.max(1) as f64);
                }
                500 | 502 | 503 | 504 if fails < 4 => {
                    fails += 1;
                    tokio::time::sleep(Duration::from_secs(u64::from(2 * fails))).await;
                    sent = self.received(&http, &session, size).await;
                }
                _ => return Err(error_text(status, &response.json().await.unwrap_or_default())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_el_archivo_de_google() {
        let good = r#"{"installed":{"client_id":"a","client_secret":"b"}}"#;
        assert_eq!(read_client(good).unwrap(), ("a".to_string(), "b".to_string()));
        assert!(read_client(r#"{"web":{}}"#).unwrap_err().contains("App de escritorio"));
        assert!(read_client("{}").is_err());
        assert!(read_client(r#"{"installed":{"client_id":"a"}}"#).unwrap_err().contains("falta"));
    }

    #[test]
    fn explica_los_errores() {
        let quota = json!({ "error": { "errors": [{ "reason": "quotaExceeded" }], "message": "x" } });
        assert!(error_text(403, &quota).contains("límite"));
        assert!(error_text(401, &json!({})).contains("venció"));
        assert_eq!(error_text(400, &json!({ "error": { "message": "mal" } })), "YouTube respondió 400: mal");
    }

    #[test]
    fn arma_el_texto_del_video() {
        let clip = json!({ "title": "  Gran jugada ", "source": "kick:ana", "source_name": "Ana" });
        let (title, description) = video_text(&clip, &json!({ "description": "Mi canal" }));
        assert_eq!(title, "Gran jugada");
        assert_eq!(description, "Mi canal\n\nStream de Ana en kick.com/ana\n\n#Shorts");
    }

    #[test]
    fn no_repite_el_hashtag() {
        let (_, description) = video_text(&json!({ "title": "x #shorts" }), &json!({}));
        assert_eq!(description, "");
        let (title, _) = video_text(&json!({ "name": "ñ".repeat(150) }), &json!({ "shorts_tag": false }));
        assert_eq!(title.chars().count(), 100);
        let (title, description) = video_text(&json!({ "title": "yo <3 esto" }), &json!({ "description": "a > b", "shorts_tag": false }));
        assert_eq!((title.as_str(), description.as_str()), ("yo 3 esto", "a  b"));
    }

    #[test]
    fn entiende_cuanto_recibio() {
        assert_eq!(received_from("bytes=0-1023"), 1024);
        assert_eq!(received_from(""), 0);
    }
}

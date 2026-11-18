//! Servidor local: un HTTP + Socket.IO por herramienta (cada una en su puerto, ver tools.json),
//! sirviendo las carpetas `backend/public_*` tal cual. Reemplaza a `backend/server.js`.

use crate::bus::Bus;
use crate::config::Config;
use crate::origin::{is_allowed_host, is_allowed_origin};
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Map, Value};
use socketioxide::extract::{Data, SocketRef};
use socketioxide::SocketIo;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tower_http::services::ServeDir;

/// Cliente oficial de Socket.IO 4.8.3 (MIT), el mismo que servía Node en /socket.io/socket.io.js.
const SOCKET_IO_JS: &str = include_str!("../assets/socket.io.min.js");

/// Lo único que pueden mandar los overlays de OBS (como OVERLAY_EVENTS en server.js).
const OVERLAY_EVENTS: [&str; 3] = ["videoshare_ended", "aichar_done", "aichar_claim"];

#[derive(Clone)]
struct AppState {
    config: Arc<Config>,
    ports: Arc<Vec<u16>>,
    bus: Bus,
}

/// Levanta todos los puertos. Devuelve cuando están escuchando; los servidores siguen en tareas.
pub async fn start(config: Arc<Config>, bus: Bus) -> Result<(), String> {
    let ports = Arc::new(config.ports());
    bus.start_forwarder();
    for tool in &config.tools {
        let state = AppState { config: config.clone(), ports: ports.clone(), bus: bus.clone() };
        let public = config.backend_dir.join(&tool.tool.public_dir);
        // Los personajes guardan imágenes y voces en los datos de la app, no en la carpeta del programa
        let store = config.store.dir();
        let data: Vec<(&str, PathBuf)> = match tool.tool.public_dir.as_str() {
            "public_aichar" => ["chars", "speech", "vendor"].map(|folder| (folder, crate::aichar::public_dir(store).join(folder))).into(),
            // Los sonidos, imágenes e insignias propios también viven en los datos de la app
            "public_alerts" => vec![("custom", store.join("backend").join("public_alerts").join("custom"))],
            "public" => vec![("custom", crate::chat_style::badge_dir(store))],
            _ => Vec::new(),
        };
        let router = tool_router(state, public, config.backend_dir.join("public_shared"), data);
        let addr = SocketAddr::from(([127, 0, 0, 1], tool.port));
        let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                format!(
                    "El puerto {} ({}) ya está en uso. ¿Está abierta la app en Python u otra copia?",
                    tool.port, tool.tool.name
                )
            } else {
                format!("No se pudo abrir el puerto {} ({}): {e}", tool.port, tool.tool.name)
            }
        })?;
        bus.log(format!("○ {} en http://127.0.0.1:{}", tool.tool.name, tool.port));
        tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, router).await {
                tracing::error!("El servidor se cayó: {e}");
            }
        });
    }
    Ok(())
}

fn tool_router(state: AppState, public: PathBuf, shared: PathBuf, data: Vec<(&str, PathBuf)>) -> Router {
    let (sio_layer, io) = SocketIo::builder().max_payload(4_000_000).build_layer();
    state.bus.add_socket_server(io.clone());
    let on_connect_state = state.clone();
    io.ns("/", move |socket: SocketRef| {
        let st = on_connect_state.clone();
        async move { on_connection(socket, st) }
    });

    let mut routes = Router::new()
        .route("/api/config", get(api_config))
        .route("/api/status", get(api_status))
        .route("/api/emotes", get(api_emotes))
        .route("/api/alerts-config", get(api_alerts_config))
        .nest_service("/shared", ServeDir::new(shared));
    for (folder, dir) in data {
        routes = routes.nest_service(&format!("/{folder}"), ServeDir::new(dir).fallback(ServeDir::new(public.join(folder))));
    }
    routes
        .fallback_service(ServeDir::new(public))
        .layer(sio_layer)
        // Va por fuera de Socket.IO: revisa también cada pedido del polling (DNS rebinding)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

fn header_str(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Host propio siempre; Origin propio para Socket.IO y para todo lo que no sea leer.
async fn guard(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    let host = header_str(headers, header::HOST);
    if !is_allowed_host(host, &st.ports) {
        tracing::warn!("Pedido rechazado para el host {host:?} ({} {})", req.method(), req.uri().path());
        return StatusCode::FORBIDDEN.into_response();
    }
    let path = req.uri().path();
    if path == "/socket.io/socket.io.js" {
        return ([(header::CONTENT_TYPE, "application/javascript; charset=utf-8")], SOCKET_IO_JS)
            .into_response();
    }
    let origin = header_str(headers, header::ORIGIN);
    let reading = matches!(*req.method(), Method::GET | Method::HEAD);
    if path.starts_with("/socket.io") || !reading {
        if !is_allowed_origin(origin, &st.ports) {
            tracing::warn!("Pedido rechazado desde {origin:?} ({} {path})", req.method());
            return StatusCode::FORBIDDEN.into_response();
        }
        // Todavía no hay API que cambie algo: la app vive en el mismo proceso y no la necesita.
        if !reading && !path.starts_with("/socket.io") {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    next.run(req).await
}

fn on_connection(socket: SocketRef, st: AppState) {
    let _ = socket.emit("platform_status", &st.bus.status());
    let _ = socket.emit("chat_history", &st.bus.recent_chat(st.config.chat_history_minutes()));
    let _ = socket.emit("alerts_config", &st.config.alerts_config());
    for (event, state) in st.bus.overlay_states() {
        let _ = socket.emit(event, &state);
    }
    for event in OVERLAY_EVENTS {
        let bus = st.bus.clone();
        socket.on(event, move |Data::<Value>(data)| {
            let bus = bus.clone();
            async move {
                bus.emit_overlays(event, &data);
                bus.send_app(crate::events::HubEvent::Overlay(event, data));
            }
        });
    }
}

async fn api_config(State(st): State<AppState>) -> Json<Value> {
    Json(st.config.raw())
}

async fn api_status(State(st): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(st.bus.status()).unwrap_or_default())
}

/// nombre -> url de los emotes de 7TV guardados por la app (`emotes_cache.json`).
async fn api_emotes(State(st): State<AppState>) -> Json<Value> {
    let own = st.config.store.dir().join(crate::emotes::CACHE_FILE);
    // Hasta la primera carga de 7TV en Rust se usa lo que guardó la app en Python
    let path = if own.is_file() { own } else { st.config.backend_dir.join("..").join(crate::emotes::CACHE_FILE) };
    let map = tokio::fs::read_to_string(&path)
        .await
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .map(|data| emote_map(&data))
        .unwrap_or_default();
    Json(Value::Object(map))
}

fn emote_map(data: &Value) -> Map<String, Value> {
    data.get("emotes")
        .and_then(Value::as_object)
        .map(|emotes| {
            emotes
                .iter()
                .filter_map(|(name, info)| {
                    let url = info.get("url")?.as_str()?;
                    url.starts_with("https://").then(|| (name.clone(), Value::from(url)))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Ajustes del overlay de Alertas (la sección `alerts` de hub_settings.json).
async fn api_alerts_config(State(st): State<AppState>) -> Json<Value> {
    let config = st.config.clone();
    let alerts = tokio::task::spawn_blocking(move || config.alerts_config()).await.unwrap_or_default();
    Json(alerts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn el_mapa_de_emotes_solo_acepta_https() {
        let data = json!({ "emotes": {
            "pepeLaugh": { "url": "https://cdn.7tv.app/emote/1/2x.webp" },
            "malo": { "url": "javascript:alert(1)" },
            "roto": { "id": "x" }
        }});
        let map = emote_map(&data);
        assert_eq!(map.len(), 1);
        assert_eq!(map["pepeLaugh"], "https://cdn.7tv.app/emote/1/2x.webp");
    }
}

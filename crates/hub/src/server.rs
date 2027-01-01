//! Servidor local: un HTTP + Socket.IO por herramienta (cada una en su puerto, ver tools.json),
//! sirviendo las carpetas `backend/public_*` tal cual. Reemplaza a `backend/server.js`.

use crate::bus::Bus;
use crate::config::{Config, ToolPort};
use crate::origin::{is_allowed_host, is_allowed_origin};
use axum::body::{to_bytes, Body};
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures_util::{stream, Stream};
use serde_json::{Map, Value};
use socketioxide::extract::{Data, SocketRef};
use socketioxide::SocketIo;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;
use tower_http::services::ServeDir;

/// Cliente oficial de Socket.IO 4.8.3 (MIT), el mismo que servía Node en /socket.io/socket.io.js.
const SOCKET_IO_JS: &str = include_str!("../assets/socket.io.min.js");

/// Lo único que pueden mandar los overlays de OBS (como OVERLAY_EVENTS en server.js).
const OVERLAY_EVENTS: [&str; 3] = ["videoshare_ended", "aichar_done", "aichar_claim"];

/// Ninguna página de los overlays llega a este tamaño.
const MAX_PAGE: usize = 8 * 1024 * 1024;

#[derive(Clone)]
struct AppState {
    config: Arc<Config>,
    ports: Arc<Vec<u16>>,
    bus: Bus,
    /// La herramienta de este puerto.
    tool: String,
}

/// Levanta todos los puertos. Devuelve cuando están escuchando; los servidores siguen en tareas.
/// Un puerto que no se puede abrir no frena a los demás: devuelve un aviso por cada uno.
pub async fn start(config: Arc<Config>, bus: Bus) -> Vec<String> {
    let (listeners, failed) = open_ports(&config).await;
    // Solo los puertos abiertos por la app: uno ocupado es de otro programa y no puede pasar por propio
    let ports = Arc::new(listeners.iter().map(|(tool, _)| tool.port).collect::<Vec<_>>());
    bus.start_forwarder();
    bus.set_overlay_theme(config.section(crate::overlay_theme::SECTION, &crate::overlay_theme::default_settings()));
    bus.set_overlay_state(crate::chat_look::EVENT, config.chat_look());
    let scene = config.canvas();
    let pruned = crate::canvas::prune_images(config.store.dir(), &scene);
    if pruned > 0 {
        tracing::info!("Lienzo: imágenes sin usar apartadas en _archive: {pruned}");
    }
    bus.set_overlay_state(crate::canvas::EVENT, scene);
    // Solo los puertos que abrió la app: el lienzo no tiene que enmarcar la página de otro programa
    let open: Map<String, Value> = listeners.iter().map(|(tool, _)| (tool.id.clone(), Value::from(tool.port))).collect();
    bus.set_overlay_state(crate::canvas::TOOLS_EVENT, Value::Object(open));
    for (tool, listener) in listeners {
        let state = AppState { config: config.clone(), ports: ports.clone(), bus: bus.clone(), tool: tool.id.clone() };
        let public = config.backend_dir.join(&tool.tool.public_dir);
        // Los personajes guardan imágenes y voces en los datos de la app, no en la carpeta del programa
        let store = config.store.dir();
        let backend = &config.backend_dir;
        let alerts_custom = crate::alerts::custom_dir(store);
        let data: Vec<(&str, PathBuf)> = match tool.tool.public_dir.as_str() {
            "public_aichar" => ["chars", "speech", "vendor"].map(|folder| (folder, crate::aichar::public_dir(store).join(folder))).into(),
            // Los sonidos, imágenes e insignias propios también viven en los datos de la app
            "public_alerts" => vec![("custom", alerts_custom)],
            "public" => vec![("custom", crate::chat_style::badge_dir(store))],
            // El lienzo dibuja el chat y las alertas: sirve sus archivos bajo /chat y /alerts
            "public_canvas" => vec![
                ("images", crate::canvas::image_dir(store)),
                ("chat/custom", crate::chat_style::badge_dir(store)),
                ("chat/icons", backend.join("public").join("icons")),
                ("alerts/custom", alerts_custom),
                ("alerts/sounds", backend.join("public_alerts").join("sounds")),
            ],
            _ => Vec::new(),
        };
        let router = tool_router(state, public, config.backend_dir.join("public_shared"), data);
        bus.log(format!("○ {} en http://127.0.0.1:{}", tool.tool.name, tool.port));
        tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, router).await {
                tracing::error!("El servidor se cayó: {e}");
            }
        });
    }
    failed
}

/// Abre el puerto de cada herramienta. Devuelve los abiertos y un aviso por cada uno que no se pudo.
async fn open_ports(config: &Config) -> (Vec<(&ToolPort, TcpListener)>, Vec<String>) {
    let (mut open, mut failed) = (Vec::new(), Vec::new());
    for tool in &config.tools {
        match TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], tool.port))).await {
            Ok(listener) => open.push((tool, listener)),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => failed.push(format!(
                "El puerto {} ({}) ya está en uso: cerrá el programa que lo ocupa o cambialo en Ajustes y abrí la app de nuevo.",
                tool.port, tool.tool.name
            )),
            Err(e) => failed.push(format!("No se pudo abrir el puerto {} ({}): {e}", tool.port, tool.tool.name)),
        }
    }
    (open, failed)
}

fn tool_router(state: AppState, public: PathBuf, shared: PathBuf, data: Vec<(&str, PathBuf)>) -> Router {
    let (sio_layer, io) = SocketIo::builder().max_payload(4_000_000).build_layer();
    let on_connect_state = state.clone();
    io.ns("/", move |socket: SocketRef| {
        let st = on_connect_state.clone();
        async move { on_connection(socket, st) }
    });
    // Recién con el espacio «/» creado: emitir antes es un pánico que deja a todos los overlays sin eventos
    state.bus.add_socket_server(io);

    let mut routes = Router::new()
        .route("/api/config", get(api_config))
        .route("/api/status", get(api_status))
        .route("/api/emotes", get(api_emotes))
        .route("/api/alerts-config", get(api_alerts_config))
        .route("/__hub/theme", get(theme_events))
        .nest_service("/shared", ServeDir::new(shared));
    for (folder, dir) in data {
        routes = routes.nest_service(&format!("/{folder}"), ServeDir::new(dir).fallback(ServeDir::new(public.join(folder))));
    }
    routes
        .fallback_service(ServeDir::new(public))
        .layer(middleware::from_fn_with_state(state.clone(), themed))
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

/// Le agrega el tema a cada página, sin tocar los archivos de los overlays.
async fn themed(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    // Un «no cambió» dejaría en OBS la página guardada, sin el tema
    let path = req.uri().path();
    if path.ends_with('/') || path.ends_with(".html") {
        req.headers_mut().remove(header::IF_MODIFIED_SINCE);
        req.headers_mut().remove(header::IF_NONE_MATCH);
    }
    let response = next.run(req).await;
    let is_page = response.status() == StatusCode::OK && header_str(response.headers(), header::CONTENT_TYPE).is_some_and(|t| t.starts_with("text/html"));
    if !is_page {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = to_bytes(body, MAX_PAGE).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let css = crate::overlay_theme::css_for(&st.bus.overlay_theme(), &st.tool);
    let page = crate::overlay_theme::inject(&String::from_utf8_lossy(&bytes), &css);
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.remove(header::LAST_MODIFIED);
    parts.headers.remove(header::ETAG);
    parts.headers.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    if let Ok(policy) = header::HeaderValue::from_str(&page_policy(&st.tool, &st.ports)) {
        parts.headers.insert(header::CONTENT_SECURITY_POLICY, policy);
    }
    Response::from_parts(parts, Body::from(page))
}

/// Le avisa a la página abierta cada vez que cambia su tema.
async fn theme_events(State(st): State<AppState>) -> Sse<impl Stream<Item = Result<Event, axum::Error>>> {
    let changes = st.bus.watch_overlay_theme();
    let updates = stream::unfold((changes, st.tool, true), |(mut changes, tool, first)| async move {
        if !first && changes.changed().await.is_err() {
            return None;
        }
        let css = crate::overlay_theme::css_for(&changes.borrow_and_update(), &tool);
        Some((Event::default().json_data(css), (changes, tool, false)))
    });
    Sse::new(updates).keep_alive(KeepAlive::default())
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
    Json(public_config(&st.config.raw()))
}

/// Lo único de config.json que leen los overlays (`public/script.js`). El resto no sale de la app.
const PUBLIC_CONFIG: [&str; 6] = ["mentionKeyword", "kickUsername", "twitchUsername", "tiktokUsername", "chatFilters", "chatStyle"];

fn public_config(raw: &Value) -> Value {
    Value::Object(PUBLIC_CONFIG.iter().filter_map(|key| raw.get(*key).map(|value| ((*key).to_string(), value.clone()))).collect())
}

/// Content-Security-Policy de cada overlay: solo scripts propios (y el reproductor de YouTube), sin conexiones afuera.
/// El lienzo además enmarca los overlays de las otras herramientas, en los puertos que abrió la app.
fn page_policy(tool: &str, ports: &[u16]) -> String {
    // El motor de Live2D (pixi) de los Personajes IA necesita eval y arma texturas en blobs
    let (eval, blobs) = if tool == "aichar" { (" 'unsafe-eval'", " data: blob:") } else { ("", "") };
    let own: String = if tool == "canvas" {
        ports.iter().map(|p| format!(" http://127.0.0.1:{p} http://localhost:{p}")).collect()
    } else {
        String::new()
    };
    format!(
        "default-src 'self'; script-src 'self' 'unsafe-inline'{eval} https://www.youtube.com https://s.ytimg.com; \
         style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; media-src 'self' data: blob: https:; \
         font-src 'self' data:; connect-src 'self'{blobs}; frame-src https://www.youtube.com https://www.youtube-nocookie.com https://www.tiktok.com{own}; \
         object-src 'none'; base-uri 'none'; form-action 'none'"
    )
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

    #[tokio::test]
    async fn un_puerto_ocupado_no_frena_a_los_demas() {
        use crate::config::{Tool, ToolPort};
        let root = std::env::temp_dir().join(format!("hub_puertos_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = Arc::new(crate::store::Store::open_at(root.join("datos"), &root.join("backend")).unwrap());
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let tool = |id: &str, port: u16| ToolPort { id: id.to_string(), tool: Tool { name: id.to_string(), default_port: port, public_dir: "public_x".into(), obs_path: "/".into() }, port };
        let tools = vec![tool("ocupado", taken.local_addr().unwrap().port()), tool("libre", free)];
        let config = Arc::new(Config { store, backend_dir: root.join("backend"), tools, port_offset: 0, moved: Vec::new() });
        let failed = start(config, Bus::new()).await;
        assert_eq!(failed.len(), 1);
        assert!(failed[0].contains("ocupado") && failed[0].contains("ya está en uso"), "{}", failed[0]);
        // El puerto ocupado es de otro programa: sus páginas no pasan por propias
        let status = |port: u16| async move {
            let request = reqwest::Client::new().get(format!("http://127.0.0.1:{free}/socket.io/?EIO=4&transport=polling"));
            request.header("Origin", format!("http://127.0.0.1:{port}")).send().await.unwrap().status().as_u16()
        };
        assert_eq!(status(free).await, 200);
        assert_eq!(status(taken.local_addr().unwrap().port()).await, 403);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn emitir_mientras_arranca_no_corta_los_eventos() {
        use crate::config::{Tool, ToolPort};
        let root = std::env::temp_dir().join(format!("hub_arranque_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = Arc::new(crate::store::Store::open_at(root.join("datos"), &root.join("backend")).unwrap());
        let tools = (0..40).map(|i| ToolPort { id: i.to_string(), tool: Tool { name: i.to_string(), default_port: 0, public_dir: "public_x".into(), obs_path: "/".into() }, port: 0 }).collect();
        let config = Arc::new(Config { store, backend_dir: root.join("backend"), tools, port_offset: 0, moved: Vec::new() });
        let bus = Bus::new();
        let emitter = bus.clone();
        let emitting = tokio::spawn(async move {
            for _ in 0..3000 {
                emitter.emit_overlays("prueba", &1);
                tokio::task::yield_now().await;
            }
        });
        assert!(start(config, bus.clone()).await.is_empty());
        emitting.await.unwrap();
        assert!(bus.forwarder_alive());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn la_config_publica_no_lleva_nada_de_mas() {
        let out = public_config(&json!({ "kickUsername": "ana", "chatStyle": {}, "token": "secreto", "ports": { "multichat": 3000 } }));
        assert_eq!(out, json!({ "kickUsername": "ana", "chatStyle": {} }));
    }

    #[test]
    fn solo_los_personajes_pueden_usar_eval() {
        assert!(page_policy("aichar", &[]).contains("'unsafe-eval'"));
        assert!(!page_policy("multichat", &[]).contains("'unsafe-eval'"));
        assert!(page_policy("multichat", &[]).contains("connect-src 'self';"));
    }

    #[test]
    fn solo_el_lienzo_enmarca_otras_herramientas_y_solo_las_propias() {
        let canvas = page_policy("canvas", &[3001, 3011]);
        assert!(canvas.contains("https://www.tiktok.com http://127.0.0.1:3001 http://localhost:3001 http://127.0.0.1:3011 http://localhost:3011;"), "{canvas}");
        assert!(!canvas.contains(":*"));
        assert!(!page_policy("multichat", &[3001]).contains("127.0.0.1"));
    }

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

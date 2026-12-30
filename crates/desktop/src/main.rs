//! Streamer Hub: la app de escritorio. La ventana es una página (`ui/`, en Svelte) dentro de Tauri; las
//! herramientas viven en su hilo (`hilo.rs`) y la red en el suyo (`network.rs`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod ayuda;
mod ayuda_textos;
mod chat_text;
mod form;
mod hilo;
mod lineas;
mod mailbox;
mod network;
mod orders;
mod overlays;
mod pantallas;
mod requirements;
mod signal;
mod theme;
mod tools;
mod win;

use hilo::Order;
use hub::config::Accounts;
use hub::tts_service::{self, TtsCommand};
use hub::{Bus, Config, HubEvent, Platform};
use orders::NetCommand;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::Manager;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

struct Tools(Mutex<Sender<Order>>);

impl Tools {
    async fn ask(&self, order: impl FnOnce(tokio::sync::oneshot::Sender<Result<Value, String>>) -> Order) -> Result<Value, String> {
        let (reply, answer) = tokio::sync::oneshot::channel();
        self.send(order(reply));
        answer.await.map_err(|_| "La app se está cerrando.".to_string())?
    }

    fn send(&self, order: Order) {
        let _ = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).send(order);
    }
}

#[tauri::command]
async fn empezar(tools: tauri::State<'_, Tools>) -> Result<Value, String> {
    tools.ask(Order::Start).await
}

#[tauri::command]
async fn abrir(clave: String, tools: tauri::State<'_, Tools>) -> Result<Value, String> {
    tools.ask(|reply| Order::Open(clave, reply)).await
}

#[tauri::command]
async fn pedir(clave: String, accion: String, datos: Value, tools: tauri::State<'_, Tools>) -> Result<Value, String> {
    tools.ask(|reply| Order::Act { key: clave, name: accion, args: datos, reply }).await
}

/// Elige una imagen y la copia para el lienzo. `null` si se canceló.
#[tauri::command]
async fn imagen_lienzo(config: tauri::State<'_, Arc<Config>>) -> Result<Value, String> {
    let store = config.store.dir().to_path_buf();
    let work = move || {
        let file = rfd::FileDialog::new().set_title("Elegir imagen para el lienzo").add_filter("Imágenes", &hub::canvas::IMAGE_TYPES).pick_file();
        file.map_or(Ok(Value::Null), |file| hub::canvas::import_image(&store, &file).map(|name| json!(name)))
    };
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())?
}

/// El chat en una ventana chica, siempre a la vista.
#[tauri::command]
async fn flotante(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("flotante") {
        return window.set_focus().map_err(|e| e.to_string());
    }
    let page = tauri::WebviewUrl::App("index.html#flotante".into());
    tauri::WebviewWindowBuilder::new(&app, "flotante", page).title("Chat flotante").inner_size(350.0, 600.0).always_on_top(true).build().map(drop).map_err(|e| e.to_string())
}

/// Claro u oscuro, también en la barra de título.
#[tauri::command]
fn tema(oscuro: bool) {
    theme::set_dark(oscuro);
    win::sync_title_bar();
}

fn load_config() -> Result<Arc<Config>, String> {
    let backend = match std::env::var_os("HUB_BACKEND") {
        Some(dir) => dir.into(),
        None => overlays::extract(&hub::store::data_dir().join("backend"))?,
    };
    let offset = std::env::var("HUB_PORT_OFFSET").ok().and_then(|o| o.parse().ok()).unwrap_or(0);
    Config::load(&backend, offset).map(Arc::new)
}

/// Arranca las herramientas y la red, cada una en su hilo.
fn start(app: &tauri::AppHandle, config: Arc<Config>) {
    let (orders, inbox) = channel();
    let (tts, tts_commands) = tts_service::channel();
    let (net, net_commands) = unbounded_channel();
    let _ = net.send(NetCommand::FetchProfile(config.kick_profile()));
    app.manage(Tools(Mutex::new(orders.clone())));
    app.manage(config.clone());
    // Las imágenes propias y las vistas previas del Clipper
    for folder in [config.store.dir(), &hub::clip_sources::work_folder()] {
        if let Err(e) = app.asset_protocol_scope().allow_directory(folder, true) {
            tracing::warn!("Hay imágenes que no se van a ver: {e}");
        }
    }
    let (window, settings) = (app.clone(), config.clone());
    let media = Arc::new(AtomicBool::new(false));
    let watching = media.clone();
    std::thread::spawn(move || hilo::run(settings, net, tts, watching, inbox, window));
    let sink = move |batch| {
        let _ = orders.send(Order::Events(batch));
    };
    std::thread::spawn(move || network::network(Box::new(sink), Ok(config), tts_commands, net_commands, Some(media)));
}

fn close(app: &tauri::AppHandle) {
    let (done, wait) = channel();
    app.state::<Tools>().send(Order::Close(done));
    // Si algo quedó trabado, se cierra igual
    let _ = wait.recv_timeout(Duration::from_secs(5));
    win::shutdown();
}

fn main() {
    win::mark_running();
    // Dos copias a la vez se pisarían los ajustes y los puertos
    let asked = std::env::args().any(|a| a == win::MINIMIZED_ARG);
    if !win::claim_instance(&hub::store::data_dir(), !asked) {
        return;
    }
    let log = hub::app_log::AppLog::open(&hub::store::data_dir().join("logs"), env!("CARGO_PKG_VERSION"));
    log.catch_panics();
    tracing_subscriber::fmt().with_env_filter("info,hub=info").with_ansi(false).with_writer(move || log.clone()).init();
    let config = match load_config() {
        Ok(config) => config,
        Err(e) => {
            tracing::error!("{e}");
            rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Streamer Hub").set_description(format!("No se pudieron leer los ajustes.\n\n{e}")).show();
            return;
        }
    };
    let saved = config.store.settings();
    win::repair_autostart();
    let (tray, minimized) = (saved["tray"].as_bool().unwrap_or(false), asked || saved["start_minimized"].as_bool().unwrap_or(false));
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![empezar, abrir, pedir, imagen_lienzo, flotante, tema])
        .setup(move |app| {
            start(app.handle(), config);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("no se pudo abrir la ventana")
        .run_return(move |app, event| {
            match event {
                // Recién ahora hay ventana: mirarla mientras Tauri la arma traba el arranque
                tauri::RunEvent::Ready => win::start(tray, minimized),
                // Con la ventana principal se cierra también el chat flotante
                tauri::RunEvent::WindowEvent { label, event: tauri::WindowEvent::Destroyed, .. } if label == "main" => app.exit(0),
                tauri::RunEvent::Exit => close(app),
                _ => {}
            }
        });
    win::run_last_step();
}

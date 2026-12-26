//! Streamer Hub de Uplifto, en Rust.
//!
//! Un hilo con tokio corre el servidor de overlays y las conexiones a las plataformas; la ventana
//! (CreamUI) recibe lo que pasa por el bus en lotes cada 100 ms (`spawn_stream`), así repinta
//! como mucho 10 veces por segundo por más rápido que venga el chat.
//!
//! Variables de entorno (de prueba; lo normal es cargar los canales en Chat → Panel):
//! - `HUB_BACKEND`: otra carpeta `backend` (overlays, tools.json, assets), por ejemplo la de la app en Python
//!   para probar. Si no está, la app usa lo que trae adentro: nunca busca la versión en Python sola.
//! - `HUB_KICK`, `HUB_TWITCH`, `HUB_YOUTUBE`, `HUB_TIKTOK`: canal de cada plataforma al abrir la app.
//! - `HUB_DATA_DIR`: carpeta de los ajustes (si no, `%APPDATA%\\Streamer Hub\\rust`).
//! - `HUB_PORT_OFFSET`: corre los puertos (por ej. 100) para convivir con la app en Python.
//! - `HUB_AUTOSTART_KEY`: otra clave del registro para probar el inicio con Windows.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod aichar_page;
mod alerts_page;
mod canvas_page;
mod chat_look_page;
mod chat_text;
mod chatmod_page;
mod chaos_page;
mod clipper_page;
mod commands_page;
mod community_page;
mod deck_page;
mod emotes_page;
mod help_page;
mod help_texts;
mod images;
mod kickplays_page;
mod kit;
mod mailbox;
mod network;
mod nowplaying_page;
mod overlays;
mod pages;
mod points_page;
mod preview_page;
mod requirements;
mod section_form;
mod settings_page;
mod shell;
mod smooth;
mod subathon_page;
mod summary_page;
mod theme;
mod themes_page;
mod tools;
mod tour;
mod tts_page;
mod ui;
mod videoshare_page;
mod voices_page;
mod webview;
mod win;

use creamui_core::layout::{AlignItems, Dimension, FlexDirection, JustifyContent, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Size, StateStyle, Styled as _};
use creamui_reactive::Signal;
use creamui_render::{AppBuilder, WindowOptions};
use crate::smooth::SmoothScroll;
use creamui_widgets::layout::{column, fixed, row};
use creamui_widgets::{AutoScrollController, RawButton, RawView};
use hub::alerts::Alert;
use hub::config::Accounts;
use hub::tts_service::{self, TtsCommand, TtsControl, TtsState};
use hub::{Bus, ChatMessage, Config, HubEvent, Platform, PlatformStatus};
use kit::*;
use network::network;
use serde_json::Value;
use settings_page::NetCommand;
use shell::{content, sidebar, status_bar};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use theme::*;
use ui::{Row, Ui};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

pub const MAX_CHAT: usize = 200;

/// Otra carpeta `backend` pedida a propósito con HUB_BACKEND (si no, la app usa la que trae adentro).
fn find_backend() -> Option<PathBuf> {
    std::env::var_os("HUB_BACKEND").map(PathBuf::from)
}

/// Lee la carpeta del proyecto y los ajustes guardados.
fn load_config() -> Result<Arc<Config>, String> {
    let backend = match find_backend() {
        Some(dir) => dir,
        None => overlays::extract(&hub::store::data_dir().join("backend"))?,
    };
    let offset = std::env::var("HUB_PORT_OFFSET").ok().and_then(|o| o.parse().ok()).unwrap_or(0);
    Config::load(&backend, offset).map(Arc::new)
}

fn main() {
    win::mark_running();
    // Dos copias a la vez se pisarían los ajustes y los puertos
    let show = !std::env::args().any(|a| a == win::MINIMIZED_ARG);
    if !win::claim_instance(&hub::store::data_dir(), show) {
        return;
    }
    let log = hub::app_log::AppLog::open(&hub::store::data_dir().join("logs"), env!("CARGO_PKG_VERSION"));
    log.catch_panics();
    tracing_subscriber::fmt().with_env_filter("info,hub=info").with_ansi(false).with_writer(move || log.clone()).init();
    register_fonts();
    let (tts_control, tts_commands) = tts_service::channel();
    let (net_tx, net) = unbounded_channel();
    let config = load_config();
    let tts_settings = config.as_ref().map_or_else(|_| hub::tts::default_settings(), |c| c.tts_settings());
    let look = settings_page::Look::load(config.as_ref().ok().cloned());
    let saved = config.as_ref().map(|c| c.store.settings()).unwrap_or_default();
    let minimized = std::env::args().any(|a| a == win::MINIMIZED_ARG) || saved["start_minimized"].as_bool().unwrap_or(false);
    win::repair_autostart();
    win::start(saved["tray"].as_bool().unwrap_or(false), minimized);
    let (ui, media) = build_ui(&config, tts_control, &tts_settings, look, net_tx);
    let theme = uplifto();

    AppBuilder::new()
        .on_started(move |app| {
            *ui.app.borrow_mut() = Some(app.clone());
            let sink = ui.clone();
            app.spawn_stream(move |emit| network(emit, config, tts_commands, net, media), move |batch: Vec<HubEvent>| sink.apply(batch));

            let ui = ui.clone();
            app.append_window(
                WindowOptions {
                    title: win::WINDOW_TITLE.into(),
                    width: 1180,
                    height: 780,
                    theme,
                    ..Default::default()
                },
                pal().paper,
                {
                    let slot = ui.look.window.clone();
                    move |handle| *slot.borrow_mut() = Some(handle)
                },
                move |viewport: Size| window_content(&ui, viewport),
            );
        })
        .run();
    win::shutdown();
    win::run_last_step();
}

type Net = UnboundedSender<NetCommand>;

/// Una página, si la configuración se pudo leer.
fn page<T>(config: &Result<Arc<Config>, String>, net: &Net, new: impl FnOnce(Arc<Config>, Net) -> T) -> Option<T> {
    config.as_ref().ok().map(|c| new(c.clone(), net.clone()))
}

/// Arma todas las páginas, y deja anotado lo que cada una tiene que guardar o soltar al cerrar.
fn build_ui(
    config: &Result<Arc<Config>, String>,
    tts_control: TtsControl,
    tts_settings: &Value,
    look: settings_page::Look,
    net: Net,
) -> (Ui, Option<Arc<AtomicBool>>) {
    if let Ok(c) = config {
        // El editor del lienzo guarda por el canal interno del panel web
        if let Some(tool) = c.tools.iter().find(|t| t.id == "canvas") {
            canvas_page::install(c.clone(), net.clone(), format!("http://127.0.0.1:{}/", tool.port));
        }
        let _ = net.send(NetCommand::FetchProfile(c.kick_profile()));
    }
    let form = config.clone().map(|c| settings_page::SettingsForm::new(c, net.clone(), look.clone()));
    let welcome = form.as_ref().is_ok_and(|form| form.should_welcome());
    let voices = voices_page::VoicesAdd::new(net.clone());
    let mut ui = Ui::new(tts_control, tts_page::TtsForm::new(tts_settings), voices, images::Images::new(net.clone()), look, form);
    ui.chatmod = page(config, &net, chatmod_page::ChatModPage::new);
    ui.alerts = page(config, &net, alerts_page::AlertsForm::new);
    ui.subathon = page(config, &net, subathon_page::SubathonPage::new);
    ui.community = page(config, &net, community_page::CommunityPage::new);
    ui.points = page(config, &net, points_page::PointsPage::new);
    ui.emotes = page(config, &net, emotes_page::EmotesPage::new);
    ui.videoshare = page(config, &net, videoshare_page::VideoPage::new);
    ui.kickplays = page(config, &net, kickplays_page::KickPlaysPage::new);
    ui.chaos = page(config, &net, chaos_page::ChaosPage::new);
    ui.deck = page(config, &net, deck_page::DeckPage::new);
    ui.aichar = page(config, &net, aichar_page::AiCharPage::new);
    ui.clipper = page(config, &net, clipper_page::ClipperPage::new);
    ui.nowplaying = page(config, &net, nowplaying_page::NowPlayingPage::new);
    ui.themes = page(config, &net, themes_page::ThemesPage::new);
    ui.commands = page(config, &net, commands_page::CommandsPage::new);
    ui.chat_look = page(config, &net, chat_look_page::ChatLookPage::new);
    if let (Some(emotes), Some(points)) = (&ui.emotes, &ui.points) {
        points.casino.borrow_mut().emotes = emotes.pool();
    }
    save_on_exit(&ui);
    tour::install(&ui);
    if welcome {
        tour::start();
    }
    let media = ui.nowplaying.as_ref().map(|page| page.watching.clone());
    (ui, media)
}

fn save_on_exit(ui: &Ui) {
    // Los puntos, las metas y los clips se guardan cada tanto: al cerrar faltan los últimos
    if let Some(page) = ui.points.clone() {
        win::on_exit(move || page.close());
    }
    if let Some(page) = ui.community.clone() {
        win::on_exit(move || page.save_stats());
    }
    if let Some(page) = ui.clipper.clone() {
        win::on_exit(move || page.engine.borrow_mut().library.save_pending());
    }
    // Al cerrar hay que soltar las teclas de Kick Plays antes de que termine el proceso
    if let Some(page) = ui.kickplays.clone() {
        win::on_exit(move || {
            page.engine.borrow().release_now();
        });
    }
}

fn window_content(ui: &Ui, viewport: Size) -> BoxedWidget {
    ui.width.set(viewport.width);
    // Que el tema y el tamaño del texto vuelvan a dibujar todo
    let _ = (ui.look.dark.get(), ui.look.scale.get());
    let all: Vec<&tools::Tool> = tools::tools().collect();
    let tool = all[ui.tool.get().min(all.len() - 1)];
    let main_style = Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) },
        align_items: Some(AlignItems::Stretch),
        ..row(0.0)
    };
    let root = Style { size: LayoutSize { width: Dimension::Length(viewport.width), height: Dimension::Length(viewport.height) }, ..column(0.0) };
    ui.web.begin();
    let main = RawView::new(main_style).child(sidebar(ui)).child(content(ui, tool));
    ui.web.finish();
    let window = RawView::new(root).background(pal().paper).child(Box::new(main)).child(status_bar(ui));
    Box::new(tour::layers(ui, viewport).into_iter().fold(window, |window, layer| window.child(layer)))
}

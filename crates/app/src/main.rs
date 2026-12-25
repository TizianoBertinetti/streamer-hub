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
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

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
    // El editor del lienzo guarda por el canal interno del panel web
    if let Some((c, tool)) = config.as_ref().ok().and_then(|c| Some((c, c.tools.iter().find(|t| t.id == "canvas")?))) {
        canvas_page::install(c.clone(), net_tx.clone(), format!("http://127.0.0.1:{}/", tool.port));
    }
    let voices_add = voices_page::VoicesAdd::new(net_tx.clone());
    let images = images::Images::new(net_tx.clone());
    let chatmod = config.as_ref().ok().map(|c| chatmod_page::ChatModPage::new(c.clone(), net_tx.clone()));
    if let Ok(c) = &config {
        let _ = net_tx.send(NetCommand::FetchProfile(c.kick_profile()));
    }
    let alerts = config.as_ref().ok().map(|c| alerts_page::AlertsForm::new(c.clone(), net_tx.clone()));
    let subathon = config.as_ref().ok().map(|c| subathon_page::SubathonPage::new(c.clone(), net_tx.clone()));
    let community = config.as_ref().ok().map(|c| community_page::CommunityPage::new(c.clone(), net_tx.clone()));
    let points = config.as_ref().ok().map(|c| points_page::PointsPage::new(c.clone(), net_tx.clone()));
    let emotes = config.as_ref().ok().map(|c| emotes_page::EmotesPage::new(c.clone(), net_tx.clone()));
    if let (Some(page), Some(points)) = (&emotes, &points) {
        points.casino.borrow_mut().emotes = page.pool();
    }
    let videoshare = config.as_ref().ok().map(|c| videoshare_page::VideoPage::new(c.clone(), net_tx.clone()));
    let kickplays = config.as_ref().ok().map(|c| kickplays_page::KickPlaysPage::new(c.clone(), net_tx.clone()));
    let chaos = config.as_ref().ok().map(|c| chaos_page::ChaosPage::new(c.clone(), net_tx.clone()));
    let deck = config.as_ref().ok().map(|c| deck_page::DeckPage::new(c.clone(), net_tx.clone()));
    let aichar = config.as_ref().ok().map(|c| aichar_page::AiCharPage::new(c.clone(), net_tx.clone()));
    let clipper = config.as_ref().ok().map(|c| clipper_page::ClipperPage::new(c.clone(), net_tx.clone()));
    let nowplaying = config.as_ref().ok().map(|c| nowplaying_page::NowPlayingPage::new(c.clone(), net_tx.clone()));
    let media = nowplaying.as_ref().map(|page| page.watching.clone());
    let themes = config.as_ref().ok().map(|c| themes_page::ThemesPage::new(c.clone(), net_tx.clone()));
    let commands = config.as_ref().ok().map(|c| commands_page::CommandsPage::new(c.clone(), net_tx.clone()));
    let chat_look = config.as_ref().ok().map(|c| chat_look_page::ChatLookPage::new(c.clone(), net_tx.clone()));
    let form = config.clone().map(|c| settings_page::SettingsForm::new(c, net_tx, look.clone()));
    let welcome = form.as_ref().is_ok_and(|form| form.should_welcome());
    let mut ui = Ui::new(tts_control, tts_page::TtsForm::new(&tts_settings), voices_add, images, look, form);
    ui.chatmod = chatmod;
    ui.alerts = alerts;
    ui.subathon = subathon;
    ui.community = community;
    ui.points = points;
    ui.emotes = emotes;
    ui.videoshare = videoshare;
    // Los puntos, las metas y los clips se guardan cada tanto: al cerrar faltan los últimos
    if let Some(page) = ui.points.clone() {
        win::on_exit(move || page.close());
    }
    if let Some(page) = ui.community.clone() {
        win::on_exit(move || page.save_stats());
    }
    if let Some(page) = clipper.clone() {
        win::on_exit(move || page.engine.borrow_mut().library.save_pending());
    }
    // Al cerrar hay que soltar las teclas de Kick Plays antes de que termine el proceso
    if let Some(page) = kickplays.clone() {
        win::on_exit(move || {
            page.engine.borrow().release_now();
        });
    }
    ui.kickplays = kickplays;
    ui.chaos = chaos;
    ui.deck = deck;
    ui.aichar = aichar;
    ui.clipper = clipper;
    ui.nowplaying = nowplaying;
    tour::install(&ui);
    if welcome {
        tour::start();
    }
    ui.themes = themes;
    ui.commands = commands;
    ui.chat_look = chat_look;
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
                move |viewport: Size| -> BoxedWidget {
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
                    let main = RawView::new(main_style).child(sidebar(&ui)).child(content(&ui, tool));
                    ui.web.finish();
                    let window = RawView::new(root).background(pal().paper).child(Box::new(main)).child(status_bar(&ui));
                    Box::new(tour::layers(&ui, viewport).into_iter().fold(window, |window, layer| window.child(layer)))
                },
            );
        })
        .run();
    win::shutdown();
    win::run_last_step();
}

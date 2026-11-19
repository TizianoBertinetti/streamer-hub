//! Streamer Hub de Uplifto, en Rust.
//!
//! Un hilo con tokio corre el servidor de overlays y las conexiones a las plataformas; la ventana
//! (CreamUI) recibe lo que pasa por el bus en lotes cada 100 ms (`spawn_stream`), así repinta
//! como mucho 10 veces por segundo por más rápido que venga el chat.
//!
//! Variables de entorno (de prueba; lo normal es cargar los canales en Chat → Panel):
//! - `HUB_BACKEND`: carpeta `backend` del Streamer Hub en Python (overlays, tools.json, config.json). Si no
//!   está, la app usa los overlays que trae adentro.
//! - `HUB_KICK`, `HUB_TWITCH`, `HUB_YOUTUBE`, `HUB_TIKTOK`: canal de cada plataforma al abrir la app.
//! - `HUB_DATA_DIR`: carpeta de los ajustes (si no, `%APPDATA%\\Streamer Hub\\rust`).
//! - `HUB_PORT_OFFSET`: corre los puertos (por ej. 100) para convivir con la app en Python.
//! - `HUB_AUTOSTART_KEY`: otra clave del registro para probar el inicio con Windows.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod aichar_page;
mod alerts_page;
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
mod nowplaying_page;
mod overlays;
mod pages;
mod points_page;
mod preview_page;
mod section_form;
mod settings_page;
mod subathon_page;
mod summary_page;
mod theme;
mod themes_page;
mod tools;
mod tts_page;
mod videoshare_page;
mod voices_page;
mod webview;
mod welcome_page;
mod win;

use creamui_core::layout::{AlignItems, Dimension, JustifyContent, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Size, StateStyle, Styled as _};
use creamui_reactive::Signal;
use creamui_render::{AppBuilder, WindowOptions};
use creamui_widgets::layout::{column, fixed, row};
use creamui_widgets::{AutoScrollController, RawButton, RawView, ScrollController, ScrollView};
use hub::alerts::Alert;
use hub::config::Accounts;
use hub::tts_service::{self, TtsCommand, TtsControl, TtsState};
use hub::{Bus, ChatMessage, Config, HubEvent, Platform, PlatformStatus};
use kit::*;
use settings_page::NetCommand;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use theme::*;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

pub const MAX_CHAT: usize = 200;
const MAX_LOG: usize = 100;
const SIDEBAR_WIDTH: f32 = 240.0;

/// Una fila del chat de la app: un mensaje o un aviso de alerta (como `chat_alert` en el overlay).
#[derive(Clone)]
pub enum Row {
    Chat(ChatMessage),
    Alert(Alert),
}

/// Estado de la ventana. Todo vive en el hilo de la interfaz (las señales no cruzan hilos).
#[derive(Clone)]
pub struct Ui {
    pub tool: Signal<usize>,
    pub chat_tab: Signal<usize>,
    pub tts_tab: Signal<usize>,
    pub chat: Signal<Vec<Row>>,
    pub status: Signal<PlatformStatus>,
    /// None: arrancando.
    pub server: Signal<Option<bool>>,
    pub log: Signal<Vec<String>>,
    pub received: Signal<u64>,
    pub scroll: AutoScrollController,
    pub log_scroll: AutoScrollController,
    pub tts_log_scroll: AutoScrollController,
    /// Inicio, Chat, Texto a voz, índice lateral, lista de voces y cola.
    pub scrolls: [ScrollController; 6],
    pub tts: Signal<TtsState>,
    pub tts_log: Signal<Vec<String>>,
    pub tts_selected: Signal<Option<usize>>,
    pub tts_control: TtsControl,
    pub tts_form: tts_page::TtsForm,
    pub voices_add: voices_page::VoicesAdd,
    pub images: images::Images,
    pub chatmod: Option<chatmod_page::ChatModPage>,
    /// La foto de perfil de Kick.
    pub avatar: Signal<String>,
    pub app: Rc<std::cell::RefCell<Option<creamui_render::AppHandle>>>,
    pub float_scroll: AutoScrollController,
    pub alerts: Option<alerts_page::AlertsForm>,
    pub subathon: Option<subathon_page::SubathonPage>,
    pub community: Option<community_page::CommunityPage>,
    pub points: Option<points_page::PointsPage>,
    pub emotes: Option<emotes_page::EmotesPage>,
    pub videoshare: Option<videoshare_page::VideoPage>,
    pub kickplays: Option<kickplays_page::KickPlaysPage>,
    pub chaos: Option<chaos_page::ChaosPage>,
    pub deck: Option<deck_page::DeckPage>,
    pub aichar: Option<aichar_page::AiCharPage>,
    pub clipper: Option<clipper_page::ClipperPage>,
    pub nowplaying: Option<nowplaying_page::NowPlayingPage>,
    pub themes: Option<themes_page::ThemesPage>,
    pub commands: Option<commands_page::CommandsPage>,
    pub summary: summary_page::SummaryPage,
    /// Sube una vez por segundo: lo leen las pantallas con contadores.
    pub clock: Signal<u64>,
    pub alert_log: Signal<Vec<String>>,
    pub alert_scroll: AutoScrollController,
    pub look: settings_page::Look,
    /// Ancho de la ventana en el último dibujo.
    pub width: Rc<Cell<f32>>,
    pub settings: Result<settings_page::SettingsForm, String>,
    /// La herramienta que tiene abierta la ayuda.
    pub help: Signal<Option<usize>>,
    pub help_scroll: ScrollController,
    /// La herramienta que muestra su vista previa al costado.
    pub preview: Signal<Option<usize>>,
    pub preview_sound: Signal<bool>,
    pub web: webview::WebPane,
    pub welcome: Option<welcome_page::Welcome>,
}

impl Ui {
    fn new(tts_control: TtsControl, tts_form: tts_page::TtsForm, voices_add: voices_page::VoicesAdd, images: images::Images, chatmod: Option<chatmod_page::ChatModPage>, alerts: Option<alerts_page::AlertsForm>, subathon: Option<subathon_page::SubathonPage>, community: Option<community_page::CommunityPage>, points: Option<points_page::PointsPage>, emotes: Option<emotes_page::EmotesPage>, videoshare: Option<videoshare_page::VideoPage>, kickplays: Option<kickplays_page::KickPlaysPage>, chaos: Option<chaos_page::ChaosPage>, deck: Option<deck_page::DeckPage>, aichar: Option<aichar_page::AiCharPage>, clipper: Option<clipper_page::ClipperPage>, nowplaying: Option<nowplaying_page::NowPlayingPage>, look: settings_page::Look, settings: Result<settings_page::SettingsForm, String>) -> Self {
        Ui {
            tool: Signal::new(0),
            chat_tab: Signal::new(0),
            tts_tab: Signal::new(0),
            chat: Signal::new(Vec::new()),
            status: Signal::new(PlatformStatus::default()),
            server: Signal::new(None),
            log: Signal::new(Vec::new()),
            received: Signal::new(0),
            scroll: AutoScrollController::new(),
            log_scroll: AutoScrollController::new(),
            tts_log_scroll: AutoScrollController::new(),
            scrolls: std::array::from_fn(|_| ScrollController::default()),
            tts: Signal::new(TtsState::default()),
            tts_log: Signal::new(Vec::new()),
            tts_selected: Signal::new(None),
            tts_control,
            tts_form,
            voices_add,
            images,
            chatmod,
            avatar: Signal::new(String::new()),
            app: Rc::new(std::cell::RefCell::new(None)),
            float_scroll: AutoScrollController::new(),
            alerts,
            subathon,
            community,
            points,
            emotes,
            videoshare,
            kickplays,
            chaos,
            deck,
            aichar,
            clipper,
            nowplaying,
            themes: None,
            commands: None,
            summary: summary_page::SummaryPage::new(),
            clock: Signal::new(0),
            alert_log: Signal::new(Vec::new()),
            alert_scroll: AutoScrollController::new(),
            look,
            width: Rc::new(Cell::new(0.0)),
            settings,
            help: Signal::new(None),
            help_scroll: ScrollController::default(),
            preview: Signal::new(None),
            preview_sound: Signal::new(false),
            web: webview::WebPane::new(),
            welcome: None,
        }
    }

    /// Cada mensaje del chat pasa por las herramientas que lo usan.
    fn feed_chat(&self, message: &ChatMessage) {
        let now = hub::summary::now_secs();
        self.summary.stats.borrow_mut().add_chat(message, now);
        if let Some(page) = &self.chatmod {
            page.feed_chat(message);
        }
        if let Some(page) = &self.subathon {
            page.engine.borrow_mut().handle_chat(message, now);
        }
        if let Some(page) = &self.nowplaying {
            page.engine.borrow_mut().handle_chat(message, now);
        }
        if let Some(page) = &self.community {
            page.engine.borrow_mut().handle_chat(message);
        }
        if let Some(page) = &self.points {
            page.feed_chat(message);
        }
        commands_page::feed_chat(self, message);
        if let Some(page) = &self.emotes {
            page.feed_chat(message);
        }
        if let Some(page) = &self.videoshare {
            page.feed_chat(message);
        }
        if let Some(page) = &self.kickplays {
            page.feed_chat(message);
        }
        if let Some(page) = &self.chaos {
            page.feed_chat(message);
        }
        if let Some(page) = &self.aichar {
            page.feed_chat(message);
        }
        if let Some(page) = &self.clipper {
            page.feed_chat(message);
        }
    }

    fn feed_alert(&self, alert: &Alert) {
        let now = hub::summary::now_secs();
        self.summary.stats.borrow_mut().add_event(alert, now);
        if let Some(page) = &self.subathon {
            page.engine.borrow_mut().handle_alert(alert, now);
        }
        if let Some(page) = &self.community {
            page.engine.borrow_mut().handle_alert(alert);
        }
        if let Some(page) = &self.chaos {
            page.feed_alert(alert);
        }
        if let Some(page) = &self.deck {
            page.feed_alert(alert);
        }
        if let Some(page) = &self.aichar {
            page.feed_alert(alert);
        }
        if let Some(page) = &self.clipper {
            page.feed_alert(alert);
        }
        if let Some(page) = &self.points {
            page.feed_alert(alert);
        }
    }

    /// Aplica un lote de eventos del bus (una sola reconstrucción por lote).
    fn apply(&self, batch: Vec<HubEvent>) {
        let mut chats = Vec::new();
        let mut logs = Vec::new();
        let mut alert_logs = Vec::new();
        let mut status = None;
        let mut tts = None;
        let mut tts_logs = Vec::new();
        let mut n = 0;
        for ev in batch {
            match ev {
                HubEvent::Chat(m) => {
                    n += 1;
                    self.feed_chat(&m);
                    chats.push(Row::Chat(m));
                }
                HubEvent::Alert(a, in_chat) => {
                    self.feed_alert(&a);
                    let line = format!("＋ [{}] {} {}: {}", a.platform, a.kind, a.username, a.title);
                    alert_logs.push(line.clone());
                    logs.push(line);
                    if in_chat {
                        chats.push(Row::Alert(a));
                    }
                }
                HubEvent::Status(s) => status = Some(s),
                HubEvent::Log(l) => logs.push(l),
                HubEvent::Server(up) => {
                    self.server.set(Some(up));
                    if let Some(page) = &self.videoshare {
                        page.set_connected(up);
                    }
                }
                HubEvent::Video(result) => {
                    if let Some(page) = &self.videoshare {
                        page.job_done(result);
                    }
                }
                HubEvent::Overlay(event, data) => {
                    if let (Some(page), "videoshare_ended") = (&self.videoshare, event) {
                        page.ended(&data);
                    }
                    if let (Some(page), "aichar_done") = (&self.aichar, event) {
                        page.overlay_done(&data);
                    }
                }
                HubEvent::Tick => {
                    self.clock.update(|c| *c += 1);
                    if let Some(page) = &self.community {
                        page.tick();
                    }
                    if let Some(page) = &self.points {
                        page.tick();
                    }
                    if let Some(page) = &self.commands {
                        page.tick();
                    }
                    if let Some(page) = &self.kickplays {
                        page.tick();
                    }
                    if let Some(page) = &self.aichar {
                        page.tick();
                    }
                    if let Some(page) = &self.clipper {
                        page.tick();
                    }
                }
                HubEvent::AiChar(event) => {
                    if let Some(page) = &self.aichar {
                        page.on_event(event);
                    }
                }
                HubEvent::Neural(event) => self.voices_add.on_event(self, event),
                HubEvent::Mic(event) => {
                    if let Some(page) = &self.aichar {
                        page.on_mic(event);
                    }
                }
                HubEvent::KickAccount(event) => {
                    if let Some(page) = &self.chatmod {
                        page.on_event(event);
                    }
                }
                HubEvent::AlertSource(event) => {
                    if let Some(form) = &self.alerts {
                        form.on_source(event);
                    }
                }
                HubEvent::Image(url, bytes) => self.images.loaded(url, bytes.as_ref().map(|b| b.as_slice())),
                HubEvent::ProfilePic(url) => self.avatar.set(url),
                HubEvent::KickProbe(user, found) => {
                    if let Some(page) = &self.welcome {
                        page.on_probe(&user, found);
                    }
                }
                HubEvent::Clip(event) => {
                    if let Some(page) = &self.clipper {
                        page.on_event(event);
                    }
                }
                HubEvent::Obs(event) => {
                    if let Some(page) = &self.clipper {
                        page.on_obs(&event);
                    }
                    if let Some(page) = &self.deck {
                        page.on_obs(event);
                    }
                }
                HubEvent::Hotkey(event) => {
                    if let Some(page) = &self.deck {
                        page.on_hotkey(event);
                    }
                }
                HubEvent::Chaos(event) => {
                    if let Some(page) = &self.chaos {
                        page.on_link(event);
                    }
                }
                HubEvent::VideoTick => {
                    if let Some(page) = &self.clipper {
                        page.video_tick();
                    }
                }
                HubEvent::FastTick => {
                    if let Some(page) = &self.clipper {
                        let open = tools::tools().nth(self.tool.peek()).is_some_and(|t| t.key == "clipper");
                        page.fast_tick(open, self.look.window.borrow().as_ref());
                    }
                    if let Some(page) = &self.deck {
                        page.fast_tick();
                    }
                    if let Some(page) = &self.chaos {
                        page.fast_tick();
                    }
                    if let Some(page) = &self.points {
                        page.fast_tick();
                    }
                    if let Some(page) = &self.emotes {
                        page.fast_tick();
                    }
                    if let Some(page) = &self.videoshare {
                        page.fast_tick();
                    }
                }
                HubEvent::Emotes(generation, results) => {
                    if let Some(page) = &self.emotes {
                        page.loaded(generation, results);
                        if let Some(points) = &self.points {
                            points.casino.borrow_mut().emotes = page.pool();
                        }
                    }
                }
                HubEvent::Media(sessions) => {
                    if let Some(page) = &self.nowplaying {
                        page.set_sessions(sessions);
                    }
                }
                HubEvent::BackupNotice(ok, content) => {
                    if let Ok(form) = &self.settings {
                        form.backup_notice(ok, content);
                    }
                }
                HubEvent::Tts(s) => tts = Some(s),
                HubEvent::TtsLog(l) => tts_logs.push(l),
            }
        }
        if let Some(page) = &self.subathon {
            page.sync();
        }
        if let Some(page) = &self.nowplaying {
            page.sync();
        }
        if let Some(page) = &self.themes {
            page.sync();
        }
        deck_page::sync(self);
        if let Some(page) = &self.chatmod {
            page.sync();
        }
        if let Some(form) = &self.alerts {
            form.sync();
        }
        if let Some(page) = &self.clipper {
            page.sync();
        }
        if let Some(page) = &self.aichar {
            page.sync(self);
        }
        if let Some(page) = &self.community {
            page.sync();
            if let Some(points) = &self.points {
                points.reward_prediction(page.engine.borrow_mut().take_hits());
            }
        }
        if let Some(page) = &self.points {
            page.sync();
        }
        if let Some(page) = &self.commands {
            page.sync();
        }
        if let Some(page) = &self.emotes {
            page.sync();
        }
        if let Some(page) = &self.kickplays {
            page.sync();
        }
        if let Some(page) = &self.chaos {
            page.sync();
            if let Some(community) = &self.community {
                // Con una votación abierta, los números del chat son votos del Chaos
                community.engine.borrow_mut().numbers_blocked = page.voting();
            }
        }
        if let Some(page) = &self.videoshare {
            page.sync();
            if let Some(nowplaying) = &self.nowplaying {
                nowplaying.engine.borrow_mut().set_request(page.track(), hub::summary::now_secs());
            }
        }
        if !chats.is_empty() {
            self.chat.update(|list| {
                list.extend(chats);
                let extra = list.len().saturating_sub(MAX_CHAT);
                list.drain(..extra);
            });
            self.received.update(|r| *r += n);
        }
        if !logs.is_empty() {
            self.log.update(|list| {
                list.extend(logs);
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
        if !alert_logs.is_empty() {
            self.alert_log.update(|list| {
                list.extend(alert_logs);
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
        if let Some(s) = status {
            if let Some(page) = &self.chatmod {
                page.on_status(s.kick && s.kick_user_id.is_some());
            }
            self.status.set(s);
        }
        if let Some(s) = tts {
            self.tts_form.sync(&s);
            self.tts.set(s);
        }
        if !tts_logs.is_empty() {
            self.tts_log.update(|list| {
                list.extend(tts_logs);
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
    }
}

/// La carpeta `backend` del proyecto en Python: HUB_BACKEND o, si no, buscándola hacia arriba.
fn find_backend() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("HUB_BACKEND") {
        return Some(PathBuf::from(dir));
    }
    let starts = [std::env::current_dir().ok(), std::env::current_exe().ok()];
    for start in starts.into_iter().flatten() {
        for dir in start.ancestors() {
            let candidate = dir.join("streamer_hub").join("backend");
            if candidate.join("tools.json").is_file() {
                return Some(candidate);
            }
        }
    }
    None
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

/// Conecta una plataforma a su canal (vacío: queda sin conectar).
fn connect(platform: Platform, bus: &Bus, channel: String, relay: &Option<(String, String)>) -> tokio::task::JoinHandle<()> {
    match platform {
        // Con sesión en el relay oficial, Kick llega por ahí
        Platform::Kick => match relay {
            Some((url, session)) => hub::kick_account::spawn_relay_chat(bus.clone(), url.clone(), session.clone()),
            None => hub::kick::spawn(bus.clone(), channel),
        },
        Platform::Tiktok => hub::tiktok::spawn(bus.clone(), channel),
        Platform::Twitch => hub::twitch::spawn(bus.clone(), channel),
        Platform::Youtube => hub::youtube::spawn(bus.clone(), channel),
    }
}

/// El canal de esa plataforma: la variable de entorno de prueba o el guardado.
fn channel_of(platform: Platform, accounts: &Accounts) -> String {
    let variable = match platform {
        Platform::Kick => "HUB_KICK",
        Platform::Tiktok => "HUB_TIKTOK",
        Platform::Twitch => "HUB_TWITCH",
        Platform::Youtube => "HUB_YOUTUBE",
    };
    std::env::var(variable).ok().filter(|c| !c.is_empty()).unwrap_or_else(|| account_of(platform, accounts).to_string())
}

fn account_of(platform: Platform, accounts: &Accounts) -> &str {
    match platform {
        Platform::Kick => &accounts.kick,
        Platform::Tiktok => &accounts.tiktok,
        Platform::Twitch => &accounts.twitch,
        Platform::Youtube => &accounts.youtube,
    }
}

/// Baja una imagen para la ventana, con un tope para que un link raro no llene la memoria.
async fn fetch_image(http: &reqwest::Client, url: &str) -> Option<Vec<u8>> {
    const MAX_IMAGE: usize = 6 * 1024 * 1024;
    let mut response = http.get(url).send().await.ok()?.error_for_status().ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_IMAGE {
            return None;
        }
    }
    Some(bytes)
}

/// Hilo de red: arranca el servidor y las plataformas, y manda los eventos del bus a la ventana en lotes.
fn network(
    emit: Box<dyn Fn(Vec<HubEvent>) + Send>,
    config: Result<Arc<Config>, String>,
    tts_commands: UnboundedReceiver<TtsCommand>,
    mut net: UnboundedReceiver<NetCommand>,
    media: Option<Arc<AtomicBool>>,
) {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime de tokio");
    rt.block_on(async move {
        let bus = Bus::new();
        let mut rx = bus.subscribe();
        let config = match config {
            Ok(c) => c,
            Err(e) => {
                emit(vec![HubEvent::Server(false), HubEvent::Log(format!("× {e}"))]);
                return;
            }
        };
        let mut flush = tokio::time::interval(Duration::from_millis(100));
        let mut second = tokio::time::interval(Duration::from_secs(1));
        let mut quarter = tokio::time::interval(Duration::from_millis(250));
        let mut video = tokio::time::interval(Duration::from_millis(33));
        video.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut pending: Vec<HubEvent> = Vec::new();
        match hub::server::start(config.clone(), bus.clone()).await {
            Ok(()) => pending.push(HubEvent::Server(true)),
            Err(e) => {
                pending.push(HubEvent::Server(false));
                pending.push(HubEvent::Log(format!("× {e}")));
            }
        }
        let mut accounts = config.accounts();
        if accounts.kick.is_empty() && std::env::var("HUB_KICK").is_err() {
            pending.push(HubEvent::Log("※ Sin canal de Kick: cargalo en Chat → Panel".into()));
        }
        let relay_url = config.section("kick_relay", &serde_json::json!({}))["url"].as_str().unwrap_or("").to_string();
        let mut relay = hub::kick_account::relay_session(config.store.dir(), &relay_url);
        let (relay_tx, mut relay_changed) = unbounded_channel();
        let kick_account = hub::kick_account::spawn(config.store.dir().to_path_buf(), &relay_url, bus.clone(), relay_tx);
        let alert_sources = hub::alert_sources::spawn(config.store.dir().to_path_buf(), bus.clone());
        let whisper = hub::whisper::Whisper::default();
        let mic = {
            let bus = bus.clone();
            hub::mic::spawn(whisper.clone(), move |event| bus.send_app(HubEvent::Mic(event)))
        };
        let mut connections: Vec<(Platform, tokio::task::JoinHandle<()>)> =
            Platform::ALL.iter().map(|p| (*p, connect(*p, &bus, channel_of(*p, &accounts), &relay))).collect();
        let _tts = tts_service::spawn(bus.clone(), config.clone(), tts_commands);
        if let Some(watching) = media {
            let bus = bus.clone();
            hub::nowplaying::watch(watching, move |sessions| bus.send_app(HubEvent::Media(sessions)));
        }
        let images_http = reqwest::Client::builder().user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)").timeout(Duration::from_secs(20)).build().expect("cliente HTTP");
        let mut chaos_link: Option<tokio::sync::mpsc::UnboundedSender<String>> = None;
        let obs = {
            let bus = bus.clone();
            hub::obs::spawn(move |event| bus.send_app(HubEvent::Obs(event)))
        };
        let mut clip_links = {
            let bus = bus.clone();
            hub::clip_sources::Links::new(move |event| bus.send_app(HubEvent::Clip(event)), obs.clone(), whisper.clone(), hub::youtube_upload::YouTube::new(config.store.dir()))
        };
        let hotkeys = {
            let bus = bus.clone();
            hub::hotkeys::spawn(move |event| bus.send_app(HubEvent::Hotkey(event)))
        };
        loop {
            tokio::select! {
                ev = rx.recv() => match ev {
                    Ok(ev) => pending.push(ev),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        pending.push(HubEvent::Log(format!("△ La ventana se atrasó: se saltearon {n} eventos")));
                    }
                    Err(_) => break,
                },
                Some(change) = relay_changed.recv() => {
                    relay = change;
                    for (platform, task) in connections.iter_mut().filter(|(p, _)| *p == Platform::Kick) {
                        task.abort();
                        bus.set_platform(*platform, false, "");
                        *task = connect(*platform, &bus, account_of(*platform, &accounts).to_string(), &relay);
                    }
                }
                Some(command) = net.recv() => match command {
                    NetCommand::Reconnect(saved) => {
                        for (platform, task) in &mut connections {
                            let by_relay = *platform == Platform::Kick && relay.is_some();
                            if !by_relay && account_of(*platform, &saved) != account_of(*platform, &accounts) {
                                task.abort();
                                bus.set_platform(*platform, false, "");
                                *task = connect(*platform, &bus, account_of(*platform, &saved).to_string(), &relay);
                            }
                        }
                        accounts = saved;
                    }
                    NetCommand::Mic(order) => mic.send(order),
                    NetCommand::AiPlayed(id, result) => bus.send_app(HubEvent::AiChar(hub::aichar::AiEvent::Played(id, result))),
                    NetCommand::KickAccount(order) => {
                        let _ = kick_account.send(order);
                    }
                    NetCommand::AlertSource(order) => {
                        let _ = alert_sources.send(order);
                    }
                    NetCommand::FetchImage(url) => {
                        let (bus, http) = (bus.clone(), images_http.clone());
                        tokio::spawn(async move {
                            let bytes = fetch_image(&http, &url).await;
                            bus.send_app(HubEvent::Image(url, bytes.map(Arc::new)));
                        });
                    }
                    NetCommand::FetchProfile(username) => {
                        let bus = bus.clone();
                        tokio::spawn(async move {
                            let url = if username.is_empty() { None } else { hub::kick::profile_pic(&username).await };
                            bus.send_app(HubEvent::ProfilePic(url.unwrap_or_default()));
                        });
                    }
                    NetCommand::ProbeKick(username) => {
                        let bus = bus.clone();
                        tokio::spawn(async move {
                            let found = hub::kick::channel_exists(&username).await;
                            bus.send_app(HubEvent::KickProbe(username, found));
                        });
                    }
                    NetCommand::ConfigChanged => bus.emit_overlays("config_changed", &()),
                    NetCommand::OverlayState(event, state) => bus.set_overlay_state(event, state),
                    NetCommand::OverlayTheme(settings) => bus.set_overlay_theme(settings),
                    NetCommand::OverlayEvent(event, data) => bus.emit_overlays(event, &data),
                    NetCommand::AiLlm { id, cfg, system, messages } => {
                        let bus = bus.clone();
                        tokio::spawn(async move {
                            let reply = hub::aichar_llm::complete(&cfg, &system, &messages).await;
                            bus.send_app(HubEvent::AiChar(hub::aichar::AiEvent::Llm(id, reply)));
                        });
                    }
                    NetCommand::AiTest(cfg) => {
                        let bus = bus.clone();
                        tokio::spawn(async move {
                            let question = [hub::aichar_llm::Turn { assistant: false, text: "Decí «hola».".to_string() }];
                            let reply = hub::aichar_llm::complete(&cfg, "Contestá con una sola palabra.", &question).await;
                            bus.send_app(HubEvent::AiChar(hub::aichar::AiEvent::Test(reply)));
                        });
                    }
                    NetCommand::AiCore(root) => {
                        let bus = bus.clone();
                        tokio::spawn(async move {
                            let result = hub::aichar::download_cubism_core(root).await;
                            bus.send_app(HubEvent::AiChar(hub::aichar::AiEvent::Core(result)));
                        });
                    }
                    NetCommand::Clipper(order) => clip_links.handle(order),
                    NetCommand::NeuralDownload(key) => {
                        let bus = bus.clone();
                        tokio::spawn(async move {
                            let progress = bus.clone();
                            let result = hub::tts_external::download_neural(key, move |f| progress.send_app(HubEvent::Neural(hub::tts_external::NeuralEvent::Progress(f)))).await;
                            bus.send_app(HubEvent::Neural(hub::tts_external::NeuralEvent::Done(result)));
                        });
                    }
                    NetCommand::Obs(command) => {
                        let _ = obs.send(command);
                    }
                    NetCommand::Hotkeys(bindings) => {
                        if let Some(thread) = &hotkeys {
                            thread.sync(bindings);
                        }
                    }
                    NetCommand::ChaosLink(order) => {
                        // Soltar el canal cierra la conexión anterior
                        chaos_link = None;
                        if let hub::chaos::LinkOrder::Start { port, app_connects } = order {
                            let (sender, outgoing) = tokio::sync::mpsc::unbounded_channel();
                            chaos_link = Some(sender);
                            let bus = bus.clone();
                            tokio::spawn(async move {
                                let emit = move |event| bus.send_app(HubEvent::Chaos(event));
                                if app_connects {
                                    hub::chaos::link::connect(port, outgoing, emit).await;
                                } else {
                                    hub::chaos::link::serve(port, outgoing, emit).await;
                                }
                            });
                        }
                    }
                    NetCommand::ChaosSend(text) => {
                        if let Some(link) = &chaos_link {
                            let _ = link.send(text);
                        }
                    }
                    NetCommand::VideoJob(job) => {
                        let bus = bus.clone();
                        tokio::spawn(async move { bus.send_app(HubEvent::Video(hub::videoshare::run_job(job).await)) });
                    }
                    NetCommand::LoadEmotes(generation, sources) => {
                        let bus = bus.clone();
                        tokio::spawn(async move {
                            let results = hub::emotes::fetch_all(sources).await;
                            bus.send_app(HubEvent::Emotes(generation, results));
                        });
                    }
                    NetCommand::AlertsChanged => bus.emit_overlays("alerts_config", &config.alerts_config()),
                    NetCommand::TestAlert(event) => bus.alert(event, false),
                    NetCommand::BackupNotice(ok, content) => pending.push(HubEvent::BackupNotice(ok, content)),
                },
                _ = second.tick() => pending.push(HubEvent::Tick),
                _ = quarter.tick() => pending.push(HubEvent::FastTick),
                _ = video.tick() => {
                    if hub::clip_player::take_dirty() {
                        emit(vec![HubEvent::VideoTick]);
                    }
                }
                _ = flush.tick() => {
                    if !pending.is_empty() {
                        emit(std::mem::take(&mut pending));
                    }
                }
            }
        }
    });
}

fn full_width(height: f32) -> LayoutSize<Dimension> {
    LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(height) }
}

fn nav_item(number: &str, name: &str, selected: bool, on_click: impl Fn() + 'static) -> BoxedWidget {
    let outer = Style { size: full_width(30.0), flex_shrink: 0.0, ..column(0.0) };
    let middle = Style {
        flex_grow: 1.0,
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto },
        align_items: Some(AlignItems::Stretch),
        ..row(0.0)
    };
    let content = pad(
        Style { flex_grow: 1.0, align_items: Some(AlignItems::Center), ..row(0.0) },
        0.0,
        8.0,
        0.0,
        if selected { 15.0 } else { 18.0 },
    );
    let number_style = Style { size: fixed(28.0, 18.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(0.0) };
    let number = RawView::new(number_style).child(Box::new(label(number, if selected { pal().shu_text } else { pal().ink_3 }, 12.0).font_family(F_DISPLAY)));
    let content = RawView::new(content).child(Box::new(number)).child(Box::new(label(name, if selected { pal().ink } else { pal().ink_2 }, 13.0).bold(selected)));
    let mut body = RawView::new(middle);
    if selected {
        let edge = Style { size: LayoutSize { width: Dimension::Length(3.0), height: Dimension::Auto }, flex_shrink: 0.0, ..Default::default() };
        body = body.child(Box::new(RawView::new(edge).background(pal().shu)));
    }
    let body = body.child(Box::new(content));
    let item = RawButton::new(outer, on_click).background(if selected { pal().panel } else { TRANSPARENT });
    if selected {
        Box::new(item.child(hairline(pal().line)).child(Box::new(body)).child(hairline(pal().line)))
    } else {
        Box::new(item.hover_style(StateStyle::new().background(pal().hover)).child(Box::new(body)))
    }
}

fn sidebar(ui: &Ui) -> BoxedWidget {
    let brand_style = pad(Style { size: full_width(71.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(11.0) }, 20.0, 14.0, 13.0, 18.0);
    let names = Style { flex_shrink: 0.0, ..column(1.0) };
    let brand = RawView::new(brand_style).child(pages::brand_logo(38.0)).child(Box::new(
        RawView::new(names)
            .child(Box::new(label("Streamer Hub", pal().ink, 16.0).font_family(F_DISPLAY)))
            .child(Box::new(label("de Uplifto", pal().ink_3, 11.0))),
    ));

    let active = ui.tool.get();
    let mut items: Vec<BoxedWidget> = Vec::new();
    let mut index = 0;
    for entry in tools::INDEX {
        match entry {
            tools::Entry::Section(name) => {
                let style = pad(Style { size: full_width(27.0), align_items: Some(AlignItems::End), flex_shrink: 0.0, ..row(0.0) }, 0.0, 18.0, 4.0, 18.0);
                items.push(Box::new(RawView::new(style).child(Box::new(caption(name)))));
            }
            tools::Entry::Tool(tool) => {
                if tool.key == "settings" {
                    let style = pad(Style { size: full_width(17.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(0.0) }, 0.0, 18.0, 0.0, 18.0);
                    items.push(Box::new(RawView::new(style).child(hairline(pal().line))));
                }
                let select = ui.tool.clone();
                let i = index;
                items.push(nav_item(tool.number, tool.nav, active == i, move || select.set(i)));
                index += 1;
            }
        }
    }
    let list_style = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) }, ..Default::default() };
    let list = ScrollView::controlled(list_style, ui.scrolls[3].clone()).with_children(items);

    let name = ui.settings.as_ref().map(|form| form.profile()).unwrap_or_default();
    let (shown, handle) = if name.is_empty() {
        ("Sin perfil".to_string(), "Vinculalo en Ajustes".to_string())
    } else {
        (name.clone(), format!("@{}", name.to_lowercase()))
    };
    let initial: String = name.chars().next().map_or("?".into(), |c| c.to_uppercase().collect());
    let avatar_style = Style {
        size: fixed(36.0, 36.0),
        justify_content: Some(JustifyContent::Center),
        align_items: Some(AlignItems::Center),
        flex_shrink: 0.0,
        ..row(0.0)
    };
    let photo = Some(ui.avatar.get()).filter(|url| !url.is_empty()).and_then(|url| ui.images.url(&url));
    let avatar: BoxedWidget = match photo {
        Some(data) => images::picture(data, 36.0, 36.0, creamui_image::ImageFit::Cover),
        None => Box::new(RawView::new(avatar_style).background(pal().hover).border(pal().line_strong, 1.0).child(Box::new(label(initial, pal().ink_2, 17.0).font_family(F_DISPLAY)))),
    };
    let theme_style = pad(Style { size: full_width(38.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(10.0) }, 0.0, 14.0, 8.0, 18.0);
    let theme_row = RawView::new(theme_style).child(Box::new(label("Tema", pal().ink_2, 13.0))).child(ui.look.selector());
    let profile_style = pad(Style { size: full_width(56.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(10.0) }, 0.0, 14.0, 0.0, 18.0);
    let profile = RawView::new(profile_style).child(avatar).child(Box::new(
        RawView::new(Style { flex_shrink: 0.0, ..column(0.0) })
            .child(Box::new(label(shown, pal().ink, 13.0).bold(true)))
            .child(Box::new(label(handle, pal().ink_3, 12.0))),
    ));

    let style = Style { size: LayoutSize { width: Dimension::Length(SIDEBAR_WIDTH - 1.0), height: Dimension::Percent(1.0) }, flex_shrink: 0.0, ..column(0.0) };
    let rail = RawView::new(style)
        .background(pal().sidebar)
        .child(Box::new(brand))
        .child(Box::new(list))
        .child(hairline(pal().line))
        .child(Box::new(profile))
        .child(Box::new(theme_row));
    let edge = Style { size: LayoutSize { width: Dimension::Length(1.0), height: Dimension::Percent(1.0) }, flex_shrink: 0.0, ..Default::default() };
    let outer = Style { size: LayoutSize { width: Dimension::Length(SIDEBAR_WIDTH), height: Dimension::Percent(1.0) }, flex_shrink: 0.0, ..row(0.0) };
    Box::new(RawView::new(outer).child(Box::new(rail)).child(Box::new(RawView::new(edge).background(pal().line))))
}

/// Barra inferior con el filete doble: servidor, plataformas y puertos.
fn status_bar(ui: &Ui) -> BoxedWidget {
    let (light, _) = pages::server_light(ui.server.get());
    let status = ui.status.get();
    let mut badges = vec![plain_badge(light, "Servidor")];
    badges.extend(Platform::ALL.iter().map(|p| plain_badge(pages::platform_light(&status, *p).0, p.label())));
    badges.push(spacer());
    if let Ok(form) = &ui.settings {
        badges.push(Box::new(label("Puertos locales", pal().ink_3, 12.0)));
        badges.push(Box::new(label(form.port_summary(), pal().ai, 12.0)));
    }
    let style = pad(Style { size: full_width(27.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(18.0) }, 0.0, 14.0, 0.0, 16.0);
    let gap = Style { size: full_width(1.0), flex_shrink: 0.0, ..Default::default() };
    let outer = Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, flex_shrink: 0.0, ..column(0.0) };
    Box::new(
        RawView::new(outer)
            .background(pal().sidebar)
            .child(hairline(pal().line_strong))
            .child(Box::new(RawView::new(gap)))
            .child(hairline(pal().line_strong))
            .child(Box::new(RawView::new(style).with_children(badges))),
    )
}

/// Lo que va a la derecha del título: el estado y los botones de ayuda y vista previa.
fn header_actions(ui: &Ui, tool: &tools::Tool, help_open: bool, preview_open: bool) -> Option<BoxedWidget> {
    let index = ui.tool.get();
    let mut items: Vec<BoxedWidget> = pages::tool_badge(ui, tool.key).into_iter().collect();
    if preview_page::has_preview(tool.key) && !help_open {
        let preview = ui.preview.clone();
        let name = if preview_open { "Ocultar vista previa" } else { "Vista previa" };
        items.push(small_button(name, Kind::Normal, move || preview.set((!preview_open).then_some(index))));
    }
    if help_page::has_help(tool.key) {
        let help = ui.help.clone();
        items.push(small_button(if help_open { "Volver" } else { "Ayuda" }, Kind::Normal, move || help.set((!help_open).then_some(index))));
    }
    (!items.is_empty()).then(|| Box::new(RawView::new(Style { align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(8.0) }).with_children(items)) as BoxedWidget)
}

/// La herramienta con su vista previa al costado.
fn with_preview(ui: &Ui, key: &str, body: BoxedWidget) -> BoxedWidget {
    let main = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Percent(1.0) }, ..column(0.0) };
    let outer = Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) },
        align_items: Some(AlignItems::Stretch),
        ..row(0.0)
    };
    Box::new(RawView::new(outer).child(Box::new(RawView::new(main).child(body))).child(preview_page::side(ui, key)))
}

fn tool_body(ui: &Ui, tool: &tools::Tool) -> BoxedWidget {
    match tool.key {
        "home" => pages::home(ui),
        "multichat" => pages::chat(ui),
        "tts" => tts_page::page(ui),
        "alerts" => alerts_page::page(ui),
        "subathon" => subathon_page::page(ui),
        "community" => community_page::page(ui),
        "videoshare" => videoshare_page::page(ui),
        "kickplays" => kickplays_page::page(ui),
        "chaos" => chaos_page::page(ui),
        "deck" => deck_page::page(ui),
        "aichar" => aichar_page::page(ui),
        "clipper" => clipper_page::page(ui),
        "emotes" => emotes_page::page(ui),
        "points" => points_page::page(ui),
        "nowplaying" => nowplaying_page::page(ui),
        "themes" => themes_page::page(ui),
        "commands" => commands_page::page(ui),
        "summary" => summary_page::page(ui),
        "settings" => match &ui.settings {
            Ok(form) => settings_page::page(form),
            Err(e) => paragraph(format!("× {e}"), pal().err_ink, 13.0),
        },
        _ => pages::pending(tool),
    }
}

fn content(ui: &Ui, tool: &tools::Tool) -> BoxedWidget {
    let index = ui.tool.get();
    let help_open = ui.help.get() == Some(index) && help_page::has_help(tool.key);
    let preview_open = !help_open && ui.preview.get() == Some(index) && preview_page::has_preview(tool.key);
    let body = if help_open {
        help_page::page(tool.key, &ui.help_scroll)
    } else if preview_open {
        set_stacked(true);
        let body = tool_body(ui, tool);
        set_stacked(false);
        with_preview(ui, tool.key, body)
    } else {
        tool_body(ui, tool)
    };
    let header = tool_header(tool.number, tool.title, tool.description, header_actions(ui, tool, help_open, preview_open));
    let mut page = vec![header];
    if help_open || !matches!(tool.key, "multichat" | "commands" | "tts" | "alerts" | "subathon" | "community" | "points" | "emotes" | "videoshare" | "chaos" | "deck" | "aichar" | "clipper") {
        page.push(hairline(pal().line_strong));
    }
    page.push(body);
    let style = Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Percent(1.0) },
        ..column(0.0)
    };
    Box::new(RawView::new(style).background(pal().paper).with_children(page))
}

fn main() {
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
    win::start(saved["tray"].as_bool().unwrap_or(false), minimized);
    let voices_add = voices_page::VoicesAdd::new(net_tx.clone());
    let images = images::Images::new(net_tx.clone());
    let chatmod = config.as_ref().ok().map(|c| chatmod_page::ChatModPage::new(c.clone(), net_tx.clone()));
    if let Ok(c) = &config {
        let _ = net_tx.send(NetCommand::FetchProfile(c.kick_username()));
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
    let form = config.clone().map(|c| settings_page::SettingsForm::new(c, net_tx, look.clone()));
    let welcome = form.as_ref().is_ok_and(|form| form.should_welcome());
    let mut ui = Ui::new(tts_control, tts_page::TtsForm::new(&tts_settings), voices_add, images, chatmod, alerts, subathon, community, points, emotes, videoshare, kickplays, chaos, deck, aichar, clipper, nowplaying, look, form);
    ui.welcome = Some(welcome_page::Welcome::new(welcome));
    ui.themes = themes;
    ui.commands = commands;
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
                    let main = match ui.welcome.as_ref().filter(|page| page.open.get()) {
                        Some(page) => RawView::new(main_style).child(welcome_page::page(&ui, page)),
                        None => RawView::new(main_style).child(sidebar(&ui)).child(content(&ui, tool)),
                    };
                    ui.web.finish();
                    Box::new(RawView::new(root).background(pal().paper).child(Box::new(main)).child(status_bar(&ui)))
                },
            );
        })
        .run();
    win::shutdown();
}

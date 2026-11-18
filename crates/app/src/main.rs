//! Streamer Hub de Uplifto, en Rust.
//!
//! Un hilo con tokio corre el servidor de overlays y las conexiones a las plataformas; la ventana
//! (CreamUI) recibe lo que pasa por el bus en lotes cada 100 ms (`spawn_stream`), así repinta
//! como mucho 10 veces por segundo por más rápido que venga el chat.
//!
//! Variables de entorno (de prueba; lo normal es cargar los canales en Chat → Panel):
//! - `HUB_BACKEND`: carpeta `backend` del Streamer Hub en Python (overlays, tools.json, config.json).
//! - `HUB_KICK`, `HUB_TWITCH`, `HUB_YOUTUBE`, `HUB_TIKTOK`: canal de cada plataforma al abrir la app.
//! - `HUB_DATA_DIR`: carpeta de los ajustes (si no, `%APPDATA%\\Streamer Hub\\rust`).
//! - `HUB_PORT_OFFSET`: corre los puertos (por ej. 100) para convivir con la app en Python.
//! - `HUB_AUTOSTART_KEY`: otra clave del registro para probar el inicio con Windows.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chat_text;
mod kit;
mod pages;
mod settings_page;
mod theme;
mod tools;
mod tts_page;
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
    pub look: settings_page::Look,
    /// Ancho de la ventana en el último dibujo.
    pub width: Rc<Cell<f32>>,
    pub settings: Result<settings_page::SettingsForm, String>,
}

impl Ui {
    fn new(tts_control: TtsControl, tts_form: tts_page::TtsForm, look: settings_page::Look, settings: Result<settings_page::SettingsForm, String>) -> Self {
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
            look,
            width: Rc::new(Cell::new(0.0)),
            settings,
        }
    }

    /// Aplica un lote de eventos del bus (una sola reconstrucción por lote).
    fn apply(&self, batch: Vec<HubEvent>) {
        let mut chats = Vec::new();
        let mut logs = Vec::new();
        let mut status = None;
        let mut tts = None;
        let mut tts_logs = Vec::new();
        let mut n = 0;
        for ev in batch {
            match ev {
                HubEvent::Chat(m) => {
                    n += 1;
                    chats.push(Row::Chat(m));
                }
                HubEvent::Alert(a, in_chat) => {
                    logs.push(format!("＋ [{}] {} {}: {}", a.platform, a.kind, a.username, a.title));
                    if in_chat {
                        chats.push(Row::Alert(a));
                    }
                }
                HubEvent::Status(s) => status = Some(s),
                HubEvent::Log(l) => logs.push(l),
                HubEvent::Server(up) => self.server.set(Some(up)),
                HubEvent::BackupNotice(ok, content) => {
                    if let Ok(form) = &self.settings {
                        form.backup_notice(ok, content);
                    }
                }
                HubEvent::Tts(s) => tts = Some(s),
                HubEvent::TtsLog(l) => tts_logs.push(l),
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
        if let Some(s) = status {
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
    let backend = find_backend().ok_or("No encontré la carpeta backend (definí HUB_BACKEND)")?;
    let offset = std::env::var("HUB_PORT_OFFSET").ok().and_then(|o| o.parse().ok()).unwrap_or(0);
    Config::load(&backend, offset).map(Arc::new)
}

/// Conecta una plataforma a su canal (vacío: queda sin conectar).
fn connect(platform: Platform, bus: &Bus, channel: String) -> tokio::task::JoinHandle<()> {
    match platform {
        Platform::Kick => hub::kick::spawn(bus.clone(), channel),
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

/// Hilo de red: arranca el servidor y las plataformas, y manda los eventos del bus a la ventana en lotes.
fn network(
    emit: Box<dyn Fn(Vec<HubEvent>) + Send>,
    config: Result<Arc<Config>, String>,
    tts_commands: UnboundedReceiver<TtsCommand>,
    mut net: UnboundedReceiver<NetCommand>,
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
        let mut connections: Vec<(Platform, tokio::task::JoinHandle<()>)> =
            Platform::ALL.iter().map(|p| (*p, connect(*p, &bus, channel_of(*p, &accounts)))).collect();
        let _tts = tts_service::spawn(bus.clone(), config.clone(), tts_commands);
        loop {
            tokio::select! {
                ev = rx.recv() => match ev {
                    Ok(ev) => pending.push(ev),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        pending.push(HubEvent::Log(format!("△ La ventana se atrasó: se saltearon {n} eventos")));
                    }
                    Err(_) => break,
                },
                Some(command) = net.recv() => match command {
                    NetCommand::Reconnect(saved) => {
                        for (platform, task) in &mut connections {
                            if account_of(*platform, &saved) != account_of(*platform, &accounts) {
                                task.abort();
                                bus.set_platform(*platform, false, "");
                                *task = connect(*platform, &bus, account_of(*platform, &saved).to_string());
                            }
                        }
                        accounts = saved;
                    }
                    NetCommand::ConfigChanged => bus.emit_overlays("config_changed", &()),
                    NetCommand::BackupNotice(ok, content) => pending.push(HubEvent::BackupNotice(ok, content)),
                },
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
    let brand = RawView::new(brand_style).child(seal("U", 38.0)).child(Box::new(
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
    let avatar = RawView::new(avatar_style).background(pal().hover).border(pal().line_strong, 1.0).child(Box::new(label(initial, pal().ink_2, 17.0).font_family(F_DISPLAY)));
    let theme_style = pad(Style { size: full_width(38.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(10.0) }, 0.0, 14.0, 8.0, 18.0);
    let theme_row = RawView::new(theme_style).child(Box::new(label("Tema", pal().ink_2, 13.0))).child(ui.look.selector());
    let profile_style = pad(Style { size: full_width(56.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(10.0) }, 0.0, 14.0, 0.0, 18.0);
    let profile = RawView::new(profile_style).child(Box::new(avatar)).child(Box::new(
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

fn content(ui: &Ui, tool: &tools::Tool) -> BoxedWidget {
    let body = match tool.key {
        "home" => pages::home(ui),
        "multichat" => pages::chat(ui),
        "tts" => tts_page::page(ui),
        "settings" => match &ui.settings {
            Ok(form) => settings_page::page(form),
            Err(e) => paragraph(format!("× {e}"), pal().err_ink, 13.0),
        },
        _ => pages::pending(tool),
    };
    let header = tool_header(tool.number, tool.title, tool.description, pages::tool_badge(ui, tool.key));
    let mut page = vec![header];
    if !matches!(tool.key, "multichat" | "tts") {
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
    tracing_subscriber::fmt().with_env_filter("info,hub=info").init();
    register_fonts();
    let (tts_control, tts_commands) = tts_service::channel();
    let (net_tx, net) = unbounded_channel();
    let config = load_config();
    let tts_settings = config.as_ref().map_or_else(|_| hub::tts::default_settings(), |c| c.tts_settings());
    let look = settings_page::Look::load(config.as_ref().ok().cloned());
    let saved = config.as_ref().map(|c| c.store.settings()).unwrap_or_default();
    let minimized = std::env::args().any(|a| a == win::MINIMIZED_ARG) || saved["start_minimized"].as_bool().unwrap_or(false);
    win::start(saved["tray"].as_bool().unwrap_or(false), minimized);
    let form = config.clone().map(|c| settings_page::SettingsForm::new(c, net_tx, look.clone()));
    let ui = Ui::new(tts_control, tts_page::TtsForm::new(&tts_settings), look, form);
    let theme = uplifto();

    AppBuilder::new()
        .on_started(move |app| {
            let sink = ui.clone();
            app.spawn_stream(move |emit| network(emit, config, tts_commands, net), move |batch: Vec<HubEvent>| sink.apply(batch));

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
                    Box::new(
                        RawView::new(root)
                            .background(pal().paper)
                            .child(Box::new(RawView::new(main_style).child(sidebar(&ui)).child(content(&ui, tool))))
                            .child(status_bar(&ui)),
                    )
                },
            );
        })
        .run();
    win::shutdown();
}

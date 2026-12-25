//! El estado de la ventana y cómo se le aplica lo que llega del bus.

use crate::*;

const MAX_LOG: usize = 100;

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
    pub port_problems: Signal<Vec<String>>,
    pub new_version: Signal<Option<String>>,
    /// Lo que hay en la PC; se vuelve a mirar al terminar de instalar algo desde la app.
    pub found: Signal<requirements::Found>,
    pub log: Signal<Vec<String>>,
    pub received: Signal<u64>,
    pub scroll: AutoScrollController,
    pub log_scroll: AutoScrollController,
    pub tts_log_scroll: AutoScrollController,
    /// Inicio, Chat, Texto a voz, índice lateral, lista de voces y cola.
    pub scrolls: [SmoothScroll; 6],
    pub tts: Signal<TtsState>,
    pub tts_log: Signal<Vec<String>>,
    pub tts_selected: Signal<Option<u64>>,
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
    pub chat_look: Option<chat_look_page::ChatLookPage>,
    pub summary: summary_page::SummaryPage,
    /// Sube una vez por segundo: lo leen las pantallas con contadores.
    pub clock: Signal<u64>,
    pub alert_log: Signal<Vec<String>>,
    /// Cuántas alertas hubo desde que se abrió: el registro se recorta, esto no.
    pub alert_count: Signal<usize>,
    pub alert_scroll: AutoScrollController,
    pub look: settings_page::Look,
    /// Ancho de la ventana en el último dibujo.
    pub width: Rc<Cell<f32>>,
    pub settings: Result<settings_page::SettingsForm, String>,
    /// La herramienta que tiene abierta la ayuda.
    pub help: Signal<Option<usize>>,
    pub help_scroll: SmoothScroll,
    /// La herramienta que muestra su vista previa al costado.
    pub preview: Signal<Option<usize>>,
    pub preview_sound: Signal<bool>,
    pub web: webview::WebPane,
}

impl Ui {
    /// Las pantallas de cada herramienta se agregan después, en `main`, cuando hay ajustes.
    pub(crate) fn new(tts_control: TtsControl, tts_form: tts_page::TtsForm, voices_add: voices_page::VoicesAdd, images: images::Images, look: settings_page::Look, settings: Result<settings_page::SettingsForm, String>) -> Self {
        Ui {
            tool: Signal::new(0),
            chat_tab: Signal::new(0),
            tts_tab: Signal::new(0),
            chat: Signal::new(Vec::new()),
            status: Signal::new(PlatformStatus::default()),
            server: Signal::new(None),
            port_problems: Signal::new(Vec::new()),
            new_version: Signal::new(None),
            found: Signal::new(requirements::detect()),
            log: Signal::new(Vec::new()),
            received: Signal::new(0),
            scroll: AutoScrollController::new(),
            log_scroll: AutoScrollController::new(),
            tts_log_scroll: AutoScrollController::new(),
            scrolls: std::array::from_fn(|_| SmoothScroll::default()),
            tts: Signal::new(TtsState::default()),
            tts_log: Signal::new(Vec::new()),
            tts_selected: Signal::new(None),
            tts_control,
            tts_form,
            voices_add,
            images,
            chatmod: None,
            avatar: Signal::new(String::new()),
            app: Rc::new(std::cell::RefCell::new(None)),
            float_scroll: AutoScrollController::new(),
            alerts: None,
            subathon: None,
            community: None,
            points: None,
            emotes: None,
            videoshare: None,
            kickplays: None,
            chaos: None,
            deck: None,
            aichar: None,
            clipper: None,
            nowplaying: None,
            themes: None,
            commands: None,
            chat_look: None,
            summary: summary_page::SummaryPage::new(),
            clock: Signal::new(0),
            alert_log: Signal::new(Vec::new()),
            alert_count: Signal::new(0),
            alert_scroll: AutoScrollController::new(),
            look,
            width: Rc::new(Cell::new(0.0)),
            settings,
            help: Signal::new(None),
            help_scroll: SmoothScroll::default(),
            preview: Signal::new(None),
            preview_sound: Signal::new(false),
            web: webview::WebPane::new(),
        }
    }

    /// Se está mirando el Kick de otro canal con una cuenta propia conectada.
    pub(crate) fn watching_foreign_kick(&self) -> bool {
        let Some(account) = self.chatmod.as_ref().map(|page| page.account()) else { return false };
        let relay = if account.relay_connected { account.relay_name.as_str() } else { "" };
        let own = if account.own_connected { account.own_name.as_str() } else { "" };
        self.status.peek().kick_channel.is_some_and(|channel| hub::kick::is_foreign(&channel, &[relay, own]))
    }

    /// Cada mensaje del chat pasa por las herramientas que lo usan.
    fn feed_chat(&self, message: &ChatMessage) {
        let now = hub::summary::now_secs();
        self.summary.stats.borrow_mut().add_chat(message, now);
        // El chat de un canal ajeno no puede disparar nada que actúe sobre la cuenta propia
        let foreign = message.platform == Platform::Kick && self.watching_foreign_kick();
        if let Some(page) = self.chatmod.as_ref().filter(|_| !foreign) {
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
        if let Some(page) = self.points.as_ref().filter(|_| !foreign) {
            page.feed_chat(message);
        }
        if !foreign {
            commands_page::feed_chat(self, message);
        }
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
        if !alert.test {
            self.summary.stats.borrow_mut().add_event(alert, now);
        }
        // Las de prueba no suman: ni tiempo, ni metas, ni puntos
        if let Some(page) = self.subathon.as_ref().filter(|_| !alert.test) {
            page.engine.borrow_mut().handle_alert(alert, now);
        }
        if let Some(page) = self.community.as_ref().filter(|_| !alert.test) {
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
        if let Some(page) = self.clipper.as_ref().filter(|_| !alert.test) {
            page.feed_alert(alert);
        }
        let foreign = alert.platform == "kick" && self.watching_foreign_kick();
        if let Some(page) = self.points.as_ref().filter(|_| !foreign && !alert.test) {
            page.feed_alert(alert);
        }
    }

    /// Aplica un lote de eventos del bus (una sola reconstrucción por lote).
    pub(crate) fn apply(&self, batch: Vec<HubEvent>) {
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
                HubEvent::PortProblems(problems) => self.port_problems.set(problems),
                HubEvent::NewVersion(version) => self.new_version.set(Some(version)),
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
                    if matches!(event, hub::mic::MicEvent::Installed(Ok(()))) {
                        self.found.set(requirements::detect());
                    }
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
                HubEvent::KickProbe(user, found) => tour::on_probe(&user, found),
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
            self.alert_count.update(|n| *n += alert_logs.len());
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

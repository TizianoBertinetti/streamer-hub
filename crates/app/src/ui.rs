//! El estado de la ventana y cómo se le aplica lo que llega del bus.

mod apply;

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
}

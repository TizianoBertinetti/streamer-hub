//! Chaos Mod: ronda, reglas, efectos y pantalla (`app/chaos_panel_ui.py` y compañía).

mod display;
mod effects;
mod round;
mod rules;

use crate::kit::*;
use crate::mailbox::Mailbox;
use crate::pages::{console, log_line, scroll_page, stack};
use crate::section_form::{field, Choices, SectionForm};
use crate::settings_page::{self, NetCommand};
use crate::smooth::SmoothScroll;
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::Dimension;
use creamui_core::{BoxedWidget, Styled as _};
use creamui_reactive::Signal;
use creamui_widgets::{AutoScrollController, SelectController, TextController};
use hub::chaos::link::LinkEvent;
use hub::chaos::{
    self, check_rdr2, default_settings, has_rdr2_bundle, install_rdr2, modifier_name, phase_name, rarity_name, read_mod_config, severity_name, write_mod_values, write_rdr2_config, Chaos, ModConfig, EVENT_ACTIONS,
    EVENT_TYPES, GAMES, META_EFFECTS, MOD_DRAWING_KEYS, RARITIES, SEVERITIES,
};
use hub::config::Config;
use hub::summary::{local_time, now_secs};
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const VOTE_SOURCES: Choices = &[("app", "La app (todas las plataformas)"), ("mod", "El mod (solo Kick, como la GUI original)")];
const VOTE_MODES: Choices = &[("most", "Gana el más votado"), ("proportional", "Sorteo según los votos")];
const STYLES: Choices = &[("lacquer", "Laca"), ("paper", "Papel"), ("minimal", "Mínimo")];
const BARS: Choices = &[("bottom", "Abajo, al centro"), ("top", "Arriba, al centro")];
const PLATFORMS: [(&str, &str); 4] = [("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube")];
const NOTE_SA: &str = "El mod (TrilogyChaosMod.SA.asi) se conecta solo a la app cuando el Chaos está iniciado y el juego abierto. El puerto tiene que coincidir con Chaos.GUIWebsocketPort del archivo .toml del mod. Cerrá la KickChaosGUI: usan el mismo puerto.";
const NOTE_RDR2: &str = "La app se conecta sola al mod (ChaosMod.asi, versión para Streamer Hub) cuando el Chaos está iniciado y el juego abierto, y el mod se prende solo: no hace falta F7. Instalalo desde la pestaña Pantalla. El puerto tiene que coincidir con «port» de ChaosMod/config.json.";
const MAX_LOG: usize = 200;
const PAGE_SIZE: usize = 40;

/// Lo que elige el diálogo de archivos, que corre en otro hilo.
enum Picked {
    ModFile(PathBuf),
    GameDir(PathBuf),
}

type Pick = Mailbox<Picked>;
type Status = Signal<Option<(bool, String)>>;

#[derive(Clone)]
pub struct ChaosPage {
    pub engine: Rc<RefCell<Chaos>>,
    form: SectionForm,
    net: UnboundedSender<NetCommand>,
    tab: Signal<usize>,
    scrolls: [SmoothScroll; 4],
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    version: Signal<u64>,
    mailbox: Pick,
    port: TextController,
    search: TextController,
    query: Signal<String>,
    category: Signal<usize>,
    category_select: SelectController,
    severity: Signal<usize>,
    severity_select: SelectController,
    page_index: Signal<usize>,
    selected: Signal<BTreeSet<String>>,
    set_severity: SelectController,
    set_rarity: SelectController,
    event_inputs: Rc<RefCell<HashMap<&'static str, (TextController, SelectController)>>>,
    chatroom: TextController,
    mod_checks: Signal<HashMap<String, bool>>,
    mod_status: Status,
    confirm_fix: Signal<bool>,
    /// Lo que tocó el usuario en la casilla; `None` = lo que dice el archivo del mod.
    rdr2_timer: Signal<Option<bool>>,
    rdr2_status: Status,
}

impl ChaosPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let defaults = default_settings();
        let settings = config.section("games.chaos", &defaults);
        // Los efectos y el mod vienen dentro del exe (`backend/assets`); en la versión en Python, al lado de backend
        let inside = config.backend_dir.join("assets");
        let assets = if inside.is_dir() { inside } else { config.backend_dir.parent().map_or_else(PathBuf::new, |dir| dir.join("assets")) };
        let engine = Rc::new(RefCell::new(Chaos::new(settings, assets)));
        let shared = engine.clone();
        let form = SectionForm::new(config, "games.chaos", &defaults, move |values| shared.borrow_mut().settings = values.clone());
        let port = engine.borrow().port();
        let page = ChaosPage {
            engine,
            form,
            net,
            tab: Signal::new(0),
            scrolls: std::array::from_fn(|_| SmoothScroll::default()),
            log: Signal::new(Vec::new()),
            log_scroll: AutoScrollController::new(),
            version: Signal::new(0),
            mailbox: Mailbox::default(),
            port: TextController::new(port.to_string()),
            search: TextController::default(),
            query: Signal::new(String::new()),
            category: Signal::new(0),
            category_select: SelectController::new(0),
            severity: Signal::new(0),
            severity_select: SelectController::new(0),
            page_index: Signal::new(0),
            selected: Signal::new(BTreeSet::new()),
            set_severity: SelectController::new(1),
            set_rarity: SelectController::new(0),
            event_inputs: Rc::new(RefCell::new(HashMap::new())),
            chatroom: TextController::default(),
            mod_checks: Signal::new(HashMap::new()),
            mod_status: Signal::new(None),
            confirm_fix: Signal::new(false),
            rdr2_timer: Signal::new(None),
            rdr2_status: Signal::new(None),
        };
        page.save_game();
        page.load_mod_file();
        page
    }

    /// Guarda los ajustes propios del juego elegido (efectos apagados y niveles).
    fn save_game(&self) {
        let engine = self.engine.borrow();
        let game = engine.game.clone();
        let known = engine.settings["known_effects"].clone();
        let (disabled, overrides, rdr2) = (engine.settings["disabled_effects"].clone(), engine.settings["effect_overrides"].clone(), engine.settings["rdr2"].clone());
        drop(engine);
        self.form.set("game", json!(game));
        if game == "sa" {
            // Con los conocidos: si no, los efectos apagados de fábrica se vuelven a apagar en cada arranque
            self.form.set("known_effects", known);
            self.form.set("disabled_effects", disabled);
            self.form.set("effect_overrides", overrides);
        } else {
            self.form.set("rdr2", rdr2);
        }
    }

    pub fn feed_chat(&self, message: &ChatMessage) {
        self.engine.borrow_mut().handle_chat(message);
    }

    pub fn feed_alert(&self, alert: &hub::alerts::Alert) {
        self.engine.borrow_mut().handle_alert(alert);
    }

    pub fn fast_tick(&self) {
        self.engine.borrow_mut().tick();
    }

    pub fn voting(&self) -> bool {
        self.engine.borrow().phase == "voting"
    }

    pub fn on_link(&self, event: LinkEvent) {
        let mut engine = self.engine.borrow_mut();
        match event {
            LinkEvent::Connected(connected) => engine.on_connection(connected),
            LinkEvent::Message(data) => engine.on_game_message(&data),
            LinkEvent::Failed(error) => engine.link_failed(error),
            LinkEvent::Rejected(reason) => engine.link_rejected(reason),
        }
    }

    /// Después de cada lote de eventos: juego, overlay, registro y archivos elegidos.
    pub fn sync(&self) {
        let mut engine = self.engine.borrow_mut();
        let orders = engine.take_link();
        let outgoing = engine.take_outgoing();
        let fired = engine.take_fired();
        let logs = engine.take_logs();
        let state = engine.take_changed().then(|| engine.overlay_state());
        drop(engine);
        // Primero lo pendiente: si la orden es cortar, el `idle` de Detener tiene que salir por la conexión vieja
        for message in outgoing {
            let _ = self.net.send(NetCommand::ChaosSend(message.to_string()));
        }
        for order in orders {
            let _ = self.net.send(NetCommand::ChaosLink(order));
        }
        for effect in fired {
            let _ = self.net.send(NetCommand::OverlayEvent("chaos_effect", effect));
        }
        if let Some(state) = state {
            let _ = self.net.send(NetCommand::OverlayState("chaos_state", state));
            self.version.update(|v| *v += 1);
        }
        if !logs.is_empty() {
            let time = local_time(now_secs(), "%H:%M:%S");
            self.log.update(|list| {
                list.extend(logs.iter().map(|(ok, l)| format!("{time}  {}  {l}", if *ok { "○" } else { "×" })));
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
        self.handle_picked();
    }

    fn handle_picked(&self) {
        match self.mailbox.take() {
            Some(Picked::ModFile(path)) => {
                self.form.set("mod_config_path", json!(path.display().to_string()));
                self.load_mod_file();
            }
            Some(Picked::GameDir(path)) => {
                self.form.set_in("rdr2", "game_dir", json!(path.display().to_string()));
                self.rdr2_status.set(None);
            }
            None => {}
        }
    }

    pub fn badge(&self) -> (Light, &'static str) {
        let engine = self.engine.borrow();
        if !engine.running() {
            (Light::Idle, "Apagado")
        } else if engine.connected && engine.mod_enabled == Some(false) {
            (Light::Warn, "Mod apagado (F7)")
        } else if engine.connected {
            (Light::Ok, "Conectado")
        } else {
            (Light::Warn, "Esperando al juego")
        }
    }

    fn act(&self, action: impl FnOnce(&mut Chaos)) {
        action(&mut self.engine.borrow_mut());
        self.sync();
        self.version.update(|v| *v += 1);
    }

    fn mod_path(&self) -> String {
        self.form.peek()["mod_config_path"].as_str().unwrap_or("").to_string()
    }

    fn read_mod(&self) -> Option<ModConfig> {
        std::fs::read_to_string(self.mod_path()).ok().map(|text| read_mod_config(&text))
    }

    /// Lee el `.toml` del mod y pasa sus valores a los campos.
    fn load_mod_file(&self) {
        if let Some(info) = self.read_mod() {
            self.chatroom.set_value(info.chatroom_id.unwrap_or(0).to_string());
            self.mod_checks.set(info.drawing.into_iter().collect());
        }
    }
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.chaos else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let tab = page.tab.clone();
    let tabs = index_tabs(&["Ronda", "Reglas", "Efectos", "Pantalla"], page.tab.get(), move |i| tab.set(i));
    let body = match page.tab.get() {
        0 => round::round_tab(ui, page),
        1 => rules::rules_tab(page),
        2 => effects::effects_tab(page),
        _ => display::display_tab(ui, page),
    };
    stack(vec![tabs, body])
}

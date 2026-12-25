//! Control Deck: botonera, conexión con OBS y reglas por evento (`app/deck_ui.py` y `deck_dialogs.py`).

use crate::kit::*;
use crate::pages::{console, log_line, scroll_page, stack};
use crate::section_form::{field, SectionForm};
use crate::settings_page::NetCommand;
use crate::theme::*;
use crate::tour::{self, Target};
use crate::Ui;
use creamui_core::layout::{AlignItems, Dimension, JustifyContent, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, StateStyle, Styled as _};
use creamui_reactive::Signal;
use crate::smooth::SmoothScroll;
use creamui_widgets::layout::{column, row};
use creamui_widgets::{AutoScrollController, RawButton, RawView, SelectController, TextController};
use hub::alerts::AlertInput;
use hub::config::Config;
use hub::deck::{beep, default_settings, Action, Deck, Order, Saved, ACTIONS, DECK_PAGES, DECK_PER_PAGE, EVENT_NAMES, MAX_CHAIN, PLATFORM_NAMES};
use hub::hotkeys::{self, parse_hotkey, HotkeyEvent};
use hub::obs::{ObsCommand, ObsEvent};
use hub::summary::{local_time, now_secs};
use hub::tts_service::TtsCommand;
use serde_json::{json, Value};
use crate::mailbox::Mailbox;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

const MAX_LOG: usize = 100;
const CAPTURE_LIMIT: Duration = Duration::from_secs(10);
const DEFAULT_RULE_ACTION: usize = 10;

/// Los datos que puede pedir una acción.
#[derive(Clone)]
struct Params {
    scene: TextController,
    source: TextController,
    input: TextController,
    picks: [SelectController; 3],
}

impl Params {
    fn new(saved: &Value) -> Self {
        let text = |key: &str| TextController::new(saved[key].as_str().unwrap_or(""));
        Params { scene: text("scene_name"), source: text("source_name"), input: text("input_name"), picks: std::array::from_fn(|_| SelectController::new(0)) }
    }

    fn slot(&self, key: &str) -> (&TextController, &SelectController) {
        match key {
            "scene_name" => (&self.scene, &self.picks[0]),
            "source_name" => (&self.source, &self.picks[1]),
            _ => (&self.input, &self.picks[2]),
        }
    }

    fn read(&self, action: Option<&Action>) -> Value {
        let items = action.map_or(&[][..], |a| a.params).iter().map(|(key, _)| (key.to_string(), json!(self.slot(key).0.value().trim()))).collect();
        Value::Object(items)
    }
}

#[derive(Clone)]
struct Step {
    delay: TextController,
    action: SelectController,
    chosen: Signal<usize>,
    params: Params,
}

#[derive(Clone)]
struct KeyEditor {
    id: u64,
    label: TextController,
    action: SelectController,
    chosen: Signal<usize>,
    params: Params,
    hotkey: TextController,
    status: Signal<(bool, String)>,
    capturing: Signal<bool>,
    steps: Vec<Step>,
}

#[derive(Clone)]
struct RuleEditor {
    index: Option<usize>,
    id: String,
    enabled: bool,
    name: TextController,
    event: SelectController,
    platform: SelectController,
    minimum: TextController,
    action: SelectController,
    chosen: Signal<usize>,
    params: Params,
    revert: TextController,
}

/// Posición en la lista con «Sin acción» primero.
fn action_index(id: &str) -> usize {
    ACTIONS.iter().position(|a| a.id == id).map_or(0, |i| i + 1)
}

fn action_names(first: Option<&str>) -> Vec<String> {
    first.map(str::to_string).into_iter().chain(ACTIONS.iter().map(|a| if a.toggle { format!("{}  [on/off]", a.name) } else { a.name.to_string() })).collect()
}

fn position(list: &[(&str, &str)], key: &str) -> usize {
    list.iter().position(|(k, _)| *k == key).unwrap_or(0)
}

fn name_of(list: &'static [(&'static str, &'static str)], key: &str) -> String {
    list.iter().find(|(k, _)| *k == key).map_or_else(|| key.to_string(), |(_, name)| name.to_string())
}

fn number(input: &TextController, max: f64) -> f64 {
    let value = input.value().trim().replace(',', ".").parse::<f64>().unwrap_or(0.0).clamp(0.0, max);
    (value * 10.0).round() / 10.0
}

#[derive(Clone)]
pub struct DeckPage {
    pub engine: Rc<RefCell<Deck>>,
    form: SectionForm,
    config: Arc<Config>,
    net: UnboundedSender<NetCommand>,
    tab: Signal<usize>,
    key_page: Signal<usize>,
    scrolls: [SmoothScroll; 3],
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    version: Signal<u64>,
    connected: Signal<bool>,
    scenes: Signal<Vec<String>>,
    sources: Signal<BTreeMap<String, Vec<String>>>,
    inputs: Signal<Vec<String>>,
    host: TextController,
    port: TextController,
    password: TextController,
    auto: Signal<bool>,
    editor: Signal<Option<KeyEditor>>,
    rule_editor: Signal<Option<RuleEditor>>,
    captured: Mailbox<Option<String>>,
}

impl DeckPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let defaults = default_settings();
        let engine = Rc::new(RefCell::new(Deck::new(&config.section("deck", &defaults))));
        let form = SectionForm::new(config.clone(), "deck", &defaults, |_| {});
        let saved = config.store.settings();
        let page = DeckPage {
            engine,
            form,
            net,
            tab: Signal::new(0),
            key_page: Signal::new(0),
            scrolls: std::array::from_fn(|_| SmoothScroll::default()),
            log: Signal::new(Vec::new()),
            log_scroll: AutoScrollController::new(),
            version: Signal::new(0),
            connected: Signal::new(false),
            scenes: Signal::new(Vec::new()),
            sources: Signal::new(BTreeMap::new()),
            inputs: Signal::new(Vec::new()),
            host: TextController::new(saved["obs_host"].as_str().unwrap_or("localhost")),
            port: TextController::new(saved["obs_port"].as_u64().unwrap_or(4455).to_string()),
            password: TextController::new(hub::secret::reveal(saved["obs_password"].as_str().unwrap_or(""))),
            auto: Signal::new(true),
            editor: Signal::new(None),
            rule_editor: Signal::new(None),
            captured: Mailbox::default(),
            config,
        };
        page.sync_hotkeys();
        page.connect();
        page
    }

    fn add_log(&self, ok: bool, line: &str) {
        let time = local_time(now_secs(), "%H:%M:%S");
        self.log.update(|list| {
            list.insert(0, format!("{time}  {}  {line}", if ok { "○" } else { "×" }));
            list.truncate(MAX_LOG);
        });
    }

    fn connect(&self) {
        let port = self.port.value().trim().parse::<u16>().unwrap_or(4455).max(1);
        let host = self.host.value().trim().to_string();
        let host = if host.is_empty() { "localhost".to_string() } else { host };
        let _ = self.net.send(NetCommand::Obs(ObsCommand::Connect { host, port, password: self.password.value() }));
    }

    /// La pestaña abierta.
    pub fn tab_index(&self) -> usize {
        self.tab.get()
    }

    pub fn is_connected(&self) -> bool {
        self.connected.get()
    }

    /// Devuelve si los datos sirven y quedaron guardados.
    fn save_connection(&self) -> bool {
        let Some(port) = self.port.value().trim().parse::<u16>().ok().filter(|p| *p > 0) else {
            self.add_log(false, "El puerto de OBS tiene que ser un número del 1 al 65535 (el normal es 4455)");
            return false;
        };
        let host = self.host.value().trim().to_string();
        let values = [("obs_host", json!(if host.is_empty() { "localhost" } else { &host })), ("obs_port", json!(port)), ("obs_password", json!(hub::secret::protect(&self.password.value())))];
        let mut saved = true;
        for (key, value) in values {
            if let Err(e) = self.config.store.set_value(key, value) {
                self.add_log(false, &e);
                saved = false;
            }
        }
        saved
    }

    fn sync_hotkeys(&self) {
        let list: Vec<(u64, String)> = self.engine.borrow().buttons.iter().map(|b| (b["id"].as_u64().unwrap_or(0), b["hotkey"].as_str().unwrap_or("").to_string())).collect();
        let (bindings, warnings) = hotkeys::plan(&list);
        warnings.iter().for_each(|w| self.add_log(false, w));
        let _ = self.net.send(NetCommand::Hotkeys(bindings));
    }

    fn save_buttons(&self) {
        let buttons = self.engine.borrow().buttons.clone();
        self.form.set("buttons", json!(buttons));
        self.version.update(|v| *v += 1);
    }

    fn save_rules(&self) {
        let rules = self.engine.borrow().rules.clone();
        self.form.set("rules", json!(rules));
        self.version.update(|v| *v += 1);
    }

    pub fn feed_alert(&self, alert: &hub::alerts::Alert) {
        self.engine.borrow_mut().handle_alert(alert);
    }

    pub fn fast_tick(&self) {
        self.engine.borrow_mut().tick(now_secs());
    }

    pub fn on_hotkey(&self, event: HotkeyEvent) {
        match event {
            // Mientras se elige la tecla de un botón, apretar una que ya se usa no la dispara
            HotkeyEvent::Pressed(_) if self.editor.peek().is_some_and(|e| e.capturing.peek()) => {}
            HotkeyEvent::Pressed(id) => self.engine.borrow_mut().press(id, now_secs()),
            HotkeyEvent::Failed(error) => self.add_log(false, &error),
        }
    }

    pub fn on_obs(&self, event: ObsEvent) {
        match event {
            ObsEvent::Connection(ok, message) => {
                self.connected.set(ok);
                self.add_log(ok, &format!("[OBS] {message}"));
            }
            ObsEvent::Data { scenes, sources, inputs } => {
                self.scenes.set(scenes);
                self.sources.set(sources);
                self.inputs.set(inputs);
            }
            ObsEvent::Done(ok, message) => self.add_log(ok, &message),
            ObsEvent::Replay(_) | ObsEvent::ReplayClip(..) => {}
        }
    }

    pub fn badge(&self) -> (Light, &'static str) {
        if self.connected.get() { (Light::Ok, "OBS conectado") } else { (Light::Idle, "OBS desconectado") }
    }

    fn check_hotkey(&self, editor: &KeyEditor) {
        let raw = editor.hotkey.value();
        let status = match parse_hotkey(&raw) {
            Ok(None) => (true, "Sin hotkey: la tecla solo se usa con el mouse.".to_string()),
            Err(e) => (false, format!("× {e}")),
            Ok(Some(hotkey)) => {
                let engine = self.engine.borrow();
                let other = engine.buttons.iter().find(|b| b["id"] != editor.id && matches!(parse_hotkey(b["hotkey"].as_str().unwrap_or("")), Ok(Some(h)) if h.canonical == hotkey.canonical));
                match other {
                    Some(b) => (false, format!("△ Ya está asignada al botón #{}.", b["id"].as_u64().unwrap_or(0) + 1)),
                    None => (true, format!("○ Válida: {}", hotkey.canonical)),
                }
            }
        };
        editor.status.set(status);
    }

    fn open_key(&self, id: u64) {
        let Some(button) = self.engine.borrow().button(id).cloned() else { return };
        let chosen = action_index(button["action_id"].as_str().unwrap_or(""));
        let steps = (0..MAX_CHAIN)
            .map(|i| {
                let step = &button["then"][i];
                let index = action_index(step["action_id"].as_str().unwrap_or(""));
                Step { delay: TextController::new(step["delay"].as_f64().unwrap_or(0.0).to_string()), action: SelectController::new(index), chosen: Signal::new(index), params: Params::new(&step["params"]) }
            })
            .collect();
        let editor = KeyEditor {
            id,
            label: TextController::new(button["label"].as_str().unwrap_or("")),
            action: SelectController::new(chosen),
            chosen: Signal::new(chosen),
            params: Params::new(&button["params"]),
            hotkey: TextController::new(button["hotkey"].as_str().unwrap_or("")),
            status: Signal::new((true, String::new())),
            capturing: Signal::new(false),
            steps,
        };
        self.check_hotkey(&editor);
        self.editor.set(Some(editor));
    }

    fn save_key(&self, editor: &KeyEditor) {
        let canonical = match parse_hotkey(&editor.hotkey.value()) {
            Ok(found) => found.map_or_else(String::new, |h| h.canonical),
            Err(e) => {
                editor.status.set((false, format!("× {e}")));
                return;
            }
        };
        let picked = |index: usize| index.checked_sub(1).and_then(|i| ACTIONS.get(i));
        let then: Vec<Value> = editor
            .steps
            .iter()
            .filter_map(|step| {
                let action = picked(step.chosen.peek())?;
                Some(json!({ "action_id": action.id, "params": step.params.read(Some(action)), "delay": number(&step.delay, 600.0) }))
            })
            .collect();
        let action = picked(editor.chosen.peek());
        let button = json!({ "id": editor.id, "label": editor.label.value().trim(), "action_id": action.map_or("", |a| a.id), "hotkey": canonical, "params": editor.params.read(action), "then": then });
        if let Some(slot) = self.engine.borrow_mut().buttons.iter_mut().find(|b| b["id"] == editor.id) {
            *slot = button;
        }
        self.save_buttons();
        self.sync_hotkeys();
        self.editor.set(None);
        self.add_log(true, &format!("Botón #{} actualizado", editor.id + 1));
    }

    fn open_rule(&self, index: Option<usize>) {
        let rule = index.and_then(|i| self.engine.borrow().rules.get(i).cloned()).unwrap_or_else(|| json!({ "name": "Nueva regla", "min_amount": 1, "action_id": "obs.set_scene" }));
        let chosen = ACTIONS.iter().position(|a| Some(a.id) == rule["action_id"].as_str()).unwrap_or(DEFAULT_RULE_ACTION);
        let id = rule["id"].as_str().map_or_else(|| format!("rule_{}", (now_secs() * 1000.0) as u64), str::to_string);
        self.rule_editor.set(Some(RuleEditor {
            index,
            id,
            enabled: rule["enabled"].as_bool().unwrap_or(true),
            name: TextController::new(rule["name"].as_str().unwrap_or("")),
            event: SelectController::new(position(&EVENT_NAMES, rule["event_type"].as_str().unwrap_or("any"))),
            platform: SelectController::new(position(&PLATFORM_NAMES, rule["platform"].as_str().unwrap_or("any"))),
            minimum: TextController::new(rule["min_amount"].as_f64().unwrap_or(1.0).to_string()),
            action: SelectController::new(chosen),
            chosen: Signal::new(chosen),
            params: Params::new(&rule["action_params"]),
            revert: TextController::new(rule["revert_delay"].as_f64().unwrap_or(0.0).to_string()),
        }));
    }

    fn save_rule(&self, editor: &RuleEditor, event: usize, platform: usize) {
        let action = &ACTIONS[editor.chosen.peek().min(ACTIONS.len() - 1)];
        let name = editor.name.value().trim().to_string();
        let name = if name.is_empty() { "Regla".to_string() } else { name };
        let rule = json!({
            "id": editor.id, "name": name, "enabled": editor.enabled, "event_type": EVENT_NAMES[event].0, "platform": PLATFORM_NAMES[platform].0,
            "min_amount": number(&editor.minimum, 1_000_000.0), "action_id": action.id, "action_params": editor.params.read(Some(action)), "revert_delay": number(&editor.revert, 300.0),
        });
        {
            let mut engine = self.engine.borrow_mut();
            match editor.index.filter(|i| *i < engine.rules.len()) {
                Some(index) => engine.rules[index] = rule,
                None => engine.rules.push(rule),
            }
        }
        self.save_rules();
        self.rule_editor.set(None);
        self.add_log(true, &format!("Regla «{name}» guardada"));
    }
}

fn tts_flag(ui: &Ui, key: &str, default: bool) -> bool {
    ui.tts.peek().settings[key].as_bool().unwrap_or(default)
}

fn set_states(ui: &Ui, tts: bool, alerts: bool, videoshare: bool) {
    ui.tts_control.send(TtsCommand::Set("enabled".into(), json!(tts)));
    if let Some(page) = &ui.alerts {
        page.set_enabled(alerts);
    }
    if let Some(page) = &ui.videoshare {
        page.set_accepting(videoshare);
    }
}

/// Ejecuta una acción de la app. Devuelve si salió bien, el mensaje y, si alterna algo, cómo quedó.
fn run_local(ui: &Ui, page: &DeckPage, order: &Order) -> (bool, String, Option<bool>) {
    let flip = |on: bool, name: &str| (true, format!("{name} {}", if on { "activado" } else { "desactivado" }), Some(on));
    match order.action.as_str() {
        "panic" => {
            let saved = page.engine.borrow_mut().panic.take();
            match saved {
                Some(saved) => {
                    page.form.set("panic", Value::Null);
                    set_states(ui, saved.tts, saved.alerts, saved.videoshare);
                    (true, "Silenciar todo desactivado: todo volvió como estaba".to_string(), Some(false))
                }
                None => {
                    let current = Saved {
                        tts: tts_flag(ui, "enabled", true),
                        alerts: ui.alerts.as_ref().is_none_or(|a| a.enabled()),
                        videoshare: ui.videoshare.as_ref().is_none_or(|v| v.accepting()),
                    };
                    page.engine.borrow_mut().panic = Some(current);
                    // Si se cierra la app así, al volver hay que saber qué estaba prendido
                    page.form.set("panic", current.to_json());
                    set_states(ui, false, false, false);
                    (true, "Silenciar todo activado: TTS, Alertas y VideoShare apagados".to_string(), Some(true))
                }
            }
        }
        "tts.enabled" => {
            let next = !tts_flag(ui, "enabled", true);
            ui.tts_control.send(TtsCommand::Set("enabled".into(), json!(next)));
            flip(next, "TTS")
        }
        "tts.read_alerts" => {
            let next = !tts_flag(ui, "read_alerts", false);
            ui.tts_control.send(TtsCommand::Set("read_alerts".into(), json!(next)));
            flip(next, "Lectura de alertas")
        }
        "tts.skip" => {
            ui.tts_control.send(TtsCommand::Skip);
            (true, "TTS: mensaje actual salteado".to_string(), None)
        }
        "tts.clear" => {
            ui.tts_control.send(TtsCommand::Clear);
            (true, "TTS: cola vaciada".to_string(), None)
        }
        "alerts.enabled" => match &ui.alerts {
            Some(alerts) => {
                let next = !alerts.enabled();
                alerts.set_enabled(next);
                flip(next, "Overlay de alertas")
            }
            None => (false, "Alertas no disponibles".to_string(), None),
        },
        "alerts.test" => {
            let alert = AlertInput { kind: "sub", platform: "twitch", username: "DeckUser".into(), amount: Some(1.0), test: true, ..Default::default() };
            let _ = page.net.send(NetCommand::TestAlert(alert));
            (true, "Alerta de prueba enviada al overlay".to_string(), None)
        }
        "videoshare.enabled" => match &ui.videoshare {
            Some(video) => {
                let next = !video.accepting();
                video.set_accepting(next);
                flip(next, "VideoShare")
            }
            None => (false, "VideoShare no disponible".to_string(), None),
        },
        "videoshare.skip" => match &ui.videoshare {
            Some(video) => {
                video.skip();
                (true, "VideoShare: pasando al siguiente video".to_string(), None)
            }
            None => (false, "VideoShare no disponible".to_string(), None),
        },
        "videoshare.pause" => match ui.videoshare.as_ref().and_then(|v| v.toggle_pause()) {
            Some(paused) => (true, format!("VideoShare: {}", if paused { "en pausa" } else { "reanudado" }), None),
            None => (false, "VideoShare: no hay nada reproduciéndose".to_string(), None),
        },
        other => (false, format!("Acción desconocida «{other}»"), None),
    }
}

/// Después de cada lote de eventos: reparte las órdenes del Deck.
pub fn sync(ui: &Ui) {
    let Some(page) = &ui.deck else { return };
    let (orders, logs) = {
        let mut engine = page.engine.borrow_mut();
        (engine.take_orders(), engine.take_logs())
    };
    logs.iter().for_each(|(ok, line)| page.add_log(*ok, line));
    for order in orders {
        if order.is_obs() {
            let _ = page.net.send(NetCommand::Obs(ObsCommand::Run(order)));
            continue;
        }
        let (ok, message, state) = run_local(ui, page, &order);
        let prefix = order.label.as_ref().map_or_else(String::new, |label| format!("[{label}] "));
        page.add_log(ok, &format!("{prefix}{message}"));
        if let Some(on) = state.filter(|_| page.form.peek()["sound_feedback"] == true) {
            beep(on);
        }
        page.version.update(|v| *v += 1);
    }
    let found = page.captured.take();
    if let (Some(found), Some(editor)) = (found, page.editor.peek()) {
        // La captura pudo pedirla otro botón que ya se cerró
        let asked = editor.capturing.peek();
        editor.capturing.set(false);
        if let Some(keys) = found.filter(|_| asked) {
            editor.hotkey.set_value(keys);
            page.check_hotkey(&editor);
        }
    }
}

/// Cómo está lo que alterna esta tecla (las de OBS no tienen luz).
fn key_state(ui: &Ui, page: &DeckPage, action: &str) -> Option<bool> {
    match action {
        "panic" => Some(page.engine.borrow().panic.is_some()),
        "tts.enabled" => Some(ui.tts.get().settings["enabled"].as_bool().unwrap_or(true)),
        "tts.read_alerts" => Some(ui.tts.get().settings["read_alerts"].as_bool().unwrap_or(false)),
        "alerts.enabled" => ui.alerts.as_ref().map(|a| a.enabled()),
        "videoshare.enabled" => ui.videoshare.as_ref().map(|v| v.accepting()),
        _ => None,
    }
}

/// Una tecla: leyenda con la hotkey, nombre al centro y luz si alterna algo.
fn key(ui: &Ui, page: &DeckPage, button: &Value) -> BoxedWidget {
    let id = button["id"].as_u64().unwrap_or(0);
    let action = button["action_id"].as_str().unwrap_or("").trim().to_string();
    let saved = button["label"].as_str().unwrap_or("").trim();
    let name = if !saved.is_empty() { saved.to_string() } else if action.is_empty() { format!("Botón {}", id + 1) } else { action.clone() };
    let state = key_state(ui, page, &action);
    let (is_panic, empty) = (action == "panic", action.is_empty());
    let lit = is_panic && state == Some(true);
    let (face, ink, soft) = if lit {
        (pal().shu, pal().on_shu, pal().on_shu)
    } else if empty {
        (pal().field_ro, pal().ink_3, pal().ink_3)
    } else {
        (pal().field, pal().ink, pal().ink_2)
    };
    let border = if is_panic { pal().shu } else { pal().line_strong };
    let legend = match state {
        Some(true) => "ACTIVO",
        Some(false) => "APAGADO",
        None if empty => "SIN ACCIÓN",
        None => "",
    };
    let light = if state == Some(true) && !lit { pal().ok_ink } else { soft };
    let center = Style { flex_grow: 1.0, justify_content: Some(JustifyContent::Center), align_items: Some(AlignItems::Center), ..row(0.0) };
    let body = pad(Style { flex_grow: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Percent(1.0) }, ..column(2.0) }, 7.0, 8.0, 7.0, 8.0);
    let content = RawView::new(body)
        .child(Box::new(label(button["hotkey"].as_str().unwrap_or(""), soft, 11.0).font_family(F_MONO).bold(true)))
        .child(Box::new(RawView::new(center).child(Box::new(label(name, ink, 13.0).bold(true)))))
        .child(Box::new(RawView::new(Style { justify_content: Some(JustifyContent::Center), ..row(0.0) }).child(Box::new(label(legend, light, 10.0).bold(true)))));
    let style = Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(88.0) }, flex_shrink: 0.0, ..column(0.0) };
    let owner = page.clone();
    let face_button = RawButton::new(style, move || owner.engine.borrow_mut().press(id, now_secs()))
        .background(face)
        .border(border, 1.0)
        .corner_radius(2.0)
        .hover_style(StateStyle::new().border(pal().ink_3, 1.0))
        .child(Box::new(content));
    let owner = page.clone();
    let configure = small_button("Configurar", Kind::Ghost, move || owner.open_key(id));
    let cell = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Auto }, align_items: Some(AlignItems::End), ..column(2.0) };
    Box::new(RawView::new(cell).child(Box::new(face_button)).child(configure))
}

fn keys_panel(ui: &Ui, page: &DeckPage) -> BoxedWidget {
    let current = page.key_page.get().min(DECK_PAGES - 1);
    let buttons: Vec<Value> = page.engine.borrow().buttons.iter().skip(current * DECK_PER_PAGE).take(DECK_PER_PAGE).cloned().collect();
    let names: Vec<String> = (1..=DECK_PAGES).map(|p| format!("Página {p}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let chosen = page.key_page.clone();
    let pages = segmented(&refs, current, move |p| chosen.set(p));
    let rows: Vec<BoxedWidget> = buttons
        .chunks(4)
        .map(|chunk| {
            let style = Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, flex_shrink: 0.0, ..row(10.0) };
            Box::new(RawView::new(style).with_children(chunk.iter().map(|b| key(ui, page, b)).collect())) as BoxedWidget
        })
        .collect();
    let mut body = rows;
    body.push(note("Clic para ejecutar. «Configurar» elige la acción, los pasos que le siguen y la hotkey. Las hotkeys andan aunque la app esté en segundo plano, sin importar qué página se vea."));
    panel_with("Botonera", vec![pages], false, body)
}

/// Un campo de texto con las opciones que se conocen de OBS.
fn param_field(page: &DeckPage, params: &Params, key: &str, known: Vec<String>, hint: &str) -> BoxedWidget {
    let (input, pick) = params.slot(key);
    let mut cells = vec![text_field(input, hint, Dimension::Percent(1.0))];
    if !known.is_empty() {
        let options: Vec<String> = std::iter::once("Elegir…".to_string()).chain(known.iter().cloned()).collect();
        let (target, version) = (input.clone(), page.version.clone());
        cells.push(name_cell(
            select(&options, pick, move |i| {
                if let Some(value) = i.checked_sub(1).and_then(|i| known.get(i)) {
                    target.set_value(value.clone());
                    version.update(|v| *v += 1);
                }
            }),
            170.0,
        ));
    }
    field_line(6.0, cells)
}

fn known_for(page: &DeckPage, params: &Params, key: &str) -> Vec<String> {
    match key {
        "scene_name" => page.scenes.get(),
        "source_name" => page.sources.get().get(params.scene.value().trim()).cloned().unwrap_or_default(),
        _ => page.inputs.get(),
    }
}

fn param_rows(page: &DeckPage, action: Option<&'static Action>, params: &Params) -> Vec<BoxedWidget> {
    action.map_or(&[][..], |a| a.params).iter().map(|(key, name)| field(name, param_field(page, params, key, known_for(page, params, key), name))).collect()
}

fn key_editor(page: &DeckPage, editor: &KeyEditor) -> BoxedWidget {
    let _ = page.version.get();
    let picked = |index: usize| index.checked_sub(1).and_then(|i| ACTIONS.get(i));
    let chosen = editor.chosen.clone();
    let action = select(&action_names(Some("Sin acción")), &editor.action, move |i| chosen.set(i));
    let mut body = vec![field("Etiqueta", text_field(&editor.label, "Nombre que se ve en la tecla", Dimension::Percent(1.0))), field("Acción", action)];
    body.extend(param_rows(page, picked(editor.chosen.get()), &editor.params));
    let (owner, current) = (page.clone(), editor.clone());
    let hotkey = commit_field(&editor.hotkey, "por ejemplo F10 o Ctrl+Alt+1", Dimension::Percent(1.0), move || owner.check_hotkey(&current));
    let capturing = editor.capturing.get();
    let (mail, flag) = (page.captured.clone(), editor.capturing.clone());
    let capture = button(if capturing { "Presioná…" } else { "Capturar" }, Kind::Normal, move || {
        if flag.peek() {
            return;
        }
        flag.set(true);
        let mail = mail.clone();
        std::thread::spawn(move || mail.put(hotkeys::capture(CAPTURE_LIMIT)));
    });
    let (owner, current) = (page.clone(), editor.clone());
    let clear = button("Borrar", Kind::Normal, move || {
        current.hotkey.set_value(String::new());
        owner.check_hotkey(&current);
    });
    body.push(field("Hotkey global", field_line(6.0, vec![hotkey, capture, clear])));
    if capturing {
        body.push(note("Presioná la tecla o la combinación. Esc cancela."));
    }
    let (ok, status) = editor.status.get();
    body.push(status_text(ok, status));
    body.push(Box::new(caption("Después, también")));
    for (index, step) in editor.steps.iter().enumerate() {
        let chosen = step.chosen.clone();
        let cells = vec![name_cell(text_field(&step.delay, "0", Dimension::Length(56.0)), 60.0), Box::new(label("s", pal().ink_3, 12.0)) as BoxedWidget, select(&action_names(Some("Nada más")), &step.action, move |i| chosen.set(i))];
        body.push(field(&format!("Paso {}", index + 1), field_line(6.0, cells)));
        body.extend(param_rows(page, picked(step.chosen.get()), &step.params));
    }
    body.push(note("Por ejemplo: cambiar de escena y, a los 2 s, silenciar el micrófono. La espera de cada paso cuenta desde el anterior."));
    let (owner, current) = (page.clone(), editor.clone());
    let save = button("Guardar", Kind::Primary, move || owner.save_key(&current));
    let closing = page.editor.clone();
    let cancel = button("Cancelar", Kind::Normal, move || closing.set(None));
    body.push(line(8.0, vec![spacer(), cancel, save]));
    panel(&format!("Configurar botón #{}", editor.id + 1), body)
}

fn keys_tab(ui: &Ui, page: &DeckPage) -> BoxedWidget {
    if let Some(editor) = page.editor.get() {
        return scroll_page(&page.scrolls[0], vec![key_editor(page, &editor)]);
    }
    let _ = page.version.get();
    let (light, text) = page.badge();
    let owner = page.clone();
    let reconnect = small_button("Reconectar", Kind::Normal, move || owner.connect());
    let top = line(10.0, vec![Box::new(label("OBS", pal().ink_2, 13.0)), status_badge(light, text), reconnect, spacer(), page.form.check("Aviso sonoro al alternar", "sound_feedback")]);
    let rows = page.log.get().iter().map(|l| log_line(l)).collect();
    let log = page.log.clone();
    let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
    let history = panel_with("Registro de acciones", vec![clear], false, vec![console(rows, &page.log_scroll, Some(150.0))]);
    scroll_page(&page.scrolls[0], vec![top, keys_panel(ui, page), history])
}

fn names_panel(title: &str, names: Vec<String>, empty: &str) -> BoxedWidget {
    let rows = if names.is_empty() { vec![note(empty)] } else { names.into_iter().map(|n| Box::new(label(n, pal().ink, 13.0)) as BoxedWidget).collect() };
    panel(title, rows)
}

fn obs_tab(page: &DeckPage) -> BoxedWidget {
    let (light, text) = page.badge();
    let auto = page.auto.get();
    let (flag, net) = (page.auto.clone(), page.net.clone());
    let reconnect = check("Reconexión automática", auto, move || {
        flag.set(!auto);
        let _ = net.send(NetCommand::Obs(ObsCommand::SetAutoReconnect(!auto)));
    });
    let owner = page.clone();
    let save = button("Guardar y conectar", Kind::Primary, move || {
        if !owner.save_connection() {
            return;
        }
        owner.auto.set(true);
        let _ = owner.net.send(NetCommand::Obs(ObsCommand::SetAutoReconnect(true)));
        owner.connect();
    });
    let net = page.net.clone();
    let disconnect = button("Desconectar", Kind::Normal, move || {
        let _ = net.send(NetCommand::Obs(ObsCommand::Disconnect));
    });
    let net = page.net.clone();
    let refresh = button("Refrescar datos", Kind::Normal, move || {
        let _ = net.send(NetCommand::Obs(ObsCommand::Refresh));
    });
    let connection = panel(
        "Conexión WebSocket",
        vec![
            field("Host", text_field(&page.host, "localhost", Dimension::Percent(1.0))),
            field("Puerto", text_field(&page.port, "4455", Dimension::Length(84.0))),
            field("Contraseña", password_field(&page.password, "vacío si no tiene contraseña", Dimension::Percent(1.0))),
            reconnect,
            field("Estado", status_badge(light, text)),
            line(8.0, vec![save, disconnect, refresh]),
            note("Habilitá el WebSocket en OBS: Herramientas → Ajustes del servidor WebSocket (puerto 4455, OBS 28 o posterior)."),
        ],
    );
    let right = vec![names_panel("Escenas", page.scenes.get(), "Conectá OBS para verlas."), names_panel("Fuentes de audio", page.inputs.get(), "Conectá OBS para verlas.")];
    scroll_page(&page.scrolls[1], vec![columns(vec![tour::mark(Target::ObsConnection, Some(&page.scrolls[1]), connection)], right)])
}

fn rule_form(page: &DeckPage, editor: &RuleEditor) -> BoxedWidget {
    let _ = page.version.get();
    let names = |list: &[(&str, &str)]| list.iter().map(|(_, n)| n.to_string()).collect::<Vec<_>>();
    let chosen = editor.chosen.clone();
    let mut body = vec![
        field("Nombre", text_field(&editor.name, "por ejemplo Celebración por regalos", Dimension::Percent(1.0))),
        field("Tipo de evento", select(&names(&EVENT_NAMES), &editor.event, |_| {})),
        field("Plataforma", select(&names(&PLATFORM_NAMES), &editor.platform, |_| {})),
        field("Cantidad mínima", text_field(&editor.minimum, "1", Dimension::Length(84.0))),
        field("Acción", select(&action_names(None), &editor.action, move |i| chosen.set(i))),
    ];
    body.extend(param_rows(page, ACTIONS.get(editor.chosen.get()), &editor.params));
    body.push(field("Revertir tras", field_line(6.0, vec![text_field(&editor.revert, "0", Dimension::Length(84.0)), Box::new(label("s (0 = no revertir)", pal().ink_3, 12.0))])));
    body.push(note("Revertir vuelve a la escena anterior (o vuelve a ocultar la fuente) pasado ese tiempo."));
    let (owner, current) = (page.clone(), editor.clone());
    let save = button("Guardar", Kind::Primary, move || owner.save_rule(&current, current.event.selected(), current.platform.selected()));
    let closing = page.rule_editor.clone();
    let cancel = button("Cancelar", Kind::Normal, move || closing.set(None));
    body.push(line(8.0, vec![spacer(), cancel, save]));
    panel("Regla por evento", body)
}

fn rule_row(page: &DeckPage, index: usize, rule: &Value) -> BoxedWidget {
    let enabled = rule["enabled"].as_bool().unwrap_or(true);
    let owner = page.clone();
    let toggle = check_box(enabled, move || {
        if let Some(slot) = owner.engine.borrow_mut().rules.get_mut(index) {
            slot["enabled"] = json!(!enabled);
        }
        owner.save_rules();
    });
    let cell = |content: String, width: f32| name_cell(Box::new(label(content, pal().ink_2, 12.0)), width);
    let owner = page.clone();
    let edit = small_button("Editar", Kind::Normal, move || owner.open_rule(Some(index)));
    let owner = page.clone();
    let test = small_button("Probar", Kind::Normal, move || owner.engine.borrow_mut().test_rule(index));
    let owner = page.clone();
    let delete = small_button("Borrar", Kind::Danger, move || {
        let removed = {
            let mut engine = owner.engine.borrow_mut();
            (index < engine.rules.len()).then(|| engine.rules.remove(index))
        };
        if let Some(rule) = removed {
            owner.save_rules();
            owner.add_log(true, &format!("Regla «{}» eliminada", rule["name"].as_str().unwrap_or("Regla")));
        }
    });
    line(
        8.0,
        vec![
            toggle,
            cell(rule["name"].as_str().unwrap_or("").to_string(), 170.0),
            cell(name_of(&EVENT_NAMES, rule["event_type"].as_str().unwrap_or("any")), 86.0),
            cell(name_of(&PLATFORM_NAMES, rule["platform"].as_str().unwrap_or("any")), 66.0),
            cell(rule["min_amount"].as_f64().unwrap_or(0.0).to_string(), 50.0),
            Box::new(label(Deck::describe_rule(rule), pal().ink_2, 12.0)),
            spacer(),
            edit,
            test,
            delete,
        ],
    )
}

fn rules_tab(page: &DeckPage) -> BoxedWidget {
    if let Some(editor) = page.rule_editor.get() {
        return scroll_page(&page.scrolls[2], vec![rule_form(page, &editor)]);
    }
    let _ = page.version.get();
    let rules = page.engine.borrow().rules.clone();
    let owner = page.clone();
    let add = small_button("Nueva regla", Kind::Primary, move || owner.open_rule(None));
    let body = if rules.is_empty() {
        vec![note("Todavía no hay reglas. Creá una con «Nueva regla»: por ejemplo, cambiar de escena cuando llega una raid.")]
    } else {
        rules.iter().enumerate().map(|(index, rule)| rule_row(page, index, rule)).collect()
    };
    scroll_page(&page.scrolls[2], vec![note("Ejecutan una acción cuando llega un evento del stream (sub, raid, regalo…)."), panel_with("Reglas", vec![add], false, body)])
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.deck else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let tab = page.tab.clone();
    let tabs = index_tabs(&["Botonera", "OBS", "Reglas"], page.tab.get(), move |i| tab.set(i));
    let body = match page.tab.get() {
        0 => keys_tab(ui, page),
        1 => obs_tab(page),
        _ => rules_tab(page),
    };
    stack(vec![tour::mark(Target::DeckTabs, None, tabs), body])
}

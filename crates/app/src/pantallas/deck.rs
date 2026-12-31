//! Control Deck: botonera, conexión con OBS y reglas por evento.

use crate::app::App;
use crate::form::SectionForm;
use crate::mailbox::Mailbox;
use crate::orders::{Net, NetCommand};
use crate::signal::{mark, push_lines, Signal};
use hub::alerts::AlertInput;
use hub::config::Config;
use hub::deck::{beep, default_settings, find_action, Action, Deck, Order, Saved, ACTIONS, DECK_PAGES, DECK_PER_PAGE, EVENT_NAMES, MAX_CHAIN, PLATFORM_NAMES};
use hub::hotkeys::{self, parse_hotkey, HotkeyEvent};
use hub::obs::{ObsCommand, ObsEvent};
use hub::summary::{local_time, now_secs};
use hub::tts_service::TtsCommand;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const MAX_LOG: usize = 100;
const CAPTURE_LIMIT: Duration = Duration::from_secs(10);

fn round_tenth(value: f64, max: f64) -> f64 {
    (value.clamp(0.0, max) * 10.0).round() / 10.0
}

fn read_number(value: &Value, max: f64) -> f64 {
    let raw = value.as_f64().or_else(|| value.as_str().and_then(|s| s.trim().replace(',', ".").parse().ok())).unwrap_or(0.0);
    round_tenth(raw, max)
}

fn read_params(action: Option<&Action>, raw: &Value) -> Value {
    let items = action.map_or(&[][..], |a| a.params).iter().map(|(key, _)| (key.to_string(), json!(raw[key].as_str().unwrap_or("").trim()))).collect();
    Value::Object(items)
}

#[derive(Clone)]
pub struct DeckPantalla {
    pub engine: Rc<RefCell<Deck>>,
    form: SectionForm,
    config: Arc<Config>,
    net: Net,
    log: Signal<Vec<String>>,
    connected: Signal<bool>,
    /// Lo último que contestó OBS al conectar.
    obs_message: Signal<String>,
    scenes: Signal<Vec<String>>,
    sources: Signal<BTreeMap<String, Vec<String>>>,
    inputs: Signal<Vec<String>>,
    auto: Signal<bool>,
    capturing: Signal<bool>,
    captured_key: Signal<Option<(u64, String)>>,
    capture_seq: Signal<u64>,
    captured: Mailbox<Option<String>>,
}

impl DeckPantalla {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let defaults = default_settings();
        let engine = Rc::new(RefCell::new(Deck::new(&config.section("deck", &defaults))));
        let form = SectionForm::new(config.clone(), "deck", &defaults, |_| {});
        let page = DeckPantalla {
            engine,
            form,
            config,
            net,
            log: Signal::new(Vec::new()),
            connected: Signal::new(false),
            obs_message: Signal::new(String::new()),
            scenes: Signal::new(Vec::new()),
            sources: Signal::new(BTreeMap::new()),
            inputs: Signal::new(Vec::new()),
            auto: Signal::new(true),
            capturing: Signal::new(false),
            captured_key: Signal::new(None),
            capture_seq: Signal::new(0),
            captured: Mailbox::default(),
        };
        page.sync_hotkeys();
        page.connect();
        page
    }

    fn add_log(&self, line: &str) {
        let time = local_time(now_secs(), "%H:%M:%S");
        push_lines(&self.log, [format!("[{time}] {line}")], MAX_LOG);
    }

    fn connect(&self) {
        let saved = self.config.store.settings();
        let host = saved["obs_host"].as_str().unwrap_or("localhost").trim().to_string();
        let host = if host.is_empty() { "localhost".to_string() } else { host };
        let port = saved["obs_port"].as_u64().unwrap_or(4455).clamp(1, 65535) as u16;
        let password = hub::secret::reveal(saved["obs_password"].as_str().unwrap_or(""));
        let _ = self.net.send(NetCommand::Obs(ObsCommand::Connect { host, port, password }));
    }

    pub fn is_connected(&self) -> bool {
        self.connected.get()
    }

    fn sync_hotkeys(&self) {
        let list: Vec<(u64, String)> = self.engine.borrow().buttons.iter().map(|b| (b["id"].as_u64().unwrap_or(0), b["hotkey"].as_str().unwrap_or("").to_string())).collect();
        let (bindings, warnings) = hotkeys::plan(&list);
        warnings.iter().for_each(|w| self.add_log(w));
        let _ = self.net.send(NetCommand::Hotkeys(bindings));
    }

    fn save_buttons(&self) -> Result<(), String> {
        let buttons = self.engine.borrow().buttons.clone();
        self.form.set("buttons", json!(buttons))
    }

    fn save_rules(&self) -> Result<(), String> {
        let rules = self.engine.borrow().rules.clone();
        self.form.set("rules", json!(rules))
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
            HotkeyEvent::Pressed(_) if self.capturing.get() => {}
            HotkeyEvent::Pressed(id) => self.engine.borrow_mut().press(id, now_secs()),
            HotkeyEvent::Failed(error) => self.add_log(&error),
        }
    }

    pub fn on_obs(&self, event: ObsEvent) {
        match event {
            ObsEvent::Connection(ok, message) => {
                self.connected.set(ok);
                self.obs_message.set(message.clone());
                self.add_log(&format!("[OBS] {message}"));
            }
            ObsEvent::Data { scenes, sources, inputs } => {
                self.scenes.set(scenes);
                self.sources.set(sources);
                self.inputs.set(inputs);
            }
            ObsEvent::Done(_, message) => self.add_log(&message),
            ObsEvent::Replay(_) | ObsEvent::ReplayClip(..) | ObsEvent::Levels(_) => {}
        }
    }

    /// Después de cada lote de eventos: reparte las órdenes del Deck y lee la hotkey capturada.
    pub fn sync(&self, app: &App) {
        let (orders, logs) = {
            let mut engine = self.engine.borrow_mut();
            (engine.take_orders(), engine.take_logs())
        };
        logs.iter().for_each(|(_, line)| self.add_log(line));
        for order in orders {
            if order.is_obs() {
                let _ = self.net.send(NetCommand::Obs(ObsCommand::Run(order)));
                continue;
            }
            let (_, message, state) = run_local(app, self, &order);
            let prefix = order.label.as_ref().map_or_else(String::new, |label| format!("[{label}] "));
            self.add_log(&format!("{prefix}{message}"));
            if let Some(on) = state.filter(|_| self.form.values()["sound_feedback"] == true) {
                beep(on);
            }
            mark();
        }
        if let Some(found) = self.captured.take() {
            let asked = self.capturing.get();
            self.capturing.set(false);
            if let Some(keys) = found.filter(|_| asked) {
                let seq = self.capture_seq.get() + 1;
                self.capture_seq.set(seq);
                self.captured_key.set(Some((seq, keys)));
            }
        }
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        if self.connected.get() { ("bien", "OBS conectado") } else { ("apagado", "OBS desconectado") }
    }

    /// Los botones armados, para tenerlos a mano en «Directo».
    pub fn quick(&self, app: &App) -> Vec<Value> {
        let ready = |b: &&Value| !b["action_id"].as_str().unwrap_or("").trim().is_empty();
        let named = |b: &Value| {
            let action = b["action_id"].as_str().unwrap_or("").trim();
            let label = b["label"].as_str().filter(|l| !l.is_empty()).or_else(|| ACTIONS.iter().find(|a| a.id == action).map(|a| a.name));
            json!({ "id": b["id"], "nombre": label.unwrap_or(action), "on": key_state(app, self, action) })
        };
        self.engine.borrow().buttons.iter().filter(ready).map(named).collect()
    }

    pub fn view(&self, app: &App) -> Value {
        let engine = self.engine.borrow();
        let buttons: Vec<Value> = engine
            .buttons
            .iter()
            .map(|b| {
                let action = b["action_id"].as_str().unwrap_or("").trim();
                let mut item = b.clone();
                item["estado"] = json!(key_state(app, self, action));
                item
            })
            .collect();
        let rules: Vec<Value> = engine
            .rules
            .iter()
            .map(|r| {
                let mut item = r.clone();
                item["descripcion"] = json!(Deck::describe_rule(r));
                item
            })
            .collect();
        drop(engine);

        let actions: Vec<Value> = ACTIONS
            .iter()
            .map(|a| {
                json!({
                    "id": a.id,
                    "nombre": a.name,
                    "alterna": a.toggle,
                    "params": a.params,
                })
            })
            .collect();

        let saved = self.config.store.settings();
        let captured = self.captured_key.get().map(|(seq, tecla)| json!({ "seq": seq, "tecla": tecla }));

        json!({
            "ajustes": self.form.values(),
            "botones": buttons,
            "paginas": DECK_PAGES,
            "por_pagina": DECK_PER_PAGE,
            "max_pasos": MAX_CHAIN,
            "reglas": rules,
            "acciones": actions,
            "eventos": EVENT_NAMES,
            "plataformas": PLATFORM_NAMES,
            "obs": {
                "conectado": self.connected.get(),
                "mensaje": self.obs_message.get(),
                "auto": self.auto.get(),
                "host": saved["obs_host"].as_str().unwrap_or("localhost"),
                "puerto": saved["obs_port"].as_u64().unwrap_or(4455),
                "contrasena": hub::secret::reveal(saved["obs_password"].as_str().unwrap_or("")),
                "escenas": self.scenes.get(),
                "fuentes": self.sources.get(),
                "entradas": self.inputs.get(),
            },
            "capturando": self.capturing.get(),
            "tecla_capturada": captured,
            "registro": self.log.get(),
        })
    }

    pub fn act(&self, app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "pulsar" => {
                let id = args["id"].as_u64().ok_or("Falta el botón.")?;
                self.engine.borrow_mut().press(id, now_secs());
                self.sync(app);
                Ok(Value::Null)
            }
            "guardar_boton" => self.save_button(args),
            "validar_hotkey" => Ok(self.check_hotkey(args)),
            "capturar_hotkey" => self.start_capture(),
            "ajuste" => self.form.set_from(args).map(|()| Value::Null),
            "guardar_regla" => self.save_rule(args),
            "alternar_regla" => self.toggle_rule(args),
            "probar_regla" => {
                let index = args["indice"].as_u64().ok_or("Falta la regla.")? as usize;
                self.engine.borrow_mut().test_rule(index);
                self.sync(app);
                Ok(Value::Null)
            }
            "borrar_regla" => self.delete_rule(args),
            "obs_conectar" => self.obs_connect(args),
            "obs_desconectar" => {
                let _ = self.net.send(NetCommand::Obs(ObsCommand::Disconnect));
                Ok(Value::Null)
            }
            "obs_refrescar" => {
                let _ = self.net.send(NetCommand::Obs(ObsCommand::Refresh));
                Ok(Value::Null)
            }
            "obs_auto" => {
                let next = args["valor"].as_bool().unwrap_or(!self.auto.get());
                self.auto.set(next);
                let _ = self.net.send(NetCommand::Obs(ObsCommand::SetAutoReconnect(next)));
                Ok(Value::Null)
            }
            "limpiar" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn check_hotkey(&self, args: &Value) -> Value {
        let id = args["id"].as_u64().unwrap_or(u64::MAX);
        let raw = args["hotkey"].as_str().unwrap_or("");
        match parse_hotkey(raw) {
            Ok(None) => json!({ "ok": true, "mensaje": "Sin hotkey: la tecla solo se usa con el mouse.", "canonica": "" }),
            Err(e) => json!({ "ok": false, "mensaje": e, "canonica": "" }),
            Ok(Some(hotkey)) => {
                let engine = self.engine.borrow();
                let other = engine.buttons.iter().find(|b| b["id"] != id && matches!(parse_hotkey(b["hotkey"].as_str().unwrap_or("")), Ok(Some(h)) if h.canonical == hotkey.canonical));
                match other {
                    Some(b) => json!({ "ok": false, "mensaje": format!("Ya está asignada al botón #{}.", b["id"].as_u64().unwrap_or(0) + 1), "canonica": hotkey.canonical }),
                    None => json!({ "ok": true, "mensaje": format!("Válida: {}", hotkey.canonical), "canonica": hotkey.canonical }),
                }
            }
        }
    }

    fn start_capture(&self) -> Result<Value, String> {
        if self.capturing.get() {
            return Ok(Value::Null);
        }
        self.capturing.set(true);
        let mail = self.captured.clone();
        std::thread::spawn(move || mail.put(hotkeys::capture(CAPTURE_LIMIT)));
        Ok(Value::Null)
    }

    fn save_button(&self, args: &Value) -> Result<Value, String> {
        let id = args["id"].as_u64().ok_or("Falta el botón.")?;
        let canonical = {
            let found = parse_hotkey(args["hotkey"].as_str().unwrap_or(""))?;
            found.map_or_else(String::new, |h| h.canonical)
        };
        let action = find_action(args["action_id"].as_str().unwrap_or(""));
        let then: Vec<Value> = args["then"]
            .as_array()
            .into_iter()
            .flatten()
            .take(MAX_CHAIN)
            .filter_map(|step| {
                let step_action = find_action(step["action_id"].as_str().unwrap_or(""))?;
                Some(json!({
                    "action_id": step_action.id,
                    "params": read_params(Some(step_action), &step["params"]),
                    "delay": read_number(&step["delay"], 600.0),
                }))
            })
            .collect();
        let button = json!({
            "id": id,
            "label": args["label"].as_str().unwrap_or("").trim(),
            "action_id": action.map_or("", |a| a.id),
            "hotkey": canonical,
            "params": read_params(action, &args["params"]),
            "then": then,
        });
        if let Some(slot) = self.engine.borrow_mut().buttons.iter_mut().find(|b| b["id"] == id) {
            *slot = button;
        }
        self.save_buttons()?;
        self.sync_hotkeys();
        self.add_log(&format!("Botón #{} actualizado", id + 1));
        Ok(Value::Null)
    }

    fn save_rule(&self, args: &Value) -> Result<Value, String> {
        let action = find_action(args["action_id"].as_str().unwrap_or("")).ok_or("Elegí una acción para la regla.")?;
        let raw_name = args["name"].as_str().unwrap_or("").trim();
        let name = if raw_name.is_empty() { "Regla".to_string() } else { raw_name.to_string() };
        let event_type = args["event_type"].as_str().filter(|k| EVENT_NAMES.iter().any(|(e, _)| e == k)).unwrap_or("any");
        let platform = args["platform"].as_str().filter(|k| PLATFORM_NAMES.iter().any(|(p, _)| p == k)).unwrap_or("any");
        let id = args["id"].as_str().filter(|s| !s.is_empty()).map_or_else(|| format!("rule_{}", (now_secs() * 1000.0) as u64), str::to_string);
        let rule = json!({
            "id": id,
            "name": name,
            "enabled": args["enabled"].as_bool().unwrap_or(true),
            "event_type": event_type,
            "platform": platform,
            "min_amount": read_number(&args["min_amount"], 1_000_000.0),
            "action_id": action.id,
            "action_params": read_params(Some(action), &args["action_params"]),
            "revert_delay": read_number(&args["revert_delay"], 300.0),
        });
        let index = args["indice"].as_u64().map(|i| i as usize);
        {
            let mut engine = self.engine.borrow_mut();
            match index.filter(|i| *i < engine.rules.len()) {
                Some(i) => engine.rules[i] = rule,
                None => engine.rules.push(rule),
            }
        }
        self.save_rules()?;
        self.add_log(&format!("Regla «{name}» guardada"));
        Ok(Value::Null)
    }

    fn toggle_rule(&self, args: &Value) -> Result<Value, String> {
        let index = args["indice"].as_u64().ok_or("Falta la regla.")? as usize;
        {
            let mut engine = self.engine.borrow_mut();
            let slot = engine.rules.get_mut(index).ok_or("No se encontró esa regla.")?;
            let current = slot["enabled"].as_bool().unwrap_or(true);
            slot["enabled"] = json!(args["activo"].as_bool().unwrap_or(!current));
        }
        self.save_rules()?;
        Ok(Value::Null)
    }

    fn delete_rule(&self, args: &Value) -> Result<Value, String> {
        let index = args["indice"].as_u64().ok_or("Falta la regla.")? as usize;
        let removed = {
            let mut engine = self.engine.borrow_mut();
            (index < engine.rules.len()).then(|| engine.rules.remove(index))
        };
        let Some(rule) = removed else {
            return Err("No se encontró esa regla.".to_string());
        };
        self.save_rules()?;
        self.add_log(&format!("Regla «{}» eliminada", rule["name"].as_str().unwrap_or("Regla")));
        Ok(Value::Null)
    }

    fn obs_connect(&self, args: &Value) -> Result<Value, String> {
        if args["host"].is_string() || args["puerto"].is_number() || args["puerto"].is_string() {
            let port = args["puerto"]
                .as_u64()
                .or_else(|| args["puerto"].as_str().and_then(|s| s.trim().parse().ok()))
                .filter(|p| (1..=65535).contains(p))
                .ok_or("El puerto de OBS tiene que ser un número del 1 al 65535 (el normal es 4455).")?;
            let host = args["host"].as_str().unwrap_or("").trim();
            let host = if host.is_empty() { "localhost" } else { host };
            let password = args["contrasena"].as_str().unwrap_or("");
            for (key, value) in [("obs_host", json!(host)), ("obs_port", json!(port)), ("obs_password", json!(hub::secret::protect(password)))] {
                self.config.store.set_value(key, value)?;
            }
            self.auto.set(true);
            let _ = self.net.send(NetCommand::Obs(ObsCommand::SetAutoReconnect(true)));
            mark();
        }
        self.connect();
        Ok(Value::Null)
    }
}

fn tts_flag(app: &App, key: &str, default: bool) -> bool {
    app.tts.get().settings[key].as_bool().unwrap_or(default)
}

fn set_states(app: &App, tts: bool, alerts: bool, videoshare: bool) {
    app.tts_control.send(TtsCommand::Set("enabled".into(), json!(tts)));
    app.alertas.set_enabled(alerts);
    app.video.set_accepting(videoshare);
}

/// Ejecuta una acción de la app. Devuelve si salió bien, el mensaje y, si alterna algo, cómo quedó.
fn run_local(app: &App, deck: &DeckPantalla, order: &Order) -> (bool, String, Option<bool>) {
    let flip = |on: bool, name: &str| (true, format!("{name} {}", if on { "activado" } else { "desactivado" }), Some(on));
    match order.action.as_str() {
        "panic" => {
            let saved = deck.engine.borrow_mut().panic.take();
            match saved {
                Some(saved) => {
                    let _ = deck.form.set("panic", Value::Null);
                    set_states(app, saved.tts, saved.alerts, saved.videoshare);
                    (true, "Silenciar todo desactivado: todo volvió como estaba".to_string(), Some(false))
                }
                None => {
                    let current = Saved { tts: tts_flag(app, "enabled", true), alerts: app.alertas.enabled(), videoshare: app.video.accepting() };
                    deck.engine.borrow_mut().panic = Some(current);
                    // Si se cierra la app así, al volver hay que saber qué estaba prendido
                    let _ = deck.form.set("panic", current.to_json());
                    set_states(app, false, false, false);
                    (true, "Silenciar todo activado: TTS, Alertas y VideoShare apagados".to_string(), Some(true))
                }
            }
        }
        "tts.enabled" => {
            let next = !tts_flag(app, "enabled", true);
            app.tts_control.send(TtsCommand::Set("enabled".into(), json!(next)));
            flip(next, "TTS")
        }
        "tts.read_alerts" => {
            let next = !tts_flag(app, "read_alerts", false);
            app.tts_control.send(TtsCommand::Set("read_alerts".into(), json!(next)));
            flip(next, "Lectura de alertas")
        }
        "tts.skip" => {
            app.tts_control.send(TtsCommand::Skip);
            (true, "TTS: mensaje actual salteado".to_string(), None)
        }
        "tts.clear" => {
            app.tts_control.send(TtsCommand::Clear);
            (true, "TTS: cola vaciada".to_string(), None)
        }
        "alerts.enabled" => {
            let next = !app.alertas.enabled();
            app.alertas.set_enabled(next);
            flip(next, "Overlay de alertas")
        }
        "alerts.test" => {
            let alert = AlertInput { kind: "sub", platform: "twitch", username: "DeckUser".into(), amount: Some(1.0), test: true, ..Default::default() };
            let _ = deck.net.send(NetCommand::TestAlert(alert));
            (true, "Alerta de prueba enviada al overlay".to_string(), None)
        }
        "videoshare.enabled" => {
            let next = !app.video.accepting();
            app.video.set_accepting(next);
            flip(next, "VideoShare")
        }
        "videoshare.skip" => {
            app.video.skip();
            (true, "VideoShare: pasando al siguiente video".to_string(), None)
        }
        "videoshare.pause" => match app.video.toggle_pause() {
            Some(paused) => (true, format!("VideoShare: {}", if paused { "en pausa" } else { "reanudado" }), None),
            None => (false, "VideoShare: no hay nada reproduciéndose".to_string(), None),
        },
        other => (false, format!("Acción desconocida «{other}»"), None),
    }
}

/// Cómo está lo que alterna esta tecla (las de OBS no tienen luz).
fn key_state(app: &App, deck: &DeckPantalla, action: &str) -> Option<bool> {
    match action {
        "panic" => Some(deck.engine.borrow().panic.is_some()),
        "tts.enabled" => Some(app.tts.get().settings["enabled"].as_bool().unwrap_or(true)),
        "tts.read_alerts" => Some(app.tts.get().settings["read_alerts"].as_bool().unwrap_or(false)),
        "alerts.enabled" => Some(app.alertas.enabled()),
        "videoshare.enabled" => Some(app.video.accepting()),
        _ => None,
    }
}

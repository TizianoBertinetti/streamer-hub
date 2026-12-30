//! Kick Plays: el chat aprieta teclas en el juego.

use crate::app::App;
use crate::form::SectionForm;
use crate::orders::{Net, NetCommand};
use crate::signal::{mark, push_lines, Signal};
use hub::config::Config;
use hub::kickplays::{default_settings, parse_keys, preset, KickPlays as Engine, WindowsKeyboard, BROWSERS, PRESET_NAMES};
use hub::summary::{local_time, now_secs};
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

const DETECT_SECONDS: f64 = 3.0;
const MAX_LOG: usize = 200;
const APP_TITLE: &str = "Streamer Hub";

#[derive(Clone)]
pub struct KickPlays {
    pub engine: Rc<RefCell<Engine>>,
    form: SectionForm,
    net: Net,
    log: Signal<Vec<String>>,
    last: Signal<Option<Value>>,
    window_notice: Signal<Option<String>>,
    detect_at: Rc<Cell<Option<f64>>>,
}

/// Errores de la tabla de comandos: repetidos y teclas que no existen.
fn validate(commands: &[Value]) -> (bool, usize, Vec<String>) {
    let mut errors = Vec::new();
    let mut seen = HashSet::new();
    for command in commands {
        let name = command["command"].as_str().unwrap_or("");
        if name.is_empty() {
            continue;
        }
        if !seen.insert(name) {
            errors.push(format!("«{name}» está repetido"));
        }
        if let Err(e) = parse_keys(command["keys"].as_str().unwrap_or("")) {
            errors.push(format!("«{name}»: {e}"));
        }
    }
    let ok = errors.is_empty();
    errors.truncate(3);
    (ok, seen.len(), errors)
}

impl KickPlays {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let defaults = default_settings();
        let mut settings = config.section("games.kickplays", &defaults);
        let missing = settings["commands"].is_null();
        if missing {
            settings["commands"] = preset(settings["preset"].as_str().unwrap_or(PRESET_NAMES[0]));
        }
        let commands = settings["commands"].clone();
        let engine = Rc::new(RefCell::new(Engine::new(settings, Arc::new(WindowsKeyboard))));
        let shared = engine.clone();
        let form = SectionForm::new(config, "games.kickplays", &defaults, move |values| shared.borrow_mut().set_settings(values.clone()));
        if missing {
            let _ = form.set("commands", commands);
        }
        KickPlays {
            engine,
            form,
            net,
            log: Signal::new(Vec::new()),
            last: Signal::new(None),
            window_notice: Signal::new(None),
            detect_at: Rc::new(Cell::new(None)),
        }
    }

    pub fn feed_chat(&self, message: &ChatMessage) {
        self.engine.borrow_mut().handle_chat(message, now_secs());
    }

    /// Una vez por segundo: la votación y «Detectar».
    pub fn tick(&self) {
        let now = now_secs();
        self.engine.borrow_mut().tick(now);
        if self.detect_at.get().is_some_and(|at| now >= at) {
            self.detect_at.set(None);
            self.grab_window();
            mark();
        } else if self.engine.borrow().enabled() {
            mark();
        }
    }

    fn grab_window(&self) {
        let keyboard = self.engine.borrow().keyboard.clone();
        let (title, process) = (keyboard.foreground_title().trim().to_string(), keyboard.foreground_process());
        if BROWSERS.contains(&process.as_str()) {
            self.window_notice.set(Some("Eso es un navegador: Kick Plays no le manda teclas.".to_string()));
            return;
        }
        if !title.is_empty() && !title.contains(APP_TITLE) {
            let _ = self.form.set("window_title", json!(title));
            let _ = self.form.set("window_process", json!(process));
            self.window_notice.set(None);
        }
    }

    /// Después de cada lote de eventos: registro y aviso al overlay.
    pub fn sync(&self) {
        let mut engine = self.engine.borrow_mut();
        let (executed, logs) = (engine.take_executed(), engine.take_logs());
        let state = engine.take_state_dirty().then(|| engine.overlay_state());
        drop(engine);
        let time = local_time(now_secs(), "%H:%M:%S");
        let mut lines: Vec<String> = logs.iter().map(|l| format!("[{time}] {l}")).collect();
        for event in executed {
            let votes = event["votes"].as_u64();
            let user = event["user"].as_str().unwrap_or("");
            let command = event["command"].as_str().unwrap_or("");
            let keys = event["keys"].as_str().unwrap_or("");
            let who = votes.map_or_else(|| format!("@{user}"), |n| format!("{n} votos"));
            lines.push(format!("[{time}] {} · {who} ({keys})", command.to_uppercase()));
            self.last.set(Some(json!({
                "comando": command,
                "teclas": keys,
                "usuario": user,
                "votos": votes,
            })));
            let data = json!({
                "user": event["user"],
                "platform": event["platform"],
                "command": event["command"],
                "votes": votes.unwrap_or(0),
            });
            let _ = self.net.send(NetCommand::OverlayEvent("kickplays_event", data));
        }
        if let Some(state) = state {
            let _ = self.net.send(NetCommand::OverlayState("kickplays_state", state));
            mark();
        }
        push_lines(&self.log, lines, MAX_LOG);
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        if self.engine.borrow().enabled() {
            ("bien", "Prendido")
        } else {
            ("apagado", "Apagado")
        }
    }

    pub fn view(&self, _app: &App) -> Value {
        let settings = self.form.values();
        let saved = settings["commands"].as_array().cloned().unwrap_or_default();
        let (ok, count, errors) = validate(&saved);
        let engine = self.engine.borrow();
        let votes: Vec<Value> = engine.tally().into_iter().take(5).map(|(comando, cantidad)| json!({ "comando": comando, "votos": cantidad })).collect();
        let vote_left = engine.vote_left;
        let window_active = engine.window_ok();
        drop(engine);
        json!({
            "ajustes": settings,
            "detectando": self.detect_at.get().is_some(),
            "ventana": {
                "activa": window_active,
                "aviso": self.window_notice.get(),
            },
            "presets": PRESET_NAMES,
            "validacion": {
                "ok": ok,
                "cantidad": count,
                "errores": errors,
            },
            "ultimo": self.last.get(),
            "votacion": {
                "votos": votes,
                "faltan": vote_left,
            },
            "registro": self.log.get(),
        })
    }

    pub fn act(&self, _app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "activar" => self.toggle(args),
            "ventana" => self.set_window(args),
            "detectar" => {
                self.window_notice.set(None);
                self.detect_at.set(Some(now_secs() + DETECT_SECONDS));
                mark();
                Ok(Value::Null)
            }
            "ajuste" => {
                self.form.set_from(args)?;
                self.sync();
                Ok(Value::Null)
            }
            "cargar_preset" => self.load_preset(args),
            "guardar_comandos" => self.save_commands(args),
            "limpiar" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn toggle(&self, args: &Value) -> Result<Value, String> {
        let current = self.form.values()["enabled"].as_bool().unwrap_or(false);
        let next = args["valor"].as_bool().unwrap_or(!current);
        if next && self.form.values()["window_title"].as_str().unwrap_or("").trim().is_empty() {
            return Err("Primero elegí la ventana del juego.".to_string());
        }
        self.form.set("enabled", json!(next))?;
        self.sync();
        Ok(Value::Null)
    }

    fn set_window(&self, args: &Value) -> Result<Value, String> {
        let text = args["titulo"].as_str().unwrap_or("").trim().to_string();
        if self.form.values()["window_title"].as_str() != Some(text.as_str()) {
            // Escrito a mano: el ejecutable que se había detectado puede ser de otro juego
            self.form.set("window_title", json!(text))?;
            self.form.set("window_process", json!(""))?;
        }
        self.window_notice.set(None);
        Ok(Value::Null)
    }

    fn load_preset(&self, args: &Value) -> Result<Value, String> {
        let name = args["preset"].as_str().and_then(|p| PRESET_NAMES.iter().find(|n| **n == p).copied()).ok_or("Elegí un preset de la lista.")?;
        let commands = preset(name);
        self.form.set("preset", json!(name))?;
        self.form.set("commands", commands)?;
        Ok(Value::Null)
    }

    fn save_commands(&self, args: &Value) -> Result<Value, String> {
        let list = args["comandos"].as_array().ok_or("Faltan los comandos.")?;
        let commands: Vec<Value> = list
            .iter()
            .map(|item| {
                let command = item["command"].as_str().unwrap_or("").trim().to_lowercase();
                let keys = item["keys"].as_str().unwrap_or("").trim().to_uppercase();
                let hold = item["hold_ms"].as_i64().or_else(|| item["hold_ms"].as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(150);
                json!({ "command": command, "keys": keys, "hold_ms": hold })
            })
            .collect();
        self.form.set("commands", json!(commands))?;
        Ok(Value::Null)
    }
}

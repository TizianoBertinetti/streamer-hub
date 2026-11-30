//! Kick Plays: el chat aprieta teclas en el juego (`app/kickplays_ui.py`).

use crate::kit::*;
use crate::pages::{console, log_line, scroll_page};
use crate::section_form::{field, Choices, SectionForm};
use crate::settings_page::{self, NetCommand};
use crate::theme::*;
use crate::win::WINDOW_TITLE;
use crate::Ui;
use creamui_core::layout::Dimension;
use creamui_core::BoxedWidget;
use creamui_reactive::Signal;
use crate::smooth::SmoothScroll;
use creamui_widgets::{AutoScrollController, SelectController, TextController};
use hub::config::Config;
use hub::kickplays::{default_settings, parse_keys, preset, KickPlays, WindowsKeyboard, BROWSERS, PRESET_NAMES};
use hub::summary::{local_time, now_secs};
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const MODES: Choices = &[("anarchy", "Anarquía"), ("democracy", "Democracia")];
const PLATFORMS: [(&str, &str); 4] = [("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube")];
const DETECT_SECONDS: f64 = 3.0;
const MAX_LOG: usize = 200;

/// Los tres campos de una fila de comandos.
type CommandRow = [TextController; 3];

#[derive(Clone)]
pub struct KickPlaysPage {
    pub engine: Rc<RefCell<KickPlays>>,
    form: SectionForm,
    net: UnboundedSender<NetCommand>,
    scroll: SmoothScroll,
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    last: Signal<Option<String>>,
    window: TextController,
    window_status: Signal<Option<(bool, String)>>,
    detect_at: Rc<Cell<Option<f64>>>,
    preset_index: Signal<usize>,
    preset_select: SelectController,
    rows: Rc<RefCell<Vec<CommandRow>>>,
}

fn row_of(command: &Value) -> CommandRow {
    [
        TextController::new(command["command"].as_str().unwrap_or("")),
        TextController::new(command["keys"].as_str().unwrap_or("")),
        TextController::new(command["hold_ms"].as_i64().unwrap_or(150).to_string()),
    ]
}

impl KickPlaysPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let defaults = default_settings();
        let mut settings = config.section("games.kickplays", &defaults);
        let missing = settings["commands"].is_null();
        if missing {
            settings["commands"] = preset(settings["preset"].as_str().unwrap_or(PRESET_NAMES[0]));
        }
        let window = TextController::new(settings["window_title"].as_str().unwrap_or(""));
        let preset_index = PRESET_NAMES.iter().position(|p| settings["preset"] == *p).unwrap_or(0);
        let rows = settings["commands"].as_array().map(|l| l.iter().map(row_of).collect()).unwrap_or_default();
        let commands = settings["commands"].clone();
        let engine = Rc::new(RefCell::new(KickPlays::new(settings, Arc::new(WindowsKeyboard))));
        let shared = engine.clone();
        let form = SectionForm::new(config, "games.kickplays", &defaults, move |values| shared.borrow_mut().set_settings(values.clone()));
        if missing {
            form.set("commands", commands);
        }
        KickPlaysPage {
            engine,
            form,
            net,
            scroll: SmoothScroll::default(),
            log: Signal::new(Vec::new()),
            log_scroll: AutoScrollController::new(),
            last: Signal::new(None),
            window,
            window_status: Signal::new(None),
            detect_at: Rc::new(Cell::new(None)),
            preset_index: Signal::new(preset_index),
            preset_select: SelectController::new(preset_index),
            rows: Rc::new(RefCell::new(rows)),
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
        }
    }

    fn grab_window(&self) {
        let keyboard = self.engine.borrow().keyboard.clone();
        let (title, process) = (keyboard.foreground_title().trim().to_string(), keyboard.foreground_process());
        if BROWSERS.contains(&process.as_str()) {
            self.window_status.set(Some((false, "△ Eso es un navegador: Kick Plays no le manda teclas.".to_string())));
            return;
        }
        if !title.is_empty() && !title.contains(WINDOW_TITLE) {
            self.window.set_value(title.clone());
            self.form.set("window_title", json!(title));
            self.form.set("window_process", json!(process));
            self.window_status.set(None);
        }
    }

    /// Después de cada lote de eventos: registro y aviso al overlay.
    pub fn sync(&self) {
        let mut engine = self.engine.borrow_mut();
        let (executed, logs) = (engine.take_executed(), engine.take_logs());
        let state = engine.take_state_dirty().then(|| engine.overlay_state());
        drop(engine);
        let time = local_time(now_secs(), "%H:%M:%S");
        let mut lines: Vec<String> = logs.iter().map(|l| format!("{time}  {l}")).collect();
        for event in executed {
            let who = event["votes"].as_u64().map_or_else(|| format!("@{}", event["user"].as_str().unwrap_or("")), |n| format!("{n} votos"));
            let text = format!("{}  ·  {who}  →  {}", event["command"].as_str().unwrap_or("").to_uppercase(), event["keys"].as_str().unwrap_or(""));
            lines.push(format!("{time}  ○  {text}"));
            self.last.set(Some(text));
            let data = json!({ "user": event["user"], "platform": event["platform"], "command": event["command"], "votes": event["votes"].as_u64().unwrap_or(0) });
            let _ = self.net.send(NetCommand::OverlayEvent("kickplays_event", data));
        }
        if let Some(state) = state {
            let _ = self.net.send(NetCommand::OverlayEvent("kickplays_state", state));
        }
        if !lines.is_empty() {
            self.log.update(|list| {
                list.extend(lines);
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
    }

    pub fn badge(&self) -> (Light, &'static str) {
        if self.engine.borrow().enabled() {
            (Light::Ok, "Activo")
        } else {
            (Light::Idle, "Apagado")
        }
    }

    /// Guarda la tabla como está escrita.
    fn save_rows(&self) {
        let commands: Vec<Value> = self
            .rows
            .borrow()
            .iter()
            .map(|[command, keys, hold]| {
                json!({ "command": command.value().trim().to_lowercase(), "keys": keys.value().trim().to_uppercase(), "hold_ms": hold.value().trim().parse::<i64>().unwrap_or(150) })
            })
            .collect();
        self.form.set("commands", json!(commands));
    }

    fn load_preset(&self) {
        let name = PRESET_NAMES[self.preset_index.peek().min(PRESET_NAMES.len() - 1)];
        let commands = preset(name);
        *self.rows.borrow_mut() = commands.as_array().map(|l| l.iter().map(row_of).collect()).unwrap_or_default();
        self.form.set("preset", json!(name));
        self.form.set("commands", commands);
    }
}

/// Errores de la tabla: repetidos y teclas que no existen.
fn validate(commands: &[Value]) -> (bool, String) {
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
    if errors.is_empty() {
        (true, format!("○ {} comandos listos.", seen.len()))
    } else {
        (false, format!("× {}", errors.into_iter().take(3).collect::<Vec<_>>().join("; ")))
    }
}

fn state_panel(page: &KickPlaysPage) -> BoxedWidget {
    let form = &page.form;
    let on = form.values()["enabled"].as_bool().unwrap_or(false);
    let toggle = {
        let page = page.clone();
        check("Kick Plays activo: el chat manda teclas al juego", on, move || {
            if !on && page.form.peek()["window_title"].as_str().unwrap_or("").is_empty() {
                page.window_status.set(Some((false, "△ Primero elegí la ventana del juego.".to_string())));
                return;
            }
            page.form.set("enabled", json!(!on));
            page.sync();
        })
    };
    let title = {
        let (form, input) = (form.clone(), page.window.clone());
        commit_field(&page.window, "parte del título, ej.: GTA: San Andreas", Dimension::Percent(1.0), move || {
            let text = input.value().trim().to_string();
            if form.peek()["window_title"].as_str() != Some(text.as_str()) {
                // Escrito a mano: el ejecutable que se había detectado puede ser de otro juego
                form.set("window_title", json!(text));
                form.set("window_process", json!(""));
            }
        })
    };
    let detecting = page.detect_at.get().is_some();
    let detect = {
        let page = page.clone();
        button(if detecting { "Pasá al juego…" } else { "Detectar (3 s)" }, Kind::Normal, move || page.detect_at.set(Some(now_secs() + DETECT_SECONDS)))
    };
    let target = form.values()["window_title"].as_str().unwrap_or("").to_string();
    let status = page.window_status.get().unwrap_or_else(|| {
        if target.is_empty() {
            (false, "Sin ventana elegida: no se manda ninguna tecla.".to_string())
        } else if page.engine.borrow().window_ok() {
            (true, "○ El juego es la ventana activa.".to_string())
        } else {
            (false, "El juego no es la ventana activa ahora.".to_string())
        }
    });
    panel(
        "Estado",
        vec![
            toggle,
            field("Modo", form.choice("mode", MODES)),
            field("Ventana del juego", field_line(6.0, vec![title, detect])),
            status_text(status.0, status.1),
            note("Por seguridad, las teclas solo se mandan si la ventana activa es la del juego: si estás en OBS o en el chat, no se escribe nada."),
        ],
    )
}

fn commands_panel(page: &KickPlaysPage) -> BoxedWidget {
    let names: Vec<String> = PRESET_NAMES.iter().map(|n| n.to_string()).collect();
    let chosen = page.preset_index.clone();
    let load = page.clone();
    let mut body = vec![field(
        "Preset",
        field_line(8.0, vec![select(&names, &page.preset_select, move |i| chosen.set(i)), button("Cargar", Kind::Normal, move || load.load_preset())]),
    )];
    let rows = page.rows.borrow().clone();
    for (index, [command, keys, hold]) in rows.iter().enumerate() {
        let save = |input: &TextController, hint: &str, width: Dimension| {
            let page = page.clone();
            commit_field(input, hint, width, move || page.save_rows())
        };
        let remove = {
            let page = page.clone();
            small_button("Quitar", Kind::Danger, move || {
                page.rows.borrow_mut().remove(index);
                page.save_rows();
            })
        };
        body.push(line(6.0, vec![save(command, "comando", Dimension::Percent(0.4)), save(keys, "teclas", Dimension::Percent(0.3)), save(hold, "ms", Dimension::Length(70.0)), remove]));
    }
    let add = {
        let page = page.clone();
        button("Agregar comando", Kind::Normal, move || {
            page.rows.borrow_mut().push(row_of(&json!({ "command": "nuevo", "keys": "W", "hold_ms": 200 })));
            page.save_rows();
        })
    };
    body.push(line(8.0, vec![add]));
    let saved = page.form.values()["commands"].as_array().cloned().unwrap_or_default();
    let (ok, text) = validate(&saved);
    body.push(status_text(ok, text));
    body.push(note("Comando del chat, teclas y duración en milisegundos. Teclas: letras, números, SPACE, ENTER, SHIFT, CTRL, ALT, UP/DOWN/LEFT/RIGHT, F1–F12, NUM0–NUM9. Varias juntas con +, ej.: W+SPACE."));
    panel("Comandos", body)
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.kickplays else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let _ = ui.clock.get();
    let form = &page.form;
    let checks = PLATFORMS.iter().map(|(key, name)| form.check_in(name, "platforms", key)).collect();
    let rules = panel(
        "Reglas",
        vec![
            field("Prefijo", form.text("prefix", "vacío = el comando solo, ej.: arriba")),
            field("Cooldown por usuario", form.number("user_cooldown", 0, 60, "s")),
            field("Máximo por segundo", form.number("max_per_second", 1, 20, "comandos")),
            field("Votación (democracia)", form.number("vote_seconds", 2, 60, "s")),
            field("Plataformas", field_line(14.0, checks)),
        ],
    );
    let mut left = vec![state_panel(page), rules];
    if let Ok(settings) = &ui.settings {
        left.push(settings_page::obs_link_panel(settings, "kickplays"));
    }
    let last = page.last.get();
    let mut live = vec![now_playing("Último comando", last.as_deref().unwrap_or("Todavía no hubo comandos"), last.is_some())];
    let engine = page.engine.borrow();
    if engine.enabled() && engine.mode() == "democracy" {
        let ranking: Vec<String> = engine.tally().iter().take(5).map(|(k, v)| format!("{k} ({v})")).collect();
        let ranking = if ranking.is_empty() { "sin votos".to_string() } else { ranking.join(", ") };
        live.push(paragraph(format!("Votación: {ranking} · se ejecuta en {} s", engine.vote_left), pal().ink_2, 13.0));
    }
    drop(engine);
    live.push(console(page.log.get().iter().map(|l| log_line(l)).collect(), &page.log_scroll, Some(150.0)));
    scroll_page(&page.scroll, vec![columns(left, vec![commands_panel(page), panel("En vivo", live)])])
}

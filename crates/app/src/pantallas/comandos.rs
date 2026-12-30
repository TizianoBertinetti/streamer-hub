//! Comandos propios del chat y mensajes automáticos. Contestan por la cuenta de Kick de Moderación.

use super::puntos::Puntos;
use crate::app::App;
use crate::form::SectionForm;
use crate::orders::{Net, NetCommand};
use crate::signal::{push_lines, Signal};
use hub::commands::{clean_name, default_settings, make_command, make_timer, triggers, Commands, Draft, Lookup, MAX_COMMANDS, MAX_TIMERS, SECTION, VARIABLES};
use hub::config::Config;
use hub::kick_account::AccountOrder;
use hub::summary::{local_time, now_secs};
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

const MAX_LOG: usize = 300;

#[derive(Clone)]
pub struct Comandos {
    pub engine: Rc<RefCell<Commands>>,
    config: Arc<Config>,
    form: SectionForm,
    net: Net,
    log: Signal<Vec<String>>,
}

fn new_id(prefix: &str) -> String {
    format!("{prefix}{}", (now_secs() * 1000.0) as u64)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

/// Cambia el que tenga el mismo id, o lo agrega si entra.
fn put(list: &mut Vec<Value>, item: Value, max: usize, name: &str) -> Result<(), String> {
    match list.iter().position(|old| old["id"] == item["id"]) {
        Some(i) => list[i] = item,
        None if list.len() >= max => return Err(format!("Hasta {max} {name}.")),
        None => list.push(item),
    }
    Ok(())
}

impl Comandos {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let engine = Rc::new(RefCell::new(Commands::new(config.section(SECTION, &default_settings()))));
        let shared = engine.clone();
        let form = SectionForm::new(config.clone(), SECTION, &default_settings(), move |values| shared.borrow_mut().settings = values.clone());
        Comandos { engine, config, form, net, log: Signal::new(Vec::new()) }
    }

    pub fn tick(&self) {
        self.engine.borrow_mut().tick(now_secs());
    }

    pub fn feed_chat(&self, app: &App, message: &ChatMessage) {
        Sources::of(app, &self.config).run(|lookup| self.engine.borrow_mut().handle_chat(message, now_secs(), lookup));
    }

    /// Después de cada lote: manda las respuestas, guarda los contadores y anota la actividad.
    pub fn sync(&self) {
        let mut engine = self.engine.borrow_mut();
        let (says, counts, logs) = (engine.take_says(), engine.take_counts(), engine.take_logs());
        drop(engine);
        for say in says {
            let _ = self.net.send(NetCommand::KickAccount(AccountOrder::Say(say)));
        }
        if let Some(counts) = counts {
            let _ = self.form.set("counts", counts);
        }
        let time = local_time(now_secs(), "%H:%M:%S");
        push_lines(&self.log, logs.into_iter().map(|l| format!("[{time}] {l}")), MAX_LOG);
    }

    pub fn state(&self, writer: bool) -> (&'static str, &'static str) {
        let engine = self.engine.borrow();
        if !engine.enabled() {
            ("apagado", "Apagado")
        } else if !writer {
            ("aviso", "Falta la cuenta")
        } else if engine.commands().is_empty() && engine.timers().is_empty() {
            ("apagado", "Sin comandos")
        } else {
            ("bien", "Prendido")
        }
    }

    pub fn view(&self, app: &App) -> Value {
        let engine = self.engine.borrow();
        json!({
            "ajustes": self.form.values(),
            "comandos": engine.commands(),
            "automaticos": engine.timers(),
            "variables": VARIABLES,
            "cuenta": app.writer(),
            "registro": self.log.get(),
        })
    }

    pub fn act(&self, app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "ajuste" => self.form.set_from(args).map(|()| Value::Null),
            "guardar" => self.save(args),
            "borrar" => self.remove("commands", self.engine.borrow().commands(), args),
            "alternar" => self.toggle("commands", self.engine.borrow().commands(), args),
            "alternar_automatico" => self.toggle("timers", self.engine.borrow().timers(), args),
            "probar" => self.preview(app, args),
            "guardar_automatico" => self.save_timer(args),
            "borrar_automatico" => self.remove("timers", self.engine.borrow().timers(), args),
            "limpiar" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn command(&self, args: &Value, id: &str) -> Result<Value, String> {
        let who = args["who"].as_str().unwrap_or("all");
        let draft = Draft {
            name: text(args, "name"),
            aliases: text(args, "aliases"),
            reply: text(args, "reply"),
            who,
            cooldown: args["cooldown"].as_i64().unwrap_or(0),
            user_cooldown: args["user_cooldown"].as_i64().unwrap_or(0),
            enabled: args["enabled"].as_bool().unwrap_or(true),
        };
        make_command(id, &draft)
    }

    fn save(&self, args: &Value) -> Result<Value, String> {
        let id = args["id"].as_str().map_or_else(|| new_id("c"), str::to_string);
        let command = self.command(args, &id)?;
        let mut list = self.engine.borrow().commands();
        // Que dos comandos no respondan a la misma palabra
        let mine = triggers(&command);
        if let Some(other) = list.iter().find(|c| c["id"] != id.as_str() && triggers(c).iter().any(|t| mine.contains(t))) {
            return Err(format!("{} ya responde a esa palabra.", other["name"].as_str().unwrap_or("Otro comando")));
        }
        let listing = clean_name(text(&self.engine.borrow().settings, "list_command"));
        if !listing.is_empty() && mine.contains(&listing) {
            return Err(format!("{listing} ya muestra la lista de comandos."));
        }
        put(&mut list, command, MAX_COMMANDS, "comandos")?;
        self.form.set("commands", json!(list))?;
        Ok(json!(id))
    }

    fn save_timer(&self, args: &Value) -> Result<Value, String> {
        let id = args["id"].as_str().map_or_else(|| new_id("t"), str::to_string);
        let every = args["every"].as_i64().ok_or("Decí cada cuántos minutos sale.")?;
        let timer = make_timer(&id, text(args, "text"), every, args["enabled"].as_bool().unwrap_or(true))?;
        let mut list = self.engine.borrow().timers();
        put(&mut list, timer, MAX_TIMERS, "mensajes")?;
        self.form.set("timers", json!(list))?;
        Ok(json!(id))
    }

    fn toggle(&self, key: &str, mut list: Vec<Value>, args: &Value) -> Result<Value, String> {
        let item = list.iter_mut().find(|item| item["id"] == args["id"]).ok_or("Ese ya no está en la lista.")?;
        item["enabled"] = json!(!item["enabled"].as_bool().unwrap_or(true));
        self.form.set(key, json!(list)).map(|()| Value::Null)
    }

    fn remove(&self, key: &str, mut list: Vec<Value>, args: &Value) -> Result<Value, String> {
        list.retain(|item| item["id"] != args["id"]);
        self.form.set(key, json!(list)).map(|()| Value::Null)
    }

    /// Cómo quedaría la respuesta, con el contador de verdad si el comando ya existe.
    fn preview(&self, app: &App, args: &Value) -> Result<Value, String> {
        let command = self.command(args, text(args, "id"))?;
        Ok(json!(Sources::of(app, &self.config).run(|lookup| self.engine.borrow().preview(&command, now_secs(), lookup))))
    }
}

/// Lo que las respuestas toman de otras herramientas: el canal, la canción y los puntos.
struct Sources {
    config: Arc<Config>,
    song: Option<String>,
    points: Puntos,
}

impl Sources {
    fn of(app: &App, config: &Arc<Config>) -> Self {
        let song = app.sonando.engine.borrow().track.as_ref().map(|t| if t.artist.is_empty() { t.title.clone() } else { format!("{} - {}", t.title, t.artist) });
        Sources { config: config.clone(), song, points: app.puntos.clone() }
    }

    fn run<R>(&self, f: impl FnOnce(&Lookup) -> R) -> R {
        let points = |platform: &str, user: &str| -> Option<String> {
            let engine = self.points.points.borrow();
            engine.enabled().then(|| format!("{} {}", engine.balance(platform, user), engine.unit()))
        };
        f(&Lookup { channel: self.config.kick_username(), song: self.song.clone(), points: Some(&points) })
    }
}

//! Extensible: el contador, cuánto suma cada evento y cómo se ve en OBS.

use crate::app::App;
use crate::form::SectionForm;
use crate::orders::{Net, NetCommand};
use crate::signal::{mark, push_lines, Signal};
use hub::config::Config;
use hub::subathon::{default_settings, Subathon};
use hub::summary::now_secs;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

const MAX_LOG: usize = 200;

#[derive(Clone)]
pub struct Extensible {
    pub engine: Rc<RefCell<Subathon>>,
    form: SectionForm,
    net: Net,
    log: Signal<Vec<String>>,
}

impl Extensible {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let defaults = default_settings();
        let settings = config.section("subathon", &defaults);
        let path = config.store.dir().join("subathon.json");
        let engine = Rc::new(RefCell::new(Subathon::new(settings, Some(path))));
        let shared = engine.clone();
        let form = SectionForm::new(config, "subathon", &defaults, move |values| {
            let mut engine = shared.borrow_mut();
            engine.settings = values.clone();
            engine.mark_changed();
        });
        Extensible { engine, form, net, log: Signal::new(Vec::new()) }
    }

    /// Después de cada lote de eventos y cada segundo: registro y aviso al overlay.
    pub fn sync(&self) {
        let now = now_secs();
        let mut engine = self.engine.borrow_mut();
        engine.tick(now);
        let running = engine.state == "running";
        let logs = engine.take_logs();
        let changed = engine.take_changed();
        if changed {
            let _ = self.net.send(NetCommand::OverlayState("subathon_state", engine.overlay_state(now)));
        }
        drop(engine);
        push_lines(&self.log, logs, MAX_LOG);
        if running || changed {
            mark();
        }
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        match self.engine.borrow().state.as_str() {
            "running" => ("bien", "Corriendo"),
            "paused" => ("aviso", "En pausa"),
            "ended" => ("apagado", "Terminado"),
            _ => ("apagado", "Sin empezar"),
        }
    }

    pub fn view(&self, _app: &App) -> Value {
        let engine = self.engine.borrow();
        let now = now_secs();
        json!({
            "ajustes": self.form.values(),
            "estado": engine.state,
            "activo": engine.active(),
            "restante": engine.remaining(now),
            "sumado": engine.added_total,
            "follows": engine.counted_follows.len(),
            "registro": self.log.get(),
        })
    }

    pub fn act(&self, _app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "ajuste" => {
                self.form.set_from(args)?;
                self.sync();
                Ok(Value::Null)
            }
            "empezar" => {
                self.run(|engine, now| engine.start(now));
                Ok(Value::Null)
            }
            "pausar" => {
                self.run(|engine, now| engine.toggle_pause(now));
                Ok(Value::Null)
            }
            "reiniciar" => {
                self.run(|engine, _| engine.reset());
                Ok(Value::Null)
            }
            "sumar" => self.manual_add(args, 1),
            "restar" => self.manual_add(args, -1),
            "agregar_canje" => self.add_reward(args),
            "quitar_canje" => self.remove_reward(args),
            "limpiar" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn run(&self, action: impl FnOnce(&mut Subathon, f64)) {
        action(&mut self.engine.borrow_mut(), now_secs());
        self.sync();
    }

    fn manual_add(&self, args: &Value, sign: i64) -> Result<Value, String> {
        if !self.engine.borrow().active() {
            return Err("Primero tocá «Empezar».".into());
        }
        let minutes = args["minutos"].as_i64().unwrap_or(5).clamp(1, 600);
        self.run(|engine, now| {
            engine.add(sign * minutes * 60, "", true, now);
        });
        Ok(Value::Null)
    }

    fn add_reward(&self, args: &Value) -> Result<Value, String> {
        let title = args["titulo"].as_str().unwrap_or("").trim().to_string();
        if title.is_empty() {
            return Err("Escribí el nombre del canje.".into());
        }
        let seconds = args["segundos"].as_i64().unwrap_or(60).clamp(1, 36_000);
        let mut list = self.form.values()["rewards"].as_array().cloned().unwrap_or_default();
        list.push(json!({ "title": title, "seconds": seconds }));
        self.form.set("rewards", json!(list))?;
        self.sync();
        Ok(Value::Null)
    }

    fn remove_reward(&self, args: &Value) -> Result<Value, String> {
        let index = args["indice"].as_u64().ok_or("Falta elegir el canje.")? as usize;
        let mut list = self.form.values()["rewards"].as_array().cloned().unwrap_or_default();
        if index >= list.len() {
            return Err("Ese canje ya no está en la lista.".into());
        }
        list.remove(index);
        self.form.set("rewards", json!(list))?;
        self.sync();
        Ok(Value::Null)
    }
}

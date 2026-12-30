//! Ahora suena: qué se reproduce en Windows y cuándo se muestra en OBS.

use crate::app::App;
use crate::form::SectionForm;
use crate::orders::{Net, NetCommand};
use crate::signal::{mark, push_lines, Signal};
use hub::config::Config;
use hub::nowplaying::{app_name, default_settings, pick_session, status_name, NowPlaying, Session};
use hub::summary::{local_time, now_secs};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const MAX_LOG: usize = 300;

#[derive(Clone)]
pub struct Sonando {
    pub engine: Rc<RefCell<NowPlaying>>,
    form: SectionForm,
    net: Net,
    log: Signal<Vec<String>>,
}

impl Sonando {
    /// `watching` lo lee el hilo que le pregunta a Windows qué suena.
    pub fn new(config: Arc<Config>, net: Net, watching: Arc<AtomicBool>) -> Self {
        let defaults = default_settings();
        let settings = config.section("nowplaying", &defaults);
        watching.store(settings["enabled"].as_bool().unwrap_or(true), Ordering::Relaxed);
        let engine = Rc::new(RefCell::new(NowPlaying::new(settings)));
        let (shared, flag) = (engine.clone(), watching);
        let form = SectionForm::new(config, "nowplaying", &defaults, move |values| {
            flag.store(values["enabled"].as_bool().unwrap_or(true), Ordering::Relaxed);
            shared.borrow_mut().set_settings(values.clone(), now_secs());
        });
        Sonando { engine, form, net, log: Signal::new(Vec::new()) }
    }

    pub fn set_sessions(&self, sessions: Vec<Session>) {
        self.engine.borrow_mut().set_sessions(sessions, now_secs());
        mark();
    }

    /// Después de cada lote de eventos: oculta a tiempo, registra y avisa al overlay.
    pub fn sync(&self) {
        let now = now_secs();
        let mut engine = self.engine.borrow_mut();
        engine.tick(now);
        let logs = engine.take_logs();
        let outgoing = engine.take_outgoing();
        drop(engine);
        let changed = outgoing.is_some();
        if let Some(state) = outgoing {
            let _ = self.net.send(NetCommand::OverlayState("nowplaying_state", state));
        }
        let time = local_time(now, "%H:%M:%S");
        push_lines(&self.log, logs.into_iter().map(|l| format!("[{time}] {l}")), MAX_LOG);
        if changed {
            mark();
        }
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        if self.engine.borrow().enabled() {
            ("bien", "Detectando")
        } else {
            ("apagado", "Apagado")
        }
    }

    pub fn view(&self, _app: &App) -> Value {
        let engine = self.engine.borrow();
        let chosen = pick_session(&engine.sessions, &engine.settings).map(|s| s.key.clone());
        let track = engine.track.as_ref().map(|t| {
            json!({
                "app": t.app,
                "titulo": t.title,
                "artista": t.artist,
                "portada": t.thumb,
            })
        });
        let sessions: Vec<Value> = engine
            .sessions
            .iter()
            .map(|s| {
                json!({
                    "clave": s.key,
                    "app": app_name(&s.app),
                    "titulo": s.title,
                    "artista": s.artist,
                    "estado": status_name(&s.status),
                    "elegida": chosen.as_deref() == Some(s.key.as_str()),
                })
            })
            .collect();
        json!({
            "ajustes": self.form.values(),
            "activo": engine.enabled(),
            "visible": engine.visible,
            "tema": track,
            "sesiones": sessions,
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
            "mostrar" => {
                let ok = self.engine.borrow_mut().show(now_secs());
                self.sync();
                if ok {
                    Ok(Value::Null)
                } else {
                    Err("No suena nada que se pueda mostrar.".into())
                }
            }
            "ocultar" => {
                self.engine.borrow_mut().hide(now_secs());
                self.sync();
                Ok(Value::Null)
            }
            "limpiar" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }
}

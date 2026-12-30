//! Votaciones y metas: encuestas, predicciones, metas y rankings.

use crate::app::App;
use crate::form::SectionForm;
use crate::orders::{Net, NetCommand};
use crate::signal::{mark, push_lines, Signal};
use hub::community::{default_settings, layout_of, Community, Vote, BOARDS, ELEMENTS, POSITIONS};
use hub::config::Config;
use serde_json::{json, Map, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

const MAX_LOG: usize = 300;
/// Cada cuántos segundos se guardan metas y rankings (cambian con cada mensaje). Al cerrar se guardan igual.
const SAVE_EVERY: u32 = 30;

#[derive(Clone)]
pub struct Comunidad {
    pub engine: Rc<RefCell<Community>>,
    config: Arc<Config>,
    form: SectionForm,
    net: Net,
    log: Signal<Vec<String>>,
    since_save: Rc<Cell<u32>>,
}

fn vote_json(vote: &Vote, with_winner: bool) -> Value {
    let mut data = json!({
        "estado": vote.state,
        "pregunta": vote.question,
        "opciones": vote.options,
        "votos": vote.votes,
        "quedan": vote.left,
        "total": vote.total,
        "total_votos": vote.total_votes(),
    });
    if with_winner {
        data["ganador"] = json!(vote.winner);
        data["aciertos"] = json!(vote.hits);
    }
    data
}

fn clean_options(args: &Value) -> Vec<String> {
    args["opciones"]
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default()
}

impl Comunidad {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let defaults = default_settings();
        let settings = config.section("community", &defaults);
        let engine = Rc::new(RefCell::new(Community::new(settings)));
        let shared = engine.clone();
        let form = SectionForm::new(config.clone(), "community", &defaults, move |values| shared.borrow_mut().apply_settings(values));
        Comunidad {
            engine,
            config,
            form,
            net,
            log: Signal::new(Vec::new()),
            since_save: Rc::new(Cell::new(0)),
        }
    }

    /// Una vez por segundo: descuenta el tiempo y guarda metas y rankings.
    pub fn tick(&self) {
        self.engine.borrow_mut().tick();
        self.since_save.set(self.since_save.get() + 1);
        if self.since_save.get() >= SAVE_EVERY {
            self.since_save.set(0);
            self.save_stats();
        }
    }

    pub fn save_stats(&self) {
        let mut engine = self.engine.borrow_mut();
        if engine.take_stats_dirty() {
            let (goals, stats) = (engine.settings["goals"].clone(), engine.settings["stats"].clone());
            drop(engine);
            let saved = self.config.store.set_many_in_section("community", vec![("goals", goals), ("stats", stats)]);
            if let Err(e) = saved {
                push_lines(&self.log, [format!("No se pudieron guardar las metas: {e}")], MAX_LOG);
            }
        }
    }

    /// Después de cada lote de eventos: registro y aviso al overlay.
    pub fn sync(&self) {
        let mut engine = self.engine.borrow_mut();
        let logs = engine.take_logs();
        let outgoing = engine.take_outgoing();
        if outgoing {
            let _ = self.net.send(NetCommand::OverlayState("community_state", engine.overlay_state()));
        }
        drop(engine);
        push_lines(&self.log, logs, MAX_LOG);
        if outgoing {
            mark();
        }
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        if self.engine.borrow().enabled() {
            ("bien", "Prendido")
        } else {
            ("apagado", "Apagado")
        }
    }

    pub fn view(&self, _app: &App) -> Value {
        let engine = self.engine.borrow();
        let mut rankings = Map::new();
        for (key, _, _) in BOARDS {
            let rows: Vec<Value> = engine.leaderboard(key, Some(10)).into_iter().map(|(name, value)| json!({ "nombre": name, "valor": value })).collect();
            rankings.insert(key.to_string(), Value::Array(rows));
        }
        let values = self.form.values();
        json!({
            "ajustes": values,
            "encuesta": engine.poll.as_ref().map(|p| vote_json(p, false)),
            "prediccion": engine.pred.as_ref().map(|p| vote_json(p, true)),
            "metas": engine.goals(),
            "rankings": rankings,
            "ubicacion": layout_of(&values),
            "registro": self.log.get(),
        })
    }

    pub fn act(&self, _app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "ajuste" => self.set_setting(args),
            "abrir_encuesta" => self.start_poll(args),
            "cerrar_encuesta" => {
                self.run(Community::close_poll);
                Ok(Value::Null)
            }
            "cancelar_encuesta" => {
                self.run(Community::cancel_poll);
                Ok(Value::Null)
            }
            "abrir_prediccion" => self.start_prediction(args),
            "cerrar_votos" => {
                self.run(Community::lock_prediction);
                Ok(Value::Null)
            }
            "resolver_prediccion" => self.resolve(args),
            "cancelar_prediccion" => {
                self.run(Community::cancel_prediction);
                Ok(Value::Null)
            }
            "agregar_meta" => self.add_goal(args),
            "sumar_meta" => self.add_to_goal(args),
            "reiniciar_meta" => self.reset_goal(args),
            "borrar_meta" => self.remove_goal(args),
            "alternar_ranking" => self.toggle_board(args),
            "reiniciar_ranking" => self.reset_board(args),
            "ubicacion" => self.set_layout(args),
            "restaurar_ubicacion" => {
                self.form.set("layout", json!({}))?;
                self.sync();
                Ok(Value::Null)
            }
            "ejemplo" => self.demo(),
            "limpiar" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn run(&self, action: impl FnOnce(&mut Community)) {
        action(&mut self.engine.borrow_mut());
        self.sync();
    }

    fn set_setting(&self, args: &Value) -> Result<Value, String> {
        if args["grupo"].as_str() == Some("leaderboard") && args["clave"].as_str() == Some("ignore") {
            let names: Vec<String> = args["valor"]
                .as_array()
                .map(|list| list.iter().filter_map(Value::as_str).map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()).collect())
                .unwrap_or_default();
            self.form.set_in("leaderboard", "ignore", json!(names))?;
        } else {
            self.form.set_from(args)?;
        }
        self.sync();
        Ok(Value::Null)
    }

    fn start_poll(&self, args: &Value) -> Result<Value, String> {
        let question = args["pregunta"].as_str().unwrap_or("");
        let options = clean_options(args);
        if question.trim().is_empty() || options.len() < 2 {
            return Err("Escribí la pregunta y al menos dos opciones.".into());
        }
        if !self.engine.borrow_mut().start_poll(question, options, None) {
            return Err("Ya hay una encuesta abierta: cerrala o cancelala antes.".into());
        }
        self.sync();
        Ok(Value::Null)
    }

    fn start_prediction(&self, args: &Value) -> Result<Value, String> {
        let question = args["pregunta"].as_str().unwrap_or("");
        let options = clean_options(args);
        if question.trim().is_empty() || options.len() < 2 {
            return Err("Escribí la pregunta y al menos dos resultados.".into());
        }
        if !self.engine.borrow_mut().start_prediction(question, options, None) {
            return Err("Ya hay una predicción en curso: resolvela o cancelala.".into());
        }
        self.sync();
        Ok(Value::Null)
    }

    fn resolve(&self, args: &Value) -> Result<Value, String> {
        let index = args["ganador"].as_u64().ok_or("Elegí qué opción ganó.")? as usize;
        let hits = self.engine.borrow_mut().resolve_prediction(index).ok_or("No hay una predicción para resolver.")?;
        self.sync();
        Ok(json!(hits))
    }

    fn add_goal(&self, args: &Value) -> Result<Value, String> {
        let label = args["nombre"].as_str().unwrap_or("");
        let kind = args["tipo"].as_str().unwrap_or("follow");
        let target = args["objetivo"].as_i64().unwrap_or(0).min(10_000_000);
        let goal = self.engine.borrow_mut().add_goal(label, kind, target).ok_or("Poné un nombre y un objetivo mayor a cero.")?;
        self.sync();
        Ok(goal)
    }

    fn add_to_goal(&self, args: &Value) -> Result<Value, String> {
        let id = args["id"].as_str().ok_or("Elegí una meta.")?;
        let amount = args["cantidad"].as_f64().ok_or("Falta cuánto sumar.")?;
        self.run(|e| e.add_to_goal(id, amount));
        Ok(Value::Null)
    }

    fn reset_goal(&self, args: &Value) -> Result<Value, String> {
        let id = args["id"].as_str().ok_or("Elegí una meta.")?;
        self.run(|e| e.reset_goal(id));
        Ok(Value::Null)
    }

    fn remove_goal(&self, args: &Value) -> Result<Value, String> {
        let id = args["id"].as_str().ok_or("Elegí una meta.")?;
        self.run(|e| e.remove_goal(id));
        Ok(Value::Null)
    }

    fn toggle_board(&self, args: &Value) -> Result<Value, String> {
        let key = args["clave"].as_str().ok_or("Falta el ranking.")?;
        let on = args["activo"].as_bool().ok_or("Falta si va activo o no.")?;
        let current: Vec<String> = self.form.values()["leaderboard"]["boards"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        // Mantiene el orden de la lista, no el de los clics
        let next: Vec<&str> = BOARDS.iter().map(|(k, _, _)| *k).filter(|k| if *k == key { on } else { current.iter().any(|c| c == k) }).collect();
        self.form.set_in("leaderboard", "boards", json!(next))?;
        self.sync();
        Ok(Value::Null)
    }

    fn reset_board(&self, args: &Value) -> Result<Value, String> {
        let session = args["sesion"].as_bool().unwrap_or(true);
        self.run(|e| e.reset_leaderboard(session));
        self.save_stats();
        Ok(Value::Null)
    }

    fn set_layout(&self, args: &Value) -> Result<Value, String> {
        let element = args["elemento"].as_str().ok_or("Falta el elemento.")?;
        if !ELEMENTS.iter().any(|(k, _)| *k == element) {
            return Err("Elemento desconocido.".into());
        }
        let field = args["campo"].as_str().ok_or("Falta el campo.")?;
        let mut layout = layout_of(&self.form.values());
        let value = match field {
            "pos" => {
                let pos = args["valor"].as_str().ok_or("Posición inválida.")?;
                if !POSITIONS.contains(&pos) {
                    return Err("Posición inválida.".into());
                }
                json!(pos)
            }
            "mx" => json!(args["valor"].as_i64().ok_or("Valor inválido.")?.clamp(0, 800)),
            "my" => json!(args["valor"].as_i64().ok_or("Valor inválido.")?.clamp(0, 500)),
            "scale" => json!(args["valor"].as_i64().ok_or("Valor inválido.")?.clamp(40, 250)),
            _ => return Err("Campo de ubicación desconocido.".into()),
        };
        layout[element][field] = value;
        self.form.set("layout", layout)?;
        self.sync();
        Ok(Value::Null)
    }

    fn demo(&self) -> Result<Value, String> {
        let mut started = Vec::new();
        {
            let mut engine = self.engine.borrow_mut();
            if engine.poll.is_none() {
                engine.start_poll("¿Qué jugamos después?", vec!["Terror".into(), "Carreras".into(), "Aventura".into()], Some(30));
                started.push("encuesta");
            }
            if engine.pred.is_none() {
                engine.start_prediction("¿Pasa el jefe a la primera?", vec!["Sí".into(), "No".into()], Some(30));
                started.push("predicción");
            }
            for (who, vote) in [("ana", "1"), ("beto", "2"), ("cami", "1"), ("dani", "1"), ("eli", "3")] {
                engine.handle_chat(&hub::ChatMessage::plain(hub::Platform::Kick, who.into(), "#ffffff".into(), vote.into(), vec![]));
            }
        }
        self.sync();
        let text = if started.is_empty() {
            "Ya hay una encuesta y una predicción en curso.".to_string()
        } else {
            format!("Se abrió una {} con votos de ejemplo.", started.join(" y una "))
        };
        Ok(json!(text))
    }
}

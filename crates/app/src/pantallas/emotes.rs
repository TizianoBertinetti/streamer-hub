//! Emotes: efectos en pantalla (combos y lluvia) y biblioteca de 7TV.

use crate::app::App;
use crate::form::SectionForm;
use crate::orders::{Net, NetCommand};
use crate::signal::{mark, push_lines, Signal};
use hub::config::Config;
use hub::emotes::{default_settings, kind_name, parse_7tv_link, EmoteLibrary, EmoteTracker, Source, SourceResult, CACHE_FILE};
use hub::summary::{local_time, now_secs};
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

const MAX_LOG: usize = 300;

#[derive(Clone)]
pub struct Emotes {
    pub library: Rc<RefCell<EmoteLibrary>>,
    pub tracker: Rc<RefCell<EmoteTracker>>,
    form: SectionForm,
    net: Net,
    log: Signal<Vec<String>>,
    notice: Signal<Option<(bool, String)>>,
}

impl Emotes {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let defaults = default_settings();
        let settings = config.section("emotes", &defaults);
        let legacy = config.backend_dir.parent().map(|dir| dir.join(CACHE_FILE));
        let library = Rc::new(RefCell::new(EmoteLibrary::new(Some(config.store.dir().join(CACHE_FILE)), legacy.as_deref())));
        let tracker = Rc::new(RefCell::new(EmoteTracker::new(settings)));
        let shared = tracker.clone();
        let form = SectionForm::new(config, "emotes", &defaults, move |values| shared.borrow_mut().settings = values.clone());
        let page = Emotes {
            library,
            tracker,
            form,
            net,
            log: Signal::new(Vec::new()),
            notice: Signal::new(None),
        };
        page.refresh();
        page
    }

    /// Vuelve a pedir todas las fuentes activas a 7TV.
    pub fn refresh(&self) {
        let (generation, jobs): (u64, Vec<Source>) = self.library.borrow_mut().begin(&self.form.values());
        let _ = self.net.send(NetCommand::LoadEmotes(generation, jobs));
        mark();
    }

    /// Respondió 7TV.
    pub fn loaded(&self, generation: u64, results: Vec<SourceResult>) {
        let values = self.form.values();
        let Some(sources) = self.library.borrow_mut().finish(generation, results, &values) else { return };
        if sources != values["sources"] {
            let _ = self.form.set("sources", sources);
        }
        let _ = self.net.send(NetCommand::OverlayEvent("emotes_updated", Value::Null));
        let library = self.library.borrow();
        let errors = library.status.values().filter(|s| s["error"].as_str().is_some_and(|e| !e.is_empty())).count();
        let total = library.emotes.len();
        drop(library);
        self.notice.set(Some(if errors > 0 {
            (false, format!("{total} emotes cargados; {errors} fuente(s) con error."))
        } else {
            (true, format!("{total} emotes cargados."))
        }));
    }

    /// Los emotes para el tragamonedas del casino: (nombre, url).
    pub fn pool(&self) -> Vec<(String, String)> {
        self.library.borrow().emotes.iter().filter_map(|(name, info)| Some((name.clone(), info["url"].as_str()?.to_string()))).collect()
    }

    /// La imagen de un emote de 7TV, si existe uno con ese nombre.
    pub fn url_of(&self, name: &str) -> Option<String> {
        self.library.borrow().emotes.get(name)?["url"].as_str().map(str::to_string)
    }

    pub fn feed_chat(&self, message: &ChatMessage) {
        let before = self.tracker.borrow().counts.len();
        self.tracker.borrow_mut().handle_chat(message, &self.library.borrow().emotes, now_secs());
        if self.tracker.borrow().counts.len() != before {
            mark();
        }
    }

    pub fn fast_tick(&self) {
        self.tracker.borrow_mut().tick(now_secs());
    }

    /// Después de cada lote de eventos: efectos al overlay y registro.
    pub fn sync(&self) {
        let mut tracker = self.tracker.borrow_mut();
        let events = tracker.take_events();
        let mut logs = tracker.take_logs();
        drop(tracker);
        logs.extend(self.library.borrow_mut().take_logs());
        for (event, data) in events {
            let _ = self.net.send(NetCommand::OverlayEvent(event, data));
        }
        let time = local_time(now_secs(), "%H:%M:%S");
        push_lines(&self.log, logs.into_iter().map(|l| format!("[{time}] {l}")), MAX_LOG);
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        if self.tracker.borrow().enabled() {
            ("bien", "Prendido")
        } else {
            ("apagado", "Apagado")
        }
    }

    pub fn view(&self, _app: &App) -> Value {
        let values = self.form.values();
        let library = self.library.borrow();
        let sources: Vec<Value> = values["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(index, source)| {
                let kind = source["kind"].as_str().unwrap_or("");
                let id = source["id"].as_str().unwrap_or("");
                let enabled = source["enabled"].as_bool().unwrap_or(true);
                let key = format!("{kind}:{id}");
                let status = library.status.get(&key);
                let error = status.and_then(|s| s["error"].as_str()).unwrap_or("");
                let count = status.and_then(|s| s["count"].as_u64());
                let name = source["label"].as_str().filter(|l| !l.is_empty()).unwrap_or(id);
                json!({
                    "indice": index,
                    "tipo": kind,
                    "tipo_nombre": kind_name(kind),
                    "id": id,
                    "nombre": name,
                    "activa": enabled,
                    "cantidad": count,
                    "error": error,
                })
            })
            .collect();
        let mut emotes: Vec<(&String, &str)> = library
            .emotes
            .iter()
            .filter_map(|(name, info)| Some((name, info["url"].as_str()?)))
            .collect();
        emotes.sort_by_key(|(name, _)| name.to_lowercase());
        let emotes_json: Vec<Value> = emotes.into_iter().map(|(name, url)| json!({ "nombre": name, "url": url })).collect();
        let busy = library.busy;
        drop(library);
        let notice = self.notice.get().map(|(ok, texto)| json!({ "bien": ok, "texto": texto }));
        json!({
            "ajustes": values,
            "top": self.tracker.borrow().top(10),
            "registro": self.log.get(),
            "cargando": busy,
            "aviso": notice,
            "fuentes": sources,
            "emotes": emotes_json,
        })
    }

    pub fn act(&self, _app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "ajuste" => {
                self.form.set_from(args)?;
                if args["clave"].as_str() == Some("include_global") {
                    self.refresh();
                }
                Ok(Value::Null)
            }
            "probar" => self.test(args["lluvia"].as_bool().unwrap_or(false)).map(|()| Value::Null),
            "reiniciar_estadisticas" => {
                self.tracker.borrow_mut().reset_stats();
                mark();
                Ok(Value::Null)
            }
            "limpiar" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            "agregar_fuente" => self.add_link(args["link"].as_str().unwrap_or("")).map(|()| Value::Null),
            "alternar_fuente" => self.toggle_source(args).map(|()| Value::Null),
            "subir_fuente" => self.raise_source(args).map(|()| Value::Null),
            "quitar_fuente" => self.remove_source(args).map(|()| Value::Null),
            "actualizar" => {
                self.refresh();
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn test(&self, rain: bool) -> Result<(), String> {
        let library = self.library.borrow();
        let mut tracker = self.tracker.borrow_mut();
        let sent = if rain {
            tracker.test_rain(&library.emotes)
        } else {
            tracker.test_combo(&library.emotes, now_secs())
        };
        drop(tracker);
        drop(library);
        self.sync();
        if sent {
            Ok(())
        } else {
            Err("No hay emotes cargados para probar.".to_string())
        }
    }

    fn add_link(&self, link: &str) -> Result<(), String> {
        let Some((kind, id)) = parse_7tv_link(link) else {
            return Err("No es un link de 7TV (de un set, un usuario o un emote).".to_string());
        };
        let mut sources = self.form.values()["sources"].as_array().cloned().unwrap_or_default();
        if sources.iter().any(|s| s["kind"] == kind && s["id"] == id.as_str()) {
            return Err("Ese link ya está cargado.".to_string());
        }
        sources.push(json!({ "kind": kind, "id": id, "label": "", "enabled": true }));
        self.form.set("sources", json!(sources))?;
        self.notice.set(Some((true, "Cargando desde 7TV…".to_string())));
        self.refresh();
        Ok(())
    }

    fn toggle_source(&self, args: &Value) -> Result<(), String> {
        let index = args["indice"].as_u64().ok_or("Falta elegir la fuente.")? as usize;
        let mut sources = self.form.values()["sources"].as_array().cloned().unwrap_or_default();
        let item = sources.get_mut(index).ok_or("Esa fuente ya no está.")?;
        let current = item["enabled"].as_bool().unwrap_or(true);
        item["enabled"] = json!(!current);
        self.form.set("sources", json!(sources))?;
        self.refresh();
        Ok(())
    }

    fn raise_source(&self, args: &Value) -> Result<(), String> {
        let index = args["indice"].as_u64().ok_or("Falta elegir la fuente.")? as usize;
        let mut sources = self.form.values()["sources"].as_array().cloned().unwrap_or_default();
        if index == 0 || index >= sources.len() {
            return Err("Esa fuente no se puede subir.".to_string());
        }
        sources.swap(index, index - 1);
        self.form.set("sources", json!(sources))?;
        self.refresh();
        Ok(())
    }

    fn remove_source(&self, args: &Value) -> Result<(), String> {
        let index = args["indice"].as_u64().ok_or("Falta elegir la fuente.")? as usize;
        let mut sources = self.form.values()["sources"].as_array().cloned().unwrap_or_default();
        if index >= sources.len() {
            return Err("Esa fuente ya no está.".to_string());
        }
        sources.remove(index);
        self.form.set("sources", json!(sources))?;
        self.refresh();
        Ok(())
    }
}

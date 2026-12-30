//! VideoShare: cola de videos y canciones pedidas por el chat.

use crate::app::App;
use crate::form::SectionForm;
use crate::orders::{Net, NetCommand};
use crate::signal::{mark, push_lines, Signal};
use hub::config::Config;
use hub::nowplaying::Track;
use hub::summary::{local_time, now_secs};
use hub::videoshare::{default_settings, default_songs, JobResult, Manager, Video as QueueVideo};
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

const MAX_LOG: usize = 300;
const KINDS: [&str; 3] = ["short", "music", "video"];

/// Estado de un canal: videos o canciones.
#[derive(Clone)]
struct Channel {
    engine: Rc<RefCell<Manager>>,
    form: SectionForm,
    log: Signal<Vec<String>>,
}

fn item_json(v: &QueueVideo) -> Value {
    json!({
        "queue_id": v.queue_id,
        "id": v.id,
        "titulo": v.title,
        "usuario": v.user,
        "plataforma": v.vtype,
        "tipo": v.kind,
        "duracion": v.duration,
        "limite": v.limit,
    })
}

impl Channel {
    fn new(config: &Arc<Config>, section: &'static str, channel: &'static str, defaults: &Value, mix: Option<Rc<RefCell<Manager>>>) -> Self {
        let engine = Rc::new(RefCell::new(Manager::new(config.section(section, defaults), channel)));
        let shared = engine.clone();
        let form = SectionForm::new(config.clone(), section, defaults, move |values| {
            shared.borrow_mut().settings = values.clone();
            if let Some(video) = &mix {
                video.borrow_mut().mix = Some(values.clone());
            }
        });
        Channel { engine, form, log: Signal::new(Vec::new()) }
    }

    fn act(&self, action: impl FnOnce(&mut Manager)) {
        action(&mut self.engine.borrow_mut());
        mark();
    }

    fn sync(&self, net: &Net) {
        let mut engine = self.engine.borrow_mut();
        let (jobs, events, logs) = (engine.take_jobs(), engine.take_events(), engine.take_logs());
        drop(engine);
        for job in jobs {
            let _ = net.send(NetCommand::VideoJob(job));
        }
        if !events.is_empty() {
            mark();
        }
        for (event, data) in events {
            let _ = net.send(NetCommand::OverlayEvent(event, data));
        }
        let time = local_time(now_secs(), "%H:%M:%S");
        push_lines(&self.log, logs.into_iter().map(|l| format!("[{time}] {l}")), MAX_LOG);
    }

    fn view(&self) -> Value {
        let engine = self.engine.borrow();
        let cola: Vec<Value> = engine.queue.iter().map(item_json).collect();
        json!({
            "ajustes": self.form.values(),
            "actual": engine.current.as_ref().map(item_json),
            "pausado": engine.paused,
            "cola": cola,
            "registro": self.log.get(),
        })
    }
}

#[derive(Clone)]
pub struct Video {
    video: Channel,
    songs: Channel,
    net: Net,
}

impl Video {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let video = Channel::new(&config, "videoshare", "video", &default_settings(), None);
        let songs = Channel::new(&config, "songs", "music", &default_songs(), Some(video.engine.clone()));
        video.engine.borrow_mut().mix = Some(songs.form.values());
        Video { video, songs, net }
    }

    /// Si acepta pedidos de videos por chat.
    pub fn accepting(&self) -> bool {
        self.video.form.values()["enabled"].as_bool().unwrap_or(true)
    }

    pub fn set_accepting(&self, enabled: bool) {
        let _ = self.video.form.set("enabled", json!(enabled));
    }

    pub fn skip(&self) {
        self.video.act(|m| m.play_next(now_secs()));
    }

    /// Pausa o reanuda. `None`: no hay nada reproduciéndose.
    pub fn toggle_pause(&self) -> Option<bool> {
        self.video.engine.borrow().current.as_ref()?;
        self.video.act(Manager::toggle_pause);
        Some(self.video.engine.borrow().paused)
    }

    pub fn feed_chat(&self, message: &ChatMessage) {
        let now = now_secs();
        self.video.engine.borrow_mut().handle_chat(message, now);
        self.songs.engine.borrow_mut().handle_chat(message, now);
    }

    pub fn job_done(&self, result: JobResult) {
        let channel = if result.channel() == "music" { &self.songs } else { &self.video };
        channel.engine.borrow_mut().apply(result, now_secs());
        mark();
    }

    /// El reproductor avisó que terminó un pedido.
    pub fn ended(&self, data: &Value) {
        let now = now_secs();
        self.video.engine.borrow_mut().on_ended(data, now);
        self.songs.engine.borrow_mut().on_ended(data, now);
        mark();
    }

    pub fn set_connected(&self, connected: bool) {
        self.video.engine.borrow_mut().connected = connected;
        self.songs.engine.borrow_mut().connected = connected;
    }

    pub fn fast_tick(&self) {
        let now = now_secs();
        self.video.engine.borrow_mut().tick(now);
        self.songs.engine.borrow_mut().tick(now);
    }

    pub fn sync(&self) {
        self.video.sync(&self.net);
        self.songs.sync(&self.net);
    }

    /// Lo pedido por el chat que está sonando, para Ahora suena.
    pub fn track(&self) -> Option<Track> {
        let video = self.video.engine.borrow().track("videoshare");
        video.or_else(|| self.songs.engine.borrow().track("songs"))
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        if self.video.engine.borrow().enabled() {
            ("bien", "Prendido")
        } else {
            ("apagado", "Apagado")
        }
    }

    pub fn view(&self, _app: &App) -> Value {
        json!({
            "ajustes": self.video.form.values(),
            "video": self.video.view(),
            "canciones": self.songs.view(),
        })
    }

    pub fn act(&self, _app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "ajuste" => self.video.form.set_from(args).map(|()| Value::Null),
            "ajuste_canciones" => self.songs.form.set_from(args).map(|()| Value::Null),
            "limite" => self.set_limit(args).map(|()| Value::Null),
            "volumen" => self.set_volume(args).map(|()| Value::Null),
            "siguiente" => {
                let ch = self.channel(args);
                ch.act(|e| e.play_next(now_secs()));
                ch.sync(&self.net);
                Ok(Value::Null)
            }
            "pausar" => {
                let ch = self.channel(args);
                ch.act(Manager::toggle_pause);
                ch.sync(&self.net);
                Ok(Value::Null)
            }
            "detener" => {
                let ch = self.channel(args);
                ch.act(Manager::stop);
                ch.sync(&self.net);
                Ok(Value::Null)
            }
            "subir" => self.shift(args, -1).map(|()| Value::Null),
            "primero" => {
                let id = args["id"].as_u64().ok_or("Falta elegir el pedido.")?;
                self.channel(args).act(|e| e.move_first(id));
                Ok(Value::Null)
            }
            "bajar" => self.shift(args, 1).map(|()| Value::Null),
            "quitar" => {
                let id = args["id"].as_u64().ok_or("Falta elegir el pedido.")?;
                self.channel(args).act(|e| e.remove(id));
                Ok(Value::Null)
            }
            "vaciar" => {
                self.channel(args).act(Manager::clear);
                Ok(Value::Null)
            }
            "agregar" => self.add_manual(args).map(|()| Value::Null),
            "limpiar" => {
                self.channel(args).log.set(Vec::new());
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn channel(&self, args: &Value) -> &Channel {
        if args["canal"].as_str() == Some("canciones") {
            &self.songs
        } else {
            &self.video
        }
    }

    fn set_volume(&self, args: &Value) -> Result<(), String> {
        let ch = self.channel(args);
        let value = args["valor"].as_i64().ok_or("Falta el volumen.")?.clamp(0, 100);
        ch.form.set("volume", json!(value))?;
        ch.engine.borrow_mut().set_volume(value);
        ch.sync(&self.net);
        Ok(())
    }

    fn shift(&self, args: &Value, delta: i64) -> Result<(), String> {
        let id = args["id"].as_u64().ok_or("Falta elegir el pedido.")?;
        self.channel(args).act(|e| e.shift(id, delta));
        Ok(())
    }

    fn add_manual(&self, args: &Value) -> Result<(), String> {
        let is_songs = args["canal"].as_str() == Some("canciones");
        let text = args["texto"].as_str().unwrap_or("").trim();
        if text.is_empty() {
            return Err(if is_songs { "Escribí una canción o pegá un link." } else { "Pegá un link de YouTube o TikTok." }.to_string());
        }
        let ch = self.channel(args);
        let ok = if is_songs {
            ch.engine.borrow_mut().add_request(text, "streamer", true)
        } else {
            ch.engine.borrow_mut().add_url(text, "streamer", true)
        };
        ch.sync(&self.net);
        if ok {
            Ok(())
        } else {
            Err("No se reconoció ese link. Sirven los de videos y Shorts de YouTube, y los de videos de TikTok.".to_string())
        }
    }

    fn set_limit(&self, args: &Value) -> Result<(), String> {
        let kind = args["tipo"].as_str().filter(|k| KINDS.contains(k)).ok_or("Tipo de video desconocido.")?;
        if let Some(allowed) = args["permitido"].as_bool() {
            self.video.form.set_in("allowed_kinds", kind, json!(allowed))?;
        }
        if args.get("modo").is_some() || args.get("segundos").is_some() {
            let mut next = self.video.form.values()["limits"][kind].clone();
            if !next.is_object() {
                next = json!({ "mode": "full", "seconds": 60 });
            }
            if let Some(mode) = args["modo"].as_str() {
                if mode == "full" || mode == "limit" {
                    next["mode"] = json!(mode);
                }
            }
            if let Some(seconds) = args["segundos"].as_i64() {
                next["seconds"] = json!(seconds.clamp(5, 3600));
            }
            self.video.form.set_in("limits", kind, next)?;
        }
        Ok(())
    }
}

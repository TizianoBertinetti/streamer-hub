//! Clipper: canales en vivo, VODs, biblioteca de clips, editor y ajustes.

use super::clipper_editor::{self, Editor};
use super::clipper_herramientas::{self, Extra};
use crate::app::App;
use crate::form::SectionForm;
use crate::mailbox::Mailbox;
use crate::orders::{Net, NetCommand};
use crate::signal::{mark, Signal};
use hub::clip_sources::{clean_slug, has_ffmpeg, LAYOUTS, QUALITIES};
use hub::clip_subs::{COLORS, FONTS, LANGUAGES, MODELS, NOTE_PLACES, STYLES, WORDS_PER_LINE};
use hub::clip_vod::MODES;
use hub::clipper::{default_settings, thresholds, ChatDetector, ClipEvent, Clipper as Engine, Order, SourceState, OWN, REASONS, SENSITIVITIES, review_of};
use hub::config::Config;
use hub::obs::{ObsCommand, ObsEvent};
use hub::summary::{local_time, now_secs};
use hub::youtube_upload::PRIVACY;
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

const MAX_LOG: usize = 200;

#[derive(Clone)]
pub struct Clipper {
    pub engine: Rc<RefCell<Engine>>,
    pub(super) form: SectionForm,
    pub(super) config: Arc<Config>,
    pub(super) net: Net,
    pub(super) extra: Extra,
    pub(super) editor: Editor,
    pub(super) log: Signal<Vec<String>>,
    allowed: Rc<RefCell<BTreeSet<String>>>,
    obs_connected: Signal<bool>,
    pub(super) current: Signal<Option<String>>,
    pub(super) export_status: Signal<Option<(bool, String)>>,
    pub(super) export_progress: Signal<Option<f64>>,
    folder_pick: Mailbox<PathBuf>,
    pub(super) ffmpeg: Signal<bool>,
    /// Lo último que se le pidió a OBS: escuchar los micrófonos o no.
    listening: Rc<Cell<bool>>,
}

pub(super) fn open_path(path: &Path) {
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

pub(super) fn clip_title(clip: &Value) -> String {
    hub::clipper::name_of(clip).to_string()
}

/// Lo aprendido, para mostrarlo: de cada canal, cuántos clips de cada motivo se guardaron.
fn taste_view(engine: &Engine) -> Vec<Value> {
    let name = |source: &str| {
        let seen = engine.library.clips.iter().find(|c| c["source"] == source).and_then(|c| c["source_name"].as_str());
        seen.unwrap_or_else(|| source.trim_start_matches("kick:")).to_string()
    };
    engine
        .library
        .taste
        .as_object()
        .into_iter()
        .flatten()
        .map(|(source, reasons)| {
            let list: Vec<Value> = REASONS
                .iter()
                .filter_map(|(key, title)| {
                    let (yes, no) = (reasons[*key][0].as_f64().unwrap_or(0.0), reasons[*key][1].as_f64().unwrap_or(0.0));
                    (yes + no > 0.0).then(|| json!({ "motivo": title, "guardados": yes, "total": yes + no, "peso": hub::clip_learn::bias(&engine.library.taste, source, key) }))
                })
                .collect();
            json!({ "canal": name(source), "motivos": list })
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<Value> {
    list.iter().map(|(k, n)| json!([k, n])).collect()
}

impl Clipper {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let defaults = default_settings();
        let engine = Rc::new(RefCell::new(Engine::new(config.section("clipper", &defaults))));
        let shared = engine.clone();
        let form = SectionForm::new(config.clone(), "clipper", &defaults, move |values| {
            let mut engine = shared.borrow_mut();
            engine.settings = values.clone();
            engine.apply_settings();
        });
        engine.borrow_mut().restore(now_secs());
        Clipper {
            engine,
            form,
            config,
            net,
            extra: Extra::new(),
            editor: Editor::new(),
            log: Signal::new(Vec::new()),
            allowed: Rc::new(RefCell::new(BTreeSet::new())),
            obs_connected: Signal::new(false),
            current: Signal::new(None),
            export_status: Signal::new(None),
            export_progress: Signal::new(None),
            folder_pick: Mailbox::default(),
            ffmpeg: Signal::new(has_ffmpeg()),
            listening: Rc::new(Cell::new(false)),
        }
    }

    pub fn feed_chat(&self, message: &ChatMessage) {
        self.engine.borrow_mut().handle_own_chat(message, now_secs());
    }

    pub fn feed_alert(&self, alert: &hub::alerts::Alert) {
        self.engine.borrow_mut().handle_own_alert(alert, now_secs());
    }

    pub fn tick(&self) {
        let own = self.engine.borrow().sources.iter().any(|s| s.id == OWN);
        if own {
            let _ = self.net.send(NetCommand::Obs(ObsCommand::ReplayStatus));
        }
        // Los gritos propios salen del micrófono de OBS
        let settings = self.form.values();
        let listen = own && settings["voice"] != false && settings["auto"] != false;
        if self.listening.replace(listen) != listen {
            let _ = self.net.send(NetCommand::Obs(ObsCommand::Listen(listen)));
        }
        self.engine.borrow_mut().tick(now_secs());
    }

    pub fn fast_tick(&self) {
        clipper_editor::tick(self);
    }

    pub fn on_obs(&self, event: &ObsEvent) {
        match event {
            ObsEvent::Connection(ok, _) => {
                self.obs_connected.set(*ok);
                self.engine.borrow_mut().on_replay(*ok, None, now_secs());
            }
            ObsEvent::Replay(active) => self.engine.borrow_mut().on_replay(self.obs_connected.get(), *active, now_secs()),
            ObsEvent::Levels(points) => self.engine.borrow_mut().on_event(ClipEvent::Loudness { source: OWN.to_string(), points: points.clone() }, now_secs()),
            ObsEvent::ReplayClip(moment, result) => self.engine.borrow_mut().on_event(ClipEvent::CutDone { moment: moment.clone(), result: result.clone() }, now_secs()),
            _ => {}
        }
    }

    pub fn on_event(&self, event: ClipEvent) {
        clipper_herramientas::on_event(self, &event);
        clipper_editor::on_event(self, &event);
        match &event {
            ClipEvent::Progress { clip, fraction, text } => {
                let name = self.engine.borrow().library.get(clip).map_or_else(|| clip.clone(), clip_title);
                self.export_progress.set(Some(*fraction));
                self.export_status.set(Some((true, format!("{name}: {text}"))));
            }
            ClipEvent::Exported { clip, dest, layout } => {
                self.engine.borrow_mut().library.add_export(clip, dest, layout, now_secs());
                mark();
            }
            ClipEvent::ExportFailed { clip, why } => {
                let name = self.engine.borrow().library.get(clip).map_or_else(|| clip.clone(), clip_title);
                self.add_log(&format!("{name}: {why}"));
                self.export_progress.set(None);
                self.export_status.set(Some((false, why.clone())));
            }
            ClipEvent::LongDone(result) => {
                self.export_progress.set(None);
                self.export_status.set(Some(match result {
                    Ok(video) => (true, format!("Listo: «{}», de {} minutos.", video.name, (video.seconds / 60.0).ceil())),
                    Err(why) => (false, why.clone()),
                }));
            }
            // Una subida a mano termina acá; si hay cola, el próximo avance vuelve a mostrar la barra
            ClipEvent::Uploaded { .. } => {
                self.export_progress.set(None);
                self.export_status.set(Some((true, "Subido a YouTube.".to_string())));
            }
            ClipEvent::ExportsIdle { done, errors } => {
                self.export_progress.set(None);
                if *errors == 0 {
                    self.export_status.set(Some((true, if *done == 1 { "Listo: exportaste 1 clip.".into() } else { format!("Listo: exportaste {done} clips.") })));
                } else {
                    self.export_status.set(Some((false, format!("Listo: {} de {done}.", done - errors))));
                }
            }
            _ => {}
        }
        self.engine.borrow_mut().on_event(event, now_secs());
    }

    pub(super) fn add_log(&self, line: &str) {
        let time = local_time(now_secs(), "%H:%M:%S");
        let clean = line.trim_start_matches(['○', '×', '△', ' ']);
        self.log.update(|list| {
            list.insert(0, format!("{time}  {clean}"));
            list.truncate(MAX_LOG);
        });
    }

    pub fn sync(&self) {
        let (orders, logs, changed) = {
            let mut engine = self.engine.borrow_mut();
            (engine.take_orders(), engine.take_logs(), engine.take_changed())
        };
        for order in orders {
            let _ = self.net.send(NetCommand::Clipper(order));
        }
        logs.iter().for_each(|line| self.add_log(line));
        if changed {
            mark();
        }
        clipper_herramientas::sync(self);
        if let Some(folder) = self.folder_pick.take() {
            let _ = self.form.set("folder", json!(folder.display().to_string()));
            self.engine.borrow_mut().library.set_folder(folder);
            self.current.set(None);
            mark();
        }
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        let engine = self.engine.borrow();
        if engine.sources.is_empty() {
            ("apagado", "Sin canales")
        } else if engine.sources.iter().any(|s| s.live) {
            ("bien", "En vivo")
        } else {
            ("apagado", "Nadie en vivo")
        }
    }

    pub fn folder(&self) -> PathBuf {
        self.engine.borrow().library.folder.clone()
    }

    pub fn view(&self, _app: &App) -> Value {
        let engine = self.engine.borrow();
        let sources: Vec<Value> = engine.sources.iter().map(|s| self.source_view(&engine, s)).collect();
        let folder = engine.library.folder.clone();
        let tastes = taste_view(&engine);
        let clips: Vec<Value> = engine.library.clips.iter().map(|c| self.clip_view(&engine, c)).collect();
        drop(engine);

        let colors: Vec<Value> = COLORS.iter().map(|(k, n, _, r, g, b)| json!({ "clave": k, "nombre": n, "rgb": [r, g, b] })).collect();
        let export_status = self.export_status.get().map(|(bien, texto)| json!({ "bien": bien, "texto": texto }));

        json!({
            "ajustes": self.form.values(),
            "ffmpeg": self.ffmpeg.get(),
            "preparar": clipper_herramientas::view_prepare(self),
            "carpeta": folder.display().to_string(),
            "fuentes": sources,
            "registro": self.log.get(),
            "clips": clips,
            "gustos": tastes,
            "largo": clipper_herramientas::view_long(self),
            "guion": clipper_herramientas::view_story(self),
            "exportacion": {
                "progreso": self.export_progress.get(),
                "estado": export_status,
            },
            "vods": clipper_herramientas::view_vods(self),
            "youtube": clipper_herramientas::view_youtube(self),
            "editor": clipper_editor::view(self),
            "opciones": {
                "calidades": pairs(&QUALITIES),
                "formatos": pairs(&LAYOUTS),
                "sensibilidades": pairs(&SENSITIVITIES),
                "motivos": pairs(&REASONS),
                "modos_vod": pairs(&MODES),
                "estilos": pairs(&STYLES),
                "colores": colors,
                "letras": pairs(&FONTS),
                "idiomas": pairs(&LANGUAGES),
                "modelos": pairs(&MODELS),
                "palabras_linea": pairs(&WORDS_PER_LINE),
                "lugares_nota": pairs(&NOTE_PLACES),
                "sonidos": pairs(&hub::clip_sounds::SOUNDS),
                "privacidad": pairs(&PRIVACY),
            },
        })
    }

    fn source_view(&self, engine: &Engine, source: &SourceState) -> Value {
        let pending = engine.pending.iter().chain(engine.cutting.iter()).filter(|m| m.source == source.id).count();
        let baseline = engine.detectors.get(&source.id).map_or(ChatDetector::MIN_BASE, ChatDetector::normal);
        let (active, wanted) = engine.detectors.get(&source.id).map_or((0, 0), |d| (d.active(), d.people_wanted()));
        let (history, level) = engine
            .detectors
            .get(&source.id)
            .map_or((Vec::new(), 0.0), |d| (d.history.iter().copied().collect(), baseline / ChatDetector::WINDOW as f64 * thresholds(&d.sensitivity).0));
        let saved = source.span.filter(|_| source.id != OWN).map(|(from, until)| (until - from).max(0.0));
        json!({
            "id": source.id,
            "nombre": source.name,
            "en_vivo": source.live,
            "propio": source.id == OWN,
            "estado": source.status,
            "texto": source.text,
            "chat_ok": source.chat_ok,
            "espectadores": source.viewers,
            "retraso": source.delay,
            "guardado": saved,
            "pendientes": pending,
            "ritmo_normal": baseline,
            "escribiendo": active,
            "hacen_falta": wanted,
            "historial": history,
            "umbral": level,
        })
    }

    fn clip_view(&self, engine: &Engine, clip: &Value) -> Value {
        let file = engine.library.file(clip);
        let thumb = clip["thumb"].as_str().filter(|t| !t.is_empty()).map(|name| engine.library.folder.join(name).display().to_string());
        json!({
            "id": clip["id"],
            "titulo": clip["title"].as_str().unwrap_or(""),
            "nombre": clip_title(clip),
            "fuente": clip["source"].as_str().unwrap_or(""),
            "fuente_nombre": clip["source_name"].as_str().unwrap_or(""),
            "t": clip["t"].as_f64().unwrap_or(0.0),
            "duracion": clip["duration"].as_f64().unwrap_or(0.0),
            "motivos": clip["reasons"],
            "etiqueta": clip["label"].as_str().unwrap_or(""),
            "propuesto": clip["talk"]["title"].as_str().unwrap_or(""),
            "frase": clip["talk"]["quote"].as_str().unwrap_or(""),
            "puntaje": engine.score_of(clip),
            "revision": review_of(clip),
            "favorito": clip["favorite"] == true,
            "archivo": file.display().to_string(),
            "miniatura": thumb,
            "chat": clip["chat"],
            "edit": clip["edit"],
            "exportaciones": clip["exports"],
        })
    }

    pub fn act(&self, _app: &App, name: &str, args: &Value) -> Result<Value, String> {
        if let Some(result) = clipper_herramientas::act(self, name, args) {
            return result;
        }
        if let Some(result) = clipper_editor::act(self, name, args) {
            return result;
        }
        match name {
            "ajuste" => self.set_setting(args),
            "vigilar" => self.watch(args),
            "dejar_de_vigilar" => {
                let id = args["fuente"].as_str().ok_or("Falta el canal.")?;
                self.unwatch(id)?;
                Ok(Value::Null)
            }
            "clip_ahora" => self.clip_now(args),
            "limpiar_registro" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            "abrir_clip" => {
                let id = args["id"].as_str().ok_or("Falta el clip.")?;
                self.open_clip(id)
            }
            "cerrar_editor" => {
                self.engine.borrow_mut().library.save_pending();
                self.current.set(None);
                Ok(Value::Null)
            }
            "guardar_clip" => self.save_clip(args),
            "alternar_favorito" => {
                let id = args["id"].as_str().ok_or("Falta el clip.")?;
                let fav = self.engine.borrow().library.get(id).is_some_and(|c| c["favorite"] == true);
                self.engine.borrow_mut().library.update(id, "favorite", json!(!fav));
                mark();
                Ok(json!(!fav))
            }
            "revisar" => {
                let id = args["id"].as_str().ok_or("Falta el clip.")?;
                self.engine.borrow_mut().review(id, args["estado"].as_str().unwrap_or(""))?;
                mark();
                Ok(Value::Null)
            }
            "vaciar_descartados" => {
                let mut engine = self.engine.borrow_mut();
                let gone: Vec<String> = engine.library.clips.iter().filter(|c| review_of(c) == "discarded").filter_map(|c| c["id"].as_str().map(str::to_string)).collect();
                gone.iter().for_each(|id| engine.library.remove(id));
                drop(engine);
                if self.current.get().is_some_and(|id| gone.contains(&id)) {
                    self.current.set(None);
                }
                mark();
                Ok(json!(gone.len()))
            }
            "olvidar_gustos" => {
                let mut engine = self.engine.borrow_mut();
                engine.library.taste = json!({});
                engine.library.save()?;
                engine.refresh_taste();
                drop(engine);
                mark();
                Ok(Value::Null)
            }
            "ver_clip" => {
                let id = args["id"].as_str().ok_or("Falta el clip.")?;
                let file = self.engine.borrow().library.get(id).map(|c| self.engine.borrow().library.file(c)).ok_or("No se encontró ese clip.")?;
                open_path(&file);
                Ok(Value::Null)
            }
            "borrar_clip" => {
                let id = args["id"].as_str().ok_or("Falta el clip.")?;
                self.engine.borrow_mut().library.remove(id);
                if self.current.get().as_deref() == Some(id) {
                    self.current.set(None);
                }
                mark();
                Ok(Value::Null)
            }
            "exportar" => {
                let ids: Vec<String> = args["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
                if ids.is_empty() {
                    return Err("Elegí al menos un clip para exportar.".into());
                }
                let upload = args["subir"].as_bool().unwrap_or(false);
                self.export_with(ids, upload)?;
                Ok(Value::Null)
            }
            "video_largo" => {
                let ids: Vec<String> = args["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
                self.make_long(&ids, args["nombre"].as_str().unwrap_or(""), args["subtitulos"] == true).map(|count| json!(count))
            }
            "cancelar_exportacion" => {
                let _ = self.net.send(NetCommand::Clipper(Order::CancelExports));
                Ok(Value::Null)
            }
            "elegir_carpeta" => {
                let mail = self.folder_pick.clone();
                std::thread::spawn(move || {
                    if let Some(path) = rfd::FileDialog::new().set_title("Carpeta de los clips").pick_folder() {
                        mail.put(path);
                    }
                });
                Ok(Value::Null)
            }
            "abrir_carpeta" => {
                let folder = self.engine.borrow().library.folder.clone();
                open_path(&folder);
                Ok(Value::Null)
            }
            "abrir_exportados" => {
                let folder = self.engine.borrow().library.exports_dir();
                open_path(&folder);
                Ok(Value::Null)
            }
            "encender_replay" => {
                let _ = self.net.send(NetCommand::Obs(ObsCommand::StartReplay));
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn set_setting(&self, args: &Value) -> Result<Value, String> {
        self.form.set_from(args)?;
        if args["grupo"].as_str() == Some("own") && args["clave"].as_str() == Some("enabled") {
            let enabled = args["valor"].as_bool().unwrap_or(false);
            self.engine.borrow_mut().set_own(enabled);
        }
        if args["grupo"].as_str() == Some("editor") {
            clipper_editor::schedule_preview(self);
        }
        Ok(Value::Null)
    }

    /// Avisa una vez por canal antes de cortar clips de otro streamer.
    fn watch(&self, args: &Value) -> Result<Value, String> {
        let slug = clean_slug(args["canal"].as_str().unwrap_or(""));
        if slug.is_empty() {
            if args["canal"].as_str().and_then(hub::clip_web::parse_link).is_some() {
                return Err("En vivo se vigilan canales de Kick. Un video de YouTube o Twitch ya terminado se pega en la pestaña VODs.".into());
            }
            return Err("Escribí el nombre del canal o su link de Kick.".into());
        }
        let confirmed = args["confirmado"].as_bool().unwrap_or(false);
        let own = self.config.kick_username().trim().to_lowercase();
        if !confirmed && slug != own && !self.allowed.borrow().contains(&slug) {
            return Ok(json!({ "pedir_permiso": slug }));
        }
        self.allowed.borrow_mut().insert(slug.clone());
        let quality = args["calidad"].as_str().filter(|q| QUALITIES.iter().any(|(k, _)| k == q)).unwrap_or(QUALITIES[0].0);
        self.engine.borrow_mut().watch(&slug, quality)?;
        let mut channels = self.form.values()["channels"].clone();
        if let Some(list) = channels.as_array_mut() {
            list.push(json!({ "slug": slug, "quality": quality }));
        }
        self.form.set("channels", channels)?;
        Ok(json!({ "vigilando": slug }))
    }

    fn unwatch(&self, id: &str) -> Result<(), String> {
        self.engine.borrow_mut().unwatch(id);
        let slug = id.trim_start_matches("kick:");
        let mut channels = self.form.values()["channels"].clone();
        if let Some(list) = channels.as_array_mut() {
            list.retain(|c| c["slug"] != slug);
        }
        self.form.set("channels", channels)
    }

    fn clip_now(&self, args: &Value) -> Result<Value, String> {
        let source = args["fuente"].as_str();
        let count = self.engine.borrow_mut().clip_now(source, now_secs());
        if count == 0 {
            let msg = if source.is_some() { "Ese canal no está disponible." } else { "No hay ningún canal en vivo para clipear." };
            self.add_log(msg);
            return Err(msg.into());
        }
        Ok(json!(count))
    }

    fn open_clip(&self, id: &str) -> Result<Value, String> {
        let clip = self.engine.borrow().library.get(id).cloned().ok_or("No se encontró ese clip.")?;
        let file = self.engine.borrow().library.file(&clip);
        self.current.set(Some(id.to_string()));
        clipper_editor::open(self, &clip);
        Ok(json!({ "id": id, "archivo": file.display().to_string() }))
    }

    /// Guarda los datos básicos editados desde la ficha de biblioteca.
    fn save_clip(&self, args: &Value) -> Result<Value, String> {
        let id = args["id"].as_str().ok_or("Falta el clip.")?;
        let mut engine = self.engine.borrow_mut();
        let clip = engine.library.get(id).cloned().ok_or("No se encontró ese clip.")?;
        let duration = clip["duration"].as_f64().unwrap_or(0.0);
        let start = args["desde"].as_f64().unwrap_or(0.0).clamp(0.0, duration);
        let end = args["hasta"].as_f64().unwrap_or(duration).clamp(0.0, duration);
        let layout = args["formato"].as_str().filter(|l| LAYOUTS.iter().any(|(k, _)| k == l)).unwrap_or("cam_top");
        let title = args["titulo"].as_str().unwrap_or("").trim();
        let mut edit = clip["edit"].clone();
        if !edit.is_object() {
            edit = json!({});
        }
        let (old_start, old_end) = (edit["in"].as_f64().unwrap_or(0.0), edit["out"].as_f64().unwrap_or(duration));
        if (old_start - start).abs() > 0.01 || (old_end - end).abs() > 0.01 {
            // Desde acá el recorte es de una persona, no el automático
            edit.as_object_mut().map(|e| e.remove("range"));
        }
        edit["in"] = json!(start);
        edit["out"] = json!(end);
        edit["layout"] = json!(layout);
        engine.library.update(id, "edit", edit);
        engine.library.update(id, "title", json!(title));
        drop(engine);
        mark();
        Ok(Value::Null)
    }

    pub(super) fn export_started(&self, text: &str) {
        self.export_progress.set(Some(0.0));
        self.export_status.set(Some((true, text.to_string())));
    }

    pub(super) fn make_long(&self, ids: &[String], name: &str, subs: bool) -> Result<usize, String> {
        let mut engine = self.engine.borrow_mut();
        engine.library.save_pending();
        let count = engine.long_video(ids, name, subs)?;
        drop(engine);
        self.export_started(&format!("Uniendo {count} momentos…"));
        Ok(count)
    }

    pub(super) fn export_with(&self, ids: Vec<String>, upload: bool) -> Result<(), String> {
        self.engine.borrow_mut().library.save_pending();
        let mut engine = self.engine.borrow_mut();
        let count = ids.iter().filter(|id| engine.export(id, upload)).count();
        drop(engine);
        if count == 0 {
            return Err("No se pudo armar la exportación.".into());
        }
        self.export_progress.set(Some(0.0));
        self.export_status.set(Some((true, "Exportando…".to_string())));
        Ok(())
    }
}

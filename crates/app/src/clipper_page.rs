//! Clipper: canales en vivo, biblioteca de clips y preferencias (`app/clipper_ui.py` y compañía).

#[path = "clipper_editor/mod.rs"]
mod editor;
#[path = "clipper_tools.rs"]
mod tools;

use crate::kit::*;
use crate::pages::{console, log_line, scroll_page, stack};
use crate::section_form::{field, Choices, SectionForm};
use crate::settings_page::NetCommand;
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::Dimension;
use creamui_core::{BoxedWidget, Styled as _};
use creamui_reactive::Signal;
use crate::smooth::SmoothScroll;
use creamui_widgets::{AutoScrollController, SelectController, TextController};
use hub::clip_sources::{clean_slug, has_ffmpeg, LAYOUTS, QUALITIES};
use hub::clipper::{default_settings, reason_name, REASONS, thresholds, ChatDetector, ClipEvent, Clipper, Order, SourceState, OWN, SENSITIVITIES};
use hub::config::Config;
use hub::obs::{ObsCommand, ObsEvent};
use hub::summary::{local_time, now_secs};
use hub::ChatMessage;
use serde_json::{json, Value};
use crate::mailbox::Mailbox;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::UnboundedSender;

const PERMISSIONS: Choices = &[("all", "Todos"), ("subs", "Subs y mods"), ("mods", "Solo mods")];
const EXPORT_QUALITY: Choices = &[("alta", "Alta"), ("media", "Media")];
const MAX_LOG: usize = 200;
const EDITOR_TAB: usize = 3;

#[derive(Clone)]
pub struct ClipperPage {
    pub engine: Rc<RefCell<Clipper>>,
    form: SectionForm,
    config: Arc<Config>,
    net: UnboundedSender<NetCommand>,
    tab: Signal<usize>,
    scrolls: [SmoothScroll; 5],
    extra: tools::Extra,
    editor: editor::Editor,
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    version: Signal<u64>,
    channel: TextController,
    quality: SelectController,
    watch_status: Signal<Option<(bool, String)>>,
    rights: Signal<Option<String>>,
    allowed: Rc<RefCell<BTreeSet<String>>>,
    obs_connected: Signal<bool>,
    selected: Signal<BTreeSet<String>>,
    current: Signal<Option<String>>,
    favorites: Signal<bool>,
    /// Qué motivo se muestra en la lista (0: todos).
    reason: Signal<usize>,
    reason_pick: SelectController,
    best: Signal<bool>,
    title: TextController,
    from: TextController,
    to: TextController,
    layout: SelectController,
    confirm_delete: Signal<bool>,
    export_status: Signal<Option<(bool, String)>>,
    export_progress: Signal<Option<f64>>,
    folder_pick: Mailbox<PathBuf>,
    ffmpeg: bool,
}

fn open_path(path: &std::path::Path) {
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

fn clip_title(clip: &Value) -> String {
    [clip["title"].as_str(), clip["name"].as_str(), clip["id"].as_str()].into_iter().flatten().find(|t| !t.is_empty()).unwrap_or("clip").to_string()
}

fn seconds_text(value: f64) -> String {
    format!("{}:{:02}", value as i64 / 60, value as i64 % 60)
}

impl ClipperPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let defaults = default_settings();
        let engine = Rc::new(RefCell::new(Clipper::new(config.section("clipper", &defaults))));
        let shared = engine.clone();
        let form = SectionForm::new(config.clone(), "clipper", &defaults, move |values| {
            let mut engine = shared.borrow_mut();
            engine.settings = values.clone();
            engine.apply_settings();
        });
        engine.borrow_mut().restore(now_secs());
        ClipperPage {
            engine,
            form,
            config,
            net,
            tab: Signal::new(0),
            scrolls: std::array::from_fn(|_| SmoothScroll::default()),
            extra: tools::Extra::new(),
            editor: editor::Editor::new(),
            log: Signal::new(Vec::new()),
            log_scroll: AutoScrollController::new(),
            version: Signal::new(0),
            channel: TextController::default(),
            quality: SelectController::new(0),
            watch_status: Signal::new(None),
            rights: Signal::new(None),
            allowed: Rc::new(RefCell::new(BTreeSet::new())),
            obs_connected: Signal::new(false),
            selected: Signal::new(BTreeSet::new()),
            current: Signal::new(None),
            favorites: Signal::new(false),
            reason: Signal::new(0),
            reason_pick: SelectController::new(0),
            best: Signal::new(false),
            title: TextController::default(),
            from: TextController::default(),
            to: TextController::default(),
            layout: SelectController::new(0),
            confirm_delete: Signal::new(false),
            export_status: Signal::new(None),
            export_progress: Signal::new(None),
            folder_pick: Mailbox::default(),
            ffmpeg: has_ffmpeg(),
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
        self.engine.borrow_mut().tick(now_secs());
    }

    /// `tool_open`: el Clipper está a la vista.
    pub fn fast_tick(&self, tool_open: bool, window: Option<&creamui_render::WindowHandle>) {
        let visible = tool_open && self.tab.peek() == EDITOR_TAB;
        editor::sync_shortcuts(self, visible, window);
        editor::tick(self, visible);
    }

    pub fn video_tick(&self) {
        editor::video_tick(self);
    }

    pub fn on_obs(&self, event: &ObsEvent) {
        match event {
            ObsEvent::Connection(ok, _) => {
                self.obs_connected.set(*ok);
                self.engine.borrow_mut().on_replay(*ok, None, now_secs());
            }
            ObsEvent::Replay(active) => self.engine.borrow_mut().on_replay(self.obs_connected.peek(), *active, now_secs()),
            ObsEvent::ReplayClip(moment, result) => self.engine.borrow_mut().on_event(ClipEvent::CutDone { moment: moment.clone(), result: result.clone() }, now_secs()),
            _ => {}
        }
    }

    pub fn on_event(&self, event: ClipEvent) {
        tools::on_event(self, &event);
        editor::on_event(self, &event);
        match &event {
            ClipEvent::Progress { clip, fraction, text } => {
                let name = self.engine.borrow().library.get(clip).map_or_else(|| clip.clone(), clip_title);
                self.export_progress.set(Some(*fraction));
                self.export_status.set(Some((true, format!("{name}: {text}"))));
            }
            ClipEvent::Exported { clip, dest, layout } => {
                self.engine.borrow_mut().library.add_export(clip, dest, layout, now_secs());
                self.version.update(|v| *v += 1);
            }
            ClipEvent::ExportFailed { clip, why } => {
                let name = self.engine.borrow().library.get(clip).map_or_else(|| clip.clone(), clip_title);
                self.add_log(&format!("× {name}: {why}"));
                self.export_progress.set(None);
                self.export_status.set(Some((false, format!("× {why}"))));
            }
            // Una subida a mano termina acá; si hay cola, el próximo avance vuelve a mostrar la barra
            ClipEvent::Uploaded { .. } => {
                self.export_progress.set(None);
                self.export_status.set(Some((true, "○ Subido a YouTube.".to_string())));
            }
            ClipEvent::ExportsIdle { done, errors } => {
                self.export_progress.set(None);
                if *errors == 0 {
                    self.export_status.set(Some((true, format!("○ Listo: {done} clip(s) en la carpeta exportados."))));
                } else {
                    self.export_status.set(Some((false, format!("△ Listo: {} de {done}.", done - errors))));
                }
            }
            _ => {}
        }
        self.engine.borrow_mut().on_event(event, now_secs());
    }

    fn add_log(&self, line: &str) {
        let time = local_time(now_secs(), "%H:%M:%S");
        self.log.update(|list| {
            list.insert(0, format!("{time}  {line}"));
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
            self.version.update(|v| *v += 1);
        }
        tools::sync(self);
        let picked = self.folder_pick.take();
        if let Some(folder) = picked {
            self.form.set("folder", json!(folder.display().to_string()));
            self.engine.borrow_mut().library.set_folder(folder);
            self.current.set(None);
            self.selected.set(BTreeSet::new());
        }
    }

    pub fn badge(&self) -> (Light, &'static str) {
        let engine = self.engine.borrow();
        if engine.sources.is_empty() {
            (Light::Idle, "Sin canales")
        } else if engine.sources.iter().any(|s| s.live) {
            (Light::Ok, "En vivo")
        } else {
            (Light::Idle, "Nadie en vivo")
        }
    }

    /// Avisa una vez por canal antes de cortar clips de otro streamer.
    fn watch(&self, confirmed: bool) {
        let slug = clean_slug(&self.channel.value());
        if slug.is_empty() {
            self.watch_status.set(Some((false, "△ Escribí el nombre del canal o su link de Kick.".to_string())));
            return;
        }
        let own = self.config.kick_username().trim().to_lowercase();
        if !confirmed && slug != own && !self.allowed.borrow().contains(&slug) {
            self.rights.set(Some(slug));
            return;
        }
        self.allowed.borrow_mut().insert(slug.clone());
        self.rights.set(None);
        let quality = QUALITIES[self.quality.selected().min(QUALITIES.len() - 1)].0;
        let result = self.engine.borrow_mut().watch(&slug, quality);
        match result {
            Err(error) => self.watch_status.set(Some((false, format!("△ {error}")))),
            Ok(()) => {
                let mut channels = self.form.peek()["channels"].clone();
                if let Some(list) = channels.as_array_mut() {
                    list.push(json!({ "slug": slug, "quality": quality }));
                }
                self.form.set("channels", channels);
                self.channel.set_value(String::new());
                self.watch_status.set(Some((true, format!("○ Vigilando {slug}."))));
            }
        }
    }

    fn unwatch(&self, id: &str) {
        self.engine.borrow_mut().unwatch(id);
        let slug = id.trim_start_matches("kick:");
        let mut channels = self.form.peek()["channels"].clone();
        if let Some(list) = channels.as_array_mut() {
            list.retain(|c| c["slug"] != slug);
        }
        self.form.set("channels", channels);
    }

    fn open_clip(&self, id: &str) {
        let Some(clip) = self.engine.borrow().library.get(id).cloned() else { return };
        self.title.set_value(clip["title"].as_str().unwrap_or("").to_string());
        self.from.set_value(clip["edit"]["in"].as_f64().unwrap_or(0.0).to_string());
        self.to.set_value(clip["edit"]["out"].as_f64().or(clip["duration"].as_f64()).unwrap_or(0.0).to_string());
        let layout = clip["edit"]["layout"].as_str().or(self.form.peek()["editor"]["layout"].as_str()).unwrap_or("cam_top").to_string();
        self.layout.select(LAYOUTS.iter().position(|(k, _)| *k == layout).unwrap_or(0));
        self.confirm_delete.set(false);
        self.current.set(Some(id.to_string()));
        editor::open(self, &clip);
    }

    /// Guarda lo editado del clip abierto.
    fn save_clip(&self) {
        let Some(id) = self.current.peek() else { return };
        let mut engine = self.engine.borrow_mut();
        let Some(clip) = engine.library.get(&id).cloned() else { return };
        let duration = clip["duration"].as_f64().unwrap_or(0.0);
        let number = |input: &TextController, default: f64| input.value().trim().replace(',', ".").parse::<f64>().unwrap_or(default).clamp(0.0, duration);
        let mut edit = clip["edit"].clone();
        if !edit.is_object() {
            edit = json!({});
        }
        edit["in"] = json!(number(&self.from, 0.0));
        edit["out"] = json!(number(&self.to, duration));
        edit["layout"] = json!(LAYOUTS[self.layout.selected().min(LAYOUTS.len() - 1)].0);
        engine.library.update(&id, "edit", edit);
        engine.library.update(&id, "title", json!(self.title.value().trim()));
        drop(engine);
        self.version.update(|v| *v += 1);
    }

    fn export(&self, ids: Vec<String>) {
        self.export_with(ids, false);
    }

    fn export_with(&self, ids: Vec<String>, upload: bool) {
        self.save_clip();
        let mut engine = self.engine.borrow_mut();
        let count = ids.iter().filter(|id| engine.export(id, upload)).count();
        drop(engine);
        if count > 0 {
            self.export_progress.set(Some(0.0));
            self.export_status.set(Some((true, "Exportando…".to_string())));
        }
    }
}

fn source_row(page: &ClipperPage, source: &SourceState) -> BoxedWidget {
    let engine = page.engine.borrow();
    let pending = engine.pending.iter().chain(engine.cutting.iter()).filter(|m| m.source == source.id).count();
    let baseline = engine.detectors.get(&source.id).and_then(|d| d.baseline).unwrap_or(0.0).max(ChatDetector::MIN_BASE);
    let (history, level) = engine.detectors.get(&source.id).map_or((Vec::new(), 0.0), |d| (d.history.iter().copied().collect(), baseline / ChatDetector::WINDOW as f64 * thresholds(&d.sensitivity).0));
    drop(engine);
    let light = match source.status {
        "live" => Light::Ok,
        "warn" => Light::Warn,
        "error" => Light::Error,
        _ => Light::Idle,
    };
    let mut parts = Vec::new();
    if let Some((from, until)) = source.span.filter(|_| source.id != OWN) {
        parts.push(format!("Guardado {}", seconds_text(until - from)));
    }
    if source.live {
        parts.push(format!("retraso {:.0} s", source.delay));
    }
    if source.id != OWN {
        parts.push(if source.chat_ok { "chat conectado".to_string() } else { "chat sin conectar".to_string() });
        if source.live && source.viewers > 0 {
            parts.push(format!("{} viewers", source.viewers));
        }
    }
    if pending > 0 {
        parts.push(format!("{pending} momento(s) por cortar"));
    }
    parts.push(format!("ritmo normal {baseline:.0}"));
    let id = source.id.clone();
    let owner = page.clone();
    let clip = small_button("Clip ahora", Kind::Normal, move || {
        if owner.engine.borrow_mut().clip_now(Some(&id), now_secs()) == 0 {
            owner.add_log("△ Ese canal no está disponible.");
        }
    });
    let mut actions = vec![Box::new(label(source.name.as_str(), pal().ink, 13.0).bold(true)) as BoxedWidget, status_badge(light, &source.text), spacer()];
    if source.live {
        actions.push(clip);
    }
    if source.id != OWN {
        let (owner, id) = (page.clone(), source.id.clone());
        actions.push(small_button("Quitar", Kind::Ghost, move || owner.unwatch(&id)));
    }
    stack(vec![line(10.0, actions), paragraph(parts.join(" · "), pal().ink_2, 12.0), tools::activity_graph(history, level)])
}

fn live_tab(page: &ClipperPage) -> BoxedWidget {
    let _ = page.version.get();
    let names: Vec<String> = QUALITIES.iter().map(|(_, n)| n.to_string()).collect();
    let owner = page.clone();
    let submit = commit_field(&page.channel, "Nombre o link del canal de Kick", Dimension::Percent(1.0), || {});
    let mut add = vec![field("Canal", submit), field("Calidad", select(&names, &page.quality, |_| {})), line(8.0, vec![button("Vigilar canal", Kind::Primary, move || owner.watch(false))])];
    if let Some(slug) = page.rights.get() {
        add.push(paragraph(format!("Vas a cortar clips de {slug}. Subir el contenido de otro streamer sin su permiso puede violar sus derechos de autor y las reglas de YouTube, TikTok y Kick. ¿Tenés su permiso?"), pal().warn_ink, 13.0));
        let (yes, no) = (page.clone(), page.rights.clone());
        add.push(line(8.0, vec![small_button("Tengo permiso", Kind::Primary, move || yes.watch(true)), small_button("Cancelar", Kind::Normal, move || no.set(None))]));
    }
    if let Some((ok, text)) = page.watch_status.get() {
        add.push(status_text(ok, text));
    }
    add.push(note("Mientras vigila, la app baja el stream todo el tiempo (de 0,6 a 4 GB por hora según la calidad) y guarda solo los últimos minutos para poder cortar hacia atrás."));
    if !page.ffmpeg {
        add.push(status_text(false, "× Falta ffmpeg: sin él no se puede cortar ni exportar. Instalalo con «winget install Gyan.FFmpeg» y reabrí la app."));
    }
    let rows = page.log.get().iter().map(|l| log_line(l)).collect();
    let log = page.log.clone();
    let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
    let moments = panel_with("Momentos", vec![clear], false, vec![console(rows, &page.log_scroll, Some(200.0))]);
    let sources = page.engine.borrow().sources.clone();
    let body = if sources.is_empty() { vec![note("Todavía no vigilás ningún canal. Sumá uno a la izquierda, o prendé «Mi stream» en Preferencias para clipear tu propio directo.")] } else { sources.iter().map(|s| source_row(page, s)).collect() };
    let owner = page.clone();
    let all = small_button("Clip de todos", Kind::Ghost, move || {
        if owner.engine.borrow_mut().clip_now(None, now_secs()) == 0 {
            owner.add_log("△ No hay ningún canal en vivo para clipear.");
        }
    });
    scroll_page(&page.scrolls[0], vec![columns(vec![panel("Vigilar un canal", add), moments], vec![panel_with("Vigilando", vec![all], false, body)])])
}

fn thumb(ui: &Ui, page: &ClipperPage, clip: &Value, width: f32, height: f32) -> Option<BoxedWidget> {
    let name = clip["thumb"].as_str().filter(|t| !t.is_empty())?;
    let path = page.engine.borrow().library.folder.join(name);
    ui.images.file(&path).map(|data| crate::images::picture(data, width, height, creamui_image::ImageFit::Cover))
}

fn detail_panel(ui: &Ui, page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let id = clip["id"].as_str().unwrap_or("").to_string();
    let why = clip["reasons"].as_array().into_iter().flatten().filter_map(Value::as_str).map(reason_name).collect::<Vec<_>>().join(", ");
    let when = local_time(clip["t"].as_f64().unwrap_or(0.0), "%d/%m/%Y %H:%M:%S");
    let extra = clip["label"].as_str().filter(|l| !l.is_empty()).map_or_else(String::new, |l| format!(" ({l})"));
    let names: Vec<String> = LAYOUTS.iter().map(|(_, n)| n.to_string()).collect();
    let mut body: Vec<BoxedWidget> = thumb(ui, page, clip, 320.0, 180.0).into_iter().collect();
    body.extend([
        paragraph(format!("{} · {when} · {:.0} s\nMotivo: {why}{extra}", clip["source_name"].as_str().unwrap_or(""), clip["duration"].as_f64().unwrap_or(0.0)), pal().ink_2, 13.0),
        field("Nombre", text_field(&page.title, "Nombre del clip", Dimension::Percent(1.0))),
        field("Desde", field_line(6.0, vec![text_field(&page.from, "0", Dimension::Length(70.0)), Box::new(label("s", pal().ink_3, 12.0)), text_field(&page.to, "", Dimension::Length(70.0)), Box::new(label("s (hasta)", pal().ink_3, 12.0))])),
        field("Formato", select(&names, &page.layout, |_| {})),
    ]);
    let favorite = clip["favorite"] == true;
    let (owner, target) = (page.clone(), id.clone());
    body.push(check("Favorito", favorite, move || {
        owner.engine.borrow_mut().library.update(&target, "favorite", json!(!favorite));
        owner.version.update(|v| *v += 1);
    }));
    let owner = page.clone();
    let save = button("Guardar", Kind::Normal, move || owner.save_clip());
    let (owner, target) = (page.clone(), id.clone());
    let export = button("Exportar", Kind::Primary, move || owner.export(vec![target.clone()]));
    let file = page.engine.borrow().library.file(clip);
    let view = button("Ver", Kind::Normal, move || open_path(&file));
    let to_editor = page.tab.clone();
    let open_editor = button("Editar", Kind::Normal, move || to_editor.set(EDITOR_TAB));
    let ask = page.confirm_delete.clone();
    let delete = button("Borrar", Kind::Danger, move || ask.set(true));
    body.push(line(8.0, vec![export, open_editor, save, view, delete]));
    if page.confirm_delete.get() {
        body.push(paragraph("¿Borrar este clip? Se borra el video del disco.", pal().warn_ink, 13.0));
        let (owner, target) = (page.clone(), id);
        let yes = small_button("Borrar", Kind::Danger, move || {
            owner.engine.borrow_mut().library.remove(&target);
            owner.selected.update(|set| {
                set.remove(&target);
            });
            owner.current.set(None);
            owner.confirm_delete.set(false);
        });
        let no = page.confirm_delete.clone();
        body.push(line(8.0, vec![yes, small_button("No", Kind::Normal, move || no.set(false))]));
    }
    body.push(note("La cámara arriba necesita una zona marcada; si el canal no tiene ninguna, sale el recorte del centro."));
    body.push(Box::new(caption("Chat durante el clip")));
    let chat: Vec<BoxedWidget> = clip["chat"].as_array().into_iter().flatten().map(|c| -> BoxedWidget { Box::new(label(format!("{}  {}: {}", seconds_text(c["t"].as_f64().unwrap_or(0.0)), c["user"].as_str().unwrap_or(""), c["text"].as_str().unwrap_or("")), pal().ink_2, 12.0)) }).collect();
    body.push(if chat.is_empty() { note("Sin mensajes.") } else { stack(chat) });
    let exports = clip["exports"].as_array().map_or(0, Vec::len);
    body.push(note(if exports > 0 { format!("Exportado {exports} vez/veces.") } else { "Todavía no se exportó.".to_string() }));
    panel("Detalle", body)
}

fn library_tab(ui: &Ui, page: &ClipperPage) -> BoxedWidget {
    let _ = page.version.get();
    let engine = page.engine.borrow();
    let wanted = page.reason.get().checked_sub(1).and_then(|i| REASONS.get(i)).map(|(key, _)| *key);
    let has = |clip: &Value, key: &str| clip["reasons"].as_array().is_some_and(|r| r.iter().any(|x| x == key));
    let mut clips: Vec<Value> = engine.library.clips.iter().filter(|c| !page.favorites.get() || c["favorite"] == true).filter(|c| wanted.is_none_or(|key| has(c, key))).cloned().collect();
    let folder = engine.library.folder.clone();
    drop(engine);
    if page.best.get() {
        clips.sort_by(|a, b| b["score"].as_f64().unwrap_or(0.0).total_cmp(&a["score"].as_f64().unwrap_or(0.0)));
    }
    let chosen = page.selected.get();
    let current = page.current.get();
    let rows: Vec<BoxedWidget> = clips
        .iter()
        .map(|clip| {
            let id = clip["id"].as_str().unwrap_or("").to_string();
            let (toggle_id, selection) = (id.clone(), page.selected.clone());
            let marked = chosen.contains(&id);
            let toggle = check_box(marked, move || {
                selection.update(|set| {
                    if !set.remove(&toggle_id) {
                        set.insert(toggle_id.clone());
                    }
                });
            });
            let (owner, target) = (page.clone(), id.clone());
            let star = if clip["favorite"] == true { "★ " } else { "" };
            let when = local_time(clip["t"].as_f64().unwrap_or(0.0), "%d/%m %H:%M");
            let info = format!("{when} · {:.0} s", clip["duration"].as_f64().unwrap_or(0.0));
            let mut cells: Vec<BoxedWidget> = thumb(ui, page, clip, 40.0, 23.0).into_iter().collect();
            cells.extend([Box::new(label(format!("{star}{}", clip_title(clip)), pal().ink, 13.0)) as BoxedWidget, spacer(), Box::new(label(info, pal().ink_3, 12.0))]);
            pick_row(current.as_deref() == Some(id.as_str()), toggle, move || owner.open_clip(&target), cells)
        })
        .collect();
    let favorites = page.favorites.get();
    let flag = page.favorites.clone();
    let best = page.best.get();
    let order = page.best.clone();
    let reasons: Vec<String> = std::iter::once("Todos los motivos".to_string()).chain(REASONS.iter().map(|(_, name)| name.to_string())).collect();
    let pick = page.reason.clone();
    let mut body = vec![
        line(12.0, vec![check("Favoritos", favorites, move || flag.set(!favorites)), check("Mejores primero", best, move || order.set(!best)), spacer(), Box::new(label(format!("{} clip(s)", clips.len()), pal().ink_3, 12.0))]),
        line(0.0, vec![select(&reasons, &page.reason_pick, move |index| pick.set(index))]),
    ];
    if rows.is_empty() {
        body.push(note("Todavía no hay clips. Aparecen acá cuando se corta un momento."));
    }
    body.extend(rows);
    let count = chosen.len();
    let owner = page.clone();
    let export = button(if count > 1 { "Exportar seleccionados" } else { "Exportar seleccionado" }, Kind::Primary, move || {
        let ids: Vec<String> = owner.selected.peek().into_iter().collect();
        owner.export(ids);
    });
    let mut actions = Vec::new();
    if count > 0 {
        actions.push(export);
    }
    if page.export_progress.get().is_some() {
        let net = page.net.clone();
        actions.push(button("Cancelar", Kind::Normal, move || {
            let _ = net.send(NetCommand::Clipper(Order::CancelExports));
        }));
    }
    if !actions.is_empty() {
        body.push(line(8.0, actions));
    }
    if let Some(fraction) = page.export_progress.get() {
        body.push(progress_bar(fraction as f32));
    }
    if let Some((ok, text)) = page.export_status.get() {
        body.push(status_text(ok, text));
    }
    body.push(note("Tildá varios para exportarlos juntos. Cada clip sale con lo que tenga guardado; si nunca lo abriste, con el formato por defecto."));
    let open = small_button("Abrir carpeta", Kind::Ghost, move || open_path(&folder));
    let list = panel_with("Clips", vec![open], false, body);
    let detail = current.and_then(|id| page.engine.borrow().library.get(&id).cloned()).map_or_else(|| panel("Detalle", vec![note("Elegí un clip.")]), |clip| detail_panel(ui, page, &clip));
    scroll_page(&page.scrolls[1], vec![columns(vec![list], vec![detail])])
}

fn prefs_tab(page: &ClipperPage) -> BoxedWidget {
    let form = &page.form;
    let when = panel(
        "Cuándo cortar",
        vec![
            form.check("Cortar solo cuando explota el chat", "auto"),
            field("Sensibilidad", form.choice("sensitivity", &SENSITIVITIES)),
            note("Alta corta más seguido (y algunos clips van a ser flojos); baja, solo lo muy fuerte."),
            field("Largo", form.number("duration", 15, 120, "s")),
            field("Después", form.number("after", 2, 40, "s")),
            note("El resto del clip es lo que pasó antes (lo que provocó la reacción)."),
            field("Entre dos picos", form.number("cooldown", 10, 600, "s")),
            form.check("Cortar cuando muchos escriben lo mismo", "echo"),
            note("Seis personas o más poniendo lo mismo en pocos segundos (un emote, «GOLAZO», «jaja»), aunque el chat no se acelere. Las risas, el hype y los pedidos de clip ya pesan más en cada pico."),
            form.check("En los VODs, usar los clips que hizo la gente", "people_clips"),
            note("Busca en Kick los clips públicos de ese vivo: suman puntaje, y dos o más del mismo momento lo vuelven un clip."),
        ],
    );
    let folder = page.engine.borrow().library.folder.clone();
    let mail = page.folder_pick.clone();
    let change = button("Cambiar carpeta", Kind::Normal, move || {
        let mail = mail.clone();
        std::thread::spawn(move || {
            if let Some(path) = rfd::FileDialog::new().set_title("Carpeta de los clips").pick_folder() {
                mail.put(path);
            }
        });
    });
    let target = folder.clone();
    let open = button("Abrir", Kind::Ghost, move || open_path(&target));
    let names: Vec<String> = LAYOUTS.iter().map(|(_, n)| n.to_string()).collect();
    let layout_now = LAYOUTS.iter().position(|(k, _)| Some(*k) == form.peek()["editor"]["layout"].as_str()).unwrap_or(1);
    let owner = form.clone();
    let video = panel(
        "Video y carpeta",
        vec![
            field("Calidad", form.choice("quality", &QUALITIES)),
            field("Hacia atrás", form.number("buffer", 60, 600, "s")),
            note("Cuánto del stream se guarda para poder cortar. Tiene que ser más que el largo del clip."),
            field("Carpeta", paragraph(folder.display().to_string(), pal().ink_2, 12.0)),
            field("Borrar viejos", form.number("keep_days", 0, 365, "días (0 = nunca)")),
            line(8.0, vec![change, open]),
            field("Formato", select(&names, &SelectController::new(layout_now), move |i| owner.set_in("editor", "layout", json!(LAYOUTS[i].0)))),
            field("Exportar en", form.choice_in("editor", "quality", EXPORT_QUALITY)),
            form.check_in("Volumen parejo al exportar", "editor", "norm"),
            form.check_in("El sonido sube y baja en las puntas", "editor", "fade"),
        ],
    );
    let enabled = form.values()["own"]["enabled"] == true;
    let (owner, engine) = (form.clone(), page.engine.clone());
    let toggle = check("Clipear mi stream", enabled, move || {
        owner.set_in("own", "enabled", json!(!enabled));
        engine.borrow_mut().set_own(!enabled);
    });
    let net = page.net.clone();
    let start = button("Encender replay buffer", Kind::Normal, move || {
        let _ = net.send(NetCommand::Obs(ObsCommand::StartReplay));
    });
    let own = panel(
        "Mi stream",
        vec![
            toggle,
            field("Retraso", form.number_in("own", "delay", 0, 30, "s")),
            field("Comando", form.text_in("own", "command", "!clip")),
            field("Pueden usarlo", form.choice_in("own", "permission", PERMISSIONS)),
            field("Espera", form.number_in("own", "cooldown", 5, 600, "s")),
            field("Regalos desde", form.number_in("own", "min_gift", 1, 500, "subs")),
            field("Donación desde", form.number_in("own", "min_donation", 0, 100_000, "(0 = no cortan)")),
            form.check_in("Regalos y donaciones", "own", "alerts"),
            form.check_in("Raids", "own", "raid"),
            form.check_in("Borrar el replay de OBS", "own", "delete_replay"),
            line(8.0, vec![start]),
            note("En OBS: Ajustes → Salida → Búfer de repetición, activarlo con un tiempo de 2 minutos o más. La conexión con OBS es la del Control Deck."),
        ],
    );
    scroll_page(&page.scrolls[2], vec![columns(vec![when, tools::subtitles_prefs(page), video], vec![own, tools::youtube_prefs(page)])])
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.clipper else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let tab = page.tab.clone();
    let tabs = index_tabs(&["En vivo", "VODs", "Clips", "Editor", "Preferencias"], page.tab.get(), move |i| tab.set(i));
    let body = match page.tab.get() {
        0 => live_tab(page),
        1 => tools::vods_tab(ui, page),
        2 => library_tab(ui, page),
        EDITOR_TAB => editor::tab(page),
        _ => prefs_tab(page),
    };
    stack(vec![tabs, body])
}

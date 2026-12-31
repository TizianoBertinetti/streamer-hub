//! Clipper: lógica del editor de clips (recortes, zonas, efectos, textos, subtítulos, plantillas, cara y deshacer).

use super::clipper::Clipper;
use super::clipper_herramientas;
use crate::mailbox::Mailbox;
use crate::orders::NetCommand;
use crate::signal::{mark, Signal};
use hub::clip_edit::{zone_is_valid, Zone};
use hub::clip_sources::LAYOUTS;
use hub::clip_subs::{self, NOTE_PLACES};
use hub::clip_timeline::clean_ranges;
use hub::clipper::{clean_cuts, ClipEvent, Order};
use hub::sync::LockExt;
use hub::youtube_upload::video_text;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ZONES: [&str; 3] = ["cam", "game", "crop"];
const PREVIEW_DELAY: Duration = Duration::from_millis(400);
/// Cuánto se espera sin cambios para escribir la biblioteca a disco.
const SAVE_DELAY: Duration = Duration::from_millis(800);
const MUSIC_EXTENSIONS: [&str; 6] = ["mp3", "wav", "ogg", "m4a", "flac", "opus"];
const MAX_HISTORY: usize = 60;
/// Lo que guarda una plantilla del clip y del editor.
const TEMPLATE_EDIT: [&str; 6] = ["sub_size", "sub_pos", "sub_x", "title_size", "title_pos", "title_x"];
const TEMPLATE_EDITOR: [&str; 6] = ["style", "upper", "words", "color", "font", "pop"];
/// Lo que se cambia de a muchos toques: si son seguidos, Ctrl+Z los deshace juntos.
const RUNS: [&str; 6] = ["music", "title", "sub_size", "sub_pos", "title_size", "title_pos"];
const RUN_GAP: Duration = Duration::from_millis(1500);

type Status = Signal<Option<(bool, String)>>;
/// La onda que se midió aparte: (clip, puntos).
type WaveMail = Mailbox<(String, Vec<(f64, f64)>)>;
/// La búsqueda de la cara: cuánto va (0 a 1) y, al final, el camino o el error, con el clip.
type TrackMail = Arc<Mutex<(Option<f64>, Option<(String, Result<Vec<(f64, f64)>, String>)>)>>;

/// El recuadro de la cámara que se encontró: (clip, zona).
type CamMail = Mailbox<(String, Result<Option<Zone>, String>)>;

/// Un paso para deshacer.
struct Step {
    clip: String,
    edit: Value,
    key: Option<String>,
    at: Instant,
    /// La zona del canal antes de marcar otra: (canal, cuál, valor).
    region: Option<(String, &'static str, Value)>,
}

#[derive(Clone)]
pub(super) struct Editor {
    preview_path: Signal<Option<String>>,
    preview_version: Signal<u64>,
    preview_due: Rc<Cell<Option<Instant>>>,
    preview_at: Rc<Cell<f64>>,
    transcribing: Signal<bool>,
    status: Status,
    /// El volumen del clip abierto, para dibujar su onda: (segundo, dB).
    wave: Signal<Vec<(f64, f64)>>,
    wave_mail: WaveMail,
    music_mail: Mailbox<(String, PathBuf)>,
    sound_mail: Mailbox<(String, PathBuf, f64, f64)>,
    logo_mail: Mailbox<PathBuf>,
    history: Rc<RefCell<Vec<Step>>>,
    /// Lo deshecho, para rehacerlo. Un cambio nuevo lo vacía.
    undone: Rc<RefCell<Vec<Step>>>,
    save_due: Rc<Cell<Option<Instant>>>,
    uploading: Signal<Vec<String>>,
    clip_note: Status,
    track_mail: TrackMail,
    /// En qué clip se busca la cara y cuánto va (`None`: no se está buscando).
    tracking: Signal<Option<(String, f64)>>,
    track_note: Status,
    cam_mail: CamMail,
    /// En qué clip se busca la cámara.
    cam_busy: Signal<Option<String>>,
    /// La que se propone, hasta que digan sí o no.
    cam_offer: Signal<Option<(String, Zone)>>,
    cam_note: Status,
}

impl Editor {
    pub(super) fn new() -> Self {
        Editor {
            preview_path: Signal::new(None),
            preview_version: Signal::new(0),
            preview_due: Rc::new(Cell::new(None)),
            preview_at: Rc::new(Cell::new(0.0)),
            transcribing: Signal::new(false),
            status: Signal::new(None),
            wave: Signal::new(Vec::new()),
            wave_mail: Mailbox::default(),
            music_mail: Mailbox::default(),
            sound_mail: Mailbox::default(),
            logo_mail: Mailbox::default(),
            history: Rc::new(RefCell::new(Vec::new())),
            undone: Rc::new(RefCell::new(Vec::new())),
            save_due: Rc::new(Cell::new(None)),
            uploading: Signal::new(Vec::new()),
            clip_note: Signal::new(None),
            track_mail: Arc::new(Mutex::new((None, None))),
            tracking: Signal::new(None),
            track_note: Signal::new(None),
            cam_mail: Mailbox::default(),
            cam_busy: Signal::new(None),
            cam_offer: Signal::new(None),
            cam_note: Signal::new(None),
        }
    }
}

fn current(clipper: &Clipper) -> Option<Value> {
    let id = clipper.current.get()?;
    clipper.engine.borrow().library.get(&id).cloned()
}

fn span(clip: &Value) -> (f64, f64, f64) {
    let duration = clip["duration"].as_f64().unwrap_or(0.0);
    let start = clip["edit"]["in"].as_f64().unwrap_or(0.0).clamp(0.0, duration);
    let end = clip["edit"]["out"].as_f64().filter(|o| *o > start).unwrap_or(duration).min(duration);
    (duration, start, end)
}

fn per_line(clipper: &Clipper) -> usize {
    clip_subs::words_per_line(&clipper.form.values()["editor"])
}

/// Las líneas de subtítulos con sus palabras, numeradas como las espera `editar_palabras`.
fn subtitle_lines(clipper: &Clipper, edit: &Value) -> Vec<Value> {
    let words = hub::clip_blocks::words_of(edit);
    let bad = hub::clip_censor::censored(&words, &hub::clip_censor::list_of(&clipper.form.values()["editor"]));
    let mut index = 0;
    clip_subs::group_words_max(&words, per_line(clipper))
        .iter()
        .map(|group| {
            let list: Vec<Value> = group
                .words
                .iter()
                .map(|w| {
                    let item = json!({ "i": index, "s": w.s, "e": w.e, "w": w.w, "pitido": bad[index] });
                    index += 1;
                    item
                })
                .collect();
            json!({ "s": group.s, "e": group.e, "palabras": list })
        })
        .collect()
}

fn layout_of(clipper: &Clipper, clip: &Value) -> String {
    clip["edit"]["layout"]
        .as_str()
        .map(str::to_string)
        .or_else(|| clipper.form.values()["editor"]["layout"].as_str().map(str::to_string))
        .unwrap_or_else(|| "cam_top".to_string())
}

fn run_key(before: &Value, after: &Value) -> Option<String> {
    let (before_map, after_map) = (before.as_object()?, after.as_object()?);
    let mut changed: Vec<&String> = before_map.keys().chain(after_map.keys()).filter(|k| *k != "subs_lines" && before[k.as_str()] != after[k.as_str()]).collect();
    changed.dedup();
    let first = changed.first().copied()?;
    (RUNS.contains(&first.as_str()) && changed.iter().all(|k| *k == first)).then(|| first.clone())
}

fn try_edit(clipper: &Clipper, action: impl FnOnce(&mut Value)) -> bool {
    let Some(id) = clipper.current.get() else { return false };
    let mut engine = clipper.engine.borrow_mut();
    let Some(clip) = engine.library.get(&id) else { return false };
    let mut edit = clip["edit"].clone();
    if !edit.is_object() {
        edit = json!({});
    }
    let before = edit.clone();
    action(&mut edit);
    if edit == before {
        return false;
    }
    let mut history = clipper.editor.history.borrow_mut();
    let (key, now) = (run_key(&before, &edit), Instant::now());
    match history.last_mut() {
        Some(last) if key.is_some() && last.clip == id && last.key == key && now - last.at < RUN_GAP => last.at = now,
        _ => history.push(Step { clip: id.clone(), edit: before, key, at: now, region: None }),
    }
    let extra = history.len().saturating_sub(MAX_HISTORY);
    history.drain(..extra);
    drop(history);
    clipper.editor.undone.borrow_mut().clear();
    engine.library.update_later(&id, "edit", edit);
    drop(engine);
    clipper.editor.save_due.set(Some(now + SAVE_DELAY));
    mark();
    schedule_preview(clipper);
    true
}

fn change_edit(clipper: &Clipper, action: impl FnOnce(&mut Value)) {
    try_edit(clipper, action);
}

pub(super) fn schedule_preview(clipper: &Clipper) {
    if clipper.current.get().is_some() {
        clipper.editor.preview_due.set(Some(Instant::now() + PREVIEW_DELAY));
    }
}

/// Al abrir un clip: limpia el historial, mide la onda de audio en otro hilo y pide la vista previa.
pub(super) fn open(clipper: &Clipper, clip: &Value) {
    let editor = &clipper.editor;
    let (_, start, _) = span(clip);
    editor.status.set(None);
    editor.clip_note.set(None);
    editor.track_note.set(None);
    editor.cam_note.set(None);
    editor.cam_offer.set(None);
    editor.preview_path.set(None);
    editor.preview_at.set(start);
    clipper.engine.borrow_mut().library.save_pending();
    editor.history.borrow_mut().clear();
    editor.undone.borrow_mut().clear();
    let file = clipper.engine.borrow().library.file(clip);
    editor.wave.set(Vec::new());
    let (mail, id, path) = (editor.wave_mail.clone(), clip["id"].as_str().unwrap_or("").to_string(), file);
    std::thread::spawn(move || {
        let points = hub::clip_audio::loudness_fine(&path);
        mail.put((id, points));
    });
    if wants_cam(clipper, clip) {
        search_cam(clipper, clip);
    }
    schedule_preview(clipper);
}

/// Si a este canal le falta marcar la cámara y nadie dijo que no tiene.
fn wants_cam(clipper: &Clipper, clip: &Value) -> bool {
    let regions = &clipper.form.values()["regions"][clip["source"].as_str().unwrap_or("")];
    layout_of(clipper, clip) == "cam_top" && regions["cam"].is_null() && regions["sin_cam"] != true && clip["edit"].get("cam").is_none()
}

fn search_cam(clipper: &Clipper, clip: &Value) {
    let editor = &clipper.editor;
    let id = clip["id"].as_str().unwrap_or("").to_string();
    if editor.cam_busy.get().as_deref() == Some(id.as_str()) {
        return;
    }
    editor.cam_busy.set(Some(id.clone()));
    editor.cam_note.set(None);
    let (mail, path) = (editor.cam_mail.clone(), clipper.engine.borrow().library.file(clip));
    std::thread::spawn(move || mail.put((id, hub::clip_track::find_cam(&path))));
}

fn find_cam(clipper: &Clipper) -> Result<Value, String> {
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    search_cam(clipper, &clip);
    Ok(Value::Null)
}

/// «Sí, es esa» la guarda para el canal; «No» deja de proponerla en los próximos clips.
fn answer_cam(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let (id, zone) = clipper.editor.cam_offer.get().ok_or("No hay ninguna cámara para confirmar.")?;
    clipper.editor.cam_offer.set(None);
    if clipper.current.get().as_deref() != Some(id.as_str()) {
        return Ok(Value::Null);
    }
    if args["usar"] == true {
        return save_zone(clipper, &json!({ "tipo": "cam", "zona": zone }));
    }
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let source = clip["source"].as_str().unwrap_or("");
    let mut regions = clipper.form.values()["regions"].clone();
    regions[source]["sin_cam"] = json!(true);
    clipper.form.set("regions", regions)?;
    clipper.editor.cam_note.set(Some((true, "Listo, no se propone más en este canal. La podés marcar vos arrastrando.".to_string())));
    Ok(Value::Null)
}

/// Guarda cambios pendientes, recoge resultados de hilos y dispara la vista previa de ffmpeg.
pub(super) fn tick(clipper: &Clipper) {
    let editor = &clipper.editor;
    if editor.save_due.get().is_some_and(|due| Instant::now() >= due) {
        editor.save_due.set(None);
        clipper.engine.borrow_mut().library.save_pending();
    }
    if let Some((_, points)) = editor.wave_mail.take().filter(|(id, _)| clipper.current.get().as_deref() == Some(id.as_str())) {
        editor.wave.set(points);
        first_assembly(clipper);
    }
    if let Some((id, result)) = editor.cam_mail.take() {
        if editor.cam_busy.get().as_deref() == Some(id.as_str()) {
            editor.cam_busy.set(None);
        }
        if clipper.current.get().as_deref() == Some(id.as_str()) {
            match result {
                Ok(Some(zone)) => editor.cam_offer.set(Some((id, zone))),
                Ok(None) => editor.cam_note.set(Some((true, "No se encontró una cámara en este clip. Si hay una, marcala arrastrando.".to_string()))),
                Err(why) => editor.cam_note.set(Some((false, why))),
            }
        }
    }
    let (progress, found) = {
        let mut mail = editor.track_mail.locked();
        (mail.0.take(), mail.1.take())
    };
    if let Some(share) = progress {
        if let Some((id, _)) = editor.tracking.get().filter(|(_, old)| share - old >= 0.02 || share >= 1.0) {
            editor.tracking.set(Some((id, share)));
        }
    }
    if let Some((id, result)) = found {
        editor.tracking.set(None);
        let is_open = clipper.current.get().as_deref() == Some(id.as_str());
        match result {
            Ok(track) => {
                let points = track.len();
                let follow = |edit: &mut Value| {
                    edit["track"] = json!(track.iter().map(|(t, x)| [*t, *x]).collect::<Vec<_>>());
                    edit["follow"] = json!(true);
                };
                if !is_open {
                    // Se abrió otro clip mientras tanto: se guarda igual en el que se pidió
                    let mut engine = clipper.engine.borrow_mut();
                    if let Some(mut edit) = engine.library.get(&id).map(|c| c["edit"].clone()) {
                        if !edit.is_object() {
                            edit = json!({});
                        }
                        follow(&mut edit);
                        engine.library.update(&id, "edit", edit);
                    }
                    mark();
                } else {
                    change_edit(clipper, follow);
                    editor.track_note.set(Some((true, format!("Listo: el recorte sigue la cara ({points} puntos)."))));
                }
            }
            Err(_) if !is_open => {}
            Err(error) => editor.track_note.set(Some((false, error))),
        }
    }
    if let Some((_, file)) = editor.music_mail.take().filter(|(id, _)| clipper.current.get().as_deref() == Some(id.as_str())) {
        change_edit(clipper, |edit| {
            let volume = edit["music"]["volume"].as_f64().unwrap_or(0.25);
            edit["music"] = json!({ "file": keep_copy(clipper, &file).display().to_string(), "volume": volume });
        });
    }
    if let Some((_, file, at, length)) = editor.sound_mail.take().filter(|(id, ..)| clipper.current.get().as_deref() == Some(id.as_str())) {
        let name = file.file_stem().map_or_else(String::new, |n| n.to_string_lossy().to_string());
        put_sound(clipper, &keep_copy(clipper, &file), &name, at, length);
    }
    if let Some(file) = editor.logo_mail.take() {
        let copy = keep_copy(clipper, &file);
        let _ = clipper.form.set_in("brand", "logo", json!(copy.display().to_string()));
        let _ = clipper.form.set_in("brand", "logo_on", json!(true));
        schedule_preview(clipper);
        mark();
    }
    if editor.preview_due.get().is_some_and(|due| Instant::now() >= due) {
        editor.preview_due.set(None);
        if let Some(clip) = current(clipper) {
            if let Some(id) = clip["id"].as_str() {
                let (_, start, end) = span(&clip);
                let at = editor.preview_at.get().clamp(start, end);
                if let Some(job) = clipper.engine.borrow().export_job(id, false) {
                    let _ = clipper.net.send(NetCommand::Clipper(Order::Preview { job: Box::new(job), at }));
                }
            }
        }
    }
}

pub(super) fn on_event(clipper: &Clipper, event: &ClipEvent) {
    let editor = &clipper.editor;
    match event {
        ClipEvent::Preview { clip, path } if clipper.current.get().as_deref() == Some(clip.as_str()) => {
            editor.preview_path.set(path.as_ref().map(|p| p.display().to_string()));
            editor.preview_version.update(|v| *v += 1);
        }
        ClipEvent::Transcribed { clip, result } => {
            editor.transcribing.set(false);
            editor.status.set(Some(match result {
                Ok(words) if words.is_empty() => (false, "No se escuchó a nadie hablar.".to_string()),
                Ok(words) => (true, format!("{} palabras reconocidas.", words.len())),
                Err(e) => (false, e.clone()),
            }));
            if result.is_ok() && clipper.current.get().as_deref() == Some(clip.as_str()) {
                schedule_preview(clipper);
                mark();
            }
        }
        ClipEvent::Uploaded { clip, video, .. } => {
            editor.uploading.update(|list| list.retain(|c| c != clip));
            editor.status.set(Some((true, format!("Subido: https://youtu.be/{video}"))));
        }
        ClipEvent::ExportFailed { clip, .. } => editor.uploading.update(|list| list.retain(|c| c != clip)),
        _ => {}
    }
}

pub(super) fn view(clipper: &Clipper) -> Value {
    let editor = &clipper.editor;
    let clip = current(clipper);
    let lines = clip.as_ref().map_or_else(Vec::new, |c| subtitle_lines(clipper, &c["edit"]));
    let music_exists = clip
        .as_ref()
        .and_then(|c| c["edit"]["music"]["file"].as_str())
        .filter(|f| !f.is_empty())
        .is_some_and(|f| PathBuf::from(f).is_file());
    let can_undo = clipper
        .current
        .get()
        .is_some_and(|id| editor.history.borrow().iter().any(|s| s.clip == id));
    let can_redo = clipper.current.get().is_some_and(|id| editor.undone.borrow().iter().any(|s| s.clip == id));
    let bleeps: Vec<(f64, f64)> = clip.as_ref().map_or_else(Vec::new, |c| hub::clip_censor::ranges(&hub::clip_blocks::words_of(&c["edit"]), &hub::clip_censor::list_of(&clipper.form.values()["editor"])));
    let tracking = editor.tracking.get().map(|(clip_id, progreso)| json!({ "clip": clip_id, "progreso": progreso }));
    let status = |s: &Status| s.get().map(|(bien, texto)| json!({ "bien": bien, "texto": texto }));

    json!({
        "clip_id": clipper.current.get(),
        "onda": editor.wave.get(),
        "vista_previa": editor.preview_path.get(),
        "vista_version": editor.preview_version.get(),
        "lineas": lines,
        "pitidos": bleeps,
        "reconocimiento": hub::whisper::engine_dir().is_some(),
        "transcribiendo": editor.transcribing.get(),
        "estado": status(&editor.status),
        "nota_clip": status(&editor.clip_note),
        "buscando_cara": tracking,
        "nota_cara": status(&editor.track_note),
        "camara": json!({ "buscando": editor.cam_busy.get().is_some() && editor.cam_busy.get() == clipper.current.get(), "propuesta": editor.cam_offer.get().map(|(_, zone)| zone), "nota": status(&editor.cam_note) }),
        "subiendo": editor.uploading.get(),
        "musica_existe": music_exists,
        "puede_deshacer": can_undo,
        "puede_rehacer": can_redo,
    })
}

pub(super) fn act(clipper: &Clipper, name: &str, args: &Value) -> Option<Result<Value, String>> {
    match name {
        "guardar_rango" => Some(save_range(clipper, args)),
        "agregar_corte" => Some(add_cut(clipper, args)),
        "mover_bloque" => Some(move_one(clipper, args)),
        "quitar_bloque" => Some(remove_one(clipper, args)),
        "quitar_silencios" => Some(remove_silences(clipper)),
        "agregar_efecto" => Some(add_effect(clipper, args)),
        "armar_clip" => Some(assemble(clipper)),
        "agregar_sonido" => Some(add_sound(clipper, args)),
        "elegir_sonido" => Some(pick_sound(clipper, args)),
        "elegir_logo" => Some(pick_logo(clipper)),
        "cambiar_formato" => Some(change_layout(clipper, args)),
        "guardar_zona" => Some(save_zone(clipper, args)),
        "buscar_camara" => Some(find_cam(clipper)),
        "responder_camara" => Some(answer_cam(clipper, args)),
        "buscar_cara" => Some(find_face(clipper)),
        "alternar_seguir_cara" => Some(toggle_follow(clipper)),
        "agregar_nota" => Some(add_note(clipper, args)),
        "editar_nota" => Some(edit_note(clipper, args)),
        "editar_clip" => Some(edit_fields(clipper, args)),
        "editar_palabras" => Some(edit_words(clipper, args)),
        "transcribir" => Some(transcribe(clipper)),
        "elegir_musica" => Some(pick_music(clipper)),
        "volumen_musica" => {
            let vol = args["volumen"].as_f64().unwrap_or(0.25).clamp(0.0, 1.0);
            let rounded = (vol * 100.0).round() / 100.0;
            change_edit(clipper, |edit| {
                if edit["music"].is_object() {
                    edit["music"]["volume"] = json!(rounded);
                }
            });
            Some(Ok(Value::Null))
        }
        "guardar_plantilla" => Some(save_template(clipper, args)),
        "aplicar_plantilla" => Some(apply_template(clipper, args)),
        "borrar_plantilla" => Some(delete_template(clipper, args)),
        "subir_exportado" => Some(upload_exported(clipper, args)),
        "deshacer" => Some(travel(clipper, &clipper.editor.history, &clipper.editor.undone, "No hay nada para deshacer.")),
        "rehacer" => Some(travel(clipper, &clipper.editor.undone, &clipper.editor.history, "No hay nada para rehacer.")),
        "pedir_vista_previa" => {
            if let Some(at) = args["en"].as_f64() {
                clipper.editor.preview_at.set(at);
            }
            schedule_preview(clipper);
            Some(Ok(Value::Null))
        }
        _ => None,
    }
}

fn save_range(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let duration = clip["duration"].as_f64().unwrap_or(0.0);
    let start = args["desde"].as_f64().ok_or("Falta el inicio del recorte.")?.clamp(0.0, duration);
    let end = args["hasta"].as_f64().ok_or("Falta el final del recorte.")?.clamp(0.0, duration);
    let (start, end) = ((start * 100.0).round() / 100.0, (end * 100.0).round() / 100.0);
    change_edit(clipper, |edit| {
        edit["in"] = json!(start);
        edit["out"] = json!(end);
        edit.as_object_mut().map(|e| e.remove("range"));
    });
    Ok(Value::Null)
}

fn add_cut(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let a = args["desde"].as_f64().ok_or("Falta el inicio del tramo.")?;
    let b = args["hasta"].as_f64().ok_or("Falta el final del tramo.")?;
    let (a, b) = (a.min(b), a.max(b));
    let (_, start, end) = span(&clip);
    let mut list = clip["edit"]["cuts"].as_array().cloned().unwrap_or_default();
    list.push(json!([(a * 100.0).round() / 100.0, (b * 100.0).round() / 100.0]));
    let cuts = clean_cuts(&list, start, end);
    change_edit(clipper, |edit| edit["cuts"] = json!(cuts.iter().map(|(x, y)| [*x, *y]).collect::<Vec<_>>()));
    Ok(Value::Null)
}

fn remove_silences(clipper: &Clipper) -> Result<Value, String> {
    let editor = &clipper.editor;
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let wave = editor.wave.get();
    if wave.is_empty() {
        let msg = "Todavía se está midiendo el audio. Probá en un ratito.".to_string();
        editor.clip_note.set(Some((false, msg.clone())));
        return Err(msg);
    }
    let (_, start, end) = span(&clip);
    let found = hub::clip_track::silences(&wave, start, end, hub::clip_auto::SILENCE_MIN, hub::clip_auto::SILENCE_PAD);
    if found.is_empty() {
        let msg = "No se encontraron silencios para quitar.".to_string();
        editor.clip_note.set(Some((false, msg.clone())));
        return Err(msg);
    }
    let seconds: f64 = found.iter().map(|(a, b)| b - a).sum();
    let mut list = clip["edit"]["cuts"].as_array().cloned().unwrap_or_default();
    list.extend(found.iter().map(|(a, b)| json!([a, b])));
    let cuts = clean_cuts(&list, start, end);
    change_edit(clipper, |edit| edit["cuts"] = json!(cuts.iter().map(|(a, b)| [*a, *b]).collect::<Vec<_>>()));
    let msg = format!("Se quitaron {} silencios ({seconds:.1} s). Ctrl+Z para volver.", found.len());
    editor.clip_note.set(Some((true, msg.clone())));
    Ok(json!(msg))
}

fn add_effect(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let list = match args["lista"].as_str() {
        Some("zooms") => "zooms",
        Some("speeds") => "speeds",
        _ => return Err("Tipo de efecto desconocido.".into()),
    };
    let s = args["desde"].as_f64().ok_or("Falta el inicio del efecto.")?;
    let e = args["hasta"].as_f64().ok_or("Falta el final del efecto.")?;
    let value = args["valor"].as_f64().ok_or("Falta el valor del efecto.")?;
    let (s, e) = (s.min(e), s.max(e));
    if e - s < 0.2 {
        return Err("El tramo del efecto es muy corto.".into());
    }
    let (duration, _, _) = span(&clip);
    let (low, high) = if list == "zooms" { (1.0, 3.0) } else { (0.5, 2.0) };
    change_edit(clipper, |edit| {
        let mut ranges: Vec<Value> = edit[list].as_array().cloned().unwrap_or_default();
        ranges.retain(|r| r["e"].as_f64().unwrap_or(0.0) <= s || r["s"].as_f64().unwrap_or(0.0) >= e);
        ranges.push(json!({ "s": (s * 100.0).round() / 100.0, "e": (e * 100.0).round() / 100.0, "v": value }));
        let clean = clean_ranges(&json!(ranges), 0.0, duration, low, high);
        edit[list] = json!(clean.iter().map(|(s, e, v)| json!({ "s": s, "e": e, "v": v })).collect::<Vec<_>>());
    });
    Ok(Value::Null)
}

fn change_layout(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let key = args["formato"].as_str().filter(|l| LAYOUTS.iter().any(|(k, _)| k == l)).ok_or("Formato desconocido.")?;
    clipper.form.set_in("editor", "layout", json!(key))?;
    change_edit(clipper, |edit| edit["layout"] = json!(key));
    Ok(Value::Null)
}

/// Guarda la zona en el clip y para los próximos clips del mismo canal, validando sus límites.
fn save_zone(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let key = args["tipo"].as_str().and_then(|t| ZONES.iter().copied().find(|k| *k == t)).ok_or("Tipo de zona desconocido.")?;
    let zone: Option<Zone> = if args["zona"].is_null() {
        None
    } else {
        let arr = args["zona"].as_array().filter(|a| a.len() == 4).ok_or("La zona tiene que tener 4 valores.")?;
        let raw: Zone = [
            arr[0].as_f64().ok_or("Coordenada inválida.")?.clamp(0.0, 1.0),
            arr[1].as_f64().ok_or("Coordenada inválida.")?.clamp(0.0, 1.0),
            arr[2].as_f64().ok_or("Coordenada inválida.")?.clamp(0.0, 1.0),
            arr[3].as_f64().ok_or("Coordenada inválida.")?.clamp(0.0, 1.0),
        ];
        if !zone_is_valid(raw) {
            return Err("La zona marcada es muy chica.".into());
        }
        Some(raw.map(|v| (v * 10000.0).round() / 10000.0))
    };
    let source = clip["source"].as_str().unwrap_or("").to_string();
    let mut regions = clipper.form.values()["regions"].clone();
    if !regions.is_object() {
        regions = json!({});
    }
    if !regions[source.as_str()].is_object() {
        regions[source.as_str()] = json!({});
    }
    let before = regions[source.as_str()][key].clone();
    match zone {
        Some(z) => regions[source.as_str()][key] = json!(z),
        None => {
            if let Some(saved) = regions[source.as_str()].as_object_mut() {
                saved.remove(key);
            }
        }
    }
    clipper.form.set("regions", regions)?;
    if try_edit(clipper, |edit| edit[key] = zone.map_or(Value::Null, |z| json!(z))) {
        if let Some(step) = clipper.editor.history.borrow_mut().last_mut() {
            step.region = Some((source, key, before));
        }
    }
    Ok(Value::Null)
}

fn find_face(clipper: &Clipper) -> Result<Value, String> {
    let editor = &clipper.editor;
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    if editor.tracking.get().is_some() {
        return Ok(Value::Null);
    }
    let (duration, _, _) = span(&clip);
    let path = clipper.engine.borrow().library.file(&clip);
    let (mail, id) = (editor.track_mail.clone(), clip["id"].as_str().unwrap_or("").to_string());
    editor.tracking.set(Some((id.clone(), 0.0)));
    editor.track_note.set(None);
    std::thread::spawn(move || {
        let progress = |share: f64| mail.locked().0 = Some(share);
        let result = hub::clip_track::face_track(&path, 0.0, duration, &progress);
        mail.locked().1 = Some((id, result));
    });
    Ok(Value::Null)
}

fn toggle_follow(clipper: &Clipper) -> Result<Value, String> {
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let on = clip["edit"]["follow"] == true;
    if !on && clip["edit"]["track"].as_array().is_none_or(Vec::is_empty) {
        return find_face(clipper);
    }
    change_edit(clipper, |edit| edit["follow"] = json!(!on));
    Ok(Value::Null)
}

fn add_note(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let text = args["texto"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() {
        return Err("Escribí el texto que querés que aparezca.".into());
    }
    let (duration, _, _) = span(&clip);
    let at = args["desde"].as_f64().unwrap_or(0.0).clamp(0.0, duration);
    let length = args["duracion"].as_f64().unwrap_or(3.0).clamp(0.5, 30.0);
    let place = args["lugar"].as_str().filter(|p| NOTE_PLACES.iter().any(|(k, _)| k == p)).unwrap_or("top");
    change_edit(clipper, |edit| {
        let mut notes = edit["notes"].as_array().cloned().unwrap_or_default();
        notes.push(json!({
            "s": (at * 100.0).round() / 100.0,
            "e": ((at + length).min(duration) * 100.0).round() / 100.0,
            "text": text,
            "place": place,
        }));
        notes.sort_by(|a, b| a["s"].as_f64().unwrap_or(0.0).total_cmp(&b["s"].as_f64().unwrap_or(0.0)));
        edit["notes"] = json!(notes);
    });
    Ok(Value::Null)
}

/// Actualiza uno o más campos simples de `clip.edit` (título, subtítulos, chat_overlay, tamaños y alturas).
fn edit_fields(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    const ALLOWED: [&str; 9] = ["title", "subs", "chat_overlay", "sub_size", "sub_pos", "sub_x", "title_size", "title_pos", "title_x"];
    let map = args.as_object().ok_or("Faltan los cambios.")?;
    change_edit(clipper, |edit| {
        for key in ALLOWED {
            if let Some(val) = map.get(key) {
                edit[key] = if key == "title" { json!(val.as_str().unwrap_or("").trim()) } else { val.clone() };
            }
        }
    });
    Ok(Value::Null)
}

fn transcribe(clipper: &Clipper) -> Result<Value, String> {
    let editor = &clipper.editor;
    if editor.transcribing.get() {
        return Ok(Value::Null);
    }
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let id = clip["id"].as_str().unwrap_or("").to_string();
    let src = clipper.engine.borrow().library.file(&clip);
    let values = clipper.form.values();
    editor.transcribing.set(true);
    editor.status.set(Some((true, "Pasando el audio a texto… la primera vez baja el modelo.".to_string())));
    let _ = clipper.net.send(NetCommand::Clipper(Order::Transcribe {
        clip: id,
        src,
        model: values["editor"]["model"].as_str().unwrap_or("small").to_string(),
        language: values["editor"]["language"].as_str().unwrap_or("").to_string(),
    }));
    Ok(Value::Null)
}

fn pick_music(clipper: &Clipper) -> Result<Value, String> {
    let id = clipper.current.get().ok_or("No hay ningún clip abierto.")?;
    let mail = clipper.editor.music_mail.clone();
    std::thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new().set_title("Música de fondo").add_filter("Audio", &MUSIC_EXTENSIONS).pick_file() {
            mail.put((id, path));
        }
    });
    Ok(Value::Null)
}

fn save_template(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let name = args["nombre"].as_str().unwrap_or("").trim().to_string();
    if name.is_empty() {
        return Err("Poné un nombre para la plantilla.".into());
    }
    let edit = &clip["edit"];
    let editor = &clipper.form.values()["editor"];
    let template = json!({
        "name": name,
        "layout": layout_of(clipper, &clip),
        "edit": TEMPLATE_EDIT.iter().map(|k| (k.to_string(), edit[*k].clone())).collect::<serde_json::Map<_, _>>(),
        "editor": TEMPLATE_EDITOR.iter().map(|k| (k.to_string(), editor[*k].clone())).collect::<serde_json::Map<_, _>>(),
        "music": edit["music"],
    });
    let mut list = clipper.form.values()["templates"].as_array().cloned().unwrap_or_default();
    match list.iter().position(|t| t["name"] == name.as_str()) {
        Some(i) => list[i] = template,
        None => list.push(template),
    }
    clipper.form.set("templates", json!(list))?;
    clipper.editor.status.set(Some((true, format!("Plantilla «{name}» guardada."))));
    Ok(Value::Null)
}

fn apply_template(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let index = args["indice"].as_u64().ok_or("Elegí una plantilla.")? as usize;
    let list = clipper.form.values()["templates"].as_array().cloned().unwrap_or_default();
    let template = list.get(index).ok_or("No se encontró esa plantilla.")?;
    for key in TEMPLATE_EDITOR {
        if !template["editor"][key].is_null() {
            clipper.form.set_in("editor", key, template["editor"][key].clone())?;
        }
    }
    let layout = template["layout"].as_str().unwrap_or("cam_top").to_string();
    change_edit(clipper, |edit| {
        edit["layout"] = json!(layout);
        for key in TEMPLATE_EDIT {
            edit[key] = template["edit"][key].clone();
        }
        if template["music"].is_object() {
            edit["music"] = template["music"].clone();
        }
    });
    clipper.editor.status.set(Some((true, format!("Plantilla «{}» aplicada.", template["name"].as_str().unwrap_or("")))));
    Ok(Value::Null)
}

fn delete_template(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let index = args["indice"].as_u64().ok_or("Elegí una plantilla.")? as usize;
    let mut list = clipper.form.values()["templates"].as_array().cloned().unwrap_or_default();
    if index >= list.len() {
        return Err("No se encontró esa plantilla.".into());
    }
    list.remove(index);
    clipper.form.set("templates", json!(list))?;
    Ok(Value::Null)
}

fn upload_exported(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    if !clipper_herramientas::youtube_connected(clipper) {
        return Err("Conectá tu cuenta de YouTube en Ajustes.".into());
    }
    let id = args["id"].as_str().map(str::to_string).or_else(|| clipper.current.get()).ok_or("No hay ningún clip abierto.")?;
    let clip = clipper.engine.borrow().library.get(&id).cloned().ok_or("No se encontró ese clip.")?;
    let file = clip["exports"][0]["file"].as_str().ok_or("Este clip todavía no se exportó.")?;
    if clipper.editor.uploading.get().contains(&id) {
        return Err("Ese clip ya se está subiendo.".into());
    }
    clipper.editor.uploading.update(|list| list.push(id.clone()));
    let values = clipper.form.values();
    let (title, description) = video_text(&clip, &values["youtube"]);
    clipper.editor.status.set(Some((true, "Subiendo a YouTube…".to_string())));
    let _ = clipper.net.send(NetCommand::Clipper(Order::Upload {
        clip: id,
        file: PathBuf::from(file),
        title,
        description,
        privacy: values["youtube"]["privacy"].as_str().unwrap_or("private").to_string(),
    }));
    Ok(Value::Null)
}

/// Va un paso para atrás (`from` es el historial) o para adelante (`from` es lo deshecho).
fn travel(clipper: &Clipper, from: &RefCell<Vec<Step>>, to: &RefCell<Vec<Step>>, empty: &str) -> Result<Value, String> {
    let id = clipper.current.get().ok_or("No hay ningún clip abierto.")?;
    let step = {
        let mut list = from.borrow_mut();
        let at = list.iter().rposition(|step| step.clip == id);
        at.map(|i| list.remove(i))
    };
    let Some(Step { edit: mut target, region, .. }) = step else {
        return Err(empty.into());
    };
    let now = current(clipper).map(|clip| clip["edit"].clone()).unwrap_or_default();
    // Transcribir no es un paso: ir a un punto anterior no puede llevarse las palabras
    if target["words"].is_null() && !now["words"].is_null() {
        target["words"] = now["words"].clone();
    }
    let mut back = None;
    if let Some((source, key, zone)) = region {
        let mut regions = clipper.form.values()["regions"].clone();
        let was = regions[source.as_str()][key].clone();
        if zone.is_null() {
            regions[source.as_str()].as_object_mut().map(|r| r.remove(key));
        } else {
            regions[source.as_str()][key] = zone;
        }
        clipper.form.set("regions", regions)?;
        back = Some((source, key, was));
    }
    to.borrow_mut().push(Step { clip: id.clone(), edit: now, key: None, at: Instant::now(), region: back });
    clipper.engine.borrow_mut().library.update(&id, "edit", target);
    mark();
    schedule_preview(clipper);
    Ok(Value::Null)
}

/// Aplica un cambio que puede fallar: si falla, el clip queda como estaba.
fn attempt(clipper: &Clipper, action: impl FnOnce(&mut Value, f64) -> Result<(), String>) -> Result<Value, String> {
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let mut edit = if clip["edit"].is_object() { clip["edit"].clone() } else { json!({}) };
    action(&mut edit, span(&clip).0)?;
    change_edit(clipper, |old| *old = edit);
    Ok(Value::Null)
}

fn block_of(args: &Value) -> Result<(String, usize), String> {
    Ok((args["lista"].as_str().ok_or("Falta el tipo de bloque.")?.to_string(), args["indice"].as_u64().unwrap_or(0) as usize))
}

fn move_one(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let (list, index) = block_of(args)?;
    let s = args["desde"].as_f64().ok_or("Falta el inicio.")?;
    let e = args["hasta"].as_f64().ok_or("Falta el final.")?;
    attempt(clipper, |edit, duration| hub::clip_blocks::move_block(edit, &list, index, s, e, args["valor"].as_f64(), duration))
}

fn remove_one(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let (list, index) = block_of(args)?;
    attempt(clipper, |edit, _| hub::clip_blocks::remove_block(edit, &list, index))
}

fn edit_words(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    use hub::clip_blocks::WordEdit;
    let at = |key: &str| args[key].as_u64().map(|i| i as usize).ok_or("Falta la palabra.");
    let change = match args["que"].as_str().unwrap_or("") {
        "corregir" => WordEdit::Text(at("i")?, args["texto"].as_str().unwrap_or("").to_string()),
        "partir" => WordEdit::Split(at("i")?),
        "unir" => WordEdit::Join(at("i")?),
        "correr" => WordEdit::Shift(at("i")?, at("hasta")?, args["segundos"].as_f64().unwrap_or(0.0)),
        "quitar" => WordEdit::Remove(at("i")?, at("hasta")?),
        "pitido" => WordEdit::Bleep(at("i")?, args["puesto"].as_bool().unwrap_or(true)),
        _ => return Err("No conozco ese cambio.".into()),
    };
    attempt(clipper, |edit, duration| hub::clip_blocks::edit_words(edit, &change, duration))
}

fn edit_note(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let index = args["indice"].as_u64().ok_or("Falta el texto.")? as usize;
    attempt(clipper, |edit, _| {
        let note = edit["notes"].get_mut(index).ok_or("Ese texto ya no está.")?;
        if let Some(text) = args["texto"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
            note["text"] = json!(text);
        }
        for key in ["x", "y", "size"] {
            if let Some(value) = args.get(key) {
                note[key] = value.clone();
            }
        }
        Ok(())
    })
}

/// La primera vez que se abre un clip: lo deja armado para retocar. Se deshace como cualquier cambio.
fn first_assembly(clipper: &Clipper) {
    let Some(clip) = current(clipper) else { return };
    let values = clipper.form.values();
    if values["editor"]["auto"] == false || clip["armed"] == true {
        return;
    }
    let Some(id) = clip["id"].as_str() else { return };
    clipper.engine.borrow_mut().library.update(id, "armed", json!(true));
    if hub::clip_auto::touched(&clip["edit"]) {
        return;
    }
    let _ = assemble(clipper);
    let model = values["editor"]["model"].as_str().unwrap_or("small");
    let ready = hub::whisper::ready(model);
    // Solo si ya está instalado: nadie pidió bajar un modelo
    if ready && clip["edit"]["words"].is_null() && values["editor"]["subs"] != false {
        let _ = transcribe(clipper);
    }
}

fn assemble(clipper: &Clipper) -> Result<Value, String> {
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let wave = clipper.editor.wave.get();
    if wave.is_empty() {
        return Err("Todavía se está midiendo el audio. Probá en un ratito.".into());
    }
    let note = &clipper.editor.clip_note;
    let Some((edit, done)) = hub::clip_auto::assemble(&clip["edit"], &wave, span(&clip).0) else {
        note.set(Some((true, "No había silencios para sacar ni un grito que marcar.".to_string())));
        return Ok(Value::Null);
    };
    change_edit(clipper, |old| *old = edit);
    note.set(Some((true, format!("Edición automática: {done}. Se puede deshacer."))));
    Ok(Value::Null)
}

/// Copia lo elegido junto a los clips: se puede previsualizar y no se pierde si el original se mueve.
fn keep_copy(clipper: &Clipper, file: &std::path::Path) -> PathBuf {
    let folder = clipper.folder().join("recursos");
    let (Some(name), Ok(size)) = (file.file_name(), std::fs::metadata(file).map(|m| m.len())) else { return file.to_path_buf() };
    if file.starts_with(&folder) {
        return file.to_path_buf();
    }
    let mut dest = folder.join(name);
    let same = |path: &std::path::Path| std::fs::metadata(path).is_ok_and(|m| m.len() == size);
    let mut number = 2;
    while dest.exists() && !same(&dest) {
        let (stem, kind) = (file.file_stem().unwrap_or(name).to_string_lossy(), file.extension().unwrap_or_default().to_string_lossy());
        dest = folder.join(format!("{stem} ({number}).{kind}"));
        number += 1;
    }
    if dest.exists() {
        return dest;
    }
    match std::fs::create_dir_all(&folder).and_then(|()| std::fs::copy(file, &dest)) {
        Ok(_) => dest,
        Err(e) => {
            tracing::warn!("No se pudo copiar {}: {e}", file.display());
            file.to_path_buf()
        }
    }
}

fn put_sound(clipper: &Clipper, file: &std::path::Path, name: &str, at: f64, length: f64) {
    let at = (at * 100.0).round() / 100.0;
    change_edit(clipper, |edit| {
        let mut list = edit["sounds"].as_array().cloned().unwrap_or_default();
        list.push(json!({ "s": at, "d": (length * 100.0).round() / 100.0, "file": file.display().to_string(), "name": name, "volume": 0.8 }));
        edit["sounds"] = json!(list);
    });
}

fn add_sound(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let clip = current(clipper).ok_or("No hay ningún clip abierto.")?;
    let at = args["en"].as_f64().unwrap_or(0.0).clamp(0.0, span(&clip).0);
    let key = args["clave"].as_str().unwrap_or("");
    let name = hub::clip_sounds::SOUNDS.iter().find(|(k, _)| *k == key).ok_or("No conozco ese sonido.")?.1;
    let (file, length) = hub::clip_sounds::file(key, &clipper.folder().join("recursos")).ok_or("No se pudo guardar el sonido.")?;
    put_sound(clipper, &file, name, at, length);
    Ok(Value::Null)
}

fn pick_sound(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let id = clipper.current.get().ok_or("No hay ningún clip abierto.")?;
    let (mail, at) = (clipper.editor.sound_mail.clone(), args["en"].as_f64().unwrap_or(0.0));
    std::thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new().set_title("Efecto de sonido").add_filter("Audio", &MUSIC_EXTENSIONS).pick_file() {
            let length = hub::clip_sources::probe(&path).duration;
            mail.put((id, path, at, length));
        }
    });
    Ok(Value::Null)
}

fn pick_logo(clipper: &Clipper) -> Result<Value, String> {
    let mail = clipper.editor.logo_mail.clone();
    std::thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new().set_title("Tu logo").add_filter("Imagen", &["png", "webp", "jpg", "jpeg"]).pick_file() {
            mail.put(path);
        }
    });
    Ok(Value::Null)
}

//! Clipper: lógica del editor de clips (recortes, zonas, efectos, textos, subtítulos, plantillas, cara y deshacer).

use super::clipper::Clipper;
use super::clipper_herramientas;
use crate::mailbox::Mailbox;
use crate::orders::NetCommand;
use crate::signal::{mark, Signal};
use hub::clip_edit::{zone_is_valid, Zone};
use hub::clip_sources::LAYOUTS;
use hub::clip_subs::{self, NOTE_PLACES, WORDS_PER_LINE};
use hub::clip_timeline::clean_ranges;
use hub::clipper::{clean_cuts, ClipEvent, Order};
use hub::sync::LockExt;
use hub::whisper::Word;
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
/// Silencios: lo más corto que se quita y el aire que se deja a cada lado (segundos).
const SILENCE_MIN: f64 = 0.45;
const SILENCE_PAD: f64 = 0.12;
const MAX_HISTORY: usize = 60;
/// Lo que guarda una plantilla del clip y del editor.
const TEMPLATE_EDIT: [&str; 4] = ["sub_size", "sub_pos", "title_size", "title_pos"];
const TEMPLATE_EDITOR: [&str; 6] = ["style", "upper", "words", "color", "font", "pop"];
/// Lo que se cambia de a muchos toques: si son seguidos, Ctrl+Z los deshace juntos.
const RUNS: [&str; 7] = ["music", "title", "subs_text", "sub_size", "sub_pos", "title_size", "title_pos"];
const RUN_GAP: Duration = Duration::from_millis(1500);

type Status = Signal<Option<(bool, String)>>;
/// La onda que se midió aparte: (clip, puntos).
type WaveMail = Mailbox<(String, Vec<(f64, f64)>)>;
/// La búsqueda de la cara: cuánto va (0 a 1) y, al final, el camino o el error, con el clip.
type TrackMail = Arc<Mutex<(Option<f64>, Option<(String, Result<Vec<(f64, f64)>, String>)>)>>;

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
    history: Rc<RefCell<Vec<Step>>>,
    save_due: Rc<Cell<Option<Instant>>>,
    uploading: Signal<Vec<String>>,
    clip_note: Status,
    track_mail: TrackMail,
    /// En qué clip se busca la cara y cuánto va (`None`: no se está buscando).
    tracking: Signal<Option<(String, f64)>>,
    track_note: Status,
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
            history: Rc::new(RefCell::new(Vec::new())),
            save_due: Rc::new(Cell::new(None)),
            uploading: Signal::new(Vec::new()),
            clip_note: Signal::new(None),
            track_mail: Arc::new(Mutex::new((None, None))),
            tracking: Signal::new(None),
            track_note: Signal::new(None),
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

fn words_of(edit: &Value) -> Vec<Word> {
    serde_json::from_value(edit["words"].clone()).unwrap_or_default()
}

fn per_line(clipper: &Clipper) -> usize {
    clip_subs::words_per_line(&clipper.form.values()["editor"])
}

fn subtitle_text(edit: &Value, per_line: usize) -> String {
    let typed = edit["subs_text"].as_str();
    match typed {
        Some(text) if clip_subs::typed_lines(edit) == per_line => text.to_string(),
        _ => clip_subs::groups_text(&clip_subs::lines_for(&words_of(edit), per_line, typed, clip_subs::typed_lines(edit))),
    }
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
    editor.preview_path.set(None);
    editor.preview_at.set(start);
    clipper.engine.borrow_mut().library.save_pending();
    editor.history.borrow_mut().clear();
    let file = clipper.engine.borrow().library.file(clip);
    editor.wave.set(Vec::new());
    let (mail, id, path) = (editor.wave_mail.clone(), clip["id"].as_str().unwrap_or("").to_string(), file);
    std::thread::spawn(move || {
        let points = hub::clip_audio::loudness_fine(&path);
        mail.put((id, points));
    });
    schedule_preview(clipper);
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
            edit["music"] = json!({ "file": file.display().to_string(), "volume": volume });
        });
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
    let sub_text = clip.as_ref().map_or_else(String::new, |c| subtitle_text(&c["edit"], per_line(clipper)));
    let music_exists = clip
        .as_ref()
        .and_then(|c| c["edit"]["music"]["file"].as_str())
        .filter(|f| !f.is_empty())
        .is_some_and(|f| PathBuf::from(f).is_file());
    let can_undo = clipper
        .current
        .get()
        .is_some_and(|id| editor.history.borrow().iter().any(|s| s.clip == id));
    let tracking = editor.tracking.get().map(|(clip_id, progreso)| json!({ "clip": clip_id, "progreso": progreso }));
    let status = |s: &Status| s.get().map(|(bien, texto)| json!({ "bien": bien, "texto": texto }));

    json!({
        "clip_id": clipper.current.get(),
        "onda": editor.wave.get(),
        "vista_previa": editor.preview_path.get(),
        "vista_version": editor.preview_version.get(),
        "subtitulos_texto": sub_text,
        "transcribiendo": editor.transcribing.get(),
        "estado": status(&editor.status),
        "nota_clip": status(&editor.clip_note),
        "buscando_cara": tracking,
        "nota_cara": status(&editor.track_note),
        "subiendo": editor.uploading.get(),
        "musica_existe": music_exists,
        "puede_deshacer": can_undo,
    })
}

pub(super) fn act(clipper: &Clipper, name: &str, args: &Value) -> Option<Result<Value, String>> {
    match name {
        "guardar_rango" => Some(save_range(clipper, args)),
        "agregar_corte" => Some(add_cut(clipper, args)),
        "limpiar_cortes" => {
            change_edit(clipper, |edit| edit["cuts"] = json!([]));
            Some(Ok(Value::Null))
        }
        "quitar_silencios" => Some(remove_silences(clipper)),
        "agregar_efecto" => Some(add_effect(clipper, args)),
        "limpiar_efectos" => {
            change_edit(clipper, |edit| {
                edit["zooms"] = json!([]);
                edit["speeds"] = json!([]);
            });
            Some(Ok(Value::Null))
        }
        "cambiar_formato" => Some(change_layout(clipper, args)),
        "guardar_zona" => Some(save_zone(clipper, args)),
        "buscar_cara" => Some(find_face(clipper)),
        "alternar_seguir_cara" => Some(toggle_follow(clipper)),
        "agregar_nota" => Some(add_note(clipper, args)),
        "quitar_nota" => Some(remove_note(clipper, args)),
        "editar_clip" => Some(edit_fields(clipper, args)),
        "guardar_subtitulos" => Some(save_subtitles(clipper, args)),
        "cambiar_palabras_linea" => Some(change_words_per_line(clipper, args)),
        "transcribir" => Some(transcribe(clipper)),
        "elegir_musica" => Some(pick_music(clipper)),
        "quitar_musica" => {
            change_edit(clipper, |edit| edit["music"] = Value::Null);
            Some(Ok(Value::Null))
        }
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
        "deshacer" => Some(undo(clipper)),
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
    let found = hub::clip_track::silences(&wave, start, end, SILENCE_MIN, SILENCE_PAD);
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

fn remove_note(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let index = args["indice"].as_u64().ok_or("Falta el índice del texto.")? as usize;
    change_edit(clipper, |edit| {
        if let Some(notes) = edit["notes"].as_array_mut() {
            if index < notes.len() {
                notes.remove(index);
            }
        }
    });
    Ok(Value::Null)
}

/// Actualiza uno o más campos simples de `clip.edit` (título, subtítulos, chat_overlay, tamaños y alturas).
fn edit_fields(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    const ALLOWED: [&str; 7] = ["title", "subs", "chat_overlay", "sub_size", "sub_pos", "title_size", "title_pos"];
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

fn save_subtitles(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let typed = args["texto"].as_str().unwrap_or("");
    let lines = per_line(clipper);
    change_edit(clipper, |edit| {
        edit["subs_text"] = json!(typed);
        edit["subs_lines"] = json!(lines);
    });
    Ok(Value::Null)
}

fn change_words_per_line(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let raw = args["palabras"].as_str().unwrap_or("4");
    let chosen = WORDS_PER_LINE.iter().find(|(k, _)| *k == raw).map_or("4", |(k, _)| *k);
    clipper.form.set_in("editor", "words", json!(chosen))?;
    schedule_preview(clipper);
    let text = current(clipper).map_or_else(String::new, |c| subtitle_text(&c["edit"], per_line(clipper)));
    Ok(json!(text))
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

fn undo(clipper: &Clipper) -> Result<Value, String> {
    let editor = &clipper.editor;
    let id = clipper.current.get().ok_or("No hay ningún clip abierto.")?;
    let previous = {
        let mut history = editor.history.borrow_mut();
        let at = history.iter().rposition(|step| step.clip == id);
        at.map(|i| history.remove(i))
    };
    let Some(Step { edit: mut previous, region, .. }) = previous else {
        return Err("No hay nada para deshacer.".into());
    };
    // Transcribir no es un paso: deshacer algo anterior no puede llevarse las palabras
    let words = current(clipper).map(|clip| clip["edit"]["words"].clone()).unwrap_or_default();
    if !words.is_null() && previous["words"] != words {
        previous["words"] = words;
        previous.as_object_mut().map(|e| e.remove("subs_text"));
    }
    if let Some((source, key, zone)) = region {
        let mut regions = clipper.form.values()["regions"].clone();
        if zone.is_null() {
            regions[source.as_str()].as_object_mut().map(|r| r.remove(key));
        } else {
            regions[source.as_str()][key] = zone;
        }
        clipper.form.set("regions", regions)?;
    }
    clipper.engine.borrow_mut().library.update(&id, "edit", previous);
    mark();
    schedule_preview(clipper);
    Ok(Value::Null)
}

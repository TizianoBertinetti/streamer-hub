//! Clipper → Editor: reproducir, recortar arrastrando, marcar zonas sobre el cuadro, textos y exportar
//! (`app/clipper_editor_ui.py` y `app/clip_widgets.py`).

use super::*;
use crate::images::picture;
use creamui_core::layout::{Dimension as Dim, Size as LayoutSize, Style};
use creamui_core::{Key, Modifiers, Point, Rect, TextAlign};
use creamui_image::{ImageData, ImageFit};
use creamui_render::{Shortcut, ShortcutScope, WindowHandle};
use creamui_theme::Color;
use creamui_widgets::{CanvasPaint, RawCanvas};
use hub::clip_edit::{blur_frame, drag_zone, hit_zone, layout_parts, main_crop, trim_drag, trim_grab, zone_is_valid, zone_kinds, Grip, Parts, TrimGrab, Zone};
use hub::clip_player::Player;
use hub::clip_subs::{self, Group, Note, FONTS, LANGUAGES, MODELS, NOTE_PLACES, STYLES, WORDS_PER_LINE};
use hub::clip_timeline::{clean_ranges, segments, total, zoom_at, Segment};
use hub::clipper::clean_cuts;
use hub::whisper::Word;
use hub::youtube_upload::video_text;
use std::cell::Cell;
use std::time::{Duration, Instant};

const ZONES: [(&str, &str); 3] = [("cam", "Cámara"), ("game", "Juego"), ("crop", "Recorte")];
const TAGS: [&str; 3] = ["CÁMARA", "JUEGO", "RECORTE"];
const TRIM_HEIGHT: f32 = 54.0;
const HANDLE: f32 = 7.0;
const PICKER_HEIGHT: f32 = 270.0;
const PREVIEW_DELAY: Duration = Duration::from_millis(400);
/// El tamaño del cuadro mientras no llegó ninguno.
const DEFAULT_FRAME: (i64, i64) = (640, 360);
/// Los colores del video (los mismos que quema ffmpeg), no los de la interfaz.
const VIDEO_TEXT: Color = Color::rgb(255, 255, 255);
const VIDEO_HOT: Color = Color::rgb(255, 225, 0);
const VIDEO_WHITE: Color = Color::rgb(255, 255, 255);
const VIDEO_EDGE: Color = Color::rgb(0, 0, 0);
/// Efectos que se marcan sobre un tramo: (lista en el clip, valor, nombre).
const EFFECTS: [(&str, f64, &str); 7] = [
    ("zooms", 1.15, "Zoom suave"),
    ("zooms", 1.35, "Zoom medio"),
    ("zooms", 1.6, "Zoom fuerte"),
    ("speeds", 0.5, "Cámara lenta ×0,5"),
    ("speeds", 0.75, "Cámara lenta ×0,75"),
    ("speeds", 1.5, "Rápido ×1,5"),
    ("speeds", 2.0, "Rápido ×2"),
];
const COLOR_CHOICES: Choices = &[("amarillo", "Amarillo"), ("verde", "Verde"), ("rojo", "Rojo"), ("celeste", "Celeste"), ("rosa", "Rosa")];
const NOTE_LENGTHS: [(f64, &str); 3] = [(2.0, "2 s"), (3.0, "3 s"), (5.0, "5 s")];
const MUSIC_EXTENSIONS: [&str; 6] = ["mp3", "wav", "ogg", "m4a", "flac", "opus"];
/// Silencios: lo más corto que se quita y el aire que se deja a cada lado (segundos).
const SILENCE_MIN: f64 = 0.45;
const SILENCE_PAD: f64 = 0.12;
const MAX_HISTORY: usize = 60;
/// Lo que guarda una plantilla del clip y del editor.
const TEMPLATE_EDIT: [&str; 4] = ["sub_size", "sub_pos", "title_size", "title_pos"];
const TEMPLATE_EDITOR: [&str; 6] = ["style", "upper", "words", "color", "font", "pop"];

type Status = Signal<Option<(bool, String)>>;
/// La onda que se midió aparte: (clip, puntos).
type WaveMail = Arc<Mutex<Option<(String, Vec<(f64, f64)>)>>>;
/// La búsqueda de la cara: cuánto va (0 a 1) y, al final, el camino o el error, con el clip.
type TrackMail = Arc<Mutex<(Option<f64>, Option<(String, Result<Vec<(f64, f64)>, String>)>)>>;

struct Shown {
    image: ImageData,
    blur: Option<ImageData>,
}

#[derive(Clone, Copy)]
struct ZoneDrag {
    kind: usize,
    grip: Grip,
    from: (f64, f64),
    old: Option<Zone>,
}

#[derive(Clone)]
pub(super) struct Editor {
    player: Rc<Player>,
    /// Sube cada vez que cambia una imagen: las imágenes no se comparan.
    pictures: Signal<u64>,
    shown: Rc<RefCell<Option<Shown>>>,
    still: Rc<RefCell<Option<ImageData>>>,
    preview: Rc<RefCell<Option<ImageData>>>,
    /// Después de sacar el cuadro para marcar zonas, adónde vuelve el video.
    still_back: Rc<Cell<Option<f64>>>,
    position: Signal<f64>,
    playing: Signal<bool>,
    as_result: Signal<bool>,
    trim: Signal<Option<(f64, f64)>>,
    grab: Rc<Cell<Option<TrimGrab>>>,
    cut_from: Signal<Option<f64>>,
    zone_kind: Signal<usize>,
    zone_live: Signal<Option<(usize, Zone)>>,
    zone_drag: Rc<Cell<Option<ZoneDrag>>>,
    pick: SelectController,
    style_pick: SelectController,
    language_pick: SelectController,
    model_pick: SelectController,
    preview_due: Rc<Cell<Option<Instant>>>,
    title: TextController,
    subs: TextController,
    texts: Signal<Value>,
    texts_dirty: Rc<Cell<bool>>,
    transcribing: Signal<bool>,
    status: Status,
    shortcuts: Rc<RefCell<Vec<u64>>>,
    effect_from: Signal<Option<f64>>,
    effect_pick: SelectController,
    font_pick: SelectController,
    color_pick: SelectController,
    note_text: TextController,
    note_place: Signal<usize>,
    note_length: Signal<usize>,
    /// El volumen del clip abierto, para dibujar su onda: (segundo, dB).
    wave: Signal<Vec<(f64, f64)>>,
    wave_mail: WaveMail,
    music_mail: Arc<Mutex<Option<(String, PathBuf)>>>,
    /// Lo editado antes de cada cambio, para deshacer: (clip, edición).
    history: Rc<RefCell<Vec<(String, Value)>>>,
    template_pick: SelectController,
    template_name: TextController,
    /// Lo que pasó con el último arreglo del panel Clip (los silencios).
    clip_note: Status,
    track_mail: TrackMail,
    /// Cuánto va la búsqueda de la cara (`None`: no se está buscando).
    tracking: Signal<Option<f64>>,
    track_note: Status,
}

impl Editor {
    pub(super) fn new() -> Self {
        Editor {
            player: Rc::new(Player::new()),
            pictures: Signal::new(0),
            shown: Rc::new(RefCell::new(None)),
            still: Rc::new(RefCell::new(None)),
            preview: Rc::new(RefCell::new(None)),
            still_back: Rc::new(Cell::new(None)),
            position: Signal::new(0.0),
            playing: Signal::new(false),
            as_result: Signal::new(true),
            trim: Signal::new(None),
            grab: Rc::new(Cell::new(None)),
            cut_from: Signal::new(None),
            zone_kind: Signal::new(0),
            zone_live: Signal::new(None),
            zone_drag: Rc::new(Cell::new(None)),
            pick: SelectController::new(0),
            style_pick: SelectController::new(0),
            language_pick: SelectController::new(0),
            model_pick: SelectController::new(0),
            preview_due: Rc::new(Cell::new(None)),
            title: TextController::default(),
            subs: TextController::default(),
            texts: Signal::new(json!({})),
            texts_dirty: Rc::new(Cell::new(false)),
            transcribing: Signal::new(false),
            status: Signal::new(None),
            shortcuts: Rc::new(RefCell::new(Vec::new())),
            effect_from: Signal::new(None),
            effect_pick: SelectController::new(0),
            font_pick: SelectController::new(0),
            color_pick: SelectController::new(0),
            note_text: TextController::default(),
            note_place: Signal::new(0),
            note_length: Signal::new(1),
            wave: Signal::new(Vec::new()),
            wave_mail: Arc::new(Mutex::new(None)),
            music_mail: Arc::new(Mutex::new(None)),
            history: Rc::new(RefCell::new(Vec::new())),
            template_pick: SelectController::new(0),
            template_name: TextController::default(),
            clip_note: Signal::new(None),
            track_mail: Arc::new(Mutex::new((None, None))),
            tracking: Signal::new(None),
            track_note: Signal::new(None),
        }
    }

    fn redraw(&self) {
        self.pictures.update(|n| *n += 1);
    }

    fn frame_size(&self) -> (i64, i64) {
        self.shown.borrow().as_ref().map_or(DEFAULT_FRAME, |s| (i64::from(s.image.width()), i64::from(s.image.height())))
    }
}

fn clock(t: f64) -> String {
    let t = t.max(0.0);
    format!("{}:{:04.1}", (t / 60.0) as i64, t % 60.0)
}

fn current(page: &ClipperPage) -> Option<Value> {
    let id = page.current.peek()?;
    page.engine.borrow().library.get(&id).cloned()
}

fn span(clip: &Value) -> (f64, f64, f64) {
    let duration = clip["duration"].as_f64().unwrap_or(0.0);
    let start = clip["edit"]["in"].as_f64().unwrap_or(0.0).clamp(0.0, duration);
    let end = clip["edit"]["out"].as_f64().filter(|o| *o > start).unwrap_or(duration).min(duration);
    (duration, start, end)
}

/// El recorte que se ve: el guardado o el que se está arrastrando.
fn range(page: &ClipperPage, clip: &Value) -> (f64, f64, f64) {
    let (duration, start, end) = span(clip);
    let (start, end) = page.editor.trim.get().unwrap_or((start, end));
    (duration, start, end)
}

fn cuts_of(clip: &Value) -> Vec<(f64, f64)> {
    clip["edit"]["cuts"].as_array().into_iter().flatten().filter_map(|c| Some((c[0].as_f64()?, c[1].as_f64()?))).collect()
}

fn zone_of(value: &Value) -> Option<Zone> {
    let list = value.as_array().filter(|l| l.len() == 4)?;
    Some([list[0].as_f64()?, list[1].as_f64()?, list[2].as_f64()?, list[3].as_f64()?])
}

fn words_of(edit: &Value) -> Vec<Word> {
    serde_json::from_value(edit["words"].clone()).unwrap_or_default()
}

fn subtitle_text(edit: &Value) -> String {
    edit["subs_text"].as_str().map_or_else(|| clip_subs::groups_text(&clip_subs::group_words(&words_of(edit))), str::to_string)
}

/// Cambia lo editado del clip abierto y lo guarda.
fn change_edit(page: &ClipperPage, action: impl FnOnce(&mut Value)) {
    let Some(id) = page.current.peek() else { return };
    let mut engine = page.engine.borrow_mut();
    let Some(clip) = engine.library.get(&id) else { return };
    let mut edit = clip["edit"].clone();
    if !edit.is_object() {
        edit = json!({});
    }
    let before = edit.clone();
    action(&mut edit);
    if edit == before {
        return;
    }
    let mut history = page.editor.history.borrow_mut();
    history.push((id.clone(), before));
    let extra = history.len().saturating_sub(MAX_HISTORY);
    history.drain(..extra);
    drop(history);
    engine.library.update(&id, "edit", edit);
    drop(engine);
    page.version.update(|v| *v += 1);
    schedule_preview(page);
}

fn schedule_preview(page: &ClipperPage) {
    page.editor.preview_due.set(Some(Instant::now() + PREVIEW_DELAY));
}

fn layout_of(page: &ClipperPage, clip: &Value) -> String {
    clip["edit"]["layout"].as_str().map(str::to_string).or_else(|| page.form.peek()["editor"]["layout"].as_str().map(str::to_string)).unwrap_or_else(|| "cam_top".to_string())
}

/// La zona guardada en el clip o, si nunca se tocó, la del canal.
fn saved_zone(page: &ClipperPage, clip: &Value, kind: usize) -> Option<Zone> {
    let key = ZONES[kind].0;
    if clip["edit"].get(key).is_some() {
        return zone_of(&clip["edit"][key]);
    }
    zone_of(&page.form.peek()["regions"][clip["source"].as_str().unwrap_or("")][key])
}

fn zone_at(page: &ClipperPage, clip: &Value, kind: usize) -> Option<Zone> {
    match page.editor.zone_live.get() {
        Some((live, zone)) if live == kind => Some(zone),
        _ => saved_zone(page, clip, kind),
    }
}

/// Sin cámara marcada no hay qué poner arriba: se ve el juego.
fn layout_args(page: &ClipperPage, clip: &Value) -> (String, Option<Zone>, Option<Zone>, Option<Zone>) {
    let layout = layout_of(page, clip);
    let (cam, game, crop) = (zone_at(page, clip, 0), zone_at(page, clip, 1), zone_at(page, clip, 2));
    if layout == "cam_top" && cam.is_none() {
        return ("crop".to_string(), None, game, None);
    }
    (layout, cam, game, crop)
}

/// Los textos que se escriben a mano, como están guardados en el clip.
fn load_texts(editor: &Editor, clip: &Value) {
    let edit = &clip["edit"];
    editor.title.set_value(edit["title"].as_str().unwrap_or("").to_string());
    editor.subs.set_value(subtitle_text(edit));
    editor.texts.set(json!({ "sub_size": edit["sub_size"], "sub_pos": edit["sub_pos"], "title_size": edit["title_size"], "title_pos": edit["title_pos"] }));
    editor.texts_dirty.set(false);
}

/// Al abrir un clip: carga sus textos y saca el cuadro para marcar las zonas.
pub(super) fn open(page: &ClipperPage, clip: &Value) {
    let editor = &page.editor;
    let (duration, start, _) = span(clip);
    editor.trim.set(None);
    editor.cut_from.set(None);
    editor.zone_live.set(None);
    editor.status.set(None);
    editor.clip_note.set(None);
    editor.track_note.set(None);
    editor.position.set(start);
    editor.effect_from.set(None);
    editor.history.borrow_mut().clear();
    load_texts(editor, clip);
    *editor.shown.borrow_mut() = None;
    *editor.still.borrow_mut() = None;
    *editor.preview.borrow_mut() = None;
    editor.redraw();
    let engine = page.engine.borrow();
    if let Some(index) = engine.library.clips.iter().position(|c| c["id"] == clip["id"]) {
        editor.pick.select(index);
    }
    let file = engine.library.file(clip);
    drop(engine);
    editor.wave.set(Vec::new());
    let (mail, id, path) = (editor.wave_mail.clone(), clip["id"].as_str().unwrap_or("").to_string(), file.clone());
    std::thread::spawn(move || {
        let points = hub::clip_audio::loudness_fine(&path);
        *mail.lock().unwrap() = Some((id, points));
    });
    editor.still_back.set(Some(start));
    editor.player.open(&file, start + f64::min(3.0, duration / 2.0));
    schedule_preview(page);
}

/// Llegó un cuadro del reproductor o cambió la posición.
pub(super) fn video_tick(page: &ClipperPage) {
    let editor = &page.editor;
    if let Some(frame) = editor.player.take_frame() {
        let is_blur = current(page).is_some_and(|clip| layout_of(page, &clip) == "blur");
        let blur = is_blur.then(|| blur_frame(&frame.rgba, frame.width, frame.height)).and_then(|(w, h, pixels)| ImageData::from_premultiplied_rgba(w, h, pixels).ok());
        if let Ok(image) = ImageData::from_premultiplied_rgba(frame.width, frame.height, frame.rgba) {
            if let Some(back) = editor.still_back.take() {
                *editor.still.borrow_mut() = Some(image.clone());
                editor.player.seek(back);
            }
            *editor.shown.borrow_mut() = Some(Shown { image, blur });
            editor.redraw();
        }
    }
    let at = editor.player.position();
    if (at - editor.position.peek()).abs() > 0.001 {
        editor.position.set(at);
    }
    let playing = editor.player.playing();
    if playing != editor.playing.peek() {
        editor.playing.set(playing);
    }
}

/// Guarda lo escrito y arma la vista previa, con un rato de espera entre cambio y cambio.
pub(super) fn tick(page: &ClipperPage, visible: bool) {
    flush(page);
    let editor = &page.editor;
    let wave = editor.wave_mail.lock().unwrap().take();
    if let Some((id, points)) = wave.filter(|(id, _)| page.current.peek().as_deref() == Some(id.as_str())) {
        let _ = id;
        editor.wave.set(points);
    }
    let (progress, found) = {
        let mut mail = editor.track_mail.lock().unwrap();
        (mail.0.take(), mail.1.take())
    };
    if let Some(share) = progress {
        if editor.tracking.peek().is_none_or(|old| share - old >= 0.02 || share >= 1.0) {
            editor.tracking.set(Some(share));
        }
    }
    if let Some((id, result)) = found {
        editor.tracking.set(None);
        let open = page.current.peek().as_deref() == Some(id.as_str());
        match result {
            Ok(track) if open => {
                let points = track.len();
                change_edit(page, |edit| {
                    edit["track"] = json!(track.iter().map(|(t, x)| [*t, *x]).collect::<Vec<_>>());
                    edit["follow"] = json!(true);
                });
                editor.track_note.set(Some((true, format!("○ Listo: el recorte sigue la cara ({points} puntos)."))));
            }
            Ok(_) => {}
            Err(error) => editor.track_note.set(Some((false, format!("× {error}")))),
        }
    }
    let music = editor.music_mail.lock().unwrap().take();
    if let Some((_, file)) = music.filter(|(id, _)| page.current.peek().as_deref() == Some(id.as_str())) {
        change_edit(page, |edit| {
            let volume = edit["music"]["volume"].as_f64().unwrap_or(0.25);
            edit["music"] = json!({ "file": file.display().to_string(), "volume": volume });
        });
    }
    if !visible || editor.preview_due.get().is_none_or(|due| Instant::now() < due) {
        return;
    }
    editor.preview_due.set(None);
    let Some(clip) = current(page) else { return };
    let Some(id) = clip["id"].as_str() else { return };
    let (_, start, end) = span(&clip);
    let Some(job) = page.engine.borrow().export_job(id, false) else { return };
    let _ = page.net.send(NetCommand::Clipper(Order::Preview { job: Box::new(job), at: editor.player.position().clamp(start, end) }));
}

fn flush(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(clip) = current(page) else { return };
    let title = editor.title.value().trim().to_string();
    if title != clip["edit"]["title"].as_str().unwrap_or("") {
        change_edit(page, |edit| edit["title"] = json!(title));
    }
    let typed = editor.subs.value();
    if typed != subtitle_text(&clip["edit"]) {
        change_edit(page, |edit| edit["subs_text"] = json!(typed));
    }
    if editor.texts_dirty.take() {
        let texts = editor.texts.peek();
        change_edit(page, |edit| {
            for key in ["sub_size", "sub_pos", "title_size", "title_pos"] {
                edit[key] = texts[key].clone();
            }
        });
    }
}

pub(super) fn on_event(page: &ClipperPage, event: &ClipEvent) {
    let editor = &page.editor;
    match event {
        ClipEvent::Preview { clip, path } if page.current.peek().as_deref() == Some(clip.as_str()) => {
            let image = path.as_deref().and_then(|p| image::open(p).ok()).map(|i| i.to_rgba8()).and_then(|i| ImageData::from_rgba(i.width(), i.height(), i.into_raw()).ok());
            *editor.preview.borrow_mut() = image;
            editor.redraw();
        }
        ClipEvent::Transcribed { clip, result } => {
            editor.transcribing.set(false);
            editor.status.set(Some(match result {
                Ok(words) if words.is_empty() => (false, "△ No se escuchó a nadie hablar.".to_string()),
                Ok(words) => (true, format!("○ {} palabras reconocidas.", words.len())),
                Err(e) => (false, format!("× {e}")),
            }));
            if let (Ok(words), true) = (result, page.current.peek().as_deref() == Some(clip.as_str())) {
                editor.subs.set_value(clip_subs::groups_text(&clip_subs::group_words(words)));
                schedule_preview(page);
            }
        }
        ClipEvent::Uploaded { video, .. } => editor.status.set(Some((true, format!("○ Subido: https://youtu.be/{video}")))),
        _ => {}
    }
}

fn toggle_play(page: &ClipperPage) {
    let editor = &page.editor;
    if editor.player.playing() {
        editor.player.pause();
        return;
    }
    let Some(clip) = current(page) else { return };
    let (duration, start, _) = span(&clip);
    let at = editor.player.position();
    editor.player.play(if at >= duration - 0.1 { start } else { at }, None, cuts_of(&clip));
}

fn play_range(page: &ClipperPage) {
    let Some(clip) = current(page) else { return };
    let (_, start, end) = span(&clip);
    page.editor.player.play(start, Some(end), cuts_of(&clip));
}

fn nudge(page: &ClipperPage, seconds: f64) {
    let Some(clip) = current(page) else { return };
    let at = (page.editor.player.position() + seconds).clamp(0.0, clip["duration"].as_f64().unwrap_or(0.0));
    page.editor.position.set(at);
    page.editor.player.seek(at);
}

fn step(page: &ClipperPage, frames: f64) {
    page.editor.player.pause();
    nudge(page, frames / 30.0);
}

fn save_range(page: &ClipperPage, start: f64, end: f64) {
    let (start, end) = ((start * 100.0).round() / 100.0, (end * 100.0).round() / 100.0);
    change_edit(page, |edit| {
        edit["in"] = json!(start);
        edit["out"] = json!(end);
    });
    page.from.set_value(start.to_string());
    page.to.set_value(end.to_string());
}

fn set_mark(page: &ClipperPage, is_in: bool) {
    let Some(clip) = current(page) else { return };
    let (_, start, end) = span(&clip);
    let at = page.editor.player.position();
    let (grab, t) = (if is_in { TrimGrab::In } else { TrimGrab::Out }, at);
    let (start, end) = trim_drag(grab, t, start, end);
    save_range(page, start, end);
}

/// Primer toque: dónde empieza el tramo a quitar. Segundo: dónde termina.
fn mark_cut(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(clip) = current(page) else { return };
    let at = editor.player.position();
    let Some(from) = editor.cut_from.peek() else {
        editor.cut_from.set(Some(at));
        return;
    };
    editor.cut_from.set(None);
    let (a, b) = (from.min(at), from.max(at));
    let (_, start, end) = span(&clip);
    let mut list = clip["edit"]["cuts"].as_array().cloned().unwrap_or_default();
    list.push(json!([(a * 100.0).round() / 100.0, (b * 100.0).round() / 100.0]));
    let cuts = clean_cuts(&list, start, end);
    change_edit(page, |edit| edit["cuts"] = json!(cuts.iter().map(|(a, b)| [*a, *b]).collect::<Vec<_>>()));
}

/// Quita solos los silencios entre frases (cortes rápidos), sumados a los tramos que ya había.
fn remove_silences(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(clip) = current(page) else { return };
    let wave = editor.wave.peek();
    if wave.is_empty() {
        editor.clip_note.set(Some((false, "△ Todavía se está midiendo el audio. Probá en un ratito.".to_string())));
        return;
    }
    let (_, start, end) = span(&clip);
    let found = hub::clip_track::silences(&wave, start, end, SILENCE_MIN, SILENCE_PAD);
    if found.is_empty() {
        editor.clip_note.set(Some((false, "△ No se encontraron silencios para quitar.".to_string())));
        return;
    }
    let seconds: f64 = found.iter().map(|(a, b)| b - a).sum();
    let mut list = clip["edit"]["cuts"].as_array().cloned().unwrap_or_default();
    list.extend(found.iter().map(|(a, b)| json!([a, b])));
    let cuts = clean_cuts(&list, start, end);
    change_edit(page, |edit| edit["cuts"] = json!(cuts.iter().map(|(a, b)| [*a, *b]).collect::<Vec<_>>()));
    editor.clip_note.set(Some((true, format!("○ Se quitaron {} silencios ({:.1} s). Ctrl+Z para volver.", found.len(), seconds))));
}

/// Busca la cara en todo el clip, aparte, para que el recorte la siga.
fn find_face(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(clip) = current(page) else { return };
    if editor.tracking.peek().is_some() {
        return;
    }
    let (duration, _, _) = span(&clip);
    let path = page.engine.borrow().library.file(&clip);
    let (mail, id) = (editor.track_mail.clone(), clip["id"].as_str().unwrap_or("").to_string());
    editor.tracking.set(Some(0.0));
    editor.track_note.set(None);
    std::thread::spawn(move || {
        let progress = |share: f64| mail.lock().unwrap().0 = Some(share);
        let result = hub::clip_track::face_track(&path, 0.0, duration, &progress);
        mail.lock().unwrap().1 = Some((id, result));
    });
}

fn toggle_follow(page: &ClipperPage, clip: &Value) {
    let on = clip["edit"]["follow"] == true;
    if !on && clip["edit"]["track"].as_array().is_none_or(Vec::is_empty) {
        find_face(page);
        return;
    }
    change_edit(page, |edit| edit["follow"] = json!(!on));
}

/// El camino de la cara del clip, si el recorte la sigue.
fn follow_of(page: &ClipperPage, clip: &Value) -> Vec<(f64, f64)> {
    if layout_args(page, clip).0 != "crop" || clip["edit"]["follow"] != true {
        return Vec::new();
    }
    hub::clipper::track_of(&clip["edit"]["track"])
}

fn clear_cuts(page: &ClipperPage) {
    page.editor.cut_from.set(None);
    change_edit(page, |edit| edit["cuts"] = json!([]));
}

/// Primer toque: dónde empieza el efecto elegido. Segundo: dónde termina. Pisa los del mismo tipo.
fn mark_effect(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(clip) = current(page) else { return };
    let at = editor.player.position();
    let Some(from) = editor.effect_from.peek() else {
        editor.effect_from.set(Some(at));
        return;
    };
    editor.effect_from.set(None);
    let (s, e) = (from.min(at), from.max(at));
    if e - s < 0.2 {
        return;
    }
    let (list, value, _) = EFFECTS[editor.effect_pick.peek_selected().min(EFFECTS.len() - 1)];
    let (duration, _, _) = span(&clip);
    change_edit(page, |edit| {
        let mut ranges: Vec<Value> = edit[list].as_array().cloned().unwrap_or_default();
        ranges.retain(|r| r["e"].as_f64().unwrap_or(0.0) <= s || r["s"].as_f64().unwrap_or(0.0) >= e);
        ranges.push(json!({ "s": (s * 100.0).round() / 100.0, "e": (e * 100.0).round() / 100.0, "v": value }));
        let clean = clean_ranges(&json!(ranges), 0.0, duration, if list == "zooms" { 1.0 } else { 0.5 }, if list == "zooms" { 3.0 } else { 2.0 });
        edit[list] = json!(clean.iter().map(|(s, e, v)| json!({ "s": s, "e": e, "v": v })).collect::<Vec<_>>());
    });
}

fn clear_effects(page: &ClipperPage) {
    page.editor.effect_from.set(None);
    change_edit(page, |edit| {
        edit["zooms"] = json!([]);
        edit["speeds"] = json!([]);
    });
}

fn ranges_of(clip: &Value, list: &str) -> Vec<Segment> {
    let (duration, _, _) = span(clip);
    clean_ranges(&clip["edit"][list], 0.0, duration, if list == "zooms" { 1.0 } else { 0.5 }, if list == "zooms" { 3.0 } else { 2.0 })
}

fn notes_of(clip: &Value) -> Vec<Note> {
    clip_subs::notes(&json!({ "notes": clip["edit"]["notes"] }))
}

/// Un texto que aparece desde donde está el video, por unos segundos.
fn add_note(page: &ClipperPage) {
    let editor = &page.editor;
    let text = editor.note_text.value().trim().to_string();
    let Some(clip) = current(page) else { return };
    if text.is_empty() {
        editor.status.set(Some((false, "× Escribí el texto que querés que aparezca.".to_string())));
        return;
    }
    let (duration, _, _) = span(&clip);
    let at = editor.player.position();
    let length = NOTE_LENGTHS[editor.note_length.peek().min(NOTE_LENGTHS.len() - 1)].0;
    let place = NOTE_PLACES[editor.note_place.peek().min(NOTE_PLACES.len() - 1)].0;
    change_edit(page, |edit| {
        let mut notes = edit["notes"].as_array().cloned().unwrap_or_default();
        notes.push(json!({ "s": (at * 100.0).round() / 100.0, "e": ((at + length).min(duration) * 100.0).round() / 100.0, "text": text, "place": place }));
        notes.sort_by(|a, b| a["s"].as_f64().unwrap_or(0.0).total_cmp(&b["s"].as_f64().unwrap_or(0.0)));
        edit["notes"] = json!(notes);
    });
    editor.note_text.set_value(String::new());
}

fn remove_note(page: &ClipperPage, index: usize) {
    change_edit(page, |edit| {
        if let Some(notes) = edit["notes"].as_array_mut() {
            if index < notes.len() {
                notes.remove(index);
            }
        }
    });
}

/// Vuelve atrás el último cambio del clip abierto.
fn undo(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(id) = page.current.peek() else { return };
    let previous = {
        let mut history = editor.history.borrow_mut();
        let at = history.iter().rposition(|(clip, _)| *clip == id);
        at.map(|i| history.remove(i).1)
    };
    let Some(previous) = previous else {
        editor.status.set(Some((false, "△ No hay nada para deshacer.".to_string())));
        return;
    };
    page.engine.borrow_mut().library.update(&id, "edit", previous);
    editor.cut_from.set(None);
    editor.effect_from.set(None);
    if let Some(clip) = current(page) {
        load_texts(editor, &clip);
        let (_, start, end) = span(&clip);
        page.from.set_value(start.to_string());
        page.to.set_value(end.to_string());
    }
    page.version.update(|v| *v += 1);
    schedule_preview(page);
}

fn go_to_mark(page: &ClipperPage, is_in: bool) {
    let Some(clip) = current(page) else { return };
    let (_, start, end) = span(&clip);
    seek_to(page, if is_in { start } else { end });
}

fn pick_music(page: &ClipperPage) {
    let Some(id) = page.current.peek() else { return };
    let mail = page.editor.music_mail.clone();
    std::thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new().set_title("Música de fondo").add_filter("Audio", &MUSIC_EXTENSIONS).pick_file() {
            *mail.lock().unwrap() = Some((id, path));
        }
    });
}

/// Guarda cómo se ve este clip (formato, textos, subtítulos y música) para usarlo en otros.
fn save_template(page: &ClipperPage, clip: &Value) {
    let name = page.editor.template_name.value().trim().to_string();
    if name.is_empty() {
        page.editor.status.set(Some((false, "× Poné un nombre para la plantilla.".to_string())));
        return;
    }
    flush(page);
    let edit = &clip["edit"];
    let editor = &page.form.peek()["editor"];
    let template = json!({
        "name": name,
        "layout": layout_of(page, clip),
        "edit": TEMPLATE_EDIT.iter().map(|k| (k.to_string(), edit[*k].clone())).collect::<serde_json::Map<_, _>>(),
        "editor": TEMPLATE_EDITOR.iter().map(|k| (k.to_string(), editor[*k].clone())).collect::<serde_json::Map<_, _>>(),
        "music": edit["music"],
    });
    let mut list = page.form.peek()["templates"].as_array().cloned().unwrap_or_default();
    match list.iter().position(|t| t["name"] == name.as_str()) {
        Some(i) => list[i] = template,
        None => list.push(template),
    }
    page.form.set("templates", json!(list));
    page.editor.template_name.set_value(String::new());
    page.editor.status.set(Some((true, format!("○ Plantilla «{name}» guardada."))));
}

fn apply_template(page: &ClipperPage, template: &Value) {
    for key in TEMPLATE_EDITOR {
        if !template["editor"][key].is_null() {
            page.form.set_in("editor", key, template["editor"][key].clone());
        }
    }
    let layout = template["layout"].as_str().unwrap_or("cam_top").to_string();
    if let Some(index) = LAYOUTS.iter().position(|(k, _)| *k == layout) {
        page.layout.select(index);
    }
    change_edit(page, |edit| {
        edit["layout"] = json!(layout);
        for key in TEMPLATE_EDIT {
            edit[key] = template["edit"][key].clone();
        }
        if template["music"].is_object() {
            edit["music"] = template["music"].clone();
        }
    });
    if let Some(clip) = current(page) {
        load_texts(&page.editor, &clip);
    }
    page.editor.status.set(Some((true, format!("○ Plantilla «{}» aplicada.", template["name"].as_str().unwrap_or("")))));
}

/// Los atajos valen solo con el Editor a la vista, y nunca mientras se escribe.
pub(super) fn sync_shortcuts(page: &ClipperPage, visible: bool, window: Option<&WindowHandle>) {
    let editor = &page.editor;
    let mut ids = editor.shortcuts.borrow_mut();
    if !visible {
        if !ids.is_empty() {
            editor.player.pause();
            if let Some(window) = window {
                ids.iter().for_each(|id| {
                    window.remove_shortcut(*id);
                });
            }
            ids.clear();
        }
        return;
    }
    let Some(window) = window.filter(|_| ids.is_empty()) else { return };
    let shift = Modifiers { shift: true, ..Modifiers::default() };
    let ctrl = Modifiers { ctrl: true, ..Modifiers::default() };
    let keys: [(Key, Modifiers, fn(&ClipperPage)); 15] = [
        (Key::Char('j'), Modifiers::default(), |p| nudge(p, -5.0)),
        (Key::Char('k'), Modifiers::default(), |p| p.editor.player.pause()),
        (Key::Char('l'), Modifiers::default(), |p| nudge(p, 5.0)),
        (Key::Home, Modifiers::default(), |p| go_to_mark(p, true)),
        (Key::End, Modifiers::default(), |p| go_to_mark(p, false)),
        (Key::Char('z'), Modifiers::default(), mark_effect),
        (Key::Char('z'), ctrl, undo),
        (Key::Char(' '), Modifiers::default(), toggle_play),
        (Key::Left, Modifiers::default(), |p| nudge(p, -1.0)),
        (Key::Right, Modifiers::default(), |p| nudge(p, 1.0)),
        (Key::Left, shift, |p| step(p, -1.0)),
        (Key::Right, shift, |p| step(p, 1.0)),
        (Key::Char('i'), Modifiers::default(), |p| set_mark(p, true)),
        (Key::Char('o'), Modifiers::default(), |p| set_mark(p, false)),
        (Key::Char('x'), Modifiers::default(), mark_cut),
    ];
    for (key, modifiers, action) in keys {
        let owner = page.clone();
        ids.extend(window.register_shortcut(Shortcut::new(key, modifiers), ShortcutScope::WithoutTextInput, move || {
            if owner.current.peek().is_some() {
                action(&owner);
            }
        }));
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect { x, y, width, height }
}

fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn full_width(height: f32) -> Style {
    Style { size: LayoutSize { width: Dim::Percent(1.0), height: Dim::Length(height) }, flex_shrink: 0.0, ..Default::default() }
}

/// Lo más grande que entra con esa forma, centrado.
fn fit(width: f32, height: f32, content_w: f32, content_h: f32) -> Rect {
    let scale = (width / content_w.max(1.0)).min(height / content_h.max(1.0));
    let (w, h) = (content_w * scale, content_h * scale);
    rect((width - w) / 2.0, (height - h) / 2.0, w, h)
}

/// Los subtítulos y el título, para dibujarlos sobre el video.
struct Overlay {
    title: String,
    groups: Vec<Group>,
    style: String,
    upper: bool,
    opts: Value,
    hot: Color,
    notes: Vec<Note>,
    chat: Vec<clip_subs::ChatLine>,
    chat_top: bool,
}

fn overlay_of(page: &ClipperPage, clip: &Value) -> Overlay {
    let editor = &page.editor;
    let form = page.form.peek();
    let wanted = clip["edit"]["subs"].as_bool().or(form["editor"]["subs"].as_bool()).unwrap_or(true);
    let words = words_of(&clip["edit"]);
    let mut groups = if wanted { clip_subs::group_words_max(&words, clip_subs::words_per_line(&form["editor"])) } else { Vec::new() };
    let typed = editor.subs.value();
    if !groups.is_empty() && !typed.trim().is_empty() {
        groups = clip_subs::apply_text(&groups, &typed);
    }
    let color = clip_subs::highlight(&form["editor"]);
    Overlay {
        title: editor.title.value().trim().to_string(),
        groups,
        style: form["editor"]["style"].as_str().unwrap_or("karaoke").to_string(),
        upper: form["editor"]["upper"].as_bool().unwrap_or(false),
        opts: editor.texts.get(),
        hot: Color::rgb(color.3, color.4, color.5),
        notes: notes_of(clip),
        chat: if clip["edit"]["chat_overlay"] == true { clip_subs::chat_of(&json!({ "chat": clip["chat"] })) } else { Vec::new() },
        chat_top: form["editor"]["chat_place"] == "top",
    }
}

/// Líneas centradas de palabras: con borde negro o sobre una caja. Es una aproximación a lo que
/// después quema ffmpeg (la vista previa de Exportar es la exacta).
#[allow(clippy::too_many_arguments)]
fn draw_block(canvas: &mut CanvasPaint<'_>, area: Rect, words: &[(String, bool)], px: f32, edge: f32, boxed: bool, top: Option<f32>, bottom: f32, hot_color: Color) {
    let size = (px * 0.71).max(5.0);
    let (char_width, space, line_height) = (size * 0.62, size * 0.32, size * 1.3);
    let width_of = |text: &str| text.chars().count() as f32 * char_width;
    let limit = area.width * 0.9;
    let mut lines: Vec<(Vec<&(String, bool)>, f32)> = Vec::new();
    for word in words {
        let extra = width_of(&word.0);
        match lines.last_mut() {
            Some((line, used)) if *used + space + extra <= limit => {
                line.push(word);
                *used += space + extra;
            }
            _ => lines.push((vec![word], extra)),
        }
    }
    let mut y = top.unwrap_or(bottom - line_height * lines.len() as f32);
    let edge = edge.clamp(1.0, 4.0);
    for (line, width) in lines {
        let mut x = area.x + (area.width - width) / 2.0;
        if boxed {
            canvas.fill_rect(rect(x - edge * 2.0, y, width + edge * 4.0, line_height), VIDEO_EDGE, 0.0);
        }
        for (text, hot) in line.iter().map(|w| (&w.0, w.1)) {
            let box_at = |dx: f32, dy: f32| rect(x + dx, y + dy, width_of(text) + size, line_height);
            if !boxed {
                for (dx, dy) in [(-edge, 0.0), (edge, 0.0), (0.0, -edge), (0.0, edge), (-edge, -edge), (edge, -edge), (-edge, edge), (edge, edge)] {
                    canvas.fill_text(box_at(dx, dy), text, VIDEO_EDGE, size, TextAlign::Start);
                }
            }
            canvas.fill_text(box_at(0.0, 0.0), text, if hot { hot_color } else { VIDEO_TEXT }, size, TextAlign::Start);
            x += width_of(text) + space;
        }
        y += line_height;
    }
}

fn draw_texts(canvas: &mut CanvasPaint<'_>, area: Rect, output: (f64, f64), overlay: &Overlay, t: f64) {
    let group = overlay.groups.iter().find(|g| g.s <= t && t < g.e);
    let notes: Vec<&Note> = overlay.notes.iter().filter(|n| n.s <= t && t < n.e).collect();
    let timed: Vec<(f64, &clip_subs::ChatLine)> = overlay.chat.iter().map(|c| (c.t, c)).collect();
    let chat = clip_subs::chat_visible(&timed, t);
    if overlay.title.is_empty() && group.is_none() && notes.is_empty() && chat.is_empty() {
        return;
    }
    let metrics = clip_subs::text_layout(output.0 as i64, output.1 as i64, &overlay.opts, &overlay.style);
    let scale = area.height / output.1 as f32;
    if !chat.is_empty() {
        let px = (clip_subs::chat_size(&metrics) as f32 * scale).max(6.0);
        let row = px * 1.45;
        let first = if overlay.chat_top {
            area.y + (metrics.title_margin + if overlay.title.is_empty() { 0 } else { metrics.title_size * 2 }) as f32 * scale
        } else {
            area.y + area.height - (metrics.margin_v + metrics.size * 2) as f32 * scale - row * chat.len() as f32
        };
        let back = Color::rgba(0, 0, 0, 140);
        for (index, &i) in chat.iter().enumerate() {
            let line = timed[i].1;
            let y = first + row * index as f32;
            let name = if line.user.is_empty() { String::new() } else { format!("{}: ", line.user) };
            let width = (name.chars().count() + line.text.chars().count()) as f32 * px * 0.56 + px;
            let x = area.x + 40.0 * scale;
            canvas.fill_rect(rect(x, y, width.min(area.width - 80.0 * scale), row - 1.0), back, 0.0);
            let name_width = name.chars().count() as f32 * px * 0.56;
            canvas.fill_text(rect(x + px * 0.5, y, name_width + px, row), &name, ass_color(clip_subs::name_color(&line.user)), px, TextAlign::Start);
            canvas.fill_text(rect(x + px * 0.5 + name_width, y, area.width, row), &line.text, VIDEO_WHITE, px, TextAlign::Start);
        }
    }
    if !overlay.title.is_empty() {
        let words: Vec<(String, bool)> = overlay.title.split_whitespace().map(|w| (w.to_string(), false)).collect();
        draw_block(canvas, area, &words, metrics.title_size as f32 * scale, metrics.title_outline as f32 * scale, true, Some(area.y + metrics.title_margin as f32 * scale), 0.0, VIDEO_HOT);
    }
    for note in notes {
        let text = if overlay.upper { note.text.to_uppercase() } else { note.text.clone() };
        let words: Vec<(String, bool)> = text.split_whitespace().map(|w| (w.to_string(), false)).collect();
        let px = metrics.title_size as f32 * scale;
        let top = match note.place.as_str() {
            "middle" => area.y + area.height / 2.0 - px * 0.6,
            "bottom" => area.y + area.height - (metrics.margin_v + metrics.size * 3) as f32 * scale,
            _ => area.y + (metrics.title_margin + if overlay.title.is_empty() { 0 } else { metrics.title_size * 2 }) as f32 * scale,
        };
        draw_block(canvas, area, &words, px, metrics.title_outline as f32 * scale, true, Some(top), 0.0, VIDEO_HOT);
    }
    if let Some(group) = group {
        let hot = if overlay.style == "karaoke" { group.words.iter().enumerate().rfind(|(i, w)| *i == 0 || w.s <= t).map(|(i, _)| i) } else { None };
        let words: Vec<(String, bool)> = group.words.iter().enumerate().map(|(i, w)| (if overlay.upper { w.w.to_uppercase() } else { w.w.clone() }, Some(i) == hot)).collect();
        draw_block(canvas, area, &words, metrics.size as f32 * scale, metrics.outline as f32 * scale, overlay.style == "box", None, area.y + area.height - metrics.margin_v as f32 * scale, overlay.hot);
    }
}

/// Un color de ASS (`&H00BBGGRR&`) para dibujarlo igual en la vista previa.
fn ass_color(code: &str) -> Color {
    let hex = code.trim_matches(|c| c == '&' || c == 'H');
    let value = u32::from_str_radix(hex, 16).unwrap_or(0x00FF_FFFF);
    Color::rgb((value & 0xFF) as u8, (value >> 8 & 0xFF) as u8, (value >> 16 & 0xFF) as u8)
}

/// Dibuja un pedazo del cuadro estirado sobre su lugar en la salida.
fn draw_part(canvas: &mut CanvasPaint<'_>, image: &ImageData, source: (f64, f64, f64, f64), place: Rect) {
    let (scale_x, scale_y) = (place.width / source.2.max(1.0) as f32, place.height / source.3.max(1.0) as f32);
    let whole = rect(place.x - source.0 as f32 * scale_x, place.y - source.1 as f32 * scale_y, image.width() as f32 * scale_x, image.height() as f32 * scale_y);
    canvas.clipped(place, |c| c.draw_image(whole, image.image()));
}

fn video_view(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let _ = editor.pictures.get();
    let as_result = editor.as_result.get();
    let (layout, cam, game, crop) = layout_args(page, clip);
    let tall = as_result && layout != "original";
    let shown = editor.shown.clone();
    let overlay = overlay_of(page, clip);
    let t = editor.position.get();
    let zoom = if as_result { zoom_at(&ranges_of(clip, "zooms"), t) as f32 } else { 1.0 };
    let face = hub::clip_track::track_at(&follow_of(page, clip), t);
    let draw = move |c: &mut CanvasPaint<'_>| {
        c.fill_rect(rect(0.0, 0.0, c.width, c.height), pal().preview_bg, 0.0);
        let shown = shown.borrow();
        let Some(shown) = shown.as_ref() else {
            c.fill_text(rect(0.0, c.height / 2.0 - 10.0, c.width, 20.0), "Cargando el video…", pal().console_ink, 13.0, TextAlign::Center);
            return;
        };
        let (w, h) = (i64::from(shown.image.width()), i64::from(shown.image.height()));
        // Siguiendo la cara: todo el alto, centrado donde está la cara en este momento
        let crop = match face {
            Some(x) => {
                let width = (h as f64 * 9.0 / 16.0 / w.max(1) as f64).min(1.0);
                Some([(x - width / 2.0).clamp(0.0, 1.0 - width), 0.0, width, 1.0])
            }
            None => crop,
        };
        let parts = if as_result { layout_parts(&layout, w, h, cam, game, crop) } else { Parts { width: w as f64, height: h as f64, parts: vec![((0.0, 0.0, w as f64, h as f64), (0.0, 0.0, w as f64, h as f64))], blur: false } };
        let area = fit(c.width, c.height, parts.width as f32, parts.height as f32);
        // Con zoom, todo el cuadro se agranda desde el centro (los textos no)
        let zoomed = rect(area.x - area.width * (zoom - 1.0) / 2.0, area.y - area.height * (zoom - 1.0) / 2.0, area.width * zoom, area.height * zoom);
        let scale = zoomed.width / parts.width as f32;
        c.clipped(area, |c| {
            if let Some(blur) = shown.blur.as_ref().filter(|_| parts.blur) {
                c.draw_image(zoomed, blur.image());
            }
            for (source, dest) in &parts.parts {
                let place = rect(zoomed.x + dest.0 as f32 * scale, zoomed.y + dest.1 as f32 * scale, dest.2 as f32 * scale, dest.3 as f32 * scale);
                draw_part(c, &shown.image, *source, place);
            }
            if as_result {
                draw_texts(c, area, (parts.width, parts.height), &overlay, t);
            }
        });
    };
    Box::new(RawCanvas::new(full_width(if tall { 340.0 } else { 240.0 }), draw))
}

fn track_x(t: f64, duration: f64, width: f32) -> f32 {
    HANDLE + (t / duration.max(0.01)) as f32 * (width - 2.0 * HANDLE - 1.0)
}

fn track_t(x: f32, duration: f64, width: f32) -> f64 {
    (f64::from((x - HANDLE) / (width - 2.0 * HANDLE - 1.0).max(1.0)) * duration).clamp(0.0, duration)
}

fn trim_bar(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let (duration, start, end) = range(page, clip);
    let cuts = cuts_of(clip);
    let marks: Vec<f64> = clip["chat"].as_array().into_iter().flatten().filter_map(|c| c["t"].as_f64()).collect();
    let (head, marking) = (editor.position.get(), editor.cut_from.get());
    let (zooms, speeds, effect_from, wave) = (ranges_of(clip, "zooms"), ranges_of(clip, "speeds"), editor.effect_from.get(), editor.wave.get());
    let length = total(&segments(start, end, &clean_cuts(&clip["edit"]["cuts"].as_array().cloned().unwrap_or_default(), start, end), &speeds));
    let draw = move |c: &mut CanvasPaint<'_>| {
        let width = c.width;
        let x = |t: f64| track_x(t, duration, width);
        let track = rect(HANDLE, 16.0, width - 2.0 * HANDLE - 1.0, TRIM_HEIGHT - 34.0);
        let bottom = track.y + track.height;
        c.fill_rect(track, pal().field, 0.0);
        c.fill_rect(rect(x(start), track.y, x(end) - x(start), track.height), pal().select_bg, 0.0);
        // La onda del audio: más alta, más fuerte (de −50 a −5 dB)
        for (t, db) in &wave {
            let share = ((db + 50.0) / 45.0).clamp(0.0, 1.0) as f32;
            // En píxeles enteros: tiny-skia falla con rectángulos de menos de un píxel
            let height = (share * (track.height - 2.0)).round();
            if height >= 1.0 {
                c.fill_rect(rect(x(*t).round(), bottom - 1.0 - height, 1.0, height), pal().ruled, 0.0);
            }
        }
        for (s, e, _) in &zooms {
            c.fill_rect(rect(x(*s), track.y, x(*e) - x(*s), 3.0), pal().shu, 0.0);
        }
        for (s, e, _) in &speeds {
            c.fill_rect(rect(x(*s), bottom - 3.0, x(*e) - x(*s), 3.0), pal().ai, 0.0);
        }
        if let Some(from) = effect_from {
            c.stroke_line(point(x(from), track.y), point(x(from), bottom), pal().shu, 1.0);
        }
        for (a, b) in &cuts {
            let (left, right) = (x(*a), x(*b));
            c.fill_rect(rect(left, track.y, right - left, track.height), pal().field, 0.0);
            let mut stripe = left;
            while stripe < right {
                c.stroke_line(point(stripe.min(right), bottom), point((stripe + track.height).min(right), track.y), pal().ink_3, 1.0);
                stripe += 6.0;
            }
        }
        if let Some(from) = marking {
            c.stroke_line(point(x(from), track.y), point(x(from), bottom), pal().ink_2, 1.0);
        }
        let every = if duration <= 90.0 { 5.0 } else { 10.0 };
        let mut tick = every;
        while tick < duration {
            c.stroke_line(point(x(tick), bottom - 5.0), point(x(tick), bottom), pal().ruled, 1.0);
            tick += every;
        }
        for mark in &marks {
            c.stroke_line(point(x(*mark), track.y + 3.0), point(x(*mark), track.y + 9.0), pal().ai, 1.0);
        }
        for t in [start, end] {
            c.fill_rect(rect(x(t) - HANDLE / 2.0, track.y - 4.0, HANDLE, track.height + 8.0), pal().shu, 0.0);
        }
        let at = x(head);
        c.stroke_line(point(at, track.y - 8.0), point(at, bottom + 2.0), pal().ink, 2.0);
        c.fill_rect(rect(at - 4.0, 2.0, 8.0, 6.0), pal().ink, 0.0);
        let texts = rect(0.0, bottom + 4.0, width, 14.0);
        c.fill_text(texts, &format!("Entrada {}", clock(start)), pal().ink_2, 11.0, TextAlign::Start);
        c.fill_text(texts, &format!("Dura {}", clock(length)), pal().ink_2, 11.0, TextAlign::Center);
        c.fill_text(texts, &format!("Salida {}", clock(end)), pal().ink_2, 11.0, TextAlign::End);
    };
    let press = page.clone();
    let hold = page.clone();
    let release = page.clone();
    let canvas = RawCanvas::new(full_width(TRIM_HEIGHT), draw)
        .on_drag_start(move |p, r| {
            let Some(clip) = current(&press) else { return };
            let (duration, start, end) = span(&clip);
            let grab = trim_grab(f64::from(p.x), f64::from(track_x(start, duration, r.width)), f64::from(track_x(end, duration, r.width)));
            press.editor.grab.set(Some(grab));
            if grab == TrimGrab::Head {
                seek_to(&press, track_t(p.x, duration, r.width));
            }
        })
        .on_drag(move |p, r| {
            let Some(clip) = current(&hold) else { return };
            let Some(grab) = hold.editor.grab.get() else { return };
            let (duration, start, end) = span(&clip);
            let (start, end) = hold.editor.trim.peek().unwrap_or((start, end));
            let t = track_t(p.x, duration, r.width);
            match grab {
                TrimGrab::Head => seek_to(&hold, t),
                TrimGrab::In | TrimGrab::Out => {
                    let (start, end) = trim_drag(grab, t, start, end);
                    hold.editor.trim.set(Some((start, end)));
                    seek_to(&hold, if grab == TrimGrab::In { start } else { end });
                }
            }
        })
        .on_drag_end(move || {
            release.editor.grab.set(None);
            if let Some((start, end)) = release.editor.trim.peek() {
                save_range(&release, start, end);
                release.editor.trim.set(None);
            }
        });
    Box::new(canvas)
}

fn seek_to(page: &ClipperPage, at: f64) {
    page.editor.position.set(at);
    page.editor.player.seek(at);
}

fn clip_panel(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let view = editor.as_result.clone();
    let shows = segmented(&["Cómo va a salir", "Como se grabó"], usize::from(!editor.as_result.get()), move |i| view.set(i == 0));
    let (back, play, forward, set_in, set_out, trim) = (page.clone(), page.clone(), page.clone(), page.clone(), page.clone(), page.clone());
    let controls = line(
        6.0,
        vec![
            small_button("−1 s", Kind::Normal, move || nudge(&back, -1.0)),
            button(if editor.playing.get() { "Pausa" } else { "Reproducir" }, Kind::Normal, move || toggle_play(&play)),
            small_button("+1 s", Kind::Normal, move || nudge(&forward, 1.0)),
            small_button("Entrada", Kind::Normal, move || set_mark(&set_in, true)),
            small_button("Salida", Kind::Normal, move || set_mark(&set_out, false)),
            small_button("Ver recorte", Kind::Normal, move || play_range(&trim)),
        ],
    );
    let (cut, uncut) = (page.clone(), page.clone());
    let marking = editor.cut_from.get().is_some();
    let quiet = page.clone();
    let cuts = vec![small_button(if marking { "…hasta acá" } else { "Quitar un tramo desde acá" }, Kind::Normal, move || mark_cut(&cut)), small_button("Quitar silencios", Kind::Normal, move || remove_silences(&quiet))];
    let back = page.clone();
    let mut undos = vec![small_button("Deshacer", Kind::Ghost, move || undo(&back))];
    if marking || !cuts_of(clip).is_empty() {
        undos.push(small_button("Volver a poner lo quitado", Kind::Ghost, move || clear_cuts(&uncut)));
    }
    let names: Vec<String> = EFFECTS.iter().map(|(_, _, n)| n.to_string()).collect();
    let effecting = editor.effect_from.get().is_some();
    let (mark, clear) = (page.clone(), page.clone());
    let mut effects = vec![select(&names, &editor.effect_pick, |_| {}), small_button(if effecting { "…hasta acá" } else { "Efecto desde acá" }, Kind::Normal, move || mark_effect(&mark))];
    if effecting || !ranges_of(clip, "zooms").is_empty() || !ranges_of(clip, "speeds").is_empty() {
        effects.push(small_button("Quitar efectos", Kind::Ghost, move || clear_effects(&clear)));
    }
    let clip_note = editor.clip_note.get();
    panel(
        "Clip",
        vec![
            clip_select(page),
            line(0.0, vec![shows]),
            controls,
            video_view(page, clip),
            trim_bar(page, clip),
            line(6.0, cuts),
            line(6.0, undos),
            clip_note.map_or_else(|| line(0.0, Vec::new()), |(ok, text)| status_text(ok, text)),
            line(6.0, effects),
            note("Arrastrá las manijas bermellón para recortar. Debajo se ve la onda del audio; arriba, en bermellón, los zooms y abajo, en azul, los cambios de velocidad (al reproducir acá la velocidad no cambia: se ve al exportar). Teclas: Espacio reproduce, J y L saltan 5 s, K pausa, ← → mueven 1 s (con Mayús, un cuadro), I y O marcan entrada y salida, Inicio y Fin van a ellas, X quita un tramo, Z marca un efecto y Ctrl+Z deshace."),
        ],
    )
}

fn clip_select(page: &ClipperPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let names: Vec<String> = engine.library.clips.iter().map(|c| format!("{}  ({})", clip_title(c), local_time(c["t"].as_f64().unwrap_or(0.0), "%d/%m %H:%M"))).collect();
    let ids: Vec<String> = engine.library.clips.iter().filter_map(|c| c["id"].as_str().map(str::to_string)).collect();
    drop(engine);
    let owner = page.clone();
    let list = select(&names, &page.editor.pick, move |index| {
        if let Some(id) = ids.get(index) {
            owner.open_clip(id);
        }
    });
    line(0.0, vec![list])
}

/// Las zonas que usa este formato, con su número.
fn active_kinds(layout: &str) -> Vec<usize> {
    zone_kinds(layout).iter().filter_map(|key| ZONES.iter().position(|(k, _)| k == key)).collect()
}

fn picker(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let _ = editor.pictures.get();
    let layout = layout_of(page, clip);
    let kinds = active_kinds(&layout);
    let active = editor.zone_kind.get();
    let active = if kinds.contains(&active) { active } else { kinds.first().copied().unwrap_or(0) };
    let zones: Vec<(usize, Zone)> = kinds.iter().filter_map(|k| zone_at(page, clip, *k).map(|z| (*k, z))).collect();
    let (shown_layout, cam, game, crop) = layout_args(page, clip);
    let size = editor.frame_size();
    let outline = main_crop(&shown_layout, size.0, size.1, cam, game, crop).filter(|_| !kinds.is_empty() && editor.zone_live.get().is_none());
    let still = editor.still.clone();
    let (draw_zones, draw_kinds) = (zones.clone(), kinds.clone());
    let draw = move |c: &mut CanvasPaint<'_>| {
        c.fill_rect(rect(0.0, 0.0, c.width, c.height), pal().preview_bg, 0.0);
        let still = still.borrow();
        let Some(image) = still.as_ref() else {
            c.fill_text(rect(0.0, c.height / 2.0 - 10.0, c.width, 20.0), "Cargando el cuadro…", pal().console_ink, 13.0, TextAlign::Center);
            return;
        };
        let frame = fit(c.width, c.height, image.width() as f32, image.height() as f32);
        c.draw_image(frame, image.image());
        let place = |z: Zone| rect(frame.x + z[0] as f32 * frame.width, frame.y + z[1] as f32 * frame.height, z[2] as f32 * frame.width, z[3] as f32 * frame.height);
        if let Some((x, y, w, h)) = outline {
            let (fw, fh) = (size.0 as f64, size.1 as f64);
            let out = place([x as f64 / fw, y as f64 / fh, w as f64 / fw, h as f64 / fh]);
            let shade = Color::rgba(pal().preview_bg.r, pal().preview_bg.g, pal().preview_bg.b, 150);
            for part in [rect(frame.x, frame.y, frame.width, out.y - frame.y), rect(frame.x, out.y + out.height, frame.width, frame.y + frame.height - out.y - out.height), rect(frame.x, out.y, out.x - frame.x, out.height), rect(out.x + out.width, out.y, frame.x + frame.width - out.x - out.width, out.height)] {
                if part.width > 0.0 && part.height > 0.0 {
                    c.fill_rect(part, shade, 0.0);
                }
            }
            // La cámara también entra en el video: sin oscurecer
            if let Some(zone) = draw_zones.iter().find(|(k, _)| *k == 0 && draw_kinds.contains(&0)).map(|(_, z)| *z) {
                c.clipped(place(zone), |c| c.draw_image(frame, image.image()));
            }
        }
        let mut ordered = draw_zones.clone();
        ordered.sort_by_key(|(kind, _)| *kind == active);
        for (kind, zone) in ordered {
            let area = place(zone);
            let color = if kind == 1 { pal().ai } else { pal().shu };
            let thick = if kind == active { 3.0 } else { 2.0 };
            for (a, b) in [(point(area.x, area.y), point(area.x + area.width, area.y)), (point(area.x + area.width, area.y), point(area.x + area.width, area.y + area.height)), (point(area.x + area.width, area.y + area.height), point(area.x, area.y + area.height)), (point(area.x, area.y + area.height), point(area.x, area.y))] {
                c.stroke_line(a, b, color, thick);
            }
            let tag = rect(area.x, area.y, 66.0, 17.0);
            c.fill_rect(tag, color, 0.0);
            c.fill_text(tag, TAGS[kind], pal().on_shu, 10.0, TextAlign::Center);
            if kind == active {
                for (x, y) in [(area.x, area.y), (area.x + area.width, area.y), (area.x, area.y + area.height), (area.x + area.width, area.y + area.height)] {
                    c.fill_rect(rect(x - 4.0, y - 4.0, 8.0, 8.0), color, 0.0);
                }
            }
        }
    };
    let to_share = move |p: Point, r: Rect, ratio: f32| {
        let frame = fit(r.width, r.height, ratio, 1.0);
        ((f64::from((p.x - frame.x) / frame.width.max(1.0))).clamp(0.0, 1.0), (f64::from((p.y - frame.y) / frame.height.max(1.0))).clamp(0.0, 1.0), frame)
    };
    let ratio = size.0 as f32 / size.1.max(1) as f32;
    let (press, hold, release) = (page.clone(), page.clone(), page.clone());
    let (grabbed_zones, grabbed_kinds) = (zones, kinds);
    let canvas = RawCanvas::new(full_width(PICKER_HEIGHT), draw)
        .on_drag_start(move |p, r| {
            if grabbed_kinds.is_empty() || press.editor.still.borrow().is_none() {
                return;
            }
            let (x, y, frame) = to_share(p, r, ratio);
            let hit = hit_zone(&grabbed_zones, active, (x, y), (f64::from(frame.width), f64::from(frame.height)));
            let kind = hit.map_or(active, |h| h.0);
            press.editor.zone_kind.set(kind);
            let old = grabbed_zones.iter().find(|(k, _)| *k == kind).map(|(_, z)| *z);
            press.editor.zone_drag.set(Some(ZoneDrag { kind, grip: hit.map_or(Grip::New, |h| h.1), from: (x, y), old }));
        })
        .on_drag(move |p, r| {
            let Some(drag) = hold.editor.zone_drag.get() else { return };
            let (x, y, _) = to_share(p, r, ratio);
            hold.editor.zone_live.set(Some((drag.kind, drag_zone(drag.grip, drag.from, (x, y), drag.old))));
        })
        .on_drag_end(move || {
            let drag = release.editor.zone_drag.take();
            let live = release.editor.zone_live.peek();
            release.editor.zone_live.set(None);
            if let (Some(drag), Some((kind, zone))) = (drag, live) {
                if zone_is_valid(zone) && Some(zone) != drag.old {
                    save_zone(&release, kind, Some(zone.map(|v| (v * 10000.0).round() / 10000.0)));
                }
            }
        });
    Box::new(canvas)
}

/// Guarda la zona en el clip y para los próximos clips del mismo canal.
fn save_zone(page: &ClipperPage, kind: usize, zone: Option<Zone>) {
    let Some(clip) = current(page) else { return };
    let key = ZONES[kind].0;
    let source = clip["source"].as_str().unwrap_or("").to_string();
    let mut regions = page.form.peek()["regions"].clone();
    if !regions.is_object() {
        regions = json!({});
    }
    if !regions[source.as_str()].is_object() {
        regions[source.as_str()] = json!({});
    }
    match zone {
        Some(zone) => regions[source.as_str()][key] = json!(zone),
        None => {
            if let Some(saved) = regions[source.as_str()].as_object_mut() {
                saved.remove(key);
            }
        }
    }
    page.form.set("regions", regions);
    change_edit(page, |edit| edit[key] = zone.map_or(Value::Null, |z| json!(z)));
}

fn zone_note(layout: &str) -> &'static str {
    match layout {
        "cam_top" => "Arrastrá sobre el cuadro para marcar la cámara (va arriba) y el juego (va abajo, acercado a lo que marques). Lo oscurecido queda afuera del video. Quedan guardadas para los próximos clips del mismo canal.",
        "crop" => "Arrastrá sobre el cuadro para marcar lo que querés que se vea: el video se acerca a esa zona. Sin zona, sale el centro. Lo oscurecido queda afuera del video. Queda guardada para los próximos clips del mismo canal.",
        _ => "Este formato muestra el video entero: no usa zonas.",
    }
}

fn format_panel(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let layout = layout_of(page, clip);
    let names: Vec<String> = LAYOUTS.iter().map(|(_, n)| n.to_string()).collect();
    let owner = page.clone();
    let formats = select(&names, &page.layout, move |index| {
        let key = LAYOUTS[index.min(LAYOUTS.len() - 1)].0;
        owner.form.set_in("editor", "layout", json!(key));
        change_edit(&owner, |edit| edit["layout"] = json!(key));
    });
    let mut body = vec![line(0.0, vec![formats])];
    let kinds = active_kinds(&layout);
    if kinds.len() > 1 {
        let active = kinds.iter().position(|k| *k == editor.zone_kind.get()).unwrap_or(0);
        let (mode, choices) = (editor.zone_kind.clone(), kinds.clone());
        body.push(line(0.0, vec![segmented(&["Marcar cámara", "Marcar juego"], active, move |i| mode.set(choices[i]))]));
    }
    body.push(picker(page, clip));
    if !kinds.is_empty() {
        let (grab, clear) = (page.clone(), page.clone());
        let first = kinds[0];
        let wanted = kinds.clone();
        body.push(line(
            6.0,
            vec![
                small_button("Usar el cuadro actual", Kind::Ghost, move || {
                    if let Some(shown) = grab.editor.shown.borrow().as_ref() {
                        *grab.editor.still.borrow_mut() = Some(shown.image.clone());
                    }
                    grab.editor.redraw();
                }),
                small_button("Borrar zona", Kind::Ghost, move || {
                    let kind = clear.editor.zone_kind.peek();
                    save_zone(&clear, if wanted.contains(&kind) { kind } else { first }, None);
                }),
            ],
        ));
    }
    body.push(note(zone_note(&layout)));
    if layout_args(page, clip).0 == "crop" {
        let follow = clip["edit"]["follow"] == true;
        let (toggle, again, open) = (page.clone(), page.clone(), clip.clone());
        body.push(check("El recorte sigue la cara", follow, move || toggle_follow(&toggle, &open)));
        match editor.tracking.get() {
            Some(share) => body.push(status_text(true, format!("Buscando la cara… {:.0} %", share * 100.0))),
            None if clip["edit"]["track"].as_array().is_some_and(|t| !t.is_empty()) => {
                body.push(line(6.0, vec![small_button("Buscar la cara de nuevo", Kind::Ghost, move || find_face(&again))]));
            }
            None => {}
        }
        body.extend(editor.track_note.get().map(|(ok, text)| status_text(ok, text)));
        body.push(note("Mira el clip entero buscando la cara más grande y mueve el recorte despacio para seguirla. Usa todo el alto del video (no la zona marcada)."));
    }
    body.push(templates_row(page, clip));
    panel("Formato", body)
}

fn templates_row(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let list = page.form.values()["templates"].as_array().cloned().unwrap_or_default();
    let mut rows = Vec::new();
    if !list.is_empty() {
        let names: Vec<String> = list.iter().map(|t| t["name"].as_str().unwrap_or("Plantilla").to_string()).collect();
        let (owner, chosen) = (page.clone(), list.clone());
        let pick = editor.template_pick.clone();
        let apply = small_button("Aplicar", Kind::Normal, move || {
            if let Some(template) = chosen.get(pick.peek_selected()) {
                apply_template(&owner, template);
            }
        });
        let (remover, names_left, pick) = (page.clone(), list, editor.template_pick.clone());
        let remove = small_button("Borrar", Kind::Ghost, move || {
            let mut left = names_left.clone();
            if pick.peek_selected() < left.len() {
                left.remove(pick.peek_selected());
                remover.form.set("templates", json!(left));
                pick.select(0);
            }
        });
        rows.push(field("Plantilla", field_line(6.0, vec![select(&names, &editor.template_pick, |_| {}), apply, remove])));
    }
    let (owner, shown) = (page.clone(), clip.clone());
    rows.push(field("Guardar como", field_line(6.0, vec![text_field(&editor.template_name, "Nombre, por ej. «Shorts amarillo»", Dimension::Percent(1.0)), small_button("Guardar", Kind::Normal, move || save_template(&owner, &shown))])));
    rows.push(note("Una plantilla guarda el formato, el tamaño y la altura de los textos, el estilo de los subtítulos y la música, para usarlos en otros clips con un clic."));
    rows_box(rows)
}

fn rows_box(children: Vec<BoxedWidget>) -> BoxedWidget {
    rows(6.0, children)
}

/// Música de fondo del clip: baja sola cuando hay voz.
fn music_row(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let music = &clip["edit"]["music"];
    let file = music["file"].as_str().filter(|f| !f.is_empty()).map(PathBuf::from);
    let picker = page.clone();
    let mut parts = vec![small_button(if file.is_some() { "Cambiar música…" } else { "Música de fondo…" }, Kind::Normal, move || pick_music(&picker))];
    let mut body = Vec::new();
    if let Some(file) = &file {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("música").to_string();
        let clear = page.clone();
        parts.push(small_button("Sin música", Kind::Ghost, move || change_edit(&clear, |edit| edit["music"] = Value::Null)));
        body.push(line(6.0, parts));
        body.push(paragraph(if file.is_file() { format!("♪ {name}") } else { format!("△ No encuentro {name}") }, pal().ink_2, 12.0));
        let volume = music["volume"].as_f64().unwrap_or(0.25);
        let owner = page.clone();
        let bar = slider(volume as f32, move |share| change_edit(&owner, |edit| edit["music"]["volume"] = json!((f64::from(share) * 100.0).round() / 100.0)));
        body.push(field("Volumen", field_line(8.0, vec![bar, name_cell(Box::new(label(format!("{:.0} %", volume * 100.0), pal().ink_2, 12.0)), 44.0)])));
    } else {
        body.push(line(6.0, parts));
    }
    rows(6.0, body)
}

/// Textos que aparecen en un momento del clip, como «NO PUEDE SER».
fn notes_panel(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let places: Vec<&str> = NOTE_PLACES.iter().map(|(_, n)| *n).collect();
    let lengths: Vec<&str> = NOTE_LENGTHS.iter().map(|(_, n)| *n).collect();
    let (place, length, adder) = (editor.note_place.clone(), editor.note_length.clone(), page.clone());
    let enter = page.clone();
    let mut body = vec![
        field("Texto", submit_field(&editor.note_text, "Ej.: NO PUEDE SER", Dimension::Percent(1.0), move || add_note(&enter))),
        field("Dónde", segmented(&places, editor.note_place.get(), move |i| place.set(i))),
        field("Cuánto dura", segmented(&lengths, editor.note_length.get(), move |i| length.set(i))),
        line(8.0, vec![button("Agregar donde está el video", Kind::Primary, move || add_note(&adder))]),
    ];
    for (index, note_item) in notes_of(clip).iter().enumerate() {
        let (seek, remove, at) = (page.clone(), page.clone(), note_item.s);
        let text = format!("{} – {}  {}", clock(note_item.s), clock(note_item.e), note_item.text);
        body.push(line(6.0, vec![small_button("Ir", Kind::Ghost, move || seek_to(&seek, at)), Box::new(label(text, pal().ink, 12.0)), small_button("Quitar", Kind::Ghost, move || remove_note(&remove, index))]));
    }
    body.push(note("Aparece desde donde está el video. Se ve en la vista de arriba y se quema al exportar."));
    let has_chat = clip["chat"].as_array().is_some_and(|c| !c.is_empty());
    if has_chat {
        let showing = clip["edit"]["chat_overlay"] == true;
        let toggle = page.clone();
        body.push(check("Mostrar el chat del momento", showing, move || change_edit(&toggle, |edit| edit["chat_overlay"] = json!(!showing))));
        if showing {
            let top = page.form.values()["editor"]["chat_place"] == "top";
            let form = page.form.clone();
            body.push(field("Dónde va el chat", segmented(&["Abajo", "Arriba"], usize::from(top), move |i| form.set_in("editor", "chat_place", json!(if i == 1 { "top" } else { "bottom" })))));
        }
    } else {
        body.push(note("Este clip no tiene chat guardado para mostrar."));
    }
    panel("Textos en pantalla", body)
}

/// Un deslizador de los textos. `flip`: el valor guardado va al revés que el deslizador.
fn text_slider(page: &ClipperPage, name: &str, key: &'static str, low: f64, high: f64, normal: f64, flip: bool) -> BoxedWidget {
    let editor = &page.editor;
    let stored = editor.texts.get()[key].as_f64().unwrap_or(normal);
    let value = if flip { 100.0 - stored } else { stored };
    let share = ((value - low) / (high - low)).clamp(0.0, 1.0) as f32;
    let (texts, dirty) = (editor.texts.clone(), editor.texts_dirty.clone());
    let bar = slider(share, move |share| {
        let value = (low + f64::from(share) * (high - low)).round();
        texts.update(|t| t[key] = json!(if flip { 100.0 - value } else { value }));
        dirty.set(true);
    });
    field(name, field_line(8.0, vec![bar, name_cell(Box::new(label(format!("{value:.0}"), pal().ink_2, 12.0)), 34.0)]))
}

/// Lista desplegable de una opción del editor: los nombres largos no entran lado a lado.
fn editor_choice(page: &ClipperPage, controller: &SelectController, key: &'static str, choices: Choices) -> BoxedWidget {
    let current = page.form.values()["editor"][key].as_str().unwrap_or("").to_string();
    let active = choices.iter().position(|(k, _)| *k == current).unwrap_or(0);
    if controller.peek_selected() != active {
        controller.select(active);
    }
    let names: Vec<String> = choices.iter().map(|(_, name)| name.to_string()).collect();
    let form = page.form.clone();
    select(&names, controller, move |index| form.set_in("editor", key, json!(choices[index].0)))
}

fn texts_panel(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let form = &page.form;
    let defaults = form.values();
    let wanted = clip["edit"]["subs"].as_bool().or(defaults["editor"]["subs"].as_bool()).unwrap_or(true);
    let toggle = page.clone();
    let vertical = layout_args(page, clip).0 != "original";
    let (texts, dirty) = (editor.texts.clone(), editor.texts_dirty.clone());
    let reset = small_button("Tamaños y alturas normales", Kind::Ghost, move || {
        texts.set(json!({ "sub_size": 100, "title_size": 100, "sub_pos": null, "title_pos": null }));
        dirty.set(true);
    });
    let source = page.engine.borrow().library.file(clip);
    let (owner, target) = (page.clone(), clip["id"].as_str().unwrap_or("").to_string());
    let listen = button(if editor.transcribing.get() { "Transcribiendo…" } else { "Transcribir" }, Kind::Normal, move || {
        if owner.editor.transcribing.peek() {
            return;
        }
        let values = owner.form.peek();
        owner.editor.transcribing.set(true);
        owner.editor.status.set(Some((true, "Pasando el audio a texto… la primera vez baja el modelo.".to_string())));
        let _ = owner.net.send(NetCommand::Clipper(Order::Transcribe { clip: target.clone(), src: source.clone(), model: values["editor"]["model"].as_str().unwrap_or("small").to_string(), language: values["editor"]["language"].as_str().unwrap_or("").to_string() }));
    });
    let per_line: Vec<&str> = WORDS_PER_LINE.iter().map(|(_, n)| *n).collect();
    let (words_form, pop_form) = (form.clone(), form.clone());
    let pop = defaults["editor"]["pop"].as_bool().unwrap_or(false);
    let mut body = vec![
        field("Título", text_field(&editor.title, "Título arriba (opcional)", Dimension::Percent(1.0))),
        check("Subtítulos automáticos", wanted, move || change_edit(&toggle, |edit| edit["subs"] = json!(!wanted))),
        field("Estilo", editor_choice(page, &editor.style_pick, "style", &STYLES)),
        form.check_in("En mayúsculas", "editor", "upper"),
        field("Palabras por línea", segmented(&per_line, clip_subs::words_per_line(&defaults["editor"]) - 1, move |i| words_form.set_in("editor", "words", json!(WORDS_PER_LINE[i].0)))),
        field("Color", editor_choice(page, &editor.color_pick, "color", COLOR_CHOICES)),
        field("Letra", editor_choice(page, &editor.font_pick, "font", &FONTS)),
        check("La palabra que se dice salta", pop, move || pop_form.set_in("editor", "pop", json!(!pop))),
        text_slider(page, "Tamaño", "sub_size", 60.0, 180.0, 100.0, false),
        text_slider(page, "Altura", "sub_pos", 2.0, 90.0, if vertical { 24.0 } else { 7.0 }, false),
        text_slider(page, "Tamaño del título", "title_size", 60.0, 180.0, 100.0, false),
        text_slider(page, "Altura del título", "title_pos", 10.0, 100.0, 5.0, true),
        reset,
        field("Idioma", editor_choice(page, &editor.language_pick, "language", &LANGUAGES)),
        field("Modelo", editor_choice(page, &editor.model_pick, "model", &MODELS)),
        line(8.0, vec![listen]),
    ];
    body.extend(editor.status.get().map(|(ok, text)| status_text(ok, text)));
    body.push(text_area(&editor.subs, "Acá aparece lo que se dijo, una línea por subtítulo. Podés corregirlo.", 120.0));
    panel("Textos", body)
}

fn export_panel(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let _ = editor.pictures.get();
    let form = &page.form;
    let mut body = vec![match editor.preview.borrow().as_ref() {
        Some(image) => picture(image.clone(), image.width() as f32, image.height() as f32, ImageFit::Contain),
        None => note("Armando la vista previa…"),
    }];
    body.push(music_row(page, clip));
    body.extend([
        field("Calidad", form.choice_in("editor", "quality", EXPORT_QUALITY)),
        form.check_in("Volumen parejo", "editor", "norm"),
        form.check_in("El sonido entra y sale suave", "editor", "fade"),
    ]);
    let id = clip["id"].as_str().unwrap_or("").to_string();
    let (owner, target) = (page.clone(), id.clone());
    let mut actions = vec![button("Exportar", Kind::Primary, move || {
        flush(&owner);
        owner.export_with(vec![target.clone()], false);
    })];
    if tools::youtube_connected(page) {
        let (owner, target) = (page.clone(), id.clone());
        actions.push(button("Subir a YouTube", Kind::Normal, move || {
            flush(&owner);
            owner.export_with(vec![target.clone()], true);
        }));
        if let Some(file) = clip["exports"][0]["file"].as_str().map(str::to_string) {
            let (owner, shown, target) = (page.clone(), clip.clone(), id);
            actions.push(button("Subir lo exportado", Kind::Normal, move || {
                let values = owner.form.peek();
                let (title, description) = video_text(&shown, &values["youtube"]);
                owner.editor.status.set(Some((true, "Subiendo a YouTube…".to_string())));
                let _ = owner.net.send(NetCommand::Clipper(Order::Upload { clip: target.clone(), file: PathBuf::from(&file), title, description, privacy: values["youtube"]["privacy"].as_str().unwrap_or("private").to_string() }));
            }));
        }
    }
    let folder = page.engine.borrow().library.exports_dir();
    actions.push(button("Abrir carpeta", Kind::Ghost, move || open_path(&folder)));
    body.push(line(8.0, actions));
    if let Some(fraction) = page.export_progress.get() {
        body.push(progress_bar(fraction as f32));
    }
    if layout_of(page, clip) == "cam_top" && zone_at(page, clip, 0).is_none() {
        body.push(paragraph("△ Marcá la cámara sobre el cuadro: mientras tanto se usa el recorte del centro.", pal().warn_ink, 12.0));
    }
    if let Some((ok, text)) = page.export_status.get() {
        body.push(status_text(ok, text));
    }
    panel("Exportar", body)
}

/// La pestaña Editor.
pub(super) fn tab(page: &ClipperPage) -> BoxedWidget {
    let _ = page.version.get();
    let Some(clip) = page.current.get().and_then(|id| page.engine.borrow().library.get(&id).cloned()) else {
        let body = if page.engine.borrow().library.clips.is_empty() { vec![note("Todavía no hay clips. Aparecen acá cuando se corta un momento.")] } else { vec![clip_select(page), note("Elegí un clip para editarlo.")] };
        return scroll_page(&page.scrolls[4], vec![panel("Clip", body)]);
    };
    scroll_page(&page.scrolls[4], vec![columns(vec![clip_panel(page, &clip)], vec![export_panel(page, &clip)]), columns(vec![format_panel(page, &clip), notes_panel(page, &clip)], vec![texts_panel(page, &clip)])])
}

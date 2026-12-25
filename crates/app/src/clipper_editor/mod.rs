//! Clipper → Editor: reproducir, recortar arrastrando, marcar zonas sobre el cuadro, textos y exportar
//! (`app/clipper_editor_ui.py` y `app/clip_widgets.py`).

mod actions;
mod data;
mod events;
mod panels;
mod picker;
mod trim;
mod video;

use super::*;
use actions::*;
use data::*;
use events::*;
use picker::*;
use trim::*;
use video::*;
pub(super) use actions::{sync_shortcuts};
pub(super) use events::{open, video_tick, tick, on_event};
pub(super) use panels::{tab};
use hub::sync::LockExt;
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
use crate::mailbox::Mailbox;
use std::cell::Cell;
use std::time::{Duration, Instant};

const ZONES: [(&str, &str); 3] = [("cam", "Cámara"), ("game", "Juego"), ("crop", "Recorte")];
const TAGS: [&str; 3] = ["CÁMARA", "JUEGO", "RECORTE"];
const TRIM_HEIGHT: f32 = 54.0;
const HANDLE: f32 = 7.0;
const PICKER_HEIGHT: f32 = 270.0;
const PREVIEW_DELAY: Duration = Duration::from_millis(400);
/// Cuánto se espera sin cambios para escribir la biblioteca a disco.
const SAVE_DELAY: Duration = Duration::from_millis(800);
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
type WaveMail = Mailbox<(String, Vec<(f64, f64)>)>;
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

/// Un paso para deshacer.
struct Step {
    clip: String,
    edit: Value,
    /// Qué se tocó y cuándo: los toques seguidos de un mismo control son un solo paso.
    key: Option<String>,
    at: Instant,
    /// La zona del canal antes de marcar otra: (canal, cuál, valor).
    region: Option<(String, &'static str, Value)>,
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
    music_mail: Mailbox<(String, PathBuf)>,
    /// Lo editado antes de cada cambio, para deshacer.
    history: Rc<RefCell<Vec<Step>>>,
    /// Cuándo se escribe a disco lo que cambió.
    save_due: Rc<Cell<Option<Instant>>>,
    /// Los clips que se están subiendo a mano a YouTube.
    uploading: Signal<Vec<String>>,
    template_pick: SelectController,
    template_name: TextController,
    /// Lo que pasó con el último arreglo del panel Clip (los silencios).
    clip_note: Status,
    track_mail: TrackMail,
    /// En qué clip se busca la cara y cuánto va (`None`: no se está buscando).
    tracking: Signal<Option<(String, f64)>>,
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
            wave_mail: Mailbox::default(),
            music_mail: Mailbox::default(),
            history: Rc::new(RefCell::new(Vec::new())),
            save_due: Rc::new(Cell::new(None)),
            uploading: Signal::new(Vec::new()),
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

//! Clipper: VODs, gráficos del chat y cuenta de YouTube (`app/clipper_vods_ui.py`,
//! `app/clip_widgets.py` y `app/clipper_prefs_ui.py`).

use super::*;
use crate::images::picture;
use creamui_core::layout::{Dimension as Dim, Size as LayoutSize, Style};
use creamui_core::{Point, Rect, TextAlign};
use creamui_image::ImageFit;
use creamui_widgets::{CanvasPaint, RawCanvas};
use hub::clip_edit::{graph_columns, graph_top};
use hub::clip_subs::{LANGUAGES, MODELS, STYLES};
use hub::clip_file::{file_name, FileScan, EXTENSIONS};
use hub::clip_vod::{Vod, VodScan, MODES};
use hub::clipper::YtOrder;
use hub::youtube_upload::{YouTubeState, PRIVACY};

const ACTIVITY_HEIGHT: f32 = 30.0;
const ACTIVITY_BARS: usize = 90;
const VOD_GRAPH_HEIGHT: f32 = 64.0;

type Status = Signal<Option<(bool, String)>>;

#[derive(Clone)]
pub(super) struct Extra {
    vod_input: TextController,
    vods: Signal<Vec<Vod>>,
    vod_status: Status,
    vod_chosen: Signal<Option<usize>>,
    vod_mode: SelectController,
    scan_status: Signal<Option<(String, Option<f64>)>>,
    scanning: Signal<bool>,
    scan_log: Signal<Vec<String>>,
    scan_scroll: AutoScrollController,
    vod_series: Signal<Vec<Option<f64>>>,
    vod_voice: Signal<Vec<Option<f64>>>,
    vod_marks: Signal<Vec<f64>>,
    vod_length: Signal<f64>,
    vod_hover: Signal<Option<f64>>,
    youtube: Signal<YouTubeState>,
    youtube_status: Status,
    youtube_pick: Arc<Mutex<Option<PathBuf>>>,
    /// Un video de la compu: (archivo, duración).
    file_pick: Arc<Mutex<Option<(PathBuf, f64)>>>,
    file_chosen: Signal<Option<(PathBuf, f64)>>,
}

impl Extra {
    pub(super) fn new() -> Self {
        Extra {
            vod_input: TextController::default(),
            vods: Signal::new(Vec::new()),
            vod_status: Signal::new(None),
            vod_chosen: Signal::new(None),
            vod_mode: SelectController::new(0),
            scan_status: Signal::new(None),
            scanning: Signal::new(false),
            scan_log: Signal::new(Vec::new()),
            scan_scroll: AutoScrollController::new(),
            vod_series: Signal::new(Vec::new()),
            vod_voice: Signal::new(Vec::new()),
            vod_marks: Signal::new(Vec::new()),
            vod_length: Signal::new(0.0),
            vod_hover: Signal::new(None),
            youtube: Signal::new(YouTubeState::default()),
            youtube_status: Signal::new(None),
            youtube_pick: Arc::new(Mutex::new(None)),
            file_pick: Arc::new(Mutex::new(None)),
            file_chosen: Signal::new(None),
        }
    }
}

fn order(page: &ClipperPage, order: Order) {
    let _ = page.net.send(NetCommand::Clipper(order));
}

fn time_text(seconds: f64) -> String {
    let whole = seconds.max(0.0) as i64;
    format!("{}:{:02}:{:02}", whole / 3600, whole % 3600 / 60, whole % 60)
}

pub(super) fn on_event(page: &ClipperPage, event: &ClipEvent) {
    let extra = &page.extra;
    match event {
        ClipEvent::VodList(result) => {
            extra.vod_chosen.set(None);
            match result {
                Ok(list) => {
                    extra.vods.set(list.clone());
                    extra.vod_chosen.set((!list.is_empty()).then_some(0));
                    extra.vod_status.set(Some(if list.is_empty() { (false, "△ Ese canal no tiene VODs guardados.".to_string()) } else { (true, format!("○ {} VOD(s).", list.len())) }));
                }
                Err(e) => extra.vod_status.set(Some((false, format!("× {e}")))),
            }
        }
        ClipEvent::VodStatus { text, fraction } => extra.scan_status.set(Some((text.clone(), *fraction))),
        ClipEvent::VodMoment { at, label } => {
            extra.vod_marks.update(|marks| marks.push(*at));
            extra.scan_log.update(|list| list.push(format!("○ {} — {label}", time_text(*at))));
        }
        ClipEvent::VodSeries(values) => extra.vod_series.set(values.clone()),
        ClipEvent::VodVoice(values) => extra.vod_voice.set(values.clone()),
        ClipEvent::VodClip { vod, .. } => extra.scan_log.update(|list| list.push(format!("○ Clip listo: {}", time_text(vod["at"].as_f64().unwrap_or(0.0))))),
        ClipEvent::VodDone(result) => {
            extra.scanning.set(false);
            let line = match result {
                Ok(text) => format!("○ {text}"),
                Err(text) => format!("× {text}"),
            };
            extra.scan_status.set(Some((line.clone(), None)));
            page.add_log(&format!("VOD: {line}"));
        }
        ClipEvent::YouTube(state) => extra.youtube.set(state.clone()),
        ClipEvent::YouTubeDone(result) => extra.youtube_status.set(Some(match result {
            Ok(text) => (true, format!("○ {text}")),
            Err(e) => (false, format!("× {e}")),
        })),
        _ => {}
    }
}

pub(super) fn youtube_connected(page: &ClipperPage) -> bool {
    page.extra.youtube.get().connected
}

fn full_width(height: f32) -> Style {
    Style { size: LayoutSize { width: Dim::Percent(1.0), height: Dim::Length(height) }, flex_shrink: 0.0, ..Default::default() }
}

fn area(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect { x, y, width, height }
}

fn graph_frame(c: &mut CanvasPaint<'_>) {
    c.fill_rect(area(0.0, 0.0, c.width, c.height), pal().line, 0.0);
    c.fill_rect(area(1.0, 1.0, c.width - 2.0, c.height - 2.0), pal().field, 0.0);
}

/// Mensajes por segundo de los últimos 90 s: los que superan el ritmo normal van en bermellón.
pub(super) fn activity_graph(values: Vec<f64>, level: f64) -> BoxedWidget {
    Box::new(RawCanvas::new(full_width(ACTIVITY_HEIGHT), move |c: &mut CanvasPaint<'_>| {
        graph_frame(c);
        let top = values.iter().copied().fold(level * 1.4, f64::max).max(3.0);
        let bar = (c.width - 2.0) / ACTIVITY_BARS as f32;
        let first = ACTIVITY_BARS.saturating_sub(values.len());
        for (index, value) in values.iter().enumerate().filter(|(_, v)| **v > 0.0) {
            let height = ((c.height - 4.0) * (value / top).min(1.0) as f32).max(1.0);
            let color = if level > 0.0 && *value > level { pal().shu } else { pal().ink_3 };
            c.fill_rect(area(1.0 + (first + index) as f32 * bar, c.height - 2.0 - height, (bar - 1.0).max(1.0), height), color, 0.0);
        }
    }))
}

/// El chat a lo largo de todo un VOD: barras, la voz como una línea y una marca en cada momento.
fn vod_graph(page: &ClipperPage) -> BoxedWidget {
    let extra = &page.extra;
    let (values, voice, marks, length, hover) = (extra.vod_series.get(), extra.vod_voice.get(), extra.vod_marks.get(), extra.vod_length.get(), extra.vod_hover.get());
    let width = Rc::new(std::cell::Cell::new(1.0f32));
    let measured = width.clone();
    let draw = move |c: &mut CanvasPaint<'_>| {
        measured.set(c.width);
        graph_frame(c);
        let inner = area(1.0, 2.0, c.width - 2.0, c.height - 4.0);
        let bottom = inner.y + inner.height;
        let columns = graph_columns(&values, inner.width.max(1.0) as usize);
        let top = graph_top(&columns);
        for (index, value) in columns.iter().enumerate() {
            if let Some(value) = value.filter(|v| *v > 0.0) {
                let height = (inner.height * (value / top).min(1.0) as f32).max(1.0);
                c.fill_rect(area(inner.x + index as f32, bottom - height, 1.0, height), pal().ink_3, 0.0);
            }
        }
        // Hasta +6 dB sobre lo normal queda abajo; +12 (un grito), a media altura; +18, arriba
        let mut last: Option<Point> = None;
        for (index, value) in voice.iter().enumerate() {
            last = value.map(|db| {
                let here = Point { x: inner.x + (index as f32 + 0.5) / voice.len() as f32 * inner.width, y: bottom - inner.height * ((db - 6.0) / 12.0).clamp(0.0, 1.0) as f32 };
                if let Some(before) = last {
                    c.stroke_line(before, here, pal().ai, 1.2);
                }
                here
            });
        }
        for share in marks.iter().filter(|_| length > 0.0).map(|at| (at / length) as f32) {
            let x = inner.x + share * inner.width;
            c.stroke_line(Point { x, y: inner.y }, Point { x, y: bottom }, pal().shu, 2.0);
        }
        if let Some(at) = hover {
            c.fill_text(area(4.0, 3.0, c.width - 8.0, 14.0), &time_text(at), pal().ink, 11.0, TextAlign::End);
        }
    };
    let moved = extra.vod_hover.clone();
    let canvas = RawCanvas::new(full_width(VOD_GRAPH_HEIGHT), draw).on_pointer_move(move |p, _| {
        moved.set((length > 0.0).then(|| f64::from((p.x / width.get().max(1.0)).clamp(0.0, 1.0)) * length));
    });
    Box::new(canvas)
}

/// Un archivo elegido en un diálogo.
pub(super) fn sync(page: &ClipperPage) {
    let picked = page.extra.youtube_pick.lock().unwrap().take();
    if let Some(path) = picked {
        order(page, Order::YouTube(YtOrder::SetClient(path)));
    }
    let file = page.extra.file_pick.lock().unwrap().take();
    if let Some(file) = file {
        page.extra.vod_chosen.set(None);
        page.extra.file_chosen.set(Some(file));
    }
}

fn file_text((path, length): &(PathBuf, f64)) -> String {
    let minutes = *length as i64 / 60;
    let length = if minutes >= 60 { format!("{} h {:02} min", minutes / 60, minutes % 60) } else { format!("{minutes} min") };
    format!("{}
{length}", file_name(path))
}

fn scan_file(page: &ClipperPage) {
    let extra = &page.extra;
    let Some((path, length)) = extra.file_chosen.peek() else { return };
    let values = page.form.peek();
    let mode = MODES[extra.vod_mode.peek_selected().min(MODES.len() - 1)].0.to_string();
    page.form.set("vod_count", json!(mode));
    extra.scanning.set(true);
    extra.scan_log.set(Vec::new());
    extra.vod_series.set(Vec::new());
    extra.vod_voice.set(Vec::new());
    extra.vod_marks.set(Vec::new());
    extra.vod_length.set(length);
    extra.scan_status.set(Some(("Abriendo el video…".to_string(), None)));
    order(
        page,
        Order::ScanFile(Box::new(FileScan {
            path,
            mode,
            sensitivity: values["sensitivity"].as_str().unwrap_or("normal").to_string(),
            duration: values["duration"].as_f64().unwrap_or(45.0),
            after: values["after"].as_f64().unwrap_or(10.0),
            folder: page.engine.borrow().library.folder.clone(),
        })),
    );
}

/// Elegir un video de la compu (el diálogo corre aparte para no frenar la ventana).
fn pick_file(page: &ClipperPage) {
    let mail = page.extra.file_pick.clone();
    std::thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new().set_title("Elegí un video").add_filter("Videos", &EXTENSIONS).pick_file() {
            let length = hub::clip_sources::probe(&path).duration;
            *mail.lock().unwrap() = Some((path, length));
        }
    });
}

fn vod_text(vod: &Vod) -> String {
    let when = if vod.start > 0.0 { local_time(vod.start, "%d/%m/%Y %H:%M") } else { String::new() };
    let minutes = vod.duration as i64 / 60;
    let length = if minutes >= 60 { format!("{} h {:02} min", minutes / 60, minutes % 60) } else { format!("{minutes} min") };
    let title = if vod.title.is_empty() { "Sin título" } else { &vod.title };
    format!("{title}\n{when} · {length}")
}

fn scan(page: &ClipperPage) {
    let extra = &page.extra;
    let Some(vod) = extra.vod_chosen.peek().and_then(|i| extra.vods.peek().get(i).cloned()) else { return };
    let values = page.form.peek();
    let mode = MODES[extra.vod_mode.peek_selected().min(MODES.len() - 1)].0.to_string();
    page.form.set("vod_count", json!(mode));
    extra.scanning.set(true);
    extra.scan_log.set(Vec::new());
    extra.vod_series.set(Vec::new());
    extra.vod_voice.set(Vec::new());
    extra.vod_marks.set(Vec::new());
    extra.vod_length.set(vod.duration);
    extra.scan_status.set(Some(("Abriendo el VOD…".to_string(), None)));
    order(
        page,
        Order::ScanVod(Box::new(VodScan {
            vod,
            mode,
            sensitivity: values["sensitivity"].as_str().unwrap_or("normal").to_string(),
            quality: values["quality"].as_str().unwrap_or("best").to_string(),
            duration: values["duration"].as_f64().unwrap_or(45.0),
            after: values["after"].as_f64().unwrap_or(10.0),
            voice: values["voice"].as_bool().unwrap_or(true),
            people: values["people_clips"].as_bool().unwrap_or(true),
            folder: page.engine.borrow().library.folder.clone(),
        })),
    );
}

/// La pestaña VODs.
pub(super) fn vods_tab(ui: &Ui, page: &ClipperPage) -> BoxedWidget {
    let extra = &page.extra;
    let search = {
        let owner = page.clone();
        move || {
            owner.extra.vod_status.set(Some((true, "Buscando…".to_string())));
            order(&owner, Order::FindVods(owner.extra.vod_input.value()));
        }
    };
    let enter = search.clone();
    let mut find = vec![field("Canal o link", submit_field(&extra.vod_input, "Canal de Kick o link de un VOD", Dimension::Percent(1.0), enter)), line(8.0, vec![button("Ver VODs", Kind::Primary, search)])];
    find.extend(extra.vod_status.get().map(|(ok, text)| status_text(ok, text)));
    let chosen = extra.vod_chosen.get();
    for (index, vod) in extra.vods.get().iter().enumerate() {
        let (pick, file) = (extra.vod_chosen.clone(), extra.file_chosen.clone());
        let mut cells: Vec<BoxedWidget> = Some(vod.thumb.as_str()).filter(|t| t.starts_with("https://")).and_then(|t| ui.images.url(t)).map(|data| picture(data, 64.0, 36.0, ImageFit::Cover)).into_iter().collect();
        cells.push(paragraph(vod_text(vod), pal().ink, 12.0));
        find.push(list_row(chosen == Some(index), move || {
            file.set(None);
            pick.set(Some(index));
        }, vec![line(8.0, cells)]));
    }
    let file = extra.file_chosen.get();
    let picker = page.clone();
    let mut own = vec![
        paragraph("Un video de tu compu, por ejemplo un directo grabado. Sin chat, se buscan solo los gritos y las carcajadas.", pal().ink_2, 13.0),
        line(8.0, vec![button("Elegir video…", Kind::Normal, move || pick_file(&picker))]),
    ];
    own.extend(file.as_ref().map(|f| paragraph(file_text(f), pal().ink, 12.0)));
    let names: Vec<String> = MODES.iter().map(|(_, name)| name.to_string()).collect();
    let chosen_text = match (&file, chosen.and_then(|i| extra.vods.get().get(i).map(vod_text))) {
        (Some(f), _) => file_text(f),
        (None, Some(vod)) => vod,
        (None, None) => "Elegí un VOD de la lista o un video de tu compu.".to_string(),
    };
    let mut analyze = vec![
        paragraph(chosen_text, pal().ink_2, 13.0),
        field("Sacar", select(&names, &extra.vod_mode, |_| {})),
        note("Fuertes: el chat a 4 veces lo normal o más, un grito parecido, o los dos juntos. Largo, sensibilidad, calidad y voz: en Preferencias."),
    ];
    if extra.scanning.get() {
        let owner = page.clone();
        analyze.push(line(8.0, vec![button("Cancelar", Kind::Normal, move || order(&owner, Order::CancelVod))]));
    } else if file.is_some() {
        let owner = page.clone();
        analyze.push(line(8.0, vec![button("Buscar gritos", Kind::Primary, move || scan_file(&owner))]));
    } else if chosen.is_some() {
        let owner = page.clone();
        analyze.push(line(8.0, vec![button("Buscar momentos", Kind::Primary, move || scan(&owner))]));
    }
    if let Some((text, fraction)) = extra.scan_status.get() {
        if let Some(fraction) = fraction {
            analyze.push(progress_bar(fraction as f32));
        }
        analyze.push(paragraph(text, pal().ink_2, 13.0));
    }
    analyze.push(vod_graph(page));
    let rows = extra.scan_log.get().iter().map(|l| log_line(l)).collect();
    analyze.push(console(rows, &extra.scan_scroll, Some(170.0)));
    analyze.push(note("Se mide el chat de todo el stream y, a la vez, se escucha el audio para encontrar gritos y carcajadas. Después se baja solo el video de los momentos elegidos. Un VOD de 12 horas tarda unos 15 minutos."));
    scroll_page(&page.scrolls[3], vec![columns(vec![panel("Buscar un VOD", find), panel("Video propio", own)], vec![panel("Analizar", analyze)])])
}

/// Subtítulos y detección por la voz (Preferencias).
pub(super) fn subtitles_prefs(page: &ClipperPage) -> BoxedWidget {
    let form = &page.form;
    panel(
        "Voz y subtítulos",
        vec![
            form.check("Cortar también con los picos de voz", "voice"),
            note("Busca gritos y carcajadas en el audio del stream. Hacen falta unos 5 minutos de sonido para saber qué es lo normal."),
            form.check_in("Subtítulos al exportar", "editor", "subs"),
            field("Estilo", form.choice_in("editor", "style", &STYLES)),
            form.check_in("Todo en mayúsculas", "editor", "upper"),
            field("Reconocimiento", form.choice_in("editor", "model", &MODELS)),
            field("Idioma", form.choice_in("editor", "language", &LANGUAGES)),
            note("Usa whisper.cpp en tu compu. No viene con el programa: se instala aparte desde Personajes IA → IA y chat. Sin él, los clips salen sin subtítulos."),
        ],
    )
}

/// La cuenta de YouTube (Preferencias).
pub(super) fn youtube_prefs(page: &ClipperPage) -> BoxedWidget {
    let extra = &page.extra;
    let state = extra.youtube.get();
    let form = &page.form;
    let mail = extra.youtube_pick.clone();
    let choose = button("Elegir credenciales…", Kind::Normal, move || {
        let mail = mail.clone();
        std::thread::spawn(move || {
            if let Some(path) = rfd::FileDialog::new().set_title("Credenciales de Google Cloud").add_filter("JSON", &["json"]).pick_file() {
                *mail.lock().unwrap() = Some(path);
            }
        });
    });
    let mut actions = vec![choose];
    if state.has_client {
        let (owner, status) = (page.clone(), extra.youtube_status.clone());
        actions.push(button(if state.connected { "Volver a conectar" } else { "Conectar" }, Kind::Primary, move || {
            status.set(Some((true, "Se abrió el navegador: dale permiso a la app en Google…".to_string())));
            order(&owner, Order::YouTube(YtOrder::Connect));
        }));
    }
    if state.connected {
        let owner = page.clone();
        actions.push(button("Desconectar", Kind::Ghost, move || order(&owner, Order::YouTube(YtOrder::Disconnect))));
    }
    let mut body = vec![status_text(state.connected, if state.connected { format!("○ Conectado: {}", if state.channel.is_empty() { "tu canal" } else { &state.channel }) } else { "Sin cuenta conectada.".to_string() }), line(8.0, actions)];
    body.extend(extra.youtube_status.get().map(|(ok, text)| status_text(ok, text)));
    body.extend([
        field("Visibilidad", form.choice_in("youtube", "privacy", &PRIVACY)),
        field("Descripción", form.text_in("youtube", "description", "opcional")),
        form.check_in("Agregar #Shorts", "youtube", "shorts_tag"),
        note("Una sola vez: en console.cloud.google.com creá un proyecto, habilitá «YouTube Data API v3» y creá un ID de cliente de tipo «App de escritorio». Bajá el JSON y elegilo acá. Queda guardado solo en esta compu, fuera de las copias de seguridad."),
    ]);
    panel("YouTube", body)
}

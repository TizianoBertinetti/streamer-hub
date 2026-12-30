//! Clipper: VODs, videos propios y cuenta de YouTube.

use super::clipper::Clipper;
use crate::mailbox::Mailbox;
use crate::orders::NetCommand;
use crate::signal::Signal;
use hub::clip_edit::{graph_columns, graph_top};
use hub::clip_file::{file_name, FileScan, EXTENSIONS};
use hub::clip_vod::{Vod, VodScan, MODES};
use hub::clipper::{ClipEvent, Order, YtOrder};
use hub::youtube_upload::YouTubeState;
use serde_json::{json, Value};
use std::path::PathBuf;

const GRAPH_COLUMNS: usize = 360;

type Status = Signal<Option<(bool, String)>>;

#[derive(Clone)]
pub(super) struct Extra {
    vods: Signal<Vec<Vod>>,
    vod_status: Status,
    scan_status: Signal<Option<(String, Option<f64>)>>,
    scanning: Signal<bool>,
    scan_log: Signal<Vec<String>>,
    vod_series: Signal<Vec<Option<f64>>>,
    vod_voice: Signal<Vec<Option<f64>>>,
    vod_marks: Signal<Vec<f64>>,
    vod_length: Signal<f64>,
    youtube: Signal<YouTubeState>,
    youtube_status: Status,
    youtube_pick: Mailbox<PathBuf>,
    /// Un video de la compu: (archivo, duración).
    file_pick: Mailbox<(PathBuf, f64)>,
    file_chosen: Signal<Option<(PathBuf, f64)>>,
}

impl Extra {
    pub(super) fn new() -> Self {
        Extra {
            vods: Signal::new(Vec::new()),
            vod_status: Signal::new(None),
            scan_status: Signal::new(None),
            scanning: Signal::new(false),
            scan_log: Signal::new(Vec::new()),
            vod_series: Signal::new(Vec::new()),
            vod_voice: Signal::new(Vec::new()),
            vod_marks: Signal::new(Vec::new()),
            vod_length: Signal::new(0.0),
            youtube: Signal::new(YouTubeState::default()),
            youtube_status: Signal::new(None),
            youtube_pick: Mailbox::default(),
            file_pick: Mailbox::default(),
            file_chosen: Signal::new(None),
        }
    }
}

fn order(clipper: &Clipper, order: Order) {
    let _ = clipper.net.send(NetCommand::Clipper(order));
}

fn time_text(seconds: f64) -> String {
    let whole = seconds.max(0.0) as i64;
    format!("{}:{:02}:{:02}", whole / 3600, whole % 3600 / 60, whole % 60)
}

pub(super) fn on_event(clipper: &Clipper, event: &ClipEvent) {
    let extra = &clipper.extra;
    match event {
        ClipEvent::VodList(result) => match result {
            Ok(list) => {
                extra.vods.set(list.clone());
                extra.vod_status.set(Some(if list.is_empty() {
                    (false, "Ese canal no tiene VODs guardados.".to_string())
                } else {
                    (true, format!("{} VOD(s).", list.len()))
                }));
            }
            Err(e) => extra.vod_status.set(Some((false, e.clone()))),
        },
        ClipEvent::VodStatus { text, fraction } => extra.scan_status.set(Some((text.clone(), *fraction))),
        ClipEvent::VodMoment { at, label } => {
            extra.vod_marks.update(|marks| marks.push(*at));
            extra.scan_log.update(|list| list.push(format!("{} — {label}", time_text(*at))));
        }
        ClipEvent::VodSeries(values) => extra.vod_series.set(values.clone()),
        ClipEvent::VodVoice(values) => extra.vod_voice.set(values.clone()),
        ClipEvent::VodClip { vod, .. } => {
            extra.scan_log.update(|list| list.push(format!("Clip listo: {}", time_text(vod["at"].as_f64().unwrap_or(0.0)))));
        }
        ClipEvent::VodDone(result) => {
            extra.scanning.set(false);
            let text = match result {
                Ok(text) | Err(text) => text.clone(),
            };
            extra.scan_status.set(Some((text.clone(), None)));
            clipper.add_log(&format!("VOD: {text}"));
        }
        ClipEvent::YouTube(state) => extra.youtube.set(state.clone()),
        ClipEvent::YouTubeDone(result) => extra.youtube_status.set(Some(match result {
            Ok(text) => (true, text.clone()),
            Err(e) => (false, e.clone()),
        })),
        _ => {}
    }
}

pub(super) fn youtube_connected(clipper: &Clipper) -> bool {
    clipper.extra.youtube.get().connected
}

pub(super) fn sync(clipper: &Clipper) {
    if let Some(path) = clipper.extra.youtube_pick.take() {
        order(clipper, Order::YouTube(YtOrder::SetClient(path)));
    }
    if let Some(file) = clipper.extra.file_pick.take() {
        clipper.extra.file_chosen.set(Some(file));
    }
}

pub(super) fn view_vods(clipper: &Clipper) -> Value {
    let extra = &clipper.extra;
    let list: Vec<Value> = extra
        .vods
        .get()
        .iter()
        .map(|v| {
            json!({
                "uuid": v.uuid,
                "titulo": v.title,
                "inicio": v.start,
                "duracion": v.duration,
                "miniatura": v.thumb,
                "nombre": v.name,
                "slug": v.slug,
            })
        })
        .collect();
    let status = extra.vod_status.get().map(|(bien, texto)| json!({ "bien": bien, "texto": texto }));
    let file = extra.file_chosen.get().map(|(path, duracion)| {
        json!({
            "nombre": file_name(&path),
            "ruta": path.display().to_string(),
            "duracion": duracion,
        })
    });
    let (scan_text, scan_progress) = match extra.scan_status.get() {
        Some((t, f)) => (Some(t), f),
        None => (None, None),
    };
    let series = extra.vod_series.get();
    let columns = graph_columns(&series, GRAPH_COLUMNS);
    let top = graph_top(&columns);

    json!({
        "lista": list,
        "estado": status,
        "archivo": file,
        "escaneando": extra.scanning.get(),
        "escaneo_estado": scan_text,
        "escaneo_progreso": scan_progress,
        "escaneo_registro": extra.scan_log.get(),
        "grafico": {
            "columnas": columns,
            "tope": top,
            "voz": extra.vod_voice.get(),
            "marcas": extra.vod_marks.get(),
            "duracion": extra.vod_length.get(),
        },
    })
}

pub(super) fn view_youtube(clipper: &Clipper) -> Value {
    let state = clipper.extra.youtube.get();
    let status = clipper.extra.youtube_status.get().map(|(bien, texto)| json!({ "bien": bien, "texto": texto }));
    json!({
        "tiene_cliente": state.has_client,
        "conectado": state.connected,
        "canal": state.channel,
        "estado": status,
    })
}

pub(super) fn act(clipper: &Clipper, name: &str, args: &Value) -> Option<Result<Value, String>> {
    match name {
        "buscar_vods" => Some(find_vods(clipper, args)),
        "elegir_video" => Some(pick_file(clipper)),
        "limpiar_video" => {
            clipper.extra.file_chosen.set(None);
            Some(Ok(Value::Null))
        }
        "analizar_vod" => Some(scan_vod(clipper, args)),
        "analizar_archivo" => Some(scan_file(clipper, args)),
        "cancelar_vod" => {
            order(clipper, Order::CancelVod);
            Some(Ok(Value::Null))
        }
        "elegir_credenciales_yt" => Some(pick_youtube_client(clipper)),
        "conectar_yt" => {
            clipper.extra.youtube_status.set(Some((true, "Se abrió el navegador: dale permiso a la app en Google…".to_string())));
            order(clipper, Order::YouTube(YtOrder::Connect));
            Some(Ok(Value::Null))
        }
        "desconectar_yt" => {
            order(clipper, Order::YouTube(YtOrder::Disconnect));
            Some(Ok(Value::Null))
        }
        _ => None,
    }
}

fn find_vods(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let query = args["consulta"].as_str().unwrap_or("").trim().to_string();
    if query.is_empty() {
        return Err("Escribí el nombre del canal o pegá el link de un VOD.".into());
    }
    clipper.extra.vod_status.set(Some((true, "Buscando…".to_string())));
    order(clipper, Order::FindVods(query));
    Ok(Value::Null)
}

fn pick_file(clipper: &Clipper) -> Result<Value, String> {
    let mail = clipper.extra.file_pick.clone();
    std::thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new().set_title("Elegí un video").add_filter("Videos", &EXTENSIONS).pick_file() {
            let length = hub::clip_sources::probe(&path).duration;
            mail.put((path, length));
        }
    });
    Ok(Value::Null)
}

fn valid_mode(args: &Value) -> String {
    let mode = args["modo"].as_str().unwrap_or(MODES[0].0);
    MODES.iter().find(|(k, _)| *k == mode).map_or(MODES[0].0, |(k, _)| *k).to_string()
}

fn reset_scan(extra: &Extra, length: f64, message: &str) {
    extra.scanning.set(true);
    extra.scan_log.set(Vec::new());
    extra.vod_series.set(Vec::new());
    extra.vod_voice.set(Vec::new());
    extra.vod_marks.set(Vec::new());
    extra.vod_length.set(length);
    extra.scan_status.set(Some((message.to_string(), None)));
}

fn scan_vod(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let extra = &clipper.extra;
    let index = args["indice"].as_u64().ok_or("Elegí un VOD de la lista.")? as usize;
    let vod = extra.vods.get().get(index).cloned().ok_or("Ese VOD ya no está en la lista.")?;
    let values = clipper.form.values();
    let mode = valid_mode(args);
    let taste = clipper.engine.borrow().taste_of(&format!("kick:{}", vod.slug));
    clipper.form.set("vod_count", json!(mode))?;
    reset_scan(extra, vod.duration, "Abriendo el VOD…");
    order(
        clipper,
        Order::ScanVod(Box::new(VodScan {
            vod,
            mode,
            sensitivity: values["sensitivity"].as_str().unwrap_or("normal").to_string(),
            quality: values["quality"].as_str().unwrap_or("best").to_string(),
            duration: values["duration"].as_f64().unwrap_or(45.0),
            after: values["after"].as_f64().unwrap_or(10.0),
            voice: values["voice"].as_bool().unwrap_or(true),
            people: values["people_clips"].as_bool().unwrap_or(true),
            taste,
            folder: clipper.engine.borrow().library.folder.clone(),
        })),
    );
    Ok(Value::Null)
}

fn scan_file(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let extra = &clipper.extra;
    let (path, length) = extra.file_chosen.get().ok_or("Elegí un video de tu compu primero.")?;
    let values = clipper.form.values();
    let mode = valid_mode(args);
    clipper.form.set("vod_count", json!(mode))?;
    reset_scan(extra, length, "Abriendo el video…");
    order(
        clipper,
        Order::ScanFile(Box::new(FileScan {
            path,
            mode,
            sensitivity: values["sensitivity"].as_str().unwrap_or("normal").to_string(),
            duration: values["duration"].as_f64().unwrap_or(45.0),
            after: values["after"].as_f64().unwrap_or(10.0),
            folder: clipper.engine.borrow().library.folder.clone(),
        })),
    );
    Ok(Value::Null)
}

fn pick_youtube_client(clipper: &Clipper) -> Result<Value, String> {
    let mail = clipper.extra.youtube_pick.clone();
    std::thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new().set_title("Credenciales de Google Cloud").add_filter("JSON", &["json"]).pick_file() {
            mail.put(path);
        }
    });
    Ok(Value::Null)
}

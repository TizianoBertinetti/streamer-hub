//! Clipper: VODs, videos propios y cuenta de YouTube.

use super::clipper::Clipper;
use crate::mailbox::Mailbox;
use crate::orders::NetCommand;
use crate::signal::Signal;
use hub::clip_edit::{graph_columns, graph_top};
use hub::clip_file::{file_name, FileScan, EXTENSIONS};
use hub::clip_long::LongVideo;
use hub::clip_story::{Build, Heard, Source, Story};
use hub::clip_vod::{Vod, VodScan, MODES};
use hub::clipper::{ClipEvent, Order, YtOrder};
use hub::youtube_upload::YouTubeState;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

const GRAPH_COLUMNS: usize = 360;

type Status = Signal<Option<(bool, String)>>;

/// Lo que se juntará al terminar de buscar: el nombre y los clips que ya estaban.
type LongScan = (String, HashSet<String>);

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
    /// La versión de yt-dlp bajada, si está.
    ytdlp: Signal<Option<String>>,
    /// Un video de la compu: (archivo, duración).
    file_pick: Mailbox<(PathBuf, f64)>,
    file_chosen: Signal<Option<(PathBuf, f64)>>,
    /// La bajada de ffmpeg y del reconocimiento: (qué, cuánto va), y si falló.
    preparing: Signal<Option<(String, f64)>>,
    prepare_error: Signal<Option<String>>,
    /// Lo que se escuchó de un video entero, de dónde salió y las historias propuestas.
    heard: Signal<Option<Arc<Heard>>>,
    heard_from: Rc<RefCell<Option<Source>>>,
    stories: Signal<Option<Vec<Story>>>,
    story_busy: Signal<bool>,
    story_status: Status,
    /// El último video de varias partes que se armó.
    long: Signal<Option<LongVideo>>,
    /// Se está buscando para una recopilación: su nombre y los clips que ya había antes.
    long_scan: Rc<RefCell<Option<LongScan>>>,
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
            ytdlp: Signal::new(hub::clip_ytdlp::version()),
            file_pick: Mailbox::default(),
            file_chosen: Signal::new(None),
            preparing: Signal::new(None),
            prepare_error: Signal::new(None),
            heard: Signal::new(None),
            heard_from: Rc::default(),
            stories: Signal::new(None),
            story_busy: Signal::new(false),
            story_status: Signal::new(None),
            long: Signal::new(None),
            long_scan: Rc::default(),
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
                extra.vod_status.set(Some(if list.first().is_some_and(|v| !v.page.is_empty()) {
                    (true, "Video encontrado.".to_string())
                } else if list.is_empty() {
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
            let wanted = extra.long_scan.borrow_mut().take();
            if let (Some((name, before)), Ok(_)) = (wanted, result) {
                let ids = clip_ids(clipper).into_iter().filter(|id| !before.contains(id)).collect::<Vec<_>>();
                if let Err(why) = clipper.make_long(&ids, &name, false) {
                    clipper.add_log(&format!("Recopilación: {why}"));
                    extra.scan_status.set(Some((format!("{text} No alcanzan para una recopilación."), None)));
                }
            }
        }
        ClipEvent::Heard(result) => {
            extra.scanning.set(false);
            extra.scan_status.set(None);
            match result {
                Ok(heard) => {
                    extra.story_status.set(None);
                    extra.heard.set(Some(heard.clone()));
                }
                Err(why) => extra.story_status.set(Some((false, why.clone()))),
            }
        }
        // La respuesta de un video que ya se cerró no va al nuevo
        ClipEvent::Told(heard, _) if !extra.heard.get().is_some_and(|now| Arc::ptr_eq(&now, heard)) => {}
        ClipEvent::Told(_, result) => {
            extra.story_busy.set(false);
            match result {
                Ok(list) if list.is_empty() => {
                    extra.story_status.set(Some((true, "La IA no encontró una historia clara en este video. Podés decirle de qué querés que trate, o usar el tramo más intenso.".to_string())));
                }
                Ok(list) => {
                    extra.story_status.set(None);
                    extra.stories.set(Some(list.clone()));
                }
                Err(why) => extra.story_status.set(Some((false, format!("No se pudo armar: {why}")))),
            }
        }
        ClipEvent::LongDone(Ok(video)) => extra.long.set(Some(video.clone())),
        ClipEvent::Preparing { text, fraction } => extra.preparing.set(Some((text.clone(), *fraction))),
        ClipEvent::Prepared(result) => {
            extra.preparing.set(None);
            extra.prepare_error.set(result.as_ref().err().cloned());
            extra.ytdlp.set(hub::clip_ytdlp::version());
            clipper.ffmpeg.set(hub::clip_sources::has_ffmpeg());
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
        "ytdlp": extra.ytdlp.get(),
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

/// Los clips que salieron de un VOD o de un video de la compu.
fn clip_ids(clipper: &Clipper) -> HashSet<String> {
    clipper.engine.borrow().library.clips.iter().filter(|c| c["vod"].is_object()).filter_map(|c| c["id"].as_str().map(str::to_string)).collect()
}

/// Con el modo «recopilación», cada momento lleva más contexto y al terminar se unen solos.
fn plan_long(clipper: &Clipper, mode: &str, title: &str, seconds: f64) -> f64 {
    let long = hub::clip_long::minutes_of(mode).is_some();
    *clipper.extra.long_scan.borrow_mut() = long.then(|| (if title.trim().is_empty() { "Recopilación".to_string() } else { title.trim().to_string() }, clip_ids(clipper)));
    if long { seconds.max(hub::clip_long::MOMENT_SECONDS) } else { seconds }
}

/// De dónde sale el video: el archivo elegido, o el VOD `indice` de la lista.
fn source_of(clipper: &Clipper, args: &Value) -> Result<(Source, f64), String> {
    if let Some((path, length)) = clipper.extra.file_chosen.get() {
        return Ok((Source::File(path), length));
    }
    let index = args["indice"].as_u64().ok_or("Elegí un VOD de la lista o un video de tu compu.")? as usize;
    let vod = clipper.extra.vods.get().get(index).cloned().ok_or("Ese VOD ya no está en la lista.")?;
    let length = vod.duration;
    Ok((Source::Vod(Box::new(vod)), length))
}

/// De a un video: comparten la carpeta temporal y el botón de cancelar.
fn free(extra: &Extra) -> Result<(), String> {
    if extra.scanning.get() { Err("Ya hay un video analizándose.".into()) } else { Ok(()) }
}

fn hear(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let extra = &clipper.extra;
    free(extra)?;
    let (source, length) = source_of(clipper, args)?;
    let (model, language) = clipper.engine.borrow().speech();
    let talk = hub::whisper::ready(&model).then_some((model, language));
    reset_scan(extra, length, "Abriendo el video…");
    extra.heard.set(None);
    extra.stories.set(None);
    extra.story_status.set(None);
    extra.story_busy.set(false);
    *extra.heard_from.borrow_mut() = Some(source.clone());
    let folder = clipper.engine.borrow().library.folder.join("guiones");
    order(clipper, Order::Hear { source, talk, folder });
    Ok(Value::Null)
}

fn minutes_of(args: &Value) -> usize {
    args["minutos"].as_u64().unwrap_or(12).clamp(5, 40) as usize
}

fn tell(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let extra = &clipper.extra;
    let heard = extra.heard.get().ok_or("Primero hay que escuchar el video.")?;
    if extra.story_busy.get() {
        return Err("La IA ya está armando el guion.".into());
    }
    let mut ai = clipper.config.section("aichar", &hub::aichar::default_settings());
    if hub::aichar_llm::ready_provider(&ai).is_none() {
        return Err("Falta la clave de la IA: se carga en Personajes IA, IA y chat.".into());
    }
    if heard.lines.is_empty() {
        return Err("No hay nada transcripto: sin lo que se dijo, la IA no puede encontrar una historia.".into());
    }
    // Solo para este guion: no cambia el modelo de los personajes
    if let Some(model) = hub::aichar_llm::models(&ai).iter().find(|m| args["modelo"] == m.id) {
        let key = if ai["provider"] == "openai" { "openai_model" } else { "gemini_model" };
        ai[key] = json!(model.id);
    }
    extra.story_busy.set(true);
    extra.stories.set(None);
    extra.story_status.set(None);
    order(clipper, Order::Tell { heard, minutes: minutes_of(args), wish: args["tema"].as_str().unwrap_or("").chars().take(300).collect(), ai: Box::new(ai) });
    Ok(Value::Null)
}

fn intense(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let heard = clipper.extra.heard.get().ok_or("Primero hay que escuchar el video.")?;
    let story = hub::clip_story::most_intense(&heard, minutes_of(args)).ok_or("No se encontró ningún momento fuerte en este video.")?;
    clipper.extra.story_status.set(None);
    clipper.extra.stories.set(Some(vec![story]));
    Ok(Value::Null)
}

/// Lo que se dice cerca de una parte, para leerla y correr sus bordes de a un renglón.
fn story_text(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let heard = clipper.extra.heard.get().ok_or("Primero hay que escuchar el video.")?;
    let (from, until) = (args["desde"].as_f64().unwrap_or(0.0) - 45.0, args["hasta"].as_f64().unwrap_or(0.0) + 45.0);
    Ok(json!(heard.lines.iter().filter(|l| l.e >= from && l.s <= until).collect::<Vec<_>>()))
}

fn build_story(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let heard = clipper.extra.heard.get().ok_or("Primero hay que escuchar el video.")?;
    let source = clipper.extra.heard_from.borrow().clone().ok_or("Primero hay que escuchar el video.")?;
    let story = hub::clip_story::edited(&args["guion"], heard.seconds)?;
    let engine = clipper.engine.borrow();
    let mut base = engine.story_base(args["subtitulos"] == true);
    let (model, language) = engine.speech();
    base.folder = engine.library.exports_dir();
    let quality = clipper.form.values()["quality"].as_str().unwrap_or("best").to_string();
    drop(engine);
    clipper.export_started(&format!("Armando «{}»…", story.title));
    order(clipper, Order::Story(Box::new(Build { source, story, words: heard.words.clone(), talk: hub::whisper::ready(&model).then_some((model, language)), quality, base })));
    Ok(Value::Null)
}

pub(super) fn view_story(clipper: &Clipper) -> Value {
    let extra = &clipper.extra;
    let ai = clipper.config.section("aichar", &hub::aichar::default_settings());
    let heard = extra.heard.get();
    // El guion ocupa unos 8.000 tokens, contando lo que el modelo piensa
    let tokens = heard.as_ref().map_or(0, |h| hub::clip_story::tokens(h) + 900);
    let models: Vec<Value> = hub::aichar_llm::models(&ai).iter().map(|m| json!({ "id": m.id, "costo": m.cost(tokens, 8000), "gratis": m.free })).collect();
    let chosen = if ai["provider"] == "openai" { hub::aichar_llm::openai_model(&ai) } else { hub::aichar_llm::gemini_model(&ai) };
    json!({
        "modelo": chosen,
        "modelos": models,
        "ia": hub::aichar_llm::ready_provider(&ai),
        "escuchado": heard.map(|h| json!({ "titulo": h.title, "segundos": h.seconds, "palabras": h.words.len() })),
        "historias": extra.stories.get(),
        "pensando": extra.story_busy.get(),
        "estado": extra.story_status.get().map(|(ok, text)| json!({ "bien": ok, "texto": text })),
        "papeles": hub::clip_story::ROLES.iter().map(|(k, n)| json!([k, n])).collect::<Vec<_>>(),
    })
}

pub(super) fn view_long(clipper: &Clipper) -> Value {
    clipper.extra.long.get().map_or(Value::Null, |v| json!({ "nombre": v.name, "archivo": v.file, "segundos": v.seconds, "capitulos": v.chapters }))
}

fn upload_long(clipper: &Clipper) -> Result<Value, String> {
    if !youtube_connected(clipper) {
        return Err("Conectá tu cuenta de YouTube en Ajustes.".into());
    }
    let video = clipper.extra.long.get().ok_or("Todavía no armaste ningún video.")?;
    let youtube = clipper.form.values()["youtube"].clone();
    let description = [video.chapters.as_str(), youtube["description"].as_str().unwrap_or("")].into_iter().filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join("\n\n");
    order(clipper, Order::Upload { clip: video.name.clone(), file: PathBuf::from(video.file), title: video.name.chars().take(100).collect(), description, privacy: youtube["privacy"].as_str().unwrap_or("private").to_string() });
    Ok(Value::Null)
}

/// Qué falta para usar el Clipper entero y cómo va la bajada.
pub(super) fn view_prepare(clipper: &Clipper) -> Value {
    let (model, _) = clipper.engine.borrow().speech();
    let (ffmpeg, speech) = (clipper.ffmpeg.get(), hub::whisper::ready(&model));
    let engine = if hub::whisper::engine_dir().is_some() { 0 } else { hub::whisper::ENGINE_MB };
    let mb = if ffmpeg { 0 } else { hub::ffmpeg::DOWNLOAD_MB } + if speech { 0 } else { engine + hub::whisper::model_mb(&model) };
    json!({
        "ffmpeg": ffmpeg,
        "voz": speech,
        "mb": mb,
        "bajando": clipper.extra.preparing.get().map(|(texto, progreso)| json!({ "texto": texto, "progreso": progreso })),
        "error": clipper.extra.prepare_error.get(),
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
        "escuchar_video" => Some(hear(clipper, args)),
        "proponer_historias" => Some(tell(clipper, args)),
        "tramo_intenso" => Some(intense(clipper, args)),
        "texto_guion" => Some(story_text(clipper, args)),
        "armar_guion" => Some(build_story(clipper, args)),
        "cerrar_guion" => {
            clipper.extra.heard.set(None);
            clipper.extra.stories.set(None);
            clipper.extra.story_status.set(None);
            clipper.extra.story_busy.set(false);
            Some(Ok(Value::Null))
        }
        "subir_largo" => Some(upload_long(clipper)),
        "cerrar_largo" => {
            clipper.extra.long.set(None);
            Some(Ok(Value::Null))
        }
        "preparar" => {
            if clipper.extra.preparing.get().is_none() {
                clipper.extra.prepare_error.set(None);
                clipper.extra.preparing.set(Some(("Empezando la bajada".to_string(), 0.0)));
                order(clipper, Order::Prepare { model: clipper.engine.borrow().speech().0 });
            }
            Some(Ok(Value::Null))
        }
        "buscar_vods" => Some(find_vods(clipper, args)),
        "actualizar_ytdlp" => {
            if clipper.extra.preparing.get().is_none() {
                clipper.extra.prepare_error.set(None);
                clipper.extra.preparing.set(Some(("Actualizando yt-dlp".to_string(), 0.0)));
                order(clipper, Order::UpdateYtdlp);
            }
            Some(Ok(Value::Null))
        }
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
    if let Some(link) = hub::clip_web::parse_link(&query) {
        link?;
        // La primera vez se avisa qué se puede bajar y qué se va a instalar
        if clipper.form.values()["web_ok"] != true {
            if args["confirmado"] != true {
                let missing = if hub::clip_ytdlp::installed() { 0 } else { hub::clip_ytdlp::DOWNLOAD_MB } + if clipper.ffmpeg.get() { 0 } else { hub::ffmpeg::DOWNLOAD_MB };
                return Ok(json!({ "pedir_permiso_web": true, "mb": missing }));
            }
            clipper.form.set("web_ok", json!(true))?;
        }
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

/// Con qué escuchar lo que se dice, si está prendido.
fn talk_of(clipper: &Clipper, values: &Value) -> Option<(String, String)> {
    (values["talk"] != false).then(|| clipper.engine.borrow().speech())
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
    free(extra)?;
    let index = args["indice"].as_u64().ok_or("Elegí un VOD de la lista.")? as usize;
    let vod = extra.vods.get().get(index).cloned().ok_or("Ese VOD ya no está en la lista.")?;
    let values = clipper.form.values();
    let mode = valid_mode(args);
    let taste = clipper.engine.borrow().taste_of(&vod.source_id());
    clipper.form.set("vod_count", json!(mode))?;
    reset_scan(extra, vod.duration, "Abriendo el VOD…");
    let duration = plan_long(clipper, &mode, &vod.title, values["duration"].as_f64().unwrap_or(45.0));
    order(
        clipper,
        Order::ScanVod(Box::new(VodScan {
            vod,
            mode,
            sensitivity: values["sensitivity"].as_str().unwrap_or("normal").to_string(),
            quality: values["quality"].as_str().unwrap_or("best").to_string(),
            duration,
            after: values["after"].as_f64().unwrap_or(10.0),
            voice: values["voice"].as_bool().unwrap_or(true),
            people: values["people_clips"].as_bool().unwrap_or(true),
            taste,
            talk: talk_of(clipper, &values),
            folder: clipper.engine.borrow().library.folder.clone(),
        })),
    );
    Ok(Value::Null)
}

fn scan_file(clipper: &Clipper, args: &Value) -> Result<Value, String> {
    let extra = &clipper.extra;
    free(extra)?;
    let (path, length) = extra.file_chosen.get().ok_or("Elegí un video de tu compu primero.")?;
    let values = clipper.form.values();
    let mode = valid_mode(args);
    clipper.form.set("vod_count", json!(mode))?;
    reset_scan(extra, length, "Abriendo el video…");
    let name = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let duration = plan_long(clipper, &mode, &name, values["duration"].as_f64().unwrap_or(45.0));
    order(
        clipper,
        Order::ScanFile(Box::new(FileScan {
            path,
            mode,
            talk: talk_of(clipper, &values),
            sensitivity: values["sensitivity"].as_str().unwrap_or("normal").to_string(),
            duration,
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

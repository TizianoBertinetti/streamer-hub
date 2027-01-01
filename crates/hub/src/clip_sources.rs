//! Video del Clipper: graba canales de Kick en pedazos, lee su chat y corta y exporta con ffmpeg
//! (`app/clipper_sources.py`, `app/clip_render.py` y `app/clip_export.py`).

use crate::sync::LockExt;
use crate::clip_censor;
use crate::clip_subs::{self, AssPlan};
use crate::clip_timeline;
use crate::clip_long::{self, LongJob, LongVideo};
use crate::clip_story::{self, Build, Heard, Source as StorySource};
use crate::clipper::{ClipEvent, ExportJob, Order, SourceState, UploadPlan, YtOrder, OWN};
use crate::whisper::{Whisper, Word};
use crate::youtube_upload::YouTube;
use crate::obs::ObsCommand;
use futures_util::{SinkExt as _, StreamExt as _};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

/// Kick bloquea un User-Agent de Chrome si el pedido no viene de un Chrome de verdad: este corto pasa.
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)";
pub(crate) const VERTICAL: (i64, i64) = (1080, 1920);
pub const QUALITIES: [(&str, &str); 3] = [("best", "La mejor (fuente)"), ("720", "720p"), ("480", "480p")];
pub const LAYOUTS: [(&str, &str); 4] = [("original", "Original (horizontal)"), ("cam_top", "Vertical: cámara arriba y juego abajo"), ("blur", "Vertical: video al medio con fondo desenfocado"), ("crop", "Vertical: recorte del centro")];

/// «https://kick.com/Spreen» o «spreen» -> «spreen» (vacío si no parece un canal).
pub fn clean_slug(text: &str) -> String {
    static SLUG: OnceLock<Regex> = OnceLock::new();
    let re = SLUG.get_or_init(|| Regex::new(r"^(?:https?://)?(?:www\.)?(?:kick\.com/)?([A-Za-z0-9_\-]+)/?$").expect("expresión fija"));
    re.captures(text.trim()).map_or_else(String::new, |c| c[1].to_lowercase())
}

pub(crate) fn parse_time(text: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(text.trim()).ok().map(|t| t.timestamp_millis() as f64 / 1000.0)
}

pub(crate) fn join_url(base: &str, uri: &str) -> String {
    if let Ok(full) = reqwest::Url::parse(base).and_then(|b| b.join(uri)) {
        return full.into();
    }
    let path = base.split('?').next().unwrap_or(base);
    format!("{}/{uri}", path.rsplit_once('/').map_or(path, |(head, _)| head))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub url: String,
    pub height: i64,
    pub bandwidth: i64,
}

/// Lista maestra HLS -> variantes de mayor a menor.
pub fn parse_master(text: &str, base: &str) -> Vec<Variant> {
    static ATTR: OnceLock<Regex> = OnceLock::new();
    let re = ATTR.get_or_init(|| Regex::new(r#"([A-Z\-]+)=("[^"]*"|[^,]*)"#).expect("expresión fija"));
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut found: Vec<Variant> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.starts_with("#EXT-X-STREAM-INF"))
        .filter_map(|(index, line)| {
            let uri = lines[index + 1..].iter().find(|l| !l.is_empty() && !l.starts_with('#'))?;
            let attrs: HashMap<&str, &str> = re.captures_iter(line).filter_map(|c| Some((c.get(1)?.as_str(), c.get(2)?.as_str()))).collect();
            let height = attrs.get("RESOLUTION").and_then(|r| r.trim_matches('"').split('x').nth(1)?.parse().ok()).unwrap_or(0);
            Some(Variant { url: join_url(base, uri), height, bandwidth: attrs.get("BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0) })
        })
        .collect();
    found.sort_by_key(|v| std::cmp::Reverse((v.height, v.bandwidth)));
    found
}

pub fn pick_variant<'a>(variants: &'a [Variant], quality: &str) -> Option<&'a Variant> {
    match quality.parse::<i64>() {
        Ok(limit) => variants.iter().find(|v| v.height <= limit).or(variants.last()),
        Err(_) => variants.first(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub seq: i64,
    pub uri: String,
    pub duration: f64,
    pub at: Option<f64>,
}

/// Lista de un stream HLS -> (pedazos, duración objetivo, terminó).
pub fn parse_media(text: &str, base: &str) -> (Vec<Segment>, f64, bool) {
    // Con «inf», un negativo o un número enorme no se puede calcular cuánto esperar
    let seconds = |text: &str| text.trim().parse::<f64>().ok().filter(|d| (0.0..=600.0).contains(d));
    let (mut seq, mut target, mut ended) = (0, 2.0, false);
    let (mut duration, mut at) = (None, None);
    let mut segments: Vec<Segment> = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(value) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            seq = value.parse().unwrap_or(0);
        } else if let Some(value) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            target = seconds(value).unwrap_or(2.0);
        } else if let Some(value) = line.strip_prefix("#EXT-X-PROGRAM-DATE-TIME:") {
            at = parse_time(value);
        } else if let Some(value) = line.strip_prefix("#EXTINF:") {
            duration = value.split(',').next().and_then(seconds);
        } else if line.starts_with("#EXT-X-ENDLIST") {
            ended = true;
        } else if !line.is_empty() && !line.starts_with('#') {
            // Los que no traen hora la heredan del anterior
            let inherited = segments.last().and_then(|p| Some(p.at? + p.duration));
            segments.push(Segment { seq, uri: join_url(base, line), duration: duration.take().unwrap_or(target), at: at.take().or(inherited) });
            seq += 1;
        }
    }
    (segments, target, ended)
}

pub(crate) use crate::ffmpeg::tool;
pub use crate::ffmpeg::has_ffmpeg;

/// Para las pruebas que lo necesitan: en la PC se saltean si falta, en el CI no.
#[cfg(test)]
pub fn ffmpeg_for_tests() -> bool {
    let found = has_ffmpeg();
    assert!(found || std::env::var_os("CI").is_none(), "falta ffmpeg en el CI");
    found
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Probe {
    pub duration: f64,
    pub width: i64,
    pub height: i64,
    pub audio: bool,
    pub fps: f64,
}

pub fn probe(path: &Path) -> Probe {
    let output = tool("ffprobe").args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"]).arg(path).output();
    let data: Value = output.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or(Value::Null);
    let streams = data["streams"].as_array().cloned().unwrap_or_default();
    let video = streams.iter().find(|s| s["codec_type"] == "video");
    Probe {
        duration: data["format"]["duration"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0.0),
        width: video.and_then(|v| v["width"].as_i64()).unwrap_or(0),
        height: video.and_then(|v| v["height"].as_i64()).unwrap_or(0),
        fps: video.and_then(|v| v["avg_frame_rate"].as_str()?.split_once('/')).and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok().filter(|b| *b > 0.0)?)).unwrap_or(0.0),
        audio: streams.iter().any(|s| s["codec_type"] == "audio"),
    }
}

/// Corta sin recodificar: rápido, arranca en el keyframe más cercano.
pub fn cut_copy(src: &Path, dest: &Path, start: f64, duration: f64) -> Result<(), String> {
    let output = tool("ffmpeg")
        .args(["-y", "-v", "error", "-ss", &format!("{:.3}", start.max(0.0)), "-i"])
        .arg(src)
        .args(["-t", &format!("{duration:.3}"), "-map", "0:v:0?", "-map", "0:a:0?", "-c", "copy", "-movflags", "+faststart"])
        .arg(dest)
        .output()
        .map_err(|_| "falta ffmpeg: bajalo desde el Clipper".to_string())?;
    if output.status.success() && dest.is_file() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(error.lines().last().unwrap_or("ffmpeg no generó el archivo").to_string())
}

pub fn make_thumb(src: &Path, at: f64) {
    let _ = tool("ffmpeg").args(["-y", "-v", "error", "-ss", &format!("{at:.2}"), "-i"]).arg(src).args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "4"]).arg(src.with_extension("jpg")).output();
}

fn even(value: f64) -> i64 {
    let rounded = value.round() as i64;
    rounded - rounded % 2
}

pub(crate) fn rect_px(rect: [f64; 4], w: i64, h: i64) -> (i64, i64, i64, i64) {
    let [x, y, rw, rh] = rect.map(|v| v.clamp(0.0, 1.0));
    let (rw, rh) = (rw.max(0.02), rh.max(0.02));
    let (fw, fh) = (w as f64, h as f64);
    (even(x * fw), even(y * fh), even(rw.min(1.0 - x) * fw).max(2), even(rh.min(1.0 - y) * fh).max(2))
}

/// Recorte con esa proporción. Sin zona, el más grande que entra, al centro.
pub(crate) fn fit_crop(zone: Option<[f64; 4]>, w: i64, h: i64, aspect: f64) -> (i64, i64, i64, i64) {
    let (fw, fh) = (w as f64, h as f64);
    let (mut cw, mut ch) = if fw / fh < aspect { (fw, fw / aspect) } else { (fh * aspect, fh) };
    let (mut cx, mut cy) = (fw / 2.0, fh / 2.0);
    if let Some(zone) = zone {
        let (zx, zy, zw, zh) = rect_px(zone, w, h);
        (cx, cy) = ((zx + zw / 2) as f64, (zy + zh / 2) as f64);
        cw = cw.min((zw as f64).max(zh as f64 * aspect));
        ch = cw / aspect;
    }
    let (cw, ch) = (even(cw).max(2), even(ch).max(2));
    (even((cx - cw as f64 / 2.0).max(0.0).min((w - cw) as f64)), even((cy - ch as f64 / 2.0).max(0.0).min((h - ch) as f64)), cw, ch)
}

pub(crate) fn cam_height(cam: [f64; 4], w: i64, h: i64) -> i64 {
    let (_, _, cw, ch) = rect_px(cam, w, h);
    let (vw, vh) = (VERTICAL.0 as f64, VERTICAL.1 as f64);
    even((vw * ch as f64 / cw.max(1) as f64).max(vh * 0.25).min(vh * 0.5))
}

/// El filtro de video que deja la salida en `[v]`, con los textos si los hay.
pub fn video_filter(job: &ExportJob, w: i64, h: i64, ass: Option<&str>) -> String {
    let mut filter = base_filter(job, w, h);
    if !job.zooms.is_empty() {
        let (ow, oh) = output_size(job, w, h);
        let timeline = clip_timeline::segments(job.start, job.end, &job.cuts, &job.speeds);
        filter = format!("{}[vz];{}", filter.trim_end_matches("[v]"), clip_timeline::zoom_filter(&job.zooms, &timeline, "vz", "v", ow, oh));
    }
    if let Some(logo) = &job.brand.logo {
        // El logo es la última entrada: va encima del video y debajo de los textos
        let (ow, oh) = output_size(job, w, h);
        let width = even(ow as f64 * logo.size);
        filter = format!("{}[vl];[{}:v]format=rgba,scale={width}:-1,colorchannelmixer=aa={:.2}[lg];[vl][lg]overlay={:.0}-w/2:{:.0}-h/2,format=yuv420p[v]", filter.trim_end_matches("[v]"), logo_input(job), logo.opacity, ow as f64 * logo.x, oh as f64 * logo.y);
    }
    if let Some(outro) = &job.brand.outro {
        // La placa del final: el último cuadro, quieto y oscurecido
        filter = format!("{},tpad=stop_mode=clone:stop_duration={:.3},drawbox=c=black@0.82:t=fill:enable='gte(t,{:.3})'[v]", filter.trim_end_matches("[v]"), outro.seconds, export_length(job));
    }
    match ass {
        Some(name) => format!("{},ass={name}[v]", filter.trim_end_matches("[v]")),
        None => filter,
    }
}

/// La música que existe de verdad.
fn music_of(job: &ExportJob) -> Option<&(PathBuf, f64)> {
    job.music.as_ref().filter(|(file, _)| file.is_file())
}

/// Qué número de entrada le toca al logo: después del clip, la música y los sonidos.
fn logo_input(job: &ExportJob) -> usize {
    1 + usize::from(music_of(job).is_some()) + job.sounds.len()
}

fn base_filter(job: &ExportJob, w: i64, h: i64) -> String {
    let (vw, vh) = VERTICAL;
    let aspect = vw as f64 / vh as f64;
    match (job.layout.as_str(), job.cam) {
        ("cam_top", Some(cam)) => {
            let top = cam_height(cam, w, h);
            let (cx, cy, cw, ch) = rect_px(cam, w, h);
            let (gx, gy, gw, gh) = fit_crop(job.game, w, h, vw as f64 / (vh - top) as f64);
            format!("[0:v]split=2[c][g];[c]crop={cw}:{ch}:{cx}:{cy},scale={vw}:{top}:force_original_aspect_ratio=increase,crop={vw}:{top},setsar=1[top];[g]crop={gw}:{gh}:{gx}:{gy},scale={vw}:{},setsar=1[bottom];[top][bottom]vstack=inputs=2,format=yuv420p[v]", vh - top)
        }
        ("blur", _) => format!("[0:v]split=2[b][f];[b]scale={}:{}:force_original_aspect_ratio=increase,crop={}:{},boxblur=10:2,scale={vw}:{vh},setsar=1[bg];[f]scale={vw}:-2,setsar=1[fg];[bg][fg]overlay=(W-w)/2:(H-h)/2,format=yuv420p[v]", vw / 4, vh / 4, vw / 4, vh / 4),
        ("crop", _) if !job.follow.is_empty() => {
            // Todo el alto, y la x sigue a la cara (en el tiempo del video ya cortado)
            let (_, gy, gw, gh) = fit_crop(None, w, h, aspect);
            let timeline = clip_timeline::segments(job.start, job.end, &job.cuts, &job.speeds);
            let x = crate::clip_track::x_expression(&job.follow, &timeline, w, gw);
            format!("[0:v]crop={gw}:{gh}:'{x}':{gy},scale={vw}:{vh},setsar=1,format=yuv420p[v]")
        }
        ("crop" | "cam_top", _) => {
            let (gx, gy, gw, gh) = fit_crop(job.crop.or(job.game), w, h, aspect);
            format!("[0:v]crop={gw}:{gh}:{gx}:{gy},scale={vw}:{vh},setsar=1,format=yuv420p[v]")
        }
        _ => match job.frame {
            Some((fw, fh, fps)) => format!("[0:v]scale={fw}:{fh}:force_original_aspect_ratio=decrease,pad={fw}:{fh}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={fps},format=yuv420p[v]"),
            None => "[0:v]format=yuv420p[v]".to_string(),
        },
    }
}

fn encoder_args(name: &str, quality: &str) -> Vec<String> {
    let (rate, peak, crf) = if quality == "media" { ("6M", "9M", 25) } else { ("10M", "14M", 21) };
    let list: Vec<String> = match name {
        "h264_nvenc" => vec!["-c:v", name, "-preset", "p5", "-rc", "vbr", "-cq", &(crf + 2).to_string(), "-b:v", rate, "-maxrate", peak].into_iter().map(str::to_string).collect(),
        "h264_amf" => ["-c:v", name, "-quality", "quality", "-rc", "vbr_peak", "-b:v", rate, "-maxrate", peak].map(str::to_string).to_vec(),
        "h264_qsv" => ["-c:v", name, "-b:v", rate, "-maxrate", peak].map(str::to_string).to_vec(),
        _ => vec!["-c:v", "libx264", "-preset", "veryfast", "-crf", &crf.to_string(), "-maxrate", peak, "-bufsize", peak].into_iter().map(str::to_string).collect(),
    };
    list
}

/// Codificadores H.264 que andan en esta compu, del más rápido al más compatible.
fn encoders() -> Vec<String> {
    static FOUND: OnceLock<Vec<String>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let listed = tool("ffmpeg").args(["-hide_banner", "-encoders"]).output().map_or_else(|_| String::new(), |o| String::from_utf8_lossy(&o.stdout).to_string());
            let works = |name: &str| tool("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "color=c=black:s=320x240:d=0.2", "-frames:v", "2", "-c:v", name, "-f", "null", "-"]).output().is_ok_and(|o| o.status.success());
            let mut list: Vec<String> = ["h264_nvenc", "h264_amf", "h264_qsv"].iter().filter(|name| listed.contains(&format!(" {name} ")) && works(name)).map(ToString::to_string).collect();
            list.push("libx264".to_string());
            list
        })
        .clone()
}

/// Archivo de la exportación, sin pisar una anterior.
pub fn export_path(name: &str, layout: &str, folder: &Path) -> PathBuf {
    let clean: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = clean.trim_matches([' ', '.']).chars().take(80).collect();
    let clean = if clean.is_empty() { "clip".to_string() } else { clean };
    let base = format!("{clean} - {}", if layout == "original" { "horizontal" } else { "vertical" });
    let mut path = folder.join(format!("{base}.mp4"));
    let mut number = 2;
    while path.exists() {
        path = folder.join(format!("{base} ({number}).mp4"));
        number += 1;
    }
    path
}

/// El tamaño del video exportado.
fn output_size(job: &ExportJob, w: i64, h: i64) -> (i64, i64) {
    if let Some((w, h, _)) = job.frame {
        (w, h)
    } else if job.layout == "original" {
        (w, h)
    } else {
        VERTICAL
    }
}

/// Cuánto dura el video exportado.
pub fn export_length(job: &ExportJob) -> f64 {
    clip_timeline::total(&clip_timeline::segments(job.start, job.end, &job.cuts, &job.speeds)).max(0.1)
}

/// Lo mismo, con la placa del final.
pub fn full_length(job: &ExportJob) -> f64 {
    export_length(job) + job.brand.outro.as_ref().map_or(0.0, |o| o.seconds)
}

/// Un volumen que no va a ningún lado: solo pone el audio en el formato de la mezcla.
const STEREO: &str = "aformat=sample_rates=48000:channel_layouts=stereo";
/// El pitido: tono y volumen.
const BLEEP_HZ: u32 = 1000;
const BLEEP_VOLUME: f64 = 0.16;

/// Los tramos con pitido, en segundos del video final.
fn bleeps(job: &ExportJob) -> Vec<(f64, f64)> {
    let timeline = clip_timeline::segments(job.start, job.end, &job.cuts, &job.speeds);
    let at = |t: f64| clip_timeline::out_time(&timeline, t);
    clip_censor::ranges(&job.words, &job.censor).into_iter().map(|(s, e)| (at(s), at(e))).filter(|(s, e)| e - s > 0.02).collect()
}

/// El audio de la exportación, que queda en `[a]`: el clip, la música, los sonidos y el pitido.
/// `None`: el del clip va como está.
fn audio_graph(job: &ExportJob, has_audio: bool, source: &str, mut clip: Vec<String>) -> Option<String> {
    let (kept, full) = (export_length(job), full_length(job));
    let timeline = clip_timeline::segments(job.start, job.end, &job.cuts, &job.speeds);
    let bleeps = if has_audio { bleeps(job) } else { Vec::new() };
    let inside = bleeps.iter().map(|(s, e)| format!("between(t,{s:.3},{e:.3})")).collect::<Vec<_>>().join("+");
    if !bleeps.is_empty() {
        clip.push(format!("volume=0:enable='{inside}'"));
    }
    if full > kept {
        clip.push(format!("apad=whole_dur={full:.3}"));
    }
    let mut after = Vec::new();
    if job.norm {
        after.push("loudnorm=I=-14:TP=-1.5:LRA=11".to_string());
    }
    if job.fade {
        after.push(format!("afade=t=in:d=0.15,afade=t=out:st={:.3}:d=0.35", (full - 0.35).max(0.0)));
    }
    let music = music_of(job);
    if !has_audio && job.frame.is_some() && music.is_none() && job.sounds.is_empty() {
        // Para pegarlo con los demás, todos tienen que tener audio
        return Some(format!("anullsrc=r=48000:cl=stereo,atrim=0:{full:.3}[a]"));
    }
    if music.is_none() && job.sounds.is_empty() && bleeps.is_empty() {
        if !has_audio || (clip.is_empty() && after.is_empty() && source == "[0:a:0]") {
            return None;
        }
        clip.extend(after);
        return Some(format!("{source}{}[a]", if clip.is_empty() { "anull".to_string() } else { clip.join(",") }));
    }
    clip.push(STEREO.to_string());
    // Sin audio en el clip, un silencio de ese largo lleva el tiempo
    let base = if has_audio { format!("{source}{}", clip.join(",")) } else { format!("anullsrc=r=48000:cl=stereo,atrim=0:{full:.3}") };
    let mut graph = Vec::new();
    let mut mixed = vec!["[am]".to_string()];
    match music {
        Some((_, volume)) => {
            let (from, until) = job.music_span.map_or((0.0, full), |(s, e)| (clip_timeline::out_time(&timeline, s), if e >= job.end - 0.05 { full } else { clip_timeline::out_time(&timeline, e) }));
            let length = (until - from).max(0.1);
            let delay = if from > 0.01 { format!(",adelay={:.0}:all=1", from * 1000.0) } else { String::new() };
            // La música baja sola cuando hay voz (compresión por la voz del clip)
            graph.push(format!("{base},asplit=2[am][ak]"));
            graph.push(format!("[1:a:0]volume={volume:.2},atrim=0:{length:.3},asetpts=PTS-STARTPTS,afade=t=out:st={:.3}:d=0.4{delay},{STEREO},apad=whole_dur={full:.3}[mu];[mu][ak]sidechaincompress=threshold=0.03:ratio=10:attack=20:release=400[md]", (length - 0.4).max(0.0)));
            mixed.push("[md]".to_string());
        }
        None => graph.push(format!("{base}[am]")),
    }
    let first = 1 + usize::from(music.is_some());
    for (index, (_, at, volume)) in job.sounds.iter().enumerate() {
        graph.push(format!("[{}:a:0]volume={volume:.2},{STEREO},adelay={:.0}:all=1[fx{index}]", first + index, clip_timeline::out_time(&timeline, *at) * 1000.0));
        mixed.push(format!("[fx{index}]"));
    }
    if !bleeps.is_empty() {
        graph.push(format!("aevalsrc='{BLEEP_VOLUME}*sin(2*PI*{BLEEP_HZ}*t)*({inside})':s=48000:d={full:.3},{STEREO}[bp]"));
        mixed.push("[bp]".to_string());
    }
    let mix = format!("{}amix=inputs={}:duration=first:normalize=0", mixed.join(""), mixed.len());
    graph.push(format!("{mix}{}[a]", after.iter().map(|f| format!(",{f}")).collect::<String>()));
    Some(graph.join(";"))
}

fn export_args(job: &ExportJob, info: Probe, dest: &Path, encoder: &str, ass: Option<&str>) -> Vec<String> {
    let duration = (job.end - job.start).max(0.1);
    let mut filter = video_filter(job, info.width, info.height, ass);
    // De dónde sale el audio del clip y lo que se le hace antes de mezclarlo
    let (mut source, mut before): (String, Vec<String>) = ("[0:a:0]".to_string(), Vec::new());
    if !job.speeds.is_empty() {
        // Con velocidades, cada tramo se corta, se estira y se vuelve a pegar
        let timeline = clip_timeline::segments(job.start, job.end, &job.cuts, &job.speeds);
        let n = timeline.len();
        let mut graph: Vec<String> = vec![format!("[0:v]split={n}{}", (0..n).map(|i| format!("[sv{i}]")).collect::<String>())];
        if info.audio {
            graph.push(format!("[0:a:0]asplit={n}{}", (0..n).map(|i| format!("[sa{i}]")).collect::<String>()));
        }
        let mut joined = String::new();
        for (i, (a, b, v)) in timeline.iter().enumerate() {
            let (a, b) = (a - job.start, b - job.start);
            graph.push(format!("[sv{i}]trim=start={a:.3}:end={b:.3},setpts=(PTS-STARTPTS)/{v}[tv{i}]"));
            joined.push_str(&format!("[tv{i}]"));
            if info.audio {
                let tempo = if (v - 1.0).abs() < 1e-6 { "anull".to_string() } else { format!("atempo={v}") };
                graph.push(format!("[sa{i}]atrim=start={a:.3}:end={b:.3},asetpts=PTS-STARTPTS,{tempo}[ta{i}]"));
                joined.push_str(&format!("[ta{i}]"));
            }
        }
        graph.push(if info.audio { format!("{joined}concat=n={n}:v=1:a=1[vc][ac]") } else { format!("{joined}concat=n={n}:v=1:a=0[vc]") });
        filter = format!("{};{}", graph.join(";"), filter.replacen("[0:v]", "[vc]", 1));
        source = "[ac]".to_string();
    } else if !job.cuts.is_empty() {
        // Con -ss antes de -i los tiempos arrancan en 0: los tramos van relativos al inicio
        let gone = job.cuts.iter().map(|(a, b)| format!("between(t,{:.3},{:.3})", a - job.start, b - job.start)).collect::<Vec<_>>().join("+");
        filter = filter.replacen("[0:v]", &format!("[0:v]select='not({gone})',setpts=N/FRAME_RATE/TB[v0];[v0]"), 1);
        before.push(format!("aselect='not({gone})',asetpts=N/SR/TB"));
    }
    let mut args: Vec<String> = ["-y", "-hide_banner", "-v", "error", "-progress", "pipe:1", "-nostats", "-ss"].map(str::to_string).to_vec();
    args.extend([format!("{:.3}", job.start.max(0.0)), "-t".to_string(), format!("{duration:.3}"), "-i".to_string(), job.src.display().to_string()]);
    if let Some((file, _)) = music_of(job) {
        args.extend(["-stream_loop".to_string(), "-1".to_string(), "-i".to_string(), file.display().to_string()]);
    }
    for (file, _, _) in &job.sounds {
        args.extend(["-i".to_string(), file.display().to_string()]);
    }
    if let Some(logo) = &job.brand.logo {
        args.extend(["-i".to_string(), logo.file.display().to_string()]);
    }
    match audio_graph(job, info.audio, &source, before) {
        Some(audio) => args.extend(["-filter_complex".to_string(), format!("{filter};{audio}"), "-map".to_string(), "[v]".to_string(), "-map".to_string(), "[a]".to_string()]),
        None => args.extend(["-filter_complex".to_string(), filter, "-map".to_string(), "[v]".to_string(), "-map".to_string(), "0:a:0?".to_string()]),
    }
    args.extend(encoder_args(encoder, &job.quality));
    args.extend(["-c:a", "aac", "-b:a", "160k", "-ar", "48000", "-ac", "2", "-movflags", "+faststart"].map(str::to_string));
    args.push(dest.display().to_string());
    args
}

/// Donde quedan las vistas previas y los archivos a medio hacer.
pub fn work_folder() -> PathBuf {
    std::env::temp_dir().join("streamer_hub_clipper_rs").join("trabajo")
}

/// Borra lo que haya quedado de otro día: un corte de luz puede dejar videos a medio armar.
fn sweep(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > Duration::from_secs(86_400)));
        if old {
            let path = entry.path();
            let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
        }
    }
}

/// Escribe el .ass del clip. Devuelve su nombre, o `None` si no lleva textos. La vista previa y la
/// exportación usan otro `prefix`: corren a la vez.
fn write_ass(job: &ExportJob, info: Probe, folder: &Path, prefix: &str) -> Result<Option<String>, String> {
    let mut groups = if job.subs { clip_subs::lines_for(&job.words, clip_subs::words_per_line(&job.texts), job.subs_text.as_deref(), job.subs_lines) } else { Vec::new() };
    for group in &mut groups {
        group.words = clip_censor::masked(&group.words, &job.censor);
    }
    let rows = job.brand.outro.as_ref().map(|o| (o.seconds, o.rows.as_slice()));
    if groups.is_empty() && rows.is_none() && job.title.is_empty() && clip_subs::notes(&job.texts).is_empty() && clip_subs::chat_of(&job.texts).is_empty() {
        return Ok(None);
    }
    let (width, height) = output_size(job, info.width, info.height);
    let plan = AssPlan { width, height, start: job.start, end: job.end, style: &job.style, title: &job.title, upper: job.upper, cuts: &job.cuts, speeds: &job.speeds, outro: rows };
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let name = format!("{prefix}_{}.ass", job.clip.chars().filter(char::is_ascii_alphanumeric).collect::<String>());
    std::fs::write(folder.join(&name), clip_subs::build_ass(&groups, &plan, &job.texts)).map_err(|e| e.to_string())?;
    Ok(Some(name))
}

/// Corre ffmpeg avisando cómo va (`total`: lo que dura el resultado). Si falla o lo cancelan, borra lo que haya quedado.
fn run_ffmpeg(args: &[String], dest: &Path, total: f64, cancel: &AtomicBool, progress: &dyn Fn(f64)) -> Result<(), String> {
    let total = total.max(0.1);
    let mut child = tool("ffmpeg").current_dir(work_folder()).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| "falta ffmpeg: bajalo desde el Clipper".to_string())?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let errors = std::thread::spawn(move || stderr.map(|s| BufReader::new(s).lines().map_while(Result::ok).last().unwrap_or_default()).unwrap_or_default());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in stdout.into_iter().flat_map(|s| BufReader::new(s).lines().map_while(Result::ok)) {
            let _ = sender.send(line);
        }
    });
    let status = loop {
        while let Ok(line) = receiver.try_recv() {
            if let Some(value) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
                progress((value / 1e6 / total).clamp(0.0, 1.0));
            }
        }
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(dest);
            return Err("Cancelado.".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(dest);
                return Err(e.to_string());
            }
        }
    };
    if status.success() && dest.is_file() {
        return Ok(());
    }
    let _ = std::fs::remove_file(dest);
    let why = errors.join().unwrap_or_default();
    Err(if why.is_empty() { "ffmpeg no generó el archivo".to_string() } else { why })
}

/// Exporta un clip probando los codificadores. Corre en un hilo.
pub(crate) fn encode(job: &ExportJob, cancel: &AtomicBool, progress: &dyn Fn(f64, String)) -> Result<PathBuf, String> {
    let info = probe(&job.src);
    if info.width == 0 {
        return Err("no se pudo leer el video".to_string());
    }
    std::fs::create_dir_all(&job.folder).map_err(|e| e.to_string())?;
    let dest = export_path(&job.name, &job.layout, &job.folder);
    let folder = work_folder();
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let ass = write_ass(job, info, &folder, "subs")?;
    let result = encode_with(job, info, &dest, ass.as_deref(), cancel, progress);
    drop_ass(ass);
    result.map(|()| dest)
}

/// Los textos ya usados no quedan en la carpeta temporal.
fn drop_ass(name: Option<String>) {
    if let Some(name) = name {
        let _ = std::fs::remove_file(work_folder().join(name));
    }
}

fn encode_with(job: &ExportJob, info: Probe, dest: &Path, ass: Option<&str>, cancel: &AtomicBool, progress: &dyn Fn(f64, String)) -> Result<(), String> {
    let mut last = String::new();
    for encoder in encoders() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelado.".to_string());
        }
        match run_ffmpeg(&export_args(job, info, dest, &encoder, ass), dest, full_length(job), cancel, &|f| progress(f, format!("Exportando con {encoder}…"))) {
            Ok(()) => return Ok(()),
            Err(why) => last = why,
        }
    }
    Err(last)
}

/// Exporta cada momento con el mismo formato, los pega y les pone los capítulos. Corre en un hilo.
fn encode_long(job: &LongJob, cancel: &AtomicBool, progress: &dyn Fn(f64, String)) -> Result<LongVideo, String> {
    let infos: Vec<Probe> = job.parts.iter().map(|(_, part)| probe(&part.src)).collect();
    if let Some(bad) = infos.iter().position(|i| i.width == 0) {
        return Err(format!("no se pudo leer el video de «{}»", job.parts[bad].0));
    }
    let frame = clip_long::frame_for(&infos.iter().map(|i| (i.height, i.fps)).collect::<Vec<_>>());
    let folder = work_folder().join(format!("unir_{}", crate::clipper::clip_id(crate::summary::now_secs())));
    std::fs::create_dir_all(&folder).and_then(|()| std::fs::create_dir_all(&job.folder)).map_err(|e| e.to_string())?;
    let result = encode_parts(job, &infos, frame, &folder, cancel, progress);
    let _ = std::fs::remove_dir_all(&folder);
    result
}

fn encode_parts(job: &LongJob, infos: &[Probe], frame: (i64, i64, i64), folder: &Path, cancel: &AtomicBool, progress: &dyn Fn(f64, String)) -> Result<LongVideo, String> {
    let parts: Vec<ExportJob> = job.parts.iter().enumerate().map(|(i, (_, part))| ExportJob { clip: format!("largo{i}"), frame: Some(frame), ..part.clone() }).collect();
    let total: f64 = parts.iter().map(full_length).sum();
    let mut last = String::new();
    // Todos los pedazos con el mismo codificador: si no, no se pueden pegar sin comprimir de nuevo
    'encoders: for encoder in encoders() {
        let mut done = 0.0;
        for (i, (part, info)) in parts.iter().zip(infos).enumerate() {
            let length = full_length(part);
            let dest = folder.join(format!("{i}.mp4"));
            let ass = write_ass(part, *info, &work_folder(), "largo")?;
            let args = export_args(part, *info, &dest, &encoder, ass.as_deref());
            let run = run_ffmpeg(&args, &dest, length, cancel, &|f| progress((done + f * length) / total * 0.97, format!("Parte {} de {}…", i + 1, parts.len())));
            drop_ass(ass);
            if let Err(why) = run {
                if cancel.load(Ordering::Relaxed) {
                    return Err(why);
                }
                last = why;
                continue 'encoders;
            }
            done += length;
        }
        return join_parts(job, folder, parts.len(), cancel, progress);
    }
    Err(last)
}

fn join_parts(job: &LongJob, folder: &Path, count: usize, cancel: &AtomicBool, progress: &dyn Fn(f64, String)) -> Result<LongVideo, String> {
    progress(0.97, "Uniendo las partes…".to_string());
    // Lo que duran de verdad: los capítulos tienen que caer justo
    let lengths: Vec<(String, f64)> = (0..count).map(|i| (job.parts[i].0.clone(), probe(&folder.join(format!("{i}.mp4"))).duration)).collect();
    let seconds: f64 = lengths.iter().map(|l| l.1).sum();
    let chapters = clip_long::chapters(&lengths);
    let write = |name: &str, text: String| std::fs::write(folder.join(name), text).map_err(|e| e.to_string());
    write("lista.txt", (0..count).map(|i| format!("file '{i}.mp4'\n")).collect())?;
    write("capitulos.txt", clip_long::metadata(&chapters, seconds))?;
    let dest = export_path(&job.name, "original", &job.folder);
    let file = |name: &str| folder.join(name).display().to_string();
    let args = ["-y", "-hide_banner", "-v", "error", "-progress", "pipe:1", "-nostats", "-f", "concat", "-safe", "0", "-i", &file("lista.txt"), "-f", "ffmetadata", "-i", &file("capitulos.txt"), "-map", "0", "-map_metadata", "1", "-map_chapters", "1", "-c", "copy", "-movflags", "+faststart", &dest.display().to_string()].map(str::to_string);
    run_ffmpeg(&args, &dest, seconds, cancel, &|f| progress(0.97 + f * 0.03, "Uniendo las partes…".to_string()))?;
    let text = clip_long::chapters_text(&chapters);
    let _ = std::fs::write(dest.with_extension("txt"), &text);
    Ok(LongVideo { name: job.name.clone(), file: dest.display().to_string(), seconds, chapters: text })
}

/// Un cuadro de cómo va a salir la exportación, con sus textos.
fn preview_png(job: &ExportJob, at: f64) -> Option<PathBuf> {
    let info = probe(&job.src);
    if info.width == 0 {
        return None;
    }
    let folder = work_folder();
    std::fs::create_dir_all(&folder).ok()?;
    // Los textos se arman para los segundos que siguen a este cuadro
    let mut part = ExportJob { start: at, end: at + 5.0, cuts: Vec::new(), speeds: Vec::new(), music: None, sounds: Vec::new(), ..job.clone() };
    part.brand.outro = None;
    let ass = write_ass(&part, info, &folder, "vista").ok()?;
    let (width, height) = output_size(job, info.width, info.height);
    let shown = if height > width { 200 } else { 330 };
    let filter = video_filter(&part, info.width, info.height, ass.as_deref());
    let filter = format!("{},scale={shown}:-2[v]", filter.trim_end_matches("[v]"));
    let name: String = job.clip.chars().filter(char::is_ascii_alphanumeric).collect();
    let dest = folder.join(format!("vista_{name}.png"));
    let done = tool("ffmpeg").current_dir(&folder).args(["-y", "-v", "error", "-ss", &format!("{:.3}", at.max(0.0)), "-i"]).arg(&job.src).args(part.brand.logo.iter().flat_map(|l| ["-i".into(), l.file.clone().into_os_string()])).args(["-filter_complex", &filter, "-map", "[v]", "-frames:v", "1"]).arg(&dest).output();
    drop_ass(ass);
    let done = done.ok()?;
    (done.status.success() && dest.is_file()).then_some(dest)
}

/// Pasa a texto el audio de un clip.
pub(crate) async fn transcribe(whisper: &Whisper, src: &Path, model: &str, language: &str, gentle: bool) -> Result<Vec<Word>, String> {
    let folder = work_folder();
    tokio::fs::create_dir_all(&folder).await.map_err(|e| e.to_string())?;
    // Un nombre por llamada: puede haber una exportación y un «Transcribir» a la vez
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let audio = folder.join(format!("audio_{}_{}.f32", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let (input, output) = (src.to_path_buf(), audio.clone());
    let done = tokio::task::spawn_blocking(move || tool("ffmpeg").args(["-y", "-v", "error", "-i"]).arg(input).args(["-map", "0:a:0", "-ac", "1", "-ar", "16000", "-f", "f32le"]).arg(output).output()).await.map_err(|e| e.to_string())?.map_err(|_| "falta ffmpeg".to_string())?;
    if !done.status.success() {
        let _ = tokio::fs::remove_file(&audio).await;
        return Err("El clip no tiene audio.".to_string());
    }
    let result = whisper.transcribe_as(&audio, model, language, true, gentle).await.map(|t| t.words);
    let _ = tokio::fs::remove_file(&audio).await;
    result
}

/// Los últimos minutos del stream en disco.
pub struct SegmentBuffer {
    folder: PathBuf,
    pub keep: f64,
    items: VecDeque<(i64, f64, f64, PathBuf)>,
}

impl SegmentBuffer {
    fn new(folder: PathBuf, keep: f64) -> Self {
        let _ = std::fs::remove_dir_all(&folder);
        let _ = std::fs::create_dir_all(&folder);
        SegmentBuffer { folder, keep, items: VecDeque::new() }
    }

    /// `false` si no se pudo escribir (disco lleno, casi siempre).
    fn add(&mut self, seq: i64, at: f64, duration: f64, data: &[u8]) -> bool {
        let path = self.folder.join(format!("{seq}.ts"));
        if std::fs::write(&path, data).is_err() {
            let _ = std::fs::remove_file(&path);
            return false;
        }
        // Otra transmisión o un salto: lo viejo ya no sirve para cortar junto con lo nuevo
        if self.items.back().is_some_and(|last| at < last.1 - 1.0 || seq <= last.0) {
            self.items.drain(..).for_each(|item| {
                let _ = std::fs::remove_file(item.3);
            });
        }
        self.items.push_back((seq, at, duration, path));
        while let (Some(first), Some(last)) = (self.items.front(), self.items.back()) {
            if last.1 + last.2 - first.1 <= self.keep {
                break;
            }
            if let Some(item) = self.items.pop_front() {
                let _ = std::fs::remove_file(item.3);
            }
        }
        true
    }

    pub fn span(&self) -> Option<(f64, f64)> {
        Some((self.items.front()?.1, self.items.back().map(|l| l.1 + l.2)?))
    }

    fn covering(&self, start: f64, end: f64) -> Vec<(f64, PathBuf)> {
        self.items.iter().filter(|i| i.1 + i.2 > start && i.1 < end).map(|i| (i.1, i.3.clone())).collect()
    }
}

pub(crate) fn cut_segments(segments: &[(f64, PathBuf)], start: f64, end: f64, dest: &Path) -> Result<(), String> {
    let temp = dest.with_extension("ts");
    let mut joined = std::fs::File::create(&temp).map_err(|e| e.to_string())?;
    for (_, path) in segments {
        // Un pedazo que ya se borró del buffer no frena el corte
        let Ok(mut piece) = std::fs::File::open(path) else { continue };
        if let Err(e) = std::io::copy(&mut piece, &mut joined) {
            let _ = std::fs::remove_file(&temp);
            return Err(e.to_string());
        }
    }
    drop(joined);
    let first = segments.first().map_or(start, |s| s.0);
    let result = cut_copy(&temp, dest, start - first, end - start.max(first));
    let _ = std::fs::remove_file(temp);
    result
}

type Emit = Arc<dyn Fn(ClipEvent) + Send + Sync>;

async fn fetch(client: &reqwest::Client, url: &str) -> Result<String, Option<u16>> {
    let response = client.get(url).header("Accept", "*/*").send().await.map_err(|_| None)?;
    if !response.status().is_success() {
        return Err(Some(response.status().as_u16()));
    }
    response.text().await.map_err(|_| None)
}

/// Chat público del canal, por el websocket de Kick.
async fn run_chat(client: reqwest::Client, id: String, room: i64, channel: i64, state: Arc<Mutex<SourceState>>, emit: Emit) {
    static EMOTE: OnceLock<Regex> = OnceLock::new();
    let emote = EMOTE.get_or_init(|| Regex::new(r"\[emote:\d+:([^\]]+)\]").expect("expresión fija"));
    let set_ok = |ok: bool| {
        let mut current = state.locked();
        if current.chat_ok != ok {
            current.chat_ok = ok;
            emit(ClipEvent::Source(current.clone()));
        }
    };
    loop {
        if let Ok((mut socket, _)) = tokio_tungstenite::connect_async(crate::kick::chat_url(&client, &json!(channel)).await).await {
            let mut ping = tokio::time::interval(Duration::from_secs(60));
            let mut heard = Instant::now();
            loop {
                let frame = tokio::select! {
                    frame = socket.next() => match frame {
                        Some(Ok(frame)) => frame,
                        _ => break,
                    },
                    _ = ping.tick() => {
                        // Sin nada en dos vueltas y media, la conexión está muerta aunque nadie la haya cerrado
                        if heard.elapsed() > Duration::from_secs(150) || socket.send(Message::text(json!({ "event": "pusher:ping", "data": {} }).to_string())).await.is_err() {
                            break;
                        }
                        continue;
                    }
                };
                heard = Instant::now();
                let Message::Text(text) = frame else { continue };
                let Ok(message) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                let now = crate::summary::now_secs();
                let data: Value = message["data"].as_str().and_then(|d| serde_json::from_str(d).ok()).unwrap_or(Value::Null);
                match message["event"].as_str().unwrap_or("") {
                    "pusher:connection_established" => {
                        for name in [format!("chatrooms.{room}.v2"), format!("channel.{channel}")] {
                            let _ = socket.send(Message::text(json!({ "event": "pusher:subscribe", "data": { "auth": "", "channel": name } }).to_string())).await;
                        }
                    }
                    "pusher:ping" => {
                        let _ = socket.send(Message::text(json!({ "event": "pusher:pong", "data": {} }).to_string())).await;
                    }
                    "pusher_internal:subscription_succeeded" => set_ok(true),
                    "App\\Events\\ChatMessageEvent" => {
                        let text = emote.replace_all(data["content"].as_str().unwrap_or(""), "$1").to_string();
                        emit(ClipEvent::Chat { source: id.clone(), user: data["sender"]["username"].as_str().unwrap_or("").to_string(), text, at: now });
                    }
                    "App\\Events\\GiftedSubscriptionsEvent" => {
                        let count = data["gifted_usernames"].as_array().map_or(0, Vec::len);
                        let amount = if count > 0 { count as f64 } else { data["quantity"].as_f64().unwrap_or(1.0) };
                        let user = data["gifter_username"].as_str().or(data["username"].as_str()).unwrap_or("").to_string();
                        emit(ClipEvent::Alert { source: id.clone(), kind: "gift".to_string(), user, amount, at: now });
                    }
                    "App\\Events\\StreamHostEvent" => {
                        emit(ClipEvent::Alert { source: id.clone(), kind: "raid".to_string(), user: data["host_username"].as_str().unwrap_or("").to_string(), amount: data["number_viewers"].as_f64().unwrap_or(0.0), at: now });
                    }
                    _ => {}
                }
            }
        }
        set_ok(false);
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

struct Kick {
    id: String,
    voice: Arc<AtomicBool>,
    slug: String,
    quality: String,
    buffer: Arc<Mutex<SegmentBuffer>>,
    state: Arc<Mutex<SourceState>>,
    emit: Emit,
    client: reqwest::Client,
}

impl Kick {
    fn set(&self, status: &'static str, text: &str, live: bool) {
        let mut state = self.state.locked();
        (state.status, state.live) = (status, live);
        state.text = text.to_string();
        state.span = self.buffer.locked().span();
        (self.emit)(ClipEvent::Source(state.clone()));
    }

    async fn record(&self, url: &str) {
        let (mut last_seq, mut fails) = (-1, 0);
        let refresh_at = crate::summary::now_secs() + 120.0;
        loop {
            let Ok(text) = fetch(&self.client, url).await else {
                fails += 1;
                if fails >= 3 {
                    self.set("error", "Se cortó el stream, reintentando…", false);
                    return;
                }
                tokio::time::sleep(Duration::from_millis(1500)).await;
                continue;
            };
            fails = 0;
            let (segments, target, ended) = parse_media(&text, url);
            if ended {
                self.set("idle", "Terminó la transmisión", false);
                // Kick puede seguir diciendo que está en vivo un rato
                tokio::time::sleep(Duration::from_secs(20)).await;
                return;
            }
            let mut full = false;
            for segment in segments {
                let span = self.buffer.locked().span();
                let known = match (segment.at, span) {
                    (Some(at), Some((_, until))) => at < until - 0.5,
                    (None, _) => segment.seq <= last_seq,
                    _ => false,
                };
                if known {
                    continue;
                }
                let Ok(response) = self.client.get(&segment.uri).send().await else { continue };
                // Un error del servidor trae una página, no video
                let Ok(response) = response.error_for_status() else { continue };
                let Ok(data) = response.bytes().await else { continue };
                let now = crate::summary::now_secs();
                let delay = self.state.locked().delay;
                let at = segment.at.unwrap_or(now - delay - segment.duration);
                full = !self.buffer.locked().add(segment.seq, at, segment.duration, &data);
                if self.voice.load(Ordering::Relaxed) {
                    let (emit, source, audio) = (self.emit.clone(), self.id.clone(), data.to_vec());
                    tokio::task::spawn_blocking(move || {
                        let points = crate::clip_audio::loudness(audio).into_iter().map(|(offset, db)| (at + offset, db)).collect();
                        emit(ClipEvent::Loudness { source, points });
                    });
                }
                last_seq = segment.seq;
                let lag = now - (at + segment.duration);
                if (0.0..60.0).contains(&lag) {
                    // Lo que tarda en llegar el video es parecido a lo que ve el chat
                    self.state.locked().delay += (lag + 1.5 - delay) * 0.2;
                }
            }
            if full {
                self.set("error", "No se pudo guardar el video: revisá que haya espacio en el disco.", true);
            } else {
                self.set("live", "En vivo", true);
            }
            if crate::summary::now_secs() > refresh_at {
                return;
            }
            tokio::time::sleep(Duration::from_secs_f64((target / 2.0).max(0.7))).await;
        }
    }

    async fn run(self) {
        let id = format!("kick:{}", self.slug);
        let mut chat: Option<StopOnDrop> = None;
        loop {
            let info: Value = match fetch(&self.client, &format!("https://kick.com/api/v2/channels/{}", self.slug)).await {
                Ok(text) => serde_json::from_str(&text).unwrap_or(Value::Null),
                Err(Some(404)) => {
                    self.set("error", "No existe ese canal", false);
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    continue;
                }
                Err(Some(code)) => {
                    self.set("error", &format!("Kick respondió {code}"), false);
                    tokio::time::sleep(Duration::from_secs(20)).await;
                    continue;
                }
                Err(None) => {
                    self.set("error", "Sin conexión con Kick", false);
                    tokio::time::sleep(Duration::from_secs(15)).await;
                    continue;
                }
            };
            if let Some(name) = info["user"]["username"].as_str() {
                self.state.locked().name = name.to_string();
            }
            if let (None, Some(room)) = (&chat, info["chatroom"]["id"].as_i64()) {
                chat = Some(StopOnDrop(tokio::spawn(run_chat(self.client.clone(), id.clone(), room, info["id"].as_i64().unwrap_or(0), self.state.clone(), self.emit.clone()))));
            }
            let stream = &info["livestream"];
            let Some(master) = info["playback_url"].as_str().filter(|_| stream["is_live"] == true) else {
                self.set("idle", "Fuera de línea", false);
                tokio::time::sleep(Duration::from_secs(30)).await;
                continue;
            };
            self.state.locked().viewers = stream["viewer_count"].as_i64().unwrap_or(0);
            let variants = fetch(&self.client, master).await.map(|t| parse_master(&t, master)).unwrap_or_default();
            let Some(variant) = pick_variant(&variants, &self.quality) else {
                self.set("error", "No se pudo abrir el stream", false);
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            };
            self.record(&variant.url).await;
        }
    }
}

/// Corta la tarea al soltarla: si no, el chat de un canal que se dejó de mirar seguiría conectado.
struct StopOnDrop(JoinHandle<()>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Watched {
    task: JoinHandle<()>,
    buffer: Arc<Mutex<SegmentBuffer>>,
    folder: PathBuf,
}

/// Las tareas de video del Clipper. Vive en el hilo de red.
pub struct Links {
    emit: Emit,
    obs: UnboundedSender<ObsCommand>,
    watched: HashMap<String, Watched>,
    exports: UnboundedSender<Export>,
    /// Una marca por trabajo: cancelar frena los que ya estaban, no el que se pida después.
    cancels: Vec<Weak<AtomicBool>>,
    /// La de las subidas a mano, que no pasan por la cola de exportar.
    upload_cancel: Arc<AtomicBool>,
    voice: Arc<AtomicBool>,
    vod_cancel: Arc<AtomicBool>,
    whisper: Whisper,
    youtube: YouTube,
}

/// Escucha un video entero. Lo escuchado queda guardado: pedir otra historia del mismo video no lo transcribe de nuevo.
pub(crate) async fn hear(source: &StorySource, talk: Option<(String, String)>, whisper: Whisper, cancel: Arc<AtomicBool>, emit: &Emit, folder: &Path) -> Result<Heard, String> {
    let id = match source {
        StorySource::Vod(vod) => vod.uuid.clone(),
        StorySource::File(path) => format!("{}-{}", crate::clip_file::file_name(path), std::fs::metadata(path).map_or(0, |m| m.len())),
    };
    // Con otro modelo sale otra transcripción
    let id: String = format!("{id}-{}", talk.as_ref().map_or("sin-voz", |t| t.0.as_str())).chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let saved = folder.join(format!("{id}.json"));
    if let Some(heard) = tokio::fs::read(&saved).await.ok().and_then(|raw| serde_json::from_slice(&raw).ok()) {
        return Ok(heard);
    }
    let temp = work_folder().join(format!("escuchar_{}", crate::clipper::clip_id(crate::summary::now_secs())));
    tokio::fs::create_dir_all(&temp).await.map_err(|e| e.to_string())?;
    let result = match source {
        StorySource::Vod(vod) => crate::clip_vod::hear(vod, talk, whisper, cancel, emit.clone(), &temp).await,
        StorySource::File(path) => crate::clip_file::hear(path, talk, &whisper, &cancel, emit, &temp).await,
    };
    let _ = tokio::fs::remove_dir_all(&temp).await;
    let heard = result?;
    if tokio::fs::create_dir_all(folder).await.is_ok() {
        let _ = tokio::fs::write(&saved, serde_json::to_vec(&heard).unwrap_or_default()).await;
    }
    Ok(heard)
}

/// Junta el video de cada parte del guion.
async fn gather(build: &Build, whisper: &Whisper, cancel: Arc<AtomicBool>, emit: &Emit) -> Result<LongJob, String> {
    let story = &build.story;
    let mut temp = None;
    let files: Vec<(PathBuf, f64)> = match &build.source {
        StorySource::File(path) => story.parts.iter().map(|_| (path.clone(), 0.0)).collect(),
        StorySource::Vod(vod) => {
            let folder = work_folder().join(format!("guion_{}", crate::clipper::clip_id(crate::summary::now_secs())));
            tokio::fs::create_dir_all(&folder).await.map_err(|e| e.to_string())?;
            let spans: Vec<(f64, f64)> = story.parts.iter().map(|p| (p.s, p.e)).collect();
            let count = spans.len();
            let say = |i: usize| emit(ClipEvent::Progress { clip: story.title.clone(), fraction: i as f64 / count as f64, text: format!("Bajando la parte {} de {count}…", i + 1) });
            let found = crate::clip_vod::fetch_spans(vod, &build.quality, &spans, cancel.clone(), &folder, &say).await;
            if found.is_err() {
                let _ = tokio::fs::remove_dir_all(&folder).await;
            }
            temp = Some(folder);
            found?
        }
    };
    let last = story.parts.len() - 1;
    let mut parts = Vec::new();
    for (i, ((part, (src, zero)), name)) in story.parts.iter().zip(files).zip(clip_story::chapter_names(story)).enumerate() {
        let mut job = clip_story::part_job(build, part, src, zero);
        // Un archivo elegido ya se transcribió entero; de un VOD se transcribe solo lo que va al video
        if let (Some((model, language)), Some(_)) = (&build.talk, &temp) {
            emit(ClipEvent::Progress { clip: story.title.clone(), fraction: i as f64 / (last + 1) as f64, text: format!("Escuchando la parte {} de {}…", i + 1, last + 1) });
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            // Si falla, quedan las palabras que ya se tenían
            if let Ok(words) = transcribe(whisper, &job.src, model, language, true).await {
                let free = (i == 0 || (story.parts[i - 1].e - part.s).abs() > 0.05, i == last || (story.parts[i + 1].s - part.e).abs() > 0.05);
                (job.start, job.end) = clip_story::snap(&words, (job.start, job.end), free);
                job.words = words.into_iter().filter(|w| w.s >= job.start - 0.05 && w.e <= job.end + 0.05).collect();
            }
        }
        if i != last {
            job.brand.outro = None;
        }
        parts.push((name, job));
    }
    if cancel.load(Ordering::Relaxed) {
        if let Some(folder) = &temp {
            let _ = tokio::fs::remove_dir_all(folder).await;
        }
        return Err("Cancelado.".to_string());
    }
    let name = if story.title.trim().is_empty() { "Video largo" } else { story.title.trim() }.to_string();
    Ok(LongJob { name, folder: build.base.folder.clone(), parts, temp })
}

/// Las dos cosas juntas, sin la cola: para la prueba con un video de verdad.
#[cfg(test)]
pub(crate) async fn make_story(build: &Build) -> Result<LongVideo, String> {
    let job = gather(build, &Whisper::default(), Arc::default(), &(Arc::new(|_| ()) as Emit)).await?;
    let made = encode_long(&job, &AtomicBool::new(false), &|_, _| ());
    if let Some(folder) = &job.temp {
        let _ = std::fs::remove_dir_all(folder);
    }
    made
}

/// Lo que espera su turno para exportarse, de a uno.
enum Export {
    Clip(Box<ExportJob>, Arc<AtomicBool>),
    Long(LongJob, Arc<AtomicBool>),
}

/// Sube un video y avisa cómo va.
async fn upload_video(youtube: &YouTube, clip: &str, file: &Path, plan: &UploadPlan, cancel: &AtomicBool, emit: &Emit) -> Result<(), String> {
    let video = youtube.upload(file, &plan.title, &plan.description, &plan.privacy, cancel, |fraction| emit(ClipEvent::Progress { clip: clip.to_string(), fraction, text: "Subiendo a YouTube…".to_string() })).await?;
    emit(ClipEvent::Uploaded { clip: clip.to_string(), file: file.display().to_string(), video });
    Ok(())
}

impl Links {
    pub fn new(emit: impl Fn(ClipEvent) + Send + Sync + 'static, obs: UnboundedSender<ObsCommand>, whisper: Whisper, youtube: YouTube) -> Self {
        let emit: Emit = Arc::new(emit);
        tokio::task::spawn_blocking(|| sweep(&work_folder()));
        {
            let (emit, youtube) = (emit.clone(), youtube.clone());
            tokio::spawn(async move { emit(ClipEvent::YouTube(youtube.state().await)) });
        }
        let (exports, mut jobs) = unbounded_channel::<Export>();
        let (worker, listener, account) = (emit.clone(), whisper.clone(), youtube.clone());
        tokio::spawn(async move {
            let (mut done, mut errors) = (0, 0);
            while let Some(next) = jobs.recv().await {
                let emit = worker.clone();
                let (mut job, flag) = match next {
                    Export::Clip(job, flag) => (job, flag),
                    Export::Long(job, stop) => {
                        let (name, temp) = (job.name.clone(), job.temp.clone());
                        let work = move || encode_long(&job, &stop, &|fraction, text| emit(ClipEvent::Progress { clip: name.clone(), fraction, text }));
                        let result = tokio::task::spawn_blocking(work).await.unwrap_or_else(|e| Err(e.to_string()));
                        if let Some(folder) = temp {
                            let _ = tokio::fs::remove_dir_all(folder).await;
                        }
                        worker(ClipEvent::LongDone(result));
                        if jobs.is_empty() {
                            if done > 0 {
                                worker(ClipEvent::ExportsIdle { done, errors });
                            }
                            (done, errors) = (0, 0);
                        }
                        continue;
                    }
                };
                let stop = flag.clone();
                let clip = job.clip.clone();
                let layout = job.layout.clone();
                let upload = job.upload.take();
                if job.subs && job.words.is_empty() && !flag.load(Ordering::Relaxed) && crate::whisper::available().await {
                    worker(ClipEvent::Progress { clip: clip.clone(), fraction: 0.0, text: "Transcribiendo…".to_string() });
                    let result = transcribe(&listener, &job.src, &job.model, &job.language, false).await;
                    if let Ok(words) = &result {
                        job.words = words.clone();
                    }
                    worker(ClipEvent::Transcribed { clip: clip.clone(), result });
                }
                let result = tokio::task::spawn_blocking(move || {
                    let id = job.clip.clone();
                    encode(&job, &stop, &|fraction, text| emit(ClipEvent::Progress { clip: id.clone(), fraction, text }))
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                done += 1;
                match result {
                    Ok(dest) => {
                        worker(ClipEvent::Exported { clip: clip.clone(), dest: dest.display().to_string(), layout });
                        if let Some(plan) = upload {
                            if let Err(why) = upload_video(&account, &clip, &dest, &plan, &flag, &worker).await {
                                errors += 1;
                                worker(ClipEvent::ExportFailed { clip, why });
                            }
                        }
                    }
                    Err(why) => {
                        errors += 1;
                        worker(ClipEvent::ExportFailed { clip, why });
                    }
                }
                if jobs.is_empty() {
                    worker(ClipEvent::ExportsIdle { done, errors });
                    (done, errors) = (0, 0);
                }
            }
        });
        Links { emit, obs, watched: HashMap::new(), exports, cancels: Vec::new(), upload_cancel: Arc::default(), voice: Arc::new(AtomicBool::new(true)), vod_cancel: Arc::new(AtomicBool::new(false)), whisper, youtube }
    }

    fn ticket(&mut self) -> Arc<AtomicBool> {
        self.cancels.retain(|c| c.strong_count() > 0);
        let flag = Arc::default();
        self.cancels.push(Arc::downgrade(&flag));
        flag
    }

    pub fn handle(&mut self, order: Order) {
        match order {
            Order::Watch { slug, quality, keep } => self.watch(slug, quality, keep),
            Order::Unwatch(id) => {
                if let Some(item) = self.watched.remove(&id) {
                    item.task.abort();
                    let _ = std::fs::remove_dir_all(item.folder);
                }
            }
            Order::SetKeep(keep) => self.watched.values().for_each(|item| item.buffer.locked().keep = keep),
            Order::Cut { moment, source, start, end, dest, thumb_at, delete_replay } => self.cut(moment, source, start, end, dest, thumb_at, delete_replay),
            Order::Export(job) => {
                let flag = self.ticket();
                let _ = self.exports.send(Export::Clip(job, flag));
            }
            Order::Hear { source, talk, folder } => {
                self.vod_cancel.store(false, Ordering::Relaxed);
                let (emit, whisper, cancel) = (self.emit.clone(), self.whisper.clone(), self.vod_cancel.clone());
                tokio::spawn(async move {
                    let result = hear(&source, talk, whisper, cancel, &emit, &folder).await;
                    emit(ClipEvent::Heard(result.map(Arc::new)));
                });
            }
            Order::Tell { heard, minutes, wish, ai } => {
                let emit = self.emit.clone();
                tokio::spawn(async move {
                    let (system, text) = clip_story::prompt(&heard, minutes, &wish);
                    let answer = crate::aichar_llm::complete_json(&ai, &system, &text).await;
                    let stories = answer.and_then(|a| clip_story::parse(&a, &heard));
                    emit(ClipEvent::Told(heard, stories));
                });
            }
            Order::Story(build) => {
                let cancel = self.ticket();
                let (emit, whisper, exports) = (self.emit.clone(), self.whisper.clone(), self.exports.clone());
                tokio::spawn(async move {
                    match gather(&build, &whisper, cancel.clone(), &emit).await {
                        Ok(job) => {
                            let _ = exports.send(Export::Long(job, cancel));
                        }
                        Err(why) => emit(ClipEvent::LongDone(Err(why))),
                    }
                });
            }
            Order::Long(job) => {
                let flag = self.ticket();
                let _ = self.exports.send(Export::Long(*job, flag));
            }
            Order::CancelExports => {
                self.cancels.drain(..).filter_map(|c| c.upgrade()).for_each(|c| c.store(true, Ordering::Relaxed));
                self.upload_cancel.store(true, Ordering::Relaxed);
            }
            Order::SetVoice(on) => self.voice.store(on, Ordering::Relaxed),
            Order::Preview { job, at } => {
                let emit = self.emit.clone();
                tokio::task::spawn_blocking(move || {
                    let path = preview_png(&job, at);
                    emit(ClipEvent::Preview { clip: job.clip.clone(), path });
                });
            }
            Order::Transcribe { clip, src, model, language } => {
                let (emit, whisper) = (self.emit.clone(), self.whisper.clone());
                tokio::spawn(async move {
                    let result = transcribe(&whisper, &src, &model, &language, false).await;
                    emit(ClipEvent::Transcribed { clip, result });
                });
            }
            Order::Study { clip, src, model, language } => {
                if !crate::whisper::ready(&model) {
                    return;
                }
                let (emit, whisper) = (self.emit.clone(), self.whisper.clone());
                tokio::spawn(async move {
                    if let Ok(words) = transcribe(&whisper, &src, &model, &language, true).await {
                        emit(ClipEvent::Studied { clip, words });
                    }
                });
            }
            Order::Prepare { model } => {
                let emit = self.emit.clone();
                tokio::spawn(async move {
                    let result = prepare(&model, &emit).await;
                    emit(ClipEvent::Prepared(result));
                });
            }
            Order::FindVods(text) => {
                let emit = self.emit.clone();
                tokio::spawn(async move {
                    let found = match crate::clip_web::parse_link(&text) {
                        Some(Ok(page)) => crate::clip_web::find(&page, &emit).await,
                        Some(Err(why)) => Err(why),
                        None => crate::clip_vod::find_vods(&text).await,
                    };
                    emit(ClipEvent::VodList(found));
                });
            }
            Order::UpdateYtdlp => {
                let emit = self.emit.clone();
                tokio::spawn(async move {
                    let say = emit.clone();
                    let done = crate::clip_ytdlp::update(move |fraction| say(ClipEvent::Preparing { text: "Actualizando yt-dlp".to_string(), fraction })).await;
                    emit(ClipEvent::Prepared(done.map(drop)));
                });
            }
            Order::ScanVod(scan) => {
                self.vod_cancel.store(false, Ordering::Relaxed);
                tokio::spawn(crate::clip_vod::run(*scan, self.whisper.clone(), self.vod_cancel.clone(), self.emit.clone()));
            }
            Order::ScanFile(scan) => {
                self.vod_cancel.store(false, Ordering::Relaxed);
                tokio::spawn(crate::clip_file::run(*scan, self.whisper.clone(), self.vod_cancel.clone(), self.emit.clone()));
            }
            Order::CancelVod => self.vod_cancel.store(true, Ordering::Relaxed),
            Order::YouTube(order) => {
                let (emit, youtube) = (self.emit.clone(), self.youtube.clone());
                tokio::spawn(async move {
                    let result = match order {
                        YtOrder::SetClient(path) => youtube.set_client(&path).await.map(|()| "Credenciales guardadas: ya podés conectar.".to_string()),
                        YtOrder::Connect => youtube.connect().await.map(|channel| format!("Conectado: {channel}")),
                        YtOrder::Disconnect => {
                            youtube.disconnect().await;
                            Ok("Cuenta desconectada.".to_string())
                        }
                    };
                    emit(ClipEvent::YouTubeDone(result));
                    emit(ClipEvent::YouTube(youtube.state().await));
                });
            }
            Order::Upload { clip, file, title, description, privacy } => {
                if self.upload_cancel.load(Ordering::Relaxed) {
                    self.upload_cancel = Arc::default();
                }
                let (emit, youtube, cancel) = (self.emit.clone(), self.youtube.clone(), self.upload_cancel.clone());
                tokio::spawn(async move {
                    let plan = UploadPlan { title, description, privacy };
                    if let Err(why) = upload_video(&youtube, &clip, &file, &plan, &cancel, &emit).await {
                        emit(ClipEvent::ExportFailed { clip, why });
                    }
                });
            }
        }
    }

    fn watch(&mut self, slug: String, quality: String, keep: f64) {
        let id = format!("kick:{slug}");
        let folder = std::env::temp_dir().join("streamer_hub_clipper_rs").join(&slug);
        let buffer = Arc::new(Mutex::new(SegmentBuffer::new(folder.clone(), keep)));
        let state = Arc::new(Mutex::new(SourceState::starting(&id, &slug)));
        let Ok(client) = reqwest::Client::builder().user_agent(UA).timeout(Duration::from_secs(10)).build() else { return };
        let task = tokio::spawn(Kick { id: id.clone(), voice: self.voice.clone(), slug, quality, buffer: buffer.clone(), state, emit: self.emit.clone(), client }.run());
        self.watched.insert(id, Watched { task, buffer, folder });
    }

    #[allow(clippy::too_many_arguments)]
    fn cut(&self, moment: String, source: String, start: f64, end: f64, dest: PathBuf, thumb_at: f64, delete_replay: bool) {
        if source == OWN {
            let _ = self.obs.send(ObsCommand::ReplayClip { moment, start, end, dest, thumb_at, delete_replay });
            return;
        }
        let Some(buffer) = self.watched.get(&source).map(|w| w.buffer.clone()) else { return };
        let emit = self.emit.clone();
        tokio::task::spawn_blocking(move || {
            let segments = buffer.locked().covering(start, end);
            let result = if segments.is_empty() { Err("esa parte ya no está en el buffer".to_string()) } else { cut_segments(&segments, start, end, &dest) };
            emit(ClipEvent::CutDone { moment, result: result.map(|()| finish_clip(&dest, thumb_at)) });
        });
    }
}

/// Baja lo que falte para usar el Clipper, avisando cómo va.
async fn prepare(model: &str, emit: &Emit) -> Result<(), String> {
    let say = |text: &'static str| {
        let (emit, shown) = (emit.clone(), std::sync::atomic::AtomicI64::new(-1));
        // Un aviso por cada 1 %: los pedazos de la bajada son muchos
        move |fraction: f64| {
            let percent = (fraction * 100.0) as i64;
            if shown.swap(percent, Ordering::Relaxed) != percent {
                emit(ClipEvent::Preparing { text: text.to_string(), fraction });
            }
        }
    };
    let missing = tokio::task::spawn_blocking(|| !has_ffmpeg()).await.map_err(|e| e.to_string())?;
    if missing {
        crate::ffmpeg::install(&crate::ffmpeg::default_dir(), say("Bajando ffmpeg")).await?;
    }
    if !crate::whisper::ready(model) {
        let dir = crate::whisper::engine_dir().unwrap_or_else(crate::whisper::default_dir);
        crate::whisper::install_engine(&dir, model, say("Bajando el reconocimiento de voz")).await?;
    }
    Ok(())
}

/// Mide el clip y le saca la miniatura. Devuelve su ruta y duración.
pub fn finish_clip(dest: &Path, thumb_at: f64) -> (PathBuf, f64) {
    let duration = probe(dest).duration;
    make_thumb(dest, thumb_at.min(duration * 0.6));
    (dest.to_path_buf(), duration)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MASTER: &str = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=900,RESOLUTION=852x480\n480/i.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=6000,RESOLUTION=1920x1080,FRAME-RATE=60\nhttps://cdn.test/1080.m3u8\n";
    const MEDIA: &str = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:10\n#EXT-X-PROGRAM-DATE-TIME:2026-10-09T02:26:07.500Z\n#EXTINF:2.000,\na.ts\n#EXTINF:1.5,\nb.ts\n";

    fn job(layout: &str) -> ExportJob {
        ExportJob { clip: "c".into(), name: "n".into(), layout: layout.into(), end: 10.0, quality: "alta".into(), norm: true, ..ExportJob::default() }
    }

    #[test]
    fn limpia_el_canal() {
        assert_eq!(clean_slug("https://kick.com/Spreen/"), "spreen");
        assert_eq!(clean_slug("spreen"), "spreen");
        assert_eq!(clean_slug("https://otra.com/a/b"), "");
    }

    #[test]
    fn elige_la_calidad() {
        let variants = parse_master(MASTER, "https://cdn.test/master.m3u8?t=1");
        assert_eq!((variants[0].height, variants[1].url.as_str()), (1080, "https://cdn.test/480/i.m3u8"));
        assert_eq!(pick_variant(&variants, "720").unwrap().height, 480);
        assert_eq!(pick_variant(&variants, "best").unwrap().height, 1080);
    }

    #[test]
    fn limpia_solo_lo_de_otro_dia() {
        let folder = std::env::temp_dir().join(format!("hub_limpieza_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let yesterday = std::time::SystemTime::now() - Duration::from_secs(90_000);
        std::fs::File::create(folder.join("viejo.ts")).unwrap().set_modified(yesterday).unwrap();
        std::fs::write(folder.join("nuevo.ts"), "x").unwrap();
        sweep(&folder);
        assert_eq!((folder.join("viejo.ts").exists(), folder.join("nuevo.ts").exists()), (false, true));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn arma_las_direcciones_de_la_lista() {
        let base = "https://a.kick.com/x/y/master.m3u8?t=1";
        assert_eq!(["720p/l.m3u8", "/z/l.m3u8", "//b.kick.com/l.m3u8", "https://c.com/l.ts", "http_1.ts"].map(|u| join_url(base, u)), ["https://a.kick.com/x/y/720p/l.m3u8", "https://a.kick.com/z/l.m3u8", "https://b.kick.com/l.m3u8", "https://c.com/l.ts", "https://a.kick.com/x/y/http_1.ts"]);
        // Una espera imposible tiraba abajo la grabación del canal
        assert_eq!(parse_media("#EXT-X-TARGETDURATION:1e30", base).1, 2.0);
    }

    #[test]
    fn lee_los_pedazos_con_su_hora() {
        let (segments, target, ended) = parse_media(MEDIA, "https://cdn.test/i.m3u8");
        assert_eq!((segments.len(), target, ended), (2, 2.0, false));
        assert_eq!(segments[1].seq, 11);
        assert_eq!(segments[1].at.unwrap() - segments[0].at.unwrap(), 2.0);
    }

    #[test]
    fn arma_los_filtros_de_cada_formato() {
        assert_eq!(video_filter(&job("original"), 1920, 1080, None), "[0:v]format=yuv420p[v]");
        assert_eq!(video_filter(&job("original"), 1920, 1080, Some("a.ass")), "[0:v]format=yuv420p,ass=a.ass[v]");
        assert!(video_filter(&job("crop"), 1920, 1080, None).starts_with("[0:v]crop=608:1080:656:0,scale=1080:1920"));
        assert!(video_filter(&job("blur"), 1920, 1080, None).contains("boxblur"));
        let mut cam = job("cam_top");
        cam.cam = Some([0.0, 0.0, 0.25, 0.25]);
        assert!(video_filter(&cam, 1920, 1080, None).contains("vstack=inputs=2"));
    }

    #[test]
    fn quita_los_tramos_del_video_y_del_sonido() {
        let info = Probe { duration: 10.0, width: 1920, height: 1080, audio: true, fps: 30.0 };
        let mut cut = job("original");
        cut.cuts = vec![(2.0, 4.0)];
        let args = export_args(&cut, info, Path::new("salida.mp4"), "libx264", None).join(" ");
        assert!(args.contains("[0:v]select='not(between(t,2.000,4.000))',setpts=N/FRAME_RATE/TB[v0];[v0]format=yuv420p[v]"));
        assert!(args.contains("[0:a:0]aselect='not(between(t,2.000,4.000))',asetpts=N/SR/TB,loudnorm"));
    }

    /// Exporta de verdad con ffmpeg (si está instalado): recorte, tramo quitado, subtítulos y título.
    /// Tres videos distintos (uno sin audio y uno vertical) terminan en uno solo, con sus capítulos.
    #[test]
    fn une_videos_distintos_de_verdad() {
        if !ffmpeg_for_tests() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("hub_unir_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let make = |name: &str, size: &str, rate: u32, audio: bool| {
            let path = folder.join(name);
            let mut args = vec!["-y".to_string(), "-v".into(), "error".into(), "-f".into(), "lavfi".into(), "-i".into(), format!("testsrc=size={size}:rate={rate}:duration=14")];
            if audio {
                args.extend(["-f", "lavfi", "-i", "sine=frequency=440:duration=14", "-c:a", "aac"].map(String::from));
            }
            args.extend(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"].map(String::from));
            let made = tool("ffmpeg").args(args).arg(&path).output().unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            path
        };
        let part = |name: &str, src: PathBuf, cuts: Vec<(f64, f64)>| (name.to_string(), ExportJob { src, cuts, start: 1.0, end: 13.0, fade: true, ..job("original") });
        let long = LongJob {
            name: "Resumen: prueba".into(),
            temp: None,
            folder: folder.join("salida"),
            parts: vec![part("Uno", make("a.mp4", "640x360", 30, true), vec![]), part("Dos", make("b.mp4", "360x640", 30, false), vec![(3.0, 4.0)]), part("Tres", make("c.mp4", "640x360", 60, true), vec![])],
        };
        let steps = std::cell::RefCell::new(Vec::new());
        let video = encode_long(&long, &AtomicBool::new(false), &|f, _| steps.borrow_mut().push(f)).unwrap();
        let info = probe(Path::new(&video.file));
        assert_eq!((info.width, info.height, info.audio), (1280, 720, true));
        assert!((info.duration - 35.0).abs() < 0.4 && (info.fps - 60.0).abs() < 0.5, "{info:?}");
        assert_eq!(video.chapters, "0:00 Uno\n0:12 Dos\n0:23 Tres");
        assert!(steps.borrow().is_sorted(), "el avance va para atrás");
        // El video entero se puede leer sin errores y tiene los capítulos adentro
        let read = tool("ffmpeg").args(["-v", "error", "-i", &video.file, "-f", "null", "-"]).output().unwrap();
        assert!(read.status.success() && read.stderr.is_empty(), "{}", String::from_utf8_lossy(&read.stderr));
        let listed = tool("ffprobe").args(["-v", "error", "-show_chapters", "-of", "json", &video.file]).output().unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&listed.stdout).unwrap()["chapters"][1]["tags"]["title"], "Dos");
        assert_eq!(encode_long(&long, &AtomicBool::new(true), &|_, _| ()), Err("Cancelado.".to_string()));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn exporta_un_clip_de_verdad() {
        if !ffmpeg_for_tests() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("hub_export_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let src = folder.join("origen.mp4");
        let made = tool("ffmpeg").args(["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=30:duration=8", "-f", "lavfi", "-i", "sine=frequency=440:duration=8", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"]).arg(&src).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let export = ExportJob {
            clip: "prueba1".into(),
            name: "prueba".into(),
            src: src.clone(),
            folder: folder.join("salida"),
            layout: "crop".into(),
            start: 1.0,
            end: 7.0,
            quality: "media".into(),
            norm: true,
            fade: true,
            cuts: vec![(3.0, 5.0)],
            subs: true,
            words: vec![Word { s: 1.5, e: 2.0, w: "hola".into(), ..Word::default() }, Word { s: 2.0, e: 2.5, w: "chat".into(), ..Word::default() }],
            title: "Título: de prueba".into(),
            style: "karaoke".into(),
            texts: json!({}),
            ..ExportJob::default()
        };
        let dest = encode(&export, &AtomicBool::new(false), &|_, _| {}).expect("exportar");
        let info = probe(&dest);
        assert_eq!((info.width, info.height, info.audio), (1080, 1920, true));
        assert!((info.duration - 4.0).abs() < 0.4, "duró {}", info.duration);
        let shot = preview_png(&export, 2.0).expect("la vista previa");
        assert!(std::fs::metadata(&shot).unwrap().len() > 100);
        let _ = std::fs::remove_file(shot);
        // El volumen se mide sobre pedazos .ts en estéreo, como los que manda Kick
        let piece = folder.join("pedazo.ts");
        let made = tool("ffmpeg").args(["-y", "-v", "error", "-i"]).arg(&src).args(["-c:v", "copy", "-c:a", "aac", "-ac", "2", "-f", "mpegts"]).arg(&piece).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let points = crate::clip_audio::loudness(std::fs::read(&piece).unwrap());
        assert!(points.len() >= 10 && points.iter().all(|(_, db)| *db > -60.0), "{points:?}");
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Zoom, cámara lenta, un texto en un momento y música de fondo, con ffmpeg de verdad.
    #[test]
    fn exporta_con_zoom_velocidad_y_musica() {
        if !ffmpeg_for_tests() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("hub_export_fx_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (src, music) = (folder.join("origen.mp4"), folder.join("musica.mp3"));
        let made = tool("ffmpeg").args(["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=30:duration=10", "-f", "lavfi", "-i", "sine=frequency=440:duration=10", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"]).arg(&src).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let made = tool("ffmpeg").args(["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=220:duration=3"]).arg(&music).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let mut export = ExportJob {
            clip: "efectos".into(),
            name: "efectos".into(),
            src: src.clone(),
            folder: folder.join("salida"),
            layout: "blur".into(),
            start: 1.0,
            end: 9.0,
            quality: "media".into(),
            norm: true,
            fade: true,
            cuts: vec![(2.0, 3.0)],
            title: "Arriba".into(),
            style: "karaoke".into(),
            texts: json!({ "notes": [{ "s": 4.0, "e": 6.0, "text": "NO PUEDE SER", "place": "middle" }], "color": "verde", "pop": true }),
            zooms: vec![(4.0, 5.0, 1.35)],
            speeds: vec![(5.0, 7.0, 0.5)],
            music: Some((music.clone(), 0.3)),
            ..ExportJob::default()
        };
        // 8 s, sin 1 s quitado, y 2 s que pasan a durar 4: 9 s
        assert!((export_length(&export) - 9.0).abs() < 1e-9);
        let dest = encode(&export, &AtomicBool::new(false), &|_, _| {}).expect("exportar con efectos");
        let info = probe(&dest);
        assert_eq!((info.width, info.height, info.audio), (1080, 1920, true));
        assert!((info.duration - 9.0).abs() < 0.5, "duró {}", info.duration);
        // Sin audio en el original, la música sola
        let mute = folder.join("mudo.mp4");
        let made = tool("ffmpeg").args(["-y", "-v", "error", "-i"]).arg(&src).args(["-an", "-c:v", "copy"]).arg(&mute).output().unwrap();
        assert!(made.status.success());
        export.src = mute;
        export.name = "mudo".into();
        let dest = encode(&export, &AtomicBool::new(false), &|_, _| {}).expect("exportar sin audio original");
        assert!(probe(&dest).audio);
        // Recorte que sigue la cara y el chat del momento encima
        let follow = ExportJob {
            name: "sigue".into(),
            layout: "crop".into(),
            src: src.clone(),
            music: None,
            title: String::new(),
            texts: json!({ "chat": [{ "t": 2.5, "user": "ana", "text": "QUE JUGADA" }, { "t": 4.0, "user": "beto", "text": "jajaja" }], "chat_place": "top" }),
            follow: vec![(1.0, 0.2), (5.0, 0.8), (9.0, 0.5)],
            ..export.clone()
        };
        let dest = encode(&follow, &AtomicBool::new(false), &|_, _| {}).expect("exportar siguiendo la cara");
        assert_eq!((probe(&dest).width, probe(&dest).height), (1080, 1920));
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Pitido, sonidos, logo y placa del final, con ffmpeg de verdad: se mide lo que salió.
    #[test]
    fn exporta_con_pitido_sonidos_logo_y_placa() {
        if !ffmpeg_for_tests() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("hub_export_marca_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (src, logo) = (folder.join("origen.mp4"), folder.join("logo.png"));
        // Un clip casi mudo: lo que se oiga de más es lo que se agregó
        let made = tool("ffmpeg").args(["-y", "-v", "error", "-f", "lavfi", "-i", "color=c=0x303030:size=640x360:rate=30:duration=8", "-f", "lavfi", "-i", "sine=frequency=300:duration=8,volume=0.02", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"]).arg(&src).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let made = tool("ffmpeg").args(["-y", "-v", "error", "-f", "lavfi", "-i", "color=c=red:size=200x200:d=1", "-frames:v", "1"]).arg(&logo).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let (pop, _) = crate::clip_sounds::file("golpe", &folder).unwrap();
        let export = ExportJob {
            clip: "marca".into(),
            name: "marca".into(),
            src,
            folder: folder.join("salida"),
            layout: "crop".into(),
            end: 8.0,
            quality: "media".into(),
            cuts: vec![(0.0, 1.0)],
            subs: true,
            words: vec![Word { s: 3.0, e: 3.6, w: "mierda".into(), ..Word::default() }],
            censor: vec!["mierda".into()],
            sounds: vec![(pop, 6.0, 1.0)],
            style: "marker".into(),
            brand: crate::clipper::Brand { logo: Some(crate::clipper::Logo { file: logo, x: 0.5, y: 0.2, size: 0.3, opacity: 1.0 }), outro: Some(crate::clipper::Outro { seconds: 2.0, rows: vec!["Seguime".into()] }) },
            texts: json!({}),
            ..ExportJob::default()
        };
        let dest = encode(&export, &AtomicBool::new(false), &|_, _| {}).expect("exportar con marca");
        assert!((probe(&dest).duration - 9.0).abs() < 0.3, "duró {}", probe(&dest).duration);
        // Con 1 s quitado: el pitido suena desde los 2 s y el golpe desde los 5
        let wave = crate::clip_audio::loudness_fine(&dest);
        let level = |from: f64, to: f64| crate::clip_audio::energy_mean(wave.iter().filter(|(t, _)| *t >= from && *t < to).map(|p| p.1));
        assert!(level(2.1, 2.5) > level(0.5, 1.5) + 12.0, "sin pitido: {} y {}", level(2.1, 2.5), level(0.5, 1.5));
        assert!(level(3.2, 4.5) < level(2.1, 2.5) - 12.0, "el pitido no se corta");
        // Un punto del video en un segundo: (rojo, verde, azul)
        let pixel = |t: &str, x: u32, y: u32| {
            let out = tool("ffmpeg").args(["-v", "error", "-ss", t, "-i"]).arg(&dest).args(["-frames:v", "1", "-vf", &format!("crop=2:2:{x}:{y},scale=1:1"), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]).output().unwrap().stdout;
            (out[0], out[1], out[2])
        };
        let (red, green, _) = pixel("1", 540, 384);
        assert!(red > 180 && green < 70, "no está el logo: {red} {green}");
        assert!(pixel("8", 540, 384).0 < 80, "la placa tapa el video");
        // La vista previa también lleva el logo
        let shot = preview_png(&export, 3.2).expect("la vista previa");
        let _ = std::fs::remove_file(shot);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn la_musica_puede_sonar_solo_en_un_tramo() {
        let mut part = job("original");
        part.norm = false;
        part.music = Some((std::env::current_exe().unwrap(), 0.3));
        part.music_span = Some((4.0, 7.0));
        part.cuts = vec![(1.0, 2.0)];
        let graph = audio_graph(&part, true, "[0:a:0]", Vec::new()).unwrap();
        assert!(graph.contains("atrim=0:3.000") && graph.contains("adelay=3000:all=1"), "{graph}");
        part.music = None;
        assert_eq!(audio_graph(&part, true, "[0:a:0]", Vec::new()), None, "sin nada para mezclar, el audio va como está");
        assert_eq!(audio_graph(&part, false, "[0:a:0]", Vec::new()), None);
    }

    #[test]
    fn el_nombre_exportado_no_rompe_windows() {
        let path = export_path("hola: mundo?", "crop", Path::new("no_existe"));
        assert_eq!(path.file_name().unwrap().to_string_lossy(), "hola mundo - vertical.mp4");
    }

    #[test]
    fn el_buffer_guarda_solo_los_ultimos_segundos() {
        let folder = std::env::temp_dir().join("clip_buffer_test");
        let mut buffer = SegmentBuffer::new(folder.clone(), 4.0);
        (0..5).for_each(|i| assert!(buffer.add(i, f64::from(i as i32) * 2.0, 2.0, b"x")));
        assert_eq!(buffer.span(), Some((6.0, 10.0)));
        assert_eq!(buffer.covering(7.0, 9.0).len(), 2);
        buffer.add(1, 0.0, 2.0, b"x");
        assert_eq!(buffer.span(), Some((0.0, 2.0)));
        let _ = std::fs::remove_dir_all(folder);
    }
}

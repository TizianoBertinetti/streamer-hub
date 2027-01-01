//! Clips de un video propio (un archivo de la compu): sin chat, se buscan los gritos y las carcajadas
//! en el audio y se cortan sin recodificar.

use crate::clip_audio::{self, parse_astats, per_second, FILTER};
use crate::clip_sources::{cut_copy, finish_clip, probe};
use crate::clip_vod::{combine, keep_the_best, pool, resolve_mode, voice_series, Cut};
use crate::ffmpeg::tool;
use crate::whisper::Whisper;
use crate::clipper::{clip_id, ClipEvent, Moment};
use crate::summary::now_secs;
use serde_json::json;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Los formatos que se ofrecen en el diálogo.
pub const EXTENSIONS: [&str; 7] = ["mp4", "mkv", "mov", "ts", "flv", "webm", "m4v"];

#[derive(Debug, Clone, PartialEq)]
pub struct FileScan {
    pub path: PathBuf,
    pub mode: String,
    pub sensitivity: String,
    pub duration: f64,
    pub after: f64,
    pub folder: PathBuf,
    /// El modelo y el idioma para escuchar lo que se dice (`None`: no usarlo).
    pub talk: Option<(String, String)>,
}

type Emit = Arc<dyn Fn(ClipEvent) + Send + Sync>;

/// «Partida del sábado.mp4» -> «Partida del sábado».
pub fn file_name(path: &Path) -> String {
    path.file_stem().and_then(|s| s.to_str()).unwrap_or("Video").to_string()
}

/// Dónde arranca y cuánto dura el clip de un pico, sin salirse del video.
pub fn window(at: f64, duration: f64, after: f64, length: f64) -> (f64, f64) {
    let total = duration.max(10.0);
    let after = after.max(2.0).min(total - 5.0);
    let before = (total - after).min(at.max(0.0));
    let after = after.min((length - at).max(2.0));
    (before, after)
}

/// Escucha todo el audio del archivo. Va avisando cuánto lleva; `None` si se canceló o falló ffmpeg.
pub(crate) fn listen(path: &Path, length: f64, cancel: &AtomicBool, progress: &dyn Fn(f64)) -> Option<Vec<(f64, f64)>> {
    let mut child = tool("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-vn", "-af", FILTER, "-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let reader = BufReader::new(child.stdout.take()?);
    let (mut text, mut last_report) = (String::new(), 0.0);
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        // Cada tanto, cuánto del video ya se escuchó
        if let Some(t) = line.rsplit_once("pts_time:").and_then(|(_, t)| t.trim().parse::<f64>().ok()) {
            if length > 0.0 && t - last_report >= 30.0 {
                last_report = t;
                progress((t / length).min(1.0));
            }
        }
        text.push_str(&line);
        text.push('\n');
    }
    child.wait().ok().filter(|s| s.success())?;
    Some(parse_astats(&text))
}

/// Transcribe un video de la compu, de a tramos, y anota los gritos.
pub(crate) async fn hear(path: &Path, talk: Option<(String, String)>, whisper: &Whisper, cancel: &Arc<AtomicBool>, emit: &Emit, folder: &Path) -> Result<crate::clip_story::Heard, String> {
    const CHUNK: f64 = 600.0;
    let status = |f: f64| emit(ClipEvent::VodStatus { text: format!("Escuchando el video… {} %", (f * 100.0) as i64), fraction: Some(f) });
    let src = path.to_path_buf();
    let info = tokio::task::spawn_blocking(move || probe(&src)).await.map_err(|e| e.to_string())?;
    if info.duration <= 0.0 || !info.audio {
        return Err("El video no se pudo leer o no tiene sonido.".into());
    }
    let (mut words, mut points, mut at) = (Vec::new(), Vec::new(), 0.0);
    while at < info.duration {
        status(at / info.duration);
        let (src, dest, from) = (path.to_path_buf(), folder.join("tramo.wav"), at);
        let piece = dest.clone();
        let made = tokio::task::spawn_blocking(move || tool("ffmpeg").args(["-y", "-v", "error", "-ss", &format!("{from:.3}"), "-t", &CHUNK.to_string(), "-i"]).arg(src).args(["-map", "0:a:0", "-ac", "1", "-ar", "16000"]).arg(piece).output()).await.map_err(|e| e.to_string())?;
        if !made.is_ok_and(|o| o.status.success()) {
            return Err("ffmpeg no pudo leer el audio del video.".into());
        }
        let sound = dest.clone();
        let loud = tokio::task::spawn_blocking(move || clip_audio::loudness_file(&sound));
        let heard = match &talk {
            Some((model, language)) => crate::clip_sources::transcribe(whisper, &dest, model, language, true).await,
            None => Ok(Vec::new()),
        };
        let loud = loud.await;
        words.extend(heard?.into_iter().map(|w| crate::whisper::Word { s: w.s + at, e: w.e + at, ..w }));
        points.extend(loud.map_err(|e| e.to_string())?.into_iter().map(|(t, db)| (at + t, db)));
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelado.".into());
        }
        at += CHUNK;
    }
    let voices = clip_audio::find_voice_peaks(&per_second(&points), "normal");
    let marks = combine(&[], &voices, "todos").iter().map(|p| crate::clip_vod::mark_of(p, 0.0)).collect();
    Ok(crate::clip_story::Heard { title: file_name(path), channel: String::new(), seconds: info.duration, lines: crate::clip_story::lines(&words, info.duration), words, marks })
}

async fn work(scan: &FileScan, whisper: &Whisper, cancel: &Arc<AtomicBool>, emit: &Emit) -> Result<String, String> {
    let status = |text: String, fraction: Option<f64>| emit(ClipEvent::VodStatus { text, fraction });
    if !crate::clip_sources::has_ffmpeg() {
        return Err("Falta ffmpeg: bajalo con «Preparar el Clipper».".into());
    }
    let path = scan.path.clone();
    let info = tokio::task::spawn_blocking(move || probe(&path)).await.map_err(|e| e.to_string())?;
    if info.duration <= 0.0 {
        return Err("No se pudo leer el video.".into());
    }
    if !info.audio {
        return Err("El video no tiene sonido: sin audio no hay gritos para buscar.".into());
    }
    status("Escuchando el audio… 0 %".into(), Some(0.0));
    let (path, length, flag, emit_progress) = (scan.path.clone(), info.duration, cancel.clone(), emit.clone());
    let points = tokio::task::spawn_blocking(move || {
        listen(&path, length, &flag, &|f| emit_progress(ClipEvent::VodStatus { text: format!("Escuchando el audio… {} %", (f * 100.0) as i64), fraction: Some(f) }))
    })
    .await
    .map_err(|e| e.to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelado.".into());
    }
    let points = points.ok_or("ffmpeg no pudo leer el audio del video.")?;
    let seconds = per_second(&points);
    let series = voice_series(&seconds, 0.0, info.duration);
    if !series.is_empty() {
        emit(ClipEvent::VodVoice(series));
    }
    let voices = clip_audio::find_voice_peaks(&seconds, &scan.sensitivity);
    let mode = resolve_mode(&scan.mode, info.duration);
    let talk = scan.talk.as_ref().filter(|(model, _)| crate::whisper::ready(model));
    let picked = combine(&[], &voices, &if talk.is_some() { pool(&mode) } else { mode.clone() });
    if picked.is_empty() {
        return Ok("No se encontraron gritos ni carcajadas en este video.".into());
    }
    let name = file_name(&scan.path);
    let source = format!("file:{name}");
    let moments: Vec<Moment> = picked
        .iter()
        .map(|p| {
            let (before, after) = window(p.t, scan.duration, scan.after, info.duration);
            let label = p.voice.map(|v| format!("voz +{:.0} dB", v.excess)).unwrap_or_default();
            Moment { id: clip_id(now_secs()), source: source.clone(), t: p.t, reasons: vec!["file".into(), "voice".into()], score: (p.score * 100.0).round() / 100.0, label, before, after, found: now_secs(), chat: Vec::new() }
        })
        .collect();
    let found = |moment: &Moment| emit(ClipEvent::VodMoment { at: moment.t, label: moment.label.clone() });
    if talk.is_none() {
        moments.iter().for_each(found);
    }
    tokio::fs::create_dir_all(&scan.folder).await.map_err(|e| e.to_string())?;
    let total = moments.len();
    let (mut cut, mut cuts) = (0, Vec::new());
    let ready = |c: Cut| emit(ClipEvent::VodClip { vod: json!({ "file": scan.path.to_string_lossy(), "at": (c.moment.t * 10.0).round() / 10.0, "title": name }), moment: Box::new(c.moment), path: c.path, duration: c.duration, name: name.clone(), words: c.words });
    for (index, moment) in moments.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelado.".into());
        }
        status(format!("Cortando clips… {index} de {total}"), Some(index as f64 / total as f64));
        let (src, dest, start, length, thumb_at) = (scan.path.clone(), scan.folder.join(format!("{}.mp4", moment.id)), moment.start(), moment.before + moment.after, moment.before);
        let result = tokio::task::spawn_blocking(move || cut_copy(&src, &dest, start, length).map(|()| finish_clip(&dest, thumb_at))).await.map_err(|e| e.to_string())?;
        if let Ok((path, duration)) = result {
            cut += 1;
            let clip = Cut { moment, path, duration, words: None };
            if talk.is_some() { cuts.push(clip) } else { ready(clip) }
        }
    }
    if let Some(talk) = talk {
        let best = keep_the_best(cuts, &mode, whisper, talk, cancel, &status).await;
        cut = best.len();
        best.iter().for_each(|c| found(&c.moment));
        best.into_iter().for_each(ready);
        return Ok(format!("Listo: {cut} clip(s), elegidos entre {total} grito(s) por lo que se dice."));
    }
    Ok(format!("Listo: {cut} clip(s) de {total} grito(s)."))
}

/// Analiza un video propio y corta sus gritos.
pub async fn run(scan: FileScan, whisper: Whisper, cancel: Arc<AtomicBool>, emit: Emit) {
    let result = work(&scan, &whisper, &cancel, &emit).await;
    emit(ClipEvent::VodDone(result));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_clip_no_se_sale_del_video() {
        // 45 s con 10 después del grito: 35 antes
        assert_eq!(window(100.0, 45.0, 10.0, 600.0), (35.0, 10.0));
        // Al principio no hay 35 s para atrás
        assert_eq!(window(12.0, 45.0, 10.0, 600.0), (12.0, 10.0));
        // Al final no hay 10 s para adelante
        assert_eq!(window(597.0, 45.0, 10.0, 600.0), (35.0, 3.0));
    }

    #[test]
    fn el_nombre_sale_del_archivo() {
        assert_eq!(file_name(Path::new(r"C:\videos\Partida del sábado.mp4")), "Partida del sábado");
    }

    /// Un video de verdad con un grito a los 40 s (necesita ffmpeg).
    #[test]
    fn encuentra_el_grito_de_un_video() {
        if !crate::clip_sources::ffmpeg_for_tests() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("hub_clip_file_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("partida.mp4");
        // 400 s de murmullo bajo y un grito fuerte de 4 s a los 360
        let audio = "aevalsrc='0.02*sin(2*PI*440*t)+if(between(t,360,364),0.8*sin(2*PI*660*t),0)':s=44100:d=400";
        let status = tool("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i", "color=c=black:s=320x180:r=10:d=400", "-f", "lavfi", "-i", audio, "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", "-shortest"])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = events.clone();
        let emit: Emit = Arc::new(move |e| seen.lock().unwrap().push(e));
        let scan = FileScan { path: src, mode: "todos".into(), sensitivity: "normal".into(), duration: 20.0, after: 5.0, folder: dir.join("clips"), talk: None };
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(run(scan, Whisper::default(), Arc::new(AtomicBool::new(false)), emit));
        let events = events.lock().unwrap();
        let clips: Vec<f64> = events.iter().filter_map(|e| if let ClipEvent::VodClip { moment, path, .. } = e { assert!(path.is_file()); Some(moment.t) } else { None }).collect();
        assert!(matches!(events.last(), Some(ClipEvent::VodDone(Ok(_)))), "{:?}", events.last());
        assert_eq!(clips.len(), 1, "{events:?}");
        let heard = events.iter().filter(|e| matches!(e, ClipEvent::VodStatus { text, fraction: Some(f) } if text.starts_with("Escuchando") && *f > 0.0)).count();
        assert!(heard >= 5, "el avance no se mueve: {events:?}");
        assert!((355.0..366.0).contains(&clips[0]), "{clips:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

//! Clips de un video propio (un archivo de la compu): sin chat, se buscan los gritos y las carcajadas
//! en el audio y se cortan sin recodificar.

use crate::clip_audio::{self, parse_astats, per_second, FILTER};
use crate::clip_sources::{cut_copy, finish_clip, probe};
use crate::clip_vod::{combine, voice_series};
use crate::clipper::{clip_id, ClipEvent, Moment};
use crate::summary::now_secs;
use serde_json::json;
use std::io::{BufRead as _, BufReader};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const NO_WINDOW: u32 = 0x0800_0000;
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
fn listen(path: &Path, length: f64, cancel: &AtomicBool, progress: &dyn Fn(f64)) -> Option<Vec<(f64, f64)>> {
    let mut child = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-vn", "-af", FILTER, "-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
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

async fn work(scan: &FileScan, cancel: &Arc<AtomicBool>, emit: &Emit) -> Result<String, String> {
    let status = |text: String, fraction: Option<f64>| emit(ClipEvent::VodStatus { text, fraction });
    if !crate::clip_sources::has_ffmpeg() {
        return Err("Falta ffmpeg: instalalo con «winget install Gyan.FFmpeg» y reabrí la app.".into());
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
    let picked = combine(&[], &voices, &scan.mode);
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
    for moment in &moments {
        emit(ClipEvent::VodMoment { at: moment.t, label: moment.label.clone() });
    }
    tokio::fs::create_dir_all(&scan.folder).await.map_err(|e| e.to_string())?;
    let total = moments.len();
    let mut cut = 0;
    for (index, moment) in moments.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelado.".into());
        }
        status(format!("Cortando clips… {index} de {total}"), Some(index as f64 / total as f64));
        let (src, dest, start, length, thumb_at) = (scan.path.clone(), scan.folder.join(format!("{}.mp4", moment.id)), moment.start(), moment.before + moment.after, moment.before);
        let result = tokio::task::spawn_blocking(move || cut_copy(&src, &dest, start, length).map(|()| finish_clip(&dest, thumb_at))).await.map_err(|e| e.to_string())?;
        if let Ok((path, duration)) = result {
            cut += 1;
            let vod = json!({ "file": scan.path.to_string_lossy(), "at": (moment.t * 10.0).round() / 10.0, "title": name });
            emit(ClipEvent::VodClip { moment: Box::new(moment), path, duration, name: name.clone(), vod });
        }
    }
    Ok(format!("Listo: {cut} clip(s) de {total} grito(s)."))
}

/// Analiza un video propio y corta sus gritos.
pub async fn run(scan: FileScan, cancel: Arc<AtomicBool>, emit: Emit) {
    let result = work(&scan, &cancel, &emit).await;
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
        let status = Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i", "color=c=black:s=320x180:r=10:d=400", "-f", "lavfi", "-i", audio, "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", "-shortest"])
            .arg(&src)
            .creation_flags(NO_WINDOW)
            .status()
            .unwrap();
        assert!(status.success());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = events.clone();
        let emit: Emit = Arc::new(move |e| seen.lock().unwrap().push(e));
        let scan = FileScan { path: src, mode: "todos".into(), sensitivity: "normal".into(), duration: 20.0, after: 5.0, folder: dir.join("clips") };
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(run(scan, Arc::new(AtomicBool::new(false)), emit));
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

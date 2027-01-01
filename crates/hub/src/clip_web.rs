//! Videos de YouTube y Twitch que ya terminaron, con `yt-dlp` (`clip_ytdlp`). Primero se bajan la
//! repetición del chat (YouTube; Twitch no la deja leer) y el audio; del video, solo el tramo de cada
//! momento elegido. El chat se mide igual que el de Kick, así que el detector es uno solo.

use crate::clip_audio;
use crate::clip_sources::{finish_clip, work_folder};
use crate::clip_vod::{combine_with, find_peaks, keep_the_best, mark_of, moment_of, pool, resolve_mode, samples_of, voice_series, Cut, Picked, Vod, VodScan};
use crate::clip_ytdlp::{self, explain};
use crate::clipper::{clip_id, ClipEvent, Moment};
use crate::summary::now_secs;
use crate::whisper::Whisper;
use futures_util::{stream, StreamExt as _};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

/// Un video más corto que esto (un clip, un short) no se analiza: se suma entero.
const SHORT: f64 = 180.0;
/// Con menos mensajes no hay ritmo que medir.
const MIN_CHAT: usize = 30;
/// La bajada de un momento: cuál es y dónde quedó, o por qué no.
type Download<'a> = futures_util::future::BoxFuture<'a, (Moment, Result<(PathBuf, f64), String>)>;
const CUT_WORKERS: usize = 3;
/// Los mensajes que se guardan como mucho: un maratón de un canal enorme no llena la memoria.
const MAX_CHAT: usize = 1_500_000;

type Emit = Arc<dyn Fn(ClipEvent) + Send + Sync>;
type Chat = Vec<(f64, String, String)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Site {
    YouTube,
    Twitch,
}

impl Site {
    pub fn key(self) -> &'static str {
        match self {
            Site::YouTube => "youtube",
            Site::Twitch => "twitch",
        }
    }
}

/// `youtube` o `twitch` según la dirección canónica de un video.
pub fn site_of(page: &str) -> Site {
    if page.contains("twitch.tv/") { Site::Twitch } else { Site::YouTube }
}

/// Lo pegado, si es de YouTube o Twitch: la dirección limpia de su video, o por qué no sirve.
/// `None`: es otra cosa (un canal o un link de Kick). A yt-dlp solo le llega una dirección armada acá.
pub fn parse_link(text: &str) -> Option<Result<String, String>> {
    static HOST: OnceLock<Regex> = OnceLock::new();
    let re = HOST.get_or_init(|| Regex::new(r"(?i)^(?:https?://)?(?:(?:www|m|music|gaming|go)\.)?(youtube\.com|youtu\.be|youtube-nocookie\.com|twitch\.tv|clips\.twitch\.tv|player\.twitch\.tv)(?::443)?(/[^\s?#]*)?(\?[^\s#]*)?(?:#\S*)?$").expect("expresión fija"));
    let found = re.captures(text.trim())?;
    let host = found[1].to_ascii_lowercase();
    let parts: Vec<&str> = found.get(2).map_or("", |m| m.as_str()).split('/').filter(|p| !p.is_empty()).collect();
    let query = found.get(3).map_or("", |m| m.as_str()).trim_start_matches('?');
    let value = |name: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v);
    let word = |v: &&str| !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let video = |id: Option<&str>| id.filter(|id| id.len() == 11 && word(id)).map(|id| format!("https://www.youtube.com/watch?v={id}"));
    let vod = |id: Option<&str>| id.map(|id| id.trim_start_matches('v')).filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit())).map(|id| format!("https://www.twitch.tv/videos/{id}"));
    let clip = |slug: Option<&str>| slug.filter(|s| word(s)).map(|s| format!("https://clips.twitch.tv/{s}"));
    let first = parts.first().map(|p| p.to_ascii_lowercase());
    let url = match (host.as_str(), first.as_deref()) {
        ("youtu.be", _) => video(parts.first().copied()),
        ("youtube.com" | "youtube-nocookie.com", Some("watch")) => video(value("v")),
        ("youtube.com" | "youtube-nocookie.com", Some("live" | "shorts" | "embed" | "v")) => video(parts.get(1).copied()),
        ("youtube.com", Some("clip")) => parts.get(1).filter(|s| word(s)).map(|s| format!("https://www.youtube.com/clip/{s}")),
        ("clips.twitch.tv", Some("embed")) => clip(value("clip")),
        ("clips.twitch.tv", Some(_)) => clip(parts.first().copied()),
        ("player.twitch.tv", _) => vod(value("video")).or_else(|| clip(value("clip"))),
        ("twitch.tv", Some("videos")) => vod(parts.get(1).copied()),
        ("twitch.tv", Some(_)) => match parts.get(1).map(|p| p.to_ascii_lowercase()).as_deref() {
            Some("v" | "video") => vod(parts.get(2).copied()),
            Some("clip") => clip(parts.get(2).copied()),
            _ => None,
        },
        _ => None,
    };
    Some(url.ok_or_else(|| "Ese enlace no es de un video. Abrí el video o el clip y copiá su dirección (no la del canal).".to_string()))
}

/// Lo que dijo yt-dlp de un video -> el video, o por qué no se puede usar.
pub fn parse_info(raw: &Value, page: &str) -> Result<Vod, String> {
    let text = |key: &str| raw[key].as_str().unwrap_or("").to_string();
    match raw["live_status"].as_str() {
        Some("is_live") => return Err("Ese video está en vivo. Pegalo de nuevo cuando termine.".into()),
        Some("is_upcoming") => return Err("Ese video todavía no empezó.".into()),
        _ => {}
    }
    match raw["availability"].as_str() {
        Some("private") => return Err(explain("private video")),
        Some("subscriber_only" | "premium_only") => return Err(explain("subscriber")),
        Some("needs_auth") => return Err(explain("login required")),
        _ => {}
    }
    let duration = raw["duration"].as_f64().unwrap_or(0.0);
    if duration <= 0.0 {
        return Err("Ese enlace no tiene un video terminado.".into());
    }
    let handle = [&raw["uploader_id"], &raw["channel"], &raw["uploader"]].into_iter().filter_map(Value::as_str).find(|v| !v.is_empty()).unwrap_or("video").trim_start_matches('@').to_lowercase();
    let name = [&raw["channel"], &raw["uploader"], &raw["creator"]].into_iter().filter_map(Value::as_str).find(|v| !v.is_empty()).unwrap_or(&handle).to_string();
    Ok(Vod {
        uuid: text("id"),
        title: text("title"),
        start: raw["release_timestamp"].as_f64().or(raw["timestamp"].as_f64()).unwrap_or(0.0),
        duration,
        language: text("language"),
        thumb: text("thumbnail"),
        views: raw["view_count"].as_i64().unwrap_or(0),
        slug: handle,
        name,
        page: page.to_string(),
        ..Vod::default()
    })
}

/// Un renglón de la repetición del chat de YouTube -> (segundo del video, quién, qué).
pub fn parse_live_chat(line: &str) -> Chat {
    let Ok(raw) = serde_json::from_str::<Value>(line) else { return Vec::new() };
    let replay = &raw["replayChatItemAction"];
    let offset = replay["videoOffsetTimeMsec"].as_str().and_then(|m| m.parse::<f64>().ok()).or_else(|| replay["videoOffsetTimeMsec"].as_f64()).map_or(-1.0, |m| m / 1000.0);
    // La sala de espera queda toda junta en el segundo 0 y parecería un pico
    if offset < 1.0 {
        return Vec::new();
    }
    replay["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|action| {
            let item = &action["addChatItemAction"]["item"];
            let message = [&item["liveChatTextMessageRenderer"], &item["liveChatPaidMessageRenderer"]].into_iter().find(|m| m.is_object())?;
            let text: String = message["message"]["runs"].as_array()?.iter().map(|run| {
                if let Some(text) = run["text"].as_str() {
                    return text.to_string();
                }
                let emoji = &run["emoji"];
                let shown = if emoji["isCustomEmoji"] == true { emoji["shortcuts"][0].as_str() } else { emoji["emojiId"].as_str() };
                shown.unwrap_or("").to_string()
            }).collect();
            let user = message["authorName"]["simpleText"].as_str().unwrap_or("").trim_start_matches('@').to_string();
            (!text.trim().is_empty()).then_some((offset, user, text))
        })
        .collect()
}

/// Lee el archivo del chat de a un renglón (puede pesar cientos de MB).
fn read_chat(path: &Path, cancel: &AtomicBool) -> Chat {
    let Ok(file) = std::fs::File::open(path) else { return Vec::new() };
    let mut out = Chat::new();
    for line in std::io::BufReader::new(file).split(b'\n').map_while(Result::ok) {
        if cancel.load(Ordering::Relaxed) || out.len() >= MAX_CHAT {
            break;
        }
        out.extend(parse_live_chat(&String::from_utf8_lossy(&line)));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Qué formato pedir para el video de un momento. Se prefieren las listas HLS: dejan bajar un tramo
/// (YouTube rechaza que ffmpeg lea por partes sus otros formatos).
fn video_format(quality: &str) -> String {
    let limit = quality.parse::<u32>().map_or_else(|_| String::new(), |h| format!("[height<={h}]"));
    format!("bv*{limit}[protocol^=m3u8]+ba[protocol^=m3u8]/b{limit}[protocol^=m3u8]/bv*{limit}+ba/b{limit}/b")
}

/// Baja el video, o solo el tramo `(desde, hasta)`, como `<dir>/<name>.mp4`.
async fn video(source: &[String], quality: &str, span: Option<(f64, f64)>, dir: &Path, name: &str, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let dest = dir.join(format!("{name}.mp4"));
    let template = dir.join(format!("{name}.%(ext)s"));
    let mut args: Vec<String> = ["--no-progress", "-N", "4", "-f", &video_format(quality), "-S", "lang,vcodec:h264,res,br", "--merge-output-format", "mp4", "--remux-video", "mp4", "-o"].map(String::from).to_vec();
    args.push(template.display().to_string().replace('\\', "/"));
    if let Some((from, until)) = span {
        args.extend(["--download-sections".into(), format!("*{from:.2}-{until:.2}")]);
    }
    args.extend_from_slice(source);
    let result = clip_ytdlp::run(&args, cancel, |_| {}).await;
    match result {
        Ok(_) if dest.is_file() => Ok(dest),
        Ok(_) => Err("yt-dlp no dejó el video.".into()),
        Err(why) => {
            // Lo que haya quedado a medias no sirve
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if entry.file_name().to_string_lossy().starts_with(&format!("{name}.")) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
            Err(why)
        }
    }
}

/// Carpeta de trabajo de un video: se borra al terminar, pase lo que pase.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Result<Temp, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = work_folder().join(format!("web_{}_{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(Temp(dir))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Baja ffmpeg, Deno y yt-dlp si faltan.
pub(crate) async fn prepare(emit: &Emit) -> Result<(), String> {
    let missing = tokio::task::spawn_blocking(|| !crate::clip_sources::has_ffmpeg()).await.map_err(|e| e.to_string())?;
    if !missing && clip_ytdlp::installed() {
        return Ok(());
    }
    let say = |text: &'static str| {
        let (emit, shown) = (emit.clone(), std::sync::atomic::AtomicI64::new(-1));
        move |fraction: f64| {
            let percent = (fraction * 100.0) as i64;
            if shown.swap(percent, Ordering::Relaxed) != percent {
                emit(ClipEvent::Preparing { text: text.to_string(), fraction });
            }
        }
    };
    let result = async {
        if missing {
            crate::ffmpeg::install(&crate::ffmpeg::default_dir(), say("Bajando ffmpeg")).await?;
        }
        if !clip_ytdlp::installed() {
            clip_ytdlp::install(say("Bajando yt-dlp")).await?;
        }
        Ok(())
    }
    .await;
    emit(ClipEvent::Prepared(result.clone()));
    result
}

async fn info(page: &str, cancel: &AtomicBool) -> Result<(Vod, Value, String), String> {
    let out = clip_ytdlp::run(&["-J".into(), "--".into(), page.into()], cancel, |_| {}).await?;
    let line = out.lines().find(|l| l.starts_with('{')).ok_or("yt-dlp no devolvió los datos del video.")?;
    let raw: Value = serde_json::from_str(line).map_err(|_| "yt-dlp devolvió datos que no se entienden. Probá «Actualizar yt-dlp».")?;
    let vod = parse_info(&raw, page)?;
    Ok((vod, raw, line.to_string()))
}

/// El video del enlace pegado, como una lista de uno (así se muestra igual que los de Kick).
pub async fn find(page: &str, emit: &Emit) -> Result<Vec<Vod>, String> {
    prepare(emit).await?;
    info(page, &AtomicBool::new(false)).await.map(|(vod, _, _)| vec![vod])
}

/// Lo que se sabe de un video antes de elegir momentos.
struct Listened {
    chat: Chat,
    /// Volumen de cada segundo.
    sound: BTreeMap<i64, f64>,
    audio: PathBuf,
}

/// Baja el audio (para escucharlo) y la repetición del chat.
async fn listen(source: &[String], raw: &Value, dir: &Path, voice: bool, cancel: &Arc<AtomicBool>, status: &(dyn Fn(String, Option<f64>) + Sync)) -> Result<Listened, String> {
    let has_chat = raw["subtitles"]["live_chat"].is_array();
    let chat_file = dir.join("chat.live_chat.json");
    let progress = std::sync::Mutex::new((0.0, 0u64));
    let tell = || {
        let (audio, chat) = *crate::sync::LockExt::locked(&progress);
        let chat_text = if chat > 0 { format!(" · chat {:.1} MB", chat as f64 / 1e6) } else { String::new() };
        status(format!("Bajando… audio {} %{chat_text}", (audio * 100.0) as i64), Some(audio * 0.5));
    };
    let audio = async {
        let template = dir.join("audio.%(ext)s").display().to_string().replace('\\', "/");
        let mut args: Vec<String> = ["--newline", "--progress", "--progress-template", "download:PCT %(progress._percent_str)s", "-N", "8", "-f", "ba/worst", "-S", "lang,+br", "-o", &template].map(String::from).to_vec();
        args.extend_from_slice(source);
        clip_ytdlp::run(&args, cancel, |line| {
            if let Some(percent) = line.strip_prefix("PCT ").and_then(|p| p.trim().trim_end_matches('%').trim().parse::<f64>().ok()) {
                crate::sync::LockExt::locked(&progress).0 = (percent / 100.0).clamp(0.0, 1.0);
                tell();
            }
        })
        .await
    };
    let chat = async {
        if !has_chat {
            return Chat::new();
        }
        let template = dir.join("chat.%(ext)s").display().to_string().replace('\\', "/");
        let mut args: Vec<String> = ["--no-progress", "--skip-download", "--write-subs", "--sub-langs", "live_chat", "-o", &template].map(String::from).to_vec();
        args.extend_from_slice(source);
        let mut download = std::pin::pin!(clip_ytdlp::run(&args, cancel, |_| {}));
        let mut check = tokio::time::interval(std::time::Duration::from_secs(1));
        let result = loop {
            tokio::select! {
                result = &mut download => break result,
                _ = check.tick() => {
                    let part = dir.join("chat.live_chat.json.part");
                    let size = std::fs::metadata(&part).or_else(|_| std::fs::metadata(&chat_file)).map_or(0, |m| m.len());
                    crate::sync::LockExt::locked(&progress).1 = size;
                    tell();
                }
            }
        };
        // Sin chat se sigue con el audio
        if result.is_err() {
            return Chat::new();
        }
        let (path, flag) = (chat_file.clone(), cancel.clone());
        tokio::task::spawn_blocking(move || read_chat(&path, &flag)).await.unwrap_or_default()
    };
    let (audio_result, chat) = tokio::join!(audio, chat);
    let _ = tokio::fs::remove_file(&chat_file).await;
    audio_result?;
    let audio = std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).find(|p| p.file_stem().is_some_and(|s| s == "audio")).ok_or("yt-dlp no dejó el audio del video.")?;
    let mut sound = BTreeMap::new();
    if voice {
        let (path, flag) = (audio.clone(), cancel.clone());
        let length = raw["duration"].as_f64().unwrap_or(0.0);
        status("Escuchando el audio…".into(), Some(0.5));
        let points = tokio::task::spawn_blocking(move || crate::clip_file::listen(&path, length, &flag, &|_| {})).await.map_err(|e| e.to_string())?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelado.".into());
        }
        sound = clip_audio::per_second(&points.ok_or("ffmpeg no pudo leer el audio del video.")?);
    }
    Ok(Listened { chat, sound, audio })
}

/// Picos del chat y de la voz de lo escuchado, elegidos según `mode`.
fn choose(heard: &Listened, length: f64, sensitivity: &str, mode: &str, taste: (f64, f64), emit: &Emit) -> Vec<Picked> {
    let mut peaks = Vec::new();
    if heard.chat.len() >= MIN_CHAT {
        let samples = samples_of(&heard.chat, 0.0, length);
        emit(ClipEvent::VodSeries(samples.iter().map(|s| Some(s.1)).collect()));
        peaks = find_peaks(&samples, sensitivity);
    }
    combine_with(&peaks, &clip_audio::find_voice_peaks(&heard.sound, sensitivity), &[], mode, taste)
}

/// Cuándo empezó el video (segundos desde 1970). Los clips guardan la hora en que pasó, como los de Kick.
fn epoch(vod: &Vod) -> f64 {
    if vod.start > 0.0 { vod.start } else { now_secs() - vod.duration }
}

/// Pasa un momento de segundos del video a la hora real.
fn dated(mut moment: Moment, from: f64) -> Moment {
    moment.t += from;
    moment.chat.iter_mut().for_each(|line| line.0 += from);
    moment
}

/// Un video corto (un clip o un short): entra entero a la biblioteca.
async fn whole(scan: &VodScan, source: &[String], dir: &Path, cancel: &AtomicBool, emit: &Emit) -> Result<String, String> {
    let vod = &scan.vod;
    emit(ClipEvent::VodStatus { text: "Es un video corto: se baja entero…".into(), fraction: None });
    let made = video(source, &scan.quality, None, dir, "entero", cancel).await?;
    let id = clip_id(epoch(vod));
    let dest = scan.folder.join(format!("{id}.mp4"));
    let (from, to) = (made, dest.clone());
    let (path, duration) = tokio::task::spawn_blocking(move || {
        // La carpeta de los clips puede estar en otro disco que la temporal
        std::fs::rename(&from, &to).or_else(|_| std::fs::copy(&from, &to).map(drop)).map_err(|e| explain(&e.to_string()))?;
        Ok::<_, String>(finish_clip(&to, 1.0))
    })
    .await
    .map_err(|e| e.to_string())??;
    let moment = Moment { id, source: vod.source_id(), t: duration, reasons: vec!["vod".into()], score: 0.0, label: vod.title.chars().take(60).collect(), before: duration, after: 0.0, found: now_secs(), chat: Vec::new() };
    let moment = dated(moment, epoch(vod));
    emit(ClipEvent::VodClip { vod: json!({ "uuid": vod.uuid, "at": 0.0, "title": vod.title }), moment: Box::new(moment), path, duration, name: vod.name.clone(), words: None });
    Ok("Listo: el video entró entero en Clips.".into())
}

async fn work(scan: &VodScan, whisper: &Whisper, cancel: &Arc<AtomicBool>, emit: &Emit) -> Result<String, String> {
    let status = |text: String, fraction: Option<f64>| emit(ClipEvent::VodStatus { text, fraction });
    prepare(emit).await?;
    status("Abriendo el video…".into(), None);
    // Se vuelve a preguntar: las direcciones del video vencen a las pocas horas
    let (vod, raw, saved) = info(&scan.vod.page, cancel).await?;
    let temp = Temp::new()?;
    let dir = &temp.0;
    let info_file = dir.join("info.json");
    tokio::fs::write(&info_file, saved).await.map_err(|e| explain(&e.to_string()))?;
    let source: Vec<String> = vec!["--load-info-json".into(), info_file.display().to_string()];
    tokio::fs::create_dir_all(&scan.folder).await.map_err(|e| e.to_string())?;
    if vod.duration <= SHORT {
        return whole(scan, &source, dir, cancel, emit).await;
    }
    let heard = listen(&source, &raw, dir, scan.voice, cancel, &status).await?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelado.".into());
    }
    let voice = voice_series(&heard.sound, 0.0, vod.duration);
    if !voice.is_empty() {
        emit(ClipEvent::VodVoice(voice));
    }
    let used_chat = heard.chat.len() >= MIN_CHAT;
    if !used_chat && !scan.voice {
        return Err("Sin chat y con la voz apagada no hay con qué buscar momentos. Prendé la voz en Ajustes.".into());
    }
    status("Buscando los mejores momentos…".into(), None);
    let mode = resolve_mode(&scan.mode, vod.duration);
    let talk = scan.talk.as_ref().filter(|(model, _)| crate::whisper::ready(model));
    let picked = choose(&heard, vod.duration, &scan.sensitivity, &if talk.is_some() { pool(&mode) } else { mode.clone() }, scan.taste, emit);
    let how = match (used_chat, vod.page.contains("twitch.tv")) {
        (true, _) => "",
        (false, true) => " Twitch no deja leer el chat de un video terminado: se buscó por el audio.",
        (false, false) => " El video no trae repetición del chat: se buscó por el audio.",
    };
    if picked.is_empty() {
        return Ok(format!("No se encontraron momentos fuertes en este video.{how}"));
    }
    let from = epoch(&vod);
    let moments: Vec<Moment> = picked
        .iter()
        .map(|p| moment_of(scan, *p, &heard.chat, 0.0, vod.duration, vod.source_id()))
        .map(|m| Moment { id: clip_id(from + m.t), ..m })
        .collect();
    let _ = tokio::fs::remove_file(&heard.audio).await;
    let found = |moment: &Moment| emit(ClipEvent::VodMoment { at: moment.t, label: moment.label.clone() });
    if talk.is_none() {
        moments.iter().for_each(found);
    }
    let total = moments.len();
    status(format!("Bajando y cortando clips… 0 de {total}"), Some(0.0));
    let ready = |c: Cut| emit(ClipEvent::VodClip { vod: json!({ "uuid": vod.uuid, "at": (c.moment.t * 10.0).round() / 10.0, "title": vod.title }), moment: Box::new(dated(c.moment, from)), path: c.path, duration: c.duration, name: vod.name.clone(), words: c.words });
    let tasks: Vec<Download<'_>> = moments
        .into_iter()
        .map(|moment| {
            let (source, folder) = (&source, &scan.folder);
            let task = async move {
                let made = video(source, &scan.quality, Some((moment.start(), moment.end())), dir, &moment.id, cancel).await;
                let result = match made {
                    Ok(made) => {
                        let (dest, thumb_at) = (folder.join(format!("{}.mp4", moment.id)), moment.before);
                        tokio::task::spawn_blocking(move || {
                            std::fs::rename(&made, &dest).or_else(|_| std::fs::copy(&made, &dest).map(drop)).map_err(|e| explain(&e.to_string()))?;
                            Ok(finish_clip(&dest, thumb_at))
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    }
                    Err(why) => Err(why),
                };
                (moment, result)
            };
            Box::pin(task) as _
        })
        .collect();
    let mut results = stream::iter(tasks).buffer_unordered(CUT_WORKERS);
    let (mut cuts, mut done, mut cut, mut failed) = (Vec::new(), 0, 0, None);
    while let Some((moment, result)) = results.next().await {
        done += 1;
        status(format!("Bajando y cortando clips… {done} de {total}"), Some(done as f64 / total as f64));
        match result {
            Ok((path, duration)) => {
                cut += 1;
                let clip = Cut { moment, path, duration, words: None };
                if talk.is_some() { cuts.push(clip) } else { ready(clip) }
            }
            Err(why) => failed = Some(why),
        }
    }
    let mut total = total;
    if let Some(talk) = talk {
        let best = keep_the_best(cuts, &mode, whisper, talk, cancel, &status).await;
        (cut, total) = (best.len(), best.len());
        best.iter().for_each(|c| found(&c.moment));
        best.into_iter().for_each(ready);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelado.".into());
    }
    match failed {
        Some(why) if cut == 0 => Err(why),
        Some(why) => Ok(format!("Listo: {cut} clip(s). Alguno no se pudo bajar: {why}")),
        None => Ok(format!("Listo: {cut} clip(s) de {total} momento(s).{how}")),
    }
}

/// Analiza un video de YouTube o Twitch y corta sus mejores momentos.
pub(crate) async fn run(scan: VodScan, whisper: Whisper, cancel: Arc<AtomicBool>, emit: Emit) {
    let result = work(&scan, &whisper, &cancel, &emit).await;
    emit(ClipEvent::VodDone(result));
}

/// Escucha el video entero para el video largo: lo que se dice, los gritos y los picos del chat.
pub(crate) async fn hear(vod: &Vod, talk: Option<(String, String)>, whisper: &Whisper, cancel: &Arc<AtomicBool>, emit: &Emit, folder: &Path) -> Result<crate::clip_story::Heard, String> {
    let status = |text: String, fraction: Option<f64>| emit(ClipEvent::VodStatus { text, fraction });
    prepare(emit).await?;
    status("Abriendo el video…".into(), None);
    let (vod, raw, _) = info(&vod.page, cancel).await?;
    let source = vec!["--".to_string(), vod.page.clone()];
    let heard = listen(&source, &raw, folder, false, cancel, &status).await?;
    let mut out = crate::clip_file::hear(&heard.audio, talk, whisper, cancel, emit, folder).await?;
    (out.title, out.channel) = (vod.title.clone(), vod.name.clone());
    if heard.chat.len() >= MIN_CHAT {
        // `clip_file::hear` ya anotó los gritos: se suman los picos del chat
        let peaks = find_peaks(&samples_of(&heard.chat, 0.0, out.seconds), "normal");
        out.marks.extend(combine_with(&peaks, &[], &[], "todos", (1.0, 1.0)).iter().map(|p| mark_of(p, 0.0)));
        out.marks.sort_by(|a, b| a.t.total_cmp(&b.t));
    }
    Ok(out)
}

/// Baja solo los tramos pedidos (segundos del video). Devuelve cada archivo y el segundo en el que arranca.
pub(crate) async fn fetch_spans(vod: &Vod, quality: &str, spans: &[(f64, f64)], cancel: &AtomicBool, folder: &Path, progress: &(dyn Fn(usize) + Sync)) -> Result<Vec<(PathBuf, f64)>, String> {
    let (vod, _, saved) = info(&vod.page, cancel).await?;
    let info_file = folder.join("info.json");
    tokio::fs::write(&info_file, saved).await.map_err(|e| explain(&e.to_string()))?;
    let source = vec!["--load-info-json".to_string(), info_file.display().to_string()];
    let mut out = Vec::new();
    for (i, (from, until)) in spans.iter().enumerate() {
        progress(i);
        // Un poco más de cada lado: el corte fino se hace al exportar
        let (from, until) = ((from - 2.0).max(0.0), (until + 2.0).min(vod.duration));
        out.push((video(&source, quality, Some((from, until)), folder, &format!("parte_{i}"), cancel).await?, from));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::LockExt;

    #[test]
    fn entiende_los_enlaces_de_youtube() {
        let want = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
        for link in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "youtube.com/watch?app=desktop&v=dQw4w9WgXcQ&t=120s&list=PLx",
            "https://youtu.be/dQw4w9WgXcQ?si=abc",
            "https://m.youtube.com/watch?v=dQw4w9WgXcQ#x",
            "https://www.youtube.com/live/dQw4w9WgXcQ?feature=share",
            "https://youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
            "  HTTPS://WWW.YOUTUBE.COM/watch?v=dQw4w9WgXcQ  ",
        ] {
            assert_eq!(parse_link(link), Some(Ok(want.to_string())), "{link}");
        }
        assert_eq!(parse_link("https://youtube.com/clip/Ugkx_abc-123"), Some(Ok("https://www.youtube.com/clip/Ugkx_abc-123".into())));
    }

    #[test]
    fn entiende_los_enlaces_de_twitch() {
        for link in ["https://www.twitch.tv/videos/2613702870?t=1h2m", "m.twitch.tv/videos/2613702870", "https://twitch.tv/ana/v/2613702870", "https://player.twitch.tv/?video=v2613702870&parent=x"] {
            assert_eq!(parse_link(link), Some(Ok("https://www.twitch.tv/videos/2613702870".into())), "{link}");
        }
        for link in ["https://clips.twitch.tv/Nombre-Raro_1", "https://www.twitch.tv/ana/clip/Nombre-Raro_1?filter=clips", "https://clips.twitch.tv/embed?clip=Nombre-Raro_1&parent=x"] {
            assert_eq!(parse_link(link), Some(Ok("https://clips.twitch.tv/Nombre-Raro_1".into())), "{link}");
        }
    }

    #[test]
    fn un_canal_no_es_un_video_y_lo_demas_es_de_kick() {
        for link in ["https://www.youtube.com/@alguien", "youtube.com/watch?v=corto", "https://twitch.tv/ana", "twitch.tv/videos/abc"] {
            assert!(matches!(parse_link(link), Some(Err(_))), "{link}");
        }
        for link in ["spreen", "https://kick.com/spreen", "https://notyoutube.com/watch?v=dQw4w9WgXcQ", "https://youtube.com.otro.test/watch?v=dQw4w9WgXcQ", "--exec calc", ""] {
            assert_eq!(parse_link(link), None, "{link}");
        }
    }

    #[test]
    fn lee_la_repeticion_del_chat() {
        let line = |offset: &str, item: Value| json!({ "replayChatItemAction": { "videoOffsetTimeMsec": offset, "actions": [{ "addChatItemAction": { "item": item } }] } }).to_string();
        let text = json!({ "liveChatTextMessageRenderer": { "authorName": { "simpleText": "@ana" }, "message": { "runs": [{ "text": "jaja " }, { "emoji": { "emojiId": "😂" } }, { "emoji": { "emojiId": "UC/x", "isCustomEmoji": true, "shortcuts": [":lul:"] } }] } } });
        assert_eq!(parse_live_chat(&line("12500", text.clone())), [(12.5, "ana".to_string(), "jaja 😂:lul:".to_string())]);
        // La sala de espera no cuenta, ni los avisos del sistema
        assert!(parse_live_chat(&line("0", text)).is_empty());
        assert!(parse_live_chat(&line("5000", json!({ "liveChatViewerEngagementMessageRenderer": { "message": { "runs": [{ "text": "x" }] } } }))).is_empty());
        assert!(parse_live_chat("esto no es json").is_empty());
    }

    #[test]
    fn dice_por_que_un_video_no_se_puede() {
        let base = json!({ "id": "x", "title": "T", "duration": 600, "uploader_id": "@Ana", "channel": "Ana", "live_status": "was_live", "release_timestamp": 100 });
        let vod = parse_info(&base, "https://www.youtube.com/watch?v=x").unwrap();
        assert_eq!((vod.slug.as_str(), vod.name.as_str(), vod.start, vod.duration), ("ana", "Ana", 100.0, 600.0));
        assert_eq!(vod.source_id(), "youtube:ana");
        let with = |key: &str, value: &str| {
            let mut raw = base.clone();
            raw[key] = json!(value);
            parse_info(&raw, "p").unwrap_err()
        };
        assert!(with("live_status", "is_live").contains("en vivo"));
        assert!(with("availability", "subscriber_only").contains("suscriptores"));
        assert!(with("availability", "private").contains("privado"));
    }

    #[test]
    fn pide_el_tramo_en_la_calidad_elegida() {
        assert!(video_format("720").starts_with("bv*[height<=720][protocol^=m3u8]+ba"));
        assert!(video_format("best").starts_with("bv*[protocol^=m3u8]+ba"));
    }

    /// A mano, con videos públicos: `HUB_WEB=<link> HUB_WEB_OUT=<carpeta> [HUB_WEB_MODE=5] cargo test -p hub mide_un_video_web -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "usa la red y baja yt-dlp"]
    async fn mide_un_video_web() {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let out = PathBuf::from(var("HUB_WEB_OUT").expect("HUB_WEB_OUT"));
        for link in var("HUB_WEB").expect("HUB_WEB").split(';') {
            let start = std::time::Instant::now();
            let made = Arc::new(std::sync::Mutex::new(Vec::new()));
            let kept = made.clone();
            let emit: Emit = Arc::new(move |event| match event {
                ClipEvent::Preparing { text, fraction } if (fraction * 100.0) as i64 % 25 == 0 => println!("  {text} {:.0} %", fraction * 100.0),
                ClipEvent::VodStatus { text, .. } if !text.starts_with("Bajando… audio") => println!("  [{:>4.0} s] {text}", start.elapsed().as_secs_f64()),
                ClipEvent::VodClip { ref moment, ref path, duration, .. } => {
                    println!("  clip {} | {:.1} | {} | {duration:.1} s | {} | {} mensajes", moment.id, moment.score, moment.label, path.display(), moment.chat.len());
                    kept.locked().push(event);
                }
                ClipEvent::VodDone(result) => println!("  [{:>4.0} s] {result:?}", start.elapsed().as_secs_f64()),
                _ => {}
            });
            let page = parse_link(link).expect("enlace").expect("video");
            let vod = find(&page, &emit).await.unwrap().remove(0);
            println!("{} | {} | {:.0} s", vod.source_id(), vod.title, vod.duration);
            let scan = VodScan { vod, mode: var("HUB_WEB_MODE").unwrap_or("5".into()), sensitivity: "normal".into(), quality: "480".into(), duration: 40.0, after: 10.0, voice: true, people: false, taste: (1.0, 1.0), talk: var("HUB_WEB_MODEL").map(|m| (m, "es".to_string())), folder: out.clone() };
            // `HUB_WEB_CANCEL=<segundos>`: cancelar a mitad de camino y ver que no quede nada
            let cancel = Arc::new(AtomicBool::new(false));
            if let Some(after) = var("HUB_WEB_CANCEL").and_then(|v| v.parse().ok()) {
                let stop = cancel.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(after)).await;
                    stop.store(true, Ordering::Relaxed);
                });
                run(scan, Whisper::default(), cancel, emit).await;
                println!("  [{:>4.0} s] volvió tras cancelar", start.elapsed().as_secs_f64());
                continue;
            }
            run(scan, Whisper::default(), cancel, emit).await;
            // Lo que falta para tener algo que subir: exportar el primero en vertical
            let mut settings = crate::clipper::default_settings();
            settings["folder"] = serde_json::json!(out.display().to_string());
            let mut engine = crate::clipper::Clipper::new(settings);
            let first = made.locked().drain(..).next().expect("salió al menos un clip");
            engine.on_event(first, now_secs());
            let id = engine.library.clips[0]["id"].as_str().unwrap().to_string();
            let job = engine.export_job(&id, false).expect("exportable");
            let done = crate::clip_sources::encode(&job, &AtomicBool::new(false), &|_, _| {}).expect("exportar");
            println!("  [{:>4.0} s] exportado: {}", start.elapsed().as_secs_f64(), done.display());
        }
    }
}

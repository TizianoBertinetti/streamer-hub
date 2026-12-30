//! VODs de Kick: busca los mejores momentos de un stream que ya terminó y los corta (`app/clip_vod.py`).
//!
//! Se mide el chat por muestras a lo largo de todo el VOD y, a la vez, se escucha el audio de la versión
//! más liviana. Después se bajan solo los pedazos de video de cada momento. Son endpoints que usa la
//! página de Kick, no una API oficial: pueden cambiar.

use crate::sync::LockExt;
use crate::clip_audio::{self, VoicePeak};
use crate::clip_sources::{clean_slug, cut_segments, finish_clip, parse_master, parse_media, parse_time, pick_variant, Segment};
use crate::clipper::{clip_id, message_weight, thresholds, ClipEvent, Moment, REACTION};
use crate::summary::now_secs;
use futures_util::future::BoxFuture;
use futures_util::{stream, FutureExt as _, StreamExt as _};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Medir un tramo del VOD: (orden, mensajes por segundo y lo que se midió).
type RateTask<'a> = BoxFuture<'a, (usize, Option<(f64, f64, usize)>)>;
/// Cortar un momento: el momento y, si salió, (archivo, duración).
type CutTask<'a> = BoxFuture<'a, (&'a Moment, Option<(PathBuf, f64)>)>;

/// Kick bloquea un User-Agent de Chrome si el pedido no viene de un Chrome de verdad: este corto pasa.
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)";
/// Lo que tardaba el stream en llegar a la gente que escribía.
const VOD_DELAY: f64 = 5.0;
/// Cada pedido del historial trae 5 s de chat o 25 mensajes, lo que llegue primero.
const WINDOW: f64 = 5.0;
const PAGE: usize = 25;
const WORKERS: usize = 8;
const MAX_SAMPLES: f64 = 4000.0;
const MIN_STEP: f64 = 10.0;
const MIN_RATE: f64 = 0.5;
/// Lo normal se calcula con ±10 min de stream.
const LOCAL: f64 = 600.0;
const APART: f64 = 75.0;
const STRONG: f64 = 4.0;
const VERY_STRONG: f64 = 6.0;
const BOTH_BONUS: f64 = 0.5;
const PAIR_BEFORE: f64 = 25.0;
const PAIR_AFTER: f64 = 10.0;
const CUT_WORKERS: usize = 3;
/// Lo que tarda alguien en publicar un clip después de lo que pasó.
const CLIP_LAG: f64 = 15.0;
/// Cuánto suma cada clip de la gente (hasta tres).
const PEOPLE_BONUS: f64 = 0.8;
/// Páginas de clips que se miran como mucho (20 por página).
const CLIP_PAGES: usize = 15;
pub const MODES: [(&str, &str); 5] = [("fuertes", "Todos los momentos fuertes"), ("muy_fuertes", "Solo los muy fuertes"), ("10", "Los 10 mejores"), ("20", "Los 20 mejores"), ("30", "Los 30 mejores")];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Vod {
    pub uuid: String,
    pub title: String,
    pub start: f64,
    pub duration: f64,
    pub source: String,
    pub thumb: String,
    pub live: bool,
    pub views: i64,
    pub channel_id: i64,
    pub slug: String,
    pub name: String,
    /// El id del vivo: los clips que hizo la gente lo traen.
    pub live_id: i64,
}

/// Lo que hace falta para analizar un VOD.
#[derive(Debug, Clone, PartialEq)]
pub struct VodScan {
    pub vod: Vod,
    pub mode: String,
    pub sensitivity: String,
    pub quality: String,
    pub duration: f64,
    pub after: f64,
    pub voice: bool,
    pub folder: PathBuf,
    /// Usar los clips que hizo la gente durante el vivo.
    pub people: bool,
    /// Lo aprendido del canal: cuánto valen el chat y la voz (1 es neutro).
    pub taste: (f64, f64),
}

/// Link de un VOD -> (canal o "", uuid). Si es solo un canal -> (canal, "").
pub fn parse_vod_link(text: &str) -> (String, String) {
    static LINK: OnceLock<Regex> = OnceLock::new();
    let re = LINK.get_or_init(|| Regex::new(r"(?i)kick\.com/(?:([\w\-]+)/videos|video)/([0-9a-f]{8}-[0-9a-f\-]{27})").expect("expresión fija"));
    match re.captures(text.trim()) {
        Some(found) => (found.get(1).map_or_else(String::new, |m| m.as_str().to_lowercase()), found[2].to_lowercase()),
        None => (clean_slug(text), String::new()),
    }
}

/// Segundos desde 1970 -> lo que entiende el historial del chat.
pub fn iso(t: f64) -> String {
    chrono::DateTime::from_timestamp_millis((t * 1000.0) as i64).map_or_else(String::new, |d| d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}

/// «2026-10-07 20:12:52» (UTC) -> segundos desde 1970.
fn start_time(text: &str) -> Option<f64> {
    let text = text.trim().replacen(' ', "T", 1);
    if text.is_empty() {
        return None;
    }
    let zoned = text.ends_with('Z') || text.get(10..).is_some_and(|rest| rest.contains('+'));
    parse_time(&if zoned { text } else { format!("{text}Z") })
}

/// Un video de la API de Kick -> lo que usa la app.
pub fn parse_vod(item: &Value, channel: Option<&Value>) -> Vod {
    let live = if item["livestream"].is_object() { &item["livestream"] } else { item };
    let video = if item["video"].is_object() { &item["video"] } else { item };
    let owner = channel.unwrap_or(&live["channel"]);
    let thumb = [&item["thumbnail"], &live["thumbnail"]].into_iter().find(|t| !t.is_null()).unwrap_or(&Value::Null);
    let text = |value: &Value| value.as_str().unwrap_or("").to_string();
    let slug = text(&owner["slug"]);
    Vod {
        uuid: text(&video["uuid"]),
        title: text(&live["session_title"]),
        start: live["start_time"].as_str().or(live["created_at"].as_str()).and_then(start_time).unwrap_or(0.0),
        duration: live["duration"].as_f64().unwrap_or(0.0) / 1000.0,
        source: text(&item["source"]),
        thumb: thumb["src"].as_str().or(thumb.as_str()).unwrap_or("").to_string(),
        live: live["is_live"].as_bool().unwrap_or(false),
        views: video["views"].as_i64().or(item["views"].as_i64()).unwrap_or(0),
        channel_id: live["channel_id"].as_i64().or(owner["id"].as_i64()).unwrap_or(0),
        name: owner["user"]["username"].as_str().map_or_else(|| slug.clone(), str::to_string),
        live_id: live["id"].as_i64().or_else(|| live["id"].as_str().and_then(|i| i.parse().ok())).unwrap_or(0),
        slug,
    }
}

/// Una muestra del chat -> (mensajes con peso por segundo, personas distintas).
pub fn measure(messages: &[(f64, String, String)], t: f64, cursor: Option<f64>) -> (f64, usize) {
    let span = match cursor {
        // Vinieron todos: el chat iba más rápido que la ventana
        Some(cursor) if messages.len() >= PAGE => WINDOW.min((cursor - t).max(0.5)),
        _ => WINDOW,
    };
    let weight: f64 = messages.iter().map(|(_, _, text)| message_weight(text)).sum();
    // Risas, hype o muchos escribiendo lo mismo: la muestra pesa más
    let boost = crate::chat_mood::read(messages.iter().map(|(_, user, text)| (user.as_str(), text.as_str()))).boost;
    (weight * boost / span, messages.iter().map(|(_, user, _)| user.to_lowercase()).collect::<HashSet<_>>().len())
}

fn floor_of(sensitivity: &str) -> f64 {
    match sensitivity {
        "baja" => 2.2,
        "alta" => 1.4,
        _ => 1.8,
    }
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    match sorted.len() {
        0 => 0.0,
        n if n % 2 == 1 => sorted[n / 2],
        n => (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0,
    }
}

/// Un pico de chat: hora, veces lo normal, lo normal y primera muestra alta.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChatPeak {
    pub t: f64,
    pub ratio: f64,
    pub base: f64,
    pub first: f64,
}

/// Para el gráfico: lo más fuerte de cada 30 s, en dB sobre lo normal.
pub fn voice_series(seconds: &BTreeMap<i64, f64>, start: f64, end: f64) -> Vec<Option<f64>> {
    let series = clip_audio::excess_series(seconds);
    if series.is_empty() {
        return Vec::new();
    }
    let mut out = vec![None; ((end - start) / 30.0).max(0.0) as usize + 1];
    for (t, excess) in series {
        let index = ((t as f64 - start) / 30.0).floor();
        if index >= 0.0 && (index as usize) < out.len() {
            let slot: &mut Option<f64> = &mut out[index as usize];
            *slot = Some(slot.unwrap_or(0.0).max(excess.max(0.0)));
        }
    }
    out
}

/// `samples`: (hora, ritmo, personas) ordenadas.
pub fn find_peaks(samples: &[(f64, f64, usize)], sensitivity: &str) -> Vec<ChatPeak> {
    if samples.len() < 5 {
        return Vec::new();
    }
    let times: Vec<f64> = samples.iter().map(|s| s.0).collect();
    let rates: Vec<f64> = samples.iter().map(|s| s.1).collect();
    let floor = floor_of(sensitivity);
    let (_, min_weight, min_people) = thresholds(sensitivity);
    let min_rate = min_weight / 6.0;
    let step = (times[times.len() - 1] - times[0]) / (times.len() - 1) as f64;
    let mut groups: Vec<(f64, ChatPeak)> = Vec::new();
    for (t, rate, people) in samples.iter().copied() {
        let low = times.partition_point(|x| *x < t - LOCAL);
        let high = times.partition_point(|x| *x <= t + LOCAL);
        let base = median(&rates[low..high]).max(MIN_RATE);
        let ratio = rate / base;
        if ratio < floor || rate < min_rate || people < min_people {
            continue;
        }
        match groups.last_mut() {
            Some((last, peak)) if t - *last <= step * 2.5 => {
                *last = t;
                if ratio > peak.ratio {
                    (peak.t, peak.ratio, peak.base) = (t, ratio, base);
                }
            }
            _ => groups.push((t, ChatPeak { t, ratio, base, first: t })),
        }
    }
    let mut peaks: Vec<ChatPeak> = groups.into_iter().map(|(_, peak)| peak).collect();
    peaks.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
    let mut chosen: Vec<ChatPeak> = Vec::new();
    for peak in peaks {
        if chosen.iter().all(|c| (peak.t - c.t).abs() >= APART) {
            chosen.push(ChatPeak { ratio: (peak.ratio * 100.0).round() / 100.0, ..peak });
        }
    }
    chosen.sort_by(|a, b| a.t.total_cmp(&b.t));
    chosen
}

/// Un momento elegido, en la hora del video.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picked {
    pub t: f64,
    pub chat: Option<ChatPeak>,
    pub voice: Option<VoicePeak>,
    pub score: f64,
    /// Cuántos clips hizo la gente de este momento.
    pub people: usize,
}

/// Un clip que hizo alguien durante el vivo: cuándo se publicó y cuánto dura.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PeopleClip {
    pub created: f64,
    pub duration: f64,
}

impl PeopleClip {
    /// Dónde está, más o menos, lo que se clipeó: termina un rato antes de publicarlo.
    pub fn center(&self) -> f64 {
        self.created - CLIP_LAG - self.duration.min(60.0) / 2.0
    }

    fn covers(&self, t: f64) -> bool {
        self.created - self.duration - CLIP_LAG - 20.0 <= t && t <= self.created + 5.0
    }
}

/// Una página de los clips de un canal -> (los de este vivo, la siguiente página, el más viejo de la página).
pub fn parse_clips_page(raw: &Value, live_id: i64) -> (Vec<PeopleClip>, Option<String>, Option<f64>) {
    let list = raw["clips"].as_array().cloned().unwrap_or_default();
    let created = |c: &Value| c["created_at"].as_str().and_then(parse_time);
    let oldest = list.iter().filter_map(created).reduce(f64::min);
    let mine = list
        .iter()
        .filter(|c| c["livestream_id"].as_str().and_then(|i| i.parse::<i64>().ok()).or(c["livestream_id"].as_i64()) == Some(live_id))
        .filter_map(|c| Some(PeopleClip { created: created(c)?, duration: c["duration"].as_f64().unwrap_or(30.0).clamp(1.0, 180.0) }))
        .collect();
    let next = match &raw["nextCursor"] {
        Value::Null => None,
        Value::String(text) if text.is_empty() => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    };
    (mine, next, oldest)
}

/// Qué páginas de clips pedir según hace cuánto empezó el VOD: (orden, período, páginas).
pub fn clip_queries(age: f64) -> Vec<(&'static str, &'static str, usize)> {
    let day = 86_400.0;
    let time = if age <= day { "day" } else if age <= 7.0 * day { "week" } else if age <= 30.0 * day { "month" } else { "all" };
    let mut out = vec![("view", time, 10)];
    if age <= 2.0 * day {
        out.push(("date", "all", CLIP_PAGES));
    }
    out
}

/// Junta los picos con los clips que hizo la gente: suman puntaje, y dos o más juntos son un momento.
pub fn combine_with(chat: &[ChatPeak], voices: &[VoicePeak], people: &[PeopleClip], mode: &str, taste: (f64, f64)) -> Vec<Picked> {
    let mut extra: Vec<Picked> = Vec::new();
    // Grupos de clips de la gente que no caen sobre ningún pico
    let mut centers: Vec<f64> = people.iter().map(PeopleClip::center).collect();
    centers.sort_by(f64::total_cmp);
    let mut group: Vec<f64> = Vec::new();
    for center in centers.into_iter().chain([f64::INFINITY]) {
        if group.last().is_some_and(|last| center - last > 60.0) {
            if group.len() >= 2 {
                let t = group.iter().sum::<f64>() / group.len() as f64;
                extra.push(Picked { t, chat: None, voice: None, score: 2.0 + group.len() as f64, people: 0 });
            }
            group.clear();
        }
        group.push(center);
    }
    let mut picked = combine_all(chat, voices, &extra);
    for candidate in &mut picked {
        let near = people.iter().filter(|c| c.covers(candidate.t)).count();
        if near > 0 && (candidate.chat.is_some() || candidate.voice.is_some()) {
            candidate.score += PEOPLE_BONUS * near.min(3) as f64;
        }
        candidate.people = near.max(candidate.people);
        candidate.score *= match (candidate.chat.is_some(), candidate.voice.is_some()) {
            (true, true) => (taste.0 + taste.1) / 2.0,
            (true, false) => taste.0,
            (false, true) => taste.1,
            _ => 1.0,
        };
    }
    choose(picked, mode)
}

/// Junta los picos de chat y de voz en momentos, elegidos según `mode`.
pub fn combine(chat: &[ChatPeak], voices: &[VoicePeak], mode: &str) -> Vec<Picked> {
    choose(combine_all(chat, voices, &[]), mode)
}

/// Todos los candidatos: picos de chat (con su grito, si hay), gritos solos y los que se sumen.
fn combine_all(chat: &[ChatPeak], voices: &[VoicePeak], extra: &[Picked]) -> Vec<Picked> {
    let mut candidates = Vec::new();
    let mut used = HashSet::new();
    for peak in chat {
        let seen = peak.first.min(peak.t) - VOD_DELAY - REACTION + 3.0;
        let near = voices.iter().enumerate().filter(|(i, v)| !used.contains(i) && seen - PAIR_BEFORE <= v.t && v.t <= seen + PAIR_AFTER).max_by(|a, b| a.1.excess.total_cmp(&b.1.excess));
        let (t, voice, score) = match near {
            Some((index, voice)) => {
                used.insert(index);
                let strength = clip_audio::voice_score(voice.excess);
                (voice.first + 1.0, Some(*voice), peak.ratio.max(strength) + BOTH_BONUS * peak.ratio.min(strength))
            }
            None => (seen, None, peak.ratio),
        };
        candidates.push(Picked { t, chat: Some(*peak), voice, score, people: 0 });
    }
    for (index, voice) in voices.iter().enumerate() {
        if !used.contains(&index) {
            candidates.push(Picked { t: voice.first + 1.0, chat: None, voice: Some(*voice), score: clip_audio::voice_score(voice.excess), people: 0 });
        }
    }
    // Lo que se suma (los clips de la gente) solo si no cae sobre otro candidato
    for other in extra {
        if candidates.iter().all(|c| (c.t - other.t).abs() >= 40.0) {
            candidates.push(*other);
        }
    }
    candidates
}

/// Elige según `mode`: los fuertes, los muy fuertes o los N mejores, sin dos que muestren lo mismo.
fn choose(mut candidates: Vec<Picked>, mode: &str) -> Vec<Picked> {
    let count = mode.parse::<usize>().ok();
    let minimum = match mode {
        "fuertes" => STRONG,
        "muy_fuertes" => VERY_STRONG,
        _ => f64::MIN,
    };
    candidates.retain(|c| c.score >= minimum);
    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut chosen: Vec<Picked> = Vec::new();
    for candidate in candidates {
        // Que dos clips no muestren lo mismo
        if chosen.iter().all(|c| (candidate.t - c.t).abs() >= 40.0) {
            chosen.push(candidate);
        }
        if count.is_some_and(|n| chosen.len() >= n) {
            break;
        }
    }
    chosen.sort_by(|a, b| a.t.total_cmp(&b.t));
    chosen
}

/// Con todo el chat alrededor de un pico: el segundo en que empezó a subir.
pub fn reaction_start(messages: &[(f64, String, String)], peak: f64, base: f64) -> Option<f64> {
    let mut buckets: HashMap<i64, f64> = HashMap::new();
    for (t, _, text) in messages {
        *buckets.entry(*t as i64).or_insert(0.0) += message_weight(text);
    }
    let (low, high) = (*buckets.keys().min()?, *buckets.keys().max()?);
    let window = |s: i64| ((s - 5)..=s).filter_map(|k| buckets.get(&k)).sum::<f64>();
    let top = (low..=high).filter(|s| (*s as f64 - peak).abs() <= 15.0).max_by(|a, b| window(*a).total_cmp(&window(*b)))?;
    let quiet = base * 6.0 * 1.4;
    let mut second = top;
    while second > top - 20 && window(second - 1) >= quiet {
        second -= 1;
    }
    Some((second - 1) as f64)
}

/// Lee una página del historial del chat -> (mensajes, hora exacta del último).
pub fn parse_chat_page(raw: &Value) -> (Vec<(f64, String, String)>, Option<f64>) {
    static EMOTE: OnceLock<Regex> = OnceLock::new();
    let emote = EMOTE.get_or_init(|| Regex::new(r"\[emote:\d+:([^\]]+)\]").expect("expresión fija"));
    let data = &raw["data"];
    let messages = data["messages"]
        .as_array()
        .into_iter()
        .flatten()
        // Las respuestas también son chat; lo demás (avisos del sistema) no
        .filter(|m| matches!(m["type"].as_str().unwrap_or("message"), "message" | "reply"))
        .filter_map(|m| Some((parse_time(m["created_at"].as_str()?)?, m["sender"]["username"].as_str().unwrap_or("").to_string(), emote.replace_all(m["content"].as_str().unwrap_or(""), "$1").to_string())))
        .collect();
    let cursor = data["cursor"].as_str().and_then(|c| c.parse::<f64>().ok()).or(data["cursor"].as_f64()).filter(|c| *c > 0.0).map(|c| c / 1e6);
    (messages, cursor)
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().user_agent(UA).timeout(Duration::from_secs(30)).build().map_err(|e| e.to_string())
}

async fn get_bytes(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, Option<u16>> {
    let response = http.get(url).header("Accept", "*/*").send().await.map_err(|_| None)?;
    if !response.status().is_success() {
        return Err(Some(response.status().as_u16()));
    }
    response.bytes().await.map(|b| b.to_vec()).map_err(|_| None)
}

async fn get_json(http: &reqwest::Client, url: &str) -> Result<Value, Option<u16>> {
    serde_json::from_slice(&get_bytes(http, url).await?).map_err(|_| None)
}

/// Los VODs de un canal, o el del link pegado.
pub async fn find_vods(text: &str) -> Result<Vec<Vod>, String> {
    let (slug, uuid) = parse_vod_link(text);
    if slug.is_empty() && uuid.is_empty() {
        return Err("Escribí el nombre del canal o pegá el link de un VOD.".to_string());
    }
    let http = client()?;
    let fail = |code: Option<u16>| if code == Some(404) { "No existe ese canal o VOD.".to_string() } else { "No se pudo leer Kick.".to_string() };
    if !uuid.is_empty() {
        return Ok(vec![parse_vod(&get_json(&http, &format!("https://kick.com/api/v1/video/{uuid}")).await.map_err(fail)?, None)]);
    }
    let info = get_json(&http, &format!("https://kick.com/api/v2/channels/{slug}")).await.map_err(fail)?;
    let channel = json!({ "id": info["id"], "slug": slug, "user": { "username": info["user"]["username"].as_str().unwrap_or(&slug) } });
    let items = get_json(&http, &format!("https://kick.com/api/v2/channels/{slug}/videos")).await.map_err(fail)?;
    Ok(items.as_array().into_iter().flatten().map(|item| parse_vod(item, Some(&channel))).filter(|v| !v.source.is_empty() && !v.live && v.duration > 0.0).collect())
}

type Emit = Arc<dyn Fn(ClipEvent) + Send + Sync>;

struct Job {
    scan: VodScan,
    http: reqwest::Client,
    cancel: Arc<AtomicBool>,
    emit: Emit,
    progress: Mutex<BTreeMap<&'static str, f64>>,
}

impl Job {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn status(&self, text: impl Into<String>, fraction: Option<f64>) {
        (self.emit)(ClipEvent::VodStatus { text: text.into(), fraction });
    }

    fn report(&self, part: &'static str, fraction: f64) {
        let parts = {
            let mut progress = self.progress.locked();
            progress.insert(part, fraction);
            progress.clone()
        };
        let text = parts.iter().map(|(k, v)| format!("{k} {} %", (v * 100.0) as i64)).collect::<Vec<_>>().join(" · ");
        self.status(format!("Midiendo… {text}"), Some(parts.values().sum::<f64>() / parts.len() as f64));
    }

    async fn segments(&self, url: &str) -> Vec<Segment> {
        let text = get_bytes(&self.http, url).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        parse_media(&text, url).0.into_iter().filter(|s| s.at.is_some()).collect()
    }

    async fn chat_page(&self, t: f64) -> Result<(Vec<(f64, String, String)>, Option<f64>), Option<u16>> {
        let url = format!("https://kick.com/api/v2/channels/{}/messages?start_time={}", self.scan.vod.channel_id, iso(t));
        get_json(&self.http, &url).await.map(|raw| parse_chat_page(&raw))
    }

    /// Los clips que hizo la gente durante este vivo (si se pidió y Kick los da). Se miran los más vistos
    /// del período del VOD y, si es reciente, también los más nuevos (en canales grandes hay cientos por hora).
    async fn people_clips(&self, start: f64, end: f64) -> Vec<PeopleClip> {
        let vod = &self.scan.vod;
        if !self.scan.people || vod.live_id == 0 || vod.slug.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<PeopleClip> = Vec::new();
        for (sort, time, pages) in clip_queries(now_secs() - start) {
            let mut cursor = None::<String>;
            for _ in 0..pages {
                if self.cancelled() {
                    return found;
                }
                let mut url = format!("https://kick.com/api/v2/channels/{}/clips?sort={sort}&time={time}", vod.slug);
                if let Some(next) = &cursor {
                    url.push_str(&format!("&cursor={}", crate::kick_account::encode(next)));
                }
                let Ok(raw) = get_json(&self.http, &url).await else { break };
                let (mine, next, oldest) = parse_clips_page(&raw, vod.live_id);
                for clip in mine {
                    if start <= clip.created && clip.created <= end + 600.0 && !found.contains(&clip) {
                        found.push(clip);
                    }
                }
                // Por fecha vienen del más nuevo al más viejo: antes del vivo ya no hay nada
                if next.is_none() || (sort == "date" && oldest.is_none_or(|o| o < start)) {
                    break;
                }
                cursor = next;
            }
        }
        found
    }

    /// Mide el chat a lo largo de todo el VOD.
    async fn sample(&self, start: f64, end: f64) -> Vec<(f64, f64, usize)> {
        let step = MIN_STEP.max((end - start) / MAX_SAMPLES);
        let times: Vec<f64> = (0..).map(|i| start + f64::from(i) * step).take_while(|t| *t < end - WINDOW).collect();
        let total = times.len().max(1);
        let mut rates: Vec<Option<f64>> = vec![None; times.len()];
        let tasks: Vec<RateTask<'_>> = times.into_iter().enumerate().map(|(index, t)| async move {
            for attempt in 0..3u32 {
                if self.cancelled() {
                    return (index, None);
                }
                match self.chat_page(t).await {
                    Ok((messages, cursor)) => {
                        let (rate, people) = measure(&messages, t, cursor);
                        return (index, Some((t, rate, people)));
                    }
                    Err(Some(code)) if !matches!(code, 429 | 500 | 502 | 503 | 504) => return (index, None),
                    Err(_) => tokio::time::sleep(Duration::from_secs_f64(1.5 * f64::from(attempt + 1))).await,
                }
            }
            (index, None)
        }.boxed()).collect();
        let mut results = stream::iter(tasks).buffer_unordered(WORKERS);
        let (mut samples, mut done) = (Vec::with_capacity(total), 0);
        while let Some((index, sample)) = results.next().await {
            done += 1;
            rates[index] = sample.map(|s| s.1);
            samples.extend(sample);
            if done % 20 == 0 || done == total {
                self.report("chat", done as f64 / total as f64);
                (self.emit)(ClipEvent::VodSeries(rates.clone()));
            }
        }
        samples.sort_by(|a: &(f64, f64, usize), b| a.0.total_cmp(&b.0));
        samples
    }

    /// Escucha el audio de todo el VOD: {segundo: dB}.
    async fn listen(&self, segments: Vec<Segment>) -> BTreeMap<i64, f64> {
        let total = segments.len().max(1);
        let tasks: Vec<BoxFuture<'_, Vec<(f64, f64)>>> = segments.into_iter().map(|segment| async move {
            for attempt in 0..3u64 {
                if self.cancelled() {
                    return Vec::new();
                }
                if let Ok(data) = get_bytes(&self.http, &segment.uri).await {
                    let at = segment.at.unwrap_or(0.0);
                    let points = tokio::task::spawn_blocking(move || clip_audio::loudness(data)).await.unwrap_or_default();
                    return points.into_iter().map(|(offset, db)| (at + offset, db)).collect();
                }
                tokio::time::sleep(Duration::from_secs(1 + attempt)).await;
            }
            Vec::new()
        }.boxed()).collect();
        let mut results = stream::iter(tasks).buffer_unordered(WORKERS);
        let (mut points, mut done): (Vec<(f64, f64)>, usize) = (Vec::new(), 0);
        while let Some(found) = results.next().await {
            points.extend(found);
            done += 1;
            if done % 10 == 0 || done == total {
                self.report("voz", done as f64 / total as f64);
            }
        }
        clip_audio::per_second(&points)
    }

    /// Todo el chat entre dos horas, pidiendo una página tras otra.
    async fn chat_between(&self, from: f64, to: f64) -> Vec<(f64, String, String)> {
        let (mut out, mut t) = (Vec::new(), from);
        for _ in 0..80 {
            if t >= to || self.cancelled() {
                break;
            }
            let Ok((messages, cursor)) = self.chat_page(t).await else {
                t += WINDOW;
                continue;
            };
            let full = messages.len() >= PAGE;
            out.extend(messages.into_iter().filter(|m| m.0 < to));
            t = cursor.filter(|c| full && *c > t).map_or(t + WINDOW, |c| c + 0.001);
        }
        out
    }

    /// Arma el momento: cuándo arrancó y el chat que lo acompaña.
    async fn refine(&self, picked: Picked, start: f64, end: f64) -> Moment {
        let scan = &self.scan;
        let after = scan.after.max(2.0).min(scan.duration.max(10.0) - 5.0);
        let before = scan.duration.max(10.0) - after;
        let mut at = picked.t;
        let messages = self.chat_between(at + VOD_DELAY - 40.0, at + VOD_DELAY + REACTION + after + 5.0).await;
        let (mut reasons, mut label) = (vec!["vod".to_string()], Vec::new());
        if let Some(chat) = picked.chat {
            if picked.voice.is_none() {
                // Sin grito, la hora sale de cuándo arrancó el chat
                if let Some(rise) = reaction_start(&messages, chat.t, chat.base) {
                    at = rise - VOD_DELAY - REACTION + 3.0;
                }
            }
            reasons.push("chat".to_string());
            label.push(format!("chat {:.1}×", chat.ratio));
        }
        if let Some(voice) = picked.voice {
            reasons.push("voice".to_string());
            label.push(format!("voz +{:.0} dB", voice.excess));
        }
        if picked.people > 0 {
            reasons.push("people".to_string());
            label.push(if picked.people == 1 { "1 clip de la gente".to_string() } else { format!("{} clips de la gente", picked.people) });
        }
        // Qué hizo el chat justo ahí: le pone nombre
        let from = at + VOD_DELAY - 2.0;
        let around = messages.iter().filter(|(t, _, _)| from <= *t && *t <= from + REACTION + 14.0);
        if let Some(name) = crate::chat_mood::read(around.map(|(_, u, x)| (u.as_str(), x.as_str()))).label {
            label.insert(0, name);
        }
        let (before, after) = (before.min(at - start), after.min((end - at).max(2.0)));
        let chat: Vec<(f64, String, String)> = messages.into_iter().map(|(t, u, x)| (((t - VOD_DELAY) * 10.0).round() / 10.0, u, x)).filter(|m| at - before <= m.0 && m.0 <= at + after + REACTION).collect();
        let keep = chat.len().saturating_sub(60);
        Moment { id: clip_id(at), source: format!("kick:{}", scan.vod.slug), t: at, reasons, score: (picked.score * 100.0).round() / 100.0, label: label.join(" · "), before, after, found: now_secs(), chat: chat[keep..].to_vec() }
    }

    /// Baja el video de un momento y lo corta sin recodificar.
    async fn cut(&self, moment: &Moment, segments: &[Segment], base: &std::path::Path) -> Option<(PathBuf, f64)> {
        let need: Vec<&Segment> = segments.iter().filter(|s| s.at.is_some_and(|at| at + s.duration > moment.start() && at < moment.end())).collect();
        if need.is_empty() {
            return None;
        }
        let folder = base.join(&moment.id);
        tokio::fs::create_dir_all(&folder).await.ok()?;
        let mut parts = Vec::new();
        for segment in need {
            let path = folder.join(format!("{}.ts", segment.seq));
            let mut saved = false;
            for attempt in 0..3u64 {
                if self.cancelled() {
                    return None;
                }
                if let Ok(data) = get_bytes(&self.http, &segment.uri).await {
                    saved = tokio::fs::write(&path, data).await.is_ok();
                    break;
                }
                tokio::time::sleep(Duration::from_secs(1 + attempt)).await;
            }
            if !saved {
                return None;
            }
            parts.push((segment.at?, path));
        }
        let (start, end, dest) = (moment.start(), moment.end(), self.scan.folder.join(format!("{}.mp4", moment.id)));
        let thumb_at = moment.before;
        let result = tokio::task::spawn_blocking(move || cut_segments(&parts, start, end, &dest).map(|()| finish_clip(&dest, thumb_at))).await.ok()?;
        let _ = tokio::fs::remove_dir_all(&folder).await;
        result.ok()
    }

    async fn work(&self) -> Result<String, String> {
        let vod = &self.scan.vod;
        self.status("Abriendo el VOD…", None);
        let master = get_bytes(&self.http, &vod.source).await.map_err(|_| "No se pudo abrir el VOD.")?;
        let variants = parse_master(&String::from_utf8_lossy(&master), &vod.source);
        let variant = pick_variant(&variants, &self.scan.quality).ok_or("El VOD no trae video.")?;
        let segments = self.segments(&variant.url).await;
        let (first, last) = (segments.first().ok_or("El VOD no trae la hora de cada pedazo de video.")?, segments.last().ok_or("El VOD no trae video.")?);
        let (start, end) = (first.at.unwrap_or(0.0), last.at.unwrap_or(0.0) + last.duration);
        // El chat y la voz se miden a la vez: son servidores distintos de Kick
        let listen = async {
            match variants.last().filter(|_| self.scan.voice) {
                Some(low) if low.url == variant.url => self.listen(segments.clone()).await,
                Some(low) => self.listen(self.segments(&low.url).await).await,
                None => BTreeMap::new(),
            }
        }
        .boxed();
        let (samples, seconds, people) = tokio::join!(self.sample(start, end), listen, self.people_clips(start, end));
        let voice = voice_series(&seconds, start, end);
        if !voice.is_empty() {
            (self.emit)(ClipEvent::VodVoice(voice));
        }
        if self.cancelled() {
            return Err("Cancelado.".to_string());
        }
        let expected = ((end - start - WINDOW) / MIN_STEP.max((end - start) / MAX_SAMPLES)).max(1.0);
        let chat_ok = samples.len() as f64 >= expected * 0.5;
        if !chat_ok && seconds.is_empty() {
            return Err("Kick no devolvió el chat del VOD.".to_string());
        }
        self.status("Buscando los mejores momentos…", None);
        let chat_peaks = if chat_ok { find_peaks(&samples, &self.scan.sensitivity) } else { Vec::new() };
        let voice_peaks = clip_audio::find_voice_peaks(&seconds, &self.scan.sensitivity);
        let picked = combine_with(&chat_peaks, &voice_peaks, &people, &self.scan.mode, self.scan.taste);
        if picked.is_empty() {
            return Ok("No se encontraron momentos fuertes en este VOD.".to_string());
        }
        self.status(format!("Leyendo el chat de {} momento(s)…", picked.len()), Some(0.0));
        let tasks: Vec<BoxFuture<'_, Moment>> = picked.iter().map(|p| self.refine(*p, start, end).boxed()).collect();
        let moments: Vec<Moment> = stream::iter(tasks).buffered(WORKERS).collect().await;
        for moment in &moments {
            (self.emit)(ClipEvent::VodMoment { at: moment.t - start, label: moment.label.clone() });
        }
        if self.cancelled() {
            return Err("Cancelado.".to_string());
        }
        let temp = std::env::temp_dir().join(format!("streamer_hub_vod_{}", std::process::id()));
        tokio::fs::create_dir_all(&self.scan.folder).await.map_err(|e| e.to_string())?;
        let total = moments.len();
        self.status(format!("Cortando clips… 0 de {total}"), Some(0.0));
        let (mut cut, mut done) = (0, 0);
        let tasks: Vec<CutTask<'_>> = moments
            .iter()
            .map(|m| {
                let temp = temp.clone();
                let segments = &segments;
                async move { (m, self.cut(m, segments, &temp).await) }.boxed()
            })
            .collect();
        let mut results = stream::iter(tasks).buffer_unordered(CUT_WORKERS);
        while let Some((moment, result)) = results.next().await {
            done += 1;
            self.status(format!("Cortando clips… {done} de {total}"), Some(done as f64 / total as f64));
            if let Some((path, duration)) = result {
                cut += 1;
                (self.emit)(ClipEvent::VodClip { moment: Box::new(moment.clone()), path, duration, name: vod.name.clone(), vod: json!({ "uuid": vod.uuid, "at": ((moment.t - start) * 10.0).round() / 10.0, "title": vod.title }) });
            }
        }
        let _ = tokio::fs::remove_dir_all(&temp).await;
        if self.cancelled() {
            return Err("Cancelado.".to_string());
        }
        let both = picked.iter().filter(|p| p.chat.is_some() && p.voice.is_some()).count();
        let alone = picked.iter().filter(|p| p.voice.is_some() && p.chat.is_none()).count();
        let detail = if self.scan.voice && !seconds.is_empty() { format!(" ({both} con chat y voz, {alone} solo por la voz)") } else { String::new() };
        Ok(format!("Listo: {cut} clip(s) de {total} momento(s){detail}."))
    }
}

/// Analiza un VOD y corta sus mejores momentos.
pub async fn run(scan: VodScan, cancel: Arc<AtomicBool>, emit: Emit) {
    let result = match client() {
        Ok(http) => Job { scan, http, cancel, emit: emit.clone(), progress: Mutex::new(BTreeMap::new()) }.work().await,
        Err(e) => Err(e),
    };
    emit(ClipEvent::VodDone(result));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_voz_del_grafico_guarda_lo_mas_fuerte_de_cada_tramo() {
        let mut seconds: BTreeMap<i64, f64> = (0..120).map(|t| (1000 + t, -30.0)).collect();
        for t in 1040..1050 {
            seconds.insert(t, -6.0);
        }
        let series = voice_series(&seconds, 1000.0, 1120.0);
        assert_eq!(series.len(), 5);
        assert!(series[1].unwrap() > 15.0, "{series:?}");
        assert!(series[3].unwrap() < 1.0, "{series:?}");
        assert!(voice_series(&BTreeMap::new(), 0.0, 60.0).is_empty());
    }

    #[test]
    fn entiende_links_y_canales() {
        let uuid = "12345678-1234-1234-1234-123456789012";
        assert_eq!(parse_vod_link(&format!("https://kick.com/Ana/videos/{uuid}")), ("ana".to_string(), uuid.to_string()));
        assert_eq!(parse_vod_link(&format!("kick.com/video/{uuid}")), (String::new(), uuid.to_string()));
        assert_eq!(parse_vod_link("https://kick.com/spreen"), ("spreen".to_string(), String::new()));
    }

    #[test]
    fn escribe_la_hora_del_historial() {
        assert_eq!(iso(1_791_403_972.123), "2026-10-07T20:12:52.123Z");
    }

    #[test]
    fn lee_un_vod_de_la_api() {
        let item = json!({ "source": "https://x.test/m.m3u8", "views": 7, "video": { "uuid": "u1" }, "livestream": { "session_title": "Hola", "start_time": "2026-10-07 20:12:52", "duration": 60000, "channel_id": 5, "channel": { "slug": "ana", "user": { "username": "Ana" } } } });
        let vod = parse_vod(&item, None);
        assert_eq!((vod.uuid.as_str(), vod.title.as_str(), vod.duration, vod.channel_id, vod.name.as_str()), ("u1", "Hola", 60.0, 5, "Ana"));
        assert_eq!(vod.start, 1_791_403_972.0);
    }

    #[test]
    fn lee_los_clips_de_la_gente() {
        let raw = json!({ "clips": [
            { "livestream_id": "77", "created_at": "2026-11-27T01:00:40Z", "duration": 30 },
            { "livestream_id": "12", "created_at": "2026-11-27T00:59:00Z", "duration": 30 },
            { "livestream_id": "77", "created_at": "2026-11-27T00:58:00Z", "duration": 999 },
        ], "nextCursor": { "view": 0, "id": "clip_x" } });
        let (mine, next, oldest) = parse_clips_page(&raw, 77);
        assert_eq!(mine.len(), 2);
        assert_eq!(mine[1].duration, 180.0);
        assert_eq!(next.as_deref(), Some(r#"{"view":0,"id":"clip_x"}"#));
        assert_eq!(oldest, mine.last().map(|c| c.created));
        assert_eq!(parse_clips_page(&json!({ "clips": [], "nextCursor": null }), 77).1, None);
        let item = json!({ "id": 140162304, "video": { "uuid": "u" }, "start_time": "2026-11-25 09:22:04" });
        assert_eq!(parse_vod(&item, None).live_id, 140_162_304);
    }

    #[test]
    fn pide_los_clips_segun_la_edad_del_vod() {
        assert_eq!(clip_queries(3600.0), vec![("view", "day", 10), ("date", "all", CLIP_PAGES)]);
        assert_eq!(clip_queries(3.0 * 86_400.0), vec![("view", "week", 10)]);
        assert_eq!(clip_queries(90.0 * 86_400.0), vec![("view", "all", 10)]);
    }

    #[test]
    fn los_clips_de_la_gente_suman_y_marcan_momentos() {
        let clip = |created: f64| PeopleClip { created, duration: 30.0 };
        // Un pico de chat con un clip de la gente encima sube de puntaje
        let alone = combine(&[chat(1000.0, 4.0)], &[], "fuertes");
        let helped = combine_with(&[chat(1000.0, 4.0)], &[], &[clip(alone[0].t + 40.0)], "fuertes", (1.0, 1.0));
        assert_eq!(helped[0].people, 1);
        assert!(helped[0].score > alone[0].score);
        // Dos clips de la gente del mismo momento, sin pico: igual es un momento
        let found = combine_with(&[], &[], &[clip(5000.0), clip(5020.0), clip(9000.0)], "fuertes", (1.0, 1.0));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].people, 2);
        assert!((found[0].t - (5010.0 - CLIP_LAG - 15.0)).abs() < 1e-9);
    }

    #[test]
    fn mide_el_ritmo_del_chat() {
        let few = vec![(0.0, "ana".to_string(), "hola".to_string()), (1.0, "ANA".to_string(), "hola".to_string())];
        assert_eq!(measure(&few, 0.0, None), (0.4, 1));
        let many: Vec<_> = (0..PAGE).map(|i| (0.0, format!("u{i}"), "hola".to_string())).collect();
        assert_eq!(measure(&many, 10.0, Some(11.0)).0, 25.0);
    }

    fn samples(spikes: &[usize]) -> Vec<(f64, f64, usize)> {
        (0..300).map(|i| (i as f64 * 10.0, if spikes.contains(&i) { 12.0 } else { 2.0 }, 8)).collect()
    }

    #[test]
    fn encuentra_los_picos_de_chat() {
        let peaks = find_peaks(&samples(&[50, 51, 200]), "normal");
        assert_eq!(peaks.len(), 2);
        assert_eq!((peaks[0].first, peaks[1].t), (500.0, 2000.0));
        assert_eq!(peaks[0].ratio, 6.0);
    }

    #[test]
    fn un_chat_parejo_no_tiene_picos() {
        assert!(find_peaks(&samples(&[]), "normal").is_empty());
        assert!(find_peaks(&samples(&[1])[..4], "normal").is_empty());
    }

    fn chat(t: f64, ratio: f64) -> ChatPeak {
        ChatPeak { t, ratio, base: 2.0, first: t }
    }

    fn voice(t: f64, excess: f64) -> VoicePeak {
        VoicePeak { t, excess, first: t - 1.0 }
    }

    #[test]
    fn chat_y_voz_juntos_valen_mas() {
        let found = combine(&[chat(100.0, 4.0)], &[voice(90.0, 14.0)], "fuertes");
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].t, found[0].score), (90.0, 8.0));
    }

    #[test]
    fn elige_segun_el_modo() {
        let peaks = [chat(100.0, 3.0), chat(500.0, 5.0), chat(900.0, 7.0)];
        assert_eq!(combine(&peaks, &[], "fuertes").len(), 2);
        assert_eq!(combine(&peaks, &[], "muy_fuertes").len(), 1);
        assert_eq!(combine(&peaks, &[], "10").len(), 3);
        assert_eq!(combine(&peaks, &[], "1")[0].score, 7.0);
    }

    #[test]
    fn dos_momentos_pegados_son_uno() {
        assert_eq!(combine(&[chat(100.0, 5.0), chat(110.0, 6.0)], &[], "10").len(), 1);
    }

    #[test]
    fn encuentra_cuando_arranco_la_reaccion() {
        let messages: Vec<_> = (0..10).flat_map(|i| (0..10).map(move |n| (100.0 + f64::from(i), format!("u{n}"), "jajaja".to_string()))).collect();
        let rise = reaction_start(&messages, 105.0, 1.0).unwrap();
        assert!((98.0..=101.0).contains(&rise));
        assert!(reaction_start(&[], 1.0, 1.0).is_none());
    }

    #[test]
    fn lee_el_historial_del_chat() {
        let raw = json!({ "data": { "cursor": "1791403972000000", "messages": [
            { "created_at": "2026-10-07T20:12:52Z", "content": "hola [emote:1:KEKW]", "sender": { "username": "ana" } },
            { "type": "system", "created_at": "2026-10-07T20:12:52Z", "content": "x" },
            { "type": "reply", "created_at": "2026-10-07T20:12:53Z", "content": "jaja", "sender": { "username": "beto" } }
        ] } });
        let (messages, cursor) = parse_chat_page(&raw);
        assert_eq!(messages, [(1_791_403_972.0, "ana".to_string(), "hola KEKW".to_string()), (1_791_403_973.0, "beto".to_string(), "jaja".to_string())]);
        assert_eq!(cursor, Some(1_791_403_972.0));
    }
}

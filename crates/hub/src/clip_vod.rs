//! VODs de Kick: busca los mejores momentos de un stream que ya terminó y los corta (`app/clip_vod.py`).
//!
//! Se mide el chat por muestras a lo largo de todo el VOD y, a la vez, se escucha el audio de la versión
//! más liviana. Después se bajan solo los pedazos de video de cada momento. Son endpoints que usa la
//! página de Kick, no una API oficial: pueden cambiar.

use crate::sync::LockExt;
use crate::clip_audio::{self, VoicePeak};
use crate::clip_sources::{clean_slug, cut_segments, finish_clip, parse_master, parse_media, parse_time, pick_variant, work_folder, Segment};
use crate::clipper::{clip_id, is_noise, message_weight, thresholds, ClipEvent, Crowd, Moment, REACTION, SIGNIFICANCE};
use crate::summary::now_secs;
use crate::whisper::Whisper;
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
const MIN_STEP: f64 = WINDOW;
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
pub const MODES: [(&str, &str); 8] = [("auto", "Los mejores, según el largo"), ("recopilacion_10", "Una recopilación de unos 10 minutos"), ("recopilacion_20", "Una recopilación de unos 20 minutos"), ("fuertes", "Todos los momentos fuertes"), ("muy_fuertes", "Solo los muy fuertes"), ("10", "Los 10 mejores"), ("20", "Los 20 mejores"), ("30", "Los 30 mejores")];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Vod {
    pub uuid: String,
    pub title: String,
    pub start: f64,
    pub duration: f64,
    pub source: String,
    /// El idioma que el canal le puso al directo, como lo escribe Kick («Spanish»).
    pub language: String,
    pub thumb: String,
    pub live: bool,
    pub views: i64,
    pub channel_id: i64,
    pub slug: String,
    pub name: String,
    /// El id del vivo: los clips que hizo la gente lo traen.
    pub live_id: i64,
    /// La dirección de un video de YouTube o Twitch (vacía: es un VOD de Kick).
    pub page: String,
}

impl Vod {
    /// De qué canal salen sus clips: `kick:ana`, `youtube:ana` o `twitch:ana`.
    pub fn source_id(&self) -> String {
        let site = if self.page.is_empty() { "kick" } else { crate::clip_web::site_of(&self.page).key() };
        format!("{site}:{}", self.slug)
    }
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
    /// El modelo y el idioma para escuchar lo que se dice (`None`: no usarlo).
    pub talk: Option<(String, String)>,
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
        language: text(&live["language"]),
        thumb: thumb["src"].as_str().or(thumb.as_str()).unwrap_or("").to_string(),
        live: live["is_live"].as_bool().unwrap_or(false),
        views: video["views"].as_i64().or(item["views"].as_i64()).unwrap_or(0),
        channel_id: live["channel_id"].as_i64().or(owner["id"].as_i64()).unwrap_or(0),
        name: owner["user"]["username"].as_str().map_or_else(|| slug.clone(), str::to_string),
        live_id: live["id"].as_i64().or_else(|| live["id"].as_str().and_then(|i| i.parse().ok())).unwrap_or(0),
        slug,
        page: String::new(),
    }
}

/// Una muestra del chat -> (mensajes con peso por segundo, personas distintas).
pub fn measure(messages: &[(f64, String, String)], t: f64, cursor: Option<f64>) -> (f64, usize) {
    let span = match cursor {
        // Vinieron todos: el chat iba más rápido que la ventana
        Some(cursor) if messages.len() >= PAGE => WINDOW.min((cursor - t).max(0.5)),
        _ => WINDOW,
    };
    let mut crowd = Crowd::default();
    let (mut weight, mut people, mut real) = (0.0, HashSet::new(), Vec::new());
    for (_, user, text) in messages {
        let (counted, reacting) = crowd.count(user, text);
        weight += counted;
        if reacting {
            people.insert(user.to_lowercase());
            real.push((user.as_str(), text.as_str()));
        }
    }
    // Risas, hype o muchos escribiendo lo mismo: la muestra pesa más
    let boost = crate::chat_mood::read(real).boost;
    (weight * boost / span, people.len())
}

/// Con todo el chat de un video (segundos del video, en orden), las muestras que usa `find_peaks`.
pub fn samples_of(messages: &[(f64, String, String)], start: f64, end: f64) -> Vec<(f64, f64, usize)> {
    let step = WINDOW.max((end - start) / (2.0 * MAX_SAMPLES));
    let (mut out, mut low) = (Vec::new(), 0);
    for i in 0.. {
        let t = start + f64::from(i) * step;
        if t >= end {
            break;
        }
        while messages.get(low).is_some_and(|m| m.0 < t) {
            low += 1;
        }
        let high = low + messages[low..].partition_point(|m| m.0 < t + step);
        let (rate, people) = measure(&messages[low..high], t, None);
        out.push((t, rate * WINDOW / step, people));
    }
    out
}

fn floor_of(sensitivity: &str) -> f64 {
    match sensitivity {
        "baja" => 2.2,
        "alta" => 1.4,
        _ => 1.8,
    }
}

/// «Según el largo»: unos cuatro clips por hora, nunca menos de 5 ni más de 20. Lo demás queda como está.
pub fn resolve_mode(mode: &str, seconds: f64) -> String {
    if let Some(minutes) = crate::clip_long::minutes_of(mode) {
        return ((minutes as f64 * 60.0 / crate::clip_long::MOMENT_SECONDS).round() as usize).to_string();
    }
    if mode == "auto" { ((seconds / 900.0).round() as usize).clamp(5, 20).to_string() } else { mode.to_string() }
}

/// Qué tan chico es el chat de este stream (de 0,4 a 1): la vara se mide con la gente que junta en sus mejores momentos.
fn crowd_scale(samples: &[(f64, f64, usize)], sensitivity: &str) -> (usize, f64) {
    let most = thresholds(sensitivity).2;
    let mut people: Vec<usize> = samples.iter().map(|s| s.2).collect();
    people.sort_unstable();
    let busy = people.get(people.len() * 98 / 100).copied().unwrap_or(0);
    let wanted = busy.clamp(2.min(most), most);
    (wanted, wanted as f64 / most as f64)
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
    let mut out = vec![None; ((end - start) / 30.0).clamp(0.0, 12_000.0) as usize + 1];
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
    peaks_with(samples, sensitivity, crowd_scale(samples, sensitivity))
}

fn peaks_with(samples: &[(f64, f64, usize)], sensitivity: &str, (min_people, scale): (usize, f64)) -> Vec<ChatPeak> {
    if samples.len() < 5 {
        return Vec::new();
    }
    let times: Vec<f64> = samples.iter().map(|s| s.0).collect();
    let rates: Vec<f64> = samples.iter().map(|s| s.1).collect();
    let floor = floor_of(sensitivity);
    let (min_rate, lowest) = (thresholds(sensitivity).1 / 6.0 * scale, MIN_RATE * scale);
    let step = (times[times.len() - 1] - times[0]) / (times.len() - 1) as f64;
    let mut groups: Vec<(f64, ChatPeak)> = Vec::new();
    for (t, rate, people) in samples.iter().copied() {
        let low = times.partition_point(|x| *x < t - LOCAL);
        let high = times.partition_point(|x| *x <= t + LOCAL);
        let base = median(&rates[low..high]).max(lowest);
        let ratio = rate / base;
        if ratio < floor || rate < base + SIGNIFICANCE * (base / WINDOW).sqrt() || rate < min_rate || people < min_people {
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

fn minimum_of(mode: &str) -> f64 {
    match mode {
        "fuertes" => STRONG,
        "muy_fuertes" => VERY_STRONG,
        _ => f64::MIN,
    }
}

/// Un clip ya cortado, antes de decidir si queda.
pub(crate) struct Cut {
    pub moment: Moment,
    pub path: PathBuf,
    pub duration: f64,
    pub words: Option<Vec<crate::whisper::Word>>,
}

/// Cuántos cortar para después quedarse con los mejores por lo que se dice.
pub(crate) fn pool(mode: &str) -> String {
    mode.parse::<usize>().map_or_else(|_| mode.to_string(), |n| (n + n.div_ceil(2)).to_string())
}

/// Escucha cada clip y se queda con los mejores según `mode`. Los que no entran se borran del disco: se acaban de cortar.
pub(crate) async fn keep_the_best(mut cuts: Vec<Cut>, mode: &str, whisper: &Whisper, talk: &(String, String), cancel: &AtomicBool, status: &(dyn Fn(String, Option<f64>) + Sync)) -> Vec<Cut> {
    let total = cuts.len();
    let mut scored = Vec::with_capacity(total);
    for (done, mut cut) in cuts.drain(..).enumerate() {
        status(format!("Escuchando lo que se dice… {done} de {total}"), Some(done as f64 / total as f64));
        if cancel.load(Ordering::Relaxed) {
            scored.push((0.0, cut));
            continue;
        }
        cut.words = crate::clip_sources::transcribe(whisper, &cut.path, &talk.0, &talk.1, true).await.ok();
        let shout = !cut.moment.reasons.iter().any(|r| r == "chat" || r == "people");
        let boost = cut.words.as_ref().map_or(1.0, |words| crate::clip_talk::study(words, cut.duration, cut.moment.before, shout).boost);
        scored.push((cut.moment.score * boost, cut));
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let count = mode.parse::<usize>().unwrap_or(usize::MAX);
    let (mut kept, mut gone) = (Vec::new(), Vec::new());
    // Cancelado a la mitad no hay con qué elegir
    let stopped = cancel.load(Ordering::Relaxed);
    for (score, cut) in scored {
        if !stopped && kept.len() < count && score >= minimum_of(mode) { kept.push(cut) } else { gone.push(cut) }
    }
    for cut in gone {
        let _ = tokio::fs::remove_file(&cut.path).await;
        let _ = tokio::fs::remove_file(cut.path.with_extension("jpg")).await;
    }
    kept.sort_by(|a, b| a.moment.t.total_cmp(&b.moment.t));
    kept
}

/// Elige según `mode`: los fuertes, los muy fuertes o los N mejores, sin dos que muestren lo mismo.
fn choose(mut candidates: Vec<Picked>, mode: &str) -> Vec<Picked> {
    let count = mode.parse::<usize>().ok();
    let minimum = minimum_of(mode);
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
    for (t, user, text) in messages {
        *buckets.entry(*t as i64).or_insert(0.0) += if is_noise(user, text) { 0.0 } else { message_weight(text) };
    }
    let (low, high) = (*buckets.keys().min()?, *buckets.keys().max()?);
    let window = |s: i64| ((s - 5)..=s).filter_map(|k| buckets.get(&k)).sum::<f64>();
    // Un mensaje con la hora rota no tiene que hacer recorrer años
    let top = (low.max(peak as i64 - 16)..=high.min(peak as i64 + 16)).filter(|s| (*s as f64 - peak).abs() <= 15.0).max_by(|a, b| window(*a).total_cmp(&window(*b)))?;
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
    if slug.is_empty() {
        // Kick ya no deja pedir un video suelto solo por su id: hace falta saber de qué canal es
        let found = get_json(&http, &format!("https://kick.com/api/v1/video/{uuid}")).await;
        return found.map(|v| vec![parse_vod(&v, None)]).map_err(|_| "Ese link no dice de qué canal es. Copialo desde la página del canal (kick.com/canal/videos/…).".to_string());
    }
    let info = get_json(&http, &format!("https://kick.com/api/v2/channels/{slug}")).await.map_err(fail)?;
    let channel = json!({ "id": info["id"], "slug": slug, "user": { "username": info["user"]["username"].as_str().unwrap_or(&slug) } });
    let items = get_json(&http, &format!("https://kick.com/api/v2/channels/{slug}/videos")).await.map_err(fail)?;
    Ok(items.as_array().into_iter().flatten().map(|item| parse_vod(item, Some(&channel))).filter(|v| !v.uuid.is_empty() && !v.live && v.duration > 0.0).collect::<Vec<_>>()).and_then(|list| only(list, &uuid))
}

/// De los VODs del canal, el del link (o todos, si se escribió solo el canal).
fn only(list: Vec<Vod>, uuid: &str) -> Result<Vec<Vod>, String> {
    if uuid.is_empty() {
        return Ok(list);
    }
    let one: Vec<Vod> = list.into_iter().filter(|v| v.uuid.eq_ignore_ascii_case(uuid)).collect();
    if one.is_empty() { Err("Ese VOD no está entre los últimos del canal: puede que Kick ya lo haya borrado.".to_string()) } else { Ok(one) }
}

/// La dirección del video, sacada de la página pública del VOD: Kick dejó de mandarla en su lista.
fn page_source(html: &str) -> Option<String> {
    static VIDEO: OnceLock<Regex> = OnceLock::new();
    let re = VIDEO.get_or_init(|| Regex::new(r#"property="og:video" content="(https://[a-z0-9.\-]+\.kick\.com/[^"]+\.m3u8[^"]*)""#).expect("expresión fija"));
    Some(re.captures(html)?[1].replace("&amp;", "&"))
}

/// Cuántos segundos quedan después del momento.
fn after_of(scan: &VodScan) -> f64 {
    scan.after.max(2.0).min(scan.duration.max(10.0) - 5.0)
}

/// Arma el momento: cuándo arrancó y el chat que lo acompaña. `messages`: el chat de alrededor (o todo,
/// en orden), con la hora en la que llegó cada mensaje.
pub(crate) fn moment_of(scan: &VodScan, picked: Picked, messages: &[(f64, String, String)], start: f64, end: f64, source: String) -> Moment {
    let after = after_of(scan);
    let before = scan.duration.max(10.0) - after;
    let mut at = picked.t;
    let (from, until) = (at + VOD_DELAY - 40.0, at + VOD_DELAY + REACTION + after + 5.0);
    let low = messages.partition_point(|m| m.0 < from);
    let messages = &messages[low..low + messages[low..].partition_point(|m| m.0 < until)];
    let (mut reasons, mut label) = (vec!["vod".to_string()], Vec::new());
    if let Some(chat) = picked.chat {
        if picked.voice.is_none() {
            // Sin grito, la hora sale de cuándo arrancó el chat
            if let Some(rise) = reaction_start(messages, chat.t, chat.base) {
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
    // En los primeros segundos la cuenta puede caer antes del comienzo
    let at = at.clamp(start, end.max(start));
    // Qué hizo el chat justo ahí: le pone nombre
    let from = at + VOD_DELAY - 2.0;
    let around = messages.iter().filter(|(t, _, _)| from <= *t && *t <= from + REACTION + 14.0);
    if let Some(name) = crate::chat_mood::read(around.map(|(_, u, x)| (u.as_str(), x.as_str()))).label {
        label.insert(0, name);
    }
    let (before, after) = (before.min(at - start), after.min((end - at).max(2.0)));
    let chat: Vec<(f64, String, String)> = messages.iter().map(|(t, u, x)| (((t - VOD_DELAY) * 10.0).round() / 10.0, u.clone(), x.clone())).filter(|m| at - before <= m.0 && m.0 <= at + after + REACTION).collect();
    let keep = chat.len().saturating_sub(60);
    Moment { id: clip_id(at), source, t: at, reasons, score: (picked.score * 100.0).round() / 100.0, label: label.join(" · "), before, after, found: now_secs(), chat: chat[keep..].to_vec() }
}

type Emit = Arc<dyn Fn(ClipEvent) + Send + Sync>;

struct Job {
    scan: VodScan,
    whisper: Whisper,
    http: reqwest::Client,
    cancel: Arc<AtomicBool>,
    emit: Emit,
    progress: Mutex<BTreeMap<&'static str, f64>>,
    source: tokio::sync::OnceCell<String>,
}

impl Job {
    /// La lista maestra del video y su dirección.
    async fn master(&self) -> Result<(String, &str), String> {
        let vod = &self.scan.vod;
        let find = || async {
            if !vod.source.is_empty() {
                return Ok(vod.source.clone());
            }
            let page = get_bytes(&self.http, &format!("https://kick.com/{}/videos/{}", vod.slug, vod.uuid)).await.map_err(|code| if code == Some(404) { "Kick ya borró este VOD." } else { "No se pudo abrir la página del VOD." })?;
            page_source(&String::from_utf8_lossy(&page)).ok_or_else(|| "Kick no deja ver este VOD: puede ser solo para suscriptores.".to_string())
        };
        let url = self.source.get_or_try_init(find).await?;
        let text = get_bytes(&self.http, url).await.map_err(|_| "No se pudo abrir el VOD.")?;
        Ok((String::from_utf8_lossy(&text).into_owned(), url))
    }

    /// Lo que se dijo, según los subtítulos que publica Kick. `None` si no están en ese idioma o no coinciden con el video.
    async fn captions(&self, language: &str, start: f64, end: f64) -> Option<Vec<crate::whisper::Word>> {
        use crate::clip_captions::{cues, track, words, Cue};
        let (master, url) = self.master().await.ok()?;
        let segments = self.segments(&crate::clip_sources::join_url(url, &track(&master, language)?)).await;
        let total = segments.len();
        let tasks: Vec<BoxFuture<'_, Option<Vec<Cue>>>> = segments.into_iter().map(|segment| async move {
            for attempt in 0..3u64 {
                if self.cancelled() {
                    return None;
                }
                if let Ok(data) = get_bytes(&self.http, &segment.uri).await {
                    let found = cues(&String::from_utf8_lossy(&data));
                    // Si el directo se cortó y volvió, el reloj de los textos puede no ser el del video
                    let expected = segment.at? - start;
                    return found.iter().all(|(at, _)| (at - expected).abs() < 90.0).then_some(found);
                }
                tokio::time::sleep(Duration::from_secs(1 + attempt)).await;
            }
            None
        }.boxed()).collect();
        let found: Vec<Option<Vec<Cue>>> = stream::iter(tasks).buffered(WORKERS).collect().await;
        let read = found.iter().flatten().count();
        let words = words(&found.into_iter().flatten().flatten().collect::<Vec<_>>());
        // Con huecos, o casi sin palabras, conviene transcribir
        (read * 100 >= total * 97 && words.len() as f64 > (end - start) / 60.0 * 5.0).then_some(words)
    }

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
        // En un chat rápido cada página es un par de segundos: 80 no llegaban hasta el pico
        for _ in 0..240 {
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

    /// Arma el momento con el chat de alrededor, que hay que ir a buscar.
    async fn refine(&self, picked: Picked, start: f64, end: f64) -> Moment {
        let after = after_of(&self.scan);
        let messages = self.chat_between(picked.t + VOD_DELAY - 40.0, picked.t + VOD_DELAY + REACTION + after + 5.0).await;
        moment_of(&self.scan, picked, &messages, start, end, self.scan.vod.source_id())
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
        let (master, url) = self.master().await?;
        let variants = parse_master(&master, url);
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
        let mode = resolve_mode(&self.scan.mode, end - start);
        // Con el reconocimiento instalado se cortan algunos de más y decide lo que se dice
        let talk = self.scan.talk.as_ref().filter(|(model, _)| crate::whisper::ready(model));
        let picked = combine_with(&chat_peaks, &voice_peaks, &people, &if talk.is_some() { pool(&mode) } else { mode.clone() }, self.scan.taste);
        if picked.is_empty() {
            return Ok("No se encontraron momentos fuertes en este VOD.".to_string());
        }
        self.status(format!("Leyendo el chat de {} momento(s)…", picked.len()), Some(0.0));
        let tasks: Vec<BoxFuture<'_, Moment>> = picked.iter().map(|p| self.refine(*p, start, end).boxed()).collect();
        let moments: Vec<Moment> = stream::iter(tasks).buffered(WORKERS).collect().await;
        let found = |moment: &Moment| (self.emit)(ClipEvent::VodMoment { at: moment.t - start, label: moment.label.clone() });
        if talk.is_none() {
            moments.iter().for_each(found);
        }
        if self.cancelled() {
            return Err("Cancelado.".to_string());
        }
        // Dentro de la carpeta de trabajo, que se limpia sola si la app se cierra a la mitad; una por análisis
        static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let temp = work_folder().join(format!("vod_{}_{}", std::process::id(), RUNS.fetch_add(1, Ordering::Relaxed)));
        tokio::fs::create_dir_all(&self.scan.folder).await.map_err(|e| e.to_string())?;
        let total = moments.len();
        self.status(format!("Cortando clips… 0 de {total}"), Some(0.0));
        let (mut cuts, mut cut, mut done) = (Vec::new(), 0, 0);
        let ready = |c: Cut| (self.emit)(ClipEvent::VodClip { vod: json!({ "uuid": vod.uuid, "at": ((c.moment.t - start) * 10.0).round() / 10.0, "title": vod.title }), moment: Box::new(c.moment), path: c.path, duration: c.duration, name: vod.name.clone(), words: c.words });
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
                let clip = Cut { moment: moment.clone(), path, duration, words: None };
                if talk.is_some() { cuts.push(clip) } else { ready(clip) }
            }
        }
        let _ = tokio::fs::remove_dir_all(&temp).await;
        let mut total = total;
        if let Some(talk) = talk {
            let best = keep_the_best(cuts, &mode, &self.whisper, talk, &self.cancel, &|text, fraction| self.status(text, fraction)).await;
            (cut, total) = (best.len(), best.len());
            best.iter().for_each(|c| found(&c.moment));
            best.into_iter().for_each(ready);
        }
        if self.cancelled() {
            return Err("Cancelado.".to_string());
        }
        let both = picked.iter().filter(|p| p.chat.is_some() && p.voice.is_some()).count();
        let alone = picked.iter().filter(|p| p.voice.is_some() && p.chat.is_none()).count();
        let detail = match talk {
            Some(_) => format!(" (elegidos entre {done} por el chat, la voz y lo que se dijo)"),
            None if self.scan.voice && !seconds.is_empty() => format!(" ({both} con chat y voz, {alone} solo por la voz)"),
            None => String::new(),
        };
        Ok(format!("Listo: {cut} clip(s) de {total} momento(s){detail}."))
    }
}

/// Cuánto audio se transcribe por vez.
const HEAR_CHUNK: f64 = 600.0;

impl Job {
    /// Baja esos pedazos a un archivo. Devuelve la hora real en la que arranca.
    async fn download(&self, segments: &[Segment], dest: &std::path::Path) -> Result<f64, String> {
        let tasks: Vec<BoxFuture<'_, Option<Vec<u8>>>> = segments.iter().map(|segment| async move {
            for attempt in 0..4u64 {
                if self.cancelled() {
                    return None;
                }
                if let Ok(data) = get_bytes(&self.http, &segment.uri).await {
                    return Some(data);
                }
                tokio::time::sleep(Duration::from_secs(1 + attempt)).await;
            }
            None
        }.boxed()).collect();
        let mut parts = stream::iter(tasks).buffered(WORKERS);
        let mut file = tokio::fs::File::create(dest).await.map_err(|e| e.to_string())?;
        while let Some(data) = parts.next().await {
            let data = data.ok_or_else(|| if self.cancelled() { "Cancelado." } else { "Kick cortó la descarga del video." })?;
            tokio::io::AsyncWriteExt::write_all(&mut file, &data).await.map_err(|e| e.to_string())?;
        }
        tokio::io::AsyncWriteExt::flush(&mut file).await.map_err(|e| e.to_string())?;
        Ok(segments.first().and_then(|s| s.at).unwrap_or(0.0))
    }

    /// Todo lo que se dijo en el VOD, y el volumen de cada segundo.
    async fn hear_all(&self, segments: &[Segment], start: f64, folder: &std::path::Path) -> Result<(Vec<crate::whisper::Word>, BTreeMap<i64, f64>), String> {
        let end = segments.last().map_or(start, |s| s.at.unwrap_or(start) + s.duration);
        let (mut words, mut points, mut index) = (Vec::new(), Vec::new(), 0);
        while index < segments.len() {
            let from = segments[index].at.unwrap_or(start);
            let next = segments[index..].iter().position(|s| s.at.unwrap_or(start) - from >= HEAR_CHUNK).map_or(segments.len(), |n| index + n);
            self.report("escuchado", (from - start) / (end - start).max(1.0));
            let path = folder.join("tramo.ts");
            let at = self.download(&segments[index..next], &path).await?;
            let sound = path.clone();
            let loud = tokio::task::spawn_blocking(move || clip_audio::loudness_file(&sound));
            let heard = match &self.scan.talk {
                Some((model, language)) => crate::clip_sources::transcribe(&self.whisper, &path, model, language, true).await,
                None => Ok(Vec::new()),
            };
            // Antes de salir por un error hay que soltar el archivo: si no, no se puede borrar
            let loud = loud.await;
            words.extend(heard?.into_iter().map(|w| crate::whisper::Word { s: w.s + at - start, e: w.e + at - start, ..w }));
            points.extend(loud.map_err(|e| e.to_string())?.into_iter().map(|(offset, db)| (at + offset, db)));
            if self.cancelled() {
                return Err("Cancelado.".to_string());
            }
            index = next;
        }
        Ok((words, clip_audio::per_second(&points)))
    }

    async fn open(&self, quality: &str) -> Result<Vec<Segment>, String> {
        let (master, url) = self.master().await?;
        let variants = parse_master(&master, url);
        let variant = if quality.is_empty() { variants.last() } else { pick_variant(&variants, quality) };
        let segments = self.segments(&variant.ok_or("El VOD no trae video.")?.url).await;
        if segments.is_empty() { Err("El VOD no trae la hora de cada pedazo de video.".to_string()) } else { Ok(segments) }
    }
}

fn story_job(vod: &Vod, talk: Option<(String, String)>, whisper: Whisper, cancel: Arc<AtomicBool>, emit: Emit) -> Result<Job, String> {
    let scan = VodScan { vod: vod.clone(), mode: String::new(), sensitivity: "normal".into(), quality: String::new(), duration: 0.0, after: 0.0, voice: true, folder: PathBuf::new(), people: true, taste: (1.0, 1.0), talk };
    Ok(Job { scan, whisper, http: client()?, cancel, emit, progress: Mutex::new(BTreeMap::new()), source: tokio::sync::OnceCell::new() })
}

/// Escucha un VOD entero y anota dónde explotó el chat, dónde hubo gritos y qué clipeó la gente.
pub(crate) async fn hear(vod: &Vod, talk: Option<(String, String)>, whisper: Whisper, cancel: Arc<AtomicBool>, emit: Emit, folder: &std::path::Path) -> Result<crate::clip_story::Heard, String> {
    use crate::clip_story::{lines, Heard};
    if !vod.page.is_empty() {
        return crate::clip_web::hear(vod, talk, &whisper, &cancel, &emit, folder).await;
    }
    // Para saber qué se dijo alcanzan los subtítulos de Kick: tardan segundos y no minutos
    let language = crate::clip_captions::language(talk.as_ref().map_or("", |t| t.1.as_str()), &vod.language).to_string();
    let job = story_job(vod, talk, whisper, cancel, emit)?;
    job.status("Abriendo el VOD…", None);
    let segments = job.open("").await?;
    let last = &segments[segments.len() - 1];
    let (start, end) = (segments[0].at.unwrap_or(0.0), last.at.unwrap_or(0.0) + last.duration);
    let listen = async {
        match job.captions(&language, start, end).await {
            Some(words) => Ok((words, job.listen(segments.clone()).await)),
            None if job.cancelled() => Err("Cancelado.".to_string()),
            None => job.hear_all(&segments, start, folder).await,
        }
    };
    let (samples, heard, people) = tokio::join!(job.sample(start, end), listen, job.people_clips(start, end));
    let (words, seconds) = heard?;
    if job.cancelled() {
        return Err("Cancelado.".to_string());
    }
    let picked = combine_with(&find_peaks(&samples, "normal"), &clip_audio::find_voice_peaks(&seconds, "normal"), &people, "todos", (1.0, 1.0));
    let marks = picked.iter().map(|p| mark_of(p, start)).collect();
    Ok(Heard { title: vod.title.clone(), channel: vod.name.clone(), seconds: end - start, lines: lines(&words, end - start), words, marks })
}

/// Un momento contado en palabras, para quien lee la transcripción.
pub(crate) fn mark_of(p: &Picked, start: f64) -> crate::clip_story::Mark {
    let mut text = Vec::new();
    if let Some(chat) = p.chat {
        text.push(format!("el chat se acelera {:.0} veces", chat.ratio));
    }
    if p.voice.is_some() {
        text.push("grito o carcajada".to_string());
    }
    if p.people > 0 {
        text.push(format!("{} de la gente", if p.people == 1 { "1 clip".to_string() } else { format!("{} clips", p.people) }));
    }
    crate::clip_story::Mark { t: ((p.t - start) * 10.0).round() / 10.0, strength: p.score, text: text.join(" y ") }
}

/// Baja solo los tramos pedidos (segundos del VOD). Devuelve cada archivo y el segundo en el que arranca.
pub(crate) async fn fetch_spans(vod: &Vod, quality: &str, spans: &[(f64, f64)], cancel: Arc<AtomicBool>, folder: &std::path::Path, progress: &(dyn Fn(usize) + Sync)) -> Result<Vec<(PathBuf, f64)>, String> {
    if !vod.page.is_empty() {
        return crate::clip_web::fetch_spans(vod, quality, spans, &cancel, folder, progress).await;
    }
    let job = story_job(vod, None, Whisper::default(), cancel, Arc::new(|_| ()))?;
    // El comienzo es el de la versión liviana, que fue la que se escuchó
    let start = job.open("").await?[0].at.unwrap_or(0.0);
    let segments = job.open(if quality.is_empty() { "best" } else { quality }).await?;
    let mut out = Vec::new();
    for (i, (from, until)) in spans.iter().enumerate() {
        progress(i);
        // Un pedazo de más de cada lado: el corte fino se hace al exportar
        let need: Vec<Segment> = segments.iter().filter(|s| s.at.is_some_and(|at| at + s.duration > start + from - 2.0 && at < start + until + 2.0)).cloned().collect();
        if need.is_empty() {
            return Err("El VOD ya no tiene una de las partes del guion.".to_string());
        }
        let path = folder.join(format!("parte_{i}.ts"));
        let at = job.download(&need, &path).await?;
        out.push((path, at - start));
    }
    Ok(out)
}

/// Analiza un VOD y corta sus mejores momentos.
pub async fn run(scan: VodScan, whisper: Whisper, cancel: Arc<AtomicBool>, emit: Emit) {
    if !scan.vod.page.is_empty() {
        return crate::clip_web::run(scan, whisper, cancel, emit).await;
    }
    let result = match client() {
        Ok(http) => Job { scan, whisper, http, cancel, emit: emit.clone(), progress: Mutex::new(BTreeMap::new()), source: tokio::sync::OnceCell::new() }.work().await,
        Err(e) => Err(e),
    };
    emit(ClipEvent::VodDone(result));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_mensaje_con_la_hora_rota_no_cuelga() {
        let mut chat: Vec<(f64, String, String)> = (0..12).map(|i| (1000.0 + f64::from(i % 4), format!("u{i}"), "jaja".to_string())).collect();
        let normal = reaction_start(&chat, 1002.0, 0.1);
        chat.push((-3e14, "x".into(), "jaja".into()));
        chat.push((3e14, "x".into(), "jaja".into()));
        assert!(normal.is_some());
        assert_eq!(reaction_start(&chat, 1002.0, 0.1), normal);
    }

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
    fn la_cantidad_sale_del_largo_del_stream() {
        assert_eq!([600.0, 3600.0, 3.0 * 3600.0, 12.0 * 3600.0].map(|s| resolve_mode("auto", s)), ["5", "5", "12", "20"]);
        assert_eq!(resolve_mode("recopilacion_20", 3600.0), "20");
        assert_eq!((resolve_mode("fuertes", 3600.0), pool("5"), pool("fuertes")), ("fuertes".into(), "8".into(), "fuertes".into()));
    }

    #[test]
    fn un_canal_chico_tambien_tiene_picos() {
        // Dos personas hablando de a ratos y, en un momento, las tres que hay a la vez
        let small: Vec<(f64, f64, usize)> = (0..400).map(|i| {
            let t = 1000.0 + f64::from(i) * 10.0;
            if (100..105).contains(&i) || (300..305).contains(&i) { (t, 1.4, 3) } else if i % 5 == 0 { (t, 0.2, 1) } else { (t, 0.0, 0) }
        }).collect();
        let found = find_peaks(&small, "normal");
        assert_eq!(found.iter().map(|p| p.first).collect::<Vec<_>>(), [2000.0, 4000.0]);
        // El mismo ritmo en un canal con mucha gente no es nada
        let big: Vec<(f64, f64, usize)> = small.iter().enumerate().map(|(i, s)| (s.0, s.1.max(1.0), if i % 20 == 0 { 9 } else { s.2.max(3) })).collect();
        assert!(find_peaks(&big, "normal").is_empty());
    }

    /// A mano, con un VOD público: `HUB_VOD=<link> HUB_VOD_OUT=<carpeta> [HUB_VOD_MODE=auto] [HUB_VOD_MODEL=small] cargo test -p hub mide_un_vod -- --ignored --nocapture`.
    /// Sin carpeta solo compara cuántos picos de chat salen con la vara fija y con la que depende del canal.
    #[tokio::test]
    #[ignore = "usa la red y un VOD de verdad"]
    async fn mide_un_vod() {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        for link in var("HUB_VOD").expect("HUB_VOD").split(';') {
            let vod = find_vods(link).await.unwrap().into_iter().next().unwrap();
            println!("{} | {} | {:.0} min", vod.slug, vod.title, vod.duration / 60.0);
            let scan = VodScan {
                vod: vod.clone(),
                mode: var("HUB_VOD_MODE").unwrap_or("auto".into()),
                sensitivity: "normal".into(),
                quality: "480".into(),
                duration: 45.0,
                after: 10.0,
                voice: true,
                people: true,
                taste: (1.0, 1.0),
                talk: var("HUB_VOD_MODEL").map(|m| (m, "es".to_string())),
                folder: PathBuf::from(var("HUB_VOD_OUT").unwrap_or_default()),
            };
            if scan.folder.as_os_str().is_empty() {
                let job = Job { scan, whisper: Whisper::default(), http: client().unwrap(), cancel: Arc::default(), emit: Arc::new(|_| ()), progress: Mutex::new(BTreeMap::new()), source: tokio::sync::OnceCell::new() };
                let samples = job.sample(vod.start, vod.start + vod.duration).await;
                let strong = |peaks: Vec<ChatPeak>| (peaks.len(), peaks.iter().filter(|p| p.ratio >= STRONG).count());
                let crowd = crowd_scale(&samples, "normal");
                println!("  muestras {} | gente {crowd:?} | (picos, fuertes) antes {:?} ahora {:?}", samples.len(), strong(peaks_with(&samples, "normal", (5, 1.0))), strong(peaks_with(&samples, "normal", crowd)));
                continue;
            }
            let start = std::time::Instant::now();
            let print: Emit = Arc::new(move |event| match event {
                ClipEvent::VodClip { moment, path, words, vod, .. } => {
                    let found = crate::clip_talk::study(&words.unwrap_or_default(), moment.before + moment.after, moment.before, !moment.reasons.iter().any(|r| r == "chat"));
                    println!("  {:>6} | {:.1} x{:.2} | {} | {} | «{}» | {:?}", vod["at"], moment.score, found.boost, path.file_name().unwrap().to_string_lossy(), moment.label, found.title, found.range);
                }
                ClipEvent::VodDone(result) => println!("  {:.0} s | {result:?}", start.elapsed().as_secs_f64()),
                _ => {}
            });
            run(scan, Whisper::default(), Arc::default(), print).await;
        }
    }

    #[test]
    fn saca_la_direccion_de_la_pagina() {
        let page = |url: &str| format!(r#"<meta property="og:video" content="{url}"/>"#);
        assert_eq!(page_source(&page("https://stream.kick.com/a/master.m3u8?x=1&amp;y=2")).as_deref(), Some("https://stream.kick.com/a/master.m3u8?x=1&y=2"));
        assert_eq!(page_source(&page("https://otro.test/stream.kick.com/a.m3u8")), None);
        assert_eq!(page_source(&page("https://kick.com.otro.test/a.m3u8")), None);
        assert_eq!(page_source("<html></html>"), None);
    }

    #[test]
    fn del_canal_queda_solo_el_vod_del_link() {
        let list = || ["aa", "bb"].map(|id| parse_vod(&json!({ "video": { "uuid": id } }), None)).to_vec();
        assert_eq!(only(list(), "").unwrap().len(), 2);
        assert_eq!(only(list(), "BB").unwrap()[0].uuid, "bb");
        assert!(only(list(), "cc").unwrap_err().contains("borrado"));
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
        // El segundo mensaje de la misma persona vale la mitad
        let few = vec![(0.0, "ana".to_string(), "que tal".to_string()), (1.0, "ANA".to_string(), "que tal".to_string())];
        assert_eq!(measure(&few, 0.0, None), (0.3, 1));
        // Saludos, bots, votos y el mismo texto pegado por muchos casi no cuentan
        let noise = [("a", "hola"), ("Nightbot", "Seguime"), ("b", "1"), ("c", "RAID de pepe")].map(|(u, x)| (0.0, u.to_string(), x.to_string()));
        assert_eq!(measure(&noise, 0.0, None), (0.05, 0));
        let pasted: Vec<_> = (0..4).map(|i| (0.0, format!("u{i}"), "copien esto o son todos bots".to_string())).collect();
        assert_eq!(measure(&pasted, 0.0, None), (0.2, 1));
        let many: Vec<_> = (0..PAGE).map(|i| (0.0, format!("u{i}"), format!("palabra{i}"))).collect();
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

//! VideoShare: los viewers piden videos de YouTube y TikTok por chat y se reproducen en OBS.
//! Port de `app/videoshare.py`. Los pedidos de canciones son otro `Manager` con el canal «music».
//!
//! El motor no hace red: deja `Job`s que la app corre con `run_job` y le devuelve el resultado.

use crate::events::ChatMessage;
use crate::tts::{has_permission, is_mod};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::Duration;

use crate::BROWSER_UA;
const META_TIMEOUT: Duration = Duration::from_secs(8);
const SEARCH_URL: &str = "https://www.youtube.com/results?sp=EgIQAQ%253D%253D&hl=es&search_query=";
const VERTICAL_ASPECT: f64 = 0.5625;

pub fn default_settings() -> Value {
    json!({
        "enabled": true, "command": "!play", "youtube": true, "tiktok": true, "autoplay": true,
        "max_per_user": 2, "max_queue": 30,
        "limits": {
            "short": { "mode": "full", "seconds": 60 }, "music": { "mode": "full", "seconds": 120 },
            "video": { "mode": "limit", "seconds": 120 }
        },
        "allowed_kinds": { "short": true, "music": true, "video": true },
        "max_length": 15, "allow_live": false, "respect_start": true, "permission": "all", "user_cooldown": 0,
        "skip_command": "!skip", "skip_votes": 3, "requester_can_skip": true, "gap": 2, "volume": 100,
        "fade_out": true, "tag_mode": "always", "vertical_fit": "center", "tag_seconds": 10, "show_title": true,
        "blocked_users": [], "blocked_words": []
    })
}

pub fn default_songs() -> Value {
    json!({
        "enabled": false, "command": "!sr", "search": true, "youtube": true, "tiktok": false, "autoplay": true,
        "max_per_user": 2, "max_queue": 30,
        "limits": {
            "short": { "mode": "full", "seconds": 60 }, "music": { "mode": "full", "seconds": 180 },
            "video": { "mode": "full", "seconds": 180 }
        },
        "allowed_kinds": { "short": true, "music": true, "video": true },
        "only_music": false, "max_length": 8, "allow_live": false, "respect_start": true, "permission": "all",
        "user_cooldown": 60, "skip_command": "!next", "skip_votes": 3, "requester_can_skip": true, "gap": 1,
        "volume": 50, "fade_out": true, "tag_mode": "start", "tag_seconds": 10, "show_title": true,
        "overlap": true, "duck": 35, "blocked_users": [], "blocked_words": []
    })
}

fn yt_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:https?://)?(?:www\.|m\.|music\.)?(?:youtube\.com/(?:watch\?\S*?v=|embed/|v/|shorts/|live/)|youtu\.be/)([A-Za-z0-9_-]{11})").expect("regex de YouTube"))
}

fn tt_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:https?://)?(?:www\.)?tiktok\.com/@[\w.-]+/video/(\d+)").expect("regex de TikTok"))
}

fn tt_short_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(?:https?://)?(?:vm\.tiktok\.com/\w+|vt\.tiktok\.com/\w+|(?:www\.)?tiktok\.com/t/\w+)/?").expect("regex de links cortos"))
}

fn time_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s?)?$").expect("regex de tiempos"))
}

/// Segundo de inicio de un link de YouTube (?t=90, ?t=1m30s, &start=90). 0 si no tiene.
pub fn parse_start(url: &str) -> i64 {
    let (rest, fragment) = url.split_once('#').unwrap_or((url, ""));
    let query = rest.split_once('?').map_or("", |(_, q)| q);
    let param = |name: &str| query.split('&').find_map(|p| p.split_once('=').filter(|(k, v)| *k == name && !v.is_empty()).map(|(_, v)| v.to_string()));
    let raw = param("t").or_else(|| fragment.strip_prefix("t=").map(str::to_string)).or_else(|| param("start")).unwrap_or_default();
    let raw = raw.trim().to_lowercase();
    let Some(found) = time_re().captures(&raw).filter(|_| !raw.is_empty()) else { return 0 };
    let part = |i: usize| found.get(i).and_then(|m| m.as_str().parse::<i64>().ok()).unwrap_or(0);
    part(1) * 3600 + part(2) * 60 + part(3)
}

/// El JSON que empieza justo después de `marker` en una página.
fn embedded_json(html: &str, marker: &str) -> Option<Value> {
    let start = html.find(marker)? + marker.len();
    serde_json::Deserializer::from_str(&html[start..]).into_iter::<Value>().next()?.ok()
}

/// Lo que se sabe de un video antes de ponerlo en la cola.
#[derive(Debug, Clone, PartialEq)]
pub struct Meta {
    pub title: String,
    pub author: String,
    pub duration: Option<i64>,
    pub category: String,
    pub short: bool,
    pub live: bool,
    pub was_live: bool,
    pub embeddable: bool,
    pub playable: bool,
    pub aspect: Option<f64>,
}

/// Datos del video desde el HTML de youtube.com/watch.
pub fn parse_youtube_page(html: &str) -> Option<Meta> {
    let data = embedded_json(html, "ytInitialPlayerResponse = ")?;
    let details = data.get("videoDetails").filter(|d| d.as_object().is_some_and(|o| !o.is_empty()))?;
    let micro = &data["microformat"]["playerMicroformatRenderer"];
    let playability = &data["playabilityStatus"];
    let seconds = |v: &Value| v.as_str().and_then(|s| s.parse::<i64>().ok()).filter(|n| *n > 0);
    Some(Meta {
        title: details["title"].as_str().unwrap_or("").to_string(),
        author: details["author"].as_str().unwrap_or("").to_string(),
        duration: seconds(&details["lengthSeconds"]).or_else(|| seconds(&micro["lengthSeconds"])),
        category: micro["category"].as_str().unwrap_or("").to_string(),
        short: micro["isShortsEligible"].as_bool().unwrap_or(false),
        live: details["isLive"].as_bool().unwrap_or(false) || micro["liveBroadcastDetails"]["isLiveNow"].as_bool().unwrap_or(false),
        was_live: details["isLiveContent"].as_bool().unwrap_or(false),
        embeddable: playability["playableInEmbed"].as_bool().unwrap_or(true),
        playable: playability["status"].as_str().unwrap_or("OK") == "OK",
        aspect: None,
    })
}

/// Datos de un TikTok desde su oEmbed.
fn parse_tiktok(body: &str) -> Option<Meta> {
    let data: Value = serde_json::from_str(body).ok()?;
    let number = |v: &Value| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()));
    Some(Meta {
        title: data["title"].as_str().unwrap_or("").to_string(),
        author: data["author_name"].as_str().unwrap_or("").to_string(),
        duration: None,
        category: String::new(),
        short: false,
        live: false,
        was_live: false,
        embeddable: true,
        playable: true,
        aspect: number(&data["thumbnail_width"]).zip(number(&data["thumbnail_height"])).and_then(|(w, h)| video_aspect(w, h)),
    })
}

/// Ancho / alto del video según la miniatura; None si es un valor raro.
pub fn video_aspect(width: f64, height: f64) -> Option<f64> {
    let aspect = width / height;
    (0.4..=2.4).contains(&aspect).then(|| (aspect * 10_000.0).round() / 10_000.0)
}

/// «3:45» -> 225, «1:02:03» -> 3723. 0 si no es una duración.
pub fn parse_clock(text: &str) -> i64 {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() > 3 || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return 0;
    }
    parts.iter().fold(0, |total, p| total * 60 + p.parse::<i64>().unwrap_or(0))
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchResult {
    pub id: String,
    pub title: String,
    pub duration: i64,
}

/// Resultados de youtube.com/results, en orden. Los directos salen con duración 0.
pub fn parse_youtube_search(html: &str) -> Vec<SearchResult> {
    let Some(data) = embedded_json(html, "ytInitialData = ") else { return Vec::new() };
    let sections = &data["contents"]["twoColumnSearchResultsRenderer"]["primaryContents"]["sectionListRenderer"]["contents"];
    let mut out = Vec::new();
    for section in sections.as_array().into_iter().flatten() {
        for item in section["itemSectionRenderer"]["contents"].as_array().into_iter().flatten() {
            let video = &item["videoRenderer"];
            let id = video["videoId"].as_str().unwrap_or("");
            if id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
                out.push(SearchResult {
                    id: id.to_string(),
                    title: video["title"]["runs"][0]["text"].as_str().unwrap_or("").to_string(),
                    duration: parse_clock(video["lengthText"]["simpleText"].as_str().unwrap_or("")),
                });
            }
        }
    }
    out
}

/// El primer resultado que no sea un directo ni se pase de `max_seconds` (0 = sin tope).
pub fn pick_result(results: &[SearchResult], max_seconds: i64) -> Option<&SearchResult> {
    results.iter().find(|r| r.duration > 0 && (max_seconds == 0 || r.duration <= max_seconds))
}

pub fn format_duration(seconds: Option<i64>) -> String {
    let Some(seconds) = seconds.filter(|s| *s > 0) else { return "?".to_string() };
    let (h, m, s) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "short" => "Corto",
        "music" => "Música",
        _ => "Video",
    }
}

fn percent_encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Video {
    pub vtype: String,
    pub id: String,
    pub user: String,
    pub url: String,
    pub privileged: bool,
    pub start: i64,
    pub title: String,
    pub author: String,
    pub duration: Option<i64>,
    pub category: String,
    pub short: bool,
    pub aspect: Option<f64>,
    pub kind: String,
    pub limit: i64,
    pub play_id: u64,
    /// Su número en la cola: no cambia aunque avance.
    pub queue_id: u64,
}

/// short / music / video según el tipo y los datos que se pudieron obtener.
pub fn classify(video: &Video) -> &'static str {
    if video.vtype == "tiktok" || video.short || video.url.contains("/shorts/") {
        "short"
    } else if video.category.to_lowercase() == "music" || video.author.ends_with(" - Topic") {
        "music"
    } else {
        "video"
    }
}

/// Segundos que se reproduce el video (0 = entero) según el tipo y la configuración.
pub fn play_limit(settings: &Value, video: &Video) -> i64 {
    let rule = &settings["limits"][video.kind.as_str()];
    if rule["mode"].as_str().unwrap_or("full") != "limit" {
        return 0;
    }
    let seconds = rule["seconds"].as_i64().unwrap_or(60).max(5);
    match video.duration {
        Some(duration) if duration - video.start <= seconds => 0,
        _ => seconds,
    }
}

/// Lo que hay que buscar en internet.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    Meta { channel: &'static str, video: Box<Video> },
    Search { channel: &'static str, query: String, user: String, privileged: bool },
    Resolve { channel: &'static str, url: String, user: String, privileged: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub enum JobResult {
    Meta { channel: &'static str, video: Box<Video>, meta: Option<Box<Meta>> },
    Search { channel: &'static str, query: String, results: Vec<SearchResult>, user: String, privileged: bool },
    Resolved { channel: &'static str, url: Option<String>, user: String, privileged: bool },
}

impl JobResult {
    pub fn channel(&self) -> &'static str {
        match self {
            JobResult::Meta { channel, .. } | JobResult::Search { channel, .. } | JobResult::Resolved { channel, .. } => channel,
        }
    }
}

async fn page(client: &reqwest::Client, url: &str) -> Option<String> {
    let response = client
        .get(url)
        .header("Accept-Language", "es-AR,es;q=0.9")
        // Evita la página de consentimiento de YouTube
        .header("Cookie", "SOCS=CAI; CONSENT=YES+1")
        .send()
        .await
        .ok()?;
    response.error_for_status().ok()?.text().await.ok()
}

/// Corre un pedido a internet (en una tarea aparte).
pub async fn run_job(job: Job) -> JobResult {
    let client = reqwest::Client::builder().user_agent(BROWSER_UA).timeout(META_TIMEOUT).build().unwrap_or_default();
    match job {
        Job::Meta { channel, video } => {
            let meta = if video.vtype == "youtube" {
                let html = page(&client, &format!("https://www.youtube.com/watch?v={}&hl=es", video.id)).await;
                html.and_then(|h| parse_youtube_page(&h))
            } else {
                let canonical = tt_re().find(&video.url).map_or_else(
                    || format!("https://www.tiktok.com/@_/video/{}", video.id),
                    |m| format!("https://{}", m.as_str().rsplit("://").next().unwrap_or("")),
                );
                let body = page(&client, &format!("https://www.tiktok.com/oembed?url={}", percent_encode(&canonical))).await;
                body.and_then(|b| parse_tiktok(&b))
            };
            JobResult::Meta { channel, video, meta: meta.map(Box::new) }
        }
        Job::Search { channel, query, user, privileged } => {
            let html = page(&client, &format!("{SEARCH_URL}{}", percent_encode(&query))).await;
            JobResult::Search { channel, query, results: html.map(|h| parse_youtube_search(&h)).unwrap_or_default(), user, privileged }
        }
        Job::Resolve { channel, url, user, privileged } => {
            let full = if url.starts_with("http") { url } else { format!("https://{url}") };
            let last = client.head(&full).send().await.ok().map(|r| r.url().to_string());
            JobResult::Resolved { channel, url: last.filter(|u| tt_re().is_match(u)), user, privileged }
        }
    }
}

pub struct Manager {
    pub settings: Value,
    /// De dónde sale cómo se mezclan música y video (la sección de canciones).
    pub mix: Option<Value>,
    pub channel: &'static str,
    pub connected: bool,
    pub queue: Vec<Video>,
    pub current: Option<Video>,
    pub paused: bool,
    nouns: &'static str,
    that: &'static str,
    the: &'static str,
    play_id: u64,
    last_queue_id: u64,
    pending: HashSet<(String, String)>,
    last_request: HashMap<(String, String), f64>,
    skip_votes: HashSet<(String, String)>,
    next_at: Option<f64>,
    jobs: Vec<Job>,
    events: Vec<(&'static str, Value)>,
    logs: Vec<String>,
}

impl Manager {
    pub fn new(settings: Value, channel: &'static str) -> Self {
        let (nouns, that, the) = if channel == "music" { ("canciones", "Esa canción", "la canción") } else { ("videos", "Ese video", "el video") };
        Manager {
            settings,
            mix: None,
            channel,
            connected: true,
            queue: Vec::new(),
            current: None,
            paused: false,
            nouns,
            that,
            the,
            play_id: 0,
            last_queue_id: 0,
            pending: HashSet::new(),
            last_request: HashMap::new(),
            skip_votes: HashSet::new(),
            next_at: None,
            jobs: Vec::new(),
            events: Vec::new(),
            logs: Vec::new(),
        }
    }

    pub fn take_jobs(&mut self) -> Vec<Job> {
        std::mem::take(&mut self.jobs)
    }

    pub fn take_events(&mut self) -> Vec<(&'static str, Value)> {
        std::mem::take(&mut self.events)
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    fn log(&mut self, line: impl Into<String>) {
        self.logs.push(line.into());
    }

    fn int(&self, key: &str, default: i64) -> i64 {
        self.settings[key].as_i64().unwrap_or(default)
    }

    fn flag(&self, key: &str, default: bool) -> bool {
        self.settings[key].as_bool().unwrap_or(default)
    }

    pub fn enabled(&self) -> bool {
        self.flag("enabled", true)
    }

    pub fn handle_chat(&mut self, message: &ChatMessage, now: f64) {
        if !self.enabled() {
            return;
        }
        let text = message.message.trim();
        let lower = text.to_lowercase();
        let user = if message.username.is_empty() { "alguien" } else { &message.username };
        let platform = message.platform.key();
        let skip = self.settings["skip_command"].as_str().unwrap_or("").trim().to_lowercase();
        if !skip.is_empty() && lower == skip {
            self.vote_skip(platform, user, &message.badges, now);
            return;
        }
        let command = self.settings["command"].as_str().map(str::trim).filter(|c| !c.is_empty()).unwrap_or("!play").to_lowercase();
        if !lower.starts_with(&format!("{command} ")) {
            return;
        }
        if self.is_blocked(user) {
            self.log(format!("× Ignorado pedido de @{user} (usuario bloqueado)"));
            return;
        }
        if !has_permission(self.settings["permission"].as_str().unwrap_or("all"), &message.badges) {
            self.log(format!("× @{user} no tiene permiso para pedir {}", self.nouns));
            return;
        }
        let privileged = is_mod(&message.badges);
        let key = (platform.to_string(), user.to_lowercase());
        let wait = self.int("user_cooldown", 0) as f64 - (now - self.last_request.get(&key).copied().unwrap_or(f64::NEG_INFINITY));
        if wait > 0.0 && !privileged {
            self.log(format!("△ @{user} en cooldown ({}s restantes)", wait as i64 + 1));
            return;
        }
        let rest: String = text.chars().skip(command.chars().count()).collect();
        if self.add_request(rest.trim(), user, privileged) {
            self.last_request.insert(key, now);
        }
    }

    fn is_blocked(&self, user: &str) -> bool {
        let user = user.trim().to_lowercase();
        self.settings["blocked_users"].as_array().is_some_and(|l| l.iter().any(|u| u.as_str().is_some_and(|u| u.trim().to_lowercase() == user)))
    }

    fn vote_skip(&mut self, platform: &str, user: &str, badges: &[Value], now: f64) {
        let Some(current) = &self.current else { return };
        let requester = current.user.to_lowercase() == user.to_lowercase();
        if is_mod(badges) {
            self.log(format!("○ @{user} (mod) saltó {}", self.the));
            self.play_next(now);
            return;
        }
        if self.flag("requester_can_skip", true) && requester {
            self.log(format!("○ @{user} saltó su pedido"));
            self.play_next(now);
            return;
        }
        let needed = self.int("skip_votes", 0);
        if needed <= 0 {
            return;
        }
        self.skip_votes.insert((platform.to_string(), user.to_lowercase()));
        let count = self.skip_votes.len() as i64;
        if count >= needed {
            self.log(format!("○ El chat saltó {} ({count}/{needed} votos)", self.the));
            self.play_next(now);
        } else {
            self.log(format!("○ @{user} votó saltar ({count}/{needed})"));
        }
    }

    /// Lo que viene después del comando: un link o, si se permite buscar, el nombre.
    pub fn add_request(&mut self, text: &str, user: &str, privileged: bool) -> bool {
        let Some(first) = text.split_whitespace().next() else { return false };
        if yt_re().is_match(first) || tt_re().is_match(first) || tt_short_re().is_match(first) || !self.flag("search", false) {
            return self.add_url(first, user, privileged);
        }
        if !self.flag("youtube", true) {
            self.log(format!("× youtube está desactivado (pedido de @{user})"));
            return false;
        }
        let query: String = text.chars().take(120).collect();
        self.jobs.push(Job::Search { channel: self.channel, query, user: user.to_string(), privileged });
        true
    }

    /// Devuelve true si el link es válido y se va a procesar (aunque después se rechace).
    pub fn add_url(&mut self, url: &str, user: &str, privileged: bool) -> bool {
        if let Some(found) = yt_re().captures(url) {
            self.request("youtube", &found[1], user, privileged, url);
        } else if let Some(found) = tt_re().captures(url) {
            self.request("tiktok", &found[1], user, privileged, url);
        } else if tt_short_re().is_match(url) {
            self.jobs.push(Job::Resolve { channel: self.channel, url: url.to_string(), user: user.to_string(), privileged });
        } else {
            self.log(format!("△ Link no reconocido de @{user}: {url}"));
            return false;
        }
        true
    }

    fn request(&mut self, vtype: &str, id: &str, user: &str, privileged: bool, url: &str) {
        if !self.flag(vtype, true) {
            self.log(format!("× {vtype} está desactivado (pedido de @{user})"));
            return;
        }
        let repeated = self.queue.iter().any(|v| v.id == id) || self.current.as_ref().is_some_and(|c| c.id == id) || self.pending.contains(&(vtype.to_string(), id.to_string()));
        if repeated {
            self.log(format!("△ {} ya está en la cola (@{user})", self.that));
            return;
        }
        if !privileged && !self.has_room(user) {
            return;
        }
        let start = if vtype == "youtube" && self.flag("respect_start", true) { parse_start(url) } else { 0 };
        let video = Video { vtype: vtype.to_string(), id: id.to_string(), user: user.to_string(), url: url.to_string(), privileged, start, ..Default::default() };
        self.pending.insert((vtype.to_string(), id.to_string()));
        self.jobs.push(Job::Meta { channel: self.channel, video: Box::new(video) });
    }

    fn has_room(&mut self, user: &str) -> bool {
        let per_user = self.queue.iter().filter(|v| v.user.to_lowercase() == user.to_lowercase()).count() as i64;
        if per_user >= self.int("max_per_user", 2) {
            self.log(format!("× @{user} ya tiene {per_user} en la cola"));
            return false;
        }
        if self.queue.len() as i64 >= self.int("max_queue", 30) {
            self.log(format!("× Cola llena, descartado pedido de @{user}"));
            return false;
        }
        true
    }

    /// Llegó la respuesta de internet.
    pub fn apply(&mut self, result: JobResult, now: f64) {
        match result {
            JobResult::Meta { video, meta, .. } => self.on_meta(*video, meta.map(|m| *m), now),
            JobResult::Search { query, results, user, privileged, .. } => {
                // Si se reproduce entera, que no elija una versión de una hora
                let full = self.settings["limits"]["music"]["mode"].as_str().unwrap_or("full") == "full";
                let cap = if full { self.int("max_length", 0) * 60 } else { 0 };
                match pick_result(&results, cap) {
                    Some(found) => {
                        let (id, url) = (found.id.clone(), format!("https://youtu.be/{}", found.id));
                        self.request("youtube", &id, &user, privileged, &url);
                    }
                    None => self.log(format!("△ No se encontró nada para «{query}» (@{user})")),
                }
            }
            JobResult::Resolved { url, user, privileged, .. } => match url.as_deref().and_then(|u| tt_re().captures(u).map(|c| (u, c[1].to_string()))) {
                Some((url, id)) => self.request("tiktok", &id, &user, privileged, url),
                None => self.log(format!("△ No se pudo resolver el link corto de TikTok de @{user}")),
            },
        }
    }

    fn on_meta(&mut self, mut video: Video, meta: Option<Meta>, now: f64) {
        self.pending.remove(&(video.vtype.clone(), video.id.clone()));
        if let Some(m) = &meta {
            video.title = m.title.clone();
            video.author = m.author.clone();
            video.duration = m.duration;
            video.category = m.category.clone();
            video.short = m.short;
            video.aspect = m.aspect;
        }
        video.kind = classify(&video).to_string();
        let reason = self.reject_reason(&video, meta.as_ref());
        if !reason.is_empty() {
            self.log(format!("× Rechazado pedido de @{}: {reason}", video.user));
            return;
        }
        // Mientras se buscaban los datos pudo llenarse la cola
        if !video.privileged && !self.has_room(&video.user) {
            return;
        }
        video.limit = play_limit(&self.settings, &video);
        let name = if video.title.is_empty() { format!("{} {}", video.vtype, video.id) } else { video.title.clone() };
        self.log(format!("＋ @{} pidió «{name}» ({}, {})", video.user, kind_label(&video.kind).to_lowercase(), format_duration(video.duration)));
        if meta.is_none() {
            self.log("△ No se pudieron obtener los datos; se reproduce igual");
        }
        self.last_queue_id += 1;
        video.queue_id = self.last_queue_id;
        self.queue.push(video);
        if self.flag("autoplay", true) && self.current.is_none() && self.next_at.is_none() {
            self.play_next(now);
        }
    }

    pub fn reject_reason(&self, video: &Video, meta: Option<&Meta>) -> String {
        if let Some(m) = meta.filter(|_| video.vtype == "youtube") {
            // Un directo en curso puede figurar como «no reproducible» o sin duración
            if (m.live || (m.was_live && (m.duration.is_none() || !m.playable))) && !self.flag("allow_live", false) {
                return "es un directo".into();
            }
            if !m.embeddable {
                return "el autor no permite reproducirlo fuera de YouTube".into();
            }
            if !m.playable && !m.live {
                return "el video no está disponible".into();
            }
        }
        let kind = video.kind.as_str();
        if self.flag("only_music", false) && kind != "music" {
            return "no es música".into();
        }
        if !self.settings["allowed_kinds"][kind].as_bool().unwrap_or(true) {
            return if kind == "music" { "no se acepta música".into() } else { format!("no se aceptan {}s", kind_label(kind).to_lowercase()) };
        }
        let full = self.settings["limits"][kind]["mode"].as_str().unwrap_or("full") == "full";
        let max_minutes = self.int("max_length", 0);
        if let Some(duration) = video.duration.filter(|d| full && max_minutes > 0 && d - video.start > max_minutes * 60) {
            return format!("dura {} (máximo {max_minutes} min)", format_duration(Some(duration)));
        }
        let haystack = format!("{} {}", video.title, video.author).to_lowercase();
        for word in self.settings["blocked_words"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let word = word.trim().to_lowercase();
            if !word.is_empty() && haystack.contains(&word) {
                return format!("contiene una palabra bloqueada ({word})");
            }
        }
        String::new()
    }

    pub fn play_next(&mut self, _now: f64) {
        self.next_at = None;
        if self.queue.is_empty() {
            self.stop();
            return;
        }
        if !self.connected {
            self.log("△ El servidor no está conectado, no se puede reproducir");
            return;
        }
        let mut video = self.queue.remove(0);
        self.play_id += 1;
        self.skip_votes.clear();
        self.paused = false;
        // Los límites se recalculan por si se cambió la configuración con el video en la cola
        video.limit = play_limit(&self.settings, &video);
        video.play_id = self.play_id;
        let detail = if video.limit > 0 { format!(" — se corta a los {}s", video.limit) } else { String::new() };
        self.log(format!("○ Reproduciendo pedido de @{}{detail}", video.user));
        self.events.push(("videoshare_play", self.payload(&video)));
        self.current = Some(video);
    }

    fn payload(&self, video: &Video) -> Value {
        let s = &self.settings;
        let mix = self.mix.as_ref().unwrap_or(s);
        let tag = s["tag_mode"].as_str().filter(|t| ["always", "start", "never"].contains(t)).unwrap_or("always");
        let title: String = if s["show_title"].as_bool().unwrap_or(true) { video.title.chars().take(200).collect() } else { String::new() };
        let user: String = video.user.chars().take(60).collect();
        let vertical = if video.kind == "short" { s["vertical_fit"].as_str().unwrap_or("center") } else { "" };
        json!({
            "channel": self.channel, "type": video.vtype, "id": video.id, "user": user, "playId": video.play_id,
            "title": title, "start": video.start.clamp(0, 86_400), "limit": video.limit.clamp(0, 86_400),
            "tag": tag, "tagSeconds": self.int("tag_seconds", 10).clamp(0, 600),
            "volume": self.int("volume", 100).clamp(0, 100), "fade": self.flag("fade_out", true),
            "vertical": vertical, "aspect": video.aspect.unwrap_or(VERTICAL_ASPECT).clamp(0.4, 2.4),
            "overlap": mix["overlap"].as_bool().unwrap_or(true), "duck": mix["duck"].as_i64().unwrap_or(35).clamp(0, 100),
        })
    }

    pub fn stop(&mut self) {
        self.next_at = None;
        self.current = None;
        self.paused = false;
        if self.connected {
            self.events.push(("videoshare_stop", json!({ "channel": self.channel })));
        }
    }

    pub fn toggle_pause(&mut self) {
        if self.current.is_none() {
            return;
        }
        self.paused = !self.paused;
        if self.connected {
            self.events.push((if self.paused { "videoshare_pause" } else { "videoshare_resume" }, json!({ "channel": self.channel })));
        }
    }

    pub fn set_volume(&mut self, value: i64) {
        self.settings["volume"] = json!(value);
        if self.connected {
            self.events.push(("videoshare_volume", json!({ "volume": value.clamp(0, 100), "channel": self.channel })));
        }
    }

    pub fn remove(&mut self, queue_id: u64) {
        self.queue.retain(|v| v.queue_id != queue_id);
    }

    /// Mueve un pedido en la cola.
    pub fn shift(&mut self, queue_id: u64, delta: i64) {
        let Some(index) = self.queue.iter().position(|v| v.queue_id == queue_id) else { return };
        let target = index as i64 + delta;
        if target >= 0 && (target as usize) < self.queue.len() {
            self.queue.swap(index, target as usize);
        }
    }

    /// Lo pasa adelante de todos; los demás conservan su orden.
    pub fn move_first(&mut self, queue_id: u64) {
        if let Some(index) = self.queue.iter().position(|v| v.queue_id == queue_id) {
            self.queue[..=index].rotate_right(1);
        }
    }

    pub fn clear(&mut self) {
        self.queue.clear();
    }

    /// El reproductor avisó que terminó (`videoshare_ended`).
    pub fn on_ended(&mut self, data: &Value, now: f64) {
        let Some(current) = &self.current else { return };
        // Puede llegar repetido: solo cuenta el del video actual y de este canal
        if data["channel"].as_str().unwrap_or("video") != self.channel || data["playId"].as_u64() != Some(current.play_id) {
            return;
        }
        let limit = current.limit;
        match data["reason"].as_str() {
            Some("limit") => self.log(format!("○ Cortado a los {limit}s")),
            Some("error") => self.log("△ El reproductor no pudo reproducirlo, se pasa al siguiente"),
            _ => {}
        }
        self.current = None;
        self.paused = false;
        if self.flag("autoplay", true) && !self.queue.is_empty() {
            let gap = self.int("gap", 0);
            if gap > 0 {
                self.next_at = Some(now + gap as f64);
            } else {
                self.play_next(now);
            }
        }
    }

    /// Arranca el siguiente cuando se cumple la pausa entre videos.
    pub fn tick(&mut self, now: f64) {
        if self.next_at.is_some_and(|at| now >= at) {
            self.play_next(now);
        }
    }

    pub fn describe(video: &Video) -> String {
        let platform = if video.vtype == "youtube" { "YT" } else { "TK" };
        let mut name = if video.title.is_empty() { video.id.clone() } else { video.title.clone() };
        if name.chars().count() > 60 {
            name = name.chars().take(57).collect::<String>() + "…";
        }
        let mut length = format_duration(video.duration);
        if video.limit > 0 {
            length += &format!(" → {}s", video.limit);
        }
        format!("[{platform} · {} · {length}] {name} — @{}", kind_label(&video.kind), video.user)
    }

    /// Cada pedido con su número.
    pub fn describe_queue(&self) -> Vec<(u64, String)> {
        self.queue.iter().map(|v| (v.queue_id, Self::describe(v))).collect()
    }

    pub fn describe_current(&self) -> Option<String> {
        self.current.as_ref().map(Self::describe)
    }

    /// Lo pedido, para mostrarlo en Ahora suena.
    pub fn track(&self, name: &str) -> Option<crate::nowplaying::Track> {
        let video = self.current.as_ref()?;
        Some(crate::nowplaying::Track {
            key: format!("{name}|{}", video.play_id),
            title: if video.title.is_empty() { "Pedido por el chat".to_string() } else { video.title.clone() },
            artist: format!("Pedido por @{}", video.user),
            album: String::new(),
            app: "VideoShare".to_string(),
            status: if self.paused { "Paused" } else { "Playing" }.to_string(),
            position: 0.0,
            duration: 0.0,
            thumb: if video.vtype == "youtube" { format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", video.id) } else { String::new() },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Platform;

    const LINK: &str = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";

    fn manager() -> Manager {
        Manager::new(default_settings(), "video")
    }

    fn chat(user: &str, text: &str) -> ChatMessage {
        ChatMessage::plain(Platform::Kick, user.into(), "#fff".into(), text.into(), vec![])
    }

    fn meta() -> Meta {
        Meta { title: "Tema".into(), author: "Banda".into(), duration: Some(200), category: "Music".into(), short: false, live: false, was_live: false, embeddable: true, playable: true, aspect: None }
    }

    /// Resuelve los pedidos a internet con estos datos.
    fn answer(m: &mut Manager, data: Option<Meta>) {
        for job in m.take_jobs() {
            if let Job::Meta { channel, video } = job {
                m.apply(JobResult::Meta { channel, video, meta: data.clone().map(Box::new) }, 0.0);
            }
        }
    }

    #[test]
    fn lee_el_inicio_del_link() {
        assert_eq!(parse_start("https://youtu.be/x?t=90"), 90);
        assert_eq!(parse_start("https://youtube.com/watch?v=x&t=1m30s"), 90);
        assert_eq!(parse_start("https://youtube.com/watch?v=x&start=45"), 45);
        assert_eq!(parse_start("https://youtu.be/x#t=1h"), 3600);
        assert_eq!(parse_start("https://youtu.be/x"), 0);
    }

    #[test]
    fn lee_la_pagina_de_youtube() {
        let html = r#"var ytInitialPlayerResponse = {"videoDetails":{"title":"Tema","author":"Banda","lengthSeconds":"215"},"microformat":{"playerMicroformatRenderer":{"category":"Music"}},"playabilityStatus":{"status":"OK"}};var otro=1;"#;
        let meta = parse_youtube_page(html).unwrap();
        assert_eq!((meta.title.as_str(), meta.duration, meta.category.as_str()), ("Tema", Some(215), "Music"));
        assert!(parse_youtube_page("<html></html>").is_none());
    }

    #[test]
    fn lee_la_busqueda_y_elige_sin_directos() {
        let html = r#"ytInitialData = {"contents":{"twoColumnSearchResultsRenderer":{"primaryContents":{"sectionListRenderer":{"contents":[{"itemSectionRenderer":{"contents":[
            {"videoRenderer":{"videoId":"aaaaaaaaaaa","title":{"runs":[{"text":"Directo"}]}}},
            {"videoRenderer":{"videoId":"bbbbbbbbbbb","title":{"runs":[{"text":"Larga"}]},"lengthText":{"simpleText":"1:02:03"}}},
            {"videoRenderer":{"videoId":"ccccccccccc","title":{"runs":[{"text":"Corta"}]},"lengthText":{"simpleText":"3:45"}}}
        ]}}]}}}}};"#;
        let results = parse_youtube_search(html);
        assert_eq!(results.len(), 3);
        assert_eq!(results[1].duration, 3723);
        assert_eq!(pick_result(&results, 600).unwrap().title, "Corta");
        assert_eq!(pick_result(&results, 0).unwrap().title, "Larga");
    }

    #[test]
    fn clasifica_y_recorta() {
        let mut video = Video { vtype: "youtube".into(), url: "https://youtube.com/shorts/abc".into(), ..Default::default() };
        assert_eq!(classify(&video), "short");
        video.url.clear();
        video.author = "Banda - Topic".into();
        assert_eq!(classify(&video), "music");
        video.author.clear();
        video.kind = "video".into();
        video.duration = Some(600);
        assert_eq!(play_limit(&default_settings(), &video), 120);
        video.duration = Some(100);
        assert_eq!(play_limit(&default_settings(), &video), 0);
    }

    #[test]
    fn un_pedido_entra_y_se_reproduce() {
        let mut m = manager();
        m.handle_chat(&chat("ana", &format!("!play {LINK}")), 0.0);
        answer(&mut m, Some(meta()));
        assert_eq!(m.current.as_ref().unwrap().kind, "music");
        let events = m.take_events();
        assert_eq!((events[0].0, events[0].1["id"].as_str()), ("videoshare_play", Some("dQw4w9WgXcQ")));
    }

    #[test]
    fn rechaza_directos_y_videos_largos() {
        let mut m = manager();
        let video = Video { vtype: "youtube".into(), kind: "music".into(), duration: Some(3600), ..Default::default() };
        assert!(m.reject_reason(&video, Some(&meta())).starts_with("dura"));
        let live = Meta { live: true, ..meta() };
        assert_eq!(m.reject_reason(&video, Some(&live)), "es un directo");
        m.settings["blocked_words"] = json!(["banda"]);
        let short = Video { duration: Some(60), author: "BANDA".into(), ..video };
        assert!(m.reject_reason(&short, Some(&meta())).contains("bloqueada"));
    }

    #[test]
    fn no_repite_ni_pasa_el_tope_por_usuario() {
        let mut m = manager();
        m.settings["max_per_user"] = json!(1);
        m.settings["autoplay"] = json!(false);
        m.handle_chat(&chat("ana", &format!("!play {LINK}")), 0.0);
        m.handle_chat(&chat("beto", &format!("!play {LINK}")), 0.0);
        answer(&mut m, Some(meta()));
        assert_eq!(m.queue.len(), 1);
        m.handle_chat(&chat("ana", "!play https://youtu.be/aaaaaaaaaaa"), 0.0);
        assert!(m.take_jobs().is_empty());
    }

    #[test]
    fn quitar_un_pedido_no_depende_de_su_lugar_en_la_cola() {
        let mut m = manager();
        m.settings["autoplay"] = json!(false);
        for (user, link) in [("ana", "aaaaaaaaaaa"), ("beto", "bbbbbbbbbbb"), ("cami", "ccccccccccc")] {
            m.handle_chat(&chat(user, &format!("!play https://youtu.be/{link}")), 0.0);
            answer(&mut m, Some(meta()));
        }
        let beto = m.queue[1].queue_id;
        m.play_next(0.0); // la cola avanza mientras «beto» está elegido
        m.shift(beto, 1);
        assert_eq!(m.queue.iter().map(|v| v.user.as_str()).collect::<Vec<_>>(), ["cami", "beto"]);
        m.remove(beto);
        assert_eq!(m.queue.iter().map(|v| v.user.as_str()).collect::<Vec<_>>(), ["cami"]);
    }

    #[test]
    fn se_salta_por_votos_y_sigue_con_la_pausa() {
        let mut m = manager();
        m.settings["skip_votes"] = json!(2);
        m.add_url(LINK, "ana", false);
        answer(&mut m, Some(meta()));
        m.handle_chat(&chat("beto", "!skip"), 0.0);
        assert!(m.current.is_some());
        m.handle_chat(&chat("cami", "!skip"), 0.0);
        assert!(m.current.is_none());
        m.add_url(LINK, "ana", false);
        m.add_url("https://youtu.be/aaaaaaaaaaa", "beto", false);
        answer(&mut m, Some(meta()));
        let id = m.current.as_ref().unwrap().play_id;
        m.on_ended(&json!({ "channel": "video", "playId": id }), 10.0);
        assert!(m.current.is_none());
        m.tick(11.0);
        assert!(m.current.is_none());
        m.tick(12.0);
        assert!(m.current.is_some());
    }

    #[test]
    fn ignora_el_fin_de_otro_canal() {
        let mut m = manager();
        m.add_url(LINK, "ana", false);
        answer(&mut m, Some(meta()));
        let id = m.current.as_ref().unwrap().play_id;
        m.on_ended(&json!({ "channel": "music", "playId": id }), 0.0);
        assert!(m.current.is_some());
    }

    #[test]
    fn poner_primero_no_toca_el_orden_de_los_demas() {
        let mut m = manager();
        for (id, user) in [("aaaaaaaaaaa", "ana"), ("bbbbbbbbbbb", "beto"), ("ccccccccccc", "caro"), ("ddddddddddd", "dani")] {
            m.add_url(&format!("https://youtu.be/{id}"), user, false);
            answer(&mut m, Some(meta()));
        }
        let ids: Vec<u64> = m.queue.iter().map(|v| v.queue_id).collect();
        m.move_first(ids[2]);
        m.move_first(999_999);
        assert_eq!(m.queue.iter().map(|v| v.queue_id).collect::<Vec<_>>(), [ids[2], ids[0], ids[1]]);
    }

    #[test]
    fn las_canciones_se_buscan_por_nombre() {
        let mut m = Manager::new(default_songs(), "music");
        m.settings["enabled"] = json!(true);
        m.handle_chat(&chat("ana", "!sr muse uprising"), 0.0);
        assert!(matches!(&m.take_jobs()[0], Job::Search { query, .. } if query == "muse uprising"));
    }
}

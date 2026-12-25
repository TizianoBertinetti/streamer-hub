//! Emotes: biblioteca de 7TV y efectos en pantalla (combos y lluvia). Port de `app/emotes.py`.

use crate::events::ChatMessage;
use chrono::Local;
use rand::seq::IteratorRandom as _;
use rand::Rng as _;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

const API: &str = "https://7tv.io/v3";
pub const CACHE_FILE: &str = "emotes_cache.json";
const POSITIONS: [&str; 7] = ["top-left", "top-right", "bottom-left", "bottom-right", "top", "bottom", "center"];
const MIN_RAIN_GAP: f64 = 4.0;
const TEST_COMBO_SECONDS: f64 = 2.5;

pub fn default_settings() -> Value {
    json!({
        "enabled": true, "sources": [], "include_global": false, "native": true,
        "platforms": { "kick": true, "tiktok": true, "twitch": true, "youtube": true },
        "blocked": [], "combo_enabled": true, "combo_min": 3, "combo_timeout": 8, "combo_one_per_user": true,
        "combo_position": "bottom-left", "combo_style": "card", "rain_enabled": true, "rain_threshold": 6,
        "rain_window": 10, "rain_amount": 30, "rain_cooldown": 30, "rain_style": "fall"
    })
}

pub fn kind_name(kind: &str) -> &'static str {
    match kind {
        "set" => "Set",
        "user" => "Usuario",
        "emote" => "Emote",
        "global" => "Globales",
        _ => "",
    }
}

fn link_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)7tv\.app/(emote-sets|users|emotes)/([A-Za-z0-9]{20,32})").expect("regex de links de 7TV"))
}

fn raw_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(?:[0-9A-HJKMNP-TV-Z]{26}|[0-9a-f]{24})$").expect("regex de IDs de 7TV"))
}

fn kick_emote_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[emote:(\d+):([^\]\s]+)\]").expect("regex de emotes de Kick"))
}

/// («set» | «user» | «emote», id) desde un link de 7TV o un ID suelto (se toma como set).
pub fn parse_7tv_link(text: &str) -> Option<(&'static str, String)> {
    let text = text.trim();
    if let Some(found) = link_re().captures(text) {
        let kind = match found[1].to_lowercase().as_str() {
            "emote-sets" => "set",
            "users" => "user",
            _ => "emote",
        };
        return Some((kind, found[2].to_string()));
    }
    raw_id_re().is_match(text).then(|| ("set", text.to_string()))
}

pub fn emote_url(id: &str, host: &str) -> String {
    let base = if let Some(rest) = host.strip_prefix("//") {
        format!("https://{rest}")
    } else if host.is_empty() {
        format!("https://cdn.7tv.app/emote/{id}")
    } else {
        host.to_string()
    };
    format!("{base}/2x.webp")
}

/// Lista de (nombre, url) en el orden en que aparecen en el mensaje.
pub fn find_emotes(message: &str, library: &Map<String, Value>, native: Option<&BTreeMap<String, String>>, use_native: bool) -> Vec<(String, String)> {
    let mut found = Vec::new();
    if use_native {
        found.extend(kick_emote_re().captures_iter(message).map(|c| (c[2].to_string(), format!("https://files.kick.com/emotes/{}/fullsize", &c[1]))));
    }
    let text = kick_emote_re().replace_all(message, " ");
    for word in text.split_whitespace() {
        if let Some(url) = library.get(word).and_then(|e| e["url"].as_str()) {
            found.push((word.to_string(), url.to_string()));
        } else if let Some(url) = native.filter(|_| use_native).and_then(|n| n.get(word)) {
            found.push((word.to_string(), url.clone()));
        }
    }
    found
}

fn safe_url(url: &str) -> bool {
    url.starts_with("https://") || ["png", "jpeg", "webp", "gif"].iter().any(|kind| url.starts_with(&format!("data:image/{kind};base64,")))
}

/// Una fuente de 7TV para pedir.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub kind: String,
    pub id: String,
}

impl Source {
    pub fn key(&self) -> String {
        format!("{}:{}", self.kind, self.id)
    }
}

/// Lo que respondió 7TV por una fuente.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceResult {
    pub source: Source,
    pub label: Option<String>,
    pub items: Vec<(String, Value)>,
    pub error: String,
}

fn set_emotes(data: &Value) -> Vec<(String, Value)> {
    data["emotes"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|e| {
                    let info = &e["data"];
                    let name = e["name"].as_str().or(info["name"].as_str()).filter(|n| !n.is_empty())?;
                    let id = e["id"].as_str().unwrap_or("");
                    Some((name.to_string(), json!({ "id": id, "url": emote_url(id, info["host"]["url"].as_str().unwrap_or("")), "animated": info["animated"].as_bool().unwrap_or(false) })))
                })
                .collect()
        })
        .unwrap_or_default()
}

async fn fetch(client: &reqwest::Client, path: &str) -> Result<Value, Option<String>> {
    let response = client.get(format!("{API}/{path}")).send().await.map_err(|_| None)?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(Some("No existe en 7TV".to_string()));
    }
    response.error_for_status().map_err(|_| None)?.json::<Value>().await.map_err(|_| None)
}

fn failure(error: Option<String>, what: &str) -> String {
    error.unwrap_or_else(|| format!("No se pudo conectar con 7TV ({what})"))
}

async fn fetch_source(client: &reqwest::Client, source: Source) -> SourceResult {
    let mut out = SourceResult { source: source.clone(), label: None, items: Vec::new(), error: String::new() };
    match source.kind.as_str() {
        "user" => match fetch(client, &format!("users/{}", source.id)).await {
            Ok(data) => {
                out.label = data["display_name"].as_str().map(str::to_string);
                let mut sets: Vec<String> = Vec::new();
                for connection in data["connections"].as_array().into_iter().flatten() {
                    if let Some(id) = connection["emote_set_id"].as_str().or(connection["emote_set"]["id"].as_str()) {
                        if !sets.iter().any(|s| s == id) {
                            sets.push(id.to_string());
                        }
                    }
                }
                if sets.is_empty() {
                    out.error = "El usuario no tiene un set de emotes activo".to_string();
                }
                for id in sets {
                    match fetch(client, &format!("emote-sets/{id}")).await {
                        Ok(set) => out.items.extend(set_emotes(&set)),
                        Err(e) => out.error = failure(e, "set"),
                    }
                }
            }
            Err(e) => out.error = failure(e, "usuario"),
        },
        "emote" => match fetch(client, &format!("emotes/{}", source.id)).await {
            Ok(data) => match data["name"].as_str() {
                Some(name) => {
                    let id = data["id"].as_str().unwrap_or("");
                    out.label = Some(name.to_string());
                    out.items.push((name.to_string(), json!({ "id": id, "url": emote_url(id, data["host"]["url"].as_str().unwrap_or("")), "animated": data["animated"].as_bool().unwrap_or(false) })));
                }
                None => out.error = "Respuesta inesperada de 7TV (emote)".to_string(),
            },
            Err(e) => out.error = failure(e, "emote"),
        },
        _ => match fetch(client, &format!("emote-sets/{}", source.id)).await {
            Ok(data) if data.get("emotes").is_some() => {
                out.label = Some(data["name"].as_str().unwrap_or("Set").to_string());
                out.items = set_emotes(&data);
            }
            Ok(_) => out.error = "Respuesta inesperada de 7TV (set)".to_string(),
            Err(e) => out.error = failure(e, "set"),
        },
    }
    out
}

/// Pide todas las fuentes a 7TV.
pub async fn fetch_all(sources: Vec<Source>) -> Vec<SourceResult> {
    let client = match reqwest::Client::builder().user_agent("StreamerHub/1.0").timeout(Duration::from_secs(15)).build() {
        Ok(client) => client,
        Err(e) => {
            return sources.into_iter().map(|source| SourceResult { source, label: None, items: Vec::new(), error: e.to_string() }).collect();
        }
    };
    futures_util::future::join_all(sources.into_iter().map(|s| fetch_source(&client, s))).await
}

/// Emotes de 7TV de las fuentes configuradas, guardados en `emotes_cache.json`.
pub struct EmoteLibrary {
    pub emotes: Map<String, Value>,
    pub status: Map<String, Value>,
    pub busy: bool,
    path: Option<PathBuf>,
    generation: u64,
    logs: Vec<String>,
}

impl EmoteLibrary {
    /// `legacy`: el caché de la app en Python, que se lee si acá todavía no hay uno.
    pub fn new(path: Option<PathBuf>, legacy: Option<&Path>) -> Self {
        let mut library = EmoteLibrary { emotes: Map::new(), status: Map::new(), busy: false, path, generation: 0, logs: Vec::new() };
        let own = library.path.clone();
        if !own.as_deref().is_some_and(|p| library.load(p)) {
            if let Some(path) = legacy {
                library.load(path);
            }
        }
        library
    }

    fn load(&mut self, path: &Path) -> bool {
        let Some(data) = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return false };
        self.emotes = data["emotes"].as_object().cloned().unwrap_or_default();
        self.status = data["status"].as_object().cloned().unwrap_or_default();
        true
    }

    fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        let data = json!({ "updated": Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(), "emotes": self.emotes, "status": self.status });
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, data.to_string()).and_then(|()| crate::store::replace_file(&temp, path)).map_err(|e| e.to_string())
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    fn active(settings: &Value) -> Vec<Source> {
        let mut jobs = Vec::new();
        if settings["include_global"].as_bool().unwrap_or(false) {
            jobs.push(Source { kind: "global".into(), id: "global".into() });
        }
        jobs.extend(settings["sources"].as_array().into_iter().flatten().filter(|s| s["enabled"].as_bool().unwrap_or(true)).map(|s| Source {
            kind: s["kind"].as_str().unwrap_or("").to_string(),
            id: s["id"].as_str().unwrap_or("").to_string(),
        }));
        jobs
    }

    /// Empieza una carga nueva: devuelve su número y lo que hay que pedir.
    pub fn begin(&mut self, settings: &Value) -> (u64, Vec<Source>) {
        self.generation += 1;
        self.busy = true;
        (self.generation, Self::active(settings))
    }

    /// Llegó la respuesta. Devuelve las fuentes con su nombre, o None si ya se pidió otra carga.
    pub fn finish(&mut self, generation: u64, results: Vec<SourceResult>, settings: &Value) -> Option<Value> {
        if generation != self.generation {
            return None;
        }
        let mut sources = settings["sources"].clone();
        let mut merged = Map::new();
        let mut failed = 0;
        let total = results.len();
        for result in results {
            let key = result.source.key();
            self.status.insert(key.clone(), json!({ "count": result.items.len(), "error": result.error }));
            if let (Some(label), Some(list)) = (&result.label, sources.as_array_mut()) {
                for item in list.iter_mut().filter(|s| s["kind"] == result.source.kind.as_str() && s["id"] == result.source.id.as_str()) {
                    item["label"] = json!(label);
                }
            }
            if !result.error.is_empty() {
                failed += 1;
                let name = result.label.as_deref().unwrap_or(&result.source.id);
                self.logs.push(format!("× {} {name}: {}", kind_name(&result.source.kind), result.error));
                // Los que ya se tenían de esa fuente siguen valiendo
                merged.extend(self.emotes.iter().filter(|(_, info)| info["source"] == key.as_str()).map(|(n, i)| (n.clone(), i.clone())));
            }
            for (name, mut info) in result.items {
                info["source"] = json!(key);
                merged.insert(name, info);
            }
        }
        // Si fallaron todas (sin internet), se conserva lo que había en el caché
        if total > 0 && failed == total && !self.emotes.is_empty() {
            self.logs.push("△ 7TV no respondió; se siguen usando los emotes guardados".to_string());
        } else {
            self.emotes = merged;
            if let Err(e) = self.save() {
                self.logs.push(format!("× No se pudo guardar {CACHE_FILE}: {e}"));
            }
            self.logs.push(format!("○ {} emotes de 7TV cargados", self.emotes.len()));
        }
        self.busy = false;
        Some(sources)
    }
}

struct Combo {
    count: i64,
    users: HashSet<String>,
    last: f64,
    url: String,
}

/// Detecta combos y usos masivos de emotes en el chat y pide los efectos al overlay.
pub struct EmoteTracker {
    pub settings: Value,
    pub counts: HashMap<String, u64>,
    pub urls: HashMap<String, String>,
    combos: HashMap<String, Combo>,
    uses: HashMap<String, VecDeque<(f64, String)>>,
    rain_ready: HashMap<String, f64>,
    last_rain: f64,
    delayed: Vec<(f64, Value)>,
    events: Vec<(&'static str, Value)>,
    logs: Vec<String>,
}

impl EmoteTracker {
    pub fn new(settings: Value) -> Self {
        EmoteTracker { settings, counts: HashMap::new(), urls: HashMap::new(), combos: HashMap::new(), uses: HashMap::new(), rain_ready: HashMap::new(), last_rain: f64::NEG_INFINITY, delayed: Vec::new(), events: Vec::new(), logs: Vec::new() }
    }

    pub fn enabled(&self) -> bool {
        self.settings["enabled"].as_bool().unwrap_or(true)
    }

    fn on(&self, key: &str) -> bool {
        self.settings[key].as_bool().unwrap_or(true)
    }

    fn number(&self, key: &str, default: f64) -> f64 {
        self.settings[key].as_f64().unwrap_or(default)
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    /// Los efectos para mandar al overlay.
    pub fn take_events(&mut self) -> Vec<(&'static str, Value)> {
        std::mem::take(&mut self.events)
    }

    pub fn handle_chat(&mut self, message: &ChatMessage, library: &Map<String, Value>, now: f64) {
        let platform = message.platform.key();
        if !self.enabled() || message.kind.as_deref() == Some("reward") || !self.settings["platforms"][platform].as_bool().unwrap_or(true) {
            return;
        }
        let found = find_emotes(&message.message, library, message.native_emotes.as_ref(), self.on("native"));
        if found.is_empty() {
            return;
        }
        let blocked: HashSet<String> = self.settings["blocked"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|b| b.trim().to_lowercase()).filter(|b| !b.is_empty()).collect();
        let user = format!("{platform}:{}", message.username.to_lowercase());
        let mut seen = HashSet::new();
        for (name, url) in found {
            if blocked.contains(&name.to_lowercase()) || !seen.insert(name.clone()) {
                continue;
            }
            *self.counts.entry(name.clone()).or_default() += 1;
            self.urls.insert(name.clone(), url.clone());
            self.count_combo(&name, &url, &user, now);
            self.count_rain(&name, &url, &user, now);
        }
    }

    fn combo_payload(&self, phase: &str, name: &str, url: &str, count: i64) -> Value {
        let saved = self.settings["combo_position"].as_str().unwrap_or("");
        let position = if POSITIONS.contains(&saved) { saved } else { "bottom-left" };
        let name: String = name.chars().take(100).collect();
        json!({ "phase": phase, "name": name, "url": url, "count": count, "position": position })
    }

    fn emit_combo(&mut self, payload: Value) {
        if payload["url"].as_str().is_some_and(safe_url) {
            self.events.push(("emote_combo", payload));
        }
    }

    fn count_combo(&mut self, name: &str, url: &str, user: &str, now: f64) {
        if !self.on("combo_enabled") {
            return;
        }
        let timeout = self.number("combo_timeout", 8.0);
        if self.combos.get(name).is_some_and(|c| now - c.last > timeout) {
            self.end_combo(name);
        }
        let one_per_user = self.on("combo_one_per_user");
        let minimum = self.number("combo_min", 3.0) as i64;
        let combo = self.combos.entry(name.to_string()).or_insert_with(|| Combo { count: 0, users: HashSet::new(), last: now, url: url.to_string() });
        if one_per_user && combo.users.contains(user) {
            return;
        }
        combo.users.insert(user.to_string());
        combo.count += 1;
        combo.last = now;
        let (count, url) = (combo.count, combo.url.clone());
        if count >= minimum {
            let payload = self.combo_payload("update", name, &url, count);
            self.emit_combo(payload);
        }
    }

    fn end_combo(&mut self, name: &str) {
        let Some(combo) = self.combos.remove(name) else { return };
        if combo.count >= self.number("combo_min", 3.0) as i64 {
            let payload = self.combo_payload("end", name, &combo.url, combo.count);
            self.emit_combo(payload);
            self.logs.push(format!("○ Combo de {name} ×{}", combo.count));
        }
    }

    /// Corta los combos que se quedaron sin uso.
    pub fn tick(&mut self, now: f64) {
        let timeout = self.number("combo_timeout", 8.0);
        let ended: Vec<String> = self.combos.iter().filter(|(_, c)| now - c.last > timeout).map(|(n, _)| n.clone()).collect();
        ended.iter().for_each(|name| self.end_combo(name));
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.delayed).into_iter().partition(|(at, _)| now >= *at);
        self.delayed = later;
        due.into_iter().for_each(|(_, payload)| self.emit_combo(payload));
    }

    fn rain_payload(&self, name: &str, url: &str) -> Value {
        let name: String = name.chars().take(100).collect();
        let style = if self.settings["rain_style"] == "rise" { "rise" } else { "fall" };
        json!({ "name": name, "url": url, "amount": (self.number("rain_amount", 30.0) as i64).clamp(1, 150), "style": style })
    }

    fn count_rain(&mut self, name: &str, url: &str, user: &str, now: f64) {
        if !self.on("rain_enabled") {
            return;
        }
        let window = self.number("rain_window", 10.0);
        let uses = self.uses.entry(name.to_string()).or_default();
        uses.push_back((now, user.to_string()));
        while uses.front().is_some_and(|(at, _)| now - at > window) {
            uses.pop_front();
        }
        let users = uses.iter().map(|(_, u)| u).collect::<HashSet<_>>().len();
        if (users as f64) < self.number("rain_threshold", 6.0) {
            return;
        }
        if now < self.rain_ready.get(name).copied().unwrap_or(f64::NEG_INFINITY) || now - self.last_rain < MIN_RAIN_GAP {
            return;
        }
        self.rain_ready.insert(name.to_string(), now + self.number("rain_cooldown", 30.0));
        self.last_rain = now;
        if let Some(uses) = self.uses.get_mut(name) {
            uses.clear();
        }
        if safe_url(url) {
            self.events.push(("emote_rain", self.rain_payload(name, url)));
        }
        self.logs.push(format!("○ Lluvia de {name} ({users} usuarios)"));
    }

    fn sample(&self, library: &Map<String, Value>) -> Option<(String, String)> {
        if let Some((name, _)) = self.counts.iter().filter(|(n, _)| self.urls.contains_key(*n)).max_by_key(|(_, n)| **n) {
            return Some((name.clone(), self.urls[name].clone()));
        }
        let (name, info) = library.iter().choose(&mut rand::rng())?;
        Some((name.clone(), info["url"].as_str()?.to_string()))
    }

    pub fn test_combo(&mut self, library: &Map<String, Value>, now: f64) -> bool {
        let Some((name, url)) = self.sample(library) else { return false };
        let count = rand::rng().random_range(5..=15);
        let payload = self.combo_payload("update", &name, &url, count);
        self.emit_combo(payload);
        let end = self.combo_payload("end", &name, &url, count);
        self.delayed.push((now + TEST_COMBO_SECONDS, end));
        true
    }

    pub fn test_rain(&mut self, library: &Map<String, Value>) -> bool {
        let Some((name, url)) = self.sample(library) else { return false };
        self.events.push(("emote_rain", self.rain_payload(&name, &url)));
        true
    }

    pub fn top(&self, count: usize) -> Vec<(String, u64)> {
        let mut rows: Vec<(String, u64)> = self.counts.iter().map(|(n, c)| (n.clone(), *c)).collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        rows.truncate(count);
        rows
    }

    pub fn reset_stats(&mut self) {
        self.counts.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Platform;

    fn library() -> Map<String, Value> {
        json!({ "pepe": { "url": "https://cdn.7tv.app/emote/1/2x.webp" } }).as_object().unwrap().clone()
    }

    fn chat(user: &str, text: &str) -> ChatMessage {
        ChatMessage::plain(Platform::Kick, user.into(), "#fff".into(), text.into(), vec![])
    }

    fn tracker() -> EmoteTracker {
        EmoteTracker::new(default_settings())
    }

    #[test]
    fn entiende_los_links_de_7tv() {
        let id = "01HKQT8EWR000ABCDEFGHJKMNP";
        assert_eq!(parse_7tv_link(&format!("https://7tv.app/emote-sets/{id}")), Some(("set", id.to_string())));
        assert_eq!(parse_7tv_link(&format!("7tv.app/users/{id}")), Some(("user", id.to_string())));
        assert_eq!(parse_7tv_link(&format!("https://7tv.app/emotes/{id}")), Some(("emote", id.to_string())));
        assert_eq!(parse_7tv_link(id), Some(("set", id.to_string())));
        assert_eq!(parse_7tv_link("hola"), None);
    }

    #[test]
    fn arma_las_urls() {
        assert_eq!(emote_url("1", "//cdn.7tv.app/emote/1"), "https://cdn.7tv.app/emote/1/2x.webp");
        assert_eq!(emote_url("1", ""), "https://cdn.7tv.app/emote/1/2x.webp");
    }

    #[test]
    fn encuentra_los_emotes_del_mensaje() {
        let native = BTreeMap::from([("Kappa".to_string(), "https://twitch/kappa".to_string())]);
        let found = find_emotes("[emote:37:gg] hola pepe Kappa", &library(), Some(&native), true);
        let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["gg", "pepe", "Kappa"]);
        assert_eq!(found[0].1, "https://files.kick.com/emotes/37/fullsize");
        assert_eq!(find_emotes("[emote:37:gg] pepe Kappa", &library(), Some(&native), false).len(), 1);
    }

    #[test]
    fn lee_el_set_de_7tv() {
        let data = json!({ "emotes": [{ "id": "a", "name": "pepe", "data": { "animated": true, "host": { "url": "//cdn/emote/a" } } }, { "id": "b" }] });
        let items = set_emotes(&data);
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].1["url"].as_str(), items[0].1["animated"].as_bool()), (Some("https://cdn/emote/a/2x.webp"), Some(true)));
    }

    #[test]
    fn el_combo_cuenta_usuarios_distintos_y_se_corta() {
        let mut t = tracker();
        for user in ["ana", "ana", "beto"] {
            t.handle_chat(&chat(user, "pepe"), &library(), 0.0);
        }
        assert!(t.take_events().is_empty());
        t.handle_chat(&chat("cami", "pepe"), &library(), 1.0);
        let events = t.take_events();
        assert_eq!((events[0].0, events[0].1["count"].as_i64()), ("emote_combo", Some(3)));
        t.tick(20.0);
        assert_eq!(t.take_events()[0].1["phase"], "end");
    }

    #[test]
    fn llueve_cuando_muchos_lo_usan() {
        let mut t = tracker();
        t.settings["combo_enabled"] = json!(false);
        for user in ["a", "b", "c", "d", "e", "f"] {
            t.handle_chat(&chat(user, "pepe"), &library(), 1.0);
        }
        let events = t.take_events();
        assert_eq!((events.len(), events[0].0), (1, "emote_rain"));
        t.handle_chat(&chat("g", "pepe"), &library(), 2.0);
        assert!(t.take_events().is_empty());
    }

    #[test]
    fn los_emotes_ignorados_no_cuentan() {
        let mut t = tracker();
        t.settings["blocked"] = json!(["PEPE"]);
        t.handle_chat(&chat("ana", "pepe"), &library(), 0.0);
        assert!(t.top(5).is_empty());
    }

    #[test]
    fn la_carga_conserva_lo_guardado_si_falla_todo() {
        let mut l = EmoteLibrary::new(None, None);
        let settings = json!({ "sources": [{ "kind": "set", "id": "x", "enabled": true }] });
        let (generation, jobs) = l.begin(&settings);
        let good = SourceResult { source: jobs[0].clone(), label: Some("Mi set".into()), items: vec![("pepe".into(), json!({ "url": "https://x" }))], error: String::new() };
        let sources = l.finish(generation, vec![good], &settings).unwrap();
        assert_eq!(sources[0]["label"], "Mi set");
        let (generation, jobs) = l.begin(&settings);
        let bad = SourceResult { source: jobs[0].clone(), label: None, items: vec![], error: "sin red".into() };
        l.finish(generation, vec![bad], &settings);
        assert_eq!(l.emotes.len(), 1);

        // Si falla una sola, siguen los suyos junto con los de la que respondió
        let settings = json!({ "sources": [{ "kind": "set", "id": "x", "enabled": true }, { "kind": "set", "id": "y", "enabled": true }] });
        let (generation, jobs) = l.begin(&settings);
        let bad = SourceResult { source: jobs[0].clone(), label: None, items: vec![], error: "sin red".into() };
        let good = SourceResult { source: jobs[1].clone(), label: None, items: vec![("sapo".into(), json!({ "url": "https://y" }))], error: String::new() };
        l.finish(generation, vec![bad, good], &settings);
        assert_eq!(l.emotes.len(), 2);
    }

    #[test]
    fn ignora_las_respuestas_viejas() {
        let mut l = EmoteLibrary::new(None, None);
        let settings = json!({ "sources": [] });
        let (old, _) = l.begin(&settings);
        l.begin(&settings);
        assert!(l.finish(old, vec![], &settings).is_none());
    }
}

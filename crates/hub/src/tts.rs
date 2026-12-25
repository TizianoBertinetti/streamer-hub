//! Reglas del Texto a voz: comandos, permisos, cooldown, filtros y cola. Port de `TtsEngine` de
//! `app/tts.py`. No habla ni toca hilos: `tts_service` le pasa los eventos y ejecuta lo que devuelve.
//!
//! Los ajustes se guardan como JSON (la sección `tts` de hub_settings.json) para tolerar valores
//! viejos o de otro tipo, igual que el diccionario de la app en Python.

use crate::alerts::Alert;
use crate::events::ChatMessage;
use regex::{NoExpand, Regex};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;

const VENDOR_WORDS: [&str; 7] = ["microsoft", "loquendo", "ivona", "scansoft", "cereproc", "acapela", "nuance"];
const MOD_BADGES: [&str; 5] = ["moderator", "mod", "broadcaster", "owner", "streamer"];
const SUB_BADGES: [&str; 5] = ["sub", "subscriber", "founder", "sponsor", "member"];
const PRIVILEGED_BADGES: [&str; 6] = ["broadcaster", "moderator", "mod", "vip", "owner", "streamer"];

pub const NEURAL_PREFIX: &str = "Neural · ";
pub const ONLINE_PREFIX: &str = "En línea · ";

/// Segundos de más que puede tardar un mensaje antes de darlo por trabado.
const JOB_TIMEOUT: f64 = 30.0;
/// Para estimar cuánto puede tardar en leerse (bien lento, para no cortar a nadie).
const CHARS_PER_SECOND: f64 = 8.0;

static URL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(https?://\S+|www\.\S+)").unwrap());
static KICK_EMOTE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[emote:\d+:[^\]]*\]").unwrap());
static SPACES_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// Valores de fábrica (`DEFAULTS["tts"]` de hub_settings.py).
pub fn default_settings() -> Value {
    json!({
        "enabled": true, "default_command": "!tts", "default_voice": "", "output": "",
        "read_username": true, "max_length": 200, "cooldown": 30, "max_queue": 20,
        "permission": "all",
        "platforms": { "kick": true, "tiktok": true, "twitch": true, "youtube": true },
        "kick_reward": "", "banned_words": [], "voices": {}, "blocked_users": [], "user_voices": {},
        "mod_prefix": "!tts", "read_alerts": false,
        "alert_templates": {
            "follow": "{user} ahora sigue en {platform}",
            "sub": "{user} se suscribió en {platform}",
            "resub": "{user} renovó su suscripción por {amount} meses en {platform}",
            "gift": "{user} regaló {amount} suscripciones en {platform}",
            "bits": "{user} envió {amount} bits en {platform}",
            "donation": "{user} donó {amount} en {platform}. {message}",
            "raid": "{user} hizo una raid con {amount} espectadores",
            "other": "{user} envió una alerta en {platform}"
        },
        "replacements": { "xd": "jajá", "gg": "gé gé" },
        "max_per_user": 2
    })
}

/// Los ajustes guardados sobre los de fábrica.
pub fn merge_settings(saved: Option<&Value>) -> Value {
    let mut settings = default_settings();
    if let (Some(base), Some(saved)) = (settings.as_object_mut(), saved.and_then(Value::as_object)) {
        for (key, value) in saved {
            if !value.is_null() {
                base.insert(key.clone(), value.clone());
            }
        }
    }
    settings
}

/// Valida un ajuste que viene de la ventana. `None`: clave desconocida o valor de otro tipo.
pub fn clean_setting(key: &str, value: &Value) -> Option<Value> {
    let int = |min: i64, max: i64| value.as_i64().map(|n| json!(n.clamp(min, max)));
    match key {
        "enabled" | "read_username" | "read_alerts" => value.as_bool().map(Value::Bool),
        "max_length" => int(0, 1000),
        "cooldown" => int(0, 3600),
        "max_queue" => int(1, 200),
        "max_per_user" => int(1, 50),
        "default_command" | "default_voice" | "output" | "kick_reward" => value.as_str().map(|s| json!(s.trim())),
        "mod_prefix" => value.as_str().map(|s| json!(if s.trim().is_empty() { "!tts" } else { s.trim() })),
        "permission" => value.as_str().filter(|p| ["all", "subs", "mods"].contains(p)).map(|p| json!(p)),
        "banned_words" | "blocked_users" => {
            value.as_array().map(|items| json!(items.iter().filter_map(Value::as_str).collect::<Vec<_>>()))
        }
        "platforms" | "alert_templates" | "replacements" => value.is_object().then(|| value.clone()),
        _ => None,
    }
}

/// El comando de una voz: en minúsculas y con su `!`.
pub fn clean_voice_command(text: &str) -> String {
    let command = text.trim().to_lowercase();
    if command.is_empty() || command.starts_with('!') {
        command
    } else {
        format!("!{command}")
    }
}

/// Lista separada por comas.
pub fn split_list(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// Diccionario de pronunciación: un `origen=reemplazo` por línea.
pub fn parse_replacements(text: &str) -> Value {
    let mut map = serde_json::Map::new();
    for line in text.lines() {
        if let Some((from, to)) = line.trim().split_once('=') {
            if !from.trim().is_empty() {
                map.insert(from.trim().to_string(), json!(to.trim()));
            }
        }
    }
    Value::Object(map)
}

pub fn replacements_text(replacements: &Value) -> String {
    let Some(map) = replacements.as_object() else { return String::new() };
    map.iter().map(|(from, to)| format!("{from}={}", to.as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n")
}

/// "Microsoft Helena Desktop - Spanish (Spain)" -> "!helena".
pub fn default_command_for(voice_name: &str) -> String {
    let name = voice_name.strip_prefix(NEURAL_PREFIX).or(voice_name.strip_prefix(ONLINE_PREFIX)).unwrap_or(voice_name);
    let first = name
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .find(|w| !w.is_empty() && !VENDOR_WORDS.contains(&w.to_lowercase().as_str()))
        .unwrap_or(name)
        .to_lowercase();
    let clean: String = first.nfkd().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect();
    format!("!{}", if clean.is_empty() { "voz" } else { &clean })
}

pub fn short_voice_name(voice_name: &str) -> String {
    let before_paren = |s: &str| s.split(" (").next().unwrap_or(s).to_string();
    if let Some(rest) = voice_name.strip_prefix(NEURAL_PREFIX) {
        return format!("{} (neuronal)", before_paren(rest));
    }
    if let Some(rest) = voice_name.strip_prefix(ONLINE_PREFIX) {
        return format!("{} (en línea)", before_paren(rest));
    }
    voice_name
        .split_whitespace()
        .find(|w| !VENDOR_WORDS.contains(&w.to_lowercase().as_str()))
        .unwrap_or(voice_name)
        .to_string()
}

fn badge_strings(badge: &Value) -> Vec<String> {
    match badge {
        Value::Object(o) => ["type", "badge_type", "name", "text"]
            .iter()
            .filter_map(|k| o.get(*k).and_then(Value::as_str))
            .map(str::to_lowercase)
            .collect(),
        Value::String(s) => vec![s.to_lowercase()],
        other => vec![other.to_string().to_lowercase()],
    }
}

fn badge_matches(badges: &[Value], keywords: &[&str]) -> bool {
    badges.iter().flat_map(badge_strings).any(|s| keywords.iter().any(|k| s.contains(k)))
}

pub fn is_mod(badges: &[Value]) -> bool {
    badge_matches(badges, &MOD_BADGES)
}
pub fn is_sub(badges: &[Value]) -> bool {
    badge_matches(badges, &SUB_BADGES)
}
/// Broadcaster, owner, mod o VIP (saltean el cooldown).
pub fn is_privileged(badges: &[Value]) -> bool {
    badge_matches(badges, &PRIVILEGED_BADGES)
}

pub fn has_permission(permission: &str, badges: &[Value]) -> bool {
    match permission.trim().to_lowercase().as_str() {
        "mods" | "solo mods" => is_mod(badges),
        "subs" | "subs_vips_mods" | "solo subs+vips+mods" | "sub_vip_mod" => is_privileged(badges) || is_sub(badges),
        _ => true,
    }
}

/// Busca una palabra entera. El borde solo se pide del lado que termina en letra o número: «c++» también se encuentra.
fn whole_word(word: &str) -> Option<Regex> {
    let edge = |c: Option<char>| if c.is_some_and(|c| c.is_alphanumeric() || c == '_') { r"\b" } else { "" };
    crate::words::cached(&format!("(?i){}{}{}", edge(word.chars().next()), regex::escape(word), edge(word.chars().next_back())))
}

/// Cuatro o más caracteres iguales seguidos quedan en tres (`(.)\1{3,}`: `regex` no tiene
/// referencias hacia atrás).
fn collapse_repeats(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let mut run = 1;
        while chars.peek() == Some(&c) {
            chars.next();
            run += 1;
        }
        // «10000» no es una letra repetida
        let keep = if run > 3 && c != '\n' && !c.is_numeric() { 3 } else { run };
        out.extend(std::iter::repeat_n(c, keep));
    }
    out
}

/// `str.format` de Python para las plantillas de alertas: `{clave}` y `{{`. None si algo no se entiende.
pub fn format_template(template: &str, values: &[(&str, String)]) -> Option<String> {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            '}' => return None,
            '{' => {
                let mut key = String::new();
                loop {
                    match chars.next()? {
                        '}' => break,
                        k => key.push(k),
                    }
                }
                out.push_str(&values.iter().find(|(k, _)| *k == key)?.1);
            }
            other => out.push(other),
        }
    }
    Some(out)
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect(),
        None => String::new(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Su número en la cola: no cambia aunque avance.
    pub id: u64,
    pub user: String,
    pub platform: String,
    pub text: String,
    pub voice: String,
    pub source: &'static str,
}

/// Lo que hay que hablar ahora.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub id: u64,
    pub voice: String,
    pub text: String,
    pub volume: u16,
    pub rate: i32,
    pub output: String,
}

pub struct TtsEngine {
    pub settings: Value,
    pub queue: VecDeque<Item>,
    pub current: Option<Item>,
    pub paused: bool,
    /// Voces instaladas, en el orden en que las informó Windows.
    pub voices: Vec<String>,
    last_use: HashMap<(String, String), Instant>,
    current_job: u64,
    next_job_id: u64,
    last_item_id: u64,
    started: Option<(Instant, usize)>,
    skip_requested: bool,
    logs: Vec<String>,
}

impl TtsEngine {
    pub fn new(settings: Value) -> Self {
        TtsEngine {
            settings,
            queue: VecDeque::new(),
            current: None,
            paused: false,
            voices: Vec::new(),
            last_use: HashMap::new(),
            current_job: 0,
            next_job_id: 1,
            last_item_id: 0,
            started: None,
            skip_requested: false,
            logs: Vec::new(),
        }
    }

    fn get_bool(&self, key: &str, default: bool) -> bool {
        self.settings.get(key).and_then(Value::as_bool).unwrap_or(default)
    }

    fn get_int(&self, key: &str, default: i64) -> i64 {
        match self.settings.get(key) {
            Some(Value::Number(n)) => n.as_i64().or(n.as_f64().map(|f| f as i64)).unwrap_or(default),
            Some(Value::String(s)) => s.trim().parse().unwrap_or(default),
            _ => default,
        }
    }

    fn get_str(&self, key: &str) -> &str {
        self.settings.get(key).and_then(Value::as_str).unwrap_or("")
    }

    fn list(&self, key: &str) -> Vec<String> {
        self.settings
            .get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default()
    }

    fn platform_enabled(&self, platform: &str) -> bool {
        self.settings["platforms"].get(platform).and_then(Value::as_bool).unwrap_or(true)
    }

    fn voice_enabled(&self, name: &str) -> bool {
        self.settings["voices"].get(name).and_then(|v| v.get("enabled")).and_then(Value::as_bool).unwrap_or(true)
    }

    pub fn default_voice(&self) -> String {
        self.get_str("default_voice").to_string()
    }

    fn log(&mut self, line: impl Into<String>) {
        self.logs.push(line.into());
    }

    /// Lo que pasó desde la última vez, para el registro.
    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    /// true si hay que cortar lo que se está leyendo.
    pub fn take_skip(&mut self) -> bool {
        std::mem::take(&mut self.skip_requested)
    }

    /// Windows informó las voces instaladas. Las nuevas se agregan a los ajustes con su comando.
    pub fn set_voices(&mut self, voices: Vec<String>) {
        for name in &voices {
            let exists = self.settings["voices"].get(name).is_some();
            if !exists {
                if let Some(map) = self.settings["voices"].as_object_mut() {
                    let command = default_command_for(name);
                    map.insert(name.clone(), json!({ "enabled": true, "command": command, "volume": 100, "rate": 0 }));
                }
            }
        }
        self.voices = voices;
        if !self.voices.contains(&self.default_voice()) {
            if let Some(first) = self.voices.first().cloned() {
                let saved = self.default_voice();
                if !saved.is_empty() {
                    self.log(format!("△ La voz «{saved}» todavía no está disponible en esta versión: se usa {first}"));
                }
                self.settings["default_voice"] = Value::String(first);
            }
        }
    }

    pub fn is_user_blocked(&self, username: &str) -> bool {
        let name = username.trim().to_lowercase();
        !name.is_empty() && self.list("blocked_users").iter().any(|u| u.trim().to_lowercase() == name)
    }

    // --- Entrada desde el chat ---

    pub fn handle_chat(&mut self, data: &ChatMessage, now: Instant) {
        if !self.get_bool("enabled", true) {
            return;
        }
        let platform = data.platform.key();
        let username = data.username.as_str();
        let message = data.message.trim();

        // 1. Lista negra de usuarios
        if self.is_user_blocked(username) {
            self.log(format!("× Ignorado mensaje de @{username} (usuario bloqueado)"));
            return;
        }

        // 2. Canjes de puntos de Kick con el título configurado
        if data.kind.as_deref() == Some("reward") {
            let reward = self.get_str("kick_reward").trim().to_lowercase();
            let title = data.reward_title.as_deref().unwrap_or("").trim().to_lowercase();
            if !reward.is_empty() && title == reward {
                let text = data.user_input.clone().unwrap_or_default();
                let voice = self.default_voice();
                self.enqueue(username, platform, &text, voice, "canje");
            }
            return;
        }

        if !self.platform_enabled(platform) {
            return;
        }

        // 3. Comandos de moderación por chat (solo mods / streamer)
        if self.handle_mod_command(message, username, &data.badges) {
            return;
        }

        // 4. Comando de voz personalizada (!voz)
        if self.handle_user_voice_command(message, username, platform, &data.badges) {
            return;
        }

        // 5. Comando para hablar
        let Some((voice, text)) = self.match_command(message, username, platform) else { return };

        // 6. Permisos por rol
        if !has_permission(self.get_str("permission"), &data.badges) {
            self.log(format!("× @{username} no tiene permiso para usar el TTS"));
            return;
        }

        // 7. Cooldown (los privilegiados lo saltean)
        let key = (platform.to_string(), username.to_lowercase());
        let cooldown = Duration::from_secs(self.get_int("cooldown", 0).max(0) as u64);
        if let Some(last) = self.last_use.get(&key) {
            let elapsed = now.saturating_duration_since(*last);
            if elapsed < cooldown && !is_privileged(&data.badges) {
                self.log(format!("△ @{username} en cooldown ({}s restantes)", (cooldown - elapsed).as_secs()));
                return;
            }
        }
        if self.enqueue(username, platform, &text, voice, "chat") {
            self.last_use.insert(key, now);
        }
    }

    fn handle_mod_command(&mut self, message: &str, username: &str, badges: &[Value]) -> bool {
        let prefix = match self.get_str("mod_prefix").trim().to_lowercase() {
            p if p.is_empty() => "!tts".to_string(),
            p => p,
        };
        let lower = message.trim().to_lowercase();
        let matches = |action: &str| {
            let cmd = format!("{prefix}{action}");
            lower == cmd || lower.starts_with(&format!("{cmd} "))
        };
        let Some(action) = ["skip", "clear", "pause", "resume"].into_iter().find(|a| matches(a)) else {
            return false;
        };
        if !is_mod(badges) {
            self.log(format!("× @{username} intentó usar comando de moderación sin permisos"));
            return true;
        }
        match action {
            "skip" => {
                self.skip();
                self.log(format!("○ @{username} omitió el mensaje actual vía chat"));
            }
            "clear" => {
                self.clear();
                self.log(format!("○ @{username} vació la cola vía chat"));
            }
            "pause" => {
                self.set_paused(true);
                self.log(format!("○ @{username} pausó el TTS vía chat"));
            }
            _ => {
                self.set_paused(false);
                self.log(format!("○ @{username} reanudó el TTS vía chat"));
            }
        }
        true
    }

    fn handle_user_voice_command(&mut self, message: &str, username: &str, platform: &str, badges: &[Value]) -> bool {
        let trimmed = message.trim();
        let lower = trimmed.to_lowercase();
        if lower != "!voz" && !lower.starts_with("!voz ") {
            return false;
        }
        if !has_permission(self.get_str("permission"), badges) {
            self.log(format!("× @{username} no tiene permiso para usar el TTS"));
            return true;
        }
        let mut enabled: Vec<String> = self.voices.iter().filter(|n| self.voice_enabled(n)).cloned().collect();
        enabled.sort_by_key(|n| short_voice_name(n).to_lowercase());

        let arg: String = trimmed.chars().skip(4).collect();
        let arg = arg.trim();
        let key = format!("{platform}:{}", username.to_lowercase());

        // "!voz" sin argumentos: lista las voces con su número
        if arg.is_empty() {
            if enabled.is_empty() {
                self.log(format!("○ @{username}: no hay voces habilitadas"));
            } else {
                let list: Vec<String> =
                    enabled.iter().enumerate().map(|(i, n)| format!("{}. {}", i + 1, short_voice_name(n))).collect();
                self.log(format!("○ @{username} voces disponibles: {}", list.join(", ")));
            }
            return true;
        }

        // "!voz reset": vuelve a la predeterminada
        if arg.eq_ignore_ascii_case("reset") {
            let removed = self.settings["user_voices"].as_object_mut().and_then(|m| m.remove(&key)).is_some();
            if removed {
                self.log(format!("○ @{username} restableció su voz a la predeterminada"));
            } else {
                self.log(format!("※ @{username} no tenía voz preferida configurada"));
            }
            return true;
        }

        // "!voz <número o nombre parcial>"
        let selected = if arg.chars().all(|c| c.is_ascii_digit()) {
            arg.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| enabled.get(i)).cloned()
        } else {
            let wanted = arg.to_lowercase();
            enabled
                .iter()
                .find(|v| wanted == short_voice_name(v).to_lowercase() || wanted == v.to_lowercase())
                .or_else(|| {
                    enabled.iter().find(|v| short_voice_name(v).to_lowercase().contains(&wanted) || v.to_lowercase().contains(&wanted))
                })
                .cloned()
        };
        match selected {
            Some(voice) => {
                self.log(format!("○ @{username} fijó su voz preferida a {}", short_voice_name(&voice)));
                if !self.settings["user_voices"].is_object() {
                    self.settings["user_voices"] = json!({});
                }
                self.settings["user_voices"][key] = Value::String(voice);
            }
            None => self.log(format!("△ @{username}: voz '{arg}' no encontrada o deshabilitada")),
        }
        true
    }

    /// (voz, texto) si el mensaje es un comando de hablar.
    fn match_command(&self, message: &str, username: &str, platform: &str) -> Option<(String, String)> {
        let lower = message.to_lowercase();
        let after = |cmd: &str| message.chars().skip(cmd.chars().count()).collect::<String>().trim().to_string();
        let is_cmd = |cmd: &str| !cmd.is_empty() && (lower == cmd || lower.starts_with(&format!("{cmd} ")));

        if let Some(voices) = self.settings["voices"].as_object() {
            for (name, cfg) in voices {
                let cmd = cfg.get("command").and_then(Value::as_str).unwrap_or("").trim().to_lowercase();
                let enabled = cfg.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                if enabled && self.voices.contains(name) && is_cmd(&cmd) {
                    return Some((name.clone(), after(&cmd)));
                }
            }
        }
        let cmd = self.get_str("default_command").trim().to_lowercase();
        if !is_cmd(&cmd) {
            return None;
        }
        let key = format!("{platform}:{}", username.to_lowercase());
        let personal = self.settings["user_voices"].get(&key).and_then(Value::as_str);
        let voice = match personal {
            Some(v) if self.voices.iter().any(|n| n == v) && self.voice_enabled(v) => v.to_string(),
            _ => self.default_voice(),
        };
        Some((voice, after(&cmd)))
    }

    /// El texto listo para leer, o el motivo por el que no se lee.
    pub fn clean_text(&self, text: &str) -> Result<String, &'static str> {
        let text = KICK_EMOTE_RE.replace_all(text, " ");
        let text = URL_RE.replace_all(&text, " link ");
        let mut text = collapse_repeats(&text);

        // Diccionario de pronunciación (palabra completa)
        if let Some(replacements) = self.settings["replacements"].as_object() {
            for (original, replacement) in replacements {
                let original = original.trim();
                let Some(replacement) = replacement.as_str() else { continue };
                if original.is_empty() {
                    continue;
                }
                if let Some(re) = whole_word(original) {
                    text = re.replace_all(&text, NoExpand(replacement)).into_owned();
                }
            }
        }

        let text = SPACES_RE.replace_all(&text, " ").trim().to_string();
        let lower = text.to_lowercase();
        for word in self.list("banned_words") {
            let word = word.trim().to_lowercase();
            if word.is_empty() {
                continue;
            }
            if whole_word(&word).is_some_and(|re| re.is_match(&lower)) {
                return Err("palabra prohibida");
            }
        }
        if text.is_empty() {
            return Err("mensaje vacío");
        }
        let max_len = self.get_int("max_length", 200);
        if max_len > 0 && text.chars().count() > max_len as usize {
            let cut: String = text.chars().take(max_len as usize).collect();
            let shorter = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
            return Ok(if shorter.is_empty() { cut.clone() } else { shorter.to_string() });
        }
        Ok(text)
    }

    fn enqueue(&mut self, username: &str, platform: &str, text: &str, voice: String, source: &'static str) -> bool {
        let text = match self.clean_text(text) {
            Ok(t) => t,
            Err(reason) => {
                self.log(format!("○ Filtrado mensaje de @{username} ({reason})"));
                return false;
            }
        };
        if self.queue.len() as i64 >= self.get_int("max_queue", 20) {
            self.log(format!("× Cola llena, descartado mensaje de @{username}"));
            return false;
        }
        let max_user = self.get_int("max_per_user", 2);
        if max_user > 0 && !username.is_empty() {
            let count = self.queue.iter().filter(|i| i.user.eq_ignore_ascii_case(username)).count() as i64;
            if count >= max_user {
                self.log(format!("× Límite de mensajes en cola alcanzado para @{username} ({count}/{max_user})"));
                return false;
            }
        }
        let voice = if self.voices.contains(&voice) { voice } else { self.default_voice() };
        self.log(format!("○ @{username} ({source}, {}): {text}", short_voice_name(&voice)));
        self.last_item_id += 1;
        self.queue.push_back(Item { id: self.last_item_id, user: username.into(), platform: platform.into(), text, voice, source });
        true
    }

    pub fn handle_alert(&mut self, data: &Alert) {
        if !self.get_bool("enabled", true) || !self.get_bool("read_alerts", false) {
            return;
        }
        let platform = data.platform.to_lowercase();
        if !platform.is_empty() && !self.platform_enabled(&platform) {
            return;
        }
        let username = match data.username.trim() {
            "" => "Alguien".to_string(),
            u => u.to_string(),
        };
        if self.is_user_blocked(&username) {
            return;
        }
        let templates = &self.settings["alert_templates"];
        let pick = |key: &str| templates.get(key).and_then(Value::as_str).filter(|t| !t.is_empty());
        let template = pick(&data.kind.to_lowercase())
            .or_else(|| pick("other"))
            .unwrap_or("{user} envió una alerta en {platform}")
            .to_string();
        let shown_platform = capitalize(&platform);
        let amount = if data.amount_text.is_empty() { data.amount.to_string() } else { data.amount_text.clone() };
        let values = [
            ("user", username.clone()),
            ("amount", amount),
            ("platform", shown_platform.clone()),
            ("title", data.title.trim().to_string()),
            ("message", data.message.trim().to_string()),
        ];
        let text = format_template(&template, &values)
            .map(|t| t.trim().to_string())
            .unwrap_or_else(|| format!("{username} envió una alerta en {shown_platform}"));
        let voice = self.default_voice();
        self.enqueue(&username, &platform, &text, voice, "alerta");
    }

    /// Prueba desde la ventana: va primera en la cola y sin filtros de chat.
    pub fn speak_test(&mut self, voice: String, text: String) {
        self.last_item_id += 1;
        self.queue.push_front(Item { id: self.last_item_id, user: String::new(), platform: String::new(), text, voice, source: "prueba" });
    }

    // --- Control de la cola ---

    pub fn skip(&mut self) {
        if self.current.is_some() {
            self.skip_requested = true;
        }
    }

    pub fn remove(&mut self, id: u64) {
        let index = self.queue.iter().position(|i| i.id == id);
        if let Some(item) = index.and_then(|i| self.queue.remove(i)) {
            let who = if item.user.is_empty() { "prueba" } else { item.user.as_str() };
            self.log(format!("○ Eliminado de la cola: @{who}"));
        }
    }

    pub fn clear(&mut self) {
        self.queue.clear();
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.log(if paused { "○ TTS en pausa" } else { "○ TTS reanudado" });
    }

    /// El próximo mensaje a leer, si no se está leyendo otro.
    pub fn next_job(&mut self, now: Instant) -> Option<Job> {
        if self.paused || self.current.is_some() || self.voices.is_empty() {
            return None;
        }
        let mut item = self.queue.pop_front()?;
        if !self.voices.contains(&item.voice) {
            item.voice = self.voices.first()?.clone();
        }
        let cfg = &self.settings["voices"][&item.voice];
        let volume = cfg.get("volume").and_then(Value::as_i64).unwrap_or(100).clamp(0, 100) as u16;
        let rate = cfg.get("rate").and_then(Value::as_i64).unwrap_or(0).clamp(-10, 10) as i32;
        let mut text = item.text.clone();
        if self.get_bool("read_username", true) && !item.user.is_empty() && item.source != "alerta" {
            text = format!("{} dice: {text}", item.user);
        }
        let id = self.next_job_id;
        self.next_job_id += 1;
        self.current_job = id;
        self.started = Some((now, text.chars().count()));
        let job = Job { id, voice: item.voice.clone(), text, volume, rate, output: self.get_str("output").to_string() };
        self.current = Some(item);
        Some(job)
    }

    /// Terminó de leerse el mensaje `id` (los avisos de mensajes viejos se ignoran).
    pub fn job_finished(&mut self, id: u64, ok: bool, error: &str) {
        if id != self.current_job {
            return;
        }
        self.started = None;
        let Some(item) = self.current.take() else { return };
        let who = if item.user.is_empty() { "prueba" } else { item.user.as_str() };
        let line = if ok {
            format!("○ Leído: @{who}")
        } else if error == "omitido" {
            format!("○ Omitido: @{who}")
        } else {
            format!("× Error leyendo mensaje de @{who}: {error}")
        };
        self.log(line);
    }

    /// Segundos que puede tardar un mensaje antes de darlo por trabado.
    pub fn job_limit(chars: usize) -> Duration {
        Duration::from_secs_f64(JOB_TIMEOUT + chars as f64 / CHARS_PER_SECOND)
    }

    /// Si la voz se trabó, libera la cola para que no quede parada. Devuelve true si cortó algo.
    pub fn check_stuck(&mut self, now: Instant) -> bool {
        let Some((started, chars)) = self.started else { return false };
        if now.saturating_duration_since(started) <= Self::job_limit(chars) {
            return false;
        }
        let voice = self.current.as_ref().map(|i| short_voice_name(&i.voice)).unwrap_or_default();
        self.log(format!("△ La voz {voice} se trabó: se omite el mensaje"));
        self.job_finished(self.current_job, false, "trabado");
        true
    }

    pub fn describe(item: &Item) -> String {
        let platform = if item.platform.is_empty() { String::new() } else { format!("[{}] ", item.platform.to_uppercase()) };
        let user = if item.user.is_empty() { "(prueba)".to_string() } else { format!("@{}", item.user) };
        format!("{platform}{user} ({}): {}", short_voice_name(&item.voice), item.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::{format as alert_format, AlertInput};
    use crate::events::Platform;

    #[test]
    fn los_ajustes_se_validan_antes_de_guardarse() {
        assert_eq!(clean_setting("max_queue", &json!(0)), Some(json!(1)));
        assert_eq!(clean_setting("max_length", &json!(5000)), Some(json!(1000)));
        assert_eq!(clean_setting("cooldown", &json!("mucho")), None);
        assert_eq!(clean_setting("mod_prefix", &json!("  ")), Some(json!("!tts")));
        assert_eq!(clean_setting("permission", &json!("todos")), None);
        assert_eq!(clean_setting("permission", &json!("subs")), Some(json!("subs")));
        assert_eq!(clean_setting("voices", &json!({})), None);
        assert_eq!(clean_setting("banned_words", &json!(["a", 1, "b"])), Some(json!(["a", "b"])));
    }

    #[test]
    fn comandos_listas_y_diccionario_como_en_python() {
        assert_eq!(clean_voice_command(" Helena "), "!helena");
        assert_eq!(clean_voice_command("!ZIRA"), "!zira");
        assert_eq!(clean_voice_command("  "), "");
        assert_eq!(split_list(" uno, ,dos ,"), vec!["uno", "dos"]);
        let dictionary = parse_replacements("xd = jajá\nsin igual\n=nada\ngg=gé gé");
        assert_eq!(dictionary, json!({ "xd": "jajá", "gg": "gé gé" }));
        assert_eq!(parse_replacements(&replacements_text(&dictionary)), dictionary);
    }

    const HELENA: &str = "Microsoft Helena Desktop - Spanish (Spain)";
    const SABINA: &str = "Microsoft Sabina Desktop - Spanish (Mexico)";
    const ZIRA: &str = "Microsoft Zira Desktop - English (United States)";

    fn engine() -> TtsEngine {
        let mut settings = default_settings();
        settings["default_voice"] = json!(HELENA);
        settings["voices"] = json!({
            HELENA: { "enabled": true, "command": "!helena", "volume": 100, "rate": 0 },
            SABINA: { "enabled": true, "command": "!sabina", "volume": 80, "rate": 2 },
            ZIRA: { "enabled": false, "command": "!zira", "volume": 100, "rate": 0 }
        });
        let mut e = TtsEngine::new(settings);
        e.voices = vec![HELENA.into(), SABINA.into(), ZIRA.into()];
        e
    }

    fn msg(platform: Platform, user: &str, text: &str, badges: Value) -> ChatMessage {
        ChatMessage::plain(platform, user.into(), "#fff".into(), text.into(), badges.as_array().cloned().unwrap_or_default())
    }

    fn logged(e: &mut TtsEngine, needle: &str) -> bool {
        e.take_logs().iter().any(|l| l.contains(needle))
    }

    #[test]
    fn nombres_y_comandos_de_voces() {
        assert_eq!(default_command_for(HELENA), "!helena");
        assert_eq!(default_command_for("En línea · Tomás (Argentina)"), "!tomas");
        assert_eq!(default_command_for("Neural · Daniela (Argentina)"), "!daniela");
        assert_eq!(short_voice_name(HELENA), "Helena");
        assert_eq!(short_voice_name("Neural · Daniela (Argentina)"), "Daniela (neuronal)");
        assert_eq!(short_voice_name("En línea · Tomás (Argentina)"), "Tomás (en línea)");
    }

    #[test]
    fn roles_y_permisos() {
        let now = Instant::now();
        let mut e = engine();
        e.handle_chat(&msg(Platform::Kick, "pepe", "!tts hola", json!([])), now);
        assert_eq!(e.queue[0].user, "pepe");

        e.settings["permission"] = json!("subs");
        e.queue.clear();
        e.handle_chat(&msg(Platform::Twitch, "viewer", "!tts hola", json!([])), now);
        assert!(e.queue.is_empty());
        assert!(logged(&mut e, "no tiene permiso"));
        for (i, (platform, badge)) in [
            (Platform::Twitch, json!([{ "type": "subscriber_twitch" }])),
            (Platform::Twitch, json!([{ "type": "vip_twitch" }])),
            (Platform::Kick, json!([{ "badge_type": "subscriber" }])),
            (Platform::Youtube, json!([{ "type": "moderator_youtube" }])),
            (Platform::Tiktok, json!([{ "type": "subscriber_tiktok" }])),
        ]
        .into_iter()
        .enumerate()
        {
            e.handle_chat(&msg(platform, &format!("u{i}"), "!tts hola", badge), now);
            assert_eq!(e.queue.len(), i + 1);
        }

        e.settings["permission"] = json!("mods");
        e.queue.clear();
        e.handle_chat(&msg(Platform::Twitch, "sub_nuevo", "!tts hola", json!([{ "type": "subscriber_twitch" }])), now);
        assert!(e.queue.is_empty());
        e.handle_chat(&msg(Platform::Youtube, "mod_nuevo", "!tts hola", json!([{ "type": "moderator_youtube" }])), now);
        e.handle_chat(&msg(Platform::Twitch, "streamer", "!tts hola", json!([{ "type": "broadcaster_twitch" }])), now);
        assert_eq!(e.queue.len(), 2);

        assert!(has_permission("all", &[]));
        assert!(!has_permission("mods", &[]));
        assert!(has_permission("mods", &[json!({ "type": "moderator" })]));
    }

    #[test]
    fn privilegiados_saltean_el_cooldown() {
        let now = Instant::now();
        let mut e = engine();
        e.handle_chat(&msg(Platform::Kick, "viewer", "!tts primero", json!([])), now);
        e.handle_chat(&msg(Platform::Kick, "viewer", "!tts segundo", json!([])), now);
        assert_eq!(e.queue.len(), 1);
        assert!(logged(&mut e, "en cooldown"));
        let badge = json!([{ "type": "moderator" }]);
        e.handle_chat(&msg(Platform::Kick, "el_mod", "!tts primero", badge.clone()), now);
        e.handle_chat(&msg(Platform::Kick, "el_mod", "!tts segundo", badge), now);
        assert_eq!(e.queue.len(), 3);
        // Pasado el cooldown vuelve a poder
        e.handle_chat(&msg(Platform::Kick, "viewer", "!tts tercero", json!([])), now + Duration::from_secs(31));
        assert_eq!(e.queue.len(), 4);
    }

    #[test]
    fn lista_negra_de_usuarios() {
        let now = Instant::now();
        let mut e = engine();
        e.settings["blocked_users"] = json!(["spammer", "TrollUser"]);
        e.handle_chat(&msg(Platform::Twitch, "SpAmMeR", "!tts spam", json!([])), now);
        assert!(logged(&mut e, "usuario bloqueado"));
        e.handle_chat(&msg(Platform::Kick, "trolluser", "!tts troll", json!([])), now);
        e.settings["kick_reward"] = json!("voz de loquendo");
        let mut reward = msg(Platform::Kick, "Spammer", "", json!([]));
        reward.kind = Some("reward".into());
        reward.reward_title = Some("voz de loquendo".into());
        reward.user_input = Some("texto canje".into());
        e.handle_chat(&reward, now);
        assert!(e.queue.is_empty());
        e.handle_chat(&msg(Platform::Twitch, "amigo", "!tts hola", json!([])), now);
        assert_eq!(e.queue.len(), 1);
    }

    #[test]
    fn canje_con_el_titulo_configurado() {
        let now = Instant::now();
        let mut e = engine();
        e.settings["kick_reward"] = json!("Leé mi mensaje");
        let mut reward = msg(Platform::Kick, "ana", "", json!([]));
        reward.kind = Some("reward".into());
        reward.reward_title = Some(" leé mi mensaje ".into());
        reward.user_input = Some("hola a todos".into());
        e.handle_chat(&reward, now);
        assert_eq!((e.queue[0].text.as_str(), e.queue[0].source), ("hola a todos", "canje"));
    }

    #[test]
    fn voz_personal() {
        let now = Instant::now();
        let mut e = engine();
        e.handle_chat(&msg(Platform::Twitch, "user1", "!voz", json!([])), now);
        assert!(e.queue.is_empty());
        assert!(logged(&mut e, "voces disponibles"));

        e.handle_chat(&msg(Platform::Twitch, "user1", "!voz sabina", json!([])), now);
        assert_eq!(e.settings["user_voices"]["twitch:user1"], SABINA);
        assert!(logged(&mut e, "fijó su voz preferida"));

        e.handle_chat(&msg(Platform::Twitch, "user1", "!tts hola sabina", json!([])), now);
        assert_eq!(e.queue[0].voice, SABINA);
        e.handle_chat(&msg(Platform::Twitch, "user2", "!tts hola default", json!([])), now);
        assert_eq!(e.queue[1].voice, HELENA);

        e.handle_chat(&msg(Platform::Kick, "user3", "!voz 1", json!([])), now);
        assert!(e.settings["user_voices"].get("kick:user3").is_some());

        e.handle_chat(&msg(Platform::Twitch, "user4", "!voz zira", json!([])), now);
        assert!(e.settings["user_voices"].get("twitch:user4").is_none());
        assert!(logged(&mut e, "no encontrada o deshabilitada"));

        e.handle_chat(&msg(Platform::Twitch, "user1", "!voz reset", json!([])), now);
        assert!(e.settings["user_voices"].get("twitch:user1").is_none());
        assert!(logged(&mut e, "restableció su voz"));
    }

    #[test]
    fn comando_propio_de_cada_voz() {
        let now = Instant::now();
        let mut e = engine();
        e.handle_chat(&msg(Platform::Kick, "ana", "!SABINA Hola Mundo", json!([])), now);
        assert_eq!((e.queue[0].voice.as_str(), e.queue[0].text.as_str()), (SABINA, "Hola Mundo"));
        // Deshabilitada: no responde a su comando
        e.handle_chat(&msg(Platform::Kick, "beto", "!zira hello", json!([])), now);
        // Sin comando no se lee
        e.handle_chat(&msg(Platform::Kick, "caro", "hola che", json!([])), now);
        e.handle_chat(&msg(Platform::Kick, "dani", "!ttsalgo", json!([])), now);
        assert_eq!(e.queue.len(), 1);
    }

    #[test]
    fn comandos_de_moderacion() {
        let now = Instant::now();
        let mut e = engine();
        let m = json!([{ "type": "moderator_twitch" }]);
        e.speak_test(HELENA.into(), "hola".into());
        e.next_job(now).unwrap();

        e.handle_chat(&msg(Platform::Twitch, "viewer", "!ttsskip", json!([])), now);
        assert!(!e.take_skip());
        assert!(logged(&mut e, "sin permisos"));

        e.handle_chat(&msg(Platform::Twitch, "mod1", "!ttsskip", m.clone()), now);
        assert!(e.take_skip());
        assert!(logged(&mut e, "omitió el mensaje"));

        e.queue.push_back(Item { id: 0, user: "x".into(), platform: "kick".into(), text: "t".into(), voice: HELENA.into(), source: "chat" });
        e.handle_chat(&msg(Platform::Twitch, "mod1", "!ttsclear", m.clone()), now);
        assert!(e.queue.is_empty());

        e.handle_chat(&msg(Platform::Twitch, "mod1", "!ttspause", m.clone()), now);
        assert!(e.paused);
        e.handle_chat(&msg(Platform::Twitch, "mod1", "!ttsresume", m.clone()), now);
        assert!(!e.paused);

        e.settings["mod_prefix"] = json!("!bot");
        e.handle_chat(&msg(Platform::Twitch, "mod1", "!botskip", m), now);
        assert!(e.take_skip());
    }

    #[test]
    fn diccionario_de_pronunciacion() {
        let e = engine();
        assert_eq!(e.clean_text("hola xd que buena partida gg").unwrap(), "hola jajá que buena partida gé gé");
        assert_eq!(e.clean_text("XD partidazo GG").unwrap(), "jajá partidazo gé gé");
        assert_eq!(e.clean_text("estudio en oxford").unwrap(), "estudio en oxford");
    }

    #[test]
    fn limpieza_de_emotes_links_repeticiones_y_largo() {
        let mut e = engine();
        assert_eq!(e.clean_text("hola [emote:37226:KEKW] che").unwrap(), "hola che");
        assert_eq!(e.clean_text("mirá https://kick.com/abc y www.algo.com fin").unwrap(), "mirá link y link fin");
        assert_eq!(e.clean_text("JAJAJAJA holaaaaaa ññññññ").unwrap(), "JAJAJAJA holaaa ñññ");
        assert_eq!(e.clean_text("[emote:1:A]"), Err("mensaje vacío"));
        assert_eq!(e.clean_text("junté 10000 puntos").unwrap(), "junté 10000 puntos");
        e.settings["replacements"] = json!({ "c++": "ce más más" });
        assert_eq!(e.clean_text("uso C++ siempre").unwrap(), "uso ce más más siempre");
        e.settings["banned_words"] = json!(["feo"]);
        assert_eq!(e.clean_text("sos FEO vos"), Err("palabra prohibida"));
        assert!(e.clean_text("feote no es la palabra").is_ok());
        e.settings["max_length"] = json!(10);
        assert_eq!(e.clean_text("uno dos tres cuatro").unwrap(), "uno dos");
        assert_eq!(e.clean_text("abcdefghijklmnop").unwrap(), "abcdefghij");
    }

    #[test]
    fn limite_por_usuario_y_cola_llena() {
        let now = Instant::now();
        let mut e = engine();
        e.settings["cooldown"] = json!(0);
        for text in ["!tts uno", "!tts dos"] {
            e.handle_chat(&msg(Platform::Kick, "pesado", text, json!([])), now);
        }
        assert_eq!(e.queue.len(), 2);
        e.handle_chat(&msg(Platform::Kick, "pesado", "!tts tres", json!([])), now);
        assert_eq!(e.queue.len(), 2);
        assert!(logged(&mut e, "Límite de mensajes en cola"));
        e.handle_chat(&msg(Platform::Kick, "otro", "!tts hola", json!([])), now);
        assert_eq!(e.queue.len(), 3);
        e.settings["max_queue"] = json!(3);
        e.handle_chat(&msg(Platform::Kick, "tarde", "!tts hola", json!([])), now);
        assert_eq!(e.queue.len(), 3);
        assert!(logged(&mut e, "Cola llena"));
    }

    fn alert(kind: &'static str, user: &str) -> Alert {
        alert_format(AlertInput { kind, platform: "twitch", username: user.into(), amount: Some(1.0), ..Default::default() })
    }

    #[test]
    fn leer_alertas() {
        let mut e = engine();
        e.settings["read_alerts"] = json!(true);
        e.settings["alert_templates"] = json!({
            "sub": "{user} se suscribió a {platform}",
            "gift": "{user} regaló {amount} suscripciones en {platform}"
        });
        e.handle_alert(&alert("sub", "SuperViewer"));
        assert_eq!((e.queue[0].text.as_str(), e.queue[0].source), ("SuperViewer se suscribió a Twitch", "alerta"));

        e.settings["read_alerts"] = json!(false);
        e.handle_alert(&alert("sub", "SuperViewer"));
        assert_eq!(e.queue.len(), 1);

        e.settings["read_alerts"] = json!(true);
        e.settings["banned_words"] = json!(["prohibido"]);
        e.handle_alert(&alert("sub", "prohibido"));
        assert_eq!(e.queue.len(), 1);

        e.settings["blocked_users"] = json!(["bloqueado"]);
        e.handle_alert(&alert("sub", "bloqueado"));
        assert_eq!(e.queue.len(), 1);

        // Una plantilla rota no deja la alerta sin leer
        e.settings["alert_templates"] = json!({ "sub": "{user} {desconocido}" });
        e.handle_alert(&alert("sub", "Otro"));
        assert_eq!(e.queue[1].text, "Otro envió una alerta en Twitch");
    }

    #[test]
    fn plantillas_como_str_format() {
        let v = [("user", "Ana".to_string())];
        assert_eq!(format_template("{user} y {{llaves}}", &v).as_deref(), Some("Ana y {llaves}"));
        assert_eq!(format_template("{otro}", &v), None);
        assert_eq!(format_template("{user", &v), None);
        assert_eq!(format_template("user}", &v), None);
    }

    #[test]
    fn un_mensaje_por_vez_con_nombre_volumen_y_velocidad() {
        let now = Instant::now();
        let mut e = engine();
        e.handle_chat(&msg(Platform::Kick, "ana", "!sabina hola", json!([])), now);
        e.handle_chat(&msg(Platform::Kick, "beto", "!tts chau", json!([])), now);
        let job = e.next_job(now).unwrap();
        assert_eq!((job.text.as_str(), job.volume, job.rate), ("ana dice: hola", 80, 2));
        assert!(e.next_job(now).is_none(), "no se pisa con el que se está leyendo");
        e.job_finished(job.id + 50, true, "");
        assert!(e.current.is_some(), "un aviso viejo no libera la cola");
        e.job_finished(job.id, true, "");
        assert_eq!(e.next_job(now).unwrap().text, "beto dice: chau");
    }

    #[test]
    fn pausa_prueba_primero_y_voz_que_no_esta() {
        let now = Instant::now();
        let mut e = engine();
        e.handle_chat(&msg(Platform::Kick, "ana", "!tts hola", json!([])), now);
        e.speak_test("En línea · Tomás (Argentina)".into(), "probando".into());
        e.set_paused(true);
        assert!(e.next_job(now).is_none());
        e.set_paused(false);
        let job = e.next_job(now).unwrap();
        assert_eq!((job.text.as_str(), job.voice.as_str()), ("probando", HELENA));
    }

    #[test]
    fn una_voz_trabada_no_para_la_cola() {
        let now = Instant::now();
        let mut e = engine();
        e.handle_chat(&msg(Platform::Kick, "ana", "!tts hola", json!([])), now);
        e.handle_chat(&msg(Platform::Kick, "beto", "!tts chau", json!([])), now);
        e.next_job(now).unwrap();
        assert!(!e.check_stuck(now + Duration::from_secs(10)));
        assert!(e.check_stuck(now + Duration::from_secs(40)));
        assert!(logged(&mut e, "se trabó"));
        assert_eq!(e.next_job(now + Duration::from_secs(40)).unwrap().text, "beto dice: chau");
    }

    #[test]
    fn voces_nuevas_y_predeterminada_que_no_existe() {
        let mut e = TtsEngine::new(merge_settings(Some(&json!({ "default_voice": "Neural · Daniela (Argentina)", "cooldown": 5 }))));
        assert_eq!(e.settings["cooldown"], 5);
        assert_eq!(e.settings["max_per_user"], 2);
        e.set_voices(vec![HELENA.into()]);
        assert_eq!(e.default_voice(), HELENA);
        assert_eq!(e.settings["voices"][HELENA]["command"], "!helena");
        assert!(logged(&mut e, "todavía no está disponible"));
    }
}

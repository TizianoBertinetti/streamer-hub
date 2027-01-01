//! Clipper: encuentra los mejores momentos de un directo de Kick y los corta en clips
//! (`app/clipper.py` y `app/clip_library.py`). El motor no toca la red ni ffmpeg: deja lo que hay que
//! hacer en `take_orders` y `clip_sources` lo ejecuta.

use crate::alerts::Alert;
use crate::events::ChatMessage;
use crate::summary::local_time;
use crate::tts::{is_mod, is_sub};
use rand::RngCore as _;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

/// Cuánto más que su propio azar tiene que subir el chat: unas veces la raíz de lo normal. Con pocos mensajes,
/// duplicar lo normal pasa de casualidad. En vivo no se pide en un canal chico (ahí
/// ya frena la cantidad de gente, y se perdían momentos). Medido en `clip_bench.rs`.
pub(crate) const SIGNIFICANCE: f64 = 4.0;

pub const REACTION: f64 = 2.0;
const MAX_CLIP: f64 = 120.0;
const INDEX: &str = "clips.json";
const EXPORTS: &str = "exportados";
pub const OWN: &str = "obs";
pub const SENSITIVITIES: [(&str, &str); 3] = [("baja", "Baja"), ("normal", "Normal"), ("alta", "Alta")];
pub const REASONS: [(&str, &str); 11] = [("chat", "Pico de chat"), ("echo", "Todos lo mismo"), ("people", "Clips de la gente"), ("voice", "Pico en la voz"), ("talk", "Lo que se dijo"), ("manual", "A mano"), ("command", "!clip"), ("gift", "Regalo de subs"), ("donation", "Donación"), ("raid", "Raid"), ("vod", "VOD")];

pub fn default_settings() -> Value {
    json!({
        "folder": "", "channels": [], "quality": "best", "buffer": 150, "duration": 45, "after": 10, "auto": true, "voice": true, "talk": true, "learn": true, "vod_count": "auto", "web_ok": false, "sensitivity": "normal", "echo": true, "people_clips": true, "cooldown": 45, "keep_days": 0,
        "own": { "enabled": false, "delay": 5, "command": "!clip", "permission": "mods", "cooldown": 30, "alerts": true, "min_gift": 5, "min_donation": 0, "raid": true, "delete_replay": true },
        "regions": {}, "editor": { "layout": "cam_top", "quality": "alta", "norm": true, "fade": false, "subs": true, "style": "karaoke", "upper": false, "model": "small", "language": "es", "words": "4", "color": "amarillo", "font": "Arial Black", "pop": false, "auto": true, "censor": false, "bad_words": crate::clip_censor::DEFAULT },
        "brand": { "logo": "", "logo_on": true, "logo_x": 0.86, "logo_y": 0.07, "logo_size": 0.18, "logo_opacity": 0.9, "outro": false, "outro_seconds": 2.5, "outro_title": "", "outro_lines": [] },
        "youtube": { "privacy": "private", "description": "", "shorts_tag": true }
    })
}

/// Qué parte de los que están escribiendo tiene que reaccionar junta. En un canal de cuatro personas,
/// dos riéndose a la vez es un momento; en uno de cien hacen falta cinco.
const REACTING: f64 = 0.35;

/// Cuántas personas hacen falta con `active` escribiendo en el canal, sin pasar de `most`.
pub fn people_needed(active: usize, most: usize) -> usize {
    ((active as f64 * REACTING).ceil() as usize).clamp(2.min(most), most)
}

/// El eco: cuántas personas distintas (en un canal grande y en uno chico), en cuántos segundos, y cuánto esperar para buscar otro.
const ECHO_MIN_PEOPLE: usize = 6;
const ECHO_SMALL: usize = 3;
const ECHO_WINDOW: f64 = 12.0;
const ECHO_COOLDOWN: f64 = 60.0;
/// Qué parte de los que están escribiendo tiene que poner lo mismo.
const ECHO_SHARE: f64 = 0.3;

pub fn thresholds(sensitivity: &str) -> (f64, f64, usize) {
    match sensitivity {
        "baja" => (3.2, 10.0, 6),
        "alta" => (1.9, 5.0, 3),
        _ => (2.5, 7.0, 5),
    }
}


/// Cuánto pesa un mensaje para el pico: risas, «clip» o gritos pesan más que un saludo.
pub fn message_weight(text: &str) -> f64 {
    use crate::chat_mood::{asks_clip, is_hype, is_laugh};
    let text = text.trim();
    if text.is_empty() || text.starts_with('!') {
        return 0.0;
    }
    let mut weight = 1.0;
    if is_laugh(text) {
        weight += 1.0;
    }
    if is_hype(text) {
        weight += 0.5;
    }
    if asks_clip(text) {
        weight += 2.0;
    }
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() >= 4 && letters.iter().filter(|c| c.is_uppercase()).count() as f64 / letters.len() as f64 > 0.7 {
        weight += 0.5;
    }
    f64::min(weight, 3.5)
}

/// Los que escriben solos en cualquier chat.
const BOTS: [&str; 14] = ["nightbot", "streamelements", "streamlabs", "moobot", "fossabot", "wizebot", "botrix", "kicklet", "kickbot", "sery_bot", "soundalerts", "phantombot", "deepbot", "restreambot"];
/// Con cuántas palabras un mensaje igual al de otro ya es copiar y pegar, no una reacción.
const COPIED_WORDS: usize = 5;
/// Segundos de chat que se guardan en vivo: alcanzan para el clip más largo con su espera.
const CHAT_KEEP: f64 = 240.0;
const CHAT_KEEP_MAX: usize = 6000;

/// Lo que no dice nada de lo que pasa: bots, comandos, votos y números sueltos, y los carteles de un raid.
pub fn is_noise(user: &str, text: &str) -> bool {
    let text = text.trim();
    BOTS.iter().any(|bot| user.eq_ignore_ascii_case(bot))
        || text.starts_with('!')
        || (!text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c.is_whitespace()))
        || text.split(|c: char| !c.is_alphanumeric()).any(|w| w.eq_ignore_ascii_case("raid"))
}

fn is_greeting(text: &str) -> bool {
    let first = text.split(|c: char| !c.is_alphabetic()).find(|w| !w.is_empty()).unwrap_or("").to_lowercase();
    ["hola", "holi", "holaa", "buenas", "buenos", "hello", "hey", "saludos", "chau", "adios", "adiós", "bye"].iter().any(|g| first == *g) || (first.starts_with("hola") && first.chars().skip(4).all(|c| c == 'a'))
}

/// Lo que cuenta cada mensaje de un rato, según lo que ya se escribió en ese rato.
#[derive(Default)]
pub struct Crowd {
    /// Cuántos mensajes lleva cada uno: los saludos van aparte, así no le quitan peso a su reacción.
    said: HashMap<(String, bool), usize>,
    copies: HashMap<String, usize>,
}

/// El mensaje que, repetido por otro, ya es copiar y pegar.
fn copy_of(text: &str) -> Option<String> {
    (text.split_whitespace().count() >= COPIED_WORDS).then(|| text.trim().to_lowercase())
}

impl Crowd {
    /// `(peso, si la persona cuenta como alguien reaccionando)`.
    pub fn count(&mut self, user: &str, text: &str) -> (f64, bool) {
        if is_noise(user, text) {
            return (0.0, false);
        }
        let greeting = is_greeting(text);
        // El primer mensaje de cada uno vale entero; el segundo, la mitad; insistir no suma
        let times = self.said.entry((user.to_lowercase(), greeting)).or_insert(0);
        *times += 1;
        let share = match *times {
            1 => 1.0,
            2 => 0.5,
            _ => 0.0,
        };
        if let Some(copy) = copy_of(text) {
            let seen = self.copies.entry(copy).or_insert(0);
            *seen += 1;
            if *seen > 1 {
                return (0.0, false);
            }
        }
        if greeting {
            return (0.25 * share, false);
        }
        (message_weight(text) * share, share > 0.0)
    }

    /// Un mensaje que ya quedó fuera del rato que se mira.
    pub fn forget(&mut self, user: &str, text: &str) {
        if is_noise(user, text) {
            return;
        }
        let key = (user.to_lowercase(), is_greeting(text));
        if let Some(times) = self.said.get_mut(&key) {
            *times -= 1;
            if *times == 0 {
                self.said.remove(&key);
            }
        }
        if let Some(copy) = copy_of(text) {
            if let Some(seen) = self.copies.get_mut(&copy) {
                *seen -= 1;
                if *seen == 0 {
                    self.copies.remove(&copy);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spike {
    pub start: f64,
    pub peak: f64,
    pub score: f64,
}

/// Detecta picos de chat comparando los últimos segundos con el ritmo normal del canal.
pub struct ChatDetector {
    pub sensitivity: String,
    pub cooldown: f64,
    buckets: HashMap<i64, f64>,
    users: HashMap<i64, HashSet<String>>,
    /// Quién escribió en los últimos minutos y cuándo: dice qué tan grande es el chat.
    active: HashMap<String, f64>,
    /// Lo escrito en la ventana de ahora, para no contar dos veces a quien insiste.
    said: VecDeque<(f64, String, String)>,
    crowd: Crowd,
    first: Option<f64>,
    pub baseline: Option<f64>,
    pub ratio: f64,
    spike: Option<(f64, f64, f64)>,
    quiet_since: Option<f64>,
    cool_until: f64,
    /// Lo aprendido del canal: más de 1 avisa antes, menos de 1 pide más.
    pub bias: f64,
    pub history: VecDeque<f64>,
}

impl ChatDetector {
    pub const WINDOW: i64 = 6;
    pub const MIN_BASE: f64 = 3.0;
    const WARMUP: f64 = 25.0;
    const MAX_SPIKE: f64 = 14.0;
    /// Cuánto se recuerda a alguien que escribió.
    const ACTIVE: f64 = 180.0;
    /// Lo mínimo que tienen que pesar los mensajes de un pico, por chico que sea el canal: cuatro personas
    /// saludando seguido no llegan, dos riéndose sí.
    const MIN_WEIGHT: f64 = 5.0;
    /// Hasta dónde baja el ritmo normal en un canal chico.
    const MIN_SCALE: f64 = 0.7;

    pub fn new(sensitivity: &str, cooldown: f64) -> Self {
        ChatDetector { sensitivity: sensitivity.to_string(), cooldown, buckets: HashMap::new(), users: HashMap::new(), active: HashMap::new(), said: VecDeque::new(), crowd: Crowd::default(), first: None, baseline: None, ratio: 0.0, spike: None, quiet_since: None, cool_until: 0.0, bias: 1.0, history: VecDeque::new() }
    }

    pub fn add(&mut self, text: &str, t: f64, user: &str) {
        while self.said.front().is_some_and(|m| t - m.0 >= Self::WINDOW as f64) {
            if let Some((_, who, what)) = self.said.pop_front() {
                self.crowd.forget(&who, &what);
            }
        }
        if is_noise(user, text) {
            return;
        }
        let (weight, reacting) = self.crowd.count(user, text);
        self.said.push_back((t, user.to_string(), text.to_string()));
        if weight <= 0.0 {
            return;
        }
        self.first.get_or_insert(t);
        let second = t as i64;
        *self.buckets.entry(second).or_insert(0.0) += weight;
        if reacting {
            self.users.entry(second).or_default().insert(user.to_string());
        }
        self.active.insert(user.to_string(), t);
    }

    /// Cuánta gente está escribiendo en el canal.
    pub fn active(&self) -> usize {
        self.active.len()
    }

    /// Cuántas personas tienen que reaccionar juntas en este canal.
    pub fn people_wanted(&self) -> usize {
        people_needed(self.active(), thresholds(&self.sensitivity).2)
    }

    /// Qué tan chico es el canal para lo que pide la sensibilidad: 1 es uno con gente de sobra.
    fn scale(&self) -> f64 {
        self.people_wanted() as f64 / thresholds(&self.sensitivity).2 as f64
    }

    /// El ritmo normal con el que se compara (nunca tan bajo que cualquier mensaje sea un pico).
    pub fn normal(&self) -> f64 {
        self.baseline.unwrap_or(0.0).max(Self::MIN_BASE * self.scale().max(Self::MIN_SCALE))
    }

    fn seconds(now: f64) -> std::ops::RangeInclusive<i64> {
        (now as i64 - Self::WINDOW + 1)..=(now as i64)
    }

    fn people(&self, now: f64) -> usize {
        Self::seconds(now).filter_map(|s| self.users.get(&s)).flatten().collect::<HashSet<_>>().len()
    }

    /// Está en medio de un pico (todavía no terminó).
    pub fn spiking(&self) -> bool {
        self.spike.is_some()
    }

    /// El gráfico muestra 90 segundos.
    fn push_history(&mut self, value: f64) {
        self.history.push_back(value);
        while self.history.len() > 90 {
            self.history.pop_front();
        }
    }

    pub fn tick(&mut self, now: f64) -> Option<Spike> {
        let second = now as i64;
        self.buckets.retain(|s, _| *s >= second - 60);
        self.users.retain(|s, _| *s >= second - 60);
        self.active.retain(|_, t| now - *t <= Self::ACTIVE);
        self.push_history(self.buckets.get(&(second - 1)).copied().unwrap_or(0.0));
        let rate: f64 = Self::seconds(now).filter_map(|s| self.buckets.get(&s)).sum();
        let Some(first) = self.first else {
            self.ratio = 0.0;
            return None;
        };
        let baseline = *self.baseline.get_or_insert(rate);
        let (threshold, min_rate, _) = thresholds(&self.sensitivity);
        let (threshold, min_rate, min_people) = (threshold / self.bias, (min_rate * self.scale()).max(Self::MIN_WEIGHT), self.people_wanted());
        self.ratio = rate / self.normal();
        let warm = now - first >= Self::WARMUP;
        if let Some((start, mut peak_at, mut peak)) = self.spike {
            if self.ratio > peak {
                (peak_at, peak) = (now, self.ratio);
            }
            self.spike = Some((start, peak_at, peak));
            if self.ratio < threshold * 0.6 || now - start >= Self::MAX_SPIKE {
                self.spike = None;
                self.cool_until = now + self.cooldown;
                self.quiet_since = Some(now);
                return Some(Spike { start, peak: peak_at, score: (peak * 100.0).round() / 100.0 });
            }
            return None;
        }
        if self.ratio < 1.4 {
            self.quiet_since = Some(now);
        }
        if warm && now >= self.cool_until && self.ratio >= threshold && (self.normal() <= Self::MIN_BASE || rate >= self.normal() + SIGNIFICANCE * self.normal().sqrt()) && rate >= min_rate && self.people(now) >= min_people {
            let start = self.quiet_since.unwrap_or(now).max(now - Self::WINDOW as f64 - 4.0);
            self.spike = Some((start, now, self.ratio));
            return None;
        }
        // El ritmo normal se mueve despacio y no aprende de los picos
        self.baseline = Some(baseline + (rate - baseline) * if warm { 1.0 / 90.0 } else { 1.0 / 20.0 });
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Moment {
    pub id: String,
    pub source: String,
    pub t: f64,
    pub reasons: Vec<String>,
    pub score: f64,
    pub label: String,
    pub before: f64,
    pub after: f64,
    pub found: f64,
    pub chat: Vec<(f64, String, String)>,
}

impl Moment {
    pub fn start(&self) -> f64 {
        self.t - self.before
    }

    pub fn end(&self) -> f64 {
        self.t + self.after
    }

    fn overlaps(&self, other: &Moment) -> bool {
        other.source == self.source && other.start() <= self.end() + 4.0 && other.end() >= self.start() - 4.0
    }

    fn merge(&mut self, other: &Moment) {
        let start = self.start().min(other.start());
        let end = self.end().max(other.end()).min(start + MAX_CLIP);
        if other.score > self.score {
            (self.t, self.score) = (other.t, other.score);
            if !other.label.is_empty() {
                self.label = other.label.clone();
            }
        }
        (self.before, self.after) = (self.t - start, end - self.t);
        for reason in &other.reasons {
            if !self.reasons.contains(reason) {
                self.reasons.push(reason.clone());
            }
        }
    }
}

pub fn reason_name(reason: &str) -> String {
    REASONS.iter().find(|(k, _)| *k == reason).map_or_else(|| reason.to_string(), |(_, n)| n.to_string())
}

fn short_id() -> String {
    format!("{:08x}", rand::rng().next_u32())
}

pub fn clip_id(t: f64) -> String {
    format!("{}-{}", local_time(t, "%Y%m%d-%H%M%S"), &short_id()[..4])
}

/// Carpeta aparte de la que usa la app en Python, para no pisar su biblioteca.
pub fn default_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Videos").join("Streamer Hub").join("Clips Rust")
}

/// Los clips cortados y lo que se sabe de cada uno.
pub struct Library {
    pub folder: PathBuf,
    pub clips: Vec<Value>,
    /// Los que están en el índice pero no tienen su video a mano (disco sin conectar, archivo movido): no se muestran, pero no se pierden.
    missing: Vec<Value>,
    /// El índice existe y no se pudo leer: antes de escribir otro se guarda una copia.
    damaged: bool,
    /// Al abrir no había índice (disco sin conectar): si aparece después, se suma antes de escribir.
    absent: bool,
    /// Hay cambios de `update_later` sin escribir.
    unsaved: bool,
    /// Lo aprendido de lo que se guarda y se descarta (`clip_learn`).
    pub taste: Value,
}

/// En qué está un clip: `""` sin revisar, `keep`, `published` o `discarded`.
/// Los de antes de que existiera la revisión se ubican por lo que ya se hizo con ellos.
pub fn review_of(clip: &Value) -> &str {
    match clip["review"].as_str() {
        Some(state) => state,
        None if clip["uploads"].as_array().is_some_and(|l| !l.is_empty()) => "published",
        None if clip["favorite"] == true || clip["exports"].as_array().is_some_and(|l| !l.is_empty()) => "keep",
        None => "",
    }
}

pub const REVIEWS: [&str; 4] = ["", "keep", "published", "discarded"];

/// Cómo se llama un clip: lo que se escribió, lo que se propuso por lo que se dice, o el canal y la hora.
pub fn name_of(clip: &Value) -> &str {
    [&clip["title"], &clip["talk"]["title"], &clip["name"], &clip["id"]].into_iter().filter_map(Value::as_str).find(|n| !n.trim().is_empty()).unwrap_or("clip")
}

/// Cómo se llama su capítulo en una recopilación: sin el canal ni la hora, que ahí no dicen nada.
fn chapter_of(clip: &Value) -> String {
    let reason = reasons_of(clip).first().map_or("Momento".into(), |r| reason_name(r));
    [&clip["title"], &clip["talk"]["title"], &clip["label"]].into_iter().filter_map(Value::as_str).find(|n| !n.trim().is_empty()).unwrap_or(&reason).trim().to_string()
}

fn reasons_of(clip: &Value) -> Vec<&str> {
    clip["reasons"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

impl Library {
    pub fn new(folder: PathBuf) -> Self {
        let mut library = Library { folder, clips: Vec::new(), missing: Vec::new(), damaged: false, absent: false, unsaved: false, taste: json!({}) };
        library.load();
        library
    }

    fn load(&mut self) {
        let index = self.folder.join(INDEX);
        let data: Option<Value> = std::fs::read_to_string(&index).ok().and_then(|t| serde_json::from_str(&t).ok());
        self.damaged = data.is_none() && index.exists();
        self.absent = !index.exists();
        self.unsaved = false;
        let folder = self.folder.clone();
        self.taste = data.as_ref().map(|d| d["taste"].clone()).filter(Value::is_object).unwrap_or_else(|| json!({}));
        let listed = data.and_then(|d| d["clips"].as_array().cloned()).unwrap_or_default().into_iter().filter(|c| c["id"].is_string());
        (self.clips, self.missing) = listed.partition(|c| folder.join(c["file"].as_str().unwrap_or("")).is_file());
    }

    pub fn set_folder(&mut self, folder: PathBuf) {
        self.save_pending();
        self.folder = folder;
        self.load();
    }

    pub fn save(&mut self) -> Result<(), String> {
        std::fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        if self.absent && self.folder.join(INDEX).exists() {
            let mut found = Library::new(self.folder.clone());
            self.damaged = found.damaged;
            found.clips.retain(|c| self.get(c["id"].as_str().unwrap_or("")).is_none());
            if self.taste.as_object().is_none_or(serde_json::Map::is_empty) {
                self.taste = found.taste.take();
            }
            self.clips.append(&mut found.clips);
            self.missing.append(&mut found.missing);
        }
        self.absent = false;
        if self.damaged {
            let copy = self.folder.join(format!("clips-sin-leer-{}.json", short_id()));
            std::fs::copy(self.folder.join(INDEX), copy).map_err(|e| e.to_string())?;
            self.damaged = false;
        }
        let temp = self.folder.join(format!("{INDEX}.tmp"));
        let text = serde_json::to_string_pretty(&json!({ "version": 1, "taste": self.taste, "clips": self.clips.iter().chain(&self.missing).collect::<Vec<_>>() })).map_err(|e| e.to_string())?;
        std::fs::write(&temp, text).map_err(|e| e.to_string())?;
        crate::store::replace_file(&temp, &self.folder.join(INDEX)).map_err(|e| e.to_string())?;
        self.unsaved = false;
        Ok(())
    }

    /// Como `update`, sin escribir a disco: para lo que cambia muchas veces por segundo.
    pub fn update_later(&mut self, id: &str, key: &str, value: Value) {
        if let Some(clip) = self.clips.iter_mut().find(|c| c["id"] == id) {
            clip[key] = value;
            self.unsaved = true;
        }
    }

    /// Pasa un clip a otra bandeja y aprende de la decisión.
    pub fn review(&mut self, id: &str, state: &str, learn: bool) -> Result<(), String> {
        let clip = self.clips.iter_mut().find(|c| c["id"] == id).ok_or("No se encontró ese clip.")?;
        if learn {
            crate::clip_learn::decide(&mut self.taste, clip["source"].as_str().unwrap_or(""), &reasons_of(clip), review_of(clip), state);
        }
        clip["review"] = json!(state);
        self.save()
    }

    pub fn save_pending(&mut self) {
        if self.unsaved {
            let _ = self.save();
        }
    }

    pub fn path_for(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    pub fn exports_dir(&self) -> PathBuf {
        self.folder.join(EXPORTS)
    }

    pub fn file(&self, clip: &Value) -> PathBuf {
        self.folder.join(clip["file"].as_str().unwrap_or(""))
    }

    pub fn get(&self, id: &str) -> Option<&Value> {
        self.clips.iter().find(|c| c["id"] == id)
    }

    pub fn add_clip(&mut self, path: &Path, source: &str, source_name: &str, moment: &Moment, duration: f64, now: f64) -> Value {
        let base = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().to_string());
        let thumb = format!("{base}.jpg");
        let what = moment.reasons.iter().map(|r| reason_name(r)).collect::<Vec<_>>().join(", ");
        let chat: Vec<Value> = moment.chat.iter().map(|(t, user, text)| json!({ "t": ((t - moment.start()) * 10.0).round() / 10.0, "user": user, "text": text })).collect();
        let entry = json!({
            "id": base, "file": path.file_name().map_or_else(String::new, |n| n.to_string_lossy().to_string()), "thumb": if self.folder.join(&thumb).is_file() { thumb } else { String::new() },
            "source": source, "source_name": source_name, "created": now, "t": moment.t, "duration": (duration * 10.0).round() / 10.0, "reasons": moment.reasons,
            "label": moment.label, "score": moment.score, "peak": ((moment.t - moment.start()) * 10.0).round() / 10.0, "chat": chat, "name": format!("{source_name} · {} · {what}", local_time(moment.t, "%H:%M")),
            "title": "", "favorite": false, "edit": {}, "exports": [],
        });
        self.clips.insert(0, entry.clone());
        let _ = self.save();
        entry
    }

    pub fn update(&mut self, id: &str, key: &str, value: Value) {
        if let Some(clip) = self.clips.iter_mut().find(|c| c["id"] == id) {
            clip[key] = value;
            let _ = self.save();
        }
    }

    pub fn add_export(&mut self, id: &str, path: &str, kind: &str, now: f64) {
        if let Some(clip) = self.clips.iter_mut().find(|c| c["id"] == id) {
            let mut exports: Vec<Value> = clip["exports"].as_array().cloned().unwrap_or_default().into_iter().filter(|e| e["file"] != path).collect();
            exports.insert(0, json!({ "file": path, "kind": kind, "at": now }));
            clip["exports"] = json!(exports);
            let _ = self.save();
        }
    }

    pub fn remove(&mut self, id: &str) {
        let Some(index) = self.clips.iter().position(|c| c["id"] == id) else { return };
        let clip = self.clips.remove(index);
        let _ = std::fs::remove_file(self.file(&clip));
        if let Some(thumb) = clip["thumb"].as_str().filter(|t| !t.is_empty()) {
            let _ = std::fs::remove_file(self.folder.join(thumb));
        }
        let _ = self.save();
    }

    /// Borra los clips viejos que no son favoritos, ni se eligieron para publicar, ni se exportaron. Devuelve cuántos.
    pub fn prune(&mut self, days: i64, now: f64) -> usize {
        if days <= 0 {
            return 0;
        }
        let limit = now - days as f64 * 86400.0;
        let old: Vec<String> = self.clips.iter().filter(|c| c["created"].as_f64().unwrap_or(0.0) < limit && c["favorite"] != true && !matches!(review_of(c), "keep" | "published") && c["exports"].as_array().is_none_or(Vec::is_empty)).filter_map(|c| c["id"].as_str().map(str::to_string)).collect();
        old.iter().for_each(|id| self.remove(id));
        old.len()
    }
}

/// Cómo está una fuente de video.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceState {
    pub id: String,
    pub name: String,
    pub live: bool,
    pub status: &'static str,
    pub text: String,
    pub chat_ok: bool,
    pub viewers: i64,
    pub delay: f64,
    /// Desde y hasta qué hora del video se puede cortar.
    pub span: Option<(f64, f64)>,
}

impl SourceState {
    pub fn starting(id: &str, name: &str) -> Self {
        SourceState { id: id.to_string(), name: name.to_string(), live: false, status: "starting", text: "Conectando…".to_string(), chat_ok: false, viewers: 0, delay: 6.0, span: None }
    }
}

/// Lo que tiene que pasar afuera del motor.
#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    Watch { slug: String, quality: String, keep: f64 },
    Unwatch(String),
    SetKeep(f64),
    Cut { moment: String, source: String, start: f64, end: f64, dest: PathBuf, thumb_at: f64, delete_replay: bool },
    Export(Box<ExportJob>),
    /// Escuchar un video entero para después contar algo que pasó. `folder`: dónde se guarda lo escuchado.
    Hear { source: crate::clip_story::Source, talk: Option<(String, String)>, folder: PathBuf },
    /// Pedirle historias a la IA (`ai`: los ajustes de los Personajes IA, con la clave cifrada).
    Tell { heard: std::sync::Arc<crate::clip_story::Heard>, minutes: usize, wish: String, ai: Box<Value> },
    /// Bajar las partes de un guion y armar el video.
    Story(Box<crate::clip_story::Build>),
    /// Unir varios momentos en un solo video.
    Long(Box<crate::clip_long::LongJob>),
    CancelExports,
    /// Si se escucha el audio para encontrar picos de voz.
    SetVoice(bool),
    /// Armar la vista previa de cómo va a salir el clip.
    Preview { job: Box<ExportJob>, at: f64 },
    Transcribe { clip: String, src: PathBuf, model: String, language: String },
    /// Escuchar un clip recién cortado, sin apuro y solo si ya está instalado el reconocimiento.
    Study { clip: String, src: PathBuf, model: String, language: String },
    /// Bajar lo que falte para usar el Clipper: ffmpeg y el reconocimiento con ese modelo.
    Prepare { model: String },
    FindVods(String),
    /// Bajar el yt-dlp más nuevo.
    UpdateYtdlp,
    ScanVod(Box<crate::clip_vod::VodScan>),
    /// Buscar gritos en un video de la compu y cortarlos.
    ScanFile(Box<crate::clip_file::FileScan>),
    CancelVod,
    YouTube(YtOrder),
    Upload { clip: String, file: PathBuf, title: String, description: String, privacy: String },
}

/// Lo que se le pide a la cuenta de YouTube.
#[derive(Debug, Clone, PartialEq)]
pub enum YtOrder {
    SetClient(PathBuf),
    Connect,
    Disconnect,
}

/// Lo que vuelve de las fuentes y de ffmpeg.
#[derive(Debug, Clone, PartialEq)]
pub enum ClipEvent {
    Source(SourceState),
    Chat { source: String, user: String, text: String, at: f64 },
    Alert { source: String, kind: String, user: String, amount: f64, at: f64 },
    CutDone { moment: String, result: Result<(PathBuf, f64), String> },
    Progress { clip: String, fraction: f64, text: String },
    Exported { clip: String, dest: String, layout: String },
    ExportFailed { clip: String, why: String },
    /// Lo que se escuchó de un video entero.
    Heard(Result<std::sync::Arc<crate::clip_story::Heard>, String>),
    /// Las historias que propuso la IA.
    /// Con lo escuchado de ese pedido: si ya se abrió otro video, no va.
    Told(std::sync::Arc<crate::clip_story::Heard>, Result<Vec<crate::clip_story::Story>, String>),
    LongDone(Result<crate::clip_long::LongVideo, String>),
    ExportsIdle { done: usize, errors: usize },
    /// El volumen de un pedazo nuevo del stream: (hora, dB).
    Loudness { source: String, points: Vec<(f64, f64)> },
    Preview { clip: String, path: Option<PathBuf> },
    Transcribed { clip: String, result: Result<Vec<crate::whisper::Word>, String> },
    /// Lo que se dijo en un clip que nadie pidió transcribir.
    Studied { clip: String, words: Vec<crate::whisper::Word> },
    /// Cómo va la bajada de ffmpeg y del reconocimiento.
    Preparing { text: String, fraction: f64 },
    Prepared(Result<(), String>),
    VodList(Result<Vec<crate::clip_vod::Vod>, String>),
    VodStatus { text: String, fraction: Option<f64> },
    VodMoment { at: f64, label: String },
    /// El ritmo del chat a lo largo del VOD (`None`: todavía sin medir).
    VodSeries(Vec<Option<f64>>),
    /// Cuánto más fuerte que lo normal suena cada tramo del VOD.
    VodVoice(Vec<Option<f64>>),
    VodClip { moment: Box<Moment>, path: PathBuf, duration: f64, name: String, vod: Value, words: Option<Vec<crate::whisper::Word>> },
    VodDone(Result<String, String>),
    YouTube(crate::youtube_upload::YouTubeState),
    YouTubeDone(Result<String, String>),
    Uploaded { clip: String, file: String, video: String },
}

/// Subir el video al terminar de exportarlo.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UploadPlan {
    pub title: String,
    pub description: String,
    pub privacy: String,
}

/// El logo de cada uno, en partes del video: el centro y el ancho.
#[derive(Debug, Clone, PartialEq)]
pub struct Logo {
    pub file: PathBuf,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub opacity: f64,
}

/// La placa del final con las redes.
#[derive(Debug, Clone, PartialEq)]
pub struct Outro {
    pub seconds: f64,
    pub rows: Vec<String>,
}

/// Lo propio que llevan todos los clips.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Brand {
    pub logo: Option<Logo>,
    pub outro: Option<Outro>,
}

impl Brand {
    pub fn read(brand: &Value) -> Self {
        let part = |key: &str, default: f64, low: f64, high: f64| brand[key].as_f64().unwrap_or(default).clamp(low, high);
        let file = PathBuf::from(brand["logo"].as_str().unwrap_or(""));
        let logo = (brand["logo_on"] != false && file.is_file()).then(|| Logo { file, x: part("logo_x", 0.86, 0.0, 1.0), y: part("logo_y", 0.07, 0.0, 1.0), size: part("logo_size", 0.18, 0.04, 0.8), opacity: part("logo_opacity", 0.9, 0.1, 1.0) });
        let lines = brand["outro_lines"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let rows: Vec<String> = brand["outro_title"].as_str().into_iter().chain(lines).map(str::trim).filter(|r| !r.is_empty()).map(str::to_string).collect();
        let outro = (brand["outro"] == true && !rows.is_empty()).then(|| Outro { seconds: part("outro_seconds", 2.5, 1.0, 6.0), rows });
        Brand { logo, outro }
    }
}

/// Una exportación ya decidida.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExportJob {
    pub clip: String,
    pub name: String,
    pub src: PathBuf,
    pub folder: PathBuf,
    pub layout: String,
    /// Tamaño y cuadros por segundo obligados (ancho, alto, fps): los de un video de varias partes.
    pub frame: Option<(i64, i64, i64)>,
    pub start: f64,
    pub end: f64,
    pub cam: Option<[f64; 4]>,
    pub game: Option<[f64; 4]>,
    pub crop: Option<[f64; 4]>,
    pub quality: String,
    pub norm: bool,
    pub fade: bool,
    /// Tramos del medio que se quitan.
    pub cuts: Vec<(f64, f64)>,
    pub subs: bool,
    pub words: Vec<crate::whisper::Word>,
    /// El texto corregido a mano, una línea por subtítulo.
    pub subs_text: Option<String>,
    /// Con cuántas palabras por línea se corrigió `subs_text`.
    pub subs_lines: usize,
    pub title: String,
    pub style: String,
    pub upper: bool,
    pub texts: Value,
    /// Tramos con zoom al centro: (desde, hasta, cuánto).
    pub zooms: Vec<crate::clip_timeline::Segment>,
    /// Tramos a otra velocidad: (desde, hasta, velocidad).
    pub speeds: Vec<crate::clip_timeline::Segment>,
    /// Música de fondo: (archivo, volumen de 0 a 1). Baja sola cuando hay voz.
    pub music: Option<(PathBuf, f64)>,
    /// En qué tramo del clip suena la música (`None`: todo).
    pub music_span: Option<(f64, f64)>,
    /// Efectos de sonido: (archivo, segundo del clip, volumen).
    pub sounds: Vec<(PathBuf, f64, f64)>,
    /// Las palabras que se tapan con un pitido.
    pub censor: Vec<String>,
    pub brand: Brand,
    /// Por dónde anda la cara (segundo del clip, centro en partes del ancho): el recorte la sigue.
    pub follow: Vec<(f64, f64)>,
    pub model: String,
    pub language: String,
    pub upload: Option<UploadPlan>,
}

/// El camino de la cara guardado en la edición: `[[segundo, centro], …]`.
pub fn track_of(value: &Value) -> Vec<(f64, f64)> {
    value.as_array().into_iter().flatten().filter_map(|p| Some((p[0].as_f64()?, p[1].as_f64()?.clamp(0.0, 1.0)))).collect()
}

/// Tramos a quitar del medio: ordenados, sin pisarse y dentro del clip.
pub fn clean_cuts(cuts: &[Value], start: f64, end: f64) -> Vec<(f64, f64)> {
    let mut list: Vec<(f64, f64)> = cuts.iter().filter_map(|c| Some((c[0].as_f64()?, c[1].as_f64()?))).collect();
    list.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (from, to) in list {
        let (from, to) = (from.max(start), to.min(end));
        if to - from < 0.1 {
            continue;
        }
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    // No puede quedar un video vacío
    if (end - start) - out.iter().map(|(a, b)| b - a).sum::<f64>() < 0.5 {
        return Vec::new();
    }
    out
}

fn zone(value: &Value) -> Option<[f64; 4]> {
    let list = value.as_array().filter(|l| l.len() == 4)?;
    Some([list[0].as_f64()?, list[1].as_f64()?, list[2].as_f64()?, list[3].as_f64()?])
}

pub struct Clipper {
    pub settings: Value,
    pub library: Library,
    pub sources: Vec<SourceState>,
    pub detectors: HashMap<String, ChatDetector>,
    voices: HashMap<String, crate::clip_audio::VoiceDetector>,
    chat: HashMap<String, VecDeque<(f64, String, String)>>,
    pub pending: Vec<Moment>,
    pub cutting: Vec<Moment>,
    command_cool: f64,
    /// Hasta cuándo no se busca otro eco en cada fuente.
    echo_cool: HashMap<String, f64>,
    orders: Vec<Order>,
    logs: Vec<String>,
    changed: bool,
}

impl Clipper {
    pub fn new(settings: Value) -> Self {
        let folder = settings["folder"].as_str().filter(|f| !f.is_empty()).map_or_else(default_folder, PathBuf::from);
        Clipper { settings, library: Library::new(folder), sources: Vec::new(), detectors: HashMap::new(), voices: HashMap::new(), chat: HashMap::new(), pending: Vec::new(), cutting: Vec::new(), command_cool: 0.0, echo_cool: HashMap::new(), orders: Vec::new(), logs: Vec::new(), changed: true }
    }

    pub fn take_orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.orders)
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    pub fn order(&mut self, order: Order) {
        self.orders.push(order);
    }

    fn log(&mut self, line: impl Into<String>) {
        self.logs.push(line.into());
    }

    fn source(&self, id: &str) -> Option<&SourceState> {
        self.sources.iter().find(|s| s.id == id)
    }

    fn source_name(&self, id: &str) -> String {
        self.source(id).map_or_else(|| id.to_string(), |s| s.name.clone())
    }

    fn add_source(&mut self, state: SourceState) {
        self.detectors.insert(state.id.clone(), ChatDetector::new(self.settings["sensitivity"].as_str().unwrap_or("normal"), self.settings["cooldown"].as_f64().unwrap_or(45.0)));
        self.voices.insert(state.id.clone(), crate::clip_audio::VoiceDetector::new(self.settings["sensitivity"].as_str().unwrap_or("normal"), self.settings["cooldown"].as_f64().unwrap_or(45.0)));
        self.chat.insert(state.id.clone(), VecDeque::new());
        self.sources.push(state);
        self.refresh_taste();
        self.changed = true;
    }

    fn remove_source(&mut self, id: &str) {
        self.sources.retain(|s| s.id != id);
        self.detectors.remove(id);
        self.voices.remove(id);
        self.chat.remove(id);
        self.pending.retain(|m| m.source != id);
        self.changed = true;
    }

    /// Empieza a vigilar un canal. Devuelve el error para mostrar.
    pub fn watch(&mut self, slug: &str, quality: &str) -> Result<(), String> {
        let id = format!("kick:{slug}");
        if self.source(&id).is_some() {
            return Err("Ese canal ya está en la lista.".to_string());
        }
        self.add_source(SourceState::starting(&id, slug));
        self.orders.push(Order::Watch { slug: slug.to_string(), quality: quality.to_string(), keep: self.settings["buffer"].as_f64().unwrap_or(150.0) });
        Ok(())
    }

    /// Pasa lo aprendido a los detectores que están escuchando.
    pub fn refresh_taste(&mut self) {
        let learn = self.settings["learn"] != false;
        let taste = &self.library.taste;
        let bias = |source: &str, reason: &str| if learn { crate::clip_learn::bias(taste, source, reason) } else { 1.0 };
        for (source, detector) in &mut self.detectors {
            detector.bias = bias(source, "chat");
        }
        for (source, detector) in &mut self.voices {
            detector.bias = bias(source, "voice");
        }
    }

    /// Cuánto valen el chat y la voz en un canal según lo que se guardó de él.
    pub fn taste_of(&self, source: &str) -> (f64, f64) {
        if self.settings["learn"] == false {
            return (1.0, 1.0);
        }
        let bias = |reason: &str| crate::clip_learn::bias(&self.library.taste, source, reason);
        (bias("chat"), bias("voice"))
    }

    /// El puntaje de un clip con lo aprendido del canal.
    pub fn score_of(&self, clip: &Value) -> f64 {
        let score = clip["score"].as_f64().unwrap_or(0.0) * clip["talk"]["boost"].as_f64().unwrap_or(1.0);
        if self.settings["learn"] == false {
            return score;
        }
        crate::clip_learn::adjusted(&self.library.taste, clip["source"].as_str().unwrap_or(""), &reasons_of(clip), score)
    }

    /// El modelo y el idioma elegidos para el reconocimiento de voz.
    pub fn speech(&self) -> (String, String) {
        let editor = &self.settings["editor"];
        (editor["model"].as_str().unwrap_or("small").to_string(), editor["language"].as_str().unwrap_or("").to_string())
    }

    pub fn review(&mut self, id: &str, state: &str) -> Result<(), String> {
        if !REVIEWS.contains(&state) {
            return Err("No conozco esa bandeja.".into());
        }
        let learn = self.settings["learn"] != false;
        self.library.review(id, state, learn)?;
        self.refresh_taste();
        Ok(())
    }

    pub fn unwatch(&mut self, id: &str) {
        self.remove_source(id);
        self.orders.push(Order::Unwatch(id.to_string()));
    }

    pub fn set_own(&mut self, on: bool) {
        if on && self.source(OWN).is_none() {
            let mut state = SourceState::starting(OWN, "Mi stream");
            state.chat_ok = true;
            state.delay = self.settings["own"]["delay"].as_f64().unwrap_or(5.0);
            state.text = "OBS desconectado".to_string();
            state.status = "idle";
            self.add_source(state);
        } else if !on {
            self.remove_source(OWN);
        }
    }

    /// El replay buffer de OBS: encendido, apagado o `None` si OBS no lo tiene.
    pub fn on_replay(&mut self, connected: bool, active: Option<bool>, now: f64) {
        let delay = self.settings["own"]["delay"].as_f64().unwrap_or(5.0);
        let Some(state) = self.sources.iter_mut().find(|s| s.id == OWN) else { return };
        let (live, status, text) = match (connected, active) {
            (false, _) => (false, "idle", "OBS desconectado"),
            (true, None) => (false, "error", "OBS no tiene replay buffer"),
            (true, Some(true)) => (true, "live", "Replay buffer activo"),
            (true, Some(false)) => (false, "warn", "Replay buffer apagado"),
        };
        (state.live, state.status, state.delay) = (live, status, delay);
        state.text = text.to_string();
        state.span = live.then_some((now - 300.0, now - 0.5));
        self.changed = true;
    }

    pub fn restore(&mut self, now: f64) {
        let gone = self.library.prune(self.settings["keep_days"].as_i64().unwrap_or(0), now);
        if gone > 0 {
            self.log(format!("○ Se borraron {gone} clip(s) viejos"));
        }
        for channel in self.settings["channels"].as_array().cloned().unwrap_or_default() {
            let _ = self.watch(channel["slug"].as_str().unwrap_or(""), channel["quality"].as_str().unwrap_or("best"));
        }
        if self.settings["own"]["enabled"] == true {
            self.set_own(true);
        }
    }

    pub fn apply_settings(&mut self) {
        let (sensitivity, cooldown) = (self.settings["sensitivity"].as_str().unwrap_or("normal").to_string(), self.settings["cooldown"].as_f64().unwrap_or(45.0));
        for detector in self.detectors.values_mut() {
            detector.sensitivity = sensitivity.clone();
            detector.cooldown = cooldown;
        }
        for detector in self.voices.values_mut() {
            detector.sensitivity = sensitivity.clone();
            detector.cooldown = cooldown;
        }
        self.refresh_taste();
        self.orders.push(Order::SetKeep(self.settings["buffer"].as_f64().unwrap_or(150.0)));
        self.orders.push(Order::SetVoice(self.settings["voice"].as_bool().unwrap_or(true)));
    }

    pub fn on_event(&mut self, event: ClipEvent, now: f64) {
        match event {
            ClipEvent::Source(state) => {
                if let Some(slot) = self.sources.iter_mut().find(|s| s.id == state.id) {
                    *slot = state;
                    self.changed = true;
                }
            }
            ClipEvent::Chat { source, user, text, at } => self.add_chat(&source, &user, &text, at),
            ClipEvent::Alert { source, kind, user, amount, at } => self.handle_event(&source, &kind, &user, amount, at),
            ClipEvent::CutDone { moment, result } => self.cut_done(&moment, result, now),
            ClipEvent::Loudness { source, points } => self.add_loudness(&source, &points, now),
            ClipEvent::Transcribed { clip, result: Ok(words) } => self.set_words(&clip, &words),
            ClipEvent::Studied { clip, words } => self.studied(&clip, &words),
            ClipEvent::VodClip { moment, path, duration, name, vod, words } => {
                let entry = self.library.add_clip(&path, &moment.source, &name, &moment, duration, now);
                let id = entry["id"].as_str().unwrap_or("").to_string();
                self.library.update(&id, "vod", vod);
                match words {
                    Some(words) => self.studied(&id, &words),
                    None => self.listen_to(&id),
                }
                self.changed = true;
            }
            ClipEvent::Uploaded { clip, file, video } => {
                if let Some(entry) = self.library.get(&clip) {
                    let mut uploads = entry["uploads"].as_array().cloned().unwrap_or_default();
                    uploads.insert(0, json!({ "file": file, "video": video, "at": now }));
                    self.library.update(&clip, "uploads", json!(uploads));
                    let _ = self.review(&clip, "published");
                }
                self.log(format!("○ Subido a YouTube: https://youtu.be/{video}"));
            }
            _ => {}
        }
    }

    /// El volumen de un pedazo nuevo del stream: busca gritos y carcajadas.
    fn add_loudness(&mut self, source: &str, points: &[(f64, f64)], now: f64) {
        if !self.settings["voice"].as_bool().unwrap_or(true) || !self.settings["auto"].as_bool().unwrap_or(true) {
            return;
        }
        let Some(detector) = self.voices.get_mut(source) else { return };
        detector.add(points);
        // Sin replay prendido no hay de dónde cortar: se sigue aprendiendo qué es lo normal, sin avisar
        if source == OWN && !self.sources.iter().any(|s| s.id == OWN && s.live) {
            return;
        }
        if let Some((_, excess, first)) = detector.check() {
            let score = crate::clip_audio::voice_score(excess);
            self.add_moment(source, first + 1.0, "voice", &format!("voz +{excess:.0} dB"), score, 0.0, now);
        }
    }

    /// Guarda lo que se reconoció del audio de un clip.
    fn set_words(&mut self, id: &str, words: &[crate::whisper::Word]) {
        let Some(clip) = self.library.get(id) else { return };
        let mut edit = clip["edit"].clone();
        if !edit.is_object() {
            edit = json!({});
        }
        edit["words"] = json!(words);
        edit.as_object_mut().map(|e| (e.remove("subs_text"), e.remove("subs_lines")));
        let found = Self::study_of(clip, words);
        self.library.update(id, "edit", edit);
        self.library.update(id, "talk", found.saved());
        self.changed = true;
    }

    fn study_of(clip: &Value, words: &[crate::whisper::Word]) -> crate::clip_talk::Study {
        let duration = clip["duration"].as_f64().unwrap_or(0.0);
        let shout = reasons_of(clip).iter().all(|r| matches!(*r, "voice" | "vod" | "file"));
        crate::clip_talk::study(words, duration, clip["peak"].as_f64().unwrap_or(duration * 0.75), shout)
    }

    /// Pide escuchar un clip nuevo para puntuarlo, nombrarlo y no partir frases.
    fn listen_to(&mut self, id: &str) {
        if self.settings["talk"] == false {
            return;
        }
        let Some(src) = self.library.get(id).map(|clip| self.library.file(clip)) else { return };
        let (model, language) = self.speech();
        self.orders.push(Order::Study { clip: id.to_string(), src, model, language });
    }

    /// Lo que se entendió de un clip nuevo. Si alguien ya lo editó, solo se guardan el puntaje y el nombre.
    fn studied(&mut self, id: &str, words: &[crate::whisper::Word]) {
        let Some(clip) = self.library.get(id) else { return };
        let found = Self::study_of(clip, words);
        let mut edit = if clip["edit"].is_object() { clip["edit"].clone() } else { json!({}) };
        let mut reasons: Vec<String> = reasons_of(clip).iter().map(ToString::to_string).collect();
        if !words.is_empty() && edit["words"].is_null() {
            edit["words"] = json!(words);
        }
        if let Some((from, until)) = found.range.filter(|_| !crate::clip_auto::touched(&edit)) {
            (edit["in"], edit["out"], edit["range"]) = (json!(from), json!(until), json!("auto"));
        }
        self.library.update(id, "edit", edit);
        self.library.update(id, "talk", found.saved());
        if found.boost >= 1.2 && !reasons.iter().any(|r| r == "talk") {
            reasons.push("talk".to_string());
            self.library.update(id, "reasons", json!(reasons));
        }
        self.changed = true;
    }

    fn add_chat(&mut self, source: &str, user: &str, text: &str, at: f64) {
        let Some(chat) = self.chat.get_mut(source) else { return };
        chat.push_back((at, user.to_string(), text.to_string()));
        // Por tiempo y no por cantidad: en un chat rápido, 300 mensajes son quince segundos y el corte salía sin los suyos
        while chat.len() > CHAT_KEEP_MAX || chat.front().is_some_and(|m| at - m.0 > CHAT_KEEP) {
            chat.pop_front();
        }
        if self.settings["auto"].as_bool().unwrap_or(true) {
            if let Some(detector) = self.detectors.get_mut(source) {
                detector.add(text, at, &user.to_lowercase());
            }
        }
    }

    /// Chat de tu stream: alimenta el detector y atiende `!clip`.
    pub fn handle_own_chat(&mut self, message: &ChatMessage, now: f64) {
        if self.source(OWN).is_none() || message.kind.as_deref() == Some("reward") {
            return;
        }
        let (user, text) = (message.username.trim(), message.message.trim());
        if user.is_empty() || text.is_empty() {
            return;
        }
        let own = self.settings["own"].clone();
        let command = own["command"].as_str().filter(|c| !c.trim().is_empty()).unwrap_or("!clip").trim().to_lowercase();
        if text.split(' ').next().unwrap_or("").to_lowercase() != command {
            self.add_chat(OWN, user, text, now);
            return;
        }
        let permission = own["permission"].as_str().unwrap_or("mods");
        let allowed = permission == "all" || is_mod(&message.badges) || (permission == "subs" && is_sub(&message.badges));
        if !allowed || now < self.command_cool {
            return;
        }
        self.command_cool = now + own["cooldown"].as_f64().unwrap_or(30.0);
        let title = text.chars().skip(command.chars().count()).collect::<String>();
        let title = title.trim();
        let label = if title.is_empty() { format!("Pedido por {user}") } else { title.to_string() };
        self.mark(OWN, "command", &label, Some(true), 0.0, 0.0, now);
    }

    pub fn handle_own_alert(&mut self, alert: &Alert, now: f64) {
        // Un regalo de TikTok (una rosa) no es una sub regalada
        if alert.kind == "gift" && alert.platform == "tiktok" {
            return;
        }
        if self.source(OWN).is_some() && self.settings["own"]["alerts"].as_bool().unwrap_or(true) {
            self.handle_event(OWN, &alert.kind, &alert.username, alert.amount, now);
        }
    }

    fn handle_event(&mut self, source: &str, kind: &str, user: &str, amount: f64, at: f64) {
        let own = &self.settings["own"];
        let amount = if amount == 0.0 { 1.0 } else { amount };
        let minimum = own["min_donation"].as_f64().unwrap_or(0.0);
        let label = match kind {
            "gift" if amount >= own["min_gift"].as_f64().unwrap_or(5.0) => format!("{user} regaló {} subs", amount as i64),
            "donation" if minimum > 0.0 && amount >= minimum => format!("Donación de {user}"),
            "raid" if own["raid"].as_bool().unwrap_or(true) => format!("Raid de {user}"),
            _ => return,
        };
        // La reacción viene después de la alerta: el momento queda unos segundos más adelante
        self.mark(source, kind, &label, None, 5.0, 6.0, at);
    }

    /// Botón «Clip ahora»: en una fuente o en todas las que están en vivo.
    pub fn clip_now(&mut self, source: Option<&str>, now: f64) -> usize {
        let ids: Vec<String> = match source {
            Some(id) => vec![id.to_string()],
            None => self.sources.iter().filter(|s| s.live).map(|s| s.id.clone()).collect(),
        };
        ids.iter().filter(|id| self.mark(id, "manual", "", None, 0.0, 0.0, now)).count()
    }

    #[allow(clippy::too_many_arguments)]
    fn mark(&mut self, source: &str, reason: &str, label: &str, seen_by_chat: Option<bool>, offset: f64, after_extra: f64, now: f64) -> bool {
        let Some(state) = self.source(source) else { return false };
        let seen = seen_by_chat.unwrap_or(reason != "manual" || source != OWN);
        let delay = if seen { state.delay } else { 0.0 };
        let react = if matches!(reason, "chat" | "command") { REACTION } else if seen { 1.0 } else { 0.5 };
        self.add_moment(source, now - delay - react + offset, reason, label, 0.0, after_extra, now);
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn add_moment(&mut self, source: &str, at: f64, reason: &str, label: &str, score: f64, after_extra: f64, now: f64) {
        let duration = self.settings["duration"].as_f64().unwrap_or(45.0).max(10.0);
        let after = self.settings["after"].as_f64().unwrap_or(10.0).max(2.0).min(duration - 5.0) + after_extra;
        let moment = Moment { id: short_id(), source: source.to_string(), t: at, reasons: vec![reason.to_string()], score, label: label.to_string(), before: duration - after + after_extra, after, found: now, chat: Vec::new() };
        let name = self.source_name(source);
        if let Some(other) = self.pending.iter_mut().find(|m| m.overlaps(&moment)) {
            other.merge(&moment);
            self.log(format!("○ {name}: el momento se unió con el anterior"));
            return;
        }
        self.pending.push(moment);
        self.changed = true;
        let extra = if label.is_empty() { String::new() } else { format!(" — {label}") };
        self.log(format!("○ {name}: {}{extra}", reason_name(reason)));
    }

    /// El ánimo del chat de una fuente entre dos horas (de llegada).
    fn mood(&self, source: &str, from: f64, until: f64) -> crate::chat_mood::Reading {
        let lines = self.chat.get(source).into_iter().flatten().filter(|(t, u, x)| from <= *t && *t <= until && !is_noise(u, x));
        crate::chat_mood::read(lines.map(|(_, user, text)| (user.as_str(), text.as_str())))
    }

    /// Muchas personas escribiendo lo mismo en pocos segundos, aunque el chat no se acelere.
    fn check_echo(&mut self, source: &str, state: &SourceState, now: f64) {
        let recent: Vec<&(f64, String, String)> = self.chat.get(source).into_iter().flatten().filter(|(t, u, x)| now - ECHO_WINDOW <= *t && *t <= now && !is_noise(u, x)).collect();
        let bias = if self.settings["learn"] == false { 1.0 } else { crate::clip_learn::bias(&self.library.taste, source, "echo") };
        let active = self.detectors.get(source).map_or(0, ChatDetector::active);
        let wanted = people_needed(active, ECHO_MIN_PEOPLE).max(ECHO_SMALL);
        let needed = (wanted as f64 / bias).round().max(2.0) as usize;
        let Some((text, people)) = crate::chat_mood::echo_of_at_least(recent.iter().map(|(_, u, x)| (u.as_str(), x.as_str())), needed) else { return };
        // En un chat grande siempre hay varios diciendo lo mismo: tiene que ser buena parte de los que escriben
        let writing = recent.iter().map(|(_, u, _)| u.to_lowercase()).collect::<HashSet<_>>().len();
        if (people as f64) < writing as f64 * ECHO_SHARE {
            return;
        }
        let key = crate::chat_mood::echo_key(&text);
        let first = recent.iter().find(|(_, _, x)| crate::chat_mood::echo_key(x) == key).map_or(now, |m| m.0);
        self.echo_cool.insert(source.to_string(), now + ECHO_COOLDOWN);
        let score = (2.0 + 0.25 * people.saturating_sub(wanted) as f64).min(5.0);
        let shown: String = text.chars().take(24).collect();
        self.add_moment(source, first - state.delay - REACTION + 3.0, "echo", &format!("{people} ponen «{shown}»"), score, 0.0, now);
    }

    /// Una vez por segundo.
    pub fn tick(&mut self, now: f64) {
        let auto = self.settings["auto"].as_bool().unwrap_or(true);
        let ids: Vec<String> = self.detectors.keys().cloned().collect();
        for id in ids {
            let Some(detector) = self.detectors.get_mut(&id) else { continue };
            if !auto {
                detector.push_history(0.0);
                continue;
            }
            let spike = detector.tick(now);
            let spiking = detector.spiking();
            let Some(state) = self.source(&id).filter(|s| s.live).cloned() else { continue };
            if let Some(spike) = spike {
                // Qué hizo el chat en el pico: le da nombre y lo puntúa
                let reading = self.mood(&id, spike.start - 1.0, now);
                let label = match reading.label {
                    Some(name) => format!("{name} · {:.1}× lo normal", spike.score),
                    None => format!("{:.1}× lo normal", spike.score),
                };
                let score = (spike.score * reading.boost * 100.0).round() / 100.0;
                self.add_moment(&id, spike.start - state.delay - REACTION + 3.0, "chat", &label, score, 0.0, now);
                self.echo_cool.insert(id.clone(), now + ECHO_COOLDOWN);
            } else if !spiking && self.settings["echo"].as_bool().unwrap_or(true) && now >= self.echo_cool.get(&id).copied().unwrap_or(0.0) {
                self.check_echo(&id, &state, now);
            }
        }
        let pending = std::mem::take(&mut self.pending);
        for moment in pending {
            let Some(state) = self.source(&moment.source).cloned() else { continue };
            if state.span.is_some_and(|(_, until)| until >= moment.end()) {
                self.start_cut(&state, moment);
            } else if now - moment.found > moment.after + 180.0 {
                self.log(format!("× {}: no llegó el video para cortar el momento", state.name));
            } else {
                self.pending.push(moment);
            }
        }
        self.changed = true;
    }

    fn start_cut(&mut self, state: &SourceState, mut moment: Moment) {
        // El chat que acompaña al clip: lo que se escribió mientras pasaba (corrido por el retraso)
        let delay = state.delay;
        let lines: Vec<(f64, String, String)> = self.chat.get(&moment.source).into_iter().flatten().filter(|(t, _, _)| moment.start() <= t - delay && t - delay <= moment.end() + REACTION).map(|(t, u, x)| (((t - delay) * 10.0).round() / 10.0, u.clone(), x.clone())).collect();
        moment.chat = lines.into_iter().rev().take(60).rev().collect();
        let _ = std::fs::create_dir_all(&self.library.folder);
        let dest = self.library.path_for(&format!("{}.mp4", clip_id(moment.t)));
        let thumb_at = (moment.end() - moment.start()) * 0.6;
        self.orders.push(Order::Cut { moment: moment.id.clone(), source: moment.source.clone(), start: moment.start(), end: moment.end(), dest, thumb_at, delete_replay: self.settings["own"]["delete_replay"].as_bool().unwrap_or(true) });
        self.cutting.push(moment);
    }

    fn cut_done(&mut self, id: &str, result: Result<(PathBuf, f64), String>, now: f64) {
        let Some(index) = self.cutting.iter().position(|m| m.id == id) else { return };
        let moment = self.cutting.remove(index);
        let name = self.source_name(&moment.source);
        self.changed = true;
        match result {
            Err(error) => self.log(format!("× {name}: no se pudo cortar ({error})")),
            Ok((path, duration)) => {
                let entry = self.library.add_clip(&path, &moment.source, &name, &moment, duration, now);
                self.log(format!("○ Clip listo: {}", entry["name"].as_str().unwrap_or("")));
                self.listen_to(entry["id"].as_str().unwrap_or(""));
            }
        }
    }

    /// Manda un clip a la cola de exportación con lo que tenga editado.
    pub fn export(&mut self, id: &str, upload: bool) -> bool {
        let Some(job) = self.export_job(id, upload) else { return false };
        self.orders.push(Order::Export(Box::new(job)));
        true
    }

    /// Con qué ajustes se exporta un guion: los del editor, sin nada de un clip.
    pub fn story_base(&self, subs: bool) -> ExportJob {
        let editor = &self.settings["editor"];
        ExportJob {
            clip: "guion".to_string(),
            layout: "original".to_string(),
            quality: editor["quality"].as_str().unwrap_or("alta").to_string(),
            norm: editor["norm"].as_bool().unwrap_or(true),
            fade: true,
            subs,
            style: editor["style"].as_str().unwrap_or("karaoke").to_string(),
            upper: editor["upper"].as_bool().unwrap_or(false),
            texts: json!({ "words": editor["words"], "color": editor["color"], "font": editor["font"], "pop": editor["pop"] }),
            censor: crate::clip_censor::list_of(&self.settings["editor"]),
            brand: Brand::read(&self.settings["brand"]),
            ..ExportJob::default()
        }
    }

    /// Une esos clips en un solo video, en el orden en que pasaron y sin repetir lo que se pisa. Devuelve cuántos entraron.
    pub fn long_video(&mut self, ids: &[String], name: &str, subs: bool) -> Result<usize, String> {
        let mut clips: Vec<(f64, Value, ExportJob)> = ids.iter().filter_map(|id| Some((self.library.get(id)?["t"].as_f64().unwrap_or(0.0), self.library.get(id)?.clone(), self.export_job(id, false)?))).collect();
        clips.sort_by(|a, b| a.0.total_cmp(&b.0));
        // La hora real del segundo 0 de cada clip; uno viejo no la guardó y se toma como si no pisara a nadie
        let spans: Vec<(String, f64, f64, f64)> = clips
            .iter()
            .enumerate()
            .map(|(i, (t, clip, job))| match clip["peak"].as_f64() {
                Some(peak) => (clip["vod"]["file"].as_str().or(clip["source"].as_str()).unwrap_or("").to_string(), t - peak, job.start, job.end),
                None => (format!("suelto {i}"), 0.0, job.start, job.end),
            })
            .collect();
        let starts = crate::clip_long::without_overlap(&spans);
        let last = starts.iter().rposition(Option::is_some);
        let mut parts = Vec::new();
        for (i, ((_, clip, mut job), start)) in clips.into_iter().zip(starts).enumerate() {
            let Some(start) = start else { continue };
            job.start = start;
            job.cuts.retain(|(_, end)| *end > start);
            job.cuts.iter_mut().for_each(|cut| cut.0 = cut.0.max(start));
            (job.layout, job.fade, job.subs) = ("original".to_string(), true, subs);
            (job.cam, job.game, job.crop) = (None, None, None);
            job.follow.clear();
            if Some(i) != last {
                job.brand.outro = None;
            }
            parts.push((chapter_of(&clip), job));
        }
        if parts.len() < 2 {
            return Err("Elegí al menos dos clips de momentos distintos.".into());
        }
        let count = parts.len();
        let name = if name.trim().is_empty() { "Recopilación" } else { name.trim() }.to_string();
        self.orders.push(Order::Long(Box::new(crate::clip_long::LongJob { name, folder: self.library.exports_dir(), parts, temp: None })));
        Ok(count)
    }

    /// Lo que hace falta para exportar un clip, con lo que tenga guardado.
    pub fn export_job(&self, id: &str, upload: bool) -> Option<ExportJob> {
        let clip = self.library.get(id).cloned()?;
        let editor = &self.settings["editor"];
        let regions = &self.settings["regions"][clip["source"].as_str().unwrap_or("")];
        let edit = &clip["edit"];
        // Un `null` guardado es una zona borrada a propósito: no se reemplaza por la del canal
        let zone_for = |key: &str| edit.get(key).map_or_else(|| zone(&regions[key]), zone);
        let cam = zone_for("cam");
        let mut layout = edit["layout"].as_str().or(editor["layout"].as_str()).unwrap_or("cam_top").to_string();
        let mut crop = zone_for("crop");
        if layout == "cam_top" && cam.is_none() {
            // Sin cámara marcada no hay qué poner arriba: se ve el juego
            layout = "crop".to_string();
            crop = None;
        }
        let duration = clip["duration"].as_f64().unwrap_or(0.0);
        let start = edit["in"].as_f64().unwrap_or(0.0).clamp(0.0, (duration - 0.5).max(0.0));
        let end = edit["out"].as_f64().filter(|o| *o > start).unwrap_or(duration).min(duration);
        let name = name_of(&clip).to_string();
        let cuts = clean_cuts(edit["cuts"].as_array().map_or(&[][..], Vec::as_slice), start, end);
        let upload = upload.then(|| {
            let settings = &self.settings["youtube"];
            let (title, description) = crate::youtube_upload::video_text(&clip, settings);
            UploadPlan { title, description, privacy: settings["privacy"].as_str().unwrap_or("private").to_string() }
        });
        let follow = if edit["follow"] == true && layout == "crop" { track_of(&edit["track"]) } else { Vec::new() };
        Some(ExportJob {
            clip: id.to_string(),
            name,
            src: self.library.file(&clip),
            folder: self.library.exports_dir(),
            layout,
            frame: None,
            start,
            end,
            cam,
            game: zone_for("game"),
            crop,
            quality: editor["quality"].as_str().unwrap_or("alta").to_string(),
            norm: editor["norm"].as_bool().unwrap_or(true),
            fade: editor["fade"].as_bool().unwrap_or(false),
            cuts,
            subs: edit["subs"].as_bool().or(editor["subs"].as_bool()).unwrap_or(true),
            words: serde_json::from_value(edit["words"].clone()).unwrap_or_default(),
            subs_text: edit["subs_text"].as_str().map(str::to_string),
            subs_lines: crate::clip_subs::typed_lines(edit),
            title: edit["title"].as_str().unwrap_or("").trim().to_string(),
            style: editor["style"].as_str().unwrap_or("karaoke").to_string(),
            upper: editor["upper"].as_bool().unwrap_or(false),
            texts: json!({
                "sub_size": edit["sub_size"], "sub_pos": edit["sub_pos"], "title_size": edit["title_size"], "title_pos": edit["title_pos"], "sub_x": edit["sub_x"], "title_x": edit["title_x"],
                "words": editor["words"], "color": editor["color"], "font": editor["font"], "pop": editor["pop"], "notes": edit["notes"],
                "chat": if edit["chat_overlay"] == true { clip["chat"].clone() } else { json!([]) }, "chat_place": editor["chat_place"],
            }),
            follow,
            zooms: crate::clip_timeline::clean_ranges(&edit["zooms"], start, end, 1.0, 3.0),
            speeds: crate::clip_timeline::clean_ranges(&edit["speeds"], start, end, 0.5, 2.0),
            music: edit["music"]["file"].as_str().filter(|f| !f.is_empty()).map(|f| (PathBuf::from(f), edit["music"]["volume"].as_f64().unwrap_or(0.25).clamp(0.0, 1.0))),
            music_span: edit["music"]["s"].as_f64().zip(edit["music"]["e"].as_f64()).filter(|(s, e)| e > s),
            sounds: edit["sounds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| Some((PathBuf::from(s["file"].as_str()?), s["s"].as_f64()?, s["volume"].as_f64().unwrap_or(1.0).clamp(0.0, 1.5))))
                .filter(|(file, at, _)| file.is_file() && *at >= start && *at < end)
                .collect(),
            censor: crate::clip_censor::list_of(editor),
            brand: Brand::read(&self.settings["brand"]),
            model: editor["model"].as_str().unwrap_or("small").to_string(),
            language: editor["language"].as_str().unwrap_or("").to_string(),
            upload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> Clipper {
        let mut settings = default_settings();
        settings["folder"] = json!(std::env::temp_dir().join("clipper_tests_vacia").display().to_string());
        let mut e = Clipper::new(settings);
        e.add_source(SourceState { live: true, span: Some((0.0, 10_000.0)), ..SourceState::starting("kick:ana", "ana") });
        e
    }

    #[test]
    fn una_zona_borrada_no_vuelve_del_canal() {
        let mut e = engine();
        e.settings["regions"]["kick:ana"] = json!({ "cam": [0.0, 0.0, 0.3, 0.3] });
        e.library.clips = vec![json!({ "id": "a", "source": "kick:ana", "duration": 20.0, "edit": { "layout": "cam_top" } })];
        assert!(e.export_job("a", false).unwrap().cam.is_some());
        e.library.clips[0]["edit"]["cam"] = Value::Null;
        let job = e.export_job("a", false).unwrap();
        assert_eq!((job.cam, job.layout.as_str()), (None, "crop"));
    }

    #[test]
    fn si_el_indice_aparece_despues_de_abrir_no_se_pisa() {
        let folder = std::env::temp_dir().join(format!("clipper_tardio_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut late = Library::new(folder.clone());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("viejo.mp4"), "x").unwrap();
        std::fs::write(folder.join(INDEX), r#"{"version":1,"clips":[{"id":"viejo","file":"viejo.mp4","title":"Guardado"},{"id":"perdido","file":"no.mp4"}]}"#).unwrap();
        late.clips = vec![json!({ "id": "nuevo", "file": "viejo.mp4" })];
        late.save().unwrap();
        let read = Library::new(folder.clone());
        assert_eq!(read.clips.iter().map(|c| c["id"].as_str().unwrap()).collect::<Vec<_>>(), ["nuevo", "viejo"]);
        assert_eq!((read.missing.len(), read.get("viejo").unwrap()["title"].as_str()), (1, Some("Guardado")));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn pesa_los_mensajes() {
        assert_eq!(message_weight("!comando"), 0.0);
        assert_eq!(message_weight("hola"), 1.0);
        assert_eq!(message_weight("jajaja"), 2.0);
        assert_eq!(message_weight("CLIP CLIP JAJAJA!!"), 3.5);
    }

    #[test]
    fn detecta_un_pico_y_no_un_chat_tranquilo() {
        let mut d = ChatDetector::new("normal", 45.0);
        let mut found = None;
        for second in 0..120 {
            let now = 1000.0 + f64::from(second);
            if second < 60 && second % 5 == 0 {
                d.add("hola", now, "ana");
            }
            if (60..68).contains(&second) {
                for user in 0..6 {
                    d.add("JAJAJA clip", now, &format!("u{user}"));
                }
            }
            found = found.or(d.tick(now));
            if second < 60 {
                assert!(found.is_none());
            }
        }
        assert!(found.expect("un pico").score > 2.5);
    }

    fn say(e: &mut Clipper, user: &str, text: &str, at: f64) {
        e.on_event(ClipEvent::Chat { source: "kick:ana".into(), user: user.into(), text: text.into(), at }, at);
    }

    #[test]
    fn el_pico_de_risas_lleva_su_nombre() {
        let mut e = engine();
        for second in 0..80 {
            let now = 1000.0 + f64::from(second);
            if second < 60 && second % 3 == 0 {
                say(&mut e, "ana", "hola", now);
            }
            if (60..66).contains(&second) {
                for user in 0..6 {
                    say(&mut e, &format!("u{user}"), if user % 2 == 0 { "JAJAJA" } else { "KEKW" }, now);
                }
            }
            e.tick(now);
        }
        let moment = e.pending.iter().chain(&e.cutting).find(|m| m.reasons == ["chat"]).expect("un pico");
        assert!(moment.label.starts_with("Risas en el chat") || moment.label.contains("ponen"), "{}", moment.label);
    }

    #[test]
    fn muchos_escribiendo_lo_mismo_marcan_un_momento() {
        let mut e = engine();
        e.settings["sensitivity"] = json!("baja");
        e.apply_settings();
        for second in 0..90 {
            let now = 2000.0 + f64::from(second);
            say(&mut e, "ana", "hola", now);
            // Seis personas, una cada dos segundos: el chat casi no se acelera
            if (70..82).contains(&second) && second % 2 == 1 {
                say(&mut e, &format!("u{second}"), "GOLAZOOOO", now);
            }
            e.tick(now);
        }
        let echo: Vec<&Moment> = e.pending.iter().chain(&e.cutting).filter(|m| m.reasons == ["echo"]).collect();
        assert_eq!(echo.len(), 1, "{:?}", e.cutting);
        // En un canal chico no hace falta esperar a los seis
        assert!(echo[0].label.starts_with("3 ponen «GOLAZOOOO»"), "{}", echo[0].label);
        // Con el eco apagado, nada
        let mut off = engine();
        off.settings["echo"] = json!(false);
        for second in 0..12 {
            say(&mut off, &format!("u{second}"), "W", 3000.0 + f64::from(second));
            off.tick(3000.0 + f64::from(second));
        }
        assert!(off.pending.iter().chain(&off.cutting).all(|m| m.reasons != ["echo"]));
    }

    #[test]
    fn la_vara_depende_de_cuanta_gente_escribe() {
        assert_eq!([0, 4, 8, 12, 200].map(|n| people_needed(n, 5)), [2, 2, 3, 5, 5]);
        // El mismo par de risas: en un canal de cuatro es un momento, en uno de cuarenta no
        let spikes = |crowd: i64| {
            let mut d = ChatDetector::new("normal", 45.0);
            (0..150).filter(|second| {
                let now = 1000.0 + *second as f64;
                // Cada uno escribe cada doce segundos, repartidos
                (0..crowd).filter(|user| user % 12 == second % 12).for_each(|user| d.add("hola", now, &format!("u{user}")));
                if (136..139).contains(second) {
                    (0..2).for_each(|user| d.add("JAJAJA", now, &format!("u{user}")));
                }
                d.tick(now).is_some()
            }).count()
        };
        assert_eq!((spikes(4), spikes(40)), (1, 0));
    }

    #[test]
    fn una_sola_persona_nunca_hace_un_pico() {
        let mut d = ChatDetector::new("alta", 45.0);
        for second in 0..120 {
            let now = 1000.0 + f64::from(second);
            if second % 10 == 0 || second > 90 {
                d.add("JAJAJA CLIP", now, "ana");
            }
            assert!(d.tick(now).is_none());
        }
    }

    #[test]
    fn lo_que_se_dice_ordena_nombra_y_recorta() {
        use crate::whisper::Word;
        let folder = std::env::temp_dir().join(format!("clipper_dicho_{}", short_id()));
        let mut e = engine();
        e.library.set_folder(folder.clone());
        let clip = |id: &str, edit: Value| json!({ "id": id, "file": "a.mp4", "source": "kick:ana", "reasons": ["voice"], "score": 4.0, "duration": 45.0, "peak": 35.0, "name": "ana · 20:00", "edit": edit });
        e.library.clips = vec![clip("a", json!({})), clip("b", json!({ "in": 3.0 })), clip("c", json!({}))];
        // Arranca a mitad de una frase, después una pausa y lo bueno
        let words: Vec<Word> = [(0.0, "que"), (0.3, "era"), (2.0, "Bueno."), (34.0, "No"), (34.3, "puede"), (34.6, "ser!")].map(|(s, w)| Word { s, e: s + 0.25, w: w.into(), ..Word::default() }).to_vec();
        for id in ["a", "b"] {
            e.on_event(ClipEvent::Studied { clip: id.into(), words: words.clone() }, 0.0);
        }
        e.on_event(ClipEvent::Studied { clip: "c".into(), words: Vec::new() }, 0.0);
        let get = |id: &str| e.library.get(id).unwrap();
        assert_eq!((name_of(get("a")), get("a")["edit"]["in"].as_f64()), ("No puede ser!", Some(1.75)));
        assert_eq!(get("a")["reasons"], json!(["voice", "talk"]));
        assert_eq!(get("b")["edit"]["in"], 3.0, "lo que recortó una persona no se toca");
        // El grito sin nadie hablando queda atrás
        assert!(e.score_of(get("a")) > 4.5 && e.score_of(get("c")) < 3.0);
        assert!(!crate::clip_auto::touched(&get("a")["edit"]), "el recorte automático no cuenta como edición");
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn un_grito_propio_solo_corta_con_el_replay_prendido() {
        let mut e = engine();
        e.set_own(true);
        let calm: Vec<(f64, f64)> = (0..400).map(|s| (f64::from(s), -30.0)).collect();
        let loud = |from: i32| -> Vec<(f64, f64)> { (from..from + 4).map(|s| (f64::from(s), -5.0)).chain((from + 4..from + 60).map(|s| (f64::from(s), -30.0))).collect() };
        e.on_event(ClipEvent::Loudness { source: OWN.into(), points: calm }, 400.0);
        e.on_event(ClipEvent::Loudness { source: OWN.into(), points: loud(400) }, 460.0);
        assert!(e.pending.is_empty());
        e.on_replay(true, Some(true), 460.0);
        e.on_event(ClipEvent::Loudness { source: OWN.into(), points: loud(460)[..8].to_vec() }, 468.0);
        assert_eq!(e.pending[0].reasons, ["voice"]);
    }

    #[test]
    fn une_momentos_que_se_pisan() {
        let mut e = engine();
        e.clip_now(Some("kick:ana"), 100.0);
        e.clip_now(Some("kick:ana"), 110.0);
        assert_eq!(e.pending.len(), 1);
        assert!(e.pending[0].end() - e.pending[0].start() > 45.0);
    }

    #[test]
    fn corta_cuando_el_video_llega_al_final_del_momento() {
        let mut e = engine();
        e.sources[0].span = Some((0.0, 100.0));
        e.clip_now(Some("kick:ana"), 100.0);
        e.tick(101.0);
        assert!(e.take_orders().is_empty());
        e.sources[0].span = Some((0.0, 200.0));
        e.tick(102.0);
        assert!(matches!(e.take_orders()[0], Order::Cut { .. }));
        assert_eq!(e.cutting.len(), 1);
    }

    #[test]
    fn descarta_si_el_video_no_llega() {
        let mut e = engine();
        e.sources[0].span = None;
        e.clip_now(Some("kick:ana"), 100.0);
        e.tick(400.0);
        assert!(e.pending.is_empty());
        assert!(e.take_logs().iter().any(|l| l.starts_with('×')));
    }

    #[test]
    fn los_regalos_chicos_no_cortan() {
        let mut e = engine();
        e.handle_event("kick:ana", "gift", "ana", 2.0, 10.0);
        assert!(e.pending.is_empty());
        e.handle_event("kick:ana", "gift", "ana", 10.0, 10.0);
        assert_eq!(e.pending[0].label, "ana regaló 10 subs");
    }

    #[test]
    fn sin_camara_marcada_exporta_el_recorte() {
        let mut e = engine();
        e.library.clips.push(json!({ "id": "c1", "file": "c1.mp4", "duration": 30.0, "source": "kick:ana", "edit": { "in": 5.0, "out": 20.0 } }));
        assert!(e.export("c1", false));
        let Order::Export(job) = e.take_orders().remove(0) else { panic!("exportación") };
        assert_eq!((job.layout.as_str(), job.start, job.end), ("crop", 5.0, 20.0));
    }

    #[test]
    fn una_recopilacion_va_en_orden_y_sin_repetir() {
        let mut e = engine();
        let clip = |id: &str, t: f64, title: &str| json!({ "id": id, "file": "a.mp4", "source": "kick:ana", "t": t, "peak": 50.0, "duration": 60.0, "title": title, "label": "Risas", "edit": { "cam": [0.0, 0.0, 0.2, 0.2], "cuts": [[5.0, 9.0], [18.0, 30.0]] } });
        e.library.clips = vec![clip("b", 1040.0, ""), clip("a", 1000.0, "El arranque"), clip("c", 5000.0, "")];
        e.settings["brand"] = json!({ "outro": true, "outro_title": "Chau" });
        let ids = ["b", "a", "c"].map(String::from);
        assert_eq!(e.long_video(&ids, " Mi video ", false), Ok(3));
        let Order::Long(job) = e.take_orders().remove(0) else { panic!("recopilación") };
        assert_eq!((job.name.as_str(), job.parts.iter().map(|p| p.0.as_str()).collect::<Vec<_>>()), ("Mi video", vec!["El arranque", "Risas", "Risas"]));
        let second = &job.parts[1].1;
        assert_eq!((second.start, second.cuts.clone(), second.layout.as_str(), second.cam), (20.0, vec![(20.0, 30.0)], "original", None));
        assert_eq!(job.parts.iter().map(|p| p.1.brand.outro.is_some()).collect::<Vec<_>>(), [false, false, true]);
        assert!(e.long_video(&ids[..1], "", false).is_err());
    }

    #[test]
    fn ordena_los_tramos_quitados() {
        let cuts = [json!([10.0, 12.0]), json!([11.0, 14.0]), json!([1.0, 1.05]), json!([40.0, 90.0])];
        assert_eq!(clean_cuts(&cuts, 0.0, 50.0), [(10.0, 14.0), (40.0, 50.0)]);
        assert!(clean_cuts(&[json!([0.0, 50.0])], 0.0, 50.0).is_empty());
    }

    #[test]
    fn un_grito_en_vivo_marca_un_momento() {
        let mut e = engine();
        let quiet: Vec<(f64, f64)> = (0..400).map(|s| (f64::from(s), -30.0)).collect();
        e.add_loudness("kick:ana", &quiet, 400.0);
        assert!(e.pending.is_empty());
        let loud: Vec<(f64, f64)> = (400..404).map(|s| (f64::from(s), -5.0)).chain((404..408).map(|s| (f64::from(s), -30.0))).collect();
        e.add_loudness("kick:ana", &loud, 408.0);
        assert_eq!(e.pending[0].reasons, ["voice"]);
        assert!(e.pending[0].score >= 4.0);
    }

    #[test]
    fn con_la_voz_apagada_no_escucha() {
        let mut e = engine();
        e.settings["voice"] = json!(false);
        let loud: Vec<(f64, f64)> = (0..400).map(|s| (f64::from(s), -30.0)).chain((400..408).map(|s| (f64::from(s), -5.0))).collect();
        e.add_loudness("kick:ana", &loud, 408.0);
        assert!(e.pending.is_empty());
    }

    #[test]
    fn exportar_lleva_los_subtitulos_y_la_subida() {
        let mut e = engine();
        e.library.clips.push(json!({ "id": "c1", "file": "c1.mp4", "duration": 30.0, "source": "kick:ana", "title": "Jugada", "edit": { "words": [{ "s": 1.0, "e": 2.0, "w": "hola" }], "cuts": [[5.0, 8.0]] } }));
        assert!(e.export("c1", true));
        let Order::Export(job) = e.take_orders().remove(0) else { panic!("exportación") };
        assert_eq!((job.words.len(), job.cuts.clone(), job.subs), (1, vec![(5.0, 8.0)], true));
        assert_eq!(job.upload.unwrap().title, "Jugada");
    }

    #[test]
    fn la_biblioteca_no_pierde_clips_sin_su_video_ni_un_indice_roto() {
        let folder = std::env::temp_dir().join(format!("clipper_tests_{}", short_id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.mp4"), b"x").unwrap();
        std::fs::write(folder.join(INDEX), r#"{"clips":[{"id":"a","file":"a.mp4"},{"id":"b","file":"b.mp4","favorite":true}]}"#).unwrap();
        let mut library = Library::new(folder.clone());
        assert_eq!(library.clips.len(), 1);
        library.update("a", "favorite", json!(true));
        // Vuelve el video que faltaba y con él lo que se sabía de ese clip
        std::fs::write(folder.join("b.mp4"), b"x").unwrap();
        let mut library = Library::new(folder.clone());
        assert_eq!(library.get("b").unwrap()["favorite"], true);

        std::fs::write(folder.join(INDEX), "{roto").unwrap();
        library.set_folder(folder.clone());
        library.save().unwrap();
        let kept = std::fs::read_dir(&folder).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("clips-sin-leer-")).unwrap();
        assert_eq!(std::fs::read_to_string(kept.path()).unwrap(), "{roto");
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn revisar_mueve_el_clip_aprende_y_se_guarda() {
        let folder = std::env::temp_dir().join(format!("clipper_revisar_{}", short_id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut e = engine();
        e.library.set_folder(folder.clone());
        for i in 0..10 {
            std::fs::write(folder.join(format!("{i}.mp4")), b"x").unwrap();
            e.library.clips.push(json!({ "id": i.to_string(), "file": format!("{i}.mp4"), "source": "kick:ana", "reasons": ["voice"], "score": 4.0 }));
        }
        assert_eq!(review_of(&e.library.clips[0]), "");
        for i in 0..9 {
            e.review(&i.to_string(), "discarded").unwrap();
        }
        assert_eq!((e.voices["kick:ana"].bias, e.detectors["kick:ana"].bias), (0.75, 1.0));
        assert_eq!(e.score_of(&e.library.clips[9]), 3.0);
        assert!(e.review("0", "cualquiera").is_err() && e.review("no", "keep").is_err());
        let read = Library::new(folder.clone());
        assert_eq!((review_of(read.get("0").unwrap()), read.taste["kick:ana"]["voice"][1].as_f64()), ("discarded", Some(9.0)));
        // Sin aprender, todo vuelve a pesar lo mismo
        e.settings["learn"] = json!(false);
        e.apply_settings();
        assert_eq!((e.voices["kick:ana"].bias, e.score_of(&e.library.clips[9])), (1.0, 4.0));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn los_clips_de_antes_caen_en_su_bandeja() {
        assert_eq!(review_of(&json!({ "exports": [{ "file": "a" }] })), "keep");
        assert_eq!(review_of(&json!({ "uploads": [{ "video": "a" }], "exports": [{}] })), "published");
        assert_eq!(review_of(&json!({ "favorite": true, "review": "" })), "", "lo elegido a mano manda");
    }

    #[test]
    fn la_placa_y_el_logo_necesitan_algo_para_mostrar() {
        assert_eq!(Brand::read(&default_settings()["brand"]), Brand::default());
        let brand = Brand::read(&json!({ "outro": true, "outro_title": "Seguime", "outro_lines": ["kick.com/ana", " "], "logo": "no_existe.png" }));
        assert_eq!((brand.logo, brand.outro.unwrap().rows.len()), (None, 2));
    }

    #[test]
    fn la_biblioteca_guarda_y_borra_viejos() {
        let folder = std::env::temp_dir().join(format!("clipper_tests_{}", short_id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut library = Library::new(folder.clone());
        let moment = Moment { id: "m".into(), source: "s".into(), t: 100.0, reasons: vec!["manual".into()], score: 0.0, label: String::new(), before: 35.0, after: 10.0, found: 0.0, chat: vec![(70.0, "ana".into(), "hola".into())] };
        let path = library.path_for("c.mp4");
        std::fs::write(&path, b"x").unwrap();
        library.add_clip(&path, "s", "Canal", &moment, 45.0, 0.0);
        assert_eq!(library.clips[0]["chat"][0]["t"], 5.0);
        assert_eq!(Library::new(folder.clone()).clips.len(), 1);
        assert_eq!(library.prune(1, 200_000.0), 1);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(folder);
    }
}

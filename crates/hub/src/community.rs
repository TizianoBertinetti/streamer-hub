//! Votaciones y metas: encuestas, predicciones, metas y rankings que el chat mueve y OBS muestra.
//! Port de `app/community.py`. `tick` se llama una vez por segundo.

use crate::alerts::Alert;
use crate::events::ChatMessage;
use rand::Rng as _;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

pub const POLL_MAX_OPTIONS: usize = 5;
pub const PRED_MAX_OPTIONS: usize = 4;
const POLL_MIN_OPTIONS: usize = 2;
const PRED_MIN_OPTIONS: usize = 2;

pub const GOAL_KINDS: [(&str, &str); 6] =
    [("follow", "Follows"), ("sub", "Suscripciones"), ("gift", "Subs regalados"), ("donation", "Donaciones"), ("bits", "Bits"), ("manual", "A mano")];
pub const BOARDS: [(&str, &str, &str); 5] = [
    ("chat", "Los que más chatean", "mensajes"),
    ("gifts", "Regaladores de subs", "subs"),
    ("donations", "Donadores", "donado"),
    ("bits", "Bits", "bits"),
    ("predictions", "Videntes", "aciertos"),
];
pub const POSITIONS: [&str; 9] = ["top-left", "top", "top-right", "left", "center", "right", "bottom-left", "bottom", "bottom-right"];
pub const ELEMENTS: [(&str, &str); 4] = [("poll", "Encuesta"), ("prediction", "Predicción"), ("goals", "Metas"), ("board", "Ranking")];

pub fn default_settings() -> Value {
    json!({
        "enabled": true,
        "platforms": { "kick": true, "tiktok": true, "twitch": true, "youtube": true },
        "style": "lacquer",
        "poll": { "seconds": 60, "hide_after": 12, "command": "!encuesta" },
        "prediction": { "seconds": 90, "hide_after": 15, "command": "!prediccion" },
        "goals": [],
        "layout": {},
        "leaderboard": {
            "boards": ["chat", "gifts"], "scope": "session", "size": 5, "rotate": 12,
            "ignore": ["nightbot", "botrix", "streamelements", "fossabot", "kickbot"]
        },
        "stats": {}
    })
}

fn default_layout(key: &str) -> Value {
    let pos = match key {
        "goals" => "top-left",
        "board" => "top-right",
        _ => "top",
    };
    json!({ "pos": pos, "mx": 28, "my": 28, "scale": 100 })
}

/// El lugar de cada elemento, completando y acotando lo guardado.
pub fn layout_of(settings: &Value) -> Value {
    let mut out = Map::new();
    for (key, _) in ELEMENTS {
        let mut item = default_layout(key);
        let saved = &settings["layout"][key];
        if let Some(pos) = saved["pos"].as_str().filter(|p| POSITIONS.contains(p)) {
            item["pos"] = json!(pos);
        }
        for (field, low, high) in [("mx", 0, 800), ("my", 0, 500), ("scale", 40, 250)] {
            if let Some(n) = saved[field].as_i64() {
                item[field] = json!(n.clamp(low, high));
            }
        }
        out.insert(key.to_string(), item);
    }
    Value::Object(out)
}

/// «2», «#2», «!2» o el texto exacto de una opción -> índice.
/// Con `numbers_ok` en false (otro juego usa los números) solo valen «!2» y el texto.
pub fn parse_choice(text: &str, options: &[String], numbers_ok: bool) -> Option<usize> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let rest = text.strip_prefix(['!', '#']).unwrap_or(text).trim();
    let mut chars = rest.chars();
    if let (Some(digit), None) = (chars.next(), chars.next()) {
        if let Some(n) = digit.to_digit(10).filter(|_| digit.is_ascii_digit()) {
            if !numbers_ok && !text.starts_with('!') {
                return None;
            }
            return (n as usize).checked_sub(1).filter(|i| *i < options.len());
        }
    }
    let low = text.to_lowercase();
    options.iter().position(|o| o.trim().to_lowercase() == low)
}

/// «¿Cuál juego? | A | B» -> («¿Cuál juego?», [A, B]).
pub fn split_question(text: &str) -> (String, Vec<String>) {
    let mut parts = text.split('|').map(str::trim).filter(|p| !p.is_empty()).map(str::to_string);
    let question = parts.next().unwrap_or_default();
    (question, parts.collect())
}

fn percent(votes: u64, total: u64) -> u64 {
    if total == 0 { 0 } else { (100.0 * votes as f64 / total as f64).round() as u64 }
}

/// Un número como lo muestra el overlay: entero si no tiene decimales.
fn number(n: f64) -> Value {
    if n.fract() == 0.0 { json!(n as i64) } else { json!((n * 100.0).round() / 100.0) }
}

/// Una encuesta o una predicción.
#[derive(Debug, Clone, PartialEq)]
pub struct Vote {
    pub state: String,
    pub question: String,
    pub options: Vec<String>,
    pub votes: Vec<u64>,
    pub left: i64,
    pub total: i64,
    pub winner: Option<usize>,
    pub hits: usize,
}

impl Vote {
    fn new(question: String, options: Vec<String>, seconds: i64) -> Self {
        let votes = vec![0; options.len()];
        Vote { state: "open".into(), question, options, votes, left: seconds, total: seconds, winner: None, hits: 0 }
    }

    pub fn total_votes(&self) -> u64 {
        self.votes.iter().sum()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    name: String,
    n: f64,
}

pub struct Community {
    pub settings: Value,
    /// Otro juego (Chaos Mod) está usando los números del chat.
    pub numbers_blocked: bool,
    pub poll: Option<Vote>,
    pub pred: Option<Vote>,
    session: HashMap<&'static str, HashMap<String, Entry>>,
    poll_voters: HashMap<String, usize>,
    pred_voters: HashMap<String, usize>,
    poll_hide: i64,
    pred_hide: i64,
    dirty: bool,
    stats_dirty: bool,
    outgoing: bool,
    logs: Vec<String>,
    hits: Vec<(String, String)>,
}

impl Community {
    pub fn new(settings: Value) -> Self {
        Community {
            settings,
            numbers_blocked: false,
            poll: None,
            pred: None,
            session: BOARDS.iter().map(|(k, _, _)| (*k, HashMap::new())).collect(),
            poll_voters: HashMap::new(),
            pred_voters: HashMap::new(),
            poll_hide: 0,
            pred_hide: 0,
            dirty: false,
            stats_dirty: false,
            outgoing: true,
            logs: Vec::new(),
            hits: Vec::new(),
        }
    }

    pub fn enabled(&self) -> bool {
        self.settings["enabled"].as_bool().unwrap_or(true)
    }

    /// Cambió algo en los ajustes (las metas y los puntajes los lleva el motor).
    pub fn apply_settings(&mut self, values: &Value) {
        if let Some(values) = values.as_object() {
            for (key, value) in values {
                if key != "goals" && key != "stats" {
                    self.settings[key] = value.clone();
                }
            }
        }
        self.outgoing = true;
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    pub fn take_outgoing(&mut self) -> bool {
        std::mem::take(&mut self.outgoing)
    }

    /// true si hay metas o puntajes por guardar.
    pub fn take_stats_dirty(&mut self) -> bool {
        std::mem::take(&mut self.stats_dirty)
    }

    /// Quienes acertaron la última predicción: (plataforma, usuario).
    pub fn take_hits(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.hits)
    }

    fn log(&mut self, line: impl Into<String>) {
        self.logs.push(line.into());
    }

    fn emit_now(&mut self) {
        self.dirty = false;
        self.outgoing = true;
    }

    fn setting(&self, section: &str, key: &str, default: i64) -> i64 {
        self.settings[section][key].as_i64().unwrap_or(default)
    }

    pub fn tick(&mut self) {
        let mut changed = self.dirty;
        match self.poll.as_ref().map(|p| p.state == "open") {
            Some(true) => {
                changed = true;
                let left = self.poll.as_mut().map_or(0, |p| {
                    p.left -= 1;
                    p.left
                });
                if left <= 0 {
                    self.close_poll();
                }
            }
            Some(false) if self.poll_hide > 0 => {
                self.poll_hide -= 1;
                if self.poll_hide == 0 {
                    self.poll = None;
                    changed = true;
                }
            }
            _ => {}
        }
        match self.pred.as_ref().map(|p| p.state.clone()).as_deref() {
            Some("open") => {
                changed = true;
                let left = self.pred.as_mut().map_or(0, |p| {
                    p.left -= 1;
                    p.left
                });
                if left <= 0 {
                    self.lock_prediction();
                }
            }
            Some("resolved") if self.pred_hide > 0 => {
                self.pred_hide -= 1;
                if self.pred_hide == 0 {
                    self.pred = None;
                    changed = true;
                }
            }
            _ => {}
        }
        if changed {
            self.emit_now();
        }
    }

    pub fn start_poll(&mut self, question: &str, options: Vec<String>, seconds: Option<i64>) -> bool {
        let options: Vec<String> = options.iter().map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).collect();
        let question = question.trim();
        if question.is_empty() || !(POLL_MIN_OPTIONS..=POLL_MAX_OPTIONS).contains(&options.len()) {
            return false;
        }
        if self.poll.as_ref().is_some_and(|p| p.state == "open") {
            return false;
        }
        let seconds = seconds.unwrap_or_else(|| self.setting("poll", "seconds", 60)).max(5);
        self.poll = Some(Vote::new(question.to_string(), options, seconds));
        self.poll_voters.clear();
        self.poll_hide = 0;
        self.log(format!("Encuesta abierta: {question}"));
        self.emit_now();
        true
    }

    pub fn close_poll(&mut self) {
        let hide = self.setting("poll", "hide_after", 12).max(3);
        let Some(poll) = self.poll.as_mut().filter(|p| p.state == "open") else { return };
        poll.state = "closed".into();
        poll.left = 0;
        let total = poll.total_votes();
        let top = poll.votes.iter().copied().max().unwrap_or(0);
        let names: Vec<&str> = poll.options.iter().zip(&poll.votes).filter(|(_, v)| **v == top).map(|(o, _)| o.as_str()).collect();
        let line = if total > 0 { format!("Encuesta cerrada: ganó {} ({top} de {total} votos)", names.join(" / ")) } else { "Encuesta cerrada sin votos.".to_string() };
        self.poll_hide = hide;
        self.log(line);
        self.emit_now();
    }

    pub fn cancel_poll(&mut self) {
        if self.poll.take().is_some() {
            self.poll_voters.clear();
            self.poll_hide = 0;
            self.log("Encuesta cancelada.");
            self.emit_now();
        }
    }

    pub fn start_prediction(&mut self, question: &str, options: Vec<String>, seconds: Option<i64>) -> bool {
        let options: Vec<String> = options.iter().map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).collect();
        let question = question.trim();
        if question.is_empty() || !(PRED_MIN_OPTIONS..=PRED_MAX_OPTIONS).contains(&options.len()) {
            return false;
        }
        if self.pred.as_ref().is_some_and(|p| p.state == "open" || p.state == "locked") {
            return false;
        }
        let seconds = seconds.unwrap_or_else(|| self.setting("prediction", "seconds", 90)).max(5);
        self.pred = Some(Vote::new(question.to_string(), options, seconds));
        self.pred_voters.clear();
        self.pred_hide = 0;
        self.log(format!("Predicción abierta: {question}"));
        self.emit_now();
        true
    }

    pub fn lock_prediction(&mut self) {
        let Some(pred) = self.pred.as_mut().filter(|p| p.state == "open") else { return };
        pred.state = "locked".into();
        pred.left = 0;
        let total = pred.total_votes();
        self.log(format!("Predicción cerrada: {total} votos. Falta marcar el resultado."));
        self.emit_now();
    }

    /// Marca la opción correcta. Devuelve cuántos acertaron (None si no se pudo).
    pub fn resolve_prediction(&mut self, winner: usize) -> Option<usize> {
        let hide = self.setting("prediction", "hide_after", 15).max(3);
        let pred = self.pred.as_mut().filter(|p| (p.state == "open" || p.state == "locked") && winner < p.options.len())?;
        pred.state = "resolved".into();
        pred.winner = Some(winner);
        pred.left = 0;
        let name = pred.options[winner].clone();
        let hits: Vec<String> = self.pred_voters.iter().filter(|(_, i)| **i == winner).map(|(v, _)| v.clone()).collect();
        pred.hits = hits.len();
        self.pred_hide = hide;
        for voter in &hits {
            let (platform, user) = voter.split_once(':').unwrap_or(("", voter));
            self.bump("predictions", platform, user, 1.0);
            self.hits.push((platform.to_string(), user.to_string()));
        }
        self.log(format!("Predicción resuelta: «{name}», acertaron {}.", hits.len()));
        self.emit_now();
        Some(hits.len())
    }

    pub fn cancel_prediction(&mut self) {
        if self.pred.take().is_some() {
            self.pred_voters.clear();
            self.pred_hide = 0;
            self.log("Predicción cancelada.");
            self.emit_now();
        }
    }

    pub fn goals(&self) -> Vec<Value> {
        self.settings["goals"].as_array().cloned().unwrap_or_default()
    }

    fn after_goals(&mut self) {
        self.stats_dirty = true;
        self.emit_now();
    }

    pub fn add_goal(&mut self, label: &str, kind: &str, target: i64) -> Option<Value> {
        let label = label.trim();
        if label.is_empty() || target < 1 || !GOAL_KINDS.iter().any(|(k, _)| *k == kind) {
            return None;
        }
        let id = format!("{:08x}", rand::rng().random::<u32>());
        let goal = json!({ "id": id, "label": label, "kind": kind, "target": target, "current": 0, "done": false });
        if !self.settings["goals"].is_array() {
            self.settings["goals"] = json!([]);
        }
        self.settings["goals"].as_array_mut()?.push(goal.clone());
        self.after_goals();
        Some(goal)
    }

    pub fn remove_goal(&mut self, id: &str) {
        if let Some(goals) = self.settings["goals"].as_array_mut() {
            goals.retain(|g| g["id"] != id);
        }
        self.after_goals();
    }

    pub fn reset_goal(&mut self, id: &str) {
        if let Some(goals) = self.settings["goals"].as_array_mut() {
            for goal in goals.iter_mut().filter(|g| g["id"] == id) {
                goal["current"] = json!(0);
                goal["done"] = json!(false);
            }
        }
        self.after_goals();
    }

    pub fn add_to_goal(&mut self, id: &str, amount: f64) {
        self.advance(|goal| goal["id"] == id, amount);
        self.after_goals();
    }

    /// Avanza las metas elegidas. Devuelve si tocó alguna.
    fn advance(&mut self, matches: impl Fn(&Value) -> bool, amount: f64) -> bool {
        let mut touched = false;
        let mut reached = Vec::new();
        if let Some(goals) = self.settings["goals"].as_array_mut() {
            for goal in goals.iter_mut().filter(|g| matches(g)) {
                touched = true;
                let current = (goal["current"].as_f64().unwrap_or(0.0) + amount).max(0.0);
                goal["current"] = number(current);
                let done = current >= goal["target"].as_f64().unwrap_or(1.0);
                if done && !goal["done"].as_bool().unwrap_or(false) {
                    reached.push(goal["label"].as_str().unwrap_or("").to_string());
                }
                goal["done"] = json!(done);
            }
        }
        for label in reached {
            self.log(format!("¡Meta cumplida: {label}!"));
        }
        touched
    }

    fn bump(&mut self, board: &'static str, platform: &str, user: &str, amount: f64) {
        let user = user.trim();
        if user.is_empty() || amount <= 0.0 {
            return;
        }
        let key = format!("{platform}:{}", user.to_lowercase());
        let entry = self.session.entry(board).or_default().entry(key.clone()).or_insert(Entry { name: user.to_string(), n: 0.0 });
        entry.name = user.to_string();
        entry.n += amount;
        if !self.settings["stats"].is_object() {
            self.settings["stats"] = json!({});
        }
        let saved = &mut self.settings["stats"][board][&key];
        let n = saved["n"].as_f64().unwrap_or(0.0) + amount;
        *saved = json!({ "name": user, "n": number(n) });
        self.stats_dirty = true;
        self.dirty = true;
    }

    /// Los puestos de un ranking: (nombre, valor).
    pub fn leaderboard(&self, board: &str, size: Option<usize>) -> Vec<(String, Value)> {
        let size = size.unwrap_or(self.settings["leaderboard"]["size"].as_u64().unwrap_or(5) as usize);
        let mut rows: Vec<Entry> = if self.settings["leaderboard"]["scope"].as_str().unwrap_or("session") == "session" {
            self.session.get(board).map(|m| m.values().cloned().collect()).unwrap_or_default()
        } else {
            self.settings["stats"][board]
                .as_object()
                .map(|m| m.values().map(|e| Entry { name: e["name"].as_str().unwrap_or("").to_string(), n: e["n"].as_f64().unwrap_or(0.0) }).collect())
                .unwrap_or_default()
        };
        rows.sort_by(|a, b| b.n.total_cmp(&a.n).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        rows.into_iter().take(size).map(|e| (e.name, number(e.n))).collect()
    }

    pub fn reset_leaderboard(&mut self, session: bool) {
        if session {
            self.session.values_mut().for_each(HashMap::clear);
        } else {
            self.settings["stats"] = json!({});
        }
        self.after_goals();
    }

    fn ignored(&self, user: &str) -> bool {
        let user = user.trim().to_lowercase();
        self.settings["leaderboard"]["ignore"].as_array().is_some_and(|list| list.iter().any(|u| u.as_str().is_some_and(|u| u.trim().to_lowercase() == user)))
    }

    fn platform_ok(&self, platform: &str) -> bool {
        self.settings["platforms"][platform].as_bool().unwrap_or(true)
    }

    pub fn handle_chat(&mut self, message: &ChatMessage) {
        let platform = message.platform.key();
        if !self.enabled() || !self.platform_ok(platform) || message.kind.as_deref() == Some("reward") {
            return;
        }
        let (user, text) = (message.username.trim(), message.message.trim());
        if user.is_empty() || text.is_empty() || self.mod_command(message, text) {
            return;
        }
        let voted = self.vote(platform, user, text);
        if !voted && !text.starts_with('!') && !self.ignored(user) {
            self.bump("chat", platform, user, 1.0);
        }
    }

    fn vote(&mut self, platform: &str, user: &str, text: &str) -> bool {
        let voter = format!("{platform}:{}", user.to_lowercase());
        let numbers_ok = !self.numbers_blocked;
        let mut counted = false;
        for (vote, voters) in [(&mut self.poll, &mut self.poll_voters), (&mut self.pred, &mut self.pred_voters)] {
            let Some(vote) = vote.as_mut().filter(|v| v.state == "open") else { continue };
            if let Some(index) = parse_choice(text, &vote.options, numbers_ok) {
                if !voters.contains_key(&voter) {
                    voters.insert(voter.clone(), index);
                    vote.votes[index] += 1;
                    self.dirty = true;
                    counted = true;
                }
            }
        }
        counted
    }

    /// !encuesta y !prediccion para mods (y el dueño del canal).
    fn mod_command(&mut self, message: &ChatMessage, text: &str) -> bool {
        let low = text.to_lowercase();
        let poll = self.settings["poll"]["command"].as_str().unwrap_or("!encuesta").to_lowercase();
        let pred = self.settings["prediction"]["command"].as_str().unwrap_or("!prediccion").to_lowercase();
        for (command, is_poll) in [(poll, true), (pred, false)] {
            if command.is_empty() || !(low == command || low.starts_with(&format!("{command} "))) {
                continue;
            }
            // Sin permiso se ignora, pero tampoco cuenta como charla
            if !crate::tts::is_mod(&message.badges) {
                return true;
            }
            let rest: String = text.chars().skip(command.chars().count()).collect();
            let rest = rest.trim();
            let word = rest.to_lowercase();
            if is_poll {
                match word.as_str() {
                    "cancelar" | "cancel" => self.cancel_poll(),
                    "cerrar" | "terminar" | "fin" => self.close_poll(),
                    _ => {
                        let (question, options) = split_question(rest);
                        if !self.start_poll(&question, options, None) {
                            self.log("!encuesta: pregunta | opción | opción (de 2 a 5 opciones).");
                        }
                    }
                }
            } else {
                let last = word.split_whitespace().last().and_then(|w| w.parse::<usize>().ok());
                match (word.as_str(), last) {
                    ("cancelar" | "cancel", _) => self.cancel_prediction(),
                    ("cerrar" | "lock", _) => self.lock_prediction(),
                    (w, Some(n)) if n > 0 && !w.contains('|') && (w.starts_with("ganador") || w.starts_with("resultado")) => {
                        self.resolve_prediction(n - 1);
                    }
                    _ => {
                        let (question, options) = split_question(rest);
                        if !self.start_prediction(&question, options, None) {
                            self.log("!prediccion: pregunta | opción | opción (de 2 a 4 opciones).");
                        }
                    }
                }
            }
            return true;
        }
        false
    }

    /// Follows, subs, regalos, donaciones y bits: avanzan metas y rankings.
    pub fn handle_alert(&mut self, alert: &Alert) {
        if !self.enabled() || !self.platform_ok(&alert.platform) {
            return;
        }
        let kind = match alert.kind.as_str() {
            "follow" => "follow",
            "sub" | "resub" => "sub",
            // En TikTok un «gift» es un regalo virtual (una rosa), no una suscripción
            "gift" if alert.platform != "tiktok" => "gift",
            "donation" => "donation",
            "bits" => "bits",
            _ => return,
        };
        let amount = if matches!(kind, "follow" | "sub") || alert.amount == 0.0 { 1.0 } else { alert.amount };
        let touched = self.advance(|goal| goal["kind"] == kind, amount);
        let board = match kind {
            "gift" => Some("gifts"),
            "donation" => Some("donations"),
            "bits" => Some("bits"),
            _ => None,
        };
        if let Some(board) = board.filter(|_| !alert.username.is_empty() && !self.ignored(&alert.username)) {
            self.bump(board, &alert.platform, &alert.username, amount);
        }
        if touched {
            self.after_goals();
        }
    }

    fn vote_options(vote: &Vote, winner: impl Fn(usize, u64) -> bool) -> Vec<Value> {
        let total = vote.total_votes();
        vote.options
            .iter()
            .zip(&vote.votes)
            .enumerate()
            .map(|(i, (name, votes))| json!({ "name": name, "votes": votes, "pct": percent(*votes, total), "winner": winner(i, *votes) }))
            .collect()
    }

    fn poll_view(&self) -> Value {
        let Some(p) = &self.poll else { return Value::Null };
        let total = p.total_votes();
        let top = p.votes.iter().copied().max().unwrap_or(0);
        let options = Self::vote_options(p, |_, votes| p.state == "closed" && total > 0 && votes == top);
        json!({ "state": p.state, "question": p.question, "left": p.left, "total": p.total, "totalVotes": total, "options": options })
    }

    fn prediction_view(&self) -> Value {
        let Some(p) = &self.pred else { return Value::Null };
        let options = Self::vote_options(p, |i, _| p.winner == Some(i));
        json!({ "state": p.state, "question": p.question, "left": p.left, "total": p.total, "totalVotes": p.total_votes(), "hits": p.hits, "options": options })
    }

    pub fn overlay_state(&self) -> Value {
        let board = &self.settings["leaderboard"];
        let chosen: Vec<&str> = board["boards"].as_array().map(|l| l.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let mut boards: Vec<_> = BOARDS.iter().filter(|(k, _, _)| chosen.contains(k)).collect();
        if boards.is_empty() {
            boards.push(&BOARDS[0]);
        }
        let boards: Vec<Value> = boards
            .iter()
            .map(|(key, title, unit)| {
                let rows: Vec<Value> = self.leaderboard(key, None).into_iter().map(|(name, value)| json!({ "name": name, "value": value })).collect();
                json!({ "key": key, "title": title, "unit": unit, "rows": rows })
            })
            .collect();
        let goals: Vec<Value> = self
            .goals()
            .iter()
            .map(|g| json!({ "id": g["id"], "label": g["label"], "kind": g["kind"], "target": g["target"], "current": g["current"], "done": g["done"].as_bool().unwrap_or(false) }))
            .collect();
        json!({
            "enabled": self.enabled(),
            "style": self.settings["style"].as_str().unwrap_or("lacquer"),
            "layout": layout_of(&self.settings),
            "poll": self.poll_view(),
            "prediction": self.prediction_view(),
            "goals": goals,
            "leaderboard": {
                "scope": board["scope"].as_str().unwrap_or("session"),
                "rotate": board["rotate"].as_i64().unwrap_or(12),
                "boards": boards,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::{format as alert, AlertInput};
    use crate::events::Platform;

    fn engine() -> Community {
        Community::new(default_settings())
    }

    fn chat(user: &str, text: &str) -> ChatMessage {
        ChatMessage::plain(Platform::Kick, user.into(), "#fff".into(), text.into(), vec![])
    }

    fn moderator(text: &str) -> ChatMessage {
        ChatMessage { badges: vec![json!({ "type": "moderator" })], ..chat("mod", text) }
    }

    fn options(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn entiende_los_votos() {
        let list = options(&["Terror", "Carreras"]);
        assert_eq!(parse_choice("2", &list, true), Some(1));
        assert_eq!(parse_choice("#1", &list, true), Some(0));
        assert_eq!(parse_choice("!2", &list, false), Some(1));
        assert_eq!(parse_choice("2", &list, false), None);
        assert_eq!(parse_choice("carreras", &list, false), Some(1));
        assert_eq!(parse_choice("7", &list, true), None);
        assert_eq!(parse_choice("hola", &list, true), None);
    }

    #[test]
    fn separa_pregunta_y_opciones() {
        assert_eq!(split_question("¿Qué? | A |  | B"), ("¿Qué?".to_string(), options(&["A", "B"])));
        assert_eq!(split_question(""), (String::new(), vec![]));
    }

    #[test]
    fn la_encuesta_cuenta_un_voto_por_persona_y_se_cierra_sola() {
        let mut e = engine();
        assert!(e.start_poll("¿Qué?", options(&["A", "B"]), Some(5)));
        assert!(!e.start_poll("Otra", options(&["A", "B"]), None));
        e.handle_chat(&chat("ana", "1"));
        e.handle_chat(&chat("ana", "2"));
        e.handle_chat(&chat("beto", "2"));
        assert_eq!(e.poll.as_ref().unwrap().votes, vec![1, 1]);
        for _ in 0..5 {
            e.tick();
        }
        assert_eq!(e.poll.as_ref().unwrap().state, "closed");
        for _ in 0..12 {
            e.tick();
        }
        assert!(e.poll.is_none());
    }

    #[test]
    fn la_prediccion_premia_a_los_que_acertaron() {
        let mut e = engine();
        e.start_prediction("¿Gana?", options(&["Sí", "No"]), Some(30));
        e.handle_chat(&chat("Ana", "1"));
        e.handle_chat(&chat("beto", "2"));
        e.lock_prediction();
        e.handle_chat(&chat("cami", "1"));
        assert_eq!(e.resolve_prediction(0), Some(1));
        assert_eq!(e.take_hits(), vec![("kick".to_string(), "ana".to_string())]);
        assert_eq!(e.leaderboard("predictions", None)[0].1, json!(1));
    }

    #[test]
    fn los_mods_la_manejan_desde_el_chat() {
        let mut e = engine();
        e.handle_chat(&chat("ana", "!encuesta ¿Qué? | A | B"));
        assert!(e.poll.is_none());
        e.handle_chat(&moderator("!encuesta ¿Qué? | A | B"));
        assert_eq!(e.poll.as_ref().unwrap().question, "¿Qué?");
        e.handle_chat(&moderator("!encuesta cancelar"));
        assert!(e.poll.is_none());
        e.handle_chat(&moderator("!prediccion ¿Gana? | Sí | No"));
        e.handle_chat(&moderator("!prediccion ganador 2"));
        assert_eq!(e.pred.as_ref().unwrap().winner, Some(1));
    }

    #[test]
    fn las_metas_avanzan_con_los_eventos() {
        let mut e = engine();
        let goal = e.add_goal("Regalos", "gift", 5).unwrap();
        assert!(e.add_goal("", "gift", 5).is_none());
        e.handle_alert(&alert(AlertInput { kind: "gift", platform: "kick", username: "ana".into(), amount: Some(5.0), ..Default::default() }));
        assert_eq!(e.goals()[0]["done"], true);
        assert_eq!(e.leaderboard("gifts", None)[0], ("ana".to_string(), json!(5)));
        e.add_to_goal(goal["id"].as_str().unwrap(), -1.0);
        assert_eq!((e.goals()[0]["current"].as_i64(), e.goals()[0]["done"].as_bool()), (Some(4), Some(false)));
    }

    #[test]
    fn los_regalos_de_tiktok_no_son_subs_regaladas() {
        let mut e = engine();
        e.add_goal("Regalos", "gift", 5).unwrap();
        e.handle_alert(&alert(AlertInput { kind: "gift", platform: "tiktok", username: "ana".into(), amount: Some(20.0), ..Default::default() }));
        assert_eq!(e.goals()[0]["current"], 0);
        assert!(e.leaderboard("gifts", None).is_empty());
    }

    #[test]
    fn el_ranking_ignora_comandos_y_bots() {
        let mut e = engine();
        e.handle_chat(&chat("ana", "hola"));
        e.handle_chat(&chat("ana", "!comando"));
        e.handle_chat(&chat("nightbot", "publicidad"));
        assert_eq!(e.leaderboard("chat", None), vec![("ana".to_string(), json!(1))]);
    }

    #[test]
    fn el_lugar_se_completa_y_se_acota() {
        let mut settings = default_settings();
        settings["layout"] = json!({ "poll": { "pos": "center", "mx": 9999 }, "goals": { "pos": "marte" } });
        let layout = layout_of(&settings);
        assert_eq!((layout["poll"]["pos"].as_str(), layout["poll"]["mx"].as_i64()), (Some("center"), Some(800)));
        assert_eq!(layout["goals"]["pos"], "top-left");
    }

    #[test]
    fn el_overlay_recibe_todo_junto() {
        let mut e = engine();
        e.start_poll("¿Qué?", options(&["A", "B"]), Some(30));
        e.handle_chat(&chat("ana", "1"));
        let state = e.overlay_state();
        assert_eq!(state["poll"]["options"][0]["pct"], 100);
        assert_eq!(state["leaderboard"]["boards"].as_array().unwrap().len(), 2);
    }
}

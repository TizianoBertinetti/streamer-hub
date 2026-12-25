//! Puntos del canal y sorteos del chat. Port de `app/points.py` y `app/giveaway.py`.

use crate::alerts::Alert;
use crate::events::ChatMessage;
use crate::tts::{has_permission, is_sub};
use rand::Rng as _;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const COMMAND_COOLDOWN: f64 = 10.0;

pub fn default_settings() -> Value {
    json!({
        "enabled": true, "name": "puntos", "per_message": 10, "cooldown": 60,
        "follow": 50, "sub": 500, "gift": 300, "raid": 200, "prediction": 200,
        "casino_cost": 0, "casino_win": 100, "command": "!puntos", "give_command": "!dar", "announce": true,
        "ignore": ["nightbot", "botrix", "streamelements", "fossabot", "kickbot"]
    })
}

pub fn default_giveaway() -> Value {
    json!({ "keyword": "!sorteo", "who": "all", "sub_tickets": 2, "cost": 0, "alert": true, "announce": true })
}

/// 1234567 -> «1.234.567».
pub fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(digit);
    }
    if n < 0 { format!("-{out}") } else { out }
}

#[derive(Debug, Clone, PartialEq)]
struct Balance {
    name: String,
    n: i64,
}

fn clean_user(user: &str) -> &str {
    user.trim().trim_start_matches('@')
}

fn key(platform: &str, user: &str) -> String {
    format!("{platform}:{}", clean_user(user).to_lowercase())
}

pub struct Points {
    pub settings: Value,
    path: Option<PathBuf>,
    balances: HashMap<String, Balance>,
    last_earn: HashMap<String, f64>,
    last_command: HashMap<String, f64>,
    dirty: bool,
    logs: Vec<String>,
    says: Vec<String>,
}

impl Points {
    /// `legacy`: los saldos de la app en Python, que se leen una sola vez si acá no hay nada.
    pub fn new(settings: Value, path: Option<PathBuf>, legacy: Option<&Path>) -> Self {
        let mut engine = Points { settings, path, balances: HashMap::new(), last_earn: HashMap::new(), last_command: HashMap::new(), dirty: false, logs: Vec::new(), says: Vec::new() };
        let (own, damaged) = engine.path.as_deref().map_or((None, false), crate::store::load_state);
        if damaged {
            engine.logs.push(format!("△ El archivo de los puntos estaba dañado: {}. Quedó aparte como points.json.danado.", if own.is_some() { "se usa la copia anterior" } else { "no había copia anterior" }));
        }
        if !engine.load(own) {
            let legacy = legacy.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok());
            engine.dirty = engine.load(legacy);
        }
        engine
    }

    fn load(&mut self, data: Option<Value>) -> bool {
        let Some(items) = data.as_ref().and_then(Value::as_object) else { return false };
        self.balances = items
            .iter()
            .filter(|(_, v)| v.is_object())
            .map(|(k, v)| (k.clone(), Balance { name: v["name"].as_str().unwrap_or("").to_string(), n: v["n"].as_i64().unwrap_or(0) }))
            .collect();
        true
    }

    /// Guarda si hubo cambios. Devuelve el error para mostrarlo.
    pub fn save(&mut self) -> Result<(), String> {
        let Some(path) = self.path.clone().filter(|_| self.dirty) else { return Ok(()) };
        let data: serde_json::Map<String, Value> = self.balances.iter().map(|(k, b)| (k.clone(), json!({ "name": b.name, "n": b.n }))).collect();
        crate::store::save_state(&path, &Value::Object(data))?;
        self.dirty = false;
        Ok(())
    }

    pub fn enabled(&self) -> bool {
        self.settings["enabled"].as_bool().unwrap_or(true)
    }

    pub fn unit(&self) -> String {
        self.settings["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("puntos").to_string()
    }

    fn int(&self, name: &str) -> i64 {
        self.settings[name].as_i64().unwrap_or(0)
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    /// Lo que habría que contestar en el chat.
    pub fn take_says(&mut self) -> Vec<String> {
        std::mem::take(&mut self.says)
    }

    pub fn balance(&self, platform: &str, user: &str) -> i64 {
        self.balances.get(&key(platform, user)).map_or(0, |b| b.n)
    }

    /// Suma (o resta) puntos; el saldo nunca baja de cero. Devuelve el saldo nuevo.
    pub fn add(&mut self, platform: &str, user: &str, amount: i64) -> i64 {
        let user = clean_user(user);
        if user.is_empty() || amount == 0 {
            return self.balance(platform, user);
        }
        let entry = self.balances.entry(key(platform, user)).or_insert(Balance { name: user.to_string(), n: 0 });
        entry.name = user.to_string();
        entry.n = (entry.n + amount).max(0);
        self.dirty = true;
        entry.n
    }

    /// Cobra si le alcanza. Con 0 o con los puntos apagados, siempre pasa.
    pub fn spend(&mut self, platform: &str, user: &str, amount: i64) -> bool {
        if amount <= 0 || !self.enabled() {
            return true;
        }
        if self.balance(platform, user) < amount {
            return false;
        }
        self.add(platform, user, -amount);
        true
    }

    /// Como `spend`, y dice cuánto se cobró de verdad: 0 con los puntos apagados. `None`: no le alcanza.
    pub fn charge(&mut self, platform: &str, user: &str, amount: i64) -> Option<i64> {
        let cost = if self.enabled() { amount.max(0) } else { 0 };
        self.spend(platform, user, cost).then_some(cost)
    }

    /// La clave de alguien del que solo se sabe el nombre (el que más puntos tiene con ese nombre).
    pub fn find(&self, user: &str) -> Option<String> {
        let name = clean_user(user).to_lowercase();
        self.balances.iter().filter(|(k, _)| k.split_once(':').is_some_and(|(_, n)| n == name)).max_by_key(|(_, b)| b.n).map(|(k, _)| k.clone())
    }

    pub fn top(&self, count: usize) -> Vec<(String, i64)> {
        let mut rows: Vec<&Balance> = self.balances.values().filter(|b| b.n > 0).collect();
        rows.sort_by(|a, b| b.n.cmp(&a.n).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        rows.into_iter().take(count).map(|b| (b.name.clone(), b.n)).collect()
    }

    pub fn reset(&mut self) -> Result<(), String> {
        self.balances.clear();
        self.dirty = true;
        self.save()
    }

    fn ignored(&self, user: &str) -> bool {
        let user = user.trim().to_lowercase();
        self.settings["ignore"].as_array().is_some_and(|l| l.iter().any(|u| u.as_str().is_some_and(|u| u.trim().to_lowercase() == user)))
    }

    pub fn handle_chat(&mut self, message: &ChatMessage, now: f64) {
        if !self.enabled() || message.kind.as_deref() == Some("reward") {
            return;
        }
        let (platform, user, text) = (message.platform.key(), message.username.trim(), message.message.trim());
        if user.is_empty() || text.is_empty() || self.ignored(user) {
            return;
        }
        let id = key(platform, user);
        let words: Vec<&str> = text.split_whitespace().collect();
        let command = words[0].to_lowercase();
        if command == self.settings["command"].as_str().unwrap_or("!puntos").to_lowercase() {
            // Que no se pueda inundar el chat con respuestas
            if now - self.last_command.get(&id).copied().unwrap_or(f64::NEG_INFINITY) >= COMMAND_COOLDOWN {
                self.last_command.insert(id, now);
                self.says.push(format!("@{user} tenés {} {}.", self.balance(platform, user), self.unit()));
            }
            return;
        }
        if command == self.settings["give_command"].as_str().unwrap_or("!dar").to_lowercase() {
            self.give(platform, user, &words[1..]);
            return;
        }
        if text.starts_with('!') {
            return;
        }
        // Chatear da puntos, pero una sola vez cada tanto: mandar más mensajes no suma más
        let cooldown = self.settings["cooldown"].as_f64().unwrap_or(60.0);
        if now - self.last_earn.get(&id).copied().unwrap_or(f64::NEG_INFINITY) >= cooldown {
            self.last_earn.insert(id, now);
            self.add(platform, user, self.int("per_message"));
        }
    }

    fn give(&mut self, platform: &str, user: &str, args: &[&str]) {
        let [target, amount, ..] = args else { return };
        let target = target.trim_start_matches('@');
        let Ok(amount) = amount.parse::<i64>() else { return };
        if amount <= 0 || target.is_empty() || target.to_lowercase() == user.to_lowercase() || !self.spend(platform, user, amount) {
            return;
        }
        self.add(platform, target, amount);
        let line = format!("@{user} le dio {amount} {} a @{target}.", self.unit());
        self.logs.push(format!("○ {line}"));
        self.says.push(line);
    }

    pub fn handle_alert(&mut self, alert: &Alert) {
        if !self.enabled() {
            return;
        }
        let setting = match alert.kind.as_str() {
            "follow" => "follow",
            "sub" | "resub" => "sub",
            // Un regalo de TikTok es una rosa, no una sub regalada
            "gift" if alert.platform != "tiktok" => "gift",
            "raid" => "raid",
            _ => return,
        };
        let user = alert.username.trim();
        if user.is_empty() || user == "Alguien" || matches!(alert.platform.as_str(), "streamlabs" | "streamelements") {
            return;
        }
        let times = if alert.kind == "gift" { (alert.amount as i64).max(1) } else { 1 };
        let total = self.int(setting) * times;
        if total > 0 {
            self.add(&alert.platform, user, total);
            self.logs.push(format!("○ @{user} ganó {total} {} ({}).", self.unit(), alert.kind));
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entrant {
    pub name: String,
    pub platform: String,
    pub tickets: i64,
    /// Lo que pagó por anotarse.
    pub paid: i64,
}

pub struct Giveaway {
    pub settings: Value,
    pub open: bool,
    pub prize: String,
    /// En el orden en que se anotaron.
    pub entries: Vec<(String, Entrant)>,
    pub winners: Vec<Entrant>,
    logs: Vec<String>,
    says: Vec<String>,
    refunds: Vec<Entrant>,
}

impl Giveaway {
    pub fn new(settings: Value) -> Self {
        Giveaway { settings, open: false, prize: String::new(), entries: Vec::new(), winners: Vec::new(), logs: Vec::new(), says: Vec::new(), refunds: Vec::new() }
    }

    pub fn keyword(&self) -> String {
        self.settings["keyword"].as_str().map(str::trim).filter(|k| !k.is_empty()).unwrap_or("!sorteo").to_lowercase()
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    pub fn take_says(&mut self) -> Vec<String> {
        std::mem::take(&mut self.says)
    }

    /// Quienes pagaron un sorteo que se descartó sin sacar ganador.
    pub fn take_refunds(&mut self) -> Vec<Entrant> {
        std::mem::take(&mut self.refunds)
    }

    fn empty(&mut self) {
        let entries = std::mem::take(&mut self.entries);
        if self.winners.is_empty() {
            self.refunds.extend(entries.into_iter().map(|(_, e)| e).filter(|e| e.paid > 0));
        }
        self.winners.clear();
    }

    fn cost(&self) -> i64 {
        self.settings["cost"].as_i64().unwrap_or(0)
    }

    fn prize_text(&self) -> String {
        if self.prize.is_empty() { String::new() } else { format!(" de {}", self.prize) }
    }

    pub fn start(&mut self, prize: &str) {
        self.open = true;
        self.prize = prize.trim().to_string();
        self.empty();
        let extra = if self.cost() > 0 { format!(" (cuesta {} puntos)", self.cost()) } else { String::new() };
        self.logs.push(format!("○ Sorteo{} abierto: se anotan con «{}».", self.prize_text(), self.keyword()));
        self.says.push(format!("¡Sorteo{}! Escribí {} para participar{extra}.", self.prize_text(), self.keyword()));
    }

    pub fn close(&mut self) {
        if self.open {
            self.open = false;
            self.logs.push(format!("○ Sorteo cerrado con {} anotados.", self.entries.len()));
        }
    }

    pub fn clear(&mut self) {
        self.open = false;
        self.prize.clear();
        self.empty();
    }

    pub fn total_tickets(&self) -> i64 {
        self.entries.iter().map(|(_, e)| e.tickets).sum()
    }

    /// `charge` cobra la entrada en puntos y devuelve lo cobrado (`None`: no le alcanza).
    pub fn handle_chat(&mut self, message: &ChatMessage, charge: &mut dyn FnMut(&str, &str, i64) -> Option<i64>) {
        if !self.open || message.kind.as_deref() == Some("reward") {
            return;
        }
        let text = message.message.trim().to_lowercase();
        let user = message.username.trim();
        let keyword = self.keyword();
        if user.is_empty() || (text != keyword && !text.starts_with(&format!("{keyword} "))) {
            return;
        }
        let platform = message.platform.key();
        let id = format!("{platform}:{}", user.to_lowercase());
        let who = self.settings["who"].as_str().unwrap_or("all");
        if self.entries.iter().any(|(k, _)| *k == id) || !has_permission(who, &message.badges) {
            return;
        }
        let cost = self.cost();
        let paid = if cost > 0 { charge(platform, user, cost) } else { Some(0) };
        let Some(paid) = paid else {
            self.logs.push(format!("△ @{user} no tiene {cost} puntos para anotarse."));
            return;
        };
        let tickets = if is_sub(&message.badges) { self.settings["sub_tickets"].as_i64().unwrap_or(1).max(1) } else { 1 };
        self.entries.push((id, Entrant { name: user.to_string(), platform: platform.to_string(), tickets, paid }));
    }

    /// Saca un ganador (cada anotado pesa según sus chances) y lo quita de la lista.
    pub fn draw(&mut self) -> Option<Entrant> {
        let total = self.total_tickets();
        if total <= 0 {
            return None;
        }
        let mut pick = rand::rng().random_range(0..total);
        let index = self.entries.iter().position(|(_, e)| {
            pick -= e.tickets;
            pick < 0
        })?;
        let (_, winner) = self.entries.remove(index);
        self.open = false;
        self.winners.push(winner.clone());
        self.logs.push(format!("○ Ganó el sorteo{}: @{}.", self.prize_text(), winner.name));
        self.says.push(format!("¡@{} ganó el sorteo{}!", winner.name, self.prize_text()));
        Some(winner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::{format as alert, AlertInput};
    use crate::events::Platform;

    fn points() -> Points {
        Points::new(default_settings(), None, None)
    }

    fn chat(user: &str, text: &str) -> ChatMessage {
        ChatMessage::plain(Platform::Kick, user.into(), "#fff".into(), text.into(), vec![])
    }

    #[test]
    fn con_los_puntos_apagados_no_se_cobra_ni_se_devuelve() {
        let mut p = points();
        assert_eq!(p.charge("kick", "Ana", 20), None);
        p.settings["enabled"] = json!(false);
        assert_eq!(p.charge("kick", "Ana", 20), Some(0));
    }

    #[test]
    fn un_sorteo_descartado_devuelve_las_entradas() {
        let mut g = Giveaway::new(default_giveaway());
        g.settings["cost"] = json!(20);
        g.start("");
        let word = g.keyword();
        g.handle_chat(&chat("Ana", &word), &mut |_, _, n| Some(n));
        g.clear();
        assert_eq!(g.take_refunds().iter().map(|e| (e.platform.as_str(), e.name.as_str(), e.paid)).collect::<Vec<_>>(), [("kick", "Ana", 20)]);
        g.start("");
        g.handle_chat(&chat("Ana", &word), &mut |_, _, n| Some(n));
        g.handle_chat(&chat("Beto", &word), &mut |_, _, n| Some(n));
        assert!(g.draw().is_some());
        g.start("");
        assert!(g.take_refunds().is_empty(), "con ganador, la entrada ya se usó");
    }

    #[test]
    fn chatear_da_puntos_con_espera() {
        let mut p = points();
        p.handle_chat(&chat("Ana", "hola"), 0.0);
        p.handle_chat(&chat("ana", "hola otra vez"), 30.0);
        assert_eq!(p.balance("kick", "ana"), 10);
        p.handle_chat(&chat("ana", "volví"), 60.0);
        assert_eq!(p.balance("kick", "ana"), 20);
        p.handle_chat(&chat("nightbot", "publicidad"), 0.0);
        assert_eq!(p.balance("kick", "nightbot"), 0);
    }

    #[test]
    fn un_archivo_danado_vuelve_a_la_copia_anterior() {
        let folder = std::env::temp_dir().join(format!("hub_puntos_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("points.json");
        let open = || Points::new(default_settings(), Some(path.clone()), None);
        let mut p = open();
        assert!(p.take_logs().is_empty());
        for _ in 0..2 {
            p.add("kick", "ana", 40);
            p.save().unwrap();
        }
        std::fs::write(&path, "{ roto").unwrap();
        let mut p = open();
        assert_eq!(p.balance("kick", "ana"), 40);
        assert!(p.take_logs()[0].contains("copia anterior"));
        assert!(folder.join("points.json.danado").is_file());
        // Lo recuperado queda guardado con el próximo cambio
        p.add("kick", "ana", 1);
        p.save().unwrap();
        assert_eq!(open().balance("kick", "ana"), 41);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn se_pueden_pasar_puntos_si_alcanzan() {
        let mut p = points();
        p.add("kick", "ana", 100);
        p.handle_chat(&chat("ana", "!dar @beto 40"), 0.0);
        assert_eq!((p.balance("kick", "ana"), p.balance("kick", "beto")), (60, 40));
        p.handle_chat(&chat("ana", "!dar beto 500"), 0.0);
        p.handle_chat(&chat("ana", "!dar ana 10"), 0.0);
        assert_eq!(p.balance("kick", "ana"), 60);
    }

    #[test]
    fn el_saldo_no_baja_de_cero_y_se_contesta_con_espera() {
        let mut p = points();
        p.add("kick", "ana", 5);
        assert_eq!(p.add("kick", "ana", -50), 0);
        assert!(!p.spend("kick", "ana", 1));
        assert!(p.spend("kick", "ana", 0));
        p.handle_chat(&chat("ana", "!puntos"), 0.0);
        p.handle_chat(&chat("ana", "!puntos"), 1.0);
        assert_eq!(p.take_says().len(), 1);
    }

    #[test]
    fn los_eventos_dan_puntos() {
        let mut p = points();
        p.handle_alert(&alert(AlertInput { kind: "gift", platform: "kick", username: "ana".into(), amount: Some(3.0), ..Default::default() }));
        assert_eq!(p.balance("kick", "ana"), 900);
    }

    #[test]
    fn guarda_y_lee_los_saldos() {
        let path = std::env::temp_dir().join(format!("hub_points_{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut p = Points::new(default_settings(), Some(path.clone()), None);
        p.add("kick", "ana", 70);
        p.save().unwrap();
        let again = Points::new(default_settings(), Some(path.clone()), None);
        assert_eq!(again.top(5), vec![("ana".to_string(), 70)]);
        let _ = std::fs::remove_file(&path);
        assert_eq!(thousands(1_234_567), "1.234.567");
    }

    #[test]
    fn el_sorteo_anota_una_vez_y_saca_un_ganador() {
        let mut g = Giveaway::new(default_giveaway());
        g.start("Un juego");
        let mut free = |_: &str, _: &str, n: i64| Some(n);
        g.handle_chat(&chat("ana", "!sorteo"), &mut free);
        g.handle_chat(&chat("ana", "!sorteo"), &mut free);
        g.handle_chat(&chat("beto", "hola"), &mut free);
        assert_eq!(g.entries.len(), 1);
        assert_eq!(g.draw().unwrap().name, "ana");
        assert!(g.entries.is_empty() && !g.open);
        assert!(g.draw().is_none());
    }

    #[test]
    fn el_sorteo_cobra_la_entrada_y_da_chances_a_los_subs() {
        let mut settings = default_giveaway();
        settings["cost"] = json!(50);
        let mut g = Giveaway::new(settings);
        g.start("");
        g.handle_chat(&chat("ana", "!sorteo"), &mut |_, _, _| None);
        assert!(g.entries.is_empty());
        let sub = ChatMessage { badges: vec![json!({ "type": "subscriber" })], ..chat("beto", "!sorteo") };
        g.handle_chat(&sub, &mut |_, _, n| Some(n));
        assert_eq!(g.total_tickets(), 2);
    }
}

//! Extensible (subathon): un contador que arranca con un tiempo base y que los eventos del stream
//! alargan. Port de `app/subathon.py`: no toca hilos ni interfaz, recibe la hora en cada llamada.

use crate::alerts::Alert;
use crate::events::ChatMessage;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Valores de fábrica (`DEFAULTS["subathon"]`).
pub fn default_settings() -> Value {
    json!({
        "base_minutes": 120, "follow": 30, "sub": 300, "gift": 300, "raid": 300, "raid_viewer": 0,
        "rewards": [], "cap_minutes": 0, "title": "Extensible", "style": "paper",
        "position": "top-right", "show_added": true
    })
}

/// 3725 -> «1:02:05»; menos de una hora -> «02:05».
pub fn fmt_time(seconds: f64) -> String {
    let total = (seconds + 0.999).max(0.0) as u64;
    let (h, m, s) = (total / 3600, total % 3600 / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// 90 -> «1 min 30 s»; 3600 -> «1 h».
pub fn fmt_amount(seconds: i64) -> String {
    let sign = if seconds < 0 { "-" } else { "" };
    let total = seconds.unsigned_abs();
    let (h, m, s) = (total / 3600, total % 3600 / 60, total % 60);
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(format!("{h} h"));
    }
    if m > 0 {
        parts.push(format!("{m} min"));
    }
    if s > 0 {
        parts.push(format!("{s} s"));
    }
    if parts.is_empty() {
        return "0 s".into();
    }
    format!("{sign}{}", parts.join(" "))
}

#[derive(Debug)]
pub struct Subathon {
    pub settings: Value,
    path: Option<PathBuf>,
    pub state: String,
    ends_at: f64,
    left: f64,
    started_at: f64,
    pub added_total: i64,
    pub counted_follows: BTreeSet<String>,
    last: Option<Value>,
    last_id: u64,
    logs: Vec<String>,
    changed: bool,
}

impl Subathon {
    /// `path`: dónde se guarda el contador. Sin archivo no recuerda nada (para los tests).
    pub fn new(settings: Value, path: Option<PathBuf>) -> Self {
        let mut engine = Subathon {
            settings,
            path,
            state: "idle".into(),
            ends_at: 0.0,
            left: 0.0,
            started_at: 0.0,
            added_total: 0,
            counted_follows: BTreeSet::new(),
            last: None,
            last_id: 0,
            logs: Vec::new(),
            changed: true,
        };
        engine.load();
        engine
    }

    fn int(&self, key: &str) -> i64 {
        self.settings.get(key).and_then(Value::as_i64).unwrap_or(0)
    }

    fn log(&mut self, line: impl Into<String>) {
        self.logs.push(line.into());
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    /// true si hay que avisarle al overlay.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    pub fn mark_changed(&mut self) {
        self.changed = true;
    }

    pub fn remaining(&self, now: f64) -> f64 {
        match self.state.as_str() {
            "running" => (self.ends_at - now).max(0.0),
            "paused" => self.left.max(0.0),
            _ => 0.0,
        }
    }

    pub fn active(&self) -> bool {
        matches!(self.state.as_str(), "running" | "paused")
    }

    pub fn start(&mut self, now: f64) {
        let base = self.int("base_minutes").max(1) * 60;
        self.state = "running".into();
        self.started_at = now;
        self.ends_at = now + base as f64;
        self.left = 0.0;
        self.added_total = 0;
        self.counted_follows.clear();
        self.last = None;
        self.log(format!("○ Extensible iniciado con {}.", fmt_amount(base)));
        self.commit();
    }

    pub fn toggle_pause(&mut self, now: f64) {
        match self.state.as_str() {
            "running" => {
                self.left = self.remaining(now);
                self.state = "paused".into();
                self.log(format!("△ En pausa con {}.", fmt_time(self.left)));
            }
            "paused" => {
                self.ends_at = now + self.left;
                self.state = "running".into();
                self.log("○ Contador reanudado.");
            }
            _ => return,
        }
        self.commit();
    }

    pub fn reset(&mut self) {
        self.state = "idle".into();
        self.ends_at = 0.0;
        self.left = 0.0;
        self.added_total = 0;
        self.counted_follows.clear();
        self.last = None;
        self.log("Contador reiniciado.");
        self.commit();
    }

    /// Suma (o resta) tiempo. Con tope, los eventos no lo pasan; lo que se suma a mano sí.
    pub fn add(&mut self, seconds: i64, reason: &str, manual: bool, now: f64) -> i64 {
        if !self.active() || seconds == 0 {
            return 0;
        }
        let left = self.remaining(now);
        let mut target = (left + seconds as f64).max(0.0);
        let cap = (self.int("cap_minutes") * 60) as f64;
        if cap > 0.0 && !manual && seconds > 0 {
            target = target.min(left.max(cap));
        }
        let real = (target - left).round() as i64;
        if real == 0 {
            if seconds > 0 && !reason.is_empty() {
                self.log(format!("△ {reason}: no suma, el contador ya está en el tope."));
            }
            return 0;
        }
        if self.state == "running" {
            self.ends_at += real as f64;
        } else {
            self.left += real as f64;
        }
        self.added_total += real;
        self.last_id += 1;
        let text = if reason.is_empty() && manual { "Ajuste a mano" } else { reason };
        self.last = Some(json!({ "id": self.last_id, "seconds": real, "text": text }));
        let detail = if text.is_empty() { String::new() } else { format!(" · {text}") };
        self.log(format!("{} {}{}{detail}", if real > 0 { "○" } else { "△" }, if real > 0 { "+" } else { "" }, fmt_amount(real)));
        self.commit();
        real
    }

    /// Una vez por segundo: detecta cuándo llega a cero.
    pub fn tick(&mut self, now: f64) {
        if self.state == "running" && self.remaining(now) <= 0.0 {
            self.state = "ended".into();
            self.left = 0.0;
            self.log("○ Terminó el extensible.");
            self.commit();
        }
    }

    pub fn handle_alert(&mut self, alert: &Alert, now: f64) {
        if !self.active() {
            return;
        }
        let kind = alert.kind.as_str();
        let key = match kind {
            "follow" => "follow",
            "sub" | "resub" => "sub",
            "gift" => "gift",
            "raid" => "raid",
            _ => return,
        };
        let platform = alert.platform.trim().to_lowercase();
        // En TikTok los «regalos» son regalos virtuales, no subs regaladas
        if kind == "gift" && platform == "tiktok" {
            return;
        }
        let user = alert.username.trim().to_string();
        let amount = (alert.amount as i64).max(1);
        let mut seconds = self.int(key);
        if kind == "gift" {
            seconds *= amount;
        } else if kind == "raid" {
            seconds += self.int("raid_viewer") * amount;
        }
        if seconds <= 0 {
            return;
        }
        if kind == "follow" {
            // Sin usuario no se puede saber si ya siguió antes
            if user.is_empty() || user == "Alguien" {
                return;
            }
            if !self.counted_follows.insert(format!("{platform}:{}", user.to_lowercase())) {
                self.log(format!("△ @{user} volvió a seguir: ya había sumado, no agrega tiempo."));
                return;
            }
        }
        let name = match kind {
            "gift" if amount > 1 => format!("{amount} subs regaladas"),
            "gift" => "sub regalada".to_string(),
            "raid" => format!("raid de {amount}"),
            other => other.to_string(),
        };
        let reason = if !user.is_empty() && user != "Alguien" { format!("@{user} ({name})") } else { name };
        self.add(seconds, &reason, false, now);
    }

    /// Canjes de puntos de Kick: llegan como mensaje con tipo «reward».
    pub fn handle_chat(&mut self, message: &ChatMessage, now: f64) {
        if !self.active() || message.kind.as_deref() != Some("reward") {
            return;
        }
        let title = message.reward_title.as_deref().unwrap_or("").trim().to_string();
        if title.is_empty() {
            return;
        }
        let rewards = self.settings["rewards"].as_array().cloned().unwrap_or_default();
        let found = rewards.iter().find(|r| r["title"].as_str().unwrap_or("").trim().to_lowercase() == title.to_lowercase());
        let seconds = found.and_then(|r| r["seconds"].as_i64()).unwrap_or(0);
        if seconds > 0 {
            let user = message.username.trim();
            let reason = if user.is_empty() { format!("canje «{title}»") } else { format!("@{user} (canje «{title}»)") };
            self.add(seconds, &reason, false, now);
        }
    }

    pub fn overlay_state(&self, now: f64) -> Value {
        let show = self.settings["show_added"].as_bool().unwrap_or(true);
        let title: String = self.settings["title"].as_str().unwrap_or("Extensible").chars().take(40).collect();
        json!({
            "state": self.state,
            "remaining": (self.remaining(now) * 100.0).round() / 100.0,
            "running": self.state == "running",
            "ends_at": if self.state == "running" { (self.ends_at * 1000.0).round() } else { 0.0 },
            "added_total": self.added_total,
            "last": if show { self.last.clone() } else { None },
            "style": self.settings["style"].as_str().unwrap_or("paper"),
            "position": self.settings["position"].as_str().unwrap_or("top-right"),
            "title": title,
        })
    }

    fn commit(&mut self) {
        self.changed = true;
        self.save();
    }

    fn load(&mut self) {
        let Some(path) = &self.path else { return };
        let (data, damaged) = crate::store::load_state(path);
        if damaged {
            self.log(format!("△ El archivo del extensible estaba dañado: {}.", if data.is_some() { "se usa la copia anterior" } else { "no había copia anterior" }));
        }
        let Some(data) = data else { return };
        let Some(state) = data["state"].as_str().filter(|s| ["idle", "running", "paused", "ended"].contains(s)) else { return };
        self.state = state.to_string();
        self.ends_at = data["ends_at"].as_f64().unwrap_or(0.0);
        self.left = data["remaining"].as_f64().unwrap_or(0.0);
        self.started_at = data["started_at"].as_f64().unwrap_or(0.0);
        self.added_total = data["added_total"].as_i64().unwrap_or(0);
        self.counted_follows = data["counted_follows"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    }

    fn save(&mut self) {
        let Some(path) = self.path.clone() else { return };
        let data = json!({
            "state": self.state, "ends_at": self.ends_at, "remaining": self.left, "started_at": self.started_at,
            "added_total": self.added_total, "counted_follows": self.counted_follows,
        });
        if let Err(e) = crate::store::save_state(&path, &data) {
            self.log(format!("× No se pudo guardar el extensible: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::{format as alert, AlertInput};
    use crate::events::Platform;

    fn engine() -> Subathon {
        Subathon::new(default_settings(), None)
    }

    fn event(kind: &'static str, platform: &'static str, user: &str, amount: f64) -> Alert {
        alert(AlertInput { kind, platform, username: user.into(), amount: Some(amount), ..Default::default() })
    }

    #[test]
    fn formatea_tiempos() {
        assert_eq!(fmt_time(3725.0), "1:02:05");
        assert_eq!(fmt_time(0.2), "00:01");
        assert_eq!(fmt_time(0.0), "00:00");
        assert_eq!(fmt_amount(90), "1 min 30 s");
        assert_eq!(fmt_amount(3600), "1 h");
        assert_eq!(fmt_amount(-30), "-30 s");
        assert_eq!(fmt_amount(0), "0 s");
    }

    #[test]
    fn corre_se_pausa_y_termina() {
        let mut e = engine();
        e.start(0.0);
        assert_eq!(e.remaining(60.0), 7140.0);
        e.toggle_pause(60.0);
        assert_eq!(e.remaining(5000.0), 7140.0);
        e.toggle_pause(5000.0);
        assert_eq!(e.remaining(5040.0), 7100.0);
        e.tick(99_999.0);
        assert_eq!(e.state, "ended");
    }

    #[test]
    fn un_follow_suma_una_sola_vez() {
        let mut e = engine();
        e.start(0.0);
        e.handle_alert(&event("follow", "kick", "Ana", 1.0), 0.0);
        e.handle_alert(&event("follow", "kick", "ana", 1.0), 0.0);
        assert_eq!(e.added_total, 30);
        e.handle_alert(&event("follow", "twitch", "ana", 1.0), 0.0);
        assert_eq!(e.added_total, 60);
    }

    #[test]
    fn regalos_y_raids_multiplican() {
        let mut e = engine();
        e.settings["raid_viewer"] = json!(2);
        e.start(0.0);
        e.handle_alert(&event("gift", "kick", "ana", 3.0), 0.0);
        assert_eq!(e.added_total, 900);
        e.handle_alert(&event("gift", "tiktok", "ana", 3.0), 0.0);
        assert_eq!(e.added_total, 900);
        e.handle_alert(&event("raid", "kick", "beto", 50.0), 0.0);
        assert_eq!(e.added_total, 900 + 300 + 100);
    }

    #[test]
    fn el_tope_frena_los_eventos_pero_no_lo_manual() {
        let mut e = engine();
        e.settings["cap_minutes"] = json!(121);
        e.start(0.0);
        assert_eq!(e.add(300, "sub", false, 0.0), 60);
        assert_eq!(e.add(300, "sub", false, 0.0), 0);
        assert_eq!(e.add(300, "", true, 0.0), 300);
    }

    #[test]
    fn los_canjes_suman_lo_configurado() {
        let mut e = engine();
        e.settings["rewards"] = json!([{ "title": "Más tiempo", "seconds": 90 }]);
        e.start(0.0);
        let reward = ChatMessage {
            kind: Some("reward".into()),
            reward_title: Some("MÁS TIEMPO".into()),
            ..ChatMessage::plain(Platform::Kick, "ana".into(), "#fff".into(), "".into(), vec![])
        };
        e.handle_chat(&reward, 0.0);
        assert_eq!(e.added_total, 90);
    }

    #[test]
    fn recuerda_el_contador_al_reabrir() {
        let path = std::env::temp_dir().join(format!("hub_subathon_{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut e = Subathon::new(default_settings(), Some(path.clone()));
        e.start(100.0);
        let again = Subathon::new(default_settings(), Some(path.clone()));
        assert_eq!((again.state.as_str(), again.remaining(160.0)), ("running", 7140.0));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn el_overlay_recibe_la_hora_de_fin_en_milisegundos() {
        let mut e = engine();
        e.start(10.0);
        let state = e.overlay_state(10.0);
        assert_eq!((state["ends_at"].as_f64(), state["running"].as_bool()), (Some(7_210_000.0), Some(true)));
    }
}

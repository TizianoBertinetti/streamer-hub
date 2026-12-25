//! Resumen del stream: lo que pasó en el chat y los eventos desde que se abrió la app.
//! Port de `app/stream_summary.py`.

use crate::alerts::Alert;
use crate::events::ChatMessage;
use chrono::{Local, TimeZone};
use std::collections::HashMap;

const MAX_HIGHLIGHTS: usize = 50;
const TOP_USERS: usize = 10;

/// Segundos desde 1970, con el reloj de la PC.
pub fn now_secs() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

pub fn event_name(kind: &str) -> String {
    match kind {
        "follow" => "Follows",
        "sub" => "Subs",
        "resub" => "Resubs",
        "gift" => "Subs regaladas",
        "tiktok_gift" => "Regalos de TikTok",
        "bits" => "Bits",
        "donation" => "Donaciones",
        "raid" => "Raids",
        "other" => "Otros",
        other => other,
    }
    .to_string()
}

pub fn platform_name(key: &str) -> String {
    match key {
        "kick" => "Kick",
        "tiktok" => "TikTok",
        "twitch" => "Twitch",
        "youtube" => "YouTube",
        other => other,
    }
    .to_string()
}

pub fn span_text(seconds: f64) -> String {
    let minutes = seconds.max(0.0) as u64 / 60;
    if minutes >= 60 {
        format!("{} h {:02} min", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} min")
    }
}

/// Un número sin decimales de más, como `{:g}` de Python.
pub fn short_number(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        format!("{n}")
    }
}

/// La hora local de un instante, con ese formato.
pub fn local_time(at: f64, format: &str) -> String {
    Local.timestamp_opt(at as i64, 0).single().map_or_else(String::new, |t| t.format(format).to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub started: f64,
    pub duration: f64,
    pub messages: u64,
    pub chatters: usize,
    /// (nombre, mensajes), de mayor a menor.
    pub platforms: Vec<(String, u64)>,
    /// (usuario, plataforma, mensajes).
    pub top: Vec<(String, String, u64)>,
    /// (minuto, mensajes).
    pub peak: Option<(usize, u64)>,
    /// (nombre, veces, suma de montos).
    pub events: Vec<(String, u64, f64)>,
    pub highlights: Vec<(f64, String)>,
}

fn by_count<K: Clone + Ord>(counts: &HashMap<K, u64>) -> Vec<(K, u64)> {
    let mut items: Vec<(K, u64)> = counts.iter().map(|(k, n)| (k.clone(), *n)).collect();
    items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    items
}

#[derive(Debug, Clone)]
pub struct SessionStats {
    pub started: f64,
    messages: u64,
    by_platform: HashMap<String, u64>,
    by_user: HashMap<String, u64>,
    names: HashMap<String, String>,
    per_minute: HashMap<usize, u64>,
    events: HashMap<String, u64>,
    amounts: HashMap<String, f64>,
    highlights: Vec<(f64, String)>,
}

impl SessionStats {
    pub fn new(now: f64) -> Self {
        SessionStats {
            started: now,
            messages: 0,
            by_platform: HashMap::new(),
            by_user: HashMap::new(),
            names: HashMap::new(),
            per_minute: HashMap::new(),
            events: HashMap::new(),
            amounts: HashMap::new(),
            highlights: Vec::new(),
        }
    }

    pub fn add_chat(&mut self, message: &ChatMessage, now: f64) {
        let user = message.username.trim();
        if user.is_empty() || message.kind.as_deref() == Some("reward") {
            return;
        }
        let platform = message.platform.key().to_string();
        let key = format!("{platform}:{}", user.to_lowercase());
        self.messages += 1;
        *self.by_platform.entry(platform).or_default() += 1;
        *self.by_user.entry(key.clone()).or_default() += 1;
        self.names.insert(key, user.to_string());
        *self.per_minute.entry(((now - self.started).max(0.0) / 60.0) as usize).or_default() += 1;
    }

    pub fn add_event(&mut self, alert: &Alert, now: f64) {
        let kind = match alert.kind.as_str() {
            "" => "other",
            "gift" if alert.platform == "tiktok" => "tiktok_gift",
            kind => kind,
        };
        *self.events.entry(kind.to_string()).or_default() += 1;
        *self.amounts.entry(kind.to_string()).or_default() += alert.amount;
        if matches!(kind, "gift" | "donation" | "raid" | "bits") {
            let who = if alert.username.is_empty() { "Alguien" } else { &alert.username };
            let number = if alert.amount != 0.0 { format!(" ({})", short_number(alert.amount)) } else { String::new() };
            self.highlights.push((now, format!("{}: {who}{number}", event_name(kind))));
            let extra = self.highlights.len().saturating_sub(MAX_HIGHLIGHTS);
            self.highlights.drain(..extra);
        }
    }

    /// Mensajes por minuto, del inicio hasta ahora (para el gráfico).
    pub fn series(&self, now: f64) -> Vec<u64> {
        let minutes = ((now - self.started).max(0.0) / 60.0) as usize + 1;
        (0..minutes).map(|i| self.per_minute.get(&i).copied().unwrap_or(0)).collect()
    }

    pub fn summary(&self, now: f64) -> Summary {
        let series = self.series(now);
        let peak = series.iter().copied().enumerate().filter(|(_, n)| *n > 0).fold(None, |best: Option<(usize, u64)>, item| match best {
            Some(b) if b.1 >= item.1 => Some(b),
            _ => Some(item),
        });
        Summary {
            started: self.started,
            duration: (now - self.started).max(0.0),
            messages: self.messages,
            chatters: self.by_user.len(),
            platforms: by_count(&self.by_platform).into_iter().map(|(p, n)| (platform_name(&p), n)).collect(),
            top: by_count(&self.by_user)
                .into_iter()
                .take(TOP_USERS)
                .map(|(key, n)| {
                    let platform = key.split(':').next().unwrap_or("").to_string();
                    (self.names.get(&key).cloned().unwrap_or_default(), platform, n)
                })
                .collect(),
            peak,
            events: by_count(&self.events)
                .into_iter()
                .map(|(kind, n)| (event_name(&kind), n, self.amounts.get(&kind).copied().unwrap_or(0.0)))
                .collect(),
            highlights: self.highlights.clone(),
        }
    }

    /// El resumen para copiar o guardar.
    pub fn as_text(&self, now: f64) -> String {
        let s = self.summary(now);
        let mut lines = vec![
            format!("Resumen del stream — {}", local_time(s.started, "%d/%m/%Y %H:%M")),
            format!("Duración: {}", span_text(s.duration)),
            format!("Mensajes: {} de {} personas", s.messages, s.chatters),
        ];
        if !s.platforms.is_empty() {
            let platforms: Vec<String> = s.platforms.iter().map(|(name, n)| format!("{name} {n}")).collect();
            lines.push(format!("Por plataforma: {}", platforms.join(", ")));
        }
        if let Some((minute, n)) = s.peak {
            lines.push(format!("Pico del chat: {n} mensajes en el minuto {}", minute + 1));
        }
        if !s.events.is_empty() {
            lines.extend(["".to_string(), "Eventos:".to_string()]);
            lines.extend(s.events.iter().map(|(name, n, amount)| format!("  {}", event_line(name, *n, *amount))));
        }
        if !s.top.is_empty() {
            lines.extend(["".to_string(), "Los que más escribieron:".to_string()]);
            lines.extend(s.top.iter().enumerate().map(|(i, (name, p, n))| format!("  {}. {name} ({}): {n}", i + 1, platform_name(p))));
        }
        lines.join("\n") + "\n"
    }
}

pub fn event_line(name: &str, count: u64, amount: f64) -> String {
    if amount != 0.0 {
        format!("{name}: {count} (total {})", short_number(amount))
    } else {
        format!("{name}: {count}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::{format as alert, AlertInput};
    use crate::events::Platform;

    fn chat(platform: Platform, user: &str) -> ChatMessage {
        ChatMessage::plain(platform, user.into(), "#fff".into(), "hola".into(), vec![])
    }

    #[test]
    fn cuenta_mensajes_por_persona_plataforma_y_minuto() {
        let mut stats = SessionStats::new(1000.0);
        stats.add_chat(&chat(Platform::Kick, "Ana"), 1010.0);
        stats.add_chat(&chat(Platform::Kick, "ana"), 1070.0);
        stats.add_chat(&chat(Platform::Twitch, "beto"), 1075.0);
        let reward = ChatMessage { kind: Some("reward".into()), ..chat(Platform::Kick, "ana") };
        stats.add_chat(&reward, 1076.0);
        let s = stats.summary(1130.0);
        assert_eq!((s.messages, s.chatters), (3, 2));
        assert_eq!(s.platforms[0], ("Kick".to_string(), 2));
        assert_eq!(s.top[0], ("ana".to_string(), "kick".to_string(), 2));
        assert_eq!(s.peak, Some((1, 2)));
        assert_eq!(stats.series(1130.0), vec![1, 2, 0]);
    }

    #[test]
    fn los_eventos_importantes_quedan_destacados() {
        let mut stats = SessionStats::new(0.0);
        stats.add_event(&alert(AlertInput { kind: "raid", username: "ana".into(), amount: Some(50.0), ..Default::default() }), 5.0);
        stats.add_event(&alert(AlertInput { kind: "follow", username: "beto".into(), ..Default::default() }), 6.0);
        let s = stats.summary(10.0);
        assert_eq!(s.highlights, vec![(5.0, "Raids: ana (50)".to_string())]);
        assert_eq!(s.events.len(), 2);
    }

    #[test]
    fn el_texto_del_resumen_trae_lo_principal() {
        let mut stats = SessionStats::new(0.0);
        stats.add_chat(&chat(Platform::Youtube, "ana"), 30.0);
        let text = stats.as_text(3700.0);
        assert!(text.contains("Duración: 1 h 01 min"));
        assert!(text.contains("1. ana (YouTube): 1"));
        assert_eq!(span_text(59.0), "0 min");
        assert_eq!((short_number(50.0), short_number(1.5)), ("50".to_string(), "1.5".to_string()));
    }
}

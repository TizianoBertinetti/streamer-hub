//! Las líneas del chat, listas para dibujar: emotes, insignias y menciones ya resueltos.

use crate::chat_text::{pieces, readable, Piece};
use crate::pantallas::emotes::Emotes;
use hub::alerts::Alert;
use hub::chat_style::{Badge, ChatStyle, Mentions};
use hub::config::ChatFilters;
use hub::{ChatMessage, Platform};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;

const MAX: usize = 200;
/// Lo que se muestra del mensaje contestado.
const REPLY_CHARS: usize = 80;

#[derive(Serialize, Clone)]
pub struct Line {
    id: u64,
    plataforma: String,
    nombre: String,
    color: String,
    partes: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    insignias: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    respuesta: Option<String>,
    /// Nombra al streamer.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    mencion: bool,
    /// Un follow, una sub… en vez de un mensaje.
    #[serde(skip_serializing_if = "Option::is_none")]
    alerta: Option<String>,
    /// Quién es para Kick, para poder moderarlo.
    #[serde(skip_serializing_if = "Option::is_none")]
    usuario: Option<Value>,
}

/// Con qué se dibuja cada mensaje.
pub struct Painter<'a> {
    pub style: ChatStyle,
    pub mentions: Mentions,
    pub filters: ChatFilters,
    pub badge_dir: PathBuf,
    pub emotes: &'a Emotes,
}

impl Painter<'_> {
    fn badge(&self, badge: Badge) -> Option<Value> {
        Some(match badge {
            Badge::Icon(kind) => json!({ "icono": kind }),
            Badge::Text(text) => json!({ "texto": text }),
            Badge::Image(url) => json!({ "imagen": url }),
            Badge::Custom(file) => json!({ "archivo": self.badge_dir.join(file.strip_prefix("custom/")?) }),
        })
    }
}

#[derive(Default)]
pub struct Lines {
    all: VecDeque<Line>,
    fresh: usize,
    pub received: u64,
    next: u64,
}

impl Lines {
    fn push(&mut self, mut line: Line) {
        self.next += 1;
        line.id = self.next;
        self.all.push_back(line);
        self.fresh += 1;
        if self.all.len() > MAX {
            self.all.pop_front();
        }
    }

    pub fn chat(&mut self, m: ChatMessage, painter: &Painter) {
        self.received += 1;
        if painter.filters.prepare().hides(&m) {
            return;
        }
        let mut parts: Vec<Value> = pieces(&m.message, m.native_emotes.as_ref(), |word| painter.emotes.url_of(word))
            .into_iter()
            .map(|piece| match piece {
                Piece::Text(text) => json!(text),
                Piece::Emote { name, url } => json!({ "nombre": name, "url": url }),
            })
            .collect();
        if let Some(title) = m.reward_title.as_ref().filter(|_| m.kind.as_deref() == Some("reward")) {
            parts.insert(0, json!(format!("[{title}] ")));
        }
        let reply = m.reply_to.as_ref().map(|reply| {
            let text = readable(&reply.message);
            let cut: String = text.chars().take(REPLY_CHARS).collect();
            format!("@{}: {cut}{}", reply.username, if cut.len() < text.len() { "…" } else { "" })
        });
        self.push(Line {
            id: 0,
            plataforma: m.platform.key().to_string(),
            partes: parts,
            insignias: painter.style.badges(&m.badges).into_iter().filter_map(|b| painter.badge(b)).collect(),
            respuesta: reply,
            mencion: painter.mentions.hits(&m),
            alerta: None,
            usuario: m.user_id.clone().filter(|_| m.platform == Platform::Kick),
            nombre: m.username,
            color: m.color,
        });
    }

    pub fn alert(&mut self, alert: &Alert) {
        let mut parts = vec![json!(alert.title)];
        if !alert.message.is_empty() {
            parts.push(json!(format!(" «{}»", readable(&alert.message))));
        }
        self.push(Line {
            id: 0,
            plataforma: alert.platform.clone(),
            nombre: alert.username.clone(),
            color: String::new(),
            partes: parts,
            insignias: Vec::new(),
            respuesta: None,
            mencion: false,
            alerta: Some(alert.kind.clone()),
            usuario: None,
        });
    }

    pub fn clear(&mut self) {
        self.all.clear();
        self.fresh = 0;
    }

    /// Lo que llegó desde la última vez.
    pub fn take_fresh(&mut self) -> Option<Value> {
        let count = std::mem::take(&mut self.fresh).min(self.all.len());
        (count > 0).then(|| json!({ "lineas": self.all.iter().skip(self.all.len() - count).collect::<Vec<_>>(), "recibidos": self.received }))
    }

    /// Todo lo que hay, para una ventana recién abierta.
    pub fn view(&self) -> Value {
        json!({ "lineas": self.all, "recibidos": self.received })
    }
}

//! Chat (Apariencia): cómo se ve el chat en OBS.

use crate::app::App;
use crate::form::SectionForm;
use crate::orders::{Net, NetCommand};
use hub::chat_look::{self, BACKGROUNDS, DIRECTIONS, ENTERS, FONTS, KEEP, LAYOUTS, OUTLINES, PARTS};
use hub::config::Config;
use serde_json::{json, Value};
use std::sync::Arc;

/// Las claves de cada grupo, para «Volver al original».
const GROUPS: [(&str, &[&str]); 5] = [
    ("permanencia", &["keep", "seconds", "fade_ms", "max"]),
    ("mensaje", &["parts", "layout", "show_platform", "show_badges", "show_reply", "reply_chars"]),
    ("texto", &["size", "font", "outline", "gap"]),
    ("movimiento", &["background", "box_opacity", "enter", "direction"]),
    ("alertas", &["alerts", "alert_seconds"]),
];

#[derive(Clone)]
pub struct Aspecto {
    form: SectionForm,
    defaults: Value,
}

impl Aspecto {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        // Si nunca se tocó, el tamaño es el que estaba en Temas: lo trae `config.chat_look()`
        let current = config.chat_look();
        let defaults = chat_look::default_settings(None);
        let sent = current.clone();
        let form = SectionForm::new(config, chat_look::SECTION, &current, move |values| {
            let _ = net.send(NetCommand::OverlayState(chat_look::EVENT, chat_look::normalize(values, &sent)));
        });
        Aspecto { form, defaults }
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        ("bien", "Listo")
    }

    fn values(&self) -> Value {
        chat_look::normalize(&self.form.values(), &self.defaults)
    }

    pub fn view(&self, _app: &App) -> Value {
        let look = self.values();
        let mut changed = serde_json::Map::new();
        for (group, keys) in GROUPS {
            let dirty = keys.iter().any(|key| look[*key] != self.defaults[*key]);
            changed.insert(group.to_string(), json!(dirty));
        }
        json!({
            "ajustes": look,
            "cambiados": changed,
            "partes": PARTS,
            "permanencia": KEEP,
            "disposiciones": LAYOUTS,
            "letras": FONTS,
            "contornos": OUTLINES,
            "fondos": BACKGROUNDS,
            "entradas": ENTERS,
            "direcciones": DIRECTIONS,
        })
    }

    pub fn act(&self, _app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "ajuste" => self.form.set_from(args).map(|()| Value::Null),
            "mover_parte" => self.move_part(args).map(|()| Value::Null),
            "restablecer" => self.reset_group(args).map(|()| Value::Null),
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn move_part(&self, args: &Value) -> Result<(), String> {
        let raw = args["parte"].as_str().ok_or("Falta indicar la parte.")?;
        let (key, _) = PARTS.iter().find(|(k, _)| *k == raw).ok_or("Parte desconocida.")?;
        let up = args["subir"].as_bool().unwrap_or(true);
        let next = chat_look::move_part(&self.form.values()["parts"], key, up);
        self.form.set("parts", next)
    }

    fn reset_group(&self, args: &Value) -> Result<(), String> {
        let group = args["grupo"].as_str().ok_or("Falta indicar el grupo.")?;
        let (_, keys) = GROUPS.iter().find(|(name, _)| *name == group).ok_or("Grupo desconocido.")?;
        for key in *keys {
            self.form.set(key, self.defaults[*key].clone())?;
        }
        Ok(())
    }
}

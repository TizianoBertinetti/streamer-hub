//! Resumen: lo que pasó en el directo desde que se abrió la app.

use crate::app::App;
use crate::mailbox::Mailbox;
use crate::signal::{mark, Signal};
use hub::summary::{local_time, now_secs, platform_name, SessionStats};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

type Pick = Mailbox<(bool, String)>;

#[derive(Clone)]
pub struct Resumen {
    pub stats: Rc<RefCell<SessionStats>>,
    status: Signal<Option<(bool, String)>>,
    /// Lo que deja el hilo del diálogo de guardar.
    mailbox: Pick,
}

impl Default for Resumen {
    fn default() -> Self {
        Self::new()
    }
}

impl Resumen {
    pub fn new() -> Self {
        Resumen {
            stats: Rc::new(RefCell::new(SessionStats::new(now_secs()))),
            status: Signal::new(None),
            mailbox: Mailbox::default(),
        }
    }

    /// Recoge el resultado del diálogo de guardar si ya terminó.
    pub fn sync(&self) {
        if let Some(result) = self.mailbox.take() {
            self.status.set(Some(result));
        }
    }

    pub fn view(&self, _app: &App) -> Value {
        self.sync();
        let now = now_secs();
        let stats = self.stats.borrow();
        let s = stats.summary(now);
        let platforms: Vec<Value> = s.platforms.iter().map(|(nombre, mensajes)| json!({ "nombre": nombre, "mensajes": mensajes })).collect();
        let events: Vec<Value> = s.events.iter().map(|(nombre, veces, monto)| json!({ "nombre": nombre, "veces": veces, "monto": monto })).collect();
        let highlights: Vec<Value> = s
            .highlights
            .iter()
            .rev()
            .map(|(at, texto)| json!({ "hora": local_time(*at, "%H:%M"), "texto": texto }))
            .collect();
        let top: Vec<Value> = s
            .top
            .iter()
            .map(|(nombre, platform, mensajes)| json!({ "nombre": nombre, "plataforma": platform_name(platform), "mensajes": mensajes }))
            .collect();
        let peak = s.peak.map(|(minuto, mensajes)| json!({ "minuto": minuto + 1, "mensajes": mensajes }));
        let saved = self.status.get().map(|(ok, texto)| json!({ "ok": ok, "texto": texto }));

        json!({
            "inicio": local_time(s.started, "%H:%M"),
            "duracion": s.duration,
            "mensajes": s.messages,
            "personas": s.chatters,
            "plataformas": platforms,
            "pico": peak,
            "serie": stats.series(now),
            "eventos": events,
            "destacados": highlights,
            "top": top,
            "aviso_guardado": saved,
        })
    }

    pub fn act(&self, _app: &App, name: &str, _args: &Value) -> Result<Value, String> {
        match name {
            "copiar" => {
                let text = self.stats.borrow().as_text(now_secs());
                arboard::Clipboard::new()
                    .and_then(|mut c| c.set_text(text))
                    .map_err(|e| format!("No se pudo copiar: {e}"))?;
                Ok(Value::Null)
            }
            "guardar" => {
                let text = self.stats.borrow().as_text(now_secs());
                save(text, self.mailbox.clone());
                Ok(Value::Null)
            }
            "reiniciar" => {
                *self.stats.borrow_mut() = SessionStats::new(now_secs());
                self.status.set(None);
                mark();
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }
}

fn save(text: String, mailbox: Pick) {
    std::thread::spawn(move || {
        let name = format!("resumen-stream-{}.txt", local_time(now_secs(), "%Y%m%d-%H%M"));
        let Some(path) = rfd::FileDialog::new()
            .set_title("Guardar resumen")
            .set_file_name(name)
            .add_filter("Texto", &["txt"])
            .save_file()
        else {
            return;
        };
        mailbox.put(match std::fs::write(&path, text) {
            Ok(()) => (true, format!("Guardado: {}", path.display())),
            Err(e) => (false, format!("No se pudo guardar: {e}")),
        });
    });
}

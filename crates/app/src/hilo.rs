//! El hilo de las herramientas. La ventana y la red le mandan mensajes; él contesta y avisa lo que cambió.

use crate::app::App;
use crate::orders::Net;
use crate::signal::{mark, take_changed};
use hub::config::Config;
use hub::tts_service::TtsControl;
use hub::HubEvent;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use tauri::{Emitter, Manager};

type Reply = tokio::sync::oneshot::Sender<Result<Value, String>>;

pub enum Order {
    Events(Vec<HubEvent>),
    /// La ventana recién cargó.
    Start(Reply),
    Open(String, Reply),
    /// La ventana dejó de verse o volvió: mientras no se ve, no se le manda nada.
    Sight(bool),
    Act { key: String, name: String, args: Value, reply: Reply },
    /// Guardar todo antes de cerrar.
    Close(Sender<()>),
}

/// Las partes de primer nivel que cambiaron.
fn changes(old: &Value, new: &Value) -> Option<Value> {
    let (Value::Object(old), Value::Object(new)) = (old, new) else { return (old != new).then(|| new.clone()) };
    let changed: Map<String, Value> = new.iter().filter(|(key, value)| old.get(*key) != Some(value)).map(|(k, v)| (k.clone(), v.clone())).collect();
    (!changed.is_empty()).then_some(Value::Object(changed))
}

/// Lo último que se le mandó a la ventana.
struct Sent {
    key: String,
    view: Value,
    general: Value,
    /// La carpeta de clips que la ventana ya puede leer.
    clips: PathBuf,
    in_sight: bool,
}

impl Sent {
    fn refresh(&mut self, app: &App, window: &tauri::AppHandle) {
        if !self.in_sight && window.get_webview_window("flotante").is_none() {
            return;
        }
        if let Some(fresh) = app.lines.borrow_mut().take_fresh() {
            let _ = window.emit("chat", fresh);
        }
        if !self.in_sight || !take_changed() {
            return;
        }
        let clips = app.clipper.folder();
        if clips != self.clips {
            if let Err(e) = window.asset_protocol_scope().allow_directory(&clips, true) {
                tracing::warn!("Los clips no se van a poder ver acá: {e}");
            }
            self.clips = clips;
        }
        let general = app.general();
        if let Some(part) = changes(&self.general, &general) {
            let _ = window.emit("general", part);
            self.general = general;
        }
        let view = app.view(&self.key);
        if let Some(part) = changes(&self.view, &view) {
            let _ = window.emit("pantalla", json!({ "clave": self.key, "datos": part }));
            self.view = view;
        }
    }
}

pub fn run(config: Arc<Config>, net: Net, tts: TtsControl, media: Arc<AtomicBool>, orders: Receiver<Order>, window: tauri::AppHandle) {
    let app = App::new(config, net, tts, media);
    let mut sent = Sent { key: "inicio".into(), view: Value::Null, general: Value::Null, clips: PathBuf::new(), in_sight: true };
    for order in orders {
        match order {
            Order::Events(batch) => app.apply(batch),
            Order::Start(reply) => {
                sent.general = app.general();
                sent.in_sight = true;
                let _ = reply.send(Ok(json!({ "clave": sent.key, "general": sent.general, "chat": app.lines.borrow().view(), "tema": app.look() })));
                app.lines.borrow_mut().take_fresh();
                continue;
            }
            Order::Sight(in_sight) => {
                sent.in_sight = in_sight;
                if in_sight {
                    mark();
                }
            }
            Order::Open(key, reply) => {
                sent.view = app.view(&key);
                sent.key = key;
                let _ = reply.send(Ok(sent.view.clone()));
                continue;
            }
            Order::Act { key, name, args, reply } => {
                let done = app.act(&key, &name, &args);
                // Primero lo nuevo y después la respuesta: así la ventana ya lo tiene al seguir.
                // Vale aunque Windows la dé por minimizada: si alguien tocó algo, la está usando
                let in_sight = std::mem::replace(&mut sent.in_sight, true);
                sent.refresh(&app, &window);
                sent.in_sight = in_sight;
                let _ = reply.send(done);
                continue;
            }
            Order::Close(done) => {
                app.close();
                let _ = done.send(());
                return;
            }
        }
        sent.refresh(&app, &window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manda_solo_las_partes_que_cambiaron() {
        let old = json!({ "a": 1, "b": [1, 2], "c": { "d": 1 } });
        assert_eq!(changes(&old, &old), None);
        assert_eq!(changes(&old, &json!({ "a": 1, "b": [1], "c": { "d": 1 } })), Some(json!({ "b": [1] })));
        assert_eq!(changes(&Value::Null, &old), Some(old));
    }
}

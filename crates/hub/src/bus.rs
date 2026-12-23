//! El bus: lo que una herramienta emite llega a todos los overlays (un servidor Socket.IO por
//! puerto, como `io.emit` en server.js) y a la app de escritorio (por un canal de tokio).

use crate::sync::LockExt;
use crate::events::{ChatMessage, HubEvent, Platform, PlatformStatus};
use serde::Serialize;
use socketioxide::SocketIo;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, mpsc, watch};

const CHAT_HISTORY_MAX: usize = 200;

#[derive(Clone)]
pub struct Bus {
    inner: Arc<Inner>,
}

type Outgoing = (&'static str, serde_json::Value);

/// Eventos que pueden esperar a salir hacia los overlays.
const OVERLAY_QUEUE: usize = 4096;

struct Inner {
    sockets: Mutex<Vec<SocketIo>>,
    /// Lo que sale hacia los overlays pasa por una sola tarea, así llega en orden.
    out: mpsc::Sender<Outgoing>,
    out_rx: Mutex<Option<mpsc::Receiver<Outgoing>>>,
    app: broadcast::Sender<HubEvent>,
    status: Mutex<PlatformStatus>,
    history: Mutex<VecDeque<(u64, ChatMessage)>>,
    /// Último estado de cada herramienta: se le manda a cada overlay que se conecta.
    overlay_states: Mutex<std::collections::HashMap<&'static str, serde_json::Value>>,
    /// Los ajustes de los temas: cada overlay abierto se entera cuando cambian.
    theme: watch::Sender<serde_json::Value>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

impl Default for Bus {
    fn default() -> Self {
        Self::new()
    }
}

impl Bus {
    pub fn new() -> Self {
        // Si la app se atrasa más de 4096 eventos, pierde los más viejos (no frena la red).
        let (app, _) = broadcast::channel(4096);
        // Con tope: si los overlays se traban, se descarta en lugar de acumular memoria sin límite
        let (out, out_rx) = mpsc::channel(OVERLAY_QUEUE);
        Bus {
            inner: Arc::new(Inner {
                sockets: Mutex::new(Vec::new()),
                out,
                out_rx: Mutex::new(Some(out_rx)),
                app,
                status: Mutex::new(PlatformStatus::default()),
                history: Mutex::new(VecDeque::new()),
                overlay_states: Mutex::new(std::collections::HashMap::new()),
                theme: watch::Sender::new(serde_json::Value::Null),
            }),
        }
    }

    pub(crate) fn add_socket_server(&self, io: SocketIo) {
        self.inner.sockets.locked().push(io);
    }

    /// Arranca la tarea que reparte los eventos a los overlays (una sola vez; la llama el servidor).
    pub(crate) fn start_forwarder(&self) {
        let Some(mut rx) = self.inner.out_rx.locked().take() else { return };
        let inner = self.inner.clone();
        tokio::spawn(async move {
            while let Some((event, data)) = rx.recv().await {
                let sockets = inner.sockets.locked().clone();
                for io in sockets {
                    if let Err(e) = io.emit(event, &data).await {
                        tracing::warn!("No se pudo emitir {event}: {e}");
                    }
                }
            }
        });
    }

    #[cfg(test)]
    pub(crate) fn forwarder_alive(&self) -> bool {
        !self.inner.out.is_closed()
    }

    /// Para la app de escritorio: recibe todo lo que pasa por el bus.
    pub fn subscribe(&self) -> broadcast::Receiver<HubEvent> {
        self.inner.app.subscribe()
    }

    /// Manda un evento a todos los overlays de todos los puertos.
    pub fn emit_overlays<T: Serialize + ?Sized>(&self, event: &'static str, data: &T) {
        match serde_json::to_value(data) {
            Ok(v) => {
                if self.inner.out.try_send((event, v)).is_err() {
                    tracing::warn!("Overlays atrasados: se descartó {event}");
                }
            }
            Err(e) => tracing::warn!("No se pudo preparar {event}: {e}"),
        }
    }

    pub fn chat(&self, msg: ChatMessage) {
        self.emit_overlays("chat_message", &msg);
        {
            let mut history = self.inner.history.locked();
            history.push_back((now_ms(), msg.clone()));
            while history.len() > CHAT_HISTORY_MAX {
                history.pop_front();
            }
        }
        let _ = self.inner.app.send(HubEvent::Chat(msg));
    }

    /// Manda el estado de una herramienta a los overlays y lo recuerda para los que se conecten después.
    pub fn set_overlay_state(&self, event: &'static str, state: serde_json::Value) {
        self.emit_overlays(event, &state);
        self.inner.overlay_states.locked().insert(event, state);
    }

    pub fn overlay_states(&self) -> Vec<(&'static str, serde_json::Value)> {
        self.inner.overlay_states.locked().iter().map(|(event, state)| (*event, state.clone())).collect()
    }

    pub fn set_overlay_theme(&self, settings: serde_json::Value) {
        self.inner.theme.send_replace(settings);
    }

    pub fn overlay_theme(&self) -> serde_json::Value {
        self.inner.theme.borrow().clone()
    }

    pub(crate) fn watch_overlay_theme(&self) -> watch::Receiver<serde_json::Value> {
        self.inner.theme.subscribe()
    }

    /// Alerta al overlay de Alertas (`stream_event`) y, si `chat`, como aviso en el chat
    /// (`chat_alert`). Como `emitAlert` de server.js.
    pub fn alert(&self, input: crate::alerts::AlertInput, chat: bool) {
        let alert = crate::alerts::format(input);
        self.emit_overlays("stream_event", &alert);
        if chat {
            self.emit_overlays("chat_alert", &alert);
        }
        let _ = self.inner.app.send(HubEvent::Alert(alert, chat));
    }

    pub fn set_platform(&self, platform: Platform, connected: bool, error: impl Into<String>) {
        self.update_status(|st| st.set(platform, connected, error));
    }

    pub fn update_status(&self, f: impl FnOnce(&mut PlatformStatus)) {
        let status = {
            let mut st = self.inner.status.locked();
            f(&mut st);
            st.clone()
        };
        self.emit_overlays("platform_status", &status);
        let _ = self.inner.app.send(HubEvent::Status(status));
    }

    pub fn status(&self) -> PlatformStatus {
        self.inner.status.locked().clone()
    }

    /// Un evento solo para la app de escritorio.
    pub fn send_app(&self, event: HubEvent) {
        let _ = self.inner.app.send(event);
    }

    pub fn log(&self, line: impl Into<String>) {
        let line = line.into();
        tracing::info!("{line}");
        let _ = self.inner.app.send(HubEvent::Log(line));
    }

    /// Últimos mensajes (con su hora, `t`, como chat_history en Node) de los últimos `minutes`.
    pub fn recent_chat(&self, minutes: f64) -> Vec<serde_json::Value> {
        if minutes <= 0.0 {
            return Vec::new();
        }
        let since = now_ms().saturating_sub((minutes * 60_000.0) as u64);
        self.inner
            .history
            .locked()
            .iter()
            .filter(|(t, _)| *t >= since)
            .filter_map(|(t, m)| {
                let mut v = serde_json::to_value(m).ok()?;
                v.as_object_mut()?.insert("t".into(), (*t).into());
                Some(v)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(n: usize) -> ChatMessage {
        ChatMessage::plain(Platform::Twitch, format!("u{n}"), "#fff".into(), format!("m{n}"), vec![])
    }

    #[tokio::test]
    async fn la_alerta_llega_normalizada_a_la_app() {
        let bus = Bus::new();
        let mut rx = bus.subscribe();
        bus.alert(crate::alerts::AlertInput { kind: "raid", platform: "kick", amount: Some(0.0), ..Default::default() }, false);
        match rx.recv().await.unwrap() {
            HubEvent::Alert(a, chat) => {
                assert_eq!((a.kind.as_str(), a.username.as_str(), a.amount, chat), ("raid", "Alguien", 0.0, false));
            }
            other => panic!("esperaba alerta, llegó {other:?}"),
        }
    }

    #[tokio::test]
    async fn el_chat_llega_a_la_app_y_queda_en_el_historial() {
        let bus = Bus::new();
        let mut rx = bus.subscribe();
        for n in 0..250 {
            bus.chat(msg(n));
        }
        match rx.recv().await.unwrap() {
            HubEvent::Chat(m) => assert_eq!(m.username, "u0"),
            other => panic!("esperaba chat, llegó {other:?}"),
        }
        let recent = bus.recent_chat(30.0);
        assert_eq!(recent.len(), CHAT_HISTORY_MAX);
        assert_eq!(recent[0]["username"], "u50");
        assert!(recent[0]["t"].as_u64().unwrap() > 0);
        assert!(bus.recent_chat(0.0).is_empty());
    }

    #[test]
    fn el_estado_se_actualiza_por_plataforma() {
        let bus = Bus::new();
        bus.set_platform(Platform::Kick, true, "");
        bus.set_platform(Platform::Youtube, false, "sin canal");
        let st = bus.status();
        assert!(st.kick && !st.youtube);
        assert_eq!(st.errors.youtube, "sin canal");
    }
}

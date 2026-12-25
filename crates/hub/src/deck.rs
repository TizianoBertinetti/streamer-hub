//! Control Deck: botonera, pasos encadenados y reglas por evento (`app/deck.py`).
//! El motor no ejecuta nada: deja las órdenes en `take_orders` y la app las reparte entre OBS y las
//! demás herramientas.

use crate::alerts::Alert;
use serde_json::{json, Value};

pub const DECK_PAGES: usize = 3;
pub const DECK_PER_PAGE: usize = 12;
pub const MAX_CHAIN: usize = 3;

pub const EVENT_NAMES: [(&str, &str); 9] = [("any", "Cualquiera"), ("sub", "Suscripción"), ("resub", "Resub"), ("gift", "Regalo"), ("bits", "Bits"), ("donation", "Donación"), ("raid", "Raid"), ("follow", "Follow"), ("other", "Otro")];
pub const PLATFORM_NAMES: [(&str, &str); 5] = [("any", "Todas"), ("twitch", "Twitch"), ("kick", "Kick"), ("tiktok", "TikTok"), ("youtube", "YouTube")];

const SOURCE: &[(&str, &str)] = &[("scene_name", "Escena"), ("source_name", "Fuente")];
const AUDIO: &[(&str, &str)] = &[("input_name", "Entrada de audio")];

pub struct Action {
    pub id: &'static str,
    pub name: &'static str,
    pub toggle: bool,
    pub params: &'static [(&'static str, &'static str)],
}

const fn action(id: &'static str, name: &'static str, toggle: bool, params: &'static [(&'static str, &'static str)]) -> Action {
    Action { id, name, toggle, params }
}

pub const ACTIONS: [Action; 24] = [
    action("panic", "Silenciar todo / restaurar (pánico)", true, &[]),
    action("tts.enabled", "TTS: activar o desactivar", true, &[]),
    action("tts.read_alerts", "TTS: leer alertas sí/no", true, &[]),
    action("tts.skip", "TTS: saltar el audio actual", false, &[]),
    action("tts.clear", "TTS: limpiar toda la cola", false, &[]),
    action("alerts.enabled", "Alertas: activar o desactivar el overlay", true, &[]),
    action("alerts.test", "Alertas: probar una alerta en pantalla", false, &[]),
    action("videoshare.enabled", "VideoShare: aceptar pedidos sí/no", true, &[]),
    action("videoshare.skip", "VideoShare: saltar el video actual", false, &[]),
    action("videoshare.pause", "VideoShare: pausar o reanudar", false, &[]),
    action("obs.set_scene", "OBS: cambiar a escena", false, &[("scene_name", "Escena")]),
    action("obs.toggle_source", "OBS: mostrar u ocultar fuente", true, SOURCE),
    action("obs.show_source", "OBS: mostrar fuente", false, SOURCE),
    action("obs.hide_source", "OBS: ocultar fuente", false, SOURCE),
    action("obs.toggle_audio_mute", "OBS: silenciar o activar audio", true, AUDIO),
    action("obs.mute_audio", "OBS: silenciar audio", false, AUDIO),
    action("obs.unmute_audio", "OBS: activar audio", false, AUDIO),
    action("obs.toggle_stream", "OBS: transmitir o cortar", true, &[]),
    action("obs.start_stream", "OBS: empezar a transmitir", false, &[]),
    action("obs.stop_stream", "OBS: cortar la transmisión", false, &[]),
    action("obs.toggle_record", "OBS: alternar grabación", true, &[]),
    action("obs.start_record", "OBS: iniciar grabación", false, &[]),
    action("obs.stop_record", "OBS: detener grabación", false, &[]),
    action("obs.save_replay_buffer", "OBS: guardar el búfer de repetición", false, &[]),
];

pub fn find_action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

pub fn default_settings() -> Value {
    json!({ "buttons": [], "rules": [], "sound_feedback": false, "panic": null })
}

/// Una acción para ejecutar ahora.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub action: String,
    pub params: Value,
    /// De dónde viene, para el registro (la regla que la disparó).
    pub label: Option<String>,
    /// Segundos hasta deshacerla (0 = nunca).
    pub revert: f64,
}

impl Order {
    pub fn is_obs(&self) -> bool {
        self.action.starts_with("obs.")
    }
}

struct Timer {
    at: f64,
    order: Order,
}

/// Lo que estaba prendido antes del pánico.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Saved {
    pub tts: bool,
    pub alerts: bool,
    pub videoshare: bool,
}

impl Saved {
    pub fn to_json(self) -> Value {
        json!({ "tts": self.tts, "alerts": self.alerts, "videoshare": self.videoshare })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let on = |key: &str| value[key].as_bool();
        Some(Saved { tts: on("tts")?, alerts: on("alerts")?, videoshare: on("videoshare")? })
    }
}

pub struct Deck {
    pub buttons: Vec<Value>,
    pub rules: Vec<Value>,
    pub panic: Option<Saved>,
    timers: Vec<Timer>,
    orders: Vec<Order>,
    logs: Vec<(bool, String)>,
}

fn plain(action: &str, params: &Value) -> Order {
    Order { action: action.to_string(), params: if params.is_object() { params.clone() } else { json!({}) }, label: None, revert: 0.0 }
}

impl Deck {
    pub fn new(settings: &Value) -> Self {
        let saved = settings["buttons"].as_array().cloned().unwrap_or_default();
        let total = (DECK_PAGES * DECK_PER_PAGE) as u64;
        let buttons = (0..total)
            .map(|id| saved.iter().find(|b| b["id"] == id).cloned().unwrap_or_else(|| json!({ "id": id, "label": format!("Botón {}", id + 1), "action_id": "", "hotkey": "", "params": {} })))
            .collect();
        Deck { buttons, rules: settings["rules"].as_array().cloned().unwrap_or_default(), panic: Saved::from_json(&settings["panic"]), timers: Vec::new(), orders: Vec::new(), logs: Vec::new() }
    }

    pub fn take_orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.orders)
    }

    pub fn take_logs(&mut self) -> Vec<(bool, String)> {
        std::mem::take(&mut self.logs)
    }

    pub fn button(&self, id: u64) -> Option<&Value> {
        self.buttons.iter().find(|b| b["id"] == id)
    }

    /// Se apretó una tecla: su acción ahora y sus pasos, cada uno después de su espera.
    pub fn press(&mut self, id: u64, now: f64) {
        let Some(button) = self.button(id).cloned() else {
            self.logs.push((false, format!("Botón {id} no encontrado")));
            return;
        };
        let action = button["action_id"].as_str().unwrap_or("").trim().to_string();
        if action.is_empty() {
            self.logs.push((false, format!("Botón #{} sin acción asignada", id + 1)));
            return;
        }
        self.orders.push(plain(&action, &button["params"]));
        let mut at = 0.0;
        for step in button["then"].as_array().into_iter().flatten().take(MAX_CHAIN) {
            let action = step["action_id"].as_str().unwrap_or("").trim();
            if action.is_empty() {
                continue;
            }
            at += step["delay"].as_f64().unwrap_or(0.0).max(0.0);
            let order = plain(action, &step["params"]);
            if at <= 0.0 {
                self.orders.push(order);
            } else {
                self.timers.push(Timer { at: now + at, order });
            }
        }
    }

    pub fn tick(&mut self, now: f64) {
        let (due, waiting): (Vec<Timer>, Vec<Timer>) = std::mem::take(&mut self.timers).into_iter().partition(|t| t.at <= now);
        self.timers = waiting;
        self.orders.extend(due.into_iter().map(|t| t.order));
    }

    fn rule_matches(rule: &Value, kind: &str, platform: &str, amount: f64) -> bool {
        let is = |key: &str, value: &str| rule[key].as_str().unwrap_or("any").eq_ignore_ascii_case("any") || rule[key].as_str().is_some_and(|r| r.eq_ignore_ascii_case(value));
        rule["enabled"].as_bool().unwrap_or(true) && is("event_type", kind) && is("platform", platform) && amount >= rule["min_amount"].as_f64().unwrap_or(0.0)
    }

    fn fire(&mut self, rule: &Value) {
        let action = rule["action_id"].as_str().unwrap_or("");
        let mut order = plain(action, &rule["action_params"]);
        order.label = Some(format!("Regla «{}»", rule["name"].as_str().unwrap_or("Regla")));
        order.revert = rule["revert_delay"].as_f64().unwrap_or(0.0).max(0.0);
        self.orders.push(order);
    }

    /// Llegó un evento del stream: se disparan las reglas que coinciden.
    pub fn handle_event(&mut self, kind: &str, platform: &str, amount: f64) {
        let amount = if amount == 0.0 { 1.0 } else { amount };
        let matching: Vec<Value> = self.rules.iter().filter(|r| Self::rule_matches(r, kind, platform, amount)).cloned().collect();
        matching.iter().for_each(|rule| self.fire(rule));
    }

    pub fn handle_alert(&mut self, alert: &Alert) {
        self.handle_event(&alert.kind, &alert.platform, alert.amount);
    }

    /// «Probar»: la regla se dispara con un evento inventado que la cumple.
    pub fn test_rule(&mut self, index: usize) {
        let Some(rule) = self.rules.get(index).cloned() else { return };
        let pick = |key: &str, default: &'static str| rule[key].as_str().filter(|v| *v != "any").unwrap_or(default).to_string();
        self.handle_event(&pick("event_type", "sub"), &pick("platform", "twitch"), rule["min_amount"].as_f64().unwrap_or(1.0).max(1.0));
    }

    /// El texto de la acción en la tabla de reglas.
    pub fn describe_rule(rule: &Value) -> String {
        let id = rule["action_id"].as_str().unwrap_or("");
        let mut text = find_action(id).map_or_else(|| id.to_string(), |a| a.name.to_string());
        if let Some(scene) = rule["action_params"]["scene_name"].as_str().filter(|s| !s.is_empty()) {
            text.push_str(&format!(" → {scene}"));
        }
        let revert = rule["revert_delay"].as_f64().unwrap_or(0.0);
        if revert > 0.0 {
            text.push_str(&format!(" (revierte a los {revert} s)"));
        }
        text
    }
}

/// El pitido al alternar con una hotkey.
#[cfg(windows)]
pub fn beep(on: bool) {
    std::thread::spawn(move || {
        // SAFETY: Beep no recibe punteros.
        let _ = unsafe { windows::Win32::System::Diagnostics::Debug::Beep(if on { 900 } else { 450 }, 75) };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_panico_sobrevive_a_cerrar_la_app() {
        let saved = Saved { tts: true, alerts: false, videoshare: true };
        assert_eq!(Deck::new(&json!({ "panic": saved.to_json() })).panic, Some(saved));
        assert_eq!(Deck::new(&default_settings()).panic, None);
    }

    fn deck() -> Deck {
        Deck::new(&json!({
            "buttons": [{ "id": 0, "action_id": "obs.set_scene", "params": { "scene_name": "Juego" }, "then": [
                { "action_id": "tts.skip", "params": {}, "delay": 0 },
                { "action_id": "obs.mute_audio", "params": { "input_name": "Mic" }, "delay": 2 },
                { "action_id": "panic", "params": {}, "delay": 1 }
            ] }],
            "rules": [
                { "name": "Raid", "event_type": "raid", "platform": "any", "min_amount": 10, "action_id": "obs.set_scene", "action_params": { "scene_name": "Raid" }, "revert_delay": 5 },
                { "name": "Apagada", "enabled": false, "event_type": "any", "platform": "any", "action_id": "tts.skip" }
            ]
        }))
    }

    #[test]
    fn completa_todas_las_teclas() {
        let d = deck();
        assert_eq!(d.buttons.len(), 36);
        assert_eq!(d.button(5).unwrap()["label"], "Botón 6");
    }

    #[test]
    fn los_pasos_esperan_desde_el_anterior() {
        let mut d = deck();
        d.press(0, 100.0);
        assert_eq!(d.take_orders().iter().map(|o| o.action.as_str()).collect::<Vec<_>>(), ["obs.set_scene", "tts.skip"]);
        d.tick(101.9);
        assert!(d.take_orders().is_empty());
        d.tick(102.0);
        assert_eq!(d.take_orders()[0].action, "obs.mute_audio");
        d.tick(103.0);
        assert_eq!(d.take_orders()[0].action, "panic");
    }

    #[test]
    fn una_tecla_vacia_avisa() {
        let mut d = deck();
        d.press(3, 0.0);
        assert!(d.take_orders().is_empty());
        assert!(!d.take_logs()[0].0);
    }

    #[test]
    fn las_reglas_respetan_tipo_y_minimo() {
        let mut d = deck();
        d.handle_event("raid", "kick", 5.0);
        assert!(d.take_orders().is_empty());
        d.handle_event("sub", "kick", 50.0);
        assert!(d.take_orders().is_empty());
        d.handle_event("raid", "kick", 10.0);
        let orders = d.take_orders();
        assert_eq!((orders.len(), orders[0].revert, orders[0].label.as_deref()), (1, 5.0, Some("Regla «Raid»")));
    }

    #[test]
    fn describe_la_regla() {
        assert_eq!(Deck::describe_rule(&deck().rules[0]), "OBS: cambiar a escena → Raid (revierte a los 5 s)");
    }

    #[test]
    fn todas_las_acciones_de_obs_se_reconocen() {
        assert!(ACTIONS.iter().filter(|a| a.id.starts_with("obs.")).all(|a| plain(a.id, &json!({})).is_obs()));
    }
}

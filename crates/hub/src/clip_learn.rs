//! Lo que el Clipper aprende de cada canal: qué motivos terminan en clips que se guardan y cuáles se
//! descartan. Se guarda como `{canal: {motivo: [guardados, descartados]}}`.

use serde_json::{json, Value};

/// Los motivos que decide el programa: los demás los pide una persona y no se aprenden.
pub const LEARNED: [&str; 4] = ["chat", "echo", "voice", "people"];
/// Con cuántas decisiones pesa del todo lo aprendido.
const FULL: f64 = 8.0;
const LOW: f64 = 0.75;
const HIGH: f64 = 1.25;

fn counts(taste: &Value, source: &str, reason: &str) -> (f64, f64) {
    let pair = &taste[source][reason];
    (pair[0].as_f64().unwrap_or(0.0), pair[1].as_f64().unwrap_or(0.0))
}

/// Si una decisión cuenta a favor (`true`), en contra (`false`) o todavía nada.
fn vote(review: &str) -> Option<bool> {
    match review {
        "keep" | "published" => Some(true),
        "discarded" => Some(false),
        _ => None,
    }
}

/// Anota que un clip pasó de `before` a `after`. Cambiar de idea descuenta lo anterior.
pub fn decide(taste: &mut Value, source: &str, reasons: &[&str], before: &str, after: &str) {
    if vote(before) == vote(after) || source.is_empty() {
        return;
    }
    if !taste.is_object() {
        *taste = json!({});
    }
    for reason in reasons.iter().filter(|r| LEARNED.contains(r)) {
        let (mut yes, mut no) = counts(taste, source, reason);
        for (state, step) in [(before, -1.0), (after, 1.0)] {
            match vote(state) {
                Some(true) => yes = f64::max(yes + step, 0.0),
                Some(false) => no = f64::max(no + step, 0.0),
                None => {}
            }
        }
        if !taste[source].is_object() {
            taste[source] = json!({});
        }
        taste[source][*reason] = json!([yes, no]);
    }
}

/// Cuánto vale un motivo en un canal: 1 es neutro, más de 1 es que gusta. Con pocas decisiones casi no se mueve.
pub fn bias(taste: &Value, source: &str, reason: &str) -> f64 {
    let (yes, no) = counts(taste, source, reason);
    let share = (yes + 2.0) / (yes + no + 4.0);
    (1.0 + (share - 0.5) * ((yes + no) / FULL).min(1.0)).clamp(LOW, HIGH)
}

/// El puntaje de un clip corregido por lo que se aprendió de sus motivos.
pub fn adjusted(taste: &Value, source: &str, reasons: &[&str], score: f64) -> f64 {
    let known: Vec<f64> = reasons.iter().filter(|r| LEARNED.contains(r)).map(|r| bias(taste, source, r)).collect();
    if known.is_empty() {
        return score;
    }
    score * known.iter().sum::<f64>() / known.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descartar_baja_y_guardar_sube() {
        let mut taste = Value::Null;
        for _ in 0..10 {
            decide(&mut taste, "kick:ana", &["voice", "vod"], "", "discarded");
            decide(&mut taste, "kick:ana", &["chat"], "", "keep");
        }
        assert_eq!((bias(&taste, "kick:ana", "voice"), bias(&taste, "kick:ana", "chat")), (LOW, HIGH));
        assert!(taste["kick:ana"]["vod"].is_null());
        assert_eq!(bias(&taste, "kick:otro", "voice"), 1.0, "cada canal aprende lo suyo");
    }

    #[test]
    fn una_sola_decision_casi_no_pesa() {
        let mut taste = json!({});
        decide(&mut taste, "a", &["chat"], "", "discarded");
        assert!((0.97..1.0).contains(&bias(&taste, "a", "chat")));
    }

    #[test]
    fn cambiar_de_idea_descuenta_lo_anterior() {
        let mut taste = json!({});
        decide(&mut taste, "a", &["chat"], "", "discarded");
        decide(&mut taste, "a", &["chat"], "discarded", "keep");
        assert_eq!(taste["a"]["chat"], json!([1.0, 0.0]));
        // Publicar algo que ya se había guardado no cuenta dos veces
        decide(&mut taste, "a", &["chat"], "keep", "published");
        assert_eq!(taste["a"]["chat"], json!([1.0, 0.0]));
        decide(&mut taste, "a", &["chat"], "published", "");
        assert_eq!(taste["a"]["chat"], json!([0.0, 0.0]));
    }

    #[test]
    fn el_puntaje_se_corrige_solo_por_lo_aprendido() {
        let taste = json!({ "a": { "voice": [0, 20], "chat": [20, 0] } });
        assert_eq!(adjusted(&taste, "a", &["vod", "voice"], 4.0), 3.0);
        assert_eq!(adjusted(&taste, "a", &["manual"], 4.0), 4.0);
        assert_eq!(adjusted(&taste, "a", &["chat", "voice"], 4.0), 4.0);
    }
}

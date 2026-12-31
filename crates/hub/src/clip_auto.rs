//! El primer armado de un clip: saca los silencios y acerca la imagen en el grito, para que al abrirlo
//! haya algo listo para retocar.

use crate::clip_audio::energy_mean;
use crate::clip_track::silences;
use crate::clipper::clean_cuts;
use serde_json::{json, Value};

/// Lo más corto que se saca y el aire que se deja a cada lado (segundos).
pub const SILENCE_MIN: f64 = 0.45;
pub const SILENCE_PAD: f64 = 0.12;
/// Cuánto más fuerte que lo normal del clip tiene que sonar para acercar la imagen.
const SHOUT_DB: f64 = 7.0;
const SHOUT_WINDOW: f64 = 0.8;
const ZOOM: f64 = 1.35;
const ZOOM_LENGTH: f64 = 1.8;

/// Si alguien ya le metió mano al clip.
pub fn touched(edit: &Value) -> bool {
    ["cuts", "zooms", "speeds", "notes", "sounds"].iter().any(|k| edit[*k].as_array().is_some_and(|l| !l.is_empty())) || (edit["range"] != "auto" && (edit["in"].is_number() || edit["out"].is_number()))
}

/// El grito más fuerte: cuándo arranca. `None` si nada se destaca.
pub fn shout(wave: &[(f64, f64)]) -> Option<f64> {
    let mut levels: Vec<f64> = wave.iter().map(|p| p.1).filter(|db| *db > -55.0).collect();
    if levels.len() < 20 {
        return None;
    }
    levels.sort_by(f64::total_cmp);
    let normal = levels[levels.len() / 2];
    let (at, level) = wave
        .iter()
        .enumerate()
        .map(|(i, (t, _))| (*t, energy_mean(wave[i..].iter().take_while(|p| p.0 < t + SHOUT_WINDOW).map(|p| p.1))))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    (level - normal >= SHOUT_DB).then_some(at)
}

/// Lo que cambia en la edición y cómo contarlo. `None` si no hay nada para hacer.
pub fn assemble(edit: &Value, wave: &[(f64, f64)], duration: f64) -> Option<(Value, String)> {
    let mut next = if edit.is_object() { edit.clone() } else { json!({}) };
    let mut done = Vec::new();
    let found: Vec<Value> = silences(wave, 0.0, duration, SILENCE_MIN, SILENCE_PAD).iter().map(|(a, b)| json!([a, b])).collect();
    let cuts = clean_cuts(&found, 0.0, duration);
    if !cuts.is_empty() {
        let seconds: f64 = cuts.iter().map(|(a, b)| b - a).sum();
        done.push(format!("{} s de silencio afuera", format!("{seconds:.1}").replace('.', ",")));
        next["cuts"] = json!(cuts.iter().map(|(a, b)| [*a, *b]).collect::<Vec<_>>());
    }
    if let Some(at) = shout(wave) {
        let round = |t: f64| (t * 100.0).round() / 100.0;
        let (s, e) = (round((at - 0.2).max(0.0)), round((at - 0.2 + ZOOM_LENGTH).min(duration)));
        if e - s >= 0.5 {
            next["zooms"] = json!([{ "s": s, "e": e, "v": ZOOM }]);
            done.push("un zoom en el grito".to_string());
        }
    }
    (!done.is_empty()).then(|| (next, done.join(" y ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(level: impl Fn(f64) -> f64) -> Vec<(f64, f64)> {
        (0..200).map(|i| f64::from(i) / 10.0).map(|t| (t, level(t))).collect()
    }

    #[test]
    fn saca_el_silencio_y_acerca_en_el_grito() {
        let points = wave(|t| if (4.0..7.0).contains(&t) { -70.0 } else if (12.0..13.0).contains(&t) { -6.0 } else { -25.0 });
        let (edit, told) = assemble(&json!({ "title": "Hola" }), &points, 20.0).unwrap();
        assert_eq!(edit["cuts"], json!([[4.12, 6.88]]));
        let zoom = &edit["zooms"][0];
        assert!(zoom["s"].as_f64().unwrap() > 11.0 && zoom["s"].as_f64().unwrap() < 12.5, "{zoom}");
        assert_eq!(edit["title"], "Hola", "lo que ya tenía queda");
        assert_eq!(told, "2,8 s de silencio afuera y un zoom en el grito");
        assert!(touched(&edit));
    }

    #[test]
    fn un_clip_parejo_queda_como_esta() {
        assert!(assemble(&json!({}), &wave(|_| -25.0), 20.0).is_none());
        assert!(assemble(&json!({}), &[], 20.0).is_none());
        assert!(!touched(&json!({ "title": "x", "cuts": [] })));
        assert!(touched(&json!({ "in": 2.0 })));
    }
}

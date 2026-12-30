//! Efectos de sonido para los clips. Se generan acá, así no dependen de grabaciones de nadie.

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

pub const SOUNDS: [(&str, &str); 7] = [("pop", "Pop"), ("golpe", "Golpe grave"), ("barrido", "Barrido"), ("campana", "Campana"), ("error", "Error"), ("suspenso", "Suspenso"), ("moneda", "Moneda")];
const RATE: u32 = 48_000;

fn length(key: &str) -> Option<f64> {
    Some(match key {
        "pop" => 0.14,
        "golpe" => 0.9,
        "barrido" => 0.55,
        "campana" => 1.4,
        "error" => 0.6,
        "suspenso" => 1.8,
        "moneda" => 0.55,
        _ => return None,
    })
}

/// Ruido que siempre sale igual.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / f64::from(u32::MAX) * 2.0 - 1.0
    }
}

fn samples(key: &str) -> Option<Vec<f64>> {
    let seconds = length(key)?;
    let count = (seconds * f64::from(RATE)) as usize;
    let (mut noise, mut phase, mut low) = (Noise(0x9E37_79B9), 0.0, 0.0);
    let mut out: Vec<f64> = (0..count)
        .map(|i| {
            let t = i as f64 / f64::from(RATE);
            let part = t / seconds;
            let mut turn = |hz: f64| {
                phase += TAU * hz / f64::from(RATE);
                phase.sin()
            };
            match key {
                "pop" => turn(900.0 - 600.0 * part) * (-t * 34.0).exp(),
                "golpe" => turn(48.0 + 90.0 * (-t * 18.0).exp()) * (-t * 4.5).exp() + noise.next() * (-t * 60.0).exp() * 0.5,
                "barrido" => {
                    // Ruido filtrado que se abre hacia la mitad
                    let open = (part * std::f64::consts::PI).sin();
                    low += (noise.next() - low) * (0.02 + 0.35 * open * open);
                    low * open * open * 1.6
                }
                "campana" => [1.0, 2.76, 5.4].iter().zip([1.0, 0.45, 0.2]).map(|(k, a)| (TAU * 660.0 * k * t).sin() * a * (-t * (2.5 + k)).exp()).sum::<f64>(),
                "error" => {
                    let on = if (0.24..0.32).contains(&t) { 0.0 } else { 1.0 };
                    turn(if t < 0.28 { 196.0 } else { 147.0 }).signum() * 0.45 * on
                }
                "suspenso" => turn(110.0 + 520.0 * part * part) * part * 0.7 + noise.next() * part * part * 0.12,
                _ => turn(if t < 0.08 { 988.0 } else { 1319.0 }).signum() * 0.4 * (-t * 6.0).exp(),
            }
        })
        .collect();
    // Las puntas suben y bajan en 4 ms: sin eso se oye un chasquido
    let edge = RATE as usize / 250;
    for i in 0..edge.min(count / 2) {
        let k = i as f64 / edge as f64;
        out[i] *= k;
        out[count - 1 - i] *= k;
    }
    let top = out.iter().fold(0.0f64, |m, v| m.max(v.abs())).max(1e-6);
    out.iter_mut().for_each(|v| *v *= 0.7 / top);
    Some(out)
}

fn wav(samples: &[f64]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    samples.iter().for_each(|v| out.extend(((v * 32767.0) as i16).to_le_bytes()));
    out
}

/// El archivo de un efecto, creándolo si hace falta, y cuánto dura.
pub fn file(key: &str, folder: &Path) -> Option<(PathBuf, f64)> {
    let seconds = length(key)?;
    let path = folder.join(format!("{key}.wav"));
    if !path.is_file() {
        std::fs::create_dir_all(folder).ok()?;
        std::fs::write(&path, wav(&samples(key)?)).ok()?;
    }
    Some((path, seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_efecto_suena_y_no_satura() {
        for (key, _) in SOUNDS {
            let all = samples(key).expect(key);
            let top = all.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            assert!((0.65..=0.71).contains(&top), "{key}: {top}");
            assert!(all[0].abs() < 0.01 && all[all.len() - 1].abs() < 0.01, "{key} chasquea");
        }
        assert!(samples("otro").is_none());
    }

    #[test]
    fn el_archivo_dura_lo_que_dice() {
        let folder = std::env::temp_dir().join(format!("hub_sonidos_{}", std::process::id()));
        let (path, seconds) = file("pop", &folder).unwrap();
        let size = std::fs::metadata(&path).unwrap().len();
        assert_eq!(size, 44 + 2 * (seconds * f64::from(RATE)) as u64);
        assert!(file("../otro", &folder).is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }
}

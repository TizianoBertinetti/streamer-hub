//! Picos en la voz: qué tan fuerte suena el stream entre 250 y 3500 Hz, segundo a segundo
//! (`app/clip_audio.py`). Un pico es un tramo bastante por encima de la mediana de todo lo escuchado.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write as _;
use std::os::windows::process::CommandExt as _;
use std::process::{Command, Stdio};

/// Cada medición cubre medio segundo.
const FLOOR_DB: f64 = -90.0;
/// Por debajo de esto es silencio y no cuenta para lo normal.
const SOUND_MIN: f64 = -55.0;
/// Un pico se mide con el promedio de 2 s: un golpe suelto no alcanza.
const SMOOTH: i64 = 2;
/// Cuántos dB mueve lo aprendido del canal (de 0,75 a 1,25 son ±2 dB).
const BIAS_DB: f64 = 8.0;
/// Dos picos de voz quedan al menos así de separados.
const APART: f64 = 45.0;
const NO_WINDOW: u32 = 0x0800_0000;

/// Cuántos dB por encima de lo normal para que cuente (6 dB es el doble de fuerte).
pub fn excess_needed(sensitivity: &str) -> f64 {
    match sensitivity {
        "baja" => 13.0,
        "alta" => 11.0,
        _ => 12.0,
    }
}

/// Puntaje en la escala del chat: +12 dB vale como el chat a 4 veces lo normal.
pub fn voice_score(excess: f64) -> f64 {
    ((4.0 + (excess - 12.0)) * 100.0).round() / 100.0
}

/// Lee lo que escribe el filtro `astats`: `[(segundos, dB)]`.
pub fn parse_astats(text: &str) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut time = None;
    for line in text.lines() {
        if line.starts_with("frame:") {
            time = line.rsplit_once("pts_time:").and_then(|(_, t)| t.trim().parse::<f64>().ok());
        } else if let (Some((_, raw)), Some(t)) = (line.split_once("RMS_level="), time) {
            let db = raw.trim().parse::<f64>().ok().filter(|d| d.is_finite()).unwrap_or(FLOOR_DB);
            out.push((t, db.max(FLOOR_DB)));
        }
    }
    out
}

/// Deja solo la voz y mide su volumen cada medio segundo (4000 muestras a 8 kHz).
pub const FILTER: &str = "aresample=8000,pan=mono|c0=0.5*c0+0.5*c1,highpass=f=250,lowpass=f=3500,asetnsamples=n=4000:p=0,astats=metadata=1:reset=1:measure_perchannel=none:measure_overall=RMS_level,ametadata=print:file=-";

/// Video o audio (los bytes de un .ts) -> `[(segundos, dB)]` cada medio segundo.
pub fn loudness(data: Vec<u8>) -> Vec<(f64, f64)> {
    let filter = FILTER;
    let child = Command::new("ffmpeg")
        .args(["-v", "error", "-i", "pipe:0", "-vn", "-af", filter, "-f", "null", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn();
    let Ok(mut child) = child else { return Vec::new() };
    let Some(mut stdin) = child.stdin.take() else { return Vec::new() };
    std::thread::spawn(move || {
        let _ = stdin.write_all(&data);
    });
    child.wait_with_output().map_or_else(|_| Vec::new(), |output| parse_astats(&String::from_utf8_lossy(&output.stdout)))
}

/// Lo mismo, leyendo un archivo de la compu (para dibujar la onda del clip en el editor).
/// Igual que `loudness_file`, pero cada décima de segundo: para encontrar los silencios entre frases.
pub fn loudness_fine(path: &std::path::Path) -> Vec<(f64, f64)> {
    loudness_with(path, &FILTER.replace("n=4000", "n=800"))
}

pub fn loudness_file(path: &std::path::Path) -> Vec<(f64, f64)> {
    loudness_with(path, FILTER)
}

fn loudness_with(path: &std::path::Path, filter: &str) -> Vec<(f64, f64)> {
    Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-vn", "-af", filter, "-f", "null", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .output()
        .map_or_else(|_| Vec::new(), |output| parse_astats(&String::from_utf8_lossy(&output.stdout)))
}

/// Promedio de volúmenes por energía: un grito pesa lo que tiene que pesar.
pub fn energy_mean(values: impl IntoIterator<Item = f64>) -> f64 {
    let (mut sum, mut count) = (0.0, 0);
    for db in values {
        sum += 10f64.powf(db / 10.0);
        count += 1;
    }
    if count == 0 {
        FLOOR_DB
    } else {
        10.0 * (sum / f64::from(count)).log10()
    }
}

/// `[(hora, dB)]` cada medio segundo -> `{segundo: dB}`.
pub fn per_second(points: &[(f64, f64)]) -> BTreeMap<i64, f64> {
    let mut buckets: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    for (t, db) in points {
        buckets.entry(*t as i64).or_default().push(*db);
    }
    buckets.into_iter().map(|(second, values)| (second, energy_mean(values))).collect()
}

/// Lo normal del stream: la mediana de los segundos con sonido.
pub fn normal_level(values: impl IntoIterator<Item = f64>) -> Option<f64> {
    let mut sounded: Vec<f64> = values.into_iter().filter(|v| *v > SOUND_MIN).collect();
    if sounded.len() < 30 {
        return None;
    }
    sounded.sort_by(f64::total_cmp);
    Some(sounded[sounded.len() / 2])
}

fn smooth_at(seconds: &BTreeMap<i64, f64>, t: i64) -> f64 {
    energy_mean((t..t + SMOOTH).filter_map(|k| seconds.get(&k).copied()))
}

/// `{segundo: dB}` -> `[(segundo, dB sobre lo normal)]`.
pub fn excess_series(seconds: &BTreeMap<i64, f64>) -> Vec<(i64, f64)> {
    let Some(base) = normal_level(seconds.values().copied()) else { return Vec::new() };
    seconds.keys().map(|t| (*t, smooth_at(seconds, *t) - base)).collect()
}

/// Un pico de voz en un VOD.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoicePeak {
    pub t: f64,
    pub excess: f64,
    pub first: f64,
}

/// Los picos de todo un VOD, ordenados por hora.
pub fn find_voice_peaks(seconds: &BTreeMap<i64, f64>, sensitivity: &str) -> Vec<VoicePeak> {
    let need = excess_needed(sensitivity);
    let mut groups: Vec<(i64, i64, i64, f64)> = Vec::new();
    for (t, excess) in excess_series(seconds).into_iter().filter(|(_, e)| *e >= need) {
        match groups.last_mut() {
            Some(group) if t - group.1 <= 2 => {
                group.1 = t;
                if excess > group.3 {
                    (group.2, group.3) = (t, excess);
                }
            }
            _ => groups.push((t, t, t, excess)),
        }
    }
    groups.sort_by(|a, b| b.3.total_cmp(&a.3));
    let mut chosen: Vec<(i64, i64, i64, f64)> = Vec::new();
    for group in groups {
        if chosen.iter().all(|c| ((group.2 - c.2) as f64).abs() >= APART) {
            chosen.push(group);
        }
    }
    chosen.sort_by_key(|g| g.2);
    chosen.into_iter().map(|(first, _, t, excess)| VoicePeak { t: t as f64, excess: (excess * 10.0).round() / 10.0, first: first as f64 }).collect()
}

/// Picos en la voz en vivo. Lo normal sale de un histograma: no guarda horas de datos.
#[derive(Debug)]
pub struct VoiceDetector {
    pub sensitivity: String,
    pub cooldown: f64,
    /// Lo aprendido del canal: más de 1 avisa antes, menos de 1 pide más.
    pub bias: f64,
    seconds: BTreeMap<i64, f64>,
    hist: HashMap<i64, u64>,
    sounded: u64,
    cool_until: f64,
    done: HashSet<i64>,
}

impl VoiceDetector {
    /// Segundos con sonido antes de animarse a avisar.
    const WARMUP: u64 = 300;
    /// Un tramo fuerte largo se avisa a los 6 s, sin esperar a que termine.
    const MAX_RUN: usize = 6;
    const KEEP: i64 = 60;

    pub fn new(sensitivity: &str, cooldown: f64) -> Self {
        VoiceDetector { sensitivity: sensitivity.to_string(), cooldown, bias: 1.0, seconds: BTreeMap::new(), hist: HashMap::new(), sounded: 0, cool_until: 0.0, done: HashSet::new() }
    }

    fn normal(&self) -> Option<f64> {
        if self.sounded < 30 {
            return None;
        }
        let mut bins: Vec<(&i64, &u64)> = self.hist.iter().collect();
        bins.sort_by_key(|(bin, _)| **bin);
        let mut seen = 0;
        for (bin, count) in bins {
            seen += count;
            if seen * 2 >= self.sounded {
                return Some(*bin as f64 / 2.0);
            }
        }
        None
    }

    /// `[(hora real, dB)]` cada medio segundo.
    pub fn add(&mut self, points: &[(f64, f64)]) {
        for (second, db) in per_second(points) {
            if self.seconds.contains_key(&second) {
                continue;
            }
            self.seconds.insert(second, db);
            if db > SOUND_MIN {
                *self.hist.entry((db * 2.0).round() as i64).or_insert(0) += 1;
                self.sounded += 1;
            }
        }
        if let Some(last) = self.seconds.keys().next_back().copied() {
            self.seconds.retain(|s, _| *s >= last - Self::KEEP);
            self.done.retain(|s| *s >= last - Self::KEEP);
        }
    }

    /// Devuelve (hora del pico, dB sobre lo normal, primer segundo fuerte).
    pub fn check(&mut self) -> Option<(f64, f64, f64)> {
        let base = self.normal()?;
        let last = *self.seconds.keys().next_back()?;
        if self.sounded < Self::WARMUP {
            return None;
        }
        let need = excess_needed(&self.sensitivity) + (1.0 - self.bias) * BIAS_DB;
        let (mut run, mut ended): (Vec<(i64, f64)>, bool) = (Vec::new(), false);
        for s in (last - 20)..=last {
            if self.done.contains(&s) || (s as f64) < self.cool_until || !self.seconds.contains_key(&s) {
                if !run.is_empty() {
                    ended = true;
                    break;
                }
                continue;
            }
            let excess = smooth_at(&self.seconds, s) - base;
            if excess >= need {
                run.push((s, excess));
            } else if !run.is_empty() {
                ended = true;
                break;
            }
        }
        if run.is_empty() || (!ended && run.len() < Self::MAX_RUN) {
            return None;
        }
        let (peak, excess) = run.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;
        // Dónde empezó el grito: el primer segundo que ya suena fuerte por sí solo
        let first = run.iter().find(|(s, _)| self.seconds[s] - base >= need * 0.75).map_or(run[0].0, |r| r.0);
        self.cool_until = peak as f64 + self.cooldown;
        self.done.extend(run[0].0..=run[run.len() - 1].0);
        Some((peak as f64, (excess * 10.0).round() / 10.0, first as f64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_la_salida_de_ffmpeg() {
        let text = "frame:0    pts:0       pts_time:0\nlavfi.astats.Overall.RMS_level=-23.5\nframe:1    pts:4000    pts_time:0.5\nlavfi.astats.Overall.RMS_level=-inf\n";
        assert_eq!(parse_astats(text), [(0.0, -23.5), (0.5, -90.0)]);
    }

    #[test]
    fn el_promedio_es_por_energia() {
        assert!((energy_mean([-10.0, -10.0]) + 10.0).abs() < 1e-9);
        assert!(energy_mean([0.0, -90.0]) > -3.5);
        assert_eq!(energy_mean([]), -90.0);
    }

    #[test]
    fn el_puntaje_sigue_la_escala_del_chat() {
        assert_eq!((voice_score(12.0), voice_score(14.0)), (4.0, 6.0));
    }

    fn stream(peaks: &[i64]) -> BTreeMap<i64, f64> {
        (0..600).map(|s| (s, if peaks.iter().any(|p| (*p..*p + 4).contains(&s)) { -8.0 } else { -30.0 })).collect()
    }

    #[test]
    fn encuentra_los_gritos_del_vod() {
        let found = find_voice_peaks(&stream(&[100, 300]), "normal");
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].first, found[1].first), (99.0, 299.0));
        assert!(found[0].excess >= 12.0);
    }

    #[test]
    fn dos_gritos_seguidos_son_uno_solo() {
        assert_eq!(find_voice_peaks(&stream(&[100, 120]), "normal").len(), 1);
    }

    #[test]
    fn sin_sonido_no_hay_picos() {
        let quiet: BTreeMap<i64, f64> = (0..600).map(|s| (s, -80.0)).collect();
        assert!(find_voice_peaks(&quiet, "normal").is_empty());
    }

    #[test]
    fn en_vivo_espera_a_saber_que_es_normal() {
        let mut detector = VoiceDetector::new("normal", 45.0);
        detector.add(&(0..100).map(|s| (f64::from(s), -30.0)).collect::<Vec<_>>());
        detector.add(&(100..106).map(|s| (f64::from(s), -5.0)).collect::<Vec<_>>());
        assert!(detector.check().is_none());
    }

    #[test]
    fn en_vivo_avisa_un_grito_una_sola_vez() {
        let mut detector = VoiceDetector::new("normal", 45.0);
        detector.add(&(0..400).map(|s| (f64::from(s), -30.0)).collect::<Vec<_>>());
        assert!(detector.check().is_none());
        detector.add(&(400..404).map(|s| (f64::from(s), -5.0)).collect::<Vec<_>>());
        detector.add(&(404..408).map(|s| (f64::from(s), -30.0)).collect::<Vec<_>>());
        let (peak, excess, first) = detector.check().expect("un pico");
        assert!((399.0..404.0).contains(&peak) && excess >= 12.0 && first <= peak);
        assert!(detector.check().is_none());
    }
}

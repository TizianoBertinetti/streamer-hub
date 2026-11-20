//! La línea de tiempo de una exportación: qué tramos del clip quedan, a qué velocidad, y en qué segundo
//! del video final cae cada momento del original. La usan los subtítulos, el zoom y ffmpeg.

use serde_json::Value;

/// Un tramo que queda: (desde, hasta, velocidad), en segundos del clip original.
pub type Segment = (f64, f64, f64);

pub const ZOOMS: [(f64, &str); 3] = [(1.15, "Suave"), (1.35, "Medio"), (1.6, "Fuerte")];
pub const SPEEDS: [(f64, &str); 4] = [(0.5, "Lenta ×0,5"), (0.75, "Lenta ×0,75"), (1.5, "Rápida ×1,5"), (2.0, "Rápida ×2")];

/// Tramos con un valor (`[{s, e, v}]`): ordenados, dentro del clip, sin pisarse y con el valor en rango.
pub fn clean_ranges(list: &Value, start: f64, end: f64, low: f64, high: f64) -> Vec<Segment> {
    let mut out: Vec<Segment> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let (s, e) = (r["s"].as_f64()?.max(start), r["e"].as_f64()?.min(end));
            (e - s >= 0.2).then(|| (s, e, r["v"].as_f64().unwrap_or(1.0).clamp(low, high)))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut clean: Vec<Segment> = Vec::new();
    for range in out {
        match clean.last() {
            Some(last) if range.0 < last.1 => {}
            _ => clean.push(range),
        }
    }
    clean
}

/// Lo que queda del clip, partido donde cambia la velocidad.
pub fn segments(start: f64, end: f64, cuts: &[(f64, f64)], speeds: &[Segment]) -> Vec<Segment> {
    let mut kept = Vec::new();
    let mut at = start;
    for (a, b) in cuts.iter().filter(|(a, b)| *b > start && *a < end) {
        if *a > at {
            kept.push((at, *a));
        }
        at = at.max(*b);
    }
    if end > at {
        kept.push((at, end));
    }
    let mut out = Vec::new();
    for (a, b) in kept {
        let mut cursor = a;
        for (s, e, v) in speeds.iter().filter(|(s, e, _)| *e > a && *s < b) {
            let (s, e) = (s.max(a), e.min(b));
            if s > cursor {
                out.push((cursor, s, 1.0));
            }
            out.push((s, e, *v));
            cursor = e;
        }
        if b > cursor {
            out.push((cursor, b, 1.0));
        }
    }
    out.retain(|(a, b, _)| b - a > 0.01);
    out
}

/// En qué segundo del video final cae un momento del clip (lo quitado se salta).
pub fn out_time(segments: &[Segment], t: f64) -> f64 {
    let mut total = 0.0;
    for (a, b, v) in segments {
        if t <= *a {
            return total;
        }
        if t < *b {
            return total + (t - a) / v;
        }
        total += (b - a) / v;
    }
    total
}

/// Cuánto dura el video final.
pub fn total(segments: &[Segment]) -> f64 {
    segments.iter().map(|(a, b, v)| (b - a) / v).sum()
}

/// El zoom que toca en un momento del clip (1 si no hay).
pub fn zoom_at(zooms: &[Segment], t: f64) -> f64 {
    zooms.iter().find(|(s, e, _)| *s <= t && t < *e).map_or(1.0, |z| z.2)
}

/// Encadena los zooms sobre `[input]` (ya del tamaño final `w`×`h`) y deja el resultado en `[output]`.
/// Es un zoom de golpe al centro, como en los clips de TikTok.
pub fn zoom_filter(zooms: &[Segment], segments: &[Segment], input: &str, output: &str, w: i64, h: i64) -> String {
    if zooms.is_empty() {
        return format!("[{input}]null[{output}]");
    }
    let mut parts = Vec::new();
    let mut current = input.to_string();
    for (index, (s, e, z)) in zooms.iter().enumerate() {
        let (from, until) = (out_time(segments, *s), out_time(segments, *e));
        if until - from < 0.05 {
            continue;
        }
        let (cw, ch) = (even(w as f64 / z), even(h as f64 / z));
        let next = if index + 1 == zooms.len() { output.to_string() } else { format!("zm{index}") };
        parts.push(format!("[{current}]split=2[za{index}][zb{index}];[zb{index}]crop={cw}:{ch}:{}:{},scale={w}:{h},setsar=1[zc{index}];[za{index}][zc{index}]overlay=0:0:enable='between(t,{from:.3},{until:.3})'[{next}]", (w - cw) / 2, (h - ch) / 2));
        current = next;
    }
    if current != output {
        parts.push(format!("[{current}]null[{output}]"));
    }
    parts.join(";")
}

fn even(value: f64) -> i64 {
    ((value / 2.0).round() as i64 * 2).max(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sin_cambios_es_un_solo_tramo() {
        assert_eq!(segments(5.0, 20.0, &[], &[]), [(5.0, 20.0, 1.0)]);
        assert_eq!(out_time(&segments(5.0, 20.0, &[], &[]), 10.0), 5.0);
    }

    #[test]
    fn lo_quitado_y_la_velocidad_corren_el_tiempo() {
        // De 0 a 30, sin 10–15, y de 20 a 24 en cámara lenta
        let segs = segments(0.0, 30.0, &[(10.0, 15.0)], &[(20.0, 24.0, 0.5)]);
        assert_eq!(segs, [(0.0, 10.0, 1.0), (15.0, 20.0, 1.0), (20.0, 24.0, 0.5), (24.0, 30.0, 1.0)]);
        assert_eq!(out_time(&segs, 12.0), 10.0, "lo quitado cae donde sigue");
        assert_eq!(out_time(&segs, 22.0), 19.0, "15 + 4 de lenta");
        assert_eq!(out_time(&segs, 30.0), 29.0);
        assert_eq!(total(&segs), 29.0);
    }

    #[test]
    fn la_velocidad_que_cruza_un_tramo_quitado_se_parte() {
        let segs = segments(0.0, 20.0, &[(8.0, 12.0)], &[(6.0, 14.0, 2.0)]);
        assert_eq!(segs, [(0.0, 6.0, 1.0), (6.0, 8.0, 2.0), (12.0, 14.0, 2.0), (14.0, 20.0, 1.0)]);
    }

    #[test]
    fn los_tramos_se_limpian() {
        let list = json!([{ "s": 12, "e": 14, "v": 9 }, { "s": 1, "e": 3, "v": 0.5 }, { "s": 13, "e": 16, "v": 2 }, { "s": 40, "e": 50, "v": 2 }, { "s": 5, "e": 5.1 }]);
        assert_eq!(clean_ranges(&list, 0.0, 30.0, 0.5, 2.0), [(1.0, 3.0, 0.5), (12.0, 14.0, 2.0)]);
    }

    #[test]
    fn el_zoom_usa_el_tiempo_del_video_final() {
        let segs = segments(10.0, 40.0, &[(12.0, 14.0)], &[]);
        let filter = zoom_filter(&[(20.0, 22.0, 1.5)], &segs, "v1", "v2", 1080, 1920);
        assert!(filter.contains("crop=720:1280:180:320,scale=1080:1920"), "{filter}");
        assert!(filter.contains("enable='between(t,8.000,10.000)'"), "{filter}");
        assert!(filter.ends_with("[v2]"), "{filter}");
        assert_eq!(zoom_filter(&[], &segs, "v1", "v2", 1080, 1920), "[v1]null[v2]");
        assert_eq!(zoom_at(&[(20.0, 22.0, 1.5)], 21.0), 1.5);
        assert_eq!(zoom_at(&[(20.0, 22.0, 1.5)], 23.0), 1.0);
    }
}

//! Unir varios momentos en un solo video horizontal, con capítulos: lo usan la recopilación y el video largo.
//!
//! Cada momento se exporta con su edición y todos con el mismo tamaño, cuadros por segundo y codificador;
//! después se pegan sin volver a comprimir.

use crate::clipper::ExportJob;
use std::path::PathBuf;

/// Cuánto dura cada momento cuando se busca para una recopilación: con más contexto que un clip suelto.
pub const MOMENT_SECONDS: f64 = 60.0;
/// YouTube pide capítulos de 10 segundos o más, al menos tres, y que el primero arranque en 0:00.
const CHAPTER_MIN: f64 = 10.0;

/// Un video de varias partes ya decidido.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LongJob {
    pub name: String,
    pub folder: PathBuf,
    /// Los momentos en orden, con el nombre de su capítulo.
    pub parts: Vec<(String, ExportJob)>,
    /// Lo que se bajó solo para armarlo: se borra al terminar.
    pub temp: Option<PathBuf>,
}

/// Lo que quedó hecho.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LongVideo {
    pub name: String,
    pub file: String,
    pub seconds: f64,
    /// La lista lista para pegar en la descripción de YouTube.
    pub chapters: String,
}

/// Los minutos de «Una recopilación» (`recopilacion_10`), si ese es el modo.
pub fn minutes_of(mode: &str) -> Option<usize> {
    mode.strip_prefix("recopilacion_")?.parse().ok()
}

/// El tamaño y los cuadros por segundo de todo el video: los del mejor momento, sin pasar de 1080p60.
pub fn frame_for(sources: &[(i64, f64)]) -> (i64, i64, i64) {
    let height = sources.iter().map(|s| s.0).max().unwrap_or(0);
    let fps = if sources.iter().any(|s| s.1 > 45.0) { 60 } else { 30 };
    if height >= 900 { (1920, 1080, fps) } else { (1280, 720, fps) }
}

/// Dónde empieza cada capítulo. Un momento muy corto queda adentro del anterior.
pub fn chapters(parts: &[(String, f64)]) -> Vec<(f64, String)> {
    let mut out: Vec<(f64, String)> = Vec::new();
    let (mut at, mut from) = (0.0, 0.0);
    for (name, seconds) in parts {
        // El gancho lleva el nombre de lo que sigue: es un solo capítulo
        if out.last().is_some_and(|last| last.1 == *name) {
            at += seconds;
            continue;
        }
        if out.is_empty() || (at - from >= CHAPTER_MIN && *seconds >= CHAPTER_MIN) {
            out.push((at, name.clone()));
            from = at;
        }
        at += seconds;
    }
    out
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as i64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// «0:00 Título», un renglón por capítulo.
pub fn chapters_text(list: &[(f64, String)]) -> String {
    list.iter().map(|(at, name)| format!("{} {}", clock(*at), name.replace(['\n', '\r'], " "))).collect::<Vec<_>>().join("\n")
}

/// Los capítulos adentro del archivo, para los reproductores que los muestran.
pub fn metadata(list: &[(f64, String)], total: f64) -> String {
    let safe = |text: &str| text.chars().flat_map(|c| if "=;#\\\n".contains(c) { vec!['\\', c] } else { vec![c] }).collect::<String>();
    let mut out = String::from(";FFMETADATA1\n");
    for (i, (at, name)) in list.iter().enumerate() {
        let end = list.get(i + 1).map_or(total, |next| next.0);
        out.push_str(&format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={:.0}\nEND={:.0}\ntitle={}\n", at * 1000.0, end * 1000.0, safe(name)));
    }
    out
}

/// Saca lo repetido: si un momento arranca antes de que termine el anterior del mismo canal, empieza donde aquel terminó.
/// Cada parte es (canal, hora real del segundo 0, desde, hasta). Devuelve desde dónde usarla, o `None` si no queda casi nada.
pub fn without_overlap(parts: &[(String, f64, f64, f64)]) -> Vec<Option<f64>> {
    let mut shown: std::collections::HashMap<&str, f64> = std::collections::HashMap::new();
    let mut out = Vec::with_capacity(parts.len());
    for (source, zero, from, until) in parts {
        let last = shown.entry(source).or_insert(f64::MIN);
        let start = from.max(*last - zero);
        if until - start < 3.0 {
            out.push(None);
            continue;
        }
        *last = last.max(zero + until);
        out.push(Some(start));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_capitulos_cumplen_lo_que_pide_youtube() {
        let parts = [("Arranca", 60.0), ("Cortito", 6.0), ("Golazo", 45.5), ("Final", 50.0)].map(|(n, s)| (n.to_string(), s));
        let list = chapters(&parts);
        assert_eq!(chapters_text(&list), "0:00 Arranca\n1:06 Golazo\n1:51 Final");
        let hook = [("Jefe", 8.0), ("Jefe", 60.0), ("Fin", 30.0)].map(|(n, s)| (n.to_string(), s));
        assert_eq!(chapters_text(&chapters(&hook)), "0:00 Jefe\n1:08 Fin");
        assert_eq!(chapters_text(&[(3725.0, "Tarde\nya".into())]), "1:02:05 Tarde ya");
        let meta = metadata(&list, 161.5);
        assert!(meta.starts_with(";FFMETADATA1\n") && meta.contains("START=66000\nEND=111500\ntitle=Golazo\n") && meta.contains("END=161500\ntitle=Final"), "{meta}");
        assert!(metadata(&[(0.0, "a=b;c".into())], 5.0).contains("title=a\\=b\\;c"));
    }

    #[test]
    fn el_tamano_sale_del_mejor_momento() {
        assert_eq!(frame_for(&[(720, 30.0), (1080, 60.0)]), (1920, 1080, 60));
        assert_eq!(frame_for(&[(480, 30.0)]), (1280, 720, 30));
        assert_eq!(frame_for(&[(1440, 29.97)]), (1920, 1080, 30));
    }

    #[test]
    fn dos_momentos_pegados_no_se_repiten() {
        let a = |zero: f64| ("kick:ana".to_string(), zero, 0.0, 60.0);
        // El segundo empieza 40 s después del primero: se usan sus últimos 40
        assert_eq!(without_overlap(&[a(1000.0), a(1040.0), a(1042.0), a(2000.0)]), [Some(0.0), Some(20.0), None, Some(0.0)]);
        let other = ("kick:beto".to_string(), 1000.0, 5.0, 60.0);
        assert_eq!(without_overlap(&[a(1000.0), other]), [Some(0.0), Some(5.0)]);
    }

    #[test]
    fn lee_los_minutos_del_modo() {
        assert_eq!((minutes_of("recopilacion_10"), minutes_of("fuertes"), minutes_of("10")), (Some(10), None, None));
    }
}

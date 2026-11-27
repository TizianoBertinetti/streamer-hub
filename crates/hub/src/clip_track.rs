//! Lo que el editor del Clipper hace solo: quitar los silencios y seguir la cara en el formato vertical.
//! Las caras las busca el detector que trae Windows (`Windows.Media.FaceAnalysis`), sin modelos aparte.

use crate::clip_timeline::{out_time, Segment};
use std::io::Read as _;
use std::os::windows::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

const NO_WINDOW: u32 = 0x0800_0000;
/// Ancho de los cuadros que se miran para buscar caras (más chico = más rápido).
const SCAN_WIDTH: i64 = 480;
/// Cuadros por segundo que se miran.
const SCAN_FPS: f64 = 2.0;
/// Cuánto se puede mover el recorte por segundo (en partes del ancho): sin tirones.
const MAX_SPEED: f64 = 0.35;
/// Lo más que se dibuja en la expresión de ffmpeg (tiene un límite de anidado).
const MAX_KEYS: usize = 40;

/// Tramos en silencio: más bajos que la voz normal del clip y de al menos `min_length` segundos.
/// Deja `pad` segundos de aire a cada lado para no comerse el principio ni el final de las palabras.
pub fn silences(points: &[(f64, f64)], start: f64, end: f64, min_length: f64, pad: f64) -> Vec<(f64, f64)> {
    let inside: Vec<(f64, f64)> = points.iter().copied().filter(|(t, _)| *t >= start && *t < end).collect();
    if inside.len() < 10 {
        return Vec::new();
    }
    // La voz: lo que suena entre lo más fuerte del clip (el percentil 80)
    let mut levels: Vec<f64> = inside.iter().map(|p| p.1).collect();
    levels.sort_by(f64::total_cmp);
    let voice = levels[levels.len() * 4 / 5];
    let quiet = (voice - 18.0).max(-55.0);
    let step = inside.windows(2).map(|w| w[1].0 - w[0].0).fold(f64::INFINITY, f64::min).clamp(0.05, 1.0);
    let mut out = Vec::new();
    let mut run: Option<f64> = None;
    for (index, (t, db)) in inside.iter().enumerate() {
        let last = index + 1 == inside.len();
        if *db < quiet {
            run.get_or_insert(*t);
        }
        if *db >= quiet || last {
            if let Some(from) = run.take() {
                let until = if *db < quiet { t + step } else { *t };
                let (a, b) = (from + pad, until - pad);
                // Lo del principio y el final del clip ya lo recorta la entrada y la salida
                if b - a >= min_length - 2.0 * pad && from > start && until < end {
                    out.push(((a * 100.0).round() / 100.0, (b * 100.0).round() / 100.0));
                }
            }
        }
    }
    out
}

/// Por dónde anda la cara a lo largo del clip: `[(segundo, centro en partes del ancho)]`, suavizado.
pub fn smooth_track(found: &[(f64, Option<f64>)]) -> Vec<(f64, f64)> {
    let first = found.iter().find_map(|(_, x)| *x);
    let Some(mut last) = first else { return Vec::new() };
    // Sin cara en un cuadro: se queda donde estaba
    let held: Vec<(f64, f64)> = found
        .iter()
        .map(|(t, x)| {
            if let Some(x) = x {
                last = *x;
            }
            (*t, last)
        })
        .collect();
    // Promedio de 5 cuadros y un tope de velocidad
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(held.len());
    for index in 0..held.len() {
        let window = &held[index.saturating_sub(2)..(index + 3).min(held.len())];
        let mean = window.iter().map(|p| p.1).sum::<f64>() / window.len() as f64;
        let x = match out.last() {
            Some(&(pt, px)) => {
                let limit = MAX_SPEED * (held[index].0 - pt).max(0.0);
                px + (mean - px).clamp(-limit, limit)
            }
            None => mean,
        };
        out.push((held[index].0, (x * 1000.0).round() / 1000.0));
    }
    simplify(&out, 0.02)
}

/// Dónde está la cara en un segundo del clip, entre los puntos guardados.
pub fn track_at(track: &[(f64, f64)], t: f64) -> Option<f64> {
    let first = track.first()?;
    if t <= first.0 {
        return Some(first.1);
    }
    for pair in track.windows(2) {
        let ((t0, x0), (t1, x1)) = (pair[0], pair[1]);
        if t < t1 {
            return Some(if t1 - t0 < 1e-6 { x1 } else { x0 + (x1 - x0) * (t - t0) / (t1 - t0) });
        }
    }
    track.last().map(|p| p.1)
}

/// Saca los puntos que casi no cambian la línea (Ramer–Douglas–Peucker), para una expresión corta.
pub fn simplify(points: &[(f64, f64)], tolerance: f64) -> Vec<(f64, f64)> {
    fn walk(points: &[(f64, f64)], tolerance: f64, out: &mut Vec<(f64, f64)>) {
        let (first, last) = (points[0], points[points.len() - 1]);
        let far = points[1..points.len() - 1]
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let share = if last.0 > first.0 { (p.0 - first.0) / (last.0 - first.0) } else { 0.0 };
                (i + 1, (p.1 - (first.1 + (last.1 - first.1) * share)).abs())
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        match far {
            Some((index, distance)) if distance > tolerance => {
                walk(&points[..=index], tolerance, out);
                out.pop();
                walk(&points[index..], tolerance, out);
            }
            _ => out.extend([first, last]),
        }
    }
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut out = Vec::new();
    walk(points, tolerance, &mut out);
    out.dedup_by(|a, b| a.0 == b.0);
    let mut tolerance = tolerance;
    while out.len() > MAX_KEYS {
        tolerance *= 1.5;
        out = simplify(points, tolerance);
    }
    out
}

/// La `x` del recorte para ffmpeg: sigue la cara (en el tiempo del video final, con lo quitado y las
/// velocidades), sin salirse del cuadro. `width`: ancho del video; `crop`: ancho del recorte.
pub fn x_expression(track: &[(f64, f64)], segments: &[Segment], width: i64, crop: i64) -> String {
    let room = (width - crop).max(0) as f64;
    let x_of = |share: f64| (share * width as f64 - crop as f64 / 2.0).clamp(0.0, room).round();
    let keys: Vec<(f64, f64)> = track.iter().map(|(t, share)| (out_time(segments, *t), x_of(*share))).collect();
    let Some(&(_, first)) = keys.first() else { return format!("{}", (room / 2.0).round()) };
    let mut expression = format!("{}", keys[keys.len() - 1].1);
    for pair in keys.windows(2).rev() {
        let ((t0, x0), (t1, x1)) = (pair[0], pair[1]);
        let piece = if (x1 - x0).abs() < 0.5 || t1 - t0 < 1e-3 { format!("{x0}") } else { format!("{x0}+({})*(t-{t0:.3})/{:.3}", x1 - x0, t1 - t0) };
        expression = format!("if(lt(t,{t1:.3}),{piece},{expression})");
    }
    format!("if(lt(t,{:.3}),{first},{expression})", keys[0].0)
}

/// Dónde está la cara más grande de un cuadro en gris, en partes del ancho (`None`: no hay).
fn face_center(detector: &windows::Media::FaceAnalysis::FaceDetector, gray: &[u8], width: u32, height: u32) -> windows::core::Result<Option<f64>> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Storage::Streams::DataWriter;
    let writer = DataWriter::new()?;
    writer.WriteBytes(gray)?;
    let buffer = writer.DetachBuffer()?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Gray8, width as i32, height as i32)?;
    let faces = detector.DetectFacesAsync(&bitmap)?.join()?;
    let mut best: Option<(u32, f64)> = None;
    for face in faces {
        let area = face.FaceBox()?;
        let size = area.Width * area.Height;
        if best.is_none_or(|(b, _)| size > b) {
            best = Some((size, (f64::from(area.X) + f64::from(area.Width) / 2.0) / f64::from(width)));
        }
    }
    Ok(best.map(|b| b.1))
}

/// Recorre el clip buscando caras. `progress`: de 0 a 1. Devuelve el camino suavizado.
pub fn face_track(path: &Path, start: f64, end: f64, progress: &dyn Fn(f64)) -> Result<Vec<(f64, f64)>, String> {
    use windows::Media::FaceAnalysis::FaceDetector;
    if !FaceDetector::IsSupported().unwrap_or(false) {
        return Err("Este Windows no trae el detector de caras.".into());
    }
    let detector = FaceDetector::CreateAsync().and_then(|d| d.join()).map_err(|e| format!("No se pudo abrir el detector de caras ({e})"))?;
    let info = crate::clip_sources::probe(path);
    if info.width == 0 {
        return Err("No se pudo leer el video.".into());
    }
    let (w, h) = (SCAN_WIDTH, ((SCAN_WIDTH * info.height / info.width.max(1)) / 2 * 2).max(2));
    let length = (end - start).max(0.1);
    let mut child = Command::new("ffmpeg")
        .args(["-v", "error", "-ss", &format!("{start:.3}"), "-t", &format!("{length:.3}"), "-i"])
        .arg(path)
        .args(["-vf", &format!("fps={SCAN_FPS},scale={w}:{h},format=gray"), "-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
        .map_err(|_| "Falta ffmpeg.".to_string())?;
    let mut stdout = child.stdout.take().ok_or("ffmpeg no devolvió los cuadros")?;
    let mut frame = vec![0u8; (w * h) as usize];
    let total = (length * SCAN_FPS).ceil().max(1.0);
    let mut found = Vec::new();
    while stdout.read_exact(&mut frame).is_ok() {
        let t = start + found.len() as f64 / SCAN_FPS;
        let center = face_center(&detector, &frame, w as u32, h as u32).map_err(|e| format!("El detector de caras falló ({e})"))?;
        found.push((t, center));
        progress((found.len() as f64 / total).min(1.0));
    }
    let _ = child.wait();
    if found.iter().all(|(_, x)| x.is_none()) {
        return Err("No se encontró ninguna cara en el clip.".into());
    }
    Ok(smooth_track(&found))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip_timeline::segments;

    #[test]
    fn encuentra_los_silencios_del_medio() {
        // Voz a −20 dB, con un silencio de 2 s a los 5 y uno cortito a los 8
        let points: Vec<(f64, f64)> = (0..120).map(|i| f64::from(i) * 0.1).map(|t| (t, if (5.0..7.0).contains(&t) || (8.0..8.3).contains(&t) { -60.0 } else { -20.0 })).collect();
        let found = silences(&points, 0.0, 12.0, 0.5, 0.1);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!((found[0].0 - 5.1).abs() < 0.05 && (found[0].1 - 6.9).abs() < 0.05, "{found:?}");
        // Todo voz: nada que quitar
        let loud: Vec<(f64, f64)> = (0..100).map(|i| (f64::from(i) * 0.1, -20.0)).collect();
        assert!(silences(&loud, 0.0, 10.0, 0.5, 0.1).is_empty());
    }

    #[test]
    fn el_silencio_del_principio_no_se_toca() {
        let points: Vec<(f64, f64)> = (0..100).map(|i| f64::from(i) * 0.1).map(|t| (t, if t < 2.0 { -60.0 } else { -20.0 })).collect();
        assert!(silences(&points, 0.0, 10.0, 0.5, 0.1).is_empty());
    }

    #[test]
    fn el_camino_de_la_cara_es_suave() {
        // La cara salta de la izquierda a la derecha de golpe, y un cuadro sin cara
        let found: Vec<(f64, Option<f64>)> = (0..20).map(|i| (f64::from(i) * 0.5, if i == 3 { None } else if i < 10 { Some(0.3) } else { Some(0.7) })).collect();
        let track = smooth_track(&found);
        assert!(track.len() < found.len(), "se simplifica: {track:?}");
        assert!((track[0].1 - 0.3).abs() < 1e-9);
        // No llega de golpe: se mueve como mucho 0,35 por segundo
        for pair in track.windows(2) {
            assert!((pair[1].1 - pair[0].1).abs() <= MAX_SPEED * (pair[1].0 - pair[0].0) + 0.03, "{track:?}");
        }
        assert!(smooth_track(&[(0.0, None)]).is_empty());
    }

    #[test]
    fn la_expresion_sigue_la_cara_sin_salirse() {
        let segs = segments(0.0, 10.0, &[], &[]);
        // 1920 de ancho, recorte de 608: la x va de 0 a 1312
        let expression = x_expression(&[(0.0, 0.0), (4.0, 0.5), (10.0, 1.0)], &segs, 1920, 608);
        assert!(expression.starts_with("if(lt(t,0.000),0,"), "{expression}");
        assert!(expression.contains("656") && expression.contains("1312"), "{expression}");
        assert_eq!(x_expression(&[], &segs, 1920, 608), "656");
        assert_eq!(track_at(&[(0.0, 0.2), (2.0, 0.6)], 1.0), Some(0.4));
        assert_eq!(track_at(&[(0.0, 0.2), (2.0, 0.6)], 9.0), Some(0.6));
        assert_eq!(track_at(&[], 1.0), None);
    }

    #[test]
    fn el_detector_de_caras_de_windows_responde() {
        use windows::Media::FaceAnalysis::FaceDetector;
        if !FaceDetector::IsSupported().unwrap_or(false) {
            return;
        }
        let detector = FaceDetector::CreateAsync().unwrap().join().unwrap();
        // Un cuadro gris liso: no hay caras, pero el detector tiene que contestar
        assert_eq!(face_center(&detector, &vec![128u8; 320 * 240], 320, 240).unwrap(), None);
    }

    /// A mano: `HUB_FACE_VIDEO=video.mp4 cargo test -p hub cara_en_un_video -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn cara_en_un_video_de_verdad() {
        let Ok(path) = std::env::var("HUB_FACE_VIDEO") else { return };
        let track = face_track(Path::new(&path), 0.0, 20.0, &|_| {}).unwrap();
        println!("{track:?}");
        let points = crate::clip_audio::loudness_fine(Path::new(&path));
        println!("{} puntos, silencios: {:?}", points.len(), silences(&points, 0.0, 20.0, 0.45, 0.12));
        assert!(!track.is_empty());
    }
}

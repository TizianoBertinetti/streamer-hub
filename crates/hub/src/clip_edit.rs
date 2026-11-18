//! La lógica del editor del Clipper, sin interfaz (`app/clip_widgets.py` y `app/clip_render.py`):
//! recorte con manijas, zonas marcadas con el mouse, cómo se arma el video y datos de los gráficos.

use crate::clip_sources::{cam_height, fit_crop, rect_px, VERTICAL};

/// Lo mínimo que puede durar el recorte.
pub const MIN_TRIM: f64 = 1.0;
/// El lado mínimo de una zona, en fracción del cuadro.
pub const MIN_ZONE: f64 = 0.03;
/// Cuántos píxeles alrededor de una manija cuentan como agarrarla.
const HANDLE_REACH: f64 = 8.0;
/// Cuántos píxeles alrededor del borde de una zona cuentan como agarrarlo.
const ZONE_REACH: f64 = 7.0;

pub type Zone = [f64; 4];
/// `(x, y, ancho, alto)` en píxeles.
pub type Area = (f64, f64, f64, f64);

/// Qué se agarró en la línea de tiempo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimGrab {
    In,
    Out,
    Head,
}

/// Qué se agarra según dónde se apretó (todo en píxeles).
pub fn trim_grab(x: f64, in_x: f64, out_x: f64) -> TrimGrab {
    if (x - in_x).abs() <= HANDLE_REACH {
        TrimGrab::In
    } else if (x - out_x).abs() <= HANDLE_REACH {
        TrimGrab::Out
    } else {
        TrimGrab::Head
    }
}

/// El recorte después de mover una manija hasta `t`.
pub fn trim_drag(grab: TrimGrab, t: f64, start: f64, end: f64) -> (f64, f64) {
    match grab {
        TrimGrab::In => (t.min(end - MIN_TRIM).max(0.0), end),
        TrimGrab::Out => (start, t.max(start + MIN_TRIM)),
        TrimGrab::Head => (start, end),
    }
}

/// Lo que dura el clip sin los tramos quitados.
pub fn kept(start: f64, end: f64, cuts: &[(f64, f64)]) -> f64 {
    end - start - cuts.iter().map(|(a, b)| (b.min(end) - a.max(start)).max(0.0)).sum::<f64>()
}

/// Si `t` cae en un tramo quitado, dónde sigue el video.
pub fn skip_cut(t: f64, cuts: &[(f64, f64)]) -> Option<f64> {
    cuts.iter().find(|(a, b)| *a <= t && t < b - 0.05).map(|(_, b)| *b)
}

/// De dónde se agarró una zona.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    /// Afuera de toda zona: se dibuja una nueva.
    New,
    Move,
    Edges { left: bool, right: bool, top: bool, bottom: bool },
}

/// La zona que está bajo el mouse. `point` y las zonas van en fracciones; `frame`, en píxeles.
/// Primero mira la que se está marcando (`active`).
pub fn hit_zone(zones: &[(usize, Zone)], active: usize, point: (f64, f64), frame: (f64, f64)) -> Option<(usize, Grip)> {
    let (reach_x, reach_y) = (ZONE_REACH / frame.0.max(1.0), ZONE_REACH / frame.1.max(1.0));
    let mut ordered: Vec<&(usize, Zone)> = zones.iter().collect();
    ordered.sort_by_key(|(kind, _)| *kind != active);
    ordered.into_iter().find_map(|(kind, [x, y, w, h])| {
        let (right, bottom) = (x + w, y + h);
        let inside = point.0 >= x - reach_x && point.0 <= right + reach_x && point.1 >= y - reach_y && point.1 <= bottom + reach_y;
        if !inside {
            return None;
        }
        let left_edge = (point.0 - x).abs() <= reach_x;
        let right_edge = !left_edge && (point.0 - right).abs() <= reach_x;
        let top_edge = (point.1 - y).abs() <= reach_y;
        let bottom_edge = !top_edge && (point.1 - bottom).abs() <= reach_y;
        let grip = if left_edge || right_edge || top_edge || bottom_edge { Grip::Edges { left: left_edge, right: right_edge, top: top_edge, bottom: bottom_edge } } else { Grip::Move };
        Some((*kind, grip))
    })
}

/// La zona mientras se arrastra, desde `from` hasta `to` (fracciones del cuadro).
pub fn drag_zone(grip: Grip, from: (f64, f64), to: (f64, f64), old: Option<Zone>) -> Zone {
    let to = (to.0.clamp(0.0, 1.0), to.1.clamp(0.0, 1.0));
    let new = [from.0.min(to.0), from.1.min(to.1), (to.0 - from.0).abs(), (to.1 - from.1).abs()];
    let Some([x, y, w, h]) = old else { return new };
    match grip {
        Grip::New => new,
        Grip::Move => [(x + to.0 - from.0).clamp(0.0, 1.0 - w), (y + to.1 - from.1).clamp(0.0, 1.0 - h), w, h],
        Grip::Edges { left, right, top, bottom } => {
            let (mut x0, mut y0, mut x1, mut y1) = (x, y, x + w, y + h);
            if left {
                x0 = to.0.min(x1 - MIN_ZONE);
            }
            if right {
                x1 = to.0.max(x0 + MIN_ZONE);
            }
            if top {
                y0 = to.1.min(y1 - MIN_ZONE);
            }
            if bottom {
                y1 = to.1.max(y0 + MIN_ZONE);
            }
            [x0, y0, x1 - x0, y1 - y0]
        }
    }
}

/// Un clic suelto o un rectángulo mínimo no cuentan como zona.
pub fn zone_is_valid(zone: Zone) -> bool {
    zone[2] >= MIN_ZONE && zone[3] >= MIN_ZONE
}

/// Las zonas que usa cada formato.
pub fn zone_kinds(layout: &str) -> &'static [&'static str] {
    match layout {
        "cam_top" => &["cam", "game"],
        "crop" => &["crop"],
        _ => &[],
    }
}

/// La parte del cuadro que llena el video vertical. `None` si el formato usa el video entero.
pub fn main_crop(layout: &str, width: i64, height: i64, cam: Option<Zone>, game: Option<Zone>, crop: Option<Zone>) -> Option<(i64, i64, i64, i64)> {
    let (vw, vh) = VERTICAL;
    match (layout, cam) {
        ("cam_top", Some(cam)) => Some(fit_crop(game, width, height, vw as f64 / (vh - cam_height(cam, width, height)) as f64)),
        ("crop" | "cam_top", _) => Some(fit_crop(crop.or(game), width, height, vw as f64 / vh as f64)),
        _ => None,
    }
}

/// Cómo se arma el video: igual a lo que después hace ffmpeg.
#[derive(Debug, Clone, PartialEq)]
pub struct Parts {
    pub width: f64,
    pub height: f64,
    /// `(origen en el cuadro, destino en la salida)`.
    pub parts: Vec<(Area, Area)>,
    /// Detrás va el mismo video desenfocado.
    pub blur: bool,
}

fn area((x, y, w, h): (i64, i64, i64, i64)) -> Area {
    (x as f64, y as f64, w as f64, h as f64)
}

pub fn layout_parts(layout: &str, width: i64, height: i64, cam: Option<Zone>, game: Option<Zone>, crop: Option<Zone>) -> Parts {
    let (vw, vh) = (VERTICAL.0 as f64, VERTICAL.1 as f64);
    let whole = (0.0, 0.0, width as f64, height as f64);
    match (layout, cam) {
        ("cam_top", Some(zone)) => {
            let top = cam_height(zone, width, height) as f64;
            let (cx, cy, cw, ch) = area(rect_px(zone, width, height));
            // La cámara llena su franja: se recorta lo que sobra
            let aspect = vw / top;
            let source = if cw / ch > aspect { (cx + (cw - ch * aspect) / 2.0, cy, ch * aspect, ch) } else { (cx, cy + (ch - cw / aspect) / 2.0, cw, cw / aspect) };
            let lower = main_crop(layout, width, height, cam, game, None).map_or(whole, area);
            Parts { width: vw, height: vh, parts: vec![(source, (0.0, 0.0, vw, top)), (lower, (0.0, top, vw, vh - top))], blur: false }
        }
        ("blur", _) => {
            let fitted = vw * height as f64 / width.max(1) as f64;
            Parts { width: vw, height: vh, parts: vec![(whole, (0.0, (vh - fitted) / 2.0, vw, fitted))], blur: true }
        }
        ("crop" | "cam_top", _) => Parts { width: vw, height: vh, parts: vec![(main_crop(layout, width, height, cam, game, crop).map_or(whole, area), (0.0, 0.0, vw, vh))], blur: false },
        _ => Parts { width: width as f64, height: height as f64, parts: vec![(whole, whole)], blur: false },
    }
}

/// El cuadro achicado a casi nada: agrandado de nuevo, queda desenfocado.
pub fn blur_frame(rgba: &[u8], width: u32, height: u32) -> (u32, u32, Vec<u8>) {
    const SMALL: (u32, u32) = (27, 48);
    let crop = (f64::from(height) * f64::from(SMALL.0) / f64::from(SMALL.1)).min(f64::from(width));
    let left = (f64::from(width) - crop) / 2.0;
    let mut out = Vec::with_capacity((SMALL.0 * SMALL.1 * 4) as usize);
    for y in 0..SMALL.1 {
        for x in 0..SMALL.0 {
            let sx = (left + (f64::from(x) + 0.5) / f64::from(SMALL.0) * crop) as usize;
            let sy = ((f64::from(y) + 0.5) / f64::from(SMALL.1) * f64::from(height)) as usize;
            let at = (sy.min(height as usize - 1) * width as usize + sx.min(width as usize - 1)) * 4;
            out.extend_from_slice(rgba.get(at..at + 4).unwrap_or(&[0, 0, 0, 255]));
        }
    }
    (SMALL.0, SMALL.1, out)
}

/// Cada columna del gráfico de un VOD muestra el máximo de sus muestras: un pico corto no se pierde.
pub fn graph_columns(values: &[Option<f64>], columns: usize) -> Vec<Option<f64>> {
    if values.is_empty() || columns == 0 {
        return Vec::new();
    }
    let per = values.len() as f64 / columns as f64;
    (0..columns)
        .map(|column| {
            let from = (column as f64 * per) as usize;
            let to = (((column + 1) as f64 * per) as usize).max(from + 1).min(values.len());
            values.get(from..to).unwrap_or(&[]).iter().flatten().copied().reduce(f64::max)
        })
        .collect()
}

/// El tope del gráfico: un poco más que casi todo, para que los picos no aplasten el resto.
pub fn graph_top(columns: &[Option<f64>]) -> f64 {
    let mut known: Vec<f64> = columns.iter().flatten().copied().collect();
    if known.is_empty() {
        return 1.0;
    }
    known.sort_by(f64::total_cmp);
    (known[known.len() * 98 / 100] * 1.15).max(0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_manija_cercana_se_agarra_y_lejos_mueve_el_cabezal() {
        assert_eq!(trim_grab(103.0, 100.0, 300.0), TrimGrab::In);
        assert_eq!(trim_grab(295.0, 100.0, 300.0), TrimGrab::Out);
        assert_eq!(trim_grab(200.0, 100.0, 300.0), TrimGrab::Head);
    }

    #[test]
    fn el_recorte_nunca_queda_mas_corto_que_el_minimo() {
        assert_eq!(trim_drag(TrimGrab::In, 9.8, 2.0, 10.0), (9.0, 10.0));
        assert_eq!(trim_drag(TrimGrab::Out, 1.0, 2.0, 10.0), (2.0, 3.0));
        assert_eq!(trim_drag(TrimGrab::In, -3.0, 2.0, 10.0), (0.0, 10.0));
        assert_eq!(trim_drag(TrimGrab::Head, 5.0, 2.0, 10.0), (2.0, 10.0));
    }

    #[test]
    fn los_tramos_quitados_se_descuentan_y_se_saltan() {
        let cuts = [(3.0, 5.0), (8.0, 12.0)];
        assert_eq!(kept(2.0, 10.0, &cuts), 4.0);
        assert_eq!(skip_cut(4.0, &cuts), Some(5.0));
        assert_eq!(skip_cut(4.97, &cuts), None);
        assert_eq!(skip_cut(6.0, &cuts), None);
    }

    #[test]
    fn agarra_borde_esquina_o_centro_de_la_zona() {
        let zones = [(0, [0.2, 0.2, 0.4, 0.4])];
        let frame = (1000.0, 500.0);
        assert_eq!(hit_zone(&zones, 0, (0.4, 0.4), frame), Some((0, Grip::Move)));
        assert_eq!(hit_zone(&zones, 0, (0.2, 0.4), frame), Some((0, Grip::Edges { left: true, right: false, top: false, bottom: false })));
        assert_eq!(hit_zone(&zones, 0, (0.6, 0.6), frame), Some((0, Grip::Edges { left: false, right: true, top: false, bottom: true })));
        assert_eq!(hit_zone(&zones, 0, (0.9, 0.9), frame), None);
    }

    #[test]
    fn con_zonas_encimadas_gana_la_que_se_esta_marcando() {
        let zones = [(0, [0.1, 0.1, 0.5, 0.5]), (1, [0.2, 0.2, 0.3, 0.3])];
        assert_eq!(hit_zone(&zones, 1, (0.3, 0.3), (1000.0, 500.0)).map(|h| h.0), Some(1));
        assert_eq!(hit_zone(&zones, 0, (0.3, 0.3), (1000.0, 500.0)).map(|h| h.0), Some(0));
    }

    #[test]
    fn dibuja_mueve_y_estira_sin_salirse_del_cuadro() {
        assert_eq!(drag_zone(Grip::New, (0.5, 0.5), (0.2, 0.25), None), [0.2, 0.25, 0.3, 0.25]);
        let old = Some([0.5, 0.5, 0.4, 0.4]);
        let moved = drag_zone(Grip::Move, (0.6, 0.6), (0.95, 0.95), old);
        assert!((moved[0] - 0.6).abs() < 1e-9 && (moved[1] - 0.6).abs() < 1e-9);
        let grown = drag_zone(Grip::Edges { left: false, right: true, top: false, bottom: false }, (0.9, 0.7), (0.2, 0.7), old);
        assert!((grown[2] - MIN_ZONE).abs() < 1e-9);
    }

    #[test]
    fn un_clic_suelto_no_borra_la_zona() {
        assert!(!zone_is_valid(drag_zone(Grip::New, (0.5, 0.5), (0.5, 0.5), None)));
        assert!(zone_is_valid([0.1, 0.1, 0.2, 0.2]));
    }

    #[test]
    fn cada_formato_usa_sus_zonas() {
        assert_eq!(zone_kinds("cam_top"), ["cam", "game"]);
        assert_eq!(zone_kinds("crop"), ["crop"]);
        assert!(zone_kinds("blur").is_empty() && zone_kinds("original").is_empty());
    }

    #[test]
    fn la_camara_arriba_llena_todo_el_vertical() {
        let parts = layout_parts("cam_top", 1920, 1080, Some([0.0, 0.0, 0.25, 0.25]), None, None);
        assert_eq!((parts.width, parts.height, parts.parts.len(), parts.blur), (1080.0, 1920.0, 2, false));
        let (top, bottom) = (parts.parts[0].1, parts.parts[1].1);
        assert_eq!(top.3 + bottom.3, 1920.0);
        assert_eq!(bottom.1, top.3);
    }

    #[test]
    fn el_desenfocado_centra_el_video_entero() {
        let parts = layout_parts("blur", 1920, 1080, None, None, None);
        assert!(parts.blur);
        let dest = parts.parts[0].1;
        assert!((dest.3 - 607.5).abs() < 0.01 && (dest.1 - 656.25).abs() < 0.01);
    }

    #[test]
    fn el_original_queda_como_se_grabo() {
        let parts = layout_parts("original", 1280, 720, None, None, None);
        assert_eq!((parts.width, parts.height), (1280.0, 720.0));
        assert_eq!(parts.parts[0].0, parts.parts[0].1);
        assert_eq!(main_crop("original", 1280, 720, None, None, None), None);
    }

    #[test]
    fn el_cuadro_chico_del_fondo_tiene_su_tamano() {
        let (w, h, pixels) = blur_frame(&vec![200; 640 * 360 * 4], 640, 360);
        assert_eq!(pixels.len(), (w * h * 4) as usize);
        assert!(pixels.iter().all(|p| *p == 200));
    }

    #[test]
    fn el_grafico_no_pierde_picos_cortos() {
        let mut values = vec![Some(1.0); 100];
        values[57] = Some(40.0);
        values[3] = None;
        let columns = graph_columns(&values, 10);
        assert_eq!(columns.len(), 10);
        assert_eq!(columns[5], Some(40.0));
        assert_eq!(columns[0], Some(1.0));
        assert_eq!(graph_columns(&[None, None], 2), vec![None, None]);
        assert!(graph_columns(&[], 5).is_empty());
    }

    #[test]
    fn el_tope_del_grafico_ignora_el_pico_mas_alto() {
        let mut columns = vec![Some(2.0); 99];
        columns.push(Some(100.0));
        assert!((graph_top(&columns) - 2.3).abs() < 1e-9);
        assert_eq!(graph_top(&[None]), 1.0);
    }
}

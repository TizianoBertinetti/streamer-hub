//! La barra para recortar arrastrando.

use super::*;

pub(super) fn track_x(t: f64, duration: f64, width: f32) -> f32 {
    HANDLE + (t / duration.max(0.01)) as f32 * (width - 2.0 * HANDLE - 1.0)
}

pub(super) fn track_t(x: f32, duration: f64, width: f32) -> f64 {
    (f64::from((x - HANDLE) / (width - 2.0 * HANDLE - 1.0).max(1.0)) * duration).clamp(0.0, duration)
}

pub(super) fn trim_bar(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let (duration, start, end) = range(page, clip);
    let cuts = cuts_of(clip);
    let marks: Vec<f64> = clip["chat"].as_array().into_iter().flatten().filter_map(|c| c["t"].as_f64()).collect();
    let (head, marking) = (editor.position.get(), editor.cut_from.get());
    let (zooms, speeds, effect_from, wave) = (ranges_of(clip, "zooms"), ranges_of(clip, "speeds"), editor.effect_from.get(), editor.wave.get());
    let length = total(&segments(start, end, &clean_cuts(&clip["edit"]["cuts"].as_array().cloned().unwrap_or_default(), start, end), &speeds));
    let draw = move |c: &mut CanvasPaint<'_>| {
        let width = c.width;
        let x = |t: f64| track_x(t, duration, width);
        let track = rect(HANDLE, 16.0, width - 2.0 * HANDLE - 1.0, TRIM_HEIGHT - 34.0);
        let bottom = track.y + track.height;
        c.fill_rect(track, pal().field, 0.0);
        c.fill_rect(rect(x(start), track.y, x(end) - x(start), track.height), pal().select_bg, 0.0);
        // La onda del audio: más alta, más fuerte (de −50 a −5 dB)
        for (t, db) in &wave {
            let share = ((db + 50.0) / 45.0).clamp(0.0, 1.0) as f32;
            // En píxeles enteros: tiny-skia falla con rectángulos de menos de un píxel
            let height = (share * (track.height - 2.0)).round();
            if height >= 1.0 {
                c.fill_rect(rect(x(*t).round(), bottom - 1.0 - height, 1.0, height), pal().ruled, 0.0);
            }
        }
        for (s, e, _) in &zooms {
            c.fill_rect(rect(x(*s), track.y, x(*e) - x(*s), 3.0), pal().shu, 0.0);
        }
        for (s, e, _) in &speeds {
            c.fill_rect(rect(x(*s), bottom - 3.0, x(*e) - x(*s), 3.0), pal().ai, 0.0);
        }
        if let Some(from) = effect_from {
            c.stroke_line(point(x(from), track.y), point(x(from), bottom), pal().shu, 1.0);
        }
        for (a, b) in &cuts {
            let (left, right) = (x(*a), x(*b));
            c.fill_rect(rect(left, track.y, right - left, track.height), pal().field, 0.0);
            let mut stripe = left;
            while stripe < right {
                c.stroke_line(point(stripe.min(right), bottom), point((stripe + track.height).min(right), track.y), pal().ink_3, 1.0);
                stripe += 6.0;
            }
        }
        if let Some(from) = marking {
            c.stroke_line(point(x(from), track.y), point(x(from), bottom), pal().ink_2, 1.0);
        }
        let every = if duration <= 90.0 { 5.0 } else { 10.0 };
        let mut tick = every;
        while tick < duration {
            c.stroke_line(point(x(tick), bottom - 5.0), point(x(tick), bottom), pal().ruled, 1.0);
            tick += every;
        }
        for mark in &marks {
            c.stroke_line(point(x(*mark), track.y + 3.0), point(x(*mark), track.y + 9.0), pal().ai, 1.0);
        }
        for t in [start, end] {
            c.fill_rect(rect(x(t) - HANDLE / 2.0, track.y - 4.0, HANDLE, track.height + 8.0), pal().shu, 0.0);
        }
        let at = x(head);
        c.stroke_line(point(at, track.y - 8.0), point(at, bottom + 2.0), pal().ink, 2.0);
        c.fill_rect(rect(at - 4.0, 2.0, 8.0, 6.0), pal().ink, 0.0);
        let texts = rect(0.0, bottom + 4.0, width, 14.0);
        c.fill_text(texts, &format!("Entrada {}", clock(start)), pal().ink_2, 11.0, TextAlign::Start);
        c.fill_text(texts, &format!("Dura {}", clock(length)), pal().ink_2, 11.0, TextAlign::Center);
        c.fill_text(texts, &format!("Salida {}", clock(end)), pal().ink_2, 11.0, TextAlign::End);
    };
    let press = page.clone();
    let hold = page.clone();
    let release = page.clone();
    let canvas = RawCanvas::new(full_width(TRIM_HEIGHT), draw)
        .on_drag_start(move |p, r| {
            let Some(clip) = current(&press) else { return };
            let (duration, start, end) = span(&clip);
            let grab = trim_grab(f64::from(p.x), f64::from(track_x(start, duration, r.width)), f64::from(track_x(end, duration, r.width)));
            press.editor.grab.set(Some(grab));
            if grab == TrimGrab::Head {
                seek_to(&press, track_t(p.x, duration, r.width));
            }
        })
        .on_drag(move |p, r| {
            let Some(clip) = current(&hold) else { return };
            let Some(grab) = hold.editor.grab.get() else { return };
            let (duration, start, end) = span(&clip);
            let (start, end) = hold.editor.trim.peek().unwrap_or((start, end));
            let t = track_t(p.x, duration, r.width);
            match grab {
                TrimGrab::Head => seek_to(&hold, t),
                TrimGrab::In | TrimGrab::Out => {
                    let (start, end) = trim_drag(grab, t, start, end);
                    hold.editor.trim.set(Some((start, end)));
                    seek_to(&hold, if grab == TrimGrab::In { start } else { end });
                }
            }
        })
        .on_drag_end(move || {
            release.editor.grab.set(None);
            if let Some((start, end)) = release.editor.trim.peek() {
                save_range(&release, start, end);
                release.editor.trim.set(None);
            }
        });
    Box::new(canvas)
}

pub(super) fn seek_to(page: &ClipperPage, at: f64) {
    page.editor.position.set(at);
    page.editor.player.seek(at);
}

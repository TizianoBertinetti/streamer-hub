//! La barra para recortar arrastrando.

use super::*;

pub(super) fn track_x(t: f64, duration: f64, width: f32) -> f32 {
    HANDLE + (t / duration.max(0.01)) as f32 * (width - 2.0 * HANDLE - 1.0)
}

pub(super) fn track_t(x: f32, duration: f64, width: f32) -> f64 {
    (f64::from((x - HANDLE) / (width - 2.0 * HANDLE - 1.0).max(1.0)) * duration).clamp(0.0, duration)
}

/// Lo que muestra la barra en un momento dado.
struct TrimView {
    duration: f64,
    start: f64,
    end: f64,
    /// Lo que va a durar el clip ya cortado y con sus velocidades.
    length: f64,
    head: f64,
    cuts: Vec<(f64, f64)>,
    zooms: Vec<(f64, f64, f64)>,
    speeds: Vec<(f64, f64, f64)>,
    /// Momentos con mucho chat.
    marks: Vec<f64>,
    /// Volumen en decibeles a lo largo del clip.
    wave: Vec<(f64, f64)>,
    /// Desde dónde se está marcando un corte o un efecto, si se empezó uno.
    cut_from: Option<f64>,
    effect_from: Option<f64>,
}

impl TrimView {
    fn of(page: &ClipperPage, clip: &Value) -> Self {
        let editor = &page.editor;
        let (duration, start, end) = range(page, clip);
        let speeds = ranges_of(clip, "speeds");
        let cuts = clean_cuts(&clip["edit"]["cuts"].as_array().cloned().unwrap_or_default(), start, end);
        Self {
            duration,
            start,
            end,
            length: total(&segments(start, end, &cuts, &speeds)),
            head: editor.position.get(),
            cuts: cuts_of(clip),
            zooms: ranges_of(clip, "zooms"),
            speeds,
            marks: clip["chat"].as_array().into_iter().flatten().filter_map(|c| c["t"].as_f64()).collect(),
            wave: editor.wave.get(),
            cut_from: editor.cut_from.get(),
            effect_from: editor.effect_from.get(),
        }
    }

    fn draw(&self, c: &mut CanvasPaint<'_>) {
        let track = rect(HANDLE, 16.0, c.width - 2.0 * HANDLE - 1.0, TRIM_HEIGHT - 34.0);
        let bottom = track.y + track.height;
        let (duration, width) = (self.duration, c.width);
        let x = |t: f64| track_x(t, duration, width);
        c.fill_rect(track, pal().field, 0.0);
        c.fill_rect(rect(x(self.start), track.y, x(self.end) - x(self.start), track.height), pal().select_bg, 0.0);
        self.draw_wave(c, track, &x);
        for (s, e, _) in &self.zooms {
            c.fill_rect(rect(x(*s), track.y, x(*e) - x(*s), 3.0), pal().shu, 0.0);
        }
        for (s, e, _) in &self.speeds {
            c.fill_rect(rect(x(*s), bottom - 3.0, x(*e) - x(*s), 3.0), pal().ai, 0.0);
        }
        if let Some(from) = self.effect_from {
            c.stroke_line(point(x(from), track.y), point(x(from), bottom), pal().shu, 1.0);
        }
        self.draw_cuts(c, track, &x);
        self.draw_ticks(c, track, &x);
        for t in [self.start, self.end] {
            c.fill_rect(rect(x(t) - HANDLE / 2.0, track.y - 4.0, HANDLE, track.height + 8.0), pal().shu, 0.0);
        }
        let at = x(self.head);
        c.stroke_line(point(at, track.y - 8.0), point(at, bottom + 2.0), pal().ink, 2.0);
        c.fill_rect(rect(at - 4.0, 2.0, 8.0, 6.0), pal().ink, 0.0);
        let texts = rect(0.0, bottom + 4.0, width, 14.0);
        c.fill_text(texts, &format!("Entrada {}", clock(self.start)), pal().ink_2, 11.0, TextAlign::Start);
        c.fill_text(texts, &format!("Dura {}", clock(self.length)), pal().ink_2, 11.0, TextAlign::Center);
        c.fill_text(texts, &format!("Salida {}", clock(self.end)), pal().ink_2, 11.0, TextAlign::End);
    }

    /// La onda del audio: más alta, más fuerte (de −50 a −5 dB).
    fn draw_wave(&self, c: &mut CanvasPaint<'_>, track: Rect, x: &impl Fn(f64) -> f32) {
        for (t, db) in &self.wave {
            let share = ((db + 50.0) / 45.0).clamp(0.0, 1.0) as f32;
            // En píxeles enteros: tiny-skia falla con rectángulos de menos de un píxel
            let height = (share * (track.height - 2.0)).round();
            if height >= 1.0 {
                c.fill_rect(rect(x(*t).round(), track.y + track.height - 1.0 - height, 1.0, height), pal().ruled, 0.0);
            }
        }
    }

    fn draw_cuts(&self, c: &mut CanvasPaint<'_>, track: Rect, x: &impl Fn(f64) -> f32) {
        let bottom = track.y + track.height;
        for (a, b) in &self.cuts {
            let (left, right) = (x(*a), x(*b));
            c.fill_rect(rect(left, track.y, right - left, track.height), pal().field, 0.0);
            let mut stripe = left;
            while stripe < right {
                c.stroke_line(point(stripe.min(right), bottom), point((stripe + track.height).min(right), track.y), pal().ink_3, 1.0);
                stripe += 6.0;
            }
        }
        if let Some(from) = self.cut_from {
            c.stroke_line(point(x(from), track.y), point(x(from), bottom), pal().ink_2, 1.0);
        }
    }

    /// Las marcas de tiempo, abajo, y las del chat, arriba.
    fn draw_ticks(&self, c: &mut CanvasPaint<'_>, track: Rect, x: &impl Fn(f64) -> f32) {
        let bottom = track.y + track.height;
        let every = if self.duration <= 90.0 { 5.0 } else { 10.0 };
        let mut tick = every;
        while tick < self.duration {
            c.stroke_line(point(x(tick), bottom - 5.0), point(x(tick), bottom), pal().ruled, 1.0);
            tick += every;
        }
        for mark in &self.marks {
            c.stroke_line(point(x(*mark), track.y + 3.0), point(x(*mark), track.y + 9.0), pal().ai, 1.0);
        }
    }
}

pub(super) fn trim_bar(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let view = TrimView::of(page, clip);
    let (press, hold, release) = (page.clone(), page.clone(), page.clone());
    let canvas = RawCanvas::new(full_width(TRIM_HEIGHT), move |c: &mut CanvasPaint<'_>| view.draw(c))
        .on_drag_start(move |p, r| grab_at(&press, p.x, r.width))
        .on_drag(move |p, r| drag_to(&hold, p.x, r.width))
        .on_drag_end(move || {
            release.editor.grab.set(None);
            if let Some((start, end)) = release.editor.trim.peek() {
                save_range(&release, start, end);
                release.editor.trim.set(None);
            }
        });
    Box::new(canvas)
}

fn grab_at(page: &ClipperPage, x: f32, width: f32) {
    let Some(clip) = current(page) else { return };
    let (duration, start, end) = span(&clip);
    let grab = trim_grab(f64::from(x), f64::from(track_x(start, duration, width)), f64::from(track_x(end, duration, width)));
    page.editor.grab.set(Some(grab));
    if grab == TrimGrab::Head {
        seek_to(page, track_t(x, duration, width));
    }
}

fn drag_to(page: &ClipperPage, x: f32, width: f32) {
    let Some(clip) = current(page) else { return };
    let Some(grab) = page.editor.grab.get() else { return };
    let (duration, start, end) = span(&clip);
    let (start, end) = page.editor.trim.peek().unwrap_or((start, end));
    let t = track_t(x, duration, width);
    match grab {
        TrimGrab::Head => seek_to(page, t),
        TrimGrab::In | TrimGrab::Out => {
            let (start, end) = trim_drag(grab, t, start, end);
            page.editor.trim.set(Some((start, end)));
            seek_to(page, if grab == TrimGrab::In { start } else { end });
        }
    }
}

pub(super) fn seek_to(page: &ClipperPage, at: f64) {
    page.editor.position.set(at);
    page.editor.player.seek(at);
}

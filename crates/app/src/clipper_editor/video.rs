//! El cuadro del video con los textos dibujados encima.

use super::*;

pub(super) fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect { x, y, width, height }
}

pub(super) fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

pub(super) fn full_width(height: f32) -> Style {
    Style { size: LayoutSize { width: Dim::Percent(1.0), height: Dim::Length(height) }, flex_shrink: 0.0, ..Default::default() }
}

/// Lo más grande que entra con esa forma, centrado.
pub(super) fn fit(width: f32, height: f32, content_w: f32, content_h: f32) -> Rect {
    let scale = (width / content_w.max(1.0)).min(height / content_h.max(1.0));
    let (w, h) = (content_w * scale, content_h * scale);
    rect((width - w) / 2.0, (height - h) / 2.0, w, h)
}

/// Los subtítulos y el título, para dibujarlos sobre el video.
pub(super) struct Overlay {
    title: String,
    groups: Vec<Group>,
    style: String,
    upper: bool,
    opts: Value,
    hot: Color,
    notes: Vec<Note>,
    chat: Vec<clip_subs::ChatLine>,
    chat_top: bool,
}

pub(super) fn overlay_of(page: &ClipperPage, clip: &Value) -> Overlay {
    let editor = &page.editor;
    let form = page.form.peek();
    let wanted = clip["edit"]["subs"].as_bool().or(form["editor"]["subs"].as_bool()).unwrap_or(true);
    let words = words_of(&clip["edit"]);
    let mut groups = if wanted { clip_subs::group_words_max(&words, clip_subs::words_per_line(&form["editor"])) } else { Vec::new() };
    let typed = editor.subs.value();
    if !groups.is_empty() && !typed.trim().is_empty() {
        groups = clip_subs::apply_text(&groups, &typed);
    }
    let color = clip_subs::highlight(&form["editor"]);
    Overlay {
        title: editor.title.value().trim().to_string(),
        groups,
        style: form["editor"]["style"].as_str().unwrap_or("karaoke").to_string(),
        upper: form["editor"]["upper"].as_bool().unwrap_or(false),
        opts: editor.texts.get(),
        hot: Color::rgb(color.3, color.4, color.5),
        notes: notes_of(clip),
        chat: if clip["edit"]["chat_overlay"] == true { clip_subs::chat_of(&json!({ "chat": clip["chat"] })) } else { Vec::new() },
        chat_top: form["editor"]["chat_place"] == "top",
    }
}

/// Líneas centradas de palabras: con borde negro o sobre una caja. Es una aproximación a lo que
/// después quema ffmpeg (la vista previa de Exportar es la exacta).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_block(canvas: &mut CanvasPaint<'_>, area: Rect, words: &[(String, bool)], px: f32, edge: f32, boxed: bool, top: Option<f32>, bottom: f32, hot_color: Color) {
    let size = (px * 0.71).max(5.0);
    let (char_width, space, line_height) = (size * 0.62, size * 0.32, size * 1.3);
    let width_of = |text: &str| text.chars().count() as f32 * char_width;
    let limit = area.width * 0.9;
    let mut lines: Vec<(Vec<&(String, bool)>, f32)> = Vec::new();
    for word in words {
        let extra = width_of(&word.0);
        match lines.last_mut() {
            Some((line, used)) if *used + space + extra <= limit => {
                line.push(word);
                *used += space + extra;
            }
            _ => lines.push((vec![word], extra)),
        }
    }
    let mut y = top.unwrap_or(bottom - line_height * lines.len() as f32);
    let edge = edge.clamp(1.0, 4.0);
    for (line, width) in lines {
        let mut x = area.x + (area.width - width) / 2.0;
        if boxed {
            canvas.fill_rect(rect(x - edge * 2.0, y, width + edge * 4.0, line_height), VIDEO_EDGE, 0.0);
        }
        for (text, hot) in line.iter().map(|w| (&w.0, w.1)) {
            let box_at = |dx: f32, dy: f32| rect(x + dx, y + dy, width_of(text) + size, line_height);
            if !boxed {
                for (dx, dy) in [(-edge, 0.0), (edge, 0.0), (0.0, -edge), (0.0, edge), (-edge, -edge), (edge, -edge), (-edge, edge), (edge, edge)] {
                    canvas.fill_text(box_at(dx, dy), text, VIDEO_EDGE, size, TextAlign::Start);
                }
            }
            canvas.fill_text(box_at(0.0, 0.0), text, if hot { hot_color } else { VIDEO_TEXT }, size, TextAlign::Start);
            x += width_of(text) + space;
        }
        y += line_height;
    }
}

pub(super) fn draw_texts(canvas: &mut CanvasPaint<'_>, area: Rect, output: (f64, f64), overlay: &Overlay, t: f64) {
    let group = overlay.groups.iter().find(|g| g.s <= t && t < g.e);
    let notes: Vec<&Note> = overlay.notes.iter().filter(|n| n.s <= t && t < n.e).collect();
    let timed: Vec<(f64, &clip_subs::ChatLine)> = overlay.chat.iter().map(|c| (c.t, c)).collect();
    let chat = clip_subs::chat_visible(&timed, t);
    if overlay.title.is_empty() && group.is_none() && notes.is_empty() && chat.is_empty() {
        return;
    }
    let metrics = clip_subs::text_layout(output.0 as i64, output.1 as i64, &overlay.opts, &overlay.style);
    let scale = area.height / output.1 as f32;
    if !chat.is_empty() {
        let px = (clip_subs::chat_size(&metrics) as f32 * scale).max(6.0);
        let row = px * 1.45;
        let first = if overlay.chat_top {
            area.y + (metrics.title_margin + if overlay.title.is_empty() { 0 } else { metrics.title_size * 2 }) as f32 * scale
        } else {
            area.y + area.height - (metrics.margin_v + metrics.size * 2) as f32 * scale - row * chat.len() as f32
        };
        let back = Color::rgba(0, 0, 0, 140);
        for (index, &i) in chat.iter().enumerate() {
            let line = timed[i].1;
            let y = first + row * index as f32;
            let name = if line.user.is_empty() { String::new() } else { format!("{}: ", line.user) };
            let width = (name.chars().count() + line.text.chars().count()) as f32 * px * 0.56 + px;
            let x = area.x + 40.0 * scale;
            canvas.fill_rect(rect(x, y, width.min(area.width - 80.0 * scale), row - 1.0), back, 0.0);
            let name_width = name.chars().count() as f32 * px * 0.56;
            canvas.fill_text(rect(x + px * 0.5, y, name_width + px, row), &name, ass_color(clip_subs::name_color(&line.user)), px, TextAlign::Start);
            canvas.fill_text(rect(x + px * 0.5 + name_width, y, area.width, row), &line.text, VIDEO_WHITE, px, TextAlign::Start);
        }
    }
    if !overlay.title.is_empty() {
        let words: Vec<(String, bool)> = overlay.title.split_whitespace().map(|w| (w.to_string(), false)).collect();
        draw_block(canvas, area, &words, metrics.title_size as f32 * scale, metrics.title_outline as f32 * scale, true, Some(area.y + metrics.title_margin as f32 * scale), 0.0, VIDEO_HOT);
    }
    for note in notes {
        let text = if overlay.upper { note.text.to_uppercase() } else { note.text.clone() };
        let words: Vec<(String, bool)> = text.split_whitespace().map(|w| (w.to_string(), false)).collect();
        let px = metrics.title_size as f32 * scale;
        let top = match note.place.as_str() {
            "middle" => area.y + area.height / 2.0 - px * 0.6,
            "bottom" => area.y + area.height - (metrics.margin_v + metrics.size * 3) as f32 * scale,
            _ => area.y + (metrics.title_margin + if overlay.title.is_empty() { 0 } else { metrics.title_size * 2 }) as f32 * scale,
        };
        draw_block(canvas, area, &words, px, metrics.title_outline as f32 * scale, true, Some(top), 0.0, VIDEO_HOT);
    }
    if let Some(group) = group {
        let hot = if overlay.style == "karaoke" { group.words.iter().enumerate().rfind(|(i, w)| *i == 0 || w.s <= t).map(|(i, _)| i) } else { None };
        let words: Vec<(String, bool)> = group.words.iter().enumerate().map(|(i, w)| (if overlay.upper { w.w.to_uppercase() } else { w.w.clone() }, Some(i) == hot)).collect();
        draw_block(canvas, area, &words, metrics.size as f32 * scale, metrics.outline as f32 * scale, overlay.style == "box", None, area.y + area.height - metrics.margin_v as f32 * scale, overlay.hot);
    }
}

/// Un color de ASS (`&H00BBGGRR&`) para dibujarlo igual en la vista previa.
pub(super) fn ass_color(code: &str) -> Color {
    let hex = code.trim_matches(|c| c == '&' || c == 'H');
    let value = u32::from_str_radix(hex, 16).unwrap_or(0x00FF_FFFF);
    Color::rgb((value & 0xFF) as u8, (value >> 8 & 0xFF) as u8, (value >> 16 & 0xFF) as u8)
}

/// Dibuja un pedazo del cuadro estirado sobre su lugar en la salida.
pub(super) fn draw_part(canvas: &mut CanvasPaint<'_>, image: &ImageData, source: (f64, f64, f64, f64), place: Rect) {
    let (scale_x, scale_y) = (place.width / source.2.max(1.0) as f32, place.height / source.3.max(1.0) as f32);
    let whole = rect(place.x - source.0 as f32 * scale_x, place.y - source.1 as f32 * scale_y, image.width() as f32 * scale_x, image.height() as f32 * scale_y);
    canvas.clipped(place, |c| c.draw_image(whole, image.image()));
}

pub(super) fn video_view(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let _ = editor.pictures.get();
    let as_result = editor.as_result.get();
    let (layout, cam, game, crop) = layout_args(page, clip);
    let tall = as_result && layout != "original";
    let shown = editor.shown.clone();
    let overlay = overlay_of(page, clip);
    let t = editor.position.get();
    let zoom = if as_result { zoom_at(&ranges_of(clip, "zooms"), t) as f32 } else { 1.0 };
    let face = hub::clip_track::track_at(&follow_of(page, clip), t);
    let draw = move |c: &mut CanvasPaint<'_>| {
        c.fill_rect(rect(0.0, 0.0, c.width, c.height), pal().preview_bg, 0.0);
        let shown = shown.borrow();
        let Some(shown) = shown.as_ref() else {
            c.fill_text(rect(0.0, c.height / 2.0 - 10.0, c.width, 20.0), "Cargando el video…", pal().console_ink, 13.0, TextAlign::Center);
            return;
        };
        let (w, h) = (i64::from(shown.image.width()), i64::from(shown.image.height()));
        // Siguiendo la cara: todo el alto, centrado donde está la cara en este momento
        let crop = match face {
            Some(x) => {
                let width = (h as f64 * 9.0 / 16.0 / w.max(1) as f64).min(1.0);
                Some([(x - width / 2.0).clamp(0.0, 1.0 - width), 0.0, width, 1.0])
            }
            None => crop,
        };
        let parts = if as_result { layout_parts(&layout, w, h, cam, game, crop) } else { Parts { width: w as f64, height: h as f64, parts: vec![((0.0, 0.0, w as f64, h as f64), (0.0, 0.0, w as f64, h as f64))], blur: false } };
        let area = fit(c.width, c.height, parts.width as f32, parts.height as f32);
        // Con zoom, todo el cuadro se agranda desde el centro (los textos no)
        let zoomed = rect(area.x - area.width * (zoom - 1.0) / 2.0, area.y - area.height * (zoom - 1.0) / 2.0, area.width * zoom, area.height * zoom);
        let scale = zoomed.width / parts.width as f32;
        c.clipped(area, |c| {
            if let Some(blur) = shown.blur.as_ref().filter(|_| parts.blur) {
                c.draw_image(zoomed, blur.image());
            }
            for (source, dest) in &parts.parts {
                let place = rect(zoomed.x + dest.0 as f32 * scale, zoomed.y + dest.1 as f32 * scale, dest.2 as f32 * scale, dest.3 as f32 * scale);
                draw_part(c, &shown.image, *source, place);
            }
            if as_result {
                draw_texts(c, area, (parts.width, parts.height), &overlay, t);
            }
        });
    };
    Box::new(RawCanvas::new(full_width(if tall { 340.0 } else { 240.0 }), draw))
}

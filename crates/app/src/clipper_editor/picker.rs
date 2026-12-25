//! Marcar sobre el cuadro las zonas de cámara, juego y recorte.

use super::*;

/// Las zonas que usa este formato, con su número.
pub(super) fn active_kinds(layout: &str) -> Vec<usize> {
    zone_kinds(layout).iter().filter_map(|key| ZONES.iter().position(|(k, _)| k == key)).collect()
}

pub(super) fn picker(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let _ = editor.pictures.get();
    let layout = layout_of(page, clip);
    let kinds = active_kinds(&layout);
    let active = editor.zone_kind.get();
    let active = if kinds.contains(&active) { active } else { kinds.first().copied().unwrap_or(0) };
    let zones: Vec<(usize, Zone)> = kinds.iter().filter_map(|k| zone_at(page, clip, *k).map(|z| (*k, z))).collect();
    let (shown_layout, cam, game, crop) = layout_args(page, clip);
    let size = editor.frame_size();
    let outline = main_crop(&shown_layout, size.0, size.1, cam, game, crop).filter(|_| !kinds.is_empty() && editor.zone_live.get().is_none());
    let still = editor.still.clone();
    let (draw_zones, draw_kinds) = (zones.clone(), kinds.clone());
    let draw = move |c: &mut CanvasPaint<'_>| {
        c.fill_rect(rect(0.0, 0.0, c.width, c.height), pal().preview_bg, 0.0);
        let still = still.borrow();
        let Some(image) = still.as_ref() else {
            c.fill_text(rect(0.0, c.height / 2.0 - 10.0, c.width, 20.0), "Cargando el cuadro…", pal().console_ink, 13.0, TextAlign::Center);
            return;
        };
        let frame = fit(c.width, c.height, image.width() as f32, image.height() as f32);
        c.draw_image(frame, image.image());
        let place = |z: Zone| rect(frame.x + z[0] as f32 * frame.width, frame.y + z[1] as f32 * frame.height, z[2] as f32 * frame.width, z[3] as f32 * frame.height);
        if let Some((x, y, w, h)) = outline {
            let (fw, fh) = (size.0 as f64, size.1 as f64);
            let out = place([x as f64 / fw, y as f64 / fh, w as f64 / fw, h as f64 / fh]);
            let shade = Color::rgba(pal().preview_bg.r, pal().preview_bg.g, pal().preview_bg.b, 150);
            for part in [rect(frame.x, frame.y, frame.width, out.y - frame.y), rect(frame.x, out.y + out.height, frame.width, frame.y + frame.height - out.y - out.height), rect(frame.x, out.y, out.x - frame.x, out.height), rect(out.x + out.width, out.y, frame.x + frame.width - out.x - out.width, out.height)] {
                if part.width > 0.0 && part.height > 0.0 {
                    c.fill_rect(part, shade, 0.0);
                }
            }
            // La cámara también entra en el video: sin oscurecer
            if let Some(zone) = draw_zones.iter().find(|(k, _)| *k == 0 && draw_kinds.contains(&0)).map(|(_, z)| *z) {
                c.clipped(place(zone), |c| c.draw_image(frame, image.image()));
            }
        }
        let mut ordered = draw_zones.clone();
        ordered.sort_by_key(|(kind, _)| *kind == active);
        for (kind, zone) in ordered {
            let area = place(zone);
            let color = if kind == 1 { pal().ai } else { pal().shu };
            let thick = if kind == active { 3.0 } else { 2.0 };
            for (a, b) in [(point(area.x, area.y), point(area.x + area.width, area.y)), (point(area.x + area.width, area.y), point(area.x + area.width, area.y + area.height)), (point(area.x + area.width, area.y + area.height), point(area.x, area.y + area.height)), (point(area.x, area.y + area.height), point(area.x, area.y))] {
                c.stroke_line(a, b, color, thick);
            }
            let tag = rect(area.x, area.y, 66.0, 17.0);
            c.fill_rect(tag, color, 0.0);
            c.fill_text(tag, TAGS[kind], pal().on_shu, 10.0, TextAlign::Center);
            if kind == active {
                for (x, y) in [(area.x, area.y), (area.x + area.width, area.y), (area.x, area.y + area.height), (area.x + area.width, area.y + area.height)] {
                    c.fill_rect(rect(x - 4.0, y - 4.0, 8.0, 8.0), color, 0.0);
                }
            }
        }
    };
    let to_share = move |p: Point, r: Rect, ratio: f32| {
        let frame = fit(r.width, r.height, ratio, 1.0);
        ((f64::from((p.x - frame.x) / frame.width.max(1.0))).clamp(0.0, 1.0), (f64::from((p.y - frame.y) / frame.height.max(1.0))).clamp(0.0, 1.0), frame)
    };
    let ratio = size.0 as f32 / size.1.max(1) as f32;
    let (press, hold, release) = (page.clone(), page.clone(), page.clone());
    let (grabbed_zones, grabbed_kinds) = (zones, kinds);
    let canvas = RawCanvas::new(full_width(PICKER_HEIGHT), draw)
        .on_drag_start(move |p, r| {
            if grabbed_kinds.is_empty() || press.editor.still.borrow().is_none() {
                return;
            }
            let (x, y, frame) = to_share(p, r, ratio);
            let hit = hit_zone(&grabbed_zones, active, (x, y), (f64::from(frame.width), f64::from(frame.height)));
            let kind = hit.map_or(active, |h| h.0);
            press.editor.zone_kind.set(kind);
            let old = grabbed_zones.iter().find(|(k, _)| *k == kind).map(|(_, z)| *z);
            press.editor.zone_drag.set(Some(ZoneDrag { kind, grip: hit.map_or(Grip::New, |h| h.1), from: (x, y), old }));
        })
        .on_drag(move |p, r| {
            let Some(drag) = hold.editor.zone_drag.get() else { return };
            let (x, y, _) = to_share(p, r, ratio);
            hold.editor.zone_live.set(Some((drag.kind, drag_zone(drag.grip, drag.from, (x, y), drag.old))));
        })
        .on_drag_end(move || {
            let drag = release.editor.zone_drag.take();
            let live = release.editor.zone_live.peek();
            release.editor.zone_live.set(None);
            if let (Some(drag), Some((kind, zone))) = (drag, live) {
                if zone_is_valid(zone) && Some(zone) != drag.old {
                    save_zone(&release, kind, Some(zone.map(|v| (v * 10000.0).round() / 10000.0)));
                }
            }
        });
    Box::new(canvas)
}

/// Guarda la zona en el clip y para los próximos clips del mismo canal.
pub(super) fn save_zone(page: &ClipperPage, kind: usize, zone: Option<Zone>) {
    let Some(clip) = current(page) else { return };
    let key = ZONES[kind].0;
    let source = clip["source"].as_str().unwrap_or("").to_string();
    let mut regions = page.form.peek()["regions"].clone();
    if !regions.is_object() {
        regions = json!({});
    }
    if !regions[source.as_str()].is_object() {
        regions[source.as_str()] = json!({});
    }
    let before = regions[source.as_str()][key].clone();
    match zone {
        Some(zone) => regions[source.as_str()][key] = json!(zone),
        None => {
            if let Some(saved) = regions[source.as_str()].as_object_mut() {
                saved.remove(key);
            }
        }
    }
    page.form.set("regions", regions);
    if try_edit(page, |edit| edit[key] = zone.map_or(Value::Null, |z| json!(z))) {
        if let Some(step) = page.editor.history.borrow_mut().last_mut() {
            step.region = Some((source, key, before));
        }
    }
}

pub(super) fn zone_note(layout: &str) -> &'static str {
    match layout {
        "cam_top" => "Arrastrá sobre el cuadro para marcar la cámara (va arriba) y el juego (va abajo, acercado a lo que marques). Lo oscurecido queda afuera del video. Quedan guardadas para los próximos clips del mismo canal.",
        "crop" => "Arrastrá sobre el cuadro para marcar lo que querés que se vea: el video se acerca a esa zona. Sin zona, sale el centro. Lo oscurecido queda afuera del video. Queda guardada para los próximos clips del mismo canal.",
        _ => "Este formato muestra el video entero: no usa zonas.",
    }
}

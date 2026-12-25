//! Lo que se lee y se guarda del clip abierto.

use super::*;

pub(super) fn clock(t: f64) -> String {
    let t = t.max(0.0);
    format!("{}:{:04.1}", (t / 60.0) as i64, t % 60.0)
}

pub(super) fn current(page: &ClipperPage) -> Option<Value> {
    let id = page.current.peek()?;
    page.engine.borrow().library.get(&id).cloned()
}

pub(super) fn span(clip: &Value) -> (f64, f64, f64) {
    let duration = clip["duration"].as_f64().unwrap_or(0.0);
    let start = clip["edit"]["in"].as_f64().unwrap_or(0.0).clamp(0.0, duration);
    let end = clip["edit"]["out"].as_f64().filter(|o| *o > start).unwrap_or(duration).min(duration);
    (duration, start, end)
}

/// El recorte que se ve: el guardado o el que se está arrastrando.
pub(super) fn range(page: &ClipperPage, clip: &Value) -> (f64, f64, f64) {
    let (duration, start, end) = span(clip);
    let (start, end) = page.editor.trim.get().unwrap_or((start, end));
    (duration, start, end)
}

pub(super) fn cuts_of(clip: &Value) -> Vec<(f64, f64)> {
    clip["edit"]["cuts"].as_array().into_iter().flatten().filter_map(|c| Some((c[0].as_f64()?, c[1].as_f64()?))).collect()
}

pub(super) fn zone_of(value: &Value) -> Option<Zone> {
    let list = value.as_array().filter(|l| l.len() == 4)?;
    Some([list[0].as_f64()?, list[1].as_f64()?, list[2].as_f64()?, list[3].as_f64()?])
}

pub(super) fn words_of(edit: &Value) -> Vec<Word> {
    serde_json::from_value(edit["words"].clone()).unwrap_or_default()
}

/// Lo que va en el cuadro de subtítulos, con las palabras por línea elegidas ahora.
pub(super) fn subtitle_text(edit: &Value, per_line: usize) -> String {
    let typed = edit["subs_text"].as_str();
    match typed {
        Some(text) if clip_subs::typed_lines(edit) == per_line => text.to_string(),
        _ => clip_subs::groups_text(&clip_subs::lines_for(&words_of(edit), per_line, typed, clip_subs::typed_lines(edit))),
    }
}

pub(super) fn per_line(page: &ClipperPage) -> usize {
    clip_subs::words_per_line(&page.form.peek()["editor"])
}

/// Lo que se cambia de a muchos toques: si son seguidos, Ctrl+Z los deshace juntos.
const RUNS: [&str; 7] = ["music", "title", "subs_text", "sub_size", "sub_pos", "title_size", "title_pos"];
const RUN_GAP: Duration = Duration::from_millis(1500);

/// La única clave que cambió entre dos ediciones, si es de las de `RUNS`.
fn run_key(before: &Value, after: &Value) -> Option<String> {
    let (before_map, after_map) = (before.as_object()?, after.as_object()?);
    let mut changed: Vec<&String> = before_map.keys().chain(after_map.keys()).filter(|k| *k != "subs_lines" && before[k.as_str()] != after[k.as_str()]).collect();
    changed.dedup();
    let first = changed.first().copied()?;
    (RUNS.contains(&first.as_str()) && changed.iter().all(|k| *k == first)).then(|| first.clone())
}

/// Cambia lo editado del clip abierto y lo guarda.
pub(super) fn change_edit(page: &ClipperPage, action: impl FnOnce(&mut Value)) {
    try_edit(page, action);
}

/// Igual, y devuelve si cambió algo.
pub(super) fn try_edit(page: &ClipperPage, action: impl FnOnce(&mut Value)) -> bool {
    let Some(id) = page.current.peek() else { return false };
    let mut engine = page.engine.borrow_mut();
    let Some(clip) = engine.library.get(&id) else { return false };
    let mut edit = clip["edit"].clone();
    if !edit.is_object() {
        edit = json!({});
    }
    let before = edit.clone();
    action(&mut edit);
    if edit == before {
        return false;
    }
    let mut history = page.editor.history.borrow_mut();
    let (key, now) = (run_key(&before, &edit), Instant::now());
    match history.last_mut() {
        Some(last) if key.is_some() && last.clip == id && last.key == key && now - last.at < RUN_GAP => last.at = now,
        _ => history.push(Step { clip: id.clone(), edit: before, key, at: now, region: None }),
    }
    let extra = history.len().saturating_sub(MAX_HISTORY);
    history.drain(..extra);
    drop(history);
    engine.library.update_later(&id, "edit", edit);
    drop(engine);
    page.editor.save_due.set(Some(now + SAVE_DELAY));
    page.version.update(|v| *v += 1);
    schedule_preview(page);
    true
}

pub(super) fn schedule_preview(page: &ClipperPage) {
    page.editor.preview_due.set(Some(Instant::now() + PREVIEW_DELAY));
}

pub(super) fn layout_of(page: &ClipperPage, clip: &Value) -> String {
    clip["edit"]["layout"].as_str().map(str::to_string).or_else(|| page.form.peek()["editor"]["layout"].as_str().map(str::to_string)).unwrap_or_else(|| "cam_top".to_string())
}

/// La zona guardada en el clip o, si nunca se tocó, la del canal.
pub(super) fn saved_zone(page: &ClipperPage, clip: &Value, kind: usize) -> Option<Zone> {
    let key = ZONES[kind].0;
    if clip["edit"].get(key).is_some() {
        return zone_of(&clip["edit"][key]);
    }
    zone_of(&page.form.peek()["regions"][clip["source"].as_str().unwrap_or("")][key])
}

pub(super) fn zone_at(page: &ClipperPage, clip: &Value, kind: usize) -> Option<Zone> {
    match page.editor.zone_live.get() {
        Some((live, zone)) if live == kind => Some(zone),
        _ => saved_zone(page, clip, kind),
    }
}

/// Sin cámara marcada no hay qué poner arriba: se ve el juego.
pub(super) fn layout_args(page: &ClipperPage, clip: &Value) -> (String, Option<Zone>, Option<Zone>, Option<Zone>) {
    let layout = layout_of(page, clip);
    let (cam, game, crop) = (zone_at(page, clip, 0), zone_at(page, clip, 1), zone_at(page, clip, 2));
    if layout == "cam_top" && cam.is_none() {
        return ("crop".to_string(), None, game, None);
    }
    (layout, cam, game, crop)
}

/// Los textos que se escriben a mano, como están guardados en el clip.
pub(super) fn load_texts(page: &ClipperPage, clip: &Value) {
    let editor = &page.editor;
    let edit = &clip["edit"];
    editor.title.set_value(edit["title"].as_str().unwrap_or("").to_string());
    editor.subs.set_value(subtitle_text(edit, per_line(page)));
    editor.texts.set(json!({ "sub_size": edit["sub_size"], "sub_pos": edit["sub_pos"], "title_size": edit["title_size"], "title_pos": edit["title_pos"] }));
    editor.texts_dirty.set(false);
}

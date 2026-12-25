//! Reproducir, marcar, deshacer, plantillas y atajos.

use super::*;

/// Un atajo del Editor: tecla, modificadores y qué hace.
type Binding = (Key, Modifiers, fn(&ClipperPage));

pub(super) fn toggle_play(page: &ClipperPage) {
    let editor = &page.editor;
    if editor.player.playing() {
        editor.player.pause();
        return;
    }
    let Some(clip) = current(page) else { return };
    let (duration, start, _) = span(&clip);
    let at = editor.player.position();
    editor.player.play(if at >= duration - 0.1 { start } else { at }, None, cuts_of(&clip));
}

pub(super) fn play_range(page: &ClipperPage) {
    let Some(clip) = current(page) else { return };
    let (_, start, end) = span(&clip);
    page.editor.player.play(start, Some(end), cuts_of(&clip));
}

pub(super) fn nudge(page: &ClipperPage, seconds: f64) {
    let Some(clip) = current(page) else { return };
    let at = (page.editor.player.position() + seconds).clamp(0.0, clip["duration"].as_f64().unwrap_or(0.0));
    page.editor.position.set(at);
    page.editor.player.seek(at);
}

pub(super) fn step(page: &ClipperPage, frames: f64) {
    page.editor.player.pause();
    nudge(page, frames / 30.0);
}

pub(super) fn save_range(page: &ClipperPage, start: f64, end: f64) {
    let (start, end) = ((start * 100.0).round() / 100.0, (end * 100.0).round() / 100.0);
    change_edit(page, |edit| {
        edit["in"] = json!(start);
        edit["out"] = json!(end);
    });
    page.from.set_value(start.to_string());
    page.to.set_value(end.to_string());
}

pub(super) fn set_mark(page: &ClipperPage, is_in: bool) {
    let Some(clip) = current(page) else { return };
    let (_, start, end) = span(&clip);
    let at = page.editor.player.position();
    let (grab, t) = (if is_in { TrimGrab::In } else { TrimGrab::Out }, at);
    let (start, end) = trim_drag(grab, t, start, end);
    save_range(page, start, end);
}

/// Primer toque: dónde empieza el tramo a quitar. Segundo: dónde termina.
pub(super) fn mark_cut(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(clip) = current(page) else { return };
    let at = editor.player.position();
    let Some(from) = editor.cut_from.peek() else {
        editor.cut_from.set(Some(at));
        return;
    };
    editor.cut_from.set(None);
    let (a, b) = (from.min(at), from.max(at));
    let (_, start, end) = span(&clip);
    let mut list = clip["edit"]["cuts"].as_array().cloned().unwrap_or_default();
    list.push(json!([(a * 100.0).round() / 100.0, (b * 100.0).round() / 100.0]));
    let cuts = clean_cuts(&list, start, end);
    change_edit(page, |edit| edit["cuts"] = json!(cuts.iter().map(|(a, b)| [*a, *b]).collect::<Vec<_>>()));
}

/// Quita solos los silencios entre frases (cortes rápidos), sumados a los tramos que ya había.
pub(super) fn remove_silences(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(clip) = current(page) else { return };
    let wave = editor.wave.peek();
    if wave.is_empty() {
        editor.clip_note.set(Some((false, "△ Todavía se está midiendo el audio. Probá en un ratito.".to_string())));
        return;
    }
    let (_, start, end) = span(&clip);
    let found = hub::clip_track::silences(&wave, start, end, SILENCE_MIN, SILENCE_PAD);
    if found.is_empty() {
        editor.clip_note.set(Some((false, "△ No se encontraron silencios para quitar.".to_string())));
        return;
    }
    let seconds: f64 = found.iter().map(|(a, b)| b - a).sum();
    let mut list = clip["edit"]["cuts"].as_array().cloned().unwrap_or_default();
    list.extend(found.iter().map(|(a, b)| json!([a, b])));
    let cuts = clean_cuts(&list, start, end);
    change_edit(page, |edit| edit["cuts"] = json!(cuts.iter().map(|(a, b)| [*a, *b]).collect::<Vec<_>>()));
    editor.clip_note.set(Some((true, format!("○ Se quitaron {} silencios ({:.1} s). Ctrl+Z para volver.", found.len(), seconds))));
}

/// Busca la cara en todo el clip, aparte, para que el recorte la siga.
pub(super) fn find_face(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(clip) = current(page) else { return };
    if editor.tracking.peek().is_some() {
        return;
    }
    let (duration, _, _) = span(&clip);
    let path = page.engine.borrow().library.file(&clip);
    let (mail, id) = (editor.track_mail.clone(), clip["id"].as_str().unwrap_or("").to_string());
    editor.tracking.set(Some((id.clone(), 0.0)));
    editor.track_note.set(None);
    std::thread::spawn(move || {
        let progress = |share: f64| mail.locked().0 = Some(share);
        let result = hub::clip_track::face_track(&path, 0.0, duration, &progress);
        mail.locked().1 = Some((id, result));
    });
}

pub(super) fn toggle_follow(page: &ClipperPage, clip: &Value) {
    let on = clip["edit"]["follow"] == true;
    if !on && clip["edit"]["track"].as_array().is_none_or(Vec::is_empty) {
        find_face(page);
        return;
    }
    change_edit(page, |edit| edit["follow"] = json!(!on));
}

/// El camino de la cara del clip, si el recorte la sigue.
pub(super) fn follow_of(page: &ClipperPage, clip: &Value) -> Vec<(f64, f64)> {
    if layout_args(page, clip).0 != "crop" || clip["edit"]["follow"] != true {
        return Vec::new();
    }
    hub::clipper::track_of(&clip["edit"]["track"])
}

pub(super) fn clear_cuts(page: &ClipperPage) {
    page.editor.cut_from.set(None);
    change_edit(page, |edit| edit["cuts"] = json!([]));
}

/// Primer toque: dónde empieza el efecto elegido. Segundo: dónde termina. Pisa los del mismo tipo.
pub(super) fn mark_effect(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(clip) = current(page) else { return };
    let at = editor.player.position();
    let Some(from) = editor.effect_from.peek() else {
        editor.effect_from.set(Some(at));
        return;
    };
    editor.effect_from.set(None);
    let (s, e) = (from.min(at), from.max(at));
    if e - s < 0.2 {
        return;
    }
    let (list, value, _) = EFFECTS[editor.effect_pick.peek_selected().min(EFFECTS.len() - 1)];
    let (duration, _, _) = span(&clip);
    change_edit(page, |edit| {
        let mut ranges: Vec<Value> = edit[list].as_array().cloned().unwrap_or_default();
        ranges.retain(|r| r["e"].as_f64().unwrap_or(0.0) <= s || r["s"].as_f64().unwrap_or(0.0) >= e);
        ranges.push(json!({ "s": (s * 100.0).round() / 100.0, "e": (e * 100.0).round() / 100.0, "v": value }));
        let clean = clean_ranges(&json!(ranges), 0.0, duration, if list == "zooms" { 1.0 } else { 0.5 }, if list == "zooms" { 3.0 } else { 2.0 });
        edit[list] = json!(clean.iter().map(|(s, e, v)| json!({ "s": s, "e": e, "v": v })).collect::<Vec<_>>());
    });
}

pub(super) fn clear_effects(page: &ClipperPage) {
    page.editor.effect_from.set(None);
    change_edit(page, |edit| {
        edit["zooms"] = json!([]);
        edit["speeds"] = json!([]);
    });
}

pub(super) fn ranges_of(clip: &Value, list: &str) -> Vec<Segment> {
    let (duration, _, _) = span(clip);
    clean_ranges(&clip["edit"][list], 0.0, duration, if list == "zooms" { 1.0 } else { 0.5 }, if list == "zooms" { 3.0 } else { 2.0 })
}

pub(super) fn notes_of(clip: &Value) -> Vec<Note> {
    clip_subs::notes(&json!({ "notes": clip["edit"]["notes"] }))
}

/// Un texto que aparece desde donde está el video, por unos segundos.
pub(super) fn add_note(page: &ClipperPage) {
    let editor = &page.editor;
    let text = editor.note_text.value().trim().to_string();
    let Some(clip) = current(page) else { return };
    if text.is_empty() {
        editor.status.set(Some((false, "× Escribí el texto que querés que aparezca.".to_string())));
        return;
    }
    let (duration, _, _) = span(&clip);
    let at = editor.player.position();
    let length = NOTE_LENGTHS[editor.note_length.peek().min(NOTE_LENGTHS.len() - 1)].0;
    let place = NOTE_PLACES[editor.note_place.peek().min(NOTE_PLACES.len() - 1)].0;
    change_edit(page, |edit| {
        let mut notes = edit["notes"].as_array().cloned().unwrap_or_default();
        notes.push(json!({ "s": (at * 100.0).round() / 100.0, "e": ((at + length).min(duration) * 100.0).round() / 100.0, "text": text, "place": place }));
        notes.sort_by(|a, b| a["s"].as_f64().unwrap_or(0.0).total_cmp(&b["s"].as_f64().unwrap_or(0.0)));
        edit["notes"] = json!(notes);
    });
    editor.note_text.set_value(String::new());
}

pub(super) fn remove_note(page: &ClipperPage, index: usize) {
    change_edit(page, |edit| {
        if let Some(notes) = edit["notes"].as_array_mut() {
            if index < notes.len() {
                notes.remove(index);
            }
        }
    });
}

/// Vuelve atrás el último cambio del clip abierto.
pub(super) fn undo(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(id) = page.current.peek() else { return };
    let previous = {
        let mut history = editor.history.borrow_mut();
        let at = history.iter().rposition(|step| step.clip == id);
        at.map(|i| history.remove(i))
    };
    let Some(Step { edit: mut previous, region, .. }) = previous else {
        editor.status.set(Some((false, "△ No hay nada para deshacer.".to_string())));
        return;
    };
    // Transcribir no es un paso: deshacer algo anterior no puede llevarse las palabras
    let words = current(page).map(|clip| clip["edit"]["words"].clone()).unwrap_or_default();
    if !words.is_null() && previous["words"] != words {
        previous["words"] = words;
        previous.as_object_mut().map(|e| e.remove("subs_text"));
    }
    if let Some((source, key, zone)) = region {
        let mut regions = page.form.peek()["regions"].clone();
        if zone.is_null() {
            regions[source.as_str()].as_object_mut().map(|r| r.remove(key));
        } else {
            regions[source.as_str()][key] = zone;
        }
        page.form.set("regions", regions);
    }
    page.engine.borrow_mut().library.update(&id, "edit", previous);
    editor.cut_from.set(None);
    editor.effect_from.set(None);
    if let Some(clip) = current(page) {
        load_texts(page, &clip);
        // Exportar vuelve a guardar el formato elegido: tiene que ser el que se restauró
        let layout = layout_of(page, &clip);
        page.layout.select(LAYOUTS.iter().position(|(k, _)| *k == layout).unwrap_or(0));
        let (_, start, end) = span(&clip);
        page.from.set_value(start.to_string());
        page.to.set_value(end.to_string());
    }
    page.version.update(|v| *v += 1);
    schedule_preview(page);
}

pub(super) fn go_to_mark(page: &ClipperPage, is_in: bool) {
    let Some(clip) = current(page) else { return };
    let (_, start, end) = span(&clip);
    seek_to(page, if is_in { start } else { end });
}

pub(super) fn pick_music(page: &ClipperPage) {
    let Some(id) = page.current.peek() else { return };
    let mail = page.editor.music_mail.clone();
    std::thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new().set_title("Música de fondo").add_filter("Audio", &MUSIC_EXTENSIONS).pick_file() {
            mail.put((id, path));
        }
    });
}

/// Guarda cómo se ve este clip (formato, textos, subtítulos y música) para usarlo en otros.
pub(super) fn save_template(page: &ClipperPage, clip: &Value) {
    let name = page.editor.template_name.value().trim().to_string();
    if name.is_empty() {
        page.editor.status.set(Some((false, "× Poné un nombre para la plantilla.".to_string())));
        return;
    }
    flush(page);
    let edit = &clip["edit"];
    let editor = &page.form.peek()["editor"];
    let template = json!({
        "name": name,
        "layout": layout_of(page, clip),
        "edit": TEMPLATE_EDIT.iter().map(|k| (k.to_string(), edit[*k].clone())).collect::<serde_json::Map<_, _>>(),
        "editor": TEMPLATE_EDITOR.iter().map(|k| (k.to_string(), editor[*k].clone())).collect::<serde_json::Map<_, _>>(),
        "music": edit["music"],
    });
    let mut list = page.form.peek()["templates"].as_array().cloned().unwrap_or_default();
    match list.iter().position(|t| t["name"] == name.as_str()) {
        Some(i) => list[i] = template,
        None => list.push(template),
    }
    page.form.set("templates", json!(list));
    page.editor.template_name.set_value(String::new());
    page.editor.status.set(Some((true, format!("○ Plantilla «{name}» guardada."))));
}

pub(super) fn apply_template(page: &ClipperPage, template: &Value) {
    flush(page);
    for key in TEMPLATE_EDITOR {
        if !template["editor"][key].is_null() {
            page.form.set_in("editor", key, template["editor"][key].clone());
        }
    }
    let layout = template["layout"].as_str().unwrap_or("cam_top").to_string();
    if let Some(index) = LAYOUTS.iter().position(|(k, _)| *k == layout) {
        page.layout.select(index);
    }
    change_edit(page, |edit| {
        edit["layout"] = json!(layout);
        for key in TEMPLATE_EDIT {
            edit[key] = template["edit"][key].clone();
        }
        if template["music"].is_object() {
            edit["music"] = template["music"].clone();
        }
    });
    if let Some(clip) = current(page) {
        load_texts(page, &clip);
    }
    page.editor.status.set(Some((true, format!("○ Plantilla «{}» aplicada.", template["name"].as_str().unwrap_or("")))));
}

/// Los atajos valen solo con el Editor a la vista, y nunca mientras se escribe.
pub(in crate::clipper_page) fn sync_shortcuts(page: &ClipperPage, visible: bool, window: Option<&WindowHandle>) {
    let editor = &page.editor;
    let mut ids = editor.shortcuts.borrow_mut();
    if !visible {
        if !ids.is_empty() {
            editor.player.pause();
            if let Some(window) = window {
                ids.iter().for_each(|id| {
                    window.remove_shortcut(*id);
                });
            }
            ids.clear();
        }
        return;
    }
    let Some(window) = window.filter(|_| ids.is_empty()) else { return };
    let shift = Modifiers { shift: true, ..Modifiers::default() };
    let ctrl = Modifiers { ctrl: true, ..Modifiers::default() };
    let keys: [Binding; 15] = [
        (Key::Char('j'), Modifiers::default(), |p| nudge(p, -5.0)),
        (Key::Char('k'), Modifiers::default(), |p| p.editor.player.pause()),
        (Key::Char('l'), Modifiers::default(), |p| nudge(p, 5.0)),
        (Key::Home, Modifiers::default(), |p| go_to_mark(p, true)),
        (Key::End, Modifiers::default(), |p| go_to_mark(p, false)),
        (Key::Char('z'), Modifiers::default(), mark_effect),
        (Key::Char('z'), ctrl, undo),
        (Key::Char(' '), Modifiers::default(), toggle_play),
        (Key::Left, Modifiers::default(), |p| nudge(p, -1.0)),
        (Key::Right, Modifiers::default(), |p| nudge(p, 1.0)),
        (Key::Left, shift, |p| step(p, -1.0)),
        (Key::Right, shift, |p| step(p, 1.0)),
        (Key::Char('i'), Modifiers::default(), |p| set_mark(p, true)),
        (Key::Char('o'), Modifiers::default(), |p| set_mark(p, false)),
        (Key::Char('x'), Modifiers::default(), mark_cut),
    ];
    for (key, modifiers, action) in keys {
        let owner = page.clone();
        ids.extend(window.register_shortcut(Shortcut::new(key, modifiers), ShortcutScope::WithoutTextInput, move || {
            if owner.current.peek().is_some() {
                action(&owner);
            }
        }));
    }
}

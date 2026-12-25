//! Abrir un clip, los ticks y lo que avisa el recortador.

use super::*;

/// Al abrir un clip: carga sus textos y saca el cuadro para marcar las zonas.
pub(in crate::clipper_page) fn open(page: &ClipperPage, clip: &Value) {
    let editor = &page.editor;
    let (duration, start, _) = span(clip);
    editor.trim.set(None);
    editor.cut_from.set(None);
    editor.zone_live.set(None);
    editor.status.set(None);
    editor.clip_note.set(None);
    editor.track_note.set(None);
    page.engine.borrow_mut().library.save_pending();
    editor.position.set(start);
    editor.effect_from.set(None);
    editor.history.borrow_mut().clear();
    load_texts(page, clip);
    *editor.shown.borrow_mut() = None;
    *editor.still.borrow_mut() = None;
    *editor.preview.borrow_mut() = None;
    editor.redraw();
    let engine = page.engine.borrow();
    if let Some(index) = engine.library.clips.iter().position(|c| c["id"] == clip["id"]) {
        editor.pick.select(index);
    }
    let file = engine.library.file(clip);
    drop(engine);
    editor.wave.set(Vec::new());
    let (mail, id, path) = (editor.wave_mail.clone(), clip["id"].as_str().unwrap_or("").to_string(), file.clone());
    std::thread::spawn(move || {
        let points = hub::clip_audio::loudness_fine(&path);
        mail.put((id, points));
    });
    editor.still_back.set(Some(start));
    editor.player.open(&file, start + f64::min(3.0, duration / 2.0));
    schedule_preview(page);
}

/// Llegó un cuadro del reproductor o cambió la posición.
pub(in crate::clipper_page) fn video_tick(page: &ClipperPage) {
    let editor = &page.editor;
    if let Some(frame) = editor.player.take_frame() {
        let is_blur = current(page).is_some_and(|clip| layout_of(page, &clip) == "blur");
        let blur = is_blur.then(|| blur_frame(&frame.rgba, frame.width, frame.height)).and_then(|(w, h, pixels)| ImageData::from_premultiplied_rgba(w, h, pixels).ok());
        if let Ok(image) = ImageData::from_premultiplied_rgba(frame.width, frame.height, frame.rgba) {
            if let Some(back) = editor.still_back.take() {
                *editor.still.borrow_mut() = Some(image.clone());
                editor.player.seek(back);
            }
            *editor.shown.borrow_mut() = Some(Shown { image, blur });
            editor.redraw();
        }
    }
    let at = editor.player.position();
    if (at - editor.position.peek()).abs() > 0.001 {
        editor.position.set(at);
    }
    let playing = editor.player.playing();
    if playing != editor.playing.peek() {
        editor.playing.set(playing);
    }
}

/// Guarda lo escrito y arma la vista previa, con un rato de espera entre cambio y cambio.
pub(in crate::clipper_page) fn tick(page: &ClipperPage, visible: bool) {
    flush(page);
    let editor = &page.editor;
    if editor.save_due.get().is_some_and(|due| Instant::now() >= due) {
        editor.save_due.set(None);
        page.engine.borrow_mut().library.save_pending();
    }
    let wave = editor.wave_mail.take();
    if let Some((id, points)) = wave.filter(|(id, _)| page.current.peek().as_deref() == Some(id.as_str())) {
        let _ = id;
        editor.wave.set(points);
    }
    let (progress, found) = {
        let mut mail = editor.track_mail.locked();
        (mail.0.take(), mail.1.take())
    };
    if let Some(share) = progress {
        if let Some((id, _)) = editor.tracking.peek().filter(|(_, old)| share - old >= 0.02 || share >= 1.0) {
            editor.tracking.set(Some((id, share)));
        }
    }
    if let Some((id, result)) = found {
        editor.tracking.set(None);
        let open = page.current.peek().as_deref() == Some(id.as_str());
        match result {
            Ok(track) => {
                let points = track.len();
                let follow = |edit: &mut Value| {
                    edit["track"] = json!(track.iter().map(|(t, x)| [*t, *x]).collect::<Vec<_>>());
                    edit["follow"] = json!(true);
                };
                if !open {
                    // Se abrió otro clip mientras tanto: se guarda igual en el que se pidió
                    let mut engine = page.engine.borrow_mut();
                    if let Some(mut edit) = engine.library.get(&id).map(|c| c["edit"].clone()) {
                        if !edit.is_object() {
                            edit = json!({});
                        }
                        follow(&mut edit);
                        engine.library.update(&id, "edit", edit);
                    }
                    return;
                }
                change_edit(page, follow);
                editor.track_note.set(Some((true, format!("○ Listo: el recorte sigue la cara ({points} puntos)."))));
            }
            Err(_) if !open => {}
            Err(error) => editor.track_note.set(Some((false, format!("× {error}")))),
        }
    }
    let music = editor.music_mail.take();
    if let Some((_, file)) = music.filter(|(id, _)| page.current.peek().as_deref() == Some(id.as_str())) {
        change_edit(page, |edit| {
            let volume = edit["music"]["volume"].as_f64().unwrap_or(0.25);
            edit["music"] = json!({ "file": file.display().to_string(), "volume": volume });
        });
    }
    if !visible || editor.preview_due.get().is_none_or(|due| Instant::now() < due) {
        return;
    }
    editor.preview_due.set(None);
    let Some(clip) = current(page) else { return };
    let Some(id) = clip["id"].as_str() else { return };
    let (_, start, end) = span(&clip);
    let Some(job) = page.engine.borrow().export_job(id, false) else { return };
    let _ = page.net.send(NetCommand::Clipper(Order::Preview { job: Box::new(job), at: editor.player.position().clamp(start, end) }));
}

pub(super) fn flush(page: &ClipperPage) {
    let editor = &page.editor;
    let Some(clip) = current(page) else { return };
    let title = editor.title.value().trim().to_string();
    if title != clip["edit"]["title"].as_str().unwrap_or("") {
        change_edit(page, |edit| edit["title"] = json!(title));
    }
    let typed = editor.subs.value();
    let lines = per_line(page);
    if typed != subtitle_text(&clip["edit"], lines) {
        change_edit(page, |edit| {
            edit["subs_text"] = json!(typed);
            edit["subs_lines"] = json!(lines);
        });
    }
    if editor.texts_dirty.take() {
        let texts = editor.texts.peek();
        change_edit(page, |edit| {
            for key in ["sub_size", "sub_pos", "title_size", "title_pos"] {
                edit[key] = texts[key].clone();
            }
        });
    }
}

pub(in crate::clipper_page) fn on_event(page: &ClipperPage, event: &ClipEvent) {
    let editor = &page.editor;
    match event {
        ClipEvent::Preview { clip, path } if page.current.peek().as_deref() == Some(clip.as_str()) => {
            let image = path.as_deref().and_then(|p| image::open(p).ok()).map(|i| i.to_rgba8()).and_then(|i| ImageData::from_rgba(i.width(), i.height(), i.into_raw()).ok());
            *editor.preview.borrow_mut() = image;
            editor.redraw();
        }
        ClipEvent::Transcribed { clip, result } => {
            editor.transcribing.set(false);
            editor.status.set(Some(match result {
                Ok(words) if words.is_empty() => (false, "△ No se escuchó a nadie hablar.".to_string()),
                Ok(words) => (true, format!("○ {} palabras reconocidas.", words.len())),
                Err(e) => (false, format!("× {e}")),
            }));
            if let (Ok(words), true) = (result, page.current.peek().as_deref() == Some(clip.as_str())) {
                editor.subs.set_value(clip_subs::groups_text(&clip_subs::group_words_max(words, per_line(page))));
                schedule_preview(page);
            }
        }
        ClipEvent::Uploaded { clip, video, .. } => {
            editor.uploading.update(|list| list.retain(|c| c != clip));
            editor.status.set(Some((true, format!("○ Subido: https://youtu.be/{video}"))));
        }
        ClipEvent::ExportFailed { clip, .. } => editor.uploading.update(|list| list.retain(|c| c != clip)),
        _ => {}
    }
}

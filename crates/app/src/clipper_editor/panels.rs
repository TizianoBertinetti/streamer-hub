//! Los paneles de la pestaña: clip, formato, apuntes, textos y exportar.

use super::*;

pub(super) fn clip_panel(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let view = editor.as_result.clone();
    let shows = segmented(&["Cómo va a salir", "Como se grabó"], usize::from(!editor.as_result.get()), move |i| view.set(i == 0));
    let (back, play, forward, set_in, set_out, trim) = (page.clone(), page.clone(), page.clone(), page.clone(), page.clone(), page.clone());
    let controls = line(
        6.0,
        vec![
            small_button("−1 s", Kind::Normal, move || nudge(&back, -1.0)),
            button(if editor.playing.get() { "Pausa" } else { "Reproducir" }, Kind::Normal, move || toggle_play(&play)),
            small_button("+1 s", Kind::Normal, move || nudge(&forward, 1.0)),
            small_button("Entrada", Kind::Normal, move || set_mark(&set_in, true)),
            small_button("Salida", Kind::Normal, move || set_mark(&set_out, false)),
            small_button("Ver recorte", Kind::Normal, move || play_range(&trim)),
        ],
    );
    let (cut, uncut) = (page.clone(), page.clone());
    let marking = editor.cut_from.get().is_some();
    let quiet = page.clone();
    let cuts = vec![small_button(if marking { "…hasta acá" } else { "Quitar un tramo desde acá" }, Kind::Normal, move || mark_cut(&cut)), small_button("Quitar silencios", Kind::Normal, move || remove_silences(&quiet))];
    let back = page.clone();
    let mut undos = vec![small_button("Deshacer", Kind::Ghost, move || undo(&back))];
    if marking || !cuts_of(clip).is_empty() {
        undos.push(small_button("Volver a poner lo quitado", Kind::Ghost, move || clear_cuts(&uncut)));
    }
    let names: Vec<String> = EFFECTS.iter().map(|(_, _, n)| n.to_string()).collect();
    let effecting = editor.effect_from.get().is_some();
    let (mark, clear) = (page.clone(), page.clone());
    let mut effects = vec![select(&names, &editor.effect_pick, |_| {}), small_button(if effecting { "…hasta acá" } else { "Efecto desde acá" }, Kind::Normal, move || mark_effect(&mark))];
    if effecting || !ranges_of(clip, "zooms").is_empty() || !ranges_of(clip, "speeds").is_empty() {
        effects.push(small_button("Quitar efectos", Kind::Ghost, move || clear_effects(&clear)));
    }
    let clip_note = editor.clip_note.get();
    panel(
        "Clip",
        vec![
            clip_select(page),
            line(0.0, vec![shows]),
            controls,
            video_view(page, clip),
            trim_bar(page, clip),
            line(6.0, cuts),
            line(6.0, undos),
            clip_note.map_or_else(|| line(0.0, Vec::new()), |(ok, text)| status_text(ok, text)),
            line(6.0, effects),
            note("Arrastrá las manijas bermellón para recortar. Debajo se ve la onda del audio; arriba, en bermellón, los zooms y abajo, en azul, los cambios de velocidad (al reproducir acá la velocidad no cambia: se ve al exportar). Teclas: Espacio reproduce, J y L saltan 5 s, K pausa, ← → mueven 1 s (con Mayús, un cuadro), I y O marcan entrada y salida, Inicio y Fin van a ellas, X quita un tramo, Z marca un efecto y Ctrl+Z deshace."),
        ],
    )
}

pub(super) fn clip_select(page: &ClipperPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let names: Vec<String> = engine.library.clips.iter().map(|c| format!("{}  ({})", clip_title(c), local_time(c["t"].as_f64().unwrap_or(0.0), "%d/%m %H:%M"))).collect();
    let ids: Vec<String> = engine.library.clips.iter().filter_map(|c| c["id"].as_str().map(str::to_string)).collect();
    drop(engine);
    let owner = page.clone();
    let list = select(&names, &page.editor.pick, move |index| {
        if let Some(id) = ids.get(index) {
            owner.open_clip(id);
        }
    });
    line(0.0, vec![list])
}

pub(super) fn format_panel(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let layout = layout_of(page, clip);
    let names: Vec<String> = LAYOUTS.iter().map(|(_, n)| n.to_string()).collect();
    let owner = page.clone();
    let formats = select(&names, &page.layout, move |index| {
        let key = LAYOUTS[index.min(LAYOUTS.len() - 1)].0;
        owner.form.set_in("editor", "layout", json!(key));
        change_edit(&owner, |edit| edit["layout"] = json!(key));
    });
    let mut body = vec![line(0.0, vec![formats])];
    let kinds = active_kinds(&layout);
    if kinds.len() > 1 {
        let active = kinds.iter().position(|k| *k == editor.zone_kind.get()).unwrap_or(0);
        let (mode, choices) = (editor.zone_kind.clone(), kinds.clone());
        body.push(line(0.0, vec![segmented(&["Marcar cámara", "Marcar juego"], active, move |i| mode.set(choices[i]))]));
    }
    body.push(picker(page, clip));
    if !kinds.is_empty() {
        let (grab, clear) = (page.clone(), page.clone());
        let first = kinds[0];
        let wanted = kinds.clone();
        body.push(line(
            6.0,
            vec![
                small_button("Usar el cuadro actual", Kind::Ghost, move || {
                    if let Some(shown) = grab.editor.shown.borrow().as_ref() {
                        *grab.editor.still.borrow_mut() = Some(shown.image.clone());
                    }
                    grab.editor.redraw();
                }),
                small_button("Borrar zona", Kind::Ghost, move || {
                    let kind = clear.editor.zone_kind.peek();
                    save_zone(&clear, if wanted.contains(&kind) { kind } else { first }, None);
                }),
            ],
        ));
    }
    body.push(note(zone_note(&layout)));
    if layout_args(page, clip).0 == "crop" {
        let follow = clip["edit"]["follow"] == true;
        let (toggle, again, open) = (page.clone(), page.clone(), clip.clone());
        body.push(check("El recorte sigue la cara", follow, move || toggle_follow(&toggle, &open)));
        match editor.tracking.get() {
            Some((id, share)) if clip["id"] == id.as_str() => body.push(status_text(true, format!("Buscando la cara… {:.0} %", share * 100.0))),
            _ if clip["edit"]["track"].as_array().is_some_and(|t| !t.is_empty()) => {
                body.push(line(6.0, vec![small_button("Buscar la cara de nuevo", Kind::Ghost, move || find_face(&again))]));
            }
            _ => {}
        }
        body.extend(editor.track_note.get().map(|(ok, text)| status_text(ok, text)));
        body.push(note("Mira el clip entero buscando la cara más grande y mueve el recorte despacio para seguirla. Usa todo el alto del video (no la zona marcada)."));
    }
    body.push(templates_row(page, clip));
    panel("Formato", body)
}

pub(super) fn templates_row(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let list = page.form.values()["templates"].as_array().cloned().unwrap_or_default();
    let mut rows = Vec::new();
    if !list.is_empty() {
        let names: Vec<String> = list.iter().map(|t| t["name"].as_str().unwrap_or("Plantilla").to_string()).collect();
        let (owner, chosen) = (page.clone(), list.clone());
        let pick = editor.template_pick.clone();
        let apply = small_button("Aplicar", Kind::Normal, move || {
            if let Some(template) = chosen.get(pick.peek_selected()) {
                apply_template(&owner, template);
            }
        });
        let (remover, names_left, pick) = (page.clone(), list, editor.template_pick.clone());
        let remove = small_button("Borrar", Kind::Ghost, move || {
            let mut left = names_left.clone();
            if pick.peek_selected() < left.len() {
                left.remove(pick.peek_selected());
                remover.form.set("templates", json!(left));
                pick.select(0);
            }
        });
        rows.push(field("Plantilla", field_line(6.0, vec![select(&names, &editor.template_pick, |_| {}), apply, remove])));
    }
    let (owner, shown) = (page.clone(), clip.clone());
    rows.push(field("Guardar como", field_line(6.0, vec![text_field(&editor.template_name, "Nombre, por ej. «Shorts amarillo»", Dimension::Percent(1.0)), small_button("Guardar", Kind::Normal, move || save_template(&owner, &shown))])));
    rows.push(note("Una plantilla guarda el formato, el tamaño y la altura de los textos, el estilo de los subtítulos y la música, para usarlos en otros clips con un clic."));
    rows_box(rows)
}

pub(super) fn rows_box(children: Vec<BoxedWidget>) -> BoxedWidget {
    rows(6.0, children)
}

/// Música de fondo del clip: baja sola cuando hay voz.
pub(super) fn music_row(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let music = &clip["edit"]["music"];
    let file = music["file"].as_str().filter(|f| !f.is_empty()).map(PathBuf::from);
    let picker = page.clone();
    let mut parts = vec![small_button(if file.is_some() { "Cambiar música…" } else { "Música de fondo…" }, Kind::Normal, move || pick_music(&picker))];
    let mut body = Vec::new();
    if let Some(file) = &file {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("música").to_string();
        let clear = page.clone();
        parts.push(small_button("Sin música", Kind::Ghost, move || change_edit(&clear, |edit| edit["music"] = Value::Null)));
        body.push(line(6.0, parts));
        body.push(paragraph(if file.is_file() { format!("♪ {name}") } else { format!("△ No encuentro {name}") }, pal().ink_2, 12.0));
        let volume = music["volume"].as_f64().unwrap_or(0.25);
        let owner = page.clone();
        let bar = slider(volume as f32, move |share| change_edit(&owner, |edit| edit["music"]["volume"] = json!((f64::from(share) * 100.0).round() / 100.0)));
        body.push(field("Volumen", field_line(8.0, vec![bar, name_cell(Box::new(label(format!("{:.0} %", volume * 100.0), pal().ink_2, 12.0)), 44.0)])));
    } else {
        body.push(line(6.0, parts));
    }
    rows(6.0, body)
}

/// Textos que aparecen en un momento del clip, como «NO PUEDE SER».
pub(super) fn notes_panel(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let places: Vec<&str> = NOTE_PLACES.iter().map(|(_, n)| *n).collect();
    let lengths: Vec<&str> = NOTE_LENGTHS.iter().map(|(_, n)| *n).collect();
    let (place, length, adder) = (editor.note_place.clone(), editor.note_length.clone(), page.clone());
    let enter = page.clone();
    let mut body = vec![
        field("Texto", submit_field(&editor.note_text, "Ej.: NO PUEDE SER", Dimension::Percent(1.0), move || add_note(&enter))),
        field("Dónde", segmented(&places, editor.note_place.get(), move |i| place.set(i))),
        field("Cuánto dura", segmented(&lengths, editor.note_length.get(), move |i| length.set(i))),
        line(8.0, vec![button("Agregar donde está el video", Kind::Primary, move || add_note(&adder))]),
    ];
    for (index, note_item) in notes_of(clip).iter().enumerate() {
        let (seek, remove, at) = (page.clone(), page.clone(), note_item.s);
        let text = format!("{} – {}  {}", clock(note_item.s), clock(note_item.e), note_item.text);
        body.push(line(6.0, vec![small_button("Ir", Kind::Ghost, move || seek_to(&seek, at)), Box::new(label(text, pal().ink, 12.0)), small_button("Quitar", Kind::Ghost, move || remove_note(&remove, index))]));
    }
    body.push(note("Aparece desde donde está el video. Se ve en la vista de arriba y se quema al exportar."));
    let has_chat = clip["chat"].as_array().is_some_and(|c| !c.is_empty());
    if has_chat {
        let showing = clip["edit"]["chat_overlay"] == true;
        let toggle = page.clone();
        body.push(check("Mostrar el chat del momento", showing, move || change_edit(&toggle, |edit| edit["chat_overlay"] = json!(!showing))));
        if showing {
            let top = page.form.values()["editor"]["chat_place"] == "top";
            let form = page.form.clone();
            body.push(field("Dónde va el chat", segmented(&["Abajo", "Arriba"], usize::from(top), move |i| form.set_in("editor", "chat_place", json!(if i == 1 { "top" } else { "bottom" })))));
        }
    } else {
        body.push(note("Este clip no tiene chat guardado para mostrar."));
    }
    panel("Textos en pantalla", body)
}

/// Un deslizador de los textos. `flip`: el valor guardado va al revés que el deslizador.
pub(super) fn text_slider(page: &ClipperPage, name: &str, key: &'static str, low: f64, high: f64, normal: f64, flip: bool) -> BoxedWidget {
    let editor = &page.editor;
    let stored = editor.texts.get()[key].as_f64().unwrap_or(normal);
    let value = if flip { 100.0 - stored } else { stored };
    let share = ((value - low) / (high - low)).clamp(0.0, 1.0) as f32;
    let (texts, dirty) = (editor.texts.clone(), editor.texts_dirty.clone());
    let bar = slider(share, move |share| {
        let value = (low + f64::from(share) * (high - low)).round();
        texts.update(|t| t[key] = json!(if flip { 100.0 - value } else { value }));
        dirty.set(true);
    });
    field(name, field_line(8.0, vec![bar, name_cell(Box::new(label(format!("{value:.0}"), pal().ink_2, 12.0)), 34.0)]))
}

/// Lista desplegable de una opción del editor: los nombres largos no entran lado a lado.
pub(super) fn editor_choice(page: &ClipperPage, controller: &SelectController, key: &'static str, choices: Choices) -> BoxedWidget {
    let current = page.form.values()["editor"][key].as_str().unwrap_or("").to_string();
    let active = choices.iter().position(|(k, _)| *k == current).unwrap_or(0);
    if controller.peek_selected() != active {
        controller.select(active);
    }
    let names: Vec<String> = choices.iter().map(|(_, name)| name.to_string()).collect();
    let form = page.form.clone();
    select(&names, controller, move |index| form.set_in("editor", key, json!(choices[index].0)))
}

pub(super) fn texts_panel(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let form = &page.form;
    let defaults = form.values();
    let wanted = clip["edit"]["subs"].as_bool().or(defaults["editor"]["subs"].as_bool()).unwrap_or(true);
    let toggle = page.clone();
    let vertical = layout_args(page, clip).0 != "original";
    let (texts, dirty) = (editor.texts.clone(), editor.texts_dirty.clone());
    let reset = small_button("Tamaños y alturas normales", Kind::Ghost, move || {
        texts.set(json!({ "sub_size": 100, "title_size": 100, "sub_pos": null, "title_pos": null }));
        dirty.set(true);
    });
    let source = page.engine.borrow().library.file(clip);
    let (owner, target) = (page.clone(), clip["id"].as_str().unwrap_or("").to_string());
    let listen = button(if editor.transcribing.get() { "Transcribiendo…" } else { "Transcribir" }, Kind::Normal, move || {
        if owner.editor.transcribing.peek() {
            return;
        }
        let values = owner.form.peek();
        owner.editor.transcribing.set(true);
        owner.editor.status.set(Some((true, "Pasando el audio a texto… la primera vez baja el modelo.".to_string())));
        let _ = owner.net.send(NetCommand::Clipper(Order::Transcribe { clip: target.clone(), src: source.clone(), model: values["editor"]["model"].as_str().unwrap_or("small").to_string(), language: values["editor"]["language"].as_str().unwrap_or("").to_string() }));
    });
    let per_line: Vec<&str> = WORDS_PER_LINE.iter().map(|(_, n)| *n).collect();
    let (words_form, words_page, pop_form) = (form.clone(), page.clone(), form.clone());
    let pop = defaults["editor"]["pop"].as_bool().unwrap_or(false);
    let mut body = vec![
        field("Título", text_field(&editor.title, "Título arriba (opcional)", Dimension::Percent(1.0))),
        check("Subtítulos automáticos", wanted, move || change_edit(&toggle, |edit| edit["subs"] = json!(!wanted))),
        field("Estilo", editor_choice(page, &editor.style_pick, "style", &STYLES)),
        form.check_in("En mayúsculas", "editor", "upper"),
        field("Palabras por línea", segmented(&per_line, clip_subs::words_per_line(&defaults["editor"]) - 1, move |i| {
            flush(&words_page);
            words_form.set_in("editor", "words", json!(WORDS_PER_LINE[i].0));
            if let Some(clip) = current(&words_page) {
                words_page.editor.subs.set_value(subtitle_text(&clip["edit"], super::data::per_line(&words_page)));
            }
        })),
        field("Color", editor_choice(page, &editor.color_pick, "color", COLOR_CHOICES)),
        field("Letra", editor_choice(page, &editor.font_pick, "font", &FONTS)),
        check("La palabra que se dice salta", pop, move || pop_form.set_in("editor", "pop", json!(!pop))),
        text_slider(page, "Tamaño", "sub_size", 60.0, 180.0, 100.0, false),
        text_slider(page, "Altura", "sub_pos", 2.0, 90.0, if vertical { 24.0 } else { 7.0 }, false),
        text_slider(page, "Tamaño del título", "title_size", 60.0, 180.0, 100.0, false),
        text_slider(page, "Altura del título", "title_pos", 10.0, 100.0, 5.0, true),
        reset,
        field("Idioma", editor_choice(page, &editor.language_pick, "language", &LANGUAGES)),
        field("Modelo", editor_choice(page, &editor.model_pick, "model", &MODELS)),
        line(8.0, vec![listen]),
    ];
    body.extend(editor.status.get().map(|(ok, text)| status_text(ok, text)));
    body.push(text_area(&editor.subs, "Acá aparece lo que se dijo, una línea por subtítulo. Podés corregirlo.", 120.0));
    panel("Textos", body)
}

pub(super) fn export_panel(page: &ClipperPage, clip: &Value) -> BoxedWidget {
    let editor = &page.editor;
    let _ = editor.pictures.get();
    let form = &page.form;
    let mut body = vec![match editor.preview.borrow().as_ref() {
        Some(image) => picture(image.clone(), image.width() as f32, image.height() as f32, ImageFit::Contain),
        None => note("Armando la vista previa…"),
    }];
    body.push(music_row(page, clip));
    body.extend([
        field("Calidad", form.choice_in("editor", "quality", EXPORT_QUALITY)),
        form.check_in("Volumen parejo", "editor", "norm"),
        form.check_in("El sonido entra y sale suave", "editor", "fade"),
    ]);
    let id = clip["id"].as_str().unwrap_or("").to_string();
    let (owner, target) = (page.clone(), id.clone());
    let mut actions = vec![button("Exportar", Kind::Primary, move || {
        flush(&owner);
        owner.export_with(vec![target.clone()], false);
    })];
    if tools::youtube_connected(page) {
        let (owner, target) = (page.clone(), id.clone());
        actions.push(button("Subir a YouTube", Kind::Normal, move || {
            flush(&owner);
            owner.export_with(vec![target.clone()], true);
        }));
        if let Some(file) = clip["exports"][0]["file"].as_str().map(str::to_string) {
            let (owner, shown, target) = (page.clone(), clip.clone(), id);
            actions.push(button("Subir lo exportado", Kind::Normal, move || {
                if owner.editor.uploading.peek().contains(&target) {
                    owner.editor.status.set(Some((false, "△ Ese clip ya se está subiendo.".to_string())));
                    return;
                }
                owner.editor.uploading.update(|list| list.push(target.clone()));
                let values = owner.form.peek();
                let (title, description) = video_text(&shown, &values["youtube"]);
                owner.editor.status.set(Some((true, "Subiendo a YouTube…".to_string())));
                let _ = owner.net.send(NetCommand::Clipper(Order::Upload { clip: target.clone(), file: PathBuf::from(&file), title, description, privacy: values["youtube"]["privacy"].as_str().unwrap_or("private").to_string() }));
            }));
        }
    }
    let folder = page.engine.borrow().library.exports_dir();
    actions.push(button("Abrir carpeta", Kind::Ghost, move || open_path(&folder)));
    body.push(line(8.0, actions));
    if let Some(fraction) = page.export_progress.get() {
        body.push(progress_bar(fraction as f32));
    }
    if layout_of(page, clip) == "cam_top" && zone_at(page, clip, 0).is_none() {
        body.push(paragraph("△ Marcá la cámara sobre el cuadro: mientras tanto se usa el recorte del centro.", pal().warn_ink, 12.0));
    }
    if let Some((ok, text)) = page.export_status.get() {
        body.push(status_text(ok, text));
    }
    panel("Exportar", body)
}

/// La pestaña Editor.
pub(in crate::clipper_page) fn tab(page: &ClipperPage) -> BoxedWidget {
    let _ = page.version.get();
    let Some(clip) = page.current.get().and_then(|id| page.engine.borrow().library.get(&id).cloned()) else {
        let body = if page.engine.borrow().library.clips.is_empty() { vec![note("Todavía no hay clips. Aparecen acá cuando se corta un momento.")] } else { vec![clip_select(page), note("Elegí un clip para editarlo.")] };
        return scroll_page(&page.scrolls[4], vec![panel("Clip", body)]);
    };
    scroll_page(&page.scrolls[4], vec![columns(vec![clip_panel(page, &clip)], vec![export_panel(page, &clip)]), columns(vec![format_panel(page, &clip), notes_panel(page, &clip)], vec![texts_panel(page, &clip)])])
}

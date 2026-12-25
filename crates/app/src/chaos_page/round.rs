//! Pestaña Ronda del Chaos Mod: ronda actual, conexión, configuración e historial.

use super::*;

fn clock_text(seconds: i64) -> String {
    format!("{:02}:{:02}", seconds.max(0) / 60, seconds.max(0) % 60)
}

fn rows_of_vote(number: usize, name: String, share: f32, count: String) -> BoxedWidget {
    line(
        10.0,
        vec![
            name_cell(Box::new(label(number.to_string(), pal().shu_text, 16.0).font_family(F_DISPLAY)), 18.0),
            Box::new(label(name, pal().ink, 13.0)),
            spacer(),
            name_cell(progress_bar(share), 150.0),
            name_cell(Box::new(label(count, pal().ink_2, 12.0)), 64.0),
        ],
    )
}

fn vote_rows(engine: &Chaos) -> Vec<BoxedWidget> {
    let total = engine.votes.iter().sum::<i64>().max(1);
    let hidden = engine.votes_hidden();
    let show_options = matches!(engine.phase.as_str(), "voting" | "cooldown");
    (0..3)
        .map(|i| {
            let option = engine.options.get(i).filter(|_| show_options);
            let name = option.map_or("—".to_string(), |e| if e.is_meta() { format!("{}  ·  meta", e.name) } else { e.name.clone() });
            let votes = engine.votes[i];
            let count = match option {
                None => String::new(),
                Some(_) if hidden => "? votos".to_string(),
                Some(_) => format!("{votes} voto{}", if votes == 1 { "" } else { "s" }),
            };
            let share = if option.is_some() && !hidden { votes as f32 / total as f32 } else { 0.0 };
            rows_of_vote(i + 1, name, share, count)
        })
        .collect()
}

fn round_notes(engine: &Chaos) -> Vec<String> {
    let mut notes = Vec::new();
    let running = engine.running();
    let list = |set: &BTreeSet<String>| set.iter().map(|m| modifier_name(m)).collect::<Vec<_>>().join(", ");
    if running && !engine.modifiers.is_empty() {
        notes.push(format!("Esta ronda: {}", list(&engine.modifiers)));
    }
    if running && !engine.next_modifiers.is_empty() {
        notes.push(format!("Próxima: {}", list(&engine.next_modifiers)));
    }
    if running && engine.pending_events() > 0 {
        let n = engine.pending_events();
        notes.push(format!("{n} evento{} en cola", if n == 1 { "" } else { "s" }));
    }
    notes
}

fn round_panel(page: &ChaosPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let running = engine.running();
    let time = if running { clock_text(engine.time_left) } else { "--:--".to_string() };
    let progress = if running { engine.time_left.max(0) as f32 / engine.phase_total.max(1) as f32 } else { 0.0 };
    let rows = vote_rows(&engine);
    let notes = round_notes(&engine);
    let (phase, last, voting) = (phase_name(&engine.phase).to_uppercase(), engine.last_effect.clone(), engine.phase == "voting");
    drop(engine);
    let toggle = {
        let page = page.clone();
        button(if running { "Detener" } else { "Iniciar Chaos" }, if running { Kind::Normal } else { Kind::Primary }, move || {
            page.act(|e| {
                if e.running() {
                    e.stop();
                } else {
                    e.start();
                }
            });
        })
    };
    let mut actions = vec![Box::new(label(time, pal().ink, 40.0).font_family(F_DISPLAY)) as BoxedWidget, spacer()];
    if voting {
        let page = page.clone();
        actions.push(button("Fuego rápido", Kind::Normal, move || {
            page.act(|e| {
                e.trigger_rapid_fire();
            });
        }));
    }
    actions.push(toggle);
    let mut body = vec![Box::new(caption(&phase)) as BoxedWidget, line(12.0, actions), progress_bar(progress)];
    body.extend(rows);
    body.push(now_playing("Último efecto", if last.is_empty() { "Todavía no salió ningún efecto" } else { &last }, !last.is_empty()));
    if !notes.is_empty() {
        body.push(paragraph(format!("△ {}", notes.join(" · ")), pal().warn_ink, 12.0));
    }
    body.push(note("El chat vota escribiendo 1, 2 o 3 (un voto por persona y ronda). Gravedad, metaefectos y eventos del stream se configuran en la pestaña Reglas."));
    panel("Ronda actual", body)
}

fn connection_panel(page: &ChaosPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let (game, running) = (engine.game.clone(), engine.running());
    drop(engine);
    let names: Vec<&str> = GAMES.iter().map(|(_, name)| *name).collect();
    let active = GAMES.iter().position(|(key, _)| *key == game).unwrap_or(0);
    let owner = page.clone();
    let chooser = segmented(&names, active, move |i| {
        if owner.engine.borrow().running() {
            owner.log.update(|list| list.push("×  Detené el Chaos para cambiar de juego.".to_string()));
            return;
        }
        let key = GAMES[i].0;
        if owner.engine.borrow_mut().set_game(key) {
            owner.save_game();
            let (port, count) = {
                let engine = owner.engine.borrow();
                (engine.port(), engine.effects.len())
            };
            owner.port.set_value(port.to_string());
            owner.selected.set(BTreeSet::new());
            owner.page_index.set(0);
            owner.log.update(|list| list.push(format!("○  Juego: {} ({count} efectos).", GAMES[i].1)));
            owner.version.update(|v| *v += 1);
        }
    });
    let (light, text) = page.badge();
    let mut body = vec![chooser, field("Juego", status_badge(light, text))];
    if running {
        body.push(note("Detené el Chaos para cambiar de juego."));
    }
    body.push(note(if game == "rdr2" { NOTE_RDR2 } else { NOTE_SA }));
    panel("Conexión con el juego", body)
}

fn config_panel(page: &ChaosPage) -> BoxedWidget {
    let form = &page.form;
    let port = {
        let (owner, input) = (page.clone(), page.port.clone());
        commit_field(&page.port, "", Dimension::Length(84.0), move || {
            let (game, saved) = {
                let engine = owner.engine.borrow();
                (engine.game.clone(), engine.port())
            };
            let next = input.value().trim().parse::<i64>().map_or(saved, |n| n.clamp(1025, 65535));
            input.set_value(next.to_string());
            if next != saved {
                if game == "sa" {
                    owner.form.set("port", json!(next));
                } else {
                    owner.form.set_in("rdr2", "port", json!(next));
                }
            }
        })
    };
    let own_votes = page.engine.borrow().game == "sa";
    let checks = PLATFORMS.iter().map(|(key, name)| form.check_in(name, "platforms", key)).collect();
    let mut body = vec![
        field("Puerto del mod", port),
        field("Votación", form.number("interval", 10, 600, "s")),
        form.check("Dos fases: votación corta y espera entre efectos", "two_phase"),
        field("Ventana de votación", form.number("vote_window", 5, 300, "s")),
    ];
    if own_votes {
        body.push(field("Cuenta los votos", form.select("vote_source", VOTE_SOURCES)));
    } else {
        body.push(field("Cuenta los votos", paragraph("La app (el mod de RDR2 no cuenta votos)", pal().ink_2, 13.0)));
    }
    body.extend([
        field("Plataformas", field_line(14.0, checks)),
        field("Canje de fuego rápido", form.text("rapid_fire_reward", "título exacto del canje de Kick (vacío = desactivado)")),
        field("Fuego rápido dura", form.number("rapid_fire_seconds", 5, 120, "s")),
        note("Los cambios de tiempos se aplican desde la próxima ronda. El overlay de OBS, la votación en el juego y el archivo del mod están en la pestaña Pantalla."),
    ]);
    panel("Configuración", body)
}

pub(super) fn round_tab(ui: &Ui, page: &ChaosPage) -> BoxedWidget {
    let _ = (ui.clock.get(), page.version.get());
    let rows = page.log.get().iter().rev().map(|l| log_line(l)).collect();
    let log = page.log.clone();
    let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
    let history = panel_with("Historial", vec![clear], false, vec![console(rows, &page.log_scroll, Some(200.0))]);
    scroll_page(&page.scrolls[0], vec![columns(vec![round_panel(page), history], vec![connection_panel(page), config_panel(page)])])
}

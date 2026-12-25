//! Pestaña Efectos del Chaos Mod: búsqueda, lista paginada y editor de gravedad/frecuencia.

use super::*;

fn options_of(choices: &[(&str, &str)], first: &str) -> Vec<String> {
    std::iter::once(first.to_string()).chain(choices.iter().map(|(_, name)| name.to_string())).collect()
}

/// Los efectos que pasan los filtros.
fn visible_effects(page: &ChaosPage, categories: &[String]) -> Vec<chaos::Effect> {
    let engine = page.engine.borrow();
    let query = page.query.get().to_lowercase();
    let category = page.category.get().checked_sub(1).and_then(|i| categories.get(i));
    let severity = page.severity.get().checked_sub(1).map(|i| SEVERITIES[i.min(3)].0);
    engine
        .effects
        .iter()
        .filter(|e| category.is_none_or(|c| e.category == *c))
        .filter(|e| severity.is_none_or(|s| engine.severity_of(&e.id) == s))
        .filter(|e| query.is_empty() || e.name.to_lowercase().contains(&query) || e.id.contains(&query))
        .cloned()
        .collect()
}

fn effects_filters(page: &ChaosPage, categories: &[String], visible: &[chaos::Effect]) -> BoxedWidget {
    let search = {
        let (input, query, index) = (page.search.clone(), page.query.clone(), page.page_index.clone());
        commit_field(&page.search, "Buscar efecto…", Dimension::Percent(1.0), move || {
            query.set(input.value().trim().to_string());
            index.set(0);
        })
    };
    let category_names: Vec<String> = std::iter::once("Todas las categorías".to_string()).chain(categories.iter().cloned()).collect();
    let (chosen, index) = (page.category.clone(), page.page_index.clone());
    let category = select(&category_names, &page.category_select, move |i| {
        chosen.set(i);
        index.set(0);
    });
    let (chosen, index) = (page.severity.clone(), page.page_index.clone());
    let severity = select(&options_of(&SEVERITIES.map(|(k, n, _)| (k, n)), "Toda gravedad"), &page.severity_select, move |i| {
        chosen.set(i);
        index.set(0);
    });
    let toggle_all = |text: &str, enabled: bool| {
        let (page, ids) = (page.clone(), visible.iter().map(|e| e.id.clone()).collect::<Vec<_>>());
        button(text, Kind::Normal, move || {
            ids.iter().for_each(|id| page.engine.borrow_mut().set_effect_enabled(id, enabled));
            page.save_game();
            page.version.update(|v| *v += 1);
        })
    };
    line(8.0, vec![search, name_cell(category, 170.0), name_cell(severity, 130.0), toggle_all("Habilitar visibles", true), toggle_all("Deshabilitar visibles", false)])
}

fn effect_row(page: &ChaosPage, engine: &Chaos, effect: &chaos::Effect, is_selected: bool) -> BoxedWidget {
    let id = effect.id.clone();
    let enabled = engine.is_enabled(&id);
    let overrides = engine.level_override(&id);
    let severity = engine.severity_of(&id);
    let severity_text = format!("{}{}", severity_name(&severity), if overrides.get("severity").is_some() { " *" } else { "" });
    let duration = if engine.is_instant(&id) { "al instante".to_string() } else { format!("{} s", engine.severity_seconds(&severity)) };
    let rarity = format!("{}{}", rarity_name(&engine.rarity_of(&id)), if overrides.get("rarity").is_some() { " *" } else { "" });
    let toggle = {
        let (page, id) = (page.clone(), id.clone());
        check_box(enabled, move || {
            page.engine.borrow_mut().set_effect_enabled(&id, !enabled);
            page.save_game();
            page.version.update(|v| *v += 1);
        })
    };
    let pick = {
        let (selection, id) = (page.selected.clone(), id.clone());
        move || {
            selection.update(|set| {
                if !set.remove(&id) {
                    set.insert(id.clone());
                }
            });
        }
    };
    let cell = |text: String, width: f32| name_cell(Box::new(label(text, pal().ink_2, 12.0)), width);
    pick_row(is_selected, toggle, pick, vec![Box::new(label(effect.name.as_str(), pal().ink, 13.0)), spacer(), cell(effect.category.clone(), 140.0), cell(severity_text, 72.0), cell(duration, 70.0), cell(rarity, 70.0)])
}

fn effects_pager(page: &ChaosPage, current: usize, pages: usize) -> BoxedWidget {
    let step = |text: &str, target: usize, active: bool| {
        let index = page.page_index.clone();
        small_button(text, Kind::Ghost, move || {
            if active {
                index.set(target);
            }
        })
    };
    line(8.0, vec![step("Anterior", current.saturating_sub(1), current > 0), Box::new(label(format!("Página {} de {pages}", current + 1), pal().ink_3, 12.0)), step("Siguiente", current + 1, current + 1 < pages)])
}

fn effects_editor(page: &ChaosPage, selected: &BTreeSet<String>) -> BoxedWidget {
    let chosen_text = match selected.len() {
        0 => "Elegí uno o varios efectos con un clic.".to_string(),
        1 => page.engine.borrow().effects.iter().find(|e| selected.contains(&e.id)).map_or(String::new(), |e| e.name.clone()),
        n => format!("{n} efectos elegidos"),
    };
    let mut editor = vec![Box::new(label(chosen_text, pal().ink_2, 13.0)) as BoxedWidget, spacer()];
    if !selected.is_empty() {
        let names: Vec<String> = SEVERITIES.iter().map(|(_, n, _)| n.to_string()).collect();
        let owner = page.clone();
        editor.push(Box::new(label("Gravedad", pal().ink_2, 12.0)));
        editor.push(name_cell(
            select(&names, &page.set_severity, move |i| {
                let ids = owner.selected.peek();
                ids.iter().for_each(|id| owner.engine.borrow_mut().set_effect_level(id, Some(SEVERITIES[i].0), None));
                owner.save_game();
                owner.version.update(|v| *v += 1);
            }),
            110.0,
        ));
        let names: Vec<String> = RARITIES.iter().map(|(_, n, _)| n.to_string()).collect();
        let owner = page.clone();
        editor.push(Box::new(label("Frecuencia", pal().ink_2, 12.0)));
        editor.push(name_cell(
            select(&names, &page.set_rarity, move |i| {
                let ids = owner.selected.peek();
                ids.iter().for_each(|id| owner.engine.borrow_mut().set_effect_level(id, None, Some(RARITIES[i].0)));
                owner.save_game();
                owner.version.update(|v| *v += 1);
            }),
            110.0,
        ));
        let owner = page.clone();
        editor.push(button("Valores por defecto", Kind::Normal, move || {
            let ids = owner.selected.peek();
            ids.iter().for_each(|id| owner.engine.borrow_mut().reset_effect_levels(id));
            owner.save_game();
            owner.version.update(|v| *v += 1);
        }));
    }
    line(8.0, editor)
}

fn fire_selected_row(page: &ChaosPage, id: String) -> BoxedWidget {
    let owner = page.clone();
    line(
        8.0,
        vec![
            spacer(),
            button("Lanzar el elegido ahora", Kind::Primary, move || {
                if owner.engine.borrow().connected {
                    owner.act(|e| {
                        e.fire_by_id(&id);
                    });
                } else {
                    owner.log.update(|list| list.push("×  El juego no está conectado: iniciá el Chaos y abrí el juego.".to_string()));
                }
            }),
        ],
    )
}

pub(super) fn effects_tab(page: &ChaosPage) -> BoxedWidget {
    let _ = page.version.get();
    let categories: Vec<String> = page.engine.borrow().effects.iter().map(|e| e.category.clone()).collect::<BTreeSet<_>>().into_iter().collect();
    let visible = visible_effects(page, &categories);
    let selected = page.selected.get();
    let filters = effects_filters(page, &categories, &visible);
    let pages = visible.len().div_ceil(PAGE_SIZE).max(1);
    let current = page.page_index.get().min(pages - 1);
    let engine = page.engine.borrow();
    let rows: Vec<BoxedWidget> = visible.iter().skip(current * PAGE_SIZE).take(PAGE_SIZE).map(|effect| effect_row(page, &engine, effect, selected.contains(&effect.id))).collect();
    let (on, total) = (engine.enabled_effects().len(), engine.effects.len());
    let game = engine.game_name().to_uppercase();
    drop(engine);
    let mut body = vec![filters];
    body.extend(rows);
    body.push(effects_pager(page, current, pages));
    body.push(effects_editor(page, &selected));
    body.push(note("Tildá los efectos que pueden salir en las votaciones. La gravedad define cuánto dura (se ajusta en Reglas) y la frecuencia, cuántas chances tiene de salir. Los cambios valen desde la próxima ronda."));
    if selected.len() == 1 {
        let id = selected.iter().next().cloned().unwrap_or_default();
        body.push(fire_selected_row(page, id));
    }
    let count = Box::new(label(format!("{on} de {total} habilitados"), pal().ink_3, 12.0)) as BoxedWidget;
    scroll_page(&page.scrolls[2], vec![panel_with(&format!("Efectos del Chaos Mod · {game}"), vec![count], false, body)])
}

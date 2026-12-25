//! Pestaña Reglas del Chaos Mod: duraciones, votación, metaefectos y eventos del stream.

use super::*;

fn event_row(page: &ChaosPage, key: &'static str, name: &'static str) -> BoxedWidget {
    let rule = page.form.values()["events"]["types"][key].clone();
    let action = rule["action"].as_str().unwrap_or("none").to_string();
    let active = EVENT_ACTIONS.iter().position(|(k, _)| *k == action).unwrap_or(0);
    let (input, controller) = page
        .event_inputs
        .borrow_mut()
        .entry(key)
        .or_insert_with(|| (TextController::new(rule["min"].as_i64().unwrap_or(0).to_string()), SelectController::new(active)))
        .clone();
    let names: Vec<String> = EVENT_ACTIONS.iter().map(|(_, n)| n.to_string()).collect();
    let save = move |form: &SectionForm, item: &str, value: Value| {
        let mut events = form.peek()["events"].clone();
        events["types"][key][item] = value;
        form.set("events", events);
    };
    let choose = {
        let form = page.form.clone();
        select(&names, &controller, move |i| save(&form, "action", json!(EVENT_ACTIONS[i].0)))
    };
    let mut cells = vec![name_cell(Box::new(label(name, pal().ink_2, 13.0)), 110.0), choose];
    if !matches!(key, "follow" | "sub") {
        let unit = match key {
            "gift" => "subs",
            "tiktok_gift" => "regalos",
            "bits" => "bits",
            "raid" => "personas",
            "resub" => "meses",
            _ => "",
        };
        let (form, value) = (page.form.clone(), input.clone());
        cells.push(commit_field(&input, "", Dimension::Length(70.0), move || {
            let number = value.value().trim().parse::<i64>().unwrap_or(0).clamp(0, 100_000);
            value.set_value(number.to_string());
            save(&form, "min", json!(number));
        }));
        cells.push(name_cell(Box::new(label(unit, pal().ink_3, 12.0)), 54.0));
    }
    line(10.0, cells)
}

fn duration_panel(form: &SectionForm) -> BoxedWidget {
    let hints = [
        ("suave", "Visuales y graciosos: peatones girando, autos chiquitos, letras raras."),
        ("normal", "Cambian la forma de jugar sin ser un castigo."),
        ("fuerte", "Todos contra vos, controles bloqueados, cámara imposible."),
        ("extremo", "Lo más probable es que mueras: gravedad demente, morir de un golpe."),
    ];
    let mut duration = Vec::new();
    for ((key, name, _), (_, hint)) in SEVERITIES.iter().zip(hints) {
        duration.push(field(name, form.number_in("severity_seconds", key, 5, 600, "s")));
        duration.push(note(hint));
    }
    duration.push(note("La gravedad de cada efecto se cambia en la pestaña Efectos. Los efectos instantáneos (muerte, teletransportes, dinero) no usan la duración."));
    panel("Duración por gravedad", duration)
}

fn vote_panel(form: &SectionForm) -> BoxedWidget {
    panel(
        "Votación",
        vec![
            field("Ganador", form.select("vote_mode", VOTE_MODES)),
            note("Proporcional: una opción con 30 % de los votos tiene 30 % de chances de ganar."),
            field("No repetir durante", form.number("no_repeat_rounds", 0, 20, "rondas")),
            note("La frecuencia de cada efecto (común, raro, muy raro) se cambia en Efectos: un efecto común sale unas 10 veces más que uno muy raro."),
        ],
    )
}

fn meta_panel(form: &SectionForm) -> BoxedWidget {
    let disabled: Vec<String> = form.values()["meta_disabled"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let mut meta = vec![field("Aparecen en", form.number("meta_chance", 0, 100, "% de las rondas"))];
    for (id, name, description) in META_EFFECTS {
        let on = !disabled.iter().any(|d| d == id);
        let (form, list) = (form.clone(), disabled.clone());
        meta.push(check(name, on, move || {
            let mut next: BTreeSet<String> = list.iter().cloned().collect();
            if on {
                next.insert(id.to_string());
            } else {
                next.remove(id);
            }
            form.set("meta_disabled", json!(next));
        }));
        meta.push(note(description));
    }
    meta.push(note("Un metaefecto ocupa una de las tres opciones. Si gana, cambia las reglas de la votación siguiente. Solo funcionan cuando la app cuenta los votos."));
    panel("Metaefectos", meta)
}

fn events_panel(page: &ChaosPage) -> BoxedWidget {
    let mut events = vec![page.form.check_in("Subs, donaciones y raids lanzan caos", "events", "enabled")];
    events.extend(EVENT_TYPES.iter().map(|(key, name)| event_row(page, key, name)));
    events.push(field("Separación", page.form.number_in("events", "gap", 0, 120, "s")));
    events.push(note("Si llegan varios eventos juntos, se lanzan de a uno con esta pausa (como mucho 10 en cola)."));
    events.push(note("Solo funcionan con el Chaos iniciado. «Efecto heavy» elige entre los fuertes y extremos; el fuego rápido espera a la próxima votación. El mínimo de donación es en la moneda en que llega. Las alertas de prueba también cuentan."));
    panel("Eventos del stream", events)
}

pub(super) fn rules_tab(page: &ChaosPage) -> BoxedWidget {
    let form = &page.form;
    let left = vec![duration_panel(form), vote_panel(form), meta_panel(form)];
    scroll_page(&page.scrolls[1], vec![columns(left, vec![events_panel(page)])])
}

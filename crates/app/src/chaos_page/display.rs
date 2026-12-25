//! Pestaña Pantalla del Chaos Mod: overlay para OBS, votación en el juego y archivo del mod.

use super::*;

fn mod_file_status(path: &str, info: Option<&ModConfig>, settings: &Value) -> ((bool, String), bool) {
    let mut can_fix = false;
    let status = match (info, path.is_empty()) {
        (_, true) => (false, "Elegí el archivo para revisarlo y cambiarlo desde acá.".to_string()),
        (None, false) => (false, "× No se encontró el archivo.".to_string()),
        (Some(info), false) => {
            let port = settings["port"].as_i64().unwrap_or(42069);
            let source = settings["vote_source"].as_str().unwrap_or("app");
            let chatroom = info.chatroom_id.unwrap_or(0);
            let mut problems = Vec::new();
            if let Some(file_port) = info.port.filter(|p| *p != port) {
                problems.push(format!("el mod usa el puerto {file_port} y la app el {port}"));
            }
            if chatroom != 0 && source == "app" {
                problems.push(format!("el mod también cuenta los votos de Kick (ChatroomId = {chatroom}), así que se sumarían dos veces en pantalla"));
                can_fix = true;
            }
            if chatroom == 0 && source == "mod" {
                problems.push("el mod no tiene ChatroomId: en modo «El mod» no va a contar votos".to_string());
            }
            if problems.is_empty() { (true, "○ La configuración del mod coincide con la app.".to_string()) } else { (false, format!("△ {}.", problems.join("; "))) }
        }
    };
    (status, can_fix)
}

fn mod_fix_prompt(page: &ChaosPage) -> Vec<BoxedWidget> {
    let (owner, no) = (page.clone(), page.confirm_fix.clone());
    vec![
        paragraph("Se va a poner Kick.ChatroomId = 0 en el archivo. Así el mod deja de contar votos por su cuenta y la app cuenta los de todas las plataformas.", pal().warn_ink, 13.0),
        line(
            8.0,
            vec![
                small_button("Cambiar el archivo", Kind::Danger, move || {
                    if write_mod_values(std::path::Path::new(&owner.mod_path()), &[("ChatroomId", "0".to_string())]) {
                        owner.log.update(|list| list.push("○  ChatroomId del mod puesto en 0. Reiniciá el juego.".to_string()));
                    }
                    owner.confirm_fix.set(false);
                    owner.mod_status.set(None);
                    owner.load_mod_file();
                }),
                small_button("No", Kind::Normal, move || no.set(false)),
            ],
        ),
    ]
}

fn mod_editor_fields(ui: &Ui, page: &ChaosPage, info: &ModConfig) -> Vec<BoxedWidget> {
    let mut fields = Vec::new();
    let status = ui.status.get();
    let mine = status.kick_chatroom_id.clone();
    let (owner, input) = (page.clone(), page.chatroom.clone());
    let own = button("Usar el mío", Kind::Normal, move || match mine.as_ref().map(|v| v.to_string().trim_matches('"').to_string()) {
        Some(id) => input.set_value(id),
        None => owner.mod_status.set(Some((false, "△ Conectá Kick en el MultiChat y probá de nuevo.".to_string()))),
    });
    fields.push(field("ChatroomId", field_line(6.0, vec![text_field(&page.chatroom, "0 = el mod no se conecta a Kick", Dimension::Percent(1.0)), own])));
    fields.push(note("Solo hace falta si «Cuenta los votos» es «El mod». Con «La app», los votos de Kick llegan por el MultiChat, igual que los de las otras plataformas, y acá va 0."));
    let checks = page.mod_checks.get();
    for (key, text) in MOD_DRAWING_KEYS {
        if info.drawing.iter().any(|(k, _)| k == key) {
            let on = checks.get(key).copied().unwrap_or(false);
            let values = page.mod_checks.clone();
            fields.push(check(text, on, move || values.update(|map| {
                map.insert(key.to_string(), !on);
            })));
        }
    }
    let owner = page.clone();
    fields.push(line(
        8.0,
        vec![
            spacer(),
            button("Guardar en el archivo", Kind::Primary, move || {
                let mut values: Vec<(&str, String)> = vec![("ChatroomId", owner.chatroom.value().trim().parse::<i64>().unwrap_or(0).clamp(0, 2_000_000_000).to_string())];
                let checks = owner.mod_checks.peek();
                values.extend(MOD_DRAWING_KEYS.iter().filter(|(k, _)| checks.contains_key(*k)).map(|(k, _)| (*k, checks[*k].to_string())));
                let saved = write_mod_values(std::path::Path::new(&owner.mod_path()), &values);
                owner.mod_status.set(Some(if saved { (true, "○ Guardado. Reiniciá el juego para que lo tome.".to_string()) } else { (false, "× No se pudo guardar el archivo.".to_string()) }));
            }),
        ],
    ));
    fields
}

fn mod_panel(ui: &Ui, page: &ChaosPage) -> BoxedWidget {
    let path = page.mod_path();
    let info = page.read_mod();
    let pick = {
        let mailbox = page.mailbox.clone();
        button("Buscar…", Kind::Normal, move || {
            let mailbox = mailbox.clone();
            std::thread::spawn(move || {
                if let Some(file) = rfd::FileDialog::new().set_title("Elegí TrilogyChaosMod.SA.toml").add_filter("Configuración del Chaos Mod", &["toml"]).pick_file() {
                    mailbox.put(Picked::ModFile(file));
                }
            });
        })
    };
    let shown = if path.is_empty() { "TrilogyChaosMod.SA.toml (carpeta del GTA SA)".to_string() } else { path.clone() };
    let mut body = vec![line(6.0, vec![Box::new(label(shown, pal().ink_2, 12.0)), spacer(), pick])];
    let settings = page.form.values();
    let (status, can_fix) = mod_file_status(&path, info.as_ref(), &settings);
    let status = page.mod_status.get().unwrap_or(status);
    body.push(status_text(status.0, status.1));
    if can_fix {
        let ask = page.confirm_fix.clone();
        body.push(line(8.0, vec![button("Que el mod no cuente votos (ChatroomId = 0)", Kind::Normal, move || ask.set(true))]));
    }
    if page.confirm_fix.get() {
        body.extend(mod_fix_prompt(page));
    }
    if let Some(info) = info {
        body.extend(mod_editor_fields(ui, page, &info));
    }
    body.push(note("El juego lee el archivo al arrancar: reinicialo para ver los cambios. Si usás el overlay, conviene apagar la barra de arriba: el overlay ya muestra el tiempo."));
    panel("Archivo del mod", body)
}

fn rdr2_panel(page: &ChaosPage) -> BoxedWidget {
    let values = page.form.values();
    let dir = values["rdr2"]["game_dir"].as_str().unwrap_or("").to_string();
    let port = values["rdr2"]["port"].as_i64().unwrap_or(9149);
    let assets = page.engine.borrow().assets().to_path_buf();
    let found = check_rdr2(&dir, &assets);
    let pick = {
        let mailbox = page.mailbox.clone();
        button("Buscar…", Kind::Normal, move || {
            let mailbox = mailbox.clone();
            std::thread::spawn(move || {
                if let Some(folder) = rfd::FileDialog::new().set_title("Elegí la carpeta de Red Dead Redemption 2").pick_folder() {
                    mailbox.put(Picked::GameDir(folder));
                }
            });
        })
    };
    let shown = if dir.is_empty() { "Carpeta del juego (donde está RDR2.exe)".to_string() } else { dir.clone() };
    let mut body = vec![line(6.0, vec![Box::new(label(shown, pal().ink_2, 12.0)), spacer(), pick])];
    let status = page.rdr2_status.get().unwrap_or_else(|| {
        if dir.is_empty() {
            return (false, "Elegí la carpeta del juego para revisar la instalación.".to_string());
        }
        let problems = found.problems(port);
        if problems.is_empty() { (true, "○ Script Hook y el mod están instalados y coinciden con la app.".to_string()) } else { (false, format!("△ {}.", problems.join("; "))) }
    });
    body.push(status_text(status.0, status.1));
    let mut actions = vec![spacer()];
    if found.config.is_object() {
        let timer = page.rdr2_timer.get().unwrap_or_else(|| found.config["drawTimer"].as_bool().unwrap_or(true));
        let value = page.rdr2_timer.clone();
        body.push(check("Barra de tiempo arriba de todo", timer, move || value.set(Some(!timer))));
        let (owner, folder) = (page.clone(), dir.clone());
        actions.push(button("Guardar en el archivo", Kind::Normal, move || {
            let saved = write_rdr2_config(&folder, &[("drawTimer", json!(timer))]);
            owner.rdr2_status.set(Some(if saved { (true, "○ Guardado. En el juego, apretá F7 dos veces para que lo lea.".to_string()) } else { (false, "× No se pudo guardar el archivo.".to_string()) }));
        }));
    }
    if found.game_found && has_rdr2_bundle(&assets) {
        let (owner, folder) = (page.clone(), dir.clone());
        actions.push(button(if found.mod_installed { "Actualizar el mod" } else { "Instalar el mod" }, Kind::Primary, move || {
            owner.rdr2_status.set(Some(match install_rdr2(&folder, port, &assets) {
                Ok(()) => (true, "○ Mod instalado. Abrí el juego y cargá una partida.".to_string()),
                Err(e) => (false, format!("× {e}")),
            }));
        }));
    }
    body.push(line(8.0, actions));
    body.push(note("Hace falta Script Hook RDR2: bajalo de dev-c.com/rdr2/scripthookrdr2 y copiá ScriptHookRDR2.dll y dinput8.dll a la carpeta del juego."));
    body.push(note("Al instalar, el mod original queda guardado con «.original». Solo anda en el modo historia. Usá una partida aparte: hay efectos que sacan armas, plata u honor."));
    panel("Mod de Red Dead Redemption 2", body)
}

fn overlay_panel(ui: &Ui, page: &ChaosPage) -> BoxedWidget {
    let form = &page.form;
    let owner = page.clone();
    let demo = button("Probar con una ronda de ejemplo", Kind::Normal, move || {
        let sample = owner.engine.borrow_mut().demo_overlay();
        if let Some((state, effect)) = sample {
            let _ = owner.net.send(NetCommand::OverlayState("chaos_state", state));
            let _ = owner.net.send(NetCommand::OverlayEvent("chaos_effect", effect));
        }
        owner.sync();
    });
    let mut look = vec![
        field("Estilo", form.choice_in("overlay", "style", STYLES)),
        field("Barra", form.choice_in("overlay", "position", BARS)),
        form.check_in("Avisar cada efecto que sale (con su gravedad y quién lo pidió)", "overlay", "show_effects"),
        note("Fuente de navegador de pantalla completa (1920×1080): una barra centrada con las tres opciones, su número, gravedad y votos, y el tiempo. Si la votación también se ve en el juego, ponelas en lugares distintos."),
        line(8.0, vec![demo]),
    ];
    if let Ok(settings) = &ui.settings {
        look.insert(0, settings_page::obs_link_panel(settings, "chaos"));
    }
    panel("Overlay para OBS", look)
}

fn game_voting_panel(page: &ChaosPage) -> BoxedWidget {
    let on = page.form.values()["game_voting"].as_bool().unwrap_or(true);
    let owner = page.clone();
    panel(
        "En el juego",
        vec![
            check("Mostrar la votación en el juego", on, move || {
                owner.form.set("game_voting", json!(!on));
                owner.act(Chaos::refresh_game_voting);
            }),
            note("Para verla mientras jugás. Se aplica al momento. Si la ronda tiene votos ocultos, en el juego aparece «?%» hasta que cierra la votación. La lista de efectos activos la dibuja siempre el mod."),
        ],
    )
}

pub(super) fn display_tab(ui: &Ui, page: &ChaosPage) -> BoxedWidget {
    let extra = if page.engine.borrow().game == "sa" { mod_panel(ui, page) } else { rdr2_panel(page) };
    scroll_page(&page.scrolls[3], vec![columns(vec![overlay_panel(ui, page)], vec![game_voting_panel(page), extra])])
}

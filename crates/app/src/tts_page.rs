//! Texto a voz: voces, configuración de cada una, diccionario, cola, reglas y lectura de alertas, con la
//! misma estructura que `app/tts_ui.py`. Los campos de texto se guardan al salir de ellos o con Enter.

use crate::kit::*;
use crate::pages::{console, fixed_page, log_line, scroll_page, stack};
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::{Dimension, Size as LayoutSize, Style};
use creamui_core::BoxedWidget;
use creamui_reactive::Signal;
use creamui_widgets::{ScrollView, SelectController, TextController};
use hub::tts::{
    clean_setting, clean_voice_command, parse_replacements, replacements_text, short_voice_name, split_list, NEURAL_PREFIX, ONLINE_PREFIX,
};
use hub::tts_service::{TtsCommand, TtsControl, TtsState, VoiceEdit};
use hub::Platform;
use serde_json::{json, Value};

/// Desde este ancho de ventana los paneles van en dos columnas.
const WIDE_WINDOW: f32 = 1500.0;
const LABEL_WIDTH: f32 = 170.0;
const TEST_TEXT: &str = "Hola, esto es una prueba de voz.";

const NUMBERS: [(&str, &str, &str); 4] = [
    ("max_length", "Largo máximo", "caracteres"),
    ("cooldown", "Cooldown por usuario", "s"),
    ("max_queue", "Máximo en cola", "mensajes"),
    ("max_per_user", "Máx. por usuario", "mensajes"),
];
const TEMPLATES: [(&str, &str); 8] = [
    ("follow", "Follow"),
    ("sub", "Sub"),
    ("resub", "Resub"),
    ("gift", "Regalo"),
    ("bits", "Bits"),
    ("donation", "Donación"),
    ("raid", "Raid"),
    ("other", "Otros"),
];
const PERMISSIONS: [(&str, &str); 3] = [("all", "Todos"), ("subs", "Solo subs, VIPs y mods"), ("mods", "Solo mods")];

/// Los valores viejos que puede traer un archivo de ajustes, como en `_tts_rules_panel`.
fn permission_index(permission: &str) -> usize {
    match permission {
        "mods" | "solo mods" => 2,
        "subs" | "subs_vips_mods" | "solo subs+vips+mods" | "sub_vip_mod" => 1,
        _ => 0,
    }
}

fn number_text(value: &Value) -> String {
    value.as_i64().map_or_else(|| value.as_str().unwrap_or("").to_string(), |n| n.to_string())
}

fn joined(value: &Value) -> String {
    value.as_array().map(|items| items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

/// Lo que se está editando. Vive mientras dure la ventana, como los controles de texto.
#[derive(Clone)]
pub struct TtsForm {
    editing: Signal<Option<String>>,
    command: TextController,
    volume: Signal<i64>,
    rate: Signal<i64>,
    test_text: TextController,
    dictionary: TextController,
    dictionary_status: Signal<Option<(bool, String)>>,
    default_command: TextController,
    kick_reward: TextController,
    banned_words: TextController,
    blocked_users: TextController,
    mod_prefix: TextController,
    numbers: Vec<TextController>,
    templates: Vec<TextController>,
    default_voice: SelectController,
    output: SelectController,
    permission: SelectController,
}

impl TtsForm {
    pub fn new(settings: &Value) -> Self {
        let text = |key: &str| TextController::new(settings[key].as_str().unwrap_or(""));
        TtsForm {
            editing: Signal::new(None),
            command: TextController::default(),
            volume: Signal::new(100),
            rate: Signal::new(0),
            test_text: TextController::new(TEST_TEXT),
            dictionary: TextController::new(replacements_text(&settings["replacements"])),
            dictionary_status: Signal::new(None),
            default_command: text("default_command"),
            kick_reward: text("kick_reward"),
            banned_words: TextController::new(joined(&settings["banned_words"])),
            blocked_users: TextController::new(joined(&settings["blocked_users"])),
            mod_prefix: text("mod_prefix"),
            numbers: NUMBERS.iter().map(|(key, ..)| TextController::new(number_text(&settings[*key]))).collect(),
            templates: TEMPLATES
                .iter()
                .map(|(key, _)| TextController::new(settings["alert_templates"][*key].as_str().unwrap_or("")))
                .collect(),
            default_voice: SelectController::new(0),
            output: SelectController::new(0),
            permission: SelectController::new(permission_index(settings["permission"].as_str().unwrap_or("all"))),
        }
    }

    /// Las voces y las salidas llegan después de abrir la ventana.
    pub fn sync(&self, state: &TtsState) {
        let voice = state.settings["default_voice"].as_str().unwrap_or("");
        let voice = state.voice_names.iter().position(|name| name == voice).unwrap_or(0);
        if self.default_voice.peek_selected() != voice {
            self.default_voice.select(voice);
        }
        let output = state.settings["output"].as_str().unwrap_or("");
        let output = state.outputs.iter().position(|name| name == output).map_or(0, |i| i + 1);
        if self.output.peek_selected() != output {
            self.output.select(output);
        }
    }

    fn edit(&self, name: &str, settings: &Value) {
        let voice = &settings["voices"][name];
        self.command.set_value(voice["command"].as_str().unwrap_or(""));
        self.volume.set(voice["volume"].as_i64().unwrap_or(100));
        self.rate.set(voice["rate"].as_i64().unwrap_or(0));
        self.editing.set(Some(name.to_string()));
    }
}

fn set(control: &TtsControl, key: &str, value: Value) {
    control.send(TtsCommand::Set(key.to_string(), value));
}

fn row(name: &str, field: BoxedWidget) -> BoxedWidget {
    form_row(Box::new(label(name, pal().ink_2, 13.0)), LABEL_WIDTH, field)
}

/// Campo de texto que guarda su valor en un ajuste si cambió.
fn saved_field(ui: &Ui, input: &TextController, key: &'static str, hint: &str, read: fn(&str) -> Value) -> BoxedWidget {
    let (control, value, current) = (ui.tts_control.clone(), input.clone(), ui.tts.get().settings[key].clone());
    commit_field(input, hint, Dimension::Percent(1.0), move || {
        let next = read(&value.value());
        if next != current {
            set(&control, key, next);
        }
    })
}

fn line_field(ui: &Ui, input: &TextController, key: &'static str, hint: &str) -> BoxedWidget {
    saved_field(ui, input, key, hint, |text| json!(text.trim()))
}

fn list_field(ui: &Ui, input: &TextController, key: &'static str, hint: &str) -> BoxedWidget {
    saved_field(ui, input, key, hint, |text| json!(split_list(text)))
}

/// Número con su unidad: se ajusta al rango y, si no es un número, vuelve al valor guardado.
fn number_field(ui: &Ui, input: &TextController, key: &'static str, unit: &str) -> BoxedWidget {
    let (control, value, current) = (ui.tts_control.clone(), input.clone(), ui.tts.get().settings[key].clone());
    let field = commit_field(input, "", Dimension::Length(84.0), move || {
        let parsed = value.value().trim().parse::<i64>().ok().and_then(|n| clean_setting(key, &json!(n)));
        let Some(next) = parsed else {
            value.set_value(number_text(&current));
            return;
        };
        value.set_value(number_text(&next));
        if next != current {
            set(&control, key, next);
        }
    });
    field_line(8.0, vec![field, Box::new(label(unit, pal().ink_3, 12.0))])
}

fn voice_kind(name: &str) -> &'static str {
    if name.starts_with(NEURAL_PREFIX) {
        "Neuronal"
    } else if name.starts_with(ONLINE_PREFIX) {
        "En línea"
    } else {
        "Windows"
    }
}

fn voices_panel(ui: &Ui, state: &TtsState) -> BoxedWidget {
    let editing = ui.tts_form.editing.get();
    let rows: Vec<BoxedWidget> = state
        .voice_names
        .iter()
        .map(|name| {
            let voice = &state.settings["voices"][name.as_str()];
            let enabled = voice["enabled"].as_bool().unwrap_or(true);
            let (control, toggled) = (ui.tts_control.clone(), name.clone());
            let tick = check_box(enabled, move || {
                control.send(TtsCommand::SetVoice(toggled.clone(), VoiceEdit { enabled: Some(!enabled), ..Default::default() }));
            });
            let (form, picked, settings) = (ui.tts_form.clone(), name.clone(), state.settings.clone());
            let title = format!("{} — {}", short_voice_name(name), voice["command"].as_str().unwrap_or(""));
            pick_row(
                editing.as_deref() == Some(name),
                tick,
                move || form.edit(&picked, &settings),
                vec![Box::new(label(title, pal().ink, 13.0)), spacer(), Box::new(label(voice_kind(name), pal().ink_3, 12.0))],
            )
        })
        .collect();
    let list = if rows.is_empty() { vec![text("Buscando voces instaladas…", pal().ink, 13.0, 30.0)] } else { rows };
    let style = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) }, ..Default::default() };
    let content = Box::new(ScrollView::controlled(style, ui.scrolls[4].clone()).with_children(list));
    panel("Voces disponibles", vec![list_box(150.0, content), note("Tildá las voces que se pueden usar desde el chat y elegí una para editarla.")])
}

fn voice_panel(ui: &Ui) -> BoxedWidget {
    let form = &ui.tts_form;
    let Some(name) = form.editing.get() else {
        return panel("Configuración de voz", vec![paragraph("Elegí una voz de la lista.", pal().ink_2, 13.0)]);
    };
    let send = {
        let (control, name) = (ui.tts_control.clone(), name.clone());
        move |edit: VoiceEdit| control.send(TtsCommand::SetVoice(name.clone(), edit))
    };
    let command = {
        let (send, input) = (send.clone(), form.command.clone());
        commit_field(&form.command, "", Dimension::Percent(1.0), move || {
            let clean = clean_voice_command(&input.value());
            input.set_value(clean.clone());
            send(VoiceEdit { command: Some(clean), ..Default::default() });
        })
    };
    let volume = {
        let (send, value) = (send.clone(), form.volume.clone());
        slider(value.get() as f32 / 100.0, move |v| {
            let next = (v * 100.0).round() as i64;
            if next != value.peek() {
                value.set(next);
                send(VoiceEdit { volume: Some(next), ..Default::default() });
            }
        })
    };
    let rate = {
        let value = form.rate.clone();
        slider((value.get() + 10) as f32 / 20.0, move |v| {
            let next = (v * 20.0).round() as i64 - 10;
            if next != value.peek() {
                value.set(next);
                send(VoiceEdit { rate: Some(next), ..Default::default() });
            }
        })
    };
    let amount = |value: i64| name_cell(Box::new(label(value.to_string(), pal().ink_2, 13.0)), 30.0);
    let test = {
        let (control, input, voice) = (ui.tts_control.clone(), form.test_text.clone(), name.clone());
        move || {
            let phrase = input.value();
            if !phrase.trim().is_empty() {
                control.send(TtsCommand::TestVoice(voice.clone(), phrase.trim().to_string()));
            }
        }
    };
    panel(
        "Configuración de voz",
        vec![
            paragraph(format!("Editando: {name}"), pal().ink_2, 13.0),
            row("Comando de chat", command),
            row("Volumen", field_line(8.0, vec![volume, amount(form.volume.get())])),
            row("Velocidad", field_line(8.0, vec![rate, amount(form.rate.get())])),
            row("Texto de prueba", text_field(&form.test_text, "", Dimension::Percent(1.0))),
            line(8.0, vec![spacer(), button("Probar voz", Kind::Primary, test)]),
        ],
    )
}

fn dictionary_panel(ui: &Ui) -> BoxedWidget {
    let form = ui.tts_form.clone();
    let control = ui.tts_control.clone();
    let save = move || {
        let replacements = parse_replacements(&form.dictionary.value());
        let count = replacements.as_object().map_or(0, |map| map.len());
        form.dictionary.set_value(replacements_text(&replacements));
        set(&control, "replacements", replacements);
        form.dictionary_status.set(Some((true, format!("○ Diccionario guardado: {count} reemplazos."))));
    };
    let mut body = vec![
        paragraph("Un reemplazo por línea, con el formato origen=reemplazo.", pal().ink_2, 13.0),
        text_area(&ui.tts_form.dictionary, "xd=jajá\ngg=gé gé", 96.0),
        line(8.0, vec![spacer(), button("Guardar diccionario", Kind::Normal, save)]),
    ];
    body.extend(ui.tts_form.dictionary_status.get().map(|(ok, content)| status_text(ok, content)));
    panel("Diccionario de pronunciación", body)
}

fn queue_panel(ui: &Ui, state: &TtsState) -> BoxedWidget {
    let reading = match &state.now {
        Some(now) => now_playing("Leyendo", now, true),
        None => now_playing("En silencio", "Nada en lectura", false),
    };
    let selected = ui.tts_selected.get().filter(|i| *i < state.queue.len());
    let rows: Vec<BoxedWidget> = state
        .queue
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let select = ui.tts_selected.clone();
            list_row(selected == Some(index), move || select.set(Some(index)), vec![paragraph(format!("{}. {item}", index + 1), pal().ink, 12.0)])
        })
        .collect();
    let style = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) }, ..Default::default() };
    let queue = Box::new(ScrollView::controlled(style, ui.scrolls[5].clone()).with_children(rows));
    let send = |command: TtsCommand| {
        let control = ui.tts_control.clone();
        move || control.send(command.clone())
    };
    let remove = {
        let (control, select) = (ui.tts_control.clone(), ui.tts_selected.clone());
        move || {
            if let Some(index) = select.get() {
                control.send(TtsCommand::Remove(index));
                select.set(None);
            }
        }
    };
    panel(
        "Cola de mensajes",
        vec![
            reading,
            list_box(150.0, queue),
            line(
                8.0,
                vec![
                    button("Omitir actual", Kind::Normal, send(TtsCommand::Skip)),
                    button("Quitar", Kind::Normal, remove),
                    button("Vaciar", Kind::Danger, send(TtsCommand::Clear)),
                    button(if state.paused { "Reanudar" } else { "Pausar" }, Kind::Normal, send(TtsCommand::TogglePause)),
                ],
            ),
        ],
    )
}

fn setting_check(ui: &Ui, state: &TtsState, name: &str, key: &'static str) -> BoxedWidget {
    let checked = state.settings[key].as_bool().unwrap_or(false);
    let control = ui.tts_control.clone();
    check(name, checked, move || set(&control, key, json!(!checked)))
}

fn rules_panel(ui: &Ui, state: &TtsState) -> BoxedWidget {
    let form = &ui.tts_form;
    let voices: Vec<String> = state.voices.clone();
    let default_voice = {
        let (control, names) = (ui.tts_control.clone(), state.voice_names.clone());
        select(&voices, &form.default_voice, move |i| {
            if let Some(name) = names.get(i) {
                set(&control, "default_voice", json!(name));
            }
        })
    };
    let mut outputs = vec!["Predeterminada de Windows".to_string()];
    outputs.extend(state.outputs.iter().cloned());
    let output = {
        let (control, names) = (ui.tts_control.clone(), state.outputs.clone());
        select(&outputs, &form.output, move |i| {
            set(&control, "output", json!(i.checked_sub(1).and_then(|i| names.get(i)).map_or("", String::as_str)));
        })
    };
    let permissions: Vec<String> = PERMISSIONS.iter().map(|(_, name)| name.to_string()).collect();
    let permission = {
        let control = ui.tts_control.clone();
        select(&permissions, &form.permission, move |i| set(&control, "permission", json!(PERMISSIONS[i].0)))
    };
    let mut body = vec![
        line(
            24.0,
            vec![setting_check(ui, state, "TTS activado", "enabled"), setting_check(ui, state, "Leer el nombre de usuario", "read_username")],
        ),
        row("Comando general", line_field(ui, &form.default_command, "default_command", "")),
        row("Voz por defecto", default_voice),
        row("Salida de audio", output),
        row("Quién puede usarlo", permission),
    ];
    body.extend(NUMBERS.iter().zip(&form.numbers).map(|((key, name, unit), input)| row(name, number_field(ui, input, key, unit))));
    let platforms: Vec<BoxedWidget> = Platform::ALL
        .iter()
        .map(|platform| {
            let key = platform.key();
            let current = state.settings["platforms"].clone();
            let checked = current[key].as_bool().unwrap_or(true);
            let control = ui.tts_control.clone();
            check(platform.label(), checked, move || {
                let mut next = current.clone();
                next[key] = json!(!checked);
                set(&control, "platforms", next);
            })
        })
        .collect();
    body.push(row("Plataformas", field_line(14.0, platforms)));
    body.push(row("Canje de Kick", line_field(ui, &form.kick_reward, "kick_reward", "Título exacto del canje (vacío = desactivado)")));
    body.push(row("Palabras prohibidas", list_field(ui, &form.banned_words, "banned_words", "separadas por coma")));
    body.push(row("Usuarios bloqueados", list_field(ui, &form.blocked_users, "blocked_users", "separados por coma")));
    body.push(row("Prefijo de comandos mods", line_field(ui, &form.mod_prefix, "mod_prefix", "ej.: !tts")));
    panel("Reglas", body)
}

fn alerts_panel(ui: &Ui, state: &TtsState) -> BoxedWidget {
    let mut body = vec![
        setting_check(ui, state, "Leer las alertas del stream en voz alta", "read_alerts"),
        paragraph("Plantillas por tipo de evento. Variables: {user}, {amount}, {platform}.", pal().ink_2, 13.0),
    ];
    body.extend(TEMPLATES.iter().zip(&ui.tts_form.templates).map(|((key, name), input)| {
        let (control, value, current) = (ui.tts_control.clone(), input.clone(), state.settings["alert_templates"].clone());
        let key = *key;
        row(
            name,
            commit_field(input, "", Dimension::Percent(1.0), move || {
                let next = value.value().trim().to_string();
                if current[key].as_str() != Some(next.as_str()) {
                    let mut templates = current.clone();
                    templates[key] = json!(next);
                    set(&control, "alert_templates", templates);
                }
            }),
        )
    }));
    panel("Lectura de alertas", body)
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let state = ui.tts.get();
    let select_tab = ui.tts_tab.clone();
    let tabs = index_tabs(&["Panel", "Registro"], ui.tts_tab.get(), move |i| select_tab.set(i));
    let body = match ui.tts_tab.get() {
        0 => {
            let mut left = vec![voices_panel(ui, &state), voice_panel(ui)];
            left.extend(crate::voices_page::panels(ui, &state));
            left.push(dictionary_panel(ui));
            let right = vec![queue_panel(ui, &state), rules_panel(ui, &state), alerts_panel(ui, &state)];
            let content = if ui.width.get() >= WIDE_WINDOW { vec![columns(left, right)] } else { left.into_iter().chain(right).collect() };
            scroll_page(&ui.scrolls[2], content)
        }
        _ => {
            let rows: Vec<BoxedWidget> = ui.tts_log.get().iter().map(|l| log_line(l)).collect();
            let log = ui.tts_log.clone();
            let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
            fixed_page(vec![panel_with("Registro en vivo", vec![clear], true, vec![console(rows, &ui.tts_log_scroll, None)])])
        }
    };
    stack(vec![tabs, body])
}

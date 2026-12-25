//! Comandos propios del chat y mensajes automáticos. Contestan por la cuenta de Kick de Moderación.

use crate::kit::*;
use crate::pages::{console, log_line, scroll_page, stack};
use crate::section_form::{field, Choices, SectionForm};
use crate::settings_page::NetCommand;
use crate::theme::*;
use crate::points_page::PointsPage;
use crate::Ui;
use creamui_core::layout::Dimension;
use creamui_core::BoxedWidget;
use creamui_reactive::Signal;
use crate::smooth::SmoothScroll;
use creamui_widgets::{AutoScrollController, TextController};
use hub::commands::{default_settings, make_command, Draft, make_timer, Commands, Lookup, MAX_COMMANDS, MAX_TIMERS, SECTION, VARIABLES};
use hub::config::Config;
use hub::kick_account::AccountOrder;
use hub::summary::{local_time, now_secs};
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const WHO: Choices = &[("all", "Todos"), ("subs", "Subs, VIPs y mods"), ("mods", "Solo mods")];
const MAX_LOG: usize = 300;
const NEW: &str = "__nuevo";

type Status = Signal<Option<(bool, String)>>;

#[derive(Clone)]
pub struct CommandsPage {
    pub engine: Rc<RefCell<Commands>>,
    config: Arc<Config>,
    form: SectionForm,
    net: UnboundedSender<NetCommand>,
    tab: Signal<usize>,
    scrolls: [SmoothScroll; 2],
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    // Editor de comandos
    selected: Signal<Option<String>>,
    name: TextController,
    aliases: TextController,
    reply: TextController,
    cooldown: TextController,
    user_cooldown: TextController,
    who: Signal<usize>,
    enabled: Signal<bool>,
    status: Status,
    /// Se tocó «Borrar» y falta confirmar.
    confirm: Signal<bool>,
    // Editor de automáticos
    timer_selected: Signal<Option<String>>,
    timer_text: TextController,
    timer_every: TextController,
    timer_enabled: Signal<bool>,
    timer_status: Status,
}

fn new_id(prefix: &str) -> String {
    format!("{prefix}{}", (now_secs() * 1000.0) as u64)
}

/// Los segundos escritos; vacío es sin espera.
fn seconds(field: &TextController) -> Option<i64> {
    let value = field.value();
    let value = value.trim();
    if value.is_empty() {
        Some(0)
    } else {
        value.parse().ok()
    }
}

/// Borrar en dos pasos: el botón pide confirmar en el mismo lugar.
fn delete_buttons(confirm: &Signal<bool>, remove: impl Fn() + 'static) -> Vec<BoxedWidget> {
    let ask = confirm.clone();
    if !confirm.get() {
        return vec![button("Borrar", Kind::Danger, move || ask.set(true))];
    }
    let done = confirm.clone();
    let yes = button("Sí, borrar", Kind::Danger, move || {
        done.set(false);
        remove();
    });
    vec![yes, button("No", Kind::Normal, move || ask.set(false))]
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() > max {
        format!("{}…", text.chars().take(max).collect::<String>())
    } else {
        text.to_string()
    }
}

impl CommandsPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let engine = Rc::new(RefCell::new(Commands::new(config.section(SECTION, &default_settings()))));
        let shared = engine.clone();
        let form = SectionForm::new(config.clone(), SECTION, &default_settings(), move |values| shared.borrow_mut().settings = values.clone());
        CommandsPage {
            engine,
            config,
            form,
            net,
            tab: Signal::new(0),
            scrolls: std::array::from_fn(|_| SmoothScroll::default()),
            log: Signal::new(Vec::new()),
            log_scroll: AutoScrollController::new(),
            selected: Signal::new(None),
            name: TextController::default(),
            aliases: TextController::default(),
            reply: TextController::default(),
            cooldown: TextController::new("10"),
            user_cooldown: TextController::new("0"),
            who: Signal::new(0),
            enabled: Signal::new(true),
            status: Signal::new(None),
            confirm: Signal::new(false),
            timer_selected: Signal::new(None),
            timer_text: TextController::default(),
            timer_every: TextController::new("15"),
            timer_enabled: Signal::new(true),
            timer_status: Signal::new(None),
        }
    }

    pub fn tick(&self) {
        self.engine.borrow_mut().tick(now_secs());
    }

    /// Después de cada lote: manda las respuestas, guarda los contadores y anota la actividad.
    pub fn sync(&self) {
        let mut engine = self.engine.borrow_mut();
        let says = engine.take_says();
        let counts = engine.take_counts();
        let logs = engine.take_logs();
        drop(engine);
        for text in says {
            let _ = self.net.send(NetCommand::KickAccount(AccountOrder::Say(text)));
        }
        if let Some(counts) = counts {
            self.form.set("counts", counts);
        }
        if !logs.is_empty() {
            let time = local_time(now_secs(), "%H:%M:%S");
            self.log.update(|list| {
                list.extend(logs.into_iter().map(|l| format!("[{time}] {l}")));
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
    }

    pub fn badge(&self, writer: bool) -> (Light, &'static str) {
        let engine = self.engine.borrow();
        if !engine.enabled() {
            (Light::Idle, "Apagado")
        } else if !writer {
            (Light::Warn, "Sin cuenta")
        } else if engine.commands().is_empty() && engine.timers().is_empty() {
            (Light::Idle, "Sin comandos")
        } else {
            (Light::Ok, "Activo")
        }
    }

    fn open(&self, command: Option<&Value>) {
        let empty = json!({});
        let c = command.unwrap_or(&empty);
        self.confirm.set(false);
        self.selected.set(Some(c["id"].as_str().unwrap_or(NEW).to_string()));
        self.name.set_value(c["name"].as_str().unwrap_or("").to_string());
        self.aliases.set_value(c["aliases"].as_str().unwrap_or("").to_string());
        self.reply.set_value(c["reply"].as_str().unwrap_or("").to_string());
        self.cooldown.set_value(c["cooldown"].as_i64().unwrap_or(10).to_string());
        self.user_cooldown.set_value(c["user_cooldown"].as_i64().unwrap_or(0).to_string());
        self.who.set(WHO.iter().position(|(k, _)| Some(*k) == c["who"].as_str()).unwrap_or(0));
        self.enabled.set(c["enabled"].as_bool().unwrap_or(true));
        self.status.set(None);
    }

    fn save(&self) {
        let Some(id) = self.selected.peek() else { return };
        let id = if id == NEW { new_id("c") } else { id };
        let (Some(cooldown), Some(user_cooldown)) = (seconds(&self.cooldown), seconds(&self.user_cooldown)) else {
            return self.status.set(Some((false, "× Las esperas van en segundos, solo el número.".to_string())));
        };
        let (name, aliases, reply) = (self.name.value(), self.aliases.value(), self.reply.value());
        let draft = Draft { name: &name, aliases: &aliases, reply: &reply, who: WHO[self.who.peek().min(WHO.len() - 1)].0, cooldown, user_cooldown, enabled: self.enabled.peek() };
        let made = make_command(&id, &draft);
        let command = match made {
            Ok(c) => c,
            Err(e) => return self.status.set(Some((false, format!("× {e}")))),
        };
        let mut list = self.engine.borrow().commands();
        // Que dos comandos no respondan a la misma palabra
        let mine = hub::commands::triggers(&command);
        if let Some(other) = list.iter().find(|c| c["id"] != id.as_str() && hub::commands::triggers(c).iter().any(|t| mine.contains(t))) {
            return self.status.set(Some((false, format!("× {} ya responde a esa palabra.", other["name"].as_str().unwrap_or("Otro comando")))));
        }
        let listing = hub::commands::clean_name(self.engine.borrow().settings["list_command"].as_str().unwrap_or(""));
        if !listing.is_empty() && mine.contains(&listing) {
            return self.status.set(Some((false, format!("× {listing} ya muestra la lista de comandos."))));
        }
        match list.iter().position(|c| c["id"] == id.as_str()) {
            Some(i) => list[i] = command.clone(),
            None if list.len() >= MAX_COMMANDS => return self.status.set(Some((false, format!("× Hasta {MAX_COMMANDS} comandos.")))),
            None => list.push(command.clone()),
        }
        if !self.form.try_set("commands", json!(list)) {
            return self.status.set(Some((false, "× No se pudo guardar.".to_string())));
        }
        self.open(Some(&command));
        self.status.set(Some((true, "○ Guardado.".to_string())));
    }

    fn remove(&self) {
        let Some(id) = self.selected.peek() else { return };
        let list: Vec<Value> = self.engine.borrow().commands().into_iter().filter(|c| c["id"] != id.as_str()).collect();
        self.form.set("commands", json!(list));
        self.selected.set(None);
    }

    fn open_timer(&self, timer: Option<&Value>) {
        let empty = json!({});
        let t = timer.unwrap_or(&empty);
        self.confirm.set(false);
        self.timer_selected.set(Some(t["id"].as_str().unwrap_or(NEW).to_string()));
        self.timer_text.set_value(t["text"].as_str().unwrap_or("").to_string());
        self.timer_every.set_value(t["every"].as_i64().unwrap_or(15).to_string());
        self.timer_enabled.set(t["enabled"].as_bool().unwrap_or(true));
        self.timer_status.set(None);
    }

    fn save_timer(&self) {
        let Some(id) = self.timer_selected.peek() else { return };
        let id = if id == NEW { new_id("t") } else { id };
        let Ok(every) = self.timer_every.value().trim().parse::<i64>() else {
            return self.timer_status.set(Some((false, "× «Cada» va en minutos, solo el número.".to_string())));
        };
        let timer = match make_timer(&id, &self.timer_text.value(), every, self.timer_enabled.peek()) {
            Ok(t) => t,
            Err(e) => return self.timer_status.set(Some((false, format!("× {e}")))),
        };
        let mut list = self.engine.borrow().timers();
        match list.iter().position(|t| t["id"] == id.as_str()) {
            Some(i) => list[i] = timer.clone(),
            None if list.len() >= MAX_TIMERS => return self.timer_status.set(Some((false, format!("× Hasta {MAX_TIMERS} mensajes.")))),
            None => list.push(timer.clone()),
        }
        if !self.form.try_set("timers", json!(list)) {
            return self.timer_status.set(Some((false, "× No se pudo guardar.".to_string())));
        }
        self.open_timer(Some(&timer));
        self.timer_status.set(Some((true, "○ Guardado.".to_string())));
    }

    fn remove_timer(&self) {
        let Some(id) = self.timer_selected.peek() else { return };
        let list: Vec<Value> = self.engine.borrow().timers().into_iter().filter(|t| t["id"] != id.as_str()).collect();
        self.form.set("timers", json!(list));
        self.timer_selected.set(None);
    }
}

/// Lo que las respuestas toman de otras herramientas: el canal, la canción y los puntos.
#[derive(Clone)]
struct Sources {
    config: Arc<Config>,
    song: Option<String>,
    points: Option<PointsPage>,
}

impl Sources {
    fn of(ui: &Ui, config: &Arc<Config>) -> Self {
        let song = ui.nowplaying.as_ref().and_then(|p| p.engine.borrow().track.as_ref().map(|t| if t.artist.is_empty() { t.title.clone() } else { format!("{} - {}", t.title, t.artist) }));
        Sources { config: config.clone(), song, points: ui.points.clone() }
    }

    fn run<R>(&self, f: impl FnOnce(&Lookup) -> R) -> R {
        let points = |platform: &str, user: &str| -> Option<String> {
            let engine = self.points.as_ref()?.points.borrow();
            engine.enabled().then(|| format!("{} {}", engine.balance(platform, user), engine.unit()))
        };
        f(&Lookup { channel: self.config.kick_username(), song: self.song.clone(), points: Some(&points) })
    }
}

/// Cada mensaje del chat.
pub fn feed_chat(ui: &Ui, message: &ChatMessage) {
    if let Some(page) = &ui.commands {
        Sources::of(ui, &page.config).run(|lookup| page.engine.borrow_mut().handle_chat(message, now_secs(), lookup));
    }
}

/// El contador del comando abierto, para que «Probar» muestre el número de verdad.
fn id_for_test(page: &CommandsPage) -> String {
    page.selected.peek().unwrap_or_default()
}

fn status_of(status: &Status) -> Option<BoxedWidget> {
    status.get().map(|(ok, content)| status_text(ok, content))
}

fn account_line(ui: &Ui) -> BoxedWidget {
    let _ = ui.status.get();
    if ui.watching_foreign_kick() {
        return status_text(false, "△ Estás mirando el chat de otro canal: comandos, puntos y moderación quedan en pausa en Kick.");
    }
    match ui.chatmod.as_ref().map(|p| p.account()) {
        Some(state) if state.own_connected => status_text(true, format!("○ Contesta como {}.", if state.own_name.is_empty() { "tu cuenta" } else { &state.own_name })),
        Some(state) if state.relay_connected => status_text(true, format!("○ Contesta como {}.", state.relay_name)),
        _ => status_text(false, "△ Falta conectar una cuenta de Kick en Chat → Escribir y moderar: sin ella los comandos no pueden contestar."),
    }
}

fn commands_tab(ui: &Ui, page: &CommandsPage) -> BoxedWidget {
    let selected = page.selected.get();
    let list = page.engine.borrow().commands();
    let counts = page.engine.borrow().settings["counts"].clone();
    let mut rows: Vec<BoxedWidget> = list
        .iter()
        .map(|c| {
            let id = c["id"].as_str().unwrap_or("").to_string();
            let mark = if c["enabled"].as_bool().unwrap_or(true) { "○" } else { "×" };
            let used = counts[&id].as_i64().filter(|n| *n > 0).map(|n| format!("  ·  {n} usos")).unwrap_or_default();
            let text = format!("{mark} {}  —  {}{used}", c["name"].as_str().unwrap_or(""), short(c["reply"].as_str().unwrap_or(""), 60));
            let (owner, command) = (page.clone(), c.clone());
            list_row(selected.as_deref() == Some(id.as_str()), move || owner.open(Some(&command)), vec![Box::new(label(text, pal().ink, 13.0))])
        })
        .collect();
    if rows.is_empty() {
        rows.push(paragraph("Todavía no hay comandos. Creá el primero, por ejemplo !redes.", pal().ink_2, 13.0));
    }
    let add = page.clone();
    let list_panel = panel_with("Comandos", vec![small_button("Nuevo comando", Kind::Primary, move || add.open(None))], false, rows);

    let form = &page.form;
    let options = panel(
        "Cómo contesta",
        vec![
            form.check("Comandos activados", "enabled"),
            account_line(ui),
            field("Lista de comandos", form.text("list_command", "!comandos")),
            form.check("Contestar también a Twitch, TikTok y YouTube", "all_platforms"),
            note("Esas respuestas salen en el chat de Kick: la app solo puede escribir ahí. Los mods y el streamer no esperan. Para que contesten con otro nombre, conectá en Moderación una cuenta aparte de Kick (por ejemplo «TuCanalBot») y hacela moderadora de tu canal."),
        ],
    );

    let mut right = vec![editor(ui, page)];
    let rows = page.log.get().iter().map(|l| log_line(l)).collect();
    let log = page.log.clone();
    right.push(panel_with("Actividad", vec![small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()))], false, vec![console(rows, &page.log_scroll, Some(200.0))]));
    scroll_page(&page.scrolls[0], vec![columns(vec![list_panel, options], right)])
}

fn editor(ui: &Ui, page: &CommandsPage) -> BoxedWidget {
    let Some(id) = page.selected.get() else {
        return panel("Editar", vec![paragraph("Elegí un comando de la lista o creá uno nuevo.", pal().ink_2, 13.0)]);
    };
    let title = if id == NEW { "Nuevo comando".to_string() } else { format!("Editar {}", page.name.value()) };
    let names: Vec<&str> = WHO.iter().map(|(_, n)| *n).collect();
    let who = page.who.clone();
    let enabled = page.enabled.get();
    let toggle = page.enabled.clone();
    let mut body = vec![
        field("Comando", text_field(&page.name, "!redes", Dimension::Percent(1.0))),
        field("También con", text_field(&page.aliases, "!ig, !instagram", Dimension::Percent(1.0))),
        rows(4.0, vec![Box::new(label("Respuesta", pal().ink_2, 13.0)), text_area(&page.reply, "@{usuario} me encontrás en instagram.com/tucanal", 70.0)]),
        note(VARIABLES.iter().map(|(k, d)| format!("{k} {d}")).collect::<Vec<_>>().join(" · ")),
        rows(4.0, vec![Box::new(label("Quién lo usa", pal().ink_2, 13.0)), segmented(&names, page.who.get(), move |i| who.set(i))]),
        field("Espera general", field_line(8.0, vec![text_field(&page.cooldown, "", Dimension::Length(70.0)), Box::new(label("s entre usos", pal().ink_3, 12.0))])),
        field("Espera por persona", field_line(8.0, vec![text_field(&page.user_cooldown, "", Dimension::Length(70.0)), Box::new(label("s", pal().ink_3, 12.0))])),
        check("Activo", enabled, move || toggle.set(!enabled)),
    ];
    let save = page.clone();
    let mut actions = vec![button("Guardar", Kind::Primary, move || save.save())];
    let (test, sources) = (page.clone(), Sources::of(ui, &page.config));
    actions.push(button("Probar", Kind::Normal, move || {
        let (name, reply) = (test.name.value(), test.reply.value());
        let draft = make_command(&id_for_test(&test), &Draft::new(&name, &reply));
        test.status.set(Some(match draft {
            Ok(c) => {
                let text = sources.run(|lookup| test.engine.borrow().preview(&c, now_secs(), lookup));
                (true, format!("Así sale: {text}"))
            }
            Err(e) => (false, format!("× {e}")),
        }));
    }));
    if id != NEW {
        let remove = page.clone();
        actions.extend(delete_buttons(&page.confirm, move || remove.remove()));
    }
    body.push(line(8.0, actions));
    body.extend(status_of(&page.status));
    panel(&title, body)
}

fn timers_tab(page: &CommandsPage) -> BoxedWidget {
    let selected = page.timer_selected.get();
    let mut items: Vec<BoxedWidget> = page
        .engine
        .borrow()
        .timers()
        .iter()
        .map(|t| {
            let id = t["id"].as_str().unwrap_or("").to_string();
            let mark = if t["enabled"].as_bool().unwrap_or(true) { "○" } else { "×" };
            let text = format!("{mark} cada {} min  —  {}", t["every"].as_i64().unwrap_or(15), short(t["text"].as_str().unwrap_or(""), 70));
            let (owner, timer) = (page.clone(), t.clone());
            list_row(selected.as_deref() == Some(id.as_str()), move || owner.open_timer(Some(&timer)), vec![Box::new(label(text, pal().ink, 13.0))])
        })
        .collect();
    if items.is_empty() {
        items.push(paragraph("Todavía no hay mensajes automáticos.", pal().ink_2, 13.0));
    }
    let add = page.clone();
    let list_panel = panel_with("Mensajes automáticos", vec![small_button("Nuevo mensaje", Kind::Primary, move || add.open_timer(None))], false, items);
    let options = panel(
        "Cuándo salen",
        vec![
            field("Chat mínimo", page.form.number("timer_messages", 0, 500, "mensajes desde el anterior")),
            note("Si el chat está quieto, no salen: así la cuenta no habla sola. El primero sale recién después de un intervalo entero."),
        ],
    );

    let editor = match selected {
        None => panel("Editar", vec![paragraph("Elegí un mensaje de la lista o creá uno nuevo.", pal().ink_2, 13.0)]),
        Some(id) => {
            let enabled = page.timer_enabled.get();
            let toggle = page.timer_enabled.clone();
            let save = page.clone();
            let mut actions = vec![button("Guardar", Kind::Primary, move || save.save_timer())];
            if id != NEW {
                let remove = page.clone();
                actions.extend(delete_buttons(&page.confirm, move || remove.remove_timer()));
            }
            let mut body = vec![
                rows(4.0, vec![Box::new(label("Mensaje", pal().ink_2, 13.0)), text_area(&page.timer_text, "Seguime en instagram.com/tucanal", 70.0)]),
                field("Cada", field_line(8.0, vec![text_field(&page.timer_every, "", Dimension::Length(70.0)), Box::new(label("minutos", pal().ink_3, 12.0))])),
                check("Activo", enabled, move || toggle.set(!enabled)),
                line(8.0, actions),
            ];
            body.extend(status_of(&page.timer_status));
            panel(if id == NEW { "Nuevo mensaje" } else { "Editar mensaje" }, body)
        }
    };
    scroll_page(&page.scrolls[1], vec![columns(vec![list_panel, options], vec![editor])])
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.commands else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let (tab, confirm) = (page.tab.clone(), page.confirm.clone());
    let tabs = index_tabs(&["Comandos", "Automáticos"], page.tab.get(), move |i| {
        confirm.set(false);
        tab.set(i);
    });
    let body = if page.tab.get() == 0 { commands_tab(ui, page) } else { timers_tab(page) };
    stack(vec![tabs, body])
}

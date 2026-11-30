//! Votaciones y metas: encuestas, predicciones, metas y rankings (`app/community_ui.py`).

use crate::kit::*;
use crate::pages::{console, log_line, scroll_page, stack};
use crate::section_form::{field, Choices, SectionForm};
use crate::settings_page::{self, NetCommand};
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::{Dimension, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Styled as _};
use creamui_reactive::Signal;
use crate::smooth::SmoothScroll;
use creamui_widgets::layout::{column, fixed, row};
use creamui_widgets::{AutoScrollController, RawButton, RawView, SelectController, TextController};
use hub::community::{default_settings, layout_of, Community, BOARDS, ELEMENTS, GOAL_KINDS, POLL_MAX_OPTIONS, POSITIONS, PRED_MAX_OPTIONS};
use hub::config::Config;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const STYLES: Choices = &[("lacquer", "Laca"), ("paper", "Papel")];
const SCOPES: Choices = &[("session", "Esta transmisión"), ("always", "De siempre")];
const PAGES: [(&str, &str); 4] = [("/", "Encuesta y predicción"), ("/goals.html", "Metas"), ("/leaderboard.html", "Ranking"), ("/all.html", "Todo junto")];
const PLATFORMS: [(&str, &str); 4] = [("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube")];
const LAYOUT_FIELDS: [(&str, i64, i64, &str); 3] = [("mx", 0, 800, "px"), ("my", 0, 500, "px"), ("scale", 40, 250, "%")];
const MAX_LOG: usize = 300;
/// Cada cuántos segundos se guardan metas y rankings (cambian con cada mensaje).
const SAVE_EVERY: u32 = 5;

type Status = Signal<Option<(bool, String)>>;

#[derive(Clone)]
pub struct CommunityPage {
    pub engine: Rc<RefCell<Community>>,
    config: Arc<Config>,
    form: SectionForm,
    net: UnboundedSender<NetCommand>,
    tab: Signal<usize>,
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    scrolls: [SmoothScroll; 4],
    since_save: Rc<Cell<u32>>,
    poll_question: TextController,
    poll_options: Vec<TextController>,
    poll_status: Status,
    pred_question: TextController,
    pred_options: Vec<TextController>,
    pred_status: Status,
    goal_label: TextController,
    goal_target: TextController,
    goal_kind: Signal<usize>,
    goal_select: SelectController,
    goal_status: Status,
    goal_selected: Signal<Option<String>>,
    board: Signal<usize>,
    board_select: SelectController,
    board_status: Status,
    ignore: TextController,
    demo_status: Status,
    layout_inputs: Rc<RefCell<Vec<(String, TextController)>>>,
}

fn filled(inputs: &[TextController]) -> Vec<String> {
    inputs.iter().map(|i| i.value().trim().to_string()).filter(|t| !t.is_empty()).collect()
}

impl CommunityPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let defaults = default_settings();
        let settings = config.section("community", &defaults);
        let ignored: Vec<String> = settings["leaderboard"]["ignore"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        let engine = Rc::new(RefCell::new(Community::new(settings)));
        let shared = engine.clone();
        let form = SectionForm::new(config.clone(), "community", &defaults, move |values| shared.borrow_mut().apply_settings(values));
        CommunityPage {
            engine,
            config,
            form,
            net,
            tab: Signal::new(0),
            log: Signal::new(Vec::new()),
            log_scroll: AutoScrollController::new(),
            scrolls: std::array::from_fn(|_| SmoothScroll::default()),
            since_save: Rc::new(Cell::new(0)),
            poll_question: TextController::default(),
            poll_options: (0..POLL_MAX_OPTIONS).map(|_| TextController::default()).collect(),
            poll_status: Signal::new(None),
            pred_question: TextController::default(),
            pred_options: (0..PRED_MAX_OPTIONS).map(|_| TextController::default()).collect(),
            pred_status: Signal::new(None),
            goal_label: TextController::default(),
            goal_target: TextController::new("100"),
            goal_kind: Signal::new(0),
            goal_select: SelectController::new(0),
            goal_status: Signal::new(None),
            goal_selected: Signal::new(None),
            board: Signal::new(0),
            board_select: SelectController::new(0),
            board_status: Signal::new(None),
            ignore: TextController::new(ignored.join(", ")),
            demo_status: Signal::new(None),
            layout_inputs: Rc::new(RefCell::new(Vec::new())),
        }
    }

    /// Una vez por segundo: descuenta el tiempo y guarda metas y rankings.
    pub fn tick(&self) {
        self.engine.borrow_mut().tick();
        self.since_save.set(self.since_save.get() + 1);
        if self.since_save.get() >= SAVE_EVERY {
            self.since_save.set(0);
            self.save_stats();
        }
    }

    fn save_stats(&self) {
        let mut engine = self.engine.borrow_mut();
        if engine.take_stats_dirty() {
            let (goals, stats) = (engine.settings["goals"].clone(), engine.settings["stats"].clone());
            drop(engine);
            let saved = self.config.set_section_value("community", "goals", goals).and_then(|()| self.config.set_section_value("community", "stats", stats));
            if let Err(e) = saved {
                self.log.update(|list| list.push(format!("× No se pudieron guardar las metas: {e}")));
            }
        }
    }

    /// Después de cada lote de eventos: registro y aviso al overlay.
    pub fn sync(&self) {
        let mut engine = self.engine.borrow_mut();
        let logs = engine.take_logs();
        if engine.take_outgoing() {
            let _ = self.net.send(NetCommand::OverlayState("community_state", engine.overlay_state()));
        }
        drop(engine);
        if !logs.is_empty() {
            self.log.update(|list| {
                list.extend(logs);
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
    }

    pub fn badge(&self) -> (Light, &'static str) {
        if self.engine.borrow().enabled() {
            (Light::Ok, "Activo")
        } else {
            (Light::Idle, "Apagado")
        }
    }

    fn act(&self, action: impl FnOnce(&mut Community)) {
        action(&mut self.engine.borrow_mut());
        self.sync();
    }

    fn start_poll(&self) {
        let (question, options) = (self.poll_question.value(), filled(&self.poll_options));
        let result = if question.trim().is_empty() || options.len() < 2 {
            (false, "× Escribí la pregunta y al menos dos opciones.")
        } else if self.engine.borrow_mut().start_poll(&question, options, None) {
            (true, "○ Encuesta abierta.")
        } else {
            (false, "× Ya hay una encuesta abierta: cerrala o cancelala antes.")
        };
        self.poll_status.set(Some((result.0, result.1.to_string())));
        self.sync();
    }

    fn start_prediction(&self) {
        let (question, options) = (self.pred_question.value(), filled(&self.pred_options));
        let result = if question.trim().is_empty() || options.len() < 2 {
            (false, "× Escribí la pregunta y al menos dos resultados.")
        } else if self.engine.borrow_mut().start_prediction(&question, options, None) {
            (true, "○ Predicción abierta.")
        } else {
            (false, "× Ya hay una predicción en curso: resolvela o cancelala.")
        };
        self.pred_status.set(Some((result.0, result.1.to_string())));
        self.sync();
    }

    fn resolve(&self, index: usize) {
        let hits = self.engine.borrow_mut().resolve_prediction(index);
        self.pred_status.set(Some(match hits {
            Some(n) => (true, format!("○ Resultado marcado: acertaron {n}.")),
            None => (false, "× No hay una predicción para resolver.".to_string()),
        }));
        self.sync();
    }

    fn demo(&self) {
        let mut started = Vec::new();
        {
            let mut engine = self.engine.borrow_mut();
            if engine.poll.is_none() {
                engine.start_poll("¿Qué jugamos después?", vec!["Terror".into(), "Carreras".into(), "Aventura".into()], Some(30));
                started.push("encuesta");
            }
            if engine.pred.is_none() {
                engine.start_prediction("¿Pasa el jefe a la primera?", vec!["Sí".into(), "No".into()], Some(30));
                started.push("predicción");
            }
            for (who, vote) in [("ana", "1"), ("beto", "2"), ("cami", "1"), ("dani", "1"), ("eli", "3")] {
                engine.handle_chat(&hub::ChatMessage::plain(hub::Platform::Kick, who.into(), "#ffffff".into(), vote.into(), vec![]));
            }
        }
        let text = if started.is_empty() { "Ya hay una encuesta y una predicción en curso.".to_string() } else { format!("○ Se abrió una {} con votos de ejemplo.", started.join(" y una ")) };
        self.demo_status.set(Some((true, text)));
        self.sync();
    }
}

fn status_of(status: &Status) -> Option<BoxedWidget> {
    status.get().map(|(ok, content)| status_text(ok, content))
}

fn option_fields(inputs: &[TextController], hint: &str) -> Vec<BoxedWidget> {
    inputs
        .iter()
        .enumerate()
        .map(|(i, input)| {
            let extra = if i < 2 { "" } else { " (opcional)" };
            text_field(input, &format!("{hint} {}{extra}", i + 1), Dimension::Percent(1.0))
        })
        .collect()
}

fn poll_panel(page: &CommunityPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let current = engine.poll.as_ref().map(|p| {
        let total = p.total_votes();
        let state = if p.state == "open" { format!("Abierta, quedan {} s", p.left) } else { "Cerrada".to_string() };
        let lead = p.votes.iter().enumerate().max_by_key(|(_, v)| **v).map(|(i, _)| p.options[i].clone()).unwrap_or_default();
        let leading = if total > 0 { format!(" · va ganando {lead}") } else { String::new() };
        format!("{} · {state} · {total} votos{leading}", p.question)
    });
    drop(engine);
    let active = current.is_some();
    let mut body = vec![now_playing("Encuesta", &current.unwrap_or_else(|| "No hay ninguna abierta".to_string()), active)];
    body.push(field("Pregunta", text_field(&page.poll_question, "Pregunta", Dimension::Percent(1.0))));
    body.extend(option_fields(&page.poll_options, "Opción"));
    body.push(field("Dura", page.form.number_in("poll", "seconds", 10, 3600, "s")));
    let (open, close, cancel) = (page.clone(), page.clone(), page.clone());
    body.push(line(
        8.0,
        vec![
            button("Abrir encuesta", Kind::Primary, move || open.start_poll()),
            button("Cerrar ahora", Kind::Normal, move || close.act(Community::close_poll)),
            button("Cancelar", Kind::Danger, move || cancel.act(Community::cancel_poll)),
        ],
    ));
    body.extend(status_of(&page.poll_status));
    body.push(note("El chat vota con el número. Un mod puede abrirla desde el chat: «!encuesta ¿Qué jugamos? | Opción A | Opción B»."));
    panel("Encuesta", body)
}

fn prediction_panel(page: &CommunityPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let pred = engine.pred.clone();
    drop(engine);
    let current = pred.as_ref().map(|p| {
        let state = match p.state.as_str() {
            "open" => format!("Abierta, quedan {} s", p.left),
            "locked" => "Votos cerrados".to_string(),
            _ => "Resuelta".to_string(),
        };
        format!("{} · {state} · {} votos", p.question, p.total_votes())
    });
    let active = current.is_some();
    let mut body = vec![now_playing("Predicción", &current.unwrap_or_else(|| "No hay ninguna abierta".to_string()), active)];
    body.push(field("Pregunta", text_field(&page.pred_question, "¿Qué va a pasar?", Dimension::Percent(1.0))));
    body.extend(option_fields(&page.pred_options, "Resultado"));
    body.push(field("Se cierra a los", page.form.number_in("prediction", "seconds", 10, 3600, "s")));
    let (open, lock, cancel) = (page.clone(), page.clone(), page.clone());
    body.push(line(
        8.0,
        vec![
            button("Abrir predicción", Kind::Primary, move || open.start_prediction()),
            button("Cerrar votos", Kind::Normal, move || lock.act(Community::lock_prediction)),
            button("Cancelar", Kind::Danger, move || cancel.act(Community::cancel_prediction)),
        ],
    ));
    if let Some(p) = pred.filter(|p| p.state == "open" || p.state == "locked") {
        body.push(paragraph("Cuando termine, marcá qué pasó:", pal().ink_2, 13.0));
        let results = p
            .options
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let page = page.clone();
                let text: String = format!("Ganó: {name}").chars().take(34).collect();
                button(&text, Kind::Normal, move || page.resolve(i))
            })
            .collect();
        body.push(line(8.0, results));
    }
    body.extend(status_of(&page.pred_status));
    body.push(note("Quien acierta suma en el ranking de «Videntes». Un mod puede manejarla desde el chat: «!prediccion ¿Gana? | Sí | No», «!prediccion cerrar» y «!prediccion ganador 1»."));
    panel("Predicción", body)
}

fn votes(page: &CommunityPage) -> BoxedWidget {
    let rows = page.log.get().iter().map(|l| log_line(l)).collect();
    let log = page.log.clone();
    let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
    let right = vec![panel_with("Actividad", vec![clear], false, vec![console(rows, &page.log_scroll, Some(240.0))])];
    scroll_page(&page.scrolls[0], vec![columns(vec![poll_panel(page), prediction_panel(page)], right)])
}

fn kind_name(kind: &str) -> &str {
    GOAL_KINDS.iter().find(|(k, _)| *k == kind).map_or(kind, |(_, name)| *name)
}

fn goals(page: &CommunityPage) -> BoxedWidget {
    let names: Vec<String> = GOAL_KINDS.iter().map(|(_, name)| name.to_string()).collect();
    let chosen = page.goal_kind.clone();
    let add = {
        let page = page.clone();
        move || {
            let target = page.goal_target.value().trim().parse::<i64>().unwrap_or(0).min(10_000_000);
            let kind = GOAL_KINDS[page.goal_kind.peek().min(GOAL_KINDS.len() - 1)].0;
            let goal = page.engine.borrow_mut().add_goal(&page.goal_label.value(), kind, target);
            page.goal_status.set(Some(match goal {
                Some(goal) => {
                    page.goal_label.set_value(String::new());
                    (true, format!("○ Meta creada: {}.", goal["label"].as_str().unwrap_or("")))
                }
                None => (false, "× Poné un nombre y un objetivo mayor a cero.".to_string()),
            }));
            page.sync();
        }
    };
    let mut new = vec![
        field("Nombre", text_field(&page.goal_label, "Ej.: 500 seguidores", Dimension::Percent(1.0))),
        field("Cuenta", select(&names, &page.goal_select, move |i| chosen.set(i))),
        field("Objetivo", text_field(&page.goal_target, "", Dimension::Length(110.0))),
        line(8.0, vec![button("Agregar meta", Kind::Primary, add)]),
    ];
    new.extend(status_of(&page.goal_status));
    new.push(note("La meta cuenta desde que la creás, no el total del canal: una de follows suma uno por cada follow nuevo. «A mano» no avanza sola; usá los botones +1 y +10."));

    let selected = page.goal_selected.get();
    let list = page.engine.borrow().goals();
    let mut active: Vec<BoxedWidget> = list
        .iter()
        .map(|g| {
            let id = g["id"].as_str().unwrap_or("").to_string();
            let (current, target) = (g["current"].as_f64().unwrap_or(0.0), g["target"].as_f64().unwrap_or(1.0));
            let pct = if target > 0.0 { (100.0 * current / target).round() } else { 0.0 };
            let mark = if g["done"].as_bool().unwrap_or(false) { "○" } else { " " };
            let text = format!("{mark} {}  —  {current} / {target}  ({pct}%)  ·  {}", g["label"].as_str().unwrap_or(""), kind_name(g["kind"].as_str().unwrap_or("")));
            let pick = page.goal_selected.clone();
            let is_selected = selected.as_deref() == Some(id.as_str());
            list_row(is_selected, move || pick.set(Some(id.clone())), vec![Box::new(label(text, pal().ink, 13.0))])
        })
        .collect();
    if active.is_empty() {
        active.push(paragraph("Todavía no creaste ninguna meta.", pal().ink_2, 13.0));
    }
    if let Some(id) = selected.filter(|id| list.iter().any(|g| g["id"] == id.as_str())) {
        let amount = |text: &str, n: f64| {
            let (page, id) = (page.clone(), id.clone());
            small_button(text, Kind::Normal, move || page.act(|e| e.add_to_goal(&id, n)))
        };
        let reset = {
            let (page, id) = (page.clone(), id.clone());
            small_button("Reiniciar", Kind::Normal, move || page.act(|e| e.reset_goal(&id)))
        };
        let remove = {
            let (page, id) = (page.clone(), id.clone());
            small_button("Borrar", Kind::Danger, move || {
                page.act(|e| e.remove_goal(&id));
                page.goal_selected.set(None);
            })
        };
        active.push(line(8.0, vec![amount("+1", 1.0), amount("+10", 10.0), amount("−1", -1.0), reset, remove]));
    }
    scroll_page(&page.scrolls[1], vec![columns(vec![panel("Nueva meta", new)], vec![panel("Metas activas", active)])])
}

fn board_check(page: &CommunityPage, key: &'static str, name: &str) -> BoxedWidget {
    let saved = page.form.values()["leaderboard"].clone();
    let on = saved["boards"].as_array().is_some_and(|l| l.iter().any(|b| b == key));
    let form = page.form.clone();
    check(name, on, move || {
        let current: Vec<String> = saved["boards"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        // Mantiene el orden de la lista, no el de los clics
        let next: Vec<&str> = BOARDS.iter().map(|(k, _, _)| *k).filter(|k| if *k == key { !on } else { current.iter().any(|c| c == k) }).collect();
        form.set_in("leaderboard", "boards", json!(next));
    })
}

fn board(page: &CommunityPage) -> BoxedWidget {
    let form = &page.form;
    let checks: Vec<BoxedWidget> = BOARDS.iter().map(|(key, name, _)| board_check(page, key, name)).collect();
    let boards_style = Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, flex_shrink: 0.0, ..column(6.0) };
    let ignore = {
        let (form, input) = (form.clone(), page.ignore.clone());
        commit_field(&page.ignore, "usuarios separados por coma", Dimension::Percent(1.0), move || {
            let names: Vec<String> = input.value().split(',').map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()).collect();
            form.set_in("leaderboard", "ignore", json!(names));
        })
    };
    let show = panel(
        "Qué se muestra",
        vec![
            field("Rankings", Box::new(RawView::new(boards_style).with_children(checks))),
            field("Cuenta", form.choice_in("leaderboard", "scope", SCOPES)),
            field("Puestos", form.number_in("leaderboard", "size", 3, 10, "")),
            field("Cambia cada", form.number_in("leaderboard", "rotate", 4, 120, "s")),
            field("Ignorar (bots)", ignore),
            note("Si marcás más de un ranking, el overlay los va alternando. «Esta transmisión» arranca de cero cada vez que abrís la app."),
        ],
    );
    let names: Vec<String> = BOARDS.iter().map(|(_, name, _)| name.to_string()).collect();
    let chosen = page.board.clone();
    let (key, _, unit) = BOARDS[page.board.get().min(BOARDS.len() - 1)];
    let rows = page.engine.borrow().leaderboard(key, Some(10));
    let mut now = vec![select(&names, &page.board_select, move |i| chosen.set(i))];
    if rows.is_empty() {
        now.push(paragraph("Todavía no hay datos.", pal().ink_2, 13.0));
    }
    now.extend(rows.iter().enumerate().map(|(i, (name, value))| paragraph(format!("{}.  @{name}  —  {value} {unit}", i + 1), pal().ink, 13.0)));
    let reset = |text: &str, kind: Kind, session: bool, done: &'static str| {
        let page = page.clone();
        button(text, kind, move || {
            page.act(|e| e.reset_leaderboard(session));
            page.save_stats();
            page.board_status.set(Some((true, done.to_string())));
        })
    };
    now.push(line(8.0, vec![reset("Reiniciar transmisión", Kind::Normal, true, "○ Ranking de esta transmisión reiniciado."), reset("Borrar histórico", Kind::Danger, false, "○ Histórico borrado.")]));
    now.extend(status_of(&page.board_status));
    scroll_page(&page.scrolls[2], vec![columns(vec![show], vec![panel("Puestos ahora", now)])])
}

fn set_layout(page: &CommunityPage, key: &str, item: &str, value: Value) {
    let mut layout = layout_of(&page.form.peek());
    layout[key][item] = value;
    page.form.set("layout", layout);
}

/// Una pantalla en miniatura partida en 9 zonas: se elige dónde va el elemento.
fn position_grid(page: &CommunityPage, key: &'static str, current: &str) -> BoxedWidget {
    let cells: Vec<BoxedWidget> = POSITIONS
        .chunks(3)
        .map(|chunk| {
            let cells: Vec<BoxedWidget> = chunk
                .iter()
                .map(|pos| {
                    let page = page.clone();
                    let color = if *pos == current { pal().shu } else { pal().line };
                    let cell = Style { size: fixed(18.0, 10.0), flex_shrink: 0.0, ..Default::default() };
                    Box::new(RawButton::new(cell, move || set_layout(&page, key, "pos", json!(pos))).background(color)) as BoxedWidget
                })
                .collect();
            Box::new(RawView::new(Style { flex_shrink: 0.0, ..row(2.0) }).with_children(cells)) as BoxedWidget
        })
        .collect();
    let style = pad(Style { flex_shrink: 0.0, ..column(2.0) }, 2.0, 2.0, 2.0, 2.0);
    Box::new(RawView::new(style).background(pal().field).border(pal().line_strong, 1.0).with_children(cells))
}

fn layout_input(page: &CommunityPage, key: &'static str, item: &'static str, low: i64, high: i64, unit: &str, current: i64) -> BoxedWidget {
    let id = format!("{key}.{item}");
    let input = {
        let mut inputs = page.layout_inputs.borrow_mut();
        match inputs.iter().find(|(k, _)| *k == id) {
            Some((_, input)) => input.clone(),
            None => {
                let input = TextController::new(current.to_string());
                inputs.push((id, input.clone()));
                input
            }
        }
    };
    let (page, value) = (page.clone(), input.clone());
    let widget = commit_field(&input, "", Dimension::Length(62.0), move || {
        let saved = layout_of(&page.form.peek())[key][item].as_i64().unwrap_or(current);
        let next = value.value().trim().parse::<i64>().map_or(saved, |n| n.clamp(low, high));
        value.set_value(next.to_string());
        if next != saved {
            set_layout(&page, key, item, json!(next));
        }
    });
    field_line(4.0, vec![widget, Box::new(label(unit, pal().ink_3, 12.0))])
}

fn display(ui: &Ui, page: &CommunityPage) -> BoxedWidget {
    let form = &page.form;
    let checks = PLATFORMS.iter().map(|(key, name)| form.check_in(name, "platforms", key)).collect();
    let general = panel(
        "General",
        vec![
            form.check("Votaciones y metas activas (cuentan chat, votos y eventos)", "enabled"),
            field("Plataformas", field_line(14.0, checks)),
            field("Estilo", form.choice("style", STYLES)),
        ],
    );
    let layout = layout_of(&form.values());
    let mut where_body = vec![paragraph("Hacé clic en la zona de la pantalla donde va cada una. Los márgenes la separan del borde y el tamaño la agranda o la achica.", pal().ink_2, 13.0)];
    for (key, name) in ELEMENTS {
        let item = &layout[key];
        let mut cells: Vec<BoxedWidget> = vec![name_cell(Box::new(label(name, pal().ink, 13.0)), 90.0), position_grid(page, key, item["pos"].as_str().unwrap_or("top"))];
        cells.extend(LAYOUT_FIELDS.iter().map(|(field, low, high, unit)| layout_input(page, key, field, *low, *high, unit, item[*field].as_i64().unwrap_or(0))));
        where_body.push(line(10.0, cells));
    }
    where_body.push(note("Margen a los lados, margen arriba y abajo, y tamaño. Si dos cosas van en la misma zona, se apilan."));
    let reset = {
        let page = page.clone();
        small_button("Volver a lo normal", Kind::Ghost, move || {
            page.layout_inputs.borrow_mut().clear();
            page.form.set("layout", json!({}));
        })
    };
    let where_panel = panel_with("Dónde aparece cada cosa", vec![reset], false, where_body);
    let mut left = vec![general, where_panel];
    if let Ok(settings) = &ui.settings {
        left.push(settings_page::obs_links_panel(settings, "community", &PAGES, "Cada una es una fuente de navegador de pantalla completa (1920×1080). «Todo junto» trae las cuatro cosas en una sola fuente, cada una en su lugar."));
    }
    let demo = page.clone();
    let mut sample = vec![line(8.0, vec![button("Mostrar datos de ejemplo", Kind::Normal, move || demo.demo())])];
    sample.extend(status_of(&page.demo_status));
    scroll_page(&page.scrolls[3], vec![columns(left, vec![panel("Probar", sample)])])
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.community else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let _ = ui.clock.get();
    let tab = page.tab.clone();
    let tabs = index_tabs(&["Votaciones", "Metas", "Ranking", "Pantalla"], page.tab.get(), move |i| tab.set(i));
    let body = match page.tab.get() {
        0 => votes(page),
        1 => goals(page),
        2 => board(page),
        _ => display(ui, page),
    };
    stack(vec![tabs, body])
}

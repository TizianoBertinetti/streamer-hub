//! Extensible: el contador, cuánto suma cada evento y cómo se ve en OBS (`app/subathon_ui.py`).

use crate::kit::*;
use crate::pages::{console, log_line, scroll_page, stack};
use crate::section_form::{field, Choices, SectionForm};
use crate::settings_page::{self, NetCommand};
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::Dimension;
use creamui_core::{BoxedWidget, Styled as _};
use creamui_reactive::Signal;
use crate::smooth::SmoothScroll;
use creamui_widgets::{AutoScrollController, TextController};
use hub::config::Config;
use hub::subathon::{default_settings, fmt_amount, fmt_time, Subathon};
use hub::summary::now_secs;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const POSITIONS: Choices = &[
    ("top-right", "Arriba a la derecha"),
    ("top-left", "Arriba a la izquierda"),
    ("bottom-right", "Abajo a la derecha"),
    ("bottom-left", "Abajo a la izquierda"),
    ("top", "Arriba al centro"),
    ("bottom", "Abajo al centro"),
];
const STYLES: Choices = &[("paper", "Papel"), ("lacquer", "Laca"), ("minimal", "Mínimo")];
const MAX_LOG: usize = 200;

#[derive(Clone)]
pub struct SubathonPage {
    pub engine: Rc<RefCell<Subathon>>,
    form: SectionForm,
    net: UnboundedSender<NetCommand>,
    tab: Signal<usize>,
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    scrolls: [SmoothScroll; 3],
    manual: TextController,
    reward_title: TextController,
    reward_seconds: TextController,
    /// Acción peligrosa esperando confirmación.
    confirm: Signal<Option<&'static str>>,
}

impl SubathonPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let defaults = default_settings();
        let settings = config.section("subathon", &defaults);
        let path = config.store.dir().join("subathon.json");
        let engine = Rc::new(RefCell::new(Subathon::new(settings, Some(path))));
        let shared = engine.clone();
        let form = SectionForm::new(config, "subathon", &defaults, move |values| {
            let mut engine = shared.borrow_mut();
            engine.settings = values.clone();
            engine.mark_changed();
        });
        SubathonPage {
            engine,
            form,
            net,
            tab: Signal::new(0),
            log: Signal::new(Vec::new()),
            log_scroll: AutoScrollController::new(),
            scrolls: std::array::from_fn(|_| SmoothScroll::default()),
            manual: TextController::new("5"),
            reward_title: TextController::default(),
            reward_seconds: TextController::new("60"),
            confirm: Signal::new(None),
        }
    }

    /// Después de cada lote de eventos y cada segundo: registro y aviso al overlay.
    pub fn sync(&self) {
        let now = now_secs();
        let mut engine = self.engine.borrow_mut();
        engine.tick(now);
        let logs = engine.take_logs();
        if engine.take_changed() {
            let _ = self.net.send(NetCommand::OverlayState("subathon_state", engine.overlay_state(now)));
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
        match self.engine.borrow().state.as_str() {
            "running" => (Light::Ok, "Corriendo"),
            "paused" => (Light::Warn, "En pausa"),
            "ended" => (Light::Idle, "Terminado"),
            _ => (Light::Idle, "Sin empezar"),
        }
    }

    fn act(&self, action: impl FnOnce(&mut Subathon, f64)) {
        action(&mut self.engine.borrow_mut(), now_secs());
        self.confirm.set(None);
        self.sync();
    }

    fn manual_add(&self, sign: i64) {
        let minutes = self.manual.value().trim().parse::<i64>().unwrap_or(5).clamp(1, 600);
        if !self.engine.borrow().active() {
            self.log.update(|list| list.push("△ Primero tocá «Empezar».".to_string()));
            return;
        }
        self.act(|engine, now| {
            engine.add(sign * minutes * 60, "", true, now);
        });
    }
}

fn counter_panel(page: &SubathonPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let (state, active, added, follows) = (engine.state.clone(), engine.active(), engine.added_total, engine.counted_follows.len());
    let time = fmt_time(engine.remaining(now_secs()));
    drop(engine);
    let color = match state.as_str() {
        "running" => pal().ink,
        "paused" => pal().warn_ink,
        _ => pal().ink_3,
    };
    let totals = if state == "idle" {
        "Sin empezar: tocá «Empezar» para arrancar con el tiempo base.".to_string()
    } else {
        format!("Sumado: {} · Follows que sumaron: {follows}", fmt_amount(added))
    };
    let start = {
        let page = page.clone();
        move || {
            if page.engine.borrow().active() {
                page.confirm.set(Some("start"));
            } else {
                page.act(|engine, now| engine.start(now));
            }
        }
    };
    let pause = {
        let page = page.clone();
        move || page.act(|engine, now| engine.toggle_pause(now))
    };
    let reset = {
        let page = page.clone();
        move || {
            if page.engine.borrow().active() {
                page.confirm.set(Some("reset"));
            } else {
                page.act(|engine, _| engine.reset());
            }
        }
    };
    let mut buttons = vec![button(if state == "idle" { "Empezar" } else { "Empezar de nuevo" }, Kind::Primary, start)];
    if active {
        buttons.push(button(if state == "paused" { "Reanudar" } else { "Pausar" }, Kind::Normal, pause));
    }
    if state != "idle" {
        buttons.push(button("Reiniciar", Kind::Danger, reset));
    }
    let mut body = vec![Box::new(label(time, color, 46.0).font_family(F_DISPLAY)) as BoxedWidget, paragraph(totals, pal().ink_2, 13.0), line(8.0, buttons)];
    if let Some(action) = page.confirm.get() {
        let question = if action == "start" { "¿Empezar uno nuevo desde el tiempo base?" } else { "¿Terminar el extensible y poner el contador en cero?" };
        let yes = {
            let page = page.clone();
            move || {
                if action == "start" {
                    page.act(|engine, now| engine.start(now));
                } else {
                    page.act(|engine, _| engine.reset());
                }
            }
        };
        let cancel = page.confirm.clone();
        body.push(line(8.0, vec![Box::new(label(question, pal().warn_ink, 13.0)), small_button("Sí", Kind::Danger, yes), small_button("No", Kind::Normal, move || cancel.set(None))]));
    }
    body.push(note("«Empezar» arranca con el tiempo base y olvida los follows del extensible anterior."));
    panel("Contador", body)
}

fn manual_panel(page: &SubathonPage) -> BoxedWidget {
    let (add, take) = (page.clone(), page.clone());
    panel(
        "Sumar o restar a mano",
        vec![
            line(
                8.0,
                vec![
                    text_field(&page.manual, "", Dimension::Length(84.0)),
                    Box::new(label("min", pal().ink_3, 12.0)),
                    button("Sumar", Kind::Normal, move || add.manual_add(1)),
                    button("Restar", Kind::Normal, move || take.manual_add(-1)),
                ],
            ),
            note("Lo que sumás a mano no respeta el tope."),
        ],
    )
}

fn dash(ui: &Ui, page: &SubathonPage) -> BoxedWidget {
    let mut left = vec![counter_panel(page), manual_panel(page)];
    if let Ok(settings) = &ui.settings {
        left.push(settings_page::obs_link_panel(settings, "subathon"));
    }
    let rows = page.log.get().iter().map(|l| log_line(l)).collect();
    let log = page.log.clone();
    let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
    let right = vec![panel_with("Registro", vec![clear], false, vec![console(rows, &page.log_scroll, Some(320.0))])];
    scroll_page(&page.scrolls[0], vec![columns(left, right)])
}

fn rewards_panel(page: &SubathonPage) -> BoxedWidget {
    let rewards = page.form.values()["rewards"].as_array().cloned().unwrap_or_default();
    let mut body: Vec<BoxedWidget> = rewards
        .iter()
        .enumerate()
        .map(|(index, reward)| {
            let (form, list) = (page.form.clone(), rewards.clone());
            let title = reward["title"].as_str().unwrap_or("").to_string();
            let seconds = reward["seconds"].as_i64().unwrap_or(0);
            line(
                8.0,
                vec![
                    Box::new(label(title, pal().ink, 13.0)),
                    spacer(),
                    Box::new(label(fmt_amount(seconds), pal().ink_2, 13.0)),
                    small_button("Quitar", Kind::Ghost, move || {
                        let mut next = list.clone();
                        next.remove(index);
                        form.set("rewards", json!(next));
                    }),
                ],
            )
        })
        .collect();
    let add = {
        let (form, title, seconds, list) = (page.form.clone(), page.reward_title.clone(), page.reward_seconds.clone(), rewards);
        move || {
            let name = title.value().trim().to_string();
            if name.is_empty() {
                return;
            }
            let amount = seconds.value().trim().parse::<i64>().unwrap_or(60).clamp(1, 36_000);
            let mut next = list.clone();
            next.push(json!({ "title": name, "seconds": amount }));
            form.set("rewards", json!(next));
            title.set_value(String::new());
        }
    };
    body.push(line(
        8.0,
        vec![
            text_field(&page.reward_title, "Nombre del canje en Kick", Dimension::Percent(1.0)),
            text_field(&page.reward_seconds, "", Dimension::Length(70.0)),
            Box::new(label("s", pal().ink_3, 12.0)),
            button("Agregar", Kind::Normal, add),
        ],
    ));
    body.push(note("Escribí el nombre del canje tal como está en Kick (no importan mayúsculas). Cada vez que alguien lo canjea, suma ese tiempo."));
    panel("Canjes de puntos de Kick", body)
}

fn times(page: &SubathonPage) -> BoxedWidget {
    let form = &page.form;
    let base = panel(
        "Tiempo base",
        vec![
            field("Arranca con", form.number("base_minutes", 1, 10_000, "min")),
            field("Tope", form.number("cap_minutes", 0, 100_000, "min (0 = sin tope)")),
            note("El contador no pasa del tope aunque sigan llegando eventos."),
        ],
    );
    let events = panel(
        "Cuánto suma cada evento",
        vec![
            field("Follow", form.number("follow", 0, 36_000, "s")),
            note("Una sola vez por persona: si deja de seguir y vuelve a seguir, no suma de nuevo."),
            field("Sub o resub", form.number("sub", 0, 36_000, "s")),
            field("Sub regalada", form.number("gift", 0, 36_000, "s por cada una")),
            field("Raid", form.number("raid", 0, 36_000, "s")),
            field("Por espectador de la raid", form.number("raid_viewer", 0, 3600, "s")),
        ],
    );
    scroll_page(&page.scrolls[1], vec![columns(vec![base, events], vec![rewards_panel(page)])])
}

fn display(ui: &Ui, page: &SubathonPage) -> BoxedWidget {
    let form = &page.form;
    let look = panel(
        "Cómo se ve",
        vec![
            field("Rótulo", form.text("title", "Extensible")),
            field("Estilo", form.choice("style", STYLES)),
            field("Lugar", form.select("position", POSITIONS)),
            form.check("Mostrar «+30 s» con cada evento, con quién lo sumó", "show_added"),
        ],
    );
    let right = ui.settings.as_ref().map(|s| vec![settings_page::obs_link_panel(s, "subathon")]).unwrap_or_default();
    scroll_page(&page.scrolls[2], vec![columns(vec![look], right)])
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(subathon) = &ui.subathon else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    // El contador se redibuja una vez por segundo
    let _ = ui.clock.get();
    let tab = subathon.tab.clone();
    let tabs = index_tabs(&["Panel", "Tiempos", "Pantalla"], subathon.tab.get(), move |i| tab.set(i));
    let body = match subathon.tab.get() {
        0 => dash(ui, subathon),
        1 => times(subathon),
        _ => display(ui, subathon),
    };
    stack(vec![tabs, body])
}

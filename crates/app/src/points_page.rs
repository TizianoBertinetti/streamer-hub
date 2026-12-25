//! Puntos del chat: saldos, casino y sorteos (`app/rewards_ui.py` y `app/casino_ui.py`).

use crate::kit::*;
use crate::pages::{console, log_line, scroll_page, stack};
use crate::section_form::{field, Choices, SectionForm};
use crate::settings_page::{self, NetCommand};
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::Dimension;
use creamui_core::BoxedWidget;
use creamui_reactive::Signal;
use crate::smooth::SmoothScroll;
use creamui_widgets::{AutoScrollController, TextController};
use hub::alerts::{Alert, AlertInput};
use hub::casino::{self, Casino};
use hub::config::Config;
use hub::points::{default_giveaway, default_settings, thousands, Giveaway, Points};
use hub::summary::{local_time, now_secs};
use hub::{ChatMessage, Platform};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const WHO: Choices = &[("all", "Todos"), ("subs", "Subs, VIPs y mods")];
const POSITIONS: Choices = &[("bottom-right", "Abajo a la derecha"), ("bottom-left", "Abajo a la izquierda"), ("top-right", "Arriba a la derecha"), ("top-left", "Arriba a la izquierda")];
const STYLES: Choices = &[("lacquer", "Laca"), ("paper", "Papel")];
const SYMBOLS: Choices = &[("kanji", "Kanji"), ("emotes", "Emotes del canal")];
const PLATFORMS: [(&str, &str); 4] = [("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube")];
const GAMES: [(&str, &str); 3] = [("slots", "Tragamonedas"), ("roulette", "Ruleta"), ("blackjack", "Blackjack")];
const MOVES: [(&str, &str); 2] = [("hit", "Pedir carta"), ("stand", "Plantarse")];
const MAX_LOG: usize = 300;
const SAVE_EVERY: u32 = 15;

type Status = Signal<Option<(bool, String)>>;

#[derive(Clone)]
pub struct PointsPage {
    pub points: Rc<RefCell<Points>>,
    pub giveaway: Rc<RefCell<Giveaway>>,
    pub casino: Rc<RefCell<Casino>>,
    points_form: SectionForm,
    giveaway_form: SectionForm,
    casino_form: SectionForm,
    net: UnboundedSender<NetCommand>,
    tab: Signal<usize>,
    scrolls: [SmoothScroll; 3],
    points_log: Signal<Vec<String>>,
    giveaway_log: Signal<Vec<String>>,
    casino_log: Signal<Vec<String>>,
    log_scrolls: [AutoScrollController; 3],
    user: TextController,
    amount: TextController,
    prize: TextController,
    points_status: Status,
    casino_status: Status,
    confirm_reset: Signal<bool>,
    since_save: Rc<Cell<u32>>,
}

fn push_logs(log: &Signal<Vec<String>>, lines: Vec<String>) {
    if !lines.is_empty() {
        log.update(|list| {
            list.extend(lines);
            let extra = list.len().saturating_sub(MAX_LOG);
            list.drain(..extra);
        });
    }
}

fn platform_key(name: &str) -> &'static str {
    Platform::ALL.iter().map(|p| p.key()).find(|k| *k == name).unwrap_or("kick")
}

impl PointsPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let settings = config.section("points", &default_settings());
        let legacy = config.backend_dir.parent().map(|dir| dir.join("points.json"));
        let points = Rc::new(RefCell::new(Points::new(settings, Some(config.store.dir().join("points.json")), legacy.as_deref())));
        let giveaway = Rc::new(RefCell::new(Giveaway::new(config.section("giveaway", &default_giveaway()))));
        let casino_engine = Rc::new(RefCell::new(Casino::new(config.section("games.casino", &casino::default_settings()))));
        let shared = points.clone();
        let points_form = SectionForm::new(config.clone(), "points", &default_settings(), move |values| shared.borrow_mut().settings = values.clone());
        let shared = giveaway.clone();
        let giveaway_form = SectionForm::new(config.clone(), "giveaway", &default_giveaway(), move |values| shared.borrow_mut().settings = values.clone());
        let shared = casino_engine.clone();
        let casino_form = SectionForm::new(config, "games.casino", &casino::default_settings(), move |values| shared.borrow_mut().set_settings(values.clone()));
        PointsPage {
            points,
            giveaway,
            casino: casino_engine,
            points_form,
            giveaway_form,
            casino_form,
            net,
            tab: Signal::new(0),
            scrolls: std::array::from_fn(|_| SmoothScroll::default()),
            points_log: Signal::new(Vec::new()),
            giveaway_log: Signal::new(Vec::new()),
            casino_log: Signal::new(Vec::new()),
            log_scrolls: std::array::from_fn(|_| AutoScrollController::new()),
            user: TextController::default(),
            amount: TextController::new("100"),
            prize: TextController::default(),
            points_status: Signal::new(None),
            casino_status: Signal::new(None),
            confirm_reset: Signal::new(false),
            since_save: Rc::new(Cell::new(0)),
        }
    }

    pub fn feed_chat(&self, message: &ChatMessage) {
        let now = now_secs();
        self.points.borrow_mut().handle_chat(message, now);
        let cost = Some(self.points.borrow()).filter(|p| p.enabled()).and_then(|p| p.settings["casino_cost"].as_i64()).unwrap_or(0);
        self.casino.borrow_mut().cost = cost;
        let points = self.points.clone();
        self.casino.borrow_mut().handle_chat(message, now, &mut |user, platform| points.borrow_mut().spend(platform, user, cost));
        let points = self.points.clone();
        self.giveaway.borrow_mut().handle_chat(message, &mut |platform, user, amount| points.borrow_mut().charge(platform, user, amount));
    }

    pub fn feed_alert(&self, alert: &Alert) {
        self.points.borrow_mut().handle_alert(alert);
    }

    /// Quienes acertaron una predicción de Votaciones.
    pub fn reward_prediction(&self, hits: Vec<(String, String)>) {
        let mut points = self.points.borrow_mut();
        let amount = points.settings["prediction"].as_i64().unwrap_or(0);
        if points.enabled() {
            for (platform, user) in hits {
                points.add(&platform, &user, amount);
            }
        }
    }

    /// Cuatro veces por segundo: la mesa del casino.
    pub fn fast_tick(&self) {
        self.casino.borrow_mut().tick(now_secs());
    }

    /// Una vez por segundo: guarda los saldos cada tanto.
    pub fn tick(&self) {
        self.since_save.set(self.since_save.get() + 1);
        if self.since_save.get() >= SAVE_EVERY {
            self.since_save.set(0);
            if let Err(e) = self.points.borrow_mut().save() {
                push_logs(&self.points_log, vec![format!("× No se pudieron guardar los puntos: {e}")]);
            }
        }
    }

    /// Después de cada lote de eventos: premios, registros y aviso al overlay.
    pub fn sync(&self) {
        let mut casino = self.casino.borrow_mut();
        let won = casino.take_won();
        let refunds = casino.take_refunds();
        let logs = casino.take_logs();
        let state = casino.take_changed().then(|| casino.state());
        drop(casino);
        if !won.is_empty() {
            let mut points = self.points.borrow_mut();
            let prize = Some(&points).filter(|p| p.enabled()).and_then(|p| p.settings["casino_win"].as_i64()).unwrap_or(0);
            // Sin plataforma es una partida de prueba
            for (platform, user) in won.iter().filter(|(platform, _)| !platform.is_empty()) {
                points.add(platform, user, prize);
            }
        }
        let entries = self.giveaway.borrow_mut().take_refunds().into_iter().map(|e| (e.platform, e.name, e.paid));
        for (platform, user, paid) in refunds.into_iter().chain(entries) {
            self.points.borrow_mut().add(&platform, &user, paid);
        }
        if let Some(state) = state {
            let _ = self.net.send(NetCommand::OverlayState("casino_state", state));
        }
        if !logs.is_empty() {
            let time = local_time(now_secs(), "%H:%M:%S");
            push_logs(&self.casino_log, logs.into_iter().map(|l| format!("[{time}] {l}")).collect());
        }
        // Las respuestas salen por la cuenta de Kick conectada en Chat → Escribir y moderar
        let says = [self.points.borrow_mut().take_says(), self.giveaway.borrow_mut().take_says()];
        for text in says.into_iter().flatten() {
            let _ = self.net.send(NetCommand::KickAccount(hub::kick_account::AccountOrder::Say(text)));
        }
        let logs = self.points.borrow_mut().take_logs();
        push_logs(&self.points_log, logs);
        let logs = self.giveaway.borrow_mut().take_logs();
        push_logs(&self.giveaway_log, logs);
    }

    /// Al cerrar: se devuelve lo pagado en lo que quedó sin terminar y se guardan los puntos.
    pub fn close(&self) {
        self.casino.borrow_mut().clear();
        self.giveaway.borrow_mut().clear();
        self.sync();
        let _ = self.points.borrow_mut().save();
    }

    pub fn badge(&self) -> (Light, &'static str) {
        if self.points.borrow().enabled() {
            (Light::Ok, "Activo")
        } else {
            (Light::Idle, "Apagado")
        }
    }

    fn grant(&self) {
        let user = self.user.value().trim().trim_start_matches('@').to_string();
        let amount = self.amount.value().trim().parse::<i64>().unwrap_or(0).clamp(-1_000_000, 1_000_000);
        if user.is_empty() || amount == 0 {
            return;
        }
        let mut points = self.points.borrow_mut();
        let platform = points.find(&user).map_or("kick".to_string(), |k| k.split(':').next().unwrap_or("kick").to_string());
        let total = points.add(&platform, &user, amount);
        let unit = points.unit();
        drop(points);
        self.points_status.set(Some((true, format!("○ {user} ahora tiene {total} {unit}."))));
    }

    fn draw(&self) {
        let winner = self.giveaway.borrow_mut().draw();
        let engine = self.giveaway.borrow();
        if let Some(winner) = winner.filter(|_| engine.settings["alert"].as_bool().unwrap_or(true)) {
            let prize = if engine.prize.is_empty() { String::new() } else { format!(" Se lleva {}.", engine.prize) };
            let event = AlertInput { kind: "other", platform: platform_key(&winner.platform), username: winner.name, title: format!("¡Ganó el sorteo!{prize}"), ..Default::default() };
            let _ = self.net.send(NetCommand::TestAlert(event));
        }
        drop(engine);
        self.sync();
    }

    fn test_game(&self, ui: &Ui, game: &'static str) -> impl Fn() + 'static {
        let (page, server) = (self.clone(), ui.server.clone());
        move || {
            if server.peek() != Some(true) {
                page.casino_status.set(Some((false, "△ El servidor no está conectado.".to_string())));
                return;
            }
            let mut casino = page.casino.borrow_mut();
            let bet = (game == "roulette").then(|| casino.sample_bet());
            casino.request(game, "streamer", "", bet, false, true, now_secs(), &mut |_, _| true);
            drop(casino);
            page.casino_status.set(Some((true, "○ Enviado a la mesa.".to_string())));
            page.sync();
        }
    }
}

fn log_box(log: &Signal<Vec<String>>, scroll: &AutoScrollController, height: f32) -> BoxedWidget {
    console(log.get().iter().map(|l| log_line(l)).collect(), scroll, Some(height))
}

fn status_of(status: &Status) -> Option<BoxedWidget> {
    status.get().map(|(ok, content)| status_text(ok, content))
}

fn points_tab(page: &PointsPage) -> BoxedWidget {
    let form = &page.points_form;
    let earn = panel(
        "Cómo se ganan",
        vec![
            form.check("Puntos del canal activados", "enabled"),
            field("Se llaman", form.text("name", "puntos")),
            field("Por chatear", form.number("per_message", 0, 10_000, "puntos")),
            field("Cada", form.number("cooldown", 5, 3600, "s")),
            note("Escribir más seguido no suma más: así no conviene llenar el chat de mensajes."),
            field("Por seguir", form.number("follow", 0, 1_000_000, "puntos")),
            field("Por suscribirse", form.number("sub", 0, 1_000_000, "puntos")),
            field("Por cada sub regalada", form.number("gift", 0, 1_000_000, "puntos")),
            field("Por una raid", form.number("raid", 0, 1_000_000, "puntos")),
            field("Por acertar una predicción", form.number("prediction", 0, 1_000_000, "puntos")),
        ],
    );
    let usage = panel(
        "Cómo se usan",
        vec![
            field("Jugar al casino cuesta", form.number("casino_cost", 0, 1_000_000, "puntos (0 = gratis)")),
            field("Ganar en el casino da", form.number("casino_win", 0, 1_000_000, "puntos")),
            field("Ver el saldo", form.text("command", "!puntos")),
            field("Darle a otro", form.text("give_command", "!dar")),
            note("!dar usuario cantidad. La entrada de los sorteos también se puede cobrar en puntos (pestaña Sorteos)."),
        ],
    );
    let ask = page.confirm_reset.clone();
    let reset = small_button("Poner todo en cero", Kind::Ghost, move || ask.set(true));
    let grant = page.clone();
    let mut board = vec![line(
        8.0,
        vec![
            text_field(&page.user, "usuario", Dimension::Percent(1.0)),
            text_field(&page.amount, "", Dimension::Length(90.0)),
            button("Sumar", Kind::Normal, move || grant.grant()),
        ],
    )];
    board.extend(status_of(&page.points_status));
    if page.confirm_reset.get() {
        let yes = page.clone();
        let no = page.confirm_reset.clone();
        board.push(line(
            8.0,
            vec![
                Box::new(label("¿Poner en cero los puntos de todos? No se puede deshacer.", pal().warn_ink, 13.0)),
                small_button("Sí", Kind::Danger, move || {
                    let done = yes.points.borrow_mut().reset();
                    yes.confirm_reset.set(false);
                    yes.points_status.set(Some(match done {
                        Ok(()) => (true, "○ Puntos en cero.".to_string()),
                        Err(e) => (false, format!("× No se pudo guardar: {e}")),
                    }));
                }),
                small_button("No", Kind::Normal, move || no.set(false)),
            ],
        ));
    }
    let top = page.points.borrow().top(50);
    if top.is_empty() {
        board.push(paragraph("Todavía nadie tiene puntos.", pal().ink_2, 13.0));
    }
    board.extend(top.iter().enumerate().map(|(i, (name, n))| paragraph(format!("{}. {name} — {}", i + 1, thousands(*n)), pal().ink, 13.0)));
    board.push(log_box(&page.points_log, &page.log_scrolls[0], 110.0));
    scroll_page(&page.scrolls[0], vec![columns(vec![earn, usage], vec![panel_with("Saldos", vec![reset], false, board)])])
}

fn casino_tab(ui: &Ui, page: &PointsPage) -> BoxedWidget {
    let form = &page.casino_form;
    let engine = page.casino.borrow();
    let (current, queue, winners) = (engine.describe_current(), engine.describe_queue(), engine.top_winners(8));
    drop(engine);
    let playing = !current.is_empty();
    let mut table = vec![now_playing("En juego", if playing { &current } else { "Nadie está jugando" }, playing)];
    if queue.is_empty() {
        table.push(paragraph("No hay partidas esperando.", pal().ink_2, 13.0));
    }
    table.extend(queue.iter().enumerate().map(|(i, text)| paragraph(format!("{}. {text}", i + 1), pal().ink, 13.0)));
    let (finish, empty) = (page.clone(), page.clone());
    table.push(line(
        8.0,
        vec![
            button("Terminar partida", Kind::Normal, move || {
                finish.casino.borrow_mut().cancel_current(now_secs());
                finish.sync();
            }),
            button("Vaciar mesa", Kind::Danger, move || {
                empty.casino.borrow_mut().clear();
                empty.sync();
            }),
        ],
    ));
    table.push(paragraph("Probar desde acá (como @streamer, sin cooldown):", pal().ink_2, 13.0));
    table.push(line(8.0, GAMES.iter().map(|(game, name)| small_button(name, Kind::Normal, page.test_game(ui, game))).collect()));
    table.extend(status_of(&page.casino_status));

    let mut games = vec![form.check("Casino abierto (el chat puede jugar)", "enabled")];
    games.extend(GAMES.iter().map(|(key, name)| form_row(form.check_in(name, "games", key), 170.0, form.text_in("commands", key, "separados por coma"))));
    games.extend(MOVES.iter().map(|(key, name)| field(name, form.text_in("commands", key, "separados por coma"))));
    games.push(note("Ruleta: «!ruleta rojo», negro, par, impar, verde o un número del 0 al 36. Mientras la ronda está abierta se suman todos los que apuesten."));

    let checks = PLATFORMS.iter().map(|(key, name)| form.check_in(name, "platforms", key)).collect();
    let rules = panel(
        "Reglas",
        vec![
            field("Plataformas", field_line(14.0, checks)),
            field("Cooldown por usuario", form.number("user_cooldown", 0, 3600, "s (0 = sin cooldown)")),
            field("Partidas en espera", form.number("max_queue", 1, 30, "como máximo")),
            field("Tiempo para apostar", form.number("roulette_seconds", 5, 120, "s (ruleta)")),
            field("Tiempo para jugar", form.number("blackjack_timeout", 5, 120, "s (blackjack)")),
            field("Símbolos del tragamonedas", form.choice("slot_symbols", SYMBOLS)),
            note("Es solo para divertirse: no se apuestan puntos de ninguna plataforma. Los mods no tienen cooldown."),
        ],
    );
    let look = panel(
        "Overlay",
        vec![
            field("Estilo", form.choice("style", STYLES)),
            field("Esquina", form.select("position", POSITIONS)),
            note("Fuente de navegador de pantalla completa (1920×1080): la mesa ocupa una esquina y se esconde sola cuando nadie juega."),
        ],
    );
    let reset = {
        let page = page.clone();
        small_button("Reiniciar", Kind::Ghost, move || page.casino.borrow_mut().reset_winners())
    };
    let mut today: Vec<BoxedWidget> = winners
        .iter()
        .enumerate()
        .map(|(i, (user, wins))| paragraph(format!("{}.  @{user}  —  {wins} {}", i + 1, if *wins == 1 { "partida" } else { "partidas" }), pal().ink, 13.0))
        .collect();
    if today.is_empty() {
        today.push(paragraph("Todavía no ganó nadie.", pal().ink_2, 13.0));
    }
    let log = page.casino_log.clone();
    let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
    let mut right = vec![look];
    if let Ok(settings) = &ui.settings {
        right.push(settings_page::obs_link_panel(settings, "casino"));
    }
    right.push(panel_with("Ganadores de hoy", vec![reset], false, today));
    right.push(panel_with("Actividad", vec![clear], false, vec![log_box(&page.casino_log, &page.log_scrolls[1], 150.0)]));
    scroll_page(&page.scrolls[1], vec![columns(vec![panel("Mesa", table), panel("Juegos y comandos", games), rules], right)])
}

/// Cuántos anotados de un sorteo se listan.
const MAX_SHOWN: usize = 100;

fn giveaway_tab(page: &PointsPage) -> BoxedWidget {
    let form = &page.giveaway_form;
    let engine = page.giveaway.borrow();
    let (open, keyword, count, tickets) = (engine.open, engine.keyword(), engine.entries.len(), engine.total_tickets());
    let winners = engine.winners.clone();
    // Con cientos de anotados alcanza con los últimos: la lista se dibuja entera cada segundo
    let hidden = count.saturating_sub(MAX_SHOWN);
    let entries: Vec<String> = engine.entries.iter().skip(hidden).map(|(_, e)| if e.tickets > 1 { format!("{} ×{}", e.name, e.tickets) } else { e.name.clone() }).collect();
    drop(engine);
    let mut setup = vec![
        field("Premio", text_field(&page.prize, "Qué se sortea (opcional)", Dimension::Percent(1.0))),
        field("Se anotan con", form.text("keyword", "!sorteo")),
        field("Pueden anotarse", form.select("who", WHO)),
        field("Chances de los subs", form.number("sub_tickets", 1, 10, "por sub")),
        note("Con 2, un sub tiene el doble de chances que el resto."),
        field("Entrada", form.number("cost", 0, 1_000_000, "puntos (0 = gratis)")),
        form.check("Mostrar al ganador como alerta en OBS", "alert"),
    ];
    let mut actions = Vec::new();
    if open {
        let close = page.clone();
        actions.push(button("Cerrar inscripción", Kind::Normal, move || {
            close.giveaway.borrow_mut().close();
            close.sync();
        }));
    } else {
        let start = page.clone();
        let text = if count > 0 || !winners.is_empty() { "Abrir otro sorteo" } else { "Abrir sorteo" };
        actions.push(button(text, Kind::Primary, move || {
            start.giveaway.borrow_mut().start(&start.prize.value());
            start.sync();
        }));
    }
    if count > 0 {
        let draw = page.clone();
        actions.push(button("Sacar ganador", Kind::Primary, move || draw.draw()));
    }
    if !open && (count > 0 || !winners.is_empty()) {
        let clear = page.clone();
        actions.push(button("Borrar", Kind::Ghost, move || {
            clear.giveaway.borrow_mut().clear();
            clear.sync();
        }));
    }
    setup.push(line(8.0, actions));
    if let Some(winner) = winners.last() {
        setup.push(status_text(true, format!("○ Ganó {}.", winner.name)));
    } else if open {
        setup.push(status_text(true, format!("Abierto: se anotan escribiendo «{keyword}».")));
    } else if count > 0 {
        setup.push(paragraph("Inscripción cerrada.", pal().ink_2, 12.0));
    }
    setup.push(note("Quien gana sale de la lista: si no contesta, «Sacar ganador» elige a otro."));

    let mut people = vec![paragraph(format!("{count} anotados · {tickets} chances"), pal().ink_2, 13.0)];
    people.extend(winners.iter().map(|w| paragraph(format!("★ {} — ganó", w.name), pal().shu_text, 13.0)));
    if hidden > 0 {
        people.push(paragraph(format!("Los últimos {MAX_SHOWN} (participan todos):"), pal().ink_3, 12.0));
    }
    people.extend(entries.into_iter().map(|e| paragraph(e, pal().ink, 13.0)));
    people.push(log_box(&page.giveaway_log, &page.log_scrolls[2], 120.0));
    scroll_page(&page.scrolls[2], vec![columns(vec![panel("Sorteo", setup)], vec![panel("Anotados", people)])])
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.points else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let _ = ui.clock.get();
    let tab = page.tab.clone();
    let tabs = index_tabs(&["Puntos", "Casino", "Sorteos"], page.tab.get(), move |i| tab.set(i));
    let body = match page.tab.get() {
        0 => points_tab(page),
        1 => casino_tab(ui, page),
        _ => giveaway_tab(page),
    };
    stack(vec![tabs, body])
}

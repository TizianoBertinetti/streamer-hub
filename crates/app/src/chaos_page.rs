//! Chaos Mod: ronda, reglas, efectos y pantalla (`app/chaos_panel_ui.py` y compañía).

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
use creamui_widgets::{AutoScrollController, SelectController, TextController};
use hub::chaos::link::LinkEvent;
use hub::chaos::{
    self, check_rdr2, default_settings, has_rdr2_bundle, install_rdr2, modifier_name, phase_name, rarity_name, read_mod_config, severity_name, write_mod_values, write_rdr2_config, Chaos, ModConfig, EVENT_ACTIONS,
    EVENT_TYPES, GAMES, META_EFFECTS, MOD_DRAWING_KEYS, RARITIES, SEVERITIES,
};
use hub::config::Config;
use hub::summary::{local_time, now_secs};
use hub::ChatMessage;
use serde_json::{json, Value};
use crate::mailbox::Mailbox;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const VOTE_SOURCES: Choices = &[("app", "La app (todas las plataformas)"), ("mod", "El mod (solo Kick, como la GUI original)")];
const VOTE_MODES: Choices = &[("most", "Gana el más votado"), ("proportional", "Sorteo según los votos")];
const STYLES: Choices = &[("lacquer", "Laca"), ("paper", "Papel"), ("minimal", "Mínimo")];
const BARS: Choices = &[("bottom", "Abajo, al centro"), ("top", "Arriba, al centro")];
const PLATFORMS: [(&str, &str); 4] = [("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube")];
const NOTE_SA: &str = "El mod (TrilogyChaosMod.SA.asi) se conecta solo a la app cuando el Chaos está iniciado y el juego abierto. El puerto tiene que coincidir con Chaos.GUIWebsocketPort del archivo .toml del mod. Cerrá la KickChaosGUI: usan el mismo puerto.";
const NOTE_RDR2: &str = "La app se conecta sola al mod (ChaosMod.asi, versión para Streamer Hub) cuando el Chaos está iniciado y el juego abierto, y el mod se prende solo: no hace falta F7. Instalalo desde la pestaña Pantalla. El puerto tiene que coincidir con «port» de ChaosMod/config.json.";
const MAX_LOG: usize = 200;
const PAGE_SIZE: usize = 40;

/// Lo que elige el diálogo de archivos, que corre en otro hilo.
enum Picked {
    ModFile(PathBuf),
    GameDir(PathBuf),
}

type Pick = Mailbox<Picked>;
type Status = Signal<Option<(bool, String)>>;

#[derive(Clone)]
pub struct ChaosPage {
    pub engine: Rc<RefCell<Chaos>>,
    form: SectionForm,
    net: UnboundedSender<NetCommand>,
    tab: Signal<usize>,
    scrolls: [SmoothScroll; 4],
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    version: Signal<u64>,
    mailbox: Pick,
    port: TextController,
    search: TextController,
    query: Signal<String>,
    category: Signal<usize>,
    category_select: SelectController,
    severity: Signal<usize>,
    severity_select: SelectController,
    page_index: Signal<usize>,
    selected: Signal<BTreeSet<String>>,
    set_severity: SelectController,
    set_rarity: SelectController,
    event_inputs: Rc<RefCell<HashMap<&'static str, (TextController, SelectController)>>>,
    chatroom: TextController,
    mod_checks: Signal<HashMap<String, bool>>,
    mod_status: Status,
    confirm_fix: Signal<bool>,
    rdr2_timer: Signal<bool>,
    rdr2_status: Status,
}

fn options_of(choices: &[(&str, &str)], first: &str) -> Vec<String> {
    std::iter::once(first.to_string()).chain(choices.iter().map(|(_, name)| name.to_string())).collect()
}

impl ChaosPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let defaults = default_settings();
        let settings = config.section("games.chaos", &defaults);
        // Los efectos y el mod vienen dentro del exe (`backend/assets`); en la versión en Python, al lado de backend
        let inside = config.backend_dir.join("assets");
        let assets = if inside.is_dir() { inside } else { config.backend_dir.parent().map_or_else(PathBuf::new, |dir| dir.join("assets")) };
        let engine = Rc::new(RefCell::new(Chaos::new(settings, assets)));
        let shared = engine.clone();
        let form = SectionForm::new(config, "games.chaos", &defaults, move |values| shared.borrow_mut().settings = values.clone());
        let port = engine.borrow().port();
        let page = ChaosPage {
            engine,
            form,
            net,
            tab: Signal::new(0),
            scrolls: std::array::from_fn(|_| SmoothScroll::default()),
            log: Signal::new(Vec::new()),
            log_scroll: AutoScrollController::new(),
            version: Signal::new(0),
            mailbox: Mailbox::default(),
            port: TextController::new(port.to_string()),
            search: TextController::default(),
            query: Signal::new(String::new()),
            category: Signal::new(0),
            category_select: SelectController::new(0),
            severity: Signal::new(0),
            severity_select: SelectController::new(0),
            page_index: Signal::new(0),
            selected: Signal::new(BTreeSet::new()),
            set_severity: SelectController::new(1),
            set_rarity: SelectController::new(0),
            event_inputs: Rc::new(RefCell::new(HashMap::new())),
            chatroom: TextController::default(),
            mod_checks: Signal::new(HashMap::new()),
            mod_status: Signal::new(None),
            confirm_fix: Signal::new(false),
            rdr2_timer: Signal::new(true),
            rdr2_status: Signal::new(None),
        };
        page.save_game();
        page.load_mod_file();
        page
    }

    /// Guarda los ajustes propios del juego elegido (efectos apagados y niveles).
    fn save_game(&self) {
        let engine = self.engine.borrow();
        let game = engine.game.clone();
        let known = engine.settings["known_effects"].clone();
        let (disabled, overrides, rdr2) = (engine.settings["disabled_effects"].clone(), engine.settings["effect_overrides"].clone(), engine.settings["rdr2"].clone());
        drop(engine);
        self.form.set("game", json!(game));
        if game == "sa" {
            // Con los conocidos: si no, los efectos apagados de fábrica se vuelven a apagar en cada arranque
            self.form.set("known_effects", known);
            self.form.set("disabled_effects", disabled);
            self.form.set("effect_overrides", overrides);
        } else {
            self.form.set("rdr2", rdr2);
        }
    }

    pub fn feed_chat(&self, message: &ChatMessage) {
        self.engine.borrow_mut().handle_chat(message);
    }

    pub fn feed_alert(&self, alert: &hub::alerts::Alert) {
        self.engine.borrow_mut().handle_alert(alert);
    }

    pub fn fast_tick(&self) {
        self.engine.borrow_mut().tick();
    }

    pub fn voting(&self) -> bool {
        self.engine.borrow().phase == "voting"
    }

    pub fn on_link(&self, event: LinkEvent) {
        let mut engine = self.engine.borrow_mut();
        match event {
            LinkEvent::Connected(connected) => engine.on_connection(connected),
            LinkEvent::Message(data) => engine.on_game_message(&data),
            LinkEvent::Failed(error) => engine.link_failed(error),
        }
    }

    /// Después de cada lote de eventos: juego, overlay, registro y archivos elegidos.
    pub fn sync(&self) {
        let mut engine = self.engine.borrow_mut();
        let orders = engine.take_link();
        let outgoing = engine.take_outgoing();
        let fired = engine.take_fired();
        let logs = engine.take_logs();
        let state = engine.take_changed().then(|| engine.overlay_state());
        drop(engine);
        // Primero lo pendiente: si la orden es cortar, el `idle` de Detener tiene que salir por la conexión vieja
        for message in outgoing {
            let _ = self.net.send(NetCommand::ChaosSend(message.to_string()));
        }
        for order in orders {
            let _ = self.net.send(NetCommand::ChaosLink(order));
        }
        for effect in fired {
            let _ = self.net.send(NetCommand::OverlayEvent("chaos_effect", effect));
        }
        if let Some(state) = state {
            let _ = self.net.send(NetCommand::OverlayState("chaos_state", state));
            self.version.update(|v| *v += 1);
        }
        if !logs.is_empty() {
            let time = local_time(now_secs(), "%H:%M:%S");
            self.log.update(|list| {
                list.extend(logs.iter().map(|(ok, l)| format!("{time}  {}  {l}", if *ok { "○" } else { "×" })));
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
        let picked = self.mailbox.take();
        match picked {
            Some(Picked::ModFile(path)) => {
                self.form.set("mod_config_path", json!(path.display().to_string()));
                self.load_mod_file();
            }
            Some(Picked::GameDir(path)) => {
                self.form.set_in("rdr2", "game_dir", json!(path.display().to_string()));
                self.rdr2_status.set(None);
            }
            None => {}
        }
    }

    pub fn badge(&self) -> (Light, &'static str) {
        let engine = self.engine.borrow();
        if !engine.running() {
            (Light::Idle, "Apagado")
        } else if engine.connected && engine.mod_enabled == Some(false) {
            (Light::Warn, "Mod apagado (F7)")
        } else if engine.connected {
            (Light::Ok, "Conectado")
        } else {
            (Light::Warn, "Esperando al juego")
        }
    }

    fn act(&self, action: impl FnOnce(&mut Chaos)) {
        action(&mut self.engine.borrow_mut());
        self.sync();
        self.version.update(|v| *v += 1);
    }

    fn mod_path(&self) -> String {
        self.form.peek()["mod_config_path"].as_str().unwrap_or("").to_string()
    }

    fn read_mod(&self) -> Option<ModConfig> {
        std::fs::read_to_string(self.mod_path()).ok().map(|text| read_mod_config(&text))
    }

    /// Lee el `.toml` del mod y pasa sus valores a los campos.
    fn load_mod_file(&self) {
        if let Some(info) = self.read_mod() {
            self.chatroom.set_value(info.chatroom_id.unwrap_or(0).to_string());
            self.mod_checks.set(info.drawing.into_iter().collect());
        }
    }
}

fn clock_text(seconds: i64) -> String {
    format!("{:02}:{:02}", seconds.max(0) / 60, seconds.max(0) % 60)
}

fn round_panel(page: &ChaosPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let running = engine.running();
    let time = if running { clock_text(engine.time_left) } else { "--:--".to_string() };
    let progress = if running { engine.time_left.max(0) as f32 / engine.phase_total.max(1) as f32 } else { 0.0 };
    let total = engine.votes.iter().sum::<i64>().max(1);
    let hidden = engine.votes_hidden();
    let show_options = matches!(engine.phase.as_str(), "voting" | "cooldown");
    let rows: Vec<BoxedWidget> = (0..3)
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
        .collect();
    let mut notes = Vec::new();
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

fn round_tab(ui: &Ui, page: &ChaosPage) -> BoxedWidget {
    let _ = (ui.clock.get(), page.version.get());
    let rows = page.log.get().iter().rev().map(|l| log_line(l)).collect();
    let log = page.log.clone();
    let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
    let history = panel_with("Historial", vec![clear], false, vec![console(rows, &page.log_scroll, Some(200.0))]);
    scroll_page(&page.scrolls[0], vec![columns(vec![round_panel(page), history], vec![connection_panel(page), config_panel(page)])])
}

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

fn rules_tab(page: &ChaosPage) -> BoxedWidget {
    let form = &page.form;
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
    let vote = panel(
        "Votación",
        vec![
            field("Ganador", form.select("vote_mode", VOTE_MODES)),
            note("Proporcional: una opción con 30 % de los votos tiene 30 % de chances de ganar."),
            field("No repetir durante", form.number("no_repeat_rounds", 0, 20, "rondas")),
            note("La frecuencia de cada efecto (común, raro, muy raro) se cambia en Efectos: un efecto común sale unas 10 veces más que uno muy raro."),
        ],
    );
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
    let mut events = vec![form.check_in("Subs, donaciones y raids lanzan caos", "events", "enabled")];
    events.extend(EVENT_TYPES.iter().map(|(key, name)| event_row(page, key, name)));
    events.push(field("Separación", form.number_in("events", "gap", 0, 120, "s")));
    events.push(note("Si llegan varios eventos juntos, se lanzan de a uno con esta pausa (como mucho 10 en cola)."));
    events.push(note("Solo funcionan con el Chaos iniciado. «Efecto heavy» elige entre los fuertes y extremos; el fuego rápido espera a la próxima votación. El mínimo de donación es en la moneda en que llega. Las alertas de prueba también cuentan."));
    let left = vec![panel("Duración por gravedad", duration), vote, panel("Metaefectos", meta)];
    scroll_page(&page.scrolls[1], vec![columns(left, vec![panel("Eventos del stream", events)])])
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

fn effects_tab(page: &ChaosPage) -> BoxedWidget {
    let _ = page.version.get();
    let categories: Vec<String> = page.engine.borrow().effects.iter().map(|e| e.category.clone()).collect::<BTreeSet<_>>().into_iter().collect();
    let visible = visible_effects(page, &categories);
    let selected = page.selected.get();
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
    let filters = line(8.0, vec![search, name_cell(category, 170.0), name_cell(severity, 130.0), toggle_all("Habilitar visibles", true), toggle_all("Deshabilitar visibles", false)]);
    let pages = visible.len().div_ceil(PAGE_SIZE).max(1);
    let current = page.page_index.get().min(pages - 1);
    let engine = page.engine.borrow();
    let rows: Vec<BoxedWidget> = visible
        .iter()
        .skip(current * PAGE_SIZE)
        .take(PAGE_SIZE)
        .map(|effect| {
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
            pick_row(selected.contains(&id), toggle, pick, vec![Box::new(label(effect.name.as_str(), pal().ink, 13.0)), spacer(), cell(effect.category.clone(), 140.0), cell(severity_text, 72.0), cell(duration, 70.0), cell(rarity, 70.0)])
        })
        .collect();
    let (on, total) = (engine.enabled_effects().len(), engine.effects.len());
    let game = engine.game_name().to_uppercase();
    drop(engine);
    let mut body = vec![filters];
    body.extend(rows);
    let step = |text: &str, target: usize, active: bool| {
        let index = page.page_index.clone();
        small_button(text, Kind::Ghost, move || {
            if active {
                index.set(target);
            }
        })
    };
    body.push(line(8.0, vec![step("Anterior", current.saturating_sub(1), current > 0), Box::new(label(format!("Página {} de {pages}", current + 1), pal().ink_3, 12.0)), step("Siguiente", current + 1, current + 1 < pages)]));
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
    body.push(line(8.0, editor));
    body.push(note("Tildá los efectos que pueden salir en las votaciones. La gravedad define cuánto dura (se ajusta en Reglas) y la frecuencia, cuántas chances tiene de salir. Los cambios valen desde la próxima ronda."));
    if selected.len() == 1 {
        let owner = page.clone();
        let id = selected.iter().next().cloned().unwrap_or_default();
        body.push(line(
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
        ));
    }
    let count = Box::new(label(format!("{on} de {total} habilitados"), pal().ink_3, 12.0)) as BoxedWidget;
    scroll_page(&page.scrolls[2], vec![panel_with(&format!("Efectos del Chaos Mod · {game}"), vec![count], false, body)])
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
    let mut can_fix = false;
    let status = match (&info, path.is_empty()) {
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
    let status = page.mod_status.get().unwrap_or(status);
    body.push(status_text(status.0, status.1));
    if can_fix {
        let ask = page.confirm_fix.clone();
        body.push(line(8.0, vec![button("Que el mod no cuente votos (ChatroomId = 0)", Kind::Normal, move || ask.set(true))]));
    }
    if page.confirm_fix.get() {
        let (owner, no) = (page.clone(), page.confirm_fix.clone());
        body.push(paragraph("Se va a poner Kick.ChatroomId = 0 en el archivo. Así el mod deja de contar votos por su cuenta y la app cuenta los de todas las plataformas.", pal().warn_ink, 13.0));
        body.push(line(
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
        ));
    }
    if let Some(info) = info {
        let status = ui.status.get();
        let mine = status.kick_chatroom_id.clone();
        let (owner, input) = (page.clone(), page.chatroom.clone());
        let own = button("Usar el mío", Kind::Normal, move || match mine.as_ref().map(|v| v.to_string().trim_matches('"').to_string()) {
            Some(id) => input.set_value(id),
            None => owner.mod_status.set(Some((false, "△ Conectá Kick en el MultiChat y probá de nuevo.".to_string()))),
        });
        body.push(field("ChatroomId", field_line(6.0, vec![text_field(&page.chatroom, "0 = el mod no se conecta a Kick", Dimension::Percent(1.0)), own])));
        body.push(note("Solo hace falta si «Cuenta los votos» es «El mod». Con «La app», los votos de Kick llegan por el MultiChat, igual que los de las otras plataformas, y acá va 0."));
        let checks = page.mod_checks.get();
        for (key, text) in MOD_DRAWING_KEYS {
            if info.drawing.iter().any(|(k, _)| k == key) {
                let on = checks.get(key).copied().unwrap_or(false);
                let values = page.mod_checks.clone();
                body.push(check(text, on, move || values.update(|map| {
                    map.insert(key.to_string(), !on);
                })));
            }
        }
        let owner = page.clone();
        body.push(line(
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
        let timer = page.rdr2_timer.get() && found.config["drawTimer"].as_bool().unwrap_or(true);
        let value = page.rdr2_timer.clone();
        body.push(check("Barra de tiempo arriba de todo", timer, move || value.set(!timer)));
        let (owner, folder) = (page.clone(), dir.clone());
        actions.push(button("Guardar en el archivo", Kind::Normal, move || {
            let saved = write_rdr2_config(&folder, &[("drawTimer", json!(owner.rdr2_timer.peek()))]);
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

fn display_tab(ui: &Ui, page: &ChaosPage) -> BoxedWidget {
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
    let on = form.values()["game_voting"].as_bool().unwrap_or(true);
    let owner = page.clone();
    let game = panel(
        "En el juego",
        vec![
            check("Mostrar la votación en el juego", on, move || {
                owner.form.set("game_voting", json!(!on));
                owner.act(Chaos::refresh_game_voting);
            }),
            note("Para verla mientras jugás. Se aplica al momento. Si la ronda tiene votos ocultos, en el juego aparece «?%» hasta que cierra la votación. La lista de efectos activos la dibuja siempre el mod."),
        ],
    );
    let extra = if page.engine.borrow().game == "sa" { mod_panel(ui, page) } else { rdr2_panel(page) };
    scroll_page(&page.scrolls[3], vec![columns(vec![panel("Overlay para OBS", look)], vec![game, extra])])
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.chaos else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let tab = page.tab.clone();
    let tabs = index_tabs(&["Ronda", "Reglas", "Efectos", "Pantalla"], page.tab.get(), move |i| tab.set(i));
    let body = match page.tab.get() {
        0 => round_tab(ui, page),
        1 => rules_tab(page),
        2 => effects_tab(page),
        _ => display_tab(ui, page),
    };
    stack(vec![tabs, body])
}

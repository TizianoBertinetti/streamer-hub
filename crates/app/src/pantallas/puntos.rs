//! Puntos del chat: saldos, casino y sorteos.

use crate::app::App;
use crate::form::SectionForm;
use crate::orders::{Net, NetCommand};
use crate::signal::{mark, push_lines, Signal};
use hub::alerts::{Alert, AlertInput};
use hub::casino::{self, Casino};
use hub::config::Config;
use hub::points::{default_giveaway, default_settings, Giveaway, Points};
use hub::summary::{local_time, now_secs};
use hub::{ChatMessage, Platform};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

const MAX_LOG: usize = 300;
const SAVE_EVERY: u32 = 15;
/// Cuántos anotados de un sorteo se mandan a la ventana.
const MAX_SHOWN: usize = 100;

#[derive(Clone)]
pub struct Puntos {
    pub points: Rc<RefCell<Points>>,
    pub giveaway: Rc<RefCell<Giveaway>>,
    pub casino: Rc<RefCell<Casino>>,
    points_form: SectionForm,
    giveaway_form: SectionForm,
    casino_form: SectionForm,
    net: Net,
    points_log: Signal<Vec<String>>,
    giveaway_log: Signal<Vec<String>>,
    casino_log: Signal<Vec<String>>,
    since_save: Rc<Cell<u32>>,
}

fn platform_key(name: &str) -> &'static str {
    Platform::ALL.iter().map(|p| p.key()).find(|k| *k == name).unwrap_or("kick")
}

impl Puntos {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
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
        Puntos {
            points,
            giveaway,
            casino: casino_engine,
            points_form,
            giveaway_form,
            casino_form,
            net,
            points_log: Signal::new(Vec::new()),
            giveaway_log: Signal::new(Vec::new()),
            casino_log: Signal::new(Vec::new()),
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
                push_lines(&self.points_log, [format!("No se pudieron guardar los puntos: {e}")], MAX_LOG);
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
        let mut changed = state.is_some() || !won.is_empty() || !refunds.is_empty();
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
            changed = true;
        }
        if let Some(state) = state {
            let _ = self.net.send(NetCommand::OverlayState("casino_state", state));
        }
        let time = local_time(now_secs(), "%H:%M:%S");
        push_lines(&self.casino_log, logs.into_iter().map(|l| format!("[{time}] {l}")), MAX_LOG);
        // Las respuestas salen por la cuenta de Kick conectada en Chat → Escribir y moderar
        let says = [self.points.borrow_mut().take_says(), self.giveaway.borrow_mut().take_says()];
        for text in says.into_iter().flatten() {
            let _ = self.net.send(NetCommand::KickAccount(hub::kick_account::AccountOrder::Say(text)));
        }
        push_lines(&self.points_log, self.points.borrow_mut().take_logs(), MAX_LOG);
        push_lines(&self.giveaway_log, self.giveaway.borrow_mut().take_logs(), MAX_LOG);
        if changed {
            mark();
        }
    }

    /// Al cerrar: se devuelve lo pagado en lo que quedó sin terminar y se guardan los puntos.
    pub fn close(&self) {
        self.casino.borrow_mut().clear();
        self.giveaway.borrow_mut().clear();
        self.sync();
        let _ = self.points.borrow_mut().save();
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        if self.points.borrow().enabled() {
            ("bien", "Prendido")
        } else {
            ("apagado", "Apagado")
        }
    }

    pub fn view(&self, _app: &App) -> Value {
        let top: Vec<Value> = self.points.borrow().top(50).into_iter().map(|(nombre, puntos)| json!({ "nombre": nombre, "puntos": puntos })).collect();

        let casino = self.casino.borrow();
        let winners: Vec<Value> = casino.top_winners(8).into_iter().map(|(usuario, partidas)| json!({ "usuario": usuario, "partidas": partidas })).collect();
        let casino_view = json!({
            "actual": casino.describe_current(),
            "cola": casino.describe_queue(),
            "ganadores": winners,
            "registro": self.casino_log.get(),
        });
        drop(casino);

        let giveaway = self.giveaway.borrow();
        let count = giveaway.entries.len();
        let hidden = count.saturating_sub(MAX_SHOWN);
        let entries: Vec<Value> = giveaway
            .entries
            .iter()
            .skip(hidden)
            .map(|(_, e)| json!({ "nombre": e.name, "chances": e.tickets }))
            .collect();
        let giveaway_winners: Vec<&str> = giveaway.winners.iter().map(|w| w.name.as_str()).collect();
        let giveaway_view = json!({
            "abierto": giveaway.open,
            "palabra": giveaway.keyword(),
            "premio": giveaway.prize,
            "anotados": count,
            "chances": giveaway.total_tickets(),
            "ocultos": hidden,
            "lista": entries,
            "ganadores": giveaway_winners,
            "registro": self.giveaway_log.get(),
        });
        drop(giveaway);

        json!({
            "ajustes": self.points_form.values(),
            "ajustes_casino": self.casino_form.values(),
            "ajustes_sorteo": self.giveaway_form.values(),
            "saldos": top,
            "registro_puntos": self.points_log.get(),
            "casino": casino_view,
            "sorteo": giveaway_view,
        })
    }

    pub fn act(&self, _app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "ajuste" => self.points_form.set_from(args).map(|()| Value::Null),
            "ajuste_casino" => {
                self.casino_form.set_from(args)?;
                self.sync();
                Ok(Value::Null)
            }
            "ajuste_sorteo" => self.giveaway_form.set_from(args).map(|()| Value::Null),
            "dar_puntos" => self.grant(args),
            "reiniciar_puntos" => {
                self.points.borrow_mut().reset().map_err(|e| format!("No se pudo guardar: {e}"))?;
                mark();
                Ok(Value::Null)
            }
            "terminar_partida" => {
                self.casino.borrow_mut().cancel_current(now_secs());
                self.sync();
                Ok(Value::Null)
            }
            "vaciar_mesa" => {
                self.casino.borrow_mut().clear();
                self.sync();
                Ok(Value::Null)
            }
            "probar_casino" => self.test_game(args),
            "reiniciar_ganadores" => {
                self.casino.borrow_mut().reset_winners();
                mark();
                Ok(Value::Null)
            }
            "limpiar_casino" => {
                self.casino_log.set(Vec::new());
                Ok(Value::Null)
            }
            "abrir_sorteo" => {
                let prize = args["premio"].as_str().unwrap_or("");
                self.giveaway.borrow_mut().start(prize);
                self.sync();
                mark();
                Ok(Value::Null)
            }
            "cerrar_sorteo" => {
                self.giveaway.borrow_mut().close();
                self.sync();
                mark();
                Ok(Value::Null)
            }
            "sacar_ganador" => self.draw(),
            "borrar_sorteo" => {
                self.giveaway.borrow_mut().clear();
                self.sync();
                mark();
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn grant(&self, args: &Value) -> Result<Value, String> {
        let user = args["usuario"].as_str().unwrap_or("").trim().trim_start_matches('@').to_string();
        let amount = args["cantidad"].as_i64().unwrap_or(0).clamp(-1_000_000, 1_000_000);
        if user.is_empty() || amount == 0 {
            return Err("Escribí un usuario y una cantidad distinta de cero.".into());
        }
        let mut points = self.points.borrow_mut();
        let platform = points.find(&user).map_or("kick".to_string(), |k| k.split(':').next().unwrap_or("kick").to_string());
        let total = points.add(&platform, &user, amount);
        let unit = points.unit();
        drop(points);
        mark();
        Ok(json!({ "usuario": user, "total": total, "unidad": unit }))
    }

    fn draw(&self) -> Result<Value, String> {
        let winner = self.giveaway.borrow_mut().draw().ok_or("No hay nadie anotado en el sorteo.")?;
        let name = winner.name.clone();
        let engine = self.giveaway.borrow();
        if engine.settings["alert"].as_bool().unwrap_or(true) {
            let prize = if engine.prize.is_empty() { String::new() } else { format!(" Se lleva {}.", engine.prize) };
            let event = AlertInput {
                kind: "other",
                platform: platform_key(&winner.platform),
                username: winner.name,
                title: format!("¡Ganó el sorteo!{prize}"),
                ..Default::default()
            };
            let _ = self.net.send(NetCommand::TestAlert(event));
        }
        drop(engine);
        self.sync();
        mark();
        Ok(json!(name))
    }

    fn test_game(&self, args: &Value) -> Result<Value, String> {
        let game = match args["juego"].as_str() {
            Some("slots") => "slots",
            Some("roulette") => "roulette",
            Some("blackjack") => "blackjack",
            _ => return Err("Juego desconocido.".into()),
        };
        let mut casino = self.casino.borrow_mut();
        let bet = (game == "roulette").then(|| casino.sample_bet());
        casino.request(game, "streamer", "", bet, false, true, now_secs(), &mut |_, _| true);
        drop(casino);
        self.sync();
        Ok(Value::Null)
    }
}

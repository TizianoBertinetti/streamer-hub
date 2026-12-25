//! Casino del chat: tragamonedas, ruleta y blackjack, solo para divertirse. Port de `app/casino.py`.
//! Hay una sola mesa: se juega una partida a la vez y las demás esperan en una cola corta.

use crate::events::ChatMessage;
use crate::tts::is_mod;
use rand::rngs::StdRng;
use rand::seq::{IndexedRandom as _, SliceRandom as _};
use rand::{Rng as _, SeedableRng as _};
use serde_json::{json, Value};
use std::collections::HashMap;

const KANJI_SYMBOLS: [&str; 6] = ["7", "B", "C", "D", "E", "F"];
const SPIN_SECONDS: f64 = 3.4;
const SLOTS_RESULT_SECONDS: f64 = 4.0;
const RED: [u32; 18] = [1, 3, 5, 7, 9, 12, 14, 16, 18, 19, 21, 23, 25, 27, 30, 32, 34, 36];
const WHEEL_SECONDS: f64 = 4.5;
const ROULETTE_RESULT_SECONDS: f64 = 6.0;
const SUITS: [&str; 4] = ["♠", "♥", "♦", "♣"];
const RANKS: [&str; 13] = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K"];
const BJ_RESULT_SECONDS: f64 = 5.0;
const DEALER_STEP_SECONDS: f64 = 0.9;

type Card = (String, String);

pub fn default_settings() -> Value {
    json!({
        "enabled": true,
        "games": { "slots": true, "roulette": true, "blackjack": true },
        "commands": {
            "slots": "!slots, !tragamonedas", "roulette": "!ruleta, !roulette", "blackjack": "!bj, !blackjack",
            "hit": "!pedir, !hit", "stand": "!plantarse, !stand, !quedarse"
        },
        "platforms": { "kick": true, "tiktok": true, "twitch": true, "youtube": true },
        "user_cooldown": 30, "max_queue": 5, "roulette_seconds": 20, "blackjack_timeout": 20,
        "slot_symbols": "kanji", "slots_luck": 0.06, "position": "bottom-right", "style": "lacquer"
    })
}

pub fn game_name(game: &str) -> &'static str {
    match game {
        "slots" => "Tragamonedas",
        "roulette" => "Ruleta",
        _ => "Blackjack",
    }
}

fn result_name(result: &str) -> &'static str {
    match result {
        "blackjack" => "¡Blackjack!",
        "win" => "Ganó",
        "push" => "Empate",
        "lose" => "Perdió",
        "bust" => "Se pasó",
        _ => "",
    }
}

pub fn number_color(n: u32) -> &'static str {
    if n == 0 {
        "green"
    } else if RED.contains(&n) {
        "red"
    } else {
        "black"
    }
}

/// «rojo» -> «red», «17» -> «17», «verde» -> «0». None si no es una apuesta válida.
pub fn parse_bet(text: &str) -> Option<String> {
    let word = text.trim().to_lowercase();
    let word = word.trim_start_matches('#');
    let bet = match word {
        "rojo" | "roja" | "red" => "red",
        "negro" | "negra" | "black" => "black",
        "par" | "even" => "even",
        "impar" | "odd" => "odd",
        "verde" | "green" | "cero" => "0",
        _ => return word.parse::<u32>().ok().filter(|n| *n <= 36 && word.bytes().all(|b| b.is_ascii_digit())).map(|n| n.to_string()),
    };
    Some(bet.to_string())
}

pub fn bet_label(bet: &str) -> String {
    match bet {
        "red" => "rojo".into(),
        "black" => "negro".into(),
        "even" => "par".into(),
        "odd" => "impar".into(),
        "0" => "verde (0)".into(),
        other => format!("al {other}"),
    }
}

pub fn bet_wins(bet: &str, n: u32) -> bool {
    match bet {
        "red" | "black" => number_color(n) == bet,
        "even" => n != 0 && n.is_multiple_of(2),
        "odd" => n % 2 == 1,
        other => other == n.to_string(),
    }
}

pub fn hand_value(cards: &[Card]) -> u32 {
    let (mut total, mut aces) = (0, 0);
    for (rank, _) in cards {
        match rank.as_str() {
            "A" => {
                total += 11;
                aces += 1;
            }
            "J" | "Q" | "K" => total += 10,
            other => total += other.parse::<u32>().unwrap_or(0),
        }
    }
    while total > 21 && aces > 0 {
        total -= 10;
        aces -= 1;
    }
    total
}

pub fn slots_outcome(reels: [usize; 3]) -> &'static str {
    let [a, b, c] = reels;
    if a == b && b == c {
        if a == 0 { "jackpot" } else { "win" }
    } else if a == b || b == c || a == c {
        "pair"
    } else {
        "lose"
    }
}

fn cards_text(cards: &[Card]) -> String {
    cards.iter().map(|(r, s)| format!("{r}{s}")).collect::<Vec<_>>().join(" ")
}

/// Una apuesta en la ruleta, con lo que costó entrar.
#[derive(Debug, Clone, Default)]
struct Bet {
    key: String,
    user: String,
    platform: String,
    bet: String,
    paid: i64,
}

#[derive(Debug, Clone, Default)]
struct Item {
    game: String,
    user: String,
    platform: String,
    key: String,
    /// Lo que costó la partida (en la ruleta, cada apuesta tiene lo suyo).
    paid: i64,
    bets: Vec<Bet>,
}

impl Item {
    /// Lo que hay que devolver si no se llega a jugar: (plataforma, usuario, puntos).
    fn refunds(&self) -> Vec<(String, String, i64)> {
        let own = (self.platform.clone(), self.user.clone(), self.paid);
        let bets = self.bets.iter().map(|b| (b.platform.clone(), b.user.clone(), b.paid));
        std::iter::once(own).chain(bets).filter(|(_, _, paid)| *paid > 0).collect()
    }
}

#[derive(Debug, Clone, Default)]
struct Current {
    item: Item,
    id: u64,
    phase: String,
    until: Option<f64>,
    left: i64,
    symbols: Vec<Value>,
    reels: [usize; 3],
    outcome: String,
    closes: f64,
    number: u32,
    color: String,
    winners: Vec<String>,
    deck: Vec<Card>,
    player: Vec<Card>,
    dealer: Vec<Card>,
    deadline: f64,
    next_step: f64,
    result: Option<String>,
}

pub struct Casino {
    pub settings: Value,
    /// Emotes del canal para el tragamonedas: (nombre, url).
    pub emotes: Vec<(String, String)>,
    rng: StdRng,
    queue: Vec<Item>,
    current: Option<Current>,
    wins: HashMap<String, u32>,
    last_play: HashMap<String, f64>,
    seq: u64,
    changed: bool,
    logs: Vec<String>,
    won: Vec<(String, String)>,
    /// Lo que `charge` cobra por partida: se anota para poder devolverlo.
    pub cost: i64,
    refunds: Vec<(String, String, i64)>,
}

impl Casino {
    pub fn new(settings: Value) -> Self {
        Self::with_rng(settings, StdRng::from_os_rng())
    }

    fn with_rng(settings: Value, rng: StdRng) -> Self {
        Casino { settings, emotes: Vec::new(), rng, queue: Vec::new(), current: None, wins: HashMap::new(), last_play: HashMap::new(), seq: 0, changed: true, logs: Vec::new(), won: Vec::new(), cost: 0, refunds: Vec::new() }
    }

    pub fn enabled(&self) -> bool {
        self.settings["enabled"].as_bool().unwrap_or(true)
    }

    /// Cambiaron los ajustes: si se cerró el casino, se vacía la mesa.
    pub fn set_settings(&mut self, settings: Value) {
        let closed = self.enabled() && !settings["enabled"].as_bool().unwrap_or(true);
        self.settings = settings;
        self.changed = true;
        if closed {
            self.clear();
        }
    }

    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    /// Quienes ganaron una partida desde la última vez: (plataforma, usuario).
    pub fn take_won(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.won)
    }

    /// Los puntos de las partidas pagadas que se cancelaron: (plataforma, usuario, puntos).
    pub fn take_refunds(&mut self) -> Vec<(String, String, i64)> {
        std::mem::take(&mut self.refunds)
    }

    fn log(&mut self, line: impl Into<String>) {
        self.logs.push(line.into());
    }

    fn commands(&self, key: &str) -> Vec<String> {
        self.settings["commands"][key].as_str().unwrap_or("").split(',').map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty()).collect()
    }

    fn game_on(&self, game: &str) -> bool {
        self.settings["games"][game].as_bool().unwrap_or(true)
    }

    fn timeout(&self) -> f64 {
        self.settings["blackjack_timeout"].as_f64().unwrap_or(20.0)
    }

    /// `charge(usuario, plataforma)` cobra la partida en puntos.
    pub fn handle_chat(&mut self, message: &ChatMessage, now: f64, charge: &mut dyn FnMut(&str, &str) -> bool) {
        let platform = message.platform.key();
        if !self.enabled() || message.kind.as_deref() == Some("reward") || !self.settings["platforms"][platform].as_bool().unwrap_or(true) {
            return;
        }
        let words: Vec<&str> = message.message.split_whitespace().collect();
        let Some(first) = words.first() else { return };
        let command = first.to_lowercase();
        let user = if message.username.is_empty() { "alguien" } else { &message.username };
        let moderator = is_mod(&message.badges);
        let hit = self.commands("hit").contains(&command);
        if hit || self.commands("stand").contains(&command) {
            self.bj_action(&format!("{platform}:{}", user.to_lowercase()), hit, now);
        } else if self.commands("slots").contains(&command) && self.game_on("slots") {
            self.request("slots", user, platform, None, moderator, false, now, charge);
        } else if self.commands("roulette").contains(&command) && self.game_on("roulette") {
            match words.get(1).and_then(|w| parse_bet(w)) {
                Some(bet) => {
                    self.request("roulette", user, platform, Some(bet), moderator, false, now, charge);
                }
                None => self.log(format!("△ @{user}: la ruleta necesita una apuesta (rojo, negro, par, impar o un número)")),
            }
        } else if self.commands("blackjack").contains(&command) && self.game_on("blackjack") {
            self.request("blackjack", user, platform, None, moderator, false, now, charge);
        }
    }

    /// Pide una partida. Devuelve true si se jugó, se sumó a la ronda o quedó en cola.
    #[allow(clippy::too_many_arguments)]
    pub fn request(&mut self, game: &str, user: &str, platform: &str, bet: Option<String>, moderator: bool, test: bool, now: f64, charge: &mut dyn FnMut(&str, &str) -> bool) -> bool {
        let key = format!("{platform}:{}", user.to_lowercase());
        let bet_text = bet.clone().unwrap_or_default();
        // Ronda de ruleta abierta: sumarse no tiene cooldown (y se puede cambiar la apuesta)
        if game == "roulette" {
            let open = self.current.as_mut().filter(|c| c.item.game == "roulette" && c.phase == "betting").map(|c| &mut c.item);
            if let Some(round) = open.or_else(|| self.queue.iter_mut().find(|q| q.game == "roulette")) {
                if let Some(own) = round.bets.iter_mut().find(|b| b.key == key) {
                    own.bet = bet_text;
                    self.changed = true;
                    return true;
                }
                if !test && !charge(user, platform) {
                    self.log(format!("△ @{user} no tiene puntos suficientes para jugar"));
                    return false;
                }
                let line = format!("○ @{user} apuesta {}", bet_label(&bet_text));
                round.bets.push(Bet { key, user: user.to_string(), platform: platform.to_string(), bet: bet_text, paid: if test { 0 } else { self.cost } });
                self.log(line);
                self.changed = true;
                return true;
            }
        }
        if !(moderator || test) {
            let cooldown = self.settings["user_cooldown"].as_f64().unwrap_or(30.0);
            let left = cooldown - (now - self.last_play.get(&key).copied().unwrap_or(f64::NEG_INFINITY));
            if left > 0.0 {
                self.log(format!("△ @{user} en cooldown ({} s)", left as i64 + 1));
                return false;
            }
            if self.queue.iter().any(|q| q.key == key) || self.current.as_ref().is_some_and(|c| c.item.key == key) {
                return false;
            }
        }
        if self.queue.len() as i64 >= self.settings["max_queue"].as_i64().unwrap_or(5) && !test {
            self.log(format!("△ Mesa llena: no entró la partida de @{user}"));
            return false;
        }
        // Si jugar cuesta puntos, se cobra recién acá: cuando ya se sabe que la partida entra
        if !test && !charge(user, platform) {
            self.log(format!("△ @{user} no tiene puntos suficientes para jugar"));
            return false;
        }
        self.last_play.insert(key.clone(), now);
        let paid = if test { 0 } else { self.cost };
        let (user, platform) = (user.to_string(), platform.to_string());
        let (bets, paid) = if game == "roulette" {
            (vec![Bet { key: key.clone(), user: user.clone(), platform: platform.clone(), bet: bet_text, paid }], 0)
        } else {
            (Vec::new(), paid)
        };
        self.queue.push(Item { game: game.to_string(), user, platform, key, paid, bets });
        self.changed = true;
        if self.current.is_none() {
            self.next(now);
        }
        true
    }

    fn next(&mut self, now: f64) {
        self.current = None;
        self.changed = true;
        if self.queue.is_empty() {
            return;
        }
        let item = self.queue.remove(0);
        self.seq += 1;
        match item.game.as_str() {
            "slots" => self.start_slots(item, now),
            "roulette" => self.start_roulette(item, now),
            _ => self.start_blackjack(item, now),
        }
    }

    /// Cuatro veces por segundo.
    pub fn tick(&mut self, now: f64) {
        let Some(cur) = self.current.as_mut() else { return };
        let game = cur.item.game.clone();
        let phase = cur.phase.clone();
        if game == "roulette" && phase == "betting" {
            let left = (cur.closes - now + 0.999).max(0.0) as i64;
            if left != cur.left {
                cur.left = left;
                self.changed = true;
            }
            if now >= cur.closes {
                self.spin_roulette(now);
            }
        } else if game == "blackjack" && phase == "playing" {
            let left = (cur.deadline - now + 0.999).max(0.0) as i64;
            let expired = now >= cur.deadline;
            let user = cur.item.user.clone();
            if left != cur.left {
                cur.left = left;
                self.changed = true;
            }
            if expired {
                self.log(format!("△ @{user} no contestó: se planta"));
                self.bj_stand(now);
            }
        } else if game == "blackjack" && phase == "dealer" {
            if now >= cur.next_step {
                self.dealer_step(now);
            }
        } else if cur.until.is_some_and(|until| now >= until) {
            self.next(now);
        }
    }

    pub fn cancel_current(&mut self, now: f64) {
        if let Some(cur) = &self.current {
            let line = format!("△ Partida de {} cancelada", game_name(&cur.item.game).to_lowercase());
            self.log(line);
        }
        self.refund_current();
        self.next(now);
    }

    pub fn clear(&mut self) {
        self.refund_current();
        self.refunds.extend(self.queue.drain(..).flat_map(|q| q.refunds()));
        self.current = None;
        self.changed = true;
    }

    /// Devuelve lo pagado si la partida que está en la mesa todavía no tiene resultado.
    fn refund_current(&mut self) {
        if let Some(cur) = self.current.as_ref().filter(|c| matches!(c.phase.as_str(), "betting" | "playing" | "dealer")) {
            self.refunds.extend(cur.item.refunds());
        }
    }

    fn win(&mut self, platform: &str, user: &str) {
        *self.wins.entry(user.to_string()).or_default() += 1;
        self.won.push((platform.to_string(), user.to_string()));
    }

    pub fn top_winners(&self, count: usize) -> Vec<(String, u32)> {
        let mut rows: Vec<(String, u32)> = self.wins.iter().map(|(u, n)| (u.clone(), *n)).collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        rows.truncate(count);
        rows
    }

    pub fn reset_winners(&mut self) {
        self.wins.clear();
    }

    fn symbols(&mut self) -> Vec<Value> {
        if self.settings["slot_symbols"] == "emotes" {
            let pool: Vec<&(String, String)> = self.emotes.iter().filter(|e| !e.1.is_empty()).collect();
            if pool.len() >= 6 {
                return pool.choose_multiple(&mut self.rng, 6).map(|e| json!({ "t": e.0, "url": e.1 })).collect();
            }
        }
        KANJI_SYMBOLS.iter().map(|k| json!({ "t": k })).collect()
    }

    fn start_slots(&mut self, item: Item, now: f64) {
        let luck = self.settings["slots_luck"].as_f64().unwrap_or(0.06);
        let reels = if self.rng.random::<f64>() < luck {
            // Un empujoncito para que el triple no sea imposible
            [self.rng.random_range(0..6); 3]
        } else {
            [self.rng.random_range(0..6), self.rng.random_range(0..6), self.rng.random_range(0..6)]
        };
        let outcome = slots_outcome(reels);
        let symbols = self.symbols();
        let names: Vec<&str> = reels.iter().map(|r| symbols[*r]["t"].as_str().unwrap_or("")).collect();
        let text = match outcome {
            "jackpot" => "¡PREMIO MAYOR!",
            "win" => "ganó",
            "pair" => "casi",
            _ => "nada",
        };
        let line = format!("○ Tragamonedas de @{}: {} — {text}", item.user, names.join(" "));
        if matches!(outcome, "jackpot" | "win") {
            self.win(&item.platform, &item.user);
        }
        self.log(line);
        self.current = Some(Current { item, id: self.seq, symbols, reels, outcome: outcome.to_string(), phase: "spin".into(), until: Some(now + SPIN_SECONDS + SLOTS_RESULT_SECONDS), ..Default::default() });
        self.changed = true;
    }

    fn start_roulette(&mut self, item: Item, now: f64) {
        let seconds = self.settings["roulette_seconds"].as_i64().unwrap_or(20);
        self.log(format!("○ Ruleta abierta por @{} ({seconds} s para apostar)", item.user));
        self.current = Some(Current { item, id: self.seq, phase: "betting".into(), closes: now + seconds as f64, left: seconds, ..Default::default() });
        self.changed = true;
    }

    fn spin_roulette(&mut self, now: f64) {
        let n = self.rng.random_range(0..37);
        let Some(cur) = self.current.as_mut() else { return };
        let lucky: Vec<(String, String)> = cur.item.bets.iter().filter(|b| bet_wins(&b.bet, n)).map(|b| (b.platform.clone(), b.user.clone())).collect();
        let winners: Vec<String> = lucky.iter().map(|(_, u)| u.clone()).collect();
        cur.phase = "spin".into();
        cur.number = n;
        cur.color = number_color(n).to_string();
        cur.winners = winners.clone();
        cur.until = Some(now + WHEEL_SECONDS + ROULETTE_RESULT_SECONDS);
        let color = match number_color(n) {
            "red" => "rojo",
            "black" => "negro",
            _ => "verde",
        };
        lucky.iter().for_each(|(platform, user)| self.win(platform, user));
        let who = if winners.is_empty() { "nadie".to_string() } else { winners.iter().map(|u| format!("@{u}")).collect::<Vec<_>>().join(", ") };
        self.log(format!("○ Ruleta: salió el {n} {color}. Acertaron: {who}"));
        self.changed = true;
    }

    fn start_blackjack(&mut self, item: Item, now: f64) {
        let mut deck: Vec<Card> = SUITS.iter().flat_map(|s| RANKS.iter().map(|r| (r.to_string(), s.to_string()))).collect();
        deck.shuffle(&mut self.rng);
        let player: Vec<Card> = deck.split_off(deck.len() - 2);
        let dealer: Vec<Card> = deck.split_off(deck.len() - 2);
        let timeout = self.timeout();
        self.log(format!("○ Blackjack de @{}: {} ({})", item.user, cards_text(&player), hand_value(&player)));
        let (natural, tie) = (hand_value(&player) == 21, hand_value(&dealer) == 21);
        self.current = Some(Current { item, id: self.seq, deck, player, dealer, phase: "playing".into(), deadline: now + timeout, left: timeout as i64, ..Default::default() });
        self.changed = true;
        if natural {
            self.finish_bj(if tie { "push" } else { "blackjack" }, now);
        }
    }

    fn bj_action(&mut self, key: &str, hit: bool, now: f64) {
        let timeout = self.timeout();
        let Some(cur) = self.current.as_mut().filter(|c| c.item.game == "blackjack" && c.phase == "playing" && c.item.key == key) else { return };
        if !hit {
            self.bj_stand(now);
            return;
        }
        if let Some(card) = cur.deck.pop() {
            cur.player.push(card);
        }
        cur.deadline = now + timeout;
        let value = hand_value(&cur.player);
        self.changed = true;
        if value > 21 {
            self.finish_bj("bust", now);
        } else if value == 21 {
            self.bj_stand(now);
        }
    }

    /// La banca da vuelta su carta y pide de a una hasta llegar a 17.
    fn bj_stand(&mut self, now: f64) {
        if let Some(cur) = self.current.as_mut() {
            cur.phase = "dealer".into();
            cur.next_step = now + DEALER_STEP_SECONDS;
            self.changed = true;
        }
    }

    fn dealer_step(&mut self, now: f64) {
        let Some(cur) = self.current.as_mut() else { return };
        if hand_value(&cur.dealer) < 17 {
            if let Some(card) = cur.deck.pop() {
                cur.dealer.push(card);
            }
            cur.next_step = now + DEALER_STEP_SECONDS;
            self.changed = true;
            return;
        }
        let (p, d) = (hand_value(&cur.player), hand_value(&cur.dealer));
        let result = if d > 21 || p > d {
            "win"
        } else if p == d {
            "push"
        } else {
            "lose"
        };
        self.finish_bj(result, now);
    }

    fn finish_bj(&mut self, result: &str, now: f64) {
        let Some(cur) = self.current.as_mut() else { return };
        cur.phase = "done".into();
        cur.result = Some(result.to_string());
        cur.until = Some(now + BJ_RESULT_SECONDS);
        let (platform, user) = (cur.item.platform.clone(), cur.item.user.clone());
        let line = format!(
            "○ Blackjack de @{user}: {} ({}) contra {} ({}) — {}",
            cards_text(&cur.player),
            hand_value(&cur.player),
            cards_text(&cur.dealer),
            hand_value(&cur.dealer),
            result_name(result)
        );
        if matches!(result, "win" | "blackjack") {
            self.win(&platform, &user);
        }
        self.log(line);
        self.changed = true;
    }

    pub fn state(&self) -> Value {
        let mut out = json!({
            "position": self.settings["position"].as_str().unwrap_or("bottom-right"),
            "style": self.settings["style"].as_str().unwrap_or("lacquer"),
            "queue": self.queue.len(),
            "game": null,
        });
        let Some(cur) = &self.current else { return out };
        out["game"] = json!(cur.item.game);
        out["id"] = json!(cur.id);
        out["user"] = json!(cur.item.user);
        out["phase"] = json!(cur.phase);
        match cur.item.game.as_str() {
            "slots" => {
                out["symbols"] = json!(cur.symbols);
                out["reels"] = json!(cur.reels);
                out["outcome"] = json!(cur.outcome);
            }
            "roulette" => {
                let bets = &cur.item.bets;
                let last: Vec<Value> = bets[bets.len().saturating_sub(5)..].iter().map(|b| json!({ "user": b.user, "bet": bet_label(&b.bet) })).collect();
                out["left"] = json!(cur.left);
                out["count"] = json!(bets.len());
                out["bets"] = json!(last);
                if cur.phase == "spin" {
                    out["number"] = json!(cur.number);
                    out["color"] = json!(cur.color);
                    out["winners"] = json!(cur.winners.iter().take(8).collect::<Vec<_>>());
                    out["winners_total"] = json!(cur.winners.len());
                }
            }
            _ => {
                let hidden = cur.phase == "playing";
                let card = |c: &Card| json!([c.0, c.1]);
                let mut dealer: Vec<Value> = cur.dealer.iter().map(card).collect();
                if hidden && dealer.len() > 1 {
                    dealer[1] = json!(["?", ""]);
                }
                out["player"] = json!(cur.player.iter().map(card).collect::<Vec<_>>());
                out["dealer"] = json!(dealer);
                out["player_value"] = json!(hand_value(&cur.player));
                out["dealer_value"] = json!(if hidden { hand_value(&cur.dealer[..1]) } else { hand_value(&cur.dealer) });
                out["left"] = json!(cur.left);
                out["result"] = json!(cur.result);
                out["result_text"] = json!(cur.result.as_deref().map_or("", result_name));
                out["hit_cmd"] = json!(self.commands("hit").first().cloned().unwrap_or_else(|| "!pedir".into()));
                out["stand_cmd"] = json!(self.commands("stand").first().cloned().unwrap_or_else(|| "!plantarse".into()));
            }
        }
        out
    }

    pub fn describe_queue(&self) -> Vec<String> {
        self.queue
            .iter()
            .map(|q| {
                let extra = if q.game == "roulette" && q.bets.len() > 1 { format!(" (+{} apuestas)", q.bets.len() - 1) } else { String::new() };
                format!("{} — @{}{extra}", game_name(&q.game), q.user)
            })
            .collect()
    }

    pub fn describe_current(&self) -> String {
        let Some(cur) = &self.current else { return String::new() };
        match (cur.item.game.as_str(), cur.phase.as_str()) {
            ("roulette", "betting") => format!("Ruleta: apuestas abiertas ({} s, {} apuestas)", cur.left, cur.item.bets.len()),
            ("blackjack", "playing") => format!("Blackjack de @{}: juega ({})", cur.item.user, hand_value(&cur.player)),
            (game, _) => format!("{} de @{}", game_name(game), cur.item.user),
        }
    }

    /// Una apuesta al azar para probar la ruleta desde la app.
    pub fn sample_bet(&mut self) -> String {
        ["red", "black", "even", "odd", "17"].choose(&mut self.rng).copied().unwrap_or("red").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Platform;

    fn engine() -> Casino {
        Casino::with_rng(default_settings(), StdRng::seed_from_u64(7))
    }

    fn chat(user: &str, text: &str) -> ChatMessage {
        ChatMessage::plain(Platform::Kick, user.into(), "#fff".into(), text.into(), vec![])
    }

    fn card(rank: &str) -> Card {
        (rank.to_string(), "♠".to_string())
    }

    #[test]
    fn entiende_las_apuestas() {
        assert_eq!(parse_bet("Rojo").as_deref(), Some("red"));
        assert_eq!(parse_bet("#17").as_deref(), Some("17"));
        assert_eq!(parse_bet("verde").as_deref(), Some("0"));
        assert_eq!(parse_bet("37"), None);
        assert_eq!(parse_bet("hola"), None);
        assert!(bet_wins("red", 1) && !bet_wins("red", 2));
        assert!(!bet_wins("even", 0) && bet_wins("odd", 3) && bet_wins("17", 17));
        assert_eq!(bet_label("0"), "verde (0)");
    }

    #[test]
    fn cuenta_las_manos_y_los_rodillos() {
        assert_eq!(hand_value(&[card("A"), card("K")]), 21);
        assert_eq!(hand_value(&[card("A"), card("A"), card("9")]), 21);
        assert_eq!(hand_value(&[card("K"), card("Q"), card("5")]), 25);
        assert_eq!(slots_outcome([0, 0, 0]), "jackpot");
        assert_eq!(slots_outcome([2, 2, 2]), "win");
        assert_eq!(slots_outcome([1, 2, 1]), "pair");
        assert_eq!(slots_outcome([1, 2, 3]), "lose");
    }

    #[test]
    fn el_tragamonedas_termina_solo_y_respeta_el_cooldown() {
        let mut e = engine();
        e.handle_chat(&chat("ana", "!slots"), 0.0, &mut |_, _| true);
        assert_eq!(e.state()["game"], "slots");
        e.tick(SPIN_SECONDS + SLOTS_RESULT_SECONDS + 0.1);
        assert_eq!(e.state()["game"], Value::Null);
        e.handle_chat(&chat("ana", "!slots"), 10.0, &mut |_, _| true);
        assert_eq!(e.state()["game"], Value::Null);
    }

    #[test]
    fn la_ruleta_junta_apuestas_y_gira_para_todos() {
        let mut e = engine();
        e.handle_chat(&chat("ana", "!ruleta rojo"), 0.0, &mut |_, _| true);
        e.handle_chat(&chat("beto", "!ruleta negro"), 1.0, &mut |_, _| true);
        e.handle_chat(&chat("cami", "!ruleta"), 1.0, &mut |_, _| true);
        assert_eq!(e.state()["count"], 2);
        e.tick(25.0);
        assert_eq!(e.state()["phase"], "spin");
    }

    #[test]
    fn solo_el_que_empezo_juega_el_blackjack() {
        let mut e = engine();
        e.handle_chat(&chat("ana", "!bj"), 0.0, &mut |_, _| true);
        if e.state()["phase"] == "playing" {
            e.handle_chat(&chat("beto", "!plantarse"), 1.0, &mut |_, _| true);
            assert_eq!(e.state()["phase"], "playing");
            assert_eq!(e.state()["dealer"][1][0], "?");
            e.handle_chat(&chat("ana", "!plantarse"), 1.0, &mut |_, _| true);
            assert_eq!(e.state()["phase"], "dealer");
            let mut step = 3.0;
            while e.state()["phase"] == "dealer" && step < 30.0 {
                e.tick(step);
                step += 1.0;
            }
            assert_eq!(e.state()["phase"], "done");
        }
    }

    #[test]
    fn cada_apuesta_de_la_ruleta_se_cobra_una_vez_y_se_devuelve_si_se_cancela() {
        let mut e = engine();
        e.cost = 50;
        let mut charged = Vec::new();
        for (user, text) in [("ana", "!ruleta rojo"), ("beto", "!ruleta negro"), ("beto", "!ruleta par")] {
            e.handle_chat(&chat(user, text), 0.0, &mut |u, _| {
                charged.push(u.to_string());
                true
            });
        }
        assert_eq!(charged, ["ana", "beto"], "cambiar la apuesta no se vuelve a cobrar");
        e.handle_chat(&chat("cami", "!ruleta rojo"), 1.0, &mut |_, _| false);
        assert_eq!(e.state()["count"], 2, "sin puntos no se suma a la ronda");
        e.handle_chat(&chat("dani", "!slots"), 1.0, &mut |_, _| true);
        e.clear();
        let back = |user: &str| ("kick".to_string(), user.to_string(), 50);
        assert_eq!(e.take_refunds(), [back("ana"), back("beto"), back("dani")]);
        // Con el resultado a la vista ya no se devuelve
        e.handle_chat(&chat("eva", "!slots"), 2.0, &mut |_, _| true);
        e.cancel_current(3.0);
        assert!(e.take_refunds().is_empty());
    }

    #[test]
    fn sin_puntos_no_se_juega_y_la_cola_tiene_tope() {
        let mut e = engine();
        e.handle_chat(&chat("ana", "!slots"), 0.0, &mut |_, _| false);
        assert_eq!(e.state()["game"], Value::Null);
        e.settings["max_queue"] = json!(1);
        e.handle_chat(&chat("beto", "!slots"), 0.0, &mut |_, _| true);
        e.handle_chat(&chat("cami", "!slots"), 0.0, &mut |_, _| true);
        e.handle_chat(&chat("dani", "!slots"), 0.0, &mut |_, _| true);
        assert_eq!(e.describe_queue().len(), 1);
    }
}

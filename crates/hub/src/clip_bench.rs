//! Banco de prueba de la detección: chats sintéticos con momentos conocidos y ruido conocido, y chats reales
//! (públicos, sin nombres) con momentos agregados encima. Mide cuántos momentos se encuentran y cuántas
//! veces se avisa de algo que no era.
//!
//! `cargo test -p hub banco_de_deteccion -- --nocapture` imprime la tabla.

use crate::clip_vod::{find_peaks, measure, samples_of};
use crate::clipper::{default_settings, ClipEvent, Clipper, SourceState};
use serde_json::json;

type Line = (f64, String, String);

/// Siempre los mismos números: la medición se repite igual.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn unit(&mut self) -> f64 {
        (self.next() % 1_000_000) as f64 / 1e6
    }

    fn pick<'a>(&mut self, list: &[&'a str]) -> &'a str {
        list[self.next() as usize % list.len()]
    }
}

const TALK: [&str; 16] = ["hola que onda", "que juego es", "mira vos", "no sabia eso", "cuanto falta", "jugá otra", "yo tambien", "buen server", "de donde sos", "que mouse usas", "a ver", "dale", "si", "no creo", "saludos desde rosario", "ayer no pude ver"];
const REACT: [&str; 12] = ["JAJAJAJA", "jajaja no", "KEKW", "NOOOOO", "QUE FUE ESO", "W", "clip", "nooo jsjsjs", "😂😂😂", "ajajaj", "POG", "que acaba de pasar"];

/// Lo que pasa en un caso: gente, cuántos mensajes por segundo de fondo y dónde están los momentos.
struct Case {
    name: &'static str,
    chat: Vec<Line>,
    events: Vec<f64>,
    seconds: f64,
}

struct Builder {
    dice: Dice,
    chat: Vec<Line>,
    seconds: f64,
}

impl Builder {
    fn new(seed: u64, seconds: f64, users: u64, rate: f64) -> Self {
        let mut builder = Builder { dice: Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1), chat: Vec::new(), seconds };
        let mut t = 0.0;
        while t < seconds {
            let user = builder.dice.next() % users;
            let text = builder.dice.pick(&TALK);
            builder.chat.push((t, format!("u{user}"), text.to_string()));
            t += -(1.0 - builder.dice.unit()).ln() / rate;
        }
        builder
    }

    /// Una reacción de verdad: `people` personas distintas en unos segundos, con algo de retraso.
    fn reaction(&mut self, at: f64, people: u64, users: u64) {
        let lag = 3.0 + self.dice.unit() * 7.0;
        for person in 0..people {
            let t = at + lag + self.dice.unit() * self.dice.unit() * 12.0;
            let text = self.dice.pick(&REACT);
            let user = (person + at as u64) % users.max(people);
            self.chat.push((t, format!("u{user}"), text.to_string()));
        }
    }

    /// `count` mensajes repartidos en `span` segundos.
    fn burst(&mut self, at: f64, span: f64, count: u64, user: impl Fn(u64) -> String, texts: &[&str]) {
        for i in 0..count {
            let t = at + self.dice.unit() * span;
            let text = self.dice.pick(texts);
            self.chat.push((t, user(i), text.to_string()));
        }
    }

    fn done(mut self, name: &'static str, events: Vec<f64>) -> Case {
        self.chat.sort_by(|a, b| a.0.total_cmp(&b.0));
        Case { name, chat: self.chat, events, seconds: self.seconds }
    }
}

const MOMENTS: [f64; 5] = [400.0, 900.0, 1500.0, 2200.0, 3000.0];
/// Donde cae el ruido: lejos de los momentos.
const NOISE: [f64; 5] = [650.0, 1200.0, 1850.0, 2600.0, 3350.0];
const LENGTH: f64 = 3600.0;

fn with_moments(name: &'static str, seed: u64, users: u64, rate: f64, people: u64, noise: impl Fn(&mut Builder, f64)) -> Case {
    let mut b = Builder::new(seed, LENGTH, users, rate);
    for at in MOMENTS {
        b.reaction(at, people, users);
    }
    for at in NOISE {
        noise(&mut b, at);
    }
    b.done(name, MOMENTS.to_vec())
}

fn synthetic() -> Vec<Case> {
    let nothing = |_: &mut Builder, _: f64| {};
    let mut cases = vec![
        with_moments("canal chico", 1, 12, 0.08, 6, nothing),
        with_moments("canal mediano", 2, 150, 1.0, 40, nothing),
        with_moments("canal enorme", 3, 5000, 25.0, 700, nothing),
        // Lo difícil: pocos reaccionan y el salto es chico
        with_moments("reacción tibia", 16, 150, 1.0, 16, nothing),
        with_moments("tibia, chat rápido", 17, 800, 5.0, 60, nothing),
        with_moments("uno spamea emotes", 4, 150, 1.0, 40, |b, at| b.burst(at, 8.0, 80, |_| "spam".into(), &["KEKW KEKW", "JAJAJA", "POG"])),
        with_moments("tres spamean", 5, 40, 0.3, 15, |b, at| b.burst(at, 10.0, 60, |i| format!("spam{}", i % 3), &["W", "KEKW", "NOOO"])),
        with_moments("bots y comandos", 6, 150, 1.0, 40, |b, at| {
            b.burst(at, 6.0, 30, |i| ["Nightbot", "StreamElements", "Streamlabs", "Fossabot", "Moobot"][i as usize % 5].into(), &["Seguime en mis redes: https://example.test !!!", "Sorteo activo, escribí !sorteo para participar", "GG WP"]);
            b.burst(at, 6.0, 40, |i| format!("u{i}"), &["!puntos", "!cancion", "!uptime"]);
        }),
        with_moments("sorteo por palabra", 7, 150, 1.0, 40, |b, at| b.burst(at, 15.0, 120, |i| format!("u{i}"), &["1"])),
        with_moments("raid", 8, 150, 1.0, 40, |b, at| b.burst(at, 12.0, 120, |i| format!("r{i}"), &["RAID RAID", "hola raid de pepe", "holaa", "buenas!!"])),
        with_moments("copia y pega", 9, 150, 1.0, 40, |b, at| b.burst(at, 10.0, 70, |i| format!("u{i}"), &["ESTE STREAM ESTA PATROCINADO POR MI ABUELA, SI NO COPIAS ESTO SOS BOT"])),
        with_moments("saludos al llegar", 10, 150, 1.0, 40, |b, at| b.burst(at, 15.0, 90, |i| format!("u{i}"), &["holaa", "buenas noches", "saludos!!", "HOLA"])),
    ];
    // Arranque y final: todos saludan y todos se despiden
    let mut b = Builder::new(11, LENGTH, 150, 1.0);
    for at in MOMENTS {
        b.reaction(at, 40, 150);
    }
    b.burst(5.0, 60.0, 300, |i| format!("u{}", i % 150), &["holaa", "HOLA", "buenas", "llegué"]);
    b.burst(LENGTH - 60.0, 50.0, 300, |i| format!("u{}", i % 150), &["chau", "gg", "nos vemos", "buenas noches"]);
    cases.push(b.done("arranque y final", MOMENTS.to_vec()));
    // Doce minutos de «ya volvemos» y el chat que vuelve a su ritmo
    let mut b = Builder::new(14, LENGTH, 150, 1.0);
    b.chat.retain(|m| !(1700.0..2420.0).contains(&m.0));
    for at in [400.0, 900.0, 1500.0, 3000.0, 3400.0] {
        b.reaction(at, 40, 150);
    }
    cases.push(b.done("pausa y vuelta", vec![400.0, 900.0, 1500.0, 3000.0, 3400.0]));
    // Una final: doce minutos con el chat a cuatro veces lo de siempre, y el gol adentro
    let mut b = Builder::new(15, LENGTH, 300, 1.0);
    b.burst(1400.0, 720.0, 2200, |i| format!("u{}", (i * 7) % 300), &TALK);
    for at in [400.0, 900.0, 1750.0, 2600.0, 3200.0] {
        b.reaction(at, 90, 300);
    }
    cases.push(b.done("final larga", vec![400.0, 900.0, 1750.0, 2600.0, 3200.0]));
    // Un canal en el que no pasa nada
    cases.push(Builder::new(12, LENGTH, 150, 1.0).done("sin momentos", Vec::new()));
    cases.push(Builder::new(13, LENGTH, 4, 0.02).done("chat casi vacío", Vec::new()));
    cases
}

/// Chats reales (sin nombres ni menciones), con cinco reacciones agregadas encima.
fn recorded() -> Vec<Case> {
    [("real, en inglés", include_str!("../testdata/chat/en.tsv")), ("real, en castellano", include_str!("../testdata/chat/es.tsv"))]
        .into_iter()
        .enumerate()
        .map(|(index, (name, text))| {
            let chat: Vec<Line> = text.lines().filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                Some((parts.next()?.parse().ok()?, parts.next()?.to_string(), parts.next()?.to_string()))
            }).collect();
            let seconds = chat.last().map_or(0.0, |l| l.0) + 10.0;
            let users = chat.iter().map(|l| l.1.as_str()).collect::<std::collections::HashSet<_>>().len() as u64;
            // La reacción suma a una cuarta parte de la gente que escribió en todo el stream, con topes
            let people = (users / 12).clamp(6, 60);
            let events: Vec<f64> = (1..=5).map(|i| (seconds * f64::from(i) / 6.0).floor()).collect();
            let mut b = Builder { dice: Dice(77 + index as u64), chat, seconds };
            for at in &events {
                b.reaction(*at, people, users);
            }
            b.done(name, events)
        })
        .collect()
}

#[derive(Default, Clone, Copy)]
struct Score {
    hits: usize,
    events: usize,
    alarms: usize,
    false_alarms: usize,
}

impl Score {
    fn add(&mut self, other: Score) {
        self.hits += other.hits;
        self.events += other.events;
        self.alarms += other.alarms;
        self.false_alarms += other.false_alarms;
    }

    fn text(self) -> String {
        format!("{}/{} momentos, {} avisos de más", self.hits, self.events, self.false_alarms)
    }
}

/// `found`: dónde se avisó, en segundos del video. Vale si cae entre 15 s antes y 30 después del momento.
fn score(found: &[f64], events: &[f64]) -> Score {
    let near = |f: f64, e: f64| (e - 15.0..=e + 30.0).contains(&f);
    let hits = events.iter().filter(|e| found.iter().any(|f| near(*f, **e))).count();
    let false_alarms = found.iter().filter(|f| !events.iter().any(|e| near(**f, *e))).count();
    Score { hits, events: events.len(), alarms: found.len(), false_alarms }
}

/// El análisis de un video que ya terminó.
fn after_the_stream(case: &Case) -> Score {
    let samples = samples_of(&case.chat, 0.0, case.seconds);
    let found: Vec<f64> = find_peaks(&samples, "normal").iter().map(|p| p.t).collect();
    score(&found, &case.events)
}

/// Un VOD de Kick no trae el chat entero: cada pedido da hasta 5 s o 25 mensajes, uno cada `step` segundos.
fn kick_vod(case: &Case, step: f64) -> Score {
    let mut samples = Vec::new();
    let mut low = 0;
    for i in 0.. {
        let t = f64::from(i) * step;
        if t >= case.seconds {
            break;
        }
        while case.chat.get(low).is_some_and(|m| m.0 < t) {
            low += 1;
        }
        let high = low + case.chat[low..].partition_point(|m| m.0 < t + 5.0);
        let page = &case.chat[low..high.min(low + 25)];
        let cursor = (page.len() == 25).then(|| page[24].0);
        let (rate, people) = measure(page, t, cursor);
        samples.push((t, rate, people));
    }
    let found: Vec<f64> = find_peaks(&samples, "normal").iter().map(|p| p.t).collect();
    score(&found, &case.events)
}

/// Lo que se lleva quien pide los cinco mejores.
fn best_five(case: &Case) -> Score {
    if case.events.is_empty() {
        return Score::default();
    }
    let samples = samples_of(&case.chat, 0.0, case.seconds);
    let found: Vec<f64> = crate::clip_vod::combine(&find_peaks(&samples, "normal"), &[], "5").iter().map(|p| p.t).collect();
    // `combine` corre la hora al comienzo de la reacción
    score(&found, &case.events)
}

/// El vivo: el chat entra de a poco y se mira una vez por segundo.
fn live(case: &Case) -> Score {
    let mut settings = default_settings();
    settings["folder"] = json!(std::env::temp_dir().join("hub_banco_sin_uso").display().to_string());
    let mut engine = Clipper::new(settings);
    let _ = engine.watch("banco", "best");
    let mut state = SourceState::starting("kick:banco", "banco");
    (state.live, state.delay) = (true, 0.0);
    engine.on_event(ClipEvent::Source(state), 0.0);
    let (mut found, mut next, base) = (Vec::new(), 0, 1_000_000.0);
    for second in 0..case.seconds as usize + 20 {
        let now = base + second as f64;
        while let Some((t, user, text)) = case.chat.get(next).filter(|l| l.0 <= second as f64) {
            engine.on_event(ClipEvent::Chat { source: "kick:banco".into(), user: user.clone(), text: text.clone(), at: base + t }, now);
            next += 1;
        }
        engine.tick(now);
        found.extend(engine.pending.drain(..).map(|m| m.t - base));
    }
    score(&found, &case.events)
}

#[test]
fn banco_de_deteccion() {
    let (mut vod, mut on_air, mut top) = (Score::default(), Score::default(), Score::default());
    let (mut every10, mut every5) = (Score::default(), Score::default());
    println!("{:<22} | {:<34} | en vivo", "caso", "video terminado");
    for case in synthetic().into_iter().chain(recorded()) {
        let (a, b, c) = (after_the_stream(&case), live(&case), best_five(&case));
        println!("{:<22} | {:<34} | {:<34} | los 5 mejores: {}/{}", case.name, a.text(), b.text(), c.hits, c.alarms);
        top.add(c);
        let (ten, five) = (kick_vod(&case, 10.0), kick_vod(&case, 5.0));
        println!("{:<22} | Kick cada 10 s: {:<34} | cada 5 s: {}", "", ten.text(), five.text());
        every10.add(ten);
        every5.add(five);
        vod.add(a);
        on_air.add(b);
    }
    let rates = |s: Score| (s.hits as f64 / s.events as f64, (s.alarms - s.false_alarms) as f64 / s.alarms.max(1) as f64);
    let ((vr, vp), (lr, lp)) = (rates(vod), rates(on_air));
    println!("video terminado: encuentra {:.0} %, acierta {:.0} %\nen vivo: encuentra {:.0} %, acierta {:.0} %", vr * 100.0, vp * 100.0, lr * 100.0, lp * 100.0);
    for (name, s) in [("10", every10), ("5", every5)] {
        let (r, p) = rates(s);
        println!("VOD de Kick cada {name} s: encuentra {:.0} %, acierta {:.0} %", r * 100.0, p * 100.0);
    }
    println!("de los 5 mejores de cada caso con momentos: {} de {} son reales", top.alarms - top.false_alarms, top.alarms);
    // Pisos de lo medido el 01/01/2027: un cambio de umbral que baje de acá es un retroceso
    assert!(vr >= 0.98 && vp >= 0.65, "video terminado: {vr:.2} {vp:.2}");
    assert!(lr >= 0.95 && lp >= 0.58, "en vivo: {lr:.2} {lp:.2}");
    let (kr, kp) = rates(every5);
    assert!(kr >= 0.98 && kp >= 0.65, "VOD de Kick: {kr:.2} {kp:.2}");
    assert!(top.false_alarms <= 1 && top.alarms >= 80, "los 5 mejores: {} de {}", top.alarms - top.false_alarms, top.alarms);
}

//! Chat y alertas de Twitch por IRC anónimo (sin cuenta), como `connectTwitch` con tmi.js.
//!
//! Se conecta a `wss://irc-ws.chat.twitch.tv` como `justinfan<número>` (solo lectura) y pide los
//! tags para tener colores, insignias, emotes y los USERNOTICE (subs, regalos, raids).

use crate::alerts::AlertInput;
use crate::bus::Bus;
use crate::events::{channel_name, string_to_color, ChatMessage, Reply, Platform};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

const IRC_URL: &str = "wss://irc-ws.chat.twitch.tv:443";

/// Conecta y reconecta solo (5 s, duplicando hasta 1 min). Abortar el handle corta la conexión.
pub fn spawn(bus: Bus, channel: String) -> JoinHandle<()> {
    tokio::spawn(async move {
        let channel = channel_name(&channel, "twitch.tv").to_lowercase();
        if channel.is_empty() {
            return;
        }
        let mut delay = Duration::from_secs(5);
        let mut bombs = GiftBombs::default();
        loop {
            bus.set_platform(Platform::Twitch, false, "");
            match run(&bus, &channel, &mut delay, &mut bombs).await {
                Ok(()) => {
                    bus.set_platform(Platform::Twitch, false, format!("Se cortó la conexión. Reintenta en {} s.", delay.as_secs()));
                    bus.log("△ [Twitch] Se cortó la conexión; reconectando");
                }
                Err(e) => {
                    let secs = delay.as_secs();
                    bus.set_platform(Platform::Twitch, false, format!("{e}. Reintenta en {secs} s."));
                    bus.log(format!("△ [Twitch] {e}. Reintentando en {secs} s"));
                }
            }
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(60));
        }
    })
}

enum LineAction {
    Continue,
    Send(String),
    Reconnect,
}

async fn connect_irc(
    channel: &str,
) -> Result<tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>, String> {
    let connecting = tokio::time::timeout(Duration::from_secs(20), tokio_tungstenite::connect_async(IRC_URL));
    let (mut ws, _) = connecting.await.map_err(|_| "Twitch no respondió".to_string())?.map_err(|e| format!("No se pudo conectar ({e})"))?;
    let nick = format!("justinfan{}", rand::random::<u32>() % 80_000 + 10_000);
    for line in [
        "CAP REQ :twitch.tv/tags twitch.tv/commands".to_string(),
        "PASS SCHMOOPIIE".to_string(),
        format!("NICK {nick}"),
        format!("JOIN #{channel}"),
    ] {
        ws.send(Message::text(line)).await.map_err(|e| format!("No se pudo entrar al chat ({e})"))?;
    }
    Ok(ws)
}

fn handle_irc_line(
    line: &IrcLine,
    bus: &Bus,
    channel: &str,
    delay: &mut Duration,
    bombs: &mut GiftBombs,
) -> Result<LineAction, String> {
    match line.command.as_str() {
        "PING" => return Ok(LineAction::Send(format!("PONG :{}", line.trailing().unwrap_or("tmi.twitch.tv")))),
        "RECONNECT" => return Ok(LineAction::Reconnect),
        // Fin de la lista de nombres: ya estamos en el canal
        "366" => {
            *delay = Duration::from_secs(5);
            bus.set_platform(Platform::Twitch, true, "");
            bus.log(format!("○ [Twitch] Conectado al chat de {channel}"));
        }
        "NOTICE" => {
            let text = line.trailing().unwrap_or("").to_string();
            if let Some(err) = notice_error(line.tag("msg-id"), &text) {
                return Err(err);
            }
        }
        _ => {
            for out in translate(line, bombs, Instant::now()) {
                match out {
                    Out::Chat(m) => bus.chat(m),
                    Out::Alert(a) => bus.alert(a, true),
                }
            }
        }
    }
    Ok(LineAction::Continue)
}

async fn run(bus: &Bus, channel: &str, delay: &mut Duration, bombs: &mut GiftBombs) -> Result<(), String> {
    let ws = connect_irc(channel).await?;
    let (mut tx, mut rx) = ws.split();

    // Twitch manda PING cada ~5 min; si en 6 min no llegó nada, la conexión está muerta.
    let mut last_seen = Instant::now();
    let mut watchdog = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            _ = watchdog.tick() => {
                if last_seen.elapsed() > Duration::from_secs(360) {
                    return Err("Twitch dejó de responder".into());
                }
            }
            frame = rx.next() => {
                let text = match frame {
                    Some(Ok(Message::Text(t))) => t.to_string(),
                    Some(Ok(Message::Ping(p))) => { let _ = tx.send(Message::Pong(p)).await; continue; }
                    Some(Ok(Message::Close(_))) | None => return Ok(()),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(format!("Se cortó el chat ({e})")),
                };
                last_seen = Instant::now();
                // Un frame puede traer varias líneas
                for raw in text.split("\r\n").filter(|l| !l.is_empty()) {
                    let Some(line) = parse_line(raw) else { continue };
                    match handle_irc_line(&line, bus, channel, delay, bombs)? {
                        LineAction::Continue => {}
                        LineAction::Send(pong) => { let _ = tx.send(Message::text(pong)).await; }
                        LineAction::Reconnect => return Ok(()),
                    }
                }
            }
        }
    }
}

/// Avisos de Twitch que impiden leer el canal.
fn notice_error(msg_id: &str, text: &str) -> Option<String> {
    match msg_id {
        "msg_channel_suspended" => Some("El canal de Twitch está suspendido".into()),
        "msg_banned" => Some("Twitch no deja leer este canal".into()),
        _ if text.contains("Login authentication failed") => Some(format!("Twitch rechazó la conexión ({text})")),
        _ => None,
    }
}

/// Una línea de IRC con los tags de Twitch.
#[derive(Debug, Default)]
pub struct IrcLine {
    pub tags: HashMap<String, String>,
    /// El nick de `:nick!user@host`.
    pub nick: String,
    pub command: String,
    pub params: Vec<String>,
}

impl IrcLine {
    pub fn tag(&self, key: &str) -> &str {
        self.tags.get(key).map(String::as_str).unwrap_or("")
    }

    /// El último parámetro (el texto después de " :").
    pub fn trailing(&self) -> Option<&str> {
        self.params.last().map(String::as_str)
    }
}

/// Los valores de los tags vienen escapados: `\s` espacio, `\:` punto y coma, `\\` barra.
fn unescape_tag(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some(':') => out.push(';'),
            Some('\\') => out.push('\\'),
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

pub fn parse_line(raw: &str) -> Option<IrcLine> {
    let mut rest = raw.trim_end_matches(['\r', '\n']);
    let mut line = IrcLine::default();
    if let Some(r) = rest.strip_prefix('@') {
        let (tags, after) = r.split_once(' ')?;
        for pair in tags.split(';') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            line.tags.insert(k.to_string(), unescape_tag(v));
        }
        rest = after;
    }
    if let Some(r) = rest.strip_prefix(':') {
        let (prefix, after) = r.split_once(' ')?;
        line.nick = prefix.split('!').next().unwrap_or("").to_string();
        rest = after;
    }
    let (command, mut params) = match rest.split_once(' ') {
        Some((c, p)) => (c, p),
        None => (rest, ""),
    };
    if command.is_empty() {
        return None;
    }
    line.command = command.to_string();
    while !params.is_empty() {
        if let Some(t) = params.strip_prefix(':') {
            line.params.push(t.to_string());
            break;
        }
        match params.split_once(' ') {
            Some((p, r)) => {
                line.params.push(p.to_string());
                params = r;
            }
            None => {
                line.params.push(params.to_string());
                break;
            }
        }
    }
    Some(line)
}

/// Regalos masivos (submysterygift): Twitch manda además un subgift por cada sub regalada.
/// Se anuncia solo el total; cada pendiente vence al minuto para no tragarse alertas futuras.
/// Port de `gift_bombs.js`.
#[derive(Default)]
pub struct GiftBombs {
    pending: HashMap<String, (u32, Instant)>,
}

impl GiftBombs {
    const TIMEOUT: Duration = Duration::from_secs(60);

    pub fn add(&mut self, user: &str, count: u32, now: Instant) {
        if user.is_empty() {
            return;
        }
        let key = user.to_lowercase();
        let current = self.count(&key, now);
        self.pending.insert(key, (current + count.max(1), now + Self::TIMEOUT));
    }

    pub fn consume(&mut self, user: &str, now: Instant) -> bool {
        let key = user.to_lowercase();
        if self.count(&key, now) == 0 {
            return false;
        }
        let entry = self.pending.get_mut(&key).expect("count > 0");
        entry.0 -= 1;
        if entry.0 == 0 {
            self.pending.remove(&key);
        }
        true
    }

    pub fn count(&mut self, user: &str, now: Instant) -> u32 {
        let key = user.to_lowercase();
        match self.pending.get(&key) {
            Some((n, until)) if *until > now => *n,
            Some(_) => {
                self.pending.remove(&key);
                0
            }
            None => 0,
        }
    }
}

pub enum Out {
    Chat(ChatMessage),
    Alert(AlertInput),
}

fn display_name(line: &IrcLine) -> String {
    let name = line.tag("display-name");
    if !name.is_empty() {
        return name.to_string();
    }
    let login = line.tag("login");
    if !login.is_empty() { login.to_string() } else { line.nick.clone() }
}

fn tag_num(line: &IrcLine, key: &str) -> f64 {
    line.tag(key).parse().unwrap_or(0.0)
}

/// Insignias como las que entiende el overlay del MultiChat.
fn badges(line: &IrcLine) -> Vec<Value> {
    let set: Vec<&str> = line.tag("badges").split(',').filter_map(|b| b.split('/').next()).collect();
    let mut out = Vec::new();
    for (badge, kind) in [("broadcaster", "broadcaster_twitch"), ("moderator", "moderator_twitch"), ("vip", "vip_twitch")] {
        if set.contains(&badge) {
            out.push(json!({ "type": kind }));
        }
    }
    if set.contains(&"subscriber") || set.contains(&"founder") || line.tag("subscriber") == "1" {
        out.push(json!({ "type": "subscriber_twitch" }));
    }
    out
}

/// `emotes=25:0-4,12-16/1902:6-10` -> nombre -> url. Las posiciones cuentan caracteres, no bytes.
fn native_emotes(tag: &str, message: &str) -> BTreeMap<String, String> {
    let chars: Vec<char> = message.chars().collect();
    let mut out = BTreeMap::new();
    for entry in tag.split('/').filter(|e| !e.is_empty()) {
        let Some((id, ranges)) = entry.split_once(':') else { continue };
        let Some((start, end)) = ranges.split(',').next().and_then(|r| r.split_once('-')) else { continue };
        let (Ok(start), Ok(end)) = (start.parse::<usize>(), end.parse::<usize>()) else { continue };
        if start > end || end >= chars.len() {
            continue;
        }
        let name: String = chars[start..=end].iter().collect();
        out.insert(name, format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/2.0"));
    }
    out
}

/// Los que ofrece Twitch en todos los canales, además de los terminados en «Cheer».
const CHEERMOTES: [&str; 31] = [
    "biblethump", "cheerwhal", "corgo", "uni", "showlove", "party", "seemsgood", "pride", "kappa", "frankerz", "heyguys", "dansgame", "elegiggle", "trihard", "kreygasm", "4head",
    "swiftrage", "notlikethis", "failfish", "vohiyo", "pjsalt", "mrdestructoid", "bday", "shamrock", "bitboss", "streamlabs", "muxy", "goal", "anon", "charity", "scoops",
];

/// Saca los "Cheer100" que forman los bits y deja solo el texto.
fn strip_cheers(message: &str) -> String {
    message
        .split_whitespace()
        .filter(|w| {
            let letters = w.trim_end_matches(|c: char| c.is_ascii_digit());
            let name = letters.to_ascii_lowercase();
            // Los de un canal terminan en «Cheer»; cualquier otra palabra con número («top10») es del mensaje
            !(letters.len() < w.len() && (name.ends_with("cheer") || CHEERMOTES.contains(&name.as_str())))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn twitch_alert(kind: &'static str, username: String, amount: Option<f64>, title: String, message: String) -> Out {
    Out::Alert(AlertInput { kind, platform: "twitch", username, amount, title, message, ..Default::default() })
}

fn translate_privmsg(line: &IrcLine) -> Vec<Out> {
    let message = line.trailing().unwrap_or("");
    // «/me saluda» llega envuelto; Twitch cuenta los emotes sobre el texto solo
    let message = message.strip_prefix("\u{1}ACTION ").map_or(message, |m| m.trim_end_matches('\u{1}')).to_string();
    let username = display_name(line);
    // Los bits llegan como mensaje con el tag "bits": van como alerta, no como chat
    if !line.tag("bits").is_empty() {
        let bits = tag_num(line, "bits");
        return vec![twitch_alert("bits", username, Some(bits), format!("¡Envió {bits} bits!"), strip_cheers(&message))];
    }
    let color = match line.tag("color") {
        "" => string_to_color(&line.nick),
        c => c.to_string(),
    };
    let emotes = native_emotes(line.tag("emotes"), &message);
    let mut msg = ChatMessage::plain(Platform::Twitch, username, color, message, badges(line));
    msg.native_emotes = Some(emotes);
    msg.reply_to = Reply::new(Some(line.tag("reply-parent-display-name")), Some(line.tag("reply-parent-msg-body")));
    vec![Out::Chat(msg)]
}

fn translate_usernotice(line: &IrcLine, bombs: &mut GiftBombs, now: Instant) -> Vec<Out> {
    let username = display_name(line);
    let message = line.trailing().unwrap_or("").to_string();
    match line.tag("msg-id") {
        "sub" => vec![twitch_alert("sub", username, None, "¡Se suscribió en Twitch!".into(), message)],
        "resub" => {
            let total = tag_num(line, "msg-param-cumulative-months").max(1.0);
            vec![twitch_alert("resub", username, Some(total), format!("¡{total} meses de suscripción!"), message)]
        }
        "submysterygift" => {
            let n = tag_num(line, "msg-param-mass-gift-count").max(1.0);
            bombs.add(&username, n as u32, now);
            vec![twitch_alert("gift", username, Some(n), format!("¡Regaló {n} suscripciones a la comunidad!"), String::new())]
        }
        "subgift" => {
            // Parte de un regalo masivo ya anunciado
            if bombs.consume(&username, now) {
                return vec![];
            }
            let to = line.tag("msg-param-recipient-display-name");
            vec![twitch_alert("gift", username, Some(1.0), format!("¡Regaló una suscripción a {to}!"), String::new())]
        }
        "raid" => {
            let n = tag_num(line, "msg-param-viewerCount").max(0.0);
            let raider = match line.tag("msg-param-displayName") {
                "" => username,
                r => r.to_string(),
            };
            vec![twitch_alert("raid", raider, Some(n), format!("¡Raid de {n} espectadores!"), String::new())]
        }
        _ => vec![],
    }
}

pub fn translate(line: &IrcLine, bombs: &mut GiftBombs, now: Instant) -> Vec<Out> {
    match line.command.as_str() {
        "PRIVMSG" => translate_privmsg(line),
        "USERNOTICE" => translate_usernotice(line, bombs, now),
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(out: Vec<Out>) -> ChatMessage {
        match out.into_iter().next() {
            Some(Out::Chat(m)) => m,
            _ => panic!("esperaba un mensaje"),
        }
    }

    fn alert(out: Vec<Out>) -> AlertInput {
        match out.into_iter().next() {
            Some(Out::Alert(a)) => a,
            _ => panic!("esperaba una alerta"),
        }
    }

    #[test]
    fn parsea_tags_prefijo_y_texto() {
        let l = parse_line("@badge-info=;color=#FF0000;display-name=Tizi\\sB :tizi!tizi@tizi.tmi.twitch.tv PRIVMSG #canal :hola : mundo").unwrap();
        assert_eq!(l.command, "PRIVMSG");
        assert_eq!(l.nick, "tizi");
        assert_eq!(l.tag("display-name"), "Tizi B");
        assert_eq!(l.params, vec!["#canal", "hola : mundo"]);
        let p = parse_line("PING :tmi.twitch.tv").unwrap();
        assert_eq!((p.command.as_str(), p.trailing()), ("PING", Some("tmi.twitch.tv")));
        assert_eq!(unescape_tag("a\\:b\\\\c"), "a;b\\c");
    }

    #[test]
    fn mensaje_con_insignias_y_emotes_unicode() {
        let raw = "@badges=broadcaster/1,subscriber/12;color=;display-name=;emotes=25:5-9;subscriber=1 :ñandu!ñandu@x PRIVMSG #c :ñañá Kappa";
        let mut b = GiftBombs::default();
        let m = chat(translate(&parse_line(raw).unwrap(), &mut b, Instant::now()));
        assert_eq!(m.username, "ñandu");
        assert_eq!(m.color, string_to_color("ñandu"));
        let kinds: Vec<_> = m.badges.iter().map(|b| b["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, vec!["broadcaster_twitch", "subscriber_twitch"]);
        let emotes = m.native_emotes.unwrap();
        assert_eq!(emotes["Kappa"], "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/2.0");
    }

    #[test]
    fn un_mensaje_con_me_llega_limpio() {
        let raw = "@emotes=25:7-11;display-name=Ana :ana!ana@x PRIVMSG #c :\u{1}ACTION saluda Kappa\u{1}";
        let m = chat(translate(&parse_line(raw).unwrap(), &mut GiftBombs::default(), Instant::now()));
        assert_eq!(m.message, "saluda Kappa");
        assert!(m.native_emotes.unwrap().contains_key("Kappa"));
    }

    #[test]
    fn los_bits_son_alerta_sin_los_cheers() {
        let raw = "@bits=150;display-name=Ana :ana!ana@x PRIVMSG #c :Cheer100 Cheer50 gracias por el stream";
        let a = alert(translate(&parse_line(raw).unwrap(), &mut GiftBombs::default(), Instant::now()));
        assert_eq!((a.kind, a.amount, a.message.as_str()), ("bits", Some(150.0), "gracias por el stream"));
        assert_eq!(a.title, "¡Envió 150 bits!");
    }

    #[test]
    fn subs_resubs_y_raids() {
        let mut b = GiftBombs::default();
        let now = Instant::now();
        let sub = parse_line("@msg-id=sub;display-name=Ana :tmi.twitch.tv USERNOTICE #c :primer mes").unwrap();
        let a = alert(translate(&sub, &mut b, now));
        assert_eq!((a.kind, a.message.as_str()), ("sub", "primer mes"));
        let resub = parse_line("@msg-id=resub;display-name=Ana;msg-param-cumulative-months=14 :tmi.twitch.tv USERNOTICE #c").unwrap();
        let a = alert(translate(&resub, &mut b, now));
        assert_eq!((a.amount, a.title.as_str()), (Some(14.0), "¡14 meses de suscripción!"));
        let raid = parse_line("@msg-id=raid;display-name=x;msg-param-displayName=Westcol;msg-param-viewerCount=900 :tmi.twitch.tv USERNOTICE #c").unwrap();
        let a = alert(translate(&raid, &mut b, now));
        assert_eq!((a.username.as_str(), a.amount), ("Westcol", Some(900.0)));
    }

    #[test]
    fn un_regalo_masivo_se_anuncia_una_sola_vez() {
        let mut b = GiftBombs::default();
        let now = Instant::now();
        let bomb = parse_line("@msg-id=submysterygift;display-name=Pepe;msg-param-mass-gift-count=2 :tmi.twitch.tv USERNOTICE #c").unwrap();
        assert_eq!(alert(translate(&bomb, &mut b, now)).title, "¡Regaló 2 suscripciones a la comunidad!");
        let gift = parse_line("@msg-id=subgift;display-name=Pepe;msg-param-recipient-display-name=Ana :tmi.twitch.tv USERNOTICE #c").unwrap();
        assert!(translate(&gift, &mut b, now).is_empty());
        assert!(translate(&gift, &mut b, now).is_empty());
        // El tercero ya no es parte del regalo masivo
        assert_eq!(alert(translate(&gift, &mut b, now)).title, "¡Regaló una suscripción a Ana!");
    }

    // Tests de gift_bombs.test.js
    #[test]
    fn bombas_consumo_mayusculas_y_acumulado() {
        let now = Instant::now();
        let mut b = GiftBombs::default();
        b.add("streamerfan", 3, now);
        assert_eq!(b.count("streamerfan", now), 3);
        assert!(b.consume("streamerfan", now) && b.consume("streamerfan", now) && b.consume("streamerfan", now));
        assert!(!b.consume("streamerfan", now));
        b.add("JuanPerez", 2, now);
        assert!(b.consume("juanperez", now) && b.consume("JUANPEREZ", now));
        assert!(!b.consume("JuanPerez", now));
        b.add("donador", 2, now);
        b.add("donador", 3, now);
        assert_eq!(b.count("donador", now), 5);
    }

    #[test]
    fn bombas_vencen_y_usuarios_vacios() {
        let now = Instant::now();
        let mut b = GiftBombs::default();
        b.add("colgado", 5, now);
        assert!(b.consume("colgado", now));
        assert_eq!(b.count("colgado", now), 4);
        let later = now + Duration::from_secs(61);
        assert_eq!(b.count("colgado", later), 0);
        assert!(!b.consume("colgado", later));
        b.add("", 5, now);
        assert_eq!(b.count("", now), 0);
        assert!(!b.consume("desconocido", now));
    }

    #[test]
    fn avisos_que_cortan() {
        assert!(notice_error("msg_channel_suspended", "").is_some());
        assert!(notice_error("", "Login authentication failed").is_some());
        assert!(notice_error("emote_only_on", "This room is in emote-only mode.").is_none());
    }
}

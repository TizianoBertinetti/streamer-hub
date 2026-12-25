//! Comandos propios del chat (`!redes`, `!discord`…) y mensajes que se mandan solos cada tanto.
//! Las respuestas salen por la cuenta de Kick conectada en Moderación.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::summary::local_time;
use crate::tts::{has_permission, is_privileged};
use crate::ChatMessage;

pub const SECTION: &str = "chat_commands";
/// Lo más largo que acepta el chat de Kick.
pub const MAX_REPLY: usize = 500;
pub const MAX_COMMANDS: usize = 100;
pub const MAX_TIMERS: usize = 20;
/// Una respuesta igual a otra reciente no se vuelve a leer como comando (evita que el bot se conteste).
const ECHO_WINDOW: f64 = 15.0;

pub const VARIABLES: [(&str, &str); 8] = [
    ("{usuario}", "quien lo escribió"),
    ("{texto}", "lo que puso después del comando"),
    ("{canal}", "tu canal"),
    ("{plataforma}", "Kick, Twitch…"),
    ("{contador}", "cuántas veces se usó"),
    ("{puntos}", "sus puntos del canal"),
    ("{cancion}", "lo que suena ahora"),
    ("{hora}", "la hora"),
];

pub fn default_settings() -> Value {
    json!({
        "enabled": true,
        "list_command": "!comandos",
        "all_platforms": false,
        "timer_messages": 10,
        "commands": [],
        "timers": [],
        "counts": {},
    })
}

/// `redes` o `!Redes` -> `!redes`. Vacío si no queda nada.
pub fn clean_name(text: &str) -> String {
    let word = text.split_whitespace().next().unwrap_or("").trim_start_matches('!').to_lowercase();
    let word: String = word.chars().filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-')).take(30).collect();
    if word.is_empty() {
        String::new()
    } else {
        format!("!{word}")
    }
}

/// Nombre y alias de un comando, ya limpios.
pub fn triggers(command: &Value) -> Vec<String> {
    let aliases = command["aliases"].as_str().unwrap_or("");
    std::iter::once(command["name"].as_str().unwrap_or("")).chain(aliases.split(',')).map(clean_name).filter(|n| !n.is_empty()).collect()
}

/// Lo que no puede salir en el chat: cortado al largo de Kick y sin barras que parezcan órdenes.
pub fn clean_reply(text: &str) -> String {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim_start_matches(|c: char| c == '/' || c.is_whitespace()).trim_end();
    text.chars().take(MAX_REPLY).collect()
}

/// Lo que se carga en el editor de un comando.
pub struct Draft<'a> {
    pub name: &'a str,
    pub aliases: &'a str,
    pub reply: &'a str,
    pub who: &'a str,
    pub cooldown: i64,
    pub user_cooldown: i64,
    pub enabled: bool,
}

impl<'a> Draft<'a> {
    /// Un comando simple para todos, sin esperas.
    pub fn new(name: &'a str, reply: &'a str) -> Self {
        Draft { name, aliases: "", reply, who: "all", cooldown: 0, user_cooldown: 0, enabled: true }
    }
}

/// Un comando nuevo o editado, normalizado. `Err` con el motivo si no sirve.
pub fn make_command(id: &str, draft: &Draft) -> Result<Value, String> {
    let Draft { name, aliases, reply, who, cooldown, user_cooldown, enabled } = *draft;
    let name = clean_name(name);
    if name.is_empty() {
        return Err("Poné el nombre del comando, por ejemplo !redes.".into());
    }
    let reply = clean_reply(reply);
    if reply.is_empty() {
        return Err("Escribí qué contesta.".into());
    }
    let aliases: Vec<String> = aliases.split(',').map(clean_name).filter(|a| !a.is_empty() && *a != name).collect();
    let who = if matches!(who, "subs" | "mods") { who } else { "all" };
    Ok(json!({
        "id": id, "name": name, "aliases": aliases.join(", "), "reply": reply, "who": who,
        "cooldown": cooldown.clamp(0, 3600), "user_cooldown": user_cooldown.clamp(0, 3600), "enabled": enabled,
    }))
}

pub fn make_timer(id: &str, text: &str, every: i64, enabled: bool) -> Result<Value, String> {
    let text = clean_reply(text);
    if text.is_empty() {
        return Err("Escribí el mensaje.".into());
    }
    Ok(json!({ "id": id, "text": text, "every": every.clamp(1, 240), "enabled": enabled }))
}

/// Los puntos de alguien (plataforma, usuario), ya con su unidad.
pub type PointsFn<'a> = &'a dyn Fn(&str, &str) -> Option<String>;

/// Lo que la respuesta puede pedir del resto de la app.
#[derive(Default)]
pub struct Lookup<'a> {
    pub channel: String,
    pub song: Option<String>,
    pub points: Option<PointsFn<'a>>,
}

#[derive(Default)]
pub struct Commands {
    pub settings: Value,
    last_used: HashMap<String, f64>,
    last_user: HashMap<(String, String), f64>,
    timer_last: HashMap<String, f64>,
    timer_seen: HashMap<String, u32>,
    recent_says: Vec<(f64, String)>,
    says: Vec<String>,
    logs: Vec<String>,
    counts_changed: bool,
}

impl Commands {
    pub fn new(settings: Value) -> Self {
        Commands { settings, ..Default::default() }
    }

    pub fn enabled(&self) -> bool {
        self.settings["enabled"].as_bool().unwrap_or(true)
    }

    pub fn commands(&self) -> Vec<Value> {
        self.settings["commands"].as_array().cloned().unwrap_or_default()
    }

    pub fn timers(&self) -> Vec<Value> {
        self.settings["timers"].as_array().cloned().unwrap_or_default()
    }

    pub fn take_says(&mut self) -> Vec<String> {
        std::mem::take(&mut self.says)
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    /// Los contadores cambiaron y hay que guardarlos.
    pub fn take_counts(&mut self) -> Option<Value> {
        std::mem::take(&mut self.counts_changed).then(|| self.settings["counts"].clone())
    }

    fn say(&mut self, text: String, now: f64) {
        self.recent_says.retain(|(at, _)| now - at < ECHO_WINDOW);
        self.recent_says.push((now, text.clone()));
        self.says.push(text);
    }

    fn is_echo(&self, text: &str, now: f64) -> bool {
        self.recent_says.iter().any(|(at, said)| now - at < ECHO_WINDOW && said == text)
    }

    pub fn handle_chat(&mut self, message: &ChatMessage, now: f64, lookup: &Lookup) {
        let text = message.message.trim();
        if !self.enabled() || message.kind.as_deref() == Some("reward") || text.is_empty() || self.is_echo(text, now) {
            return;
        }
        for seen in self.timer_seen.values_mut() {
            *seen += 1;
        }
        if !text.starts_with('!') {
            return;
        }
        // Solo se contesta en Kick: si alguien escribe en otra plataforma, la respuesta saldría en otro chat
        if message.platform.key() != "kick" && !self.settings["all_platforms"].as_bool().unwrap_or(false) {
            return;
        }
        let word = clean_name(text);
        let user = message.username.trim().to_string();
        if word == clean_name(self.settings["list_command"].as_str().unwrap_or("")) {
            self.list(&user, now);
            return;
        }
        let Some(command) = self.commands().into_iter().find(|c| c["enabled"].as_bool().unwrap_or(true) && triggers(c).contains(&word)) else { return };
        if !has_permission(command["who"].as_str().unwrap_or("all"), &message.badges) {
            return;
        }
        let id = command["id"].as_str().unwrap_or("").to_string();
        if !is_privileged(&message.badges) {
            let global = command["cooldown"].as_f64().unwrap_or(0.0);
            let personal = command["user_cooldown"].as_f64().unwrap_or(0.0);
            let since = |at: Option<&f64>| now - at.copied().unwrap_or(f64::NEG_INFINITY);
            if since(self.last_used.get(&id)) < global || since(self.last_user.get(&(id.clone(), user.to_lowercase()))) < personal {
                return;
            }
        }
        self.last_used.insert(id.clone(), now);
        self.last_user.insert((id.clone(), user.to_lowercase()), now);
        let template = command["reply"].as_str().unwrap_or("");
        let count = if template.contains("{contador}") { self.bump(&id) } else { self.settings["counts"][&id].as_i64().unwrap_or(0) };
        let rest = text.split_once(char::is_whitespace).map_or("", |(_, r)| r.trim());
        let reply = fill(template, message, rest, count, now, lookup);
        if reply.is_empty() {
            return;
        }
        self.logs.push(format!("○ {user}: {word} → {reply}"));
        self.say(reply, now);
    }

    fn bump(&mut self, id: &str) -> i64 {
        if !self.settings["counts"].is_object() {
            self.settings["counts"] = json!({});
        }
        let next = self.settings["counts"][id].as_i64().unwrap_or(0) + 1;
        self.settings["counts"][id] = json!(next);
        self.counts_changed = true;
        next
    }

    fn list(&mut self, user: &str, now: f64) {
        let id = "__list".to_string();
        if now - self.last_used.get(&id).copied().unwrap_or(f64::NEG_INFINITY) < 30.0 {
            return;
        }
        let names: Vec<String> = self.commands().iter().filter(|c| c["enabled"].as_bool().unwrap_or(true) && c["who"].as_str().unwrap_or("all") == "all").filter_map(|c| triggers(c).into_iter().next()).collect();
        if names.is_empty() {
            return;
        }
        self.last_used.insert(id, now);
        let reply = clean_reply(&format!("@{user} comandos: {}", names.join(", ")));
        self.logs.push(format!("○ {user}: lista de comandos"));
        self.say(reply, now);
    }

    /// Una vez por segundo: los mensajes automáticos que ya tocan.
    pub fn tick(&mut self, now: f64) {
        if !self.enabled() {
            return;
        }
        let needed = self.settings["timer_messages"].as_u64().unwrap_or(10) as u32;
        for timer in self.timers() {
            let id = timer["id"].as_str().unwrap_or("").to_string();
            if !timer["enabled"].as_bool().unwrap_or(true) {
                continue;
            }
            // El primero sale recién después de un intervalo entero, no al abrir la app
            let last = *self.timer_last.entry(id.clone()).or_insert(now);
            let seen = *self.timer_seen.entry(id.clone()).or_insert(0);
            let every = timer["every"].as_f64().unwrap_or(15.0).max(1.0) * 60.0;
            if now - last >= every && seen >= needed {
                let text = clean_reply(timer["text"].as_str().unwrap_or(""));
                self.timer_last.insert(id.clone(), now);
                self.timer_seen.insert(id, 0);
                if !text.is_empty() {
                    self.logs.push(format!("○ Automático: {text}"));
                    self.say(text, now);
                }
            }
        }
    }

    /// Prueba un comando desde la app, como si lo escribiera el streamer (sin esperas).
    pub fn preview(&self, command: &Value, now: f64, lookup: &Lookup) -> String {
        let id = command["id"].as_str().unwrap_or("");
        let count = self.settings["counts"][id].as_i64().unwrap_or(0);
        let message = ChatMessage::plain(crate::Platform::Kick, lookup.channel.clone(), String::new(), String::new(), Vec::new());
        fill(command["reply"].as_str().unwrap_or(""), &message, "algo", count, now, lookup)
    }
}

fn fill(template: &str, message: &ChatMessage, rest: &str, count: i64, now: f64, lookup: &Lookup) -> String {
    let user = message.username.trim();
    let mut out = template.to_string();
    let simple = [
        ("{usuario}", user.to_string()),
        ("{texto}", clean_reply(rest.trim_start_matches(|c: char| "!/".contains(c) || c.is_whitespace()))),
        ("{canal}", lookup.channel.clone()),
        ("{plataforma}", message.platform.label().to_string()),
        ("{contador}", count.to_string()),
        ("{hora}", local_time(now, "%H:%M")),
    ];
    for (key, value) in simple {
        out = out.replace(key, &value);
    }
    if out.contains("{cancion}") {
        out = out.replace("{cancion}", lookup.song.as_deref().unwrap_or("nada por ahora"));
    }
    if out.contains("{puntos}") {
        let points = lookup.points.and_then(|f| f(message.platform.key(), user)).unwrap_or_else(|| "0".into());
        out = out.replace("{puntos}", &points);
    }
    clean_reply(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_espectador_no_puede_colar_ordenes() {
        for text in ["/ban ana", "/ /ban ana", " // / /ban ana"] {
            assert_eq!(clean_reply(text), "ban ana");
        }
    }
    use crate::Platform;

    #[allow(clippy::too_many_arguments)]
    fn cmd(id: &str, name: &str, aliases: &str, reply: &str, who: &str, cooldown: i64, user_cooldown: i64, enabled: bool) -> Result<Value, String> {
        make_command(id, &Draft { name, aliases, reply, who, cooldown, user_cooldown, enabled })
    }

    fn chat(user: &str, text: &str) -> ChatMessage {
        ChatMessage::plain(Platform::Kick, user.into(), String::new(), text.into(), Vec::new())
    }

    fn engine(commands: Value) -> Commands {
        let mut settings = default_settings();
        settings["commands"] = commands;
        Commands::new(settings)
    }

    fn lookup() -> Lookup<'static> {
        Lookup { channel: "uplifto".into(), song: Some("Tema - Banda".into()), points: None }
    }

    #[test]
    fn los_nombres_se_limpian() {
        assert_eq!(clean_name("Redes"), "!redes");
        assert_eq!(clean_name("!!IG extra"), "!ig");
        assert_eq!(clean_name("!  "), "");
        assert_eq!(triggers(&json!({ "name": "!redes", "aliases": "ig, !Insta,," })), ["!redes", "!ig", "!insta"]);
    }

    #[test]
    fn contesta_con_variables() {
        let mut e = engine(json!([cmd("c1", "!redes", "ig", "@{usuario} sumate en {canal} ({plataforma}): {texto}", "all", 0, 0, true).unwrap()]));
        e.handle_chat(&chat("ana", "!IG hola che"), 0.0, &lookup());
        assert_eq!(e.take_says(), ["@ana sumate en uplifto (Kick): hola che"]);
        e.handle_chat(&chat("ana", "hola"), 1.0, &lookup());
        e.handle_chat(&chat("ana", "!otro"), 1.0, &lookup());
        assert!(e.take_says().is_empty());
    }

    #[test]
    fn respeta_las_esperas_salvo_a_los_mods() {
        let mut e = engine(json!([cmd("c1", "!a", "", "hola", "all", 30, 0, true).unwrap()]));
        e.handle_chat(&chat("ana", "!a"), 0.0, &lookup());
        e.handle_chat(&chat("beto", "!a"), 10.0, &lookup());
        let mut mod_msg = chat("mod", "!a");
        mod_msg.badges = vec![json!({ "type": "moderator" })];
        e.handle_chat(&mod_msg, 11.0, &lookup());
        e.handle_chat(&chat("beto", "!a"), 41.0, &lookup());
        assert_eq!(e.take_says().len(), 3);
    }

    #[test]
    fn espera_por_persona() {
        let mut e = engine(json!([cmd("c1", "!a", "", "hola", "all", 0, 60, true).unwrap()]));
        for (user, at) in [("ana", 0.0), ("ana", 5.0), ("beto", 6.0), ("ana", 61.0)] {
            e.handle_chat(&chat(user, "!a"), at, &lookup());
        }
        assert_eq!(e.take_says().len(), 3);
    }

    #[test]
    fn permisos_y_apagados() {
        let mut e = engine(json!([
            cmd("c1", "!mods", "", "solo mods", "mods", 0, 0, true).unwrap(),
            cmd("c2", "!off", "", "apagado", "all", 0, 0, false).unwrap(),
        ]));
        e.handle_chat(&chat("ana", "!mods"), 0.0, &lookup());
        e.handle_chat(&chat("ana", "!off"), 0.0, &lookup());
        assert!(e.take_says().is_empty());
        let mut owner = chat("yo", "!mods");
        owner.badges = vec![json!({ "type": "broadcaster" })];
        e.handle_chat(&owner, 0.0, &lookup());
        assert_eq!(e.take_says(), ["solo mods"]);
    }

    #[test]
    fn el_contador_suma_y_se_guarda() {
        let mut e = engine(json!([cmd("c1", "!muertes", "", "Van {contador} muertes", "all", 0, 0, true).unwrap()]));
        e.handle_chat(&chat("ana", "!muertes"), 0.0, &lookup());
        e.handle_chat(&chat("beto", "!muertes"), 1.0, &lookup());
        assert_eq!(e.take_says(), ["Van 1 muertes", "Van 2 muertes"]);
        assert_eq!(e.take_counts(), Some(json!({ "c1": 2 })));
        assert_eq!(e.take_counts(), None);
    }

    #[test]
    fn puntos_y_cancion_vienen_de_otras_herramientas() {
        let mut e = engine(json!([cmd("c1", "!info", "", "{usuario} tiene {puntos} y suena {cancion}", "all", 0, 0, true).unwrap()]));
        let points = |_: &str, user: &str| Some(format!("{} pts", user.len()));
        let lookup = Lookup { points: Some(&points), ..lookup() };
        e.handle_chat(&chat("ana", "!info"), 0.0, &lookup);
        assert_eq!(e.take_says(), ["ana tiene 3 pts y suena Tema - Banda"]);
    }

    #[test]
    fn solo_kick_salvo_que_se_pida() {
        let mut e = engine(json!([cmd("c1", "!a", "", "hola", "all", 0, 0, true).unwrap()]));
        let twitch = ChatMessage::plain(Platform::Twitch, "ana".into(), String::new(), "!a".into(), Vec::new());
        e.handle_chat(&twitch, 0.0, &lookup());
        assert!(e.take_says().is_empty());
        e.settings["all_platforms"] = json!(true);
        e.handle_chat(&twitch, 0.0, &lookup());
        assert_eq!(e.take_says(), ["hola"]);
    }

    #[test]
    fn no_se_contesta_a_si_mismo_ni_manda_ordenes() {
        let mut e = engine(json!([cmd("c1", "!eco", "", "!eco", "all", 0, 0, true).unwrap()]));
        e.handle_chat(&chat("ana", "!eco"), 0.0, &lookup());
        // El bot ve su propia respuesta en el chat: no la toma como comando
        e.handle_chat(&chat("bot", "!eco"), 1.0, &lookup());
        assert_eq!(e.take_says().len(), 1);
        let mut e = engine(json!([cmd("c1", "!di", "", "{texto}", "all", 0, 0, true).unwrap()]));
        e.handle_chat(&chat("ana", "!di /ban alguien"), 0.0, &lookup());
        assert_eq!(e.take_says(), ["ban alguien"]);
        assert_eq!(clean_reply(&"a".repeat(900)).len(), MAX_REPLY);
    }

    #[test]
    fn lista_de_comandos() {
        let mut e = engine(json!([
            cmd("c1", "!redes", "", "x", "all", 0, 0, true).unwrap(),
            cmd("c2", "!secreto", "", "x", "mods", 0, 0, true).unwrap(),
            cmd("c3", "!discord", "", "x", "all", 0, 0, true).unwrap(),
        ]));
        e.handle_chat(&chat("ana", "!comandos"), 0.0, &lookup());
        e.handle_chat(&chat("ana", "!comandos"), 5.0, &lookup());
        assert_eq!(e.take_says(), ["@ana comandos: !redes, !discord"]);
    }

    #[test]
    fn los_automaticos_esperan_tiempo_y_chat() {
        let mut settings = default_settings();
        settings["timer_messages"] = json!(2);
        settings["timers"] = json!([make_timer("t1", "Seguime en IG", 10, true).unwrap()]);
        let mut e = Commands::new(settings);
        e.tick(0.0);
        e.tick(700.0);
        assert!(e.take_says().is_empty(), "sin chat no habla");
        e.handle_chat(&chat("ana", "hola"), 701.0, &lookup());
        e.handle_chat(&chat("beto", "buenas"), 702.0, &lookup());
        e.tick(703.0);
        assert_eq!(e.take_says(), ["Seguime en IG"]);
        e.handle_chat(&chat("ana", "a"), 704.0, &lookup());
        e.handle_chat(&chat("ana", "b"), 705.0, &lookup());
        e.tick(800.0);
        assert!(e.take_says().is_empty(), "todavía no pasaron 10 minutos");
    }

    #[test]
    fn validaciones() {
        assert!(cmd("c", "!", "", "x", "all", 0, 0, true).is_err());
        assert!(cmd("c", "!a", "", "   ", "all", 0, 0, true).is_err());
        let c = cmd("c", "A", "a, b", "x", "raro", 99_999, -5, true).unwrap();
        assert_eq!((c["name"].as_str(), c["aliases"].as_str(), c["who"].as_str()), (Some("!a"), Some("!b"), Some("all")));
        assert_eq!((c["cooldown"].as_i64(), c["user_cooldown"].as_i64()), (Some(3600), Some(0)));
        assert!(make_timer("t", "", 5, true).is_err());
        assert_eq!(make_timer("t", "x", 0, true).unwrap()["every"], 1);
    }
}

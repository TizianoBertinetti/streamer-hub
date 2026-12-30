//! Chaos Mod: ronda, reglas, efectos y pantalla.

use crate::app::App;
use crate::form::SectionForm;
use crate::mailbox::Mailbox;
use crate::orders::{Net, NetCommand};
use crate::signal::{mark, push_lines, Signal};
use hub::chaos::link::LinkEvent;
use hub::chaos::{
    check_rdr2, default_settings, has_rdr2_bundle, install_rdr2, modifier_name, phase_name, rarity_name, read_mod_config, severity_name, write_mod_values, write_rdr2_config, Chaos as Engine, ModConfig, EVENT_ACTIONS,
    EVENT_TYPES, GAMES, META_EFFECTS, MOD_DRAWING_KEYS, RARITIES, SEVERITIES,
};
use hub::config::Config;
use hub::summary::{local_time, now_secs};
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

const MAX_LOG: usize = 200;

/// Lo que elige el diálogo de archivos, que corre en otro hilo.
enum Picked {
    ModFile(PathBuf),
    GameDir(PathBuf),
}

#[derive(Clone)]
pub struct Chaos {
    pub engine: Rc<RefCell<Engine>>,
    form: SectionForm,
    net: Net,
    log: Signal<Vec<String>>,
    mailbox: Mailbox<Picked>,
}

fn mod_file_problems(info: &ModConfig, settings: &Value) -> (Vec<String>, bool) {
    let port = settings["port"].as_i64().unwrap_or(42069);
    let source = settings["vote_source"].as_str().unwrap_or("app");
    let chatroom = info.chatroom_id.unwrap_or(0);
    let mut problems = Vec::new();
    let mut can_fix = false;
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
    (problems, can_fix)
}

impl Chaos {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let defaults = default_settings();
        let settings = config.section("games.chaos", &defaults);
        // Los efectos y el mod vienen dentro del exe (`backend/assets`); en la versión en Python, al lado de backend
        let inside = config.backend_dir.join("assets");
        let assets = if inside.is_dir() { inside } else { config.backend_dir.parent().map_or_else(PathBuf::new, |dir| dir.join("assets")) };
        let engine = Rc::new(RefCell::new(Engine::new(settings, assets)));
        let shared = engine.clone();
        let form = SectionForm::new(config, "games.chaos", &defaults, move |values| shared.borrow_mut().settings = values.clone());
        let page = Chaos { engine, form, net, log: Signal::new(Vec::new()), mailbox: Mailbox::default() };
        let _ = page.save_game();
        page
    }

    /// Guarda los ajustes propios del juego elegido (efectos apagados y niveles).
    fn save_game(&self) -> Result<(), String> {
        let engine = self.engine.borrow();
        let game = engine.game.clone();
        let known = engine.settings["known_effects"].clone();
        let (disabled, overrides, rdr2) = (engine.settings["disabled_effects"].clone(), engine.settings["effect_overrides"].clone(), engine.settings["rdr2"].clone());
        drop(engine);
        self.form.set("game", json!(game))?;
        if game == "sa" {
            // Con los conocidos: si no, los efectos apagados de fábrica se vuelven a apagar en cada arranque
            self.form.set("known_effects", known)?;
            self.form.set("disabled_effects", disabled)?;
            self.form.set("effect_overrides", overrides)?;
        } else {
            self.form.set("rdr2", rdr2)?;
        }
        Ok(())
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
            LinkEvent::Rejected(reason) => engine.link_rejected(reason),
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
            mark();
        }
        let time = local_time(now_secs(), "%H:%M:%S");
        push_lines(&self.log, logs.into_iter().map(|(_, l)| format!("[{time}] {l}")), MAX_LOG);
        self.handle_picked();
    }

    fn handle_picked(&self) {
        match self.mailbox.take() {
            Some(Picked::ModFile(path)) => {
                let _ = self.form.set("mod_config_path", json!(path.display().to_string()));
            }
            Some(Picked::GameDir(path)) => {
                let _ = self.form.set_in("rdr2", "game_dir", json!(path.display().to_string()));
            }
            None => {}
        }
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        let engine = self.engine.borrow();
        if !engine.running() {
            ("apagado", "Apagado")
        } else if engine.connected && engine.mod_enabled == Some(false) {
            ("aviso", "Mod apagado (F7)")
        } else if engine.connected {
            ("bien", "Conectado")
        } else {
            ("aviso", "Esperando al juego")
        }
    }

    pub fn view(&self, _app: &App) -> Value {
        let settings = self.form.values();
        let engine = self.engine.borrow();
        let game = engine.game.clone();
        let port = engine.port();
        let show_options = matches!(engine.phase.as_str(), "voting" | "cooldown");
        let hidden = engine.votes_hidden();
        let options: Vec<Value> = (0..3)
            .map(|i| {
                let option = engine.options.get(i).filter(|_| show_options);
                match option {
                    Some(e) => json!({
                        "numero": i + 1,
                        "nombre": e.name,
                        "meta": e.is_meta(),
                        "votos": if hidden { Value::Null } else { json!(engine.votes[i]) },
                    }),
                    None => json!({ "numero": i + 1, "nombre": null, "meta": false, "votos": null }),
                }
            })
            .collect();
        let effects: Vec<Value> = engine
            .effects
            .iter()
            .map(|e| {
                let severity = engine.severity_of(&e.id);
                let rarity = engine.rarity_of(&e.id);
                let overrides = engine.level_override(&e.id);
                let instant = engine.is_instant(&e.id);
                json!({
                    "id": e.id,
                    "nombre": e.name,
                    "categoria": e.category,
                    "activo": engine.is_enabled(&e.id),
                    "gravedad": severity,
                    "gravedad_nombre": severity_name(&severity),
                    "gravedad_cambiada": overrides.get("severity").is_some(),
                    "frecuencia": rarity,
                    "frecuencia_nombre": rarity_name(&rarity),
                    "frecuencia_cambiada": overrides.get("rarity").is_some(),
                    "instantaneo": instant,
                    "segundos": if instant { 0 } else { engine.severity_seconds(&severity) },
                })
            })
            .collect();
        let enabled_count = engine.enabled_effects().len();
        let total_count = engine.effects.len();
        let assets = engine.assets().to_path_buf();
        let round = json!({
            "corriendo": engine.running(),
            "conectado": engine.connected,
            "mod_apagado": engine.connected && engine.mod_enabled == Some(false),
            "fase": engine.phase,
            "fase_nombre": phase_name(&engine.phase),
            "tiempo": engine.time_left.max(0),
            "total": engine.phase_total.max(1),
            "votos_ocultos": hidden,
            "opciones": options,
            "ultimo": engine.last_effect,
            "modificadores": engine.modifiers.iter().map(|m| modifier_name(m)).collect::<Vec<_>>(),
            "proximos": engine.next_modifiers.iter().map(|m| modifier_name(m)).collect::<Vec<_>>(),
            "eventos_cola": engine.pending_events(),
        });
        let game_name = engine.game_name();
        drop(engine);

        let mod_sa = if game == "sa" {
            let path = settings["mod_config_path"].as_str().unwrap_or("");
            let info = if path.is_empty() { None } else { std::fs::read_to_string(path).ok().map(|t| read_mod_config(&t)) };
            match info {
                Some(info) => {
                    let (problems, can_fix) = mod_file_problems(&info, &settings);
                    let drawing: Vec<Value> = MOD_DRAWING_KEYS
                        .iter()
                        .filter_map(|(key, name)| {
                            let (_, active) = info.drawing.iter().find(|(k, _)| k == key)?;
                            Some(json!({ "clave": key, "nombre": name, "activo": active }))
                        })
                        .collect();
                    json!({
                        "ruta": path,
                        "encontrado": true,
                        "puerto": info.port,
                        "chatroom": info.chatroom_id.unwrap_or(0),
                        "dibujo": drawing,
                        "problemas": problems,
                        "puede_corregir": can_fix,
                    })
                }
                None => json!({
                    "ruta": path,
                    "encontrado": false,
                    "puerto": null,
                    "chatroom": 0,
                    "dibujo": [],
                    "problemas": [],
                    "puede_corregir": false,
                }),
            }
        } else {
            Value::Null
        };

        let mod_rdr2 = if game == "rdr2" {
            let dir = settings["rdr2"]["game_dir"].as_str().unwrap_or("");
            let found = check_rdr2(dir, &assets);
            let problems = if dir.is_empty() { Vec::new() } else { found.problems(port) };
            json!({
                "carpeta": dir,
                "juego_encontrado": found.game_found,
                "instalado": found.mod_installed,
                "actualizado": found.mod_up_to_date,
                "paquete_disponible": has_rdr2_bundle(&assets),
                "tiene_config": found.config.is_object(),
                "barra_tiempo": found.config["drawTimer"].as_bool().unwrap_or(true),
                "problemas": problems,
            })
        } else {
            Value::Null
        };

        json!({
            "ajustes": settings,
            "juego": game,
            "juego_nombre": game_name,
            "juegos": GAMES,
            "puerto": port,
            "ronda": round,
            "efectos": effects,
            "efectos_activos": enabled_count,
            "efectos_total": total_count,
            "gravedades": SEVERITIES.map(|(k, n, s)| json!({ "clave": k, "nombre": n, "segundos": s })),
            "frecuencias": RARITIES.map(|(k, n, _)| json!({ "clave": k, "nombre": n })),
            "metaefectos": META_EFFECTS.map(|(k, n, d)| json!({ "clave": k, "nombre": n, "descripcion": d })),
            "tipos_evento": EVENT_TYPES,
            "acciones_evento": EVENT_ACTIONS,
            "mod_sa": mod_sa,
            "mod_rdr2": mod_rdr2,
            "registro": self.log.get(),
        })
    }

    pub fn act(&self, app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "iniciar" => self.start(),
            "detener" => {
                self.engine.borrow_mut().stop();
                self.sync();
                mark();
                Ok(Value::Null)
            }
            "fuego_rapido" => {
                self.engine.borrow_mut().trigger_rapid_fire();
                self.sync();
                mark();
                Ok(Value::Null)
            }
            "juego" => self.set_game(args),
            "puerto" => self.set_port(args),
            "ajuste" => {
                let is_game_voting = args["clave"].as_str() == Some("game_voting") && args["grupo"].is_null();
                self.form.set_from(args)?;
                if is_game_voting {
                    self.engine.borrow_mut().refresh_game_voting();
                    self.sync();
                }
                Ok(Value::Null)
            }
            "meta" => self.toggle_meta(args),
            "evento" => self.set_event(args),
            "efecto_activo" => self.set_effects_enabled(args),
            "efecto_nivel" => self.set_effects_level(args),
            "efecto_defecto" => self.reset_effects(args),
            "lanzar_efecto" => self.fire_effect(args),
            "probar_overlay" => self.demo_overlay(),
            "buscar_mod_sa" => {
                let mailbox = self.mailbox.clone();
                std::thread::spawn(move || {
                    if let Some(file) = rfd::FileDialog::new().set_title("Elegí TrilogyChaosMod.SA.toml").add_filter("Configuración del Chaos Mod", &["toml"]).pick_file() {
                        mailbox.put(Picked::ModFile(file));
                    }
                });
                Ok(Value::Null)
            }
            "corregir_mod_sa" => self.fix_mod_sa(),
            "usar_mi_chatroom" => self.own_chatroom(app),
            "guardar_mod_sa" => self.save_mod_sa(args),
            "buscar_rdr2" => {
                let mailbox = self.mailbox.clone();
                std::thread::spawn(move || {
                    if let Some(folder) = rfd::FileDialog::new().set_title("Elegí la carpeta de Red Dead Redemption 2").pick_folder() {
                        mailbox.put(Picked::GameDir(folder));
                    }
                });
                Ok(Value::Null)
            }
            "guardar_rdr2" => self.save_rdr2(args),
            "instalar_rdr2" => self.install_rdr2(),
            "limpiar" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn start(&self) -> Result<Value, String> {
        let ok = self.engine.borrow_mut().start();
        self.sync();
        mark();
        if !ok {
            return Err("Hacen falta al menos 3 efectos habilitados.".to_string());
        }
        Ok(Value::Null)
    }

    fn set_game(&self, args: &Value) -> Result<Value, String> {
        if self.engine.borrow().running() {
            return Err("Detené el Chaos para cambiar de juego.".to_string());
        }
        let key = args["juego"].as_str().ok_or("Elegí un juego.")?;
        let (_, name) = GAMES.iter().find(|(k, _)| *k == key).ok_or("Juego desconocido.")?;
        if self.engine.borrow_mut().set_game(key) {
            self.save_game()?;
            let count = self.engine.borrow().effects.len();
            let time = local_time(now_secs(), "%H:%M:%S");
            push_lines(&self.log, [format!("[{time}] Juego: {name} ({count} efectos).")], MAX_LOG);
            mark();
        }
        Ok(Value::Null)
    }

    fn set_port(&self, args: &Value) -> Result<Value, String> {
        let (game, saved) = {
            let engine = self.engine.borrow();
            (engine.game.clone(), engine.port())
        };
        let next = args["puerto"].as_i64().or_else(|| args["puerto"].as_str().and_then(|s| s.trim().parse().ok())).ok_or("El puerto tiene que ser un número del 1025 al 65535.")?;
        let next = next.clamp(1025, 65535);
        if next != saved {
            if game == "sa" {
                self.form.set("port", json!(next))?;
            } else {
                self.form.set_in("rdr2", "port", json!(next))?;
            }
        }
        Ok(json!(next))
    }

    fn toggle_meta(&self, args: &Value) -> Result<Value, String> {
        let id = args["id"].as_str().ok_or("Falta el metaefecto.")?;
        let active = args["activo"].as_bool().ok_or("Falta el estado.")?;
        let mut disabled: BTreeSet<String> = self.form.values()["meta_disabled"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        if active {
            disabled.remove(id);
        } else {
            disabled.insert(id.to_string());
        }
        self.form.set("meta_disabled", json!(disabled))?;
        Ok(Value::Null)
    }

    fn set_event(&self, args: &Value) -> Result<Value, String> {
        let key = args["tipo"].as_str().ok_or("Falta el tipo de evento.")?;
        let mut events = self.form.values()["events"].clone();
        if let Some(action) = args["accion"].as_str() {
            events["types"][key]["action"] = json!(action);
        }
        if let Some(min) = args["minimo"].as_i64().or_else(|| args["minimo"].as_str().and_then(|s| s.trim().parse().ok())) {
            events["types"][key]["min"] = json!(min.clamp(0, 100_000));
        }
        self.form.set("events", events)?;
        Ok(Value::Null)
    }

    fn ids_from(args: &Value) -> Vec<String> {
        if let Some(list) = args["ids"].as_array() {
            list.iter().filter_map(Value::as_str).map(str::to_string).collect()
        } else if let Some(id) = args["id"].as_str() {
            vec![id.to_string()]
        } else {
            Vec::new()
        }
    }

    fn set_effects_enabled(&self, args: &Value) -> Result<Value, String> {
        let enabled = args["activo"].as_bool().ok_or("Falta el estado.")?;
        let ids = Self::ids_from(args);
        if ids.is_empty() {
            return Ok(Value::Null);
        }
        {
            let mut engine = self.engine.borrow_mut();
            for id in &ids {
                engine.set_effect_enabled(id, enabled);
            }
        }
        self.save_game()?;
        mark();
        Ok(Value::Null)
    }

    fn set_effects_level(&self, args: &Value) -> Result<Value, String> {
        let ids = Self::ids_from(args);
        let severity = args["gravedad"].as_str();
        let rarity = args["frecuencia"].as_str();
        if ids.is_empty() || (severity.is_none() && rarity.is_none()) {
            return Ok(Value::Null);
        }
        {
            let mut engine = self.engine.borrow_mut();
            for id in &ids {
                engine.set_effect_level(id, severity, rarity);
            }
        }
        self.save_game()?;
        mark();
        Ok(Value::Null)
    }

    fn reset_effects(&self, args: &Value) -> Result<Value, String> {
        let ids = Self::ids_from(args);
        if ids.is_empty() {
            return Ok(Value::Null);
        }
        {
            let mut engine = self.engine.borrow_mut();
            for id in &ids {
                engine.reset_effect_levels(id);
            }
        }
        self.save_game()?;
        mark();
        Ok(Value::Null)
    }

    fn fire_effect(&self, args: &Value) -> Result<Value, String> {
        let id = args["id"].as_str().ok_or("Elegí un efecto.")?;
        if !self.engine.borrow().connected {
            return Err("El juego no está conectado: iniciá el Chaos y abrí el juego.".to_string());
        }
        let ok = self.engine.borrow_mut().fire_by_id(id);
        self.sync();
        mark();
        if !ok {
            return Err("No se encontró ese efecto.".to_string());
        }
        Ok(Value::Null)
    }

    fn demo_overlay(&self) -> Result<Value, String> {
        let sample = self.engine.borrow_mut().demo_overlay();
        self.sync();
        let Some((state, effect)) = sample else {
            return Err("El Chaos está andando: el overlay ya muestra la ronda real.".to_string());
        };
        let _ = self.net.send(NetCommand::OverlayState("chaos_state", state));
        let _ = self.net.send(NetCommand::OverlayEvent("chaos_effect", effect));
        Ok(Value::Null)
    }

    fn mod_path(&self) -> String {
        self.form.values()["mod_config_path"].as_str().unwrap_or("").to_string()
    }

    fn fix_mod_sa(&self) -> Result<Value, String> {
        let path = self.mod_path();
        if !write_mod_values(Path::new(&path), &[("ChatroomId", "0".to_string())]) {
            return Err("No se pudo cambiar el archivo del mod.".to_string());
        }
        let time = local_time(now_secs(), "%H:%M:%S");
        push_lines(&self.log, [format!("[{time}] ChatroomId del mod puesto en 0. Reiniciá el juego.")], MAX_LOG);
        mark();
        Ok(Value::Null)
    }

    fn own_chatroom(&self, app: &App) -> Result<Value, String> {
        let mine = app.status.get().kick_chatroom_id.map(|v| v.to_string().trim_matches('"').to_string());
        match mine {
            Some(id) if !id.is_empty() => Ok(json!(id)),
            _ => Err("Conectá Kick en el MultiChat y probá de nuevo.".to_string()),
        }
    }

    fn save_mod_sa(&self, args: &Value) -> Result<Value, String> {
        let path = self.mod_path();
        let chatroom = args["chatroom"].as_i64().or_else(|| args["chatroom"].as_str().and_then(|s| s.trim().parse().ok())).unwrap_or(0).clamp(0, 2_000_000_000);
        let mut values: Vec<(&str, String)> = vec![("ChatroomId", chatroom.to_string())];
        if let Some(drawing) = args["dibujo"].as_object() {
            for (key, _) in MOD_DRAWING_KEYS {
                if let Some(on) = drawing.get(key).and_then(Value::as_bool) {
                    values.push((key, on.to_string()));
                }
            }
        }
        if !write_mod_values(Path::new(&path), &values) {
            return Err("No se pudo guardar el archivo del mod.".to_string());
        }
        mark();
        Ok(Value::Null)
    }

    fn save_rdr2(&self, args: &Value) -> Result<Value, String> {
        let dir = self.form.values()["rdr2"]["game_dir"].as_str().unwrap_or("").to_string();
        let timer = args["barra_tiempo"].as_bool().unwrap_or(true);
        if !write_rdr2_config(&dir, &[("drawTimer", json!(timer))]) {
            return Err("No se pudo guardar el archivo del mod.".to_string());
        }
        mark();
        Ok(Value::Null)
    }

    fn install_rdr2(&self) -> Result<Value, String> {
        let values = self.form.values();
        let dir = values["rdr2"]["game_dir"].as_str().unwrap_or("").to_string();
        let port = values["rdr2"]["port"].as_i64().unwrap_or(9149);
        let assets = self.engine.borrow().assets().to_path_buf();
        install_rdr2(&dir, port, &assets)?;
        mark();
        Ok(Value::Null)
    }
}

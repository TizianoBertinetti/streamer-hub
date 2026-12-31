//! Las herramientas juntas: a cada una le llega lo que pasa y, después de cada lote, sus órdenes salen a la red.
//! Todo vive en un solo hilo; la ventana pregunta y recibe por mensajes (ver `hilo.rs`).

use crate::lineas::{Lines, Painter};
use crate::orders::Net;
use crate::pantallas::*;
use crate::signal::{mark, push_lines, Signal};
use crate::{requirements, tools};
use hub::alerts::Alert;
use hub::config::Config;
use hub::summary::now_secs;
use hub::tts_service::{TtsControl, TtsState};
use hub::{ChatMessage, HubEvent, Platform, PlatformStatus};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const MAX_LOG: usize = 100;

pub struct App {
    pub config: Arc<Config>,
    pub net: Net,
    pub tts: Signal<TtsState>,
    pub tts_control: TtsControl,
    pub ajustes: ajustes::Ajustes,
    pub alertas: alertas::Alertas,
    pub aspecto: aspecto::Aspecto,
    pub chaos: chaos::Chaos,
    pub chat: chat::Chat,
    pub clipper: clipper::Clipper,
    pub comandos: comandos::Comandos,
    pub comunidad: comunidad::Comunidad,
    pub deck: deck::DeckPantalla,
    pub emotes: emotes::Emotes,
    pub extensible: extensible::Extensible,
    pub kickplays: kickplays::KickPlays,
    pub personajes: personajes::Personajes,
    pub puntos: puntos::Puntos,
    pub resumen: resumen::Resumen,
    pub sonando: sonando::Sonando,
    pub temas: temas::Temas,
    pub video: video::Video,
    pub voces: voces::Voces,
    pub status: Signal<PlatformStatus>,
    /// None: arrancando.
    server: Signal<Option<bool>>,
    port_problems: Signal<Vec<String>>,
    new_version: Signal<Option<String>>,
    found: Signal<requirements::Found>,
    avatar: Signal<String>,
    log: Signal<Vec<String>>,
    pub lines: RefCell<Lines>,
}

impl App {
    pub fn new(config: Arc<Config>, net: Net, tts_control: TtsControl, media: Arc<AtomicBool>) -> Self {
        let (c, n) = (&config, &net);
        let app = App {
            tts: Signal::new(TtsState::default()),
            tts_control,
            ajustes: ajustes::Ajustes::new(c.clone(), n.clone()),
            alertas: alertas::Alertas::new(c.clone(), n.clone()),
            aspecto: aspecto::Aspecto::new(c.clone(), n.clone()),
            chaos: chaos::Chaos::new(c.clone(), n.clone()),
            chat: chat::Chat::new(c.clone(), n.clone()),
            clipper: clipper::Clipper::new(c.clone(), n.clone()),
            comandos: comandos::Comandos::new(c.clone(), n.clone()),
            comunidad: comunidad::Comunidad::new(c.clone(), n.clone()),
            deck: deck::DeckPantalla::new(c.clone(), n.clone()),
            emotes: emotes::Emotes::new(c.clone(), n.clone()),
            extensible: extensible::Extensible::new(c.clone(), n.clone()),
            kickplays: kickplays::KickPlays::new(c.clone(), n.clone()),
            personajes: personajes::Personajes::new(c.clone(), n.clone()),
            puntos: puntos::Puntos::new(c.clone(), n.clone()),
            resumen: resumen::Resumen::new(),
            sonando: sonando::Sonando::new(c.clone(), n.clone(), media),
            temas: temas::Temas::new(c.clone(), n.clone()),
            video: video::Video::new(c.clone(), n.clone()),
            voces: voces::Voces::new(c.clone(), n.clone()),
            status: Signal::new(PlatformStatus::default()),
            server: Signal::new(None),
            port_problems: Signal::new(Vec::new()),
            new_version: Signal::new(None),
            found: Signal::new(requirements::detect()),
            avatar: Signal::new(String::new()),
            log: Signal::new(Vec::new()),
            lines: RefCell::new(Lines::default()),
            config,
            net,
        };
        app.puntos.casino.borrow_mut().emotes = app.emotes.pool();
        app
    }

    /// Se está mirando el Kick de otro canal con una cuenta propia conectada.
    pub fn watching_foreign_kick(&self) -> bool {
        let account = self.chat.account();
        let relay = if account.relay_connected { account.relay_name.as_str() } else { "" };
        let own = if account.own_connected { account.own_name.as_str() } else { "" };
        self.status.get().kick_channel.is_some_and(|channel| hub::kick::is_foreign(&channel, &[relay, own]))
    }

    /// Con qué cuenta contesta la app en el chat, o por qué no puede.
    pub fn writer(&self) -> Value {
        let account = self.chat.account();
        let name = if account.own_connected { &account.own_name } else { &account.relay_name };
        let (ready, text) = if self.watching_foreign_kick() {
            (false, "Estás mirando el chat de otro canal: comandos, puntos y moderación quedan en pausa en Kick.".to_string())
        } else if account.connected() {
            (true, format!("Contesta como {}.", if name.is_empty() { "tu cuenta" } else { name }))
        } else {
            (false, "Falta conectar una cuenta de Kick en Chat, en «Cuenta de Kick»: sin ella la app no puede escribir.".to_string())
        };
        json!({ "lista": ready, "texto": text })
    }

    /// Cierra lo que quedó a medias y guarda todo.
    pub fn close(&self) {
        self.puntos.close();
        self.comunidad.save_stats();
        self.clipper.engine.borrow_mut().library.save_pending();
        // Las teclas de Kick Plays no pueden quedar apretadas
        self.kickplays.engine.borrow().release_now();
    }

    /// Aplica un lote de eventos.
    pub fn apply(&self, batch: Vec<HubEvent>) {
        for event in batch {
            self.apply_event(event);
        }
        self.sync();
    }

    fn apply_event(&self, event: HubEvent) {
        match event {
            HubEvent::Chat(message) => self.apply_chat(message),
            HubEvent::Alert(alert, in_chat) => self.apply_alert(alert, in_chat),
            HubEvent::Status(status) => {
                self.chat.on_status(status.kick && status.kick_user_id.is_some());
                self.status.set(status);
            }
            HubEvent::Log(line) => push_lines(&self.log, [line], MAX_LOG),
            HubEvent::Server(up) => {
                self.server.set(Some(up));
                self.video.set_connected(up);
            }
            HubEvent::PortProblems(problems) => self.port_problems.set(problems),
            HubEvent::NewVersion(version) => self.new_version.set(Some(version)),
            HubEvent::Video(result) => self.video.job_done(result),
            HubEvent::Overlay("videoshare_ended", data) => self.video.ended(&data),
            HubEvent::Overlay("aichar_done", data) => self.personajes.overlay_done(&data),
            HubEvent::Overlay(..) | HubEvent::Image(..) | HubEvent::VideoTick | HubEvent::KickProbe(..) => {}
            HubEvent::Tick => self.tick(),
            HubEvent::FastTick => self.fast_tick(),
            HubEvent::AiChar(event) => self.personajes.on_event(event),
            HubEvent::Neural(event) => self.voces.on_event(self, event),
            HubEvent::Mic(event) => {
                if matches!(event, hub::mic::MicEvent::Installed(Ok(()))) {
                    self.found.set(requirements::detect());
                }
                self.personajes.on_mic(event);
            }
            HubEvent::KickAccount(event) => self.chat.on_event(event),
            HubEvent::AlertSource(event) => self.alertas.on_source(event),
            HubEvent::ProfilePic(url) => self.avatar.set(url),
            HubEvent::Clip(event) => {
                let prepared = matches!(event, hub::clipper::ClipEvent::Prepared(Ok(_)));
                self.clipper.on_event(event);
                if prepared {
                    self.found.set(requirements::detect());
                }
            }
            HubEvent::Obs(event) => {
                self.clipper.on_obs(&event);
                self.deck.on_obs(event);
            }
            HubEvent::Hotkey(event) => self.deck.on_hotkey(event),
            HubEvent::Chaos(event) => self.chaos.on_link(event),
            HubEvent::Emotes(generation, results) => {
                self.emotes.loaded(generation, results);
                self.puntos.casino.borrow_mut().emotes = self.emotes.pool();
            }
            HubEvent::Media(sessions) => self.sonando.set_sessions(sessions),
            HubEvent::BackupNotice(ok, text) => self.ajustes.backup_notice(ok, text),
            HubEvent::Tts(state) => self.tts.set(state),
            HubEvent::TtsLog(line) => self.voces.on_log(line),
        }
    }

    /// Cada mensaje pasa por las herramientas que lo usan.
    fn apply_chat(&self, message: ChatMessage) {
        let now = now_secs();
        // El chat de un canal ajeno no puede disparar nada que actúe sobre la cuenta propia
        let foreign = message.platform == Platform::Kick && self.watching_foreign_kick();
        self.resumen.stats.borrow_mut().add_chat(&message, now);
        self.extensible.engine.borrow_mut().handle_chat(&message, now);
        self.sonando.engine.borrow_mut().handle_chat(&message, now);
        self.comunidad.engine.borrow_mut().handle_chat(&message);
        if !foreign {
            self.puntos.feed_chat(&message);
            self.comandos.feed_chat(self, &message);
        }
        self.emotes.feed_chat(&message);
        self.video.feed_chat(&message);
        self.kickplays.feed_chat(&message);
        self.chaos.feed_chat(&message);
        self.personajes.feed_chat(&message);
        self.clipper.feed_chat(&message);
        self.lines.borrow_mut().chat(message, &self.painter());
    }

    fn apply_alert(&self, alert: Alert, in_chat: bool) {
        let now = now_secs();
        // Las de prueba no suman: ni tiempo, ni metas, ni puntos
        if !alert.test {
            self.resumen.stats.borrow_mut().add_event(&alert, now);
            self.extensible.engine.borrow_mut().handle_alert(&alert, now);
            self.comunidad.engine.borrow_mut().handle_alert(&alert);
            self.clipper.feed_alert(&alert);
            if alert.platform != "kick" || !self.watching_foreign_kick() {
                self.puntos.feed_alert(&alert);
            }
        }
        self.chaos.feed_alert(&alert);
        self.deck.feed_alert(&alert);
        self.personajes.feed_alert(&alert);
        self.alertas.feed_alert(&alert);
        if in_chat {
            self.lines.borrow_mut().alert(&alert);
        }
    }

    fn painter(&self) -> Painter<'_> {
        Painter {
            style: self.chat.style.get(),
            mentions: self.chat.mentions.get(),
            filters: self.chat.filters.get(),
            badge_dir: hub::chat_style::badge_dir(self.config.store.dir()),
            emotes: &self.emotes,
        }
    }

    fn tick(&self) {
        self.comunidad.tick();
        self.puntos.tick();
        self.comandos.tick();
        self.kickplays.tick();
        self.personajes.tick();
        self.clipper.tick();
        mark();
    }

    fn fast_tick(&self) {
        self.clipper.fast_tick();
        self.deck.fast_tick();
        self.chaos.fast_tick();
        self.puntos.fast_tick();
        self.emotes.fast_tick();
        self.video.fast_tick();
    }

    pub fn sync(&self) {
        self.extensible.sync();
        // Antes que «Ahora suena», que muestra el pedido en curso
        self.video.sync();
        self.sonando.engine.borrow_mut().set_request(self.video.track(), now_secs());
        self.sonando.sync();
        self.temas.sync();
        self.deck.sync(self);
        self.chat.sync();
        self.alertas.sync();
        self.clipper.sync();
        self.personajes.sync(self);
        self.comunidad.sync();
        self.puntos.reward_prediction(self.comunidad.engine.borrow_mut().take_hits());
        self.puntos.sync();
        self.comandos.sync();
        self.emotes.sync();
        self.kickplays.sync();
        self.chaos.sync();
        // Con una votación abierta, los números del chat son votos del Chaos
        self.comunidad.engine.borrow_mut().numbers_blocked = self.chaos.voting();
    }

    /// Cómo está una herramienta: clase y texto corto.
    fn state(&self, key: &str) -> Option<(&'static str, &'static str)> {
        Some(match key {
            "chat" => match self.server.get() {
                Some(true) if Platform::ALL.iter().any(|p| self.status.get().is_connected(*p)) => ("bien", "Conectado"),
                Some(true) => ("apagado", "Sin canal"),
                Some(false) => ("error", "Error"),
                None => ("aviso", "Iniciando"),
            },
            "voces" => self.voces.state(&self.tts.get()),
            "extensible" => self.extensible.state(),
            "video" => self.video.state(),
            "kickplays" => self.kickplays.state(),
            "chaos" => self.chaos.state(),
            "deck" => self.deck.state(),
            "clipper" => self.clipper.state(),
            "personajes" => self.personajes.state(),
            "emotes" => self.emotes.state(),
            "puntos" => self.puntos.state(),
            "comandos" => self.comandos.state(self.chat.account().connected()),
            "comunidad" => self.comunidad.state(),
            "sonando" => self.sonando.state(),
            "alertas" => self.alertas.state(),
            _ => return None,
        })
    }

    /// Lo que se ve siempre: servidor, plataformas y el estado de cada herramienta.
    pub fn general(&self) -> Value {
        let status = self.status.get();
        let platforms: serde_json::Map<String, Value> = Platform::ALL.iter().map(|p| (p.key().to_string(), json!({ "bien": status.is_connected(*p), "error": status.error(*p) }))).collect();
        let states: serde_json::Map<String, Value> = tools::KEYS.iter().filter_map(|key| self.state(key).map(|(kind, text)| (key.to_string(), json!([kind, text])))).collect();
        json!({
            "servidor": self.server.get(),
            "plataformas": platforms,
            "herramientas": states,
            "links": self.config.tools.iter().map(|t| (t.id.clone(), json!(self.ajustes.overlay_url(&t.id)))).collect::<serde_json::Map<_, _>>(),
            "nombres": self.config.tools.iter().map(|t| (t.id.clone(), json!(t.tool.name))).collect::<serde_json::Map<_, _>>(),
            "problemas": self.port_problems.get(),
            "obs": self.deck.is_connected(),
            "version": env!("CARGO_PKG_VERSION"),
            "version_nueva": self.new_version.get(),
            "perfil": { "nombre": self.config.kick_profile(), "foto": self.avatar.get() },
        })
    }

    pub fn view(&self, key: &str) -> Value {
        match key {
            "inicio" => self.home(),
            "chat" => self.chat.view(self),
            "comandos" => self.comandos.view(self),
            "voces" => self.voces.view(self),
            "deck" => self.deck.view(self),
            "personajes" => self.personajes.view(self),
            "lienzo" => json!({}),
            "alertas" => self.alertas.view(self),
            "video" => self.video.view(self),
            "emotes" => self.emotes.view(self),
            "sonando" => self.sonando.view(self),
            "comunidad" => self.comunidad.view(self),
            "extensible" => self.extensible.view(self),
            "temas" => self.temas.view(self),
            "chaos" => self.chaos.view(self),
            "kickplays" => self.kickplays.view(self),
            "puntos" => self.puntos.view(self),
            "clipper" => self.clipper.view(self),
            "resumen" => self.resumen.view(self),
            "ajustes" => self.ajustes.view(),
            _ => Value::Null,
        }
    }

    pub fn act(&self, key: &str, name: &str, args: &Value) -> Result<Value, String> {
        let done = match key {
            "general" => self.act_general(name, args),
            "chat" => self.chat.act(self, name, args),
            "comandos" => self.comandos.act(self, name, args),
            "voces" => self.voces.act(self, name, args),
            "deck" => self.deck.act(self, name, args),
            "personajes" => self.personajes.act(self, name, args),
            "lienzo" => lienzo::act(self, name, args),
            "alertas" => self.alertas.act(self, name, args),
            "video" => self.video.act(self, name, args),
            "emotes" => self.emotes.act(self, name, args),
            "sonando" => self.sonando.act(self, name, args),
            "comunidad" => self.comunidad.act(self, name, args),
            "extensible" => self.extensible.act(self, name, args),
            "temas" => self.temas.act(self, name, args),
            "chaos" => self.chaos.act(self, name, args),
            "kickplays" => self.kickplays.act(self, name, args),
            "puntos" => self.puntos.act(self, name, args),
            "clipper" => self.clipper.act(self, name, args),
            "resumen" => self.resumen.act(self, name, args),
            "ajustes" => self.ajustes.act(name, args),
            _ => Err(format!("No existe la herramienta {key}")),
        };
        mark();
        self.sync();
        done
    }

    fn act_general(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "copiar_link" => ajustes::copy(&self.overlay(args)?)?,
            "abrir_link" => ajustes::open(self.overlay(args)?),
            "ayuda" => return Ok(crate::ayuda::view(args["clave"].as_str().unwrap_or(""))),
            "primeros_pasos" => self.config.store.set_value("first_steps", args["valor"].as_bool().unwrap_or(false).into())?,
            "limpiar_registro" => self.log.set(Vec::new()),
            "limpiar_chat" => self.lines.borrow_mut().clear(),
            _ => return Err(format!("Acción desconocida: {name}")),
        }
        Ok(Value::Null)
    }

    /// El link de un overlay; `ruta` si la herramienta tiene más de una página.
    fn overlay(&self, args: &Value) -> Result<String, String> {
        let url = self.ajustes.overlay_url(args["id"].as_str().unwrap_or(""));
        if url.is_empty() {
            return Err("Esa herramienta no tiene link para OBS.".into());
        }
        let base = url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
        Ok(args["ruta"].as_str().map_or(url, |path| format!("{base}{path}")))
    }

    /// Cómo se ve la ventana.
    pub fn look(&self) -> Value {
        let settings = self.config.store.settings();
        json!({ "oscuro": settings["dark_mode"].as_bool().unwrap_or(false), "tamano": settings["text_scale"].as_f64().unwrap_or(1.0) })
    }

    /// Lo que está en juego ahora y conviene tener a mano durante el directo.
    fn running(&self) -> Value {
        let (community, extensible, points) = (self.comunidad.view(self), self.extensible.view(self), self.puntos.view(self));
        let open = |vote: &Value| if matches!(vote["estado"].as_str(), Some("open" | "locked")) { vote.clone() } else { Value::Null };
        let on = |key: &str| self.state(key).filter(|(kind, _)| *kind == "bien").map(|(_, text)| text);
        json!({
            "encuesta": open(&community["encuesta"]),
            "prediccion": open(&community["prediccion"]),
            "extensible": if extensible["activo"] == true { json!({ "estado": extensible["estado"], "restante": extensible["restante"] }) } else { Value::Null },
            "sorteo": if points["sorteo"]["abierto"] == true { json!({ "palabra": points["sorteo"]["palabra"], "anotados": points["sorteo"]["anotados"] }) } else { Value::Null },
            "chaos": on("chaos"),
            "kickplays": on("kickplays"),
            "clipper": on("clipper"),
        })
    }

    fn home(&self) -> Value {
        let tts = self.tts.get();
        let mut found = self.found.get();
        // El micrófono también sirve con faster-whisper de Python: lo informa Personajes IA
        found.whisper |= self.personajes.has_recognition();
        let missing: Vec<Value> = requirements::list(found, tts.neural_engine, tts.online_engine)
            .iter()
            .filter(|need| !need.ok)
            .map(|need| json!({ "nombre": need.name, "falta": need.missing, "ayuda": need.help }))
            .collect();
        json!({
            "faltan": missing,
            "registro": self.log.get(),
            "bienvenida": self.config.accounts().kick.is_empty() && self.config.accounts().twitch.is_empty() && self.config.accounts().youtube.is_empty() && self.config.accounts().tiktok.is_empty(),
            "primeros_pasos": self.config.store.settings()["first_steps"].as_bool().unwrap_or(false),
            "botones": self.deck.quick(self),
            "obs": self.deck.is_connected(),
            "en_juego": self.running(),
            "charla": self.chat.talk(self),
            "eventos": self.resumen.view(self)["destacados"],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orders::NetCommand;
    use hub::kick_account::{AccountEvent, AccountOrder, AccountState};
    use std::path::Path;
    use tokio::sync::mpsc::UnboundedReceiver;

    const SCREENS: [&str; 20] = [
        "inicio", "chat", "comandos", "voces", "deck", "personajes", "lienzo", "alertas", "video", "emotes", "sonando", "comunidad", "extensible", "temas", "chaos", "kickplays", "puntos", "clipper",
        "resumen", "ajustes",
    ];

    /// La app con una carpeta de datos propia y vacía.
    fn app(name: &str) -> (App, UnboundedReceiver<NetCommand>) {
        let dir = std::env::temp_dir().join(format!("hub_desktop_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let backend = dir.join("app/backend");
        std::fs::create_dir_all(&backend).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../backend/tools.json"), backend.join("tools.json")).unwrap();
        // Los clips también van aparte: por defecto se leen los de quien corre las pruebas
        std::fs::write(dir.join("hub_settings.json"), json!({ "clipper": { "folder": dir.join("clips") } }).to_string()).unwrap();
        let config = Config::load_in(dir, &backend, 0).unwrap();
        let (net, orders) = tokio::sync::mpsc::unbounded_channel();
        (App::new(Arc::new(config), net, hub::tts_service::channel().0, Arc::default()), orders)
    }

    fn message(platform: Platform, text: &str) -> HubEvent {
        HubEvent::Chat(ChatMessage::plain(platform, "ana".into(), "#fff".into(), text.into(), Vec::new()))
    }

    fn own_account(name: &str) -> HubEvent {
        HubEvent::KickAccount(AccountEvent::State(AccountState { own_connected: true, own_name: name.into(), ..AccountState::default() }))
    }

    fn says(orders: &mut UnboundedReceiver<NetCommand>) -> usize {
        std::iter::from_fn(|| orders.try_recv().ok()).filter(|o| matches!(o, NetCommand::KickAccount(AccountOrder::Say(_)))).count()
    }

    #[test]
    fn todas_las_pantallas_se_arman_y_las_acciones_inventadas_se_rechazan() {
        let (app, _orders) = app("pantallas");
        app.apply(vec![HubEvent::Tick, HubEvent::FastTick]);
        for screen in SCREENS {
            assert!(app.view(screen).is_object(), "{screen}");
            if screen != "inicio" {
                assert!(app.act(screen, "no_existe", &json!({})).is_err(), "{screen}");
            }
        }
        assert_eq!(app.view("otra"), Value::Null);
        let general = app.general();
        assert_eq!(general["herramientas"].as_object().unwrap().len(), tools::KEYS.len());
        assert!(general["links"]["multichat"].as_str().unwrap().starts_with("http://127.0.0.1:"));
    }

    #[test]
    fn un_mensaje_llega_a_cada_herramienta_que_lo_usa() {
        let (app, _orders) = app("reparto");
        app.apply(vec![message(Platform::Twitch, "hola")]);
        assert_eq!(app.view("resumen")["mensajes"], 1);
        assert_eq!(app.lines.borrow().received, 1);
        assert!(app.lines.borrow_mut().take_fresh().is_some());
        assert!(app.lines.borrow_mut().take_fresh().is_none());
    }

    #[test]
    fn el_chat_de_otro_canal_no_dispara_comandos() {
        let (app, mut orders) = app("ajeno");
        app.act("comandos", "guardar", &json!({ "name": "!redes", "reply": "En la bio" })).unwrap();
        let on = |channel: &str| HubEvent::Status(PlatformStatus { kick: true, kick_channel: Some(channel.into()), ..PlatformStatus::default() });
        app.apply(vec![own_account("tizi"), on("otro"), message(Platform::Kick, "!redes")]);
        assert_eq!(says(&mut orders), 0);
        assert_eq!(app.writer()["lista"], false);
        app.apply(vec![on("tizi"), message(Platform::Kick, "!redes")]);
        assert_eq!(says(&mut orders), 1);
    }
}

//! Personajes IA: panel en vivo, personajes, micrófono e IA y chat.

use crate::app::App;
use crate::form::SectionForm;
use crate::mailbox::Mailbox;
use crate::orders::{Net, NetCommand};
use crate::signal::{mark, push_lines, Signal};
use hub::aichar::{self, default_settings, public_dir, AiChar, AiEvent, Job, CUBISM_LICENSE_URL};
use hub::aichar_llm::{self, Model, GEMINI_MODELS, OPENAI_MODELS, PRICES_CHECKED, PROVIDERS};
use hub::config::Config;
use hub::mic::{MicConfig, MicEvent, MicMode, MicOrder};
use hub::secret;
use hub::summary::{local_time, now_secs};
use hub::tts::short_voice_name;
use hub::tts_service::TtsCommand;
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

const IMAGE_TYPES: [&str; 5] = ["png", "gif", "webp", "jpg", "jpeg"];
const OPAQUE_NOTE: &str = "Esta imagen no tiene fondo transparente: en OBS se va a ver con su recuadro.";
const MAX_LOG: usize = 300;

/// Lo que vuelve de los diálogos de archivos, que corren en otro hilo.
enum Picked {
    Image(String, &'static str, PathBuf),
    NewExpression(String, String, PathBuf),
    ExpressionTalk(String, usize, PathBuf),
    Model(String, PathBuf),
    WhisperDir(PathBuf),
}

type Notice = Signal<Option<(bool, String)>>;

#[derive(Clone)]
pub struct Personajes {
    pub engine: Rc<RefCell<AiChar>>,
    form: SectionForm,
    config: Arc<Config>,
    net: Net,
    root: PathBuf,
    legacy: PathBuf,
    log: Signal<Vec<String>>,
    talk: Signal<Vec<String>>,
    notice: Notice,
    test: Notice,
    core: Notice,
    mailbox: Mailbox<Picked>,
    mic_state: Signal<&'static str>,
    mic_level: Signal<f32>,
    mic_error: Signal<Option<String>>,
    whisper: Signal<Option<bool>>,
    whisper_status: Notice,
    /// Dónde instalar whisper.cpp.
    whisper_dir: Signal<PathBuf>,
    devices: Signal<(Vec<String>, Vec<String>)>,
    device_mail: Mailbox<(Vec<String>, Vec<String>)>,
    was_speaking: Rc<Cell<bool>>,
}

fn revealed(values: &Value) -> Value {
    let mut clear = values.clone();
    for key in ["gemini_key", "openai_key"] {
        clear[key] = json!(secret::reveal(values[key].as_str().unwrap_or("")));
    }
    clear
}

fn masked(values: &Value) -> Value {
    let mut safe = values.clone();
    for key in ["gemini_key", "openai_key"] {
        safe[key] = json!("");
    }
    safe
}

/// Un modelo con su precio, y lo que saldrían mil respuestas cortas de un personaje.
fn model_json(model: &Model) -> Value {
    json!({ "id": model.id, "entrada": model.input, "salida": model.output, "gratis": model.free, "mil": model.cost(1000, 200) * 1000.0 })
}

fn notice_json(notice: &Notice) -> Value {
    match notice.get() {
        Some((ok, texto)) => json!({ "ok": ok, "texto": texto }),
        None => Value::Null,
    }
}

fn text<'a>(args: &'a Value, key: &str) -> &'a str {
    args[key].as_str().unwrap_or("")
}

impl Personajes {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let defaults = default_settings();
        let settings = config.section("aichar", &defaults);
        let root = public_dir(config.store.dir());
        let legacy = config.backend_dir.join("public_aichar");
        let engine = Rc::new(RefCell::new(AiChar::new(revealed(&settings), root.join("speech"), now_secs())));
        let shared = engine.clone();
        let form = SectionForm::new(config.clone(), "aichar", &defaults, move |values| {
            let mut engine = shared.borrow_mut();
            engine.settings = revealed(values);
            engine.touch();
        });
        let page = Personajes {
            engine,
            form,
            config,
            net,
            root,
            legacy,
            log: Signal::new(Vec::new()),
            talk: Signal::new(Vec::new()),
            notice: Signal::new(None),
            test: Signal::new(None),
            core: Signal::new(None),
            mailbox: Mailbox::default(),
            mic_state: Signal::new("off"),
            mic_level: Signal::new(0.0),
            mic_error: Signal::new(None),
            whisper: Signal::new(None),
            whisper_status: Signal::new(None),
            whisper_dir: Signal::new(hub::whisper::default_dir()),
            devices: Signal::new((Vec::new(), Vec::new())),
            device_mail: Mailbox::default(),
            was_speaking: Rc::new(Cell::new(false)),
        };
        page.refresh_devices();
        page.apply_mic();
        let _ = page.net.send(NetCommand::Mic(MicOrder::Check));
        page
    }

    /// Windows tarda en listar los dispositivos: se hace en otro hilo.
    fn refresh_devices(&self) {
        let mail = self.device_mail.clone();
        std::thread::spawn(move || mail.put(hub::mic::devices()));
    }

    /// Manda al micrófono lo que está guardado.
    fn apply_mic(&self) {
        let values = self.form.values();
        let mic = &values["mic"];
        let field = |key: &str, default: &str| mic[key].as_str().unwrap_or(default).to_string();
        let mode = if values["enabled"] == false { MicMode::Off } else { MicMode::parse(mic["mode"].as_str().unwrap_or("off")) };
        let config = MicConfig {
            mode,
            device: field("device", ""),
            model: field("model", "small"),
            language: field("language", "es"),
            threshold: mic["threshold"].as_f64().unwrap_or(4.0) as f32,
            mute_while_speaking: mic["mute_while_speaking"].as_bool().unwrap_or(true),
        };
        let _ = self.net.send(NetCommand::Mic(MicOrder::Configure(config)));
    }

    fn set_mic(&self, key: &str, value: Value) -> Result<(), String> {
        self.form.set_in("mic", key, value)?;
        self.apply_mic();
        Ok(())
    }

    /// Si ya se sabe que hay con qué pasar la voz a texto.
    pub fn has_recognition(&self) -> bool {
        self.whisper.get() == Some(true)
    }

    pub fn on_mic(&self, event: MicEvent) {
        match event {
            MicEvent::State(state) => {
                self.mic_state.set(state);
                if state != "error" {
                    self.mic_error.set(None);
                }
                if state != "recording" {
                    self.mic_level.set(0.0);
                }
            }
            MicEvent::Level(level) => self.mic_level.set(level),
            MicEvent::Heard(text) => {
                let values = self.form.values();
                let need = values["mic"]["mode"] == "always" && values["mic"]["need_name"].as_bool().unwrap_or(true);
                self.engine.borrow_mut().handle_mic(&text, need, now_secs());
            }
            MicEvent::Log(line) => {
                self.mic_error.set(Some(line.clone()));
                push_lines(&self.log, [line], MAX_LOG);
            }
            MicEvent::Available(found) => self.whisper.set(Some(found)),
            MicEvent::Installing(f) => self.whisper_status.set(Some((true, format!("Bajando el reconocimiento de voz… {:.0} %", f * 100.0)))),
            MicEvent::Installed(Ok(())) => self.whisper_status.set(Some((true, "Reconocimiento de voz instalado.".to_string()))),
            MicEvent::Installed(Err(e)) => self.whisper_status.set(Some((false, format!("No se pudo instalar: {e}")))),
        }
    }

    /// Con una salida elegida, la voz suena desde la app y el overlay queda en silencio.
    fn play_here(&self, data: &mut Value) {
        let output = self.form.values()["output"].as_str().unwrap_or("").trim().to_string();
        let audio = data["audio"].as_str().unwrap_or("").to_string();
        let Some(name) = audio.strip_prefix("speech/").filter(|_| !output.is_empty()) else { return };
        if !self.devices.get().1.contains(&output) {
            push_lines(&self.log, [format!("No está conectada la salida «{output}»: la voz suena por el overlay de OBS")], MAX_LOG);
            return;
        }
        data["muted"] = json!(true);
        let (path, id, volume, net) = (
            self.root.join("speech").join(name),
            data["id"].as_u64().unwrap_or(0),
            data["volume"].as_f64().unwrap_or(1.0) as f32,
            self.net.clone(),
        );
        std::thread::spawn(move || {
            let _ = net.send(NetCommand::AiPlayed(id, hub::mic::play_wav(&path, &output, volume)));
        });
    }

    pub fn feed_chat(&self, message: &ChatMessage) {
        self.engine.borrow_mut().handle_chat(message, now_secs());
    }

    pub fn feed_alert(&self, alert: &hub::alerts::Alert) {
        self.engine.borrow_mut().handle_alert(alert, now_secs());
    }

    pub fn tick(&self) {
        self.engine.borrow_mut().tick(now_secs());
    }

    pub fn overlay_done(&self, data: &Value) {
        self.engine.borrow_mut().on_overlay_done(data, now_secs());
    }

    pub fn on_event(&self, event: AiEvent) {
        match event {
            AiEvent::Llm(id, reply) => self.engine.borrow_mut().on_llm(id, reply, now_secs()),
            AiEvent::Voice(id, result) => self.engine.borrow_mut().on_voice(id, result, now_secs()),
            AiEvent::Played(id, result) => self.engine.borrow_mut().on_played(id, result, now_secs()),
            AiEvent::Test(Ok(reply)) => self.test.set(Some((true, format!("Funciona. Respondió: {}", reply.chars().take(80).collect::<String>())))),
            AiEvent::Test(Err(error)) => self.test.set(Some((false, format!("No funcionó: {error}")))),
            AiEvent::Core(Ok(())) => {
                self.core.set(Some((true, "Motor de Live2D instalado.".to_string())));
                self.engine.borrow_mut().touch();
            }
            AiEvent::Core(Err(error)) => self.core.set(Some((false, error))),
        }
    }

    /// Después de cada lote de eventos: voces del TTS, trabajos, overlay y registro.
    pub fn sync(&self, app: &App) {
        let tts = app.tts.get();
        let mut engine = self.engine.borrow_mut();
        engine.voices = tts.voice_names.clone();
        engine.default_voice = tts.settings["default_voice"].as_str().unwrap_or("").to_string();
        engine.tts_banned = tts.settings["banned_words"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
        engine.streamer = self.config.kick_username();
        let (jobs, events, logs, talk) = (engine.take_jobs(), engine.take_events(), engine.take_logs(), engine.take_talk());
        let state = engine.take_changed().then(|| engine.overlay_state());
        drop(engine);
        for job in jobs {
            match job {
                Job::Llm { id, cfg, system, messages } => {
                    let _ = self.net.send(NetCommand::AiLlm { id, cfg, system, messages });
                }
                Job::Voice { id, voice, text, volume, rate, dest } => app.tts_control.send(TtsCommand::ToFile { id, voice, text, volume, rate, dest }),
            }
        }
        for (event, mut data) in events {
            if event == "aichar_say" {
                self.play_here(&mut data);
            }
            let _ = self.net.send(NetCommand::OverlayEvent(event, data));
        }
        let speaking = self.engine.borrow().phase == "speaking";
        if speaking != self.was_speaking.replace(speaking) {
            let _ = self.net.send(NetCommand::Mic(MicOrder::Speaking(speaking)));
        }
        if let Some(listed) = self.device_mail.take() {
            self.devices.set(listed);
        }
        if let Some(state) = state {
            let _ = self.net.send(NetCommand::OverlayState("aichar_state", state));
            mark();
        }
        let time = local_time(now_secs(), "%H:%M:%S");
        push_lines(&self.log, logs.into_iter().map(|l| format!("{time}  {l}")), MAX_LOG);
        push_lines(&self.talk, talk.into_iter().map(|l| format!("{time}  {l}")), MAX_LOG);
        if let Some(picked) = self.mailbox.take() {
            self.apply_pick(picked);
        }
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        let engine = self.engine.borrow();
        let provider = engine.settings["provider"].as_str().unwrap_or("gemini");
        let has_key = !engine.settings[format!("{provider}_key").as_str()].as_str().unwrap_or("").is_empty();
        match engine.phase {
            "speaking" => ("bien", "Hablando"),
            "thinking" | "voice" => ("aviso", "Pensando"),
            _ if !engine.enabled() => ("apagado", "Apagado"),
            _ if !has_key => ("aviso", "Falta la clave"),
            _ => ("bien", "En espera"),
        }
    }

    pub fn view(&self, _app: &App) -> Value {
        let values = self.form.values();
        let engine = self.engine.borrow();
        let activos: Vec<Value> = engine
            .active()
            .into_iter()
            .map(|c| json!({ "id": c["id"], "name": c["name"].as_str().unwrap_or("(sin nombre)") }))
            .collect();
        let principal = engine.main_character().and_then(|m| m["id"].as_str().map(str::to_string));
        let voces: Vec<Value> = engine.voices.iter().map(|v| json!({ "clave": v, "nombre": short_voice_name(v) })).collect();
        let has_gemini = !engine.settings["gemini_key"].as_str().unwrap_or("").is_empty();
        let has_openai = !engine.settings["openai_key"].as_str().unwrap_or("").is_empty();
        let (fase, hablando_quien, cola) = (engine.phase, engine.current_name(), engine.queue_lines());
        let (pedidos_hora, pedidos_total) = (engine.calls_last_hour(now_secs()), engine.calls_total);
        drop(engine);

        let (entradas, salidas) = self.devices.get();
        let installed_dir = hub::whisper::engine_dir();
        let whisper_modelos: Vec<Value> = hub::clip_subs::MODELS
            .iter()
            .map(|(key, name)| {
                json!({
                    "clave": key,
                    "nombre": name,
                    "mb": hub::whisper::model_mb(key),
                    "bajado": installed_dir.as_ref().is_some_and(|d| hub::whisper::has_model(d, key)),
                })
            })
            .collect();

        json!({
            "ajustes": masked(&values),
            "claves": { "gemini": has_gemini, "openai": has_openai },
            "fase": fase,
            "hablando_quien": hablando_quien,
            "cola": cola,
            "activos": activos,
            "principal": principal,
            "pedidos": { "hora": pedidos_hora, "total": pedidos_total },
            "voces": voces,
            "microfono": {
                "estado": self.mic_state.get(),
                "nivel": self.mic_level.get(),
                "error": self.mic_error.get(),
            },
            "dispositivos": { "entradas": entradas, "salidas": salidas },
            "whisper": {
                "disponible": self.whisper.get(),
                "carpeta_instalada": installed_dir.map(|d| d.display().to_string()),
                "carpeta_destino": self.whisper_dir.get().display().to_string(),
                "peso_motor": hub::whisper::ENGINE_MB,
                "modelos": whisper_modelos,
                "estado": notice_json(&self.whisper_status),
            },
            "live2d": {
                "instalado": aichar::has_cubism_core(&self.root, &self.legacy),
                "licencia": CUBISM_LICENSE_URL,
                "estado": notice_json(&self.core),
            },
            "aviso": notice_json(&self.notice),
            "prueba": notice_json(&self.test),
            "proveedores": PROVIDERS,
            "modelos_ia": {
                "gemini": { "elegido": aichar_llm::gemini_model(&values), "opciones": GEMINI_MODELS.iter().map(model_json).collect::<Vec<_>>() },
                "openai": { "elegido": aichar_llm::openai_model(&values), "opciones": OPENAI_MODELS.iter().map(model_json).collect::<Vec<_>>() },
                "fecha": PRICES_CHECKED,
            },
            "conversacion": self.talk.get(),
            "registro": self.log.get(),
        })
    }

    pub fn act(&self, _app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "ajuste" => self.set_setting(args).map(|()| Value::Null),
            "ajuste_mic" => self.set_mic_setting(args).map(|()| Value::Null),
            "plataforma" => self.set_platform(args).map(|()| Value::Null),
            "guardar_clave" => self.save_key(args).map(|()| Value::Null),
            "activar" => {
                let enabled = args["valor"].as_bool().ok_or("Falta el estado.")?;
                self.engine.borrow_mut().set_enabled(enabled, now_secs());
                self.form.set("enabled", json!(enabled))?;
                self.apply_mic();
                Ok(Value::Null)
            }
            "callar" => {
                self.engine.borrow_mut().stop(args["vaciar"].as_bool().unwrap_or(false), now_secs());
                mark();
                Ok(Value::Null)
            }
            "hablar" => self.speak(args),
            "olvidar" => {
                self.engine.borrow_mut().forget(None);
                push_lines(&self.log, ["Los personajes olvidaron la conversación".to_string()], MAX_LOG);
                Ok(Value::Null)
            }
            "limpiar_conversacion" => {
                self.talk.set(Vec::new());
                Ok(Value::Null)
            }
            "limpiar_registro" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            "hablar_mic" => {
                let _ = self.net.send(NetCommand::Mic(MicOrder::TogglePush));
                Ok(Value::Null)
            }
            "actualizar_dispositivos" => {
                self.refresh_devices();
                Ok(Value::Null)
            }
            "nuevo_personaje" => self.add_character(),
            "duplicar_personaje" => self.duplicate_character(text(args, "id")),
            "borrar_personaje" => self.remove_character(text(args, "id")).map(|()| Value::Null),
            "editar_personaje" => self.edit_character(args).map(|()| Value::Null),
            "principal" => self.toggle_main(text(args, "id")).map(|()| Value::Null),
            "probar_voz" => self.test_voice(text(args, "id")).map(|()| Value::Null),
            "elegir_imagen" => self.pick_image(args).map(|()| Value::Null),
            "quitar_imagen" => self.clear_image(args).map(|()| Value::Null),
            "agregar_expresion" => self.add_expression(args).map(|()| Value::Null),
            "expresion_boca" => self.pick_expression_talk(args).map(|()| Value::Null),
            "quitar_expresion" => self.remove_expression(args).map(|()| Value::Null),
            "elegir_modelo" => self.pick_model(text(args, "id")).map(|()| Value::Null),
            "bajar_motor" => {
                self.core.set(Some((true, "Bajando…".to_string())));
                let _ = self.net.send(NetCommand::AiCore(self.root.clone()));
                Ok(Value::Null)
            }
            "probar_ia" => {
                self.test.set(Some((true, "Preguntando…".to_string())));
                let cfg = self.engine.borrow().settings.clone();
                let _ = self.net.send(NetCommand::AiTest(cfg));
                Ok(Value::Null)
            }
            "carpeta_whisper" => {
                let mailbox = self.mailbox.clone();
                std::thread::spawn(move || {
                    if let Some(folder) = rfd::FileDialog::new().set_title("Carpeta para el reconocimiento de voz").pick_folder() {
                        mailbox.put(Picked::WhisperDir(folder.join("whisper")));
                    }
                });
                Ok(Value::Null)
            }
            "instalar_whisper" => self.install_whisper(text(args, "modelo")).map(|()| Value::Null),
            "borrar_whisper" => self.remove_whisper(text(args, "modelo")).map(|()| Value::Null),
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn set_setting(&self, args: &Value) -> Result<(), String> {
        let key = args["clave"].as_str().ok_or("Falta el ajuste.")?;
        if args["grupo"].is_null() && key == "temperature" {
            let parsed = args["valor"]
                .as_f64()
                .or_else(|| args["valor"].as_str().and_then(|s| s.trim().replace(',', ".").parse::<f64>().ok()))
                .unwrap_or(1.0)
                .clamp(0.0, 2.0);
            return self.form.set("temperature", json!(parsed));
        }
        if args["grupo"].is_null() && matches!(key, "gemini_key" | "openai_key") {
            let saved = secret::protect(args["valor"].as_str().unwrap_or("").trim());
            return self.form.set(key, json!(saved));
        }
        if args["grupo"].is_null() && key == "enabled" {
            let enabled = args["valor"].as_bool().ok_or("El valor no sirve.")?;
            self.engine.borrow_mut().set_enabled(enabled, now_secs());
            self.form.set("enabled", json!(enabled))?;
            self.apply_mic();
            return Ok(());
        }
        self.form.set_from(args)
    }

    fn set_mic_setting(&self, args: &Value) -> Result<(), String> {
        let key = args["clave"].as_str().ok_or("Falta el ajuste del micrófono.")?;
        let value = match key {
            "threshold" => {
                let level = args["valor"].as_i64().ok_or("La sensibilidad tiene que ser un número.")?.clamp(1, 20);
                json!(level)
            }
            _ => args["valor"].clone(),
        };
        self.set_mic(key, value)
    }

    fn set_platform(&self, args: &Value) -> Result<(), String> {
        let key = args["clave"].as_str().ok_or("Falta la plataforma.")?;
        let enabled = args["valor"].as_bool().ok_or("Falta el estado de la plataforma.")?;
        let mut platforms = self.form.values()["chat"]["platforms"].clone();
        if !platforms.is_object() {
            platforms = json!({});
        }
        platforms[key] = json!(enabled);
        self.form.set_in("chat", "platforms", platforms)
    }

    fn save_key(&self, args: &Value) -> Result<(), String> {
        let key = match text(args, "proveedor") {
            "openai" => "openai_key",
            "gemini" => "gemini_key",
            _ => return Err("Proveedor desconocido.".to_string()),
        };
        let saved = secret::protect(text(args, "clave").trim());
        self.form.set(key, json!(saved))
    }

    fn speak(&self, args: &Value) -> Result<Value, String> {
        let message = text(args, "texto");
        if message.trim().is_empty() {
            return Err("Escribí algo para decirle.".to_string());
        }
        let active = self.engine.borrow().active();
        let wanted = text(args, "id");
        let character = active
            .iter()
            .find(|c| c["id"] == wanted)
            .or(active.first())
            .cloned()
            .ok_or("No hay ningún personaje en escena.")?;
        let direct = args["directo"].as_bool().unwrap_or(false);
        let sent = self.engine.borrow_mut().ask(&character, "Streamer", message, "", "panel", direct, now_secs());
        if sent {
            mark();
        }
        Ok(json!(sent))
    }

    fn change(&self, id: &str, action: impl FnOnce(&mut Value)) -> Result<(), String> {
        let mut list = self.form.values()["characters"].clone();
        let Some(character) = list.as_array_mut().and_then(|l| l.iter_mut().find(|c| c["id"] == id)) else {
            return Err("No se encontró ese personaje.".to_string());
        };
        action(character);
        self.form.set("characters", list)
    }

    fn add_character(&self) -> Result<Value, String> {
        let character = aichar::new_character();
        let id = character["id"].as_str().unwrap_or("").to_string();
        let mut list = self.form.values()["characters"].clone();
        if let Some(items) = list.as_array_mut() {
            items.push(character);
        }
        self.form.set("characters", list)?;
        Ok(json!(id))
    }

    fn duplicate_character(&self, id: &str) -> Result<Value, String> {
        let character = self.engine.borrow().find(id).ok_or("Elegí un personaje para duplicar.")?;
        let twin = aichar::twin_of(&character);
        let new_id = twin["id"].as_str().unwrap_or("").to_string();
        let mut list = self.form.values()["characters"].clone();
        if let Some(items) = list.as_array_mut() {
            items.push(twin);
        }
        self.form.set("characters", list)?;
        Ok(json!(new_id))
    }

    fn remove_character(&self, id: &str) -> Result<(), String> {
        if id.is_empty() {
            return Err("Elegí un personaje para borrar.".to_string());
        }
        let mut list = self.form.values()["characters"].clone();
        if let Some(items) = list.as_array_mut() {
            items.retain(|c| c["id"] != id);
        }
        self.form.set("characters", list)?;
        if self.form.values()["main"] == id {
            self.form.set("main", json!(""))?;
        }
        self.engine.borrow_mut().forget(Some(id));
        aichar::remove_files(&self.root, id);
        self.notice.set(None);
        Ok(())
    }

    fn edit_character(&self, args: &Value) -> Result<(), String> {
        let id = text(args, "id");
        let field = text(args, "campo");
        let value = &args["valor"];
        match field {
            "name" => {
                let mut text = value.as_str().unwrap_or("").trim().to_string();
                if text.is_empty() {
                    text = "Sin nombre".to_string();
                }
                self.change(id, |c| c["name"] = json!(text))
            }
            "aliases" => self.change(id, |c| c["aliases"] = json!(value.as_str().unwrap_or("").trim())),
            "command" => self.change(id, |c| c["command"] = json!(value.as_str().unwrap_or("").trim().to_lowercase())),
            "active" => {
                let active = value.as_bool().ok_or("Falta el estado.")?;
                self.change(id, |c| c["active"] = json!(active))
            }
            "personality" => self.change(id, |c| c["personality"] = json!(value.as_str().unwrap_or(""))),
            "voice" => self.change(id, |c| c["voice"] = json!(value.as_str().unwrap_or(""))),
            "volume" => {
                let v = value.as_i64().unwrap_or(100).clamp(0, 100);
                self.change(id, |c| c["volume"] = json!(v))
            }
            "rate" => {
                let v = value.as_i64().unwrap_or(0).clamp(-10, 10);
                self.change(id, |c| c["rate"] = json!(v))
            }
            "kind" => {
                let kind = if value.as_str() == Some("live2d") { "live2d" } else { "png" };
                self.change(id, |c| c["kind"] = json!(kind))
            }
            "position" => {
                let pos = match value.as_str().unwrap_or("right") {
                    "left" => "left",
                    "center" => "center",
                    _ => "right",
                };
                self.change(id, |c| c["position"] = json!(pos))
            }
            "height" => {
                let v = value.as_i64().unwrap_or(480).clamp(120, 1080);
                self.change(id, |c| c["height"] = json!(v))
            }
            "bounce" => {
                let v = value.as_i64().unwrap_or(100).clamp(0, 300);
                self.change(id, |c| c["bounce"] = json!(v))
            }
            "mirror" => {
                let mirror = value.as_bool().ok_or("Falta el estado.")?;
                self.change(id, |c| c["mirror"] = json!(mirror))
            }
            "mouth" => {
                let text = value.as_str().unwrap_or("").trim();
                let text = if text.is_empty() { "ParamMouthOpenY" } else { text };
                self.change(id, |c| c["live2d"]["mouth"] = json!(text))
            }
            _ => Err(format!("Campo desconocido: {field}")),
        }
    }

    fn toggle_main(&self, id: &str) -> Result<(), String> {
        let is_main = self.engine.borrow().main_character().is_some_and(|m| m["id"] == id);
        self.form.set("main", json!(if is_main { "" } else { id }))
    }

    fn test_voice(&self, id: &str) -> Result<(), String> {
        let character = self.engine.borrow().find(id).ok_or("No se encontró ese personaje.")?;
        let text = format!("Hola, soy {}. ¿Se me escucha bien?", character["name"].as_str().unwrap_or("yo"));
        self.engine.borrow_mut().ask(&character, "Prueba", &text, "", "panel", true, now_secs());
        mark();
        Ok(())
    }

    fn pick_file(&self, title: &str, filter: (&'static str, Vec<&'static str>), wrap: impl FnOnce(PathBuf) -> Picked + Send + 'static) {
        let (mailbox, title) = (self.mailbox.clone(), title.to_string());
        std::thread::spawn(move || {
            if let Some(file) = rfd::FileDialog::new().set_title(title).add_filter(filter.0, &filter.1).pick_file() {
                mailbox.put(wrap(file));
            }
        });
    }

    fn pick_image(&self, args: &Value) -> Result<(), String> {
        let id = text(args, "id").to_string();
        let key: &'static str = match text(args, "clave") {
            "idle" => "idle",
            "talk" => "talk",
            _ => return Err("Imagen desconocida.".to_string()),
        };
        self.pick_file("Elegir imagen", ("Imágenes", IMAGE_TYPES.to_vec()), move |file| Picked::Image(id, key, file));
        Ok(())
    }

    fn clear_image(&self, args: &Value) -> Result<(), String> {
        let id = text(args, "id");
        let key = match text(args, "clave") {
            "idle" => "idle",
            "talk" => "talk",
            _ => return Err("Imagen desconocida.".to_string()),
        };
        self.change(id, |c| c["images"][key] = json!(""))
    }

    fn add_expression(&self, args: &Value) -> Result<(), String> {
        let id = text(args, "id").to_string();
        let name = text(args, "nombre").trim().to_lowercase();
        if name.is_empty() {
            return Err("Primero escribí el nombre de la expresión.".to_string());
        }
        self.pick_file(&format!("Imagen de «{name}»"), ("Imágenes", IMAGE_TYPES.to_vec()), move |file| Picked::NewExpression(id, name, file));
        Ok(())
    }

    fn pick_expression_talk(&self, args: &Value) -> Result<(), String> {
        let id = text(args, "id").to_string();
        let index = args["indice"].as_u64().ok_or("Elegí una expresión.")? as usize;
        self.pick_file("Boca abierta", ("Imágenes", IMAGE_TYPES.to_vec()), move |file| Picked::ExpressionTalk(id, index, file));
        Ok(())
    }

    fn remove_expression(&self, args: &Value) -> Result<(), String> {
        let id = text(args, "id");
        let index = args["indice"].as_u64().ok_or("Elegí una expresión.")? as usize;
        self.change(id, |c| {
            if let Some(list) = c["expressions"].as_array_mut().filter(|l| index < l.len()) {
                list.remove(index);
            }
        })
    }

    fn pick_model(&self, id: &str) -> Result<(), String> {
        let id = id.to_string();
        self.pick_file("Elegir modelo Live2D", ("Modelo Live2D", vec!["json"]), move |file| Picked::Model(id, file));
        Ok(())
    }

    fn copy(&self, id: &str, path: &Path, prefix: &str) -> Option<String> {
        match aichar::copy_image(&self.root, id, path, prefix, now_secs() as u64) {
            Ok(saved) => {
                self.notice.set(aichar::looks_opaque(path).then(|| (false, OPAQUE_NOTE.to_string())));
                Some(saved)
            }
            Err(e) => {
                self.notice.set(Some((false, e)));
                None
            }
        }
    }

    fn apply_pick(&self, picked: Picked) {
        match picked {
            Picked::Image(id, key, path) => {
                if let Some(saved) = self.copy(&id, &path, key) {
                    let _ = self.change(&id, |c| c["images"][key] = json!(saved));
                }
            }
            Picked::NewExpression(id, name, path) => {
                if let Some(saved) = self.copy(&id, &path, &format!("exp_{name}")) {
                    let _ = self.change(&id, |c| {
                        if !c["expressions"].is_array() {
                            c["expressions"] = json!([]);
                        }
                        let list = c["expressions"].as_array_mut().expect("recién creada");
                        match list.iter_mut().find(|e| e["name"] == name.as_str()) {
                            Some(found) => found["idle"] = json!(saved),
                            None => list.push(json!({ "name": name, "idle": saved, "talk": "" })),
                        }
                    });
                }
            }
            Picked::ExpressionTalk(id, index, path) => {
                if let Some(saved) = self.copy(&id, &path, &format!("exp_{index}_talk")) {
                    let _ = self.change(&id, |c| c["expressions"][index]["talk"] = json!(saved));
                }
            }
            Picked::Model(id, path) => match aichar::copy_live2d(&self.root, &id, &path) {
                Ok((model, expressions)) => {
                    self.notice.set(None);
                    let _ = self.change(&id, |c| {
                        c["live2d"]["model"] = json!(model);
                        c["live2d"]["expressions"] = json!(expressions);
                    });
                }
                Err(e) => self.notice.set(Some((false, e))),
            },
            Picked::WhisperDir(dir) => self.whisper_dir.set(dir),
        }
    }

    fn install_whisper(&self, model: &str) -> Result<(), String> {
        let Some((key, _)) = hub::clip_subs::MODELS.iter().find(|(k, _)| *k == model) else {
            return Err("Ese modelo no existe.".to_string());
        };
        let dir = hub::whisper::engine_dir().unwrap_or_else(|| self.whisper_dir.get());
        self.whisper_status.set(Some((true, "Bajando el reconocimiento de voz…".to_string())));
        self.set_mic("model", json!(key))?;
        let _ = self.net.send(NetCommand::Mic(MicOrder::Install(dir, (*key).to_string())));
        Ok(())
    }

    fn remove_whisper(&self, model: &str) -> Result<(), String> {
        let Some((key, name)) = hub::clip_subs::MODELS.iter().find(|(k, _)| *k == model) else {
            return Err("Ese modelo no existe.".to_string());
        };
        let dir = hub::whisper::engine_dir().ok_or("El reconocimiento de voz no está instalado.")?;
        match hub::whisper::remove_model(&dir, key) {
            Ok(()) => {
                self.whisper_status.set(Some((true, format!("Borré {name} ({} MB).", hub::whisper::model_mb(key)))));
                Ok(())
            }
            Err(e) => {
                self.whisper_status.set(Some((false, format!("No se pudo borrar: {e}"))));
                Err(format!("No se pudo borrar: {e}"))
            }
        }
    }
}

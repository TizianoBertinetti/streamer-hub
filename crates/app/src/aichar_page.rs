//! Personajes IA: panel en vivo, personajes e IA y chat (`app/aichar_ui.py` y compañía).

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
use creamui_widgets::{AutoScrollController, SelectController, TextController};
use hub::aichar::{self, default_settings, public_dir, AiChar, AiEvent, Job, CUBISM_LICENSE_URL};
use hub::aichar_llm::{GEMINI_MODELS, OPENAI_MODELS, PROVIDERS};
use hub::config::Config;
use hub::secret;
use hub::mic::{MicConfig, MicEvent, MicMode, MicOrder};
use hub::summary::{local_time, now_secs};
use hub::tts::short_voice_name;
use hub::tts_service::TtsCommand;
use hub::ChatMessage;
use serde_json::{json, Value};
use crate::mailbox::Mailbox;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const PERMISSIONS: Choices = &[("all", "Todos"), ("subs", "Subs, VIPs y mods"), ("mods", "Solo mods")];
const POSITIONS: [(&str, &str); 3] = [("left", "Izquierda"), ("center", "Centro"), ("right", "Derecha")];
const PLATFORMS: [(&str, &str); 4] = [("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube")];
const IMAGE_TYPES: [&str; 5] = ["png", "gif", "webp", "jpg", "jpeg"];
const OPAQUE_NOTE: &str = "△ Esta imagen no tiene fondo transparente: en OBS se va a ver con su recuadro.";
const MAX_LOG: usize = 300;

/// Lo que elige el diálogo de archivos, que corre en otro hilo.
enum Picked {
    Image(String, &'static str, PathBuf),
    NewExpression(String, String, PathBuf),
    ExpressionTalk(String, usize, PathBuf),
    Model(String, PathBuf),
}

type Pick = Mailbox<Picked>;
type Notice = Signal<Option<(bool, String)>>;

/// Los campos del personaje elegido.
#[derive(Clone)]
struct CharEditor {
    id: String,
    name: TextController,
    aliases: TextController,
    command: TextController,
    personality: TextController,
    volume: TextController,
    rate: TextController,
    height: TextController,
    bounce: TextController,
    mouth: TextController,
    voice: SelectController,
    expression: TextController,
    chosen: Signal<Option<usize>>,
}

#[derive(Clone)]
pub struct AiCharPage {
    pub engine: Rc<RefCell<AiChar>>,
    form: SectionForm,
    config: Arc<Config>,
    net: UnboundedSender<NetCommand>,
    root: PathBuf,
    legacy: PathBuf,
    tab: Signal<usize>,
    scrolls: [SmoothScroll; 3],
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    talk: Signal<Vec<String>>,
    talk_scroll: AutoScrollController,
    version: Signal<u64>,
    say: TextController,
    say_char: SelectController,
    editor: Signal<Option<CharEditor>>,
    confirm_delete: Signal<bool>,
    notice: Notice,
    test: Notice,
    core: Notice,
    mailbox: Pick,
    gemini_key: TextController,
    openai_key: TextController,
    temperature: TextController,
    rules: TextController,
    mic_state: Signal<&'static str>,
    mic_level: Signal<f32>,
    mic_error: Signal<Option<String>>,
    whisper: Signal<Option<bool>>,
    whisper_status: Notice,
    /// Dónde instalar whisper.cpp.
    whisper_dir: Signal<PathBuf>,
    /// El modelo que se va a instalar.
    whisper_pick: Signal<usize>,
    devices: Signal<(Vec<String>, Vec<String>)>,
    device_mail: Mailbox<(Vec<String>, Vec<String>)>,
    mic_device: SelectController,
    output: SelectController,
    was_speaking: Rc<std::cell::Cell<bool>>,
}

const MIC_MODES: [(&str, &str); 3] = [("off", "Apagado"), ("push", "Pulsar para hablar"), ("always", "Siempre escuchando")];
const LANGUAGES: [(&str, &str); 4] = [("", "Detectar solo"), ("es", "Español"), ("en", "Inglés"), ("pt", "Portugués")];

fn revealed(values: &Value) -> Value {
    let mut clear = values.clone();
    for key in ["gemini_key", "openai_key"] {
        clear[key] = json!(secret::reveal(values[key].as_str().unwrap_or("")));
    }
    clear
}

fn number_of(input: &TextController, min: i64, max: i64, default: i64) -> i64 {
    input.value().trim().parse::<i64>().unwrap_or(default).clamp(min, max)
}

impl AiCharPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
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
        let clear = revealed(&settings);
        let page = AiCharPage {
            engine,
            form,
            config,
            net,
            root,
            legacy,
            tab: Signal::new(0),
            scrolls: std::array::from_fn(|_| SmoothScroll::default()),
            log: Signal::new(Vec::new()),
            log_scroll: AutoScrollController::new(),
            talk: Signal::new(Vec::new()),
            talk_scroll: AutoScrollController::new(),
            version: Signal::new(0),
            say: TextController::default(),
            say_char: SelectController::new(0),
            editor: Signal::new(None),
            confirm_delete: Signal::new(false),
            notice: Signal::new(None),
            test: Signal::new(None),
            core: Signal::new(None),
            mailbox: Mailbox::default(),
            gemini_key: TextController::new(clear["gemini_key"].as_str().unwrap_or("")),
            openai_key: TextController::new(clear["openai_key"].as_str().unwrap_or("")),
            temperature: TextController::new(clear["temperature"].as_f64().unwrap_or(1.0).to_string()),
            rules: TextController::new(clear["rules"].as_str().unwrap_or("")),
            mic_state: Signal::new("off"),
            mic_level: Signal::new(0.0),
            mic_error: Signal::new(None),
            whisper: Signal::new(None),
            whisper_status: Signal::new(None),
            whisper_dir: Signal::new(hub::whisper::default_dir()),
            whisper_pick: Signal::new(0),
            devices: Signal::new((Vec::new(), Vec::new())),
            device_mail: Mailbox::default(),
            mic_device: SelectController::new(0),
            output: SelectController::new(0),
            was_speaking: Rc::new(std::cell::Cell::new(false)),
        };
        page.refresh_devices();
        page.apply_mic();
        let _ = page.net.send(NetCommand::Mic(MicOrder::Check));
        let first = page.engine.borrow().characters().first().and_then(|c| c["id"].as_str().map(str::to_string));
        if let Some(id) = first {
            page.select(&id);
        }
        page
    }

    /// Windows tarda en listar los dispositivos: se hace en otro hilo.
    fn refresh_devices(&self) {
        let mail = self.device_mail.clone();
        std::thread::spawn(move || mail.put(hub::mic::devices()));
    }

    /// Manda al micrófono lo que está guardado.
    fn apply_mic(&self) {
        let values = self.form.peek();
        let mic = &values["mic"];
        let text = |key: &str, default: &str| mic[key].as_str().unwrap_or(default).to_string();
        let mode = if values["enabled"] == false { MicMode::Off } else { MicMode::parse(mic["mode"].as_str().unwrap_or("off")) };
        let config = MicConfig {
            mode,
            device: text("device", ""),
            model: text("model", "small"),
            language: text("language", "es"),
            threshold: mic["threshold"].as_f64().unwrap_or(4.0) as f32,
            mute_while_speaking: mic["mute_while_speaking"].as_bool().unwrap_or(true),
        };
        let _ = self.net.send(NetCommand::Mic(MicOrder::Configure(config)));
    }

    fn set_mic(&self, key: &str, value: Value) {
        self.form.set_in("mic", key, value);
        self.apply_mic();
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
                let values = self.form.peek();
                let need = values["mic"]["mode"] == "always" && values["mic"]["need_name"].as_bool().unwrap_or(true);
                self.engine.borrow_mut().handle_mic(&text, need, now_secs());
            }
            MicEvent::Log(line) => {
                self.mic_error.set(Some(line.clone()));
                self.log.update(|list| list.push(line));
            }
            MicEvent::Available(found) => self.whisper.set(Some(found)),
            MicEvent::Installing(f) => self.whisper_status.set(Some((true, format!("Bajando el reconocimiento de voz… {:.0} %", f * 100.0)))),
            MicEvent::Installed(Ok(())) => self.whisper_status.set(Some((true, "○ Reconocimiento de voz instalado.".to_string()))),
            MicEvent::Installed(Err(e)) => self.whisper_status.set(Some((false, format!("× No se pudo instalar: {e}")))),
        }
    }

    /// Con una salida elegida, la voz suena desde la app y el overlay queda en silencio.
    fn play_here(&self, data: &mut Value) {
        let output = self.form.peek()["output"].as_str().unwrap_or("").trim().to_string();
        let audio = data["audio"].as_str().unwrap_or("").to_string();
        let Some(name) = audio.strip_prefix("speech/").filter(|_| !output.is_empty()) else { return };
        if !self.devices.peek().1.contains(&output) {
            self.log.update(|list| list.push(format!("△ No está conectada la salida «{output}»: la voz suena por el overlay de OBS")));
            return;
        }
        data["muted"] = json!(true);
        let (path, id, volume, net) = (self.root.join("speech").join(name), data["id"].as_u64().unwrap_or(0), data["volume"].as_f64().unwrap_or(1.0) as f32, self.net.clone());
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
            AiEvent::Test(Ok(reply)) => self.test.set(Some((true, format!("○ Funciona. Respondió: {}", reply.chars().take(80).collect::<String>())))),
            AiEvent::Test(Err(error)) => self.test.set(Some((false, format!("× No funcionó: {error}")))),
            AiEvent::Core(Ok(())) => {
                self.core.set(Some((true, "○ Motor de Live2D instalado.".to_string())));
                self.engine.borrow_mut().touch();
            }
            AiEvent::Core(Err(error)) => self.core.set(Some((false, format!("× {error}")))),
        }
    }

    /// Después de cada lote de eventos: voces del TTS, trabajos, overlay y registro.
    pub fn sync(&self, ui: &Ui) {
        let tts = ui.tts.peek();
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
                Job::Voice { id, voice, text, volume, rate, dest } => ui.tts_control.send(TtsCommand::ToFile { id, voice, text, volume, rate, dest }),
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
        let listed = self.device_mail.take();
        if let Some(listed) = listed {
            let values = self.form.peek();
            let at = |list: &[String], current: &str| list.iter().position(|name| name == current).map_or(0, |i| i + 1);
            self.mic_device.select(at(&listed.0, values["mic"]["device"].as_str().unwrap_or("")));
            self.output.select(at(&listed.1, values["output"].as_str().unwrap_or("")));
            self.devices.set(listed);
        }
        if let Some(state) = state {
            let _ = self.net.send(NetCommand::OverlayState("aichar_state", state));
            self.version.update(|v| *v += 1);
        }
        let time = local_time(now_secs(), "%H:%M:%S");
        let append = |signal: &Signal<Vec<String>>, lines: Vec<String>| {
            if !lines.is_empty() {
                signal.update(|list| {
                    list.extend(lines.iter().map(|l| format!("{time}  {l}")));
                    let extra = list.len().saturating_sub(MAX_LOG);
                    list.drain(..extra);
                });
            }
        };
        append(&self.log, logs);
        append(&self.talk, talk);
        let picked = self.mailbox.take();
        if let Some(picked) = picked {
            self.apply_pick(picked);
        }
    }

    pub fn badge(&self) -> (Light, &'static str) {
        let engine = self.engine.borrow();
        let provider = engine.settings["provider"].as_str().unwrap_or("gemini");
        let has_key = !engine.settings[format!("{provider}_key").as_str()].as_str().unwrap_or("").is_empty();
        match engine.phase {
            "speaking" => (Light::Ok, "Hablando"),
            "thinking" | "voice" => (Light::Warn, "Pensando"),
            _ if !engine.enabled() => (Light::Idle, "Apagado"),
            _ if !has_key => (Light::Warn, "Falta la clave"),
            _ => (Light::Ok, "En espera"),
        }
    }

    fn current(&self) -> Option<Value> {
        let id = self.editor.peek()?.id;
        self.engine.borrow().find(&id)
    }

    /// Cambia al personaje y guarda.
    fn change(&self, id: &str, action: impl FnOnce(&mut Value)) {
        let mut list = self.form.peek()["characters"].clone();
        if let Some(character) = list.as_array_mut().and_then(|l| l.iter_mut().find(|c| c["id"] == id)) {
            action(character);
            self.form.set("characters", list);
            self.version.update(|v| *v += 1);
        }
    }

    fn select(&self, id: &str) {
        let Some(character) = self.engine.borrow().find(id) else {
            self.editor.set(None);
            return;
        };
        let text = |key: &str| TextController::new(character[key].as_str().unwrap_or(""));
        let number = |key: &str, default: i64| TextController::new(character[key].as_i64().unwrap_or(default).to_string());
        let voices = self.engine.borrow().voices.clone();
        let voice = character["voice"].as_str().unwrap_or("");
        self.confirm_delete.set(false);
        self.notice.set(None);
        self.editor.set(Some(CharEditor {
            id: id.to_string(),
            name: text("name"),
            aliases: text("aliases"),
            command: text("command"),
            personality: text("personality"),
            volume: number("volume", 100),
            rate: number("rate", 0),
            height: number("height", 480),
            bounce: number("bounce", 100),
            mouth: TextController::new(character["live2d"]["mouth"].as_str().unwrap_or("ParamMouthOpenY")),
            voice: SelectController::new(voices.iter().position(|v| v == voice).map_or(0, |i| i + 1)),
            expression: TextController::default(),
            chosen: Signal::new(None),
        }));
    }

    fn pick_file(&self, title: &str, filter: (&'static str, Vec<&'static str>), wrap: impl FnOnce(PathBuf) -> Picked + Send + 'static) {
        let (mailbox, title) = (self.mailbox.clone(), title.to_string());
        std::thread::spawn(move || {
            if let Some(file) = rfd::FileDialog::new().set_title(title).add_filter(filter.0, &filter.1).pick_file() {
                mailbox.put(wrap(file));
            }
        });
    }

    fn copy(&self, id: &str, path: &std::path::Path, prefix: &str) -> Option<String> {
        match aichar::copy_image(&self.root, id, path, prefix, now_secs() as u64) {
            Ok(saved) => {
                self.notice.set(aichar::looks_opaque(path).then(|| (false, OPAQUE_NOTE.to_string())));
                Some(saved)
            }
            Err(e) => {
                self.notice.set(Some((false, format!("× {e}"))));
                None
            }
        }
    }

    fn apply_pick(&self, picked: Picked) {
        match picked {
            Picked::Image(id, key, path) => {
                if let Some(saved) = self.copy(&id, &path, key) {
                    self.change(&id, |c| c["images"][key] = json!(saved));
                }
            }
            Picked::NewExpression(id, name, path) => {
                if let Some(saved) = self.copy(&id, &path, &format!("exp_{name}")) {
                    self.change(&id, |c| {
                        if !c["expressions"].is_array() {
                            c["expressions"] = json!([]);
                        }
                        let list = c["expressions"].as_array_mut().expect("recién creada");
                        match list.iter_mut().find(|e| e["name"] == name.as_str()) {
                            Some(found) => found["idle"] = json!(saved),
                            None => list.push(json!({ "name": name, "idle": saved, "talk": "" })),
                        }
                    });
                    if let Some(editor) = self.editor.peek() {
                        editor.expression.set_value(String::new());
                    }
                }
            }
            Picked::ExpressionTalk(id, index, path) => {
                if let Some(saved) = self.copy(&id, &path, &format!("exp_{index}_talk")) {
                    self.change(&id, |c| c["expressions"][index]["talk"] = json!(saved));
                }
            }
            Picked::Model(id, path) => match aichar::copy_live2d(&self.root, &id, &path) {
                Ok((model, expressions)) => {
                    self.notice.set(None);
                    self.change(&id, |c| {
                        c["live2d"]["model"] = json!(model);
                        c["live2d"]["expressions"] = json!(expressions);
                    });
                }
                Err(e) => self.notice.set(Some((false, format!("× {e}")))),
            },
        }
    }
}

const PHASES: [(&str, bool, &str); 4] = [("", true, "En espera"), ("thinking", false, "Pensando…"), ("voice", false, "Preparando la voz…"), ("speaking", true, "Hablando")];

fn live_panel(page: &AiCharPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let (ok, phase) = PHASES.iter().find(|(key, _, _)| *key == engine.phase).map_or((true, "En espera"), |(_, ok, text)| (*ok, *text));
    let phase = engine.current_name().filter(|_| !engine.phase.is_empty()).map_or_else(|| phase.to_string(), |name| format!("{name}: {}", phase.to_lowercase()));
    let (queue, enabled, busy) = (engine.queue_lines(), engine.enabled(), !engine.phase.is_empty() || !engine.queue_lines().is_empty());
    drop(engine);
    let mut body = vec![status_text(ok, phase)];
    if queue.is_empty() {
        body.push(note("La cola está vacía."));
    }
    body.extend(queue.into_iter().map(|line| paragraph(line, pal().ink_2, 12.0)));
    let owner = page.clone();
    let toggle = check("Contestar al chat y a las alertas", enabled, move || {
        owner.engine.borrow_mut().set_enabled(!enabled, now_secs());
        owner.form.set("enabled", json!(!enabled));
    });
    let mut row = vec![toggle, spacer()];
    if busy {
        let owner = page.clone();
        row.push(button("Callar", Kind::Danger, move || owner.engine.borrow_mut().stop(false, now_secs())));
    }
    body.push(line(8.0, row));
    let owner = page.clone();
    let clear = small_button("Vaciar cola", Kind::Ghost, move || owner.engine.borrow_mut().stop(true, now_secs()));
    panel_with("En escena", vec![clear], false, body)
}

fn talk_panel(page: &AiCharPage) -> BoxedWidget {
    let active = page.engine.borrow().active();
    let names: Vec<String> = if active.is_empty() { vec!["Sin personajes en escena".to_string()] } else { active.iter().map(|c| c["name"].as_str().unwrap_or("(sin nombre)").to_string()).collect() };
    let send = |text: &str, direct: bool, kind: Kind| {
        let (owner, list) = (page.clone(), active.clone());
        button(text, kind, move || {
            let message = owner.say.value();
            let Some(character) = list.get(owner.say_char.selected()).or(list.first()) else { return };
            if owner.engine.borrow_mut().ask(character, "Streamer", &message, "", "panel", direct, now_secs()) {
                owner.say.set_value(String::new());
            }
        })
    };
    panel(
        "Hablale",
        vec![
            field("Personaje", select(&names, &page.say_char, |_| {})),
            field("Mensaje", text_field(&page.say, "Escribí lo que le dirías", Dimension::Percent(1.0))),
            line(8.0, vec![send("Preguntarle", false, Kind::Primary), send("Que lo diga tal cual", true, Kind::Normal)]),
            note("«Que lo diga tal cual» no pasa por la IA: sirve para probar la voz y el overlay."),
        ],
    )
}

fn log_panel(title: &str, lines: &Signal<Vec<String>>, scroll: &AutoScrollController, height: f32, extra: Vec<BoxedWidget>) -> BoxedWidget {
    let rows = lines.get().iter().map(|l| log_line(l)).collect();
    let target = lines.clone();
    let mut actions = extra;
    actions.push(small_button("Limpiar", Kind::Ghost, move || target.set(Vec::new())));
    panel_with(title, actions, false, vec![console(rows, scroll, Some(height))])
}

fn mic_panel(page: &AiCharPage) -> BoxedWidget {
    let values = page.form.values();
    let mode = values["mic"]["mode"].as_str().unwrap_or("off").to_string();
    let active = MIC_MODES.iter().position(|(key, _)| *key == mode).unwrap_or(0);
    let labels: Vec<&str> = MIC_MODES.iter().map(|(_, name)| *name).collect();
    let owner = page.clone();
    let mut body = vec![segmented(&labels, active, move |i| owner.set_mic("mode", json!(MIC_MODES[i].0))), progress_bar(page.mic_level.get())];
    let state = page.mic_state.get();
    let (ok, text) = match state {
        "recording" => (true, "○ Grabando…"),
        "transcribing" => (true, "Pasando a texto…"),
        "ready" if mode == "push" => (true, "○ Listo: tocá «Hablar»."),
        "ready" => (true, "○ Escuchando."),
        "error" => (false, "× El micrófono no se pudo abrir."),
        _ => (true, "Micrófono apagado."),
    };
    body.push(status_text(ok, text));
    body.extend(page.mic_error.get().map(|e| status_text(false, e)));
    if page.whisper.get() == Some(false) && mode != "off" {
        body.push(status_text(false, "△ Falta instalar el reconocimiento de voz: está en la pestaña IA y chat."));
    }
    if mode == "push" {
        let net = page.net.clone();
        let recording = state == "recording";
        body.push(line(8.0, vec![button(if recording { "Mandar" } else { "Hablar" }, if recording { Kind::Danger } else { Kind::Primary }, move || {
            let _ = net.send(NetCommand::Mic(MicOrder::TogglePush));
        })]));
    }
    panel("Micrófono", body)
}

/// Una lista de dispositivos con la opción de no elegir ninguno.
fn device_select(first: &str, list: &[String], current: &str, control: &SelectController, on_pick: impl Fn(String) + 'static) -> BoxedWidget {
    let mut names = vec![first.to_string()];
    names.extend(list.iter().cloned());
    let absent = !current.is_empty() && !list.iter().any(|name| name == current);
    if absent {
        names.push(format!("{current} (no conectado)"));
        control.select(names.len() - 1);
    }
    let chosen = list.to_vec();
    select(&names, control, move |i| {
        if i == 0 {
            on_pick(String::new());
        } else if let Some(name) = chosen.get(i - 1) {
            on_pick(name.clone());
        }
    })
}

fn mic_settings_panel(page: &AiCharPage) -> BoxedWidget {
    let values = page.form.values();
    let (inputs, outputs) = page.devices.get();
    let owner = page.clone();
    let device = device_select("El predeterminado de Windows", &inputs, values["mic"]["device"].as_str().unwrap_or(""), &page.mic_device, move |name| owner.set_mic("device", json!(name)));
    let owner = page.clone();
    let output = device_select("El overlay de OBS (fuente de navegador)", &outputs, values["output"].as_str().unwrap_or(""), &page.output, move |name| owner.form.set("output", json!(name)));
    let refresh = page.clone();
    let update = small_button("Actualizar", Kind::Ghost, move || refresh.refresh_devices());
    let choose = |key: &'static str, options: &'static [(&'static str, &'static str)]| {
        let current = values["mic"][key].as_str().unwrap_or("").to_string();
        let active = options.iter().position(|(k, _)| *k == current).unwrap_or(0);
        let labels: Vec<&str> = options.iter().map(|(_, name)| *name).collect();
        let owner = page.clone();
        segmented(&labels, active, move |i| owner.set_mic(key, json!(options[i].0)))
    };
    let flag = |name: &str, key: &'static str, default: bool| {
        let checked = values["mic"][key].as_bool().unwrap_or(default);
        let owner = page.clone();
        check(name, checked, move || owner.set_mic(key, json!(!checked)))
    };
    let level = values["mic"]["threshold"].as_i64().unwrap_or(4);
    let (lower, higher) = (page.clone(), page.clone());
    let threshold = field_line(
        6.0,
        vec![
            small_button("−", Kind::Ghost, move || lower.set_mic("threshold", json!((level - 1).max(1)))),
            Box::new(label(level.to_string(), pal().ink, 13.0)),
            small_button("+", Kind::Ghost, move || higher.set_mic("threshold", json!((level + 1).min(20)))),
        ],
    );
    let mut body = vec![
        field("Micrófono", device),
        field("Reconocimiento", choose("model", &hub::clip_subs::MODELS)),
        field("Idioma", choose("language", &LANGUAGES)),
        field("Sensibilidad", threshold),
        note("Siempre escuchando: más bajo te escucha aunque hables bajito (y también el ruido)."),
        flag("Siempre escuchando: solo si nombrás a un personaje", "need_name", true),
        flag("No escuchar mientras habla un personaje", "mute_while_speaking", true),
        field("Salida de la voz", output),
    ];
    match (page.whisper.get(), hub::whisper::engine_dir()) {
        (Some(true), Some(dir)) => {
            body.push(status_text(true, format!("○ Reconocimiento de voz instalado en {}", dir.display())));
            body.extend(whisper_models(page, &dir));
        }
        (Some(true), None) => body.extend(install_whisper(page, status_text(true, "○ Usa faster-whisper de Python. Con whisper.cpp no hace falta Python."))),
        (Some(false), _) => body.extend(install_whisper(page, status_text(false, "△ Falta instalar el reconocimiento de voz (una vez)."))),
        (None, _) => {}
    }
    if let Some((ok, text)) = page.whisper_status.get() {
        body.push(status_text(ok, text));
    }
    body.push(note("Pasa la voz a texto en tu compu (sin internet ni costo) con whisper.cpp; es el mismo que los subtítulos del Clipper. No viene con el programa: se instala aparte, en la carpeta que elijas. Rápido alcanza para casi todo; Preciso y El mejor se equivocan menos pero tardan más. Un modelo que no esté bajado se baja la primera vez que lo usás."));
    panel_with("Micrófono y audio", vec![update], false, body)
}

/// Nombre y peso de cada modelo.
fn model_title(index: usize) -> String {
    let (key, name) = hub::clip_subs::MODELS[index];
    format!("{name} · {} MB", hub::whisper::model_mb(key))
}

/// Pide bajar un modelo (y el programa, si falta) y lo deja elegido para el micrófono.
fn download_model(page: &AiCharPage, dir: PathBuf, index: usize) {
    let key = hub::clip_subs::MODELS[index].0;
    page.whisper_status.set(Some((true, "Bajando el reconocimiento de voz…".to_string())));
    page.set_mic("model", json!(key));
    let _ = page.net.send(NetCommand::Mic(MicOrder::Install(dir, key.to_string())));
}

/// Los modelos, cuáles están bajados, y bajar o borrar cada uno.
fn whisper_models(page: &AiCharPage, dir: &std::path::Path) -> Vec<BoxedWidget> {
    let mut rows = Vec::new();
    for (index, (key, _)) in hub::clip_subs::MODELS.iter().enumerate() {
        let (owner, folder) = (page.clone(), dir.to_path_buf());
        let action = if hub::whisper::has_model(dir, key) {
            let state = label("Bajado", pal().ok_ink, 12.0);
            let erase = small_button("Borrar", Kind::Ghost, move || {
                let text = match hub::whisper::remove_model(&folder, key) {
                    Ok(()) => (true, format!("○ Borré {}.", model_title(index))),
                    Err(e) => (false, format!("× No se pudo borrar: {e}")),
                };
                owner.whisper_status.set(Some(text));
            });
            field_line(8.0, vec![Box::new(state), erase])
        } else {
            field_line(8.0, vec![small_button("Bajar", Kind::Normal, move || download_model(&owner, folder.clone(), index))])
        };
        rows.push(field(&model_title(index), action));
    }
    rows
}

/// Elegir la carpeta y el modelo, e instalar whisper.cpp.
fn install_whisper(page: &AiCharPage, headline: BoxedWidget) -> Vec<BoxedWidget> {
    let dir = page.whisper_dir.get();
    let pick = page.whisper_pick.get();
    let titles: Vec<String> = (0..hub::clip_subs::MODELS.len()).map(model_title).collect();
    let labels: Vec<&str> = titles.iter().map(String::as_str).collect();
    let picker_model = page.whisper_pick.clone();
    let models = segmented(&labels, pick, move |i| picker_model.set(i));
    let picker = page.whisper_dir.clone();
    let choose = small_button("Elegir otra carpeta", Kind::Ghost, move || {
        if let Some(folder) = rfd::FileDialog::new().set_title("Carpeta para el reconocimiento de voz").pick_folder() {
            picker.set(folder.join("whisper"));
        }
    });
    let (owner, target) = (page.clone(), dir.clone());
    let total = hub::whisper::ENGINE_MB + hub::whisper::model_mb(hub::clip_subs::MODELS[pick].0);
    vec![
        headline,
        paragraph("Versión a instalar (después podés bajar las otras):", pal().ink_2, 12.0),
        line(0.0, vec![models]),
        paragraph(format!("Se instala en {} (unos {total} MB)", dir.display()), pal().ink_2, 12.0),
        line(8.0, vec![button("Instalar reconocimiento de voz", Kind::Normal, move || download_model(&owner, target.clone(), pick)), choose]),
    ]
}

fn panel_tab(ui: &Ui, page: &AiCharPage) -> BoxedWidget {
    let _ = page.version.get();
    let owner = page.clone();
    let forget = small_button("Olvidar todo", Kind::Ghost, move || {
        owner.engine.borrow_mut().forget(None);
        owner.log.update(|list| list.push("○ Los personajes olvidaron la conversación".to_string()));
    });
    let left = vec![live_panel(page), talk_panel(page), log_panel("Conversación", &page.talk, &page.talk_scroll, 220.0, vec![forget])];
    let mut right = vec![mic_panel(page)];
    if let Ok(settings) = &ui.settings {
        right.push(settings_page::obs_link_panel(settings, "aichar"));
    }
    right.push(log_panel("Actividad", &page.log, &page.log_scroll, 130.0, Vec::new()));
    scroll_page(&page.scrolls[0], vec![columns(left, right)])
}

fn roster_panel(page: &AiCharPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let (characters, main) = (engine.characters(), engine.main_character());
    drop(engine);
    let current = page.editor.get().map(|e| e.id);
    let mut body: Vec<BoxedWidget> = characters
        .iter()
        .map(|c| {
            let id = c["id"].as_str().unwrap_or("").to_string();
            let mark = if c["active"] == true { "○" } else { "  " };
            let star = if main.as_ref().is_some_and(|m| m["id"] == c["id"]) { "  · principal" } else { "" };
            let text = format!("{mark} {}{star}", c["name"].as_str().unwrap_or("(sin nombre)"));
            let owner = page.clone();
            let selected = current.as_deref() == Some(id.as_str());
            list_row(selected, move || owner.select(&id), vec![Box::new(label(text, pal().ink, 13.0))])
        })
        .collect();
    let owner = page.clone();
    let add = button("Nuevo", Kind::Primary, move || {
        let character = aichar::new_character();
        let id = character["id"].as_str().unwrap_or("").to_string();
        let mut list = owner.form.peek()["characters"].clone();
        if let Some(items) = list.as_array_mut() {
            items.push(character);
        }
        owner.form.set("characters", list);
        owner.select(&id);
    });
    let owner = page.clone();
    let copy = button("Duplicar", Kind::Normal, move || {
        let Some(character) = owner.current() else { return };
        let twin = aichar::twin_of(&character);
        let id = twin["id"].as_str().unwrap_or("").to_string();
        let mut list = owner.form.peek()["characters"].clone();
        if let Some(items) = list.as_array_mut() {
            items.push(twin);
        }
        owner.form.set("characters", list);
        owner.select(&id);
    });
    let ask = page.confirm_delete.clone();
    body.push(line(8.0, vec![add, copy, button("Borrar", Kind::Danger, move || ask.set(true))]));
    if page.confirm_delete.get() {
        let name = page.current().map_or(String::new(), |c| c["name"].as_str().unwrap_or("").to_string());
        body.push(paragraph(format!("¿Borrar a {name}? Se borran también sus imágenes copiadas (los archivos originales quedan donde estaban)."), pal().warn_ink, 13.0));
        let owner = page.clone();
        let yes = small_button("Borrar", Kind::Danger, move || {
            let Some(id) = owner.editor.peek().map(|e| e.id) else { return };
            let mut list = owner.form.peek()["characters"].clone();
            if let Some(items) = list.as_array_mut() {
                items.retain(|c| c["id"] != id.as_str());
            }
            owner.form.set("characters", list.clone());
            if owner.form.peek()["main"] == id.as_str() {
                owner.form.set("main", json!(""));
            }
            owner.engine.borrow_mut().forget(Some(&id));
            aichar::remove_files(&owner.root, &id);
            owner.confirm_delete.set(false);
            match list[0]["id"].as_str() {
                Some(first) => owner.select(first),
                None => owner.editor.set(None),
            }
        });
        let no = page.confirm_delete.clone();
        body.push(line(8.0, vec![yes, small_button("No", Kind::Normal, move || no.set(false))]));
    }
    body.push(note("Los marcados con ○ están en escena: aparecen en OBS y contestan."));
    panel("Personajes", body)
}

fn text_input(page: &AiCharPage, editor: &CharEditor, input: &TextController, key: &'static str, hint: &str, lower: bool) -> BoxedWidget {
    let (owner, id, value) = (page.clone(), editor.id.clone(), input.clone());
    commit_field(input, hint, Dimension::Percent(1.0), move || {
        let mut text = value.value().trim().to_string();
        if lower {
            text = text.to_lowercase();
        }
        if key == "name" && text.is_empty() {
            text = "Sin nombre".to_string();
        }
        owner.change(&id, |c| c[key] = json!(text));
    })
}

fn number_input(page: &AiCharPage, editor: &CharEditor, input: &TextController, key: &'static str, range: (i64, i64), unit: &str) -> BoxedWidget {
    let (owner, id, value) = (page.clone(), editor.id.clone(), input.clone());
    let cell = commit_field(input, "", Dimension::Length(70.0), move || {
        let next = number_of(&value, range.0, range.1, range.0.max(0));
        value.set_value(next.to_string());
        owner.change(&id, |c| c[key] = json!(next));
    });
    field_line(6.0, vec![cell, Box::new(label(unit, pal().ink_3, 12.0))])
}

fn who_panel(page: &AiCharPage, editor: &CharEditor, character: &Value) -> BoxedWidget {
    let active = character["active"] == true;
    let is_main = page.engine.borrow().main_character().is_some_and(|m| m["id"] == character["id"]);
    let (owner, id) = (page.clone(), editor.id.clone());
    let scene = check("En escena", active, move || owner.change(&id, |c| c["active"] = json!(!active)));
    let (owner, id) = (page.clone(), editor.id.clone());
    let main = check("Principal (comando general y alertas)", is_main, move || {
        owner.form.set("main", json!(if is_main { "" } else { id.as_str() }));
        owner.version.update(|v| *v += 1);
    });
    panel(
        "Personaje",
        vec![
            field("Nombre", text_input(page, editor, &editor.name, "name", "", false)),
            field("Apodos", text_input(page, editor, &editor.aliases, "aliases", "apodos separados por coma", false)),
            field("Comando", text_input(page, editor, &editor.command, "command", "!pato", true)),
            scene,
            main,
        ],
    )
}

fn mind_panel(page: &AiCharPage, editor: &CharEditor) -> BoxedWidget {
    let (owner, id, input) = (page.clone(), editor.id.clone(), editor.personality.clone());
    let save = button("Guardar personalidad", Kind::Normal, move || owner.change(&id, |c| c["personality"] = json!(input.value())));
    panel(
        "Personalidad",
        vec![
            text_area(&editor.personality, "Quién es, cómo habla, qué le gusta, qué odia, sus muletillas…", 130.0),
            line(8.0, vec![spacer(), save]),
            note("Cuanto más concreta, mejor: «habla como un pirata viejo, odia a las gaviotas y exagera todo» funciona mejor que «gracioso»."),
        ],
    )
}

fn voice_panel(page: &AiCharPage, editor: &CharEditor, character: &Value) -> BoxedWidget {
    let voices = page.engine.borrow().voices.clone();
    let names: Vec<String> = std::iter::once("La predeterminada del TTS".to_string()).chain(voices.iter().map(|v| short_voice_name(v))).collect();
    let (owner, id) = (page.clone(), editor.id.clone());
    let choose = select(&names, &editor.voice, move |i| {
        let voice = i.checked_sub(1).and_then(|i| voices.get(i)).cloned().unwrap_or_default();
        owner.change(&id, |c| c["voice"] = json!(voice));
    });
    let (owner, tester) = (page.clone(), character.clone());
    let test = button("Probar voz", Kind::Normal, move || {
        let text = format!("Hola, soy {}. ¿Se me escucha bien?", tester["name"].as_str().unwrap_or("yo"));
        owner.engine.borrow_mut().ask(&tester, "Prueba", &text, "", "panel", true, now_secs());
    });
    panel(
        "Voz",
        vec![
            field("Voz", choose),
            field("Volumen", number_input(page, editor, &editor.volume, "volume", (0, 100), "%")),
            field("Velocidad", number_input(page, editor, &editor.rate, "rate", (-10, 10), "de -10 a 10")),
            line(8.0, vec![test]),
            note("Son las voces de Texto a voz. Se escuchan por el overlay de OBS."),
        ],
    )
}

fn image_row(page: &AiCharPage, editor: &CharEditor, character: &Value, key: &'static str, name: &str) -> BoxedWidget {
    let path = character["images"][key].as_str().unwrap_or("").to_string();
    let (owner, id) = (page.clone(), editor.id.clone());
    let pick = button("Elegir…", Kind::Normal, move || {
        let id = id.clone();
        owner.pick_file("Elegir imagen", ("Imágenes", IMAGE_TYPES.to_vec()), move |file| Picked::Image(id, key, file));
    });
    let (owner, id) = (page.clone(), editor.id.clone());
    let clear = button("Quitar", Kind::Ghost, move || owner.change(&id, |c| c["images"][key] = json!("")));
    let shown = if path.is_empty() { "Sin imagen".to_string() } else { path };
    field(name, field_line(6.0, vec![Box::new(label(shown, pal().ink_2, 12.0)), spacer(), pick, clear]))
}

fn png_editor(page: &AiCharPage, editor: &CharEditor, character: &Value) -> Vec<BoxedWidget> {
    let mut body = vec![image_row(page, editor, character, "idle", "Boca cerrada"), image_row(page, editor, character, "talk", "Boca abierta"), Box::new(caption("Expresiones"))];
    let chosen = editor.chosen.get();
    for (index, expression) in character["expressions"].as_array().into_iter().flatten().enumerate() {
        let talk = if expression["talk"].as_str().is_some_and(|t| !t.is_empty()) { " + boca abierta" } else { "" };
        let text = format!("{}{talk}", expression["name"].as_str().unwrap_or(""));
        let target = editor.chosen.clone();
        body.push(list_row(chosen == Some(index), move || target.set(Some(index)), vec![Box::new(label(text, pal().ink, 13.0))]));
    }
    let (owner, id, input) = (page.clone(), editor.id.clone(), editor.expression.clone());
    let add = button("Agregar con imagen…", Kind::Normal, move || {
        let name = input.value().trim().to_lowercase();
        if name.is_empty() {
            owner.notice.set(Some((false, "△ Primero escribí el nombre de la expresión.".to_string())));
            return;
        }
        let id = id.clone();
        owner.pick_file(&format!("Imagen de «{name}»"), ("Imágenes", IMAGE_TYPES.to_vec()), move |file| Picked::NewExpression(id, name, file));
    });
    body.push(field_line(6.0, vec![text_field(&editor.expression, "nombre, por ejemplo: enojado", Dimension::Percent(1.0)), add]));
    if let Some(index) = chosen {
        let (owner, id) = (page.clone(), editor.id.clone());
        let talk = button("Boca abierta de la elegida…", Kind::Normal, move || {
            let id = id.clone();
            owner.pick_file("Boca abierta", ("Imágenes", IMAGE_TYPES.to_vec()), move |file| Picked::ExpressionTalk(id, index, file));
        });
        let (owner, id, selection) = (page.clone(), editor.id.clone(), editor.chosen.clone());
        let remove = button("Quitar", Kind::Ghost, move || {
            owner.change(&id, |c| {
                if let Some(list) = c["expressions"].as_array_mut().filter(|l| index < l.len()) {
                    list.remove(index);
                }
            });
            selection.set(None);
        });
        body.push(line(8.0, vec![talk, remove]));
    }
    body.push(note("La IA elige la expresión según lo que dice. Sin imagen propia de boca abierta, la expresión solo rebota."));
    body
}

fn live2d_editor(page: &AiCharPage, editor: &CharEditor, character: &Value) -> Vec<BoxedWidget> {
    let model = character["live2d"]["model"].as_str().unwrap_or("");
    let (owner, id) = (page.clone(), editor.id.clone());
    let pick = button("Elegir .model3.json…", Kind::Normal, move || {
        let id = id.clone();
        owner.pick_file("Elegir modelo Live2D", ("Modelo Live2D", vec!["json"]), move |file| Picked::Model(id, file));
    });
    let (owner, id, input) = (page.clone(), editor.id.clone(), editor.mouth.clone());
    let mouth = commit_field(&editor.mouth, "ParamMouthOpenY", Dimension::Percent(1.0), move || {
        let text = input.value().trim().to_string();
        let text = if text.is_empty() { "ParamMouthOpenY".to_string() } else { text };
        owner.change(&id, |c| c["live2d"]["mouth"] = json!(text));
    });
    let expressions = aichar::expression_names(&json!({ "kind": "live2d", "live2d": character["live2d"] }));
    let installed = aichar::has_cubism_core(&page.root, &page.legacy);
    let (owner, root) = (page.clone(), page.root.clone());
    let download = button(if installed { "Volver a bajar" } else { "Bajar el motor de Live2D" }, Kind::Normal, move || {
        owner.core.set(Some((true, "Bajando…".to_string())));
        let _ = owner.net.send(NetCommand::AiCore(root.clone()));
    });
    let status = page.core.get().unwrap_or_else(|| if installed { (true, "○ Instalado".to_string()) } else { (false, "△ Falta: sin él los modelos Live2D no se ven".to_string()) });
    vec![
        field("Modelo", field_line(6.0, vec![Box::new(label(if model.is_empty() { "Sin modelo" } else { model }, pal().ink_2, 12.0)), spacer(), pick])),
        field("Parámetro de la boca", mouth),
        field("Expresiones", paragraph(if expressions.is_empty() { "El modelo no trae expresiones.".to_string() } else { expressions.join(", ") }, pal().ink_2, 13.0)),
        field("Motor", field_line(8.0, vec![download, status_text(status.0, status.1)])),
        note(format!("Modelos de Cubism 3 o 4 (los de VTube Studio). El motor de Live2D es de Live2D Inc. y tiene su propia licencia: se baja una sola vez desde su sitio. Al bajarlo aceptás su licencia ({CUBISM_LICENSE_URL}).")),
    ]
}

fn look_panel(ui: &Ui, page: &AiCharPage, editor: &CharEditor, character: &Value) -> BoxedWidget {
    let live2d = character["kind"] == "live2d";
    let (owner, id) = (page.clone(), editor.id.clone());
    let mut body = vec![segmented(&["Imagen PNG", "Live2D"], usize::from(live2d), move |i| owner.change(&id, |c| c["kind"] = json!(if i == 1 { "live2d" } else { "png" })))];
    body.extend(if live2d { live2d_editor(page, editor, character) } else { png_editor(page, editor, character) });
    if let Some((ok, text)) = page.notice.get() {
        body.push(status_text(ok, text));
    }
    body.push(hairline(pal().line));
    let names = POSITIONS.map(|(_, name)| name);
    let active = POSITIONS.iter().position(|(key, _)| Some(*key) == character["position"].as_str()).unwrap_or(2);
    let (owner, id) = (page.clone(), editor.id.clone());
    body.push(field("Posición", segmented(&names, active, move |i| owner.change(&id, |c| c["position"] = json!(POSITIONS[i].0)))));
    body.push(field("Alto", number_input(page, editor, &editor.height, "height", (120, 1080), "px")));
    body.push(field("Rebote", number_input(page, editor, &editor.bounce, "bounce", (0, 300), "%")));
    let mirror = character["mirror"] == true;
    let (owner, id) = (page.clone(), editor.id.clone());
    body.push(check("Espejar (mirar para el otro lado)", mirror, move || owner.change(&id, |c| c["mirror"] = json!(!mirror))));
    let mut column = vec![panel("Apariencia", body)];
    if let Ok(settings) = &ui.settings {
        let path = format!("/?char={}", editor.id);
        column.push(settings_page::obs_links_panel(settings, "aichar", &[(path.as_str(), "Solo este personaje")], "Sirve para ubicarlo a mano en OBS."));
    }
    stack(column)
}

fn characters_tab(ui: &Ui, page: &AiCharPage) -> BoxedWidget {
    let _ = page.version.get();
    let Some(editor) = page.editor.get() else {
        return scroll_page(&page.scrolls[1], vec![roster_panel(page)]);
    };
    let Some(character) = page.engine.borrow().find(&editor.id) else {
        return scroll_page(&page.scrolls[1], vec![roster_panel(page)]);
    };
    let top = columns(vec![roster_panel(page)], vec![who_panel(page, &editor, &character)]);
    let bottom = columns(vec![mind_panel(page, &editor), voice_panel(page, &editor, &character)], vec![look_panel(ui, page, &editor, &character)]);
    scroll_page(&page.scrolls[1], vec![top, bottom])
}

fn key_field(page: &AiCharPage, input: &TextController, key: &'static str) -> BoxedWidget {
    let (form, value) = (page.form.clone(), input.clone());
    password_commit(input, "pegá tu clave", Dimension::Percent(1.0), move || {
        let saved = secret::protect(value.value().trim());
        if saved != form.peek()[key].as_str().unwrap_or("") {
            form.set(key, json!(saved));
        }
    })
}

fn brain_panel(page: &AiCharPage) -> BoxedWidget {
    let form = &page.form;
    let openai = form.values()["provider"] == "openai";
    let mut body = vec![field("Servicio", form.choice("provider", &PROVIDERS))];
    if openai {
        body.push(field("Clave (API key)", key_field(page, &page.openai_key, "openai_key")));
        body.push(note("La sacás de platform.openai.com/api-keys"));
        body.push(field("Modelo", form.text("openai_model", OPENAI_MODELS[0])));
        body.push(note(format!("Por ejemplo: {}.", OPENAI_MODELS.join(", "))));
        body.push(field("Dirección", form.text("openai_base", "vacío = api.openai.com")));
    } else {
        body.push(field("Clave (API key)", key_field(page, &page.gemini_key, "gemini_key")));
        body.push(note("La sacás de aistudio.google.com/apikey"));
        body.push(field("Modelo", form.text("gemini_model", GEMINI_MODELS[0])));
        body.push(note(format!("Por ejemplo: {}.", GEMINI_MODELS.join(", "))));
    }
    let (owner, input) = (page.clone(), page.temperature.clone());
    body.push(field(
        "Creatividad",
        commit_field(&page.temperature, "1", Dimension::Length(70.0), move || {
            let next = input.value().trim().replace(',', ".").parse::<f64>().unwrap_or(1.0).clamp(0.0, 2.0);
            input.set_value(next.to_string());
            owner.form.set("temperature", json!(next));
        }),
    ));
    body.push(field("Largo", form.number("max_sentences", 1, 6, "oraciones")));
    body.push(field("Tope", form.number("max_chars", 60, 1000, "letras")));
    body.push(field("Memoria", form.number("history", 0, 30, "intercambios")));
    body.push(field("Tope por hora", form.number("max_per_hour", 0, 2000, "pedidos (0 = sin tope)")));
    let (used, total) = {
        let engine = page.engine.borrow();
        (engine.calls_last_hour(now_secs()), engine.calls_total)
    };
    body.push(field("Pedidos", paragraph(format!("{used} en la última hora · {total} desde que abriste la app"), pal().ink_2, 13.0)));
    body.push(form.check("Moderar lo que dicen antes de que salga al aire", "moderation"));
    let owner = page.clone();
    body.push(line(
        8.0,
        vec![button("Probar conexión", Kind::Primary, move || {
            owner.test.set(Some((true, "Preguntando…".to_string())));
            let cfg = owner.engine.borrow().settings.clone();
            let _ = owner.net.send(NetCommand::AiTest(cfg));
        })],
    ));
    if let Some((ok, text)) = page.test.get() {
        body.push(status_text(ok, text));
    }
    body.push(note("La clave se guarda cifrada con tu usuario de Windows y no va en la copia de seguridad: al restaurarla en otra PC hay que pegarla de nuevo."));
    body.push(note("Privacidad: los mensajes del chat (con los nombres de quien escribe) y los de las donaciones se mandan a Google u OpenAI para que el personaje conteste. Con una clave gratis de Gemini, Google puede usarlos para mejorar sus productos: para un canal con público, conviene una clave paga y avisarlo en el panel del canal."));
    body.push(note("Con un servicio compatible que no tenga moderación, apagala: si no, el personaje no dice nada."));
    panel("Inteligencia artificial", body)
}

fn rules_panel(page: &AiCharPage) -> BoxedWidget {
    let form = &page.form;
    let (owner, input) = (page.clone(), page.rules.clone());
    let save = button("Guardar reglas", Kind::Normal, move || owner.form.set("rules", json!(input.value())));
    panel(
        "Reglas para todos",
        vec![
            field("Tu nombre", form.text("streamer_name", "vacío = el perfil de Kick")),
            text_area(&page.rules, "", 110.0),
            line(8.0, vec![spacer(), save]),
            form.check("Mostrar lo que dicen en un globo", "subtitles"),
            form.check("Mostrar a los personajes solo mientras hablan", "only_talking"),
            field("Palabras prohibidas", form.list("banned_words", "palabras separadas por coma")),
            note("Si la respuesta tiene una, aunque venga con espacios, puntos o números en vez de letras, el personaje no dice nada. También cuentan las del Texto a voz."),
        ],
    )
}

fn chat_panel(page: &AiCharPage) -> BoxedWidget {
    let form = &page.form;
    let platforms = PLATFORMS.iter().map(|(key, name)| form.check_in_group(name, "chat", "platforms", key)).collect();
    panel(
        "Chat",
        vec![
            field("Comando general", form.text_in("chat", "command", "!ia")),
            form.check_in("Contestar cuando nombran a un personaje", "chat", "mentions"),
            form.check_in("Escuchar el chat y comentarlo", "chat", "listen"),
            field("Escuchar cada", form.number_in("chat", "listen_seconds", 10, 600, "s")),
            form.check_in("Contestar mensajes del chat al azar", "chat", "random"),
            field("Al azar cada", form.number_in("chat", "random_seconds", 15, 900, "s")),
            form.check_in("Comentar subs, regalos, donaciones y raids", "chat", "alerts"),
            field("Quién puede", form.choice_in("chat", "permission", PERMISSIONS)),
            field("Cooldown", form.number_in("chat", "cooldown", 0, 600, "s por usuario")),
            field("Cola", form.number_in("chat", "max_queue", 1, 20, "mensajes")),
            field("Descartar", form.number_in("chat", "max_wait", 0, 600, "s esperando (0 = nunca)")),
            field("Plataformas", field_line(14.0, platforms)),
            field("Bloqueados", form.list_in("chat", "blocked_users", "usuarios separados por coma")),
            field("Bots", form.list_in("chat", "ignore", "usuarios separados por coma")),
            note("Mods, VIPs y el streamer no tienen cooldown. El micrófono y lo que escribís en el Panel pasan antes que el chat."),
        ],
    )
}

fn ai_tab(page: &AiCharPage) -> BoxedWidget {
    scroll_page(&page.scrolls[2], vec![columns(vec![brain_panel(page), rules_panel(page)], vec![mic_settings_panel(page), chat_panel(page)])])
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.aichar else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let tab = page.tab.clone();
    let tabs = index_tabs(&["Panel", "Personajes", "IA y chat"], page.tab.get(), move |i| tab.set(i));
    let body = match page.tab.get() {
        0 => panel_tab(ui, page),
        1 => characters_tab(ui, page),
        _ => ai_tab(page),
    };
    stack(vec![tabs, body])
}

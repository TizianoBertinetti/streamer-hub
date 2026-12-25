//! Une las reglas del TTS (`tts`) con el bus, las voces de Windows (`tts_sapi`) y las neuronales y
//! en línea (`tts_external`).

use crate::config::Config;
use crate::events::HubEvent;
use crate::tts::{clean_setting, short_voice_name, Job, TtsEngine};
use crate::tts_external::{is_external, Engines};
use crate::tts_sapi::{self, Command, Reply};
use crate::Bus;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::task::AbortHandle;

const TEST_PHRASE: &str = "Hola, esta es una prueba de la voz.";

/// Lo que la ventana muestra de la pantalla de Texto a voz.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TtsState {
    pub ready: bool,
    pub enabled: bool,
    pub paused: bool,
    pub now: Option<String>,
    /// Cada mensaje con su número.
    pub queue: Vec<(u64, String)>,
    pub voices: Vec<String>,
    /// El nombre completo de cada voz de `voices`, que es su clave en los ajustes.
    pub voice_names: Vec<String>,
    /// Dispositivos de audio instalados.
    pub outputs: Vec<String>,
    /// La sección `tts` tal como se está usando.
    pub settings: Value,
    pub default_voice: String,
    /// Están los archivos de las voces neuronales.
    pub neural_engine: bool,
    /// Está el paquete de las voces en línea.
    pub online_engine: bool,
}

/// Lo que cambia en una voz; lo que queda en `None` no se toca.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VoiceEdit {
    pub enabled: Option<bool>,
    pub command: Option<String>,
    pub volume: Option<i64>,
    pub rate: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TtsCommand {
    Skip,
    Clear,
    TogglePause,
    Remove(u64),
    Test,
    /// Lee un texto con esa voz (nombre completo).
    TestVoice(String, String),
    /// Cambia un ajuste de la sección `tts` y lo guarda.
    Set(String, Value),
    SetVoice(String, VoiceEdit),
    /// Las voces en línea elegidas.
    SetOnlineVoices(Vec<String>),
    /// Se bajó o se borró una voz: hay que volver a listarlas.
    RefreshVoices,
    /// Graba la voz de un personaje a un archivo.
    ToFile { id: u64, voice: String, text: String, volume: u16, rate: i32, dest: PathBuf },
}

/// Para mandarle órdenes al TTS desde la ventana.
#[derive(Clone)]
pub struct TtsControl(UnboundedSender<TtsCommand>);

impl TtsControl {
    pub fn send(&self, command: TtsCommand) {
        let _ = self.0.send(command);
    }
}

pub fn channel() -> (TtsControl, UnboundedReceiver<TtsCommand>) {
    let (tx, rx) = unbounded_channel();
    (TtsControl(tx), rx)
}

fn state_of(engine: &TtsEngine, ready: bool, engines: &Engines, outputs: &[String]) -> TtsState {
    TtsState {
        ready,
        enabled: engine.settings.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        paused: engine.paused,
        now: engine.current.as_ref().map(TtsEngine::describe),
        queue: engine.queue.iter().map(|i| (i.id, TtsEngine::describe(i))).collect(),
        voices: engine.voices.iter().map(|v| short_voice_name(v)).collect(),
        voice_names: engine.voices.clone(),
        outputs: outputs.to_vec(),
        settings: engine.settings.clone(),
        default_voice: short_voice_name(&engine.default_voice()),
        neural_engine: engines.has_neural(),
        online_engine: engines.has_online(),
    }
}

/// Aplica los cambios a una voz, respetando los límites de cada valor.
fn edit_voice(settings: &mut Value, name: &str, edit: VoiceEdit) {
    let Some(voice) = settings["voices"].get_mut(name).filter(|v| v.is_object()) else { return };
    if let Some(enabled) = edit.enabled {
        voice["enabled"] = enabled.into();
    }
    if let Some(command) = edit.command {
        voice["command"] = crate::tts::clean_voice_command(&command).into();
    }
    if let Some(volume) = edit.volume {
        voice["volume"] = volume.clamp(0, 100).into();
    }
    if let Some(rate) = edit.rate {
        voice["rate"] = rate.clamp(-10, 10).into();
    }
}

/// Un mensaje cuyo audio todavía se está armando.
struct Synth {
    job: Job,
    task: AbortHandle,
}

type SynthResult = (u64, Result<PathBuf, String>);

struct Service {
    engine: TtsEngine,
    bus: Bus,
    voice: Sender<Command>,
    engines: Arc<Engines>,
    folder: PathBuf,
    synth: Option<Synth>,
    synth_done: UnboundedSender<SynthResult>,
    ready: bool,
    last: TtsState,
    config: Arc<Config>,
    saved_user_voices: Value,
    outputs: Vec<String>,
    windows_voices: Vec<String>,
    /// Hay cambios en las voces sin guardar: los deslizadores mandan muchos seguidos.
    voices_dirty: bool,
}

impl Service {
    fn log(&self, line: String) {
        self.bus.send_app(HubEvent::TtsLog(line));
    }

    fn save_setting(&self, key: &str, value: Value) {
        if let Err(e) = self.config.store.set_in_section("tts", key, value) {
            self.log(format!("× {e}"));
        }
    }

    fn save_voices(&mut self) {
        if std::mem::take(&mut self.voices_dirty) {
            self.save_setting("voices", self.engine.settings["voices"].clone());
        }
    }

    fn command(&mut self, command: TtsCommand) {
        match command {
            TtsCommand::Skip => self.engine.skip(),
            TtsCommand::Clear => self.engine.clear(),
            TtsCommand::TogglePause => self.engine.set_paused(!self.engine.paused),
            TtsCommand::Remove(id) => self.engine.remove(id),
            TtsCommand::Test => {
                let voice = self.engine.default_voice();
                self.engine.speak_test(voice, TEST_PHRASE.into());
            }
            TtsCommand::TestVoice(voice, text) => self.engine.speak_test(voice, text),
            TtsCommand::Set(key, value) => match clean_setting(&key, &value) {
                Some(clean) => {
                    self.engine.settings[key.as_str()] = clean.clone();
                    self.save_setting(&key, clean);
                }
                None => self.log(format!("× Ajuste no válido: {key}")),
            },
            TtsCommand::SetOnlineVoices(list) => {
                let value = Value::from(list);
                self.engine.settings["online_voices"] = value.clone();
                self.save_setting("online_voices", value);
                self.refresh_voices();
            }
            TtsCommand::RefreshVoices => self.refresh_voices(),
            TtsCommand::ToFile { id, voice, text, volume, rate, dest } => {
                let (engines, bus) = (self.engines.clone(), self.bus.clone());
                tokio::spawn(async move {
                    let result = if is_external(&voice) {
                        engines.synthesize(&voice, &text, rate, &dest).await
                    } else {
                        tokio::task::spawn_blocking(move || tts_sapi::save_to_file(&voice, &text, volume, rate, &dest)).await.unwrap_or_else(|e| Err(e.to_string()))
                    };
                    bus.send_app(HubEvent::AiChar(crate::aichar::AiEvent::Voice(id, result)));
                });
            }
            TtsCommand::SetVoice(name, edit) => {
                edit_voice(&mut self.engine.settings, &name, edit);
                self.voices_dirty = true;
            }
        }
    }

    fn refresh_voices(&mut self) {
        if self.ready {
            self.voices_ready(self.windows_voices.clone(), self.outputs.clone());
        }
    }

    /// Windows ya listó sus voces: se les suman las neuronales y las en línea.
    fn voices_ready(&mut self, mut voices: Vec<String>, outputs: Vec<String>) {
        self.windows_voices = voices.clone();
        let output = self.engine.settings.get("output").and_then(Value::as_str).unwrap_or("").to_string();
        if !output.is_empty() && !outputs.contains(&output) {
            self.log(format!("△ La salida «{output}» no está: se usa la predeterminada"));
        }
        for line in self.engines.warnings(&self.engine.settings) {
            self.log(line);
        }
        voices.extend(self.engines.voices(&self.engine.settings));
        if voices.is_empty() {
            self.log("× No hay voces disponibles".into());
        }
        self.engine.set_voices(voices);
        self.outputs = outputs;
        self.voices_dirty = true;
        self.ready = true;
    }

    fn start(&mut self, job: Job) {
        if !is_external(&job.voice) {
            let _ = self.voice.send(Command::Speak(job));
            return;
        }
        let dest = self.folder.join(format!("{}.wav", job.id));
        let (engines, done, id) = (self.engines.clone(), self.synth_done.clone(), job.id);
        let (voice, text, rate) = (job.voice.clone(), job.text.clone(), job.rate);
        let task = tokio::spawn(async move {
            let result = engines.synthesize(&voice, &text, rate, &dest).await.map(|()| dest);
            let _ = done.send((id, result));
        });
        self.synth = Some(Synth { job, task: task.abort_handle() });
    }

    fn synth_finished(&mut self, id: u64, result: Result<PathBuf, String>) {
        match (self.synth.take_if(|s| s.job.id == id), result) {
            (Some(synth), Ok(path)) => {
                let Job { id, volume, output, .. } = synth.job;
                let _ = self.voice.send(Command::Play { id, path, volume, output });
            }
            (Some(_), Err(error)) => self.engine.job_finished(id, false, &error),
            // Se omitió mientras se armaba
            (None, Ok(path)) => {
                let _ = std::fs::remove_file(path);
            }
            (None, Err(_)) => {}
        }
    }

    fn finished(&mut self, id: u64, ok: bool, error: &str) {
        let _ = std::fs::remove_file(self.folder.join(format!("{id}.wav")));
        self.engine.job_finished(id, ok, error);
    }

    fn watchdog(&mut self) {
        if self.engine.check_stuck(Instant::now()) {
            match self.synth.take() {
                Some(synth) => synth.task.abort(),
                None => {
                    let _ = self.voice.send(Command::Stop);
                }
            }
        }
    }

    /// Guarda la voz que cada usuario eligió con `!voz`.
    fn save_user_voices(&mut self) {
        let current = &self.engine.settings["user_voices"];
        if *current == self.saved_user_voices {
            return;
        }
        self.saved_user_voices = current.clone();
        if let Err(e) = self.config.store.set_in_section("tts", "user_voices", current.clone()) {
            self.log(format!("× {e}"));
        }
    }

    /// Después de cada cambio: corta si hace falta, arranca lo que sigue y avisa a la ventana.
    fn pump(&mut self) {
        self.save_user_voices();
        if self.engine.take_skip() {
            match self.synth.take() {
                Some(synth) => {
                    synth.task.abort();
                    self.engine.job_finished(synth.job.id, false, "omitido");
                }
                None => {
                    let _ = self.voice.send(Command::Stop);
                }
            }
        }
        if let Some(job) = self.engine.next_job(Instant::now()) {
            self.start(job);
        }
        for line in self.engine.take_logs() {
            self.log(line);
        }
        let state = state_of(&self.engine, self.ready, &self.engines, &self.outputs);
        if state != self.last {
            self.last = state.clone();
            self.bus.send_app(HubEvent::Tts(state));
        }
    }
}

/// Arranca el TTS con los ajustes guardados.
pub fn spawn(bus: Bus, config: Arc<Config>, mut commands: UnboundedReceiver<TtsCommand>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let settings = config.tts_settings();
        let saved_user_voices = settings["user_voices"].clone();
        let mut events = bus.subscribe();
        let engines = Arc::new(Engines::detect().await);
        let folder = std::env::temp_dir().join("streamer_hub_tts");
        let _ = std::fs::remove_dir_all(&folder);
        if let Err(e) = std::fs::create_dir_all(&folder) {
            bus.send_app(HubEvent::TtsLog(format!("× No se pudo crear la carpeta temporal de audio: {e}")));
        }
        let (reply_tx, mut replies) = unbounded_channel();
        let (synth_done, mut synth_results) = unbounded_channel();
        let voice = tts_sapi::spawn(reply_tx);
        let mut service = Service {
            engine: TtsEngine::new(settings),
            bus: bus.clone(),
            voice,
            engines,
            folder,
            synth: None,
            synth_done,
            ready: false,
            last: TtsState::default(),
            config,
            saved_user_voices,
            outputs: Vec::new(),
            windows_voices: Vec::new(),
            voices_dirty: false,
        };
        let mut watchdog = tokio::time::interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Ok(HubEvent::Chat(message)) => service.engine.handle_chat(&message, Instant::now()),
                    Ok(HubEvent::Alert(alert, _)) => service.engine.handle_alert(&alert),
                    Ok(_) | Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                },
                Some(command) = commands.recv() => service.command(command),
                Some((id, result)) = synth_results.recv() => service.synth_finished(id, result),
                Some(reply) = replies.recv() => match reply {
                    Reply::Ready { voices, outputs } => service.voices_ready(voices, outputs),
                    Reply::Finished { id, ok, error } => service.finished(id, ok, &error),
                    Reply::Failed(error) => service.log(format!("× No se pudieron iniciar las voces de Windows: {error}")),
                },
                _ = watchdog.tick() => {
                    service.watchdog();
                    service.save_voices();
                }
            }
            service.pump();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn editar_una_voz_respeta_los_limites_y_lo_demas() {
        let mut settings = json!({ "voices": { "Helena": { "enabled": true, "command": "!helena", "volume": 100, "rate": 0 } } });
        let edit = VoiceEdit { command: Some("Hola".into()), volume: Some(150), rate: Some(-40), ..Default::default() };
        edit_voice(&mut settings, "Helena", edit);
        assert_eq!(settings["voices"]["Helena"], json!({ "enabled": true, "command": "!hola", "volume": 100, "rate": -10 }));
        edit_voice(&mut settings, "Nadie", VoiceEdit { enabled: Some(false), ..Default::default() });
        assert!(settings["voices"].get("Nadie").is_none());
    }
}

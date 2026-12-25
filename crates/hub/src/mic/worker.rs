//! Hilo de captura del micrófono y envío de frases a Whisper.

use super::*;
use std::sync::mpsc::Receiver;

pub(super) enum Input {
    Order(MicOrder),
    Samples(Vec<f32>),
    Transcribed(Result<String, String>),
    /// Se cortó ese micrófono (lo desenchufaron).
    Lost(u64),
    /// Toca volver a probar.
    Retry,
}

fn input_stream<T>(device: &cpal::Device, config: &cpal::StreamConfig, tx: Sender<Input>, id: u64) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let (channels, rate) = (config.channels as usize, config.sample_rate.0 as usize);
    let lost = tx.clone();
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                let samples: Vec<f32> = data.iter().map(|s| s.to_sample::<f32>()).collect();
                let _ = tx.send(Input::Samples(to_mono(&samples, channels, rate, RATE)));
            },
            move |e| {
                tracing::warn!("Micrófono: {e}");
                let _ = lost.send(Input::Lost(id));
            },
            None,
        )
        .map_err(|e| e.to_string())
}

fn open(name: &str, tx: Sender<Input>, id: u64) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let chosen = if name.is_empty() { None } else { host.input_devices().ok().and_then(|mut list| list.find(|d| d.name().is_ok_and(|n| n == name))) };
    let device = chosen.or_else(|| host.default_input_device()).ok_or("No se encontró ningún micrófono.")?;
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => input_stream::<f32>(&device, &config, tx, id),
        cpal::SampleFormat::I16 => input_stream::<i16>(&device, &config, tx, id),
        cpal::SampleFormat::U16 => input_stream::<u16>(&device, &config, tx, id),
        cpal::SampleFormat::I32 => input_stream::<i32>(&device, &config, tx, id),
        cpal::SampleFormat::U8 => input_stream::<u8>(&device, &config, tx, id),
        other => Err(format!("Formato de micrófono no soportado: {other}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

/// Guarda el audio en un archivo temporal para Whisper.
fn write_samples(samples: &[f32]) -> Result<PathBuf, String> {
    let path = std::env::temp_dir().join(format!("hub_mic_{}.f32", std::process::id()));
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

struct MicLoop<F> {
    gate: Gate,
    config: MicConfig,
    // Se guarda solo para que siga abierto: soltarlo cierra el micrófono
    _stream: Option<cpal::Stream>,
    last_level: Instant,
    // Cada apertura lleva su número: un aviso atrasado de la anterior no corta la nueva
    opened_id: u64,
    tx: Sender<Input>,
    whisper: Whisper,
    runtime: tokio::runtime::Handle,
    emit: Arc<F>,
}

impl<F: Fn(MicEvent) + Send + Sync + 'static> MicLoop<F> {
    fn next_input(&self, rx: &Receiver<Input>) -> Option<Input> {
        if self.config.mode == MicMode::Always && self._stream.is_none() {
            match rx.recv_timeout(MIC_RETRY) {
                Ok(input) => Some(input),
                Err(RecvTimeoutError::Timeout) => Some(Input::Retry),
                Err(RecvTimeoutError::Disconnected) => None,
            }
        } else {
            rx.recv().ok()
        }
    }

    fn configure(&mut self, next: MicConfig) {
        let closed = next.mode == MicMode::Always && self._stream.is_none();
        let reopen = closed || next.device != self.config.device || next.mode != self.config.mode;
        self.config = next;
        self.gate.mode = self.config.mode;
        self.gate.threshold = self.config.threshold;
        if reopen {
            self.opened_id += 1;
            self._stream = None;
            self.gate.reset();
            match self.config.mode {
                MicMode::Off => (self.emit)(MicEvent::State("off")),
                // Pulsando no se abre hasta que hace falta: Windows no lo muestra en uso todo el tiempo
                MicMode::Push => (self.emit)(MicEvent::State("ready")),
                MicMode::Always => match open(&self.config.device, self.tx.clone(), self.opened_id) {
                    Ok(opened) => {
                        self._stream = Some(opened);
                        (self.emit)(MicEvent::State("ready"));
                    }
                    Err(e) => {
                        (self.emit)(MicEvent::Log(format!("× {e}")));
                        (self.emit)(MicEvent::State("error"));
                    }
                },
            }
        }
    }

    fn toggle_push(&mut self) -> GateOut {
        if self.gate.recording() {
            self._stream = None;
            self.gate.end()
        } else {
            self.opened_id += 1;
            match open(&self.config.device, self.tx.clone(), self.opened_id) {
                Ok(opened) => {
                    self._stream = Some(opened);
                    self.gate.begin();
                    GateOut::Began
                }
                Err(e) => {
                    (self.emit)(MicEvent::Log(format!("× {e}")));
                    (self.emit)(MicEvent::State("error"));
                    GateOut::Nothing
                }
            }
        }
    }

    fn install(&self, dir: PathBuf, model: String) {
        let emit = self.emit.clone();
        self.runtime.spawn(async move {
            let (progress, shown) = (emit.clone(), std::sync::atomic::AtomicI64::new(-1));
            // Un aviso por cada 1 %: los pedazos de la bajada son muchos
            let result = whisper::install_engine(&dir, &model, move |f| {
                let percent = (f * 100.0) as i64;
                if shown.swap(percent, std::sync::atomic::Ordering::Relaxed) != percent {
                    progress(MicEvent::Installing(f));
                }
            })
            .await;
            emit(MicEvent::Available(whisper::available().await));
            emit(MicEvent::Installed(result));
        });
    }

    fn handle_input(&mut self, input: Input) -> GateOut {
        match input {
            Input::Order(MicOrder::Configure(next)) => {
                self.configure(next);
                GateOut::Nothing
            }
            Input::Order(MicOrder::TogglePush) if self.config.mode == MicMode::Push && !self.gate.busy => self.toggle_push(),
            Input::Order(MicOrder::TogglePush) => GateOut::Nothing,
            Input::Lost(id) => {
                if id == self.opened_id && self._stream.is_some() {
                    self._stream = None;
                    self.gate.reset();
                    (self.emit)(MicEvent::Level(0.0));
                    (self.emit)(MicEvent::Log("× Se cortó el micrófono: fijate que siga enchufado.".to_string()));
                    (self.emit)(MicEvent::State("error"));
                }
                GateOut::Nothing
            }
            Input::Retry => {
                self.opened_id += 1;
                if let Ok(opened) = open(&self.config.device, self.tx.clone(), self.opened_id) {
                    self._stream = Some(opened);
                    (self.emit)(MicEvent::Log("○ Volvió el micrófono.".to_string()));
                    (self.emit)(MicEvent::State(if self.gate.busy { "transcribing" } else { "ready" }));
                }
                GateOut::Nothing
            }
            Input::Order(MicOrder::Speaking(speaking)) => {
                self.gate.muted = speaking && self.config.mute_while_speaking;
                GateOut::Nothing
            }
            Input::Order(MicOrder::Check) => {
                let emit = self.emit.clone();
                self.runtime.spawn(async move { emit(MicEvent::Available(whisper::available().await)) });
                GateOut::Nothing
            }
            Input::Order(MicOrder::Install(dir, model)) => {
                self.install(dir, model);
                GateOut::Nothing
            }
            Input::Samples(samples) => {
                if self.last_level.elapsed() >= LEVEL_EVERY {
                    self.last_level = Instant::now();
                    (self.emit)(MicEvent::Level((rms(&samples) * 8.0).min(1.0)));
                }
                self.gate.feed(&samples)
            }
            Input::Transcribed(result) => {
                self.gate.busy = false;
                (self.emit)(MicEvent::State(match self.config.mode {
                    MicMode::Off => "off",
                    // Se cortó mientras se transcribía: sigue en error hasta que vuelva.
                    MicMode::Always if self._stream.is_none() => "error",
                    _ => "ready",
                }));
                match result {
                    Ok(text) if !text.is_empty() => (self.emit)(MicEvent::Heard(text)),
                    Ok(_) => {}
                    Err(e) => (self.emit)(MicEvent::Log(format!("× Whisper: {e}"))),
                }
                GateOut::Nothing
            }
        }
    }

    fn handle_gate_out(&mut self, out: GateOut) {
        match out {
            GateOut::Nothing => {}
            GateOut::Began => (self.emit)(MicEvent::State("recording")),
            GateOut::Dropped => (self.emit)(MicEvent::State("ready")),
            GateOut::Phrase(samples) => {
                if self.config.mode == MicMode::Push {
                    self._stream = None;
                }
                (self.emit)(MicEvent::State("transcribing"));
                let (whisper, done, model, language) = (self.whisper.clone(), self.tx.clone(), self.config.model.clone(), self.config.language.clone());
                self.runtime.spawn(async move {
                    let result = match write_samples(&samples) {
                        Ok(path) => {
                            let heard = whisper.transcribe(&path, &model, &language, false).await.map(|t| t.text);
                            let _ = std::fs::remove_file(&path);
                            heard
                        }
                        Err(e) => Err(e),
                    };
                    let _ = done.send(Input::Transcribed(result));
                });
            }
        }
    }

    fn run(&mut self, rx: Receiver<Input>) {
        while let Some(input) = self.next_input(&rx) {
            let out = self.handle_input(input);
            self.handle_gate_out(out);
        }
    }
}

pub(super) fn spawn(whisper: Whisper, emit: impl Fn(MicEvent) + Send + Sync + 'static) -> MicControl {
    let (tx, rx) = channel::<Input>();
    let control = MicControl(tx.clone());
    let runtime = tokio::runtime::Handle::current();
    let emit = Arc::new(emit);
    std::thread::spawn(move || {
        let mut worker = MicLoop {
            gate: Gate::default(),
            config: MicConfig::default(),
            _stream: None,
            last_level: Instant::now(),
            opened_id: 0,
            tx,
            whisper,
            runtime,
            emit,
        };
        worker.run(rx);
    });
    control
}

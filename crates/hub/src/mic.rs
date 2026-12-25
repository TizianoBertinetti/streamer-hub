//! Micrófono y salida de audio de los Personajes IA (`app/aichar_mic.py` y `VoicePlayer` de `app/aichar.py`).
//!
//! Dos modos: pulsar para hablar y siempre escuchando (corta cada frase por silencio). El audio se
//! convierte a 16 kHz mono, que es lo que espera Whisper.

use crate::whisper::{self, Whisper};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const RATE: usize = 16_000;
/// Segundos de antes de que arranque la voz (que no se coma la primera sílaba).
const PRE_ROLL: f32 = 0.3;
/// Silencio que corta la frase en «siempre escuchando».
const SILENCE_END: f32 = 0.9;
const MIN_SPEECH: f32 = 0.4;
const MAX_SPEECH: f32 = 15.0;
/// Cada cuánto se prueba abrir de nuevo un micrófono que se cortó.
const MIC_RETRY: Duration = Duration::from_secs(5);
const LEVEL_EVERY: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum MicMode {
    #[default]
    Off,
    Push,
    Always,
}

impl MicMode {
    pub fn parse(text: &str) -> Self {
        match text {
            "push" => MicMode::Push,
            "always" => MicMode::Always,
            _ => MicMode::Off,
        }
    }
}

/// Qué pasó con lo último que se escuchó.
#[derive(Debug, PartialEq)]
pub enum GateOut {
    Nothing,
    Began,
    /// Fue muy corto, o empezó a hablar un personaje.
    Dropped,
    Phrase(Vec<f32>),
}

/// Decide cuándo empieza y termina una frase.
#[derive(Debug, Default)]
pub struct Gate {
    pub mode: MicMode,
    /// Sensibilidad de 1 a 20.
    pub threshold: f32,
    pub muted: bool,
    pub busy: bool,
    recording: bool,
    chunks: Vec<f32>,
    recorded: f32,
    quiet: f32,
    preroll: VecDeque<f32>,
}

/// Volumen de un tramo de audio.
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

impl Gate {
    pub fn recording(&self) -> bool {
        self.recording
    }

    pub fn begin(&mut self) {
        self.recording = true;
        self.chunks = self.preroll.drain(..).collect();
        self.recorded = 0.0;
        self.quiet = 0.0;
    }

    pub fn end(&mut self) -> GateOut {
        self.recording = false;
        let chunks = std::mem::take(&mut self.chunks);
        if chunks.is_empty() || self.recorded - self.quiet < MIN_SPEECH {
            return GateOut::Dropped;
        }
        self.busy = true;
        GateOut::Phrase(chunks)
    }

    pub fn reset(&mut self) {
        self.recording = false;
        self.chunks.clear();
        self.preroll.clear();
    }

    pub fn feed(&mut self, samples: &[f32]) -> GateOut {
        let seconds = samples.len() as f32 / RATE as f32;
        if self.recording {
            self.chunks.extend_from_slice(samples);
            self.recorded += seconds;
        }
        if self.mode != MicMode::Always || self.busy {
            // Pulsar para hablar sin soltar: corta igual a los 30 s
            if self.recording && self.recorded >= MAX_SPEECH * 2.0 {
                return self.end();
            }
            return GateOut::Nothing;
        }
        if self.muted {
            if self.recording {
                self.reset();
                return GateOut::Dropped;
            }
            return GateOut::Nothing;
        }
        let loud = rms(samples) >= self.threshold / 200.0;
        if !self.recording {
            self.preroll.extend(samples);
            let keep = (PRE_ROLL * RATE as f32) as usize;
            let extra = self.preroll.len().saturating_sub(keep);
            self.preroll.drain(..extra);
            if loud {
                self.begin();
                return GateOut::Began;
            }
            return GateOut::Nothing;
        }
        self.quiet = if loud { 0.0 } else { self.quiet + seconds };
        if self.quiet >= SILENCE_END || self.recorded >= MAX_SPEECH {
            return self.end();
        }
        GateOut::Nothing
    }
}

/// Audio del dispositivo -> mono a la frecuencia pedida.
pub fn to_mono(data: &[f32], channels: usize, rate: usize, target: usize) -> Vec<f32> {
    let channels = channels.max(1);
    let mono: Vec<f32> = data.chunks_exact(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32).collect();
    resample(&mono, rate, target)
}

fn resample(samples: &[f32], rate: usize, target: usize) -> Vec<f32> {
    if rate == target || samples.is_empty() {
        return samples.to_vec();
    }
    let length = samples.len() * target / rate;
    (0..length)
        .map(|i| {
            let position = i as f64 * rate as f64 / target as f64;
            let index = position as usize;
            let next = samples[(index + 1).min(samples.len() - 1)];
            let share = (position - index as f64) as f32;
            samples[index.min(samples.len() - 1)] * (1.0 - share) + next * share
        })
        .collect()
}

/// Un WAV en memoria -> (frecuencia, canales, muestras).
pub fn parse_wav(bytes: &[u8]) -> Option<(usize, usize, Vec<f32>)> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let (mut format, mut position) = (None, 12);
    while position + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[position + 4..position + 8].try_into().ok()?) as usize;
        let start = position + 8;
        let end = (start + size).min(bytes.len());
        match &bytes[position..position + 4] {
            b"fmt " if end - start >= 16 => {
                let word = |at: usize| u16::from_le_bytes([bytes[start + at], bytes[start + at + 1]]);
                let rate = u32::from_le_bytes(bytes[start + 4..start + 8].try_into().ok()?) as usize;
                format = Some((word(0), word(2) as usize, rate, word(14)));
            }
            b"data" => {
                let (tag, channels, rate, bits) = format?;
                let body = &bytes[start..end];
                let float = tag == 3 || (tag == 0xFFFE && bits == 32);
                let samples: Vec<f32> = match bits {
                    8 => body.iter().map(|b| (f32::from(*b) - 128.0) / 128.0).collect(),
                    16 => body.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0).collect(),
                    24 => body.as_chunks::<3>().0.iter().map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0).collect(),
                    32 if float => body.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect(),
                    32 => body.as_chunks::<4>().0.iter().map(|b| i32::from_le_bytes(*b) as f32 / 2_147_483_648.0).collect(),
                    _ => return None,
                };
                return Some((rate, channels.max(1), samples));
            }
            _ => {}
        }
        position = start + size + (size & 1);
    }
    None
}

/// Prepara un audio para una salida: frecuencia, canales y volumen.
pub fn for_output(samples: &[f32], channels: usize, rate: usize, out_channels: usize, out_rate: usize, volume: f32) -> Vec<f32> {
    let mono = to_mono(samples, channels, rate, out_rate);
    mono.iter().flat_map(|s| std::iter::repeat_n(s * volume, out_channels.max(1))).collect()
}

/// Los nombres de los micrófonos y de las salidas de audio de Windows.
pub fn devices() -> (Vec<String>, Vec<String>) {
    let host = cpal::default_host();
    let names = |list: Option<Vec<cpal::Device>>| list.unwrap_or_default().iter().filter_map(|d| d.name().ok()).collect::<Vec<_>>();
    (names(host.input_devices().ok().map(Iterator::collect)), names(host.output_devices().ok().map(Iterator::collect)))
}

fn output_stream<T>(device: &cpal::Device, config: &cpal::StreamConfig, audio: Arc<Vec<f32>>, position: Arc<AtomicUsize>) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _| {
                let start = position.fetch_add(out.len(), Ordering::Relaxed);
                for (i, slot) in out.iter_mut().enumerate() {
                    *slot = T::from_sample(audio.get(start + i).copied().unwrap_or(0.0));
                }
            },
            |e| tracing::warn!("Salida de audio: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

/// Reproduce un WAV en esa salida y espera a que termine. Correr en un hilo aparte.
pub fn play_wav(path: &Path, device: &str, volume: f32) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (rate, channels, samples) = parse_wav(&bytes).ok_or("El audio no es un WAV válido.")?;
    let host = cpal::default_host();
    let found = host.output_devices().map_err(|e| e.to_string())?.find(|d| d.name().is_ok_and(|n| n == device)).ok_or_else(|| format!("No está conectada la salida «{device}»."))?;
    let supported = found.default_output_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    let audio = Arc::new(for_output(&samples, channels, rate, config.channels as usize, config.sample_rate.0 as usize, volume));
    let position = Arc::new(AtomicUsize::new(0));
    let (a, p) = (audio.clone(), position.clone());
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => output_stream::<f32>(&found, &config, a, p),
        cpal::SampleFormat::I16 => output_stream::<i16>(&found, &config, a, p),
        cpal::SampleFormat::U16 => output_stream::<u16>(&found, &config, a, p),
        cpal::SampleFormat::I32 => output_stream::<i32>(&found, &config, a, p),
        other => Err(format!("Formato de audio no soportado: {other}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    let seconds = audio.len() as f64 / (config.channels as f64 * f64::from(config.sample_rate.0));
    let limit = Instant::now() + Duration::from_secs_f64(seconds + 2.0);
    while position.load(Ordering::Relaxed) < audio.len() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(40));
    }
    // Que no se corte la última parte que quedó en el búfer de la placa
    std::thread::sleep(Duration::from_millis(150));
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MicConfig {
    pub mode: MicMode,
    pub device: String,
    pub model: String,
    pub language: String,
    pub threshold: f32,
    pub mute_while_speaking: bool,
}

#[derive(Debug, Clone)]
pub enum MicOrder {
    Configure(MicConfig),
    /// Pulsar para hablar: una vez empieza a grabar, la siguiente lo manda.
    TogglePush,
    /// Está hablando un personaje.
    Speaking(bool),
    /// Revisar si está instalado el reconocimiento de voz.
    Check,
    /// Instalar whisper.cpp en esa carpeta (si falta) con ese modelo.
    Install(std::path::PathBuf, String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum MicEvent {
    /// «off», «ready», «recording», «transcribing» o «error».
    State(&'static str),
    Level(f32),
    Heard(String),
    Log(String),
    /// Si hay reconocimiento de voz instalado.
    Available(bool),
    /// Cuánto va la instalación, de 0 a 1.
    Installing(f64),
    Installed(Result<(), String>),
}

enum Input {
    Order(MicOrder),
    Samples(Vec<f32>),
    Transcribed(Result<String, String>),
    /// Se cortó ese micrófono (lo desenchufaron).
    Lost(u64),
    /// Toca volver a probar.
    Retry,
}

/// Se le mandan órdenes al micrófono.
#[derive(Clone)]
pub struct MicControl(Sender<Input>);

impl MicControl {
    pub fn send(&self, order: MicOrder) {
        let _ = self.0.send(Input::Order(order));
    }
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

/// Arranca el hilo del micrófono. Llamar desde adentro del runtime de tokio.
#[allow(unused_assignments)]
pub fn spawn(whisper: Whisper, emit: impl Fn(MicEvent) + Send + Sync + 'static) -> MicControl {
    let (tx, rx) = channel::<Input>();
    let control = MicControl(tx.clone());
    let runtime = tokio::runtime::Handle::current();
    let emit = Arc::new(emit);
    std::thread::spawn(move || {
        let mut gate = Gate::default();
        let mut config = MicConfig::default();
        // Se guarda solo para que siga abierto: soltarlo cierra el micrófono
        let mut _stream: Option<cpal::Stream> = None;
        let mut last_level = Instant::now();
        // Cada apertura lleva su número: un aviso atrasado de la anterior no corta la nueva
        let mut opened_id = 0;
        loop {
            let input = if config.mode == MicMode::Always && _stream.is_none() {
                match rx.recv_timeout(MIC_RETRY) {
                    Ok(input) => input,
                    Err(RecvTimeoutError::Timeout) => Input::Retry,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match rx.recv() {
                    Ok(input) => input,
                    Err(_) => break,
                }
            };
            let out = match input {
                Input::Order(MicOrder::Configure(next)) => {
                    let closed = next.mode == MicMode::Always && _stream.is_none();
                    let reopen = closed || next.device != config.device || next.mode != config.mode;
                    config = next;
                    gate.mode = config.mode;
                    gate.threshold = config.threshold;
                    if reopen {
                        opened_id += 1;
                        _stream = None;
                        gate.reset();
                        match config.mode {
                            MicMode::Off => emit(MicEvent::State("off")),
                            // Pulsando no se abre hasta que hace falta: Windows no lo muestra en uso todo el tiempo
                            MicMode::Push => emit(MicEvent::State("ready")),
                            MicMode::Always => match open(&config.device, tx.clone(), opened_id) {
                                Ok(opened) => {
                                    _stream = Some(opened);
                                    emit(MicEvent::State("ready"));
                                }
                                Err(e) => {
                                    emit(MicEvent::Log(format!("× {e}")));
                                    emit(MicEvent::State("error"));
                                }
                            },
                        }
                    }
                    GateOut::Nothing
                }
                Input::Order(MicOrder::TogglePush) if config.mode == MicMode::Push && !gate.busy => {
                    if gate.recording() {
                        _stream = None;
                        gate.end()
                    } else {
                        opened_id += 1;
                        match open(&config.device, tx.clone(), opened_id) {
                            Ok(opened) => {
                                _stream = Some(opened);
                                gate.begin();
                                GateOut::Began
                            }
                            Err(e) => {
                                emit(MicEvent::Log(format!("× {e}")));
                                emit(MicEvent::State("error"));
                                GateOut::Nothing
                            }
                        }
                    }
                }
                Input::Order(MicOrder::TogglePush) => GateOut::Nothing,
                Input::Lost(id) => {
                    if id == opened_id && _stream.is_some() {
                        _stream = None;
                        gate.reset();
                        emit(MicEvent::Level(0.0));
                        emit(MicEvent::Log("× Se cortó el micrófono: fijate que siga enchufado.".to_string()));
                        emit(MicEvent::State("error"));
                    }
                    GateOut::Nothing
                }
                Input::Retry => {
                    opened_id += 1;
                    if let Ok(opened) = open(&config.device, tx.clone(), opened_id) {
                        _stream = Some(opened);
                        emit(MicEvent::Log("○ Volvió el micrófono.".to_string()));
                        emit(MicEvent::State(if gate.busy { "transcribing" } else { "ready" }));
                    }
                    GateOut::Nothing
                }
                Input::Order(MicOrder::Speaking(speaking)) => {
                    gate.muted = speaking && config.mute_while_speaking;
                    GateOut::Nothing
                }
                Input::Order(MicOrder::Check) => {
                    let emit = emit.clone();
                    runtime.spawn(async move { emit(MicEvent::Available(whisper::available().await)) });
                    GateOut::Nothing
                }
                Input::Order(MicOrder::Install(dir, model)) => {
                    let emit = emit.clone();
                    runtime.spawn(async move {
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
                    GateOut::Nothing
                }
                Input::Samples(samples) => {
                    if last_level.elapsed() >= LEVEL_EVERY {
                        last_level = Instant::now();
                        emit(MicEvent::Level((rms(&samples) * 8.0).min(1.0)));
                    }
                    gate.feed(&samples)
                }
                Input::Transcribed(result) => {
                    gate.busy = false;
                    emit(MicEvent::State(if config.mode == MicMode::Off { "off" } else { "ready" }));
                    match result {
                        Ok(text) if !text.is_empty() => emit(MicEvent::Heard(text)),
                        Ok(_) => {}
                        Err(e) => emit(MicEvent::Log(format!("× Whisper: {e}"))),
                    }
                    GateOut::Nothing
                }
            };
            match out {
                GateOut::Nothing => {}
                GateOut::Began => emit(MicEvent::State("recording")),
                GateOut::Dropped => emit(MicEvent::State("ready")),
                GateOut::Phrase(samples) => {
                    if config.mode == MicMode::Push {
                        _stream = None;
                    }
                    emit(MicEvent::State("transcribing"));
                    let (whisper, done, model, language) = (whisper.clone(), tx.clone(), config.model.clone(), config.language.clone());
                    runtime.spawn(async move {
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
    });
    control
}

#[cfg(test)]
mod tests {
    use super::*;

    fn always() -> Gate {
        Gate { mode: MicMode::Always, threshold: 4.0, ..Gate::default() }
    }

    /// `seconds` de audio con ese volumen.
    fn audio(level: f32, seconds: f32) -> Vec<f32> {
        vec![level; (seconds * RATE as f32) as usize]
    }

    #[test]
    fn corta_la_frase_por_silencio() {
        let mut gate = always();
        assert_eq!(gate.feed(&audio(0.0, 0.2)), GateOut::Nothing);
        assert_eq!(gate.feed(&audio(0.3, 0.5)), GateOut::Began);
        assert_eq!(gate.feed(&audio(0.3, 0.5)), GateOut::Nothing);
        assert_eq!(gate.feed(&audio(0.0, 0.5)), GateOut::Nothing);
        match gate.feed(&audio(0.0, 0.5)) {
            GateOut::Phrase(samples) => assert!(samples.len() as f32 / RATE as f32 > 1.5),
            other => panic!("esperaba una frase, llegó {other:?}"),
        }
        assert!(gate.busy);
    }

    #[test]
    fn un_ruido_corto_no_cuenta() {
        let mut gate = always();
        gate.feed(&audio(0.3, 0.1));
        assert_eq!(gate.feed(&audio(0.0, 1.0)), GateOut::Dropped);
        assert!(!gate.busy);
    }

    #[test]
    fn no_escucha_mientras_habla_un_personaje() {
        let mut gate = always();
        gate.feed(&audio(0.3, 0.5));
        gate.muted = true;
        assert_eq!(gate.feed(&audio(0.3, 0.1)), GateOut::Dropped);
        assert_eq!(gate.feed(&audio(0.3, 0.5)), GateOut::Nothing);
        assert!(!gate.recording());
    }

    #[test]
    fn una_frase_larga_se_corta_a_los_15_segundos() {
        let mut gate = always();
        gate.feed(&audio(0.3, 0.1));
        assert!(matches!(gate.feed(&audio(0.3, 15.5)), GateOut::Phrase(_)));
    }

    #[test]
    fn pulsando_graba_hasta_que_se_suelta() {
        let mut gate = Gate { mode: MicMode::Push, threshold: 4.0, ..Gate::default() };
        gate.begin();
        assert_eq!(gate.feed(&audio(0.0, 1.0)), GateOut::Nothing);
        assert!(matches!(gate.end(), GateOut::Phrase(_)));
    }

    #[test]
    fn convierte_a_mono_y_a_16_khz() {
        let stereo = [0.5, 0.1, 0.5, 0.1, 0.5, 0.1, 0.5, 0.1];
        let mono = to_mono(&stereo, 2, 32_000, RATE);
        assert_eq!(mono.len(), 2);
        assert!((mono[0] - 0.3).abs() < 0.001);
    }

    fn wav(bits: u16, format: u16, data: &[u8]) -> Vec<u8> {
        let mut out = b"RIFF\0\0\0\0WAVE".to_vec();
        out.extend(b"LIST\x03\0\0\0abc\0");
        out.extend(b"fmt \x10\0\0\0");
        out.extend(format.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(8000u32.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out.extend(bits.to_le_bytes());
        out.extend(b"data");
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out
    }

    #[test]
    fn lee_los_wav_de_las_voces() {
        let (rate, channels, samples) = parse_wav(&wav(16, 1, &16_384i16.to_le_bytes())).unwrap();
        assert_eq!((rate, channels, samples), (8000, 1, vec![0.5]));
        let (_, _, floats) = parse_wav(&wav(32, 3, &0.25f32.to_le_bytes())).unwrap();
        assert_eq!(floats, [0.25]);
        assert!(parse_wav(b"no es un wav").is_none());
    }

    #[test]
    fn adapta_el_audio_a_la_salida() {
        let out = for_output(&[0.5, 0.5], 1, 8000, 2, 8000, 0.5);
        assert_eq!(out, [0.25, 0.25, 0.25, 0.25]);
    }
}

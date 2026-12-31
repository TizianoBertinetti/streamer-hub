//! Voz a texto en la compu (micrófono de los Personajes IA y subtítulos del Clipper).
//!
//! El motor no viene en el exe: se instala aparte, en la carpeta que elija el streamer, y es whisper.cpp
//! (`whisper-cli.exe` de sus versiones oficiales) con el modelo comprimido. Si no está, sirve también el
//! paquete faster-whisper de Python, si ya estaba instalado. El audio llega en un archivo de muestras
//! `f32` a 16 kHz.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Solo usa el procesador que nadie más está usando: no le saca cuadros al juego ni al stream.
const IDLE_PRIORITY: u32 = 0x0000_0040;
/// Marca las respuestas: las librerías de Python también escriben en la salida.
const MARK: &str = "@@hub@@";
const SCRIPT: &str = r#"
import json, sys
models = {}
def model(name):
    from faster_whisper import WhisperModel
    if name not in models:
        models[name] = WhisperModel(name, device="cpu", compute_type="int8")
    return models[name]
for line in sys.stdin:
    try:
        job = json.loads(line)
        import numpy as np
        audio = np.fromfile(job["audio"], dtype=np.float32)
        segments, _ = model(job["model"]).transcribe(audio, language=job.get("language") or None, word_timestamps=bool(job.get("words")), vad_filter=True, beam_size=int(job.get("beam", 5)), condition_on_previous_text=False)
        text, words = [], []
        for segment in segments:
            text.append(segment.text.strip())
            for word in segment.words or []:
                said = str(word.word or "").strip()
                if said:
                    words.append({"s": round(float(word.start), 2), "e": round(float(word.end), 2), "w": said})
        answer = {"ok": True, "text": " ".join(text).strip(), "words": words}
    except Exception as error:
        answer = {"ok": False, "error": str(error) or type(error).__name__}
    print("@@hub@@" + json.dumps(answer), flush=True)
"#;

/// Una palabra con su tiempo, en segundos desde el inicio del audio.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub s: f64,
    pub e: f64,
    pub w: String,
    /// En los subtítulos: `true` arranca una línea acá, `false` sigue en la anterior. Sin nada, se decide solo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<bool>,
    /// Taparla con un pitido (o no), diga lo que diga la lista.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bleep: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Transcript {
    pub text: String,
    pub words: Vec<Word>,
}

/// Lee la respuesta del proceso.
pub fn parse_answer(line: &str) -> Option<Result<Transcript, String>> {
    let answer: Value = serde_json::from_str(line.strip_prefix(MARK)?).ok()?;
    if answer["ok"].as_bool() != Some(true) {
        return Some(Err(answer["error"].as_str().unwrap_or("error desconocido").to_string()));
    }
    let words = serde_json::from_value(answer["words"].clone()).unwrap_or_default();
    Some(Ok(Transcript { text: answer["text"].as_str().unwrap_or("").to_string(), words }))
}

/// Versión fija de whisper.cpp que se baja (la oficial, solo procesador, unos 9 MB).
/// El SHA-256 es el que publica GitHub para ese archivo: si cambia la versión, hay que cambiar los dos.
pub const ENGINE_URL: &str = "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip";
const ENGINE_SHA256: &str = "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b";
/// Los modelos, de una revisión fija del repositorio (no de `main`, que puede cambiar).
const MODELS_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/";
const CLI: &str = "whisper-cli.exe";
const SETTINGS: &str = "whisper.json";

/// El archivo comprimido de cada modelo de la app.
pub fn model_file(model: &str) -> &'static str {
    match model {
        "medium" => "ggml-medium-q5_0.bin",
        "large-v3-turbo" => "ggml-large-v3-turbo-q5_0.bin",
        _ => "ggml-small-q5_1.bin",
    }
}

/// El SHA-256 de cada archivo en la revisión fija.
fn model_sha256(model: &str) -> &'static str {
    match model {
        "medium" => "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f",
        "large-v3-turbo" => "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        _ => "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    }
}

/// Lo que pesa cada modelo bajado, en MB.
pub fn model_mb(model: &str) -> u32 {
    match model {
        "medium" => 540,
        "large-v3-turbo" => 575,
        _ => 190,
    }
}

/// Lo que pesa el programa (whisper-cli y sus bibliotecas), en MB.
pub const ENGINE_MB: u32 = 12;

/// Con qué arranca el reconocimiento en castellano: le muestra el voseo, que si no «corrige» a «haces» o «puedes».
const PROMPT_ES: &str = "Che, ¿vos qué hacés? Mirá, no podés, boludo. Dale, vení que tenés que ver esto.";

/// El reconocimiento está instalado y ese modelo ya se bajó: se puede usar sin esperar una descarga.
pub fn ready(model: &str) -> bool {
    engine_dir().is_some_and(|dir| has_model(&dir, model))
}

/// Si ese modelo ya está bajado en la carpeta.
pub fn has_model(dir: &Path, model: &str) -> bool {
    dir.join("models").join(model_file(model)).is_file()
}

/// Borra un modelo bajado para liberar espacio.
pub fn remove_model(dir: &Path, model: &str) -> Result<(), String> {
    std::fs::remove_file(dir.join("models").join(model_file(model))).map_err(|e| e.to_string())
}

/// La carpeta que se propone para instalarlo: al lado de las voces, fuera de la del programa.
pub fn default_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Streamer Hub").join("whisper")
}

/// Dónde quedó instalado whisper.cpp (si está).
pub fn engine_dir() -> Option<PathBuf> {
    let raw = std::fs::read_to_string(crate::store::data_dir().join(SETTINGS)).ok()?;
    let dir = PathBuf::from(serde_json::from_str::<Value>(&raw).ok()?["dir"].as_str()?);
    dir.join(CLI).is_file().then_some(dir)
}

/// Lo que hace falta del paquete: el programa y sus bibliotecas.
fn wanted(name: &str) -> bool {
    name == CLI || name == "whisper.dll" || (name.starts_with("ggml") && name.ends_with(".dll"))
}

/// Baja whisper.cpp (si falta) y ese modelo a `dir`. `progress` va de 0 a 1.
pub async fn install_engine(dir: &Path, model: &str, progress: impl Fn(f64)) -> Result<(), String> {
    tokio::fs::create_dir_all(dir.join("models")).await.map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
    if !dir.join(CLI).is_file() {
        download_engine(dir, &progress).await?;
    }
    ensure_model(dir, model, &|f| progress(0.05 + f * 0.95)).await?;
    let settings = json!({ "dir": dir });
    let path = crate::store::data_dir().join(SETTINGS);
    tokio::fs::write(&path, settings.to_string()).await.map_err(|e| e.to_string())
}

async fn download_engine(dir: &Path, progress: &impl Fn(f64)) -> Result<(), String> {
    let zip = dir.join("whisper.zip");
    crate::tts_external::download_checked(ENGINE_URL, &zip, Some(ENGINE_SHA256), &|f| progress(f * 0.05)).await?;
    let (from, to) = (zip.clone(), dir.to_path_buf());
    tokio::task::spawn_blocking(move || crate::ffmpeg::unpack(&from, &to, wanted, CLI)).await.map_err(|e| e.to_string())??;
    let _ = tokio::fs::remove_file(&zip).await;
    if !dir.join(CLI).is_file() {
        return Err("El paquete de whisper.cpp no trae whisper-cli.exe.".to_string());
    }
    Ok(())
}

/// Baja el modelo si todavía no está.
async fn ensure_model(dir: &Path, model: &str, progress: &impl Fn(f64)) -> Result<PathBuf, String> {
    let file = model_file(model);
    let path = dir.join("models").join(file);
    if !path.is_file() {
        tokio::fs::create_dir_all(dir.join("models")).await.map_err(|e| e.to_string())?;
        crate::tts_external::download_checked(&format!("{MODELS_URL}{file}"), &path, Some(model_sha256(model)), progress).await.map_err(|e| format!("No se pudo bajar el modelo: {e}"))?;
    }
    Ok(path)
}

/// Si hay con qué pasar la voz a texto (whisper.cpp o faster-whisper).
pub async fn available() -> bool {
    engine_dir().is_some() || find_python().await.is_some()
}

/// Muestras `f32` a 16 kHz → WAV de 16 bits, que es lo que lee whisper-cli.
fn to_wav(samples: &[u8]) -> Vec<u8> {
    let pcm: Vec<i16> = samples.as_chunks::<4>().0.iter().map(|b| (f32::from_le_bytes(*b).clamp(-1.0, 1.0) * 32767.0) as i16).collect();
    let data = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&16_000u32.to_le_bytes());
    out.extend_from_slice(&32_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for value in pcm {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

/// Lee el JSON de whisper-cli. Con `-ml 1 -sow` cada tramo es una palabra.
pub fn parse_cli(raw: &str, words: bool) -> Result<Transcript, String> {
    let answer: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let mut text = Vec::new();
    let mut found = Vec::new();
    for segment in answer["transcription"].as_array().into_iter().flatten() {
        let said = segment["text"].as_str().unwrap_or("").trim();
        // Marcas como [BLANK_AUDIO] o (música) no son palabras
        if said.is_empty() || said.starts_with('[') || said.starts_with('(') {
            continue;
        }
        text.push(said.to_string());
        if words {
            let at = |key: &str| (segment["offsets"][key].as_f64().unwrap_or(0.0) / 10.0).round() / 100.0;
            found.push(Word { s: at("from"), e: at("to"), w: said.to_string(), ..Word::default() });
        }
    }
    Ok(Transcript { text: text.join(" "), words: found })
}

async fn transcribe_cpp(dir: &Path, audio: &Path, model: &str, language: &str, words: bool, gentle: bool) -> Result<Transcript, String> {
    let model = ensure_model(dir, model, &|_| {}).await?;
    let samples = tokio::fs::read(audio).await.map_err(|e| e.to_string())?;
    let wav = audio.with_extension("wav");
    tokio::fs::write(&wav, to_wav(&samples)).await.map_err(|e| e.to_string())?;
    let base = audio.with_extension("whisper");
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8));
    let mut command = Command::new(dir.join(CLI));
    command.arg("-m").arg(&model).arg("-f").arg(&wav).arg("-of").arg(&base);
    command.args(["-oj", "-np", "-t", &threads.to_string(), "-bs", if words { "5" } else { "3" }, "-l", if language.is_empty() { "auto" } else { language }]);
    if words {
        command.args(["-ml", "1", "-sow"]);
    }
    if language == "es" {
        command.args(["--prompt", PROMPT_ES]);
    }
    let priority = if gentle { IDLE_PRIORITY } else { 0 };
    let output = command.current_dir(dir).creation_flags(CREATE_NO_WINDOW | priority).kill_on_drop(true).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output().await;
    let _ = tokio::fs::remove_file(&wav).await;
    // whisper-cli le agrega «.json» al nombre que le pasamos
    let json = PathBuf::from(format!("{}.json", base.display()));
    let output = output.map_err(|e| format!("No se pudo abrir whisper.cpp: {e}"))?;
    let raw = tokio::fs::read_to_string(&json).await;
    let _ = tokio::fs::remove_file(&json).await;
    match raw {
        Ok(raw) if output.status.success() => parse_cli(&raw, words),
        _ => {
            let errors = String::from_utf8_lossy(&output.stderr);
            Err(errors.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("whisper.cpp falló").trim().to_string())
        }
    }
}

struct Worker {
    _child: Child,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
}

/// El proceso de reconocimiento, compartido por quienes lo usan.
#[derive(Clone, Default)]
pub struct Whisper {
    worker: Arc<Mutex<Option<Worker>>>,
}

fn command(python: &str) -> Command {
    let mut command = Command::new(python);
    command.env("PYTHONUTF8", "1").creation_flags(CREATE_NO_WINDOW).kill_on_drop(true);
    command
}

/// El Python que tiene faster-whisper instalado.
pub async fn find_python() -> Option<String> {
    let code = "import importlib.util as u, sys; sys.exit(0 if u.find_spec('faster_whisper') else 1)";
    for python in ["python", "py"] {
        let status = command(python).args(["-c", code]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().await;
        if status.is_ok_and(|s| s.success()) {
            return Some(python.to_string());
        }
    }
    None
}

impl Whisper {
    async fn start() -> Result<Worker, String> {
        let python = find_python().await.ok_or("Falta instalar el reconocimiento de voz.")?;
        let mut child = command(&python).args(["-c", SCRIPT]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let stdin = child.stdin.take().ok_or("sin entrada")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("sin salida")?).lines();
        Ok(Worker { _child: child, stdin, stdout })
    }

    /// Pasa a texto un archivo de muestras, de a uno por vez. Tarda: con un modelo nuevo, además, lo baja.
    pub async fn transcribe(&self, audio: &Path, model: &str, language: &str, words: bool) -> Result<Transcript, String> {
        self.transcribe_as(audio, model, language, words, false).await
    }

    /// Igual, pero `gentle` lo hace sin apuro, con lo que le sobra a la compu.
    pub async fn transcribe_as(&self, audio: &Path, model: &str, language: &str, words: bool, gentle: bool) -> Result<Transcript, String> {
        let mut slot = self.worker.lock().await;
        if let Some(dir) = engine_dir() {
            return transcribe_cpp(&dir, audio, model, language, words, gentle).await;
        }
        if slot.is_none() {
            *slot = Some(Self::start().await?);
        }
        let worker = slot.as_mut().ok_or("sin proceso")?;
        let job = json!({ "audio": audio, "model": model, "language": language, "words": words, "beam": if words { 5 } else { 3 } });
        let sent = worker.stdin.write_all(format!("{job}\n").as_bytes()).await;
        if sent.is_ok() {
            while let Ok(Some(line)) = worker.stdout.next_line().await {
                if let Some(answer) = parse_answer(&line) {
                    return answer;
                }
            }
        }
        // El proceso se cayó: el próximo pedido lo vuelve a abrir
        *slot = None;
        Err("El reconocimiento de voz se cerró de golpe.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_el_texto_y_las_palabras() {
        let line = r#"@@hub@@{"ok":true,"text":"hola chat","words":[{"s":0.1,"e":0.4,"w":"hola"}]}"#;
        let found = parse_answer(line).unwrap().unwrap();
        assert_eq!((found.text.as_str(), found.words[0].w.as_str()), ("hola chat", "hola"));
    }

    #[test]
    fn lee_las_palabras_de_whisper_cpp() {
        let raw = r#"{"transcription":[{"offsets":{"from":0,"to":510},"text":" Hola,"},{"offsets":{"from":510,"to":1100},"text":" chat."},{"offsets":{"from":1100,"to":1500},"text":" [BLANK_AUDIO]"}]}"#;
        let found = parse_cli(raw, true).unwrap();
        assert_eq!(found.text, "Hola, chat.");
        assert_eq!(found.words[1], Word { s: 0.51, e: 1.1, w: "chat.".to_string(), ..Word::default() });
        assert!(parse_cli(raw, false).unwrap().words.is_empty());
    }

    #[test]
    fn arma_un_wav_de_16_bits() {
        let samples: Vec<u8> = [0.5f32, -1.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let wav = to_wav(&samples);
        assert_eq!((&wav[..4], &wav[36..40], wav.len()), (&b"RIFF"[..], &b"data"[..], 48));
        assert_eq!(i16::from_le_bytes([wav[46], wav[47]]), -32767);
    }

    #[test]
    fn lo_que_se_baja_tiene_revision_fija_y_hash() {
        assert!(!MODELS_URL.contains("/main/"));
        let hashes = [ENGINE_SHA256, model_sha256("small"), model_sha256("medium"), model_sha256("large-v3-turbo")];
        for (i, hash) in hashes.iter().enumerate() {
            assert!(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()), "{hash}");
            assert!(!hashes[i + 1..].contains(hash));
        }
    }

    #[test]
    fn solo_saca_lo_que_hace_falta_del_paquete() {
        assert!(wanted("whisper-cli.exe") && wanted("whisper.dll") && wanted("ggml-cpu-haswell.dll"));
        assert!(!wanted("wchess.exe") && !wanted("SDL2.dll") && !wanted("llama.dll"));
        assert_eq!(model_file("otro"), "ggml-small-q5_1.bin");
    }

    #[test]
    fn avisa_el_error_y_saltea_lo_que_no_es_respuesta() {
        assert_eq!(parse_answer(r#"@@hub@@{"ok":false,"error":"sin modelo"}"#).unwrap().unwrap_err(), "sin modelo");
        assert!(parse_answer("Downloading model...").is_none());
    }
}

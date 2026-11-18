//! Voz a texto en la compu con faster-whisper (micrófono de los Personajes IA y subtítulos del Clipper).
//!
//! Es un paquete opcional de Python, como `edge-tts`: un proceso queda abierto con el modelo cargado y
//! atiende un pedido por vez. El audio se le pasa en un archivo de muestras `f32` a 16 kHz.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub s: f64,
    pub e: f64,
    pub w: String,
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

/// Instala faster-whisper para este usuario.
pub async fn install() -> Result<(), String> {
    let mut last = "No se encontró Python en esta compu.".to_string();
    for python in ["python", "py"] {
        let Ok(output) = command(python).args(["-m", "pip", "install", "--user", "faster-whisper"]).stdin(Stdio::null()).output().await else { continue };
        if output.status.success() {
            return Ok(());
        }
        let errors = String::from_utf8_lossy(&output.stderr);
        last = errors.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("pip falló").trim().to_string();
    }
    Err(last)
}

impl Whisper {
    async fn start() -> Result<Worker, String> {
        let python = find_python().await.ok_or("Falta instalar faster-whisper.")?;
        let mut child = command(&python).args(["-c", SCRIPT]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let stdin = child.stdin.take().ok_or("sin entrada")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("sin salida")?).lines();
        Ok(Worker { _child: child, stdin, stdout })
    }

    /// Pasa a texto un archivo de muestras. Tarda: la primera vez, además, baja el modelo.
    pub async fn transcribe(&self, audio: &Path, model: &str, language: &str, words: bool) -> Result<Transcript, String> {
        let mut slot = self.worker.lock().await;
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
    fn avisa_el_error_y_saltea_lo_que_no_es_respuesta() {
        assert_eq!(parse_answer(r#"@@hub@@{"ok":false,"error":"sin modelo"}"#).unwrap().unwrap_err(), "sin modelo");
        assert!(parse_answer("Downloading model...").is_none());
    }
}

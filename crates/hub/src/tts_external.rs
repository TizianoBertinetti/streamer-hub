//! Voces neuronales (Piper, en Rust: `tts_piper`) y en línea (Microsoft, con el paquete opcional
//! `edge-tts` de Python). Sin ellas la app anda igual, con las voces de Windows.
//!
//! El audio se deja en un .wav y lo reproduce `tts_sapi`, así respeta la salida y el volumen elegidos.

use crate::tts::{NEURAL_PREFIX, ONLINE_PREFIX};
use crate::tts_piper::{self, PiperJob};
use serde_json::Value;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use tokio::process::Command;
use tokio::sync::oneshot;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const EDGE_TIMEOUT: Duration = Duration::from_secs(20);

/// Clave del modelo y nombre en la app (`CATALOG` de tts_neural.py).
pub const NEURAL: [(&str, &str); 8] = [
    ("es_AR-daniela-high", "Daniela (Argentina)"),
    ("es_MX-claude-high", "Claude (México)"),
    ("es_MX-ald-medium", "Ald (México)"),
    ("es_ES-davefx-medium", "Dave (España)"),
    ("es_ES-sharvard-medium", "Sharvard (España)"),
    ("en_US-ryan-high", "Ryan (inglés)"),
    ("en_US-amy-medium", "Amy (inglés)"),
    ("pt_BR-faber-medium", "Faber (portugués)"),
];

/// Carpeta de cada voz en el repositorio de Piper.
const NEURAL_REPO: [&str; 8] = ["es/es_AR/daniela/high/", "es/es_MX/claude/high/", "es/es_MX/ald/medium/", "es/es_ES/davefx/medium/", "es/es_ES/sharvard/medium/", "en/en_US/ryan/high/", "en/en_US/amy/medium/", "pt/pt_BR/faber/medium/"];
/// Un commit fijo, con el SHA-256 de cada modelo y de su configuración: lo que se baja es lo que se revisó.
const REPO: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/97f2183611472245675bc257b5849a85ad0e853e/";
const NEURAL_SHA256: [(&str, &str); 8] = [
    // es_AR-daniela-high
    ("7ceb1fc0dab349418c5b54a639ae9ee595212d7c9ea422220d8419163d5cc985", "aedbf69647e1d754c62ecf8e0366ca5f16af3e768e3c6b5329af6eb6bde3852b"),
    // es_MX-claude-high
    ("3ef40a71ea63852cd8ab7e6fa7d2ecdcfa67a0b47c9c48e3f10e02ee02083ea0", "1afc81f703c0e4cb3b4d7c0dca096b8b54a98806807f0170cf5eb5557723c12d"),
    // es_MX-ald-medium
    ("6ca4b9bc22b3fa19792c212822186fa0f34cb73c1bdced6be83e4038aa946e10", "94bd0137c7736b2b13ec5c04943e4a0a121b2793ad4bf20c64d625365839edc9"),
    // es_ES-davefx-medium
    ("d2c9224e122321aac3c33343957fff4d0f465226cb74c66b0f520ca3f8c0dd07", "7d82d069eccca0f87963bd23c33166fe1ef6d24a6b231543931bfe692397f256"),
    // es_ES-sharvard-medium
    ("234dc4cf0fdb53ccb76b9b2c4d7ef1330364762674c1b78c1b62d8608c528a54", "c3d92a576c2fb5ac5120c9feeb6dd09e6577a564e20c75b91981ee1ceb441a90"),
    // en_US-ryan-high
    ("b3990d7606e183ec8dbfba70a4607074f162de1a0c412e0180d1ff60bb154eca", "c6d3b98f08315cb4bebf0d49d50fc4ff491b503c64b940cd3d5ca28543b48011"),
    // en_US-amy-medium
    ("cf9ccdec59f05adee47173f6fb4d89e8b0c5f30c178748d2572fe4efd1d2724c", "27490c2197e3e7b566b051fc0b1dae21200e72b44c209731419effdbbe0789e5"),
    // pt_BR-faber-medium
    ("75e913eb463db0b6ac7ddf68d3e4c9ac19ace36dc3b710a81039b448352b8ffc", "6b6801319e5a70aa4d75c63343515f55d1cd671ecd1ac511586bc16216812261"),
];

/// Cómo va la bajada de una voz neuronal.
#[derive(Debug, Clone, PartialEq)]
pub enum NeuralEvent {
    Progress(f64),
    Done(Result<String, String>),
}

/// Baja un archivo; si se pasa su SHA-256 y es otro, se borra y no queda en `dest`.
pub(crate) async fn download_checked(url: &str, dest: &Path, sha256: Option<&str>, progress: &impl Fn(f64)) -> Result<(), String> {
    use sha2::Digest as _;
    let mut hasher = sha2::Sha256::new();
    // Sin tope total (hay modelos de cientos de MB), pero sí si deja de llegar
    let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(20)).read_timeout(Duration::from_secs(30)).build().map_err(|e| e.to_string())?;
    let response = http.get(url).send().await.and_then(reqwest::Response::error_for_status).map_err(|e| e.to_string())?;
    let total = response.content_length().unwrap_or(0) as f64;
    let part = dest.with_extension("part");
    let mut file = tokio::fs::File::create(&part).await.map_err(|e| e.to_string())?;
    let mut response = response;
    let mut received = 0.0;
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        tokio::io::AsyncWriteExt::write_all(&mut file, &chunk).await.map_err(|e| e.to_string())?;
        hasher.update(&chunk);
        received += chunk.len() as f64;
        if total > 0.0 {
            progress(received / total);
        }
    }
    tokio::io::AsyncWriteExt::flush(&mut file).await.map_err(|e| e.to_string())?;
    drop(file);
    if let Some(expected) = sha256 {
        let got: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if !got.eq_ignore_ascii_case(expected) {
            let _ = tokio::fs::remove_file(&part).await;
            return Err("El archivo bajado no coincide con el esperado (SHA-256): no se guardó. Probá de nuevo.".to_string());
        }
    }
    let (part, dest) = (part.to_path_buf(), dest.to_path_buf());
    tokio::task::spawn_blocking(move || crate::store::replace_file(&part, &dest)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

/// Baja el modelo de una voz y su configuración. Devuelve el nombre de la voz.
pub async fn download_neural(key: &str, progress: impl Fn(f64)) -> Result<String, String> {
    let index = NEURAL.iter().position(|(k, _)| *k == key).ok_or("voz desconocida")?;
    let folder = voices_dir();
    tokio::fs::create_dir_all(&folder).await.map_err(|e| e.to_string())?;
    let base = format!("{REPO}{}{key}", NEURAL_REPO[index]);
    let (model, settings) = NEURAL_SHA256[index];
    download_checked(&format!("{base}.onnx.json"), &folder.join(format!("{key}.onnx.json")), Some(settings), &|_| {}).await?;
    download_checked(&format!("{base}.onnx"), &folder.join(format!("{key}.onnx")), Some(model), &progress).await?;
    Ok(NEURAL[index].1.to_string())
}

/// Clave en los ajustes, nombre en la app y voz de Microsoft (`CATALOG` de tts_online.py).
pub const ONLINE: [(&str, &str, &str); 11] = [
    ("edge-es-AR-Tomas", "Tomás (Argentina)", "es-AR-TomasNeural"),
    ("edge-es-AR-Elena", "Elena (Argentina)", "es-AR-ElenaNeural"),
    ("edge-es-MX-Jorge", "Jorge (México)", "es-MX-JorgeNeural"),
    ("edge-es-MX-Dalia", "Dalia (México)", "es-MX-DaliaNeural"),
    ("edge-es-ES-Alvaro", "Álvaro (España)", "es-ES-AlvaroNeural"),
    ("edge-es-ES-Elvira", "Elvira (España)", "es-ES-ElviraNeural"),
    ("edge-es-US-Alonso", "Alonso (Estados Unidos)", "es-US-AlonsoNeural"),
    ("edge-es-US-Paloma", "Paloma (Estados Unidos)", "es-US-PalomaNeural"),
    ("edge-en-US-Guy", "Guy (inglés)", "en-US-GuyNeural"),
    ("edge-en-US-Aria", "Aria (inglés)", "en-US-AriaNeural"),
    ("edge-pt-BR-Antonio", "Antonio (portugués)", "pt-BR-AntonioNeural"),
];

pub fn is_external(voice: &str) -> bool {
    voice.starts_with(NEURAL_PREFIX) || voice.starts_with(ONLINE_PREFIX)
}

/// La misma carpeta que la app en Python: las voces ya bajadas sirven para las dos.
pub fn voices_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Streamer Hub").join("voces")
}

fn model_path(folder: &Path, key: &str) -> PathBuf {
    folder.join(format!("{key}.onnx"))
}

/// Nombres de las voces neuronales ya bajadas (el modelo y su .json).
pub fn installed_neural(folder: &Path) -> Vec<String> {
    NEURAL
        .iter()
        .filter(|(key, _)| folder.join(format!("{key}.onnx")).is_file() && folder.join(format!("{key}.onnx.json")).is_file())
        .map(|(_, name)| format!("{NEURAL_PREFIX}{name}"))
        .collect()
}

/// Nombres de las voces en línea elegidas en los ajustes, en el orden del catálogo.
pub fn chosen_online(settings: &Value) -> Vec<String> {
    let chosen = settings.get("online_voices").and_then(Value::as_array);
    let is_chosen = |key: &str| chosen.is_some_and(|list| list.iter().any(|v| v.as_str() == Some(key)));
    ONLINE.iter().filter(|(key, ..)| is_chosen(key)).map(|(_, name, _)| format!("{ONLINE_PREFIX}{name}")).collect()
}

/// Velocidad de SAPI (-10 lento … 10 rápido) -> cuánto estira Piper cada sonido.
pub fn rate_to_length(rate: i32) -> f64 {
    (1.0 - f64::from(rate) * 0.05).clamp(0.5, 1.6)
}

/// Velocidad de SAPI -> porcentaje de más o de menos para Microsoft.
pub fn rate_percent(rate: i32) -> i32 {
    (rate * 8).clamp(-50, 100)
}

/// Audio PCM de 16 bits en un .wav.
pub fn pcm_to_wav(samples: &[i16], sample_rate: u32, channels: u16) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + samples.len() * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
    wav.extend_from_slice(&(channels * 2).to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    samples.iter().for_each(|s| wav.extend_from_slice(&s.to_le_bytes()));
    wav
}

/// Las voces de Microsoft llegan en MP3, que SAPI no sabe reproducir.
pub fn mp3_to_wav(mp3: Vec<u8>) -> Result<Vec<u8>, String> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(mp3)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("audio inválido: {e}"))?;
    let mut format = probed.format;
    let track = format.default_track().ok_or("el audio no trae sonido")?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("audio inválido: {e}"))?;
    let (mut samples, mut sample_rate, mut channels) = (Vec::new(), 0, 1);
    while let Ok(packet) = format.next_packet() {
        if packet.track_id() != track_id {
            continue;
        }
        // Un cuadro dañado se saltea: mejor un corte mínimo que perder el mensaje
        let Ok(decoded) = decoder.decode(&packet) else { continue };
        let spec = *decoded.spec();
        sample_rate = spec.rate;
        channels = spec.channels.count() as u16;
        let mut buffer = SampleBuffer::<i16>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        samples.extend_from_slice(buffer.samples());
    }
    if samples.is_empty() {
        return Err("el audio llegó vacío".into());
    }
    Ok(pcm_to_wav(&samples, sample_rate, channels))
}

fn python_command(python: &str) -> Command {
    let mut command = Command::new(python);
    command.env("PYTHONUTF8", "1").creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    command
}

async fn has_module(python: &str, module: &str) -> bool {
    let code = format!("import importlib.util as u, sys; sys.exit(0 if u.find_spec('{module}') else 1)");
    let check = python_command(python).args(["-c", &code]).status();
    matches!(tokio::time::timeout(Duration::from_secs(10), check).await, Ok(Ok(status)) if status.success())
}

/// Qué motores opcionales hay en esta PC.
pub struct Engines {
    python: Option<String>,
    edge: bool,
    neural: Option<mpsc::Sender<PiperJob>>,
    folder: PathBuf,
}

impl Engines {
    pub async fn detect() -> Self {
        let folder = voices_dir();
        let neural = tts_piper::engine_dir().map(tts_piper::spawn);
        for python in ["python", "py"] {
            if has_module(python, "edge_tts").await {
                return Engines { python: Some(python.to_string()), edge: true, neural, folder };
            }
        }
        Engines { python: None, edge: false, neural, folder }
    }

    pub fn has_neural(&self) -> bool {
        self.neural.is_some()
    }

    pub fn has_online(&self) -> bool {
        self.edge
    }

    /// Las voces que se pueden usar ahora.
    pub fn voices(&self, settings: &Value) -> Vec<String> {
        let mut voices = Vec::new();
        if self.neural.is_some() {
            voices.extend(installed_neural(&self.folder));
        }
        if self.edge {
            voices.extend(chosen_online(settings));
        }
        voices
    }

    /// Avisos para el registro cuando hay voces elegidas que no se pueden usar.
    pub fn warnings(&self, settings: &Value) -> Vec<String> {
        let mut lines = Vec::new();
        if self.neural.is_none() && !installed_neural(&self.folder).is_empty() {
            lines.push("△ Hay voces neuronales bajadas, pero faltan los archivos del motor (motor-voz)".to_string());
        }
        if !self.edge && !chosen_online(settings).is_empty() {
            lines.push("△ Hay voces en línea elegidas, pero falta instalar edge-tts".to_string());
        }
        lines
    }

    /// Deja en `dest` (.wav) el texto dicho por la voz.
    pub async fn synthesize(&self, voice: &str, text: &str, rate: i32, dest: &Path) -> Result<(), String> {
        if let Some(name) = voice.strip_prefix(NEURAL_PREFIX) {
            let (key, _) = NEURAL.iter().find(|(_, n)| *n == name).ok_or("voz neuronal desconocida")?;
            let neural = self.neural.as_ref().ok_or("faltan los archivos del motor de voces neuronales")?;
            let (reply, answer) = oneshot::channel();
            let job = PiperJob {
                model: model_path(&self.folder, key),
                text: text.to_string(),
                length_scale: rate_to_length(rate) as f32,
                dest: dest.to_path_buf(),
                reply,
            };
            neural.send(job).map_err(|_| "el motor de voces neuronales no está disponible")?;
            return answer.await.map_err(|_| "el motor de voces neuronales se cerró".to_string())?;
        }
        let name = voice.strip_prefix(ONLINE_PREFIX).ok_or("voz desconocida")?;
        let (_, _, edge_voice) = ONLINE.iter().find(|(_, n, _)| *n == name).ok_or("voz en línea desconocida")?;
        self.edge(edge_voice, text, rate, dest).await
    }

    async fn edge(&self, voice: &str, text: &str, rate: i32, dest: &Path) -> Result<(), String> {
        let python = self.python.as_deref().filter(|_| self.edge).ok_or("falta instalar edge-tts")?;
        // El texto va en un archivo: un mensaje del chat nunca se interpreta como opción del comando
        let (text_file, mp3) = (dest.with_extension("txt"), dest.with_extension("mp3"));
        tokio::fs::write(&text_file, text).await.map_err(|e| e.to_string())?;
        let mut command = python_command(python);
        command
            .args(["-m", "edge_tts", "--voice", voice])
            .arg(format!("--rate={:+}%", rate_percent(rate)))
            .arg("--file")
            .arg(&text_file)
            .arg("--write-media")
            .arg(&mp3)
            .stderr(Stdio::piped());
        let result = tokio::time::timeout(EDGE_TIMEOUT, command.output()).await;
        let _ = tokio::fs::remove_file(&text_file).await;
        let output = result.map_err(|_| "Microsoft no respondió a tiempo".to_string())?.map_err(|e| e.to_string())?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(stderr.lines().last().unwrap_or("edge-tts falló").trim().to_string());
        }
        let audio = tokio::fs::read(&mp3).await.map_err(|e| e.to_string())?;
        let _ = tokio::fs::remove_file(&mp3).await;
        let wav = tokio::task::spawn_blocking(move || mp3_to_wav(audio)).await.map_err(|e| e.to_string())??;
        tokio::fs::write(dest, wav).await.map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::{default_command_for, short_voice_name};
    use serde_json::json;
    use std::collections::HashSet;

    #[tokio::test]
    async fn lo_bajado_con_otro_hash_no_queda_guardado() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/archivo", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let _ = socket.read(&mut [0; 2048]).await;
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nhola").await;
            }
        });
        let dir = std::env::temp_dir().join(format!("hub_hash_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("modelo.bin");
        let wrong = "0".repeat(64);
        assert!(download_checked(&url, &dest, Some(&wrong), &|_| {}).await.unwrap_err().contains("SHA-256"));
        assert!(!dest.exists() && !dest.with_extension("part").exists());
        // El SHA-256 de «hola»
        let right = "b221d9dbb083a7f33428d7c2a3c3198ae925614d70210e28716ccaa7cd4ddb79";
        download_checked(&url, &dest, Some(right), &|_| {}).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"hola");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nombres_y_comandos_sin_repetir() {
        let names: Vec<String> = NEURAL
            .iter()
            .map(|(_, n)| format!("{NEURAL_PREFIX}{n}"))
            .chain(ONLINE.iter().map(|(_, n, _)| format!("{ONLINE_PREFIX}{n}")))
            .collect();
        let commands: HashSet<String> = names.iter().map(|n| default_command_for(n)).collect();
        assert_eq!(commands.len(), names.len());
        assert_eq!(short_voice_name(&names[0]), "Daniela (neuronal)");
        assert_eq!(default_command_for(&format!("{ONLINE_PREFIX}Álvaro (España)")), "!alvaro");
    }

    #[test]
    fn velocidad_como_en_la_app_original() {
        assert_eq!([0, 10, -10, -20].map(rate_to_length), [1.0, 0.5, 1.5, 1.6]);
        assert_eq!([-10, -2, 0, 3, 10].map(rate_percent), [-50, -16, 0, 24, 80]);
    }

    #[test]
    fn voces_en_linea_elegidas_en_el_orden_del_catalogo() {
        let settings = json!({ "online_voices": ["edge-es-MX-Dalia", "edge-es-AR-Tomas", "sl-Miguel", "ya-no-existe"] });
        assert_eq!(chosen_online(&settings), ["En línea · Tomás (Argentina)", "En línea · Dalia (México)"]);
        assert!(chosen_online(&json!({})).is_empty());
    }

    #[test]
    fn voz_neuronal_solo_con_modelo_y_json() {
        let folder = std::env::temp_dir().join(format!("hub_voces_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("es_MX-ald-medium.onnx"), b"x").unwrap();
        assert!(installed_neural(&folder).is_empty());
        std::fs::write(folder.join("es_MX-ald-medium.onnx.json"), b"{}").unwrap();
        assert_eq!(installed_neural(&folder), ["Neural · Ald (México)"]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn encabezado_wav() {
        let wav = pcm_to_wav(&[1, -1], 24_000, 1);
        assert_eq!(wav.len(), 48);
        assert_eq!((&wav[0..4], &wav[8..12], &wav[36..40]), (&b"RIFF"[..], &b"WAVE"[..], &b"data"[..]));
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 40);
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 24_000);
        assert_eq!(u32::from_le_bytes(wav[28..32].try_into().unwrap()), 48_000);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 4);
    }

    #[test]
    fn un_mp3_roto_no_rompe_la_cola() {
        assert!(mp3_to_wav(b"esto no es audio".to_vec()).is_err());
    }

    #[test]
    fn solo_las_neuronales_y_en_linea_son_externas() {
        assert!(is_external("Neural · Daniela (Argentina)") && is_external("En línea · Tomás (Argentina)"));
        assert!(!is_external("Microsoft Helena Desktop - Spanish (Spain)"));
    }
}

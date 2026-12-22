//! Voces neuronales de Piper, sin Python: `espeak-ng` pasa el texto a fonemas y ONNX Runtime genera
//! el audio con el mismo modelo que usa la app original. Port de `piper/voice.py`.
//!
//! ONNX Runtime (18 MB) se carga recién cuando hace falta, para que quien no use estas voces no
//! cargue con ese peso. Los archivos van en `%APPDATA%\Streamer Hub\motor-voz` o al lado del .exe:
//! `onnxruntime.dll` y la carpeta `espeak-ng-data`.

use crate::tts_external::pcm_to_wav;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use tokio::sync::oneshot;
use unicode_normalization::UnicodeNormalization;

const RUNTIME_DLL: &str = "onnxruntime.dll";
const ESPEAK_DATA: &str = "espeak-ng-data";
const PAD: char = '_';
const BOS: char = '^';
const EOS: char = '$';

#[derive(Debug, Deserialize)]
struct AudioConfig {
    sample_rate: u32,
}

#[derive(Debug, Deserialize)]
struct EspeakConfig {
    voice: String,
}

#[derive(Debug, Deserialize)]
struct InferenceConfig {
    noise_scale: f32,
    noise_w: f32,
}

/// El `.onnx.json` de cada voz.
#[derive(Debug, Deserialize)]
struct VoiceConfig {
    audio: AudioConfig,
    espeak: EspeakConfig,
    inference: InferenceConfig,
    phoneme_id_map: HashMap<String, Vec<i64>>,
    #[serde(default)]
    num_speakers: u32,
}

/// Las dos cosas que tiene que tener la carpeta del motor.
fn complete(dir: &Path) -> bool {
    dir.join(RUNTIME_DLL).is_file() && dir.join(ESPEAK_DATA).is_dir()
}

/// La carpeta `motor-voz` junto al .exe (así la deja el instalador), los archivos sueltos al lado o los de
/// `%APPDATA%`.
fn find_engine(beside_exe: Option<PathBuf>, in_appdata: Option<PathBuf>) -> Option<PathBuf> {
    let bundled = beside_exe.as_ref().map(|dir| dir.join("motor-voz"));
    [bundled, beside_exe, in_appdata].into_iter().flatten().find(|dir| complete(dir))
}

/// La carpeta donde están el motor y los datos de pronunciación, si está completa.
pub fn engine_dir() -> Option<PathBuf> {
    let beside_exe = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    let in_appdata = std::env::var_os("APPDATA").map(|base| PathBuf::from(base).join("Streamer Hub").join("motor-voz"));
    find_engine(beside_exe, in_appdata)
}

/// Parte el texto donde hay puntuación seguida de un espacio o del final, como hace espeak-ng ("3,5"
/// sigue siendo un número). Devuelve cada cláusula, con su puntuación porque espeak-ng pronuncia
/// distinto el final según cómo termina, y el signo para el modelo. Los puntos suspensivos hacen una
/// pausa pero no cierran la oración, por eso no llevan signo.
fn split_clauses(text: &str) -> Vec<(String, Option<char>)> {
    const MARKS: [char; 7] = ['.', ',', ';', ':', '!', '?', '…'];
    let chars: Vec<char> = text.chars().collect();
    let mut clauses = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    while i < chars.len() {
        if !MARKS.contains(&chars[i]) {
            current.push(chars[i]);
            i += 1;
            continue;
        }
        let run = chars[i..].iter().take_while(|c| MARKS.contains(c)).count();
        match chars.get(i + run) {
            Some(next) if !next.is_whitespace() => current.extend(&chars[i..i + run]),
            _ => {
                let ellipsis = chars[i] == '…' || chars[i..i + run].iter().filter(|c| **c == '.').count() > 1;
                current.extend(&chars[i..i + run]);
                clauses.push((std::mem::take(&mut current), (!ellipsis).then_some(chars[i])));
            }
        }
        i += run;
    }
    if !current.trim().is_empty() {
        clauses.push((current, None));
    }
    clauses
}

/// Texto -> fonemas por oración, con la puntuación que el modelo usa para las pausas y la entonación.
/// `espeak-rs` la descarta, por eso se le pasa de a una cláusula (`phonemize_espeak.py` de Piper).
pub fn phonemize(text: &str, voice: &str) -> Result<Vec<String>, String> {
    let mut sentences = Vec::new();
    let mut current = String::new();
    for (clause, mark) in split_clauses(text) {
        let phonemes = espeak_rs::text_to_phonemes(&clause, voice, None).map_err(|e| e.to_string())?.concat();
        let phonemes = phonemes.trim();
        if phonemes.is_empty() {
            continue;
        }
        current.push_str(phonemes);
        match mark {
            Some(mark @ (',' | ':' | ';')) => {
                current.push(mark);
                current.push(' ');
            }
            Some(mark) => {
                current.push(mark);
                sentences.push(std::mem::take(&mut current));
            }
            None => {}
        }
    }
    if !current.is_empty() {
        sentences.push(current);
    }
    Ok(sentences)
}

/// Fonemas -> números del modelo, con el relleno entre cada uno (`phonemes_to_ids` de Piper).
fn phonemes_to_ids(phonemes: &str, map: &HashMap<String, Vec<i64>>) -> Vec<i64> {
    let ids_of = |c: char| map.get(c.encode_utf8(&mut [0; 4]) as &str);
    let pad = ids_of(PAD).cloned().unwrap_or_default();
    let mut ids = Vec::with_capacity(phonemes.len() * 2 + 3);
    ids.extend(ids_of(BOS).into_iter().flatten());
    ids.extend(&pad);
    // NFD separa los acentos en símbolos propios, como los espera el modelo
    for phoneme in phonemes.nfd() {
        if let Some(found) = ids_of(phoneme) {
            ids.extend(found);
            ids.extend(&pad);
        }
    }
    ids.extend(ids_of(EOS).into_iter().flatten());
    ids
}

/// Lleva el audio al volumen máximo sin saturar y lo pasa a 16 bits (como `normalize_audio`).
fn to_pcm(audio: &[f32]) -> Vec<i16> {
    let peak = audio.iter().fold(0.0_f32, |max, s| max.max(s.abs()));
    if peak < 1e-8 {
        return vec![0; audio.len()];
    }
    audio.iter().map(|s| ((s / peak).clamp(-1.0, 1.0) * 32767.0) as i16).collect()
}

struct LoadedVoice {
    model: PathBuf,
    session: Session,
    config: VoiceConfig,
}

fn load_voice(runtime: &Environment, model: &Path) -> Result<LoadedVoice, String> {
    let json = std::fs::read_to_string(model.with_extension("onnx.json")).map_err(|e| format!("falta el .json de la voz: {e}"))?;
    let config: VoiceConfig = serde_json::from_str(&json).map_err(|e| format!("el .json de la voz no es válido: {e}"))?;
    let session = Session::builder(runtime)
        .and_then(|mut builder| builder.commit_from_file(model))
        .map_err(|e| format!("no se pudo cargar la voz: {e}"))?;
    Ok(LoadedVoice { model: model.to_path_buf(), session, config })
}

fn run_model(voice: &mut LoadedVoice, ids: Vec<i64>, length_scale: f32) -> Result<Vec<f32>, String> {
    let fail = |e: ort::Error| format!("el modelo falló: {e}");
    let count = ids.len();
    let input = Tensor::from_array(([1, count], ids)).map_err(fail)?;
    let lengths = Tensor::from_array(([1], vec![count as i64])).map_err(fail)?;
    let inference = &voice.config.inference;
    let scales = Tensor::from_array(([3], vec![inference.noise_scale, length_scale, inference.noise_w])).map_err(fail)?;
    let outputs = if voice.config.num_speakers > 1 {
        let speaker = Tensor::from_array(([1], vec![0_i64])).map_err(fail)?;
        voice.session.run(ort::inputs!["input" => input, "input_lengths" => lengths, "scales" => scales, "sid" => speaker])
    } else {
        voice.session.run(ort::inputs!["input" => input, "input_lengths" => lengths, "scales" => scales])
    }
    .map_err(fail)?;
    let (_, audio) = outputs[0].try_extract_tensor::<f32>().map_err(fail)?;
    Ok(audio.to_vec())
}

fn synthesize(voice: &mut LoadedVoice, text: &str, length_scale: f32) -> Result<Vec<u8>, String> {
    let sentences = phonemize(text, &voice.config.espeak.voice)?;
    let mut samples = Vec::new();
    for sentence in sentences {
        let ids = phonemes_to_ids(&sentence, &voice.config.phoneme_id_map);
        samples.extend(to_pcm(&run_model(voice, ids, length_scale)?));
    }
    if samples.is_empty() {
        return Err("la voz no generó audio".into());
    }
    Ok(pcm_to_wav(&samples, voice.config.audio.sample_rate, 1))
}

pub struct PiperJob {
    pub model: PathBuf,
    pub text: String,
    pub length_scale: f32,
    pub dest: PathBuf,
    pub reply: oneshot::Sender<Result<(), String>>,
}

/// Hilo propio: generar audio ocupa la CPU un rato y no debe frenar la red. Deja cargado el último
/// modelo (cargarlo tarda unos segundos) y suelta el anterior al cambiar de voz.
pub fn spawn(engine: PathBuf) -> mpsc::Sender<PiperJob> {
    let (tx, rx) = mpsc::channel::<PiperJob>();
    let thread = std::thread::Builder::new().name("tts-piper".into()).spawn(move || {
        std::env::set_var("PIPER_ESPEAKNG_DATA_DIRECTORY", &engine);
        let runtime = ort::init_from(engine.join(RUNTIME_DLL))
            .map_err(|e| e.to_string())
            .and_then(|builder| builder.build().map_err(|e| e.to_string()))
            .map_err(|e| format!("no se pudo cargar ONNX Runtime: {e}"));
        let mut loaded: Option<LoadedVoice> = None;
        for job in rx {
            // Se omitió antes de empezar
            if job.reply.is_closed() {
                continue;
            }
            let result = runtime.as_ref().map_err(String::clone).and_then(|runtime| {
                if loaded.as_ref().is_none_or(|voice| voice.model != job.model) {
                    loaded = None;
                    loaded = Some(load_voice(runtime, &job.model)?);
                }
                let voice = loaded.as_mut().ok_or("no se pudo cargar la voz")?;
                let wav = synthesize(voice, &job.text, job.length_scale)?;
                std::fs::write(&job.dest, wav).map_err(|e| e.to_string())
            });
            if job.reply.send(result).is_err() {
                let _ = std::fs::remove_file(&job.dest);
            }
        }
    });
    if let Err(e) = thread {
        tracing::error!("No se pudo crear el hilo de Piper: {e}");
    }
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_motor_puede_venir_en_su_carpeta_junto_al_exe() {
        let root = std::env::temp_dir().join(format!("hub_motor_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let engine = root.join("motor-voz");
        std::fs::create_dir_all(engine.join(ESPEAK_DATA)).unwrap();
        assert_eq!(find_engine(Some(root.clone()), None), None);
        std::fs::write(engine.join(RUNTIME_DLL), "").unwrap();
        assert_eq!(find_engine(Some(root.clone()), None), Some(engine.clone()));
        assert_eq!(find_engine(None, Some(engine.clone())), Some(engine));
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn map() -> HashMap<String, Vec<i64>> {
        [("_", 0), ("^", 1), ("$", 2), (" ", 3), ("a", 14), ("\u{301}", 120), ("h", 20)]
            .into_iter()
            .map(|(k, v)| (k.to_string(), vec![v]))
            .collect()
    }

    #[test]
    fn parte_en_clausulas_como_espeak() {
        let clause = |text: &str, mark| (text.to_string(), mark);
        assert_eq!(split_clauses("Hola chat, ¿todo bien?"), [clause("Hola chat,", Some(',')), clause(" ¿todo bien?", Some('?'))]);
        assert_eq!(split_clauses("vale 3,5 y www.algo.com"), [clause("vale 3,5 y www.algo.com", None)]);
        assert_eq!(split_clauses("¡¡Vamos!! dale..."), [clause("¡¡Vamos!!", Some('!')), clause(" dale...", None)]);
        assert_eq!(split_clauses("bueno… sigo"), [clause("bueno…", None), clause(" sigo", None)]);
    }

    #[test]
    fn numeros_con_relleno_y_acentos_separados() {
        assert_eq!(phonemes_to_ids("h a", &map()), [1, 0, 20, 0, 3, 0, 14, 0, 2]);
        assert_eq!(phonemes_to_ids("á", &map()), [1, 0, 14, 0, 120, 0, 2]);
    }

    #[test]
    fn un_fonema_desconocido_se_saltea() {
        assert_eq!(phonemes_to_ids("aʒ", &map()), [1, 0, 14, 0, 2]);
    }

    #[test]
    fn el_audio_se_normaliza_sin_saturar() {
        assert_eq!(to_pcm(&[0.5, -0.25, 0.0]), [32767, -16383, 0]);
        assert_eq!(to_pcm(&[0.0, 0.0]), [0, 0]);
    }

    #[test]
    fn lee_el_json_de_una_voz() {
        let json = r#"{"audio":{"sample_rate":22050,"quality":"high"},"espeak":{"voice":"es-419"},
            "inference":{"noise_scale":0.667,"length_scale":1,"noise_w":0.8},
            "phoneme_id_map":{"_":[0]},"num_speakers":1}"#;
        let config: VoiceConfig = serde_json::from_str(json).unwrap();
        assert_eq!((config.audio.sample_rate, config.espeak.voice.as_str()), (22050, "es-419"));
    }
}

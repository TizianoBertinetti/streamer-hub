//! Las voces de Windows (SAPI 5), en un hilo propio porque COM queda atado al hilo que lo inició.
//! Reemplaza a `tts_worker.ps1`: sin PowerShell de por medio.

use crate::tts::Job;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;
use windows::core::{IUnknown, Interface, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::*;

pub enum Command {
    Speak(Job),
    /// Reproduce un .wav ya armado (voces neuronales y en línea).
    Play { id: u64, path: PathBuf, volume: u16, output: String },
    /// Corta lo que se está leyendo.
    Stop,
}

pub enum Reply {
    Ready { voices: Vec<String>, outputs: Vec<String> },
    Finished { id: u64, ok: bool, error: String },
    Failed(String),
}

type Tokens = Vec<(String, ISpObjectToken)>;

/// Arranca el hilo de voz. Termina solo cuando se suelta el `Sender` devuelto.
pub fn spawn(replies: UnboundedSender<Reply>) -> mpsc::Sender<Command> {
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::Builder::new().name("tts-sapi".into()).spawn(move || {
        if let Err(e) = run(rx, &replies) {
            let _ = replies.send(Reply::Failed(e.message()));
        }
    });
    if let Err(e) = thread {
        tracing::error!("No se pudo crear el hilo de voz: {e}");
    }
    tx
}

fn description(token: &ISpObjectToken) -> Result<String> {
    unsafe {
        let value = token.GetStringValue(PCWSTR::null())?;
        let text = value.to_string().unwrap_or_default();
        CoTaskMemFree(Some(value.0 as _));
        Ok(text)
    }
}

fn tokens(category: PCWSTR) -> Result<Tokens> {
    unsafe {
        let cat: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
        cat.SetId(category, false)?;
        let list = cat.EnumTokens(PCWSTR::null(), PCWSTR::null())?;
        let mut found = Vec::new();
        loop {
            let (mut token, mut fetched) = (None, 0u32);
            list.Next(1, &mut token, Some(&mut fetched))?;
            let Some(token) = token.filter(|_| fetched == 1) else { return Ok(found) };
            if let Ok(name) = description(&token) {
                found.push((name, token));
            }
        }
    }
}

fn find<'a>(list: &'a Tokens, name: &str) -> Option<&'a ISpObjectToken> {
    list.iter().find(|(n, _)| n == name).map(|(_, t)| t)
}

/// Salida elegida o, si ya no está (o no se eligió), la predeterminada de Windows.
fn set_output(voice: &ISpVoice, outputs: &Tokens, output: &str) -> Result<()> {
    unsafe {
        match find(outputs, output) {
            Some(token) => voice.SetOutput(&token.cast::<IUnknown>()?, true),
            None => voice.SetOutput(None::<&IUnknown>, true),
        }
    }
}

fn play(voice: &ISpVoice, outputs: &Tokens, path: &std::path::Path, volume: u16, output: &str) -> Result<()> {
    set_output(voice, outputs, output)?;
    unsafe {
        voice.SetVolume(volume)?;
        let flags = SPF_ASYNC.0 | SPF_IS_FILENAME.0 | SPF_PURGEBEFORESPEAK.0;
        voice.Speak(&HSTRING::from(path.as_os_str()), flags as u32, None)
    }
}

fn start(voice: &ISpVoice, voices: &Tokens, outputs: &Tokens, job: &Job) -> Result<()> {
    set_output(voice, outputs, &job.output)?;
    unsafe {
        if let Some(token) = find(voices, &job.voice) {
            voice.SetVoice(token)?;
        }
        voice.SetVolume(job.volume)?;
        voice.SetRate(job.rate)?;
        // SPF_IS_NOT_XML: que el chat no pueda meter etiquetas SAPI (<silence>, <volume>...)
        let flags = SPF_ASYNC.0 | SPF_IS_NOT_XML.0 | SPF_PURGEBEFORESPEAK.0;
        voice.Speak(&HSTRING::from(job.text.as_str()), flags as u32, None)
    }
}

/// true si terminó de hablar. `WaitUntilDone` devuelve S_FALSE mientras sigue: el envoltorio de
/// `windows` lo confunde con un éxito, por eso se llama directo.
fn is_done(voice: &ISpVoice) -> bool {
    unsafe { (Interface::vtable(voice).WaitUntilDone)(Interface::as_raw(voice), 0) == S_OK }
}

fn last_error(voice: &ISpVoice) -> Option<String> {
    let mut status = SPVOICESTATUS::default();
    unsafe { voice.GetStatus(&mut status, std::ptr::null_mut()) }.ok()?;
    status.hrLastResult.ok().err().map(|e| e.message())
}

fn run(rx: mpsc::Receiver<Command>, replies: &UnboundedSender<Reply>) -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let voice: ISpVoice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL)? };
    let voices = tokens(SPCAT_VOICES)?;
    // Sin salidas listadas igual se puede hablar por la predeterminada
    let outputs = tokens(SPCAT_AUDIOOUT).unwrap_or_default();
    let names = |list: &Tokens| list.iter().map(|(n, _)| n.clone()).collect();
    let _ = replies.send(Reply::Ready { voices: names(&voices), outputs: names(&outputs) });

    let mut current: Option<u64> = None;
    loop {
        let command = if current.is_some() {
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => break,
            }
        };
        match command {
            Some(Command::Speak(job)) => match start(&voice, &voices, &outputs, &job) {
                Ok(()) => current = Some(job.id),
                Err(e) => {
                    current = None;
                    let _ = replies.send(Reply::Finished { id: job.id, ok: false, error: e.message() });
                }
            },
            Some(Command::Play { id, path, volume, output }) => match play(&voice, &outputs, &path, volume, &output) {
                Ok(()) => current = Some(id),
                Err(e) => {
                    current = None;
                    let _ = replies.send(Reply::Finished { id, ok: false, error: e.message() });
                }
            },
            Some(Command::Stop) => {
                if let Some(id) = current.take() {
                    let _ = unsafe { voice.Speak(PCWSTR::null(), SPF_PURGEBEFORESPEAK.0 as u32, None) };
                    let _ = replies.send(Reply::Finished { id, ok: false, error: "omitido".into() });
                }
            }
            None => {
                if is_done(&voice) {
                    if let Some(id) = current.take() {
                        let error = last_error(&voice);
                        let _ = replies.send(Reply::Finished { id, ok: error.is_none(), error: error.unwrap_or_default() });
                    }
                }
            }
        }
    }
    let _ = unsafe { voice.Speak(PCWSTR::null(), SPF_PURGEBEFORESPEAK.0 as u32, None) };
    Ok(())
}

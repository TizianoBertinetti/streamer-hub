//! Prueba del Texto a voz sin ventana ni plataformas: lista las voces y lee un mensaje de chat falso.
//!
//!     cargo run -p hub --example tts_probe -- <carpeta backend> ["!tts texto a leer"] ["!otra frase"]

use hub::tts_service::{self, TtsCommand};
use hub::{Bus, ChatMessage, Config, HubEvent, Platform};
use std::path::Path;
use std::time::Duration;

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let backend = args.next().expect("falta la carpeta backend");
    let mut messages: Vec<String> = args.collect();
    messages.reverse();
    let config = std::sync::Arc::new(Config::load(Path::new(&backend), 100).expect("config"));
    let bus = Bus::new();
    let mut rx = bus.subscribe();
    let (control, commands) = tts_service::channel();
    let _tts = tts_service::spawn(bus.clone(), config, commands);

    let run = async {
        let mut sent = false;
        while let Ok(event) = rx.recv().await {
            match event {
                HubEvent::TtsLog(line) => {
                    println!("{line}");
                    if line.contains("Leído") || line.contains("Error leyendo") || line.contains("Omitido") {
                        match messages.pop() {
                            Some(text) => bus.chat(ChatMessage::plain(Platform::Kick, "prueba2".into(), "#fff".into(), text, vec![])),
                            None => return,
                        }
                    }
                }
                HubEvent::Tts(state) => {
                    println!("estado: voces={:?} predeterminada={} ahora={:?} cola={}", state.voices, state.default_voice, state.now, state.queue.len());
                    if state.ready && !sent {
                        sent = true;
                        match messages.pop() {
                            Some(text) => bus.chat(ChatMessage::plain(Platform::Kick, "prueba".into(), "#fff".into(), text, vec![])),
                            None => control.send(TtsCommand::Test),
                        }
                    }
                }
                _ => {}
            }
        }
    };
    if tokio::time::timeout(Duration::from_secs(90), run).await.is_err() {
        println!("× No terminó en 90 s");
    }
}

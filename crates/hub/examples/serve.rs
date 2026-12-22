//! Servidor sin ventana, para probar overlays y chat.
//!
//!     cargo run -p hub --example serve -- <carpeta backend> [canal de Kick] [corrimiento de puertos] [canal de Twitch] [canal de YouTube] [usuario de TikTok]
//!
//! Sin canal usa el `kickUsername` de config.json. El corrimiento (por ej. 100) deja convivir esta
//! prueba con la app en Python, que ocupa 3000–3010.

use hub::{Bus, Config, HubEvent};
use std::path::PathBuf;
use std::sync::Arc;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let mut args = std::env::args().skip(1);
    let backend = PathBuf::from(args.next().expect("falta la carpeta backend"));
    // Vacío o ausente: el de config.json. "-": no conectar esa plataforma.
    let mut channel_arg = || args.next().filter(|c| !c.is_empty());
    let kick = channel_arg();
    let offset: u16 = channel_arg().and_then(|o| o.parse().ok()).unwrap_or(0);
    let (twitch, youtube, tiktok) = (channel_arg(), channel_arg(), channel_arg());
    let pick = |arg: Option<String>, from_config: String| match arg.as_deref() {
        Some("-") => String::new(),
        Some(c) => c.to_string(),
        None => from_config,
    };

    let config = Arc::new(Config::load(&backend, offset).expect("config"));
    let bus = Bus::new();
    let mut rx = bus.subscribe();
    for problem in hub::server::start(config.clone(), bus.clone()).await {
        eprintln!("{problem}");
    }
    let _kick = hub::kick::spawn(bus.clone(), pick(kick, config.kick_username()));
    let _twitch = hub::twitch::spawn(bus.clone(), pick(twitch, config.twitch_username()));
    let _youtube = hub::youtube::spawn(bus.clone(), pick(youtube, config.youtube_id()));
    let _tiktok = hub::tiktok::spawn(bus.clone(), pick(tiktok, config.tiktok_username()));

    // HUB_TEST_ALERT=1: una alerta de prueba cada 8 s (como el botón de prueba de la app)
    if std::env::var("HUB_TEST_ALERT").is_ok() {
        let bus = bus.clone();
        tokio::spawn(async move {
            let kinds = [("raid", "¡Raid de 120 espectadores!", 120.0), ("gift", "¡Regaló 5 suscripciones a la comunidad!", 5.0), ("sub", "¡Se suscribió en Kick!", 1.0)];
            for (i, (kind, title, amount)) in kinds.iter().cycle().enumerate() {
                tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                bus.alert(
                    hub::alerts::AlertInput {
                        kind,
                        platform: "kick",
                        username: format!("prueba_{i}"),
                        amount: Some(*amount),
                        title: title.to_string(),
                        message: "alerta de prueba desde Rust".into(),
                        ..Default::default()
                    },
                    true,
                );
            }
        });
    }

    // HUB_TEST_CHAT=<mensajes por segundo>: chat de prueba a ritmo fijo, siempre la misma mezcla (para medir)
    if let Some(rate) = std::env::var("HUB_TEST_CHAT").ok().and_then(|r| r.parse::<u64>().ok()).filter(|r| *r > 0) {
        let bus = bus.clone();
        tokio::spawn(async move {
            let texts = [
                "hola chat",
                "este es un mensaje bastante más largo que los demás, para ver cómo se acomoda en dos renglones dentro del overlay",
                "jajaja [emote:37226:KEKW] [emote:37226:KEKW]",
                "totalmente de acuerdo",
                "!comando de prueba",
                "GG",
            ];
            let mut tick = tokio::time::interval(std::time::Duration::from_micros(1_000_000 / rate));
            let mut i = 0u64;
            loop {
                tick.tick().await;
                i += 1;
                let name = format!("usuario_{}", i % 37);
                let badges = if i.is_multiple_of(3) { vec![serde_json::json!({ "type": "subscriber", "text": "Suscriptor" })] } else { vec![] };
                let mut msg = hub::ChatMessage::plain(hub::Platform::Kick, name.clone(), hub::events::string_to_color(&name), texts[(i % 6) as usize].to_string(), badges);
                if i % 6 == 3 {
                    msg.reply_to = hub::events::Reply::new(Some("otro_usuario"), Some("eso no tiene sentido"));
                }
                bus.chat(msg);
            }
        });
    }

    while let Ok(ev) = rx.recv().await {
        match ev {
            HubEvent::Chat(_) if std::env::var("HUB_TEST_CHAT").is_ok() => {}
            HubEvent::Chat(m) => println!("[{:?}] {}: {}", m.platform, m.username, m.message),
            HubEvent::Alert(a, _) => println!("ALERTA [{}] {} {}: {}", a.platform, a.kind, a.username, a.title),
            HubEvent::Status(s) => println!("estado: kick={} twitch={} youtube={} tiktok={} | {} {}", s.kick, s.twitch, s.youtube, s.tiktok, s.errors.youtube, s.errors.tiktok),
            HubEvent::Log(l) if l.contains("[YouTube]") || l.contains("[TikTok]") => println!("{l}"),
            _ => {}
        }
    }
}

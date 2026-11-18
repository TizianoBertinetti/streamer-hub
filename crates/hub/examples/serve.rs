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
    hub::server::start(config.clone(), bus.clone()).await.expect("servidor");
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

    while let Ok(ev) = rx.recv().await {
        match ev {
            HubEvent::Chat(m) => println!("[{:?}] {}: {}", m.platform, m.username, m.message),
            HubEvent::Alert(a, _) => println!("ALERTA [{}] {} {}: {}", a.platform, a.kind, a.username, a.title),
            HubEvent::Status(s) => println!("estado: kick={} twitch={} youtube={} tiktok={} | {} {}", s.kick, s.twitch, s.youtube, s.tiktok, s.errors.youtube, s.errors.tiktok),
            HubEvent::Log(l) if l.contains("[YouTube]") || l.contains("[TikTok]") => println!("{l}"),
            _ => {}
        }
    }
}

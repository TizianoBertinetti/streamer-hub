//! Pruebas contra los servicios de verdad (necesitan internet y cambian con lo que esté en vivo).
//! Correr con: `cargo test -p hub --test live -- --ignored --nocapture --test-threads 1`

use std::time::Duration;

use hub::bus::Bus;
use hub::events::{HubEvent, Platform};

/// Un canal de Kick que esté en vivo ahora (el más visto).
async fn live_kick_channel() -> String {
    let http = reqwest::Client::builder().user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)").build().unwrap();
    let list: serde_json::Value = http.get("https://kick.com/stream/livestreams/es?page=1&limit=1&sort=desc").send().await.unwrap().json().await.unwrap();
    list["data"][0]["channel"]["slug"].as_str().expect("no hay directos en Kick").to_string()
}

/// Conecta una plataforma y espera hasta `secs` a que diga conectada y llegue chat.
async fn watch(platform: Platform, start: impl FnOnce(Bus) -> tokio::task::JoinHandle<()>, secs: u64) -> (bool, usize, Vec<String>) {
    let bus = Bus::new();
    let mut events = bus.subscribe();
    let task = start(bus.clone());
    let (mut chats, mut logs) = (0, Vec::new());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    while let Ok(Ok(event)) = tokio::time::timeout_at(deadline, events.recv()).await {
        match event {
            HubEvent::Chat(_) => chats += 1,
            HubEvent::Log(line) => logs.push(line),
            _ => {}
        }
        if chats >= 3 {
            break;
        }
    }
    task.abort();
    let status = bus.status();
    let connected = match platform {
        Platform::Kick => status.kick,
        Platform::Twitch => status.twitch,
        Platform::Youtube => status.youtube,
        Platform::Tiktok => status.tiktok,
    };
    println!("{platform:?}: conectado={connected} chats={chats} errores={:?} logs={logs:?}", status.errors);
    (connected, chats, logs)
}

#[tokio::test]
#[ignore]
async fn kick_chat() {
    let slug = live_kick_channel().await;
    let (connected, chats, _) = watch(Platform::Kick, |bus| hub::kick::spawn(bus, slug), 30).await;
    assert!(connected && chats > 0);
}

#[tokio::test]
#[ignore]
async fn kick_perfil() {
    assert_eq!(hub::kick::channel_exists("julkarr").await, Some(true));
    assert_eq!(hub::kick::channel_exists("estecanalnoexiste12345xyz").await, Some(false));
    assert!(hub::kick::profile_pic("julkarr").await.is_some());
}

#[tokio::test]
#[ignore]
async fn kick_vods() {
    let vods = hub::clip_vod::find_vods("Julkarr").await.unwrap();
    println!("{} VODs, primero: {:?}", vods.len(), vods.first().map(|v| (&v.source, v.duration)));
    assert!(!vods.is_empty());
    let playlist = reqwest::get(&vods[0].source).await.unwrap();
    println!("VOD m3u8 -> {}", playlist.status());
    assert!(playlist.status().is_success());
}

/// Los clips que hizo la gente de un vivo: que la página se lea y traiga clips de ese vivo.
#[tokio::test]
#[ignore]
async fn kick_clips_de_la_gente() {
    let slug = live_kick_channel().await;
    let vods = hub::clip_vod::find_vods(&slug).await.unwrap();
    let vod = vods.first().expect("sin VODs");
    let http = reqwest::Client::builder().user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)").build().unwrap();
    let raw: serde_json::Value = http.get(format!("https://kick.com/api/v2/channels/{slug}/clips?sort=date&time=all")).send().await.unwrap().json().await.unwrap();
    let (mine, next, oldest) = hub::clip_vod::parse_clips_page(&raw, vod.live_id);
    println!("{slug}: vivo {} · {} clip(s) de este vivo · siguiente {next:?} · más viejo {oldest:?}", vod.live_id, mine.len());
    assert!(vod.live_id > 0);
    // Que se reconozca de qué vivo es cada clip: se prueba con el del primero de la página
    let clips = raw["clips"].as_array().expect("la página no trae clips");
    if let Some(first) = clips.first() {
        let id = &first["livestream_id"];
        let id = id.as_i64().or_else(|| id.as_str().and_then(|s| s.parse().ok())).expect("sin livestream_id");
        assert!(oldest.is_some() && !hub::clip_vod::parse_clips_page(&raw, id).0.is_empty());
    }
}

#[tokio::test]
#[ignore]
async fn twitch_chat() {
    let (connected, chats, _) = watch(Platform::Twitch, |bus| hub::twitch::spawn(bus, "kaicenat".into()), 30).await;
    assert!(connected, "chats={chats}");
}

#[tokio::test]
#[ignore]
async fn youtube_chat() {
    let (connected, chats, _) = watch(Platform::Youtube, |bus| hub::youtube::spawn(bus, "LofiGirl".into()), 30).await;
    assert!(connected, "chats={chats}");
}

#[tokio::test]
#[ignore]
async fn tiktok_chat() {
    // Si nadie de estos está en vivo, alcanza con que el error sea «no está en vivo» y no uno de conexión.
    let (connected, chats, logs) = watch(Platform::Tiktok, |bus| hub::tiktok::spawn(bus, "aljazeeraenglish".into()), 30).await;
    assert!(connected || logs.iter().any(|l| l.contains("no está en vivo")), "chats={chats} {logs:?}");
}

#[tokio::test]
#[ignore]
async fn emotes_7tv() {
    let sources = vec![hub::emotes::Source { kind: "set".into(), id: "global".into() }];
    let results = hub::emotes::fetch_all(sources).await;
    println!("{:?}", results.iter().map(|r| (r.items.len(), &r.error)).collect::<Vec<_>>());
    assert!(results[0].items.len() > 10);
}

#[tokio::test]
#[ignore]
async fn videoshare_youtube() {
    use hub::videoshare::{run_job, Job, JobResult};
    let result = run_job(Job::Search { channel: "videos", query: "never gonna give you up".into(), user: "a".into(), privileged: false }).await;
    let JobResult::Search { results, .. } = result else { panic!() };
    println!("búsqueda: {} resultados, primero {:?}", results.len(), results.first());
    assert!(!results.is_empty());
}

#[tokio::test]
#[ignore]
async fn descargas() {
    let http = reqwest::Client::new();
    for url in [
        "https://huggingface.co/rhasspy/piper-voices/resolve/main/es/es_AR/daniela/high/es_AR-daniela-high.onnx.json",
        "https://cubism.live2d.com/sdk-web/cubismcore/live2dcubismcore.min.js",
    ] {
        let status = http.head(url).send().await.unwrap().status();
        println!("{url} -> {status}");
        assert!(status.is_success());
    }
}

/// Lo mismo que piden el buscador de picos (chat del VOD) y el Clipper al vigilar un canal en vivo.
#[tokio::test]
#[ignore]
async fn kick_clipper() {
    let http = reqwest::Client::builder().user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)").build().unwrap();
    let vod = &hub::clip_vod::find_vods("julkarr").await.unwrap()[0];
    let url = format!("https://kick.com/api/v2/channels/{}/messages?start_time={}", vod.channel_id, hub::clip_vod::iso(vod.start + 600.0));
    let raw: serde_json::Value = http.get(&url).send().await.unwrap().json().await.unwrap();
    let (messages, _) = hub::clip_vod::parse_chat_page(&raw);
    println!("chat del VOD ({url}): {} mensajes", messages.len());
    assert!(!messages.is_empty(), "{raw:.300}");
    let slug = live_kick_channel().await;
    let info: serde_json::Value = http.get(format!("https://kick.com/api/v2/channels/{slug}")).send().await.unwrap().json().await.unwrap();
    let playback = info["playback_url"].as_str().unwrap();
    let master = http.get(playback).send().await.unwrap().text().await.unwrap();
    let variants = hub::clip_sources::parse_master(&master, playback);
    println!("en vivo {slug}: {} calidades", variants.len());
    assert!(!variants.is_empty());
}

/// La API oficial de Kick sin cuenta: tiene que contestar «no autorizado», no «bloqueado».
#[tokio::test]
#[ignore]
async fn kick_api_oficial() {
    let http = reqwest::Client::new();
    let users = http.get("https://api.kick.com/public/v1/users").bearer_auth("x").send().await.unwrap();
    let token = http.post("https://id.kick.com/oauth/token").header("Content-Type", "application/x-www-form-urlencoded").body("grant_type=refresh_token&refresh_token=x&client_id=x&client_secret=x").send().await.unwrap();
    let (a, b) = (users.status(), token.status());
    println!("api {a} {:.120} | token {b} {:.120}", users.text().await.unwrap(), token.text().await.unwrap());
    assert!(a.as_u16() == 401 && b.is_client_error() && b.as_u16() != 403);
}

/// Los sockets de alertas abren (sin token válido, después rechazan la sesión).
#[tokio::test]
#[ignore]
async fn sockets_de_alertas() {
    for url in ["wss://astro.streamelements.com/", "wss://sockets.streamlabs.com/socket.io/?EIO=3&transport=websocket&token=x"] {
        let result = tokio_tungstenite::connect_async(url).await;
        println!("{url} -> {:?}", result.as_ref().map(|(_, r)| r.status()).map_err(|e| e.to_string()));
        assert!(result.is_ok());
    }
}

/// Instala whisper.cpp en una carpeta de prueba y pasa a texto una frase dicha por la voz de Windows.
#[tokio::test]
#[ignore]
async fn whisper_cpp_instala_y_transcribe() {
    let root = std::env::temp_dir().join(format!("hub_whisper_{}", std::process::id()));
    std::env::set_var("HUB_DATA_DIR", root.join("datos"));
    std::fs::create_dir_all(root.join("datos")).unwrap();
    let dir = root.join("motor");
    hub::whisper::install_engine(&dir, "small", |_| {}).await.expect("instalar");
    assert_eq!(hub::whisper::engine_dir(), Some(dir.clone()));
    let wav = root.join("frase.wav");
    hub::tts_sapi::save_to_file("", "Hola chat, bienvenidos al directo de hoy.", 100, 0, &wav).unwrap();
    let audio = root.join("frase.f32");
    let done = std::process::Command::new("ffmpeg").args(["-y", "-v", "error", "-i"]).arg(&wav).args(["-ac", "1", "-ar", "16000", "-f", "f32le"]).arg(&audio).status().unwrap();
    assert!(done.success());
    let heard = hub::whisper::Whisper::default().transcribe(&audio, "small", "es", true).await.expect("transcribir");
    println!("{heard:?}");
    assert!(heard.text.to_lowercase().contains("bienvenidos"), "{}", heard.text);
    assert!(heard.words.len() >= 5 && heard.words.windows(2).all(|w| w[0].s <= w[1].s));
    let _ = std::fs::remove_dir_all(&root);
}

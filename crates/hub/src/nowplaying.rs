//! Ahora suena: lee lo que se reproduce en Windows y decide cuándo se ve en OBS.
//! Port de `app/media.py` y `app/media_worker.ps1` (acá se le habla directo a Windows).

use crate::events::ChatMessage;
use serde::Serialize;
use serde_json::{json, Value};

const BROWSERS: [&str; 8] = ["chrome", "msedge", "edge", "firefox", "opera", "brave", "vivaldi", "arc"];
const APP_NAMES: [(&str, &str); 14] = [
    ("spotify", "Spotify"),
    ("chrome", "Chrome"),
    ("msedge", "Edge"),
    ("edge", "Edge"),
    ("firefox", "Firefox"),
    ("opera", "Opera"),
    ("brave", "Brave"),
    ("vivaldi", "Vivaldi"),
    ("applemusic", "Apple Music"),
    ("itunes", "iTunes"),
    ("deezer", "Deezer"),
    ("tidal", "Tidal"),
    ("zunemusic", "Reproductor multimedia"),
    ("foobar", "foobar2000"),
];

pub fn default_settings() -> Value {
    json!({
        "enabled": true, "sources": { "spotify": true, "browser": true, "other": true },
        "skip_no_artist": true, "videoshare": true, "mode": "change", "seconds": 10,
        "commands": "!cancion, !song, !tema", "cooldown": 15, "style": "paper",
        "position": "bottom-left", "show_cover": true, "show_progress": true
    })
}

/// Una sesión multimedia de Windows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Session {
    pub key: String,
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub status: String,
    pub position: f64,
    pub duration: f64,
    /// Cuándo informó la posición (segundos desde 1970).
    pub updated: f64,
    pub current: bool,
    pub thumb: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Track {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app: String,
    pub status: String,
    pub position: f64,
    pub duration: f64,
    pub thumb: String,
}

pub fn app_kind(app: &str) -> &'static str {
    let low = app.to_lowercase();
    if low.contains("spotify") {
        "spotify"
    } else if BROWSERS.iter().any(|b| low.contains(b)) {
        "browser"
    } else {
        "other"
    }
}

pub fn app_name(app: &str) -> String {
    let low = app.to_lowercase();
    if low.contains("vlc") {
        return "VLC".into();
    }
    if let Some((_, name)) = APP_NAMES.iter().find(|(key, _)| low.contains(key)) {
        return (*name).to_string();
    }
    let base = app.rsplit('!').next().unwrap_or("").rsplit('\\').next().unwrap_or("");
    let base = if base.to_lowercase().ends_with(".exe") { &base[..base.len() - 4] } else { base };
    if base.is_empty() { "Reproductor".into() } else { base.to_string() }
}

pub fn status_name(status: &str) -> String {
    match status {
        "Playing" => "sonando".into(),
        "Paused" => "en pausa".into(),
        "Stopped" => "detenido".into(),
        "Changing" => "cambiando".into(),
        "Opened" => "abierto".into(),
        "Closed" => "cerrado".into(),
        other => other.to_lowercase(),
    }
}

/// La sesión a mostrar: la que suena, entre las fuentes permitidas.
pub fn pick_session<'a>(sessions: &'a [Session], settings: &Value) -> Option<&'a Session> {
    let skip_no_artist = settings["skip_no_artist"].as_bool().unwrap_or(true);
    let mut playing: Vec<&Session> = sessions
        .iter()
        .filter(|s| settings["sources"][app_kind(&s.app)].as_bool().unwrap_or(true))
        .filter(|s| !s.title.trim().is_empty())
        .filter(|s| !skip_no_artist || !s.artist.trim().is_empty())
        .filter(|s| s.status == "Playing")
        .collect();
    playing.sort_by_key(|s| (!s.current, app_kind(&s.app) != "spotify"));
    playing.first().copied()
}

pub struct NowPlaying {
    pub settings: Value,
    pub sessions: Vec<Session>,
    pub track: Option<Track>,
    pub visible: bool,
    /// Lo que pidió el chat en VideoShare: tiene prioridad sobre Windows.
    request: Option<Track>,
    hide_at: Option<f64>,
    last_command: f64,
    last_sent: Option<String>,
    sent_position: Option<(f64, f64)>,
    logs: Vec<String>,
    outgoing: Option<Value>,
}

impl NowPlaying {
    pub fn new(settings: Value) -> Self {
        NowPlaying {
            settings,
            sessions: Vec::new(),
            track: None,
            visible: false,
            request: None,
            hide_at: None,
            last_command: f64::NEG_INFINITY,
            last_sent: None,
            sent_position: None,
            logs: Vec::new(),
            outgoing: None,
        }
    }

    pub fn enabled(&self) -> bool {
        self.settings["enabled"].as_bool().unwrap_or(true)
    }

    fn mode(&self) -> &str {
        self.settings["mode"].as_str().unwrap_or("change")
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    /// El estado para el overlay, si cambió algo que se ve.
    pub fn take_outgoing(&mut self) -> Option<Value> {
        self.outgoing.take()
    }

    pub fn set_sessions(&mut self, sessions: Vec<Session>, now: f64) {
        self.sessions = sessions;
        self.update(now);
    }

    pub fn set_request(&mut self, request: Option<Track>, now: f64) {
        if self.request == request {
            return;
        }
        self.request = request;
        self.update(now);
    }

    /// Cambiaron los ajustes: aplica el modo y vuelve a mandar el estado.
    pub fn set_settings(&mut self, settings: Value, now: f64) {
        let mode_changed = settings["mode"] != self.settings["mode"];
        let switched_off = self.enabled() && !settings["enabled"].as_bool().unwrap_or(true);
        self.settings = settings;
        self.last_sent = None;
        self.update(now);
        if switched_off {
            self.hide(now);
        } else if mode_changed {
            if self.mode() == "always" {
                self.show(now);
            } else {
                self.hide(now);
            }
        }
    }

    fn current_track(&self, now: f64) -> Option<Track> {
        if self.settings["videoshare"].as_bool().unwrap_or(true) {
            if let Some(request) = &self.request {
                return Some(request.clone());
            }
        }
        let s = pick_session(&self.sessions, &self.settings)?;
        let mut position = s.position;
        if s.status == "Playing" && s.updated > 0.0 {
            position += (now - s.updated).max(0.0);
        }
        if s.duration > 0.0 {
            position = position.min(s.duration);
        }
        Some(Track {
            key: s.key.clone(),
            title: s.title.clone(),
            artist: s.artist.clone(),
            album: s.album.clone(),
            app: app_name(&s.app),
            status: s.status.clone(),
            position: (position * 10.0).round() / 10.0,
            duration: s.duration,
            thumb: s.thumb.clone(),
        })
    }

    pub fn update(&mut self, now: f64) {
        let track = if self.enabled() { self.current_track(now) } else { None };
        let changed = track.as_ref().map(|t| &t.key) != self.track.as_ref().map(|t| &t.key);
        self.track = track;
        if changed {
            if let Some(t) = &self.track {
                self.logs.push(format!("○ Suena: {} — {} ({})", t.title, t.artist, t.app));
                if self.mode() == "change" {
                    self.show(now);
                    return;
                }
            }
        }
        if self.mode() == "always" {
            self.visible = self.track.is_some();
        } else if self.track.is_none() && self.visible {
            self.visible = false;
            self.hide_at = None;
        }
        self.send(false, now);
    }

    /// Muestra el overlay unos segundos (o fijo, en modo «always»).
    pub fn show(&mut self, now: f64) -> bool {
        if self.track.is_none() {
            self.send(false, now);
            return false;
        }
        self.visible = true;
        if self.mode() != "always" {
            let seconds = self.settings["seconds"].as_i64().unwrap_or(10).max(2);
            self.hide_at = Some(now + seconds as f64);
        }
        self.send(true, now);
        true
    }

    pub fn hide(&mut self, now: f64) {
        self.hide_at = None;
        if self.mode() == "always" && self.track.is_some() {
            return;
        }
        self.visible = false;
        self.send(false, now);
    }

    /// Una vez por segundo: se oculta cuando se cumple el tiempo.
    pub fn tick(&mut self, now: f64) {
        if self.hide_at.is_some_and(|at| now >= at) {
            self.hide(now);
        }
    }

    pub fn handle_chat(&mut self, message: &ChatMessage, now: f64) {
        if !self.enabled() {
            return;
        }
        let text = message.message.trim().to_lowercase();
        let Some(word) = text.split_whitespace().next() else { return };
        let commands = self.settings["commands"].as_str().unwrap_or("").to_lowercase();
        if !commands.split(',').any(|c| c.trim() == word) {
            return;
        }
        let cooldown = self.settings["cooldown"].as_i64().unwrap_or(15) as f64;
        if now - self.last_command < cooldown && !crate::tts::is_mod(&message.badges) {
            return;
        }
        self.last_command = now;
        if self.track.is_some() {
            self.logs.push(format!("○ @{} pidió {word}", message.username));
            self.show(now);
        } else {
            self.logs.push(format!("△ @{} pidió {word}, pero no suena nada", message.username));
        }
    }

    pub fn state(&self, now: f64) -> Value {
        let s = &self.settings;
        json!({
            "track": self.track,
            "visible": self.visible && self.track.is_some(),
            "style": if s["style"] == "lacquer" { "lacquer" } else { "paper" },
            "position": s["position"].as_str().unwrap_or("bottom-left"),
            "cover": s["show_cover"].as_bool().unwrap_or(true),
            "progress": s["show_progress"].as_bool().unwrap_or(true),
            "sent": (now * 1000.0).round(),
        })
    }

    /// Solo se manda si cambia algo que se ve (el progreso lo calcula el overlay).
    fn send(&mut self, force: bool, now: f64) {
        let state = self.state(now);
        let track = self.track.as_ref();
        let playing = track.is_some_and(|t| t.status == "Playing");
        let position = track.map_or(0.0, |t| t.position);
        let signature = json!([
            track.map(|t| (&t.key, &t.status, &t.title, &t.artist, !t.thumb.is_empty())),
            state["visible"], state["style"], state["position"], state["cover"], state["progress"],
            if playing { None } else { Some((position / 4.0).round()) },
        ])
        .to_string();
        let seeked = playing && self.sent_position.is_some_and(|(sent, at)| (sent + (now - at) - position).abs() > 4.0);
        if !force && !seeked && self.last_sent.as_deref() == Some(&signature) {
            return;
        }
        self.last_sent = Some(signature);
        self.sent_position = track.map(|_| (position, now));
        self.outgoing = Some(state);
    }
}

/// Hilo que le pregunta a Windows qué suena; llama a `emit` solo cuando cambia algo.
#[cfg(windows)]
pub fn watch(enabled: std::sync::Arc<std::sync::atomic::AtomicBool>, emit: impl Fn(Vec<Session>) + Send + 'static) {
    use std::sync::atomic::Ordering;
    let spawned = std::thread::Builder::new().name("ahora-suena".into()).spawn(move || {
        // Si no se puede iniciar COM, el pedido a Windows falla y queda en el registro
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let mut reader = windows_media::Reader::default();
        let mut last = String::new();
        loop {
            let sessions = if enabled.load(Ordering::Relaxed) { reader.read() } else { Vec::new() };
            let signature: Vec<String> = sessions
                .iter()
                .map(|s| format!("{}|{}|{}|{}|{}|{}", s.key, s.status, s.position, s.duration, s.current, !s.thumb.is_empty()))
                .collect();
            let signature = signature.join(";");
            if signature != last {
                last = signature;
                emit(sessions);
            }
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("no se pudo leer lo que suena en Windows: {e}");
    }
}

#[cfg(windows)]
mod windows_media {
    use super::Session;
    use base64::Engine as _;
    use std::collections::HashMap;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as MediaSession, GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};

    const MAX_THUMB: u32 = 600 * 1024;
    const MAX_THUMBS: usize = 30;
    const THUMB_TRIES: u8 = 8;
    /// Diferencia entre el reloj de Windows (1601) y el de Unix (1970), en segundos.
    const WINDOWS_EPOCH: f64 = 11_644_473_600.0;
    const TICKS: f64 = 10_000_000.0;

    #[derive(Default)]
    pub struct Reader {
        manager: Option<Manager>,
        /// La tapa de cada tema y cuántas veces se pidió: algunos programas la publican un rato después.
        thumbs: HashMap<String, (String, u8)>,
    }

    impl Reader {
        pub fn read(&mut self) -> Vec<Session> {
            match self.sessions() {
                Ok(sessions) => sessions,
                Err(e) => {
                    tracing::debug!("no se pudo leer lo que suena: {e}");
                    self.manager = None;
                    Vec::new()
                }
            }
        }

        fn sessions(&mut self) -> windows::core::Result<Vec<Session>> {
            if self.manager.is_none() {
                self.manager = Some(Manager::RequestAsync()?.join()?);
            }
            let Some(manager) = self.manager.clone() else { return Ok(Vec::new()) };
            let current = manager.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()).map(|id| id.to_string()).unwrap_or_default();
            let mut sessions = Vec::new();
            for session in manager.GetSessions()? {
                // Una sesión que se está cerrando no tiene que frenar a las demás
                if let Ok(item) = self.session(&session, &current) {
                    sessions.push(item);
                }
            }
            Ok(sessions)
        }

        fn session(&mut self, session: &MediaSession, current: &str) -> windows::core::Result<Session> {
            let app = session.SourceAppUserModelId()?.to_string();
            let props = session.TryGetMediaPropertiesAsync()?.join()?;
            let timeline = session.GetTimelineProperties()?;
            let (title, artist) = (props.Title()?.to_string(), props.Artist()?.to_string());
            let key = format!("{app}|{title}|{artist}");
            let tries = self.thumbs.get(&key).map_or(0, |(thumb, tries)| if thumb.is_empty() { *tries } else { THUMB_TRIES });
            if tries < THUMB_TRIES {
                if self.thumbs.len() >= MAX_THUMBS {
                    self.thumbs.clear();
                }
                let thumb = props.Thumbnail().ok().and_then(|t| read_thumb(&t).ok()).unwrap_or_default();
                self.thumbs.insert(key.clone(), (thumb, tries + 1));
            }
            let status = match session.GetPlaybackInfo()?.PlaybackStatus()? {
                Status::Playing => "Playing",
                Status::Paused => "Paused",
                Status::Stopped => "Stopped",
                Status::Changing => "Changing",
                Status::Opened => "Opened",
                _ => "Closed",
            };
            Ok(Session {
                thumb: self.thumbs.get(&key).map(|(thumb, _)| thumb.clone()).unwrap_or_default(),
                current: app == current,
                album: props.AlbumTitle()?.to_string(),
                status: status.to_string(),
                position: (timeline.Position()?.Duration as f64 / TICKS).floor(),
                duration: (timeline.EndTime()?.Duration as f64 / TICKS).floor(),
                updated: timeline.LastUpdatedTime()?.UniversalTime as f64 / TICKS - WINDOWS_EPOCH,
                key,
                app,
                title,
                artist,
            })
        }
    }

    fn read_thumb(reference: &IRandomAccessStreamReference) -> windows::core::Result<String> {
        let stream = reference.OpenReadAsync()?.join()?;
        let size = stream.Size()? as u32;
        if !(8..=MAX_THUMB).contains(&size) {
            return Ok(String::new());
        }
        let reader = DataReader::CreateDataReader(&stream)?;
        reader.LoadAsync(size)?.join()?;
        let mut bytes = vec![0u8; size as usize];
        reader.ReadBytes(&mut bytes)?;
        let kind = if bytes.starts_with(&[0x89, 0x50]) { "image/png" } else { "image/jpeg" };
        Ok(format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Platform;

    fn session(app: &str, title: &str, artist: &str, status: &str) -> Session {
        Session { key: format!("{app}|{title}"), app: app.into(), title: title.into(), artist: artist.into(), status: status.into(), ..Default::default() }
    }

    fn engine() -> NowPlaying {
        NowPlaying::new(default_settings())
    }

    #[test]
    fn reconoce_los_reproductores() {
        assert_eq!(app_kind("Spotify.exe"), "spotify");
        assert_eq!(app_kind("MSEdge"), "browser");
        assert_eq!(app_kind("vlc.exe"), "other");
        assert_eq!(app_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "Spotify");
        assert_eq!(app_name("C:\\Apps\\Reproductor.exe"), "Reproductor");
        assert_eq!(app_name(""), "Reproductor");
    }

    #[test]
    fn elige_lo_que_suena_y_prefiere_spotify() {
        let sessions = vec![session("chrome", "Video", "Canal", "Playing"), session("spotify", "Tema", "Banda", "Playing"), session("vlc", "Pausado", "Otro", "Paused")];
        assert_eq!(pick_session(&sessions, &default_settings()).unwrap().title, "Tema");
        let mut settings = default_settings();
        settings["sources"]["spotify"] = json!(false);
        assert_eq!(pick_session(&sessions, &settings).unwrap().title, "Video");
    }

    #[test]
    fn ignora_lo_que_no_tiene_artista() {
        let sessions = vec![session("chrome", "Directo de Kick", "", "Playing")];
        assert!(pick_session(&sessions, &default_settings()).is_none());
        let mut settings = default_settings();
        settings["skip_no_artist"] = json!(false);
        assert!(pick_session(&sessions, &settings).is_some());
    }

    #[test]
    fn al_cambiar_de_tema_aparece_y_se_oculta_solo() {
        let mut e = engine();
        e.set_sessions(vec![session("spotify", "Tema", "Banda", "Playing")], 100.0);
        assert!(e.visible);
        assert_eq!(e.take_outgoing().unwrap()["visible"], true);
        e.tick(105.0);
        assert!(e.visible);
        e.tick(110.0);
        assert!(!e.visible);
        assert_eq!(e.take_outgoing().unwrap()["visible"], false);
    }

    #[test]
    fn en_modo_fijo_queda_visible() {
        let mut e = engine();
        e.settings["mode"] = json!("always");
        e.set_sessions(vec![session("spotify", "Tema", "Banda", "Playing")], 0.0);
        assert!(e.visible);
        e.hide(1.0);
        assert!(e.visible);
        e.set_sessions(vec![], 2.0);
        assert!(!e.visible);
    }

    #[test]
    fn el_comando_respeta_el_cooldown_salvo_para_mods() {
        let mut e = engine();
        e.settings["mode"] = json!("command");
        e.set_sessions(vec![session("spotify", "Tema", "Banda", "Playing")], 0.0);
        assert!(!e.visible);
        let viewer = ChatMessage::plain(Platform::Kick, "ana".into(), "#fff".into(), "!CANCION ya".into(), vec![]);
        e.handle_chat(&viewer, 100.0);
        assert!(e.visible);
        e.hide(101.0);
        e.handle_chat(&viewer, 102.0);
        assert!(!e.visible);
        let moderator = ChatMessage { badges: vec![json!({ "type": "moderator" })], ..viewer };
        e.handle_chat(&moderator, 103.0);
        assert!(e.visible);
    }

    #[test]
    fn no_repite_el_estado_si_no_cambio_nada() {
        let mut e = engine();
        e.settings["mode"] = json!("command");
        let list = vec![session("spotify", "Tema", "Banda", "Playing")];
        e.set_sessions(list.clone(), 0.0);
        assert!(e.take_outgoing().is_some());
        e.set_sessions(list, 1.0);
        assert!(e.take_outgoing().is_none());
    }

    #[test]
    fn lo_pedido_en_videoshare_tiene_prioridad() {
        let mut e = engine();
        e.set_sessions(vec![session("spotify", "Tema", "Banda", "Playing")], 0.0);
        let request = Track { key: "videoshare|1".into(), title: "Video".into(), artist: "Pedido por @ana".into(), album: "".into(), app: "VideoShare".into(), status: "Playing".into(), position: 0.0, duration: 0.0, thumb: "".into() };
        e.set_request(Some(request), 1.0);
        assert_eq!(e.track.as_ref().unwrap().app, "VideoShare");
    }
}

//! Kick Plays: cada comando del chat se convierte en una tecla para el juego. Port de `app/kickplays.py`.
//!
//! Seguridad: las teclas solo se mandan si la ventana activa es la del juego (nunca a un navegador).

use crate::events::ChatMessage;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

pub const BROWSERS: [&str; 9] = ["chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "opera_gx.exe", "brave.exe", "vivaldi.exe", "iexplore.exe", "arc.exe"];
const WARN_EVERY: f64 = 10.0;

/// Scancode de una tecla y si es extendida.
pub fn key_code(name: &str) -> Option<(u16, bool)> {
    const ROWS: [(&str, u16); 3] = [("QWERTYUIOP", 0x10), ("ASDFGHJKL", 0x1E), ("ZXCVBNM", 0x2C)];
    if let [letter] = name.as_bytes() {
        for (row, first) in ROWS {
            if let Some(i) = row.bytes().position(|b| b == *letter) {
                return Some((first + i as u16, false));
            }
        }
        if letter.is_ascii_digit() {
            return Some((if *letter == b'0' { 0x0B } else { 0x02 + (*letter - b'1') as u16 }, false));
        }
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u16>().ok()) {
        return match n {
            1..=10 => Some((0x3A + n, false)),
            11 | 12 => Some((0x57 + n - 11, false)),
            _ => None,
        };
    }
    let code = match name {
        "SPACE" => (0x39, false),
        "ENTER" => (0x1C, false),
        "ESC" => (0x01, false),
        "TAB" => (0x0F, false),
        "BACKSPACE" => (0x0E, false),
        "SHIFT" => (0x2A, false),
        "RSHIFT" => (0x36, false),
        "CTRL" => (0x1D, false),
        "RCTRL" => (0x1D, true),
        "ALT" => (0x38, false),
        "UP" => (0x48, true),
        "DOWN" => (0x50, true),
        "LEFT" => (0x4B, true),
        "RIGHT" => (0x4D, true),
        "INSERT" => (0x52, true),
        "DELETE" => (0x53, true),
        "HOME" => (0x47, true),
        "END" => (0x4F, true),
        "PAGEUP" => (0x49, true),
        "PAGEDOWN" => (0x51, true),
        "NUM0" => (0x52, false),
        "NUM1" => (0x4F, false),
        "NUM2" => (0x50, false),
        "NUM3" => (0x51, false),
        "NUM4" => (0x4B, false),
        "NUM5" => (0x4C, false),
        "NUM6" => (0x4D, false),
        "NUM7" => (0x47, false),
        "NUM8" => (0x48, false),
        "NUM9" => (0x49, false),
        _ => return None,
    };
    Some(code)
}

/// «Shift+W» -> [SHIFT, W]. Error si alguna tecla no existe.
pub fn parse_keys(text: &str) -> Result<Vec<String>, String> {
    let mut keys = Vec::new();
    for part in text.split('+') {
        let name = part.trim().to_uppercase();
        if name.is_empty() {
            continue;
        }
        let name = match name.as_str() {
            "ESPACIO" => "SPACE",
            "INTRO" | "RETURN" => "ENTER",
            "ESCAPE" => "ESC",
            "ARRIBA" => "UP",
            "ABAJO" => "DOWN",
            "IZQUIERDA" => "LEFT",
            "DERECHA" => "RIGHT",
            "CONTROL" | "LCTRL" => "CTRL",
            "LSHIFT" => "SHIFT",
            "LALT" => "ALT",
            "DEL" => "DELETE",
            other => other,
        }
        .to_string();
        if key_code(&name).is_none() {
            return Err(format!("Tecla desconocida: {}", part.trim()));
        }
        keys.push(name);
    }
    if keys.is_empty() {
        return Err("Falta la tecla".to_string());
    }
    Ok(keys)
}

pub const PRESET_NAMES: [&str; 3] = ["GTA San Andreas (a pie)", "Emulador (mGBA / GBA)", "Genérico (WASD)"];

/// Comandos de un preset: comando del chat, teclas y duración en ms.
pub fn preset(name: &str) -> Value {
    let items: &[(&str, &str, u32)] = match name {
        "Emulador (mGBA / GBA)" => &[
            ("arriba", "UP", 180),
            ("abajo", "DOWN", 180),
            ("izquierda", "LEFT", 180),
            ("derecha", "RIGHT", 180),
            ("a", "X", 120),
            ("b", "Z", 120),
            ("l", "A", 120),
            ("r", "S", 120),
            ("start", "ENTER", 120),
            ("select", "BACKSPACE", 120),
        ],
        "Genérico (WASD)" => &[("w", "W", 500), ("a", "A", 500), ("s", "S", 500), ("d", "D", 500), ("saltar", "SPACE", 150), ("usar", "E", 150)],
        _ => &[
            ("adelante", "W", 700),
            ("atras", "S", 700),
            ("izquierda", "A", 500),
            ("derecha", "D", 500),
            ("correr", "W+SPACE", 1200),
            ("saltar", "SHIFT", 150),
            ("agacharse", "C", 150),
            ("auto", "F", 150),
            ("arma", "E", 100),
        ],
    };
    Value::Array(items.iter().map(|(command, keys, hold)| json!({ "command": command, "keys": keys, "hold_ms": hold })).collect())
}

pub fn default_settings() -> Value {
    json!({
        "enabled": false, "mode": "anarchy", "window_title": "", "window_process": "", "prefix": "",
        "user_cooldown": 2, "max_per_second": 4, "vote_seconds": 5,
        "platforms": { "kick": true, "tiktok": true, "twitch": true, "youtube": true },
        "preset": PRESET_NAMES[0], "commands": null
    })
}

/// El teclado y la ventana activa. En los tests se reemplaza.
pub trait Keyboard: Send + Sync {
    fn key(&self, name: &str, down: bool);
    fn foreground_title(&self) -> String;
    fn foreground_process(&self) -> String;
}

/// Qué teclas están apretadas y cuándo se sueltan (varios comandos pueden compartir una tecla).
#[derive(Default)]
struct Held {
    counts: HashMap<String, u32>,
    releases: Vec<(std::time::Instant, Vec<String>)>,
}

impl Held {
    fn press(&mut self, keyboard: &dyn Keyboard, keys: Vec<String>, hold: Duration) {
        for key in &keys {
            let count = self.counts.entry(key.clone()).or_default();
            if *count == 0 {
                keyboard.key(key, true);
            }
            *count += 1;
        }
        self.releases.push((std::time::Instant::now() + hold, keys));
    }

    fn release_due(&mut self, keyboard: &dyn Keyboard) {
        let now = std::time::Instant::now();
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.releases).into_iter().partition(|(at, _)| *at <= now);
        self.releases = later;
        for key in due.iter().flat_map(|(_, keys)| keys.iter().rev()) {
            match self.counts.get_mut(key) {
                Some(count) if *count > 1 => *count -= 1,
                _ => {
                    self.counts.remove(key);
                    keyboard.key(key, false);
                }
            }
        }
    }

    fn release_all(&mut self, keyboard: &dyn Keyboard) {
        self.counts.drain().for_each(|(key, _)| keyboard.key(&key, false));
        self.releases.clear();
    }

    fn next_wait(&self) -> Duration {
        let now = std::time::Instant::now();
        self.releases.iter().map(|(at, _)| at.saturating_duration_since(now)).min().unwrap_or(Duration::from_secs(3600))
    }
}

enum KeyOrder {
    Press(Vec<String>, Duration),
    ReleaseAll,
    /// Suelta todo y avisa cuando terminó (al cerrar la app).
    ReleaseAllNow(Sender<()>),
}

/// Hilo que aprieta y suelta las teclas a tiempo, sin depender de la interfaz.
fn key_worker(keyboard: Arc<dyn Keyboard>) -> Sender<KeyOrder> {
    let (orders, inbox) = channel();
    let spawned = std::thread::Builder::new().name("kick-plays".into()).spawn(move || {
        let mut held = Held::default();
        loop {
            match inbox.recv_timeout(held.next_wait()) {
                Ok(KeyOrder::Press(keys, hold)) => held.press(keyboard.as_ref(), keys, hold),
                Ok(KeyOrder::ReleaseAll) => held.release_all(keyboard.as_ref()),
                Ok(KeyOrder::ReleaseAllNow(done)) => {
                    held.release_all(keyboard.as_ref());
                    let _ = done.send(());
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    held.release_all(keyboard.as_ref());
                    return;
                }
            }
            held.release_due(keyboard.as_ref());
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("Kick Plays no pudo arrancar su hilo de teclas: {e}");
    }
    orders
}

pub struct KickPlays {
    pub settings: Value,
    pub keyboard: Arc<dyn Keyboard>,
    orders: Sender<KeyOrder>,
    last_by_user: HashMap<String, f64>,
    recent: Vec<f64>,
    votes: HashMap<String, HashSet<String>>,
    pub vote_left: i64,
    voting: bool,
    warned_at: f64,
    logs: Vec<String>,
    executed: Vec<Value>,
    state_dirty: bool,
}

impl KickPlays {
    pub fn new(settings: Value, keyboard: Arc<dyn Keyboard>) -> Self {
        let orders = key_worker(keyboard.clone());
        let mut engine = KickPlays { settings, keyboard, orders, last_by_user: HashMap::new(), recent: Vec::new(), votes: HashMap::new(), vote_left: 0, voting: false, warned_at: f64::NEG_INFINITY, logs: Vec::new(), executed: Vec::new(), state_dirty: true };
        if engine.enabled() && engine.mode() == "democracy" {
            engine.restart_vote();
        }
        engine
    }

    pub fn enabled(&self) -> bool {
        self.settings["enabled"].as_bool().unwrap_or(false)
    }

    pub fn mode(&self) -> &str {
        self.settings["mode"].as_str().unwrap_or("anarchy")
    }

    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    /// Los comandos ejecutados desde la última vez.
    pub fn take_executed(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.executed)
    }

    /// Suelta ya las teclas apretadas y espera a que el hilo de teclas lo haga. Para antes de cerrar la app:
    /// si el proceso termina con una tecla abajo, el juego la sigue viendo apretada.
    pub fn release_now(&self) -> bool {
        let (done, wait) = channel();
        self.orders.send(KeyOrder::ReleaseAllNow(done)).is_ok() && wait.recv_timeout(Duration::from_millis(500)).is_ok()
    }

    pub fn take_state_dirty(&mut self) -> bool {
        std::mem::take(&mut self.state_dirty)
    }

    /// Cambiaron los ajustes: aplica si se prendió, se apagó o cambió el modo.
    pub fn set_settings(&mut self, settings: Value) {
        let (was_on, old_mode) = (self.enabled(), self.mode().to_string());
        self.settings = settings;
        self.state_dirty = true;
        if was_on != self.enabled() {
            if self.enabled() {
                if self.mode() == "democracy" {
                    self.restart_vote();
                }
            } else {
                let _ = self.orders.send(KeyOrder::ReleaseAll);
                self.voting = false;
                self.votes.clear();
            }
            self.logs.push(if self.enabled() { "○ Kick Plays activado." } else { "○ Kick Plays apagado." }.to_string());
        } else if old_mode != self.mode() {
            self.votes.clear();
            if self.enabled() && self.mode() == "democracy" {
                self.restart_vote();
            } else {
                self.voting = false;
                self.vote_left = 0;
            }
        }
    }

    fn command(&self, name: &str) -> Option<Value> {
        self.settings["commands"].as_array()?.iter().find(|c| c["command"].as_str().is_some_and(|n| !n.trim().is_empty() && n.trim().to_lowercase() == name)).cloned()
    }

    pub fn handle_chat(&mut self, message: &ChatMessage, now: f64) {
        let platform = message.platform.key();
        if !self.enabled() || !self.settings["platforms"][platform].as_bool().unwrap_or(true) {
            return;
        }
        let mut text = message.message.trim().to_lowercase();
        let prefix = self.settings["prefix"].as_str().unwrap_or("").trim().to_lowercase();
        if !prefix.is_empty() {
            let Some(rest) = text.strip_prefix(&prefix) else { return };
            text = rest.trim().to_string();
        }
        let Some(command) = self.command(&text) else { return };
        let user = if message.username.is_empty() { "?" } else { &message.username };
        let voter = format!("{platform}:{}", user.to_lowercase());
        if self.mode() == "democracy" {
            self.votes.values_mut().for_each(|voters| {
                voters.remove(&voter);
            });
            self.votes.entry(text).or_default().insert(voter);
            self.state_dirty = true;
            return;
        }
        let cooldown = self.settings["user_cooldown"].as_f64().unwrap_or(2.0);
        if now - self.last_by_user.get(&voter).copied().unwrap_or(f64::NEG_INFINITY) < cooldown {
            return;
        }
        let per_second = self.settings["max_per_second"].as_u64().unwrap_or(4).max(1) as usize;
        self.recent.retain(|t| now - t < 1.0);
        if self.recent.len() >= per_second {
            return;
        }
        if self.press(&command, now) {
            self.last_by_user.retain(|_, t| now - *t < cooldown.max(0.0));
            self.last_by_user.insert(voter, now);
            self.recent.push(now);
            self.executed.push(json!({ "user": user, "platform": platform, "command": text, "keys": command["keys"] }));
        }
    }

    fn restart_vote(&mut self) {
        self.votes.clear();
        self.vote_left = self.settings["vote_seconds"].as_i64().unwrap_or(5).max(2);
        self.voting = true;
        self.state_dirty = true;
    }

    /// Los votos actuales, de mayor a menor.
    pub fn tally(&self) -> Vec<(String, usize)> {
        let mut rows: Vec<(String, usize)> = self.votes.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.clone(), v.len())).collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        rows
    }

    /// Una vez por segundo: la cuenta regresiva de la votación.
    pub fn tick(&mut self, now: f64) {
        if !self.voting {
            return;
        }
        self.vote_left -= 1;
        self.state_dirty = true;
        if self.vote_left > 0 {
            return;
        }
        if let Some((winner, votes)) = self.tally().into_iter().next() {
            if let Some(command) = self.command(&winner) {
                if self.press(&command, now) {
                    self.executed.push(json!({ "user": "Democracia", "platform": "", "command": winner, "keys": command["keys"], "votes": votes }));
                }
            }
        }
        self.restart_vote();
    }

    /// La ventana activa es la del juego: por título y, si se detectó, por su ejecutable.
    pub fn window_ok(&self) -> bool {
        let target = self.settings["window_title"].as_str().unwrap_or("").trim().to_lowercase();
        if target.is_empty() || !self.keyboard.foreground_title().to_lowercase().contains(&target) {
            return false;
        }
        let process = self.keyboard.foreground_process();
        if BROWSERS.contains(&process.as_str()) {
            return false;
        }
        let expected = self.settings["window_process"].as_str().unwrap_or("").trim().to_lowercase();
        expected.is_empty() || process == expected
    }

    fn press(&mut self, command: &Value, now: f64) -> bool {
        let keys = match parse_keys(command["keys"].as_str().unwrap_or("")) {
            Ok(keys) => keys,
            Err(e) => {
                self.logs.push(format!("△ Comando «{}»: {e}", command["command"].as_str().unwrap_or("")));
                return false;
            }
        };
        if !self.window_ok() {
            if now - self.warned_at > WARN_EVERY {
                self.warned_at = now;
                let target = self.settings["window_title"].as_str().filter(|t| !t.is_empty()).unwrap_or("(sin configurar)");
                self.logs.push(format!("△ No se mandó: la ventana activa no es la del juego ({target})."));
            }
            return false;
        }
        let hold = command["hold_ms"].as_u64().unwrap_or(150).clamp(30, 5000);
        self.orders.send(KeyOrder::Press(keys, Duration::from_millis(hold))).is_ok()
    }

    pub fn overlay_state(&self) -> Value {
        let votes: serde_json::Map<String, Value> = self.tally().into_iter().map(|(k, n)| (k, json!(n))).collect();
        json!({ "enabled": self.enabled(), "mode": self.mode(), "votes": votes, "left": if self.voting { self.vote_left } else { 0 } })
    }
}

/// El teclado de verdad, con SendInput.
#[cfg(windows)]
pub struct WindowsKeyboard;

#[cfg(windows)]
impl Keyboard for WindowsKeyboard {
    fn key(&self, name: &str, down: bool) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, VIRTUAL_KEY};
        let Some((scan, extended)) = key_code(name) else { return };
        let mut flags = KEYEVENTF_SCANCODE;
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
        // SAFETY: `input` es una entrada de teclado válida y el tamaño es el de la estructura
        unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    }

    fn foreground_title(&self) -> String {
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
        let mut buffer = [0u16; 512];
        // SAFETY: el búfer vive durante la llamada y se pasa con su largo
        let length = unsafe { GetWindowTextW(GetForegroundWindow(), &mut buffer) };
        String::from_utf16_lossy(&buffer[..length.max(0) as usize])
    }

    fn foreground_process(&self) -> String {
        use windows::core::PWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        let mut pid = 0u32;
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        // SAFETY: los punteros apuntan a variables locales válidas y el proceso se cierra al terminar
        let path = unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
            let done = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut size);
            let _ = CloseHandle(handle);
            if done.is_err() {
                return String::new();
            }
            String::from_utf16_lossy(&buffer[..size as usize])
        };
        path.rsplit('\\').next().unwrap_or("").to_lowercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Platform;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeKeyboard {
        pressed: Mutex<Vec<(String, bool)>>,
        title: Mutex<String>,
        process: Mutex<String>,
    }

    impl Keyboard for FakeKeyboard {
        fn key(&self, name: &str, down: bool) {
            self.pressed.lock().unwrap().push((name.to_string(), down));
        }
        fn foreground_title(&self) -> String {
            self.title.lock().unwrap().clone()
        }
        fn foreground_process(&self) -> String {
            self.process.lock().unwrap().clone()
        }
    }

    fn engine() -> (KickPlays, Arc<FakeKeyboard>) {
        let keyboard = Arc::new(FakeKeyboard::default());
        *keyboard.title.lock().unwrap() = "GTA: San Andreas".to_string();
        *keyboard.process.lock().unwrap() = "gta_sa.exe".to_string();
        let mut settings = default_settings();
        settings["enabled"] = json!(true);
        settings["window_title"] = json!("san andreas");
        settings["commands"] = preset(PRESET_NAMES[0]);
        (KickPlays::new(settings, keyboard.clone()), keyboard)
    }

    fn chat(user: &str, text: &str) -> ChatMessage {
        ChatMessage::plain(Platform::Kick, user.into(), "#fff".into(), text.into(), vec![])
    }

    #[test]
    fn entiende_las_teclas() {
        assert_eq!(parse_keys("Shift+w").unwrap(), vec!["SHIFT", "W"]);
        assert_eq!(parse_keys("espacio").unwrap(), vec!["SPACE"]);
        assert!(parse_keys("HIPER").is_err());
        assert!(parse_keys("").is_err());
        assert_eq!(key_code("W"), Some((0x11, false)));
        assert_eq!(key_code("1"), Some((0x02, false)));
        assert_eq!(key_code("0"), Some((0x0B, false)));
        assert_eq!(key_code("F12"), Some((0x58, false)));
        assert_eq!(key_code("UP"), Some((0x48, true)));
    }

    #[test]
    fn los_presets_usan_teclas_validas() {
        for name in PRESET_NAMES {
            for command in preset(name).as_array().unwrap() {
                assert!(parse_keys(command["keys"].as_str().unwrap()).is_ok());
            }
        }
    }

    #[test]
    fn solo_manda_teclas_al_juego() {
        let (mut e, keyboard) = engine();
        assert!(e.window_ok());
        *keyboard.process.lock().unwrap() = "chrome.exe".to_string();
        assert!(!e.window_ok());
        e.handle_chat(&chat("ana", "adelante"), 0.0);
        assert!(e.take_executed().is_empty());
        *keyboard.process.lock().unwrap() = "gta_sa.exe".to_string();
        *keyboard.title.lock().unwrap() = "OBS".to_string();
        assert!(!e.window_ok());
    }

    #[test]
    fn al_cerrar_suelta_las_teclas_apretadas() {
        let (mut e, keyboard) = engine();
        e.settings["commands"] = json!([{ "command": "w", "keys": "W", "hold_ms": 5000 }]);
        e.handle_chat(&chat("ana", "w"), 0.0);
        assert_eq!(e.take_executed().len(), 1);
        assert!(e.release_now());
        let pressed = keyboard.pressed.lock().unwrap().clone();
        assert_eq!(pressed, vec![("W".to_string(), true), ("W".to_string(), false)]);
    }

    #[test]
    fn la_anarquia_respeta_el_cooldown_y_el_tope() {
        let (mut e, _keyboard) = engine();
        e.handle_chat(&chat("ana", "ADELANTE"), 0.0);
        e.handle_chat(&chat("ana", "atras"), 0.5);
        assert_eq!(e.take_executed().len(), 1);
        e.settings["max_per_second"] = json!(1);
        e.handle_chat(&chat("beto", "atras"), 10.0);
        e.handle_chat(&chat("cami", "atras"), 10.1);
        assert_eq!(e.take_executed().len(), 1);
    }

    #[test]
    fn en_democracia_gana_el_mas_votado() {
        let (mut e, _keyboard) = engine();
        let mut settings = e.settings.clone();
        settings["mode"] = json!("democracy");
        settings["vote_seconds"] = json!(2);
        e.set_settings(settings);
        e.handle_chat(&chat("ana", "atras"), 0.0);
        e.handle_chat(&chat("ana", "adelante"), 0.0);
        e.handle_chat(&chat("beto", "adelante"), 0.0);
        assert_eq!(e.tally(), vec![("adelante".to_string(), 2)]);
        e.tick(1.0);
        assert!(e.take_executed().is_empty());
        e.tick(2.0);
        assert_eq!(e.take_executed()[0]["votes"], 2);
        assert!(e.tally().is_empty());
    }

    #[test]
    fn una_tecla_compartida_se_suelta_con_el_ultimo_comando() {
        let keyboard = FakeKeyboard::default();
        let mut held = Held::default();
        held.press(&keyboard, vec!["W".to_string()], Duration::ZERO);
        held.press(&keyboard, vec!["W".to_string()], Duration::from_secs(60));
        held.release_due(&keyboard);
        assert_eq!(keyboard.pressed.lock().unwrap().len(), 1);
        held.release_all(&keyboard);
        assert_eq!(keyboard.pressed.lock().unwrap().last(), Some(&("W".to_string(), false)));
    }
}

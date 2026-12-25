//! Hotkeys globales de Windows para el Control Deck (`app/hotkeys.py`).

use std::collections::BTreeMap;

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;

/// El código de Windows de una tecla, por su nombre en mayúsculas.
pub fn vk_of(name: &str) -> Option<u32> {
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
        return Some(0x70 + n - 1);
    }
    if let Some(n) = name.strip_prefix("NUMPAD").and_then(|n| n.parse::<u32>().ok()).filter(|n| *n <= 9) {
        return Some(0x60 + n);
    }
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c as u32);
        }
    }
    Some(match name {
        "NUMPAD_ADD" => 0x6B,
        "NUMPAD_SUB" => 0x6D,
        "NUMPAD_MUL" => 0x6A,
        "NUMPAD_DIV" => 0x6F,
        "NUMPAD_DECIMAL" => 0x6E,
        "SPACE" => 0x20,
        "ENTER" | "RETURN" => 0x0D,
        "ESC" | "ESCAPE" => 0x1B,
        "TAB" => 0x09,
        "BACKSPACE" => 0x08,
        "DELETE" | "DEL" => 0x2E,
        "INSERT" | "INS" => 0x2D,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" | "PGUP" => 0x21,
        "PAGEDOWN" | "PGDN" => 0x22,
        "LEFT" => 0x25,
        "UP" => 0x26,
        "RIGHT" => 0x27,
        "DOWN" => 0x28,
        "PAUSE" => 0x13,
        "PRINTSCREEN" | "SNAPSHOT" => 0x2C,
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hotkey {
    pub mods: u32,
    pub vk: u32,
    pub canonical: String,
}

/// Entiende «ctrl+shift+f10». Vacío: `Ok(None)`.
pub fn parse_hotkey(text: &str) -> Result<Option<Hotkey>, String> {
    let parts: Vec<&str> = text.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Ok(None);
    }
    let mut mods = 0;
    let mut key: Option<String> = None;
    for part in parts {
        match part.to_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "windows" => mods |= MOD_WIN,
            _ if key.is_some() => return Err(format!("Hotkey inválida «{text}»: tiene más de una tecla principal.")),
            _ => key = Some(part.to_uppercase()),
        }
    }
    let Some(key) = key else { return Err(format!("Hotkey inválida «{text}»: falta la tecla principal (por ejemplo F10, A o Space).")) };
    let Some(vk) = vk_of(&key) else { return Err(format!("Tecla no reconocida «{key}». Sirven F1-F24, A-Z, 0-9, Space, Enter, Esc, Delete y otras.")) };
    let names = [(MOD_CONTROL, "Ctrl"), (MOD_ALT, "Alt"), (MOD_SHIFT, "Shift"), (MOD_WIN, "Win")];
    let mut canonical: Vec<&str> = names.iter().filter(|(flag, _)| mods & flag != 0).map(|(_, name)| *name).collect();
    canonical.push(&key);
    Ok(Some(Hotkey { mods, vk, canonical: canonical.join("+") }))
}

/// Lo que hay que registrar en Windows y los avisos por repetidas o inválidas.
pub fn plan(buttons: &[(u64, String)]) -> (Vec<(u64, Hotkey)>, Vec<String>) {
    let mut seen: BTreeMap<String, u64> = BTreeMap::new();
    let (mut bindings, mut warnings) = (Vec::new(), Vec::new());
    for (id, text) in buttons {
        match parse_hotkey(text) {
            Ok(None) => {}
            Err(e) => warnings.push(format!("Botón #{}: {e}", id + 1)),
            Ok(Some(hotkey)) => match seen.get(&hotkey.canonical) {
                Some(first) => warnings.push(format!("{} está en los botones #{} y #{}: solo anda en el primero.", hotkey.canonical, first + 1, id + 1)),
                None => {
                    seen.insert(hotkey.canonical.clone(), *id);
                    bindings.push((*id, hotkey));
                }
            },
        }
    }
    (bindings, warnings)
}

#[derive(Debug, Clone, PartialEq)]
pub enum HotkeyEvent {
    Pressed(u64),
    Failed(String),
}

#[cfg(windows)]
pub use native::{capture, spawn, HotkeyThread};

#[cfg(windows)]
mod native {
    use super::{Hotkey, HotkeyEvent, MOD_ALT, MOD_CONTROL, MOD_SHIFT};
    use crate::sync::LockExt;
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT};
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_APP, WM_HOTKEY};

    const WM_SYNC: u32 = WM_APP + 1;
    const ALREADY_TAKEN: i32 = 1409;

    /// El hilo que tiene registradas las hotkeys: Windows avisa a la cola del hilo que las registró.
    pub struct HotkeyThread {
        thread: u32,
        pending: Arc<Mutex<Vec<(u64, Hotkey)>>>,
    }

    impl HotkeyThread {
        /// Reemplaza todas las hotkeys.
        pub fn sync(&self, bindings: Vec<(u64, Hotkey)>) {
            *self.pending.locked() = bindings;
            // SAFETY: solo deja un mensaje en la cola de un hilo propio.
            let _ = unsafe { PostThreadMessageW(self.thread, WM_SYNC, WPARAM(0), LPARAM(0)) };
        }
    }

    fn register(bindings: &[(u64, Hotkey)], emit: &impl Fn(HotkeyEvent)) -> Vec<(i32, u64)> {
        let mut active = Vec::new();
        for (index, (button, hotkey)) in bindings.iter().enumerate() {
            let id = 1000 + index as i32;
            // SAFETY: hotkey del hilo actual, sin ventana.
            match unsafe { RegisterHotKey(None, id, HOT_KEY_MODIFIERS(hotkey.mods) | MOD_NOREPEAT, hotkey.vk) } {
                Ok(()) => active.push((id, *button)),
                Err(e) if e.code().0 & 0xFFFF == ALREADY_TAKEN => emit(HotkeyEvent::Failed(format!("{}: ya la usa otro programa.", hotkey.canonical))),
                Err(e) => emit(HotkeyEvent::Failed(format!("{}: Windows no la aceptó ({e}).", hotkey.canonical))),
            }
        }
        active
    }

    pub fn spawn(emit: impl Fn(HotkeyEvent) + Send + 'static) -> Option<HotkeyThread> {
        let pending: Arc<Mutex<Vec<(u64, Hotkey)>>> = Arc::default();
        let shared = pending.clone();
        let (ready, thread) = mpsc::channel();
        std::thread::spawn(move || {
            let mut msg = MSG::default();
            // SAFETY: crea la cola de mensajes del hilo antes de avisar que está listo.
            unsafe {
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let _ = ready.send(GetCurrentThreadId());
            }
            let mut active: Vec<(i32, u64)> = Vec::new();
            // SAFETY: `msg` vive durante toda la espera.
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                if msg.message == WM_HOTKEY {
                    if let Some((_, button)) = active.iter().find(|(id, _)| *id as usize == msg.wParam.0) {
                        emit(HotkeyEvent::Pressed(*button));
                    }
                } else if msg.message == WM_SYNC {
                    for (id, _) in active.drain(..) {
                        // SAFETY: la registró este mismo hilo.
                        let _ = unsafe { UnregisterHotKey(None, id) };
                    }
                    let bindings = shared.locked().clone();
                    active = register(&bindings, &emit);
                }
            }
        });
        Some(HotkeyThread { thread: thread.recv().ok()?, pending })
    }

    fn held(vk: i32) -> bool {
        // SAFETY: solo consulta el estado de una tecla.
        unsafe { GetAsyncKeyState(vk) < 0 }
    }

    const KEYS: [&str; 21] = ["SPACE", "ENTER", "TAB", "BACKSPACE", "DELETE", "INSERT", "HOME", "END", "PAGEUP", "PAGEDOWN", "LEFT", "UP", "RIGHT", "DOWN", "PAUSE", "PRINTSCREEN", "NUMPAD_ADD", "NUMPAD_SUB", "NUMPAD_MUL", "NUMPAD_DIV", "NUMPAD_DECIMAL"];

    /// Espera a que se apriete una combinación. Esc o `limit` sin teclas: `None`. Bloquea: va en otro hilo.
    pub fn capture(limit: Duration) -> Option<String> {
        let names: Vec<String> = (1..=24).map(|n| format!("F{n}")).chain(('A'..='Z').map(String::from)).chain(('0'..='9').map(String::from)).chain((0..=9).map(|n| format!("NUMPAD{n}"))).chain(KEYS.iter().map(ToString::to_string)).collect();
        let keys: Vec<(String, i32)> = names.into_iter().filter_map(|name| super::vk_of(&name).map(|vk| (name, vk as i32))).collect();
        let start = Instant::now();
        // Primero se suelta lo que estaba apretado (el Enter que activó el botón, por ejemplo)
        while keys.iter().any(|(_, vk)| held(*vk)) && start.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(15));
        }
        while start.elapsed() < limit {
            if held(0x1B) {
                return None;
            }
            if let Some((name, _)) = keys.iter().find(|(_, vk)| held(*vk)) {
                let mods = [(0x11, MOD_CONTROL, "Ctrl"), (0x12, MOD_ALT, "Alt"), (0x10, MOD_SHIFT, "Shift")];
                let mut parts: Vec<&str> = mods.iter().filter(|(vk, _, _)| held(*vk)).map(|(_, _, text)| *text).collect();
                parts.push(name);
                return Some(parts.join("+"));
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normaliza_las_combinaciones() {
        let hotkey = parse_hotkey("shift + ctrl+f10").unwrap().unwrap();
        assert_eq!((hotkey.canonical.as_str(), hotkey.mods, hotkey.vk), ("Ctrl+Shift+F10", MOD_CONTROL | MOD_SHIFT, 0x79));
        assert_eq!(parse_hotkey("  ").unwrap(), None);
        assert_eq!(parse_hotkey("a").unwrap().unwrap().vk, 0x41);
    }

    #[test]
    fn rechaza_lo_que_no_es_una_tecla() {
        assert!(parse_hotkey("Ctrl").is_err());
        assert!(parse_hotkey("A+B").is_err());
        assert!(parse_hotkey("F25").is_err());
    }

    #[test]
    fn las_flechas_tienen_su_codigo() {
        assert_eq!(["LEFT", "UP", "RIGHT", "DOWN"].map(|k| vk_of(k).unwrap()), [0x25, 0x26, 0x27, 0x28]);
    }

    #[test]
    fn avisa_las_repetidas() {
        let (bindings, warnings) = plan(&[(0, "F1".into()), (1, "f1".into()), (2, "".into()), (3, "nada".into())]);
        assert_eq!(bindings.len(), 1);
        assert_eq!(warnings.len(), 2);
    }
}

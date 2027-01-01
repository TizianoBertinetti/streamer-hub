//! Lo que depende de Windows: abrir la app al iniciar sesión, el ícono de la bandeja y la barra de título.
//!
//! Un hilo propio mira la ventana principal cada 200 ms: si se minimizó y la bandeja está activada, la saca de la
//! barra de tareas. Un minuto después la cierra del todo: el motor sigue y se libera la memoria del navegador.

use crate::theme::is_dark;
use hub::sync::LockExt;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use std::path::{Path, PathBuf};
use windows::core::{w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::*;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Distinto del de la app en Python: las dos pueden convivir sin pisarse.
const RUN_NAME: &str = "StreamerHubRust";
pub const MINIMIZED_ARG: &str = "--minimized";

/// `HUB_AUTOSTART_KEY` cambia la clave del registro (para pruebas).
fn run_key() -> String {
    std::env::var("HUB_AUTOSTART_KEY").unwrap_or_else(|_| RUN_KEY.to_string())
}

fn is_enabled_at(key: &str, name: &str) -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(key).is_ok_and(|k| k.get_value::<String, _>(name).is_ok())
}

/// Anota o borra el arranque. Devuelve si quedó como se pidió.
fn set_enabled_at(on: bool, key: &str, name: &str, command: &str) -> bool {
    let Ok((run, _)) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(key) else { return false };
    let done = if on { run.set_value(name, &command.to_string()).is_ok() } else { run.delete_value(name).is_ok() || !is_enabled_at(key, name) };
    done && is_enabled_at(key, name) == on
}

pub fn autostart_enabled() -> bool {
    is_enabled_at(&run_key(), RUN_NAME)
}

pub fn set_autostart(on: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    set_enabled_at(on, &run_key(), RUN_NAME, &format!("\"{}\" {MINIMIZED_ARG}", exe.display()))
}

/// El programa que quedó anotado para abrir con Windows.
fn autostart_target_at(key: &str, name: &str) -> Option<PathBuf> {
    let command: String = RegKey::predef(HKEY_CURRENT_USER).open_subkey(key).ok()?.get_value(name).ok()?;
    let exe = command.strip_prefix('"')?.split('"').next()?;
    Some(PathBuf::from(exe))
}

/// La copia que abre Windows, si existe y no es esta.
pub fn autostart_elsewhere() -> Option<String> {
    let target = autostart_target_at(&run_key(), RUN_NAME)?;
    let here = std::env::current_exe().ok()?;
    let same = target.to_string_lossy().eq_ignore_ascii_case(&here.to_string_lossy());
    (!same && target.is_file()).then(|| target.display().to_string())
}

/// Si la app se movió de carpeta, el arranque con Windows apunta a un programa que ya no está: se corrige.
pub fn repair_autostart() {
    let gone = autostart_target_at(&run_key(), RUN_NAME).is_some_and(|exe| !exe.exists());
    if gone && std::env::var_os("HUB_DATA_DIR").is_none() {
        set_autostart(true);
    }
}

const WM_TRAY: u32 = WM_APP + 1;
const TIMER_ID: usize = 1;
const CMD_OPEN: u32 = 1;
const CMD_QUIT: u32 = 2;
/// El número que Tauri le pone al ícono del `.exe`.
const ICON_RESOURCE: usize = 32512;

static TRAY_ON: AtomicBool = AtomicBool::new(false);
static ICON_SHOWN: AtomicBool = AtomicBool::new(false);
static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);
static TRAY_WINDOW: AtomicIsize = AtomicIsize::new(0);
static ICON: AtomicIsize = AtomicIsize::new(0);
static BIG_ICON: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicIsize = AtomicIsize::new(0);
/// La ventana está cerrada para ahorrar memoria; la bandeja la vuelve a abrir.
static ASLEEP: AtomicBool = AtomicBool::new(false);
/// Si la ventana se estaba viendo la última vez que se miró.
static IN_SIGHT: AtomicBool = AtomicBool::new(true);
static HIDDEN_SINCE: Mutex<Option<Instant>> = Mutex::new(None);
const SLEEP_AFTER: Duration = Duration::from_secs(60);
static NOTICE: OnceLock<Box<dyn Fn(Notice) + Send + Sync>> = OnceLock::new();
/// El nombre de esta copia (ver `claim_instance`): también es el título de la ventana invisible de la bandeja.
static INSTANCE: OnceLock<HSTRING> = OnceLock::new();

/// Lo que la bandeja le avisa a la app.
pub enum Notice {
    /// Se minimizó o se volvió a ver.
    Sight(bool),
    /// Cerrar la ventana y dejar solo el motor.
    Sleep,
    /// Volver a abrirla.
    Wake,
    Quit,
}

fn notify(notice: Notice) {
    if let Some(send) = NOTICE.get() {
        send(notice);
    }
}

pub fn is_asleep() -> bool {
    ASLEEP.load(Ordering::Relaxed)
}

pub fn main_window() -> Option<HWND> {
    match MAIN_WINDOW.load(Ordering::Relaxed) {
        0 => None,
        handle => Some(HWND(handle as *mut _)),
    }
}

fn tray_window() -> HWND {
    HWND(TRAY_WINDOW.load(Ordering::Relaxed) as *mut _)
}

pub fn set_tray(on: bool) {
    TRAY_ON.store(on, Ordering::Relaxed);
}

/// Pinta la barra de título según el tema. Se repite seguido porque la ventana vuelve al tema de Windows
/// cada vez que se restaura.
pub fn sync_title_bar() {
    let Some(window) = main_window() else { return };
    let wanted = BOOL::from(is_dark());
    let mut current = BOOL::default();
    let size = size_of::<BOOL>() as u32;
    // SAFETY: `window` es la ventana principal y los punteros viven durante las llamadas.
    unsafe {
        let read = DwmGetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw mut current).cast(), size);
        if read.is_err() || current.as_bool() != wanted.as_bool() {
            let _ = DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const wanted).cast(), size);
        }
    }
}

/// Carga el ícono del `.exe` en el tamaño que pide Windows.
fn load_icon(instance: HINSTANCE, width: SYSTEM_METRICS_INDEX, height: SYSTEM_METRICS_INDEX) -> isize {
    // SAFETY: el recurso es parte de este ejecutable y el ícono dura toda la vida de la app.
    let icon = unsafe { LoadImageW(Some(instance), PCWSTR(ICON_RESOURCE as *const u16), IMAGE_ICON, GetSystemMetrics(width), GetSystemMetrics(height), LR_DEFAULTCOLOR) };
    match icon {
        Ok(icon) => icon.0 as isize,
        Err(e) => {
            tracing::warn!("No se pudo cargar el ícono: {e}");
            0
        }
    }
}

fn notify_data() -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: tray_window(),
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: HICON(ICON.load(Ordering::Relaxed) as *mut _),
        ..Default::default()
    };
    for (slot, unit) in data.szTip.iter_mut().zip("Streamer Hub".encode_utf16()) {
        *slot = unit;
    }
    data
}

fn remove_icon() {
    if ICON_SHOWN.swap(false, Ordering::Relaxed) {
        // SAFETY: la estructura está completa y vive durante la llamada.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &notify_data()) };
    }
}

/// Deja la marca de «la app está abierta» que mira el desinstalador (`tools/instalador.iss`). Windows la borra
/// al terminar el proceso.
pub fn mark_running() {
    // SAFETY: el nombre es una constante; el identificador no se cierra a propósito.
    if let Err(e) = unsafe { CreateMutexW(None, false, w!("StreamerHubRustAbierta")) } {
        tracing::warn!("No se pudo marcar la app como abierta: {e}");
    }
}

/// Un nombre por carpeta de datos: con otro `HUB_DATA_DIR` se puede abrir una copia de prueba al lado.
fn instance_name(data_dir: &Path) -> String {
    let folder: String = data_dir.to_string_lossy().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    // Windows acepta hasta 260 caracteres; lo que distingue a una carpeta está al final
    let skip = folder.chars().count().saturating_sub(200);
    format!("StreamerHubRust-{}", folder.chars().skip(skip).collect::<String>())
}

/// Reserva el nombre hasta que termine el proceso. `false`: ya lo tiene otro.
fn reserve(name: &HSTRING) -> bool {
    // SAFETY: el nombre vive durante la llamada y el error se lee enseguida, en el mismo hilo.
    unsafe {
        let Ok(handle) = CreateMutexW(None, false, name) else { return true };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return false;
        }
    }
    true
}

/// `false` si esta app ya está abierta con los mismos datos; con `show`, además trae al frente la que estaba.
pub fn claim_instance(data_dir: &Path, show: bool) -> bool {
    let name = INSTANCE.get_or_init(|| HSTRING::from(instance_name(data_dir)));
    // La otra puede estar terminando de cerrarse: mientras no tenga ventana, se la espera un poco
    for _ in 0..25 {
        if reserve(name) {
            return true;
        }
        // SAFETY: la clase es una constante y el título vive durante la llamada.
        if let Ok(window) = unsafe { FindWindowW(w!("StreamerHubBandeja"), name) } {
            if show {
                let mut process = 0;
                // SAFETY: `window` es la ventana invisible de la otra copia; si se cerró, las llamadas fallan sin efecto.
                unsafe {
                    GetWindowThreadProcessId(window, Some(&raw mut process));
                    let _ = AllowSetForegroundWindow(process);
                    let _ = PostMessageW(Some(window), WM_TRAY, WPARAM(0), LPARAM(WM_LBUTTONUP as isize));
                }
            }
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

/// Saca el ícono al cerrar: si no, queda uno fantasma hasta pasarle el mouse.
pub fn shutdown() {
    remove_icon();
}

type LastStep = Box<dyn FnOnce() + Send>;

/// Lo que queda para después de cerrar la ventana.
static LAST_STEP: Mutex<Option<LastStep>> = Mutex::new(None);

/// Cierra la app y hace esto al final, cuando ya no queda nada por guardar. Devuelve si se pudo pedir el cierre.
pub fn close_and(step: impl FnOnce() + Send + 'static) -> bool {
    let Some(main) = main_window() else { return false };
    *LAST_STEP.locked() = Some(Box::new(step));
    // SAFETY: solo deja un mensaje en la cola de una ventana de este proceso.
    let asked = unsafe { PostMessageW(Some(main), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok();
    if !asked {
        LAST_STEP.locked().take();
    }
    asked
}

pub fn run_last_step() {
    let step = LAST_STEP.locked().take();
    if let Some(step) = step {
        step();
    }
}

fn restore() {
    if ASLEEP.swap(false, Ordering::Relaxed) {
        notify(Notice::Wake);
        return;
    }
    if let Some(window) = main_window() {
        // SAFETY: son llamadas sobre una ventana de este proceso.
        unsafe {
            // Restaurar una ventana que ya se ve la sacaría de pantalla completa
            if IsIconic(window).as_bool() || !IsWindowVisible(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
    }
}

/// Dónde está la ventana: izquierda, arriba, derecha, abajo y si ocupa toda la pantalla.
pub type Place = (i32, i32, i32, i32, bool);

pub fn place() -> Option<Place> {
    let mut found = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: la estructura declara su tamaño y vive durante la llamada.
    unsafe { GetWindowPlacement(main_window()?, &raw mut found) }.ok()?;
    let area = found.rcNormalPosition;
    let full = found.showCmd == SW_SHOWMAXIMIZED.0 as u32 || (found.showCmd == SW_SHOWMINIMIZED.0 as u32 && found.flags.contains(WPF_RESTORETOMAXIMIZED));
    Some((area.left, area.top, area.right, area.bottom, full))
}

/// ¿La ventana entra en el área de trabajo de su pantalla (sin la barra de tareas)?
fn fits(window: &RECT, work: &RECT) -> bool {
    window.right - window.left <= work.right - work.left && window.bottom - window.top <= work.bottom - work.top
}

/// En una pantalla chica (1024×768) el tamaño de arranque no entra y los bordes quedan afuera.
unsafe fn too_big(window: HWND) -> bool {
    let mut frame = RECT::default();
    let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: `window` es de este proceso y las dos estructuras viven durante las llamadas.
    unsafe {
        GetWindowRect(window, &raw mut frame).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &raw mut monitor).as_bool()
            && !fits(&frame, &monitor.rcWork)
    }
}

/// La ventana recién creada, todavía sin mostrar: le pone el ícono, la lleva a su lugar y la muestra.
pub fn adopt(window: HWND, place: Option<Place>, minimized: bool) {
    MAIN_WINDOW.store(window.0 as isize, Ordering::Relaxed);
    ASLEEP.store(false, Ordering::Relaxed);
    sync_title_bar();
    // SAFETY: `window` es de este proceso; los íconos duran toda la vida de la app.
    unsafe {
        let _ = SendMessageW(window, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(BIG_ICON.load(Ordering::Relaxed))));
        let _ = SendMessageW(window, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(ICON.load(Ordering::Relaxed))));
        let full = place.is_some_and(|p| p.4);
        if let Some((left, top, right, bottom, _)) = place {
            let area = RECT { left, top, right, bottom };
            // Si la pantalla donde estaba ya no existe, se queda donde la abrió Windows
            if !MonitorFromRect(&raw const area, MONITOR_DEFAULTTONULL).is_invalid() {
                let wanted = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, showCmd: SW_HIDE.0 as u32, rcNormalPosition: area, ..Default::default() };
                let _ = SetWindowPlacement(window, &raw const wanted);
            }
        }
        let full = full || too_big(window);
        let show = if minimized { SW_SHOWMINNOACTIVE } else if full { SW_SHOWMAXIMIZED } else { SW_SHOW };
        let _ = ShowWindow(window, show);
        if !minimized {
            let _ = SetForegroundWindow(window);
        }
    }
}

/// La ventana se cerró, para ahorrar o porque la app termina.
pub fn forget_window() {
    MAIN_WINDOW.store(0, Ordering::Relaxed);
}

/// Arranca sin ventana, solo con el ícono de la bandeja.
pub fn start_asleep() {
    ASLEEP.store(true, Ordering::Relaxed);
}

fn tick() {
    let on = TRAY_ON.load(Ordering::Relaxed);
    if on && !ICON_SHOWN.load(Ordering::Relaxed) {
        // SAFETY: la estructura está completa y vive durante la llamada.
        if unsafe { Shell_NotifyIconW(NIM_ADD, &notify_data()) }.as_bool() {
            ICON_SHOWN.store(true, Ordering::Relaxed);
        }
    } else if !on {
        remove_icon();
    }
    let Some(window) = main_window() else { return };
    sync_title_bar();
    // SAFETY: son consultas sobre una ventana de este proceso.
    let (minimized, visible) = unsafe { (IsIconic(window).as_bool(), IsWindowVisible(window).as_bool()) };
    let in_sight = visible && !minimized;
    if IN_SIGHT.swap(in_sight, Ordering::Relaxed) != in_sight {
        notify(Notice::Sight(in_sight));
    }
    let mut hidden = HIDDEN_SINCE.locked();
    if on && minimized && visible {
        // SAFETY: ídem.
        let _ = unsafe { ShowWindow(window, SW_HIDE) };
        *hidden = Some(Instant::now());
    } else if !on && !visible {
        *hidden = None;
        drop(hidden);
        restore();
    } else if visible {
        *hidden = None;
    } else if hidden.is_some_and(|since| since.elapsed() >= SLEEP_AFTER) {
        *hidden = None;
        ASLEEP.store(true, Ordering::Relaxed);
        notify(Notice::Sleep);
    }
}

fn show_menu() {
    let window = tray_window();
    // SAFETY: el menú se crea y se destruye acá; `window` es la ventana de este hilo.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN as usize, w!("Abrir Streamer Hub"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT as usize, w!("Salir"));
        let mut point = POINT::default();
        let _ = GetCursorPos(&raw mut point);
        let _ = SetForegroundWindow(window);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, point.x, point.y, None, window, None).0 as u32;
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match chosen {
            CMD_OPEN => restore(),
            CMD_QUIT => {
                notify(Notice::Quit);
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn tray_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_TIMER => tick(),
        WM_TRAY => match lparam.0 as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => restore(),
            WM_RBUTTONUP => show_menu(),
            _ => {}
        },
        // El Explorador se reinició y perdió los íconos
        other if other as isize == TASKBAR_CREATED.load(Ordering::Relaxed) => ICON_SHOWN.store(false, Ordering::Relaxed),
        // SAFETY: se pasan los mismos parámetros que llegaron.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

fn run_tray() -> windows::core::Result<()> {
    // SAFETY: registra una clase y crea una ventana invisible que atiende este hilo.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("StreamerHubBandeja");
        let description = WNDCLASSW { lpfnWndProc: Some(tray_proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&raw const description);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")) as isize, Ordering::Relaxed);
        let window = CreateWindowExW(WINDOW_EX_STYLE(0), class, INSTANCE.get().unwrap_or(&HSTRING::new()), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(instance.into()), None)?;
        TRAY_WINDOW.store(window.0 as isize, Ordering::Relaxed);
        SetTimer(Some(window), TIMER_ID, 200, None);
        let mut message = MSG::default();
        while GetMessageW(&raw mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
    Ok(())
}

/// Arranca el hilo que cuida la ventana y la bandeja.
pub fn start(tray: bool, on_notice: impl Fn(Notice) + Send + Sync + 'static) {
    TRAY_ON.store(tray, Ordering::Relaxed);
    let _ = NOTICE.set(Box::new(on_notice));
    // SAFETY: pide el módulo de este mismo programa.
    if let Ok(instance) = unsafe { GetModuleHandleW(None) } {
        ICON.store(load_icon(instance.into(), SM_CXSMICON, SM_CYSMICON), Ordering::Relaxed);
        BIG_ICON.store(load_icon(instance.into(), SM_CXICON, SM_CYICON), Ordering::Relaxed);
    }
    std::thread::spawn(|| {
        if let Err(e) = run_tray() {
            tracing::warn!("No se pudo crear el ícono de la bandeja: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_ventana_de_arranque_no_entra_en_1024x768() {
        let window = RECT { left: 0, top: 0, right: 1280, bottom: 820 };
        assert!(!fits(&window, &RECT { left: 0, top: 0, right: 1024, bottom: 728 }));
        assert!(fits(&window, &RECT { left: 0, top: 0, right: 1920, bottom: 1032 }));
    }

    #[test]
    fn lee_que_programa_abre_windows() {
        let key = format!(r"Software\StreamerHubTest-{}", std::process::id());
        assert!(set_enabled_at(true, &key, "App", r#""C:\Mi carpeta\app.exe" --minimized"#));
        assert_eq!(autostart_target_at(&key, "App"), Some(PathBuf::from(r"C:\Mi carpeta\app.exe")));
        assert_eq!(autostart_target_at(&key, "Otra"), None);
        RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&key).unwrap();
    }

    #[test]
    fn una_sola_copia_por_carpeta_de_datos() {
        let (one, other) = (instance_name(Path::new(r"C:\Pruebas\Uno")), instance_name(Path::new(r"C:\Pruebas\Otro")));
        assert_eq!(one, instance_name(Path::new(r"c:\pruebas\uno")));
        assert_ne!(one, other);
        assert!(!one.contains('\\') && instance_name(Path::new(&"x".repeat(900))).len() < 260);
        let name = HSTRING::from(format!("{one}-{}", std::process::id()));
        assert!(reserve(&name));
        assert!(!reserve(&name));
    }

    #[test]
    fn el_arranque_con_windows_se_anota_y_se_borra() {
        let key = r"Software\StreamerHubRustPruebas";
        assert!(!is_enabled_at(key, "prueba"));
        assert!(set_enabled_at(true, key, "prueba", "\"app.exe\" --minimized"));
        assert!(is_enabled_at(key, "prueba"));
        assert!(set_enabled_at(false, key, "prueba", ""));
        assert!(!is_enabled_at(key, "prueba"));
        // Borrar lo que no está también cuenta como apagado
        assert!(set_enabled_at(false, key, "prueba", ""));
        RegKey::predef(HKEY_CURRENT_USER).delete_subkey(key).unwrap();
    }

    #[test]
    fn el_icono_trae_todos_los_tamanos() {
        let ico = include_bytes!("../icons/icon.ico");
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        // En un .ico, el ancho 0 quiere decir 256
        let sides: Vec<u8> = (0..count).map(|i| ico[6 + i * 16]).collect();
        assert_eq!(sides, [16, 20, 24, 32, 40, 48, 64, 128, 0]);
    }
}

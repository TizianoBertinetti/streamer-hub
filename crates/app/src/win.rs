//! Lo que depende de Windows: abrir la app al iniciar sesión, el ícono de la bandeja y la barra de título.
//!
//! CreamUI no trae bandeja en Windows, así que un hilo propio mira la ventana principal cada 200 ms: si se
//! minimizó y la bandeja está activada, la saca de la barra de tareas.

use crate::theme::is_dark;
use hub::sync::LockExt;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use std::path::{Path, PathBuf};
use windows::core::{w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::*;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

pub const WINDOW_TITLE: &str = "Streamer Hub de Uplifto";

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
/// El número del ícono en `app.rc`.
const ICON_RESOURCE: usize = 1;

static TRAY_ON: AtomicBool = AtomicBool::new(false);
static ICON_SHOWN: AtomicBool = AtomicBool::new(false);
static START_MINIMIZED: AtomicBool = AtomicBool::new(false);
static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);
static TRAY_WINDOW: AtomicIsize = AtomicIsize::new(0);
static ICON: AtomicIsize = AtomicIsize::new(0);
static BIG_ICON: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicIsize = AtomicIsize::new(0);
/// El nombre de esta copia (ver `claim_instance`): también es el título de la ventana invisible de la bandeja.
static INSTANCE: OnceLock<HSTRING> = OnceLock::new();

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

thread_local! {
    static ON_EXIT: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
}

/// Algo para hacer antes de cerrar. Se anota y se corre en el hilo de la interfaz.
pub fn on_exit(action: impl FnOnce() + 'static) {
    ON_EXIT.with(|list| list.borrow_mut().push(Box::new(action)));
}

fn run_exit_actions() {
    for action in ON_EXIT.with(|list| list.take()) {
        action();
    }
}

/// Lo que va antes de cerrar, sea desde la ventana o después de importar una copia. Además saca el ícono: si
/// no, queda uno fantasma hasta pasarle el mouse.
pub fn shutdown() {
    run_exit_actions();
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

unsafe extern "system" fn find_main(window: HWND, _: LPARAM) -> BOOL {
    let mut process = 0;
    let mut title = [0u16; 64];
    // SAFETY: `window` viene de EnumWindows y los búferes viven durante las llamadas.
    let length = unsafe {
        GetWindowThreadProcessId(window, Some(&raw mut process));
        GetWindowTextW(window, &mut title)
    };
    // SAFETY: no recibe nada.
    let ours = process == unsafe { GetCurrentProcessId() };
    if ours && String::from_utf16_lossy(&title[..length.max(0) as usize]) == WINDOW_TITLE {
        MAIN_WINDOW.store(window.0 as isize, Ordering::Relaxed);
        return false.into();
    }
    true.into()
}

/// La ventana apareció: le pone el ícono y, si corresponde, arranca minimizada.
fn main_window_found(window: HWND) {
    sync_title_bar();
    // SAFETY: `window` es de este proceso; los íconos duran toda la vida de la app.
    unsafe {
        let _ = SendMessageW(window, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(BIG_ICON.load(Ordering::Relaxed))));
        let _ = SendMessageW(window, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(ICON.load(Ordering::Relaxed))));
        if START_MINIMIZED.load(Ordering::Relaxed) {
            let _ = ShowWindow(window, if TRAY_ON.load(Ordering::Relaxed) { SW_HIDE } else { SW_SHOWMINNOACTIVE });
        }
    }
}

fn tick() {
    if main_window().is_none() {
        // SAFETY: el callback solo usa datos estáticos.
        let _ = unsafe { EnumWindows(Some(find_main), LPARAM(0)) };
        match main_window() {
            Some(window) => main_window_found(window),
            None => return,
        }
    }
    sync_title_bar();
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
    // SAFETY: son consultas sobre una ventana de este proceso.
    let (minimized, visible) = unsafe { (IsIconic(window).as_bool(), IsWindowVisible(window).as_bool()) };
    if on && minimized && visible {
        // SAFETY: ídem.
        let _ = unsafe { ShowWindow(window, SW_HIDE) };
    } else if !on && !visible {
        restore();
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
                if let Some(main) = main_window() {
                    let _ = PostMessageW(Some(main), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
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
        ICON.store(load_icon(instance.into(), SM_CXSMICON, SM_CYSMICON), Ordering::Relaxed);
        BIG_ICON.store(load_icon(instance.into(), SM_CXICON, SM_CYICON), Ordering::Relaxed);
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
pub fn start(tray: bool, start_minimized: bool) {
    TRAY_ON.store(tray, Ordering::Relaxed);
    START_MINIMIZED.store(start_minimized, Ordering::Relaxed);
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
    fn al_cerrar_corre_lo_anotado_una_sola_vez() {
        let runs = std::rc::Rc::new(std::cell::Cell::new(0));
        let counter = runs.clone();
        on_exit(move || counter.set(counter.get() + 1));
        run_exit_actions();
        run_exit_actions();
        assert_eq!(runs.get(), 1);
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
        let ico = include_bytes!("../assets/streamer_hub.ico");
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        // En un .ico, el ancho 0 quiere decir 256
        let sides: Vec<u8> = (0..count).map(|i| ico[6 + i * 16]).collect();
        assert_eq!(sides, [16, 20, 24, 32, 40, 48, 64, 128, 0]);
    }
}

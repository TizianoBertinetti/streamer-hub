//! yt-dlp (Unlicense), el programa que lee los videos de YouTube y Twitch. No viene en el exe: se baja de
//! su publicación oficial cuando hace falta, comprobando su SHA-256, y se puede actualizar porque esas
//! páginas cambian seguido. Corre como programa aparte, sin configuración, complementos ni cookies ajenas.
//! Deno (MIT) va con él: sin un motor de JavaScript, YouTube entrega cada vez menos formatos.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, BufReader};

const LATEST: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/";
/// Versión fija, con el SHA-256 que publica GitHub para ese archivo.
const DENO_URL: &str = "https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip";
const DENO_SHA256: &str = "a450f28de01bcad49005eb4a1963883e871c19a0a1f642292882e5d079f3482d";
/// Lo que se baja la primera vez, en MB (yt-dlp y Deno).
pub const DOWNLOAD_MB: u32 = 68;
const NO_WINDOW: u32 = 0x0800_0000;

pub fn default_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Streamer Hub").join("yt-dlp")
}

pub fn installed() -> bool {
    let dir = default_dir();
    ["yt-dlp.exe", "deno.exe"].iter().all(|name| dir.join(name).is_file())
}

/// La versión de yt-dlp que está bajada (se anota al bajarla: preguntarle al programa tarda).
pub fn version() -> Option<String> {
    std::fs::read_to_string(default_dir().join("version.txt")).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// De la lista `SHA2-256SUMS`, la suma de un archivo.
fn sum_of<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().filter_map(|line| line.split_once(char::is_whitespace)).find(|(_, file)| file.trim().trim_start_matches('*') == name).map(|(sum, _)| sum).filter(|sum| sum.len() == 64 && sum.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Baja el yt-dlp más nuevo. `progress` va de 0 a 1. Devuelve su versión.
pub async fn update(progress: impl Fn(f64)) -> Result<String, String> {
    let dir = default_dir();
    tokio::fs::create_dir_all(&dir).await.map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
    let http = reqwest::Client::builder().timeout(Duration::from_secs(60)).build().map_err(|e| e.to_string())?;
    let sums = async { http.get(format!("{LATEST}SHA2-256SUMS")).send().await?.error_for_status()?.text().await };
    let sums = sums.await.map_err(|e| format!("No se pudo leer la publicación de yt-dlp: {e}"))?;
    let sum = sum_of(&sums, "yt-dlp.exe").ok_or("La publicación de yt-dlp no trae la suma de comprobación.")?;
    let exe = dir.join("yt-dlp.exe");
    crate::tts_external::download_checked(&format!("{LATEST}yt-dlp.exe"), &exe, Some(sum), &progress).await.map_err(|e| format!("No se pudo bajar yt-dlp (si está corriendo, esperá a que termine): {e}"))?;
    let version = run(&["--version".into()], &AtomicBool::new(false), |_| {}).await?.trim().to_string();
    let _ = tokio::fs::write(dir.join("version.txt"), &version).await;
    Ok(version)
}

/// Baja lo que falte: Deno y yt-dlp.
pub async fn install(progress: impl Fn(f64)) -> Result<(), String> {
    let dir = default_dir();
    tokio::fs::create_dir_all(&dir).await.map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
    if !dir.join("deno.exe").is_file() {
        let zip = dir.join("deno.zip");
        crate::tts_external::download_checked(DENO_URL, &zip, Some(DENO_SHA256), &|f| progress(f * 0.65)).await.map_err(|e| format!("No se pudo bajar Deno: {e}"))?;
        let (from, to) = (zip.clone(), dir.clone());
        let unpacked = tokio::task::spawn_blocking(move || crate::ffmpeg::unpack(&from, &to, |name| name == "deno.exe", "deno.exe")).await.map_err(|e| e.to_string())?;
        let _ = tokio::fs::remove_file(&zip).await;
        unpacked?;
    }
    if !dir.join("yt-dlp.exe").is_file() {
        update(|f| progress(0.65 + f * 0.35)).await?;
    }
    progress(1.0);
    Ok(())
}

/// Lo que va siempre: nada de la configuración, los complementos ni las cookies de la compu.
fn base_args() -> Vec<String> {
    let dir = default_dir();
    let mut args: Vec<String> = ["--ignore-config", "--no-plugin-dirs", "--no-cookies", "--no-cookies-from-browser", "--no-playlist", "--no-exec", "--socket-timeout", "30", "--retries", "5", "--encoding", "utf-8"].map(String::from).to_vec();
    args.extend(["--cache-dir".into(), dir.join("cache").display().to_string()]);
    args.extend(["--js-runtimes".into(), format!("deno:{}", dir.join("deno.exe").display())]);
    if crate::ffmpeg::default_dir().join("ffmpeg.exe").is_file() {
        args.extend(["--ffmpeg-location".into(), crate::ffmpeg::default_dir().display().to_string()]);
    }
    args
}

/// Lo que dijo yt-dlp al fallar, en castellano.
pub fn explain(errors: &str) -> String {
    let lower = errors.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
    let text = if has(&["no space left", "errno 28", "not enough space", "espacio en disco"]) {
        "No queda lugar en el disco."
    } else if has(&["drm"]) {
        "Ese video está protegido (DRM): no se puede bajar."
    } else if has(&["subscriber", "members-only", "members only", "join this channel", "channel's members"]) {
        "Ese video es solo para suscriptores o miembros del canal: no se puede bajar."
    } else if has(&["private video", "is private", "this video is private"]) {
        "Ese video es privado."
    } else if has(&["confirm your age", "age-restricted", "age restricted", "inappropriate for some users"]) {
        "Ese video pide iniciar sesión para comprobar la edad: no se puede bajar."
    } else if has(&["not a bot", "sign in to confirm", "use --cookies", "login required", "only available for registered users"]) {
        "El sitio pide iniciar sesión para ver ese video, y la app no usa tu cuenta ni tus cookies. Probá más tarde o con otro video."
    } else if has(&["premieres in", "will begin", "upcoming"]) {
        "Ese video todavía no empezó."
    } else if has(&["geo restrict", "not available in your country", "geo-restrict", "your location"]) {
        "Ese video no está disponible en tu país."
    } else if has(&["does not exist", "video unavailable", "has been removed", "no longer available", "http error 404"]) {
        "Ese video no existe o lo borraron."
    } else if has(&["getaddrinfo", "timed out", "connection", "network", "unable to download webpage"]) {
        "No hay conexión con el sitio. Revisá internet y probá de nuevo."
    } else if has(&["unsupported url"]) {
        "Ese enlace no es de un video que se pueda leer."
    } else {
        let line = errors.lines().rev().find(|l| l.starts_with("ERROR:")).or_else(|| errors.lines().rev().find(|l| !l.trim().is_empty())).unwrap_or("no dijo por qué");
        let line: String = line.trim_start_matches("ERROR:").trim().chars().take(200).collect();
        return format!("yt-dlp no pudo con este video. Puede que el sitio haya cambiado: probá «Actualizar yt-dlp». ({line})");
    };
    text.to_string()
}

/// El programa y todo lo que abra (ffmpeg, Deno) se cierran juntos: al cancelar, o si se cierra la app.
struct Tree(windows::Win32::Foundation::HANDLE);

// El identificador se puede cerrar desde cualquier hilo
unsafe impl Send for Tree {}
unsafe impl Sync for Tree {}

impl Tree {
    fn hold(process: std::os::windows::io::RawHandle) -> Option<Tree> {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE};
        let size = u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).ok()?;
        // SAFETY: las estructuras viven durante la llamada y `process` es de un hijo todavía abierto
        unsafe {
            let tree = Tree(CreateJobObjectW(None, None).ok()?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(tree.0, JobObjectExtendedLimitInformation, std::ptr::from_ref(&limits).cast(), size).ok()?;
            AssignProcessToJobObject(tree.0, HANDLE(process)).ok()?;
            Some(tree)
        }
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        // SAFETY: es el identificador que se creó en `hold`
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// Corre yt-dlp. `line` recibe cada renglón de su salida; devuelve la salida entera. Cancelar cierra todo.
pub async fn run(args: &[String], cancel: &AtomicBool, line: impl FnMut(&str)) -> Result<String, String> {
    // yt-dlp se desarma en una carpeta temporal y, si se lo corta, no la borra: una por corrida, y se va con ella
    static RUNS: AtomicU64 = AtomicU64::new(0);
    let temp = crate::clip_sources::work_folder().join(format!("yt-dlp_{}_{}", std::process::id(), RUNS.fetch_add(1, Ordering::Relaxed)));
    tokio::fs::create_dir_all(&temp).await.map_err(|e| e.to_string())?;
    let done = run_in(&temp, args, cancel, line).await;
    // Al cancelar, sus procesos tardan un momento en soltar los archivos
    for _ in 0..30 {
        if tokio::fs::remove_dir_all(&temp).await.is_ok() || !temp.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    done
}

async fn run_in(temp: &Path, args: &[String], cancel: &AtomicBool, mut line: impl FnMut(&str)) -> Result<String, String> {
    let mut command = tokio::process::Command::new(default_dir().join("yt-dlp.exe"));
    command.args(base_args()).args(args).env("PYTHONUTF8", "1").env("TEMP", temp).env("TMP", temp).current_dir(temp).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(NO_WINDOW).kill_on_drop(true);
    let mut child = command.spawn().map_err(|_| "No está yt-dlp. Volvé a pegar el enlace para bajarlo.".to_string())?;
    let tree = child.raw_handle().and_then(Tree::hold);
    let (Some(out), Some(errors)) = (child.stdout.take(), child.stderr.take()) else { return Err("No se pudo leer a yt-dlp.".into()) };
    let errors = tokio::spawn(async move {
        let mut lines = BufReader::new(errors).split(b'\n');
        let mut last: Vec<String> = Vec::new();
        while let Ok(Some(bytes)) = lines.next_segment().await {
            if last.len() >= 40 {
                last.remove(0);
            }
            last.push(String::from_utf8_lossy(&bytes).trim_end().to_string());
        }
        last.join("\n")
    });
    let mut lines = BufReader::new(out).split(b'\n');
    let mut all = String::new();
    let mut check = tokio::time::interval(Duration::from_millis(200));
    loop {
        tokio::select! {
            next = lines.next_segment() => match next {
                Ok(Some(bytes)) => {
                    let text = String::from_utf8_lossy(&bytes);
                    line(text.trim_end());
                    all.push_str(&text);
                    all.push('\n');
                }
                _ => break,
            },
            _ = check.tick() => {}
        }
        if cancel.load(Ordering::Relaxed) {
            drop(tree);
            let _ = child.kill().await;
            return Err("Cancelado.".to_string());
        }
    }
    // Puede cerrar su salida y seguir un rato
    let status = loop {
        tokio::select! {
            status = child.wait() => break status.map_err(|e| e.to_string())?,
            _ = check.tick() => {}
        }
        if cancel.load(Ordering::Relaxed) {
            drop(tree);
            let _ = child.kill().await;
            return Err("Cancelado.".to_string());
        }
    };
    let errors = errors.await.unwrap_or_default();
    drop(tree);
    if status.success() { Ok(all) } else { Err(explain(&errors)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saca_la_suma_de_la_lista() {
        let sum = "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6";
        let list = format!("{}  yt-dlp\n{sum}  yt-dlp.exe\nabc  yt-dlp_x86.exe\n", "0".repeat(64));
        assert_eq!(sum_of(&list, "yt-dlp.exe"), Some(sum));
        assert_eq!(sum_of(&list, "yt-dlp_x86.exe"), None, "una suma cortada no sirve");
        assert_eq!(sum_of("<html>", "yt-dlp.exe"), None);
    }

    #[test]
    fn explica_por_que_no_se_puede() {
        let cases = [
            ("ERROR: [youtube] x: Private video. Sign in if you've been granted access", "privado"),
            ("ERROR: [youtube] x: Join this channel to get access to members-only content", "suscriptores"),
            ("ERROR: [twitch:vod] 1: Video 1 does not exist", "no existe"),
            ("ERROR: [youtube] x: Sign in to confirm your age", "edad"),
            ("ERROR: [youtube] x: Sign in to confirm you’re not a bot", "cookies"),
            ("ERROR: unable to write data: [Errno 28] No space left on device", "disco"),
            ("ERROR: This video is DRM protected", "DRM"),
            ("ERROR: algo nuevo", "Actualizar yt-dlp"),
        ];
        for (raw, wanted) in cases {
            assert!(explain(raw).contains(wanted), "{raw} -> {}", explain(raw));
        }
    }

    /// Nada de lo que haya en la compu se cuela.
    #[test]
    fn nunca_usa_cookies_ni_configuracion_ajena() {
        let args = base_args();
        for wanted in ["--ignore-config", "--no-cookies", "--no-cookies-from-browser", "--no-plugin-dirs"] {
            assert!(args.iter().any(|a| a == wanted), "{wanted}");
        }
        assert!(!args.iter().any(|a| a == "--cookies" || a == "--cookies-from-browser"));
    }
}

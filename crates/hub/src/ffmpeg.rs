//! Dónde está ffmpeg y cómo conseguirlo. Primero se usa el que haya bajado la app (en `%APPDATA%\Streamer Hub\ffmpeg`);
//! si no está, el que tenga instalado Windows. No viene en el exe: se baja de su publicación oficial cuando el streamer lo pide.

use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NO_WINDOW: u32 = 0x0800_0000;
/// Versión fija (la «essentials» de gyan.dev, la que recomienda ffmpeg.org para Windows).
/// El SHA-256 es el que publica GitHub para ese archivo: si cambia la versión, hay que cambiar los dos.
const URL: &str = "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip";
const SHA256: &str = "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd";
/// Lo que se baja, en MB.
pub const DOWNLOAD_MB: u32 = 114;
const TOOLS: [&str; 2] = ["ffmpeg.exe", "ffprobe.exe"];

/// La carpeta de lo que se baja aparte, al lado de las voces.
pub fn default_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Streamer Hub").join("ffmpeg")
}

/// `ffmpeg` o `ffprobe`, sin ventana.
pub fn tool(name: &str) -> Command {
    let own = default_dir().join(format!("{name}.exe"));
    let mut command = if own.is_file() { Command::new(own) } else { Command::new(name) };
    command.creation_flags(NO_WINDOW);
    command
}

pub fn has_ffmpeg() -> bool {
    ["ffmpeg", "ffprobe"].iter().all(|name| tool(name).arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()))
}

/// Saca de un .zip los archivos que hacen falta. `last` va al final: si ese está, están todos (un corte a la mitad se vuelve a bajar).
pub(crate) fn unpack(zip: &Path, to: &Path, wanted: impl Fn(&str) -> bool, last: &str) -> Result<(), String> {
    let file = std::fs::File::open(zip).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
        let name = entry.name().map_err(|e| e.to_string())?.rsplit(['/', '\\']).next().unwrap_or("").to_string();
        if wanted(&name) && !names.contains(&name) {
            let mut out = std::fs::File::create(to.join(format!("{name}.part"))).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            names.push(name);
        }
    }
    names.sort_by_key(|name| name == last);
    for name in names {
        crate::store::replace_file(&to.join(format!("{name}.part")), &to.join(&name)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Baja ffmpeg a `dir`. `progress` va de 0 a 1.
pub async fn install(dir: &Path, progress: impl Fn(f64)) -> Result<(), String> {
    tokio::fs::create_dir_all(dir).await.map_err(|e| format!("No se pudo crear la carpeta: {e}"))?;
    let zip = dir.join("ffmpeg.zip");
    crate::tts_external::download_checked(URL, &zip, Some(SHA256), &|f| progress(f * 0.97)).await.map_err(|e| format!("No se pudo bajar ffmpeg: {e}"))?;
    let (from, to) = (zip.clone(), dir.to_path_buf());
    let result = tokio::task::spawn_blocking(move || unpack(&from, &to, |name| TOOLS.contains(&name), TOOLS[0])).await.map_err(|e| e.to_string())?;
    let _ = tokio::fs::remove_file(&zip).await;
    result?;
    if TOOLS.iter().any(|name| !dir.join(name).is_file()) {
        return Err("El paquete de ffmpeg no trae lo que hace falta.".to_string());
    }
    progress(1.0);
    Ok(())
}

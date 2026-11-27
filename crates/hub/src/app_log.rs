//! Registro de la app en un archivo, como `app/hub_log.py`: `logs/streamer_hub.log`, que al pasar de
//! 1 MB se guarda como `.1` y empieza de cero. Si el disco falla no pasa nada: el registro nunca
//! puede tirar la app.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const MAX_BYTES: u64 = 1024 * 1024;
pub const FILE_NAME: &str = "streamer_hub.log";

struct Sink {
    path: PathBuf,
    file: Option<File>,
    size: u64,
}

impl Sink {
    fn reopen(&mut self) {
        self.file = OpenOptions::new().create(true).append(true).open(&self.path).ok();
        self.size = self.file.as_ref().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
    }

    fn rotate(&mut self) {
        self.file = None;
        let _ = crate::store::replace_file(&self.path, &self.path.with_extension("log.1"));
        self.reopen();
    }

    fn write(&mut self, bytes: &[u8]) {
        if self.size + bytes.len() as u64 > MAX_BYTES {
            self.rotate();
        }
        if let Some(file) = &mut self.file {
            if file.write_all(bytes).is_ok() {
                self.size += bytes.len() as u64;
            }
        }
    }
}

/// El archivo de registro; las copias escriben en el mismo.
#[derive(Clone)]
pub struct AppLog(Arc<Mutex<Sink>>);

impl AppLog {
    /// Abre el registro en esa carpeta y anota el arranque.
    pub fn open(dir: &Path, version: &str) -> Self {
        let _ = std::fs::create_dir_all(dir);
        let mut sink = Sink { path: dir.join(FILE_NAME), file: None, size: 0 };
        sink.reopen();
        sink.write(format!("\n===== Streamer Hub {version} =====\n").as_bytes());
        AppLog(Arc::new(Mutex::new(sink)))
    }

    fn line(&self, content: &str) {
        if let Ok(mut sink) = self.0.lock() {
            sink.write(content.as_bytes());
        }
    }

    /// Anota los errores que cierran la app, además de lo que ya hacía Rust con ellos.
    pub fn catch_panics(&self) {
        let log = self.clone();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            log.line(&format!("ERROR inesperado: {info}\n{}\n", std::backtrace::Backtrace::force_capture()));
            previous(info);
        }));
    }
}

impl Write for AppLog {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Ok(mut sink) = self.0.lock() {
            sink.write(bytes);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hub_app_log_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn anota_el_arranque_y_lo_que_llega() {
        let dir = folder("arranque");
        let mut log = AppLog::open(&dir, "1.2.3");
        log.write_all(b"hola\n").unwrap();
        let text = std::fs::read_to_string(dir.join(FILE_NAME)).unwrap();
        assert!(text.contains("===== Streamer Hub 1.2.3 ====="));
        assert!(text.ends_with("hola\n"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn al_pasar_el_tope_guarda_una_copia_y_empieza_de_cero() {
        let dir = folder("tope");
        let mut log = AppLog::open(&dir, "1");
        let block = vec![b'x'; 400 * 1024];
        for _ in 0..3 {
            log.write_all(&block).unwrap();
        }
        log.write_all(b"ultimo\n").unwrap();
        let current = std::fs::metadata(dir.join(FILE_NAME)).unwrap().len();
        let old = std::fs::metadata(dir.join("streamer_hub.log.1")).unwrap().len();
        assert!(current <= MAX_BYTES && old <= MAX_BYTES, "{current} {old}");
        assert!(old >= 800 * 1024);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sin_carpeta_para_escribir_no_falla() {
        let dir = folder("invalida");
        std::fs::write(&dir, "soy un archivo").unwrap();
        let mut log = AppLog::open(&dir, "1");
        assert_eq!(log.write(b"nada").unwrap(), 4);
        std::fs::remove_file(&dir).unwrap();
    }
}

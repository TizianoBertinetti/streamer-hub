//! Mete dentro del `.exe` el ícono, los datos de versión y los overlays, así la app anda sola en cualquier PC.

use std::path::{Path, PathBuf};

/// Lo que no viaja con el programa: datos del usuario y el motor de Live2D, que no se puede redistribuir.
const SKIPPED_DIRS: [&str; 3] = ["chars", "speech", "custom"];
const SKIPPED_FILES: [&str; 1] = ["live2dcubismcore.min.js"];
const POLICY: &str = "POLITICA_DE_DATOS.md";

fn walk(dir: &Path, base: &Path, files: &mut Vec<(String, PathBuf)>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if !SKIPPED_DIRS.contains(&name.as_str()) {
                walk(&path, base, files);
            }
        } else if !SKIPPED_FILES.contains(&name.as_str()) {
            let relative = path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            files.push((relative, path));
        }
    }
}

/// FNV-1a: cambia si cambia cualquier archivo, para volver a extraerlos.
fn stamp(files: &[(String, PathBuf)]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (name, path) in files {
        for byte in name.bytes().chain(std::fs::read(path).unwrap_or_default()) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

fn embed_overlays() {
    println!("cargo:rerun-if-env-changed=HUB_EMBED_BACKEND");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    // Todo vive en `backend/` del repo; HUB_EMBED_BACKEND usa otra carpeta (por ejemplo, para probar)
    let backend = std::env::var("HUB_EMBED_BACKEND").map(PathBuf::from).unwrap_or_else(|_| manifest.join("../../backend"));
    let mut files = Vec::new();
    let tools = backend.join("tools.json");
    println!("cargo:rerun-if-changed={}", tools.display());
    if tools.is_file() {
        files.push(("tools.json".to_string(), tools));
        // Los overlays (`public*`), los efectos y el mod del Chaos Mod (`assets`) y la política de datos
        let policy = backend.join(POLICY);
        println!("cargo:rerun-if-changed={}", policy.display());
        if policy.is_file() {
            files.push((POLICY.to_string(), policy));
        }
        let mut folders: Vec<_> = std::fs::read_dir(&backend).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("public") || n == "assets")).collect();
        folders.sort();
        for folder in folders {
            walk(&folder, &backend, &mut files);
        }
    } else {
        println!("cargo:warning=No encontré {}: el exe sale sin overlays", tools.display());
    }
    let mut code = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (name, path) in &files {
        code.push_str(&format!("    ({name:?}, include_bytes!({:?})),\n", path.display().to_string()));
    }
    code.push_str(&format!("];\npub const STAMP: u64 = {};\n", stamp(&files)));
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("overlays.rs");
    std::fs::write(out, code).expect("no se pudo escribir la lista de overlays");
}

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/streamer_hub.ico");
    // La única versión es la del Cargo.toml del workspace
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let commas = format!("{},{},{},0", env!("CARGO_PKG_VERSION_MAJOR"), env!("CARGO_PKG_VERSION_MINOR"), env!("CARGO_PKG_VERSION_PATCH"));
    let macros = [format!("VERSION_COMMAS={commas}"), format!("VERSION_TEXT=\"{version}\"")];
    embed_resource::compile("app.rc", &macros).manifest_optional().expect("no se pudo incluir el ícono");
    embed_overlays();
}

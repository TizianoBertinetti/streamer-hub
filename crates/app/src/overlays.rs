//! Lo que viene dentro del `.exe` (overlays, efectos y mod del Chaos Mod, política de datos). Se extrae la primera vez
//! (y en cada versión nueva) a la carpeta de datos, y el servidor los sirve desde ahí.

use std::path::{Path, PathBuf};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/overlays.rs"));
}

const STAMP_FILE: &str = ".version";

/// Deja los overlays en `dir` y devuelve esa carpeta.
pub fn extract(dir: &Path) -> Result<PathBuf, String> {
    extract_files(dir, embedded::FILES, embedded::STAMP)
}

fn extract_files(dir: &Path, files: &[(&str, &[u8])], stamp: u64) -> Result<PathBuf, String> {
    if files.is_empty() {
        return Err("Este exe no trae los overlays: falta la carpeta backend (definí HUB_BACKEND).".into());
    }
    let stamp = stamp.to_string();
    let current = std::fs::read_to_string(dir.join(STAMP_FILE)).is_ok_and(|saved| saved == stamp);
    if current && dir.join("tools.json").is_file() {
        return Ok(dir.to_path_buf());
    }
    let failed = |e: std::io::Error| format!("No se pudieron preparar los overlays en {}: {e}", dir.display());
    for (name, bytes) in files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        std::fs::write(&path, bytes).map_err(failed)?;
    }
    std::fs::write(dir.join(STAMP_FILE), stamp).map_err(failed)?;
    Ok(dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trae_los_overlays_sin_los_datos_del_usuario() {
        let names: Vec<&str> = embedded::FILES.iter().map(|(name, _)| *name).collect();
        for needed in ["tools.json", "public_shared/overlay.css", "public/index.html", "public_alerts/index.html", "assets/chaos_effects.json", "assets/chaos_effects_rdr2.json", "assets/mods/rdr2/ChaosMod.asi", "POLITICA_DE_DATOS.md"] {
            assert!(names.contains(&needed), "falta {needed}");
        }
        for name in &names {
            assert!(!name.contains("/chars/") && !name.contains("/speech/") && !name.contains("/custom/") && !name.ends_with("live2dcubismcore.min.js"), "{name}");
        }
    }

    #[test]
    fn se_extraen_una_vez_por_version() {
        let dir = std::env::temp_dir().join(format!("hub_overlays_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let files: &[(&str, &[u8])] = &[("tools.json", b"{}"), ("public_shared/overlay.css", b"a")];
        extract_files(&dir, files, 1).unwrap();
        assert_eq!(std::fs::read(dir.join("public_shared/overlay.css")).unwrap(), b"a");
        // Misma versión: no se vuelve a escribir
        std::fs::write(dir.join("public_shared/overlay.css"), "cambiado").unwrap();
        extract_files(&dir, files, 1).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("public_shared/overlay.css")).unwrap(), "cambiado");
        // Versión nueva: se actualiza
        extract_files(&dir, files, 2).unwrap();
        assert_eq!(std::fs::read(dir.join("public_shared/overlay.css")).unwrap(), b"a");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(extract_files(&dir, &[], 1).is_err());
    }
}

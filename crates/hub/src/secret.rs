//! Secretos cifrados con DPAPI de Windows, atados al usuario que los guardó (`app/secret_store.py`).
//! Usa el mismo formato que la app en Python: `dpapi:<base64>`.

use base64::Engine as _;

const PREFIX: &str = "dpapi:";
const ENTROPY: &[u8] = b"streamer-hub";

#[cfg(windows)]
fn transform(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

    let blob = |bytes: &[u8]| CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() };
    let (input, entropy) = (blob(data), blob(ENTROPY));
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: los blobs apuntan a datos vivos durante la llamada y Windows no los modifica.
    let done = unsafe {
        if encrypt {
            CryptProtectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        }
    };
    done.ok()?;
    // SAFETY: Windows reservó `cbData` bytes en `pbData`; se copian y se liberan una sola vez.
    unsafe {
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Some(bytes)
    }
}

/// Texto -> `dpapi:<base64>`. Vacío queda vacío. Si no se puede cifrar, devuelve vacío: nunca texto plano.
pub fn protect(value: &str) -> String {
    if value.is_empty() || value.starts_with(PREFIX) {
        return value.to_string();
    }
    transform(value.as_bytes(), true).map_or_else(String::new, |bytes| format!("{PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Al revés. Un valor viejo en texto plano se devuelve igual; si es de otra PC u otro usuario, vacío.
pub fn reveal(value: &str) -> String {
    let Some(encoded) = value.strip_prefix(PREFIX) else { return value.to_string() };
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()
        .and_then(|bytes| transform(&bytes, false))
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
}

/// Guarda un JSON entero cifrado. Si no se puede cifrar, no escribe nada: nunca queda en texto plano.
pub fn save_json(path: &std::path::Path, value: &serde_json::Value) -> Result<(), String> {
    let text = protect(&value.to_string());
    if text.is_empty() {
        return Err("No se pudieron cifrar los datos.".to_string());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, text).map_err(|e| e.to_string())?;
    crate::store::replace_file(&temp, path).map_err(|e| e.to_string())
}

/// Lee un JSON cifrado. Si falta, está dañado o es de otra PC, devuelve un objeto vacío.
pub fn load_json(path: &std::path::Path) -> serde_json::Value {
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&reveal(text.trim())).ok()).unwrap_or_else(|| serde_json::json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cifra_y_descifra() {
        let saved = protect("clave secreta");
        assert!(saved.starts_with(PREFIX) && !saved.contains("clave"));
        assert_eq!(reveal(&saved), "clave secreta");
    }

    #[test]
    fn el_archivo_queda_cifrado() {
        let path = std::env::temp_dir().join(format!("hub_secret_{}.json", std::process::id()));
        save_json(&path, &serde_json::json!({ "token": "muy-secreto" })).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("muy-secreto"));
        assert_eq!(load_json(&path)["token"], "muy-secreto");
        std::fs::remove_file(&path).unwrap();
        assert_eq!(load_json(&path), serde_json::json!({}));
    }

    #[test]
    fn respeta_lo_vacio_y_lo_viejo() {
        assert_eq!(protect(""), "");
        assert_eq!(reveal("texto plano"), "texto plano");
        assert_eq!(reveal("dpapi:no-es-base64!"), "");
    }
}

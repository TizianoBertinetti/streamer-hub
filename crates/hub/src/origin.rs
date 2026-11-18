//! Quién puede hablar con el servidor local (C-01 de la auditoría). Port de `backend/origin.js`.
//!
//! El servidor escucha solo en 127.0.0.1, pero eso no alcanza: cualquier página abierta en el
//! navegador del streamer puede conectarse a ws://127.0.0.1:<puerto>. Los navegadores siempre
//! mandan el Origin de la página, así que se aceptan solo las páginas servidas por este mismo
//! servidor (los overlays de OBS) y los clientes sin Origin. "null" no se acepta: lo manda también
//! un iframe con sandbox de cualquier sitio.
//!
//! Contra el DNS rebinding también se exige que el Host sea el nuestro: el navegador manda el
//! nombre de la web atacante, nunca 127.0.0.1.

const LOCAL_NAMES: [&str; 2] = ["127.0.0.1", "localhost"];

/// Separa "host:puerto" y valida que el host sea local y el puerto, uno de los nuestros.
fn local_with_port(authority: &str, ports: &[u16]) -> bool {
    let Some((host, port)) = authority.rsplit_once(':') else {
        return false;
    };
    if !LOCAL_NAMES.contains(&host.to_ascii_lowercase().as_str()) {
        return false;
    }
    port.parse::<u16>().map(|p| ports.contains(&p)).unwrap_or(false)
}

/// Sin Origin (la app, un cliente nativo) se acepta; si viene, tiene que ser
/// `http://127.0.0.1:<puerto propio>` o `http://localhost:<puerto propio>`.
pub fn is_allowed_origin(origin: Option<&str>, ports: &[u16]) -> bool {
    let origin = match origin {
        None => return true,
        Some("") => return true,
        Some(o) => o,
    };
    let Some(rest) = origin.strip_prefix("http://") else {
        return false;
    };
    // Un Origin no lleva ruta; si la trae, no es un Origin válido.
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.contains('/') || rest.contains('@') {
        return false;
    }
    local_with_port(rest, ports)
}

/// El Host tiene que ser 127.0.0.1 o localhost con uno de nuestros puertos.
pub fn is_allowed_host(host: Option<&str>, ports: &[u16]) -> bool {
    match host {
        Some(h) if !h.is_empty() => !h.contains('/') && !h.contains('@') && local_with_port(h, ports),
        _ => false,
    }
}

/// Comparación en tiempo constante; un token vacío nunca coincide.
pub fn token_matches(given: Option<&str>, token: &str) -> bool {
    let Some(given) = given else { return false };
    if token.is_empty() || given.len() != token.len() {
        return false;
    }
    given
        .bytes()
        .zip(token.bytes())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORTS: [u16; 3] = [3000, 3001, 3002];

    #[test]
    fn la_app_sin_origin_puede_conectarse() {
        assert!(is_allowed_origin(None, &PORTS));
        assert!(is_allowed_origin(Some(""), &PORTS));
    }

    #[test]
    fn los_overlays_servidos_por_la_app_pueden_conectarse() {
        assert!(is_allowed_origin(Some("http://127.0.0.1:3000"), &PORTS));
        assert!(is_allowed_origin(Some("http://localhost:3002"), &PORTS));
    }

    #[test]
    fn una_pagina_de_internet_no_puede_conectarse() {
        assert!(!is_allowed_origin(Some("https://sitio-malo.com"), &PORTS));
        assert!(!is_allowed_origin(Some("http://evil.127.0.0.1.nip.io:3000"), &PORTS));
        assert!(!is_allowed_origin(Some("null"), &PORTS));
        assert!(!is_allowed_origin(Some("http://user@127.0.0.1:3000"), &PORTS));
    }

    #[test]
    fn otro_programa_local_en_otro_puerto_no_puede_conectarse() {
        assert!(!is_allowed_origin(Some("http://127.0.0.1:8080"), &PORTS));
        assert!(!is_allowed_origin(Some("https://127.0.0.1:3000"), &PORTS));
    }

    #[test]
    fn solo_host_local_en_puerto_propio_dns_rebinding() {
        assert!(is_allowed_host(Some("127.0.0.1:3000"), &PORTS));
        assert!(is_allowed_host(Some("localhost:3002"), &PORTS));
        assert!(!is_allowed_host(Some("rebind.example:3000"), &PORTS));
        assert!(!is_allowed_host(Some("127.0.0.1.nip.io:3000"), &PORTS));
        assert!(!is_allowed_host(Some("127.0.0.1:8080"), &PORTS));
        assert!(!is_allowed_host(Some("127.0.0.1"), &PORTS));
        assert!(!is_allowed_host(None, &PORTS));
        assert!(!is_allowed_host(Some(""), &PORTS));
    }

    #[test]
    fn el_token_tiene_que_coincidir_exacto() {
        assert!(token_matches(Some("abc123"), "abc123"));
        assert!(!token_matches(Some("abc124"), "abc123"));
        assert!(!token_matches(Some("abc"), "abc123"));
        assert!(!token_matches(None, "abc123"));
        assert!(!token_matches(Some(""), ""));
    }
}

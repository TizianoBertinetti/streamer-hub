//! Aviso de versión nueva: le pregunta a GitHub cuál es la última release publicada. No manda ningún dato
//! (solo el pedido, con el nombre del programa como exige GitHub), se puede apagar en Ajustes y, sin red o
//! sin releases, no dice nada.

use serde_json::Value;
use std::time::Duration;

pub const LATEST_URL: &str = "https://api.github.com/repos/TizianoBertinetti/streamer-hub/releases/latest";
/// La página de descargas que abre el aviso.
pub const RELEASES_URL: &str = "https://github.com/TizianoBertinetti/streamer-hub/releases/latest";
/// Clave de los ajustes. Sin cargar, el aviso está prendido.
pub const SETTING: &str = "check_updates";

pub fn enabled(settings: &Value) -> bool {
    settings[SETTING].as_bool().unwrap_or(true)
}

/// «v1.2.3» o «1.2.3». Lo que no tiene esa forma (por ejemplo una beta) no se compara.
fn version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.').map(|part| part.parse::<u64>().ok());
    let found = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(found)
}

/// La versión de la respuesta de GitHub, si es una release publicada y más nueva que `current`.
pub fn newer_release(current: &str, release: &Value) -> Option<String> {
    if release["draft"].as_bool() == Some(true) || release["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let latest = version(release["tag_name"].as_str()?)?;
    (latest > version(current)?).then(|| format!("{}.{}.{}", latest.0, latest.1, latest.2))
}

async fn fetch(url: &str, current: &str) -> Option<String> {
    let client = reqwest::Client::builder().user_agent("StreamerHub").timeout(Duration::from_secs(10)).build().ok()?;
    let release: Value = client.get(url).send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
    newer_release(current, &release)
}

/// La versión nueva publicada, o `None` si no hay, no se pudo consultar o no hay releases.
pub async fn check(current: &str) -> Option<String> {
    fetch(LATEST_URL, current).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn avisa_solo_de_releases_publicadas_y_mas_nuevas() {
        let release = |tag: &str| json!({ "tag_name": tag, "draft": false, "prerelease": false });
        assert_eq!(newer_release("0.1.0", &release("v0.2.0")).as_deref(), Some("0.2.0"));
        assert_eq!(newer_release("0.9.0", &release("0.10.0")).as_deref(), Some("0.10.0"));
        assert_eq!(newer_release("0.1.0", &release("v0.1.0")), None);
        assert_eq!(newer_release("1.0.0", &release("v0.9.9")), None);
        assert_eq!(newer_release("0.1.0", &release("v1.0.0-beta")), None);
        assert_eq!(newer_release("0.1.0", &json!({ "tag_name": "v9.0.0", "draft": true })), None);
        assert_eq!(newer_release("0.1.0", &json!({ "tag_name": "v9.0.0", "prerelease": true })), None);
        assert_eq!(newer_release("0.1.0", &json!({ "message": "Not Found" })), None);
    }

    #[test]
    fn se_puede_apagar() {
        assert!(enabled(&json!({})));
        assert!(!enabled(&json!({ SETTING: false })));
    }

    async fn answer(status: &str, body: &str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/latest", listener.local_addr().unwrap());
        let reply = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0; 2048]).await;
            let _ = socket.write_all(reply.as_bytes()).await;
        });
        url
    }

    #[tokio::test]
    async fn falla_en_silencio_sin_releases_o_sin_red() {
        let url = answer("200 OK", r#"{"tag_name":"v2.0.0"}"#).await;
        assert_eq!(fetch(&url, "0.1.0").await.as_deref(), Some("2.0.0"));
        let url = answer("404 Not Found", r#"{"message":"Not Found"}"#).await;
        assert_eq!(fetch(&url, "0.1.0").await, None);
        assert_eq!(fetch("http://127.0.0.1:1/latest", "0.1.0").await, None);
    }
}

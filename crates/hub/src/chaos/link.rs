//! La conexión con el juego, en una tarea de tokio. El mismo archivo está en StreamerHub y en los Chaos.

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::Value;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinSet;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const RETRY: Duration = Duration::from_secs(2);
/// Un puerto que acepta y no contesta no puede frenar los reintentos.
const CONNECT: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(5) };

#[derive(Debug, Clone, PartialEq)]
pub enum LinkEvent {
    Connected(bool),
    Message(Value),
    Failed(String),
    /// Se rechazó una conexión al puerto de la app (una página web, o un handshake roto).
    Rejected(String),
}

fn parse(text: &str) -> Option<LinkEvent> {
    serde_json::from_str::<Value>(text).ok().filter(Value::is_object).map(LinkEvent::Message)
}

/// Un handshake que no termina no puede dejar colgada la app.
const HANDSHAKE: Duration = Duration::from_secs(5);

/// El mod usa IXWebSocket, que siempre manda `Origin: ws://<servidor>:<puerto>`. Un navegador
/// manda `http(s)://…` o `null`, así que las páginas web quedan afuera.
fn allowed_origin(origin: &str, port: u16) -> bool {
    origin == format!("ws://localhost:{port}") || origin == format!("ws://127.0.0.1:{port}")
}

/// Acepta la conexión, o dice por qué no.
#[allow(clippy::result_large_err)]
async fn accept(stream: TcpStream, port: u16) -> Result<WebSocketStream<TcpStream>, String> {
    let mut refused = None;
    let check = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
        match request.headers().get("origin") {
            Some(origin) if !origin.to_str().is_ok_and(|o| allowed_origin(o, port)) => {
                refused = Some(String::from_utf8_lossy(origin.as_bytes()).chars().take(80).collect::<String>());
                let mut denied = ErrorResponse::new(None);
                *denied.status_mut() = StatusCode::FORBIDDEN;
                Err(denied)
            }
            _ => Ok(response),
        }
    };
    let result = tokio::time::timeout(HANDSHAKE, tokio_tungstenite::accept_hdr_async(stream, check)).await;
    match (result, refused) {
        (Ok(Ok(socket)), _) => Ok(socket),
        (_, Some(origin)) => Err(format!("Se rechazó una conexión desde «{origin}»: parece una página web, no el mod del juego.")),
        (Ok(Err(e)), None) => Err(format!("Falló una conexión al puerto {port}: {e}.")),
        (Err(_), None) => Err(format!("Una conexión al puerto {port} no terminó de presentarse y se cortó.")),
    }
}

/// GTA SA: la app abre el puerto y el mod se conecta. Termina cuando se cierra el canal de salida.
pub async fn serve(port: u16, mut outgoing: UnboundedReceiver<String>, emit: impl Fn(LinkEvent)) {
    let listener = match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => listener,
        Err(e) => {
            emit(LinkEvent::Failed(format!("No se pudo abrir el puerto {port}: {e}. ¿Está abierta la KickChaosGUI u otro programa en ese puerto?")));
            return;
        }
    };
    let mut client: Option<WebSocketStream<TcpStream>> = None;
    // Cada handshake va en su tarea: una conexión muda no frena los mensajes del juego
    let mut handshakes = JoinSet::new();
    // Quien es rechazado suele reintentar: el mismo motivo se avisa una sola vez
    let mut last_rejection = String::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else {
                    // Si Windows se queda sin conexiones, no reintentar sin pausa
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                handshakes.spawn(accept(stream, port));
            }
            Some(finished) = handshakes.join_next() => match finished {
                Ok(Ok(socket)) => {
                    last_rejection.clear();
                    // Si el juego se reconectó queda la conexión nueva, que no sabe nada: se le manda la votación
                    client = Some(socket);
                    emit(LinkEvent::Connected(true));
                }
                Ok(Err(reason)) => {
                    if reason != last_rejection {
                        last_rejection.clone_from(&reason);
                        emit(LinkEvent::Rejected(reason));
                    }
                }
                Err(_) => {}
            },
            order = outgoing.recv() => {
                let Some(text) = order else { break };
                if let Some(socket) = client.as_mut() {
                    let _ = socket.send(Message::text(text)).await;
                }
            }
            message = async { client.as_mut()?.next().await }, if client.is_some() => match message {
                Some(Ok(Message::Text(text))) => {
                    if let Some(event) = parse(text.as_str()) {
                        emit(event);
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                    client = None;
                    emit(LinkEvent::Connected(false));
                }
                _ => {}
            },
        }
    }
    if let Some(mut socket) = client {
        let _ = socket.close(None).await;
    }
}

/// RDR2: el mod abre el puerto y la app se conecta. Reintenta sola hasta lograrlo.
pub async fn connect(port: u16, mut outgoing: UnboundedReceiver<String>, emit: impl Fn(LinkEvent)) {
    let url = format!("ws://127.0.0.1:{port}");
    let mut client: Option<WebSocketStream<MaybeTlsStream<TcpStream>>> = None;
    let mut retry = tokio::time::interval(RETRY);
    loop {
        tokio::select! {
            _ = retry.tick(), if client.is_none() => {
                if let Ok(Ok((socket, _))) = tokio::time::timeout(CONNECT, tokio_tungstenite::connect_async(url.as_str())).await {
                    client = Some(socket);
                    emit(LinkEvent::Connected(true));
                }
            }
            order = outgoing.recv() => {
                let Some(text) = order else { break };
                if let Some(socket) = client.as_mut() {
                    let _ = socket.send(Message::text(text)).await;
                }
            }
            message = async { client.as_mut()?.next().await }, if client.is_some() => match message {
                Some(Ok(Message::Text(text))) => {
                    if let Some(event) = parse(text.as_str()) {
                        emit(event);
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                    client = None;
                    emit(LinkEvent::Connected(false));
                }
                _ => {}
            },
        }
    }
    if let Some(mut socket) = client {
        let _ = socket.close(None).await;
    }
}

/// Con un handshake de verdad por TCP.
#[cfg(test)]
mod tests {
    use super::{connect as connect_to_mod, serve, LinkEvent};
    use futures_util::{SinkExt as _, StreamExt as _};
    use std::time::Duration;
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
    use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
    use tokio_tungstenite::tungstenite::http::HeaderValue;
    use tokio_tungstenite::tungstenite::{Error, Message};

    async fn next<T>(channel: &mut UnboundedReceiver<T>) -> T {
        tokio::time::timeout(Duration::from_secs(5), channel.recv()).await.expect("a tiempo").expect("abierto")
    }

    /// Levanta el servidor de la app en un puerto libre.
    async fn server() -> (u16, UnboundedSender<String>, UnboundedReceiver<LinkEvent>) {
        let port = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("puerto libre").local_addr().expect("dirección").port();
        let (send, outgoing) = unbounded_channel();
        let (events, received) = unbounded_channel();
        tokio::spawn(serve(port, outgoing, move |event| {
            let _ = events.send(event);
        }));
        while tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        (port, send, received)
    }

    async fn connect(port: u16, origin: Option<&str>) -> Result<tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>, Error> {
        let mut request = format!("ws://127.0.0.1:{port}").into_client_request()?;
        if let Some(origin) = origin {
            request.headers_mut().insert("origin", HeaderValue::from_str(origin).expect("cabecera"));
        }
        tokio_tungstenite::connect_async(request).await.map(|(socket, _)| socket)
    }

    /// La sonda de `server` abre y corta una conexión: ese aviso no cuenta.
    async fn next_relevant(events: &mut UnboundedReceiver<LinkEvent>) -> LinkEvent {
        loop {
            match next(events).await {
                LinkEvent::Rejected(reason) if reason.starts_with("Falló") => {}
                event => return event,
            }
        }
    }

    #[tokio::test]
    async fn acepta_al_mod_y_habla_en_los_dos_sentidos() {
        for origin in ["ws://localhost:{port}", "ws://127.0.0.1:{port}"] {
            let (port, send, mut events) = server().await;
            let mut game = connect(port, Some(&origin.replace("{port}", &port.to_string()))).await.expect("el mod entra");
            assert_eq!(next_relevant(&mut events).await, LinkEvent::Connected(true));
            send.send(r#"{"type":"time"}"#.to_string()).expect("canal");
            let got = tokio::time::timeout(Duration::from_secs(5), game.next()).await.expect("a tiempo").expect("abierto").expect("mensaje");
            assert_eq!(got.to_text().expect("texto"), r#"{"type":"time"}"#);
            game.send(Message::text(r#"{"type":"rapid_fire"}"#)).await.expect("envío");
            assert!(matches!(next_relevant(&mut events).await, LinkEvent::Message(data) if data["type"] == "rapid_fire"));
        }
    }

    #[tokio::test]
    async fn una_conexion_muda_no_frena_el_canal() {
        let (port, send, mut events) = server().await;
        let mut game = connect(port, None).await.expect("el mod entra");
        assert_eq!(next_relevant(&mut events).await, LinkEvent::Connected(true));
        let _mute = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("TCP");
        tokio::time::sleep(Duration::from_millis(200)).await;
        send.send(r#"{"type":"time"}"#.to_string()).expect("canal");
        let got = tokio::time::timeout(Duration::from_secs(2), game.next()).await.expect("sin esperar al handshake").expect("abierto").expect("mensaje");
        assert_eq!(got.to_text().expect("texto"), r#"{"type":"time"}"#);
    }

    #[tokio::test]
    async fn una_reconexion_del_juego_se_avisa() {
        let (port, _send, mut events) = server().await;
        let _old = connect(port, None).await.expect("el mod entra");
        assert_eq!(next_relevant(&mut events).await, LinkEvent::Connected(true));
        let _new = connect(port, None).await.expect("el mod vuelve a entrar");
        assert_eq!(next_relevant(&mut events).await, LinkEvent::Connected(true));
    }

    #[tokio::test]
    async fn rechaza_paginas_web_y_avisa() {
        let (port, _send, mut events) = server().await;
        let other_port = format!("ws://localhost:{}", port.wrapping_add(1));
        for origin in ["https://ejemplo.com", "http://localhost:3000", "null", other_port.as_str()] {
            let refused = connect(port, Some(origin)).await;
            assert!(matches!(&refused, Err(Error::Http(response)) if response.status() == 403), "{origin}");
            assert!(matches!(next_relevant(&mut events).await, LinkEvent::Rejected(reason) if reason.contains(origin)), "{origin}");
        }
        // Sin Origin (un programa local, no un navegador) sigue entrando
        connect(port, None).await.expect("sin Origin");
        assert_eq!(next_relevant(&mut events).await, LinkEvent::Connected(true));
    }

    /// Un puerto ocupado por algo que no contesta no deja a la app esperando para siempre.
    #[tokio::test]
    async fn reintenta_si_el_juego_no_contesta() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("puerto libre");
        let port = listener.local_addr().expect("dirección").port();
        let (_send, outgoing) = unbounded_channel();
        let (events, mut received) = unbounded_channel();
        tokio::spawn(connect_to_mod(port, outgoing, move |event| {
            let _ = events.send(event);
        }));
        let (_mute, _) = listener.accept().await.expect("primer intento");
        let (stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept()).await.expect("segundo intento").expect("TCP");
        let _game = tokio_tungstenite::accept_async(stream).await.expect("saludo");
        let event = tokio::time::timeout(Duration::from_secs(5), received.recv()).await.expect("a tiempo");
        assert_eq!(event, Some(LinkEvent::Connected(true)));
    }
}

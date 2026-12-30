//! Lienzo: chat, alertas, textos e imágenes en una sola fuente de OBS. El editor es la página del overlay
//! con `?edit=1`; guarda a través de la ventana, así el servidor local sigue sin aceptar escrituras.

use crate::app::App;
use crate::orders::NetCommand;
use serde_json::Value;

/// La escena pasa siempre por `hub::canvas::normalize`.
pub fn act(app: &App, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "guardar" => {
            let scene = app.config.save_canvas(&args["escena"])?;
            let _ = app.net.send(NetCommand::OverlayState(hub::canvas::EVENT, scene));
            Ok(Value::Null)
        }
        _ => Err(format!("Acción desconocida: {name}")),
    }
}

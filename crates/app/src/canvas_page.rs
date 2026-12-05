//! Lienzo: chat, alertas, textos e imágenes en una sola fuente de OBS (`docs/specs/002-lienzo.md`).
//!
//! El editor es la página del lienzo con `?edit=1`, abierta sin marco en el panel web. Guarda por el canal
//! interno de WebView2: el servidor local sigue sin aceptar escrituras. Todo lo que llega pasa por
//! `hub::canvas::normalize`.

use crate::kit::*;
use crate::settings_page::{obs_link_panel, NetCommand};
use crate::theme::*;
use crate::webview::{self, Reply};
use crate::Ui;
use creamui_core::layout::{Dimension, Size as LayoutSize, Style};
use creamui_core::BoxedWidget;
use creamui_widgets::layout::column;
use creamui_widgets::RawView;
use hub::config::Config;
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

/// La dirección del editor dentro de la app, a partir de la del lienzo para OBS.
pub fn editor_url(base: &str) -> String {
    format!("{base}?edit=1")
}

/// Solo el editor del lienzo puede usar el canal interno: cualquier otra página o dirección se ignora.
fn is_editor(page: &str, base: &str) -> bool {
    let Some(rest) = page.strip_prefix(base) else { return false };
    let rest = rest.split('#').next().unwrap_or("");
    matches!(rest, "?edit=1" | "index.html?edit=1")
}

/// Un texto como literal de JavaScript (JSON escapa comillas y saltos de línea).
fn js_string(text: &str) -> String {
    Value::String(text.into()).to_string().replace('<', "\\u003c")
}

/// Conecta el canal interno con los ajustes. `base` es la dirección del lienzo (`http://127.0.0.1:3011/`).
pub fn install(config: Arc<Config>, net: UnboundedSender<NetCommand>, base: String) {
    webview::set_ipc_handler(Arc::new(move |page: &str, body: &str, reply: Reply| {
        if !is_editor(page, &base) {
            tracing::warn!("Mensaje del canal interno ignorado: no viene del editor del lienzo");
            return;
        }
        let Ok(message) = serde_json::from_str::<Value>(body) else { return };
        match message["type"].as_str() {
            Some("save") => match config.save_canvas(&message["scene"]) {
                Ok(scene) => {
                    let _ = net.send(NetCommand::OverlayState(hub::canvas::EVENT, scene));
                }
                Err(e) => reply.eval(format!("window.HubEditor && HubEditor.failed({})", js_string(&e))),
            },
            // El diálogo de archivos bloquea: va en su propio hilo, no en el de WebView2
            Some("pick_image") => {
                let store = config.store.dir().to_path_buf();
                std::thread::spawn(move || {
                    let types: Vec<&str> = hub::canvas::IMAGE_TYPES.to_vec();
                    let Some(file) = rfd::FileDialog::new().set_title("Elegir imagen para el lienzo").add_filter("Imágenes", &types).pick_file() else {
                        reply.eval("window.HubEditor && HubEditor.failed('')".into());
                        return;
                    };
                    let script = match hub::canvas::import_image(&store, &file) {
                        Ok(name) => format!("window.HubEditor && HubEditor.picked({})", js_string(&name)),
                        Err(e) => format!("window.HubEditor && HubEditor.failed({})", js_string(&e)),
                    };
                    reply.eval(script);
                });
            }
            _ => {}
        }
    }));
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Ok(settings) = &ui.settings else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let base = settings.overlay_url("canvas");
    let top = vec![
        obs_link_panel(settings, "canvas"),
        note("Usalo como una fuente de navegador de 1920×1080. Arrastrá los elementos para ubicarlos; los cambios llegan a OBS al instante. Supr borra, Ctrl+D duplica y Ctrl+Z deshace."),
    ];
    let style = Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) },
        ..column(10.0)
    };
    let body: Vec<BoxedWidget> = vec![Box::new(RawView::new(column(8.0)).with_children(top)), ui.web.slot(webview::direct_url(&editor_url(&base)))];
    Box::new(RawView::new(pad(style, 16.0, 16.0, 16.0, 16.0)).with_children(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const BASE: &str = "http://127.0.0.1:3011/";

    #[test]
    fn solo_el_editor_del_lienzo_usa_el_canal() {
        assert!(is_editor(&editor_url(BASE), BASE));
        assert!(is_editor("http://127.0.0.1:3011/index.html?edit=1", BASE));
        assert!(!is_editor("http://127.0.0.1:3011/", BASE));
        assert!(!is_editor("http://127.0.0.1:3000/?edit=1", BASE));
        assert!(!is_editor("http://127.0.0.1:3011/otra.html?edit=1", BASE));
        assert!(!is_editor("http://127.0.0.1:30111/?edit=1", BASE));
        assert!(!is_editor("data:text/html,<p>", BASE));
    }

    #[test]
    fn los_textos_para_la_pagina_van_escapados() {
        assert!(!js_string("</script>").contains('<'));
        assert_eq!(js_string("a'b\"c"), r#""a'b\"c""#);
        assert_eq!(json!(js_string("x")), json!("\"x\""));
    }
}

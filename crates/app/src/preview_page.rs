//! La vista previa de un overlay, al costado de su herramienta (botón «Vista previa»).

use crate::kit::*;
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::{Dimension, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Styled as _};
use creamui_widgets::layout::column;
use creamui_widgets::RawView;

const WIDTH: f32 = 420.0;

/// El texto que acompaña a cada vista previa.
fn hint(key: &str) -> Option<&'static str> {
    match key {
        "aichar" => Some("Apagá el sonido si también tenés OBS abierto: se escucharía doble."),
        "alerts" => Some("Así se ve el overlay en OBS. Probá una alerta desde el Panel."),
        "emotes" => Some("Vista previa del overlay. Usá «Probar combo» y «Probar lluvia» en el Panel."),
        "nowplaying" => Some("Vista previa del overlay. Usá «Mostrar ahora» en el Panel."),
        "subathon" => Some("Vista previa del overlay. Sumá tiempo a mano en el Panel para ver la animación."),
        "themes" => Some("Los cambios también llegan a OBS. La alerta de prueba sale en todas las fuentes."),
        _ => None,
    }
}

pub fn has_preview(key: &str) -> bool {
    hint(key).is_some()
}

/// La dirección de la página: las alertas se ven tal cual salen en OBS.
fn page_url(base: &str, key: &str, sound: bool) -> String {
    match key {
        "alerts" => base.to_string(),
        "aichar" if sound => format!("{base}?preview=1&sound=1"),
        _ => format!("{base}?preview=1"),
    }
}

pub fn side(ui: &Ui, key: &str) -> BoxedWidget {
    // En Temas se elige qué overlay mirar
    let shown = if key == "themes" { ui.themes.as_ref().map_or_else(String::new, |page| page.preview_id()) } else { key.to_string() };
    let base = ui.settings.as_ref().map(|form| form.overlay_url(&shown)).unwrap_or_default();
    let sound = ui.preview_sound.get();
    let mut body = Vec::new();
    if let (true, Some(page)) = (key == "themes", &ui.themes) {
        let mut controls = vec![page.preview_picker()];
        if let (true, Ok(form)) = (shown == "alerts", &ui.settings) {
            let form = form.clone();
            controls.push(small_button("Probar alerta", Kind::Normal, move || form.test_alert("Uplifto")));
        }
        body.push(line(8.0, controls));
    }
    if key == "aichar" {
        let toggle = ui.preview_sound.clone();
        body.push(check("Con sonido", sound, move || toggle.set(!sound)));
    }
    body.extend(hint(key).map(note));
    body.push(ui.web.slot(page_url(&base, &shown, sound)));
    let style = pad(
        Style {
            size: LayoutSize { width: Dimension::Length(WIDTH), height: Dimension::Percent(1.0) },
            flex_shrink: 0.0,
            ..column(8.0)
        },
        12.0,
        12.0,
        12.0,
        12.0,
    );
    Box::new(RawView::new(style).background(pal().panel).border(pal().line, 1.0).with_children(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_overlay_abre_su_pagina() {
        let base = "http://127.0.0.1:3010/";
        assert_eq!(page_url(base, "alerts", false), base);
        assert_eq!(page_url(base, "emotes", false), "http://127.0.0.1:3010/?preview=1");
        assert_eq!(page_url(base, "aichar", false), "http://127.0.0.1:3010/?preview=1");
        assert_eq!(page_url(base, "aichar", true), "http://127.0.0.1:3010/?preview=1&sound=1");
    }

    #[test]
    fn que_herramientas_tienen_vista_previa() {
        let mut keys: Vec<&str> = crate::tools::tools().map(|t| t.key).filter(|k| has_preview(k)).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["aichar", "alerts", "emotes", "nowplaying", "subathon", "themes"]);
    }
}

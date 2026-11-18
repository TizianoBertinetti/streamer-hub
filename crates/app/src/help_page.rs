//! La ayuda de cada herramienta: se abre con el botón «Ayuda» del encabezado.

use crate::help_texts::sheet;
use crate::kit::*;
use crate::pages::scroll_page;
use crate::theme::*;
use creamui_core::{BoxedWidget, Styled as _};
use creamui_widgets::ScrollController;

/// Un bloque de una hoja de ayuda.
pub enum Doc {
    Heading(&'static str),
    Text(&'static str),
    Steps(&'static [&'static str]),
    Bullets(&'static [&'static str]),
    Note(&'static str),
}

/// Saca las marcas de negrita, cursiva y código: la ventana muestra el texto liso.
fn plain(content: &str) -> String {
    content.chars().filter(|c| !matches!(c, '*' | '`')).collect()
}

fn block(doc: &Doc, body: &mut Vec<BoxedWidget>) {
    let item = |content: String| paragraph(content, pal().ink, 13.0);
    match doc {
        Doc::Heading(title) => body.push(Box::new(label(plain(title), pal().ink, 19.0).font_family(F_DISPLAY))),
        Doc::Text(content) => body.push(item(plain(content))),
        Doc::Note(content) => body.push(note(plain(content))),
        Doc::Steps(steps) => body.extend(steps.iter().enumerate().map(|(i, step)| item(format!("{}. {}", i + 1, plain(step))))),
        Doc::Bullets(bullets) => body.extend(bullets.iter().map(|bullet| item(format!("・{}", plain(bullet))))),
    }
}

pub fn has_help(key: &str) -> bool {
    sheet(key).is_some()
}

pub fn page(key: &str, scroll: &ScrollController) -> BoxedWidget {
    let mut body = Vec::new();
    for doc in sheet(key).unwrap_or_default() {
        block(doc, &mut body);
    }
    scroll_page(scroll, vec![rows(10.0, body)])
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOOLS: [&str; 13] = ["multichat", "tts", "aichar", "alerts", "videoshare", "emotes", "nowplaying", "community", "subathon", "chaos", "kickplays", "points", "clipper"];

    #[test]
    fn las_trece_herramientas_tienen_ayuda() {
        for key in TOOLS {
            assert!(sheet(key).is_some_and(|docs| docs.len() >= 4), "{key}");
        }
        assert!(!has_help("settings"));
    }

    #[test]
    fn el_texto_sale_sin_marcas() {
        assert_eq!(plain("En **OBS**: *Fuente* con `!play <link>`"), "En OBS: Fuente con !play <link>");
    }
}

//! Primer arranque: un asistente de cuatro pasos, como `app/welcome_ui.py`. Se abre una sola vez, si no
//! hay ningún usuario cargado, y cualquier paso se puede saltear.

use crate::kit::*;
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::{AlignItems, Dimension, JustifyContent, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Styled as _};
use creamui_reactive::Signal;
use creamui_widgets::layout::column;
use creamui_widgets::{RawView, TextController};

const STEPS: usize = 4;
const WIDTH: f32 = 640.0;
const LABEL_WIDTH: f32 = 110.0;

type Notice = Signal<Option<(Light, String)>>;

#[derive(Clone)]
pub struct Welcome {
    pub open: Signal<bool>,
    step: Signal<usize>,
    user: TextController,
    channel: Notice,
    obs_tried: Signal<bool>,
    alert: Notice,
}

fn clean(user: &str) -> String {
    user.trim().trim_start_matches('@').to_string()
}

/// Qué decir según lo que contestó Kick: existe, no existe o no se pudo saber.
fn channel_notice(user: &str, found: Option<bool>) -> (Light, String) {
    match found {
        Some(true) => (Light::Ok, format!("○ Canal encontrado: {user}.")),
        Some(false) => (Light::Error, format!("× No existe el canal «{user}» en Kick.")),
        None => (Light::Warn, "△ No se pudo consultar Kick ahora. Podés seguir igual: el chat reintenta solo.".to_string()),
    }
}

impl Welcome {
    pub fn new(open: bool) -> Self {
        Welcome {
            open: Signal::new(open),
            step: Signal::new(0),
            user: TextController::new(""),
            channel: Signal::new(None),
            obs_tried: Signal::new(false),
            alert: Signal::new(None),
        }
    }

    /// Kick contestó si el canal existe.
    pub fn on_probe(&self, user: &str, found: Option<bool>) {
        if clean(&self.user.value()) == user {
            self.channel.set(Some(channel_notice(user, found)));
        }
    }

    fn probe(&self, ui: &Ui) {
        let user = clean(&self.user.value());
        if user.is_empty() {
            self.channel.set(Some((Light::Warn, "△ Escribí tu usuario.".to_string())));
            return;
        }
        self.channel.set(Some((Light::Idle, format!("Buscando a «{user}» en Kick…"))));
        if let Ok(form) = &ui.settings {
            form.probe_kick(user);
        }
    }

    /// Guarda el canal al salir del primer paso. Si no se puede, se queda ahí mostrando por qué.
    fn save_user(&self, ui: &Ui) -> bool {
        let user = clean(&self.user.value());
        let Ok(form) = &ui.settings else { return true };
        if user.is_empty() {
            return true;
        }
        match form.save_kick(&user) {
            Ok(()) => true,
            Err(e) => {
                self.channel.set(Some((Light::Error, e)));
                false
            }
        }
    }

    fn next(&self, ui: &Ui) {
        let step = self.step.peek();
        if step == 0 && !self.save_user(ui) {
            return;
        }
        if step + 1 == STEPS {
            self.open.set(false);
        } else {
            self.step.set(step + 1);
        }
    }

    fn send_alert(&self, ui: &Ui) {
        if ui.server.peek() != Some(true) {
            self.alert.set(Some((Light::Warn, "△ El servidor local todavía no arrancó: probá en unos segundos.".to_string())));
            return;
        }
        if let Ok(form) = &ui.settings {
            let user = clean(&self.user.value());
            form.test_alert(if user.is_empty() { "UsuarioDePrueba" } else { &user });
            self.alert.set(Some((Light::Ok, "○ Alerta enviada: mirá OBS.".to_string())));
        }
    }
}

fn notice_line(notice: &Notice) -> Option<BoxedWidget> {
    notice.get().map(|(light, content)| {
        let color = match light {
            Light::Ok => pal().ok_ink,
            Light::Warn => pal().warn_ink,
            Light::Error => pal().err_ink,
            Light::Idle => pal().ink_2,
        };
        paragraph(content, color, 12.0)
    })
}

fn intro(content: &str) -> BoxedWidget {
    paragraph(content, pal().ink_2, 13.0)
}

fn row_of(name: &str, field: BoxedWidget) -> BoxedWidget {
    form_row(Box::new(label(name, pal().ink_2, 13.0)), LABEL_WIDTH, field)
}

fn channel_step(ui: &Ui, page: &Welcome) -> BoxedWidget {
    let (on_enter, on_click) = ((page.clone(), ui.clone()), (page.clone(), ui.clone()));
    let mut body = vec![
        intro("Escribí tu usuario de Kick para conectar el chat. Las otras plataformas (TikTok, Twitch, YouTube) se cargan después en Chat → Panel."),
        line(
            6.0,
            vec![
                submit_field(&page.user, "usuario de Kick", Dimension::Percent(1.0), move || on_enter.0.probe(&on_enter.1)),
                button("Probar", Kind::Normal, move || on_click.0.probe(&on_click.1)),
            ],
        ),
    ];
    body.extend(notice_line(&page.channel));
    panel("Tu canal", body)
}

fn obs_step(ui: &Ui, page: &Welcome) -> BoxedWidget {
    let mut body = vec![intro("Para que el Control Deck, las reglas y el Clipper manejen OBS: en OBS abrí Herramientas → Ajustes del servidor WebSocket, tildá «Habilitar servidor WebSocket» y copiá la contraseña (botón «Mostrar información de conexión»).")];
    if let Some(deck) = &ui.deck {
        let (port, password) = deck.link_fields();
        body.push(row_of("Puerto", text_field(&port, "4455", Dimension::Length(110.0))));
        body.push(row_of("Contraseña", password_field(&password, "la contraseña que muestra OBS", Dimension::Percent(1.0))));
        let (link, tried) = (deck.clone(), page.obs_tried.clone());
        body.push(line(8.0, vec![button("Probar conexión", Kind::Normal, move || {
            link.link_now();
            tried.set(true);
        })]));
        if deck.is_connected() {
            body.push(status_text(true, "○ Conectado a OBS."));
        } else if page.obs_tried.get() {
            body.push(paragraph("Conectando… Si no conecta, fijate que OBS esté abierto y que la contraseña sea la que muestra OBS.", pal().warn_ink, 12.0));
        }
    }
    body.push(note("Sin OBS abierto se puede seguir: se conecta solo cuando lo abras."));
    panel("OBS", body)
}

fn overlays_step(ui: &Ui) -> BoxedWidget {
    let mut body = vec![intro("En OBS, agregá cada link como Fuente → Navegador (1920×1080). El chat y las alertas son los más usados; los demás están en Ajustes → Puertos y fuentes para OBS.")];
    if let Ok(form) = &ui.settings {
        body.extend(form.welcome_links(&[("multichat", "Chat"), ("alerts", "Alertas")]));
    }
    panel("Los overlays en OBS", body)
}

fn test_step(ui: &Ui, page: &Welcome) -> BoxedWidget {
    let (owner, app) = (page.clone(), ui.clone());
    let mut body = vec![
        intro("Mandá una alerta de prueba: si los overlays están en OBS, se tiene que ver en la escena."),
        line(8.0, vec![button("Mandar alerta de prueba", Kind::Normal, move || owner.send_alert(&app))]),
    ];
    body.extend(notice_line(&page.alert));
    panel("Probar", body)
}

pub fn page(ui: &Ui, page: &Welcome) -> BoxedWidget {
    let step = page.step.get().min(STEPS - 1);
    let body = match step {
        0 => channel_step(ui, page),
        1 => obs_step(ui, page),
        2 => overlays_step(ui),
        _ => test_step(ui, page),
    };
    let skip = page.open.clone();
    let mut actions = vec![button("Ahora no", Kind::Ghost, move || skip.set(false)), spacer()];
    if step > 0 {
        let back = page.step.clone();
        actions.push(button("Atrás", Kind::Ghost, move || back.set(step - 1)));
    }
    let (owner, app) = (page.clone(), ui.clone());
    actions.push(button(if step + 1 == STEPS { "Empezar" } else { "Siguiente" }, Kind::Primary, move || owner.next(&app)));
    let card = Style { size: LayoutSize { width: Dimension::Length(WIDTH), height: Dimension::Auto }, flex_shrink: 0.0, ..column(GAP) };
    let card = RawView::new(card)
        .child(Box::new(label("Primeros pasos", pal().ink, 28.0).font_family(F_DISPLAY)))
        .child(Box::new(label(format!("Paso {} de {STEPS}", step + 1), pal().ink_3, 13.0)))
        .child(body)
        .child(line(8.0, actions))
        .child(note("Cada herramienta tiene un botón «Ayuda», arriba a la derecha, que explica cómo se usa."));
    let outer = Style {
        flex_grow: 1.0,
        size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Percent(1.0) },
        justify_content: Some(JustifyContent::Center),
        align_items: Some(AlignItems::Center),
        ..column(0.0)
    };
    Box::new(RawView::new(outer).background(pal().paper).child(Box::new(card)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limpia_el_usuario() {
        assert_eq!(clean("  @uplifto "), "uplifto");
    }

    #[test]
    fn explica_lo_que_contesto_kick() {
        assert_eq!(channel_notice("a", Some(true)).0 as u8, Light::Ok as u8);
        assert!(channel_notice("a", Some(false)).1.contains("No existe"));
        assert!(channel_notice("a", None).1.contains("Podés seguir"));
    }
}

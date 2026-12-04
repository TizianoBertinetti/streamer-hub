//! Chat → Apariencia: cómo se ve el chat en OBS, con la vista previa al lado (`docs/specs/001-chat-nuevo.md`).

use crate::kit::*;
use crate::section_form::{field, SectionForm};
use crate::settings_page::NetCommand;
use crate::smooth::SmoothScroll;
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::{AlignItems, Dimension, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Styled as _};
use creamui_reactive::Signal;
use creamui_widgets::layout::{column, row};
use creamui_widgets::RawView;
use hub::chat_look::{self, BACKGROUNDS, DIRECTIONS, ENTERS, FONTS, KEEP, LAYOUTS, OUTLINES, PARTS};
use hub::config::Config;
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const PREVIEW_WIDTH: f32 = 440.0;
/// El tamaño de la fuente de OBS que se simula en la vista previa.
const FRAME: &str = "600x900";
const BACKDROPS: &[(&str, &str)] = &[("dark", "Fondo oscuro"), ("light", "Fondo claro"), ("none", "Sin fondo")];

/// Las claves de cada grupo, para «Volver al original».
const GROUPS: [(&str, &[&str]); 5] = [
    ("Permanencia", &["keep", "seconds", "fade_ms", "max"]),
    ("Mensaje", &["parts", "layout", "show_platform", "show_badges", "show_reply", "reply_chars"]),
    ("Texto", &["size", "font", "outline", "gap"]),
    ("Fondo y movimiento", &["background", "box_opacity", "enter", "direction"]),
    ("Alertas en el chat", &["alerts", "alert_seconds"]),
];

#[derive(Clone)]
pub struct ChatLookPage {
    form: SectionForm,
    defaults: Value,
    backdrop: Signal<usize>,
    scroll: SmoothScroll,
}

impl ChatLookPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        // Si nunca se tocó, el tamaño es el que estaba en Temas: lo trae `config.chat_look()`
        let current = config.chat_look();
        let defaults = chat_look::default_settings(None);
        let sent = current.clone();
        let form = SectionForm::new(config, chat_look::SECTION, &current, move |values| {
            let _ = net.send(NetCommand::OverlayState(chat_look::EVENT, chat_look::normalize(values, &sent)));
        });
        ChatLookPage { form, defaults, backdrop: Signal::new(0), scroll: SmoothScroll::default() }
    }

    fn values(&self) -> Value {
        chat_look::normalize(&self.form.values(), &self.defaults)
    }

    fn reset(&self, keys: &[&str]) {
        for key in keys {
            self.form.set(key, self.defaults[*key].clone());
        }
    }

    fn group(&self, title: &str, body: Vec<BoxedWidget>) -> BoxedWidget {
        let keys = GROUPS.iter().find(|(name, _)| *name == title).map_or(&[][..], |(_, keys)| *keys);
        let page = self.clone();
        let changed = keys.iter().any(|key| self.values()[*key] != self.defaults[*key]);
        let actions = if changed { vec![small_button("Volver al original", Kind::Ghost, move || page.reset(keys))] } else { Vec::new() };
        panel_with(title, actions, false, body)
    }
}

/// Una parte del mensaje con sus flechas para moverla.
fn part_row(page: &ChatLookPage, index: usize, key: &'static str, count: usize) -> BoxedWidget {
    let name = PARTS.iter().find(|(k, _)| *k == key).map_or(key, |(_, name)| *name);
    let mover = |up: bool| {
        let page = page.clone();
        move || {
            let next = chat_look::move_part(&page.form.peek()["parts"], key, up);
            page.form.set("parts", next);
        }
    };
    let mut items: Vec<BoxedWidget> = vec![Box::new(label(format!("{}. {name}", index + 1), pal().ink, 13.0)), spacer()];
    if index > 0 {
        items.push(small_button("↑ Subir", Kind::Ghost, mover(true)));
    }
    if index + 1 < count {
        items.push(small_button("↓ Bajar", Kind::Ghost, mover(false)));
    }
    let style = pad(Style { align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(6.0) }, 2.0, 0.0, 2.0, 0.0);
    Box::new(RawView::new(style).with_children(items))
}

fn keep_group(page: &ChatLookPage, look: &Value) -> BoxedWidget {
    let form = &page.form;
    let mut body = vec![field("Mensajes viejos", form.choice("keep", KEEP))];
    if look["keep"] == "fade" {
        body.push(field("Tiempo en pantalla", form.number("seconds", 5, 600, "segundos")));
        body.push(field("Duración del desvanecido", form.number("fade_ms", 0, 3000, "milisegundos (0 = de golpe)")));
    } else {
        body.push(note("Los mensajes quedan hasta que los empujan los nuevos."));
    }
    body.push(field("Máximo en pantalla", form.number("max", 5, 100, "mensajes")));
    page.group("Permanencia", body)
}

fn message_group(page: &ChatLookPage, look: &Value) -> BoxedWidget {
    let form = &page.form;
    let parts: Vec<&'static str> = look["parts"].as_array().into_iter().flatten().filter_map(Value::as_str).filter_map(|p| PARTS.iter().find(|(k, _)| *k == p).map(|(k, _)| *k)).collect();
    let mut order: Vec<BoxedWidget> = vec![Box::new(label("Orden de las partes", pal().ink_2, 13.0))];
    order.extend(parts.iter().enumerate().map(|(i, key)| part_row(page, i, key, parts.len())));
    let mut body = vec![
        rows(2.0, order),
        field("Disposición", form.choice("layout", LAYOUTS)),
        form.check("Mostrar la plataforma (solo si hay más de una conectada)", "show_platform"),
        form.check("Mostrar las insignias", "show_badges"),
        form.check("Mostrar a quién se responde", "show_reply"),
    ];
    if look["show_reply"] == true {
        body.push(field("Largo de la respuesta", form.number("reply_chars", 20, 200, "letras")));
    }
    page.group("Mensaje", body)
}

fn text_group(page: &ChatLookPage) -> BoxedWidget {
    let form = &page.form;
    page.group(
        "Texto",
        vec![
            field("Tamaño", form.number("size", 70, 200, "% (100 = normal)")),
            field("Letra", form.choice("font", FONTS)),
            field("Contorno", form.choice("outline", OUTLINES)),
            field("Espacio entre mensajes", form.number("gap", 0, 24, "px")),
        ],
    )
}

fn motion_group(page: &ChatLookPage, look: &Value) -> BoxedWidget {
    let form = &page.form;
    let mut body = vec![field("Fondo de cada mensaje", form.choice("background", BACKGROUNDS))];
    if look["background"] == "box" {
        body.push(field("Opacidad del recuadro", form.number("box_opacity", 0, 100, "%")));
    }
    body.push(field("Entrada", form.choice("enter", ENTERS)));
    body.push(field("Dirección", form.choice("direction", DIRECTIONS)));
    body.push(note("Si los mensajes llegan muy seguidos, entran sin animación: así el chat rápido gasta menos."));
    page.group("Fondo y movimiento", body)
}

fn alerts_group(page: &ChatLookPage, look: &Value) -> BoxedWidget {
    let form = &page.form;
    let mut body = vec![form.check("Mostrar follows, subs y regalos dentro del chat", "alerts")];
    if look["alerts"] == true {
        body.push(field("Tiempo en pantalla", form.number("alert_seconds", 3, 60, "segundos")));
    }
    page.group("Alertas en el chat", body)
}

fn preview(ui: &Ui, page: &ChatLookPage) -> BoxedWidget {
    let backdrop = page.backdrop.get();
    let base = ui.settings.as_ref().map(|form| form.overlay_url("multichat")).unwrap_or_default();
    let url = format!("{base}?preview=1&bg={}#frame={FRAME}", BACKDROPS[backdrop].0);
    let names: Vec<&str> = BACKDROPS.iter().map(|(_, name)| *name).collect();
    let pick = page.backdrop.clone();
    let body = vec![
        Box::new(label("Vista previa", pal().ink, 14.0).bold(true)) as BoxedWidget,
        segmented(&names, backdrop, move |i| pick.set(i)),
        note("Así se ve en OBS, con mensajes de ejemplo. Los cambios llegan al instante, también a OBS."),
        ui.web.slot(url),
    ];
    let style = pad(Style { size: LayoutSize { width: Dimension::Length(PREVIEW_WIDTH), height: Dimension::Percent(1.0) }, flex_shrink: 0.0, ..column(8.0) }, 12.0, 12.0, 12.0, 12.0);
    Box::new(RawView::new(style).background(pal().panel).border(pal().line, 1.0).with_children(body))
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.chat_look else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let look = page.values();
    let left = vec![keep_group(page, &look), message_group(page, &look), text_group(page), motion_group(page, &look), alerts_group(page, &look)];
    let main = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Percent(1.0) }, ..column(0.0) };
    let outer = Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) },
        align_items: Some(AlignItems::Stretch),
        ..row(0.0)
    };
    // Las opciones van en una sola columna: la vista previa ocupa el costado
    crate::kit::set_stacked(true);
    let options = crate::pages::scroll_page(&page.scroll, left);
    crate::kit::set_stacked(false);
    Box::new(RawView::new(outer).child(Box::new(RawView::new(main).child(options))).child(preview(ui, page)))
}

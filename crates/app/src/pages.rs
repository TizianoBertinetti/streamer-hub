//! Las pantallas de cada herramienta, con la misma estructura que la app en Python.

use crate::kit::*;
use crate::theme::*;
use crate::{chat_text, settings_page, tools, Row, Ui, MAX_CHAT};
use creamui_core::layout::{AlignItems, Dimension, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Styled as _, TextAlign};
use creamui_image::{Image, ImageData, ImageFit};
use creamui_widgets::layout::{column, fixed, row};
use creamui_widgets::{AutoScrollController, RawText, RawView, ScrollController, ScrollView};
use hub::alerts::Alert;
use hub::tts_service::TtsState;
use hub::{ChatMessage, Platform, PlatformStatus};

/// Cómo está una plataforma: luz y texto.
pub fn platform_light(status: &PlatformStatus, platform: Platform) -> (Light, &'static str) {
    if status.is_connected(platform) {
        (Light::Ok, "Conectado")
    } else if !status.error(platform).is_empty() {
        (Light::Warn, "Con problemas")
    } else {
        (Light::Idle, "Desconectado")
    }
}

pub fn server_light(server: Option<bool>) -> (Light, &'static str) {
    match server {
        Some(true) => (Light::Ok, "Activo"),
        Some(false) => (Light::Error, "Error"),
        None => (Light::Warn, "Iniciando…"),
    }
}

fn tts_light(state: &TtsState) -> (Light, &'static str) {
    match (state.ready, state.enabled, state.paused) {
        (false, _, _) => (Light::Warn, "Iniciando…"),
        (_, false, _) => (Light::Idle, "Apagado"),
        (_, _, true) => (Light::Warn, "En pausa"),
        _ => (Light::Ok, "Activo"),
    }
}

/// El estado que se muestra a la derecha del título de la herramienta y en su tarjeta.
pub fn tool_badge(ui: &Ui, key: &str) -> Option<BoxedWidget> {
    let (light, content) = match key {
        "multichat" => server_light(ui.server.get()),
        "tts" => tts_light(&ui.tts.get()),
        _ => return None,
    };
    Some(status_badge(light, content))
}

fn platform_icon(platform: Platform, side: f32) -> BoxedWidget {
    let bytes: &[u8] = match platform {
        Platform::Kick => include_bytes!("../assets/kick.png"),
        Platform::Tiktok => include_bytes!("../assets/tiktok.png"),
        Platform::Twitch => include_bytes!("../assets/twitch.png"),
        Platform::Youtube => include_bytes!("../assets/youtube.png"),
    };
    let style = Style { size: fixed(side, side), flex_shrink: 0.0, ..Default::default() };
    match ImageData::from_bytes(bytes) {
        Ok(data) => Box::new(Image::new(data).fit(ImageFit::Contain).layout(style)),
        Err(_) => Box::new(RawView::new(style)),
    }
}

/// Nombre de una plataforma con su ícono.
pub fn platform_name(platform: Platform) -> BoxedWidget {
    let style = Style { align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(7.0) };
    Box::new(RawView::new(style).child(platform_icon(platform, 16.0)).child(Box::new(label(platform.label(), pal().ink, 13.0))))
}

fn status_row(name: BoxedWidget, badge: BoxedWidget) -> BoxedWidget {
    line(8.0, vec![name, spacer(), badge])
}

fn status_rows(ui: &Ui) -> Vec<BoxedWidget> {
    let status = ui.status.get();
    let (light, content) = server_light(ui.server.get());
    let blank = Style { size: fixed(23.0, 16.0), flex_shrink: 0.0, ..Default::default() };
    let name = Style { align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(0.0) };
    let server = Box::new(RawView::new(name).child(Box::new(RawView::new(blank))).child(Box::new(label("Servidor local", pal().ink, 13.0))));
    let mut rows = vec![status_row(server, status_badge(light, content))];
    rows.extend(Platform::ALL.iter().map(|p| {
        let (light, content) = platform_light(&status, *p);
        status_row(platform_name(*p), status_badge(light, content))
    }));
    let problems: Vec<String> = Platform::ALL
        .iter()
        .filter(|p| !status.error(**p).is_empty())
        .map(|p| format!("{}: {}", p.label(), status.error(*p)))
        .collect();
    rows.extend(problems.iter().map(note));
    rows
}

/// Contenido desplazable, con los márgenes de página.
pub fn scroll_page(scroll: &ScrollController, children: Vec<BoxedWidget>) -> BoxedWidget {
    let style = Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) },
        ..Default::default()
    };
    let inner = pad(
        Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, flex_shrink: 0.0, ..column(GAP) },
        18.0,
        PAGE_MARGIN,
        18.0,
        PAGE_MARGIN,
    );
    Box::new(ScrollView::controlled(style, scroll.clone()).with_children(vec![Box::new(RawView::new(inner).with_children(children))]))
}

/// Contenido que ocupa todo el alto, sin desplazar la página.
pub fn fixed_page(children: Vec<BoxedWidget>) -> BoxedWidget {
    let style = pad(
        Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) }, ..column(12.0) },
        18.0,
        PAGE_MARGIN,
        18.0,
        PAGE_MARGIN,
    );
    Box::new(RawView::new(style).with_children(children))
}

/// Lista que sigue lo último que llega.
fn follow_list(rows: Vec<BoxedWidget>, scroll: &AutoScrollController, gap: f32) -> BoxedWidget {
    scroll.tick();
    let style = Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) },
        ..Default::default()
    };
    Box::new(ScrollView::controlled(style, scroll.scroll()).content_gap(gap).with_children(rows))
}

/// Recuadro oscuro de consola.
pub fn console(rows: Vec<BoxedWidget>, scroll: &AutoScrollController, height: Option<f32>) -> BoxedWidget {
    let style = pad(
        Style {
            flex_grow: if height.is_some() { 0.0 } else { 1.0 },
            flex_shrink: 1.0,
            size: LayoutSize { width: Dimension::Percent(1.0), height: height.map_or(Dimension::Length(0.0), Dimension::Length) },
            ..column(0.0)
        },
        8.0,
        6.0,
        8.0,
        10.0,
    );
    Box::new(RawView::new(style).background(pal().console_bg).border(pal().line_strong, 1.0).child(follow_list(rows, scroll, 3.0)))
}

pub fn log_line(content: &str) -> BoxedWidget {
    Box::new(label(content, pal().console_ink, 12.0).font_family(F_TERMINAL))
}

pub fn home(ui: &Ui) -> BoxedWidget {
    let tts = ui.tts.get();
    let requirement = |name: &str, ok: bool, missing: &str| {
        let badge = if ok { status_badge(Light::Ok, "Instalado") } else { status_badge(Light::Warn, missing) };
        status_row(Box::new(label(name, pal().ink, 13.0)), badge)
    };
    let (light, content) = server_light(ui.server.get());
    let mut needs = vec![
        status_row(Box::new(label("Servidor local", pal().ink, 13.0)), status_badge(light, content)),
        requirement("Voces neuronales", tts.neural_engine, "Falta el motor"),
        requirement("Voces en línea", tts.online_engine, "Falta edge-tts"),
    ];
    if !tts.online_engine {
        needs.push(note("Las voces en línea necesitan el paquete edge-tts. Lo demás anda igual."));
    }
    let mut page = vec![columns(vec![panel("Estado general", vec![rows(7.0, status_rows(ui))])], vec![panel("Requisitos", vec![rows(7.0, needs)])])];

    let all: Vec<&tools::Tool> = tools::tools().collect();
    let mut cards: Vec<BoxedWidget> = Vec::new();
    let flush = |cards: &mut Vec<BoxedWidget>, page: &mut Vec<BoxedWidget>| {
        while !cards.is_empty() {
            let mut group: Vec<BoxedWidget> = cards.drain(..cards.len().min(3)).collect();
            while group.len() < 3 {
                // Con el mismo relleno que una tarjeta, para que todas midan igual.
                let blank = Style {
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    flex_basis: Dimension::Length(0.0),
                    size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Auto },
                    ..Default::default()
                };
                group.push(Box::new(RawView::new(pad(blank, 0.0, 16.0, 0.0, 16.0))));
            }
            let style = Style {
                size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto },
                align_items: Some(AlignItems::Stretch),
                flex_shrink: 0.0,
                ..row(GAP)
            };
            page.push(Box::new(RawView::new(style).with_children(group)));
        }
    };
    for entry in tools::INDEX {
        match entry {
            tools::Entry::Section(name) => {
                flush(&mut cards, &mut page);
                page.push(Box::new(caption(name)));
            }
            tools::Entry::Tool(tool) if tool.key != "home" && tool.key != "settings" => {
                let index = all.iter().position(|t| t.key == tool.key).unwrap_or(0);
                let badge = match (tool.ready, tool_badge(ui, tool.key)) {
                    (_, Some(badge)) => badge,
                    (true, None) => status_badge(Light::Ok, "Listo"),
                    (false, None) => status_badge(Light::Idle, "Sin portar"),
                };
                let select = ui.tool.clone();
                cards.push(tool_card(tool.number, tool.title, tool.card, badge, move || select.set(index)));
            }
            tools::Entry::Tool(_) => {}
        }
    }
    flush(&mut cards, &mut page);
    scroll_page(&ui.scrolls[0], page)
}

fn chat_row(m: &ChatMessage) -> BoxedWidget {
    let style = Style { align_items: Some(AlignItems::Start), flex_shrink: 0.0, ..row(8.0) };
    let user = Style { size: LayoutSize { width: Dimension::Length(140.0), height: Dimension::Length(18.0) }, flex_shrink: 0.0, ..Default::default() };
    let body = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Auto }, ..Default::default() };
    let message = chat_text::readable(&m.message);
    let message = match &m.reward_title {
        Some(title) if m.kind.as_deref() == Some("reward") => format!("[{title}] {message}"),
        _ => message,
    };
    Box::new(
        RawView::new(style)
            .child(platform_icon(m.platform, 16.0))
            .child(Box::new(RawText::new(m.username.clone(), parse_hex(&m.color), fs(13.0)).text_align(TextAlign::Start).font_family(F_UI).bold(true).layout(user)))
            .child(Box::new(RawText::new(message, pal().ink, fs(13.0)).text_align(TextAlign::Start).font_family(F_UI).layout(body))),
    )
}

/// Aviso de alerta en el chat, con la marca bermellón.
fn alert_row(a: &Alert) -> BoxedWidget {
    let style = pad(Style { align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(10.0) }, 5.0, 10.0, 5.0, 10.0);
    let body = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Auto }, ..Default::default() };
    let mark = match a.kind.as_str() {
        "follow" => "F",
        "sub" | "resub" => "S",
        "gift" => "R",
        "bits" => "B",
        "donation" => "D",
        "raid" => "A",
        _ => "※",
    };
    let mut content = format!("{} · {}", a.username, a.title);
    if !a.message.is_empty() {
        content.push_str(&format!(" «{}»", chat_text::readable(&a.message)));
    }
    Box::new(
        RawView::new(style)
            .background(pal().panel_head)
            .border(pal().line, 1.0)
            .child(seal(mark, 20.0))
            .child(Box::new(RawText::new(content, pal().shu_text, fs(13.0)).text_align(TextAlign::Start).font_family(F_UI).layout(body))),
    )
}

pub fn chat(ui: &Ui) -> BoxedWidget {
    let select = ui.chat_tab.clone();
    let tabs = index_tabs(&["Panel", "Chat en vivo"], ui.chat_tab.get(), move |i| select.set(i));
    let body = match ui.chat_tab.get() {
        0 => {
            let mut left = Vec::new();
            let mut right = vec![panel("Estado en vivo", vec![rows(7.0, status_rows(ui))])];
            if let Ok(form) = &ui.settings {
                left.push(settings_page::accounts_panel(form));
                left.push(settings_page::filters_panel(form));
                right.push(settings_page::obs_link_panel(form, "multichat"));
            }
            let log: Vec<BoxedWidget> = ui.log.get().iter().map(|l| log_line(l)).collect();
            let server = panel_with("Consola del servidor", Vec::new(), false, vec![console(log, &ui.log_scroll, Some(190.0))]);
            scroll_page(&ui.scrolls[1], vec![columns(left, right), server])
        }
        _ => {
            let filters = ui.settings.as_ref().ok().map(settings_page::SettingsForm::filters);
            let rows: Vec<BoxedWidget> = ui
                .chat
                .get()
                .iter()
                .filter(|r| !matches!((r, &filters), (Row::Chat(m), Some(f)) if f.hides(m)))
                .map(|r| match r {
                    Row::Chat(m) => chat_row(m),
                    Row::Alert(a) => alert_row(a),
                })
                .collect();
            let count = format!("{} mensajes en esta sesión · se muestran los últimos {MAX_CHAT}", ui.received.get());
            let intro = line(8.0, vec![Box::new(label("El chat de todas las plataformas, en vivo.", pal().ink_2, 13.0)), spacer(), Box::new(label(count, pal().ink_3, 12.0))]);
            let style = pad(
                Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) }, ..column(0.0) },
                8.0,
                6.0,
                8.0,
                10.0,
            );
            let view = RawView::new(style).background(pal().preview_bg).border(pal().line_strong, 1.0).child(follow_list(rows, &ui.scroll, 5.0));
            fixed_page(vec![intro, Box::new(view)])
        }
    };
    stack(vec![tabs, body])
}

pub fn pending(tool: &tools::Tool) -> BoxedWidget {
    fixed_page(vec![panel(
        "Todavía no está portada",
        vec![
            paragraph(format!("{} sigue en la app en Python mientras se reescribe en Rust.", tool.title), pal().ink_2, 13.0),
            note("Su overlay para OBS ya lo sirve este servidor, sin cambios."),
        ],
    )])
}

/// Apila pestañas y contenido ocupando todo el alto.
pub fn stack(children: Vec<BoxedWidget>) -> BoxedWidget {
    let style = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) }, ..column(0.0) };
    Box::new(RawView::new(style).with_children(children))
}

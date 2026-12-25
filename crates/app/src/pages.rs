//! Las pantallas de cada herramienta, con la misma estructura que la app en Python.

use crate::kit::*;
use crate::theme::*;
use crate::tour::{self, Target};
use crate::{chat_text, requirements, settings_page, tools, Row, Ui, MAX_CHAT};
use creamui_core::layout::{AlignItems, Dimension, FlexDirection, FlexWrap, LengthPercentage, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Styled as _, TextAlign};
use creamui_image::{Image, ImageData, ImageFit};
use creamui_render::WindowOptions;
use creamui_theme::Color;
use crate::smooth::SmoothScroll;
use creamui_widgets::layout::{column, fixed, row};
use creamui_widgets::{AutoScrollController, RawText, RawView, ScrollView};
use std::cell::RefCell;
use std::collections::HashMap;
use hub::chat_style::{Badge, ChatStyle, Mentions};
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
        "subathon" => ui.subathon.as_ref()?.badge(),
        "videoshare" => ui.videoshare.as_ref()?.badge(),
        "kickplays" => ui.kickplays.as_ref()?.badge(),
        "chaos" => ui.chaos.as_ref()?.badge(),
        "deck" => ui.deck.as_ref()?.badge(),
        "clipper" => ui.clipper.as_ref()?.badge(),
        "aichar" => ui.aichar.as_ref()?.badge(),
        "emotes" => ui.emotes.as_ref()?.badge(),
        "points" => ui.points.as_ref()?.badge(),
        "commands" => ui.commands.as_ref()?.badge(ui.chatmod.as_ref().is_some_and(|p| p.account().connected())),
        "community" => ui.community.as_ref()?.badge(),
        "nowplaying" => ui.nowplaying.as_ref()?.badge(),
        "themes" => ui.themes.as_ref()?.badge(),
        "alerts" => match &ui.alerts {
            Some(form) if form.enabled() => (Light::Ok, "Activo"),
            _ => (Light::Idle, "Apagado"),
        },
        _ => return None,
    };
    Some(status_badge(light, content))
}

fn platform_icon(platform: Platform, side: f32) -> BoxedWidget {
    // Se dibujan en cada mensaje del chat: se decodifican una sola vez
    thread_local! {
        static ICONS: RefCell<HashMap<Platform, Option<ImageData>>> = RefCell::default();
    }
    icon(ICONS.with(|icons| icons.borrow_mut().entry(platform).or_insert_with(|| ImageData::from_bytes(platform_png(platform)).ok()).clone()), side)
}

fn icon(data: Option<ImageData>, side: f32) -> BoxedWidget {
    let style = Style { size: fixed(side, side), flex_shrink: 0.0, ..Default::default() };
    match data {
        Some(data) => Box::new(Image::new(data).fit(ImageFit::Contain).layout(style)),
        None => Box::new(RawView::new(style)),
    }
}

fn platform_png(platform: Platform) -> &'static [u8] {
    match platform {
        Platform::Kick => include_bytes!("../assets/kick.png"),
        Platform::Tiktok => include_bytes!("../assets/tiktok.png"),
        Platform::Twitch => include_bytes!("../assets/twitch.png"),
        Platform::Youtube => include_bytes!("../assets/youtube.png"),
    }
}

/// El logo de la app.
pub fn brand_logo(side: f32) -> BoxedWidget {
    thread_local! {
        static LOGO: Option<ImageData> = ImageData::from_bytes(include_bytes!("../assets/logo.png")).ok();
    }
    icon(LOGO.with(Clone::clone), side)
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
pub fn scroll_page(scroll: &SmoothScroll, children: Vec<BoxedWidget>) -> BoxedWidget {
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
    Box::new(scroll.view(style, vec![Box::new(RawView::new(inner).with_children(children))]))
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
    let (light, content) = server_light(ui.server.get());
    let mut needs = vec![status_row(Box::new(label("Servidor local", pal().ink, 13.0)), status_badge(light, content))];
    needs.extend(ui.port_problems.get().iter().map(note));
    let mut found = ui.found.get();
    // El micrófono también sirve con faster-whisper de Python: lo informa Personajes IA
    found.whisper |= ui.aichar.as_ref().is_some_and(|page| page.has_recognition());
    for need in requirements::list(found, tts.neural_engine, tts.online_engine) {
        let badge = if need.ok { status_badge(Light::Ok, "Instalado") } else { status_badge(Light::Warn, need.missing) };
        needs.push(status_row(Box::new(label(need.name, pal().ink, 13.0)), badge));
        if !need.ok {
            needs.push(note(need.help));
        }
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
                let badge = tool_badge(ui, tool.key).unwrap_or_else(|| status_badge(Light::Ok, "Listo"));
                let select = ui.tool.clone();
                cards.push(tool_card(tool.number, tool.title, tool.card, badge, move || select.set(index)));
            }
            tools::Entry::Tool(_) => {}
        }
    }
    flush(&mut cards, &mut page);
    scroll_page(&ui.scrolls[0], page)
}

/// Los íconos de streamer, mod y VIP de Kick (los mismos del overlay), leídos una sola vez.
fn kick_icon(kind: &str) -> Option<ImageData> {
    thread_local! {
        static ICONS: Vec<(&'static str, ImageData)> = [
            ("broadcaster", &include_bytes!("../assets/badges/broadcaster.png")[..]),
            ("moderator", &include_bytes!("../assets/badges/moderator.png")[..]),
            ("vip", &include_bytes!("../assets/badges/vip.png")[..]),
        ]
        .into_iter()
        .filter_map(|(name, bytes)| ImageData::from_bytes(bytes).ok().map(|data| (name, data)))
        .collect();
    }
    ICONS.with(|icons| icons.iter().find(|(name, _)| *name == kind).map(|(_, data)| data.clone()))
}

/// Una insignia del chat: imagen si la hay; si no, su nombre en un recuadro.
fn badge_view(ui: &Ui, badge: &Badge) -> Option<BoxedWidget> {
    let side = 18.0;
    match badge {
        Badge::Icon(kind) => kick_icon(kind).map(|data| crate::images::picture(data, side, side, ImageFit::Contain)),
        Badge::Text(text) => {
            let style = pad(Style { align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(0.0) }, 1.0, 4.0, 1.0, 4.0);
            Some(Box::new(RawView::new(style).background(pal().panel_head).border(pal().line_strong, 1.0).child(Box::new(label(*text, pal().ink_2, 10.0)))))
        }
        Badge::Image(url) => ui.images.url(url).map(|data| crate::images::picture(data, side, side, ImageFit::Contain)),
        Badge::Custom(file) => {
            let name = file.strip_prefix("custom/")?;
            let settings = ui.settings.as_ref().ok()?;
            ui.images.file(&settings.badge_file(name)).map(|data| crate::images::picture(data, side, side, ImageFit::Contain))
        }
    }
}

/// El texto del mensaje: con emotes, palabra por palabra para poder intercalar las imágenes.
fn message_view(ui: &Ui, m: &ChatMessage, message: &str, body: Style, ink: Color) -> BoxedWidget {
    let lookup = |word: &str| ui.emotes.as_ref().and_then(|page| page.url_of(word));
    let pieces = chat_text::pieces(message, m.native_emotes.as_ref(), lookup);
    let text = |content: String| RawText::new(content, ink, fs(CHAT_SIZE)).text_align(TextAlign::Start).font_family(F_UI).bold(true);
    if !pieces.iter().any(|p| matches!(p, chat_text::Piece::Emote { .. })) {
        return Box::new(text(chat_text::readable(message)).layout(body));
    }
    let mut parts: Vec<BoxedWidget> = Vec::new();
    for piece in pieces {
        match piece {
            chat_text::Piece::Text(content) => parts.extend(content.split_whitespace().map(|word| Box::new(text(word.to_string())) as BoxedWidget)),
            chat_text::Piece::Emote { name, url } => parts.push(match ui.images.url(&url) {
                Some(data) => crate::images::picture(data, 28.0, 28.0, ImageFit::Contain),
                None => Box::new(text(format!(":{name}:"))),
            }),
        }
    }
    let wrap = Style { flex_wrap: FlexWrap::Wrap, align_items: Some(AlignItems::Center), ..body };
    Box::new(RawView::new(Style { gap: LayoutSize { width: LengthPercentage::Length(4.0), height: LengthPercentage::Length(2.0) }, ..wrap }).with_children(parts))
}

/// Tamaño del texto del chat, como el overlay de OBS.
const CHAT_SIZE: f32 = 17.0;

fn chat_row(ui: &Ui, m: &ChatMessage, style_of: &ChatStyle, mentions: &Mentions, many: bool) -> BoxedWidget {
    // Como en Kick: el mensaje sigue justo después del nombre
    let style = pad(Style { align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(8.0) }, 3.0, 0.0, 3.0, 0.0);
    let user = Style { flex_shrink: 0.0, ..Default::default() };
    let body = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Auto }, ..Default::default() };
    let message = match &m.reward_title {
        Some(title) if m.kind.as_deref() == Some("reward") => format!("[{title}] {}", m.message),
        _ => m.message.clone(),
    };
    // El chat va sobre fondo oscuro; la mención resaltada, sobre uno claro
    let hit = mentions.hits(m);
    let badges: Vec<BoxedWidget> = style_of.badges(&m.badges).iter().filter_map(|b| badge_view(ui, b)).collect();
    // El logo de la plataforma solo hace falta si llegan mensajes de más de una
    let mut view = RawView::new(style);
    if many {
        view = view.child(platform_icon(m.platform, 18.0));
    }
    if !badges.is_empty() {
        view = view.child(Box::new(RawView::new(Style { align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(3.0) }).with_children(badges)));
    }
    let view = view
        .child(Box::new(RawText::new(m.username.clone(), parse_hex(&m.color), fs(CHAT_SIZE)).text_align(TextAlign::Start).font_family(F_UI).bold(true).layout(user)))
        .child(message_view(ui, m, &message, body, if hit { pal().ink } else { pal().console_ink }));
    let line: BoxedWidget = if hit {
        Box::new(view.background(pal().hover).border(pal().shu, 1.0))
    } else {
        Box::new(view)
    };
    let Some(reply) = &m.reply_to else { return line };
    let parent = chat_text::readable(&reply.message);
    let cut: String = parent.chars().take(REPLY_CHARS).collect();
    let dots = if cut.len() < parent.len() { "…" } else { "" };
    let quote = pad(Style { flex_shrink: 0.0, ..row(0.0) }, 2.0, 0.0, 0.0, 0.0);
    let text = format!("↪ @{}: {cut}{dots}", reply.username);
    let quote = RawView::new(quote).child(Box::new(label(text, pal().ink_3, 12.0)));
    Box::new(RawView::new(Style { flex_shrink: 0.0, ..column(0.0) }).child(Box::new(quote)).child(line))
}

/// Lo que se muestra del mensaje contestado.
const REPLY_CHARS: usize = 80;

/// Los mensajes que se ven, con los filtros aplicados.
fn chat_rows(ui: &Ui) -> Vec<BoxedWidget> {
    let filters = ui.settings.as_ref().ok().map(settings_page::SettingsForm::filters);
    let style = ui.chatmod.as_ref().map(|page| page.style.get()).unwrap_or_default();
    let mentions = ui.chatmod.as_ref().map_or_else(|| Mentions::new(&[]), |page| page.mentions());
    let status = ui.status.get();
    let many = Platform::ALL.iter().filter(|p| status.is_connected(**p)).count() > 1;
    ui.chat
        .get()
        .iter()
        .filter(|r| !matches!((r, &filters), (Row::Chat(m), Some(f)) if f.hides(m)))
        .map(|r| match r {
            Row::Chat(m) => chat_row(ui, m, &style, &mentions, many),
            Row::Alert(a) => alert_row(a),
        })
        .collect()
}

/// Recuadro con el chat en vivo.
fn chat_view(ui: &Ui, scroll: &AutoScrollController) -> BoxedWidget {
    let style = pad(
        Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) }, ..column(0.0) },
        8.0,
        6.0,
        8.0,
        10.0,
    );
    Box::new(RawView::new(style).background(pal().preview_bg).border(pal().line_strong, 1.0).child(follow_list(chat_rows(ui), scroll, 1.0)))
}

/// Ventana siempre visible con el chat.
fn open_floating(ui: &Ui) {
    if ui.look.floating.borrow().as_ref().is_some_and(creamui_render::WindowHandle::is_open) {
        return;
    }
    let Some(app) = ui.app.borrow().clone() else { return };
    let options = WindowOptions { title: "Chat flotante".into(), width: 350, height: 600, theme: uplifto(), ..Default::default() };
    let (slot, view) = (ui.look.floating.clone(), ui.clone());
    app.append_window(
        options,
        pal().paper,
        move |handle| {
            handle.set_always_on_top(true);
            *slot.borrow_mut() = Some(handle);
        },
        move |size: creamui_core::Size| -> BoxedWidget {
            let _ = view.look.dark.get();
            let root = Style { size: LayoutSize { width: Dimension::Length(size.width), height: Dimension::Length(size.height) }, ..column(0.0) };
            Box::new(RawView::new(root).background(pal().paper).child(chat_view(&view, &view.float_scroll)))
        },
    );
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
    let tabs = index_tabs(&["Panel", "Chat en vivo", "Escribir y moderar", "Apariencia"], ui.chat_tab.get(), move |i| select.set(i));
    let body = match ui.chat_tab.get() {
        0 => {
            let mut left = Vec::new();
            let mut right = vec![panel("Estado en vivo", vec![rows(7.0, status_rows(ui))])];
            if let Ok(form) = &ui.settings {
                left.push(tour::mark(Target::Accounts, Some(&ui.scrolls[1]), settings_page::accounts_panel(form)));
                left.push(settings_page::filters_panel(form));
                right.push(tour::mark(Target::ObsLink("multichat"), Some(&ui.scrolls[1]), settings_page::obs_link_panel(form, "multichat")));
            }
            if let Some(page) = &ui.chatmod {
                left.push(crate::chatmod_page::mentions_panel(page));
                right.push(crate::chatmod_page::badges_panel(ui, page));
            }
            let log: Vec<BoxedWidget> = ui.log.get().iter().map(|l| log_line(l)).collect();
            let server = panel_with("Consola del servidor", Vec::new(), false, vec![console(log, &ui.log_scroll, Some(190.0))]);
            scroll_page(&ui.scrolls[1], vec![columns(left, right), server])
        }
        2 => crate::chatmod_page::page(ui),
        3 => crate::chat_look_page::page(ui),
        _ => {
            let count = format!("{} mensajes en esta sesión · se muestran los últimos {MAX_CHAT}", ui.received.get());
            let owner = ui.clone();
            let float = small_button("Abrir ventana flotante", Kind::Normal, move || open_floating(&owner));
            let intro = line(8.0, vec![Box::new(label("El chat de todas las plataformas, en vivo.", pal().ink_2, 13.0)), spacer(), Box::new(label(count, pal().ink_3, 12.0)), float]);
            fixed_page(vec![intro, chat_view(ui, &ui.scroll)])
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
///
/// Se dibujan de abajo hacia arriba: CreamUI agranda el recorte de lo que se desplaza según la sombra de sus hijos, y
/// con una lista abierta el contenido se asomaba unos 25 px sobre las pestañas. Dibujadas después, lo tapan.
pub fn stack(mut children: Vec<BoxedWidget>) -> BoxedWidget {
    children.reverse();
    let style = Style { flex_direction: FlexDirection::ColumnReverse, flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) }, ..column(0.0) };
    Box::new(RawView::new(style).with_children(children))
}

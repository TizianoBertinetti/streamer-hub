//! Lo que rodea a cada herramienta: barra lateral, encabezado y barra de estado.

use crate::*;

const SIDEBAR_WIDTH: f32 = 240.0;

fn full_width(height: f32) -> LayoutSize<Dimension> {
    LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(height) }
}

fn nav_item(number: &str, name: &str, selected: bool, on_click: impl Fn() + 'static) -> BoxedWidget {
    let outer = Style { size: full_width(30.0), flex_shrink: 0.0, ..column(0.0) };
    let middle = Style {
        flex_grow: 1.0,
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto },
        align_items: Some(AlignItems::Stretch),
        ..row(0.0)
    };
    let content = pad(
        Style { flex_grow: 1.0, align_items: Some(AlignItems::Center), ..row(0.0) },
        0.0,
        8.0,
        0.0,
        if selected { 15.0 } else { 18.0 },
    );
    let number_style = Style { size: fixed(28.0, 18.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(0.0) };
    let number = RawView::new(number_style).child(Box::new(label(number, if selected { pal().shu_text } else { pal().ink_3 }, 12.0).font_family(F_DISPLAY)));
    let content = RawView::new(content).child(Box::new(number)).child(Box::new(label(name, if selected { pal().ink } else { pal().ink_2 }, 13.0).bold(selected)));
    let mut body = RawView::new(middle);
    if selected {
        let edge = Style { size: LayoutSize { width: Dimension::Length(3.0), height: Dimension::Auto }, flex_shrink: 0.0, ..Default::default() };
        body = body.child(Box::new(RawView::new(edge).background(pal().shu)));
    }
    let body = body.child(Box::new(content));
    let item = RawButton::new(outer, on_click).background(if selected { pal().panel } else { TRANSPARENT });
    if selected {
        Box::new(item.child(hairline(pal().line)).child(Box::new(body)).child(hairline(pal().line)))
    } else {
        Box::new(item.hover_style(StateStyle::new().background(pal().hover)).child(Box::new(body)))
    }
}

pub(crate) fn sidebar(ui: &Ui) -> BoxedWidget {
    let brand_style = pad(Style { size: full_width(71.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(11.0) }, 20.0, 14.0, 13.0, 18.0);
    let names = Style { flex_shrink: 0.0, ..column(1.0) };
    let brand = RawView::new(brand_style).child(pages::brand_logo(38.0)).child(Box::new(
        RawView::new(names)
            .child(Box::new(label("Streamer Hub", pal().ink, 16.0).font_family(F_DISPLAY)))
            .child(Box::new(label("de Uplifto", pal().ink_3, 11.0))),
    ));

    let active = ui.tool.get();
    let mut items: Vec<BoxedWidget> = Vec::new();
    let mut index = 0;
    for entry in tools::INDEX {
        match entry {
            tools::Entry::Section(name) => {
                let style = pad(Style { size: full_width(27.0), align_items: Some(AlignItems::End), flex_shrink: 0.0, ..row(0.0) }, 0.0, 18.0, 4.0, 18.0);
                items.push(Box::new(RawView::new(style).child(Box::new(caption(name)))));
            }
            tools::Entry::Tool(tool) => {
                if tool.key == "settings" {
                    let style = pad(Style { size: full_width(17.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(0.0) }, 0.0, 18.0, 0.0, 18.0);
                    items.push(Box::new(RawView::new(style).child(hairline(pal().line))));
                }
                let select = ui.tool.clone();
                let i = index;
                let item = nav_item(tool.number, tool.nav, active == i, move || select.set(i));
                items.push(tour::mark(tour::Target::Nav(tool.key), Some(&ui.scrolls[3]), item));
                index += 1;
            }
        }
    }
    let list_style = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) }, ..Default::default() };
    let list = ui.scrolls[3].view(list_style, items);

    let name = ui.settings.as_ref().map(|form| form.profile()).unwrap_or_default();
    let (shown, handle) = if name.is_empty() {
        ("Sin perfil".to_string(), "Vinculalo en Ajustes".to_string())
    } else {
        (name.clone(), format!("@{}", name.to_lowercase()))
    };
    let initial: String = name.chars().next().map_or("?".into(), |c| c.to_uppercase().collect());
    let avatar_style = Style {
        size: fixed(36.0, 36.0),
        justify_content: Some(JustifyContent::Center),
        align_items: Some(AlignItems::Center),
        flex_shrink: 0.0,
        ..row(0.0)
    };
    let photo = Some(ui.avatar.get()).filter(|url| !url.is_empty()).and_then(|url| ui.images.url(&url));
    let avatar: BoxedWidget = match photo {
        Some(data) => images::picture(data, 36.0, 36.0, creamui_image::ImageFit::Cover),
        None => Box::new(RawView::new(avatar_style).background(pal().hover).border(pal().line_strong, 1.0).child(Box::new(label(initial, pal().ink_2, 17.0).font_family(F_DISPLAY)))),
    };
    let theme_style = pad(Style { size: full_width(38.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(10.0) }, 0.0, 14.0, 8.0, 18.0);
    let theme_row = RawView::new(theme_style).child(Box::new(label("Tema", pal().ink_2, 13.0))).child(ui.look.selector());
    let profile_style = pad(Style { size: full_width(56.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(10.0) }, 0.0, 14.0, 0.0, 18.0);
    let profile = RawView::new(profile_style).child(avatar).child(Box::new(
        RawView::new(Style { flex_shrink: 0.0, ..column(0.0) })
            .child(Box::new(label(shown, pal().ink, 13.0).bold(true)))
            .child(Box::new(label(handle, pal().ink_3, 12.0))),
    ));

    let style = Style { size: LayoutSize { width: Dimension::Length(SIDEBAR_WIDTH - 1.0), height: Dimension::Percent(1.0) }, flex_shrink: 0.0, ..column(0.0) };
    let rail = RawView::new(style)
        .background(pal().sidebar)
        .child(Box::new(brand))
        .child(Box::new(list))
        .child(hairline(pal().line))
        .child(Box::new(profile))
        .child(Box::new(theme_row));
    let edge = Style { size: LayoutSize { width: Dimension::Length(1.0), height: Dimension::Percent(1.0) }, flex_shrink: 0.0, ..Default::default() };
    let outer = Style { size: LayoutSize { width: Dimension::Length(SIDEBAR_WIDTH), height: Dimension::Percent(1.0) }, flex_shrink: 0.0, ..row(0.0) };
    Box::new(RawView::new(outer).child(Box::new(rail)).child(Box::new(RawView::new(edge).background(pal().line))))
}

/// Barra inferior con el filete doble: servidor, plataformas y puertos.
pub(crate) fn status_bar(ui: &Ui) -> BoxedWidget {
    let (light, _) = pages::server_light(ui.server.get());
    let status = ui.status.get();
    let mut badges = vec![plain_badge(light, "Servidor")];
    badges.extend(Platform::ALL.iter().map(|p| plain_badge(pages::platform_light(&status, *p).0, p.label())));
    badges.push(spacer());
    if let Some(error) = crate::section_form::save_error() {
        badges.push(Box::new(label(format!("× El último cambio no se guardó: {error}"), pal().err_ink, 12.0)));
    }
    if let Some(version) = ui.new_version.get() {
        badges.push(small_button(&format!("Hay una versión nueva: {version}"), Kind::Ghost, || settings_page::open_url(hub::update::RELEASES_URL)));
    }
    badges.push(Box::new(label(concat!("v", env!("CARGO_PKG_VERSION")), pal().ink_3, 12.0)));
    if let Ok(form) = &ui.settings {
        badges.push(Box::new(label("Puertos locales", pal().ink_3, 12.0)));
        badges.push(Box::new(label(form.port_summary(), pal().ai, 12.0)));
    }
    let style = pad(Style { size: full_width(27.0), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(18.0) }, 0.0, 14.0, 0.0, 16.0);
    let gap = Style { size: full_width(1.0), flex_shrink: 0.0, ..Default::default() };
    let outer = Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, flex_shrink: 0.0, ..column(0.0) };
    Box::new(
        RawView::new(outer)
            .background(pal().sidebar)
            .child(hairline(pal().line_strong))
            .child(Box::new(RawView::new(gap)))
            .child(hairline(pal().line_strong))
            .child(Box::new(RawView::new(style).with_children(badges))),
    )
}

/// Lo que va a la derecha del título: el estado y los botones de ayuda y vista previa.
fn header_actions(ui: &Ui, tool: &tools::Tool, help_open: bool, preview_open: bool) -> Option<BoxedWidget> {
    let index = ui.tool.get();
    let mut items: Vec<BoxedWidget> = pages::tool_badge(ui, tool.key).into_iter().collect();
    if preview_page::has_preview(tool.key) && !help_open {
        let preview = ui.preview.clone();
        let name = if preview_open { "Ocultar vista previa" } else { "Vista previa" };
        items.push(small_button(name, Kind::Normal, move || preview.set((!preview_open).then_some(index))));
    }
    if help_page::has_help(tool.key) {
        let help = ui.help.clone();
        items.push(small_button(if help_open { "Volver" } else { "Ayuda" }, Kind::Normal, move || help.set((!help_open).then_some(index))));
    }
    (!items.is_empty()).then(|| Box::new(RawView::new(Style { align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(8.0) }).with_children(items)) as BoxedWidget)
}

/// La herramienta con su vista previa al costado.
fn with_preview(ui: &Ui, key: &str, body: BoxedWidget) -> BoxedWidget {
    let main = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Percent(1.0) }, ..column(0.0) };
    let outer = Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) },
        align_items: Some(AlignItems::Stretch),
        ..row(0.0)
    };
    Box::new(RawView::new(outer).child(Box::new(RawView::new(main).child(body))).child(preview_page::side(ui, key)))
}

fn tool_body(ui: &Ui, tool: &tools::Tool) -> BoxedWidget {
    match tool.key {
        "home" => pages::home(ui),
        "multichat" => pages::chat(ui),
        "tts" => tts_page::page(ui),
        "alerts" => alerts_page::page(ui),
        "canvas" => canvas_page::page(ui),
        "subathon" => subathon_page::page(ui),
        "community" => community_page::page(ui),
        "videoshare" => videoshare_page::page(ui),
        "kickplays" => kickplays_page::page(ui),
        "chaos" => chaos_page::page(ui),
        "deck" => deck_page::page(ui),
        "aichar" => aichar_page::page(ui),
        "clipper" => clipper_page::page(ui),
        "emotes" => emotes_page::page(ui),
        "points" => points_page::page(ui),
        "nowplaying" => nowplaying_page::page(ui),
        "themes" => themes_page::page(ui),
        "commands" => commands_page::page(ui),
        "summary" => summary_page::page(ui),
        "settings" => match &ui.settings {
            Ok(form) => settings_page::page(form),
            Err(e) => paragraph(format!("× {e}"), pal().err_ink, 13.0),
        },
        _ => pages::pending(tool),
    }
}

pub(crate) fn content(ui: &Ui, tool: &tools::Tool) -> BoxedWidget {
    let index = ui.tool.get();
    let help_open = ui.help.get() == Some(index) && help_page::has_help(tool.key);
    let preview_open = !help_open && ui.preview.get() == Some(index) && preview_page::has_preview(tool.key);
    // Con la vista previa al lado o la ventana angosta, las columnas van una abajo de la otra
    let width = ui.width.get() - SIDEBAR_WIDTH;
    let narrow = width < STACK_BELOW;
    let body = if help_open {
        help_page::page(tool.key, &ui.help_scroll)
    } else if preview_open {
        set_stacked(true);
        set_content_width(width / 2.0, true);
        let body = tool_body(ui, tool);
        set_stacked(false);
        with_preview(ui, tool.key, body)
    } else {
        set_stacked(narrow);
        set_content_width(width, narrow);
        let body = tool_body(ui, tool);
        set_stacked(false);
        body
    };
    let description = tools::description(tool);
    let header = tool_header(tool.number, tool.title, &description, header_actions(ui, tool, help_open, preview_open));
    let mut page = vec![header];
    if help_open || !matches!(tool.key, "multichat" | "commands" | "tts" | "alerts" | "subathon" | "community" | "points" | "emotes" | "videoshare" | "chaos" | "deck" | "aichar" | "clipper") {
        page.push(hairline(pal().line_strong));
    }
    page.push(body);
    // El encabezado se dibuja al final, para tapar lo que se asoma del contenido (ver `pages::stack`)
    page.reverse();
    let style = Style {
        flex_direction: FlexDirection::ColumnReverse,
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Percent(1.0) },
        ..column(0.0)
    };
    Box::new(RawView::new(style).background(pal().paper).with_children(page))
}

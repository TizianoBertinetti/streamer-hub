//! Componentes de la interfaz, con las medidas de `uplifto_ui/kit.py` y su hoja de estilos: paneles con
//! marca bermellón, botones con borde de tecla, pestañas de índice, luces de estado y tarjetas.

use crate::theme::*;
use creamui_core::layout::{
    AlignItems, Dimension, FlexWrap, JustifyContent, LengthPercentage, LengthPercentageAuto, Position, Rect, Size as LayoutSize, Style,
};
use creamui_core::{BoxedWidget, StateStyle, Styled as _, TextAlign};
use creamui_theme::Color;
use creamui_widgets::layout::{column, fixed, row};
use creamui_widgets::{RawButton, RawCheckbox, RawSlider, RawText, RawView, Select, SelectController, TextArea, TextController, TextInput};
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    /// Con la vista previa abierta no entran dos columnas: van una abajo de la otra.
    static STACKED: Cell<bool> = const { Cell::new(false) };
    /// Cuántas letras entran en una lista desplegable de un formulario (depende del ancho de la ventana).
    static SELECT_CHARS: Cell<usize> = const { Cell::new(usize::MAX) };
}

pub fn set_stacked(stacked: bool) {
    STACKED.with(|cell| cell.set(stacked));
}

/// Debajo de este ancho de contenido las dos columnas no entran: van una abajo de la otra.
pub const STACK_BELOW: f32 = 820.0;

/// Ajusta las medidas al ancho del contenido (la ventana sin la barra lateral). Las listas desplegables no
/// cortan su texto: si no entra, pasa a otro renglón y queda tapado, así que se acorta antes.
pub fn set_content_width(width: f32, stacked: bool) {
    let page = width - 2.0 * PAGE_MARGIN;
    let column = if stacked { page } else { (page - GAP) / 2.0 };
    // Relleno del panel, rótulo, separación y la flecha de la lista
    let room = column - 24.0 - 170.0 - 12.0 - 48.0;
    let chars = (room / (6.8 * fs(1.0))).floor().max(8.0) as usize;
    SELECT_CHARS.with(|cell| cell.set(chars));
}

/// Acorta un texto a `max` letras con «…».
pub fn elide(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

pub const GAP: f32 = 16.0;
pub const PAGE_MARGIN: f32 = 28.0;

/// Relleno con los cuatro lados: arriba, derecha, abajo, izquierda.
pub fn pad(mut style: Style, top: f32, right: f32, bottom: f32, left: f32) -> Style {
    style.padding = Rect {
        top: LengthPercentage::Length(top),
        right: LengthPercentage::Length(right),
        bottom: LengthPercentage::Length(bottom),
        left: LengthPercentage::Length(left),
    };
    style
}

fn margin_top(mut style: Style, top: f32) -> Style {
    style.margin.top = LengthPercentageAuto::Length(top);
    style
}

fn pinned(left: Option<f32>, right: Option<f32>, top: Option<f32>, bottom: Option<f32>) -> Rect<LengthPercentageAuto> {
    let side = |value: Option<f32>| value.map_or(LengthPercentageAuto::Auto, LengthPercentageAuto::Length);
    Rect { left: side(left), right: side(right), top: side(top), bottom: side(bottom) }
}

/// Franja de color pegada a un borde, encima del contenido.
fn strip(color: Color, size: LayoutSize<Dimension>, inset: Rect<LengthPercentageAuto>) -> BoxedWidget {
    let style = Style { position: Position::Absolute, size, inset, ..Default::default() };
    Box::new(RawView::new(style).background(color))
}

/// Texto de una línea con su ancho natural.
pub fn label(content: impl Into<String>, color: Color, size: f32) -> RawText {
    let style = Style { flex_shrink: 0.0, ..Default::default() };
    RawText::new(content.into(), color, fs(size)).text_align(TextAlign::Start).font_family(F_UI).layout(style)
}

/// Una línea de texto de alto fijo que ocupa el ancho disponible.
pub fn text(content: impl Into<String>, color: Color, size: f32, height: f32) -> BoxedWidget {
    let style = Style {
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(height) },
        flex_shrink: 0.0,
        ..Default::default()
    };
    Box::new(RawText::new(content.into(), color, fs(size)).text_align(TextAlign::Start).font_family(F_UI).layout(style))
}

/// Párrafo que se parte en renglones según el ancho.
pub fn paragraph(content: impl Into<String>, color: Color, size: f32) -> BoxedWidget {
    let style = Style {
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto },
        flex_shrink: 0.0,
        ..Default::default()
    };
    Box::new(RawText::new(content.into(), color, fs(size)).text_align(TextAlign::Start).font_family(F_UI).layout(style))
}

/// Aclaración con la marca ※.
pub fn note(content: impl AsRef<str>) -> BoxedWidget {
    paragraph(format!("※ {}", content.as_ref()), pal().ink_2, 12.0)
}

/// Rótulo chico en mayúsculas (secciones del índice y de Inicio).
pub fn caption(content: &str) -> RawText {
    label(content.to_uppercase(), pal().ink_3, 11.0).bold(true)
}

/// Franja horizontal de color.
pub fn bar(color: Color, height: f32) -> BoxedWidget {
    let style = Style {
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(height) },
        flex_shrink: 0.0,
        ..Default::default()
    };
    Box::new(RawView::new(style).background(color))
}

/// Barra de avance: `share` va de 0 a 1.
pub fn progress_bar(share: f32) -> BoxedWidget {
    let outer = Style {
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(6.0) },
        flex_shrink: 0.0,
        ..row(0.0)
    };
    let fill = Style {
        size: LayoutSize { width: Dimension::Percent(share.clamp(0.0, 1.0)), height: Dimension::Percent(1.0) },
        ..Default::default()
    };
    Box::new(RawView::new(outer).background(pal().line).child(Box::new(RawView::new(fill).background(pal().shu))))
}

/// Filete fino horizontal.
pub fn hairline(color: Color) -> BoxedWidget {
    bar(color, 1.0)
}

/// Espacio que empuja lo que sigue hacia el otro lado.
pub fn spacer() -> BoxedWidget {
    Box::new(RawView::new(Style { flex_grow: 1.0, ..Default::default() }))
}

/// Una fila centrada verticalmente.
pub fn line(gap: f32, children: Vec<BoxedWidget>) -> BoxedWidget {
    let style = Style {
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto },
        align_items: Some(AlignItems::Center),
        flex_shrink: 0.0,
        // Lo que no entra pasa a la fila de abajo en vez de salirse del panel
        flex_wrap: FlexWrap::Wrap,
        ..row(gap)
    };
    Box::new(RawView::new(style).with_children(children))
}

/// Filas apiladas con su propia separación.
pub fn rows(gap: f32, children: Vec<BoxedWidget>) -> BoxedWidget {
    let style = Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, flex_shrink: 0.0, ..column(gap) };
    Box::new(RawView::new(style).with_children(children))
}

/// Fila para el lugar de un campo: ocupa lo que le deja el rótulo.
pub fn field_line(gap: f32, children: Vec<BoxedWidget>) -> BoxedWidget {
    let style = Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Auto },
        align_items: Some(AlignItems::Center),
        flex_wrap: FlexWrap::Wrap,
        ..row(gap)
    };
    Box::new(RawView::new(style).with_children(children))
}

/// Dos columnas parejas que arrancan arriba.
pub fn columns(mut left: Vec<BoxedWidget>, right: Vec<BoxedWidget>) -> BoxedWidget {
    if STACKED.with(Cell::get) {
        left.extend(right);
        return rows(GAP, left);
    }
    let side = || Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        flex_basis: Dimension::Length(0.0),
        size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Auto },
        ..column(GAP)
    };
    let style = Style {
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto },
        align_items: Some(AlignItems::Start),
        flex_shrink: 0.0,
        ..row(GAP)
    };
    Box::new(RawView::new(style).child(Box::new(RawView::new(side()).with_children(left))).child(Box::new(RawView::new(side()).with_children(right))))
}

/// Sello bermellón con su marco interior, como el hanko de la app.
pub fn seal(letter: &str, side: f32) -> BoxedWidget {
    let inset = (side * 0.09).max(2.0);
    let outer = pad(Style { size: fixed(side, side), flex_shrink: 0.0, ..row(0.0) }, inset, inset, inset, inset);
    let frame = Style {
        flex_grow: 1.0,
        justify_content: Some(JustifyContent::Center),
        align_items: Some(AlignItems::Center),
        ..row(0.0)
    };
    let frame = RawView::new(frame).border(pal().on_shu, (side * 0.035).max(1.0)).child(Box::new(label(letter, pal().on_shu, side * 0.56 / text_scale()).bold(true)));
    Box::new(RawView::new(outer).background(pal().shu).child(Box::new(frame)))
}

/// Número de sección en recuadro claro con letra oscura, como en los manuales impresos.
pub fn number_box(number: &str) -> BoxedWidget {
    let style = pad(Style { flex_shrink: 0.0, align_items: Some(AlignItems::Center), ..row(0.0) }, 1.0, 8.0, 2.0, 8.0);
    Box::new(RawView::new(style).background(pal().ink).child(Box::new(label(number, pal().paper, 12.0).font_family(F_DISPLAY))))
}

/// Encabezado de herramienta: número, título grande, descripción y, a la derecha, su estado.
pub fn tool_header(number: &str, title: &str, description: &str, right: Option<BoxedWidget>) -> BoxedWidget {
    let style = pad(
        Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, flex_shrink: 0.0, ..column(1.0) },
        22.0,
        PAGE_MARGIN,
        12.0,
        PAGE_MARGIN,
    );
    let mut title_row = vec![Box::new(label(title, pal().ink, 28.0).font_family(F_DISPLAY)) as BoxedWidget, spacer()];
    title_row.extend(right);
    let number_row = Style { flex_shrink: 0.0, ..row(0.0) };
    Box::new(
        RawView::new(style)
            .background(pal().paper)
            .child(Box::new(RawView::new(number_row).child(number_box(number))))
            .child(line(12.0, title_row))
            .child(paragraph(description, pal().ink_2, 13.0)),
    )
}

/// Panel: franja de título con la marca bermellón, acciones a la derecha y contenido.
pub fn panel_with(title: &str, actions: Vec<BoxedWidget>, grow: bool, body: Vec<BoxedWidget>) -> BoxedWidget {
    let height = if grow { Dimension::Percent(1.0) } else { Dimension::Auto };
    let style = Style {
        flex_grow: if grow { 1.0 } else { 0.0 },
        flex_shrink: if grow { 1.0 } else { 0.0 },
        size: LayoutSize { width: Dimension::Percent(1.0), height },
        ..column(0.0)
    };
    let head_style = pad(
        Style {
            size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(34.0) },
            align_items: Some(AlignItems::Center),
            flex_shrink: 0.0,
            ..row(8.0)
        },
        0.0,
        6.0,
        0.0,
        12.0,
    );
    let mark = RawView::new(Style { size: fixed(6.0, 6.0), flex_shrink: 0.0, ..Default::default() }).background(pal().shu);
    let mut head = RawView::new(head_style)
        .background(pal().panel_head)
        .child(Box::new(mark))
        .child(Box::new(label(title.to_uppercase(), pal().ink, 11.0).bold(true)))
        .child(spacer());
    for action in actions {
        head = head.child(action);
    }
    let body_style = pad(
        Style { flex_grow: if grow { 1.0 } else { 0.0 }, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, ..column(10.0) },
        12.0,
        14.0,
        14.0,
        14.0,
    );
    Box::new(
        RawView::new(style)
            .background(pal().panel)
            .border(pal().line, 1.0)
            .child(Box::new(head))
            .child(hairline(pal().line))
            .child(Box::new(RawView::new(body_style).with_children(body))),
    )
}

pub fn panel(title: &str, body: Vec<BoxedWidget>) -> BoxedWidget {
    panel_with(title, Vec::new(), false, body)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Light {
    Ok,
    Warn,
    Error,
    Idle,
}

impl Light {
    fn colors(self) -> (Color, Color, Color) {
        match self {
            Light::Ok => (pal().ok_ink, pal().ok_bg, pal().ok_dot),
            Light::Warn => (pal().warn_ink, pal().warn_bg, pal().warn_dot),
            Light::Error => (pal().err_ink, pal().err_bg, pal().err_dot),
            Light::Idle => (pal().idle_ink, pal().idle_bg, pal().idle_dot),
        }
    }
}

fn dot(color: Color) -> BoxedWidget {
    let style = Style { size: fixed(7.0, 7.0), flex_shrink: 0.0, ..Default::default() };
    Box::new(RawView::new(style).background(color).corner_radius(3.5))
}

/// Luz de estado en su recuadro, como `StatusBadge`.
pub fn status_badge(light: Light, content: &str) -> BoxedWidget {
    let (ink, background, color) = light.colors();
    let style = pad(
        Style { size: LayoutSize { width: Dimension::Auto, height: Dimension::Length(22.0) }, align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(6.0) },
        0.0,
        10.0,
        0.0,
        10.0,
    );
    Box::new(
        RawView::new(style)
            .background(background)
            .border(pal().line, 1.0)
            .corner_radius(2.0)
            .child(dot(color))
            .child(Box::new(label(content, ink, 12.0).bold(true))),
    )
}

/// Luz sin recuadro, para la barra de estado.
pub fn plain_badge(light: Light, content: &str) -> BoxedWidget {
    let style = Style { align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(6.0) };
    Box::new(RawView::new(style).child(dot(light.colors().2)).child(Box::new(label(content, pal().ink_2, 12.0))))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Normal,
    Primary,
    Ghost,
    Danger,
}

fn make_button(content: &str, kind: Kind, small: bool, on_click: impl Fn() + 'static) -> BoxedWidget {
    let (face, hover, press, border, edge, ink) = match kind {
        Kind::Normal => (pal().field, pal().hover, pal().key_press, pal().line_strong, Some(pal().key_edge), pal().ink),
        Kind::Primary => (pal().shu, pal().shu_hover, pal().shu_press, pal().shu_press, Some(pal().shu_edge), pal().on_shu),
        Kind::Ghost => (TRANSPARENT, pal().hover, pal().key_press, TRANSPARENT, None, pal().ink_2),
        Kind::Danger => (pal().field, pal().err_bg, pal().key_press, pal().line_strong, Some(pal().key_edge), pal().err_ink),
    };
    let (height, side, size) = if small { (24.0, 9.0, 12.0) } else { (30.0, 14.0, 13.0) };
    let style = Style {
        size: LayoutSize { width: Dimension::Auto, height: Dimension::Length(height) },
        flex_shrink: 0.0,
        ..column(0.0)
    };
    let inner = pad(
        Style {
            flex_grow: 1.0,
            justify_content: Some(JustifyContent::Center),
            align_items: Some(AlignItems::Center),
            ..row(0.0)
        },
        0.0,
        side,
        0.0,
        side,
    );
    let mut button = RawButton::new(style, on_click)
        .background(face)
        .border(border, 1.0)
        .corner_radius(2.0)
        .hover_style(StateStyle::new().background(hover))
        .pressed_style(StateStyle::new().background(press))
        .child(Box::new(RawView::new(inner).child(Box::new(label(content, ink, size).bold(kind == Kind::Primary)))));
    // El borde de tecla va en la fila, no flotando: lo flotante se escapa del área con scroll
    if let Some(edge) = edge {
        button = button.child(bar(edge, 2.0));
    }
    Box::new(button)
}

pub fn button(content: &str, kind: Kind, on_click: impl Fn() + 'static) -> BoxedWidget {
    make_button(content, kind, false, on_click)
}

/// Botón chico, para las franjas de los paneles y las filas de una lista.
pub fn small_button(content: &str, kind: Kind, on_click: impl Fn() + 'static) -> BoxedWidget {
    make_button(content, kind, true, on_click)
}

/// Pestañas de índice: la elegida se apoya sobre la línea y lleva el filo bermellón.
pub fn index_tabs(labels: &[&str], active: usize, on_select: impl Fn(usize) + Clone + 'static) -> BoxedWidget {
    let bar = pad(
        Style {
            size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(35.0) },
            align_items: Some(AlignItems::End),
            flex_shrink: 0.0,
            ..row(3.0)
        },
        0.0,
        PAGE_MARGIN,
        0.0,
        PAGE_MARGIN,
    );
    // La línea va primero: la pestaña elegida se dibuja encima y la corta.
    let base = LayoutSize { width: Dimension::Auto, height: Dimension::Length(1.0) };
    let mut tabs = RawView::new(bar).background(pal().paper).child(strip(pal().line_strong, base, pinned(Some(0.0), Some(0.0), None, Some(0.0))));
    for (index, name) in labels.iter().enumerate() {
        let selected = index == active;
        let mut style = pad(
            Style {
                size: LayoutSize { width: Dimension::Auto, height: Dimension::Length(if selected { 35.0 } else { 31.0 }) },
                min_size: LayoutSize { width: Dimension::Length(100.0), height: Dimension::Auto },
                justify_content: Some(JustifyContent::Center),
                align_items: Some(AlignItems::Center),
                flex_shrink: 0.0,
                ..row(0.0)
            },
            0.0,
            18.0,
            0.0,
            18.0,
        );
        if !selected {
            style.margin.bottom = LengthPercentageAuto::Length(1.0);
        }
        let select = on_select.clone();
        let mut tab = RawButton::new(style, move || select(index))
            .background(if selected { pal().paper } else { pal().sidebar })
            .border(if selected { pal().line_strong } else { pal().line }, 1.0)
            .child(Box::new(label(*name, if selected { pal().ink } else { pal().ink_2 }, 13.0)));
        if selected {
            let edge = LayoutSize { width: Dimension::Auto, height: Dimension::Length(2.0) };
            tab = tab
                .child(strip(pal().shu, edge, pinned(Some(0.0), Some(0.0), Some(0.0), None)))
                .child(strip(pal().paper, base, pinned(Some(1.0), Some(1.0), None, Some(0.0))));
        } else {
            tab = tab.hover_style(StateStyle::new().background(pal().hover));
        }
        tabs = tabs.child(Box::new(tab));
    }
    Box::new(tabs)
}

/// Medidas de un control de 30 de alto que ocupa el ancho que haya: en una fila crece desde 0 (y no
/// empuja a los de al lado); apilado, se estira a todo el ancho en vez de quedar en 0.
fn grow_style(base: Style, grows: bool, width: Dimension) -> Style {
    if !grows {
        return Style { size: LayoutSize { width, height: Dimension::Length(30.0) }, ..base };
    }
    Style {
        size: LayoutSize { width: Dimension::Auto, height: Dimension::Length(30.0) },
        min_size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Length(30.0) },
        flex_basis: Dimension::Length(0.0),
        align_self: Some(AlignItems::Stretch),
        ..base
    }
}

fn field(controller: &TextController, placeholder: &str, width: Dimension) -> TextInput {
    let grows = matches!(width, Dimension::Percent(_));
    let style = Style {
        flex_grow: if grows { 1.0 } else { 0.0 },
        flex_shrink: if grows { 1.0 } else { 0.0 },
        ..grow_style(TextInput::default_style(), grows, width)
    };
    TextInput::controlled_with_style(pad(style, 0.0, 8.0, 0.0, 8.0), controller)
        .placeholder(placeholder)
        .font_size(13.0)
        .background(pal().field)
        .border(pal().line_strong, 1.0)
        .corner_radius(2.0)
        .hover_style(StateStyle::new().border(pal().ink_3, 1.0))
        .focus_style(StateStyle::new().border(pal().ai, 1.0))
}

/// Campo de texto con el fondo y el borde de la app.
pub fn password_commit(controller: &TextController, placeholder: &str, width: Dimension, on_commit: impl Fn() + 'static) -> BoxedWidget {
    let on_commit = Rc::new(on_commit);
    let on_blur = on_commit.clone();
    Box::new(field(controller, placeholder, width).password().on_submit(move || on_commit()).on_focus_change(move |focused| {
        if !focused {
            on_blur();
        }
    }))
}

pub fn password_field(controller: &TextController, placeholder: &str, width: Dimension) -> BoxedWidget {
    Box::new(field(controller, placeholder, width).password())
}

pub fn text_field(controller: &TextController, placeholder: &str, width: Dimension) -> BoxedWidget {
    Box::new(field(controller, placeholder, width))
}

/// Campo que avisa solo al apretar Enter.
pub fn submit_field(controller: &TextController, placeholder: &str, width: Dimension, on_submit: impl Fn() + 'static) -> BoxedWidget {
    Box::new(field(controller, placeholder, width).on_submit(on_submit))
}

/// Campo que avisa al apretar Enter o al salir de él.
pub fn commit_field(controller: &TextController, placeholder: &str, width: Dimension, on_commit: impl Fn() + 'static) -> BoxedWidget {
    let on_commit = Rc::new(on_commit);
    let on_blur = on_commit.clone();
    Box::new(field(controller, placeholder, width).on_submit(move || on_commit()).on_focus_change(move |focused| {
        if !focused {
            on_blur();
        }
    }))
}

/// Texto de varias líneas, en letra de código.
pub fn text_area(controller: &TextController, placeholder: &str, height: f32) -> BoxedWidget {
    let style = pad(
        Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(height) }, flex_shrink: 0.0, ..Default::default() },
        6.0,
        8.0,
        6.0,
        8.0,
    );
    Box::new(
        TextArea::controlled_with_style(style, controller)
            .placeholder(placeholder)
            .font_size(12.0)
            .font_family(F_MONO)
            .background(pal().field)
            .border(pal().line_strong, 1.0)
            .corner_radius(2.0)
            .focus_style(StateStyle::new().border(pal().ai, 1.0)),
    )
}

/// La casilla sola, para las filas de una lista.
pub fn check_box(checked: bool, on_toggle: impl Fn() + 'static) -> BoxedWidget {
    Box::new(RawCheckbox::new(16.0, checked, pal().shu, pal().line_strong, on_toggle).check_color(pal().on_shu).background(pal().field).corner_radius(2.0))
}

/// Casilla con su texto: se puede tocar cualquiera de los dos.
pub fn check(name: &str, checked: bool, on_toggle: impl Fn() + 'static) -> BoxedWidget {
    let on_toggle = Rc::new(on_toggle);
    let on_label = on_toggle.clone();
    // Si no entra, el texto sigue en otro renglón en vez de salirse del panel
    let narrow = LayoutSize { width: Dimension::Length(0.0), height: Dimension::Auto };
    let style = Style { align_items: Some(AlignItems::Center), flex_shrink: 1.0, min_size: narrow, ..row(8.0) };
    let words = RawText::new(name.to_string(), pal().ink, fs(13.0)).text_align(TextAlign::Start).font_family(F_UI).layout(Style { flex_shrink: 1.0, min_size: narrow, ..Default::default() });
    let text = RawButton::new(Style { flex_shrink: 1.0, min_size: narrow, ..Default::default() }, move || on_label()).child(Box::new(words));
    Box::new(RawView::new(style).child(check_box(checked, move || on_toggle())).child(Box::new(text)))
}

/// Selector de opciones lado a lado, como Claro / Oscuro.
pub fn segmented(options: &[&str], active: usize, on_select: impl Fn(usize) + Clone + 'static) -> BoxedWidget {
    // Si no entra, las opciones siguen abajo en vez de salirse del panel
    let style = Style { flex_shrink: 1.0, flex_wrap: FlexWrap::Wrap, min_size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Auto }, ..row(0.0) };
    let mut group = RawView::new(style).background(pal().field).border(pal().line_strong, 1.0).corner_radius(2.0);
    for (index, name) in options.iter().enumerate() {
        let selected = index == active;
        let item = pad(
            Style {
                size: LayoutSize { width: Dimension::Auto, height: Dimension::Length(26.0) },
                justify_content: Some(JustifyContent::Center),
                align_items: Some(AlignItems::Center),
                flex_shrink: 0.0,
                ..row(0.0)
            },
            0.0,
            14.0,
            0.0,
            14.0,
        );
        let select = on_select.clone();
        let mut button = RawButton::new(item, move || select(index))
            .background(if selected { pal().ink } else { TRANSPARENT })
            .child(Box::new(label(*name, if selected { pal().paper } else { pal().ink_2 }, 12.0)));
        if !selected {
            button = button.hover_style(StateStyle::new().background(pal().hover));
        }
        group = group.child(Box::new(button));
    }
    Box::new(group)
}

/// Lista desplegable que ocupa el ancho disponible.
pub fn select(options: &[String], controller: &SelectController, on_select: impl Fn(usize) + 'static) -> BoxedWidget {
    let max = SELECT_CHARS.with(Cell::get);
    let shown: Vec<String> = options.iter().map(|name| elide(name, max)).collect();
    let names: Vec<&str> = shown.iter().map(String::as_str).collect();
    let style = Style { flex_grow: 1.0, flex_shrink: 1.0, ..grow_style(Style::default(), true, Dimension::Auto) };
    Box::new(Select::controlled(&names, controller.clone()).on_select(on_select).layout(style))
}

/// Deslizador de 0 a 1 que ocupa el ancho disponible.
pub fn slider(value: f32, on_change: impl Fn(f32) + 'static) -> BoxedWidget {
    let style = Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Length(22.0) },
        ..Default::default()
    };
    Box::new(RawSlider::new(style, value, pal().line_strong, pal().shu, pal().ink, on_change).track(4.0, 2.0).handle(14.0, 2.0))
}

/// Rótulo de ancho fijo, para que los campos queden alineados.
pub fn name_cell(name: BoxedWidget, width: f32) -> BoxedWidget {
    let style = Style { size: fixed(fs(width), fs(20.0)), align_items: Some(AlignItems::Center), flex_shrink: 0.0, ..row(0.0) };
    Box::new(RawView::new(style).child(name))
}

/// Fila de formulario: rótulo a la izquierda y campo a la derecha.
pub fn form_row(name: BoxedWidget, width: f32, field: BoxedWidget) -> BoxedWidget {
    // El campo ocupa lo que deja el rótulo: si es más ancho, se acomoda adentro en vez de bajar de renglón
    line(12.0, vec![name_cell(name, width), field_line(0.0, vec![field])])
}

/// Link de solo lectura y su botón Copiar, para sumar a una fila.
pub fn copy_parts(url: &str, on_copy: impl Fn() + 'static) -> Vec<BoxedWidget> {
    let style = pad(
        Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Length(30.0) },
            align_items: Some(AlignItems::Center),
            ..row(0.0)
        },
        0.0,
        8.0,
        0.0,
        8.0,
    );
    let field = RawView::new(style)
        .background(pal().field_ro)
        .border(pal().line_strong, 1.0)
        .corner_radius(2.0)
        .child(Box::new(label(url, pal().ink_2, 12.0).font_family(F_MONO)));
    vec![Box::new(field), button("Copiar", Kind::Normal, on_copy)]
}

/// Link de solo lectura con su botón Copiar.
pub fn copy_field(url: &str, on_copy: impl Fn() + 'static) -> BoxedWidget {
    line(6.0, copy_parts(url, on_copy))
}

/// Recuadro de lo que se está leyendo ahora, con su filo de color.
pub fn now_playing(caption_text: &str, content: &str, active: bool) -> BoxedWidget {
    let outer = Style {
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto },
        align_items: Some(AlignItems::Stretch),
        flex_shrink: 0.0,
        ..row(0.0)
    };
    let edge = Style { size: LayoutSize { width: Dimension::Length(3.0), height: Dimension::Auto }, flex_shrink: 0.0, ..Default::default() };
    let inner = pad(
        Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Auto }, ..column(3.0) },
        8.0,
        12.0,
        9.0,
        11.0,
    );
    Box::new(
        RawView::new(outer)
            .background(pal().field_ro)
            .border(pal().line, 1.0)
            .child(Box::new(RawView::new(edge).background(if active { pal().shu } else { pal().idle_dot })))
            .child(Box::new(
                RawView::new(inner)
                    .child(Box::new(label(caption_text.to_uppercase(), if active { pal().shu_text } else { pal().ink_3 }, 11.0).bold(true)))
                    .child(paragraph(content, if active { pal().ink } else { pal().ink_3 }, 13.0)),
            )),
    )
}

/// Renglón de una lista: se puede elegir con un clic.
pub fn list_row(selected: bool, on_click: impl Fn() + 'static, children: Vec<BoxedWidget>) -> BoxedWidget {
    let outer = Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, flex_shrink: 0.0, ..column(0.0) };
    let inner = pad(
        Style {
            size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto },
            min_size: LayoutSize { width: Dimension::Auto, height: Dimension::Length(29.0) },
            align_items: Some(AlignItems::Center),
            flex_shrink: 0.0,
            ..row(8.0)
        },
        5.0,
        8.0,
        5.0,
        8.0,
    );
    Box::new(
        RawButton::new(outer, on_click)
            .background(if selected { pal().select_bg } else { pal().field })
            .hover_style(StateStyle::new().background(if selected { pal().select_bg } else { pal().hover }))
            .child(Box::new(RawView::new(inner).with_children(children)))
            .child(hairline(pal().ruled)),
    )
}

/// Renglón con una casilla a la izquierda y el resto para elegirlo.
pub fn pick_row(selected: bool, leading: BoxedWidget, on_click: impl Fn() + 'static, children: Vec<BoxedWidget>) -> BoxedWidget {
    let outer = Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, flex_shrink: 0.0, ..column(0.0) };
    let inner = pad(
        Style {
            size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(29.0) },
            align_items: Some(AlignItems::Center),
            flex_shrink: 0.0,
            ..row(8.0)
        },
        0.0,
        8.0,
        0.0,
        8.0,
    );
    let main = Style {
        flex_grow: 1.0,
        flex_shrink: 1.0,
        size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Percent(1.0) },
        align_items: Some(AlignItems::Center),
        ..row(8.0)
    };
    Box::new(
        RawView::new(outer)
            .background(if selected { pal().select_bg } else { pal().field })
            .child(Box::new(RawView::new(inner).child(leading).child(Box::new(RawButton::new(main, on_click).with_children(children)))))
            .child(hairline(pal().ruled)),
    )
}

/// Marco de una lista, de alto fijo.
pub fn list_box(height: f32, content: BoxedWidget) -> BoxedWidget {
    let style = Style {
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(height) },
        flex_shrink: 0.0,
        ..column(0.0)
    };
    Box::new(RawView::new(style).background(pal().field).border(pal().line_strong, 1.0).corner_radius(2.0).child(content))
}

/// Tarjeta de una herramienta en Inicio.
pub fn tool_card(number: &str, title: &str, description: &str, badge: BoxedWidget, on_open: impl Fn() + 'static) -> BoxedWidget {
    let style = pad(
        Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            flex_basis: Dimension::Length(0.0),
            size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Length(fs(147.0)) },
            ..column(0.0)
        },
        13.0,
        16.0,
        14.0,
        16.0,
    );
    let title_style = margin_top(Style { flex_shrink: 0.0, ..Default::default() }, 6.0);
    let description_style = margin_top(
        Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(fs(38.0)) }, flex_shrink: 0.0, ..column(0.0) },
        6.0,
    );
    Box::new(
        RawButton::new(style, on_open)
            .background(pal().panel)
            .border(pal().line, 1.0)
            .hover_style(StateStyle::new().background(pal().field).border(pal().ink_3, 1.0))
            .child(line(8.0, vec![number_box(number), spacer(), badge]))
            .child(Box::new(RawView::new(title_style).child(Box::new(label(title, pal().ink, 19.0).font_family(F_DISPLAY)))))
            .child(Box::new(RawView::new(description_style).child(paragraph(description, pal().ink_2, 13.0))))
            .child(spacer())
            .child(Box::new(label("Abrir  →", pal().shu_text, 12.0).bold(true))),
    )
}

/// Resultado de una acción: verde si salió bien, rojo si no.
pub fn status_text(ok: bool, content: impl Into<String>) -> BoxedWidget {
    paragraph(content, if ok { pal().ok_ink } else { pal().err_ink }, 12.0)
}

#[cfg(test)]
mod layout_tests {
    use super::elide;

    #[test]
    fn acorta_lo_que_no_entra_en_la_lista() {
        assert_eq!(elide("El predeterminado de Windows", 40), "El predeterminado de Windows");
        assert_eq!(elide("CABLE Output (VB-Audio Virtual Cable)", 14), "CABLE Output…");
        assert_eq!(elide("ñandú", 3), "ña…");
    }
}

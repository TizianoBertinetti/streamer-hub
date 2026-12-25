//! Resumen: lo que pasó en el directo desde que se abrió la app (`app/summary_ui.py`).

use crate::kit::*;
use crate::pages::scroll_page;
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::{AlignItems, Dimension, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Styled as _};
use creamui_reactive::Signal;
use crate::smooth::SmoothScroll;
use creamui_widgets::layout::row;
use creamui_widgets::RawView;
use hub::summary::{event_line, local_time, now_secs, platform_name, span_text, SessionStats};
use crate::mailbox::Mailbox;
use std::cell::RefCell;
use std::rc::Rc;

const GRAPH_HEIGHT: f32 = 70.0;
const GRAPH_BARS: usize = 90;

type Pick = Mailbox<(bool, String)>;

#[derive(Clone)]
pub struct SummaryPage {
    pub stats: Rc<RefCell<SessionStats>>,
    status: Signal<Option<(bool, String)>>,
    /// Se tocó «Empezar de cero» y falta confirmar.
    confirm: Signal<bool>,
    /// Lo que deja el hilo del diálogo de guardar.
    mailbox: Pick,
    scroll: SmoothScroll,
}

impl SummaryPage {
    pub fn new() -> Self {
        SummaryPage {
            stats: Rc::new(RefCell::new(SessionStats::new(now_secs()))),
            status: Signal::new(None),
            confirm: Signal::new(false),
            mailbox: Mailbox::default(),
            scroll: SmoothScroll::default(),
        }
    }
}

/// Barras de mensajes por minuto; si son muchas, se juntan de a grupos.
fn graph(series: &[u64]) -> BoxedWidget {
    let group = series.len().div_ceil(GRAPH_BARS).max(1);
    let bars: Vec<u64> = series.chunks(group).map(|c| c.iter().sum()).collect();
    let top = bars.iter().copied().max().unwrap_or(0).max(1) as f32;
    let style = Style {
        size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(GRAPH_HEIGHT) },
        align_items: Some(AlignItems::End),
        flex_shrink: 0.0,
        ..row(1.0)
    };
    let children = bars
        .iter()
        .map(|n| {
            let height = (*n as f32 / top * GRAPH_HEIGHT).max(1.0);
            let bar = Style {
                flex_grow: 1.0,
                flex_shrink: 1.0,
                size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Length(height) },
                ..Default::default()
            };
            Box::new(RawView::new(bar).background(if *n > 0 { pal().shu } else { pal().line })) as BoxedWidget
        })
        .collect();
    Box::new(RawView::new(style).background(pal().field).border(pal().line_strong, 1.0).with_children(children))
}

fn save(text: String, mailbox: Pick) {
    std::thread::spawn(move || {
        let name = format!("resumen-stream-{}.txt", local_time(now_secs(), "%Y%m%d-%H%M"));
        let Some(path) = rfd::FileDialog::new().set_title("Guardar resumen").set_file_name(name).add_filter("Texto", &["txt"]).save_file() else { return };
        mailbox.put(match std::fs::write(&path, text) {
            Ok(()) => (true, format!("○ Guardado: {}", path.display())),
            Err(e) => (false, format!("× No se pudo guardar: {e}")),
        });
    });
}

pub fn page(ui: &Ui) -> BoxedWidget {
    // Se actualiza una vez por segundo
    let _ = ui.clock.get();
    let form = &ui.summary;
    if let Some(result) = form.mailbox.take() {
        form.status.set(Some(result));
    }
    let now = now_secs();
    let stats = form.stats.borrow();
    let s = stats.summary(now);
    let mut lines = vec![
        format!("Desde las {} · {}", local_time(s.started, "%H:%M"), span_text(s.duration)),
        format!("{} mensajes de {} personas", s.messages, s.chatters),
    ];
    if !s.platforms.is_empty() {
        lines.push(s.platforms.iter().map(|(name, n)| format!("{name} {n}")).collect::<Vec<_>>().join(" · "));
    }
    if let Some((minute, n)) = s.peak {
        lines.push(format!("Pico: {n} mensajes en el minuto {}", minute + 1));
    }

    let reset = if form.confirm.get() {
        let (no, form) = (form.confirm.clone(), form.clone());
        let yes = small_button("Sí, borrar lo contado", Kind::Danger, move || {
            form.confirm.set(false);
            *form.stats.borrow_mut() = SessionStats::new(now_secs());
            form.status.set(Some((true, "Resumen nuevo desde ahora.".to_string())));
        });
        vec![yes, small_button("No", Kind::Normal, move || no.set(false))]
    } else {
        let ask = form.confirm.clone();
        vec![small_button("Empezar de cero", Kind::Ghost, move || ask.set(true))]
    };
    let text = stats.as_text(now);
    let copy = {
        let (text, status) = (text.clone(), form.status.clone());
        move || {
            let done = arboard::Clipboard::new().and_then(|mut c| c.set_text(text.clone()));
            status.set(Some(match done {
                Ok(()) => (true, "○ Copiado.".to_string()),
                Err(e) => (false, format!("× No se pudo copiar: {e}")),
            }));
        }
    };
    let store = {
        let mailbox = form.mailbox.clone();
        move || save(text.clone(), mailbox.clone())
    };
    let mut totals: Vec<BoxedWidget> = lines.into_iter().map(|l| paragraph(l, pal().ink, 13.0)).collect();
    totals.push(Box::new(label("Mensajes por minuto", pal().ink_2, 12.0)));
    totals.push(graph(&stats.series(now)));
    totals.push(line(8.0, vec![button("Copiar resumen", Kind::Primary, copy), button("Guardar…", Kind::Normal, store)]));
    totals.extend(form.status.get().map(|(ok, content)| status_text(ok, content)));
    totals.push(note("Cuenta desde que abriste la app (o desde «Empezar de cero»). Al cerrarla se pierde: guardalo antes si lo querés conservar."));

    let mut events: Vec<BoxedWidget> = s.events.iter().map(|(name, n, amount)| paragraph(event_line(name, *n, *amount), pal().ink, 13.0)).collect();
    if events.is_empty() {
        events.push(paragraph("Todavía no hubo follows, subs, regalos ni raids.", pal().ink_2, 13.0));
    }
    events.extend(s.highlights.iter().rev().map(|(at, text)| paragraph(format!("{}  {text}", local_time(*at, "%H:%M")), pal().ink_2, 12.0)));

    let mut top: Vec<BoxedWidget> = s
        .top
        .iter()
        .enumerate()
        .map(|(i, (name, platform, n))| paragraph(format!("{}. {name} ({}) — {n}", i + 1, platform_name(platform)), pal().ink, 13.0))
        .collect();
    if top.is_empty() {
        top.push(paragraph("Todavía no escribió nadie.", pal().ink_2, 13.0));
    }
    let left = vec![panel_with("Este stream", reset, false, totals), panel("Eventos", events)];
    scroll_page(&form.scroll, vec![columns(left, vec![panel("Los que más escribieron", top)])])
}

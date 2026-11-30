//! Ahora suena: qué se reproduce en Windows y cuándo se muestra en OBS (`app/nowplaying_ui.py`).

use crate::kit::*;
use crate::pages::{console, log_line, scroll_page};
use crate::section_form::{field, Choices, SectionForm};
use crate::settings_page::{self, NetCommand};
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::{AlignItems, Dimension, JustifyContent, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Styled as _};
use creamui_reactive::Signal;
use crate::smooth::SmoothScroll;
use creamui_widgets::layout::{column, fixed, row};
use creamui_widgets::{AutoScrollController, RawView};
use hub::config::Config;
use hub::nowplaying::{app_name, default_settings, pick_session, status_name, NowPlaying, Session};
use hub::summary::{local_time, now_secs};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const POSITIONS: Choices = &[
    ("bottom-left", "Abajo a la izquierda"),
    ("bottom-right", "Abajo a la derecha"),
    ("top-left", "Arriba a la izquierda"),
    ("top-right", "Arriba a la derecha"),
    ("top", "Arriba al centro"),
    ("bottom", "Abajo al centro"),
];
const MODES: Choices = &[("always", "Fijo"), ("change", "Al cambiar de tema"), ("command", "Solo con comando")];
const STYLES: Choices = &[("paper", "Papel"), ("lacquer", "Laca")];
const COVER: f32 = 88.0;
const MAX_LOG: usize = 300;

#[derive(Clone)]
pub struct NowPlayingPage {
    pub engine: Rc<RefCell<NowPlaying>>,
    /// Lo lee el hilo que le pregunta a Windows.
    pub watching: Arc<AtomicBool>,
    form: SectionForm,
    net: UnboundedSender<NetCommand>,
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    scroll: SmoothScroll,
    status: Signal<Option<(bool, String)>>,
}

impl NowPlayingPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let defaults = default_settings();
        let settings = config.section("nowplaying", &defaults);
        let watching = Arc::new(AtomicBool::new(settings["enabled"].as_bool().unwrap_or(true)));
        let engine = Rc::new(RefCell::new(NowPlaying::new(settings)));
        let (shared, flag) = (engine.clone(), watching.clone());
        let form = SectionForm::new(config, "nowplaying", &defaults, move |values| {
            flag.store(values["enabled"].as_bool().unwrap_or(true), Ordering::Relaxed);
            shared.borrow_mut().set_settings(values.clone(), now_secs());
        });
        NowPlayingPage {
            engine,
            watching,
            form,
            net,
            log: Signal::new(Vec::new()),
            log_scroll: AutoScrollController::new(),
            scroll: SmoothScroll::default(),
            status: Signal::new(None),
        }
    }

    pub fn set_sessions(&self, sessions: Vec<Session>) {
        self.engine.borrow_mut().set_sessions(sessions, now_secs());
    }

    /// Después de cada lote de eventos: oculta a tiempo, registra y avisa al overlay.
    pub fn sync(&self) {
        let now = now_secs();
        let mut engine = self.engine.borrow_mut();
        engine.tick(now);
        let logs = engine.take_logs();
        if let Some(state) = engine.take_outgoing() {
            let _ = self.net.send(NetCommand::OverlayState("nowplaying_state", state));
        }
        drop(engine);
        if !logs.is_empty() {
            let time = local_time(now, "%H:%M:%S");
            self.log.update(|list| {
                list.extend(logs.iter().map(|l| format!("[{time}] {l}")));
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
    }

    pub fn badge(&self) -> (Light, &'static str) {
        if self.engine.borrow().enabled() {
            (Light::Ok, "Detectando")
        } else {
            (Light::Idle, "Apagado")
        }
    }
}

fn cover(ui: &Ui, page: &NowPlayingPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let image = engine.track.as_ref().filter(|t| !t.thumb.is_empty()).and_then(|t| {
        if t.thumb.starts_with("https://") {
            ui.images.url(&t.thumb)
        } else {
            ui.images.inline(&format!("{}|{}", t.key, t.thumb.len()), &t.thumb)
        }
    });
    drop(engine);
    if let Some(data) = image {
        return crate::images::picture(data, COVER, COVER, creamui_image::ImageFit::Cover);
    }
    let style = Style {
        size: fixed(COVER, COVER),
        justify_content: Some(JustifyContent::Center),
        align_items: Some(AlignItems::Center),
        flex_shrink: 0.0,
        ..row(0.0)
    };
    Box::new(RawView::new(style).background(pal().field).border(pal().line_strong, 1.0).child(Box::new(label("M", pal().ink_3, 30.0).font_family(F_DISPLAY))))
}

fn now_panel(ui: &Ui, page: &NowPlayingPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let (app, title, artist) = match (&engine.track, engine.enabled()) {
        (_, false) => (String::new(), "Detección apagada".to_string(), String::new()),
        (None, true) => (String::new(), "No suena nada".to_string(), "Reproducí algo en Spotify o en el navegador.".to_string()),
        (Some(t), true) => (t.app.to_uppercase(), t.title.clone(), t.artist.clone()),
    };
    let visible = engine.track.as_ref().map(|_| engine.visible);
    drop(engine);
    let mut info: Vec<BoxedWidget> = Vec::new();
    if !app.is_empty() {
        info.push(Box::new(caption(&app)));
    }
    info.push(paragraph(title, pal().ink, 16.0));
    if !artist.is_empty() {
        info.push(paragraph(artist, pal().ink_2, 13.0));
    }
    match visible {
        Some(true) => info.push(status_text(true, "Visible en OBS")),
        Some(false) => info.push(paragraph("Oculto en OBS", pal().ink_3, 12.0)),
        None => {}
    }
    let info_style = Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Length(0.0), height: Dimension::Auto }, ..column(3.0) };
    let track = line(14.0, vec![cover(ui, page), Box::new(RawView::new(info_style).with_children(info))]);
    let show = {
        let (page, server) = (page.clone(), ui.server.clone());
        move || {
            let result = if server.peek() != Some(true) {
                (false, "△ El servidor no está conectado.".to_string())
            } else if page.engine.borrow_mut().show(now_secs()) {
                (true, "○ Mostrando en OBS.".to_string())
            } else {
                (false, "△ No suena nada que se pueda mostrar.".to_string())
            };
            page.status.set(Some(result));
            page.sync();
        }
    };
    let hide = {
        let page = page.clone();
        move || {
            page.engine.borrow_mut().hide(now_secs());
            page.status.set(None);
            page.sync();
        }
    };
    let mut body = vec![track, line(8.0, vec![button("Mostrar ahora", Kind::Primary, show), button("Ocultar", Kind::Normal, hide)])];
    body.extend(page.status.get().map(|(ok, content)| status_text(ok, content)));
    panel("Sonando ahora", body)
}

fn sessions_panel(page: &NowPlayingPage) -> BoxedWidget {
    let engine = page.engine.borrow();
    let chosen = pick_session(&engine.sessions, &engine.settings).map(|s| s.key.clone());
    let mut rows: Vec<BoxedWidget> = engine
        .sessions
        .iter()
        .map(|s| {
            let mark = if chosen.as_deref() == Some(s.key.as_str()) { "○ " } else { "   " };
            let title = if s.title.is_empty() { "sin título" } else { &s.title };
            let artist = if s.artist.is_empty() { String::new() } else { format!(" · {}", s.artist) };
            paragraph(format!("{mark}{} — {title}{artist}  ({})", app_name(&s.app), status_name(&s.status)), pal().ink, 13.0)
        })
        .collect();
    if !engine.enabled() {
        rows = vec![paragraph("La detección está apagada.", pal().ink_2, 13.0)];
    } else if rows.is_empty() {
        rows.push(paragraph("No hay nada reproduciéndose en Windows.", pal().ink_2, 13.0));
    }
    rows.push(note("Es lo mismo que muestra el control de volumen de Windows. Spotify, YouTube en el navegador, YouTube Music y otros reproductores."));
    panel("Detectado en Windows", rows)
}

fn log_panel(page: &NowPlayingPage) -> BoxedWidget {
    let rows = page.log.get().iter().map(|l| log_line(l)).collect();
    let log = page.log.clone();
    let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
    panel_with("Actividad", vec![clear], false, vec![console(rows, &page.log_scroll, Some(150.0))])
}

fn when_panel(page: &NowPlayingPage) -> BoxedWidget {
    let form = &page.form;
    panel(
        "Cuándo aparece",
        vec![
            form.check("Detectar lo que suena y mostrarlo en OBS", "enabled"),
            field("Modo", form.choice("mode", MODES)),
            field("Se ve durante", form.number("seconds", 3, 120, "s")),
            field("Comandos del chat", form.text("commands", "!cancion, !song")),
            field("Cooldown", form.number("cooldown", 0, 600, "s (0 = sin cooldown)")),
            note("Los comandos muestran el overlay en cualquier modo; los mods no tienen cooldown."),
        ],
    )
}

fn source_check(page: &NowPlayingPage, name: &str, key: &'static str) -> BoxedWidget {
    let sources = page.form.values()["sources"].clone();
    let checked = sources[key].as_bool().unwrap_or(true);
    let form = page.form.clone();
    check(name, checked, move || {
        let mut next = sources.clone();
        next[key] = json!(!checked);
        form.set("sources", next);
    })
}

fn sources_panel(page: &NowPlayingPage) -> BoxedWidget {
    let checks = vec![source_check(page, "Spotify", "spotify"), source_check(page, "Navegador", "browser"), source_check(page, "Otros", "other")];
    panel(
        "Qué se muestra",
        vec![
            field("Reproductores", field_line(14.0, checks)),
            page.form.check("Ignorar lo que no tiene artista (directos de Kick o Twitch)", "skip_no_artist"),
            page.form.check("Mostrar el video de VideoShare mientras se reproduce", "videoshare"),
        ],
    )
}

fn look_panel(page: &NowPlayingPage) -> BoxedWidget {
    let form = &page.form;
    panel(
        "Diseño",
        vec![
            field("Estilo", form.choice("style", STYLES)),
            field("Posición", form.select("position", POSITIONS)),
            form.check("Mostrar la portada", "show_cover"),
            form.check("Mostrar la barra de progreso", "show_progress"),
        ],
    )
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.nowplaying else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let _ = ui.clock.get();
    let left = vec![now_panel(ui, page), sessions_panel(page), log_panel(page)];
    let mut right = vec![when_panel(page), sources_panel(page), look_panel(page)];
    if let Ok(settings) = &ui.settings {
        right.push(settings_page::obs_link_panel(settings, "nowplaying"));
    }
    scroll_page(&page.scroll, vec![columns(left, right)])
}

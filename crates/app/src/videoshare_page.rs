//! VideoShare: la cola, la configuración y las canciones pedidas (`app/videoshare_ui.py`, `app/songs_ui.py`).

use crate::kit::*;
use crate::pages::{console, log_line, scroll_page, stack};
use crate::section_form::{field, Choices, SectionForm};
use crate::settings_page::{self, NetCommand};
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::Dimension;
use creamui_core::BoxedWidget;
use creamui_reactive::Signal;
use crate::smooth::SmoothScroll;
use creamui_widgets::{AutoScrollController, TextController};
use hub::config::Config;
use hub::nowplaying::Track;
use hub::summary::{local_time, now_secs};
use hub::videoshare::{default_settings, default_songs, JobResult, Manager};
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const PERMISSIONS: Choices = &[("all", "Todos"), ("subs", "Solo subs, VIPs y mods"), ("mods", "Solo mods")];
const TAGS: Choices = &[("always", "Siempre"), ("start", "Al empezar"), ("never", "Nunca")];
const FITS: Choices = &[("center", "Al centro"), ("left", "Izquierda"), ("right", "Derecha"), ("full", "Con relleno")];
const KINDS: [(&str, &str); 3] = [("short", "Cortos"), ("music", "Música"), ("video", "Videos")];
const MAX_LOG: usize = 300;

/// Lo de cada canal: videos o canciones.
#[derive(Clone)]
struct Channel {
    engine: Rc<RefCell<Manager>>,
    form: SectionForm,
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    selected: Signal<Option<usize>>,
    input: TextController,
    /// Sube cuando cambia la cola, para volver a dibujarla.
    version: Signal<u64>,
}

impl Channel {
    fn new(config: &Arc<Config>, section: &'static str, channel: &'static str, defaults: &Value, mix: Option<Rc<RefCell<Manager>>>) -> Self {
        let engine = Rc::new(RefCell::new(Manager::new(config.section(section, defaults), channel)));
        let shared = engine.clone();
        let form = SectionForm::new(config.clone(), section, defaults, move |values| {
            shared.borrow_mut().settings = values.clone();
            if let Some(video) = &mix {
                video.borrow_mut().mix = Some(values.clone());
            }
        });
        Channel { engine, form, log: Signal::new(Vec::new()), log_scroll: AutoScrollController::new(), selected: Signal::new(None), input: TextController::default(), version: Signal::new(0) }
    }

    fn act(&self, action: impl FnOnce(&mut Manager)) {
        action(&mut self.engine.borrow_mut());
        self.version.update(|v| *v += 1);
    }

    fn sync(&self, net: &UnboundedSender<NetCommand>) {
        let mut engine = self.engine.borrow_mut();
        let (jobs, events, logs) = (engine.take_jobs(), engine.take_events(), engine.take_logs());
        drop(engine);
        for job in jobs {
            let _ = net.send(NetCommand::VideoJob(job));
        }
        if !events.is_empty() {
            self.version.update(|v| *v += 1);
        }
        for (event, data) in events {
            let _ = net.send(NetCommand::OverlayEvent(event, data));
        }
        if !logs.is_empty() {
            let time = local_time(now_secs(), "%H:%M:%S");
            self.log.update(|list| {
                list.extend(logs.iter().map(|l| format!("[{time}] {l}")));
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
            self.version.update(|v| *v += 1);
        }
    }
}

#[derive(Clone)]
pub struct VideoPage {
    video: Channel,
    songs: Channel,
    net: UnboundedSender<NetCommand>,
    tab: Signal<usize>,
    scrolls: [SmoothScroll; 3],
    limit_inputs: Rc<RefCell<HashMap<&'static str, TextController>>>,
}

impl VideoPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let video = Channel::new(&config, "videoshare", "video", &default_settings(), None);
        let songs = Channel::new(&config, "songs", "music", &default_songs(), Some(video.engine.clone()));
        video.engine.borrow_mut().mix = Some(songs.form.peek());
        VideoPage { video, songs, net, tab: Signal::new(0), scrolls: std::array::from_fn(|_| SmoothScroll::default()), limit_inputs: Rc::new(RefCell::new(HashMap::new())) }
    }

    /// Si acepta pedidos por chat.
    pub fn accepting(&self) -> bool {
        self.video.form.values()["enabled"].as_bool().unwrap_or(true)
    }

    pub fn set_accepting(&self, enabled: bool) {
        self.video.form.set("enabled", json!(enabled));
    }

    pub fn skip(&self) {
        self.video.act(|m| m.play_next(hub::summary::now_secs()));
    }

    /// Pausa o reanuda. `None`: no hay nada reproduciéndose.
    pub fn toggle_pause(&self) -> Option<bool> {
        self.video.engine.borrow().current.as_ref()?;
        self.video.act(Manager::toggle_pause);
        Some(self.video.engine.borrow().paused)
    }

    pub fn feed_chat(&self, message: &ChatMessage) {
        let now = now_secs();
        self.video.engine.borrow_mut().handle_chat(message, now);
        self.songs.engine.borrow_mut().handle_chat(message, now);
    }

    pub fn job_done(&self, result: JobResult) {
        let channel = if result.channel() == "music" { &self.songs } else { &self.video };
        channel.engine.borrow_mut().apply(result, now_secs());
    }

    /// El reproductor avisó que terminó un pedido.
    pub fn ended(&self, data: &Value) {
        let now = now_secs();
        self.video.engine.borrow_mut().on_ended(data, now);
        self.songs.engine.borrow_mut().on_ended(data, now);
    }

    pub fn set_connected(&self, connected: bool) {
        self.video.engine.borrow_mut().connected = connected;
        self.songs.engine.borrow_mut().connected = connected;
    }

    pub fn fast_tick(&self) {
        let now = now_secs();
        self.video.engine.borrow_mut().tick(now);
        self.songs.engine.borrow_mut().tick(now);
    }

    pub fn sync(&self) {
        self.video.sync(&self.net);
        self.songs.sync(&self.net);
    }

    /// Lo pedido por el chat que está sonando, para Ahora suena.
    pub fn track(&self) -> Option<Track> {
        let video = self.video.engine.borrow().track("videoshare");
        video.or_else(|| self.songs.engine.borrow().track("songs"))
    }

    pub fn badge(&self) -> (Light, &'static str) {
        if self.video.engine.borrow().enabled() {
            (Light::Ok, "Activo")
        } else {
            (Light::Idle, "Apagado")
        }
    }
}

/// Reproducción, volumen y cola de un canal.
fn queue_body(page: &VideoPage, channel: &Channel, idle: &str, caption_text: &str) -> Vec<BoxedWidget> {
    let _ = channel.version.get();
    let engine = channel.engine.borrow();
    let (current, paused, queue) = (engine.describe_current(), engine.paused, engine.describe_queue());
    drop(engine);
    let playing = current.is_some();
    let mut body = vec![now_playing(caption_text, current.as_deref().unwrap_or(idle), playing)];
    let (next, pause, stop) = (channel.clone(), channel.clone(), channel.clone());
    let net = page.net.clone();
    let mut actions = vec![button("Siguiente", Kind::Primary, move || {
        next.act(|e| e.play_next(now_secs()));
        next.sync(&net);
    })];
    if playing {
        let net = page.net.clone();
        actions.push(button(if paused { "Reanudar" } else { "Pausar" }, Kind::Normal, move || {
            pause.act(Manager::toggle_pause);
            pause.sync(&net);
        }));
    }
    let net = page.net.clone();
    actions.push(button("Detener", Kind::Normal, move || {
        stop.act(Manager::stop);
        stop.sync(&net);
    }));
    body.push(line(8.0, actions));
    let volume = channel.form.values()["volume"].as_i64().unwrap_or(100);
    let (owner, net) = (channel.clone(), page.net.clone());
    let bar = slider(volume as f32 / 100.0, move |v| {
        let next = (v * 100.0).round() as i64;
        if next != owner.form.peek()["volume"].as_i64().unwrap_or(100) {
            owner.form.set("volume", json!(next));
            owner.engine.borrow_mut().set_volume(next);
            owner.sync(&net);
        }
    });
    body.push(field("Volumen", field_line(8.0, vec![bar, name_cell(Box::new(label(format!("{volume}%"), pal().ink_2, 13.0)), 40.0)])));
    let selected = channel.selected.get().filter(|i| *i < queue.len());
    if queue.is_empty() {
        body.push(paragraph("La cola está vacía.", pal().ink_2, 13.0));
    }
    body.extend(queue.iter().enumerate().map(|(i, text)| {
        let pick = channel.selected.clone();
        list_row(selected == Some(i), move || pick.set(Some(i)), vec![Box::new(label(format!("{}. {text}", i + 1), pal().ink, 13.0))])
    }));
    let mut tools = Vec::new();
    if let Some(index) = selected {
        let shift = |text: &str, delta: i64| {
            let owner = channel.clone();
            small_button(text, Kind::Ghost, move || {
                let mut target = index;
                owner.act(|e| target = e.shift(index, delta));
                owner.selected.set(Some(target));
            })
        };
        tools.push(shift("Subir", -1));
        tools.push(shift("Bajar", 1));
        let owner = channel.clone();
        tools.push(small_button("Quitar", Kind::Danger, move || {
            owner.act(|e| e.remove(index));
            owner.selected.set(None);
        }));
    }
    let owner = channel.clone();
    tools.push(small_button("Vaciar cola", Kind::Danger, move || owner.act(Manager::clear)));
    body.push(line(8.0, tools));
    body
}

fn log_panel(channel: &Channel) -> BoxedWidget {
    let rows = channel.log.get().iter().map(|l| log_line(l)).collect();
    let log = channel.log.clone();
    let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
    panel_with("Actividad", vec![clear], false, vec![console(rows, &channel.log_scroll, Some(150.0))])
}

fn dash(ui: &Ui, page: &VideoPage) -> BoxedWidget {
    let mut body = queue_body(page, &page.video, "Nada en reproducción", "Reproduciendo");
    body.insert(2, note("Solo YouTube; el volumen de TikTok se maneja desde OBS."));
    let (owner, net) = (page.video.clone(), page.net.clone());
    let add = panel(
        "Agregar un video",
        vec![
            line(
                8.0,
                vec![
                    text_field(&page.video.input, "Link de YouTube o TikTok", Dimension::Percent(1.0)),
                    button("Agregar", Kind::Normal, move || {
                        let url = owner.input.value().trim().to_string();
                        if !url.is_empty() && owner.engine.borrow_mut().add_url(&url, "streamer", true) {
                            owner.input.set_value(String::new());
                        }
                        owner.sync(&net);
                    }),
                ],
            ),
            note("Pasa los mismos filtros de duración, sin límite de cola."),
        ],
    );
    let mut right = Vec::new();
    if let Ok(settings) = &ui.settings {
        right.push(settings_page::obs_link_panel(settings, "videoshare"));
    }
    right.push(log_panel(&page.video));
    scroll_page(&page.scrolls[0], vec![columns(vec![panel("Cola de reproducción", body), add], right)])
}

fn limit_row(page: &VideoPage, kind: &'static str, name: &'static str) -> BoxedWidget {
    let form = &page.video.form;
    let values = form.values();
    let allowed = values["allowed_kinds"][kind].as_bool().unwrap_or(true);
    let rule = values["limits"][kind].clone();
    let limited = rule["mode"] == "limit";
    let toggle = {
        let form = form.clone();
        check_box(allowed, move || form.set_in("allowed_kinds", kind, json!(!allowed)))
    };
    let mode = {
        let (form, rule) = (form.clone(), rule.clone());
        segmented(&["Entero", "Recortado"], usize::from(limited), move |i| {
            let mut next = rule.clone();
            next["mode"] = json!(if i == 1 { "limit" } else { "full" });
            form.set_in("limits", kind, next);
        })
    };
    let input = page.limit_inputs.borrow_mut().entry(kind).or_insert_with(|| TextController::new(rule["seconds"].as_i64().unwrap_or(60).to_string())).clone();
    let seconds = {
        let (form, value) = (form.clone(), input.clone());
        commit_field(&input, "", Dimension::Length(70.0), move || {
            let mut next = form.peek()["limits"][kind].clone();
            let saved = next["seconds"].as_i64().unwrap_or(60);
            let amount = value.value().trim().parse::<i64>().map_or(saved, |n| n.clamp(5, 3600));
            value.set_value(amount.to_string());
            if amount != saved {
                next["seconds"] = json!(amount);
                form.set_in("limits", kind, next);
            }
        })
    };
    line(10.0, vec![toggle, name_cell(Box::new(label(name, pal().ink, 13.0)), 70.0), mode, seconds, Box::new(label("s", pal().ink_3, 12.0))])
}

fn config(page: &VideoPage) -> BoxedWidget {
    let form = &page.video.form;
    let requests = panel(
        "Pedidos",
        vec![
            form.check("Aceptar pedidos de videos por chat", "enabled"),
            field("Comando", form.text("command", "!play")),
            field("Quién puede pedir", form.select("permission", PERMISSIONS)),
            field("Plataformas", field_line(18.0, vec![form.check("YouTube", "youtube"), form.check("TikTok", "tiktok")])),
            field("Por usuario", form.number("max_per_user", 1, 20, "en cola")),
            field("Cola máxima", form.number("max_queue", 1, 200, "videos")),
            field("Cooldown por usuario", form.number("user_cooldown", 0, 3600, "s (0 = sin cooldown)")),
            form.check("Reproducción automática", "autoplay"),
            field("Pausa entre videos", form.number("gap", 0, 60, "s (0 = sin pausa)")),
        ],
    );
    let moderation = panel(
        "Saltar y moderación",
        vec![
            field("Comando para saltar", form.text("skip_command", "vacío = desactivado")),
            field("Votos para saltar", form.number("skip_votes", 0, 100, "votos (0 = solo mods)")),
            form.check("El que pidió el video puede saltarlo", "requester_can_skip"),
            field("Usuarios bloqueados", form.list("blocked_users", "separados por coma")),
            field("Palabras bloqueadas", form.list("blocked_words", "separados por coma")),
            note("Las palabras bloqueadas se buscan en el título y el canal del video."),
        ],
    );
    let mut limits: Vec<BoxedWidget> = KINDS.iter().map(|(kind, name)| limit_row(page, kind, name)).collect();
    limits.extend([
        note("La casilla acepta o rechaza cada tipo. Cortos: Shorts y TikTok. Música: la categoría Música de YouTube."),
        field("Duración máxima", form.number("max_length", 0, 600, "min (0 = sin límite)")),
        note("Para los tipos que se reproducen enteros: lo que dure más se rechaza."),
        form.check("Respetar el minuto de inicio del link (?t=)", "respect_start"),
        form.check("Aceptar directos (no terminan solos)", "allow_live"),
        form.check("Bajar el volumen al final de los videos recortados", "fade_out"),
    ]);
    let screen = panel(
        "En pantalla",
        vec![
            field("TikTok y Shorts", form.choice("vertical_fit", FITS)),
            note("Sale solo el video, con su forma, y se ve el stream a los costados. «Con relleno» ocupa toda la pantalla y rellena los costados."),
            field("Rótulo «pedido por»", form.choice("tag_mode", TAGS)),
            field("Mostrar durante", form.number("tag_seconds", 2, 120, "s")),
            form.check("Mostrar el título del video en el rótulo", "show_title"),
            note("El volumen y la pausa están en el Panel."),
        ],
    );
    scroll_page(&page.scrolls[1], vec![columns(vec![requests, moderation], vec![panel("Duración", limits), screen])])
}

fn songs(page: &VideoPage) -> BoxedWidget {
    let channel = &page.songs;
    let form = &channel.form;
    let mut body = vec![form.check("Aceptar pedidos de canciones por chat", "enabled")];
    body.extend(queue_body(page, channel, "Ninguna canción", "Suena"));
    body.push(note("Suenan en la misma fuente de navegador de VideoShare, sin mostrar el video. Si el chat pide un video, la canción se pausa y después sigue."));
    let (owner, net) = (channel.clone(), page.net.clone());
    let add = panel(
        "Agregar una canción",
        vec![line(
            8.0,
            vec![
                text_field(&channel.input, "Nombre de la canción o link de YouTube", Dimension::Percent(1.0)),
                button("Agregar", Kind::Normal, move || {
                    let text = owner.input.value().trim().to_string();
                    if !text.is_empty() && owner.engine.borrow_mut().add_request(&text, "streamer", true) {
                        owner.input.set_value(String::new());
                    }
                    owner.sync(&net);
                }),
            ],
        )],
    );
    let requests = panel(
        "Pedidos",
        vec![
            field("Comando", form.text("command", "!sr")),
            form.check("Se puede pedir por el nombre, sin link", "search"),
            field("Quién puede pedir", form.select("permission", PERMISSIONS)),
            field("Por usuario", form.number("max_per_user", 1, 20, "en cola")),
            field("Cola máxima", form.number("max_queue", 1, 200, "canciones")),
            field("Cooldown por usuario", form.number("user_cooldown", 0, 3600, "s (0 = sin cooldown)")),
            field("Duración máxima", form.number("max_length", 0, 180, "min (0 = sin límite)")),
            form.check("Aceptar solo música", "only_music"),
            note("«Solo música» rechaza lo que YouTube no tenga en su categoría Música."),
            field("Comando para saltar", form.text("skip_command", "vacío = desactivado")),
            field("Votos para saltar", form.number("skip_votes", 0, 100, "votos (0 = solo mods)")),
            field("Usuarios bloqueados", form.list("blocked_users", "separados por coma")),
            field("Palabras bloqueadas", form.list("blocked_words", "separados por coma")),
        ],
    );
    let screen = panel("Rótulo en pantalla", vec![field("Mostrar", form.choice("tag_mode", TAGS)), field("Durante", form.number("tag_seconds", 2, 120, "s"))]);
    let mix = panel(
        "Con videos de VideoShare",
        vec![
            form.check("La música sigue sonando mientras hay un video", "overlap"),
            field("Volumen de la música con video", form.number("duck", 0, 100, "%")),
            note("Con la casilla apagada, la música se pausa mientras dura el video. El cambio se aplica al empezar el próximo pedido."),
        ],
    );
    scroll_page(&page.scrolls[2], vec![columns(vec![panel("Canciones pedidas", body), add, log_panel(channel)], vec![requests, screen, mix])])
}

/// Lo mismo que se ve en OBS, sin sonido.
fn player(ui: &Ui) -> BoxedWidget {
    let url = ui.settings.as_ref().map(|form| form.overlay_url("videoshare")).unwrap_or_default();
    use creamui_core::layout::{Size as LayoutSize, Style};
    let style = pad(
        Style { flex_grow: 1.0, flex_shrink: 1.0, size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Length(0.0) }, ..creamui_widgets::layout::column(8.0) },
        14.0,
        PAGE_MARGIN,
        14.0,
        PAGE_MARGIN,
    );
    Box::new(creamui_widgets::RawView::new(style).child(note("Vista previa sin sonido de lo que se ve en OBS.")).child(ui.web.slot(format!("{url}?preview=1"))))
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.videoshare else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let tab = page.tab.clone();
    let tabs = index_tabs(&["Panel", "Configuración", "Canciones", "Reproductor"], page.tab.get(), move |i| tab.set(i));
    let body = match page.tab.get() {
        0 => dash(ui, page),
        1 => config(page),
        2 => songs(page),
        _ => player(ui),
    };
    stack(vec![tabs, body])
}

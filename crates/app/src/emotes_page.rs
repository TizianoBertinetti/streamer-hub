//! Emotes: efectos en pantalla (combos y lluvia) y biblioteca de 7TV (`app/emotes_ui.py`).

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
use hub::emotes::{default_settings, kind_name, parse_7tv_link, EmoteLibrary, EmoteTracker, Source, SourceResult, CACHE_FILE};
use hub::summary::{local_time, now_secs};
use hub::ChatMessage;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const POSITIONS: Choices = &[
    ("bottom-left", "Abajo a la izquierda"),
    ("bottom-right", "Abajo a la derecha"),
    ("top-left", "Arriba a la izquierda"),
    ("top-right", "Arriba a la derecha"),
    ("top", "Arriba al centro"),
    ("bottom", "Abajo al centro"),
    ("center", "Centro"),
];
const LOOKS: Choices = &[("card", "Ficha"), ("minimal", "Mínimo")];
const MOTIONS: Choices = &[("fall", "Cae"), ("rise", "Sube")];
const PLATFORMS: [(&str, &str); 4] = [("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube")];
const MAX_LOG: usize = 300;
/// Nombres dibujados a la vez en la biblioteca (el resto aparece al buscar).
const MAX_GRID: usize = 200;
const GRID_COLUMNS: usize = 4;

type Status = Signal<Option<(bool, String)>>;

#[derive(Clone)]
pub struct EmotesPage {
    pub library: Rc<RefCell<EmoteLibrary>>,
    pub tracker: Rc<RefCell<EmoteTracker>>,
    form: SectionForm,
    net: UnboundedSender<NetCommand>,
    tab: Signal<usize>,
    scrolls: [SmoothScroll; 2],
    log: Signal<Vec<String>>,
    log_scroll: AutoScrollController,
    blocked: TextController,
    link: TextController,
    search: TextController,
    query: Signal<String>,
    test_status: Status,
    add_status: Status,
    /// Sube cuando cambia la biblioteca, para volver a dibujarla.
    version: Signal<u64>,
}

impl EmotesPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let defaults = default_settings();
        let settings = config.section("emotes", &defaults);
        let blocked: Vec<String> = settings["blocked"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        let legacy = config.backend_dir.parent().map(|dir| dir.join(CACHE_FILE));
        let library = Rc::new(RefCell::new(EmoteLibrary::new(Some(config.store.dir().join(CACHE_FILE)), legacy.as_deref())));
        let tracker = Rc::new(RefCell::new(EmoteTracker::new(settings)));
        let shared = tracker.clone();
        let form = SectionForm::new(config, "emotes", &defaults, move |values| shared.borrow_mut().settings = values.clone());
        let page = EmotesPage {
            library,
            tracker,
            form,
            net,
            tab: Signal::new(0),
            scrolls: std::array::from_fn(|_| SmoothScroll::default()),
            log: Signal::new(Vec::new()),
            log_scroll: AutoScrollController::new(),
            blocked: TextController::new(blocked.join(", ")),
            link: TextController::default(),
            search: TextController::default(),
            query: Signal::new(String::new()),
            test_status: Signal::new(None),
            add_status: Signal::new(None),
            version: Signal::new(0),
        };
        page.refresh();
        page
    }

    /// Vuelve a pedir todas las fuentes activas a 7TV.
    pub fn refresh(&self) {
        let (generation, jobs): (u64, Vec<Source>) = self.library.borrow_mut().begin(&self.form.peek());
        let _ = self.net.send(NetCommand::LoadEmotes(generation, jobs));
    }

    /// Respondió 7TV.
    pub fn loaded(&self, generation: u64, results: Vec<SourceResult>) {
        let values = self.form.peek();
        let Some(sources) = self.library.borrow_mut().finish(generation, results, &values) else { return };
        if sources != values["sources"] {
            self.form.set("sources", sources);
        }
        let _ = self.net.send(NetCommand::OverlayEvent("emotes_updated", Value::Null));
        let library = self.library.borrow();
        let errors = library.status.values().filter(|s| s["error"].as_str().is_some_and(|e| !e.is_empty())).count();
        let total = library.emotes.len();
        drop(library);
        self.add_status.set(Some(if errors > 0 { (false, format!("△ {total} emotes; {errors} fuente(s) con error.")) } else { (true, format!("○ {total} emotes cargados.")) }));
        self.version.update(|v| *v += 1);
    }

    /// Los emotes para el tragamonedas del casino: (nombre, url).
    pub fn pool(&self) -> Vec<(String, String)> {
        self.library.borrow().emotes.iter().filter_map(|(name, info)| Some((name.clone(), info["url"].as_str()?.to_string()))).collect()
    }

    pub fn feed_chat(&self, message: &ChatMessage) {
        self.tracker.borrow_mut().handle_chat(message, &self.library.borrow().emotes, now_secs());
    }

    pub fn fast_tick(&self) {
        self.tracker.borrow_mut().tick(now_secs());
    }

    /// Después de cada lote de eventos: efectos al overlay y registro.
    pub fn sync(&self) {
        let mut tracker = self.tracker.borrow_mut();
        let events = tracker.take_events();
        let mut logs = tracker.take_logs();
        drop(tracker);
        logs.extend(self.library.borrow_mut().take_logs());
        for (event, data) in events {
            let _ = self.net.send(NetCommand::OverlayEvent(event, data));
        }
        if !logs.is_empty() {
            let time = local_time(now_secs(), "%H:%M:%S");
            self.log.update(|list| {
                list.extend(logs.iter().map(|l| format!("[{time}] {l}")));
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
    }

    /// La imagen de un emote de 7TV, si existe uno con ese nombre.
    pub fn url_of(&self, name: &str) -> Option<String> {
        self.library.borrow().emotes.get(name)?["url"].as_str().map(str::to_string)
    }

    pub fn badge(&self) -> (Light, &'static str) {
        if self.tracker.borrow().enabled() {
            (Light::Ok, "Activo")
        } else {
            (Light::Idle, "Apagado")
        }
    }

    fn test(&self, ui: &Ui, rain: bool) -> impl Fn() + 'static {
        let (page, server) = (self.clone(), ui.server.clone());
        move || {
            let result = if server.peek() != Some(true) {
                (false, "△ El servidor no está conectado.")
            } else {
                let library = page.library.borrow();
                let mut tracker = page.tracker.borrow_mut();
                let sent = if rain { tracker.test_rain(&library.emotes) } else { tracker.test_combo(&library.emotes, now_secs()) };
                if sent { (true, "○ Enviado al overlay.") } else { (false, "△ No hay emotes cargados para probar.") }
            };
            page.test_status.set(Some((result.0, result.1.to_string())));
            page.sync();
        }
    }

    fn add_link(&self) {
        let Some((kind, id)) = parse_7tv_link(&self.link.value()) else {
            self.add_status.set(Some((false, "△ No es un link de 7TV (de un set, un usuario o un emote).".to_string())));
            return;
        };
        let mut sources = self.form.peek()["sources"].as_array().cloned().unwrap_or_default();
        if sources.iter().any(|s| s["kind"] == kind && s["id"] == id.as_str()) {
            self.add_status.set(Some((false, "△ Ese link ya está cargado.".to_string())));
            return;
        }
        sources.push(json!({ "kind": kind, "id": id, "label": "", "enabled": true }));
        self.form.set("sources", json!(sources));
        self.link.set_value(String::new());
        self.add_status.set(Some((true, "Cargando desde 7TV…".to_string())));
        self.refresh();
    }
}

fn effects(ui: &Ui, page: &EmotesPage) -> BoxedWidget {
    let _ = ui.clock.get();
    let form = &page.form;
    let checks = PLATFORMS.iter().map(|(key, name)| form.check_in(name, "platforms", key)).collect();
    let blocked = {
        let (form, input) = (form.clone(), page.blocked.clone());
        commit_field(&page.blocked, "separados por coma", Dimension::Percent(1.0), move || {
            let names: Vec<String> = input.value().split(',').map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect();
            form.set("blocked", json!(names));
        })
    };
    let mut general = vec![
        form.check("Mostrar combos y lluvia de emotes en OBS", "enabled"),
        field("Plataformas", field_line(14.0, checks)),
        form.check("Contar también los emotes de Kick, Twitch y YouTube", "native"),
        field("Emotes ignorados", blocked),
        line(8.0, vec![button("Probar combo", Kind::Normal, page.test(ui, false)), button("Probar lluvia", Kind::Normal, page.test(ui, true))]),
    ];
    general.extend(page.test_status.get().map(|(ok, content)| status_text(ok, content)));
    let combo = panel(
        "Combos",
        vec![
            form.check("Mostrar combos", "combo_enabled"),
            field("Aparece desde", form.number("combo_min", 2, 100, "usuarios")),
            field("Se corta tras", form.number("combo_timeout", 2, 60, "s sin el emote")),
            form.check("Cada usuario suma una sola vez por combo", "combo_one_per_user"),
            field("Posición", form.select("combo_position", POSITIONS)),
            field("Estilo", form.choice("combo_style", LOOKS)),
            note("Un combo es el mismo emote usado por varios usuarios seguidos; en pantalla se ve el emote con la cuenta (×12)."),
        ],
    );
    let rain = panel(
        "Lluvia de emotes",
        vec![
            form.check("Hacer llover un emote cuando se usa mucho", "rain_enabled"),
            field("Cuando lo usan", form.number("rain_threshold", 2, 200, "usuarios")),
            field("En", form.number("rain_window", 3, 120, "segundos")),
            field("Cantidad", form.number("rain_amount", 5, 150, "emotes")),
            field("Repetir el mismo tras", form.number("rain_cooldown", 0, 600, "s (0 = sin espera)")),
            field("Movimiento", form.choice("rain_style", MOTIONS)),
        ],
    );
    let top = page.tracker.borrow().top(10);
    let mut used: Vec<BoxedWidget> = top.iter().enumerate().map(|(i, (name, count))| paragraph(format!("{}.  {name}  ×{count}", i + 1), pal().ink, 13.0)).collect();
    if used.is_empty() {
        used.push(paragraph("Todavía no se usaron emotes.", pal().ink_2, 13.0));
    }
    used.push(note("Cuenta desde que se abrió la app."));
    let reset = {
        let page = page.clone();
        small_button("Reiniciar", Kind::Ghost, move || page.tracker.borrow_mut().reset_stats())
    };
    let log = page.log.clone();
    let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
    let rows = page.log.get().iter().map(|l| log_line(l)).collect();
    let mut right = Vec::new();
    if let Ok(settings) = &ui.settings {
        right.push(settings_page::obs_link_panel(settings, "emotes"));
    }
    right.push(panel_with("Más usados", vec![reset], false, used));
    right.push(panel_with("Actividad", vec![clear], false, vec![console(rows, &page.log_scroll, Some(150.0))]));
    scroll_page(&page.scrolls[0], vec![columns(vec![panel("Efectos en pantalla", general), combo, rain], right)])
}

fn sources_panel(page: &EmotesPage) -> BoxedWidget {
    let sources = page.form.values()["sources"].as_array().cloned().unwrap_or_default();
    let library = page.library.borrow();
    let mut body: Vec<BoxedWidget> = sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            let enabled = source["enabled"].as_bool().unwrap_or(true);
            let key = format!("{}:{}", source["kind"].as_str().unwrap_or(""), source["id"].as_str().unwrap_or(""));
            let status = library.status.get(&key).cloned().unwrap_or(Value::Null);
            let count = if status["error"].as_str().is_some_and(|e| !e.is_empty()) {
                "Error".to_string()
            } else if !enabled {
                "—".to_string()
            } else {
                status["count"].as_u64().map_or("…".to_string(), |n| n.to_string())
            };
            let name = source["label"].as_str().filter(|l| !l.is_empty()).or(source["id"].as_str()).unwrap_or("").to_string();
            let toggle = {
                let (page, list) = (page.clone(), sources.clone());
                move || {
                    let mut next = list.clone();
                    next[index]["enabled"] = json!(!enabled);
                    page.form.set("sources", json!(next));
                    page.refresh();
                }
            };
            let remove = {
                let (page, list) = (page.clone(), sources.clone());
                move || {
                    let mut next = list.clone();
                    next.remove(index);
                    page.form.set("sources", json!(next));
                    page.refresh();
                }
            };
            line(
                8.0,
                vec![
                    check_box(enabled, toggle),
                    name_cell(Box::new(label(kind_name(source["kind"].as_str().unwrap_or("")), pal().ink_2, 12.0)), 54.0),
                    Box::new(label(name, pal().ink, 13.0)),
                    spacer(),
                    Box::new(label(count, pal().ink_2, 12.0)),
                    small_button("Quitar", Kind::Danger, remove),
                ],
            )
        })
        .collect();
    drop(library);
    if body.is_empty() {
        body.push(paragraph("Todavía no cargaste ningún link.", pal().ink_2, 13.0));
    }
    body.push(note("Si dos fuentes tienen un emote con el mismo nombre, gana la de más abajo."));
    panel("Fuentes", body)
}

fn grid_panel(page: &EmotesPage, images: &crate::images::Images) -> BoxedWidget {
    let query = page.query.get().to_lowercase();
    let library = page.library.borrow();
    let mut names: Vec<&String> = library.emotes.keys().filter(|n| query.is_empty() || n.to_lowercase().contains(&query)).collect();
    names.sort_by_key(|n| n.to_lowercase());
    let total = names.len();
    let shown = total.min(MAX_GRID);
    let count = if shown == total { format!("{total} emotes") } else { format!("{shown} de {total} (buscá para ver más)") };
    let search = {
        let (input, query) = (page.search.clone(), page.query.clone());
        commit_field(&page.search, "Buscar emote…", Dimension::Percent(1.0), move || query.set(input.value().trim().to_string()))
    };
    let mut body = vec![line(8.0, vec![search, Box::new(label(count, pal().ink_3, 12.0))])];
    body.extend(names[..shown].chunks(GRID_COLUMNS).map(|chunk| {
        let cells = chunk.iter().map(|name| {
            let image = library.emotes[name.as_str()]["url"].as_str().and_then(|url| images.url(url));
            let mut parts: Vec<BoxedWidget> = image.map(|data| crate::images::picture(data, 24.0, 24.0, creamui_image::ImageFit::Contain)).into_iter().collect();
            parts.push(Box::new(label(name.as_str(), pal().ink, 12.0)));
            name_cell(line(6.0, parts), 120.0)
        });
        line(8.0, cells.collect())
    }));
    panel("Biblioteca", body)
}

fn library_tab(ui: &Ui, page: &EmotesPage) -> BoxedWidget {
    let _ = page.version.get();
    let add_link = page.clone();
    let mut add = vec![line(
        8.0,
        vec![
            text_field(&page.link, "https://7tv.app/emote-sets/…  ·  /users/…  ·  /emotes/…", Dimension::Percent(1.0)),
            button("Agregar", Kind::Primary, move || add_link.add_link()),
        ],
    )];
    add.extend(page.add_status.get().map(|(ok, content)| status_text(ok, content)));
    add.push(note("Sirve el link de un set de emotes, de un usuario (carga su set activo) o de un emote suelto. Los emotes se ven en el MultiChat y en los efectos."));
    let include = page.form.values()["include_global"].as_bool().unwrap_or(false);
    let toggle = page.clone();
    add.push(check("Incluir los emotes globales de 7TV", include, move || {
        toggle.form.set("include_global", json!(!include));
        toggle.refresh();
    }));
    let refresh = page.clone();
    let update = small_button("Actualizar todo", Kind::Ghost, move || refresh.refresh());
    let left = vec![panel_with("Cargar desde 7TV", vec![update], false, add), sources_panel(page)];
    scroll_page(&page.scrolls[1], vec![columns(left, vec![grid_panel(page, &ui.images)])])
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.emotes else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let tab = page.tab.clone();
    let tabs = index_tabs(&["Panel", "Emotes 7TV"], page.tab.get(), move |i| tab.set(i));
    let body = if page.tab.get() == 0 { effects(ui, page) } else { library_tab(ui, page) };
    stack(vec![tabs, body])
}

//! Alertas: ajustes del overlay, alertas de prueba y cómo se ve cada tipo de evento (`app/alerts_ui.py`).
//! Los campos de texto se guardan al salir de ellos o con Enter; el overlay los recibe en el momento.

use crate::kit::*;
use crate::pages::{console, log_line, scroll_page, stack};
use crate::settings_page::{self, NetCommand};
use crate::theme::*;
use crate::tour::{self, Target};
use crate::Ui;
use creamui_core::layout::Dimension;
use creamui_core::BoxedWidget;
use creamui_reactive::Signal;
use crate::smooth::SmoothScroll;
use creamui_widgets::{AutoScrollController, SelectController, TextController};
use hub::alert_sources::{SourceEvent, SourceOrder, SOURCES};
use hub::alerts::{clean_alert_setting, clean_alert_type, sample_event};
use hub::config::Config;
use serde_json::{json, Value};
use crate::mailbox::Mailbox;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const LABEL_WIDTH: f32 = 150.0;
/// Tipo, nombre, sello y color por defecto (los de `public_alerts/script.js`).
const TYPES: [(&str, &str, &str, &str); 8] = [
    ("follow", "Follow", "F", "ai"),
    ("sub", "Suscripción", "S", "shu"),
    ("resub", "Resub", "R", "beni"),
    ("gift", "Regalo", "G", "kin"),
    ("bits", "Bits", "B", "tokiwa"),
    ("donation", "Donación (Super Chat)", "D", "murasaki"),
    ("raid", "Raid", "A", "shu"),
    ("other", "Otros / canjes", "i", "sumi"),
];
const COLORS: [(&str, &str); 7] = [
    ("shu", "Bermellón"),
    ("beni", "Carmín"),
    ("ai", "Índigo"),
    ("tokiwa", "Verde pino"),
    ("kin", "Oro"),
    ("murasaki", "Violeta"),
    ("sumi", "Tinta"),
];
const PLATFORMS: [(&str, &str); 4] = [("twitch", "Twitch"), ("tiktok", "TikTok"), ("kick", "Kick"), ("youtube", "YouTube")];
const POSITIONS: [(&str, &str); 3] = [("top", "Arriba"), ("center", "Centro"), ("bottom", "Abajo")];
const STYLES: [(&str, &str); 2] = [("washi", "Papel"), ("urushi", "Laca")];
const ANIMATIONS: [(&str, &str); 3] = [("stamp", "Sellado"), ("fade", "Aparece"), ("slide", "De costado")];
const WITH_MINIMUM: [&str; 3] = ["gift", "bits", "donation"];

fn names(options: &[(&str, &str)]) -> Vec<String> {
    options.iter().map(|(_, name)| name.to_string()).collect()
}

fn index_of(options: &[(&str, &str)], key: &str) -> usize {
    options.iter().position(|(k, _)| *k == key).unwrap_or(0)
}

fn number_text(value: &Value) -> String {
    value.as_i64().map_or_else(String::new, |n| n.to_string())
}

#[derive(Clone)]
pub struct AlertsForm {
    config: Arc<Config>,
    net: UnboundedSender<NetCommand>,
    settings: Signal<Value>,
    status: Signal<Option<String>>,
    tab: Signal<usize>,
    scroll: SmoothScroll,
    custom_scroll: SmoothScroll,
    duration: TextController,
    scale: TextController,
    signature: TextController,
    position: SelectController,
    test_kind: SelectController,
    test_platform: SelectController,
    test_user: TextController,
    test_amount: TextController,
    test_message: TextController,
    kind: Signal<usize>,
    seal: TextController,
    color: SelectController,
    text: TextController,
    image: TextController,
    kind_duration: TextController,
    minimum: TextController,
    sources: Signal<std::collections::BTreeMap<&'static str, (&'static str, String, bool)>>,
    tokens: [TextController; 2],
    donations: Signal<Vec<String>>,
    donations_scroll: AutoScrollController,
    import_scroll: SmoothScroll,
    media_pick: Mailbox<(Media, PathBuf)>,
}

/// Qué archivo se está eligiendo.
#[derive(Clone, Copy)]
enum Media {
    GeneralSound,
    Sound(&'static str),
    Image(&'static str),
}

const SOUND_EXT: [&str; 3] = ["wav", "mp3", "ogg"];
const IMAGE_EXT: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
const MAX_FILE_MB: u64 = 15;
const WHERE: [&str; 2] = [
    "En streamlabs.com: Ajustes → Ajustes de API → API Tokens → «Your Socket API Token».",
    "En streamelements.com: tu cuenta (arriba a la derecha) → Canales → Mostrar secretos → «JWT Token».",
];

impl AlertsForm {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let settings = config.alerts_config();
        let form = AlertsForm {
            duration: TextController::new(number_text(&settings["duration"])),
            scale: TextController::new(settings["scale"].as_i64().unwrap_or(100).to_string()),
            signature: TextController::new(settings["signature"].as_str().unwrap_or("")),
            position: SelectController::new(index_of(&POSITIONS, settings["position"].as_str().unwrap_or("top"))),
            test_kind: SelectController::new(1),
            test_platform: SelectController::new(0),
            test_user: TextController::new("ViewerEstrella"),
            test_amount: TextController::new("5"),
            test_message: TextController::default(),
            kind: Signal::new(1),
            seal: TextController::default(),
            color: SelectController::new(0),
            text: TextController::default(),
            image: TextController::default(),
            kind_duration: TextController::default(),
            minimum: TextController::default(),
            sources: Signal::new(Default::default()),
            tokens: [TextController::default(), TextController::default()],
            donations: Signal::new(Vec::new()),
            donations_scroll: AutoScrollController::new(),
            import_scroll: SmoothScroll::default(),
            media_pick: Mailbox::default(),
            status: Signal::new(None),
            tab: Signal::new(0),
            scroll: SmoothScroll::default(),
            custom_scroll: SmoothScroll::default(),
            settings: Signal::new(settings),
            config,
            net,
        };
        form.load_kind(1);
        form
    }

    /// Novedades de Streamlabs y StreamElements.
    pub fn on_source(&self, event: SourceEvent) {
        match event {
            SourceEvent::Status(source, state, text, saved) => self.sources.update(|all| {
                all.insert(source, (state, text, saved));
            }),
            SourceEvent::Donation(item) => {
                let name = SOURCES.iter().find(|(key, _)| *key == item.source).map_or(item.source, |(_, name)| name);
                let extra = if item.message.is_empty() { String::new() } else { format!(" — {}", item.message) };
                let line = format!("○ {}  {name}: {} donó {}{extra}", hub::summary::local_time(hub::summary::now_secs(), "%H:%M"), item.username, item.amount_text);
                self.donations.update(|list| {
                    list.push(line);
                    let extra = list.len().saturating_sub(100);
                    list.drain(..extra);
                });
            }
        }
    }

    /// Un sonido o una imagen elegidos en el diálogo de archivos.
    pub fn sync(&self) {
        let picked = self.media_pick.take();
        let Some((media, path)) = picked else { return };
        let folder = hub::alerts::custom_dir(self.config.store.dir());
        let (prefix, allowed) = match media {
            Media::GeneralSound => ("sonido".to_string(), &SOUND_EXT[..]),
            Media::Sound(kind) => (format!("sonido_{kind}"), &SOUND_EXT[..]),
            Media::Image(kind) => (format!("imagen_{kind}"), &IMAGE_EXT[..]),
        };
        match hub::chat_style::copy_custom(&path, &folder, &prefix, allowed, MAX_FILE_MB) {
            Ok(file) => match media {
                Media::GeneralSound => self.save("sound_file", json!(file)),
                Media::Sound(kind) => self.saved(self.config.set_alert_type("sounds", kind, json!(file))),
                Media::Image(kind) => {
                    self.saved(self.config.set_alert_type("images", kind, json!(file)));
                    self.load_kind(self.kind.peek());
                }
            },
            Err(e) => self.status.set(Some(format!("× {e}"))),
        }
    }

    fn pick_media(&self, media: Media) {
        let mail = self.media_pick.clone();
        std::thread::spawn(move || {
            let (title, name, allowed) = match media {
                Media::Image(_) => ("Elegir imagen o GIF", "Imágenes", &IMAGE_EXT[..]),
                _ => ("Elegir sonido", "Sonidos", &SOUND_EXT[..]),
            };
            if let Some(path) = rfd::FileDialog::new().set_title(title).add_filter(name, allowed).pick_file() {
                mail.put((media, path));
            }
        });
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.save("enabled", json!(enabled));
    }

    pub fn enabled(&self) -> bool {
        self.settings.get()["enabled"].as_bool().unwrap_or(true)
    }

    fn saved(&self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.settings.set(self.config.alerts_config());
                self.status.set(None);
                let _ = self.net.send(NetCommand::AlertsChanged);
            }
            Err(e) => self.status.set(Some(format!("× {e}"))),
        }
    }

    fn save(&self, key: &str, value: Value) {
        self.saved(self.config.set_alert(key, value));
    }

    fn save_kind(&self, group: &str, value: Value) {
        let kind = TYPES[self.kind.peek()].0;
        self.saved(self.config.set_alert_type(group, kind, value));
    }

    /// Carga en el editor lo guardado para ese tipo de evento.
    fn load_kind(&self, index: usize) {
        let (kind, _, seal, color) = TYPES[index];
        let settings = self.config.alerts_config();
        let text = |group: &str| settings[group][kind].as_str().unwrap_or("").to_string();
        let saved_seal = text("seals");
        self.seal.set_value(if saved_seal.is_empty() { seal.to_string() } else { saved_seal });
        let saved_color = text("colors");
        self.color.select(index_of(&COLORS, if saved_color.is_empty() { color } else { &saved_color }));
        self.text.set_value(text("texts"));
        self.image.set_value(text("images"));
        self.kind_duration.set_value(settings["durations"][kind].as_i64().unwrap_or(0).to_string());
        self.minimum.set_value(settings["mins"][kind].as_i64().unwrap_or(1).to_string());
        self.kind.set(index);
    }

    fn send_test(&self, kind: usize) {
        let platform = PLATFORMS[self.test_platform.peek_selected()].0;
        let amount = self.test_amount.value().trim().parse::<u32>().unwrap_or(5).clamp(1, 10_000);
        let event = sample_event(TYPES[kind].0, platform, &self.test_user.value(), amount, &self.test_message.value());
        let _ = self.net.send(NetCommand::TestAlert(event));
    }
}

fn row(name: &str, field: BoxedWidget) -> BoxedWidget {
    form_row(Box::new(label(name, pal().ink_2, 13.0)), LABEL_WIDTH, field)
}

fn setting_check(form: &AlertsForm, name: &str, key: &'static str, default: bool) -> BoxedWidget {
    let checked = form.settings.get()[key].as_bool().unwrap_or(default);
    let form = form.clone();
    check(name, checked, move || form.save(key, json!(!checked)))
}

/// Número que se ajusta a su rango y, si no se entiende, vuelve al valor guardado.
fn number(form: &AlertsForm, input: &TextController, key: &'static str, unit: &str) -> BoxedWidget {
    let (owner, value) = (form.clone(), input.clone());
    let field = commit_field(input, "", Dimension::Length(84.0), move || {
        let current = owner.config.alerts_config()[key].clone();
        match value.value().trim().parse::<i64>().ok().and_then(|n| clean_alert_setting(key, &json!(n))) {
            Some(next) => {
                value.set_value(number_text(&next));
                if next != current {
                    owner.save(key, next);
                }
            }
            None => value.set_value(number_text(&current)),
        }
    });
    field_line(8.0, vec![field, Box::new(label(unit, pal().ink_3, 12.0))])
}

fn general_panel(form: &AlertsForm) -> BoxedWidget {
    let settings = form.settings.get();
    let volume = settings["volume"].as_i64().unwrap_or(80);
    let owner = form.clone();
    let bar = slider(volume as f32 / 100.0, move |v| {
        let next = (v * 100.0).round() as i64;
        if next != volume {
            owner.save("volume", json!(next));
        }
    });
    let amount = name_cell(Box::new(label(format!("{volume}%"), pal().ink_2, 13.0)), 38.0);
    panel(
        "Configuración general",
        vec![
            setting_check(form, "Overlay de alertas habilitado", "enabled", true),
            row("Duración en pantalla", number(form, &form.duration, "duration", "s")),
            row("Volumen del sonido", field_line(8.0, vec![bar, amount])),
            setting_check(form, "Efectos de sonido habilitados", "sound_enabled", true),
            note("Qué tipos se muestran y sus mínimos: pestaña Personalización."),
        ],
    )
}

fn platforms_panel(form: &AlertsForm) -> BoxedWidget {
    let current = form.settings.get()["platforms"].clone();
    let checks = PLATFORMS
        .iter()
        .map(|(key, name)| {
            let checked = current[*key].as_bool().unwrap_or(true);
            let (owner, mut next) = (form.clone(), current.clone());
            next[*key] = json!(!checked);
            check(name, checked, move || owner.save("platforms", next.clone()))
        })
        .collect();
    panel("Plataformas", vec![line(18.0, checks)])
}

fn test_panel(form: &AlertsForm) -> BoxedWidget {
    let kinds: Vec<String> = TYPES.iter().map(|(_, name, ..)| name.to_string()).collect();
    let owner = form.clone();
    panel(
        "Probar alerta",
        vec![
            row("Tipo de evento", select(&kinds, &form.test_kind, |_| {})),
            row("Plataforma", select(&names(&PLATFORMS), &form.test_platform, |_| {})),
            row("Usuario", text_field(&form.test_user, "", Dimension::Percent(1.0))),
            row("Cantidad", text_field(&form.test_amount, "", Dimension::Percent(1.0))),
            row("Mensaje", text_field(&form.test_message, "opcional: lo que escribió el usuario", Dimension::Percent(1.0))),
            line(8.0, vec![spacer(), button("Enviar alerta de prueba", Kind::Primary, move || owner.send_test(owner.test_kind.peek_selected()))]),
        ],
    )
}

fn activity_panel(ui: &Ui) -> BoxedWidget {
    let rows = ui.alert_log.get().iter().map(|l| log_line(l)).collect();
    let log = ui.alert_log.clone();
    let clear = small_button("Limpiar", Kind::Ghost, move || log.set(Vec::new()));
    panel_with("Actividad", vec![clear], false, vec![console(rows, &ui.alert_scroll, Some(220.0))])
}

fn choice(form: &AlertsForm, options: &'static [(&'static str, &'static str)], key: &'static str, default: &str) -> BoxedWidget {
    let settings = form.settings.get();
    let active = index_of(options, settings[key].as_str().unwrap_or(default));
    let labels: Vec<&str> = options.iter().map(|(_, name)| *name).collect();
    let owner = form.clone();
    segmented(&labels, active, move |i| owner.save(key, json!(options[i].0)))
}

fn file_name(path: &str) -> String {
    path.strip_prefix("custom/").unwrap_or(path).to_string()
}

fn general_sound(form: &AlertsForm) -> BoxedWidget {
    let current = form.settings.get()["sound_file"].as_str().unwrap_or("alert.wav").to_string();
    let shown = if current == "alert.wav" { "El original".to_string() } else { file_name(&current) };
    let (pick, reset) = (form.clone(), form.clone());
    field_line(
        6.0,
        vec![
            Box::new(label(shown, pal().ink_2, 13.0)),
            small_button("Elegir…", Kind::Ghost, move || pick.pick_media(Media::GeneralSound)),
            small_button("Original", Kind::Ghost, move || reset.save("sound_file", json!("alert.wav"))),
        ],
    )
}

fn kind_sound(form: &AlertsForm, kind: &'static str) -> BoxedWidget {
    let current = form.settings.get()["sounds"][kind].as_str().unwrap_or("").to_string();
    let shown = match current.as_str() {
        "" => "El sonido general".to_string(),
        "none" => "Sin sonido".to_string(),
        other => file_name(other),
    };
    let set = |value: &'static str| {
        let owner = form.clone();
        move || owner.saved(owner.config.set_alert_type("sounds", kind, json!(value)))
    };
    let pick = form.clone();
    field_line(
        6.0,
        vec![
            Box::new(label(shown, pal().ink_2, 13.0)),
            small_button("Elegir…", Kind::Ghost, move || pick.pick_media(Media::Sound(kind))),
            small_button("General", Kind::Ghost, set("")),
            small_button("Sin sonido", Kind::Ghost, set("none")),
        ],
    )
}

fn card_panel(form: &AlertsForm) -> BoxedWidget {
    let owner = form.clone();
    let position = select(&names(&POSITIONS), &form.position, move |i| owner.save("position", json!(POSITIONS[i].0)));
    let (owner, value) = (form.clone(), form.signature.clone());
    let signature = commit_field(&form.signature, "ej.: tu canal", Dimension::Percent(1.0), move || owner.save("signature", json!(value.value())));
    panel(
        "Tarjeta",
        vec![
            row("Estilo", choice(form, &STYLES, "style", "washi")),
            row("Animación", choice(form, &ANIMATIONS, "animation", "stamp")),
            row("Posición", position),
            row("Tamaño", number(form, &form.scale, "scale", "%")),
            row("Firma del canal", signature),
            row("Sonido general", general_sound(form)),
            setting_check(form, "Mostrar lo que escribió el usuario (resub, bits, Super Chat)", "show_message", true),
            setting_check(form, "Mostrar el pie con la firma y la hora", "show_footer", true),
        ],
    )
}

/// Campo de un tipo de evento: guarda lo que `clean_alert_type` acepta y si no, vuelve a cargar.
fn kind_field(form: &AlertsForm, input: &TextController, group: &'static str, hint: &str, width: Dimension, numeric: bool) -> BoxedWidget {
    let (owner, value) = (form.clone(), input.clone());
    commit_field(input, hint, width, move || {
        let raw = value.value();
        let parsed = if numeric { raw.trim().parse::<i64>().ok().map(|n| json!(n)) } else { Some(json!(raw.trim())) };
        match parsed.and_then(|v| clean_alert_type(group, &v)) {
            Some(next) => owner.save_kind(group, next),
            None => owner.load_kind(owner.kind.peek()),
        }
    })
}

fn types_panel(form: &AlertsForm) -> BoxedWidget {
    let active = form.kind.get();
    let (kind, ..) = TYPES[active];
    let rows = TYPES
        .iter()
        .enumerate()
        .map(|(index, (_, name, ..))| {
            let owner = form.clone();
            list_row(index == active, move || owner.load_kind(index), vec![Box::new(label(*name, pal().ink, 13.0))])
        })
        .collect();
    let shown = form.settings.get()["types"][kind].as_bool().unwrap_or(true);
    let owner = form.clone();
    let colors = {
        let owner = form.clone();
        select(&names(&COLORS), &form.color, move |i| owner.save_kind("colors", json!(COLORS[i].0)))
    };
    let seal = kind_field(form, &form.seal, "seals", "", Dimension::Length(52.0), false);
    let test = form.clone();
    let mut body = vec![
        rows_box(rows),
        check("Mostrar este tipo de alerta", shown, move || owner.save_kind("types", json!(!shown))),
        row("Sello y color", field_line(8.0, vec![seal, colors])),
        row("Mensaje", kind_field(form, &form.text, "texts", "vacío = el texto del evento", Dimension::Percent(1.0), false)),
        note("Variables: {user}, {amount}, {platform} y {message}."),
        row("Sonido", kind_sound(form, kind)),
        row("Imagen o GIF", field_line(6.0, vec![kind_field(form, &form.image, "images", "archivo o link https:// (vacío = el sello)", Dimension::Percent(1.0), false), small_button("Elegir…", Kind::Ghost, {
            let pick = form.clone();
            move || pick.pick_media(Media::Image(kind))
        })])),
        row("Duración", field_line(8.0, vec![kind_field(form, &form.kind_duration, "durations", "", Dimension::Length(84.0), true), Box::new(label("s (0 = la general)", pal().ink_3, 12.0))])),
    ];
    if WITH_MINIMUM.contains(&kind) {
        body.push(row("Mínimo", kind_field(form, &form.minimum, "mins", "", Dimension::Length(84.0), true)));
    }
    body.push(line(8.0, vec![spacer(), button("Probar este tipo", Kind::Primary, move || test.send_test(test.kind.peek()))]));
    panel("Cada tipo de evento", body)
}

fn source_panel(form: &AlertsForm, index: usize) -> BoxedWidget {
    let (key, name) = SOURCES[index];
    let sources = form.sources.get();
    let (state, text, saved) = sources.get(key).cloned().unwrap_or(("idle", "Desconectado".to_string(), false));
    let light = match state {
        "ok" => Light::Ok,
        "warn" => Light::Warn,
        "error" => Light::Error,
        _ => Light::Idle,
    };
    let hint = if saved { "guardado: pegá otro para cambiarlo" } else { "Pegá acá el token" };
    let (save, input) = (form.clone(), form.tokens[index].clone());
    let mut actions = vec![button("Guardar y conectar", Kind::Primary, move || {
        let token = input.value();
        if !token.trim().is_empty() {
            input.set_value("");
            let _ = save.net.send(NetCommand::AlertSource(SourceOrder::SetToken(key, token)));
        }
    })];
    if saved {
        let off = form.clone();
        actions.push(button("Desconectar", Kind::Normal, move || {
            let _ = off.net.send(NetCommand::AlertSource(SourceOrder::SetToken(key, String::new())));
        }));
    }
    let test = form.clone();
    actions.push(button("Probar", Kind::Ghost, move || {
        let _ = test.net.send(NetCommand::AlertSource(SourceOrder::Test(key)));
    }));
    panel(
        name,
        vec![
            row("Estado", status_badge(light, &text)),
            row("Token", password_field(&form.tokens[index], hint, Dimension::Percent(1.0))),
            line(8.0, actions),
            note(WHERE[index]),
        ],
    )
}

fn import_tab(form: &AlertsForm) -> BoxedWidget {
    let left = (0..SOURCES.len()).map(|i| source_panel(form, i)).collect();
    let rows = form.donations.get().iter().map(|l| log_line(l)).collect();
    let log = panel(
        "Donaciones recibidas",
        vec![
            console(rows, &form.donations_scroll, Some(220.0)),
            note("Entran como alertas de tipo «Donación»: se ven en el overlay, las lee el texto a voz, cuentan para las metas y respetan el mínimo. Solo se importan donaciones. El token es como una contraseña: queda guardado solo en esta compu, fuera de las copias."),
        ],
    );
    scroll_page(&form.import_scroll, vec![columns(left, vec![log])])
}

fn rows_box(children: Vec<BoxedWidget>) -> BoxedWidget {
    list_box(240.0, rows(0.0, children))
}

impl AlertsForm {
    /// Vuelve a la pestaña «Panel».
    pub fn show_panel(&self) {
        self.tab.set(0);
    }
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(form) = &ui.alerts else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let tab = form.tab.clone();
    let tabs = index_tabs(&["Panel", "Personalización", "Importar"], form.tab.get(), move |i| tab.set(i));
    let mut notice: Vec<BoxedWidget> = form.status.get().map(|e| status_text(false, e)).into_iter().collect();
    let body = if form.tab.get() == 2 {
        import_tab(form)
    } else if form.tab.get() == 0 {
        let mut left = vec![general_panel(form), platforms_panel(form)];
        if let Ok(settings) = &ui.settings {
            left.push(tour::mark(Target::ObsLink("alerts"), Some(&form.scroll), settings_page::obs_link_panel(settings, "alerts")));
        }
        notice.push(columns(left, vec![tour::mark(Target::AlertTest, Some(&form.scroll), test_panel(form)), activity_panel(ui)]));
        scroll_page(&form.scroll, notice)
    } else {
        notice.push(columns(vec![card_panel(form)], vec![types_panel(form)]));
        scroll_page(&form.custom_scroll, notice)
    };
    stack(vec![tabs, body])
}

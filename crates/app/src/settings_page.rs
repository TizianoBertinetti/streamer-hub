//! Ajustes: perfil de Kick, puertos y fuentes para OBS. Las cuentas se editan en Chat → Panel, como en
//! la app en Python, y usan este mismo formulario.

use crate::kit::*;
use crate::pages::{platform_name, scroll_page};
use crate::theme::*;
use crate::win;
use creamui_core::layout::Dimension;
use creamui_core::BoxedWidget;
use creamui_reactive::Signal;
use creamui_render::WindowHandle;
use crate::smooth::SmoothScroll;
use creamui_widgets::{SelectController, TextController};
use hub::backup;
use hub::config::{Accounts, ChatFilters, Config};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use hub::Platform;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

/// Hay un diálogo de copia abierto.
static BACKUP_BUSY: AtomicBool = AtomicBool::new(false);

/// Tema y tamaño del texto: se aplican en vivo y se guardan.
#[derive(Clone)]
pub struct Look {
    pub dark: Signal<bool>,
    pub scale: Signal<f32>,
    pub window: Rc<RefCell<Option<WindowHandle>>>,
    /// La ventana flotante del chat, si está abierta.
    pub floating: Rc<RefCell<Option<WindowHandle>>>,
    config: Option<Arc<Config>>,
}

impl Look {
    /// Lee lo guardado y deja lista la paleta antes de dibujar nada.
    pub fn load(config: Option<Arc<Config>>) -> Self {
        let settings = config.as_ref().map(|c| c.store.settings()).unwrap_or_default();
        let dark = settings["dark_mode"].as_bool().unwrap_or(false);
        set_dark(dark);
        set_text_scale(settings["text_scale"].as_f64().unwrap_or(1.0) as f32);
        Look { dark: Signal::new(dark), scale: Signal::new(text_scale()), window: Rc::new(RefCell::new(None)), floating: Rc::new(RefCell::new(None)), config }
    }

    fn save(&self, key: &str, value: serde_json::Value) {
        if let Some(config) = &self.config {
            if let Err(e) = config.store.set_value(key, value) {
                tracing::warn!("{e}");
            }
        }
    }

    fn apply(&self) {
        for slot in [&self.window, &self.floating] {
            if let Some(window) = slot.borrow().as_ref() {
                window.set_theme(uplifto());
            }
        }
    }

    pub fn set_dark(&self, dark: bool) {
        set_dark(dark);
        self.apply();
        win::sync_title_bar();
        self.save("dark_mode", dark.into());
        self.dark.set(dark);
    }

    pub fn set_scale(&self, scale: f32) {
        set_text_scale(scale);
        self.apply();
        self.save("text_scale", ((f64::from(scale) * 100.0).round() / 100.0).into());
        self.scale.set(scale);
    }

    /// El selector Claro / Oscuro.
    pub fn selector(&self) -> BoxedWidget {
        let look = self.clone();
        segmented(&["Claro", "Oscuro"], usize::from(self.dark.get()), move |i| look.set_dark(i == 1))
    }
}

/// Lo que la ventana le pide al hilo de red.
pub enum NetCommand {
    Reconnect(Accounts),
    /// Cambió algo que el overlay del chat tiene que volver a leer.
    ConfigChanged,
    /// Pedirle una respuesta a la IA de los Personajes.
    AiLlm { id: u64, cfg: serde_json::Value, system: String, messages: Vec<hub::aichar_llm::Turn> },
    /// Probar la conexión con la IA.
    AiTest(serde_json::Value),
    /// Bajar el motor de Live2D a esa carpeta.
    AiCore(std::path::PathBuf),
    /// Una orden para las fuentes de video del Clipper.
    Clipper(hub::clipper::Order),
    /// Bajar una voz neuronal.
    NeuralDownload(&'static str),
    /// Una orden para la cuenta de Kick.
    KickAccount(hub::kick_account::AccountOrder),
    /// Una orden para Streamlabs y StreamElements.
    AlertSource(hub::alert_sources::SourceOrder),
    /// Bajar una imagen para la ventana.
    FetchImage(String),
    /// Buscar la foto de perfil de ese canal de Kick.
    FetchProfile(String),
    /// Una orden para el micrófono de los Personajes IA.
    Mic(hub::mic::MicOrder),
    /// Terminó de sonar la voz de un personaje.
    AiPlayed(u64, Result<(), String>),
    /// Una orden para OBS.
    Obs(hub::obs::ObsCommand),
    /// Las hotkeys globales del Control Deck.
    Hotkeys(Vec<(u64, hub::hotkeys::Hotkey)>),
    /// Preguntarle a Kick si existe ese canal.
    ProbeKick(String),
    /// Abrir o cerrar la conexión con el juego del Chaos Mod.
    ChaosLink(hub::chaos::LinkOrder),
    /// Un mensaje para el juego del Chaos Mod.
    ChaosSend(String),
    /// Buscar en internet los datos de un pedido de VideoShare.
    VideoJob(hub::videoshare::Job),
    /// Un efecto puntual para los overlays.
    OverlayEvent(&'static str, serde_json::Value),
    /// Pedirle a 7TV las fuentes de emotes.
    LoadEmotes(u64, Vec<hub::emotes::Source>),
    /// El estado de una herramienta para su overlay.
    OverlayState(&'static str, serde_json::Value),
    /// Cambiaron los temas de los overlays.
    OverlayTheme(serde_json::Value),
    /// Cambiaron los ajustes del overlay de Alertas.
    AlertsChanged,
    /// Manda una alerta de ejemplo a OBS.
    TestAlert(hub::alerts::AlertInput),
    /// Cómo terminó una copia de seguridad.
    BackupNotice(bool, String),
}

/// Resultado de la última acción: (salió bien, texto).
type Status = Signal<Option<(bool, String)>>;

#[derive(Clone)]
struct PortRow {
    id: String,
    name: String,
    default_port: u16,
    url: String,
    input: TextController,
}

#[derive(Clone)]
pub struct SettingsForm {
    config: Arc<Config>,
    kick: TextController,
    profile_input: TextController,
    profile_status: Status,
    tiktok: TextController,
    twitch: TextController,
    youtube: TextController,
    ports: Vec<PortRow>,
    accounts_status: Status,
    ports_status: Status,
    link_status: Status,
    hide_commands: Signal<bool>,
    hidden_users: TextController,
    hidden_words: TextController,
    history: TextController,
    filters: Signal<ChatFilters>,
    filters_status: Status,
    look: Look,
    text_size: SelectController,
    autostart: Signal<bool>,
    start_minimized: Signal<bool>,
    tray: Signal<bool>,
    check_updates: Signal<bool>,
    boot_status: Status,
    backup_status: Status,
    scroll: SmoothScroll,
    net: UnboundedSender<NetCommand>,
}

impl SettingsForm {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>, look: Look) -> Self {
        let settings = config.store.settings();
        let scale = TEXT_SCALES.iter().enumerate().min_by(|a, b| (a.1 .0 - text_scale()).abs().total_cmp(&(b.1 .0 - text_scale()).abs())).map_or(1, |(i, _)| i);
        let accounts = config.accounts();
        let filters = config.chat_filters();
        let ports = config
            .tools
            .iter()
            .map(|t| PortRow {
                id: t.id.clone(),
                name: t.tool.name.clone(),
                default_port: t.tool.default_port,
                url: format!("http://127.0.0.1:{}{}", t.port, t.tool.obs_path),
                input: TextController::new(config.saved_port(t).to_string()),
            })
            .collect();
        SettingsForm {
            kick: TextController::new(accounts.kick),
            profile_input: TextController::new(config.kick_profile()),
            profile_status: Signal::new(None),
            tiktok: TextController::new(accounts.tiktok),
            twitch: TextController::new(accounts.twitch),
            youtube: TextController::new(accounts.youtube),
            ports,
            accounts_status: Signal::new(None),
            ports_status: Signal::new(None),
            link_status: Signal::new(None),
            hide_commands: Signal::new(filters.hide_commands),
            hidden_users: TextController::new(filters.hidden_users.clone()),
            hidden_words: TextController::new(filters.hidden_words.clone()),
            history: TextController::new(config.chat_history_minutes().to_string()),
            filters: Signal::new(filters),
            filters_status: Signal::new(None),
            look,
            text_size: SelectController::new(scale),
            autostart: Signal::new(win::autostart_enabled()),
            start_minimized: Signal::new(settings["start_minimized"].as_bool().unwrap_or(false)),
            tray: Signal::new(settings["tray"].as_bool().unwrap_or(false)),
            check_updates: Signal::new(hub::update::enabled(&settings)),
            boot_status: Signal::new(None),
            backup_status: Signal::new(None),
            scroll: SmoothScroll::default(),
            net,
            config,
        }
    }

    /// El perfil de la barra lateral (aparte del canal que lee el Chat).
    pub fn profile(&self) -> String {
        self.config.kick_profile()
    }

    fn save_profile(&self) {
        let user = self.profile_input.value().trim().trim_start_matches('@').to_string();
        if user.is_empty() {
            self.profile_status.set(Some((false, "△ Escribí tu usuario de Kick.".to_string())));
            return;
        }
        self.profile_status.set(Some(match self.config.store.set_value("kick_profile", user.clone().into()) {
            Ok(()) => {
                self.profile_input.set_value(user.clone());
                let _ = self.net.send(NetCommand::FetchProfile(user.clone()));
                (true, format!("○ Perfil de {user} guardado."))
            }
            Err(e) => (false, format!("× {e}")),
        }));
    }

    /// Los puertos que están en uso, para la barra de estado.
    pub fn port_summary(&self) -> String {
        self.config.tools.iter().map(|t| t.port.to_string()).collect::<Vec<_>>().join(" · ")
    }

    /// El link del overlay de una herramienta.
    pub fn overlay_url(&self, id: &str) -> String {
        self.ports.iter().find(|p| p.id == id).map(|p| p.url.clone()).unwrap_or_default()
    }

    /// La visita guiada se abre sola una vez, y solo si todavía no hay ningún usuario cargado.
    pub fn should_welcome(&self) -> bool {
        if self.config.store.settings()["welcomed"].as_bool().unwrap_or(false) {
            return false;
        }
        if let Err(e) = self.config.store.set_value("welcomed", true.into()) {
            tracing::warn!("{e}");
        }
        let accounts = self.config.accounts();
        [accounts.kick, accounts.tiktok, accounts.twitch, accounts.youtube].iter().all(String::is_empty)
    }

    pub fn probe_kick(&self, user: String) {
        let _ = self.net.send(NetCommand::ProbeKick(user));
    }

    pub fn test_alert(&self, user: &str) {
        let _ = self.net.send(NetCommand::TestAlert(hub::alerts::sample_event("sub", "kick", user, 1, "")));
    }

    /// Las cuentas, si se acaban de guardar bien.
    pub fn accounts_saved(&self) -> Option<Accounts> {
        self.accounts_status.get().filter(|(ok, _)| *ok).map(|_| self.config.accounts())
    }

    pub fn link_copied(&self) -> bool {
        self.link_status.get().is_some_and(|(ok, _)| ok)
    }

    /// Borra los avisos de cuentas guardadas y de link copiado: la visita guiada espera los próximos.
    pub fn forget_notices(&self) {
        self.accounts_status.set(None);
        self.link_status.set(None);
    }

    fn save_accounts(&self) {
        let accounts = Accounts {
            kick: self.kick.value(),
            tiktok: self.tiktok.value(),
            twitch: self.twitch.value(),
            youtube: self.youtube.value(),
        };
        let result = self.config.save_accounts(&accounts);
        self.accounts_status.set(Some(match result {
            Ok(saved) => {
                self.kick.set_value(saved.kick.clone());
                self.tiktok.set_value(saved.tiktok.clone());
                self.twitch.set_value(saved.twitch.clone());
                self.youtube.set_value(saved.youtube.clone());
                // La primera vez el perfil es el mismo usuario, y también si la visita avisó que ese no existía
                let profile = self.config.store.settings()["kick_profile"].as_str().unwrap_or("").trim().to_lowercase();
                if !saved.kick.is_empty() && (profile.is_empty() || crate::tour::missing(&profile)) {
                    self.profile_input.set_value(saved.kick.clone());
                    self.save_profile();
                }
                let _ = self.net.send(NetCommand::Reconnect(saved));
                (true, "○ Guardado. Reconectando las plataformas que cambiaron.".to_string())
            }
            Err(e) => (false, format!("× {e}")),
        }));
    }

    pub fn backup_notice(&self, ok: bool, content: String) {
        self.backup_status.set(Some((ok, content)));
    }

    /// Dónde está una insignia propia.
    pub fn badge_file(&self, name: &str) -> std::path::PathBuf {
        hub::chat_style::badge_dir(self.config.store.dir()).join(name)
    }

    /// Los filtros guardados, para el chat de la app.
    pub fn filters(&self) -> ChatFilters {
        self.filters.get()
    }

    fn save_filters(&self) {
        let value = self.history.value();
        let Some(minutes) = value.trim().parse::<f64>().ok().filter(|m| m.is_finite()) else {
            self.filters_status.set(Some((false, format!("× «{value}» no es una cantidad de minutos."))));
            return;
        };
        let filters = ChatFilters {
            hide_commands: self.hide_commands.get(),
            hidden_users: self.hidden_users.value(),
            hidden_words: self.hidden_words.value(),
        };
        self.filters_status.set(Some(match self.config.save_chat_filters(&filters, minutes) {
            Ok((saved, minutes)) => {
                self.hidden_users.set_value(saved.hidden_users.clone());
                self.hidden_words.set_value(saved.hidden_words.clone());
                self.history.set_value(minutes.to_string());
                self.filters.set(saved);
                let _ = self.net.send(NetCommand::ConfigChanged);
                (true, "○ Filtros guardados.".to_string())
            }
            Err(e) => (false, format!("× {e}")),
        }));
    }

    fn save_ports(&self) {
        let parsed: Result<Vec<(String, u16)>, String> = self
            .ports
            .iter()
            .map(|p| {
                let value = p.input.value();
                value.trim().parse().map(|port| (p.id.clone(), port)).map_err(|_| format!("{}: «{value}» no es un puerto válido.", p.name))
            })
            .collect();
        self.ports_status.set(Some(match parsed.and_then(|ports| self.config.save_ports(&ports)) {
            Ok(true) => (true, "○ Puertos guardados. Se aplican al abrir la app de nuevo; acordate de cambiarlos en OBS.".to_string()),
            Ok(false) => (true, "Los puertos no cambiaron.".to_string()),
            Err(e) => (false, format!("× {e}")),
        }));
    }

    fn reset_ports(&self) {
        for port in &self.ports {
            port.input.set_value(port.default_port.to_string());
        }
    }
}

fn copy_link(link: String, status: Status) -> impl Fn() + 'static {
    move || {
        let copied = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(link.clone()));
        status.set(Some(match copied {
            Ok(()) => (true, format!("○ Link copiado: {link}")),
            Err(e) => (false, format!("× No se pudo copiar el link: {e}")),
        }));
    }
}

fn status_line(status: &Status) -> Option<BoxedWidget> {
    status.get().map(|(ok, content)| status_text(ok, content))
}

/// Cuentas de cada plataforma (Chat → Panel).
pub fn accounts_panel(form: &SettingsForm) -> BoxedWidget {
    let field = |platform: Platform, controller: &TextController, hint: &str| {
        form_row(platform_name(platform), 110.0, text_field(controller, hint, Dimension::Percent(1.0)))
    };
    let save = form.clone();
    let mut body = vec![
        field(Platform::Kick, &form.kick, "usuario de Kick"),
        field(Platform::Tiktok, &form.tiktok, "usuario de TikTok (sin @)"),
        field(Platform::Twitch, &form.twitch, "usuario de Twitch"),
        field(Platform::Youtube, &form.youtube, "@canal o ID del canal"),
        line(8.0, vec![spacer(), button("Guardar y conectar", Kind::Primary, move || save.save_accounts())]),
    ];
    body.extend(status_line(&form.accounts_status));
    panel("Cuentas", body)
}

/// Qué mensajes se dibujan en el chat (Chat → Panel).
pub fn filters_panel(form: &SettingsForm) -> BoxedWidget {
    let field = |name: &str, input: BoxedWidget| form_row(Box::new(label(name, pal().ink_2, 13.0)), 130.0, input);
    let hide = form.hide_commands.clone();
    let hidden = hide.get();
    let save = form.clone();
    let mut body = vec![
        check("Ocultar los comandos (mensajes que empiezan con !)", hidden, move || hide.set(!hidden)),
        field("No mostrar a", text_field(&form.hidden_users, "usuarios, separados por coma", Dimension::Percent(1.0))),
        field("No mostrar si dice", text_field(&form.hidden_words, "frases, separadas por coma", Dimension::Percent(1.0))),
        field("Mensajes anteriores", field_line(8.0, vec![text_field(&form.history, "", Dimension::Length(84.0)), Box::new(label("minutos (0 = ninguno)", pal().ink_3, 12.0))])),
        note("Al abrir el overlay (o reiniciar la app) se muestran los de los últimos minutos, hasta 200."),
        line(8.0, vec![spacer(), button("Guardar filtros", Kind::Normal, move || save.save_filters())]),
    ];
    body.extend(status_line(&form.filters_status));
    body.push(note("Solo cambia lo que se dibuja en el chat (en la app y en OBS): los comandos, el texto a voz, los puntos y los juegos siguen leyendo todos los mensajes."));
    panel("Qué se ve en el chat", body)
}

/// Link de una herramienta para pegar en OBS.
pub fn obs_link_panel(form: &SettingsForm, id: &str) -> BoxedWidget {
    let url = form.ports.iter().find(|p| p.id == id).map(|p| p.url.clone()).unwrap_or_default();
    let mut body = vec![copy_field(&url, copy_link(url.clone(), form.link_status.clone()))];
    body.extend(status_line(&form.link_status));
    body.push(note("Agregalo en OBS como Fuente de navegador."));
    panel("Link para OBS", body)
}

/// Varios links de una misma herramienta: (ruta, nombre).
pub fn obs_links_panel(form: &SettingsForm, id: &str, pages: &[(&str, &str)], hint: &str) -> BoxedWidget {
    let url = form.ports.iter().find(|p| p.id == id).map(|p| p.url.clone()).unwrap_or_default();
    let base = url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
    let mut body = vec![note(hint)];
    for (path, name) in pages {
        let link = format!("{base}{path}");
        body.push(paragraph(*name, pal().ink_2, 13.0));
        body.push(copy_field(&link, copy_link(link.clone(), form.link_status.clone())));
    }
    body.extend(status_line(&form.link_status));
    panel("Fuentes para OBS", body)
}

fn profile_panel(form: &SettingsForm) -> BoxedWidget {
    let save = form.clone();
    let mut body = vec![
        paragraph("Tu usuario de Kick: el nombre y la foto de la barra lateral. Es aparte del canal que lee el Chat: cambiar ese canal no cambia tu perfil.", pal().ink_2, 13.0),
        line(
            8.0,
            vec![text_field(&form.profile_input, "ej.: uplifto", Dimension::Percent(1.0)), button("Guardar", Kind::Primary, move || save.save_profile())],
        ),
    ];
    body.extend(status_line(&form.profile_status));
    panel("Perfil de Kick", body)
}

fn appearance_panel(form: &SettingsForm) -> BoxedWidget {
    let look = form.look.clone();
    let names: Vec<String> = TEXT_SCALES.iter().map(|(_, name)| name.to_string()).collect();
    let sizes = select(&names, &form.text_size, move |i| look.set_scale(TEXT_SCALES[i].0));
    panel(
        "Apariencia",
        vec![
            paragraph("Claro: papel y tinta. Oscuro: laca negra y bermellón.", pal().ink_2, 13.0),
            form_row(Box::new(label("Tema", pal().ink_2, 13.0)), 130.0, form.look.selector()),
            form_row(Box::new(label("Tamaño del texto", pal().ink_2, 13.0)), 130.0, sizes),
        ],
    )
}

fn boot_panel(form: &SettingsForm) -> BoxedWidget {
    let enabled = form.autostart.get();
    let (autostart, status) = (form.autostart.clone(), form.boot_status.clone());
    let startup = check("Abrir Streamer Hub al iniciar Windows", enabled, move || {
        let wanted = !autostart.get();
        let done = win::set_autostart(wanted);
        autostart.set(win::autostart_enabled());
        status.set(Some(match (done, wanted) {
            (true, true) => (true, "○ Se va a abrir sola con Windows.".to_string()),
            (true, false) => (true, "○ Ya no se abre con Windows.".to_string()),
            (false, _) => (false, "× Windows no dejó cambiar el inicio automático.".to_string()),
        }));
    });
    let flag = |name: &str, key: &'static str, signal: &Signal<bool>, apply: fn(bool)| {
        let checked = signal.get();
        let (signal, config, status) = (signal.clone(), form.config.clone(), form.boot_status.clone());
        check(name, checked, move || match config.store.set_value(key, (!checked).into()) {
            Ok(()) => {
                signal.set(!checked);
                apply(!checked);
            }
            Err(e) => status.set(Some((false, format!("× {e}")))),
        })
    };
    let mut body = vec![
        startup,
        flag("Arrancar minimizada", "start_minimized", &form.start_minimized, |_| {}),
        flag("Al minimizar, ir a la bandeja (al lado del reloj)", "tray", &form.tray, win::set_tray),
    ];
    if let Some(other) = win::autostart_elsewhere() {
        body.push(note(format!("Con Windows se abre otra copia: {other}. Para que sea esta, apagá y volvé a prender la primera opción.")));
    }
    body.extend(status_line(&form.boot_status));
    body.push(note("En la bandeja la app sigue andando (chat, alertas, texto a voz): clic en el ícono para volver a verla, clic derecho para salir."));
    panel("Inicio y bandeja", body)
}

/// Abre una dirección en el navegador del usuario.
pub fn open_url(url: &str) {
    let _ = std::process::Command::new("explorer").arg(url).spawn();
}

/// La versión instalada y el aviso de versiones nuevas.
fn version_panel(form: &SettingsForm) -> BoxedWidget {
    let checked = form.check_updates.get();
    let (signal, config) = (form.check_updates.clone(), form.config.clone());
    let body = vec![
        paragraph(concat!("Streamer Hub ", env!("CARGO_PKG_VERSION")), pal().ink, 13.0),
        check("Avisar cuando haya una versión nueva", checked, move || match config.store.set_value(hub::update::SETTING, (!checked).into()) {
            Ok(()) => signal.set(!checked),
            Err(e) => tracing::warn!("{e}"),
        }),
        note("Al abrir, la app le pregunta a GitHub cuál es la última versión publicada. No manda datos tuyos. El cambio vale desde la próxima vez que la abras."),
        line(8.0, vec![small_button("Ver las descargas", Kind::Ghost, || open_url(hub::update::RELEASES_URL)), small_button("Ver la visita guiada", Kind::Ghost, crate::tour::start)]),
    ];
    panel("Versión", body)
}

/// Los diálogos van en su propio hilo: Windows no llega a mostrar un mensaje modal en el hilo de la
/// ventana, que nunca se queda sin eventos, y la app quedaría congelada esperando una respuesta invisible.
fn run_backup(form: &SettingsForm, work: fn(&Arc<Config>) -> Option<(bool, String)>) {
    if BACKUP_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let (config, net) = (form.config.clone(), form.net.clone());
    std::thread::spawn(move || {
        let result = work(&config);
        BACKUP_BUSY.store(false, Ordering::SeqCst);
        if let Some((ok, content)) = result {
            let _ = net.send(NetCommand::BackupNotice(ok, content));
        }
    });
}

fn export_backup(config: &Arc<Config>) -> Option<(bool, String)> {
    let path = rfd::FileDialog::new()
        .set_title("Exportar ajustes")
        .set_file_name(backup::default_file_name())
        .add_filter("Copia de Streamer Hub", &["zip"])
        .save_file()?;
    Some(match backup::export_backup(&config.store, &path) {
        Ok(report) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let left = report.skipped_text().map(|list| format!(". Quedaron afuera: {list}")).unwrap_or_default();
            (true, format!("○ Copia guardada ({} archivos): {name}{left}", report.files))
        }
        Err(e) => (false, format!("× {e}")),
    })
}

fn import_backup(config: &Arc<Config>) -> Option<(bool, String)> {
    let path = rfd::FileDialog::new().set_title("Importar ajustes").add_filter("Copia de Streamer Hub", &["zip"]).pick_file()?;
    let info = match backup::read_backup(&path) {
        Ok(info) => info,
        Err(e) => return Some((false, format!("× {e}"))),
    };
    let answer = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Importar ajustes")
        .set_description(format!(
            "Se van a reemplazar tus ajustes por los de la copia del {}.

Trae: {}. Los archivos con el mismo nombre se reemplazan; los demás quedan como están.

Lo que tenés ahora queda guardado en la carpeta _archive. La app se va a cerrar para aplicarlos: después abrila de nuevo.",
            info.created,
            info.summary()
        ))
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    if answer != rfd::MessageDialogResult::Yes {
        return None;
    }
    // Primero se cierra, que guarda lo de esta sesión, y recién ahí se reemplaza: al revés, lo viejo pisaría a lo importado
    let config = config.clone();
    let closing = win::close_and(move || {
        let (title, text) = match backup::import_backup(&config.store, &path) {
            Ok(_) => ("Ajustes importados", "Listo. Abrí la app de nuevo para usarlos.".to_string()),
            Err(e) => ("Importar ajustes", format!("No se pudo importar: {e}. Tus ajustes siguen como estaban.")),
        };
        rfd::MessageDialog::new().set_title(title).set_description(text).show();
    });
    (!closing).then(|| (false, "× No se pudo cerrar la app para importar. Probá de nuevo.".to_string()))
}

fn backup_panel(form: &SettingsForm) -> BoxedWidget {
    let (export, import) = (form.clone(), form.clone());
    let mut body = vec![
        paragraph("Guarda en un .zip tus ajustes, los usuarios de cada plataforma y los archivos que cargaste (sonidos, imágenes, personajes, insignias). Las claves no se guardan. Sirve para no perderlos o para pasarlos a otra PC.", pal().ink_2, 13.0),
        line(8.0, vec![button("Exportar…", Kind::Primary, move || run_backup(&export, export_backup)), button("Importar…", Kind::Normal, move || run_backup(&import, import_backup))]),
    ];
    body.extend(status_line(&form.backup_status));
    body.push(note("La copia no lleva tus claves (OBS, IA) ni los puntos. Al importar se conservan las claves de esta PC y las direcciones a las que se mandan (OBS, OpenAI y relay). Lo que había antes queda en _archive."));
    body.push(note(format!("Tus datos se guardan en {}", form.config.store.dir().display())));
    let logs = form.config.store.dir().join("logs");
    body.push(line(8.0, vec![small_button("Abrir el registro de la app", Kind::Ghost, move || {
        let _ = std::process::Command::new("explorer").arg(&logs).spawn();
    })]));
    let inside = form.config.backend_dir.join("POLITICA_DE_DATOS.md");
    let policy = if inside.is_file() { inside } else { form.config.backend_dir.join("..").join("POLITICA_DE_DATOS.md") };
    if policy.is_file() {
        body.push(line(8.0, vec![small_button("Qué datos guarda la app", Kind::Ghost, move || {
            let _ = std::process::Command::new("explorer").arg(std::path::absolute(&policy).unwrap_or_else(|_| policy.clone())).spawn();
        })]));
    }
    panel("Copia de seguridad", body)
}

fn ports_panel(form: &SettingsForm) -> BoxedWidget {
    let mut body = vec![paragraph(
        "Agregá cada link en OBS como Fuente de navegador. Cada herramienta usa su propio puerto local: si cambiás uno, hay que cambiarlo también en OBS.",
        pal().ink_2,
        13.0,
    )];
    body.extend(form.ports.iter().map(|port| {
        let copy = copy_link(port.url.clone(), form.ports_status.clone());
        let mut cells = vec![name_cell(Box::new(label(port.name.as_str(), pal().ink_2, 13.0)), 140.0), text_field(&port.input, "", Dimension::Length(84.0))];
        cells.extend(copy_parts(&port.url, copy));
        line(8.0, cells)
    }));
    let (save, reset) = (form.clone(), form.clone());
    body.push(line(
        8.0,
        vec![
            button("Guardar puertos", Kind::Primary, move || save.save_ports()),
            button("Restaurar predeterminados", Kind::Normal, move || reset.reset_ports()),
        ],
    ));
    body.extend(status_line(&form.ports_status));
    panel("Puertos y fuentes para OBS", body)
}

pub fn page(form: &SettingsForm) -> BoxedWidget {
    scroll_page(&form.scroll, vec![columns(vec![profile_panel(form), appearance_panel(form)], vec![boot_panel(form), backup_panel(form), version_panel(form)]), ports_panel(form)])
}

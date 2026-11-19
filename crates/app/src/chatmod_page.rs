//! Chat → Escribir y moderar (`app/chat_mod_ui.py`), y las insignias y menciones de Chat → Panel
//! (`app/multichat_ui.py`).

use crate::images::picture;
use crate::kit::*;
use crate::pages::scroll_page;
use crate::settings_page::NetCommand;
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::{Dimension, Size as LayoutSize, Style};
use creamui_core::BoxedWidget;
use creamui_image::ImageFit;
use creamui_reactive::Signal;
use creamui_widgets::{ScrollController, ScrollView, TextController};
use hub::chat_style::{self, ChatStyle, Mentions, BADGE_EXT, BADGE_ROLES};
use hub::config::Config;
use hub::kick_account::{AccountEvent, AccountOrder, AccountState, MAX_MESSAGE, REDIRECT};
use hub::{ChatMessage, Platform};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::UnboundedSender;

/// Mensajes de Kick que se guardan en la lista.
const KEEP: usize = 300;
const LABEL: f32 = 130.0;

type Status = Signal<Option<(bool, String)>>;

#[derive(Clone, PartialEq)]
struct Item {
    user: Value,
    name: String,
    text: String,
}

#[derive(Clone)]
pub struct ChatModPage {
    config: Arc<Config>,
    net: UnboundedSender<NetCommand>,
    state: Signal<AccountState>,
    client_id: TextController,
    client_secret: TextController,
    message: TextController,
    relay_status: Status,
    own_status: Status,
    send_status: Status,
    mod_status: Status,
    sending: Signal<bool>,
    items: Signal<Vec<Item>>,
    picked: Signal<Option<Item>>,
    confirm_ban: Signal<bool>,
    broadcaster: Signal<bool>,
    scroll: ScrollController,
    list_scroll: ScrollController,
    pub style: Signal<ChatStyle>,
    mentions: Signal<Mentions>,
    mention: TextController,
    mention_status: Status,
    badge_status: Status,
    badge_pick: Arc<Mutex<Option<(&'static str, PathBuf)>>>,
}

impl ChatModPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        ChatModPage {
            state: Signal::new(AccountState::default()),
            client_id: TextController::default(),
            client_secret: TextController::default(),
            message: TextController::default(),
            relay_status: Signal::new(None),
            own_status: Signal::new(None),
            send_status: Signal::new(None),
            mod_status: Signal::new(None),
            sending: Signal::new(false),
            items: Signal::new(Vec::new()),
            picked: Signal::new(None),
            confirm_ban: Signal::new(false),
            broadcaster: Signal::new(false),
            scroll: ScrollController::default(),
            list_scroll: ScrollController::default(),
            style: Signal::new(config.chat_style()),
            mentions: Signal::new(Mentions::new(&config.mention_words())),
            mention: TextController::new(config.mention_keyword()),
            mention_status: Signal::new(None),
            badge_status: Signal::new(None),
            badge_pick: Arc::new(Mutex::new(None)),
            config,
            net,
        }
    }

    fn order(&self, order: AccountOrder) {
        let _ = self.net.send(NetCommand::KickAccount(order));
    }

    /// Las respuestas de los bots en el chat de Kick.
    pub fn say(&self, text: String) {
        self.order(AccountOrder::Say(text));
    }

    /// La cuenta con la que se escribe en el chat.
    pub fn account(&self) -> hub::kick_account::AccountState {
        self.state.get()
    }

    pub fn mentions(&self) -> Mentions {
        self.mentions.get()
    }

    /// Cambiaron las cuentas: si no hay palabras propias, las menciones siguen a los nombres.
    pub fn refresh_mentions(&self) {
        self.mentions.set(Mentions::new(&self.config.mention_words()));
    }

    pub fn feed_chat(&self, message: &ChatMessage) {
        let Some(user) = message.user_id.clone().filter(|_| message.platform == Platform::Kick) else { return };
        self.items.update(|items| {
            items.push(Item { user, name: message.username.clone(), text: crate::chat_text::readable(&message.message) });
            let extra = items.len().saturating_sub(KEEP);
            items.drain(..extra);
        });
    }

    pub fn on_status(&self, connected: bool) {
        self.broadcaster.set(connected);
    }

    pub fn on_event(&self, event: AccountEvent) {
        let line = |result: Result<String, String>, done: &str| match result {
            Ok(name) if name.is_empty() => (true, format!("○ {done} tu cuenta.")),
            Ok(name) => (true, format!("○ {done} {name}.")),
            Err(e) => (false, format!("× {e}")),
        };
        match event {
            AccountEvent::State(state) => {
                if self.client_id.value().is_empty() {
                    self.client_id.set_value(state.client_id.clone());
                }
                self.state.set(state);
            }
            AccountEvent::Own(result) => {
                self.client_secret.set_value("");
                self.own_status.set(Some(line(result, "Conectado como")));
            }
            AccountEvent::Relay(result) => self.relay_status.set(Some(line(result, "Conectado como"))),
            AccountEvent::Sent(result) => {
                self.sending.set(false);
                self.send_status.set(Some(match result {
                    Ok(()) => {
                        self.message.set_value("");
                        (true, "○ Enviado.".to_string())
                    }
                    Err(e) => (false, format!("× {e}")),
                }));
            }
            AccountEvent::Moderated(result) => self.mod_status.set(Some(match result {
                Ok(done) => (true, format!("○ {done}")),
                Err(e) => (false, format!("× {e}")),
            })),
        }
    }

    /// Una insignia elegida en el diálogo de archivos.
    pub fn sync(&self) {
        let picked = self.badge_pick.lock().unwrap().take();
        if let Some((role, path)) = picked {
            match chat_style::copy_badge(&path, self.config.store.dir(), role) {
                Ok(file) => {
                    let mut style = self.style.peek();
                    style.custom.insert(role.to_string(), file);
                    self.save_style(style, "○ Insignias guardadas: se ven desde el próximo mensaje.");
                }
                Err(e) => self.badge_status.set(Some((false, format!("× {e}")))),
            }
        }
    }

    fn save_style(&self, style: ChatStyle, done: &str) {
        self.badge_status.set(Some(match self.config.save_chat_style(&style) {
            Ok(()) => {
                self.style.set(style);
                let _ = self.net.send(NetCommand::ConfigChanged);
                (true, done.to_string())
            }
            Err(e) => (false, format!("× {e}")),
        }));
    }

    fn save_mention(&self) {
        self.mention_status.set(Some(match self.config.save_mention_keyword(&self.mention.value()) {
            Ok(saved) => {
                self.mention.set_value(saved);
                self.refresh_mentions();
                let _ = self.net.send(NetCommand::ConfigChanged);
                (true, "○ Menciones guardadas.".to_string())
            }
            Err(e) => (false, format!("× {e}")),
        }));
    }

    fn send(&self) {
        let text = self.message.value();
        if text.trim().is_empty() || self.sending.peek() || !self.ready() {
            return;
        }
        self.sending.set(true);
        self.order(AccountOrder::Send(text));
    }

    fn ready(&self) -> bool {
        self.state.peek().connected() && self.broadcaster.peek()
    }

    fn ban(&self, minutes: Option<u32>) {
        if let Some(item) = self.picked.peek() {
            self.confirm_ban.set(false);
            self.order(AccountOrder::Ban { user: item.user, name: item.name, minutes });
        }
    }
}

fn status_line(status: &Status) -> Option<BoxedWidget> {
    status.get().map(|(ok, content)| status_text(ok, content))
}

fn relay_panel(page: &ChatModPage, state: &AccountState) -> BoxedWidget {
    let mut body = vec![paragraph("Iniciá sesión con tu cuenta de Kick: el chat, los eventos y lo que escribas o moderes van por la API oficial.", pal().ink_2, 13.0)];
    if state.relay_available {
        let (owner, status) = (page.clone(), page.relay_status.clone());
        let mut actions = vec![button(if state.relay_connected { "Volver a conectar" } else { "Conectar con Kick" }, Kind::Primary, move || {
            status.set(Some((true, "Se abrió el navegador: iniciá sesión en Kick y aceptá los permisos…".to_string())));
            owner.order(AccountOrder::RelayLogin);
        })];
        if state.relay_connected {
            let (owner, status) = (page.clone(), page.relay_status.clone());
            actions.push(button("Desconectar", Kind::Normal, move || {
                status.set(Some((true, "Sesión cerrada. El chat vuelve a llegar como antes.".to_string())));
                owner.order(AccountOrder::RelayLogout);
            }));
        }
        body.push(line(8.0, actions));
    } else {
        body.push(note("El relay oficial todavía no está publicado: por ahora el chat llega como siempre y para escribir hace falta tu propia app."));
    }
    body.extend(status_line(&page.relay_status));
    panel("Kick (oficial)", body)
}

fn own_panel(page: &ChatModPage, state: &AccountState) -> BoxedWidget {
    let row = |name: &str, input: BoxedWidget| form_row(Box::new(label(name, pal().ink_2, 13.0)), LABEL, input);
    let secret_hint = if state.has_secret { "guardado: dejalo vacío para no cambiarlo" } else { "Client Secret" };
    let (owner, status) = (page.clone(), page.own_status.clone());
    let mut actions = vec![button(if state.own_connected { "Volver a conectar" } else { "Conectar" }, Kind::Primary, move || {
        status.set(Some((true, "Se abrió el navegador: dale permiso a la app en Kick…".to_string())));
        owner.order(AccountOrder::Connect { client_id: owner.client_id.value(), client_secret: owner.client_secret.value() });
    })];
    if state.own_connected {
        let (owner, status) = (page.clone(), page.own_status.clone());
        actions.push(button("Desconectar", Kind::Normal, move || {
            status.set(Some((true, "Cuenta desconectada.".to_string())));
            owner.order(AccountOrder::Disconnect);
        }));
    }
    let copied = page.own_status.clone();
    let mut body = vec![
        row("Client ID", text_field(&page.client_id, "Client ID de tu app de Kick", Dimension::Percent(1.0))),
        row("Client Secret", password_field(&page.client_secret, secret_hint, Dimension::Percent(1.0))),
        Box::new(caption("Redirect URL (para pegar en tu app de Kick)")),
        copy_field(REDIRECT, move || {
            let done = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(REDIRECT));
            copied.set(Some(match done {
                Ok(()) => (true, "○ Redirect URL copiada.".to_string()),
                Err(e) => (false, format!("× No se pudo copiar: {e}")),
            }));
        }),
        line(8.0, actions),
    ];
    if state.own_connected && page.own_status.get().is_none() {
        let name = if state.own_name.is_empty() { "tu cuenta" } else { &state.own_name };
        body.push(status_text(true, format!("○ Conectado como {name}.")));
    }
    body.extend(status_line(&page.own_status));
    body.push(note("Una sola vez: en kick.com → Ajustes → Desarrollador creá una app, pegá en ella la Redirect URL de arriba y dale permiso para leer tu usuario, escribir en el chat y moderar bans. Quedan guardados solo en esta compu, fuera de las copias de seguridad."));
    panel("Con tu propia app de Kick (avanzado)", body)
}

fn write_panel(page: &ChatModPage, state: &AccountState) -> BoxedWidget {
    let ready = state.connected() && page.broadcaster.get();
    let mut body = Vec::new();
    if ready {
        let (enter, click) = (page.clone(), page.clone());
        let input = submit_field(&page.message, "Mensaje para el chat de Kick", Dimension::Percent(1.0), move || enter.send());
        body.push(line(6.0, vec![input, button("Enviar", Kind::Primary, move || click.send())]));
        if page.message.value().chars().count() > MAX_MESSAGE {
            body.push(status_text(false, format!("△ Kick corta los mensajes a {MAX_MESSAGE} caracteres.")));
        }
    } else if state.connected() {
        body.push(note("Esperando a que el chat conecte con tu canal de Kick…"));
    } else {
        body.push(note("Conectá la cuenta para escribir y moderar."));
    }
    body.extend(status_line(&page.send_status));
    panel("Escribir en el chat", body)
}

fn moderate_panel(page: &ChatModPage, state: &AccountState) -> BoxedWidget {
    let picked = page.picked.get();
    let items = page.items.get();
    let rows: Vec<BoxedWidget> = items
        .iter()
        .rev()
        .map(|item| {
            let selected = picked.as_ref() == Some(item);
            let (pick, confirm, chosen) = (page.picked.clone(), page.confirm_ban.clone(), item.clone());
            list_row(
                selected,
                move || {
                    pick.set(Some(chosen.clone()));
                    confirm.set(false);
                },
                vec![paragraph(format!("{}: {}", item.name, item.text), pal().ink, 13.0)],
            )
        })
        .collect();
    let style = Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Percent(1.0) }, ..Default::default() };
    let list = list_box(300.0, Box::new(ScrollView::controlled(style, page.list_scroll.clone()).with_children(rows)));
    let mut body = vec![paragraph("Elegí un mensaje del chat de Kick para actuar sobre quien lo escribió.", pal().ink_2, 13.0), list];
    match picked.filter(|_| state.connected() && page.broadcaster.get()) {
        Some(item) if page.confirm_ban.get() => {
            body.push(paragraph(format!("¿Banear a {} del chat de Kick? No va a poder escribir hasta que le quites el ban.", item.name), pal().warn_ink, 13.0));
            let (yes, no) = (page.clone(), page.confirm_ban.clone());
            body.push(line(8.0, vec![button("Banear", Kind::Danger, move || yes.ban(None)), button("Cancelar", Kind::Normal, move || no.set(false))]));
        }
        Some(item) => {
            let (timeout, ask, unban) = (page.clone(), page.confirm_ban.clone(), page.clone());
            body.push(line(
                8.0,
                vec![
                    button("Suspender 10 min", Kind::Normal, move || timeout.ban(Some(10))),
                    button("Banear", Kind::Danger, move || ask.set(true)),
                    button("Quitar ban", Kind::Ghost, move || unban.order(AccountOrder::Unban { user: item.user.clone(), name: item.name.clone() })),
                ],
            ));
        }
        None => {}
    }
    body.extend(status_line(&page.mod_status));
    panel("Moderar", body)
}

/// La pestaña Escribir y moderar.
pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.chatmod else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let state = page.state.get();
    scroll_page(&page.scroll, vec![columns(vec![relay_panel(page, &state), write_panel(page, &state), own_panel(page, &state)], vec![moderate_panel(page, &state)])])
}

fn badge_row(ui: &Ui, page: &ChatModPage, role: &'static str, name: &str, style: &ChatStyle) -> BoxedWidget {
    let file = style.custom.get(role).and_then(|f| f.strip_prefix("custom/")).map(|f| chat_style::badge_dir(page.config.store.dir()).join(f));
    let preview: BoxedWidget = match file.as_deref().and_then(|path| ui.images.file(path)) {
        Some(data) => picture(data, 20.0, 20.0, ImageFit::Contain),
        None => Box::new(label("La de siempre", pal().ink_3, 12.0)),
    };
    let mail = page.badge_pick.clone();
    let choose = small_button("Elegir…", Kind::Ghost, move || {
        let mail = mail.clone();
        std::thread::spawn(move || {
            if let Some(path) = rfd::FileDialog::new().set_title("Elegir insignia").add_filter("Imágenes", &BADGE_EXT).pick_file() {
                *mail.lock().unwrap() = Some((role, path));
            }
        });
    });
    let owner = page.clone();
    let reset = small_button("Quitar", Kind::Ghost, move || {
        let mut style = owner.style.peek();
        if style.custom.remove(role).is_some() {
            owner.save_style(style, "○ Vuelve la insignia de siempre.");
        }
    });
    form_row(Box::new(label(name, pal().ink_2, 13.0)), LABEL, line(6.0, vec![name_cell(preview, 96.0), choose, reset]))
}

/// Resaltar menciones (Chat → Panel).
pub fn mentions_panel(page: &ChatModPage) -> BoxedWidget {
    let owner = page.clone();
    let mut body = vec![
        form_row(Box::new(label("Resaltar menciones de", pal().ink_2, 13.0)), LABEL + 20.0, commit_field(&page.mention, "vacío = tus nombres de cuenta · separadas por coma", Dimension::Percent(1.0), move || owner.save_mention())),
        note("Los mensajes que nombran estas palabras se resaltan en el chat de la app (no en OBS)."),
    ];
    body.extend(status_line(&page.mention_status));
    panel("Menciones", body)
}

/// Insignias del chat (Chat → Panel).
pub fn badges_panel(ui: &Ui, page: &ChatModPage) -> BoxedWidget {
    let style = page.style.get();
    let toggle = |name: &str, checked: bool, apply: fn(&mut ChatStyle, bool)| {
        let owner = page.clone();
        check(name, checked, move || {
            let mut next = owner.style.peek();
            apply(&mut next, !checked);
            owner.save_style(next, "○ Insignias guardadas: se ven desde el próximo mensaje.");
        })
    };
    let mut body = vec![
        toggle("Mostrar el nivel de cada usuario (Kick)", style.show_levels, |s, v| s.show_levels = v),
        toggle("Solo las insignias que cada usuario eligió mostrar", style.only_chosen, |s, v| s.only_chosen = v),
    ];
    body.extend(BADGE_ROLES.iter().map(|(role, name)| badge_row(ui, page, role, name, &style)));
    body.extend(status_line(&page.badge_status));
    body.push(note("Kick manda también las insignias que cada usuario ocultó en su perfil: con la segunda casilla se ven solo las que eligió. Una imagen propia reemplaza la de ese rol en las cuatro plataformas."));
    panel("Insignias", body)
}

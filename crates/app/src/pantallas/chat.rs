//! Chat: las cuentas que se leen, lo que se ve, escribir, moderar, insignias y menciones.

use super::ajustes::copy;
use crate::app::App;
use crate::mailbox::Mailbox;
use crate::orders::{Net, NetCommand};
use crate::signal::Signal;
use hub::chat_style::{self, ChatStyle, Mentions, BADGE_EXT, BADGE_ROLES};
use hub::config::{Accounts, ChatFilters, Config};
use hub::kick_account::{AccountEvent, AccountOrder, AccountState, MAX_MESSAGE, REDIRECT};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct Chat {
    config: Arc<Config>,
    net: Net,
    account: Signal<AccountState>,
    /// El chat ya conectó con el canal de Kick propio.
    channel: Signal<bool>,
    /// Cómo salió lo último de cada cosa: (parte, salió bien, qué pasó).
    result: Signal<Value>,
    sending: Signal<bool>,
    pub style: Signal<ChatStyle>,
    pub mentions: Signal<Mentions>,
    pub filters: Signal<ChatFilters>,
    badge_pick: Mailbox<(&'static str, PathBuf)>,
}

fn field(args: &Value, key: &str) -> String {
    args[key].as_str().unwrap_or("").to_string()
}

impl Chat {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        Chat {
            account: Signal::new(AccountState::default()),
            channel: Signal::new(false),
            result: Signal::new(json!({})),
            sending: Signal::new(false),
            style: Signal::new(config.chat_style()),
            mentions: Signal::new(Mentions::new(&config.mention_words())),
            filters: Signal::new(config.chat_filters()),
            badge_pick: Mailbox::default(),
            config,
            net,
        }
    }

    pub fn account(&self) -> AccountState {
        self.account.get()
    }

    pub fn on_status(&self, connected: bool) {
        self.channel.set(connected);
    }

    fn report(&self, part: &str, result: Result<String, String>) {
        let (ok, text) = match result {
            Ok(text) => (true, text),
            Err(text) => (false, text),
        };
        self.result.update(|all| all[part] = json!({ "bien": ok, "texto": text }));
    }

    pub fn on_event(&self, event: AccountEvent) {
        let connected = |result: Result<String, String>| result.map(|name| if name.is_empty() { "Conectado con tu cuenta.".to_string() } else { format!("Conectado como {name}.") });
        match event {
            AccountEvent::State(state) => self.account.set(state),
            AccountEvent::Own(result) => self.report("propia", connected(result)),
            AccountEvent::Relay(result) => self.report("oficial", connected(result)),
            AccountEvent::Sent(result) => {
                self.sending.set(false);
                self.report("enviar", result.map(|()| "Enviado.".to_string()));
            }
            AccountEvent::Moderated(result) => self.report("moderar", result),
        }
    }

    /// Una insignia elegida en el diálogo de archivos.
    pub fn sync(&self) {
        let Some((role, path)) = self.badge_pick.take() else { return };
        let saved = chat_style::copy_badge(&path, self.config.store.dir(), role).and_then(|file| {
            let mut style = self.style.get();
            style.custom.insert(role.to_string(), file);
            self.save_style(style)
        });
        self.report("insignias", saved.map(|()| "Insignia guardada: se ve desde el próximo mensaje.".to_string()));
    }

    /// Lo que hace falta para escribir y moderar.
    pub fn talk(&self, app: &App) -> Value {
        let account = self.account.get();
        json!({ "lista": account.connected() && self.channel.get(), "conectada": account.connected(), "ajeno": app.watching_foreign_kick(), "enviando": self.sending.get(), "maximo": MAX_MESSAGE, "resultado": self.result.get() })
    }

    pub fn view(&self, app: &App) -> Value {
        let account = self.account.get();
        let accounts = self.config.accounts();
        let filters = self.filters.get();
        let style = self.style.get();
        json!({
            "charla": self.talk(app),
            "cuentas": { "kick": accounts.kick, "tiktok": accounts.tiktok, "twitch": accounts.twitch, "youtube": accounts.youtube },
            "ajeno": app.watching_foreign_kick(),
            "cuenta": {
                "relay_disponible": account.relay_available,
                "relay_conectado": account.relay_connected,
                "relay_nombre": account.relay_name,
                "propia_conectada": account.own_connected,
                "propia_nombre": account.own_name,
                "client_id": account.client_id,
                "tiene_secreto": account.has_secret,
                "redirect": REDIRECT,
                "lista": account.connected() && self.channel.get(),
                "conectada": account.connected(),
            },
            "enviando": self.sending.get(),
            "maximo": MAX_MESSAGE,
            "resultado": self.result.get(),
            "filtros": { "comandos": filters.hide_commands, "usuarios": filters.hidden_users, "palabras": filters.hidden_words, "minutos": self.config.chat_history_minutes() },
            "menciones": self.config.mention_keyword(),
            "insignias": {
                "niveles": style.show_levels,
                "elegidas": style.only_chosen,
                "roles": BADGE_ROLES.iter().map(|(role, name)| json!({ "clave": role, "nombre": name, "propia": style.custom.contains_key(*role) })).collect::<Vec<_>>(),
            },
            "aspecto": app.aspecto.view(app),
        })
    }

    fn order(&self, order: AccountOrder) -> Result<Value, String> {
        self.net.send(NetCommand::KickAccount(order)).map(|()| Value::Null).map_err(|_| "La conexión todavía no arrancó.".to_string())
    }

    fn save_style(&self, style: ChatStyle) -> Result<(), String> {
        self.config.save_chat_style(&style)?;
        self.style.set(style);
        let _ = self.net.send(NetCommand::ConfigChanged);
        Ok(())
    }

    pub fn act(&self, app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "cuentas" => self.save_accounts(app, args)?,
            "filtros" => self.save_filters(args)?,
            "menciones" => {
                self.config.save_mention_keyword(&field(args, "palabras"))?;
                self.mentions.set(Mentions::new(&self.config.mention_words()));
                let _ = self.net.send(NetCommand::ConfigChanged);
            }
            "enviar" => {
                let text = field(args, "texto");
                if text.trim().is_empty() || self.sending.get() {
                    return Ok(Value::Null);
                }
                self.sending.set(true);
                return self.order(AccountOrder::Send(text));
            }
            "suspender" => return self.order(AccountOrder::Ban { user: args["usuario"].clone(), name: field(args, "nombre"), minutes: Some(10) }),
            "banear" => return self.order(AccountOrder::Ban { user: args["usuario"].clone(), name: field(args, "nombre"), minutes: None }),
            "perdonar" => return self.order(AccountOrder::Unban { user: args["usuario"].clone(), name: field(args, "nombre") }),
            "conectar_oficial" => {
                self.report("oficial", Ok("Se abrió el navegador: iniciá sesión en Kick y aceptá los permisos.".into()));
                return self.order(AccountOrder::RelayLogin);
            }
            "salir_oficial" => {
                self.report("oficial", Ok("Sesión cerrada. El chat vuelve a llegar como antes.".into()));
                return self.order(AccountOrder::RelayLogout);
            }
            "conectar_propia" => {
                self.report("propia", Ok("Se abrió el navegador: dale permiso a la app en Kick.".into()));
                return self.order(AccountOrder::Connect { client_id: field(args, "client_id"), client_secret: field(args, "client_secret") });
            }
            "salir_propia" => {
                self.report("propia", Ok("Cuenta desconectada.".into()));
                return self.order(AccountOrder::Disconnect);
            }
            "copiar_redirect" => copy(REDIRECT)?,
            "niveles" | "elegidas" => {
                let (mut style, on) = (self.style.get(), args["valor"].as_bool().unwrap_or(false));
                if name == "niveles" {
                    style.show_levels = on;
                } else {
                    style.only_chosen = on;
                }
                self.save_style(style)?;
            }
            "elegir_insignia" => {
                let (role, _) = BADGE_ROLES.iter().find(|(role, _)| Some(*role) == args["rol"].as_str()).ok_or("Esa insignia no existe")?;
                let mail = self.badge_pick.clone();
                std::thread::spawn(move || {
                    if let Some(path) = rfd::FileDialog::new().set_title("Elegir insignia").add_filter("Imágenes", &BADGE_EXT).pick_file() {
                        mail.put((role, path));
                    }
                });
            }
            "quitar_insignia" => {
                let mut style = self.style.get();
                if style.custom.remove(args["rol"].as_str().unwrap_or("")).is_some() {
                    self.save_style(style)?;
                }
            }
            _ => return app.aspecto.act(app, name.strip_prefix("aspecto_").unwrap_or(name), args),
        }
        Ok(Value::Null)
    }

    fn save_accounts(&self, app: &App, args: &Value) -> Result<(), String> {
        let accounts = Accounts { kick: field(args, "kick"), tiktok: field(args, "tiktok"), twitch: field(args, "twitch"), youtube: field(args, "youtube") };
        let saved = self.config.save_accounts(&accounts)?;
        // La primera vez el perfil es el mismo usuario
        let profile = self.config.store.settings()["kick_profile"].as_str().unwrap_or("").trim().to_string();
        if !saved.kick.is_empty() && profile.is_empty() {
            app.ajustes.save_profile(&saved.kick)?;
        }
        self.mentions.set(Mentions::new(&self.config.mention_words()));
        let _ = self.net.send(NetCommand::Reconnect(saved));
        Ok(())
    }

    fn save_filters(&self, args: &Value) -> Result<(), String> {
        let minutes = args["minutos"].as_f64().filter(|m| m.is_finite()).ok_or("Escribí cuántos minutos mostrar.")?;
        let filters = ChatFilters { hide_commands: args["comandos"].as_bool().unwrap_or(false), hidden_users: field(args, "usuarios"), hidden_words: field(args, "palabras") };
        let (saved, _) = self.config.save_chat_filters(&filters, minutes)?;
        self.filters.set(saved);
        let _ = self.net.send(NetCommand::ConfigChanged);
        Ok(())
    }
}

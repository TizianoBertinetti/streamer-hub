//! El hilo de red: arranca el servidor y las plataformas, y le manda a la ventana lo que pasa, en lotes.

use super::*;
use tokio::sync::mpsc::UnboundedSender;

/// Conecta una plataforma a su canal (vacío: queda sin conectar).
fn connect(platform: Platform, bus: &Bus, channel: String, relay: &Option<(String, String)>, own_kick: &str) -> tokio::task::JoinHandle<()> {
    match platform {
        // Con sesión en el relay oficial, el canal propio llega por ahí; uno ajeno, por la conexión pública
        Platform::Kick => {
            let relay = relay.as_ref().filter(|_| !hub::kick::is_foreign(&channel, &[own_kick]));
            bus.update_status(|status| status.kick_channel = relay.is_none().then(|| channel.clone()));
            match relay {
                Some((url, session)) => {
                    let channel = if channel.is_empty() { own_kick.to_string() } else { channel };
                    hub::kick_account::spawn_relay_chat(bus.clone(), url.clone(), session.clone(), channel)
                }
                None => hub::kick::spawn(bus.clone(), channel),
            }
        }
        Platform::Tiktok => hub::tiktok::spawn(bus.clone(), channel),
        Platform::Twitch => hub::twitch::spawn(bus.clone(), channel),
        Platform::Youtube => hub::youtube::spawn(bus.clone(), channel),
    }
}

/// El canal de esa plataforma: la variable de entorno de prueba o el guardado.
fn channel_of(platform: Platform, accounts: &Accounts) -> String {
    let variable = match platform {
        Platform::Kick => "HUB_KICK",
        Platform::Tiktok => "HUB_TIKTOK",
        Platform::Twitch => "HUB_TWITCH",
        Platform::Youtube => "HUB_YOUTUBE",
    };
    std::env::var(variable).ok().filter(|c| !c.is_empty()).unwrap_or_else(|| account_of(platform, accounts).to_string())
}

fn account_of(platform: Platform, accounts: &Accounts) -> &str {
    match platform {
        Platform::Kick => &accounts.kick,
        Platform::Tiktok => &accounts.tiktok,
        Platform::Twitch => &accounts.twitch,
        Platform::Youtube => &accounts.youtube,
    }
}

/// Baja una imagen para la ventana, con un tope para que un link raro no llene la memoria.
async fn fetch_image(http: &reqwest::Client, url: &str) -> Option<Vec<u8>> {
    const MAX_IMAGE: usize = 6 * 1024 * 1024;
    let mut response = http.get(url).send().await.ok()?.error_for_status().ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_IMAGE {
            return None;
        }
    }
    Some(bytes)
}

struct NetState {
    bus: Bus,
    config: Arc<Config>,
    accounts: Accounts,
    relay: Option<(String, String)>,
    own_kick: String,
    connections: Vec<(Platform, tokio::task::JoinHandle<()>)>,
    kick_account: UnboundedSender<hub::kick_account::AccountOrder>,
    alert_sources: UnboundedSender<hub::alert_sources::SourceOrder>,
    mic: hub::mic::MicControl,
    images_http: reqwest::Client,
    chaos_link: Option<UnboundedSender<String>>,
    obs: UnboundedSender<hub::obs::ObsCommand>,
    clip_links: hub::clip_sources::Links,
    hotkeys: Option<hub::hotkeys::HotkeyThread>,
}

impl NetState {
    async fn start(bus: Bus, config: Arc<Config>, media: Option<Arc<AtomicBool>>, pending: &mut Vec<HubEvent>) -> (Self, UnboundedReceiver<Option<(String, String)>>) {
        let failed = hub::server::start(config.clone(), bus.clone()).await;
        pending.push(HubEvent::Server(failed.len() < config.tools.len()));
        pending.extend(failed.iter().map(|problem| HubEvent::Log(format!("× {problem}"))));
        pending.extend(config.moved.iter().cloned().map(HubEvent::Log));
        if !failed.is_empty() {
            pending.push(HubEvent::PortProblems(failed));
        }
        if hub::update::enabled(&config.store.settings()) {
            let bus = bus.clone();
            tokio::spawn(async move {
                if let Some(version) = hub::update::check(env!("CARGO_PKG_VERSION")).await {
                    bus.send_app(HubEvent::NewVersion(version));
                }
            });
        }
        let accounts = config.accounts();
        if accounts.kick.is_empty() && std::env::var("HUB_KICK").is_err() {
            pending.push(HubEvent::Log("※ Sin canal de Kick: cargalo en Chat → Panel".into()));
        }
        let relay_url = config.section("kick_relay", &serde_json::json!({}))["url"].as_str().unwrap_or("").to_string();
        let relay = hub::kick_account::relay_session(config.store.dir(), &relay_url);
        // El nombre de la cuenta del relay, para saber si el canal escrito es el propio
        let own_kick = hub::kick_account::load(config.store.dir()).relay_name;
        let (relay_tx, relay_changed) = unbounded_channel();
        let kick_account = hub::kick_account::spawn(config.store.dir().to_path_buf(), &relay_url, bus.clone(), relay_tx);
        let alert_sources = hub::alert_sources::spawn(config.store.dir().to_path_buf(), bus.clone());
        let whisper = hub::whisper::Whisper::default();
        let mic = {
            let bus = bus.clone();
            hub::mic::spawn(whisper.clone(), move |event| bus.send_app(HubEvent::Mic(event)))
        };
        let connections = Platform::ALL.iter().map(|p| (*p, connect(*p, &bus, channel_of(*p, &accounts), &relay, &own_kick))).collect();
        if let Some(watching) = media {
            let bus = bus.clone();
            hub::nowplaying::watch(watching, move |sessions| bus.send_app(HubEvent::Media(sessions)));
        }
        let images_http = reqwest::Client::builder().user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)").timeout(Duration::from_secs(20)).build().expect("cliente HTTP");
        let obs = {
            let bus = bus.clone();
            hub::obs::spawn(move |event| bus.send_app(HubEvent::Obs(event)))
        };
        let clip_links = {
            let bus = bus.clone();
            hub::clip_sources::Links::new(move |event| bus.send_app(HubEvent::Clip(event)), obs.clone(), whisper.clone(), hub::youtube_upload::YouTube::new(config.store.dir()))
        };
        let hotkeys = {
            let bus = bus.clone();
            hub::hotkeys::spawn(move |event| bus.send_app(HubEvent::Hotkey(event)))
        };
        let state = Self {
            bus,
            config,
            accounts,
            relay,
            own_kick,
            connections,
            kick_account,
            alert_sources,
            mic,
            images_http,
            chaos_link: None,
            obs,
            clip_links,
            hotkeys,
        };
        (state, relay_changed)
    }

    fn on_relay_changed(&mut self, change: Option<(String, String)>) {
        self.relay = change;
        self.own_kick = hub::kick_account::load(self.config.store.dir()).relay_name;
        for (platform, task) in self.connections.iter_mut().filter(|(p, _)| *p == Platform::Kick) {
            task.abort();
            self.bus.set_platform(*platform, false, "");
            *task = connect(*platform, &self.bus, channel_of(*platform, &self.accounts), &self.relay, &self.own_kick);
        }
    }

    fn reconnect(&mut self, saved: Accounts) {
        for (platform, task) in &mut self.connections {
            if account_of(*platform, &saved) != account_of(*platform, &self.accounts) {
                task.abort();
                self.bus.set_platform(*platform, false, "");
                *task = connect(*platform, &self.bus, account_of(*platform, &saved).to_string(), &self.relay, &self.own_kick);
            }
        }
        self.accounts = saved;
    }

    fn set_chaos_link(&mut self, order: hub::chaos::LinkOrder) {
        // Soltar el canal cierra la conexión anterior
        self.chaos_link = None;
        if let hub::chaos::LinkOrder::Start { port, app_connects } = order {
            let (sender, outgoing) = tokio::sync::mpsc::unbounded_channel();
            self.chaos_link = Some(sender);
            let bus = self.bus.clone();
            tokio::spawn(async move {
                let emit = move |event| bus.send_app(HubEvent::Chaos(event));
                if app_connects {
                    hub::chaos::link::connect(port, outgoing, emit).await;
                } else {
                    hub::chaos::link::serve(port, outgoing, emit).await;
                }
            });
        }
    }

    fn spawn_fetch_image(&self, url: String) {
        let (bus, http) = (self.bus.clone(), self.images_http.clone());
        tokio::spawn(async move {
            let bytes = fetch_image(&http, &url).await;
            bus.send_app(HubEvent::Image(url, bytes.map(Arc::new)));
        });
    }

    fn spawn_fetch_profile(&self, username: String) {
        let bus = self.bus.clone();
        tokio::spawn(async move {
            let url = if username.is_empty() { None } else { hub::kick::profile_pic(&username).await };
            bus.send_app(HubEvent::ProfilePic(url.unwrap_or_default()));
        });
    }

    fn spawn_probe_kick(&self, username: String) {
        let bus = self.bus.clone();
        tokio::spawn(async move {
            let found = hub::kick::channel_exists(&username).await;
            bus.send_app(HubEvent::KickProbe(username, found));
        });
    }

    fn handle_command(&mut self, command: NetCommand, pending: &mut Vec<HubEvent>) {
        match command {
            NetCommand::Reconnect(saved) => self.reconnect(saved),
            NetCommand::Mic(order) => self.mic.send(order),
            NetCommand::AiPlayed(id, result) => self.bus.send_app(HubEvent::AiChar(hub::aichar::AiEvent::Played(id, result))),
            NetCommand::KickAccount(order) => {
                let _ = self.kick_account.send(order);
            }
            NetCommand::AlertSource(order) => {
                let _ = self.alert_sources.send(order);
            }
            NetCommand::FetchImage(url) => self.spawn_fetch_image(url),
            NetCommand::FetchProfile(username) => self.spawn_fetch_profile(username),
            NetCommand::ProbeKick(username) => self.spawn_probe_kick(username),
            NetCommand::ConfigChanged => self.bus.emit_overlays("config_changed", &()),
            NetCommand::OverlayState(event, state) => self.bus.set_overlay_state(event, state),
            NetCommand::OverlayTheme(settings) => self.bus.set_overlay_theme(settings),
            NetCommand::OverlayEvent(event, data) => self.bus.emit_overlays(event, &data),
            NetCommand::AiLlm { id, cfg, system, messages } => {
                let bus = self.bus.clone();
                tokio::spawn(async move {
                    let reply = hub::aichar_llm::complete(&cfg, &system, &messages).await;
                    bus.send_app(HubEvent::AiChar(hub::aichar::AiEvent::Llm(id, reply)));
                });
            }
            NetCommand::AiTest(cfg) => {
                let bus = self.bus.clone();
                tokio::spawn(async move {
                    let question = [hub::aichar_llm::Turn { assistant: false, text: "Decí «hola».".to_string() }];
                    let reply = hub::aichar_llm::complete(&cfg, "Contestá con una sola palabra.", &question).await;
                    bus.send_app(HubEvent::AiChar(hub::aichar::AiEvent::Test(reply)));
                });
            }
            NetCommand::AiCore(root) => {
                let bus = self.bus.clone();
                tokio::spawn(async move {
                    let result = hub::aichar::download_cubism_core(root).await;
                    bus.send_app(HubEvent::AiChar(hub::aichar::AiEvent::Core(result)));
                });
            }
            NetCommand::Clipper(order) => self.clip_links.handle(order),
            NetCommand::NeuralDownload(key) => {
                let bus = self.bus.clone();
                tokio::spawn(async move {
                    let progress = bus.clone();
                    let result = hub::tts_external::download_neural(key, move |f| progress.send_app(HubEvent::Neural(hub::tts_external::NeuralEvent::Progress(f)))).await;
                    bus.send_app(HubEvent::Neural(hub::tts_external::NeuralEvent::Done(result)));
                });
            }
            NetCommand::Obs(command) => {
                let _ = self.obs.send(command);
            }
            NetCommand::Hotkeys(bindings) => {
                if let Some(thread) = &self.hotkeys {
                    thread.sync(bindings);
                }
            }
            NetCommand::ChaosLink(order) => self.set_chaos_link(order),
            NetCommand::ChaosSend(text) => {
                if let Some(link) = &self.chaos_link {
                    let _ = link.send(text);
                }
            }
            NetCommand::VideoJob(job) => {
                let bus = self.bus.clone();
                tokio::spawn(async move { bus.send_app(HubEvent::Video(hub::videoshare::run_job(job).await)) });
            }
            NetCommand::LoadEmotes(generation, sources) => {
                let bus = self.bus.clone();
                tokio::spawn(async move {
                    let results = hub::emotes::fetch_all(sources).await;
                    bus.send_app(HubEvent::Emotes(generation, results));
                });
            }
            NetCommand::AlertsChanged => self.bus.emit_overlays("alerts_config", &self.config.alerts_config()),
            NetCommand::TestAlert(event) => self.bus.alert(event, false),
            NetCommand::BackupNotice(ok, content) => pending.push(HubEvent::BackupNotice(ok, content)),
        }
    }
}

/// Hilo de red: arranca el servidor y las plataformas, y manda los eventos del bus a la ventana en lotes.
pub fn network(
    emit: Box<dyn Fn(Vec<HubEvent>) + Send>,
    config: Result<Arc<Config>, String>,
    tts_commands: UnboundedReceiver<TtsCommand>,
    mut net: UnboundedReceiver<NetCommand>,
    media: Option<Arc<AtomicBool>>,
) {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime de tokio");
    rt.block_on(async move {
        let bus = Bus::new();
        let mut rx = bus.subscribe();
        let config = match config {
            Ok(c) => c,
            Err(e) => {
                emit(vec![HubEvent::Server(false), HubEvent::Log(format!("× {e}"))]);
                return;
            }
        };
        let mut flush = tokio::time::interval(Duration::from_millis(100));
        let mut second = tokio::time::interval(Duration::from_secs(1));
        let mut quarter = tokio::time::interval(Duration::from_millis(250));
        let mut video = tokio::time::interval(Duration::from_millis(33));
        video.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut pending: Vec<HubEvent> = Vec::new();
        let _tts = tts_service::spawn(bus.clone(), config.clone(), tts_commands);
        let (mut state, mut relay_changed) = NetState::start(bus, config, media, &mut pending).await;
        loop {
            tokio::select! {
                ev = rx.recv() => match ev {
                    Ok(ev) => pending.push(ev),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        pending.push(HubEvent::Log(format!("△ La ventana se atrasó: se saltearon {n} eventos")));
                    }
                    Err(_) => break,
                },
                Some(change) = relay_changed.recv() => state.on_relay_changed(change),
                Some(command) = net.recv() => state.handle_command(command, &mut pending),
                _ = second.tick() => pending.push(HubEvent::Tick),
                _ = quarter.tick() => pending.push(HubEvent::FastTick),
                _ = video.tick() => {
                    if hub::clip_player::take_dirty() {
                        emit(vec![HubEvent::VideoTick]);
                    }
                }
                _ = flush.tick() => {
                    if !pending.is_empty() {
                        emit(std::mem::take(&mut pending));
                    }
                }
            }
        }
    });
}

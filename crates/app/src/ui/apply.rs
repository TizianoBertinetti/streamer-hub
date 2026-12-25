//! Aplicación de lotes de eventos del bus sobre el estado de la ventana.

use super::*;

#[derive(Default)]
struct Batch {
    chats: Vec<Row>,
    logs: Vec<String>,
    alert_logs: Vec<String>,
    status: Option<PlatformStatus>,
    tts: Option<TtsState>,
    tts_logs: Vec<String>,
    chat_count: u64,
}

impl Ui {
    /// Aplica un lote de eventos del bus (una sola reconstrucción por lote).
    pub(crate) fn apply(&self, batch: Vec<HubEvent>) {
        let mut acc = Batch::default();
        for ev in batch {
            self.apply_event(ev, &mut acc);
        }
        self.sync_pages();
        self.flush_batch(acc);
    }

    fn apply_event(&self, ev: HubEvent, acc: &mut Batch) {
        match ev {
            HubEvent::Chat(m) => self.apply_chat(m, acc),
            HubEvent::Alert(a, in_chat) => self.apply_alert(a, in_chat, acc),
            HubEvent::Status(s) => acc.status = Some(s),
            HubEvent::Log(l) => acc.logs.push(l),
            HubEvent::Server(up) => self.apply_server(up),
            HubEvent::PortProblems(problems) => self.port_problems.set(problems),
            HubEvent::NewVersion(version) => self.new_version.set(Some(version)),
            HubEvent::Video(result) => {
                if let Some(page) = &self.videoshare {
                    page.job_done(result);
                }
            }
            HubEvent::Overlay(event, data) => {
                if let (Some(page), "videoshare_ended") = (&self.videoshare, event) {
                    page.ended(&data);
                }
                if let (Some(page), "aichar_done") = (&self.aichar, event) {
                    page.overlay_done(&data);
                }
            }
            HubEvent::Tick => self.tick(),
            HubEvent::AiChar(event) => {
                if let Some(page) = &self.aichar {
                    page.on_event(event);
                }
            }
            HubEvent::Neural(event) => self.voices_add.on_event(self, event),
            HubEvent::Mic(event) => self.apply_mic(event),
            HubEvent::KickAccount(event) => {
                if let Some(page) = &self.chatmod {
                    page.on_event(event);
                }
            }
            HubEvent::AlertSource(event) => {
                if let Some(form) = &self.alerts {
                    form.on_source(event);
                }
            }
            HubEvent::Image(url, bytes) => self.images.loaded(url, bytes.as_ref().map(|b| b.as_slice())),
            HubEvent::ProfilePic(url) => self.avatar.set(url),
            HubEvent::KickProbe(user, found) => tour::on_probe(&user, found),
            HubEvent::Clip(event) => {
                if let Some(page) = &self.clipper {
                    page.on_event(event);
                }
            }
            HubEvent::Obs(event) => self.apply_obs(event),
            HubEvent::Hotkey(event) => {
                if let Some(page) = &self.deck {
                    page.on_hotkey(event);
                }
            }
            HubEvent::Chaos(event) => {
                if let Some(page) = &self.chaos {
                    page.on_link(event);
                }
            }
            HubEvent::VideoTick => {
                if let Some(page) = &self.clipper {
                    page.video_tick();
                }
            }
            HubEvent::FastTick => self.fast_tick(),
            HubEvent::Emotes(generation, results) => {
                if let Some(page) = &self.emotes {
                    page.loaded(generation, results);
                    if let Some(points) = &self.points {
                        points.casino.borrow_mut().emotes = page.pool();
                    }
                }
            }
            HubEvent::Media(sessions) => {
                if let Some(page) = &self.nowplaying {
                    page.set_sessions(sessions);
                }
            }
            HubEvent::BackupNotice(ok, content) => {
                if let Ok(form) = &self.settings {
                    form.backup_notice(ok, content);
                }
            }
            HubEvent::Tts(s) => acc.tts = Some(s),
            HubEvent::TtsLog(l) => acc.tts_logs.push(l),
        }
    }

    fn apply_chat(&self, message: ChatMessage, acc: &mut Batch) {
        acc.chat_count += 1;
        self.feed_chat(&message);
        acc.chats.push(Row::Chat(message));
    }

    fn apply_alert(&self, alert: Alert, in_chat: bool, acc: &mut Batch) {
        self.feed_alert(&alert);
        let line = format!("＋ [{}] {} {}: {}", alert.platform, alert.kind, alert.username, alert.title);
        acc.alert_logs.push(line.clone());
        acc.logs.push(line);
        if in_chat {
            acc.chats.push(Row::Alert(alert));
        }
    }

    fn apply_server(&self, up: bool) {
        self.server.set(Some(up));
        if let Some(page) = &self.videoshare {
            page.set_connected(up);
        }
    }

    fn apply_mic(&self, event: hub::mic::MicEvent) {
        if matches!(event, hub::mic::MicEvent::Installed(Ok(()))) {
            self.found.set(requirements::detect());
        }
        if let Some(page) = &self.aichar {
            page.on_mic(event);
        }
    }

    fn apply_obs(&self, event: hub::obs::ObsEvent) {
        if let Some(page) = &self.clipper {
            page.on_obs(&event);
        }
        if let Some(page) = &self.deck {
            page.on_obs(event);
        }
    }

    fn tick(&self) {
        self.clock.update(|c| *c += 1);
        if let Some(page) = &self.community {
            page.tick();
        }
        if let Some(page) = &self.points {
            page.tick();
        }
        if let Some(page) = &self.commands {
            page.tick();
        }
        if let Some(page) = &self.kickplays {
            page.tick();
        }
        if let Some(page) = &self.aichar {
            page.tick();
        }
        if let Some(page) = &self.clipper {
            page.tick();
        }
    }

    fn fast_tick(&self) {
        if let Some(page) = &self.clipper {
            let open = tools::tools().nth(self.tool.peek()).is_some_and(|t| t.key == "clipper");
            page.fast_tick(open, self.look.window.borrow().as_ref());
        }
        if let Some(page) = &self.deck {
            page.fast_tick();
        }
        if let Some(page) = &self.chaos {
            page.fast_tick();
        }
        if let Some(page) = &self.points {
            page.fast_tick();
        }
        if let Some(page) = &self.emotes {
            page.fast_tick();
        }
        if let Some(page) = &self.videoshare {
            page.fast_tick();
        }
    }

    fn sync_pages(&self) {
        if let Some(page) = &self.subathon {
            page.sync();
        }
        // Antes que «Ahora suena», que muestra el pedido en curso
        if let Some(page) = &self.videoshare {
            page.sync();
            if let Some(nowplaying) = &self.nowplaying {
                nowplaying.engine.borrow_mut().set_request(page.track(), hub::summary::now_secs());
            }
        }
        if let Some(page) = &self.nowplaying {
            page.sync();
        }
        if let Some(page) = &self.themes {
            page.sync();
        }
        deck_page::sync(self);
        if let Some(page) = &self.chatmod {
            page.sync();
        }
        if let Some(form) = &self.alerts {
            form.sync();
        }
        if let Some(page) = &self.clipper {
            page.sync();
        }
        if let Some(page) = &self.aichar {
            page.sync(self);
        }
        if let Some(page) = &self.community {
            page.sync();
            if let Some(points) = &self.points {
                points.reward_prediction(page.engine.borrow_mut().take_hits());
            }
        }
        if let Some(page) = &self.points {
            page.sync();
        }
        if let Some(page) = &self.commands {
            page.sync();
        }
        if let Some(page) = &self.emotes {
            page.sync();
        }
        if let Some(page) = &self.kickplays {
            page.sync();
        }
        if let Some(page) = &self.chaos {
            page.sync();
            if let Some(community) = &self.community {
                // Con una votación abierta, los números del chat son votos del Chaos
                community.engine.borrow_mut().numbers_blocked = page.voting();
            }
        }
    }

    fn flush_batch(&self, acc: Batch) {
        if !acc.chats.is_empty() {
            self.chat.update(|list| {
                list.extend(acc.chats);
                let extra = list.len().saturating_sub(MAX_CHAT);
                list.drain(..extra);
            });
            self.received.update(|r| *r += acc.chat_count);
        }
        if !acc.logs.is_empty() {
            self.log.update(|list| {
                list.extend(acc.logs);
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
        if !acc.alert_logs.is_empty() {
            self.alert_count.update(|n| *n += acc.alert_logs.len());
            self.alert_log.update(|list| {
                list.extend(acc.alert_logs);
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
        if let Some(s) = acc.status {
            if let Some(page) = &self.chatmod {
                page.on_status(s.kick && s.kick_user_id.is_some());
            }
            self.status.set(s);
        }
        if let Some(s) = acc.tts {
            self.tts_form.sync(&s);
            self.tts.set(s);
        }
        if !acc.tts_logs.is_empty() {
            self.tts_log.update(|list| {
                list.extend(acc.tts_logs);
                let extra = list.len().saturating_sub(MAX_LOG);
                list.drain(..extra);
            });
        }
    }
}

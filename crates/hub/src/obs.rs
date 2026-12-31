//! Cliente de OBS Studio (obs-websocket v5) para el Control Deck (`app/obs_client.py`).
//! Corre en su propia tarea: las órdenes se atienden de a una y la ventana nunca espera a OBS.

use crate::deck::Order;
use base64::Engine as _;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::time::{interval, sleep_until, timeout, Instant, MissedTickBehavior};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const WAIT: Duration = Duration::from_secs(3);
const HEALTH: Duration = Duration::from_secs(10);
const BACKOFF_START: f64 = 3.0;
const BACKOFF_MAX: f64 = 15.0;

#[derive(Debug, Clone, PartialEq)]
pub enum ObsCommand {
    Connect { host: String, port: u16, password: String },
    Disconnect,
    Refresh,
    SetAutoReconnect(bool),
    Run(Order),
    /// Vuelve atrás lo que hizo una regla (lo manda la propia tarea, con el número del pedido).
    Revert(String, u64),
    /// Preguntar si el replay buffer está encendido.
    ReplayStatus,
    StartReplay,
    /// Escuchar (o no) el volumen de los micrófonos. Se recuerda aunque OBS no esté conectado.
    Listen(bool),
    /// Un segundo de volumen (lo manda la propia tarea).
    Levels(Vec<(f64, f64)>),
    /// Terminó un `ReplayClip` (lo manda la propia tarea).
    ReplayDone(String, Result<(PathBuf, f64), String>),
    /// Guardar el replay y cortar la parte de un momento (horas reales).
    ReplayClip { moment: String, start: f64, end: f64, dest: PathBuf, thumb_at: f64, delete_replay: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub enum ObsEvent {
    Connection(bool, String),
    Data { scenes: Vec<String>, sources: BTreeMap<String, Vec<String>>, inputs: Vec<String> },
    Done(bool, String),
    /// `None`: OBS no tiene replay buffer.
    Replay(Option<bool>),
    /// El volumen de los micrófonos: `[(hora real, dB)]` cada medio segundo.
    Levels(Vec<(f64, f64)>),
    ReplayClip(String, Result<(PathBuf, f64), String>),
}

/// La respuesta al desafío de OBS cuando tiene contraseña.
pub fn auth_string(password: &str, salt: &str, challenge: &str) -> String {
    let code = base64::engine::general_purpose::STANDARD;
    let secret = code.encode(Sha256::digest(format!("{password}{salt}")));
    code.encode(Sha256::digest(format!("{secret}{challenge}")))
}

/// Los medidores de volumen llegan 20 veces por segundo: solo se piden en la conexión que escucha.
const METERS: u64 = 1 << 16;

/// La energía del micrófono que más suena en un aviso de los medidores. Sin micrófonos conocidos, la de cualquier entrada.
fn mic_energy(event: &Value, mics: &[String]) -> Option<f64> {
    if event["op"] != 5 || event["d"]["eventType"] != "InputVolumeMeters" {
        return None;
    }
    let inputs = event["d"]["eventData"]["inputs"].as_array()?;
    let energy = |input: &Value| input["inputLevelsMul"].as_array().into_iter().flatten().filter_map(|channel| channel[0].as_f64()).map(|m| m * m).fold(0.0, f64::max);
    let chosen = inputs.iter().filter(|i| mics.is_empty() || i["inputName"].as_str().is_some_and(|n| mics.iter().any(|m| m == n)));
    Some(chosen.map(energy).fold(0.0, f64::max))
}

/// Junta los avisos en un punto cada medio segundo y los suelta de a segundos enteros.
#[derive(Default)]
struct Meter {
    half: i64,
    sum: f64,
    count: u32,
    points: Vec<(f64, f64)>,
}

impl Meter {
    fn add(&mut self, now: f64, energy: f64) -> Option<Vec<(f64, f64)>> {
        let half = (now * 2.0).floor() as i64;
        let mut out = None;
        if half != self.half && self.count > 0 {
            let db = 10.0 * (self.sum / f64::from(self.count)).max(1e-9).log10();
            self.points.push((self.half as f64 / 2.0, db));
            (self.sum, self.count) = (0.0, 0);
            if half / 2 != self.half / 2 {
                out = Some(std::mem::take(&mut self.points));
            }
        }
        self.half = half;
        self.sum += energy;
        self.count += 1;
        out
    }
}

/// Escucha los micrófonos por una conexión aparte, hasta que la corten.
async fn listen(host: String, port: u16, password: String, again: UnboundedSender<ObsCommand>) {
    loop {
        if let Ok(mut conn) = Conn::open_with(&host, port, &password, METERS).await {
            let asked = conn.request("GetInputList", json!({ "inputKind": "wasapi_input_capture" })).await.unwrap_or_default();
            let mics = names(&asked["inputs"], "inputName");
            let mut meter = Meter::default();
            while let Ok(event) = conn.receive().await {
                let Some(energy) = mic_energy(&event, &mics) else { continue };
                if let Some(points) = meter.add(crate::summary::now_secs(), energy) {
                    if again.send(ObsCommand::Levels(points)).is_err() {
                        return;
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

fn names(list: &Value, key: &str) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(|item| item[key].as_str()).map(str::to_string).collect()
}

struct Conn {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    next_id: u64,
}

impl Conn {
    async fn receive(&mut self) -> Result<Value, String> {
        loop {
            let message = timeout(WAIT, self.socket.next()).await.map_err(|_| "OBS no contestó".to_string())?;
            match message {
                Some(Ok(Message::Text(text))) => return serde_json::from_str(text.as_str()).map_err(|e| e.to_string()),
                Some(Ok(Message::Close(frame))) => {
                    let reason = frame.map(|f| f.reason.to_string()).filter(|r| !r.is_empty());
                    return Err(reason.unwrap_or_else(|| "OBS cerró la conexión".to_string()));
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e.to_string()),
                None => return Err("OBS cerró la conexión".to_string()),
            }
        }
    }

    async fn open(host: &str, port: u16, password: &str) -> Result<Conn, String> {
        Self::open_with(host, port, password, 0).await
    }

    async fn open_with(host: &str, port: u16, password: &str, events: u64) -> Result<Conn, String> {
        let url = format!("ws://{host}:{port}");
        let (socket, _) = timeout(WAIT, tokio_tungstenite::connect_async(url.as_str())).await.map_err(|_| "OBS no contestó".to_string())?.map_err(|e| e.to_string())?;
        let mut conn = Conn { socket, next_id: 0 };
        let hello = conn.receive().await?;
        let mut identify = json!({ "rpcVersion": 1, "eventSubscriptions": events });
        let challenge = &hello["d"]["authentication"];
        if challenge.is_object() {
            if password.is_empty() {
                return Err("OBS pide contraseña".to_string());
            }
            identify["authentication"] = json!(auth_string(password, challenge["salt"].as_str().unwrap_or(""), challenge["challenge"].as_str().unwrap_or("")));
        }
        conn.socket.send(Message::text(json!({ "op": 1, "d": identify }).to_string())).await.map_err(|e| e.to_string())?;
        let identified = conn.receive().await.map_err(|e| if challenge.is_object() { format!("{e} (revisá la contraseña)") } else { e })?;
        if identified["op"] != 2 {
            return Err("OBS rechazó la conexión".to_string());
        }
        Ok(conn)
    }

    async fn request(&mut self, kind: &str, data: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id.to_string();
        let payload = json!({ "op": 6, "d": { "requestType": kind, "requestId": id, "requestData": data } });
        self.socket.send(Message::text(payload.to_string())).await.map_err(|e| e.to_string())?;
        loop {
            let reply = self.receive().await?;
            if reply["op"] != 7 || reply["d"]["requestId"] != id.as_str() {
                continue;
            }
            let status = &reply["d"]["requestStatus"];
            if status["result"] == true {
                return Ok(reply["d"]["responseData"].clone());
            }
            return Err(status["comment"].as_str().map_or_else(|| format!("código {}", status["code"]), str::to_string));
        }
    }

    async fn data(&mut self) -> Result<ObsEvent, String> {
        let mut scenes = names(&self.request("GetSceneList", json!({})).await?["scenes"], "sceneName");
        // OBS las manda de abajo hacia arriba
        scenes.reverse();
        let mut sources = BTreeMap::new();
        for scene in &scenes {
            let items = self.request("GetSceneItemList", json!({ "sceneName": scene })).await?;
            sources.insert(scene.clone(), names(&items["sceneItems"], "sourceName"));
        }
        let inputs = names(&self.request("GetInputList", json!({})).await?["inputs"], "inputName");
        Ok(ObsEvent::Data { scenes, sources, inputs })
    }

    async fn item_id(&mut self, scene: &str, source: &str) -> Result<Value, String> {
        let reply = self.request("GetSceneItemId", json!({ "sceneName": scene, "sourceName": source })).await?;
        Ok(reply["sceneItemId"].clone())
    }

    async fn show(&mut self, scene: &str, source: &str, visible: Option<bool>) -> Result<String, String> {
        let id = self.item_id(scene, source).await?;
        let next = match visible {
            Some(visible) => visible,
            None => self.request("GetSceneItemEnabled", json!({ "sceneName": scene, "sceneItemId": id })).await?["sceneItemEnabled"] != true,
        };
        self.request("SetSceneItemEnabled", json!({ "sceneName": scene, "sceneItemId": id, "sceneItemEnabled": next })).await?;
        Ok(format!("Fuente «{source}» {} en «{scene}»", if next { "visible" } else { "oculta" }))
    }

    async fn simple(&mut self, kind: &str, done: &str) -> Result<String, String> {
        self.request(kind, json!({})).await?;
        Ok(done.to_string())
    }

    async fn perform(&mut self, order: &Order) -> Result<String, String> {
        let text = |key: &str| order.params[key].as_str().unwrap_or("").trim().to_string();
        let (scene, source, input) = (text("scene_name"), text("source_name"), text("input_name"));
        let action = order.action.as_str();
        if action == "obs.set_scene" && scene.is_empty() {
            return Err("Falta elegir la escena".to_string());
        }
        if matches!(action, "obs.toggle_source" | "obs.show_source" | "obs.hide_source") && (scene.is_empty() || source.is_empty()) {
            return Err("Falta elegir la escena o la fuente".to_string());
        }
        if matches!(action, "obs.toggle_audio_mute" | "obs.mute_audio" | "obs.unmute_audio") && input.is_empty() {
            return Err("Falta elegir la entrada de audio".to_string());
        }
        let active = |reply: &Value, on: &str, off: &str| if reply["outputActive"] == true { on.to_string() } else { off.to_string() };
        match action {
            "obs.set_scene" => {
                self.request("SetCurrentProgramScene", json!({ "sceneName": scene })).await?;
                Ok(format!("Escena cambiada a «{scene}»"))
            }
            "obs.toggle_source" => self.show(&scene, &source, None).await,
            "obs.show_source" => self.show(&scene, &source, Some(true)).await,
            "obs.hide_source" => self.show(&scene, &source, Some(false)).await,
            "obs.toggle_audio_mute" => {
                let reply = self.request("ToggleInputMute", json!({ "inputName": input })).await?;
                Ok(format!("«{input}» {}", if reply["inputMuted"] == true { "silenciado" } else { "activo" }))
            }
            "obs.mute_audio" | "obs.unmute_audio" => {
                let muted = action == "obs.mute_audio";
                self.request("SetInputMute", json!({ "inputName": input, "inputMuted": muted })).await?;
                Ok(format!("«{input}» {}", if muted { "silenciado" } else { "activo" }))
            }
            "obs.toggle_stream" => Ok(active(&self.request("ToggleStream", json!({})).await?, "Transmisión iniciada", "Transmisión cortada")),
            "obs.start_stream" => self.simple("StartStream", "Transmisión iniciada").await,
            "obs.stop_stream" => self.simple("StopStream", "Transmisión cortada").await,
            "obs.toggle_record" => Ok(active(&self.request("ToggleRecord", json!({})).await?, "Grabación iniciada", "Grabación detenida")),
            "obs.start_record" => self.simple("StartRecord", "Grabación iniciada").await,
            "obs.stop_record" => self.simple("StopRecord", "Grabación detenida").await,
            "obs.save_replay_buffer" => self.simple("SaveReplayBuffer", "Búfer de repetición guardado").await,
            other => Err(format!("Acción desconocida «{other}»")),
        }
    }

    async fn last_replay(&mut self) -> String {
        self.request("GetLastReplayBufferReplay", json!({})).await.ok().and_then(|r| r["savedReplayPath"].as_str().map(str::to_string)).unwrap_or_default()
    }

    /// Guarda el replay de OBS, espera el archivo y corta la parte del momento.
    async fn replay_clip(&mut self, start: f64, end: f64, dest: PathBuf, thumb_at: f64, delete_replay: bool) -> Result<(PathBuf, f64), String> {
        let before = self.last_replay().await;
        let saved_at = crate::summary::now_secs();
        self.request("SaveReplayBuffer", json!({})).await?;
        let mut found = None;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let path = self.last_replay().await;
            let size = std::fs::metadata(&path).map(|m| m.len()).ok();
            if path.is_empty() || path == before || size.is_none() {
                continue;
            }
            tokio::time::sleep(Duration::from_millis(600)).await;
            if std::fs::metadata(&path).map(|m| m.len()).ok() == size {
                found = Some(PathBuf::from(path));
                break;
            }
        }
        let replay = found.ok_or_else(|| "OBS no avisó dónde guardó el replay".to_string())?;
        tokio::task::spawn_blocking(move || {
            let length = crate::clip_sources::probe(&replay).duration;
            if length <= 0.0 {
                return Err("no se pudo leer el replay de OBS".to_string());
            }
            let offset = length - (saved_at - start);
            crate::clip_sources::cut_copy(&replay, &dest, offset.max(0.0), end - start + offset.min(0.0))?;
            if delete_replay {
                let _ = std::fs::remove_file(&replay);
            }
            Ok(crate::clip_sources::finish_clip(&dest, thumb_at))
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    }

    /// Lo que deshace una regla pasado su tiempo.
    async fn revert_of(&mut self, order: &Order) -> Option<Order> {
        if order.revert <= 0.0 {
            return None;
        }
        let label = Some(format!("{} (revertida)", order.label.as_deref().unwrap_or("Regla")));
        match order.action.as_str() {
            "obs.set_scene" => {
                let scene = self.request("GetCurrentProgramScene", json!({})).await.ok()?["currentProgramSceneName"].as_str()?.to_string();
                Some(Order { action: order.action.clone(), params: json!({ "scene_name": scene }), label, revert: 0.0 })
            }
            "obs.show_source" => Some(Order { action: "obs.hide_source".to_string(), params: order.params.clone(), label, revert: 0.0 }),
            _ => None,
        }
    }
}

struct Worker<F: Fn(ObsEvent)> {
    emit: F,
    conn: Option<Conn>,
    target: Option<(String, u16, String)>,
    auto: bool,
    backoff: f64,
    retry: Option<Instant>,
    /// Para no repetir el mismo error en cada reintento.
    last_error: String,
    again: UnboundedSender<ObsCommand>,
    /// Lo que falta deshacer, por escena o por fuente: el número dice cuál es el último pedido.
    reverts: HashMap<String, (u64, Order)>,
    revert_id: u64,
    /// Turno para guardar replays.
    replays: Arc<tokio::sync::Mutex<()>>,
    /// Si hay que escuchar los micrófonos, y la tarea que lo hace mientras OBS está conectado.
    listening: bool,
    listener: Option<tokio::task::JoinHandle<()>>,
}

/// Qué deshace una orden: la escena es una sola; las fuentes, cada una por su lado.
fn revert_key(order: &Order) -> String {
    match order.action.as_str() {
        "obs.set_scene" => "escena".to_string(),
        _ => format!("fuente|{}|{}", order.params["scene_name"].as_str().unwrap_or(""), order.params["source_name"].as_str().unwrap_or("")),
    }
}

impl<F: Fn(ObsEvent)> Worker<F> {
    /// Prende o corta la escucha según lo pedido y si hay conexión.
    fn update_listener(&mut self) {
        let target = self.target.clone().filter(|_| self.listening && self.conn.is_some());
        match (target, &self.listener) {
            (Some((host, port, password)), None) => self.listener = Some(tokio::spawn(listen(host, port, password, self.again.clone()))),
            (None, Some(task)) => {
                task.abort();
                self.listener = None;
            }
            _ => {}
        }
    }

    fn schedule_retry(&mut self) {
        if self.auto && self.target.is_some() {
            self.retry = Some(Instant::now() + Duration::from_secs_f64(self.backoff));
            self.backoff = (self.backoff * 1.5).min(BACKOFF_MAX);
        }
    }

    async fn refresh(&mut self) {
        let Some(conn) = self.conn.as_mut() else { return };
        match conn.data().await {
            Ok(data) => (self.emit)(data),
            Err(e) => (self.emit)(ObsEvent::Done(false, format!("No se pudieron leer los datos de OBS: {e}"))),
        }
    }

    async fn attempt(&mut self) {
        self.retry = None;
        let Some((host, port, password)) = self.target.clone() else { return };
        match Conn::open(&host, port, &password).await {
            Ok(conn) => {
                self.conn = Some(conn);
                self.backoff = BACKOFF_START;
                self.last_error.clear();
                self.update_listener();
                (self.emit)(ObsEvent::Connection(true, "Conectado a OBS Studio".to_string()));
                self.refresh().await;
            }
            Err(e) => {
                let message = format!("No se pudo conectar a OBS: {e}");
                if message != self.last_error {
                    self.last_error = message.clone();
                    (self.emit)(ObsEvent::Connection(false, message));
                }
                self.schedule_retry();
            }
        }
    }

    fn lost(&mut self) {
        self.conn = None;
        self.update_listener();
        self.backoff = BACKOFF_START;
        (self.emit)(ObsEvent::Connection(false, "Se perdió la conexión con OBS".to_string()));
        self.schedule_retry();
    }

    async fn run_order(&mut self, order: Order) {
        let prefix = order.label.as_ref().map_or_else(String::new, |label| format!("[{label}] "));
        let Some(conn) = self.conn.as_mut() else {
            (self.emit)(ObsEvent::Done(false, format!("{prefix}OBS no está conectado")));
            return;
        };
        // Si ya hay algo por deshacer, se vuelve a lo del principio y no a lo que puso la regla anterior
        let key = revert_key(&order);
        let revert = match self.reverts.get(&key) {
            Some((_, first)) if order.revert > 0.0 => Some(first.clone()),
            _ => conn.revert_of(&order).await,
        };
        let result = conn.perform(&order).await;
        let ok = result.is_ok();
        (self.emit)(ObsEvent::Done(ok, format!("{prefix}{}", result.unwrap_or_else(|e| e))));
        if let Some(revert) = revert.filter(|_| ok) {
            self.revert_id += 1;
            let id = self.revert_id;
            self.reverts.insert(key.clone(), (id, revert));
            let (again, delay) = (self.again.clone(), Duration::from_secs_f64(order.revert));
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                let _ = again.send(ObsCommand::Revert(key, id));
            });
        }
    }

    async fn handle(&mut self, command: ObsCommand) {
        match command {
            ObsCommand::Connect { host, port, password } => {
                self.conn = None;
                self.update_listener();
                self.target = Some((host, port, password));
                self.backoff = BACKOFF_START;
                self.last_error.clear();
                self.attempt().await;
            }
            ObsCommand::Disconnect => {
                self.conn = None;
                self.update_listener();
                self.target = None;
                self.retry = None;
                (self.emit)(ObsEvent::Connection(false, "Desconectado a mano".to_string()));
            }
            ObsCommand::Refresh => self.refresh().await,
            ObsCommand::SetAutoReconnect(auto) => {
                self.auto = auto;
                if !auto {
                    self.retry = None;
                } else if self.conn.is_none() {
                    self.schedule_retry();
                }
            }
            ObsCommand::Run(order) => self.run_order(order).await,
            ObsCommand::Revert(key, id) => {
                // Otra regla pidió lo mismo mientras tanto: deshace la última
                if self.reverts.get(&key).is_some_and(|(last, _)| *last == id) {
                    if let Some((_, order)) = self.reverts.remove(&key) {
                        self.run_order(order).await;
                    }
                }
            }
            ObsCommand::ReplayStatus => {
                let Some(conn) = self.conn.as_mut() else { return };
                let active = conn.request("GetReplayBufferStatus", json!({})).await.ok().map(|r| r["outputActive"] == true);
                (self.emit)(ObsEvent::Replay(active));
            }
            ObsCommand::Listen(on) => {
                self.listening = on;
                self.update_listener();
            }
            // Puede quedar uno en camino después de apagar la escucha
            ObsCommand::Levels(points) if self.listening => (self.emit)(ObsEvent::Levels(points)),
            ObsCommand::Levels(_) => {}
            ObsCommand::StartReplay => {
                let result = match self.conn.as_mut() {
                    Some(conn) => conn.simple("StartReplayBuffer", "Búfer de repetición encendido").await,
                    None => Err("OBS no está conectado".to_string()),
                };
                let ok = result.is_ok();
                (self.emit)(ObsEvent::Done(ok, result.unwrap_or_else(|e| format!("No se pudo encender el búfer: {e}"))));
            }
            ObsCommand::ReplayClip { moment, start, end, dest, thumb_at, delete_replay } => {
                let Some((host, port, password)) = self.target.clone().filter(|_| self.conn.is_some()) else {
                    (self.emit)(ObsEvent::ReplayClip(moment, Err("OBS no está conectado".to_string())));
                    return;
                };
                // OBS puede tardar 20 segundos en escribir el archivo: va por su propia conexión, para que las
                // escenas y las fuentes sigan respondiendo. De a uno, porque se reconoce por ser el último replay.
                let (again, turn) = (self.again.clone(), self.replays.clone());
                tokio::spawn(async move {
                    let _turn = turn.lock().await;
                    let result = match Conn::open(&host, port, &password).await {
                        Ok(mut conn) => conn.replay_clip(start, end, dest, thumb_at, delete_replay).await,
                        Err(e) => Err(e),
                    };
                    let _ = again.send(ObsCommand::ReplayDone(moment, result));
                });
            }
            ObsCommand::ReplayDone(moment, result) => (self.emit)(ObsEvent::ReplayClip(moment, result)),
        }
    }

    async fn check_alive(&mut self) {
        let Some(conn) = self.conn.as_mut() else { return };
        if conn.request("GetVersion", json!({})).await.is_err() {
            self.lost();
        }
    }
}

async fn run(mut commands: UnboundedReceiver<ObsCommand>, again: UnboundedSender<ObsCommand>, emit: impl Fn(ObsEvent)) {
    let mut worker = Worker { emit, conn: None, target: None, auto: true, backoff: BACKOFF_START, retry: None, last_error: String::new(), again, reverts: HashMap::new(), revert_id: 0, replays: Arc::default(), listening: false, listener: None };
    let mut health = interval(HEALTH);
    health.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let retry = worker.retry;
        tokio::select! {
            command = commands.recv() => match command {
                Some(command) => worker.handle(command).await,
                None => break,
            },
            _ = async { sleep_until(retry.unwrap_or_else(Instant::now)).await }, if retry.is_some() => worker.attempt().await,
            _ = health.tick() => worker.check_alive().await,
        }
    }
}

/// Arranca la tarea de OBS. Hay que llamarla dentro del runtime de tokio.
pub fn spawn(emit: impl Fn(ObsEvent) + Send + 'static) -> UnboundedSender<ObsCommand> {
    let (sender, commands) = unbounded_channel();
    tokio::spawn(run(commands, sender.clone(), emit));
    sender
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responde_el_desafio_de_obs() {
        assert_eq!(auth_string("clave", "sal", "reto"), "/34b/8rUtK1rOcTUDw6do40qLS03DaPq5YR94aCPBXA=");
    }

    #[test]
    fn saca_los_nombres_de_una_lista() {
        assert_eq!(names(&json!([{ "sceneName": "Juego" }, {}]), "sceneName"), vec!["Juego".to_string()]);
    }

    /// Un OBS de mentira que contesta todo bien, pero que nunca termina de escribir el replay.
    async fn fake_obs() -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                    socket.send(Message::text(json!({ "op": 0, "d": {} }).to_string())).await.unwrap();
                    while let Some(Ok(Message::Text(text))) = socket.next().await {
                        let asked: Value = serde_json::from_str(text.as_str()).unwrap();
                        let reply = match asked["op"].as_i64() {
                            Some(1) => json!({ "op": 2, "d": {} }),
                            _ => json!({ "op": 7, "d": { "requestId": asked["d"]["requestId"], "requestStatus": { "result": true, "code": 100 }, "responseData": {} } }),
                        };
                        if socket.send(Message::text(reply.to_string())).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        port
    }

    #[test]
    fn el_volumen_sale_del_microfono_y_no_del_juego() {
        let event = json!({ "op": 5, "d": { "eventType": "InputVolumeMeters", "eventData": { "inputs": [
            { "inputName": "Juego", "inputLevelsMul": [[0.9, 1.0, 1.0], [0.9, 1.0, 1.0]] },
            { "inputName": "Mic", "inputLevelsMul": [[0.1, 0.2, 0.2]] },
            { "inputName": "Apagado", "inputLevelsMul": [] },
        ] } } });
        assert!((mic_energy(&event, &["Mic".into(), "Apagado".into()]).unwrap() - 0.01).abs() < 1e-9);
        assert!((mic_energy(&event, &[]).unwrap() - 0.81).abs() < 1e-9);
        assert_eq!(mic_energy(&json!({ "op": 7 }), &[]), None);
    }

    #[test]
    fn el_medidor_suelta_segundos_enteros() {
        let mut meter = Meter::default();
        let sent: Vec<Vec<(f64, f64)>> = (0..50).filter_map(|i| meter.add(1000.0 + f64::from(i) * 0.05, 0.01)).collect();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].iter().map(|p| p.0).collect::<Vec<_>>(), [1000.0, 1000.5]);
        assert!((sent[1][0].1 + 20.0).abs() < 1e-6);
    }

    /// Un OBS de mentira que, a quien pide los medidores, le manda el volumen del micrófono.
    #[tokio::test]
    async fn escucha_los_microfonos_solo_cuando_se_pide() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((stream, _)) = server.accept().await {
                tokio::spawn(async move {
                    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                    socket.send(Message::text(json!({ "op": 0, "d": {} }).to_string())).await.unwrap();
                    let mut meters = false;
                    loop {
                        let next = tokio::select! {
                            message = socket.next() => match message { Some(Ok(Message::Text(text))) => Some(text), _ => return },
                            () = tokio::time::sleep(Duration::from_millis(50)), if meters => None,
                        };
                        let reply = match next.map(|t| serde_json::from_str::<Value>(t.as_str()).unwrap()) {
                            None => json!({ "op": 5, "d": { "eventType": "InputVolumeMeters", "eventData": { "inputs": [{ "inputName": "Mic", "inputLevelsMul": [[0.1, 0.1, 0.1]] }] } } }),
                            Some(asked) if asked["op"] == 1 => {
                                meters = asked["d"]["eventSubscriptions"] == METERS;
                                json!({ "op": 2, "d": {} })
                            }
                            Some(asked) => json!({ "op": 7, "d": { "requestId": asked["d"]["requestId"], "requestStatus": { "result": true, "code": 100 }, "responseData": { "inputs": [{ "inputName": "Mic" }] } } }),
                        };
                        if socket.send(Message::text(reply.to_string())).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });
        let (events, mut seen) = unbounded_channel();
        let obs = spawn(move |event| {
            let _ = events.send(event);
        });
        // Se pide antes de conectar: arranca sola al conectarse
        obs.send(ObsCommand::Listen(true)).unwrap();
        obs.send(ObsCommand::Connect { host: "127.0.0.1".into(), port, password: String::new() }).unwrap();
        let points = timeout(Duration::from_secs(6), async {
            loop {
                if let Some(ObsEvent::Levels(points)) = seen.recv().await {
                    return points;
                }
            }
        });
        let points = points.await.expect("no llegó el volumen");
        assert!(points.iter().all(|(_, db)| (db + 20.0).abs() < 0.1), "{points:?}");
        obs.send(ObsCommand::Listen(false)).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        while seen.try_recv().is_ok() {}
        tokio::time::sleep(Duration::from_millis(1300)).await;
        assert!(seen.try_recv().is_err(), "siguió escuchando");
    }

    #[tokio::test]
    async fn una_escena_cambia_aunque_se_este_guardando_un_replay() {
        let port = fake_obs().await;
        let (events, mut seen) = unbounded_channel();
        let obs = spawn(move |event| {
            let _ = events.send(event);
        });
        obs.send(ObsCommand::Connect { host: "127.0.0.1".into(), port, password: String::new() }).unwrap();
        obs.send(ObsCommand::ReplayClip { moment: "m1".into(), start: 0.0, end: 5.0, dest: PathBuf::from("no_se_usa.mp4"), thumb_at: 1.0, delete_replay: false }).unwrap();
        obs.send(ObsCommand::Run(Order { action: "obs.set_scene".into(), params: json!({ "scene_name": "Juego" }), label: None, revert: 0.0 })).unwrap();
        let done = timeout(Duration::from_secs(5), async {
            loop {
                if let Some(ObsEvent::Done(ok, text)) = seen.recv().await {
                    return (ok, text);
                }
            }
        });
        assert_eq!(done.await.expect("la escena esperó al replay"), (true, "Escena cambiada a «Juego»".to_string()));
    }

    #[tokio::test]
    async fn pedir_un_replay_sin_conexion_avisa() {
        let (events, mut seen) = unbounded_channel();
        let obs = spawn(move |event| {
            let _ = events.send(event);
        });
        obs.send(ObsCommand::ReplayClip { moment: "m1".into(), start: 0.0, end: 5.0, dest: PathBuf::new(), thumb_at: 1.0, delete_replay: false }).unwrap();
        let event = timeout(Duration::from_secs(5), seen.recv()).await.unwrap();
        assert_eq!(event, Some(ObsEvent::ReplayClip("m1".into(), Err("OBS no está conectado".into()))));
    }
}

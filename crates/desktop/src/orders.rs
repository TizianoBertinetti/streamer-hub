//! Lo que las pantallas le piden al hilo de red.

use hub::config::Accounts;
use tokio::sync::mpsc::UnboundedSender;

pub type Net = UnboundedSender<NetCommand>;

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

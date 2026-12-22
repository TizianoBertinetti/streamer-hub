//! Texto a voz: sumar voces en línea (Microsoft) y bajar voces neuronales
//! (`app/tts_online_ui.py` y `app/tts_neural_ui.py`).

use crate::kit::*;
use crate::settings_page::NetCommand;
use crate::theme::*;
use crate::Ui;
use creamui_core::BoxedWidget;
use creamui_reactive::Signal;
use creamui_widgets::SelectController;
use hub::tts::{NEURAL_PREFIX, ONLINE_PREFIX};
use hub::tts_external::{installed_neural, voices_dir, NeuralEvent, NEURAL, ONLINE};
use hub::tts_service::{TtsCommand, TtsState};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

const SAMPLE: &str = "Hola chat, así suena esta voz.";

#[derive(Clone)]
pub struct VoicesAdd {
    net: UnboundedSender<NetCommand>,
    online: SelectController,
    online_chosen: Signal<usize>,
    online_status: Signal<Option<(bool, String)>>,
    neural: SelectController,
    neural_chosen: Signal<usize>,
    neural_status: Signal<Option<(bool, String)>>,
    progress: Signal<Option<f64>>,
}

impl VoicesAdd {
    pub fn new(net: UnboundedSender<NetCommand>) -> Self {
        VoicesAdd {
            net,
            online: SelectController::new(0),
            online_chosen: Signal::new(0),
            online_status: Signal::new(None),
            neural: SelectController::new(0),
            neural_chosen: Signal::new(0),
            neural_status: Signal::new(None),
            progress: Signal::new(None),
        }
    }

    pub fn on_event(&self, ui: &Ui, event: NeuralEvent) {
        match event {
            NeuralEvent::Progress(fraction) => self.progress.set(Some(fraction)),
            NeuralEvent::Done(Ok(name)) => {
                self.progress.set(None);
                self.neural_status.set(Some((true, format!("○ {name} lista: ya está en «Voces disponibles»."))));
                ui.tts_control.send(TtsCommand::RefreshVoices);
            }
            NeuralEvent::Done(Err(error)) => {
                self.progress.set(None);
                self.neural_status.set(Some((false, format!("× No se pudo bajar: {error}"))));
            }
        }
    }
}

fn chosen_online(state: &TtsState) -> Vec<String> {
    state.settings["online_voices"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

fn online_panel(ui: &Ui, page: &VoicesAdd, state: &TtsState) -> BoxedWidget {
    let chosen = chosen_online(state);
    let names: Vec<String> = ONLINE.iter().map(|(key, name, _)| if chosen.iter().any(|c| c == key) { format!("{name} — agregada") } else { name.to_string() }).collect();
    let selected = page.online_chosen.clone();
    let mut body = vec![
        paragraph("Las voces de Microsoft, más naturales que las de Windows. No piden cuenta y necesitan internet.", pal().ink_2, 13.0),
        status_text(false, "△ Privacidad: el texto de cada mensaje que se lee se manda a Microsoft para armar el audio."),
        select(&names, &page.online, move |i| selected.set(i)),
    ];
    if !state.online_engine {
        body.push(note("Falta el paquete edge-tts de Python. Instalalo con «py -m pip install edge-tts» y reabrí la app."));
    } else {
        let (key, name, _) = ONLINE[page.online_chosen.get().min(ONLINE.len() - 1)];
        let added = chosen.iter().any(|c| c == key);
        let (control, status, list) = (ui.tts_control.clone(), page.online_status.clone(), chosen.clone());
        let toggle = button(if added { "Quitar" } else { "Agregar" }, if added { Kind::Normal } else { Kind::Primary }, move || {
            let mut next = list.clone();
            if added {
                next.retain(|c| c != key);
            } else {
                next.push(key.to_string());
            }
            control.send(TtsCommand::SetOnlineVoices(next));
            status.set(Some((true, if added { format!("{name} quitada.") } else { format!("○ {name} agregada: ya está en «Voces disponibles».") })));
        });
        let control = ui.tts_control.clone();
        let test = button("Escuchar", Kind::Ghost, move || control.send(TtsCommand::TestVoice(format!("{ONLINE_PREFIX}{name}"), SAMPLE.to_string())));
        let mut actions = vec![toggle];
        if added {
            actions.push(test);
        }
        body.push(line(8.0, actions));
    }
    if let Some((ok, text)) = page.online_status.get() {
        body.push(status_text(ok, text));
    }
    panel("Voces en línea", body)
}

fn neural_panel(ui: &Ui, page: &VoicesAdd, state: &TtsState) -> BoxedWidget {
    let folder = voices_dir();
    let have = installed_neural(&folder);
    let is_installed = |name: &str| have.iter().any(|v| *v == format!("{NEURAL_PREFIX}{name}"));
    let names: Vec<String> = NEURAL.iter().map(|(_, name)| if is_installed(name) { format!("{name} — bajada") } else { name.to_string() }).collect();
    let selected = page.neural_chosen.clone();
    let mut body = vec![paragraph("Suenan mucho más naturales que las de Windows y andan sin internet. Cada voz se baja una sola vez.", pal().ink_2, 13.0), select(&names, &page.neural, move |i| selected.set(i))];
    if !state.neural_engine {
        body.push(note("Faltan los archivos del motor de voces (carpeta motor-voz, junto al programa)."));
    } else if let Some(fraction) = page.progress.get() {
        body.push(progress_bar(fraction as f32));
    } else {
        let (key, name) = NEURAL[page.neural_chosen.get().min(NEURAL.len() - 1)];
        if is_installed(name) {
            let (control, status, target) = (ui.tts_control.clone(), page.neural_status.clone(), folder.clone());
            body.push(line(
                8.0,
                vec![button("Borrar", Kind::Ghost, move || {
                    for suffix in [".onnx", ".onnx.json"] {
                        let _ = std::fs::remove_file(target.join(format!("{key}{suffix}")));
                    }
                    control.send(TtsCommand::RefreshVoices);
                    status.set(Some((true, format!("{name} borrada."))));
                })],
            ));
        } else {
            let (net, progress, status) = (page.net.clone(), page.progress.clone(), page.neural_status.clone());
            body.push(line(
                8.0,
                vec![button("Bajar voz", Kind::Primary, move || {
                    progress.set(Some(0.0));
                    status.set(Some((true, format!("Bajando {name}…"))));
                    let _ = net.send(NetCommand::NeuralDownload(key));
                })],
            ));
        }
    }
    if let Some((ok, text)) = page.neural_status.get() {
        body.push(status_text(ok, text));
    }
    panel("Voces neuronales", body)
}

/// Los dos paneles para sumar voces.
pub fn panels(ui: &Ui, state: &TtsState) -> Vec<BoxedWidget> {
    vec![online_panel(ui, &ui.voices_add, state), neural_panel(ui, &ui.voices_add, state)]
}

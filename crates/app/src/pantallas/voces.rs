//! Texto a voz: cola en vivo, voces instaladas, voces en línea y neuronales, diccionario, reglas y alertas.

use crate::app::App;
use crate::orders::{Net, NetCommand};
use crate::signal::{push_lines, Signal};
use hub::config::Config;
use hub::tts::{clean_setting, clean_voice_command, parse_replacements, replacements_text, short_voice_name, NEURAL_PREFIX, ONLINE_PREFIX};
use hub::tts_external::{installed_neural, voices_dir, NeuralEvent, NEURAL, ONLINE};
use hub::tts_service::{TtsCommand, TtsState, VoiceEdit};
use serde_json::{json, Value};
use std::sync::Arc;

const SAMPLE: &str = "Hola chat, así suena esta voz.";
const MAX_LOG: usize = 300;

type Notice = Signal<Option<(bool, String)>>;

#[derive(Clone)]
pub struct Voces {
    net: Net,
    log: Signal<Vec<String>>,
    neural_status: Notice,
    progress: Signal<Option<f64>>,
}

/// Normaliza valores viejos de permiso que pueda traer un archivo de ajustes.
fn permission_key(permission: &str) -> &'static str {
    match permission {
        "mods" | "solo mods" => "mods",
        "subs" | "subs_vips_mods" | "solo subs+vips+mods" | "sub_vip_mod" => "subs",
        _ => "all",
    }
}

fn voice_kind(name: &str) -> &'static str {
    if name.starts_with(NEURAL_PREFIX) {
        "Neuronal"
    } else if name.starts_with(ONLINE_PREFIX) {
        "En línea"
    } else {
        "Windows"
    }
}

fn chosen_online(state: &TtsState) -> Vec<String> {
    state.settings["online_voices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn text<'a>(args: &'a Value, key: &str) -> &'a str {
    args[key].as_str().unwrap_or("")
}

impl Voces {
    pub fn new(_config: Arc<Config>, net: Net) -> Self {
        Voces {
            net,
            log: Signal::new(Vec::new()),
            neural_status: Signal::new(None),
            progress: Signal::new(None),
        }
    }

    pub fn on_event(&self, app: &App, event: NeuralEvent) {
        match event {
            NeuralEvent::Progress(fraction) => self.progress.set(Some(fraction)),
            NeuralEvent::Done(Ok(name)) => {
                self.progress.set(None);
                self.neural_status.set(Some((true, format!("{name} lista: ya está en Voces disponibles."))));
                app.tts_control.send(TtsCommand::RefreshVoices);
            }
            NeuralEvent::Done(Err(error)) => {
                self.progress.set(None);
                self.neural_status.set(Some((false, format!("No se pudo bajar: {error}"))));
            }
        }
    }

    pub fn on_log(&self, line: String) {
        push_lines(&self.log, [line], MAX_LOG);
    }

    pub fn state(&self, tts: &TtsState) -> (&'static str, &'static str) {
        if !tts.ready {
            ("apagado", "Iniciando")
        } else if !tts.enabled {
            ("apagado", "Apagado")
        } else if tts.paused {
            ("aviso", "En pausa")
        } else if tts.now.is_some() {
            ("bien", "Leyendo")
        } else if tts.voice_names.is_empty() {
            ("aviso", "Sin voces")
        } else {
            ("bien", "Prendido")
        }
    }

    pub fn view(&self, app: &App) -> Value {
        let state = app.tts.get();
        let mut settings = state.settings.clone();
        settings["permission"] = json!(permission_key(settings["permission"].as_str().unwrap_or("all")));

        let voces: Vec<Value> = state
            .voice_names
            .iter()
            .map(|name| {
                let cfg = &state.settings["voices"][name.as_str()];
                json!({
                    "nombre": name,
                    "corto": short_voice_name(name),
                    "tipo": voice_kind(name),
                    "activa": cfg["enabled"].as_bool().unwrap_or(true),
                    "comando": cfg["command"].as_str().unwrap_or(""),
                    "volumen": cfg["volume"].as_i64().unwrap_or(100),
                    "velocidad": cfg["rate"].as_i64().unwrap_or(0),
                })
            })
            .collect();

        let cola: Vec<Value> = state.queue.iter().map(|(id, texto)| json!({ "id": id, "texto": texto })).collect();

        let chosen = chosen_online(&state);
        let en_linea: Vec<Value> = ONLINE
            .iter()
            .map(|(key, name, _)| json!({ "clave": key, "nombre": name, "agregada": chosen.iter().any(|c| c == key) }))
            .collect();

        let folder = voices_dir();
        let have = installed_neural(&folder);
        let neuronales: Vec<Value> = NEURAL
            .iter()
            .map(|(key, name)| {
                let bajada = have.iter().any(|v| *v == format!("{NEURAL_PREFIX}{name}"));
                json!({ "clave": key, "nombre": name, "bajada": bajada })
            })
            .collect();

        let estado_neuronal = self.neural_status.get().map(|(ok, texto)| json!({ "ok": ok, "texto": texto }));

        json!({
            "listo": state.ready,
            "activo": state.enabled,
            "en_pausa": state.paused,
            "leyendo": state.now,
            "cola": cola,
            "ajustes": settings,
            "diccionario": replacements_text(&state.settings["replacements"]),
            "salidas": state.outputs,
            "voces": voces,
            "en_linea": {
                "disponible": state.online_engine,
                "lista": en_linea,
            },
            "neuronales": {
                "disponible": state.neural_engine,
                "progreso": self.progress.get(),
                "estado": estado_neuronal,
                "lista": neuronales,
            },
            "registro": self.log.get(),
        })
    }

    pub fn act(&self, app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "ajuste" => self.set_setting(app, args).map(|()| Value::Null),
            "voz" => self.edit_voice(app, args),
            "probar_voz" => self.test_voice(app, args).map(|()| Value::Null),
            "guardar_diccionario" => self.save_dictionary(app, args),
            "omitir" => {
                app.tts_control.send(TtsCommand::Skip);
                Ok(Value::Null)
            }
            "quitar" => {
                let id = args["id"].as_u64().ok_or("Elegí un mensaje de la cola.")?;
                app.tts_control.send(TtsCommand::Remove(id));
                Ok(Value::Null)
            }
            "vaciar" => {
                app.tts_control.send(TtsCommand::Clear);
                Ok(Value::Null)
            }
            "pausar" => {
                app.tts_control.send(TtsCommand::TogglePause);
                Ok(Value::Null)
            }
            "voz_en_linea" => self.toggle_online(app, args),
            "escuchar_en_linea" => self.listen_online(app, args).map(|()| Value::Null),
            "bajar_neuronal" => self.download_neural(args).map(|()| Value::Null),
            "borrar_neuronal" => self.remove_neural(app, args),
            "limpiar" => {
                self.log.set(Vec::new());
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    fn set_setting(&self, app: &App, args: &Value) -> Result<(), String> {
        let key = args["clave"].as_str().ok_or("Falta el ajuste.")?;
        let state = app.tts.get();
        if let Some(group) = args["grupo"].as_str() {
            match group {
                "platforms" => {
                    let enabled = args["valor"].as_bool().ok_or("Falta el estado de la plataforma.")?;
                    let mut platforms = state.settings["platforms"].clone();
                    if !platforms.is_object() {
                        platforms = json!({});
                    }
                    platforms[key] = json!(enabled);
                    app.tts_control.send(TtsCommand::Set("platforms".to_string(), platforms));
                    return Ok(());
                }
                "alert_templates" => {
                    let template = args["valor"].as_str().ok_or("La plantilla tiene que ser texto.")?.trim().to_string();
                    let mut templates = state.settings["alert_templates"].clone();
                    if !templates.is_object() {
                        templates = json!({});
                    }
                    templates[key] = json!(template);
                    app.tts_control.send(TtsCommand::Set("alert_templates".to_string(), templates));
                    return Ok(());
                }
                _ => return Err(format!("Grupo desconocido: {group}")),
            }
        }
        let clean = clean_setting(key, &args["valor"]).ok_or_else(|| format!("El valor de «{key}» no sirve."))?;
        app.tts_control.send(TtsCommand::Set(key.to_string(), clean));
        Ok(())
    }

    fn edit_voice(&self, app: &App, args: &Value) -> Result<Value, String> {
        let name = text(args, "nombre");
        if name.is_empty() {
            return Err("Elegí una voz.".to_string());
        }
        let command = args["command"].as_str().map(clean_voice_command);
        let edit = VoiceEdit {
            enabled: args["enabled"].as_bool(),
            command: command.clone(),
            volume: args["volume"].as_i64().map(|v| v.clamp(0, 100)),
            rate: args["rate"].as_i64().map(|r| r.clamp(-10, 10)),
        };
        app.tts_control.send(TtsCommand::SetVoice(name.to_string(), edit));
        Ok(json!({ "command": command }))
    }

    fn test_voice(&self, app: &App, args: &Value) -> Result<(), String> {
        let name = text(args, "nombre");
        let phrase = text(args, "texto").trim();
        if name.is_empty() {
            return Err("Elegí una voz.".to_string());
        }
        if phrase.is_empty() {
            return Err("Escribí un texto de prueba.".to_string());
        }
        app.tts_control.send(TtsCommand::TestVoice(name.to_string(), phrase.to_string()));
        Ok(())
    }

    fn save_dictionary(&self, app: &App, args: &Value) -> Result<Value, String> {
        let replacements = parse_replacements(text(args, "texto"));
        let count = replacements.as_object().map_or(0, |map| map.len());
        let formatted = replacements_text(&replacements);
        app.tts_control.send(TtsCommand::Set("replacements".to_string(), replacements));
        Ok(json!({ "cantidad": count, "texto": formatted }))
    }

    fn toggle_online(&self, app: &App, args: &Value) -> Result<Value, String> {
        let wanted = text(args, "clave");
        let Some(&(key, name, _)) = ONLINE.iter().find(|(k, _, _)| *k == wanted) else {
            return Err("Esa voz en línea no existe.".to_string());
        };
        let state = app.tts.get();
        let mut next = chosen_online(&state);
        let added = next.iter().any(|c| c == key);
        if added {
            next.retain(|c| c != key);
        } else {
            next.push(key.to_string());
        }
        app.tts_control.send(TtsCommand::SetOnlineVoices(next));
        let msg = if added {
            format!("{name} quitada.")
        } else {
            format!("{name} agregada: ya está en Voces disponibles.")
        };
        Ok(json!(msg))
    }

    fn listen_online(&self, app: &App, args: &Value) -> Result<(), String> {
        let wanted = text(args, "clave");
        let Some(&(_, name, _)) = ONLINE.iter().find(|(k, _, _)| *k == wanted) else {
            return Err("Esa voz en línea no existe.".to_string());
        };
        app.tts_control.send(TtsCommand::TestVoice(format!("{ONLINE_PREFIX}{name}"), SAMPLE.to_string()));
        Ok(())
    }

    fn download_neural(&self, args: &Value) -> Result<(), String> {
        if self.progress.get().is_some() {
            return Err("Ya se está bajando una voz.".to_string());
        }
        let wanted = text(args, "clave");
        let Some(&(key, name)) = NEURAL.iter().find(|(k, _)| *k == wanted) else {
            return Err("Esa voz neuronal no existe.".to_string());
        };
        self.progress.set(Some(0.0));
        self.neural_status.set(Some((true, format!("Bajando {name}…"))));
        let _ = self.net.send(NetCommand::NeuralDownload(key));
        Ok(())
    }

    fn remove_neural(&self, app: &App, args: &Value) -> Result<Value, String> {
        let wanted = text(args, "clave");
        let Some(&(key, name)) = NEURAL.iter().find(|(k, _)| *k == wanted) else {
            return Err("Esa voz neuronal no existe.".to_string());
        };
        let target = voices_dir();
        for suffix in [".onnx", ".onnx.json"] {
            let _ = std::fs::remove_file(target.join(format!("{key}{suffix}")));
        }
        app.tts_control.send(TtsCommand::RefreshVoices);
        let msg = format!("{name} borrada.");
        self.neural_status.set(Some((true, msg.clone())));
        Ok(json!(msg))
    }
}

//! Temas: cómo se ven los overlays en OBS. Los cambios llegan al instante, sin recargar las fuentes.

use crate::app::App;
use crate::form::SectionForm;
use crate::mailbox::Mailbox;
use crate::orders::{Net, NetCommand};
use crate::signal::Signal;
use hub::config::Config;
use hub::overlay_theme::{clean_accent, clean_css, default_settings, find_preset, normalize, read_file, to_file, DEFAULT_PRESET, FONTS, KEYS, PRESETS, SECTION};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

const LACQUERS: [(i64, &str); 4] = [(60, "60 %"), (75, "75 %"), (90, "90 %"), (100, "Sólido")];

enum Picked {
    Export(PathBuf),
    Import(PathBuf),
}

#[derive(Clone)]
pub struct Temas {
    form: SectionForm,
    /// (id, nombre) de cada overlay.
    tools: Rc<Vec<(String, String)>>,
    picked: Mailbox<Picked>,
    notice: Signal<Option<(bool, String)>>,
}

impl Temas {
    pub fn new(config: Arc<Config>, net: Net) -> Self {
        let tools: Vec<(String, String)> = config.tools.iter().map(|t| (t.id.clone(), t.tool.name.clone())).collect();
        let form = SectionForm::new(config, SECTION, &default_settings(), move |values| {
            let _ = net.send(NetCommand::OverlayTheme(values.clone()));
        });
        Temas {
            form,
            tools: Rc::new(tools),
            picked: Mailbox::default(),
            notice: Signal::new(None),
        }
    }

    pub fn state(&self) -> (&'static str, &'static str) {
        let values = self.form.values();
        ("bien", values["preset"].as_str().and_then(find_preset).map_or("Clásico", |p| p.name))
    }

    /// Después de cada lote de eventos: atiende el archivo que se eligió.
    pub fn sync(&self) {
        let Some(picked) = self.picked.take() else { return };
        let result = match picked {
            Picked::Export(path) => match std::fs::write(&path, to_file(&self.form.values())) {
                Ok(()) => (true, "Tema exportado.".to_string()),
                Err(e) => (false, format!("No se pudo guardar el archivo: {e}")),
            },
            Picked::Import(path) => match read_file(&path) {
                Ok(values) => match self.replace(&values) {
                    Ok(()) => (true, "Tema importado.".to_string()),
                    Err(e) => (false, e),
                },
                Err(e) => (false, e),
            },
        };
        self.notice.set(Some(result));
    }

    pub fn view(&self, _app: &App) -> Value {
        let presets: Vec<Value> = PRESETS
            .iter()
            .map(|p| {
                json!({
                    "clave": p.key,
                    "nombre": p.name,
                    "papel": p.paper,
                    "tinta": p.ink,
                    "acento": p.accent,
                    "laca": p.lacquer,
                })
            })
            .collect();
        let notice = self.notice.get().map(|(ok, texto)| json!({ "bien": ok, "texto": texto }));
        json!({
            "ajustes": normalize(&self.form.values()),
            "predeterminado": DEFAULT_PRESET,
            "herramientas": *self.tools,
            "temas": presets,
            "letras": FONTS,
            "lacas": LACQUERS,
            "aviso": notice,
        })
    }

    pub fn act(&self, _app: &App, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "ajuste" => self.form.set_from(args).map(|()| Value::Null),
            "preset" => self.set_preset(args).map(|()| Value::Null),
            "acento" => self.apply_accent(args),
            "css" => self.apply_css(args),
            "exportar" => {
                self.pick_export();
                Ok(Value::Null)
            }
            "importar" => {
                self.pick_import();
                Ok(Value::Null)
            }
            "restablecer" => {
                self.replace(&default_settings())?;
                self.notice.set(None);
                Ok(Value::Null)
            }
            _ => Err(format!("Acción desconocida: {name}")),
        }
    }

    /// Cambia algo de un overlay; si queda igual que los demás, se borra su entrada.
    fn set_own(&self, id: &str, key: &str, value: &str) -> Result<(), String> {
        let mut own = self.form.values()["per_tool"].clone();
        if !own.is_object() {
            own = json!({});
        }
        if !own[id].is_object() {
            own[id] = json!({});
        }
        own[id][key] = json!(value);
        let unused = ["preset", "css"].iter().all(|k| own[id][*k].as_str().unwrap_or("").is_empty());
        if unused {
            if let Some(list) = own.as_object_mut() {
                list.remove(id);
            }
        }
        self.form.set("per_tool", own)
    }

    fn set_preset(&self, args: &Value) -> Result<(), String> {
        let key = args["clave"].as_str().unwrap_or("");
        let target = args["destino"].as_str().unwrap_or("");
        if target.is_empty() {
            self.form.set("preset", json!(key))
        } else {
            self.set_own(target, "preset", key)
        }
    }

    fn apply_accent(&self, args: &Value) -> Result<Value, String> {
        let typed = args["color"].as_str().unwrap_or("");
        let clean = clean_accent(typed);
        if clean.is_empty() && !typed.trim().is_empty() {
            return Err("El color tiene que ser como #C8402B.".to_string());
        }
        self.form.set("accent", json!(clean))?;
        self.notice.set(None);
        Ok(json!(clean))
    }

    fn apply_css(&self, args: &Value) -> Result<Value, String> {
        let typed = args["css"].as_str().unwrap_or("");
        let clean = clean_css(typed);
        let target = args["destino"].as_str().unwrap_or("");
        if target.is_empty() {
            self.form.set("css", json!(clean))?;
        } else {
            self.set_own(target, "css", &clean)?;
        }
        let trimmed = clean != typed.trim();
        Ok(json!({ "css": clean, "recortado": trimmed }))
    }

    /// Pone todos los valores juntos: un tema importado o el original.
    fn replace(&self, values: &Value) -> Result<(), String> {
        for key in KEYS {
            self.form.set(key, values[key].clone())?;
        }
        Ok(())
    }

    fn pick_export(&self) {
        let mail = self.picked.clone();
        std::thread::spawn(move || {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Exportar tema")
                .set_file_name("tema.hubtheme.json")
                .add_filter("Tema del Streamer Hub", &["json"])
                .save_file()
            {
                mail.put(Picked::Export(path));
            }
        });
    }

    fn pick_import(&self) {
        let mail = self.picked.clone();
        std::thread::spawn(move || {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Importar tema")
                .add_filter("Tema del Streamer Hub", &["json"])
                .pick_file()
            {
                mail.put(Picked::Import(path));
            }
        });
    }
}

//! Temas: cómo se ven los overlays en OBS. Los cambios llegan al instante, sin recargar las fuentes.

use crate::kit::*;
use crate::pages::scroll_page;
use crate::section_form::{field, SectionForm};
use crate::settings_page::NetCommand;
use crate::theme::*;
use crate::Ui;
use creamui_core::layout::{Dimension, Style};
use creamui_core::{BoxedWidget, StateStyle, Styled as _};
use creamui_reactive::Signal;
use creamui_theme::Color;
use crate::smooth::SmoothScroll;
use creamui_widgets::layout::{fixed, row};
use creamui_widgets::{RawButton, RawView, SelectController, TextController};
use hub::config::Config;
use hub::overlay_theme::{clean_accent, clean_css, default_settings, find_preset, normalize, read_file, rgb, to_file, Preset, DEFAULT_PRESET, FONTS, KEYS, PRESETS, SECTION};
use serde_json::{json, Value};
use crate::mailbox::Mailbox;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const LACQUERS: [(i64, &str); 4] = [(60, "60 %"), (75, "75 %"), (90, "90 %"), (100, "Sólido")];
const PREVIEW_DEFAULT: &str = "alerts";

enum Picked {
    Export(PathBuf),
    Import(PathBuf),
}

#[derive(Clone)]
pub struct ThemesPage {
    form: SectionForm,
    /// (id, nombre) de cada overlay.
    tools: Rc<Vec<(String, String)>>,
    /// 0: todos los overlays; si no, el que se está cambiando.
    target: Signal<usize>,
    target_select: SelectController,
    preview: Signal<usize>,
    preview_select: SelectController,
    css: TextController,
    accent: TextController,
    status: Signal<Option<(bool, String)>>,
    /// Se tocó «Volver al original» y falta confirmar.
    confirm: Signal<bool>,
    picked: Mailbox<Picked>,
    scroll: SmoothScroll,
}

impl ThemesPage {
    pub fn new(config: Arc<Config>, net: UnboundedSender<NetCommand>) -> Self {
        let tools: Vec<(String, String)> = config.tools.iter().map(|t| (t.id.clone(), t.tool.name.clone())).collect();
        let first = tools.iter().position(|(id, _)| id == PREVIEW_DEFAULT).unwrap_or(0);
        let form = SectionForm::new(config, SECTION, &default_settings(), move |values| {
            let _ = net.send(NetCommand::OverlayTheme(values.clone()));
        });
        let saved = normalize(&form.peek());
        ThemesPage {
            css: TextController::new(saved["css"].as_str().unwrap_or("")),
            accent: TextController::new(saved["accent"].as_str().unwrap_or("")),
            form,
            tools: Rc::new(tools),
            target: Signal::new(0),
            target_select: SelectController::new(0),
            preview: Signal::new(first),
            preview_select: SelectController::new(first),
            status: Signal::new(None),
            confirm: Signal::new(false),
            picked: Mailbox::default(),
            scroll: SmoothScroll::default(),
        }
    }

    pub fn badge(&self) -> (Light, &'static str) {
        let values = self.form.values();
        (Light::Ok, values["preset"].as_str().and_then(find_preset).map_or("Clásico", |p| p.name))
    }

    fn target_id(&self) -> Option<String> {
        self.target.get().checked_sub(1).and_then(|i| self.tools.get(i)).map(|(id, _)| id.clone())
    }

    fn saved_css(&self) -> String {
        let values = self.form.peek();
        let css = match self.target_id() {
            Some(id) => values["per_tool"][id.as_str()]["css"].clone(),
            None => values["css"].clone(),
        };
        css.as_str().unwrap_or("").to_string()
    }

    fn choose_target(&self, index: usize) {
        self.target.set(index);
        self.css.set_value(self.saved_css());
        self.status.set(None);
    }

    /// Cambia algo de un overlay; si queda igual que los demás, se borra su entrada.
    fn set_own(&self, id: &str, key: &str, value: &str) {
        let mut own = self.form.peek()["per_tool"].clone();
        own[id][key] = json!(value);
        let unused = ["preset", "css"].iter().all(|k| own[id][*k].as_str().unwrap_or("").is_empty());
        if unused {
            if let Some(list) = own.as_object_mut() {
                list.remove(id);
            }
        }
        self.form.set("per_tool", own);
    }

    fn set_preset(&self, key: &str) {
        match self.target_id() {
            Some(id) => self.set_own(&id, "preset", key),
            None => self.form.set("preset", json!(key)),
        }
    }

    fn apply_css(&self) {
        let typed = self.css.value();
        let clean = clean_css(&typed);
        self.css.set_value(clean.clone());
        match self.target_id() {
            Some(id) => self.set_own(&id, "css", &clean),
            None => self.form.set("css", json!(clean)),
        }
        self.status.set(Some(if clean == typed.trim() {
            (true, "○ CSS aplicado.".to_string())
        } else {
            (false, "△ CSS aplicado sin lo que no se permite: links externos, @import, barras invertidas y comentarios.".to_string())
        }));
    }

    fn apply_accent(&self) {
        let typed = self.accent.value();
        let clean = clean_accent(&typed);
        if clean.is_empty() && !typed.trim().is_empty() {
            self.status.set(Some((false, "△ El color tiene que ser como #C8402B.".to_string())));
            self.accent.set_value(self.form.peek()["accent"].as_str().unwrap_or(""));
            return;
        }
        self.set_accent(&clean);
    }

    fn set_accent(&self, color: &str) {
        self.accent.set_value(color);
        self.form.set("accent", json!(color));
        self.status.set(None);
    }

    /// Pone todos los valores juntos: un tema importado o el original.
    fn replace(&self, values: &Value) {
        for key in KEYS {
            self.form.set(key, values[key].clone());
        }
        self.accent.set_value(values["accent"].as_str().unwrap_or(""));
        self.css.set_value(self.saved_css());
    }

    fn reset(&self) {
        self.replace(&default_settings());
        self.status.set(Some((true, "○ Los overlays volvieron al diseño original.".to_string())));
    }

    fn pick_export(&self) {
        let mail = self.picked.clone();
        std::thread::spawn(move || {
            if let Some(path) = rfd::FileDialog::new().set_title("Exportar tema").set_file_name("tema.hubtheme.json").add_filter("Tema del Streamer Hub", &["json"]).save_file() {
                mail.put(Picked::Export(path));
            }
        });
    }

    fn pick_import(&self) {
        let mail = self.picked.clone();
        std::thread::spawn(move || {
            if let Some(path) = rfd::FileDialog::new().set_title("Importar tema").add_filter("Tema del Streamer Hub", &["json"]).pick_file() {
                mail.put(Picked::Import(path));
            }
        });
    }

    /// Después de cada lote de eventos: atiende el archivo que se eligió.
    pub fn sync(&self) {
        let picked = self.picked.take();
        let result = match picked {
            None => return,
            Some(Picked::Export(path)) => match std::fs::write(&path, to_file(&self.form.peek())) {
                Ok(()) => (true, "○ Tema exportado.".to_string()),
                Err(e) => (false, format!("× No se pudo guardar el archivo: {e}")),
            },
            Some(Picked::Import(path)) => match read_file(&path) {
                Ok(values) => {
                    self.replace(&values);
                    (true, "○ Tema importado.".to_string())
                }
                Err(e) => (false, format!("× {e}")),
            },
        };
        self.status.set(Some(result));
    }

    /// El overlay que se ve en la vista previa.
    pub fn preview_id(&self) -> String {
        self.tools.get(self.preview.get()).map(|(id, _)| id.clone()).unwrap_or_default()
    }

    pub fn preview_picker(&self) -> BoxedWidget {
        let names: Vec<String> = self.tools.iter().map(|(_, name)| name.clone()).collect();
        let preview = self.preview.clone();
        select(&names, &self.preview_select, move |i| preview.set(i))
    }
}

fn color(hex: &str) -> Color {
    let (r, g, b) = rgb(hex).unwrap_or((0, 0, 0));
    Color::rgb(r, g, b)
}

fn chip(hex: &str) -> BoxedWidget {
    Box::new(RawView::new(Style { size: fixed(16.0, 16.0), flex_shrink: 0.0, ..Default::default() }).background(color(hex)).border(pal().line_strong, 1.0))
}

fn swatch(preset: &Preset) -> BoxedWidget {
    let chips = [preset.paper, preset.ink, preset.accent, preset.lacquer].map(chip).into_iter().collect();
    Box::new(RawView::new(Style { flex_shrink: 0.0, ..row(2.0) }).with_children(chips))
}

fn theme_row(page: &ThemesPage, leading: BoxedWidget, name: &str, key: &'static str, active: bool) -> BoxedWidget {
    let page = page.clone();
    let mut items: Vec<BoxedWidget> = vec![Box::new(label(name, pal().ink, 13.0))];
    if active {
        items.push(spacer());
        items.push(Box::new(label("○", pal().shu_text, 13.0)));
    }
    pick_row(active, leading, move || page.set_preset(key), items)
}

fn target_panel(page: &ThemesPage) -> BoxedWidget {
    let mut names = vec!["Todos los overlays".to_string()];
    names.extend(page.tools.iter().map(|(_, name)| name.clone()));
    let chooser = page.clone();
    panel(
        "Qué overlay cambiar",
        vec![line(0.0, vec![select(&names, &page.target_select, move |i| chooser.choose_target(i))]), note("Elegí uno solo si querés que se vea distinto de los demás.")],
    )
}

/// Un rótulo arriba de sus opciones: al lado no entrarían.
fn over(name: &str, widget: BoxedWidget) -> BoxedWidget {
    rows(5.0, vec![Box::new(label(name, pal().ink_2, 13.0)), widget])
}

fn gallery_panel(page: &ThemesPage) -> BoxedWidget {
    let values = page.form.values();
    let target = page.target_id();
    let active = match &target {
        Some(id) => values["per_tool"][id.as_str()]["preset"].as_str().unwrap_or("").to_string(),
        None => values["preset"].as_str().unwrap_or(DEFAULT_PRESET).to_string(),
    };
    let mut items: Vec<BoxedWidget> = Vec::new();
    if target.is_some() {
        let general = values["preset"].as_str().and_then(find_preset).unwrap_or(&PRESETS[0]);
        items.push(theme_row(page, swatch(general), "Igual que los demás", "", active.is_empty()));
    }
    items.extend(PRESETS.iter().map(|preset| theme_row(page, swatch(preset), preset.name, preset.key, active == preset.key)));
    panel("Galería", vec![rows(0.0, items)])
}

fn accent_chip(page: &ThemesPage, hex: &'static str) -> BoxedWidget {
    let page = page.clone();
    let style = Style { size: fixed(24.0, 24.0), flex_shrink: 0.0, ..Default::default() };
    Box::new(RawButton::new(style, move || page.set_accent(hex)).background(color(hex)).border(pal().line_strong, 1.0).hover_style(StateStyle::new().border(pal().ink, 1.0)))
}

fn number_choice(page: &ThemesPage, key: &'static str, choices: &'static [(i64, &'static str)], default: i64) -> BoxedWidget {
    let current = page.form.values()[key].as_i64().unwrap_or(default);
    let active = choices.iter().position(|(value, _)| *value == current).unwrap_or(0);
    let names: Vec<&str> = choices.iter().map(|(_, name)| *name).collect();
    let form = page.form.clone();
    segmented(&names, active, move |i| form.set(key, json!(choices[i].0)))
}

fn look_panel(page: &ThemesPage) -> BoxedWidget {
    if page.target_id().is_some() {
        return panel("Color y letra", vec![note("El color, la letra y el fondo se eligen en «Todos los overlays».")]);
    }
    let mut chips: Vec<BoxedWidget> = PRESETS.iter().map(|preset| accent_chip(page, preset.accent)).collect();
    let clear = page.clone();
    chips.push(small_button("Del tema", Kind::Ghost, move || clear.set_accent("")));
    let typed = page.clone();
    panel(
        "Color y letra",
        vec![
            over("Color principal", line(4.0, chips)),
            field("Color a mano", commit_field(&page.accent, "#C8402B", Dimension::Length(110.0), move || typed.apply_accent())),
            over("Letra", page.form.choice("font", FONTS)),
            over("Fondos oscuros", number_choice(page, "lacquer", &LACQUERS, 90)),
        ],
    )
}

fn css_panel(page: &ThemesPage) -> BoxedWidget {
    let apply = page.clone();
    let revert = page.clone();
    panel(
        "CSS propio",
        vec![
            text_area(&page.css, ".msg-user { text-transform: uppercase; }", 130.0),
            line(8.0, vec![button("Aplicar CSS", Kind::Primary, move || apply.apply_css()), button("Descartar", Kind::Normal, move || revert.css.set_value(revert.saved_css()))]),
            note("Se aplica después del tema. No se permiten links externos ni @import."),
        ],
    )
}

fn share_panel(page: &ThemesPage) -> BoxedWidget {
    let (export, import, reset) = (page.clone(), page.clone(), page.clone());
    let sure = page.confirm.get();
    let mut body = vec![
        line(8.0, vec![button("Exportar tema", Kind::Normal, move || export.pick_export()), button("Importar tema", Kind::Normal, move || import.pick_import()), spacer(), button(if sure { "Tocá de nuevo para confirmar" } else { "Volver al original" }, if sure { Kind::Danger } else { Kind::Ghost }, move || {
            if sure {
                reset.reset();
            }
            reset.confirm.set(!sure);
        })]),
        note("El archivo guarda los colores, la letra y el CSS de todos los overlays."),
    ];
    body.extend(page.status.get().map(|(ok, content)| status_text(ok, content)));
    panel("Compartir", body)
}

pub fn page(ui: &Ui) -> BoxedWidget {
    let Some(page) = &ui.themes else {
        return paragraph("× No se pudieron leer los ajustes.", pal().err_ink, 13.0);
    };
    let left = vec![target_panel(page), gallery_panel(page)];
    let right = vec![look_panel(page), css_panel(page), share_panel(page)];
    scroll_page(&page.scroll, vec![columns(left, right)])
}

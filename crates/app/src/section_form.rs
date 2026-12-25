//! Formulario de una sección de los ajustes: cada campo se guarda solo y avisa a su herramienta.
//! Evita repetir lo mismo en cada pantalla (números con rango, casillas, textos y opciones).

use crate::kit::*;
use crate::theme::*;
use creamui_core::layout::Dimension;
use creamui_core::BoxedWidget;
use creamui_reactive::Signal;
use creamui_widgets::{SelectController, TextController};
use hub::config::Config;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

thread_local! {
    static SAVE_ERROR: Signal<Option<String>> = Signal::new(None);
}

/// El último ajuste que no se pudo guardar, para avisarlo en la barra de abajo.
pub fn save_error() -> Option<String> {
    SAVE_ERROR.with(Signal::get)
}

pub type Choices = &'static [(&'static str, &'static str)];

const LABEL_WIDTH: f32 = 170.0;

#[derive(Clone)]
pub struct SectionForm {
    config: Arc<Config>,
    section: &'static str,
    values: Signal<Value>,
    texts: Rc<RefCell<HashMap<String, TextController>>>,
    selects: Rc<RefCell<HashMap<String, SelectController>>>,
    on_change: Rc<dyn Fn(&Value)>,
}

fn as_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Un rótulo con su campo.
pub fn field(name: &str, widget: BoxedWidget) -> BoxedWidget {
    form_row(Box::new(label(name, pal().ink_2, 13.0)), LABEL_WIDTH, widget)
}

impl SectionForm {
    pub fn new(config: Arc<Config>, section: &'static str, defaults: &Value, on_change: impl Fn(&Value) + 'static) -> Self {
        let values = config.section(section, defaults);
        SectionForm {
            config,
            section,
            values: Signal::new(values),
            texts: Rc::new(RefCell::new(HashMap::new())),
            selects: Rc::new(RefCell::new(HashMap::new())),
            on_change: Rc::new(on_change),
        }
    }

    pub fn values(&self) -> Value {
        self.values.get()
    }

    pub fn peek(&self) -> Value {
        self.values.peek()
    }

    pub fn set(&self, key: &str, value: Value) {
        self.try_set(key, value);
    }

    /// Como `set`, y devuelve si se pudo guardar.
    pub fn try_set(&self, key: &str, value: Value) -> bool {
        match self.config.set_section_value(self.section, key, value.clone()) {
            Ok(()) => {
                let mut next = self.values.peek();
                next[key] = value;
                self.values.set(next.clone());
                SAVE_ERROR.with(|s| s.set(None));
                (self.on_change)(&next);
                true
            }
            Err(e) => {
                SAVE_ERROR.with(|s| s.set(Some(e)));
                false
            }
        }
    }

    fn input(&self, key: &str) -> TextController {
        self.texts.borrow_mut().entry(key.to_string()).or_insert_with(|| TextController::new(as_text(&self.values.peek()[key]))).clone()
    }

    /// Número que se ajusta al rango; si no se entiende, vuelve al valor guardado.
    pub fn number(&self, key: &'static str, min: i64, max: i64, unit: &str) -> BoxedWidget {
        let input = self.input(key);
        let (form, value) = (self.clone(), input.clone());
        let widget = commit_field(&input, "", Dimension::Length(84.0), move || {
            let current = form.peek()[key].clone();
            match value.value().trim().parse::<i64>() {
                Ok(n) => {
                    let next = json!(n.clamp(min, max));
                    value.set_value(as_text(&next));
                    if next != current {
                        form.set(key, next);
                    }
                }
                Err(_) => value.set_value(as_text(&current)),
            }
        });
        field_line(8.0, vec![widget, Box::new(label(unit, pal().ink_3, 12.0))])
    }

    pub fn text(&self, key: &'static str, hint: &str) -> BoxedWidget {
        let input = self.input(key);
        let (form, value) = (self.clone(), input.clone());
        commit_field(&input, hint, Dimension::Percent(1.0), move || {
            let next = json!(value.value().trim());
            if next != form.peek()[key] {
                form.set(key, next);
            }
        })
    }

    /// Una lista de palabras separadas por coma.
    pub fn list(&self, key: &'static str, hint: &str) -> BoxedWidget {
        let joined = self.values.peek()[key].as_array().map(|l| l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        let input = self.texts.borrow_mut().entry(key.to_string()).or_insert_with(|| TextController::new(joined)).clone();
        let (form, value) = (self.clone(), input.clone());
        commit_field(&input, hint, Dimension::Percent(1.0), move || {
            let items: Vec<String> = value.value().split(',').map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect();
            let next = json!(items);
            if next != form.peek()[key] {
                form.set(key, next);
            }
        })
    }

    pub fn check(&self, name: &str, key: &'static str) -> BoxedWidget {
        let checked = self.values()[key].as_bool().unwrap_or(false);
        let form = self.clone();
        check(name, checked, move || form.set(key, json!(!checked)))
    }

    /// Opciones lado a lado.
    pub fn choice(&self, key: &'static str, choices: Choices) -> BoxedWidget {
        let current = self.values()[key].as_str().unwrap_or("").to_string();
        let active = choices.iter().position(|(k, _)| *k == current).unwrap_or(0);
        let names: Vec<&str> = choices.iter().map(|(_, name)| *name).collect();
        let form = self.clone();
        segmented(&names, active, move |i| form.set(key, json!(choices[i].0)))
    }

    /// Cambia un valor dentro de un grupo de la sección (por ejemplo `poll.seconds`).
    pub fn set_in(&self, parent: &str, key: &str, value: Value) {
        let mut group = self.peek()[parent].clone();
        if !group.is_object() {
            group = json!({});
        }
        group[key] = value;
        self.set(parent, group);
    }

    pub fn number_in(&self, parent: &'static str, key: &'static str, min: i64, max: i64, unit: &str) -> BoxedWidget {
        let id = format!("{parent}.{key}");
        let input = self.texts.borrow_mut().entry(id).or_insert_with(|| TextController::new(as_text(&self.values.peek()[parent][key]))).clone();
        let (form, value) = (self.clone(), input.clone());
        let widget = commit_field(&input, "", Dimension::Length(84.0), move || {
            let current = form.peek()[parent][key].clone();
            match value.value().trim().parse::<i64>() {
                Ok(n) => {
                    let next = json!(n.clamp(min, max));
                    value.set_value(as_text(&next));
                    if next != current {
                        form.set_in(parent, key, next);
                    }
                }
                Err(_) => value.set_value(as_text(&current)),
            }
        });
        field_line(8.0, vec![widget, Box::new(label(unit, pal().ink_3, 12.0))])
    }

    pub fn text_in(&self, parent: &'static str, key: &'static str, hint: &str) -> BoxedWidget {
        let id = format!("{parent}.{key}");
        let input = self.texts.borrow_mut().entry(id).or_insert_with(|| TextController::new(as_text(&self.values.peek()[parent][key]))).clone();
        let (form, value) = (self.clone(), input.clone());
        commit_field(&input, hint, Dimension::Percent(1.0), move || {
            let next = json!(value.value().trim());
            if next != form.peek()[parent][key] {
                form.set_in(parent, key, next);
            }
        })
    }

    /// Una casilla dentro de un grupo de otra sección, como `chat.platforms.kick`.
    pub fn check_in_group(&self, name: &str, parent: &'static str, group: &'static str, key: &'static str) -> BoxedWidget {
        let checked = self.values.get()[parent][group][key].as_bool().unwrap_or(true);
        let form = self.clone();
        check(name, checked, move || {
            let mut items = form.peek()[parent][group].clone();
            items[key] = json!(!checked);
            form.set_in(parent, group, items);
        })
    }

    /// Una lista de palabras separadas por coma, dentro de otra sección.
    pub fn list_in(&self, parent: &'static str, key: &'static str, hint: &str) -> BoxedWidget {
        let joined = self.values.peek()[parent][key].as_array().map(|l| l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        let input = self.texts.borrow_mut().entry(format!("{parent}.{key}")).or_insert_with(|| TextController::new(joined)).clone();
        let (form, value) = (self.clone(), input.clone());
        commit_field(&input, hint, Dimension::Percent(1.0), move || {
            let items: Vec<String> = value.value().split(',').map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect();
            let next = json!(items);
            if next != form.peek()[parent][key] {
                form.set_in(parent, key, next);
            }
        })
    }

    pub fn check_in(&self, name: &str, parent: &'static str, key: &'static str) -> BoxedWidget {
        let checked = self.values()[parent][key].as_bool().unwrap_or(true);
        let form = self.clone();
        check(name, checked, move || form.set_in(parent, key, json!(!checked)))
    }

    pub fn choice_in(&self, parent: &'static str, key: &'static str, choices: Choices) -> BoxedWidget {
        let current = self.values()[parent][key].as_str().unwrap_or("").to_string();
        let active = choices.iter().position(|(k, _)| *k == current).unwrap_or(0);
        let names: Vec<&str> = choices.iter().map(|(_, name)| *name).collect();
        let form = self.clone();
        segmented(&names, active, move |i| form.set_in(parent, key, json!(choices[i].0)))
    }

    /// Lista desplegable.
    pub fn select(&self, key: &'static str, choices: Choices) -> BoxedWidget {
        let current = self.peek()[key].as_str().unwrap_or("").to_string();
        let active = choices.iter().position(|(k, _)| *k == current).unwrap_or(0);
        let controller = self.selects.borrow_mut().entry(key.to_string()).or_insert_with(|| SelectController::new(active)).clone();
        let names: Vec<String> = choices.iter().map(|(_, name)| name.to_string()).collect();
        let form = self.clone();
        select(&names, &controller, move |i| form.set(key, json!(choices[i].0)))
    }
}

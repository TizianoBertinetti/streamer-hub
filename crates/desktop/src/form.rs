//! Una sección de los ajustes: guarda cada valor al cambiarlo y avisa a su herramienta.

use crate::signal::Signal;
use hub::config::Config;
use serde_json::{json, Value};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
pub struct SectionForm {
    config: Arc<Config>,
    section: &'static str,
    values: Signal<Value>,
    on_change: Rc<dyn Fn(&Value)>,
}

impl SectionForm {
    pub fn new(config: Arc<Config>, section: &'static str, defaults: &Value, on_change: impl Fn(&Value) + 'static) -> Self {
        let values = config.section(section, defaults);
        SectionForm { config, section, values: Signal::new(values), on_change: Rc::new(on_change) }
    }

    pub fn values(&self) -> Value {
        self.values.get()
    }

    pub fn set(&self, key: &str, value: Value) -> Result<(), String> {
        let mut next = self.values.get();
        if next[key] == value {
            return Ok(());
        }
        self.config.set_section_value(self.section, key, value.clone()).map_err(|e| format!("No se pudo guardar: {e}"))?;
        next[key] = value;
        self.values.set(next.clone());
        (self.on_change)(&next);
        Ok(())
    }

    /// Cambia un valor dentro de un grupo de la sección (por ejemplo `poll.seconds`).
    pub fn set_in(&self, parent: &str, key: &str, value: Value) -> Result<(), String> {
        let mut group = self.values.get()[parent].clone();
        if !group.is_object() {
            group = json!({});
        }
        group[key] = value;
        self.set(parent, group)
    }

    /// El ajuste que manda la ventana: `{ clave, valor }`, con `grupo` si va adentro de otro.
    pub fn set_from(&self, args: &Value) -> Result<(), String> {
        let key = args["clave"].as_str().ok_or("Falta el ajuste")?;
        let saved = self.values.get();
        let current = match args["grupo"].as_str() {
            Some(group) => &saved[group][key],
            None => &saved[key],
        };
        let value = args["valor"].clone();
        // Un número guardado no puede pasar a ser texto, ni una casilla a ser una lista
        let same_kind = current.is_null() || value.is_null() || std::mem::discriminant(current) == std::mem::discriminant(&value);
        if !same_kind {
            return Err(format!("El valor de «{key}» no sirve"));
        }
        match args["grupo"].as_str() {
            Some(group) => self.set_in(group, key, value),
            None => self.set(key, value),
        }
    }
}

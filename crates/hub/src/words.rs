//! Expresiones armadas con palabras que elige la persona (reemplazos, palabras prohibidas, nombres).

use crate::sync::LockExt;
use regex::Regex;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

const MAX_CACHED: usize = 500;

static CACHE: LazyLock<Mutex<HashMap<String, Option<Regex>>>> = LazyLock::new(Mutex::default);

/// La expresión ya compilada. Armarla cuesta mucho más que usarla y las mismas palabras se buscan en cada mensaje.
pub(crate) fn cached(pattern: &str) -> Option<Regex> {
    let mut cache = CACHE.locked();
    if let Some(found) = cache.get(pattern) {
        return found.clone();
    }
    if cache.len() >= MAX_CACHED {
        cache.clear();
    }
    let compiled = Regex::new(pattern).ok();
    cache.insert(pattern.to_string(), compiled.clone());
    compiled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_segunda_vez_da_lo_mismo_y_una_invalida_no_rompe() {
        for _ in 0..2 {
            assert!(cached("(?i)hola").unwrap().is_match("HOLA"));
            assert!(cached("(").is_none());
        }
    }
}

//! Malas palabras de los clips: cuáles se tapan con un pitido, en qué segundos, y cómo se escriben.

use crate::whisper::Word;
use serde_json::Value;

/// Con qué arranca la lista (se cambia en Ajustes). `*` al final: cualquier terminación.
pub const DEFAULT: [&str; 14] = ["puta*", "puto*", "mierda*", "pelotud*", "boludo de mierda", "concha", "conchud*", "pija", "poronga", "verga", "forro*", "carajo", "fuck*", "shit*"];
/// Aire a cada lado de la palabra: el reconocimiento la recorta un poco.
const PAD: f64 = 0.04;

/// Sin tildes, signos ni mayúsculas.
pub(crate) fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter_map(|c| match c {
            'á' | 'à' | 'ä' => Some('a'),
            'é' | 'è' | 'ë' => Some('e'),
            'í' | 'ì' | 'ï' => Some('i'),
            'ó' | 'ò' | 'ö' => Some('o'),
            'ú' | 'ù' | 'ü' => Some('u'),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .collect()
}

/// La lista elegida; vacía si el pitido está apagado.
pub fn list_of(editor: &Value) -> Vec<String> {
    if editor["censor"] != true {
        return Vec::new();
    }
    match editor["bad_words"].as_array() {
        Some(list) => list.iter().filter_map(Value::as_str).map(str::trim).filter(|w| !w.is_empty()).map(str::to_string).collect(),
        None => DEFAULT.map(str::to_string).to_vec(),
    }
}

fn matches(said: &str, wanted: &str) -> bool {
    match wanted.strip_suffix('*') {
        Some(root) => {
            let root = plain(root);
            !root.is_empty() && said.starts_with(&root)
        }
        None => said == plain(wanted),
    }
}

/// Qué palabras se tapan. Lo marcado a mano manda sobre la lista.
pub fn censored(words: &[Word], list: &[String]) -> Vec<bool> {
    let said: Vec<String> = words.iter().map(|w| plain(&w.w)).collect();
    let mut out = vec![false; words.len()];
    for entry in list {
        let parts: Vec<&str> = entry.split_whitespace().collect();
        if parts.is_empty() || parts.len() > words.len() {
            continue;
        }
        for at in 0..=words.len() - parts.len() {
            if parts.iter().enumerate().all(|(i, part)| matches(&said[at + i], part)) {
                out[at..at + parts.len()].fill(true);
            }
        }
    }
    for (flag, word) in out.iter_mut().zip(words) {
        *flag = word.bleep.unwrap_or(*flag);
    }
    out
}

/// Los segundos del clip que se tapan.
pub fn ranges(words: &[Word], list: &[String]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (word, _) in words.iter().zip(censored(words, list)).filter(|(_, bad)| *bad) {
        let (s, e) = ((word.s - PAD).max(0.0), word.e + PAD);
        match out.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out
}

/// «mierda!» -> «m*****!»
pub fn mask(text: &str) -> String {
    let mut first = true;
    text.chars()
        .map(|c| {
            if !c.is_alphanumeric() || std::mem::take(&mut first) {
                c
            } else {
                '*'
            }
        })
        .collect()
}

/// Las mismas palabras, con las tapadas escritas con asteriscos.
pub fn masked(words: &[Word], list: &[String]) -> Vec<Word> {
    words.iter().zip(censored(words, list)).map(|(w, bad)| if bad { Word { w: mask(&w.w), ..w.clone() } } else { w.clone() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn said(text: &str) -> Vec<Word> {
        text.split(' ').enumerate().map(|(i, w)| Word { s: i as f64, e: i as f64 + 0.5, w: w.into(), ..Word::default() }).collect()
    }

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn encuentra_con_signos_tildes_y_terminaciones() {
        let words = said("¡Mierda! qué MIERDÓN computadora puto");
        assert_eq!(censored(&words, &list(&["mierd*", "puto"])), [true, false, true, false, true]);
        // «computadora» tiene la palabra adentro, pero no empieza con ella
        assert_eq!(censored(&words, &list(&["puta*"])), [false; 5]);
        assert_eq!(censored(&words, &list(&["*"])), [false; 5], "un asterisco solo no tapa todo");
    }

    #[test]
    fn una_frase_entera_se_tapa_junta() {
        let words = said("sos un boludo de mierda boludo");
        assert_eq!(censored(&words, &list(&["boludo de mierda"])), [false, false, true, true, true, false]);
    }

    #[test]
    fn lo_marcado_a_mano_manda() {
        let mut words = said("mierda hola");
        words[0].bleep = Some(false);
        words[1].bleep = Some(true);
        assert_eq!(ranges(&words, &list(&["mierda"])), [(0.96, 1.54)]);
        assert_eq!(masked(&words, &[])[1].w, "h***");
    }

    #[test]
    fn apagado_no_tapa_nada() {
        assert!(list_of(&json!({})).is_empty());
        assert_eq!(list_of(&json!({ "censor": true })).len(), DEFAULT.len());
        assert_eq!(list_of(&json!({ "censor": true, "bad_words": [" uno ", ""] })), ["uno"]);
        assert_eq!(mask("¡Mierda!"), "¡M*****!");
    }
}

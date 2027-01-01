//! Qué le pasa al chat en un momento: se ríe, explota, pide clip o todos escriben lo mismo.
//! Lo usan el Clipper en vivo y el análisis de VODs para puntuar y ponerle nombre a cada momento.

use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// Cuántas personas distintas tienen que escribir lo mismo para que cuente.
pub const ECHO_PEOPLE: usize = 4;
/// Saludos y despedidas, ya reducidos como en `echo_key`.
const GREETINGS: [&str; 16] = ["hola", "buenas", "bunas", "holi", "hi", "hello", "helo", "hey", "saludos", "buenas noches", "buenas tardes", "buen dia", "chau", "adios", "bye", "o7"];
/// Lo mínimo de mensajes para leer el ánimo (con menos, cualquier cosa parece mucho).
const MIN_MESSAGES: usize = 5;
/// Lo más que sube el puntaje por el ánimo.
const MAX_BOOST: f64 = 2.0;

fn pattern(cell: &'static OnceLock<Regex>, text: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(text).expect("expresión regular fija"))
}

/// Risas: jaja, jsjs, ajaj, kkkk, rsrs, xd, KEKW, LUL, emojis…
pub fn is_laugh(text: &str) -> bool {
    static LAUGH: OnceLock<Regex> = OnceLock::new();
    pattern(&LAUGH, r"(?i)(?:j[ajeiks]){2,}|(?:aj){2,}|(?:ha){2,}|k{4,}|(?:rs){2,}|\bx+d+\b|\blo+l+\b|lmao|kek|omegalul|\blul\b|icant|💀|😂|🤣|😭").is_match(text)
}

/// Sorpresa o hype: NOOO, QUE, WTF, POG, golazo, W…
pub fn is_hype(text: &str) -> bool {
    static HYPE: OnceLock<Regex> = OnceLock::new();
    pattern(&HYPE, r"(?i)\b(?:no{2,}|wtf|omg|q+u+e{2,}|wo+w|pog\w*|insane|que paso|nashe|bro+|gola+zo+|vamo+s?|let'?s ?go+|w+)\b|^\s*q+u+e+\s*[?!]*\s*$|\bque\s*\?{2,}|!{2,}|\?{3,}|🔥|😱").is_match(text)
}

/// Alguien pide que se clipee.
pub fn asks_clip(text: &str) -> bool {
    static CLIP: OnceLock<Regex> = OnceLock::new();
    pattern(&CLIP, r"(?i)\bclip\w*|\bklip\w*").is_match(text)
}

/// El mensaje reducido para comparar: minúsculas, sin signos, sin letras estiradas y sin palabras repetidas.
/// Las risas quedan todas como «jaja». `None`: demasiado largo para ser un eco.
pub fn echo_key(text: &str) -> Option<String> {
    let lower: String = text.trim().to_lowercase().chars().map(|c| if c.is_alphanumeric() || c.is_whitespace() || !c.is_ascii() { c } else { ' ' }).collect();
    let mut words: Vec<String> = Vec::new();
    for word in lower.split_whitespace() {
        // Sin letras estiradas: «nooooo» y «noo» son lo mismo
        let mut short = String::new();
        let mut run = (' ', 0);
        for c in word.chars() {
            run = if c == run.0 { (c, run.1 + 1) } else { (c, 1) };
            if run.1 == 1 {
                short.push(c);
            }
        }
        if !words.contains(&short) {
            words.push(short);
        }
    }
    if words.is_empty() || words.len() > 4 {
        return None;
    }
    let key = words.join(" ");
    // Los saludos se repiten siempre (al arrancar, al llegar un raid): no son una reacción
    if GREETINGS.contains(&key.as_str()) {
        return None;
    }
    if is_laugh(&key) && key.chars().all(|c| "jajeiksrhxdl ".contains(c)) {
        return Some("jaja".to_string());
    }
    Some(key)
}

/// Lo que se leyó del chat en un rato.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reading {
    /// Nombre para el momento («Risas en el chat», «Piden clip», …).
    pub label: Option<String>,
    /// Por cuánto se multiplica el puntaje (1 = nada especial).
    pub boost: f64,
    /// Lo que muchos escribieron igual, con cuántas personas.
    pub echo: Option<(String, usize)>,
}

/// Lo más repetido por personas distintas: (cómo se ve, personas).
pub fn echo_of<'a>(messages: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<(String, usize)> {
    echo_of_at_least(messages, ECHO_PEOPLE)
}

/// Como `echo_of`, pidiendo `min` personas: en un canal chico alcanzan menos.
pub fn echo_of_at_least<'a>(messages: impl IntoIterator<Item = (&'a str, &'a str)>, min: usize) -> Option<(String, usize)> {
    let mut people: HashMap<String, (HashSet<String>, String)> = HashMap::new();
    for (user, text) in messages {
        if text.trim_start().starts_with('!') {
            continue;
        }
        if let Some(key) = echo_key(text) {
            let entry = people.entry(key).or_insert_with(|| (HashSet::new(), text.trim().to_string()));
            entry.0.insert(user.to_lowercase());
        }
    }
    people.into_iter().map(|(_, (users, shown))| (shown, users.len())).filter(|(_, n)| *n >= min).max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
}

/// Lee el ánimo de unos mensajes (usuario, texto).
pub fn read<'a>(messages: impl IntoIterator<Item = (&'a str, &'a str)>) -> Reading {
    let list: Vec<(&str, &str)> = messages.into_iter().filter(|(_, text)| !text.trim().is_empty() && !text.trim_start().starts_with('!')).collect();
    if list.len() < MIN_MESSAGES {
        return Reading { boost: 1.0, ..Reading::default() };
    }
    let total = list.len() as f64;
    let everyone: HashSet<String> = list.iter().map(|(u, _)| u.to_lowercase()).collect();
    let laughs = list.iter().filter(|(_, t)| is_laugh(t)).count() as f64 / total;
    let hype = list.iter().filter(|(_, t)| is_hype(t)).count() as f64 / total;
    let clip_people = list.iter().filter(|(_, t)| asks_clip(t)).map(|(u, _)| u.to_lowercase()).collect::<HashSet<_>>().len();
    // Un eco cuenta si es una buena parte de los que escriben
    let echo = echo_of(list.iter().copied()).filter(|(_, n)| *n as f64 >= everyone.len() as f64 * 0.3);
    let label = if clip_people >= 3 {
        Some("Piden clip".to_string())
    } else if let Some((text, n)) = &echo {
        Some(format!("{n} ponen «{}»", short(text)))
    } else if laughs >= 0.35 {
        Some("Risas en el chat".to_string())
    } else if hype >= 0.35 {
        Some("El chat explota".to_string())
    } else {
        None
    };
    let boost = 1.0 + 0.6 * laughs + 0.4 * hype + if echo.is_some() { 0.3 } else { 0.0 } + if clip_people >= 3 { 0.3 } else { 0.0 };
    Reading { label, boost: (boost.min(MAX_BOOST) * 100.0).round() / 100.0, echo }
}

fn short(text: &str) -> String {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= 18 {
        return text;
    }
    text.chars().take(17).collect::<String>() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(lines: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
        lines.to_vec()
    }

    #[test]
    fn reconoce_risas_de_todos_lados() {
        for text in ["jajaja", "JSJSJS", "ajajaj", "kkkkkk", "rsrsrs", "XDDD", "KEKW", "OMEGALUL", "LUL", "😂😂", "jajsjajs"] {
            assert!(is_laugh(text), "{text}");
        }
        for text in ["hola", "kick", "ja", "que tal"] {
            assert!(!is_laugh(text), "{text}");
        }
        assert!(is_hype("NOOOOO") && is_hype("GOLAZOOO") && is_hype("W") && is_hype("POGGERS"));
        for text in ["QUE", "que?", "queeee", "no entiendo que??"] {
            assert!(is_hype(text), "{text}");
        }
        for text in ["buenas noches", "creo que si", "que juego es", "que hora es?"] {
            assert!(!is_hype(text), "{text}");
        }
        assert!(asks_clip("CLIP IT") && asks_clip("clipeen eso"));
    }

    #[test]
    fn el_eco_junta_lo_mismo_escrito_distinto() {
        assert_eq!(echo_key("NOOOOO!!!"), echo_key("noo"));
        assert_eq!(echo_key("KEKW KEKW KEKW").as_deref(), Some("kekw"));
        assert_eq!(echo_key("jajajajaja").as_deref(), Some("jaja"));
        assert_eq!(echo_key("JSJSJS").as_deref(), Some("jaja"));
        assert_eq!(echo_key("esto es un mensaje bastante largo"), None);
        assert_eq!(echo_key("HOLAAAA"), None);
        assert_eq!(echo_key("buenas noches!!"), None);
        let found = echo_of(chat(&[("a", "KEKW"), ("b", "kekw kekw"), ("c", "KEKWWW"), ("d", "KEKW"), ("d", "KEKW"), ("e", "hola")]));
        assert_eq!(found.map(|f| f.1), Some(4));
        // La misma persona repitiendo no es un eco
        assert_eq!(echo_of(chat(&[("a", "W"), ("a", "W"), ("a", "W"), ("a", "W"), ("b", "W")])), None);
    }

    #[test]
    fn le_pone_nombre_al_momento() {
        let laughs = read(chat(&[("a", "jajaja"), ("b", "JAJAJAJ"), ("c", "KEKW"), ("d", "jsjsjs"), ("e", "que paso"), ("f", "hola")]));
        assert!(laughs.boost > 1.3, "{laughs:?}");
        assert_eq!(laughs.label.as_deref(), Some("Risas en el chat"));
        let echo = read(chat(&[("a", "jajaja"), ("b", "JAJAJAJ"), ("c", "jsjsjs"), ("d", "ajajaj"), ("e", "hola"), ("f", "ok")]));
        assert_eq!(echo.label.as_deref(), Some("4 ponen «jajaja»"));
        let clip = read(chat(&[("a", "CLIP"), ("b", "clip it"), ("c", "clipeen"), ("d", "jaja"), ("e", "ok")]));
        assert_eq!(clip.label.as_deref(), Some("Piden clip"));
        let calm = read(chat(&[("a", "hola"), ("b", "buenas"), ("c", "como va"), ("d", "cual es el juego"), ("e", "saludos")]));
        assert_eq!((calm.label, calm.boost), (None, 1.0));
        let few = read(chat(&[("a", "jaja")]));
        assert_eq!(few.boost, 1.0);
        let hype = read(chat(&[("a", "NOOOO"), ("b", "WTF"), ("c", "QUEEE"), ("d", "!!!"), ("e", "ok"), ("f", "dale")]));
        assert_eq!(hype.label.as_deref(), Some("El chat explota"));
    }
}

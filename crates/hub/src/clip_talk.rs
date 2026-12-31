//! Lo que se dice en un clip: sirve para saber si vale la pena, para no cortarlo a mitad de una frase
//! y para proponerle un nombre. Trabaja con las palabras y los tiempos que da el reconocimiento de voz.

use crate::clip_censor;
use crate::whisper::Word;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::OnceLock;

/// Un silencio así de largo separa dos frases aunque no haya punto.
const PAUSE: f64 = 0.7;
/// Lo más que se recorta de cada punta para no dejar una frase por la mitad.
const TRIM: f64 = 8.0;
/// Cuánto tiene que quedar siempre alrededor del momento.
const KEEP_BEFORE: f64 = 6.0;
const KEEP_AFTER: f64 = 3.0;
/// Aire antes de la primera palabra y después de la última.
const AIR: f64 = 0.25;
/// Lo dicho a esta distancia del momento vale entero; más lejos, la mitad.
const NEAR: f64 = 12.0;
const MAX_BOOST: f64 = 1.6;
/// Un grito en un clip donde casi nadie habla suele ser música, un golpe o el juego.
const NOISE_BOOST: f64 = 0.6;
const FEW_WORDS: usize = 5;
const TITLE_WORDS: usize = 9;
const TITLE_CHARS: usize = 56;

/// Frases que suelen acompañar un buen momento, sin tildes ni signos, y cuánto suman.
const PHRASES: [(f64, &str); 6] = [
    (0.30, r"\bclip(?:e\w*|\w*lo)\b|\bhace(?:me|n)? clip\b|\bese (?:es|va) (?:un )?clip\b|\bclip it\b|\bclip that\b"),
    (0.25, r"\bno (?:puede|podia) ser\b|\bno (?:lo|te) (?:puedo )?cre\w*\b|\bno way\b|\bque (?:acaba|acabo) de pasar\b|\bque (?:paso|fue eso)\b|\bno me (?:digas|jodas)\b|\bnao acredito\b|\bmeu deus\b"),
    (0.20, r"\bgo+l(?:azo)?\b|\bvamo+s\b|\bganamos\b|\bgane\b|\blo (?:logre|hice|mate)\b|\bles? ganamos\b|\blets go\b|\btoma\b"),
    (0.20, r"\bme (?:muero|cago|mato|asuste|quiero (?:morir|matar))\b|\bque susto\b|\bme estas (?:jodiendo|cargando)\b|\bque hij[oa] de\b|\bholy\b|\boh my god\b"),
    (0.15, r"\bque (?:haces|hace|hiciste|hizo|decis|dice|mierda|carajo|verga|locura|asco|golazo)\b|\bmira(?:lo|la)? (?:eso|esto|lo que)\b|\bwhat the\b"),
    (0.10, r"\b(?:boludo|boluda|bolud[oa]s|chabon|amigo|dios|dale)\b.*\b(?:boludo|boluda|bolud[oa]s|chabon|amigo|dios|dale)\b"),
];

/// Lo que se entendió de un clip.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Study {
    /// Por cuánto se multiplica el puntaje (1 = nada especial).
    pub boost: f64,
    /// Lo más llamativo que se dijo.
    pub quote: String,
    /// El nombre que se propone.
    pub title: String,
    /// Desde y hasta dónde usar el clip para no partir frases (`None`: entero).
    pub range: Option<(f64, f64)>,
    /// El grito no parece una voz.
    pub noise: bool,
}

impl Study {
    /// Lo que se guarda en la biblioteca, sin las palabras (van en la edición).
    pub fn saved(&self) -> Value {
        json!({ "boost": (self.boost * 100.0).round() / 100.0, "quote": self.quote, "title": self.title, "noise": self.noise })
    }
}

/// Una frase: sus palabras seguidas.
#[derive(Debug, Clone, PartialEq)]
pub struct Sentence {
    pub s: f64,
    pub e: f64,
    pub text: String,
    /// Si empieza de verdad ahí (hubo una pausa o un punto antes) y si termina de verdad.
    pub opens: bool,
    pub closes: bool,
}

fn ends(word: &str) -> bool {
    word.trim_end_matches(['"', '»', ')']).ends_with(['.', '?', '!', '…'])
}

/// Parte lo dicho en frases, por los signos y por las pausas.
pub fn sentences(words: &[Word], duration: f64) -> Vec<Sentence> {
    let mut out: Vec<Sentence> = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let cut = match i.checked_sub(1).map(|p| &words[p]) {
            Some(before) => ends(&before.w) || word.s - before.e >= PAUSE,
            // La primera palabra pegada al borde puede ser la mitad de una frase
            None => true,
        };
        let opens = if i == 0 { word.s >= PAUSE } else { cut };
        let closes = match words.get(i + 1) {
            Some(next) => ends(&word.w) || next.s - word.e >= PAUSE,
            // Whisper le pone punto a la última palabra aunque la frase siga: manda el silencio
            None => duration - word.e >= PAUSE,
        };
        match out.last_mut() {
            Some(last) if !cut => {
                last.text.push(' ');
                last.text.push_str(word.w.trim());
                (last.e, last.closes) = (word.e, closes);
            }
            _ => out.push(Sentence { s: word.s, e: word.e, text: word.w.trim().to_string(), opens, closes }),
        }
    }
    out
}

fn plain(text: &str) -> String {
    text.split_whitespace().map(clip_censor::plain).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Cuánto suma una frase por lo que dice.
fn weight(text: &str) -> f64 {
    static RULES: OnceLock<Vec<(f64, Regex)>> = OnceLock::new();
    let rules = RULES.get_or_init(|| PHRASES.iter().map(|(w, r)| (*w, Regex::new(r).expect("expresión fija"))).collect());
    let text = plain(text);
    rules.iter().filter(|(_, rule)| rule.is_match(&text)).map(|(w, _)| w).sum()
}

/// Dónde empezar y terminar para no partir frases. `peak`: el segundo del momento dentro del clip.
fn range(list: &[Sentence], duration: f64, peak: f64) -> Option<(f64, f64)> {
    let mut start = 0.0;
    if list.first().is_some_and(|f| !f.opens) {
        let limit = TRIM.min(peak - KEEP_BEFORE);
        if let Some(next) = list.iter().skip(1).find(|s| s.opens).filter(|s| s.s - AIR <= limit) {
            start = (next.s - AIR).max(0.0);
        }
    }
    let mut end = duration;
    if list.last().is_some_and(|l| !l.closes) {
        let limit = (duration - TRIM).max(peak + KEEP_AFTER);
        if let Some(last) = list.iter().rev().skip(1).find(|s| s.closes).filter(|s| s.e + AIR >= limit) {
            end = (last.e + AIR).min(duration);
        }
    }
    let round = |t: f64| (t * 100.0).round() / 100.0;
    (start > 0.0 || end < duration).then(|| (round(start), round(end)))
}

/// Recorta por palabras enteras y le saca lo que sobra en las puntas.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut cut = false;
    for (i, word) in text.split_whitespace().enumerate() {
        if i >= TITLE_WORDS || out.chars().count() + word.chars().count() + 1 > TITLE_CHARS {
            cut = true;
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    let clean = out.trim_end_matches(['.', ',', ';', ':', '-', '…']).trim_start_matches(['-', ' ', ',', '.']);
    let mut letters = clean.chars();
    let title = match letters.next() {
        Some(first) => first.to_uppercase().collect::<String>() + letters.as_str(),
        None => String::new(),
    };
    if cut { format!("{title}…") } else { title }
}

/// Alguna palabra de la lista de fábrica: no va en un nombre que después se publica.
fn rude(text: &str) -> bool {
    let list = clip_censor::DEFAULT.map(str::to_string);
    let words: Vec<Word> = text.split_whitespace().map(|w| Word { w: w.to_string(), ..Word::default() }).collect();
    clip_censor::censored(&words, &list).iter().any(|bad| *bad)
}

/// Lee un clip. `peak`: el segundo del momento; `shout`: se cortó solo por un pico de sonido.
pub fn study(words: &[Word], duration: f64, peak: f64, shout: bool) -> Study {
    let list = sentences(words, duration);
    let distance = |s: &Sentence| if s.s <= peak && peak <= s.e { 0.0 } else { (s.s - peak).abs().min((s.e - peak).abs()) };
    let scored: Vec<(f64, &Sentence)> = list.iter().map(|s| (weight(&s.text) * if distance(s) <= NEAR { 1.0 } else { 0.5 }, s)).collect();
    let noise = shout && words.len() <= FEW_WORDS;
    let boost = if noise { NOISE_BOOST } else { (1.0 + scored.iter().map(|(w, _)| w).sum::<f64>()).min(MAX_BOOST) };
    // Lo más llamativo; si nada se destaca, lo que se dijo justo en el momento
    let best = scored
        .iter()
        .filter(|(w, _)| *w > 0.0)
        .max_by(|a, b| a.0.total_cmp(&b.0).then(distance(b.1).total_cmp(&distance(a.1))))
        .or_else(|| scored.iter().filter(|(_, s)| distance(s) <= NEAR && s.text.split_whitespace().count() >= 3).min_by(|a, b| distance(a.1).total_cmp(&distance(b.1))))
        .map(|(_, s)| *s);
    let named = best.filter(|s| !rude(&s.text)).or_else(|| {
        let good = list.iter().filter(|s| !rude(&s.text) && distance(s) <= NEAR && (3..=12).contains(&s.text.split_whitespace().count()));
        good.min_by(|a, b| distance(a).total_cmp(&distance(b)))
    });
    Study { boost, quote: best.map(|s| tidy(&s.text)).unwrap_or_default(), title: named.map(|s| tidy(&s.text)).unwrap_or_default(), range: range(&list, duration, peak), noise }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// «hola.» a los 2 s y 0,3 s por palabra; `|` es una pausa de 1 s.
    fn said(from: f64, text: &str) -> Vec<Word> {
        let mut t = from;
        let mut out = Vec::new();
        for w in text.split_whitespace() {
            if w == "|" {
                t += 1.0;
                continue;
            }
            out.push(Word { s: t, e: t + 0.25, w: w.to_string(), ..Word::default() });
            t += 0.3;
        }
        out
    }

    #[test]
    fn las_frases_se_parten_por_signos_y_por_pausas() {
        let list = sentences(&said(2.0, "Hola a todos. Vamos a jugar | bueno dale"), 30.0);
        assert_eq!(list.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["Hola a todos.", "Vamos a jugar", "bueno dale"]);
        assert!(list.iter().all(|s| s.opens && s.closes));
    }

    #[test]
    fn no_corta_a_mitad_de_una_frase() {
        // Empieza hablando desde el segundo 0 y termina hablando
        let mut words = said(0.0, "que te decía antes. Mirá lo que hace este");
        words.extend(said(20.0, "No puede ser. Y entonces cuando yo"));
        let duration = words.last().unwrap().e + 0.1;
        let found = study(&words, duration, 15.0, false).range.unwrap();
        assert!((found.0 - (1.2 - AIR)).abs() < 0.02, "{found:?}");
        assert!((found.1 - (20.85 + AIR)).abs() < 0.02, "{found:?}");
    }

    #[test]
    fn el_recorte_nunca_se_come_el_momento() {
        // La primera frase entera arranca pegada al momento: mejor dejarlo como está
        let mut words = said(0.0, "bla bla bla bla bla");
        words.extend(said(9.0, "Mirá esto."));
        assert_eq!(study(&words, 40.0, 10.0, false).range, None);
        assert_eq!(study(&[], 40.0, 10.0, false).range, None);
    }

    #[test]
    fn lo_que_se_dice_cambia_el_puntaje_y_da_el_nombre() {
        let mut words = said(3.0, "Bueno acá vamos de nuevo.");
        words.extend(said(15.0, "¡No puede ser, amigo!"));
        words.extend(said(20.0, "Clipeá eso."));
        let found = study(&words, 40.0, 15.0, true);
        assert!(found.boost >= 1.5, "{found:?}");
        assert!(["¡No puede ser, amigo!", "Clipeá eso"].contains(&found.title.as_str()), "{found:?}");
        let calm = study(&said(3.0, "Bueno ahora voy a abrir el inventario tranquilo."), 40.0, 5.0, true);
        assert_eq!((calm.boost, calm.title.as_str()), (1.0, "Bueno ahora voy a abrir el inventario tranquilo"));
    }

    #[test]
    fn un_grito_sin_voz_vale_menos_y_solo_si_se_corto_por_el_grito() {
        assert!(study(&said(3.0, "Eh"), 40.0, 15.0, true).noise);
        assert_eq!(study(&[], 40.0, 15.0, true).boost, NOISE_BOOST);
        assert_eq!(study(&[], 40.0, 15.0, false).boost, 1.0);
    }

    #[test]
    fn el_nombre_no_lleva_malas_palabras() {
        let mut words = said(14.0, "¡Qué hacés, la concha!");
        words.extend(said(17.0, "Me asusté con eso."));
        let found = study(&words, 40.0, 15.0, false);
        assert_eq!(found.title, "Me asusté con eso");
    }

    #[test]
    fn un_nombre_largo_se_corta_entre_palabras() {
        let title = tidy("- entonces yo le dije que no podía ser que siempre pasara lo mismo con él");
        assert!(title.ends_with('…') && title.starts_with("Entonces") && title.chars().count() <= TITLE_CHARS + 1, "{title}");
    }
}

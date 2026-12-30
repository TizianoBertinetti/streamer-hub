//! Lo que se edita de a uno en la línea de tiempo del clip: bloques (tramos quitados, zooms, velocidades,
//! textos, sonidos y música) y palabras de los subtítulos. Todo trabaja sobre `clip.edit`.

use crate::clip_subs;
use crate::clip_timeline::clean_ranges;
use crate::clipper::clean_cuts;
use crate::whisper::Word;
use serde_json::{json, Value};

/// Las listas de bloques que se pueden mover o quitar de a uno.
pub const LISTS: [&str; 5] = ["cuts", "zooms", "speeds", "notes", "sounds"];
/// Lo más corto que puede quedar un bloque.
const MIN_LENGTH: f64 = 0.2;

fn round(t: f64) -> f64 {
    (t * 100.0).round() / 100.0
}

fn limits(list: &str) -> (f64, f64) {
    if list == "zooms" {
        (1.0, 3.0)
    } else {
        (0.5, 2.0)
    }
}

/// Mueve o estira un bloque; `value` cambia el zoom, la velocidad o el volumen. Lo que se pise con otro se acomoda.
pub fn move_block(edit: &mut Value, list: &str, index: usize, s: f64, e: f64, value: Option<f64>, duration: f64) -> Result<(), String> {
    let (s, e) = (round(s.clamp(0.0, duration)), round(e.clamp(0.0, duration)));
    if list != "sounds" && e - s < MIN_LENGTH {
        return Err("El bloque queda muy corto.".into());
    }
    if list == "music" {
        if !edit["music"].is_object() {
            return Err("Este clip no tiene música.".into());
        }
        edit["music"]["s"] = json!(s);
        edit["music"]["e"] = json!(e);
        return Ok(());
    }
    if !LISTS.contains(&list) {
        return Err("No conozco ese tipo de bloque.".into());
    }
    let mut items = edit[list].as_array().cloned().unwrap_or_default();
    if index >= items.len() {
        return Err("Ese bloque ya no está.".into());
    }
    match list {
        "cuts" => {
            items[index] = json!([s, e]);
            let kept = clean_cuts(&items, 0.0, duration);
            if kept.is_empty() {
                return Err("No puede quedar un video vacío.".into());
            }
            edit["cuts"] = json!(kept.iter().map(|(a, b)| [*a, *b]).collect::<Vec<_>>());
        }
        "sounds" => {
            items[index]["s"] = json!(s);
            if let Some(volume) = value {
                items[index]["volume"] = json!(round(volume.clamp(0.0, 1.5)));
            }
            edit["sounds"] = json!(items);
        }
        "notes" => {
            items[index]["s"] = json!(s);
            items[index]["e"] = json!(e);
            edit["notes"] = json!(items);
        }
        _ => {
            let (low, high) = limits(list);
            let v = value.or(items[index]["v"].as_f64()).unwrap_or(1.0).clamp(low, high);
            items.remove(index);
            // El que se mueve manda: a los vecinos se les saca lo que pisa
            let mut free = Vec::new();
            for item in items {
                let (a, b, old) = (item["s"].as_f64().unwrap_or(0.0), item["e"].as_f64().unwrap_or(0.0), item["v"].clone());
                for (from, to) in [(a, b.min(s)), (a.max(e), b)] {
                    if to - from >= MIN_LENGTH {
                        free.push(json!({ "s": round(from), "e": round(to), "v": old }));
                    }
                }
            }
            free.push(json!({ "s": s, "e": e, "v": v }));
            edit[list] = json!(clean_ranges(&json!(free), 0.0, duration, low, high).iter().map(|(s, e, v)| json!({ "s": s, "e": e, "v": v })).collect::<Vec<_>>());
        }
    }
    Ok(())
}

pub fn remove_block(edit: &mut Value, list: &str, index: usize) -> Result<(), String> {
    if list == "music" {
        edit["music"] = Value::Null;
        return Ok(());
    }
    if !LISTS.contains(&list) {
        return Err("No conozco ese tipo de bloque.".into());
    }
    let items = edit[list].as_array_mut().filter(|l| index < l.len()).ok_or("Ese bloque ya no está.")?;
    items.remove(index);
    Ok(())
}

/// Las palabras tal como se ven, con lo que se había corregido a mano como texto ya aplicado.
/// Los números de palabra de la ventana cuentan sobre esta lista.
pub fn words_of(edit: &Value) -> Vec<Word> {
    let words: Vec<Word> = serde_json::from_value(edit["words"].clone()).unwrap_or_default();
    let Some(typed) = edit["subs_text"].as_str() else { return words };
    let per_line = clip_subs::typed_lines(edit);
    clip_subs::lines_for(&words, per_line, Some(typed), per_line)
        .into_iter()
        .flat_map(|g| g.words.into_iter().enumerate().map(|(i, w)| Word { line: (i == 0).then_some(true), ..w }))
        .collect()
}

fn store(edit: &mut Value, words: &[Word]) {
    edit["words"] = json!(words);
    if let Some(map) = edit.as_object_mut() {
        map.remove("subs_text");
        map.remove("subs_lines");
    }
}

/// Un cambio sobre las palabras de los subtítulos.
#[derive(Debug, Clone, PartialEq)]
pub enum WordEdit {
    /// Corrige una palabra. Con varias se reparte el tiempo; vacía, la saca.
    Text(usize, String),
    /// La línea se parte antes de esta palabra.
    Split(usize),
    /// Esta palabra sigue en la línea de la anterior.
    Join(usize),
    /// Corre un grupo de palabras (desde, hasta inclusive) estos segundos, sin pisar a las vecinas.
    Shift(usize, usize, f64),
    /// Saca un grupo de palabras (desde, hasta inclusive).
    Remove(usize, usize),
    /// Tapar con un pitido, o no.
    Bleep(usize, bool),
}

pub fn edit_words(edit: &mut Value, change: &WordEdit, duration: f64) -> Result<(), String> {
    let mut words = words_of(edit);
    let gone = "Esa palabra ya no está.";
    let check = |i: usize| if i < words.len() { Ok(()) } else { Err(gone.to_string()) };
    match change {
        WordEdit::Text(i, text) => {
            check(*i)?;
            let old = words[*i].clone();
            let fresh: Vec<&str> = text.split_whitespace().collect();
            let step = (old.e - old.s) / fresh.len().max(1) as f64;
            let new: Vec<Word> = fresh
                .iter()
                .enumerate()
                .map(|(n, w)| Word { s: old.s + n as f64 * step, e: old.s + (n + 1) as f64 * step, w: (*w).to_string(), line: if n == 0 { old.line } else { None }, bleep: old.bleep })
                .collect();
            let first_of_line = new.is_empty() && old.line == Some(true);
            words.splice(*i..=*i, new);
            if let Some(next) = words.get_mut(*i).filter(|_| first_of_line) {
                next.line = Some(true);
            }
        }
        WordEdit::Split(i) => {
            check(*i)?;
            words[*i].line = Some(true);
        }
        WordEdit::Join(i) => {
            check(*i)?;
            words[*i].line = Some(false);
        }
        WordEdit::Shift(from, to, delta) => {
            check(*to)?;
            if from > to {
                return Err(gone.into());
            }
            let low = if *from == 0 { 0.0 } else { words[from - 1].e };
            let high = words.get(to + 1).map_or(duration, |w| w.s);
            let delta = delta.clamp((low - words[*from].s).min(0.0), (high - words[*to].e).max(0.0));
            for word in &mut words[*from..=*to] {
                (word.s, word.e) = (round(word.s + delta), round(word.e + delta));
            }
        }
        WordEdit::Remove(from, to) => {
            check(*to)?;
            if from > to {
                return Err(gone.into());
            }
            words.drain(*from..=*to);
        }
        WordEdit::Bleep(i, on) => {
            check(*i)?;
            words[*i].bleep = Some(*on);
        }
    }
    store(edit, &words);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Value {
        json!({ "words": [{ "s": 1.0, "e": 1.4, "w": "hola" }, { "s": 1.4, "e": 2.0, "w": "chat" }, { "s": 3.0, "e": 3.5, "w": "que" }, { "s": 3.5, "e": 4.0, "w": "jugada" }] })
    }

    fn texts(edit: &Value) -> Vec<String> {
        words_of(edit).into_iter().map(|w| w.w).collect()
    }

    #[test]
    fn mover_un_zoom_empuja_a_los_vecinos() {
        let mut edit = json!({ "zooms": [{ "s": 1, "e": 3, "v": 1.3 }, { "s": 5, "e": 8, "v": 1.6 }] });
        move_block(&mut edit, "zooms", 0, 6.0, 7.0, None, 20.0).unwrap();
        // El de 5 a 8 queda partido alrededor del que se movió
        assert_eq!(edit["zooms"], json!([{ "s": 5.0, "e": 6.0, "v": 1.6 }, { "s": 6.0, "e": 7.0, "v": 1.3 }, { "s": 7.0, "e": 8.0, "v": 1.6 }]));
        move_block(&mut edit, "zooms", 1, 6.0, 7.0, Some(9.0), 20.0).unwrap();
        assert_eq!(edit["zooms"][1]["v"], 3.0, "el valor queda en rango");
        assert!(move_block(&mut edit, "zooms", 9, 1.0, 2.0, None, 20.0).is_err());
        assert!(move_block(&mut edit, "zooms", 0, 1.0, 1.1, None, 20.0).is_err());
    }

    #[test]
    fn cada_bloque_se_saca_solo() {
        let mut edit = json!({ "cuts": [[1, 2], [4, 5]], "speeds": [{ "s": 1, "e": 2, "v": 2 }], "music": { "file": "a.mp3" } });
        remove_block(&mut edit, "cuts", 0).unwrap();
        assert_eq!(edit["cuts"], json!([[4, 5]]));
        assert_eq!(edit["speeds"].as_array().unwrap().len(), 1, "lo demás queda");
        move_block(&mut edit, "music", 0, 2.0, 6.0, None, 10.0).unwrap();
        assert_eq!((edit["music"]["s"].as_f64(), edit["music"]["file"].as_str()), (Some(2.0), Some("a.mp3")));
        remove_block(&mut edit, "music", 0).unwrap();
        assert!(edit["music"].is_null());
        assert!(remove_block(&mut edit, "words", 0).is_err());
    }

    #[test]
    fn un_corte_no_puede_vaciar_el_video() {
        let mut edit = json!({ "cuts": [[1, 2]] });
        assert!(move_block(&mut edit, "cuts", 0, 0.0, 10.0, None, 10.0).is_err());
        assert_eq!(edit["cuts"], json!([[1, 2]]));
    }

    #[test]
    fn corregir_una_palabra_no_toca_a_las_demas() {
        let mut edit = words();
        edit_words(&mut edit, &WordEdit::Text(1, "mi gente".into()), 10.0).unwrap();
        assert_eq!(texts(&edit), ["hola", "mi", "gente", "que", "jugada"]);
        let all = words_of(&edit);
        assert_eq!((all[1].s, all[2].e, all[3].s), (1.4, 2.0, 3.0));
        edit_words(&mut edit, &WordEdit::Text(0, "  ".into()), 10.0).unwrap();
        assert_eq!(texts(&edit), ["mi", "gente", "que", "jugada"]);
    }

    #[test]
    fn partir_y_unir_lineas() {
        let mut edit = words();
        let lines = |edit: &Value| clip_subs::group_words_max(&words_of(edit), 4).iter().map(|g| g.words.len()).collect::<Vec<_>>();
        assert_eq!(lines(&edit), [2, 2]);
        edit_words(&mut edit, &WordEdit::Split(1), 10.0).unwrap();
        assert_eq!(lines(&edit), [1, 1, 2]);
        edit_words(&mut edit, &WordEdit::Join(1), 10.0).unwrap();
        assert_eq!(lines(&edit), [2, 2]);
    }

    #[test]
    fn correr_una_linea_no_pisa_a_las_vecinas() {
        let mut edit = words();
        edit_words(&mut edit, &WordEdit::Shift(2, 3, -5.0), 10.0).unwrap();
        let all = words_of(&edit);
        assert_eq!((all[2].s, all[3].e), (2.0, 3.0));
        edit_words(&mut edit, &WordEdit::Shift(2, 3, 50.0), 10.0).unwrap();
        assert_eq!(words_of(&edit)[3].e, 10.0);
    }

    #[test]
    fn lo_corregido_como_texto_se_conserva() {
        let mut edit = words();
        edit["subs_text"] = json!("hola gente\nque jugada");
        edit["subs_lines"] = json!(4);
        assert_eq!(texts(&edit), ["hola", "gente", "que", "jugada"]);
        edit_words(&mut edit, &WordEdit::Bleep(3, true), 10.0).unwrap();
        assert!(edit["subs_text"].is_null());
        assert_eq!((texts(&edit)[1].as_str(), words_of(&edit)[3].bleep), ("gente", Some(true)));
        edit_words(&mut edit, &WordEdit::Remove(0, 1), 10.0).unwrap();
        assert_eq!(texts(&edit), ["que", "jugada"]);
        assert!(edit_words(&mut edit, &WordEdit::Remove(0, 5), 10.0).is_err());
    }
}

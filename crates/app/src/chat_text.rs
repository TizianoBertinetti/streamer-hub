//! Texto del chat para la app: separa las palabras de los emotes para dibujarlos como imágenes.
//! Los de Kick llegan como `[emote:37226:KEKW]`; los de Twitch y 7TV, como una palabra más.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Text(String),
    Emote { name: String, url: String },
}

fn push_text(out: &mut Vec<Piece>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(Piece::Text(last)) = out.last_mut() {
        last.push_str(text);
    } else {
        out.push(Piece::Text(text.to_string()));
    }
}

/// Busca emotes en las palabras de un tramo de texto, respetando los espacios.
fn push_words(out: &mut Vec<Piece>, text: &str, find: &impl Fn(&str) -> Option<String>) {
    let mut rest = text;
    while !rest.is_empty() {
        let start = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
        push_text(out, &rest[..start]);
        rest = &rest[start..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..end];
        match find(word) {
            Some(url) if !word.is_empty() => out.push(Piece::Emote { name: word.to_string(), url }),
            _ => push_text(out, word),
        }
        rest = &rest[end..];
    }
}

/// Parte un mensaje. `native`: los emotes propios de la plataforma; `lookup`: los de 7TV.
pub fn pieces(message: &str, native: Option<&BTreeMap<String, String>>, lookup: impl Fn(&str) -> Option<String>) -> Vec<Piece> {
    let find = |word: &str| native.and_then(|map| map.get(word).cloned()).or_else(|| lookup(word));
    let mut out = Vec::new();
    let mut rest = message;
    while let Some(start) = rest.find("[emote:") {
        push_words(&mut out, &rest[..start], &find);
        let tail = &rest[start + "[emote:".len()..];
        let Some(end) = tail.find(']') else {
            push_text(&mut out, &rest[start..]);
            return out;
        };
        let inner = &tail[..end];
        let (id, name) = inner.split_once(':').unwrap_or((inner, inner));
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
            out.push(Piece::Emote { name: name.to_string(), url: format!("https://files.kick.com/emotes/{id}/fullsize") });
        } else {
            push_text(&mut out, &format!(":{name}:"));
        }
        rest = &tail[end + 1..];
    }
    push_words(&mut out, rest, &find);
    out
}

/// El mensaje solo con texto (los emotes, por su nombre).
pub fn readable(message: &str) -> String {
    pieces(message, None, |_| None)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => text,
            Piece::Emote { name, .. } => format!(":{name}:"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_emotes_de_kick_se_leen_por_su_nombre() {
        assert_eq!(readable("hola [emote:37226:KEKW] jaja"), "hola :KEKW: jaja");
        assert_eq!(readable("[emote:1:A][emote:2:B]"), ":A::B:");
        assert_eq!(readable("sin emotes, ñandú"), "sin emotes, ñandú");
        assert_eq!(readable("roto [emote:5:X"), "roto [emote:5:X");
    }

    #[test]
    fn el_emote_de_kick_trae_su_imagen() {
        let found = pieces("hola [emote:37226:KEKW]", None, |_| None);
        assert_eq!(found[0], Piece::Text("hola ".into()));
        assert_eq!(found[1], Piece::Emote { name: "KEKW".into(), url: "https://files.kick.com/emotes/37226/fullsize".into() });
    }

    #[test]
    fn un_id_raro_no_arma_un_link() {
        assert_eq!(pieces("[emote:../x:malo]", None, |_| None), [Piece::Text(":malo:".into())]);
    }

    #[test]
    fn encuentra_los_de_la_plataforma_y_los_de_7tv() {
        let native: BTreeMap<String, String> = [("Kappa".to_string(), "https://t.test/k".to_string())].into();
        let found = pieces("a Kappa  pepe b", Some(&native), |w| (w == "pepe").then(|| "https://7tv.test/p".to_string()));
        assert_eq!(
            found,
            [
                Piece::Text("a ".into()),
                Piece::Emote { name: "Kappa".into(), url: "https://t.test/k".into() },
                Piece::Text("  ".into()),
                Piece::Emote { name: "pepe".into(), url: "https://7tv.test/p".into() },
                Piece::Text(" b".into()),
            ]
        );
    }
}

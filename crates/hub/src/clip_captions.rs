//! Los subtítulos automáticos que publica Kick con cada VOD: lo que se dijo, sin tener que transcribirlo.
//!
//! Vienen en pedazos WebVTT y avanzan de a una palabra: cada texto repite lo anterior y le suma lo nuevo, y a
//! veces corrige las últimas palabras. Acá se vuelven a juntar en una sola tira, cada palabra con su hora.

use crate::whisper::Word;

/// Un texto en pantalla y el segundo en que aparece.
pub type Cue = (f64, String);

/// Hasta cuántas palabras del final puede borrar un texto nuevo al corregirse.
const TAKEN_BACK: usize = 3;
/// Cuánto dura como mucho una palabra: lo que sobra hasta la siguiente es silencio.
const WORD_MAX: f64 = 0.6;

/// En qué idioma leerlos: el elegido o, en automático, el del directo. Los demás son traducciones.
pub fn language<'a>(chosen: &'a str, stream: &str) -> &'a str {
    if !matches!(chosen, "" | "auto") {
        return chosen;
    }
    const NAMES: [(&str, &str); 10] = [("arabic", "ar"), ("german", "de"), ("english", "en"), ("spanish", "es"), ("french", "fr"), ("japanese", "ja"), ("portuguese", "pt"), ("thai", "th"), ("turkish", "tr"), ("polish", "pl")];
    let stream = stream.trim().to_lowercase();
    NAMES.iter().find(|(name, code)| *name == stream || *code == stream).map_or("", |(_, code)| code)
}

/// La lista de subtítulos de un idioma dentro de la lista maestra del VOD.
pub fn track(master: &str, language: &str) -> Option<String> {
    let line = master.lines().find(|l| l.starts_with("#EXT-X-MEDIA:TYPE=SUBTITLES") && l.contains(&format!("LANGUAGE=\"{language}\"")))?;
    let uri = line.split_once("URI=\"")?.1.split_once('"')?.0;
    (!uri.is_empty()).then(|| uri.to_string())
}

/// «00:26:53.572» o «26:53.572» -> segundos.
fn seconds(clock: &str) -> Option<f64> {
    clock.trim().split(':').try_fold(0.0, |total, part| part.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0).map(|n| total * 60.0 + n))
}

/// Un pedazo WebVTT -> cada texto con el segundo en que aparece.
pub fn cues(vtt: &str) -> Vec<Cue> {
    let mut out: Vec<Cue> = Vec::new();
    let mut inside = false;
    for line in vtt.lines().map(str::trim) {
        if let Some((from, _)) = line.split_once("-->") {
            inside = seconds(from).map(|at| out.push((at, String::new()))).is_some();
        } else if line.is_empty() {
            inside = false;
        } else if let Some((_, text)) = out.last_mut().filter(|_| inside) {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(line);
        }
    }
    out.retain(|(_, text)| !text.is_empty());
    out
}

fn plain(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Dónde encaja un texto nuevo sobre lo ya juntado: (palabras del final que se borran, palabras que se repiten).
fn overlap(so_far: &[String], new: &[String]) -> (usize, usize) {
    let mut best = (0, 0, 0.0);
    for back in 0..=TAKEN_BACK.min(so_far.len()) {
        let kept = &so_far[..so_far.len() - back];
        for size in 1..=kept.len().min(new.len()) {
            let same = kept[kept.len() - size..].iter().zip(new).filter(|(a, b)| a == b).count() as f64;
            let score = same - back as f64 * 0.75;
            if same >= size as f64 * 0.5 && score > best.2 {
                best = (back, size, score);
            }
        }
    }
    (best.0, best.1)
}

/// Los textos en orden -> las palabras, cada una con la hora en la que apareció.
pub fn words(cues: &[Cue]) -> Vec<Word> {
    /// Un texto en pantalla son dos renglones: no hace falta mirar más atrás.
    const LOOK_BACK: usize = 40;
    let mut out: Vec<Word> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    for (at, text) in cues {
        let fresh: Vec<&str> = text.split_whitespace().collect();
        let fresh_keys: Vec<String> = fresh.iter().map(|w| plain(w)).collect();
        let from = keys.len().saturating_sub(LOOK_BACK);
        let (back, size) = overlap(&keys[from..], &fresh_keys);
        out.truncate(out.len() - back);
        keys.truncate(keys.len() - back);
        let first = out.len() - size;
        for (i, word) in fresh[..size].iter().enumerate() {
            out[first + i].w = (*word).to_string();
            keys[first + i].clone_from(&fresh_keys[i]);
        }
        for (i, word) in fresh[size..].iter().enumerate() {
            let s = (at + i as f64 * 0.12).max(out.last().map_or(0.0, |w| w.s + 0.02));
            out.push(Word { s, e: s, w: (*word).to_string(), ..Word::default() });
        }
        keys.extend_from_slice(&fresh_keys[size..]);
    }
    for i in 0..out.len() {
        let next = out.get(i + 1).map_or(f64::MAX, |w| w.s);
        out[i].e = next.min(out[i].s + WORD_MAX);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join(texts: &[&str]) -> (Vec<Word>, String) {
        let cues: Vec<Cue> = texts.iter().enumerate().map(|(i, t)| (i as f64, (*t).to_string())).collect();
        let got = words(&cues);
        let text = got.iter().map(|w| w.w.as_str()).collect::<Vec<_>>().join(" ");
        (got, text)
    }

    #[test]
    fn junta_los_textos_que_se_van_completando() {
        let (got, text) = join(&["porque yo", "porque yo estaba", "porque yo estaba", "yo estaba corriendo, entonces", "corriendo, entonces como"]);
        assert_eq!(text, "porque yo estaba corriendo, entonces como");
        assert_eq!((got[2].s, got[3].s, got[5].s), (1.0, 3.0, 4.0));
        // La palabra no ocupa el silencio que sigue
        assert!((got[2].e - 1.6).abs() < 1e-9);
    }

    #[test]
    fn respeta_las_correcciones_y_no_repite() {
        assert_eq!(join(&["será che jogamo isso", "será que jogamos isso será"]).1, "será que jogamos isso será", "si casi todo cambió, manda lo nuevo");
        assert_eq!(join(&["vamos a la caza", "vamos a la casa de"]).1, "vamos a la casa de");
        assert_eq!(join(&["hola a todos los", "hola a todos", "hola a todos chicos"]).1, "hola a todos chicos");
        assert_eq!(join(&["primera frase", "otra cosa distinta"]).1, "primera frase otra cosa distinta");
        assert_eq!(join(&["no no", "no no no", "no no no no"]).1, "no no no no");
    }

    #[test]
    fn lee_un_pedazo_y_encuentra_el_idioma() {
        let vtt = "WEBVTT\nX-TIMESTAMP-MAP=LOCAL:00:00:00.000,MPEGTS:5706450\n\n1\n00:26:53.572 --> 00:26:53.872 line:90%\nporque yo\nestaba\n\nroto --> 1\nnada\n\n01:00:00.000 --> 01:00:01.000\n\n";
        let got = cues(vtt);
        assert!(got.len() == 1 && (got[0].0 - 1613.572).abs() < 1e-6 && got[0].1 == "porque yo estaba");
        let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"English\",URI=\"subtitles/en/playlist.m3u8\",LANGUAGE=\"en\"\n#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"Spanish\",URI=\"subtitles/es/playlist.m3u8\",LANGUAGE=\"es\"";
        assert_eq!(track(master, "es").as_deref(), Some("subtitles/es/playlist.m3u8"));
        assert_eq!(track(master, "auto"), None);
        assert_eq!([language("auto", "Spanish"), language("", "es"), language("en", "Spanish"), language("auto", "Klingon")], ["es", "es", "en", ""]);
    }
}

//! Subtítulos y título de los clips (`app/clip_subs.py`): las palabras se juntan en líneas cortas y se
//! dibujan con un archivo .ass que ffmpeg quema en el video al exportar.

use crate::whisper::Word;
use serde_json::Value;

pub const MODELS: [(&str, &str); 2] = [("small", "Rápido (small, ~500 MB)"), ("medium", "Más preciso (medium, ~1.5 GB)")];
pub const LANGUAGES: [(&str, &str); 4] = [("", "Detectar solo"), ("es", "Español"), ("en", "Inglés"), ("pt", "Portugués")];
pub const STYLES: [(&str, &str); 3] = [("karaoke", "Palabra resaltada"), ("classic", "Blanco con borde"), ("box", "Caja oscura")];
/// Color de la palabra resaltada: (clave, nombre, color .ass, rojo, verde, azul). En .ass van al revés (BGR).
pub const COLORS: [(&str, &str, &str, u8, u8, u8); 5] = [
    ("amarillo", "Amarillo", "&H0000E1FF&", 255, 225, 0),
    ("verde", "Verde", "&H0050DC3C&", 60, 220, 80),
    ("rojo", "Rojo", "&H00303BFF&", 255, 59, 48),
    ("celeste", "Celeste", "&H00FFC83C&", 60, 200, 255),
    ("rosa", "Rosa", "&H00C85AFF&", 255, 90, 200),
];
/// Letras que trae Windows.
pub const FONTS: [(&str, &str); 4] = [("Arial Black", "Arial Black"), ("Impact", "Impact"), ("Segoe UI Black", "Segoe UI Black"), ("Comic Sans MS", "Comic Sans")];
pub const WORDS_PER_LINE: [(&str, &str); 4] = [("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")];
/// Dónde va un texto en un momento del clip.
pub const NOTE_PLACES: [(&str, &str); 3] = [("top", "Arriba"), ("middle", "Al medio"), ("bottom", "Abajo")];

type ColorEntry = (&'static str, &'static str, &'static str, u8, u8, u8);

/// El color elegido para resaltar (amarillo si no se entiende).
pub fn highlight(opts: &Value) -> &'static ColorEntry {
    let key = opts["color"].as_str().unwrap_or("");
    COLORS.iter().find(|c| c.0 == key).unwrap_or(&COLORS[0])
}

pub fn font(opts: &Value) -> &'static str {
    let key = opts["font"].as_str().unwrap_or("");
    FONTS.iter().find(|f| f.0 == key).map_or(FONTS[0].0, |f| f.0)
}

/// Palabras por línea (de 1 a 4).
pub fn words_per_line(opts: &Value) -> usize {
    opts["words"].as_str().and_then(|w| w.parse().ok()).or(opts["words"].as_u64().map(|w| w as usize)).unwrap_or(4).clamp(1, 4)
}

/// Un texto que aparece en un momento del clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub s: f64,
    pub e: f64,
    pub text: String,
    pub place: String,
}

pub fn notes(opts: &Value) -> Vec<Note> {
    opts["notes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| {
            let text = n["text"].as_str()?.trim().to_string();
            let (s, e) = (n["s"].as_f64()?, n["e"].as_f64()?);
            (!text.is_empty() && e > s).then(|| Note { s, e, text, place: n["place"].as_str().unwrap_or("top").to_string() })
        })
        .collect()
}

/// Una línea de subtítulos.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub s: f64,
    pub e: f64,
    pub words: Vec<Word>,
}

/// Junta palabras en líneas cortas: corta por largo, por pausa o en fin de oración.
pub fn group_words(words: &[Word]) -> Vec<Group> {
    group_words_max(words, 4)
}

/// Igual, con un máximo de palabras por línea (1 a 4).
pub fn group_words_max(words: &[Word], max_words: usize) -> Vec<Group> {
    const MAX_CHARS: usize = 18;
    let max_words = max_words.clamp(1, 4);
    const MAX_GAP: f64 = 0.8;
    const MAX_DURATION: f64 = 2.8;
    let close = |current: &mut Vec<Word>, groups: &mut Vec<Group>| {
        if let (Some(first), Some(last)) = (current.first(), current.last()) {
            groups.push(Group { s: first.s, e: last.e, words: std::mem::take(current) });
        }
    };
    let mut groups = Vec::new();
    let mut current: Vec<Word> = Vec::new();
    for word in words {
        if let (Some(first), Some(last)) = (current.first(), current.last()) {
            let length = current.iter().map(|w| w.w.chars().count() + 1).sum::<usize>() + word.w.chars().count();
            let ends = last.w.ends_with(['.', '?', '!', '…']);
            if length > MAX_CHARS || current.len() >= max_words || word.s - last.e > MAX_GAP || ends || word.e - first.s > MAX_DURATION {
                close(&mut current, &mut groups);
            }
        }
        current.push(word.clone());
    }
    close(&mut current, &mut groups);
    // Cada línea queda en pantalla hasta que empieza la siguiente (si la pausa es corta)
    for index in 1..groups.len() {
        let next = groups[index].s;
        let gap = next - groups[index - 1].e;
        if gap > 0.0 && gap < 0.6 {
            groups[index - 1].e = next;
        }
    }
    groups
}

/// El texto para corregir a mano: una línea por subtítulo.
pub fn groups_text(groups: &[Group]) -> String {
    groups.iter().map(|g| g.words.iter().map(|w| w.w.as_str()).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n")
}

/// Aplica el texto corregido a mano sin perder los tiempos.
pub fn apply_text(groups: &[Group], text: &str) -> Vec<Group> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut out = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        let fresh: Vec<&str> = lines.get(index).map_or_else(Vec::new, |l| l.split_whitespace().collect());
        if fresh.is_empty() {
            continue;
        }
        let words = if fresh.len() == group.words.len() {
            group.words.iter().zip(&fresh).map(|(old, new)| Word { w: (*new).to_string(), ..old.clone() }).collect()
        } else {
            let step = (group.e - group.s) / fresh.len() as f64;
            fresh.iter().enumerate().map(|(i, new)| Word { s: group.s + i as f64 * step, e: group.s + (i + 1) as f64 * step, w: (*new).to_string() }).collect()
        };
        out.push(Group { s: group.s, e: group.e, words });
    }
    out
}

pub fn ass_time(t: f64) -> String {
    let total = (t.max(0.0) * 100.0).round() as i64;
    format!("{}:{:02}:{:02}.{:02}", total / 360_000, total % 360_000 / 6000, total % 6000 / 100, total % 100)
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('{', "(").replace('}', ")").replace('\n', " ")
}

/// Tamaños y márgenes en píxeles del video.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextLayout {
    pub size: i64,
    pub title_size: i64,
    pub margin_v: i64,
    pub title_margin: i64,
    pub outline: i64,
    pub title_outline: i64,
}

/// `opts`: `sub_size` y `title_size` en %, `sub_pos` desde abajo y `title_pos` desde arriba.
pub fn text_layout(width: i64, height: i64, opts: &Value, style: &str) -> TextLayout {
    let value = |key: &str, default: f64, low: f64, high: f64| opts[key].as_f64().unwrap_or(default).clamp(low, high);
    let vertical = height > width;
    let base = width.min(height) as f64 * if vertical { 0.072 } else { 0.062 };
    let size = (base * value("sub_size", 100.0, 40.0, 250.0) / 100.0).round() as i64;
    let title_size = (base * 0.85 * value("title_size", 100.0, 40.0, 250.0) / 100.0).round() as i64;
    TextLayout {
        size,
        title_size,
        margin_v: (height as f64 * value("sub_pos", if vertical { 24.0 } else { 7.0 }, 0.0, 95.0) / 100.0).round() as i64,
        title_margin: (height as f64 * value("title_pos", 5.0, 0.0, 95.0) / 100.0).round() as i64,
        outline: if style == "box" { 14 } else { (size / 14).max(3) },
        title_outline: (title_size / 4).max(10),
    }
}

/// Lo que hace falta para armar el .ass de una exportación.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AssPlan<'a> {
    pub width: i64,
    pub height: i64,
    pub start: f64,
    pub end: f64,
    pub style: &'a str,
    pub title: &'a str,
    pub upper: bool,
    pub cuts: &'a [(f64, f64)],
    /// Tramos a otra velocidad.
    pub speeds: &'a [crate::clip_timeline::Segment],
}

/// El archivo .ass con los subtítulos y el título arriba.
pub fn build_ass(groups: &[Group], plan: &AssPlan, opts: &Value) -> String {
    let timeline = crate::clip_timeline::segments(plan.start, plan.end, plan.cuts, plan.speeds);
    let at = |t: f64| crate::clip_timeline::out_time(&timeline, t);
    let m = text_layout(plan.width, plan.height, opts, plan.style);
    let (font, hot) = (font(opts), highlight(opts).2);
    let pop = opts["pop"].as_bool().unwrap_or(false);
    let (border, back) = if plan.style == "box" { (3, "&H96000000") } else { (1, "&H00000000") };
    let mut lines = vec![
        "[Script Info]".to_string(),
        "ScriptType: v4.00+".to_string(),
        format!("PlayResX: {}", plan.width),
        format!("PlayResY: {}", plan.height),
        "WrapStyle: 0".to_string(),
        "ScaledBorderAndShadow: yes".to_string(),
        String::new(),
        "[V4+ Styles]".to_string(),
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding".to_string(),
        format!("Style: Sub,{font},{},&H00FFFFFF,&H00FFFFFF,&H00000000,{back},-1,0,0,0,100,100,0,0,{border},{},0,2,60,60,{},1", m.size, m.outline, m.margin_v),
        format!("Style: Title,{font},{},&H00FFFFFF,&H00FFFFFF,&H00000000,&HB4000000,-1,0,0,0,100,100,0,0,3,{},0,8,60,60,{},1", m.title_size, m.title_outline, m.title_margin),
        format!("Style: Note,{font},{},&H00FFFFFF,&H00FFFFFF,&H00000000,&HB4000000,-1,0,0,0,100,100,0,0,3,{},0,8,60,60,{},1", m.title_size, m.title_outline, m.title_margin),
        String::new(),
        "[Events]".to_string(),
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text".to_string(),
    ];
    let total = at(plan.end);
    if !plan.title.is_empty() {
        lines.push(format!("Dialogue: 1,{},{},Title,,0,0,0,,{}", ass_time(0.0), ass_time(total), escape(plan.title)));
    }
    for note in notes(opts) {
        let (start, end) = (at(note.s), at(note.e).min(total));
        if end - start < 0.05 {
            continue;
        }
        // Arriba va debajo del título; al medio, centrado; abajo, encima de los subtítulos
        let place = match note.place.as_str() {
            "middle" => format!("{{\\an5\\pos({},{})}}", plan.width / 2, plan.height / 2),
            "bottom" => format!("{{\\an2\\pos({},{})}}", plan.width / 2, plan.height - m.margin_v - m.size * 2),
            _ => format!("{{\\an8\\pos({},{})}}", plan.width / 2, m.title_margin + if plan.title.is_empty() { 0 } else { m.title_size * 2 }),
        };
        let text = if plan.upper { note.text.to_uppercase() } else { note.text.clone() };
        lines.push(format!("Dialogue: 2,{},{},Note,,0,0,0,,{place}{}", ass_time(start), ass_time(end), escape(&text)));
    }
    for group in groups {
        let (start, end) = (at(group.s), at(group.e));
        if end <= 0.0 || end <= start || start >= total {
            continue;
        }
        let words: Vec<String> = group.words.iter().map(|w| escape(&if plan.upper { w.w.to_uppercase() } else { w.w.clone() })).collect();
        if plan.style != "karaoke" {
            lines.push(format!("Dialogue: 0,{},{},Sub,,0,0,0,,{}", ass_time(start), ass_time(end), words.join(" ")));
            continue;
        }
        for (index, word) in group.words.iter().enumerate() {
            let from = if index == 0 { start } else { at(word.s) };
            let until = group.words.get(index + 1).map_or(end, |next| at(next.s)).min(total);
            if until <= from.max(0.0) {
                continue;
            }
            let parts: Vec<String> = words
                .iter()
                .enumerate()
                .map(|(j, text)| match (j == index, pop) {
                    (true, true) => format!("{{\\1c{hot}\\fscx118\\fscy118}}{text}{{\\1c&H00FFFFFF&\\fscx100\\fscy100}}"),
                    (true, false) => format!("{{\\1c{hot}}}{text}{{\\1c&H00FFFFFF&}}"),
                    _ => text.clone(),
                })
                .collect();
            lines.push(format!("Dialogue: 0,{},{},Sub,,0,0,0,,{}", ass_time(from), ass_time(until), parts.join(" ")));
        }
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn word(s: f64, e: f64, w: &str) -> Word {
        Word { s, e, w: w.to_string() }
    }

    #[test]
    fn corta_por_pausa_y_por_fin_de_oracion() {
        let groups = group_words(&[word(0.0, 0.3, "hola"), word(0.3, 0.6, "chat."), word(0.7, 1.0, "todo"), word(3.0, 3.3, "bien")]);
        assert_eq!(groups_text(&groups), "hola chat.\ntodo\nbien");
    }

    #[test]
    fn la_linea_queda_hasta_la_siguiente_si_la_pausa_es_corta() {
        let groups = group_words(&[word(0.0, 0.5, "hola."), word(0.8, 1.0, "che")]);
        assert_eq!(groups[0].e, 0.8);
    }

    #[test]
    fn no_pasa_de_cuatro_palabras() {
        let words: Vec<Word> = (0..5).map(|i| word(f64::from(i) * 0.2, f64::from(i) * 0.2 + 0.1, "a")).collect();
        assert_eq!(group_words(&words)[0].words.len(), 4);
    }

    #[test]
    fn el_texto_corregido_conserva_los_tiempos() {
        let groups = group_words(&[word(0.0, 0.5, "ola"), word(0.5, 1.0, "chat")]);
        let fixed = apply_text(&groups, "hola chat");
        assert_eq!((fixed[0].words[0].w.as_str(), fixed[0].words[0].e), ("hola", 0.5));
        let other = apply_text(&groups, "una dos tres cuatro");
        assert_eq!(other[0].words.len(), 4);
        assert!(apply_text(&groups, "").is_empty());
    }

    #[test]
    fn escribe_la_hora_como_pide_ass() {
        assert_eq!(ass_time(3661.5), "1:01:01.50");
        assert_eq!(ass_time(-1.0), "0:00:00.00");
    }

    #[test]
    fn el_tamano_depende_del_formato() {
        let vertical = text_layout(1080, 1920, &json!({}), "karaoke");
        assert_eq!((vertical.size, vertical.margin_v), (78, 461));
        let bigger = text_layout(1080, 1920, &json!({ "sub_size": 200 }), "karaoke");
        assert_eq!(bigger.size, 156);
    }

    fn plan<'a>(style: &'a str, cuts: &'a [(f64, f64)]) -> AssPlan<'a> {
        AssPlan { width: 1080, height: 1920, start: 10.0, end: 30.0, style, title: "Mi {clip}", upper: false, cuts, speeds: &[] }
    }

    #[test]
    fn el_karaoke_resalta_una_palabra_por_vez() {
        let groups = group_words(&[word(11.0, 11.5, "hola"), word(11.5, 12.0, "chat")]);
        let ass = build_ass(&groups, &plan("karaoke", &[]), &json!({}));
        assert!(ass.contains("Dialogue: 0,0:00:01.00,0:00:01.50,Sub,,0,0,0,,{\\1c&H0000E1FF&}hola{\\1c&H00FFFFFF&} chat"));
        assert!(ass.contains("Title,,0,0,0,,Mi (clip)"));
    }

    #[test]
    fn los_tramos_quitados_corren_los_textos() {
        let groups = group_words(&[word(20.0, 21.0, "hola")]);
        let ass = build_ass(&groups, &plan("classic", &[(12.0, 17.0)]), &json!({}));
        assert!(ass.contains("Dialogue: 0,0:00:05.00,0:00:06.00,Sub,,0,0,0,,hola"));
    }

    #[test]
    fn color_letra_y_pop() {
        let groups = group_words(&[word(11.0, 11.5, "hola")]);
        let ass = build_ass(&groups, &plan("karaoke", &[]), &json!({ "color": "verde", "font": "Impact", "pop": true }));
        assert!(ass.contains("Style: Sub,Impact,"), "{ass}");
        assert!(ass.contains("{\\1c&H0050DC3C&\\fscx118\\fscy118}hola"), "{ass}");
        // Lo desconocido vuelve a lo normal
        let plain = build_ass(&groups, &plan("karaoke", &[]), &json!({ "color": "violeta", "font": "Papyrus" }));
        assert!(plain.contains("Style: Sub,Arial Black,") && plain.contains("{\\1c&H0000E1FF&}hola"));
    }

    #[test]
    fn palabras_por_linea() {
        let words: Vec<Word> = (0..4).map(|i| word(f64::from(i) * 0.2, f64::from(i) * 0.2 + 0.1, "a")).collect();
        assert_eq!(group_words_max(&words, 1).len(), 4);
        assert_eq!(group_words_max(&words, 2).len(), 2);
        assert_eq!(words_per_line(&json!({ "words": "2" })), 2);
        assert_eq!(words_per_line(&json!({})), 4);
    }

    #[test]
    fn textos_en_un_momento() {
        let opts = json!({ "notes": [{ "s": 12, "e": 15, "text": "NO PUEDE SER", "place": "middle" }, { "s": 1, "e": 2, "text": "  " }] });
        let ass = build_ass(&[], &plan("classic", &[]), &opts);
        assert!(ass.contains("Dialogue: 2,0:00:02.00,0:00:05.00,Note,,0,0,0,,{\\an5\\pos(540,960)}NO PUEDE SER"), "{ass}");
        assert_eq!(notes(&opts).len(), 1);
    }

    #[test]
    fn la_camara_lenta_estira_los_subtitulos() {
        let groups = group_words(&[word(20.0, 21.0, "hola")]);
        let speeds = [(12.0, 16.0, 0.5)];
        let ass = build_ass(&groups, &AssPlan { speeds: &speeds, ..plan("classic", &[]) }, &json!({}));
        // 2 s normales + 4 s lentos (8) + 4 s más = 14
        assert!(ass.contains("Dialogue: 0,0:00:14.00,0:00:15.00,Sub,,0,0,0,,hola"), "{ass}");
    }

    #[test]
    fn lo_que_queda_afuera_del_tramo_no_se_escribe() {
        let groups = group_words(&[word(1.0, 2.0, "antes"), word(50.0, 51.0, "despues")]);
        let ass = build_ass(&groups, &plan("classic", &[]), &json!({}));
        assert!(!ass.contains("antes") && !ass.contains("despues"));
    }
}

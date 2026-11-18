//! Subtítulos y título de los clips (`app/clip_subs.py`): las palabras se juntan en líneas cortas y se
//! dibujan con un archivo .ass que ffmpeg quema en el video al exportar.

use crate::whisper::Word;
use serde_json::Value;

pub const MODELS: [(&str, &str); 2] = [("small", "Rápido (small, ~500 MB)"), ("medium", "Más preciso (medium, ~1.5 GB)")];
pub const LANGUAGES: [(&str, &str); 4] = [("", "Detectar solo"), ("es", "Español"), ("en", "Inglés"), ("pt", "Portugués")];
pub const STYLES: [(&str, &str); 3] = [("karaoke", "Palabra resaltada"), ("classic", "Blanco con borde"), ("box", "Caja oscura")];
/// Amarillo: en .ass los colores van al revés (BGR).
const HIGHLIGHT: &str = "&H0000E1FF&";

/// Una línea de subtítulos.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub s: f64,
    pub e: f64,
    pub words: Vec<Word>,
}

/// Junta palabras en líneas cortas: corta por largo, por pausa o en fin de oración.
pub fn group_words(words: &[Word]) -> Vec<Group> {
    const MAX_CHARS: usize = 18;
    const MAX_WORDS: usize = 4;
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
            if length > MAX_CHARS || current.len() >= MAX_WORDS || word.s - last.e > MAX_GAP || ends || word.e - first.s > MAX_DURATION {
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
}

/// El archivo .ass con los subtítulos y el título arriba.
pub fn build_ass(groups: &[Group], plan: &AssPlan, opts: &Value) -> String {
    let at = |t: f64| t - plan.start - plan.cuts.iter().filter(|(a, _)| t > *a).map(|(a, b)| t.min(*b) - a).sum::<f64>();
    let m = text_layout(plan.width, plan.height, opts, plan.style);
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
        format!("Style: Sub,Arial Black,{},&H00FFFFFF,&H00FFFFFF,&H00000000,{back},-1,0,0,0,100,100,0,0,{border},{},0,2,60,60,{},1", m.size, m.outline, m.margin_v),
        format!("Style: Title,Arial Black,{},&H00FFFFFF,&H00FFFFFF,&H00000000,&HB4000000,-1,0,0,0,100,100,0,0,3,{},0,8,60,60,{},1", m.title_size, m.title_outline, m.title_margin),
        String::new(),
        "[Events]".to_string(),
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text".to_string(),
    ];
    let total = at(plan.end);
    if !plan.title.is_empty() {
        lines.push(format!("Dialogue: 1,{},{},Title,,0,0,0,,{}", ass_time(0.0), ass_time(total), escape(plan.title)));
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
            let parts: Vec<String> = words.iter().enumerate().map(|(j, text)| if j == index { format!("{{\\1c{HIGHLIGHT}}}{text}{{\\1c&H00FFFFFF&}}") } else { text.clone() }).collect();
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
        AssPlan { width: 1080, height: 1920, start: 10.0, end: 30.0, style, title: "Mi {clip}", upper: false, cuts }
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
    fn lo_que_queda_afuera_del_tramo_no_se_escribe() {
        let groups = group_words(&[word(1.0, 2.0, "antes"), word(50.0, 51.0, "despues")]);
        let ass = build_ass(&groups, &plan("classic", &[]), &json!({}));
        assert!(!ass.contains("antes") && !ass.contains("despues"));
    }
}

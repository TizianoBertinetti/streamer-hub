//! Subtítulos y título de los clips (`app/clip_subs.py`): las palabras se juntan en líneas cortas y se
//! dibujan con un archivo .ass que ffmpeg quema en el video al exportar.

use crate::whisper::Word;
use serde_json::Value;

/// Los modelos de reconocimiento (comprimidos para whisper.cpp: 190, 540 y 570 MB).
pub const MODELS: [(&str, &str); 3] = [("small", "Rápido"), ("medium", "Preciso"), ("large-v3-turbo", "El mejor")];
pub const LANGUAGES: [(&str, &str); 4] = [("", "Detectar solo"), ("es", "Español"), ("en", "Inglés"), ("pt", "Portugués")];
pub const STYLES: [(&str, &str); 6] = [("karaoke", "Palabra resaltada"), ("marker", "Palabra sobre color"), ("fill", "Se va pintando"), ("classic", "Blanco con borde"), ("shadow", "Blanco con sombra"), ("box", "Caja oscura")];
/// Los que cambian con cada palabra que se dice.
const WORD_BY_WORD: [&str; 3] = ["karaoke", "marker", "fill"];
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
    /// El centro, en partes del ancho y del alto, si se arrastró a un lugar.
    pub spot: Option<(f64, f64)>,
    /// Tamaño en %.
    pub size: f64,
}

pub fn notes(opts: &Value) -> Vec<Note> {
    opts["notes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| {
            let text = n["text"].as_str()?.trim().to_string();
            let (s, e) = (n["s"].as_f64()?, n["e"].as_f64()?);
            (!text.is_empty() && e > s).then(|| Note { s, e, text, place: n["place"].as_str().unwrap_or("top").to_string(), spot: n["x"].as_f64().zip(n["y"].as_f64()).map(|(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))), size: n["size"].as_f64().unwrap_or(100.0).clamp(40.0, 250.0) })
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
            let full = length > MAX_CHARS || current.len() >= max_words || word.s - last.e > MAX_GAP || ends || word.e - first.s > MAX_DURATION;
            // Lo que se partió o se unió a mano manda
            if word.line.unwrap_or(full) {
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

/// Las líneas que van en pantalla. Lo corregido a mano se guarda con las palabras por línea que había
/// en ese momento (`typed_lines`): si después cambiaron, se rearma con las de ahora.
pub fn lines_for(words: &[Word], per_line: usize, typed: Option<&str>, typed_lines: usize) -> Vec<Group> {
    let groups = group_words_max(words, if typed.is_some() { typed_lines } else { per_line });
    let Some(text) = typed.filter(|_| !groups.is_empty()) else { return groups };
    let fixed = apply_text(&groups, text);
    if typed_lines == per_line {
        return fixed;
    }
    group_words_max(&fixed.into_iter().flat_map(|g| g.words).collect::<Vec<_>>(), per_line)
}

/// Con cuántas palabras por línea se corrigió el texto de esta edición (antes siempre eran 4).
pub fn typed_lines(edit: &Value) -> usize {
    edit["subs_lines"].as_u64().map_or(4, |n| n.clamp(1, 4) as usize)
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
            fresh.iter().enumerate().map(|(i, new)| Word { s: group.s + i as f64 * step, e: group.s + (i + 1) as f64 * step, w: (*new).to_string(), ..Word::default() }).collect()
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
    /// Dónde va el centro, de lado a lado.
    pub sub_x: i64,
    pub title_x: i64,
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
        sub_x: (width as f64 * value("sub_x", 50.0, 0.0, 100.0) / 100.0).round() as i64,
        title_x: (width as f64 * value("title_x", 50.0, 0.0, 100.0) / 100.0).round() as i64,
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
    /// La placa del final: cuánto dura y sus renglones (el primero, más grande).
    pub outro: Option<(f64, &'a [String])>,
}

/// El archivo .ass con los subtítulos y el título arriba.
pub fn build_ass(groups: &[Group], plan: &AssPlan, opts: &Value) -> String {
    let timeline = crate::clip_timeline::segments(plan.start, plan.end, plan.cuts, plan.speeds);
    let at = |t: f64| crate::clip_timeline::out_time(&timeline, t);
    let m = text_layout(plan.width, plan.height, opts, plan.style);
    let (font, hot) = (font(opts), highlight(opts).2);
    let pop = opts["pop"].as_bool().unwrap_or(false);
    let (border, back, shadow) = match plan.style {
        "box" => (3, "&H96000000", 0),
        "shadow" => (1, "&H50000000", (m.size / 12).max(4)),
        _ => (1, "&H00000000", 0),
    };
    // Corridos de costado van en un lugar fijo; si no, al medio con su margen
    let sub_at = if opts["sub_x"].is_null() { String::new() } else { format!("{{\\an2\\pos({},{})}}", m.sub_x, plan.height - m.margin_v) };
    let title_at = if opts["title_x"].is_null() { String::new() } else { format!("{{\\an8\\pos({},{})}}", m.title_x, m.title_margin) };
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
        format!("Style: Sub,{font},{},&H00FFFFFF,&H00FFFFFF,&H00000000,{back},-1,0,0,0,100,100,0,0,{border},{},{shadow},2,60,60,{},1", m.size, m.outline, m.margin_v),
        format!("Style: Title,{font},{},&H00FFFFFF,&H00FFFFFF,&H00000000,&HB4000000,-1,0,0,0,100,100,0,0,3,{},0,8,60,60,{},1", m.title_size, m.title_outline, m.title_margin),
        format!("Style: Note,{font},{},&H00FFFFFF,&H00FFFFFF,&H00000000,&HB4000000,-1,0,0,0,100,100,0,0,3,{},0,8,60,60,{},1", m.title_size, m.title_outline, m.title_margin),
        format!("Style: Chat,Arial,{},&H00FFFFFF,&H00FFFFFF,&H00000000,&H8C000000,-1,0,0,0,100,100,0,0,3,{},0,7,40,40,40,1", chat_size(&m), (chat_size(&m) / 5).max(4)),
        String::new(),
        "[Events]".to_string(),
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text".to_string(),
    ];
    let total = at(plan.end);
    if !plan.title.is_empty() {
        lines.push(format!("Dialogue: 1,{},{},Title,,0,0,0,,{title_at}{}", ass_time(0.0), ass_time(total), escape(plan.title)));
    }
    for note in notes(opts) {
        let (start, end) = (at(note.s), at(note.e).min(total));
        if end - start < 0.05 {
            continue;
        }
        // Arriba va debajo del título; al medio, centrado; abajo, encima de los subtítulos
        let place = match note.place.as_str() {
            _ if note.spot.is_some() => note.spot.map(|(x, y)| format!("{{\\an5\\pos({:.0},{:.0})}}", plan.width as f64 * x, plan.height as f64 * y)).unwrap_or_default(),
            "middle" => format!("{{\\an5\\pos({},{})}}", plan.width / 2, plan.height / 2),
            "bottom" => format!("{{\\an2\\pos({},{})}}", plan.width / 2, plan.height - m.margin_v - m.size * 2),
            _ => format!("{{\\an8\\pos({},{})}}", plan.width / 2, m.title_margin + if plan.title.is_empty() { 0 } else { m.title_size * 2 }),
        };
        let grow = if (note.size - 100.0).abs() < 0.5 { String::new() } else { format!("{{\\fs{:.0}}}", m.title_size as f64 * note.size / 100.0) };
        let text = if plan.upper { note.text.to_uppercase() } else { note.text.clone() };
        lines.push(format!("Dialogue: 2,{},{},Note,,0,0,0,,{place}{grow}{}", ass_time(start), ass_time(end), escape(&text)));
    }
    lines.extend(chat_lines(opts, plan, &m, &at, total));
    lines.extend(outro_lines(plan, total));
    for group in groups {
        let (start, end) = (at(group.s), at(group.e));
        if end <= 0.0 || end <= start || start >= total {
            continue;
        }
        let words: Vec<String> = group.words.iter().map(|w| escape(&if plan.upper { w.w.to_uppercase() } else { w.w.clone() })).collect();
        if !WORD_BY_WORD.contains(&plan.style) {
            lines.push(format!("Dialogue: 0,{},{},Sub,,0,0,0,,{sub_at}{}", ass_time(start), ass_time(end), words.join(" ")));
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
                .map(|(j, text)| {
                    let now = j == index;
                    let (grow, shrink) = if now && pop { ("\\fscx118\\fscy118", "\\fscx100\\fscy100") } else { ("", "") };
                    match plan.style {
                        // La palabra oscura sobre una mancha del color elegido
                        "marker" if now => format!("{{\\1c&H00141414&\\3c{hot}\\bord{}{grow}}}{text}{{\\1c&H00FFFFFF&\\3c&H00000000&\\bord{}{shrink}}}", (m.size / 6).max(6), m.outline),
                        "karaoke" if now => format!("{{\\1c{hot}{grow}}}{text}{{\\1c&H00FFFFFF&{shrink}}}"),
                        "fill" if j <= index => format!("{{\\1c{hot}{grow}}}{text}{{\\1c&H00FFFFFF&{shrink}}}"),
                        _ => text.clone(),
                    }
                })
                .collect();
            lines.push(format!("Dialogue: 0,{},{},Sub,,0,0,0,,{sub_at}{}", ass_time(from), ass_time(until), parts.join(" ")));
        }
    }
    lines.join("\n") + "\n"
}

/// La placa del final: el primer renglón grande y los demás abajo, centrados.
fn outro_lines(plan: &AssPlan, total: f64) -> Vec<String> {
    let Some((seconds, rows)) = plan.outro else { return Vec::new() };
    // La placa no cambia de tamaño con los subtítulos del clip
    let base = plan.width.min(plan.height) as f64 * if plan.height > plan.width { 0.072 } else { 0.062 };
    let (big, small) = (base * 1.35, base * 0.82);
    let height = big * 1.5 + small * 1.5 * rows.len().saturating_sub(1) as f64;
    let mut y = (plan.height as f64 - height) / 2.0 + big * 0.75;
    let mut out = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let size = if index == 0 { big } else { small };
        out.push(format!("Dialogue: 4,{},{},Sub,,0,0,0,,{{\\an5\\pos({},{y:.0})\\fs{size:.0}\\bord0\\shad0\\fad(220,0)}}{}", ass_time(total), ass_time(total + seconds), plan.width / 2, escape(row)));
        y += size * 0.75 + small * 0.75;
    }
    out
}

/// Cuánto queda en pantalla cada mensaje del chat, y cuántos se ven a la vez.
pub const CHAT_LIFE: f64 = 7.0;
pub const CHAT_LINES: usize = 4;
/// Lo más largo que se muestra de un mensaje.
const CHAT_CHARS: usize = 48;
/// Colores para los nombres (BGR de ASS): siempre el mismo para la misma persona.
const NAME_COLORS: [&str; 6] = ["&H0066D9FF&", "&H00A0E67A&", "&H00FFC46B&", "&H00B98CFF&", "&H007AB8FF&", "&H00E6E66B&"];

pub fn chat_size(m: &TextLayout) -> i64 {
    (m.size as f64 * 0.55).round().max(16.0) as i64
}

/// Un mensaje del chat del momento, en segundos del clip.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatLine {
    pub t: f64,
    pub user: String,
    pub text: String,
}

/// El chat guardado con el clip, si se pidió mostrarlo.
pub fn chat_of(opts: &Value) -> Vec<ChatLine> {
    let mut out: Vec<ChatLine> = opts["chat"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let text = m["text"].as_str()?.trim();
            let user = m["user"].as_str().unwrap_or("").trim();
            (!text.is_empty()).then(|| ChatLine { t: m["t"].as_f64().unwrap_or(0.0), user: user.to_string(), text: short(text) })
        })
        .collect();
    out.sort_by(|a, b| a.t.total_cmp(&b.t));
    out
}

fn short(text: &str) -> String {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= CHAT_CHARS {
        return text;
    }
    text.chars().take(CHAT_CHARS - 1).collect::<String>() + "…"
}

/// Los mensajes que se ven en un momento (ya en el tiempo del video final): los últimos que siguen vivos.
pub fn chat_visible(messages: &[(f64, &ChatLine)], now: f64) -> Vec<usize> {
    let alive: Vec<usize> = (0..messages.len()).filter(|&i| messages[i].0 <= now && now < messages[i].0 + CHAT_LIFE).collect();
    alive[alive.len().saturating_sub(CHAT_LINES)..].to_vec()
}

pub fn name_color(user: &str) -> &'static str {
    let hash = user.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b.to_ascii_lowercase())));
    NAME_COLORS[hash as usize % NAME_COLORS.len()]
}

fn chat_lines(opts: &Value, plan: &AssPlan, m: &TextLayout, at: &dyn Fn(f64) -> f64, total: f64) -> Vec<String> {
    let chat = chat_of(opts);
    let timed: Vec<(f64, &ChatLine)> = chat.iter().filter(|c| c.t >= plan.start && c.t < plan.end).map(|c| (at(c.t), c)).collect();
    if timed.is_empty() {
        return Vec::new();
    }
    let mut marks: Vec<f64> = timed.iter().flat_map(|(t, _)| [*t, t + CHAT_LIFE]).map(|t| t.clamp(0.0, total)).collect();
    marks.sort_by(f64::total_cmp);
    marks.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    let size = chat_size(m);
    // Arriba (debajo del título) o abajo (encima de los subtítulos), sobre la izquierda
    let place = if opts["chat_place"] == "top" {
        format!("{{\\an7\\pos(40,{})}}", m.title_margin + if plan.title.is_empty() { 0 } else { m.title_size * 2 })
    } else {
        format!("{{\\an1\\pos(40,{})}}", plan.height - m.margin_v - m.size * 2)
    };
    let mut out = Vec::new();
    for pair in marks.windows(2) {
        let shown = chat_visible(&timed, pair[0]);
        if shown.is_empty() || pair[1] - pair[0] < 0.05 {
            continue;
        }
        let text: Vec<String> = shown
            .iter()
            .map(|&i| {
                let line = timed[i].1;
                let name = if line.user.is_empty() { String::new() } else { format!("{{\\1c{}}}{}{{\\1c&H00FFFFFF&}}: ",name_color(&line.user), escape(&line.user)) };
                format!("{name}{}", escape(&line.text))
            })
            .collect();
        out.push(format!("Dialogue: 3,{},{},Chat,,0,0,0,,{{\\fs{size}}}{place}{}", ass_time(pair[0]), ass_time(pair[1]), text.join("\\N")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn word(s: f64, e: f64, w: &str) -> Word {
        Word { s, e, w: w.to_string(), ..Word::default() }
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
        AssPlan { width: 1080, height: 1920, start: 10.0, end: 30.0, style, title: "Mi {clip}", upper: false, cuts, ..AssPlan::default() }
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
    fn los_estilos_nuevos_y_lo_que_se_arrastra() {
        let groups = group_words(&[word(11.0, 11.5, "hola"), word(11.5, 12.0, "chat")]);
        let fill = build_ass(&groups, &plan("fill", &[]), &json!({}));
        assert!(fill.contains("{\\1c&H0000E1FF&}hola{\\1c&H00FFFFFF&} {\\1c&H0000E1FF&}chat"), "{fill}");
        let marker = build_ass(&groups, &plan("marker", &[]), &json!({}));
        assert!(marker.contains("\\3c&H0000E1FF&\\bord13}hola{"), "{marker}");
        assert_eq!(build_ass(&groups, &plan("shadow", &[]), &json!({})).matches("Dialogue: 0").count(), 1);
        let moved = build_ass(&groups, &plan("classic", &[]), &json!({ "sub_x": 25, "sub_pos": 50, "title_x": 75, "notes": [{ "s": 12, "e": 15, "text": "ACÁ", "x": 0.5, "y": 0.25, "size": 200 }] }));
        assert!(moved.contains("{\\an2\\pos(270,960)}hola chat"), "{moved}");
        assert!(moved.contains("{\\an8\\pos(810,96)}Mi (clip)"), "{moved}");
        assert!(moved.contains("{\\an5\\pos(540,480)}{\\fs132}ACÁ"), "{moved}");
    }

    #[test]
    fn la_placa_va_despues_del_video() {
        let rows = ["Seguime".to_string(), "kick.com/ana".to_string()];
        let ass = build_ass(&[], &AssPlan { outro: Some((2.5, &rows)), ..plan("classic", &[]) }, &json!({}));
        assert!(ass.contains("Dialogue: 4,0:00:20.00,0:00:22.50,Sub"), "{ass}");
        assert_eq!(ass.matches("Dialogue: 4").count(), 2);
    }

    #[test]
    fn lo_que_queda_afuera_del_tramo_no_se_escribe() {
        let groups = group_words(&[word(1.0, 2.0, "antes"), word(50.0, 51.0, "despues")]);
        let ass = build_ass(&groups, &plan("classic", &[]), &json!({}));
        assert!(!ass.contains("antes") && !ass.contains("despues"));
    }

    #[test]
    fn el_chat_se_apila_y_se_va() {
        let opts = json!({ "chat": [
            { "t": 12.0, "user": "ana", "text": "hola" },
            { "t": 13.0, "user": "beto", "text": "QUE JUGADA" },
            { "t": 5.0, "user": "antes", "text": "no entra" },
        ] });
        let ass = build_ass(&[], &plan("classic", &[]), &opts);
        let chat: Vec<&str> = ass.lines().filter(|l| l.contains(",Chat,")).collect();
        // Desde los 2 s solo ana, desde los 3 los dos, y a los 9 ana ya se fue
        assert_eq!(chat.len(), 3, "{ass}");
        assert!(chat[0].starts_with("Dialogue: 3,0:00:02.00,0:00:03.00,Chat") && chat[0].contains("ana") && !chat[0].contains("beto"));
        assert!(chat[1].contains("ana") && chat[1].contains("beto"), "{}", chat[1]);
        assert!(chat[2].starts_with("Dialogue: 3,0:00:09.00,0:00:10.00") && !chat[2].contains("ana"));
        assert!(!ass.contains("no entra"));
        assert_eq!(name_color("Ana"), name_color("ana"));
    }

    #[test]
    fn el_chat_largo_se_corta() {
        let long = "a".repeat(80);
        let chat = chat_of(&json!({ "chat": [{ "t": 1, "user": "x", "text": long }] }));
        assert_eq!(chat[0].text.chars().count(), CHAT_CHARS);
        let many: Vec<(f64, ChatLine)> = (0..6).map(|i| (f64::from(i), ChatLine { t: 0.0, user: String::new(), text: String::new() })).collect();
        let refs: Vec<(f64, &ChatLine)> = many.iter().map(|(t, c)| (*t, c)).collect();
        assert_eq!(chat_visible(&refs, 5.5), vec![2, 3, 4, 5]);
    }

    #[test]
    fn lo_corregido_sigue_en_su_lugar_al_cambiar_las_palabras_por_linea() {
        let words: Vec<Word> = ["hola", "che", "que", "ondaa", "todo", "bien"].iter().enumerate().map(|(i, w)| Word { s: i as f64 * 0.3, e: i as f64 * 0.3 + 0.3, w: (*w).to_string(), ..Word::default() }).collect();
        let four = group_words_max(&words, 4);
        let typed = groups_text(&four).replace("ondaa", "onda");
        let two = lines_for(&words, 2, Some(&typed), 4);
        assert_eq!(groups_text(&two), "hola che\nque onda\ntodo bien");
        assert!((two[1].s - 0.6).abs() < 0.01, "{two:?}");
        // Sin corregir nada usa las de ahora
        assert_eq!(lines_for(&words, 2, None, 4).len(), 3);
        assert_eq!(typed_lines(&json!({})), 4);
    }
}

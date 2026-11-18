//! Texto del chat para la app: los emotes de Kick llegan como `[emote:37226:KEKW]`; mientras la
//! app no dibuje imágenes en el chat, se muestran por su nombre.

pub fn readable(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(start) = rest.find("[emote:") {
        out.push_str(&rest[..start]);
        let tail = &rest[start + "[emote:".len()..];
        match tail.find(']') {
            Some(end) => {
                let inner = &tail[..end];
                let name = inner.split_once(':').map(|(_, n)| n).unwrap_or(inner);
                out.push(':');
                out.push_str(name);
                out.push(':');
                rest = &tail[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::readable;

    #[test]
    fn los_emotes_de_kick_se_leen_por_su_nombre() {
        assert_eq!(readable("hola [emote:37226:KEKW] jaja"), "hola :KEKW: jaja");
        assert_eq!(readable("[emote:1:A][emote:2:B]"), ":A::B:");
        assert_eq!(readable("sin emotes, ñandú"), "sin emotes, ñandú");
        assert_eq!(readable("roto [emote:5:X"), "roto [emote:5:X");
    }
}

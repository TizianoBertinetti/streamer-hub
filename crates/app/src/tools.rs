//! Índice de herramientas, igual al de `StreamerHub.build_ui` en la app en Python.

pub struct Tool {
    pub key: &'static str,
    pub number: &'static str,
    pub title: &'static str,
    /// Texto en el índice lateral.
    pub nav: &'static str,
    /// Descripción corta de su tarjeta en Inicio.
    pub card: &'static str,
    pub description: &'static str,
    /// Ya portada a Rust.
    pub ready: bool,
}

pub enum Entry {
    Section(&'static str),
    Tool(Tool),
}

const fn tool(key: &'static str, number: &'static str, title: &'static str, description: &'static str, ready: bool) -> Entry {
    Entry::Tool(Tool { key, number, title, nav: nav_of(key, title), card: card_of(key), description, ready })
}

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

const fn nav_of(key: &str, title: &'static str) -> &'static str {
    if same(key, "tts") { "TTS" } else { title }
}

/// Los textos de `descriptions` en `create_home_page`.
const fn card_of(key: &str) -> &'static str {
    const CARDS: [(&str, &str); 17] = [
        ("multichat", "Chat unificado de Kick, TikTok, Twitch y YouTube."),
        ("tts", "Lectura en voz alta del chat, los canjes y las alertas."),
        ("deck", "Botonera con hotkeys globales y control de OBS."),
        ("aichar", "Personajes con IA que leen el chat, te escuchan y hablan en OBS."),
        ("alerts", "Overlay animado de los eventos del stream."),
        ("videoshare", "Videos de YouTube y TikTok pedidos desde el chat."),
        ("emotes", "Emotes de 7TV, combos y lluvia de emotes en pantalla."),
        ("nowplaying", "Lo que suena en Spotify o YouTube, en OBS."),
        ("community", "Encuestas, predicciones, metas y rankings del chat."),
        ("subathon", "Contador del extensible: follows, subs, raids y canjes suman tiempo."),
        ("themes", "Colores, letra y CSS propio para todos los overlays."),
        ("chaos", "El chat vota efectos en GTA San Andreas y RDR2."),
        ("kickplays", "Los comandos del chat aprietan teclas en el juego."),
        ("points", "Puntos del canal, casino y sorteos."),
        ("commands", "Respuestas a !comandos y mensajes automáticos en el chat de Kick."),
        ("clipper", "Clips de los mejores momentos de directos y VODs, con editor."),
        ("summary", "Mensajes, eventos y los que más escribieron en el directo."),
    ];
    let mut i = 0;
    while i < CARDS.len() {
        if same(CARDS[i].0, key) {
            return CARDS[i].1;
        }
        i += 1;
    }
    ""
}

pub const INDEX: &[Entry] = &[
    tool("home", "00", "Inicio", "Estado general del hub y accesos a cada herramienta.", true),
    Entry::Section("En vivo"),
    tool("multichat", "01", "Chat", "Une los chats de Kick, TikTok, Twitch y YouTube; el overlay MultiChat los muestra en OBS.", true),
    tool("commands", "02", "Comandos", "Comandos propios del chat como !redes o !discord y mensajes que salen solos cada tanto.", true),
    tool("tts", "03", "Texto a voz", "Lee en voz alta el chat, los canjes y las alertas, con una cola que se puede moderar.", true),
    tool("deck", "04", "Control Deck", "Botonera estilo Stream Deck con hotkeys globales, control de OBS y automatizaciones.", true),
    tool("aichar", "05", "Personajes IA", "Personajes con personalidad propia que leen el chat o te escuchan y hablan en OBS con Gemini u OpenAI.", true),
    Entry::Section("En pantalla"),
    tool("alerts", "06", "Alertas", "Overlay animado de follows, subs, regalos, bits, donaciones y raids, con estilo propio por tipo.", true),
    tool("videoshare", "07", "VideoShare", "Tus viewers comparten videos de YouTube y TikTok desde el chat.", true),
    tool("emotes", "08", "Emotes", "Emotes de 7TV para el chat y efectos en pantalla: combos y lluvia de emotes.", true),
    tool("nowplaying", "09", "Ahora suena", "Muestra en OBS lo que suena en Spotify, YouTube u otro reproductor de Windows.", true),
    tool("community", "10", "Votaciones y metas", "Encuestas, predicciones, metas y rankings del chat, en pantalla.", true),
    tool("subathon", "11", "Extensible", "Contador del stream extensible: arranca con un tiempo base y lo alargan follows, subs, raids y canjes.", true),
    tool("themes", "12", "Temas", "Elegí cómo se ven los overlays en OBS: colores, letra y CSS propio, con cambios al instante.", true),
    Entry::Section("El chat juega"),
    tool("chaos", "13", "Chaos Mod", "El chat vota efectos en GTA San Andreas y Red Dead Redemption 2.", true),
    tool("kickplays", "14", "Kick Plays", "El chat juega: cada comando aprieta teclas en el juego, en anarquía o democracia.", true),
    tool("points", "15", "Puntos del chat", "Puntos propios del canal, el casino y los sorteos.", true),
    Entry::Section("Después del directo"),
    tool("clipper", "16", "Clipper", "Corta los mejores momentos de directos y VODs de Kick y los edita para TikTok, Shorts o Reels.", true),
    tool("summary", "17", "Resumen", "Lo que pasó en el directo: mensajes, eventos y los que más escribieron.", true),
    tool("settings", "18", "Ajustes", "Perfil de Kick, puertos y fuentes para OBS.", true),
];

pub fn tools() -> impl Iterator<Item = &'static Tool> {
    INDEX.iter().filter_map(|e| match e {
        Entry::Tool(t) => Some(t),
        Entry::Section(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeros_correlativos_y_claves_unicas() {
        let tools: Vec<_> = tools().collect();
        for (i, t) in tools.iter().enumerate() {
            assert_eq!(t.number, format!("{i:02}"), "{}", t.key);
        }
        let mut keys: Vec<_> = tools.iter().map(|t| t.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), tools.len());
    }
}

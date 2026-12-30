//! Qué necesita cada herramienta y si está en esta PC. Se mira al abrir la app y al instalar algo desde ella. No instala nada:
//! explica qué falta y cómo conseguirlo.

/// Lo que se encontró en la PC.
#[derive(Clone, Copy)]
pub struct Found {
    pub ffmpeg: bool,
    pub whisper: bool,
    /// El motor de Windows que dibuja el Lienzo y las vistas previas.
    pub webview: bool,
}

pub struct Requirement {
    pub name: &'static str,
    pub ok: bool,
    /// El cartel cuando falta.
    pub missing: &'static str,
    /// Para qué sirve y cómo conseguirlo.
    pub help: &'static str,
}

pub fn detect() -> Found {
    Found {
        ffmpeg: hub::clip_sources::has_ffmpeg(),
        whisper: hub::whisper::engine_dir().is_some(),
        webview: wry::webview_version().is_ok(),
    }
}

/// `neural` y `online` los informa el Texto a voz cuando arranca.
pub fn list(found: Found, neural: bool, online: bool) -> [Requirement; 5] {
    [
        Requirement {
            name: "ffmpeg (Clipper)",
            ok: found.ffmpeg,
            missing: "Falta ffmpeg",
            help: "El Clipper no puede grabar, cortar ni exportar sin ffmpeg. Instalalo vos desde una terminal con «winget install Gyan.FFmpeg» y abrí la app de nuevo.",
        },
        Requirement {
            name: "Voces neuronales",
            ok: neural,
            missing: "Falta el motor",
            help: "Las voces neuronales necesitan la carpeta motor-voz junto al programa: la trae el instalador. Sin ella quedan las voces de Windows.",
        },
        Requirement {
            name: "Voces en línea",
            ok: online,
            missing: "Falta edge-tts",
            help: "Las voces en línea necesitan Python (python.org) y el paquete edge-tts: «py -m pip install edge-tts». El texto que se lee viaja a Microsoft.",
        },
        Requirement {
            name: "Reconocimiento de voz",
            ok: found.whisper,
            missing: "Sin bajar",
            help: "El micrófono de los Personajes IA y los subtítulos usan whisper.cpp: se baja desde Personajes IA → IA y chat, cuando vos lo pidas. También sirve faster-whisper de Python, si ya lo tenés.",
        },
        Requirement {
            name: "WebView2 (Lienzo y vistas previas)",
            ok: found.webview,
            missing: "Falta WebView2",
            help: "Suele venir con Windows 10 y 11. Si falta, se baja de la página de Microsoft «WebView2 Runtime».",
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marca_solo_lo_que_falta() {
        let found = Found { ffmpeg: false, whisper: true, webview: true };
        let missing: Vec<&str> = list(found, true, false).iter().filter(|r| !r.ok).map(|r| r.name).collect();
        assert_eq!(missing, ["ffmpeg (Clipper)", "Voces en línea"]);
    }
}

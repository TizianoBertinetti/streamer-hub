# Streamer Hub

[![CI](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/ci.yml)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D6?logo=windows&logoColor=white)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-blue)](LICENSE)

**Chat, alertas, texto a voz, clips y botonera para streamers, en una sola app para Windows.** Une Kick, Twitch, YouTube y TikTok, y se suma a OBS como fuente de navegador.

[Versiones](https://github.com/TizianoBertinetti/streamer-hub/releases) · [Documentación técnica](docs/TECNICA.md) · [Cambios](CHANGELOG.md) · [Reportar un problema](https://github.com/TizianoBertinetti/streamer-hub/issues)

![Pantalla Directo de Streamer Hub: el chat en vivo, los botones y lo que está en juego](docs/capturas/app.png)

> [!NOTE]
> Es una **beta** (0.1.0) y todavía no hay descarga publicada: hoy hay que [compilarla](#compilar). El chat, el Clipper, Kick Plays y Chaos Mod (en GTA San Andreas y Red Dead Redemption 2) ya se usaron y andan. Lo demás figura en la app como «Experimental», porque falta probarlo en un directo real.

## Por qué existe

Transmitir suele querer decir tener abiertos un programa para el chat de cada plataforma, otro para las alertas, otro para las voces, otro para los clips y una botonera. Cada uno se configura aparte y ninguno sabe lo que hace el otro.

Streamer Hub los junta. Como todo pasa por el mismo lugar, un sub de Twitch y uno de Kick muestran la misma alerta, y un raid puede cambiarte la escena de OBS.

## Qué hace

| | |
|---|---|
| **Chat unificado** | Leés las cuatro plataformas en una sola lista, con filtros y moderación, también en una ventana flotante |
| **Alertas** | Follows, subs, regalos y raids se ven igual vengan de donde vengan. También entran las donaciones de Streamlabs y StreamElements |
| **Lienzo** | Todos los overlays en una sola fuente de OBS: los agregás y los acomodás arrastrando, en vez de una fuente por cada uno |
| **Texto a voz** | El chat habla. Vos decidís quién, con qué voz y qué palabras no pasan |
| **Clipper** | Encuentra los mejores momentos de tu directo o de un video de Kick, YouTube o Twitch, los arma en vertical con subtítulos y te los pasa para elegir con dos teclas |
| **Personajes IA** | Un personaje con voz y avatar que le contesta al chat, con tu clave de Gemini u OpenAI |
| **Comunidad** | Puntos, sorteos, votaciones, comandos y pedidos de canciones |
| **El chat juega** | Vota efectos en GTA San Andreas y Red Dead Redemption 2, o maneja las teclas de un juego |
| **Control Deck** | Una botonera para OBS, con reglas del tipo «si llega un raid, cambiá de escena» |

<table>
  <tr>
    <td width="50%"><img src="docs/capturas/lienzo.webp" alt="Lienzo: varios overlays ubicados sobre la escena"></td>
    <td width="50%"><img src="docs/capturas/clipper.webp" alt="Clipper: editor de un clip vertical con vista previa"></td>
  </tr>
  <tr>
    <td align="center"><sub>Lienzo: armás la escena arrastrando</sub></td>
    <td align="center"><sub>Clipper: del directo a un clip vertical</sub></td>
  </tr>
</table>

## Instalar

Necesitás Windows 10 u 11 de 64 bits y [OBS Studio](https://obsproject.com/) para mostrar los overlays.

**Todavía no hay una versión publicada.** Cuando salga va a estar en [Releases](https://github.com/TizianoBertinetti/streamer-hub/releases); hasta entonces hay que [compilarla](#compilar).

1. Bajá `StreamerHub-<versión>-instalador.exe`. Si preferís no instalar, bajá el `-portable.zip`, descomprimilo y abrí `streamer_hub.exe`. Para comprobar que es el original, abrí PowerShell en esa carpeta, escribí `Get-FileHash .\StreamerHub-<versión>-instalador.exe` y compará el resultado con `SHA256SUMS.txt`.
2. Abrilo; no pide permisos de administrador. Windows puede mostrar «Windows protegió su PC» porque el programa todavía no tiene firma digital. Si lo bajaste de acá, tocá **Más información → Ejecutar de todas formas**.
3. Al abrirla por primera vez te pide tu canal y te muestra los primeros pasos: llevar el chat y las alertas a OBS y mandar una de prueba. Si vas a usar varios overlays, armalos en **Lienzo** y agregá a OBS solo ese link, a 1920×1080.

Algún antivirus puede desconfiar, porque la app usa atajos globales, puede apretar teclas (Kick Plays) y trae un mod para RDR2.

<details>
<summary><b>Qué piden algunas herramientas</b></summary>

La app no instala nada sola: en **Directo → Para revisar** dice qué falta. Los comandos se escriben en PowerShell.

| Para | Hace falta |
|---|---|
| Clipper | ffmpeg y el reconocimiento de voz: se bajan con el botón **Preparar el Clipper**. Para YouTube y Twitch, además, yt-dlp: la app lo baja la primera vez. Es para videos tuyos o con permiso |
| Voces en línea | [Python](https://www.python.org/) y después `py -m pip install edge-tts` |
| Voces neuronales, micrófono y subtítulos | Se bajan desde la app, cuando los pedís |
| Personajes IA | Una clave tuya de Gemini u OpenAI |
| Subir clips a YouTube | Un ID de cliente OAuth tuyo, de [Google Cloud](https://console.cloud.google.com/) |
| Chaos en GTA San Andreas | [Trilogy Chaos Mod](https://github.com/gta-chaos-mod/Trilogy-ASI-Script), aparte |
| Chaos en Red Dead Redemption 2 | [Script Hook RDR2](http://www.dev-c.com/rdr2/scripthookrdr2/), aparte. Solo modo historia |

</details>

<details>
<summary><b>Si algo no anda</b></summary>

Mirá primero **Directo → Para revisar** y el estado de cada plataforma. Si sigue igual, abrí un [issue](https://github.com/TizianoBertinetti/streamer-hub/issues) con la versión, qué hiciste y qué pasó. El registro está en `%APPDATA%\Streamer Hub\rust\logs`: antes de pegarlo, sacá nombres y mensajes de tu chat. Nunca pegues claves.

</details>

<details>
<summary><b>Actualizar, desinstalar y venir de la versión en Python</b></summary>

- **Actualizar:** cerrá la app e instalá la versión nueva encima. Cuando hay una, avisa; se apaga en Ajustes → Versión.
- **Desinstalar:** desde Configuración → Aplicaciones. Pregunta si borrar también tu configuración (`%APPDATA%\Streamer Hub`); lo que hayas copiado a la carpeta de un juego se saca a mano. Antes desconectá la cuenta de Kick, para que el relay borre lo de tu canal.
- **Desde la versión en Python:** exportá allá la copia de seguridad y acá usá Ajustes → Copia de seguridad → Importar. No entran las claves, los puntos ni los emotes.

</details>

## Límites conocidos

- La lectura de YouTube, TikTok y el chat público de Kick no usa una API oficial: puede dejar de andar si la plataforma cambia, y sus términos pueden no permitirlo.
- La cuenta de Kick pasa por un servidor del autor. Si se cae, la app pasa sola al chat público y vuelve cuando se recupera; mientras tanto no llegan follows, subs ni canjes.
- Las voces de Windows de 32 bits (Loquendo) no cargan.

## Cómo funciona

```mermaid
flowchart LR
    PL["Kick, Twitch, YouTube, TikTok"] --> CON["Conectores"]
    subgraph EXE["Un solo ejecutable en Rust"]
        CON --> BUS["Bus de eventos"]
        BUS --> SRV["Servidor local"]
        BUS --> TTS["Texto a voz"]
        BUS --> UI["Ventana"]
    end
    SRV --> OBS["OBS"]
```

- **Rust en vez de Python y Node.** La versión anterior ocupaba casi 1 GB instalada; ahora el `.exe` pesa unos 33 MB, más las voces que elijas bajar. A cambio, hubo que reescribir cada herramienta con sus pruebas.
- **La ventana recibe los eventos en lotes de 100 ms.** Con 200 mensajes por segundo, bajó de 91 % a 14 % de un núcleo. A cambio, hasta 100 ms de demora en pantalla.
- **Kick por un relay en Cloudflare.** Kick manda sus eventos a una dirección pública y pide una clave secreta, que no puede ir en un `.exe`. A cambio, todos dependen de ese servidor.

Los protocolos, la seguridad y el resto de las decisiones están en la [documentación técnica](docs/TECNICA.md). El relay tiene su [propio README](relay/README.md).

## Compilar

Con [Rust](https://rustup.rs) estable, [Node](https://nodejs.org/) 22 o más nuevo, CMake y Visual Studio Build Tools:

```powershell
npm ci
npm run build
cargo run --release -p app --features tauri/custom-protocol
cargo test --workspace
```

## Privacidad y licencia

Tus datos quedan en tu PC y las claves se cifran con tu usuario de Windows. No hay estadísticas de uso. Con la cuenta de Kick conectada, tus eventos pasan por el relay; Personajes IA y las voces en línea mandan parte del chat a Gemini, OpenAI o Microsoft. Si buscás historias para un video largo, el texto de lo que se dijo en ese stream va a la IA que elegiste. El detalle está en [qué datos guarda y a dónde van](backend/POLITICA_DE_DATOS.md).

El código es [MIT](LICENSE) © Tiziano Bertinetti, con dos excepciones: el mod de RDR2 es GPL-3.0 (ver su [LEEME](backend/assets/mods/rdr2/LEEME.md)), y el `.exe` compilado se distribuye bajo GPL-3.0 porque incluye `espeak-ng`.

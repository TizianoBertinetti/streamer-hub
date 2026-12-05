# Streamer Hub: guía para agentes

App de escritorio para streamers (Windows) con overlays para OBS y un relay oficial de Kick. Tres capas.

| Capa | Carpeta | Stack |
|---|---|---|
| App y núcleo | `crates/app`, `crates/hub` | Rust, Tokio, CreamUI, axum + Socket.IO |
| Overlays de OBS (12) | `backend/public_*`, `backend/public` | HTML/CSS/JS sin build, van dentro del `.exe` |
| Relay y panel | `relay/` | TypeScript, Workers, Durable Objects, Next.js |

Identidad visual y movimiento de las tres: [DESIGN.md](DESIGN.md).

## Comandos

Rust (desde la raíz; necesita Windows, CMake y Visual Studio Build Tools):

```powershell
cargo run --release -p app
cargo test --workspace      # lo que corre el CI; las pruebas en vivo están con #[ignore]
cargo clippy --workspace --all-targets -- -D warnings   # el CI falla con cualquier aviso
```

Relay (desde `relay/`): `npm run check` (lint, tipos, tests) y `npm run build -w @relay-oficial/panel`.
El resto de los comandos y reglas están en [relay/CLAUDE.md](relay/CLAUDE.md): leerlo antes de tocar `relay/`.

## Reglas: crates/

- CreamUI queda fijado en `rev = "335824c"`. No actualizarlo sin pedido y sin probar en Windows.
- Las señales de la UI son de un solo hilo: la red nunca las toca; manda `HubEvent` y la ventana los aplica.
- El hilo de red entrega los eventos a la ventana en lotes cada 100 ms. No emitir uno por uno.
- `crates/hub` no depende de la interfaz.
- Sin `.unwrap()` sobre datos de afuera (red, archivos, chat). `expect` solo para invariantes fijas.
- Los `Mutex` se toman con `locked()` (`hub::sync::LockExt`), no con `lock().unwrap()`, fuera de los tests.
- Nada bloqueante dentro de tareas de Tokio ni en el hilo de la ventana.
- Secretos solo cifrados con DPAPI (`secret.rs`).
- Colores desde `pal()` (`theme.rs`), nunca hex sueltos en las pantallas.

## Reglas: backend/ (overlays)

- Fondo transparente. Colores y fuentes salen de `public_shared/overlay.css`.
- Todo texto del chat o de una plataforma entra con `textContent` o escapado. Nunca crudo en `innerHTML`.
- Sin dependencias remotas nuevas ni paso de build.
- El servidor escucha solo en 127.0.0.1 y valida Host y Origin (`origin.rs`). No relajarlo.
- Los nombres de eventos de Socket.IO son contrato con `crates/hub`.
- El chat y las alertas viven en `public_shared/` (`chat.js`, `alerts.js`) como piezas que se montan en un
  contenedor: las usan sus páginas sueltas y el lienzo (`public_canvas`). Su CSS va encerrado en `.hub-chat` y
  `.hub-alerts`.
- El editor del lienzo guarda por el canal interno de WebView2 (`webview::set_ipc_handler`), no por HTTP: el
  servidor local no acepta escrituras.

## Reglas: relay/

- `relay/specs/002-contrato-app.md` es contrato con la app publicada: no se cambia sin cambiar la app.
- Especificación primero (`relay/specs/`).

## Privacidad

No leer ni imprimir `hub_settings.json`, `config.json`, `points.json`, `chat_history.json`, `.dev.vars` ni `.env*`.
Los datos reales de la app están en `%APPDATA%\Streamer Hub`. Para pruebas, usar `HUB_DATA_DIR` con una carpeta vacía.
Las pruebas en vivo se hacen con canales públicos ajenos.

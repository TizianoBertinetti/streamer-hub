# RelayOficial

[![CI](https://github.com/TizianoBertinetti/RelayOficial/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/RelayOficial/actions/workflows/ci.yml)
![TypeScript](https://img.shields.io/badge/TypeScript-estricto-3178C6?logo=typescript&logoColor=white)
![Cloudflare Workers](https://img.shields.io/badge/Cloudflare-Workers%20%2B%20Durable%20Objects-F38020?logo=cloudflare&logoColor=white)
![Licencia MIT](https://img.shields.io/badge/licencia-MIT-blue)

**El puente entre la API oficial de Kick y [Streamer Hub](https://github.com/TizianoBertinetti/streamer-hub).**

Kick manda los eventos de un canal (chat, follows, subs, regalos, KICKs, canjes) solo por webhook a una URL
pública, y pide la clave secreta de la app para el login. Ninguna de las dos cosas puede vivir en la PC de cada
streamer. RelayOficial se publica una sola vez y sirve a todos:

```
Kick ──webhooks firmados──▶ Worker ──▶ Durable Object (uno por canal) ──WebSocket──▶ Streamer Hub
  ▲                            │
  └── escribir / moderar ◀─────┘ (lista cerrada, solo en el canal propio)
```

> **Estado:** en construcción. Listas las fases 0 y 1 de 6: el relay ya está portado a TypeScript, con 30 tests.

## Cómo se construye

Con **especificación primero** y agentes de IA. Cada parte empieza como un documento en [`specs/`](specs/) con su
fecha; después se implementa con tests en el runtime real de Workers. Las reglas para los agentes están en
[`CLAUDE.md`](CLAUDE.md).

| Especificación | Tema |
|---|---|
| [001-vision](specs/001-vision.md) | Problema, solución, alcance y riesgos |
| [002-contrato-app](specs/002-contrato-app.md) | Rutas y mensajes que la app de escritorio ya usa: no se pueden romper |
| [003-relay-typescript](specs/003-relay-typescript.md) | Port del relay a TypeScript y cinco arreglos de seguridad y robustez |

## Estructura

| Carpeta | Qué hay |
|---|---|
| `apps/relay` | El Worker y el Durable Object por canal |
| `packages/shared` | Tipos del contrato, compartidos por el relay, el panel y los tests |
| `specs` | Especificaciones |

## Desarrollo

Necesita Node 20 o más nuevo.

```
npm install
npm run check      # lint + tipos + tests
npm run dev -w @relay-oficial/relay   # antes: copiar apps/relay/.dev.vars.example como .dev.vars
```

## Licencia

MIT.

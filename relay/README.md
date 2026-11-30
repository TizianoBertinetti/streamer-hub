# RelayOficial

[![CI](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/ci.yml)
![TypeScript](https://img.shields.io/badge/TypeScript-estricto-3178C6?logo=typescript&logoColor=white)
![Cloudflare Workers](https://img.shields.io/badge/Cloudflare-Workers%20%2B%20Durable%20Objects-F38020?logo=cloudflare&logoColor=white)
![Licencia MIT](https://img.shields.io/badge/licencia-MIT-blue)

**El puente entre la API oficial de Kick y [Streamer Hub](../README.md).** Vive en la carpeta `relay/` del repo de Streamer Hub; los comandos de abajo se corren desde acá.

Kick manda los eventos de un canal (chat, follows, subs, regalos, KICKs, canjes) solo por webhook a una URL
pública, y pide la clave secreta de la app para el login. Ninguna de las dos cosas puede vivir en la PC de cada
streamer. RelayOficial se publica una sola vez y sirve a todos:

```
Kick ──webhooks firmados──▶ Worker ──▶ Durable Object (uno por canal) ──WebSocket──▶ Streamer Hub
  ▲                            │                │
  └── escribir / moderar ◀─────┘                └──WebSocket con ticket──▶ Panel (Next.js)
```

> **Estado:** en producción (fases 0 a 4 de 6). Las fases 0 a 3 están probadas de punta a punta con un canal real;
> el historial y los resúmenes con IA (fase 4) están publicados y con tests, pero **todavía sin probar con un directo real**.
> Relay: `https://relay-oficial.tizianob.workers.dev` · Panel: `https://relay-oficial-panel.tizianob.workers.dev`

## Cómo se construye

Con **especificación primero** y agentes de IA. Cada parte empieza como un documento en [`specs/`](specs/) con su
fecha; después se implementa con tests en el runtime real de Workers. Las reglas para los agentes están en
[`CLAUDE.md`](CLAUDE.md). **[Cómo se construyó](docs/como-se-construyo.md)** cuenta qué decidí yo, qué hizo el agente,
qué se encontró en el código viejo y qué hubo que corregir.

| Especificación | Tema |
|---|---|
| [001-vision](specs/001-vision.md) | Problema, solución, alcance y riesgos |
| [002-contrato-app](specs/002-contrato-app.md) | Rutas y mensajes que la app de escritorio ya usa: no se pueden romper |
| [003-relay-typescript](specs/003-relay-typescript.md) | Port del relay a TypeScript y cinco arreglos de seguridad y robustez |
| [004-panel](specs/004-panel.md) | Panel web: login con Kick, estado del canal y eventos en vivo |
| [005-historial-ia](specs/005-historial-ia.md) | Historial de streams y resúmenes con Claude Haiku, con la clave de cada streamer cifrada |

## Estructura

| Carpeta | Qué hay |
|---|---|
| `apps/relay` | El Worker y el Durable Object por canal |
| `apps/panel` | El panel en Next.js, publicado en Cloudflare con OpenNext |
| `packages/shared` | Tipos del contrato, compartidos por el relay, el panel y los tests |
| `specs` | Especificaciones |

## Desarrollo

Necesita Node 20 o más nuevo.

```
npm install
npm run check      # lint + tipos + tests
npm run dev -w @relay-oficial/relay   # antes: copiar apps/relay/.dev.vars.example como .dev.vars
```

## Publicarlo

Una sola vez, desde `apps/relay`:

1. `npx wrangler login` y `npx wrangler kv namespace create RELAY_KV`; el `id` va en `wrangler.jsonc`.
2. Primer deploy con claves provisorias (Cloudflare no acepta un Worker nuevo sin sus secretos):
   `npx wrangler deploy --secrets-file <archivo con KICK_CLIENT_ID=… y KICK_CLIENT_SECRET=…>`.
3. La URL que devuelve va en `PUBLIC_URL` (`wrangler.jsonc`); se vuelve a publicar con `npx wrangler deploy`.
4. En [kick.com/settings/developer](https://kick.com/settings/developer), crear la app con Redirect URL `<URL>/callback`,
   webhooks en `<URL>/webhook` y solo estos permisos: leer usuario, leer canal, leer puntos del canal, escribir en el chat,
   suscribirse a eventos, moderar y moderar mensajes.
5. `npx wrangler secret put KICK_CLIENT_ID` y `npx wrangler secret put KICK_CLIENT_SECRET` con las claves reales.
   Y la clave maestra que cifra las claves de Anthropic de cada streamer (32 bytes al azar, nunca a la vista):
   `node -e "process.stdout.write(require('crypto').randomBytes(32).toString('base64'))" | npx wrangler secret put CLAVE_MAESTRA`
6. El panel: `npm run deploy -w @relay-oficial/panel`. Le habla al relay por service binding, así que el relay tiene
   que estar publicado antes.

## Licencia

MIT.

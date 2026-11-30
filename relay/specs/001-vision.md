# 001 · Visión

- **Estado:** aprobada
- **Fecha:** 29/11/2026

## Problema

Streamer Hub lee el chat y los eventos de Kick por Pusher, una vía que Kick no documenta. Cuando Kick la cambia, el chat se corta (ya pasó en octubre de 2026). La API oficial de Kick manda los eventos solo por **webhook a una URL pública**, y para el login pide la **clave secreta de la app**. Ninguna de las dos cosas puede vivir en la PC de cada streamer.

## Solución

**RelayOficial** es un servicio serverless publicado una sola vez que sirve a todos los que usan Streamer Hub:

1. El streamer toca «Conectar con Kick» en la app e inicia sesión en el navegador (OAuth 2.1 con PKCE).
2. El relay se suscribe a los eventos de su canal y recibe los webhooks firmados de Kick.
3. Los reenvía a la app de escritorio por WebSocket y le guarda los últimos 2 minutos por si se reconecta.
4. La app escribe y modera en el chat a través del relay, solo con una lista cerrada de operaciones y solo en su propio canal.

Además hay un **panel web** donde el streamer ve el estado de la conexión, los eventos recientes y el historial de sus streams. Si carga su propia clave de la API de Anthropic, también ve un resumen de cada stream generado con IA.

## Objetivos

- Reemplazar Pusher como vía principal de Streamer Hub sin cambiar la app: el contrato de `002-contrato-app.md` se mantiene exacto.
- No guardar datos más allá de lo necesario:
  - el login de Kick;
  - los eventos de los últimos 2 minutos;
  - las estadísticas agregadas de cada stream;
  - el texto del chat solo hasta generar el resumen.
- Costo cero con el plan gratis de Cloudflare en la escala inicial.
- Código abierto, tipado de punta a punta y probado en el runtime real de Workers.

## Fuera de alcance

- Leer el chat de canales ajenos: el Clipper de Streamer Hub sigue usando Pusher para eso.
- Bots, comandos o lógica de chat: eso vive en la app.
- Otras plataformas (Twitch, YouTube, TikTok).

## Arquitectura

```
Kick ──webhooks firmados──▶ Worker ──▶ Durable Object (uno por canal) ──WebSocket──▶ Streamer Hub
  ▲                            │                │
  └── escribir/moderar ◀───────┘                └──▶ API de solo lectura ──▶ Panel (Next.js)
```

| Pieza | Tecnología | Por qué |
|---|---|---|
| Entrada HTTP | Cloudflare Worker | Una sola URL pública para Kick y para la app |
| Estado por canal | Durable Object con SQLite | Mantiene los WebSockets en hibernación: si nadie habla, no consume |
| Sesiones e intercambio de login | Workers KV | Lecturas rápidas y vencimiento automático |
| Panel | Next.js en Cloudflare (OpenNext) | Mismo proveedor; el login reutiliza el mecanismo `pair` |
| Tipos compartidos | `packages/shared` | Un solo contrato para el relay, el panel y los tests |

## Riesgos

| Riesgo | Mitigación |
|---|---|
| Kick limita las apps sin verificar a 1.000 canales | Pedir la verificación cuando haga falta (`developers@kick.com`) |
| Kick cambia la API o la firma | La clave pública se pide de nuevo si una firma no valida; hay tests con firmas reales generadas |
| El relay se cae | La app vuelve sola a Pusher como respaldo |
| Claves de terceros guardadas (tokens de Kick y claves de Anthropic) | Cifrado en reposo, nunca se devuelven al cliente y se borran al cerrar sesión |

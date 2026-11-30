# 003 · Relay en TypeScript (fase 1)

- **Estado:** aprobada
- **Fecha:** 29/11/2026
- **Depende de:** 002-contrato-app

## Objetivo

Portar el relay en JavaScript de Streamer Hub (`streamer_hub/relay/src/*.js`) a TypeScript estricto, sin cambiar el contrato de la spec 002, y corregir cinco problemas que salieron de leer el código.

## Diseño

| Archivo | Responsabilidad |
|---|---|
| `src/kick.ts` | Todo lo que se habla con Kick: OAuth con PKCE, la API, la firma de los webhooks y la lista de pedidos permitidos. Sin dependencias: Web Crypto y `fetch` |
| `src/html.ts` | Página mínima para el navegador, con escape de HTML |
| `src/canal.ts` | Durable Object `Canal`, uno por canal de Kick. Guarda el login, deduplica y reenvía los eventos y mantiene los WebSockets en hibernación |
| `src/index.ts` | Rutas HTTP del contrato y sesiones en KV |

**Cambios internos, que no afectan el contrato:**
- El Durable Object expone **métodos RPC** (`preparar`, `evento`, `pedirAKick`, `olvidar`) en lugar de rutas `fetch` internas. Solo el WebSocket sigue entrando por `fetch`, porque necesita el upgrade.
- Los ids de webhooks ya vistos y el buffer de reconexión viven en tablas del **SQLite del Durable Object**.
- Bindings: `CANAL` (Durable Object), `RELAY_KV` (KV), `PUBLIC_URL` (variable), `KICK_CLIENT_ID` y `KICK_CLIENT_SECRET` (secretos).

## Arreglos

| # | Problema en el relay en JS | Corrección | Test |
|---|---|---|---|
| A1 | `page()` mete `user.name` y `e.message` en el HTML sin escapar: un nombre o un error con `<script>` se ejecutaría en el dominio del relay | `escaparHtml()` en todo texto variable | Un nombre con `<script>` sale escapado |
| A2 | Un webhook válido de un canal que nunca inició sesión se guarda igual en el buffer | `evento()` lo ignora si el canal no tiene login: no escribe nada | Un webhook de un canal desconocido no deja datos guardados |
| A3 | `/logout` olvida el login pero no da de baja las suscripciones en Kick: Kick sigue mandando webhooks de ese canal | Se guardan los `subscription_id` que devuelve `POST /events/subscriptions`. Al cerrar sesión se llama `DELETE /public/v1/events/subscriptions?id=…&id=…` antes de borrar los tokens. Si Kick falla, igual se borra todo localmente | El logout llama al DELETE con los ids guardados |
| A4 | `seen` es una lista de 500 ids que se lee y se reescribe entera en cada evento | Tabla `vistos(id PRIMARY KEY, at)`. Se borran los de más de 24 horas | Un webhook repetido no se reenvía |
| A5 | Las sesiones en KV no vencen nunca | Vencen a los 180 días. Se renuevan al abrir el WebSocket, como mucho una vez por día | La sesión se guarda con vencimiento |

## Fuera de alcance

- Volver a suscribirse sola si Kick da de baja las suscripciones. Según la documentación de Kick, eso pasa si los webhooks fallan durante más de un día. Queda anotado como riesgo para una spec futura.
- La API del panel y el historial de streams (fases 3 y 4).

## Criterio de terminado

- Están portados todos los tests del relay viejo: PKCE, URL de autorización, firma, fecha del webhook, canal del payload, flujo login → callback → pair, webhook firmado y lista de pedidos.
- Cada arreglo A1-A5 tiene su test.
- Hay un test de contrato por ruta de la spec 002, que incluye el WebSocket: `relay.hello`, el buffer con `since`, el ping/pong y el cierre `4001`.
- `npm run check` pasa.

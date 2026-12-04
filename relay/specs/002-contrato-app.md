# 002 · Contrato con Streamer Hub

- **Estado:** aprobada
- **Fecha:** 29/11/2026 (login actualizado el 03/12/2026 por la spec 006)
- **Fuente:** el relay en JavaScript (`streamer_hub/relay/src`) y el cliente en Rust (`streamer_hub_rs/crates/hub/src/kick_account.rs`).

La app de escritorio ya habla con el relay. **Este contrato no puede cambiar** sin cambiar la app al mismo tiempo. Los tipos viven en `packages/shared/src/contrato.ts`, y los tests de `apps/relay` los verifican contra este documento.

## Rutas

### `GET /login?pair=<X>&puerto=<N>`

La app genera `X` al azar (regex `^[A-Za-z0-9_-]{16,64}$`), escucha en un puerto libre `N` de `127.0.0.1` (1024 a 65535)
y abre esta URL en el navegador. El panel usa `vuelta=panel` en lugar de `puerto` (spec 004).

- **X válido:** responde `302` a `https://id.kick.com/oauth/authorize` con PKCE S256 y un `state` que vence en 10 minutos.
- **X inválido, o sin `puerto` válido ni `vuelta=panel`:** responde `400` con una página HTML.

### `GET /callback?code=…&state=…`

Kick vuelve acá.

- **`state` desconocido o vencido:** `400`, con una página que dice "Se venció el login".
- **El usuario rechazó el permiso** (`error` presente): `400`.
- **Sin problemas:**
  1. canjea el código;
  2. lee el usuario;
  3. guarda los tokens en el Durable Object del canal;
  4. se suscribe a los eventos;
  5. crea la sesión;
  6. crea un código `C` de un solo uso y deja el resultado en `pair:<X>`, con el hash de `C`, durante 10 minutos;
  7. responde `302` a `http://127.0.0.1:<N>/?state=<X>&code=<C>`.

### `GET /pair/<X>?code=<C>`

La app la pide cuando recibe la vuelta en su puerto, y reintenta cada 2 segundos si todavía no está.

| Caso | Respuesta |
|---|---|
| X inválido | `400` `{"ok": false}` |
| Sin resultado, sin `C` o con `C` equivocado | `200` `{"ok": false, "pending": true}` |
| `X` y `C` correctos | `200` `{"ok": true, "session": "<S>", "user": {"id": <int>, "name": "<str>"}}` |

El resultado se entrega **una sola vez**: después se borra.

### `POST /webhook`

Kick manda los eventos con los headers `Kick-Event-Message-Id`, `Kick-Event-Message-Timestamp`, `Kick-Event-Signature` y `Kick-Event-Type`.

- **La firma** es RSA PKCS#1 v1.5 con SHA-256 sobre `<messageId>.<timestamp>.<body>`, en base64.
- **Timestamp** a más de 10 minutos de la hora actual: `400`.
- **Firma inválida:** se pide de nuevo la clave pública por si Kick la rotó. Si sigue inválida: `401`.
- **Sin `broadcaster.user_id` entero:** `400`.
- **Sin problemas:** `200`. Un `messageId` repetido no se reenvía.

### `GET /ws?session=<S>[&since=<ms>]`

Es un WebSocket. Si la sesión es inválida, responde `401` con un texto plano.

1. Lo primero que llega es `{"type": "relay.hello", "data": {"user": {"id", "name"}}}`.
2. Después llegan los eventos del buffer con `at > since`, como máximo 50 y de los últimos 2 minutos.
3. Después, los eventos en vivo.

Cada evento tiene la forma `{"type": "<tipo de Kick>", "data": <payload de Kick>, "at": <ms epoch>}`. La app guarda el mayor `at` que vio y lo manda como `since` al reconectarse.

**Keepalive:** si la app manda el texto `ping`, el relay contesta `pong`.

Si la sesión se cierra, el relay cierra el socket con el código `4001`.

### `POST /kick`

Lleva `Authorization: Bearer <S>` y un body `{"method", "path", "body"}`.

Solo se permite:
- `POST /public/v1/chat`
- `POST` y `DELETE` en `/public/v1/moderation/bans`
- `DELETE /public/v1/chat/<id>`, donde `id` cumple `[\w-]{1,64}`

| Caso | Respuesta |
|---|---|
| Operación permitida | `200` `{"ok": true, "data": …}` |
| Operación fuera de la lista | `403` `{"ok": false, "error": "pedido no permitido"}` |
| Kick falló | `502` `{"ok": false, "error": "…"}` |

Si `body.broadcaster_user_id` está presente, **se reemplaza siempre** por el canal de la sesión.

### `POST /logout`

Lleva `Authorization: Bearer <S>`. Borra la sesión y el login del canal, cierra los WebSockets y responde `{"ok": true}`.

### `GET /health`

Responde `{"ok": true}`.

## Eventos suscritos (versión 1)

`chat.message.sent`, `channel.followed`, `channel.subscription.new`, `channel.subscription.renewal`, `channel.subscription.gifts`, `kicks.gifted`, `channel.reward.redemption.updated`, `livestream.status.updated`.

## Permisos de OAuth

`user:read`, `channel:read`, `events:subscribe`, `chat:write`, `moderation:ban`, `moderation:chat_message:manage`, `channel:rewards:read`.

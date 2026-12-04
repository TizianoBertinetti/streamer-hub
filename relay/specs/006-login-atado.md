# 006 · Login atado a quien lo inició

- **Estado:** aprobada
- **Fecha:** 03/12/2026
- **Depende de:** 002-contrato-app, 004-panel

## Problema

`X` (el `pair`) lo elige quien arma el link, y `GET /pair/<X>` entrega la sesión a cualquiera que lo conozca.
Un atacante genera `X`, le manda a un streamer el link del login y, si el streamer autoriza en Kick, retira la sesión
de ese canal. Con ella puede leer eventos e historial, escribir y banear en el chat y desconectar el canal.

La cookie del panel (spec 004) frena el caso inverso, no este: el atacante no pasa por el panel.

Una página de aviso antes de ir a Kick **no sirve**: el atacante puede abrir `/login` por su cuenta y mandarle a la
víctima directamente la URL de autorización de Kick que le devolvió el relay.

## Decisión

Saber `X` deja de alcanzar. Al terminar el login, el relay crea un código de un solo uso `C` y se lo entrega
**solo al navegador que autorizó**, en una dirección fija que depende de quién inició:

| Quién | Adónde vuelve el navegador |
|---|---|
| App | `http://127.0.0.1:<puerto>/?state=<X>&code=<C>` |
| Panel | `<PANEL_URL>/entrar?pair=<X>&code=<C>` |

La sesión se retira con `X` **y** `C`. En el caso del ataque, `C` llega a la computadora o a la cookie de la víctima,
nunca al atacante.

Es el patrón de redirección a loopback de las apps nativas (RFC 8252).

**Descartado:** un código que el streamer copie a mano. Suma un paso y un atacante puede pedirlo por chat.

## Contrato

### `GET /login?pair=<X>&puerto=<N>` (app) o `?pair=<X>&vuelta=panel` (panel)

- `N`: entero de 1024 a 65535. El host es siempre `127.0.0.1`: del pedido solo sale el número de puerto.
- Sin `puerto` válido ni `vuelta=panel` (con `PANEL_URL` configurada): `400`, con una página que pide actualizar
  Streamer Hub. No se inicia ningún login.

### `GET /callback`

Igual que en la spec 002 hasta crear la sesión. Después:

1. genera `C` (32 bytes al azar);
2. guarda en `pair:<X>`, por 10 minutos, el resultado y el hash de `C`;
3. responde `302` a la dirección de la tabla.

Si el usuario rechaza el permiso, sigue respondiendo la página `400` de la spec 002.

### `GET /pair/<X>?code=<C>`

| Caso | Respuesta |
|---|---|
| X inválido | `400` `{"ok": false}` |
| Sin resultado, sin `C` o con `C` equivocado | `200` `{"ok": false, "pending": true}` |
| `X` y `C` correctos | `200` `{"ok": true, "session", "user"}`, una sola vez |

Un `C` equivocado no borra el resultado, para que un tercero no pueda anular el login. La respuesta es la misma que
"todavía no terminó", para no revelar que existe.

## Cambios

| Dónde | Qué |
|---|---|
| `packages/shared` | Tipos y validación de `puerto` y `code` |
| `apps/relay/src/index.ts` | `login`, `callback`, `resultadoPair` |
| `apps/panel` | `/entrar` lee `code` y lo manda al canjear; sigue exigiendo la cookie |
| `crates/hub/src/kick_account.rs` | `relay_login` abre un puerto local libre, reutiliza `wait_callback` (con `X` como `state`) y canjea una vez |
| `specs/002-contrato-app.md` | Se actualiza en el mismo PR que el código |

## Compatibilidad

El flujo viejo es el vulnerable: mientras el relay lo acepte, el ataque sigue funcionando. Se **retira de una**.

- Las sesiones ya creadas siguen sirviendo: nadie conectado se desconecta.
- Dejan de poder iniciar sesión las apps sin este cambio, incluida la versión en Python (`kick_relay_client.py`).
- Confirmado el 03/12/2026: no hay otros usuarios de la app.

## Orden de publicación

1. Compilar la app nueva.
2. Publicar relay y panel juntos.
3. Probar un login real desde la app y otro desde el panel.

## Tests

- Con `X` solo no se obtiene la sesión, tampoco después de que otro navegador autorizó.
- `C` equivocado no entrega ni borra; el correcto entrega una sola vez.
- `/login` sin `puerto` ni `vuelta=panel`, o con un puerto fuera de rango, responde `400`.
- El `302` del callback va a `127.0.0.1` con el puerto pedido, o a `PANEL_URL`.
- Panel: `/entrar` sin cookie o sin `code` no canjea.
- App: la vuelta con un `state` ajeno se ignora.

## Fuera de alcance

Otro programa malicioso corriendo en la computadora del streamer, y los arreglos menores del relay (sesión en la URL
de `/ws`, detalle en el error 500, límite de pedidos), que van en PRs aparte.

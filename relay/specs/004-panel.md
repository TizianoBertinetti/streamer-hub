# 004 · Panel web (fase 3)

- **Estado:** aprobada
- **Fecha:** 30/11/2026
- **Depende de:** 002-contrato-app, 003-relay-typescript

## Objetivo

Un panel web donde el streamer entra con su cuenta de Kick y ve:

- con qué canal está conectado;
- si el relay tiene un login vigente con Kick y cuántas suscripciones a eventos tiene;
- los eventos de su canal **en vivo**: chat, follows, subs, regalos, KICKs y canjes.

El historial y los resúmenes con IA son de la fase 4.

## Decisiones

| Tema | Decisión | Por qué |
|---|---|---|
| Framework | Next.js (App Router) + TypeScript en Cloudflare Workers con `@opennextjs/cloudflare` | El stack que pide el proyecto, en el mismo proveedor que el relay |
| Login | Se reutiliza el mecanismo `pair` del relay, no un segundo OAuth | Una sola app de Kick y un solo lugar que guarda la clave secreta |
| Sesión del panel | Cookie `HttpOnly`, `Secure`, `SameSite=Lax`. Solo el servidor del panel la usa | El JavaScript del navegador nunca ve la sesión |
| Eventos en vivo | El navegador se conecta directo al WebSocket del relay con un **ticket** de un solo uso que vence en 60 segundos | Next.js en Workers no puede hacer de proxy de WebSockets, y así la sesión no sale del servidor |
| Estilo | El de Streamer Hub (papel y tinta, acento bermellón), con CSS propio | Coherencia visual con la app; sin dependencias de UI |

## Flujo de login

```
Navegador          Panel (Next.js)                    Relay                         Kick
   │  Entrar con Kick  │                                  │                             │
   │──────────────────▶│ genera pair X, cookie pair=X     │                             │
   │◀── 302 ───────────│ → relay/login?pair=X&vuelta=panel│                             │
   │─────────────────────────────────────────────────────▶│ 302 → Kick (PKCE)           │
   │──────────────────────────────────────────────────────────────────────────────────▶ │
   │◀──────────────────────────────────────────────── 302 /callback ──────────────────── │
   │─────────────────────────────────────────────────────▶│ tokens, suscripción, sesión │
   │◀──────────── 302 PANEL_URL/entrar?pair=X&code=C ─────│                             │
   │──────────────────▶│ verifica cookie pair == X        │                             │
   │                   │──── GET /pair/X?code=C ─────────▶│ (se entrega una sola vez)   │
   │◀── 302 /panel ────│ cookie sesion=S (HttpOnly)       │                             │
```

- **`vuelta=panel`:** el relay solo redirige a `PANEL_URL`, que es una variable de entorno. Nunca a una URL que venga en el pedido, para evitar redirecciones abiertas.
- **Cookie `pair`:** frena el *login CSRF*. Sin ella, alguien podría hacer que otra persona termine logueada con su cuenta.

## Cambios en el relay

Ninguno toca el contrato con la app de la spec 002. El login cambió después: ver la spec 006.

| Ruta | Auth | Respuesta |
|---|---|---|
| `GET /login?pair=X&vuelta=panel` | — | Igual que hoy, pero el callback termina en `302 PANEL_URL/entrar?pair=X&code=C` (spec 006) |
| `GET /api/estado` | `Bearer S` | `{ user, kick: { conectado, suscripciones }, ultimoEvento }` |
| `POST /api/ticket` | `Bearer S` | `{ ticket, vence }`: un solo uso y 60 segundos de vida |
| `GET /ws?ticket=T` | ticket | Igual que `/ws?session=S`, pero el ticket se consume al usarlo |
| `POST /api/salir` | `Bearer S` | Borra **solo esa sesión**. No toca el login del canal, así la app sigue andando. (En cambio, `/logout` de la app olvida el canal entero, como dice el contrato) |

**Arreglo de paso:** un segundo login del mismo canal (por ejemplo, desde el panel) vuelve a suscribir los eventos. Ahora los ids de suscripción se **unen** con los que ya había, en lugar de pisarlos, para que el logout de la app pueda dar de baja todo.

## Pantallas

| Ruta | Contenido |
|---|---|
| `/` | Qué es RelayOficial y el botón «Entrar con Kick». Si ya hay sesión, redirige a `/panel` |
| `/panel` | Tarjeta del canal, estado de la conexión con Kick, suscripciones y eventos en vivo. Botón «Salir» |
| `/entrar` | Ruta técnica: canjea el `pair` y deja la cookie |

## Criterio de terminado

- Tests del relay para cada ruta nueva:
  - redirección al panel solo con `vuelta=panel`;
  - la API de estado;
  - el ticket de un solo uso;
  - `/api/salir` no rompe la sesión de la app;
  - la unión de las suscripciones.
- Tests del panel para la lógica de sesión:
  - validación del `pair` contra la cookie;
  - cookies seguras.
- `npm run check` y el build del panel pasan en el CI.
- Relay y panel publicados. Se entra con Kick, se ven los eventos en vivo y se sale.

# 007 · Endurecimiento del relay y del panel

- **Estado:** aprobada
- **Fecha:** 03/12/2026
- **Depende de:** 002-contrato-app, 004-panel

Arreglos menores de la auditoría. No cambian el contrato con la app.

| # | Problema | Corrección |
|---|---|---|
| E1 | El error 500 muestra el mensaje interno en la página | Página genérica; el detalle va solo a los logs |
| E2 | La sesión (`/ws?session=`), los tickets y el `pair` y `code` del login van en la URL, y los logs guardan las URLs | `observability.redact_query_string` en los dos Workers |
| E3 | Cada webhook con firma inválida vuelve a pedir la clave pública a Kick | Como mucho un pedido forzado por minuto en cada instancia |
| E4 | `/login` no tiene límite y escribe en KV | Binding `ratelimits`: 10 por minuto por IP (`CF-Connecting-IP`); al pasarse, `429` |
| E5 | El panel no manda `Content-Security-Policy` | CSP en `next.config.ts` |
| E6 | El ticket se leía y borraba en KV en dos pasos: dos pedidos a la vez podían usarlo | Lo consume el Durable Object del canal, en una sola operación |

## Notas

- E3: si Kick rota la clave justo después de un pedido forzado, esos webhooks se rechazan hasta un minuto y Kick los reintenta.
- E4: el límite de Cloudflare es aproximado y por ubicación.
- E5: `script-src` admite `'unsafe-inline'` porque Next.js inyecta scripts en línea. Usar un nonce necesita middleware y queda
  afuera. La política igual limita a qué servidores se puede conectar la página, quién puede enmarcarla y adónde envían los formularios.

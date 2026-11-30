# RelayOficial: reglas para agentes

Relay entre la API oficial de Kick y Streamer Hub (Cloudflare Workers + Durable Objects), más un panel en Next.js.

## Método

- **Especificación primero.** Todo cambio de comportamiento empieza en `specs/` (un archivo numerado por tema, con estado y fecha). El código implementa la especificación; si hay que desviarse, primero se actualiza la especificación.
- `specs/002-contrato-app.md` es el contrato con la app de escritorio, que ya está publicada: **no se cambia** sin cambiar la app.
- Un PR por tarea, chico, con tests.

## Comandos

```
npm run check                         # lint + tipos + tests (lo mismo que el CI)
npm test -w @relay-oficial/relay      # tests del relay, dentro del runtime de Workers
npm run typegen -w @relay-oficial/relay   # después de tocar wrangler.jsonc
npm run dev -w @relay-oficial/relay   # relay local en http://localhost:8787
```

## Convenciones

- TypeScript estricto (`noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`). Nada de `any`.
- Los tipos del contrato viven en `packages/shared`; el relay y el panel los importan de ahí.
- Comentarios y mensajes al usuario en castellano rioplatense; los nombres de las APIs de Kick, tal cual.
- Sin dependencias en el Worker salvo que hagan falta de verdad: Web Crypto y `fetch` alcanzan para Kick.

## Seguridad

- Los secretos (`KICK_CLIENT_ID`, `KICK_CLIENT_SECRET`, la clave maestra) van con `wrangler secret put` o en `.dev.vars`, que no se versiona. Nunca en el código ni en los tests.
- Todo lo que llega de afuera (webhooks, query strings, nombres de usuario) se valida, y se escapa antes de ponerlo en HTML.
- Las claves de terceros (tokens de Kick, claves de Anthropic de cada usuario) se guardan cifradas y nunca se devuelven al cliente.

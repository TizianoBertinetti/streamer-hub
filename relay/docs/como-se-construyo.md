# Cómo se construyó

RelayOficial se hizo entre el 29 y el 30 de noviembre de 2026 con **especificación primero** y un agente de
programación (Claude Code) haciendo la mayor parte del código. Este documento cuenta cómo se repartió el trabajo:
qué decidí yo, qué hizo el agente, qué se revisó y qué hubo que corregir.

## El problema

Streamer Hub leía los eventos de Kick por Pusher, una conexión que Kick no documenta y que puede cortar en cualquier
momento. La API oficial de Kick existe, pero tiene dos condiciones que una app de escritorio no puede cumplir sola:

- los eventos llegan **solo por webhook**, a una URL pública;
- el login con OAuth necesita la **clave secreta de la app**, que no puede viajar en un `.exe`.

Ya había un relay en JavaScript sin publicar. La idea fue pasarlo a TypeScript, publicarlo una sola vez para todos
los streamers y sumarle un panel web.

## El método

1. **Un plan con decisiones** antes de abrir el editor: qué es y qué no es el proyecto, el contrato que no se puede
   romper, la arquitectura, las fases con su criterio de terminado y los costos de la IA.
2. **Una especificación por fase** en [`specs/`](../specs/), con estado y fecha, escrita y aprobada **antes** del
   código que la implementa. Si en el medio había que cambiar algo, primero se cambiaba la especificación.
3. **Reglas para el agente** en [`CLAUDE.md`](../CLAUDE.md): convenciones, comandos y qué no se toca.
4. **Cada fase se cerraba** con lint, tipos y tests en verde, en local y en la CI. Recién ahí, y con mi OK, se hacía el
   commit y se subía.

| Fase | Especificación | Resultado |
|---|---|---|
| 0 · Base | [001-vision](../specs/001-vision.md), [002-contrato-app](../specs/002-contrato-app.md) | Monorepo, TypeScript estricto, ESLint y CI antes de la primera línea de lógica |
| 1 · Relay en TypeScript | [003-relay-typescript](../specs/003-relay-typescript.md) | Port del relay más cinco arreglos, con tests en el runtime real de Workers |
| 2 · Publicación | (la misma) | Relay en Cloudflare y la app de Kick creada; probado con un canal real |
| 3 · Panel | [004-panel](../specs/004-panel.md) | Next.js con login de Kick y eventos en vivo |
| 4 · Historial e IA | [005-historial-ia](../specs/005-historial-ia.md) | Historial de streams y resumen con Claude Haiku, con la clave de cada streamer |

## Qué decidí yo y qué hizo el agente

**Yo:**
- El alcance y el nombre, y que el chat **no se guarda**: vive solo mientras dura el stream y se borra al generar el
  resumen.
- Cloudflare (Workers + Durable Objects) en vez de un servidor propio, porque el plan gratis alcanza y cuesta cero si
  nadie habla.
- Que cada streamer **traiga su propia clave de Anthropic** (BYOK) en vez de pagar yo los resúmenes, y el modelo
  (Haiku 5.5, el más barato que alcanza para resumir).
- Crear la app en el panel de desarrolladores de Kick y cargar los secretos en Cloudflare. Los secretos los pegué
  siempre en la terminal (`wrangler secret put`), nunca en la conversación con el agente.
- Probar cada fase con mi canal real antes de aprobarla: login, webhooks, eventos en la app de escritorio y en el
  panel.

**El agente:**
- Escribió el plan y las especificaciones a partir de mis respuestas, y las ajustó cuando cambié algo.
- Leyó el relay viejo y encontró cinco problemas antes de portarlo (ver abajo).
- Escribió el código, los tests y la CI, y corrió todo antes de proponer cada commit.
- Investigó la documentación de Kick, de Cloudflare y del SDK de Anthropic cuando algo no salía, en vez de adivinar.

## Lo que se encontró leyendo el código viejo

Antes de portar, el agente revisó el relay en JavaScript y la especificación 003 agregó un arreglo por cada problema,
cada uno con su test:

1. **HTML sin escapar:** el nombre del usuario y los mensajes de error iban directo a la página.
2. **Canales no registrados:** un webhook válido de un canal sin login creaba igual su Durable Object y le guardaba
   eventos.
3. **Suscripciones que quedaban vivas:** cerrar sesión borraba el login pero no daba de baja las suscripciones en Kick.
4. **Duplicados ineficientes:** una lista de 500 ids que se leía y se reescribía entera en cada evento. Pasó a una
   tabla en el SQLite del Durable Object, con índice y limpieza por fecha.
5. **Sesiones que no vencían nunca:** ahora duran 180 días y se renuevan con el uso.

## Lo que hubo que corregir en el camino

No todo salió a la primera. Estos son los problemas reales que aparecieron y cómo se resolvieron:

| Problema | Causa | Arreglo |
|---|---|---|
| `@cloudflare/vitest-pool-workers` no arrancaba | Estaba deprecado | Se pasó a `@cloudflare/vitest-plugin` |
| Tests que fallaban según el orden | Los tests de un mismo archivo comparten el almacenamiento del Durable Object | Un usuario distinto por test |
| `workerd` se caía al arrancar | El módulo principal del Worker exportaba constantes y funciones sueltas | Se movieron a otros módulos |
| Los secretos no tenían tipo | `wrangler types` no los conocía | `secrets.required` en `wrangler.jsonc` |
| No compilaba el SQLite tipado | `SqlStorage` necesita alias de tipo, no interfaces | Alias de tipo |
| El panel no le podía hablar al relay (error 1042) | Cloudflare no deja que un Worker llame a otro de la misma cuenta por su URL pública | Service binding entre los dos |
| La CI marcaba tipos desactualizados | Los tipos generados cambiaban si existía el build de OpenNext | Se borra `.open-next` antes de generarlos |
| El primer deploy fallaba | Cloudflare no acepta un Worker nuevo sin sus secretos | Primer deploy con `--secrets-file` y claves provisorias |

## Seguridad

Lo pidió la especificación y lo verifican los tests:

- **Webhooks:** se valida la firma RSA de Kick sobre `id.timestamp.cuerpo` con la clave pública oficial.
- **Login del panel:** cookie `HttpOnly`, `Secure` y `SameSite=Lax`, más una cookie de emparejamiento contra el login
  forzado (login CSRF). La dirección de vuelta sale de la configuración, nunca del pedido.
- **WebSocket del panel:** con tickets de un solo uso; la sesión nunca viaja en la URL.
- **Claves de Anthropic:** cifradas con AES-256-GCM, con una clave derivada por canal (HKDF) de una clave maestra que
  solo conoce Cloudflare. Nunca vuelven al navegador: el panel muestra solo los últimos 4 caracteres.

## Costos de la IA

El resumen de un stream se pensó para que cueste centavos de la cuenta de cada streamer:

- se manda una muestra del chat (los 10 minutos de más actividad y una muestra del resto), con un tope medido con
  `count_tokens`;
- salida estructurada con un esquema `zod` (`messages.parse`), así el panel muestra el resultado sin interpretar texto
  libre;
- como mucho un resumen por stream y tres por día por canal, con un interruptor para apagarlo.

## En números

- **80 tests:** 54 del relay (dentro del runtime de Workers, con Kick y Claude simulados), 13 del panel y 13 del
  contrato compartido.
- **5 especificaciones** y una CI que corre lint, tipos, tests y el build del panel en cada push.

## Lo que todavía no está

- **La fase 4 no se probó con un directo real.** Tiene tests, pero falta ver un resumen de punta a punta con un
  stream de verdad.
- **Commits por fase y no PRs chicos.** El plan pedía un PR por tarea; en la práctica cada fase entró como un commit
  revisado. Para seguir, cada cambio va en su propio PR.
- **La fase 5** (capturas del panel y una demo) está en curso.

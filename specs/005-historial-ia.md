# 005 · Historial de streams y resúmenes con IA (fase 4)

- **Estado:** aprobada
- **Fecha:** 30/11/2026
- **Depende de:** 003-relay-typescript, 004-panel

## Objetivo

Que el streamer vea en el panel el historial de sus directos:
- duración;
- mensajes del chat y el pico por minuto;
- follows, subs, subs regaladas y KICKs;
- quiénes escribieron más;
- un **resumen hecho con IA**, si cargó su propia clave de Anthropic.

## Datos (SQLite del Durable Object de cada canal)

| Tabla | Qué guarda | Hasta cuándo |
|---|---|---|
| `streams` | `id`, `inicio`, `fin`, contadores (`mensajes`, `pico_minuto`, `follows`, `subs`, `regaladas`, `kicks`), `resumen` (JSON), `estado_resumen`, `motivo` | Los últimos 50 streams |
| `por_minuto` | Mensajes por minuto del stream en curso, para calcular el pico | Hasta que termina el stream |
| `chatters` | Mensajes por usuario del stream en curso: sale el top 5 | Hasta que termina el stream |
| `mensajes_temp` | El texto del chat del stream en curso (`at`, `usuario`, `texto`) | **Se borra al terminar el resumen**, salga bien o mal |

**Reglas:**
- **Inicio y fin:** `livestream.status.updated` con `is_live: true` abre un stream. Con `false` lo cierra y programa el resumen con una alarma del Durable Object, 5 segundos después.
- **Fuera del directo:** los eventos que llegan sin stream abierto no se cuentan. Siguen yendo a la app y al panel en vivo como siempre.
- **Stream colgado:** si llega un inicio con otro stream todavía abierto (Kick no mandó el fin), el abierto se cierra con la hora de su último evento.
- **Tope del chat temporal:** 20.000 mensajes por stream. Más que eso no mejora el resumen.

## Clave de Anthropic de cada usuario (BYOK)

- **Carga:** el panel manda la clave a `POST /api/ia/clave`. Antes de guardarla, el relay la valida con `count_tokens`, que no consume créditos. Si la rechaza Anthropic, responde `400`.
- **Cifrado:** AES-256-GCM con un IV al azar. La clave de cifrado se deriva con HKDF de la clave maestra `CLAVE_MAESTRA` (secreto del Worker), usando el id del canal como `info`. Así una clave cifrada no se puede mover a otro canal.
- **Nunca se devuelve:** `GET /api/estado` muestra solo los últimos 4 caracteres.
- **Borrado:** `DELETE /api/ia/clave`. El logout de la app (`olvidar`) borra todo, la clave incluida.
- **Interruptor:** `POST /api/ia` con `{activo}` prende o apaga los resúmenes sin borrar la clave.

## Resumen

- **Modelo:** `claude-haiku-5-5` con `output_config.effort: "low"` (decidido el 29/11/2026).
- **Salida estructurada:** `client.messages.parse()` con `zodOutputFormat` y este esquema:
  ```ts
  { titulo: string, resumen: string, momentos: { minuto: number, descripcion: string }[],
    temas: string[], tono: 'tranquilo' | 'picante' | 'festivo' | 'tenso' }
  ```
- **Muestra del chat:**
  - los mensajes de los 10 minutos con más actividad, más una muestra pareja del resto;
  - un tope de 15.000 tokens medido con `count_tokens`: si se pasa, se recorta y se vuelve a medir.
- **Prompt:**
  - las instrucciones van primero y fijas. No se usa caché de prompt: el prefijo fijo es más corto que el mínimo que cachea la API, y cada stream se resume una sola vez;
  - los mensajes del chat van como **datos**, nunca como instrucciones: el chat lo escribe cualquiera, así que el prompt lo dice explícitamente.
- **Límites:**
  - como mucho un resumen por stream;
  - 3 por canal por día;
  - `max_tokens` de 4.000.
- **Errores:**
  - si `stop_reason` no es `end_turn`, o el parseo falla, queda `estado_resumen = 'error'` con el motivo;
  - si Anthropic devuelve un error reintentable (429 o 5xx), se reintenta con alarma a 1, 5 y 15 minutos;
  - si la clave fue rechazada (401), se desactiva la IA y el panel lo avisa.
- **Sin clave o con la IA apagada:** el stream se guarda igual con sus estadísticas, `estado_resumen = 'sin-ia'`, y el chat temporal se borra.

## API nueva del relay (con `Bearer` de sesión)

| Ruta | Respuesta |
|---|---|
| `GET /api/streams` | Los últimos 20 streams, con estadísticas y resumen |
| `POST /api/ia/clave` `{clave}` | `{ok, final}` o `400 {error}` |
| `DELETE /api/ia/clave` | `{ok}` |
| `POST /api/ia` `{activo}` | `{ok}` |
| `GET /api/estado` | Suma `ia: { clave: '…abcd' \| null, activo, resumenesHoy }` |

## Panel

- **Sección «Historial»:** la lista de streams con fecha, duración y números, y el resumen desplegable con los momentos y los temas.
- **Sección «Resúmenes con IA»:** un formulario para cargar la clave, que se envía por POST y se procesa en el servidor del panel, el interruptor, y cuántos resúmenes van hoy.

## Criterio de terminado

- Tests del relay:
  - inicio y fin de stream con sus estadísticas;
  - el chat temporal borrado después del resumen;
  - la clave cifrada, que no aparece en texto plano en el almacenamiento y no se devuelve nunca;
  - un resumen generado con un Claude falso;
  - el chat del prompt va como datos;
  - el tope diario;
  - los errores y los reintentos;
  - sin clave.
- Tests del panel para mostrar el historial.
- Publicado y probado con un stream real corto. El resumen necesita una clave de Anthropic del streamer.

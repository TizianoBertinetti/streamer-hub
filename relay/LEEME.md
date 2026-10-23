# Relay oficial de Kick

Un Cloudflare Worker que hace de puente entre la API oficial de Kick y Streamer Hub. Se publica **una sola
vez** y sirve para todos los que instalen la app: cada streamer solo toca «Conectar con Kick».

```
Kick ──webhooks firmados──▶ relay (Worker + un Durable Object por canal) ──WebSocket──▶ servidor Node de la app
                             ▲                                                               │
                             └──────────── escribir / moderar (lista cerrada) ◀──────────────┘
```

- **Por qué hace falta:** Kick manda los eventos solo por webhook (a una URL pública) y pide la clave
  secreta de la app para el login. Ninguna de las dos cosas puede vivir en la PC de cada streamer.
- **Qué guarda:** el login de Kick de cada canal (para renovarlo y para escribir o moderar) y los eventos de
  los últimos dos minutos (para la app que se reconecta). Nada más.
- **Costo:** el plan gratis de Cloudflare alcanza para empezar (Workers, Durable Objects con SQLite y KV).
- **Límite de Kick:** una app sin verificar puede leer el chat de hasta 1.000 canales; para más, pedir la
  verificación por mail a developers@kick.com.

## Publicarlo (una sola vez)

Todo desde una terminal en esta carpeta (`relay/`), con Node instalado.

1. **Cuenta de Cloudflare** (gratis): https://dash.cloudflare.com/sign-up
2. **Iniciar sesión con Wrangler** (abre el navegador):
   ```
   npx wrangler@4 login
   ```
3. **Crear el KV** y copiar el `id` que muestra en `wrangler.toml` (línea `id = "..."`):
   ```
   npx wrangler@4 kv namespace create RELAY_KV
   ```
4. **Publicar** y anotar la URL que devuelve (algo como `https://streamer-hub-relay.TU-CUENTA.workers.dev`).
   Ponerla en `PUBLIC_URL` dentro de `wrangler.toml` y publicar de nuevo:
   ```
   npx wrangler@4 deploy
   ```
5. **Crear la app «Streamer Hub» en Kick:** https://kick.com/settings/developer → crear app.
   - Redirect URL: `<la URL>/callback`
   - Activar webhooks, Webhook URL: `<la URL>/webhook`
   - Permisos: leer usuario, leer canal, suscribirse a eventos, escribir en el chat, banear, borrar mensajes
     del chat y leer recompensas.
6. **Cargar las claves de la app de Kick en el relay.** Cada comando pide el valor: lo pegás vos (no queda en
   ningún archivo del repo):
   ```
   npx wrangler@4 secret put KICK_CLIENT_ID
   npx wrangler@4 secret put KICK_CLIENT_SECRET
   ```
7. **Probar:** abrir `<la URL>/health` en el navegador tiene que decir `{"ok":true}`.
8. **Avisar la URL a la app:** va en `RELAY_URL` de `app/kick_relay_client.py` (o, para probar antes de
   publicar una versión, en `hub_settings.json` → `kick_relay.url`).

## Desarrollo

```
npm test          # tests del relay (node --test, sin red)
```

Las rutas y la seguridad están explicadas al principio de `src/index.js`. Los eventos llegan a la app en
`backend/kick_relay.js` y se traducen al formato del Hub en `backend/kick_official.js`.

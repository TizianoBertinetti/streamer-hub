// Relay oficial de Kick para Streamer Hub (Cloudflare Worker).
//
// Una sola app de Kick («Streamer Hub») para todos: cada streamer inicia sesión con Kick desde la app y
// el relay recibe por webhook los eventos de su canal (chat, follows, subs, regalos, KICKs, canjes) y se
// los pasa a su app por WebSocket. La clave secreta de la app de Kick vive solo acá: Kick la pide para
// canjear y renovar los tokens, así que no puede ir en la app de escritorio.
//
//   GET  /login?pair=X      la app abre esto en el navegador (X: código al azar que generó la app)
//   GET  /callback          Kick vuelve acá; se guardan los tokens y se suscriben los eventos
//   GET  /pair/X            la app pregunta si ya terminó el login; devuelve su sesión una sola vez
//   POST /webhook           Kick manda los eventos (firmados)
//   GET  /ws?session=S      la app recibe sus eventos
//   POST /kick              la app escribe o modera en SU chat: {method, path, body} de una lista cerrada
//                           (Authorization: Bearer S)
//   POST /logout            la app cierra la sesión
//
// Bindings (wrangler.toml): CHANNEL (Durable Object), RELAY_KV (KV), PUBLIC_URL; secretos KICK_CLIENT_ID y
// KICK_CLIENT_SECRET (`wrangler secret put`).

import {
    authorizeUrl, broadcasterOf, currentUser, exchangeCode, fetchPublicKeyPem, freshTimestamp, importPublicKey,
    pkce, randomToken, sha256, subscribe, verifySignature,
} from './kick.js';

export { Channel } from './channel.js';

const PAIR_RE = /^[A-Za-z0-9_-]{16,64}$/;
const TEN_MINUTES = 600;

let publicKey = null;          // clave de Kick para las firmas (se pide de nuevo si una firma no valida)
let publicKeyAt = 0;

async function kickKey(force = false) {
    if (force || !publicKey || Date.now() - publicKeyAt > 3600 * 1000) {
        publicKey = await importPublicKey(await fetchPublicKeyPem());
        publicKeyAt = Date.now();
    }
    return publicKey;
}

function page(title, text, status = 200) {
    // Página mínima en el estilo de la app: papel y tinta, sin scripts
    const html = `<!doctype html><meta charset="utf-8"><title>${title}</title>
<style>body{background:#f3efe6;color:#1f1d1a;font:16px/1.5 system-ui,sans-serif;display:grid;place-items:center;
height:100vh;margin:0}main{max-width:420px;border:1px solid #d6cfc1;background:#faf8f3;padding:28px 32px}
h1{font:600 20px Georgia,serif;margin:0 0 8px}h1::before{content:"";display:inline-block;width:8px;height:8px;
background:#c8412b;margin-right:10px;vertical-align:middle}</style><main><h1>${title}</h1><p>${text}</p></main>`;
    return new Response(html, { status, headers: { 'Content-Type': 'text/html; charset=utf-8' } });
}

async function sessionUser(env, session) {
    if (!session) return null;
    const id = await env.RELAY_KV.get(`session:${await sha256(session)}`);
    return id ? Number(id) : null;
}

function channel(env, userId) {
    return env.CHANNEL.get(env.CHANNEL.idFromName(String(userId)));
}

function bearer(request) {
    const auth = request.headers.get('Authorization') || '';
    return auth.startsWith('Bearer ') ? auth.slice(7) : '';
}

export async function login(request, env) {
    const pair = new URL(request.url).searchParams.get('pair') || '';
    if (!PAIR_RE.test(pair)) return page('Falta el código', 'Abrí el login desde Streamer Hub.', 400);
    const { verifier, challenge } = await pkce();
    const state = randomToken(24);
    await env.RELAY_KV.put(`state:${state}`, JSON.stringify({ verifier, pair }), { expirationTtl: TEN_MINUTES });
    return Response.redirect(authorizeUrl({
        clientId: env.KICK_CLIENT_ID, redirectUri: `${env.PUBLIC_URL}/callback`, state, challenge,
    }), 302);
}

export async function callback(request, env) {
    const url = new URL(request.url);
    const state = url.searchParams.get('state') || '';
    const saved = await env.RELAY_KV.get(`state:${state}`, 'json');
    if (!saved) return page('Se venció el login', 'Volvé a tocar «Conectar con Kick» en Streamer Hub.', 400);
    await env.RELAY_KV.delete(`state:${state}`);
    if (url.searchParams.get('error')) return page('No se conectó', 'Cancelaste el permiso en Kick.', 400);

    const tokens = await exchangeCode({
        code: url.searchParams.get('code') || '', verifier: saved.verifier, clientId: env.KICK_CLIENT_ID,
        clientSecret: env.KICK_CLIENT_SECRET, redirectUri: `${env.PUBLIC_URL}/callback`,
    });
    const user = await currentUser(tokens.access);
    if (!Number.isInteger(user.id)) return page('No se conectó', 'Kick no devolvió tu usuario.', 502);
    await channel(env, user.id).fetch('https://relay/setup', {
        method: 'POST', body: JSON.stringify({ tokens, user }),
    });
    await subscribe(tokens.access);

    const session = randomToken(32);
    await env.RELAY_KV.put(`session:${await sha256(session)}`, String(user.id));
    await env.RELAY_KV.put(`pair:${saved.pair}`, JSON.stringify({ session, user }), { expirationTtl: TEN_MINUTES });
    return page('Listo', `Conectado como ${user.name || 'tu canal'}. Ya podés volver a Streamer Hub.`);
}

export async function pairResult(pair, env) {
    if (!PAIR_RE.test(pair)) return Response.json({ ok: false }, { status: 400 });
    const result = await env.RELAY_KV.get(`pair:${pair}`, 'json');
    if (!result) return Response.json({ ok: false, pending: true });
    await env.RELAY_KV.delete(`pair:${pair}`);     // la sesión se entrega una sola vez
    return Response.json({ ok: true, ...result });
}

export async function webhook(request, env) {
    const body = await request.text();
    const h = request.headers;
    const msg = {
        messageId: h.get('Kick-Event-Message-Id'), timestamp: h.get('Kick-Event-Message-Timestamp'),
        signature: h.get('Kick-Event-Signature'), body,
    };
    if (!freshTimestamp(msg.timestamp)) return new Response('viejo', { status: 400 });
    let valid = await verifySignature(await kickKey(), msg);
    if (!valid) valid = await verifySignature(await kickKey(true), msg);   // por si Kick rotó la clave
    if (!valid) return new Response('firma inválida', { status: 401 });

    let data;
    try { data = JSON.parse(body); } catch (e) { return new Response('json', { status: 400 }); }
    const userId = broadcasterOf(data);
    if (userId === null) return new Response('sin canal', { status: 400 });
    await channel(env, userId).fetch('https://relay/event', {
        method: 'POST', body: JSON.stringify({ id: msg.messageId, type: h.get('Kick-Event-Type'), data }),
    });
    return new Response('ok');
}

export default {
    async fetch(request, env) {
        const url = new URL(request.url);
        try {
            if (request.method === 'GET' && url.pathname === '/login') return await login(request, env);
            if (request.method === 'GET' && url.pathname === '/callback') return await callback(request, env);
            if (request.method === 'GET' && url.pathname.startsWith('/pair/')) {
                return await pairResult(url.pathname.slice(6), env);
            }
            if (request.method === 'POST' && url.pathname === '/webhook') return await webhook(request, env);
            if (request.method === 'GET' && url.pathname === '/health') return Response.json({ ok: true });

            const session = url.pathname === '/ws' ? url.searchParams.get('session') : bearer(request);
            const userId = await sessionUser(env, session);
            if (['/ws', '/kick', '/logout'].includes(url.pathname) && userId === null) {
                return new Response('sesión inválida', { status: 401 });
            }
            if (url.pathname === '/ws') return channel(env, userId).fetch(new Request('https://relay/ws' + url.search, request));
            if (request.method === 'POST' && url.pathname === '/kick') {
                return channel(env, userId).fetch('https://relay/kick', { method: 'POST', body: await request.text() });
            }
            if (request.method === 'POST' && url.pathname === '/logout') {
                await env.RELAY_KV.delete(`session:${await sha256(session)}`);
                return channel(env, userId).fetch('https://relay/forget', { method: 'POST' });
            }
            return new Response('no', { status: 404 });
        } catch (e) {
            return page('Algo falló', `El relay no pudo completar el pedido (${e.message}). Probá de nuevo.`, 500);
        }
    },
};

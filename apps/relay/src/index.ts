// Relay oficial de Kick para Streamer Hub. Rutas y contrato: specs/002-contrato-app.md.
//
// Una sola app de Kick para todos: cada streamer inicia sesión con Kick desde Streamer Hub y el relay recibe
// por webhook los eventos de su canal y se los pasa a su app por WebSocket. La clave secreta de la app de Kick
// vive solo acá: Kick la pide para canjear y renovar los tokens.

import { PAIR_RE, type PedidoKick, type RespuestaPair } from '@relay-oficial/shared';
import type { Canal } from './canal';
import { pagina } from './html';
import {
    canalDelPayload,
    canjearCodigo,
    claveDeKick,
    fechaVigente,
    pkce,
    suscribir,
    tokenAlAzar,
    urlDeAutorizacion,
    usuarioActual,
    verificarFirma,
} from './kick';
import { borrarSesion, guardarSesion, leerSesion, renovarSiHaceFalta } from './sesiones';

export { Canal } from './canal';

// El módulo principal de un Worker solo puede exportar handlers y clases: lo demás vive en otros módulos

const DIEZ_MINUTOS = 600;

function canal(env: Env, userId: number): DurableObjectStub<Canal> {
    const ns = env.CANAL as DurableObjectNamespace<Canal>;
    return ns.get(ns.idFromName(String(userId)));
}

function bearer(request: Request): string {
    const auth = request.headers.get('Authorization') ?? '';
    return auth.startsWith('Bearer ') ? auth.slice(7) : '';
}

async function login(url: URL, env: Env): Promise<Response> {
    const pair = url.searchParams.get('pair') ?? '';
    if (!PAIR_RE.test(pair)) return pagina('Falta el código', 'Abrí el login desde Streamer Hub.', 400);
    if (!env.KICK_CLIENT_ID || !env.KICK_CLIENT_SECRET) {
        return pagina('El relay no está configurado', 'Faltan las claves de la app de Kick.', 503);
    }
    const { verifier, challenge } = await pkce();
    const state = tokenAlAzar(24);
    await env.RELAY_KV.put(`state:${state}`, JSON.stringify({ verifier, pair }), { expirationTtl: DIEZ_MINUTOS });
    return Response.redirect(
        urlDeAutorizacion({ clientId: env.KICK_CLIENT_ID, redirectUri: `${env.PUBLIC_URL}/callback`, state, challenge }),
        302,
    );
}

async function callback(url: URL, env: Env): Promise<Response> {
    const state = url.searchParams.get('state') ?? '';
    const guardado = await env.RELAY_KV.get<{ verifier: string; pair: string }>(`state:${state}`, 'json');
    if (!guardado) return pagina('Se venció el login', 'Volvé a tocar «Conectar con Kick» en Streamer Hub.', 400);
    await env.RELAY_KV.delete(`state:${state}`);
    if (url.searchParams.get('error')) return pagina('No se conectó', 'Cancelaste el permiso en Kick.', 400);

    const tokens = await canjearCodigo({
        code: url.searchParams.get('code') ?? '',
        verifier: guardado.verifier,
        clientId: env.KICK_CLIENT_ID,
        clientSecret: env.KICK_CLIENT_SECRET,
        redirectUri: `${env.PUBLIC_URL}/callback`,
    });
    const user = await usuarioActual(tokens.access);
    if (!user) return pagina('No se conectó', 'Kick no devolvió tu usuario.', 502);
    const suscripciones = await suscribir(tokens.access);
    await canal(env, user.id).preparar(tokens, user, suscripciones);

    const session = tokenAlAzar(32);
    await guardarSesion(env.RELAY_KV, session, user.id);
    const resultado: RespuestaPair = { ok: true, session, user };
    await env.RELAY_KV.put(`pair:${guardado.pair}`, JSON.stringify(resultado), { expirationTtl: DIEZ_MINUTOS });
    return pagina('Listo', `Conectado como ${user.name || 'tu canal'}. Ya podés volver a Streamer Hub.`);
}

async function resultadoPair(pair: string, env: Env): Promise<Response> {
    if (!PAIR_RE.test(pair)) return Response.json({ ok: false } satisfies RespuestaPair, { status: 400 });
    const resultado = await env.RELAY_KV.get<RespuestaPair>(`pair:${pair}`, 'json');
    if (!resultado) return Response.json({ ok: false, pending: true } satisfies RespuestaPair);
    await env.RELAY_KV.delete(`pair:${pair}`); // la sesión se entrega una sola vez
    return Response.json(resultado);
}

async function webhook(request: Request, env: Env): Promise<Response> {
    const body = await request.text();
    const h = request.headers;
    const msg = {
        messageId: h.get('Kick-Event-Message-Id'),
        timestamp: h.get('Kick-Event-Message-Timestamp'),
        signature: h.get('Kick-Event-Signature'),
        body,
    };
    if (!fechaVigente(msg.timestamp)) return new Response('viejo', { status: 400 });
    let valida = await verificarFirma(await claveDeKick(), msg);
    if (!valida) valida = await verificarFirma(await claveDeKick(true), msg); // por si Kick rotó la clave
    if (!valida) return new Response('firma inválida', { status: 401 });

    let data: unknown;
    try {
        data = JSON.parse(body);
    } catch {
        return new Response('json', { status: 400 });
    }
    const userId = canalDelPayload(data);
    if (userId === null) return new Response('sin canal', { status: 400 });
    await canal(env, userId).evento(msg.messageId ?? '', h.get('Kick-Event-Type') ?? '', data);
    return new Response('ok');
}

async function conSesion(request: Request, url: URL, env: Env): Promise<Response> {
    const session = url.pathname === '/ws' ? url.searchParams.get('session') : bearer(request);
    const sesion = await leerSesion(env.RELAY_KV, session);
    if (!sesion || !session) return new Response('sesión inválida', { status: 401 });
    const stub = canal(env, sesion.userId);

    if (url.pathname === '/ws') {
        await renovarSiHaceFalta(env.RELAY_KV, session, sesion);
        return stub.fetch(request);
    }
    if (url.pathname === '/kick') {
        let pedido: PedidoKick;
        try {
            pedido = await request.json();
        } catch {
            return Response.json({ ok: false, error: 'json' }, { status: 400 });
        }
        const { status, cuerpo } = await stub.pedirAKick(pedido);
        return Response.json(cuerpo, { status });
    }
    // POST /logout
    await borrarSesion(env.RELAY_KV, session);
    await stub.olvidar();
    return Response.json({ ok: true });
}

export default {
    async fetch(request, env): Promise<Response> {
        const url = new URL(request.url);
        const ruta = `${request.method} ${url.pathname}`;
        try {
            if (ruta === 'GET /login') return await login(url, env);
            if (ruta === 'GET /callback') return await callback(url, env);
            if (request.method === 'GET' && url.pathname.startsWith('/pair/')) {
                return await resultadoPair(url.pathname.slice('/pair/'.length), env);
            }
            if (ruta === 'POST /webhook') return await webhook(request, env);
            if (ruta === 'GET /health') return Response.json({ ok: true });
            if (ruta === 'GET /ws' || ruta === 'POST /kick' || ruta === 'POST /logout') {
                return await conSesion(request, url, env);
            }
            return new Response('no', { status: 404 });
        } catch (e) {
            const detalle = e instanceof Error ? e.message : String(e);
            return pagina('Algo falló', `El relay no pudo completar el pedido (${detalle}). Probá de nuevo.`, 500);
        }
    },
} satisfies ExportedHandler<Env>;

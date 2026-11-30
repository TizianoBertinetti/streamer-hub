// Relay oficial de Kick para Streamer Hub. Rutas y contrato: specs/002-contrato-app.md.
//
// Una sola app de Kick para todos: cada streamer inicia sesión con Kick desde Streamer Hub y el relay recibe
// por webhook los eventos de su canal y se los pasa a su app por WebSocket. La clave secreta de la app de Kick
// vive solo acá: Kick la pide para canjear y renovar los tokens.

import { PAIR_RE, VIDA_TICKET_S, type PedidoKick, type RespuestaPair, type TicketWs } from '@relay-oficial/shared';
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
import { borrarSesion, crearTicket, guardarSesion, leerSesion, renovarSiHaceFalta, usarTicket } from './sesiones';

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

interface EstadoLogin {
    verifier: string;
    pair: string;
    vuelta?: 'app' | 'panel';
}

async function login(url: URL, env: Env): Promise<Response> {
    const pair = url.searchParams.get('pair') ?? '';
    if (!PAIR_RE.test(pair)) return pagina('Falta el código', 'Abrí el login desde Streamer Hub.', 400);
    if (!env.KICK_CLIENT_ID || !env.KICK_CLIENT_SECRET) {
        return pagina('El relay no está configurado', 'Faltan las claves de la app de Kick.', 503);
    }
    // Solo se vuelve al panel si el relay lo tiene configurado: nunca a una URL que venga en el pedido
    const vuelta = url.searchParams.get('vuelta') === 'panel' && env.PANEL_URL ? 'panel' : 'app';
    const { verifier, challenge } = await pkce();
    const state = tokenAlAzar(24);
    const guardado: EstadoLogin = { verifier, pair, vuelta };
    await env.RELAY_KV.put(`state:${state}`, JSON.stringify(guardado), { expirationTtl: DIEZ_MINUTOS });
    return Response.redirect(
        urlDeAutorizacion({ clientId: env.KICK_CLIENT_ID, redirectUri: `${env.PUBLIC_URL}/callback`, state, challenge }),
        302,
    );
}

async function callback(url: URL, env: Env): Promise<Response> {
    const state = url.searchParams.get('state') ?? '';
    const guardado = await env.RELAY_KV.get<EstadoLogin>(`state:${state}`, 'json');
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
    if (guardado.vuelta === 'panel') {
        return Response.redirect(`${env.PANEL_URL}/entrar?pair=${encodeURIComponent(guardado.pair)}`, 302);
    }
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

const sinSesion = (): Response => new Response('sesión inválida', { status: 401 });

async function webSocket(request: Request, url: URL, env: Env): Promise<Response> {
    // El panel entra con un ticket de un solo uso; la app, con su sesión (specs/004)
    const ticket = url.searchParams.get('ticket');
    if (ticket !== null) {
        const userId = await usarTicket(env.RELAY_KV, ticket);
        return userId === null ? sinSesion() : canal(env, userId).fetch(request);
    }
    const session = url.searchParams.get('session');
    const sesion = await leerSesion(env.RELAY_KV, session);
    if (!sesion || !session) return sinSesion();
    await renovarSiHaceFalta(env.RELAY_KV, session, sesion);
    return canal(env, sesion.userId).fetch(request);
}

async function conSesion(request: Request, ruta: string, env: Env): Promise<Response> {
    const session = bearer(request);
    const sesion = await leerSesion(env.RELAY_KV, session);
    if (!sesion) return sinSesion();
    const stub = canal(env, sesion.userId);

    switch (ruta) {
        case 'POST /kick': {
            let pedido: PedidoKick;
            try {
                pedido = await request.json();
            } catch {
                return Response.json({ ok: false, error: 'json' }, { status: 400 });
            }
            const { status, cuerpo } = await stub.pedirAKick(pedido);
            return Response.json(cuerpo, { status });
        }
        case 'POST /logout':
            // La app cierra sesión: se olvida el canal entero (contrato de la spec 002)
            await borrarSesion(env.RELAY_KV, session);
            await stub.olvidar();
            return Response.json({ ok: true });
        case 'GET /api/estado':
            return Response.json(await stub.estado());
        case 'POST /api/ticket': {
            const ticket = await crearTicket(env.RELAY_KV, sesion.userId);
            return Response.json({ ticket, vence: Date.now() + VIDA_TICKET_S * 1000 } satisfies TicketWs);
        }
        case 'GET /api/streams':
            return Response.json(await stub.streams());
        case 'POST /api/ia/clave': {
            const cuerpo = await leerJson<{ clave?: unknown }>(request);
            if (typeof cuerpo?.clave !== 'string') return Response.json({ ok: false, error: 'falta la clave' }, { status: 400 });
            const r = await stub.guardarClave(cuerpo.clave);
            return Response.json(r, { status: r.ok ? 200 : 400 });
        }
        case 'DELETE /api/ia/clave':
            await stub.borrarClave();
            return Response.json({ ok: true });
        case 'POST /api/ia': {
            const cuerpo = await leerJson<{ activo?: unknown }>(request);
            if (typeof cuerpo?.activo !== 'boolean') return Response.json({ ok: false }, { status: 400 });
            const ok = await stub.activarIA(cuerpo.activo);
            return Response.json({ ok }, { status: ok ? 200 : 409 });
        }
        case 'POST /api/salir':
            // El panel cierra sesión: solo su sesión; la app sigue conectada
            await borrarSesion(env.RELAY_KV, session);
            return Response.json({ ok: true });
        default:
            return new Response('no', { status: 404 });
    }
}

const RUTAS_CON_SESION = new Set([
    'POST /kick',
    'POST /logout',
    'GET /api/estado',
    'POST /api/ticket',
    'POST /api/salir',
    'GET /api/streams',
    'POST /api/ia/clave',
    'DELETE /api/ia/clave',
    'POST /api/ia',
]);

async function leerJson<T>(request: Request): Promise<T | null> {
    try {
        return (await request.json()) as T;
    } catch {
        return null;
    }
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
            if (ruta === 'GET /ws') return await webSocket(request, url, env);
            if (RUTAS_CON_SESION.has(ruta)) return await conSesion(request, ruta, env);
            return new Response('no', { status: 404 });
        } catch (e) {
            const detalle = e instanceof Error ? e.message : String(e);
            return pagina('Algo falló', `El relay no pudo completar el pedido (${detalle}). Probá de nuevo.`, 500);
        }
    },
} satisfies ExportedHandler<Env>;

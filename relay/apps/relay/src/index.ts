// Relay oficial de Kick para Streamer Hub. Rutas y contrato: specs/002-contrato-app.md.
//
// Una sola app de Kick para todos: cada streamer inicia sesión con Kick desde Streamer Hub y el relay recibe
// por webhook los eventos de su canal y se los pasa a su app por WebSocket. La clave secreta de la app de Kick
// vive solo acá: Kick la pide para canjear y renovar los tokens.

import {
    CODIGO_RE,
    PAIR_RE,
    puertoDeVuelta,
    VIDA_TICKET_S,
    type PedidoKick,
    type RespuestaPair,
    type TicketWs,
} from '@relay-oficial/shared';
import type { Canal } from './canal';
import { pagina } from './html';
import {
    canalDelPayload,
    canjearCodigo,
    claveDeKick,
    fechaVigente,
    pkce,
    sha256,
    suscribir,
    tokenAlAzar,
    urlDeAutorizacion,
    usuarioActual,
    verificarFirma,
} from './kick';
import { borrarSesion, canalDelTicket, crearTicket, guardarSesion, leerSesion, renovarSiHaceFalta } from './sesiones';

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
    /** Adónde vuelve el navegador con el código (specs/006). */
    vuelta: { panel: true } | { puerto: number };
}

/** Lo que espera a que lo retiren con `X` y `C`. Del código se guarda solo el hash. */
interface PairPendiente {
    resultado: RespuestaPair;
    codigo: string;
}

async function login(request: Request, url: URL, env: Env): Promise<Response> {
    // Cloudflare siempre manda la IP; sin ella (tests, local) no hay a quién limitar
    const ip = request.headers.get('CF-Connecting-IP');
    if (ip && !(await env.LIMITE_LOGIN.limit({ key: ip })).success) {
        return pagina('Demasiados intentos', 'Esperá un minuto y probá de nuevo.', 429);
    }
    const pair = url.searchParams.get('pair') ?? '';
    if (!PAIR_RE.test(pair)) return pagina('Falta el código', 'Abrí el login desde Streamer Hub.', 400);
    if (!env.KICK_CLIENT_ID || !env.KICK_CLIENT_SECRET) {
        return pagina('El relay no está configurado', 'Faltan las claves de la app de Kick.', 503);
    }
    // Nunca se vuelve a una URL que venga en el pedido: el panel configurado, o un puerto de 127.0.0.1
    const puerto = puertoDeVuelta(url.searchParams.get('puerto'));
    let vuelta: EstadoLogin['vuelta'];
    if (url.searchParams.get('vuelta') === 'panel' && env.PANEL_URL) vuelta = { panel: true };
    else if (puerto !== null) vuelta = { puerto };
    else return pagina('Actualizá Streamer Hub', 'Esta versión usa un login que ya no se acepta.', 400);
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
    // Sin `vuelta` válida es un login empezado antes de la spec 006
    if (!guardado || typeof guardado.vuelta !== 'object') return pagina('Se venció el login', 'Volvé a tocar «Conectar con Kick» en Streamer Hub.', 400);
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
    const stubDelCanal = canal(env, user.id);
    await stubDelCanal.preparar(tokens, user, suscripciones);

    const session = tokenAlAzar(32);
    await guardarSesion(env.RELAY_KV, session, user.id, await stubDelCanal.generacion());
    const resultado: RespuestaPair = { ok: true, session, user };
    // La sesión se retira con X y C. C viaja solo en esta redirección, al navegador que autorizó (specs/006)
    const codigo = tokenAlAzar(32);
    const pendiente: PairPendiente = { resultado, codigo: await sha256(codigo) };
    await env.RELAY_KV.put(`pair:${guardado.pair}`, JSON.stringify(pendiente), { expirationTtl: DIEZ_MINUTOS });
    const pair = encodeURIComponent(guardado.pair);
    return Response.redirect(
        'panel' in guardado.vuelta
            ? `${env.PANEL_URL}/entrar?pair=${pair}&code=${codigo}`
            : `http://127.0.0.1:${guardado.vuelta.puerto}/?state=${pair}&code=${codigo}`,
        302,
    );
}

async function resultadoPair(pair: string, codigo: string, env: Env): Promise<Response> {
    if (!PAIR_RE.test(pair)) return Response.json({ ok: false } satisfies RespuestaPair, { status: 400 });
    const pendiente = await env.RELAY_KV.get<PairPendiente>(`pair:${pair}`, 'json');
    // Un código equivocado no borra nada ni revela que hay un login esperando
    if (!pendiente || !CODIGO_RE.test(codigo) || (await sha256(codigo)) !== pendiente.codigo) {
        return Response.json({ ok: false, pending: true } satisfies RespuestaPair);
    }
    await env.RELAY_KV.delete(`pair:${pair}`); // la sesión se entrega una sola vez
    return Response.json(pendiente.resultado);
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

/** La sesión, solo si el canal no se desconectó después de crearla. */
async function sesionVigente(env: Env, session: string | null) {
    const sesion = await leerSesion(env.RELAY_KV, session);
    if (!sesion) return null;
    return (sesion.generacion ?? 0) === (await canal(env, sesion.userId).generacion()) ? sesion : null;
}

async function webSocket(request: Request, url: URL, env: Env): Promise<Response> {
    // El panel entra con un ticket de un solo uso; la app, con su sesión (specs/004)
    const ticket = url.searchParams.get('ticket');
    if (ticket !== null) {
        const dato = await canalDelTicket(env.RELAY_KV, ticket);
        if (!dato) return sinSesion();
        const stub = canal(env, dato.userId);
        return (await stub.consumirTicket(dato.hash)) ? stub.fetch(request) : sinSesion();
    }
    const session = url.searchParams.get('session');
    const sesion = await sesionVigente(env, session);
    if (!sesion || !session) return sinSesion();
    await renovarSiHaceFalta(env.RELAY_KV, session, sesion);
    return canal(env, sesion.userId).fetch(request);
}

async function conSesion(request: Request, ruta: string, env: Env): Promise<Response> {
    const session = bearer(request);
    const sesion = await sesionVigente(env, session);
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
            await stub.anotarTicket(await sha256(ticket), Date.now() + VIDA_TICKET_S * 1000);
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
            if (ruta === 'GET /login') return await login(request, url, env);
            if (ruta === 'GET /callback') return await callback(url, env);
            if (request.method === 'GET' && url.pathname.startsWith('/pair/')) {
                return await resultadoPair(url.pathname.slice('/pair/'.length), url.searchParams.get('code') ?? '', env);
            }
            if (ruta === 'POST /webhook') return await webhook(request, env);
            if (ruta === 'GET /health') return Response.json({ ok: true });
            if (ruta === 'GET /ws') return await webSocket(request, url, env);
            if (RUTAS_CON_SESION.has(ruta)) return await conSesion(request, ruta, env);
            return new Response('no', { status: 404 });
        } catch (e) {
            // El detalle va solo a los logs: puede traer datos internos (specs/007)
            const detalle = e instanceof Error ? e.message : String(e);
            console.error(JSON.stringify({ mensaje: 'pedido fallido', ruta, detalle }));
            return pagina('Algo falló', 'El relay no pudo completar el pedido. Probá de nuevo.', 500);
        }
    },
} satisfies ExportedHandler<Env>;

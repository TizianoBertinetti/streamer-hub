// Login, pair, /kick y /logout contra un Kick falso
import { runInDurableObject } from 'cloudflare:test';
import { env } from 'cloudflare:workers';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Canal } from '../src/canal';
import { claveSesion, VIDA_SESION_S } from '../src/sesiones';
import { codigoDe, iniciarSesion, instalarKickFalso, relay } from './ayudantes';

afterEach(() => {
    vi.restoreAllMocks();
});

async function stateDelLogin(pair: string): Promise<string> {
    const login = await relay(`/login?pair=${pair}&puerto=50000`, { redirect: 'manual' });
    return new URL(login.headers.get('Location') ?? '').searchParams.get('state') ?? '';
}

describe('login → callback → pair', () => {
    it('la app recibe su sesión una sola vez', async () => {
        const kick = await instalarKickFalso();
        const pair = 'abcdefghijklmnop1234';
        const login = await relay(`/login?pair=${pair}&puerto=50123`, { redirect: 'manual' });
        expect(login.status).toBe(302);
        const destino = new URL(login.headers.get('Location') ?? '');
        expect(destino.origin).toBe('https://id.kick.com');
        expect(destino.searchParams.get('redirect_uri')).toBe('https://relay.test/callback');
        const state = destino.searchParams.get('state') ?? '';

        expect(await (await relay(`/pair/${pair}`)).json()).toEqual({ ok: false, pending: true });

        const cb = await relay(`/callback?code=CODE&state=${state}`, { redirect: 'manual' });
        expect(cb.status).toBe(302);
        const vuelta = new URL(cb.headers.get('Location') ?? '');
        expect(vuelta.origin).toBe('http://127.0.0.1:50123');
        expect(vuelta.searchParams.get('state')).toBe(pair);
        const token = kick.pedidos.find((p) => p.url.endsWith('/oauth/token'));
        expect(token?.body).toContain('client_secret=secreto');
        expect(token?.body).toContain('code_verifier=');
        expect(kick.pedidos.some((p) => p.method === 'POST' && p.url.endsWith('/events/subscriptions'))).toBe(true);

        const primero: { ok: boolean; session: string; user: unknown } = await (
            await relay(`/pair/${pair}?code=${codigoDe(cb)}`)
        ).json();
        expect(primero.ok).toBe(true);
        expect(primero.session.length).toBeGreaterThan(30);
        expect(primero.user).toEqual({ id: 77, name: 'uplifto' });
        expect(await (await relay(`/pair/${pair}?code=${codigoDe(cb)}`)).json()).toEqual({ ok: false, pending: true });

        // El mismo state no sirve dos veces
        expect((await relay(`/callback?code=CODE&state=${state}`)).status).toBe(400);
    });

    it('006: saber X no alcanza, y un código equivocado no entrega ni borra', async () => {
        await instalarKickFalso();
        const pair = 'del-atacante-1234567890';
        const state = await stateDelLogin(pair);
        const cb = await relay(`/callback?code=CODE&state=${state}`, { redirect: 'manual' });
        for (const consulta of ['', '?code=', '?code=corto', `?code=${'a'.repeat(43)}`]) {
            const r = await relay(`/pair/${pair}${consulta}`);
            expect(await r.json()).toEqual({ ok: false, pending: true });
        }
        const bien = (await (await relay(`/pair/${pair}?code=${codigoDe(cb)}`)).json()) as { ok: boolean };
        expect(bien.ok).toBe(true);
    });

    it.each(['', '&puerto=80', '&puerto=65536', '&puerto=abc', '&puerto=5000.5', '&puerto=127.0.0.1:5000'])(
        '006: sin un puerto válido no empieza el login (%s)',
        async (extra) => {
            const r = await relay(`/login?pair=abcdefghijklmnop1234${extra}`, { redirect: 'manual' });
            expect(r.status).toBe(400);
            expect(await r.text()).toContain('Actualizá Streamer Hub');
        },
    );

    it('rechaza un pair inválido en /login y en /pair', async () => {
        expect((await relay('/login?pair=corto')).status).toBe(400);
        const r = await relay('/pair/corto');
        expect(r.status).toBe(400);
        expect(await r.json()).toEqual({ ok: false });
    });

    it('si el usuario cancela el permiso en Kick, no hay sesión', async () => {
        await instalarKickFalso();
        const pair = 'cancelado-1234567890';
        const state = await stateDelLogin(pair);
        expect((await relay(`/callback?error=access_denied&state=${state}`)).status).toBe(400);
        expect(await (await relay(`/pair/${pair}`)).json()).toEqual({ ok: false, pending: true });
    });

    it('A5: la sesión se guarda con vencimiento', async () => {
        await instalarKickFalso();
        const { session } = await iniciarSesion();
        const { keys } = await env.RELAY_KV.list({ prefix: await claveSesion(session) });
        expect(keys).toHaveLength(1);
        const esperado = Date.now() / 1000 + VIDA_SESION_S;
        expect(Math.abs((keys[0]?.expiration ?? 0) - esperado)).toBeLessThan(60);
    });
});

describe('POST /kick', () => {
    it('con sesión escribe en el chat, siempre en el canal propio', async () => {
        const kick = await instalarKickFalso();
        const { session } = await iniciarSesion();
        const r = await relay('/kick', {
            method: 'POST',
            headers: { Authorization: `Bearer ${session}` },
            body: JSON.stringify({
                method: 'POST',
                path: '/public/v1/chat',
                body: { content: 'hola', type: 'user', broadcaster_user_id: 999 },
            }),
        });
        expect(r.status).toBe(200);
        expect(await r.json()).toEqual({ ok: true, data: { is_sent: true, message_id: 'msg-1' } });
        const chat = kick.pedidos.find((p) => p.url.endsWith('/public/v1/chat'));
        expect(JSON.parse(chat?.body ?? '{}')).toMatchObject({ content: 'hola', broadcaster_user_id: 77 });
    });

    it('los tokens de Kick quedan cifrados, y los guardados antes sin cifrar siguen sirviendo', async () => {
        const kick = await instalarKickFalso();
        const { session } = await iniciarSesion();
        const ns = env.CANAL as DurableObjectNamespace<Canal>;
        const canal = ns.get(ns.idFromName('77'));
        const guardado = () => runInDurableObject(canal, (_o, state) => state.storage.get<object>('tokens'));
        const escribir = () =>
            relay('/kick', {
                method: 'POST',
                headers: { Authorization: `Bearer ${session}` },
                body: JSON.stringify({ method: 'POST', path: '/public/v1/chat', body: { content: 'hola', type: 'user' } }),
            });
        expect(Object.keys((await guardado()) ?? {}).sort()).toEqual(['datos', 'iv']);
        expect((await escribir()).status).toBe(200);

        // Un login viejo, vencido: se renueva con su refresh y queda cifrado
        await runInDurableObject(canal, (_o, state) =>
            state.storage.put('tokens', { access: 'viejo', refresh: 'ref-viejo', expiresAt: 0 }),
        );
        expect((await escribir()).status).toBe(200);
        expect(kick.pedidos.filter((p) => p.url.endsWith('/oauth/token')).at(-1)?.body).toContain('ref-viejo');
        expect(Object.keys((await guardado()) ?? {}).sort()).toEqual(['datos', 'iv']);
    });

    it('dos pedidos juntos con el token vencido lo renuevan una sola vez', async () => {
        const kick = await instalarKickFalso();
        const { session } = await iniciarSesion();
        const ns = env.CANAL as DurableObjectNamespace<Canal>;
        await runInDurableObject(ns.get(ns.idFromName('77')), (_o, state) =>
            state.storage.put('tokens', { access: 'viejo', refresh: 'ref-viejo', expiresAt: 0 }),
        );
        const escribir = () =>
            relay('/kick', {
                method: 'POST',
                headers: { Authorization: `Bearer ${session}` },
                body: JSON.stringify({ method: 'POST', path: '/public/v1/chat', body: { content: 'hola', type: 'user' } }),
            });
        const respuestas = await Promise.all([escribir(), escribir()]);
        expect(respuestas.map((r) => r.status)).toEqual([200, 200]);
        expect(kick.pedidos.filter((p) => p.url.endsWith('/oauth/token') && p.body.includes('ref-viejo'))).toHaveLength(1);
    });

    it('rechaza lo que no está en la lista', async () => {
        await instalarKickFalso();
        const { session } = await iniciarSesion();
        const r = await relay('/kick', {
            method: 'POST',
            headers: { Authorization: `Bearer ${session}` },
            body: JSON.stringify({ method: 'GET', path: '/public/v1/channels' }),
        });
        expect(r.status).toBe(403);
        expect(await r.json()).toEqual({ ok: false, error: 'pedido no permitido' });
    });

    it('si Kick falla responde 502', async () => {
        await instalarKickFalso();
        const { session } = await iniciarSesion();
        const r = await relay('/kick', {
            method: 'POST',
            headers: { Authorization: `Bearer ${session}` },
            body: JSON.stringify({ method: 'DELETE', path: '/public/v1/chat/no-existe' }),
        });
        expect(r.status).toBe(502);
        expect(((await r.json()) as { ok: boolean }).ok).toBe(false);
    });

    it('sin sesión válida responde 401', async () => {
        const r = await relay('/kick', { method: 'POST', headers: { Authorization: 'Bearer otra' }, body: '{}' });
        expect(r.status).toBe(401);
    });
});

describe('POST /logout', () => {
    it('también deja sin efecto las otras sesiones del canal, aunque se reconecte', async () => {
        await instalarKickFalso();
        const app = await iniciarSesion();
        const panel = await iniciarSesion();
        const con = (session: string) => ({ headers: { Authorization: `Bearer ${session}` } });
        expect((await relay('/api/estado', con(panel.session))).status).toBe(200);
        await relay('/logout', { method: 'POST', ...con(app.session) });
        const nueva = await iniciarSesion();
        expect((await relay('/api/estado', con(panel.session))).status).toBe(401);
        expect((await relay('/api/estado', con(nueva.session))).status).toBe(200);
    });

    it('A3: da de baja las suscripciones en Kick y borra la sesión', async () => {
        const kick = await instalarKickFalso();
        const { session } = await iniciarSesion();
        const r = await relay('/logout', { method: 'POST', headers: { Authorization: `Bearer ${session}` } });
        expect(r.status).toBe(200);
        expect(await r.json()).toEqual({ ok: true });

        const baja = kick.pedidos.find((p) => p.method === 'DELETE' && p.url.includes('/events/subscriptions'));
        expect(new URL(baja?.url ?? 'https://x').searchParams.getAll('id')).toEqual(['sub-1', 'sub-2']);

        const otra = await relay('/logout', { method: 'POST', headers: { Authorization: `Bearer ${session}` } });
        expect(otra.status).toBe(401);
    });
});

describe('rutas', () => {
    it('/health responde ok y lo demás 404', async () => {
        expect(await (await relay('/health')).json()).toEqual({ ok: true });
        expect((await relay('/no-existe')).status).toBe(404);
    });
});

describe('007: endurecimiento', () => {
    it('limita /login por IP', async () => {
        await instalarKickFalso();
        const pedir = (ip: string) =>
            relay('/login?pair=abcdefghijklmnop1234&puerto=50000', {
                redirect: 'manual',
                headers: { 'CF-Connecting-IP': ip },
            });
        const estados: number[] = [];
        for (let i = 0; i < 12; i++) estados.push((await pedir('203.0.113.7')).status);
        expect(estados.slice(0, 10)).toEqual(Array(10).fill(302));
        expect(estados[11]).toBe(429);
        expect((await pedir('203.0.113.8')).status).toBe(302);
    });

    it('el error 500 no muestra el detalle interno', async () => {
        vi.spyOn(console, 'error').mockImplementation(() => {});
        vi.spyOn(globalThis, 'fetch').mockRejectedValue(new Error('detalle-interno'));
        const state = await stateDelLogin('falla-12345678901234');
        const r = await relay(`/callback?code=CODE&state=${state}`);
        expect(r.status).toBe(500);
        expect(await r.text()).not.toContain('detalle-interno');
    });
});

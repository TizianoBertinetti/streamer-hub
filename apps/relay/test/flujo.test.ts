// Login, pair, /kick y /logout contra un Kick falso (specs/002 y arreglos A1, A3 y A5)
import { env } from 'cloudflare:workers';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { claveSesion, VIDA_SESION_S } from '../src/sesiones';
import { iniciarSesion, instalarKickFalso, relay } from './ayudantes';

afterEach(() => {
    vi.restoreAllMocks();
});

async function stateDelLogin(pair: string): Promise<string> {
    const login = await relay(`/login?pair=${pair}`, { redirect: 'manual' });
    return new URL(login.headers.get('Location') ?? '').searchParams.get('state') ?? '';
}

describe('login → callback → pair', () => {
    it('la app recibe su sesión una sola vez', async () => {
        const kick = await instalarKickFalso();
        const pair = 'abcdefghijklmnop1234';
        const login = await relay(`/login?pair=${pair}`, { redirect: 'manual' });
        expect(login.status).toBe(302);
        const destino = new URL(login.headers.get('Location') ?? '');
        expect(destino.origin).toBe('https://id.kick.com');
        expect(destino.searchParams.get('redirect_uri')).toBe('https://relay.test/callback');
        const state = destino.searchParams.get('state') ?? '';

        expect(await (await relay(`/pair/${pair}`)).json()).toEqual({ ok: false, pending: true });

        const cb = await relay(`/callback?code=CODE&state=${state}`);
        expect(cb.status).toBe(200);
        const token = kick.pedidos.find((p) => p.url.endsWith('/oauth/token'));
        expect(token?.body).toContain('client_secret=secreto');
        expect(token?.body).toContain('code_verifier=');
        expect(kick.pedidos.some((p) => p.method === 'POST' && p.url.endsWith('/events/subscriptions'))).toBe(true);

        const primero: { ok: boolean; session: string; user: unknown } = await (await relay(`/pair/${pair}`)).json();
        expect(primero.ok).toBe(true);
        expect(primero.session.length).toBeGreaterThan(30);
        expect(primero.user).toEqual({ id: 77, name: 'uplifto' });
        expect(await (await relay(`/pair/${pair}`)).json()).toEqual({ ok: false, pending: true });

        // El mismo state no sirve dos veces
        expect((await relay(`/callback?code=CODE&state=${state}`)).status).toBe(400);
    });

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

    it('A1: el nombre del canal sale escapado en la página', async () => {
        await instalarKickFalso({ user_id: 78, name: '<script>alert(1)</script>' });
        const state = await stateDelLogin('escape-12345678901234');
        const html = await (await relay(`/callback?code=CODE&state=${state}`)).text();
        expect(html).not.toContain('<script>');
        expect(html).toContain('&lt;script&gt;');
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

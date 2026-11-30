// Rutas del relay para el panel web (specs/004)
import type { EstadoPanel, TicketWs } from '@relay-oficial/shared';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { olvidarClaveDeKick } from '../src/kick';
import { iniciarSesion, instalarKickFalso, relay, webhook, type KickFalso } from './ayudantes';

let ultimoId = 5000;
let userId: number;
let kick: KickFalso;

beforeEach(async () => {
    olvidarClaveDeKick();
    userId = ++ultimoId;
    kick = await instalarKickFalso({ user_id: userId, name: 'uplifto' });
});

afterEach(() => {
    vi.restoreAllMocks();
});

const conSesion = (session: string, init: RequestInit = {}): RequestInit => ({
    ...init,
    headers: { Authorization: `Bearer ${session}` },
});

async function loginDesdeElPanel(pair: string): Promise<Response> {
    const login = await relay(`/login?pair=${pair}&vuelta=panel`, { redirect: 'manual' });
    const state = new URL(login.headers.get('Location') ?? '').searchParams.get('state') ?? '';
    return relay(`/callback?code=CODE&state=${state}`, { redirect: 'manual' });
}

describe('login desde el panel', () => {
    it('con vuelta=panel, el callback redirige a PANEL_URL/entrar con el pair', async () => {
        const pair = `panel-${crypto.randomUUID()}`;
        const cb = await loginDesdeElPanel(pair);
        expect(cb.status).toBe(302);
        expect(cb.headers.get('Location')).toBe(`https://panel.test/entrar?pair=${pair}`);
        const r: { ok: boolean; session: string } = await (await relay(`/pair/${pair}`)).json();
        expect(r.ok).toBe(true);
    });

    it('sin vuelta=panel, el callback sigue mostrando la página para la app', async () => {
        const pair = `app-${crypto.randomUUID()}`;
        const login = await relay(`/login?pair=${pair}&vuelta=https://malo.test`, { redirect: 'manual' });
        const state = new URL(login.headers.get('Location') ?? '').searchParams.get('state') ?? '';
        const cb = await relay(`/callback?code=CODE&state=${state}`, { redirect: 'manual' });
        expect(cb.status).toBe(200);
        expect(cb.headers.get('Location')).toBeNull();
    });

    it('un segundo login suma las suscripciones en lugar de pisarlas', async () => {
        const { session } = await iniciarSesion();
        await iniciarSesion();
        const estado: EstadoPanel = await (await relay('/api/estado', conSesion(session))).json();
        // El Kick falso devuelve los mismos dos ids: la unión no los duplica
        expect(estado.kick.suscripciones).toBe(2);
    });
});

describe('GET /api/estado', () => {
    it('muestra el canal, la conexión con Kick y el último evento', async () => {
        const { session } = await iniciarSesion();
        const antes: EstadoPanel = await (await relay('/api/estado', conSesion(session))).json();
        expect(antes).toEqual({
            user: { id: userId, name: 'uplifto' },
            kick: { conectado: true, suscripciones: 2 },
            ultimoEvento: null,
            ia: { clave: null, activo: false, resumenesHoy: 0 },
        });

        await webhook(kick, { broadcaster: { user_id: userId }, content: 'hola' });
        const despues: EstadoPanel = await (await relay('/api/estado', conSesion(session))).json();
        expect(despues.ultimoEvento).toBeGreaterThan(Date.now() - 5000);
    });

    it('sin sesión responde 401', async () => {
        expect((await relay('/api/estado', conSesion('inventada'))).status).toBe(401);
    });
});

describe('tickets del WebSocket', () => {
    it('un ticket abre el WebSocket una sola vez', async () => {
        const { session } = await iniciarSesion();
        const t: TicketWs = await (await relay('/api/ticket', conSesion(session, { method: 'POST' }))).json();
        expect(t.ticket.length).toBeGreaterThan(20);
        expect(t.vence).toBeGreaterThan(Date.now());

        const ws = await relay(`/ws?ticket=${t.ticket}`, { headers: { Upgrade: 'websocket' } });
        expect(ws.status).toBe(101);
        ws.webSocket?.accept();
        ws.webSocket?.close();

        const otra = await relay(`/ws?ticket=${t.ticket}`, { headers: { Upgrade: 'websocket' } });
        expect(otra.status).toBe(401);
    });

    it('un ticket inventado no abre nada', async () => {
        const r = await relay('/ws?ticket=inventado', { headers: { Upgrade: 'websocket' } });
        expect(r.status).toBe(401);
    });
});

describe('POST /api/salir', () => {
    it('borra solo la sesión del panel: la de la app sigue andando', async () => {
        const app = await iniciarSesion();
        const panel = await iniciarSesion();
        const r = await relay('/api/salir', conSesion(panel.session, { method: 'POST' }));
        expect(await r.json()).toEqual({ ok: true });

        expect((await relay('/api/estado', conSesion(panel.session))).status).toBe(401);
        const estadoApp: EstadoPanel = await (await relay('/api/estado', conSesion(app.session))).json();
        expect(estadoApp.kick.conectado).toBe(true);
        // Y no se dio de baja nada en Kick
        expect(kick.pedidos.some((p) => p.method === 'DELETE')).toBe(false);
    });
});

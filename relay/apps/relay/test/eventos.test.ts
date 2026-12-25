// Webhooks y WebSocket: lo que la app recibe
import { BUFFER_MAX, WS_SESION_CERRADA, type MensajeWs } from '@relay-oficial/shared';
import { env } from 'cloudflare:workers';
import { runInDurableObject } from 'cloudflare:test';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Canal } from '../src/canal';
import { olvidarClaveDeKick } from '../src/kick';
import { clavesRsa, iniciarSesion, instalarKickFalso, relay, webhook, type KickFalso } from './ayudantes';

// El almacenamiento de los Durable Objects dura todo el archivo: cada test usa un canal propio
let ultimoId = 1000;
let userId: number;
let CANAL: { broadcaster: { user_id: number } };
let kick: KickFalso;

beforeEach(async () => {
    olvidarClaveDeKick();
    userId = ++ultimoId;
    CANAL = { broadcaster: { user_id: userId } };
    kick = await instalarKickFalso({ user_id: userId, name: 'uplifto' });
});

afterEach(() => {
    vi.restoreAllMocks();
});

/** Abre el WebSocket de la app y junta lo que llega. */
async function abrirWs(session: string, since = 0) {
    const res = await relay(`/ws?session=${session}${since ? `&since=${since}` : ''}`, {
        headers: { Upgrade: 'websocket' },
    });
    expect(res.status).toBe(101);
    const ws = res.webSocket;
    if (!ws) throw new Error('sin WebSocket');
    const recibidos: string[] = [];
    let cierre: number | null = null;
    ws.addEventListener('message', (e) => {
        recibidos.push(String(e.data));
    });
    ws.addEventListener('close', (e) => {
        cierre = e.code;
    });
    ws.accept();
    const esperar = async (cuantos: number) => {
        await vi.waitFor(() => expect(recibidos.length).toBeGreaterThanOrEqual(cuantos), { timeout: 2000 });
        return recibidos.map((r) => (r === 'pong' ? r : (JSON.parse(r) as MensajeWs)));
    };
    return { ws, recibidos, esperar, cierre: () => cierre };
}

function cantidadEnBuffer(userId: number): Promise<number> {
    const ns = env.CANAL as DurableObjectNamespace<Canal>;
    return runInDurableObject(ns.get(ns.idFromName(String(userId))), (_obj, state) => {
        const fila = state.storage.sql.exec<{ n: number }>('SELECT COUNT(*) AS n FROM buffer').one();
        return fila.n;
    });
}

describe('POST /webhook', () => {
    it('solo pasan los firmados por Kick y frescos', async () => {
        await iniciarSesion();
        expect((await webhook(kick, CANAL)).status).toBe(200);
        expect((await webhook(kick, CANAL, { privada: (await clavesRsa()).privada })).status).toBe(401);
        expect((await webhook(kick, CANAL, { ts: '2020-01-01T00:00:00Z' })).status).toBe(400);
        expect((await webhook(kick, { sin: 'canal' })).status).toBe(400);
    });

    it('vuelve a pedir la clave pública si Kick la rotó', async () => {
        await iniciarSesion();
        expect((await webhook(kick, CANAL)).status).toBe(200);
        const nuevas = await clavesRsa();
        kick.pem = nuevas.pem;
        kick.privada = nuevas.privada;
        expect((await webhook(kick, CANAL)).status).toBe(200);
    });

    it('A2: un canal que nunca inició sesión no guarda nada', async () => {
        expect((await webhook(kick, { broadcaster: { user_id: 4242 } })).status).toBe(200);
        expect(await cantidadEnBuffer(4242)).toBe(0);
    });

    it('A4: un webhook repetido no se reenvía', async () => {
        const { session } = await iniciarSesion();
        const app = await abrirWs(session);
        await app.esperar(1); // relay.hello
        await webhook(kick, { ...CANAL, content: 'uno' }, { id: 'repetido-1' });
        await webhook(kick, { ...CANAL, content: 'uno' }, { id: 'repetido-1' });
        await webhook(kick, { ...CANAL, content: 'dos' }, { id: 'otro-2' });
        const mensajes = await app.esperar(3);
        expect(mensajes).toHaveLength(3);
        expect(await cantidadEnBuffer(userId)).toBe(2);
        app.ws.close();
    });

    it('el buffer guarda como máximo los últimos 50 eventos', async () => {
        await iniciarSesion();
        for (let i = 0; i < BUFFER_MAX + 5; i++) await webhook(kick, { ...CANAL, n: i });
        expect(await cantidadEnBuffer(userId)).toBe(BUFFER_MAX);
    });
});

describe('GET /ws', () => {
    it('sin sesión válida responde 401', async () => {
        const r = await relay('/ws?session=inventada', { headers: { Upgrade: 'websocket' } });
        expect(r.status).toBe(401);
    });

    it('primero relay.hello, después los eventos en vivo con type, data y at', async () => {
        const { session } = await iniciarSesion();
        const app = await abrirWs(session);
        await webhook(kick, { ...CANAL, content: 'hola' }, { tipo: 'chat.message.sent' });
        const [hola, evento] = await app.esperar(2);
        expect(hola).toEqual({ type: 'relay.hello', data: { user: { id: userId, name: 'uplifto' } } });
        expect(evento).toMatchObject({ type: 'chat.message.sent', data: { content: 'hola' } });
        expect(typeof (evento as { at: number }).at).toBe('number');
        app.ws.close();
    });

    it('al reconectar recibe lo que llegó después de since', async () => {
        const { session } = await iniciarSesion();
        await webhook(kick, { ...CANAL, content: 'antes' });
        const app1 = await abrirWs(session);
        const [, antes] = await app1.esperar(2);
        const since = (antes as { at: number }).at;
        app1.ws.close();

        await new Promise((r) => setTimeout(r, 5)); // que el próximo evento tenga otro milisegundo
        await webhook(kick, { ...CANAL, content: 'mientras' });
        const app2 = await abrirWs(session, since);
        const mensajes = await app2.esperar(2);
        await new Promise((r) => setTimeout(r, 50));
        expect(app2.recibidos).toHaveLength(2);
        expect(mensajes[1]).toMatchObject({ data: { content: 'mientras' } });
        app2.ws.close();
    });

    it('contesta pong al ping de la app', async () => {
        const { session } = await iniciarSesion();
        const app = await abrirWs(session);
        await app.esperar(1);
        app.ws.send('ping');
        const mensajes = await app.esperar(2);
        expect(mensajes[1]).toBe('pong');
        app.ws.close();
    });

    it('al cerrar sesión, el relay cierra el socket con 4001', async () => {
        const { session } = await iniciarSesion();
        const app = await abrirWs(session);
        await app.esperar(1);
        await relay('/logout', { method: 'POST', headers: { Authorization: `Bearer ${session}` } });
        await vi.waitFor(() => expect(app.cierre()).toBe(WS_SESION_CERRADA), { timeout: 2000 });
    });
});

describe('aislamiento', () => {
    it('lo que pasa en un canal no le llega a otro', async () => {
        const uno = await abrirWs((await iniciarSesion()).session);
        kick.usuario = { user_id: ++ultimoId, name: 'otro' };
        const otro = await abrirWs((await iniciarSesion()).session);
        await webhook(kick, { ...CANAL, content: 'solo para uno' });
        expect((await uno.esperar(2))[1]).toMatchObject({ data: { content: 'solo para uno' } });
        await new Promise((r) => setTimeout(r, 50));
        expect(await otro.esperar(1)).toMatchObject([{ type: 'relay.hello', data: { user: { id: ultimoId } } }]);
        uno.ws.close();
        otro.ws.close();
    });
});

describe('007: la clave pública no se pide en cada firma inválida', () => {
    it('hace como mucho un pedido forzado por minuto', async () => {
        olvidarClaveDeKick();
        const kick = await instalarKickFalso();
        const otra = (await clavesRsa()).privada;
        for (let i = 0; i < 4; i++) {
            expect((await webhook(kick, { broadcaster: { user_id: 1 } }, { privada: otra })).status).toBe(401);
        }
        // El primero la pide y la fuerza una vez; los demás usan la guardada
        expect(kick.pedidos.filter((p) => p.url.endsWith('/public-key'))).toHaveLength(2);
    });
});

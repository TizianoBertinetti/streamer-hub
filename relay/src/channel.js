// Un Durable Object por canal de Kick: guarda el login del streamer y le reenvía sus eventos a la app
// (WebSocket con hibernación: si nadie habla, no consume).

import { allowedCall, api, refreshTokens } from './kick.js';

const SEEN_MAX = 500;      // ids de webhooks ya reenviados (Kick puede reintentar el mismo)
const BUFFER_MAX = 50;     // últimos eventos, para mandárselos a la app si se reconecta enseguida
const BUFFER_MS = 2 * 60 * 1000;

export class Channel {
    constructor(state, env) {
        this.state = state;
        this.env = env;
    }

    async fetch(request) {
        const url = new URL(request.url);
        switch (url.pathname) {
            case '/setup': return this.setup(await request.json());
            case '/event': return this.event(await request.json());
            case '/ws': return this.connect(request, url);
            case '/kick': return this.kick(await request.json());
            case '/forget': return this.forget();
            default: return new Response('no', { status: 404 });
        }
    }

    async setup({ tokens, user }) {
        await this.state.storage.put({ tokens, user });
        return Response.json({ ok: true });
    }

    async forget() {
        await this.state.storage.deleteAll();
        for (const ws of this.state.getWebSockets()) ws.close(4001, 'sesión cerrada');
        return Response.json({ ok: true });
    }

    async event({ id, type, data }) {
        const seen = (await this.state.storage.get('seen')) || [];
        if (seen.includes(id)) return Response.json({ ok: true, duplicate: true });
        seen.push(id);
        await this.state.storage.put('seen', seen.slice(-SEEN_MAX));
        const message = JSON.stringify({ type, data, at: Date.now() });
        const buffer = ((await this.state.storage.get('buffer')) || []).filter(m => Date.now() - m.at < BUFFER_MS);
        buffer.push({ at: Date.now(), message });
        await this.state.storage.put('buffer', buffer.slice(-BUFFER_MAX));
        for (const ws of this.state.getWebSockets()) {
            try { ws.send(message); } catch (e) { /* se cerró: Cloudflare la saca sola */ }
        }
        return Response.json({ ok: true });
    }

    async connect(request, url) {
        if (request.headers.get('Upgrade') !== 'websocket') return new Response('esperaba WebSocket', { status: 426 });
        const pair = new WebSocketPair();
        this.state.acceptWebSocket(pair[1]);
        const user = (await this.state.storage.get('user')) || {};
        pair[1].send(JSON.stringify({ type: 'relay.hello', data: { user } }));
        // Lo que llegó mientras la app estaba reconectando
        const since = Number(url.searchParams.get('since')) || 0;
        const buffer = (await this.state.storage.get('buffer')) || [];
        for (const m of buffer) if (m.at > since) pair[1].send(m.message);
        return new Response(null, { status: 101, webSocket: pair[0] });
    }

    async webSocketMessage(ws, message) {
        if (message === 'ping') ws.send('pong');
    }

    async tokens() {
        let tokens = await this.state.storage.get('tokens');
        if (!tokens) throw new Error('sin sesión de Kick');
        if (Date.now() > tokens.expiresAt - 60 * 1000) {
            tokens = await refreshTokens({
                refresh: tokens.refresh, clientId: this.env.KICK_CLIENT_ID, clientSecret: this.env.KICK_CLIENT_SECRET,
            });
            await this.state.storage.put('tokens', tokens);
        }
        return tokens;
    }

    // Escribir y moderar en el chat del streamer: solo lo de la lista (allowedCall) y siempre en SU canal
    async kick({ method, path, body }) {
        if (!allowedCall(method, path)) return Response.json({ ok: false, error: 'pedido no permitido' }, { status: 403 });
        const user = (await this.state.storage.get('user')) || {};
        const payload = body && typeof body === 'object' ? { ...body } : undefined;
        if (payload && 'broadcaster_user_id' in payload) payload.broadcaster_user_id = user.id;
        try {
            const tokens = await this.tokens();
            const res = await api(path, tokens.access, { method, body: payload });
            return Response.json({ ok: true, data: res && res.data });
        } catch (e) {
            return Response.json({ ok: false, error: e.message }, { status: 502 });
        }
    }
}

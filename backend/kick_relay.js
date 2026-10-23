// Cliente del relay oficial de Kick (relay/ en este repo): recibe por WebSocket los eventos del canal
// del streamer y los pasa a `onEvent(type, data)`. Reconecta solo, con espera creciente, y pide lo que
// pasó mientras estaba desconectado (el relay guarda los últimos dos minutos).
//
//   const relay = createKickRelay({ url, session, onEvent, onState });
//   relay.start(); ... relay.stop();

const WebSocket = require('ws');

const PING_MS = 25000;

function createKickRelay({ url, session, onEvent, onState = () => {}, onHello = () => {}, log = () => {}, WS = WebSocket,
                           setTimer = setTimeout, clearTimer = clearTimeout }) {
    let ws = null;
    let stopped = true;
    let retryMs = 2000;
    let retryTimer = null;
    let pingTimer = null;
    let lastEventAt = 0;

    function wsUrl() {
        const base = String(url).replace(/^http/, 'ws').replace(/\/+$/, '');
        const q = new URLSearchParams({ session });
        if (lastEventAt) q.set('since', String(lastEventAt));
        return `${base}/ws?${q}`;
    }

    function connect() {
        if (stopped) return;
        ws = new WS(wsUrl());
        ws.on('open', () => {
            retryMs = 2000;
            onState(true, '');
            pingTimer = setInterval(() => { try { ws.send('ping'); } catch (e) { /* se reconecta */ } }, PING_MS);
        });
        ws.on('message', (raw) => {
            const text = String(raw);
            if (text === 'pong') return;
            let msg;
            try { msg = JSON.parse(text); } catch (e) { return; }
            if (!msg || typeof msg.type !== 'string') return;
            if (msg.at) lastEventAt = Math.max(lastEventAt, Number(msg.at) || 0);
            if (msg.type === 'relay.hello') { onHello(msg.data || {}); return; }
            try { onEvent(msg.type, msg.data || {}); } catch (e) { log(`[Kick] No se pudo leer ${msg.type}: ${e.message}`); }
        });
        ws.on('close', (code) => {
            clearInterval(pingTimer);
            ws = null;
            if (stopped) return;
            if (code === 4001 || code === 1008) {
                // El relay cerró la sesión (se desconectó desde otro lado): no tiene sentido reintentar
                onState(false, 'La sesión de Kick se cerró: volvé a conectar en Chat → Panel.');
                return;
            }
            onState(false, `Sin conexión con el relay de Kick: reintenta en ${Math.round(retryMs / 1000)} s.`);
            retryTimer = setTimer(connect, retryMs);
            retryMs = Math.min(retryMs * 2, 60000);
        });
        ws.on('error', (err) => log(`[Kick] Relay: ${err.message}`));
        ws.on('unexpected-response', (_req, res) => {
            if (res.statusCode === 401) {
                stopped = true;
                onState(false, 'La sesión de Kick ya no vale: volvé a conectar en Chat → Panel.');
            }
        });
    }

    return {
        start() { if (!stopped) return; stopped = false; connect(); },
        stop() {
            stopped = true;
            clearTimer(retryTimer);
            clearInterval(pingTimer);
            if (ws) { try { ws.close(); } catch (e) { /* ya estaba cerrado */ } }
            ws = null;
        },
        get connected() { return !!ws && ws.readyState === 1; },
    };
}

module.exports = { createKickRelay };

const test = require('node:test');
const assert = require('node:assert');
const { WebSocketServer } = require('ws');
const { createKickRelay } = require('../kick_relay');

function server() {
    return new Promise((resolve) => {
        const wss = new WebSocketServer({ port: 0, host: '127.0.0.1' }, () => resolve(wss));
    });
}

const until = async (cond, ms = 3000) => {
    const end = Date.now() + ms;
    while (Date.now() < end && !cond()) await new Promise(r => setTimeout(r, 20));
    return cond();
};

test('recibe los eventos del relay con su sesión y pide lo que se perdió al reconectar', async () => {
    const wss = await server();
    const urls = [];
    let socket = null;
    wss.on('connection', (ws, req) => {
        urls.push(req.url);
        socket = ws;
        ws.send(JSON.stringify({ type: 'relay.hello', data: {} }));
        ws.send(JSON.stringify({ type: 'chat.message.sent', data: { content: 'hola' }, at: 1234 }));
    });
    const events = [];
    const states = [];
    const relay = createKickRelay({
        url: `http://127.0.0.1:${wss.address().port}`, session: 'S3',
        onEvent: (type, data) => events.push([type, data]), onState: (ok, msg) => states.push([ok, msg]),
    });
    relay.start();
    try {
        assert.ok(await until(() => events.length === 1));
        assert.deepStrictEqual(events[0], ['chat.message.sent', { content: 'hola' }]);
        assert.ok(urls[0].includes('session=S3'));
        assert.deepStrictEqual(states[0], [true, '']);

        socket.close(1011, 'se cayó');            // un corte cualquiera: reconecta pidiendo desde el último
        assert.ok(await until(() => urls.length === 2, 6000));
        assert.ok(urls[1].includes('since=1234'));
    } finally {
        relay.stop();
        wss.close();
    }
});

test('si el relay cierra la sesión, no reintenta', async () => {
    const wss = await server();
    let connections = 0;
    wss.on('connection', (ws) => { connections += 1; ws.close(4001, 'sesión cerrada'); });
    const states = [];
    const relay = createKickRelay({ url: `http://127.0.0.1:${wss.address().port}`, session: 'S',
                                     onEvent: () => {}, onState: (ok, msg) => states.push([ok, msg]) });
    relay.start();
    try {
        assert.ok(await until(() => states.some(([ok]) => ok === false)));
        await new Promise(r => setTimeout(r, 2500));
        assert.strictEqual(connections, 1);
        assert.ok(states.at(-1)[1].includes('volvé a conectar'));
    } finally {
        relay.stop();
        wss.close();
    }
});

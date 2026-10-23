const test = require('node:test');
const assert = require('node:assert');
const { formatUnknown, createKickEvents } = require('../kick_events');

test('formatUnknown recorta payloads a un máximo de 200 caracteres (C-19)', () => {
    const longData = { text: 'x'.repeat(300) };
    const logLine = formatUnknown('App\\Events\\StrangeEvent', longData);

    assert.ok(logLine.startsWith('[Kick] Evento sin manejar: App\\Events\\StrangeEvent '));
    const payloadPart = logLine.replace('[Kick] Evento sin manejar: App\\Events\\StrangeEvent ', '');
    assert.strictEqual(payloadPart.length, 200);
});

test('formatUnknown maneja objetos chicos y strings', () => {
    const objLog = formatUnknown('App\\Events\\Small', { foo: 'bar' });
    assert.strictEqual(objLog, '[Kick] Evento sin manejar: App\\Events\\Small {"foo":"bar"}');

    const strLog = formatUnknown('App\\Events\\SmallStr', 'raw string payload');
    assert.strictEqual(strLog, '[Kick] Evento sin manejar: App\\Events\\SmallStr raw string payload');
});

test('formatUnknown funciona desde la instancia de createKickEvents', () => {
    const kick = createKickEvents();
    const line = kick.formatUnknown('App\\Events\\Custom', { ok: true });
    assert.strictEqual(line, '[Kick] Evento sin manejar: App\\Events\\Custom {"ok":true}');
});

test('formatUnknown maneja payloads vacíos o nulos', () => {
    const nullLog = formatUnknown('App\\Events\\None', null);
    assert.strictEqual(nullLog, '[Kick] Evento sin manejar: App\\Events\\None null');

    const undefLog = formatUnknown('App\\Events\\Empty', undefined);
    assert.strictEqual(undefLog, '[Kick] Evento sin manejar: App\\Events\\Empty');
});

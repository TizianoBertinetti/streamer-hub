const test = require('node:test');
const assert = require('node:assert');
const { sanitizeConfigUpdate } = require('../config_schema');

test('acepta los datos de conexión y descarta el resto', () => {
    const r = sanitizeConfigUpdate({
        kickUsername: ' uplifto ', youtubeId: 'UC123', ports: { multichat: 80 }, port: 1, chatFilters: {},
        __proto__: { polluted: true }, extra: 'x',
    });
    assert.deepStrictEqual(r, { ok: true, value: { kickUsername: 'uplifto', youtubeId: 'UC123' } });
});

test('rechaza tipos raros, textos largos y HTML', () => {
    assert.strictEqual(sanitizeConfigUpdate(null).ok, false);
    assert.strictEqual(sanitizeConfigUpdate([]).ok, false);
    assert.strictEqual(sanitizeConfigUpdate({ kickUsername: 5 }).ok, false);
    assert.strictEqual(sanitizeConfigUpdate({ kickUsername: { a: 1 } }).ok, false);
    assert.strictEqual(sanitizeConfigUpdate({ twitchUsername: 'a'.repeat(101) }).ok, false);
    assert.strictEqual(sanitizeConfigUpdate({ mentionKeyword: '<img src=x>' }).ok, false);
    assert.strictEqual(sanitizeConfigUpdate({ theme: 'twd\n' }).ok, true);   // se recorta
});

test('vacío borra el usuario de esa plataforma', () => {
    assert.deepStrictEqual(sanitizeConfigUpdate({ tiktokUsername: '' }).value, { tiktokUsername: '' });
});

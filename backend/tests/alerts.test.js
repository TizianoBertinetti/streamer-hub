const test = require('node:test');
const assert = require('node:assert');
const { parseAlertAmount, formatAlert, ALERT_TYPES } = require('../alerts');

test('parseAlertAmount respeta 0 cuando viene explícito (C-11)', () => {
    assert.strictEqual(parseAlertAmount(0), 0);
    assert.strictEqual(parseAlertAmount('0'), 0);
});

test('parseAlertAmount parsea números positivos', () => {
    assert.strictEqual(parseAlertAmount(5), 5);
    assert.strictEqual(parseAlertAmount('42'), 42);
    assert.strictEqual(parseAlertAmount(10.5), 10.5);
});

test('parseAlertAmount limita a mínimo 0 si vienen negativos', () => {
    assert.strictEqual(parseAlertAmount(-5), 0);
    assert.strictEqual(parseAlertAmount('-10'), 0);
});

test('parseAlertAmount usa 1 como valor por defecto cuando no se indica un número válido', () => {
    assert.strictEqual(parseAlertAmount(undefined), 1);
    assert.strictEqual(parseAlertAmount(null), 1);
    assert.strictEqual(parseAlertAmount(''), 1);
    assert.strictEqual(parseAlertAmount('invalido'), 1);
    assert.strictEqual(parseAlertAmount(NaN), 1);
    assert.strictEqual(parseAlertAmount(Infinity), 1);
});

test('formatAlert normaliza un evento con amount 0 respetando el 0', () => {
    const alert = formatAlert({
        type: 'raid',
        platform: 'twitch',
        username: 'streamer',
        amount: 0,
        title: '¡Raid de 0 espectadores!'
    });

    assert.strictEqual(alert.amount, 0);
    assert.strictEqual(alert.type, 'raid');
    assert.strictEqual(alert.platform, 'twitch');
    assert.strictEqual(alert.username, 'streamer');
    assert.strictEqual(alert.title, '¡Raid de 0 espectadores!');
});

test('formatAlert aplica valores por defecto y recorta campos largos', () => {
    const alert = formatAlert({
        type: 'tipo_desconocido',
        username: 'a'.repeat(100),
        title: 'b'.repeat(300),
        message: '  c'.repeat(200),
        amountText: 'd'.repeat(50),
        imageUrl: 'http://inseguro.com/img.png' // solo https es aceptado
    });

    assert.strictEqual(alert.type, 'other');
    assert.strictEqual(alert.amount, 1);
    assert.strictEqual(alert.username.length, 60);
    assert.strictEqual(alert.title.length, 200);
    assert.strictEqual(alert.message.length, 300);
    assert.strictEqual(alert.amountText.length, 30);
    assert.strictEqual(alert.imageUrl, '');
});

test('formatAlert acepta imageUrl con https', () => {
    const alert = formatAlert({
        imageUrl: 'https://cdn.example.com/emote.png'
    });
    assert.strictEqual(alert.imageUrl, 'https://cdn.example.com/emote.png');
});

const test = require('node:test');
const assert = require('node:assert');
const { createPendingGiftBombs } = require('../gift_bombs');

test('consume devuelve true mientras haya regalos pendientes de una bomba y false al agotarse', () => {
    const bombs = createPendingGiftBombs();
    bombs.add('streamerfan', 3);

    assert.strictEqual(bombs.count('streamerfan'), 3);
    assert.strictEqual(bombs.consume('streamerfan'), true);
    assert.strictEqual(bombs.count('streamerfan'), 2);
    assert.strictEqual(bombs.consume('streamerfan'), true);
    assert.strictEqual(bombs.count('streamerfan'), 1);
    assert.strictEqual(bombs.consume('streamerfan'), true);
    assert.strictEqual(bombs.count('streamerfan'), 0);
    assert.strictEqual(bombs.consume('streamerfan'), false);
    bombs.clear();
});

test('maneja los nombres sin distinguir mayúsculas de minúsculas', () => {
    const bombs = createPendingGiftBombs();
    bombs.add('JuanPerez', 2);

    assert.strictEqual(bombs.consume('juanperez'), true);
    assert.strictEqual(bombs.consume('JUANPEREZ'), true);
    assert.strictEqual(bombs.consume('JuanPerez'), false);
    bombs.clear();
});

test('acumula múltiples regalos masivos del mismo usuario', () => {
    const bombs = createPendingGiftBombs();
    bombs.add('donador', 2);
    bombs.add('donador', 3);

    assert.strictEqual(bombs.count('donador'), 5);
    for (let i = 0; i < 5; i++) {
        assert.strictEqual(bombs.consume('donador'), true);
    }
    assert.strictEqual(bombs.consume('donador'), false);
    bombs.clear();
});

test('vence y borra la entrada si no se completó pasado el tiempo límite', async () => {
    const bombs = createPendingGiftBombs({ timeoutMs: 30 });
    bombs.add('colgado', 5);

    assert.strictEqual(bombs.consume('colgado'), true);
    assert.strictEqual(bombs.count('colgado'), 4);

    // Esperar a que venza el tiempo límite
    await new Promise((resolve) => setTimeout(resolve, 50));

    // La entrada ya venció y fue eliminada
    assert.strictEqual(bombs.count('colgado'), 0);
    assert.strictEqual(bombs.consume('colgado'), false);
    bombs.clear();
});

test('al completarse antes del vencimiento limpia el estado', () => {
    const bombs = createPendingGiftBombs();
    bombs.add('rapido', 1);

    assert.strictEqual(bombs.consume('rapido'), true);
    assert.strictEqual(bombs.count('rapido'), 0);
    assert.strictEqual(bombs.consume('rapido'), false);
    bombs.clear();
});

test('ignora usuarios vacíos o inexistentes', () => {
    const bombs = createPendingGiftBombs();
    bombs.add('', 5);
    bombs.add(null, 5);

    assert.strictEqual(bombs.count(''), 0);
    assert.strictEqual(bombs.consume(''), false);
    assert.strictEqual(bombs.consume('desconocido'), false);
    bombs.clear();
});

const test = require('node:test');
const assert = require('node:assert');
const { isAllowedOrigin, isAllowedHost, tokenMatches } = require('../origin');

const ports = [3000, 3001, 3002];

test('la app de escritorio (sin Origin) puede conectarse', () => {
    assert.strictEqual(isAllowedOrigin(undefined, ports), true);
    assert.strictEqual(isAllowedOrigin('', ports), true);
});

test('los overlays y el panel servidos por la app pueden conectarse', () => {
    assert.strictEqual(isAllowedOrigin('http://127.0.0.1:3000', ports), true);
    assert.strictEqual(isAllowedOrigin('http://localhost:3002', ports), true);
});

test('una página de internet no puede conectarse', () => {
    assert.strictEqual(isAllowedOrigin('https://sitio-malo.com', ports), false);
    assert.strictEqual(isAllowedOrigin('http://evil.127.0.0.1.nip.io:3000', ports), false);
    assert.strictEqual(isAllowedOrigin('null', ports), false);
});

test('otro programa local en otro puerto no puede conectarse', () => {
    assert.strictEqual(isAllowedOrigin('http://127.0.0.1:8080', ports), false);
    assert.strictEqual(isAllowedOrigin('https://127.0.0.1:3000', ports), false);
});


test('solo se aceptan pedidos dirigidos a 127.0.0.1 o localhost en un puerto propio (DNS rebinding)', () => {
    assert.strictEqual(isAllowedHost('127.0.0.1:3000', ports), true);
    assert.strictEqual(isAllowedHost('localhost:3002', ports), true);
    assert.strictEqual(isAllowedHost('rebind.example:3000', ports), false);
    assert.strictEqual(isAllowedHost('127.0.0.1.nip.io:3000', ports), false);
    assert.strictEqual(isAllowedHost('127.0.0.1:8080', ports), false);
    assert.strictEqual(isAllowedHost('127.0.0.1', ports), false);
    assert.strictEqual(isAllowedHost(undefined, ports), false);
    assert.strictEqual(isAllowedHost('', ports), false);
});

test('el token de sesión tiene que coincidir exacto', () => {
    assert.strictEqual(tokenMatches('abc123', 'abc123'), true);
    assert.strictEqual(tokenMatches('abc124', 'abc123'), false);
    assert.strictEqual(tokenMatches('abc', 'abc123'), false);
    assert.strictEqual(tokenMatches(undefined, 'abc123'), false);
    assert.strictEqual(tokenMatches({}, 'abc123'), false);
    assert.strictEqual(tokenMatches('', ''), false);
});

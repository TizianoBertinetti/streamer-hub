import test from 'node:test';
import assert from 'node:assert/strict';

import {
    authorizeUrl, base64url, broadcasterOf, freshTimestamp, importPublicKey, pkce, sha256, verifySignature,
} from '../src/kick.js';
import worker, { webhook } from '../src/index.js';
import { allowedCall } from '../src/kick.js';

// --- Ayudantes: un KV y un Durable Object falsos, y un Kick falso ---
function memoryKV() {
    const m = new Map();
    return {
        m,
        async get(k, type) { const v = m.get(k); return v === undefined ? null : (type === 'json' ? JSON.parse(v) : v); },
        async put(k, v) { m.set(k, v); },
        async delete(k) { m.delete(k); },
    };
}

function fakeChannels() {
    const calls = [];
    return {
        calls,
        idFromName: (name) => name,
        get: (id) => ({
            fetch: async (url, init = {}) => {
                const path = new URL(typeof url === 'string' ? url : url.url).pathname;
                calls.push({ id, path, body: init.body ? JSON.parse(init.body) : null });
                return Response.json({ ok: true });
            },
        }),
    };
}

async function rsaKeys() {
    const { publicKey, privateKey } = await crypto.subtle.generateKey(
        { name: 'RSASSA-PKCS1-v1_5', modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: 'SHA-256' },
        true, ['sign', 'verify']);
    const spki = Buffer.from(await crypto.subtle.exportKey('spki', publicKey)).toString('base64');
    const pem = `-----BEGIN PUBLIC KEY-----\n${spki.match(/.{1,64}/g).join('\n')}\n-----END PUBLIC KEY-----`;
    return { pem, privateKey };
}

async function sign(privateKey, id, ts, body) {
    const sig = await crypto.subtle.sign('RSASSA-PKCS1-v1_5', privateKey, new TextEncoder().encode(`${id}.${ts}.${body}`));
    return Buffer.from(sig).toString('base64');
}

function env() {
    return {
        RELAY_KV: memoryKV(), CHANNEL: fakeChannels(), PUBLIC_URL: 'https://relay.test',
        KICK_CLIENT_ID: 'cliente', KICK_CLIENT_SECRET: 'secreto',
    };
}

// --- Funciones puras ---
test('PKCE: el challenge es el SHA-256 del verifier en base64url', async () => {
    const { verifier, challenge } = await pkce();
    assert.equal(challenge, await sha256(verifier));
    assert.match(verifier, /^[A-Za-z0-9_-]{43,}$/);
});

test('la URL de autorización lleva lo que pide Kick', () => {
    const url = new URL(authorizeUrl({ clientId: 'c', redirectUri: 'https://r/cb', state: 's', challenge: 'x' }));
    assert.equal(url.origin + url.pathname, 'https://id.kick.com/oauth/authorize');
    assert.equal(url.searchParams.get('code_challenge_method'), 'S256');
    assert.ok(url.searchParams.get('scope').includes('events:subscribe'));
    assert.ok(!url.searchParams.has('client_secret'));          // la clave secreta nunca va al navegador
});

test('firma: válida, alterada o de otra clave', async () => {
    const { pem, privateKey } = await rsaKeys();
    const key = await importPublicKey(pem);
    const body = '{"a":1}';
    const signature = await sign(privateKey, 'm1', '2026-10-22T00:00:00Z', body);
    assert.equal(await verifySignature(key, { messageId: 'm1', timestamp: '2026-10-22T00:00:00Z', body, signature }), true);
    assert.equal(await verifySignature(key, { messageId: 'm1', timestamp: '2026-10-22T00:00:00Z', body: '{"a":2}', signature }), false);
    assert.equal(await verifySignature(key, { messageId: 'm1', timestamp: 'x', body, signature: '' }), false);
    const other = await importPublicKey((await rsaKeys()).pem);
    assert.equal(await verifySignature(other, { messageId: 'm1', timestamp: '2026-10-22T00:00:00Z', body, signature }), false);
});

test('fecha del webhook: se rechazan las viejas y las del futuro', () => {
    const now = Date.parse('2026-10-22T12:00:00Z');
    assert.equal(freshTimestamp('2026-10-22T11:55:00Z', now), true);
    assert.equal(freshTimestamp('2026-10-22T11:00:00Z', now), false);
    assert.equal(freshTimestamp('2026-10-22T13:00:00Z', now), false);
    assert.equal(freshTimestamp('cualquier cosa', now), false);
});

test('el canal sale de broadcaster.user_id', () => {
    assert.equal(broadcasterOf({ broadcaster: { user_id: 5 } }), 5);
    assert.equal(broadcasterOf({ broadcaster: { user_id: '5' } }), null);
    assert.equal(broadcasterOf({}), null);
    assert.equal(base64url(new Uint8Array([251, 255])), '-_8');
});

// --- Flujo completo con un Kick falso ---
test('login → callback → pair: la app recibe su sesión una sola vez', async () => {
    const e = env();
    const realFetch = globalThis.fetch;
    const kickCalls = [];
    globalThis.fetch = async (url, init = {}) => {
        kickCalls.push({ url: String(url), body: init.body ? String(init.body) : '' });
        if (String(url).endsWith('/oauth/token')) {
            return Response.json({ access_token: 'acc', refresh_token: 'ref', expires_in: 3600 });
        }
        if (String(url).endsWith('/public/v1/users')) return Response.json({ data: [{ user_id: 77, name: 'uplifto' }] });
        if (String(url).endsWith('/public/v1/events/subscriptions')) return Response.json({ data: [] });
        return new Response('no', { status: 404 });
    };
    try {
        const pair = 'abcdefghijklmnop1234';
        const login = await worker.fetch(new Request(`https://relay.test/login?pair=${pair}`), e);
        assert.equal(login.status, 302);
        const state = new URL(login.headers.get('Location')).searchParams.get('state');

        const cb = await worker.fetch(new Request(`https://relay.test/callback?code=CODE&state=${state}`), e);
        assert.equal(cb.status, 200);
        const tokenCall = kickCalls.find(c => c.url.endsWith('/oauth/token'));
        assert.ok(tokenCall.body.includes('client_secret=secreto') && tokenCall.body.includes('code_verifier='));
        assert.ok(kickCalls.some(c => c.url.endsWith('/events/subscriptions')));
        assert.deepEqual(e.CHANNEL.calls[0].body.user, { id: 77, name: 'uplifto' });

        const first = await (await worker.fetch(new Request(`https://relay.test/pair/${pair}`), e)).json();
        assert.equal(first.ok, true);
        assert.ok(first.session.length > 30);
        const again = await (await worker.fetch(new Request(`https://relay.test/pair/${pair}`), e)).json();
        assert.equal(again.ok, false);                                // ya se entregó

        // El mismo state no sirve dos veces
        const replay = await worker.fetch(new Request(`https://relay.test/callback?code=CODE&state=${state}`), e);
        assert.equal(replay.status, 400);

        // Con la sesión se puede chatear; sin ella, no
        const ok = await worker.fetch(new Request('https://relay.test/kick', {
            method: 'POST', headers: { Authorization: `Bearer ${first.session}` }, body: '{"content":"hola"}',
        }), e);
        assert.equal(ok.status, 200);
        const bad = await worker.fetch(new Request('https://relay.test/kick', {
            method: 'POST', headers: { Authorization: 'Bearer otra' }, body: '{}',
        }), e);
        assert.equal(bad.status, 401);
    } finally {
        globalThis.fetch = realFetch;
    }
});

test('webhook: solo pasan los firmados por Kick, y van al canal correcto', async () => {
    const e = env();
    const { pem, privateKey } = await rsaKeys();
    const realFetch = globalThis.fetch;
    globalThis.fetch = async () => Response.json({ data: { public_key: pem } });
    try {
        const body = JSON.stringify({ broadcaster: { user_id: 77 }, content: 'hola' });
        const ts = new Date().toISOString();
        const headers = {
            'Kick-Event-Message-Id': 'm1', 'Kick-Event-Message-Timestamp': ts,
            'Kick-Event-Type': 'chat.message.sent', 'Kick-Event-Signature': await sign(privateKey, 'm1', ts, body),
        };
        const ok = await webhook(new Request('https://relay.test/webhook', { method: 'POST', headers, body }), e);
        assert.equal(ok.status, 200);
        assert.deepEqual(e.CHANNEL.calls.at(-1), {
            id: '77', path: '/event', body: { id: 'm1', type: 'chat.message.sent', data: JSON.parse(body) },
        });

        const forged = await webhook(new Request('https://relay.test/webhook', {
            method: 'POST', headers: { ...headers, 'Kick-Event-Signature': await sign((await rsaKeys()).privateKey, 'm1', ts, body) },
            body,
        }), e);
        assert.equal(forged.status, 401);

        const old = await webhook(new Request('https://relay.test/webhook', {
            method: 'POST', headers: { ...headers, 'Kick-Event-Message-Timestamp': '2020-01-01T00:00:00Z' }, body,
        }), e);
        assert.equal(old.status, 400);
    } finally {
        globalThis.fetch = realFetch;
    }
});

test('la app solo puede pedir escribir y moderar', () => {
    assert.equal(allowedCall('POST', '/public/v1/chat'), true);
    assert.equal(allowedCall('POST', '/public/v1/moderation/bans'), true);
    assert.equal(allowedCall('DELETE', '/public/v1/moderation/bans'), true);
    assert.equal(allowedCall('DELETE', '/public/v1/chat/abc-123'), true);
    assert.equal(allowedCall('GET', '/public/v1/channels'), false);          // nada de leer datos (ej.: la stream key)
    assert.equal(allowedCall('POST', '/public/v1/events/subscriptions'), false);
    assert.equal(allowedCall('DELETE', '/public/v1/chat/../users'), false);
});

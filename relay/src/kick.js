// Todo lo que el relay habla con Kick (API oficial, docs.kick.com). Sin dependencias: Web Crypto y fetch,
// que tienen tanto los Workers de Cloudflare como Node 20+ (así se prueba con node --test).

export const KICK_ID = 'https://id.kick.com';
export const KICK_API = 'https://api.kick.com';

// Lo que la app necesita: leer el chat y los eventos, escribir y moderar en el chat, y los canjes
export const SCOPES = [
    'user:read', 'channel:read', 'events:subscribe', 'chat:write',
    'moderation:ban', 'moderation:chat_message:manage', 'channel:rewards:read',
];

// Eventos que el relay pide para cada canal (todos versión 1)
export const EVENTS = [
    'chat.message.sent', 'channel.followed', 'channel.subscription.new', 'channel.subscription.renewal',
    'channel.subscription.gifts', 'kicks.gifted', 'channel.reward.redemption.updated',
    'livestream.status.updated',
];

const enc = new TextEncoder();

export function base64url(bytes) {
    let bin = '';
    for (const b of new Uint8Array(bytes)) bin += String.fromCharCode(b);
    return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

export function randomToken(bytes = 32) {
    return base64url(crypto.getRandomValues(new Uint8Array(bytes)));
}

export async function sha256(text) {
    return base64url(await crypto.subtle.digest('SHA-256', enc.encode(text)));
}

// PKCE (S256, lo único que acepta Kick)
export async function pkce() {
    const verifier = randomToken(48);
    return { verifier, challenge: await sha256(verifier) };
}

export function authorizeUrl({ clientId, redirectUri, state, challenge }) {
    const q = new URLSearchParams({
        client_id: clientId, response_type: 'code', redirect_uri: redirectUri, state,
        scope: SCOPES.join(' '), code_challenge: challenge, code_challenge_method: 'S256',
    });
    return `${KICK_ID}/oauth/authorize?${q}`;
}

async function tokenRequest(body, fetchFn = fetch) {
    const res = await fetchFn(`${KICK_ID}/oauth/token`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
        body: new URLSearchParams(body),
    });
    if (!res.ok) throw new Error(`Kick rechazó el token (${res.status})`);
    const t = await res.json();
    return {
        access: t.access_token, refresh: t.refresh_token,
        // Kick no documenta cuánto duran: si no lo dice, se renueva a la hora
        expiresAt: Date.now() + (Number(t.expires_in) || 3600) * 1000,
    };
}

export function exchangeCode({ code, verifier, clientId, clientSecret, redirectUri }, fetchFn) {
    return tokenRequest({
        grant_type: 'authorization_code', code, client_id: clientId, client_secret: clientSecret,
        redirect_uri: redirectUri, code_verifier: verifier,
    }, fetchFn);
}

export function refreshTokens({ refresh, clientId, clientSecret }, fetchFn) {
    return tokenRequest({
        grant_type: 'refresh_token', refresh_token: refresh, client_id: clientId, client_secret: clientSecret,
    }, fetchFn);
}

export async function api(path, token, { method = 'GET', body, fetchFn = fetch } = {}) {
    const res = await fetchFn(`${KICK_API}${path}`, {
        method,
        headers: { Authorization: `Bearer ${token}`, ...(body ? { 'Content-Type': 'application/json' } : {}) },
        body: body ? JSON.stringify(body) : undefined,
    });
    const text = await res.text();
    let data = null;
    try { data = text ? JSON.parse(text) : null; } catch (e) { data = null; }
    if (!res.ok) throw new Error(`Kick ${method} ${path}: ${res.status} ${(data && data.message) || ''}`.trim());
    return data;
}

export async function currentUser(token, fetchFn) {
    const data = await api('/public/v1/users', token, { fetchFn });
    const user = (data && data.data && data.data[0]) || {};
    return { id: user.user_id, name: user.name || '' };
}

export function subscribe(token, fetchFn) {
    return api('/public/v1/events/subscriptions', token, {
        method: 'POST', fetchFn,
        body: { events: EVENTS.map(name => ({ name, version: 1 })), method: 'webhook' },
    });
}

// Lo único que la app puede pedirle a Kick a través del relay (con el login del streamer)
export function allowedCall(method, path) {
    return (method === 'POST' && path === '/public/v1/chat')
        || (['POST', 'DELETE'].includes(method) && path === '/public/v1/moderation/bans')
        || (method === 'DELETE' && /^\/public\/v1\/chat\/[\w-]{1,64}$/.test(path));
}

export function sendChat(token, broadcasterId, content, fetchFn) {
    return api('/public/v1/chat', token, {
        method: 'POST', fetchFn,
        body: { content: String(content).slice(0, 500), type: 'user', broadcaster_user_id: broadcasterId },
    });
}

// --- Firma de los webhooks ---
// Kick firma `messageId.timestamp.body` con RSA PKCS#1 v1.5 + SHA-256 y manda la firma en base64.
// La clave pública se pide a la API (puede rotar): se guarda un rato y se vuelve a pedir si falla.

function pemToDer(pem) {
    const b64 = String(pem).replace(/-----[^-]+-----/g, '').replace(/\s+/g, '');
    return Uint8Array.from(atob(b64), c => c.charCodeAt(0));
}

export async function importPublicKey(pem) {
    return crypto.subtle.importKey('spki', pemToDer(pem), { name: 'RSASSA-PKCS1-v1_5', hash: 'SHA-256' },
        false, ['verify']);
}

export async function fetchPublicKeyPem(fetchFn = fetch) {
    const res = await fetchFn(`${KICK_API}/public/v1/public-key`);
    const text = await res.text();
    try {
        const data = JSON.parse(text);
        return (data && data.data && data.data.public_key) || '';
    } catch (e) {
        return text;   // por si responde el PEM directo
    }
}

export async function verifySignature(key, { messageId, timestamp, body, signature }) {
    if (!messageId || !timestamp || !signature) return false;
    let sig;
    try {
        sig = Uint8Array.from(atob(signature), c => c.charCodeAt(0));
    } catch (e) {
        return false;
    }
    return crypto.subtle.verify('RSASSA-PKCS1-v1_5', key, sig, enc.encode(`${messageId}.${timestamp}.${body}`));
}

// Webhooks de hace más de 10 minutos (o del futuro) no se aceptan: frena repeticiones
export function freshTimestamp(timestamp, now = Date.now(), toleranceMs = 10 * 60 * 1000) {
    const t = Date.parse(timestamp);
    return Number.isFinite(t) && Math.abs(now - t) <= toleranceMs;
}

export function broadcasterOf(payload) {
    const id = payload && payload.broadcaster && payload.broadcaster.user_id;
    return Number.isInteger(id) ? id : null;
}

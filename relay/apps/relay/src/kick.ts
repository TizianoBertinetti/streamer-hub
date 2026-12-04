// Todo lo que el relay habla con Kick (API oficial, docs.kick.com). Sin dependencias: Web Crypto y fetch.

import { EVENTOS_KICK, SCOPES_KICK, type UsuarioKick } from '@relay-oficial/shared';

export const KICK_ID = 'https://id.kick.com';
export const KICK_API = 'https://api.kick.com';

export interface Tokens {
    access: string;
    refresh: string;
    /** Cuándo vence el access token, en ms desde epoch. */
    expiresAt: number;
}

const enc = new TextEncoder();

export function base64url(bytes: ArrayBuffer | Uint8Array): string {
    let bin = '';
    for (const b of new Uint8Array(bytes)) bin += String.fromCharCode(b);
    return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

export function tokenAlAzar(bytes = 32): string {
    return base64url(crypto.getRandomValues(new Uint8Array(bytes)));
}

export async function sha256(texto: string): Promise<string> {
    return base64url(await crypto.subtle.digest('SHA-256', enc.encode(texto)));
}

/** PKCE con S256, lo único que acepta Kick. */
export async function pkce(): Promise<{ verifier: string; challenge: string }> {
    const verifier = tokenAlAzar(48);
    return { verifier, challenge: await sha256(verifier) };
}

export function urlDeAutorizacion(p: { clientId: string; redirectUri: string; state: string; challenge: string }): string {
    const q = new URLSearchParams({
        client_id: p.clientId,
        response_type: 'code',
        redirect_uri: p.redirectUri,
        state: p.state,
        scope: SCOPES_KICK.join(' '),
        code_challenge: p.challenge,
        code_challenge_method: 'S256',
    });
    return `${KICK_ID}/oauth/authorize?${q.toString()}`;
}

export class ErrorDeKick extends Error {
    constructor(
        message: string,
        readonly status: number,
    ) {
        super(message);
    }
}

async function pedirToken(body: Record<string, string>): Promise<Tokens> {
    const res = await fetch(`${KICK_ID}/oauth/token`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
        body: new URLSearchParams(body),
    });
    if (!res.ok) throw new ErrorDeKick(`Kick rechazó el token (${res.status})`, res.status);
    const t: { access_token?: string; refresh_token?: string; expires_in?: number } = await res.json();
    if (!t.access_token || !t.refresh_token) throw new ErrorDeKick('Kick no devolvió los tokens', 502);
    return {
        access: t.access_token,
        refresh: t.refresh_token,
        // Kick no documenta cuánto duran: si no lo dice, se renueva a la hora
        expiresAt: Date.now() + (Number(t.expires_in) || 3600) * 1000,
    };
}

export function canjearCodigo(p: {
    code: string;
    verifier: string;
    clientId: string;
    clientSecret: string;
    redirectUri: string;
}): Promise<Tokens> {
    return pedirToken({
        grant_type: 'authorization_code',
        code: p.code,
        client_id: p.clientId,
        client_secret: p.clientSecret,
        redirect_uri: p.redirectUri,
        code_verifier: p.verifier,
    });
}

export function renovarTokens(p: { refresh: string; clientId: string; clientSecret: string }): Promise<Tokens> {
    return pedirToken({
        grant_type: 'refresh_token',
        refresh_token: p.refresh,
        client_id: p.clientId,
        client_secret: p.clientSecret,
    });
}

export async function api(
    path: string,
    token: string,
    { method = 'GET', body }: { method?: string; body?: unknown } = {},
): Promise<unknown> {
    const headers: Record<string, string> = { Authorization: `Bearer ${token}` };
    if (body !== undefined) headers['Content-Type'] = 'application/json';
    const res = await fetch(`${KICK_API}${path}`, {
        method,
        headers,
        ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
    });
    const texto = await res.text();
    let data: unknown;
    try {
        data = texto ? JSON.parse(texto) : null;
    } catch {
        data = null;
    }
    if (!res.ok) {
        const detalle = mensajeDe(data);
        throw new ErrorDeKick(`Kick ${method} ${path}: ${res.status}${detalle ? ` ${detalle}` : ''}`, res.status);
    }
    return data;
}

function mensajeDe(data: unknown): string {
    if (data && typeof data === 'object' && 'message' in data && typeof data.message === 'string') return data.message;
    return '';
}

function listaDe(data: unknown): unknown[] {
    if (data && typeof data === 'object' && 'data' in data && Array.isArray(data.data)) return data.data;
    return [];
}

export async function usuarioActual(token: string): Promise<UsuarioKick | null> {
    const [u] = listaDe(await api('/public/v1/users', token)) as { user_id?: unknown; name?: unknown }[];
    if (!u || !Number.isInteger(u.user_id)) return null;
    return { id: u.user_id as number, name: typeof u.name === 'string' ? u.name : '' };
}

/** Suscribe el canal del token a los eventos y devuelve los ids de suscripción que dio Kick. */
export async function suscribir(token: string): Promise<string[]> {
    const data = await api('/public/v1/events/subscriptions', token, {
        method: 'POST',
        body: { events: EVENTOS_KICK.map((name) => ({ name, version: 1 })), method: 'webhook' },
    });
    return (listaDe(data) as { subscription_id?: unknown }[])
        .map((s) => s.subscription_id)
        .filter((id): id is string => typeof id === 'string' && id.length > 0);
}

export async function desuscribir(token: string, ids: string[]): Promise<void> {
    if (ids.length === 0) return;
    const q = new URLSearchParams();
    for (const id of ids) q.append('id', id);
    await api(`/public/v1/events/subscriptions?${q.toString()}`, token, { method: 'DELETE' });
}

// --- Firma de los webhooks ---
// Kick firma `messageId.timestamp.body` con RSA PKCS#1 v1.5 + SHA-256 y manda la firma en base64.
// La clave pública se pide a la API (puede rotar): se guarda un rato y se vuelve a pedir si falla.

function pemADer(pem: string): Uint8Array<ArrayBuffer> {
    const b64 = pem.replace(/-----[^-]+-----/g, '').replace(/\s+/g, '');
    return Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
}

export function importarClavePublica(pem: string): Promise<CryptoKey> {
    return crypto.subtle.importKey('spki', pemADer(pem), { name: 'RSASSA-PKCS1-v1_5', hash: 'SHA-256' }, false, [
        'verify',
    ]);
}

export async function pedirClavePublica(): Promise<string> {
    const res = await fetch(`${KICK_API}/public/v1/public-key`);
    const texto = await res.text();
    try {
        const data: unknown = JSON.parse(texto);
        if (data && typeof data === 'object' && 'data' in data) {
            const d = data.data;
            if (d && typeof d === 'object' && 'public_key' in d && typeof d.public_key === 'string') return d.public_key;
        }
        return '';
    } catch {
        return texto; // por si responde el PEM directo
    }
}

let clavePublica: CryptoKey | null = null;
let clavePublicaAt = 0;
let forzadaAt = 0;
/** Cada webhook con firma inválida pide la clave de nuevo: se limita (specs/007). */
const ENTRE_FORZADAS_MS = 60 * 1000;

/** La clave de Kick para verificar firmas, guardada una hora. `forzar` la pide de nuevo (por si rotó). */
export async function claveDeKick(forzar = false): Promise<CryptoKey> {
    const forzarAhora = forzar && Date.now() - forzadaAt >= ENTRE_FORZADAS_MS;
    if (forzarAhora) forzadaAt = Date.now();
    if (forzarAhora || !clavePublica || Date.now() - clavePublicaAt > 3600 * 1000) {
        clavePublica = await importarClavePublica(await pedirClavePublica());
        clavePublicaAt = Date.now();
    }
    return clavePublica;
}

/** Solo para los tests: olvidar la clave guardada en memoria. */
export function olvidarClaveDeKick(): void {
    clavePublica = null;
    clavePublicaAt = 0;
    forzadaAt = 0;
}

export interface MensajeFirmado {
    messageId: string | null;
    timestamp: string | null;
    signature: string | null;
    body: string;
}

export async function verificarFirma(clave: CryptoKey, m: MensajeFirmado): Promise<boolean> {
    if (!m.messageId || !m.timestamp || !m.signature) return false;
    let firma: Uint8Array<ArrayBuffer>;
    try {
        firma = Uint8Array.from(atob(m.signature), (c) => c.charCodeAt(0));
    } catch {
        return false;
    }
    return crypto.subtle.verify('RSASSA-PKCS1-v1_5', clave, firma, enc.encode(`${m.messageId}.${m.timestamp}.${m.body}`));
}

/** Webhooks de hace más de 10 minutos (o del futuro) no se aceptan: frena repeticiones. */
export function fechaVigente(timestamp: string | null, ahora = Date.now(), toleranciaMs = 10 * 60 * 1000): boolean {
    const t = Date.parse(timestamp ?? '');
    return Number.isFinite(t) && Math.abs(ahora - t) <= toleranciaMs;
}

export function canalDelPayload(payload: unknown): number | null {
    if (!payload || typeof payload !== 'object' || !('broadcaster' in payload)) return null;
    const b = payload.broadcaster;
    if (!b || typeof b !== 'object' || !('user_id' in b)) return null;
    return Number.isInteger(b.user_id) ? (b.user_id as number) : null;
}

// Lógica de sesión del panel, sin dependencias de Next.js para poder probarla sola.

import { PAIR_RE } from '@relay-oficial/shared';

/** Cookie con la sesión del relay. Solo la lee el servidor del panel. */
export const COOKIE_SESION = 'sesion';
/** Cookie con el código del login en curso: frena el login CSRF. */
export const COOKIE_PAIR = 'pair';

const VIDA_PAIR_S = 10 * 60;
const VIDA_SESION_S = 180 * 24 * 60 * 60;

export interface OpcionesCookie {
    httpOnly: true;
    secure: true;
    sameSite: 'lax';
    path: string;
    maxAge: number;
}

function opciones(maxAge: number, path = '/'): OpcionesCookie {
    return { httpOnly: true, secure: true, sameSite: 'lax', path, maxAge };
}

export const cookiePair = (): OpcionesCookie => opciones(VIDA_PAIR_S, '/entrar');
export const cookieSesion = (): OpcionesCookie => opciones(VIDA_SESION_S);

/** Un código al azar que cumple el formato que acepta el relay. */
export function nuevoPair(): string {
    const bytes = crypto.getRandomValues(new Uint8Array(24));
    let bin = '';
    for (const b of bytes) bin += String.fromCharCode(b);
    const pair = `panel-${btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')}`;
    if (!PAIR_RE.test(pair)) throw new Error('pair inválido');
    return pair;
}

/**
 * El pair que vuelve del relay tiene que ser el mismo que este navegador mandó a loguear.
 * Si no, alguien está intentando que este navegador termine con la sesión de otra cuenta.
 */
export function pairValido(deLaCookie: string | undefined, deLaUrl: string | null): deLaUrl is string {
    if (!deLaCookie || !deLaUrl || !PAIR_RE.test(deLaUrl)) return false;
    if (deLaCookie.length !== deLaUrl.length) return false;
    let distinto = 0;
    for (let i = 0; i < deLaUrl.length; i++) distinto |= deLaCookie.charCodeAt(i) ^ deLaUrl.charCodeAt(i);
    return distinto === 0;
}

/** URL del WebSocket del relay a partir de su URL HTTP. */
export function urlWs(relayUrl: string, ticket: string, desde = 0): string {
    const u = new URL('/ws', relayUrl);
    u.protocol = u.protocol === 'http:' ? 'ws:' : 'wss:';
    u.searchParams.set('ticket', ticket);
    if (desde) u.searchParams.set('since', String(desde));
    return u.toString();
}

// Content-Security-Policy del panel (specs/007).

/** El único servidor ajeno al panel al que se conecta el navegador: el WebSocket del relay. */
const RELAY_WS = 'wss://relay-oficial.tizianob.workers.dev';

export function politica(desarrollo: boolean): string {
    return [
        "default-src 'self'",
        // Next.js inyecta scripts en línea; en desarrollo además usa eval
        `script-src 'self' 'unsafe-inline'${desarrollo ? " 'unsafe-eval'" : ''}`,
        "style-src 'self' 'unsafe-inline'",
        `connect-src 'self' ${RELAY_WS}${desarrollo ? ' ws://localhost:* http://localhost:*' : ''}`,
        "object-src 'none'",
        "base-uri 'none'",
        "form-action 'self'",
        "frame-ancestors 'none'",
    ].join('; ');
}

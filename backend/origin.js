// Quién puede hablar con el servidor local (C-01 de la auditoría).
// El servidor escucha solo en 127.0.0.1, pero eso no alcanza: cualquier página abierta en el
// navegador del streamer puede conectarse a ws://127.0.0.1:<puerto> y mandar alertas falsas o
// poner un video al aire. Los navegadores siempre mandan el Origin de la página, así que se
// aceptan solo las páginas servidas por este mismo servidor (los overlays de OBS y el panel) y
// los clientes sin Origin (la app de escritorio en Python).
// "null" no se acepta: lo manda también un iframe con sandbox de cualquier sitio.

//
// El Origin solo no alcanza contra el DNS rebinding: una web en rebind.example:<puerto> que después
// resuelve a 127.0.0.1 es "same-origin" para el navegador, que no manda Origin en sus GET, y engine.io
// evalúa allowRequest solo en el handshake. Por eso también se exige que el Host sea el nuestro:
// el navegador manda el nombre de la web atacante, nunca 127.0.0.1.
//
// Y para lo que cambia lo que sale al aire (alertas, videos, la voz de los personajes) hace falta el
// token de sesión que la app de escritorio le pasa a Node al lanzarlo (HUB_TOKEN): así tampoco puede
// hacerlo otro programa de la PC. Los overlays de OBS no lo tienen y solo mandan los avisos que
// necesitan (ver OVERLAY_EVENTS en server.js).

const crypto = require('crypto');

const LOCAL_NAMES = new Set(['127.0.0.1', 'localhost']);

function isAllowedOrigin(origin, ports) {
    if (!origin) return true;
    let url;
    try {
        url = new URL(origin);
    } catch (e) {
        return false;
    }
    if (url.protocol !== 'http:') return false;
    if (!LOCAL_NAMES.has(url.hostname)) return false;
    return ports.includes(Number(url.port));
}

function isAllowedHost(host, ports) {
    if (!host) return false;
    let url;
    try {
        url = new URL(`http://${host}`);
    } catch (e) {
        return false;
    }
    if (!LOCAL_NAMES.has(url.hostname)) return false;
    return ports.includes(Number(url.port));
}

// Comparación en tiempo constante; un token vacío nunca coincide
function tokenMatches(given, token) {
    if (typeof given !== 'string' || typeof token !== 'string' || !token) return false;
    const a = Buffer.from(given);
    const b = Buffer.from(token);
    return a.length === b.length && crypto.timingSafeEqual(a, b);
}

module.exports = { isAllowedOrigin, isAllowedHost, tokenMatches };

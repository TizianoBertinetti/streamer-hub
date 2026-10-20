// Qué puede cambiar POST /api/config: solo los datos de conexión, como textos cortos.
// Lo demás que trae el pedido (puertos, filtros...) se ignora: los puertos se leen de config.json
// al arrancar (la app reinicia el servidor) y los filtros van por /api/chat-filters.
const CONFIG_KEYS = ['kickUsername', 'tiktokUsername', 'twitchUsername', 'youtubeId', 'mentionKeyword', 'theme'];
const MAX_LEN = 100;

// Devuelve { ok: true, value } con las claves permitidas, o { ok: false, error }
function sanitizeConfigUpdate(body) {
    if (!body || typeof body !== 'object' || Array.isArray(body)) {
        return { ok: false, error: 'Se esperaba un objeto' };
    }
    const value = {};
    for (const key of CONFIG_KEYS) {
        if (!(key in body) || body[key] === null || body[key] === undefined) continue;
        if (typeof body[key] !== 'string') return { ok: false, error: `${key} tiene que ser texto` };
        const text = body[key].trim();
        if (text.length > MAX_LEN) return { ok: false, error: `${key} es demasiado largo` };
        if (/[\u0000-\u001f<>]/.test(text)) return { ok: false, error: `${key} tiene caracteres no permitidos` };
        value[key] = text;
    }
    return { ok: true, value };
}

module.exports = { CONFIG_KEYS, sanitizeConfigUpdate };

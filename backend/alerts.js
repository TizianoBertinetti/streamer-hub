// Normalización y formateo de alertas del stream.
// Unifica los eventos que van al overlay de Alertas (stream_event) y al chat (chat_alert).

const ALERT_TYPES = ['follow', 'sub', 'resub', 'gift', 'bits', 'donation', 'raid', 'other'];

function parseAlertAmount(raw) {
    if (raw !== undefined && raw !== null && raw !== '') {
        const n = Number(raw);
        if (Number.isFinite(n)) return Math.max(0, n);
    }
    return 1;
}

function formatAlert(ev) {
    const raw = ev && typeof ev === 'object' ? ev : {};
    return {
        type: ALERT_TYPES.includes(raw.type) ? raw.type : 'other',
        platform: String(raw.platform || ''),
        username: String(raw.username || 'Alguien').slice(0, 60),
        amount: parseAlertAmount(raw.amount),
        amountText: String(raw.amountText || '').slice(0, 30),   // monto con moneda (Super Chat)
        title: String(raw.title || '').slice(0, 200),
        message: String(raw.message || '').trim().slice(0, 300),  // lo que escribió el usuario
        imageUrl: typeof raw.imageUrl === 'string' && /^https:\/\//.test(raw.imageUrl) ? raw.imageUrl : ''
    };
}

module.exports = {
    ALERT_TYPES,
    parseAlertAmount,
    formatAlert
};

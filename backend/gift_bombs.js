// Seguimiento de regalos masivos de Twitch (submysterygift -> subgift).
// Cada regalo masivo tiene una ventana de tiempo (60s por defecto) para completarse;
// si se pierden subgift o llegan desordenados, la entrada vence para no tragar alertas futuras.

function createPendingGiftBombs({ timeoutMs = 60000, setTimeoutFn = setTimeout, clearTimeoutFn = clearTimeout } = {}) {
    const pending = new Map();

    function add(username, count) {
        if (!username) return;
        const key = String(username).toLowerCase();
        const n = Math.max(1, Number(count) || 1);
        const current = pending.get(key);
        if (current && current.timer) {
            clearTimeoutFn(current.timer);
        }
        const newCount = (current ? current.count : 0) + n;
        const timer = setTimeoutFn(() => {
            pending.delete(key);
        }, timeoutMs);
        if (timer && typeof timer.unref === 'function') {
            timer.unref();
        }
        pending.set(key, { count: newCount, timer });
    }

    function consume(username) {
        if (!username) return false;
        const key = String(username).toLowerCase();
        const current = pending.get(key);
        if (!current || current.count <= 0) {
            return false;
        }
        current.count -= 1;
        if (current.count <= 0) {
            if (current.timer) clearTimeoutFn(current.timer);
            pending.delete(key);
        }
        return true;
    }

    function count(username) {
        if (!username) return 0;
        const key = String(username).toLowerCase();
        const current = pending.get(key);
        return current ? current.count : 0;
    }

    function clear() {
        for (const [key, val] of pending) {
            if (val.timer) clearTimeoutFn(val.timer);
        }
        pending.clear();
    }

    return { add, consume, count, clear };
}

module.exports = { createPendingGiftBombs };

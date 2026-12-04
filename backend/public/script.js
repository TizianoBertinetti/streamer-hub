const socket = io();
const MAX_MESSAGES = 100;  // tope de mensajes en el DOM (OBS y navegador)
const chatContainer = document.getElementById('chat-container');

// isOBS debe definirse PRIMERO antes de cualquier uso
const isOBS = navigator.userAgent.includes("OBS");

let activePlatforms = { kick: false, tiktok: false, twitch: false, youtube: false };
let emotes = {};  // nombre -> url (7TV, los carga la app: Emotes → 7TV)
let welcomeShown = false;

// Modo navegador secundario
if (!isOBS) {
    document.body.classList.add("browser-mode");
}

// ---- SANITIZACIÓN Y ESCAPADO XSS ----
function escapeHtml(str) {
    if (str === null || str === undefined) return '';
    return String(str)
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/"/g, '&quot;')
        .replace(/'/g, '&#039;');
}

function sanitizeColor(color, defaultColor = '#ffffff') {
    if (typeof color !== 'string') return defaultColor;
    const trimmed = color.trim();
    if (/^#([0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(trimmed)) {
        return trimmed;
    }
    if (/^rgba?\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}(?:\s*,\s*(?:0|1|0?\.\d+))?\s*\)$/i.test(trimmed)) {
        return trimmed;
    }
    if (/^hsla?\(\s*\d{1,3}\s*,\s*\d{1,3}%\s*,\s*\d{1,3}%(?:\s*,\s*(?:0|1|0?\.\d+))?\s*\)$/i.test(trimmed)) {
        return trimmed;
    }
    if (/^[a-zA-Z]{3,20}$/.test(trimmed)) {
        return trimmed;
    }
    return defaultColor;
}

// ---- CONFIGURACIÓN ----
let mentionWords = [];   // palabras que resaltan un mensaje (Ajustes del MultiChat en la app)

function escapeRegExp(string) {
    return string.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

// Lo que se escribe en "Resaltar menciones de"; si está vacío, los nombres de las cuentas
function mentionWordsFrom(cfg) {
    const raw = String(cfg.mentionKeyword || '').trim()
        || [cfg.kickUsername, cfg.twitchUsername, cfg.tiktokUsername].filter(Boolean).join(',');
    return [...new Set(raw.split(',').map(w => w.trim().replace(/^@/, '').toLowerCase()).filter(Boolean))];
}

function isMention(message) {
    if (!mentionWords.length || typeof message !== 'string') return false;
    return mentionWords.some(w => new RegExp(`(^|\\s)@?${escapeRegExp(w)}([^\\w]|$)`, 'i').test(message));
}

// Filtros: qué mensajes no se dibujan. Solo se ocultan en pantalla: los comandos siguen andando.
let filters = { hideCommands: false, users: [], words: [] };

function filtersFrom(cfg) {
    const f = cfg.chatFilters || {};
    const list = (s) => String(s || '').split(',').map(x => x.trim().toLowerCase()).filter(Boolean);
    return {
        hideCommands: !!f.hideCommands,
        users: list(f.hiddenUsers).map(u => u.replace(/^@/, '')),
        words: list(f.hiddenWords),
    };
}

function isHidden(data) {
    const text = String(data.message || '');
    if (filters.hideCommands && data.type !== 'reward' && /^\s*!/.test(text)) return true;
    if (filters.users.includes(String(data.username || '').toLowerCase())) return true;
    const low = text.toLowerCase();
    return filters.words.some(w => low.includes(w));
}

// Insignias: niveles sí/no, respetar las que cada usuario eligió mostrar e imágenes propias por rol
let badgeStyle = { showLevels: true, onlyChosenBadges: true, customBadges: {} };

function badgeStyleFrom(cfg) {
    const s = cfg.chatStyle || {};
    return {
        showLevels: s.showLevels !== false,
        onlyChosenBadges: s.onlyChosenBadges !== false,
        customBadges: (s.customBadges && typeof s.customBadges === 'object') ? s.customBadges : {},
    };
}

async function loadConfig() {
    try {
        const response = await fetch('/api/config');
        if (response.ok) {
            const data = await response.json();
            mentionWords = mentionWordsFrom(data);
            filters = filtersFrom(data);
            badgeStyle = badgeStyleFrom(data);
        }
    } catch (e) {
        console.error("Error cargando configuración:", e);
    }
}

// ---- EMOTES ----
// Los de 7TV vienen de la app (sección Emotes); los de Twitch y YouTube llegan en cada
// mensaje (nativeEmotes) y los de Kick dentro del texto como [emote:ID:nombre].
async function loadEmotes() {
    try {
        const response = await fetch('/api/emotes');
        if (response.ok) emotes = await response.json();
    } catch (e) {
        console.error("Error cargando emotes:", e);
    }
}
socket.on('emotes_updated', loadEmotes);

const hasOwn = (obj, key) => Object.prototype.hasOwnProperty.call(obj, key);

function emoteImg(url, name) {
    return `<img src="${escapeHtml(url)}" class="emote" alt="${escapeHtml(name)}" />`;
}

// ---- PARSEAR MENSAJE ----
function parseMessage(message, nativeEmotes) {
    if (!message) return '';
    const native = (nativeEmotes && typeof nativeEmotes === 'object') ? nativeEmotes : {};
    return String(message).split(/(\[emote:\d+:[^\]\s]+\])/g).map(part => {
        const kick = part.match(/^\[emote:(\d+):([^\]\s]+)\]$/);
        if (kick) return emoteImg(`https://files.kick.com/emotes/${kick[1]}/fullsize`, kick[2]);
        return part.split(' ').map(word => {
            if (hasOwn(emotes, word)) return emoteImg(emotes[word], word);
            if (hasOwn(native, word) && /^https:\/\//.test(native[word])) return emoteImg(native[word], word);
            return escapeHtml(word);
        }).join(' ');
    }).join('').trim();
}

// ---- BADGES ----
// Rol de cada insignia, igual en las cuatro plataformas (para las imágenes propias)
const BADGE_ROLE = {
    broadcaster: 'broadcaster', broadcaster_twitch: 'broadcaster', owner_youtube: 'broadcaster',
    moderator: 'moderator', moderator_tiktok: 'moderator', moderator_twitch: 'moderator', moderator_youtube: 'moderator',
    vip: 'vip', vip_twitch: 'vip',
    subscriber: 'subscriber', subscriber_twitch: 'subscriber', subscriber_youtube: 'subscriber', subscriber_tiktok: 'subscriber',
};

function badgeRole(badge) {
    if (badge.badge_type === 'subscriber') return 'subscriber';
    return BADGE_ROLE[badge.type] || '';
}

const isLevelBadge = (badge) => badge.name === 'level' || !!(badge.metadata && badge.metadata.level != null);

// Qué insignias se dibujan: Kick manda también las que el usuario tiene ocultas (selected: false)
function visibleBadges(badges) {
    return badges.filter(b => b && typeof b === 'object'
        && !(badgeStyle.onlyChosenBadges && b.selected === false)
        && !(!badgeStyle.showLevels && isLevelBadge(b)));
}

function customBadgeHtml(role) {
    const src = badgeStyle.customBadges[role];
    if (!src || !/^custom\/[\w.-]+$/.test(src)) return '';
    return `<img src="${escapeHtml(src)}" class="badge-img" alt="${escapeHtml(role)}" style="height:18px;vertical-align:middle;margin-right:4px;" />`;
}

function getBadgesHtml(badges) {
    if (!Array.isArray(badges) || badges.length === 0) return '';
    let html = '';
    const shown = new Set();   // una sola imagen propia por rol (Kick puede repetir el de sub)
    visibleBadges(badges).sort((a, b) => (a.sort_order || 0) - (b.sort_order || 0)).forEach(badge => {
        const role = badgeRole(badge);
        const custom = role && customBadgeHtml(role);
        if (custom) {
            if (!shown.has(role)) html += custom;
            shown.add(role);
        } else if (badge.type === 'broadcaster') {
            html += `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" xmlns="http://www.w3.org/2000/svg" style="background:#FF2C56;border-radius:3px;vertical-align:middle;margin-right:4px;padding:2px;"><path d="M17 10.5V7C17 6.45 16.55 6 16 6H4C3.45 6 3 6.45 3 7V17C3 17.55 3.45 18 4 18H16C16.55 18 17 17.55 17 17V13.5L21 17.5V6.5L17 10.5Z" fill="#FFF"/></svg>`;
        } else if (badge.type === 'moderator') {
            html += `<svg width="18" height="18" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg" style="vertical-align:middle;margin-right:4px;"><rect x="1" y="1" width="18" height="18" fill="#000" rx="1.5"/><path fill="#00E7DF" fill-rule="evenodd" clip-rule="evenodd" d="M17.88 1C18.5 1 19 1.5 19 2.13v15.75c0 .62-.5 1.12-1.12 1.12H2.13C1.5 19 1 18.5 1 17.88V2.13C1 1.5 1.5 1 2.13 1zm-7.76 1.68a.56.56 0 0 0-.8 0L5.7 6.31a.56.56 0 0 0 0 .8l.98.97c.22.21.57.21.8 0l.04-.05 1.32 1.33-5.83 5.83a1.25 1.25 0 0 0 1.77 1.77l5.83-5.84 1.33 1.33-.05.04a.56.56 0 0 0 0 .8l.97.97c.22.22.58.22.8 0l3.62-3.62a.56.56 0 0 0 0-.8l-.97-.97a.56.56 0 0 0-.8 0l-.04.04-1.32-1.32a1.25 1.25 0 0 0-1.77-1.77L11.05 4.5l.05-.05a.56.56 0 0 0 0-.8z"/></svg>`;
        } else if (badge.type === 'vip') {
            html += `<svg width="18" height="18" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg" style="vertical-align:middle;margin-right:4px;"><rect x="1" y="1" width="18" height="18" fill="#000" rx="1.5"/><path fill="#FBB800" fill-rule="evenodd" clip-rule="evenodd" d="M17.88 1C18.5 1 19 1.5 19 2.13v15.75c0 .62-.5 1.12-1.12 1.12H2.13C1.5 19 1 18.5 1 17.88V2.13C1 1.5 1.5 1 2.13 1zm-7.9 2.81a.6.6 0 0 0-.53.32L6.53 9.45 3 7.69a.6.6 0 0 0-.64.07.6.6 0 0 0-.22.62l1.44 6.75q.04.22.21.36a.6.6 0 0 0 .4.13h11.58a.6.6 0 0 0 .38-.13.6.6 0 0 0 .22-.36l1.49-6.75a.6.6 0 0 0-.22-.64.6.6 0 0 0-.65-.06l-3.56 1.77-2.92-5.32a1 1 0 0 0-.23-.23 1 1 0 0 0-.3-.09"/></svg>`;
        } else if (badge.badge_type === 'subscriber' || badge.type === 'subscriber' || badge.type === 'subscriber_twitch' || badge.type === 'subscriber_youtube' || badge.type === 'subscriber_tiktok') {
            html += `<span class="badge b-sub">SUB</span>`;
        } else if (badge.image_url) {
            html += `<img src="${escapeHtml(badge.image_url)}" class="badge-img" alt="${escapeHtml(badge.name || '')}" style="height:18px;vertical-align:middle;margin-right:4px;" />`;
        } else if (badge.type === 'moderator_tiktok') {
            html += `<span class="badge b-mod">MOD</span>`;
        } else if (badge.type === 'broadcaster_twitch') {
            html += `<span class="badge b-streamer">STREAMER</span>`;
        } else if (badge.type === 'moderator_twitch') {
            html += `<span class="badge b-mod">MOD</span>`;
        } else if (badge.type === 'vip_twitch') {
            html += `<span class="badge b-vip">VIP</span>`;
        } else if (badge.type === 'moderator_youtube') {
            html += `<span class="badge b-mod">MOD</span>`;
        } else if (badge.type === 'owner_youtube') {
            html += `<span class="badge b-owner">OWNER</span>`;
        }
    });
    return html;
}

// ---- SOCKET: ESTADO DE PLATAFORMAS ----
socket.on('platform_status', (status) => {
    activePlatforms = status;
    const activeCount = ['kick', 'tiktok', 'twitch', 'youtube'].filter(p => activePlatforms[p]).length;

    document.querySelectorAll('.platform-icon').forEach(icon => {
        if (activeCount > 1) icon.classList.remove('hidden');
        else icon.classList.add('hidden');
    });

    if (!welcomeShown) {
        welcomeShown = true;
        const msg = document.createElement('div');
        msg.classList.add('chat-welcome', 'animate-slide-in');
        msg.innerHTML = `<span class="seal">U</span><span>MultiChat conectado, esperando mensajes…</span>`;
        chatContainer.appendChild(msg);
        if (isOBS) {
            setTimeout(() => {
                msg.classList.add('fade-out');
                setTimeout(() => msg.remove(), 1000);
            }, 10000);
        }
    }
});

// ---- SOCKET: ALERTAS ----
socket.on('chat_alert', (data) => {
    const alertEl = document.createElement('div');
    alertEl.classList.add('chat-alert');
    const safeTitle = escapeHtml(data.title || '');
    const safeUser = escapeHtml(data.username || '');
    // Mismo sello que el overlay de Alertas para cada tipo de evento
    const SEALS = { follow: 'F', sub: 'S', resub: 'R', gift: 'G', bits: 'B', donation: 'D', raid: 'A', other: 'i' };
    const seal = SEALS[data.type] || 'S';
    const imgHtml = data.imageUrl ? `<img src="${escapeHtml(data.imageUrl)}" alt="">` : `<span class="seal">${seal}</span>`;
    alertEl.innerHTML = `
        ${imgHtml}
        <div>
            <div class="alert-title">${safeTitle}</div>
            <div class="alert-user">${safeUser}</div>
        </div>
    `;
    chatContainer.appendChild(alertEl);
    window.scrollTo(0, document.body.scrollHeight);
    setTimeout(() => {
        alertEl.classList.add('fade-out');
        setTimeout(() => alertEl.remove(), 1000);
    }, 10000);
});

// ---- SOCKET: MENSAJES ----
socket.on('chat_message', (data) => addMessage(data, false));
socket.on('config_changed', loadConfig);

// Al abrir el chat fuera de OBS se muestran los últimos mensajes guardados (una sola vez)
let historyShown = false;
socket.on('chat_history', async (list) => {
    if (isOBS || historyShown || !Array.isArray(list)) return;
    historyShown = true;
    await configReady;
    list.forEach(data => addMessage(data, true));
    window.scrollTo(0, document.body.scrollHeight);
});

function addMessage(data, old) {
    if (!data || isHidden(data)) return;
    const messageEl = document.createElement('div');
    // estilo en style.css
    messageEl.className = old ? 'chat-message' : 'chat-message animate-slide-in';

    // Resaltar si mencionan la palabra clave configurada
    if (isMention(data.message) && !isOBS) {
        messageEl.classList.add('mention-highlight');
    }

    const activeCount = ['kick', 'tiktok', 'twitch', 'youtube'].filter(p => activePlatforms[p]).length;
    const hiddenClass = activeCount > 1 ? '' : 'hidden';

    let iconHtml = '';
    if (data.platform === 'kick') {
        iconHtml = `<img src="icons/kick.png" class="platform-icon ${hiddenClass}" alt="Kick" />`;
    } else if (data.platform === 'tiktok') {
        iconHtml = `<img src="icons/tiktok.png" class="platform-icon ${hiddenClass}" alt="TikTok" />`;
    } else if (data.platform === 'twitch') {
        iconHtml = `<img src="icons/twitch.png" class="platform-icon ${hiddenClass}" alt="Twitch" />`;
    } else if (data.platform === 'youtube') {
        iconHtml = `<img src="icons/youtube.png" class="platform-icon ${hiddenClass}" alt="YouTube" />`;
    }

    const badgesHtml = getBadgesHtml(data.badges);
    const color = sanitizeColor(data.color, '#ffffff');
    const safeUsername = escapeHtml(data.username || '');
    const parsedText = parseMessage(data.message || '', data.nativeEmotes);

    // A quién contesta, en una línea; los emotes de Kick quedan con su nombre
    const reply = data.replyTo;
    const replyHtml = reply
        ? `<div class="msg-reply">↪ @${escapeHtml(reply.username)}: ${escapeHtml(String(reply.message || '').replace(/\[emote:\d+:([^\]\s]+)\]/g, ':$1:'))}</div>`
        : '';

    messageEl.innerHTML = `
        <div class="msg-meta">
            ${iconHtml}
            ${badgesHtml}
        </div>
        <div class="msg-body">
            ${replyHtml}
            <span class="msg-user" style="color:${color}">${safeUsername}</span>
            <span class="msg-text">${parsedText}</span>
        </div>
    `;

    const isAtBottom = (window.innerHeight + Math.ceil(window.scrollY)) >= document.body.offsetHeight - 50;
    chatContainer.appendChild(messageEl);

    if (isOBS) {
        window.scrollTo({ top: document.body.scrollHeight, behavior: 'smooth' });
        while (chatContainer.children.length > MAX_MESSAGES) chatContainer.removeChild(chatContainer.firstChild);

        setTimeout(() => {
            if (chatContainer.contains(messageEl)) {
                messageEl.classList.remove('animate-slide-in');
                messageEl.classList.add('animate-fade-out');
                setTimeout(() => {
                    if (chatContainer.contains(messageEl)) chatContainer.removeChild(messageEl);
                }, 500);
            }
        }, 20000);
    } else {
        if (isAtBottom && !old) window.scrollTo({ top: document.body.scrollHeight, behavior: 'smooth' });
        while (chatContainer.children.length > MAX_MESSAGES) chatContainer.removeChild(chatContainer.firstChild);
    }
}

// Inicialización
const configReady = loadConfig();
loadEmotes();


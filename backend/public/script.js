const socket = io();
const chatContainer = document.getElementById('chat-container');

// isOBS debe definirse PRIMERO antes de cualquier uso
const isOBS = navigator.userAgent.includes("OBS");

let activePlatforms = { kick: false, tiktok: false, twitch: false, youtube: false };
let emotes = {};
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
let sevenTvSetId = '01M3APXMJ6CTP8PF1A21RH1JW5';
let mentionKeyword = 'julkarr';

function escapeRegExp(string) {
    return string.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function isMention(message) {
    if (!mentionKeyword || typeof message !== 'string') return false;
    const pattern = mentionKeyword.toLowerCase() === 'julkarr'
        ? '(^|\\s)@?julkarr?([^\\w]|$)'
        : `(^|\\s)@?${escapeRegExp(mentionKeyword)}([^\\w]|$)`;
    return new RegExp(pattern, 'i').test(message);
}

async function loadConfig() {
    try {
        const response = await fetch('/api/config');
        if (response.ok) {
            const data = await response.json();
            if (data.sevenTvSetId) sevenTvSetId = data.sevenTvSetId;
            if (data.mentionKeyword) mentionKeyword = data.mentionKeyword;
        }
    } catch (e) {
        console.error("Error cargando configuración:", e);
    }
}

// ---- 7TV ----
async function load7TVEmotes() {
    if (!sevenTvSetId) return;
    try {
        const responseCustom = await fetch(`https://7tv.io/v3/emote-sets/${encodeURIComponent(sevenTvSetId)}`);
        const dataCustom = await responseCustom.json();
        if (dataCustom && dataCustom.emotes) {
            dataCustom.emotes.forEach(emote => {
                emotes[emote.name] = `https://cdn.7tv.app/emote/${emote.id}/2x.webp`;
            });
            console.log(`Cargados ${dataCustom.emotes.length} emotes del set personalizado.`);
        }
    } catch (e) {
        console.error("Error cargando emotes de 7TV:", e);
    }
}

// ---- PARSEAR MENSAJE ----
function parseMessage(message) {
    if (!message) return '';
    let safeMessage = escapeHtml(message);
    let words = safeMessage.split(' ');
    let parsedMessage = words.map(word => {
        if (emotes[word]) return `<img src="${emotes[word]}" class="emote" alt="${escapeHtml(word)}" />`;
        return word;
    }).join(' ');
    parsedMessage = parsedMessage.replace(/\[emote:(\d+):([a-zA-Z0-9_\-]+)\]/g, (match, id, name) => {
        return `<img src="https://files.kick.com/emotes/${id}/fullsize" class="emote" alt="${escapeHtml(name)}" />`;
    });
    return parsedMessage.trim();
}

// ---- BADGES ----
function getBadgesHtml(badges) {
    if (!badges || badges.length === 0) return '';
    let html = '';
    badges.sort((a, b) => (a.sort_order || 0) - (b.sort_order || 0));
    badges.forEach(badge => {
        if (badge.type === 'broadcaster') {
            html += `<svg width="18" height="18" viewBox="0 0 24 24" fill="none" xmlns="http://www.w3.org/2000/svg" style="background:#FF2C56;border-radius:3px;vertical-align:middle;margin-right:4px;padding:2px;"><path d="M17 10.5V7C17 6.45 16.55 6 16 6H4C3.45 6 3 6.45 3 7V17C3 17.55 3.45 18 4 18H16C16.55 18 17 17.55 17 17V13.5L21 17.5V6.5L17 10.5Z" fill="#FFF"/></svg>`;
        } else if (badge.type === 'moderator') {
            html += `<svg width="18" height="18" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg" style="vertical-align:middle;margin-right:4px;"><rect x="1" y="1" width="18" height="18" fill="#000" rx="1.5"/><path fill="#00E7DF" fill-rule="evenodd" clip-rule="evenodd" d="M17.88 1C18.5 1 19 1.5 19 2.13v15.75c0 .62-.5 1.12-1.12 1.12H2.13C1.5 19 1 18.5 1 17.88V2.13C1 1.5 1.5 1 2.13 1zm-7.76 1.68a.56.56 0 0 0-.8 0L5.7 6.31a.56.56 0 0 0 0 .8l.98.97c.22.21.57.21.8 0l.04-.05 1.32 1.33-5.83 5.83a1.25 1.25 0 0 0 1.77 1.77l5.83-5.84 1.33 1.33-.05.04a.56.56 0 0 0 0 .8l.97.97c.22.22.58.22.8 0l3.62-3.62a.56.56 0 0 0 0-.8l-.97-.97a.56.56 0 0 0-.8 0l-.04.04-1.32-1.32a1.25 1.25 0 0 0-1.77-1.77L11.05 4.5l.05-.05a.56.56 0 0 0 0-.8z"/></svg>`;
        } else if (badge.type === 'vip') {
            html += `<svg width="18" height="18" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg" style="vertical-align:middle;margin-right:4px;"><rect x="1" y="1" width="18" height="18" fill="#000" rx="1.5"/><path fill="#FBB800" fill-rule="evenodd" clip-rule="evenodd" d="M17.88 1C18.5 1 19 1.5 19 2.13v15.75c0 .62-.5 1.12-1.12 1.12H2.13C1.5 19 1 18.5 1 17.88V2.13C1 1.5 1.5 1 2.13 1zm-7.9 2.81a.6.6 0 0 0-.53.32L6.53 9.45 3 7.69a.6.6 0 0 0-.64.07.6.6 0 0 0-.22.62l1.44 6.75q.04.22.21.36a.6.6 0 0 0 .4.13h11.58a.6.6 0 0 0 .38-.13.6.6 0 0 0 .22-.36l1.49-6.75a.6.6 0 0 0-.22-.64.6.6 0 0 0-.65-.06l-3.56 1.77-2.92-5.32a1 1 0 0 0-.23-.23 1 1 0 0 0-.3-.09"/></svg>`;
        } else if (badge.badge_type === 'subscriber') {
            html += `<span class="badge" style="background:#53fc18;color:black;padding:2px 4px;border-radius:4px;font-size:10px;font-weight:bold;">SUB</span>`;
        } else if (badge.image_url) {
            html += `<img src="${escapeHtml(badge.image_url)}" class="badge-img" alt="${escapeHtml(badge.name || '')}" style="height:18px;vertical-align:middle;margin-right:4px;" />`;
        } else if (badge.type === 'moderator_tiktok') {
            html += `<span class="badge" style="background:#00f2fe;color:black;padding:2px 4px;border-radius:4px;font-size:10px;font-weight:bold;">MOD</span>`;
        } else if (badge.type === 'broadcaster_twitch') {
            html += `<span class="badge" style="background:#e91916;color:white;padding:2px 4px;border-radius:4px;font-size:10px;font-weight:bold;">STREAMER</span>`;
        } else if (badge.type === 'moderator_twitch') {
            html += `<span class="badge" style="background:#00ad03;color:white;padding:2px 4px;border-radius:4px;font-size:10px;font-weight:bold;">MOD</span>`;
        } else if (badge.type === 'vip_twitch') {
            html += `<span class="badge" style="background:#e005b9;color:white;padding:2px 4px;border-radius:4px;font-size:10px;font-weight:bold;">VIP</span>`;
        } else if (badge.type === 'moderator_youtube') {
            html += `<span class="badge" style="background:#5e84f1;color:white;padding:2px 4px;border-radius:4px;font-size:10px;font-weight:bold;">MOD</span>`;
        } else if (badge.type === 'owner_youtube') {
            html += `<span class="badge" style="background:#ffd600;color:black;padding:2px 4px;border-radius:4px;font-size:10px;font-weight:bold;">OWNER</span>`;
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
        msg.classList.add('chat-message');
        msg.innerHTML = `<span style="color:#00f2fe;font-weight:bold;">✨ MultiChat de Uplifto 🦭 conectado y esperando mensajes...</span>`;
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
    const safeColor = sanitizeColor(data.color, '#00f2fe');
    alertEl.style.borderColor = safeColor;
    const safeTitle = escapeHtml(data.title || '');
    const safeUser = escapeHtml(data.username || '');
    const imgHtml = data.imageUrl ? `<img src="${escapeHtml(data.imageUrl)}" alt="Gift">` : '';
    alertEl.innerHTML = `
        ${imgHtml}
        <div class="alert-title" style="color:${safeColor}">${safeTitle}</div>
        <div class="alert-user">${safeUser}</div>
    `;
    chatContainer.appendChild(alertEl);
    window.scrollTo(0, document.body.scrollHeight);
    setTimeout(() => {
        alertEl.classList.add('fade-out');
        setTimeout(() => alertEl.remove(), 1000);
    }, 10000);
});

// ---- SOCKET: MENSAJES ----
socket.on('chat_message', (data) => {
    const messageEl = document.createElement('div');
    // base styling via Tailwind
    messageEl.className = 'chat-message flex items-start mb-3 animate-slide-in w-full drop-shadow-md';

    // Resaltar si mencionan la palabra clave configurada
    if (isMention(data.message) && !isOBS) {
        messageEl.classList.add('mention-highlight', 'p-2');
    }

    const activeCount = ['kick', 'tiktok', 'twitch', 'youtube'].filter(p => activePlatforms[p]).length;
    const hiddenClass = activeCount > 1 ? '' : 'hidden';

    let iconHtml = '';
    if (data.platform === 'kick') {
        iconHtml = `<img src="https://kick.com/favicon.ico" class="platform-icon ${hiddenClass} mt-1 rounded-sm" alt="Kick" />`;
    } else if (data.platform === 'tiktok') {
        iconHtml = `<img src="https://www.tiktok.com/favicon.ico" class="platform-icon ${hiddenClass} mt-1 rounded-sm" alt="TikTok" />`;
    } else if (data.platform === 'twitch') {
        iconHtml = `<img src="https://static.twitchcdn.net/assets/favicon-32-e29e246c157142c94346.png" class="platform-icon ${hiddenClass} mt-1 rounded-sm" alt="Twitch" />`;
    } else if (data.platform === 'youtube') {
        iconHtml = `<img src="https://www.youtube.com/favicon.ico" class="platform-icon ${hiddenClass} mt-1 rounded-sm" alt="YouTube" />`;
    }

    const badgesHtml = getBadgesHtml(data.badges);
    const color = sanitizeColor(data.color, '#ffffff');
    const safeUsername = escapeHtml(data.username || '');
    const parsedText = parseMessage(data.message || '');

    messageEl.innerHTML = `
        <div class="flex-shrink-0 flex items-center mt-1 mr-1">
            ${iconHtml}
            ${badgesHtml}
        </div>
        <div class="leading-relaxed text-lg flex-1">
            <span class="font-extrabold mr-2 tracking-wide" style="color:${color}">${safeUsername}:</span>
            <span class="font-medium text-gray-100">${parsedText}</span>
        </div>
    `;

    const isAtBottom = (window.innerHeight + Math.ceil(window.scrollY)) >= document.body.offsetHeight - 50;
    chatContainer.appendChild(messageEl);

    if (isOBS) {
        window.scrollTo({ top: document.body.scrollHeight, behavior: 'smooth' });
        if (chatContainer.children.length > 50) chatContainer.removeChild(chatContainer.firstChild);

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
        if (isAtBottom) window.scrollTo({ top: document.body.scrollHeight, behavior: 'smooth' });
        if (chatContainer.children.length > 1000) chatContainer.removeChild(chatContainer.firstChild);
    }
});

// Inicialización
loadConfig().then(() => {
    load7TVEmotes();
});


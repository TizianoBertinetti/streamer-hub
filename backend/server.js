const express = require('express');
const http = require('http');
const { Server } = require('socket.io');
const { TikTokLiveConnection } = require('tiktok-live-connector');
const tmi = require('tmi.js');
const { LiveChat } = require('youtube-chat');
const Pusher = require('pusher-js');
const crypto = require('crypto');
const { createKickEvents } = require('./kick_events');
const { createKickOfficial } = require('./kick_official');
const { createKickRelay } = require('./kick_relay');
const { createPendingGiftBombs } = require('./gift_bombs');
const { formatAlert } = require('./alerts');
const { isAllowedOrigin, isAllowedHost, tokenMatches } = require('./origin');
const { sanitizeConfigUpdate } = require('./config_schema');
const axios = require('axios');
const fs = require('fs');
const path = require('path');

// Leer configuracin
const configPath = path.join(__dirname, 'config.json');
let config;
try {
  config = JSON.parse(fs.readFileSync(configPath, 'utf8'));
} catch (e) {
  config = { kickUsername: '', tiktokUsername: '', twitchUsername: '', youtubeId: '', mentionKeyword: '' };
}
// Las menciones se configuran en la app (vacío = los nombres de las cuentas).
if (!config.mentionKeyword) config.mentionKeyword = '';

// Herramientas con fuente de navegador: cada una tiene su propio puerto (ver tools.json).
// Los puertos elegidos por el usuario van en config.ports; si falta uno se usa defaultPort.
const TOOLS = JSON.parse(fs.readFileSync(path.join(__dirname, 'tools.json'), 'utf8'));

function toolPort(toolId) {
    const ports = config.ports || {};
    // "port" suelto es el formato viejo de config.json (solo existía el MultiChat)
    const legacy = toolId === 'multichat' ? config.port : undefined;
    return Number(ports[toolId] || legacy || TOOLS[toolId].defaultPort);
}

// Un servidor HTTP + Socket.IO por herramienta. io.emit avisa a todos, así la app de
// escritorio (conectada al MultiChat) habla con videoshare (OBS) aunque estén en otro puerto.
const ioServers = [];
const io = {
    emit: (...args) => {
        if (args[0] === 'chat_message') rememberChat(args[1]);
        ioServers.forEach(s => s.emit(...args));
    }
};

// Últimos mensajes del chat: se guardan para que el chat de la app no arranque vacío al reabrirla
// o al reiniciar el servidor (el overlay de OBS no los usa: ahí los mensajes se van solos)
const chatHistoryPath = path.join(__dirname, 'chat_history.json');
const CHAT_HISTORY_MAX = 200;
let chatHistory = [];
let chatHistoryTimer = null;
try {
    const saved = JSON.parse(fs.readFileSync(chatHistoryPath, 'utf8'));
    if (Array.isArray(saved)) chatHistory = saved.filter(m => m && Date.now() - m.t < 12 * 3600 * 1000);
} catch (e) { /* todavía no hay historial */ }

function rememberChat(msg) {
    if (!msg || typeof msg !== 'object') return;
    chatHistory.push({ ...msg, t: Date.now() });
    if (chatHistory.length > CHAT_HISTORY_MAX) chatHistory.splice(0, chatHistory.length - CHAT_HISTORY_MAX);
    if (chatHistoryTimer) return;
    chatHistoryTimer = setTimeout(() => {
        chatHistoryTimer = null;
        fs.writeFile(chatHistoryPath, JSON.stringify(chatHistory), () => {});
    }, 5000);
}

function recentChat() {
    const minutes = Number(config && config.chatHistoryMinutes);
    const span = (Number.isFinite(minutes) ? minutes : 30) * 60000;
    return span > 0 ? chatHistory.filter(m => Date.now() - m.t < span) : [];
}

// Solo las páginas de la propia app (y la app de escritorio) pueden hablar con el servidor: ver origin.js
function originOk(origin) {
    return isAllowedOrigin(origin, Object.keys(TOOLS).map(toolPort));
}

function hostOk(host) {
    return isAllowedHost(host, Object.keys(TOOLS).map(toolPort));
}

// Token de sesión: lo genera la app de escritorio y lo pasa al lanzar Node. Sin él (node server.js a
// mano) se inventa uno al azar: los overlays andan, pero nadie puede mandar eventos que salgan al aire.
const HUB_TOKEN = process.env.HUB_TOKEN || crypto.randomBytes(32).toString('hex');
if (!process.env.HUB_TOKEN) {
    console.warn('[Sistema] Sin HUB_TOKEN: abrí el servidor desde la app para poder mandar alertas y videos');
}

// Lo único que pueden mandar los overlays de OBS (no tienen el token)
const OVERLAY_EVENTS = new Set(['videoshare_ended', 'aichar_done', 'aichar_claim']);

const toolApps = {};
for (const [toolId, tool] of Object.entries(TOOLS)) {
    const toolApp = express();
    toolApp.use((req, res, next) => {
        if (!hostOk(req.headers.host)) {
            console.warn(`[Sistema] Pedido rechazado para el host ${req.headers.host} (${req.method} ${req.path})`);
            return res.status(403).end();
        }
        if (req.method === 'GET' || req.method === 'HEAD') return next();
        if (originOk(req.headers.origin) && tokenMatches(req.headers['x-hub-token'], HUB_TOKEN)) return next();
        console.warn(`[Sistema] Pedido rechazado desde ${req.headers.origin} (${req.method} ${req.path})`);
        res.status(403).end();
    });
    toolApp.use(express.json());
    toolApp.use(express.static(path.join(__dirname, tool.publicDir)));
    // Estilo compartido de los overlays (mismo diseño que la app de escritorio)
    toolApp.use('/shared', express.static(path.join(__dirname, 'public_shared')));
    toolApps[toolId] = toolApp;
}
const app = toolApps.multichat;  // la API de config vive en el puerto del MultiChat

// Por qué no conecta cada plataforma ('' = sin problema): la app lo muestra al lado del estado
const platformErrors = { kick: '', tiktok: '', twitch: '', youtube: '' };

let platformStatus = {
  kick: false,
  tiktok: false,
  twitch: false,
  youtube: false,
  errors: platformErrors,
};

function setPlatformError(platform, message) {
    platformErrors[platform] = String(message || '').slice(0, 160);
    emitStatus();
}

// Variables para guardar las conexiones activas
let activeConnections = {
    tiktok: null,
    kick: null,
    twitch: null,
    youtube: null
};

// Reintentos con backoff (30s creciente hasta 5 min) para TikTok y YouTube
const retryTimers = {
    tiktok: null,
    youtube: null
};
const retryDelays = {
    tiktok: 30000,
    youtube: 30000
};
const lastUsernames = {
    kick: config.kickUsername || '',
    tiktok: config.tiktokUsername || '',
    youtube: config.youtubeId || ''
};

function clearRetry(platform) {
    if (retryTimers[platform]) {
        clearTimeout(retryTimers[platform]);
        retryTimers[platform] = null;
    }
}

function scheduleRetry(platform, reason) {
    if (retryTimers[platform]) return; // Evitar timers duplicados

    const username = platform === 'tiktok' ? config.tiktokUsername : config.youtubeId;
    if (!username) return;

    const delay = retryDelays[platform];
    retryDelays[platform] = Math.min(retryDelays[platform] * 2, 300000); // 30s creciente hasta 5 min

    const tag = platform === 'tiktok' ? '[TikTok]' : '[YouTube]';
    const reasonMsg = reason ? `${reason}. ` : '';
    setPlatformError(platform, `${reason || 'Sin conexión'}. Reintenta en ${Math.round(delay / 1000)} s.`);
    console.log(`${tag} ${reasonMsg}Reintentando conexión en ${Math.round(delay / 1000)}s...`);

    retryTimers[platform] = setTimeout(() => {
        retryTimers[platform] = null;
        const currentTarget = platform === 'tiktok' ? config.tiktokUsername : config.youtubeId;
        if (!currentTarget) return;
        console.log(`${tag} Reintentando conexión con ${currentTarget}...`);
        if (platform === 'tiktok') {
            connectTikTok();
        } else {
            connectYouTube();
        }
    }, delay);
}

// Cargar ajustes de alertas desde hub_settings.json (app desktop)
const hubSettingsPath = path.join(__dirname, '..', 'hub_settings.json');
function getAlertsConfig() {
    try {
        if (fs.existsSync(hubSettingsPath)) {
            const data = JSON.parse(fs.readFileSync(hubSettingsPath, 'utf8'));
            if (data && data.alerts) {
                if (typeof data.alerts.enabled !== 'boolean') {
                    data.alerts.enabled = true;
                }
                return data.alerts;
            }
        }
    } catch (e) {
        console.error('[Alertas] Error leyendo hub_settings.json:', e.message);
    }
    return {
        enabled: true,
        duration: 5,
        volume: 80,
        sound_enabled: true,
        sound_file: 'alert.wav',
        min_gift_amount: 1,
        min_bits_amount: 1,
        types: {
            follow: true,
            sub: true,
            resub: true,
            gift: true,
            bits: true,
            raid: true,
            other: true
        },
        platforms: {
            kick: true,
            tiktok: true,
            twitch: true,
            youtube: true
        }
    };
}

// Emotes de 7TV: los carga la app de escritorio (emotes.py) en emotes_cache.json
const emotesCachePath = path.join(__dirname, '..', 'emotes_cache.json');
let emotesCache = { mtime: 0, map: {} };
function getEmoteMap() {
    try {
        const mtime = fs.statSync(emotesCachePath).mtimeMs;
        if (mtime !== emotesCache.mtime) {
            const data = JSON.parse(fs.readFileSync(emotesCachePath, 'utf8'));
            const map = {};
            for (const [name, info] of Object.entries(data.emotes || {})) {
                if (info && typeof info.url === 'string' && /^https:\/\//.test(info.url)) map[name] = info.url;
            }
            emotesCache = { mtime, map };
        }
    } catch (e) {
        if (e.code !== 'ENOENT') console.error('[Emotes] Error leyendo emotes_cache.json:', e.message);
    }
    return emotesCache.map;
}

// Último estado de "Ahora suena", para los overlays que se conectan después
let nowPlayingState = null;
// Último estado de la mesa del casino (ídem)
let casinoState = null;
let chaosState = null;
// Último estado de Comunidad (encuestas, predicciones, metas y rankings)
let communityState = null;
// Último estado del Extensible (contador del subathon)
let subathonState = null;
// Personajes en escena de Personajes IA (imágenes, modelo Live2D, posición)
let aicharState = null;

const safeUrl = (u) => (typeof u === 'string' && /^(https:\/\/|data:image\/(png|jpeg|webp|gif);base64,)/.test(u)) ? u : '';
const clip = (v, n) => String(v == null ? '' : v).slice(0, n);
const POSITIONS = ['top-left', 'top-right', 'bottom-left', 'bottom-right', 'top', 'bottom', 'center'];

for (const toolApp of Object.values(toolApps)) {
    toolApp.get('/api/alerts-config', (req, res) => res.json(getAlertsConfig()));
    toolApp.get('/api/emotes', (req, res) => res.json(getEmoteMap()));
}

// Con el servidor andando, el único que escribe config.json es Node (la app le manda los cambios por la
// API). De una vez, a un temporal que después reemplaza al archivo: nunca queda a medias (A-3).
function writeConfig() {
    const tmp = configPath + '.tmp';
    fs.writeFileSync(tmp, JSON.stringify(config, null, 2));
    fs.renameSync(tmp, configPath);
}

// Rutas de la API
app.get('/api/config', (req, res) => res.json(config));
app.get('/api/status', (req, res) => res.json(platformStatus));

app.post('/api/config', (req, res) => {
    const update = sanitizeConfigUpdate(req.body);
    if (!update.ok) return res.status(400).json({ success: false, error: update.error });
    config = { ...config, ...update.value };
    writeConfig();
    res.json({ success: true });
    
    emitStatus(); // Notificar a los clientes del cambio de tema
    
    // Reconectar plataformas
    reconnectAllPlatforms();
});

// La app inicia o cierra la sesión de Kick en el relay oficial (la sesión no se guarda en config.json)
const RELAY_SESSION_RE = /^[A-Za-z0-9_-]{20,200}$/;
app.post('/api/kick-relay', (req, res) => {
    const body = req.body && typeof req.body === 'object' ? req.body : {};
    const url = String(body.url || '');
    const session = String(body.session || '');
    if ((url && !/^https:\/\/[\w.-]+(:\d+)?\/?$/.test(url)) || (session && !RELAY_SESSION_RE.test(session))) {
        return res.status(400).json({ success: false });
    }
    kickRelay.url = url;
    kickRelay.session = session;
    connectKick();
    res.json({ success: true });
});

// Filtros del chat en pantalla y minutos de historial: no tocan las conexiones, así que no reconectan
app.post('/api/chat-filters', (req, res) => {
    const body = req.body && typeof req.body === 'object' ? req.body : {};
    const f = body.chatFilters && typeof body.chatFilters === 'object' ? body.chatFilters : {};
    config.chatFilters = {
        hideCommands: !!f.hideCommands,
        hiddenUsers: String(f.hiddenUsers || '').slice(0, 2000),
        hiddenWords: String(f.hiddenWords || '').slice(0, 2000),
    };
    config.chatHistoryMinutes = Math.max(0, Math.min(720, Number(body.chatHistoryMinutes) || 0));
    writeConfig();
    io.emit('config_changed');
    res.json({ success: true });
});

// --- Funcin de Color Aleatorio ---
const stringToColor = (str) => {
    if (!str) return '#ffffff';
    let hash = 0;
    for (let i = 0; i < str.length; i++) hash = str.charCodeAt(i) + ((hash << 5) - hash);
    let color = '#';
    for (let i = 0; i < 3; i++) {
        let value = (hash >> (i * 8)) & 0xFF;
        color += ('00' + value.toString(16)).substr(-2);
    }
    return color;
};

// --- Alertas ---
// Un solo lugar arma cada evento: va al overlay de Alertas (stream_event) y, como aviso, al
// chat (chat_alert). Los dos llevan el tipo, así cada uno usa su sello.
function emitAlert(ev, { chat = true } = {}) {
    const event = formatAlert(ev);
    io.emit('stream_event', event);
    if (chat) io.emit('chat_alert', event);
}

// "ARS 1.000,50" / "$5.00" / "€ 5,00" -> número (para los mínimos y el orden)
function parseMoney(text) {
    const t = String(text || '').replace(/[^0-9.,]/g, '');
    const dec = Math.max(t.lastIndexOf('.'), t.lastIndexOf(','));
    const decimals = dec >= 0 ? t.length - dec - 1 : 0;
    // Uno o dos dígitos después del último separador: son decimales; tres: miles
    if (decimals > 0 && decimals <= 2) return parseFloat(t.slice(0, dec).replace(/[.,]/g, '') + '.' + t.slice(dec + 1)) || 0;
    return parseFloat(t.replace(/[.,]/g, '')) || 0;
}

// Twitch manda una alerta por cada sub de un regalo masivo: se muestra solo la del total
const pendingGiftBombs = createPendingGiftBombs();

// --- Manejo de Conexiones ---
function emitStatus() {
    io.emit('platform_status', platformStatus);
}

// 1. KICK
// Kick no depende de estar en vivo: si falla es la red o la API, así que reintenta rápido (5s hasta 1 min)
let kickRetryTimer = null;
let kickRetryDelay = 5000;
let kickAttempt = 0;

// Kick cambia cada tanto la clave de su chat (Pusher): se le pide la vigente, como hace su propia web.
// Si ese pedido falla, se usa la última conocida.
const KICK_PUSHER = { app_key: '34bf7a0ff419a2a775b9', cluster: 'us2' };
const KICK_UA = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)';

async function kickPusherCredentials(channelId) {
    try {
        const res = await axios.post(
            `https://web.kick.com/api/v1/realtime/channels/${channelId}/chat/connection`,
            { client: { id: crypto.randomUUID(), type: 'web' },
              capabilities: { accepted_providers: [{ provider: 'pusher' }] } },
            { headers: { 'User-Agent': KICK_UA, Accept: 'application/json' }, timeout: 10000 });
        const found = (res.data.data.connections || []).find((c) => c.provider === 'pusher');
        if (found && found.credentials.app_key && found.credentials.cluster) return found.credentials;
        console.error('[Kick] Kick no ofreció una conexión de chat conocida; se usa la última clave.');
    } catch (error) {
        console.error(`[Kick] No se pudo pedir la clave del chat (${error.message}); se usa la última conocida.`);
    }
    return KICK_PUSHER;
}

// Relay oficial de Kick (relay/ en este repo): la app lo configura al arrancar (KICK_RELAY_URL y
// KICK_RELAY_SESSION) o en caliente con POST /api/kick-relay al iniciar o cerrar sesión
const kickRelay = { url: process.env.KICK_RELAY_URL || '', session: process.env.KICK_RELAY_SESSION || '' };

function connectKickRelay() {
    const kick = createKickOfficial({ colorOf: stringToColor });
    const handle = { disconnect: () => relay.stop() };
    const relay = createKickRelay({
        url: kickRelay.url, session: kickRelay.session, log: (m) => console.log(m),
        onHello: ({ user }) => {
            if (activeConnections.kick !== handle || !user) return;
            platformStatus.kickUserId = user.id;
            emitStatus();
        },
        onEvent: (type, data) => {
            if (activeConnections.kick !== handle) return;
            const r = kick.translate(type, data);
            if (r.chat) io.emit('chat_message', r.chat);
            r.alerts.forEach(({ ev, chat }) => emitAlert(ev, { chat }));
        },
        onState: (ok, message) => {
            if (activeConnections.kick !== handle) return;
            platformStatus.kick = ok;
            platformErrors.kick = ok ? '' : String(message || '').slice(0, 160);
            emitStatus();
        },
    });
    activeConnections.kick = handle;
    console.log('[Kick] Conectando por el relay oficial');
    relay.start();
}

async function connectKick() {
    clearTimeout(kickRetryTimer);
    kickRetryTimer = null;
    const attempt = ++kickAttempt;

    if (activeConnections.kick) {
        activeConnections.kick.disconnect();
        activeConnections.kick = null;
    }
    platformErrors.kick = '';
    platformStatus.kick = false; emitStatus();

    // Con sesión en el relay oficial, Kick llega por ahí (API documentada); si no, por Pusher como antes
    if (kickRelay.url && kickRelay.session) {
        connectKickRelay();
        return;
    }

    const username = config.kickUsername;
    if (username !== lastUsernames.kick) {
        kickRetryDelay = 5000;
        lastUsernames.kick = username || '';
    }
    if (!username) return;

    try {
        const res = await axios.get(`https://kick.com/api/v1/channels/${encodeURIComponent(username)}`, {
            headers: { 'User-Agent': KICK_UA },
            timeout: 15000
        });
        // Mientras esperaba la respuesta se pidió otra conexión (cambio de usuario): esta ya no vale
        if (attempt !== kickAttempt) return;
        const chatroomId = res.data.chatroom.id;
        const channelId = res.data.id;

        const credentials = await kickPusherCredentials(channelId);
        if (attempt !== kickAttempt) return;
        const pusher = new Pusher(credentials.app_key, { cluster: credentials.cluster, forceTLS: true });
        activeConnections.kick = pusher;
        // Sin esto, una clave vencida deja a Kick «desconectado» sin decir por qué
        pusher.connection.bind('error', (err) => {
            if (activeConnections.kick !== pusher) return;
            const detail = (((err || {}).error || {}).data || {}).message || 'sin detalle';
            console.error(`[Kick] Error del chat: ${detail}`);
            setPlatformError('kick', `El chat de Kick rechazó la conexión (${detail}).`);
        });

        const channel = pusher.subscribe(`chatrooms.${chatroomId}.v2`);
        const rewardChannel = pusher.subscribe(`chatroom_${chatroomId}`); 
        // Follows y KICKs llegan por el canal del canal (no del chat)
        if (channelId) {
            pusher.subscribe(`channel.${channelId}`);
            pusher.subscribe(`channel_${channelId}`);
        }

        // Subs, regalos, raids, follows y KICKs -> alertas (ver kick_events.js)
        const kickEvents = createKickEvents();
        const unknownLogged = new Set();
        pusher.bind_global((eventName, data) => {
            if (activeConnections.kick !== pusher) return;
            try {
                kickEvents.toAlerts(eventName, data).forEach(({ ev, chat }) => emitAlert(ev, { chat }));
            } catch (e) {
                console.error(`[Kick] No se pudo leer el evento ${eventName}:`, e.message);
            }
            if (kickEvents.unknown(eventName) && !unknownLogged.has(eventName)) {
                unknownLogged.add(eventName);
                console.log(kickEvents.formatUnknown(eventName, data));
            }
        });
        
        channel.bind('pusher:subscription_succeeded', () => {
            kickRetryDelay = 5000;
            platformErrors.kick = '';
            platformStatus.kick = true;
            platformStatus.kickUserId = res.data.user_id;
            platformStatus.kickChatroomId = chatroomId;
            emitStatus();
        });

        rewardChannel.bind('RewardRedeemedEvent', (eventData) => {
            let data = eventData;
            if (typeof eventData === 'string') { try { data = JSON.parse(eventData); } catch(e){} }
            const msgText = data.user_input ? data.user_input : `*Canje: ${data.reward_title}*`;
            io.emit('chat_message', {
                platform: 'kick',
                username: data.username,
                color: data.reward_background_color || stringToColor(data.username),
                message: msgText,
                badges: [],
                type: 'reward',
                rewardTitle: data.reward_title || '',
                userInput: data.user_input || ''
            });
            emitAlert({
                type: 'other', platform: 'kick', username: data.username,
                title: `¡Canjeó ${data.reward_title}!`, message: data.user_input || ''
            }, { chat: false });
        });

        channel.bind('App\\Events\\ChatMessageEvent', (data) => {
            io.emit('chat_message', {
                platform: 'kick',
                username: data.sender.username,
                userId: data.sender.id,     // para moderar desde la app
                color: data.sender.identity.color || stringToColor(data.sender.username),
                message: data.content,
                badges: [...(data.sender.identity.badges || []), ...(data.sender.identity.badges_v2 || [])]
            });
        });

        pusher.connection.bind('state_change', (states) => {
            if (states.current === 'disconnected') {
                platformStatus.kick = false; emitStatus();
            }
        });

    } catch (error) {
        if (attempt !== kickAttempt) return;
        if (error.response && error.response.status === 404) {
            console.error(`[Kick] No existe el canal «${username}». Revisá el usuario en el Panel.`);
            setPlatformError('kick', `No existe el canal «${username}». Revisá el usuario.`);
            return;
        }
        const delay = kickRetryDelay;
        kickRetryDelay = Math.min(kickRetryDelay * 2, 60000);
        console.error(`[Kick] Error conectando: ${error.message}. Reintentando en ${Math.round(delay / 1000)}s...`);
        setPlatformError('kick', `No se pudo leer el canal (${error.message}). Reintenta en ${Math.round(delay / 1000)} s.`);
        kickRetryTimer = setTimeout(connectKick, delay);
    }
}

// 2. TIKTOK
function connectTikTok() {
    clearRetry('tiktok');

    if (config.tiktokUsername !== lastUsernames.tiktok) {
        retryDelays.tiktok = 30000;
        lastUsernames.tiktok = config.tiktokUsername || '';
    }

    if (activeConnections.tiktok) {
        try { 
            activeConnections.tiktok.removeAllListeners();
            activeConnections.tiktok.disconnect(); 
        } catch(e){}
        activeConnections.tiktok = null;
    }
    platformErrors.tiktok = '';
    platformStatus.tiktok = false; emitStatus();

    if (!config.tiktokUsername) return;

    let tiktokLiveConnection = new TikTokLiveConnection(config.tiktokUsername, {});
    activeConnections.tiktok = tiktokLiveConnection;
    const currentConn = tiktokLiveConnection;

    tiktokLiveConnection.connect().then(() => {
        if (activeConnections.tiktok !== currentConn) return;
        platformErrors.tiktok = '';
        platformStatus.tiktok = true; emitStatus();
        retryDelays.tiktok = 30000;
    }).catch(err => {
        if (activeConnections.tiktok !== currentConn) return;
        platformStatus.tiktok = false; emitStatus();
        scheduleRetry('tiktok', err && err.message ? err.message : 'No se pudo conectar (¿streamer offline?)');
    });

    tiktokLiveConnection.on('chat', data => {
        const badges = [];
        if (data.user && data.user.userRole === 1) badges.push({ type: 'moderator_tiktok' });
        if (data.user && (data.user.isSubscriber || (data.user.badgeList && data.user.badgeList.some(b => (b.name||b.type||'').toLowerCase().includes('sub'))))) {
            badges.push({ type: 'subscriber_tiktok' });
        }
        
        io.emit('chat_message', {
            platform: 'tiktok',
            username: data.user ? data.user.displayId : 'usuario',
            color: data.user ? stringToColor(data.user.displayId) : '#ffffff',
            message: data.content || '',
            badges: badges
        });
    });
    
    // Alertas de Regalos
    tiktokLiveConnection.on('gift', data => {
        // Ignorar combos en curso para no spamear, solo enviar cuando termina el combo
        if (data.giftType === 1 && !data.repeatEnd) return;
        
        const username = data.user ? data.user.displayId : 'Alguien';
        const title = `¡Envió ${data.repeatCount}x ${data.giftName}!`;
        const imageUrl = data.giftPictureUrl || '';

        emitAlert({
            type: 'gift', platform: 'tiktok', username, amount: Number(data.repeatCount) || 1, title, imageUrl
        });
    });

    tiktokLiveConnection.on('follow', data => {
        const username = data.user ? data.user.displayId : 'Alguien';
        emitAlert({
            type: 'follow', platform: 'tiktok', username, title: '¡Comenzó a seguir en TikTok!',
            imageUrl: (data.user && data.user.profilePictureUrl) || ''
        }, { chat: false });
    });

    tiktokLiveConnection.on('subscribe', data => {
        const username = data.user ? data.user.displayId : 'Alguien';
        const title = '¡Se suscribió en TikTok!';
        const imageUrl = (data.user && data.user.profilePictureUrl) || '';
        emitAlert({ type: 'sub', platform: 'tiktok', username, title, imageUrl });
    });

    tiktokLiveConnection.on('streamEnd', () => {
        if (activeConnections.tiktok !== currentConn) return;
        platformStatus.tiktok = false; emitStatus();
        scheduleRetry('tiktok', 'Directo finalizado');
    });
    tiktokLiveConnection.on('disconnected', () => { 
        if (activeConnections.tiktok !== currentConn) return;
        platformStatus.tiktok = false; 
        emitStatus(); 
        scheduleRetry('tiktok', 'Desconectado');
    });
}

// 3. TWITCH
function connectTwitch() {
    if (activeConnections.twitch) {
        try {
            activeConnections.twitch.removeAllListeners();
            activeConnections.twitch.disconnect();
        } catch (e) {
            console.error('[Twitch] Error desconectando:', e);
        }
        activeConnections.twitch = null;
    }
    platformErrors.twitch = '';
    platformStatus.twitch = false; emitStatus();

    if (!config.twitchUsername) return;

    const client = new tmi.Client({ channels: [ config.twitchUsername ] });
    activeConnections.twitch = client;

    client.connect().catch((err) => {
        console.error('[Twitch] No se pudo conectar:', err);
        if (activeConnections.twitch === client) setPlatformError('twitch', `No se pudo conectar (${err && err.message ? err.message : err}).`);
    });

    client.on('connected', () => { platformErrors.twitch = ''; platformStatus.twitch = true; emitStatus(); });
    client.on('disconnected', () => { platformStatus.twitch = false; emitStatus(); });

    client.on('message', (channel, tags, message, self) => {
        const badges = [];
        if (tags.badges) {
            if (tags.badges.broadcaster) badges.push({ type: 'broadcaster_twitch' });
            if (tags.badges.moderator) badges.push({ type: 'moderator_twitch' });
            if (tags.badges.vip) badges.push({ type: 'vip_twitch' });
            if (tags.badges.subscriber || tags.badges.founder || tags.subscriber) badges.push({ type: 'subscriber_twitch' });
        }

        // Las posiciones de tags.emotes cuentan caracteres Unicode, no unidades UTF-16
        const nativeEmotes = {};
        if (tags.emotes) {
            const chars = Array.from(message);
            for (const [id, ranges] of Object.entries(tags.emotes)) {
                const [start, end] = String(ranges[0]).split('-').map(Number);
                const name = chars.slice(start, end + 1).join('');
                if (name) nativeEmotes[name] = `https://static-cdn.jtvnw.net/emoticons/v2/${encodeURIComponent(id)}/default/dark/2.0`;
            }
        }

        io.emit('chat_message', {
            platform: 'twitch',
            username: tags['display-name'] || tags.username,
            color: tags.color || stringToColor(tags.username),
            message: message,
            badges: badges,
            nativeEmotes: nativeEmotes
        });
    });
    
    // Alertas de Twitch
    client.on("subscription", (channel, username, method, message, userstate) => {
        emitAlert({ type: 'sub', platform: 'twitch', username, title: '¡Se suscribió en Twitch!', message: message || '' });
    });
    client.on("resub", (channel, username, months, message, userstate, methods) => {
        const total = Number(userstate && userstate['msg-param-cumulative-months']) || Number(months) || 1;
        emitAlert({
            type: 'resub', platform: 'twitch', username, amount: total,
            title: `¡${total} meses de suscripción!`, message: message || ''
        });
    });
    client.on("cheer", (channel, userstate, message) => {
        const bits = Number(userstate.bits) || 0;
        // El mensaje trae los "Cheer100" que forman los bits: se sacan para dejar solo el texto
        const text = String(message || '').replace(/\b[a-z]+\d+\b/gi, '').replace(/\s+/g, ' ').trim();
        emitAlert({
            type: 'bits', platform: 'twitch', username: userstate['display-name'] || userstate.username,
            amount: bits, title: `¡Envió ${bits} bits!`, message: text
        });
    });
    client.on("submysterygift", (channel, username, numbOfSubs, methods, userstate) => {
        const n = Number(numbOfSubs) || 1;
        pendingGiftBombs.add(username, n);
        emitAlert({ type: 'gift', platform: 'twitch', username, amount: n, title: `¡Regaló ${n} suscripciones a la comunidad!` });
    });
    client.on("subgift", (channel, username, streakMonths, recipient, methods, userstate) => {
        if (pendingGiftBombs.consume(username)) {   // parte de un regalo masivo ya anunciado
            return;
        }
        emitAlert({ type: 'gift', platform: 'twitch', username, amount: 1, title: `¡Regaló una suscripción a ${recipient}!` });
    });
    client.on("raided", (channel, username, viewers) => {
        const n = Number(viewers) || 0;
        emitAlert({ type: 'raid', platform: 'twitch', username, amount: n, title: `¡Raid de ${n} espectadores!` });
    });
}

// 4. YOUTUBE
function connectYouTube() {
    clearRetry('youtube');

    if (config.youtubeId !== lastUsernames.youtube) {
        retryDelays.youtube = 30000;
        lastUsernames.youtube = config.youtubeId || '';
    }

    if (activeConnections.youtube) {
        try {
            activeConnections.youtube.removeAllListeners();
            activeConnections.youtube.stop();
        } catch(e) {}
        activeConnections.youtube = null;
    }
    platformErrors.youtube = '';
    platformStatus.youtube = false; emitStatus();

    if (!config.youtubeId) return;

    const isHandle = config.youtubeId.startsWith('@');
    const liveChat = isHandle 
        ? new LiveChat({ handle: config.youtubeId }) 
        : new LiveChat({ channelId: config.youtubeId }); // YouTube Chat lib usually uses channelId or liveId

    activeConnections.youtube = liveChat;
    const currentConn = liveChat;

    liveChat.on('start', (liveId) => {
        if (activeConnections.youtube !== currentConn) return;
        platformErrors.youtube = '';
        platformStatus.youtube = true; emitStatus();
        retryDelays.youtube = 30000;
    });

    liveChat.on('error', (err) => {
        if (activeConnections.youtube !== currentConn) return;
        platformStatus.youtube = false; emitStatus();
        scheduleRetry('youtube', err && err.message ? err.message : 'Error en la conexión');
    });

    liveChat.on('end', () => {
        if (activeConnections.youtube !== currentConn) return;
        platformStatus.youtube = false; emitStatus();
        scheduleRetry('youtube', 'Directo finalizado');
    });

    liveChat.on('chat', (chatItem) => {
        const badges = [];
        if (chatItem.isModerator) badges.push({ type: 'moderator_youtube' });
        if (chatItem.isOwner) badges.push({ type: 'owner_youtube' });
        if (chatItem.isSponsor) badges.push({ type: 'subscriber_youtube' });

        // Youtube envia un array de texto y emojis (message)
        let text = '';
        const nativeEmotes = {};
        chatItem.message.forEach(item => {
            if (item.text) text += item.text;
            if (item.emojiText) {
                text += ` ${item.emojiText} `;
                if (item.isCustomEmoji && item.url) nativeEmotes[item.emojiText] = item.url;
            }
        });

        io.emit('chat_message', {
            platform: 'youtube',
            username: chatItem.author.name,
            color: stringToColor(chatItem.author.name),
            message: text,
            badges: badges,
            nativeEmotes: nativeEmotes
        });

        // Eventos de Super Chat, Super Stickers y Membresías en YouTube
        if (chatItem.superchat) {
            const amountStr = String(chatItem.superchat.amount || '').trim();
            const sticker = chatItem.superchat.sticker && chatItem.superchat.sticker.url;
            emitAlert({
                type: 'donation', platform: 'youtube', username: chatItem.author.name,
                amount: parseMoney(amountStr) || 1, amountText: amountStr,
                title: sticker ? '¡Envió un Super Sticker!' : '¡Envió un Super Chat!',
                message: text.trim(), imageUrl: sticker ? (sticker.startsWith('//') ? 'https:' + sticker : sticker) : ''
            });
        } else if (chatItem.isMembership) {
            emitAlert({ type: 'sub', platform: 'youtube', username: chatItem.author.name, title: '¡Se hizo miembro del canal!' });
        }
    });

    liveChat.start().catch(err => {
        if (activeConnections.youtube !== currentConn) return;
        console.error('[YouTube] No se pudo conectar:', err.message);
        platformStatus.youtube = false; emitStatus();
        scheduleRetry('youtube', err && err.message ? err.message : 'No se pudo conectar (¿streamer offline?)');
    });
}

// Reconexión Global
function reconnectAllPlatforms() {
    console.log('[Sistema] Reconectando plataformas...');
    connectKick();
    connectTikTok();
    connectTwitch();
    connectYouTube();
}

function onSocketConnection(socket) {
    // La app de escritorio se conecta con el token; los overlays, sin él, solo escuchan (salvo OVERLAY_EVENTS)
    const trusted = tokenMatches(socket.handshake.auth && socket.handshake.auth.token, HUB_TOKEN);
    let warned = false;
    const on = (event, handler) => socket.on(event, (...args) => {
        if (trusted || OVERLAY_EVENTS.has(event)) return handler(...args);
        if (!warned) console.warn(`[Sistema] Evento "${event}" ignorado: la conexión no es de la app`);
        warned = true;
    });

    socket.emit('platform_status', platformStatus);
    socket.emit('chat_history', recentChat());
    socket.emit('alerts_config', getAlertsConfig());
    if (nowPlayingState) socket.emit('nowplaying_state', nowPlayingState);
    if (casinoState) socket.emit('casino_state', casinoState);
    if (chaosState) socket.emit('chaos_state', chaosState);
    if (communityState) socket.emit('community_state', communityState);
    if (subathonState) socket.emit('subathon_state', subathonState);
    if (aicharState) socket.emit('aichar_state', aicharState);

    // Alertas: la app manda los ajustes nuevos y el overlay los aplica en caliente
    on('update_alerts_config', (newConfig) => {
        io.emit('alerts_config', newConfig || getAlertsConfig());
    });

    // Alerta de prueba enviada desde la app de escritorio
    on('test_stream_event', (eventData) => {
        const ev = eventData && typeof eventData === 'object' ? eventData : {};
        emitAlert({
            type: ev.type || 'sub', platform: ev.platform || 'twitch', username: ev.username || 'UsuarioDePrueba',
            amount: ev.amount, amountText: ev.amountText, title: ev.title || `¡Evento de prueba: ${ev.type}!`,
            message: ev.message, imageUrl: ev.imageUrl
        });
    });

    // Donaciones importadas por la app (Streamlabs, StreamElements): entran como una alerta más
    on('external_stream_event', (eventData) => {
        const ev = eventData && typeof eventData === 'object' ? eventData : {};
        if (!['streamlabs', 'streamelements'].includes(ev.platform)) return;
        emitAlert({
            type: 'donation', platform: ev.platform, username: ev.username, amount: ev.amount,
            amountText: ev.amountText, title: ev.title || `¡Donó ${ev.amountText || ''}!`, message: ev.message
        });
    });

    // VideoShare: la app de escritorio manda órdenes y videoshare (OBS) avisa cuando termina.
    // Dos canales: 'video' (se ve) y 'music' (canciones pedidas, solo suenan).
    const channelOf = (data) => (data && data.channel === 'music' ? 'music' : 'video');
    on('videoshare_play', (video) => {
        const validId = video && (
            (video.type === 'youtube' && /^[A-Za-z0-9_-]{11}$/.test(video.id)) ||
            (video.type === 'tiktok' && /^\d+$/.test(video.id)));
        if (!validId) return;
        const num = (v, max) => Math.min(max, Math.max(0, Math.floor(Number(v) || 0)));
        io.emit('videoshare_play', {
            channel: channelOf(video),
            type: video.type, id: video.id, user: String(video.user || '').slice(0, 60), playId: video.playId,
            title: String(video.title || '').slice(0, 200),
            start: num(video.start, 86400), limit: num(video.limit, 86400),
            tag: ['always', 'start', 'never'].includes(video.tag) ? video.tag : 'always',
            tagSeconds: num(video.tagSeconds, 600), volume: num(video.volume, 100), fade: video.fade !== false,
            // TikTok y Shorts: forma del cuadro (sin esto la página los muestra a pantalla entera)
            vertical: ['center', 'left', 'right', 'full'].includes(video.vertical) ? video.vertical : '',
            aspect: Math.min(2.4, Math.max(0.4, Number(video.aspect) || 0.5625)),
            // Música y video a la vez: si se mezclan y a cuánto baja la música mientras suena un video
            overlap: video.overlap !== false, duck: num(video.duck, 100)
        });
    });
    on('videoshare_stop', (data) => io.emit('videoshare_stop', { channel: channelOf(data) }));
    on('videoshare_pause', (data) => io.emit('videoshare_pause', { channel: channelOf(data) }));
    on('videoshare_resume', (data) => io.emit('videoshare_resume', { channel: channelOf(data) }));
    on('videoshare_volume', (data) => io.emit('videoshare_volume', {
        channel: channelOf(data),
        volume: Math.min(100, Math.max(0, Math.floor(Number(data && data.volume) || 0)))
    }));
    on('videoshare_ended', (data) => io.emit('videoshare_ended', data));

    // Kick Plays: la app manda los comandos ejecutados y los votos; el overlay (OBS) los muestra
    on('kickplays_event', (data) => {
        if (!data || typeof data !== 'object') return;
        io.emit('kickplays_event', {
            user: String(data.user || '').slice(0, 40),
            platform: String(data.platform || '').slice(0, 12),
            command: String(data.command || '').slice(0, 30),
            votes: Number(data.votes) || 0
        });
    });
    on('kickplays_state', (data) => {
        if (!data || typeof data !== 'object') return;
        io.emit('kickplays_state', data);
    });

    // Emotes: la app avisa que cambió la biblioteca de 7TV y pide los efectos del overlay
    on('emotes_updated', () => io.emit('emotes_updated'));
    on('emote_combo', (data) => {
        if (!data || !safeUrl(data.url)) return;
        io.emit('emote_combo', {
            phase: data.phase === 'end' ? 'end' : 'update', name: clip(data.name, 100), url: data.url,
            count: Math.max(0, Math.floor(Number(data.count) || 0)),
            position: POSITIONS.includes(data.position) ? data.position : 'bottom-left'
        });
    });
    on('emote_rain', (data) => {
        if (!data || !safeUrl(data.url)) return;
        io.emit('emote_rain', {
            name: clip(data.name, 100), url: data.url,
            amount: Math.min(150, Math.max(1, Math.floor(Number(data.amount) || 30))),
            style: data.style === 'rise' ? 'rise' : 'fall'
        });
    });

    // Chaos Mod: la app lleva las rondas; el overlay dibuja la votación y avisa cada efecto
    on('chaos_state', (data) => {
        if (!data || typeof data !== 'object' || JSON.stringify(data).length > 20000) return;
        chaosState = data;
        io.emit('chaos_state', data);
    });
    // Comunidad: la app lleva encuestas, predicciones, metas y rankings; los overlays dibujan
    on('community_state', (data) => {
        if (!data || typeof data !== 'object' || JSON.stringify(data).length > 60000) return;
        communityState = data;
        io.emit('community_state', data);
    });
    // Extensible: la app lleva el contador y manda el tiempo que queda; el overlay cuenta hacia atrás
    on('subathon_state', (data) => {
        if (!data || typeof data !== 'object' || JSON.stringify(data).length > 4000) return;
        subathonState = data;
        io.emit('subathon_state', data);
    });
    on('chaos_effect', (data) => {
        if (!data || typeof data !== 'object' || JSON.stringify(data).length > 2000) return;
        io.emit('chaos_effect', data);
    });

    // Casino: la app lleva la mesa y manda el estado completo; el overlay solo lo dibuja
    on('casino_state', (data) => {
        if (!data || typeof data !== 'object' || JSON.stringify(data).length > 20000) return;
        casinoState = data;
        io.emit('casino_state', data);
    });

    // Personajes IA: la app decide quién habla; el overlay reproduce la voz y avisa cuando termina
    const aicharAsset = (v) => {
        const p = clip(v, 300);
        return /^chars\/[\w\-. /]+$/.test(p) && !p.includes('..') ? p : '';
    };
    on('aichar_state', (data) => {
        if (!data || typeof data !== 'object' || !Array.isArray(data.characters)) return;
        aicharState = {
            subtitles: data.subtitles !== false,
            only_talking: data.only_talking !== false,
            characters: data.characters.slice(0, 12).map(c => ({
                id: clip(c.id, 40), name: clip(c.name, 60),
                kind: c.kind === 'live2d' ? 'live2d' : 'png',
                idle: aicharAsset(c.idle), talk: aicharAsset(c.talk), model: aicharAsset(c.model),
                mouth: /^[\w]{1,60}$/.test(c.mouth || '') ? c.mouth : 'ParamMouthOpenY',
                expressions: (Array.isArray(c.expressions) ? c.expressions : []).slice(0, 30).map(e => ({
                    name: clip(e && e.name, 40), idle: aicharAsset(e && e.idle), talk: aicharAsset(e && e.talk)
                })),
                position: ['left', 'center', 'right'].includes(c.position) ? c.position : 'right',
                height: Math.min(1080, Math.max(120, Math.floor(Number(c.height) || 480))),
                mirror: !!c.mirror, bounce: Math.min(300, Math.max(0, Math.floor(Number(c.bounce) || 0)))
            }))
        };
        io.emit('aichar_state', aicharState);
    });
    on('aichar_think', (data) => io.emit('aichar_think', { char: clip(data && data.char, 40) }));
    on('aichar_say', (data) => {
        if (!data || typeof data !== 'object') return;
        const audio = typeof data.audio === 'string' && /^speech\/[\w-]+\.(wav|mp3)$/.test(data.audio) ? data.audio : '';
        io.emit('aichar_say', {
            id: Math.floor(Number(data.id) || 0), char: clip(data.char, 40), text: clip(data.text, 1200),
            expression: clip(data.expression, 40), audio,
            duration: Math.min(120, Math.max(0, Number(data.duration) || 0)),
            volume: Math.min(1, Math.max(0, Number(data.volume ?? 1) || 0)),
            speed: Math.min(2, Math.max(0.5, Number(data.speed) || 1)), muted: !!data.muted
        });
    });
    on('aichar_stop', () => io.emit('aichar_stop'));
    on('aichar_done', (data) => io.emit('aichar_done', { id: Math.floor(Number(data && data.id) || 0) }));
    // Un overlay de un solo personaje avisa que lo muestra él (ver public_aichar/aichar.js)
    on('aichar_claim', (data) => io.emit('aichar_claim', { char: clip(data && data.char, 40) }));

    // Ahora suena: la app manda el tema y si se muestra; se guarda para los que entran después
    on('nowplaying_state', (data) => {
        if (!data || typeof data !== 'object') return;
        const t = data.track && typeof data.track === 'object' ? data.track : null;
        nowPlayingState = {
            track: t && {
                key: clip(t.key, 300), title: clip(t.title, 200), artist: clip(t.artist, 200),
                album: clip(t.album, 200), app: clip(t.app, 40), status: clip(t.status, 20),
                position: Number(t.position) || 0, duration: Number(t.duration) || 0, thumb: safeUrl(t.thumb)
            },
            visible: !!data.visible && !!t,
            style: data.style === 'lacquer' ? 'lacquer' : 'paper',
            position: POSITIONS.includes(data.position) ? data.position : 'bottom-left',
            cover: data.cover !== false, progress: data.progress !== false,
            sent: Date.now()
        };
        io.emit('nowplaying_state', nowPlayingState);
    });
}

// Dos herramientas en el mismo puerto no pueden convivir
const usedPorts = {};
for (const toolId of Object.keys(TOOLS)) {
    const port = toolPort(toolId);
    if (usedPorts[port]) {
        console.error(`[Sistema] ${TOOLS[toolId].name} y ${TOOLS[usedPorts[port]].name} tienen el mismo puerto (${port}). Cambialo en Settings.`);
        process.exit(1);
    }
    usedPorts[port] = toolId;
}

let listening = 0;
for (const [toolId, tool] of Object.entries(TOOLS)) {
    const port = toolPort(toolId);
    const server = http.createServer(toolApps[toolId]);
    const ioServer = new Server(server, {
        cors: { origin: (origin, cb) => cb(null, originOk(origin)) },
        // Vale para WebSocket y para polling: una web cualquiera no puede ni conectarse
        allowRequest: (req, cb) => {
            const ok = hostOk(req.headers.host) && originOk(req.headers.origin);
            if (!ok) console.warn(`[Sistema] Conexión rechazada desde ${req.headers.origin}`);
            cb(null, ok);
        },
        maxHttpBufferSize: 4e6,
    });
    // allowRequest corre solo en el handshake: esto revisa también cada POST del polling (DNS rebinding)
    ioServer.engine.use((req, res, next) => {
        if (hostOk(req.headers.host) && originOk(req.headers.origin)) return next();
        console.warn(`[Sistema] Pedido de Socket.IO rechazado (host ${req.headers.host}, origen ${req.headers.origin})`);
        res.writeHead(403);
        res.end();
    });
    ioServer.on('connection', onSocketConnection);
    ioServers.push(ioServer);

    server.on('error', (err) => {
        if (err.code === 'EADDRINUSE') {
            console.error(`[Sistema] El puerto ${port} (${tool.name}) ya está en uso. ¿Hay otra copia de la app abierta u otro programa usando ese puerto? Podés cambiarlo en Settings.`);
        } else {
            console.error(`[Sistema] Error del servidor de ${tool.name}:`, err.message);
        }
        process.exit(1);
    });

    // Solo la PC del streamer: nadie más de la red puede abrir el panel ni mandar eventos
    server.listen(port, '127.0.0.1', () => {
        console.log(`[Sistema] ${tool.name} en http://127.0.0.1:${port}`);
        listening++;
        if (listening === Object.keys(TOOLS).length) {
            // La app de escritorio espera esta línea para marcar el servidor como activo
            console.log('[Sistema] Servidor corriendo');
            reconnectAllPlatforms();
        }
    });
}

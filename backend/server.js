const express = require('express');
const http = require('http');
const { Server } = require('socket.io');
const { TikTokLiveConnection } = require('tiktok-live-connector');
const tmi = require('tmi.js');
const { LiveChat } = require('youtube-chat');
const Pusher = require('pusher-js');
const axios = require('axios');
const fs = require('fs');
const path = require('path');

// Detectar si estamos corriendo como un ejecutable compilado (pkg) o con node normal
const isCompiled = process.pkg;
const baseDir = isCompiled ? path.dirname(process.execPath) : __dirname;

// Leer configuracin
const configPath = path.join(baseDir, 'config.json');
let config;
try {
  config = JSON.parse(fs.readFileSync(configPath, 'utf8'));
} catch (e) {
  config = { kickUsername: '', tiktokUsername: '', twitchUsername: '', youtubeId: '', sevenTvSetId: '01M3APXMJ6CTP8PF1A21RH1JW5', mentionKeyword: 'julkarr' };
}
if (!config.sevenTvSetId) config.sevenTvSetId = '01M3APXMJ6CTP8PF1A21RH1JW5';
if (!config.mentionKeyword) config.mentionKeyword = 'julkarr';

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
const io = { emit: (...args) => ioServers.forEach(s => s.emit(...args)) };

const toolApps = {};
for (const [toolId, tool] of Object.entries(TOOLS)) {
    const toolApp = express();
    toolApp.use(express.json());
    toolApp.use(express.static(path.join(__dirname, tool.publicDir)));
    toolApps[toolId] = toolApp;
}
const app = toolApps.multichat;  // la API de config vive en el puerto del MultiChat

let platformStatus = {
  kick: false,
  tiktok: false,
  twitch: false,
  youtube: false,
  
};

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

// Rutas de la API
app.get('/api/config', (req, res) => res.json(config));
app.get('/config.json', (req, res) => res.json(config));
app.get('/api/status', (req, res) => res.json(platformStatus));

app.post('/api/config', (req, res) => {
    config = { ...config, ...req.body };
    fs.writeFileSync(configPath, JSON.stringify(config, null, 2));
    res.json({ success: true });
    
    emitStatus(); // Notificar a los clientes del cambio de tema
    
    // Reconectar plataformas
    reconnectAllPlatforms();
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

// --- Manejo de Conexiones ---
function emitStatus() {
    io.emit('platform_status', platformStatus);
}

// 1. KICK
async function connectKick() {
    if (activeConnections.kick) {
        activeConnections.kick.disconnect();
        activeConnections.kick = null;
    }
    platformStatus.kick = false; emitStatus();

    if (!config.kickUsername) return;

    try {
        const res = await axios.get(`https://kick.com/api/v1/channels/${config.kickUsername}`, {
            headers: { 'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)' }
        });
        const chatroomId = res.data.chatroom.id;

        const pusher = new Pusher('32cbd69e4b950bf97679', { cluster: 'us2', forceTLS: true });
        activeConnections.kick = pusher;

        const channel = pusher.subscribe(`chatrooms.${chatroomId}.v2`);
        const rewardChannel = pusher.subscribe(`chatroom_${chatroomId}`); 
        
        channel.bind('pusher:subscription_succeeded', () => {
            platformStatus.kick = true;
            platformStatus.kickUserId = res.data.user_id;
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
        });

        channel.bind('App\\Events\\ChatMessageEvent', (data) => {
            io.emit('chat_message', {
                platform: 'kick',
                username: data.sender.username,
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
        console.error(`[Kick] Error conectando:`, error.message);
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
    platformStatus.tiktok = false; emitStatus();

    if (!config.tiktokUsername) return;

    let tiktokLiveConnection = new TikTokLiveConnection(config.tiktokUsername, {});
    activeConnections.tiktok = tiktokLiveConnection;
    const currentConn = tiktokLiveConnection;

    tiktokLiveConnection.connect().then(() => {
        if (activeConnections.tiktok !== currentConn) return;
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
        
        io.emit('chat_alert', {
            platform: 'tiktok',
            username: data.user ? data.user.displayId : 'Alguien',
            title: `¡Envió ${data.repeatCount}x ${data.giftName}!`,
            imageUrl: data.giftPictureUrl || '',
            color: '#00f2fe'
        });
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
    platformStatus.twitch = false; emitStatus();

    if (!config.twitchUsername) return;

    const client = new tmi.Client({ channels: [ config.twitchUsername ] });
    activeConnections.twitch = client;

    client.connect().catch(console.error);

    client.on('connected', () => { platformStatus.twitch = true; emitStatus(); });
    client.on('disconnected', () => { platformStatus.twitch = false; emitStatus(); });

    client.on('message', (channel, tags, message, self) => {
        const badges = [];
        if (tags.badges) {
            if (tags.badges.broadcaster) badges.push({ type: 'broadcaster_twitch' });
            if (tags.badges.moderator) badges.push({ type: 'moderator_twitch' });
            if (tags.badges.vip) badges.push({ type: 'vip_twitch' });
        }

        io.emit('chat_message', {
            platform: 'twitch',
            username: tags['display-name'] || tags.username,
            color: tags.color || stringToColor(tags.username),
            message: message,
            badges: badges,
            emotes: tags.emotes 
        });
    });
    
    // Alertas de Twitch
    client.on("subscription", (channel, username, method, message, userstate) => {
        io.emit('chat_alert', { platform: 'twitch', username: username, title: `¡Se suscribió a Twitch!`, color: '#9146FF' });
    });
    client.on("resub", (channel, username, months, message, userstate, methods) => {
        io.emit('chat_alert', { platform: 'twitch', username: username, title: `¡Resub x${months} meses!`, color: '#9146FF' });
    });
    client.on("cheer", (channel, userstate, message) => {
        io.emit('chat_alert', { platform: 'twitch', username: userstate.username, title: `¡Envió ${userstate.bits} Bits!`, color: '#9146FF' });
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

        // Youtube envia un array de texto y emojis (message)
        let text = '';
        chatItem.message.forEach(item => {
            if (item.text) text += item.text;
            if (item.emojiText) text += ` ${item.emojiText} `;
        });

        io.emit('chat_message', {
            platform: 'youtube',
            username: chatItem.author.name,
            color: stringToColor(chatItem.author.name),
            message: text,
            badges: badges
        });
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
    socket.emit('platform_status', platformStatus);

    // Ping/pong para medir latencia real desde el terminal v2.0
    socket.on('ping_req', () => {
        socket.emit('pong_ack');
    });

    // VideoShare: la app de escritorio manda órdenes y videoshare (OBS) avisa cuando termina
    socket.on('videoshare_play', (video) => {
        const validId = video && (
            (video.type === 'youtube' && /^[A-Za-z0-9_-]{11}$/.test(video.id)) ||
            (video.type === 'tiktok' && /^\d+$/.test(video.id)));
        if (!validId) return;
        io.emit('videoshare_play', {
            type: video.type, id: video.id, user: String(video.user || ''), playId: video.playId
        });
    });
    socket.on('videoshare_stop', () => io.emit('videoshare_stop'));
    socket.on('videoshare_ended', (data) => io.emit('videoshare_ended', data));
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
    const ioServer = new Server(server, { cors: { origin: '*' } });
    ioServer.on('connection', onSocketConnection);
    ioServers.push(ioServer);

    server.on('error', (err) => {
        if (err.code === 'EADDRINUSE') {
            console.error(`[Sistema] El puerto ${port} (${tool.name}) ya está en uso. ¿Hay otro MultiChat abierto (por ejemplo 1_Iniciar_Chat.bat) u otro programa usando ese puerto? Podés cambiarlo en Settings.`);
        } else {
            console.error(`[Sistema] Error del servidor de ${tool.name}:`, err.message);
        }
        process.exit(1);
    });

    server.listen(port, () => {
        console.log(`[Sistema] ${tool.name} en http://localhost:${port}`);
        listening++;
        if (listening === Object.keys(TOOLS).length) {
            // La app de escritorio espera esta línea para marcar el servidor como activo
            console.log('[Sistema] Servidor corriendo');
            reconnectAllPlatforms();
        }
    });
}

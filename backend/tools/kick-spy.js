const Pusher = require('pusher-js');

// Configuración
const pusherKey = '32cbd69e4b950bf97679';
const chatroomId = '49009997'; // Julkarr's chatroom
const channelId = '49298342';  // Julkarr's channel_id
const userId = '50414432';     // Julkarr's user_id

const pusher = new Pusher(pusherKey, {
    cluster: 'us2',
    forceTLS: true
});

pusher.connection.bind('connected', () => {
    console.log('[SPY] Conectado a Pusher. Suscribiendo a canales...');
});

const channelsToSpy = [
    `chatrooms.${chatroomId}.v2`,
    `chatrooms.${chatroomId}`,
    `channel.${channelId}`,
    `channel.${userId}`,
    `user.${userId}`
];

channelsToSpy.forEach(channelName => {
    const ch = pusher.subscribe(channelName);
    ch.bind('pusher:subscription_succeeded', () => {
        console.log(`[SPY] Suscrito exitosamente a: ${channelName}`);
    });
});

pusher.bind_global((eventName, data) => {
    // Ignorar eventos normales de chat para no ensuciar la consola
    if (eventName === 'App\\Events\\ChatMessageEvent' || eventName.startsWith('pusher:')) {
        return;
    }
    
    console.log(`\n==========================================`);
    console.log(`[EVENTO DETECTADO] Nombre: ${eventName}`);
    console.log(`==========================================`);
    console.log(JSON.stringify(data, null, 2));
    console.log(`==========================================\n`);
});

console.log('[SPY] Iniciando modo espia. Por favor canjea un punto del canal en Kick...');

const path = require('path');
module.paths.push(path.join(__dirname, '..', '..', 'backend', 'node_modules'));

const Pusher = require('pusher-js');

// Uso: node tools/backend/kick-spy.js <chatroom_id> <channel_id> <user_id>
// (los tres salen de https://kick.com/api/v2/channels/<canal>)
const pusherKey = '34bf7a0ff419a2a775b9';
const [chatroomId, channelId, userId] = process.argv.slice(2);
if (!chatroomId || !channelId || !userId) {
    console.log('Uso: node tools/backend/kick-spy.js <chatroom_id> <channel_id> <user_id>');
    process.exit(1);
}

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
    `chatroom_${chatroomId}`,
    `channel.${channelId}`,
    `channel_${channelId}`,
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

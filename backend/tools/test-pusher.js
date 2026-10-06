const Pusher = require('pusher-js');

const pusherKey = '32cbd69e4b950bf97679';

const pusherKick = new Pusher(pusherKey, {
    wsHost: 'websockets.kick.com',
    cluster: 'us2',
    wsPort: 443,
    wssPort: 443,
    forceTLS: true,
    disableStats: true,
    enabledTransports: ['ws', 'wss']
});

pusherKick.connection.bind('state_change', function(states) {
    console.log("Kick Custom state:", states.current);
    if(states.current === 'connected') process.exit();
});

setTimeout(() => process.exit(), 5000);

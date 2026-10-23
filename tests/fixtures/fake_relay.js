// Relay falso para el test de humo: acepta la sesión «sesion-de-prueba-0123456789» y manda un mensaje de chat
// oficial de Kick apenas la app se conecta. Imprime el puerto en la primera línea.
const { WebSocketServer } = require(process.env.WS_PATH || 'ws');
const wss = new WebSocketServer({ port: 0, host: '127.0.0.1' }, () => console.log(wss.address().port));
wss.on('connection', (ws, req) => {
    if (!req.url.includes('session=sesion-de-prueba-0123456789')) { ws.close(4001, 'sesión inválida'); return; }
    ws.send(JSON.stringify({ type: 'relay.hello', data: { user: { id: 77, name: 'uplifto' } } }));
    setTimeout(() => ws.send(JSON.stringify({ type: 'chat.message.sent', at: Date.now(), data: {
        message_id: 'm1', broadcaster: { user_id: 77 },
        sender: { user_id: 5, username: 'viewer_oficial', identity: { username_color: '#C8412B', badges: [] } },
        content: 'hola desde la API oficial',
    } })), 1500);
    setTimeout(() => ws.send(JSON.stringify({ type: 'channel.followed', at: Date.now(), data: {
        broadcaster: { user_id: 77 }, follower: { username: 'nuevo_seguidor' } } })), 1600);
});

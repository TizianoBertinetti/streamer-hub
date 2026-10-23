const test = require('node:test');
const assert = require('node:assert');
const { createKickOfficial } = require('../kick_official');

// Payloads tal cual los ejemplos de docs.kick.com/events/event-types
const broadcaster = { user_id: 123456789, username: 'broadcaster_name', channel_slug: 'broadcaster_channel' };

test('chat.message.sent -> mensaje del chat con color, insignias e id', () => {
    const kick = createKickOfficial();
    const { chat, alerts } = kick.translate('chat.message.sent', {
        message_id: 'm1', broadcaster,
        sender: { user_id: 987654321, username: 'sender_name', identity: {
            username_color: '#FF5733', badges: [{ text: 'Moderator', type: 'moderator' }] } },
        content: 'Hola [emote:37226:KEKW]',
    });
    assert.deepStrictEqual(chat, {
        platform: 'kick', username: 'sender_name', userId: 987654321, color: '#FF5733',
        message: 'Hola [emote:37226:KEKW]', badges: [{ text: 'Moderator', type: 'moderator' }], messageId: 'm1',
    });
    assert.deepStrictEqual(alerts, []);
});

test('sin color propio usa el del nombre', () => {
    const kick = createKickOfficial({ colorOf: () => '#123456' });
    const { chat } = kick.translate('chat.message.sent', { sender: { username: 'ana', identity: null }, content: 'x' });
    assert.strictEqual(chat.color, '#123456');
    assert.deepStrictEqual(chat.badges, []);
});

test('follow: una sola alerta por persona', () => {
    const kick = createKickOfficial();
    const a = kick.translate('channel.followed', { broadcaster, follower: { username: 'Ana' } });
    const b = kick.translate('channel.followed', { broadcaster, follower: { username: 'ana' } });
    assert.strictEqual(a.alerts[0].ev.type, 'follow');
    assert.strictEqual(b.alerts.length, 0);
});

test('sub nueva, renovación y regalos (los regalados no repiten alerta)', () => {
    let t = 1000;
    const kick = createKickOfficial({ now: () => t });
    assert.strictEqual(kick.translate('channel.subscription.new', { subscriber: { username: 'a' }, duration: 1 }).alerts[0].ev.type, 'sub');
    const renew = kick.translate('channel.subscription.renewal', { subscriber: { username: 'b' }, duration: 3 }).alerts[0].ev;
    assert.deepStrictEqual([renew.type, renew.amount], ['resub', 3]);

    const gifts = kick.translate('channel.subscription.gifts', {
        gifter: { is_anonymous: false, username: 'gifter_name' },
        giftees: [{ username: 'c' }, { username: 'd' }],
    }).alerts[0].ev;
    assert.deepStrictEqual([gifts.type, gifts.username, gifts.amount], ['gift', 'gifter_name', 2]);
    assert.strictEqual(kick.translate('channel.subscription.new', { subscriber: { username: 'C' } }).alerts.length, 0);
    t += 20000;
    assert.strictEqual(kick.translate('channel.subscription.new', { subscriber: { username: 'c' } }).alerts.length, 1);

    const anon = kick.translate('channel.subscription.gifts', { gifter: { is_anonymous: true, username: null },
                                                                giftees: [{ username: 'e' }] }).alerts[0].ev;
    assert.strictEqual(anon.username, 'Anónimo');
    assert.strictEqual(anon.title, '¡Regaló una suscripción a e!');
});

test('KICKs -> donación con monto y mensaje', () => {
    const ev = createKickOfficial().translate('kicks.gifted', {
        broadcaster, sender: { username: 'gift_sender' },
        gift: { amount: 500, name: 'Rage Quit', message: 'w' },
    }).alerts[0].ev;
    assert.deepStrictEqual([ev.type, ev.username, ev.amount, ev.amountText, ev.title, ev.message],
        ['donation', 'gift_sender', 500, '500 KICKs', '¡Envió Rage Quit!', 'w']);
});

test('canje: aviso en el chat y alerta solo al canjear (pending)', () => {
    const kick = createKickOfficial();
    const r = kick.translate('channel.reward.redemption.updated', {
        status: 'pending', user_input: 'unban me', reward: { title: 'Unban Request' }, redeemer: { username: 'naughty-user' },
    });
    assert.strictEqual(r.chat.type, 'reward');
    assert.strictEqual(r.chat.message, 'unban me');
    assert.strictEqual(r.alerts[0].ev.title, '¡Canjeó Unban Request!');
    const done = kick.translate('channel.reward.redemption.updated', { status: 'accepted', reward: { title: 'x' } });
    assert.strictEqual(done.chat, null);
    assert.strictEqual(done.alerts.length, 0);
});

test('livestream.status.updated dice si está en vivo; lo desconocido no hace nada', () => {
    const kick = createKickOfficial();
    assert.strictEqual(kick.translate('livestream.status.updated', { is_live: true }).live, true);
    assert.deepStrictEqual(kick.translate('otro.evento', {}), { chat: null, alerts: [], live: null });
});

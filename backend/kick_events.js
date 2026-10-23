// Eventos de Kick (subs, regalos, raids, follows y KICKs) -> alertas del Hub.
//
// Kick no documenta su canal de Pusher: los nombres y campos salen de lo que mandan
// chatrooms.<chatroom_id>.v2 y channel.<channel_id>, según librerías de la comunidad.
// Si Kick los cambia, los eventos que no se reconocen se muestran en el registro del
// servidor (ver `unknown`) para poder ajustarlos.
//
// createKickEvents() devuelve un traductor con estado propio (para no repetir alertas):
//   const kick = createKickEvents();
//   kick.toAlerts('App\\Events\\SubscriptionEvent', data) -> [{ ev, chat }]

// Eventos que ya maneja server.js o que no son alertas
const IGNORED = new Set([
    'App\\Events\\ChatMessageEvent', 'RewardRedeemedEvent',
    'App\\Events\\MessageDeletedEvent', 'App\\Events\\UserBannedEvent', 'App\\Events\\UserUnbannedEvent',
    'App\\Events\\PinnedMessageCreatedEvent', 'App\\Events\\PinnedMessageDeletedEvent',
    'App\\Events\\PollUpdateEvent', 'App\\Events\\PollDeleteEvent', 'App\\Events\\ChatroomUpdatedEvent',
    'App\\Events\\ChatroomClearEvent', 'App\\Events\\GiftsLeaderboardUpdated',
    'App\\Events\\LuckyUsersWhoGotGiftSubscriptionsEvent', 'App\\Events\\StreamerIsLive',
    'App\\Events\\StopStreamBroadcast', 'App\\Events\\LivestreamUpdated', 'App\\Events\\ChannelSubscriptionEvent',
]);

const HANDLED = new Set([
    'App\\Events\\SubscriptionEvent', 'App\\Events\\GiftedSubscriptionsEvent', 'App\\Events\\StreamHostEvent',
    'App\\Events\\FollowersUpdated', 'KicksGifted', 'App\\Events\\KicksGifted',
]);

const GIFT_WINDOW_MS = 15000;   // los que recibieron un regalo no generan además su propia alerta de sub

function parse(data) {
    if (typeof data === 'string') {
        try { return JSON.parse(data); } catch (e) { return {}; }
    }
    return data && typeof data === 'object' ? data : {};
}

const userOf = (u) => (u && typeof u === 'object' ? u.username || u.slug : u) || '';

function createKickEvents({ now = () => Date.now() } = {}) {
    const followed = new Set();      // un follow por persona y conexión (follow/unfollow repetido)
    const giftedTo = new Map();      // usuario regalado -> hasta cuándo ignorar su SubscriptionEvent

    function toAlerts(name, raw) {
        const d = parse(raw);
        switch (name) {
            case 'App\\Events\\SubscriptionEvent': {
                const username = userOf(d.username || d.user);
                const key = String(username).toLowerCase();
                if (giftedTo.has(key) && giftedTo.get(key) > now()) return [];
                const months = Math.max(1, Number(d.months) || 1);
                if (months > 1) {
                    return [{ ev: { type: 'resub', platform: 'kick', username, amount: months,
                                    title: `¡${months} meses de suscripción!` }, chat: true }];
                }
                return [{ ev: { type: 'sub', platform: 'kick', username, title: '¡Se suscribió en Kick!' }, chat: true }];
            }
            case 'App\\Events\\GiftedSubscriptionsEvent': {
                const users = Array.isArray(d.gifted_usernames) ? d.gifted_usernames.map(userOf) : [];
                const n = users.length || Math.max(1, Number(d.quantity) || 1);
                const until = now() + GIFT_WINDOW_MS;
                users.forEach((u) => giftedTo.set(String(u).toLowerCase(), until));
                for (const [u, t] of giftedTo) if (t <= now()) giftedTo.delete(u);
                const gifter = userOf(d.gifter_username || d.username) || 'Anónimo';
                const title = n === 1 && users[0] ? `¡Regaló una suscripción a ${users[0]}!`
                    : `¡Regaló ${n} suscripciones a la comunidad!`;
                return [{ ev: { type: 'gift', platform: 'kick', username: gifter, amount: n, title }, chat: true }];
            }
            case 'App\\Events\\StreamHostEvent': {
                const n = Math.max(0, Number(d.number_viewers) || 0);
                return [{ ev: { type: 'raid', platform: 'kick', username: userOf(d.host_username), amount: n,
                                title: `¡Raid de ${n} espectadores!`, message: d.optional_message || '' }, chat: true }];
            }
            case 'App\\Events\\FollowersUpdated': {
                const username = userOf(d.username);
                if (!username || d.followed === false) return [];
                const key = String(username).toLowerCase();
                if (followed.has(key)) return [];
                followed.add(key);
                return [{ ev: { type: 'follow', platform: 'kick', username, title: '¡Comenzó a seguir en Kick!' },
                          chat: false }];
            }
            case 'KicksGifted':
            case 'App\\Events\\KicksGifted': {
                const gift = d.gift || {};
                const amount = Math.max(1, Number(gift.amount || d.amount) || 1);
                return [{ ev: { type: 'donation', platform: 'kick', username: userOf(d.sender || d.username),
                                amount, amountText: `${amount} KICKs`,
                                title: gift.name ? `¡Envió ${gift.name}!` : `¡Envió ${amount} KICKs!`,
                                message: d.message || '' }, chat: true }];
            }
            default:
                return [];
        }
    }

    // Eventos de Kick que no se reconocen ni se ignoran a propósito (para el registro)
    function unknown(name) {
        return !name.startsWith('pusher') && !IGNORED.has(name) && !HANDLED.has(name);
    }

    return { toAlerts, unknown, formatUnknown };
}

function formatUnknown(name, data, maxLen = 200) {
    const raw = typeof data === 'string' ? data : JSON.stringify(data);
    const snippet = String(raw || '').slice(0, maxLen);
    return snippet ? `[Kick] Evento sin manejar: ${name} ${snippet}` : `[Kick] Evento sin manejar: ${name}`;
}

module.exports = { createKickEvents, formatUnknown };

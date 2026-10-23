// Eventos oficiales de Kick (los webhooks de docs.kick.com, que llegan por el relay) -> lo mismo que ya
// usa el Hub: mensajes de chat (`chat_message`) y alertas (`emitAlert`). Es el reemplazo documentado de
// kick_events.js, que traduce lo que manda el Pusher no oficial.
//
//   const kick = createKickOfficial({ colorOf });
//   kick.translate('chat.message.sent', data) -> { chat, alerts: [{ ev, chat }], live }
//
// La API oficial no tiene evento de raids: con el relay no hay alerta de raid.

const GIFT_WINDOW_MS = 15000;   // los que recibieron un regalo no generan además su propia alerta de sub

const nameOf = (u) => (u && typeof u === 'object' ? u.username || u.channel_slug : '') || '';

function createKickOfficial({ now = () => Date.now(), colorOf = () => '#ffffff' } = {}) {
    const followed = new Set();
    const giftedTo = new Map();

    function chatMessage(d) {
        const sender = d.sender || {};
        const identity = sender.identity || {};
        const username = nameOf(sender);
        return {
            platform: 'kick',
            username,
            userId: sender.user_id,          // para moderar desde la app
            color: identity.username_color || colorOf(username),
            message: String(d.content || ''),   // los emotes vienen como [emote:id:nombre], igual que antes
            badges: Array.isArray(identity.badges) ? identity.badges : [],
            messageId: d.message_id || '',
        };
    }

    function translate(type, data) {
        const d = data && typeof data === 'object' ? data : {};
        const out = { chat: null, alerts: [], live: null };
        switch (type) {
            case 'chat.message.sent':
                out.chat = chatMessage(d);
                break;
            case 'channel.followed': {
                const username = nameOf(d.follower);
                const key = username.toLowerCase();
                if (username && !followed.has(key)) {
                    followed.add(key);
                    out.alerts.push({ ev: { type: 'follow', platform: 'kick', username, title: '¡Comenzó a seguir en Kick!' },
                                      chat: false });
                }
                break;
            }
            case 'channel.subscription.new':
            case 'channel.subscription.renewal': {
                const username = nameOf(d.subscriber);
                const key = username.toLowerCase();
                if (giftedTo.has(key) && giftedTo.get(key) > now()) break;
                const months = Math.max(1, Number(d.duration) || 1);
                out.alerts.push(type === 'channel.subscription.renewal' || months > 1
                    ? { ev: { type: 'resub', platform: 'kick', username, amount: months,
                              title: `¡${months} meses de suscripción!` }, chat: true }
                    : { ev: { type: 'sub', platform: 'kick', username, title: '¡Se suscribió en Kick!' }, chat: true });
                break;
            }
            case 'channel.subscription.gifts': {
                const giftees = Array.isArray(d.giftees) ? d.giftees.map(nameOf).filter(Boolean) : [];
                const n = Math.max(1, giftees.length);
                const until = now() + GIFT_WINDOW_MS;
                giftees.forEach((u) => giftedTo.set(u.toLowerCase(), until));
                for (const [u, t] of giftedTo) if (t <= now()) giftedTo.delete(u);
                const gifter = (d.gifter && !d.gifter.is_anonymous && nameOf(d.gifter)) || 'Anónimo';
                const title = n === 1 && giftees[0] ? `¡Regaló una suscripción a ${giftees[0]}!`
                    : `¡Regaló ${n} suscripciones a la comunidad!`;
                out.alerts.push({ ev: { type: 'gift', platform: 'kick', username: gifter, amount: n, title }, chat: true });
                break;
            }
            case 'kicks.gifted': {
                const gift = d.gift || {};
                const amount = Math.max(1, Number(gift.amount) || 1);
                out.alerts.push({ ev: { type: 'donation', platform: 'kick', username: nameOf(d.sender), amount,
                                        amountText: `${amount} KICKs`,
                                        title: gift.name ? `¡Envió ${gift.name}!` : `¡Envió ${amount} KICKs!`,
                                        message: String(gift.message || '') }, chat: true });
                break;
            }
            case 'channel.reward.redemption.updated': {
                if (d.status !== 'pending') break;      // se avisa al canjear, no al aceptar o rechazar
                const username = nameOf(d.redeemer);
                const title = (d.reward && d.reward.title) || 'una recompensa';
                const input = String(d.user_input || '');
                out.chat = {
                    platform: 'kick', username, color: colorOf(username), badges: [], type: 'reward',
                    message: input || `*Canje: ${title}*`, rewardTitle: title, userInput: input,
                };
                out.alerts.push({ ev: { type: 'other', platform: 'kick', username, title: `¡Canjeó ${title}!`,
                                        message: input }, chat: false });
                break;
            }
            case 'livestream.status.updated':
                out.live = !!d.is_live;
                break;
            default:
                break;
        }
        return out;
    }

    return { translate };
}

module.exports = { createKickOfficial };

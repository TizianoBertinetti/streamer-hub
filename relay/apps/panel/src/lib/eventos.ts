// Cómo se muestra cada evento de Kick en el panel. Puro, para poder probarlo (payloads de docs.kick.com).

export type TipoVisible = 'chat' | 'follow' | 'sub' | 'regalo' | 'kicks' | 'canje' | 'stream' | 'otro';

export interface EventoVisible {
    tipo: TipoVisible;
    quien: string;
    texto: string;
    at: number;
}

type Obj = Record<string, unknown>;

const obj = (v: unknown): Obj => (v && typeof v === 'object' ? (v as Obj) : {});
const texto = (v: unknown): string => (typeof v === 'string' ? v : typeof v === 'number' ? String(v) : '');
const usuario = (v: unknown): string => texto(obj(v).username) || 'alguien';

export function describir(type: string, data: unknown, at: number): EventoVisible {
    const d = obj(data);
    switch (type) {
        case 'chat.message.sent':
            return { tipo: 'chat', quien: usuario(d.sender), texto: texto(d.content).replace(/\[emote:\d+:([^\]]+)\]/g, '$1'), at };
        case 'channel.followed':
            return { tipo: 'follow', quien: usuario(d.follower), texto: 'empezó a seguir el canal', at };
        case 'channel.subscription.new':
            return { tipo: 'sub', quien: usuario(d.subscriber), texto: 'se suscribió', at };
        case 'channel.subscription.renewal': {
            const meses = texto(d.duration);
            return { tipo: 'sub', quien: usuario(d.subscriber), texto: `renovó la sub${meses ? ` (${meses} meses)` : ''}`, at };
        }
        case 'channel.subscription.gifts': {
            const cuantas = Array.isArray(d.giftees) ? d.giftees.length : 0;
            const quien = obj(d.gifter).is_anonymous ? 'Anónimo' : usuario(d.gifter);
            return { tipo: 'regalo', quien, texto: `regaló ${cuantas} ${cuantas === 1 ? 'sub' : 'subs'}`, at };
        }
        case 'kicks.gifted': {
            const regalo = obj(d.gift);
            const cantidad = texto(regalo.amount);
            return { tipo: 'kicks', quien: usuario(d.sender), texto: `mandó ${cantidad || 'unos'} KICKs`, at };
        }
        case 'channel.reward.redemption.updated': {
            const premio = `«${texto(obj(d.reward).title)}»`;
            const que = { accepted: `canje aceptado: ${premio}`, rejected: `canje rechazado: ${premio}` }[texto(d.status)];
            return { tipo: 'canje', quien: usuario(d.redeemer), texto: que ?? `canjeó ${premio}`, at };
        }
        case 'livestream.status.updated':
            return { tipo: 'stream', quien: 'Kick', texto: d.is_live ? 'empezó el directo' : 'terminó el directo', at };
        default:
            return { tipo: 'otro', quien: 'Kick', texto: type, at };
    }
}

/** "hace 3 min" a partir de dos fechas en ms. */
export function hace(at: number, ahora = Date.now()): string {
    const s = Math.max(0, Math.round((ahora - at) / 1000));
    if (s < 60) return 'hace instantes';
    const m = Math.round(s / 60);
    if (m < 60) return `hace ${m} min`;
    const h = Math.round(m / 60);
    if (h < 24) return `hace ${h} h`;
    const dias = Math.round(h / 24);
    return `hace ${dias} ${dias === 1 ? 'día' : 'días'}`;
}

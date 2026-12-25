import { describe, expect, it } from 'vitest';
import { describir, hace } from '../src/lib/eventos';

describe('describir', () => {
    it('muestra los mensajes del chat con quién y qué', () => {
        const e = describir('chat.message.sent', { sender: { username: 'uplifto' }, content: 'hola' }, 1);
        expect(e).toEqual({ tipo: 'chat', quien: 'uplifto', texto: 'hola', at: 1 });
    });

    it('muestra los emotes por su nombre', () => {
        const e = describir('chat.message.sent', { sender: { username: 'a' }, content: 'hola [emote:37226:KEKW]' }, 1);
        expect(e.texto).toBe('hola KEKW');
    });

    it('distingue un canje nuevo de uno aceptado o rechazado', () => {
        const textos = ['pending', 'accepted', 'rejected'].map(
            (status) => describir('channel.reward.redemption.updated', { status, reward: { title: 'Agua' } }, 1).texto,
        );
        expect(textos).toEqual(['canjeó «Agua»', 'canje aceptado: «Agua»', 'canje rechazado: «Agua»']);
    });

    it('cuenta las subs regaladas y respeta el anonimato', () => {
        const e = describir(
            'channel.subscription.gifts',
            { gifter: { is_anonymous: true, username: 'oculto' }, giftees: [{}, {}, {}] },
            1,
        );
        expect(e.quien).toBe('Anónimo');
        expect(e.texto).toBe('regaló 3 subs');
    });

    it('no se rompe con payloads incompletos o tipos desconocidos', () => {
        expect(describir('channel.followed', null, 1).quien).toBe('alguien');
        expect(describir('kicks.gifted', { sender: 5 }, 1).texto).toBe('mandó unos KICKs');
        expect(describir('algo.nuevo', {}, 1)).toMatchObject({ tipo: 'otro', texto: 'algo.nuevo' });
    });

    it('describe el inicio y el fin del directo', () => {
        expect(describir('livestream.status.updated', { is_live: true }, 1).texto).toBe('empezó el directo');
        expect(describir('livestream.status.updated', { is_live: false }, 1).texto).toBe('terminó el directo');
    });
});

describe('hace', () => {
    it('redondea a minutos, horas y días', () => {
        const ahora = 10_000_000_000;
        expect(hace(ahora - 10_000, ahora)).toBe('hace instantes');
        expect(hace(ahora - 5 * 60_000, ahora)).toBe('hace 5 min');
        expect(hace(ahora - 3 * 3_600_000, ahora)).toBe('hace 3 h');
        expect(hace(ahora - 86_400_000, ahora)).toBe('hace 1 día');
    });
});

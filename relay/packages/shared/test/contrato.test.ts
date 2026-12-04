import { describe, expect, it } from 'vitest';
import { EVENTOS_KICK, PAIR_RE, pedidoPermitido, puertoDeVuelta } from '../src';

describe('pedidoPermitido', () => {
    it.each([
        ['POST', '/public/v1/chat'],
        ['POST', '/public/v1/moderation/bans'],
        ['DELETE', '/public/v1/moderation/bans'],
        ['DELETE', '/public/v1/chat/abc-123_x'],
    ])('permite %s %s', (method, path) => {
        expect(pedidoPermitido(method, path)).toBe(true);
    });

    it.each([
        ['GET', '/public/v1/chat'],
        ['DELETE', '/public/v1/chat'],
        ['POST', '/public/v1/channels'],
        ['DELETE', '/public/v1/chat/../users'],
        ['DELETE', `/public/v1/chat/${'a'.repeat(65)}`],
        ['PATCH', '/public/v1/moderation/bans'],
    ])('rechaza %s %s', (method, path) => {
        expect(pedidoPermitido(method, path)).toBe(false);
    });
});

describe('PAIR_RE', () => {
    it('acepta códigos de 16 a 64 caracteres seguros para URL', () => {
        expect(PAIR_RE.test('a'.repeat(16))).toBe(true);
        expect(PAIR_RE.test('A-b_9'.repeat(12))).toBe(true);
    });

    it('rechaza códigos cortos, largos o con caracteres raros', () => {
        expect(PAIR_RE.test('a'.repeat(15))).toBe(false);
        expect(PAIR_RE.test('a'.repeat(65))).toBe(false);
        expect(PAIR_RE.test('abc/def?ghi=jklmn')).toBe(false);
    });
});

describe('puertoDeVuelta', () => {
    it('acepta puertos de 1024 a 65535', () => {
        expect(puertoDeVuelta('1024')).toBe(1024);
        expect(puertoDeVuelta('65535')).toBe(65535);
    });

    it.each([null, '', '80', '1023', '65536', '5e3', ' 5000', '5000/x'])('rechaza %s', (texto) => {
        expect(puertoDeVuelta(texto)).toBeNull();
    });
});

describe('EVENTOS_KICK', () => {
    it('incluye el evento de inicio y fin de stream, que usa el historial', () => {
        expect(EVENTOS_KICK).toContain('livestream.status.updated');
    });
});

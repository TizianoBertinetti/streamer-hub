import { PAIR_RE } from '@relay-oficial/shared';
import { describe, expect, it } from 'vitest';
import { cookiePair, cookieSesion, nuevoPair, pairValido, urlWs } from '../src/lib/sesion';

describe('pair del login', () => {
    it('genera códigos que acepta el relay, distintos cada vez', () => {
        const a = nuevoPair();
        const b = nuevoPair();
        expect(PAIR_RE.test(a)).toBe(true);
        expect(a).not.toBe(b);
    });

    it('solo acepta el pair que este navegador mandó a loguear (login CSRF)', () => {
        const pair = nuevoPair();
        expect(pairValido(pair, pair)).toBe(true);
        expect(pairValido(pair, nuevoPair())).toBe(false);
        expect(pairValido(undefined, pair)).toBe(false);
        expect(pairValido(pair, null)).toBe(false);
        expect(pairValido('corto', 'corto')).toBe(false);
    });
});

describe('cookies', () => {
    it('son HttpOnly, Secure y SameSite=Lax', () => {
        for (const c of [cookiePair(), cookieSesion()]) {
            expect(c).toMatchObject({ httpOnly: true, secure: true, sameSite: 'lax' });
        }
    });

    it('la del pair solo viaja a /entrar y dura 10 minutos', () => {
        expect(cookiePair()).toMatchObject({ path: '/entrar', maxAge: 600 });
    });
});

describe('urlWs', () => {
    it('pasa de https a wss y de http a ws, con el ticket', () => {
        expect(urlWs('https://relay.test', 'abc')).toBe('wss://relay.test/ws?ticket=abc');
        expect(urlWs('https://relay.test', 'abc', 42)).toBe('wss://relay.test/ws?ticket=abc&since=42');
        expect(urlWs('http://localhost:8787', 'a+b')).toBe('ws://localhost:8787/ws?ticket=a%2Bb');
    });
});

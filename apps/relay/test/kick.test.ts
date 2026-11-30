// Funciones puras de kick.ts y html.ts (portadas de relay.test.js)
import { describe, expect, it } from 'vitest';
import { escaparHtml, pagina } from '../src/html';
import {
    base64url,
    canalDelPayload,
    fechaVigente,
    importarClavePublica,
    pkce,
    sha256,
    urlDeAutorizacion,
    verificarFirma,
} from '../src/kick';
import { clavesRsa, firmar } from './ayudantes';

describe('OAuth', () => {
    it('PKCE: el challenge es el SHA-256 del verifier en base64url', async () => {
        const { verifier, challenge } = await pkce();
        expect(challenge).toBe(await sha256(verifier));
        expect(verifier).toMatch(/^[A-Za-z0-9_-]{43,}$/);
    });

    it('la URL de autorización lleva lo que pide Kick y nunca la clave secreta', () => {
        const url = new URL(urlDeAutorizacion({ clientId: 'c', redirectUri: 'https://r/cb', state: 's', challenge: 'x' }));
        expect(url.origin + url.pathname).toBe('https://id.kick.com/oauth/authorize');
        expect(url.searchParams.get('code_challenge_method')).toBe('S256');
        expect(url.searchParams.get('scope')).toContain('events:subscribe');
        expect(url.searchParams.has('client_secret')).toBe(false);
    });

    it('base64url sin relleno', () => {
        expect(base64url(new Uint8Array([251, 255]))).toBe('-_8');
    });
});

describe('firma de los webhooks', () => {
    it('acepta la válida y rechaza la alterada, la incompleta y la de otra clave', async () => {
        const { pem, privada } = await clavesRsa();
        const clave = await importarClavePublica(pem);
        const ts = '2026-10-22T00:00:00Z';
        const body = '{"a":1}';
        const signature = await firmar(privada, 'm1', ts, body);
        expect(await verificarFirma(clave, { messageId: 'm1', timestamp: ts, body, signature })).toBe(true);
        expect(await verificarFirma(clave, { messageId: 'm1', timestamp: ts, body: '{"a":2}', signature })).toBe(false);
        expect(await verificarFirma(clave, { messageId: 'm1', timestamp: ts, body, signature: '' })).toBe(false);
        expect(await verificarFirma(clave, { messageId: 'm1', timestamp: ts, body, signature: '%%no' })).toBe(false);
        const otra = await importarClavePublica((await clavesRsa()).pem);
        expect(await verificarFirma(otra, { messageId: 'm1', timestamp: ts, body, signature })).toBe(false);
    });

    it('rechaza fechas viejas, del futuro o inválidas', () => {
        const ahora = Date.parse('2026-10-22T12:00:00Z');
        expect(fechaVigente('2026-10-22T11:55:00Z', ahora)).toBe(true);
        expect(fechaVigente('2026-10-22T11:00:00Z', ahora)).toBe(false);
        expect(fechaVigente('2026-10-22T13:00:00Z', ahora)).toBe(false);
        expect(fechaVigente('cualquier cosa', ahora)).toBe(false);
        expect(fechaVigente(null, ahora)).toBe(false);
    });

    it('el canal sale de broadcaster.user_id entero', () => {
        expect(canalDelPayload({ broadcaster: { user_id: 5 } })).toBe(5);
        expect(canalDelPayload({ broadcaster: { user_id: '5' } })).toBeNull();
        expect(canalDelPayload({})).toBeNull();
        expect(canalDelPayload(null)).toBeNull();
    });
});

describe('HTML (A1)', () => {
    it('escapa los caracteres peligrosos', () => {
        expect(escaparHtml(`<script>alert("x")</script>&'`)).toBe(
            '&lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt;&amp;&#39;',
        );
    });

    it('la página escapa título y texto y no permite scripts', async () => {
        const res = pagina('<b>t</b>', '<img src=x onerror=alert(1)>');
        const html = await res.text();
        expect(html).not.toContain('<img');
        expect(html).not.toContain('<b>');
        expect(res.headers.get('Content-Security-Policy')).toContain("default-src 'none'");
    });
});

import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { politica } from '../src/lib/csp';

const config = readFileSync(new URL('../wrangler.jsonc', import.meta.url), 'utf8');

describe('CSP del panel', () => {
    it('deja conectar al relay configurado en wrangler.jsonc', () => {
        const relay = /"RELAY_URL":\s*"https:\/\/([^"]+)"/.exec(config)?.[1];
        expect(relay).toBeTruthy();
        expect(politica(false)).toContain(`connect-src 'self' wss://${relay};`);
    });

    it('en producción no permite eval ni conexiones locales', () => {
        expect(politica(false)).not.toContain('unsafe-eval');
        expect(politica(false)).not.toContain('localhost');
    });
});

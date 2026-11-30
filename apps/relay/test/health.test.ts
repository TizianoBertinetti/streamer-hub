import { exports } from 'cloudflare:workers';
import { describe, expect, it } from 'vitest';

describe('GET /health', () => {
    it('responde ok', async () => {
        const res = await exports.default.fetch('https://relay.test/health');
        expect(res.status).toBe(200);
        expect(await res.json()).toEqual({ ok: true });
    });

    it('cualquier otra ruta da 404', async () => {
        const res = await exports.default.fetch('https://relay.test/no-existe');
        expect(res.status).toBe(404);
    });
});

import { cloudflareTest } from '@cloudflare/vitest-plugin';
import { defineConfig } from 'vitest/config';

// Los tests corren dentro del runtime real de Workers (workerd), con la config de wrangler.jsonc
export default defineConfig({
    // El primer test de cada archivo carga el SDK de Anthropic dentro de workerd: puede pasar de 5 s
    test: { testTimeout: 20_000 },
    plugins: [
        cloudflareTest({
            wrangler: { configPath: './wrangler.jsonc' },
            miniflare: {
                bindings: {
                    PUBLIC_URL: 'https://relay.test',
                    PANEL_URL: 'https://panel.test',
                    KICK_CLIENT_ID: 'cliente',
                    KICK_CLIENT_SECRET: 'secreto',
                    // 32 bytes de prueba en base64 (no es la de producción)
                    CLAVE_MAESTRA: 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=',
                },
            },
        }),
    ],
});

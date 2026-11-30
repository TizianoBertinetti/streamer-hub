import { cloudflareTest } from '@cloudflare/vitest-plugin';
import { defineConfig } from 'vitest/config';

// Los tests corren dentro del runtime real de Workers (workerd), con la config de wrangler.jsonc
export default defineConfig({
    plugins: [
        cloudflareTest({
            wrangler: { configPath: './wrangler.jsonc' },
            miniflare: {
                bindings: {
                    PUBLIC_URL: 'https://relay.test',
                    PANEL_URL: 'https://panel.test',
                    KICK_CLIENT_ID: 'cliente',
                    KICK_CLIENT_SECRET: 'secreto',
                },
            },
        }),
    ],
});

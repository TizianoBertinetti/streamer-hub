import js from '@eslint/js';
import tseslint from 'typescript-eslint';

export default tseslint.config(
    { ignores: ['**/node_modules/**', '**/.wrangler/**', '**/dist/**', '**/.next/**', '**/.open-next/**', '**/worker-configuration.d.ts', '**/cloudflare-env.d.ts', '**/next-env.d.ts'] },
    js.configs.recommended,
    ...tseslint.configs.strict,
    {
        rules: {
            '@typescript-eslint/no-unused-vars': ['error', { argsIgnorePattern: '^_' }],
        },
    },
);

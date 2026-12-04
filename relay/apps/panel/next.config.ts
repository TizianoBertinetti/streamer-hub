import { initOpenNextCloudflareForDev } from '@opennextjs/cloudflare';
import type { NextConfig } from 'next';
import { politica } from './src/lib/csp';

const config: NextConfig = {
    poweredByHeader: false,
    transpilePackages: ['@relay-oficial/shared'],
    async headers() {
        return [
            {
                source: '/:path*',
                headers: [
                    { key: 'Content-Security-Policy', value: politica(process.env.NODE_ENV === 'development') },
                    { key: 'X-Frame-Options', value: 'DENY' },
                    { key: 'Referrer-Policy', value: 'strict-origin-when-cross-origin' },
                    { key: 'X-Content-Type-Options', value: 'nosniff' },
                ],
            },
        ];
    },
};

export default config;

void initOpenNextCloudflareForDev();

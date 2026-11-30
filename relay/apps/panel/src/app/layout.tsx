import type { Metadata } from 'next';
import type { ReactNode } from 'react';
import './globals.css';

export const metadata: Metadata = {
    title: 'RelayOficial · Panel',
    description: 'El estado de tu canal de Kick en Streamer Hub y sus eventos en vivo.',
    robots: { index: false },
};

export default function Layout({ children }: { children: ReactNode }) {
    return (
        <html lang="es-AR">
            <body>{children}</body>
        </html>
    );
}

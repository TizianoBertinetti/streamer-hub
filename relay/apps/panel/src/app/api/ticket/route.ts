// El navegador pide acá un ticket de un solo uso para abrir el WebSocket del relay sin ver la sesión.
import { type NextRequest, NextResponse } from 'next/server';
import { SesionVencida, ticket } from '@/lib/relay';
import { COOKIE_SESION } from '@/lib/sesion';

export async function POST(request: NextRequest): Promise<NextResponse> {
    // Solo pedidos del mismo sitio: la cookie SameSite=Lax no alcanza para un POST hecho con fetch
    if (request.headers.get('sec-fetch-site') !== 'same-origin') {
        return NextResponse.json({ error: 'origen' }, { status: 403 });
    }
    const session = request.cookies.get(COOKIE_SESION)?.value;
    if (!session) return NextResponse.json({ error: 'sesion' }, { status: 401 });
    try {
        return NextResponse.json(await ticket(session), { headers: { 'Cache-Control': 'no-store' } });
    } catch (e) {
        if (e instanceof SesionVencida) return NextResponse.json({ error: 'sesion' }, { status: 401 });
        throw e;
    }
}

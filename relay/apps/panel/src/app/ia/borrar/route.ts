import { type NextRequest, NextResponse } from 'next/server';
import { mismoOrigen } from '@/lib/historial';
import { borrarClave } from '@/lib/relay';
import { COOKIE_SESION } from '@/lib/sesion';

export async function POST(request: NextRequest): Promise<NextResponse> {
    const session = request.cookies.get(COOKIE_SESION)?.value;
    if (session && mismoOrigen(request.headers.get('origin'), request.url)) await borrarClave(session);
    return NextResponse.redirect(new URL('/panel?ia=borrada#ia', request.url), 303);
}

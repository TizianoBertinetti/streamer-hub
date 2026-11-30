import { type NextRequest, NextResponse } from 'next/server';
import { mismoOrigen } from '@/lib/historial';
import { activarIA } from '@/lib/relay';
import { COOKIE_SESION } from '@/lib/sesion';

export async function POST(request: NextRequest): Promise<NextResponse> {
    const session = request.cookies.get(COOKIE_SESION)?.value;
    if (session && mismoOrigen(request.headers.get('origin'), request.url)) {
        await activarIA(session, (await request.formData()).get('activo') === 'si');
    }
    return NextResponse.redirect(new URL('/panel#ia', request.url), 303);
}

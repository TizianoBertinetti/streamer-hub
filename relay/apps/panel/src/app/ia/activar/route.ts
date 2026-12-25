import { type NextRequest, NextResponse } from 'next/server';
import { mismoOrigen } from '@/lib/historial';
import { activarIA, SesionVencida } from '@/lib/relay';
import { COOKIE_SESION } from '@/lib/sesion';

export async function POST(request: NextRequest): Promise<NextResponse> {
    const session = request.cookies.get(COOKIE_SESION)?.value;
    if (session && mismoOrigen(request.headers.get('origin'), request.url)) {
        try {
            await activarIA(session, (await request.formData()).get('activo') === 'si');
        } catch (e) {
            if (e instanceof SesionVencida) return NextResponse.redirect(new URL('/salir-vencida', request.url), 303);
            throw e;
        }
    }
    return NextResponse.redirect(new URL('/panel#ia', request.url), 303);
}

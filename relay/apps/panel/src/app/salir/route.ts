// «Salir»: cierra solo la sesión del panel en el relay (la app sigue conectada) y borra la cookie.
import { type NextRequest, NextResponse } from 'next/server';
import { salir, SesionVencida } from '@/lib/relay';
import { COOKIE_SESION } from '@/lib/sesion';

export async function POST(request: NextRequest): Promise<NextResponse> {
    const session = request.cookies.get(COOKIE_SESION)?.value;
    if (session) {
        try {
            await salir(session);
        } catch (e) {
            if (!(e instanceof SesionVencida)) throw e;
        }
    }
    const res = NextResponse.redirect(new URL('/', request.url), 303);
    res.cookies.delete(COOKIE_SESION);
    return res;
}

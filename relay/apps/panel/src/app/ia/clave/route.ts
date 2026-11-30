// Formulario «Guardar clave»: la clave pasa del navegador al servidor del panel y de ahí al relay, que la cifra.
import { type NextRequest, NextResponse } from 'next/server';
import { mismoOrigen } from '@/lib/historial';
import { guardarClave, SesionVencida } from '@/lib/relay';
import { COOKIE_SESION } from '@/lib/sesion';

export async function POST(request: NextRequest): Promise<NextResponse> {
    const volver = (q: string) => NextResponse.redirect(new URL(`/panel?${q}#ia`, request.url), 303);
    if (!mismoOrigen(request.headers.get('origin'), request.url)) return volver('ia=origen');
    const session = request.cookies.get(COOKIE_SESION)?.value;
    if (!session) return NextResponse.redirect(new URL('/', request.url), 303);
    const clave = String((await request.formData()).get('clave') ?? '');
    try {
        const r = await guardarClave(session, clave);
        return r.ok ? volver('ia=guardada') : volver(`ia=error&motivo=${encodeURIComponent(r.error ?? '')}`);
    } catch (e) {
        if (e instanceof SesionVencida) return NextResponse.redirect(new URL('/salir-vencida', request.url), 303);
        throw e;
    }
}

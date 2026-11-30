// La sesión venció en el relay: se borra la cookie y se vuelve al inicio con un aviso.
import { type NextRequest, NextResponse } from 'next/server';
import { COOKIE_SESION } from '@/lib/sesion';

export function GET(request: NextRequest): NextResponse {
    const res = NextResponse.redirect(new URL('/?error=sesion', request.url), 302);
    res.cookies.delete(COOKIE_SESION);
    return res;
}

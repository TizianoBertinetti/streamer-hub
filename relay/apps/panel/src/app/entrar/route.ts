// Vuelta del login: verifica que el pair sea el de este navegador y lo canjea por la sesión.
import { type NextRequest, NextResponse } from 'next/server';
import { canjearPair } from '@/lib/relay';
import { COOKIE_PAIR, COOKIE_SESION, cookieSesion, pairValido } from '@/lib/sesion';

export async function GET(request: NextRequest): Promise<NextResponse> {
    const pair = request.nextUrl.searchParams.get('pair');
    const code = request.nextUrl.searchParams.get('code');
    const deLaCookie = request.cookies.get(COOKIE_PAIR)?.value;
    const error = (motivo: string) => NextResponse.redirect(new URL(`/?error=${motivo}`, request.url), 302);

    if (!pairValido(deLaCookie, pair) || !code) return error('login');
    const session = await canjearPair(pair, code);
    if (!session) return error('vencido');

    const res = NextResponse.redirect(new URL('/panel', request.url), 302);
    res.cookies.set(COOKIE_SESION, session, cookieSesion());
    res.cookies.delete({ name: COOKIE_PAIR, path: '/entrar' });
    return res;
}

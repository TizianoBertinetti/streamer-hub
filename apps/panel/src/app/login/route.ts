// «Entrar con Kick»: genera el pair, lo guarda en una cookie y manda al login del relay.
import { NextResponse } from 'next/server';
import { relayUrl } from '@/lib/relay';
import { COOKIE_PAIR, cookiePair, nuevoPair } from '@/lib/sesion';

export function GET(): NextResponse {
    const pair = nuevoPair();
    const destino = new URL('/login', relayUrl());
    destino.searchParams.set('pair', pair);
    destino.searchParams.set('vuelta', 'panel');
    const res = NextResponse.redirect(destino, 302);
    res.cookies.set(COOKIE_PAIR, pair, cookiePair());
    return res;
}

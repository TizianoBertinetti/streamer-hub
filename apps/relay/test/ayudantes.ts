// Un Kick falso para los tests: responde lo que el relay le pide y anota cada pedido.
import { exports } from 'cloudflare:workers';
import { vi } from 'vitest';

export const RELAY = 'https://relay.test';

export interface PedidoAKick {
    method: string;
    url: string;
    body: string;
}

export interface KickFalso {
    pedidos: PedidoAKick[];
    pem: string;
    privada: CryptoKey;
    usuario: { user_id: number; name: string };
}

export async function clavesRsa(): Promise<{ pem: string; privada: CryptoKey }> {
    const par = (await crypto.subtle.generateKey(
        { name: 'RSASSA-PKCS1-v1_5', modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: 'SHA-256' },
        true,
        ['sign', 'verify'],
    )) as CryptoKeyPair;
    const spki = new Uint8Array((await crypto.subtle.exportKey('spki', par.publicKey)) as ArrayBuffer);
    const b64 = btoa(String.fromCharCode(...spki));
    const pem = `-----BEGIN PUBLIC KEY-----\n${(b64.match(/.{1,64}/g) ?? []).join('\n')}\n-----END PUBLIC KEY-----`;
    return { pem, privada: par.privateKey };
}

export async function firmar(privada: CryptoKey, id: string, ts: string, body: string): Promise<string> {
    const firma = await crypto.subtle.sign('RSASSA-PKCS1-v1_5', privada, new TextEncoder().encode(`${id}.${ts}.${body}`));
    return btoa(String.fromCharCode(...new Uint8Array(firma)));
}

/** Reemplaza `fetch` por un Kick falso. Devuelve su estado para inspeccionarlo. */
export async function instalarKickFalso(usuario = { user_id: 77, name: 'uplifto' }): Promise<KickFalso> {
    const { pem, privada } = await clavesRsa();
    const kick: KickFalso = { pedidos: [], pem, privada, usuario };
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (entrada, init) => {
        const req = new Request(entrada, init);
        const url = new URL(req.url);
        const body = req.body ? new TextDecoder().decode(await req.arrayBuffer()) : '';
        kick.pedidos.push({ method: req.method, url: req.url, body });
        const ruta = `${req.method} ${url.origin}${url.pathname}`;
        switch (ruta) {
            case 'POST https://id.kick.com/oauth/token':
                return Response.json({ access_token: 'acc', refresh_token: 'ref', expires_in: 3600 });
            case 'GET https://api.kick.com/public/v1/users':
                return Response.json({ data: [kick.usuario] });
            case 'POST https://api.kick.com/public/v1/events/subscriptions':
                return Response.json({
                    message: 'OK',
                    data: [
                        { name: 'chat.message.sent', version: 1, subscription_id: 'sub-1' },
                        { name: 'channel.followed', version: 1, subscription_id: 'sub-2' },
                    ],
                });
            case 'DELETE https://api.kick.com/public/v1/events/subscriptions':
                return new Response(null, { status: 204 });
            case 'POST https://api.kick.com/public/v1/chat':
                return Response.json({ data: { is_sent: true, message_id: 'msg-1' } });
            case 'GET https://api.kick.com/public/v1/public-key':
                return Response.json({ data: { public_key: kick.pem } });
            default:
                return new Response('no', { status: 404 });
        }
    });
    return kick;
}

export function relay(ruta: string, init?: RequestInit): Promise<Response> {
    return exports.default.fetch(new Request(`${RELAY}${ruta}`, init));
}

/** Hace el login completo (login → callback → pair) y devuelve la sesión que recibe la app. */
export async function iniciarSesion(pair = `pair-${crypto.randomUUID()}`): Promise<{ session: string; pair: string }> {
    const login = await relay(`/login?pair=${pair}`, { redirect: 'manual' });
    const state = new URL(login.headers.get('Location') ?? '').searchParams.get('state') ?? '';
    await relay(`/callback?code=CODE&state=${state}`);
    const r: { ok: boolean; session: string } = await (await relay(`/pair/${pair}`)).json();
    return { session: r.session, pair };
}

let contador = 0;

/** Manda un webhook firmado por el Kick falso. */
export async function webhook(
    kick: KickFalso,
    data: unknown,
    opciones: { id?: string; tipo?: string; ts?: string; privada?: CryptoKey } = {},
): Promise<Response> {
    const body = JSON.stringify(data);
    const id = opciones.id ?? `m-${++contador}-${crypto.randomUUID()}`;
    const ts = opciones.ts ?? new Date().toISOString();
    return relay('/webhook', {
        method: 'POST',
        body,
        headers: {
            'Kick-Event-Message-Id': id,
            'Kick-Event-Message-Timestamp': ts,
            'Kick-Event-Type': opciones.tipo ?? 'chat.message.sent',
            'Kick-Event-Signature': await firmar(opciones.privada ?? kick.privada, id, ts, body),
        },
    });
}

// Llamadas del servidor del panel al relay. La sesión viaja solo de servidor a servidor.
import 'server-only';

import type { EstadoPanel, RespuestaPair, StreamPanel, TicketWs } from '@relay-oficial/shared';
import { getCloudflareContext } from '@opennextjs/cloudflare';

export class SesionVencida extends Error {}

export function relayUrl(): string {
    return getCloudflareContext().env.RELAY_URL;
}

/** Pedido al relay por el service binding (la URL solo sirve para armar la ruta). */
function alRelay(ruta: string, init: RequestInit = {}): Promise<Response> {
    return getCloudflareContext().env.RELAY.fetch(new Request(new URL(ruta, relayUrl()), init));
}

async function pedir<T>(ruta: string, session: string, init: RequestInit = {}): Promise<T> {
    const res = await alRelay(ruta, { ...init, headers: { Authorization: `Bearer ${session}` } });
    if (res.status === 401) throw new SesionVencida();
    if (!res.ok) throw new Error(`El relay respondió ${res.status} en ${ruta}`);
    return (await res.json()) as T;
}

export const estado = (session: string): Promise<EstadoPanel> => pedir('/api/estado', session);
export const ticket = (session: string): Promise<TicketWs> => pedir('/api/ticket', session, { method: 'POST' });
export const salir = (session: string): Promise<{ ok: boolean }> => pedir('/api/salir', session, { method: 'POST' });

/** Canjea el pair por la sesión (el relay la entrega una sola vez). */
export async function canjearPair(pair: string, code: string): Promise<string | null> {
    const res = await alRelay(`/pair/${encodeURIComponent(pair)}?code=${encodeURIComponent(code)}`);
    if (!res.ok) return null;
    const r: RespuestaPair = await res.json();
    return r.ok ? r.session : null;
}

export const streams = (session: string): Promise<StreamPanel[]> => pedir('/api/streams', session);

/** Carga la clave de Anthropic del streamer. El relay la valida, la cifra y nunca la devuelve. */
export async function guardarClave(session: string, clave: string): Promise<{ ok: boolean; error?: string }> {
    const res = await alRelay('/api/ia/clave', {
        method: 'POST',
        headers: { Authorization: `Bearer ${session}`, 'Content-Type': 'application/json' },
        body: JSON.stringify({ clave }),
    });
    if (res.status === 401) throw new SesionVencida();
    return (await res.json()) as { ok: boolean; error?: string };
}

export const borrarClave = (session: string): Promise<{ ok: boolean }> =>
    pedir('/api/ia/clave', session, { method: 'DELETE' });

export async function activarIA(session: string, activo: boolean): Promise<void> {
    const res = await alRelay('/api/ia', {
        method: 'POST',
        headers: { Authorization: `Bearer ${session}`, 'Content-Type': 'application/json' },
        body: JSON.stringify({ activo }),
    });
    if (res.status === 401) throw new SesionVencida();
}

// Llamadas del servidor del panel al relay. La sesión viaja solo de servidor a servidor.
import 'server-only';

import type { EstadoPanel, RespuestaPair, TicketWs } from '@relay-oficial/shared';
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
export async function canjearPair(pair: string): Promise<string | null> {
    const res = await alRelay(`/pair/${encodeURIComponent(pair)}`);
    if (!res.ok) return null;
    const r: RespuestaPair = await res.json();
    return r.ok ? r.session : null;
}

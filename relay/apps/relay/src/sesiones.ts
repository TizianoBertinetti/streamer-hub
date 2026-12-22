// Sesiones de la app en KV. Se guarda el hash de la sesión, nunca la sesión.

import { VIDA_TICKET_S } from '@relay-oficial/shared';
import { sha256, tokenAlAzar } from './kick';

/** Vida de una sesión de la app (A5). Se renueva al abrir el WebSocket, como mucho una vez por día. */
export const VIDA_SESION_S = 180 * 24 * 60 * 60;
const RENOVAR_CADA_MS = 24 * 60 * 60 * 1000;

export interface Sesion {
    userId: number;
    renovada: number;
    /** Cuántas veces se había desconectado el canal al crearla: si cambió, ya no vale. Las viejas no la tienen. */
    generacion?: number;
}

export async function claveSesion(session: string): Promise<string> {
    return `session:${await sha256(session)}`;
}

export async function guardarSesion(kv: KVNamespace, session: string, userId: number, generacion: number): Promise<void> {
    const valor: Sesion = { userId, renovada: Date.now(), generacion };
    await kv.put(await claveSesion(session), JSON.stringify(valor), { expirationTtl: VIDA_SESION_S });
}

export async function leerSesion(kv: KVNamespace, session: string | null): Promise<Sesion | null> {
    if (!session) return null;
    return kv.get<Sesion>(await claveSesion(session), 'json');
}

export async function renovarSiHaceFalta(kv: KVNamespace, session: string, sesion: Sesion): Promise<void> {
    if (Date.now() - sesion.renovada > RENOVAR_CADA_MS) await guardarSesion(kv, session, sesion.userId, sesion.generacion ?? 0);
}

export async function borrarSesion(kv: KVNamespace, session: string): Promise<void> {
    await kv.delete(await claveSesion(session));
}

// --- Tickets del WebSocket para el panel (specs/004): un solo uso, 60 segundos ---

export async function crearTicket(kv: KVNamespace, userId: number): Promise<string> {
    const ticket = tokenAlAzar(24);
    await kv.put(`ticket:${await sha256(ticket)}`, String(userId), { expirationTtl: VIDA_TICKET_S });
    return ticket;
}

/** El canal de un ticket. No lo consume: eso lo hace el Durable Object, que puede hacerlo de una sola vez. */
export async function canalDelTicket(kv: KVNamespace, ticket: string): Promise<{ userId: number; hash: string } | null> {
    if (!ticket) return null;
    const hash = await sha256(ticket);
    const userId = await kv.get(`ticket:${hash}`);
    return userId === null ? null : { userId: Number(userId), hash };
}

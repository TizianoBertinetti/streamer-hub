// Historial de streams en el SQLite del Durable Object de cada canal.
// Solo SQL y cuentas: no habla con nadie de afuera, así se prueba directo.

import type { EstadoResumen, ResumenIA, StreamPanel } from '@relay-oficial/shared';

const MAX_STREAMS = 50;
/** Más mensajes que esto no mejora el resumen. */
export const MAX_MENSAJES_TEMP = 20_000;

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj => (v && typeof v === 'object' ? (v as Obj) : {});
const texto = (v: unknown): string => (typeof v === 'string' ? v : '');
const minutoDe = (at: number): number => Math.floor(at / 60_000);

// type (no interface): SqlStorage pide tipos con firma de índice implícita
type FilaStream = {
    id: number;
    inicio: number;
    fin: number | null;
    ultimo: number;
    mensajes: number;
    pico_minuto: number;
    follows: number;
    subs: number;
    regaladas: number;
    kicks: number;
    top: string | null;
    estado_resumen: EstadoResumen;
    motivo: string | null;
    resumen: string | null;
    resumen_at: number | null;
    intentos: number;
    proximo_intento: number | null;
};

export type MensajeChat = {
    at: number;
    usuario: string;
    texto: string;
};

export type Cambio = { tipo: 'nada' } | { tipo: 'cerrado'; id: number };

export class Historial {
    constructor(private readonly sql: SqlStorage) {}

    crearTablas(): void {
        this.sql.exec(`CREATE TABLE IF NOT EXISTS streams (
            id INTEGER PRIMARY KEY AUTOINCREMENT, inicio INTEGER NOT NULL, fin INTEGER, ultimo INTEGER NOT NULL,
            mensajes INTEGER NOT NULL DEFAULT 0, pico_minuto INTEGER NOT NULL DEFAULT 0,
            follows INTEGER NOT NULL DEFAULT 0, subs INTEGER NOT NULL DEFAULT 0,
            regaladas INTEGER NOT NULL DEFAULT 0, kicks INTEGER NOT NULL DEFAULT 0, top TEXT,
            estado_resumen TEXT NOT NULL DEFAULT 'en-vivo', motivo TEXT, resumen TEXT, resumen_at INTEGER,
            intentos INTEGER NOT NULL DEFAULT 0, proximo_intento INTEGER)`);
        this.sql.exec('CREATE TABLE IF NOT EXISTS por_minuto (minuto INTEGER PRIMARY KEY, n INTEGER NOT NULL)');
        this.sql.exec('CREATE TABLE IF NOT EXISTS chatters (usuario TEXT PRIMARY KEY, n INTEGER NOT NULL)');
        this.sql.exec(
            'CREATE TABLE IF NOT EXISTS mensajes_temp (n INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, usuario TEXT NOT NULL, texto TEXT NOT NULL)',
        );
    }

    abierto(): FilaStream | null {
        return this.sql.exec<FilaStream>('SELECT * FROM streams WHERE fin IS NULL ORDER BY id DESC LIMIT 1').toArray()[0] ?? null;
    }

    /** Cuenta un evento de Kick. Devuelve si cerró un stream (para programar su resumen). */
    alEvento(type: string, data: unknown, at: number): Cambio {
        const d = obj(data);
        if (type === 'livestream.status.updated') {
            if (d.is_live === true) {
                const colgado = this.abierto();
                this.sql.exec('INSERT INTO streams (inicio, ultimo) VALUES (?, ?)', at, at);
                // Kick no mandó el fin del anterior: se cierra con su último evento
                return colgado ? this.cerrar(colgado.id, colgado.ultimo) : { tipo: 'nada' };
            }
            if (d.is_live === false) {
                const s = this.abierto();
                return s ? this.cerrar(s.id, at) : { tipo: 'nada' };
            }
            return { tipo: 'nada' };
        }

        const s = this.abierto();
        if (!s) return { tipo: 'nada' };
        this.sql.exec('UPDATE streams SET ultimo = ? WHERE id = ?', at, s.id);

        switch (type) {
            case 'chat.message.sent': {
                const usuario = texto(obj(d.sender).username) || 'alguien';
                this.sql.exec('UPDATE streams SET mensajes = mensajes + 1 WHERE id = ?', s.id);
                this.sql.exec(
                    'INSERT INTO por_minuto (minuto, n) VALUES (?, 1) ON CONFLICT(minuto) DO UPDATE SET n = n + 1',
                    minutoDe(at),
                );
                this.sql.exec(
                    'INSERT INTO chatters (usuario, n) VALUES (?, 1) ON CONFLICT(usuario) DO UPDATE SET n = n + 1',
                    usuario,
                );
                if (s.mensajes < MAX_MENSAJES_TEMP) {
                    this.sql.exec(
                        'INSERT INTO mensajes_temp (at, usuario, texto) VALUES (?, ?, ?)',
                        at,
                        usuario,
                        texto(d.content).slice(0, 500),
                    );
                }
                break;
            }
            case 'channel.followed':
                this.sql.exec('UPDATE streams SET follows = follows + 1 WHERE id = ?', s.id);
                break;
            case 'channel.subscription.new':
            case 'channel.subscription.renewal':
                this.sql.exec('UPDATE streams SET subs = subs + 1 WHERE id = ?', s.id);
                break;
            case 'channel.subscription.gifts': {
                const cuantas = Array.isArray(d.giftees) ? d.giftees.length : 0;
                this.sql.exec('UPDATE streams SET regaladas = regaladas + ? WHERE id = ?', cuantas, s.id);
                break;
            }
            case 'kicks.gifted': {
                const cantidad = Number(obj(d.gift).amount);
                if (Number.isFinite(cantidad) && cantidad > 0) {
                    this.sql.exec('UPDATE streams SET kicks = kicks + ? WHERE id = ?', Math.round(cantidad), s.id);
                }
                break;
            }
        }
        return { tipo: 'nada' };
    }

    /** Cierra el stream: guarda el pico y el top, y lo deja esperando su resumen. */
    private cerrar(id: number, fin: number): Cambio {
        const pico = this.sql.exec<{ n: number | null }>('SELECT MAX(n) AS n FROM por_minuto').one().n ?? 0;
        const top = this.sql
            .exec<{ usuario: string; n: number }>('SELECT usuario, n FROM chatters ORDER BY n DESC, usuario LIMIT 5')
            .toArray()
            .map((f) => ({ usuario: f.usuario, mensajes: f.n }));
        this.sql.exec(
            "UPDATE streams SET fin = ?, pico_minuto = ?, top = ?, estado_resumen = 'pendiente' WHERE id = ?",
            fin,
            pico,
            JSON.stringify(top),
            id,
        );
        this.sql.exec('DELETE FROM por_minuto');
        this.sql.exec('DELETE FROM chatters');
        this.sql.exec(
            'DELETE FROM streams WHERE id NOT IN (SELECT id FROM streams ORDER BY id DESC LIMIT ?)',
            MAX_STREAMS,
        );
        return { tipo: 'cerrado', id };
    }

    stream(id: number): FilaStream | null {
        return this.sql.exec<FilaStream>('SELECT * FROM streams WHERE id = ?', id).toArray()[0] ?? null;
    }

    /** Los streams que esperan resumen y ya pueden intentarlo. */
    pendientes(ahora: number): FilaStream[] {
        return this.sql
            .exec<FilaStream>(
                "SELECT * FROM streams WHERE estado_resumen = 'pendiente' AND COALESCE(proximo_intento, 0) <= ? ORDER BY id",
                ahora,
            )
            .toArray();
    }

    /** Cuándo hay que despertar para el próximo reintento, si hay alguno. */
    proximoIntento(): number | null {
        return (
            this.sql
                .exec<{ t: number | null }>(
                    "SELECT MIN(proximo_intento) AS t FROM streams WHERE estado_resumen = 'pendiente' AND proximo_intento IS NOT NULL",
                )
                .one().t ?? null
        );
    }

    resumenesDesde(desde: number): number {
        return this.sql
            .exec<{ n: number }>("SELECT COUNT(*) AS n FROM streams WHERE estado_resumen = 'ok' AND resumen_at >= ?", desde)
            .one().n;
    }

    /** El chat del stream, en orden. */
    mensajes(id: number): MensajeChat[] {
        const s = this.stream(id);
        if (!s) return [];
        return this.sql
            .exec<MensajeChat>(
                'SELECT at, usuario, texto FROM mensajes_temp WHERE at >= ? AND at <= ? ORDER BY n',
                s.inicio,
                s.fin ?? Number.MAX_SAFE_INTEGER,
            )
            .toArray();
    }

    reintentarMasTarde(id: number, cuando: number): void {
        this.sql.exec('UPDATE streams SET intentos = intentos + 1, proximo_intento = ? WHERE id = ?', cuando, id);
    }

    /** Termina el resumen (bien o mal) y borra el chat temporal de ese stream. */
    terminar(id: number, estado: Exclude<EstadoResumen, 'en-vivo' | 'pendiente'>, resumen: ResumenIA | null, motivo: string | null, ahora: number): void {
        const s = this.stream(id);
        this.sql.exec(
            'UPDATE streams SET estado_resumen = ?, resumen = ?, motivo = ?, resumen_at = ?, proximo_intento = NULL WHERE id = ?',
            estado,
            resumen ? JSON.stringify(resumen) : null,
            motivo,
            estado === 'ok' ? ahora : null,
            id,
        );
        // Solo los suyos: un stream anterior puede estar esperando su reintento
        if (s) this.sql.exec('DELETE FROM mensajes_temp WHERE at >= ? AND at <= ?', s.inicio, s.fin ?? ahora);
    }

    listar(cuantos: number): StreamPanel[] {
        return this.sql
            .exec<FilaStream>('SELECT * FROM streams ORDER BY id DESC LIMIT ?', cuantos)
            .toArray()
            .map((f) => ({
                id: f.id,
                inicio: f.inicio,
                fin: f.fin,
                mensajes: f.mensajes,
                picoMinuto: f.pico_minuto,
                follows: f.follows,
                subs: f.subs,
                regaladas: f.regaladas,
                kicks: f.kicks,
                top: f.top ? (JSON.parse(f.top) as StreamPanel['top']) : [],
                estadoResumen: f.estado_resumen,
                motivo: f.motivo,
                resumen: f.resumen ? (JSON.parse(f.resumen) as ResumenIA) : null,
            }));
    }

    borrarTodo(): void {
        for (const t of ['streams', 'por_minuto', 'chatters', 'mensajes_temp']) this.sql.exec(`DELETE FROM ${t}`);
    }
}

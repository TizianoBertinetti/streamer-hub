// Un Durable Object por canal de Kick: guarda el login del streamer y le reenvía sus eventos a la app
// por WebSocket con hibernación (si nadie habla, no consume).

import { DurableObject } from 'cloudflare:workers';
import {
    BUFFER_MAX,
    BUFFER_MS,
    pedidoPermitido,
    RESUMENES_POR_DIA,
    type EstadoPanel,
    type StreamPanel,
    WS_SESION_CERRADA,
    type PedidoKick,
    type RespuestaKick,
    type UsuarioKick,
} from '@relay-oficial/shared';
import { cifrar, descifrar, type Cifrado } from './cifrado';
import { Historial } from './historial';
import { api, desuscribir, renovarTokens, type Tokens } from './kick';
import { resumir, validarClave } from './resumen';

/** Cuánto se recuerdan los ids de webhooks ya reenviados (Kick puede reintentar el mismo). */
const VISTOS_MS = 24 * 60 * 60 * 1000;

export type ResultadoEvento = 'ok' | 'repetido' | 'sin-login';

/** La clave de Anthropic del streamer, cifrada. */
interface ClaveIA {
    cifrado: Cifrado;
    final: string;
    activo: boolean;
}

const DIA_MS = 24 * 60 * 60 * 1000;
/** Espera antes de resumir un stream recién cerrado, y entre reintentos (1, 5 y 15 minutos). */
const ESPERA_RESUMEN_MS = 5_000;
const REINTENTOS_MS = [60_000, 5 * 60_000, 15 * 60_000];

const vencido = (tokens: Tokens): boolean => Date.now() > tokens.expiresAt - 60 * 1000;

export class Canal extends DurableObject<Env> {
    private readonly sql: SqlStorage;
    private readonly historial: Historial;

    constructor(ctx: DurableObjectState, env: Env) {
        super(ctx, env);
        this.sql = ctx.storage.sql;
        this.historial = new Historial(this.sql);
        this.crearTablas();
        // El ping de la app se contesta sin despertar al objeto
        ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair('ping', 'pong'));
    }

    private crearTablas(): void {
        this.sql.exec('CREATE TABLE IF NOT EXISTS vistos (id TEXT PRIMARY KEY, at INTEGER NOT NULL)');
        this.sql.exec(
            'CREATE TABLE IF NOT EXISTS buffer (n INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, mensaje TEXT NOT NULL)',
        );
        this.sql.exec('CREATE TABLE IF NOT EXISTS tickets (hash TEXT PRIMARY KEY, vence INTEGER NOT NULL)');
        this.historial.crearTablas();
    }

    /** Anota un ticket del panel. KV no puede leer y borrar de una vez; este objeto sí. */
    async anotarTicket(hash: string, vence: number): Promise<void> {
        this.sql.exec('DELETE FROM tickets WHERE vence < ?', Date.now());
        this.sql.exec('INSERT OR REPLACE INTO tickets (hash, vence) VALUES (?, ?)', hash, vence);
    }

    /** `true` solo la primera vez, y mientras no haya vencido. */
    async consumirTicket(hash: string): Promise<boolean> {
        return this.sql.exec('DELETE FROM tickets WHERE hash = ? AND vence >= ?', hash, Date.now()).rowsWritten > 0;
    }

    /**
     * Después del login: tokens, usuario y las suscripciones que creó Kick. Los ids se unen con los que ya había,
     * porque un segundo login (por ejemplo, desde el panel) no debe impedir que el logout los dé de baja.
     */
    async preparar(tokens: Tokens, user: UsuarioKick, suscripciones: string[]): Promise<void> {
        const antes = (await this.ctx.storage.get<string[]>('suscripciones')) ?? [];
        await this.ctx.storage.put({
            tokens: await this.cifrarTokens(user.id, tokens),
            user,
            suscripciones: [...new Set([...antes, ...suscripciones])],
        });
    }

    /** Lo que muestra el panel. */
    async estado(): Promise<EstadoPanel> {
        const [user, tokens, suscripciones, ultimoEvento, ia] = await Promise.all([
            this.usuario(),
            this.ctx.storage.get('tokens'),
            this.ctx.storage.get<string[]>('suscripciones'),
            this.ctx.storage.get<number>('ultimoEvento'),
            this.ctx.storage.get<ClaveIA>('ia'),
        ]);
        return {
            user: user ?? null,
            kick: { conectado: Boolean(tokens), suscripciones: suscripciones?.length ?? 0 },
            ultimoEvento: ultimoEvento ?? null,
            ia: {
                clave: ia ? `…${ia.final}` : null,
                activo: ia?.activo ?? false,
                resumenesHoy: this.historial.resumenesDesde(Date.now() - DIA_MS),
            },
        };
    }

    /** Los últimos streams, con estadísticas y resumen. */
    async streams(): Promise<StreamPanel[]> {
        return this.historial.listar(20);
    }

    /** Guarda la clave de Anthropic del streamer, cifrada, después de validarla. */
    async guardarClave(clave: string): Promise<{ ok: true; final: string } | { ok: false; error: string }> {
        const user = await this.usuario();
        if (!user) return { ok: false, error: 'sin login' };
        const limpia = clave.trim();
        if (!/^sk-ant-[\w-]{20,}$/.test(limpia)) return { ok: false, error: 'No parece una clave de la API de Anthropic' };
        const valida = await validarClave(limpia);
        if (!valida.ok) return { ok: false, error: valida.motivo };
        const ia: ClaveIA = {
            cifrado: await cifrar(this.env.CLAVE_MAESTRA, user.id, limpia),
            final: limpia.slice(-4),
            activo: true,
        };
        await this.ctx.storage.put('ia', ia);
        return { ok: true, final: ia.final };
    }

    async borrarClave(): Promise<void> {
        await this.ctx.storage.delete('ia');
    }

    async activarIA(activo: boolean): Promise<boolean> {
        const ia = await this.ctx.storage.get<ClaveIA>('ia');
        if (!ia) return false;
        await this.ctx.storage.put('ia', { ...ia, activo });
        return true;
    }

    private async programar(cuando: number): Promise<void> {
        const actual = await this.ctx.storage.getAlarm();
        if (actual === null || actual > cuando) await this.ctx.storage.setAlarm(cuando);
    }

    /** Resume los streams cerrados que esperan su resumen. */
    override async alarm(): Promise<void> {
        const ahora = Date.now();
        for (const s of this.historial.pendientes(ahora)) {
            try {
                await this.resumirStream(s.id, s.intentos, ahora);
            } catch (e) {
                // Por ejemplo, una clave guardada que ya no se puede descifrar: no tiene que trabar a los demás
                console.error('resumen', e instanceof Error ? e.message : e);
                this.historial.terminar(s.id, 'error', null, 'No se pudo hacer el resumen: volvé a cargar la clave en el panel', ahora);
            }
        }
        const proximo = this.historial.proximoIntento();
        if (proximo !== null) await this.programar(proximo);
    }

    private async resumirStream(id: number, intentos: number, ahora: number): Promise<void> {
        const s = this.historial.stream(id);
        const [user, ia] = await Promise.all([this.usuario(), this.ctx.storage.get<ClaveIA>('ia')]);
        if (!s || s.fin === null || !user) return;
        if (!ia?.activo) return this.historial.terminar(id, 'sin-ia', null, null, ahora);
        if (s.mensajes === 0) return this.historial.terminar(id, 'sin-ia', null, 'No hubo chat para resumir', ahora);
        if (this.historial.resumenesDesde(ahora - DIA_MS) >= RESUMENES_POR_DIA) {
            return this.historial.terminar(id, 'sin-ia', null, `Ya se hicieron ${RESUMENES_POR_DIA} resúmenes hoy`, ahora);
        }

        const apiKey = await descifrar(this.env.CLAVE_MAESTRA, user.id, ia.cifrado);
        const datos = {
            inicio: s.inicio,
            fin: s.fin,
            mensajes: s.mensajes,
            picoMinuto: s.pico_minuto,
            follows: s.follows,
            subs: s.subs,
            regaladas: s.regaladas,
            kicks: s.kicks,
        };
        const r = await resumir(apiKey, datos, this.historial.mensajes(id));
        switch (r.tipo) {
            case 'ok':
                return this.historial.terminar(id, 'ok', r.resumen, null, ahora);
            case 'reintentar': {
                const espera = REINTENTOS_MS[intentos];
                if (espera === undefined) return this.historial.terminar(id, 'error', null, r.motivo, ahora);
                return this.historial.reintentarMasTarde(id, ahora + espera);
            }
            case 'clave-invalida': {
                // Mientras contestaba Anthropic pudieron borrarla o cargar otra
                const actual = await this.ctx.storage.get<ClaveIA>('ia');
                if (actual?.cifrado.iv === ia.cifrado.iv) await this.ctx.storage.put('ia', { ...actual, activo: false });
                return this.historial.terminar(id, 'error', null, `${r.motivo}: cargá una nueva en el panel`, ahora);
            }
            case 'error':
                return this.historial.terminar(id, 'error', null, r.motivo, ahora);
        }
    }

    /** Cuántas veces se desconectó el canal. */
    async generacion(): Promise<number> {
        return (await this.ctx.storage.get<number>('generacion')) ?? 0;
    }

    async usuario(): Promise<UsuarioKick | undefined> {
        return this.ctx.storage.get<UsuarioKick>('user');
    }

    /** Un webhook ya verificado. Se ignora si el canal no tiene login (A2) o si ya se reenvió (A4). */
    async evento(id: string, type: string, data: unknown): Promise<ResultadoEvento> {
        if (!(await this.usuario())) return 'sin-login';
        const ahora = Date.now();
        this.sql.exec('DELETE FROM vistos WHERE at < ?', ahora - VISTOS_MS);
        const nuevo = this.sql.exec('INSERT OR IGNORE INTO vistos (id, at) VALUES (?, ?)', id, ahora).rowsWritten > 0;
        if (!nuevo) return 'repetido';

        const mensaje = JSON.stringify({ type, data, at: ahora });
        await this.ctx.storage.put('ultimoEvento', ahora);
        this.sql.exec('INSERT INTO buffer (at, mensaje) VALUES (?, ?)', ahora, mensaje);
        this.sql.exec('DELETE FROM buffer WHERE at < ?', ahora - BUFFER_MS);
        this.sql.exec('DELETE FROM buffer WHERE n NOT IN (SELECT n FROM buffer ORDER BY n DESC LIMIT ?)', BUFFER_MAX);
        if (this.historial.alEvento(type, data, ahora).tipo === 'cerrado') await this.programar(ahora + ESPERA_RESUMEN_MS);

        for (const ws of this.ctx.getWebSockets()) {
            try {
                ws.send(mensaje);
            } catch {
                // se cerró: Cloudflare la saca sola
            }
        }
        return 'ok';
    }

    /** El WebSocket de la app: primero `relay.hello`, después lo que llegó desde `since`. */
    override async fetch(request: Request): Promise<Response> {
        if (request.headers.get('Upgrade') !== 'websocket') {
            return new Response('esperaba WebSocket', { status: 426 });
        }
        const [cliente, servidor] = Object.values(new WebSocketPair()) as [WebSocket, WebSocket];
        this.ctx.acceptWebSocket(servidor);
        const user = (await this.usuario()) ?? {};
        servidor.send(JSON.stringify({ type: 'relay.hello', data: { user } }));

        const since = Number(new URL(request.url).searchParams.get('since')) || 0;
        const desde = Math.max(since, Date.now() - BUFFER_MS);
        for (const fila of this.sql.exec<{ mensaje: string }>(
            'SELECT mensaje FROM buffer WHERE at > ? ORDER BY n',
            desde,
        )) {
            servidor.send(fila.mensaje);
        }
        return new Response(null, { status: 101, webSocket: cliente });
    }

    override async webSocketClose(ws: WebSocket, code: number): Promise<void> {
        try {
            ws.close(code === 1005 ? 1000 : code);
        } catch {
            // ya estaba cerrada
        }
    }

    private cifrarTokens(canal: number, tokens: Tokens): Promise<Cifrado> {
        return cifrar(this.env.CLAVE_MAESTRA, canal, JSON.stringify(tokens));
    }

    /** La renovación en curso: Kick cambia el token al renovarlo, así que dos a la vez se pisan. */
    private renovando: Promise<Tokens> | null = null;

    private async tokens(): Promise<Tokens> {
        const { tokens } = await this.leerTokens();
        if (!vencido(tokens)) return tokens;
        this.renovando ??= this.renovar().finally(() => {
            this.renovando = null;
        });
        return this.renovando;
    }

    private async renovar(): Promise<Tokens> {
        const { canal, tokens } = await this.leerTokens();
        if (!vencido(tokens)) return tokens;
        const nuevos = await renovarTokens({
            refresh: tokens.refresh,
            clientId: this.env.KICK_CLIENT_ID,
            clientSecret: this.env.KICK_CLIENT_SECRET,
        });
        await this.ctx.storage.put('tokens', await this.cifrarTokens(canal, nuevos));
        return nuevos;
    }

    private async leerTokens(): Promise<{ canal: number; tokens: Tokens }> {
        const [user, guardado] = await Promise.all([this.usuario(), this.ctx.storage.get<Cifrado | Tokens>('tokens')]);
        if (!user || !guardado) throw new Error('sin sesión de Kick');
        // Los logins viejos los tienen sin cifrar: quedan cifrados al renovarse
        const tokens =
            'datos' in guardado
                ? (JSON.parse(await descifrar(this.env.CLAVE_MAESTRA, user.id, guardado)) as Tokens)
                : guardado;
        return { canal: user.id, tokens };
    }

    /** Escribir y moderar en el chat del streamer: solo lo de la lista y siempre en SU canal. */
    async pedirAKick(pedido: PedidoKick): Promise<{ status: number; cuerpo: RespuestaKick }> {
        if (!pedidoPermitido(pedido.method, pedido.path)) {
            return { status: 403, cuerpo: { ok: false, error: 'pedido no permitido' } };
        }
        const user = await this.usuario();
        const body = pedido.body && typeof pedido.body === 'object' ? { ...pedido.body } : undefined;
        if (body && 'broadcaster_user_id' in body) body.broadcaster_user_id = user?.id;
        try {
            const tokens = await this.tokens();
            const res = await api(pedido.path, tokens.access, { method: pedido.method, body });
            const data = res && typeof res === 'object' && 'data' in res ? res.data : null;
            return { status: 200, cuerpo: { ok: true, data } };
        } catch (e) {
            return { status: 502, cuerpo: { ok: false, error: e instanceof Error ? e.message : String(e) } };
        }
    }

    /** Cerrar sesión: baja las suscripciones en Kick (A3), borra todo y cierra los WebSockets. */
    async olvidar(): Promise<void> {
        const suscripciones = (await this.ctx.storage.get<string[]>('suscripciones')) ?? [];
        try {
            const tokens = await this.tokens();
            await desuscribir(tokens.access, suscripciones);
        } catch {
            // Si Kick falla, igual se olvida todo acá: sin login, sus webhooks se ignoran (A2)
        }
        await this.ctx.storage.deleteAlarm();
        const siguiente = (await this.generacion()) + 1;
        await this.ctx.storage.deleteAll();
        // Lo único que queda: un contador que deja sin efecto las sesiones anteriores, también las del panel
        await this.ctx.storage.put('generacion', siguiente);
        this.crearTablas();
        for (const ws of this.ctx.getWebSockets()) ws.close(WS_SESION_CERRADA, 'sesión cerrada');
    }
}

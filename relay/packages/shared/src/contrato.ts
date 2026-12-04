// Contrato entre el relay y Streamer Hub (specs/002-contrato-app.md).
// Cambiar algo acá rompe la app de escritorio: hacerlo solo junto con un cambio en la app.

/** Código que genera la app para unir el login del navegador con su sesión. */
export const PAIR_RE = /^[A-Za-z0-9_-]{16,64}$/;

/** Código de un solo uso que el relay entrega solo al navegador que autorizó (specs/006). */
export const CODIGO_RE = /^[A-Za-z0-9_-]{43}$/;

/** El puerto local donde la app espera la vuelta del login. `null` si no sirve (specs/006). */
export function puertoDeVuelta(texto: string | null): number | null {
    if (!texto || !/^[0-9]{4,5}$/.test(texto)) return null;
    const puerto = Number(texto);
    return puerto >= 1024 && puerto <= 65535 ? puerto : null;
}

/** Eventos de Kick que el relay pide para cada canal (todos versión 1). */
export const EVENTOS_KICK = [
    'chat.message.sent',
    'channel.followed',
    'channel.subscription.new',
    'channel.subscription.renewal',
    'channel.subscription.gifts',
    'kicks.gifted',
    'channel.reward.redemption.updated',
    'livestream.status.updated',
] as const;

export type EventoKick = (typeof EVENTOS_KICK)[number];

/** Permisos de OAuth que pide el relay. */
export const SCOPES_KICK = [
    'user:read',
    'channel:read',
    'events:subscribe',
    'chat:write',
    'moderation:ban',
    'moderation:chat_message:manage',
    'channel:rewards:read',
] as const;

export interface UsuarioKick {
    id: number;
    name: string;
}

/** Respuesta de `GET /pair/<X>?code=<C>`. */
export type RespuestaPair =
    | { ok: false; pending?: true }
    | { ok: true; session: string; user: UsuarioKick };

/** Primer mensaje del WebSocket. */
export interface MensajeHola {
    type: 'relay.hello';
    data: { user: Partial<UsuarioKick> };
}

/** Un evento de Kick reenviado a la app. `at` es la hora de llegada al relay, en ms desde epoch. */
export interface MensajeEvento {
    type: string;
    data: unknown;
    at: number;
}

export type MensajeWs = MensajeHola | MensajeEvento;

/** Lo que la app puede pedirle a Kick por `POST /kick`. */
export interface PedidoKick {
    method: string;
    path: string;
    body?: Record<string, unknown>;
}

export type RespuestaKick = { ok: true; data: unknown } | { ok: false; error: string };

/** Código de cierre del WebSocket cuando la sesión se cerró. */
export const WS_SESION_CERRADA = 4001;

/** Ventana y tamaño del buffer de reconexión. */
export const BUFFER_MS = 2 * 60 * 1000;
export const BUFFER_MAX = 50;

/** Operaciones permitidas por `POST /kick`: solo escribir y moderar en el canal propio. */
export function pedidoPermitido(method: string, path: string): boolean {
    return (
        (method === 'POST' && path === '/public/v1/chat') ||
        ((method === 'POST' || method === 'DELETE') && path === '/public/v1/moderation/bans') ||
        (method === 'DELETE' && /^\/public\/v1\/chat\/[\w-]{1,64}$/.test(path))
    );
}

// --- API del panel (specs/004-panel.md). No es parte del contrato con la app. ---

/** Respuesta de `GET /api/estado`. */
export interface EstadoPanel {
    user: UsuarioKick | null;
    kick: { conectado: boolean; suscripciones: number };
    /** Hora del último evento recibido, en ms desde epoch, o null si no hubo. */
    ultimoEvento: number | null;
    ia: EstadoIA;
}

/** Respuesta de `POST /api/ticket`: para abrir `/ws?ticket=…` desde el navegador. */
export interface TicketWs {
    ticket: string;
    /** Cuándo vence, en ms desde epoch. */
    vence: number;
}

/** Vida de un ticket del WebSocket, en segundos (el mínimo que acepta Workers KV). */
export const VIDA_TICKET_S = 60;

// --- Historial y resúmenes con IA (specs/005-historial-ia.md) ---

export const TONOS = ['tranquilo', 'picante', 'festivo', 'tenso'] as const;

export interface ResumenIA {
    titulo: string;
    resumen: string;
    momentos: { minuto: number; descripcion: string }[];
    temas: string[];
    tono: (typeof TONOS)[number];
}

export type EstadoResumen = 'en-vivo' | 'pendiente' | 'ok' | 'error' | 'sin-ia';

export interface StreamPanel {
    id: number;
    inicio: number;
    fin: number | null;
    mensajes: number;
    picoMinuto: number;
    follows: number;
    subs: number;
    regaladas: number;
    kicks: number;
    top: { usuario: string; mensajes: number }[];
    estadoResumen: EstadoResumen;
    motivo: string | null;
    resumen: ResumenIA | null;
}

export interface EstadoIA {
    /** Los últimos 4 caracteres de la clave guardada, o null. La clave nunca sale del relay. */
    clave: string | null;
    activo: boolean;
    resumenesHoy: number;
}

export const RESUMENES_POR_DIA = 3;

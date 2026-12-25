'use client';

// Eventos del canal en vivo: el navegador pide un ticket al panel y abre el WebSocket del relay con él.
// La sesión nunca llega al navegador.

import type { MensajeWs, TicketWs } from '@relay-oficial/shared';
import { useEffect, useRef, useState } from 'react';
import { describir, type EventoVisible } from '@/lib/eventos';
import { urlWs } from '@/lib/sesion';

const MAX_EVENTOS = 100;
const ETIQUETAS: Record<EventoVisible['tipo'], string> = {
    chat: 'Chat',
    follow: 'Follow',
    sub: 'Sub',
    regalo: 'Regalo',
    kicks: 'KICKs',
    canje: 'Canje',
    stream: 'Directo',
    otro: 'Evento',
};

type Estado = 'conectando' | 'conectado' | 'reconectando' | 'sin-sesion';

const hora = (at: number) => new Date(at).toLocaleTimeString('es-AR', { hour: '2-digit', minute: '2-digit' });

export function EventosEnVivo({ relayUrl }: { relayUrl: string }) {
    const [eventos, setEventos] = useState<(EventoVisible & { id: number })[]>([]);
    // Una clave estable por evento: así solo se anima el que recién llega
    const ultimoId = useRef(0);
    // Hasta dónde se recibió: al reconectar, el relay manda solo lo que falta
    const desde = useRef(0);
    const [estado, setEstado] = useState<Estado>('conectando');

    useEffect(() => {
        let ws: WebSocket | null = null;
        let reintento: ReturnType<typeof setTimeout> | undefined;
        let espera = 1000;
        let cerrado = false;

        async function conectar() {
            const res = await fetch('/api/ticket', { method: 'POST' }).catch(() => null);
            if (cerrado) return;
            if (res?.status === 401) {
                setEstado('sin-sesion');
                return;
            }
            if (!res?.ok) return programar();
            const { ticket }: TicketWs = await res.json();
            ws = new WebSocket(urlWs(relayUrl, ticket, desde.current));
            ws.onopen = () => {
                espera = 1000;
                setEstado('conectado');
            };
            ws.onmessage = (e) => {
                if (e.data === 'pong') return;
                const m = JSON.parse(String(e.data)) as MensajeWs;
                if (m.type === 'relay.hello' || !('at' in m)) return;
                desde.current = Math.max(desde.current, m.at);
                const visible = { ...describir(m.type, m.data, m.at), id: ++ultimoId.current };
                setEventos((antes) => [visible, ...antes].slice(0, MAX_EVENTOS));
            };
            ws.onclose = (e) => {
                if (cerrado) return;
                if (e.code === 4001) {
                    setEstado('sin-sesion');
                    return;
                }
                programar();
            };
        }

        function programar() {
            setEstado('reconectando');
            reintento = setTimeout(() => void conectar(), espera);
            espera = Math.min(espera * 2, 30_000);
        }

        // El ping evita que algún proxy corte la conexión inactiva
        const ping = setInterval(() => ws?.readyState === WebSocket.OPEN && ws.send('ping'), 30_000);
        void conectar();
        return () => {
            cerrado = true;
            clearTimeout(reintento);
            clearInterval(ping);
            ws?.close();
        };
    }, [relayUrl]);

    const textoEstado: Record<Estado, string> = {
        conectando: 'Conectando…',
        conectado: 'En vivo',
        reconectando: 'Reconectando…',
        'sin-sesion': 'Sin conexión: el canal se desconectó',
    };

    return (
        <>
            <div className="cabecera" style={{ marginBottom: 12 }}>
                <h2>Eventos en vivo</h2>
                <span className="suave" role="status" aria-live="polite">
                    <span className={`punto ${estado === 'conectado' ? 'vivo' : estado === 'sin-sesion' ? 'error' : ''}`} />
                    {textoEstado[estado]}
                </span>
            </div>
            {eventos.length === 0 ? (
                <p className="suave">
                    Todavía no llegó nada. Escribí en tu chat de Kick y el mensaje aparece acá en un segundo.
                </p>
            ) : (
                <ol className="eventos" aria-label="Eventos recientes">
                    {eventos.map((e) => (
                        <li key={e.id}>
                            <span className={`etiqueta ${e.tipo}`}>{ETIQUETAS[e.tipo]}</span>
                            <span>
                                <span className="quien">{e.quien}</span>
                                {e.texto}
                            </span>
                            <time dateTime={new Date(e.at).toISOString()}>{hora(e.at)}</time>
                        </li>
                    ))}
                </ol>
            )}
        </>
    );
}

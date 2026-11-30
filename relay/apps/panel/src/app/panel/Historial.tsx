import type { StreamPanel } from '@relay-oficial/shared';
import { duracion, fecha, miles } from '@/lib/historial';

const ESTADOS: Record<StreamPanel['estadoResumen'], string> = {
    'en-vivo': 'En vivo',
    pendiente: 'Resumiendo…',
    ok: 'Resumen listo',
    error: 'Sin resumen',
    'sin-ia': 'Sin resumen con IA',
};

export function Historial({ streams }: { streams: StreamPanel[] }) {
    if (streams.length === 0) {
        return (
            <p className="suave">
                Todavía no hay directos guardados. Aparecen acá desde el próximo que hagas con Streamer Hub conectado.
            </p>
        );
    }
    return (
        <ol className="historial">
            {streams.map((s) => (
                <li key={s.id}>
                    <details open={s === streams[0] && s.resumen !== null}>
                        <summary>
                            <span className="titulo-stream">{s.resumen?.titulo ?? fecha(s.inicio)}</span>
                            <span className="suave">
                                {s.resumen ? `${fecha(s.inicio)} · ` : ''}
                                {duracion(s.inicio, s.fin)} · {ESTADOS[s.estadoResumen]}
                            </span>
                        </summary>
                        <dl className="numeros">
                            <div>
                                <dt>Mensajes</dt>
                                <dd>{miles(s.mensajes)}</dd>
                            </div>
                            <div>
                                <dt>Pico por minuto</dt>
                                <dd>{miles(s.picoMinuto)}</dd>
                            </div>
                            <div>
                                <dt>Follows</dt>
                                <dd>{miles(s.follows)}</dd>
                            </div>
                            <div>
                                <dt>Subs</dt>
                                <dd>{miles(s.subs)}</dd>
                            </div>
                            <div>
                                <dt>Regaladas</dt>
                                <dd>{miles(s.regaladas)}</dd>
                            </div>
                            <div>
                                <dt>KICKs</dt>
                                <dd>{miles(s.kicks)}</dd>
                            </div>
                        </dl>
                        {s.top.length > 0 && (
                            <p className="suave">
                                Escribieron más: {s.top.map((t) => `${t.usuario} (${miles(t.mensajes)})`).join(', ')}
                            </p>
                        )}
                        {s.resumen && (
                            <div className="resumen">
                                <p>{s.resumen.resumen}</p>
                                {s.resumen.momentos.length > 0 && (
                                    <ul>
                                        {s.resumen.momentos.map((m, i) => (
                                            <li key={i}>
                                                <strong>Minuto {m.minuto}:</strong> {m.descripcion}
                                            </li>
                                        ))}
                                    </ul>
                                )}
                                <p className="suave">
                                    Temas: {s.resumen.temas.join(', ')} · Tono: {s.resumen.tono}
                                </p>
                            </div>
                        )}
                        {s.motivo && <p className="suave">{s.motivo}</p>}
                    </details>
                </li>
            ))}
        </ol>
    );
}

import type { EstadoPanel, StreamPanel } from '@relay-oficial/shared';
import { cookies } from 'next/headers';
import { redirect } from 'next/navigation';
import { hace } from '@/lib/eventos';
import { estado, relayUrl, SesionVencida, streams } from '@/lib/relay';
import { COOKIE_SESION } from '@/lib/sesion';
import { EventosEnVivo } from './EventosEnVivo';
import { Historial } from './Historial';
import { ResumenesIA } from './ResumenesIA';

export const dynamic = 'force-dynamic';

export default async function Panel({ searchParams }: { searchParams: Promise<{ ia?: string; motivo?: string }> }) {
    const session = (await cookies()).get(COOKIE_SESION)?.value;
    if (!session) redirect('/');

    const { ia, motivo } = await searchParams;
    let datos: EstadoPanel;
    let lista: StreamPanel[];
    try {
        [datos, lista] = await Promise.all([estado(session), streams(session)]);
    } catch (e) {
        if (e instanceof SesionVencida) redirect('/salir-vencida');
        throw e;
    }

    const nombre = datos.user?.name || 'tu canal';
    return (
        <main>
            <header className="cabecera">
                <div>
                    <h1>{nombre}</h1>
                    <p className="suave">Panel de RelayOficial</p>
                </div>
                <form action="/salir" method="post">
                    <button className="boton secundario" type="submit">
                        Salir
                    </button>
                </form>
            </header>

            {!datos.kick.conectado && (
                <p className="aviso" role="status">
                    El relay no tiene un login vigente con Kick para este canal: los eventos no van a llegar. Volvé a
                    tocar «Conectar con Kick» en Streamer Hub.
                </p>
            )}

            <section className="hoja grilla" aria-label="Estado">
                <div className="dato">
                    <span className="suave">Conexión con Kick</span>
                    <strong>
                        <span className={`punto ${datos.kick.conectado ? 'vivo' : 'error'}`} aria-hidden />
                        {datos.kick.conectado ? 'Vigente' : 'Sin login'}
                    </strong>
                </div>
                <div className="dato">
                    <span className="suave">Suscripciones a eventos</span>
                    <strong>{datos.kick.suscripciones}</strong>
                </div>
                <div className="dato">
                    <span className="suave">Último evento</span>
                    <strong>{datos.ultimoEvento ? hace(datos.ultimoEvento) : 'Ninguno todavía'}</strong>
                </div>
            </section>

            <section className="hoja">
                <EventosEnVivo relayUrl={relayUrl()} />
            </section>

            <section className="hoja">
                <h2>Historial</h2>
                <Historial streams={lista} />
            </section>

            <section className="hoja">
                <ResumenesIA ia={datos.ia} {...(ia ? { aviso: ia } : {})} {...(motivo ? { motivo } : {})} />
            </section>
        </main>
    );
}

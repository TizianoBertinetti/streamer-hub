import type { EstadoPanel } from '@relay-oficial/shared';
import { cookies } from 'next/headers';
import { redirect } from 'next/navigation';
import { hace } from '@/lib/eventos';
import { estado, relayUrl, SesionVencida } from '@/lib/relay';
import { COOKIE_SESION } from '@/lib/sesion';
import { EventosEnVivo } from './EventosEnVivo';

export const dynamic = 'force-dynamic';

export default async function Panel() {
    const session = (await cookies()).get(COOKIE_SESION)?.value;
    if (!session) redirect('/');

    let datos: EstadoPanel;
    try {
        datos = await estado(session);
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
        </main>
    );
}

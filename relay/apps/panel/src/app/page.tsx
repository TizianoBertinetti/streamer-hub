import { cookies } from 'next/headers';
import { redirect } from 'next/navigation';
import { COOKIE_SESION } from '@/lib/sesion';

const ERRORES: Record<string, string> = {
    login: 'El login no coincide con este navegador. Volvé a entrar desde acá.',
    vencido: 'El login se venció o ya se usó. Probá de nuevo.',
    sesion: 'Tu sesión se cerró. Volvé a entrar.',
};

export default async function Inicio({ searchParams }: { searchParams: Promise<{ error?: string }> }) {
    if ((await cookies()).has(COOKIE_SESION)) redirect('/panel');
    const { error } = await searchParams;
    const mensaje = error ? ERRORES[error] : undefined;

    return (
        <main>
            <h1>RelayOficial</h1>
            <p className="suave">El puente entre la API oficial de Kick y Streamer Hub.</p>
            {mensaje && (
                <p className="aviso" role="alert">
                    {mensaje}
                </p>
            )}
            <section className="hoja">
                <p>
                    Entrá con tu cuenta de Kick para ver si tu canal está conectado y los eventos que llegan en vivo:
                    chat, follows, subs, regalos, KICKs y canjes.
                </p>
                <p className="suave">
                    Para los resúmenes con IA, el servidor guarda los mensajes del directo en curso y tu clave de Anthropic,
                    cifrada. Salir de acá no desconecta Streamer Hub.
                </p>
                <a className="boton" href="/login">
                    Entrar con Kick
                </a>
            </section>
        </main>
    );
}

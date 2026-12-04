'use client';

export default function Falla({ reset }: { error: Error; reset: () => void }) {
    return (
        <main>
            <h1>Algo falló</h1>
            <p className="aviso" role="alert">
                No se pudo cargar el panel. El relay puede no estar respondiendo.
            </p>
            <button className="boton" type="button" onClick={reset}>
                Probar de nuevo
            </button>
        </main>
    );
}

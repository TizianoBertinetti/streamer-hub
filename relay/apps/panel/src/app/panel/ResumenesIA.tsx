import { RESUMENES_POR_DIA, type EstadoIA } from '@relay-oficial/shared';

const AVISOS: Record<string, string> = {
    guardada: 'Listo: la clave quedó guardada y cifrada. El próximo directo va a tener su resumen.',
    borrada: 'La clave se borró del relay.',
    origen: 'El pedido no vino de este panel.',
};

export function ResumenesIA({ ia, aviso, motivo }: { ia: EstadoIA; aviso?: string; motivo?: string }) {
    const mensaje = aviso === 'error' ? `No se guardó la clave: ${motivo || 'Anthropic no la aceptó'}.` : aviso && AVISOS[aviso];
    return (
        <>
            <h2 id="ia">Resúmenes con IA</h2>
            <p className="suave">
                Al terminar cada directo, Claude Haiku resume el chat: qué pasó, los momentos fuertes y los temas. Usa tu
                propia clave de la API de Anthropic, así que el costo (unos centavos por mes) va a tu cuenta. Como mucho{' '}
                {RESUMENES_POR_DIA} por día. El chat se borra apenas se hace el resumen.
            </p>
            {mensaje && (
                <p className="aviso" role="status">
                    {mensaje}
                </p>
            )}
            {ia.clave ? (
                <div className="fila">
                    <span>
                        Clave guardada: <code>{ia.clave}</code> · {ia.activo ? 'Activados' : 'Apagados'} · Hoy:{' '}
                        {ia.resumenesHoy} de {RESUMENES_POR_DIA}
                    </span>
                    <form action="/ia/activar" method="post">
                        <input type="hidden" name="activo" value={ia.activo ? 'no' : 'si'} />
                        <button className="boton secundario" type="submit">
                            {ia.activo ? 'Apagar' : 'Prender'}
                        </button>
                    </form>
                    <form action="/ia/borrar" method="post">
                        <button className="boton secundario" type="submit">
                            Borrar clave
                        </button>
                    </form>
                </div>
            ) : (
                <form action="/ia/clave" method="post" className="fila">
                    <label htmlFor="clave" className="suave">
                        Clave de la API de Anthropic
                    </label>
                    <input
                        id="clave"
                        name="clave"
                        type="password"
                        autoComplete="off"
                        placeholder="sk-ant-…"
                        required
                        pattern="sk-ant-.{20,}"
                    />
                    <button className="boton" type="submit">
                        Guardar clave
                    </button>
                </form>
            )}
        </>
    );
}

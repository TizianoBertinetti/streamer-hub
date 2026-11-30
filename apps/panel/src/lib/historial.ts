// Formato del historial para el panel. Puro, para poder probarlo.

/** "1 h 23 min", "45 min" o "en vivo". */
export function duracion(inicio: number, fin: number | null): string {
    if (fin === null) return 'en vivo';
    const min = Math.max(1, Math.round((fin - inicio) / 60_000));
    const h = Math.floor(min / 60);
    return h > 0 ? `${h} h ${min % 60} min` : `${min} min`;
}

export function fecha(at: number): string {
    return new Date(at).toLocaleString('es-AR', {
        timeZone: 'America/Argentina/Buenos_Aires',
        weekday: 'short',
        day: 'numeric',
        month: 'short',
        hour: '2-digit',
        minute: '2-digit',
    });
}

const numero = new Intl.NumberFormat('es-AR');
export const miles = (n: number): string => numero.format(n);

/** Un pedido de formulario solo vale si viene del mismo origen (además de la cookie SameSite=Lax). */
export function mismoOrigen(origen: string | null, url: string): boolean {
    return origen !== null && origen === new URL(url).origin;
}

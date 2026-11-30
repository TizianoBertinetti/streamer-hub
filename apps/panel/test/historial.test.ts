import { describe, expect, it } from 'vitest';
import { duracion, miles, mismoOrigen } from '../src/lib/historial';

describe('duracion', () => {
    it('en minutos, en horas y en vivo', () => {
        expect(duracion(0, 45 * 60_000)).toBe('45 min');
        expect(duracion(0, 83 * 60_000)).toBe('1 h 23 min');
        expect(duracion(0, 10_000)).toBe('1 min');
        expect(duracion(0, null)).toBe('en vivo');
    });
});

describe('miles', () => {
    it('usa el separador argentino', () => {
        expect(miles(12345)).toBe('12.345');
    });
});

describe('mismoOrigen', () => {
    it('solo acepta formularios enviados desde el propio panel', () => {
        expect(mismoOrigen('https://panel.test', 'https://panel.test/ia/clave')).toBe(true);
        expect(mismoOrigen('https://malo.test', 'https://panel.test/ia/clave')).toBe(false);
        expect(mismoOrigen(null, 'https://panel.test/ia/clave')).toBe(false);
    });
});

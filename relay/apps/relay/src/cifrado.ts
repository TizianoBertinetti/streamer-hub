// Cifrado de lo que se guarda de cada streamer: su clave de Anthropic y los tokens de Kick.
// AES-256-GCM con una clave derivada por HKDF de CLAVE_MAESTRA y el id del canal: una clave cifrada no sirve
// en otro canal, y la maestra nunca se usa directo.

export interface Cifrado {
    iv: string;
    datos: string;
}

const enc = new TextEncoder();
const dec = new TextDecoder();

const aBase64 = (b: ArrayBuffer | Uint8Array): string => btoa(String.fromCharCode(...new Uint8Array(b)));
const deBase64 = (s: string): Uint8Array<ArrayBuffer> => Uint8Array.from(atob(s), (c) => c.charCodeAt(0));

async function claveDelCanal(maestra: string, canal: number): Promise<CryptoKey> {
    const bytes = deBase64(maestra);
    if (bytes.length < 32) throw new Error('CLAVE_MAESTRA tiene que tener al menos 32 bytes en base64');
    const base = await crypto.subtle.importKey('raw', bytes, 'HKDF', false, ['deriveKey']);
    return crypto.subtle.deriveKey(
        { name: 'HKDF', hash: 'SHA-256', salt: enc.encode('relay-oficial/claves-ia'), info: enc.encode(`canal:${canal}`) },
        base,
        { name: 'AES-GCM', length: 256 },
        false,
        ['encrypt', 'decrypt'],
    );
}

export async function cifrar(maestra: string, canal: number, texto: string): Promise<Cifrado> {
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const datos = await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, await claveDelCanal(maestra, canal), enc.encode(texto));
    return { iv: aBase64(iv), datos: aBase64(datos) };
}

export async function descifrar(maestra: string, canal: number, c: Cifrado): Promise<string> {
    const datos = await crypto.subtle.decrypt(
        { name: 'AES-GCM', iv: deBase64(c.iv) },
        await claveDelCanal(maestra, canal),
        deBase64(c.datos),
    );
    return dec.decode(datos);
}

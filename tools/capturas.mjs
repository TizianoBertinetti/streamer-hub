// Abre la app con datos ficticios y saca las capturas (1440×900, claro y oscuro):
//   npm run build && cargo build -p app --features tauri/custom-protocol
//   node tools/capturas.mjs <carpeta de salida> [ejecutable]
// Usa carpetas de datos propias y vacías; no toca las de la app instalada. No conecta ningún canal: el chat y
// el estado de las plataformas se le mandan a la ventana como si vinieran de la app.
import { spawn } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { chromium } from 'playwright-core';

const [out = 'dist/capturas', exe = 'target/debug/streamer_hub.exe'] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const data = mkdtempSync(join(tmpdir(), 'hub-capturas-'));
mkdirSync(join(data, 'datos'));
// Copia aparte: con el original abierto no se podría volver a compilar
const program = join(data, 'streamer_hub.exe');
copyFileSync(resolve(exe), program);

const el = (id, x, y, w, h) => ({ id, kind: id, x, y, w, h, props: {} });
writeFileSync(join(data, 'datos', 'hub_settings.json'), JSON.stringify({
    canvas: { version: 1, items: [
        el('chat', 30, 470, 560, 580), el('alerts', 420, 0, 760, 340), el('community', 1120, 0, 800, 580),
        el('goals', 0, 0, 520, 240), el('subathon', 1500, 620, 420, 240), el('nowplaying', 660, 860, 540, 200),
    ] },
}));

const port = 9351;
const app = spawn(program, [], {
    stdio: 'ignore',
    env: {
        ...process.env,
        HUB_DATA_DIR: join(data, 'datos'), APPDATA: data, LOCALAPPDATA: data, WEBVIEW2_USER_DATA_FOLDER: join(data, 'webview'),
        HUB_PORT_OFFSET: '300', HUB_BACKEND: resolve('backend'),
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
});
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const say = (plataforma, nombre, color, texto, insignias) => ({ plataforma, nombre, color, partes: [texto], insignias });
const CHAT = [
    say('kick', 'Ana_Gamer', '#4ADE80', 'hola chat, ¿cómo va el stream?', [{ texto: 'SUB' }]),
    say('twitch', 'beto', '#60A5FA', 'este es un mensaje bastante más largo que los demás, para ver cómo se acomoda en dos renglones'),
    say('kick', 'Kaori', '#F472B6', 'jajaja qué buena esa', [{ texto: 'VIP' }]),
    say('youtube', 'Lucas', '#FBBF24', 'totalmente de acuerdo'),
    say('tiktok', 'cami.r', '#FB7185', 'llegué tarde, ¿qué me perdí?'),
    say('kick', 'moderador', '#22D3EE', 'no hagan spam porfa', [{ texto: 'MOD' }]),
    say('twitch', 'dani_22', '#A78BFA', 'vamos con la segunda parte'),
    say('youtube', 'Eli', '#34D399', 'se escucha perfecto'),
    say('tiktok', 'fran', '#F97316', 'saludos desde Rosario'),
    say('kick', 'Ana_Gamer', '#4ADE80', '!clip', [{ texto: 'SUB' }]),
];

let browser;
try {
    for (let i = 0; i < 60 && !browser; i++) {
        await sleep(500);
        browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`).catch(() => null);
    }
    if (!browser) throw new Error('La app no abrió');
    const page = browser.contexts()[0].pages()[0];
    await page.setViewportSize({ width: 1440, height: 900 });
    await sleep(3000);

    const pedir = (clave, accion, datos = {}) => page.evaluate(
        ([clave, accion, datos]) => window.__TAURI_INTERNALS__.invoke('pedir', { clave, accion, datos }), [clave, accion, datos]);
    const emit = (event, payload) => page.evaluate(
        ([event, payload]) => window.__TAURI_INTERNALS__.invoke('plugin:event|emit', { event, payload }), [event, payload]);
    const go = async (name) => {
        await page.locator('nav button', { hasText: name }).or(page.getByRole('button', { name })).first().click();
        await sleep(1500);
    };
    // Las cuatro plataformas a la vista, como con los canales conectados
    const general = async () => {
        const { general } = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('empezar'));
        general.plataformas = Object.fromEntries(Object.keys(general.plataformas).map((k) => [k, { bien: true, error: '' }]));
        general.perfil = { nombre: 'canal_demo', foto: null };
        await emit('general', general);
    };

    await pedir('comunidad', 'agregar_meta', { nombre: 'Subs del mes', tipo: 'sub', objetivo: 50 }).catch((e) => console.log('meta:', e));
    await pedir('comunidad', 'ejemplo').catch((e) => console.log('encuesta:', e));
    await pedir('extensible', 'empezar').catch((e) => console.log('extensible:', e));
    await pedir('general', 'primeros_pasos', { valor: true }).catch((e) => console.log(e));

    const alerta = (tipo, plataforma, usuario, cantidad) => pedir('alertas', 'probar', { tipo, plataforma, usuario, cantidad, mensaje: '' });
    const shoot = async (name) => {
        for (const [dark, suffix] of [[false, ''], [true, '-oscuro']]) {
            await page.getByRole('button', { name: dark ? 'Oscuro' : 'Claro', exact: true }).click();
            await sleep(900);
            await general();
            await sleep(300);
            await page.screenshot({ path: join(out, `${name}${suffix}.png`) });
        }
    };

    // Alertas: con algunas de prueba en el registro
    await go('Alertas');
    for (const a of [['follow', 'youtube', 'Lucas', 1], ['gift', 'twitch', 'beto', 5], ['sub', 'kick', 'Kaori', 1]]) {
        await alerta(...a);
        await sleep(600);
    }
    await sleep(2500);
    await shoot('alertas');

    // Lienzo: una alerta visible en el editor (muestra de ejemplo) y el resto con su estado real
    await go('Lienzo');
    await sleep(4000);
    const editor = page.frames().find((f) => f.url().includes('edit=1'));
    await editor.click('.layer[data-id="subathon"] .name');
    // «Ahora suena» lee lo que suena en Windows: en la captura va un tema inventado
    const playing = page.frames().find((f) => new URL(f.url()).port === '3305');
    await playing.evaluate(() => render({
        visible: true, position: 'bottom-left', style: 'paper', cover: true, progress: true, sent: Date.now(),
        track: { title: 'Tarde en el muelle', artist: 'Los Ejemplos', app: 'Reproductor', status: 'Paused', position: 74, duration: 201, thumb: '' },
    }));
    await shoot('lienzo');

    // Directo: el chat de las cuatro plataformas
    await go('Directo');
    // Sin canales conectados la app muestra la bienvenida
    await emit('pantalla', { clave: 'inicio', datos: { bienvenida: false, primeros_pasos: false } });
    await sleep(500);
    await emit('chat', { lineas: CHAT.map((line, i) => ({ id: 100000 + i, ...line })), recibidos: CHAT.length });
    await sleep(800);
    await shoot('directo');
    console.log('Capturas en', resolve(out));
} finally {
    await browser?.close().catch(() => {});
    app.kill();
    await sleep(1500);
    rmSync(data, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
}

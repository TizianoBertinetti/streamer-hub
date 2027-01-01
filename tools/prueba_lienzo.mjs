// Prueba del Lienzo en Edge sin ventana, contra el servidor real con datos vacíos:
//   cargo build -p hub --example serve && npm run prueba:lienzo
// El editor vive en un marco de la app (http://tauri.localhost) y le manda los cambios por mensajes; acá esa
// ventana es una página de mentira que los guarda. HUB_PORT_OFFSET cambia los puertos (por defecto, +400).
import { spawn } from 'node:child_process';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { deflateSync, crc32 } from 'node:zlib';
import { chromium } from 'playwright-core';

const offset = Number(process.env.HUB_PORT_OFFSET || 400);
const port = (n) => 3000 + offset + n;
const BASE = `http://127.0.0.1:${port(11)}/`;

const data = mkdtempSync(join(tmpdir(), 'hub-lienzo-'));
mkdirSync(join(data, 'canvas'));
const chunk = (type, body) => {
    const out = Buffer.alloc(12 + body.length);
    out.writeUInt32BE(body.length, 0);
    out.write(type, 4);
    body.copy(out, 8);
    out.writeUInt32BE(crc32(out.subarray(4, 8 + body.length)), 8 + body.length);
    return out;
};
const head = Buffer.from([0, 0, 0, 2, 0, 0, 0, 2, 8, 2, 0, 0, 0]);
const pixels = deflateSync(Buffer.from([0, 200, 64, 43, 200, 64, 43, 0, 200, 64, 43, 200, 64, 43]));
writeFileSync(join(data, 'canvas', 'img-demo.png'),
    Buffer.concat([Buffer.from('89504e470d0a1a0a', 'hex'), chunk('IHDR', head), chunk('IDAT', pixels), chunk('IEND', Buffer.alloc(0))]));

const server = spawn(resolve('target/debug/examples/serve.exe'), [resolve('backend'), '-', String(offset), '-', '-', '-'],
    { env: { ...process.env, HUB_DATA_DIR: data }, stdio: 'ignore' });
let browser;

const TOOLS = ['aichar', 'videoshare', 'emotes', 'nowplaying', 'community', 'goals', 'leaderboard', 'subathon', 'chaos', 'kickplays', 'casino'];
const text = (id, x, y, w, h) => ({ id, kind: 'text', x, y, w, h, hidden: false, locked: false, props: { text: 'Hola', font: 'default', size: 48, color: '#ffffff', outline: 'thick', align: 'left' } });
const item = (kind, x, y, w, h, extra = {}) => ({ id: kind, kind, x, y, w, h, hidden: false, locked: false, props: {}, ...extra });
const image = (x, y, w, h) => item('image', x, y, w, h, { props: { file: 'img-demo.png', opacity: 100, fit: 'cover' } });

let page;
let frame;

// Abre el editor con una escena puesta, como si fuera la guardada
async function open(items) {
    await page?.close();
    page = await browser.newPage({ viewport: { width: 1180, height: 740 } });
    const errors = [];
    page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
    page.errors = errors;
    await page.addInitScript((items) => {
        let canvas;
        Object.defineProperty(window, 'HubCanvas', { configurable: true, get: () => canvas, set: (v) => { v.initial = { items }; canvas = v; } });
    }, items);
    await page.route('http://tauri.localhost/', (route) => route.fulfill({
        contentType: 'text/html',
        body: `<body style="margin:0"><iframe id="e" src="${BASE}?edit=1" style="width:1180px;height:740px;border:0"></iframe>
<script>window.saved = []; addEventListener('message', (e) => saved.push(JSON.parse(e.data)));</script>`,
    }));
    await page.goto('http://tauri.localhost/');
    frame = await (await page.$('#e')).contentFrame();
    await frame.waitForSelector('#bar');
    await frame.waitForFunction((n) => document.querySelectorAll('#stage > .item').length === n, items.length);
    await page.waitForTimeout(250);
}

const scale = () => frame.evaluate(() => document.getElementById('stage').getBoundingClientRect().width / 1920);
const place = (id) => frame.$eval(`.item[data-id="${id}"]`, (e) => ({ x: parseFloat(e.style.left), y: parseFloat(e.style.top), w: parseFloat(e.style.width), h: parseFloat(e.style.height) }));

// Arrastra desde un punto de la caja (en partes de su tamaño) y devuelve cuánto se movió, en píxeles de escena
async function drag(id, from = [0.5, 0.5], by = [40, 24]) {
    const before = await place(id);
    const box = await (await frame.$(`.item[data-id="${id}"]`)).boundingBox();
    const x = box.x + box.width * from[0];
    const y = box.y + box.height * from[1];
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + by[0] / 2, y + by[1] / 2, { steps: 4 });
    await page.mouse.move(x + by[0], y + by[1], { steps: 4 });
    await page.mouse.up();
    await page.waitForTimeout(200);
    const after = await place(id);
    return { dx: after.x - before.x, dy: after.y - before.y, expected: by[0] / await scale() };
}

// Se movió lo que se arrastró, con la tolerancia de las guías (6 px de pantalla)
async function moves(id, from, by, what = id) {
    const { dx, expected } = await drag(id, from, by);
    assert.ok(Math.abs(Math.abs(dx) - Math.abs(expected)) <= 16, `${what}: se movió ${Math.round(dx)} y se esperaban ~${Math.round(expected)}`);
}

const tests = {
    async 'cada elemento se mueve, al primer arrastre y al segundo'() {
        for (const kind of ['chat', 'alerts', ...TOOLS]) {
            await open([item(kind, 400, 300, 700, 420)]);
            await moves(kind, [0.5, 0.5], [40, 24], `${kind}, primer arrastre`);
            await moves(kind, [0.5, 0.5], [-40, -24], `${kind}, segundo arrastre`);
        }
    },
    async 'texto e imagen también'() {
        for (const one of [text('t', 300, 300, 480, 90), image(300, 300, 400, 300)]) {
            await open([one]);
            await moves(one.id, [0.2, 0.5], [40, 24]);
            await moves(one.id, [0.2, 0.5], [-40, -24]);
        }
    },
    async 'algo muy chico se sigue moviendo después de elegido'() {
        await open([text('t', 600, 400, 40, 20)]);
        await moves('t', [0.5, 0.5], [40, 24], 'chico, primer arrastre');
        await moves('t', [0.5, 0.5], [40, 24], 'chico, segundo arrastre');
    },
    async 'lo tapado por algo grande se agarra'() {
        await open([text('t', 300, 300, 200, 60), image(0, 0, 1920, 1080), item('emotes', 0, 0, 1920, 1080)]);
        await moves('t', [0.5, 0.5], [40, 24]);
        const big = await place('image');
        assert.deepEqual([big.x, big.y], [0, 0], 'lo de encima no se movió');
    },
    async 'lo elegido se arrastra aunque haya algo chico encima, y un clic elige lo de adelante'() {
        await open([item('chat', 300, 200, 800, 700), text('t', 500, 400, 300, 80)]);
        await frame.click('.layer[data-id="chat"] .name');
        await moves('chat', [0.4, 0.33], [40, 24], 'chat elegido, agarrado por donde está el texto');
        const box = await (await frame.$('.item[data-id="t"]')).boundingBox();
        await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
        assert.equal(await frame.$eval('.item.selected', (e) => e.dataset.id), 't');
    },
    async 'lo fijado no se mueve y no tapa'() {
        await open([text('t', 300, 300, 400, 200), item('casino', 300, 300, 200, 100, { locked: true })]);
        await moves('t', [0.2, 0.2], [40, 24], 'lo de abajo de un elemento fijado');
        await open([item('casino', 300, 300, 420, 440, { locked: true })]);
        assert.equal((await drag('casino')).dx, 0);
    },
    async 'en el borde y casi afuera se recupera'() {
        await open([item('chat', -500, 200, 560, 560)]);
        await moves('chat', [0.95, 0.5], [60, 0]);
        await open([item('chat', 1900, 1060, 560, 560)]);
        await moves('chat', [0.01, 0.01], [-60, -30]);
    },
    async 'lo oculto no carga, y elegido se ve y se mueve'() {
        await open([item('casino', 300, 300, 420, 440, { hidden: true })]);
        assert.equal(await frame.$$eval('.item iframe', (f) => f.length), 0);
        await frame.click('.layer[data-id="casino"] .name');
        await moves('casino', [0.5, 0.5], [40, 24]);
        await frame.click('.layer[data-id="casino"] button:has-text("Mostrar")');
        await frame.waitForSelector('.item iframe');
    },
    async 'las flechas mueven y los tiradores agrandan'() {
        await open([item('nowplaying', 300, 300, 540, 200)]);
        await frame.click('.layer[data-id="nowplaying"] .name');
        await frame.press('.layer[data-id="nowplaying"] .name', 'Shift+ArrowRight');
        await frame.press('body', 'ArrowDown');
        assert.deepEqual(await place('nowplaying'), { x: 310, y: 301, w: 540, h: 200 });
        const handle = await (await frame.$('.moveable-control.moveable-se')).boundingBox();
        await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
        await page.mouse.down();
        await page.mouse.move(handle.x + 80, handle.y + 40, { steps: 8 });
        await page.mouse.up();
        await page.waitForTimeout(200);
        const big = await place('nowplaying');
        assert.ok(big.w > 600 && big.h > 230, `quedó de ${big.w}×${big.h}`);
    },
    async 'agregar desde el menú, una sola vez cada herramienta, y reordenar'() {
        await open([]);
        for (const kind of ['chat', 'alerts', ...TOOLS]) await frame.selectOption('#add', kind);
        await frame.selectOption('#add', 'text');
        await frame.selectOption('#add', 'text');
        await page.waitForTimeout(400);
        const saved = () => page.evaluate(() => saved.filter((m) => m.type === 'save').at(-1).scene.items.map((i) => i.kind));
        assert.deepEqual(await saved(), ['chat', 'alerts', ...TOOLS, 'text', 'text']);
        assert.equal(await frame.$$eval('#add option:disabled', (o) => o.length), TOOLS.length + 2, 'las herramientas puestas quedan apagadas');
        await frame.click('.layer[data-id^="chat"] button[aria-label="Traer adelante"]');
        await page.waitForTimeout(400);
        assert.deepEqual((await saved()).slice(0, 2), ['alerts', 'chat']);
    },
    async 'en el editor ningún marco tapa lo de abajo'() {
        await open(TOOLS.map((kind) => item(kind, 0, 0, 1920, 1080)));
        await page.waitForTimeout(2000);
        const frames = page.frames().filter((f) => new URL(f.url()).port !== String(port(11)) && f.url().startsWith('http://') && !f.url().includes('tauri'));
        assert.equal(frames.length, TOOLS.length - 1, 'VideoShare no carga en el editor');
        for (const child of frames) {
            assert.equal(await child.evaluate(() => getComputedStyle(document.body).backgroundColor), 'rgba(0, 0, 0, 0)', child.url());
        }
    },
    async 'en OBS cada herramienta carga su página, transparente y sin errores'() {
        await page?.close();
        page = await browser.newPage({ viewport: { width: 1920, height: 1080 } });
        const errors = [];
        page.on('console', (m) => { if (m.type() === 'error' && !m.location().url.endsWith('/favicon.ico')) errors.push(`${m.text()} ${m.location().url}`); });
        page.on('pageerror', (e) => errors.push(e.message));
        await page.goto(BASE);
        await page.waitForTimeout(500);
        const items = TOOLS.map((kind, i) => item(kind, i * 100, i * 50, 400, 300));
        await page.evaluate((items) => window.HubCanvas.render({ items }), items);
        // VideoShare pasa la página a localhost
        await page.waitForURL(/localhost/);
        await page.waitForLoadState();
        await page.waitForTimeout(500);
        await page.evaluate((items) => window.HubCanvas.render({ items }), items);
        await page.waitForTimeout(2500);
        const frames = await page.$$eval('.item > iframe', (f) => f.map((e) => [e.title, e.src]));
        assert.equal(frames.length, TOOLS.length, JSON.stringify(frames));
        for (const [kind, src] of frames) {
            const child = page.frames().find((f) => f.url() === src);
            assert.ok(child, `${kind}: no cargó ${src}`);
            assert.ok(await child.evaluate(() => !!window.io), `${kind}: la página no es la del overlay`);
            assert.equal(await child.evaluate(() => getComputedStyle(document.body).backgroundColor), 'rgba(0, 0, 0, 0)', `${kind} tapa lo de abajo`);
        }
        assert.deepEqual(errors.filter((e) => !/youtube|tiktok/i.test(e)), []);
    },
};

let failed = 0;
try {
    for (let i = 0; i < 100 && !(await fetch(BASE).catch(() => null)); i++) await new Promise((r) => setTimeout(r, 100));
    // El editor se sirve desde 127.0.0.1 y la ventana de mentira, desde otro nombre: sin esto Edge lo bloquea
    browser = await chromium.launch({ channel: 'msedge', args: ['--disable-features=LocalNetworkAccessChecks'] });
    const only = process.argv[2];
    for (const [name, test] of Object.entries(tests)) {
        if (only && !name.includes(only)) continue;
        try {
            await test();
            console.log(`ok    ${name}`);
        } catch (error) {
            failed += 1;
            console.log(`FALLA ${name}\n      ${error.message}`);
        }
    }
} finally {
    await browser?.close();
    server.kill();
    await new Promise((r) => setTimeout(r, 300));
    rmSync(data, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);

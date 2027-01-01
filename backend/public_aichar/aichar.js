// Overlay de los Personajes IA (fuente de navegador para OBS). La app (aichar.py) decide quién habla
// y manda:
//   aichar_state  { subtitles, only_talking, characters: [{id, name, kind: 'png'|'live2d', idle, talk, expressions,
//                   model, mouth, position, height, mirror, bounce}] }
//   aichar_think  { char }                       → globo con puntos mientras la IA piensa
//   aichar_say    { id, char, text, expression, audio, duration, volume, speed, muted }
//                 muted: la voz suena desde la app (otra salida de audio); acá solo se mueve la boca
//   aichar_stop   {}                              → cortar
// Acá se reproduce la voz (speech/*.wav), se mueve la boca con el volumen y se avisa "aichar_done".
// ?char=<id> muestra un solo personaje (para ubicarlo a mano en OBS); ?preview=1 sin sonido salvo &sound=1.
// Con only_talking el personaje aparece al hablar y se va con el globo (en la vista previa queda tenue).
const params = new URLSearchParams(location.search);
const isPreview = params.has('preview');
const onlyChar = params.get('char');
const withSound = !isPreview || params.has('sound');
const socket = io();
const stage = document.getElementById('stage');
if (isPreview) document.body.classList.add('preview');
// En el editor del lienzo se ve como en OBS, sin el fondo de la vista previa
if (params.has('lienzo')) document.body.classList.add('lienzo');
if (onlyChar) document.body.classList.add('single');

// Todo local (vendor/LEEME.md): nada de CDNs corriendo en un origen al que el servidor le da permisos.
// El motor de Live2D (Cubism Core) tiene licencia propia: no va en el repo, lo baja la app a pedido.
const CUBISM_CORE = 'vendor/live2dcubismcore.min.js';
const LIVE2D_LIBS = [CUBISM_CORE, 'vendor/pixi.min.js', 'vendor/pixi-live2d-display-cubism4.min.js'];

const actors = {};     // id -> actor
let audioCtx = null;
let speech = null;     // lo que está hablando: {id, actor, source, analyser, buf, until, text}
let level = 0;         // volumen suavizado (0..1)
let live2dReady = null;
let lastState = null;

// Un personaje con su propia fuente (?char=) avisa que es suyo: el overlay general no lo muestra ni lo
// hace hablar, así no habla dos veces si en OBS están los dos links (N-15). La vista previa no cambia.
const claimed = {};        // id -> último aviso
const CLAIM_MS = 12000;
function ownedElsewhere(id) {
    return !onlyChar && !isPreview && Date.now() - (claimed[id] || 0) < CLAIM_MS;
}

// ---------------------------------------------------------------------------
// Personajes
// ---------------------------------------------------------------------------
function render(state, periodic = false) {
    lastState = state;
    document.body.classList.toggle('no-subs', state.subtitles === false);
    document.body.classList.toggle('only-talking', state.only_talking !== false);
    const list = (state.characters || []).filter(c => (!onlyChar || c.id === onlyChar) && !ownedElsewhere(c.id));
    const keep = new Set(list.map(c => c.id));
    for (const id of Object.keys(actors)) {
        if (!keep.has(id)) removeActor(id);
    }
    for (const c of list) {
        const key = JSON.stringify(c);
        // Un Live2D que falló (por ejemplo, sin el motor) se vuelve a armar con cada estado nuevo
        if (actors[c.id] && actors[c.id].key === key && (periodic || !actors[c.id].failed)) continue;
        if (actors[c.id]) removeActor(c.id);
        actors[c.id] = createActor(c, key);
    }
    document.body.classList.toggle('empty', list.length === 0);
}

function createActor(data, key) {
    const el = document.createElement('div');
    el.className = `actor ${['left', 'center', 'right'].includes(data.position) ? data.position : 'right'}`;
    el.classList.toggle('mirror', !!data.mirror);
    const bubble = document.createElement('div');
    bubble.className = 'bubble';
    // .full (invisible) le da al globo su tamaño final; .live se va escribiendo encima
    bubble.innerHTML = '<div class="who"><span class="mark"></span><span class="tag-ink"></span></div>'
        + '<div class="text"><span class="full"></span><span class="live"></span></div>';
    bubble.querySelector('.tag-ink').textContent = data.name || '';
    const body = document.createElement('div');
    body.className = 'body';
    const height = Math.max(120, Math.min(1080, Number(data.height) || 480));
    body.style.height = `${height}px`;
    el.append(bubble, body);
    stage.appendChild(el);

    const actor = { data, key, el, bubble, body, height, expression: '', mouth: 0, hideTimer: null };
    if (data.kind === 'live2d' && data.model) {
        loadLive2D(actor);
    } else {
        buildPng(actor);
    }
    return actor;
}

function removeActor(id) {
    const actor = actors[id];
    if (!actor) return;
    if (speech && speech.actor === actor) stopSpeech(false);
    if (actor.app) actor.app.destroy(true, { children: true });
    actor.el.remove();
    delete actors[id];
}

// --- PNG: imagen quieta + imagen con la boca abierta (opcional), por expresión ---
function buildPng(actor) {
    actor.body.innerHTML = '';
    const { idle, talk } = pngImages(actor);
    if (!idle) {
        const seal = document.createElement('span');
        seal.className = 'seal';
        seal.textContent = (actor.data.name || '?').trim().charAt(0).toUpperCase();
        seal.style.width = seal.style.height = `${actor.height * 0.6}px`;
        seal.style.fontSize = `${actor.height * 0.36}px`;
        actor.body.style.height = `${actor.height * 0.6}px`;
        actor.body.appendChild(seal);
        return;
    }
    actor.body.style.height = `${actor.height}px`;
    const img = document.createElement('img');
    img.className = 'idle' + (talk ? ' has-talk' : '');
    img.src = idle;
    actor.body.appendChild(img);
    if (talk) {
        const open = document.createElement('img');
        open.className = 'talk';
        open.src = talk;
        actor.body.appendChild(open);
    }
}

function pngImages(actor) {
    const d = actor.data;
    // La expresión reemplaza a las dos imágenes; si no tiene imagen propia, quedan las de siempre
    const ex = (d.expressions || []).find(e => e.name === actor.expression && e.idle);
    return ex ? { idle: ex.idle, talk: ex.talk || '' } : { idle: d.idle, talk: d.talk };
}

function setExpression(actor, name) {
    if (actor.expression === (name || '')) return;
    actor.expression = name || '';
    if (actor.data.kind === 'live2d') {
        if (!actor.model) return;
        try {
            if (name) actor.model.expression(name);
            else actor.model.internalModel.motionManager.expressionManager?.resetExpression();
        } catch (e) { /* expresión que el modelo no tiene */ }
    } else {
        buildPng(actor);
    }
}

// --- Live2D (Cubism 3/4: .model3.json) con pixi-live2d-display ---
function loadScript(src) {
    return new Promise((resolve, reject) => {
        const s = document.createElement('script');
        s.src = src;
        s.onload = resolve;
        s.onerror = () => reject(new Error(`no se pudo cargar ${src}`));
        document.head.appendChild(s);
    });
}

function ensureLive2D() {
    if (!live2dReady) {
        live2dReady = LIVE2D_LIBS.reduce((p, src) => p.then(() => loadScript(src)), Promise.resolve());
    }
    return live2dReady;
}

async function loadLive2D(actor) {
    const canvas = document.createElement('canvas');
    actor.body.appendChild(canvas);
    try {
        await ensureLive2D();
        if (!actors[actor.data.id] || actors[actor.data.id] !== actor) return;  // lo cambiaron mientras cargaba
        const app = new PIXI.Application({ view: canvas, backgroundAlpha: 0, width: 10, height: 10, autoStart: true });
        actor.app = app;
        const model = await PIXI.live2d.Live2DModel.from(actor.data.model, { autoInteract: false });
        const scale = actor.height / model.height;
        model.scale.set(scale);
        app.renderer.resize(Math.ceil(model.width), actor.height);
        app.stage.addChild(model);
        actor.model = model;
        const mouth = actor.data.mouth || 'ParamMouthOpenY';
        // Después de las animaciones del modelo: la boca la maneja el volumen de la voz
        model.internalModel.on('beforeModelUpdate', () => {
            if (actor.mouth > 0.001) {
                model.internalModel.coreModel.setParameterValueById(mouth, actor.mouth);
            }
        });
        if (actor.expression) {
            const name = actor.expression;
            actor.expression = '';
            setExpression(actor, name);
        }
    } catch (e) {
        console.error('[Personajes IA] Live2D:', e);
        actor.failed = true;
        canvas.remove();
        buildPng(actor);
        const tag = document.createElement('div');
        tag.className = 'error-tag';
        tag.textContent = String(e && e.message).includes(CUBISM_CORE)
            ? 'Falta el motor de Live2D: bajalo desde Personajes IA, en la app'
            : 'No se pudo cargar el modelo Live2D';
        actor.body.appendChild(tag);
        live2dReady = null;   // que lo vuelva a intentar cuando cambie el estado (por si recién lo bajaron)
    }
}

// ---------------------------------------------------------------------------
// Globo
// ---------------------------------------------------------------------------
function showBubble(actor, text, thinking) {
    clearTimeout(actor.hideTimer);
    const b = actor.bubble;
    b.classList.toggle('thinking', !!thinking);
    b.querySelector('.full').textContent = text || '';
    b.querySelector('.live').textContent = '';
    b.classList.remove('hide');
    b.classList.add('show');
}

function hideBubble(actor, delay = 0) {
    clearTimeout(actor.hideTimer);
    actor.hideTimer = setTimeout(() => {
        if (!speech || speech.actor !== actor) actor.el.classList.remove('visible');
        const b = actor.bubble;
        if (!b.classList.contains('show')) return;
        b.classList.remove('show', 'thinking');
        b.classList.add('hide');
        setTimeout(() => b.classList.remove('hide'), 420);
    }, delay);
}

// ---------------------------------------------------------------------------
// Voz
// ---------------------------------------------------------------------------
// Si la voz no se puede reproducir, se avisa en pantalla un rato (además de la consola)
function showAudioError(actor) {
    let tag = actor.body.querySelector('.error-tag.audio');
    if (!tag) {
        tag = document.createElement('div');
        tag.className = 'error-tag audio';
        tag.textContent = 'No se pudo reproducir la voz';
        actor.body.appendChild(tag);
    }
    clearTimeout(actor.audioErrorTimer);
    actor.audioErrorTimer = setTimeout(() => tag.remove(), 8000);
}

async function say(data) {
    const actor = actors[data.char];
    if (!actor) return;  // este overlay no muestra a ese personaje
    stopSpeech(false);
    setExpression(actor, data.expression || '');
    const text = String(data.text || '');
    const duration = Math.max(1, Number(data.duration) || text.length / 14);
    const s = { id: data.id, actor, text, start: performance.now(), duration, source: null, analyser: null };
    speech = s;
    animate();
    showBubble(actor, text, false);
    actor.el.classList.add('talking', 'visible');
    for (const other of Object.values(actors)) {
        if (other !== actor && other.bubble.classList.contains('thinking')) hideBubble(other, 0);
    }

    if (data.audio && /^speech\/[\w-]+\.(wav|mp3)$/.test(data.audio)) {
        try {
            audioCtx = audioCtx || new AudioContext();
            if (audioCtx.state === 'suspended') await audioCtx.resume().catch(() => {});
            const res = await fetch(data.audio);
            if (!res.ok) throw new Error(`HTTP ${res.status}`);
            const buf = await audioCtx.decodeAudioData(await res.arrayBuffer());
            if (speech !== s) return;  // lo cortaron mientras cargaba
            const source = audioCtx.createBufferSource();
            source.buffer = buf;
            const speed = Math.min(2, Math.max(0.5, Number(data.speed) || 1));
            source.playbackRate.value = speed;
            const analyser = audioCtx.createAnalyser();
            analyser.fftSize = 1024;
            const gain = audioCtx.createGain();
            // La vista previa de la app no suena (sí mueve la boca); con muted suena desde la app
            const volume = Math.min(1, Math.max(0, Number(data.volume ?? 1)));
            gain.gain.value = withSound && !data.muted ? volume : 0;
            source.connect(analyser);
            analyser.connect(gain);
            gain.connect(audioCtx.destination);
            s.source = source;
            s.analyser = analyser;
            s.samples = new Float32Array(analyser.fftSize);
            s.duration = buf.duration / speed;
            s.start = performance.now();
            source.onended = () => { if (speech === s) endSpeech(); };
            source.start();
            return;
        } catch (e) {
            console.error('[Personajes IA] audio:', e);
            showAudioError(actor);
        }
    }
    // Sin audio: solo el texto, con la boca moviéndose sola
    s.fake = true;
    s.start = performance.now();
    s.timer = setTimeout(() => { if (speech === s) endSpeech(); }, duration * 1000);
}

function endSpeech() {
    const s = speech;
    if (!s) return;
    socket.emit('aichar_done', { id: s.id });
    stopSpeech(true);
}

function stopSpeech(keepBubble) {
    const s = speech;
    if (!s) return;
    speech = null;
    clearTimeout(s.timer);
    if (s.source) {
        s.source.onended = null;
        try { s.source.stop(); } catch (e) { /* ya terminó */ }
    }
    const actor = s.actor;
    actor.el.classList.remove('talking', 'mouth-open');
    actor.mouth = 0;
    actor.body.style.transform = '';
    if (keepBubble) {
        actor.bubble.querySelector('.live').textContent = s.text;
        hideBubble(actor, 2500);
    } else {
        hideBubble(actor, 0);
    }
}

// Cada cuadro, solo mientras alguien habla: volumen → boca, rebote y texto que se va escribiendo
let animating = false;

function animate() {
    if (animating) return;
    animating = true;
    requestAnimationFrame(frame);
}

function frame(now) {
    const s = speech;
    if (s) {
        let target = 0;
        if (s.analyser) {
            s.analyser.getFloatTimeDomainData(s.samples);
            let sum = 0;
            for (let i = 0; i < s.samples.length; i++) sum += s.samples[i] * s.samples[i];
            target = Math.min(1, Math.sqrt(sum / s.samples.length) * 5);
        } else if (s.fake) {
            const t = (now - s.start) / 1000;
            target = 0.35 + 0.35 * Math.sin(t * 15) * Math.sin(t * 4.3);
        }
        level += (target - level) * (target > level ? 0.6 : 0.25);
        const actor = s.actor;
        actor.mouth = Math.min(1, level * 1.8);
        actor.el.classList.toggle('mouth-open', level > 0.12);
        const k = (Number(actor.data.bounce) || 0) / 100;
        actor.body.style.transform =
            `translateY(${(-level * 26 * k).toFixed(1)}px) scale(${(1 + level * 0.035 * k).toFixed(4)})`;
        // Texto al ritmo de la voz
        const elapsed = (now - s.start) / 1000;
        const shown = Math.min(s.text.length, Math.ceil(s.text.length * Math.min(1, elapsed / Math.max(0.5, s.duration * 0.92))));
        const el = actor.bubble.querySelector('.live');
        if (el.textContent.length !== shown) el.textContent = s.text.slice(0, shown);
    } else {
        level = 0;
        animating = false;
        return;
    }
    requestAnimationFrame(frame);
}

// ---------------------------------------------------------------------------
// Socket.IO
// ---------------------------------------------------------------------------
socket.on('aichar_state', (state) => render(state || {}));
socket.on('aichar_think', (data) => {
    const actor = actors[data && data.char];
    if (actor && (!speech || speech.actor !== actor)) showBubble(actor, '', true);
});
socket.on('aichar_say', (data) => { if (data && !ownedElsewhere(data.char)) say(data); });
socket.on('aichar_claim', (data) => {
    const id = data && data.char;
    if (!id || onlyChar) return;
    const was = ownedElsewhere(id);
    claimed[id] = Date.now();
    if (!was && lastState) render(lastState);
});
if (onlyChar && !isPreview) {
    const claim = () => socket.emit('aichar_claim', { char: onlyChar });
    socket.on('connect', claim);
    setInterval(claim, 4000);
}
// Si la fuente propia se cerró, el personaje vuelve al overlay general
setInterval(() => { if (lastState && !onlyChar) render(lastState, true); }, 5000);
socket.on('aichar_stop', () => {
    stopSpeech(false);
    Object.values(actors).forEach(a => hideBubble(a, 0));
});

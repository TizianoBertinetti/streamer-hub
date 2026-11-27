// Overlay del Extensible (fuente de navegador para OBS). La app (subathon.py) lleva el contador y manda
// "subathon_state": { state: 'idle'|'running'|'paused'|'ended', remaining (segundos), running,
//   ends_at (ms, reloj de la PC; con el contador corriendo), last: {id, seconds, text} | null,
//   style: 'paper'|'lacquer'|'minimal', position, title }.
// Corriendo, se cuenta hasta ends_at (OBS y la app están en la misma PC); el servidor reenvía el último
// estado al conectarse, así que no se puede contar desde que llega.
const isPreview = new URLSearchParams(location.search).has('preview');
const socket = io();
const $ = (id) => document.getElementById(id);
const card = $('sa');
if (isPreview) document.body.classList.add('preview');

let state = null;
let receivedAt = 0;
let lastShownId = null;
let addedTimer = null;

function fmt(sec) {
    const s = Math.max(0, Math.ceil(sec));
    const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60;
    const mm = String(m).padStart(2, '0'), ss = String(r).padStart(2, '0');
    return h ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
}

function amount(sec) {
    const sign = sec < 0 ? '-' : '+';
    let s = Math.abs(sec);
    const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60);
    s %= 60;
    const parts = [];
    if (h) parts.push(`${h} h`);
    if (m) parts.push(`${m} min`);
    if (s || !parts.length) parts.push(`${s} s`);
    return sign + parts.join(' ');
}

function render(data) {
    state = data;
    receivedAt = performance.now();
    const visible = data.state !== 'idle';
    document.body.classList.toggle('idle', !visible);
    card.classList.toggle('show', visible);
    card.classList.toggle('lacquer', data.style === 'lacquer');
    card.classList.toggle('minimal', data.style === 'minimal');
    document.querySelector('.box').classList.toggle('minimal-box', data.style === 'minimal');
    card.classList.toggle('paused', data.state === 'paused');
    card.classList.toggle('ended', data.state === 'ended');
    $('zone').className = isPreview ? '' : (data.position || 'top-right');
    $('title').textContent = data.title || 'Extensible';
    $('state').textContent = data.state === 'paused' ? 'En pausa' : data.state === 'ended' ? 'Terminado' : '';

    const last = data.last;
    if (last && last.id !== lastShownId) {
        // El primer estado al conectarse no se anima: sería un evento viejo
        if (lastShownId !== null || isPreview) showAdded(last);
        lastShownId = last.id;
    } else if (!last && lastShownId === null) {
        lastShownId = 0;
    }
    tick();
    fitPreview();
}

// Vista previa (panel angosto de la app): achica la ficha hasta que entre
function fitPreview() {
    if (!isPreview) return;
    // Se escala el contenedor: la animación de entrada de la ficha pisaría un transform propio
    const zone = $('zone');
    zone.style.transform = '';
    const scale = Math.min(1, (innerWidth - 24) / card.offsetWidth, (innerHeight - 80) / card.offsetHeight);
    if (scale > 0 && scale < 1) zone.style.transform = `scale(${scale})`;
}
window.addEventListener('resize', fitPreview);

function showAdded(last) {
    const box = $('added');
    $('added-amount').textContent = amount(last.seconds);
    $('added-text').textContent = last.text || '';
    box.classList.toggle('minus', last.seconds < 0);
    box.classList.remove('show');
    void box.offsetWidth;   // reinicia la animación
    box.classList.add('show');
    clearTimeout(addedTimer);
    addedTimer = setTimeout(() => box.classList.remove('show'), 5100);
}

function tick() {
    if (!state) return;
    let left = state.remaining || 0;
    if (state.running) left = state.ends_at ? (state.ends_at - Date.now()) / 1000
                                            : left - (performance.now() - receivedAt) / 1000;
    $('time').textContent = fmt(left);
}

setInterval(tick, 250);
socket.on('subathon_state', render);

// Overlay "Ahora suena" (fuente de navegador para OBS). La app (media.py) decide qué tema
// mostrar y cuándo; acá se dibuja el estado que manda con "nowplaying_state":
//   { track: {title, artist, app, status, position, duration, thumb} | null, visible,
//     style: 'paper'|'lacquer', position, cover, progress }
// El servidor reenvía el último estado al conectarse, así un refresco de OBS no lo pierde.
const isPreview = new URLSearchParams(location.search).has('preview');
const socket = io();
const $ = (id) => document.getElementById(id);
const card = $('np');
if (isPreview) document.body.classList.add('preview');

let state = null;
let receivedAt = 0;
let shown = false;
let hideTimer = null;

function fmt(sec) {
    sec = Math.max(0, Math.floor(sec));
    const m = Math.floor(sec / 60);
    return `${m}:${String(sec % 60).padStart(2, '0')}`;
}

function render(data) {
    state = data;
    // La posición es la del momento en que la app mandó el estado, que puede ser de hace rato
    receivedAt = Math.min(Number(data.sent) || Date.now(), Date.now());
    const t = data.track;
    $('zone').className = data.position || 'bottom-left';
    card.classList.toggle('lacquer', data.style === 'lacquer');
    card.classList.toggle('no-cover', !data.cover);
    card.classList.toggle('no-progress', !data.progress);
    if (t) {
        $('title').textContent = t.title || '';
        $('artist').textContent = t.artist || '';
        $('app').textContent = t.app || '';
        card.classList.toggle('paused', t.status === 'Paused');
        card.classList.toggle('no-time', !(t.duration > 0));
        const cover = $('cover');
        if (t.thumb) {
            if (cover.getAttribute('src') !== t.thumb) cover.src = t.thumb;
            cover.style.display = 'block';
            $('cover-seal').style.display = 'none';
        } else {
            cover.removeAttribute('src');
            cover.style.display = 'none';
            $('cover-seal').style.display = 'inline-flex';
        }
    }
    setVisible(!!(data.visible && t));
    tick();
}

function setVisible(visible) {
    document.body.classList.toggle('idle', !visible);
    if (visible === shown) return;
    shown = visible;
    clearTimeout(hideTimer);
    if (visible) {
        card.classList.remove('hide');
        card.classList.add('show');
    } else {
        card.classList.remove('show');
        card.classList.add('hide');
        hideTimer = setTimeout(() => card.classList.remove('hide'), 450);
    }
}

function tick() {
    if (!state || !state.track) return;
    const t = state.track;
    if (!(t.duration > 0)) return;
    let pos = t.position || 0;
    if (t.status === 'Playing') pos += (Date.now() - receivedAt) / 1000;
    pos = Math.min(pos, t.duration);
    $('bar').style.transform = `scaleX(${Math.max(0, Math.min(1, pos / t.duration))})`;
    $('time').textContent = `${fmt(pos)} / ${fmt(t.duration)}`;
}

setInterval(tick, 500);
socket.on('nowplaying_state', render);

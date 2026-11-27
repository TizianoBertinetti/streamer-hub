// Overlay de Emotes (fuente de navegador para OBS). La app detecta los combos y los usos
// masivos (emotes.py) y acá solo se dibujan:
//   emote_combo {phase: 'update'|'end', name, url, count, position, style: 'card'|'minimal'}
//   emote_rain  {name, url, amount, style: 'fall'|'rise'}
// ?preview=1 -> fondo oscuro para la vista previa de la app.
const isPreview = new URLSearchParams(location.search).has('preview');
const socket = io();
const zone = document.getElementById('combo-zone');
if (isPreview) document.body.classList.add('preview');

let combo = null;      // { el, name, count, timer }
let busyCount = 0;

function setBusy(delta) {
    busyCount = Math.max(0, busyCount + delta);
    document.body.classList.toggle('busy', busyCount > 0);
}

function buildCombo(data) {
    const el = document.createElement('div');
    el.className = 'combo';
    if (data.style === 'minimal') {
        // Solo el emote y la cuenta, sin ficha
        el.classList.add('minimal');
        el.innerHTML = `<img alt=""><div class="count"><span class="x">×</span><span class="n"></span></div>`;
        el.querySelector('img').src = data.url;
        return el;
    }
    el.innerHTML = `
        <div class="pic"><img alt=""></div>
        <div class="body">
            <div class="label"><span class="tag-ink">Combo</span></div>
            <div class="count"><span class="x">×</span><span class="n"></span></div>
            <div class="name"></div>
        </div>
        <span class="seal">x</span>`;
    el.querySelector('img').src = data.url;
    el.querySelector('.name').textContent = data.name;
    return el;
}

function removeCombo(c, delay) {
    clearTimeout(c.timer);
    c.timer = setTimeout(() => {
        c.el.classList.add('out');
        setTimeout(() => { c.el.remove(); setBusy(-1); }, 500);
        if (combo === c) combo = null;
    }, delay);
}

function onCombo(data) {
    zone.className = data.position || 'bottom-left';
    if (!combo || combo.name !== data.name || combo.el.classList.contains('final')
        || combo.el.classList.contains('minimal') !== (data.style === 'minimal')) {
        if (combo) removeCombo(combo, 0);
        const el = buildCombo(data);
        zone.innerHTML = '';
        zone.appendChild(el);
        setBusy(1);
        combo = { el, name: data.name, count: 0, timer: null };
    }
    const n = combo.el.querySelector('.n');
    const count = combo.el.querySelector('.count');
    if (data.count !== combo.count) {
        n.textContent = data.count;
        combo.count = data.count;
        count.classList.remove('bump');
        void count.offsetWidth;  // reinicia la animación
        count.classList.add('bump');
    }
    clearTimeout(combo.timer);
    if (data.phase === 'end') {
        combo.el.classList.add('final');
        removeCombo(combo, 2600);
    } else {
        // Por si la app no avisa el final (se cerró, se cortó la conexión)
        removeCombo(combo, 30000);
    }
}

function onRain(data) {
    const amount = Math.min(150, data.amount || 30);
    const style = data.style === 'rise' ? 'rise' : 'fall';
    const width = window.innerWidth;
    setBusy(1);
    let longest = 0;
    for (let i = 0; i < amount; i++) {
        const img = document.createElement('img');
        img.src = data.url;
        img.alt = '';
        img.className = `drop ${style}`;
        const size = 40 + Math.random() * 64;
        const duration = 3.2 + Math.random() * 3;
        const delay = Math.random() * 2.8;
        longest = Math.max(longest, duration + delay);
        img.style.left = `${Math.random() * (width - size)}px`;
        img.style.width = `${size}px`;
        img.style.animationDuration = `${duration}s`;
        img.style.animationDelay = `${delay}s`;
        img.style.setProperty('--dx', `${(Math.random() - 0.5) * 160}px`);
        img.style.setProperty('--r0', `${(Math.random() - 0.5) * 40}deg`);
        img.style.setProperty('--r1', `${(Math.random() - 0.5) * 220}deg`);
        if (style === 'fall') img.style.transform = 'translate(0, -20vh)';
        document.body.appendChild(img);
        img.addEventListener('animationend', () => img.remove());
    }
    setTimeout(() => setBusy(-1), longest * 1000);
}

socket.on('emote_combo', onCombo);
socket.on('emote_rain', onRain);

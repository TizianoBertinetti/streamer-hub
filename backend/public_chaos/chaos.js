// Chaos Mod (fuente de navegador para OBS). La app (chaos.py) lleva las rondas y manda el estado
// con "chaos_state" y cada efecto lanzado con "chaos_effect"; acá solo se dibuja.
// ?preview=1 -> fondo oscuro para la vista previa de la app.
const isPreview = new URLSearchParams(location.search).has('preview');
const socket = io();
const $ = (id) => document.getElementById(id);
const panel = $('panel');
const body = $('body');
const info = $('info');
const toasts = $('toasts');
if (isPreview) document.body.classList.add('preview');
document.body.classList.add('idle');

const SEV = { suave: '1', normal: '2', fuerte: '3', extremo: '4' };
const TOAST_MS = 6000;
const MAX_TOASTS = 2;

let shown = false;
let hideTimer = null;
let showEffects = true;

const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => (
    { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#039;' }[c]));
const clock = (s) => `${String(Math.floor(s / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;

function setVisible(visible) {
    document.body.classList.toggle('idle', !visible);
    if (visible === shown) return;
    shown = visible;
    clearTimeout(hideTimer);
    if (visible) {
        panel.classList.remove('hide');
        panel.classList.add('show');
    } else {
        panel.classList.remove('show');
        panel.classList.add('hide');
        hideTimer = setTimeout(() => panel.classList.remove('hide'), 450);
    }
}

function optionHtml(opt, i, st) {
    const cls = opt.meta ? 'sev-meta' : `sev-${opt.severity}`;
    const tag = opt.meta ? 'M' : (SEV[opt.severity] || '');
    let state = '';
    if (st.picked.length) state = st.picked.includes(i) ? ' win' : ' lost';
    let pct = '';
    let width = 0;
    if (!st.appVotes) {
        pct = '';
    } else if (opt.votes == null) {
        pct = '？';
    } else {
        width = st.totalVotes ? Math.round(100 * opt.votes / st.totalVotes) : 0;
        pct = `${width}% · ${opt.votes}`;
    }
    return `<div class="opt ${cls}${state}">
        <div class="num">${i + 1}</div>
        <div class="name">${esc(opt.name)}</div>
        <span class="sev">${tag}</span>
        <div class="bar"><i style="transform:scaleX(${width / 100})"></i></div>
        <div class="pct">${pct}</div>
    </div>`;
}

function render(st) {
    $('zone').className = st.position === 'top' ? 'top' : 'bottom';
    document.body.classList.toggle('lacquer', st.style !== 'paper' && st.style !== 'minimal');
    document.body.classList.toggle('minimal', st.style === 'minimal');
    showEffects = st.showEffects !== false;
    if (!st.running) { setVisible(false); return; }
    setVisible(true);

    $('mode').textContent = st.mode || '';
    $('clock').textContent = clock(st.timeLeft);
    $('timebar').style.transform = `scaleX(${Math.max(0, Math.min(1, st.timeLeft / st.total))})`;
    panel.classList.toggle('hidden-votes', !!st.hidden);

    if (st.phase === 'rapid_fire') {
        body.innerHTML = `<div class="big"><span class="seal">x</span>
            <div>Fuego rápido<small>Efectos al azar cada medio segundo</small></div></div>`;
    } else if (st.options.length) {
        body.innerHTML = st.options.map((o, i) => optionHtml(o, i, st)).join('');
    } else {
        body.innerHTML = '<div class="big"><span class="seal">..</span><div>Preparando la votación</div></div>';
    }

    const parts = [];
    if (st.phase === 'voting' && st.appVotes) {
        parts.push('<span>Votá con <b>1</b>, <b>2</b> o <b>3</b> en el chat</span>');
    } else if (st.phase === 'voting') {
        parts.push('<span>Votá con <b>1</b>, <b>2</b> o <b>3</b> en el chat de Kick</span>');
    }
    st.rules.forEach((r) => parts.push(`<span class="rule">${esc(r)}</span>`));
    if (st.next.length) parts.push(`<span class="next">Próxima: ${esc(st.next.join(', '))}</span>`);
    if (st.pending) parts.push(`<span class="queue">+${Number(st.pending) || 0} por eventos</span>`);
    info.innerHTML = parts.join('');
}

function toast(ev) {
    if (!showEffects) return;
    const cls = ev.meta ? 'sev-meta' : `sev-${ev.severity || 'normal'}`;
    const tag = ev.meta ? 'M' : (SEV[ev.severity] || 'E');
    const el = document.createElement('div');
    el.className = `toast ${cls}`;
    el.innerHTML = `<span class="seal">${tag}</span>
        <div class="txt"><div class="name">${esc(ev.name)}</div><div class="sub">${esc(ev.subtext)}</div></div>
        ${ev.seconds ? `<span class="secs">${ev.seconds}s</span>` : ''}`;
    toasts.prepend(el);
    while (toasts.children.length > MAX_TOASTS) toasts.lastElementChild.remove();
    setTimeout(() => {
        el.classList.add('out');
        setTimeout(() => el.remove(), 450);
    }, TOAST_MS);
}

socket.on('chaos_state', render);
socket.on('chaos_effect', toast);

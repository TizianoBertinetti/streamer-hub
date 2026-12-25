// Casino del chat (fuente de navegador para OBS). La app (casino.py) lleva la mesa y manda
// el estado completo con "casino_state"; acá solo se dibuja y se anima.
// ?preview=1 -> fondo oscuro para la vista previa de la app.
const isPreview = new URLSearchParams(location.search).has('preview');
const socket = io();
const $ = (id) => document.getElementById(id);
const table = $('table');
const body = $('body');
const foot = $('foot');
if (isPreview) document.body.classList.add('preview');
document.body.classList.add('idle');

const NAMES = {
    slots: ['Tragamonedas', ''],
    roulette: ['Ruleta', ''],
    blackjack: ['Blackjack', ''],
};
// Orden real de una ruleta europea
const WHEEL = [0, 32, 15, 19, 4, 21, 2, 25, 17, 34, 6, 27, 13, 36, 11, 30, 8, 23, 10, 5, 24, 16, 33, 1,
               20, 14, 31, 9, 22, 18, 29, 7, 28, 12, 35, 3, 26];
const RED = new Set([1, 3, 5, 7, 9, 12, 14, 16, 18, 19, 21, 23, 25, 27, 30, 32, 34, 36]);
const SPIN_MS = 3400;
const WHEEL_MS = 4500;

let shown = false;
let hideTimer = null;
let rendered = { key: null, cards: 0, dealer: 0 };

const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => (
    { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#039;' }[c]));
const colorOf = (n) => (n === 0 ? 'green' : (RED.has(n) ? 'red' : 'black'));

function setVisible(visible) {
    document.body.classList.toggle('idle', !visible);
    if (visible === shown) return;
    shown = visible;
    clearTimeout(hideTimer);
    if (visible) {
        table.classList.remove('hide');
        table.classList.add('show');
    } else {
        table.classList.remove('show');
        table.classList.add('hide');
        hideTimer = setTimeout(() => table.classList.remove('hide'), 450);
    }
}

function setFoot(html, queue) {
    foot.innerHTML = html + (queue ? `<span class="queue">+${Number(queue) || 0} en espera</span>` : '');
}

function render(st) {
    $('zone').className = st.position || 'bottom-right';
    table.classList.toggle('lacquer', st.style !== 'paper');
    if (!st.game) { setVisible(false); rendered.key = null; return; }
    const [name, jp] = NAMES[st.game];
    $('game-name').textContent = name;
    $('game-jp').textContent = jp;
    $('player').textContent = st.user ? `@${st.user}` : '';
    setVisible(true);
    if (st.game === 'slots') renderSlots(st);
    else if (st.game === 'roulette') renderRoulette(st);
    else renderBlackjack(st);
}

// ---------- Tragamonedas ----------
function symHtml(sym) {
    if (sym.url) return `<div class="sym"><img src="${esc(sym.url)}" alt=""></div>`;
    return `<div class="sym${sym.t === '7' ? ' seven' : ''}">${esc(sym.t)}</div>`;
}

function renderSlots(st) {
    const key = `slots-${st.id}`;
    rendered.queue = st.queue;
    if (rendered.key === key) { setFoot(footSlots(st, rendered.done), st.queue); return; }
    rendered.key = key;
    rendered.done = false;
    const n = st.symbols.length;
    body.innerHTML = `<div class="reels">${st.reels.map((r, i) => {
        // Tira de símbolos al azar que termina en el resultado
        const cells = [];
        for (let k = 0; k < 18 + i * 6; k++) cells.push(st.symbols[Math.floor(Math.random() * n)]);
        cells.push(st.symbols[r]);
        return `<div class="reel" id="reel${i}"><div class="strip">${cells.map(symHtml).join('')}</div></div>`;
    }).join('')}</div>`;
    setFoot('<span>Girando…</span>', st.queue);
    requestAnimationFrame(() => requestAnimationFrame(() => {
        st.reels.forEach((_, i) => {
            const strip = body.querySelector(`#reel${i} .strip`);
            const cells = strip.children.length;
            const ms = SPIN_MS - (2 - i) * 700;
            strip.style.transition = `transform ${ms}ms cubic-bezier(0.15, 0.6, 0.25, 1)`;
            strip.style.transform = `translateY(-${(cells - 1) * 84}px)`;
        });
    }));
    setTimeout(() => {
        if (rendered.key !== key) return;
        const [a, b, c] = st.reels;
        const hits = st.outcome === 'pair' ? [a === b || a === c, a === b || b === c, a === c || b === c]
            : [st.outcome !== 'lose', st.outcome !== 'lose', st.outcome !== 'lose'];
        hits.forEach((hit, i) => { if (hit) body.querySelector(`#reel${i}`).classList.add('hit'); });
        rendered.done = true;
        setFoot(footSlots(st, true), rendered.queue);
    }, SPIN_MS + 50);
}

function footSlots(st, done) {
    if (!done) return '<span>Girando…</span>';
    return {
        jackpot: '<span class="seal">$</span><span class="big">¡Premio mayor!</span>',
        win: '<span class="seal">!</span><span class="big">¡Ganó!</span>',
        pair: '<span class="big">Casi…</span>',
        lose: '<span class="big">Nada esta vez</span>',
    }[st.outcome];
}

// ---------- Ruleta ----------
function renderRoulette(st) {
    if (st.phase === 'betting') {
        const key = `roulette-bet-${st.id}`;
        if (rendered.key !== key) {
            rendered.key = key;
            rendered.total = st.left;
            body.innerHTML = '<ul class="bets" id="bets"></ul><div class="timebar"><i id="timebar"></i></div>';
        }
        $('bets').innerHTML = st.bets.map((b) => `<li><b>@${esc(b.user)}</b><span>${esc(b.bet)}</span></li>`).join('');
        $('timebar').style.transform = `scaleX(${Math.max(0, Math.min(1, st.left / Math.max(1, rendered.total)))})`;
        setFoot(`<span>Apuestas abiertas · <span class="mono">${st.left} s</span> · ${st.count} en juego</span>`, st.queue);
        return;
    }
    const key = `roulette-spin-${st.id}`;
    if (rendered.key === key) return;
    rendered.key = key;
    const strip = [];
    for (let rep = 0; rep < 4; rep++) strip.push(...WHEEL);
    const target = 3 * WHEEL.length + WHEEL.indexOf(st.number);
    body.innerHTML = `<div class="wheel"><div class="marker"></div><div class="track" id="track">${
        strip.map((n) => `<div class="num ${colorOf(n)}">${n}</div>`).join('')}</div></div>
        <div class="winners" id="winners">${st.count} apuesta${st.count === 1 ? '' : 's'} en juego</div>`;
    setFoot('<span>Girando…</span>', st.queue);
    const track = $('track');
    const step = 48;   // 44 de ancho + 4 de separación
    const center = body.querySelector('.wheel').clientWidth / 2;
    const jitter = (Math.random() - 0.5) * 30;
    track.style.transform = `translateX(${center - 22 - 6 * step}px)`;
    requestAnimationFrame(() => requestAnimationFrame(() => {
        track.style.transition = `transform ${WHEEL_MS}ms cubic-bezier(0.12, 0.65, 0.2, 1)`;
        track.style.transform = `translateX(${center - 22 - target * step + jitter}px)`;
    }));
    setTimeout(() => {
        if (rendered.key !== key) return;
        track.style.transition = 'transform 0.4s ease-out';
        track.style.transform = `translateX(${center - 22 - target * step}px)`;
        const color = { red: 'rojo', black: 'negro', green: 'verde' }[st.color];
        const names = st.winners.map((u) => `@${esc(u)}`).join(', ');
        const more = st.winners_total > st.winners.length ? ` y ${st.winners_total - st.winners.length} más` : '';
        $('winners').innerHTML = st.winners_total ? `Acertaron: <b>${names}</b>${more}` : 'Nadie acertó';
        setFoot(`${st.winners_total ? '<span class="seal">!</span>' : ''}<span class="big">Salió el ${st.number}</span><span>${color}</span>`,
            st.queue);
    }, WHEEL_MS + 50);
}

// ---------- Blackjack ----------
function cardHtml(c, isNew) {
    if (c[0] === '?') return `<div class="pcard back${isNew ? ' new' : ''}"></div>`;
    const red = c[1] === '♥' || c[1] === '♦';
    return `<div class="pcard${red ? ' red' : ''}${isNew ? ' new' : ''}"><span class="r">${esc(c[0])}</span><span class="s">${esc(c[1])}</span></div>`;
}

function renderBlackjack(st) {
    const key = `bj-${st.id}`;
    if (rendered.key !== key) {
        rendered.key = key;
        rendered.cards = 0;
        rendered.dealer = 0;
        rendered.hidden = true;
    }
    const revealed = rendered.hidden && st.dealer[1] && st.dealer[1][0] !== '?';
    const dealer = st.dealer.map((c, i) => cardHtml(c, i >= rendered.dealer || (i === 1 && revealed))).join('');
    const player = st.player.map((c, i) => cardHtml(c, i >= rendered.cards)).join('');
    rendered.cards = st.player.length;
    rendered.dealer = st.dealer.length;
    rendered.hidden = !st.dealer[1] || st.dealer[1][0] === '?';
    body.innerHTML = `
        <div class="hand"><div class="who">Banca<b>${st.dealer_value}${rendered.hidden ? '+' : ''}</b></div><div class="cards">${dealer}</div></div>
        <div class="hand"><div class="who">@${esc(st.user)}<b>${st.player_value}</b></div><div class="cards">${player}</div></div>`;
    if (st.phase === 'playing') {
        setFoot(`<span><b>${esc(st.hit_cmd)}</b> o <b>${esc(st.stand_cmd)}</b> · <span class="mono">${st.left} s</span></span>`, st.queue);
    } else if (st.phase === 'dealer') {
        setFoot('<span>Juega la banca…</span>', st.queue);
    } else {
        const win = st.result === 'win' || st.result === 'blackjack';
        setFoot(`${win ? '<span class="seal">W</span>' : ''}<span class="big">${esc(st.result_text)}</span>`, st.queue);
    }
}

socket.on('casino_state', render);

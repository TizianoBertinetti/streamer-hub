// Comunidad (fuente de navegador para OBS). La app (community.py) lleva encuestas, predicciones,
// metas y rankings y manda todo junto con "community_state"; acá solo se dibuja.
// Una misma página sirve para las tres fuentes: según <body data-page="vote|goals|board">.
// ?preview=1 -> fondo oscuro para la vista previa de la app. ?pos= -> esquina (ver community.css).
const params = new URLSearchParams(location.search);
const socket = io();
const $ = (id) => document.getElementById(id);
const page = document.body.dataset.page;
if (params.has('preview')) document.body.classList.add('preview');
document.body.classList.add('idle');

const POSITIONS = ['top', 'bottom', 'top-left', 'top-right', 'bottom-left', 'bottom-right'];
const pos = POSITIONS.includes(params.get('pos')) ? params.get('pos') : $('zone').dataset.pos;
$('zone').classList.add(pos);

// En la vista previa de la app (angosta) la página se achica para que el overlay entre entero
if (params.has('preview')) {
    const NEEDED = { vote: 780, goals: 520, board: 440 }[page];
    const fit = () => { document.body.style.zoom = Math.min(1, innerWidth / NEEDED); };
    fit();
    addEventListener('resize', fit);
}

const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => (
    { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#039;' }[c]));
const clock = (s) => `${String(Math.floor(s / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;

// Muestra u oculta una tarjeta con su animación de entrada y salida
const shown = new WeakMap();
const timers = new WeakMap();
function setCard(el, visible) {
    if (!!shown.get(el) === visible) return;
    shown.set(el, visible);
    clearTimeout(timers.get(el));
    if (visible) {
        el.classList.remove('hide');
        el.classList.add('show');
    } else {
        el.classList.remove('show');
        el.classList.add('hide');
        timers.set(el, setTimeout(() => el.classList.remove('hide'), 450));
    }
}
function setIdle(idle) { document.body.classList.toggle('idle', idle); }

// --- Encuesta y predicción ---
const NAMES = {
    poll: { tag: 'Encuesta', jp: '投票', how: 'Votá con el número en el chat' },
    prediction: { tag: 'Predicción', jp: '予想', how: 'Elegí con el número en el chat' },
};
const STATE_TEXT = {
    poll: { open: 'Abierta', closed: 'Cerrada' },
    prediction: { open: 'Abierta', locked: 'Cerrada, esperando resultado', resolved: 'Resultado' },
};

function voteCard(kind, v) {
    const names = NAMES[kind];
    const open = v.state === 'open';
    const resolved = v.state === 'resolved' || (kind === 'poll' && v.state === 'closed');
    const opts = v.options.map((o, i) => {
        const cls = resolved ? (o.winner ? ' win' : ' lost') : '';
        const bar = v.totalVotes || resolved ? o.pct : 0;
        return `<div class="opt${cls}">
            <div class="num">${i + 1}</div>
            <div class="name">${esc(o.name)}</div>
            <div class="pct">${o.pct}% · ${o.votes}</div>
            <div class="bar"><i style="width:${bar}%"></i></div>
        </div>`;
    }).join('');

    let foot;
    if (open) {
        foot = `<span class="grow">${names.how}</span><span><b>${v.totalVotes}</b> votos</span>`;
    } else if (kind === 'prediction' && v.state === 'resolved') {
        const w = v.options.find((o) => o.winner);
        foot = `<span class="seal">当</span><span class="grow">Salió <b>${esc(w ? w.name : '')}</b></span>
            <span><b>${v.hits}</b> ${v.hits === 1 ? 'acertó' : 'acertaron'}</span>`;
    } else if (kind === 'prediction') {
        foot = `<span class="grow">Ya no se puede votar</span><span><b>${v.totalVotes}</b> votos</span>`;
    } else {
        const top = v.options.filter((o) => o.winner);
        foot = v.totalVotes
            ? `<span class="seal">決</span><span class="grow">Ganó <b>${esc(top.map((o) => o.name).join(' / '))}</b></span>
               <span><b>${v.totalVotes}</b> votos</span>`
            : '<span class="grow">Nadie votó</span>';
    }
    const pct = v.total ? Math.max(0, Math.min(100, 100 * v.left / v.total)) : 0;
    return `<div class="head">
            <span class="tag-ink">${names.tag}</span><span class="jp-caption">${names.jp}</span>
            <span class="spacer"></span>
            ${open ? `<span class="clock">${clock(v.left)}</span>` : `<span class="state">${STATE_TEXT[kind][v.state] || ''}</span>`}
        </div>
        ${open ? `<div class="timebar"><i style="width:${pct}%"></i></div>` : ''}
        <div class="question">${esc(v.question)}</div>
        <div class="opts">${opts}</div>
        <div class="foot">${foot}</div>`;
}

function renderVote(st) {
    document.body.classList.toggle('lacquer', st.style !== 'paper');
    const polls = [['poll', st.poll, $('poll')], ['prediction', st.prediction, $('prediction')]];
    let any = false;
    polls.forEach(([kind, v, el]) => {
        const visible = st.enabled && !!v;
        if (visible) {
            el.innerHTML = voteCard(kind, v);
            any = true;
        }
        setCard(el, visible);
    });
    setIdle(!any);
}

// --- Metas ---
function renderGoals(st) {
    document.body.classList.toggle('lacquer', st.style !== 'paper');
    const el = $('goals');
    const visible = st.enabled && st.goals.length > 0;
    if (visible) {
        el.innerHTML = st.goals.map((g) => {
            const pct = Math.max(0, Math.min(100, Math.round(100 * g.current / g.target)));
            return `<div class="goal${g.done ? ' done' : ''}">
                <div class="row">
                    <span class="seal done-seal">達</span>
                    <span class="label">${esc(g.label)}</span>
                    <span class="count">${g.current} / ${g.target}<small>${pct}%</small></span>
                </div>
                <div class="bar"><i style="width:${pct}%"></i></div>
            </div>`;
        }).join('');
    }
    setCard(el, visible);
    setIdle(!visible);
}

// --- Ranking ---
let boards = [];
let boardIdx = 0;
let rotateTimer = null;
let rotateEvery = 0;
let lastKey = null;

function drawBoard() {
    const el = $('board');
    const b = boards[boardIdx % boards.length];
    const rows = b.rows.length
        ? b.rows.map((r, i) => `<div class="rank"><span class="n">${i + 1}</span>
            <span class="who">${esc(r.name)}</span><span class="val">${r.value} ${esc(b.unit)}</span></div>`).join('')
        : '<div class="rank"><span class="n"></span><span class="who">Todavía no hay datos</span><span></span></div>';
    const key = b.key;
    el.innerHTML = `<div class="head"><span class="tag-ink">Ranking</span><span class="jp-caption">順位</span>
        <span class="spacer"></span><span class="title">${esc(b.title)}</span></div>
        <div class="rows${key !== lastKey ? ' swap' : ''}">${rows}</div>`;
    lastKey = key;
}

function renderBoard(st) {
    document.body.classList.toggle('lacquer', st.style !== 'paper');
    const el = $('board');
    boards = st.leaderboard.boards;
    const hasData = boards.some((b) => b.rows.length);
    const visible = st.enabled && boards.length > 0 && (hasData || params.has('preview'));
    if (visible) drawBoard();
    setCard(el, visible);
    setIdle(!visible);

    const every = visible && boards.length > 1 ? Math.max(4, st.leaderboard.rotate) : 0;
    if (every !== rotateEvery) {
        rotateEvery = every;
        clearInterval(rotateTimer);
        if (every) rotateTimer = setInterval(() => { boardIdx = (boardIdx + 1) % boards.length; drawBoard(); }, every * 1000);
    }
}

const RENDER = { vote: renderVote, goals: renderGoals, board: renderBoard }[page];
socket.on('community_state', RENDER);

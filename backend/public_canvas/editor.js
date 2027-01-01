// Editor del lienzo. Lo carga canvas.js con ?edit=1.
// Le manda los cambios a la app, que lo muestra en un marco: en un navegador común no puede guardar nada.
// La app valida todo lo que llega (crates/hub/src/canvas.rs); los límites de acá son para que el editor no mienta.
(() => {
    const { stage, viewport, render, fit, W, H, FONTS } = window.HubCanvas;
    const APP = 'http://tauri.localhost';
    const inApp = window.parent !== window && location.ancestorOrigins?.[0] === APP;
    const ipc = inApp ? { postMessage: body => window.parent.postMessage(body, APP) } : null;

    // Una herramienta: una sola vez, con el lugar donde suele ir. El nombre es el que usa la app.
    const tool = (name, x, y, w, h, where) => ({ name, max: 1, x, y, w, h, where, props: () => ({}) });
    const KINDS = {
        chat: tool('Chat', 40, 480, 560, 560, 'Chat → Apariencia'),
        aichar: tool('Personajes IA', 0, 0, 1920, 1080, 'Personajes IA'),
        alerts: tool('Alertas', 560, 40, 800, 360, 'Alertas'),
        videoshare: tool('VideoShare', 480, 270, 960, 540, 'VideoShare'),
        emotes: tool('Emotes', 0, 0, 1920, 1080, 'Emotes'),
        nowplaying: tool('Ahora suena', 0, 880, 540, 200, 'Ahora suena'),
        community: tool('Encuestas y predicciones', 560, 0, 800, 580, 'Votaciones y metas'),
        goals: tool('Metas', 0, 0, 520, 360, 'Votaciones y metas'),
        leaderboard: tool('Ranking', 1480, 0, 440, 460, 'Votaciones y metas'),
        subathon: tool('Extensible', 1500, 460, 420, 240, 'Extensible'),
        chaos: tool('Chaos Mod', 270, 680, 1380, 400, 'Chaos Mod'),
        kickplays: tool('Kick Plays', 0, 300, 380, 540, 'Kick Plays'),
        casino: tool('Casino', 1500, 640, 420, 440, 'Puntos del chat'),
        text: { name: 'Texto', max: 20, w: 480, h: 90, props: () => ({ text: 'Texto', font: 'default', size: 48, color: '#ffffff', outline: 'thick', align: 'left' }) },
        image: { name: 'Imagen', max: 20, w: 400, h: 300, props: () => ({ file: '', opacity: 100, fit: 'contain' }) },
    };
    // Los mismos grupos que el índice de la app
    const GROUPS = [
        ['En vivo', ['chat', 'aichar']],
        ['En pantalla', ['alerts', 'videoshare', 'emotes', 'nowplaying', 'community', 'goals', 'leaderboard', 'subathon']],
        ['El chat juega', ['chaos', 'kickplays', 'casino']],
        ['Propios', ['text', 'image']],
    ];
    const FONT_NAMES = { default: 'Del tema', sans: 'Moderna', serif: 'Clásica', mono: 'Terminal' };
    const OUTLINES = { thick: 'Grueso', thin: 'Fino', shadow: 'Sombra', none: 'Ninguno' };
    const ALIGNS = { left: 'Izquierda', center: 'Centro', right: 'Derecha' };
    const FITS = { contain: 'Entera', cover: 'Recortada' };
    const HISTORY = 50;

    let scene = { version: 1, items: [] };
    let selected = null;
    let past = [];
    let future = [];
    let last = JSON.stringify(scene);

    const clamp = (n, min, max) => Math.min(max, Math.max(min, Math.round(Number(n) || 0)));
    const find = (id) => scene.items.find(item => item.id === id) || null;
    const count = (kind) => scene.items.filter(item => item.kind === kind).length;

    function newId(kind) {
        const bytes = crypto.getRandomValues(new Uint8Array(6));
        return `${kind}-${Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('')}`;
    }

    // Lo mismo que hace la app: tamaño dentro de la escena y nunca afuera entero
    function bound(item) {
        item.w = clamp(item.w, 20, W);
        item.h = clamp(item.h, 20, H);
        item.x = clamp(item.x, 1 - item.w, W - 1);
        item.y = clamp(item.y, 1 - item.h, H - 1);
        return item;
    }

    // ---- Guardar: como mucho un envío cada 150 ms mientras se arrastra, y el último siempre ----
    let sendTimer = null;
    let sendPending = false;
    function send() {
        if (!ipc) return;
        if (sendTimer) { sendPending = true; return; }
        ipc.postMessage(JSON.stringify({ type: 'save', scene }));
        sendTimer = setTimeout(() => {
            sendTimer = null;
            if (sendPending) { sendPending = false; send(); }
        }, 150);
    }

    // Dibuja, guarda y, si cambió algo, deja un paso para deshacer
    // `quiet`: sin rehacer el panel, para no sacar el foco ni el botón que se está por apretar
    function commit(quiet = false) {
        const now = JSON.stringify(scene);
        if (now !== last) {
            past.push(last);
            if (past.length > HISTORY) past.shift();
            future = [];
            last = now;
        }
        refresh(quiet);
        send();
    }

    function restore(snapshot) {
        scene = JSON.parse(snapshot);
        last = snapshot;
        if (!find(selected)) selected = null;
        refresh();
        send();
    }

    function undo() {
        if (!past.length) return;
        future.push(last);
        restore(past.pop());
    }

    function redo() {
        if (!future.length) return;
        past.push(last);
        restore(future.pop());
    }

    // ---- Armado de la pantalla ----
    function el(tag, className, text) {
        const node = document.createElement(tag);
        if (className) node.className = className;
        if (text !== undefined) node.textContent = text;
        return node;
    }

    function button(text, onClick, className = '') {
        const b = el('button', className, text);
        b.type = 'button';
        b.addEventListener('click', onClick);
        return b;
    }

    document.body.classList.add('editing');
    const bar = el('div', '');
    bar.id = 'bar';
    const panel = el('aside', '');
    panel.id = 'panel';
    document.body.append(bar, panel);

    const addMenu = el('select');
    addMenu.id = 'add';
    addMenu.setAttribute('aria-label', 'Agregar un elemento');
    const addOptions = {};
    const placeholder = el('option', '', '+ Agregar…');
    placeholder.value = '';
    addMenu.append(placeholder);
    for (const [label, kinds] of GROUPS) {
        const group = el('optgroup');
        group.label = label;
        for (const kind of kinds) {
            addOptions[kind] = el('option', '', KINDS[kind].name);
            addOptions[kind].value = kind;
            group.append(addOptions[kind]);
        }
        addMenu.append(group);
    }
    addMenu.addEventListener('change', () => {
        const kind = addMenu.value;
        addMenu.value = '';
        addMenu.blur();
        if (kind) add(kind);
    });
    bar.append(addMenu);
    bar.append(el('span', 'spacer'));
    const undoButton = button('Deshacer', undo);
    const redoButton = button('Rehacer', redo);
    bar.append(undoButton, redoButton);
    if (!ipc) bar.append(el('span', 'warning', 'Solo lectura: abrilo desde la app para guardar'));

    // ---- Agregar y borrar ----
    function add(kind, props) {
        const def = KINDS[kind];
        if (count(kind) >= def.max) return;
        if (kind === 'image' && !props) { pickImage(null); return; }
        const item = bound({
            id: newId(kind), kind,
            x: def.x ?? Math.round((W - def.w) / 2), y: def.y ?? Math.round((H - def.h) / 2), w: def.w, h: def.h,
            hidden: false, locked: false, props: { ...def.props(), ...props },
        });
        scene.items.push(item);
        selected = item.id;
        commit();
    }

    function remove(id) {
        scene.items = scene.items.filter(item => item.id !== id);
        if (selected === id) selected = null;
        commit();
    }

    function duplicate(id) {
        const item = find(id);
        if (!item || !['text', 'image'].includes(item.kind) || count(item.kind) >= KINDS[item.kind].max) return;
        const copy = bound({ ...JSON.parse(JSON.stringify(item)), id: newId(item.kind), x: item.x + 24, y: item.y + 24, locked: false });
        scene.items.splice(scene.items.indexOf(item) + 1, 0, copy);
        selected = copy.id;
        commit();
    }

    function layer(id, step) {
        const i = scene.items.findIndex(item => item.id === id);
        const j = i + step;
        if (i < 0 || j < 0 || j >= scene.items.length) return;
        [scene.items[i], scene.items[j]] = [scene.items[j], scene.items[i]];
        commit();
    }

    function starter() {
        scene.items = [
            { id: newId('chat'), kind: 'chat', x: 40, y: 480, w: 560, h: 560, hidden: false, locked: false, props: {} },
            { id: newId('alerts'), kind: 'alerts', x: 560, y: 40, w: 800, h: 360, hidden: false, locked: false, props: {} },
        ];
        selected = null;
        commit();
    }

    // ---- Imágenes: las elige la app con su diálogo; acá solo llega el nombre que les puso ----
    let pickingFor = null;
    function pickImage(id) {
        if (!ipc) return;
        pickingFor = id;
        ipc.postMessage(JSON.stringify({ type: 'pick_image' }));
    }

    function picked(file) {
        if (typeof file !== 'string' || !/^[A-Za-z0-9_-]{1,64}\.(png|jpg|jpeg|gif|webp)$/.test(file)) return;
        const item = pickingFor && find(pickingFor);
        pickingFor = null;
        if (item) {
            item.props.file = file;
            commit();
            return;
        }
        // Una imagen nueva toma su proporción, achicada si es muy grande
        const probe = new Image();
        probe.onload = () => {
            const scale = Math.min(1, 600 / Math.max(probe.naturalWidth, probe.naturalHeight, 1));
            const w = Math.max(20, Math.round(probe.naturalWidth * scale));
            const h = Math.max(20, Math.round(probe.naturalHeight * scale));
            KINDS.image.w = w;
            KINDS.image.h = h;
            add('image', { file });
            KINDS.image.w = 400;
            KINDS.image.h = 300;
        };
        probe.onerror = () => add('image', { file });
        probe.src = `/images/${encodeURIComponent(file)}`;
    }

    let notice = null;
    function failed(message) {
        pickingFor = null;
        if (!notice) {
            notice = el('span', 'warning');
            bar.append(notice);
        }
        notice.textContent = String(message || '');
        clearTimeout(failed.timer);
        failed.timer = setTimeout(() => { notice.textContent = ''; }, 6000);
    }

    addEventListener('message', event => {
        if (event.origin !== APP || event.source !== window.parent) return;
        if (event.data?.type === 'picked') picked(event.data.file);
        if (event.data?.type === 'failed') failed(event.data.reason);
    });

    // ---- Agrandar (Moveable) ----
    const moveable = new Moveable(viewport, {
        target: null,
        // Mover va por nuestra cuenta (más abajo): así el primer arrastre es igual a los demás
        draggable: false,
        resizable: true,
        snappable: true,
        snapThreshold: 6,
        snapContainer: stage,
        snapDirections: { left: true, top: true, right: true, bottom: true, center: true, middle: true },
        elementSnapDirections: { left: true, top: true, right: true, bottom: true, center: true, middle: true },
        verticalGuidelines: [0, W / 2, W],
        horizontalGuidelines: [0, H / 2, H],
        keepRatio: false,
        origin: false,
    });

    const box = (target) => find(target.dataset.id);

    moveable.on('resize', ({ target, width, height, drag }) => {
        target.style.width = `${width}px`;
        target.style.height = `${height}px`;
        target.style.left = `${drag.left}px`;
        target.style.top = `${drag.top}px`;
    });
    // Mientras se arrastra, OBS ya lo ve; al soltar queda un paso para deshacer
    const live = ({ target }) => {
        const item = box(target);
        if (!item) return;
        item.x = parseFloat(target.style.left);
        item.y = parseFloat(target.style.top);
        item.w = parseFloat(target.style.width);
        item.h = parseFloat(target.style.height);
        bound(item);
        send();
    };
    moveable.on('resize', live);
    moveable.on('resizeEnd', () => commit());

    // ---- Elegir ----
    // Bajo el puntero gana el más chico (el de adelante si empatan), para que lo grande no tape a lo demás;
    // lo fijado, solo si no hay otra cosa. Lo muy chico se agarra también de un poco al costado.
    function under(e) {
        const rect = stage.getBoundingClientRect();
        const scale = rect.width / W;
        const x = (e.clientX - rect.left) / scale;
        const y = (e.clientY - rect.top) / scale;
        const hit = (item) => {
            const mx = Math.max(0, 24 / scale - item.w) / 2;
            const my = Math.max(0, 24 / scale - item.h) / 2;
            return x >= item.x - mx && x <= item.x + item.w + mx && y >= item.y - my && y <= item.y + item.h + my;
        };
        const found = [...scene.items].reverse().filter(item => (!item.hidden || item.id === selected) && hit(item));
        return found.sort((a, b) => a.locked - b.locked || a.w * a.h - b.w * b.h);
    }

    // ---- Mover ----
    // Los bordes y el centro se pegan a los de la escena y a los de los otros elementos, con una guía a la vista
    const SNAP = 6;
    const guides = { x: el('div', 'guide guide-x'), y: el('div', 'guide guide-y') };

    function snap(value, size, lines, reach) {
        let best = null;
        for (const line of lines) {
            for (const edge of [0, size / 2, size]) {
                const off = line - value - edge;
                if (Math.abs(off) <= reach && (!best || Math.abs(off) < Math.abs(best.off))) best = { off, line };
            }
        }
        return best;
    }

    function drag(e, item) {
        const scale = stage.getBoundingClientRect().width / W;
        const from = { x: e.clientX, y: e.clientY, left: item.x, top: item.y };
        const target = stage.querySelector(`[data-id="${CSS.escape(item.id)}"]`);
        const others = scene.items.filter(other => other !== item && !other.hidden);
        const xs = [0, W / 2, W, ...others.flatMap(o => [o.x, o.x + o.w / 2, o.x + o.w])];
        const ys = [0, H / 2, H, ...others.flatMap(o => [o.y, o.y + o.h / 2, o.y + o.h])];
        let moved = false;
        const move = (ev) => {
            if (!moved && Math.hypot(ev.clientX - from.x, ev.clientY - from.y) < 3) return;
            moved = true;
            const x = from.left + (ev.clientX - from.x) / scale;
            const y = from.top + (ev.clientY - from.y) / scale;
            const sx = snap(x, item.w, xs, SNAP / scale);
            const sy = snap(y, item.h, ys, SNAP / scale);
            item.x = x + (sx?.off || 0);
            item.y = y + (sy?.off || 0);
            bound(item);
            target.style.left = `${item.x}px`;
            target.style.top = `${item.y}px`;
            for (const [axis, hit] of [['x', sx], ['y', sy]]) {
                guides[axis].hidden = !hit;
                if (!hit) continue;
                guides[axis].style[axis === 'x' ? 'left' : 'top'] = `${hit.line}px`;
                guides[axis].style[axis === 'x' ? 'width' : 'height'] = `${1 / scale}px`;
                stage.append(guides[axis]);
            }
            moveable.updateRect();
            send();
        };
        const end = () => {
            window.removeEventListener('pointermove', move);
            window.removeEventListener('pointerup', end);
            window.removeEventListener('pointercancel', end);
            guides.x.remove();
            guides.y.remove();
            if (moved) commit();
        };
        window.addEventListener('pointermove', move);
        window.addEventListener('pointerup', end);
        window.addEventListener('pointercancel', end);
        // Soltando afuera del editor el arrastre termina igual
        viewport.setPointerCapture(e.pointerId);
    }

    // Lo elegido se sigue arrastrando aunque haya algo encima; un clic sin arrastrar elige lo de adelante.
    viewport.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || e.target.closest('.moveable-control-box')) return;
        const found = under(e);
        const keep = found.some(item => item.id === selected);
        const id = keep ? selected : found[0]?.id ?? null;
        if (id !== selected) select(id);
        const item = find(id);
        if (item && !item.locked) drag(e, item);
        if (!keep || found[0].id === selected) return;
        const from = { x: e.clientX, y: e.clientY };
        window.addEventListener('pointerup', (up) => {
            if (Math.hypot(up.clientX - from.x, up.clientY - from.y) < 3) select(found[0].id);
        }, { once: true });
    }, true);
    // Si no, el navegador arrastra la imagen o el texto y no el elemento
    stage.addEventListener('dragstart', (e) => e.preventDefault());

    function select(id) {
        selected = id;
        refresh();
    }

    // ---- Teclado ----
    document.addEventListener('keydown', (e) => {
        if (e.target instanceof Element && e.target.closest('input, textarea, select')) return;
        const ctrl = e.ctrlKey || e.metaKey;
        const key = e.key.toLowerCase();
        if (ctrl && key === 'z' && !e.shiftKey) { e.preventDefault(); undo(); return; }
        if (ctrl && (key === 'y' || (key === 'z' && e.shiftKey))) { e.preventDefault(); redo(); return; }
        const item = find(selected);
        if (!item) return;
        if (ctrl && key === 'd') { e.preventDefault(); duplicate(item.id); return; }
        if (e.key === 'Delete') { e.preventDefault(); remove(item.id); return; }
        const step = e.shiftKey ? 10 : 1;
        const moves = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] };
        if (moves[e.key] && !item.locked) {
            e.preventDefault();
            item.x += moves[e.key][0];
            item.y += moves[e.key][1];
            bound(item);
            commit();
        }
    });

    // ---- Panel de propiedades ----
    function field(label, input) {
        const row = el('label', 'field');
        row.append(el('span', 'label', label), input);
        return row;
    }

    // Un cambio en el panel se ve en vivo; al soltar el control queda un paso para deshacer
    function bind(input, apply) {
        input.addEventListener('input', () => { apply(input.value); render(scene); moveable.updateRect(); send(); });
        input.addEventListener('change', () => { apply(input.value); commit(true); });
        return input;
    }

    function number(item, key, min, max) {
        const input = el('input');
        input.type = 'number';
        input.min = String(min);
        input.max = String(max);
        input.value = String(item[key]);
        input.dataset.key = key;
        return bind(input, (v) => { item[key] = Number(v); bound(item); });
    }

    function choose(value, options, apply) {
        const select = el('select');
        for (const [key, name] of Object.entries(options)) {
            const option = el('option', '', name);
            option.value = key;
            option.selected = key === value;
            select.append(option);
        }
        return bind(select, apply);
    }

    function itemName(item) {
        if (item.kind === 'text') return `Texto: ${item.props.text.split('\n')[0].slice(0, 24) || '(vacío)'}`;
        return KINDS[item.kind].name;
    }

    function properties(item) {
        const out = el('section', 'props');
        out.append(el('h2', '', KINDS[item.kind].name));
        const grid = el('div', 'grid');
        grid.append(
            field('X', number(item, 'x', 1 - W, W - 1)),
            field('Y', number(item, 'y', 1 - H, H - 1)),
            field('Ancho', number(item, 'w', 20, W)),
            field('Alto', number(item, 'h', 20, H)),
        );
        out.append(grid);
        const p = item.props;
        if (item.kind === 'text') {
            const text = el('textarea');
            text.maxLength = 300;
            text.rows = 3;
            text.value = p.text;
            out.append(field('Texto', bind(text, (v) => { p.text = v.slice(0, 300); })));
            out.append(field('Letra', choose(p.font, FONT_NAMES, (v) => { p.font = v; })));
            const size = el('input');
            size.type = 'number';
            size.min = '8';
            size.max = '300';
            size.value = String(p.size);
            out.append(field('Tamaño', bind(size, (v) => { p.size = clamp(v, 8, 300); })));
            const color = el('input');
            color.type = 'color';
            color.value = p.color;
            out.append(field('Color', bind(color, (v) => { p.color = v; })));
            out.append(field('Contorno', choose(p.outline, OUTLINES, (v) => { p.outline = v; })));
            out.append(field('Alineación', choose(p.align, ALIGNS, (v) => { p.align = v; })));
        }
        if (item.kind === 'image') {
            out.append(button('Cambiar imagen…', () => pickImage(item.id)));
            const opacity = el('input');
            opacity.type = 'range';
            opacity.min = '0';
            opacity.max = '100';
            opacity.value = String(p.opacity);
            out.append(field('Opacidad', bind(opacity, (v) => { p.opacity = clamp(v, 0, 100); })));
            out.append(field('Ajuste', choose(p.fit, FITS, (v) => { p.fit = v; })));
        }
        const { where } = KINDS[item.kind];
        if (where) out.append(el('p', 'hint', `Cómo se ve se cambia en ${where}. Si su fuente suelta también está en OBS, sacala: se vería y sonaría dos veces.`));
        const actions = el('div', 'actions');
        actions.append(
            button('Adelante', () => layer(item.id, 1)),
            button('Atrás', () => layer(item.id, -1)),
        );
        if (['text', 'image'].includes(item.kind)) actions.append(button('Duplicar', () => duplicate(item.id)));
        actions.append(button('Borrar', () => remove(item.id), 'danger'));
        out.append(actions);
        return out;
    }

    function layers() {
        const out = el('section', 'layers');
        out.append(el('h2', '', 'Capas'));
        if (!scene.items.length) {
            out.append(el('p', 'hint', 'La escena está vacía. Agregá elementos con «+ Agregar».'));
            out.append(button('Empezar con chat y alertas', starter, 'primary'));
            return out;
        }
        // La de más adelante, primero
        for (const item of [...scene.items].reverse()) {
            const row = el('div', `layer${item.id === selected ? ' on' : ''}${item.hidden ? ' off' : ''}`);
            const name = button(itemName(item), () => select(item.id), 'name');
            row.dataset.id = item.id;
            const hide = button(item.hidden ? 'Mostrar' : 'Ocultar', () => { item.hidden = !item.hidden; commit(); });
            const lock = button(item.locked ? 'Soltar' : 'Fijar', () => { item.locked = !item.locked; commit(); });
            const up = button('↑', () => layer(item.id, 1));
            const down = button('↓', () => layer(item.id, -1));
            up.title = 'Traer adelante';
            down.title = 'Mandar atrás';
            up.setAttribute('aria-label', up.title);
            down.setAttribute('aria-label', down.title);
            up.disabled = item === scene.items.at(-1);
            down.disabled = item === scene.items[0];
            row.append(name, up, down, hide, lock);
            out.append(row);
        }
        return out;
    }

    // Los tiradores de algo muy chico se separan, para que quede de dónde agarrarlo
    function pad() {
        const item = find(selected);
        const scale = stage.getBoundingClientRect().width / W || 1;
        const side = (size) => Math.max(0, Math.round((44 - size * scale) / 2));
        const x = item ? side(item.w) : 0;
        const y = item ? side(item.h) : 0;
        moveable.padding = { left: x, right: x, top: y, bottom: y };
        moveable.updateRect();
    }

    function refresh(keepPanel = false) {
        render(scene);
        for (const node of stage.querySelectorAll(':scope > .item')) {
            const item = find(node.dataset.id);
            node.dataset.label = item ? itemName(item) : '';
            node.classList.toggle('selected', !!item && item.id === selected);
        }
        const item = find(selected);
        const target = item ? stage.querySelector(`[data-id="${CSS.escape(item.id)}"]`) : null;
        moveable.target = target;
        moveable.draggable = !!item && !item.locked;
        moveable.resizable = !!item && !item.locked;
        moveable.elementGuidelines = [...stage.querySelectorAll(':scope > .item')].filter(node => node !== target && !node.classList.contains('is-hidden'));
        pad();
        for (const kind of Object.keys(KINDS)) addOptions[kind].disabled = count(kind) >= KINDS[kind].max || (kind === 'image' && !ipc);
        undoButton.disabled = !past.length;
        redoButton.disabled = !future.length;
        if (keepPanel) {
            // Lo que quedó fuera de rango se corrige a la vista, y las capas muestran el nombre nuevo
            if (item) for (const input of panel.querySelectorAll('input[data-key]')) input.value = String(item[input.dataset.key]);
            for (const row of panel.querySelectorAll('.layer')) {
                const shown = find(row.dataset.id);
                if (shown) row.querySelector('.name').textContent = itemName(shown);
            }
            return;
        }
        panel.replaceChildren(...[item ? properties(item) : null, layers()].filter(Boolean));
    }

    // El panel cambia el tamaño de la escena: se vuelve a acomodar
    new ResizeObserver(() => { fit(); pad(); }).observe(viewport);

    function start() {
        const initial = window.HubCanvas.initial;
        scene = { version: 1, items: Array.isArray(initial && initial.items) ? initial.items.map(bound) : [] };
        last = JSON.stringify(scene);
        past = [];
        future = [];
        refresh();
    }
    if (window.HubCanvas.initial) start();
    else window.addEventListener('hub-canvas', start, { once: true });
    refresh();
})();

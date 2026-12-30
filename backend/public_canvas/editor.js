// Editor del lienzo. Lo carga canvas.js con ?edit=1.
// Le manda los cambios a la app, que lo muestra en un marco: en un navegador común no puede guardar nada.
// La app valida todo lo que llega (crates/hub/src/canvas.rs); los límites de acá son para que el editor no mienta.
(() => {
    const { stage, viewport, render, fit, W, H, FONTS } = window.HubCanvas;
    const APP = 'http://tauri.localhost';
    const inApp = window.parent !== window && location.ancestorOrigins?.[0] === APP;
    const ipc = inApp ? { postMessage: body => window.parent.postMessage(body, APP) } : null;

    const KINDS = {
        chat: { name: 'Chat', max: 1, w: 560, h: 560, props: () => ({}) },
        alerts: { name: 'Alertas', max: 1, w: 800, h: 360, props: () => ({}) },
        text: { name: 'Texto', max: 20, w: 480, h: 90, props: () => ({ text: 'Texto', font: 'default', size: 48, color: '#ffffff', outline: 'thick', align: 'left' }) },
        image: { name: 'Imagen', max: 20, w: 400, h: 300, props: () => ({ file: '', opacity: 100, fit: 'contain' }) },
    };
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

    const addButtons = {};
    for (const kind of Object.keys(KINDS)) {
        addButtons[kind] = button(`+ ${KINDS[kind].name}`, () => add(kind));
        bar.append(addButtons[kind]);
    }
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
            x: Math.round((W - def.w) / 2), y: Math.round((H - def.h) / 2), w: def.w, h: def.h,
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

    // ---- Mover y agrandar (Moveable) ----
    const moveable = new Moveable(viewport, {
        target: null,
        draggable: true,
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

    moveable.on('drag', ({ target, left, top }) => {
        target.style.left = `${left}px`;
        target.style.top = `${top}px`;
    });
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
    moveable.on('drag', live);
    moveable.on('resize', live);
    moveable.on('dragEnd', () => commit());
    moveable.on('resizeEnd', () => commit());

    // Elegir con un clic y arrastrar de una
    stage.addEventListener('pointerdown', (e) => {
        const target = e.target.closest('.item');
        if (!target) { select(null); return; }
        const id = target.dataset.id;
        if (selected === id) return;
        select(id);
        // Elegir y arrastrar de una: Moveable todavía no tomó el elemento, así que este primer arrastre va por
        // nuestra cuenta (sin guías). Desde el segundo, lo maneja Moveable.
        const item = find(id);
        if (!item || item.locked) return;
        const scale = stage.getBoundingClientRect().width / W;
        const from = { x: e.clientX, y: e.clientY, left: item.x, top: item.y };
        let moved = false;
        const move = (ev) => {
            moved = true;
            item.x = from.left + (ev.clientX - from.x) / scale;
            item.y = from.top + (ev.clientY - from.y) / scale;
            bound(item);
            target.style.left = `${item.x}px`;
            target.style.top = `${item.y}px`;
            moveable.updateRect();
            send();
        };
        const end = () => {
            window.removeEventListener('pointermove', move);
            window.removeEventListener('pointerup', end);
            if (moved) commit();
        };
        window.addEventListener('pointermove', move);
        window.addEventListener('pointerup', end);
    });
    viewport.addEventListener('pointerdown', (e) => {
        if (e.target === viewport) select(null);
    });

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
        if (item.kind === 'chat') out.append(el('p', 'hint', 'El estilo del chat se cambia en Chat → Apariencia.'));
        if (item.kind === 'alerts') out.append(el('p', 'hint', 'El estilo de las alertas se cambia en Alertas.'));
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
            out.append(el('p', 'hint', 'La escena está vacía. Agregá elementos con la barra de arriba.'));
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
            row.append(name, hide, lock);
            out.append(row);
        }
        return out;
    }

    function refresh(keepPanel = false) {
        render(scene);
        for (const node of stage.children) {
            const item = find(node.dataset.id);
            node.dataset.label = item ? itemName(item) : '';
            node.classList.toggle('selected', !!item && item.id === selected);
        }
        const item = find(selected);
        const target = item && !item.hidden ? stage.querySelector(`[data-id="${CSS.escape(item.id)}"]`) : null;
        moveable.target = target;
        moveable.draggable = !!item && !item.locked;
        moveable.resizable = !!item && !item.locked;
        moveable.elementGuidelines = [...stage.children].filter(node => node !== target && !node.classList.contains('is-hidden'));
        moveable.updateRect();
        for (const kind of Object.keys(KINDS)) addButtons[kind].disabled = count(kind) >= KINDS[kind].max || (kind === 'image' && !ipc);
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
    new ResizeObserver(() => { fit(); moveable.updateRect(); }).observe(viewport);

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

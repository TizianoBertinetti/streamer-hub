// El lienzo: dibuja la escena que manda la app (evento «canvas»).
// Con ?edit=1 además carga el editor, que muestra chat y alertas de ejemplo y guarda por el canal interno de la app.
// Todo texto de la escena entra con textContent.
(() => {
    const params = new URLSearchParams(location.search);
    const editing = params.get('edit') === '1';
    const socket = io();
    const viewport = document.getElementById('viewport');
    const stage = document.getElementById('stage');
    const W = 1920;
    const H = 1080;

    const FONTS = {
        default: 'var(--f-ui)',
        sans: '"Segoe UI", system-ui, sans-serif',
        serif: 'Georgia, "Yu Mincho", serif',
        mono: 'Consolas, "MS Gothic", monospace',
    };

    // La escena entra entera en su caja, sin deformarse, y centrada si sobra lugar
    function fit() {
        const box = viewport.getBoundingClientRect();
        const scale = Math.min(box.width / W, box.height / H) || 1;
        const x = (box.width - W * scale) / 2;
        const y = (box.height - H * scale) / 2;
        stage.style.transform = `translate(${x}px, ${y}px) scale(${scale})`;
        return scale;
    }
    new ResizeObserver(fit).observe(viewport);

    // El estado que el servidor manda una sola vez al conectar: puede llegar antes de que exista el chat
    const sent = {};
    for (const event of ['chat_look', 'platform_status']) socket.on(event, (data) => { sent[event] = data; });

    // id -> { el, kind, widget } con widget = el chat o las alertas montados
    const nodes = new Map();

    function mountWidget(node, item) {
        if (node.widget || item.hidden) return;
        if (item.kind === 'chat') node.widget = HubChat.mount(node.el, { socket, preview: editing, obs: true, base: '/chat/', initial: sent });
        if (item.kind === 'alerts') node.widget = HubAlerts.mount(node.el, { socket, preview: editing, base: '/alerts/' });
    }

    function unmountWidget(node) {
        if (!node.widget) return;
        node.widget.destroy();
        node.widget = null;
    }

    function paint(node, item) {
        const el = node.el;
        el.style.left = `${item.x}px`;
        el.style.top = `${item.y}px`;
        el.style.width = `${item.w}px`;
        el.style.height = `${item.h}px`;
        el.classList.toggle('is-hidden', !!item.hidden);
        const p = item.props || {};
        if (item.kind === 'text') {
            el.style.fontFamily = FONTS[p.font] || FONTS.default;
            el.style.fontSize = `${p.size}px`;
            el.style.color = p.color;
            el.style.textAlign = p.align;
            el.dataset.outline = p.outline;
            el.firstChild.textContent = p.text;
        }
        if (item.kind === 'image') {
            const img = el.firstChild;
            const src = `/images/${encodeURIComponent(p.file)}`;
            if (img.getAttribute('src') !== src) img.setAttribute('src', src);
            img.style.objectFit = p.fit;
            img.style.opacity = String(p.opacity / 100);
        }
        // Un chat o unas alertas ocultos no trabajan
        if (item.hidden) unmountWidget(node); else mountWidget(node, item);
    }

    function create(item) {
        const el = document.createElement('div');
        el.className = `item item-${item.kind}`;
        el.dataset.id = item.id;
        if (item.kind === 'text') el.append(document.createElement('span'));
        if (item.kind === 'image') {
            const img = document.createElement('img');
            img.alt = '';
            img.decoding = 'async';
            el.append(img);
        }
        return { el, kind: item.kind, widget: null };
    }

    // Dibuja la escena: crea, actualiza o borra cajas; el orden de la lista es el de las capas
    function render(scene) {
        const items = Array.isArray(scene && scene.items) ? scene.items : [];
        const seen = new Set();
        items.forEach((item, i) => {
            if (!item || typeof item.id !== 'string') return;
            let node = nodes.get(item.id);
            if (node && node.kind !== item.kind) {
                unmountWidget(node);
                node.el.remove();
                node = null;
            }
            if (!node) {
                node = create(item);
                nodes.set(item.id, node);
            }
            if (stage.children[i] !== node.el) stage.insertBefore(node.el, stage.children[i] || null);
            paint(node, item);
            seen.add(item.id);
        });
        for (const [id, node] of nodes) {
            if (seen.has(id)) continue;
            unmountWidget(node);
            node.el.remove();
            nodes.delete(id);
        }
    }

    window.HubCanvas = { stage, viewport, render, fit, editing, W, H, FONTS, initial: null };

    if (editing) {
        // El editor manda: solo toma la escena guardada la primera vez
        // (editor.js puede cargar antes o después de que llegue: la deja en HubCanvas.initial y avisa)
        socket.on('canvas', (scene) => {
            if (window.HubCanvas.initial) return;
            window.HubCanvas.initial = scene || { items: [] };
            window.dispatchEvent(new CustomEvent('hub-canvas'));
        });
        for (const [tag, attrs] of [['link', { rel: 'stylesheet', href: 'editor.css' }], ['script', { src: 'vendor/moveable.min.js' }], ['script', { src: 'editor.js' }]]) {
            const node = document.createElement(tag);
            Object.assign(node, attrs);
            if (tag === 'script') node.async = false;
            document.head.append(node);
        }
    } else {
        socket.on('canvas', render);
    }
    fit();
})();

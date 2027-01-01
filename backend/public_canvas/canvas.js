// El lienzo: dibuja la escena que manda la app (evento «canvas»). El chat y las alertas se montan acá; las
// demás herramientas son su misma página de OBS en un marco transparente, en el puerto que mandó «canvas_tools».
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

    // Las herramientas que van en un marco. nw×nh es el tamaño para el que está hecho su contenido: la caja lo
    // agranda o achica parejo, y lo que sobra a un costado es lugar para la página, que no se deforma.
    const TOOLS = {
        videoshare: { nw: 1920, nh: 1080 },
        emotes: { nw: 1920, nh: 1080 },
        aichar: { nw: 1920, nh: 1080 },
        nowplaying: { nw: 540, nh: 200 },
        community: { nw: 800, nh: 580 },
        goals: { tool: 'community', page: 'goals.html', nw: 520, nh: 360 },
        leaderboard: { tool: 'community', page: 'leaderboard.html', nw: 440, nh: 460 },
        subathon: { nw: 420, nh: 240 },
        chaos: { nw: 1380, nh: 400 },
        kickplays: { nw: 380, nh: 540 },
        casino: { nw: 420, nh: 440 },
    };
    let ports = {};

    function toolUrl(kind) {
        const def = TOOLS[kind];
        const port = Number(ports[def.tool || kind]);
        if (!port) return '';
        // En el editor, nada que suene ni que le conteste a la app: VideoShare queda con su marcador
        if (editing && kind === 'videoshare') return '';
        // YouTube no pasa música con derechos en una página abierta por número de IP
        const host = kind === 'videoshare' ? 'localhost' : location.hostname;
        const query = editing && kind === 'aichar' ? '?preview=1&lienzo=1' : '';
        return `http://${host}:${port}/${def.page || ''}${query}`;
    }

    // La escena entra entera en su caja, sin deformarse, y centrada si sobra lugar. En el editor queda un
    // margen, para que los tiradores de lo que toca un borde no se corten.
    function fit() {
        const box = viewport.getBoundingClientRect();
        const margin = editing ? 16 : 0;
        const scale = Math.min((box.width - margin * 2) / W, (box.height - margin * 2) / H) || 1;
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

    // El chat y las alertas van en una caja de adentro: su CSS deja pasar el puntero, y la de afuera es la
    // que se elige y se arrastra
    function mountWidget(node, item) {
        if (TOOLS[item.kind]) { mountFrame(node, item); return; }
        if (node.widget || item.hidden || (item.kind !== 'chat' && item.kind !== 'alerts')) return;
        const root = document.createElement('div');
        root.className = 'fill';
        node.el.append(root);
        const widget = item.kind === 'chat'
            ? HubChat.mount(root, { socket, preview: editing, obs: true, base: '/chat/', initial: sent })
            : HubAlerts.mount(root, { socket, preview: editing, base: '/alerts/' });
        node.widget = { destroy: () => { widget.destroy(); root.remove(); } };
    }

    function mountFrame(node, item) {
        const url = item.hidden ? '' : toolUrl(item.kind);
        if (!url) { unmountWidget(node); return; }
        if (!node.widget) {
            const frame = document.createElement('iframe');
            frame.allow = 'autoplay; encrypted-media';
            frame.title = item.kind;
            frame.src = url;
            node.el.append(frame);
            node.widget = { frame, destroy: () => frame.remove() };
        }
        const { frame } = node.widget;
        const { nw, nh } = TOOLS[item.kind];
        const scale = Math.min(item.w / nw, item.h / nh);
        frame.style.width = `${item.w / scale}px`;
        frame.style.height = `${item.h / scale}px`;
        frame.style.transform = `scale(${scale})`;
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
            img.draggable = false;
            img.style.objectFit = p.fit;
            img.style.opacity = String(p.opacity / 100);
        }
        // Lo oculto no carga ni trabaja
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
    let current = null;
    function render(scene) {
        current = scene;
        // VideoShare necesita que la página entera esté en «localhost», como su fuente suelta
        if (!editing && location.hostname === '127.0.0.1' && scene?.items?.some(i => i.kind === 'videoshare' && !i.hidden)) {
            location.replace(location.href.replace('//127.0.0.1', '//localhost'));
            return;
        }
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
            // Las capas van por z-index: mover la caja dentro de la página recargaría su marco
            if (!node.el.isConnected) stage.append(node.el);
            node.el.style.zIndex = String(i + 1);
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
    socket.on('canvas_tools', (open) => {
        ports = open || {};
        if (current) render(current);
    });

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

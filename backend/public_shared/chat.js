// MultiChat para OBS como pieza que se monta en un contenedor.
// La usan la página del chat y el lienzo. Todo texto del chat entra con textContent, y los mensajes que llegan
// juntos se dibujan una vez por cuadro. Cada montaje tiene su propio estado: el CSS va encerrado en .hub-chat.
window.HubChat = {
    /**
     * @param {HTMLElement} chat contenedor; ocupa su caja entera
     * @param {{ socket: any, preview?: boolean, obs?: boolean, base?: string }} options devuelve { destroy() }
     *   preview: mensajes de ejemplo y sin chat real. obs: se dibuja como en el stream (sin scroll ni historial).
     *   base: prefijo de los archivos propios del chat (íconos e insignias), por ejemplo «/chat/».
     *   initial: lo que ya mandó el servidor antes de montar, por evento (chat_look y platform_status).
     */
    mount(chat, { socket, preview = false, obs = true, base = '', initial = {} }) {
        chat.classList.add('hub-chat');
        const isOBS = obs || preview;
        // Lo que hay que soltar al desmontar: escuchas del socket y relojes
        const offs = [];
        const on = (event, fn) => { socket.on(event, fn); offs.push(() => socket.off(event, fn)); };
        // ---- Apariencia (la manda la app: evento chat_look) ----
        let look = {
            keep: 'fade', seconds: 20, fade_ms: 500, max: 100, size: 100, gap: 6, box_opacity: 60,
            alert_seconds: 10, reply_chars: 80, layout: 'inline', outline: 'thick', background: 'none',
            enter: 'slide', direction: 'bottom', font: 'default',
            show_platform: true, show_badges: true, show_reply: true, alerts: true,
            parts: ['platform', 'badges', 'name', 'text'],
        };
        const FONTS = {
            sans: '"Segoe UI", system-ui, sans-serif',
            serif: 'Georgia, "Yu Mincho", serif',
            mono: 'Consolas, "MS Gothic", monospace',
        };

        // Lo que cambia cómo se arma cada mensaje: si cambia, se vuelven a armar los que están en pantalla
        const SHAPE = ['parts', 'layout', 'show_platform', 'show_badges', 'show_reply', 'reply_chars'];

        function applyLook(next) {
            const before = SHAPE.map(key => JSON.stringify(look[key])).join();
            if (next && typeof next === 'object') look = { ...look, ...next };
            if (SHAPE.map(key => JSON.stringify(look[key])).join() !== before) rebuild();
            const vars = chat.style;
            vars.setProperty('--k', String(look.size / 100));
            vars.setProperty('--gap', `${look.gap}px`);
            vars.setProperty('--box', String(look.box_opacity / 100));
            vars.setProperty('--fade', `${look.fade_ms}ms`);
            if (FONTS[look.font]) vars.setProperty('--chat-font', FONTS[look.font]);
            else vars.removeProperty('--chat-font');
            const body = chat.dataset;
            body.outline = look.outline;
            body.background = look.background;
            body.enter = look.enter;
            body.direction = look.direction;
            body.layout = look.layout;
            trim();
        }
        on('chat_look', applyLook);

        // ---- Configuración que comparten la app y el overlay (filtros, menciones, insignias) ----
        let mentionWords = [];
        let filters = { hideCommands: false, users: [], words: [] };
        let badgeStyle = { showLevels: true, onlyChosenBadges: true, customBadges: {} };

        const escapeRegExp = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
        const list = (s) => String(s || '').split(',').map(x => x.trim().toLowerCase()).filter(Boolean);

        function readConfig(cfg) {
            const raw = String(cfg.mentionKeyword || '').trim()
                || [cfg.kickUsername, cfg.twitchUsername, cfg.tiktokUsername].filter(Boolean).join(',');
            mentionWords = [...new Set(raw.split(',').map(w => w.trim().replace(/^@/, '').toLowerCase()).filter(Boolean))]
                .map(w => new RegExp(`(^|\\s)@?${escapeRegExp(w)}([^\\w]|$)`, 'i'));
            const f = cfg.chatFilters || {};
            filters = { hideCommands: !!f.hideCommands, users: list(f.hiddenUsers).map(u => u.replace(/^@/, '')), words: list(f.hiddenWords) };
            const s = cfg.chatStyle || {};
            badgeStyle = {
                showLevels: s.showLevels !== false,
                onlyChosenBadges: s.onlyChosenBadges !== false,
                customBadges: (s.customBadges && typeof s.customBadges === 'object') ? s.customBadges : {},
            };
        }

        async function loadConfig() {
            try {
                const response = await fetch('/api/config');
                if (response.ok) readConfig(await response.json());
            } catch (e) {
                console.error('Error cargando configuración:', e);
            }
        }
        on('config_changed', loadConfig);

        const isMention = (text) => typeof text === 'string' && mentionWords.some(re => re.test(text));

        function isHidden(data) {
            const text = String(data.message || '');
            if (filters.hideCommands && data.type !== 'reward' && /^\s*!/.test(text)) return true;
            if (filters.users.includes(String(data.username || '').toLowerCase())) return true;
            const low = text.toLowerCase();
            return filters.words.some(w => low.includes(w));
        }

        // ---- Emotes: 7TV de la app; Twitch y YouTube en cada mensaje; Kick dentro del texto como [emote:ID:nombre] ----
        let emotes = {};
        async function loadEmotes() {
            try {
                const response = await fetch('/api/emotes');
                if (response.ok) emotes = await response.json();
            } catch (e) {
                console.error('Error cargando emotes:', e);
            }
        }
        on('emotes_updated', loadEmotes);

        const hasOwn = (obj, key) => Object.prototype.hasOwnProperty.call(obj, key);
        const KICK_EMOTE = /\[emote:(\d+):([^\]\s]+)\]/g;

        function emoteImg(url, name) {
            const img = document.createElement('img');
            img.className = 'emote';
            img.alt = name;
            img.decoding = 'async';
            img.src = url;
            return img;
        }

        // Arma el texto con sus emotes en un fragmento, sin pasar el chat por innerHTML
        function messageNodes(message, nativeEmotes) {
            const out = document.createDocumentFragment();
            const native = (nativeEmotes && typeof nativeEmotes === 'object') ? nativeEmotes : {};
            let text = '';
            const flush = () => { if (text) { out.append(text); text = ''; } };
            const words = (part) => part.split(/(\s+)/).forEach(word => {
                const url = hasOwn(emotes, word) ? emotes[word] : (hasOwn(native, word) ? native[word] : null);
                if (url && /^https:\/\//.test(url)) { flush(); out.append(emoteImg(url, word)); }
                else text += word;
            });
            let last = 0;
            for (const m of String(message).matchAll(KICK_EMOTE)) {
                words(message.slice(last, m.index));
                flush();
                out.append(emoteImg(`https://files.kick.com/emotes/${m[1]}/fullsize`, m[2]));
                last = m.index + m[0].length;
            }
            words(String(message).slice(last));
            flush();
            return out;
        }

        const readable = (message) => String(message || '').replace(KICK_EMOTE, ':$2:');

        // ---- Insignias ----
        const BADGE_ROLE = {
            broadcaster: 'broadcaster', broadcaster_twitch: 'broadcaster', owner_youtube: 'broadcaster',
            moderator: 'moderator', moderator_tiktok: 'moderator', moderator_twitch: 'moderator', moderator_youtube: 'moderator',
            vip: 'vip', vip_twitch: 'vip',
            subscriber: 'subscriber', subscriber_twitch: 'subscriber', subscriber_youtube: 'subscriber', subscriber_tiktok: 'subscriber',
        };
        const badgeRole = (b) => b.badge_type === 'subscriber' ? 'subscriber' : (BADGE_ROLE[b.type] || '');
        const isLevelBadge = (b) => b.name === 'level' || !!(b.metadata && b.metadata.level != null);

        // Los íconos de Kick: texto fijo de este archivo, nunca del chat
        const ICONS = {
            broadcaster: '<svg class="badge-icon" style="background:#FF2C56;padding:2px" viewBox="0 0 24 24"><path d="M17 10.5V7C17 6.45 16.55 6 16 6H4C3.45 6 3 6.45 3 7V17C3 17.55 3.45 18 4 18H16C16.55 18 17 17.55 17 17V13.5L21 17.5V6.5L17 10.5Z" fill="#FFF"/></svg>',
            moderator: '<svg class="badge-icon" viewBox="0 0 20 20"><rect x="1" y="1" width="18" height="18" fill="#000" rx="1.5"/><path fill="#00E7DF" fill-rule="evenodd" d="M17.88 1C18.5 1 19 1.5 19 2.13v15.75c0 .62-.5 1.12-1.12 1.12H2.13C1.5 19 1 18.5 1 17.88V2.13C1 1.5 1.5 1 2.13 1zm-7.76 1.68a.56.56 0 0 0-.8 0L5.7 6.31a.56.56 0 0 0 0 .8l.98.97c.22.21.57.21.8 0l.04-.05 1.32 1.33-5.83 5.83a1.25 1.25 0 0 0 1.77 1.77l5.83-5.84 1.33 1.33-.05.04a.56.56 0 0 0 0 .8l.97.97c.22.22.58.22.8 0l3.62-3.62a.56.56 0 0 0 0-.8l-.97-.97a.56.56 0 0 0-.8 0l-.04.04-1.32-1.32a1.25 1.25 0 0 0-1.77-1.77L11.05 4.5l.05-.05a.56.56 0 0 0 0-.8z"/></svg>',
            vip: '<svg class="badge-icon" viewBox="0 0 20 20"><rect x="1" y="1" width="18" height="18" fill="#000" rx="1.5"/><path fill="#FBB800" fill-rule="evenodd" d="M17.88 1C18.5 1 19 1.5 19 2.13v15.75c0 .62-.5 1.12-1.12 1.12H2.13C1.5 19 1 18.5 1 17.88V2.13C1 1.5 1.5 1 2.13 1zm-7.9 2.81a.6.6 0 0 0-.53.32L6.53 9.45 3 7.69a.6.6 0 0 0-.64.07.6.6 0 0 0-.22.62l1.44 6.75q.04.22.21.36a.6.6 0 0 0 .4.13h11.58a.6.6 0 0 0 .38-.13.6.6 0 0 0 .22-.36l1.49-6.75a.6.6 0 0 0-.22-.64.6.6 0 0 0-.65-.06l-3.56 1.77-2.92-5.32a1 1 0 0 0-.23-.23 1 1 0 0 0-.3-.09"/></svg>',
        };
        const iconTemplates = {};
        function icon(name) {
            if (!iconTemplates[name]) {
                const t = document.createElement('template');
                t.innerHTML = ICONS[name];
                iconTemplates[name] = t.content.firstChild;
            }
            return iconTemplates[name].cloneNode(true);
        }

        const TEXT_BADGE = {
            moderator_tiktok: ['MOD', 'b-mod'], moderator_twitch: ['MOD', 'b-mod'], moderator_youtube: ['MOD', 'b-mod'],
            broadcaster_twitch: ['STREAMER', 'b-streamer'], vip_twitch: ['VIP', 'b-vip'], owner_youtube: ['OWNER', 'b-owner'],
        };

        function textBadge(text, kind) {
            const span = document.createElement('span');
            span.className = `badge ${kind}`;
            span.textContent = text;
            return span;
        }

        function badgeImg(src, alt) {
            const img = document.createElement('img');
            img.className = 'badge-img';
            img.alt = alt;
            img.src = src;
            return img;
        }

        function badgeNodes(badges) {
            const out = [];
            if (!Array.isArray(badges)) return out;
            const used = new Set();   // una sola imagen propia por rol (Kick puede repetir la de sub)
            badges
                .filter(b => b && typeof b === 'object'
                    && !(badgeStyle.onlyChosenBadges && b.selected === false)
                    && !(!badgeStyle.showLevels && isLevelBadge(b)))
                .sort((a, b) => (a.sort_order || 0) - (b.sort_order || 0))
                .forEach(b => {
                    const role = badgeRole(b);
                    const custom = role && badgeStyle.customBadges[role];
                    if (custom && /^custom\/[\w.-]+$/.test(custom)) {
                        if (!used.has(role)) out.push(badgeImg(base + custom, role));
                        used.add(role);
                    } else if (ICONS[b.type]) out.push(icon(b.type));
                    else if (role === 'subscriber') out.push(textBadge('SUB', 'b-sub'));
                    else if (typeof b.image_url === 'string' && /^https:\/\//.test(b.image_url)) out.push(badgeImg(b.image_url, b.name || ''));
                    else if (TEXT_BADGE[b.type]) out.push(textBadge(...TEXT_BADGE[b.type]));
                });
            return out;
        }

        // ---- Plataformas ----
        let manyPlatforms = false;
        const PLATFORMS = { kick: 'Kick', tiktok: 'TikTok', twitch: 'Twitch', youtube: 'YouTube' };
        const applyStatus = (status) => {
            if (preview) return;
            manyPlatforms = Object.keys(PLATFORMS).filter(p => status && status[p]).length > 1;
            chat.classList.toggle('many-platforms', manyPlatforms);
            welcome();
        };
        on('platform_status', applyStatus);

        // ---- Armado de cada mensaje ----
        // Cada parte, o null si no se muestra
        function partNode(part, data) {
            if (part === 'platform') {
                if (!look.show_platform || !PLATFORMS[data.platform]) return null;
                const img = document.createElement('img');
                img.className = 'platform-icon';
                img.alt = PLATFORMS[data.platform];
                img.src = `${base}icons/${data.platform}.png`;
                return img;
            }
            if (part === 'badges') {
                const nodes = look.show_badges ? badgeNodes(data.badges) : [];
                if (!nodes.length) return null;
                const box = document.createElement('span');
                box.className = 'badges';
                box.append(...nodes);
                return box;
            }
            if (part === 'name') {
                const name = document.createElement('span');
                name.className = 'msg-user';
                name.style.color = safeColor(data.color);
                name.textContent = data.username || '';
                return name;
            }
            const text = document.createElement('span');
            text.className = 'msg-text';
            if (data.type === 'reward' && data.reward_title) {
                const tag = document.createElement('span');
                tag.className = 'reward-title';
                tag.textContent = data.reward_title;
                text.append(tag, ' ');
            }
            text.append(messageNodes(data.message || '', data.nativeEmotes));
            return text;
        }

        function messageEl(data) {
            const el = document.createElement('div');
            el.className = 'msg';
            if (!isOBS && isMention(data.message)) el.classList.add('mention');

            if (look.show_reply && data.replyTo && data.replyTo.username) {
                const reply = document.createElement('div');
                reply.className = 'msg-reply';
                const parent = readable(data.replyTo.message);
                const cut = parent.length > look.reply_chars ? `${parent.slice(0, look.reply_chars)}…` : parent;
                reply.textContent = `↪ @${data.replyTo.username}: ${cut}`;
                el.append(reply);
            }

            // En un renglón: las partes en el orden elegido. Con «nombre arriba», todo menos el texto va arriba
            const line = document.createElement('div');
            line.className = 'msg-line';
            const head = document.createElement('div');
            head.className = 'msg-head';
            for (const part of look.parts) {
                const node = partNode(part, data);
                if (!node) continue;
                (look.layout === 'stacked' && part !== 'text' ? head : line).append(node);
            }
            if (head.childNodes.length) el.append(head);
            el.append(line);
            return el;
        }

        function safeColor(color) {
            const c = typeof color === 'string' ? color.trim() : '';
            return /^#([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(c) ? c : '#ffffff';
        }

        const SEALS = { follow: 'F', sub: 'S', resub: 'R', gift: 'G', bits: 'B', donation: 'D', raid: 'A', other: 'i' };

        function alertEl(data) {
            const el = document.createElement('div');
            el.className = 'chat-alert';
            if (typeof data.imageUrl === 'string' && /^https:\/\//.test(data.imageUrl)) {
                const img = document.createElement('img');
                img.alt = '';
                img.src = data.imageUrl;
                el.append(img);
            } else {
                const seal = document.createElement('span');
                seal.className = 'seal';
                seal.textContent = SEALS[data.type] || 'S';
                el.append(seal);
            }
            const box = document.createElement('div');
            const title = document.createElement('div');
            title.className = 'alert-title';
            title.textContent = data.title || '';
            const user = document.createElement('div');
            user.className = 'alert-user';
            user.textContent = data.username || '';
            box.append(title, user);
            el.append(box);
            return el;
        }

        // ---- Cola: lo que llega se dibuja junto, una vez por cuadro ----
        let queue = [];
        let scheduled = false;
        const live = [];   // { el, until } en el orden en que llegaron
        // Si un mensaje llega mientras el anterior todavía se anima, entra sin animarse: en un chat rápido
        // las animaciones encimadas son lo que más gasta, y igual no se llegan a ver
        const ENTER_MS = 320;
        let lastEnter = -Infinity;

        function push(kind, data, old = false) {
            queue.push({ kind, data, old });
            if (queue.length > look.max) queue = queue.slice(-look.max);
            if (!scheduled) {
                scheduled = true;
                // Si la fuente está oculta los cuadros se frenan: un tope de tiempo evita que la cola espere de más
                requestAnimationFrame(flush);
                setTimeout(flush, 250);
            }
        }

        function lifetime(kind) {
            if (kind === 'alert') return look.alert_seconds * 1000;
            return isOBS && look.keep === 'fade' ? look.seconds * 1000 : Infinity;
        }

        function flush() {
            if (!scheduled) return;
            scheduled = false;
            if (!queue.length) return;
            const atBottom = !isOBS && (innerHeight + Math.ceil(scrollY)) >= document.body.offsetHeight - 50;
            const frag = document.createDocumentFragment();
            const now = performance.now();
            const items = queue;
            queue = [];
            const animate = look.enter !== 'none' && now - lastEnter >= ENTER_MS;
            if (animate) lastEnter = now;
            for (const { kind, data, old } of items) {
                const el = kind === 'alert' ? alertEl(data) : messageEl(data);
                if (!old && animate) el.classList.add('enter');
                const until = old ? Infinity : now + lifetime(kind);
                live.push({ el, until, kind, data });
                if (look.direction === 'top') frag.prepend(el); else frag.append(el);
            }
            if (look.direction === 'top') chat.prepend(frag); else chat.append(frag);
            trim();
            if (atBottom) scrollTo(0, document.body.scrollHeight);
            watchExpiry();
        }

        function rebuild() {
            for (const item of live) {
                if (item.kind !== 'msg' || item.el.classList.contains('leaving')) continue;
                const el = messageEl(item.data);
                item.el.replaceWith(el);
                item.el = el;
            }
        }

        // Quedan solo los que entran en el tope
        function trim() {
            while (live.length > look.max) live.shift().el.remove();
        }

        // Un solo reloj para todos: revisa cada medio segundo quién ya cumplió su tiempo
        let expiryTimer = null;
        function watchExpiry() {
            if (expiryTimer || !live.some(item => item.until !== Infinity)) return;
            expiryTimer = setInterval(() => {
                const now = performance.now();
                for (let i = live.length - 1; i >= 0; i--) {
                    const item = live[i];
                    if (item.until > now) continue;
                    live.splice(i, 1);
                    if (look.fade_ms > 0) {
                        item.el.classList.add('leaving');
                        setTimeout(() => item.el.remove(), look.fade_ms);
                    } else item.el.remove();
                }
                if (!live.some(item => item.until !== Infinity)) { clearInterval(expiryTimer); expiryTimer = null; }
            }, 500);
        }

        // ---- Eventos ----
        let welcomed = false;
        function welcome() {
            if (welcomed) return;
            welcomed = true;
            push('alert', { type: 'other', title: 'MultiChat conectado', username: 'Esperando mensajes…' });
        }

        on('chat_message', (data) => {
            if (preview || !data || isHidden(data)) return;
            push('msg', data);
        });

        on('chat_alert', (data) => {
            if (preview || !data || !look.alerts) return;
            push('alert', data);
        });

        // Fuera de OBS se muestran una vez los últimos mensajes guardados
        let historyShown = false;
        on('chat_history', async (items) => {
            if (isOBS || historyShown || !Array.isArray(items)) return;
            historyShown = true;
            await configReady;
            items.filter(d => d && !isHidden(d)).forEach(d => push('msg', d, true));
        });

        // ---- Vista previa: mensajes de ejemplo que van llegando ----
        const SAMPLES = [
            { platform: 'kick', username: 'Ana_Gamer', color: '#4ADE80', message: 'hola chat, ¿cómo va el stream?', badges: [{ type: 'subscriber' }] },
            { platform: 'twitch', username: 'beto', color: '#60A5FA', message: 'este es un mensaje bastante más largo que los demás, para ver cómo se acomoda en dos renglones' },
            { platform: 'kick', username: 'Kaori', color: '#F472B6', message: 'jajaja [emote:37226:KEKW]', badges: [{ type: 'vip' }] },
            { platform: 'youtube', username: 'Lucas', color: '#FBBF24', message: 'totalmente de acuerdo', replyTo: { username: 'beto', message: 'este es un mensaje bastante más largo que los demás' } },
            { platform: 'kick', username: 'moderador', color: '#22D3EE', message: 'no hagan spam porfa', badges: [{ type: 'moderator' }] },
            { platform: 'kick', username: 'Ana_Gamer', color: '#4ADE80', type: 'reward', reward_title: 'Hidratarse', message: '¡a tomar agua!' },
            { alert: true, type: 'sub', title: '¡Se suscribió en Kick!', username: 'Kaori' },
        ];
        if (preview) {
            chat.classList.add('many-platforms');
            let i = 0;
            const next = () => {
                const sample = SAMPLES[i++ % SAMPLES.length];
                if (sample.alert) { if (look.alerts) push('alert', sample); } else push('msg', sample);
            };
            for (let n = 0; n < 4; n++) next();
            const sampler = setInterval(next, 1600);
            offs.push(() => clearInterval(sampler));
        }

        const configReady = loadConfig();
        loadEmotes();
        // En el lienzo el chat se monta después de que el servidor ya mandó esto
        applyLook(initial.chat_look);
        if (initial.platform_status) applyStatus(initial.platform_status);

        return {
            destroy() {
                offs.forEach(off => off());
                clearInterval(expiryTimer);
                expiryTimer = null;
                queue = [];
                live.length = 0;
                chat.replaceChildren();
            },
        };
    },
};

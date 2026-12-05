// Overlay de alertas como pieza que se monta en un contenedor (docs/specs/002-lienzo.md).
// La usan la página de Alertas y el lienzo. Todo texto del evento entra con textContent; el CSS va en .hub-alerts.
window.HubAlerts = {
  /**
   * @param {HTMLElement} root contenedor; las tarjetas se ubican dentro de su caja
   * @param {{ socket: any, preview?: boolean, base?: string }} options devuelve { destroy() }
   *   preview: una alerta de ejemplo que se repite, sin sonido ni eventos reales.
   *   base: prefijo de los sonidos e imágenes propios, por ejemplo «/alerts/».
   */
  mount(root, { socket, preview = false, base = '' }) {
    root.classList.add('hub-alerts', 'pos-top');
    const stack = document.createElement('div');
    stack.className = 'hub-alerts-stack';
    root.append(stack);
    // Lo que hay que soltar al desmontar: escuchas del socket y relojes
    const offs = [];
    const on = (event, fn) => { socket.on(event, fn); offs.push(() => socket.off(event, fn)); };

    // Identidad de cada tipo de evento: nombre, rótulo japonés, sello, color y unidad de la cifra
    const TYPES = {
      follow:   { label: 'Nuevo seguidor', jp: '',  seal: 'F', color: 'ai',       unit: null },
      sub:      { label: 'Suscripción',    jp: '',  seal: 'S', color: 'shu',      unit: null },
      resub:    { label: 'Resuscripción',  jp: 'R?',     seal: 'R', color: 'beni',     unit: 'meses' },
      gift:     { label: 'Regalo',         jp: '',   seal: 'G', color: 'kin',      unit: 'regalos' },
      bits:     { label: 'Bits',           jp: '',   seal: 'B', color: 'tokiwa',   unit: 'bits' },
      donation: { label: 'Donación',       jp: '',   seal: 'D', color: 'murasaki', unit: null },
      raid:     { label: 'Raid',           jp: '',   seal: 'A', color: 'shu',      unit: 'espectadores' },
      other:    { label: 'Evento',         jp: '', seal: 'i', color: 'sumi',     unit: null },
    };
    // Colores tradicionales para la franja y el sello (los mismos que ofrece la app)
    const COLORS = {
      shu: '#C8402B', beni: '#9E311E', ai: '#2D4C74', tokiwa: '#2E6B45',
      kin: '#A8741A', murasaki: '#5E4A86', sumi: '#23211D',
    };
    const PLATFORM_NAMES = { twitch: 'TWITCH', kick: 'KICK', tiktok: 'TIKTOK', youtube: 'YOUTUBE',
      streamlabs: 'STREAMLABS', streamelements: 'STREAMELEMENTS' };
    const MIN_KEYS = { gift: 'min_gift_amount', bits: 'min_bits_amount' };

    // Configuración predeterminada (la real viene de la app: hub_settings.json -> alerts)
    let config = {
      enabled: true,
      duration: 5,
      volume: 80,
      sound_enabled: true,
      sound_file: 'alert.wav',
      min_gift_amount: 1,
      min_bits_amount: 1,
      types: {},
      platforms: { kick: true, tiktok: true, twitch: true, youtube: true },
      style: 'washi',        // washi (papel) | urushi (laca negra)
      position: 'top',       // top | center | bottom
      scale: 100,            // tamaño de la tarjeta (%)
      animation: 'stamp',    // stamp | fade | slide
      signature: '',         // firma del canal en el pie de la tarjeta
      show_message: true,    // lo que escribió el usuario (resub, bits, Super Chat)
      show_footer: true,
      texts: {},             // tipo -> mensaje propio con {user} {amount} {platform} {message}
      seals: {},             // tipo -> carácter del sello
      colors: {},            // tipo -> clave de COLORS
      sounds: {},            // tipo -> "" (el general) | "none" | "custom/archivo"
      images: {},            // tipo -> "custom/archivo" o https://… (en lugar del sello)
      durations: {},         // tipo -> segundos (0 = la general)
      mins: {},              // tipo -> monto mínimo
    };

    function applyConfig(data) {
      if (data && typeof data === 'object') Object.assign(config, data);
      const pos = ['top', 'center', 'bottom'].includes(config.position) ? config.position : 'top';
      root.classList.remove('pos-top', 'pos-center', 'pos-bottom');
      root.classList.add(`pos-${pos}`);
      const scale = Math.min(200, Math.max(50, Number(config.scale) || 100));
      stack.style.zoom = scale / 100;
    }

    async function loadConfig() {
      try {
        const res = await fetch('/api/alerts-config');
        if (res.ok) applyConfig(await res.json());
      } catch (_) {
        // Si falla la petición HTTP, se usan los defaults o lo recibido por socket
      }
    }

    loadConfig();
    on('alerts_config', applyConfig);

    const per = (group, type) => (config[group] && config[group][type]) || '';

    // Imágenes y sonidos: https:// o un archivo copiado por la app a custom/
    function mediaUrl(value) {
      if (!value || typeof value !== 'string') return null;
      const v = value.trim();
      if (/^custom\/[A-Za-z0-9._-]+$/.test(v)) return base + v;
      return /^https:\/\/[a-zA-Z0-9\-._~:/?#[\]@!$&'()*+,;=%]+$/i.test(v) ? v : null;
    }

    function capitalize(s) {
      s = String(s || '');
      return s === 'tiktok' ? 'TikTok' : s === 'youtube' ? 'YouTube' : s.charAt(0).toUpperCase() + s.slice(1);
    }

    function fillTemplate(template, event) {
      const amount = event.amountText || String(event.amount || 1);
      return template
        .replace(/\{user\}/g, event.username || 'Alguien')
        .replace(/\{amount\}/g, amount)
        .replace(/\{platform\}/g, PLATFORM_NAMES[event.platform] ? capitalize(event.platform) : 'el stream')
        .replace(/\{message\}/g, event.message || '');
    }

    function el(tag, className, text) {
      const node = document.createElement(tag);
      if (className) node.className = className;
      if (text !== undefined) node.textContent = text;
      return node;
    }

    // Cola FIFO de eventos
    const queue = [];
    let isPlaying = false;

    function minFor(type) {
      const own = Number(per('mins', type));
      if (own > 0) return own;
      return Number(config[MIN_KEYS[type]] || 1);
    }

    function enqueueAlert(event) {
      if (!event || typeof event !== 'object') return;
      if (config.enabled === false) return;

      const type = TYPES[String(event.type || '').toLowerCase()] ? String(event.type).toLowerCase() : 'other';
      const platform = String(event.platform || 'other').toLowerCase();
      const amount = Number(event.amount) || 1;

      if (config.types && config.types[type] === false) return;
      if (config.platforms && config.platforms[platform] === false) return;
      if (['gift', 'bits', 'donation'].includes(type) && amount < minFor(type)) return;

      queue.push(Object.assign({}, event, { type }));
      if (!isPlaying) processQueue();
    }

    if (!preview) on('stream_event', enqueueAlert);

    async function processQueue() {
      if (queue.length === 0) {
        isPlaying = false;
        return;
      }
      isPlaying = true;
      await showAlert(queue.shift());
      processQueue();
    }

    // La cifra sube de 0 al valor final (bits, raids, meses...)
    function countUp(node, target) {
      const start = performance.now();
      const ms = Math.min(1200, 400 + target * 4);
      function tick(now) {
        const t = Math.min(1, (now - start) / ms);
        node.textContent = Math.round(target * (1 - Math.pow(1 - t, 3))).toLocaleString('es-AR');
        if (t < 1) requestAnimationFrame(tick);
      }
      requestAnimationFrame(tick);
    }

    function buildCard(event) {
      const platform = String(event.platform || 'other').toLowerCase();
      const type = event.type;
      const info = TYPES[type];
      const amount = Math.max(1, Number(event.amount) || 1);
      const style = config.style === 'urushi' ? 'urushi' : 'washi';
      const anim = ['stamp', 'fade', 'slide'].includes(config.animation) ? config.animation : 'stamp';

      const card = el('div', `alert in anim-${anim} type-${type} platform-${platform} style-${style}`);
      let color = COLORS[per('colors', type)] || COLORS[info.color];
      if (style === 'urushi' && color === COLORS.sumi) color = '#4A463F';   // tinta sobre laca no se ve
      card.style.setProperty('--band', color);

      // Franja: tipo, rótulo japonés y plataforma (todo con textContent: nada de HTML del chat)
      const band = el('div', 'alert-band');
      band.appendChild(el('span', 'kind', info.label));
      band.appendChild(el('span', 'jp', info.jp));
      const plat = el('span', 'platform');
      plat.appendChild(el('i'));
      plat.appendChild(document.createTextNode(PLATFORM_NAMES[platform] || 'STREAM'));
      band.appendChild(plat);
      card.appendChild(band);

      // Cuerpo: sello (o la imagen propia del tipo) + nombre + mensaje + cifra
      const body = el('div', 'alert-body');
      const ownImage = mediaUrl(per('images', type));
      if (ownImage) {
        const box = el('div', 'alert-own');
        const img = document.createElement('img');
        img.src = ownImage;
        img.alt = '';
        box.appendChild(img);
        body.appendChild(box);
      } else {
        const sealChar = String(per('seals', type) || info.seal).trim().slice(0, 2) || info.seal;
        body.appendChild(el('div', 'seal', sealChar));
      }

      const text = el('div', 'alert-text');
      text.appendChild(el('div', 'alert-user', String(event.username || 'Alguien')));
      const custom = String(per('texts', type)).trim();
      const message = custom ? fillTemplate(custom, event) : String(event.title || '¡Nuevo evento!');
      text.appendChild(el('div', 'alert-msg', message));
      const said = String(event.message || '').trim();
      if (said && config.show_message !== false && !custom.includes('{message}')) {
        text.appendChild(el('div', 'alert-quote', `${said}`));
      }
      body.appendChild(text);

      const eventImage = mediaUrl(event.imageUrl);
      if (eventImage) {
        const media = el('div', 'alert-media');
        const img = document.createElement('img');
        img.src = eventImage;
        img.alt = '';
        img.onerror = () => media.remove();
        media.appendChild(img);
        body.appendChild(media);
      }

      if (event.amountText) {
        const box = el('div', 'alert-amount money');
        box.appendChild(el('span', 'num', String(event.amountText)));
        body.appendChild(box);
      } else if (info.unit && (amount > 1 || type === 'bits' || type === 'raid')) {
        const box = el('div', 'alert-amount');
        const num = el('span', 'num', '0');
        box.appendChild(num);
        box.appendChild(el('span', 'unit', info.unit));
        body.appendChild(box);
        setTimeout(() => countUp(num, amount), 450);
      }
      card.appendChild(body);

      // Pie: firma del canal + hora + 感謝 ("gratitud")
      if (config.show_footer !== false) {
        const foot = el('div', 'alert-foot');
        const now = new Date();
        const hhmm = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
        const signature = String(config.signature || '').trim();
        foot.appendChild(el('span', '', signature ? `${signature} · ${hhmm}` : hhmm));

        card.appendChild(foot);
      }
      return card;
    }

    function playSound(type) {
      if (!config.sound_enabled || preview) return;
      const own = per('sounds', type);
      if (own === 'none') return;
      const general = String(config.sound_file || 'alert.wav');
      const src = mediaUrl(own) || (general.startsWith('custom/') ? mediaUrl(general) : `${base}sounds/${general}`);
      if (!src) return;
      try {
        const audio = new Audio(src);
        const vol = Number(config.volume !== undefined ? config.volume : 80);
        audio.volume = Math.max(0, Math.min(1, vol / 100));
        audio.play().catch(() => {});  // archivo faltante o política de autoplay
      } catch (_) {}
    }

    function showAlert(event) {
      return new Promise((resolve) => {
        const container = stack;
        const card = buildCard(event);
        container.appendChild(card);
        playSound(event.type);

        const seconds = Number(per('durations', event.type)) || Number(config.duration) || 5;
        setTimeout(() => {
          card.classList.remove('in');
          card.classList.add('out');
          setTimeout(() => {
            card.remove();
            resolve();
          }, 400);  // duración de la salida
        }, Math.max(1, seconds) * 1000);
      });
    }

    // Vista previa: una alerta de ejemplo cada vez que la anterior se va
    if (preview) {
      const sample = { type: 'sub', platform: 'kick', username: 'Kaori', title: '¡Se suscribió en Kick!' };
      const sampler = setInterval(() => { if (!isPlaying) enqueueAlert(sample); }, 1000);
      offs.push(() => clearInterval(sampler));
      enqueueAlert(sample);
    }

    return {
      destroy() {
        offs.forEach(off => off());
        queue.length = 0;
        root.replaceChildren();
      },
    };
  },
};

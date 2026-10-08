(() => {
  // Conexión Socket.IO al propio puerto del overlay
  const socket = io();

  // Identidad de cada tipo de evento: nombre, rótulo japonés, sello y unidad de la cifra
  const TYPES = {
    follow: { label: 'Nuevo seguidor', jp: 'フォロー',  seal: '縁', unit: null },
    sub:    { label: 'Suscripción',    jp: 'サブスク',  seal: '祝', unit: null },
    resub:  { label: 'Resuscripción',  jp: '継続',     seal: '継', unit: 'meses' },
    gift:   { label: 'Regalo',         jp: 'ギフト',   seal: '贈', unit: 'regalos' },
    bits:   { label: 'Bits',           jp: 'ビッツ',   seal: '銭', unit: 'bits' },
    raid:   { label: 'Raid',           jp: 'レイド',   seal: '援', unit: 'espectadores' },
    other:  { label: 'Evento',         jp: 'お知らせ', seal: '報', unit: null },
  };
  const PLATFORM_NAMES = { twitch: 'TWITCH', kick: 'KICK', tiktok: 'TIKTOK', youtube: 'YOUTUBE' };

  // Configuración predeterminada (la real viene de la app: hub_settings.json -> alerts)
  let config = {
    enabled: true,
    duration: 5,
    volume: 80,
    sound_enabled: true,
    sound_file: 'alert.wav',
    min_gift_amount: 1,
    min_bits_amount: 1,
    types: { follow: true, sub: true, resub: true, gift: true, bits: true, raid: true, other: true },
    platforms: { kick: true, tiktok: true, twitch: true, youtube: true },
    style: 'washi',      // washi (papel) | urushi (laca negra)
    position: 'top',     // top | center | bottom
    signature: '',       // firma del canal en el pie de la tarjeta
    texts: {},           // tipo -> mensaje propio con {user} {amount} {platform}
    seals: {},           // tipo -> carácter del sello
  };

  function applyConfig(data) {
    if (data && typeof data === 'object') Object.assign(config, data);
    const pos = ['top', 'center', 'bottom'].includes(config.position) ? config.position : 'top';
    document.body.className = `pos-${pos}`;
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
  socket.on('alerts_config', applyConfig);

  function sanitizeUrl(url) {
    if (!url || typeof url !== 'string') return null;
    const trimmed = url.trim();
    return /^https:\/\/[a-zA-Z0-9\-._~:/?#[\]@!$&'()*+,;=%]+$/i.test(trimmed) ? trimmed : null;
  }

  function fillTemplate(template, event) {
    return template
      .replace(/\{user\}/g, event.username || 'Alguien')
      .replace(/\{amount\}/g, String(event.amount || 1))
      .replace(/\{platform\}/g, PLATFORM_NAMES[event.platform] ? capitalize(event.platform) : 'el stream');
  }

  function capitalize(s) {
    s = String(s || '');
    return s === 'tiktok' ? 'TikTok' : s === 'youtube' ? 'YouTube' : s.charAt(0).toUpperCase() + s.slice(1);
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

  function enqueueAlert(event) {
    if (!event || typeof event !== 'object') return;
    if (config.enabled === false) return;

    const type = String(event.type || 'other').toLowerCase();
    const platform = String(event.platform || 'other').toLowerCase();
    const amount = Number(event.amount) || 1;

    if (config.types && config.types[type] === false) return;
    if (config.platforms && config.platforms[platform] === false) return;

    // Filtro por monto mínimo
    const minThreshold = Number(config.min_amount || 0);
    const minGift = Number(config.min_gift_amount || minThreshold || 1);
    const minBits = Number(config.min_bits_amount || minThreshold || 1);
    if (type === 'gift' && minGift > 1 && amount < minGift) return;
    if (type === 'bits' && minBits > 1 && amount < minBits) return;

    queue.push(event);
    if (!isPlaying) processQueue();
  }

  socket.on('stream_event', enqueueAlert);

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
    const typeKey = String(event.type || 'other').toLowerCase();
    const type = TYPES[typeKey] ? typeKey : 'other';
    const info = TYPES[type];
    const amount = Math.max(1, Number(event.amount) || 1);
    const style = config.style === 'urushi' ? 'urushi' : 'washi';

    const card = el('div', `alert in type-${type} platform-${platform} style-${style}`);

    // Franja: tipo, rótulo japonés y plataforma (todo con textContent: nada de HTML del chat)
    const band = el('div', 'alert-band');
    band.appendChild(el('span', 'kind', info.label));
    band.appendChild(el('span', 'jp', info.jp));
    const plat = el('span', 'platform');
    plat.appendChild(el('i'));
    plat.appendChild(document.createTextNode(PLATFORM_NAMES[platform] || 'STREAM'));
    band.appendChild(plat);
    card.appendChild(band);

    // Cuerpo
    const body = el('div', 'alert-body');
    const sealChar = String((config.seals && config.seals[type]) || info.seal).trim().slice(0, 2) || info.seal;
    body.appendChild(el('div', 'seal', sealChar));

    const text = el('div', 'alert-text');
    text.appendChild(el('div', 'alert-user', String(event.username || 'Alguien')));
    const custom = config.texts && typeof config.texts[type] === 'string' ? config.texts[type].trim() : '';
    const message = custom ? fillTemplate(custom, event) : String(event.title || '¡Nuevo evento!');
    text.appendChild(el('div', 'alert-msg', message));
    body.appendChild(text);

    const imageUrl = sanitizeUrl(event.imageUrl);
    if (imageUrl) {
      const media = el('div', 'alert-media');
      const img = document.createElement('img');
      img.src = imageUrl;
      img.alt = '';
      img.onerror = () => media.remove();
      media.appendChild(img);
      body.appendChild(media);
    }

    if (info.unit && (amount > 1 || type === 'bits' || type === 'raid')) {
      const box = el('div', 'alert-amount');
      const num = el('span', 'num', '0');
      box.appendChild(num);
      box.appendChild(el('span', 'unit', info.unit));
      body.appendChild(box);
      setTimeout(() => countUp(num, amount), 450);
    }
    card.appendChild(body);

    // Pie: firma del canal + hora + 感謝 ("gratitud")
    const foot = el('div', 'alert-foot');
    const now = new Date();
    const hhmm = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
    const signature = String(config.signature || '').trim();
    foot.appendChild(el('span', '', signature ? `${signature} · ${hhmm}` : hhmm));
    foot.appendChild(el('span', 'thanks', '感謝'));
    card.appendChild(foot);

    return card;
  }

  function playSound() {
    if (!config.sound_enabled) return;
    try {
      const audio = new Audio(`sounds/${config.sound_file || 'alert.wav'}`);
      const vol = Number(config.volume !== undefined ? config.volume : 80);
      audio.volume = Math.max(0, Math.min(1, vol / 100));
      audio.play().catch(() => {});  // archivo faltante o política de autoplay
    } catch (_) {}
  }

  function showAlert(event) {
    return new Promise((resolve) => {
      const container = document.getElementById('alerts-container');
      if (!container) return resolve();

      const card = buildCard(event);
      container.appendChild(card);
      playSound();

      const displayDuration = Math.max(1, Number(config.duration) || 5) * 1000;
      setTimeout(() => {
        card.classList.remove('in');
        card.classList.add('out');
        setTimeout(() => {
          card.remove();
          resolve();
        }, 400);  // duración de slip-out
      }, displayDuration);
    });
  }
})();

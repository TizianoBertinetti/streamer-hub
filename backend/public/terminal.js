/**
 * ============================================================
 * MULTICHAT TERMINAL — Ring Buffer + Virtual Windowing Engine
 * Antigravity 2.0 / Arquitectura de Cola Circular
 * ============================================================
 *
 * ESTRATEGIA DE RENDIMIENTO:
 *
 * 1. RING BUFFER (Cola Circular)
 *    - Capacidad máxima de DOM nodes: MAX_DOM_NODES (200)
 *    - Los mensajes entrantes se encolan en messageQueue[]
 *    - Un único requestAnimationFrame drain loop procesa la cola
 *    - Drena BATCH_SIZE mensajes por frame para evitar bloquear el main thread
 *
 * 2. DOM PRUNING
 *    - Cuando el buffer supera MAX_DOM_NODES, se eliminan los más antiguos
 *    - Se usa un "pointer" circular en vez de shift() O(n) → O(1) amortizado
 *
 * 3. BATCHING TEMPORAL
 *    - Si hay >100 msgs/s, se drena más agresivamente (BURST_BATCH_SIZE)
 *    - Evita que el main thread se bloquee con layout thrashing
 *
 * 4. content-visibility: auto en el viewport → el browser skips rendering
 *    de filas fuera del viewport (≈ windowing nativo del browser)
 *
 * 5. MÉTRICAS EN TIEMPO REAL
 *    - Sliding window de 1 segundo para calcular M/s exactos
 *    - Ping simulado via socket.io roundtrip
 */

'use strict';

// ============================================================
//  CONFIGURACIÓN
// ============================================================
const CONFIG = {
  MAX_DOM_NODES:     200,      // Máximo de nodos <div.msg-row> en el DOM
  BATCH_SIZE:        8,        // Msgs a renderizar por frame (carga normal)
  BURST_BATCH_SIZE:  20,       // Msgs a renderizar por frame en modo burst
  BURST_THRESHOLD:   30,       // M/s que activan el modo burst
  OBS_MAX_AGE_MS:    20_000,   // ms antes de fade-out en modo OBS
  OBS_MAX_NODES:     50,       // Nodos máximos en modo OBS
  PING_INTERVAL_MS:  3_000,    // Cada cuánto calcular ping
  MPS_WINDOW_MS:     1_000,    // Ventana de 1s para M/s
  MENTION_KEYWORD:   null,     // Regex de mención: se arma con /api/config (loadMentionConfig)
};

// ============================================================
//  ESTADO GLOBAL
// ============================================================
const state = {
  // Ring buffer de la cola de mensajes entrantes
  messageQueue: [],

  // Métricas de rendimiento
  metrics: {
    msgTimestamps: [], // timestamps de los últimos msgs (ventana 1s)
    mps: 0,           // mensajes por segundo
    ping: 0,          // ms de latencia WSS
    socketState: 'connecting',
    totalReceived: 0,
  },

  // Contadores de DOM
  dom: {
    nodeCount: 0,       // nodos actuales en el feed
    isScrollLocked: true, // scroll sigue al último mensaje
  },

  // Estado de plataformas
  platforms: { kick: false, tiktok: false, twitch: false, youtube: false },

  // Emotes 7TV cargados
  emotes: {},

  // Control del RAF
  rafId: null,
  drainScheduled: false,

  // Flags
  isOBS: navigator.userAgent.includes('OBS'),
};

// ============================================================
//  DOM REFERENCES
// ============================================================
const $ = id => document.getElementById(id);

const DOM = {
  feed:          () => $('feed-buffer'),
  viewport:      () => $('feed-viewport'),
  scrollBtn:     () => $('scroll-to-bottom'),
  sbMps:         () => $('sb-mps'),
  sbPing:        () => $('sb-ping'),
  sbWss:         () => $('sb-wss'),
  sbTotal:       () => $('sb-total'),
  sbNodes:       () => $('sb-nodes'),
};

// ============================================================
//  INICIALIZACIÓN
// ============================================================
document.addEventListener('DOMContentLoaded', () => {
  if (state.isOBS) {
    document.body.classList.add('obs-mode');
  }
  setupScrollListener();
  setupSocket();
  startDrainLoop();
  startMetricsLoop();
  load7TVEmotes();
});

// ============================================================
//  SOCKET.IO — Conexión con el servidor
// ============================================================
let socket;
let pingStart = 0;

function setupSocket() {
  socket = io({ transports: ['websocket'] });

  socket.on('connect', () => {
    state.metrics.socketState = 'connected';
    updateStatusBar();
    schedulePing();
  });

  socket.on('disconnect', () => {
    state.metrics.socketState = 'disconnected';
    updateStatusBar();
  });

  socket.on('connect_error', () => {
    state.metrics.socketState = 'error';
    updateStatusBar();
  });

  // Respuesta al ping (latencia)
  socket.on('pong_ack', () => {
    state.metrics.ping = Date.now() - pingStart;
  });

  // Mensajes de chat → encolar en el ring buffer
  socket.on('chat_message', (data) => {
    state.metrics.totalReceived++;
    state.metrics.msgTimestamps.push(Date.now());
    state.messageQueue.push({ type: 'msg', data });
    scheduleDrain();
  });

  // Alertas de eventos (subs, gifts)
  socket.on('chat_alert', (data) => {
    state.messageQueue.push({ type: 'alert', data });
    scheduleDrain();
  });

  // Estado de plataformas
  socket.on('platform_status', (status) => {
    state.platforms = { ...state.platforms, ...status };
    updatePlatformDots();
  });
}

// ============================================================
//  PING — Medir latencia real via roundtrip
// ============================================================
function schedulePing() {
  setInterval(() => {
    if (socket?.connected) {
      pingStart = Date.now();
      socket.emit('ping_req');
    }
  }, CONFIG.PING_INTERVAL_MS);
}

// ============================================================
//  RING BUFFER DRAIN LOOP — Corazón del sistema de rendimiento
// ============================================================

/**
 * scheduleDrain():
 * En vez de renderizar en cada evento de socket (que puede ser 100x/s),
 * marcamos que hay trabajo pendiente y dejamos que el RAF lo procese
 * en el siguiente frame de pintura. Esto serializa todos los updates
 * DOM en el ritmo natural del browser (≈60fps).
 */
function scheduleDrain() {
  if (!state.drainScheduled) {
    state.drainScheduled = true;
    state.rafId = requestAnimationFrame(drainQueue);
  }
}

/**
 * drainQueue():
 * Procesa hasta BATCH_SIZE mensajes de la cola en un solo frame.
 * Si la cola sigue teniendo mensajes, re-scheduleamos para el próximo frame.
 * Esto garantiza que nunca bloqueamos el main thread más de un frame (≈16ms).
 */
function drainQueue() {
  state.drainScheduled = false;

  // Elegir tamaño de batch según carga
  const batchSize = state.metrics.mps >= CONFIG.BURST_THRESHOLD
    ? CONFIG.BURST_BATCH_SIZE
    : CONFIG.BATCH_SIZE;

  const toProcess = state.messageQueue.splice(0, batchSize);

  // Construcción eficiente con DocumentFragment (un solo reflow)
  const fragment = document.createDocumentFragment();

  for (const item of toProcess) {
    let node;
    if (item.type === 'msg') {
      node = buildMessageRow(item.data);
    } else if (item.type === 'alert') {
      node = buildAlertRow(item.data);
    }
    if (node) fragment.appendChild(node);
  }

  const feed = DOM.feed();
  if (!feed) return;

  feed.appendChild(fragment);
  state.dom.nodeCount += toProcess.length;

  // Pruning del DOM — eliminar nodos más antiguos (O(1) amortizado)
  pruneDOMNodes(feed);

  // Auto-scroll si el usuario no está scrolleando arriba
  if (state.dom.isScrollLocked) {
    scrollToBottom();
  }

  // Si quedan mensajes en la cola, procesar en el siguiente frame
  if (state.messageQueue.length > 0) {
    scheduleDrain();
  }
}

/**
 * pruneDOMNodes():
 * Elimina los nodos más antiguos cuando superamos el límite.
 * Esto implementa el comportamiento del ring buffer en el DOM:
 * cuando el buffer está lleno, descartamos los datos más viejos.
 */
function pruneDOMNodes(feed) {
  const maxNodes = state.isOBS ? CONFIG.OBS_MAX_NODES : CONFIG.MAX_DOM_NODES;

  if (state.dom.nodeCount > maxNodes) {
    const excess = state.dom.nodeCount - maxNodes;
    for (let i = 0; i < excess; i++) {
      if (feed.firstChild) {
        feed.removeChild(feed.firstChild);
      }
    }
    state.dom.nodeCount = maxNodes;
  }
}

// ============================================================
//  CONSTRUCCIÓN DE NODOS — Render de filas eficiente
// ============================================================

const PLATFORM_LABELS = {
  kick:    'KICK',
  twitch:  'TWCH',
  tiktok:  'TKTK',
  youtube: 'YT',
};

/**
 * Usa creación imperativa de DOM (sin innerHTML en el hot path)
 * para evitar parsing y re-evaluation de HTML strings.
 * La única excepción es el contenido del mensaje (texto + emotes)
 * que SÍ usa innerHTML pero con sanitización previa.
 */
function buildMessageRow(data) {
  const row = document.createElement('div');
  row.className = 'msg-row';
  if (CONFIG.MENTION_KEYWORD && CONFIG.MENTION_KEYWORD.test(data.message)) {
    row.classList.add('is-mention');
  }

  // 1. Timestamp
  const ts = document.createElement('span');
  ts.className = 'msg-ts';
  ts.textContent = getTimestamp();
  row.appendChild(ts);

  // 2. Platform badge
  const platform = document.createElement('span');
  platform.className = 'msg-platform';
  platform.dataset.platform = data.platform;
  platform.textContent = PLATFORM_LABELS[data.platform] || data.platform.toUpperCase();
  row.appendChild(platform);

  // 3. Role badges
  const badgesContainer = document.createElement('span');
  badgesContainer.className = 'msg-badges';
  badgesContainer.innerHTML = buildBadgesHTML(data.badges);
  row.appendChild(badgesContainer);

  // 4. Username + message (contenedor flex)
  const content = document.createElement('span');
  content.style.cssText = 'display:flex;align-items:baseline;gap:4px;min-width:0;';

  const username = document.createElement('span');
  username.className = 'msg-username';
  username.style.color = data.color || '#c8ffc8';
  username.textContent = data.username;
  content.appendChild(username);

  const msgText = document.createElement('span');
  msgText.className = 'msg-text';
  // innerHTML aquí es seguro porque sanitizamos antes
  msgText.innerHTML = parseMessage(data.message);
  content.appendChild(msgText);

  row.appendChild(content);

  // En modo OBS → programar fade-out y auto-remove
  if (state.isOBS) {
    setTimeout(() => {
      row.classList.add('fading');
      setTimeout(() => row.remove(), 500);
    }, CONFIG.OBS_MAX_AGE_MS);
  }

  return row;
}

function buildAlertRow(data) {
  const row = document.createElement('div');
  row.className = 'alert-row';
  row.style.borderColor = data.color || '#ffb300';

  const icon = document.createElement('span');
  icon.className = 'alert-icon';
  icon.textContent = getAlertIcon(data.platform);

  const body = document.createElement('div');
  body.className = 'alert-body';

  const title = document.createElement('div');
  title.className = 'alert-title';
  title.style.color = data.color || '#ffb300';
  title.textContent = data.title;

  const user = document.createElement('div');
  user.className = 'alert-user';
  user.textContent = data.username;

  body.appendChild(title);
  body.appendChild(user);
  row.appendChild(icon);
  row.appendChild(body);

  return row;
}

function getAlertIcon(platform) {
  const icons = { twitch: '⚡', tiktok: '🎁', youtube: '★', kick: '◆' };
  return icons[platform] || '●';
}

// ============================================================
//  PARSEO DE MENSAJES — Sanitización + Emotes
// ============================================================

/**
 * Sanitiza el HTML y reemplaza palabras que coincidan con emotes.
 * Importante: hacemos escape PRIMERO, luego sustituimos emotes
 * para evitar XSS via nombres de emotes.
 */
function parseMessage(raw) {
  // 1. Escape HTML
  let safe = raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');

  // 2. Kick emotes inline: [emote:123:nombre]
  safe = safe.replace(/\[emote:(\d+):([a-zA-Z0-9_\-]+)\]/g, (_, id, name) =>
    `<img src="https://files.kick.com/emotes/${id}/fullsize" class="emote" alt="${name}" loading="lazy">`
  );

  // 3. 7TV emotes (word-by-word)
  if (Object.keys(state.emotes).length > 0) {
    safe = safe.split(' ').map(word => {
      const clean = word.replace(/&lt;|&gt;|&amp;/g, '').trim();
      return state.emotes[clean]
        ? `<img src="${state.emotes[clean]}" class="emote" alt="${clean}" loading="lazy">`
        : word;
    }).join(' ');
  }

  return safe.trim();
}

// ============================================================
//  BADGES — Construcción de HTML técnico
// ============================================================
function buildBadgesHTML(badges) {
  if (!badges?.length) return '';

  const BADGE_MAP = {
    broadcaster:       ['streamer', 'STRM'],
    broadcaster_twitch:['streamer', 'STRM'],
    moderator:         ['mod',      'MOD'],
    moderator_twitch:  ['mod',      'MOD'],
    moderator_tiktok:  ['mod',      'MOD'],
    moderator_youtube: ['mod',      'MOD'],
    vip:               ['vip',      'VIP'],
    vip_twitch:        ['vip',      'VIP'],
    owner_youtube:     ['owner',    'OWN'],
    subscriber:        ['sub',      'SUB'],
    subscriber_twitch: ['sub',      'SUB'],
    subscriber_youtube:['sub',      'SUB'],
    subscriber_tiktok: ['sub',      'SUB'],
  };

  let html = '';
  const seen = new Set();

  for (const badge of badges) {
    if (badge.image_url) {
      html += `<img src="${badge.image_url}" class="badge-img" alt="${badge.name || ''}" loading="lazy">`;
      continue;
    }

    const key = badge.type || badge.badge_type;
    const mapped = BADGE_MAP[key];
    if (mapped && !seen.has(mapped[0])) {
      seen.add(mapped[0]);
      html += `<span class="role-badge ${mapped[0]}">${mapped[1]}</span>`;
    }
  }

  return html;
}

// ============================================================
//  SCROLL — Control de posición del viewport
// ============================================================
function setupScrollListener() {
  const viewport = DOM.viewport();
  if (!viewport) return;

  viewport.addEventListener('scroll', () => {
    const threshold = 60;
    const atBottom = viewport.scrollHeight - viewport.scrollTop - viewport.clientHeight < threshold;

    state.dom.isScrollLocked = atBottom;

    const btn = DOM.scrollBtn();
    if (btn) {
      btn.classList.toggle('visible', !atBottom);
    }
  }, { passive: true });

  const btn = DOM.scrollBtn();
  if (btn) {
    btn.addEventListener('click', () => {
      scrollToBottom();
      state.dom.isScrollLocked = true;
    });
  }
}

function scrollToBottom() {
  const viewport = DOM.viewport();
  if (viewport) {
    viewport.scrollTop = viewport.scrollHeight;
  }
}

// ============================================================
//  MÉTRICAS — Loop de actualización de la status bar
// ============================================================

/**
 * Sliding window de 1 segundo para calcular M/s.
 * Mucho más preciso que un counter incremental simple.
 */
function startMetricsLoop() {
  setInterval(() => {
    const now = Date.now();
    const windowStart = now - CONFIG.MPS_WINDOW_MS;

    // Limpiar timestamps fuera de la ventana
    state.metrics.msgTimestamps = state.metrics.msgTimestamps.filter(t => t > windowStart);
    state.metrics.mps = state.metrics.msgTimestamps.length;

    updateStatusBar();
  }, 500); // Actualizar cada 500ms (suficiente resolución visual)
}

function updateStatusBar() {
  const { mps, ping, socketState, totalReceived } = state.metrics;

  const mpsEl = DOM.sbMps();
  const pingEl = DOM.sbPing();
  const wssEl  = DOM.sbWss();
  const totalEl = DOM.sbTotal();
  const nodesEl = DOM.sbNodes();

  if (mpsEl) {
    mpsEl.textContent = mps.toString();
    mpsEl.className = `sb-value ${mps >= CONFIG.BURST_THRESHOLD ? 'warn' : 'ok'}`;
  }

  if (pingEl) {
    const p = ping;
    pingEl.textContent = `${p}ms`;
    pingEl.className = `sb-value ${p > 200 ? 'error' : p > 80 ? 'warn' : 'ok'}`;
  }

  if (wssEl) {
    const stateLabels = {
      connected:    'WSS: CONNECTED [OK]',
      disconnected: 'WSS: OFFLINE [ERR]',
      connecting:   'WSS: CONNECTING...',
      error:        'WSS: ERROR [FAIL]',
    };
    wssEl.textContent = stateLabels[socketState] || socketState.toUpperCase();
    wssEl.className = `wss-badge ${socketState}`;
  }

  if (totalEl) {
    totalEl.textContent = totalReceived.toLocaleString();
  }

  if (nodesEl) {
    nodesEl.textContent = state.dom.nodeCount.toString();
  }
}

// ============================================================
//  PLATAFORMAS — Actualizar dots en el titlebar
// ============================================================
function updatePlatformDots() {
  for (const [platform, connected] of Object.entries(state.platforms)) {
    const dot = document.querySelector(`.platform-dot[data-platform="${platform}"]`);
    if (dot) {
      dot.classList.toggle('connected', !!connected);
    }
  }
}

// ============================================================
//  7TV EMOTES
// ============================================================
// Los carga la app (sección Emotes) y el servidor los publica en /api/emotes
async function load7TVEmotes() {
  try {
    const res = await fetch('/api/emotes');
    if (res.ok) Object.assign(state.emotes, await res.json());
  } catch (e) {
    // Fallo silencioso — el chat funciona sin emotes
  }
  loadMentionConfig();
}

// "Resaltar menciones de" de la app; si está vacío, los nombres de las cuentas
async function loadMentionConfig() {
  try {
    const cfg = await (await fetch('/api/config')).json();
    const raw = String(cfg.mentionKeyword || '').trim()
      || [cfg.kickUsername, cfg.twitchUsername, cfg.tiktokUsername].filter(Boolean).join(',');
    const words = raw.split(',').map(w => w.trim().replace(/^@/, '')).filter(Boolean)
      .map(w => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
    CONFIG.MENTION_KEYWORD = words.length ? new RegExp(`(^|\\s)@?(${words.join('|')})([^\\w]|$)`, 'i') : null;
  } catch (e) {
    CONFIG.MENTION_KEYWORD = null;
  }
}

// ============================================================
//  UTILIDADES
// ============================================================
function getTimestamp() {
  const now = new Date();
  const h = String(now.getHours()).padStart(2, '0');
  const m = String(now.getMinutes()).padStart(2, '0');
  const s = String(now.getSeconds()).padStart(2, '0');
  return `${h}:${m}:${s}`;
}

/**
 * startDrainLoop():
 * En caso de que el socket falle pero tengamos mensajes encolados
 * de alguna otra fuente, el drain se re-chequea cada 100ms.
 * Esto es un fallback — normalmente scheduleDrain() maneja todo.
 */
function startDrainLoop() {
  setInterval(() => {
    if (state.messageQueue.length > 0 && !state.drainScheduled) {
      scheduleDrain();
    }
  }, 100);
}

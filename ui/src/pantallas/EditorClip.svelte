<script>
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Campo from "../kit/Campo.svelte";
  import Llave from "../kit/Llave.svelte";

  const CALIDAD_EXPORTAR = [["alta", "Alta"], ["media", "Media"]];
  const EFECTOS = [
    ["zooms", 1.15, "Zoom suave"],
    ["zooms", 1.35, "Zoom medio"],
    ["zooms", 1.6, "Zoom fuerte"],
    ["speeds", 0.5, "Cámara lenta ×0,5"],
    ["speeds", 0.75, "Cámara lenta ×0,75"],
    ["speeds", 1.5, "Rápido ×1,5"],
    ["speeds", 2.0, "Rápido ×2"],
  ];
  const DURACIONES_NOTA = [[2, "2 s"], [3, "3 s"], [5, "5 s"]];
  const ZONAS = [["cam", "Cámara", "CÁMARA"], ["game", "Juego", "JUEGO"], ["crop", "Recorte", "RECORTE"]];
  const MIN_TRIM = 1.0;
  const MIN_ZONE = 0.03;
  const HANDLE = 7;
  const HANDLE_REACH = 8;
  const ZONE_REACH = 7;

  let { cerrar } = $props();

  const d = $derived(pantalla.datos);
  const ed = $derived(d?.editor ?? {});
  const clip = $derived((d?.clips ?? []).find((c) => c.id === ed.clip_id) ?? null);
  const duracion = $derived(clip?.duracion ?? 0);
  const inicioGuardado = $derived(Math.max(0, Math.min(duracion, clip?.edit?.in ?? 0)));
  const finGuardado = $derived.by(() => {
    const o = clip?.edit?.out;
    return o && o > inicioGuardado ? Math.min(duracion, o) : duracion;
  });
  const formatoGuardado = $derived(clip?.edit?.layout ?? d?.ajustes?.editor?.layout ?? "cam_top");
  const plantillas = $derived(d?.ajustes?.templates ?? []);

  let videoEl = $state(null);
  let canvasVideo = $state(null);
  let canvasLinea = $state(null);
  let anchoLinea = $state(640);
  let canvasZonas = $state(null);
  let cuadroFijo = $state(null);

  let posicion = $state(0);
  let reproduciendo = $state(false);
  let soloRecorte = $state(false);
  let comoResultado = $state(true);

  let arrastreTrim = $state(null); // null | [inicio, fin]
  let agarreTrim = $state(null); // null | "in" | "out" | "head"
  let corteDesde = $state(null);
  let efectoDesde = $state(null);
  let efectoIndice = $state(0);

  let tipoZona = $state("cam");
  let zonaViva = $state(null); // null | [tipo, [x, y, w, h]]
  let arrastreZona = $state(null);

  let plantillaIndice = $state(0);
  let nombrePlantilla = $state("");

  let textoNota = $state("");
  let lugarNota = $state("top");
  let duracionNota = $state(3);

  let tituloTexto = $state("");
  let subtitulosTexto = $state("");
  let ultimoClipId = $state(null);

  const inicio = $derived(arrastreTrim ? arrastreTrim[0] : inicioGuardado);
  const fin = $derived(arrastreTrim ? arrastreTrim[1] : finGuardado);

  const cortes = $derived(
    (clip?.edit?.cuts ?? []).filter((c) => Array.isArray(c) && c.length >= 2).map((c) => [Number(c[0]), Number(c[1])])
  );
  const zooms = $derived(
    (clip?.edit?.zooms ?? []).map((r) => [Number(r.s), Number(r.e), Number(r.v)])
  );
  const velocidades = $derived(
    (clip?.edit?.speeds ?? []).map((r) => [Number(r.s), Number(r.e), Number(r.v)])
  );
  const notas = $derived(clip?.edit?.notes ?? []);

  function zonaGuardada(clave) {
    if (!clip) return null;
    if (Object.prototype.hasOwnProperty.call(clip.edit ?? {}, clave)) {
      const z = clip.edit[clave];
      return Array.isArray(z) && z.length === 4 ? z.map(Number) : null;
    }
    const z = d?.ajustes?.regions?.[clip.fuente]?.[clave];
    return Array.isArray(z) && z.length === 4 ? z.map(Number) : null;
  }

  function zonaActual(clave) {
    if (zonaViva && zonaViva[0] === clave) return zonaViva[1];
    return zonaGuardada(clave);
  }

  const tiposActivos = $derived(
    formatoGuardado === "cam_top" ? ["cam", "game"] : formatoGuardado === "crop" ? ["crop"] : []
  );

  const formatoEfectivo = $derived.by(() => {
    if (formatoGuardado === "cam_top" && !zonaActual("cam")) return "crop";
    return formatoGuardado;
  });

  const esVertical = $derived(formatoEfectivo !== "original");

  $effect(() => {
    if (tiposActivos.length && !tiposActivos.includes(tipoZona)) {
      tipoZona = tiposActivos[0];
    }
  });

  $effect(() => {
    if (!clip) return;
    if (clip.id !== ultimoClipId) {
      ultimoClipId = clip.id;
      posicion = inicioGuardado;
      reproduciendo = false;
      soloRecorte = false;
      arrastreTrim = null;
      corteDesde = null;
      efectoDesde = null;
      zonaViva = null;
      cuadroFijo = null;
      tituloTexto = clip.edit?.title ?? "";
      subtitulosTexto = ed.subtitulos_texto ?? "";
    }
  });

  $effect(() => {
    if (ed.subtitulos_texto !== undefined && document.activeElement?.dataset?.campo !== "subtitulos") {
      subtitulosTexto = ed.subtitulos_texto;
    }
  });

  $effect(() => {
    if (clip && document.activeElement?.dataset?.campo !== "titulo") {
      tituloTexto = clip.edit?.title ?? "";
    }
  });

  function reloj(t) {
    const n = Math.max(0, t ?? 0);
    const min = Math.floor(n / 60);
    const seg = (n % 60).toFixed(1).padStart(4, "0");
    return `${min}:${seg}`;
  }

  function duracionFinal() {
    let kept = [];
    let at = inicio;
    for (const [a, b] of cortes) {
      if (b <= inicio || a >= fin) continue;
      if (a > at) kept.push([at, a]);
      at = Math.max(at, b);
    }
    if (fin > at) kept.push([at, fin]);
    let total = 0;
    for (const [a, b] of kept) {
      let cur = a;
      for (const [s, e, v] of velocidades) {
        if (e <= a || s >= b) continue;
        const s0 = Math.max(s, a);
        const e0 = Math.min(e, b);
        if (s0 > cur) total += s0 - cur;
        total += (e0 - s0) / v;
        cur = e0;
      }
      if (b > cur) total += b - cur;
    }
    return total;
  }

  function buscar(t) {
    const clamped = Math.max(0, Math.min(duracion, t));
    posicion = clamped;
    if (videoEl) videoEl.currentTime = clamped;
  }

  function alternarReproducir() {
    if (!videoEl) return;
    if (!videoEl.paused) {
      videoEl.pause();
      soloRecorte = false;
      return;
    }
    soloRecorte = false;
    if (videoEl.currentTime >= duracion - 0.1) {
      videoEl.currentTime = inicio;
    }
    videoEl.play().catch(() => {});
  }

  function verRecorte() {
    if (!videoEl) return;
    soloRecorte = true;
    videoEl.currentTime = inicio;
    videoEl.play().catch(() => {});
  }

  function mover(segundos) {
    buscar((videoEl?.currentTime ?? posicion) + segundos);
  }

  function paso(cuadros) {
    videoEl?.pause();
    mover(cuadros / 30);
  }

  async function marcarBorde(esInicio) {
    const t = videoEl?.currentTime ?? posicion;
    const nuevoInicio = esInicio ? Math.max(0, Math.min(t, fin - MIN_TRIM)) : inicio;
    const nuevoFin = esInicio ? fin : Math.max(t, inicio + MIN_TRIM);
    await pedir("guardar_rango", { desde: nuevoInicio, hasta: nuevoFin });
  }

  async function marcarCorte() {
    const at = videoEl?.currentTime ?? posicion;
    if (corteDesde === null) {
      corteDesde = at;
      return;
    }
    const desde = corteDesde;
    corteDesde = null;
    await pedir("agregar_corte", { desde, hasta: at });
  }

  async function marcarEfecto() {
    const at = videoEl?.currentTime ?? posicion;
    if (efectoDesde === null) {
      efectoDesde = at;
      return;
    }
    const desde = efectoDesde;
    efectoDesde = null;
    const [lista, valor] = EFECTOS[efectoIndice] ?? EFECTOS[0];
    await pedir("agregar_efecto", { lista, desde, hasta: at, valor });
  }

  function capturarCuadro() {
    if (!videoEl || !videoEl.videoWidth || !videoEl.videoHeight) return;
    const off = document.createElement("canvas");
    off.width = videoEl.videoWidth;
    off.height = videoEl.videoHeight;
    off.getContext("2d")?.drawImage(videoEl, 0, 0);
    cuadroFijo = off;
    dibujarZonas();
  }

  function alCargarVideo() {
    if (!videoEl) return;
    const metaCuadro = inicioGuardado + Math.min(3, duracion / 2);
    videoEl.currentTime = Math.min(duracion, metaCuadro);
    const capturarUnaVez = () => {
      capturarCuadro();
      videoEl.currentTime = inicioGuardado;
      posicion = inicioGuardado;
      videoEl.removeEventListener("seeked", capturarUnaVez);
    };
    videoEl.addEventListener("seeked", capturarUnaVez);
  }

  function alAvanzarVideo() {
    if (!videoEl) return;
    const t = videoEl.currentTime;
    posicion = t;
    if (!videoEl.paused) {
      const salto = cortes.find(([a, b]) => a <= t && t < b - 0.05);
      if (salto) {
        videoEl.currentTime = salto[1];
        return;
      }
      if (soloRecorte && t >= fin) {
        videoEl.pause();
        soloRecorte = false;
      }
    }
  }

  // Atajos de teclado (no actúan si se está escribiendo en un campo)
  function manejarTecla(e) {
    const tag = e.target?.tagName;
    if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || e.target?.isContentEditable) return;
    const k = e.key.toLowerCase();
    if (e.ctrlKey && k === "z") {
      e.preventDefault();
      pedir("deshacer");
      return;
    }
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    if (e.key === " ") {
      e.preventDefault();
      alternarReproducir();
    } else if (k === "j") {
      e.preventDefault();
      mover(-5);
    } else if (k === "k") {
      e.preventDefault();
      videoEl?.pause();
    } else if (k === "l") {
      e.preventDefault();
      mover(5);
    } else if (e.key === "Home") {
      e.preventDefault();
      buscar(inicio);
    } else if (e.key === "End") {
      e.preventDefault();
      buscar(fin);
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      e.shiftKey ? paso(-1) : mover(-1);
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      e.shiftKey ? paso(1) : mover(1);
    } else if (k === "i") {
      e.preventDefault();
      marcarBorde(true);
    } else if (k === "o") {
      e.preventDefault();
      marcarBorde(false);
    } else if (k === "x") {
      e.preventDefault();
      marcarCorte();
    } else if (k === "z") {
      e.preventDefault();
      marcarEfecto();
    }
  }

  // Geometría compartida con hub::clip_edit / clip_sources
  function par(v) {
    const r = Math.round(v);
    return r - (r % 2);
  }
  function rectPx(z, w, h) {
    const x = Math.max(0, Math.min(1, z[0]));
    const y = Math.max(0, Math.min(1, z[1]));
    const rw = Math.max(0.02, Math.min(1 - x, z[2]));
    const rh = Math.max(0.02, Math.min(1 - y, z[3]));
    return [par(x * w), par(y * h), Math.max(2, par(rw * w)), Math.max(2, par(rh * h))];
  }
  function camHeight(cam, w, h) {
    const [, , cw, ch] = rectPx(cam, w, h);
    return par(Math.max(1920 * 0.25, Math.min(1920 * 0.5, (1080 * ch) / Math.max(1, cw))));
  }
  function fitCrop(zone, w, h, aspect) {
    let cw = w / h < aspect ? w : h * aspect;
    let ch = w / h < aspect ? w / aspect : h;
    let cx = w / 2;
    let cy = h / 2;
    if (zone) {
      const [zx, zy, zw, zh] = rectPx(zone, w, h);
      cx = zx + zw / 2;
      cy = zy + zh / 2;
      cw = Math.min(cw, Math.max(zw, zh * aspect));
      ch = cw / aspect;
    }
    cw = Math.max(2, par(cw));
    ch = Math.max(2, par(ch));
    const gx = par(Math.max(0, Math.min(w - cw, cx - cw / 2)));
    const gy = par(Math.max(0, Math.min(h - ch, cy - ch / 2)));
    return [gx, gy, cw, ch];
  }
  function mainCrop(layout, w, h, cam, game, crop) {
    if (layout === "cam_top" && cam) {
      return fitCrop(game, w, h, 1080 / (1920 - camHeight(cam, w, h)));
    }
    if (layout === "crop" || layout === "cam_top") {
      return fitCrop(crop ?? game, w, h, 1080 / 1920);
    }
    return null;
  }
  function trackAt(track, t) {
    if (!track?.length) return null;
    if (t <= track[0][0]) return track[0][1];
    for (let i = 0; i < track.length - 1; i++) {
      const [t0, x0] = track[i];
      const [t1, x1] = track[i + 1];
      if (t < t1) return t1 - t0 < 1e-6 ? x1 : x0 + ((x1 - x0) * (t - t0)) / (t1 - t0);
    }
    return track[track.length - 1][1];
  }
  function encajar(cw, ch, w, h) {
    const escala = Math.min(cw / Math.max(1, w), ch / Math.max(1, h));
    const dw = w * escala;
    const dh = h * escala;
    return { x: (cw - dw) / 2, y: (ch - dh) / 2, w: dw, h: dh };
  }

  // Renderizado del video en canvas ("Cómo va a salir")
  function dibujarVideo() {
    if (!canvasVideo || !videoEl || !comoResultado || !videoEl.videoWidth) return;
    const ctx = canvasVideo.getContext("2d");
    const cw = canvasVideo.width;
    const ch = canvasVideo.height;
    ctx.fillStyle = "#111";
    ctx.fillRect(0, 0, cw, ch);

    const vw = videoEl.videoWidth;
    const vh = videoEl.videoHeight;
    const cam = zonaActual("cam");
    const game = zonaActual("game");
    let crop = zonaActual("crop");
    const layout = formatoEfectivo;

    if (layout === "crop" && clip?.edit?.follow && clip?.edit?.track?.length) {
      const cara = trackAt(clip.edit.track, posicion);
      if (cara !== null) {
        const ancho = Math.min(1, (vh * 9) / 16 / Math.max(1, vw));
        crop = [Math.max(0, Math.min(1 - ancho, cara - ancho / 2)), 0, ancho, 1];
      }
    }

    const outW = layout === "original" ? vw : 1080;
    const outH = layout === "original" ? vh : 1920;
    const area = encajar(cw, ch, outW, outH);
    const zoomActual = zooms.find(([s, e]) => s <= posicion && posicion < e)?.[2] ?? 1;

    ctx.save();
    ctx.beginPath();
    ctx.rect(area.x, area.y, area.w, area.h);
    ctx.clip();

    const zx = area.x - (area.w * (zoomActual - 1)) / 2;
    const zy = area.y - (area.h * (zoomActual - 1)) / 2;
    const zw = area.w * zoomActual;
    const zh = area.h * zoomActual;
    const esc = zw / outW;

    if (layout === "cam_top" && cam) {
      const top = camHeight(cam, vw, vh);
      const [cx, cy, ccw, cch] = rectPx(cam, vw, vh);
      const asp = 1080 / top;
      const src = ccw / cch > asp
        ? [cx + (ccw - cch * asp) / 2, cy, cch * asp, cch]
        : [cx, cy + (cch - ccw / asp) / 2, ccw, ccw / asp];
      const lower = mainCrop(layout, vw, vh, cam, game, null) ?? [0, 0, vw, vh];
      ctx.drawImage(videoEl, src[0], src[1], src[2], src[3], zx, zy, 1080 * esc, top * esc);
      ctx.drawImage(videoEl, lower[0], lower[1], lower[2], lower[3], zx, zy + top * esc, 1080 * esc, (1920 - top) * esc);
    } else if (layout === "blur") {
      ctx.save();
      ctx.filter = "blur(14px)";
      const cbg = fitCrop(null, vw, vh, 1080 / 1920);
      ctx.drawImage(videoEl, cbg[0], cbg[1], cbg[2], cbg[3], zx, zy, zw, zh);
      ctx.restore();
      const fitted = (1080 * vh) / Math.max(1, vw);
      ctx.drawImage(videoEl, 0, 0, vw, vh, zx, zy + ((1920 - fitted) / 2) * esc, 1080 * esc, fitted * esc);
    } else if (layout === "crop") {
      const c = mainCrop(layout, vw, vh, null, game, crop) ?? [0, 0, vw, vh];
      ctx.drawImage(videoEl, c[0], c[1], c[2], c[3], zx, zy, zw, zh);
    } else {
      ctx.drawImage(videoEl, 0, 0, vw, vh, zx, zy, zw, zh);
    }

    // Textos aproximados sobre el video
    const escalaTexto = area.h / outH;
    const base = Math.min(outW, outH) * (outH > outW ? 0.072 : 0.062);
    const subSize = (base * (clip?.edit?.sub_size ?? 100)) / 100;
    const titleSize = (base * 0.85 * (clip?.edit?.title_size ?? 100)) / 100;
    const titleMargin = (outH * (clip?.edit?.title_pos ?? 5)) / 100;
    const subMargin = (outH * (clip?.edit?.sub_pos ?? (outH > outW ? 24 : 7))) / 100;
    const upper = d?.ajustes?.editor?.upper ?? false;

    ctx.textAlign = "center";
    ctx.textBaseline = "top";
    if (tituloTexto.trim()) {
      const px = Math.max(10, titleSize * escalaTexto * 0.72);
      ctx.font = `700 ${px}px sans-serif`;
      const y = area.y + titleMargin * escalaTexto;
      const wTxt = ctx.measureText(tituloTexto.trim()).width + 12;
      ctx.fillStyle = "rgba(0,0,0,0.75)";
      ctx.fillRect(area.x + (area.w - wTxt) / 2, y - 2, wTxt, px * 1.25);
      ctx.fillStyle = "#fff";
      ctx.fillText(tituloTexto.trim(), area.x + area.w / 2, y);
    }

    for (const n of notas) {
      if (posicion < n.s || posicion >= n.e) continue;
      const txt = upper ? n.text.toUpperCase() : n.text;
      const px = Math.max(10, titleSize * escalaTexto * 0.72);
      ctx.font = `700 ${px}px sans-serif`;
      const y = n.place === "middle"
        ? area.y + area.h / 2 - px * 0.6
        : n.place === "bottom"
          ? area.y + area.h - (subMargin + subSize * 3) * escalaTexto
          : area.y + (titleMargin + (tituloTexto.trim() ? titleSize * 2 : 0)) * escalaTexto;
      const wTxt = ctx.measureText(txt).width + 12;
      ctx.fillStyle = "rgba(0,0,0,0.75)";
      ctx.fillRect(area.x + (area.w - wTxt) / 2, y - 2, wTxt, px * 1.25);
      ctx.fillStyle = "#fff";
      ctx.fillText(txt, area.x + area.w / 2, y);
    }

    ctx.restore();
  }

  $effect(() => {
    if (!comoResultado) return;
    posicion;
    formatoEfectivo;
    zonaViva;
    tituloTexto;
    notas;
    zooms;
    dibujarVideo();
    if (!reproduciendo) return;
    let id;
    const loop = () => {
      alAvanzarVideo();
      dibujarVideo();
      id = requestAnimationFrame(loop);
    };
    id = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(id);
  });

  // Línea de tiempo (trim.rs)
  function trackX(t, width) {
    return HANDLE + (t / Math.max(0.01, duracion)) * (width - 2 * HANDLE - 1);
  }
  function trackT(x, width) {
    return Math.max(0, Math.min(duracion, ((x - HANDLE) / Math.max(1, width - 2 * HANDLE - 1)) * duracion));
  }

  function dibujarLinea() {
    if (!canvasLinea || !clip) return;
    const ctx = canvasLinea.getContext("2d");
    const w = canvasLinea.width;
    const h = canvasLinea.height;
    ctx.clearRect(0, 0, w, h);

    const cs = getComputedStyle(canvasLinea);
    const fondo = cs.getPropertyValue("--bloque").trim() || "#222";
    const alto = cs.getPropertyValue("--alto").trim() || "#333";
    const linea = cs.getPropertyValue("--linea").trim() || "#555";
    const tinta = cs.getPropertyValue("--tinta").trim() || "#eee";
    const suave = cs.getPropertyValue("--suave").trim() || "#999";
    const vivo = cs.getPropertyValue("--vivo").trim() || "#e5484d";
    const bien = cs.getPropertyValue("--bien").trim() || "#3b82f6";

    const ty = 16;
    const th = h - 34;
    const bottom = ty + th;
    const x = (t) => trackX(t, w);

    ctx.fillStyle = fondo;
    ctx.fillRect(HANDLE, ty, w - 2 * HANDLE - 1, th);
    ctx.fillStyle = alto;
    ctx.fillRect(x(inicio), ty, x(fin) - x(inicio), th);

    // Onda de audio (-50 a -5 dB)
    ctx.fillStyle = linea;
    for (const [t, db] of ed.onda ?? []) {
      const share = Math.max(0, Math.min(1, (db + 50) / 45));
      const bh = Math.round(share * (th - 2));
      if (bh >= 1) ctx.fillRect(Math.round(x(t)), bottom - 1 - bh, 1, bh);
    }

    // Zooms (arriba) y velocidades (abajo)
    ctx.fillStyle = vivo;
    for (const [s, e] of zooms) ctx.fillRect(x(s), ty, x(e) - x(s), 3);
    ctx.fillStyle = bien;
    for (const [s, e] of velocidades) ctx.fillRect(x(s), bottom - 3, x(e) - x(s), 3);

    if (efectoDesde !== null) {
      ctx.strokeStyle = vivo;
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(x(efectoDesde), ty);
      ctx.lineTo(x(efectoDesde), bottom);
      ctx.stroke();
    }

    // Tramos quitados
    for (const [a, b] of cortes) {
      const l = x(a);
      const r = x(b);
      ctx.fillStyle = fondo;
      ctx.fillRect(l, ty, r - l, th);
      ctx.strokeStyle = suave;
      ctx.lineWidth = 1;
      for (let s = l; s < r; s += 6) {
        ctx.beginPath();
        ctx.moveTo(Math.min(s, r), bottom);
        ctx.lineTo(Math.min(s + th, r), ty);
        ctx.stroke();
      }
    }
    if (corteDesde !== null) {
      ctx.strokeStyle = suave;
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(x(corteDesde), ty);
      ctx.lineTo(x(corteDesde), bottom);
      ctx.stroke();
    }

    // Marcas de tiempo y chat
    const cada = duracion <= 90 ? 5 : 10;
    ctx.strokeStyle = linea;
    ctx.lineWidth = 1;
    for (let tick = cada; tick < duracion; tick += cada) {
      ctx.beginPath();
      ctx.moveTo(x(tick), bottom - 5);
      ctx.lineTo(x(tick), bottom);
      ctx.stroke();
    }
    ctx.strokeStyle = bien;
    for (const m of clip.chat ?? []) {
      if (typeof m.t === "number") {
        ctx.beginPath();
        ctx.moveTo(x(m.t), ty + 3);
        ctx.lineTo(x(m.t), ty + 9);
        ctx.stroke();
      }
    }

    // Manijas de entrada y salida
    ctx.fillStyle = vivo;
    for (const t of [inicio, fin]) {
      ctx.fillRect(x(t) - HANDLE / 2, ty - 4, HANDLE, th + 8);
    }

    // Cabezal
    const at = x(posicion);
    ctx.strokeStyle = tinta;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(at, ty - 8);
    ctx.lineTo(at, bottom + 2);
    ctx.stroke();
    ctx.fillStyle = tinta;
    ctx.fillRect(at - 4, 2, 8, 6);

    // Textos abajo
    ctx.fillStyle = suave;
    ctx.font = "11px sans-serif";
    ctx.textBaseline = "top";
    ctx.textAlign = "left";
    ctx.fillText(`Entrada ${reloj(inicio)}`, 2, bottom + 4);
    ctx.textAlign = "center";
    ctx.fillText(`Dura ${reloj(duracionFinal())}`, w / 2, bottom + 4);
    ctx.textAlign = "right";
    ctx.fillText(`Salida ${reloj(fin)}`, w - 2, bottom + 4);
  }

  $effect(() => {
    clip;
    posicion;
    inicio;
    fin;
    cortes;
    zooms;
    velocidades;
    corteDesde;
    efectoDesde;
    ed.onda;
    // Al cambiar de ancho el lienzo se borra
    anchoLinea;
    dibujarLinea();
  });

  function pointerXCanvas(e, el) {
    const r = el.getBoundingClientRect();
    return ((e.clientX - r.left) / Math.max(1, r.width)) * el.width;
  }

  function bajarLinea(e) {
    if (!canvasLinea || !clip) return;
    canvasLinea.setPointerCapture(e.pointerId);
    const x = pointerXCanvas(e, canvasLinea);
    const inX = trackX(inicio, canvasLinea.width);
    const outX = trackX(fin, canvasLinea.width);
    if (Math.abs(x - inX) <= HANDLE_REACH) {
      agarreTrim = "in";
    } else if (Math.abs(x - outX) <= HANDLE_REACH) {
      agarreTrim = "out";
    } else {
      agarreTrim = "head";
      buscar(trackT(x, canvasLinea.width));
    }
  }

  function moverLinea(e) {
    if (!agarreTrim || !canvasLinea) return;
    const t = trackT(pointerXCanvas(e, canvasLinea), canvasLinea.width);
    if (agarreTrim === "head") {
      buscar(t);
    } else if (agarreTrim === "in") {
      const s = Math.max(0, Math.min(t, fin - MIN_TRIM));
      arrastreTrim = [s, fin];
      buscar(s);
    } else if (agarreTrim === "out") {
      const f = Math.max(t, inicio + MIN_TRIM);
      arrastreTrim = [inicio, f];
      buscar(f);
    }
  }

  async function soltarLinea() {
    if (!agarreTrim) return;
    const rango = arrastreTrim;
    agarreTrim = null;
    arrastreTrim = null;
    if (rango) {
      await pedir("guardar_rango", { desde: rango[0], hasta: rango[1] });
    }
  }

  // Selector de zonas (picker.rs + hit_zone / drag_zone / zone_is_valid)
  function hitZone(zonas, activa, pt, frame) {
    const rx = ZONE_REACH / Math.max(1, frame.w);
    const ry = ZONE_REACH / Math.max(1, frame.h);
    const orden = [...zonas].sort((a, b) => (a[0] === activa ? -1 : b[0] === activa ? 1 : 0));
    for (const [k, [x, y, w, h]] of orden) {
      const right = x + w;
      const bottom = y + h;
      if (pt.x < x - rx || pt.x > right + rx || pt.y < y - ry || pt.y > bottom + ry) continue;
      const left = Math.abs(pt.x - x) <= rx;
      const rightEdge = !left && Math.abs(pt.x - right) <= rx;
      const top = Math.abs(pt.y - y) <= ry;
      const bottomEdge = !top && Math.abs(pt.y - bottom) <= ry;
      if (left || rightEdge || top || bottomEdge) {
        return [k, { tipo: "edges", left, right: rightEdge, top, bottom: bottomEdge }];
      }
      return [k, { tipo: "move" }];
    }
    return null;
  }

  function dragZone(grip, from, to, old) {
    const tx = Math.max(0, Math.min(1, to.x));
    const ty = Math.max(0, Math.min(1, to.y));
    const nueva = [Math.min(from.x, tx), Math.min(from.y, ty), Math.abs(tx - from.x), Math.abs(ty - from.y)];
    if (!old || grip.tipo === "new") return nueva;
    const [x, y, w, h] = old;
    if (grip.tipo === "move") {
      return [Math.max(0, Math.min(1 - w, x + tx - from.x)), Math.max(0, Math.min(1 - h, y + ty - from.y)), w, h];
    }
    let [x0, y0, x1, y1] = [x, y, x + w, y + h];
    if (grip.left) x0 = Math.min(tx, x1 - MIN_ZONE);
    if (grip.right) x1 = Math.max(tx, x0 + MIN_ZONE);
    if (grip.top) y0 = Math.min(ty, y1 - MIN_ZONE);
    if (grip.bottom) y1 = Math.max(ty, y0 + MIN_ZONE);
    return [x0, y0, x1 - x0, y1 - y0];
  }

  function dibujarZonas() {
    if (!canvasZonas || !clip) return;
    const ctx = canvasZonas.getContext("2d");
    const cw = canvasZonas.width;
    const ch = canvasZonas.height;
    ctx.fillStyle = "#111";
    ctx.fillRect(0, 0, cw, ch);

    const fuente = cuadroFijo ?? (videoEl?.videoWidth ? videoEl : null);
    if (!fuente) {
      ctx.fillStyle = "#aaa";
      ctx.font = "13px sans-serif";
      ctx.textAlign = "center";
      ctx.fillText("Cargando el cuadro…", cw / 2, ch / 2);
      return;
    }
    const iw = fuente.videoWidth ?? fuente.width;
    const ih = fuente.videoHeight ?? fuente.height;
    const frame = encajar(cw, ch, iw, ih);
    ctx.drawImage(fuente, frame.x, frame.y, frame.w, frame.h);

    const place = (z) => ({ x: frame.x + z[0] * frame.w, y: frame.y + z[1] * frame.h, w: z[2] * frame.w, h: z[3] * frame.h });
    const cam = zonaActual("cam");
    const game = zonaActual("game");
    const crop = zonaActual("crop");
    const outline = tiposActivos.length && !zonaViva ? mainCrop(formatoEfectivo, iw, ih, cam, game, crop) : null;

    if (outline) {
      const out = place([outline[0] / iw, outline[1] / ih, outline[2] / iw, outline[3] / ih]);
      ctx.fillStyle = "rgba(0,0,0,0.58)";
      ctx.fillRect(frame.x, frame.y, frame.w, Math.max(0, out.y - frame.y));
      ctx.fillRect(frame.x, out.y + out.h, frame.w, Math.max(0, frame.y + frame.h - out.y - out.h));
      ctx.fillRect(frame.x, out.y, Math.max(0, out.x - frame.x), out.h);
      ctx.fillRect(out.x + out.w, out.y, Math.max(0, frame.x + frame.w - out.x - out.w), out.h);
      if (cam && tiposActivos.includes("cam")) {
        const cArea = place(cam);
        ctx.save();
        ctx.beginPath();
        ctx.rect(cArea.x, cArea.y, cArea.w, cArea.h);
        ctx.clip();
        ctx.drawImage(fuente, frame.x, frame.y, frame.w, frame.h);
        ctx.restore();
      }
    }

    const cs = getComputedStyle(canvasZonas);
    const vivo = cs.getPropertyValue("--vivo").trim() || "#e5484d";
    const bien = cs.getPropertyValue("--bien").trim() || "#3b82f6";
    const sobreVivo = cs.getPropertyValue("--sobre-vivo").trim() || "#fff";

    const dibujables = tiposActivos.map((k) => [k, zonaActual(k)]).filter(([, z]) => Boolean(z));
    dibujables.sort((a, b) => (a[0] === tipoZona ? 1 : b[0] === tipoZona ? -1 : 0));

    for (const [k, z] of dibujables) {
      const a = place(z);
      const color = k === "game" ? bien : vivo;
      ctx.strokeStyle = color;
      ctx.lineWidth = k === tipoZona ? 3 : 2;
      ctx.strokeRect(a.x, a.y, a.w, a.h);
      const etiqueta = ZONAS.find(([id]) => id === k)?.[2] ?? k;
      ctx.fillStyle = color;
      ctx.fillRect(a.x, a.y, 66, 17);
      ctx.fillStyle = sobreVivo;
      ctx.font = "600 10px sans-serif";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(etiqueta, a.x + 33, a.y + 8.5);
      if (k === tipoZona) {
        ctx.fillStyle = color;
        for (const [px, py] of [[a.x, a.y], [a.x + a.w, a.y], [a.x, a.y + a.h], [a.x + a.w, a.y + a.h]]) {
          ctx.fillRect(px - 4, py - 4, 8, 8);
        }
      }
    }
  }

  $effect(() => {
    clip;
    cuadroFijo;
    formatoGuardado;
    tipoZona;
    zonaViva;
    d?.ajustes?.regions;
    dibujarZonas();
  });

  function puntoEnCuadro(e) {
    const r = canvasZonas.getBoundingClientRect();
    const px = ((e.clientX - r.left) / Math.max(1, r.width)) * canvasZonas.width;
    const py = ((e.clientY - r.top) / Math.max(1, r.height)) * canvasZonas.height;
    const fuente = cuadroFijo ?? videoEl;
    const iw = fuente?.videoWidth ?? fuente?.width ?? 16;
    const ih = fuente?.videoHeight ?? fuente?.height ?? 9;
    const frame = encajar(canvasZonas.width, canvasZonas.height, iw, ih);
    return {
      x: Math.max(0, Math.min(1, (px - frame.x) / Math.max(1, frame.w))),
      y: Math.max(0, Math.min(1, (py - frame.y) / Math.max(1, frame.h))),
      frame,
    };
  }

  function bajarZona(e) {
    if (!tiposActivos.length || !canvasZonas || !(cuadroFijo || videoEl?.videoWidth)) return;
    canvasZonas.setPointerCapture(e.pointerId);
    const p = puntoEnCuadro(e);
    const zonas = tiposActivos.map((k) => [k, zonaActual(k)]).filter(([, z]) => Boolean(z));
    const hit = hitZone(zonas, tipoZona, p, p.frame);
    const k = hit ? hit[0] : tipoZona;
    tipoZona = k;
    const old = zonas.find(([id]) => id === k)?.[1] ?? null;
    arrastreZona = { tipo: k, grip: hit ? hit[1] : { tipo: "new" }, from: { x: p.x, y: p.y }, old };
  }

  function moverZona(e) {
    if (!arrastreZona || !canvasZonas) return;
    const p = puntoEnCuadro(e);
    zonaViva = [arrastreZona.tipo, dragZone(arrastreZona.grip, arrastreZona.from, p, arrastreZona.old)];
  }

  async function soltarZona() {
    if (!arrastreZona) return;
    const drag = arrastreZona;
    const viva = zonaViva;
    arrastreZona = null;
    zonaViva = null;
    if (viva && viva[1][2] >= MIN_ZONE && viva[1][3] >= MIN_ZONE) {
      await pedir("guardar_zona", { tipo: drag.tipo, zona: viva[1] });
    }
  }

  function notaZona(layout) {
    if (layout === "cam_top") return "Arrastrá sobre el cuadro para marcar la cámara (va arriba) y el juego (va abajo, acercado a lo que marques). Lo oscurecido queda afuera del video. Quedan guardadas para los próximos clips del mismo canal.";
    if (layout === "crop") return "Arrastrá sobre el cuadro para marcar lo que querés que se vea: el video se acerca a esa zona. Sin zona, sale el centro. Lo oscurecido queda afuera del video. Queda guardada para los próximos clips del mismo canal.";
    return "Este formato muestra el video entero: no usa zonas.";
  }

  async function agregarNota(e) {
    e?.preventDefault();
    if ((await pedir("agregar_nota", { texto: textoNota, lugar: lugarNota, desde: posicion, duracion: duracionNota })) !== undefined) {
      textoNota = "";
    }
  }

  async function guardarPlantilla(e) {
    e?.preventDefault();
    if ((await pedir("guardar_plantilla", { nombre: nombrePlantilla })) !== undefined) {
      nombrePlantilla = "";
    }
  }

  async function cambiarPalabrasLinea(valor) {
    const nuevoTexto = await pedir("cambiar_palabras_linea", { palabras: valor });
    if (typeof nuevoTexto === "string") subtitulosTexto = nuevoTexto;
  }

  const rutaMusica = $derived(clip?.edit?.music?.file ?? "");
  const nombreMusica = $derived(rutaMusica ? rutaMusica.split(/[\\/]/).pop() : "");
  const volumenMusica = $derived(clip?.edit?.music?.volume ?? 0.25);
  const subtitulosActivos = $derived(clip?.edit?.subs ?? d?.ajustes?.editor?.subs ?? true);
  const subSize = $derived(clip?.edit?.sub_size ?? 100);
  const subPos = $derived(clip?.edit?.sub_pos ?? (esVertical ? 24 : 7));
  const titleSize = $derived(clip?.edit?.title_size ?? 100);
  const titlePosVista = $derived(100 - (clip?.edit?.title_pos ?? 5));
</script>

<svelte:window onkeydown={manejarTecla} />

{#if clip}
  <div class="barra-editor fila">
    <button onclick={cerrar}>Volver a clips</button>
    <select value={clip.id} onchange={(e) => pedir("abrir_clip", { id: e.target.value })}>
      {#each d.clips as c (c.id)}
        <option value={c.id}>{c.nombre}</option>
      {/each}
    </select>
    <div class="fila">
      <button aria-pressed={comoResultado} class="chico" onclick={() => (comoResultado = true)}>Cómo va a salir</button>
      <button aria-pressed={!comoResultado} class="chico" onclick={() => (comoResultado = false)}>Como se grabó</button>
    </div>
    <button class="chico" disabled={!ed.puede_deshacer} onclick={() => pedir("deshacer")}>Deshacer</button>
  </div>

  <div class="dos">
    <section>
      <div class="visor" class:vertical={comoResultado && esVertical}>
        <video
          bind:this={videoEl}
          src={convertFileSrc(clip.archivo)}
          class:oculto={comoResultado}
          playsinline
          onloadeddata={alCargarVideo}
          ontimeupdate={alAvanzarVideo}
          onplay={() => (reproduciendo = true)}
          onpause={() => (reproduciendo = false)}
          onseeked={dibujarVideo}
        ></video>
        {#if comoResultado}
          <canvas bind:this={canvasVideo} width={esVertical ? 360 : 640} height={esVertical ? 640 : 360}></canvas>
        {/if}
      </div>

      <div class="fila controles">
        <button class="chico" onclick={() => mover(-1)}>−1 s</button>
        <button class="principal" onclick={alternarReproducir}>{reproduciendo ? "Pausa" : "Reproducir"}</button>
        <button class="chico" onclick={() => mover(1)}>+1 s</button>
        <button class="chico" onclick={() => marcarBorde(true)}>Entrada</button>
        <button class="chico" onclick={() => marcarBorde(false)}>Salida</button>
        <button class="chico" onclick={verRecorte}>Ver recorte</button>
      </div>

      <canvas
        bind:this={canvasLinea}
        bind:clientWidth={anchoLinea}
        class="linea-tiempo"
        width={anchoLinea}
        height="54"
        onpointerdown={bajarLinea}
        onpointermove={moverLinea}
        onpointerup={soltarLinea}
        onpointercancel={soltarLinea}
      ></canvas>

      <div class="fila controles">
        <button class="chico" onclick={marcarCorte}>{corteDesde !== null ? "…hasta acá" : "Quitar un tramo desde acá"}</button>
        <button class="chico" onclick={() => pedir("quitar_silencios")}>Quitar silencios</button>
        {#if corteDesde !== null || cortes.length > 0}
          <button class="chico" onclick={() => { corteDesde = null; pedir("limpiar_cortes"); }}>Volver a poner lo quitado</button>
        {/if}
      </div>
      {#if ed.nota_clip}
        <p class={ed.nota_clip.bien ? "nota" : "alerta"}>{ed.nota_clip.texto}</p>
      {/if}

      <div class="fila controles">
        <select bind:value={efectoIndice}>
          {#each EFECTOS as [, , nombre], i (i)}<option value={i}>{nombre}</option>{/each}
        </select>
        <button class="chico" onclick={marcarEfecto}>{efectoDesde !== null ? "…hasta acá" : "Efecto desde acá"}</button>
        {#if efectoDesde !== null || zooms.length > 0 || velocidades.length > 0}
          <button class="chico" onclick={() => { efectoDesde = null; pedir("limpiar_efectos"); }}>Quitar efectos</button>
        {/if}
      </div>

      <p class="nota">Arrastrá las manijas para recortar. Arriba se ven los zooms y abajo los cambios de velocidad (la velocidad se aplica al exportar). Teclas: Espacio reproduce, J y L saltan 5 s, K pausa, flechas mueven 1 s (con Mayús, un cuadro), I y O marcan entrada y salida, Inicio y Fin van a ellas, X quita un tramo, Z marca un efecto y Ctrl+Z deshace.</p>
    </section>

    <section class="ficha">
      <h2>Exportar</h2>
      {#if ed.vista_previa}
        <img class="vista-exportar" src={`${convertFileSrc(ed.vista_previa)}?v=${ed.vista_version}`} alt="Vista previa del clip" />
      {:else}
        <p class="nota">Armando la vista previa…</p>
      {/if}
      <div class="fila">
        <button class="chico" onclick={() => pedir("pedir_vista_previa", { en: posicion })}>Actualizar vista previa</button>
      </div>

      <h3>Música de fondo</h3>
      <div class="fila">
        <button class="chico" onclick={() => pedir("elegir_musica")}>{rutaMusica ? "Cambiar música…" : "Música de fondo…"}</button>
        {#if rutaMusica}
          <button class="chico" onclick={() => pedir("quitar_musica")}>Sin música</button>
        {/if}
      </div>
      {#if rutaMusica}
        <p class={ed.musica_existe ? "nota" : "alerta"}>
          {ed.musica_existe ? nombreMusica : `No encuentro ${nombreMusica}`}
        </p>
        <Campo nombre="Volumen">
          <div class="fila">
            <input type="range" min="0" max="1" step="0.01" value={volumenMusica} oninput={(e) => pedir("volumen_musica", { volumen: Number(e.target.value) })} />
            <span>{Math.round(volumenMusica * 100)} %</span>
          </div>
        </Campo>
      {/if}

      <Ajuste tipo="opciones" grupo="editor" clave="quality" nombre="Calidad" opciones={CALIDAD_EXPORTAR} />
      <Ajuste tipo="si" grupo="editor" clave="norm" nombre="Volumen parejo" />
      <Ajuste tipo="si" grupo="editor" clave="fade" nombre="El sonido entra y sale suave" />

      <div class="fila">
        <button class="principal" onclick={() => pedir("exportar", { ids: [clip.id] })}>Exportar</button>
        {#if d.youtube.conectado}
          <button onclick={() => pedir("exportar", { ids: [clip.id], subir: true })}>Subir a YouTube</button>
          {#if clip.exportaciones?.[0]?.file}
            <button onclick={() => pedir("subir_exportado", { id: clip.id })}>Subir lo exportado</button>
          {/if}
        {/if}
        <button onclick={() => pedir("abrir_exportados")}>Abrir carpeta</button>
      </div>

      {#if d.exportacion.progreso !== null}
        <progress value={d.exportacion.progreso} max="1"></progress>
        <button class="chico" onclick={() => pedir("cancelar_exportacion")}>Cancelar</button>
      {/if}
      {#if formatoGuardado === "cam_top" && !zonaActual("cam")}
        <p class="alerta">Marcá la cámara sobre el cuadro: mientras tanto se usa el recorte del centro.</p>
      {/if}
      {#if d.exportacion.estado}
        <p class={d.exportacion.estado.bien ? "nota" : "alerta"}>{d.exportacion.estado.texto}</p>
      {/if}
    </section>
  </div>

  <div class="dos">
    <section>
      <h2>Formato y zonas</h2>
      <Campo nombre="Formato">
        <select value={formatoGuardado} onchange={(e) => pedir("cambiar_formato", { formato: e.target.value })}>
          {#each d.opciones.formatos as [k, n] (k)}<option value={k}>{n}</option>{/each}
        </select>
      </Campo>

      {#if tiposActivos.length > 1}
        <div class="fila">
          <button aria-pressed={tipoZona === "cam"} class="chico" onclick={() => (tipoZona = "cam")}>Marcar cámara</button>
          <button aria-pressed={tipoZona === "game"} class="chico" onclick={() => (tipoZona = "game")}>Marcar juego</button>
        </div>
      {/if}

      <canvas
        bind:this={canvasZonas}
        class="selector-zonas"
        width="480"
        height="270"
        onpointerdown={bajarZona}
        onpointermove={moverZona}
        onpointerup={soltarZona}
        onpointercancel={soltarZona}
      ></canvas>

      {#if tiposActivos.length}
        <div class="fila">
          <button class="chico" onclick={capturarCuadro}>Usar el cuadro actual</button>
          <button class="chico" onclick={() => pedir("guardar_zona", { tipo: tipoZona, zona: null })}>Borrar zona</button>
        </div>
      {/if}
      <p class="nota">{notaZona(formatoGuardado)}</p>

      {#if formatoEfectivo === "crop"}
        <Llave nombre="El recorte sigue la cara" puesta={Boolean(clip.edit?.follow)} cambiar={() => pedir("alternar_seguir_cara")} />
        {#if ed.buscando_cara?.clip === clip.id}
          <p class="nota">Buscando la cara… {Math.round((ed.buscando_cara.progreso ?? 0) * 100)} %</p>
        {:else if clip.edit?.track?.length}
          <button class="chico" onclick={() => pedir("buscar_cara")}>Buscar la cara de nuevo</button>
        {/if}
        {#if ed.nota_cara}
          <p class={ed.nota_cara.bien ? "nota" : "alerta"}>{ed.nota_cara.texto}</p>
        {/if}
        <p class="nota">Mira el clip entero buscando la cara más grande y mueve el recorte despacio para seguirla. Usa todo el alto del video (no la zona marcada).</p>
      {/if}

      <h3>Plantillas</h3>
      {#if plantillas.length}
        <Campo nombre="Plantilla">
          <div class="fila">
            <select bind:value={plantillaIndice}>
              {#each plantillas as p, i (i)}<option value={i}>{p.name || "Plantilla"}</option>{/each}
            </select>
            <button class="chico" onclick={() => pedir("aplicar_plantilla", { indice: plantillaIndice })}>Aplicar</button>
            <button class="chico" onclick={() => { pedir("borrar_plantilla", { indice: plantillaIndice }); plantillaIndice = 0; }}>Borrar</button>
          </div>
        </Campo>
      {/if}
      <form onsubmit={guardarPlantilla}>
        <Campo nombre="Guardar como">
          <div class="fila">
            <input bind:value={nombrePlantilla} placeholder="Nombre, por ej. «Shorts amarillo»" />
            <button class="chico">Guardar</button>
          </div>
        </Campo>
      </form>
      <p class="nota">Una plantilla guarda el formato, el tamaño y la altura de los textos, el estilo de los subtítulos y la música, para usarlos en otros clips con un clic.</p>

      <h2>Textos en pantalla</h2>
      <form onsubmit={agregarNota}>
        <Campo nombre="Texto"><input bind:value={textoNota} placeholder="Ej.: NO PUEDE SER" /></Campo>
        <Campo nombre="Dónde">
          <select bind:value={lugarNota}>
            {#each d.opciones.lugares_nota as [k, n] (k)}<option value={k}>{n}</option>{/each}
          </select>
        </Campo>
        <Campo nombre="Cuánto dura">
          <select bind:value={duracionNota}>
            {#each DURACIONES_NOTA as [v, n] (v)}<option value={v}>{n}</option>{/each}
          </select>
        </Campo>
        <button class="principal">Agregar donde está el video</button>
      </form>

      {#if notas.length}
        <ul class="lista-notas">
          {#each notas as n, i (i)}
            <li class="fila">
              <button class="chico" onclick={() => buscar(n.s)}>Ir</button>
              <span class="espacio">{reloj(n.s)} – {reloj(n.e)}, {n.text}</span>
              <button class="chico" onclick={() => pedir("quitar_nota", { indice: i })}>Quitar</button>
            </li>
          {/each}
        </ul>
      {/if}
      <p class="nota">Aparece desde donde está el video y se quema al exportar.</p>

      {#if (clip.chat ?? []).length}
        <Llave nombre="Mostrar el chat del momento" puesta={Boolean(clip.edit?.chat_overlay)} cambiar={(v) => pedir("editar_clip", { chat_overlay: v })} />
        {#if clip.edit?.chat_overlay}
          <Ajuste tipo="opciones" grupo="editor" clave="chat_place" nombre="Dónde va el chat" opciones={[["bottom", "Abajo"], ["top", "Arriba"]]} />
        {/if}
      {:else}
        <p class="nota">Este clip no tiene chat guardado para mostrar.</p>
      {/if}
    </section>

    <section>
      <h2>Textos y subtítulos</h2>
      <Campo nombre="Título">
        <input data-campo="titulo" bind:value={tituloTexto} placeholder="Título arriba (opcional)" onchange={() => pedir("editar_clip", { title: tituloTexto })} />
      </Campo>
      <Llave nombre="Subtítulos automáticos" puesta={subtitulosActivos} cambiar={(v) => pedir("editar_clip", { subs: v })} />
      <Ajuste tipo="opciones" grupo="editor" clave="style" nombre="Estilo" opciones={d.opciones.estilos} />
      <Ajuste tipo="si" grupo="editor" clave="upper" nombre="En mayúsculas" />
      <Campo nombre="Palabras por línea">
        <select value={String(d.ajustes.editor?.words ?? "4")} onchange={(e) => cambiarPalabrasLinea(e.target.value)}>
          {#each d.opciones.palabras_linea as [k, n] (k)}<option value={k}>{n}</option>{/each}
        </select>
      </Campo>
      <Ajuste tipo="opciones" grupo="editor" clave="color" nombre="Color" opciones={d.opciones.colores.map((c) => [c.clave, c.nombre])} />
      <Ajuste tipo="opciones" grupo="editor" clave="font" nombre="Letra" opciones={d.opciones.letras} />
      <Ajuste tipo="si" grupo="editor" clave="pop" nombre="La palabra que se dice salta" />

      <Campo nombre="Tamaño">
        <div class="fila">
          <input type="range" min="60" max="180" step="1" value={subSize} oninput={(e) => pedir("editar_clip", { sub_size: Number(e.target.value) })} />
          <span>{Math.round(subSize)}</span>
        </div>
      </Campo>
      <Campo nombre="Altura">
        <div class="fila">
          <input type="range" min="2" max="90" step="1" value={subPos} oninput={(e) => pedir("editar_clip", { sub_pos: Number(e.target.value) })} />
          <span>{Math.round(subPos)}</span>
        </div>
      </Campo>
      <Campo nombre="Tamaño del título">
        <div class="fila">
          <input type="range" min="60" max="180" step="1" value={titleSize} oninput={(e) => pedir("editar_clip", { title_size: Number(e.target.value) })} />
          <span>{Math.round(titleSize)}</span>
        </div>
      </Campo>
      <Campo nombre="Altura del título">
        <div class="fila">
          <input type="range" min="10" max="100" step="1" value={titlePosVista} oninput={(e) => pedir("editar_clip", { title_pos: 100 - Number(e.target.value) })} />
          <span>{Math.round(titlePosVista)}</span>
        </div>
      </Campo>
      <button class="chico" onclick={() => pedir("editar_clip", { sub_size: 100, title_size: 100, sub_pos: null, title_pos: null })}>Tamaños y alturas normales</button>

      <Ajuste tipo="opciones" grupo="editor" clave="language" nombre="Idioma" opciones={d.opciones.idiomas} />
      <Ajuste tipo="opciones" grupo="editor" clave="model" nombre="Modelo" opciones={d.opciones.modelos} />

      <div class="fila">
        <button disabled={ed.transcribiendo} onclick={() => pedir("transcribir")}>
          {ed.transcribiendo ? "Transcribiendo…" : "Transcribir"}
        </button>
      </div>
      {#if ed.estado}
        <p class={ed.estado.bien ? "nota" : "alerta"}>{ed.estado.texto}</p>
      {/if}

      <Campo nombre="Texto de los subtítulos" apilado>
        <textarea
          data-campo="subtitulos"
          rows="6"
          bind:value={subtitulosTexto}
          placeholder="Acá aparece lo que se dijo, una línea por subtítulo. Podés corregirlo."
          onchange={() => pedir("guardar_subtitulos", { texto: subtitulosTexto })}
        ></textarea>
      </Campo>
    </section>
  </div>
{:else}
  <p class="vacio">No hay ningún clip abierto.</p>
  <button onclick={cerrar}>Volver a clips</button>
{/if}

<style>
  .barra-editor { margin-bottom: 12px; flex-wrap: wrap; gap: 10px; align-items: center; }
  .visor { background: #111; display: flex; justify-content: center; align-items: center; border-radius: 6px; overflow: hidden; margin-bottom: 8px; }
  .visor video, .visor canvas { max-width: 100%; max-height: 360px; display: block; }
  .visor.vertical canvas { max-height: 420px; }
  .oculto { display: none; }
  .controles { flex-wrap: wrap; gap: 6px; margin-bottom: 8px; }
  .linea-tiempo { width: 100%; height: 54px; display: block; cursor: pointer; touch-action: none; margin-bottom: 8px; }
  .selector-zonas { width: 100%; aspect-ratio: 16 / 9; display: block; cursor: crosshair; touch-action: none; background: #111; margin: 8px 0; }
  .vista-exportar { max-width: 240px; max-height: 340px; display: block; border: 1px solid var(--linea); margin-bottom: 8px; }
  .lista-notas { list-style: none; padding: 0; margin: 8px 0; display: flex; flex-direction: column; gap: 6px; }
  .espacio { flex: 1; }
  progress { width: 100%; height: 8px; margin-top: 8px; }
</style>

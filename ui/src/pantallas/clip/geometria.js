/** Medidas del editor: las mismas cuentas que hace el motor al exportar. */
const HANDLE_REACH = 7;
export const MIN_ZONE = 0.03;

// Geometría compartida con hub::clip_edit / clip_sources
export function par(v) {
  const r = Math.round(v);
  return r - (r % 2);
}
export function rectPx(z, w, h) {
  const x = Math.max(0, Math.min(1, z[0]));
  const y = Math.max(0, Math.min(1, z[1]));
  const rw = Math.max(0.02, Math.min(1 - x, z[2]));
  const rh = Math.max(0.02, Math.min(1 - y, z[3]));
  return [par(x * w), par(y * h), Math.max(2, par(rw * w)), Math.max(2, par(rh * h))];
}
export function camHeight(cam, w, h) {
  const [, , cw, ch] = rectPx(cam, w, h);
  return par(Math.max(1920 * 0.25, Math.min(1920 * 0.5, (1080 * ch) / Math.max(1, cw))));
}
export function fitCrop(zone, w, h, aspect) {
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
export function mainCrop(layout, w, h, cam, game, crop) {
  if (layout === "cam_top" && cam) {
    return fitCrop(game, w, h, 1080 / (1920 - camHeight(cam, w, h)));
  }
  if (layout === "crop" || layout === "cam_top") {
    return fitCrop(crop ?? game, w, h, 1080 / 1920);
  }
  return null;
}
export function trackAt(track, t) {
  if (!track?.length) return null;
  if (t <= track[0][0]) return track[0][1];
  for (let i = 0; i < track.length - 1; i++) {
    const [t0, x0] = track[i];
    const [t1, x1] = track[i + 1];
    if (t < t1) return t1 - t0 < 1e-6 ? x1 : x0 + ((x1 - x0) * (t - t0)) / (t1 - t0);
  }
  return track[track.length - 1][1];
}
export function encajar(cw, ch, w, h) {
  const escala = Math.min(cw / Math.max(1, w), ch / Math.max(1, h));
  const dw = w * escala;
  const dh = h * escala;
  return { x: (cw - dw) / 2, y: (ch - dh) / 2, w: dw, h: dh };
}

// Selector de zonas (picker.rs + hit_zone / drag_zone / zone_is_valid)
export function hitZone(zonas, activa, pt, frame) {
  const rx = HANDLE_REACH / Math.max(1, frame.w);
  const ry = HANDLE_REACH / Math.max(1, frame.h);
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

export function dragZone(grip, from, to, old) {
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

export function reloj(t) {
  const n = Math.max(0, t ?? 0);
  return `${Math.floor(n / 60)}:${(n % 60).toFixed(1).padStart(4, "0")}`;
}

/** Lo que suma la placa del cierre. */
export const duracionPlaca = (marca) => (marca?.outro && (marca.outro_title || marca.outro_lines?.length) ? marca.outro_seconds ?? 2.5 : 0);

/** Cuánto dura lo que queda entre `inicio` y `fin`, sin los cortes y con las velocidades. */
export function duracionFinal(inicio, fin, cortes, velocidades) {
  const bordes = [inicio, fin, ...cortes.flat(), ...velocidades.flatMap((v) => [v.s, v.e])].filter((t) => t >= inicio && t <= fin).sort((a, b) => a - b);
  let total = 0;
  for (let i = 1; i < bordes.length; i++) {
    const medio = (bordes[i - 1] + bordes[i]) / 2;
    if (cortes.some(([a, b]) => a <= medio && medio < b)) continue;
    total += (bordes[i] - bordes[i - 1]) / (velocidades.find((v) => v.s <= medio && medio < v.e)?.v ?? 1);
  }
  return total;
}

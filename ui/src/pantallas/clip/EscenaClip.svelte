<script>
  /**
   * El clip como va a salir: el video en su formato y, encima, los textos y el logo,
   * que se arrastran para moverlos y se agrandan desde la esquina.
   */
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { pantalla, pedir } from "../../estado.svelte.js";
  import { camHeight, encajar, fitCrop, mainCrop, rectPx, trackAt } from "./geometria.js";

  let { clip, video, posicion, formato, zona, zonaViva, zonaSegura, placa, elegido = $bindable(null) } = $props();

  // Lo que tapan los botones y la descripción de cada app: [arriba, abajo, izquierda, derecha]. Son aproximados.
  const TAPADO = { tiktok: [0.07, 0.2, 0.04, 0.13], shorts: [0.08, 0.2, 0.04, 0.15], reels: [0.13, 0.22, 0.04, 0.12] };

  // Lo que se agrega «acá» se guarda redondeado: sin este margen no se vería hasta el cuadro siguiente
  const ya = $derived(posicion + 0.01);
  const ajustes = $derived(pantalla.datos.ajustes);
  const opciones = $derived(ajustes.editor ?? {});
  const marca = $derived(ajustes.brand ?? {});
  const edit = $derived(clip.edit ?? {});

  let ancho = $state(300);
  let alto = $state(300);
  let lienzo = $state(null);
  let vivo = $state(null); // lo que se está arrastrando: { que, x, y, size }
  let agarre = null;

  const salida = $derived(formato === "original" ? [video?.videoWidth || 1920, video?.videoHeight || 1080] : [1080, 1920]);
  const area = $derived(encajar(ancho, alto, salida[0], salida[1]));
  const escala = $derived(area.h / salida[1]);
  const vertical = $derived(salida[1] > salida[0]);

  // Tamaños como los calcula el motor. La letra de ASS mide el renglón entero, la de CSS no.
  const base = $derived(Math.min(...salida) * (vertical ? 0.072 : 0.062));
  const letra = $derived(opciones.font || "Arial Black");
  const relleno = $derived.by(() => {
    const ctx = document.createElement("canvas").getContext("2d");
    ctx.font = `100px "${letra}"`;
    const m = ctx.measureText("A");
    return 100 / Math.max(1, m.fontBoundingBoxAscent + m.fontBoundingBoxDescent);
  });
  const px = (tamano) => tamano * relleno * escala;

  const sub = $derived.by(() => {
    const v = vivo?.que === "sub" ? vivo : null;
    return { x: v?.x ?? edit.sub_x ?? 50, y: v?.y ?? edit.sub_pos ?? (vertical ? 24 : 7), size: v?.size ?? edit.sub_size ?? 100 };
  });
  const titulo = $derived.by(() => {
    const v = vivo?.que === "titulo" ? vivo : null;
    return { x: v?.x ?? edit.title_x ?? 50, y: v?.y ?? edit.title_pos ?? 5, size: v?.size ?? edit.title_size ?? 100 };
  });
  const logo = $derived.by(() => {
    const v = vivo?.que === "logo" ? vivo : null;
    return { x: v?.x ?? (marca.logo_x ?? 0.86) * 100, y: v?.y ?? (marca.logo_y ?? 0.07) * 100, size: v?.size ?? (marca.logo_size ?? 0.18) * 100 };
  });
  const hayLogo = $derived(Boolean(marca.logo) && marca.logo_on !== false);
  const subBase = $derived(base * sub.size / 100);
  const titBase = $derived(base * 0.85 * titulo.size / 100);
  const borde = $derived(Math.max(3, subBase / 14) * escala);
  const caja = $derived(Math.max(10, titBase / 4) * escala);

  const notas = $derived(
    (edit.notes ?? [])
      .map((n, i) => {
        const v = vivo?.que === `nota-${i}` ? vivo : null;
        const x = v?.x ?? (n.x == null ? 50 : n.x * 100);
        const size = v?.size ?? n.size ?? 100;
        if (v || n.y != null) return { i, n, x, y: v?.y ?? n.y * 100, size, ancla: "-50%" };
        if (n.place === "middle") return { i, n, x, y: 50, size, ancla: "-50%" };
        if (n.place === "bottom") return { i, n, x, y: 100 - sub.y - (subBase * 200) / salida[1], size, ancla: "-100%" };
        return { i, n, x, y: titulo.y + (edit.title?.trim() ? (titBase * 200) / salida[1] : 0), size, ancla: "0" };
      })
      .filter(({ n, i }) => (ya >= n.s && ya < n.e) || elegido === `nota-${i}`),
  );

  const color = $derived(`rgb(${(pantalla.datos.opciones.colores.find((c) => c.clave === opciones.color)?.rgb ?? [255, 225, 0]).join(" ")})`);
  const estilo = $derived(opciones.style ?? "karaoke");
  const conSubs = $derived(edit.subs ?? opciones.subs ?? true);
  const linea = $derived(conSubs ? (pantalla.datos.editor.lineas ?? []).find((l) => ya >= l.s && ya < l.e) : null);
  const dicha = $derived(linea ? linea.palabras.findLastIndex((p) => ya >= p.s) : -1);
  // Como el motor: queda la primera letra
  const tapar = (w) => w.replace(/[\p{L}\p{N}]/gu, (c, i) => (w.slice(0, i).match(/[\p{L}\p{N}]/u) ? "*" : c));
  const texto = (t) => (opciones.upper ? t.toUpperCase() : t);

  function dibujar() {
    if (!lienzo || !video?.videoWidth) return;
    const ctx = lienzo.getContext("2d");
    const [cw, ch] = [lienzo.width, lienzo.height];
    const [vw, vh] = [video.videoWidth, video.videoHeight];
    const [cam, game] = [zona("cam"), zona("game")];
    let crop = zona("crop");
    if (formato === "crop" && edit.follow && edit.track?.length) {
      const cara = trackAt(edit.track, posicion);
      const w = Math.min(1, (vh * 9) / 16 / vw);
      if (cara !== null) crop = [Math.max(0, Math.min(1 - w, cara - w / 2)), 0, w, 1];
    }
    const zoom = (edit.zooms ?? []).find((z) => z.s <= ya && ya < z.e)?.v ?? 1;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.fillStyle = "#000";
    ctx.fillRect(0, 0, cw, ch);
    const esc = (cw / salida[0]) * zoom;
    ctx.setTransform(esc, 0, 0, esc, (-cw * (zoom - 1)) / 2, (-ch * (zoom - 1)) / 2);
    if (formato === "cam_top" && cam) {
      const top = camHeight(cam, vw, vh);
      const [cx, cy, w, h] = rectPx(cam, vw, vh);
      const asp = 1080 / top;
      const src = w / h > asp ? [cx + (w - h * asp) / 2, cy, h * asp, h] : [cx, cy + (h - w / asp) / 2, w, w / asp];
      ctx.drawImage(video, ...src, 0, 0, 1080, top);
      ctx.drawImage(video, ...mainCrop(formato, vw, vh, cam, game, null), 0, top, 1080, 1920 - top);
    } else if (formato === "blur") {
      ctx.filter = "blur(14px)";
      ctx.drawImage(video, ...fitCrop(null, vw, vh, 1080 / 1920), 0, 0, 1080, 1920);
      ctx.filter = "none";
      const h = (1080 * vh) / vw;
      ctx.drawImage(video, 0, 0, vw, vh, 0, (1920 - h) / 2, 1080, h);
    } else if (formato === "crop") {
      ctx.drawImage(video, ...mainCrop(formato, vw, vh, null, game, crop), 0, 0, 1080, 1920);
    } else {
      ctx.drawImage(video, 0, 0, vw, vh, 0, 0, ...salida);
    }
  }

  $effect(() => {
    [posicion, formato, zonaViva, clip.edit, area.w, area.h, ajustes.regions];
    dibujar();
  });
  $effect(() => {
    if (!video) return;
    const eventos = ["seeked", "loadeddata"];
    eventos.forEach((e) => video.addEventListener(e, dibujar));
    return () => eventos.forEach((e) => video.removeEventListener(e, dibujar));
  });

  const donde = (que) => (que === "sub" ? sub : que === "titulo" ? titulo : que === "logo" ? logo : notas.find((n) => `nota-${n.i}` === que));

  function bajar(e, que, agrandar = false) {
    e.stopPropagation();
    elegido = que;
    const d = donde(que);
    const caja = e.currentTarget.closest(".pieza").getBoundingClientRect();
    agarre = { que, agrandar, x: e.clientX, y: e.clientY, de: { x: d.x, y: d.y, size: d.size }, ancho: caja.width, alto: caja.height };
    // Una nota sin lugar propio se agarra por el centro
    if (que.startsWith("nota")) {
      const e0 = lienzo.getBoundingClientRect();
      agarre.de.y = ((caja.top + caja.height / 2 - e0.top) / e0.height) * 100;
    }
    e.currentTarget.setPointerCapture(e.pointerId);
  }

  function correr(que, de, dx, dy) {
    const tope = (v, a, b) => Math.max(a, Math.min(b, v));
    let x = tope(de.x + dx, 0, 100);
    if (Math.abs(x - 50) < 1.6) x = 50;
    const y = que === "sub" ? tope(de.y - dy, 0, 95) : tope(de.y + dy, 0, que === "titulo" ? 95 : 100);
    return { que, x, y, size: de.size };
  }

  function mover(e) {
    if (!agarre) return;
    const [dx, dy] = [e.clientX - agarre.x, e.clientY - agarre.y];
    if (agarre.agrandar) {
      const factor = Math.max(0.2, 1 + Math.max((2 * dx) / agarre.ancho, (2 * dy) / agarre.alto));
      const [min, max] = agarre.que === "logo" ? [4, 80] : [40, 250];
      vivo = { que: agarre.que, ...agarre.de, size: Math.max(min, Math.min(max, agarre.de.size * factor)) };
    } else if (vivo || Math.hypot(dx, dy) > 3) {
      vivo = correr(agarre.que, agarre.de, (dx / area.w) * 100, (dy / area.h) * 100);
    }
  }

  async function guardar(v) {
    const r = (n) => Math.round(n * 10) / 10;
    // El centro se guarda como «sin mover»
    const x = v.x === 50 ? null : r(v.x);
    if (v.que === "sub") await pedir("editar_clip", { sub_x: x, sub_pos: r(v.y), sub_size: r(v.size) });
    else if (v.que === "titulo") await pedir("editar_clip", { title_x: x, title_pos: r(v.y), title_size: r(v.size) });
    else if (v.que === "logo") {
      for (const [clave, valor] of [["logo_x", v.x], ["logo_y", v.y], ["logo_size", v.size]]) await pedir("ajuste", { grupo: "brand", clave, valor: r(valor) / 100 });
    } else await pedir("editar_nota", { indice: Number(v.que.slice(5)), x: r(v.x) / 100, y: r(v.y) / 100, size: r(v.size) });
  }

  async function soltar() {
    const v = vivo;
    agarre = null;
    if (!v) return;
    await guardar(v);
    // El dato nuevo llega un instante después: soltarlo antes lo haría saltar
    setTimeout(() => { if (vivo === v) vivo = null; }, 180);
  }

  function tecla(e, que) {
    const paso = e.shiftKey ? 5 : 1;
    const dir = { ArrowLeft: [-paso, 0], ArrowRight: [paso, 0], ArrowUp: [0, -paso], ArrowDown: [0, paso] }[e.key];
    const crecer = { "+": 1.08, "-": 1 / 1.08 }[e.key];
    if (!dir && !crecer) return;
    e.preventDefault();
    e.stopPropagation();
    const d = donde(que);
    let y = d.y;
    if (que.startsWith("nota")) {
      const [a, b] = [e.currentTarget.getBoundingClientRect(), lienzo.getBoundingClientRect()];
      y = ((a.top + a.height / 2 - b.top) / b.height) * 100;
    }
    const de = { x: d.x, y, size: d.size };
    guardar(dir ? correr(que, de, ...dir) : { que, ...de, size: d.size * crecer });
  }
</script>

{#snippet pieza(que, nombre, estiloCss, cuerpo)}
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div class="pieza" class:elegido={elegido === que} role="group" aria-label="{nombre}. Flechas para mover, más y menos para el tamaño" tabindex="0" style={estiloCss}
    onpointerdown={(e) => bajar(e, que)} onpointermove={mover} onpointerup={soltar} onpointercancel={soltar} onfocus={() => (elegido = que)} onkeydown={(e) => tecla(e, que)}>
    {@render cuerpo()}
    {#if elegido === que}
      <span class="esquina" title="Agrandar o achicar" role="presentation" onpointerdown={(e) => bajar(e, que, true)} onpointermove={mover} onpointerup={soltar} onpointercancel={soltar}></span>
    {/if}
  </div>
{/snippet}

<div class="marco" bind:clientWidth={ancho} bind:clientHeight={alto} role="presentation" onpointerdown={() => (elegido = null)}>
  <div class="escena" style:width="{area.w}px" style:height="{area.h}px" style:font-family="'{letra}', sans-serif">
    <canvas bind:this={lienzo} width={Math.round(area.w * devicePixelRatio)} height={Math.round(area.h * devicePixelRatio)}></canvas>

    {#if vertical && TAPADO[zonaSegura]}
      {@const [ar, ab, iz, de] = TAPADO[zonaSegura]}
      <div class="tapado" style="inset:0 0 auto 0;height:{ar * 100}%"></div>
      <div class="tapado" style="inset:auto 0 0 0;height:{ab * 100}%"></div>
      <div class="tapado" style="inset:{ar * 100}% auto {ab * 100}% 0;width:{iz * 100}%"></div>
      <div class="tapado" style="inset:{ar * 100}% 0 {ab * 100}% auto;width:{de * 100}%"></div>
    {/if}

    {#if placa}
      <div class="placa">
        {#each [marca.outro_title, ...(marca.outro_lines ?? [])].filter((r) => r?.trim()) as fila, i (i)}
          {@const t = base * (i ? 0.82 : 1.35)}
          <span style:font-size="{px(t)}px" style:line-height="{t * 1.5 * escala}px">{fila}</span>
        {/each}
      </div>
    {:else}
    {#if hayLogo}
      {@render pieza("logo", "Logo", `left:${logo.x}%;top:${logo.y}%;width:${logo.size}%;translate:-50% -50%;opacity:${marca.logo_opacity ?? 0.9}`, cuerpoLogo)}
    {/if}
    {#if edit.title?.trim()}
      {@render pieza("titulo", "Título", `left:${titulo.x}%;top:calc(${titulo.y}% - ${caja}px);translate:-50% 0;font-size:${px(titBase)}px;padding:${caja}px`, cuerpoTitulo)}
    {/if}
    {#each notas as { i, n, x, y, size, ancla } (i)}
      {#snippet cuerpoNota()}<span class="fondo">{texto(n.text)}</span>{/snippet}
      {@render pieza(`nota-${i}`, `Texto «${n.text}»`, `left:${x}%;top:${y}%;translate:-50% ${ancla};font-size:${px((titBase * size) / 100)}px;padding:${caja}px`, cuerpoNota)}
    {/each}
    {#if linea || (elegido === "sub" && vivo)}
      {@render pieza("sub", "Subtítulos", `left:${sub.x}%;bottom:${sub.y}%;translate:-50% 0;font-size:${px(subBase)}px;--borde:${borde}px;--color:${color}`, cuerpoSub)}
    {/if}
    {#if vivo?.x === 50 && !agarre?.agrandar}<i class="guia"></i>{/if}

    {/if}
  </div>
</div>

{#snippet cuerpoLogo()}<img src={convertFileSrc(marca.logo)} alt="" draggable="false" />{/snippet}
{#snippet cuerpoTitulo()}<span class="fondo">{edit.title.trim()}</span>{/snippet}
{#snippet cuerpoSub()}
  <span class="sub {estilo}">
    {#each linea?.palabras ?? [] as p, i (p.i)}{i ? " " : ""}<b class:ya={estilo === "fill" ? i <= dicha : i === dicha} class:salta={opciones.pop && i === dicha}>{texto(p.pitido ? tapar(p.w) : p.w)}</b>{:else}Subtítulos{/each}
  </span>
{/snippet}

<style>
  .marco { position: relative; display: grid; place-content: center; width: 100%; height: 100%; min-height: 0; overflow: hidden; background: #111; }
  .escena { position: relative; overflow: hidden; user-select: none; }
  canvas { display: block; width: 100%; height: 100%; }
  .tapado { position: absolute; background: repeating-linear-gradient(45deg, #0009 0 6px, #0006 6px 12px); pointer-events: none; }
  .pieza { position: absolute; max-width: 96%; width: max-content; color: #fff; line-height: 1.25; text-align: center; cursor: move; touch-action: none; }
  .pieza:hover { outline: 1px dashed #fffc; }
  .pieza.elegido { outline: 2px solid var(--vivo); outline-offset: 2px; }
  .pieza img { display: block; width: 100%; pointer-events: none; }
  .fondo { display: block; font-weight: 700; }
  .pieza:has(.fondo) { background: #0000; }
  .fondo::before { content: ""; position: absolute; inset: 0; z-index: -1; background: #000; }
  .pieza:has(.fondo) { isolation: isolate; }
  .esquina { position: absolute; right: -8px; bottom: -8px; width: 14px; height: 14px; background: var(--vivo); border: 2px solid #fff; cursor: nwse-resize; touch-action: none; }
  .sub { display: block; white-space: nowrap; }
  .sub b { font-weight: 700; display: inline-block; white-space: pre; paint-order: stroke fill; -webkit-text-stroke: calc(var(--borde) * 2) #000; }
  .sub b.ya { color: var(--color); }
  .sub.classic b.ya, .sub.shadow b.ya, .sub.box b.ya { color: #fff; }
  .sub.marker b.ya { color: #141414; -webkit-text-stroke: calc(var(--borde) * 4) var(--color); position: relative; z-index: -1; }
  .sub.marker { isolation: isolate; }
  .sub.shadow { filter: drop-shadow(calc(var(--borde) * 1.2) calc(var(--borde) * 1.2) 0 #000a); }
  .sub.box { padding: 0 .3em; background: #0009; }
  .sub.box b { -webkit-text-stroke: 0; }
  .sub b.salta { scale: 1.18; }
  .guia { position: absolute; inset: 0 auto 0 50%; border-left: 1px dashed var(--vivo); pointer-events: none; }
  .placa { position: absolute; inset: 0; display: grid; place-content: center; justify-items: center; background: #000000d1; color: #fff; font-weight: 700; }
</style>

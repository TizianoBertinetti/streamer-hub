<script>
  /**
   * La línea de tiempo: el video con su onda y una pista por cada cosa que se agregó.
   * Los bloques se corren arrastrándolos, se estiran de los bordes y se borran con Suprimir.
   */
  import { tick } from "svelte";
  import { pantalla, pedir, tema } from "../../estado.svelte.js";
  import { reloj } from "./geometria.js";

  let { clip, posicion, inicio, fin, rango = $bindable(), buscar, elegido = $bindable(null), marca = null, acciones } = $props();

  const MIN = 0.2;
  const VALORES = {
    zooms: [[1.15, "suave"], [1.35, "medio"], [1.6, "fuerte"]],
    speeds: [[0.5, "×0,5"], [0.75, "×0,75"], [1.5, "×1,5"], [2, "×2"]],
    sounds: [[0.3, "bajo"], [0.8, "normal"], [1.2, "fuerte"]],
    music: [[0.12, "bajita"], [0.25, "normal"], [0.45, "fuerte"]],
  };
  const NOMBRES = { cuts: "Tramo quitado", zooms: "Zoom", speeds: "Velocidad", notes: "Texto", sounds: "Sonido", music: "Música", subs: "Subtítulo" };

  const ed = $derived(pantalla.datos.editor);
  const edit = $derived(clip.edit ?? {});
  const duracion = $derived(Math.max(0.1, clip.duracion));

  let caja = $state(null);
  let ancho = $state(600);
  let zoom = $state(1);
  let lienzo = $state(null);
  let vivo = $state(null); // { lista, i, s, e }
  let agarre = null;

  // El navegador no dibuja lienzos enormes: ahí para el acercamiento
  const tope = $derived(Math.max(1, Math.min(12000 / ancho, (duracion * 120) / ancho)));
  const largo = $derived(ancho * Math.min(zoom, tope));
  const x = (t) => (t / duracion) * largo;

  const nombreArchivo = (ruta) => String(ruta ?? "").split(/[\\/]/).pop();
  const valorDe = (lista, v) => VALORES[lista].reduce((a, b) => (Math.abs(b[0] - v) < Math.abs(a[0] - v) ? b : a))[1];
  const bloque = (lista, i, s, e, texto) => (vivo?.lista === lista && vivo.i === i ? { ...vivo, texto } : { lista, i, s, e, texto });

  const cortes = $derived((edit.cuts ?? []).map(([s, e], i) => bloque("cuts", i, s, e, "")));
  const pistas = $derived(
    [
      ["Subtítulos", (ed.lineas ?? []).map((l, i) => bloque("subs", i, l.s, l.e, l.palabras.map((p) => p.w).join(" ")))],
      ["Textos", (edit.notes ?? []).map((n, i) => bloque("notes", i, n.s, n.e, n.text))],
      ["Efectos", [
        ...(edit.zooms ?? []).map((z, i) => bloque("zooms", i, z.s, z.e, `Zoom ${valorDe("zooms", z.v)}`)),
        ...(edit.speeds ?? []).map((v, i) => bloque("speeds", i, v.s, v.e, valorDe("speeds", v.v))),
      ]],
      ["Sonido", [
        ...(edit.music?.file ? [bloque("music", 0, edit.music.s ?? inicio, edit.music.e ?? fin, nombreArchivo(edit.music.file))] : []),
        ...(edit.sounds ?? []).map((s, i) => bloque("sounds", i, s.s, s.s + Math.max(0.15, s.d ?? 0.4), s.name || nombreArchivo(s.file))),
      ]],
    ].filter(([, b]) => b.length),
  );
  const activo = $derived(elegido && [...cortes, ...pistas.flatMap(([, b]) => b)].find((b) => b.lista === elegido.lista && b.i === elegido.i));
  const valorActivo = $derived.by(() => {
    if (!activo) return null;
    const { lista, i } = activo;
    if (lista === "music") return edit.music.volume ?? 0.25;
    if (lista === "sounds") return edit.sounds[i].volume ?? 0.8;
    return edit[lista]?.[i]?.v ?? null;
  });

  // Dos cosas pisadas en la misma pista van en renglones distintos
  function renglones(bloques) {
    const libres = [];
    return bloques.map((b) => {
      let r = libres.findIndex((hasta) => hasta <= b.s + 0.001);
      if (r < 0) r = libres.length;
      libres[r] = b.e;
      return r;
    });
  }

  const marcas = $derived.by(() => {
    const paso = [0.5, 1, 2, 5, 10, 15, 30, 60].find((p) => x(p) >= 52) ?? 60;
    return Array.from({ length: Math.floor(duracion / paso) + 1 }, (_, i) => i * paso);
  });

  $effect(() => {
    [tema.oscuro, largo]; // al cambiar de ancho el lienzo se borra
    if (!lienzo) return;
    const ctx = lienzo.getContext("2d");
    const [w, h] = [lienzo.width, lienzo.height];
    ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = getComputedStyle(lienzo).color;
    const onda = ed.onda ?? [];
    const grosor = Math.max(1, (w / Math.max(1, onda.length)) * 0.8);
    for (const [t, db] of onda) {
      const alto = Math.max(1, Math.max(0, Math.min(1, (db + 50) / 45)) * (h - 4));
      ctx.fillRect((t / duracion) * w, (h - alto) / 2, grosor, alto);
    }
  });

  // Al reproducir, la vista sigue al cabezal
  $effect(() => {
    if (!caja || agarre || largo <= ancho) return;
    const p = x(posicion);
    if (p < caja.scrollLeft || p > caja.scrollLeft + ancho - 30) caja.scrollLeft = p - ancho * 0.2;
  });

  async function acercar(factor, en = null) {
    const punto = en ?? x(posicion) - caja.scrollLeft;
    const t = ((caja.scrollLeft + punto) / largo) * duracion;
    zoom = Math.max(1, Math.min(tope, Math.min(zoom, tope) * factor));
    await tick();
    caja.scrollLeft = x(t) - punto;
  }

  function rueda(e) {
    if (!e.ctrlKey) {
      if (e.deltaY && !e.shiftKey && largo > ancho && caja.scrollHeight <= caja.clientHeight) caja.scrollLeft += e.deltaY;
      return;
    }
    e.preventDefault();
    acercar(e.deltaY < 0 ? 1.25 : 0.8, e.clientX - caja.getBoundingClientRect().left);
  }

  const tiempo = (e) => Math.max(0, Math.min(duracion, ((e.clientX - caja.getBoundingClientRect().left + caja.scrollLeft) / largo) * duracion));

  function bajar(e, tipo, b = null) {
    if (e.button) return;
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    agarre = { tipo, b, t: tiempo(e), de: b && { s: b.s, e: b.e } };
    if (b) elegido = { lista: b.lista, i: b.i };
    else if (tipo === "cabezal") {
      elegido = null;
      buscar(tiempo(e));
    }
  }

  // Los bordes se pegan al cabezal y al recorte
  function pegar(t) {
    const cerca = [posicion, inicio, fin].find((p) => Math.abs(x(p) - x(t)) < 6);
    return cerca ?? t;
  }

  function mover(e) {
    if (!agarre) return;
    const t = tiempo(e);
    const { tipo, b, de } = agarre;
    if (tipo === "cabezal") buscar(t);
    else if (tipo === "in") {
      rango = [Math.max(0, Math.min(t, fin - 1)), fin];
      buscar(rango[0]);
    } else if (tipo === "out") {
      rango = [inicio, Math.max(t, inicio + 1)];
      buscar(rango[1]);
    } else {
      const d = t - agarre.t;
      if (!vivo && Math.abs(x(d)) < 3) return;
      let [s, f] = [de.s, de.e];
      if (tipo === "izq") s = Math.max(0, Math.min(pegar(de.s + d), de.e - MIN));
      else if (tipo === "der") f = Math.min(duracion, Math.max(pegar(de.e + d), de.s + MIN));
      else {
        s = Math.max(0, Math.min(duracion - (de.e - de.s), pegar(de.s + d)));
        f = s + de.e - de.s;
      }
      vivo = { lista: b.lista, i: b.i, s, e: f };
    }
  }

  async function soltar() {
    const { tipo, b } = agarre ?? {};
    const v = vivo;
    agarre = null;
    if (tipo === "in" || tipo === "out") {
      if (rango) await pedir("guardar_rango", { desde: rango[0], hasta: rango[1] });
      setTimeout(() => (rango = null), 180);
      return;
    }
    if (!b) return;
    if (!v) return buscar(b.s);
    if (b.lista === "subs") await correrLinea(b.i, v.s - ed.lineas[b.i].s);
    else await pedir("mover_bloque", { lista: b.lista, indice: b.i, desde: v.s, hasta: v.e });
    setTimeout(() => { if (vivo === v) vivo = null; }, 180);
  }

  const correrLinea = (i, segundos) => {
    const p = ed.lineas[i].palabras;
    return pedir("editar_palabras", { que: "correr", i: p[0].i, hasta: p.at(-1).i, segundos });
  };

  export async function quitar() {
    if (!activo) return false;
    const { lista, i } = activo;
    if (lista === "subs") {
      const p = ed.lineas[i].palabras;
      await pedir("editar_palabras", { que: "quitar", i: p[0].i, hasta: p.at(-1).i });
    } else await pedir("quitar_bloque", { lista, indice: i });
    elegido = null;
    return true;
  }

  function cambiarValor(valor) {
    const { lista, i, s, e } = activo;
    if (lista === "music") pedir("volumen_musica", { volumen: valor });
    else pedir("mover_bloque", { lista, indice: i, desde: s, hasta: e, valor });
  }

  function tecla(e, b) {
    const paso = { ArrowLeft: -0.1, ArrowRight: 0.1 }[e.key];
    if (!paso) return;
    e.preventDefault();
    e.stopPropagation();
    const d = e.shiftKey ? paso * 5 : paso;
    if (b.lista === "subs") correrLinea(b.i, d);
    else pedir("mover_bloque", { lista: b.lista, indice: b.i, desde: Math.max(0, b.s + d), hasta: b.e + d });
  }
</script>

{#snippet pieza(b, arriba)}
  <button class="bloque {b.lista}" class:elegido={activo === b} style="left:{x(b.s)}px;width:{Math.max(4, x(b.e - b.s))}px;top:{arriba}px" title="{NOMBRES[b.lista]}, de {reloj(b.s)} a {reloj(b.e)}{b.texto ? `: ${b.texto}` : ''}"
    onpointerdown={(e) => bajar(e, "bloque", b)} onpointermove={mover} onpointerup={soltar} onpointercancel={soltar} onfocus={() => (elegido = { lista: b.lista, i: b.i })} onkeydown={(e) => tecla(e, b)}>
    {#if x(b.e - b.s) > 36}<span>{b.lista === "cuts" ? "Quitado" : b.texto}</span>{/if}
    {#if !["subs", "sounds"].includes(b.lista)}
      <i class="izq" role="presentation" onpointerdown={(e) => bajar(e, "izq", b)}></i><i class="der" role="presentation" onpointerdown={(e) => bajar(e, "der", b)}></i>
    {/if}
  </button>
{/snippet}

<div class="linea">
  <div class="cabeza">
    <div class="datos">
      {#if activo}
        <b>{NOMBRES[activo.lista]}</b>
        <span>{reloj(activo.s)} a {reloj(activo.e)}</span>
        {#if VALORES[activo.lista] && valorActivo !== null}
          {#each VALORES[activo.lista] as [v, n] (v)}<button class="chico" aria-pressed={valorDe(activo.lista, valorActivo) === n} onclick={() => cambiarValor(v)}>{n}</button>{/each}
        {/if}
        <button class="chico peligro" title="Suprimir" onclick={quitar}>{activo.lista === "cuts" ? "Volver a poner" : "Quitar"}</button>
        <button class="chico" title="Escape" onclick={() => (elegido = null)}>Listo</button>
      {:else}
        {@render acciones()}
      {/if}
    </div>
    <div class="lupa">
      <button class="chico" aria-label="Alejar" title="Alejar (Ctrl y rueda)" disabled={Math.min(zoom, tope) <= 1} onclick={() => acercar(0.66)}>−</button>
      <button class="chico" title="Ver el clip entero en la línea de tiempo" disabled={zoom === 1} onclick={() => (zoom = 1)}>Ver todo</button>
      <button class="chico" aria-label="Acercar" title="Acercar (Ctrl y rueda)" disabled={zoom >= tope} onclick={() => acercar(1.5)}>+</button>
    </div>
  </div>
  <div class="cuerpo">
    <div class="nombres">
      <span style:height="18px"></span><span style:height="48px">Video</span>
      {#each pistas as [nombre, bloques] (nombre)}<span style:height="{Math.max(...renglones(bloques), 0) * 24 + 26}px">{nombre}</span>{/each}
    </div>
    <div class="caja" bind:this={caja} bind:clientWidth={ancho} onwheel={rueda}>
      <div class="pistas" style:width="{largo}px" role="presentation" onpointerdown={(e) => bajar(e, "cabezal")} onpointermove={mover} onpointerup={soltar} onpointercancel={soltar}>
        <div class="regla">{#each marcas as t (t)}<small style:left="{x(t)}px">{Math.floor(t / 60)}:{String(t % 60).padStart(2, "0")}</small>{/each}</div>
        <div class="pista video">
          <canvas bind:this={lienzo} width={Math.round(largo)} height="48"></canvas>
          {#each cortes as b (b.i)}{@render pieza(b, 0)}{/each}
          <div class="fuera" style="left:0;width:{x(inicio)}px"></div>
          <div class="fuera" style="left:{x(fin)}px;right:0"></div>
          <i class="manija" style:left="{x(inicio)}px" title="Empieza acá" role="presentation" onpointerdown={(e) => bajar(e, "in")}></i>
          <i class="manija final" style:left="{x(fin)}px" title="Termina acá" role="presentation" onpointerdown={(e) => bajar(e, "out")}></i>
        </div>
        {#each pistas as [nombre, bloques] (nombre)}
          {@const r = renglones(bloques)}
          <div class="pista" style:height="{Math.max(...r, 0) * 24 + 26}px">
            {#each bloques as b, k (`${b.lista}-${b.i}`)}{@render pieza(b, r[k] * 24 + 2)}{/each}
          </div>
        {/each}
        {#if marca !== null}<i class="desde" style="left:{x(Math.min(marca, posicion))}px;width:{x(Math.abs(posicion - marca))}px"></i>{/if}
        <i class="cabezal" style:left="{x(posicion)}px"></i>
      </div>
    </div>
  </div>
</div>

<style>
  .linea { display: grid; grid-template-rows: auto minmax(0, 1fr); min-width: 0; min-height: 0; }
  .cabeza { display: flex; justify-content: space-between; gap: 12px; align-items: center; min-height: 34px; padding: 0 14px; }
  .datos, .lupa { display: flex; align-items: center; gap: 6px; min-width: 0; }
  .lupa { flex: none; }
  .datos { color: var(--suave); font-size: 13px; }
  .datos { flex-wrap: wrap; padding: 4px 0; }
  .datos b { color: var(--tinta); }
  .cuerpo { display: grid; grid-template-columns: 84px minmax(0, 1fr); min-height: 0; overflow-y: auto; border-top: 1px solid var(--linea); }
  .nombres { background: var(--costado); border-right: 1px solid var(--linea); font-size: 12.5px; color: var(--suave); }
  .nombres span { display: flex; align-items: center; padding: 0 10px; border-bottom: 1px solid var(--renglon); }
  .caja { overflow-x: auto; overflow-y: hidden; }
  .pistas { position: relative; overflow: clip; touch-action: none; cursor: text; }
  .regla { position: relative; height: 18px; border-bottom: 1px solid var(--renglon); overflow: hidden; }
  .regla small { position: absolute; padding-left: 4px; border-left: 1px solid var(--linea-fuerte); font-size: 11px; line-height: 17px; font-variant-numeric: tabular-nums; }
  .pista { position: relative; border-bottom: 1px solid var(--renglon); background: var(--bloque); }
  .video { height: 48px; background: var(--campo); }
  canvas { position: absolute; inset: 0; color: var(--filo); pointer-events: none; }
  .fuera { position: absolute; inset-block: 0; background: var(--costado); opacity: .82; pointer-events: none; }
  .manija { position: absolute; inset-block: 0; width: 9px; margin-left: -1px; background: var(--vivo); cursor: ew-resize; touch-action: none; }
  .manija.final { margin-left: -8px; }
  .manija::after { content: ""; position: absolute; inset: 16px 4px; background: var(--sobre-vivo); }
  .bloque, .bloque:active:not(:disabled) { position: absolute; height: 22px; min-height: 0; padding: 0 6px; overflow: hidden; border: 1px solid var(--linea-fuerte); border-left-width: 3px; box-shadow: none; background: var(--alto); font-size: 12px; line-height: 19px; text-align: left; white-space: nowrap; cursor: grab; touch-action: none; }
  .bloque span { pointer-events: none; }
  .bloque.notes { border-left-color: var(--dato); }
  .bloque.zooms { border-left-color: var(--vivo); }
  .bloque.speeds, .bloque.music { border-left-color: var(--bien); }
  .bloque.sounds { border-left-color: var(--aviso); }
  .bloque.cuts, .bloque.cuts:hover:not(:disabled) { height: 100%; border-width: 0 1px; background: repeating-linear-gradient(-45deg, var(--linea-fuerte) 0 1px, var(--costado) 1px 6px); }
  .bloque.cuts span { padding: 1px 5px; background: var(--costado); color: var(--suave); font-size: 11.5px; }
  .bloque.elegido { outline: 2px solid var(--vivo); outline-offset: -1px; z-index: 2; }
  .izq, .der { position: absolute; inset-block: 0; width: 6px; cursor: ew-resize; touch-action: none; }
  .izq { left: 0; }
  .der { right: 0; }
  .cabezal { position: absolute; inset: 0 auto 0; width: 2px; margin-left: -1px; background: var(--tinta); pointer-events: none; z-index: 3; }
  .cabezal::before { content: ""; position: absolute; top: 0; left: -4px; border: 5px solid transparent; border-top: 8px solid var(--tinta); }
  .desde { position: absolute; top: 18px; height: 48px; background: var(--vivo); opacity: .3; pointer-events: none; }
</style>

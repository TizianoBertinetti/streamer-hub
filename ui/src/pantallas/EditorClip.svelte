<script>
  /** El editor de un clip: el video al medio, las opciones al costado y la línea de tiempo abajo. */
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { onDestroy, untrack } from "svelte";
  import { avisar, pantalla, pedir } from "../estado.svelte.js";
  import EscenaClip from "./clip/EscenaClip.svelte";
  import LineaTiempo from "./clip/LineaTiempo.svelte";
  import PanelExportar from "./clip/PanelExportar.svelte";
  import PanelFormato from "./clip/PanelFormato.svelte";
  import PanelSonido from "./clip/PanelSonido.svelte";
  import PanelSubtitulos from "./clip/PanelSubtitulos.svelte";
  import PanelTextos from "./clip/PanelTextos.svelte";
  import { duracionFinal, duracionPlaca, reloj } from "./clip/geometria.js";

  const PANELES = [["formato", "Formato"], ["subtitulos", "Subtítulos"], ["textos", "Textos"], ["sonido", "Sonido"], ["exportar", "Exportar"]];
  const EFECTOS = [
    ["zooms", 1.15, "Zoom suave"], ["zooms", 1.35, "Zoom medio"], ["zooms", 1.6, "Zoom fuerte"],
    ["speeds", 0.5, "Cámara lenta ×0,5"], ["speeds", 0.75, "Cámara lenta ×0,75"], ["speeds", 1.5, "Rápido ×1,5"], ["speeds", 2, "Rápido ×2"],
  ];

  let { cerrar } = $props();

  const d = $derived(pantalla.datos);
  const ed = $derived(d?.editor ?? {});
  const clip = $derived((d?.clips ?? []).find((c) => c.id === ed.clip_id) ?? null);
  const duracion = $derived(clip?.duracion ?? 0);
  const edit = $derived(clip?.edit ?? {});

  let panel = $state("subtitulos");
  let video = $state(null);
  let posicion = $state(0);
  let reproduciendo = $state(false);
  let soloRecorte = false;
  let original = $state(false);
  let zonaSegura = $state("");
  let placa = $state(false);
  let rango = $state(null); // el recorte mientras se arrastra
  let zonaViva = $state(null);
  let corteDesde = $state(null);
  let efectoPedido = $state("");
  let pieza = $state(null); // lo elegido sobre el video
  let bloque = $state(null); // lo elegido en la línea de tiempo
  let linea = $state(null);
  let ultimo = null;

  const inicio = $derived(rango?.[0] ?? Math.max(0, Math.min(duracion, edit.in ?? 0)));
  const fin = $derived(rango?.[1] ?? (edit.out > (edit.in ?? 0) ? Math.min(duracion, edit.out) : duracion));
  const cortes = $derived(edit.cuts ?? []);
  const placaDura = $derived(duracionPlaca(d?.ajustes?.brand));
  const final = $derived(duracionFinal(inicio, fin, cortes, edit.speeds ?? []) + placaDura);

  const formato = $derived(edit.layout ?? d?.ajustes?.editor?.layout ?? "cam_top");
  const formatoEfectivo = $derived(formato === "cam_top" && !zona("cam") ? "crop" : formato);

  function zona(clave) {
    if (zonaViva?.[0] === clave) return zonaViva[1];
    const z = Object.hasOwn(edit, clave) ? edit[clave] : d?.ajustes?.regions?.[clip?.fuente]?.[clave];
    return Array.isArray(z) && z.length === 4 ? z.map(Number) : null;
  }

  $effect(() => {
    if (!clip || clip.id === ultimo) return;
    ultimo = clip.id;
    posicion = inicio;
    reproduciendo = soloRecorte = placa = false;
    rango = corteDesde = zonaViva = pieza = bloque = null;
  });

  // Elegir algo en un lado lo suelta en el otro
  $effect(() => { if (bloque) pieza = null; });
  $effect(() => {
    if (!pieza) return;
    bloque = null;
    const va = pieza === "sub" ? "subtitulos" : "textos";
    // Solo al elegir: después se puede cambiar de pestaña
    untrack(() => (panel = va));
  });

  // Mientras se reproduce: salta lo quitado, cambia la velocidad y suma pitidos, efectos y música
  let audio = null;
  let tono = null;
  const sonando = new Set();
  const musica = new Audio();
  musica.loop = true;

  function pitar(prendido) {
    if (prendido && !audio) {
      audio = new AudioContext();
      const oscilador = audio.createOscillator();
      oscilador.frequency.value = 1000;
      tono = audio.createGain();
      tono.gain.value = 0;
      oscilador.connect(tono).connect(audio.destination);
      oscilador.start();
    }
    if (tono) tono.gain.value = prendido ? 0.12 : 0;
    video.volume = prendido ? 0 : 1;
  }

  function callar() {
    if (video) pitar(false);
    musica.pause();
    sonando.forEach((s) => s.pause());
    sonando.clear();
  }

  function sonar(antes, t) {
    pitar((ed.pitidos ?? []).some(([s, e]) => t >= s && t < e));
    for (const s of edit.sounds ?? []) {
      if (s.s < antes || s.s >= t) continue;
      const golpe = new Audio(convertFileSrc(s.file));
      golpe.volume = Math.min(1, s.volume ?? 0.8);
      sonando.add(golpe);
      golpe.onended = () => sonando.delete(golpe);
      golpe.play().catch(() => sonando.delete(golpe));
    }
    const m = edit.music;
    const [desde, hasta] = [m?.s ?? inicio, m?.e ?? fin];
    if (!m?.file || t < desde || t >= hasta) return musica.pause();
    const src = convertFileSrc(m.file);
    if (musica.src !== src) musica.src = src;
    musica.volume = Math.min(1, m.volume ?? 0.25);
    if (musica.paused) {
      if (musica.duration) musica.currentTime = (t - desde) % musica.duration;
      musica.play().catch(() => {});
    }
  }

  function avanzar() {
    if (!video) return;
    const t = video.currentTime;
    const salto = cortes.find(([a, b]) => a <= t && t < b - 0.05);
    if (salto) {
      video.currentTime = salto[1];
      return;
    }
    video.playbackRate = (edit.speeds ?? []).find((v) => v.s <= t && t < v.e)?.v ?? 1;
    sonar(Math.min(posicion, t), t);
    posicion = t;
    if (soloRecorte && t >= fin) {
      video.pause();
      soloRecorte = false;
    }
  }

  $effect(() => {
    if (!reproduciendo) return;
    let id;
    const vuelta = () => {
      avanzar();
      id = requestAnimationFrame(vuelta);
    };
    id = requestAnimationFrame(vuelta);
    return () => {
      cancelAnimationFrame(id);
      callar();
    };
  });
  onDestroy(() => {
    callar();
    audio?.close();
  });

  function buscar(t) {
    posicion = Math.max(0, Math.min(duracion, t));
    placa = false;
    if (video) video.currentTime = posicion;
  }
  const mover = (segundos) => buscar((video?.currentTime ?? posicion) + segundos);
  function cuadro(n) {
    video?.pause();
    mover(n / 30);
  }

  function reproducir(recorte = false) {
    if (!video) return;
    placa = false;
    if (!video.paused && !recorte) return video.pause();
    soloRecorte = recorte;
    if (recorte || video.currentTime >= duracion - 0.1) buscar(inicio);
    video.play().catch((e) => avisar(`No se pudo reproducir: ${e.message}`, true));
  }

  const marcarBorde = (entrada) => {
    const t = posicion;
    pedir("guardar_rango", entrada ? { desde: Math.max(0, Math.min(t, fin - 1)), hasta: fin } : { desde: inicio, hasta: Math.max(t, inicio + 1) });
  };
  async function marcarCorte() {
    if (corteDesde === null) return (corteDesde = posicion);
    const desde = corteDesde;
    corteDesde = null;
    if (Math.abs(posicion - desde) < 0.1) return;
    await pedir("agregar_corte", { desde, hasta: posicion });
  }
  /** Pone el efecto donde está el video; el largo se ajusta en la línea de tiempo. */
  async function agregarEfecto(i) {
    const [lista, valor] = EFECTOS[i];
    const desde = Math.min(posicion, duracion - 0.5);
    if ((await pedir("agregar_efecto", { lista, valor, desde, hasta: Math.min(duracion, desde + 1.5) })) === undefined) return;
    setTimeout(() => {
      const n = (edit[lista] ?? []).findIndex((z) => Math.abs(z.s - desde) < 0.05);
      if (n >= 0) bloque = { lista, i: n };
    }, 200);
  }

  async function borrarElegido() {
    if (await linea?.quitar()) return;
    if (pieza?.startsWith("nota-")) await pedir("quitar_bloque", { lista: "notes", indice: Number(pieza.slice(5)) });
    else if (pieza === "titulo") await pedir("editar_clip", { title: "" });
    else return;
    pieza = null;
  }

  function tecla(e) {
    if (e.target?.closest?.("input:not([type=checkbox], [type=range]), textarea, select")) return;
    const k = e.key.toLowerCase();
    if (e.ctrlKey && (k === "z" || k === "y")) {
      e.preventDefault();
      pedir(k === "y" || e.shiftKey ? "rehacer" : "deshacer");
      return;
    }
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    // Espacio y las flechas son del botón que tenga el foco solo si no mueven el video
    const acciones = {
      " ": () => reproducir(), j: () => mover(-5), k: () => video?.pause(), l: () => mover(5),
      home: () => buscar(inicio), end: () => buscar(fin),
      arrowleft: () => (e.shiftKey ? cuadro(-1) : mover(-1)), arrowright: () => (e.shiftKey ? cuadro(1) : mover(1)),
      i: () => marcarBorde(true), o: () => marcarBorde(false), x: marcarCorte, z: () => agregarEfecto(1),
      delete: borrarElegido, backspace: borrarElegido, escape: () => { pieza = bloque = corteDesde = null; },
    };
    if (!acciones[k]) return;
    e.preventDefault();
    acciones[k]();
  }
  // El navegador «toca» el botón con foco al soltar Espacio: acá Espacio siempre reproduce
  function sueltaTecla(e) {
    if (e.key === " " && e.target?.tagName === "BUTTON") e.preventDefault();
  }
</script>

<svelte:window onkeydown={tecla} onkeyup={sueltaTecla} />

{#if clip}
  <div class="editor">
    <div class="barra">
      <button class="chico" onclick={cerrar}>Volver</button>
      <select value={clip.id} aria-label="Clip" onchange={(e) => pedir("abrir_clip", { id: e.target.value })}>
        {#each d.clips as c (c.id)}<option value={c.id}>{c.nombre}</option>{/each}
      </select>
      <button class="chico" disabled={!ed.puede_deshacer} title="Ctrl+Z" onclick={() => pedir("deshacer")}>Deshacer</button>
      <button class="chico" disabled={!ed.puede_rehacer} title="Ctrl+Y" onclick={() => pedir("rehacer")}>Rehacer</button>
      <button class="chico" title="Quita los silencios y acerca la imagen en el grito" onclick={() => pedir("armar_clip")}>Edición automática</button>
      <span class="hueco nota" class:mal={ed.nota_clip && !ed.nota_clip.bien} title={ed.nota_clip?.texto}>{ed.nota_clip?.texto ?? ""}</span>
      <button class="chico" aria-pressed={original} onclick={() => (original = !original)}>Ver el original</button>
      {#if formatoEfectivo !== "original" && !original}
        <select bind:value={zonaSegura} class="tapa" aria-label="Mostrar lo que tapa cada app" title="Lo que tapan los botones y la descripción. Es aproximado: cambia con cada versión.">
          <option value="">Sin guías</option>
          <option value="tiktok">Lo que tapa TikTok</option><option value="shorts">Lo que tapa Shorts</option><option value="reels">Lo que tapa Reels</option>
        </select>
      {/if}
      <button class="principal chico" onclick={() => (panel = "exportar")}>Exportar…</button>
    </div>

    <div class="visor">
      <!-- svelte-ignore a11y_media_has_caption -->
      <video bind:this={video} src={convertFileSrc(clip.archivo)} class:oculto={!original} playsinline
        onloadeddata={() => (video.currentTime = posicion || inicio)} onplay={() => (reproduciendo = true)} onpause={() => (reproduciendo = false)}></video>
      {#if !original}
        <EscenaClip {clip} {video} {posicion} formato={formatoEfectivo} {zona} {zonaViva} {zonaSegura} {placa} bind:elegido={pieza} />
      {/if}
    </div>

    <aside>
      <div role="tablist">
        {#each PANELES as [k, n] (k)}<button role="tab" aria-selected={panel === k} onclick={() => (panel = k)}>{n}</button>{/each}
      </div>
      <div class="panel">
        {#if ed.camara?.propuesta && formato === "cam_top" && panel !== "formato"}
          <p class="encontrada">Se encontró una cámara en este clip. <button class="chico" onclick={() => (panel = "formato")}>Ver si es la tuya</button></p>
        {/if}
        {#key `${clip.id} ${panel}`}
          {#if panel === "formato"}<PanelFormato {clip} {video} {formato} {formatoEfectivo} {zona} bind:zonaViva />
          {:else if panel === "subtitulos"}<PanelSubtitulos {clip} {posicion} {buscar} />
          {:else if panel === "textos"}<PanelTextos {clip} {posicion} {buscar} bind:elegido={pieza} bind:placa />
          {:else if panel === "sonido"}<PanelSonido {clip} {posicion} />
          {:else}<PanelExportar {clip} {posicion} final={reloj(final)} faltaCamara={formato === "cam_top" && !zona("cam")} />{/if}
        {/key}
      </div>
    </aside>

    <div class="abajo">
      <div class="controles">
        <button class="principal chico ancho" title="Espacio" onclick={() => reproducir()}>{reproduciendo ? "Pausa" : "Reproducir"}</button>
        <button class="chico" title="Desde donde empieza hasta donde termina, sin lo quitado" onclick={() => reproducir(true)}>Ver cómo queda</button>
        <span class="hora"><b>{reloj(posicion)}</b> / {reloj(duracion)}</span>
        <span class="hora" title="Sin lo quitado, con las velocidades y el cierre">Al exportar dura <b>{reloj(final)}</b></span>
      </div>
      {#snippet acciones()}
        <button class="chico" title="El clip empieza acá (I)" onclick={() => marcarBorde(true)}>Empieza acá</button>
        <button class="chico" title="El clip termina acá (O)" onclick={() => marcarBorde(false)}>Termina acá</button>
        <button class="chico" title="Saca un pedazo: tocá donde empieza y otra vez donde termina (X)" aria-pressed={corteDesde !== null} onclick={marcarCorte}>{corteDesde !== null ? "…hasta acá" : "Quitar tramo"}</button>
        <button class="chico" onclick={() => pedir("quitar_silencios")}>Quitar silencios</button>
        <select class="efectos" bind:value={efectoPedido} aria-label="Agregar un efecto" onchange={() => { agregarEfecto(Number(efectoPedido)); efectoPedido = ""; }}>
          <option value="" disabled>Agregar efecto…</option>
          {#each EFECTOS as [, , n], i (i)}<option value={String(i)}>{n}</option>{/each}
        </select>
      {/snippet}
      <LineaTiempo bind:this={linea} {clip} {posicion} {inicio} {fin} bind:rango {buscar} bind:elegido={bloque} marca={corteDesde} {acciones} />
    </div>
  </div>
{:else}
  <p class="vacio">No hay ningún clip abierto.</p>
  <button onclick={cerrar}>Volver a clips</button>
{/if}

<style>
  .editor { display: grid; grid-template: auto minmax(0, 1fr) auto / minmax(0, 1fr) clamp(330px, 29vw, 420px); height: 100%; min-height: 0; }
  .barra { grid-column: 1 / 3; display: flex; align-items: center; gap: 8px; padding: 6px 12px; background: var(--cabeza); border-bottom: 1px solid var(--linea); }
  .barra button { white-space: nowrap; }
  .barra select { flex: 0 1 300px; min-height: 26px !important; padding-block: 0 !important; }
  .barra .tapa { flex-basis: 160px; }
  .hueco { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .mal { color: var(--aviso); }
  .visor { position: relative; min-width: 0; min-height: 0; background: #111; display: grid; }
  .visor video { width: 100%; height: 100%; min-height: 0; object-fit: contain; }
  .visor .oculto { position: absolute; width: 1px; height: 1px; opacity: 0; pointer-events: none; }
  aside { grid-area: 2 / 2 / 4 / 3; display: grid; grid-template-rows: auto minmax(0, 1fr); min-height: 0; border-left: 1px solid var(--linea); background: var(--bloque); }
  [role="tablist"] { display: flex; background: var(--costado); border-bottom: 1px solid var(--linea-fuerte); }
  [role="tab"], [role="tab"]:active:not(:disabled) { flex: 1 1 auto; min-height: 34px; padding: 0 6px; border: 0; border-right: 1px solid var(--linea); border-radius: 0; background: none; box-shadow: none; color: var(--suave); font-size: 13px; }
  [role="tab"][aria-selected="true"] { margin-bottom: -1px; background: var(--bloque) !important; box-shadow: inset 0 2px var(--vivo) !important; color: var(--tinta); font-weight: 700; }
  .panel { display: grid; grid-auto-rows: max-content; gap: 10px; align-content: start; padding: 14px; overflow-y: auto; }
  .encontrada { margin: 0; padding: 8px 10px; background: var(--cabeza); border: 1px solid var(--linea-fuerte); }
  .abajo { display: grid; grid-template-rows: auto minmax(0, 1fr); height: 250px; min-width: 0; border-top: 1px solid var(--linea-fuerte); background: var(--bloque); }
  .controles { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; padding: 7px 14px; background: var(--cabeza); border-bottom: 1px solid var(--linea); }
  .ancho { min-width: 100px; }
  .efectos { width: 136px !important; min-height: 26px !important; padding-block: 0 !important; font-size: 13px; }
  .hora { color: var(--suave); font-size: 13px; font-variant-numeric: tabular-nums; min-width: 98px; }
  .hora + .hora { margin-left: auto; min-width: 0; }
</style>

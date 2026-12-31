<script>
  /** Formato, zonas de la cámara y el juego, seguir la cara y plantillas. */
  import { pantalla, pedir } from "../../estado.svelte.js";
  import Borrar from "../../kit/Borrar.svelte";
  import Campo from "../../kit/Campo.svelte";
  import Llave from "../../kit/Llave.svelte";
  import { MIN_ZONE, dragZone, encajar, hitZone, mainCrop } from "./geometria.js";

  const ZONAS = [["cam", "Cámara", "CÁMARA"], ["game", "Juego", "JUEGO"], ["crop", "Recorte", "RECORTE"]];

  let { clip, video, formato, formatoEfectivo, zona, zonaViva = $bindable(null) } = $props();

  const d = $derived(pantalla.datos);
  const ed = $derived(d.editor);
  const plantillas = $derived(d.ajustes.templates ?? []);
  const tiposActivos = $derived(formato === "cam_top" ? ["cam", "game"] : formato === "crop" ? ["crop"] : []);

  let canvasZonas = $state(null);
  let ancho = $state(320);
  let cuadroFijo = $state(null);
  let tipoZona = $state("cam");
  let arrastreZona = $state(null);
  let plantillaIndice = $state(0);
  let nombrePlantilla = $state("");

  const propuesta = $derived(formato === "cam_top" ? ed.camara?.propuesta : null);

  $effect(() => {
    if (tiposActivos.length && !tiposActivos.includes(tipoZona)) tipoZona = tiposActivos[0];
  });
  $effect(() => {
    if (!video) return;
    if (video.readyState >= 2) capturarCuadro();
    video.addEventListener("loadeddata", capturarCuadro);
    return () => video.removeEventListener("loadeddata", capturarCuadro);
  });

  function capturarCuadro() {
    if (!video?.videoWidth) return;
    const copia = document.createElement("canvas");
    [copia.width, copia.height] = [video.videoWidth, video.videoHeight];
    copia.getContext("2d").drawImage(video, 0, 0);
    cuadroFijo = copia;
  }

  function dibujarZonas() {
    if (!canvasZonas || !clip || !ancho) return;
    // El tamaño va acá y no en la plantilla: cambiarlo borra el dibujo
    canvasZonas.width = ancho;
    canvasZonas.height = Math.round((ancho * 9) / 16);
    const ctx = canvasZonas.getContext("2d");
    const cw = canvasZonas.width;
    const ch = canvasZonas.height;
    ctx.fillStyle = "#111";
    ctx.fillRect(0, 0, cw, ch);

    const fuente = cuadroFijo;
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
    const cam = zona("cam");
    const game = zona("game");
    const crop = zona("crop");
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

    if (propuesta) {
      const a = place(propuesta);
      ctx.save();
      ctx.lineWidth = 3;
      ctx.strokeStyle = "#000";
      ctx.strokeRect(a.x, a.y, a.w, a.h);
      ctx.setLineDash([7, 5]);
      ctx.strokeStyle = "#fff";
      ctx.strokeRect(a.x, a.y, a.w, a.h);
      ctx.restore();
    }

    const cs = getComputedStyle(canvasZonas);
    const vivo = cs.getPropertyValue("--vivo").trim() || "#e5484d";
    const bien = cs.getPropertyValue("--bien").trim() || "#3b82f6";
    const sobreVivo = cs.getPropertyValue("--sobre-vivo").trim() || "#fff";

    const dibujables = tiposActivos.map((k) => [k, zona(k)]).filter(([, z]) => Boolean(z));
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
    ancho;
    cuadroFijo;
    formato;
    tipoZona;
    zonaViva;
    propuesta;
    d?.ajustes?.regions;
    dibujarZonas();
  });

  function puntoEnCuadro(e) {
    const r = canvasZonas.getBoundingClientRect();
    const px = ((e.clientX - r.left) / Math.max(1, r.width)) * canvasZonas.width;
    const py = ((e.clientY - r.top) / Math.max(1, r.height)) * canvasZonas.height;
    const fuente = cuadroFijo;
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
    if (!tiposActivos.length || !canvasZonas || !cuadroFijo) return;
    canvasZonas.setPointerCapture(e.pointerId);
    const p = puntoEnCuadro(e);
    const zonas = tiposActivos.map((k) => [k, zona(k)]).filter(([, z]) => Boolean(z));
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

  async function guardarPlantilla(e) {
    e.preventDefault();
    if ((await pedir("guardar_plantilla", { nombre: nombrePlantilla }, "Plantilla guardada")) !== undefined) nombrePlantilla = "";
  }
</script>

<Campo nombre="Formato" apilado>
  <select value={formato} onchange={(e) => pedir("cambiar_formato", { formato: e.target.value })}>
    {#each d.opciones.formatos as [k, n] (k)}<option value={k}>{n}</option>{/each}
  </select>
</Campo>

{#if propuesta}
  <div class="pregunta">
    <p>¿Lo marcado con rayas es tu cámara?</p>
    <div class="fila">
      <button class="principal chico" onclick={() => pedir("responder_camara", { usar: true }, "Cámara guardada para este canal")}>Sí, usarla</button>
      <button class="chico" onclick={() => pedir("responder_camara", { usar: false })}>No</button>
    </div>
  </div>
{/if}

{#if tiposActivos.length}
  {#if tiposActivos.length > 1}
    <div class="fila">
      <button aria-pressed={tipoZona === "cam"} class="chico" onclick={() => (tipoZona = "cam")}>Marcar cámara</button>
      <button aria-pressed={tipoZona === "game"} class="chico" onclick={() => (tipoZona = "game")}>Marcar juego</button>
    </div>
  {/if}
  <canvas bind:this={canvasZonas} bind:clientWidth={ancho} class="zonas"
    onpointerdown={bajarZona} onpointermove={moverZona} onpointerup={soltarZona} onpointercancel={soltarZona}></canvas>
  <div class="fila">
    <button class="chico" onclick={capturarCuadro}>Usar el cuadro actual</button>
    <button class="chico" disabled={!zona(tipoZona)} onclick={() => pedir("guardar_zona", { tipo: tipoZona, zona: null })}>Borrar zona</button>
    {#if formato === "cam_top" && !propuesta}<button class="chico" disabled={ed.camara?.buscando} onclick={() => pedir("buscar_camara")}>{ed.camara?.buscando ? "Buscando la cámara…" : "Buscar mi cámara"}</button>{/if}
  </div>
  {#if formato === "cam_top" && ed.camara?.nota}<p class={ed.camara.nota.bien ? "nota" : "alerta"}>{ed.camara.nota.texto}</p>{/if}
{/if}
<p class="nota">{notaZona(formato)}</p>

{#if formatoEfectivo === "crop"}
  <Llave nombre="El recorte sigue la cara" ayuda="Busca la cara más grande y la sigue despacio. Usa todo el alto del video." puesta={Boolean(clip.edit?.follow)} cambiar={() => pedir("alternar_seguir_cara")} />
  {#if ed.buscando_cara?.clip === clip.id}
    <p class="nota">Buscando la cara… {Math.round((ed.buscando_cara.progreso ?? 0) * 100)} %</p>
  {:else if clip.edit?.track?.length}
    <button class="chico" onclick={() => pedir("buscar_cara")}>Buscar la cara de nuevo</button>
  {/if}
  {#if ed.nota_cara}<p class={ed.nota_cara.bien ? "nota" : "alerta"}>{ed.nota_cara.texto}</p>{/if}
{/if}

<h2>Plantillas</h2>
<p class="nota">Guardan el formato, los lugares y tamaños de los textos, el estilo de los subtítulos y la música para otros clips.</p>
{#if plantillas.length}
  <div class="fila">
    <select bind:value={plantillaIndice} aria-label="Plantilla">
      {#each plantillas as p, i (i)}<option value={i}>{p.name || "Plantilla"}</option>{/each}
    </select>
    <button class="chico" onclick={() => pedir("aplicar_plantilla", { indice: plantillaIndice })}>Aplicar</button>
    <Borrar chico borrar={() => { pedir("borrar_plantilla", { indice: plantillaIndice }); plantillaIndice = 0; }} />
  </div>
{/if}
<form class="fila" onsubmit={guardarPlantilla}>
  <input bind:value={nombrePlantilla} placeholder="Nombre, por ej. «Shorts amarillo»" aria-label="Nombre de la plantilla" />
  <button class="chico" disabled={!nombrePlantilla.trim()}>Guardar</button>
</form>

<style>
  .zonas { display: block; width: 100%; aspect-ratio: 16 / 9; background: #111; cursor: crosshair; touch-action: none; }
  .pregunta { display: grid; gap: 8px; padding: 10px; background: var(--cabeza); border: 1px solid var(--linea-fuerte); }
  .pregunta p { margin: 0; font-weight: 600; }
  form { padding: 0 !important; background: none; border: 0; }
</style>

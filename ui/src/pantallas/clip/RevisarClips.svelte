<script>
  /** Pasa los clips uno atrás del otro para decidir rápido, con tres teclas. */
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { pantalla, pedir } from "../../estado.svelte.js";
  import { reloj } from "./geometria.js";

  let { cerrar, editar } = $props();
  const d = $derived(pantalla.datos);

  // La fila se arma al entrar: si llega un clip nuevo se suma atrás, sin mover lo que se está viendo
  const pendientes = () => d.clips.filter((c) => !c.revision).sort((a, b) => b.puntaje - a.puntaje).map((c) => c.id);
  let fila = $state(pendientes());
  let hechos = $state([]); // [{ id, estado }]
  let video = $state(null);
  let posicion = $state(0);

  $effect(() => {
    const nuevos = pendientes().filter((id) => !fila.includes(id) && !hechos.some((h) => h.id === id));
    if (nuevos.length) fila = [...fila, ...nuevos];
  });

  const clip = $derived(d.clips.find((c) => c.id === fila[0]));
  const cuantos = (estado) => hechos.filter((h) => h.estado === estado).length;
  const uno = (n, singular, plural) => `${n} ${n === 1 ? singular : plural}`;
  const motivo = (clave) => d.opciones.motivos.find(([k]) => k === clave)?.[1] ?? clave;
  const chat = $derived((clip?.chat ?? []).filter((m) => m.t <= posicion + 0.3).slice(-9));

  let ocupado = false;
  async function decidir(estado) {
    if (!clip || ocupado) return;
    ocupado = true;
    const id = clip.id;
    if ((await pedir("revisar", { id, estado })) !== undefined) {
      hechos = [...hechos, { id, estado }];
      fila = fila.filter((x) => x !== id);
      posicion = 0;
    }
    ocupado = false;
  }
  async function volver() {
    const h = hechos.at(-1);
    if (!h || (await pedir("revisar", { id: h.id, estado: "" })) === undefined) return;
    hechos = hechos.slice(0, -1);
    fila = [h.id, ...fila.filter((x) => x !== h.id)];
  }
  const pausar = () => (video?.paused ? video.play().catch(() => {}) : video?.pause());

  function tecla(e) {
    if (e.target?.closest?.("input, textarea, select")) return;
    const k = e.key.toLowerCase();
    const accion = e.ctrlKey ? { z: volver }[k] : { arrowright: () => decidir("keep"), arrowleft: () => decidir("discarded"), e: () => clip && editar(clip.id), " ": pausar, escape: cerrar }[k];
    if (!accion || e.repeat) return;
    e.preventDefault();
    accion();
  }
  const sueltaTecla = (e) => e.key === " " && e.target?.tagName === "BUTTON" && e.preventDefault();
</script>

<svelte:window onkeydown={tecla} onkeyup={sueltaTecla} />

<div class="revisar">
  <div class="barra">
    <button class="chico" onclick={cerrar}>Volver a clips</button>
    <b>{fila.length ? `${fila.length === 1 ? "Queda 1 clip" : `Quedan ${fila.length} clips`} por revisar` : "No queda nada por revisar"}</b>
    <span class="hueco"></span>
    {#if hechos.length}<span class="cuenta">{cuantos("keep")} para publicar, {uno(cuantos("discarded"), "descartado", "descartados")}</span>{/if}
    <button class="chico" disabled={!hechos.length} title="Ctrl+Z" onclick={volver}>Deshacer</button>
  </div>
  {#if clip}
    <div class="visor">
      {#key clip.id}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video bind:this={video} src={convertFileSrc(clip.archivo)} autoplay loop playsinline onclick={pausar} ontimeupdate={() => (posicion = video?.currentTime ?? 0)}></video>
      {/key}
      <progress value={posicion} max={clip.duracion || 1}></progress>
    </div>
    <aside>
      <h2>{clip.nombre}</h2>
      <p>{clip.fuente_nombre}{clip.fuente_nombre ? ", " : ""}{Math.round(clip.duracion)} s</p>
      <p>Se cortó por: <b>{(clip.motivos ?? []).map(motivo).join(", ") || "a mano"}</b>{clip.etiqueta ? ` (${clip.etiqueta})` : ""}</p>
      {#if clip.frase}<p>Se dice: <b>«{clip.frase}»</b></p>{/if}
      {#if (clip.chat ?? []).length}<h3>Chat de ese momento</h3>{/if}
      <ul>{#each chat as m, i (`${m.t}-${i}`)}<li><b>{m.user}</b> {m.text}</li>{:else}<li class="vacio">{(clip.chat ?? []).length ? "Todavía nadie escribió." : "El chat de ese momento no quedó guardado."}</li>{/each}</ul>
    </aside>
    <div class="teclas">
      <button onclick={() => decidir("discarded")}><kbd>←</kbd> Descartar</button>
      <button onclick={pausar}><kbd>Espacio</kbd> Pausa</button>
      <button onclick={() => editar(clip.id)}><kbd>E</kbd> Editar</button>
      <button class="principal" onclick={() => decidir("keep")}>Para publicar <kbd>→</kbd></button>
    </div>
  {:else}
    <div class="listo">
      <h2>Listo</h2>
      <p>{hechos.length ? `Guardaste ${cuantos("keep")} para publicar y descartaste ${cuantos("discarded")}.` : "Los clips nuevos aparecen acá apenas se cortan."}</p>
      <p class="nota">Lo descartado sigue en el disco hasta que lo borres desde la bandeja Descartados.</p>
      <div class="fila">
        {#if cuantos("keep")}<button class="principal" onclick={() => { pedir("exportar", { ids: hechos.filter((h) => h.estado === "keep").map((h) => h.id) }); cerrar("keep"); }}>Exportar los {cuantos("keep")} que sirven</button>{/if}
        <button onclick={() => cerrar("keep")}>Ver los que son para publicar</button>
      </div>
    </div>
  {/if}
</div>

<style>
  .revisar { display: grid; grid-template: auto minmax(0, 1fr) auto / minmax(0, 1fr) 300px; height: 100%; min-height: 0; }
  .barra { grid-column: 1 / 3; display: flex; align-items: center; gap: 12px; padding: 7px 14px; background: var(--cabeza); border-bottom: 1px solid var(--linea); }
  .hueco { flex: 1; }
  .cuenta { color: var(--suave); }
  .visor { display: grid; grid-template-rows: minmax(0, 1fr) auto; min-height: 0; background: #111; }
  video { width: 100%; height: 100%; min-height: 0; object-fit: contain; cursor: pointer; }
  progress { width: 100%; height: 5px; border: 0; appearance: none; background: #3a3836; }
  progress::-webkit-progress-bar { background: #3a3836; }
  progress::-webkit-progress-value { background: var(--vivo); }
  aside { display: flex; flex-direction: column; gap: 8px; min-height: 0; padding: 14px; background: var(--bloque); border-left: 1px solid var(--linea); overflow-wrap: anywhere; }
  aside h2, .listo h2 { min-height: 0; margin: 0; padding: 0; background: none; border: 0; font: 400 21px/1.2 var(--titulos); text-transform: none; }
  aside h2::before, .listo h2::before { display: none; }
  aside > :not(ul) { flex: none; margin: 0; }
  ul { flex: 1; min-height: 0; list-style: none; padding: 0; margin: 0; display: grid; align-content: end; gap: 5px; overflow: hidden; }
  ul:has(.vacio) { align-content: start; }
  .vacio { padding: 0; text-align: left; }
  .teclas { grid-column: 1 / 3; display: grid; grid-template-columns: 1fr auto auto 1fr; gap: 10px; padding: 12px 14px; background: var(--cabeza); border-top: 1px solid var(--linea-fuerte); }
  .teclas button { min-height: 46px; font-size: 15px; }
  kbd { display: inline-block; min-width: 24px; margin: 0 6px; padding: 0 6px; border: 1px solid; border-radius: 2px; font: 12.5px/20px "Segoe UI", sans-serif; opacity: .8; }
  .listo { grid-column: 1 / 3; display: grid; gap: 12px; place-content: center; justify-items: center; }
</style>

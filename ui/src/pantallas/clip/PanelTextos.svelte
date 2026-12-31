<script>
  /** El título, los textos de un momento, el chat, el logo y la placa del final. */
  import { pantalla, pedir } from "../../estado.svelte.js";
  import Ajuste from "../../kit/Ajuste.svelte";
  import Campo from "../../kit/Campo.svelte";
  import Llave from "../../kit/Llave.svelte";
  import { reloj } from "./geometria.js";

  let { clip, posicion, buscar, elegido = $bindable(null), placa = $bindable(false) } = $props();

  const d = $derived(pantalla.datos);
  const marca = $derived(d.ajustes.brand ?? {});
  const notas = $derived(clip.edit?.notes ?? []);
  let texto = $state("");

  async function agregar(e) {
    e.preventDefault();
    if ((await pedir("agregar_nota", { texto, lugar: "middle", desde: posicion, duracion: 3 })) !== undefined) texto = "";
  }
  const guardarMarca = (clave, valor) => pedir("ajuste", { grupo: "brand", clave, valor });
</script>

<Campo nombre="Título">
  <input value={clip.edit?.title ?? ""} placeholder="Arriba de todo (opcional)" onchange={(e) => pedir("editar_clip", { title: e.target.value })} />
</Campo>
{#if clip.propuesto && clip.edit?.title !== clip.propuesto}
  <div class="fila"><button class="chico" onclick={() => pedir("editar_clip", { title: clip.propuesto })}>Usar «{clip.propuesto}»</button></div>
{/if}
{#if clip.edit?.title}
  <div class="fila"><button class="chico" onclick={() => pedir("editar_clip", { title_size: 100, title_pos: null, title_x: null })}>Tamaño y lugar normales</button></div>
{/if}

<h2>Textos de un momento</h2>
<form class="fila" onsubmit={agregar}>
  <input bind:value={texto} placeholder="Ej.: NO PUEDE SER" aria-label="Texto nuevo" />
  <button disabled={!texto.trim()}>Agregar</button>
</form>
{#each notas as n, i (i)}
  <div class="nota-fila" class:elegida={elegido === `nota-${i}`}>
    <button class="chico" title="Ir a ese momento" onclick={() => { buscar(n.s); elegido = `nota-${i}`; }}>{reloj(n.s)}</button>
    <input value={n.text} aria-label="Texto" onfocus={() => { buscar(n.s); elegido = `nota-${i}`; }} onchange={(e) => pedir("editar_nota", { indice: i, texto: e.target.value })} />
    <button class="chico peligro" onclick={() => pedir("quitar_bloque", { lista: "notes", indice: i })}>Quitar</button>
  </div>
{/each}
<p class="nota">Aparece donde está el video durante 3 s. Arrastralo sobre el video para ubicarlo y estiralo en la línea de tiempo.</p>

{#if (clip.chat ?? []).length}
  <Llave nombre="Mostrar el chat del momento" ayuda="Se ve al exportar y en la vista previa." puesta={Boolean(clip.edit?.chat_overlay)} cambiar={(v) => pedir("editar_clip", { chat_overlay: v })} />
  {#if clip.edit?.chat_overlay}
    <Ajuste tipo="opciones" grupo="editor" clave="chat_place" nombre="Dónde va el chat" opciones={[["bottom", "Abajo"], ["top", "Arriba"]]} />
  {/if}
{/if}

<h2>Tu logo</h2>
<p class="nota">Queda puesto en todos tus clips.</p>
<div class="fila">
  <button onclick={() => pedir("elegir_logo")}>{marca.logo ? "Cambiar logo…" : "Elegir logo…"}</button>
  {#if marca.logo}<button class="chico" onclick={() => guardarMarca("logo", "")}>Quitar</button>{/if}
</div>
{#if marca.logo}
  <Llave nombre="Mostrarlo" puesta={marca.logo_on !== false} cambiar={(v) => guardarMarca("logo_on", v)} />
  <Campo nombre="Qué tan visible">
    <input type="range" min="0.2" max="1" step="0.05" value={marca.logo_opacity ?? 0.9} onchange={(e) => guardarMarca("logo_opacity", Number(e.target.value))} />
  </Campo>
{/if}

<h2>Cierre con tus redes</h2>
<Llave nombre="Agregar una placa al final" puesta={Boolean(marca.outro)} cambiar={(v) => { guardarMarca("outro", v); placa = v; }} />
{#if marca.outro}
  <Campo nombre="Título"><input value={marca.outro_title ?? ""} placeholder="Ej.: Seguime en Kick" onfocus={() => (placa = true)} onchange={(e) => guardarMarca("outro_title", e.target.value.trim())} /></Campo>
  <Campo nombre="Tus redes" ayuda="Una por renglón."><textarea rows="3" value={(marca.outro_lines ?? []).join("\n")} placeholder={"kick.com/tucanal\n@tucanal en TikTok"} onfocus={() => (placa = true)} onchange={(e) => guardarMarca("outro_lines", e.target.value.split("\n").map((l) => l.trim()).filter(Boolean))}></textarea></Campo>
  <Campo nombre="Cuánto dura">
    <select value={marca.outro_seconds ?? 2.5} onchange={(e) => guardarMarca("outro_seconds", Number(e.target.value))}>
      {#each [1.5, 2.5, 4] as s (s)}<option value={s}>{String(s).replace(".", ",")} s</option>{/each}
    </select>
  </Campo>
  <Llave nombre="Verla ahora" puesta={placa} cambiar={(v) => (placa = v)} />
{/if}

<style>
  form { padding: 0 !important; background: none; border: 0; }
  .nota-fila { display: grid; grid-template-columns: auto 1fr auto; gap: 6px; align-items: center; }
  .nota-fila.elegida { box-shadow: -8px 0 0 -5px var(--vivo); }
</style>

<script>
  /** Los subtítulos palabra por palabra, con sus tiempos, y su estilo. */
  import { pantalla, pedir } from "../../estado.svelte.js";
  import Ajuste from "../../kit/Ajuste.svelte";
  import Campo from "../../kit/Campo.svelte";
  import Llave from "../../kit/Llave.svelte";
  import { reloj } from "./geometria.js";

  let { clip, posicion, buscar } = $props();

  const d = $derived(pantalla.datos);
  const ed = $derived(d.editor);
  const lineas = $derived(ed.lineas ?? []);
  const actual = $derived(lineas.findIndex((l) => posicion >= l.s && posicion < l.e));

  let elegida = $state(null); // número de palabra
  let borrador = $state("");
  let lista = $state(null);

  const donde = $derived.by(() => {
    for (const [n, l] of lineas.entries()) {
      const k = l.palabras.findIndex((p) => p.i === elegida);
      if (k >= 0) return { n, k, linea: l, palabra: l.palabras[k] };
    }
    return null;
  });

  $effect(() => {
    const n = donde?.n ?? actual;
    if (n >= 0) lista?.children[n]?.scrollIntoView({ block: "nearest" });
  });

  function elegir(p) {
    elegida = p.i;
    borrador = p.w;
    buscar(p.s);
  }
  const cambiar = (que, datos = {}) => pedir("editar_palabras", { que, i: elegida, ...datos });

  async function corregir() {
    const texto = borrador.trim();
    if (donde && texto && texto !== donde.palabra.w) await cambiar("corregir", { texto });
  }
  async function teclaCampo(e) {
    if (e.key === "Escape") elegida = null;
    if (e.key !== "Enter") return;
    e.preventDefault();
    await corregir();
    // Enter pasa a la palabra que sigue
    const todas = lineas.flatMap((l) => l.palabras);
    const sigue = todas.find((p) => p.i > elegida);
    if (sigue) elegir(sigue);
    else elegida = null;
  }
  async function quitarDelVideo() {
    const { s, e } = donde.palabra;
    await pedir("agregar_corte", { desde: s, hasta: e });
    elegida = null;
  }
  const enfocar = (nodo) => { nodo.focus(); nodo.select(); };
</script>

<Llave nombre="Subtítulos en el clip" puesta={clip.edit?.subs ?? d.ajustes.editor?.subs ?? true} cambiar={(v) => pedir("editar_clip", { subs: v })} />
{#if ed.estado}<p class={ed.estado.bien ? "nota" : "alerta"}>{ed.estado.texto}</p>{/if}

{#if lineas.length}
  <p class="nota">Tocá una palabra para corregirla, partir la línea o sacar ese pedazo del video.</p>
  <ol bind:this={lista} class={{ corta: donde }}>
    {#each lineas as l, n (l.palabras[0].i)}
      <li class:actual={n === actual}>
        <button class="hora" title="Ir a esta línea" onclick={() => { elegida = null; buscar(l.s); }}>{reloj(l.s)}</button>
        <div>
          {#each l.palabras as p (p.i)}<button class="palabra" class:pitido={p.pitido} class:dicha={posicion >= p.s && posicion < p.e} aria-pressed={elegida === p.i} onclick={() => elegir(p)}>{p.w}</button>{/each}
        </div>
      </li>
    {/each}
  </ol>
  {#if donde}
    {@const l = donde.linea}
    {#key elegida}
      <div class="editar">
        <input bind:value={borrador} aria-label="Corregir la palabra" use:enfocar onchange={corregir} onkeydown={teclaCampo} />
        <div class="fila">
          {#if donde.k > 0}<button class="chico" onclick={() => cambiar("partir")}>Partir acá</button>{/if}
          {#if donde.k === 0 && donde.n > 0}<button class="chico" onclick={() => cambiar("unir")}>Unir con la de arriba</button>{/if}
          <button class="chico" onclick={() => cambiar("correr", { i: l.palabras[0].i, hasta: l.palabras.at(-1).i, segundos: -0.1 })}>Antes 0,1 s</button>
          <button class="chico" onclick={() => cambiar("correr", { i: l.palabras[0].i, hasta: l.palabras.at(-1).i, segundos: 0.1 })}>Después 0,1 s</button>
          <button class="chico" aria-pressed={donde.palabra.pitido} onclick={() => cambiar("pitido", { puesto: !donde.palabra.pitido })}>Pitido</button>
          <button class="chico peligro" onclick={() => { cambiar("quitar", { hasta: elegida }); elegida = null; }}>Quitar del texto</button>
          <button class="chico peligro" onclick={quitarDelVideo}>Quitar del video</button>
          <button class="chico" onclick={() => (elegida = null)}>Listo</button>
        </div>
      </div>
    {/key}
  {/if}
{:else}
  <p class="nota">Todavía no hay subtítulos. Transcribir escucha el clip en tu compu y los arma con sus tiempos.</p>
{/if}
<div class="fila">
  <button class={{ principal: !lineas.length }} disabled={ed.transcribiendo} onclick={() => pedir("transcribir")}>{ed.transcribiendo ? "Transcribiendo…" : lineas.length ? "Transcribir de nuevo" : "Transcribir"}</button>
</div>

<h2>Estilo</h2>
<div class="estilos" role="group" aria-label="Estilo de los subtítulos">
  {#each d.opciones.estilos as [k, n] (k)}<button class="chico" aria-pressed={(d.ajustes.editor?.style ?? "karaoke") === k} onclick={() => pedir("ajuste", { grupo: "editor", clave: "style", valor: k })}>{n}</button>{/each}
</div>
<Campo nombre="Color">
  <div class="fila">
    {#each d.opciones.colores as c (c.clave)}<button class="color" style="--c:rgb({c.rgb.join(' ')})" aria-label={c.nombre} title={c.nombre} aria-pressed={d.ajustes.editor?.color === c.clave} onclick={() => pedir("ajuste", { grupo: "editor", clave: "color", valor: c.clave })}></button>{/each}
  </div>
</Campo>
<Ajuste tipo="opciones" grupo="editor" clave="font" nombre="Letra" opciones={d.opciones.letras} />
<Ajuste tipo="opciones" grupo="editor" clave="words" nombre="Palabras por línea" opciones={d.opciones.palabras_linea} />
<Ajuste tipo="si" grupo="editor" clave="upper" nombre="En mayúsculas" />
<Ajuste tipo="si" grupo="editor" clave="pop" nombre="La palabra que se dice salta" />
<div class="fila">
  <button class="chico" onclick={() => pedir("editar_clip", { sub_size: 100, sub_pos: null, sub_x: null })}>Tamaño y lugar normales</button>
</div>

<h2>Reconocimiento</h2>
<Ajuste tipo="opciones" grupo="editor" clave="language" nombre="Idioma" opciones={d.opciones.idiomas} />
<Ajuste tipo="opciones" grupo="editor" clave="model" nombre="Modelo" opciones={d.opciones.modelos} />

<style>
  ol { list-style: none; padding: 0; max-height: 250px; overflow-y: auto; background: var(--campo); border: 1px solid var(--linea-fuerte); }
  ol.corta { max-height: 126px; }
  li { display: grid; grid-template-columns: 52px 1fr; gap: 4px; padding: 3px 6px 3px 0; border-bottom: 1px solid var(--renglon); border-left: 3px solid transparent; }
  li.actual { border-left-color: var(--vivo); background: var(--cabeza); }
  .hora, .palabra, .hora:active:not(:disabled), .palabra:active:not(:disabled) { min-height: 24px; padding: 0 5px; border: 0; background: none; box-shadow: none; }
  .hora { color: var(--tenue); font-size: 12px; font-variant-numeric: tabular-nums; }
  .palabra.dicha { text-decoration: underline 2px var(--vivo); text-underline-offset: 4px; }
  .palabra.pitido { color: var(--mal); text-decoration: line-through; }
  .editar { display: grid; gap: 8px; padding: 10px; margin-top: -10px; border: 1px solid var(--linea-fuerte); border-top: 0; background: var(--cabeza); }
  .estilos { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; }
  .color { width: 28px; min-height: 26px; padding: 0; background: var(--c) !important; }
  .color[aria-pressed="true"] { outline: 2px solid var(--tinta); outline-offset: 2px; }
</style>

<script>
  import { invoke } from "@tauri-apps/api/core";
  let { clave } = $props();
  const hoja = $derived(invoke("pedir", { clave: "general", accion: "ayuda", datos: { clave } }));
  // «**negrita**» y «`código`» de las hojas, partidos en trozos
  const trozos = (t) => t.split(/(\*\*[^*]+\*\*|`[^`]+`|\*[^*]+\*)/).filter(Boolean).map((x) => (x.startsWith("`") ? ["code", x.slice(1, -1)] : x.startsWith("**") ? ["b", x.slice(2, -2)] : x.startsWith("*") && x.length > 2 ? ["i", x.slice(1, -1)] : ["", x]));
</script>

{#snippet texto(t)}{#each trozos(t) as [marca, x], i (i)}{#if marca}<svelte:element this={marca}>{x}</svelte:element>{:else}{x}{/if}{/each}{/snippet}

<article>
  {#await hoja then bloques}
    {#each bloques as b, i (i)}
      {#if b.tipo === "titulo"}<h2>{b.texto}</h2>
      {:else if b.items}<svelte:element this={b.tipo === "pasos" ? "ol" : "ul"}>{#each b.items as item, j (j)}<li>{@render texto(item)}</li>{/each}</svelte:element>
      {:else}<p class={b.tipo === "nota" ? "nota" : ""}>{@render texto(b.texto)}</p>{/if}
    {/each}
  {/await}
</article>

<style>
  article { max-width: 70ch; display: grid; gap: 10px; }
  ol, ul { padding-left: 22px; display: grid; gap: 6px; }
  code { background: var(--alto); padding: 1px 5px; border-radius: 4px; font-size: .93em; }
</style>

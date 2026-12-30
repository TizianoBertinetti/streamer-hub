<script>
  /** El chat en vivo. `elegir(linea)` si se puede tocar un mensaje para moderarlo. */
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { chat } from "../estado.svelte.js";

  const LOGOS = import.meta.glob("../img/*.png", { eager: true, import: "default" });
  const logo = (nombre) => LOGOS[`../img/${nombre}.png`];
  let { elegir, elegida = null } = $props();
  let caja = $state();
  let abajo = $state(true);
  const varias = $derived(new Set(chat.lineas.map((l) => l.plataforma)).size > 1);
  const imagen = (b) => (b.icono ? logo(b.icono) : b.archivo ? convertFileSrc(b.archivo) : b.imagen);

  $effect(() => {
    chat.lineas;
    if (caja && abajo) caja.scrollTop = caja.scrollHeight;
  });
  function volver() {
    abajo = true;
    caja.scrollTop = caja.scrollHeight;
  }
</script>

{#snippet contenido(l)}
  {#if varias}<img class="logo" src={logo(l.plataforma)} alt={l.plataforma} />{/if}
  {#each l.insignias ?? [] as b, i (i)}{#if b.texto}<small class="rol">{b.texto}</small>{:else}<img class="insignia" src={imagen(b)} alt="" />{/if}{/each}
  <b style:--c={l.color || null}>{l.nombre}</b>
  {#each l.partes as p, i (i)}{#if typeof p === "string"}{p}{:else}<img class="emote" src={p.url} alt={p.nombre} title={p.nombre} loading="lazy" />{/if}{/each}
{/snippet}

<div class="chat">
  <ol bind:this={caja} onscroll={() => (abajo = caja.scrollHeight - caja.scrollTop - caja.clientHeight < 60)}>
    {#each chat.lineas as l (l.id)}
      <li class:mencion={l.mencion} class:evento={l.alerta} class:elegida={elegida?.id === l.id}>
        {#if l.respuesta}<small class="respuesta">Le contesta a {l.respuesta}</small>{/if}
        {#if elegir && l.usuario}<button onclick={() => elegir(l)}>{@render contenido(l)}</button>{:else}{@render contenido(l)}{/if}
      </li>
    {:else}
      <li class="vacio">Acá van a aparecer los mensajes del chat.</li>
    {/each}
  </ol>
  {#if !abajo}<button class="principal chico volver" onclick={volver}>Ir a lo último</button>{/if}
</div>

<style>
  .chat { position: relative; min-height: 0; height: 100%; }
  ol { list-style: none; height: 100%; padding: 10px 14px; overflow-y: auto; background: var(--costado); border-radius: 10px; font-size: 17px; line-height: 1.5; }
  li { padding: 3px 8px; overflow-wrap: anywhere; }
  li > button { all: unset; cursor: pointer; display: block; width: 100%; }
  li:has(> button:hover), .elegida { background: var(--bloque); border-radius: 4px; }
  li > button:focus-visible { outline: 2px solid var(--vivo); }
  /* El color que eligió cada uno, aclarado u oscurecido hasta que se lea */
  b { margin-right: 6px; }
  b[style] { color: oklch(from var(--c) max(l, .74) min(c, .17) h); }
  :global([data-tema="claro"]) b[style] { color: oklch(from var(--c) min(l, .5) c h); }
  .emote { height: 28px; vertical-align: middle; margin: 0 2px; }
  .logo, .insignia { height: 18px; vertical-align: -3px; margin-right: 5px; }
  .rol { padding: 0 5px; margin-right: 5px; border-radius: 3px; background: var(--alto); }
  .respuesta { display: block; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .mencion { background: color-mix(in srgb, var(--vivo) 20%, transparent); border-radius: 4px; }
  .evento { color: var(--vivo); font-weight: 600; }
  .volver { position: absolute; bottom: 14px; left: 50%; translate: -50%; }
</style>

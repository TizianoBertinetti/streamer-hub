<script>
  /** Lo último que pasó, siguiendo el final de la lista. */
  let { lineas = [], vacio = "Todavía no pasó nada.", limpiar } = $props();
  // Las marcas con que el motor clasifica cada línea
  const MARCA = /[○△×※] ?/;
  let caja;
  let abajo = true;
  $effect(() => {
    lineas.length;
    lineas.at(-1);
    if (caja && abajo) caja.scrollTop = caja.scrollHeight;
  });
</script>

<div class="registro">
  {#if lineas.length}
    <ol bind:this={caja} onscroll={() => (abajo = caja.scrollHeight - caja.scrollTop - caja.clientHeight < 40)}>
      {#each lineas as linea, i (i)}<li class={{ mal: /[×△]/.test(linea) }}>{linea.replace(MARCA, "")}</li>{/each}
    </ol>
    {#if limpiar}<button class="chico" onclick={limpiar}>Limpiar</button>{/if}
  {:else}
    <small>{vacio}</small>
  {/if}
</div>

<style>
  ol { list-style: none; margin: 0 0 8px; padding: 0; max-height: 220px; overflow-y: auto; color: var(--suave); font-size: 13.5px; }
  .mal { color: var(--aviso); }
  li { padding: 2px 0; overflow-wrap: anywhere; }
</style>

<script>
  /** opciones: [[clave, nombre], …] */
  import { destino, pantalla, pestanas } from "../estado.svelte.js";
  let { opciones, elegida = $bindable(), cambiar } = $props();
  // Al volver a la herramienta se abre donde estaba
  const lugar = `${pantalla.clave} ${opciones.map(([clave]) => clave).join()}`;
  const antes = pestanas.get(lugar);
  if (antes !== undefined && antes !== elegida) {
    elegida = antes;
    cambiar?.(antes);
  }
  $effect(() => {
    if (!opciones.some(([clave]) => clave === destino.pestana)) return;
    elegida = destino.pestana;
    cambiar?.(destino.pestana);
    destino.pestana = null;
  });
  $effect(() => void pestanas.set(lugar, elegida));
</script>

<div role="tablist">
  {#each opciones as [clave, nombre] (clave)}
    <button role="tab" aria-selected={elegida === clave} onclick={() => { elegida = clave; cambiar?.(clave); }}>{nombre}</button>
  {/each}
</div>

<style>
  /* Pestañas de índice: la elegida se apoya en la línea y la corta */
  div { display: flex; align-items: flex-end; gap: 3px; position: sticky; top: 0; z-index: 3; margin: 0 -28px; padding: 2px 28px 0; background: linear-gradient(var(--linea-fuerte), var(--linea-fuerte)) bottom / 100% 1px no-repeat var(--fondo); }
  button, button:active:not(:disabled) { min-width: 100px; min-height: 31px; margin-bottom: 1px; padding: 4px 18px; border: 1px solid var(--linea); border-bottom: 0; background: var(--costado); box-shadow: none; color: var(--suave); }
  button[aria-selected="true"] { min-height: 35px; margin-bottom: 0; background: var(--fondo) !important; border-color: var(--linea-fuerte); box-shadow: inset 0 2px var(--vivo) !important; color: var(--tinta); }
</style>

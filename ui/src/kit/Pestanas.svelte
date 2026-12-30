<script>
  /** opciones: [[clave, nombre], …] */
  let { opciones, elegida = $bindable(), cambiar } = $props();
</script>

<div role="tablist">
  {#each opciones as [clave, nombre] (clave)}
    <button role="tab" aria-selected={elegida === clave} onclick={() => { elegida = clave; cambiar?.(clave); }}>{nombre}</button>
  {/each}
</div>

<style>
  div { display: flex; gap: 22px; border-bottom: 1px solid var(--linea); }
  button { background: none; border: 0; border-radius: 0; padding: 8px 0 10px; color: var(--suave); min-height: 0; }
  button:hover { color: var(--tinta); background: none; }
  button[aria-selected="true"] { color: var(--tinta); font-weight: 650; box-shadow: inset 0 -3px var(--vivo); }
</style>

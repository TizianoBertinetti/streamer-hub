<script>
  /** Prendido o apagado. `cambiar(nuevo)`. */
  let { nombre, ayuda = "", puesta, cambiar, quieta = false } = $props();
</script>

<label class:quieta>
  <input type="checkbox" checked={puesta} disabled={quieta} onchange={(e) => cambiar(e.target.checked)} />
  <span>{nombre}{#if ayuda}<small>{ayuda}</small>{/if}</span>
</label>

<style>
  label { display: flex; gap: 9px; align-items: flex-start; cursor: pointer; }
  .quieta { opacity: .5; cursor: default; }
  small { display: block; }
  input { flex: none; width: 16px; height: 16px; margin: 2px 0 0; cursor: inherit; }
</style>

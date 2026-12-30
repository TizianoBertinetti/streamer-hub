<script>
  /** Prendido o apagado. `cambiar(nuevo)`. */
  let { nombre, ayuda = "", puesta, cambiar, quieta = false } = $props();
</script>

<label class:quieta>
  <input type="checkbox" role="switch" checked={puesta} disabled={quieta} onchange={(e) => cambiar(e.target.checked)} />
  <span>{nombre}{#if ayuda}<small>{ayuda}</small>{/if}</span>
</label>

<style>
  label { display: flex; gap: 12px; align-items: flex-start; cursor: pointer; }
  .quieta { opacity: .5; cursor: default; }
  small { display: block; }
  input { appearance: none; flex: none; width: 36px; height: 20px; margin: 1px 0 0; padding: 0; border: 0; border-radius: 10px; background: var(--linea); position: relative; cursor: inherit; }
  input::after { content: ""; position: absolute; inset: 3px auto 3px 3px; width: 14px; border-radius: 50%; background: var(--tinta); transition: translate .12s; }
  input:checked { background: var(--vivo); }
  input:checked::after { translate: 16px; background: var(--sobre-vivo); }
</style>

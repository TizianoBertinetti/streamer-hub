<script>
  /** Un rótulo con su control al lado. `ayuda` va abajo, chica. */
  let { nombre, ayuda = "", apilado = false, children } = $props();
</script>

<label class:apilado>
  <span>{nombre}</span>
  <div>
    {@render children()}
    {#if ayuda}<small>{ayuda}</small>{/if}
  </div>
</label>

<style>
  label { display: grid; grid-template-columns: minmax(120px, 34%) 1fr; gap: 4px 16px; align-items: baseline; }
  .apilado { grid-template-columns: 1fr; }
  div { min-width: 0; }
  small { display: block; margin-top: 4px; }
</style>

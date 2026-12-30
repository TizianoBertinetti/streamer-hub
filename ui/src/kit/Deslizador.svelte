<script>
  /** Una barra que muestra el valor mientras se arrastra y guarda al soltar. */
  let { valor, min = 0, max = 100, unidad = "%", guardar } = $props();
  let arrastrado = $state(null);
</script>

<div>
  <input type="range" {min} {max} value={valor} oninput={(e) => (arrastrado = Number(e.target.value))} onchange={async (e) => { await guardar(Number(e.target.value)); arrastrado = null; }} />
  <span>{arrastrado ?? valor}{unidad}</span>
</div>

<style>
  div { display: flex; align-items: center; gap: 10px; }
  input { flex: 1; min-width: 0; }
  span { min-width: 42px; text-align: right; font-variant-numeric: tabular-nums; }
</style>

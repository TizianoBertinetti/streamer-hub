<script>
  /** Un botón que pide confirmar en el mismo lugar. */
  let { nombre = "Borrar", seguro = "Sí, borrar", borrar } = $props();
  let preguntando = $state(false);
</script>

{#if preguntando}
  <button class="peligro" onclick={() => { preguntando = false; borrar(); }}>{seguro}</button>
  <button onclick={() => (preguntando = false)}>No</button>
{:else}
  <button onclick={() => (preguntando = true)}>{nombre}</button>
{/if}

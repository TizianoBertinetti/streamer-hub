<script>
  /** Un botón que pide confirmar en el mismo lugar. */
  let { nombre = "Borrar", seguro = "Sí, borrar", borrar, chico = false, disabled = false } = $props();
  let preguntando = $state(false);
</script>

{#if preguntando}
  <button type="button" class={{ peligro: true, chico }} onclick={() => { preguntando = false; borrar(); }}>{seguro}</button>
  <button type="button" class={{ chico }} onclick={() => (preguntando = false)}>No</button>
{:else}
  <button type="button" class={{ chico }} {disabled} onclick={() => (preguntando = true)}>{nombre}</button>
{/if}

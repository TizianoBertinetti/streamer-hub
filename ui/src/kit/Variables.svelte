<script>
  /** Botones que escriben una variable donde está el cursor. `campo` es el input o textarea. */
  let { lista, campo } = $props();
  function insertar(clave) {
    campo.setRangeText(clave, campo.selectionStart, campo.selectionEnd, "end");
    campo.dispatchEvent(new Event("input", { bubbles: true }));
    campo.focus();
  }
</script>

<p>{#each lista as [clave, nombre] (clave)}<button type="button" class="chico" title={clave} onclick={() => insertar(clave)}>{nombre}</button>{/each}</p>

<style>p { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 6px; }</style>

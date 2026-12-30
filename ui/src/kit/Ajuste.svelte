<script>
  /**
   * Un ajuste que se guarda solo al salir del campo o al elegir.
   * tipo: texto | numero | largo | lista | opciones | si
   * `grupo` si el valor vive dentro de otro. `accion` si no es la común («ajuste»).
   */
  import { pantalla, pedir } from "../estado.svelte.js";
  import Campo from "./Campo.svelte";
  import Llave from "./Llave.svelte";

  let { clave, nombre, tipo = "texto", grupo, accion = "ajuste", ajustes, min, max, unidad = "", opciones = [], ejemplo = "", ayuda = "", sugerencias } = $props();

  const origen = $derived(ajustes ?? pantalla.datos?.ajustes ?? {});
  const valor = $derived(grupo ? origen[grupo]?.[clave] : origen[clave]);
  const guardar = (nuevo) => pedir(accion, { clave, grupo, valor: nuevo });

  async function numero(e) {
    const n = Number.parseInt(e.target.value, 10);
    const nuevo = Number.isNaN(n) ? valor : Math.min(max ?? n, Math.max(min ?? n, n));
    if (nuevo !== valor) await guardar(nuevo);
    e.target.value = valor ?? "";
  }
  async function texto(e) {
    const nuevo = e.target.value.trim();
    if (nuevo !== valor) await guardar(nuevo);
  }
  function lista(e) {
    guardar(e.target.value.split(",").map((p) => p.trim()).filter(Boolean));
  }
</script>

{#if tipo === "si"}
  <Llave {nombre} {ayuda} puesta={valor ?? false} cambiar={guardar} />
{:else}
  <Campo {nombre} {ayuda}>
    {#if tipo === "numero"}
      <span class="numero"><input inputmode="numeric" value={valor ?? ""} onchange={numero} /> {unidad}</span>
    {:else if tipo === "opciones"}
      <select value={valor} onchange={(e) => guardar(e.target.value)}>
        {#each opciones as [k, n] (k)}<option value={k}>{n}</option>{/each}
      </select>
    {:else if tipo === "lista"}
      <input value={(valor ?? []).join(", ")} placeholder={ejemplo} onchange={lista} />
    {:else if tipo === "largo"}
      <textarea rows="3" value={valor ?? ""} placeholder={ejemplo} onchange={texto}></textarea>
    {:else}
      <input value={valor ?? ""} placeholder={ejemplo} onchange={texto} list={sugerencias && `lista-${clave}`} />
      {#if sugerencias}<datalist id="lista-{clave}">{#each sugerencias as x (x)}<option value={x}></option>{/each}</datalist>{/if}
    {/if}
  </Campo>
{/if}

<style>
  .numero { display: flex; align-items: baseline; gap: 8px; color: var(--suave); }
  .numero input { width: 84px; }
</style>

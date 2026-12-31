<script>
  /** El último video de varias partes que se armó: dónde quedó y sus capítulos para YouTube. */
  import { avisar, pantalla, pedir } from "../../estado.svelte.js";
  import { reloj } from "./geometria.js";

  const d = $derived(pantalla.datos);
  const v = $derived(d.largo);

  async function copiar() {
    await navigator.clipboard.writeText(v.capitulos);
    avisar("Capítulos copiados: pegalos en la descripción de YouTube");
  }
</script>

{#if v}
  <div class="largo">
    <p><b>{v.nombre}</b>, {reloj(v.segundos)}</p>
    <pre>{v.capitulos}</pre>
    <div class="fila">
      <button class="chico" onclick={() => pedir("abrir_exportados")}>Abrir carpeta</button>
      <button class="chico" onclick={copiar}>Copiar capítulos</button>
      {#if d.youtube.conectado}<button class="chico" disabled={d.exportacion.progreso !== null} onclick={() => pedir("subir_largo")}>Subir a YouTube</button>{/if}
      <button class="chico" onclick={() => pedir("cerrar_largo")}>Cerrar</button>
    </div>
  </div>
{/if}

<style>
  .largo { display: grid; gap: 8px; margin: 10px 0; padding: 12px 14px; background: var(--bloque); border: 1px solid var(--linea-fuerte); }
  p { margin: 0; }
  pre { margin: 0; max-height: 170px; overflow: auto; font: inherit; font-size: 13px; font-variant-numeric: tabular-nums; white-space: pre-wrap; color: var(--suave); }
</style>

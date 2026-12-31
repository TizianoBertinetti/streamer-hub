<script>
  /** Baja con un botón lo que le falte al Clipper: ffmpeg y el reconocimiento de voz. */
  import { pantalla, pedir } from "../../estado.svelte.js";

  const p = $derived(pantalla.datos?.preparar ?? {});
</script>

{#if p.bajando}
  <div class="aviso">
    <p>{p.bajando.texto}… {Math.round(p.bajando.progreso * 100)} %</p>
    <progress value={p.bajando.progreso} max="1"></progress>
    <p class="nota">Podés seguir usando la app mientras baja.</p>
  </div>
{:else if !p.ffmpeg || !p.voz}
  <div class="aviso" class:falta={!p.ffmpeg}>
    <p>
      {#if !p.ffmpeg}<b>Falta ffmpeg.</b> Sin él no se puede cortar ni exportar.{p.voz ? "" : " También falta el reconocimiento de voz, que hace los subtítulos y elige mejor los clips."}
      {:else}<b>Falta el reconocimiento de voz.</b> Hace los subtítulos, elige mejor los clips y les propone un nombre. Corre en tu compu, sin mandar nada.{/if}
    </p>
    {#if p.error}<p class="alerta">{p.error}</p>{/if}
    <div class="fila">
      <button class={{ principal: !p.ffmpeg }} onclick={() => pedir("preparar")}>{p.error ? "Probar de nuevo" : "Preparar el Clipper"}</button>
      <span class="nota">Baja unos {p.mb} MB, una sola vez.</span>
    </div>
  </div>
{/if}

<style>
  .aviso { display: grid; gap: 8px; margin-bottom: 14px; padding: 12px 14px; background: var(--bloque); border: 1px solid var(--linea-fuerte); }
  .aviso p { margin: 0; }
  .falta { border-left: 4px solid var(--vivo); }
  progress { width: 100%; height: 8px; }
</style>

<script>
  /** Música, efectos, pitido y volumen. */
  import { pantalla, pedir } from "../../estado.svelte.js";
  import Ajuste from "../../kit/Ajuste.svelte";
  import Campo from "../../kit/Campo.svelte";

  let { clip, posicion } = $props();
  const d = $derived(pantalla.datos);
  const musica = $derived(clip.edit?.music?.file ? clip.edit.music : null);
  const nombre = $derived(musica?.file.split(/[\\/]/).pop());
  const pitidos = $derived((d.editor.lineas ?? []).flatMap((l) => l.palabras).filter((p) => p.pitido).length);
</script>

<h2>Efectos de sonido</h2>
<p class="nota">Tocá uno para ponerlo donde está el video. Después se corre en la línea de tiempo.</p>
<div class="sonidos">
  {#each d.opciones.sonidos as [k, n] (k)}<button class="chico" onclick={() => pedir("agregar_sonido", { clave: k, en: posicion })}>{n}</button>{/each}
  <button class="chico" onclick={() => pedir("elegir_sonido", { en: posicion })}>Un archivo tuyo…</button>
</div>

<h2>Música de fondo</h2>
<div class="fila">
  <button onclick={() => pedir("elegir_musica")}>{musica ? "Cambiar música…" : "Elegir música…"}</button>
  {#if musica}<button class="chico" onclick={() => pedir("quitar_bloque", { lista: "music", indice: 0 })}>Quitar</button>{/if}
</div>
{#if musica}
  <p class={d.editor.musica_existe ? "nota" : "alerta"}>{d.editor.musica_existe ? nombre : `No encuentro ${nombre}`}</p>
  <Campo nombre="Volumen">
    <input type="range" min="0" max="1" step="0.01" value={musica.volume ?? 0.25} onchange={(e) => pedir("volumen_musica", { volumen: Number(e.target.value) })} />
  </Campo>
  <p class="nota">Baja sola cuando alguien habla. Eso se escucha en el video exportado.</p>
{/if}

<h2>Malas palabras</h2>
<Ajuste tipo="si" grupo="editor" clave="censor" nombre="Taparlas con un pitido" ayuda="También se tapan en los subtítulos. Necesita el clip transcripto." />
{#if d.ajustes.editor?.censor}
  <Ajuste tipo="lista" grupo="editor" clave="bad_words" nombre="Cuáles" ayuda="Separadas por comas. Con * al final entran las que empiezan así." />
{/if}
{#if pitidos}<p class="nota">{pitidos === 1 ? "Hay 1 palabra tapada" : `Hay ${pitidos} palabras tapadas`} en este clip.</p>{/if}
<p class="nota">Para tapar una sola, tocala en Subtítulos y elegí Pitido.</p>

<h2>Volumen</h2>
<Ajuste tipo="si" grupo="editor" clave="norm" nombre="Volumen parejo" />
<Ajuste tipo="si" grupo="editor" clave="fade" nombre="El sonido entra y sale suave" />

<style>
  .sonidos { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; }
</style>

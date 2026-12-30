<script>
  /** Cómo sale y a dónde va. */
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { pantalla, pedir } from "../../estado.svelte.js";
  import Ajuste from "../../kit/Ajuste.svelte";

  let { clip, posicion, faltaCamara, final } = $props();
  const d = $derived(pantalla.datos);
  const ed = $derived(d.editor);
</script>

{#if faltaCamara}<p class="alerta">Falta marcar la cámara en Formato. Mientras tanto sale el recorte del centro.</p>{/if}
<p>Va a durar <b>{final}</b>.</p>
<Ajuste tipo="opciones" grupo="editor" clave="quality" nombre="Calidad" opciones={[["alta", "Alta"], ["media", "Media"]]} />
<div class="fila">
  <button class="principal" onclick={() => pedir("exportar", { ids: [clip.id] })}>Exportar</button>
  {#if d.youtube.conectado}
    <button onclick={() => pedir("exportar", { ids: [clip.id], subir: true })}>Subir a YouTube</button>
    {#if clip.exportaciones?.[0]?.file}<button onclick={() => pedir("subir_exportado", { id: clip.id })}>Subir lo exportado</button>{/if}
  {/if}
  <button onclick={() => pedir("abrir_exportados")}>Abrir carpeta</button>
</div>
{#if d.exportacion.progreso !== null}
  <progress value={d.exportacion.progreso} max="1"></progress>
  <div class="fila"><button class="chico" onclick={() => pedir("cancelar_exportacion")}>Cancelar</button></div>
{/if}
{#if d.exportacion.estado}<p class={d.exportacion.estado.bien ? "nota" : "alerta"}>{d.exportacion.estado.texto}</p>{/if}

<h2>Un cuadro exportado</h2>
<p class="nota">Hecho con el mismo programa que arma el video: sirve para ver el chat y los textos tal cual salen.</p>
<div class="fila"><button class="chico" onclick={() => pedir("pedir_vista_previa", { en: posicion })}>Ver el momento actual</button></div>
{#if ed.vista_previa}
  <img src={`${convertFileSrc(ed.vista_previa)}?v=${ed.vista_version}`} alt="Cuadro exportado" />
{:else}
  <p class="nota">Armando la vista previa…</p>
{/if}

<style>
  progress { width: 100%; height: 8px; }
  img { max-width: 100%; max-height: 420px; border: 1px solid var(--linea); }
</style>

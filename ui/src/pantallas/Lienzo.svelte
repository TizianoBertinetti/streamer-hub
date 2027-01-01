<script>
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { app, avisar, pedir } from "../estado.svelte.js";

  let marco = $state();
  let guardado = $state("");
  const base = $derived(app.links?.canvas);

  // El editor es la página del lienzo: manda los cambios por mensajes y acá se guardan
  onMount(() => {
    const oir = async (e) => {
      if (e.source !== marco?.contentWindow || !base || e.origin !== new URL(base).origin) return;
      const contestar = (datos) => marco.contentWindow.postMessage(datos, e.origin);
      const pedido = JSON.parse(e.data);
      if (pedido.type === "save") {
        const bien = (await pedir("guardar", { escena: pedido.scene })) !== undefined;
        guardado = bien ? "Guardado" : "Sin guardar";
        if (!bien) contestar({ type: "failed", reason: "No se pudo guardar" });
      } else if (pedido.type === "pick_image") {
        try {
          const archivo = await invoke("imagen_lienzo");
          contestar(archivo ? { type: "picked", file: archivo } : { type: "failed", reason: "" });
        } catch (err) {
          avisar(String(err), true);
          contestar({ type: "failed", reason: String(err) });
        }
      }
    };
    addEventListener("message", oir);
    return () => removeEventListener("message", oir);
  });
</script>

<div class="lienzo">
<p class="nota">Agregá los overlays que quieras y arrastralos: los cambios llegan a OBS al instante. Supr borra, Ctrl+D duplica y Ctrl+Z deshace. En OBS, la fuente va en 1920×1080. {#if guardado}<b>{guardado}.</b>{/if}</p>
{#if app.servidor && base}<iframe bind:this={marco} src="{base}?edit=1" title="Editor del lienzo"></iframe>{:else}<p class="vacio">Esperando al servidor local.</p>{/if}
</div>

<style>
  .lienzo { display: grid; grid-template-rows: auto minmax(0, 1fr); gap: 12px; min-height: 0; }
  .nota { max-width: none; }
  iframe { width: 100%; height: 100%; border: 0; background: var(--costado); }
</style>

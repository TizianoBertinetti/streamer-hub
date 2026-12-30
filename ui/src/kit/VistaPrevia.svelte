<script>
  /** Cómo sale en OBS, al costado de la herramienta. */
  import { app, pedir } from "../estado.svelte.js";
  import { herramienta } from "../herramientas.js";

  let { clave } = $props();
  const CON_MUESTRA = ["alerts", "multichat", "emotes", "nowplaying", "subathon", "community", "chaos", "kickplays", "casino", "videoshare", "aichar"];
  let elegido = $state("multichat");
  let sonido = $state(false);
  let ancho = $state(400);
  const id = $derived(clave === "temas" ? elegido : clave === "chat" ? "multichat" : herramienta(clave).obs);
  const src = $derived(id === "alerts" ? app.links[id] : `${app.links[id]}?preview=1${id === "aichar" && sonido ? "&sound=1" : ""}`);
</script>

<aside>
  <h2>Así sale en OBS</h2>
  {#if clave === "temas"}
    <select bind:value={elegido} aria-label="Qué overlay mirar">
      {#each CON_MUESTRA as k (k)}<option value={k}>{app.nombres[k]}</option>{/each}
    </select>
  {/if}
  {#if clave === "personajes"}<label class="fila"><input type="checkbox" bind:checked={sonido} /> Con sonido (apagalo si tenés OBS abierto)</label>{/if}
  <div class="marco" bind:clientWidth={ancho}><iframe {src} title="Vista previa" style:scale={ancho / 1280}></iframe></div>
  {#if clave === "alertas"}<button onclick={() => pedir("probar", { tipo: "sub", plataforma: "twitch", usuario: "ViewerEstrella", cantidad: 5, mensaje: "" }, "Alerta enviada")}>Probar una alerta</button>{/if}
  {#if clave === "temas" && elegido === "alerts"}<button onclick={() => pedir("probar_alerta", {}, "Alerta enviada")}>Probar una alerta</button>{/if}
</aside>

<style>
  aside { width: 420px; flex: none; padding: 20px; background: var(--costado); display: grid; gap: 12px; align-content: start; overflow-y: auto; }
  .marco { aspect-ratio: 16 / 9; overflow: hidden; border-radius: 6px; background: repeating-conic-gradient(var(--alto) 0 25%, var(--bloque) 0 50%) 0 0 / 24px 24px; }
  /* Con otro esquema de color que el de la página, el navegador le pinta un fondo blanco */
  iframe { color-scheme: light; width: 1280px; height: 720px; border: 0; transform-origin: 0 0; }
</style>

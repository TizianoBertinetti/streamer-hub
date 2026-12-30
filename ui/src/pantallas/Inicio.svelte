<script>
  import { invoke } from "@tauri-apps/api/core";
  import { abrir, app, avisar, pantalla } from "../estado.svelte.js";
  import { herramienta, PLATAFORMAS } from "../herramientas.js";
  import Campo from "../kit/Campo.svelte";
  import Escribir from "../kit/Escribir.svelte";
  import Lineas from "../kit/Lineas.svelte";
  import Registro from "../kit/Registro.svelte";

  const d = $derived(pantalla.datos);
  let cuentas = $state({ kick: "", tiktok: "", twitch: "", youtube: "" });
  /** Las que están prendidas pero les falta algo para andar. */
  const trabadas = $derived(Object.entries(app.herramientas).filter(([, [tipo]]) => tipo === "aviso" || tipo === "error"));

  async function pedirA(clave, accion, datos) {
    try {
      return await invoke("pedir", { clave, accion, datos });
    } catch (e) {
      avisar(String(e), true);
    }
  }
</script>

{#if d.bienvenida}
  <form class="ficha bienvenida" onsubmit={(e) => { e.preventDefault(); pedirA("chat", "cuentas", { ...cuentas }); }}>
    <h2>¿En qué canal transmitís?</h2>
    <p class="nota">Escribí tu usuario en las plataformas que uses. Con eso ya ves el chat acá, y después lo sumás a OBS desde «Chat».</p>
    {#each PLATAFORMAS as [clave, nombre] (clave)}
      <Campo {nombre}><input bind:value={cuentas[clave]} placeholder={clave === "youtube" ? "@canal o ID del canal" : "tu usuario"} /></Campo>
    {/each}
    <footer><button class="principal">Conectar</button></footer>
  </form>
{:else}
  <div class="mesa">
    <div class="charla">
      <Lineas />
      {#if d.puede_escribir}<Escribir />{/if}
    </div>
    <aside>
      <section>
        <h2>Tus botones</h2>
        {#if d.botones.length}
          <div class="botones">
            {#each d.botones as b (b.id)}
              <button aria-pressed={b.on ?? undefined} onclick={() => pedirA("deck", "pulsar", { id: b.id })}>{b.nombre}{#if b.on != null}<small>{b.on ? "Prendido" : "Apagado"}</small>{/if}</button>
            {/each}
          </div>
        {:else}
          <p class="nota">Cambiá de escena o silenciá todo desde acá.</p>
          <button onclick={() => abrir("deck")}>Armar botones</button>
        {/if}
      </section>
      <section>
        <h2>Últimos eventos</h2>
        <ul class="eventos">
          {#each d.eventos.slice(0, 8) as e, i (i)}
            <li><small>{e.hora}</small>{e.texto}</li>
          {:else}
            <li class="vacio">Acá aparecen los follows, subs, regalos y raids.</li>
          {/each}
        </ul>
      </section>
      {#if trabadas.length || d.faltan.length || app.problemas?.length}
        <section>
          <h2>Para revisar</h2>
          {#each app.problemas ?? [] as p (p)}<p class="alerta">{p}</p>{/each}
          <ul class="estados">
            {#each trabadas as [clave, [tipo, texto]] (clave)}
              <li><button onclick={() => abrir(clave)}><i class={tipo}></i>{herramienta(clave).nombre}<small>{texto}</small></button></li>
            {/each}
          </ul>
          {#each d.faltan as f (f.nombre)}
            <details><summary>{f.nombre}: {f.falta.toLowerCase()}</summary><p class="nota">{f.ayuda}</p></details>
          {/each}
        </section>
      {/if}
      <details>
        <summary>Registro de conexiones</summary>
        <Registro lineas={d.registro} />
      </details>
    </aside>
  </div>
{/if}

<style>
  .bienvenida { max-width: 560px; align-self: start; }
  .mesa { display: grid; grid-template-columns: minmax(0, 1fr) 320px; gap: 24px; height: 100%; min-height: 0; }
  .charla { display: grid; grid-template-rows: minmax(0, 1fr) auto; gap: 12px; min-height: 0; }
  aside { display: grid; gap: 24px; align-content: start; overflow-y: auto; min-height: 0; padding: 2px; }
  .botones { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .botones button { min-height: 58px; font-weight: 650; line-height: 1.2; }
  .botones small { display: block; }
  .botones button[aria-pressed="true"] { background: color-mix(in srgb, var(--bien) 26%, var(--bloque)); box-shadow: inset 0 0 0 1.5px var(--bien); }
  .botones button[aria-pressed="true"] small { color: var(--bien); }
  .eventos { list-style: none; padding: 0; display: grid; gap: 6px; }
  .eventos small { display: inline-block; width: 46px; }
  .estados { list-style: none; padding: 0; }
  .estados button { display: flex; align-items: center; gap: 10px; width: 100%; background: none; padding: 6px 8px; text-align: left; }
  .estados button:hover { background: var(--bloque); }
  .estados small { margin-left: auto; }
  summary { cursor: pointer; padding: 4px 0; color: var(--suave); }
  details p { padding: 4px 0 8px; }
</style>

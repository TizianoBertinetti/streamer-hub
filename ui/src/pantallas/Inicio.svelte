<script module>
  const PRUEBA = { tipo: "sub", plataforma: "kick", usuario: "ViewerEstrella", cantidad: 5, mensaje: "" };
  /** Lo hecho de los primeros pasos: sigue tildado al ir a otra herramienta y volver. */
  const copiado = $state({ chat: false, alertas: false, probada: false });
</script>

<script>
  import { abrir, app, irA, pantalla, pedirA } from "../estado.svelte.js";
  import { herramienta, PLATAFORMAS } from "../herramientas.js";
  import Campo from "../kit/Campo.svelte";
  import ChatVivo from "../kit/ChatVivo.svelte";
  import Registro from "../kit/Registro.svelte";

  const d = $derived(pantalla.datos);
  const j = $derived(d.en_juego);
  let cuentas = $state({ kick: "", tiktok: "", twitch: "", youtube: "" });
  /** Las que están prendidas pero les falta algo para andar. */
  const trabadas = $derived(Object.entries(app.herramientas).filter(([, [tipo]]) => tipo === "aviso" || tipo === "error"));
  async function copiar(clave) {
    if ((await pedirA("general", "copiar_link", { id: herramienta(clave).obs }, "Link copiado")) !== undefined) copiado[clave] = true;
  }
  async function probar() {
    if ((await pedirA("alertas", "probar", PRUEBA, "Alerta de prueba enviada")) !== undefined) copiado.probada = true;
  }
  async function empezar(e) {
    e.preventDefault();
    if ((await pedirA("chat", "cuentas", { ...cuentas })) !== undefined) await pedirA("general", "primeros_pasos", { valor: true });
  }
  const hayJuego = $derived(Object.values(j).some(Boolean));
  const reloj = (s) => [Math.floor(s / 3600), Math.floor(s / 60) % 60, Math.floor(s) % 60].map((n) => String(n).padStart(2, "0")).join(":");
</script>

{#snippet paso(hecho, titulo, texto, botones)}
  <li class={{ hecho }}>
    <b>{titulo}</b>
    {#if !hecho}<p class="nota">{texto}</p>{/if}
    <div class="fila">{#each botones as [nombre, accion] (nombre)}<button class="chico" onclick={accion}>{nombre}</button>{/each}</div>
  </li>
{/snippet}

{#snippet votacion(v)}
  <p><b>{v.pregunta}</b> <small>{v.estado === "open" ? `Quedan ${v.quedan} s` : "Votos cerrados"}</small></p>
  <ul class="votos">
    {#each v.opciones as o, i (i)}
      {@const n = v.votos[i] ?? 0}
      <li><i style:width="{(n / Math.max(1, v.total_votos)) * 100}%"></i><span>{i + 1}. {o}</span><b>{n}</b></li>
    {/each}
  </ul>
{/snippet}

{#if d.bienvenida}
  <form class="ficha bienvenida" onsubmit={empezar}>
    <h2>¿En qué canal transmitís?</h2>
    <p class="nota">Escribí tu usuario en las plataformas que uses. Con eso ya ves el chat acá. Después te digo cómo llevarlo a OBS.</p>
    {#each PLATAFORMAS as [clave, nombre] (clave)}
      <Campo {nombre}><input bind:value={cuentas[clave]} placeholder={clave === "youtube" ? "@canal o ID del canal" : "tu usuario"} /></Campo>
    {/each}
    <footer><button class="principal">Conectar</button></footer>
  </form>
{:else}
  <div class="mesa">
    <ChatVivo />
    <aside>
      {#if d.primeros_pasos}
        <section>
          <div class="cabecera"><h2>Primeros pasos</h2><button class="chico" onclick={() => pedirA("general", "primeros_pasos", { valor: false })}>Cerrar</button></div>
          <ol class="pasos">
            {@render paso(copiado.chat, "Llevá el chat a OBS", "Copiá el link. En OBS, en Fuentes, tocá + y elegí Navegador. Pegalo en URL y poné 1920 de ancho y 1080 de alto.", [["Copiar link", () => copiar("chat")]])}
            {@render paso(copiado.alertas && copiado.probada, "Sumá las alertas y probalas", "Agregá otra fuente Navegador igual, con este link, y mandá una de prueba.", [["Copiar link", () => copiar("alertas")], ["Mandar una de prueba", probar]])}
            {@render paso(app.obs, "Conectá OBS para usar los botones", "Es opcional: deja cambiar de escena o silenciar desde acá.", app.obs ? [] : [["Conectar OBS", () => irA("deck", "ajustes")]])}
          </ol>
        </section>
      {/if}
      <section>
        <div class="cabecera"><h2>Tus botones</h2><button class="chico" onclick={() => abrir("deck")}>{d.botones.length ? "Editar" : "Armar"}</button></div>
        {#if d.botones.length}
          <div class="botones">
            {#each d.botones as b (b.id)}
              <button class:prendido={b.on} onclick={() => pedirA("deck", "pulsar", { id: b.id })}>{b.nombre}{#if b.on != null}<small>{b.on ? "Prendido" : "Apagado"}</small>{/if}</button>
            {/each}
          </div>
        {:else}
          <p class="nota">Cambiá de escena, silenciá todo o prendé herramientas desde acá.</p>
        {/if}
      </section>
      {#if hayJuego}
        <section>
          <h2>En juego</h2>
          {#if j.encuesta}
            {@render votacion(j.encuesta)}
            <div class="fila"><button class="chico" onclick={() => pedirA("comunidad", "cerrar_encuesta")}>Cerrar encuesta</button></div>
          {/if}
          {#if j.prediccion}
            {@render votacion(j.prediccion)}
            <div class="fila">
              {#if j.prediccion.estado === "open"}<button class="chico" onclick={() => pedirA("comunidad", "cerrar_votos")}>Cerrar votos</button>
              {:else}{#each j.prediccion.opciones as o, i (i)}<button class="chico" onclick={() => pedirA("comunidad", "resolver_prediccion", { ganador: i })}>Ganó: {o}</button>{/each}{/if}
            </div>
          {/if}
          {#if j.extensible}
            <div class="fila"><span class="reloj">{reloj(j.extensible.restante)}</span><small>Extensible</small>
              <button class="chico" onclick={() => pedirA("extensible", "pausar")}>{j.extensible.estado === "paused" ? "Seguir" : "Pausar"}</button></div>
          {/if}
          {#if j.sorteo}
            <div class="fila"><span><b>Sorteo abierto:</b> {j.sorteo.anotados} {j.sorteo.anotados === 1 ? "persona" : "personas"} con {j.sorteo.palabra}</span>
              <button class="chico" onclick={() => pedirA("puntos", "cerrar_sorteo")}>Cerrar</button></div>
          {/if}
          {#each ["chaos", "kickplays", "clipper"] as clave (clave)}
            {#if j[clave]}
              <div class="fila"><i class="bien"></i><button class="enlace" onclick={() => abrir(clave)}>{herramienta(clave).nombre}</button><small>{j[clave]}</small>
                {#if clave === "clipper"}<button class="chico" onclick={() => pedirA("clipper", "clip_ahora", {}, "Momento marcado")}>Clip ahora</button>{/if}</div>
            {/if}
          {/each}
        </section>
      {/if}
      {#if trabadas.length || d.faltan.length || app.problemas?.length}
        <section>
          <h2>Para revisar</h2>
          {#each app.problemas ?? [] as p (p)}<p class="alerta">{p}</p>{/each}
          {#each trabadas as [clave, [tipo, texto]] (clave)}
            <div class="fila"><i class={tipo}></i><button class="enlace" onclick={() => abrir(clave)}>{herramienta(clave).nombre}</button><small>{texto}</small></div>
          {/each}
          {#each d.faltan as f (f.nombre)}
            <details><summary>{f.nombre}: {f.falta.toLowerCase()}</summary><p class="nota">{f.ayuda}</p></details>
          {/each}
        </section>
      {/if}
      <section>
        <h2>Últimos eventos</h2>
        <ul class="eventos">
          {#each d.eventos.slice(0, 10) as e, i (i)}
            <li><small>{e.hora}</small><span>{e.texto}</span></li>
          {:else}
            <li class="vacio">Acá aparecen los follows, subs, regalos y raids.</li>
          {/each}
        </ul>
      </section>
      <details>
        <summary>Registro de conexiones</summary>
        <Registro lineas={d.registro} />
      </details>
    </aside>
  </div>
{/if}

<style>
  .pasos { padding-left: 20px; display: grid; gap: 12px; }
  .pasos .nota { margin: 2px 0 6px; }
  .pasos .hecho > b { color: var(--bien); }
  .pasos .hecho > b::after { content: " (hecho)"; font-weight: 400; }
  .bienvenida { max-width: 560px; align-self: start; }
  .mesa { display: grid; grid-template-columns: minmax(0, 1fr) minmax(280px, 34%); gap: 16px; height: 100%; min-height: 0; }
  aside { display: grid; gap: 14px; align-content: start; overflow-y: auto; min-height: 0; }
  .botones { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .botones button { min-height: 52px; font-weight: 700; line-height: 1.2; }
  .botones small { display: block; font-weight: 400; }
  .prendido { background: var(--bien-fondo); border-color: var(--bien); box-shadow: inset 0 -2px var(--bien); }
  .prendido small { color: var(--bien); }
  .votos { list-style: none; padding: 0; display: grid; gap: 4px; }
  .votos li { position: relative; display: flex; justify-content: space-between; padding: 3px 8px; border: 1px solid var(--linea); background: var(--campo); }
  .votos i { position: absolute; inset: 0 auto 0 0; background: var(--elegido); }
  .votos :is(span, b) { position: relative; }
  .reloj { font: 24px var(--titulos); font-variant-numeric: lining-nums tabular-nums; }
  .eventos { list-style: none; padding: 0; display: grid; gap: 5px; }
  .eventos li { display: flex; gap: 10px; }
  .enlace, .enlace:active:not(:disabled) { min-height: 0; padding: 0; border: 0; background: none; box-shadow: none; text-decoration: underline; text-decoration-color: var(--linea-fuerte); text-underline-offset: 3px; }
  .enlace:hover { text-decoration-color: currentColor; }
  .fila > .chico { margin-left: auto; }
  .fila > .chico + .chico, .fila > .chico:first-child { margin-left: 0; }
  summary { cursor: pointer; padding: 2px 0; color: var(--suave); }
  details p { padding: 4px 0 8px; }
</style>

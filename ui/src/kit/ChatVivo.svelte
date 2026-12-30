<script>
  /** El chat con lo necesario para escribir y moderar. */
  import { invoke } from "@tauri-apps/api/core";
  import { irA, pantalla, pedirA } from "../estado.svelte.js";
  import Borrar from "./Borrar.svelte";
  import Escribir from "./Escribir.svelte";
  import Lineas from "./Lineas.svelte";

  const c = $derived(pantalla.datos.charla);
  let elegida = $state(null);
  const moderar = async (accion, hecho) => {
    const { usuario, nombre } = elegida;
    if ((await pedirA("chat", accion, { usuario, nombre }, hecho)) !== undefined) elegida = null;
  };
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && (elegida = null)} />

<div class="charla">
  <div class="cabecera">
    <h2>Chat en vivo</h2>
    <button class="chico" title="El chat en una ventana chica, siempre a la vista" onclick={() => invoke("flotante")}>Ventana flotante</button>
  </div>
  <Lineas elegir={c.lista ? (l) => (elegida = elegida?.id === l.id ? null : l) : undefined} {elegida} />
  {#if elegida && c.lista}
    <div class="fila">
      <b>{elegida.nombre}</b>
      <button onclick={() => moderar("suspender", `${elegida.nombre}: suspendido 10 minutos`)}>Suspender 10 minutos</button>
      {#key elegida.id}<Borrar nombre="Banear" seguro="Sí, banear a {elegida.nombre}" borrar={() => moderar("banear", `${elegida.nombre}: baneado`)} />{/key}
      <button onclick={() => moderar("perdonar", `${elegida.nombre}: sin ban`)}>Quitar el ban</button>
      <button onclick={() => (elegida = null)}>Cancelar</button>
    </div>
  {:else if c.lista}
    <Escribir maximo={c.maximo} enviando={c.enviando} />
  {:else}
    <div class="fila">
      <small>{c.ajeno ? "Es el chat de otro canal: comandos, puntos y moderación quedan en pausa." : c.conectada ? "Esperando a que el chat conecte con tu canal de Kick." : "Para escribir y moderar hace falta tu cuenta de Kick."}</small>
      {#if !c.ajeno && !c.conectada}<button class="chico" onclick={() => irA("chat", "kick")}>Conectar Kick</button>{/if}
    </div>
  {/if}
  {#each ["moderar", "enviar"] as parte (parte)}
    {#if c.resultado[parte]?.bien === false}<p class="alerta">{c.resultado[parte].texto}</p>{/if}
  {/each}
</div>

<style>
  .charla { display: flex; flex-direction: column; gap: 10px; height: 100%; min-height: 0; padding: 0 14px 12px; background: var(--bloque); border: 1px solid var(--linea); }
  .charla > :global(.chat) { flex: 1; }
</style>

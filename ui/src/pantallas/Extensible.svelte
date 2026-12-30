<script>
  import { pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const POSICIONES = [
    ["top-right", "Arriba a la derecha"],
    ["top-left", "Arriba a la izquierda"],
    ["bottom-right", "Abajo a la derecha"],
    ["bottom-left", "Abajo a la izquierda"],
    ["top", "Arriba al centro"],
    ["bottom", "Abajo al centro"],
  ];
  const ESTILOS = [["paper", "Papel"], ["lacquer", "Laca"], ["minimal", "Mínimo"]];

  const d = $derived(pantalla.datos);
  let pestana = $state("vivo");
  let minutos = $state(5);
  let canjeTitulo = $state("");
  let canjeSegundos = $state(60);

  function fmtTiempo(segundos) {
    const total = Math.max(0, Math.floor((segundos ?? 0) + 0.999));
    const h = Math.floor(total / 3600);
    const m = Math.floor((total % 3600) / 60);
    const s = total % 60;
    const mm = String(m).padStart(2, "0");
    const ss = String(s).padStart(2, "0");
    return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
  }

  function fmtCantidad(segundos) {
    const n = segundos ?? 0;
    const signo = n < 0 ? "-" : "";
    const total = Math.abs(Math.trunc(n));
    const h = Math.floor(total / 3600);
    const m = Math.floor((total % 3600) / 60);
    const s = total % 60;
    const partes = [];
    if (h > 0) partes.push(`${h} h`);
    if (m > 0) partes.push(`${m} min`);
    if (s > 0) partes.push(`${s} s`);
    return partes.length ? `${signo}${partes.join(" ")}` : "0 s";
  }

  async function ajustarMano(accion) {
    const n = Number.parseInt(minutos, 10);
    minutos = Number.isNaN(n) ? 5 : Math.min(600, Math.max(1, n));
    await pedir(accion, { minutos }, `${accion === "sumar" ? "Sumaste" : "Restaste"} ${minutos} min`);
  }

  async function agregarCanje(e) {
    e.preventDefault();
    const s = Number.parseInt(canjeSegundos, 10);
    if ((await pedir("agregar_canje", { titulo: canjeTitulo, segundos: Number.isNaN(s) ? 60 : s }, "Canje agregado")) !== undefined) {
      canjeTitulo = "";
    }
  }
</script>

<Pestanas opciones={[["vivo", "En vivo"], ["tiempos", "Tiempos"], ["ajustes", "Ajustes"]]} bind:elegida={pestana} />

{#if pestana === "vivo"}
  <div class="dos">
    <section>
      <p class="reloj" class:pausa={d.estado === "paused"} class:apagado={d.estado !== "running" && d.estado !== "paused"}>
        {fmtTiempo(d.restante)}
      </p>
      <p class="nota">
        {#if d.estado === "idle"}
          Sin empezar: tocá «Empezar» para arrancar con el tiempo base.
        {:else}
          {d.estado === "paused" ? "En pausa. " : d.activo ? "" : "Terminado. "}Sumado: {fmtCantidad(d.sumado)}. Follows que sumaron: {d.follows}
        {/if}
      </p>

      <div class="fila">
        {#if d.activo}
          <Borrar nombre="Empezar de nuevo" seguro="Sí, empezar de cero" borrar={() => pedir("empezar", {}, "Extensible iniciado")} />
        {:else}
          <button class="principal" onclick={() => pedir("empezar", {}, "Extensible iniciado")}>
            {d.estado === "idle" ? "Empezar" : "Empezar de nuevo"}
          </button>
        {/if}
        {#if d.activo}
          <button onclick={() => pedir("pausar")}>
            {d.estado === "paused" ? "Reanudar" : "Pausar"}
          </button>
        {/if}
        {#if d.estado !== "idle"}
          <Borrar nombre="Poner en cero" seguro="Sí, poner en cero" borrar={() => pedir("reiniciar", {}, "Contador en cero")} />
        {/if}
      </div>
      <p class="nota">«Empezar» arranca con el tiempo base y olvida los follows del extensible anterior.</p>

      <h2>Sumar o restar a mano</h2>
      <div class="fila">
        <input class="corto" type="number" min="1" max="600" bind:value={minutos} />
        <span>min</span>
        <button disabled={!d.activo} onclick={() => ajustarMano("sumar")}>Sumar</button>
        <button disabled={!d.activo} onclick={() => ajustarMano("restar")}>Restar</button>
      </div>
      <p class="nota">{d.activo ? "Lo que sumás a mano no respeta el tope." : "Se puede cuando el contador está andando."}</p>
    </section>

    <section>
      <h2>Registro</h2>
      <Registro lineas={d.registro} vacio="Acá aparece cada evento que sume o reste tiempo." limpiar={() => pedir("limpiar")} />
    </section>
  </div>
{:else if pestana === "tiempos"}
  <div class="dos">
    <section class="angosta">
      <h2>Tiempo base</h2>
      <Ajuste tipo="numero" clave="base_minutes" nombre="Arranca con" min={1} max={10000} unidad="min" />
      <Ajuste tipo="numero" clave="cap_minutes" nombre="Tope" min={0} max={100000} unidad="min (0 = sin tope)" ayuda="El contador no pasa del tope aunque sigan llegando eventos." />

      <h2>Cuánto suma cada evento</h2>
      <Ajuste tipo="numero" clave="follow" nombre="Follow" min={0} max={36000} unidad="s" ayuda="Una sola vez por persona: si deja de seguir y vuelve a seguir, no suma de nuevo." />
      <Ajuste tipo="numero" clave="sub" nombre="Sub o resub" min={0} max={36000} unidad="s" />
      <Ajuste tipo="numero" clave="gift" nombre="Sub regalada" min={0} max={36000} unidad="s por cada una" />
      <Ajuste tipo="numero" clave="raid" nombre="Raid" min={0} max={36000} unidad="s" />
      <Ajuste tipo="numero" clave="raid_viewer" nombre="Por espectador de la raid" min={0} max={3600} unidad="s" />
    </section>

    <section>
      <h2>Canjes de puntos de Kick</h2>
      <ul class="lista">
        {#each d.ajustes.rewards ?? [] as canje, i (i)}
          <li class="canje">
            <b>{canje.title}</b>
            <span>{fmtCantidad(canje.seconds)}</span>
            <Borrar chico nombre="Quitar" seguro="Sí, quitar" borrar={() => pedir("quitar_canje", { indice: i })} />
          </li>
        {:else}
          <li class="vacio">Todavía no hay canjes configurados.</li>
        {/each}
      </ul>
      <form class="fila" onsubmit={agregarCanje}>
        <input bind:value={canjeTitulo} placeholder="Nombre del canje en Kick" />
        <input class="corto" type="number" min="1" max="36000" bind:value={canjeSegundos} />
        <span>s</span>
        <button disabled={!canjeTitulo.trim()}>Agregar</button>
      </form>
      <p class="nota">Escribí el nombre del canje tal como está en Kick (no importan mayúsculas). Cada vez que alguien lo canjea, suma ese tiempo.</p>
    </section>
  </div>
{:else}
  <section class="angosta">
    <Ajuste clave="title" nombre="Rótulo" ejemplo="Extensible" />
    <Ajuste tipo="opciones" clave="style" nombre="Estilo" opciones={ESTILOS} />
    <Ajuste tipo="opciones" clave="position" nombre="Lugar" opciones={POSICIONES} />
    <Ajuste tipo="si" clave="show_added" nombre="Mostrar «+30 s» con cada evento, con quién lo sumó" />
  </section>
{/if}

<style>
  .reloj { font: 3.2rem/1.05 var(--titulos); margin: 0 0 8px; font-variant-numeric: lining-nums tabular-nums; }
  .pausa { color: var(--aviso); }
  .apagado { color: var(--suave); }
  .fila > .corto { flex: none; width: 84px; min-width: 0; }
  .canje { display: flex; align-items: center; gap: 12px; padding: 6px 0; border-bottom: 1px solid var(--linea); }
  .canje b { flex: 1; }
  .canje span { color: var(--suave); }
</style>

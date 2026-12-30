<script>
  import { app, avisar, pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Campo from "../kit/Campo.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const QUIEN = [["all", "Todos"], ["subs", "Subs, VIPs y mods"]];
  const POSICIONES = [
    ["bottom-right", "Abajo a la derecha"],
    ["bottom-left", "Abajo a la izquierda"],
    ["top-right", "Arriba a la derecha"],
    ["top-left", "Arriba a la izquierda"],
  ];
  const ESTILOS = [["lacquer", "Laca"], ["paper", "Papel"]];
  const SIMBOLOS = [["kanji", "Kanji"], ["emotes", "Emotes del canal"]];
  const PLATAFORMAS = [["kick", "Kick"], ["tiktok", "TikTok"], ["twitch", "Twitch"], ["youtube", "YouTube"]];
  const JUEGOS = [["slots", "Tragamonedas"], ["roulette", "Ruleta"], ["blackjack", "Blackjack"]];
  const JUGADAS = [["hit", "Pedir carta"], ["stand", "Plantarse"]];

  const d = $derived(pantalla.datos);
  let pestana = $state("puntos");
  let usuario = $state("");
  let cantidad = $state(100);
  let premio = $state("");

  function miles(n) {
    return (n ?? 0).toLocaleString("es-AR");
  }

  async function darPuntos(e) {
    e.preventDefault();
    const n = Number.parseInt(cantidad, 10);
    const res = await pedir("dar_puntos", { usuario, cantidad: Number.isNaN(n) ? 0 : n });
    if (res) {
      usuario = "";
      avisar(`${res.usuario} ahora tiene ${miles(res.total)} ${res.unidad}.`);
    }
  }

  async function probarCasino(juego) {
    if (app.servidor === false) {
      avisar("El servidor no está conectado.", true);
      return;
    }
    await pedir("probar_casino", { juego }, "Enviado a la mesa");
  }

  async function sacarGanador() {
    const ganador = await pedir("sacar_ganador");
    if (ganador) avisar(`Ganó ${ganador}.`);
  }
</script>

<Pestanas opciones={[["puntos", "Puntos"], ["casino", "Casino"], ["sorteos", "Sorteos"], ["ajustes", "Ajustes"]]} bind:elegida={pestana} />

{#if pestana === "puntos"}
  <div class="dos">
    <section>
      <h2>Saldos</h2>
      <form class="fila" onsubmit={darPuntos}>
        <input bind:value={usuario} aria-label="Usuario" placeholder="usuario" />
        <input class="corto" type="number" aria-label="Cantidad" bind:value={cantidad} />
        <button class="principal" disabled={!usuario.trim() || !Number(cantidad)}>{Number(cantidad) < 0 ? "Restar" : "Sumar"}</button>
      </form>
      <p class="nota">Con una cantidad negativa se restan. Un clic en alguien de la lista lo elige.</p>

      {#if d.saldos?.length}
        <ol class="tabla">
          {#each d.saldos as fila, i (fila.nombre)}
            <li><b>{i + 1}.</b> <button type="button" class="enlace" onclick={() => (usuario = fila.nombre)}>{fila.nombre}</button> <span>{miles(fila.puntos)}</span></li>
          {/each}
        </ol>
      {:else}
        <p class="vacio">Todavía nadie tiene puntos.</p>
      {/if}

      <div class="fila">
        <Borrar nombre="Poner todo en cero" seguro="Sí, poner todo en cero" borrar={() => pedir("reiniciar_puntos", {}, "Puntos en cero")} />
      </div>
    </section>

    <section>
      <h2>Actividad</h2>
      <Registro lineas={d.registro_puntos} vacio="Acá aparecen los puntos que gana o regala el chat." />
    </section>
  </div>
{:else if pestana === "casino"}
  <div class="dos">
    <section>
      <h2>Mesa</h2>
      <p class="muestra">{d.casino.actual || "Nadie está jugando"}</p>

      {#if d.casino.cola?.length}
        <ol class="tabla">
          {#each d.casino.cola as texto, i (i)}
            <li><b>{i + 1}.</b> {texto}</li>
          {/each}
        </ol>
      {:else}
        <p class="nota">No hay partidas esperando.</p>
      {/if}

      <div class="fila">
        <button disabled={!d.casino.actual} onclick={() => pedir("terminar_partida")}>Terminar partida</button>
        <Borrar nombre="Vaciar mesa" seguro="Sí, sacar a todos" disabled={!d.casino.actual && !d.casino.cola?.length} borrar={() => pedir("vaciar_mesa")} />
      </div>

      <h3>Probar desde acá</h3>
      <p class="nota">Juega como @streamer, sin cooldown.</p>
      <div class="fila">
        {#each JUEGOS as [clave, nombre] (clave)}
          <button class="chico" onclick={() => probarCasino(clave)}>{nombre}</button>
        {/each}
      </div>
    </section>

    <section>
      <div class="cabecera">
        <h2>Ganadores de hoy</h2>
        <Borrar chico nombre="Borrar" disabled={!d.casino.ganadores?.length} borrar={() => pedir("reiniciar_ganadores")} />
      </div>
      {#if d.casino.ganadores?.length}
        <ol class="tabla">
          {#each d.casino.ganadores as g, i (g.usuario)}
            <li><b>{i + 1}.</b> @{g.usuario} <span>{g.partidas} {g.partidas === 1 ? "partida" : "partidas"}</span></li>
          {/each}
        </ol>
      {:else}
        <p class="vacio">Todavía no ganó nadie.</p>
      {/if}

      <h2>Actividad</h2>
      <Registro lineas={d.casino.registro} vacio="Acá aparecen las jugadas del casino." limpiar={() => pedir("limpiar_casino")} />
    </section>
  </div>
{:else if pestana === "sorteos"}
  <div class="dos">
    <section class="angosta">
      <h2>Sorteo</h2>
      {#if d.sorteo.ganadores?.length}
        <p class="muestra">Ganó {d.sorteo.ganadores[d.sorteo.ganadores.length - 1]}.</p>
      {:else if d.sorteo.abierto}
        <p class="muestra">Abierto: se anotan escribiendo «{d.sorteo.palabra}».</p>
      {:else if d.sorteo.anotados > 0}
        <p class="nota">Inscripción cerrada.</p>
      {/if}
      {#if d.sorteo.premio && (d.sorteo.abierto || d.sorteo.anotados > 0)}<p class="nota">Se sortea: <b>{d.sorteo.premio}</b></p>{/if}

      <Campo nombre="Premio"><input bind:value={premio} placeholder="Qué se sortea (opcional)" /></Campo>
      <div class="fila">
        {#if d.sorteo.abierto}
          <button onclick={() => pedir("cerrar_sorteo")}>Cerrar inscripción</button>
        {:else if d.sorteo.anotados > 0}
          <Borrar nombre="Abrir otro sorteo" seguro={`Sí, borrar los ${d.sorteo.anotados} anotados`} borrar={() => pedir("abrir_sorteo", { premio }, "Sorteo abierto")} />
        {:else}
          <button class="principal" onclick={() => pedir("abrir_sorteo", { premio }, "Sorteo abierto")}>
            {d.sorteo.ganadores?.length ? "Abrir otro sorteo" : "Abrir sorteo"}
          </button>
        {/if}
        {#if d.sorteo.anotados > 0}
          <button class="principal" onclick={sacarGanador}>Sacar ganador</button>
        {/if}
        {#if !d.sorteo.abierto && (d.sorteo.anotados > 0 || d.sorteo.ganadores?.length)}
          <Borrar borrar={() => pedir("borrar_sorteo", {}, "Sorteo borrado")} />
        {/if}
      </div>
      <p class="nota">Quien gana sale de la lista: si no contesta, «Sacar ganador» elige a otro.</p>

      <h3>Reglas del sorteo</h3>
      <Ajuste accion="ajuste_sorteo" ajustes={d.ajustes_sorteo} clave="keyword" nombre="Se anotan con" ejemplo="!sorteo" />
      <Ajuste accion="ajuste_sorteo" ajustes={d.ajustes_sorteo} tipo="opciones" clave="who" nombre="Pueden anotarse" opciones={QUIEN} />
      <Ajuste accion="ajuste_sorteo" ajustes={d.ajustes_sorteo} tipo="numero" clave="sub_tickets" nombre="Chances de los subs" min={1} max={10} unidad="por sub" ayuda="Con 2, un sub tiene el doble de chances que el resto." />
      <Ajuste accion="ajuste_sorteo" ajustes={d.ajustes_sorteo} tipo="numero" clave="cost" nombre="Entrada" min={0} max={1000000} unidad="puntos (0 = gratis)" />
      <Ajuste accion="ajuste_sorteo" ajustes={d.ajustes_sorteo} tipo="si" clave="alert" nombre="Mostrar al ganador como alerta en OBS" />
    </section>

    <section>
      <h2>Anotados</h2>
      <p class="nota">{d.sorteo.anotados} {d.sorteo.anotados === 1 ? "anotado" : "anotados"}, {d.sorteo.chances} {d.sorteo.chances === 1 ? "chance" : "chances"}</p>

      {#each d.sorteo.ganadores ?? [] as ganador, i (i)}
        <p class="ganador">Ganó {ganador}</p>
      {/each}

      {#if d.sorteo.ocultos > 0}
        <p class="nota">Los últimos 100 (participan todos):</p>
      {/if}

      {#if d.sorteo.lista?.length}
        <ul class="anotados">
          {#each d.sorteo.lista as persona, i (i)}
            <li>{persona.nombre}{#if persona.chances > 1} <span>×{persona.chances}</span>{/if}</li>
          {/each}
        </ul>
      {:else if !d.sorteo.ganadores?.length}
        <p class="vacio">Todavía no se anotó nadie.</p>
      {/if}

      <h3>Registro</h3>
      <Registro lineas={d.sorteo.registro} vacio="Acá aparecen los sorteos y ganadores." />
    </section>
  </div>
{:else}
  <div class="dos">
    <section class="angosta">
      <h2>Cómo se ganan puntos</h2>
      <Ajuste tipo="si" clave="enabled" nombre="Puntos del canal activados" />
      <Ajuste clave="name" nombre="Se llaman" ejemplo="puntos" />
      <Ajuste tipo="numero" clave="per_message" nombre="Por chatear" min={0} max={10000} unidad="puntos" />
      <Ajuste tipo="numero" clave="cooldown" nombre="Cada" min={5} max={3600} unidad="s" ayuda="Escribir más seguido no suma más: así no conviene llenar el chat de mensajes." />
      <Ajuste tipo="numero" clave="follow" nombre="Por seguir" min={0} max={1000000} unidad="puntos" />
      <Ajuste tipo="numero" clave="sub" nombre="Por suscribirse" min={0} max={1000000} unidad="puntos" />
      <Ajuste tipo="numero" clave="gift" nombre="Por cada sub regalada" min={0} max={1000000} unidad="puntos" />
      <Ajuste tipo="numero" clave="raid" nombre="Por una raid" min={0} max={1000000} unidad="puntos" />
      <Ajuste tipo="numero" clave="prediction" nombre="Por acertar una predicción" min={0} max={1000000} unidad="puntos" />

      <h2>Cómo se usan</h2>
      <Ajuste tipo="numero" clave="casino_cost" nombre="Jugar al casino cuesta" min={0} max={1000000} unidad="puntos (0 = gratis)" />
      <Ajuste tipo="numero" clave="casino_win" nombre="Ganar en el casino da" min={0} max={1000000} unidad="puntos" />
      <Ajuste clave="command" nombre="Ver el saldo" ejemplo="!puntos" />
      <Ajuste clave="give_command" nombre="Darle a otro" ejemplo="!dar" ayuda="!dar usuario cantidad. La entrada de los sorteos se configura en la pestaña Sorteos." />
    </section>

    <section class="angosta">
      <h2>Casino: juegos y comandos</h2>
      <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} tipo="si" clave="enabled" nombre="Casino abierto (el chat puede jugar)" />
      {#each JUEGOS as [clave, nombre] (clave)}
        <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} tipo="si" grupo="games" {clave} {nombre} />
        <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} grupo="commands" {clave} nombre={`Comandos de ${nombre.toLowerCase()}`} ejemplo="separados por coma" />
      {/each}
      {#each JUGADAS as [clave, nombre] (clave)}
        <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} grupo="commands" {clave} {nombre} ejemplo="separados por coma" />
      {/each}
      <p class="nota">Ruleta: «!ruleta rojo», negro, par, impar, verde o un número del 0 al 36. Mientras la ronda está abierta se suman todos los que apuesten.</p>

      <h2>Reglas del casino</h2>
      <Campo nombre="Plataformas">
        <div class="fila">
          {#each PLATAFORMAS as [clave, nombre] (clave)}
            <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} tipo="si" grupo="platforms" {clave} {nombre} />
          {/each}
        </div>
      </Campo>
      <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} tipo="numero" clave="user_cooldown" nombre="Cooldown por usuario" min={0} max={3600} unidad="s (0 = sin cooldown)" />
      <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} tipo="numero" clave="max_queue" nombre="Partidas en espera" min={1} max={30} unidad="como máximo" />
      <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} tipo="numero" clave="roulette_seconds" nombre="Tiempo para apostar" min={5} max={120} unidad="s (ruleta)" />
      <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} tipo="numero" clave="blackjack_timeout" nombre="Tiempo para jugar" min={5} max={120} unidad="s (blackjack)" />
      <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} tipo="opciones" clave="slot_symbols" nombre="Símbolos del tragamonedas" opciones={SIMBOLOS} />
      <p class="nota">Es solo para divertirse: no se apuestan puntos de ninguna plataforma. Los mods no tienen cooldown.</p>

      <h2>Overlay del casino</h2>
      <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} tipo="opciones" clave="style" nombre="Estilo" opciones={ESTILOS} />
      <Ajuste accion="ajuste_casino" ajustes={d.ajustes_casino} tipo="opciones" clave="position" nombre="Esquina" opciones={POSICIONES} ayuda="La mesa ocupa una esquina y se esconde sola cuando nadie juega." />
    </section>
  </div>
{/if}

<style>
  .tabla .enlace, .tabla .enlace:active { min-height: 0; padding: 0; border: 0; box-shadow: none; background: none; font: inherit; text-decoration: underline; text-decoration-color: var(--linea); }
  .fila > .corto { flex: none; width: 96px; min-width: 0; }
  .cabecera { display: flex; align-items: baseline; justify-content: space-between; gap: 12px; }
  .tabla { list-style: none; padding: 0; margin: 12px 0; }
  .tabla li { display: flex; gap: 8px; padding: 5px 0; border-bottom: 1px solid var(--linea); }
  .tabla span { margin-left: auto; color: var(--suave); }
  .anotados { list-style: none; padding: 0; margin: 8px 0; columns: 2; }
  .anotados li { padding: 2px 0; }
  .anotados span { color: var(--suave); }
  .ganador { color: var(--vivo); font-weight: 600; margin: 4px 0; }
</style>

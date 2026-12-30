<script>
  import { avisar, pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Campo from "../kit/Campo.svelte";
  import Llave from "../kit/Llave.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const ESTILOS = [["lacquer", "Laca"], ["paper", "Papel"]];
  const ALCANCES = [["session", "Esta transmisión"], ["always", "De siempre"]];
  const PLATAFORMAS = [["kick", "Kick"], ["tiktok", "TikTok"], ["twitch", "Twitch"], ["youtube", "YouTube"]];
  const TIPOS_META = [
    ["follow", "Follows"],
    ["sub", "Suscripciones"],
    ["gift", "Subs regalados"],
    ["donation", "Donaciones"],
    ["bits", "Bits"],
    ["manual", "A mano"],
  ];
  const RANKINGS = [
    ["chat", "Los que más chatean", "mensajes"],
    ["gifts", "Regaladores de subs", "subs"],
    ["donations", "Donadores", "donado"],
    ["bits", "Bits", "bits"],
    ["predictions", "Videntes", "aciertos"],
  ];
  const ELEMENTOS = [["poll", "Encuesta"], ["prediction", "Predicción"], ["goals", "Metas"], ["board", "Ranking"]];
  const POSICIONES = [
    ["top-left", "Arriba a la izquierda"], ["top", "Arriba al centro"], ["top-right", "Arriba a la derecha"],
    ["left", "Al medio a la izquierda"], ["center", "En el centro"], ["right", "Al medio a la derecha"],
    ["bottom-left", "Abajo a la izquierda"], ["bottom", "Abajo al centro"], ["bottom-right", "Abajo a la derecha"],
  ];
  const MAX_ENCUESTA = 5;
  const MAX_PREDICCION = 4;

  const d = $derived(pantalla.datos);
  let pestana = $state("votaciones");

  let encuestaPregunta = $state("");
  let encuestaOpciones = $state(["", ""]);

  let predPregunta = $state("");
  let predOpciones = $state(["", ""]);

  let metaNombre = $state("");
  let metaTipo = $state("follow");
  let metaObjetivo = $state(100);
  let metaElegida = $state(null);

  let rankingVisto = $state("chat");

  const metaActual = $derived((d.metas ?? []).find((m) => m.id === metaElegida) ?? null);
  const rankingMeta = $derived(RANKINGS.find(([k]) => k === rankingVisto) ?? RANKINGS[0]);
  const rankingFilas = $derived(d.rankings?.[rankingVisto] ?? []);

  function nombreTipoMeta(clave) {
    return TIPOS_META.find(([k]) => k === clave)?.[1] ?? clave;
  }

  const encuestaEnCurso = $derived(d.encuesta?.estado === "open");
  const prediccionEnCurso = $derived(d.prediccion?.estado === "open" || d.prediccion?.estado === "locked");
  const lista = (opciones) => opciones.filter((o) => o.trim()).length > 1;

  async function abrirEncuesta(e) {
    e.preventDefault();
    if ((await pedir("abrir_encuesta", { pregunta: encuestaPregunta, opciones: encuestaOpciones }, "Encuesta abierta")) === undefined) return;
    encuestaPregunta = "";
    encuestaOpciones = ["", ""];
  }

  async function abrirPrediccion(e) {
    e.preventDefault();
    if ((await pedir("abrir_prediccion", { pregunta: predPregunta, opciones: predOpciones }, "Predicción abierta")) === undefined) return;
    predPregunta = "";
    predOpciones = ["", ""];
  }

  async function resolverPrediccion(indice) {
    const aciertos = await pedir("resolver_prediccion", { ganador: indice });
    if (aciertos !== undefined) avisar(`Resultado marcado: acertaron ${aciertos}.`);
  }

  async function agregarMeta(e) {
    e.preventDefault();
    const objetivo = Number.parseInt(metaObjetivo, 10);
    const creada = await pedir("agregar_meta", { nombre: metaNombre, tipo: metaTipo, objetivo: Number.isNaN(objetivo) ? 0 : objetivo });
    if (creada) {
      metaNombre = "";
      metaElegida = creada.id;
      avisar(`Meta creada: ${creada.label}.`);
    }
  }

  async function borrarMeta(id) {
    if ((await pedir("borrar_meta", { id }, "Meta borrada")) !== undefined) {
      metaElegida = null;
    }
  }

  async function cambiarUbicacion(elemento, campo, e, min, max) {
    const n = Number.parseInt(e.target.value, 10);
    const actual = d.ubicacion?.[elemento]?.[campo] ?? 0;
    const valor = Number.isNaN(n) ? actual : Math.min(max, Math.max(min, n));
    if (valor !== actual) await pedir("ubicacion", { elemento, campo, valor });
    e.target.value = valor;
  }

  async function probarEjemplo() {
    const texto = await pedir("ejemplo");
    if (texto) avisar(texto);
  }
</script>

{#snippet votos(v)}
  <ol class="votos">
    {#each v.opciones as opcion, i (i)}
      {@const n = v.votos[i] ?? 0}
      <li class:gano={v.estado === "resolved" && v.ganador === i}>
        <span>{i + 1}. {opcion}</span><b>{n} ({v.total_votos ? Math.round((100 * n) / v.total_votos) : 0}%)</b>
        <i style:width="{v.total_votos ? (100 * n) / v.total_votos : 0}%"></i>
      </li>
    {/each}
  </ol>
{/snippet}

<Pestanas opciones={[["votaciones", "Votaciones"], ["metas", "Metas"], ["ranking", "Ranking"], ["ajustes", "Ajustes"]]} bind:elegida={pestana} />

{#if pestana === "votaciones"}
  <div class="dos">
    <section>
      <h2>Encuesta</h2>
      {#if d.encuesta}
        <p class="muestra">
          <b>{d.encuesta.pregunta}</b>, {d.encuesta.estado === "open" ? `Abierta, quedan ${d.encuesta.quedan} s` : "Cerrada"}, {d.encuesta.total_votos} {d.encuesta.total_votos === 1 ? "voto" : "votos"}
        </p>
        {@render votos(d.encuesta)}
      {:else}
        <p class="nota">No hay ninguna encuesta abierta.</p>
      {/if}

      <form onsubmit={abrirEncuesta}>
        <Campo nombre="Pregunta"><input bind:value={encuestaPregunta} placeholder="¿Qué jugamos después?" /></Campo>
        {#each encuestaOpciones as _, i (i)}
          <Campo nombre={`Opción ${i + 1}`}>
            <input bind:value={encuestaOpciones[i]} />
          </Campo>
        {/each}
        {#if encuestaOpciones.length < MAX_ENCUESTA}<button type="button" class="chico" onclick={() => encuestaOpciones.push("")}>Agregar opción</button>{/if}
        <Ajuste tipo="numero" grupo="poll" clave="seconds" nombre="Dura" min={10} max={3600} unidad="s" />
        <div class="fila">
          <button class="principal" disabled={encuestaEnCurso || !encuestaPregunta.trim() || !lista(encuestaOpciones)}>Abrir encuesta</button>
          {#if d.encuesta?.estado === "open"}
            <button type="button" onclick={() => pedir("cerrar_encuesta")}>Cerrar ahora</button>
            <Borrar nombre="Cancelar" seguro="Sí, descartar los votos" borrar={() => pedir("cancelar_encuesta")} />
          {/if}
        </div>
      </form>
      <p class="nota">El chat vota con el número. Un mod puede abrirla desde el chat: «!encuesta ¿Qué jugamos? | Opción A | Opción B».</p>

      <h2>Predicción</h2>
      {#if d.prediccion}
        <p class="muestra">
          <b>{d.prediccion.pregunta}</b>,
          {d.prediccion.estado === "open" ? `Abierta, quedan ${d.prediccion.quedan} s` : d.prediccion.estado === "locked" ? "Votos cerrados" : `Ganó ${d.prediccion.opciones[d.prediccion.ganador] ?? "—"}, acertaron ${d.prediccion.aciertos ?? 0}`},
          {d.prediccion.total_votos} {d.prediccion.total_votos === 1 ? "voto" : "votos"}
        </p>
        {@render votos(d.prediccion)}
        {#if d.prediccion.estado === "open" || d.prediccion.estado === "locked"}
          <p class="nota">Cuando termine, marcá qué pasó:</p>
          <div class="fila">
            {#each d.prediccion.opciones as opcion, i (i)}
              <button onclick={() => resolverPrediccion(i)}>Ganó: {opcion.slice(0, 28)}</button>
            {/each}
          </div>
        {/if}
      {:else}
        <p class="nota">No hay ninguna predicción abierta.</p>
      {/if}

      <form onsubmit={abrirPrediccion}>
        <Campo nombre="Pregunta"><input bind:value={predPregunta} placeholder="¿Qué va a pasar?" /></Campo>
        {#each predOpciones as _, i (i)}
          <Campo nombre={`Resultado ${i + 1}`}>
            <input bind:value={predOpciones[i]} />
          </Campo>
        {/each}
        {#if predOpciones.length < MAX_PREDICCION}<button type="button" class="chico" onclick={() => predOpciones.push("")}>Agregar resultado</button>{/if}
        <Ajuste tipo="numero" grupo="prediction" clave="seconds" nombre="Se cierra a los" min={10} max={3600} unidad="s" />
        <div class="fila">
          <button class="principal" disabled={prediccionEnCurso || !predPregunta.trim() || !lista(predOpciones)}>Abrir predicción</button>
          {#if d.prediccion?.estado === "open"}<button type="button" onclick={() => pedir("cerrar_votos")}>Cerrar votos</button>{/if}
          {#if d.prediccion?.estado === "open" || d.prediccion?.estado === "locked"}
            <Borrar nombre="Cancelar" seguro="Sí, descartar los votos" borrar={() => pedir("cancelar_prediccion")} />
          {/if}
        </div>
      </form>
      <p class="nota">Quien acierta suma en el ranking de «Videntes». Un mod puede manejarla desde el chat: «!prediccion ¿Gana? | Sí | No», «!prediccion cerrar» y «!prediccion ganador 1».</p>
    </section>

    <section>
      <h2>Actividad</h2>
      <Registro lineas={d.registro} vacio="Acá aparecen las encuestas, predicciones y metas." limpiar={() => pedir("limpiar")} />
    </section>
  </div>
{:else if pestana === "metas"}
  <div class="dos">
    <section>
      <h2>Metas activas</h2>
      <ul class="lista">
        {#each d.metas ?? [] as g (g.id)}
          {@const pct = g.target > 0 ? Math.round((100 * g.current) / g.target) : 0}
          <li>
            <button aria-pressed={metaElegida === g.id} onclick={() => (metaElegida = g.id)}>
              <b>{g.label}</b>
              <span>{g.current} / {g.target} ({pct}%), {nombreTipoMeta(g.kind)}</span>
              <small>{g.done ? "Cumplida" : ""}</small>
            </button>
          </li>
        {:else}
          <li class="vacio">Todavía no creaste ninguna meta.</li>
        {/each}
      </ul>

      {#if metaActual}
        <div class="fila">
          <button class="chico" onclick={() => pedir("sumar_meta", { id: metaActual.id, cantidad: 1 })}>+1</button>
          <button class="chico" onclick={() => pedir("sumar_meta", { id: metaActual.id, cantidad: 10 })}>+10</button>
          <button class="chico" onclick={() => pedir("sumar_meta", { id: metaActual.id, cantidad: -1 })}>−1</button>
          <Borrar chico nombre="Poner en cero" seguro="Sí, poner en cero" borrar={() => pedir("reiniciar_meta", { id: metaActual.id })} />
          <Borrar borrar={() => borrarMeta(metaActual.id)} />
        </div>
      {/if}
    </section>

    <form class="ficha" onsubmit={agregarMeta}>
      <h2>Nueva meta</h2>
      <Campo nombre="Nombre"><input bind:value={metaNombre} placeholder="Ej.: 500 seguidores" /></Campo>
      <Campo nombre="Cuenta">
        <select bind:value={metaTipo}>
          {#each TIPOS_META as [k, n] (k)}<option value={k}>{n}</option>{/each}
        </select>
      </Campo>
      <Campo nombre="Objetivo"><input type="number" min="1" max="10000000" bind:value={metaObjetivo} /></Campo>
      <p class="nota">La meta cuenta desde que la creás, no el total del canal: una de follows suma uno por cada follow nuevo. «A mano» no avanza sola; usá los botones +1 y +10.</p>
      <footer>
        <button class="principal">Agregar meta</button>
      </footer>
    </form>
  </div>
{:else if pestana === "ranking"}
  <div class="dos">
    <section>
      <h2>Puestos ahora</h2>
      <Campo nombre="Ver ranking">
        <select bind:value={rankingVisto}>
          {#each RANKINGS as [k, n] (k)}<option value={k}>{n}</option>{/each}
        </select>
      </Campo>

      {#if rankingFilas.length}
        <ol class="puestos">
          {#each rankingFilas as fila, i (fila.nombre)}
            <li><b>{i + 1}.</b> @{fila.nombre} <span>{fila.valor} {fila.valor === 1 && rankingMeta[2].endsWith("s") ? rankingMeta[2].replace(/s$/, "") : rankingMeta[2]}</span></li>
          {/each}
        </ol>
      {:else}
        <p class="vacio">Todavía no hay datos.</p>
      {/if}

      <div class="fila">
        <Borrar nombre="Borrar esta transmisión" seguro="Sí, borrar esta transmisión" borrar={() => pedir("reiniciar_ranking", { sesion: true }, "Ranking de esta transmisión reiniciado")} />
        <Borrar nombre="Borrar histórico" seguro="Sí, borrar histórico" borrar={() => pedir("reiniciar_ranking", { sesion: false }, "Histórico borrado")} />
      </div>
    </section>

    <section class="angosta">
      <h2>Qué se muestra</h2>
      {#each RANKINGS as [clave, nombre] (clave)}
        <Llave
          {nombre}
          puesta={(d.ajustes.leaderboard?.boards ?? []).includes(clave)}
          cambiar={(activo) => pedir("alternar_ranking", { clave, activo })}
        />
      {/each}
      <Ajuste tipo="opciones" grupo="leaderboard" clave="scope" nombre="Cuenta" opciones={ALCANCES} />
      <Ajuste tipo="numero" grupo="leaderboard" clave="size" nombre="Puestos" min={3} max={10} />
      <Ajuste tipo="numero" grupo="leaderboard" clave="rotate" nombre="Cambia cada" min={4} max={120} unidad="s" />
      <Ajuste tipo="lista" grupo="leaderboard" clave="ignore" nombre="Ignorar (bots)" ejemplo="usuarios separados por coma" />
      <p class="nota">Si marcás más de un ranking, el overlay los va alternando. «Esta transmisión» arranca de cero cada vez que abrís la app.</p>
    </section>
  </div>
{:else}
  <section class="angosta">
    <h2>General</h2>
    <Ajuste tipo="si" clave="enabled" nombre="Votaciones y metas activas" ayuda="Cuentan chat, votos y eventos." />
    <Campo nombre="Plataformas">
      <div class="fila">
        {#each PLATAFORMAS as [clave, nombre] (clave)}
          <Ajuste tipo="si" grupo="platforms" {clave} {nombre} />
        {/each}
      </div>
    </Campo>
    <Ajuste tipo="opciones" clave="style" nombre="Estilo" opciones={ESTILOS} />

    <h2>Dónde aparece cada cosa</h2>
    <p class="nota">Hacé clic en la zona de la pantalla donde va cada una. Los márgenes la separan del borde y el tamaño la agranda o la achica.</p>
    {#each ELEMENTOS as [clave, nombre] (clave)}
      {@const item = d.ubicacion?.[clave] ?? { pos: "top", mx: 28, my: 28, scale: 100 }}
      <div class="ubicacion">
        <b>{nombre}</b>
        <div class="grilla" role="group" aria-label={`Posición de ${nombre}`}>
          {#each POSICIONES as [pos, donde] (pos)}
            <button
              type="button"
              class="celda"
              aria-pressed={item.pos === pos}
              title={donde}
              aria-label={donde}
              onclick={() => pedir("ubicacion", { elemento: clave, campo: "pos", valor: pos })}
            ></button>
          {/each}
        </div>
        <label class="medida">Margen lateral <input type="number" min="0" max="800" value={item.mx} onchange={(e) => cambiarUbicacion(clave, "mx", e, 0, 800)} /> px</label>
        <label class="medida">Margen vertical <input type="number" min="0" max="500" value={item.my} onchange={(e) => cambiarUbicacion(clave, "my", e, 0, 500)} /> px</label>
        <label class="medida">Tamaño <input type="number" min="40" max="250" value={item.scale} onchange={(e) => cambiarUbicacion(clave, "scale", e, 40, 250)} /> %</label>
      </div>
    {/each}
    <p class="nota">Si dos cosas van en la misma zona, se apilan.</p>
    <div class="fila">
      <button onclick={() => pedir("restaurar_ubicacion", {}, "Ubicación restaurada")}>Volver a lo normal</button>
      <button onclick={probarEjemplo}>Mostrar datos de ejemplo</button>
    </div>
  </section>
{/if}

<style>
  .votos { list-style: none; padding: 0; margin: 0 0 12px; display: grid; gap: 4px; }
  .votos li { position: relative; display: flex; justify-content: space-between; gap: 12px; padding: 5px 8px; background: var(--fondo); }
  .votos i { position: absolute; inset: auto auto 0 0; height: 3px; background: var(--suave); }
  .votos .gano i { background: var(--vivo); }
  .votos .gano span { font-weight: 700; }
  .puestos { list-style: none; padding: 0; margin: 12px 0; }
  .puestos li { display: flex; gap: 8px; padding: 5px 0; border-bottom: 1px solid var(--linea); }
  .puestos span { margin-left: auto; color: var(--suave); }
  .ubicacion { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; padding: 6px 0; }
  .ubicacion b { width: 90px; }
  .grilla { display: grid; grid-template-columns: repeat(3, 20px); gap: 2px; padding: 2px; background: var(--fondo); border: 1px solid var(--linea); }
  .celda { width: 20px; height: 12px; min-height: 0; padding: 0; border: 0; background: var(--linea); }
  .celda[aria-pressed="true"] { background: var(--vivo); }
  .medida { display: inline-flex; align-items: center; gap: 4px; color: var(--suave); }
  .medida input { width: 64px; }
</style>

<script>
  import { pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Campo from "../kit/Campo.svelte";
  import Llave from "../kit/Llave.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const FUENTES_VOTO = [["app", "La app (todas las plataformas)"], ["mod", "El mod (solo Kick, como la GUI original)"]];
  const MODOS_VOTO = [["most", "Gana el más votado"], ["proportional", "Sorteo según los votos"]];
  const ESTILOS = [["lacquer", "Laca"], ["paper", "Papel"], ["minimal", "Mínimo"]];
  const BARRAS = [["bottom", "Abajo, al centro"], ["top", "Arriba, al centro"]];
  const PLATAFORMAS = [["kick", "Kick"], ["tiktok", "TikTok"], ["twitch", "Twitch"], ["youtube", "YouTube"]];
  const AYUDA_GRAVEDAD = {
    suave: "Visuales y graciosos: peatones girando, autos chiquitos, letras raras.",
    normal: "Cambian la forma de jugar sin ser un castigo.",
    fuerte: "Todos contra vos, controles bloqueados, cámara imposible.",
    extremo: "Lo más probable es que mueras: gravedad demente, morir de un golpe.",
  };
  const UNIDADES_EVENTO = { gift: "subs", tiktok_gift: "regalos", bits: "bits", raid: "personas", resub: "meses" };
  const NOTA_SA = "El mod (TrilogyChaosMod.SA.asi) se conecta solo a la app cuando el Chaos está iniciado y el juego abierto. El puerto tiene que coincidir con Chaos.GUIWebsocketPort del archivo .toml del mod. Cerrá la KickChaosGUI: usan el mismo puerto.";
  const NOTA_RDR2 = "La app se conecta sola al mod (ChaosMod.asi, versión para Streamer Hub) cuando el Chaos está iniciado y el juego abierto, y el mod se prende solo: no hace falta F7. Instalalo desde Ajustes. El puerto tiene que coincidir con «port» de ChaosMod/config.json.";
  const POR_PAGINA = 40;

  const d = $derived(pantalla.datos);
  const r = $derived(d.ronda);

  let pestana = $state("ronda");

  // Filtros y selección de efectos
  let busqueda = $state("");
  let categoria = $state("");
  let gravedadFiltro = $state("");
  let pagina = $state(0);
  let elegidos = $state([]);
  let gravedadCambio = $state("normal");
  let frecuenciaCambio = $state("comun");

  // Edición del archivo del mod SA / RDR2
  let chatroom = $state("");
  let dibujoSa = $state({});
  let barraRdr2 = $state(true);

  // Como texto: con el Chaos andando llegan novedades cada segundo y pisarían lo que estás cambiando.
  const archivoSa = $derived(JSON.stringify(d.mod_sa?.encontrado ? { chatroom: d.mod_sa.chatroom, dibujo: d.mod_sa.dibujo } : null));
  $effect(() => {
    const guardado = JSON.parse(archivoSa);
    if (!guardado) return;
    chatroom = String(guardado.chatroom ?? 0);
    dibujoSa = Object.fromEntries(guardado.dibujo.map((item) => [item.clave, item.activo]));
  });

  const archivoRdr2 = $derived(d.mod_rdr2?.tiene_config ? d.mod_rdr2.barra_tiempo : undefined);
  $effect(() => {
    if (archivoRdr2 !== undefined) barraRdr2 = archivoRdr2;
  });

  const reloj = $derived(
    r.corriendo
      ? `${String(Math.floor(r.tiempo / 60)).padStart(2, "0")}:${String(r.tiempo % 60).padStart(2, "0")}`
      : "--:--",
  );
  const progreso = $derived(r.corriendo ? Math.min(100, Math.max(0, (r.tiempo / Math.max(1, r.total)) * 100)) : 0);
  const totalVotos = $derived(r.opciones.reduce((s, o) => s + (o.votos ?? 0), 0) || 1);

  const categorias = $derived([...new Set(d.efectos.map((e) => e.categoria))].sort());
  const visibles = $derived.by(() => {
    const q = busqueda.trim().toLowerCase();
    return d.efectos.filter(
      (e) =>
        (!categoria || e.categoria === categoria) &&
        (!gravedadFiltro || e.gravedad === gravedadFiltro) &&
        (!q || e.nombre.toLowerCase().includes(q) || e.id.toLowerCase().includes(q)),
    );
  });
  const totalPaginas = $derived(Math.max(1, Math.ceil(visibles.length / POR_PAGINA)));
  const paginaActual = $derived(Math.min(pagina, totalPaginas - 1));
  const enPagina = $derived(visibles.slice(paginaActual * POR_PAGINA, (paginaActual + 1) * POR_PAGINA));

  const unElegido = $derived(elegidos.length === 1 ? d.efectos.find((e) => e.id === elegidos[0]) : null);

  function alternarElegido(id) {
    elegidos = elegidos.includes(id) ? elegidos.filter((x) => x !== id) : [...elegidos, id];
    const uno = elegidos.length === 1 ? d.efectos.find((e) => e.id === elegidos[0]) : null;
    if (uno) {
      gravedadCambio = uno.gravedad;
      frecuenciaCambio = uno.frecuencia;
    }
  }

  async function cambiarJuego(clave) {
    if ((await pedir("juego", { juego: clave })) !== undefined) {
      elegidos = [];
      pagina = 0;
    }
  }

  async function cambiarPuerto(e) {
    const n = Number.parseInt(e.target.value, 10);
    if (!Number.isNaN(n)) await pedir("puerto", { puerto: n });
  }

  async function usarMiChatroom() {
    const id = await pedir("usar_mi_chatroom");
    if (id) chatroom = String(id);
  }

  async function guardarModSa() {
    await pedir("guardar_mod_sa", { chatroom: Number.parseInt(chatroom, 10) || 0, dibujo: dibujoSa }, "Guardado. Reiniciá el juego para que lo tome.");
  }

  async function corregirModSa() {
    await pedir("corregir_mod_sa", {}, "ChatroomId puesto en 0. Reiniciá el juego.");
  }

  async function guardarRdr2() {
    await pedir("guardar_rdr2", { barra_tiempo: barraRdr2 }, "Guardado. En el juego, apretá F7 dos veces para que lo lea.");
  }

  async function instalarRdr2() {
    await pedir("instalar_rdr2", {}, "Mod instalado. Abrí el juego y cargá una partida.");
  }

  function metaActivo(clave) {
    return !(d.ajustes.meta_disabled ?? []).includes(clave);
  }
</script>

<Pestanas
  opciones={[["ronda", "Ronda"], ["efectos", "Efectos"], ["reglas", "Reglas"], ["ajustes", "Ajustes"]]}
  bind:elegida={pestana}
/>

{#if pestana === "ronda"}
  <section class="ronda">
    <div class="fila cabecera-ronda">
      <div>
        <small class="fase">{r.fase_nombre}</small>
        <div class="reloj">{reloj}</div>
      </div>
      <div class="fila">
        {#if r.fase === "voting"}
          <button onclick={() => pedir("fuego_rapido")}>Fuego rápido</button>
        {/if}
        <button class={r.corriendo ? "peligro grande" : "principal grande"} onclick={() => pedir(r.corriendo ? "detener" : "iniciar")}>
          {r.corriendo ? "Detener" : "Iniciar Chaos"}
        </button>
      </div>
    </div>

    <div class="barra"><div style:width="{progreso}%"></div></div>

    <div class="opciones">
      {#each r.opciones as op (op.numero)}
        {@const pct = op.nombre && !r.votos_ocultos ? ((op.votos ?? 0) / totalVotos) * 100 : 0}
        <div class="opcion">
          <b class="num">{op.numero}</b>
          <span class="nombre">
            {op.nombre ?? "—"}
            {#if op.meta}<small>meta</small>{/if}
          </span>
          <div class="barra chica-barra"><div style:width="{pct}%"></div></div>
          <small class="votos">
            {#if !op.nombre}{:else if r.votos_ocultos}? votos{:else}{op.votos} {op.votos === 1 ? "voto" : "votos"}{/if}
          </small>
        </div>
      {/each}
    </div>

    {#if r.ultimo}
      <p class="muestra">Último efecto: <b>{r.ultimo}</b></p>
    {:else}
      <p class="vacio">Todavía no salió ningún efecto.</p>
    {/if}

    {#if r.corriendo && (r.modificadores.length || r.proximos.length || r.eventos_cola > 0)}
      <p class="alerta">
        {[
          r.modificadores.length ? `Esta ronda: ${r.modificadores.join(", ")}` : "",
          r.proximos.length ? `Próxima: ${r.proximos.join(", ")}` : "",
          r.eventos_cola > 0 ? `${r.eventos_cola} ${r.eventos_cola === 1 ? "evento" : "eventos"} en cola` : "",
        ].filter(Boolean).join(", ")}
      </p>
    {/if}

    <p class="nota">El chat vota escribiendo 1, 2 o 3 (un voto por persona y ronda). Gravedad, metaefectos y eventos del stream se configuran en Reglas.</p>

    <h2>Juego</h2>
    <div class="fila">
      {#each d.juegos as [clave, nombre] (clave)}
        <button aria-pressed={d.juego === clave} disabled={r.corriendo && d.juego !== clave} onclick={() => cambiarJuego(clave)}>{nombre}</button>
      {/each}
      <small class="estado-juego">
        {#if !r.corriendo}Apagado{:else if r.mod_apagado}Mod apagado (F7){:else if r.conectado}Conectado{:else}Esperando al juego{/if}
      </small>
    </div>
    {#if r.corriendo}<p class="nota">Detené el Chaos para cambiar de juego.</p>{/if}
    <details>
      <summary>¿No se conecta con el juego?</summary>
      <p class="nota">{d.juego === "rdr2" ? NOTA_RDR2 : NOTA_SA}</p>
    </details>

    <h2>Historial</h2>
    <Registro lineas={d.registro} vacio="Acá aparecen las votaciones y efectos que salen." limpiar={() => pedir("limpiar")} />
  </section>
{:else if pestana === "efectos"}
  <section class="efectos-zona">
    <div class="fila cabecera-efectos">
      <small>{d.juego_nombre}, {d.efectos_activos} de {d.efectos_total} habilitados</small>
      <div class="fila">
        <button class="chico" disabled={!visibles.length} onclick={() => pedir("efecto_activo", { ids: visibles.map((e) => e.id), activo: true })}>Habilitar estos {visibles.length}</button>
        <Borrar chico nombre={`Deshabilitar estos ${visibles.length}`} seguro={`Sí, deshabilitar ${visibles.length}`} disabled={!visibles.length} borrar={() => pedir("efecto_activo", { ids: visibles.map((e) => e.id), activo: false })} />
      </div>
    </div>

    <div class="fila filtros">
      <input bind:value={busqueda} placeholder="Buscar efecto…" oninput={() => (pagina = 0)} />
      <select bind:value={categoria} onchange={() => (pagina = 0)}>
        <option value="">Todas las categorías</option>
        {#each categorias as cat (cat)}<option value={cat}>{cat}</option>{/each}
      </select>
      <select bind:value={gravedadFiltro} onchange={() => (pagina = 0)}>
        <option value="">Toda gravedad</option>
        {#each d.gravedades as g (g.clave)}<option value={g.clave}>{g.nombre}</option>{/each}
      </select>
    </div>

    <div class="dos">
      <div>
        <ul class="lista">
          {#each enPagina as e (e.id)}
            <li class="con-llave efecto-item">
              <input type="checkbox" checked={e.activo} onchange={() => pedir("efecto_activo", { id: e.id, activo: !e.activo })} />
              <button aria-pressed={elegidos.includes(e.id)} class:apagado={!e.activo} onclick={() => alternarElegido(e.id)}>
                <b>{e.nombre}</b>
                <span>{e.categoria}, gravedad {e.gravedad_nombre.toLowerCase()}{e.gravedad_cambiada ? " *" : ""}, {e.instantaneo ? "al instante" : `${e.segundos} s`}</span>
                <small>Frecuencia: {e.frecuencia_nombre.toLowerCase()}{e.frecuencia_cambiada ? " *" : ""}</small>
              </button>
            </li>
          {:else}
            <li class="vacio">Ningún efecto coincide con el filtro.</li>
          {/each}
        </ul>
        <div class="fila paginador">
          <button class="chico" disabled={paginaActual === 0} onclick={() => (pagina = paginaActual - 1)}>Anterior</button>
          <small>Página {paginaActual + 1} de {totalPaginas}</small>
          <button class="chico" disabled={paginaActual + 1 >= totalPaginas} onclick={() => (pagina = paginaActual + 1)}>Siguiente</button>
        </div>
        <p class="nota">Tildá los efectos que pueden salir en las votaciones. La gravedad define cuánto dura (se ajusta en Reglas) y la frecuencia, cuántas chances tiene de salir. Los cambios valen desde la próxima ronda.</p>
      </div>

      <div class="ficha">
        {#if elegidos.length === 0}
          <p class="vacio">Elegí uno o varios efectos con un clic para cambiarles la gravedad o la frecuencia.</p>
        {:else}
          <h2>{unElegido ? unElegido.nombre : `${elegidos.length} efectos elegidos`}</h2>
          <Campo nombre="Gravedad">
            <div class="fila">
              <select bind:value={gravedadCambio}>
                {#each d.gravedades as g (g.clave)}<option value={g.clave}>{g.nombre}</option>{/each}
              </select>
              <button class="chico" onclick={() => pedir("efecto_nivel", { ids: elegidos, gravedad: gravedadCambio })}>Aplicar</button>
            </div>
          </Campo>
          <Campo nombre="Frecuencia">
            <div class="fila">
              <select bind:value={frecuenciaCambio}>
                {#each d.frecuencias as f (f.clave)}<option value={f.clave}>{f.nombre}</option>{/each}
              </select>
              <button class="chico" onclick={() => pedir("efecto_nivel", { ids: elegidos, frecuencia: frecuenciaCambio })}>Aplicar</button>
            </div>
          </Campo>
          <div class="fila">
            <button onclick={() => pedir("efecto_defecto", { ids: elegidos })}>Valores por defecto</button>
            {#if unElegido}
              <button class="principal" disabled={!r.conectado} title={r.conectado ? "" : "El juego no está conectado"} onclick={() => pedir("lanzar_efecto", { id: unElegido.id }, `Lanzado: ${unElegido.nombre}`)}>Lanzar ahora</button>
            {/if}
          </div>
          {#if elegidos.length > 1}
            <button class="chico" onclick={() => (elegidos = [])}>Limpiar selección</button>
          {/if}
        {/if}
      </div>
    </div>
  </section>
{:else if pestana === "reglas"}
  <section class="angosta">
    <h2>Duración por gravedad</h2>
    {#each d.gravedades as g (g.clave)}
      <Ajuste tipo="numero" grupo="severity_seconds" clave={g.clave} nombre={g.nombre} min={5} max={600} unidad="segundos" ayuda={AYUDA_GRAVEDAD[g.clave]} />
    {/each}
    <p class="nota">La gravedad de cada efecto se cambia en Efectos. Los efectos instantáneos (muerte, teletransportes, dinero) no usan la duración.</p>

    <h2>Votación</h2>
    <Ajuste tipo="opciones" clave="vote_mode" nombre="Ganador" opciones={MODOS_VOTO} ayuda="Proporcional: una opción con 30 % de los votos tiene 30 % de chances de ganar." />
    <Ajuste tipo="numero" clave="no_repeat_rounds" nombre="No repetir durante" min={0} max={20} unidad="rondas" ayuda="La frecuencia de cada efecto (común, raro, muy raro) se cambia en Efectos: un efecto común sale unas 10 veces más que uno muy raro." />

    <h2>Metaefectos</h2>
    <Ajuste tipo="numero" clave="meta_chance" nombre="Aparecen en" min={0} max={100} unidad="% de las rondas" />
    {#each d.metaefectos as m (m.clave)}
      <Llave nombre={m.nombre} ayuda={m.descripcion} puesta={metaActivo(m.clave)} cambiar={(v) => pedir("meta", { id: m.clave, activo: v })} />
    {/each}
    <p class="nota">Un metaefecto ocupa una de las tres opciones. Si gana, cambia las reglas de la votación siguiente. Solo funcionan cuando la app cuenta los votos.</p>

    <h2>Eventos del stream</h2>
    <Ajuste tipo="si" grupo="events" clave="enabled" nombre="Subs, donaciones y raids lanzan caos" />
    {#each d.tipos_evento as [clave, nombre] (clave)}
      {@const regla = d.ajustes.events?.types?.[clave] ?? { action: "none", min: 0 }}
      <Campo {nombre}>
        <div class="fila">
          <select value={regla.action} onchange={(e) => pedir("evento", { tipo: clave, accion: e.target.value })}>
            {#each d.acciones_evento as [k, n] (k)}<option value={k}>{n}</option>{/each}
          </select>
          {#if clave !== "follow" && clave !== "sub"}
            <input
              type="number"
              min="0"
              max="100000"
              class="num-chico"
              value={regla.min ?? 0}
              onchange={(e) => pedir("evento", { tipo: clave, minimo: Number.parseInt(e.target.value, 10) || 0 })}
            />
            <small>{UNIDADES_EVENTO[clave] ?? ""}</small>
          {/if}
        </div>
      </Campo>
    {/each}
    <Ajuste tipo="numero" grupo="events" clave="gap" nombre="Separación" min={0} max={120} unidad="segundos" ayuda="Si llegan varios eventos juntos, se lanzan de a uno con esta pausa (como mucho 10 en cola)." />
    <p class="nota">Solo funcionan con el Chaos iniciado. «Efecto heavy» elige entre los fuertes y extremos; el fuego rápido espera a la próxima votación. El mínimo de donación es en la moneda en que llega. Las alertas de prueba también cuentan.</p>
  </section>
{:else}
  <section class="angosta">
    <h2>Ronda y conexión</h2>
    <Campo nombre="Puerto del mod">
      <input type="number" min="1025" max="65535" class="num-chico" value={d.puerto} onchange={cambiarPuerto} />
    </Campo>
    <Ajuste tipo="numero" clave="interval" nombre="Votación" min={10} max={600} unidad="segundos" />
    <Ajuste tipo="si" clave="two_phase" nombre="Dos fases: votación corta y espera entre efectos" />
    {#if d.ajustes.two_phase}<Ajuste tipo="numero" clave="vote_window" nombre="La votación dura" min={5} max={300} unidad="segundos" />{/if}
    {#if d.juego === "sa"}
      <Ajuste tipo="opciones" clave="vote_source" nombre="Cuenta los votos" opciones={FUENTES_VOTO} />
    {:else}
      <Campo nombre="Cuenta los votos"><span class="nota">La app (el mod de RDR2 no cuenta votos)</span></Campo>
    {/if}
    <h3>Plataformas</h3>
    {#each PLATAFORMAS as [clave, nombre] (clave)}
      <Ajuste tipo="si" grupo="platforms" {clave} {nombre} />
    {/each}
    <Ajuste clave="rapid_fire_reward" nombre="Canje de fuego rápido" ejemplo="título exacto del canje de Kick (vacío = desactivado)" />
    <Ajuste tipo="numero" clave="rapid_fire_seconds" nombre="Fuego rápido dura" min={5} max={120} unidad="segundos" />
    <p class="nota">Los cambios de tiempos se aplican desde la próxima ronda.</p>

    <h2>Overlay para OBS</h2>
    <Ajuste tipo="opciones" grupo="overlay" clave="style" nombre="Estilo" opciones={ESTILOS} />
    <Ajuste tipo="opciones" grupo="overlay" clave="position" nombre="Barra" opciones={BARRAS} />
    <Ajuste tipo="si" grupo="overlay" clave="show_effects" nombre="Avisar cada efecto que sale (con su gravedad y quién lo pidió)" />
    <p class="nota">Fuente de navegador de pantalla completa (1920×1080): una barra centrada con las tres opciones, su número, gravedad y votos, y el tiempo. Si la votación también se ve en el juego, ponelas en lugares distintos.</p>
    <div class="fila">
      <button onclick={() => pedir("probar_overlay", {}, "Ronda de ejemplo enviada al overlay")}>Probar con una ronda de ejemplo</button>
    </div>

    <h2>En el juego</h2>
    <Ajuste tipo="si" clave="game_voting" nombre="Mostrar la votación en el juego" ayuda="Para verla mientras jugás. Se aplica al momento. Si la ronda tiene votos ocultos, en el juego aparece «?%» hasta que cierra la votación. La lista de efectos activos la dibuja siempre el mod." />

    {#if d.juego === "sa" && d.mod_sa}
      <h2>Archivo del mod</h2>
      <div class="fila">
        <span class="ruta">{d.mod_sa.ruta || "TrilogyChaosMod.SA.toml (carpeta del GTA SA)"}</span>
        <button onclick={() => pedir("buscar_mod_sa")}>Buscar…</button>
      </div>
      {#if !d.mod_sa.ruta}
        <p class="nota">Elegí el archivo para revisarlo y cambiarlo desde acá.</p>
      {:else if !d.mod_sa.encontrado}
        <p class="alerta">No se encontró el archivo.</p>
      {:else if d.mod_sa.problemas.length}
        <p class="alerta">{d.mod_sa.problemas.join("; ")}.</p>
      {:else}
        <p class="estado-bien">La configuración del mod coincide con la app.</p>
      {/if}

      {#if d.mod_sa.puede_corregir}
        <div class="fila">
          <Borrar nombre="Que el mod no cuente votos (ChatroomId = 0)" seguro="Cambiar el archivo" borrar={corregirModSa} />
        </div>
        <p class="nota">Pone Kick.ChatroomId = 0 en el archivo para que el mod deje de contar votos por su cuenta y la app cuente los de todas las plataformas.</p>
      {/if}

      {#if d.mod_sa.encontrado}
        <Campo nombre="ChatroomId" ayuda="Solo hace falta si «Cuenta los votos» es «El mod». Con «La app», los votos de Kick llegan por el MultiChat y acá va 0.">
          <div class="fila">
            <input bind:value={chatroom} placeholder="0 = el mod no se conecta a Kick" />
            <button onclick={usarMiChatroom}>Usar el mío</button>
          </div>
        </Campo>
        {#each d.mod_sa.dibujo as item (item.clave)}
          <Llave nombre={item.nombre} puesta={dibujoSa[item.clave] ?? item.activo} cambiar={(v) => (dibujoSa = { ...dibujoSa, [item.clave]: v })} />
        {/each}
        <div class="fila">
          <button class="principal" onclick={guardarModSa}>Guardar en el archivo</button>
        </div>
      {/if}
      <p class="nota">El juego lee el archivo al arrancar: reinicialo para ver los cambios. Si usás el overlay, conviene apagar la barra de arriba: el overlay ya muestra el tiempo.</p>
    {:else if d.mod_rdr2}
      <h2>Mod de Red Dead Redemption 2</h2>
      <div class="fila">
        <span class="ruta">{d.mod_rdr2.carpeta || "Carpeta del juego (donde está RDR2.exe)"}</span>
        <button onclick={() => pedir("buscar_rdr2")}>Buscar…</button>
      </div>
      {#if !d.mod_rdr2.carpeta}
        <p class="nota">Elegí la carpeta del juego para revisar la instalación.</p>
      {:else if d.mod_rdr2.problemas.length}
        <p class="alerta">{d.mod_rdr2.problemas.join("; ")}.</p>
      {:else}
        <p class="estado-bien">Script Hook y el mod están instalados y coinciden con la app.</p>
      {/if}

      {#if d.mod_rdr2.tiene_config}
        <Llave nombre="Barra de tiempo arriba de todo" puesta={barraRdr2} cambiar={(v) => (barraRdr2 = v)} />
      {/if}
      <div class="fila">
        {#if d.mod_rdr2.tiene_config}
          <button onclick={guardarRdr2}>Guardar en el archivo</button>
        {/if}
        {#if d.mod_rdr2.juego_encontrado && d.mod_rdr2.paquete_disponible}
          <button class={{ principal: !d.mod_rdr2.actualizado }} onclick={instalarRdr2}>
            {!d.mod_rdr2.instalado ? "Instalar el mod" : d.mod_rdr2.actualizado ? "Reinstalar el mod" : "Actualizar el mod"}
          </button>
        {/if}
      </div>
      <p class="nota">Hace falta Script Hook RDR2: bajalo de dev-c.com/rdr2/scripthookrdr2 y copiá ScriptHookRDR2.dll y dinput8.dll a la carpeta del juego.</p>
      <p class="nota">Al instalar, el mod original queda guardado con «.original». Solo anda en el modo historia. Usá una partida aparte: hay efectos que sacan armas, plata u honor.</p>
    {/if}
  </section>
{/if}

<style>
  .ronda, .efectos-zona { display: flex; flex-direction: column; gap: 14px; }
  .cabecera-ronda, .cabecera-efectos { justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 12px; }
  .fase { color: var(--suave); }
  .reloj { font-size: 40px; font-weight: 700; line-height: 1.05; font-variant-numeric: tabular-nums; }
  .grande { padding: 12px 20px; font-size: 16px; font-weight: 650; }
  .barra { height: 8px; background: var(--alto); overflow: hidden; }
  .barra > div { height: 100%; background: var(--vivo); transition: width .2s; }
  .chica-barra { width: 140px; flex: none; }
  .opciones { display: flex; flex-direction: column; gap: 8px; }
  .opcion { display: grid; grid-template-columns: 24px 1fr 140px 68px; gap: 10px; align-items: center; }
  .num { color: var(--vivo); font-size: 17px; }
  .votos { text-align: right; color: var(--suave); }
  .estado-juego { color: var(--suave); }
  .estado-bien { color: var(--bien); margin: 0; }
  .filtros { flex-wrap: wrap; }
  .filtros input { flex: 1; min-width: 180px; }
  .efecto-item > button { display: grid; grid-template-columns: 1fr auto; gap: 0 12px; padding: 6px 10px; }
  .efecto-item span { grid-area: 2 / 1 / 3 / 3; color: var(--suave); font-size: 13px; }
  .paginador { justify-content: center; margin-top: 8px; }
  .num-chico { width: 88px; }
  .ruta { color: var(--suave); font-size: 13px; overflow-wrap: anywhere; flex: 1; }
</style>

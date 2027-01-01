<script>
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Campo from "../kit/Campo.svelte";
  import Llave from "../kit/Llave.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";
  import { duracionFinal, duracionPlaca, reloj } from "./clip/geometria.js";
  import Preparar from "./clip/Preparar.svelte";
  import RevisarClips from "./clip/RevisarClips.svelte";
  import VideoArmado from "./clip/VideoArmado.svelte";
  import VideoLargo from "./clip/VideoLargo.svelte";
  import EditorClip from "./EditorClip.svelte";

  const PERMISOS = [["all", "Todos"], ["subs", "Subs y mods"], ["mods", "Solo mods"]];
  const CALIDAD_EXPORTAR = [["alta", "Alta"], ["media", "Media"]];

  const d = $derived(pantalla.datos);
  const editandoClip = $derived(Boolean(d?.editor?.clip_id));

  let pestana = $state("vivo");

  // En vivo
  let canal = $state("");
  let calidad = $state("best");
  let permisoPendiente = $state("");

  // VODs
  let consultaVod = $state("");
  let vodElegido = $state(null);
  let modoVod = $state("auto");
  const conGuion = $derived(modoVod === "historia" && !!d.guion?.escuchado);
  let hoverVod = $state(null);

  // Biblioteca
  let bandeja = $state("");
  let revisando = $state(false);
  let soloFavoritos = $state(false);
  let mejoresPrimero = $state(false);
  let motivoFiltro = $state("");
  let clipElegidoId = $state(null);
  let seleccionados = $state([]);
  let largo = $state(null); // { nombre, subtitulos } mientras se arma una recopilación
  let fichaTitulo = $state("");
  let fichaDesde = $state("0");
  let fichaHasta = $state("0");
  let fichaFormato = $state("cam_top");

  // Solo cuando cambia en Ajustes: si no, pisaría lo que se acaba de elegir
  let vodGuardado = "";
  $effect(() => {
    const guardado = d?.ajustes?.vod_count;
    if (guardado && guardado !== vodGuardado) modoVod = vodGuardado = guardado;
  });

  $effect(() => {
    const lista = d?.vods?.lista ?? [];
    if (lista.length === 0) {
      vodElegido = null;
    } else if (vodElegido !== null && vodElegido >= lista.length) {
      vodElegido = 0;
    } else if (vodElegido === null && lista.length > 0 && !d?.vods?.archivo) {
      vodElegido = 0;
    }
  });

  const clipsFiltrados = $derived.by(() => {
    const lista = (d?.clips ?? []).filter((c) => {
      if (bandeja !== "todos" && c.revision !== bandeja) return false;
      if (soloFavoritos && !c.favorito) return false;
      if (motivoFiltro && !(c.motivos ?? []).includes(motivoFiltro)) return false;
      return true;
    });
    if (mejoresPrimero) {
      return [...lista].sort((a, b) => (b.puntaje ?? 0) - (a.puntaje ?? 0));
    }
    return lista;
  });

  const BANDEJAS = [["", "Sin revisar"], ["keep", "Para publicar"], ["published", "Publicados"], ["discarded", "Descartados"], ["todos", "Todos"]];
  const enBandeja = (clave) => (d?.clips ?? []).filter((c) => clave === "todos" || c.revision === clave).length;

  // El editor y la revisión usan la ventana entera
  $effect(() => {
    pantalla.lleno = editandoClip || revisando;
    return () => (pantalla.lleno = false);
  });

  function terminarRevision(va) {
    revisando = false;
    pestana = "clips";
    if (typeof va === "string") bandeja = va;
  }
  async function moverA(ids, estado) {
    for (const id of ids) await pedir("revisar", { id, estado });
    seleccionados = [];
  }

  const visiblesTildados = $derived(clipsFiltrados.filter((c) => seleccionados.includes(c.id)).map((c) => c.id));
  const hayVivo = $derived((d?.fuentes ?? []).some((f) => f.en_vivo));
  const clipActivo = $derived((d?.clips ?? []).find((c) => c.id === clipElegidoId) ?? null);

  function fmtSegundos(s) {
    const n = Math.max(0, Math.floor(s ?? 0));
    return `${Math.floor(n / 60)}:${String(n % 60).padStart(2, "0")}`;
  }

  function fmtHoraLarga(s) {
    const n = Math.max(0, Math.floor(s ?? 0));
    const h = Math.floor(n / 3600);
    const m = Math.floor((n % 3600) / 60);
    const seg = n % 60;
    return `${h}:${String(m).padStart(2, "0")}:${String(seg).padStart(2, "0")}`;
  }

  function fmtDuracionMin(s) {
    const min = Math.floor(Math.max(0, s ?? 0) / 60);
    return min >= 60 ? `${Math.floor(min / 60)} h ${String(min % 60).padStart(2, "0")} min` : `${min} min`;
  }

  function fmtFecha(t, conAnio = false) {
    if (!t) return "";
    const f = new Date(t * 1000);
    const dd = String(f.getDate()).padStart(2, "0");
    const mm = String(f.getMonth() + 1).padStart(2, "0");
    const hh = String(f.getHours()).padStart(2, "0");
    const mi = String(f.getMinutes()).padStart(2, "0");
    if (!conAnio) return `${dd}/${mm} ${hh}:${mi}`;
    const ss = String(f.getSeconds()).padStart(2, "0");
    return `${dd}/${mm}/${f.getFullYear()} ${hh}:${mi}:${ss}`;
  }

  function nombreMotivo(clave) {
    const encontrado = (d?.opciones?.motivos ?? []).find(([k]) => k === clave);
    return encontrado ? encontrado[1] : clave;
  }

  function claseEstadoFuente(estado) {
    if (estado === "live") return "bien";
    if (estado === "warn") return "aviso";
    if (estado === "error") return "mal";
    return "suave";
  }

  async function vigilar(confirmado = false) {
    const res = await pedir("vigilar", { canal: confirmado ? permisoPendiente : canal, calidad, confirmado });
    if (!res) return;
    if (res.pedir_permiso) {
      permisoPendiente = res.pedir_permiso;
      return;
    }
    permisoPendiente = "";
    canal = "";
  }

  // El aviso de la primera vez con un enlace de YouTube o Twitch: { consulta, mb }
  let permisoWeb = $state(null);
  async function buscarVods(e) {
    e?.preventDefault();
    const consulta = consultaVod;
    const res = await pedir("buscar_vods", { consulta });
    permisoWeb = res?.pedir_permiso_web ? { consulta, mb: res.mb } : null;
  }
  async function aceptarWeb() {
    const { consulta } = permisoWeb;
    permisoWeb = null;
    await pedir("buscar_vods", { consulta, confirmado: true });
  }

  async function elegirVod(indice) {
    vodElegido = indice;
    if (d?.vods?.archivo) await pedir("limpiar_video");
  }

  function seleccionarClip(clip) {
    clipElegidoId = clip.id;
    fichaTitulo = clip.titulo ?? "";
    fichaDesde = coma(clip.edit?.in ?? 0);
    fichaHasta = coma(clip.edit?.out ?? clip.duracion ?? 0);
    fichaFormato = clip.edit?.layout ?? d?.ajustes?.editor?.layout ?? "cam_top";
  }

  function alternarSeleccion(id) {
    if (seleccionados.includes(id)) {
      seleccionados = seleccionados.filter((x) => x !== id);
    } else {
      seleccionados = [...seleccionados, id];
    }
  }

  const coma = (n) => String(Math.round(n * 10) / 10).replace(".", ",");
  /** Lo escrito a mano, o lo guardado si no se tocó: así no se pierden las centésimas. */
  const segundos = (escrito, guardado) => (escrito === coma(guardado) ? guardado : Number.parseFloat(escrito.replace(",", ".")));
  const fichaCambiada = $derived(
    Boolean(clipActivo) &&
      (fichaTitulo !== (clipActivo.titulo ?? "") ||
        fichaDesde !== coma(clipActivo.edit?.in ?? 0) ||
        fichaHasta !== coma(clipActivo.edit?.out ?? clipActivo.duracion ?? 0) ||
        (clipActivo.edit?.layout ? fichaFormato !== clipActivo.edit.layout : false)),
  );

  const zonaCamara = (c) => (Object.hasOwn(c.edit ?? {}, "cam") ? c.edit.cam : d?.ajustes?.regions?.[c.fuente]?.cam);
  const alExportar = (c) => {
    const { in: desde = 0, out, cuts = [], speeds = [] } = c.edit ?? {};
    return duracionFinal(desde ?? 0, out ?? c.duracion, cuts, speeds) + duracionPlaca(d?.ajustes?.brand);
  };

  const elegidosLargo = $derived((d?.clips ?? []).filter((c) => visiblesTildados.includes(c.id)));
  const duraLargo = $derived(elegidosLargo.reduce((suma, c) => suma + alExportar(c) - duracionPlaca(d?.ajustes?.brand), 0) + duracionPlaca(d?.ajustes?.brand));
  function empezarLargo() {
    const canales = [...new Set(elegidosLargo.map((c) => c.fuente_nombre).filter(Boolean))];
    largo = { nombre: `Lo mejor de ${canales.length === 1 ? canales[0] : "la semana"}`, subtitulos: false };
  }
  async function armarLargo(e) {
    e.preventDefault();
    if ((await pedir("video_largo", { ids: visiblesTildados, ...largo })) !== undefined) [largo, seleccionados] = [null, []];
  }

  async function guardarFicha(e) {
    e?.preventDefault();
    if (!clipActivo) return true;
    const desde = segundos(fichaDesde, clipActivo.edit?.in ?? 0) || 0;
    const hasta = segundos(fichaHasta, clipActivo.edit?.out ?? clipActivo.duracion) || clipActivo.duracion;
    return (await pedir("guardar_clip", { id: clipActivo.id, titulo: fichaTitulo, desde, hasta, formato: fichaFormato }, e ? "Clip guardado" : undefined)) !== undefined;
  }

  // Lo escrito en la ficha se guarda antes de usarlo: si no, saldría con los datos viejos.
  async function exportarFicha() {
    if (fichaCambiada && !(await guardarFicha())) return;
    await pedir("exportar", { ids: [clipActivo.id] });
  }

  async function abrirEditor(id) {
    if (fichaCambiada && !(await guardarFicha())) return;
    await pedir("abrir_clip", { id });
  }

  async function cerrarEditor() {
    await pedir("cerrar_editor");
    pestana = "clips";
    const clip = d.clips.find((c) => c.id === clipElegidoId);
    if (clip) seleccionarClip(clip);
  }

  async function borrarClip(id) {
    if ((await pedir("borrar_clip", { id }, "Clip borrado")) !== undefined) {
      seleccionados = seleccionados.filter((x) => x !== id);
      if (clipElegidoId === id) clipElegidoId = null;
    }
  }

  function moverHoverVod(e) {
    const dur = d?.vods?.grafico?.duracion ?? 0;
    if (dur <= 0) {
      hoverVod = null;
      return;
    }
    const rect = e.currentTarget.getBoundingClientRect();
    const x = Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(1, rect.width)));
    hoverVod = x * dur;
  }

  function puntosVozSvg(voz) {
    if (!voz?.length) return [];
    const tramos = [];
    let actual = [];
    for (let i = 0; i < voz.length; i++) {
      const db = voz[i];
      if (db === null || db === undefined) {
        if (actual.length > 1) tramos.push(actual.join(" "));
        actual = [];
      } else {
        const x = ((i + 0.5) / voz.length) * 360;
        const y = 62 - Math.max(0, Math.min(1, (db - 6) / 12)) * 58;
        actual.push(`${x.toFixed(1)},${y.toFixed(1)}`);
      }
    }
    if (actual.length > 1) tramos.push(actual.join(" "));
    return tramos;
  }
</script>

{#if editandoClip}
  <EditorClip cerrar={cerrarEditor} />
{:else if d && revisando}
  <RevisarClips cerrar={terminarRevision} editar={(id) => pedir("abrir_clip", { id })} />
{:else if d}
  <Pestanas opciones={[["vivo", "En vivo"], ["vods", "VODs"], ["clips", "Clips"], ["ajustes", "Ajustes"]]} bind:elegida={pestana} />

  {#if !d.preparar.ffmpeg || d.preparar.bajando || pestana === "vods"}<Preparar />{/if}

  {#if pestana === "vivo"}
    <div class="dos">
      <section>
        <h2>Vigilar un canal</h2>
        <form onsubmit={(e) => { e.preventDefault(); vigilar(false); }}>
          <Campo nombre="Canal">
            <input bind:value={canal} placeholder="Nombre o link del canal de Kick" />
          </Campo>
          <Campo nombre="Calidad">
            <select bind:value={calidad}>
              {#each d.opciones.calidades as [k, n] (k)}<option value={k}>{n}</option>{/each}
            </select>
          </Campo>
          <div class="fila">
            <button class="principal">Vigilar canal</button>
          </div>
        </form>

        {#if permisoPendiente}
          <p class="alerta">
            Vas a cortar clips de {permisoPendiente}. Subir el contenido de otro streamer sin su permiso puede violar sus derechos de autor y las reglas de YouTube, TikTok y Kick. ¿Tenés su permiso?
          </p>
          <div class="fila">
            <button class="principal" onclick={() => vigilar(true)}>Tengo permiso</button>
            <button onclick={() => (permisoPendiente = "")}>Cancelar</button>
          </div>
        {/if}

        <p class="nota">Mientras vigila, la app baja el stream todo el tiempo (de 0,6 a 4 GB por hora según la calidad) y guarda solo los últimos minutos para poder cortar hacia atrás.</p>

        <h2>Momentos</h2>
        <Registro lineas={d.registro} vacio="Acá aparecen los momentos que se vayan cortando." limpiar={() => pedir("limpiar_registro")} />
      </section>

      <section>
        <div class="fila cabecera">
          <h2>Vigilando</h2>
          {#if d.fuentes.length}
            <button class="principal" disabled={!hayVivo} title={hayVivo ? "" : "Ningún canal está en vivo"} onclick={() => pedir("clip_ahora", {}, "Momento marcado")}>Clip de todos</button>
          {/if}
        </div>

        {#if d.fuentes.length === 0}
          <p class="vacio">Todavía no vigilás ningún canal. Sumá uno a la izquierda, o prendé «Clipear mi stream» en Ajustes para clipear tu propio directo.</p>
        {:else}
          <ul class="fuentes">
            {#each d.fuentes as f (f.id)}
              {@const tope = Math.max(3, f.umbral * 1.4, ...(f.historial ?? []))}
              <li class="fuente">
                <div class="fila">
                  <b>{f.nombre}</b>
                  <span class="estado {claseEstadoFuente(f.estado)}">{f.texto}</span>
                  <span class="espacio"></span>
                  {#if f.en_vivo}
                    <button class="principal chico" onclick={() => pedir("clip_ahora", { fuente: f.id }, "Momento marcado")}>Clip ahora</button>
                  {/if}
                  {#if !f.propio}
                    <Borrar chico nombre="Quitar" seguro="Sí, dejar de vigilar" borrar={() => pedir("dejar_de_vigilar", { fuente: f.id })} />
                  {/if}
                </div>
                <p class="nota">
                  {[
                    f.guardado != null ? `Guardado ${fmtSegundos(f.guardado)}` : "",
                    f.en_vivo ? `retraso ${Math.round(f.retraso)} s` : "",
                    !f.propio ? (f.chat_ok ? "chat conectado" : "chat sin conectar") : "",
                    !f.propio && f.en_vivo && f.espectadores > 0 ? `${f.espectadores} espectadores` : "",
                    f.pendientes > 0 ? `${f.pendientes} ${f.pendientes === 1 ? "momento" : "momentos"} por cortar` : "",
                    f.en_vivo && !f.propio ? `${f.escribiendo} ${f.escribiendo === 1 ? "persona escribiendo" : "personas escribiendo"}, corta si reaccionan ${f.hacen_falta} juntas` : "",
                  ].filter(Boolean).join(", ")}
                </p>
                <svg class="grafico-actividad" viewBox="0 0 90 30" preserveAspectRatio="none" aria-label="Actividad del chat">
                  {#each f.historial ?? [] as v, i (i)}
                    {#if v > 0}
                      {@const alto = Math.max(1, Math.min(1, v / tope) * 26)}
                      <rect
                        x={90 - (f.historial?.length ?? 0) + i}
                        y={28 - alto}
                        width="0.8"
                        height={alto}
                        fill={f.umbral > 0 && v > f.umbral ? "var(--vivo)" : "var(--suave)"}
                      />
                    {/if}
                  {/each}
                </svg>
              </li>
            {/each}
          </ul>
        {/if}
      </section>
    </div>

  {:else if pestana === "vods"}
    <!-- Con un video ya escuchado, el guion usa todo el ancho -->
    <div class={{ dos: !conGuion }}>
      {#if !conGuion}<section>
        <h2>Buscar un VOD</h2>
        <form onsubmit={buscarVods}>
          <Campo nombre="Canal o link">
            <input bind:value={consultaVod} placeholder="Canal de Kick o link de un video" />
          </Campo>
          <div class="fila">
            <button class="principal">Ver VODs</button>
          </div>
        </form>
        <p class="nota">También podés pegar el enlace de un video o un clip de YouTube o Twitch.</p>
        {#if permisoWeb}
          <p class="alerta">
            Usalo con videos propios o con permiso de quien los hizo: las reglas de YouTube y Twitch limitan la descarga.{permisoWeb.mb ? ` La primera vez se bajan unos ${permisoWeb.mb} MB (yt-dlp y lo que necesita).` : ""}
          </p>
          <div class="fila">
            <button class="principal" onclick={aceptarWeb}>Tengo permiso</button>
            <button onclick={() => (permisoWeb = null)}>Cancelar</button>
          </div>
        {/if}
        {#if d.vods.estado}
          <p class={d.vods.estado.bien ? "nota" : "alerta"}>{d.vods.estado.texto}</p>
        {/if}
        {#if d.vods.lista.length}
          <ul class="lista">
            {#each d.vods.lista as v, i (v.uuid || i)}
              <li>
                <button aria-pressed={!d.vods.archivo && vodElegido === i} onclick={() => elegirVod(i)}>
                  <div class="fila">
                    {#if v.miniatura && v.miniatura.startsWith("https://")}
                      <img class="mini-vod" src={v.miniatura} alt="" />
                    {/if}
                    <div class="info-vod">
                      <b>{v.titulo || "Sin título"}</b>
                      <small>{v.inicio > 0 ? `${fmtFecha(v.inicio, true)}, ` : ""}{fmtDuracionMin(v.duracion)}</small>
                    </div>
                  </div>
                </button>
              </li>
            {/each}
          </ul>
        {/if}

        {#if d.vods.ytdlp}
          <div class="fila">
            <span class="nota">yt-dlp {d.vods.ytdlp}</span>
            <button class="chico" disabled={!!d.preparar.bajando} onclick={() => pedir("actualizar_ytdlp")}>Actualizar yt-dlp</button>
          </div>
        {/if}

        <h2>Video propio</h2>
        <p class="nota">Un video de tu compu, por ejemplo un directo grabado. Sin chat, se buscan solo los gritos y las carcajadas.</p>
        <div class="fila">
          <button onclick={() => pedir("elegir_video")}>Elegir video…</button>
        </div>
        {#if d.vods.archivo}
          <p class="muestra">{d.vods.archivo.nombre}, {fmtDuracionMin(d.vods.archivo.duracion)}</p>
        {/if}
      </section>{/if}

      <section>
        <h2>{conGuion ? "Video largo" : "Analizar"}</h2>
        {#if !conGuion}
        <p class="nota">
          {#if d.vods.archivo}
            {d.vods.archivo.nombre}, {fmtDuracionMin(d.vods.archivo.duracion)}
          {:else if vodElegido !== null && d.vods.lista[vodElegido]}
            {@const v = d.vods.lista[vodElegido]}
            {v.titulo || "Sin título"}, {fmtDuracionMin(v.duracion)}
          {:else}
            Elegí un VOD de la lista o un video de tu compu.
          {/if}
        </p>

        <Campo nombre="Sacar">
          <select bind:value={modoVod}>
            <option value="historia">Un video largo con una historia</option>
            {#each d.opciones.modos_vod as [k, n] (k)}<option value={k}>{n}</option>{/each}
          </select>
        </Campo>
        <p class="nota">{modoVod === "historia" ? "Escucha el video entero, busca qué historia o qué tema hay adentro y te propone un guion con principio y final. Lo revisás y recién ahí se arma." : modoVod === "auto" ? "Unos cuatro clips por hora de video, entre 5 y 20." : modoVod.startsWith("recopilacion") ? "Busca los mejores momentos con un minuto de contexto cada uno y los une en un video horizontal, en orden y con capítulos. Los clips sueltos también quedan en Clips." : modoVod.includes("fuertes") ? "Fuertes: el chat a 4 veces lo normal o más, un grito parecido, o los dos juntos. Puede no salir ninguno." : ""} {modoVod !== "historia" && d.preparar.voz && d.ajustes.talk !== false ? "Se cortan algunos de más y quedan los mejores por lo que se dice." : ""} {modoVod === "historia" ? "" : "Largo, sensibilidad, calidad y voz se cambian en Ajustes."}</p>
        {/if}

        <div class="fila">
          {#if d.vods.escaneando}
            <button onclick={() => pedir("cancelar_vod")}>Cancelar</button>
          {:else if modoVod === "historia"}
            <!-- Los botones están abajo, con el guion -->
          {:else if d.vods.archivo}
            <button class="principal" onclick={() => pedir("analizar_archivo", { modo: modoVod })}>Buscar gritos</button>
          {:else if vodElegido !== null && d.vods.lista[vodElegido]}
            <button class="principal" onclick={() => pedir("analizar_vod", { indice: vodElegido, modo: modoVod })}>Buscar momentos</button>
          {/if}
        </div>

        {#if d.vods.escaneo_progreso !== null}
          <progress value={d.vods.escaneo_progreso} max="1"></progress>
        {/if}
        {#if d.vods.escaneo_estado}
          <p class="nota">{d.vods.escaneo_estado}</p>
        {/if}

        {#if modoVod === "historia"}
          <VideoLargo indice={vodElegido} listo={!!d.vods.archivo || !!d.vods.lista[vodElegido]} archivo={!!d.vods.archivo} />
        {/if}
        {#if modoVod === "historia" || modoVod.startsWith("recopilacion")}
          {#if d.exportacion.progreso !== null}
            <progress value={d.exportacion.progreso} max="1"></progress>
            <div class="fila"><span class="nota">{d.exportacion.estado?.texto}</span><button class="chico" onclick={() => pedir("cancelar_exportacion")}>Cancelar</button></div>
          {:else if d.exportacion.estado && !d.exportacion.estado.bien}
            <p class="alerta">{d.exportacion.estado.texto}</p>
          {/if}
          <VideoArmado />
        {/if}

        {#if modoVod !== "historia" || d.vods.escaneando}
        <div class="grafico-vod-caja" onpointermove={moverHoverVod} onpointerleave={() => (hoverVod = null)}>
          <svg class="grafico-vod" viewBox="0 0 360 64" preserveAspectRatio="none" aria-label="Actividad del VOD">
            {#each d.vods.grafico.columnas ?? [] as v, i (i)}
              {#if v != null && v > 0}
                {@const alto = Math.max(1, Math.min(1, v / (d.vods.grafico.tope || 1)) * 58)}
                <rect x={i} y={62 - alto} width="1" height={alto} fill="var(--suave)" />
              {/if}
            {/each}
            {#each puntosVozSvg(d.vods.grafico.voz) as pts, i (i)}
              <polyline points={pts} fill="none" stroke="var(--bien)" stroke-width="1.2" />
            {/each}
            {#if d.vods.grafico.duracion > 0}
              {#each d.vods.grafico.marcas ?? [] as at, i (i)}
                {@const x = (at / d.vods.grafico.duracion) * 360}
                <line x1={x} y1="2" x2={x} y2="62" stroke="var(--vivo)" stroke-width="2" />
              {/each}
            {/if}
          </svg>
          {#if hoverVod !== null}
            <small class="hora-vod">{fmtHoraLarga(hoverVod)}</small>
          {/if}
        </div>

        {/if}
        {#if modoVod !== "historia"}
        <Registro lineas={d.vods.escaneo_registro} vacio="Acá aparecen los momentos que se encuentren." />
        <p class="nota">Se mide el chat de todo el stream y, a la vez, se escucha el audio para encontrar gritos y carcajadas. Después se baja solo el video de los momentos elegidos. Un VOD de 12 horas tarda unos 15 minutos.</p>
        {/if}
      </section>
    </div>

  {:else if pestana === "clips"}
    <div class="dos">
      <section>
        <div class="fila cabecera">
          <h2>Clips ({clipsFiltrados.length})</h2>
          <div class="fila">
            <button class="chico" onclick={() => pedir("abrir_carpeta")}>Abrir carpeta</button>
            <button class="chico" onclick={() => pedir("abrir_exportados")}>Ver exportados</button>
          </div>
        </div>

        <div class="fila bandejas" role="group" aria-label="Bandeja">
          {#each BANDEJAS as [k, n] (k)}<button class="chico" aria-pressed={bandeja === k} onclick={() => { bandeja = k; seleccionados = []; }}>{n} ({enBandeja(k)})</button>{/each}
        </div>
        {#if bandeja === "" && enBandeja("")}
          <div class="fila"><button class="principal" onclick={() => (revisando = true)}>Revisar rápido</button><span class="nota">Los pasa uno atrás del otro y decidís con las flechas.</span></div>
        {:else if bandeja === "discarded" && enBandeja("discarded")}
          <div class="fila"><Borrar nombre="Borrar del disco los descartados" seguro="Sí, borrar {enBandeja('discarded')} del disco" borrar={() => pedir("vaciar_descartados", {}, "Descartados borrados")} /></div>
        {/if}

        <div class="fila filtros">
          <Llave nombre="Favoritos" puesta={soloFavoritos} cambiar={(v) => (soloFavoritos = v)} />
          <Llave nombre="Mejores primero" puesta={mejoresPrimero} cambiar={(v) => (mejoresPrimero = v)} />
          <select bind:value={motivoFiltro}>
            <option value="">Cualquier motivo</option>
            {#each d.opciones.motivos as [k, n] (k)}<option value={k}>{n}</option>{/each}
          </select>
          {#if clipsFiltrados.length > 1}
            {#if visiblesTildados.length === clipsFiltrados.length}
              <button class="chico" onclick={() => (seleccionados = [])}>Destildar todos</button>
            {:else}
              <button class="chico" onclick={() => (seleccionados = clipsFiltrados.map((c) => c.id))}>Tildar todos</button>
            {/if}
          {/if}
        </div>

        <ul class="lista">
          {#each clipsFiltrados as c (c.id)}
            <li class="con-llave fila-clip">
              <input type="checkbox" checked={seleccionados.includes(c.id)} onchange={() => alternarSeleccion(c.id)} aria-label={`Seleccionar ${c.nombre}`} />
              <button aria-pressed={clipElegidoId === c.id} onclick={() => seleccionarClip(c)}>
                {#if c.miniatura}
                  <img class="mini-lista" src={convertFileSrc(c.miniatura)} alt="" />
                {:else}
                  <small class="mini-lista sin-imagen">Sin imagen</small>
                {/if}
                <b>{c.nombre}</b>
                <span>{c.favorito ? "Favorito" : ""}</span>
                <small>{fmtFecha(c.t)}, {Math.round(c.duracion)} s{mejoresPrimero && c.puntaje ? `, puntaje ${Math.round(c.puntaje)}` : ""}</small>
              </button>
            </li>
          {:else}
            <li class="vacio">{d.clips?.length ? bandeja === "" ? "No queda nada por revisar con este filtro." : "No hay clips en esta bandeja con este filtro." : "Todavía no hay clips. Aparecen acá cuando se corta un momento."}</li>
          {/each}
        </ul>

        {#if visiblesTildados.length > 0 || d.exportacion.progreso !== null}
          <div class="fila">
            {#if visiblesTildados.length > 0}
              <button class="principal" onclick={() => pedir("exportar", { ids: visiblesTildados })}>
                {visiblesTildados.length > 1 ? `Exportar seleccionados (${visiblesTildados.length})` : "Exportar seleccionado"}
              </button>
              {#if visiblesTildados.length > 1 && !largo}<button onclick={empezarLargo}>Unir en una recopilación</button>{/if}
              {#each BANDEJAS.slice(0, 4).filter(([k]) => k !== bandeja) as [k, n] (k)}<button class="chico" onclick={() => moverA(visiblesTildados, k)}>Pasar a {n}</button>{/each}
            {/if}
            {#if d.exportacion.progreso !== null}
              <button onclick={() => pedir("cancelar_exportacion")}>Cancelar</button>
            {/if}
          </div>
        {/if}

        {#if largo && visiblesTildados.length > 1}
          <form onsubmit={armarLargo}>
            <p class="nota">Un video horizontal de {reloj(duraLargo)} con los {visiblesTildados.length} clips tildados, en el orden en que pasaron. Cada uno queda como capítulo.</p>
            <Campo nombre="Nombre"><input bind:value={largo.nombre} /></Campo>
            <Llave nombre="Con subtítulos" puesta={largo.subtitulos} cambiar={(v) => (largo.subtitulos = v)} />
            <div class="fila">
              <button class="principal" disabled={!largo.nombre.trim() || d.exportacion.progreso !== null}>Armar el video</button>
              <button type="button" onclick={() => (largo = null)}>Cancelar</button>
            </div>
          </form>
        {/if}

        {#if d.exportacion.progreso !== null}
          <progress value={d.exportacion.progreso} max="1"></progress>
        {/if}
        {#if d.exportacion.estado}
          <p class={d.exportacion.estado.bien ? "nota" : "alerta"}>{d.exportacion.estado.texto}</p>
        {/if}
        <VideoArmado />
        <p class="nota">Tildá varios para exportarlos juntos. Cada clip sale con lo que tenga guardado; si nunca lo abriste, con el formato por defecto.</p>
      </section>

      {#if clipActivo}
        <form class="ficha" onsubmit={guardarFicha}>
          {#if clipActivo.miniatura}
            <img class="mini-detalle" src={convertFileSrc(clipActivo.miniatura)} alt="" />
          {/if}
          <p class="nota">
            {clipActivo.fuente_nombre ? `${clipActivo.fuente_nombre}, ` : ""}{fmtFecha(clipActivo.t, true)}, {Math.round(clipActivo.duracion)} s<br />
            Motivo: {(clipActivo.motivos ?? []).map(nombreMotivo).join(", ")}{clipActivo.etiqueta ? ` (${clipActivo.etiqueta})` : ""}
          </p>
          {#if clipActivo.frase}<p class="nota">Se dice: «{clipActivo.frase}»</p>{/if}
          <Campo nombre="Nombre" ayuda={clipActivo.propuesto && !fichaTitulo ? "Si lo dejás vacío, sale con el nombre propuesto." : ""}><input bind:value={fichaTitulo} placeholder={clipActivo.propuesto || "Nombre del clip"} /></Campo>
          <Campo nombre="Recorte">
            <div class="fila recorte">
              <span>De</span>
              <input class="corto" bind:value={fichaDesde} placeholder="0" />
              <span>a</span>
              <input class="corto" bind:value={fichaHasta} />
              <span>s</span>
              <small>Al exportar dura {reloj(alExportar(clipActivo))}</small>
            </div>
          </Campo>
          <Campo nombre="Formato">
            <select bind:value={fichaFormato}>
              {#each d.opciones.formatos as [k, n] (k)}<option value={k}>{n}</option>{/each}
            </select>
          </Campo>
          <Campo nombre="Estado">
            <select value={clipActivo.revision} onchange={(e) => pedir("revisar", { id: clipActivo.id, estado: e.target.value })}>
              {#each BANDEJAS.slice(0, 4) as [k, n] (k)}<option value={k}>{n}</option>{/each}
            </select>
          </Campo>
          <Llave nombre="Favorito" puesta={clipActivo.favorito} cambiar={() => pedir("alternar_favorito", { id: clipActivo.id })} />

          <div class="fila">
            <button type="button" class="principal" onclick={exportarFicha}>Exportar</button>
            <button type="button" onclick={() => abrirEditor(clipActivo.id)}>Editar</button>
            {#if fichaCambiada}<button type="submit">Guardar</button>{/if}
            <button type="button" onclick={() => pedir("ver_clip", { id: clipActivo.id })}>Ver</button>
            <Borrar nombre="Borrar" seguro="Sí, borrar del disco" borrar={() => borrarClip(clipActivo.id)} />
          </div>

          {#if fichaFormato === "cam_top" && !zonaCamara(clipActivo)}
            <p class="nota">Falta marcar dónde está tu cámara: mientras tanto sale el centro del video. Se marca en Editar, pestaña Formato.</p>
          {/if}

          <h3>Chat durante el clip</h3>
          {#if (clipActivo.chat ?? []).length}
            <ul class="chat-clip">
              {#each clipActivo.chat as m, i (i)}
                <li><small>{fmtSegundos(m.t)}</small> <b>{m.user}:</b> {m.text}</li>
              {/each}
            </ul>
          {:else}
            <p class="nota">Sin mensajes.</p>
          {/if}

          <p class="nota">
            {(clipActivo.exportaciones ?? []).length > 0 ? `Exportado ${clipActivo.exportaciones.length} ${clipActivo.exportaciones.length === 1 ? "vez" : "veces"}.` : "Todavía no se exportó."}
          </p>
        </form>
      {:else}
        <section class="ficha">
          <p class="vacio">Elegí un clip de la lista para ver sus datos o abrir el editor.</p>
        </section>
      {/if}
    </div>

  {:else}
    <div class="dos">
      <section class="angosta">
        <h2>Cuándo cortar</h2>
        <Ajuste tipo="si" clave="auto" nombre="Cortar solo cuando explota el chat" />
        <Ajuste tipo="opciones" clave="sensitivity" nombre="Sensibilidad" opciones={d.opciones.sensibilidades} ayuda="Alta corta más seguido (y algunos clips van a ser flojos); baja, solo lo muy fuerte." />
        <Ajuste tipo="numero" clave="duration" nombre="Largo" min={15} max={120} unidad="s" />
        <Ajuste tipo="numero" clave="after" nombre="Después" min={2} max={40} unidad="s" ayuda="El resto del clip es lo que pasó antes (lo que provocó la reacción)." />
        <Ajuste tipo="numero" clave="cooldown" nombre="Entre dos picos" min={10} max={600} unidad="s" />
        <Ajuste tipo="si" clave="echo" nombre="Cortar cuando muchos escriben lo mismo" ayuda="Varias personas poniendo lo mismo en pocos segundos (un emote, «GOLAZO», «jaja»), aunque el chat no se acelere: tres en un canal chico, seis en uno grande." />
        <Ajuste tipo="si" clave="people_clips" nombre="En los VODs, usar los clips que hizo la gente" ayuda="Busca en Kick los clips públicos de ese vivo: suman puntaje, y dos o más del mismo momento lo vuelven un clip." />

        <h2>Aprender de lo que elegís</h2>
        <Ajuste tipo="si" clave="learn" nombre="Usar lo que guardás y descartás" ayuda="Después de unos cuantos clips revisados de un canal, avisa antes con lo que solés guardar y pide más con lo que solés descartar." />
        {#if d.gustos.length}
          <ul class="gustos">
            {#each d.gustos as g (g.canal)}
              <li><b>{g.canal}</b> {#each g.motivos as m, i (m.motivo)}{i ? "; " : ""}{m.motivo.toLowerCase()}: guardaste {m.guardados} de {m.total}{m.peso > 1.02 ? " (corta más)" : m.peso < 0.98 ? " (corta menos)" : ""}{/each}</li>
            {/each}
          </ul>
          <div class="fila"><Borrar chico nombre="Olvidar lo aprendido" seguro="Sí, olvidar" borrar={() => pedir("olvidar_gustos", {}, "Empieza de cero")} /></div>
        {/if}

        <h2>Voz y subtítulos</h2>
        <Preparar />
        <Ajuste tipo="si" clave="talk" nombre="Escuchar lo que se dice en cada clip" ayuda="Sube lo que tiene una reacción hablada, baja los ruidos sin voz, propone un nombre y no corta a mitad de una frase. Usa solo lo que le sobra al procesador." />
        <Ajuste tipo="si" clave="voice" nombre="Cortar también con los picos de voz" ayuda="Busca gritos y carcajadas en el audio del stream; en el tuyo, en el micrófono de OBS. Hacen falta unos 5 minutos de sonido para saber qué es lo normal." />
        <Ajuste tipo="si" grupo="editor" clave="auto" nombre="Editar solo al abrirlo" ayuda="La primera vez saca los silencios, acerca la imagen en el grito y transcribe si ya está instalado el reconocimiento. Se deshace con Ctrl+Z." />
        <Ajuste tipo="si" grupo="editor" clave="subs" nombre="Subtítulos al exportar" />
        <Ajuste tipo="opciones" grupo="editor" clave="style" nombre="Estilo" opciones={d.opciones.estilos} />
        <Ajuste tipo="si" grupo="editor" clave="upper" nombre="Todo en mayúsculas" />
        <Ajuste tipo="opciones" grupo="editor" clave="model" nombre="Reconocimiento" opciones={d.opciones.modelos} />
        <Ajuste tipo="opciones" grupo="editor" clave="language" nombre="Idioma" opciones={d.opciones.idiomas} ayuda="Si solo hablás castellano, dejalo fijo: entiende mejor el voseo que en automático." />

        <h2>Video y carpeta</h2>
        <Ajuste tipo="opciones" clave="quality" nombre="Calidad" opciones={d.opciones.calidades} />
        <Ajuste tipo="numero" clave="buffer" nombre="Hacia atrás" min={60} max={600} unidad="s" ayuda="Cuánto del stream se guarda para poder cortar. Tiene que ser más que el largo del clip." />
        <Campo nombre="Carpeta">
          <p class="nota ruta">{d.carpeta}</p>
          <div class="fila">
            <button onclick={() => pedir("elegir_carpeta")}>Cambiar carpeta</button>
            <button onclick={() => pedir("abrir_carpeta")}>Abrir</button>
          </div>
        </Campo>
        <Ajuste tipo="numero" clave="keep_days" nombre="Borrar viejos" min={0} max={365} unidad="días (0 = nunca)" />
        <Ajuste tipo="opciones" grupo="editor" clave="layout" nombre="Formato" opciones={d.opciones.formatos} />
        <Ajuste tipo="opciones" grupo="editor" clave="quality" nombre="Exportar en" opciones={CALIDAD_EXPORTAR} />
        <Ajuste tipo="si" grupo="editor" clave="norm" nombre="Volumen parejo al exportar" />
        <Ajuste tipo="si" grupo="editor" clave="fade" nombre="El sonido sube y baja en las puntas" />
      </section>

      <section class="angosta">
        <h2>Mi stream</h2>
        <Ajuste tipo="si" grupo="own" clave="enabled" nombre="Clipear mi stream" />
        <Ajuste tipo="numero" grupo="own" clave="delay" nombre="Retraso" min={0} max={30} unidad="s" />
        <Ajuste grupo="own" clave="command" nombre="Comando" ejemplo="!clip" />
        <Ajuste tipo="opciones" grupo="own" clave="permission" nombre="Pueden usarlo" opciones={PERMISOS} />
        <Ajuste tipo="numero" grupo="own" clave="cooldown" nombre="Espera" min={5} max={600} unidad="s" />
        <Ajuste tipo="numero" grupo="own" clave="min_gift" nombre="Regalos desde" min={1} max={500} unidad="subs" />
        <Ajuste tipo="numero" grupo="own" clave="min_donation" nombre="Donación desde" min={0} max={100000} unidad="(0 = no cortan)" />
        <Ajuste tipo="si" grupo="own" clave="alerts" nombre="Regalos y donaciones" />
        <Ajuste tipo="si" grupo="own" clave="raid" nombre="Raids" />
        <Ajuste tipo="si" grupo="own" clave="delete_replay" nombre="Borrar el replay de OBS" />
        <div class="fila">
          <button onclick={() => pedir("encender_replay", {}, "Orden enviada a OBS")}>Encender replay buffer</button>
        </div>
        <p class="nota">En OBS: Ajustes de salida, Búfer de repetición, activarlo con un tiempo de 2 minutos o más. La conexión con OBS es la del Control Deck.</p>

        <h2>YouTube</h2>
        <p class={d.youtube.conectado ? "muestra" : "nota"}>
          {d.youtube.conectado ? `Conectado: ${d.youtube.canal || "tu canal"}` : "Sin cuenta conectada."}
        </p>
        <div class="fila">
          <button onclick={() => pedir("elegir_credenciales_yt")}>Elegir credenciales…</button>
          {#if d.youtube.tiene_cliente}
            <button class="principal" onclick={() => pedir("conectar_yt")}>
              {d.youtube.conectado ? "Volver a conectar" : "Conectar"}
            </button>
          {/if}
          {#if d.youtube.conectado}
            <button onclick={() => pedir("desconectar_yt")}>Desconectar</button>
          {/if}
        </div>
        {#if d.youtube.estado}
          <p class={d.youtube.estado.bien ? "nota" : "alerta"}>{d.youtube.estado.texto}</p>
        {/if}
        <Ajuste tipo="opciones" grupo="youtube" clave="privacy" nombre="Visibilidad" opciones={d.opciones.privacidad} />
        <Ajuste grupo="youtube" clave="description" nombre="Descripción" ejemplo="opcional" />
        <Ajuste tipo="si" grupo="youtube" clave="shorts_tag" nombre="Agregar #Shorts" />
        <p class="nota">Una sola vez: en console.cloud.google.com creá un proyecto, habilitá «YouTube Data API v3» en la pantalla de consentimiento agregá tu propio correo como «usuario de prueba» (si no, Google bloquea la conexión) y creá un ID de cliente de tipo «App de escritorio». Bajá el JSON y elegilo acá. Queda guardado solo en esta compu, fuera de las copias de seguridad.</p>
      </section>
    </div>
  {/if}
{/if}

<style>
  .cabecera { justify-content: space-between; align-items: center; }
  .espacio { flex: 1; }
  .gustos { padding-left: 18px; color: var(--suave); font-size: 13px; }
  .fuentes { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 14px; }
  .fuente { padding-bottom: 12px; border-bottom: 1px solid var(--linea); }
  .estado { font-size: 12.5px; font-weight: 600; }
  .estado.bien { color: var(--bien); }
  .estado.aviso { color: var(--aviso); }
  .estado.mal { color: var(--mal); }
  .estado.suave { color: var(--suave); }
  .grafico-actividad { width: 100%; height: 30px; background: var(--bloque); border: 1px solid var(--linea); display: block; margin-top: 6px; }
  .grafico-vod-caja { position: relative; margin: 8px 0; }
  .grafico-vod { width: 100%; height: 64px; background: var(--bloque); border: 1px solid var(--linea); display: block; }
  .hora-vod { position: absolute; top: 4px; right: 6px; color: var(--tinta); background: var(--fondo); padding: 1px 4px; }
  .mini-vod { width: 64px; height: 36px; object-fit: cover; flex: none; }
  .info-vod { display: flex; flex-direction: column; min-width: 0; }
  .filtros { flex-wrap: wrap; gap: 12px; margin-bottom: 10px; }
  .fila-clip button { flex: 1; min-width: 0; display: grid; grid-template-columns: 72px 1fr auto; column-gap: 14px; align-items: center; padding: 8px; background: none; text-align: left; }
  .fila-clip button:hover { background: var(--bloque); }
  .fila-clip b { grid-column: 2; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .fila-clip small { grid-column: 2; }
  .fila-clip span { grid-area: 1 / 3 / 3; }
  .fila-clip .sin-imagen { grid-column: 1; display: grid; place-content: center; background: var(--alto); font-size: 11px; }
  .filtros > select { flex-basis: 170px; }
  .mini-lista { grid-area: 1 / 1 / 3; width: 72px; aspect-ratio: 16 / 9; object-fit: cover; }
  .mini-detalle { width: 100%; max-width: 320px; aspect-ratio: 16 / 9; object-fit: cover; display: block; margin-bottom: 8px; }
  .corto { width: 72px; }
  .recorte > .corto { flex: 0 1 72px; min-width: 0; }
  .recorte { flex-wrap: nowrap; }
  .chat-clip { list-style: none; padding: 0; margin: 0; max-height: 180px; overflow-y: auto; font-size: 12.5px; color: var(--suave); }
  .chat-clip li { padding: 2px 0; }
  .ruta { word-break: break-all; margin: 0 0 6px; }
  progress { width: 100%; height: 8px; }
</style>

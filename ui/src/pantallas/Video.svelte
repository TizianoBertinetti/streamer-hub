<script>
  import { pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Campo from "../kit/Campo.svelte";
  import Llave from "../kit/Llave.svelte";
  import Deslizador from "../kit/Deslizador.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const PERMISOS = [["all", "Todos"], ["subs", "Solo subs, VIPs y mods"], ["mods", "Solo mods"]];
  const ROTULOS = [["always", "Siempre"], ["start", "Al empezar"], ["never", "Nunca"]];
  const ENCAJES = [["center", "Al centro"], ["left", "Izquierda"], ["right", "Derecha"], ["full", "Con relleno"]];
  const TIPOS = [["short", "Cortos"], ["music", "Música"], ["video", "Videos"]];
  const MODOS_DURACION = [["full", "Entero"], ["limit", "Recortado"]];

  const d = $derived(pantalla.datos);
  let pestana = $state("videos");
  let linkVideo = $state("");
  let linkCancion = $state("");

  function duracion(segundos) {
    if (!segundos || segundos <= 0) return "?";
    const h = Math.floor(segundos / 3600);
    const m = Math.floor((segundos % 3600) / 60);
    const s = segundos % 60;
    const pad = (n) => String(n).padStart(2, "0");
    return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
  }

  /** Lo que dura la cola, contando los recortes. */
  const total = (cola) => cola.reduce((suma, i) => suma + (i.limite > 0 && i.duracion ? Math.min(i.limite, i.duracion) : i.limite || i.duracion || 0), 0);

  function etiquetaTipo(tipo) {
    if (tipo === "short") return "Corto";
    if (tipo === "music") return "Música";
    return "Video";
  }

  function detalleItem(item) {
    const plat = item.plataforma === "youtube" ? "YT" : "TK";
    const tiempo = item.limite > 0 ? `${duracion(item.duracion)} (corta a ${item.limite}s)` : duracion(item.duracion);
    return `${plat}, ${etiquetaTipo(item.tipo)}, ${tiempo}, @${item.usuario}`;
  }

  async function agregar(canal) {
    const texto = (canal === "canciones" ? linkCancion : linkVideo).trim();
    if (!texto) return;
    if ((await pedir("agregar", { canal, texto }, "Agregado")) !== undefined) {
      if (canal === "canciones") linkCancion = "";
      else linkVideo = "";
    }
  }

  async function cambiarSegundosLimite(tipo, valorActual, e) {
    const n = Number.parseInt(e.target.value, 10);
    const nuevo = Number.isNaN(n) ? valorActual : Math.min(3600, Math.max(5, n));
    if (nuevo !== valorActual) await pedir("limite", { tipo, segundos: nuevo });
    e.target.value = nuevo;
  }
</script>

<Pestanas
  opciones={[["videos", "Videos"], ["canciones", "Canciones"], ["ajustes", "Ajustes"], ["ajustes_canciones", "Ajustes de canciones"]]}
  bind:elegida={pestana}
/>

{#if pestana === "videos" || pestana === "canciones"}
  {@const esCanciones = pestana === "canciones"}
  {@const canal = esCanciones ? "canciones" : "video"}
  {@const ch = esCanciones ? d.canciones : d.video}
  <div class="dos">
    <section>
      {#if esCanciones}
        <Ajuste tipo="si" clave="enabled" accion="ajuste_canciones" ajustes={ch.ajustes} nombre="Aceptar pedidos de canciones por chat" />
      {:else}
        <Ajuste tipo="si" clave="enabled" nombre="Aceptar pedidos de videos por chat" />
      {/if}

      <h2>{esCanciones ? "Suena ahora" : "Reproduciendo"}</h2>
      {#if ch.actual}
        <p class="muestra">
          <b>{ch.actual.titulo || ch.actual.id}</b>
          <br />
          <span>{detalleItem(ch.actual)}{ch.pausado ? ", En pausa" : ""}</span>
        </p>
      {:else}
        <p class="nota">{esCanciones ? "No suena ninguna canción." : "No hay nada reproduciéndose."}</p>
      {/if}

      <div class="fila">
        <button class="principal" disabled={!ch.actual && !ch.cola.length} onclick={() => pedir("siguiente", { canal })}>Siguiente</button>
        {#if ch.actual}
          <button onclick={() => pedir("pausar", { canal })}>{ch.pausado ? "Reanudar" : "Pausar"}</button>
        {/if}
        <button disabled={!ch.actual} onclick={() => pedir("detener", { canal })}>Detener</button>
      </div>

      <Campo nombre="Volumen">
        <Deslizador valor={ch.ajustes.volume ?? 100} guardar={(valor) => pedir("volumen", { canal, valor })} />
      </Campo>
      {#if !esCanciones}
        <p class="nota">Solo YouTube; el volumen de TikTok se maneja desde OBS.</p>
      {:else}
        <p class="nota">Suenan en la misma fuente de navegador de VideoShare, sin mostrar el video. Si el chat pide un video, la canción se pausa y después sigue.</p>
      {/if}

      <h2>Cola ({ch.cola.length}{ch.cola.length ? `, ${duracion(total(ch.cola))}` : ""})</h2>
      <ul class="lista">
        {#each ch.cola as item, i (item.queue_id)}
          <li class="cola-item">
            <div>
              <b>{i + 1}. {item.titulo || item.id}</b>
              <span>{detalleItem(item)}</span>
            </div>
            <div class="fila">
              {#if i > 1}<button class="chico" onclick={() => pedir("primero", { canal, id: item.queue_id })}>Primero</button>{/if}
              {#if i > 0}
                <button class="chico" onclick={() => pedir("subir", { canal, id: item.queue_id })}>Subir</button>
              {/if}
              {#if i + 1 < ch.cola.length}
                <button class="chico" onclick={() => pedir("bajar", { canal, id: item.queue_id })}>Bajar</button>
              {/if}
              <button class="chico peligro" onclick={() => pedir("quitar", { canal, id: item.queue_id })}>Quitar</button>
            </div>
          </li>
        {:else}
          <li class="vacio">La cola está vacía.</li>
        {/each}
      </ul>
      {#if ch.cola.length}
        <div class="fila">
          <Borrar nombre="Vaciar cola" seguro="Sí, vaciar" borrar={() => pedir("vaciar", { canal }, "Cola vaciada")} />
        </div>
      {/if}
    </section>

    <section>
      <h2>{esCanciones ? "Agregar una canción" : "Agregar un video"}</h2>
      <form class="fila" onsubmit={(e) => { e.preventDefault(); agregar(canal); }}>
        {#if esCanciones}
          <input bind:value={linkCancion} placeholder="Nombre de la canción o link de YouTube" />
        {:else}
          <input bind:value={linkVideo} placeholder="Link de YouTube o TikTok" />
        {/if}
        <button class="principal">Agregar</button>
      </form>
      {#if !esCanciones}
        <p class="nota">Pasa los mismos filtros de duración, sin límite de cola.</p>
      {/if}

      <h2>Actividad</h2>
      <Registro
        lineas={ch.registro}
        vacio="Acá aparece cada pedido y lo que se reproduce."
        limpiar={() => pedir("limpiar", { canal })}
      />
    </section>
  </div>
{:else if pestana === "ajustes"}
  <section class="angosta">
    <h2>Pedidos</h2>
    <Ajuste tipo="si" clave="enabled" nombre="Aceptar pedidos de videos por chat" />
    <Ajuste clave="command" nombre="Comando" ejemplo="!play" />
    <Ajuste tipo="opciones" clave="permission" nombre="Quién puede pedir" opciones={PERMISOS} />
    <div class="fila">
      <Ajuste tipo="si" clave="youtube" nombre="YouTube" />
      <Ajuste tipo="si" clave="tiktok" nombre="TikTok" />
    </div>
    <Ajuste tipo="numero" clave="max_per_user" nombre="Por usuario" min={1} max={20} unidad="en cola" />
    <Ajuste tipo="numero" clave="max_queue" nombre="Cola máxima" min={1} max={200} unidad="videos" />
    <Ajuste tipo="numero" clave="user_cooldown" nombre="Espera por usuario" min={0} max={3600} unidad="segundos (0 = sin espera)" />
    <Ajuste tipo="si" clave="autoplay" nombre="Reproducción automática" />
    <Ajuste tipo="numero" clave="gap" nombre="Pausa entre videos" min={0} max={60} unidad="segundos (0 = sin pausa)" />

    <h2>Saltar y moderación</h2>
    <Ajuste clave="skip_command" nombre="Comando para saltar" ejemplo="Vacío: desactivado" />
    <Ajuste tipo="numero" clave="skip_votes" nombre="Votos para saltar" min={0} max={100} unidad="votos (0 = solo mods)" />
    <Ajuste tipo="si" clave="requester_can_skip" nombre="El que pidió el video puede saltarlo" />
    <Ajuste tipo="lista" clave="blocked_users" nombre="Usuarios bloqueados" ejemplo="separados por coma" />
    <Ajuste tipo="lista" clave="blocked_words" nombre="Palabras bloqueadas" ejemplo="separados por coma" ayuda="Se buscan en el título y el canal del video." />

    <h2>Duración</h2>
    {#each TIPOS as [clave, nombre] (clave)}
      {@const permitido = d.ajustes.allowed_kinds?.[clave] ?? true}
      {@const regla = d.ajustes.limits?.[clave] ?? { mode: "full", seconds: 60 }}
      <Campo {nombre}>
        <div class="fila">
          <Llave nombre="Aceptar" puesta={permitido} cambiar={(v) => pedir("limite", { tipo: clave, permitido: v })} />
          <select value={regla.mode ?? "full"} onchange={(e) => pedir("limite", { tipo: clave, modo: e.target.value })}>
            {#each MODOS_DURACION as [k, n] (k)}<option value={k}>{n}</option>{/each}
          </select>
          <input
            type="number"
            min="5"
            max="3600"
            class="corto"
            disabled={!permitido || (regla.mode ?? "full") !== "limit"}
            value={regla.seconds ?? 60}
            onchange={(e) => cambiarSegundosLimite(clave, regla.seconds ?? 60, e)}
          />
          <span>s</span>
        </div>
      </Campo>
    {/each}
    <p class="nota">Cortos: Shorts y TikTok. Música: la categoría Música de YouTube.</p>
    <Ajuste tipo="numero" clave="max_length" nombre="Duración máxima" min={0} max={600} unidad="minutos (0 = sin límite)" ayuda="Para los tipos que se reproducen enteros: lo que dure más se rechaza." />
    <Ajuste tipo="si" clave="respect_start" nombre="Respetar el minuto de inicio del link (?t=)" />
    <Ajuste tipo="si" clave="allow_live" nombre="Aceptar directos (no terminan solos)" />
    <Ajuste tipo="si" clave="fade_out" nombre="Bajar el volumen al final de los videos recortados" />

    <h2>En pantalla</h2>
    <Ajuste tipo="opciones" clave="vertical_fit" nombre="TikTok y Shorts" opciones={ENCAJES} ayuda="Sale solo el video con su forma y se ve el stream a los costados. «Con relleno» ocupa toda la pantalla." />
    <Ajuste tipo="opciones" clave="tag_mode" nombre="Rótulo «pedido por»" opciones={ROTULOS} />
    <Ajuste tipo="numero" clave="tag_seconds" nombre="Mostrar durante" min={2} max={120} unidad="segundos" />
    <Ajuste tipo="si" clave="show_title" nombre="Mostrar el título del video en el rótulo" />
  </section>
{:else}
  {@const sa = d.canciones.ajustes}
  <section class="angosta">
    <h2>Pedidos de canciones</h2>
    <Ajuste clave="command" accion="ajuste_canciones" ajustes={sa} nombre="Comando" ejemplo="!sr" />
    <Ajuste tipo="si" clave="search" accion="ajuste_canciones" ajustes={sa} nombre="Se puede pedir por el nombre, sin link" />
    <Ajuste tipo="opciones" clave="permission" accion="ajuste_canciones" ajustes={sa} nombre="Quién puede pedir" opciones={PERMISOS} />
    <Ajuste tipo="numero" clave="max_per_user" accion="ajuste_canciones" ajustes={sa} nombre="Por usuario" min={1} max={20} unidad="en cola" />
    <Ajuste tipo="numero" clave="max_queue" accion="ajuste_canciones" ajustes={sa} nombre="Cola máxima" min={1} max={200} unidad="canciones" />
    <Ajuste tipo="numero" clave="user_cooldown" accion="ajuste_canciones" ajustes={sa} nombre="Espera por usuario" min={0} max={3600} unidad="segundos (0 = sin espera)" />
    <Ajuste tipo="numero" clave="max_length" accion="ajuste_canciones" ajustes={sa} nombre="Duración máxima" min={0} max={180} unidad="minutos (0 = sin límite)" />
    <Ajuste tipo="si" clave="only_music" accion="ajuste_canciones" ajustes={sa} nombre="Aceptar solo música" ayuda="Rechaza lo que YouTube no tenga en su categoría Música." />
    <Ajuste clave="skip_command" accion="ajuste_canciones" ajustes={sa} nombre="Comando para saltar" ejemplo="Vacío: desactivado" />
    <Ajuste tipo="numero" clave="skip_votes" accion="ajuste_canciones" ajustes={sa} nombre="Votos para saltar" min={0} max={100} unidad="votos (0 = solo mods)" />
    <Ajuste tipo="lista" clave="blocked_users" accion="ajuste_canciones" ajustes={sa} nombre="Usuarios bloqueados" ejemplo="separados por coma" />
    <Ajuste tipo="lista" clave="blocked_words" accion="ajuste_canciones" ajustes={sa} nombre="Palabras bloqueadas" ejemplo="separados por coma" />

    <h2>Rótulo en pantalla</h2>
    <Ajuste tipo="opciones" clave="tag_mode" accion="ajuste_canciones" ajustes={sa} nombre="Mostrar" opciones={ROTULOS} />
    <Ajuste tipo="numero" clave="tag_seconds" accion="ajuste_canciones" ajustes={sa} nombre="Durante" min={2} max={120} unidad="segundos" />

    <h2>Con videos de VideoShare</h2>
    <Ajuste tipo="si" clave="overlap" accion="ajuste_canciones" ajustes={sa} nombre="La música sigue sonando mientras hay un video" ayuda="Apagada, la música se pausa mientras dura el video. Se aplica al empezar el próximo pedido." />
    <Ajuste tipo="numero" clave="duck" accion="ajuste_canciones" ajustes={sa} nombre="Volumen de la música con video" min={0} max={100} unidad="%" />
  </section>
{/if}

<style>
  .cola-item { display: flex; justify-content: space-between; align-items: center; gap: 12px; padding: 8px 0; border-bottom: 1px solid var(--linea); }
  .cola-item b { display: block; }
  .cola-item span { font-size: 13px; color: var(--suave); }
  .corto { width: 84px; }
</style>

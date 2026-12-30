<script>
  import { pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Campo from "../kit/Campo.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const MODOS = [["anarchy", "Anarquía"], ["democracy", "Democracia"]];
  const PLATAFORMAS = [["kick", "Kick"], ["tiktok", "TikTok"], ["twitch", "Twitch"], ["youtube", "YouTube"]];

  const d = $derived(pantalla.datos);
  const activo = $derived(d.ajustes?.enabled ?? false);
  const modo = $derived(d.ajustes?.mode ?? "anarchy");
  const tituloVentana = $derived(d.ajustes?.window_title ?? "");

  let pestana = $state("vivo");
  let presetElegido = $state("");
  let comandos = $state([]);

  $effect(() => {
    if (!presetElegido && d.ajustes?.preset) presetElegido = d.ajustes.preset;
  });

  // Como texto: solo se vuelve a cargar si cambió de verdad, no en cada novedad del motor.
  const comandosGuardados = $derived(JSON.stringify(d.ajustes?.commands ?? []));
  $effect(() => {
    comandos = JSON.parse(comandosGuardados).map((c) => ({ command: c.command ?? "", keys: c.keys ?? "", hold_ms: c.hold_ms ?? 150 }));
  });

  async function guardarComandos(lista = comandos) {
    await pedir("guardar_comandos", { comandos: lista });
  }

  async function agregarComando() {
    let nombre = "nuevo";
    for (let n = 2; comandos.some((c) => c.command === nombre); n++) nombre = `nuevo${n}`;
    const lista = [...comandos, { command: nombre, keys: "W", hold_ms: 200 }];
    comandos = lista;
    await guardarComandos(lista);
  }

  async function quitarComando(indice) {
    const lista = comandos.filter((_, i) => i !== indice);
    comandos = lista;
    await guardarComandos(lista);
  }

  async function cargarPreset() {
    const nombre = presetElegido || d.presets?.[0];
    if (nombre) await pedir("cargar_preset", { preset: nombre }, "Preset cargado");
  }

  async function cambiarVentana(e) {
    await pedir("ventana", { titulo: e.target.value });
  }
</script>

<Pestanas opciones={[["vivo", "En vivo"], ["comandos", "Comandos"], ["ajustes", "Ajustes"]]} bind:elegida={pestana} />

{#if pestana === "vivo"}
  <section class="vivo">
    <div class="fila cabecera">
      <button class={activo ? "peligro grande" : "principal grande"} disabled={!activo && !tituloVentana} onclick={() => pedir("activar", { valor: !activo })}>
        {activo ? "Detener Kick Plays" : "Activar Kick Plays"}
      </button>
      <div class="fila">
        {#each MODOS as [clave, nombre] (clave)}
          <button aria-pressed={modo === clave} onclick={() => pedir("ajuste", { clave: "mode", valor: clave })}>{nombre}</button>
        {/each}
      </div>
    </div>

    {#if d.ventana.aviso}
      <p class="alerta">{d.ventana.aviso}</p>
    {:else if !tituloVentana}
      <p class="alerta">Para activarlo, primero elegí la ventana del juego acá abajo.</p>
    {:else if d.ventana.activa}
      <p class="estado-bien">El juego es la ventana activa.</p>
    {:else}
      <p class="nota">El juego no es la ventana activa ahora.</p>
    {/if}

    <Campo nombre="Ventana del juego" ayuda="Por seguridad, las teclas solo se mandan si la ventana activa es la del juego: si estás en OBS o en el chat, no se escribe nada.">
      <div class="fila">
        <input value={tituloVentana} placeholder="parte del título, ej.: GTA: San Andreas" onchange={cambiarVentana} />
        <button onclick={() => pedir("detectar")} disabled={d.detectando}>
          {d.detectando ? "Pasá al juego…" : "Detectar (3 s)"}
        </button>
      </div>
      {#if d.ajustes?.window_process}<small>Solo si es del programa {d.ajustes.window_process}</small>{/if}
    </Campo>

    <h2>Último comando</h2>
    {#if d.ultimo}
      <p class="muestra">
        <b>{d.ultimo.comando.toUpperCase()}</b>, {d.ultimo.votos != null ? `${d.ultimo.votos} votos` : `@${d.ultimo.usuario}`}, teclas: {d.ultimo.teclas}
      </p>
    {:else}
      <p class="vacio">Todavía no hubo comandos.</p>
    {/if}

    {#if activo && modo === "democracy"}
      <h2>Votación en curso</h2>
      <p class="nota">
        {#if d.votacion.votos.length}
          {d.votacion.votos.map((v) => `${v.comando} (${v.votos})`).join(", ")}, se ejecuta en {d.votacion.faltan} s
        {:else}
          Sin votos, se ejecuta en {d.votacion.faltan} s
        {/if}
      </p>
    {/if}

    <h2>Actividad</h2>
    <Registro lineas={d.registro} vacio="Acá aparece cada tecla que mande el chat." limpiar={() => pedir("limpiar")} />
  </section>
{:else if pestana === "comandos"}
  <section class="comandos">
    <Campo nombre="Preset">
      <div class="fila">
        <select bind:value={presetElegido}>
          {#each d.presets as nombre (nombre)}
            <option value={nombre}>{nombre}</option>
          {/each}
        </select>
        {#if comandos.length}
          <Borrar nombre="Cargar" seguro="Sí, reemplazar mis comandos" borrar={cargarPreset} />
        {:else}
          <button onclick={cargarPreset}>Cargar</button>
        {/if}
      </div>
    </Campo>

    {#if !d.validacion.ok}
      <p class="alerta">{d.validacion.errores.join("; ")}</p>
    {:else}
      <p class="nota">{d.validacion.cantidad} comandos listos.</p>
    {/if}

    <div class="filas-comandos">
      {#if comandos.length}<div class="fila-cmd titulos"><span>Lo que escribe el chat</span><span>Teclas</span><span>Duración</span></div>{/if}
      {#each comandos as fila, i (i)}
        <div class="fila-cmd">
          <input bind:value={fila.command} aria-label="Comando" placeholder="comando" onchange={() => guardarComandos()} />
          <input bind:value={fila.keys} aria-label="Teclas" placeholder="teclas" onchange={() => guardarComandos()} />
          <input type="number" min="30" max="5000" bind:value={fila.hold_ms} aria-label="Duración en milisegundos" placeholder="ms" onchange={() => guardarComandos()} />
          <span class="unidad">ms</span>
          <span class="acciones"><Borrar chico nombre="Quitar" seguro="Sí, quitar" borrar={() => quitarComando(i)} /></span>
        </div>
      {:else}
        <p class="vacio">No hay comandos cargados.</p>
      {/each}
    </div>

    <div class="fila">
      <button class="principal" onclick={agregarComando}>Agregar comando</button>
    </div>

    <p class="nota">
      Comando del chat, teclas y duración en milisegundos. Teclas: letras, números, SPACE, ENTER, SHIFT, CTRL, ALT, UP/DOWN/LEFT/RIGHT, F1–F12, NUM0–NUM9. Varias juntas con +, ej.: W+SPACE.
    </p>
  </section>
{:else}
  <section class="angosta">
    <Ajuste clave="prefix" nombre="Prefijo" ejemplo="vacío = el comando solo, ej.: arriba" />
    <Ajuste tipo="numero" clave="user_cooldown" nombre="Espera por persona" min={0} max={60} unidad="segundos" />
    <Ajuste tipo="numero" clave="max_per_second" nombre="Máximo por segundo" min={1} max={20} unidad="comandos" />
    <Ajuste tipo="numero" clave="vote_seconds" nombre="Votación (democracia)" min={2} max={60} unidad="segundos" />
    <h3>Plataformas</h3>
    {#each PLATAFORMAS as [clave, nombre] (clave)}
      <Ajuste tipo="si" grupo="platforms" {clave} {nombre} />
    {/each}
  </section>
{/if}

<style>
  .vivo, .comandos { display: flex; flex-direction: column; gap: 14px; }
  .cabecera { justify-content: space-between; flex-wrap: wrap; gap: 12px; }
  .grande { padding: 12px 20px; font-size: 16px; font-weight: 650; }
  .estado-bien { color: var(--bien); margin: 0; }
  .filas-comandos { display: flex; flex-direction: column; gap: 8px; }
  .fila-cmd { display: grid; grid-template-columns: 1fr 1fr 80px 20px 160px; gap: 8px; align-items: center; }
  .titulos { color: var(--suave); font-size: 13px; }
  .fila-cmd > input { width: 100%; min-width: 0; }
  .acciones { display: flex; gap: 6px; }
  .unidad { color: var(--suave); font-size: 13px; }
</style>

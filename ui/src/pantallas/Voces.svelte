<script>
  import { avisar, pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Campo from "../kit/Campo.svelte";
  import Llave from "../kit/Llave.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Deslizador from "../kit/Deslizador.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const PERMISOS = [["all", "Todos"], ["subs", "Solo subs, VIPs y mods"], ["mods", "Solo mods"]];
  const PLATAFORMAS = [["kick", "Kick"], ["tiktok", "TikTok"], ["twitch", "Twitch"], ["youtube", "YouTube"]];
  const PLANTILLAS = [
    ["follow", "Follow"],
    ["sub", "Sub"],
    ["resub", "Resub"],
    ["gift", "Regalo"],
    ["bits", "Bits"],
    ["donation", "Donación"],
    ["raid", "Raid"],
    ["other", "Otros"],
  ];

  const d = $derived(pantalla.datos);
  let pestana = $state("vivo");
  let filtro = $state("");
  let vozElegidaNombre = $state("");
  let textoPrueba = $state("Hola, esto es una prueba de voz.");
  let diccionario = $state("");
  let diccionarioEditado = $state(false);
  let onlineElegida = $state("");
  let neuronalElegida = $state("");

  const vozElegida = $derived(d.voces?.find((v) => v.nombre === vozElegidaNombre) ?? null);
  const onlineActual = $derived(d.en_linea?.lista?.find((v) => v.clave === onlineElegida) ?? d.en_linea?.lista?.[0] ?? null);
  const neuronalActual = $derived(d.neuronales?.lista?.find((v) => v.clave === neuronalElegida) ?? d.neuronales?.lista?.[0] ?? null);

  $effect(() => {
    if (!diccionarioEditado) diccionario = d.diccionario ?? "";
  });

  $effect(() => {
    if (d.en_linea?.lista?.length && !d.en_linea.lista.some((v) => v.clave === onlineElegida)) {
      onlineElegida = d.en_linea.lista[0].clave;
    }
  });

  $effect(() => {
    if (d.neuronales?.lista?.length && !d.neuronales.lista.some((v) => v.clave === neuronalElegida)) {
      neuronalElegida = d.neuronales.lista[0].clave;
    }
  });

  async function guardarDiccionario() {
    const res = await pedir("guardar_diccionario", { texto: diccionario });
    if (res) {
      diccionario = res.texto ?? diccionario;
      diccionarioEditado = false;
      avisar(`Diccionario guardado: ${res.cantidad} reemplazos.`);
    }
  }

  async function alternarOnline() {
    if (!onlineActual) return;
    const msg = await pedir("voz_en_linea", { clave: onlineActual.clave });
    if (msg) avisar(msg);
  }

  async function borrarNeuronal() {
    if (!neuronalActual) return;
    const msg = await pedir("borrar_neuronal", { clave: neuronalActual.clave });
    if (msg) avisar(msg);
  }
</script>

<Pestanas opciones={[["vivo", "En vivo"], ["voces", "Voces"], ["ajustes", "Ajustes"]]} bind:elegida={pestana} />

{#if pestana === "vivo"}
  <div class="dos">
    <section>
      <h2>Cola de mensajes</h2>
      <div class="fila">
        <Llave nombre="TTS activado" puesta={d.activo} cambiar={(v) => pedir("ajuste", { clave: "enabled", valor: v })} />
      </div>
      <p class="muestra">{d.leyendo ? `Leyendo: ${d.leyendo}` : d.activo && !d.listo ? "Preparando las voces…" : d.en_pausa ? "En pausa" : "En silencio"}</p>

      <div class="fila">
        <button class="principal" onclick={() => pedir("omitir")} disabled={!d.leyendo}>Omitir actual</button>
        <button onclick={() => pedir("pausar")}>{d.en_pausa ? "Reanudar" : "Pausar"}</button>
        <Borrar nombre="Vaciar" seguro="Sí, vaciar la cola" borrar={() => pedir("vaciar")} disabled={!d.cola.length} />
      </div>

      <ul class="lista">
        {#each d.cola as item, i (item.id)}
          <li class="en-cola"><b>{i + 1}.</b><span>{item.texto}</span><button class="chico" onclick={() => pedir("quitar", { id: item.id })}>Quitar</button></li>
        {:else}
          <li class="vacio">No hay mensajes en cola.</li>
        {/each}
      </ul>
    </section>

    <section class="ficha">
      <h2>Registro en vivo</h2>
      <Registro lineas={d.registro} vacio="Acá aparece cada mensaje leído o filtrado." limpiar={() => pedir("limpiar")} />
    </section>
  </div>
{:else if pestana === "voces"}
  <div class="dos">
    <section>
      <h2>Voces disponibles</h2>
      {#if d.voces.length > 8}<input bind:value={filtro} placeholder="Buscar una voz" aria-label="Buscar una voz" />{/if}
      <ul class="lista">
        {#each d.voces.filter((v) => `${v.corto} ${v.comando}`.toLowerCase().includes(filtro.trim().toLowerCase())) as v (v.nombre)}
          <li>
            <button aria-pressed={vozElegida?.nombre === v.nombre} class:apagado={!v.activa} onclick={() => (vozElegidaNombre = v.nombre)}>
              <b>{v.corto}</b>
              <span>{v.comando}</span>
              <small>{v.nombre === d.ajustes.default_voice ? "Por defecto" : !v.activa ? "Apagada" : v.tipo}</small>
            </button>
          </li>
        {:else}
          <li class="vacio">{filtro ? "Ninguna voz coincide." : "Buscando voces instaladas…"}</li>
        {/each}
      </ul>
      <p class="nota">Elegí una voz para cambiarle el comando, el volumen, la velocidad o prenderla y apagarla para el chat.</p>

      <h2>Voces en línea</h2>
      <p class="nota">Las voces de Microsoft, más naturales que las de Windows. No piden cuenta y necesitan internet.</p>
      <p class="alerta">Privacidad: el texto de cada mensaje que se lee se manda a Microsoft para armar el audio.</p>
      <Campo nombre="Voz">
        <select bind:value={onlineElegida}>
          {#each d.en_linea.lista as v (v.clave)}
            <option value={v.clave}>{v.agregada ? `${v.nombre} (agregada)` : v.nombre}</option>
          {/each}
        </select>
      </Campo>
      {#if !d.en_linea.disponible}
        <p class="nota">Falta el paquete edge-tts de Python. Instalalo con «py -m pip install edge-tts» y reabrí la app.</p>
      {:else if onlineActual}
        <div class="fila">
          <button class={onlineActual.agregada ? "" : "principal"} onclick={alternarOnline}>
            {onlineActual.agregada ? "Quitar" : "Agregar"}
          </button>
          {#if onlineActual.agregada}
            <button class="chico" onclick={() => pedir("escuchar_en_linea", { clave: onlineActual.clave })}>Escuchar</button>
          {/if}
        </div>
      {/if}

      <h2>Voces neuronales</h2>
      <p class="nota">Suenan mucho más naturales que las de Windows y andan sin internet. Cada voz se baja una sola vez.</p>
      <Campo nombre="Voz">
        <select bind:value={neuronalElegida}>
          {#each d.neuronales.lista as v (v.clave)}
            <option value={v.clave}>{v.bajada ? `${v.nombre} (bajada)` : v.nombre}</option>
          {/each}
        </select>
      </Campo>
      {#if !d.neuronales.disponible}
        <p class="nota">Faltan los archivos del motor de voces (carpeta motor-voz, junto al programa).</p>
      {:else if d.neuronales.progreso !== null}
        <div class="barra"><span style:width={`${Math.min(100, Math.round(d.neuronales.progreso * 100))}%`}></span></div>
      {:else if neuronalActual}
        <div class="fila">
          {#if neuronalActual.bajada}
            <Borrar chico borrar={borrarNeuronal} />
          {:else}
            <button class="principal" onclick={() => pedir("bajar_neuronal", { clave: neuronalActual.clave })}>Bajar voz</button>
          {/if}
        </div>
      {/if}
      {#if d.neuronales.estado}
        <p class={d.neuronales.estado.ok ? "muestra" : "alerta"}>{d.neuronales.estado.texto}</p>
      {/if}

      <h2>Diccionario de pronunciación</h2>
      <Campo nombre="Reemplazos" apilado ayuda="Un reemplazo por línea, con el formato origen=reemplazo.">
        <textarea rows="4" bind:value={diccionario} oninput={() => (diccionarioEditado = true)} placeholder={"xd=jajá\ngg=gé gé"}></textarea>
      </Campo>
      <div class="fila">
        <button class={diccionarioEditado ? "principal" : ""} disabled={!diccionarioEditado} onclick={guardarDiccionario}>Guardar diccionario</button>
        {#if diccionarioEditado}<button onclick={() => (diccionarioEditado = false)}>Descartar cambios</button>{/if}
      </div>
    </section>

    {#if vozElegida}
      <section class="ficha">
        <h2>{vozElegida.corto}</h2>
        <p class="nota">{vozElegida.nombre}</p>
        <Llave nombre="Disponible para el chat" puesta={vozElegida.activa} cambiar={(v) => pedir("voz", { nombre: vozElegida.nombre, enabled: v })} />
        <Campo nombre="Comando de chat">
          <input value={vozElegida.comando} onchange={(e) => pedir("voz", { nombre: vozElegida.nombre, command: e.target.value })} />
        </Campo>
        <Campo nombre="Volumen">
          <Deslizador valor={vozElegida.volumen} guardar={(volume) => pedir("voz", { nombre: vozElegida.nombre, volume })} />
        </Campo>
        <Campo nombre="Velocidad">
          <Deslizador valor={vozElegida.velocidad} min={-10} max={10} unidad="" guardar={(rate) => pedir("voz", { nombre: vozElegida.nombre, rate })} />
        </Campo>
        <Campo nombre="Texto de prueba">
          <input bind:value={textoPrueba} />
        </Campo>
        <div class="fila">
          <button class="principal" onclick={() => pedir("probar_voz", { nombre: vozElegida.nombre, texto: textoPrueba })}>Probar voz</button>
          {#if vozElegida.nombre !== d.ajustes.default_voice}<button onclick={() => pedir("ajuste", { clave: "default_voice", valor: vozElegida.nombre }, "Ahora es la voz por defecto")}>Usar por defecto</button>{/if}
        </div>
      </section>
    {/if}
  </div>
{:else}
  <section class="angosta">
    <h2>Reglas</h2>
    <Ajuste tipo="si" clave="enabled" nombre="TTS activado" />
    <Ajuste tipo="si" clave="read_username" nombre="Leer el nombre de usuario" />
    <Ajuste clave="default_command" nombre="Comando general" ejemplo="!tts" />
    <Campo nombre="Voz por defecto">
      <select value={d.ajustes.default_voice ?? ""} onchange={(e) => pedir("ajuste", { clave: "default_voice", valor: e.target.value })}>
        {#each d.voces as v (v.nombre)}<option value={v.nombre}>{v.corto}</option>{/each}
      </select>
    </Campo>
    <Campo nombre="Salida de audio">
      <select value={d.ajustes.output ?? ""} onchange={(e) => pedir("ajuste", { clave: "output", valor: e.target.value })}>
        <option value="">Predeterminada de Windows</option>
        {#each d.salidas as s (s)}<option value={s}>{s}</option>{/each}
      </select>
    </Campo>
    <Ajuste tipo="opciones" clave="permission" nombre="Quién puede usarlo" opciones={PERMISOS} />
    <Ajuste tipo="numero" clave="max_length" nombre="Largo máximo" min={0} max={1000} unidad="caracteres" />
    <Ajuste tipo="numero" clave="cooldown" nombre="Espera por usuario" min={0} max={3600} unidad="segundos" />
    <Ajuste tipo="numero" clave="max_queue" nombre="Máximo en cola" min={1} max={200} unidad="mensajes" />
    <Ajuste tipo="numero" clave="max_per_user" nombre="Máximo por usuario" min={1} max={50} unidad="mensajes" />
    <Campo nombre="Plataformas">
      <div class="fila">
        {#each PLATAFORMAS as [k, n] (k)}
          <Ajuste tipo="si" grupo="platforms" clave={k} nombre={n} />
        {/each}
      </div>
    </Campo>
    <Ajuste clave="kick_reward" nombre="Canje de Kick" ejemplo="Título exacto del canje (vacío = desactivado)" />
    <Ajuste tipo="lista" clave="banned_words" nombre="Palabras prohibidas" ejemplo="separadas por coma" />
    <Ajuste tipo="lista" clave="blocked_users" nombre="Usuarios bloqueados" ejemplo="separados por coma" />
    <Ajuste clave="mod_prefix" nombre="Prefijo de comandos mods" ejemplo="!tts" />

    <h2>Lectura de alertas</h2>
    <Ajuste tipo="si" clave="read_alerts" nombre="Leer las alertas del stream en voz alta" />
    <p class="nota">Plantillas por tipo de evento. Variables: {"{user}"}, {"{amount}"}, {"{platform}"}.</p>
    {#each PLANTILLAS as [clave, nombre] (clave)}
      <Ajuste grupo="alert_templates" {clave} {nombre} />
    {/each}
  </section>
{/if}

<style>
  .en-cola { display: flex; align-items: center; gap: 10px; padding: 5px 10px; }
  .en-cola span { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .barra { height: 8px; background: var(--linea); overflow: hidden; margin: 8px 0; }
  .barra span { display: block; height: 100%; background: var(--vivo); transition: width .12s; }
</style>

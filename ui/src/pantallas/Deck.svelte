<script>
  import { pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Campo from "../kit/Campo.svelte";
  import Llave from "../kit/Llave.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const d = $derived(pantalla.datos);

  let pestana = $state("botonera");
  let pagina = $state(0);
  let editandoBoton = $state(null);
  let estadoHotkey = $state({ ok: true, mensaje: "" });
  let ultimaCapturaSeq = $state(0);

  let editandoRegla = $state(null);

  let obsHost = $state("localhost");
  let obsPuerto = $state("4455");
  let obsContrasena = $state("");
  let obsCargado = $state(false);

  $effect(() => {
    if (!obsCargado && d.obs) {
      obsHost = d.obs.host ?? "localhost";
      obsPuerto = String(d.obs.puerto ?? 4455);
      obsContrasena = d.obs.contrasena ?? "";
      obsCargado = true;
    }
  });

  $effect(() => {
    const cap = d.tecla_capturada;
    if (cap && cap.seq !== ultimaCapturaSeq && editandoBoton) {
      ultimaCapturaSeq = cap.seq;
      editandoBoton.hotkey = cap.tecla;
      validarHotkey();
    }
  });

  const botonesPagina = $derived(
    d.botones.slice(pagina * d.por_pagina, (pagina + 1) * d.por_pagina),
  );

  function accionDe(id) {
    return d.acciones.find((a) => a.id === id) ?? null;
  }

  function sugerencias(clave, params) {
    if (clave === "scene_name") return d.obs.escenas ?? [];
    if (clave === "source_name") return d.obs.fuentes?.[(params.scene_name ?? "").trim()] ?? [];
    return d.obs.entradas ?? [];
  }

  function abrirBoton(b) {
    const pasos = Array.from({ length: d.max_pasos }, (_, i) => {
      const p = b.then?.[i] ?? {};
      return {
        delay: p.delay ?? 0,
        action_id: p.action_id ?? "",
        params: { scene_name: p.params?.scene_name ?? "", source_name: p.params?.source_name ?? "", input_name: p.params?.input_name ?? "" },
      };
    });
    editandoBoton = {
      id: b.id,
      label: b.label ?? "",
      action_id: b.action_id ?? "",
      hotkey: b.hotkey ?? "",
      params: { scene_name: b.params?.scene_name ?? "", source_name: b.params?.source_name ?? "", input_name: b.params?.input_name ?? "" },
      then: pasos,
    };
    validarHotkey();
  }

  async function validarHotkey() {
    if (!editandoBoton) return;
    const res = await pedir("validar_hotkey", { id: editandoBoton.id, hotkey: editandoBoton.hotkey });
    if (res) estadoHotkey = res;
  }

  async function guardarBoton(e) {
    e.preventDefault();
    if (!editandoBoton) return;
    if ((await pedir("guardar_boton", editandoBoton, "Botón guardado")) !== undefined) {
      editandoBoton = null;
    }
  }

  async function vaciarBoton() {
    const nada = { scene_name: "", source_name: "", input_name: "" };
    const vacio = { id: editandoBoton.id, label: "", action_id: "", hotkey: "", params: nada, then: [] };
    if ((await pedir("guardar_boton", vacio, "Botón vaciado")) !== undefined) editandoBoton = null;
  }

  function abrirRegla(indice = null) {
    const r = indice != null ? d.reglas[indice] : null;
    editandoRegla = {
      indice,
      id: r?.id ?? "",
      enabled: r?.enabled ?? true,
      name: r?.name ?? "Nueva regla",
      event_type: r?.event_type ?? "any",
      platform: r?.platform ?? "any",
      min_amount: r?.min_amount ?? 1,
      action_id: r?.action_id ?? "obs.set_scene",
      action_params: {
        scene_name: r?.action_params?.scene_name ?? "",
        source_name: r?.action_params?.source_name ?? "",
        input_name: r?.action_params?.input_name ?? "",
      },
      revert_delay: r?.revert_delay ?? 0,
    };
  }

  async function guardarRegla(e) {
    e.preventDefault();
    if (!editandoRegla) return;
    if ((await pedir("guardar_regla", editandoRegla, "Regla guardada")) !== undefined) {
      editandoRegla = null;
    }
  }

  async function borrarRegla(indice) {
    if ((await pedir("borrar_regla", { indice }, "Regla borrada")) !== undefined) {
      editandoRegla = null;
    }
  }

  async function guardarObs(e) {
    e.preventDefault();
    await pedir("obs_conectar", { host: obsHost, puerto: obsPuerto, contrasena: obsContrasena });
  }

  function nombreEvento(clave) {
    return d.eventos.find(([k]) => k === clave)?.[1] ?? clave;
  }

  function nombrePlataforma(clave) {
    return d.plataformas.find(([k]) => k === clave)?.[1] ?? clave;
  }
</script>

<Pestanas
  opciones={[["botonera", "Botonera"], ["reglas", "Reglas"], ["ajustes", "OBS y conexión"]]}
  bind:elegida={pestana}
  cambiar={() => {
    editandoBoton = null;
    editandoRegla = null;
  }}
/>

{#if pestana === "botonera"}
  {#if editandoBoton}
    <form class="ficha" onsubmit={guardarBoton}>
      <h2>Configurar botón #{editandoBoton.id + 1}</h2>
      <Campo nombre="Etiqueta">
        <input bind:value={editandoBoton.label} placeholder="Nombre que se ve en la tecla" />
      </Campo>
      <Campo nombre="Acción">
        <select bind:value={editandoBoton.action_id}>
          <option value="">Sin acción</option>
          {#each d.acciones as a (a.id)}
            <option value={a.id}>{a.nombre}{a.alterna ? " (on/off)" : ""}</option>
          {/each}
        </select>
      </Campo>

      {#each accionDe(editandoBoton.action_id)?.params ?? [] as [clave, nombre] (clave)}
        {@const lista = sugerencias(clave, editandoBoton.params)}
        <Campo {nombre}>
          <div class="fila">
            <input bind:value={editandoBoton.params[clave]} placeholder={nombre} />
            {#if lista.length}
              <select
                value=""
                onchange={(e) => {
                  if (e.target.value) editandoBoton.params[clave] = e.target.value;
                  e.target.value = "";
                }}
              >
                <option value="">Elegir…</option>
                {#each lista as op (op)}<option value={op}>{op}</option>{/each}
              </select>
            {/if}
          </div>
        </Campo>
      {/each}

      <Campo nombre="Hotkey global" ayuda={d.capturando ? "Presioná la tecla o la combinación. Esc cancela." : estadoHotkey.mensaje}>
        <div class="fila">
          <input bind:value={editandoBoton.hotkey} placeholder="por ejemplo F10 o Ctrl+Alt+1" onchange={validarHotkey} />
          <button type="button" disabled={d.capturando} onclick={() => pedir("capturar_hotkey")}>
            {d.capturando ? "Presioná…" : "Capturar"}
          </button>
          <button
            type="button"
            onclick={() => {
              editandoBoton.hotkey = "";
              validarHotkey();
            }}
          >
            Borrar
          </button>
        </div>
      </Campo>
      {#if !estadoHotkey.ok}
        <p class="alerta">{estadoHotkey.mensaje}</p>
      {/if}

      <h3>Después, también</h3>
      {#each editandoBoton.then as paso, i (i)}
        <Campo nombre="Paso {i + 1}">
          <div class="fila">
            <input type="number" min="0" max="600" step="0.5" class="num-chico" bind:value={paso.delay} />
            <small>s</small>
            <select bind:value={paso.action_id}>
              <option value="">Nada más</option>
              {#each d.acciones as a (a.id)}
                <option value={a.id}>{a.nombre}{a.alterna ? " (on/off)" : ""}</option>
              {/each}
            </select>
          </div>
        </Campo>
        {#each accionDe(paso.action_id)?.params ?? [] as [clave, nombre] (clave)}
          {@const lista = sugerencias(clave, paso.params)}
          <Campo {nombre}>
            <div class="fila">
              <input bind:value={paso.params[clave]} placeholder={nombre} />
              {#if lista.length}
                <select
                  value=""
                  onchange={(e) => {
                    if (e.target.value) paso.params[clave] = e.target.value;
                    e.target.value = "";
                  }}
                >
                  <option value="">Elegir…</option>
                  {#each lista as op (op)}<option value={op}>{op}</option>{/each}
                </select>
              {/if}
            </div>
          </Campo>
        {/each}
      {/each}
      <p class="nota">Por ejemplo: cambiar de escena y, a los 2 s, silenciar el micrófono. La espera de cada paso cuenta desde el anterior.</p>

      <div class="fila">
        <button class="principal" disabled={!estadoHotkey.ok}>Guardar</button>
        <button type="button" onclick={() => (editandoBoton = null)}>Cancelar</button>
        <Borrar nombre="Vaciar botón" seguro="Sí, vaciar" borrar={vaciarBoton} />
      </div>
    </form>
  {:else}
    <section class="botonera-zona">
      <div class="fila barra-superior">
        <div class="fila">
          {#each Array.from({ length: d.paginas }, (_, i) => i) as p (p)}
            <button aria-pressed={pagina === p} onclick={() => (pagina = p)}>Página {p + 1}</button>
          {/each}
        </div>
        <div class="fila">
          <small class:estado-bien={d.obs.conectado}>{d.obs.conectado ? "OBS conectado" : "OBS desconectado"}</small>
          {#if !d.obs.conectado}<button class="chico" onclick={() => pedir("obs_conectar")}>Reconectar</button>{/if}
          <Ajuste tipo="si" clave="sound_feedback" nombre="Aviso sonoro al alternar" />
        </div>
      </div>

      <div class="grilla">
        {#each botonesPagina as b (b.id)}
          {@const accion = (b.action_id ?? "").trim()}
          {@const vacio = !accion}
          {@const panico = accion === "panic"}
          {@const panicoActivo = panico && b.estado === true}
          {@const nombre = (b.label ?? "").trim() || (vacio ? `Botón ${b.id + 1}` : (accionDe(accion)?.nombre ?? accion))}
          <div class="celda">
            <button
              class="tecla"
              class:vacia={vacio}
              class:panico
              class:panico-activa={panicoActivo}
              class:prendida={b.estado === true && !panicoActivo}
              onclick={() => (vacio ? abrirBoton(b) : pedir("pulsar", { id: b.id }))}
            >
              <span class="hotkey">{b.hotkey || ""}</span>
              <b class="etiqueta">{nombre}</b>
              <small class="estado">
                {#if b.estado === true}Prendido{:else if b.estado === false}Apagado{:else if vacio}Asignar{/if}
              </small>
            </button>
            <button class="chico" onclick={() => abrirBoton(b)}>Configurar</button>
          </div>
        {/each}
      </div>

      <p class="nota">Clic para ejecutar. «Configurar» elige la acción, los pasos que le siguen y la hotkey. Las hotkeys andan aunque la app esté en segundo plano, sin importar qué página se vea.</p>

      <h2>Registro de acciones</h2>
      <Registro lineas={d.registro} vacio="Acá aparece cada botón o regla que se ejecute." limpiar={() => pedir("limpiar")} />
    </section>
  {/if}
{:else if pestana === "reglas"}
  <p class="nota">Ejecutan una acción cuando llega un evento del stream (sub, raid, regalo…).</p>
  <div class="dos">
    <section>
      <ul class="lista">
        {#each d.reglas as r, i (r.id || i)}
          <li class="con-llave">
            <input type="checkbox" checked={r.enabled} title={r.enabled ? "Apagar" : "Prender"} aria-label="{r.name} activa" onchange={() => pedir("alternar_regla", { indice: i })} />
            <button aria-pressed={editandoRegla?.indice === i} class:apagado={!r.enabled} onclick={() => abrirRegla(i)}>
              <b>{r.name}</b>
              <span>{nombreEvento(r.event_type)}, {nombrePlataforma(r.platform)}, mín. {r.min_amount}, {r.descripcion}</span>
              <small>{r.enabled ? "Activa" : "Apagada"}</small>
            </button>
          </li>
        {:else}
          <li class="vacio">Todavía no hay reglas. Creá una con «Nueva regla»: por ejemplo, cambiar de escena cuando llega una raid.</li>
        {/each}
      </ul>
      <button class="principal" onclick={() => abrirRegla(null)}>Nueva regla</button>
    </section>

    {#if editandoRegla}
      <form class="ficha" onsubmit={guardarRegla}>
        <h2>{editandoRegla.indice != null ? "Editar regla" : "Nueva regla"}</h2>
        <Campo nombre="Nombre">
          <input bind:value={editandoRegla.name} placeholder="por ejemplo Celebración por regalos" />
        </Campo>
        <Campo nombre="Tipo de evento">
          <select bind:value={editandoRegla.event_type}>
            {#each d.eventos as [k, n] (k)}<option value={k}>{n}</option>{/each}
          </select>
        </Campo>
        <Campo nombre="Plataforma">
          <select bind:value={editandoRegla.platform}>
            {#each d.plataformas as [k, n] (k)}<option value={k}>{n}</option>{/each}
          </select>
        </Campo>
        <Campo nombre="Cantidad mínima" ayuda="Bits, subs regaladas, personas de la raid… En un follow no cuenta.">
          <input type="number" min="0" max="1000000" class="num-chico" bind:value={editandoRegla.min_amount} />
        </Campo>
        <Campo nombre="Acción">
          <select bind:value={editandoRegla.action_id}>
            {#each d.acciones as a (a.id)}
              <option value={a.id}>{a.nombre}{a.alterna ? " (on/off)" : ""}</option>
            {/each}
          </select>
        </Campo>

        {#each accionDe(editandoRegla.action_id)?.params ?? [] as [clave, nombre] (clave)}
          {@const lista = sugerencias(clave, editandoRegla.action_params)}
          <Campo {nombre}>
            <div class="fila">
              <input bind:value={editandoRegla.action_params[clave]} placeholder={nombre} />
              {#if lista.length}
                <select
                  value=""
                  onchange={(e) => {
                    if (e.target.value) editandoRegla.action_params[clave] = e.target.value;
                    e.target.value = "";
                  }}
                >
                  <option value="">Elegir…</option>
                  {#each lista as op (op)}<option value={op}>{op}</option>{/each}
                </select>
              {/if}
            </div>
          </Campo>
        {/each}

        <Campo nombre="Revertir tras" ayuda="Vuelve a la escena anterior (o vuelve a ocultar la fuente) pasado ese tiempo. 0 = no revertir.">
          <div class="fila">
            <input type="number" min="0" max="300" step="0.5" class="num-chico" bind:value={editandoRegla.revert_delay} />
            <small>segundos</small>
          </div>
        </Campo>

        <Llave nombre="Activa" puesta={editandoRegla.enabled} cambiar={(v) => (editandoRegla.enabled = v)} />

        <div class="fila">
          <button class="principal">Guardar</button>
          {#if editandoRegla.indice != null}
            <button type="button" onclick={() => pedir("probar_regla", { indice: editandoRegla.indice }, "Regla ejecutada como está guardada")}>Probar</button>
            <Borrar borrar={() => borrarRegla(editandoRegla.indice)} />
          {/if}
          <button type="button" onclick={() => (editandoRegla = null)}>Cancelar</button>
        </div>
      </form>
    {/if}
  </div>
{:else}
  <section class="angosta">
    <form class="obs-form" onsubmit={guardarObs}>
      <h2>Conexión WebSocket</h2>
      <Campo nombre="Host"><input bind:value={obsHost} placeholder="localhost" /></Campo>
      <Campo nombre="Puerto"><input type="number" min="1" max="65535" class="num-chico" bind:value={obsPuerto} placeholder="4455" /></Campo>
      <Campo nombre="Contraseña"><input type="password" bind:value={obsContrasena} placeholder="vacío si no tiene contraseña" /></Campo>
      <Llave nombre="Reconexión automática" puesta={d.obs.auto} cambiar={(v) => pedir("obs_auto", { valor: v })} />
      <Campo nombre="Estado">
        <span class:estado-bien={d.obs.conectado}>{d.obs.conectado ? "OBS conectado" : "OBS desconectado"}</span>
        {#if !d.obs.conectado && d.obs.mensaje}<small>{d.obs.mensaje}</small>{/if}
      </Campo>
      <div class="fila">
        <button class="principal">Guardar y conectar</button>
        <button type="button" onclick={() => pedir("obs_desconectar")}>Desconectar</button>
        <button type="button" onclick={() => pedir("obs_refrescar")}>Refrescar datos</button>
      </div>
      <p class="nota">Habilitá el WebSocket en OBS: menú Herramientas, Ajustes del servidor WebSocket (puerto 4455, OBS 28 o posterior).</p>
    </form>

    <h2>Escenas</h2>
    {#if d.obs.escenas.length}
      <ul class="lista-simple">
        {#each d.obs.escenas as escena (escena)}<li>{escena}</li>{/each}
      </ul>
    {:else}
      <p class="nota">Conectá OBS para verlas.</p>
    {/if}

    <h2>Fuentes de audio</h2>
    {#if d.obs.entradas.length}
      <ul class="lista-simple">
        {#each d.obs.entradas as entrada (entrada)}<li>{entrada}</li>{/each}
      </ul>
    {:else}
      <p class="nota">Conectá OBS para verlas.</p>
    {/if}
  </section>
{/if}

<style>
  .botonera-zona, .obs-form { display: flex; flex-direction: column; gap: 14px; }
  .barra-superior { justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 12px; }
  .grilla { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 12px; }
  .celda { display: flex; flex-direction: column; gap: 4px; align-items: flex-end; }
  .tecla {
    width: 100%;
    min-height: 104px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    align-items: stretch;
    text-align: center;
    background: var(--bloque);
    border: 1px solid var(--linea);
    color: var(--tinta);
  }
  .tecla.vacia { background: none; border-style: dashed; box-shadow: none; color: var(--tenue); }
  .tecla.panico-activa { background: var(--mal); color: var(--sobre-vivo); border-color: var(--mal); }
  .tecla.prendida { background: color-mix(in srgb, var(--bien) 26%, var(--bloque)); border-color: var(--bien); }
  .tecla.prendida .estado { color: var(--bien); }
  .hotkey { text-align: left; font-family: monospace; font-size: 11px; color: var(--suave); min-height: 14px; }
  .panico-activa .hotkey, .panico-activa .estado { color: var(--sobre-vivo); }
  .etiqueta { font-size: 15px; line-height: 1.25; overflow-wrap: anywhere; }
  .estado { font-size: 13px; color: var(--suave); min-height: 14px; }
  .estado-bien { color: var(--bien); }
  .num-chico { width: 84px; }
  .lista-simple { margin: 0; padding-left: 18px; color: var(--tinta); display: flex; flex-direction: column; gap: 4px; }
</style>

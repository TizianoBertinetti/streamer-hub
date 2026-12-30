<script>
  import { app, avisar, pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Campo from "../kit/Campo.svelte";
  import Llave from "../kit/Llave.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const MODOS_MIC = [["off", "Apagado"], ["push", "Pulsar para hablar"], ["always", "Siempre escuchando"]];
  const IDIOMAS = [["", "Detectar solo"], ["es", "Español"], ["en", "Inglés"], ["pt", "Portugués"]];
  const PERMISOS = [["all", "Todos"], ["subs", "Subs, VIPs y mods"], ["mods", "Solo mods"]];
  const POSICIONES = [["left", "Izquierda"], ["center", "Centro"], ["right", "Derecha"]];
  const PLATAFORMAS = [["kick", "Kick"], ["tiktok", "TikTok"], ["twitch", "Twitch"], ["youtube", "YouTube"]];
  const FASES = { "": "En espera", thinking: "Pensando…", voice: "Preparando la voz…", speaking: "Hablando" };

  const d = $derived(pantalla.datos);
  const personajes = $derived(d.ajustes.characters ?? []);
  const mic = $derived(d.ajustes.mic ?? {});
  const ocupado = $derived(Boolean(d.fase) || (d.cola?.length ?? 0) > 0);
  const estadoFase = $derived(
    d.fase && d.hablando_quien
      ? `${d.hablando_quien}: ${(FASES[d.fase] ?? "En espera").toLowerCase()}`
      : (FASES[d.fase] ?? "En espera")
  );

  let pestana = $state("vivo");
  let mensaje = $state("");
  let destinatario = $state("");
  let elegidoId = $state("");
  let expresionNueva = $state("");
  let expresionElegida = $state(null);
  let personalidad = $state("");
  let claveInput = $state("");
  let reglasTexto = $state("");
  let modeloWhisper = $state("small");

  const elegido = $derived(personajes.find((c) => c.id === elegidoId) ?? personajes[0] ?? null);

  $effect(() => {
    if (d.activos?.length && !d.activos.some((c) => c.id === destinatario)) {
      destinatario = d.activos[0].id;
    }
  });

  $effect(() => {
    if (elegido && elegido.id !== elegidoId) {
      elegidoId = elegido.id;
      expresionElegida = null;
    }
  });

  // Solo cambian con lo guardado: las novedades del chat no pisan lo que se está escribiendo
  const personalidadGuardada = $derived(elegido?.personality ?? "");
  const reglasGuardadas = $derived(d.ajustes.rules ?? "");
  $effect(() => {
    void elegidoId;
    personalidad = personalidadGuardada;
  });
  $effect(() => {
    reglasTexto = reglasGuardadas;
  });

  const estadoMic = $derived.by(() => {
    const modo = mic.mode ?? "off";
    if (d.microfono.estado === "recording") return "Grabando…";
    if (d.microfono.estado === "transcribing") return "Pasando a texto…";
    if (d.microfono.estado === "ready") return modo === "push" ? "Listo: tocá «Hablar»." : "Escuchando.";
    if (d.microfono.estado === "error") return "El micrófono no se pudo abrir.";
    return "Micrófono apagado.";
  });

  const pesoInstalacion = $derived(
    (d.whisper.peso_motor ?? 0) + (d.whisper.modelos?.find((m) => m.clave === modeloWhisper)?.mb ?? 0)
  );

  async function hablar(directo) {
    const enviado = await pedir("hablar", { id: destinatario, texto: mensaje, directo });
    if (enviado) mensaje = "";
  }

  async function nuevoPersonaje() {
    const id = await pedir("nuevo_personaje", {}, "Personaje creado");
    if (id) {
      elegidoId = id;
      expresionElegida = null;
    }
  }

  async function duplicarPersonaje() {
    if (!elegido) return;
    const id = await pedir("duplicar_personaje", { id: elegido.id }, "Personaje duplicado");
    if (id) {
      elegidoId = id;
      expresionElegida = null;
    }
  }

  async function borrarPersonaje() {
    if (!elegido) return;
    if ((await pedir("borrar_personaje", { id: elegido.id }, "Personaje borrado")) !== undefined) {
      elegidoId = "";
      expresionElegida = null;
    }
  }

  function editar(campo, valor, hecho = "") {
    if (!elegido) return;
    pedir("editar_personaje", { id: elegido.id, campo, valor }, hecho);
  }

  async function agregarExpresion() {
    if (!elegido) return;
    const ok = await pedir("agregar_expresion", { id: elegido.id, nombre: expresionNueva });
    if (ok !== undefined) expresionNueva = "";
  }

  async function guardarClave() {
    const proveedor = d.ajustes.provider === "openai" ? "openai" : "gemini";
    if ((await pedir("guardar_clave", { proveedor, clave: claveInput }, "Clave guardada")) !== undefined) {
      claveInput = "";
    }
  }

  async function quitarClave() {
    const proveedor = d.ajustes.provider === "openai" ? "openai" : "gemini";
    await pedir("guardar_clave", { proveedor, clave: "" }, "Clave quitada");
  }

  function cambiarSensibilidad(delta) {
    const actual = mic.threshold ?? 4;
    const nuevo = Math.min(20, Math.max(1, actual + delta));
    if (nuevo !== actual) pedir("ajuste_mic", { clave: "threshold", valor: nuevo });
  }
</script>

<Pestanas opciones={[["vivo", "En vivo"], ["personajes", "Personajes"], ["ajustes", "Ajustes"]]} bind:elegida={pestana} />

{#if pestana === "vivo"}
  <div class="dos">
    <section>
      <h2>En escena</h2>
      <p class="muestra">{estadoFase}</p>
      <div class="fila">
        <Llave nombre="Contestar al chat y a las alertas" puesta={d.ajustes.enabled ?? true} cambiar={(v) => pedir("activar", { valor: v })} />
        {#if ocupado}
          <button class="peligro" onclick={() => pedir("callar", { vaciar: false })}>Callar</button>
        {/if}
        {#if d.cola.length}
          <button class="chico" onclick={() => pedir("callar", { vaciar: true })}>Vaciar cola</button>
        {/if}
      </div>
      {#if d.cola.length}
        <ul class="cola">
          {#each d.cola as linea, i (i)}<li>{linea}</li>{/each}
        </ul>
      {:else}
        <p class="nota">La cola está vacía.</p>
      {/if}

      <h2>Hablale</h2>
      <Campo nombre="Personaje">
        {#if d.activos.length}
          <select bind:value={destinatario}>
            {#each d.activos as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
          </select>
        {:else}
          <span class="nota">Sin personajes en escena</span>
        {/if}
      </Campo>
      <Campo nombre="Mensaje">
        <input bind:value={mensaje} placeholder="Escribí lo que le dirías" onkeydown={(e) => e.key === "Enter" && mensaje.trim() && hablar(e.ctrlKey)} />
      </Campo>
      <div class="fila">
        <button class="principal" onclick={() => hablar(false)} disabled={!d.activos.length || !mensaje.trim()}>Preguntarle</button>
        <button title="Ctrl+Enter" onclick={() => hablar(true)} disabled={!d.activos.length || !mensaje.trim()}>Que lo diga tal cual</button>
      </div>
      <p class="nota">«Que lo diga tal cual» no pasa por la IA: sirve para probar la voz y el overlay.</p>

      <h2>Conversación</h2>
      <div class="fila">
        <Borrar chico nombre="Olvidar todo" seguro="Sí, que olviden la charla" borrar={() => pedir("olvidar", {}, "Memoria borrada")} />
      </div>
      <Registro lineas={d.conversacion} vacio="Acá aparece lo que dicen los personajes." limpiar={() => pedir("limpiar_conversacion")} />
    </section>

    <section class="ficha">
      <h2>Micrófono</h2>
      <div class="fila">
        {#each MODOS_MIC as [k, n] (k)}
          <button aria-pressed={(mic.mode ?? "off") === k} onclick={() => pedir("ajuste_mic", { clave: "mode", valor: k })}>{n}</button>
        {/each}
      </div>
      <div class="barra"><span style:width={`${Math.min(100, Math.round((d.microfono.nivel ?? 0) * 100))}%`}></span></div>
      <p class="nota">{estadoMic}</p>
      {#if d.microfono.error}<p class="alerta">{d.microfono.error}</p>{/if}
      {#if d.whisper.disponible === false && (mic.mode ?? "off") !== "off"}
        <p class="alerta">Falta instalar el reconocimiento de voz: está en Ajustes.</p>
      {/if}
      {#if (mic.mode ?? "off") === "push"}
        <button class={d.microfono.estado === "recording" ? "peligro" : "principal"} onclick={() => pedir("hablar_mic")}>
          {d.microfono.estado === "recording" ? "Mandar" : "Hablar"}
        </button>
      {/if}

      <h2>Actividad</h2>
      <Registro lineas={d.registro} vacio="Todavía no pasó nada." limpiar={() => pedir("limpiar_registro")} />
    </section>
  </div>
{:else if pestana === "personajes"}
  <div class="dos">
    <section>
      <ul class="lista">
        {#each personajes as c (c.id)}
          <li>
            <button aria-pressed={elegido?.id === c.id} class:apagado={!c.active} onclick={() => { elegidoId = c.id; expresionElegida = null; }}>
              <b>{c.name || "(sin nombre)"}</b>
              <span>{c.command || ""}</span>
              <small>{!c.active ? "Fuera de escena" : d.principal === c.id ? "Principal" : "En escena"}</small>
            </button>
          </li>
        {:else}
          <li class="vacio">Todavía no hay personajes. Creá el primero.</li>
        {/each}
      </ul>
      <div class="fila">
        <button class="principal" onclick={nuevoPersonaje}>Nuevo</button>
        {#if elegido}
          <button onclick={duplicarPersonaje}>Duplicar</button>
          <Borrar borrar={borrarPersonaje} />
        {/if}
      </div>
      <p class="nota">Los personajes «En escena» aparecen en OBS y contestan. Al borrar un personaje se borran también sus imágenes copiadas (los originales quedan donde estaban).</p>
    </section>

    {#if elegido}
      <section class="ficha">
        <h2>{elegido.name || "Personaje"}</h2>
        <Campo nombre="Nombre"><input value={elegido.name ?? ""} onchange={(e) => editar("name", e.target.value)} /></Campo>
        <Campo nombre="Apodos"><input value={elegido.aliases ?? ""} placeholder="apodos separados por coma" onchange={(e) => editar("aliases", e.target.value)} /></Campo>
        <Campo nombre="Comando"><input value={elegido.command ?? ""} placeholder="!pato" onchange={(e) => editar("command", e.target.value)} /></Campo>
        <Llave nombre="En escena" puesta={elegido.active === true} cambiar={(v) => editar("active", v)} />
        <Llave nombre="Principal (comando general y alertas)" puesta={d.principal === elegido.id} cambiar={() => pedir("principal", { id: elegido.id })} />

        <h3>Personalidad</h3>
        <Campo nombre="Cómo es" apilado>
          <textarea rows="4" bind:value={personalidad} placeholder="Quién es, cómo habla, qué le gusta, qué odia, sus muletillas…"></textarea>
        </Campo>
        <div class="fila">
          <button disabled={personalidad === personalidadGuardada} onclick={() => editar("personality", personalidad, "Personalidad guardada")}>Guardar personalidad</button>
        </div>
        <p class="nota">Cuanto más concreta, mejor: «habla como un pirata viejo, odia a las gaviotas y exagera todo» funciona mejor que «gracioso».</p>

        <h3>Voz</h3>
        <Campo nombre="Voz">
          <select value={elegido.voice ?? ""} onchange={(e) => editar("voice", e.target.value)}>
            <option value="">La predeterminada del TTS</option>
            {#each d.voces as v (v.clave)}<option value={v.clave}>{v.nombre}</option>{/each}
          </select>
        </Campo>
        <Campo nombre="Volumen">
          <input type="number" min="0" max="100" value={elegido.volume ?? 100} onchange={(e) => editar("volume", Number.parseInt(e.target.value, 10))} /> %
        </Campo>
        <Campo nombre="Velocidad">
          <input type="number" min="-10" max="10" value={elegido.rate ?? 0} onchange={(e) => editar("rate", Number.parseInt(e.target.value, 10))} /> de -10 a 10
        </Campo>
        <div class="fila">
          <button onclick={() => pedir("probar_voz", { id: elegido.id })}>Probar voz</button>
        </div>
        <p class="nota">Son las voces de Texto a voz. Se escuchan por el overlay de OBS.</p>

        <h3>Apariencia</h3>
        <div class="fila">
          <button aria-pressed={elegido.kind !== "live2d"} onclick={() => editar("kind", "png")}>Imagen PNG</button>
          <button aria-pressed={elegido.kind === "live2d"} onclick={() => editar("kind", "live2d")}>Live2D</button>
        </div>

        {#if elegido.kind === "live2d"}
          <Campo nombre="Modelo">
            <div class="fila">
              <span>{elegido.live2d?.model || "Sin modelo"}</span>
              <button onclick={() => pedir("elegir_modelo", { id: elegido.id })}>Elegir .model3.json…</button>
            </div>
          </Campo>
          <Campo nombre="Parámetro de la boca">
            <input value={elegido.live2d?.mouth ?? "ParamMouthOpenY"} placeholder="ParamMouthOpenY" onchange={(e) => editar("mouth", e.target.value)} />
          </Campo>
          <Campo nombre="Expresiones">
            <span>{(elegido.live2d?.expressions ?? []).length ? elegido.live2d.expressions.join(", ") : "El modelo no trae expresiones."}</span>
          </Campo>
          <Campo nombre="Motor">
            <div class="fila">
              <button onclick={() => pedir("bajar_motor")}>{d.live2d.instalado ? "Volver a bajar" : "Bajar el motor de Live2D"}</button>
              <span class="nota">{d.live2d.estado ? d.live2d.estado.texto : d.live2d.instalado ? "Instalado" : "Falta: sin él los modelos Live2D no se ven"}</span>
            </div>
          </Campo>
          <p class="nota">Modelos de Cubism 3 o 4 (los de VTube Studio). El motor de Live2D es de Live2D Inc. y se baja una sola vez desde su sitio. Al bajarlo aceptás su licencia ({d.live2d.licencia}).</p>
        {:else}
          <Campo nombre="Boca cerrada">
            <div class="fila">
              <span>{elegido.images?.idle || "Sin imagen"}</span>
              <button onclick={() => pedir("elegir_imagen", { id: elegido.id, clave: "idle" })}>Elegir…</button>
              {#if elegido.images?.idle}
                <button class="chico" onclick={() => pedir("quitar_imagen", { id: elegido.id, clave: "idle" })}>Quitar</button>
              {/if}
            </div>
          </Campo>
          <Campo nombre="Boca abierta">
            <div class="fila">
              <span>{elegido.images?.talk || "Sin imagen"}</span>
              <button onclick={() => pedir("elegir_imagen", { id: elegido.id, clave: "talk" })}>Elegir…</button>
              {#if elegido.images?.talk}
                <button class="chico" onclick={() => pedir("quitar_imagen", { id: elegido.id, clave: "talk" })}>Quitar</button>
              {/if}
            </div>
          </Campo>

          <Campo nombre="Expresiones" apilado>
            {#if (elegido.expressions ?? []).length}
              <ul class="lista">
                {#each elegido.expressions as exp, i (i)}
                  <li>
                    <button type="button" aria-pressed={expresionElegida === i} onclick={() => (expresionElegida = i)}>
                      <b>{exp.name}</b>
                      <span>{exp.talk ? "Con boca abierta" : ""}</span>
                    </button>
                  </li>
                {/each}
              </ul>
            {/if}
            <div class="fila">
              <input bind:value={expresionNueva} placeholder="nombre, por ejemplo: enojado" />
              <button onclick={agregarExpresion}>Agregar con imagen…</button>
            </div>
            {#if expresionElegida !== null && elegido.expressions?.[expresionElegida]}
              <div class="fila">
                <button onclick={() => pedir("expresion_boca", { id: elegido.id, indice: expresionElegida })}>Boca abierta de la elegida…</button>
                <button class="chico" onclick={() => { pedir("quitar_expresion", { id: elegido.id, indice: expresionElegida }); expresionElegida = null; }}>Quitar</button>
              </div>
            {/if}
          </Campo>
          <p class="nota">La IA elige la expresión según lo que dice. Sin imagen propia de boca abierta, la expresión solo rebota.</p>
        {/if}

        {#if d.aviso}
          <p class={d.aviso.ok ? "muestra" : "alerta"}>{d.aviso.texto}</p>
        {/if}

        <Campo nombre="Posición">
          <div class="fila">
            {#each POSICIONES as [k, n] (k)}
              <button aria-pressed={(elegido.position ?? "right") === k} onclick={() => editar("position", k)}>{n}</button>
            {/each}
          </div>
        </Campo>
        <Campo nombre="Alto">
          <input type="number" min="120" max="1080" value={elegido.height ?? 480} onchange={(e) => editar("height", Number.parseInt(e.target.value, 10))} /> px
        </Campo>
        <Campo nombre="Rebote">
          <input type="number" min="0" max="300" value={elegido.bounce ?? 100} onchange={(e) => editar("bounce", Number.parseInt(e.target.value, 10))} /> %
        </Campo>
        <Llave nombre="Espejar (mirar para el otro lado)" puesta={elegido.mirror === true} cambiar={(v) => editar("mirror", v)} />
        {#if app.servidor}
          <div class="fila"><span class="nota">Para poner solo este personaje en OBS:</span><button class="chico" onclick={async () => { await navigator.clipboard.writeText(`${app.servidor}/aichar/?char=${elegido.id}`); avisar("Link copiado: pegalo en OBS como fuente de navegador"); }}>Copiar su link</button></div>
        {/if}
      </section>
    {/if}
  </div>
{:else}
  <section class="angosta">
    <h2>Inteligencia artificial</h2>
    <Ajuste tipo="opciones" clave="provider" nombre="Servicio" opciones={d.proveedores} />

    {#if d.ajustes.provider === "openai"}
      <Campo nombre="Clave (API key)" ayuda="La sacás de platform.openai.com/api-keys">
        <div class="fila">
          <input type="password" bind:value={claveInput} placeholder={d.claves.openai ? "Clave guardada (escribí otra para cambiarla)" : "Pegá tu clave"} />
          <button onclick={guardarClave} disabled={!claveInput.trim()}>Guardar clave</button>
          {#if d.claves.openai}<Borrar chico nombre="Quitar" seguro="Sí, quitar la clave" borrar={quitarClave} />{/if}
        </div>
      </Campo>
      <Ajuste clave="openai_model" nombre="Modelo" ejemplo={d.modelos_ia.openai[0]} sugerencias={d.modelos_ia.openai} ayuda="Elegí uno de la lista o escribí otro." />
      <Ajuste clave="openai_base" nombre="Dirección" ejemplo="vacío = api.openai.com" />
    {:else}
      <Campo nombre="Clave (API key)" ayuda="La sacás de aistudio.google.com/apikey">
        <div class="fila">
          <input type="password" bind:value={claveInput} placeholder={d.claves.gemini ? "Clave guardada (escribí otra para cambiarla)" : "Pegá tu clave"} />
          <button onclick={guardarClave} disabled={!claveInput.trim()}>Guardar clave</button>
          {#if d.claves.gemini}<Borrar chico nombre="Quitar" seguro="Sí, quitar la clave" borrar={quitarClave} />{/if}
        </div>
      </Campo>
      <Ajuste clave="gemini_model" nombre="Modelo" ejemplo={d.modelos_ia.gemini[0]} sugerencias={d.modelos_ia.gemini} ayuda="Elegí uno de la lista o escribí otro." />
    {/if}

    <Campo nombre="Creatividad" ayuda="De 0 (más serio) a 2 (más creativo).">
      <input type="number" step="0.1" min="0" max="2" value={d.ajustes.temperature ?? 1} onchange={(e) => pedir("ajuste", { clave: "temperature", valor: e.target.value })} />
    </Campo>
    <Ajuste tipo="numero" clave="max_sentences" nombre="Largo" min={1} max={6} unidad="oraciones" />
    <Ajuste tipo="numero" clave="max_chars" nombre="Tope" min={60} max={1000} unidad="letras" />
    <Ajuste tipo="numero" clave="history" nombre="Memoria" min={0} max={30} unidad="intercambios" />
    <Ajuste tipo="numero" clave="max_per_hour" nombre="Tope por hora" min={0} max={2000} unidad="pedidos (0 = sin tope)" />
    <Campo nombre="Pedidos">
      <span>{d.pedidos.hora} en la última hora, {d.pedidos.total} desde que abriste la app</span>
    </Campo>
    <Ajuste tipo="si" clave="moderation" nombre="Moderar lo que dicen antes de que salga al aire" ayuda="Con un servicio compatible que no tenga moderación, apagala: si no, el personaje no dice nada." />
    <div class="fila">
      <button class="principal" onclick={() => pedir("probar_ia")}>Probar conexión</button>
    </div>
    {#if d.prueba}
      <p class={d.prueba.ok ? "muestra" : "alerta"}>{d.prueba.texto}</p>
    {/if}
    <p class="nota">La clave se guarda cifrada con tu usuario de Windows y no va en la copia de seguridad: al restaurarla en otra PC hay que pegarla de nuevo.</p>
    <p class="nota">Privacidad: los mensajes del chat (con los nombres de quien escribe) y los de las donaciones se mandan a Google u OpenAI para que el personaje conteste. Con una clave gratis de Gemini, Google puede usarlos para mejorar sus productos: para un canal con público conviene una clave paga y avisarlo en el panel del canal.</p>

    <h2>Reglas para todos</h2>
    <Ajuste clave="streamer_name" nombre="Tu nombre" ejemplo="vacío = el perfil de Kick" />
    <Campo nombre="Reglas generales" apilado>
      <textarea rows="4" bind:value={reglasTexto}></textarea>
    </Campo>
    <div class="fila">
      <button disabled={reglasTexto === reglasGuardadas} onclick={() => pedir("ajuste", { clave: "rules", valor: reglasTexto }, "Reglas guardadas")}>Guardar reglas</button>
    </div>
    <Ajuste tipo="si" clave="subtitles" nombre="Mostrar lo que dicen en un globo" />
    <Ajuste tipo="si" clave="only_talking" nombre="Mostrar a los personajes solo mientras hablan" />
    <Ajuste tipo="lista" clave="banned_words" nombre="Palabras prohibidas" ejemplo="palabras separadas por coma" ayuda="Si la respuesta tiene una, aunque venga con espacios, puntos o números en vez de letras, el personaje no dice nada. También cuentan las del Texto a voz." />

    <h2>Micrófono y audio</h2>
    <div class="fila">
      <button class="chico" onclick={() => pedir("actualizar_dispositivos")}>Actualizar dispositivos</button>
    </div>
    <Campo nombre="Micrófono">
      <select value={mic.device ?? ""} onchange={(e) => pedir("ajuste_mic", { clave: "device", valor: e.target.value })}>
        <option value="">El predeterminado de Windows</option>
        {#each d.dispositivos.entradas as dev (dev)}<option value={dev}>{dev}</option>{/each}
        {#if mic.device && !d.dispositivos.entradas.includes(mic.device)}
          <option value={mic.device}>{mic.device} (no conectado)</option>
        {/if}
      </select>
    </Campo>
    <Campo nombre="Reconocimiento">
      <select value={mic.model ?? "small"} onchange={(e) => pedir("ajuste_mic", { clave: "model", valor: e.target.value })}>
        {#each d.whisper.modelos as m (m.clave)}<option value={m.clave}>{m.nombre}</option>{/each}
      </select>
    </Campo>
    <Campo nombre="Idioma">
      <select value={mic.language ?? "es"} onchange={(e) => pedir("ajuste_mic", { clave: "language", valor: e.target.value })}>
        {#each IDIOMAS as [k, n] (k)}<option value={k}>{n}</option>{/each}
      </select>
    </Campo>
    <Campo nombre="Sensibilidad" ayuda="Siempre escuchando: más bajo te escucha aunque hables bajito (y también el ruido).">
      <div class="fila">
        <button class="chico" onclick={() => cambiarSensibilidad(-1)}>−</button>
        <span>{mic.threshold ?? 4}</span>
        <button class="chico" onclick={() => cambiarSensibilidad(1)}>+</button>
      </div>
    </Campo>
    <Llave nombre="Siempre escuchando: solo si nombrás a un personaje" puesta={mic.need_name ?? true} cambiar={(v) => pedir("ajuste_mic", { clave: "need_name", valor: v })} />
    <Llave nombre="No escuchar mientras habla un personaje" puesta={mic.mute_while_speaking ?? true} cambiar={(v) => pedir("ajuste_mic", { clave: "mute_while_speaking", valor: v })} />
    <Campo nombre="Salida de la voz">
      <select value={d.ajustes.output ?? ""} onchange={(e) => pedir("ajuste", { clave: "output", valor: e.target.value })}>
        <option value="">El overlay de OBS (fuente de navegador)</option>
        {#each d.dispositivos.salidas as dev (dev)}<option value={dev}>{dev}</option>{/each}
        {#if d.ajustes.output && !d.dispositivos.salidas.includes(d.ajustes.output)}
          <option value={d.ajustes.output}>{d.ajustes.output} (no conectado)</option>
        {/if}
      </select>
    </Campo>

    {#if d.whisper.disponible === true && d.whisper.carpeta_instalada}
      <p class="muestra">Reconocimiento de voz instalado en {d.whisper.carpeta_instalada}</p>
      {#each d.whisper.modelos as m (m.clave)}
        <Campo nombre={`${m.nombre}, ${m.mb} MB`}>
          <div class="fila">
            {#if m.bajado}
              <span>Bajado</span>
              <Borrar chico borrar={() => pedir("borrar_whisper", { modelo: m.clave })} />
            {:else}
              <button onclick={() => pedir("instalar_whisper", { modelo: m.clave })}>Bajar</button>
            {/if}
          </div>
        </Campo>
      {/each}
    {:else if d.whisper.disponible !== null}
      {#if d.whisper.disponible}
        <p class="muestra">Usa faster-whisper de Python. Con whisper.cpp no hace falta Python.</p>
      {:else}
        <p class="alerta">Falta instalar el reconocimiento de voz (una vez).</p>
      {/if}
      <Campo nombre="Versión a instalar" ayuda="Después podés bajar las otras.">
        <select bind:value={modeloWhisper}>
          {#each d.whisper.modelos as m (m.clave)}<option value={m.clave}>{m.nombre}, {m.mb} MB</option>{/each}
        </select>
      </Campo>
      <p class="nota">Se instala en {d.whisper.carpeta_destino} (unos {pesoInstalacion} MB).</p>
      <div class="fila">
        <button class="principal" onclick={() => pedir("instalar_whisper", { modelo: modeloWhisper })}>Instalar reconocimiento de voz</button>
        <button class="chico" onclick={() => pedir("carpeta_whisper")}>Elegir otra carpeta</button>
      </div>
    {/if}
    {#if d.whisper.estado}
      <p class={d.whisper.estado.ok ? "muestra" : "alerta"}>{d.whisper.estado.texto}</p>
    {/if}
    <p class="nota">Pasa la voz a texto en tu compu (sin internet ni costo) con whisper.cpp; es el mismo que los subtítulos del Clipper. No viene con el programa: se instala aparte, en la carpeta que elijas. Rápido alcanza para casi todo; Preciso y El mejor se equivocan menos pero tardan más. Un modelo que no esté bajado se baja la primera vez que lo usás.</p>

    <h2>Chat</h2>
    <Ajuste grupo="chat" clave="command" nombre="Comando general" ejemplo="!ia" />
    <Ajuste tipo="si" grupo="chat" clave="mentions" nombre="Contestar cuando nombran a un personaje" />
    <Ajuste tipo="si" grupo="chat" clave="listen" nombre="Escuchar el chat y comentarlo" />
    <Ajuste tipo="numero" grupo="chat" clave="listen_seconds" nombre="Escuchar cada" min={10} max={600} unidad="segundos" />
    <Ajuste tipo="si" grupo="chat" clave="random" nombre="Contestar mensajes del chat al azar" />
    <Ajuste tipo="numero" grupo="chat" clave="random_seconds" nombre="Al azar cada" min={15} max={900} unidad="segundos" />
    <Ajuste tipo="si" grupo="chat" clave="alerts" nombre="Comentar subs, regalos, donaciones y raids" />
    <Ajuste tipo="opciones" grupo="chat" clave="permission" nombre="Quién puede" opciones={PERMISOS} />
    <Ajuste tipo="numero" grupo="chat" clave="cooldown" nombre="Espera por usuario" min={0} max={600} unidad="segundos" />
    <Ajuste tipo="numero" grupo="chat" clave="max_queue" nombre="Cola" min={1} max={20} unidad="mensajes" />
    <Ajuste tipo="numero" grupo="chat" clave="max_wait" nombre="Descartar" min={0} max={600} unidad="segundos esperando (0 = nunca)" />
    <Campo nombre="Plataformas">
      <div class="fila">
        {#each PLATAFORMAS as [k, n] (k)}
          <Llave nombre={n} puesta={d.ajustes.chat?.platforms?.[k] ?? true} cambiar={(v) => pedir("plataforma", { clave: k, valor: v })} />
        {/each}
      </div>
    </Campo>
    <Ajuste tipo="lista" grupo="chat" clave="blocked_users" nombre="Bloqueados" ejemplo="usuarios separados por coma" />
    <Ajuste tipo="lista" grupo="chat" clave="ignore" nombre="Bots" ejemplo="usuarios separados por coma" />
    <p class="nota">Mods, VIPs y el streamer no tienen espera. El micrófono y lo que escribís en En vivo pasan antes que el chat.</p>
  </section>
{/if}

<style>
  .barra { height: 8px; background: var(--linea); overflow: hidden; margin: 8px 0; }
  .barra span { display: block; height: 100%; background: var(--vivo); transition: width .08s; }
  .cola { list-style: none; padding: 0; margin: 8px 0; color: var(--suave); font-size: 13.5px; }
  .cola li { padding: 3px 0; }
</style>

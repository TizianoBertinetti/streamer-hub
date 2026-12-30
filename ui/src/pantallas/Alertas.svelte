<script>
  import { pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Campo from "../kit/Campo.svelte";
  import Llave from "../kit/Llave.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Deslizador from "../kit/Deslizador.svelte";
  import Variables from "../kit/Variables.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const VARIABLES = [["{user}", "Usuario"], ["{amount}", "Cantidad"], ["{platform}", "Plataforma"], ["{message}", "Lo que escribió"]];
  const d = $derived(pantalla.datos);
  const ajustes = $derived(d?.ajustes ?? {});
  let pestana = $state("vivo");
  let tipoElegido = $state("sub");
  let campoMensaje = $state();

  // Formulario de prueba
  let pruebaTipo = $state("sub");
  let pruebaPlataforma = $state("twitch");
  let pruebaUsuario = $state("ViewerEstrella");
  let pruebaCantidad = $state(5);
  let pruebaMensaje = $state("");

  // Tokens escritos para Streamlabs / StreamElements
  let tokens = $state({});

  const infoTipo = $derived(d?.tipos?.find((t) => t.clave === tipoElegido) ?? d?.tipos?.[0]);

  function nombreArchivo(ruta) {
    return (ruta ?? "").replace(/^custom\//, "");
  }

  function sonidoGeneralTexto() {
    const actual = ajustes.sound_file || "alert.wav";
    return actual === "alert.wav" ? "El original" : nombreArchivo(actual);
  }

  function sonidoTipoTexto(clave) {
    const actual = ajustes.sounds?.[clave] ?? "";
    if (!actual) return "El sonido general";
    if (actual === "none") return "Sin sonido";
    return nombreArchivo(actual);
  }

  const guardarTipo = (grupo, valor) => pedir("tipo", { tipo: tipoElegido, grupo, valor });

  async function cambiarNumeroTipo(grupo, min, max, valorActual, e) {
    const n = Number.parseInt(e.target.value, 10);
    const nuevo = Number.isNaN(n) ? valorActual : Math.min(max, Math.max(min, n));
    if (nuevo !== valorActual) await guardarTipo(grupo, nuevo);
    e.target.value = nuevo;
  }

  async function probar(tipo = pruebaTipo) {
    const cantidad = Number.parseInt(pruebaCantidad, 10);
    await pedir(
      "probar",
      {
        tipo,
        plataforma: pruebaPlataforma,
        usuario: pruebaUsuario,
        cantidad: Number.isNaN(cantidad) ? 5 : cantidad,
        mensaje: pruebaMensaje,
      },
      "Alerta enviada",
    );
  }

  async function conectarFuente(clave) {
    const token = (tokens[clave] ?? "").trim();
    if (!token) return;
    if ((await pedir("fuente_token", { fuente: clave, token }, "Conectando")) !== undefined) {
      tokens[clave] = "";
    }
  }
</script>

<Pestanas
  opciones={[["vivo", "En vivo"], ["personalizar", "Personalización"], ["donaciones", "Donaciones"]]}
  bind:elegida={pestana}
/>

{#if d.error}<p class="alerta">{d.error}</p>{/if}

{#if pestana === "vivo"}
  <div class="dos">
    <section>
      <h2>General</h2>
      <Ajuste tipo="si" clave="enabled" nombre="Alertas activadas" />
      <Ajuste tipo="si" clave="sound_enabled" nombre="Sonido activado" />
      <Campo nombre="Volumen del sonido">
        <Deslizador valor={ajustes.volume ?? 80} guardar={(valor) => pedir("ajuste", { clave: "volume", valor })} />
      </Campo>
      <Ajuste tipo="numero" clave="duration" nombre="Duración en pantalla" min={2} max={30} unidad="segundos" />

      <h2>Plataformas</h2>
      <div class="fila" style="column-gap: 28px">
        {#each d.plataformas as [clave, nombre] (clave)}
          <Llave
            {nombre}
            puesta={ajustes.platforms?.[clave] ?? true}
            cambiar={(valor) => pedir("ajuste", { grupo: "platforms", clave, valor })}
          />
        {/each}
      </div>

      <h2>Actividad</h2>
      <Registro
        lineas={d.registro}
        vacio="Acá aparecen las alertas que vayan saliendo."
        limpiar={() => pedir("limpiar")}
      />
    </section>

    <form class="ficha" onsubmit={(e) => { e.preventDefault(); probar(); }}>
      <h2>Probar alerta</h2>
      <Campo nombre="Tipo de evento">
        <select bind:value={pruebaTipo}>
          {#each d.tipos as t (t.clave)}<option value={t.clave}>{t.nombre}</option>{/each}
        </select>
      </Campo>
      <Campo nombre="Plataforma">
        <select bind:value={pruebaPlataforma}>
          {#each d.plataformas as [clave, nombre] (clave)}<option value={clave}>{nombre}</option>{/each}
        </select>
      </Campo>
      <Campo nombre="Usuario"><input bind:value={pruebaUsuario} /></Campo>
      <Campo nombre="Cantidad"><input type="number" min="1" max="10000" bind:value={pruebaCantidad} /></Campo>
      <Campo nombre="Mensaje"><input bind:value={pruebaMensaje} placeholder="Opcional: lo que escribió el usuario" /></Campo>
      <footer>
        <button class="principal">Enviar alerta de prueba</button>
      </footer>
    </form>
  </div>
{:else if pestana === "personalizar"}
  <div class="dos">
    <section>
      <h2>Tarjeta</h2>
      <Ajuste tipo="opciones" clave="style" nombre="Estilo" opciones={d.estilos} />
      <Ajuste tipo="opciones" clave="animation" nombre="Animación" opciones={d.animaciones} />
      <Ajuste tipo="opciones" clave="position" nombre="Posición" opciones={d.posiciones} />
      <Ajuste tipo="numero" clave="scale" nombre="Tamaño" min={50} max={200} unidad="%" />
      <Ajuste clave="signature" nombre="Firma del canal" ejemplo="ej.: tu canal" />
      <Campo nombre="Sonido general">
        <div class="fila">
          <span>{sonidoGeneralTexto()}</span>
          <button class="chico" onclick={() => pedir("elegir_archivo", { cual: "sonido_general" })}>Elegir archivo</button>
          <button class="chico" onclick={() => pedir("ajuste", { clave: "sound_file", valor: "alert.wav" })}>Original</button>
        </div>
      </Campo>
      <Ajuste tipo="si" clave="show_message" nombre="Mostrar lo que escribió el usuario" ayuda="Para resubs, bits y Super Chat." />
      <Ajuste tipo="si" clave="show_footer" nombre="Mostrar el pie con la firma y la hora" />

      <h2>Cada tipo de evento</h2>
      <ul class="lista">
        {#each d.tipos as t (t.clave)}
          {@const activo = ajustes.types?.[t.clave] ?? true}
          <li>
            <button aria-pressed={tipoElegido === t.clave} class:apagado={!activo} onclick={() => (tipoElegido = t.clave)}>
              <b>{t.nombre}</b>
              <small>{activo ? "" : "Apagado"}</small>
            </button>
          </li>
        {/each}
      </ul>
    </section>

    {#if infoTipo}
      <div class="ficha">
        <h2>{infoTipo.nombre}</h2>
        <Llave
          nombre="Mostrar este tipo de alerta"
          puesta={ajustes.types?.[infoTipo.clave] ?? true}
          cambiar={(v) => guardarTipo("types", v)}
        />
        <Campo nombre="Sello" ayuda="Una o dos letras. Vacío: vuelve a «{infoTipo.sello}».">
          <input
            maxlength="2"
            value={ajustes.seals?.[infoTipo.clave] || infoTipo.sello}
            onchange={(e) => guardarTipo("seals", e.target.value.trim())}
          />
        </Campo>
        <Campo nombre="Color">
          <select
            value={ajustes.colors?.[infoTipo.clave] || infoTipo.color}
            onchange={(e) => guardarTipo("colors", e.target.value)}
          >
            {#each d.colores as [clave, nombre] (clave)}<option value={clave}>{nombre}</option>{/each}
          </select>
        </Campo>
        <Campo nombre="Mensaje">
          <input
            bind:this={campoMensaje}
            value={ajustes.texts?.[infoTipo.clave] ?? ""}
            placeholder="Vacío: el texto del evento"
            onchange={(e) => guardarTipo("texts", e.target.value.trim())}
          />
          <Variables lista={VARIABLES} campo={campoMensaje} />
        </Campo>
        <Campo nombre="Sonido">
          <div class="fila">
            <span>{sonidoTipoTexto(infoTipo.clave)}</span>
            <button class="chico" onclick={() => pedir("elegir_archivo", { cual: "sonido", tipo: infoTipo.clave })}>Elegir archivo</button>
            <button class="chico" onclick={() => guardarTipo("sounds", "")}>General</button>
            <button class="chico" onclick={() => guardarTipo("sounds", "none")}>Sin sonido</button>
          </div>
        </Campo>
        <Campo nombre="Imagen o GIF" ayuda="PNG, JPG, GIF o WebP de hasta 15 MB, o un link https://.">
          <div class="fila">
            <input
              value={ajustes.images?.[infoTipo.clave] ?? ""}
              placeholder="Vacío: se ve el sello"
              onchange={(e) => guardarTipo("images", e.target.value.trim())}
            />
            <button class="chico" onclick={() => pedir("elegir_archivo", { cual: "imagen", tipo: infoTipo.clave })}>Elegir archivo</button>
            {#if ajustes.images?.[infoTipo.clave]}<button class="chico" onclick={() => guardarTipo("images", "")}>Quitar</button>{/if}
          </div>
        </Campo>
        <Campo nombre="Duración">
          <div class="fila">
            <input
              type="number"
              min="0"
              max="60"
              value={ajustes.durations?.[infoTipo.clave] ?? 0}
              onchange={(e) => cambiarNumeroTipo("durations", 0, 60, ajustes.durations?.[infoTipo.clave] ?? 0, e)}
            />
            <span>segundos (0 = la general)</span>
          </div>
        </Campo>
        {#if infoTipo.con_minimo}
          <Campo nombre="Mínimo">
            <input
              type="number"
              min="1"
              max="1000000"
              value={ajustes.mins?.[infoTipo.clave] ?? 1}
              onchange={(e) => cambiarNumeroTipo("mins", 1, 1000000, ajustes.mins?.[infoTipo.clave] ?? 1, e)}
            />
          </Campo>
        {/if}
        <footer>
          <button class="principal" onclick={() => probar(infoTipo.clave)}>Probar este tipo</button>
        </footer>
      </div>
    {/if}
  </div>
{:else}
  <div class="dos">
    <section>
      {#each d.fuentes as fuente (fuente.clave)}
        <h2>{fuente.nombre}</h2>
        <Campo nombre="Estado">
          <span class={fuente.clase}>{fuente.texto}</span>
        </Campo>
        <Campo nombre="Token" ayuda={fuente.donde}>
          <input
            type="password"
            value={tokens[fuente.clave] ?? ""}
            oninput={(e) => (tokens[fuente.clave] = e.target.value)}
            placeholder={fuente.guardada ? "Guardado: pegá otro para cambiarlo" : "Pegá acá el token"}
          />
        </Campo>
        <div class="fila">
          <button class="principal" onclick={() => conectarFuente(fuente.clave)}>Guardar y conectar</button>
          {#if fuente.guardada}
            <Borrar nombre="Desconectar" seguro="Sí, desconectar" borrar={() => pedir("fuente_desconectar", { fuente: fuente.clave }, "Desconectado")} />
          {/if}
          <button onclick={() => pedir("fuente_probar", { fuente: fuente.clave }, "Prueba enviada")}>Probar</button>
        </div>
      {/each}
    </section>

    <section>
      <h2>Donaciones recibidas</h2>
      <Registro lineas={d.donaciones} vacio="Todavía no entró ninguna donación externa." />
      <p class="nota">
        Entran como alertas de tipo Donación: se ven en el overlay, las lee el texto a voz, cuentan para las metas y
        respetan el mínimo. Solo se importan donaciones. El token queda guardado solo en esta compu, fuera de las copias.
      </p>
    </section>
  </div>
{/if}

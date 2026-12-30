<script>
  import { invoke } from "@tauri-apps/api/core";
  import { app, pantalla, pedir } from "../estado.svelte.js";
  import { PLATAFORMAS } from "../herramientas.js";
  import Borrar from "../kit/Borrar.svelte";
  import Campo from "../kit/Campo.svelte";
  import Escribir from "../kit/Escribir.svelte";
  import Lineas from "../kit/Lineas.svelte";
  import Llave from "../kit/Llave.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Aspecto from "./Aspecto.svelte";

  const d = $derived(pantalla.datos);
  const c = $derived(d.cuenta);
  let pestana = $state("vivo");
  let elegida = $state(null);
  let cuentas = $state({ ...pantalla.datos.cuentas });
  let filtros = $state({ ...pantalla.datos.filtros });
  let menciones = $state(pantalla.datos.menciones);
  let propia = $state({ client_id: pantalla.datos.cuenta.client_id, client_secret: "" });

  const moderar = (accion) => pedir(accion, { usuario: elegida.usuario, nombre: elegida.nombre });
</script>

{#snippet resultado(parte)}
  {@const r = d.resultado[parte]}
  {#if r}<p class={r.bien ? "nota" : "alerta"}>{r.texto}</p>{/if}
{/snippet}

<Pestanas opciones={[["vivo", "Chat en vivo"], ["canales", "Canales y filtros"], ["kick", "Cuenta de Kick"], ["aspecto", "Cómo se ve en OBS"]]} bind:elegida={pestana} />

{#if pestana === "vivo"}
  <div class="vivo">
    <div class="barra">
      <small>{d.ajeno ? "Es el chat de otro canal: comandos, puntos y moderación quedan en pausa." : c.lista ? "Tocá un mensaje para suspender o banear a quien lo escribió." : c.conectada ? "Esperando a que el chat conecte con tu canal de Kick." : "Conectá tu cuenta de Kick para escribir y moderar desde acá."}</small>
      <button class="chico" onclick={() => invoke("flotante")}>Ventana flotante</button>
    </div>
    <Lineas elegir={c.lista ? (l) => (elegida = elegida?.id === l.id ? null : l) : undefined} {elegida} />
    <div>
      {#if elegida && c.lista}
        <div class="fila">
          <b>{elegida.nombre}</b>
          <button onclick={() => moderar("suspender")}>Suspender 10 minutos</button>
          {#key elegida.id}<Borrar nombre="Banear" seguro="Sí, banear a {elegida.nombre}" borrar={() => moderar("banear")} />{/key}
          <button onclick={() => moderar("perdonar")}>Quitar el ban</button>
        </div>
        {@render resultado("moderar")}
      {:else if c.lista}
        <Escribir maximo={d.maximo} />
        {#if d.resultado.enviar?.bien === false}{@render resultado("enviar")}{/if}
      {/if}
    </div>
  </div>
{:else if pestana === "canales"}
  <div class="dos">
    <form onsubmit={(e) => { e.preventDefault(); pedir("cuentas", { ...cuentas }, "Guardado: se reconecta lo que cambió"); }}>
      <h2>Qué canales leer</h2>
      {#each PLATAFORMAS as [clave, nombre] (clave)}
        {@const p = app.plataformas[clave]}
        <Campo {nombre} ayuda={p?.bien ? "Conectado" : p?.error}><input bind:value={cuentas[clave]} placeholder={clave === "youtube" ? "@canal o ID del canal" : "usuario"} /></Campo>
      {/each}
      <div><button class="principal">Guardar y conectar</button></div>
      <h2>Resaltar cuando te nombran</h2>
      <Campo nombre="Palabras" ayuda="Separadas por coma. Vacío: los nombres de tus cuentas. Se resaltan acá, no en OBS.">
        <input bind:value={menciones} onchange={() => pedir("menciones", { palabras: menciones }, "Guardado")} />
      </Campo>
    </form>
    <form onsubmit={(e) => { e.preventDefault(); pedir("filtros", { ...filtros, minutos: Number(filtros.minutos) }, "Filtros guardados"); }}>
      <h2>Qué no mostrar</h2>
      <Llave nombre="Esconder los comandos" ayuda="Los mensajes que empiezan con !" puesta={filtros.comandos} cambiar={(v) => (filtros.comandos = v)} />
      <Campo nombre="Usuarios"><input bind:value={filtros.usuarios} placeholder="separados por coma" /></Campo>
      <Campo nombre="Si dice"><input bind:value={filtros.palabras} placeholder="frases, separadas por coma" /></Campo>
      <Campo nombre="Al abrir, mostrar" ayuda="Los mensajes de los últimos minutos, hasta 200."><input type="number" min="0" bind:value={filtros.minutos} /> minutos</Campo>
      <div><button class="principal">Guardar filtros</button></div>
      <p class="nota">Solo cambia lo que se dibuja: los comandos, el texto a voz, los puntos y los juegos siguen leyendo todo.</p>
      <h2>Insignias</h2>
      <Llave nombre="Mostrar el nivel de cada usuario de Kick" puesta={d.insignias.niveles} cambiar={(valor) => pedir("niveles", { valor })} />
      <Llave nombre="Solo las que cada usuario eligió mostrar" puesta={d.insignias.elegidas} cambiar={(valor) => pedir("elegidas", { valor })} />
      {#each d.insignias.roles as r (r.clave)}
        <Campo nombre={r.nombre}>
          <div class="fila">
            <button type="button" class="chico" onclick={() => pedir("elegir_insignia", { rol: r.clave })}>{r.propia ? "Cambiar imagen" : "Usar otra imagen"}</button>
            {#if r.propia}<button type="button" class="chico" onclick={() => pedir("quitar_insignia", { rol: r.clave })}>Volver a la original</button>{/if}
          </div>
        </Campo>
      {/each}
      {@render resultado("insignias")}
    </form>
  </div>
{:else if pestana === "kick"}
  <div class="dos">
    <section>
      <h2>Con tu cuenta de Kick</h2>
      <p>Iniciá sesión para escribir, moderar y recibir los eventos del canal por la vía oficial de Kick.</p>
      {#if c.relay_disponible}
        {#if c.relay_conectado}<p>Conectado como <b>{c.relay_nombre || "tu cuenta"}</b>.</p>{/if}
        <div class="fila">
          <button class:principal={!c.relay_conectado} onclick={() => pedir("conectar_oficial")}>{c.relay_conectado ? "Volver a conectar" : "Conectar con Kick"}</button>
          {#if c.relay_conectado}<button onclick={() => pedir("salir_oficial")}>Desconectar</button>{/if}
        </div>
      {:else}
        <p class="alerta">La conexión oficial todavía no está publicada: el chat llega igual, y para escribir hace falta tu propia app de Kick.</p>
      {/if}
      {@render resultado("oficial")}
      <p class="nota">Los eventos de tu canal, chat incluido, pasan por un servidor del autor en Cloudflare. Qué guarda está en Ajustes, en «Qué datos guarda la app».</p>
    </section>
    <form class="ficha" onsubmit={async (e) => { e.preventDefault(); if ((await pedir("conectar_propia", { ...propia })) !== undefined) propia.client_secret = ""; }}>
      <h2>Con tu propia app de Kick</h2>
      <p class="nota">Una sola vez: en kick.com, en Ajustes, Desarrollador, creá una app. Pegale esta dirección y dale permiso para leer tu usuario, escribir en el chat y moderar.</p>
      <div class="fila"><code>{c.redirect}</code><button type="button" class="chico" onclick={() => pedir("copiar_redirect", {}, "Copiado")}>Copiar</button></div>
      <Campo nombre="Client ID"><input bind:value={propia.client_id} /></Campo>
      <Campo nombre="Client Secret"><input type="password" bind:value={propia.client_secret} placeholder={c.tiene_secreto ? "guardado: dejalo vacío para no cambiarlo" : ""} /></Campo>
      {#if c.propia_conectada}<p>Conectado como <b>{c.propia_nombre || "tu cuenta"}</b>.</p>{/if}
      <footer>
        <button>{c.propia_conectada ? "Volver a conectar" : "Conectar"}</button>
        {#if c.propia_conectada}<button type="button" onclick={() => pedir("salir_propia")}>Desconectar</button>{/if}
      </footer>
      {@render resultado("propia")}
      <p class="nota">Quedan guardadas solo en esta compu, fuera de las copias de seguridad.</p>
    </form>
  </div>
{:else}
  <Aspecto datos={d.aspecto} prefijo="aspecto" />
{/if}

<style>
  .vivo { display: grid; grid-template-rows: auto minmax(0, 1fr) auto; gap: 12px; height: calc(100vh - 190px); min-height: 320px; }
  .barra { display: flex; justify-content: space-between; align-items: center; gap: 12px; }
  code { flex: 1; overflow-wrap: anywhere; }
</style>

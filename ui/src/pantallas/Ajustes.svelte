<script>
  import { abrir, app, avisar, pantalla, pedir, pedirA, tema } from "../estado.svelte.js";
  import Campo from "../kit/Campo.svelte";
  import Llave from "../kit/Llave.svelte";
  import Pestanas from "../kit/Pestanas.svelte";

  const TAMANOS = [[0.9, "Más chico"], [1, "Normal"], [1.15, "Grande"], [1.3, "Muy grande"]];
  const d = $derived(pantalla.datos);
  let pestana = $state("app");
  let usuario = $state(pantalla.datos.perfil);
  let puertos = $state(pantalla.datos.puertos.map((p) => ({ ...p })));

  const puertosCambiados = $derived(puertos.some((p) => Number(p.puerto) !== d.puertos.find((q) => q.id === p.id)?.puerto));

  async function guardarPuertos(e) {
    e.preventDefault();
    const cambio = await pedir("puertos", { puertos: puertos.map((p) => ({ id: p.id, nombre: p.nombre, puerto: Number(p.puerto) })) });
    if (cambio) avisar("Guardado: valen al abrir la app de nuevo. Cambialos también en OBS.");
  }
</script>

<Pestanas opciones={[["app", "La app"], ["copia", "Copia de seguridad"], ["puertos", "Puertos"]]} bind:elegida={pestana} />

{#if pestana === "app"}
  <div class="dos">
    <section>
      <form onsubmit={(e) => { e.preventDefault(); pedir("perfil", { usuario }, "Perfil guardado"); }}>
        <h2>Tu perfil de Kick</h2>
        <div class="fila"><input bind:value={usuario} aria-label="Usuario de Kick" /><button>Guardar</button></div>
        <p class="nota">El nombre y la foto de abajo a la izquierda. No cambia el canal que lee el chat.</p>
      </form>
      <h2>Cómo se ve la app</h2>
      <Llave nombre="Modo oscuro" puesta={tema.oscuro} cambiar={(v) => (tema.oscuro = v)} />
      <Campo nombre="Tamaño del texto"><select bind:value={tema.tamano}>{#each TAMANOS as [k, n] (k)}<option value={k}>{n}</option>{/each}</select></Campo>
    </section>
    <section>
      <h2>Al arrancar</h2>
      <Llave nombre="Abrir con Windows" puesta={d.con_windows} cambiar={(valor) => pedir("con_windows", { valor })} />
      {#if d.otra_copia}<p class="alerta">Con Windows se abre otra copia: {d.otra_copia}. <button class="chico" onclick={() => pedir("con_windows", { valor: true }, "Con Windows se abre esta copia")}>Que sea esta</button></p>{/if}
      <Llave nombre="Arrancar minimizada" puesta={d.minimizada} cambiar={(valor) => pedir("minimizada", { valor })} />
      <Llave nombre="Al minimizar, ir al lado del reloj" ayuda="Sigue andando: un clic en el ícono la trae de vuelta, clic derecho para salir." puesta={d.bandeja} cambiar={(valor) => pedir("bandeja", { valor })} />
      <h2>Versión {d.version}</h2>
      <Llave nombre="Avisar cuando haya una versión nueva" ayuda="Al abrir le pregunta a GitHub cuál es la última. No manda datos tuyos." puesta={d.avisar_versiones} cambiar={(valor) => pedir("avisar_versiones", { valor })} />
      <div class="fila">
        <button class="chico" onclick={() => pedir("descargas")}>Ver las descargas</button>
        <button class="chico" onclick={async () => { await pedirA("general", "primeros_pasos", { valor: true }); await abrir("inicio"); }}>Ver los primeros pasos</button>
        <button class="chico" onclick={() => pedir("registro")}>Abrir el registro de la app</button>
        {#if d.politica}<button class="chico" onclick={() => pedir("politica")}>Qué datos guarda la app</button>{/if}
      </div>
    </section>
  </div>
{:else if pestana === "copia"}
  <section class="angosta">
    <p>Guarda en un .zip tus ajustes, tus usuarios y los archivos que cargaste: sonidos, imágenes, personajes e insignias. Sirve para no perderlos o para pasarlos a otra PC.</p>
    <div class="fila"><button class="principal" onclick={() => pedir("exportar")}>Exportar copia</button><button onclick={() => pedir("importar")}>Importar copia</button></div>
    {#if d.copia}<p class={d.copia.bien ? "muestra" : "alerta"}>{d.copia.texto}</p>{/if}
    <p class="nota">No lleva tus claves de OBS y de IA ni los puntos. Al importar se conservan las claves de esta PC, y lo que había antes queda en la carpeta _archive.</p>
    <p class="nota">Tus datos están en {d.datos}</p>
    <button onclick={() => pedir("carpeta_datos")}>Abrir la carpeta</button>
  </section>
{:else}
  <form class="angosta" onsubmit={guardarPuertos}>
    <p class="nota">Cada herramienta usa su puerto en esta PC. Solo hace falta cambiarlo si otro programa ya lo ocupa.</p>
    <ul class="puertos">
      {#each puertos as p (p.id)}
        <li><span>{p.nombre}</span><input type="number" min="1024" max="65535" bind:value={p.puerto} aria-label="Puerto de {p.nombre}" /><small>{p.puerto === p.original ? "" : `El original es ${p.original}`}</small></li>
      {/each}
    </ul>
    <div class="fila"><button class="principal" disabled={!puertosCambiados}>Guardar puertos</button><button type="button" onclick={() => puertos.forEach((p) => (p.puerto = p.original))}>Volver a los originales</button></div>
  </form>
{/if}

<style>
  .puertos { list-style: none; padding: 0; display: grid; gap: 6px; }
  .puertos li { display: grid; grid-template-columns: 200px 96px 1fr; gap: 12px; align-items: center; }
</style>

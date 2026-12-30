<script>
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { abrir, app, aviso, avisar, conectar, pantalla, tema } from "./estado.svelte.js";
  import { GRUPOS, herramienta, PLATAFORMAS } from "./herramientas.js";
  import Ayuda from "./kit/Ayuda.svelte";
  import Lineas from "./kit/Lineas.svelte";
  import VistaPrevia from "./kit/VistaPrevia.svelte";
  import logo from "./img/logo.png";

  const MODULOS = import.meta.glob("./pantallas/*.svelte", { eager: true, import: "default" });
  const ARCHIVOS = { inicio: "Inicio", kickplays: "KickPlays" };
  const pantallaDe = (clave) => MODULOS[`./pantallas/${ARCHIVOS[clave] ?? clave[0].toUpperCase() + clave.slice(1)}.svelte`];

  const flotante = location.hash === "#flotante";
  let ayuda = $state(false);
  let previa = $state(false);
  let fallo = $state("");
  const h = $derived(herramienta(pantalla.clave));
  const Pantalla = $derived(pantallaDe(pantalla.clave));

  onMount(() => conectar().catch((e) => (fallo = String(e))));

  $effect(() => {
    document.documentElement.dataset.tema = tema.claro ? "claro" : "oscuro";
    document.documentElement.style.zoom = tema.tamano;
    localStorage.tema = JSON.stringify(tema);
    invoke("tema", { oscuro: !tema.claro });
  });

  function ir(clave) {
    ayuda = previa = false;
    abrir(clave).catch((e) => avisar(String(e), true));
  }
  async function general(accion, datos, hecho) {
    try {
      await invoke("pedir", { clave: "general", accion, datos });
      if (hecho) avisar(hecho);
    } catch (e) {
      avisar(String(e), true);
    }
  }
</script>

{#snippet entrada(clave, nombre, envivo)}
  {@const estado = app.herramientas[clave]}
  <button class="ir" aria-current={pantalla.clave === clave ? "page" : undefined} onclick={() => ir(clave)}>
    {nombre}{#if estado && (estado[0] === "aviso" || estado[0] === "error" || (estado[0] === "bien" && envivo))}<i class={estado[0]} title={estado[1]}></i>{/if}
  </button>
{/snippet}

{#if fallo}
  <p class="alerta">{fallo}</p>
{:else if flotante}
  <div class="flotante"><Lineas /></div>
{:else if app.listo && pantalla.datos}
  <div class="ventana">
    <nav>
      <div class="marca"><img src={logo} alt="" /><b>Streamer Hub</b></div>
      <div class="menu">
        {@render entrada("inicio", "Directo")}
        {#each GRUPOS as [grupo, lista] (grupo)}
          <h3>{grupo}</h3>
          {#each lista as x (x.clave)}{@render entrada(x.clave, x.nombre, grupo === "En vivo")}{/each}
        {/each}
      </div>
      <button class="perfil" aria-current={pantalla.clave === "ajustes" ? "page" : undefined} onclick={() => ir("ajustes")}>
        {#if app.perfil?.foto}<img src={app.perfil.foto} alt="" />{/if}
        <span>{app.perfil?.nombre || "Tu canal"}<small>Ajustes</small></span>
      </button>
    </nav>

    <main>
      <header>
        <div>
          <h1>{h.nombre}{#if !h.probada}<small class="prueba" title="Todavía no se usó en un directo real">En prueba</small>{/if}</h1>
          {#if pantalla.clave === "inicio"}
            <ul class="plataformas">
              {#each PLATAFORMAS as [clave, nombre] (clave)}
                {@const p = app.plataformas[clave]}
                <li class:conectada={p?.bien} title={p?.error || (p?.bien ? "Conectado" : "Sin conectar")}><i class={p?.bien ? "bien" : p?.error ? "aviso" : "apagado"}></i>{nombre}</li>
              {/each}
              <li class:conectada={pantalla.datos.obs}><i class={pantalla.datos.obs ? "bien" : "apagado"}></i>OBS{pantalla.datos.obs ? "" : " sin conectar"}</li>
              {#if app.servidor === false}<li><i class="error"></i>El servidor local no arrancó</li>{/if}
            </ul>
          {:else}
            <p>{h.texto}</p>
          {/if}
        </div>
        <div class="acciones">
          {#if app.version_nueva}<button class="chico" onclick={() => ir("ajustes")}>Hay una versión nueva: {app.version_nueva}</button>{/if}
          {#if h.obs}<button onclick={() => general("copiar_link", { id: h.obs }, "Link copiado: pegalo en OBS como fuente de navegador")}>Copiar link para OBS</button>{/if}
          {#if h.muestra}<button aria-pressed={previa} onclick={() => (previa = !previa)}>{previa ? "Cerrar vista previa" : "Vista previa"}</button>{/if}
          {#if h.clave !== "inicio" && h.clave !== "ajustes" && h.clave !== "lienzo" && h.clave !== "deck" && h.clave !== "resumen"}
            <button aria-pressed={ayuda} onclick={() => (ayuda = !ayuda)}>{ayuda ? "Volver" : "Ayuda"}</button>
          {/if}
        </div>
      </header>
      <div class="cuerpo">
        <div class="contenido" class:entero={pantalla.clave === "inicio"}>
          {#key pantalla.clave}{#if ayuda}<Ayuda clave={pantalla.clave} />{:else}<Pantalla />{/if}{/key}
        </div>
        {#if previa && h.muestra && app.servidor}<VistaPrevia clave={pantalla.clave} />{/if}
      </div>
    </main>
  </div>
{/if}
{#if aviso.texto}<div class="cartel" class:mal={aviso.mal} role="status">{aviso.texto}</div>{/if}

<style>
  .ventana { display: grid; grid-template-columns: 216px minmax(0, 1fr); height: 100%; }
  :global(#app) { height: 100%; }
  nav { display: grid; grid-template-rows: auto minmax(0, 1fr) auto; background: var(--costado); min-height: 0; }
  .marca { display: flex; align-items: center; gap: 10px; padding: 14px 18px 8px; font-size: 17px; }
  .marca img { width: 30px; image-rendering: pixelated; border-radius: 6px; }
  .menu { overflow-y: auto; padding: 0 8px 12px; }
  .menu h3 { margin: 9px 10px 2px; font-size: 13px; font-weight: 500; color: var(--suave); }
  .ir { display: flex; align-items: center; justify-content: space-between; width: 100%; min-height: 28px; padding: 2px 10px; background: none; text-align: left; }
  .ir:hover { background: var(--bloque); }
  [aria-current="page"] { background: var(--alto) !important; font-weight: 700; box-shadow: inset 3px 0 var(--vivo); }
  :global(i.bien, i.aviso, i.error, i.apagado) { width: 8px; height: 8px; border-radius: 50%; flex: none; display: inline-block; }
  :global(i.bien) { background: var(--bien); }
  :global(i.aviso) { background: var(--aviso); }
  :global(i.error) { background: var(--mal); }
  :global(i.apagado) { box-shadow: inset 0 0 0 2px var(--suave); }
  .perfil { display: flex; align-items: center; gap: 10px; border-radius: 0; padding: 12px 18px; background: none; text-align: left; border-top: 1px solid var(--linea); }
  .perfil img { width: 34px; height: 34px; border-radius: 50%; object-fit: cover; }
  .perfil small { display: block; font-weight: 400; }
  main { display: grid; grid-template-rows: auto minmax(0, 1fr); min-width: 0; min-height: 0; }
  header { display: flex; justify-content: space-between; align-items: flex-start; gap: 24px; padding: 22px 28px 16px; }
  header p { color: var(--suave); margin-top: 4px; }
  .acciones { display: flex; gap: 8px; flex: none; }
  .plataformas { list-style: none; padding: 0; display: flex; flex-wrap: wrap; gap: 18px; margin-top: 6px; }
  .plataformas li { display: flex; align-items: center; gap: 7px; color: var(--suave); }
  .plataformas .conectada { color: var(--tinta); font-weight: 650; }
  .plataformas i { width: 11px; height: 11px; }
  .prueba { margin-left: 12px; padding: 2px 8px; border-radius: 4px; background: var(--alto); font-weight: 500; vertical-align: 5px; }
  .cuerpo { display: flex; min-height: 0; }
  .contenido { container-type: inline-size; flex: 1; min-width: 0; overflow-y: auto; padding: 4px 28px 28px; display: grid; gap: 20px; align-content: start; }
  .entero { align-content: stretch; grid-template-rows: minmax(0, 1fr); padding-bottom: 20px; }
  .flotante { height: 100vh; padding: 6px; background: var(--fondo); }
  .cartel { position: fixed; bottom: 20px; left: 50%; translate: -50%; max-width: 70vw; padding: 10px 18px; border-radius: 8px; background: var(--tinta); color: var(--fondo); font-weight: 600; z-index: 9; }
  .cartel.mal { background: var(--mal); color: #2a0505; }
</style>

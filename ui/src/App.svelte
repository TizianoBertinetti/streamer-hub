<script>
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { abrir, app, aviso, avisar, conectar, pantalla, pedirA, tema } from "./estado.svelte.js";
  import { buscar, GRUPOS, herramienta, PLATAFORMAS } from "./herramientas.js";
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
  const lleno = $derived(pantalla.lleno && !ayuda);
  const Pantalla = $derived(pantallaDe(pantalla.clave));

  onMount(() => conectar().catch((e) => (fallo = String(e))));

  $effect(() => {
    if (!app.listo) return;
    document.documentElement.dataset.tema = tema.oscuro ? "oscuro" : "claro";
    document.documentElement.style.zoom = tema.tamano;
    if (!flotante) invoke("tema", { oscuro: tema.oscuro, tamano: tema.tamano }).catch((e) => avisar(String(e), true));
  });

  /** El índice acompaña a la herramienta abierta aunque no entre entero. */
  const alaVista = (clave) => (boton) => { if (pantalla.clave === clave) boton.scrollIntoView({ block: "nearest" }); };

  let busqueda = $state("");
  let campo = $state();
  const encontradas = $derived(busqueda.trim() ? buscar(busqueda) : null);
  const estado = $derived(app.herramientas[pantalla.clave]);
  const conAyuda = $derived(!["inicio", "ajustes", "lienzo", "deck", "resumen"].includes(pantalla.clave));

  function ir(clave) {
    ayuda = previa = false;
    busqueda = "";
    abrir(clave).catch((e) => avisar(String(e), true));
  }
  function tecla(e) {
    if ((e.ctrlKey && e.key.toLowerCase() === "k") || (e.ctrlKey && e.key.toLowerCase() === "f" && pantalla.clave !== "lienzo")) {
      e.preventDefault();
      campo?.focus();
      campo?.select();
    } else if (e.key === "F1" && conAyuda) {
      e.preventDefault();
      ayuda = !ayuda;
    }
  }
  function enBusqueda(e) {
    if (e.key === "Enter" && encontradas?.length) {
      ir(encontradas[0].clave);
      campo.blur();
    } else if (e.key === "Escape") {
      busqueda = "";
      campo.blur();
    }
  }
</script>

<svelte:window onkeydown={tecla} />

{#snippet entrada(h)}
  {@const luz = app.herramientas[h.clave]?.[0]}
  <button class="ir" title={lleno ? h.nombre : undefined} {@attach alaVista(h.clave)} aria-current={pantalla.clave === h.clave ? "page" : undefined} onclick={() => ir(h.clave)}>
    <span class="num">{h.numero}</span><span>{h.nombre}</span>{#if luz === "aviso" || luz === "error"}<i class={luz} title={app.herramientas[h.clave][1]}></i>{/if}
  </button>
{/snippet}

{#snippet luz(tipo, nombre, detalle)}
  <span class="luz" title={detalle}><i class={tipo}></i>{nombre}</span>
{/snippet}

{#if fallo}
  <p class="alerta">{fallo}</p>
{:else if flotante}
  <div class="flotante"><Lineas /></div>
{:else if app.listo && pantalla.datos}
  <div class="ventana" class:lleno>
    <nav>
      <div class="marca"><img src={logo} alt="" /><b>Streamer Hub</b></div>
      <input class="buscar" bind:this={campo} bind:value={busqueda} onkeydown={enBusqueda} placeholder="Buscar (Ctrl+K)" aria-label="Buscar una herramienta" />
      <div class="menu">
        {#if encontradas}
          {#each encontradas as x (x.clave)}{@render entrada(x)}{:else}<p class="nota sin">No hay ninguna herramienta con «{busqueda}».</p>{/each}
        {:else}
          {@render entrada(herramienta("inicio"))}
          {#each GRUPOS as [grupo, lista] (grupo)}
            <h3>{grupo}</h3>
            {#each lista as x (x.clave)}{@render entrada(x)}{/each}
          {/each}
        {/if}
      </div>
      <div class="fijo">{@render entrada(herramienta("ajustes"))}</div>
      <button class="perfil" onclick={() => ir("ajustes")}>
        {#if app.perfil?.foto}<img src={app.perfil.foto} alt="" />{:else}<span class="inicial">{app.perfil?.nombre?.[0]?.toUpperCase() ?? "?"}</span>{/if}
        <span><b>{app.perfil?.nombre || "Sin perfil"}</b><small>{app.perfil?.nombre ? `@${app.perfil.nombre.toLowerCase()}` : "Vinculalo en Ajustes"}</small></span>
      </button>
    </nav>

    <main class:lleno>
      {#if !lleno}<header>
        <div>
          <span class="recuadro">{h.numero}</span>
          <div class="titulo">
            <h1>{h.nombre}</h1>
            {#if estado}<span class={["sello", estado[0]]}><i class={estado[0]}></i>{estado[1]}</span>{/if}
            {#if !h.probada}<span class="prueba" title="Todavía no se probó en un directo real">Experimental</span>{/if}
          </div>
          <p>{h.texto}</p>
        </div>
        <div class="acciones">
          {#if h.obs}<button class="chico" onclick={() => pedirA("general", "copiar_link", { id: h.obs }, "Link copiado: pegalo en OBS como fuente de navegador")}>Copiar link para OBS</button>{/if}
          {#if h.muestra}<button class="chico" aria-pressed={previa} onclick={() => (previa = !previa)}>{previa ? "Ocultar vista previa" : "Vista previa"}</button>{/if}
          {#if conAyuda}<button class="chico" title="F1" onclick={() => (ayuda = !ayuda)}>{ayuda ? "Volver" : "Ayuda"}</button>{/if}
        </div>
      </header>{/if}
      <div class="cuerpo">
        <div class="contenido" class:entero={["inicio", "lienzo"].includes(pantalla.clave)} class:lleno>
          {#key pantalla.clave}{#if ayuda}<Ayuda clave={pantalla.clave} />{:else}<Pantalla />{/if}{/key}
        </div>
        {#if previa && h.muestra && app.servidor}<VistaPrevia clave={pantalla.clave} />{/if}
      </div>
    </main>

    <footer class="pie">
      {@render luz(app.servidor === false ? "error" : app.servidor ? "bien" : "aviso", app.servidor === false ? "El servidor local no arrancó" : "Servidor")}
      {#each PLATAFORMAS as [clave, nombre] (clave)}
        {@const p = app.plataformas[clave]}
        {@render luz(p?.bien ? "bien" : p?.error ? "aviso" : "apagado", nombre, p?.error || (p?.bien ? "Conectado" : "Sin conectar"))}
      {/each}
      {@render luz(app.obs ? "bien" : "apagado", "OBS", app.obs ? "Conectado" : "Sin conectar")}
      <span class="hueco"></span>
      {#if app.version_nueva}<button class="chico" onclick={() => ir("ajustes")}>Hay una versión nueva: {app.version_nueva}</button>{/if}
      <div class="par" role="group" aria-label="Tema">
        <button aria-pressed={!tema.oscuro} onclick={() => (tema.oscuro = false)}>Claro</button><button aria-pressed={tema.oscuro} onclick={() => (tema.oscuro = true)}>Oscuro</button>
      </div>
      <span>v{app.version}</span>
    </footer>
  </div>
{/if}
{#if aviso.texto}<div class="cartel" class:mal={aviso.mal} role="status">{aviso.texto}</div>{/if}

<style>
  .ventana { display: grid; grid-template: minmax(0, 1fr) auto / 240px minmax(0, 1fr); height: 100%; }
  :global(#app) { height: 100%; }
  /* El editor pide lugar: el índice queda con los números */
  .ventana.lleno { grid-template-columns: 58px minmax(0, 1fr); }
  .lleno > nav :is(.marca b, .buscar, h3, .ir span:last-of-type, .perfil span:last-child) { position: absolute; width: 1px; min-height: 0 !important; height: 1px; padding: 0; margin: 0 !important; overflow: hidden; clip-path: inset(50%); }
  .lleno > nav { position: relative; }
  .lleno > nav .marca { padding: 9px 10px; }
  .lleno > nav .ir { padding: 0 6px 0 18px; }
  .lleno > nav .ir i { margin-left: -6px; }
  .lleno > nav .perfil { padding: 8px 11px; }
  .lleno > nav .menu { scrollbar-width: none; }
  nav { display: grid; grid-template-rows: auto auto minmax(0, 1fr) auto auto; background: var(--costado); border-right: 1px solid var(--linea); min-height: 0; }
  .marca { display: flex; align-items: center; gap: 11px; padding: 12px 18px 9px; }
  .marca img { width: 38px; border-radius: 2px; }
  .marca b { font: 400 17px var(--titulos); }
  .buscar { width: auto !important; margin: 0 14px 8px 18px; min-height: 28px !important; }
  .menu { overflow-y: auto; padding-bottom: 8px; }
  .menu h3 { margin: 6px 18px 1px; font-size: 11.5px; font-weight: 700; text-transform: uppercase; color: var(--tenue); }
  .fijo { padding: 4px 0; border-top: 1px solid var(--linea); }
  .sin { padding: 6px 18px; }
  .ir, .ir:active:not(:disabled) { display: flex; align-items: center; width: 100%; min-height: 24px; padding: 0 12px 0 18px; border: solid transparent; border-width: 1px 0; border-radius: 0; background: none; box-shadow: none; color: var(--suave); text-align: left; }
  .ir i { margin-left: auto; }
  .num { width: 28px; font: 12.5px var(--titulos); font-variant-numeric: lining-nums tabular-nums; color: var(--tenue); }
  .ir[aria-current] { background: var(--bloque); border-color: var(--linea); box-shadow: inset 3px 0 var(--vivo); color: var(--tinta); font-weight: 700; }
  .ir[aria-current] .num { color: var(--vivo-texto); }
  :global(i.bien, i.aviso, i.error, i.apagado) { width: 7px; height: 7px; border-radius: 50%; flex: none; display: inline-block; }
  :global(i.bien) { background: #3e8c58; }
  :global(i.aviso) { background: #d29a20; }
  :global(i.error) { background: #cc3b2c; }
  :global(i.apagado) { background: #a9a091; }
  .perfil, .perfil:active:not(:disabled) { display: flex; align-items: center; gap: 10px; padding: 8px 18px; border: 0; border-top: 1px solid var(--linea); border-radius: 0; background: none; box-shadow: none; text-align: left; }
  .perfil img, .inicial { width: 34px; height: 34px; object-fit: cover; }
  .inicial { display: grid; place-content: center; border: 1px solid var(--linea-fuerte); background: var(--alto); font: 17px var(--titulos); }
  .perfil small { display: block; }
  .par { display: flex; border: 1px solid var(--linea-fuerte); }
  .par button, .par button:active:not(:disabled) { min-height: 20px; padding: 0 10px; border: 0; border-radius: 0; box-shadow: none; font-size: 12.5px; }
  main.lleno { grid-template-rows: minmax(0, 1fr); }
  .lleno .cuerpo { border-top: 0; }
  main { display: grid; grid-template-rows: auto minmax(0, 1fr); min-width: 0; min-height: 0; }
  header { display: flex; justify-content: space-between; align-items: flex-end; gap: 24px; padding: 18px 28px 12px; }
  header p { color: var(--suave); margin-top: 2px; }
  .recuadro { display: inline-block; padding: 0 8px 1px; background: var(--tinta); color: var(--fondo); font: 12.5px/18px var(--titulos); font-variant-numeric: lining-nums; }
  .titulo { display: flex; flex-wrap: wrap; align-items: baseline; gap: 4px 14px; }
  .prueba { font-size: 12.5px; color: var(--tenue); border-bottom: 1px dotted; cursor: help; }
  .acciones { display: flex; align-items: center; gap: 8px; flex: none; align-self: flex-start; margin-top: 18px; }
  .sello { display: flex; align-items: center; gap: 6px; color: var(--suave); font-size: 12.5px; font-weight: 700; }
  .sello.bien { color: var(--bien); }
  .sello.aviso { color: var(--aviso); }
  .sello.error { color: var(--mal); }
  .cuerpo { display: flex; min-height: 0; border-top: 1px solid var(--linea); }
  .cuerpo:has(:global([role="tablist"])) { border-top: 0; }
  .contenido { container-type: inline-size; flex: 1; min-width: 0; overflow-y: auto; padding: 0 28px 24px; display: grid; gap: 16px; align-content: start; }
  .contenido:not(:has(> :global([role="tablist"]))) { padding-top: 16px; }
  .entero { align-content: stretch; grid-template-rows: minmax(0, 1fr); padding-bottom: 16px; }
  .contenido.lleno { padding: 0 !important; gap: 0; align-content: stretch; grid-template-rows: minmax(0, 1fr); overflow: hidden; }
  .pie { grid-column: 1 / 3; display: flex; align-items: center; gap: 18px; min-height: 28px; padding: 0 16px; background: var(--costado); border-top: 3px double var(--linea-fuerte); color: var(--suave); font-size: 12.5px; }
  .luz { display: flex; align-items: center; gap: 6px; }
  .hueco { flex: 1; }
  .flotante { height: 100vh; padding: 6px; }
  .cartel { position: fixed; bottom: 42px; left: 50%; translate: -50%; max-width: 70vw; padding: 9px 16px; border-left: 3px solid var(--vivo); background: var(--tinta); color: var(--fondo); font-weight: 600; z-index: 9; }
  .cartel.mal { background: var(--mal-fondo); border: 1px solid var(--mal); color: var(--mal); }
</style>

<script>
  /** Video largo: escucha todo el video, propone historias y deja retocar el guion antes de armarlo. */
  import { untrack } from "svelte";
  import { irA, pantalla, pedir } from "../../estado.svelte.js";
  import Borrar from "../../kit/Borrar.svelte";
  import Campo from "../../kit/Campo.svelte";
  import { dolares } from "../../kit/dolares.js";
  import Llave from "../../kit/Llave.svelte";

  /** Horas del guion, en segundos enteros: 1:02:09. */
  function hora(t) {
    const n = Math.max(0, Math.round(t ?? 0));
    const [h, m, s] = [Math.floor(n / 3600), Math.floor(n / 60) % 60, n % 60].map((x) => String(x).padStart(2, "0"));
    return h === "00" ? `${Number(m)}:${s}` : `${Number(h)}:${m}:${s}`;
  }

  /** `indice`: el VOD elegido en la lista. `listo`: hay un video elegido. `archivo`: es uno de la compu. */
  let { indice, listo, archivo } = $props();

  const d = $derived(pantalla.datos);
  const g = $derived(d.guion);
  const armando = $derived(d.exportacion.progreso !== null);

  let minutos = $state(12);
  let tema = $state("");
  let modelo = $state("");
  let subtitulos = $state(false);
  let guion = $state(null); // la historia elegida, ya retocada
  let abierta = $state(-1);
  let renglones = $state([]);

  const historias = $derived(g.historias ?? []);
  const elegido = $derived(modelo || g.modelo);
  const total = $derived((guion?.parts ?? []).reduce((suma, p) => suma + p.e - p.s, 0));
  const papel = (clave) => g.papeles.find(([k]) => k === clave)?.[1] ?? "Parte";
  const dichos = $derived(abierta < 0 || !guion ? [] : renglones.filter((l) => l.e > guion.parts[abierta].s && l.s < guion.parts[abierta].e));

  // Al llegar otras se suelta el guion anterior; si solo hay una, no hace falta elegir
  const llegaron = $derived(JSON.stringify(historias));
  $effect(() => {
    llegaron;
    untrack(() => {
      guion = null;
      abierta = -1;
      if (historias.length === 1) usar(historias[0]);
    });
  });

  function usar(historia) {
    guion = $state.snapshot(historia);
    abierta = -1;
  }
  const proponer = () => pedir("proponer_historias", { minutos, tema, modelo: elegido });
  /** Lo que se dice alrededor de la parte abierta. Si mientras tanto se abrió otra, no va. */
  async function leer() {
    const p = guion.parts[abierta];
    const texto = await pedir("texto_guion", { desde: p.s, hasta: p.e });
    if (texto && guion?.parts[abierta] === p) renglones = texto;
  }
  async function abrir(i) {
    abierta = abierta === i ? -1 : i;
    renglones = [];
    if (abierta >= 0) await leer();
  }
  function mover(i, hacia) {
    const [parte] = guion.parts.splice(i, 1);
    guion.parts.splice(i + hacia, 0, parte);
    abierta = -1;
  }
  function sacar(i) {
    guion.parts.splice(i, 1);
    abierta = -1;
  }
  /** Corre un borde de a un renglón. */
  async function borde(cual, suma) {
    const p = guion.parts[abierta];
    if (cual === "s") {
      const nuevo = suma ? renglones.findLast((l) => l.s < p.s) : dichos[1];
      if (nuevo) p.s = Math.max(0, nuevo.s - 0.3);
    } else {
      const nuevo = suma ? renglones.find((l) => l.e > p.e) : dichos.at(-2);
      if (nuevo) p.e = nuevo.e + 0.5;
    }
    await leer();
  }
</script>

{#snippet opciones()}
  <Campo nombre="Duración">
    <select bind:value={minutos}>{#each [8, 12, 20, 30] as m (m)}<option value={m}>Unos {m} minutos</option>{/each}</select>
  </Campo>
  {#if g.ia}
    <Campo nombre="Sobre qué" ayuda="Opcional. Por ejemplo: «la pelea con el jefe final»."><input bind:value={tema} maxlength="300" placeholder="Lo que encuentre la IA" /></Campo>
    <Campo nombre="Modelo" ayuda="Costo aproximado de este pedido. A {g.ia} se le manda el texto de lo que se dijo, nunca el video.">
      <select value={elegido} onchange={(e) => (modelo = e.target.value)}>
        {#each g.modelos as m (m.id)}<option value={m.id}>{m.id}: {dolares(m.costo)}{m.gratis ? " o gratis" : ""}</option>{/each}
        {#if !g.modelos.some((m) => m.id === elegido)}<option value={elegido}>{elegido}: precio desconocido</option>{/if}
      </select>
    </Campo>
  {:else}
    <p class="nota">Para que encuentre historias hace falta la clave de una IA (Gemini tiene uso gratis). <button class="chico" onclick={() => irA("personajes", "ajustes")}>Cargar la clave</button></p>
  {/if}
  <div class="fila">
    {#if g.ia}<button class={{ principal: !historias.length }} disabled={g.pensando} onclick={proponer}>{g.pensando ? "Buscando historias…" : historias.length ? "Buscar de nuevo" : "Buscar historias"}</button>{/if}
    <button disabled={g.pensando} onclick={() => pedir("tramo_intenso", { minutos })}>Usar el tramo más intenso</button>
  </div>
{/snippet}

{#if g.estado}<p class={g.estado.bien ? "nota" : "alerta"}>{g.estado.texto}</p>{/if}

{#if !g.escuchado}
  {#if !d.preparar.voz && archivo}<p class="alerta">Falta el reconocimiento de voz: sin él no hay forma de saber qué se dijo en el video. Se baja con «Preparar el Clipper».</p>
  {:else}<p class="nota">{archivo ? "Escuchar un video de la compu tarda más o menos un tercio de lo que dura." : "Un VOD de Kick se escucha en menos de un minuto, con los subtítulos que ya publica. Si no los tiene, se transcribe acá y tarda más."}</p>{/if}
  {#if !d.vods.escaneando}
    <div class="fila"><button class="principal" disabled={!listo || (archivo && !d.preparar.voz)} onclick={() => pedir("escuchar_video", { indice })}>Escuchar el video</button></div>
  {/if}
{:else}
  <div class="fila">
    <span class="muestra">Escuchado: {g.escuchado.titulo || "Sin título"}, {hora(g.escuchado.segundos)}</span>
    <button class="chico" onclick={() => pedir("cerrar_guion")}>Usar otro video</button>
  </div>

  {#if historias.length}
    <details><summary>Buscar otras historias</summary>{@render opciones()}</details>
  {:else}{@render opciones()}{/if}
  {#if g.pensando}<progress></progress><p class="nota">La IA está leyendo todo el stream. Puede tardar un par de minutos.</p>{/if}

  {#if historias.length > 1}
    <h3>Elegí qué contar</h3>
    <ul class="lista historias">
      {#each historias as h, i (i)}
        <li><button aria-pressed={guion?.title === h.title} onclick={() => usar(h)}><b>{h.title}</b><small>dura {hora(h.parts.reduce((s, p) => s + p.e - p.s, 0))}</small><span>{h.summary}</span></button></li>
      {/each}
    </ul>
  {/if}

  {#if guion}
    <h3>Guion</h3>
    <p class="nota">Son los pedazos del stream que entran, en orden. Tocá uno para leer qué se dice y moverle el principio o el final.</p>
    {#if historias.length === 1 && guion.summary}<p class="nota">{guion.summary}</p>{/if}
    <Campo nombre="Título"><input bind:value={guion.title} maxlength="90" /></Campo>
    <ol>
      {#each guion.parts as p, i (p)}
        <li>
          <button class="parte" aria-expanded={abierta === i} onclick={() => abrir(i)}>
            <small>{papel(p.role)}</small>
            <b>{p.title || papel(p.role)}</b>
            <small>dura {hora(p.e - p.s)}</small>
            {#if p.why && abierta !== i}<span>{p.why}</span>{/if}
          </button>
          {#if abierta === i}
            <div class="detalle">
              <Campo nombre="Capítulo"><input bind:value={p.title} maxlength="80" /></Campo>
              <Campo nombre="Cartel al empezar"><input bind:value={p.card} maxlength="60" placeholder="Sin cartel" /></Campo>
              <div class="fila"><span class="borde">Empieza en {hora(p.s)}</span><button class="chico" onclick={() => borde("s", true)}>Empezar antes</button><button class="chico" disabled={dichos.length < 2} onclick={() => borde("s", false)}>Empezar después</button></div>
              <div class="dicho">{#each dichos as l, n (n)}<p>{l.text}</p>{:else}<p class="nota">Acá no se dice nada.</p>{/each}</div>
              <div class="fila"><span class="borde">Termina en {hora(p.e)}</span><button class="chico" disabled={dichos.length < 2} onclick={() => borde("e", false)}>Terminar antes</button><button class="chico" onclick={() => borde("e", true)}>Terminar después</button></div>
              <div class="fila">
                <button class="chico" disabled={i === 0} onclick={() => mover(i, -1)}>Poner antes</button>
                <button class="chico" disabled={i === guion.parts.length - 1} onclick={() => mover(i, 1)}>Poner después</button>
                <Borrar chico nombre="Sacar del video" seguro="Sí, sacarla" borrar={() => sacar(i)} />
              </div>
            </div>
          {/if}
        </li>
      {/each}
    </ol>
    <div class="armar">
      <b>{guion.parts.length === 1 ? "1 parte" : `${guion.parts.length} partes`}, {hora(total)}</b>
      <Llave nombre="Con subtítulos" puesta={subtitulos} cambiar={(v) => (subtitulos = v)} />
      <button class="principal" disabled={armando || !guion.parts.length} onclick={() => pedir("armar_guion", { guion: $state.snapshot(guion), subtitulos })}>Armar el video</button></div>
  {/if}
{/if}

<style>
  h3 { margin: 14px 0 6px; font-size: 15px; }
  ol { list-style: none; margin: 8px 0; padding: 0; border: 1px solid var(--linea); }
  ol li + li { border-top: 1px solid var(--linea); }
  .armar { position: sticky; bottom: -24px; display: flex; flex-wrap: wrap; align-items: center; gap: 8px 20px; margin-top: 10px; padding: 10px 12px; background: var(--bloque); border: 1px solid var(--linea-fuerte); }
  .armar .principal { margin-left: auto; }
  .borde { min-width: 150px; }
  details { margin: 10px 0; }
  summary { cursor: pointer; }
  .parte { box-shadow: none !important; display: grid; grid-template-columns: 84px 1fr auto; gap: 10px; align-items: baseline; width: 100%; padding: 8px 12px; border: 0; background: none; text-align: left; }
  .parte:hover, .parte[aria-expanded="true"] { background: var(--bloque); }
  .parte span { grid-column: 2 / -1; max-width: 78ch; color: var(--suave); }
  .detalle { display: grid; gap: 8px; padding: 8px 12px 12px; background: var(--bloque); }
  .dicho { max-height: 190px; overflow: auto; padding: 8px 10px; background: var(--fondo); border: 1px solid var(--linea); }
  .dicho p { margin: 0 0 4px; }
  progress { width: 100%; height: 8px; }
  .historias button { grid-template-columns: 1fr auto !important; gap: 4px 14px !important; }
  .historias span { grid-column: 1 / -1; max-width: 78ch; white-space: normal !important; }
  @container (max-width: 520px) { .parte { grid-template-columns: 1fr auto; } .parte b { grid-column: 1 / -1; grid-row: 2; } .parte span { grid-column: 1 / -1; } }
</style>

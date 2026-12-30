<script>
  import { avisar, pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Campo from "../kit/Campo.svelte";
  import Pestanas from "../kit/Pestanas.svelte";

  const d = $derived(pantalla.datos);
  const ajustes = $derived(d?.ajustes ?? {});
  let pestana = $state("apariencia");
  let destino = $state("");
  let acentoTexto = $state("");
  let cssTexto = $state("");

  const presetActivo = $derived(
    destino ? ajustes.per_tool?.[destino]?.preset ?? "" : ajustes.preset || d?.predeterminado || "",
  );
  const presetGeneral = $derived(d?.temas?.find((t) => t.clave === ajustes.preset) ?? d?.temas?.[0]);
  const cssGuardado = $derived(destino ? ajustes.per_tool?.[destino]?.css ?? "" : ajustes.css ?? "");

  const cssPendiente = $derived(cssTexto !== cssGuardado);
  const nombreOverlay = (id, nombre) => {
    const propio = ajustes.per_tool?.[id];
    return propio?.preset || propio?.css ? `${nombre} (distinto)` : nombre;
  };
  $effect(() => {
    acentoTexto = ajustes.accent ?? "";
  });

  $effect(() => {
    cssTexto = cssGuardado;
  });

  async function aplicarAcento(color) {
    const limpio = await pedir("acento", { color });
    if (limpio !== undefined) acentoTexto = limpio;
    else acentoTexto = ajustes.accent ?? "";
  }

  async function aplicarCss() {
    const res = await pedir("css", { destino, css: cssTexto });
    if (!res) return;
    cssTexto = res.css;
    if (res.recortado) {
      avisar("CSS aplicado sin lo que no se permite: links externos, @import, barras invertidas y comentarios.", true);
    } else {
      avisar("CSS aplicado");
    }
  }
</script>

<Pestanas opciones={[["apariencia", "Apariencia"], ["avanzado", "CSS y archivos"]]} bind:elegida={pestana} />

{#if d.aviso}
  <p class={d.aviso.bien ? "nota" : "alerta"}>{d.aviso.texto}</p>
{/if}

{#if pestana === "apariencia"}
  <div class="dos">
    <section>
      <h2>Qué overlay cambiar</h2>
      <Campo nombre="Overlay" ayuda="Elegí uno solo si querés que se vea distinto de los demás.">
        <select bind:value={destino}>
          <option value="">Todos los overlays</option>
          {#each d.herramientas as [id, nombre] (id)}
            <option value={id}>{nombreOverlay(id, nombre)}</option>
          {/each}
        </select>
      </Campo>

      <h2>Galería</h2>
      <ul class="lista">
        {#if destino && presetGeneral}
          <li>
            <button aria-pressed={presetActivo === ""} onclick={() => pedir("preset", { destino, clave: "" })}>
              <span class="muestra-colores">
                <i style="background:{presetGeneral.papel}"></i>
                <i style="background:{presetGeneral.tinta}"></i>
                <i style="background:{presetGeneral.acento}"></i>
                <i style="background:{presetGeneral.laca}"></i>
              </span>
              <b>Igual que los demás</b>
              <small>{presetActivo === "" ? "En uso" : ""}</small>
            </button>
          </li>
        {/if}
        {#each d.temas as t (t.clave)}
          <li>
            <button aria-pressed={presetActivo === t.clave} onclick={() => pedir("preset", { destino, clave: t.clave })}>
              <span class="muestra-colores">
                <i style="background:{t.papel}"></i>
                <i style="background:{t.tinta}"></i>
                <i style="background:{t.acento}"></i>
                <i style="background:{t.laca}"></i>
              </span>
              <b>{t.nombre}</b>
              <small>{presetActivo === t.clave ? "En uso" : ""}</small>
            </button>
          </li>
        {/each}
      </ul>
    </section>

    <section class="ficha">
      <h2>Color y letra</h2>
      {#if destino}
        <p class="nota">El color, la letra y el fondo son iguales para todos.</p>
        <button onclick={() => (destino = "")}>Cambiarlos en todos los overlays</button>
      {:else}
        <Campo nombre="Color principal">
          <div class="fila">
            {#each d.temas as t (t.clave)}
              <button
                type="button"
                class="chip"
                title={t.nombre}
                aria-label={t.nombre}
                aria-pressed={(ajustes.accent ?? "").toLowerCase() === t.acento.toLowerCase()}
                style="background:{t.acento}"
                onclick={() => aplicarAcento(t.acento)}
              ></button>
            {/each}
            <button type="button" class="chico" aria-pressed={!ajustes.accent} onclick={() => aplicarAcento("")}>Del tema</button>
          </div>
        </Campo>

        <Campo nombre="Color a mano">
          <div class="fila">
          <input
            type="color"
            aria-label="Elegir color"
            value={acentoTexto || presetGeneral?.acento || "#c8402b"}
            onchange={(e) => aplicarAcento(e.target.value)}
          />
          <input
            bind:value={acentoTexto}
            placeholder="#C8402B"
            onchange={() => aplicarAcento(acentoTexto)}
          />
          </div>
        </Campo>

        <Ajuste tipo="opciones" clave="font" nombre="Letra" opciones={d.letras} />

        <Campo nombre="Fondos oscuros">
          <select
            value={ajustes.lacquer ?? 90}
            onchange={(e) => pedir("ajuste", { clave: "lacquer", valor: Number(e.target.value) })}
          >
            {#each d.lacas as [valor, nombre] (valor)}
              <option value={valor}>{nombre}</option>
            {/each}
          </select>
        </Campo>
      {/if}
    </section>
  </div>
{:else}
  <section class="angosta">
    <h2>CSS propio</h2>
    <Campo nombre="Overlay" ayuda={cssPendiente ? "Aplicá o descartá los cambios para pasar a otro." : ""}>
      <select bind:value={destino} disabled={cssPendiente}>
        <option value="">Todos los overlays</option>
        {#each d.herramientas as [id, nombre] (id)}
          <option value={id}>{nombreOverlay(id, nombre)}</option>
        {/each}
      </select>
    </Campo>
    <Campo nombre="Reglas CSS" apilado ayuda="Se aplica después del tema. No se permiten links externos ni @import.">
      <textarea rows="6" bind:value={cssTexto} placeholder=".msg-user &#123; text-transform: uppercase; &#125;"></textarea>
    </Campo>
    <div class="fila">
      <button class="principal" disabled={!cssPendiente} onclick={aplicarCss}>Aplicar CSS</button>
      <button disabled={!cssPendiente} onclick={() => (cssTexto = cssGuardado)}>Descartar</button>
    </div>

    <h2>Compartir</h2>
    <div class="fila">
      <button onclick={() => pedir("exportar")}>Exportar tema</button>
      <Borrar nombre="Importar tema" seguro="Sí, elegir archivo y reemplazar" borrar={() => pedir("importar")} />
      <Borrar
        nombre="Volver al original"
        seguro="Sí, volver al original"
        borrar={() => pedir("restablecer", {}, "Los overlays volvieron al diseño original")}
      />
    </div>
    <p class="nota">El archivo guarda los colores, la letra y el CSS de todos los overlays.</p>
  </section>
{/if}

<style>
  .chip[aria-pressed="true"] { outline: 2px solid var(--tinta); outline-offset: 2px; }
  .fila > input[type="color"] { flex: none; width: 44px; min-width: 0; padding: 2px; }
  .muestra-colores { display: inline-flex; gap: 2px; margin-right: 8px; vertical-align: middle; }
  .muestra-colores i { display: inline-block; width: 14px; height: 14px; border: 1px solid var(--linea); }
  .chip { width: 26px; height: 26px; min-height: 0; padding: 0; border: 1px solid var(--linea); }
</style>

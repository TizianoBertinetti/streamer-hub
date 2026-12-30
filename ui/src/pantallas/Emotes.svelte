<script>
  import { avisar, pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Llave from "../kit/Llave.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const POSICIONES = [
    ["bottom-left", "Abajo a la izquierda"],
    ["bottom-right", "Abajo a la derecha"],
    ["top-left", "Arriba a la izquierda"],
    ["top-right", "Arriba a la derecha"],
    ["top", "Arriba al centro"],
    ["bottom", "Abajo al centro"],
    ["center", "Centro"],
  ];
  const ESTILOS = [["card", "Ficha"], ["minimal", "Mínimo"]];
  const MOVIMIENTOS = [["fall", "Cae"], ["rise", "Sube"]];
  const PLATAFORMAS = [["kick", "Kick"], ["tiktok", "TikTok"], ["twitch", "Twitch"], ["youtube", "YouTube"]];
  const MAX_GRILLA = 200;

  const d = $derived(pantalla.datos);
  let pestana = $state("vivo");
  let link = $state("");
  let busqueda = $state("");

  const filtrados = $derived.by(() => {
    const lista = d?.emotes ?? [];
    const q = busqueda.trim().toLowerCase();
    if (!q) return lista;
    return lista.filter((e) => e.nombre.toLowerCase().includes(q));
  });
  const visibles = $derived(filtrados.slice(0, MAX_GRILLA));

  async function copiar(nombre) {
    await navigator.clipboard.writeText(nombre);
    avisar(`Copiado: ${nombre}`);
  }

  async function agregarFuente() {
    const texto = link.trim();
    if (!texto) return;
    if ((await pedir("agregar_fuente", { link: texto })) !== undefined) {
      link = "";
    }
  }
</script>

<Pestanas
  opciones={[["vivo", "En vivo"], ["biblioteca", "Emotes 7TV"], ["ajustes", "Ajustes"]]}
  bind:elegida={pestana}
/>

{#if pestana === "vivo"}
  <div class="dos">
    <section>
      <h2>Efectos en pantalla</h2>
      <Ajuste tipo="si" clave="enabled" nombre="Mostrar combos y lluvia de emotes en OBS" />
      <div class="fila">
        <button class="principal" disabled={!d.emotes.length} onclick={() => pedir("probar", { lluvia: false }, "Combo enviado al overlay")}>Probar combo</button>
        <button disabled={!d.emotes.length} onclick={() => pedir("probar", { lluvia: true }, "Lluvia enviada al overlay")}>Probar lluvia</button>
      </div>
      {#if !d.emotes.length}<p class="nota">Para probar, cargá antes algún emote en «Emotes 7TV».</p>{/if}

      <h2>Actividad</h2>
      <Registro
        lineas={d.registro}
        vacio="Acá aparecen los combos, lluvias y cargas de emotes."
        limpiar={() => pedir("limpiar")}
      />
    </section>

    <section>
      <div class="fila">
        <h2>Más usados</h2>
        <Borrar chico nombre="Reiniciar" seguro="Sí, a cero" disabled={!d.top.length} borrar={() => pedir("reiniciar_estadisticas", {}, "Contadores reiniciados")} />
      </div>
      {#if d.top.length}
        <ul class="lista">
          {#each d.top as [nombre, usos], i (nombre)}
            <li class="top-item">
              <b>{i + 1}. {nombre}</b>
              <small>{usos} {usos === 1 ? "uso" : "usos"}</small>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="vacio">Todavía no se usaron emotes.</p>
      {/if}
      <p class="nota">Cuenta desde que se abrió la app.</p>
    </section>
  </div>
{:else if pestana === "biblioteca"}
  <div class="dos">
    <section>
      <div class="fila">
        <h2>Cargar desde 7TV</h2>
        <button class="chico" disabled={d.cargando} onclick={() => pedir("actualizar", {}, "Actualizando desde 7TV")}>Actualizar todo</button>
      </div>
      <form class="fila" onsubmit={(e) => { e.preventDefault(); agregarFuente(); }}>
        <input bind:value={link} placeholder="https://7tv.app/emote-sets/… o /users/… o /emotes/…" />
        <button class="principal">Agregar</button>
      </form>
      {#if d.aviso}
        <p class={d.aviso.bien ? "nota" : "alerta"}>{d.aviso.texto}</p>
      {/if}
      <p class="nota">Sirve el link de un set de emotes, de un usuario (carga su set activo) o de un emote suelto. Se ven en el MultiChat y en los efectos.</p>
      <Ajuste tipo="si" clave="include_global" nombre="Incluir los emotes globales de 7TV" />

      <h2>Fuentes</h2>
      <ul class="lista">
        {#each d.fuentes as f (f.indice)}
          <li class="fuente-item">
            <Llave
              nombre="{f.tipo_nombre}: {f.nombre}"
              ayuda={f.error ? f.error : !f.activa ? "Apagada" : f.cantidad !== null ? `${f.cantidad} emotes` : "Cargando…"}
              puesta={f.activa}
              cambiar={() => pedir("alternar_fuente", { indice: f.indice })}
            />
            <div class="fila">
              {#if f.indice > 0}<button class="chico" onclick={() => pedir("subir_fuente", { indice: f.indice })}>Subir</button>{/if}
              <Borrar chico nombre="Quitar" seguro="Sí, quitar" borrar={() => pedir("quitar_fuente", { indice: f.indice }, "Fuente quitada")} />
            </div>
          </li>
        {:else}
          <li class="vacio">Todavía no cargaste ningún link.</li>
        {/each}
      </ul>
      <p class="nota">Si dos fuentes tienen un emote con el mismo nombre, gana la de más abajo.</p>
    </section>

    <section>
      <h2>Biblioteca</h2>
      <div class="fila">
        <input bind:value={busqueda} placeholder="Buscar emote…" />
        <span class="nota">
          {visibles.length === filtrados.length ? `${filtrados.length} emotes` : `${visibles.length} de ${filtrados.length} (buscá para ver más)`}
        </span>
      </div>
      {#if visibles.length}
        <div class="grilla">
          {#each visibles as emote (emote.nombre)}
            <button class="emote" title="Copiar «{emote.nombre}»" onclick={() => copiar(emote.nombre)}>
              <img src={emote.url} alt="" loading="lazy" />
              <span>{emote.nombre}</span>
            </button>
          {/each}
        </div>
      {:else}
        <p class="vacio">No hay emotes para mostrar.</p>
      {/if}
    </section>
  </div>
{:else}
  <section class="angosta">
    <h2>Plataformas y filtros</h2>
    <div class="fila">
      {#each PLATAFORMAS as [clave, nombre] (clave)}
        <Ajuste tipo="si" grupo="platforms" {clave} {nombre} />
      {/each}
    </div>
    <Ajuste tipo="si" clave="native" nombre="Contar también los emotes de Kick, Twitch y YouTube" />
    <Ajuste tipo="lista" clave="blocked" nombre="Emotes ignorados" ejemplo="separados por coma" />

    <h2>Combos</h2>
    <Ajuste tipo="si" clave="combo_enabled" nombre="Mostrar combos" ayuda="El mismo emote usado por varios usuarios seguidos aparece en pantalla con la cuenta." />
    {#if d.ajustes.combo_enabled}
    <Ajuste tipo="numero" clave="combo_min" nombre="Aparece desde" min={2} max={100} unidad="usuarios" />
    <Ajuste tipo="numero" clave="combo_timeout" nombre="Se corta tras" min={2} max={60} unidad="segundos sin el emote" />
    <Ajuste tipo="si" clave="combo_one_per_user" nombre="Cada usuario suma una sola vez por combo" />
    <Ajuste tipo="opciones" clave="combo_position" nombre="Posición" opciones={POSICIONES} />
    <Ajuste tipo="opciones" clave="combo_style" nombre="Estilo" opciones={ESTILOS} />
    {/if}

    <h2>Lluvia de emotes</h2>
    <Ajuste tipo="si" clave="rain_enabled" nombre="Hacer llover un emote cuando se usa mucho" />
    {#if d.ajustes.rain_enabled}
    <Ajuste tipo="numero" clave="rain_threshold" nombre="Cuando lo usan" min={2} max={200} unidad="usuarios" />
    <Ajuste tipo="numero" clave="rain_window" nombre="En" min={3} max={120} unidad="segundos" />
    <Ajuste tipo="numero" clave="rain_amount" nombre="Cantidad" min={5} max={150} unidad="emotes" />
    <Ajuste tipo="numero" clave="rain_cooldown" nombre="Repetir el mismo tras" min={0} max={600} unidad="segundos (0 = sin espera)" />
    <Ajuste tipo="opciones" clave="rain_style" nombre="Movimiento" opciones={MOVIMIENTOS} />
    {/if}
  </section>
{/if}

<style>
  .top-item, .fuente-item { display: flex; justify-content: space-between; align-items: center; gap: 12px; padding: 6px 0; border-bottom: 1px solid var(--linea); }
  .grilla { display: grid; grid-template-columns: repeat(auto-fill, minmax(110px, 1fr)); gap: 8px; margin-top: 12px; }
  .emote { display: flex; align-items: center; gap: 6px; padding: 4px 6px; border: 1px solid var(--linea); box-shadow: none; overflow: hidden; }
  .emote img { width: 24px; height: 24px; object-fit: contain; flex: none; }
  .emote span { font-size: 12.5px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>

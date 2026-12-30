<script>
  import { app, avisar, pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Campo from "../kit/Campo.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const POSICIONES = [
    ["bottom-left", "Abajo a la izquierda"],
    ["bottom-right", "Abajo a la derecha"],
    ["top-left", "Arriba a la izquierda"],
    ["top-right", "Arriba a la derecha"],
    ["top", "Arriba al centro"],
    ["bottom", "Abajo al centro"],
  ];
  const MODOS = [["always", "Fijo"], ["change", "Al cambiar de tema"], ["command", "Solo con comando"]];
  const ESTILOS = [["paper", "Papel"], ["lacquer", "Laca"]];
  const REPRODUCTORES = [["spotify", "Spotify"], ["browser", "Navegador"], ["other", "Otros"]];

  const d = $derived(pantalla.datos);
  let pestana = $state("vivo");

  async function mostrarAhora() {
    if (app.servidor === false) {
      avisar("El servidor no está conectado.", true);
      return;
    }
    await pedir("mostrar", {}, "Mostrando en OBS");
  }
</script>

<Pestanas opciones={[["vivo", "En vivo"], ["ajustes", "Ajustes"]]} bind:elegida={pestana} />

{#if pestana === "vivo"}
  <div class="dos">
    <section>
      <h2>Sonando ahora</h2>
      <div class="tema">
        {#if d.tema?.portada}
          <img class="portada" src={d.tema.portada} alt="" />
        {:else}
          <div class="portada vacia" aria-hidden="true">M</div>
        {/if}
        <div class="datos">
          {#if !d.activo}
            <p class="titulo">Detección apagada</p>
            <button onclick={() => pedir("ajuste", { clave: "enabled", valor: true })}>Prender</button>
          {:else if d.tema}
            {#if d.tema.app}<small>{d.tema.app}</small>{/if}
            <p class="titulo">{d.tema.titulo}</p>
            {#if d.tema.artista}<p class="artista">{d.tema.artista}</p>{/if}
            <small class:en-obs={d.visible}>{d.visible ? "Visible en OBS" : "Oculto en OBS"}</small>
          {:else}
            <p class="titulo">No suena nada</p>
            <p class="artista">Reproducí algo en Spotify o en el navegador.</p>
          {/if}
        </div>
      </div>

      <div class="fila">
        <button class="principal" disabled={!d.activo || !d.tema} onclick={mostrarAhora}>Mostrar ahora</button>
        <button disabled={!d.visible} onclick={() => pedir("ocultar", {}, "Oculto en OBS")}>Ocultar</button>
      </div>

      <h2>Detectado en Windows</h2>
      {#if !d.activo}
        <p class="nota">La detección está apagada.</p>
      {:else if d.sesiones?.length}
        <ul class="sesiones">
          {#each d.sesiones as s (s.clave)}
            <li class:elegida={s.elegida}>
              <b>{s.app}:</b> {s.titulo || "sin título"}{s.artista ? `, de ${s.artista}` : ""}
              <span>{s.elegida ? "En uso, " : ""}{s.estado}</span>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="vacio">No hay nada reproduciéndose en Windows.</p>
      {/if}
      <p class="nota">Es lo mismo que muestra el control de volumen de Windows. Spotify, YouTube en el navegador, YouTube Music y otros reproductores.</p>
    </section>

    <section>
      <h2>Actividad</h2>
      <Registro lineas={d.registro} vacio="Acá aparecen los cambios de tema y los pedidos del chat." limpiar={() => pedir("limpiar")} />
    </section>
  </div>
{:else}
  <div class="dos">
    <section class="angosta">
      <h2>Cuándo aparece</h2>
      <Ajuste tipo="si" clave="enabled" nombre="Detectar lo que suena y mostrarlo en OBS" />
      <Ajuste tipo="opciones" clave="mode" nombre="Modo" opciones={MODOS} />
      <Ajuste tipo="numero" clave="seconds" nombre="Se ve durante" min={3} max={120} unidad="s" ayuda={d.ajustes?.mode === "always" ? "Fijo queda siempre a la vista: esto vale para los comandos del chat." : ""} />
      <Ajuste clave="commands" nombre="Comandos del chat" ejemplo="!cancion, !song" />
      <Ajuste tipo="numero" clave="cooldown" nombre="Cooldown" min={0} max={600} unidad="s (0 = sin cooldown)" ayuda="Los comandos muestran el overlay en cualquier modo; los mods no tienen cooldown." />

      <h2>Qué se muestra</h2>
      <Campo nombre="Reproductores">
        <div class="fila">
          {#each REPRODUCTORES as [clave, nombre] (clave)}
            <Ajuste tipo="si" grupo="sources" {clave} {nombre} />
          {/each}
        </div>
      </Campo>
      <Ajuste tipo="si" clave="skip_no_artist" nombre="Ignorar lo que no tiene artista (directos de Kick o Twitch)" />
      <Ajuste tipo="si" clave="videoshare" nombre="Mostrar el video de VideoShare mientras se reproduce" />
    </section>

    <section class="angosta">
      <h2>Diseño</h2>
      <Ajuste tipo="opciones" clave="style" nombre="Estilo" opciones={ESTILOS} />
      <Ajuste tipo="opciones" clave="position" nombre="Posición" opciones={POSICIONES} />
      <Ajuste tipo="si" clave="show_cover" nombre="Mostrar la portada" />
      <Ajuste tipo="si" clave="show_progress" nombre="Mostrar la barra de progreso" />
    </section>
  </div>
{/if}

<style>
  .tema { display: flex; gap: 14px; align-items: center; margin: 0 0 14px; }
  .portada { width: 88px; height: 88px; object-fit: cover; flex: none; }
  .portada.vacia { display: grid; place-items: center; background: var(--bloque); border: 1px solid var(--linea); color: var(--suave); font-size: 1.8rem; font-weight: 700; }
  .datos { min-width: 0; }
  .titulo { font-size: 1.15rem; font-weight: 600; margin: 2px 0; }
  .artista { color: var(--suave); margin: 0 0 4px; }
  .en-obs { color: var(--bien); }
  .sesiones { list-style: none; padding: 0; margin: 8px 0; }
  .sesiones li { display: flex; gap: 8px; padding: 6px 0; border-bottom: 1px solid var(--linea); }
  .sesiones li.elegida { color: var(--tinta); }
  .sesiones li:not(.elegida) { color: var(--suave); }
  .sesiones span { margin-left: auto; color: var(--suave); }
</style>

<script>
  /**
   * Apariencia del chat en OBS. Puede abrirse sola o adentro de la pantalla Chat
   * pasando `datos` y `prefijo` (por ejemplo `prefijo="aspecto"`).
   */
  import { pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Campo from "../kit/Campo.svelte";

  let { datos = null, prefijo = "" } = $props();

  const d = $derived(datos ?? pantalla.datos?.aspecto ?? pantalla.datos);
  const ajustes = $derived(d?.ajustes ?? {});
  const cambiados = $derived(d?.cambiados ?? {});
  const accion = (nombre) => (prefijo ? `${prefijo}_${nombre}` : nombre);

  const partesOrdenadas = $derived.by(() => {
    const catalogo = new Map(d?.partes ?? []);
    return (ajustes.parts ?? [])
      .filter((k) => catalogo.has(k))
      .map((k) => [k, catalogo.get(k)]);
  });
</script>

<section class="angosta">
  <div class="grupo-titulo">
    <h2>Permanencia</h2>
    {#if cambiados.permanencia}
      <button class="chico" onclick={() => pedir(accion("restablecer"), { grupo: "permanencia" })}>Volver al original</button>
    {/if}
  </div>
  <Ajuste tipo="opciones" clave="keep" accion={accion("ajuste")} {ajustes} nombre="Mensajes viejos" opciones={d.permanencia} />
  {#if ajustes.keep === "fade"}
    <Ajuste tipo="numero" clave="seconds" accion={accion("ajuste")} {ajustes} nombre="Tiempo en pantalla" min={5} max={600} unidad="segundos" />
    <Ajuste tipo="numero" clave="fade_ms" accion={accion("ajuste")} {ajustes} nombre="Duración del desvanecido" min={0} max={3000} unidad="milisegundos (0 = de golpe)" />
  {:else}
    <p class="nota">Los mensajes quedan hasta que los empujan los nuevos.</p>
  {/if}
  <Ajuste tipo="numero" clave="max" accion={accion("ajuste")} {ajustes} nombre="Máximo en pantalla" min={5} max={100} unidad="mensajes" />

  <div class="grupo-titulo">
    <h2>Mensaje</h2>
    {#if cambiados.mensaje}
      <button class="chico" onclick={() => pedir(accion("restablecer"), { grupo: "mensaje" })}>Volver al original</button>
    {/if}
  </div>
  <Campo nombre="Orden de las partes" apilado>
    <ul class="lista">
      {#each partesOrdenadas as [clave, nombre], i (clave)}
        <li class="parte-item">
          <b>{i + 1}. {nombre}</b>
          <div class="fila">
            {#if i > 0}
              <button class="chico" onclick={() => pedir(accion("mover_parte"), { parte: clave, subir: true })}>Subir</button>
            {/if}
            {#if i + 1 < partesOrdenadas.length}
              <button class="chico" onclick={() => pedir(accion("mover_parte"), { parte: clave, subir: false })}>Bajar</button>
            {/if}
          </div>
        </li>
      {/each}
    </ul>
  </Campo>
  <Ajuste tipo="opciones" clave="layout" accion={accion("ajuste")} {ajustes} nombre="Disposición" opciones={d.disposiciones} />
  <Ajuste tipo="si" clave="show_platform" accion={accion("ajuste")} {ajustes} nombre="Mostrar la plataforma (solo si hay más de una conectada)" />
  <Ajuste tipo="si" clave="show_badges" accion={accion("ajuste")} {ajustes} nombre="Mostrar las insignias" />
  <Ajuste tipo="si" clave="show_reply" accion={accion("ajuste")} {ajustes} nombre="Mostrar a quién se responde" />
  {#if ajustes.show_reply}
    <Ajuste tipo="numero" clave="reply_chars" accion={accion("ajuste")} {ajustes} nombre="Largo de la respuesta" min={20} max={200} unidad="letras" />
  {/if}

  <div class="grupo-titulo">
    <h2>Texto</h2>
    {#if cambiados.texto}
      <button class="chico" onclick={() => pedir(accion("restablecer"), { grupo: "texto" })}>Volver al original</button>
    {/if}
  </div>
  <Ajuste tipo="numero" clave="size" accion={accion("ajuste")} {ajustes} nombre="Tamaño" min={70} max={200} unidad="% (100 = normal)" />
  <Ajuste tipo="opciones" clave="font" accion={accion("ajuste")} {ajustes} nombre="Letra" opciones={d.letras} />
  <Ajuste tipo="opciones" clave="outline" accion={accion("ajuste")} {ajustes} nombre="Contorno" opciones={d.contornos} />
  <Ajuste tipo="numero" clave="gap" accion={accion("ajuste")} {ajustes} nombre="Espacio entre mensajes" min={0} max={24} unidad="px" />

  <div class="grupo-titulo">
    <h2>Fondo y movimiento</h2>
    {#if cambiados.movimiento}
      <button class="chico" onclick={() => pedir(accion("restablecer"), { grupo: "movimiento" })}>Volver al original</button>
    {/if}
  </div>
  <Ajuste tipo="opciones" clave="background" accion={accion("ajuste")} {ajustes} nombre="Fondo de cada mensaje" opciones={d.fondos} />
  {#if ajustes.background === "box"}
    <Ajuste tipo="numero" clave="box_opacity" accion={accion("ajuste")} {ajustes} nombre="Opacidad del recuadro" min={0} max={100} unidad="%" />
  {/if}
  <Ajuste tipo="opciones" clave="enter" accion={accion("ajuste")} {ajustes} nombre="Entrada" opciones={d.entradas} />
  <Ajuste tipo="opciones" clave="direction" accion={accion("ajuste")} {ajustes} nombre="Dirección" opciones={d.direcciones} />
  <p class="nota">Si los mensajes llegan muy seguidos, entran sin animación: así el chat rápido gasta menos.</p>

  <div class="grupo-titulo">
    <h2>Alertas en el chat</h2>
    {#if cambiados.alertas}
      <button class="chico" onclick={() => pedir(accion("restablecer"), { grupo: "alertas" })}>Volver al original</button>
    {/if}
  </div>
  <Ajuste tipo="si" clave="alerts" accion={accion("ajuste")} {ajustes} nombre="Mostrar follows, subs y regalos dentro del chat" />
  {#if ajustes.alerts}
    <Ajuste tipo="numero" clave="alert_seconds" accion={accion("ajuste")} {ajustes} nombre="Tiempo en pantalla" min={3} max={60} unidad="segundos" />
  {/if}
</section>

<style>
  .grupo-titulo { display: flex; justify-content: space-between; align-items: baseline; gap: 12px; }
  .parte-item { display: flex; justify-content: space-between; align-items: center; gap: 12px; padding: 6px 0; border-bottom: 1px solid var(--linea); }
</style>

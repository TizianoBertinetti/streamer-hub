<script>
  /** El modelo de IA con lo que cuesta cada uno, del más barato al más caro. Se puede escribir otro. */
  import { pantalla, pedir } from "../estado.svelte.js";
  import Campo from "../kit/Campo.svelte";
  import { dolares } from "../kit/dolares.js";

  let { servicio, clave } = $props();

  const d = $derived(pantalla.datos);
  const m = $derived(d.modelos_ia[servicio]);
  const actual = $derived(m.opciones.find((o) => o.id === m.elegido));
  let otro = $state(false);

  const guardar = (valor) => pedir("ajuste", { clave, valor });
  async function elegir(e) {
    otro = e.target.value === "";
    if (!otro) await guardar(e.target.value);
  }
  async function escribir(e) {
    await guardar(e.target.value.trim());
    otro = false;
  }
</script>

<Campo nombre="Modelo">
  <select value={otro || !actual ? "" : m.elegido} onchange={elegir}>
    {#each m.opciones as o (o.id)}<option value={o.id}>{o.id}: {dolares(o.entrada)} / {dolares(o.salida)}{o.gratis ? ", con uso gratis" : ""}</option>{/each}
    <option value="">Otro…</option>
  </select>
  {#if otro || !actual}<input class="otro" value={actual ? "" : m.elegido} placeholder="Nombre exacto del modelo" onchange={escribir} />{/if}
  <small>
    Precio por millón de tokens: lo que se le manda / lo que contesta.
    {#if actual && !otro}Mil respuestas cortas de un personaje salen alrededor de {dolares(actual.mil)}{actual.gratis ? ", o nada mientras no pases el tope diario gratis de Google" : ""}.{:else}De este modelo no tenemos el precio.{/if}
    Precios mirados el {d.modelos_ia.fecha}: pueden cambiar.
  </small>
</Campo>

<style>
  .otro { margin-top: 6px; }
  small { display: block; margin-top: 4px; }
</style>

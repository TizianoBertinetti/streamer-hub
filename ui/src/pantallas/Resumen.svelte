<script>
  import { pantalla, pedir } from "../estado.svelte.js";
  import Borrar from "../kit/Borrar.svelte";

  const MAX_BARRAS = 90;

  const d = $derived(pantalla.datos);

  function fmtDuracion(segundos) {
    const minutos = Math.floor(Math.max(0, segundos ?? 0) / 60);
    if (minutos >= 60) {
      return `${Math.floor(minutos / 60)} h ${String(minutos % 60).padStart(2, "0")} min`;
    }
    return `${minutos} min`;
  }

  const barras = $derived.by(() => {
    const serie = d.serie ?? [];
    if (!serie.length) return [];
    const grupo = Math.max(1, Math.ceil(serie.length / MAX_BARRAS));
    const agrupadas = [];
    for (let i = 0; i < serie.length; i += grupo) {
      let suma = 0;
      for (let j = i; j < Math.min(i + grupo, serie.length); j++) suma += serie[j];
      agrupadas.push(suma);
    }
    const max = Math.max(1, ...agrupadas);
    return agrupadas.map((n) => ({ n, pct: Math.max(2, Math.round((n / max) * 100)) }));
  });
</script>

<div class="dos">
  <section>
    <h2>Este stream</h2>
    <p class="cifra">{d.mensajes} mensajes <span>de {d.personas} personas</span></p>
    <p class="nota">Desde las {d.inicio}, {fmtDuracion(d.duracion)}</p>

    {#if d.plataformas?.length}
      <p class="nota">{d.plataformas.map((p) => `${p.nombre} ${p.mensajes}`).join(", ")}</p>
    {/if}
    {#if d.pico}
      <p class="nota">Pico: {d.pico.mensajes} mensajes en el minuto {d.pico.minuto}</p>
    {/if}

    <h3>Mensajes por minuto</h3>
    <div class="grafico" aria-label="Mensajes por minuto">
      {#each barras as b, i (i)}
        <span class:activo={b.n > 0} style={`height:${b.pct}%`} title={`${b.n} mensajes`}></span>
      {/each}
    </div>

    <div class="fila">
      <button class="principal" onclick={() => pedir("copiar", {}, "Copiado")}>Copiar resumen</button>
      <button onclick={() => pedir("guardar")}>Guardar…</button>
      <Borrar nombre="Empezar de cero" seguro="Sí, borrar lo contado" borrar={() => pedir("reiniciar", {}, "Resumen nuevo desde ahora")} />
    </div>

    {#if d.aviso_guardado}
      <p class={d.aviso_guardado.ok ? "muestra" : "alerta"}>{d.aviso_guardado.texto}</p>
    {/if}

    <p class="nota">Cuenta desde que abriste la app (o desde «Empezar de cero»). Al cerrarla se pierde: guardalo antes si lo querés conservar.</p>

    <h2>Eventos</h2>
    {#if d.eventos?.length}
      <ul class="filas">
        {#each d.eventos as ev (ev.nombre)}
          <li>
            <b>{ev.nombre}</b>
            <span>{ev.veces}{#if ev.monto} (total {ev.monto}){/if}</span>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="vacio">Todavía no hubo follows, subs, regalos ni raids.</p>
    {/if}

    {#if d.destacados?.length}
      <ul class="destacados">
        {#each d.destacados as h, i (i)}
          <li><small>{h.hora}</small> {h.texto}</li>
        {/each}
      </ul>
    {/if}
  </section>

  <section>
    <h2>Los que más escribieron</h2>
    {#if d.top?.length}
      <ol class="filas">
        {#each d.top as persona, i (persona.nombre + persona.plataforma)}
          <li><b>{i + 1}.</b> {persona.nombre} <small>({persona.plataforma})</small> <span>{persona.mensajes}</span></li>
        {/each}
      </ol>
    {:else}
      <p class="vacio">Todavía no escribió nadie.</p>
    {/if}
  </section>
</div>

<style>
  .cifra { font-size: 1.5rem; font-weight: 700; margin: 0 0 4px; }
  .cifra span { font-size: 1rem; font-weight: 400; color: var(--suave); }
  .grafico { display: flex; align-items: flex-end; gap: 1px; height: 70px; padding: 2px; margin: 6px 0 14px; background: var(--bloque); border: 1px solid var(--linea); border-radius: 6px; }
  .grafico span { flex: 1; min-width: 1px; background: var(--linea); border-radius: 1px 1px 0 0; }
  .grafico span.activo { background: var(--vivo); }
  .filas { list-style: none; padding: 0; margin: 8px 0; }
  .filas li { display: flex; gap: 8px; align-items: baseline; padding: 5px 0; border-bottom: 1px solid var(--linea); }
  .filas span { margin-left: auto; color: var(--suave); }
  .destacados { list-style: none; padding: 0; margin: 10px 0 0; color: var(--suave); font-size: 0.9rem; }
  .destacados li { padding: 3px 0; }
</style>

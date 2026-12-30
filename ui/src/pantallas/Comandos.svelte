<script>
  import { pantalla, pedir } from "../estado.svelte.js";
  import Ajuste from "../kit/Ajuste.svelte";
  import Borrar from "../kit/Borrar.svelte";
  import Campo from "../kit/Campo.svelte";
  import Llave from "../kit/Llave.svelte";
  import Variables from "../kit/Variables.svelte";
  import Pestanas from "../kit/Pestanas.svelte";
  import Registro from "../kit/Registro.svelte";

  const QUIEN = [["all", "Todos"], ["subs", "Subs, VIPs y mods"], ["mods", "Solo mods"]];
  const d = $derived(pantalla.datos);
  let pestana = $state("comandos");
  let editando = $state(null);
  let muestra = $state("");
  let filtro = $state("");
  let respuesta = $state();
  /** Lo escrito y sin guardar de cada uno: cambiar de comando no lo pierde. */
  const borradores = $state({});
  const lugar = (id) => `${pestana} ${id ?? "nuevo"}`;
  const guardado = (id) => (pestana === "comandos" ? d.comandos : d.automaticos).find((x) => x.id === id);
  function pendiente(id) {
    const b = borradores[lugar(id)];
    const g = guardado(id);
    return Boolean(b && g && Object.keys(b).some((k) => b[k] !== g[k]));
  }
  const filtrados = $derived(d.comandos.filter((c) => `${c.name} ${c.aliases ?? ""} ${c.reply}`.toLowerCase().includes(filtro.trim().toLowerCase())));

  function editar(item, nuevo) {
    muestra = "";
    if (!pendiente(item?.id) && item) delete borradores[lugar(item.id)];
    editando = borradores[lugar(item?.id)] ??= { ...(item ?? nuevo) };
  }
  function descartar() {
    delete borradores[lugar(editando.id)];
    editando = null;
  }
  const comando = (c) => editar(c, { name: "", aliases: "", reply: "", cooldown: 10, user_cooldown: 0, who: "all", enabled: true });
  const automatico = (t) => editar(t, { text: "", every: 15, enabled: true });

  async function guardar(accion) {
    const antes = lugar(editando.id);
    const id = await pedir(accion, editando, "Guardado");
    if (id) {
      delete borradores[antes];
      editando = borradores[lugar(id)] = { ...editando, id };
    }
  }
  async function borrar(accion) {
    if ((await pedir(accion, { id: editando.id }, "Borrado")) !== undefined) descartar();
  }
  async function probar() {
    muestra = (await pedir("probar", editando)) ?? "";
  }
</script>

<Pestanas opciones={[["comandos", "Comandos"], ["automaticos", "Mensajes automáticos"], ["ajustes", "Cómo contesta"]]} bind:elegida={pestana} cambiar={() => (editando = null)} />

{#if pestana === "ajustes"}
  <section class="angosta">
    <Ajuste tipo="si" clave="enabled" nombre="Comandos activados" />
    <Ajuste clave="list_command" nombre="Lista de comandos" ejemplo="!comandos" ayuda="Muestra en el chat todos los que hay." />
    <Ajuste tipo="si" clave="all_platforms" nombre="Contestar también a Twitch, TikTok y YouTube" ayuda="Esas respuestas salen en el chat de Kick: la app solo puede escribir ahí." />
    <Ajuste tipo="numero" clave="timer_messages" nombre="Chat mínimo" min={0} max={500} unidad="mensajes entre dos automáticos" ayuda="Si el chat está quieto no salen, así la cuenta no habla sola." />
    <p class="nota">Los mods y el streamer no esperan. Para que contesten con otro nombre, conectá en Chat una cuenta aparte de Kick y hacela moderadora de tu canal.</p>
  </section>
{:else}
  {#if !d.cuenta.lista}<p class="alerta">{d.cuenta.texto}</p>{/if}
  <div class="dos">
    <section>
      {#if pestana === "comandos"}
        {#if d.comandos.length > 6}<input bind:value={filtro} placeholder="Buscar un comando" aria-label="Buscar un comando" />{/if}
        <ul class="lista">
          {#each filtrados as c (c.id)}
            <li class="con-llave">
              <input type="checkbox" checked={c.enabled} title={c.enabled ? "Apagar" : "Prender"} aria-label="{c.name} activo" onchange={() => pedir("alternar", { id: c.id })} />
              <button aria-pressed={editando?.id === c.id} class:apagado={!c.enabled} onclick={() => comando(c)}>
                <b title={c.aliases ? `También con ${c.aliases}` : undefined}>{c.name}</b>
                <span>{c.reply}</span>
                <small>{pendiente(c.id) ? "Sin guardar" : !c.enabled ? "Apagado" : c.who === "mods" ? "Solo mods" : c.who === "subs" ? "Subs y mods" : d.ajustes.counts?.[c.id] ? `${d.ajustes.counts[c.id]} usos` : ""}</small>
              </button>
            </li>
          {:else}
            <li class="vacio">{filtro ? "Ningún comando coincide." : "Todavía no hay comandos. Creá el primero, por ejemplo !redes."}</li>
          {/each}
        </ul>
        <button class="principal" onclick={() => comando()}>Nuevo comando</button>
        <h2>Actividad</h2>
        <Registro lineas={d.registro} vacio="Acá aparece cada comando que se use en el chat." limpiar={() => pedir("limpiar")} />
      {:else}
        <ul class="lista">
          {#each d.automaticos as t (t.id)}
            <li class="con-llave">
              <input type="checkbox" checked={t.enabled} title={t.enabled ? "Apagar" : "Prender"} aria-label="Cada {t.every} minutos, activo" onchange={() => pedir("alternar_automatico", { id: t.id })} />
              <button aria-pressed={editando?.id === t.id} class:apagado={!t.enabled} onclick={() => automatico(t)}>
                <b>Cada {t.every} min</b>
                <span>{t.text}</span>
                <small>{pendiente(t.id) ? "Sin guardar" : t.enabled ? "" : "Apagado"}</small>
              </button>
            </li>
          {:else}
            <li class="vacio">Todavía no hay mensajes automáticos. Sirven para recordar tus redes cada tanto.</li>
          {/each}
        </ul>
        <button class="principal" onclick={() => automatico()}>Nuevo mensaje</button>
      {/if}
    </section>

    {#if editando && pestana === "comandos"}
      <form class="ficha" onsubmit={(e) => { e.preventDefault(); guardar("guardar"); }}>
        <h2>{editando.id ? "Editar comando" : "Nuevo comando"}</h2>
        <Campo nombre="Comando"><input bind:value={editando.name} placeholder="!redes" /></Campo>
        <Campo nombre="También con"><input bind:value={editando.aliases} placeholder="!ig, !instagram" /></Campo>
        <Campo nombre="Respuesta" apilado><textarea rows="3" bind:this={respuesta} bind:value={editando.reply} placeholder={"@{usuario} me encontrás en instagram.com/tucanal"}></textarea></Campo>
        <Variables lista={d.variables} campo={respuesta} />
        <Campo nombre="Quién lo usa"><select bind:value={editando.who}>{#each QUIEN as [k, n] (k)}<option value={k}>{n}</option>{/each}</select></Campo>
        <Campo nombre="Espera entre usos"><input type="number" min="0" bind:value={editando.cooldown} /> segundos (0 = sin espera)</Campo>
        <Campo nombre="Espera por persona"><input type="number" min="0" bind:value={editando.user_cooldown} /> segundos (0 = sin espera)</Campo>
        <Llave nombre="Activo" puesta={editando.enabled} cambiar={(v) => (editando.enabled = v)} />
        {#if muestra}<p class="muestra">{muestra}</p>{/if}
        <footer>
          <button class="principal">Guardar</button>
          <button type="button" onclick={probar}>Ver cómo sale</button>
          <button type="button" onclick={descartar}>Descartar</button>
          {#if editando.id}<Borrar borrar={() => borrar("borrar")} />{/if}
        </footer>
      </form>
    {:else if editando}
      <form class="ficha" onsubmit={(e) => { e.preventDefault(); guardar("guardar_automatico"); }}>
        <h2>{editando.id ? "Editar mensaje" : "Nuevo mensaje"}</h2>
        <Campo nombre="Mensaje" apilado><textarea rows="3" bind:value={editando.text} placeholder="Seguime en instagram.com/tucanal"></textarea></Campo>
        <Campo nombre="Sale cada"><input type="number" min="1" bind:value={editando.every} /> minutos</Campo>
        <Llave nombre="Activo" puesta={editando.enabled} cambiar={(v) => (editando.enabled = v)} />
        <footer>
          <button class="principal">Guardar</button>
          <button type="button" onclick={descartar}>Descartar</button>
          {#if editando.id}<Borrar borrar={() => borrar("borrar_automatico")} />{/if}
        </footer>
      </form>
    {/if}
  </div>
{/if}

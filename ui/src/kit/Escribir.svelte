<script>
  /** Mandar un mensaje al chat de Kick. */
  import { invoke } from "@tauri-apps/api/core";
  import { avisar } from "../estado.svelte.js";
  let { maximo = 500, enviando = false } = $props();
  let texto = $state("");

  async function enviar(e) {
    e.preventDefault();
    if (!texto.trim() || enviando) return;
    try {
      await invoke("pedir", { clave: "chat", accion: "enviar", datos: { texto } });
      texto = "";
    } catch (err) {
      avisar(String(err), true);
    }
  }
</script>

<form class="fila" onsubmit={enviar}>
  <input bind:value={texto} placeholder="Escribir en el chat de Kick" aria-label="Mensaje para el chat de Kick" />
  <button class="principal" disabled={enviando || !texto.trim()}>{enviando ? "Enviando…" : "Enviar"}</button>
</form>
{#if texto.length > maximo}<small>Kick corta los mensajes a {maximo} caracteres.</small>{/if}

<style>form { display: flex; flex-wrap: nowrap; }</style>

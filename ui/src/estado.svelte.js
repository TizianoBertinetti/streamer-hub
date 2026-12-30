import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

const MAX_CHAT = 200;

/** Lo general: servidor, plataformas, avisos y el estado de cada herramienta. */
export const app = $state({ listo: false, servidor: null, plataformas: {}, herramientas: {}, links: {}, nombres: {} });
export const chat = $state({ lineas: [], recibidos: 0 });
/** La pantalla abierta: qué herramienta es y sus datos, tal como los manda el motor. */
export const pantalla = $state({ clave: "inicio", datos: null });
export const aviso = $state({ texto: "", mal: false });

/** Cómo se ve la app: queda guardado en esta PC. */
export const tema = $state({ claro: false, tamano: "1", ...JSON.parse(localStorage.tema ?? "{}") });

let reloj;
export function avisar(texto, mal = false) {
  if (!texto) return;
  aviso.texto = texto;
  aviso.mal = mal;
  clearTimeout(reloj);
  reloj = setTimeout(() => (aviso.texto = ""), mal ? 7000 : 2500);
}

export async function abrir(clave) {
  const datos = await invoke("abrir", { clave });
  pantalla.clave = clave;
  pantalla.datos = datos;
}

/**
 * Le pide algo a la herramienta abierta. Si falla, muestra el motivo y devuelve undefined.
 * `hecho` es el aviso cuando sale bien.
 */
export async function pedir(accion, datos = {}, hecho = "") {
  try {
    const salida = await invoke("pedir", { clave: pantalla.clave, accion, datos });
    if (hecho) avisar(hecho);
    return salida ?? null;
  } catch (e) {
    avisar(String(e), true);
  }
}

function sumarChat(lineas, recibidos) {
  chat.lineas = [...chat.lineas, ...lineas].slice(-MAX_CHAT);
  chat.recibidos = recibidos;
}

export async function conectar() {
  await listen("chat", ({ payload }) => sumarChat(payload.lineas, payload.recibidos));
  await listen("general", ({ payload }) => Object.assign(app, payload));
  // Solo llegan las partes que cambiaron
  await listen("pantalla", ({ payload }) => {
    if (payload.clave === pantalla.clave && pantalla.datos) Object.assign(pantalla.datos, payload.datos);
  });
  const todo = await invoke("empezar");
  Object.assign(app, todo.general, { listo: true });
  chat.lineas = todo.chat.lineas;
  chat.recibidos = todo.chat.recibidos;
  if (location.hash !== "#flotante") await abrir("inicio");
}

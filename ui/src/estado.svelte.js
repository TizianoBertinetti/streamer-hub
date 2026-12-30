import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

const MAX_CHAT = 200;

/** Lo general: servidor, plataformas, avisos y el estado de cada herramienta. */
export const app = $state({ listo: false, servidor: null, plataformas: {}, herramientas: {}, links: {}, nombres: {} });
export const chat = $state({ lineas: [], recibidos: 0 });
/** La pantalla abierta: qué herramienta es y sus datos, tal como los manda el motor. */
export const pantalla = $state({ clave: "inicio", datos: null, lleno: false });
/** La pestaña que quedó abierta en cada herramienta. */
export const pestanas = new Map();
/** La pestaña que hay que mostrar al llegar a una herramienta desde otra. */
export const destino = $state({ pestana: null });
export const aviso = $state({ texto: "", mal: false });

/** Cómo se ve la app: lo guarda el motor con los demás ajustes. */
export const tema = $state({ oscuro: false, tamano: 1 });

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

/** Abre una herramienta en una pestaña. */
export async function irA(clave, pestana) {
  destino.pestana = pestana;
  if (clave !== pantalla.clave) await abrir(clave);
}

/**
 * Le pide algo a una herramienta. Si falla, muestra el motivo y devuelve undefined.
 * `hecho` es el aviso cuando sale bien.
 */
export async function pedirA(clave, accion, datos = {}, hecho = "") {
  try {
    const salida = await invoke("pedir", { clave, accion, datos });
    if (hecho) avisar(hecho);
    return salida ?? null;
  } catch (e) {
    avisar(String(e), true);
  }
}

/** Lo mismo, a la herramienta abierta. */
export const pedir = (accion, datos, hecho) => pedirA(pantalla.clave, accion, datos, hecho);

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
  Object.assign(tema, todo.tema);
  Object.assign(app, todo.general, { listo: true });
  chat.lineas = todo.chat.lineas;
  chat.recibidos = todo.chat.recibidos;
  if (location.hash !== "#flotante") await abrir(todo.clave);
}

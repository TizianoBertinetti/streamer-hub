/**
 * Las herramientas, en el orden del índice. busca: otras palabras con las que se encuentra.
 * obs: la fuente que se agrega en OBS. muestra: tiene vista previa. probada: ya se usó en un directo real.
 */
export const GRUPOS = [
  ["En vivo", [
    { clave: "chat", numero: "01", nombre: "Chat", texto: "Los chats de Kick, TikTok, Twitch y YouTube en uno solo.", obs: "multichat", probada: true, busca: "mensajes kick twitch tiktok youtube moderar banear cuenta insignias filtros canales" },
    { clave: "comandos", numero: "02", nombre: "Comandos", texto: "Respuestas a !comandos y mensajes que salen solos cada tanto.", busca: "!redes discord temporizador respuestas" },
    { clave: "voces", numero: "03", nombre: "Texto a voz", texto: "Lee en voz alta el chat, los canjes y las alertas.", busca: "tts voz leer hablar" },
    { clave: "deck", numero: "04", nombre: "Control Deck", texto: "Botones para manejar OBS y la app, también con teclas globales.", busca: "obs escenas botones teclas hotkeys micrófono reglas" },
    { clave: "personajes", numero: "05", nombre: "Personajes IA", texto: "Personajes que leen el chat o te escuchan, y contestan hablando.", obs: "aichar", muestra: true, busca: "ia gemini openai avatar live2d" },
  ]],
  ["En pantalla", [
    { clave: "lienzo", numero: "06", nombre: "Lienzo", texto: "Todos los overlays, textos e imágenes en una sola fuente de OBS.", obs: "canvas", busca: "canvas overlay textos imágenes una sola fuente" },
    { clave: "alertas", numero: "07", nombre: "Alertas", texto: "Lo que aparece en OBS con cada follow, sub, regalo, bits, donación o raid.", obs: "alerts", muestra: true, busca: "follow sub raid bits donaciones sonido streamlabs streamelements" },
    { clave: "video", numero: "08", nombre: "VideoShare", texto: "Videos de YouTube y TikTok que pide el chat.", obs: "videoshare", busca: "videos pedidos youtube tiktok" },
    { clave: "emotes", numero: "09", nombre: "Emotes", texto: "Emotes de 7TV en el chat, combos y lluvia de emotes.", obs: "emotes", muestra: true, busca: "7tv combos lluvia" },
    { clave: "sonando", numero: "10", nombre: "Ahora suena", texto: "La canción de Spotify, YouTube u otro reproductor de Windows.", obs: "nowplaying", muestra: true, busca: "spotify música canción" },
    { clave: "comunidad", numero: "11", nombre: "Votaciones y metas", texto: "Encuestas, predicciones, metas y el ranking del chat.", obs: "community", busca: "encuesta predicción metas ranking" },
    { clave: "extensible", numero: "12", nombre: "Extensible", texto: "Un contador que se alarga con cada follow, sub, raid o canje.", obs: "subathon", muestra: true, busca: "subathon contador tiempo" },
    { clave: "temas", numero: "13", nombre: "Temas", texto: "Los colores y la letra de todo lo que sale en OBS.", muestra: true, busca: "colores letra css overlays" },
  ]],
  ["El chat juega", [
    { clave: "chaos", numero: "14", nombre: "Chaos Mod", texto: "El chat vota efectos en GTA San Andreas y Red Dead Redemption 2.", obs: "chaos", probada: true, busca: "gta rdr2 red dead efectos votar" },
    { clave: "kickplays", numero: "15", nombre: "Kick Plays", texto: "El chat juega: cada comando aprieta teclas en el juego.", obs: "kickplays", probada: true, busca: "juego teclas anarquía democracia" },
    { clave: "puntos", numero: "16", nombre: "Puntos del chat", texto: "Los puntos de tu canal, el casino y los sorteos.", obs: "casino", busca: "casino sorteo giveaway ruleta" },
  ]],
  ["Después del directo", [
    { clave: "clipper", numero: "17", nombre: "Clipper", texto: "Los mejores momentos de directos y VODs, listos para TikTok, Shorts o Reels.", probada: true, busca: "clips vod tiktok shorts reels editor replay" },
    { clave: "resumen", numero: "18", nombre: "Resumen", texto: "Mensajes, eventos y quiénes más escribieron.", busca: "estadísticas mensajes top" },
  ]],
];

const TODAS = new Map(GRUPOS.flatMap(([, lista]) => lista.map((h) => [h.clave, h])));
TODAS.set("inicio", { clave: "inicio", numero: "00", nombre: "Directo", texto: "El chat, tus botones y lo que está pasando.", probada: true, busca: "inicio eventos" });
TODAS.set("ajustes", { clave: "ajustes", numero: "19", nombre: "Ajustes", busca: "perfil puertos copia seguridad tema oscuro claro windows versión", texto: "Tu perfil, el arranque, los puertos y las copias de seguridad.", probada: true });

export const herramienta = (clave) => TODAS.get(clave);
const sinTildes = (t) => t.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
/** Las que tienen todas las palabras escritas; primero, las que la llevan en el nombre. */
export function buscar(texto) {
  const palabras = sinTildes(texto).split(/\s+/).filter(Boolean);
  const hallada = [...TODAS.values()].filter((h) => palabras.every((p) => sinTildes(`${h.nombre} ${h.texto} ${h.busca}`).includes(p)));
  const enNombre = (h) => palabras.some((p) => sinTildes(h.nombre).includes(p));
  return hallada.sort((a, b) => enNombre(b) - enNombre(a));
}
export const PLATAFORMAS = [["kick", "Kick"], ["tiktok", "TikTok"], ["twitch", "Twitch"], ["youtube", "YouTube"]];

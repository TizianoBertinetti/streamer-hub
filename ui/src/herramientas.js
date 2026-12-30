/**
 * Las herramientas, agrupadas por cuándo se usan.
 * obs: la fuente que se agrega en OBS. muestra: tiene vista previa. probada: ya se usó en un directo real.
 */
export const GRUPOS = [
  ["En vivo", [
    { clave: "chat", nombre: "Chat", texto: "Los chats de Kick, TikTok, Twitch y YouTube en uno solo.", obs: "multichat", probada: true },
    { clave: "deck", nombre: "Control Deck", texto: "Botones para manejar OBS y la app, también con teclas globales." },
    { clave: "comunidad", nombre: "Votaciones y metas", texto: "Encuestas, predicciones, metas y el ranking del chat.", obs: "community" },
    { clave: "puntos", nombre: "Puntos y sorteos", texto: "Los puntos de tu canal, el casino y los sorteos.", obs: "casino" },
    { clave: "video", nombre: "VideoShare", texto: "Videos de YouTube y TikTok que pide el chat.", obs: "videoshare" },
    { clave: "extensible", nombre: "Extensible", texto: "Un contador que se alarga con cada follow, sub, raid o canje.", obs: "subathon", muestra: true },
    { clave: "chaos", nombre: "Chaos Mod", texto: "El chat vota efectos en GTA San Andreas y Red Dead Redemption 2.", obs: "chaos", probada: true },
    { clave: "kickplays", nombre: "Kick Plays", texto: "El chat juega: cada comando aprieta teclas en el juego.", obs: "kickplays", probada: true },
  ]],
  ["Antes del directo", [
    { clave: "alertas", nombre: "Alertas", texto: "Lo que aparece en OBS con cada follow, sub, regalo, bits, donación o raid.", obs: "alerts", muestra: true },
    { clave: "lienzo", nombre: "Lienzo", texto: "Chat, alertas, textos e imágenes en una sola fuente de OBS.", obs: "canvas" },
    { clave: "voces", nombre: "Texto a voz", texto: "Lee en voz alta el chat, los canjes y las alertas." },
    { clave: "personajes", nombre: "Personajes IA", texto: "Personajes que leen el chat o te escuchan, y contestan hablando.", obs: "aichar", muestra: true },
    { clave: "comandos", nombre: "Comandos", texto: "Respuestas a !comandos y mensajes que salen solos cada tanto." },
    { clave: "emotes", nombre: "Emotes", texto: "Emotes de 7TV en el chat, combos y lluvia de emotes.", obs: "emotes", muestra: true },
    { clave: "sonando", nombre: "Ahora suena", texto: "La canción de Spotify, YouTube u otro reproductor de Windows.", obs: "nowplaying", muestra: true },
    { clave: "temas", nombre: "Temas", texto: "Los colores y la letra de todo lo que sale en OBS.", muestra: true },
  ]],
  ["Después", [
    { clave: "clipper", nombre: "Clipper", texto: "Los mejores momentos de directos y VODs, listos para TikTok, Shorts o Reels.", probada: true },
    { clave: "resumen", nombre: "Resumen", texto: "Mensajes, eventos y quiénes más escribieron." },
  ]],
];

const TODAS = new Map(GRUPOS.flatMap(([, lista]) => lista.map((h) => [h.clave, h])));
TODAS.set("inicio", { clave: "inicio", nombre: "Directo", probada: true });
TODAS.set("ajustes", { clave: "ajustes", nombre: "Ajustes", texto: "Tu perfil, el arranque, los puertos y las copias de seguridad.", probada: true });

export const herramienta = (clave) => TODAS.get(clave);
export const PLATAFORMAS = [["kick", "Kick"], ["tiktok", "TikTok"], ["twitch", "Twitch"], ["youtube", "YouTube"]];

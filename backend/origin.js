// Quién puede hablar con el servidor local (C-01 de la auditoría).
// El servidor escucha solo en 127.0.0.1, pero eso no alcanza: cualquier página abierta en el
// navegador del streamer puede conectarse a ws://127.0.0.1:<puerto> y mandar alertas falsas o
// poner un video al aire. Los navegadores siempre mandan el Origin de la página, así que se
// aceptan solo las páginas servidas por este mismo servidor (los overlays de OBS y el panel) y
// los clientes sin Origin (la app de escritorio en Python).
// "null" no se acepta: lo manda también un iframe con sandbox de cualquier sitio.

function isAllowedOrigin(origin, ports) {
    if (!origin) return true;
    let url;
    try {
        url = new URL(origin);
    } catch (e) {
        return false;
    }
    if (url.protocol !== 'http:') return false;
    if (url.hostname !== '127.0.0.1' && url.hostname !== 'localhost') return false;
    return ports.includes(Number(url.port));
}

module.exports = { isAllowedOrigin };

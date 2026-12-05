# Librerías del editor del lienzo

Van copiadas acá (y no desde un CDN) porque el lienzo corre en `127.0.0.1:3011`, un origen al que el servidor le da
permisos. Solo la carga el editor (`?edit=1`); la página que ve OBS no.

| Archivo | Paquete | Versión | Licencia | SHA-256 |
|---|---|---|---|---|
| `moveable.min.js` | `moveable` (`dist/moveable.min.js`) | 0.53.0 | MIT (`LICENSE-moveable.txt`) | `6c6c78751303afd6212398c148dd767d83f1d6bc1858569c140a8f0dafe22f41` |

Para actualizarla: bajar el paquete de npm, verificar su `integrity`, copiar el mismo archivo de `dist/` y
actualizar esta tabla.

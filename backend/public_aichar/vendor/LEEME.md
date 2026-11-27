# Librerías del overlay de Personajes IA

Van copiadas acá (y no desde un CDN) porque el overlay corre en `127.0.0.1:3010`, un origen al que el
servidor le da permisos: un CDN comprometido podría mandar alertas, videos y voces al aire.

| Archivo | Paquete | Versión | Licencia | SHA-256 |
|---|---|---|---|---|
| `pixi.min.js` | `pixi.js` (`dist/browser/pixi.min.js`) | 6.5.10 | MIT (`LICENSE-pixi.txt`) | `403f2f2ee8145fa17f60c5c89403056efe2680e5096ec2762036486914ed19c5` |
| `pixi-live2d-display-cubism4.min.js` | `pixi-live2d-display` (`dist/cubism4.min.js`) | 0.4.0 | MIT (`LICENSE-pixi-live2d-display.txt`) | `af1267e6d52759b245766c578d905bfa025b532d5c3cc727c370957c4409e21b` |

Para actualizarlas: bajar el paquete de npm, copiar el mismo archivo de `dist/`, actualizar esta tabla y
`tests/test_aichar_vendor.py`.

## Cubism Core (`live2dcubismcore.min.js`)

El motor de Live2D tiene licencia propietaria (Live2D Proprietary Software License): **no va en el repo
ni en el instalador**. Lo baja la app a pedido (Personajes IA → Personajes → Live2D → «Bajar el motor de
Live2D») desde `cubism.live2d.com` y queda acá, ignorado por git. Antes de publicar la app con soporte de
Live2D, revisar si hace falta un acuerdo con Live2D por cargar modelos de terceros.

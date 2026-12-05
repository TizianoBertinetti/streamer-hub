# 002 · Lienzo: chat, alertas, textos e imágenes en una sola fuente de OBS

- **Estado:** implementada (04/12/2026)
- **Fecha:** 04/12/2026
- **Depende de:** [001 · Chat nuevo](001-chat-nuevo.md). Las etapas 3 (otros overlays en el lienzo) y 4 (temas,
  plantillas y varias escenas) se apoyan en esta, pero van en especificaciones propias.

## Problema

- Para armar la pantalla del stream hay que agregar una fuente de navegador por overlay y acomodarlas en OBS una por
  una. Un texto fijo o un logo van en otras fuentes más.
- El chat y las alertas ocupan su fuente entera: para ubicarlos hay que mover y recortar cada fuente en OBS.
- No hay forma de ver cómo queda todo junto sin abrir OBS.

## Objetivo

Una sola fuente de OBS con todo adentro, armada en la app arrastrando elementos sobre una pantalla de 1920×1080 y
viendo el resultado real mientras se edita.

Se aprueba si:

1. Se pueden agregar, mover, agrandar, ordenar y borrar chat, alertas, textos e imágenes, con deshacer.
2. Cada cambio llega a OBS al instante, sin recargar la fuente.
3. Con la misma carga, el lienzo con chat y alertas no gasta más CPU ni más memoria que las dos fuentes separadas.
4. Las fuentes sueltas de chat y alertas siguen andando igual, con el mismo link.

## Qué se puede poner

| Elemento | Cuántos | Qué se ajusta en el lienzo | El resto se ajusta en |
|---|---|---|---|
| Chat | 0 o 1 | Posición y tamaño | Chat → Apariencia (sin cambios) |
| Alertas | 0 o 1 | Posición y tamaño | Alertas (sin cambios) |
| Texto | hasta 20 | Texto (300 letras como máximo), letra, tamaño, color, contorno, alineación | — |
| Imagen | hasta 20 | Archivo (PNG, JPG, GIF o WebP, hasta 10 MB), opacidad, ajuste (entera o recortada) | — |

Todos tienen además: capa (adelante/atrás), ocultar y bloquear. Las letras y los contornos del texto son los mismos
del chat. El chat y las alertas no se duplican: son uno de cada uno, como en OBS hoy.

Un lienzo nuevo arranca vacío. Hay un botón para empezar con el chat abajo a la izquierda y las alertas arriba al
centro.

## Pantalla nueva: Lienzo

- Una herramienta más en Inicio, con su link para OBS (1920×1080) y el botón de copiarlo, como las demás.
- Casi toda la pantalla es el editor: la escena achicada para entrar, con una barra para agregar elementos y un
  panel con las propiedades del elemento elegido.
- **Mover y agrandar:** con el mouse, con guías que se pegan a los bordes y al centro de la escena y de los otros
  elementos. Con las flechas se mueve de a 1 px, con Shift de a 10.
- **Teclas:** Supr borra, Ctrl+D duplica (texto e imagen), Ctrl+Z y Ctrl+Y deshacen y rehacen (hasta 50 pasos).
- **Lo que se ve es lo real:** el chat y las alertas del editor muestran mensajes y alertas de ejemplo con el mismo
  código que OBS, para poder ubicarlos aunque no haya stream.
- La fuente de OBS escala la escena si se le pone otro tamaño (por ejemplo 1280×720), sin deformarla.

## Cómo se arma

| Dónde | Qué |
|---|---|
| `crates/hub/src/canvas.rs` (nuevo) | El formato de la escena, sus límites y `normalize`, como `chat_look`. Todo lo que llega se recorta o se descarta |
| Ajustes de la app → sección `canvas` | Dónde se guarda la escena |
| Evento `canvas` | Lleva la escena al lienzo al conectarse y cada vez que cambia (`set_overlay_state`) |
| `backend/tools.json` | Herramienta `canvas`, puerto 3011, carpeta `public_canvas` |
| `backend/public_canvas/` (nuevo) | La página del lienzo para OBS y, con `?edit=1`, el editor |
| `backend/public_shared/` | El chat y las alertas pasan acá como piezas que se montan en un contenedor. Las páginas de chat y alertas de siempre las usan igual que el lienzo |
| `crates/app/src/canvas_page.rs` (nuevo) | La pantalla Lienzo |
| Datos de la app → `canvas/` | Las imágenes elegidas se copian acá, con un nombre propio. Al arrancar la app se borran las que la escena ya no usa (no al guardar: deshacer puede volver a traerlas) |

### Formato de la escena

```json
{
  "version": 1,
  "items": [
    { "id": "a1", "kind": "chat", "x": 40, "y": 520, "w": 520, "h": 520, "hidden": false, "locked": false, "props": {} },
    { "id": "b2", "kind": "text", "x": 760, "y": 40, "w": 400, "h": 80, "props": { "text": "¡Hola!", "font": "...", "size": 48, "color": "#ffffff", "outline": "thick", "align": "center" } }
  ]
}
```

- El orden de la lista es el orden de las capas: el último queda adelante.
- Posición y tamaño en píxeles de la escena de 1920×1080. Un elemento puede salirse en parte, pero no entero.
- `normalize` descarta tipos desconocidos, el segundo chat o las segundas alertas, lo que pase de 20 textos o 20
  imágenes, ids repetidos y nombres de imagen que no sean un archivo de `canvas/`.
- El campo `version` deja cambiar el formato más adelante sin perder escenas guardadas.

### Cómo guarda el editor

El servidor local de la app **no acepta escrituras** y así sigue: cualquier página abierta en la PC podría usarlas.
El editor habla directo con la app por el canal interno de WebView2 (`with_ipc_handler` de wry):

- Solo se escucha cuando la página es el editor del puerto del lienzo. Cualquier otra página o marco se ignora.
- El mensaje lleva la escena entera; la app la pasa por `normalize`, la guarda y la reparte a OBS.
- El editor manda como mucho un cambio cada 150 ms mientras se arrastra, y el último al soltar.
- Para elegir una imagen, el editor le pide a la app que abra su diálogo de archivos. La app la copia a `canvas/` y
  devuelve el nombre. El editor nunca ve rutas de la PC.
- Abierto en un navegador común, `?edit=1` no puede guardar nada: no tiene ese canal.

Para que el canal funcione, el editor se abre sin el marco que usa la vista previa y se achica solo.

### Arrastrar: Moveable

Para mover, agrandar y las guías se usa [Moveable](https://github.com/daybrush/moveable) (MIT, 0.53), copiada en
`public_canvas/vendor/` con su licencia. Solo la carga el editor; la página de OBS no.

- **Por qué:** trae de fábrica las guías, los tiradores y el ajuste fino que tendríamos que escribir y mantener.
- **Descartada:** interact.js (MIT). Es más liviana, pero solo resuelve arrastrar y agrandar; guías y tiradores
  quedarían por nuestra cuenta.

### Reglas

- Una sola conexión con la app para todo el lienzo.
- Los textos de la escena entran con `textContent`, igual que el chat.
- Animar solo `transform` y `opacity`.
- Un elemento oculto no se dibuja ni trabaja: el chat o las alertas ocultos no se montan.
- El CSS del chat y de las alertas queda encerrado en su contenedor: varios en una página no se pisan.

## Medición

Igual que en la 001: Edge sin ventana, mismo perfil, 3 pasadas de 30 segundos, `HUB_TEST_CHAT` a 10 y 30 mensajes por
segundo, con alertas de prueba.

| Caso | Qué se abre |
|---|---|
| A | Chat y alertas como dos páginas separadas (suma de las dos) |
| B | El lienzo con chat y alertas |

Se aprueba si B gasta como mucho lo mismo que A en CPU y en memoria. Además, el chat suelto no puede gastar más que
hoy después de pasarlo a `public_shared/`. Si algo no se cumple, se frena y se revisa antes de seguir.

## Compatibilidad

- Los links de chat y alertas para OBS no cambian, y se ven igual que hoy.
- Quien no use el lienzo no nota nada: su puerto (3011) se abre como el de los demás overlays, y una escena vacía no
  dibuja nada.
- El lienzo usa el tema general de Temas. Un tema propio para el chat o las alertas solo vale en sus fuentes sueltas.
- Un CSS propio para las alertas podría dejar de funcionar si apunta a sus clases. Lo reviso al mudarlas y lo aviso.

## Tests

- Rust: `normalize` de la escena (límites, tipos desconocidos, duplicados, nombres de imagen con rutas, escena rota
  o de otra versión) y el filtro del canal interno (solo el editor del lienzo).
- Navegador: el chat y las alertas sueltos se ven igual que antes (capturas comparadas); el lienzo muestra la escena;
  mover, agrandar, capas, deshacer y borrar en el editor.
- La medición de arriba.
- A mano, lo hace el usuario: el lienzo en OBS real y arrastrar dentro de la app.

## Fuera de alcance

- Los otros overlays dentro del lienzo (etapa 3).
- Varias escenas, plantillas, temas, importar y exportar (etapa 4).
- Rotar elementos, agruparlos y elegir varios a la vez.
- Formas, videos y animaciones propias de los elementos.
- Cambiar el tamaño de la escena (queda en 1920×1080).

## Decisiones

1. **Puerto propio (3011):** el lienzo es una herramienta aparte y no mezcla su página con la del chat.
2. **Propiedades en el editor web:** la selección vive ahí. El panel usa los colores y letras de `overlay.css`.
3. **Elegir y arrastrar de una:** el primer arrastre de un elemento recién elegido lo maneja el editor (sin guías);
   desde el segundo, Moveable con sus guías.

## Resultado (04/12/2026)

Edge sin ventana, misma PC y mismo momento, 30 segundos por pasada (3 pasadas, salvo donde se indica). Esta vez la
PC tenía otros programas pesados abiertos, así que los números absolutos son más altos que en la 001: lo que cuenta
es la comparación. «Contenido» es la memoria total menos la de Edge vacío (195–200 MB, 2 % de CPU), que en OBS se
paga una sola vez.

| Carga | Chat suelto | Alertas sueltas | A: suma de las dos | B: lienzo con ambos |
|---|---|---|---|---|
| 10 mensajes/s (2 pasadas en A) | 33–35 %, contenido ~87 MB | 7–8 %, ~61 MB | ~41 %, ~148 MB | 36–40 %, ~117 MB |
| 30 mensajes/s | 61–66 %, ~117 MB | 9–10 %, ~69 MB | ~73 %, ~186 MB | 67–73 %, ~168 MB |

- B gasta como mucho lo mismo que A en CPU y menos memoria. A 30 mensajes por segundo la CPU queda casi igual.
- Medir A con las dos páginas en un solo Edge sin ventana no funcionó (abría una sola), así que A es la suma de las
  dos mediciones sueltas.
- El chat suelto después de pasarlo a `public_shared/`, contra el de `master`, a 30 mensajes/s: 44–54 % contra
  53–55 % de CPU y la misma memoria (~300 MB).
- Probado dentro de la app, con datos de prueba: arrastrar guarda la escena, la página de OBS la recibe en vivo, las
  guías se pegan a los bordes de otros elementos y una imagen elegida se copia a `canvas/` y aparece en OBS.
- **No verificado:** el lienzo en OBS real.

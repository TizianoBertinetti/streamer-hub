# 003 · Copia de seguridad con los archivos de las herramientas

- **Estado:** implementada (04/12/2026)
- **Fecha:** 04/12/2026
- **Toca:** `crates/hub/src/backup.rs` (lógica y tests) y el texto del panel en `crates/app/src/settings_page.rs`.

## Problema

- La copia guarda solo `hub_settings.json` (sin claves) y `config.json`. Los ajustes apuntan a archivos
  (`custom/sonido_follow_x.mp3`, `chars/ana/…`, imágenes del lienzo) que no viajan: al importar en otra PC las alertas
  quedan mudas, los personajes sin imagen y el lienzo con huecos.
- Las copias de la app en Python traen los sonidos de alertas y los personajes, pero hoy solo se validan y se descartan.

## Objetivo

Exportar e importar llevan también los archivos que el usuario cargó en cada herramienta, con los mismos cuidados que ya
tienen los ajustes: sin claves, sin pisar a medias y sin aceptar nada que no sea de la app.

Se aprueba si:

1. Exportar en una carpeta e importar en otra vacía deja los mismos archivos (byte a byte) en las cuatro carpetas.
2. Una copia con una ruta fuera de lista, un `..`, una ruta absoluta, un enlace o un tamaño de más se rechaza entera y no
   toca nada.
3. Si la importación falla a mitad, los ajustes y los archivos quedan como estaban.
4. Las copias viejas (formato 1 de esta app y las de Python) se siguen importando.

## Qué entra (lista blanca)

Rutas dentro del .zip = rutas relativas a la carpeta de datos (`Store::dir()`), siempre con `/`.

| Herramienta | Carpeta | Forma | Extensiones |
|---|---|---|---|
| Alertas (sonidos e imágenes propios) | `backend/public_alerts/custom/` | plana | wav, mp3, ogg, png, jpg, jpeg, gif, webp |
| Personajes IA (imágenes) | `backend/public_aichar/chars/<id>/` | un nivel | png, jpg, jpeg, gif, webp |
| Personajes IA (Live2D) | `backend/public_aichar/chars/<id>/live2d/…` | hasta 6 niveles | json, moc3, png, jpg, jpeg, webp, wav, mp3, ogg |
| Insignias propias del chat | `backend/public/custom/` (`chat_style::badge_dir`) | plana | png, jpg, jpeg, gif, webp |
| Lienzo | `canvas/` (`canvas::image_dir`) | plana, nombre válido según `canvas::is_image_name` | png, jpg, jpeg, gif, webp |

- Las rutas se arman con las funciones de cada módulo (`badge_dir`, `image_dir`, `aichar::public_dir`), no con textos
  repetidos.
- Nada de `html`, `js`, `css` ni `svg`: esas carpetas las sirve el servidor local a OBS y un archivo así podría correr
  código en el overlay.
- **Queda afuera siempre:** las claves (`SECRET_KEYS`, como hoy), `points.json`, `chat_history.json`,
  `emotes_cache.json`, los audios generados (`chars/…/speech`, carpetas `speech`), `_archive/` y cualquier otra cosa.
- Al exportar, un archivo con extensión fuera de lista, un enlace o uno que pase el límite por archivo **no se guarda** y
  se informa: «Copia guardada (N archivos). Quedaron afuera: a.html, b.mp4…» (hasta 3 nombres y «y N más»).

## Límites

| Límite | Valor | Por qué |
|---|---|---|
| Por archivo | 100 MB | Alertas usa 15 MB, insignias 2 MB, lienzo 10 MB; una textura o `.moc3` grande de Live2D entra holgada. |
| Total sin comprimir | 1 GB | Un modelo Live2D puede pesar hasta 300 MB (`MAX_MODEL_BYTES`): entran tres con margen. |
| Cantidad de archivos | 5000 | Frena un .zip con miles de entradas vacías. |
| JSON de ajustes | 32 MB | El de hoy (`MAX_JSON_BYTES`), sin cambios. |

- Al exportar, si el total pasa 1 GB, la copia falla con un mensaje claro y no deja `.zip` a medias (como hoy).
- Al importar se revisa el tamaño declarado de cada entrada **y** se cuenta lo leído de verdad (`take(límite + 1)`): un
  .zip que miente en el encabezado (bomba de compresión) se corta igual. El CRC lo verifica `zip` al leer hasta el final.

## Rutas peligrosas

Una copia se rechaza **entera** (no se importa nada) si alguna entrada:

- tiene `\`, empieza con `/`, tiene `:` (unidad o flujo alterno de NTFS), o un componente vacío, `.` o `..`;
- es un enlace simbólico dentro del .zip (`ZipFile::is_symlink`) o un directorio con contenido raro (los directorios
  vacíos se ignoran);
- tiene un componente con caracteres de control o `<>"|?*`, que termina en punto o espacio, o que es un nombre reservado
  de Windows (`CON`, `NUL`, `AUX`, `PRN`, `COM1`…, `LPT1`…, con o sin extensión);
- se repite, o choca con otra al ignorar mayúsculas (Windows las trataría como el mismo archivo);
- no está en la lista blanca de arriba (salvo `points.json` y `emotes_cache.json` de copias viejas, que se aceptan y se
  ignoran, como hoy).

Además se usa `enclosed_name()` del crate `zip` como segunda barrera.

**Enlaces en disco:**

- Al exportar se recorre con `symlink_metadata` y no se sigue ningún enlace ni junction (en Windows `is_symlink` también
  marca los junctions): se saltean y se informan.
- Al importar, antes de mover, se verifica que ninguna carpeta de destino (ni sus padres dentro de la carpeta de datos)
  sea un enlace o junction. Si lo es, se cancela sin tocar nada: así un enlace puesto ahí no redirige la escritura afuera.

## Restaurar sin pisar a medias

1. **Validar:** `read_backup` revisa manifiesto, rutas, cantidades y tamaños declarados (sin escribir nada).
2. **Extraer a temporal:** todo va a `<datos>/_import_tmp_<fecha>/` (mismo disco, para que mover sea un `rename`),
   contando bytes reales. Si algo falla, se borra la temporal y listo: no se tocó nada.
3. **Guardar lo de antes:** cada archivo que se va a reemplazar se copia a
   `_archive/antes_de_importar_<fecha>/` con su misma ruta relativa (junto a los JSON, como hoy).
4. **Mover:** cada archivo de la temporal se mueve a su lugar con `store::replace_file`. **Primero los archivos, al final
   los JSON** (`Store::restore`), para que los ajustes nunca apunten a algo que todavía no está.
5. **Si falla un movimiento:** se deshace lo ya movido (se devuelven los de `_archive`, se borran los nuevos que no
   existían antes), no se tocan los JSON y se informa el error. La temporal se borra siempre al final.

**Mezcla, no reemplazo:** los archivos de la copia se agregan o reemplazan a los del mismo nombre; los que ya estaban y
no vienen en la copia se dejan. Así importar nunca borra algo del usuario, y lo reemplazado queda en `_archive`.

## Formato y compatibilidad

- `manifest.json` pasa a `"format": 2` y su lista `files` incluye todos los archivos guardados.
- Leer: se aceptan formato 1 y 2. Una versión vieja de la app que abra una copia de formato 2 dice «La copia es de una
  versión más nueva de la app» (en vez de un confuso «archivos que no corresponden»).
- **Copias de formato 1 de esta app:** se restauran igual que hoy (solo los dos JSON).
- **Copias de la app en Python:** las mismas carpetas (`backend/public_alerts/custom/`,
  `backend/public_aichar/chars/…`) se restauran también, porque sus ajustes las nombran. Para no romper copias que antes
  se aceptaban, en ellas se mantiene la lista vieja de extensiones (`MEDIA_EXT` + `json`/`moc3`, que incluye m4a, webm y
  mp4). `points.json` y `emotes_cache.json` se siguen ignorando. La app en Python nunca se modifica.
- `BackupInfo` suma un resumen por herramienta (cuántos archivos y cuánto pesan) para el diálogo de confirmación:
  «Trae: ajustes, 12 sonidos e imágenes de alertas, 2 personajes, 3 insignias, 4 imágenes del lienzo (85 MB)».

## Cambios en la interfaz

- Texto del panel: «Guarda en un .zip tus ajustes, los usuarios de cada plataforma y los archivos que cargaste
  (sonidos, imágenes, personajes, insignias). Las claves no se guardan.»
- Diálogo de importar: suma el resumen de arriba y aclara que los archivos con el mismo nombre se reemplazan.
- `export_backup` devuelve la cantidad y la lista de lo que quedó afuera.

## Tests (en `backup.rs`)

- Exportar con archivos en las cuatro carpetas e importar en otra carpeta: mismos bytes; lo reemplazado queda en
  `_archive`; lo que no venía en la copia sigue ahí.
- Exportar saltea extensión fuera de lista, archivo de más de 100 MB (con un límite inyectable para no escribir 100 MB
  en el test), `points.json`, `chat_history.json`, `speech/` y un enlace (si el sistema deja crearlo; si no, se saltea).
- Rutas maliciosas: `..`, `/abs`, `C:x`, `\`, `a.png:flujo`, `CON.png`, `nombre.`, duplicadas por mayúsculas, enlace
  dentro del .zip, `.html` en una carpeta válida, profundidad de más.
- Límites: entrada con tamaño declarado de más, entrada que miente en el encabezado (más bytes reales que declarados),
  total de más, demasiadas entradas.
- Atomicidad: una copia cuyo último archivo está dañado deja todo como estaba y sin `_import_tmp_`.
- Compatibilidad: la copia de Python del test actual ahora restaura su `sonido.mp3`; una copia de formato 1 sin archivos
  sigue andando.
- Pruebas manuales solo con `HUB_DATA_DIR` en una carpeta vacía, nunca con `%APPDATA%\Streamer Hub`.

## Fuera de alcance

- Copias incrementales, cifrado o subir la copia a la nube.
- Limpiar archivos huérfanos (los que ya ningún ajuste usa).
- Guardar los puntos o el historial del chat.

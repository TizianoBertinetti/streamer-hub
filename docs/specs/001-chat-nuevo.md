# 001 · Chat nuevo para OBS, con su editor

- **Estado:** implementada
- **Fecha:** 04/12/2026
- **Depende de:** nada. Prepara el lienzo (etapa 2), que va en otra especificación.

## Problema

- En OBS los mensajes se borran **siempre** a los 20 segundos y las alertas a los 10. No se puede cambiar.
- Las opciones del chat están repartidas en tres lugares: Temas (colores y tamaño), Chat → Panel (filtros) y las
  insignias. Cuesta entender qué cambia qué.
- El chat no tiene vista previa.
- Con chat real fue el overlay que más CPU usó (12–14 % de un núcleo, medido en Edge).

## Objetivo

Un chat para OBS que se pueda ajustar entero desde una sola pantalla, viendo el resultado al instante, y que gaste
**la mitad de CPU** que el actual con la misma carga.

## Lo que se va a poder cambiar

Todos los valores iniciales son los de hoy: quien no toque nada ve el mismo chat que antes.

| Grupo | Opción | Valores | Inicial |
|---|---|---|---|
| Permanencia | Qué pasa con los mensajes viejos | Quedan / se desvanecen | Se desvanecen |
| | Segundos en pantalla | 5 a 600 | 20 |
| | Duración del desvanecido | 0 a 3 s | 0,5 |
| | Mensajes visibles como máximo | 5 a 100 | 100 |
| Mensaje | Partes y su orden | plataforma, insignias, nombre, texto, respuesta | ese orden |
| | Disposición | nombre y texto en un renglón / nombre arriba | un renglón |
| | Mostrar plataforma, insignias y respuesta | sí / no | sí |
| | Largo de la respuesta | 20 a 200 letras | 80 |
| Texto | Tamaño | 70 % a 200 % | 100 % |
| | Letra | las de Temas | la del tema |
| | Contorno | ninguno / fino / grueso / sombra | grueso (el de hoy) |
| | Espacio entre mensajes | 0 a 24 px | 6 |
| Fondo | Por mensaje | transparente / recuadro | transparente |
| | Opacidad del recuadro | 0 % a 100 % | 60 % |
| Movimiento | Entrada | deslizar / aparecer / ninguna | deslizar |
| | Dirección | los nuevos abajo / arriba | abajo |
| Alertas en el chat | Mostrar | sí / no | sí |
| | Segundos en pantalla | 3 a 60 | 10 |

Los filtros (ocultar comandos, usuarios y palabras), las menciones y las insignias propias **no cambian**: solo se
mudan a la pantalla nueva.

## Pantalla nueva: Chat → Apariencia

- A la izquierda, los controles por grupo, cada uno con "volver al original".
- A la derecha, la vista previa: **el mismo overlay de OBS** con mensajes de ejemplo que van llegando (uno largo,
  uno con emote, una respuesta, un canje y una alerta), sobre fondo claro u oscuro a elección.
- Cada cambio llega al instante a la vista previa y a OBS, sin recargar la fuente.
- El orden de las partes se cambia con flechas arriba/abajo. Arrastrarlas queda para el editor de la etapa 2.
- Temas deja de tener "Tamaño del chat": pasa a esta pantalla.

## Cómo se arma

| Dónde | Qué |
|---|---|
| `crates/hub/src/chat_look.rs` (nuevo) | Las opciones, sus rangos y valores iniciales. Todo lo que llega se recorta a los rangos, como hace `overlay_theme::normalize` |
| Ajustes de la app → sección `chat_look` | Dónde se guardan. Si nunca se eligió un tamaño, vale el que estaba en Temas |
| `backend/public/` | El chat se reescribe. Mismo link y mismo puerto para OBS |
| `crates/app/src/chat_look_page.rs` (nuevo) | La pantalla Apariencia |
| Evento `chat_look` | Lleva las opciones al overlay al conectarse y cada vez que cambian. No pasa por `/api/config` |

### Reglas del chat nuevo

- Todo texto de una plataforma entra con `textContent`. Nada de chat crudo en `innerHTML`.
- Animar solo `transform` y `opacity` (DESIGN.md).
- Los mensajes que llegan juntos se dibujan en un solo paso, una vez por cuadro.
- Si un mensaje llega mientras el anterior todavía se anima, entra sin animarse: las animaciones encimadas
  eran lo que más gastaba en un chat rápido.
- En el DOM quedan solo los mensajes visibles y unos pocos más.
- El contorno se elige entre opciones baratas. El de hoy lleva 5 sombras por letra.
- La vista previa usa `?preview=1`: mensajes de ejemplo y ninguna conexión con las plataformas.
- Con `prefers-reduced-motion`, solo se acorta el desplazamiento: los mensajes se siguen viendo.

## Medición

El objetivo de CPU no cuenta sin una prueba que se pueda repetir:

1. El ejemplo `serve` suma `HUB_TEST_CHAT=<mensajes por segundo>`: manda mensajes de prueba a ritmo fijo, mezclando
   largos, con emotes y respuestas.
2. Se abre el chat en Edge sin ventana, siempre con el mismo perfil, y se mide 30 segundos, 3 veces, a 10 y 30
   mensajes por segundo.
3. Se compara el chat de `master` con el nuevo en la misma PC.

Se aprueba si el nuevo usa como mucho **la mitad de CPU** que el actual y no más memoria. Si no se llega, se
frena y se revisa antes de seguir.

## Compatibilidad

- El link de OBS es el mismo. Quien no cambie nada ve el chat como hoy.
- Las clases CSS cambian: un CSS propio para el chat puede dejar de funcionar. Hoy nadie lo usa.
- El chat dentro de la app (Chat en vivo) no cambia.

## Tests

- Rust: rangos y valores iniciales de `chat_look`; un valor roto o ajeno queda en los valores iniciales.
- Prueba en el navegador: mensajes que quedan y que se desvanecen con el tiempo elegido, orden de las partes, tope
  de mensajes, respuesta y alerta. Con capturas de la vista previa.
- La medición de arriba.
- A mano, en OBS: que se vea igual que en la vista previa. Lo hace el usuario.

## Fuera de alcance

- Arrastrar elementos y el lienzo (etapa 2).
- Los otros overlays.
- Emotes animados en el chat de la app.
- Temas nuevos y su galería (etapa 4).

## Resultado (04/12/2026)

Edge sin ventana, misma PC, 3 pasadas de 30 segundos por caso:

| Carga | Chat anterior | Chat nuevo |
|---|---|---|
| 10 mensajes/s | 27–28 % de CPU, ~405 MB | 11–12 %, ~315 MB |
| 30 mensajes/s | 49–51 %, ~426 MB | 24 %, ~355 MB |


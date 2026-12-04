# DESIGN.md: contrato visual de Streamer Hub

## 1. Identidad
- **Producto:** herramienta de escritorio para operar un stream, overlays para OBS y panel web.
- **Personalidad:** papel y tinta (Japón de los 90), sobria, táctil.
- **Densidad:** app: operación densa. Panel: lectura. Overlays: presentación, legibles a distancia.
- **Firmas:** sello hanko bermellón, recuadro de tinta, bordes rectos, sombra dura sin desenfoque.

## 2. Color

Fuente de verdad: la paleta de `crates/app/src/theme.rs`. Los overlays (`public_shared/overlay.css` y el tema
Clásico de `overlay_theme.rs`) y el panel (`globals.css`) usan los mismos valores de fondo, texto y acento.

| Token | Claro | OKLCH | Oscuro (laca) | OKLCH |
|---|---|---|---|---|
| `bg-canvas` | `#F2EEE6` | `0.950 0.011 84.6` | `#1B1A18` | `0.218 0.004 84.6` |
| `bg-surface` | `#FCFAF6` | `0.986 0.006 84.6` | `#232220` | `0.252 0.004 84.6` |
| `text-primary` | `#23211D` | `0.248 0.008 84.6` | `#ECE6DA` | `0.926 0.017 84.6` |
| `text-muted` | `#6F685C` | `0.520 0.020 81.3` | `#958D80` | `0.647 0.021 80.1` |
| `border-subtle` | `#DED7CA` | `0.881 0.019 83.1` | `#35322D` | `0.318 0.010 80.7` |
| `accent` | `#C8402B` | `0.564 0.176 31.6` | `#C9452E` | `0.572 0.172 32.2` |

- Estados (ok, aviso, error): los de `theme.rs`, siempre con texto o forma además del color.
- Texto chico: contraste mínimo 4.5:1. El acento sobre papel da 4.4:1: usarlo en texto grande, sellos y bordes.
- Los temas de Overlays pueden pisar estas variables; la tabla es el tema por defecto.

## 3. Tipografía
- UI: Segoe UI. Display: Georgia. Datos: Consolas, con `tabular-nums`.
- Georgia viene con Windows (y con macOS), así que se ve igual en todas las PCs. Antes era Century, que solo
  aparece si está instalado Office. Ninguna letra se descarga ni va dentro de la app.
- Medida de lectura: 45 a 75 caracteres.

## 4. Movimiento

| Token | Valor | Uso |
|---|---|---|
| `dur-press` | 100 ms | respuesta al click |
| `dur-ui` | 180 ms | app y panel: entradas, cambios de estado |
| `dur-overlay-in` | 400 ms | entrada de tarjetas y mensajes en OBS |
| `dur-overlay-out` | 300 ms | salida |
| `ease-out` | `cubic-bezier(0.2, 0.8, 0.2, 1)` | entradas |

- Gestos: `slip-in` (el papel se desliza), `stamp` (el sello cae), `fade-out`.
- Animar solo `transform` y `opacity`. Las barras usan `scaleX`, no `width`.
- Web: respetar `prefers-reduced-motion`. En OBS, solo reduce desplazamientos; la información se sigue viendo.
- App: el movimiento nunca demora una acción.

## 5. Estados
Todo control tiene hover, active, focus-visible y disabled. Toda lista tiene estado vacío, de carga y de error.

## 6. Prohibido
Neón, brillos, degradés, glassmorphism, emojis decorativos, tarjetas anidadas, pastillas redondeadas,
colores hex sueltos fuera de los tokens y `h-screen` o `100vh` en el panel (usar `dvh`).

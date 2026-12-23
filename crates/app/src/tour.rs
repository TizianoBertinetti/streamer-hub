//! Visita guiada: oscurece la ventana menos el control que hay que usar y avanza sola cuando la persona lo usa.
//! Se abre en el primer arranque, si no hay ningún usuario cargado, y se repite desde Ajustes → Versión.

use crate::kit::*;
use crate::smooth::SmoothScroll;
use crate::theme::*;
use crate::{tools, Ui};
use creamui_core::layout::{Dimension, LengthPercentageAuto, Position, Rect as Edges, Size as LayoutSize, Style};
use creamui_core::{BoxedWidget, Painter, Rect, Size, Styled as _, Widget};
use creamui_reactive::Signal;
use creamui_theme::Color;
use creamui_widgets::layout::column;
use creamui_widgets::RawView;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

const CARD_WIDTH: f32 = 380.0;
const MARGIN: f32 = 14.0;
const STEPS: usize = 5;
/// Lo que tapan arriba y abajo: lo señalado tiene que quedar entre los dos.
/// En las páginas, el encabezado con las pestañas y la barra de estado.
const PAGE: (f32, f32) = (150.0, 50.0);
/// En la lista del costado, el nombre de la app y el perfil.
const NAV: (f32, f32) = (78.0, 132.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Start,
    Channel,
    Link,
    Paste,
    Obs,
    AlertLink,
    AlertTest,
    End,
}

/// Lo que la visita puede señalar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Nav(&'static str),
    DeckTabs,
    Accounts,
    ObsLink(&'static str),
    ObsConnection,
    AlertTest,
    /// La tarjeta de la visita, para saber cuánto mide.
    Card,
}

impl Step {
    fn number(self) -> Option<usize> {
        match self {
            Step::Start => None,
            Step::Channel => Some(1),
            Step::Link | Step::Paste => Some(2),
            Step::Obs => Some(3),
            Step::AlertLink | Step::AlertTest => Some(4),
            Step::End => Some(5),
        }
    }

    /// El siguiente al saltarlo: los pasos dobles se saltan enteros.
    fn after(self) -> Option<Step> {
        match self {
            Step::Start => Some(Step::Channel),
            Step::Channel => Some(Step::Link),
            Step::Link | Step::Paste => Some(Step::Obs),
            Step::Obs => Some(Step::AlertLink),
            Step::AlertLink | Step::AlertTest => Some(Step::End),
            Step::End => None,
        }
    }
}

/// Lo que se mira de la app para saber si el paso ya está hecho.
#[derive(Debug, Clone, Copy, Default)]
struct Seen {
    channel_ready: bool,
    link_copied: bool,
    obs_connected: bool,
    alert_sent: bool,
}

fn advance(step: Step, seen: Seen) -> Step {
    match step {
        Step::Channel if seen.channel_ready => Step::Link,
        Step::Link if seen.link_copied => Step::Paste,
        Step::Obs if seen.obs_connected => Step::AlertLink,
        Step::AlertLink if seen.link_copied => Step::AlertTest,
        Step::AlertTest if seen.alert_sent => Step::End,
        _ => step,
    }
}

/// Dónde está parada la persona.
#[derive(Debug, Clone, Copy)]
struct Place {
    tool: &'static str,
    deck_tab: usize,
}

/// Qué señalar: si está en otra pantalla, primero cómo llegar.
fn target(step: Step, place: Place) -> Option<Target> {
    let at = |tool: &'static str, there: Target| Some(if place.tool == tool { there } else { Target::Nav(tool) });
    match step {
        Step::Channel => at("multichat", Target::Accounts),
        Step::Link => at("multichat", Target::ObsLink("multichat")),
        Step::Obs => at("deck", if place.deck_tab == 1 { Target::ObsConnection } else { Target::DeckTabs }),
        Step::AlertLink => at("alerts", Target::ObsLink("alerts")),
        Step::AlertTest => at("alerts", Target::AlertTest),
        Step::Start | Step::Paste | Step::End => None,
    }
}

/// Qué falta del canal: escribirlo, buscarlo en Kick, corregirlo o nada.
#[derive(Debug, Clone, PartialEq)]
enum Channel {
    Waiting,
    /// Se guardó sin escribir ninguno.
    Empty,
    Asking(String),
    Missing(String),
    Ready,
}

struct Tour {
    /// El paso se guarda sin avisar: se calcula mientras se dibuja, a partir de lo que cambió en la app.
    step: Cell<Option<Step>>,
    /// Para volver a dibujar cuando lo cambia un botón de la visita.
    redraw: Signal<u64>,
    channel: RefCell<Channel>,
    alerts_before: Cell<usize>,
    rects: RefCell<HashMap<Target, Rect>>,
    pointing: Cell<Option<Target>>,
    view: Cell<Size>,
    /// Desde dónde se desplazó la página, para no insistir si no se puede más.
    moved_from: Cell<Option<f32>>,
}

thread_local! {
    static TOUR: Tour = Tour {
        step: Cell::new(None),
        redraw: Signal::new(0),
        channel: RefCell::new(Channel::Waiting),
        alerts_before: Cell::new(0),
        rects: RefCell::new(HashMap::new()),
        pointing: Cell::new(None),
        view: Cell::new(Size { width: 0.0, height: 0.0 }),
        moved_from: Cell::new(None),
    };
    /// Deja la app en las pestañas de las que parte la visita.
    static PREPARE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

fn redraw() {
    let signal = TOUR.with(|t| t.redraw.clone());
    signal.set(signal.peek() + 1);
}

/// Con qué pantallas trabaja la visita. Se llama una vez, con la ventana armada.
pub fn install(ui: &Ui) {
    let ui = ui.clone();
    PREPARE.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || {
            ui.chat_tab.set(0);
            ui.help.set(None);
            ui.preview.set(None);
            if let Some(alerts) = &ui.alerts {
                alerts.show_panel();
            }
            if let Ok(form) = &ui.settings {
                form.forget_notices();
            }
        }));
    });
}

pub fn start() {
    PREPARE.with(|slot| {
        if let Some(prepare) = slot.borrow().as_ref() {
            prepare();
        }
    });
    TOUR.with(|t| {
        *t.channel.borrow_mut() = Channel::Waiting;
        t.step.set(Some(Step::Start));
    });
    redraw();
}

fn go(ui: &Ui, step: Option<Step>) {
    if let Ok(form) = &ui.settings {
        form.forget_notices();
    }
    TOUR.with(|t| t.step.set(step));
    redraw();
}

/// Kick contestó si el canal existe. Sin respuesta se sigue igual: el chat reintenta solo.
pub fn on_probe(user: &str, found: Option<bool>) {
    let changed = TOUR.with(|t| {
        let mut channel = t.channel.borrow_mut();
        let asked = *channel == Channel::Asking(user.to_string());
        if asked {
            *channel = if found == Some(false) { Channel::Missing(user.to_string()) } else { Channel::Ready };
        }
        asked
    });
    if changed {
        redraw();
    }
}

/// La visita acaba de avisar que ese canal no existe.
pub fn missing(user: &str) -> bool {
    TOUR.with(|t| matches!(&*t.channel.borrow(), Channel::Missing(name) if name.eq_ignore_ascii_case(user)))
}

/// Cuando se guardan las cuentas, pregunta en Kick si el canal existe antes de seguir.
fn check_channel(ui: &Ui) -> bool {
    let Ok(form) = &ui.settings else { return true };
    let saved = form.accounts_saved();
    TOUR.with(|t| {
        let mut channel = t.channel.borrow_mut();
        if let (Some(accounts), false) = (saved, *channel == Channel::Ready) {
            let known = matches!(&*channel, Channel::Asking(user) | Channel::Missing(user) if *user == accounts.kick);
            if accounts.kick.is_empty() {
                let other = [&accounts.tiktok, &accounts.twitch, &accounts.youtube].iter().any(|user| !user.is_empty());
                *channel = if other { Channel::Ready } else { Channel::Empty };
            } else if !known {
                form.probe_kick(accounts.kick.clone());
                *channel = Channel::Asking(accounts.kick);
            }
        }
        *channel == Channel::Ready
    })
}

fn seen(ui: &Ui, step: Step) -> Seen {
    let alerts = ui.alert_log.get().len();
    if step != Step::AlertTest {
        TOUR.with(|t| t.alerts_before.set(alerts));
    }
    Seen {
        channel_ready: step == Step::Channel && check_channel(ui),
        link_copied: ui.settings.as_ref().is_ok_and(|form| form.link_copied()),
        obs_connected: ui.deck.as_ref().is_some_and(|deck| deck.is_connected()),
        alert_sent: alerts > TOUR.with(|t| t.alerts_before.get()),
    }
}

// ---------------------------------------------------------------------------
// Saber dónde quedó cada control
// ---------------------------------------------------------------------------

/// Oscurece y frena el clic: fuera del hueco no se toca nada sin querer.
struct Shade {
    style: creamui_core::Style,
    color: Color,
}

impl Widget for Shade {
    fn style(&self) -> creamui_core::Style {
        self.style.clone()
    }
    fn paint(&self, painter: &mut dyn Painter, rect: Rect) {
        painter.fill_rect(rect, self.color, 0.0);
    }
    fn children(&mut self) -> Vec<BoxedWidget> {
        Vec::new()
    }
    fn blocks_pointer(&self) -> bool {
        true
    }
}

struct Mark {
    style: creamui_core::Style,
    child: Option<BoxedWidget>,
    target: Target,
    scroll: Option<SmoothScroll>,
}

impl Widget for Mark {
    fn style(&self) -> creamui_core::Style {
        self.style.clone()
    }
    fn paint(&self, _painter: &mut dyn Painter, _rect: Rect) {}
    fn children(&mut self) -> Vec<BoxedWidget> {
        self.child.take().into_iter().collect()
    }
    fn reports_layout(&self) -> bool {
        TOUR.with(|t| t.step.get().is_some())
    }
    fn on_layout(&self, rect: Rect) -> bool {
        TOUR.with(|t| {
            let old = t.rects.borrow_mut().insert(self.target, rect);
            let moved = old.is_none_or(|o| [o.x - rect.x, o.y - rect.y, o.width - rect.width, o.height - rect.height].iter().any(|d| d.abs() > 0.5));
            let pointed = t.pointing.get() == Some(self.target);
            if let (true, Some(scroll)) = (pointed, &self.scroll) {
                let delta = scroll_delta(rect, t.view.get().height, if matches!(self.target, Target::Nav(_)) { NAV } else { PAGE });
                if delta.abs() >= 1.0 && t.moved_from.get() != Some(rect.y) {
                    t.moved_from.set(Some(rect.y));
                    scroll.jump(delta);
                    return true;
                }
            }
            moved && (pointed || self.target == Target::Card)
        })
    }
}

/// Envuelve un control para que la visita lo pueda señalar. `scroll` es la página que lo contiene.
pub fn mark(target: Target, scroll: Option<&SmoothScroll>, child: BoxedWidget) -> BoxedWidget {
    let style = Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, flex_shrink: 0.0, ..column(0.0) };
    Box::new(Mark { style: style.into(), child: Some(child), target, scroll: scroll.cloned() })
}

/// Cuánto hay que bajar (o subir, si es negativo) para ver `rect` entero; si no entra, desde su comienzo.
fn scroll_delta(rect: Rect, height: f32, (top, bottom): (f32, f32)) -> f32 {
    if rect.y < top {
        rect.y - top
    } else {
        (rect.y + rect.height - (height - bottom)).clamp(0.0, rect.y - top)
    }
}

// ---------------------------------------------------------------------------
// Dibujo
// ---------------------------------------------------------------------------

fn placed(x: f32, y: f32, width: f32, height: Dimension) -> Style {
    Style {
        position: Position::Absolute,
        inset: Edges { left: LengthPercentageAuto::Length(x), top: LengthPercentageAuto::Length(y), right: LengthPercentageAuto::Auto, bottom: LengthPercentageAuto::Auto },
        size: LayoutSize { width: Dimension::Length(width.max(0.0)), height },
        ..Default::default()
    }
}

/// El hueco sobre un control, recortado a la ventana. `None` si no se ve.
fn visible_hole(rect: Rect, view: Size) -> Option<Rect> {
    let (left, top) = ((rect.x - 5.0).max(2.0), (rect.y - 5.0).max(2.0));
    let (right, bottom) = ((rect.x + rect.width + 5.0).min(view.width - 2.0), (rect.y + rect.height + 5.0).min(view.height - 2.0));
    (bottom - top > 20.0 && right - left > 20.0).then_some(Rect { x: left, y: top, width: right - left, height: bottom - top })
}

/// Los cuatro rectángulos que rodean el hueco, sin superponerse.
fn around(hole: Rect, view: Size) -> [Rect; 4] {
    let (right, bottom) = (hole.x + hole.width, hole.y + hole.height);
    [
        Rect { x: 0.0, y: 0.0, width: view.width, height: hole.y },
        Rect { x: 0.0, y: bottom, width: view.width, height: view.height - bottom },
        Rect { x: 0.0, y: hole.y, width: hole.x, height: hole.height },
        Rect { x: right, y: hole.y, width: view.width - right, height: hole.height },
    ]
}

/// Dónde va la tarjeta: al costado, abajo o arriba de lo señalado, siempre entera en la ventana.
fn card_place(hole: Option<Rect>, card: f32, view: Size) -> (f32, f32) {
    let max_x = (view.width - CARD_WIDTH - MARGIN).max(MARGIN);
    let max_y = (view.height - card - MARGIN).max(MARGIN);
    let Some(hole) = hole else {
        return (((view.width - CARD_WIDTH) / 2.0).max(MARGIN), ((view.height - card) / 2.0).max(MARGIN));
    };
    let (right, bottom) = (hole.x + hole.width, hole.y + hole.height);
    let (x, y) = (hole.x.clamp(MARGIN, max_x), hole.y.clamp(MARGIN, max_y));
    if right + MARGIN <= max_x {
        (right + MARGIN, y)
    } else if hole.x - MARGIN - CARD_WIDTH >= MARGIN {
        (hole.x - MARGIN - CARD_WIDTH, y)
    } else if bottom + MARGIN <= max_y {
        (x, bottom + MARGIN)
    } else if hole.y - MARGIN - card >= MARGIN {
        (x, hole.y - MARGIN - card)
    } else {
        (max_x, max_y)
    }
}

/// La visita entera, para poner encima de todo. Vacío si no está en marcha.
pub fn layers(ui: &Ui, view: Size) -> Vec<BoxedWidget> {
    let signal = TOUR.with(|t| t.redraw.clone());
    let _ = signal.get();
    let Some(mut step) = TOUR.with(|t| t.step.get()) else { return Vec::new() };
    // Con la rueda se puede mover la página: una vez por segundo se vuelve a ubicar el hueco
    let _ = ui.clock.get();
    let next = advance(step, seen(ui, step));
    if next != step {
        step = next;
        TOUR.with(|t| t.step.set(Some(step)));
    }
    let all: Vec<&tools::Tool> = tools::tools().collect();
    let place = Place { tool: all[ui.tool.get().min(all.len() - 1)].key, deck_tab: ui.deck.as_ref().map_or(0, |deck| deck.tab_index()) };
    let pointing = target(step, place);
    let (hole, card_height) = TOUR.with(|t| {
        if t.pointing.replace(pointing) != pointing {
            t.moved_from.set(None);
        }
        t.view.set(view);
        let rects = t.rects.borrow();
        let hole = pointing.and_then(|target| rects.get(&target)).and_then(|rect| visible_hole(*rect, view));
        (hole, rects.get(&Target::Card).map_or(220.0, |rect| rect.height))
    });
    let shade = Color::rgba(0, 0, 0, if ui.look.dark.get() { 165 } else { 120 });
    let whole = Rect { x: 0.0, y: 0.0, width: view.width, height: view.height };
    let mut out: Vec<BoxedWidget> = hole
        .map_or_else(|| vec![whole], |hole| around(hole, view).to_vec())
        .into_iter()
        .filter(|r| r.width > 0.0 && r.height > 0.0)
        .map(|r| Box::new(Shade { style: placed(r.x, r.y, r.width, Dimension::Length(r.height)).into(), color: shade }) as BoxedWidget)
        .collect();
    if let Some(hole) = hole {
        out.push(Box::new(RawView::new(placed(hole.x, hole.y, hole.width, Dimension::Length(hole.height))).border(pal().shu, 2.5).corner_radius(3.0)));
    }
    let (x, y) = card_place(hole, card_height, view);
    let style = placed(x, y, CARD_WIDTH.min(view.width - MARGIN * 2.0), Dimension::Auto);
    out.push(Box::new(Mark { style: style.into(), child: Some(card(ui, step, pointing)), target: Target::Card, scroll: None }));
    out
}

fn words(step: Step, pointing: Option<Target>) -> (&'static str, &'static str) {
    if let Some(Target::Nav(tool)) = pointing {
        return match tool {
            "multichat" => ("Conectá tu canal", "Tocá «Chat» en la lista."),
            "deck" => ("Conectá OBS", "Tocá «Control Deck» en la lista."),
            _ => ("Probá una alerta", "Tocá «Alertas» en la lista."),
        };
    }
    match step {
        Step::Start => ("Dejalo andando con OBS", "Te muestro en la app qué tocar: tu canal, el chat en OBS y una alerta de prueba. Podés saltar cualquier paso."),
        Step::Channel => ("Conectá tu canal", "Escribí tu usuario de Kick (o el de otra plataforma) y tocá «Guardar y conectar»."),
        Step::Link => ("Llevá el chat a OBS", "Tocá «Copiar» para llevarte el link del chat."),
        Step::Paste => ("Pegalo en OBS", "En OBS, en Fuentes, tocá + y elegí Navegador. Pegá el link en URL y poné 1920 de ancho y 1080 de alto."),
        Step::Obs if pointing == Some(Target::DeckTabs) => ("Conectá OBS", "Tocá la pestaña «OBS»."),
        Step::Obs => ("Conectá OBS", "En OBS: Herramientas, Ajustes del servidor WebSocket, y habilitalo. En «Mostrar información de conexión» está la contraseña: pegala acá y tocá «Guardar y conectar»."),
        Step::AlertLink => ("Probá una alerta", "Las alertas van en otra fuente. Tocá «Copiar» y pegá este link en OBS igual que el del chat."),
        Step::AlertTest => ("Probá una alerta", "Con el link ya pegado en OBS, tocá «Enviar alerta de prueba»: se tiene que ver en la escena."),
        Step::End => ("Ya está", "Cada herramienta tiene un botón «Ayuda» arriba a la derecha. Para ver esta visita de nuevo: Ajustes, panel Versión."),
    }
}

fn card(ui: &Ui, step: Step, pointing: Option<Target>) -> BoxedWidget {
    let (title, text) = words(step, pointing);
    let to = |next: Option<Step>| {
        let ui = ui.clone();
        move || go(&ui, next)
    };
    let mut body: Vec<BoxedWidget> = Vec::new();
    if let Some(number) = step.number() {
        let mut head: Vec<BoxedWidget> = vec![Box::new(label(format!("Paso {number} de {STEPS}"), pal().ink_3, 12.0)), spacer()];
        if step != Step::End {
            head.push(small_button("Salir", Kind::Normal, to(None)));
        }
        body.push(line(8.0, head));
    }
    body.push(Box::new(label(title, pal().ink, 20.0).font_family(F_DISPLAY)));
    body.push(paragraph(text, pal().ink_2, 13.0));
    if step == Step::Channel {
        match TOUR.with(|t| t.channel.borrow().clone()) {
            Channel::Empty => body.push(status_text(false, "× Falta escribir tu usuario en alguna plataforma.".to_string())),
            Channel::Asking(user) => body.push(paragraph(format!("Buscando a «{user}» en Kick…"), pal().ink_2, 12.0)),
            Channel::Missing(user) => body.push(status_text(false, format!("× No existe el canal «{user}» en Kick. Corregilo y guardá de nuevo."))),
            _ => {}
        }
    }
    let actions = match step {
        Step::Start => vec![button("Empezar", Kind::Primary, to(step.after())), button("Ahora no", Kind::Ghost, to(None))],
        Step::Paste => vec![button("Ya lo pegué", Kind::Primary, to(step.after()))],
        Step::End => vec![button("Listo", Kind::Primary, to(None))],
        _ => vec![small_button("Saltar este paso", Kind::Normal, to(step.after()))],
    };
    body.push(line(8.0, actions));
    let style = pad(Style { size: LayoutSize { width: Dimension::Percent(1.0), height: Dimension::Auto }, ..column(10.0) }, 14.0, 16.0, 16.0, 16.0);
    Box::new(RawView::new(style).background(pal().panel).border(pal().line_strong, 1.0).corner_radius(3.0).with_children(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Size = Size { width: 1180.0, height: 780.0 };

    #[test]
    fn avanza_con_lo_que_hace_la_persona() {
        let nothing = Seen::default();
        for step in [Step::Start, Step::Channel, Step::Link, Step::Paste, Step::Obs, Step::AlertLink, Step::AlertTest, Step::End] {
            assert_eq!(advance(step, nothing), step);
        }
        assert_eq!(advance(Step::Channel, Seen { channel_ready: true, ..nothing }), Step::Link);
        assert_eq!(advance(Step::Link, Seen { link_copied: true, ..nothing }), Step::Paste);
        assert_eq!(advance(Step::Obs, Seen { obs_connected: true, ..nothing }), Step::AlertLink);
        assert_eq!(advance(Step::AlertLink, Seen { link_copied: true, ..nothing }), Step::AlertTest);
        assert_eq!(advance(Step::AlertTest, Seen { alert_sent: true, ..nothing }), Step::End);
    }

    #[test]
    fn primero_senala_como_llegar() {
        let home = Place { tool: "home", deck_tab: 0 };
        assert_eq!(target(Step::Channel, home), Some(Target::Nav("multichat")));
        assert_eq!(target(Step::Channel, Place { tool: "multichat", ..home }), Some(Target::Accounts));
        assert_eq!(target(Step::Obs, Place { tool: "deck", ..home }), Some(Target::DeckTabs));
        assert_eq!(target(Step::Obs, Place { tool: "deck", deck_tab: 1 }), Some(Target::ObsConnection));
        assert_eq!(target(Step::AlertTest, home), Some(Target::Nav("alerts")));
        assert_eq!(target(Step::Paste, home), None);
    }

    #[test]
    fn se_puede_saltar_hasta_el_final() {
        let mut step = Step::Start;
        let mut count = 0;
        while let Some(next) = step.after() {
            step = next;
            count += 1;
        }
        assert_eq!((step, count), (Step::End, STEPS));
    }

    #[test]
    fn la_tarjeta_no_tapa_lo_que_senala_ni_se_sale() {
        for hole in [
            Rect { x: 2.0, y: 100.0, width: 236.0, height: 40.0 },
            Rect { x: 260.0, y: 150.0, width: 440.0, height: 260.0 },
            Rect { x: 720.0, y: 400.0, width: 440.0, height: 120.0 },
            Rect { x: 240.0, y: 90.0, width: 936.0, height: 45.0 },
        ] {
            let (x, y) = card_place(Some(hole), 230.0, VIEW);
            assert!(x >= 0.0 && x + CARD_WIDTH <= VIEW.width && y >= 0.0 && y + 230.0 <= VIEW.height);
            assert!(x + CARD_WIDTH <= hole.x || x >= hole.x + hole.width || y + 230.0 <= hole.y || y >= hole.y + hole.height, "tapa {hole:?}");
            let area: f32 = around(hole, VIEW).iter().map(|r| r.width * r.height).sum();
            assert!((area + hole.width * hole.height - VIEW.width * VIEW.height).abs() < 1.0);
        }
    }

    #[test]
    fn se_desplaza_hasta_lo_que_senala() {
        let at = |y: f32, height: f32| Rect { x: 0.0, y, width: 100.0, height };
        assert_eq!(scroll_delta(at(200.0, 100.0), 780.0, PAGE), 0.0);
        assert_eq!(scroll_delta(at(700.0, 100.0), 780.0, PAGE), 70.0);
        assert_eq!(scroll_delta(at(100.0, 40.0), 780.0, PAGE), -50.0);
        // En la lista del costado, tapado por el nombre de la app o por el perfil
        assert_eq!(scroll_delta(at(-40.0, 30.0), 780.0, NAV), -118.0);
        assert_eq!(scroll_delta(at(640.0, 30.0), 780.0, NAV), 22.0);
        // Más alto que la ventana: desde su comienzo
        assert_eq!(scroll_delta(at(300.0, 900.0), 780.0, PAGE), 150.0);
    }
}

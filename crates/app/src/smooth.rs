//! Desplazamiento suave: la rueda fija un destino y la vista se desliza hasta ahí
//! cuadro a cuadro, en vez de saltar de a 40 px.

use creamui_core::layout::Style;
use creamui_core::{BoxedWidget, Painter, Rect, Widget};
use creamui_widgets::{ScrollController, ScrollView};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

/// Cuánto más avanza cada muesca de la rueda (CreamUI da 40 px).
const WHEEL_BOOST: f32 = 2.4;
/// Qué tan rápido llega al destino: con 18 recorre el 90 % en unos 130 ms.
const EASE_RATE: f32 = 18.0;

#[derive(Default)]
struct Motion {
    target: Cell<f32>,
    /// Lo último que escribimos, para notar si otro movió la vista (la barra, un cambio de pestaña)
    written: Cell<f32>,
    moving: Cell<bool>,
    last: Cell<Option<Instant>>,
}

/// Un ScrollController con animación. Se guarda en la página igual que el original.
#[derive(Clone, Default)]
pub struct SmoothScroll {
    controller: ScrollController,
    motion: Rc<Motion>,
}

impl SmoothScroll {
    pub fn offset(&self) -> f32 {
        self.controller.offset()
    }

    pub fn set(&self, offset: f32) {
        self.controller.set(offset);
        self.stop();
    }

    fn stop(&self) {
        let now = self.controller.peek();
        self.motion.target.set(now);
        self.motion.written.set(now);
        self.motion.moving.set(false);
        self.motion.last.set(None);
    }

    /// Suma una muesca de la rueda al destino.
    fn push(&self, delta: f32, max_offset: f32) {
        let m = &self.motion;
        let current = self.controller.peek();
        // Si arrancamos de cero o alguien movió la vista, el destino parte de donde está ahora
        let base = if m.moving.get() && (current - m.written.get()).abs() < 0.5 { m.target.get() } else { current };
        let target = (base + delta * WHEEL_BOOST).clamp(0.0, max_offset.max(0.0));
        if (target - current).abs() < 0.5 {
            return;
        }
        m.target.set(target);
        m.written.set(current);
        if !m.moving.get() {
            m.moving.set(true);
            m.last.set(None);
        }
    }

    /// Avanza un cuadro. Devuelve si todavía falta llegar.
    fn step(&self, now: Instant) -> bool {
        let m = &self.motion;
        if !m.moving.get() {
            return false;
        }
        let current = self.controller.peek();
        if (current - m.written.get()).abs() > 0.5 {
            // La barra o la página movieron la vista: gana eso
            self.stop();
            return false;
        }
        let dt = m.last.replace(Some(now)).map_or(1.0 / 60.0, |prev| (now - prev).as_secs_f32().min(0.1));
        let target = m.target.get();
        let next = advance(current, target, dt);
        self.controller.set(next);
        let next = self.controller.peek();
        m.written.set(next);
        if (target - next).abs() < 0.5 || next == current && dt > 0.0 {
            self.stop();
            return false;
        }
        true
    }

    /// La vista desplazable con esta animación.
    pub fn view(&self, style: Style, children: Vec<BoxedWidget>) -> SmoothView {
        self.wrap(ScrollView::controlled(style, self.controller.clone()).with_children(children))
    }

    /// Envuelve una vista ya armada con `ScrollView::controlled` sobre este controlador.
    pub fn wrap(&self, view: ScrollView) -> SmoothView {
        let me = self.clone();
        let inner = view.customize(move |raw| {
            raw.on_scroll_bounded = Some(Rc::new(move |delta, max_offset| me.push(delta, max_offset)));
        });
        SmoothView { inner, scroll: self.clone() }
    }

    pub fn controller(&self) -> ScrollController {
        self.controller.clone()
    }
}

/// Acercamiento exponencial: no depende de cuántos cuadros por segundo haya.
fn advance(current: f32, target: f32, dt: f32) -> f32 {
    let next = current + (target - current) * (1.0 - (-dt * EASE_RATE).exp());
    if (target - next).abs() < 1.0 { target } else { next }
}

pub struct SmoothView {
    inner: ScrollView,
    scroll: SmoothScroll,
}

impl SmoothView {
    pub fn content_gap(mut self, gap: f32) -> Self {
        self.inner = self.inner.content_gap(gap);
        self
    }
}

impl Widget for SmoothView {
    fn style(&self) -> creamui_core::Style {
        self.inner.style()
    }

    fn paint(&self, painter: &mut dyn Painter, rect: Rect) {
        // Se pinta antes que el contenido, así el corrimiento nuevo vale para este mismo cuadro
        if self.scroll.step(Instant::now()) {
            painter.animation_time();
        }
        self.inner.paint(painter, rect);
    }

    fn children(&mut self) -> Vec<BoxedWidget> {
        Widget::children(&mut self.inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn la_rueda_llega_al_destino_de_a_poco() {
        let s = SmoothScroll::default();
        s.push(40.0, 1000.0);
        let t0 = Instant::now();
        assert!(s.step(t0));
        let mut t = t0;
        let mut seen = vec![s.offset()];
        for _ in 0..60 {
            t += Duration::from_millis(16);
            if !s.step(t) {
                break;
            }
            seen.push(s.offset());
        }
        assert!(seen.windows(2).all(|w| w[1] > w[0]), "avanza sin volver atrás: {seen:?}");
        assert!(seen.len() > 4, "no salta de golpe");
        assert_eq!(s.offset(), 40.0 * WHEEL_BOOST);
    }

    #[test]
    fn las_muescas_seguidas_se_suman_y_respetan_el_final() {
        let s = SmoothScroll::default();
        s.push(40.0, 150.0);
        s.step(Instant::now());
        s.push(40.0, 150.0);
        assert_eq!(s.motion.target.get(), 150.0);
        s.push(-400.0, 150.0);
        assert_eq!(s.motion.target.get(), 0.0);
    }

    #[test]
    fn si_otro_mueve_la_vista_se_frena() {
        let s = SmoothScroll::default();
        s.push(40.0, 1000.0);
        s.step(Instant::now());
        s.controller.set(500.0);
        assert!(!s.step(Instant::now() + Duration::from_millis(16)));
        assert_eq!(s.offset(), 500.0);
    }
}

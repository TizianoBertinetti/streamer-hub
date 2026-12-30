//! El estado de las pantallas. Cada cambio deja una marca: así se sabe cuándo mandarle algo a la ventana.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

thread_local! {
    static CHANGED: Cell<bool> = const { Cell::new(false) };
}

/// Avisa que algo de lo que se ve cambió.
pub fn mark() {
    CHANGED.with(|c| c.set(true));
}

/// Si algo cambió desde la última vez que se preguntó.
pub fn take_changed() -> bool {
    CHANGED.with(|c| c.replace(false))
}

pub struct Signal<T>(Rc<RefCell<T>>);

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        Signal(self.0.clone())
    }
}

impl<T: Clone> Signal<T> {
    pub fn new(value: T) -> Self {
        Signal(Rc::new(RefCell::new(value)))
    }

    pub fn get(&self) -> T {
        self.0.borrow().clone()
    }

    pub fn set(&self, value: T) {
        *self.0.borrow_mut() = value;
        mark();
    }

    pub fn update(&self, change: impl FnOnce(&mut T)) {
        change(&mut self.0.borrow_mut());
        mark();
    }
}

/// Agrega líneas a un registro y deja solo las últimas.
pub fn push_lines(log: &Signal<Vec<String>>, lines: impl IntoIterator<Item = String>, max: usize) {
    let mut lines = lines.into_iter().peekable();
    if lines.peek().is_none() {
        return;
    }
    log.update(|list| {
        list.extend(lines);
        let extra = list.len().saturating_sub(max);
        list.drain(..extra);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avisa_solo_si_algo_cambio() {
        let log = Signal::new(Vec::new());
        take_changed();
        push_lines(&log, Vec::new(), 2);
        assert!(!take_changed());
        push_lines(&log, ["a", "b", "c"].map(String::from), 2);
        assert_eq!(log.get(), ["b", "c"]);
        assert!(take_changed());
        assert!(!take_changed());
    }
}

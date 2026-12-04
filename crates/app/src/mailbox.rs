//! Buzón de un solo lugar: un hilo deja un resultado y la ventana lo retira en el próximo cuadro.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub struct Mailbox<T>(Arc<Mutex<Option<T>>>);

impl<T> Clone for Mailbox<T> {
    fn clone(&self) -> Self {
        Mailbox(self.0.clone())
    }
}

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Mailbox(Arc::new(Mutex::new(None)))
    }
}

impl<T> Mailbox<T> {
    /// Si un hilo entró en pánico con el buzón tomado, lo que hay adentro sigue sirviendo.
    fn slot(&self) -> MutexGuard<'_, Option<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Deja un resultado; si había otro sin retirar, lo pisa.
    pub fn put(&self, value: T) {
        *self.slot() = Some(value);
    }

    pub fn take(&self) -> Option<T> {
        self.slot().take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entrega_lo_ultimo_una_sola_vez() {
        let mail = Mailbox::default();
        let other = mail.clone();
        std::thread::spawn(move || {
            other.put(1);
            other.put(2);
        })
        .join()
        .unwrap();
        assert_eq!(mail.take(), Some(2));
        assert_eq!(mail.take(), None);
    }
}

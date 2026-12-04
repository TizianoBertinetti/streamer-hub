//! Candados que siguen sirviendo aunque un hilo haya entrado en pánico mientras tenía uno.

use std::sync::{Mutex, MutexGuard, PoisonError};

pub trait LockExt<T> {
    /// Como `lock().unwrap()`, pero un candado envenenado se recupera: un fallo en un hilo no tira abajo
    /// a todos los que usan el mismo dato.
    fn locked(&self) -> MutexGuard<'_, T>;
}

impl<T> LockExt<T> for Mutex<T> {
    fn locked(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_a_poisoned_lock() {
        let value = Mutex::new(1);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = value.locked();
            panic!("a propósito");
        }));
        assert!(value.is_poisoned());
        assert_eq!(*value.locked(), 1);
    }
}

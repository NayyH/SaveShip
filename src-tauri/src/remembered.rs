//! Keeps one slow answer, such as what Ludusavi printed, until what it came from changes.

use std::sync::Mutex;

/// One remembered answer and the key it was made from.
pub struct Remembered<K, V> {
    last: Mutex<Option<(K, V)>>,
}

impl<K: PartialEq, V: Clone> Remembered<K, V> {
    pub fn new() -> Self {
        Self {
            last: Mutex::new(None),
        }
    }

    /// Returns the answer from last time if `key` gives the same as then. Otherwise `make`
    /// makes a new one. `key` is asked again afterwards: if it changed while `make` ran, the
    /// answer is used once but not kept, because it may already be out of date.
    pub fn get(
        &self,
        key: impl Fn() -> K,
        make: impl FnOnce() -> Result<V, String>,
    ) -> Result<V, String> {
        let before = key();
        if let Some((last_key, value)) = &*self.lock()
            && *last_key == before
        {
            return Ok(value.clone());
        }
        // The lock isn't held while `make` runs, so others don't have to wait for it.
        let value = make()?;
        if key() == before {
            *self.lock() = Some((before, value.clone()));
        }
        Ok(value)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(K, V)>> {
        self.last.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn makes_it_again_only_when_the_key_changes() {
        let remembered = Remembered::new();
        let key = Cell::new(1);
        let made = Cell::new(0);
        let make = || {
            made.set(made.get() + 1);
            Ok(key.get() * 10)
        };
        assert_eq!(remembered.get(|| key.get(), make), Ok(10));
        assert_eq!(remembered.get(|| key.get(), make), Ok(10));
        assert_eq!(made.get(), 1);
        key.set(2);
        assert_eq!(remembered.get(|| key.get(), make), Ok(20));
        assert_eq!(made.get(), 2);
    }

    #[test]
    fn forgets_an_answer_that_changed_while_it_was_made() {
        let remembered = Remembered::new();
        let key = Cell::new(1);
        let made = Cell::new(0);
        let make_and_change = || {
            made.set(made.get() + 1);
            key.set(key.get() + 1);
            Ok("answer")
        };
        remembered.get(|| key.get(), make_and_change).unwrap();
        // The key went from 1 to 2 meanwhile, so nothing was kept for either.
        remembered.get(|| key.get(), make_and_change).unwrap();
        assert_eq!(made.get(), 2);
    }

    #[test]
    fn never_keeps_an_error() {
        let remembered: Remembered<u8, u8> = Remembered::new();
        assert!(remembered.get(|| 1, || Err("no".into())).is_err());
        assert_eq!(remembered.get(|| 1, || Ok(5)), Ok(5));
    }
}

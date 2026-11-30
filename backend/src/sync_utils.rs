use std::sync::{Mutex, MutexGuard};

/// Lock a std `Mutex`, taking the guard even if a panic poisoned it. The poison
/// flag stays set; call `clear_poison` where the caller resets the value.
pub(crate) trait MutexExt<T: ?Sized> {
    fn lock_recover(&self) -> MutexGuard<'_, T>;
}

impl<T: ?Sized> MutexExt<T> for Mutex<T> {
    fn lock_recover(&self) -> MutexGuard<'_, T> {
        self.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

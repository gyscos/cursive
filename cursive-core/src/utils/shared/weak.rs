//! Handles that don't keep a value alive.

use super::{Root, Shared};
use std::fmt;
use std::sync::{Arc, Weak};

/// A handle on a [`Shared`] value that doesn't keep it alive, from [`Shared::downgrade`].
///
/// Views showing a value keep it alive, as do the values derived from it. A thread producing a
/// value can hold a `WeakShared` instead of a `Shared`, and stop once nothing uses the value
/// anymore.
pub struct WeakShared<T> {
    root: Weak<Root<T>>,
}

impl<T> Clone for WeakShared<T> {
    fn clone(&self) -> Self {
        WeakShared {
            root: Weak::clone(&self.root),
        }
    }
}

impl<T: Send + Sync + 'static> WeakShared<T> {
    /// Returns the value, unless nothing uses it anymore: no `Shared` handle, no `Derived` value
    /// that reads it and no view that shows it.
    pub fn upgrade(&self) -> Option<Shared<T>> {
        self.root.upgrade().map(|root| Shared { root })
    }
}

impl<T: Send + Sync + 'static> Shared<T> {
    /// Returns a handle on this value that doesn't keep it alive.
    ///
    /// # Examples
    ///
    /// A worker that stops when the view showing its progress is gone:
    ///
    /// ```rust
    /// use cursive_core::utils::shared::Shared;
    /// use cursive_core::views::ProgressBar;
    ///
    /// let progress = Shared::new(0);
    /// let worker = progress.downgrade();
    /// // The view keeps the value alive.
    /// let bar = ProgressBar::new().source(progress);
    ///
    /// std::thread::spawn(move || {
    ///     while let Some(progress) = worker.upgrade() {
    ///         progress.update(|p| *p = (*p + 1) % 100);
    ///         drop(progress);
    ///         std::thread::sleep(std::time::Duration::from_millis(100));
    ///     }
    /// });
    /// ```
    pub fn downgrade(&self) -> WeakShared<T> {
        WeakShared {
            root: Arc::downgrade(&self.root),
        }
    }
}

impl<T> fmt::Debug for WeakShared<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WeakShared").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weak_handle_upgrades_while_a_derived_value_uses_the_value() {
        let shared = Shared::new(1);
        let doubled = shared.map(|v| v * 2);
        let weak = shared.downgrade();
        drop(shared);

        let upgraded = weak.upgrade().expect("still used by `doubled`");
        upgraded.set(2);
        assert_eq!(*doubled.get(), 4);
        drop(upgraded);

        drop(doubled);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn a_waker_does_not_keep_its_value_alive() {
        let signal = Shared::new(());
        let waker = signal.waker();
        let weak = signal.downgrade();
        drop(signal);

        assert!(weak.upgrade().is_none());
        waker.wake();
    }
}

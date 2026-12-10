use crate::utils::shared::Derived;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Atomic counter used by [`ProgressBar`].
///
/// Changing it doesn't refresh the screen: the bar only shows the new value
/// at the next refresh, after an event or with
/// [`Cursive::set_fps`](crate::Cursive::set_fps). To refresh the screen when
/// the value changes, give the bar a [`Shared`] value instead (see
/// [`ProgressBar::set_source`]).
///
/// [`ProgressBar`]: crate::views::ProgressBar
/// [`ProgressBar::set_source`]: crate::views::ProgressBar::set_source
/// [`Shared`]: crate::utils::shared::Shared
#[derive(Clone, Debug)]
pub struct Counter(pub Arc<AtomicUsize>);

impl Counter {
    /// Creates a new `Counter` starting with the given value.
    pub fn new(value: usize) -> Self {
        Counter(Arc::new(AtomicUsize::new(value)))
    }

    /// Retrieves the current progress value.
    pub fn get(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    /// Sets the current progress value.
    pub fn set(&self, value: usize) {
        self.0.store(value, Ordering::Relaxed);
    }

    /// Increase the current progress by `ticks`.
    pub fn tick(&self, ticks: usize) {
        self.0.fetch_add(ticks, Ordering::Relaxed);
    }
}

/// Follows the counter, read at each read of the result like with [`Derived::from_fn`].
///
/// As for the counter itself, a change doesn't refresh the screen.
impl From<Counter> for Derived<usize> {
    fn from(counter: Counter) -> Self {
        Derived::from_fn(move || counter.get())
    }
}

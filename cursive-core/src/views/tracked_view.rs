use crate::Printer;
use crate::Vec2;
use crate::view::{View, ViewWrapper};
use parking_lot::Mutex;

/// Wrapper around a view that remembers its position.
#[cfg_attr(
    feature = "builder",
    doc = "\n\nConfig: [`TrackedView`](crate::blueprints::views::TrackedView)"
)]
pub struct TrackedView<T> {
    /// Wrapped view.
    pub view: T,
    /// Last position the view was located.
    offset: Mutex<Vec2>,
}

new_default!(TrackedView<T: Default>);

impl<T> TrackedView<T> {
    /// Return the last offset at which the view was drawn.
    pub fn offset(&self) -> Vec2 {
        *self.offset.lock()
    }

    /// Creates a new `TrackedView` around `view`.
    pub fn new(view: T) -> Self {
        TrackedView {
            view,
            offset: Mutex::new(Vec2::zero()),
        }
    }

    inner_getters!(self.view: T);
}

impl<T: View> ViewWrapper for TrackedView<T> {
    wrap_impl!(self.view: T; same_size);

    fn wrap_draw(&self, printer: &Printer) {
        *self.offset.lock() = printer.offset;
        self.view.draw(printer);
    }
}

#[crate::blueprint(TrackedView::new(view))]
struct Blueprint {
    #[blueprint(with = "tracked")]
    view: crate::views::BoxedView,
}

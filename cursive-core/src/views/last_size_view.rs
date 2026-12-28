use crate::Vec2;
use crate::view::View;
use crate::view::ViewWrapper;

/// Wrapper around a view that remembers its size.
#[cfg_attr(
    feature = "builder",
    doc = "\n\nConfig: [`LastSizeView`](crate::blueprints::views::LastSizeView)"
)]
pub struct LastSizeView<T> {
    /// Wrapped view.
    pub view: T,
    /// Cached size from the last layout() call.
    pub size: Vec2,
}

new_default!(LastSizeView<V: Default>);

impl<T> LastSizeView<T> {
    /// Wraps the given view, and remembers its size.
    pub fn new(view: T) -> Self {
        LastSizeView {
            view,
            size: Vec2::zero(),
        }
    }

    inner_getters!(self.view: T);
}

impl<T: View> ViewWrapper for LastSizeView<T> {
    wrap_impl!(self.view: T; same_size);

    fn wrap_layout(&mut self, size: Vec2) {
        self.size = size;
        self.view.layout(size);
    }
}

#[crate::blueprint(LastSizeView::new(view))]
struct Blueprint {
    #[blueprint(with = "last_size")]
    view: crate::views::BoxedView,
}

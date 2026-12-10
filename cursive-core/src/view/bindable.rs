use crate::utils::shared::Derived;
use crate::view::View;
use crate::views::BoundView;

/// Makes a view wrappable in a [`BoundView`], to follow a value.
pub trait Bindable: View + Sized {
    /// Wraps this view in a [`BoundView`] that runs `apply` with the latest value of `source`
    /// whenever it changed, before the view is measured.
    ///
    /// `source` is a [`Shared`](crate::utils::shared::Shared), [`Derived`] or
    /// [`Writable`](crate::utils::shared::Writable) value, or a reference to one. See
    /// [`BoundView`] for when `apply` runs, and why it returns nothing.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::utils::shared::Shared;
    /// use cursive_core::view::Bindable;
    /// use cursive_core::views::Button;
    ///
    /// let pending = Shared::new(0);
    /// let button = Button::new("Cancel all", |_| ())
    ///     .bound(&pending, |button, pending| button.set_enabled(*pending > 0));
    /// ```
    fn bound<T, S, F>(self, source: S, apply: F) -> BoundView<Self>
    where
        T: Send + Sync + 'static,
        S: Into<Derived<T>>,
        F: FnMut(&mut Self, &T) + Send + Sync + 'static,
    {
        BoundView::new(self, source, apply)
    }
}

/// Any `View` implements this trait.
impl<V: View> Bindable for V {}

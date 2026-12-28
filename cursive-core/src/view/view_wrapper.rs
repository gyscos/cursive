use crate::{
    Printer, Vec2,
    direction::Direction,
    event::{AnyCb, Event, EventResult},
    rect::Rect,
    view::{CannotFocus, Selector, View, ViewNotFound},
};

/// Generic wrapper around a view.
///
/// This trait is a shortcut to implement `View` on a type by forwarding
/// calls to a wrapped view.
///
/// You only need to define `with_view` and `with_view_mut`
/// (the [`wrap_impl!`] macro can help you with that), and you will get
/// the `View` implementation for free.
///
/// You can also override any of the `wrap_*` methods for more specific
/// behaviors (the default implementations simply forwards the calls to the
/// child view).
///
/// [`wrap_impl!`]: crate::wrap_impl!
pub trait ViewWrapper: Send + Sync + 'static {
    /// Type that this view wraps.
    type V: View + ?Sized;

    /// Runs a function on the inner view, returning the result.
    ///
    /// Returns `None` if the inner view is unavailable.  This should only
    /// happen with some views if they are already borrowed by another call.
    fn with_view<F, R>(&self, f: F) -> Option<R>
    where
        F: FnOnce(&Self::V) -> R;

    /// Runs a function on the inner view, returning the result.
    ///
    /// Returns `None` if the inner view is unavailable.  This should only
    /// happen with some views if they are already borrowed by another call.
    fn with_view_mut<F, R>(&mut self, f: F) -> Option<R>
    where
        F: FnOnce(&mut Self::V) -> R;

    /// Attempts to retrieve the inner view.
    fn into_inner(self) -> Result<Self::V, Self>
    where
        Self: Sized,
        Self::V: Sized,
    {
        Err(self)
    }

    /// Wraps the `draw` method.
    fn wrap_draw(&self, printer: &Printer) {
        self.with_view(|v| v.draw(printer));
    }

    /// Wraps the `required_size` method.
    fn wrap_required_size(&mut self, req: Vec2) -> Vec2 {
        self.with_view_mut(|v| v.required_size(req))
            .unwrap_or_else(Vec2::zero)
    }

    /// Wraps the `on_event` method.
    fn wrap_on_event(&mut self, ch: Event) -> EventResult {
        self.with_view_mut(|v| v.on_event(ch))
            .unwrap_or(EventResult::Ignored)
    }

    /// Wraps the `layout` method.
    fn wrap_layout(&mut self, size: Vec2) {
        self.with_view_mut(|v| v.layout(size));
    }

    /// Wraps the `take_focus` method.
    fn wrap_take_focus(&mut self, source: Direction) -> Result<EventResult, CannotFocus> {
        self.with_view_mut(|v| v.take_focus(source))
            .unwrap_or(Err(CannotFocus))
    }

    /// Wraps the `find` method.
    fn wrap_call_on_any(&mut self, selector: &Selector, callback: AnyCb) {
        self.with_view_mut(|v| v.call_on_any(selector, callback));
    }

    /// Wraps the `focus_view` method.
    fn wrap_focus_view(&mut self, selector: &Selector) -> Result<EventResult, ViewNotFound> {
        self.with_view_mut(|v| v.focus_view(selector))
            .unwrap_or(Err(ViewNotFound))
    }

    /// Wraps the `needs_relayout` method.
    fn wrap_needs_relayout(&self) -> bool {
        self.with_view(View::needs_relayout).unwrap_or(true)
    }

    /// Wraps the `layout_key` method.
    ///
    /// The default implementation relies on `wrap_needs_relayout`, like
    /// `View::layout_key`: it can't know how this wrapper affects the size.
    /// Wrappers that don't should return the inner view's key; others should
    /// combine it with their own settings (see `combine_layout_key`).
    fn wrap_layout_key(&self) -> u64 {
        crate::view::layout_key::default_layout_key(self, self.wrap_needs_relayout())
    }

    /// Wraps the `important_area` method.
    fn wrap_important_area(&self, size: Vec2) -> Rect {
        self.with_view(|v| v.important_area(size))
            .unwrap_or_else(|| Rect::from_size(Vec2::zero(), size))
    }
}

// The main point of implementing ViewWrapper is to have View for free.
impl<T: ViewWrapper> View for T {
    fn draw(&self, printer: &Printer) {
        self.wrap_draw(printer);
    }

    fn required_size(&mut self, req: Vec2) -> Vec2 {
        self.wrap_required_size(req)
    }

    fn on_event(&mut self, ch: Event) -> EventResult {
        self.wrap_on_event(ch)
    }

    fn layout(&mut self, size: Vec2) {
        self.wrap_layout(size);
    }

    fn take_focus(&mut self, source: Direction) -> Result<EventResult, CannotFocus> {
        self.wrap_take_focus(source)
    }

    fn call_on_any(&mut self, selector: &Selector, callback: AnyCb) {
        self.wrap_call_on_any(selector, callback)
    }

    fn needs_relayout(&self) -> bool {
        self.wrap_needs_relayout()
    }

    fn focus_view(&mut self, selector: &Selector) -> Result<EventResult, ViewNotFound> {
        self.wrap_focus_view(selector)
    }

    fn important_area(&self, size: Vec2) -> Rect {
        self.wrap_important_area(size)
    }

    fn layout_key(&self) -> u64 {
        self.wrap_layout_key()
    }
}

/// Implements `wrap_layout_key` for wrappers that don't affect the size of
/// their inner view: they share its key.
macro_rules! wrap_layout_key_passthrough {
    () => {
        fn wrap_layout_key(&self) -> u64 {
            self.with_view(|v| v.layout_key())
                .unwrap_or_else($crate::view::fresh_layout_key)
        }
    };
}

/// Convenient macro to implement the [`ViewWrapper`] trait.
///
/// It defines the `with_view` and `with_view_mut` implementations,
/// as well as the `type V` declaration.
///
/// [`ViewWrapper`]: crate::view::ViewWrapper
///
/// # Examples
///
/// ```rust
/// # use cursive_core::view::{View,ViewWrapper};
/// struct FooView<T: View> {
///     view: T,
/// }
///
/// impl<T: View> ViewWrapper for FooView<T> {
///     cursive_core::wrap_impl!(self.view: T);
/// }
///
/// struct BarView<T: View>(T);
///
/// impl<T: View> ViewWrapper for BarView<T> {
///     cursive_core::wrap_impl!(self.0: T);
/// }
/// # fn main() { }
/// ```
///
/// If the wrapper never changes the size of the inner view, add `; same_size`
/// so containers can reuse the sizes they computed for it
/// (see [`View::layout_key`]):
///
/// ```rust
/// # use cursive_core::view::{View,ViewWrapper};
/// struct LoggingView<T: View> {
///     view: T,
/// }
///
/// impl<T: View> ViewWrapper for LoggingView<T> {
///     cursive_core::wrap_impl!(self.view: T; same_size);
/// }
/// # fn main() { }
/// ```
///
/// If the wrapper is an enum, use a `match` that gives the inner view of each variant. These views can
/// have different types:
///
/// ```rust
/// # use cursive_core::view::{View,ViewWrapper};
/// # use cursive_core::views::Panel;
/// enum MaybePanel<T: View> {
///     Panel(Panel<T>),
///     Plain(T),
/// }
///
/// impl<T: View> ViewWrapper for MaybePanel<T> {
///     cursive_core::wrap_impl!(match self {
///         Self::Panel(panel) => panel,
///         Self::Plain(view) => view,
///     });
/// }
/// # fn main() { }
/// ```
///
/// [`ViewWrapper::V`] is then `dyn View`, so [`ViewWrapper::into_inner`] is not available.
///
/// [`View::layout_key`]: crate::view::View::layout_key
/// [`ViewWrapper::V`]: crate::view::ViewWrapper::V
/// [`ViewWrapper::into_inner`]: crate::view::ViewWrapper::into_inner
#[macro_export]
macro_rules! wrap_impl {
    (match self { $($variant:pat => $view:expr),+ $(,)? }; same_size) => {
        $crate::wrap_impl!(@views $($variant => $view),+);

        fn wrap_layout_key(&self) -> u64 {
            let key = match self {
                $($variant => $crate::view::View::layout_key($view)),+
            };
            // Two variants can have different sizes.
            $crate::view::combine_layout_key(key, &::std::mem::discriminant(self))
        }
    };
    (match self { $($variant:pat => $view:expr),+ $(,)? }) => {
        $crate::wrap_impl!(@views $($variant => $view),+);

        fn wrap_layout_key(&self) -> u64 {
            if self.wrap_needs_relayout() {
                return $crate::view::fresh_layout_key();
            }
            // Two variants can have different sizes. The address changes if the view moves.
            let address = ::std::ptr::from_ref(self) as usize;
            $crate::view::combine_layout_key(
                $crate::view::layout_key_seed::<Self>(),
                &(address, ::std::mem::discriminant(self)),
            )
        }
    };
    (@views $($variant:pat => $view:expr),+) => {
        type V = dyn $crate::view::View;

        fn with_view<F, R>(&self, f: F) -> ::std::option::Option<R>
        where
            F: ::std::ops::FnOnce(&Self::V) -> R,
        {
            let view: &Self::V = match self {
                $($variant => $view),+
            };
            ::std::option::Option::Some(f(view))
        }

        fn with_view_mut<F, R>(&mut self, f: F) -> ::std::option::Option<R>
        where
            F: ::std::ops::FnOnce(&mut Self::V) -> R,
        {
            let view: &mut Self::V = match self {
                $($variant => $view),+
            };
            ::std::option::Option::Some(f(view))
        }
    };
    (self.$v:tt: $t:ty; same_size) => {
        $crate::wrap_impl!(self.$v: $t);

        fn wrap_layout_key(&self) -> u64 {
            $crate::view::View::layout_key(&self.$v)
        }
    };
    (self.$v:tt: $t:ty) => {
        type V = $t;

        fn with_view<F, R>(&self, f: F) -> ::std::option::Option<R>
        where
            F: ::std::ops::FnOnce(&Self::V) -> R,
        {
            ::std::option::Option::Some(f(&self.$v))
        }

        fn with_view_mut<F, R>(&mut self, f: F) -> ::std::option::Option<R>
        where
            F: ::std::ops::FnOnce(&mut Self::V) -> R,
        {
            ::std::option::Option::Some(f(&mut self.$v))
        }

        fn into_inner(self) -> ::std::result::Result<Self::V, Self>
        where
            Self::V: ::std::marker::Sized,
        {
            ::std::result::Result::Ok(self.$v)
        }
    };
}

/// Convenient macro to implement the getters for inner [`View`] in
/// [`ViewWrapper`].
///
/// It defines the `get_inner` and `get_inner_mut` implementations.
///
/// [`ViewWrapper`]: crate::view::ViewWrapper
/// [`View`]: crate::View
///
/// # Examples
///
/// ```rust
/// # use cursive_core::view::{View, ViewWrapper};
/// struct FooView<T: View> {
///     view: T,
/// }
///
/// impl<T: View> FooView<T> {
///     cursive_core::inner_getters!(self.view: T);
/// }
///
/// impl<T: View> ViewWrapper for FooView<T> {
///     cursive_core::wrap_impl!(self.view: T);
/// }
/// # fn main() { }
/// ```
#[macro_export]
macro_rules! inner_getters {
    (self.$v:tt: $t:ty) => {
        /// Gets access to the inner view.
        pub fn get_inner(&self) -> &$t {
            &self.$v
        }
        /// Gets mutable access to the inner view.
        pub fn get_inner_mut(&mut self) -> &mut $t {
            &mut self.$v
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(dead_code, unused_variables)]
    fn standard_struct() {
        struct FooView<T: View> {
            view: T,
            enabled: bool,
        }

        impl<T: View> ViewWrapper for FooView<T> {
            wrap_impl!(self.view: T);
        }

        let foo = FooView {
            view: crate::views::TextView::new("Hello, World!"),
            enabled: true,
        };
    }

    #[test]
    #[allow(dead_code, unused_variables)]
    fn tuple_struct() {
        struct BarView<T: View>(T);

        impl<T: View> BarView<T> {
            inner_getters!(self.0: T);
        }

        impl<T: View> ViewWrapper for BarView<T> {
            wrap_impl!(self.0: T);
        }

        let bar = BarView(crate::views::TextView::new("Hello, World!"));
    }

    #[test]
    fn enum_variants_have_different_layout_keys() {
        use crate::views::{DummyView, PaddedView};

        enum MaybePadded {
            Padded(PaddedView<DummyView>),
            Plain(DummyView),
        }

        impl ViewWrapper for MaybePadded {
            wrap_impl!(match self {
                Self::Padded(view) => view,
                Self::Plain(view) => view,
            });
        }

        let mut view = MaybePadded::Padded(PaddedView::lrtb(1, 1, 1, 1, DummyView));
        view.layout(Vec2::new(3, 3));
        let padded = view.layout_key();
        assert_eq!(view.layout_key(), padded);

        view = MaybePadded::Plain(DummyView);
        assert!(!view.needs_relayout());
        assert_ne!(view.layout_key(), padded);
    }
}

use crate::{
    Vec2,
    utils::shared::{Derived, Version},
    view::{View, ViewWrapper, combine_layout_key},
};

/// Wraps a view, and changes it to follow a value.
///
/// Whenever the value changed, `apply` runs with the wrapped view and the new value, before the
/// view is measured: use it to call a setter, such as a title, an enabled state, a visibility or
/// a size. Changing the value refreshes the screen (see [`shared`](crate::utils::shared)).
///
/// See [`Bindable`](crate::view::Bindable) for an easy way to wrap any view with it.
///
/// * `apply` runs during layout, when the parent measures or lays out this view, and only if the
///   value has a new [`Version`] since the last time, which may hold an equal value. A view that
///   isn't laid out, such as the content of a hidden [`HideableView`](crate::views::HideableView)
///   or a tab that isn't shown, follows the value when it is shown again. Wrap the view that owns
///   the property: the `HideableView` itself to change its visibility, or a
///   [`Dialog`](crate::views::Dialog) to change its buttons.
/// * `apply` returns nothing. Setters that return the callback of a change, such as
///   [`Checkbox::set_checked`](crate::views::Checkbox::set_checked), are called as a statement
///   (`{ checkbox.set_checked(on); }`), which drops that callback: callbacks such as `on_change`
///   run for changes made by the user, not for changes that come from a value. To run code when
///   a value changes, use [`Cursive::observe`](crate::Cursive::observe).
/// * A setter that changes another shared value, such as `set_checked` on a
///   [shared](crate::views::Checkbox::shared_checked) checkbox, refreshes the views reading that
///   value before the screen is drawn.
/// * When bound views change values in a chain, each writing a value that a view laid out
///   before it reads, the screen shows two links of the chain: the next links show at the next
///   refreshes, whatever triggers them, such as an event or
///   [`set_fps`](crate::Cursive::set_fps).
/// * A view that follows a value derived from the value it changes, such as a checkbox
///   unchecked when a field of its own form is cleared, settles once it writes a value equal to
///   the current one.
///
/// # Examples
///
/// ```rust
/// use cursive_core::utils::shared::Shared;
/// use cursive_core::view::Bindable;
/// use cursive_core::views::{Button, Dialog, HideableView, TextView};
///
/// let errors = Shared::new(Vec::<String>::new());
///
/// // Only visible while there are errors.
/// let panel = HideableView::new(TextView::live(errors.map(|e| e.join("\n"))))
///     .bound(&errors, |panel, errors| {
///         panel.set_visible(!errors.is_empty())
///     });
///
/// // The title counts the errors, and "Clear" is only enabled when there are some.
/// let dialog = Dialog::around(panel)
///     .button("Clear", {
///         let errors = errors.clone();
///         move |_| errors.set(Vec::new())
///     })
///     .bound(&errors, |dialog, errors| {
///         dialog.set_title(format!("Errors ({})", errors.len()));
///         for button in dialog.buttons_mut() {
///             button.set_enabled(!errors.is_empty());
///         }
///     });
/// ```
pub struct BoundView<V> {
    view: V,
    binding: Box<dyn Binding<V>>,
}

/// Applies a value to a view whenever it changed.
trait Binding<V>: Send + Sync {
    /// Applies the latest value to `view`, if it changed since the last time.
    fn catch_up(&mut self, view: &mut V);

    /// The current version of the value.
    fn version(&self) -> Version;

    /// Whether the current version of the value was applied.
    fn is_applied(&self) -> bool;
}

struct Follow<T, F> {
    source: Derived<T>,
    // The version of `source` last applied.
    applied: Option<Version>,
    apply: F,
}

impl<V, T, F> Binding<V> for Follow<T, F>
where
    T: Send + Sync + 'static,
    F: FnMut(&mut V, &T) + Send + Sync,
{
    fn catch_up(&mut self, view: &mut V) {
        let snapshot = self.source.snapshot();
        if self.applied == Some(snapshot.version()) {
            return;
        }
        self.applied = Some(snapshot.version());
        (self.apply)(view, snapshot.value());
    }

    fn version(&self) -> Version {
        self.source.version()
    }

    fn is_applied(&self) -> bool {
        self.applied == Some(self.source.version())
    }
}

impl<V: View> BoundView<V> {
    /// Wraps `view`, to run `apply` with the latest value of `source` whenever it changed.
    pub fn new<T, S, F>(view: V, source: S, apply: F) -> Self
    where
        T: Send + Sync + 'static,
        S: Into<Derived<T>>,
        F: FnMut(&mut V, &T) + Send + Sync + 'static,
    {
        BoundView {
            view,
            binding: Box::new(Follow {
                source: source.into(),
                applied: None,
                apply,
            }),
        }
    }

    inner_getters!(self.view: V);
}

impl<V: View> ViewWrapper for BoundView<V> {
    wrap_impl!(self.view: V);

    // Parents measure before they lay out: the value must be applied by then.
    fn wrap_required_size(&mut self, req: Vec2) -> Vec2 {
        self.binding.catch_up(&mut self.view);
        self.view.required_size(req)
    }

    fn wrap_layout(&mut self, size: Vec2) {
        self.binding.catch_up(&mut self.view);
        self.view.layout(size);
    }

    // Read before `required_size`: a new version makes caching parents measure again, which
    // applies it.
    fn wrap_layout_key(&self) -> u64 {
        // The view isn't read before the value is applied: applying it would then change a value
        // read in this scope, which lays the screen out again (see `Cursive::layout`).
        if !self.binding.is_applied() {
            return crate::view::fresh_layout_key();
        }
        combine_layout_key(self.view.layout_key(), &self.binding.version())
    }

    fn wrap_needs_relayout(&self) -> bool {
        // Same as for the layout key.
        !self.binding.is_applied() || self.view.needs_relayout()
    }
}

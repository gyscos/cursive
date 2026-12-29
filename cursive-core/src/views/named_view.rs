use crate::{
    direction::Direction,
    event::{AnyCb, EventResult},
    view::{IntoName, Selector, View, ViewNotFound, ViewWrapper},
};
use parking_lot::Mutex;
use std::sync::Arc;

/// Wrapper around a view to make it identifiable.
///
/// This lets other views refer to this one using a string identifier.
///
/// See [`Nameable`](crate::view::Nameable) for an easy way to wrap any view with it.
#[cfg_attr(
    feature = "builder",
    doc = "\n\nConfig: [`NamedView`](crate::blueprints::views::NamedView)"
)]
pub struct NamedView<V> {
    view: Arc<Mutex<V>>,
    name: String,
}

/// Mutable reference to a view.
///
/// This behaves like a [`MutexGuard`], but without being tied to a lifetime.
///
/// [`MutexGuard`]: std::sync::MutexGuard
pub struct ViewRef<V: 'static> {
    guard: parking_lot::lock_api::ArcMutexGuard<parking_lot::RawMutex, V>,
}

impl<V> std::ops::Deref for ViewRef<V> {
    type Target = V;
    fn deref(&self) -> &Self::Target {
        self.guard.deref()
    }
}

impl<V> std::ops::DerefMut for ViewRef<V> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.guard.deref_mut()
    }
}

impl<V> NamedView<V> {
    /// Wraps `view` in a new `NamedView`.
    pub fn new<S: IntoName<V>>(name: S, view: V) -> Self {
        NamedView {
            view: Arc::new(Mutex::new(view)),
            name: name.into_name(),
        }
    }

    /// Gets mutable access to the inner view.
    ///
    /// This returns a `ViewRef<V>`, which implements `DerefMut<Target = V>`.
    ///
    /// # Panics
    ///
    /// Panics if a [`ViewRef`] to this view is still alive.
    pub fn get_mut(&mut self) -> ViewRef<V> {
        self.try_get_mut()
            .expect("no other ViewRef to this view should be alive")
    }

    /// Gets mutable access to the inner view.
    ///
    /// Returns `None` if a [`ViewRef`] to this view is still alive.
    pub fn try_get_mut(&mut self) -> Option<ViewRef<V>> {
        let guard = self.view.try_lock_arc()?;

        Some(ViewRef { guard })
    }

    /// Returns the name attached to this view.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Changes the name attached to this view.
    pub fn set_name<S: IntoName<V>>(&mut self, name: S) {
        self.name = name.into_name();
    }
}

impl<T: View + 'static> ViewWrapper for NamedView<T> {
    wrap_layout_key_passthrough!();
    type V = T;

    fn with_view<F, R>(&self, f: F) -> Option<R>
    where
        F: FnOnce(&Self::V) -> R,
    {
        self.view.try_lock().map(|v| f(&*v))
    }

    fn with_view_mut<F, R>(&mut self, f: F) -> Option<R>
    where
        F: FnOnce(&mut Self::V) -> R,
    {
        self.view.try_lock().map(|mut v| f(&mut *v))
    }

    fn into_inner(mut self) -> Result<Self::V, Self>
    where
        Self::V: Sized,
    {
        match Arc::try_unwrap(self.view) {
            Err(rc) => {
                // Whoops! Abort! Undo!
                self.view = rc;
                Err(self)
            }
            Ok(cell) => Ok(cell.into_inner()),
        }
    }

    fn wrap_call_on_any(&mut self, selector: &Selector, callback: AnyCb) {
        match selector {
            &Selector::Name(name) if name == self.name => callback(self),
            s => {
                self.with_view_mut(|v| v.call_on_any(s, callback));
            }
        }
    }

    fn wrap_focus_view(&mut self, selector: &Selector) -> Result<EventResult, ViewNotFound> {
        match selector {
            &Selector::Name(name) if name == self.name => {
                // The view was found, even if it refuses the focus.
                let taken = self.with_view_mut(|v| v.take_focus(Direction::none()));
                Ok(match taken {
                    Some(Ok(taken)) => EventResult::consumed().and(taken),
                    _ => EventResult::consumed(),
                })
            }
            s => self
                .view
                .try_lock()
                .ok_or(ViewNotFound)
                .and_then(|mut v| v.focus_view(s)),
        }
    }
}

#[crate::blueprint(NamedView::new(name, view))]
struct Blueprint {
    name: String,
    view: crate::views::BoxedView,
}

#[crate::blueprint(with = "name", |view| NamedView::new(name, view))]
struct Name(String);

/*
crate::manual_blueprint!(NamedView, |config, context| {
    let name: String = context.resolve(&config["name"])?;
    let view: crate::views::BoxedView = context.resolve(&config["view"])?;
    Ok(NamedView::new(name, view))
});
*/

#[cfg(test)]
mod tests {
    use crate::traits::{Finder, Nameable};
    use crate::views::TextView;

    #[test]
    fn find_name_is_none_while_view_ref_alive() {
        let mut view = TextView::new("foo").with_name("text");

        let text = view.find_name::<TextView>("text").unwrap();
        assert!(view.find_name::<TextView>("text").is_none());

        drop(text);
        assert!(view.find_name::<TextView>("text").is_some());
    }
}

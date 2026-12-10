//! Writes from views into the values they share.

use crate::utils::shared::{Compare, Edit, Version, Writable};
use crate::view::layout_pass::current_pass;
use std::sync::Arc;

/// Changes a value that a view shares, under its lock: see [`Writable::edit`].
///
/// During a layout pass, a change that leaves the value equal, such as a new part that the `set`
/// of a lens turns back into the current one, is no change: a view that follows a value derived
/// from the one it writes would apply it again at every layout. Through a lens, telling that
/// costs a copy of the whole value, so the changes made from events are made in place, and
/// always count: an equal value costs one refresh.
pub(crate) fn edit<T>(value: &Writable<T>, f: impl FnOnce(&mut Arc<T>) -> Edit) -> Version
where
    T: PartialEq + Send + Sync + 'static,
{
    edit_by(value, T::eq, f)
}

/// Like [`edit`], with `same` comparing values.
fn edit_by<T>(
    value: &Writable<T>,
    same: fn(&T, &T) -> bool,
    f: impl FnOnce(&mut Arc<T>) -> Edit,
) -> Version
where
    T: Send + Sync + 'static,
{
    let compare = if current_pass().is_some() {
        Compare::By(&same)
    } else {
        Compare::Never
    };
    value.edit(compare, f)
}

/// Replaces a value that a view shares, unless it is equal already: see [`edit`].
pub(crate) fn replace<T>(value: &Writable<T>, new: T) -> Version
where
    T: PartialEq + Send + Sync + 'static,
{
    edit(value, |current| {
        // Not a change: a view following a value derived from this one would apply again.
        if **current == new {
            return Edit::Unchanged;
        }
        *current = Arc::new(new);
        Edit::Changed
    })
}

/// A value that the selection of a view follows, and that selecting an item changes.
pub(crate) struct SharedSelection<T> {
    value: Writable<T>,
    // `PartialEq::eq` and `Clone::clone`, so that only the binding needs these bounds.
    eq: fn(&T, &T) -> bool,
    clone: fn(&T) -> T,
}

impl<T> Clone for SharedSelection<T> {
    fn clone(&self) -> Self {
        SharedSelection {
            value: self.value.clone(),
            eq: self.eq,
            clone: self.clone,
        }
    }
}

impl<T: Send + Sync + 'static> SharedSelection<T> {
    pub(crate) fn new(value: Writable<T>) -> Self
    where
        T: PartialEq + Clone,
    {
        SharedSelection {
            value,
            eq: T::eq,
            clone: T::clone,
        }
    }

    /// The shared value.
    pub(crate) fn value(&self) -> &Writable<T> {
        &self.value
    }

    /// Whether `item` is equal to `value`.
    pub(crate) fn matches(&self, item: &T, value: &T) -> bool {
        (self.eq)(item, value)
    }

    /// A copy of `value`.
    pub(crate) fn copy(&self, value: &T) -> T {
        (self.clone)(value)
    }

    /// Sets the value to a copy of `item`, unless it is equal already.
    pub(crate) fn select(&self, item: &T) {
        self.select_if(item, |_| true);
    }

    /// Sets the value to a copy of `item` if it is equal to `current`, in one write: a value
    /// written meanwhile stays.
    pub(crate) fn replace(&self, current: &T, item: &T) -> Replacement {
        self.select_if(item, |value| (self.eq)(current, value))
    }

    // Sets the value to a copy of `item` if `condition` holds for it, unless it is equal already.
    fn select_if(&self, item: &T, condition: impl FnOnce(&T) -> bool) -> Replacement {
        let mut replacement = Replacement::Kept;
        // Swapped with the old value, which is dropped after the value is unlocked.
        let mut old = None;
        edit_by(&self.value, self.eq, |value| {
            if !condition(value) {
                return Edit::Unchanged;
            }
            replacement = Replacement::Replaced;
            if (self.eq)(item, value) {
                return Edit::Unchanged;
            }
            old = Some(std::mem::replace(value, Arc::new((self.clone)(item))));
            Edit::Changed
        });
        replacement
    }
}

/// Whether [`SharedSelection::replace`] gave the value the new item (or found it there), or
/// kept another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Replacement {
    Replaced,
    Kept,
}

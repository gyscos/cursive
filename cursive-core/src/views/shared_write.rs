//! Writes from views into the values they share.

use crate::utils::shared::{Compare, Edit, Version, Writable};
use crate::view::layout_pass::current_pass;
use std::sync::Arc;

/// Changes a value that a view shares, under its lock: see [`Writable::edit`].
///
/// During a layout pass, the screen being laid out is about to show the change: this doesn't
/// refresh it, which would only lay it out again, and again if the view writes at every layout
/// (see [`Shared::edit_quietly`](crate::utils::shared::Shared::edit_quietly)). Other
/// screens refresh as usual.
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
    if current_pass().is_some() {
        value.edit_quietly(Compare::By(&same), f)
    } else {
        value.edit(Compare::Never, f)
    }
}

//! Lists that views can show.

use std::borrow::Cow;
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

/// A list of items that can be read in order, by reference.
///
/// [`SelectView::items_from`](crate::views::SelectView::items_from) shows
/// such a list. It is implemented for `Vec<T>`, `VecDeque<T>`,
/// `BTreeSet<T>`, `[T]` and `[T; N]`, and for a reference, a `Box`, an `Arc`
/// or a `Cow` of any of them, such as the `Arc<[T]>` that a long list can
/// share without copying it.
///
/// The items are lent by reference, so a list has to hold them: it can't
/// compute them as it goes. Since [`items`](Self::items) returns an
/// `impl Iterator`, the trait isn't dyn compatible: views that keep a list
/// erase its type themselves.
///
/// # Examples
///
/// A type of your own:
///
/// ```rust
/// use cursive_core::utils::List;
///
/// struct Tasks {
///     done: Vec<String>,
///     todo: Vec<String>,
/// }
///
/// impl List for Tasks {
///     type Item = String;
///
///     fn items(&self) -> impl Iterator<Item = &String> {
///         self.todo.iter().chain(&self.done)
///     }
/// }
/// ```
///
/// A collection from another crate, such as an `imbl::Vector`, needs a type of
/// your own around it, in the same way.
pub trait List {
    /// The type of the items.
    type Item;

    /// Iterates over the items, in order.
    ///
    /// It isn't named `iter`, so that `vec.iter()` keeps giving a slice
    /// iterator where this trait is imported.
    fn items(&self) -> impl Iterator<Item = &Self::Item>;
}

impl<T> List for [T] {
    type Item = T;

    fn items(&self) -> impl Iterator<Item = &T> {
        <[T]>::iter(self)
    }
}

impl<T, const N: usize> List for [T; N] {
    type Item = T;

    fn items(&self) -> impl Iterator<Item = &T> {
        <[T]>::iter(self)
    }
}

impl<T> List for Vec<T> {
    type Item = T;

    fn items(&self) -> impl Iterator<Item = &T> {
        <[T]>::iter(self)
    }
}

impl<T> List for VecDeque<T> {
    type Item = T;

    fn items(&self) -> impl Iterator<Item = &T> {
        VecDeque::iter(self)
    }
}

impl<T> List for BTreeSet<T> {
    type Item = T;

    fn items(&self) -> impl Iterator<Item = &T> {
        BTreeSet::iter(self)
    }
}

impl<L: List + ?Sized> List for &L {
    type Item = L::Item;

    fn items(&self) -> impl Iterator<Item = &L::Item> {
        L::items(self)
    }
}

impl<L: List + ?Sized> List for Box<L> {
    type Item = L::Item;

    fn items(&self) -> impl Iterator<Item = &L::Item> {
        L::items(self)
    }
}

impl<L: List + ?Sized> List for Arc<L> {
    type Item = L::Item;

    fn items(&self) -> impl Iterator<Item = &L::Item> {
        L::items(self)
    }
}

impl<L: List + ToOwned + ?Sized> List for Cow<'_, L> {
    type Item = L::Item;

    fn items(&self) -> impl Iterator<Item = &L::Item> {
        L::items(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::shared::Shared;
    use crate::views::SelectView;

    // The ids that a view following `list` shows.
    fn shown<L: List<Item = u32> + Send + Sync + 'static>(list: L) -> Vec<u32> {
        let view = SelectView::new().items_from(Shared::new(list), |id| *id, |id| id.to_string());
        view.iter().map(|(_, id)| *id).collect()
    }

    #[test]
    fn std_lists_can_be_followed() {
        static IDS: [u32; 2] = [1, 2];
        assert_eq!(shown(&IDS[..]), [1, 2]);
        assert_eq!(shown(BTreeSet::from([2, 1])), [1, 2]);
        assert_eq!(shown(Cow::<'static, [u32]>::Borrowed(&IDS)), [1, 2]);
        assert_eq!(shown(Arc::<[u32]>::from(IDS)), [1, 2]);
    }
}

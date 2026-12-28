use std::{fmt, marker::PhantomData, ops::Deref};

/// A name for a view of type `V`.
///
/// Functions such as [`Nameable::with_name`] and [`Finder::call_on_name`] accept a `&ViewName` or a
/// string. With a `ViewName`, the compiler knows the type of the view:
///
/// * The closure for `call_on_name` does not need a type.
/// * It is an error to give the name to another type of view, or to look for another type.
///
/// # Examples
///
/// ```rust
/// # use cursive_core::{Cursive, traits::Nameable, view::ViewName, views::TextView};
/// static STATUS: ViewName<TextView> = ViewName::new("status");
///
/// let mut siv = Cursive::new();
/// siv.add_layer(TextView::new("Loading...").with_name(&STATUS));
///
/// siv.call_on_name(&STATUS, |status| status.set_content("Ready"));
/// ```
///
/// This does not compile, because `STATUS` is not the name of an `EditView`:
///
/// ```rust,compile_fail,E0277
/// # use cursive_core::{traits::Nameable, view::ViewName, views::{EditView, TextView}};
/// # static STATUS: ViewName<TextView> = ViewName::new("status");
/// EditView::new().with_name(&STATUS);
/// ```
///
/// This does not compile either, because the closure takes another type of view:
///
/// ```rust,compile_fail,E0277
/// # use cursive_core::{Cursive, view::ViewName, views::{EditView, TextView}};
/// # static STATUS: ViewName<TextView> = ViewName::new("status");
/// # let mut siv = Cursive::new();
/// siv.call_on_name(&STATUS, |view: &mut EditView| view.disable());
/// ```
///
/// For a name that is only known when the program runs, such as `format!("row-{i}")`, use a string.
///
/// [`Nameable::with_name`]: crate::view::Nameable::with_name
/// [`Finder::call_on_name`]: crate::view::Finder::call_on_name
pub struct ViewName<V> {
    name: &'static str,

    // The name does not contain a view: it is `Send` and `Sync` for all types of views.
    view: PhantomData<fn() -> V>,
}

impl<V> ViewName<V> {
    /// Creates a name for a view of type `V`.
    pub const fn new(name: &'static str) -> Self {
        ViewName {
            name,
            view: PhantomData,
        }
    }
}

// The derived implementations need the same traits on `V`.
impl<V> Clone for ViewName<V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<V> Copy for ViewName<V> {}

impl<V> fmt::Debug for ViewName<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ViewName").field(&self.name).finish()
    }
}

// So functions that take a `&str`, such as `Cursive::focus_name`, also accept a `&ViewName`.
impl<V> Deref for ViewName<V> {
    type Target = str;

    fn deref(&self) -> &str {
        self.name
    }
}

/// A name to give to a view of type `V`: a string, or a `&ViewName<V>`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a name for `{V}`",
    note = "use a string, or a `&ViewName` for the same type of view"
)]
pub trait IntoName<V> {
    /// Returns the name as a string.
    fn into_name(self) -> String;
}

#[diagnostic::do_not_recommend]
impl<V, S: Into<String>> IntoName<V> for S {
    fn into_name(self) -> String {
        self.into()
    }
}

impl<V> IntoName<V> for &ViewName<V> {
    fn into_name(self) -> String {
        self.name.into()
    }
}

/// A name to look for a view of type `V`: a reference to a string, or a `&ViewName<V>`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a name for `{V}`",
    note = "use a `&str`, or a `&ViewName` for the same type of view"
)]
pub trait AsName<V> {
    /// Returns the name as a string.
    fn as_name(&self) -> &str;
}

#[diagnostic::do_not_recommend]
impl<V, S: AsRef<str>> AsName<V> for S {
    fn as_name(&self) -> &str {
        self.as_ref()
    }
}

impl<V> AsName<V> for &ViewName<V> {
    fn as_name(&self) -> &str {
        self.name
    }
}

#[cfg(test)]
mod tests {
    use super::ViewName;
    use crate::{
        Cursive, View,
        view::{Finder, Nameable},
        views::{LinearLayout, NamedView, SelectView, TextView},
    };
    use std::{borrow::Cow, rc::Rc};

    static STATUS: ViewName<TextView> = ViewName::new("status");
    const ITEMS: ViewName<SelectView<u32>> = ViewName::new("items");

    fn text(view: &mut TextView) -> String {
        view.get_content().source().to_string()
    }

    #[test]
    fn a_typed_name_finds_its_view() {
        let mut siv = Cursive::new();
        siv.add_layer(
            LinearLayout::vertical()
                .child(TextView::new("a").with_name(&STATUS))
                // The name also gives the type of the items.
                .child(SelectView::new().with_name(&ITEMS)),
        );
        siv.call_on_name(&STATUS, |view| view.set_content("b"));
        siv.call_on_all_named(&STATUS, |view| view.append("c"));
        assert_eq!(siv.call_on_name(&STATUS, text).unwrap(), "bc");
        assert_eq!(text(&mut siv.find_name(&STATUS).unwrap()), "bc");

        siv.call_on_name(&ITEMS, |items| items.add_item("seven", 7));
        assert!(siv.focus_name(&ITEMS).is_ok());

        // Both kinds of names work together.
        assert_eq!(siv.call_on_name("status", text).unwrap(), "bc");
    }

    #[test]
    #[allow(clippy::needless_borrows_for_generic_args)]
    fn all_kinds_of_strings_are_names() {
        fn named<V: View, S: Into<String>>(view: V, name: S) -> NamedView<V> {
            view.with_name(name)
        }

        let mut owned = String::from("status");
        let boxed: Box<str> = "status".into();
        let shared: Rc<str> = "status".into();
        let cow = Cow::from("status");

        for mut view in [
            TextView::new("a").with_name("status"),
            NamedView::new(&STATUS, TextView::new("a")),
            TextView::new("a").with_name(&owned),
            TextView::new("a").with_name(owned.clone()),
            TextView::new("a").with_name(cow.clone()),
            named(TextView::new("a"), boxed.clone()),
        ] {
            for found in [
                view.call_on_name("status", text),
                view.call_on_name(&owned, text),
                view.call_on_name(&&owned, text),
                view.call_on_name(&mut owned, text),
                view.call_on_name(owned.as_str(), text),
                view.call_on_name(&format!("sta{}", "tus"), text),
                view.call_on_name(&boxed, text),
                view.call_on_name(&shared, text),
                view.call_on_name(&cow, text),
                view.call_on_name::<TextView, _, _>("status", text),
            ] {
                assert_eq!(found.as_deref(), Some("a"));
            }
            assert!(view.find_name::<TextView>("status").is_some());
        }
    }
}

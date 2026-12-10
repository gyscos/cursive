use crate::{
    Cursive, Printer, Vec2, With,
    align::{Align, HAlign, VAlign},
    direction,
    event::{Callback, Event, EventResult, Key, MouseButton, MouseEvent},
    menu,
    rect::Rect,
    style::{PaletteStyle, Style, StyleType},
    utils::markup::StyledString,
    utils::shared::{Derived, Version},
    view::{CannotFocus, Position, View},
    views::{LayerPosition, MenuPopup},
};
use std::borrow::Borrow;
use std::cmp::{Ordering, min};
use std::collections::HashMap;
use std::hash::Hash;
use std::iter;
use std::marker::PhantomData;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex};

use unicode_width::UnicodeWidthStr;

type SelectCallback<T> = dyn Fn(&mut Cursive, &T) + Send + Sync;

/// View to select an item among a list.
///
/// It contains a list of values of type T, with associated labels.
///
/// # Examples
///
/// ```rust
/// # use cursive_core::Cursive;
/// # use cursive_core::views::{SelectView, Dialog, TextView};
/// # use cursive_core::align::HAlign;
/// let mut time_select = SelectView::new().h_align(HAlign::Center);
/// time_select.add_item("Short", 1);
/// time_select.add_item("Medium", 5);
/// time_select.add_item("Long", 10);
///
/// time_select.set_on_submit(|s, time| {
///     s.pop_layer();
///     let text = format!("You will wait for {} minutes...", time);
///     s.add_layer(Dialog::around(TextView::new(text)).button("Quit", |s| s.quit()));
/// });
///
/// let mut siv = Cursive::new();
/// siv.add_layer(Dialog::around(time_select).title("How long is your wait?"));
/// ```
pub struct SelectView<T = String> {
    // The core of the view: we store a list of items
    // `Item` is more or less a `(String, Arc<T>)`.
    items: Vec<Item<T>>,

    // When disabled, we cannot change selection.
    enabled: bool,

    // Callbacks may need to manipulate focus, so give it some mutability.
    focus: Arc<AtomicUsize>,

    // If true, highlight the selection even when inactive (not focused).
    // If false, selection will be drawn like regular text if inactive.
    inactive_highlight: bool,

    // This is a custom callback to include a &T.
    // It will be called whenever "Enter" is pressed or when an item is clicked.
    on_submit: Option<Arc<SelectCallback<T>>>,

    // This callback is called when the selection is changed.
    // TODO: add the previous selection? Indices?
    on_select: Option<Arc<SelectCallback<T>>>,

    // If `true`, when a character is pressed, jump to the next item starting
    // with this character.
    autojump: bool,

    align: Align,

    // `true` if we show a one-line view, with popup on selection.
    popup: bool,
    // Decorators to draw around the popup button.
    /// Explicit decorators. If unset, the theme's glyph set decides.
    decorators: Option<[String; 2]>,

    // We need the last offset to place the popup window
    // We "cache" it during the draw, so we need interior mutability.
    last_offset: Mutex<Vec2>,
    last_size: Vec2,

    // Cache of required_size. Set to None when it needs to be recomputed.
    last_required_size: Option<Vec2>,

    // Changes whenever `last_required_size` is invalidated.
    version: u64,

    // The list that `items` follow, if any (see `items_source`).
    source: Option<ItemsSource<T>>,

    popup_state: Arc<PopupState>,
}

impl<T: 'static + Send + Sync> Default for SelectView<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: 'static + Send + Sync> SelectView<T> {
    impl_enabled!(self.enabled);

    /// Creates a new empty SelectView.
    pub fn new() -> Self {
        SelectView {
            items: Vec::new(),
            enabled: true,
            focus: Arc::new(AtomicUsize::new(0)),
            inactive_highlight: true,
            on_select: None,
            on_submit: None,
            align: Align::top_left(),
            popup: false,
            decorators: None,
            autojump: false,
            last_offset: Mutex::new(Vec2::zero()),
            last_size: Vec2::zero(),
            last_required_size: None,
            version: crate::view::fresh_layout_key(),
            source: None,
            popup_state: PopupState::new(),
        }
    }

    /// Sets the "auto-jump" property for this view.
    ///
    /// If enabled, when a key is pressed, the selection will jump to the next
    /// item beginning with the pressed letter.
    pub fn set_autojump(&mut self, autojump: bool) {
        self.autojump = autojump;
    }

    /// Sets the "auto-jump" property for this view.
    ///
    /// If enabled, when a key is pressed, the selection will jump to the next
    /// item beginning with the pressed letter.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn autojump(self) -> Self {
        self.with(|s| s.set_autojump(true))
    }

    /// Sets the "inactive highlight" property for this view.
    ///
    /// * If true (the default), the selected row will be highlighted when the
    ///   view is not focused.
    /// * If false, the selected row will be printed like the others if inactive.
    pub fn set_inactive_highlight(&mut self, inactive_highlight: bool) {
        self.inactive_highlight = inactive_highlight;
    }

    /// Sets the "inactive highlight" property for this view.
    ///
    /// * If true (the default), the selected row will be highlighted when the
    ///   view is not focused.
    /// * If false, the selected row will be printed like the others if inactive.
    ///
    /// Chainable variant.
    pub fn with_inactive_highlight(self, inactive_highlight: bool) -> Self {
        self.with(|s| s.set_inactive_highlight(inactive_highlight))
    }

    /// Returns the current status of the "inactive highlight" property.
    pub fn get_inactive_highlight(&self) -> bool {
        self.inactive_highlight
    }

    /// Turns `self` into a popup select view.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn popup(self) -> Self {
        self.with(|s| s.set_popup(true))
    }

    /// Turns `self` into a popup select view.
    pub fn set_popup(&mut self, popup: bool) {
        self.popup = popup;
        self.invalidate();
    }

    /// Use custom decorators around the popup button instead of "<" and ">"
    /// (or whatever the theme's [`GlyphSet`](crate::style::GlyphSet) uses).
    ///
    /// Chainable variant.
    #[must_use]
    pub fn decorators<S: Into<String>>(self, start: S, end: S) -> Self {
        self.with(|s| s.set_decorators(start, end))
    }

    /// Use custom decorators around the popup button instead of "<" and ">"
    /// (or whatever the theme's [`GlyphSet`](crate::style::GlyphSet) uses).
    ///
    /// Explicit decorators always override the theme.
    pub fn set_decorators<S: Into<String>>(&mut self, start: S, end: S) {
        self.decorators = Some([start.into(), end.into()]);
        self.invalidate();
    }

    /// Sets a callback to be used when an item is selected.
    #[crate::callback_helpers]
    pub fn set_on_select<F>(&mut self, cb: F)
    where
        F: Fn(&mut Cursive, &T) + 'static + Send + Sync,
    {
        self.on_select = Some(Arc::new(cb));
    }

    /// Sets a callback to be used when an item is selected.
    ///
    /// Chainable variant.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::traits::Nameable;
    /// use cursive_core::views::{SelectView, TextView};
    ///
    /// let text_view = TextView::new("").with_name("text");
    ///
    /// let select_view = SelectView::new()
    ///     .item("One", 1)
    ///     .item("Two", 2)
    ///     .on_select(|s, item| {
    ///         let content = match *item {
    ///             1 => "Content number one",
    ///             2 => "Content number two! Much better!",
    ///             _ => unreachable!("no such item"),
    ///         };
    ///
    ///         // Update the textview with the currently selected item.
    ///         s.call_on_name("text", |v: &mut TextView| {
    ///             v.set_content(content);
    ///         })
    ///         .unwrap();
    ///     });
    /// ```
    #[must_use]
    pub fn on_select<F>(self, cb: F) -> Self
    where
        F: Fn(&mut Cursive, &T) + 'static + Send + Sync,
    {
        self.with(|s| s.set_on_select(cb))
    }

    /// Sets a callback to be used when `<Enter>` is pressed.
    ///
    /// Also happens if the user clicks an item.
    ///
    /// The item currently selected will be given to the callback.
    ///
    /// Here, `V` can be `T` itself, or a type that can be borrowed from `T`.
    pub fn set_on_submit<F, V: ?Sized>(&mut self, cb: F)
    where
        F: 'static + Fn(&mut Cursive, &V) + Send + Sync,
        T: Borrow<V>,
    {
        self.on_submit = Some(Arc::new(move |s, t| {
            cb(s, t.borrow());
        }));
    }

    /// Sets a callback to be used when `<Enter>` is pressed.
    ///
    /// Also happens if the user clicks an item.
    ///
    /// The item currently selected will be given to the callback.
    ///
    /// Chainable variant.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::{Dialog, SelectView};
    ///
    /// let select_view = SelectView::new()
    ///     .item("One", 1)
    ///     .item("Two", 2)
    ///     .on_submit(|s, item| {
    ///         let content = match *item {
    ///             1 => "Content number one",
    ///             2 => "Content number two! Much better!",
    ///             _ => unreachable!("no such item"),
    ///         };
    ///
    ///         // Show a popup whenever the user presses <Enter>.
    ///         s.add_layer(Dialog::info(content));
    ///     });
    /// ```
    #[must_use]
    pub fn on_submit<F, V: ?Sized>(self, cb: F) -> Self
    where
        F: Fn(&mut Cursive, &V) + 'static + Send + Sync,
        T: Borrow<V>,
    {
        self.with(|s| s.set_on_submit(cb))
    }

    /// Sets the alignment for this view.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::align;
    /// use cursive_core::views::SelectView;
    ///
    /// let select_view = SelectView::new()
    ///     .item("One", 1)
    ///     .align(align::Align::top_center());
    /// ```
    #[must_use]
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;

        self
    }

    /// Sets the vertical alignment for this view.
    /// (If the view is given too much space vertically.)
    #[must_use]
    pub fn v_align(mut self, v: VAlign) -> Self {
        self.align.v = v;

        self
    }

    /// Sets the horizontal alignment for this view.
    #[must_use]
    pub fn h_align(mut self, h: HAlign) -> Self {
        self.align.h = h;

        self
    }

    /// Returns the value of the currently selected item.
    ///
    /// Returns `None` if the list is empty.
    pub fn selection(&self) -> Option<Arc<T>> {
        let focus = self.focus();
        if self.len() <= focus {
            None
        } else {
            Some(Arc::clone(&self.items[focus].value))
        }
    }

    /// Removes all items from this view.
    pub fn clear(&mut self) {
        self.items_mut().clear();
        self.focus.store(0, std::sync::atomic::Ordering::Relaxed);
    }

    /// Adds a item to the list, with given label and value.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::SelectView;
    ///
    /// let mut select_view = SelectView::new();
    ///
    /// select_view.add_item("Item 1", 1);
    /// select_view.add_item("Item 2", 2);
    /// ```
    pub fn add_item<S: Into<StyledString>>(&mut self, label: S, value: T) {
        self.items_mut().push(Item::new(label.into(), value));
    }

    /// Gets an item at given idx or None.
    ///
    /// ```
    /// use cursive_core::Cursive;
    /// use cursive_core::views::{SelectView, TextView};
    /// let select = SelectView::new().item("Short", 1);
    /// assert_eq!(select.get_item(0), Some(("Short", &1)));
    /// ```
    pub fn get_item(&self, i: usize) -> Option<(&str, &T)> {
        self.iter().nth(i)
    }

    /// Gets a mut item at given idx or None.
    pub fn get_item_mut(&mut self, i: usize) -> Option<(&mut StyledString, &mut T)> {
        if i >= self.items.len() {
            None
        } else {
            // Only stop following the list if the item can be changed. A pending pick holds a
            // value too.
            self.apply_pick();
            Arc::get_mut(&mut self.items[i].value)?;
            let item = &mut self.items_mut()[i];
            let value = Arc::get_mut(&mut item.value)?;
            Some((&mut item.label, value))
        }
    }

    /// Iterate mutably on the items in this view.
    ///
    /// Returns an iterator with each item and their labels.
    ///
    /// In some cases some items will need to be cloned (for example if a
    /// `Arc<T>` is still alive after calling `SelectView::selection()`).
    ///
    /// If `T` does not implement `Clone`, check `SelectView::try_iter_mut()`.
    pub fn iter_mut(
        &mut self,
    ) -> impl iter::DoubleEndedIterator<Item = (&mut StyledString, &mut T)> + iter::ExactSizeIterator
    where
        T: Clone,
    {
        self.items_mut()
            .iter_mut()
            .map(|item| (&mut item.label, Arc::make_mut(&mut item.value)))
    }

    /// Try to iterate mutably on the items in this view.
    ///
    /// Returns an iterator with each item and their labels.
    ///
    /// Some items may not be returned mutably, for example if a `Arc<T>` is
    /// still alive after calling `SelectView::selection()`.
    pub fn try_iter_mut(
        &mut self,
    ) -> impl iter::DoubleEndedIterator<Item = (&mut StyledString, Option<&mut T>)>
    + iter::ExactSizeIterator {
        self.items_mut()
            .iter_mut()
            .map(|item| (&mut item.label, Arc::get_mut(&mut item.value)))
    }

    /// Iterate on the items in this view.
    ///
    /// Returns an iterator with each item and their labels.
    pub fn iter(
        &self,
    ) -> impl iter::DoubleEndedIterator<Item = (&str, &T)> + iter::ExactSizeIterator {
        self.items
            .iter()
            .map(|item| (item.label.source(), &*item.value))
    }

    /// Removes an item from the list.
    ///
    /// Returns a callback in response to the selection change.
    ///
    /// You should run this callback with a `&mut Cursive`.
    pub fn remove_item(&mut self, id: usize) -> Callback {
        self.items_mut().remove(id);
        let focus = self.focus();
        (focus >= id && focus > 0)
            .then(|| {
                self.set_focus(focus - 1);
                self.make_select_cb()
            })
            .flatten()
            .unwrap_or_else(Callback::dummy)
    }

    /// Inserts an item at position `index`, shifting all elements after it to
    /// the right.
    pub fn insert_item<S>(&mut self, index: usize, label: S, value: T)
    where
        S: Into<StyledString>,
    {
        let was_empty = self.items.is_empty();
        self.items_mut()
            .insert(index, Item::new(label.into(), value));
        let focus = self.focus();
        // Do not increase focus if we were empty with focus=0.
        if focus >= index && !was_empty {
            self.set_focus(focus + 1);
        }
    }

    /// Chainable variant of add_item
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::SelectView;
    ///
    /// let select_view = SelectView::new()
    ///     .item("Item 1", 1)
    ///     .item("Item 2", 2)
    ///     .item("Surprise item", 42);
    /// ```
    #[must_use]
    pub fn item<S: Into<StyledString>>(self, label: S, value: T) -> Self {
        self.with(|s| s.add_item(label, value))
    }

    /// Adds all items from from an iterator.
    pub fn add_all<S, I>(&mut self, iter: I)
    where
        S: Into<StyledString>,
        I: IntoIterator<Item = (S, T)>,
    {
        for (s, t) in iter {
            self.add_item(s, t);
        }
    }

    /// Adds all items from from an iterator.
    ///
    /// Chainable variant.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::SelectView;
    ///
    /// // Create a SelectView with 100 items
    /// let select_view =
    ///     SelectView::new().with_all((1u8..100).into_iter().map(|i| (format!("Item {}", i), i)));
    /// ```
    #[must_use]
    pub fn with_all<S, I>(self, iter: I) -> Self
    where
        S: Into<StyledString>,
        I: IntoIterator<Item = (S, T)>,
    {
        self.with(|s| s.add_all(iter))
    }

    /// Makes the items follow a list held in a [`Derived`] value, or in a
    /// [`Shared`](crate::utils::shared::Shared) one: any type that gives a
    /// slice of items, such as a `Vec<T>` or an `Arc<[T]>`.
    ///
    /// For another collection, such as a `VecDeque` or a `BTreeSet`, derive a
    /// `Vec` from it:
    ///
    /// ```rust
    /// use cursive_core::utils::shared::Shared;
    /// use cursive_core::views::SelectView;
    /// use std::collections::BTreeSet;
    ///
    /// let tags = Shared::new(BTreeSet::from(["rust", "tui"]));
    /// let list = tags.map(|tags| tags.iter().copied().collect::<Vec<_>>());
    /// let view = SelectView::new().items_source(list, |tag| *tag, |tag| *tag);
    /// ```
    ///
    /// `label` gives the label of each item, and `key` tells items apart
    /// across changes of the list. When the list changes, the selected item
    /// stays selected, even if a sort, a filter or an insertion above it moved
    /// it. In a [`ScrollView`](crate::views::ScrollView) that anchors its
    /// important area (see [`ScrollAnchor`](crate::view::ScrollAnchor)), it
    /// also stays on the same row of the screen, if it was in view. Keys
    /// should be unique: with duplicates, the selection goes to the first
    /// match.
    ///
    /// If the selected item is gone (removed or filtered out), the selection
    /// moves to the closest item before it that is still in the list, as
    /// [`remove_item`](Self::remove_item) does, or else to the closest one
    /// after it. If the list becomes empty, the
    /// view remembers its selected item, and selects it again if it comes
    /// back.
    ///
    /// Sort and filter the items in the function of the derived value (see
    /// the example below). [`sort`](Self::sort) and [`sort_by`](Self::sort_by)
    /// only sort the items that the view holds.
    ///
    /// # When the list is read
    ///
    /// The items are built from the list right away, and then each time the
    /// view is measured or laid out after the list changed (see
    /// [versions](crate::utils::shared#versions)). Each build clones every
    /// item into the view, and gives it its label. If `T` is costly to clone,
    /// list `Arc<T>`s and make a `SelectView<Arc<T>>`.
    ///
    /// The first build replaces the items that the view had, such as a
    /// "Loading..." placeholder, and selects the first item: `key` is only
    /// called on items of the list.
    ///
    /// The view shows the items of the last build, and its methods
    /// ([`selection`](Self::selection), [`len`](Self::len), events...) use
    /// them: they are what the user sees.
    ///
    /// # Callbacks
    ///
    /// Like other callbacks, [`on_select`](Self::set_on_select) only runs
    /// when the user moves the selection. When a change of the list selects
    /// another item, nothing runs. A pane showing the selected item, kept up to
    /// date by `on_select`, can then show an item that the list doesn't
    /// select anymore: derive such a pane from the list and from a value that
    /// follows the selection instead.
    ///
    /// # Changing the items from the view
    ///
    /// Methods that change the items ([`add_item`](Self::add_item),
    /// [`insert_item`](Self::insert_item), [`remove_item`](Self::remove_item),
    /// [`clear`](Self::clear), the `sort` methods,
    /// [`get_item_mut`](Self::get_item_mut), [`iter_mut`](Self::iter_mut)...)
    /// stop following the list. The view keeps its current items, and the
    /// method changes them as it does on any `SelectView`. Moving the
    /// selection doesn't stop following the list.
    ///
    /// # Examples
    ///
    /// The items matching a search, sorted by name. The selected item stays
    /// selected while the user types:
    ///
    /// ```rust
    /// use cursive_core::utils::shared::Shared;
    /// use cursive_core::views::{EditView, LinearLayout, SelectView};
    ///
    /// #[derive(Clone)]
    /// struct Contact {
    ///     id: u32,
    ///     name: String,
    /// }
    ///
    /// let contacts = Shared::new(vec![
    ///     Contact {
    ///         id: 1,
    ///         name: String::from("Grace"),
    ///     },
    ///     Contact {
    ///         id: 2,
    ///         name: String::from("Ada"),
    ///     },
    /// ]);
    /// let query = Shared::new(String::new());
    /// let found = contacts.map2(&query, |contacts, query| {
    ///     let mut found: Vec<Contact> = contacts
    ///         .iter()
    ///         .filter(|c| c.name.contains(query.as_str()))
    ///         .cloned()
    ///         .collect();
    ///     found.sort_by(|a, b| a.name.cmp(&b.name));
    ///     found
    /// });
    ///
    /// let search = LinearLayout::vertical()
    ///     .child(EditView::new().on_edit(move |_, text, _| query.set(text.to_owned())))
    ///     .child(SelectView::new().items_source(found, |c| c.id, |c| c.name.clone()));
    /// ```
    pub fn set_items_source<D, L, K, S, KeyFn, LabelFn>(
        &mut self,
        list: D,
        key: KeyFn,
        label: LabelFn,
    ) where
        T: Clone,
        D: Into<Derived<L>>,
        L: AsRef<[T]> + Send + Sync + 'static,
        K: Eq + Hash + 'static,
        S: Into<StyledString> + 'static,
        KeyFn: Fn(&T) -> K + Send + Sync + 'static,
        LabelFn: Fn(&T) -> S + Send + Sync + 'static,
    {
        self.source = Some(ItemsSource {
            list: Box::new(KeyedList {
                list: list.into(),
                key,
                label,
                _types: PhantomData,
            }),
            shown: None,
            emptied: None,
        });
        self.invalidate();
        self.catch_up();
    }

    /// Makes the items follow a list.
    ///
    /// Chainable variant of [`set_items_source`](Self::set_items_source), which
    /// describes how.
    #[must_use]
    pub fn items_source<D, L, K, S, KeyFn, LabelFn>(
        self,
        list: D,
        key: KeyFn,
        label: LabelFn,
    ) -> Self
    where
        T: Clone,
        D: Into<Derived<L>>,
        L: AsRef<[T]> + Send + Sync + 'static,
        K: Eq + Hash + 'static,
        S: Into<StyledString> + 'static,
        KeyFn: Fn(&T) -> K + Send + Sync + 'static,
        LabelFn: Fn(&T) -> S + Send + Sync + 'static,
    {
        self.with(|s| s.set_items_source(list, key, label))
    }

    // Catches up with what changed the items without the view: a pick from a popup menu built
    // for older items, and the list that the items follow.
    fn catch_up(&mut self) {
        // Before the rebuild, which gives new ids to the items that moved.
        self.apply_pick();
        self.rebuild();
    }

    // Rebuilds the items if the list that they follow changed since the last build.
    fn rebuild(&mut self) {
        let focus = self.focus();
        let Some(source) = &mut self.source else {
            return;
        };
        if source.shown == Some(source.list.version()) {
            return;
        }
        // The rows shown before the first build didn't come from the list: its key function may
        // not read them. An empty list stands for the one before it, so its selection can come
        // back.
        let from_list = source.shown.is_some();
        let previous = if !from_list {
            None
        } else if focus < self.items.len() {
            Some(Previous {
                items: &self.items,
                index: focus,
            })
        } else {
            source.emptied.as_ref().map(|item| Previous {
                items: std::slice::from_ref(item),
                index: 0,
            })
        };
        let rebuilt = source.list.rebuild(previous);
        source.shown = Some(rebuilt.version);
        let mut old = std::mem::replace(&mut self.items, rebuilt.items);
        if self.items.is_empty() && from_list && focus < old.len() {
            source.emptied = Some(old.swap_remove(focus));
        } else if !self.items.is_empty() {
            source.emptied = None;
        }
        self.set_focus(rebuilt.focus);
        self.popup_state.items_changed();
        // No need for a new `version`: the layout key changed with the list's.
        self.last_required_size = None;
    }

    fn draw_item(&self, printer: &Printer, i: usize) {
        let l = self.items[i].label.width();
        let x = self.align.h.get_offset(l, printer.size.x);
        printer.print_hline((0, 0), x, " ");
        printer.print_styled((x, 0), &self.items[i].label);
        if l < printer.size.x {
            assert!((l + x) <= printer.size.x);
            printer.print_hline((x + l, 0), printer.size.x - (l + x), " ");
        }
    }

    /// Returns the id of the item currently selected.
    ///
    /// Returns `None` if the list is empty.
    pub fn selected_id(&self) -> Option<usize> {
        if self.items.is_empty() {
            None
        } else {
            Some(self.focus())
        }
    }

    /// Returns the number of items in this list.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::SelectView;
    ///
    /// let select_view = SelectView::new()
    ///     .item("Item 1", 1)
    ///     .item("Item 2", 2)
    ///     .item("Item 3", 3);
    ///
    /// assert_eq!(select_view.len(), 3);
    /// ```
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` if this list has no item.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::SelectView;
    ///
    /// let mut select_view = SelectView::new();
    /// assert!(select_view.is_empty());
    ///
    /// select_view.add_item("Item 1", 1);
    /// select_view.add_item("Item 2", 2);
    /// assert!(!select_view.is_empty());
    ///
    /// select_view.clear();
    /// assert!(select_view.is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn focus(&self) -> usize {
        // A pick from a popup menu built for older items counts as soon as it's made.
        let picked = self
            .popup_state
            .pick()
            .and_then(|pick| self.find_pick(pick));
        picked.unwrap_or_else(|| self.focus.load(std::sync::atomic::Ordering::Relaxed))
    }

    // Selects the `focus`-th item, over any pick from a popup menu: this comes after it.
    fn set_focus(&mut self, focus: usize) {
        self.popup_state.take_pick();
        self.focus
            .store(focus, std::sync::atomic::Ordering::Relaxed);
    }

    /// Sort the current items lexicographically by their label.
    ///
    /// Note that this does not change the current focus index, which means that the current
    /// selection will likely be changed by the sorting.
    ///
    /// This sort is stable: items with identical label will not be reordered.
    pub fn sort_by_label(&mut self) {
        self.items_mut()
            .sort_by(|a, b| a.label.source().cmp(b.label.source()));
    }

    /// Sort the current items with the given comparator function.
    ///
    /// Note that this does not change the current focus index, which means that the current
    /// selection will likely be changed by the sorting.
    ///
    /// The given comparator function must define a total order for the items.
    ///
    /// If the comparator function does not define a total order, then the order after the sort is
    /// unspecified.
    ///
    /// This sort is stable: equal items will not be reordered.
    pub fn sort_by<F>(&mut self, mut compare: F)
    where
        F: FnMut(&T, &T) -> Ordering,
    {
        self.items_mut().sort_by(|a, b| compare(&a.value, &b.value));
    }

    /// Sort the current items with the given key extraction function.
    ///
    /// Note that this does not change the current focus index, which means that the current
    /// selection will likely be changed by the sorting.
    ///
    /// This sort is stable: items with equal keys will not be reordered.
    pub fn sort_by_key<K, F>(&mut self, mut key_of: F)
    where
        F: FnMut(&T) -> K,
        K: Ord,
    {
        self.items_mut().sort_by_key(|item| key_of(&item.value));
    }

    /// Moves the selection to the given position.
    ///
    /// Returns a callback in response to the selection change.
    ///
    /// You should run this callback with a `&mut Cursive`.
    pub fn set_selection(&mut self, i: usize) -> Callback {
        // TODO: Check if `i >= self.len()` ?
        // assert!(i < self.len(), "SelectView: trying to select out-of-bound");
        // Or just cap the ID?
        let i = if self.is_empty() {
            0
        } else {
            min(i, self.len() - 1)
        };
        self.set_focus(i);

        self.make_select_cb().unwrap_or_else(Callback::dummy)
    }

    /// Sets the selection to the given position.
    ///
    /// Chainable variant.
    ///
    /// Does not apply `on_select` callbacks.
    #[must_use]
    pub fn selected(self, i: usize) -> Self {
        self.with(|s| {
            s.set_selection(i);
        })
    }

    /// Moves the selection up by the given number of rows.
    ///
    /// Returns a callback in response to the selection change.
    ///
    /// You should run this callback with a `&mut Cursive`:
    ///
    /// ```rust
    /// # use cursive_core::Cursive;
    /// # use cursive_core::views::SelectView;
    /// fn select_up(siv: &mut Cursive, view: &mut SelectView<()>) {
    ///     let cb = view.select_up(1);
    ///     cb(siv);
    /// }
    /// ```
    pub fn select_up(&mut self, n: usize) -> Callback {
        self.focus_up(n);
        self.make_select_cb().unwrap_or_else(Callback::dummy)
    }

    /// Moves the selection down by the given number of rows.
    ///
    /// Returns a callback in response to the selection change.
    ///
    /// You should run this callback with a `&mut Cursive`.
    pub fn select_down(&mut self, n: usize) -> Callback {
        self.focus_down(n);
        self.make_select_cb().unwrap_or_else(Callback::dummy)
    }

    fn focus_up(&mut self, n: usize) {
        let focus = self.focus().saturating_sub(n);
        self.set_focus(focus);
    }

    fn focus_down(&mut self, n: usize) {
        let focus = min(self.focus() + n, self.items.len().saturating_sub(1));
        self.set_focus(focus);
    }

    fn submit(&mut self) -> EventResult {
        let cb = self.on_submit.clone().unwrap();
        // We return a Callback Arc<|s| cb(s, &*v)>
        EventResult::Consumed(
            self.selection()
                .map(|v| Callback::from_fn(move |s| cb(s, &v))),
        )
    }

    fn on_char_event(&mut self, c: char) -> EventResult {
        let i = {
            // * Starting from the current focus, find the first item that
            //   match the char.
            // * Cycle back to the beginning of the list when we reach the end.
            // * This is achieved by chaining twice the iterator.
            let iter = self.iter().chain(self.iter());

            // We'll do a lowercase check.
            let lower_c: Vec<char> = c.to_lowercase().collect();
            let lower_c: &[char] = &lower_c;

            if let Some((i, _)) = iter
                .enumerate()
                .skip(self.focus() + 1)
                .find(|&(_, (label, _))| label.to_lowercase().starts_with(lower_c))
            {
                i % self.len()
            } else {
                return EventResult::Ignored;
            }
        };

        self.set_focus(i);
        // Apply modulo in case we have a hit from the chained iterator
        let cb = self.set_selection(i);
        EventResult::Consumed(Some(cb))
    }

    fn on_event_regular(&mut self, event: Event) -> EventResult {
        match event {
            Event::Key(Key::Up) if self.focus() > 0 => self.focus_up(1),
            Event::Key(Key::Down) if self.focus() + 1 < self.items.len() => self.focus_down(1),
            Event::Key(Key::PageUp) => self.focus_up(10),
            Event::Key(Key::PageDown) => self.focus_down(10),
            Event::Key(Key::Home) => self.set_focus(0),
            Event::Key(Key::End) => self.set_focus(self.items.len().saturating_sub(1)),
            Event::Mouse {
                event: MouseEvent::Press(_),
                position,
                offset,
            } if position
                .checked_sub(offset)
                .map(|position| position < self.last_size && position.y < self.len())
                .unwrap_or(false) =>
            {
                self.set_focus(position.y - offset.y)
            }
            Event::Mouse {
                event: MouseEvent::Release(MouseButton::Left),
                position,
                offset,
            } if self.on_submit.is_some()
                && position
                    .checked_sub(offset)
                    .map(|position| position < self.last_size && position.y == self.focus())
                    .unwrap_or(false) =>
            {
                return self.submit();
            }
            Event::Key(Key::Enter) if self.on_submit.is_some() => {
                return self.submit();
            }
            Event::Char(c) if self.autojump => return self.on_char_event(c),
            _ => return EventResult::Ignored,
        }

        EventResult::Consumed(self.make_select_cb())
    }

    /// Returns a callback from selection change.
    fn make_select_cb(&self) -> Option<Callback> {
        self.on_select.clone().and_then(|cb| {
            self.selection()
                .map(|v| Callback::from_fn(move |s| cb(s, &v)))
        })
    }

    fn open_popup(&mut self) -> EventResult {
        if self.items.is_empty() {
            // Nothing to choose from.
            return EventResult::Ignored;
        }
        // Build a shallow menu tree to mimic the items array.
        // TODO: cache it?
        let mut tree = menu::Tree::new();
        let generation = self.popup_state.generation();
        for (i, item) in self.items.iter().enumerate() {
            let focus = Arc::clone(&self.focus);
            let popup_state = Arc::clone(&self.popup_state);
            let on_submit = self.on_submit.as_ref().cloned();
            let value = Arc::clone(&item.value);
            let id = item.id;
            tree.add_leaf(item.label.source(), move |s| {
                if popup_state.generation() == generation {
                    focus.store(i, std::sync::atomic::Ordering::Relaxed);
                    // This pick comes after any from an older menu.
                    popup_state.take_pick();
                } else {
                    // The items changed since the menu was built: `i` may be another item.
                    popup_state.set_pick(id);
                }
                if let Some(ref on_submit) = on_submit {
                    on_submit(s, &value);
                }
            });
        }
        // Let's keep the tree around,
        // the callback will want to use it.
        let tree = Arc::new(tree);

        let focus = self.focus();
        // This is the offset for the label text.
        // We'll want to show the popup so that the text matches.
        // It'll be soo cool.
        let item_length = self.items[focus].label.width();
        let text_offset = self
            .last_size
            .x
            .saturating_sub(self.decorators_width())
            .saturating_sub(item_length)
            / 2
            + self.decorator0_width();
        // The total offset for the window is:
        // * the last absolute offset at which we drew this view
        // * shifted to the right of the text offset
        // * shifted to the top of the focus (so the line matches)
        // * shifted top-left of the border+padding of the popup
        let offset = *self.last_offset.lock().unwrap();
        let offset = offset + (text_offset, 0);
        let offset = offset.saturating_sub((0, focus));
        let offset = offset.saturating_sub((2, 1));

        // And now, we can return the callback that will create the popup.
        EventResult::with_cb(move |s| {
            // The callback will want to work with a fresh Arc
            let tree = Arc::clone(&tree);
            // We'll relativise the absolute position,
            // So that we are locked to the parent view.
            // A nice effect is that window resizes will keep both
            // layers together.
            let current_offset = s
                .screen()
                .layer_offset(LayerPosition::FromFront(0))
                .unwrap_or_else(Vec2::zero);
            let offset = offset.signed() - current_offset;
            // And finally, put the view in view!
            s.screen_mut()
                .add_layer_at(Position::parent(offset), MenuPopup::new(tree).focus(focus));
        })
    }

    // A popup view opens the popup on Enter, and also applies autojump if
    // enabled.
    fn on_event_popup(&mut self, event: Event) -> EventResult {
        match event {
            // TODO: add Left/Right support for quick-switch?
            Event::Key(Key::Enter) => self.open_popup(),
            Event::Mouse {
                event: MouseEvent::Release(MouseButton::Left),
                position,
                offset,
            } if position.fits_in_rect(offset, self.last_size) => self.open_popup(),
            Event::Char(c) if self.autojump => self.on_char_event(c),
            _ => EventResult::Ignored,
        }
    }

    /// Width of the decorators.
    ///
    /// Every decorator from a glyph set is 1 cell wide, so this does not depend on the theme.
    fn decorators_width(&self) -> usize {
        match &self.decorators {
            Some(decorators) => decorators.iter().map(|d| d.width()).sum(),
            None => 2,
        }
    }

    fn decorator0_width(&self) -> usize {
        match &self.decorators {
            Some(decorators) => decorators[0].width(),
            None => 1,
        }
    }
}

impl SelectView<String> {
    /// Convenient method to use the label as value.
    pub fn add_item_str<S: Into<String>>(&mut self, label: S) {
        let label = label.into();
        self.add_item(label.clone(), label);
    }

    /// Convenient method to use the label unstyled text as value.
    pub fn add_item_styled<S: Into<StyledString>>(&mut self, label: S) {
        let label = label.into();

        // Accumulate the content of each span.
        let mut content = String::new();
        for span in label.spans() {
            content.push_str(span.content);
        }

        self.add_item(label, content);
    }

    /// Chainable variant of `add_item_str`.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::SelectView;
    ///
    /// let select_view = SelectView::new()
    ///     .item_str("Paris")
    ///     .item_str("New York")
    ///     .item_str("Tokyo");
    /// ```
    #[must_use]
    pub fn item_str<S: Into<String>>(self, label: S) -> Self {
        self.with(|s| s.add_item_str(label))
    }

    /// Chainable variant of `add_item_styled`.
    #[must_use]
    pub fn item_styled<S: Into<StyledString>>(self, label: S) -> Self {
        self.with(|s| s.add_item_styled(label))
    }

    /// Convenient method to use the label as value.
    pub fn insert_item_str<S>(&mut self, index: usize, label: S)
    where
        S: Into<String>,
    {
        let label = label.into();
        self.insert_item(index, label.clone(), label);
    }

    /// Adds all strings from an iterator.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cursive_core::views::SelectView;
    /// let mut select_view = SelectView::new();
    /// select_view.add_all_str(vec!["a", "b", "c"]);
    /// ```
    pub fn add_all_str<S, I>(&mut self, iter: I)
    where
        S: Into<String>,
        I: IntoIterator<Item = S>,
    {
        for s in iter {
            self.add_item_str(s);
        }
    }

    /// Adds all strings from an iterator.
    ///
    /// Chainable variant.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::SelectView;
    ///
    /// let text = "..."; // Maybe read some config file
    ///
    /// let select_view = SelectView::new().with_all_str(text.lines());
    /// ```
    #[must_use]
    pub fn with_all_str<S, I>(self, iter: I) -> Self
    where
        S: Into<String>,
        I: IntoIterator<Item = S>,
    {
        self.with(|s| s.add_all_str(iter))
    }
}

impl<T: 'static> SelectView<T>
where
    T: Ord,
{
    /// Sort the current items by their natural ordering.
    ///
    /// Note that this does not change the current focus index, which means that the current
    /// selection will likely be changed by the sorting.
    ///
    /// This sort is stable: items that are equal will not be reordered.
    pub fn sort(&mut self) {
        self.items_mut().sort_by(|a, b| a.value.cmp(&b.value));
    }
}

impl<T: 'static + Send + Sync> View for SelectView<T> {
    fn layout_key(&self) -> u64 {
        // The list's version, without building its items: they are built when measured.
        let list = self.source.as_ref().map(|source| source.list.version());
        crate::view::combine_layout_key(
            crate::view::layout_key_seed::<Self>(),
            &(self.version, list),
        )
    }

    fn draw(&self, printer: &Printer) {
        *self.last_offset.lock().unwrap() = printer.offset;

        let focus = self.focus();

        if self.popup {
            // Popup-select only draw the active element.
            // We'll draw the full list in a popup if needed.
            let style = if !(self.enabled && printer.enabled) {
                PaletteStyle::Secondary
            } else if printer.focused {
                PaletteStyle::Highlight
            } else {
                PaletteStyle::Primary
            };

            let available = match printer.size.x.checked_sub(self.decorators_width()) {
                Some(available) => available,
                None => return,
            };

            printer.with_style(style, |printer| {
                let decorator0_width = self.decorator0_width();
                let [left, right] = match &self.decorators {
                    Some([left, right]) => [left.as_str(), right.as_str()],
                    None => printer.theme.glyphs.select_decorators(),
                };
                // Prepare the label background
                printer.print_hline((decorator0_width, 0), available, " ");
                // Draw the decorators
                printer.print((0, 0), left);
                printer.print((decorator0_width + available, 0), right);

                if let Some(label) = self.items.get(focus).map(|item| &item.label) {
                    // And center the text?
                    let offset =
                        decorator0_width + HAlign::Center.get_offset(label.width(), available);

                    printer.print_styled((offset, 0), label);
                }
            });
        } else {
            // Non-popup mode: we always print the entire list.
            let h = self.items.len();
            let offset = self.align.v.get_offset(h, printer.size.y);
            let printer = &printer.offset((0, offset));

            let enabled = self.enabled && printer.enabled;
            let active = printer.focused;

            let regular_style: StyleType = if enabled {
                Style::inherit_parent().into()
            } else {
                PaletteStyle::Secondary.into()
            };

            let highlight_style = if active {
                PaletteStyle::Highlight.into()
            } else if self.inactive_highlight {
                PaletteStyle::HighlightInactive.into()
            } else {
                regular_style
            };

            // Only visible items need drawing (lists can be long).
            let visible = printer.visible_range(crate::direction::Orientation::Vertical);
            for i in visible.start..visible.end.min(self.len()) {
                let style = if i == focus {
                    highlight_style
                } else {
                    regular_style
                };

                printer.offset((0, i)).with_style(style, |printer| {
                    self.draw_item(printer, i);
                });
            }
        }
    }

    fn required_size(&mut self, _: Vec2) -> Vec2 {
        self.catch_up();
        if let Some(s) = self.last_required_size {
            return s;
        }
        // Items here are not compressible.
        // So no matter what the horizontal requirements are,
        // we'll still return our longest item.
        let w = self
            .items
            .iter()
            .map(|item| item.label.width())
            .max()
            .unwrap_or(1);
        let size = if self.popup {
            Vec2::new(w + self.decorators_width(), 1)
        } else {
            let h = self.items.len();

            Vec2::new(w, h)
        };
        self.last_required_size = Some(size);
        size
    }

    fn on_event(&mut self, event: Event) -> EventResult {
        if !self.enabled {
            return EventResult::Ignored;
        }

        if self.popup {
            self.on_event_popup(event)
        } else {
            self.on_event_regular(event)
        }
    }

    fn take_focus(&mut self, source: direction::Direction) -> Result<EventResult, CannotFocus> {
        (self.enabled && !self.items.is_empty())
            .then(|| {
                if !self.popup {
                    match source {
                        direction::Direction::Abs(direction::Absolute::Up) => {
                            self.set_focus(0);
                        }
                        direction::Direction::Abs(direction::Absolute::Down) => {
                            self.set_focus(self.items.len().saturating_sub(1));
                        }
                        _ => (),
                    }
                }
                EventResult::Consumed(None)
            })
            .ok_or(CannotFocus)
    }

    fn layout(&mut self, size: Vec2) {
        self.catch_up();
        self.last_size = size;
    }

    fn important_area(&self, size: Vec2) -> Rect {
        if self.popup {
            // A single row, showing the selected item.
            return Rect::from_size(Vec2::zero(), (size.x, 1));
        }
        self.selected_id()
            .map(|i| Rect::from_size((0, i), (size.x, 1)))
            .unwrap_or_else(|| Rect::from_size(Vec2::zero(), size))
    }
}

impl<T> SelectView<T> {
    // Where the items hold the item that a popup menu picked.
    fn find_pick(&self, pick: ItemId) -> Option<usize> {
        self.items.iter().position(|item| item.id == pick)
    }

    // Selects what a popup menu built for older items picked, if the items still hold it.
    fn apply_pick(&mut self) {
        if let Some(index) = self
            .popup_state
            .take_pick()
            .and_then(|pick| self.find_pick(pick))
        {
            self.focus
                .store(index, std::sync::atomic::Ordering::Relaxed);
        }
    }

    // The items, to change them: the view stops following its list, if any.
    fn items_mut(&mut self) -> &mut Vec<Item<T>> {
        self.apply_pick();
        self.popup_state.items_changed();
        self.source = None;
        self.invalidate();
        &mut self.items
    }

    // Forgets our size: something changed it.
    fn invalidate(&mut self) {
        self.last_required_size = None;
        self.version = crate::view::fresh_layout_key();
    }
}

// The list a `SelectView` follows.
struct ItemsSource<T> {
    list: Box<dyn ItemList<T>>,
    // The version of the list that the view's items were built from.
    shown: Option<Version>,
    // The item selected before the list became empty, to select it again if it comes back.
    emptied: Option<Item<T>>,
}

// A list, with how to build `SelectView` items from it.
trait ItemList<T>: Send + Sync {
    // The current version of the list, without reading it.
    fn version(&self) -> Version;

    // Builds the items of the current list, and finds where to select the item that `previous`
    // selected. An item that keeps its key at its index in `previous` keeps its id, so that open
    // popup menus still find it.
    fn rebuild(&self, previous: Option<Previous<'_, T>>) -> Rebuilt<T>;
}

// The items a view showed before a rebuild, and which one was selected.
struct Previous<'a, T> {
    items: &'a [Item<T>],
    index: usize,
}

// The items built from one version of a list.
struct Rebuilt<T> {
    items: Vec<Item<T>>,
    version: Version,
    // The index to select: 0 when `items` is empty, or when nothing was selected before.
    focus: usize,
}

// A list whose items are told apart by `key` and shown as `label`.
struct KeyedList<L, K, S, KeyFn, LabelFn> {
    list: Derived<L>,
    key: KeyFn,
    label: LabelFn,
    _types: PhantomData<fn() -> (K, S)>,
}

// Where to select, among the items with the keys `keys`, the item that had the key
// `old_keys[selected]`.
//
// If it's gone, selects the closest one of those before it that are still there, else of those
// after it.
fn reselect<K: Eq + Hash>(old_keys: &[K], selected: usize, keys: &[K]) -> usize {
    if keys.is_empty() {
        return 0;
    }
    let key = &old_keys[selected];
    if let Some(index) = keys.iter().position(|other| other == key) {
        return index;
    }

    // A map rather than a scan per item: when a block before the selection goes, the scan
    // would cost the size of the block times that of the list.
    let mut indices = HashMap::with_capacity(keys.len());
    for (index, key) in keys.iter().enumerate() {
        // With duplicate keys, the first one.
        indices.entry(key).or_insert(index);
    }
    let before = old_keys[..selected].iter().rev();
    let after = old_keys[selected + 1..].iter();
    before
        .chain(after)
        .find_map(|key| indices.get(key).copied())
        .unwrap_or_else(|| selected.min(keys.len() - 1))
}

impl<T, L, K, S, KeyFn, LabelFn> ItemList<T> for KeyedList<L, K, S, KeyFn, LabelFn>
where
    T: Clone,
    L: AsRef<[T]> + Send + Sync + 'static,
    K: Eq + Hash,
    S: Into<StyledString>,
    KeyFn: Fn(&T) -> K + Send + Sync,
    LabelFn: Fn(&T) -> S + Send + Sync,
{
    fn version(&self) -> Version {
        self.list.version()
    }

    fn rebuild(&self, previous: Option<Previous<'_, T>>) -> Rebuilt<T> {
        let snapshot = self.list.snapshot();
        let version = snapshot.version();
        let list = snapshot.into_value();
        let mut items: Vec<Item<T>> = L::as_ref(&list)
            .iter()
            .map(|value| Item::new((self.label)(value).into(), value.clone()))
            .collect();
        let Some(previous) = previous else {
            return Rebuilt {
                items,
                version,
                focus: 0,
            };
        };
        let keys: Vec<K> = items.iter().map(|item| (self.key)(&item.value)).collect();
        let old_keys: Vec<K> = previous
            .items
            .iter()
            .map(|item| (self.key)(&item.value))
            .collect();
        let olds = previous.items.iter().zip(&old_keys);
        for ((item, key), (old, old_key)) in items.iter_mut().zip(&keys).zip(olds) {
            if key == old_key {
                item.id = old.id;
            }
        }
        let focus = reselect(&old_keys, previous.index, &keys);
        Rebuilt {
            items,
            version,
            focus,
        }
    }
}

// What a `SelectView` shares with the popup menus that it opens.
struct PopupState {
    // Changes whenever the items change: from then on, menus built before can't select by
    // index, and select by item id instead.
    generation: AtomicUsize,
    // The id of the item that such a menu picked last, for the view to select, or 0.
    stale_pick: AtomicU64,
}

impl PopupState {
    fn new() -> Arc<Self> {
        Arc::new(PopupState {
            generation: AtomicUsize::new(0),
            stale_pick: AtomicU64::new(0),
        })
    }

    fn generation(&self) -> usize {
        self.generation.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn items_changed(&self) {
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn pick(&self) -> Option<ItemId> {
        let id = self.stale_pick.load(std::sync::atomic::Ordering::Relaxed);
        NonZeroU64::new(id).map(ItemId)
    }

    fn set_pick(&self, pick: ItemId) {
        self.stale_pick
            .store(pick.0.get(), std::sync::atomic::Ordering::Relaxed);
    }

    fn take_pick(&self) -> Option<ItemId> {
        let id = self
            .stale_pick
            .swap(0, std::sync::atomic::Ordering::Relaxed);
        NonZeroU64::new(id).map(ItemId)
    }
}

// We wrap each value in a `Arc` and add a label
struct Item<T> {
    label: StyledString,
    value: Arc<T>,
    id: ItemId,
}

// Identifies an item, also when it changes in place: a popup menu finds its pick with it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ItemId(NonZeroU64);

// The id of the next item that any `SelectView` builds.
static NEXT_ITEM_ID: AtomicU64 = AtomicU64::new(1);

impl<T> Item<T> {
    fn new(label: StyledString, value: T) -> Self {
        let value = Arc::new(value);
        let id = NEXT_ITEM_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let id = ItemId(NonZeroU64::new(id).expect("item ids start at 1, and don't wrap around"));
        Item { label, value, id }
    }
}

#[crate::blueprint(SelectView::<String>::new())]
struct Blueprint {
    autojump: Option<bool>,
    popup: Option<bool>,

    on_select: Option<_>,

    #[blueprint(foreach = add_item_str)]
    items: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_first_item_selects_it() {
        let mut view = SelectView::new();
        view.insert_item(0, "First", 1);

        assert_eq!(view.selected_id(), Some(0));
        assert_eq!(view.selection().as_deref(), Some(&1));
    }

    #[test]
    fn insert_item_preserves_the_existing_selection() {
        let mut view = SelectView::new().item("Selected", 1);
        view.insert_item(0, "Before", 2);
        view.insert_item(2, "After", 3);

        assert_eq!(view.selected_id(), Some(1));
        assert_eq!(view.selection().as_deref(), Some(&1));
    }

    #[test]
    fn select_view_sorting() {
        // We add items in no particular order, from going by their label.
        let mut view = SelectView::new();
        view.add_item_str("Y");
        view.add_item_str("Z");
        view.add_item_str("X");

        // Then sorting the list...
        view.sort_by_label();

        // ... should observe the items in sorted order.
        // And focus is NOT changed by the sorting, so the first item is "X".
        assert_eq!(view.selection(), Some(Arc::new(String::from("X"))));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(String::from("Y"))));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(String::from("Z"))));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(String::from("Z"))));
    }

    #[test]
    fn select_view_sorting_with_comparator() {
        // We add items in no particular order, from going by their value.
        let mut view = SelectView::new();
        view.add_item("Y", 2);
        view.add_item("Z", 1);
        view.add_item("X", 3);

        // Then sorting the list...
        view.sort_by(|a, b| a.cmp(b));

        // ... should observe the items in sorted order.
        // And focus is NOT changed by the sorting, so the first item is "X".
        assert_eq!(view.selection(), Some(Arc::new(1)));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(2)));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(3)));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(3)));
    }

    #[test]
    fn select_view_sorting_by_key() {
        // We add items in no particular order, from going by their key value.
        #[derive(Eq, PartialEq, Debug)]
        struct MyStruct {
            key: i32,
        }

        let mut view = SelectView::new();
        view.add_item("Y", MyStruct { key: 2 });
        view.add_item("Z", MyStruct { key: 1 });
        view.add_item("X", MyStruct { key: 3 });

        // Then sorting the list...
        view.sort_by_key(|s| s.key);

        // ... should observe the items in sorted order.
        // And focus is NOT changed by the sorting, so the first item is "X".
        assert_eq!(view.selection(), Some(Arc::new(MyStruct { key: 1 })));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(MyStruct { key: 2 })));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(MyStruct { key: 3 })));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(MyStruct { key: 3 })));
    }

    #[test]
    fn enter_on_an_empty_popup_does_nothing() {
        let mut view = SelectView::new().item_str("a").popup();
        view.clear();
        assert!(matches!(
            view.on_event(Event::Key(Key::Enter)),
            EventResult::Ignored
        ));
    }

    #[test]
    fn select_view_sorting_orderable_items() {
        // We add items in no particular order, from going by their value.
        let mut view = SelectView::new();
        view.add_item("Y", 2);
        view.add_item("Z", 1);
        view.add_item("X", 3);

        // Then sorting the list...
        view.sort();

        // ... should observe the items in sorted order.
        // And focus is NOT changed by the sorting, so the first item is "X".
        assert_eq!(view.selection(), Some(Arc::new(1)));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(2)));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(3)));
        view.on_event(Event::Key(Key::Down));
        assert_eq!(view.selection(), Some(Arc::new(3)));
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;
    use crate::utils::shared::Shared;
    use crate::view::Nameable;
    use std::sync::atomic::AtomicUsize;

    #[derive(Clone, Debug, PartialEq)]
    struct Row {
        id: u32,
        name: String,
    }

    fn rows(ids: impl IntoIterator<Item = u32>) -> Vec<Row> {
        ids.into_iter()
            .map(|id| Row {
                id,
                name: format!("row {id}"),
            })
            .collect()
    }

    fn following(list: &Shared<Vec<Row>>) -> SelectView<Row> {
        SelectView::new().items_source(list, |row| row.id, |row| row.name.clone())
    }

    fn selected_id(view: &SelectView<Row>) -> Option<u32> {
        view.selection().map(|row| row.id)
    }

    const SIZE: Vec2 = Vec2::new(10, 10);

    #[test]
    fn the_selected_item_stays_selected_across_a_sort_and_a_filter() {
        let list = Shared::new(rows([1, 2, 3, 4]));
        let mut view = following(&list).selected(2);
        assert_eq!(selected_id(&view), Some(3));

        list.set(rows([4, 3, 2, 1]));
        view.layout(SIZE);
        assert_eq!(selected_id(&view), Some(3));

        list.set(rows([3, 1]));
        view.layout(SIZE);
        assert_eq!(selected_id(&view), Some(3));
        assert_eq!(view.selected_id(), Some(0));
    }

    #[test]
    fn a_removed_selected_item_passes_the_selection_to_the_closest_one_before_it() {
        let list = Shared::new(rows([1, 2, 3, 4, 5]));
        let mut view = following(&list).selected(3);

        // 3 came before 4, but is gone too.
        list.set(rows([0, 1, 2, 5]));
        view.layout(SIZE);
        assert_eq!(selected_id(&view), Some(2));

        // Nothing that came before 2 is left.
        list.set(rows([5, 6]));
        view.layout(SIZE);
        assert_eq!(selected_id(&view), Some(5));
    }

    #[test]
    fn a_list_that_empties_and_fills_again_keeps_its_selection() {
        let list = Shared::new(rows([1, 2, 3]));
        let mut view = following(&list).selected(1);

        list.set(Vec::new());
        view.layout(SIZE);
        assert_eq!(selected_id(&view), None);

        list.set(rows([0, 1, 2, 3]));
        view.layout(SIZE);
        assert_eq!(selected_id(&view), Some(2));
    }

    #[test]
    fn with_duplicate_keys_the_selection_goes_to_the_first_match() {
        let list = Shared::new(rows([2, 1, 2]));
        let mut view = following(&list).selected(2);

        list.set(rows([0, 2, 1, 2]));
        view.layout(SIZE);
        assert_eq!(view.selected_id(), Some(1));
    }

    #[test]
    fn items_are_only_rebuilt_when_the_list_changes() {
        let labels = Arc::new(AtomicUsize::new(0));
        let list = Shared::new(rows([1, 2, 3]));
        let mut view = SelectView::new().items_source(&list, |row: &Row| row.id, {
            let labels = Arc::clone(&labels);
            move |row: &Row| {
                labels.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                row.name.clone()
            }
        });
        let label_count = || labels.load(std::sync::atomic::Ordering::Relaxed);
        // Built right away.
        assert_eq!(view.len(), 3);
        assert_eq!(label_count(), 3);

        let key = view.layout_key();
        view.required_size(SIZE);
        view.layout(SIZE);
        assert_eq!(label_count(), 3);
        assert_eq!(view.layout_key(), key);

        list.update(|rows| rows.pop());
        assert_ne!(view.layout_key(), key);
        assert_eq!(view.required_size(SIZE), Vec2::new(5, 2));
        assert_eq!(label_count(), 5);
    }

    #[test]
    fn following_another_list_changes_the_layout_key() {
        let list = Shared::new(rows([1, 2, 3]));
        let mut view = following(&list);
        let key = view.layout_key();
        view.set_items_source(&list, |row| row.id, |row| format!("a longer {}", row.name));
        assert_ne!(view.layout_key(), key);
    }

    #[test]
    fn a_list_change_that_moves_the_selection_does_not_run_on_select() {
        let list = Shared::new(rows([1, 2, 3]));
        let mut siv = Cursive::new();
        let runs = Arc::new(AtomicUsize::new(0));
        siv.add_layer(following(&list).selected(1).on_select({
            let runs = Arc::clone(&runs);
            move |_, _| {
                runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }));
        siv.layout(SIZE);

        list.set(rows([1, 3]));
        siv.layout(SIZE);
        while siv.process_callback() {}
        assert_eq!(runs.load(std::sync::atomic::Ordering::Relaxed), 0);
    }

    #[test]
    fn changing_the_items_from_the_view_stops_following_the_list() {
        let list = Shared::new(rows([1, 2]));
        let mut view = following(&list);

        view.add_item("five", rows([5]).remove(0));
        list.set(rows([3]));
        view.layout(SIZE);
        let ids: Vec<u32> = view.iter().map(|(_, row)| row.id).collect();
        assert_eq!(ids, [1, 2, 5]);
    }

    // What `on_submit` got, and what the view selected when it ran.
    #[derive(Debug, PartialEq)]
    struct Submit {
        picked: u32,
        selected: Option<u32>,
    }

    type Submits = Arc<Mutex<Vec<Submit>>>;

    // `view` as a popup, recording its submits, in a `Cursive` with its menu open.
    fn open_popup(view: SelectView<Row>) -> (Cursive, Submits) {
        let submits = Submits::default();
        let mut siv = Cursive::new();
        siv.add_layer(
            view.popup()
                .autojump()
                .on_submit({
                    let submits = Arc::clone(&submits);
                    move |siv, row: &Row| {
                        let selected = selected_in(siv);
                        submits.lock().unwrap().push(Submit {
                            picked: row.id,
                            selected,
                        });
                    }
                })
                .with_name("list"),
        );
        siv.layout(SIZE);
        siv.on_event(Event::Key(Key::Enter));
        siv.layout(SIZE);
        (siv, submits)
    }

    // Picks the `index`-th entry of the open menu.
    fn pick(siv: &mut Cursive, index: usize) {
        for _ in 0..index {
            siv.on_event(Event::Key(Key::Down));
        }
        siv.on_event(Event::Key(Key::Enter));
    }

    fn selected_in(siv: &mut Cursive) -> Option<u32> {
        siv.call_on_name("list", |view: &mut SelectView<Row>| selected_id(view))
            .unwrap()
    }

    fn with_list(siv: &mut Cursive, f: impl FnOnce(&mut SelectView<Row>)) {
        siv.call_on_name("list", f).unwrap();
    }

    #[test]
    fn a_popup_pick_that_the_list_dropped_keeps_the_selection() {
        let list = Shared::new(rows(0..5));
        let (mut siv, _) = open_popup(following(&list));
        list.set(rows(0..2));
        siv.layout(SIZE);

        // "row 4".
        pick(&mut siv, 4);
        siv.layout(SIZE);
        assert_eq!(selected_in(&mut siv), Some(0));
        // The menu opens again.
        siv.on_event(Event::Key(Key::Enter));
    }

    // Inserts "row 9" above the items of the view.
    fn insert_above(siv: &mut Cursive) {
        with_list(siv, |view| {
            view.insert_item(0, "row 9", rows([9]).remove(0))
        });
        siv.layout(SIZE);
    }

    #[test]
    fn a_popup_menu_opened_before_an_insertion_selects_what_it_showed() {
        let (mut siv, submits) = open_popup(plain());
        insert_above(&mut siv);

        // "row 2".
        pick(&mut siv, 2);
        assert_eq!(
            *submits.lock().unwrap(),
            [Submit {
                picked: 2,
                selected: Some(2)
            }]
        );
        siv.layout(SIZE);
        assert_eq!(selected_in(&mut siv), Some(2));
    }

    #[test]
    fn a_popup_menu_stays_valid_when_its_list_grows_at_the_end() {
        let list = Shared::new(rows(0..5));
        let (mut siv, _) = open_popup(following(&list));
        list.update(|rows| {
            rows.push(Row {
                id: 5,
                name: String::from("row 5"),
            })
        });
        siv.layout(SIZE);

        // "row 2".
        pick(&mut siv, 2);
        siv.layout(SIZE);
        assert_eq!(selected_in(&mut siv), Some(2));
    }

    #[test]
    fn a_popup_pick_of_an_item_that_its_list_moved_selects_nothing() {
        let list = Shared::new(rows(0..5));
        let (mut siv, _) = open_popup(following(&list));
        list.set(rows([9, 0, 1, 2, 3, 4]));
        siv.layout(SIZE);

        // "row 2", whose index changed.
        pick(&mut siv, 2);
        siv.layout(SIZE);
        assert_eq!(selected_in(&mut siv), Some(0));
    }

    // A plain view of rows 0 to 4.
    fn plain() -> SelectView<Row> {
        let mut view = SelectView::new();
        for row in rows(0..5) {
            view.add_item(row.name.clone(), row);
        }
        view
    }

    #[test]
    fn a_popup_pick_after_items_changed_in_place_selects_what_it_showed() {
        let (mut siv, _) = open_popup(plain());
        with_list(&mut siv, |view| {
            for (label, _) in view.iter_mut() {
                *label = StyledString::plain(format!("{} *", label.source()));
            }
        });
        siv.layout(SIZE);

        // "row 2".
        pick(&mut siv, 2);
        siv.layout(SIZE);
        assert_eq!(selected_in(&mut siv), Some(2));
    }

    #[test]
    fn the_last_popup_pick_wins() {
        let (mut siv, _) = open_popup(plain());
        insert_above(&mut siv);

        // "row 2" from the menu built before the insertion, then "row 3" from a new one.
        pick(&mut siv, 2);
        siv.on_event(Event::Key(Key::Enter));
        pick(&mut siv, 1);
        assert_eq!(selected_in(&mut siv), Some(3));
        siv.layout(SIZE);
        assert_eq!(selected_in(&mut siv), Some(3));
    }

    #[test]
    fn a_selection_made_after_a_popup_pick_wins() {
        let (mut siv, _) = open_popup(plain());
        insert_above(&mut siv);

        pick(&mut siv, 2);
        with_list(&mut siv, |view| {
            view.set_selection(5);
        });
        siv.layout(SIZE);
        assert_eq!(selected_in(&mut siv), Some(4));
    }

    #[test]
    fn events_after_a_popup_pick_start_from_the_picked_item() {
        let (mut siv, _) = open_popup(plain());
        insert_above(&mut siv);

        // "row 2", then autojump to the next item starting with 'r'.
        pick(&mut siv, 2);
        siv.on_event(Event::Char('r'));
        siv.layout(SIZE);
        assert_eq!(selected_in(&mut siv), Some(3));
    }

    #[test]
    fn removing_a_picked_item_selects_its_neighbour() {
        let (mut siv, _) = open_popup(plain());
        insert_above(&mut siv);

        // "row 2", at index 3.
        pick(&mut siv, 2);
        with_list(&mut siv, |view| {
            view.remove_item(3);
        });
        siv.layout(SIZE);
        assert_eq!(selected_in(&mut siv), Some(1));
    }

    #[test]
    fn a_list_can_be_a_shared_slice() {
        let list: Shared<Arc<[Row]>> = Shared::new(rows(0..5).into());
        let mut view = SelectView::new()
            .items_source(&list, |row| row.id, |row| row.name.clone())
            .selected(2);
        list.set(rows([9, 0, 1, 2]).into());
        view.layout(SIZE);
        assert_eq!(selected_id(&view), Some(2));
    }

    #[test]
    fn a_popup_pick_survives_label_edits_after_an_append() {
        let (mut siv, _) = open_popup(plain());
        with_list(&mut siv, |view| {
            view.add_item("row 5", rows([5]).remove(0));
            for (label, _) in view.iter_mut() {
                *label = StyledString::plain(label.source().to_uppercase());
            }
        });
        siv.layout(SIZE);

        // "row 2".
        pick(&mut siv, 2);
        siv.layout(SIZE);
        assert_eq!(selected_in(&mut siv), Some(2));
    }

    #[test]
    fn following_a_list_ignores_the_rows_that_were_there() {
        // A placeholder, which the key function of the list can't read.
        let mut view = SelectView::new().item("Loading...", None);
        let list = Shared::new(vec![Some(1u32), Some(2)]);
        view.set_items_source(&list, |id| id.unwrap(), |id| id.unwrap().to_string());
        list.set(vec![Some(2), Some(1)]);
        view.layout(SIZE);
        assert_eq!(view.selection().as_deref(), Some(&Some(1)));
    }

    #[test]
    fn following_a_list_that_starts_empty_ignores_the_rows_that_were_there() {
        // A placeholder, which the key function of the list can't read.
        let mut view = SelectView::new().item("Loading...", None);
        let list: Shared<Vec<Option<u32>>> = Shared::new(Vec::new());
        view.set_items_source(&list, |id| id.unwrap(), |id| id.unwrap().to_string());
        list.set(vec![Some(1), Some(2)]);
        view.layout(SIZE);
        assert_eq!(view.selection().as_deref(), Some(&Some(1)));
    }

    #[test]
    fn a_row_that_was_there_does_not_pick_the_selection() {
        let mut view = SelectView::new().item("Loading...", 7u32);
        let list: Shared<Vec<u32>> = Shared::new(Vec::new());
        view.set_items_source(&list, |id| *id, |id| id.to_string());
        list.set(vec![1, 2, 7]);
        view.layout(SIZE);
        assert_eq!(view.selection().as_deref(), Some(&1));
    }

    #[test]
    fn following_another_list_that_is_empty_forgets_the_selection() {
        let first = Shared::new(rows([1, 2, 3]));
        let mut view = following(&first).selected(1);
        let second = Shared::new(Vec::new());
        view.set_items_source(&second, |row| row.id, |row| row.name.clone());
        second.set(rows([1, 2, 3]));
        view.layout(SIZE);
        assert_eq!(selected_id(&view), Some(1));
    }

    #[test]
    fn a_rebuild_calls_the_key_function_at_most_twice_per_item() {
        let calls = Arc::new(AtomicUsize::new(0));
        let list = Shared::new(rows(0..10));
        let counted = Arc::clone(&calls);
        let mut view = SelectView::new().items_source(
            &list,
            move |row| {
                counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                row.id
            },
            |row| row.name.clone(),
        );
        calls.store(0, std::sync::atomic::Ordering::Relaxed);

        // The selected row moves to the end.
        list.set(rows((0..10).rev()));
        view.layout(SIZE);
        assert!(calls.load(std::sync::atomic::Ordering::Relaxed) <= 2 * 10);
        assert_eq!(selected_id(&view), Some(0));

        // The selected row and all the others are gone.
        calls.store(0, std::sync::atomic::Ordering::Relaxed);
        list.set(rows(100..110));
        view.layout(SIZE);
        assert!(calls.load(std::sync::atomic::Ordering::Relaxed) <= 2 * 10);
    }

    #[test]
    fn a_failed_get_item_mut_keeps_following_the_list() {
        let list = Shared::new(rows([1, 2]));
        let mut view = following(&list);
        let selected = view.selection();
        assert!(view.get_item_mut(0).is_none());
        drop(selected);

        list.set(rows([3]));
        view.layout(SIZE);
        assert_eq!(selected_id(&view), Some(3));
    }

    #[test]
    fn with_duplicate_keys_the_first_match_wins_over_the_same_index() {
        let list = Shared::new(rows([0, 1]));
        let mut view = following(&list).selected(1);
        list.set(rows([1, 1]));
        view.layout(SIZE);
        assert_eq!(view.selected_id(), Some(0));
    }

    // A view following `list`, which a background thread writes once while the view is measured.
    struct WrittenWhileMeasured {
        view: SelectView<Row>,
        list: Shared<Vec<Row>>,
        next: Option<Vec<Row>>,
    }

    impl View for WrittenWhileMeasured {
        fn draw(&self, printer: &Printer) {
            self.view.draw(printer);
        }

        fn layout_key(&self) -> u64 {
            self.view.layout_key()
        }

        fn layout(&mut self, size: Vec2) {
            self.view.layout(size);
        }

        fn required_size(&mut self, constraint: Vec2) -> Vec2 {
            let size = self.view.required_size(constraint);
            if let Some(next) = self.next.take() {
                self.list.set(next);
            }
            size
        }
    }

    #[test]
    fn a_scroll_view_measures_a_list_written_while_it_was_measured() {
        let list = Shared::new(rows(0..3));
        let mut view = crate::views::ScrollView::new(WrittenWhileMeasured {
            view: following(&list),
            list: list.clone(),
            next: Some(rows(0..20)),
        });
        view.layout(SIZE);

        // The next refresh, which the write triggers: all 20 rows can be scrolled to.
        view.layout(SIZE);
        assert_eq!(view.inner_size().y, 20);
    }
}

use crate::builder::{Config, Context, Error, Resolvable};
use crate::{
    Cursive, Printer, Vec2,
    direction::Direction,
    event::{Event, EventResult, Key, MouseButton, MouseEvent},
    style::PaletteStyle,
    utils::{
        markup::StyledString,
        shared::{Version, Writable},
    },
    view::{CannotFocus, View},
    views::shared_write::SharedSelection,
};
use std::any::Any;
use std::any::TypeId;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

type Callback<T> = dyn Fn(&mut Cursive, &T) + Send + Sync;

// Maps keys (strings) to RadioGroup<T> (wrapped in a Box<Any>).
// So with a key: &str and a concrete T, we can get the matching `RadioGroup<T>`, or create one.
//
// TODO: should we use thread local instead of a static mutex?

static GROUPS: Mutex<BTreeMap<(String, TypeId), Box<dyn Any + Send + Sync>>> =
    Mutex::new(BTreeMap::new());

struct SharedState<T> {
    // The button selected last, even if `shared` has another value since.
    selection: usize,
    values: Vec<Arc<T>>,

    on_change: Option<Arc<Callback<T>>>,

    // Set with `set_shared_selection`.
    shared: Option<SharedSelection<T>>,
    // The last result of `shown_id` with a shared selection: each button asks when drawn.
    shown: Cell<Option<Shown>>,
}

// The button shown as selected, if any, for a state of the group.
#[derive(Clone, Copy)]
struct Shown {
    state: ShownState,
    id: Option<usize>,
}

// What the button shown as selected depends on.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ShownState {
    version: Version,
    selection: usize,
    buttons: usize,
}

impl<T: Send + Sync + 'static> SharedState<T> {
    pub fn selection(&self) -> Arc<T> {
        match &self.shared {
            Some(shared) => shared.value().get(),
            None => Arc::clone(&self.values[self.selection]),
        }
    }

    // The button that shows as selected, if any: with a shared selection, the one selected last
    // if it has the shared value, or else the first that has it.
    fn shown_id(&self) -> Option<usize> {
        let Some(shared) = &self.shared else {
            return Some(self.selection);
        };
        let snapshot = shared.value().snapshot();
        let state = ShownState {
            version: snapshot.version(),
            selection: self.selection,
            buttons: self.values.len(),
        };
        if let Some(shown) = self.shown.get()
            && shown.state == state
        {
            return shown.id;
        }
        let matches = |id: &usize| shared.matches(&self.values[*id], snapshot.value());
        let id = Some(self.selection)
            .filter(|id| *id < self.values.len() && matches(id))
            .or_else(|| (0..self.values.len()).find(matches));
        self.shown.set(Some(Shown { state, id }));
        id
    }

    fn selected_id(&self) -> usize {
        self.shown_id().unwrap_or(self.selection)
    }

    fn is_selected(&self, id: usize) -> bool {
        self.shown_id() == Some(id)
    }

    fn select(&mut self, id: usize) {
        self.selection = id;
        if let Some(shared) = &self.shared {
            shared.select(&self.values[id]);
        }
    }
}

/// Group to coordinate multiple radio buttons.
///
/// A `RadioGroup` is used to create and manage [`RadioButton`]s.
///
/// A `RadioGroup` can be cloned; it will keep pointing to the same group.
pub struct RadioGroup<T> {
    // Given to every child button
    state: Arc<parking_lot::Mutex<SharedState<T>>>,
}

// We have to manually implement Clone.
// Using derive(Clone) would add am unwanted `T: Clone` where-clause.
impl<T> Clone for RadioGroup<T> {
    fn clone(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
        }
    }
}

impl<T: 'static + Send + Sync> Default for RadioGroup<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: 'static + Send + Sync> RadioGroup<T> {
    /// Creates an empty group for radio buttons.
    pub fn new() -> Self {
        RadioGroup {
            state: Arc::new(parking_lot::Mutex::new(SharedState {
                selection: 0,
                values: Vec::new(),
                on_change: None,
                shared: None,
                shown: Cell::new(None),
            })),
        }
    }

    /// Get a global group based on a key and `T` type.
    pub fn global<S: Into<String>>(key: S) -> Self {
        Self::with_global(key, |group| group.clone())
    }

    /// Run a closure on a radio group from a global pool.
    ///
    /// If none exist with the given type `T` and `key`, a new one will be created.
    pub fn with_global<F, R, S: Into<String>>(key: S, f: F) -> R
    where
        F: FnOnce(&mut RadioGroup<T>) -> R,
    {
        let type_id = TypeId::of::<T>();

        let mut groups = GROUPS.lock().unwrap();

        let group = groups
            .entry((key.into(), type_id))
            .or_insert(Box::new(RadioGroup::<T>::new()));

        // Because we key by TypeId we _know_ it'll be the correct type.
        let group = group.downcast_mut().unwrap();

        f(group)
    }

    /// Adds a new button to the group.
    ///
    /// The button will display `label` next to it, and will embed `value`.
    pub fn button<S: Into<StyledString>>(&mut self, value: T, label: S) -> RadioButton<T> {
        let mut state = self.state.lock();
        let count = state.values.len();
        state.values.push(Arc::new(value));
        RadioButton::new(Arc::clone(&self.state), count, label.into())
    }

    /// Returns the id of the selected button.
    ///
    /// Buttons are indexed in the order they are created, starting from 0.
    ///
    /// With a [shared selection](Self::set_shared_selection) that no button has the value of,
    /// this is the button selected last.
    pub fn selected_id(&self) -> usize {
        self.state.lock().selected_id()
    }

    /// Returns the value associated with the selected button.
    ///
    /// With a [shared selection](Self::set_shared_selection), this is its current value.
    ///
    /// # Panics
    ///
    /// If the group is empty (no button) and has no shared selection.
    pub fn selection(&self) -> Arc<T> {
        self.state.lock().selection()
    }

    /// Sets a callback to be used when the selection changes.
    pub fn set_on_change<F: 'static + Fn(&mut Cursive, &T) + Send + Sync>(&mut self, on_change: F) {
        self.state.lock().on_change = Some(Arc::new(on_change));
    }

    /// Sets a callback to be used when the selection changes.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn on_change<F: 'static + Fn(&mut Cursive, &T) + Send + Sync>(self, on_change: F) -> Self {
        // We need .with for the thread local, so we can't import the With trait...
        crate::With::with(self, |s| s.set_on_change(on_change))
    }

    /// Shares the selection of this group with `selection`: a [`Shared`] value, or a part of one
    /// (see [`Shared::lens`]).
    ///
    /// Selecting a button sets `selection` to a copy of its value. Changing `selection` from
    /// anywhere, including other threads, selects the button with an equal value at the next
    /// refresh, which the change triggers (see [`shared`](crate::utils::shared)). While no
    /// button has that value, none shows as selected; when several have it, the one selected last
    /// does, or else the first. Only selections made from a button run the
    /// `on_change` callback.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::utils::shared::Shared;
    /// use cursive_core::views::{LinearLayout, RadioGroup};
    ///
    /// #[derive(Clone, Copy, PartialEq)]
    /// enum Auth {
    ///     Anonymous,
    ///     Password,
    /// }
    ///
    /// let auth = Shared::new(Auth::Password);
    /// let mut group = RadioGroup::new().shared_selection(auth.clone());
    /// let buttons = LinearLayout::vertical()
    ///     .child(group.button(Auth::Anonymous, "Anonymous"))
    ///     .child(group.button(Auth::Password, "Password"));
    ///
    /// // Later, from anywhere: "Anonymous" shows as selected.
    /// auth.set(Auth::Anonymous);
    /// ```
    ///
    /// [`Shared`]: crate::utils::shared::Shared
    /// [`Shared::lens`]: crate::utils::shared::Shared::lens
    pub fn set_shared_selection<W>(&mut self, selection: W)
    where
        W: Into<Writable<T>>,
        T: PartialEq + Clone,
    {
        let mut state = self.state.lock();
        state.shared = Some(SharedSelection::new(selection.into()));
        state.shown.set(None);
    }

    /// Shares the selection of this group with `selection`.
    ///
    /// Chainable variant of [`set_shared_selection`](Self::set_shared_selection).
    #[must_use]
    pub fn shared_selection<W>(self, selection: W) -> Self
    where
        W: Into<Writable<T>>,
        T: PartialEq + Clone,
    {
        crate::With::with(self, |s| s.set_shared_selection(selection))
    }

    /// Returns the value that the selection of this group is shared with, if any.
    ///
    /// Unlike the views that share a value by default, such as a
    /// [`Checkbox`](crate::views::Checkbox), a group has none until
    /// [`set_shared_selection`](Self::set_shared_selection) is called: an empty group has no
    /// value to start from, and the values need not be `PartialEq` and `Clone` otherwise.
    pub fn get_shared_selection(&self) -> Option<Writable<T>> {
        let state = self.state.lock();
        state.shared.as_ref().map(|shared| shared.value().clone())
    }

    /// Stops sharing the selection: see [`set_shared_selection`](Self::set_shared_selection).
    ///
    /// The selected button stays selected.
    pub fn clear_shared_selection(&mut self) {
        let mut state = self.state.lock();
        state.selection = state.selected_id();
        state.shared = None;
    }
}

impl RadioGroup<String> {
    /// Adds a button, using the label itself as value.
    pub fn button_str<S: Into<String>>(&mut self, text: S) -> RadioButton<String> {
        let text = text.into();
        self.button(text.clone(), text)
    }
}

impl RadioButton<String> {
    /// Create a new button on the global group pool.
    ///
    /// Uses the label itself as value.
    ///
    /// If no group exist for the given `key` and type `T`, one will be created.
    pub fn global_str<S: Into<String>>(key: &str, text: S) -> Self {
        RadioGroup::with_global(key, move |group| group.button_str(text))
    }
}
/// Variant of `Checkbox` arranged in group.
///
/// `RadioButton`s are managed by a [`RadioGroup`]. A single group can contain
/// several radio buttons, but only one button per group can be active at a
/// time.
///
/// `RadioButton`s are not created directly, but through
/// [`RadioGroup::button`].
pub struct RadioButton<T> {
    state: Arc<parking_lot::Mutex<SharedState<T>>>,
    id: usize,
    enabled: bool,
    label: StyledString,
}

impl<T: 'static + Send + Sync> RadioButton<T> {
    impl_enabled!(self.enabled);

    fn new(state: Arc<parking_lot::Mutex<SharedState<T>>>, id: usize, label: StyledString) -> Self {
        RadioButton {
            state,
            id,
            enabled: true,
            label,
        }
    }

    /// Create a new button on the global group pool.
    ///
    /// If no group exist for the given `key` and type `T`, one will be created.
    pub fn global<S: Into<StyledString>>(key: &str, value: T, label: S) -> Self {
        RadioGroup::with_global(key, move |group| group.button(value, label))
    }

    /// Returns `true` if this button is selected.
    pub fn is_selected(&self) -> bool {
        self.state.lock().is_selected(self.id)
    }

    /// Selects this button, un-selecting any other in the same group.
    pub fn select(&mut self) -> EventResult {
        let mut state = self.state.lock();
        state.select(self.id);
        if let Some(ref on_change) = state.on_change {
            let on_change = Arc::clone(on_change);
            let value = state.selection();
            EventResult::with_cb(move |s| on_change(s, &value))
        } else {
            EventResult::Consumed(None)
        }
    }

    /// Selects this button, un-selecting any other in the same group.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn selected(self) -> Self {
        crate::With::with(self, |s| {
            // Ignore the potential callback here
            s.select();
        })
    }

    fn draw_internal(&self, printer: &Printer) {
        printer.print((0, 0), "( )");
        if self.is_selected() {
            printer.print((1, 0), printer.theme.glyphs.radio_mark());
        }

        if !self.label.is_empty() {
            // We want the space to be highlighted if focused
            printer.print((3, 0), " ");
            printer.print_styled((4, 0), &self.label);
        }
    }

    fn req_size(&self) -> Vec2 {
        if self.label.is_empty() {
            Vec2::new(3, 1)
        } else {
            Vec2::new(3 + 1 + self.label.width(), 1)
        }
    }

    /// Build a button from a radio group.
    ///
    /// Equivalent to `group.button(value, label)`
    pub fn from_group<S: Into<String>>(group: &mut RadioGroup<T>, value: T, label: S) -> Self {
        group.button(value, label)
    }
}

impl RadioButton<String> {
    /// Build a button from a radio group.
    ///
    /// Equivalent to `group.button_str(label)`
    pub fn from_group_str<S: Into<String>>(group: &mut RadioGroup<String>, label: S) -> Self {
        group.button_str(label)
    }
}

impl<T: 'static + Send + Sync> View for RadioButton<T> {
    fn layout_key(&self) -> u64 {
        crate::view::combine_layout_key(crate::view::layout_key_seed::<Self>(), &self.label.width())
    }

    fn required_size(&mut self, _: Vec2) -> Vec2 {
        self.req_size()
    }

    fn take_focus(&mut self, _: Direction) -> Result<EventResult, CannotFocus> {
        self.enabled.then(EventResult::consumed).ok_or(CannotFocus)
    }

    fn draw(&self, printer: &Printer) {
        if self.enabled && printer.enabled {
            printer.with_selection(printer.focused, |printer| self.draw_internal(printer));
        } else {
            printer.with_style(PaletteStyle::Secondary, |printer| {
                self.draw_internal(printer)
            });
        }
    }

    fn on_event(&mut self, event: Event) -> EventResult {
        if !self.enabled {
            return EventResult::Ignored;
        }

        match event {
            Event::Key(Key::Enter) | Event::Char(' ') => self.select(),
            Event::Mouse {
                event: MouseEvent::Release(MouseButton::Left),
                position,
                offset,
            } if position.fits_in_rect(offset, self.req_size()) => self.select(),
            _ => EventResult::Ignored,
        }
    }
}

impl Resolvable for RadioGroup<String> {
    fn from_config(config: &Config, context: &Context) -> Result<Self, Error> {
        let name: String = context.resolve(config)?;

        Ok(Self::global(name))
    }
}

#[crate::blueprint(RadioButton::from_group_str(&mut group, label))]
struct Blueprint {
    group: RadioGroup<String>,
    label: String,
}

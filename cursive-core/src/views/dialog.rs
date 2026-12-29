use crate::{
    Cursive, Printer, Vec2, With,
    align::*,
    direction::{Absolute, Direction, Orientation, Relative},
    event::{AnyCb, Event, EventResult, Key, WheelPosition},
    rect::Rect,
    style::PaletteStyle,
    utils::markup::StyledString,
    view::{CannotFocus, IntoBoxedView, Margins, Selector, View, ViewNotFound},
    views::{
        BoxedView, Button, DummyView, LastSizeView, TextView,
        child_focus::{ChildFocus, needs_focus},
    },
};
use parking_lot::Mutex;
use std::cmp::{max, min};

/// Identifies currently focused element in [`Dialog`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DialogFocus {
    /// Content element focused
    Content,
    /// One of buttons focused
    Button(usize),
}

/// `content`, or `{Button: 0}` for the first button.
#[cfg(feature = "builder")]
impl crate::builder::Resolvable for DialogFocus {
    fn from_config(
        config: &crate::builder::Config,
        context: &crate::builder::Context,
    ) -> Result<Self, crate::builder::Error> {
        use crate::builder::{Config, Context, Error, Object};
        fn _from_config(config: &Config, context: &Context) -> Option<DialogFocus> {
            // The config can be either:
            // A string: content
            // An object: button: i
            if let Ok(string) = context.resolve::<String>(config) {
                if string == "Content" || string == "content" {
                    return Some(DialogFocus::Content);
                } else {
                    return None;
                }
            }

            if let Ok(obj) = context.resolve::<Object>(config) {
                let (key, value) = obj.iter().next()?;

                if key != "Button" {
                    return None;
                }
                let i = context.resolve(value).ok()?;
                return Some(DialogFocus::Button(i));
            }

            None
        }

        _from_config(config, context).ok_or_else(|| {
            Error::invalid_config(
                r#"Expected either the string "Content", or a object with {Button: i}."#,
                config,
            )
        })
    }
}

struct ChildButton {
    button: LastSizeView<Button>,
    offset: Mutex<Vec2>,
}

impl ChildButton {
    fn new<F>(label: StyledString, cb: F) -> Self
    where
        F: 'static + Fn(&mut Cursive) + Send + Sync,
    {
        ChildButton {
            button: LastSizeView::new(Button::new(label, cb)),
            offset: Mutex::new(Vec2::zero()),
        }
    }
}

/// Keys and directions that move focus between the content and the buttons.
struct Navigation {
    /// Side of the content where the buttons are.
    buttons_side: Absolute,
    /// Moves focus from the content to the buttons.
    to_buttons: Key,
    /// Moves focus from the buttons back to the content.
    to_content: Key,
    /// Focuses the previous button.
    previous: Key,
    /// Focuses the next button.
    next: Key,
}

impl Navigation {
    fn new(button_orientation: Orientation) -> Self {
        match button_orientation {
            Orientation::Horizontal => Navigation {
                buttons_side: Absolute::Down,
                to_buttons: Key::Down,
                to_content: Key::Up,
                previous: Key::Left,
                next: Key::Right,
            },
            Orientation::Vertical => Navigation {
                buttons_side: Absolute::Right,
                to_buttons: Key::Right,
                to_content: Key::Left,
                previous: Key::Up,
                next: Key::Down,
            },
        }
    }
}

/// Popup-like view with a main content, and optional buttons under it or to its right.
///
/// # Examples
///
/// ```
/// # use cursive_core::views::{Dialog,TextView};
/// let dialog = Dialog::around(TextView::new("Hello!")).button("Ok", |s| s.quit());
/// ```
#[cfg_attr(
    feature = "builder",
    doc = "\n\nConfig: [`Dialog`](crate::blueprints::views::Dialog)"
)]
pub struct Dialog {
    // Possibly empty title.
    title: StyledString,

    // Where to put the title position
    title_position: HAlign,

    // Whether to draw `┤` and `├` around the title
    title_delimiters: bool,

    // The actual inner view.
    content: LastSizeView<BoxedView>,

    // Optional list of buttons, under or to the right of the main view.
    // Include the top-left corner.
    buttons: Vec<ChildButton>,

    // `Horizontal` for a row of buttons under the content, `Vertical` for a column to its right.
    button_orientation: Orientation,

    // Padding around the inner view.
    padding: Margins,

    // Borders around everything.
    borders: Margins,

    // The current element in focus
    focus: DialogFocus,

    // The focus of the content. Buttons do not need focus events.
    content_focus: ChildFocus,

    // How to align the buttons under the view.
    align: Align,

    // `true` when we needs to relayout
    invalidated: bool,

    // Events that dismiss the dialog when nothing else consumed them.
    dismiss_events: Vec<Event>,
}

new_default!(Dialog);

impl Dialog {
    /// Creates a new `Dialog` with empty content.
    ///
    /// You should probably call `content()` next.
    pub fn new() -> Self {
        Self::around(DummyView)
    }

    /// Creates a new `Dialog` with the given content.
    pub fn around<V: IntoBoxedView>(view: V) -> Self {
        Dialog {
            content: LastSizeView::new(BoxedView::boxed(view)),
            buttons: Vec::new(),
            button_orientation: Orientation::Horizontal,
            title: StyledString::new(),
            title_position: HAlign::Center,
            title_delimiters: true,
            focus: DialogFocus::Content,
            content_focus: ChildFocus::new(),
            padding: Margins::lr(1, 1),
            borders: Margins::lrtb(1, 1, 1, 1),
            align: Align::top_right(),
            invalidated: true,
            dismiss_events: Vec::new(),
        }
    }

    /// Sets the content for this dialog.
    ///
    /// Chainable variant.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::{Dialog, TextView};
    ///
    /// let dialog = Dialog::new()
    ///     .content(TextView::new("Hello!"))
    ///     .button("Quit", |s| s.quit());
    /// ```
    #[must_use]
    pub fn content<V: IntoBoxedView>(self, view: V) -> Self {
        self.with(|s| {
            s.set_content(view);
        })
    }

    /// Gets the content of this dialog.
    ///
    /// ```
    /// use cursive_core::views::{Dialog, TextView};
    /// let dialog = Dialog::around(TextView::new("Hello!"));
    /// let text_view: &TextView = dialog.get_content().downcast_ref::<TextView>().unwrap();
    /// assert_eq!(text_view.get_content().source(), "Hello!");
    /// ```
    pub fn get_content(&self) -> &dyn View {
        &*self.content.view
    }

    /// Gets mutable access to the content.
    pub fn get_content_mut(&mut self) -> &mut dyn View {
        self.invalidate();
        &mut *self.content.view
    }

    /// Consumes `self` and returns the boxed content view.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::view::View;
    /// use cursive_core::views::{Dialog, TextView};
    ///
    /// let dialog = Dialog::around(TextView::new("abc"));
    ///
    /// let content: Box<dyn View> = dialog.into_content();
    /// assert!(content.is::<TextView>());
    ///
    /// let content: Box<TextView> = content.downcast().ok().unwrap();
    /// assert_eq!(content.get_content().source(), "abc");
    /// ```
    pub fn into_content(self) -> Box<dyn View> {
        self.content.view.unwrap()
    }

    /// Sets the content for this dialog.
    ///
    /// Previous content will be returned.
    pub fn set_content<V: IntoBoxedView>(&mut self, view: V) -> Box<dyn View> {
        self.invalidate();
        self.content_focus.forget_child();
        std::mem::replace(&mut self.content, LastSizeView::new(BoxedView::boxed(view)))
            .view
            .unwrap()
    }

    /// Convenient method to create a dialog with a simple text content.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::Dialog;
    ///
    /// let dialog = Dialog::text("Hello!").button("Quit", |s| s.quit());
    /// ```
    pub fn text<S: Into<StyledString>>(text: S) -> Self {
        Self::around(TextView::new(text))
    }

    /// Convenient method to create an infobox.
    ///
    /// It will contain the given text and a `Ok` dismiss button.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::Dialog;
    ///
    /// let dialog = Dialog::info("Some very important information!");
    /// ```
    pub fn info<S: Into<StyledString>>(text: S) -> Self {
        Dialog::text(text).dismiss_button("Ok")
    }

    /// Adds a button to the dialog with the given label and callback.
    ///
    /// Consumes and returns self for easy chaining.
    #[must_use]
    pub fn button<F, S: Into<StyledString>>(self, label: S, cb: F) -> Self
    where
        F: 'static + Fn(&mut Cursive) + Send + Sync,
    {
        self.with(|s| s.add_button(label, cb))
    }

    /// Adds a button to the dialog with the given label and callback.
    #[crate::callback_helpers]
    pub fn add_button<F, S: Into<StyledString>>(&mut self, label: S, cb: F)
    where
        F: 'static + Fn(&mut Cursive) + Send + Sync,
    {
        self.buttons.push(ChildButton::new(label.into(), cb));
        self.invalidate();
    }

    /// Returns the number of buttons on this dialog.
    pub fn buttons_len(&self) -> usize {
        self.buttons.len()
    }

    /// Removes any button from `self`.
    pub fn clear_buttons(&mut self) -> EventResult {
        self.buttons.clear();
        self.invalidate();
        if self.focus != DialogFocus::Content {
            self.focus_content()
        } else {
            EventResult::Ignored
        }
    }

    /// Removes a button from this dialog.
    ///
    /// # Panics
    ///
    /// Panics if `i >= self.buttons_len()`.
    pub fn remove_button(&mut self, i: usize) -> EventResult {
        self.buttons.remove(i);
        self.invalidate();
        match self.focus {
            DialogFocus::Button(_) if self.buttons.is_empty() => self.focus_content(),
            DialogFocus::Button(focus) => {
                // Keep the same button focused, or the next one if it was removed.
                let focus = if i < focus { focus - 1 } else { focus };
                self.focus = DialogFocus::Button(min(focus, self.buttons.len() - 1));
                EventResult::Ignored
            }
            DialogFocus::Content => EventResult::Ignored,
        }
    }

    /// Sets the horizontal alignment for the buttons, if any.
    ///
    /// Only works if the buttons are as a row under the content, which is the default
    /// [`button_orientation`](Self::button_orientation).
    #[must_use]
    pub fn h_align(mut self, h: HAlign) -> Self {
        self.align.h = h;

        self
    }

    /// Gets the horizontal alignment for the buttons.
    pub fn get_h_align(&self) -> HAlign {
        self.align.h
    }

    /// Sets the vertical alignment for the buttons, if any.
    ///
    /// Only works if the buttons are as a column to the right of the content, with
    /// [`button_orientation(Orientation::Vertical)`](Self::button_orientation).
    #[must_use]
    pub fn v_align(mut self, v: VAlign) -> Self {
        self.align.v = v;

        self
    }

    /// Gets the vertical alignment for the buttons.
    pub fn get_v_align(&self) -> VAlign {
        self.align.v
    }

    /// Sets how the buttons are laid out.
    ///
    /// `Horizontal`, the default, puts them in a row under the content. `Vertical` puts them in a
    /// column to the right of the content, all as wide as the widest one.
    ///
    /// Chainable variant.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::direction::Orientation;
    /// use cursive_core::views::{Dialog, TextView};
    ///
    /// let dialog = Dialog::around(TextView::new("Save the changes?"))
    ///     .button("Save", |s| s.quit())
    ///     .button("Discard", |s| s.quit())
    ///     .button_orientation(Orientation::Vertical);
    /// ```
    #[must_use]
    pub fn button_orientation(self, orientation: Orientation) -> Self {
        self.with(|s| s.set_button_orientation(orientation))
    }

    /// Sets how the buttons are laid out.
    ///
    /// `Horizontal`, the default, puts them in a row under the content. `Vertical` puts them in a
    /// column to the right of the content, all as wide as the widest one.
    pub fn set_button_orientation(&mut self, orientation: Orientation) {
        self.button_orientation = orientation;
        self.invalidate();
    }

    /// Gets how the buttons are laid out.
    pub fn get_button_orientation(&self) -> Orientation {
        self.button_orientation
    }

    /// Shortcut method to add a button that will dismiss the dialog.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::Dialog;
    ///
    /// let dialog = Dialog::text("Hello!").dismiss_button("Close");
    /// ```
    #[must_use]
    pub fn dismiss_button<S: Into<StyledString>>(self, label: S) -> Self {
        self.button(label, Self::dismiss)
    }

    // Removes the top layer. Shared by the dismiss button and dismiss events.
    fn dismiss(s: &mut Cursive) {
        s.pop_layer();
    }

    /// Closes the dialog when it receives the given event.
    ///
    /// The event is only handled if neither the content nor the buttons consumed it, and
    /// it is then consumed by the dialog (so global callbacks for it do not run).
    /// The dialog is dismissed like with [`Dialog::dismiss_button`]: the top layer is popped.
    ///
    /// Can be called several times to register several events.
    ///
    /// Chainable variant of [`Dialog::add_dismiss_event`].
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::event::Key;
    /// use cursive_core::views::Dialog;
    ///
    /// let dialog = Dialog::text("Press Esc to close").dismiss_on(Key::Esc);
    /// ```
    #[must_use]
    pub fn dismiss_on<E: Into<Event>>(self, event: E) -> Self {
        self.with(|s| s.add_dismiss_event(event))
    }

    /// Closes the dialog when it receives the given event.
    ///
    /// Non-chainable variant of [`Dialog::dismiss_on`].
    pub fn add_dismiss_event<E: Into<Event>>(&mut self, event: E) {
        self.dismiss_events.push(event.into());
    }

    /// Removes all events registered with [`Dialog::dismiss_on`].
    pub fn clear_dismiss_events(&mut self) {
        self.dismiss_events.clear();
    }

    /// Sets the title of the dialog.
    ///
    /// If not empty, it will be visible at the top.
    ///
    /// # Examples
    ///
    /// ```
    /// use cursive_core::views::Dialog;
    ///
    /// let dialog = Dialog::info("Some info").title("Read me!");
    /// ```
    #[must_use]
    pub fn title<S: Into<StyledString>>(self, label: S) -> Self {
        self.with(|s| s.set_title(label))
    }

    /// Sets the title of the dialog.
    pub fn set_title<S: Into<StyledString>>(&mut self, label: S) {
        self.title = label.into();
        self.invalidate();
    }

    /// Get the title of the dialog.
    pub fn get_title(&self) -> &str {
        self.title.source()
    }

    /// Sets the horizontal position of the title in the dialog.
    /// The default position is `HAlign::Center`.
    #[must_use]
    pub fn title_position(self, align: HAlign) -> Self {
        self.with(|s| s.set_title_position(align))
    }

    /// Sets the horizontal position of the title in the dialog.
    /// The default position is `HAlign::Center`.
    pub fn set_title_position(&mut self, align: HAlign) {
        self.title_position = align;
    }

    /// Gets the alignment of the title
    pub fn get_title_position(&self) -> HAlign {
        self.title_position
    }

    /// Sets the padding in the dialog (around content and buttons).
    ///
    /// # Examples
    /// ```
    /// use cursive_core::views::Dialog;
    /// use cursive_core::view::Margins;
    ///
    /// let dialog = Dialog::info("Hello!")
    ///         .padding(Margins::lrtb(1, 1, 0, 0)); // (Left, Right, Top, Bottom)
    /// ```
    #[must_use]
    pub fn padding(self, padding: Margins) -> Self {
        self.with(|s| s.set_padding(padding))
    }

    /// Gets the padding in the dialog (around content and buttons).
    pub fn get_padding(&self) -> Margins {
        self.padding
    }

    /// Sets the padding in the dialog.
    ///
    /// Takes Left, Right, Top, Bottom fields.
    #[must_use]
    pub fn padding_lrtb(self, left: usize, right: usize, top: usize, bottom: usize) -> Self {
        self.padding(Margins::lrtb(left, right, top, bottom))
    }

    /// Sets the padding in the dialog (around content and buttons).
    ///
    /// Chainable variant.
    pub fn set_padding(&mut self, padding: Margins) {
        self.padding = padding;
    }

    /// Sets the top padding in the dialog (under the title).
    #[must_use]
    pub fn padding_top(self, padding: usize) -> Self {
        self.with(|s| s.set_padding_top(padding))
    }

    /// Sets the top padding in the dialog (under the title).
    pub fn set_padding_top(&mut self, padding: usize) {
        self.padding.top = padding;
    }

    /// Sets the bottom padding in the dialog (under buttons).
    #[must_use]
    pub fn padding_bottom(self, padding: usize) -> Self {
        self.with(|s| s.set_padding_bottom(padding))
    }

    /// Sets the bottom padding in the dialog (under buttons).
    pub fn set_padding_bottom(&mut self, padding: usize) {
        self.padding.bottom = padding;
    }

    /// Sets the left padding in the dialog.
    #[must_use]
    pub fn padding_left(self, padding: usize) -> Self {
        self.with(|s| s.set_padding_left(padding))
    }

    /// Sets the left padding in the dialog.
    pub fn set_padding_left(&mut self, padding: usize) {
        self.padding.left = padding;
    }

    /// Sets the right padding in the dialog.
    #[must_use]
    pub fn padding_right(self, padding: usize) -> Self {
        self.with(|s| s.set_padding_right(padding))
    }

    /// Sets the right padding in the dialog.
    pub fn set_padding_right(&mut self, padding: usize) {
        self.padding.right = padding;
    }

    /// Iterate the buttons of this dialog.
    pub fn buttons(&self) -> impl Iterator<Item = &Button> {
        self.buttons.iter().map(|b| &b.button.view)
    }

    /// Mutably iterate the buttons of this dialog.
    pub fn buttons_mut(&mut self) -> impl Iterator<Item = &mut Button> {
        self.invalidate();
        self.buttons.iter_mut().map(|b| &mut b.button.view)
    }

    /// Returns currently focused element
    pub fn focus(&self) -> DialogFocus {
        self.focus
    }

    /// Change the current focus of the dialog.
    ///
    /// Please be considerate of the context from which focus is being stolen
    /// when programmatically moving focus. For example, moving focus to a
    /// button when a user is typing something into an `EditView` would cause
    /// them to accidentally activate the button.
    ///
    /// The given dialog focus will be clamped to a valid range. For example,
    /// attempting to focus a button that no longer exists will instead focus
    /// one that does (or the content, if no buttons exist).
    pub fn set_focus(&mut self, new_focus: DialogFocus) -> EventResult {
        match new_focus {
            DialogFocus::Button(i) if !self.buttons.is_empty() => {
                self.focus_button(min(i, self.buttons.len() - 1))
            }
            _ if self.focus == DialogFocus::Content => EventResult::Ignored,
            _ => self.focus_content(),
        }
    }

    // Private methods

    // Moves the focus to the content, even if it refuses it.
    fn focus_content(&mut self) -> EventResult {
        self.focus = DialogFocus::Content;
        match self.content.take_focus(Direction::none()) {
            Ok(taken) => self.content_focus.child_took(taken),
            Err(CannotFocus) => EventResult::Ignored,
        }
    }

    // Offers the focus to the content, and moves it there if the content takes it.
    fn offer_content(&mut self, source: Direction) -> Result<EventResult, CannotFocus> {
        let taken = self.content.take_focus(source)?;
        self.focus = DialogFocus::Content;
        Ok(self.content_focus.child_took(taken))
    }

    // Moves the focus to the content or to a button, depending on where it comes from.
    fn focus_from(&mut self, source: Direction) -> Result<EventResult, CannotFocus> {
        if source == Direction::none() {
            // Keep the current focus if possible.
            if matches!(self.focus, DialogFocus::Button(_)) && !self.buttons.is_empty() {
                return Ok(EventResult::consumed());
            }
        } else if self.is_buttons_first(source) && !self.buttons.is_empty() {
            return Ok(EventResult::consumed().and(self.focus_button(self.buttons.len() - 1)));
        }

        match self.offer_content(source) {
            Err(CannotFocus) if !self.buttons.is_empty() => {
                Ok(EventResult::consumed().and(self.focus_button(0)))
            }
            result => result,
        }
    }

    // Moves the focus to a button. Returns what the content answered, if it lost the focus.
    fn focus_button(&mut self, i: usize) -> EventResult {
        self.focus = DialogFocus::Button(i);
        self.leave_content()
    }

    // Tells the content that it loses the focus, if it had taken it.
    fn leave_content(&mut self) -> EventResult {
        self.content_focus.leave_child(&mut self.content)
    }

    // Handles any event except `FocusLost`.
    fn handle_event(&mut self, event: Event, needs_focus: bool) -> EventResult {
        // A wheel over the content scrolls it (or whatever it contains) and
        // does not move focus onto a button or a form control. A wheel over a
        // button does nothing with the focus either.
        if let Some(result) = self.on_wheel(&event) {
            return result;
        }

        // First: some mouse events can instantly change the focus.
        let res = self
            .check_focus_grab(&event)
            .unwrap_or(EventResult::Ignored);

        res.and(match self.focus {
            // If we are on the content, we can only go to the buttons.
            DialogFocus::Content => self.on_event_content(event, needs_focus),
            // If we are on a button, we have more choice
            DialogFocus::Button(i) => self.on_event_button(event, i),
        })
    }

    // An event is received while the content is in focus
    fn on_event_content(&mut self, event: Event, needs_focus: bool) -> EventResult {
        let result = self
            .content
            .on_event(event.relativized((self.padding + self.borders).top_left()));
        match self
            .content_focus
            .after_child_event(&mut self.content, result, needs_focus)
        {
            EventResult::Ignored => {
                if self.buttons.is_empty() {
                    EventResult::Ignored
                } else {
                    match event {
                        Event::Key(key)
                            if key == Key::Tab || key == self.navigation().to_buttons =>
                        {
                            // Start from the first button.
                            EventResult::consumed().and(self.focus_button(0))
                        }
                        _ => EventResult::Ignored,
                    }
                }
            }
            res => res,
        }
    }

    // An event is received while a button is in focus
    fn on_event_button(&mut self, event: Event, button_id: usize) -> EventResult {
        let result = {
            let button = &mut self.buttons[button_id];
            button
                .button
                .on_event(event.relativized(*button.offset.lock()))
        };
        let navigation = self.navigation();
        match result {
            EventResult::Ignored => {
                match event {
                    Event::Key(key) if key == navigation.to_content => self
                        .offer_content(Direction::Abs(navigation.buttons_side))
                        .unwrap_or(EventResult::Ignored),
                    Event::Shift(Key::Tab) if self.focus == DialogFocus::Button(0) => {
                        // If we're at the first button, jump back to the content.
                        self.offer_content(Direction::back())
                            .unwrap_or(EventResult::Ignored)
                    }
                    Event::Shift(Key::Tab) => {
                        // Otherwise, jump to the previous button.
                        if let DialogFocus::Button(ref mut i) = self.focus {
                            // This should always be the case.
                            *i -= 1;
                        }
                        EventResult::Consumed(None)
                    }
                    Event::Key(Key::Tab)
                        if self.focus
                            == DialogFocus::Button(self.buttons.len().saturating_sub(1)) =>
                    {
                        // End of the line
                        EventResult::Ignored
                    }
                    Event::Key(Key::Tab) => {
                        // Otherwise, jump to the next button.
                        if let DialogFocus::Button(ref mut i) = self.focus {
                            // This should always be the case.
                            *i += 1;
                        }
                        EventResult::Consumed(None)
                    }
                    Event::Key(key)
                        if key == navigation.next && button_id + 1 < self.buttons.len() =>
                    {
                        self.focus = DialogFocus::Button(button_id + 1);
                        EventResult::Consumed(None)
                    }
                    Event::Key(key) if key == navigation.previous && button_id > 0 => {
                        self.focus = DialogFocus::Button(button_id - 1);
                        EventResult::Consumed(None)
                    }
                    _ => EventResult::Ignored,
                }
            }
            res => res,
        }
    }

    fn navigation(&self) -> Navigation {
        Navigation::new(self.button_orientation)
    }

    /// Does focus coming from `source` start on the buttons, rather than on the content?
    ///
    /// It does when it comes from the side of the buttons, from the right, where the buttons end,
    /// or backward.
    fn is_buttons_first(&self, source: Direction) -> bool {
        match source {
            Direction::Rel(Relative::Back) | Direction::Abs(Absolute::Right) => true,
            Direction::Abs(side) => side == self.navigation().buttons_side,
            Direction::Rel(Relative::Front) => false,
        }
    }

    /// Blank cells between two buttons.
    fn buttons_gap(&self) -> usize {
        match self.button_orientation {
            Orientation::Horizontal => 1,
            // Buttons on separate lines are already apart.
            Orientation::Vertical => 0,
        }
    }

    /// Blank cells between the content and the buttons.
    fn content_gap(&self) -> usize {
        match self.button_orientation {
            Orientation::Horizontal => 1,
            // Cells are about twice as tall as they are wide.
            Orientation::Vertical => 2,
        }
    }

    /// Size of the laid-out buttons across their orientation.
    fn buttons_thickness(&self) -> usize {
        let across = self.button_orientation.swap();
        self.buttons
            .iter()
            .map(|button| across.get(&button.button.size))
            .max()
            .unwrap_or(0)
    }

    /// Room that the laid-out buttons take after the content, across their orientation.
    fn buttons_room(&self) -> usize {
        if self.buttons.is_empty() {
            0
        } else {
            self.buttons_thickness() + self.content_gap()
        }
    }

    /// Returns the offset of the buttons along their orientation, to align `length` cells in
    /// `available` cells.
    fn buttons_offset(&self, length: usize, available: usize) -> usize {
        match self.button_orientation {
            Orientation::Horizontal => self.align.h.get_offset(length, available),
            Orientation::Vertical => self.align.v.get_offset(length, available),
        }
    }

    /// Draws the buttons, and returns the room they take after the content, across their
    /// orientation.
    fn draw_buttons(&self, printer: &Printer) -> Option<usize> {
        let orientation = self.button_orientation;
        let across = orientation.swap();
        let overhead = self.padding + self.borders;

        // Sum of the sizes, plus the gaps between buttons.
        let length = self
            .buttons
            .iter()
            .map(|button| orientation.get(&button.button.size))
            .sum::<usize>()
            + self.buttons.len().saturating_sub(1) * self.buttons_gap();
        let available = orientation
            .get(&printer.size)
            .checked_sub(orientation.get(&overhead.combined()))?;
        let mut offset =
            orientation.get(&overhead.top_left()) + self.buttons_offset(length, available);

        // The buttons end where the padding starts.
        let start = across
            .get(&printer.size)
            .checked_sub(across.get(&overhead.bot_right()) + self.buttons_thickness())?;

        for (i, button) in self.buttons.iter().enumerate() {
            let size = button.button.size;
            let position = Vec2::from_major_minor(orientation, offset, start);
            *button.offset.lock() = position;
            button.button.draw(
                &printer
                    .offset(position)
                    .cropped(size)
                    .focused(self.focus == DialogFocus::Button(i)),
            );
            offset += orientation.get(&size) + self.buttons_gap();
        }

        Some(self.buttons_room())
    }

    /// Draws the content, in the room that `buttons_room` cells of buttons leave.
    fn draw_content(&self, printer: &Printer, buttons_room: usize) {
        // What do we have left?
        let taken = Vec2::from_major_minor(self.button_orientation.swap(), buttons_room, 0)
            + self.borders.combined()
            + self.padding.combined();

        let inner_size = match printer.size.checked_sub(taken) {
            Some(s) => s,
            None => return,
        };

        self.content.draw(
            &printer
                .offset(self.borders.top_left() + self.padding.top_left())
                .cropped(inner_size)
                .focused(self.focus == DialogFocus::Content),
        );
    }

    /// Sets whether the title is surrounded by delimiters (`┤ Title ├`).
    ///
    /// Without them, the title is only separated from the border by spaces.
    ///
    /// The default is `true`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::views::Dialog;
    ///
    /// let dialog = Dialog::text("Content")
    ///     .title("Title")
    ///     .title_delimiters(false);
    /// ```
    #[must_use]
    pub fn title_delimiters(self, delimiters: bool) -> Self {
        self.with(|s| s.set_title_delimiters(delimiters))
    }

    /// Sets whether the title is surrounded by delimiters (`┤ Title ├`).
    ///
    /// The default is `true`.
    pub fn set_title_delimiters(&mut self, delimiters: bool) {
        self.title_delimiters = delimiters;
    }

    fn draw_title(&self, printer: &Printer) {
        if !self.title.is_empty() {
            let len = self.title.width();
            let spacing = 3; //minimum distance to borders
            let spacing_both_ends = 2 * spacing;
            if len + spacing_both_ends > printer.size.x {
                return;
            }
            let x = spacing
                + self
                    .title_position
                    .get_offset(len, printer.size.x - spacing_both_ends);
            let (left, right) = if self.title_delimiters {
                ("┤ ", " ├")
            } else {
                // Only leave a gap in the border.
                ("─ ", " ─")
            };
            printer.with_high_border(false, |printer| {
                printer.print((x - 2, 0), left);
                printer.print((x + len, 0), right);
            });

            printer.with_style(PaletteStyle::TitlePrimary, |p| {
                p.print_styled((x, 0), &self.title)
            });
        }
    }

    /// Forwards a wheel to the content when the pointer is over it.
    ///
    /// Buttons are not scrollable, and scrolling must not focus them.
    fn on_wheel(&mut self, event: &Event) -> Option<EventResult> {
        let WheelPosition::At(position) = event.wheel_position()? else {
            return Some(EventResult::Ignored);
        };

        if !self.is_over_content(position) {
            return Some(EventResult::Ignored);
        }
        Some(
            self.content
                .on_event(event.relativized(self.content_origin())),
        )
    }

    /// Returns the top-left corner of the content, relative to the dialog.
    fn content_origin(&self) -> Vec2 {
        (self.padding + self.borders).top_left()
    }

    /// Returns `true` if `position`, relative to the dialog, is over the content.
    fn is_over_content(&self, position: Vec2) -> bool {
        position.fits_in_rect(self.content_origin(), self.content.size)
    }

    fn check_focus_grab(&mut self, event: &Event) -> Option<EventResult> {
        if let Event::Mouse {
            offset,
            position,
            event,
        } = *event
        {
            if !event.grabs_focus() {
                return None;
            }

            let position = position.checked_sub(offset)?;

            // eprintln!("Rel pos: {:?}", position);

            // Now that we have a relative position, checks for buttons?
            if let Some(i) = self.buttons.iter().position(|btn| {
                // If position fits there...
                position.fits_in_rect(*btn.offset.lock(), btn.button.size)
            }) {
                self.content_focus.container_took();
                return Some(self.set_focus(DialogFocus::Button(i)));
            } else if self.is_over_content(position)
                && let Ok(res) = self.offer_content(Direction::none())
            {
                // Or did we click the content?
                self.content_focus.container_took();
                return Some(res);
            }
        }
        None
    }

    fn invalidate(&mut self) {
        self.invalidated = true;
    }
}

impl View for Dialog {
    fn layout_key(&self) -> u64 {
        let key = crate::view::combine_layout_key(
            crate::view::layout_key_seed::<Self>(),
            &(
                self.content.layout_key(),
                self.button_orientation,
                self.padding,
                self.borders,
                self.title.width(),
            ),
        );
        self.buttons.iter().fold(key, |key, button| {
            crate::view::combine_layout_key(key, &button.button.layout_key())
        })
    }

    fn draw(&self, printer: &Printer) {
        let buttons_room = match self.draw_buttons(printer) {
            Some(room) => room,
            None => return,
        };

        self.draw_content(printer, buttons_room);

        // Print the borders
        printer.print_box(Vec2::new(0, 0), printer.size, false);

        self.draw_title(printer);
    }

    fn required_size(&mut self, req: Vec2) -> Vec2 {
        let orientation = self.button_orientation;
        let across = orientation.swap();

        // Padding and borders are not available for kids.
        let nomans_land = self.padding.combined() + self.borders.combined();

        // Buttons are not flexible, so their size doesn't depend on ours.
        let mut buttons_size = orientation.stack(
            self.buttons
                .iter_mut()
                .map(|button| button.button.view.required_size(req)),
        );
        if !self.buttons.is_empty() {
            // Add the gaps between buttons, and between the content and the buttons.
            *buttons_size.get_mut(orientation) += (self.buttons.len() - 1) * self.buttons_gap();
            *buttons_size.get_mut(across) += self.content_gap();
        }

        // The content does not get the room that the buttons take across their orientation.
        let taken = nomans_land + buttons_size.with_axis(orientation, 0);

        let content_req = match req.checked_sub(taken) {
            Some(r) => r,
            // Bad!!
            None => return taken,
        };

        let content_size = self.content.required_size(content_req);

        // Across the buttons, we add buttons and content.
        // Along them, we take the max.
        let mut inner_size = across.stack([content_size, buttons_size].into_iter()) + nomans_land;

        if !self.title.is_empty() {
            // If we have a title, we have to fit it too!
            inner_size.x = max(inner_size.x, self.title.width() + 6);
        }

        inner_size
    }

    fn layout(&mut self, mut size: Vec2) {
        let across = self.button_orientation.swap();

        // Padding and borders are taken, sorry.
        // TODO: handle border-less themes?
        let taken = self.borders.combined() + self.padding.combined();
        size = size.saturating_sub(taken);

        // Buttons are kings, we give them everything they want.
        // They all get the size of the largest one across their orientation.
        let sizes: Vec<Vec2> = self
            .buttons
            .iter_mut()
            .map(|button| button.button.required_size(size))
            .collect();
        let thickness = sizes
            .iter()
            .map(|button_size| across.get(button_size))
            .max()
            .unwrap_or(0);
        for (button, button_size) in self.buttons.iter_mut().zip(sizes) {
            button
                .button
                .layout(button_size.with_axis(across, thickness));
        }

        // Poor content will have to make do with what's left.
        let buttons_room = min(self.buttons_room(), across.get(&size));
        self.content
            .layout(size.saturating_sub(Vec2::from_major_minor(across, buttons_room, 0)));

        self.invalidated = false;

        if self.focus == DialogFocus::Content {
            self.content_focus.after_layout(&mut self.content);
        }
    }

    fn on_event(&mut self, event: Event) -> EventResult {
        let dismiss = self.dismiss_events.contains(&event);

        let handled = if event == Event::FocusLost {
            self.content_focus.container_lost(Some(&mut self.content))
        } else {
            let needs_focus = needs_focus(&event);
            let result = self.handle_event(event, needs_focus);
            self.content_focus.after_event(result, needs_focus)
        };

        match handled {
            EventResult::Ignored if dismiss => EventResult::with_cb(Self::dismiss),
            res => res,
        }
    }

    fn take_focus(&mut self, source: Direction) -> Result<EventResult, CannotFocus> {
        let taken = self.focus_from(source)?;
        self.content_focus.container_took();
        Ok(taken)
    }

    fn call_on_any(&mut self, selector: &Selector, callback: AnyCb) {
        self.content.call_on_any(selector, callback);
    }

    fn focus_view(&mut self, selector: &Selector) -> Result<EventResult, ViewNotFound> {
        let taken = self.content.focus_view(selector)?;
        self.focus = DialogFocus::Content;
        self.content_focus.container_took();
        Ok(self.content_focus.child_took(taken))
    }

    fn important_area(&self, _: Vec2) -> Rect {
        match self.focus {
            DialogFocus::Content => {
                self.content.important_area(self.content.size)
                    + self.borders.top_left()
                    + self.padding.top_left()
            }
            DialogFocus::Button(i) => {
                let button = &self.buttons[i];
                button.button.important_area(button.button.size) + *button.offset.lock()
            }
        }
    }

    fn needs_relayout(&self) -> bool {
        self.invalidated || self.content.needs_relayout()
    }
}

#[cfg(feature = "builder")]
struct Btn {
    key: String,
    value: std::sync::Arc<dyn Fn(&mut Cursive) + Send + Sync>,
}

#[cfg(feature = "builder")]
use crate::builder::{Config, Context, Error, Resolvable};

/// an object with the label as key, and a callback as value, such as `{Quit: $Cursive.quit}`.
#[cfg(feature = "builder")]
impl Resolvable for Btn {
    fn from_config(config: &Config, context: &Context) -> Result<Self, Error> {
        let object = config
            .as_object()
            .ok_or_else(|| Error::invalid_config("Expected object", config))?;

        let (key, _) = crate::builder::single_entry(object)?;

        Ok(Btn {
            key: key.into(),
            value: context.resolve_field(config, key)?,
        })
    }
}

#[crate::blueprint(Dialog::new())]
struct Blueprint {
    title: Option<StyledString>,
    title_position: Option<HAlign>,
    title_delimiters: Option<bool>,

    content: Option<BoxedView>,

    #[blueprint(foreach=add_button_with_cb(buttons.key, buttons.value))]
    buttons: Vec<Btn>,

    padding: Option<Margins>,
    focus: Option<DialogFocus>,
    button_orientation: Option<Orientation>,
}

/*
#[crate::fn_blueprint(Dialog::info())]
struct Info(String);
*/

// We can define some functions
crate::fn_blueprint!(
    /// A callback that shows a text in a new dialog.
    ///
    /// ```yaml
    /// Button:
    ///   label: Help
    ///   callback:
    ///     $Dialog.info: Press q to quit.
    /// ```
    "Dialog.info",
    |config, context| {
        let message: StyledString = context.resolve(config)?;

        // We want to return a generic single-argument callback.
        Ok(Dialog::add_button_cb(move |s| {
            s.add_layer(Dialog::info(message.clone()));
        }))
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::PrintBuffer;
    use crate::theme::Theme;
    use crate::views::focus_tests::{FocusLog, logged};
    use std::cell::RefCell;

    fn esc_dismisses(dialog: Dialog) -> (bool, usize) {
        // Returns (event consumed, layers left after running the callback).
        let mut siv = Cursive::new();
        siv.add_layer(DummyView);
        siv.add_layer(dialog);
        let res = siv.screen_mut().on_event(Event::Key(Key::Esc));
        let consumed = res.is_consumed();
        res.process(&mut siv);
        (consumed, siv.screen().len())
    }

    #[test]
    fn dismiss_on_absent_by_default() {
        let mut dialog = Dialog::text("hi");
        assert!(matches!(
            dialog.on_event(Event::Key(Key::Esc)),
            EventResult::Ignored
        ));
        assert_eq!(esc_dismisses(Dialog::text("hi")), (false, 2));
    }

    #[test]
    fn dismiss_on_closes_dialog() {
        let mut dialog = Dialog::text("hi").dismiss_on(Key::Esc);
        assert!(matches!(
            dialog.on_event(Event::Key(Key::Esc)),
            EventResult::Consumed(Some(_))
        ));
        assert!(matches!(
            dialog.on_event(Event::Key(Key::Enter)),
            EventResult::Ignored
        ));
        assert_eq!(
            esc_dismisses(Dialog::text("hi").dismiss_on(Key::Esc)),
            (true, 1)
        );
        // Also when a button has focus.
        let mut dialog = Dialog::text("hi").button("Ok", |_| {}).dismiss_on(Key::Esc);
        dialog.set_focus(DialogFocus::Button(0));
        assert!(matches!(
            dialog.on_event(Event::Key(Key::Esc)),
            EventResult::Consumed(Some(_))
        ));
    }

    #[test]
    fn dismiss_on_lets_content_consume_first() {
        use crate::views::OnEventView;
        let content = OnEventView::new(TextView::new("hi")).on_event(Key::Esc, |_| {});
        let dialog = Dialog::around(content).dismiss_on(Key::Esc);
        assert_eq!(esc_dismisses(dialog), (true, 2));
    }

    #[test]
    fn dismiss_on_several_and_clear() {
        let mut dialog = Dialog::text("hi")
            .dismiss_on(Key::Esc)
            .dismiss_on(Event::Char('q'));
        for event in [Event::Key(Key::Esc), Event::Char('q')] {
            assert!(matches!(
                dialog.on_event(event),
                EventResult::Consumed(Some(_))
            ));
        }
        dialog.clear_dismiss_events();
        for event in [Event::Key(Key::Esc), Event::Char('q')] {
            assert!(matches!(dialog.on_event(event), EventResult::Ignored));
        }
        dialog.add_dismiss_event(Key::Esc);
        assert!(dialog.on_event(Event::Key(Key::Esc)).is_consumed());
    }
    // #813: with a button focused, the important area must point at that button,
    // so a wrapping ScrollView scrolls far enough down to reveal it.
    #[test]
    fn important_area_follows_focused_button() {
        let mut dialog = Dialog::around(TextView::new("hello"))
            .button("Ok", |_| {})
            .button("Cancel", |_| {});

        let size = Vec2::new(20, 5);
        dialog.layout(size);

        let theme = Theme::default();
        let buffer = RefCell::new(PrintBuffer::new());
        dialog.draw(&Printer::new(size, &theme, &buffer));

        // Focus on the content: the text at the top.
        assert_eq!(
            dialog.important_area(size),
            Rect::from_corners((2, 1), (17, 1))
        );

        // Focus on a button: that button on the last line. The buttons are
        // right-aligned, so `<Ok>` sits left of `<Cancel>`.
        dialog.set_focus(DialogFocus::Button(0));
        assert_eq!(
            dialog.important_area(size),
            Rect::from_corners((5, 3), (8, 3))
        );

        dialog.set_focus(DialogFocus::Button(1));
        assert_eq!(
            dialog.important_area(size),
            Rect::from_corners((10, 3), (17, 3))
        );
    }

    #[test]
    fn title_delimiters() {
        fn top_row(dialog: &mut Dialog) -> String {
            let size = Vec2::new(14, 3);
            dialog.layout(size);

            let theme = Theme::retro();
            let mut buffer = PrintBuffer::new();
            buffer.resize(size);
            let buffer = RefCell::new(buffer);
            dialog.draw(&Printer::new(size, &theme, &buffer));

            let buffer = buffer.borrow();
            (0..size.x)
                .map(|x| buffer.cell_text(Vec2::new(x, 0)).unwrap_or(" ").to_string())
                .collect()
        }

        let mut dialog = Dialog::new().title("Hi").title_position(HAlign::Left);
        assert_eq!(top_row(&mut dialog), "┌┤ Hi ├──────┐");

        dialog.set_title_delimiters(false);
        assert_eq!(top_row(&mut dialog), "┌─ Hi ───────┐");
    }

    // In `examples/list_view`, scrolling over the checkbox must scroll the
    // surrounding `ScrollView` rather than focus the checkbox.
    #[test]
    fn wheel_over_checkbox_scrolls_dialog_without_focusing_it() {
        use crate::event::MouseEvent;
        use crate::traits::{Nameable, Scrollable};
        use crate::view::Finder;
        use crate::views::{Checkbox, EditView, ListView, NamedView, ScrollView};

        let mut list = ListView::new()
            .child("Name", EditView::new())
            .child("Spam", Checkbox::new());
        for i in 0..30 {
            list.add_child(format!("Item {i}"), EditView::new());
        }

        let mut dialog = Dialog::around(list.with_name("list").scrollable().with_name("scroll"))
            .button("Ok", |_| {});
        dialog.layout(Vec2::new(50, 12));
        dialog
            .call_on_name("list", |list: &mut ListView| {
                list.take_focus(crate::direction::Direction::none())
                    .unwrap();
                assert_eq!(list.focus(), 0);
            })
            .expect("list");

        // Content sits inside the border and the horizontal padding. The
        // checkbox is the second row of the list.
        let origin = (dialog.padding + dialog.borders).top_left();
        let result = dialog.on_event(Event::Mouse {
            event: MouseEvent::WheelDown,
            position: Vec2::new(origin.x + 10, origin.y + 1),
            offset: Vec2::zero(),
        });
        assert!(
            result.is_consumed(),
            "the scroll view should consume the wheel"
        );

        dialog
            .call_on_name("list", |list: &mut ListView| {
                assert_eq!(
                    list.focus(),
                    0,
                    "scrolling over the checkbox must not focus it"
                );
            })
            .expect("list");
        dialog
            .call_on_name("scroll", |scroll: &mut ScrollView<NamedView<ListView>>| {
                assert!(
                    scroll.content_viewport().top() > 0,
                    "the scroll view should have moved"
                );
            })
            .expect("scroll");
    }

    /// Draws `dialog` at its required size, and returns its rows.
    fn render(dialog: &mut Dialog) -> Vec<String> {
        let size = dialog.required_size(Vec2::new(80, 24));
        dialog.layout(size);

        let theme = Theme::retro();
        let mut buffer = PrintBuffer::new();
        buffer.resize(size);
        let buffer = RefCell::new(buffer);
        dialog.draw(&Printer::new(size, &theme, &buffer));

        let buffer = buffer.borrow();
        (0..size.y)
            .map(|y| {
                (0..size.x)
                    .map(|x| buffer.cell_text(Vec2::new(x, y)).unwrap_or(" "))
                    .collect()
            })
            .collect()
    }

    /// Returns where `text` starts in `rows`.
    fn find(rows: &[String], text: &str) -> Vec2 {
        rows.iter()
            .enumerate()
            .find_map(|(y, row)| Some(Vec2::new(row.find(text)?, y)))
            .unwrap_or_else(|| panic!("{text:?} is not in {rows:#?}"))
    }

    fn vertical_dialog() -> Dialog {
        Dialog::around(TextView::new("Pick one\nof these\nitems"))
            .button("Ok", |_| {})
            .button("Cancel", |_| {})
            .button_orientation(Orientation::Vertical)
    }

    #[test]
    fn vertical_buttons_form_a_column_right_of_the_content() {
        let rows = render(&mut vertical_dialog());

        let content = find(&rows, "Pick one");
        let ok = find(&rows, "<Ok>");
        let cancel = find(&rows, "<Cancel>");
        assert!(ok.x > content.x + "Pick one".len(), "{rows:#?}");
        assert_eq!(cancel.y, ok.y + 1, "{rows:#?}");
        // The labels are centered in one column.
        assert_eq!(
            ok.x + "<Ok>".len() / 2,
            cancel.x + "<Cancel>".len() / 2,
            "{rows:#?}"
        );
    }

    #[test]
    fn v_align_moves_vertical_buttons() {
        let rows = render(&mut vertical_dialog());
        assert_eq!(find(&rows, "<Ok>").y, find(&rows, "Pick one").y);

        let rows = render(&mut vertical_dialog().v_align(VAlign::Bottom));
        assert_eq!(find(&rows, "<Cancel>").y, find(&rows, "items").y);
    }

    /// A dialog around a checkbox, which ignores arrow keys, laid out at its required size.
    fn checkbox_dialog(orientation: Orientation) -> Dialog {
        use crate::views::Checkbox;

        let mut dialog = Dialog::around(Checkbox::new())
            .button("Ok", |_| {})
            .button("Cancel", |_| {})
            .button_orientation(orientation);
        let size = dialog.required_size(Vec2::new(80, 24));
        dialog.layout(size);
        dialog
    }

    /// Sends `key` to `dialog`, and returns the new focus.
    fn press(dialog: &mut Dialog, key: Key) -> DialogFocus {
        dialog.on_event(Event::Key(key));
        dialog.focus()
    }

    #[test]
    fn arrows_follow_horizontal_buttons() {
        let mut dialog = checkbox_dialog(Orientation::Horizontal);
        assert_eq!(press(&mut dialog, Key::Right), DialogFocus::Content);
        assert_eq!(press(&mut dialog, Key::Down), DialogFocus::Button(0));
        assert_eq!(press(&mut dialog, Key::Right), DialogFocus::Button(1));
        assert_eq!(press(&mut dialog, Key::Left), DialogFocus::Button(0));
        assert_eq!(press(&mut dialog, Key::Up), DialogFocus::Content);
    }

    #[test]
    fn arrows_follow_vertical_buttons() {
        let mut dialog = checkbox_dialog(Orientation::Vertical);
        // Up and Down stay with the content, as in a list.
        assert_eq!(press(&mut dialog, Key::Down), DialogFocus::Content);
        assert_eq!(press(&mut dialog, Key::Right), DialogFocus::Button(0));
        assert_eq!(press(&mut dialog, Key::Down), DialogFocus::Button(1));
        assert_eq!(press(&mut dialog, Key::Up), DialogFocus::Button(0));
        assert_eq!(press(&mut dialog, Key::Left), DialogFocus::Content);
        assert_eq!(press(&mut dialog, Key::Tab), DialogFocus::Button(0));
    }

    #[test]
    fn focus_enters_vertical_dialogs_from_the_buttons_side() {
        let mut dialog = checkbox_dialog(Orientation::Vertical);
        dialog.take_focus(Direction::right()).unwrap();
        assert!(matches!(dialog.focus(), DialogFocus::Button(_)));

        // The content spans the bottom of the dialog: focus coming from below starts there.
        dialog.take_focus(Direction::down()).unwrap();
        assert_eq!(dialog.focus(), DialogFocus::Content);
    }

    #[test]
    fn clicks_focus_vertical_buttons() {
        use crate::event::{MouseButton, MouseEvent};

        let mut dialog = vertical_dialog();
        let rows = render(&mut dialog);

        dialog.on_event(Event::Mouse {
            offset: Vec2::zero(),
            position: find(&rows, "<Cancel>"),
            event: MouseEvent::Press(MouseButton::Left),
        });
        assert_eq!(dialog.focus(), DialogFocus::Button(1));
    }

    #[test]
    fn changing_button_orientation_relayouts() {
        let mut dialog = vertical_dialog();
        dialog.layout(Vec2::new(30, 8));
        assert!(!dialog.needs_relayout());

        dialog.set_button_orientation(Orientation::Horizontal);
        assert!(dialog.needs_relayout());
    }

    #[test]
    fn removing_buttons_keeps_the_focus_valid() {
        let mut dialog = checkbox_dialog(Orientation::Horizontal);
        dialog.set_focus(DialogFocus::Button(1));
        dialog.add_button("Other", |_| ());
        dialog.remove_button(0);
        assert_eq!(dialog.focus(), DialogFocus::Button(0));
        dialog.set_focus(DialogFocus::Button(1));
        dialog.remove_button(1);
        assert_eq!(dialog.focus(), DialogFocus::Button(0));
        dialog.on_event(Event::Char('q'));
        dialog.remove_button(0);
        assert_eq!(dialog.focus(), DialogFocus::Content);
        dialog.on_event(Event::Char('q'));
    }

    #[test]
    fn dismiss_on_focus_lost() {
        let mut dialog = Dialog::text("a").dismiss_on(Event::FocusLost);
        assert!(dialog.on_event(Event::FocusLost).is_consumed());
    }

    #[test]
    fn new_content_takes_the_focus() {
        let log = FocusLog::default();
        let mut dialog = Dialog::around(logged("old", &log)).button("Ok", |_| ());
        dialog.take_focus(Direction::none()).unwrap();
        dialog.set_content(logged("new", &log));
        dialog.layout(Vec2::new(20, 5));
        assert_eq!(press(&mut dialog, Key::Tab), DialogFocus::Button(0));

        // A new content does not take the focus from the button.
        dialog.set_content(logged("other", &log));
        dialog.layout(Vec2::new(20, 5));
        dialog.set_focus(DialogFocus::Content);
        assert_eq!(*log.lock(), ["+old", "+new", "-new", "+other"]);
    }

    #[test]
    fn moving_focus_to_content_consumes_the_key() {
        for event in [Event::Key(Key::Up), Event::Shift(Key::Tab)] {
            let content =
                crate::views::Canvas::new(()).with_take_focus(|_, _| Ok(EventResult::Ignored));
            let mut dialog = Dialog::around(content).button("Ok", |_| {});
            dialog.set_focus(DialogFocus::Button(0));
            assert!(dialog.on_event(event).is_consumed());
            assert_eq!(dialog.focus(), DialogFocus::Content);
        }
    }
}

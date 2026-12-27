use crate::{
    Vec2,
    direction::Direction,
    event::{AnyCb, Event, EventResult},
    view::{CannotFocus, Selector, View, ViewNotFound},
    views::{
        BoxedView,
        child_focus::{ChildFocus, needs_focus},
    },
};

/// Identifies a screen in the cursive root.
pub type ScreenId = usize;

/// A view that can switch between different screens.
pub struct ScreensView<V = BoxedView> {
    screens: Vec<V>,
    active_screen: ScreenId,

    // The screen that `screen_focus` is about. `set_active_screen` cannot return callbacks, so this
    // only follows `active_screen` during the next layout or event.
    focused_screen: ScreenId,
    screen_focus: ChildFocus,
}

new_default!(ScreensView<V>);

impl<V> ScreensView<V> {
    /// Creates a new empty `ScreensView`.
    pub fn new() -> Self {
        ScreensView {
            screens: Vec::new(),
            active_screen: 0,
            focused_screen: 0,
            screen_focus: ChildFocus::new(),
        }
    }

    /// Creates a new `ScreensView` with a single screen.
    pub fn single_screen(v: V) -> Self {
        ScreensView {
            screens: vec![v],
            active_screen: 0,
            focused_screen: 0,
            screen_focus: ChildFocus::new(),
        }
    }

    /// Returns a reference to the currently active screen.
    ///
    /// Returns `None` if there is no active screen.
    pub fn screen(&self) -> Option<&V> {
        self.screens.get(self.active_screen)
    }

    /// Returns a mutable reference to the currently active screen.
    pub fn screen_mut(&mut self) -> Option<&mut V> {
        let id = self.active_screen;
        self.screens.get_mut(id)
    }

    /// Returns the id of the currently active screen.
    pub fn active_screen(&self) -> ScreenId {
        self.active_screen
    }

    /// Adds a new screen, and returns its ID.
    pub fn add_screen(&mut self, v: V) -> ScreenId {
        let res = self.screens.len();
        self.screens.push(v);
        res
    }

    /// Convenient method to create a new screen, and set it as active.
    pub fn add_active_screen(&mut self, v: V) -> ScreenId {
        let res = self.add_screen(v);
        self.set_active_screen(res);
        res
    }

    /// Sets the active screen. Panics if no such screen exist.
    ///
    /// If this view has the focus, it moves to the new screen during the next layout or event.
    pub fn set_active_screen(&mut self, screen_id: ScreenId) {
        if screen_id >= self.screens.len() {
            panic!(
                "Tried to set an invalid screen ID: {}, but only {} \
                 screens present.",
                screen_id,
                self.screens.len()
            );
        }
        self.active_screen = screen_id;
    }
}

impl ScreensView<crate::views::StackView> {
    /// Marks this view as the root of the view tree, which always has the focus.
    pub(crate) fn into_root(mut self) -> Self {
        self.screen_focus.container_took();
        self
    }

    /// Takes the callbacks of the focus changes that happened during the layout.
    pub(crate) fn take_focus_callbacks(&mut self) -> EventResult {
        let screens = self.screen_focus.take_pending();
        let layers = self
            .screen_mut()
            .map_or(EventResult::Ignored, |screen| screen.take_focus_callbacks());
        screens.and(layers)
    }

    /// Draws the background.
    ///
    /// This is mostly used internally by cursive. You probably just want
    /// `View::draw`.
    pub fn draw_bg(&self, printer: &crate::Printer) {
        if let Some(screen) = self.screen() {
            screen.draw_bg(printer);
        }
    }

    /// Draws the foreground.
    ///
    /// This is mostly used internally by cursive. You probably just want
    /// `View::draw`.
    pub fn draw_fg(&self, printer: &crate::Printer) {
        if let Some(screen) = self.screen() {
            screen.draw_fg(printer);
        }
    }
}

impl<V: View> ScreensView<V> {
    // Tells the previous screen that it lost the focus, if the active screen changed.
    fn leave_previous_screen(&mut self) {
        if self.focused_screen == self.active_screen {
            return;
        }
        if let Some(previous) = self.screens.get_mut(self.focused_screen) {
            self.screen_focus.switch_child(previous);
        }
        self.focused_screen = self.active_screen;
    }
}

impl<V> crate::view::ViewWrapper for ScreensView<V>
where
    V: View,
{
    type V = V;

    fn with_view<F, R>(&self, f: F) -> Option<R>
    where
        F: FnOnce(&Self::V) -> R,
    {
        self.screen().map(f)
    }

    fn with_view_mut<F, R>(&mut self, f: F) -> Option<R>
    where
        F: FnOnce(&mut Self::V) -> R,
    {
        self.screen_mut().map(f)
    }

    fn wrap_layout_key(&self) -> u64 {
        let inner = self.with_view(|v| v.layout_key());
        crate::view::combine_layout_key(
            crate::view::layout_key_seed::<Self>(),
            &(inner, self.active_screen),
        )
    }

    fn wrap_call_on_any(&mut self, selector: &Selector, callback: AnyCb) {
        for screen in &mut self.screens {
            screen.call_on_any(selector, callback);
        }
    }

    fn wrap_layout(&mut self, size: Vec2) {
        self.leave_previous_screen();
        if let Some(screen) = self.screens.get_mut(self.active_screen) {
            screen.layout(size);
            self.screen_focus.after_layout(screen);
        }
    }

    fn wrap_on_event(&mut self, event: Event) -> EventResult {
        self.leave_previous_screen();
        let Some(screen) = self.screens.get_mut(self.active_screen) else {
            return EventResult::Ignored;
        };
        if event == Event::FocusLost {
            return self.screen_focus.container_lost(Some(screen));
        }
        let needs_focus = needs_focus(&event);
        let result = screen.on_event(event);
        let result = self
            .screen_focus
            .after_child_event(screen, result, needs_focus);
        self.screen_focus.after_event(result, needs_focus)
    }

    fn wrap_take_focus(&mut self, source: Direction) -> Result<EventResult, CannotFocus> {
        self.leave_previous_screen();
        let taken = self.screen_mut().ok_or(CannotFocus)?.take_focus(source)?;
        self.screen_focus.container_took();
        Ok(self.screen_focus.child_took(taken))
    }

    fn wrap_focus_view(&mut self, selector: &Selector) -> Result<EventResult, ViewNotFound> {
        let (i, taken) = self
            .screens
            .iter_mut()
            .enumerate()
            .find_map(|(i, screen)| Some((i, screen.focus_view(selector).ok()?)))
            .ok_or(ViewNotFound)?;
        self.active_screen = i;
        self.leave_previous_screen();
        self.screen_focus.container_took();
        Ok(self.screen_focus.child_took(taken))
    }
}

// TODO: blueprint?

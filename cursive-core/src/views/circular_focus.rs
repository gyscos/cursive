use crate::{
    With,
    direction::Direction,
    event::{Event, EventResult, Key},
    view::{CannotFocus, View, ViewWrapper},
};

/// Adds circular focus to a wrapped view.
///
/// Wrap a view in `CircularFocus` to enable wrap-around focus
/// (when the focus exits this view, it will come back the other side).
///
/// It can be configured to wrap Tab (and Shift+Tab) keys, and/or Arrow keys.
#[cfg_attr(
    feature = "builder",
    doc = "\n\nConfig: [`circular_focus`](crate::blueprints::wrappers::circular_focus)"
)]
pub struct CircularFocus<T: View> {
    view: T,
    wrap_tab: bool,
    wrap_up_down: bool,
    wrap_left_right: bool,
}

impl<T: View> CircularFocus<T> {
    /// Creates a new `CircularFocus` around the given view.
    ///
    /// Does not wrap anything by default,
    /// so you'll want to call one of the setters.
    pub fn new(view: T) -> Self {
        CircularFocus {
            view,
            wrap_tab: false,
            wrap_left_right: false,
            wrap_up_down: false,
        }
    }

    /// Returns `true` if Tab key cause focus to wrap around.
    pub fn wraps_tab(&self) -> bool {
        self.wrap_tab
    }

    /// Returns `true` if Arrow keys cause focus to wrap around.
    pub fn wraps_arrows(&self) -> bool {
        self.wrap_left_right && self.wrap_up_down
    }

    /// Return `true` if left/right keys cause focus to wrap around.
    pub fn wraps_left_right(&self) -> bool {
        self.wrap_left_right
    }

    /// Return `true` if up/down keys cause focus to wrap around.
    pub fn wraps_up_down(&self) -> bool {
        self.wrap_up_down
    }

    /// Make this view now wrap focus around when arrow keys are pressed.
    #[must_use]
    pub fn wrap_arrows(self) -> Self {
        self.with_wrap_arrows(true)
    }

    /// Make this view now wrap focus around when the up/down keys are pressed.
    #[must_use]
    pub fn wrap_up_down(self) -> Self {
        self.with_wrap_up_down(true)
    }

    /// Make this view now wrap focus around when the left/right keys are pressed.
    #[must_use]
    pub fn wrap_left_right(self) -> Self {
        self.with_wrap_left_right(true)
    }

    /// Make this view now wrap focus around when the Tab key is pressed.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn with_wrap_tab(self, wrap_tab: bool) -> Self {
        self.with(|s| s.set_wrap_tab(wrap_tab))
    }

    /// Make this view now wrap focus around when the Tab key is pressed.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn wrap_tab(self) -> Self {
        self.with_wrap_tab(true)
    }

    /// Make this view now wrap focus around when the left/right keys are pressed.
    #[must_use]
    pub fn with_wrap_left_right(self, wrap_left_right: bool) -> Self {
        self.with(|s| s.set_wrap_left_right(wrap_left_right))
    }

    /// Make this view now wrap focus around when the up/down keys are pressed.
    #[must_use]
    pub fn with_wrap_up_down(self, wrap_up_down: bool) -> Self {
        self.with(|s| s.set_wrap_up_down(wrap_up_down))
    }

    /// Make this view now wrap focus around when arrow keys are pressed.
    #[must_use]
    pub fn with_wrap_arrows(self, wrap_arrows: bool) -> Self {
        self.with(|s| s.set_wrap_arrows(wrap_arrows))
    }

    /// Make this view now wrap focus around when the Tab key is pressed.
    pub fn set_wrap_tab(&mut self, wrap_tab: bool) {
        self.wrap_tab = wrap_tab;
    }

    /// Make this view now wrap focus around when arrow keys are pressed.
    pub fn set_wrap_arrows(&mut self, wrap_arrows: bool) {
        self.wrap_left_right = wrap_arrows;
        self.wrap_up_down = wrap_arrows;
    }

    /// Make this view now wrap focus around when the up/down keys are pressed.
    pub fn set_wrap_up_down(&mut self, wrap_up_down: bool) {
        self.wrap_up_down = wrap_up_down;
    }

    /// Make this view now wrap focus around when the left/right keys are pressed.
    pub fn set_wrap_left_right(&mut self, wrap_left_right: bool) {
        self.wrap_left_right = wrap_left_right;
    }

    #[allow(unused)]
    fn set_wrap(&mut self, wrap_kind: WrapKind, wrap: bool) {
        match wrap_kind {
            WrapKind::Tab => self.set_wrap_tab(wrap),
            WrapKind::Arrows => self.set_wrap_arrows(wrap),
            WrapKind::LeftRight => self.set_wrap_left_right(wrap),
            WrapKind::UpDown => self.set_wrap_up_down(wrap),
        }
    }

    inner_getters!(self.view: T);

    // The direction that the focus comes back from, if `event` is a key that this view wraps.
    fn wrap_source(&self, event: &Event) -> Option<Direction> {
        match *event {
            Event::Key(Key::Tab) if self.wrap_tab => Some(Direction::front()),
            Event::Shift(Key::Tab) if self.wrap_tab => Some(Direction::back()),
            Event::Key(Key::Right) if self.wrap_left_right => Some(Direction::left()),
            Event::Key(Key::Left) if self.wrap_left_right => Some(Direction::right()),
            Event::Key(Key::Up) if self.wrap_up_down => Some(Direction::down()),
            Event::Key(Key::Down) if self.wrap_up_down => Some(Direction::up()),
            _ => None,
        }
    }
}

#[derive(Hash)]
#[allow(unused)]
enum WrapKind {
    Tab,
    Arrows,
    LeftRight,
    UpDown,
}

impl<T: View> ViewWrapper for CircularFocus<T> {
    wrap_impl!(self.view: T; same_size);

    fn wrap_on_event(&mut self, event: Event) -> EventResult {
        let source = self.wrap_source(&event);
        let result = self.view.on_event(event);
        if result.is_consumed() {
            return result;
        }

        let Some(source) = source else {
            return EventResult::Ignored;
        };
        match self.view.take_focus(source) {
            // Taking the focus uses the key, whatever the result: we cannot tell if the focus
            // moved inside the view.
            Ok(result) => EventResult::consumed().and(result),
            Err(CannotFocus) => EventResult::Ignored,
        }
    }
}

#[crate::blueprint(
    with = "circular_focus",
    |view| CircularFocus::new(view)
        .with_wrap_tab(keys.tab)
        .with_wrap_left_right(keys.left_right)
        .with_wrap_up_down(keys.up_down)
)]
struct Keys(WrapKeys);

/// The keys that wrap the focus around.
#[cfg(feature = "builder")]
#[derive(Default)]
struct WrapKeys {
    tab: bool,
    left_right: bool,
    up_down: bool,
}

#[cfg(feature = "builder")]
impl WrapKeys {
    fn add_keyword(&mut self, word: &str) -> Result<(), crate::builder::Error> {
        match word {
            "tab" => self.tab = true,
            "arrows" => {
                self.left_right = true;
                self.up_down = true;
            }
            "left_right" => self.left_right = true,
            "up_down" => self.up_down = true,
            _ => {
                return Err(crate::builder::Error::invalid_config(
                    "Unrecognized circular focus style",
                    &word,
                ));
            }
        }
        Ok(())
    }
}

/// `tab`, `arrows`, `left_right` or `up_down`, a list of these, or an object such as `{tab: true}`.
#[cfg(feature = "builder")]
impl crate::builder::Resolvable for WrapKeys {
    fn from_config(
        config: &crate::builder::Config,
        context: &crate::builder::Context,
    ) -> Result<Self, crate::builder::Error> {
        use crate::builder::Config;

        let mut keys = Self::default();
        match config {
            Config::String(word) => keys.add_keyword(word)?,
            Config::Array(_) => {
                for word in context.resolve::<Vec<String>>(config)? {
                    keys.add_keyword(&word)?;
                }
            }
            Config::Object(_) => {
                crate::builder::check_keys(config, &["tab", "arrows", "left_right", "up_down"])?;
                let arrows = context.resolve_field::<Option<bool>>(config, "arrows")?;
                let resolve = |name| context.resolve_field_or(config, name, false);
                keys.tab = resolve("tab")?;
                keys.left_right = resolve("left_right")?;
                keys.up_down = resolve("up_down")?;
                if let Some(arrows) = arrows {
                    keys.left_right = arrows;
                    keys.up_down = arrows;
                }
            }
            Config::Null => (),
            _ => {
                return Err(crate::builder::Error::invalid_config(
                    "Expected a string, a list or an object",
                    config,
                ));
            }
        }
        Ok(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::{Canvas, DummyView, LinearLayout};

    #[test]
    fn wrapping_focus_consumes_the_key() {
        let view = || Canvas::new(()).with_take_focus(|_, _| Ok(EventResult::Ignored));
        for (mut layout, back, forward) in [
            (
                LinearLayout::vertical(),
                Event::Shift(Key::Tab),
                Event::Key(Key::Tab),
            ),
            (
                LinearLayout::vertical(),
                Event::Key(Key::Up),
                Event::Key(Key::Down),
            ),
            (
                LinearLayout::horizontal(),
                Event::Key(Key::Left),
                Event::Key(Key::Right),
            ),
        ] {
            layout.add_child(view());
            layout.add_child(view());
            let mut circular = CircularFocus::new(layout).wrap_tab().wrap_arrows();
            for (event, focus) in [(back, 1), (forward, 0)] {
                assert!(circular.on_event(event).is_consumed());
                assert_eq!(circular.get_inner().get_focus_index(), focus);
            }
        }
    }

    #[test]
    fn keys_are_ignored_when_wrapping_is_disabled() {
        let view = || Canvas::new(()).with_take_focus(|_, _| Ok(EventResult::Ignored));
        let layout = LinearLayout::vertical().child(view()).child(view());
        let mut circular = CircularFocus::new(layout);
        for event in [
            Event::Shift(Key::Tab),
            Event::Key(Key::Up),
            Event::Key(Key::Left),
            Event::Key(Key::Right),
        ] {
            assert!(!circular.on_event(event).is_consumed());
            assert_eq!(circular.get_inner().get_focus_index(), 0);
        }
    }

    #[test]
    fn keys_are_ignored_when_no_view_takes_focus() {
        let mut circular = CircularFocus::new(DummyView).wrap_tab().wrap_arrows();
        for key in [Key::Tab, Key::Up, Key::Down, Key::Left, Key::Right] {
            assert!(!circular.on_event(Event::Key(key)).is_consumed());
        }
    }
}

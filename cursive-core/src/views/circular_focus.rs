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
/*

#[crate::blueprint(with = "circular_focus", CircularFocus::new)]
enum Blueprint {
    #[blueprint(
        set_wrap(wrap_kind, true),
        from=String,
    )]
    String(WrapKind),

    #[blueprint(
        foreach=set_wrap(wrap_kind, true),
        from=Array,
    )]
    Array(Vec<WrapKind>),

    #[blueprint(
        foreach=set_wrap,
        from=Object
    )]
    Object(HashMap<WrapKind, bool>),
}
*/

crate::manual_blueprint!(with circular_focus, |config, context| {
    use crate::builder::{Config, Error, check_keys};

    // TODO: enable variable resolution across types
    // (for example `circular_focus: $focus` where $focus is an array.)
    // Especially for secondary template, where the variables are directly configs.
    //
    // Ex:
    // # circular_focus.yaml
    // View:
    //      view: $child
    //      with:
    //          - name: $name
    //          - circular_focus: $focus
    //
    // Maybe a method to "peek/resolve" a config value _as a config_? And then match that?
    // (Would return an error if the variable cannot be config'ed)
    // Or instead try resolving different types in the blueprint.
    fn parse_keyword(word: &str) -> Result<(bool, bool, bool), Error> {
        Ok(match word {
            "tab" => (true, false, false),
            "arrows" => (false, true, true),
            "left_right" => (false, false, true),
            "up_down" => (false, true, false),
            _ => {
                return Err(Error::InvalidConfig {
                    message: "Unrecognized circular focus style".into(),
                    config: word.into(),
                })
            }
        })
    }

    let (tab, up_down, left_right) = match config {
        Config::String(config) => parse_keyword(config)?,
        Config::Array(config) => {
            // Array: combine everything.
            let (mut tab, mut up_down, mut left_right) = (false, false, false);

            for config in config {
                let config: String = context.resolve(config)?;
                let (t, u, l) = parse_keyword(&config)?;
                tab |= t;
                up_down |= u;
                left_right |= l;
            }

            (tab, up_down, left_right)
        }
        Config::Object(_) => {
            check_keys(config, &["tab", "arrows", "left_right", "up_down"])?;
            let tab = context.resolve_field(config, "tab")?;
            let mut left_right = context
        .resolve_field::<Option<_>>(config, "left_right")?
        .unwrap_or(false);
            let mut up_down = context
        .resolve_field::<Option<_>>(config, "up_down")?
        .unwrap_or(false);

            if let Some(arrows) = context.resolve_field(config, "arrows")? {
                left_right = arrows;
                up_down = arrows;
            }

            (tab, up_down, left_right)
        }
        _ => (false, false, false),
    };

    Ok(move |view| {
        CircularFocus::new(view)
            .with_wrap_tab(tab)
            .with_wrap_left_right(left_right)
            .with_wrap_up_down(up_down)
    })
});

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

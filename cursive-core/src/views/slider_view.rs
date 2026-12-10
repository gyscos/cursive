use crate::{
    Cursive, Printer, Rect, Vec2, With,
    direction::{Direction, Orientation},
    event::{Callback, Event, EventResult, Key, MouseButton, MouseEvent},
    style::PaletteStyle,
    utils::shared::{Edit, Shared, Writable},
    view::{CannotFocus, SizeConstraint, View},
};
use std::ops::Range;
use std::sync::Arc;

type SliderCallback = dyn Fn(&mut Cursive, usize) + Send + Sync;

/// A horizontal or vertical slider.
///
/// A slider has one step per value in its range, and its handle moves one step at a time.
///
/// By default, it is drawn one cell per step. [`length`](Self::length) changes that: the steps
/// are then spread evenly over the cells, with the first and last values on the first and last
/// cells. A slider given less room than it asked for spreads its steps over the cells it got.
///
/// With more steps than cells, some steps share a cell: the arrow keys still change the value
/// one step at a time, even when the handle does not move, and a click picks the value closest
/// to the cell.
///
/// # Examples
///
/// ```
/// use cursive_core::views::{Dialog, SliderView};
///
/// let slider_view = SliderView::horizontal(10)
///     .on_change(|s, n| {
///         if n == 5 {
///             s.add_layer(Dialog::info("5! Pick 5!"));
///         }
///     })
///     .on_enter(|s, n| match n {
///         5 => s.add_layer(Dialog::info("You did it!")),
///         n => s.add_layer(Dialog::info(format!("Why {}? Why not 5?", n))),
///     });
/// ```
///
/// A slider from 1 to 10, drawn over 30 cells:
///
/// ```
/// use cursive_core::direction::Orientation;
/// use cursive_core::view::SizeConstraint;
/// use cursive_core::views::SliderView;
///
/// let slider_view = SliderView::with_range(Orientation::Horizontal, 1..11)
///     .length(SizeConstraint::Fixed(30))
///     .value(5);
/// ```
///
/// Its value can also be shared with the rest of the application through a [`Shared`] value, or
/// a part of one (see [`shared_value`](SliderView::shared_value)).
pub struct SliderView {
    orientation: Orientation,
    on_change: Option<Arc<SliderCallback>>,
    on_enter: Option<Arc<SliderCallback>>,
    // Possibly shared with other code, and changed there: read it with `get_value`, which keeps
    // it in `range`.
    value: Writable<usize>,
    range: Range<usize>,
    length: SizeConstraint,
    // Number of cells drawn, decided in `layout`.
    cells: usize,
    dragging: bool,
}

impl SliderView {
    /// Creates a new `SliderView` in the given orientation.
    ///
    /// The actual range of values for this slider is `[0, max_value - 1]`.
    ///
    /// By default, it is drawn `max_value` cells long, one per step.
    pub fn new(orientation: Orientation, max_value: usize) -> Self {
        Self::with_range(orientation, 0..max_value)
    }

    /// Creates a new `SliderView` with one step for each value in `range`.
    ///
    /// The end of the range is excluded: `3..11` goes from 3 to 10, in 8 steps.
    /// The value starts at the beginning of the range.
    ///
    /// By default, it is drawn one cell per step: see [`length`](Self::length) to change that.
    pub fn with_range(orientation: Orientation, range: Range<usize>) -> Self {
        SliderView {
            orientation,
            value: Writable::from(Shared::new(range.start)),
            range,
            length: SizeConstraint::Free,
            cells: 0,
            on_change: None,
            on_enter: None,
            dragging: false,
        }
    }

    /// Creates a new vertical `SliderView`.
    pub fn vertical(max_value: usize) -> Self {
        Self::new(Orientation::Vertical, max_value)
    }

    /// Creates a new horizontal `SliderView`.
    pub fn horizontal(max_value: usize) -> Self {
        Self::new(Orientation::Horizontal, max_value)
    }

    /// Sets the current value.
    ///
    /// Values outside of the range are moved to its closest end.
    ///
    /// Returns an event result with a possible callback,
    /// if `on_change` was set..
    pub fn set_value(&mut self, value: usize) -> EventResult {
        self.change(|_| Some(value));
        self.change_result(self.get_value())
    }

    /// Sets the current value.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn value(self, value: usize) -> Self {
        self.with(|s| {
            s.set_value(value);
        })
    }

    /// Gets the current value.
    ///
    /// With a [shared value](Self::set_shared_value) outside of the range, this is the closest
    /// end of the range.
    pub fn get_value(&self) -> usize {
        self.clamp(*self.value.get())
    }

    /// Shares the value of this slider with `value`: a [`Shared`] value, or a part of one (see
    /// [`Shared::lens`]).
    ///
    /// Values are in the units of the [range](Self::with_range). Moving the slider changes
    /// `value`, and changes made to `value` from anywhere, including other threads, show in the
    /// slider at the next refresh, which they trigger (see [`shared`](crate::utils::shared)).
    /// A value outside of the range shows at its closest end. Only changes made from this view,
    /// or through [`set_value`](Self::set_value), run the `on_change` callback, with the value
    /// that `value` stored: a part of a larger value may store another one. A step that leaves
    /// it as it was doesn't run `on_change`.
    ///
    /// The current value of the slider is dropped.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::direction::Orientation;
    /// use cursive_core::utils::shared::Shared;
    /// use cursive_core::views::{SliderView, TextView};
    ///
    /// let width = Shared::new(9);
    /// let slider = SliderView::with_range(Orientation::Horizontal, 5..21).shared_value(width.clone());
    /// let label = TextView::live(width.map(|w| format!("Width: {w}")));
    /// ```
    pub fn set_shared_value<W>(&mut self, value: W)
    where
        W: Into<Writable<usize>>,
    {
        self.value = value.into();
    }

    /// Shares the value of this slider with `value`.
    ///
    /// Chainable variant of [`set_shared_value`](Self::set_shared_value).
    #[must_use]
    pub fn shared_value<W>(self, value: W) -> Self
    where
        W: Into<Writable<usize>>,
    {
        self.with(|s| s.set_shared_value(value))
    }

    /// Returns the value of this slider, which can be changed from anywhere.
    ///
    /// See [`set_shared_value`](Self::set_shared_value).
    pub fn get_shared_value(&self) -> Writable<usize> {
        self.value.clone()
    }

    // Changes the value under its lock, so that a change made elsewhere in the meantime is not
    // lost. `f` gets the current value, in the range, and returns the new one, or `None` to keep
    // it. The new value is moved into the range.
    fn change(&self, f: impl FnOnce(usize) -> Option<usize>) -> Write {
        let mut before = None;
        super::shared_write::edit(&self.value, |value| {
            let current = self.clamp(**value);
            let Some(new) = f(current) else {
                return Edit::Unchanged;
            };
            before = Some(current);
            let new = self.clamp(new);
            if new == **value {
                return Edit::Unchanged;
            }
            *value = Arc::new(new);
            Edit::Changed
        });
        let Some(before) = before else {
            return Write::Declined;
        };
        // A part of a larger value can store something else than what was given (see
        // `Shared::lens`).
        let stored = self.get_value();
        if stored == before {
            Write::Kept
        } else {
            Write::Stored(stored)
        }
    }

    /// Sets the end of the range: values go up to `max_value - 1`.
    ///
    /// The start of the range does not change. The current value is moved into the new range if
    /// needed, without calling `on_change`: set the range before the value.
    pub fn set_max_value(&mut self, max_value: usize) {
        self.set_range(self.range.start..max_value);
    }

    /// Gets the end of the range: values go up to `max_value - 1`.
    pub fn get_max_value(&self) -> usize {
        self.range.end
    }

    /// Sets the range of values, with one step for each.
    ///
    /// The end of the range is excluded. The current value is moved into the new range if needed,
    /// without calling `on_change`: set the range before the value.
    pub fn set_range(&mut self, range: Range<usize>) {
        self.range = range;
        // Writes the value moved into the new range, if it was outside.
        self.change(Some);
    }

    /// Gets the range of values.
    pub fn get_range(&self) -> Range<usize> {
        self.range.clone()
    }

    /// Sets how many cells the slider is drawn over, along its orientation.
    ///
    /// The steps are spread evenly over these cells.
    ///
    /// * `Free` (the default) is one cell per step.
    /// * `Fixed(n)` is `n` cells.
    /// * `AtMost(n)` and `AtLeast(n)` are one cell per step, but at most or at least `n` cells.
    /// * `Full` takes all the room it is offered.
    ///
    /// The slider never draws more cells than its parent gives it: with less room, the steps are
    /// spread over the cells it got. Wrapping the slider in a [`ResizedView`] (with `fixed_width`
    /// or `full_width`, for example) does not stretch it: use `Fixed(n)` or `Full` here instead.
    ///
    /// [`ResizedView`]: crate::views::ResizedView
    pub fn set_length(&mut self, length: SizeConstraint) {
        self.length = length;
    }

    /// Sets how many cells the slider is drawn over, along its orientation.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn length(self, length: SizeConstraint) -> Self {
        self.with(|s| s.set_length(length))
    }

    /// Gets the length constraint.
    pub fn get_length(&self) -> SizeConstraint {
        self.length
    }

    /// Sets a callback to be called when the slider is moved.
    #[crate::callback_helpers]
    pub fn set_on_change<F>(&mut self, callback: F)
    where
        F: Fn(&mut Cursive, usize) + 'static + Send + Sync,
    {
        self.on_change = Some(Arc::new(callback));
    }

    /// Sets a callback to be called when the slider is moved.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn on_change<F>(self, callback: F) -> Self
    where
        F: Fn(&mut Cursive, usize) + 'static + Send + Sync,
    {
        self.with(|s| s.set_on_change(callback))
    }

    /// Sets a callback to be called when the `<Enter>` key is pressed.
    #[crate::callback_helpers]
    pub fn set_on_enter<F>(&mut self, callback: F)
    where
        F: Fn(&mut Cursive, usize) + 'static + Send + Sync,
    {
        self.on_enter = Some(Arc::new(callback));
    }

    /// Sets a callback to be called when the `<Enter>` key is pressed.
    #[must_use]
    pub fn on_enter<F>(self, callback: F) -> Self
    where
        F: Fn(&mut Cursive, usize) + 'static + Send + Sync,
    {
        self.with(|s| s.set_on_enter(callback))
    }

    // Runs `on_change` with `value`, which this view just stored.
    fn change_result(&self, value: usize) -> EventResult {
        EventResult::Consumed(self.on_change.clone().map(|cb| {
            Callback::from_fn(move |s| {
                cb(s, value);
            })
        }))
    }

    fn slide_plus(&mut self) -> EventResult {
        let end = self.range.end;
        match self.change(|value| value.checked_add(1).filter(|next| *next < end)) {
            Write::Stored(value) => self.change_result(value),
            Write::Kept => EventResult::Consumed(None),
            Write::Declined => EventResult::Ignored,
        }
    }

    fn slide_minus(&mut self) -> EventResult {
        let start = self.range.start;
        match self.change(|value| (value > start).then(|| value - 1)) {
            Write::Stored(value) => self.change_result(value),
            Write::Kept => EventResult::Consumed(None),
            Write::Declined => EventResult::Ignored,
        }
    }

    /// Returns the closest value in the range, or its start if it is empty.
    fn clamp(&self, value: usize) -> usize {
        value
            .min(self.range.end.saturating_sub(1))
            .max(self.range.start)
    }

    /// Returns the number of cells to draw, when `available` cells are offered.
    fn preferred_cells(&self, available: usize) -> usize {
        self.length.result((self.range.len(), available))
    }

    /// Returns the cell that shows the current value.
    fn handle_cell(&self) -> usize {
        scale(
            self.get_value() - self.range.start,
            self.range.len(),
            self.cells,
        )
    }

    /// Moves to the value shown at the given cell, and reports it if it changed.
    fn move_to_cell(&mut self, cell: usize) -> EventResult {
        let target = self.value_at(cell);
        match self.change(|value| (value != target).then_some(target)) {
            Write::Stored(value) => self.change_result(value),
            Write::Kept | Write::Declined => EventResult::Consumed(None),
        }
    }

    /// Returns the value shown at the given cell, or the closest one.
    fn value_at(&self, cell: usize) -> usize {
        let cell = cell.min(self.cells.saturating_sub(1));
        self.range.start + scale(cell, self.cells, self.range.len())
    }
}

/// What a change made from a slider did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Write {
    /// The value is now this one.
    Stored(usize),
    /// The value is as it was: the new one was equal, or the value didn't store it.
    Kept,
    /// No new value was asked for.
    Declined,
}

/// Maps `index`, out of `from` evenly spaced positions, to the closest of `to` positions.
///
/// The first and last positions map to each other. With a single position on either side,
/// everything maps to 0.
fn scale(index: usize, from: usize, to: usize) -> usize {
    if from <= 1 || to <= 1 {
        return 0;
    }
    // Rounds `index * (to - 1) / (from - 1)` to the nearest integer, in `u128` to not overflow.
    let (index, from, to) = (index as u128, from as u128 - 1, to as u128 - 1);
    ((index * to + from / 2) / from) as usize
}

impl View for SliderView {
    fn layout_key(&self) -> u64 {
        crate::view::combine_layout_key(
            crate::view::layout_key_seed::<Self>(),
            &(self.orientation, self.range.len(), self.length),
        )
    }

    fn draw(&self, printer: &Printer) {
        let track = printer.theme.glyphs.slider_track(self.orientation);
        match self.orientation {
            Orientation::Vertical => printer.print_vline((0, 0), self.cells, track),
            Orientation::Horizontal => printer.print_hline((0, 0), self.cells, track),
        }

        if self.range.is_empty() {
            return;
        }

        let style = if printer.focused {
            PaletteStyle::Highlight
        } else {
            PaletteStyle::HighlightInactive
        };

        printer.with_style(style, |printer| {
            printer.print(self.orientation.make_vec(self.handle_cell(), 0), " ");
        });
    }

    fn required_size(&mut self, constraint: Vec2) -> Vec2 {
        let cells = self.preferred_cells(self.orientation.get(&constraint));
        self.orientation.make_vec(cells, 1)
    }

    fn layout(&mut self, size: Vec2) {
        let available = self.orientation.get(&size);
        self.cells = self.preferred_cells(available).min(available);
    }

    fn important_area(&self, _: Vec2) -> Rect {
        Rect::from_size(self.orientation.make_vec(self.handle_cell(), 0), (1, 1))
    }

    fn on_event(&mut self, event: Event) -> EventResult {
        match event {
            Event::Key(Key::Left) if self.orientation == Orientation::Horizontal => {
                self.slide_minus()
            }
            Event::Key(Key::Right) if self.orientation == Orientation::Horizontal => {
                self.slide_plus()
            }
            Event::Key(Key::Up) if self.orientation == Orientation::Vertical => self.slide_minus(),
            Event::Key(Key::Down) if self.orientation == Orientation::Vertical => self.slide_plus(),
            Event::Key(Key::Enter) if self.on_enter.is_some() => {
                let value = self.get_value();
                let cb = self.on_enter.clone().unwrap();
                EventResult::with_cb(move |s| {
                    cb(s, value);
                })
            }
            Event::Mouse {
                event: MouseEvent::Hold(MouseButton::Left),
                position,
                offset,
            } if self.dragging => {
                let position = position.saturating_sub(offset);
                self.move_to_cell(self.orientation.get(&position))
            }
            Event::Mouse {
                event: MouseEvent::Press(MouseButton::Left),
                position,
                offset,
            } if !self.range.is_empty()
                && position.fits_in_rect(offset, self.orientation.make_vec(self.cells, 1)) =>
            {
                self.dragging = true;
                let position = position.saturating_sub(offset);
                self.move_to_cell(self.orientation.get(&position))
            }
            Event::Mouse {
                event: MouseEvent::Release(MouseButton::Left),
                ..
            } => {
                self.dragging = false;
                EventResult::Ignored
            }
            _ => EventResult::Ignored,
        }
    }

    fn take_focus(&mut self, _: Direction) -> Result<EventResult, CannotFocus> {
        Ok(EventResult::Consumed(None))
    }
}

// TODO: Rename the view itself as Slider to match the config?
// Values go from `min_value` (0 by default) to `max_value - 1`.
#[crate::blueprint(SliderView::with_range(orientation, min_value..max_value))]
struct Blueprint {
    orientation: Orientation,
    #[blueprint(default = 0)]
    min_value: usize,
    max_value: usize,

    length: Option<SizeConstraint>,

    on_change: Option<_>,
    on_enter: Option<_>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{buffer::PrintBuffer, style::Color, theme::Theme};
    use std::cell::RefCell;

    const ROOM: Vec2 = Vec2::new(80, 24);

    /// Lays out the slider in `size`, draws it, and returns the highlighted cells.
    fn handles_in(slider: &mut SliderView, size: Vec2) -> Vec<usize> {
        slider.layout(size);
        let theme = Theme::retro();
        let mut buffer = PrintBuffer::new();
        buffer.resize(size);
        let buffer = RefCell::new(buffer);
        slider.draw(&Printer::new(size, &theme, &buffer));
        let buffer = buffer.borrow();
        let highlight = PaletteStyle::Highlight.resolve(&theme.palette).color.back;
        let highlight = highlight.resolve(&theme.palette, Color::TerminalDefault);
        (0..slider.orientation.get(&size))
            .filter(|&i| {
                let style = buffer.cell_style(slider.orientation.make_vec(i, 0));
                style.is_some_and(|style| style.color.back == highlight)
            })
            .collect()
    }

    /// Lays out the slider in `size`, draws it, and returns the cell that shows the handle.
    fn handle_in(slider: &mut SliderView, size: Vec2) -> usize {
        let handles = handles_in(slider, size);
        assert_eq!(handles.len(), 1, "one handle");
        handles[0]
    }

    /// Lays out the slider at the size it asks for, and returns the cell that shows the handle.
    fn handle(slider: &mut SliderView) -> usize {
        let size = slider.required_size(ROOM);
        handle_in(slider, size)
    }

    /// Sends a mouse event to a slider drawn at `offset`.
    fn mouse_at(
        slider: &mut SliderView,
        event: MouseEvent,
        position: Vec2,
        offset: Vec2,
    ) -> EventResult {
        slider.on_event(Event::Mouse {
            event,
            position,
            offset,
        })
    }

    fn mouse(slider: &mut SliderView, event: MouseEvent, cell: usize) -> EventResult {
        let position = slider.orientation.make_vec(cell, 0);
        mouse_at(slider, event, position, Vec2::zero())
    }

    fn click(slider: &mut SliderView, cell: usize) -> EventResult {
        mouse(slider, MouseEvent::Press(MouseButton::Left), cell)
    }

    fn drag(slider: &mut SliderView, cell: usize) -> EventResult {
        mouse(slider, MouseEvent::Hold(MouseButton::Left), cell)
    }

    /// Runs the callbacks of `result`, and returns the value that they reported.
    fn reported(result: EventResult) -> Option<usize> {
        let mut siv = Cursive::new();
        result.process(&mut siv);
        siv.take_user_data()
    }

    fn reporting(slider: SliderView) -> SliderView {
        slider.on_change(|s, value| s.set_user_data(value))
    }

    fn fixed(range: Range<usize>, cells: usize) -> SliderView {
        SliderView::with_range(Orientation::Horizontal, range).length(SizeConstraint::Fixed(cells))
    }

    #[test]
    fn length_does_not_depend_on_steps() {
        for steps in [3, 5, 100] {
            let mut slider = fixed(0..steps, 5);
            assert_eq!(slider.required_size(ROOM), Vec2::new(5, 1));
            assert_eq!(handle(&mut slider), 0);
            slider.set_value(steps - 1);
            assert_eq!(handle(&mut slider), 4);
        }
    }

    #[test]
    fn uses_the_room_it_is_given() {
        let mut full = SliderView::with_range(Orientation::Horizontal, 0..4)
            .length(SizeConstraint::Full)
            .value(3);
        assert_eq!(full.required_size(ROOM), Vec2::new(80, 1));
        assert_eq!(handle(&mut full), 79);

        let mut squeezed = SliderView::horizontal(100).value(99);
        assert_eq!(handle_in(&mut squeezed, Vec2::new(12, 1)), 11);
    }

    #[test]
    fn values_are_in_the_range_units() {
        let mut slider = reporting(SliderView::with_range(Orientation::Horizontal, 3..11));
        assert_eq!(slider.get_value(), 3);
        assert_eq!(reported(slider.set_value(7)), Some(7));
        assert_eq!(slider.get_value(), 7);
        assert_eq!(reported(slider.on_event(Event::Key(Key::Right))), Some(8));
    }

    #[test]
    fn enter_reports_the_value_in_range_units() {
        let mut slider = SliderView::with_range(Orientation::Horizontal, 3..11)
            .value(5)
            .on_enter(|s, value| s.set_user_data(value));
        assert_eq!(reported(slider.on_event(Event::Key(Key::Enter))), Some(5));
    }

    #[test]
    fn values_stay_in_the_range() {
        let mut slider = SliderView::with_range(Orientation::Horizontal, 3..11);
        slider.set_value(20);
        assert_eq!(slider.get_value(), 10);
        slider.set_value(0);
        assert_eq!(slider.get_value(), 3);
        slider.set_range(5..8);
        assert_eq!(slider.get_value(), 5);
    }

    struct Keys {
        orientation: Orientation,
        back: Key,
        forward: Key,
    }

    #[test]
    fn keys_reach_both_ends() {
        let all_keys = [
            Keys {
                orientation: Orientation::Horizontal,
                back: Key::Left,
                forward: Key::Right,
            },
            Keys {
                orientation: Orientation::Vertical,
                back: Key::Up,
                forward: Key::Down,
            },
        ];
        for keys in all_keys {
            // More steps than cells: every key press still moves one step.
            let mut slider =
                SliderView::with_range(keys.orientation, 3..11).length(SizeConstraint::Fixed(4));
            assert!(!slider.on_event(Event::Key(keys.back)).is_consumed());
            for value in 4..=10 {
                assert!(slider.on_event(Event::Key(keys.forward)).is_consumed());
                assert_eq!(slider.get_value(), value);
            }
            assert!(!slider.on_event(Event::Key(keys.forward)).is_consumed());
            assert_eq!(handle(&mut slider), 3);
        }
    }

    #[test]
    fn mouse_reaches_both_ends() {
        for cells in [4, 20] {
            let mut slider = reporting(fixed(3..11, cells));
            slider.layout(Vec2::new(cells, 1));
            assert_eq!(reported(click(&mut slider, cells - 1)), Some(10));
            assert_eq!(reported(click(&mut slider, 0)), Some(3));
            // Dragging past the end stops at the last value.
            assert_eq!(reported(drag(&mut slider, cells + 10)), Some(10));
        }
    }

    #[test]
    fn mouse_reports_only_changes() {
        let mut slider = reporting(fixed(0..3, 60));
        slider.layout(Vec2::new(60, 1));
        assert_eq!(reported(click(&mut slider, 0)), None);
        for cell in 1..10 {
            assert_eq!(reported(drag(&mut slider, cell)), None);
        }
        assert_eq!(reported(drag(&mut slider, 59)), Some(2));
        assert_eq!(reported(drag(&mut slider, 58)), None);
    }

    #[test]
    fn mouse_positions_are_relative_to_the_view() {
        let mut slider = fixed(0..5, 5);
        slider.layout(Vec2::new(5, 1));
        let offset = Vec2::new(10, 3);
        let press = MouseEvent::Press(MouseButton::Left);
        mouse_at(&mut slider, press, Vec2::new(13, 3), offset);
        assert_eq!(slider.get_value(), 3);
    }

    #[test]
    fn presses_outside_are_ignored() {
        let mut slider = reporting(fixed(0..5, 5).value(2));
        slider.layout(Vec2::new(5, 1));
        let press = MouseEvent::Press(MouseButton::Left);
        let offset = Vec2::new(10, 3);
        for position in [Vec2::new(9, 3), Vec2::new(15, 3), Vec2::new(12, 4)] {
            let result = mouse_at(&mut slider, press, position, offset);
            assert!(!result.is_consumed(), "press at {position:?}");
        }
        assert_eq!(slider.get_value(), 2);
    }

    #[test]
    fn clicking_the_handle_keeps_the_value() {
        let sliders = [
            fixed(0..3, 5),
            SliderView::with_range(Orientation::Vertical, 1..11).length(SizeConstraint::Fixed(23)),
        ];
        for mut slider in sliders {
            for value in slider.get_range() {
                slider.set_value(value);
                let cell = handle(&mut slider);
                click(&mut slider, cell);
                assert_eq!(slider.get_value(), value);
            }
        }
    }

    #[test]
    fn clicks_move_the_handle_under_the_pointer() {
        // More steps than cells.
        let mut slider = fixed(0..101, 20);
        for cell in [3, 7, 12] {
            slider.layout(Vec2::new(20, 1));
            click(&mut slider, cell);
            assert_eq!(handle(&mut slider), cell);
        }
    }

    #[test]
    fn empty_sliders_have_no_values() {
        let sliders = [
            SliderView::horizontal(0),
            SliderView::horizontal(0).length(SizeConstraint::Fixed(5)),
            fixed(7..7, 5),
            // Moving forward must not overflow.
            fixed(usize::MAX..usize::MAX, 5),
        ];
        for slider in sliders {
            let mut slider = reporting(slider);
            let size = slider.required_size(ROOM);
            assert!(handles_in(&mut slider, size).is_empty());
            for key in [Key::Left, Key::Right] {
                assert!(!slider.on_event(Event::Key(key)).is_consumed());
            }
            for cell in 0..size.x {
                assert!(!click(&mut slider, cell).is_consumed());
            }
        }
    }

    #[test]
    fn important_area_is_the_handle() {
        let mut slider = SliderView::with_range(Orientation::Vertical, 0..101)
            .length(SizeConstraint::Fixed(20))
            .value(100);
        let size = slider.required_size(ROOM);
        let handle = handle(&mut slider);
        assert_eq!(
            slider.important_area(size),
            Rect::from_size((0, handle), (1, 1))
        );
    }

    #[test]
    fn max_value_constructors_draw_one_cell_per_step() {
        let mut slider = SliderView::horizontal(15);
        assert_eq!(slider.get_range(), 0..15);
        assert_eq!(slider.required_size(ROOM), Vec2::new(15, 1));
        assert_eq!(
            SliderView::vertical(15).required_size(ROOM),
            Vec2::new(1, 15)
        );
        for value in [0, 7, 14] {
            slider.set_value(value);
            assert_eq!(handle(&mut slider), value);
        }
        // Extra room is left empty.
        assert_eq!(handle_in(&mut slider, Vec2::new(40, 1)), 14);
    }

    #[cfg(feature = "builder")]
    #[test]
    fn from_config() {
        let build = |config: &str| -> Box<SliderView> {
            let config: crate::builder::Config = yaml_serde::from_str(config).unwrap();
            let view = crate::builder::Context::new().build(&config).unwrap();
            view.unwrap().downcast().ok().expect("a SliderView")
        };
        let legacy = build("SliderView: {orientation: horizontal, max_value: 5}");
        assert_eq!(legacy.get_range(), 0..5);
        assert_eq!(legacy.get_length(), SizeConstraint::Free);
        let config = r#"
            SliderView:
                orientation: vertical
                min_value: 3
                max_value: 11
                length: {fixed: 20}
        "#;
        let slider = build(config);
        assert_eq!(slider.get_range(), 3..11);
        assert_eq!(slider.get_length(), SizeConstraint::Fixed(20));
    }
}

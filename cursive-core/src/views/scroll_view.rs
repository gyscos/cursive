use crate::{
    Cursive, Printer, Rect, Vec2, With,
    direction::Direction,
    event::{AnyCb, Event, EventResult},
    view::{CannotFocus, ScrollAnchor, ScrollStrategy, Selector, View, ViewNotFound, scroll},
};

use std::sync::Arc;

type InnerScrollCallback<V> = dyn Fn(&mut ScrollView<V>, Rect) -> EventResult + Send + Sync;
type ScrollCallback = dyn Fn(&mut Cursive, Rect) + Send + Sync;

/// Wraps a view in a scrollable area.
///
/// By default, the scroll offset stays the same when the content changes. With
/// [`ScrollAnchor::ImportantArea`] (see
/// [`set_scroll_anchor`](Self::set_scroll_anchor)), the important area of the
/// content (the selected item of a [`SelectView`](crate::views::SelectView),
/// the focused child of a layout...) stays on the same row of the screen
/// instead, if its top row was in view. This follows any change of the content:
/// a view following a [`Shared`](crate::utils::shared::Shared) value, as well
/// as a change that the application makes, such as a longer text above a
/// focused button. Only content that reports another important area than the
/// one shown, because it was replaced or refocused, keeps its scroll offset.
/// A [`SelectView`](crate::views::SelectView) changed through its own methods,
/// such as [`insert_item`](crate::views::SelectView::insert_item) above the
/// selection, counts as refocused: its selection index moves right away.
pub struct ScrollView<V> {
    /// The wrapped view.
    inner: V,

    core: scroll::Core,

    // The inner view's layout key at our last layout: the scroll cache is
    // only valid while it doesn't change.
    inner_key: Option<u64>,

    // What stays in place when the inner view changes.
    scroll_anchor: ScrollAnchor,

    // The inner view's important area after our last layout or event, while anchoring: where
    // the user saw it. `None` until it is laid out.
    shown_area: Option<Rect>,

    // Where the inner view's important area showed before it changed, noted until the next
    // layout: views following a value catch up as soon as they are measured.
    note: Option<Note>,

    on_scroll: Arc<InnerScrollCallback<V>>,
}

// Where a `ScrollView` showed the important area of its content when the content changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotedRow {
    // Out of view, or on a view without a visible cell: the offset stays.
    OutOfView,
    // The row of the view that showed the top of the area.
    At(usize),
}

// A row noted for the next layout that shows the content, at least one cell of it.
struct Note {
    row: NotedRow,
    // The important area after the content was last measured, if it was. Another area at the
    // layout means that the application moved it (`set_selection`...), which keeps the offset.
    measured_area: Option<Rect>,
}

new_default!(ScrollView<V: Default>);

impl_scroller!(ScrollView<V>::core);

impl<V> ScrollView<V> {
    /// Creates a new ScrollView around `view`.
    pub fn new(inner: V) -> Self {
        ScrollView {
            inner,
            core: scroll::Core::new(),
            inner_key: None,
            scroll_anchor: ScrollAnchor::Offset,
            shown_area: None,
            note: None,
            on_scroll: Arc::new(|_, _| EventResult::Ignored),
        }
    }
}
impl<V: 'static> ScrollView<V> {
    /// Returns the viewport in the inner content.
    pub fn content_viewport(&self) -> Rect {
        self.core.content_viewport()
    }

    /// Returns the size of the content view, as it was on the last layout
    /// phase.
    ///
    /// This is only the size the content _thinks_ it has, and may be larger
    /// than the actual size used by this `ScrollView`.
    pub fn inner_size(&self) -> Vec2 {
        self.core.inner_size()
    }

    /// Returns `true` if the top row of the content is in view.
    pub fn is_at_top(&self) -> bool {
        self.content_viewport().top() == 0
    }

    /// Returns `true` if the bottom row of the content is in view.
    pub fn is_at_bottom(&self) -> bool {
        // The viewport indicates which row is in view.
        // So the bottom row will be (height - 1)
        (1 + self.content_viewport().bottom()) >= self.inner_size().y
    }

    /// Return `true` if the left-most column of the content is in view.
    pub fn is_at_left_edge(&self) -> bool {
        self.content_viewport().left() == 0
    }

    /// Return `true` if the right-most column of the content is in view.
    pub fn is_at_right_edge(&self) -> bool {
        // The viewport indicates which row is in view.
        // So the right-most column will be (width - 1)
        (1 + self.content_viewport().right()) >= self.inner_size().x
    }

    /// Defines the way scrolling is adjusted on content or size change.
    ///
    /// The scroll strategy defines how the scrolling position is adjusted
    /// when the size of the view or the content change.
    ///
    /// It is reset to `ScrollStrategy::KeepRow` whenever the user scrolls
    /// manually.
    pub fn set_scroll_strategy(&mut self, strategy: ScrollStrategy) -> EventResult
    where
        V: View,
    {
        self.scroll_operation(|s| s.core.set_scroll_strategy(strategy))
    }

    /// Defines the way scrolling is adjusted on content or size change.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn scroll_strategy(self, strategy: ScrollStrategy) -> Self
    where
        V: View,
    {
        self.with(|s| {
            s.set_scroll_strategy(strategy);
        })
    }

    /// Defines what stays in place when the content changes.
    ///
    /// Defaults to [`ScrollAnchor::Offset`]. With
    /// [`ScrollAnchor::ImportantArea`], the view starts tracking the important
    /// area at its next layout: changes made before it keep the offset.
    ///
    /// Like those of the [`ScrollStrategy`], the offset changes that anchoring
    /// makes happen during layout, and don't run the `on_scroll` callbacks.
    pub fn set_scroll_anchor(&mut self, scroll_anchor: ScrollAnchor) {
        self.scroll_anchor = scroll_anchor;
        self.shown_area = None;
        self.note = None;
    }

    /// Defines what stays in place when the content changes.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn scroll_anchor(self, scroll_anchor: ScrollAnchor) -> Self {
        self.with(|s| s.set_scroll_anchor(scroll_anchor))
    }

    /// Control whether scroll bars are visible.
    ///
    /// Defaults to `true`.
    pub fn set_show_scrollbars(&mut self, show_scrollbars: bool) {
        self.core.set_show_scrollbars(show_scrollbars);
    }

    /// Control whether scroll bars are visible.
    ///
    /// Chainable variant
    #[must_use]
    pub fn show_scrollbars(self, show_scrollbars: bool) -> Self {
        self.with(|s| s.set_show_scrollbars(show_scrollbars))
    }

    /// Sets the scroll offset to the given value
    pub fn set_offset<S>(&mut self, offset: S) -> EventResult
    where
        V: View,
        S: Into<Vec2>,
    {
        self.scroll_operation(|s| s.core.set_offset(offset))
    }

    /// Controls whether this view can scroll vertically.
    ///
    /// Defaults to `true`.
    pub fn set_scroll_y(&mut self, enabled: bool) -> EventResult {
        self.core.set_scroll_y(enabled);

        // Egh~~ this is not actually a scroll operation, it cannot _by itself_ cause a callback.
        self.on_scroll_callback()
    }

    /// Controls whether this view can scroll horizontally.
    ///
    /// Defaults to `false`.
    pub fn set_scroll_x(&mut self, enabled: bool) -> EventResult {
        self.core.set_scroll_x(enabled);

        self.on_scroll_callback()
    }

    /// Controls whether this view can scroll vertically.
    ///
    /// Defaults to `true`.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn scroll_y(self, enabled: bool) -> Self {
        self.with(|s| {
            s.set_scroll_y(enabled);
        })
    }

    /// Controls whether this view can scroll horizontally.
    ///
    /// Defaults to `false`.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn scroll_x(self, enabled: bool) -> Self {
        self.with(|s| {
            s.set_scroll_x(enabled);
        })
    }

    /// Programmatically scroll to the top of the view.
    pub fn scroll_to_top(&mut self) -> EventResult
    where
        V: View,
    {
        self.scroll_operation(|s| s.core.scroll_to_top())
    }

    /// Programmatically scroll to the bottom of the view.
    pub fn scroll_to_bottom(&mut self) -> EventResult
    where
        V: View,
    {
        self.scroll_operation(|s| s.core.scroll_to_bottom())
    }

    /// Programmatically scroll to the leftmost side of the view.
    pub fn scroll_to_left(&mut self) -> EventResult
    where
        V: View,
    {
        self.scroll_operation(|s| s.core.scroll_to_left())
    }

    /// Programmatically scroll to the rightmost side of the view.
    pub fn scroll_to_right(&mut self) -> EventResult
    where
        V: View,
    {
        self.scroll_operation(|s| s.core.scroll_to_right())
    }

    /// Programmatically scroll until the child's important area is in view.
    pub fn scroll_to_important_area(&mut self) -> EventResult
    where
        V: View,
    {
        self.scroll_operation(|s| {
            let important_area = s.inner.important_area(s.core.last_outer_size());
            s.core.scroll_to_rect(important_area)
        })
    }

    /// Returns the wrapped view.
    pub fn into_inner(self) -> V {
        self.inner
    }

    /// Sets a callback to be run whenever scrolling happens.
    ///
    /// This lets the callback access the `ScrollView` itself (and its child)
    /// if necessary.
    ///
    /// If you just need to run a callback on `&mut Cursive`, consider
    /// `set_on_scroll`.
    #[crate::callback_helpers]
    pub fn set_on_scroll_inner<F>(&mut self, on_scroll: F)
    where
        F: FnMut(&mut Self, Rect) -> EventResult + 'static + Send + Sync,
    {
        self.on_scroll = Arc::new(immut2!(on_scroll; else EventResult::Ignored));
    }

    /// Sets a callback to be run whenever scrolling happens.
    #[crate::callback_helpers]
    pub fn set_on_scroll<F>(&mut self, on_scroll: F)
    where
        F: FnMut(&mut Cursive, Rect) + 'static + Send + Sync,
    {
        let on_scroll: Arc<ScrollCallback> = Arc::new(immut2!(on_scroll));

        self.set_on_scroll_inner(move |_, rect| {
            let on_scroll = Arc::clone(&on_scroll);
            EventResult::with_cb(move |siv| on_scroll(siv, rect))
        })
    }

    /// Wrap a function and only calls it if the second parameter changed.
    ///
    /// Not 100% generic, only works for our use-case here.
    fn skip_unchanged<F, T, R, I>(
        mut f: F,
        mut if_skipped: I,
    ) -> impl for<'a> FnMut(&'a mut T, Rect) -> R + Send + Sync
    where
        F: for<'a> FnMut(&'a mut T, Rect) -> R + 'static + Send + Sync,
        I: FnMut() -> R + 'static + Send + Sync,
    {
        let mut previous = Rect::from_size((0, 0), (0, 0));
        move |t, r| {
            if r != previous {
                previous = r;
                f(t, r)
            } else {
                if_skipped()
            }
        }
    }

    /// Sets a callback to be run whenever the scroll offset changes.
    #[crate::callback_helpers]
    pub fn set_on_scroll_change_inner<F>(&mut self, on_scroll: F)
    where
        F: FnMut(&mut Self, Rect) -> EventResult + 'static + Send + Sync,
    {
        self.set_on_scroll_inner(Self::skip_unchanged(on_scroll, || EventResult::Ignored));
    }

    /// Sets a callback to be run whenever the scroll offset changes.
    #[crate::callback_helpers]
    pub fn set_on_scroll_change<F>(&mut self, on_scroll: F)
    where
        F: FnMut(&mut Cursive, Rect) + 'static + Send + Sync,
    {
        self.set_on_scroll(Self::skip_unchanged(on_scroll, || ()));
    }

    /// Sets a callback to be run whenever scrolling happens.
    ///
    /// This lets the callback access the `ScrollView` itself (and its child)
    /// if necessary.
    ///
    /// If you just need to run a callback on `&mut Cursive`, consider
    /// `set_on_scroll`.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn on_scroll_inner<F>(self, on_scroll: F) -> Self
    where
        F: Fn(&mut Self, Rect) -> EventResult + 'static + Send + Sync,
    {
        self.with(|s| s.set_on_scroll_inner(on_scroll))
    }

    /// Sets a callback to be run whenever scrolling happens.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn on_scroll<F>(self, on_scroll: F) -> Self
    where
        F: FnMut(&mut crate::Cursive, Rect) + 'static + Send + Sync,
    {
        self.with(|s| s.set_on_scroll(on_scroll))
    }

    fn scroll_operation<F>(&mut self, f: F) -> EventResult
    where
        V: View,
        F: FnOnce(&mut Self),
    {
        self.refresh();

        f(self);

        self.on_scroll_callback()
    }

    fn refresh(&mut self)
    where
        V: View,
    {
        // Note: the child may have changed since the last call to layout().
        // We really should update that.
        // Ideally, we would only fetch the last inner size and update that.
        self.layout(self.core.last_outer_size());
    }

    /// Run any callback after scrolling.
    fn on_scroll_callback(&mut self) -> EventResult {
        let viewport = self.content_viewport();
        let on_scroll = Arc::clone(&self.on_scroll);
        (on_scroll)(self, viewport)
    }

    inner_getters!(self.inner: V);
}

impl<V: View> ScrollView<V> {
    // Did the inner view change since our last layout (and cached size)?
    //
    // This relies on layout keys rather than `needs_relayout`, which some
    // views don't report reliably.
    fn inner_changed(&self) -> bool {
        self.inner_key != Some(self.inner.layout_key())
    }

    // Notes where the important area shows, if the content changed and it wasn't noted yet since
    // the last layout: before the content is first measured, it is where the user last saw it.
    // Parents may measure and lay out in separate passes.
    //
    // The content may report another area than the one shown: the application replaced it or
    // moved its focus, and the user never saw that area. Nothing is noted then.
    fn note_row(&mut self, inner_changed: bool) {
        if !inner_changed || self.note.is_some() {
            return;
        }
        let Some(shown) = self.shown_area else {
            return;
        };
        let area = self.important_area_now();
        // At least one cell, even when the view shows none.
        let viewport = self.core.content_viewport();
        // Only the top row counts: an area that starts above the view isn't kept in place.
        let row = if area == shown
            && self.shows_content()
            && (viewport.top()..=viewport.bottom()).contains(&area.top())
        {
            NotedRow::At(area.top() - viewport.top())
        } else {
            NotedRow::OutOfView
        };
        self.note = Some(Note {
            row,
            measured_area: None,
        });
    }

    // Forgets the noted row if the application moved the important area since the content was
    // measured.
    fn check_note(&mut self) {
        let Some(measured) = self.note.as_ref().and_then(|note| note.measured_area) else {
            return;
        };
        if measured == self.important_area_now() {
            return;
        }
        if let Some(note) = &mut self.note {
            note.row = NotedRow::OutOfView;
        }
    }

    // Whether the last layout left at least one cell for the content: a scrollbar can take the
    // whole width, and a view can shrink to no rows with its content (an empty list).
    fn shows_content(&self) -> bool {
        let available = self.core.last_available_size();
        available.x > 0 && available.y > 0
    }

    fn important_area_now(&self) -> Rect {
        self.inner.important_area(self.core.inner_size())
    }
}

impl<V> View for ScrollView<V>
where
    V: View,
{
    fn layout_key(&self) -> u64 {
        let enabled = self.core.is_enabled();
        crate::view::combine_layout_key(
            crate::view::layout_key_seed::<Self>(),
            &(
                self.inner.layout_key(),
                enabled.x,
                enabled.y,
                self.core.get_show_scrollbars(),
                self.core.get_scrollbar_padding(),
            ),
        )
    }

    fn draw(&self, printer: &Printer) {
        scroll::draw(self, printer, |s, p| s.inner.draw(p));
    }

    fn on_event(&mut self, event: Event) -> EventResult {
        // The area is still the one shown, unless the content changed it since.
        let was_shown =
            self.shown_area.is_some() && self.shown_area == Some(self.important_area_now());
        let result = scroll::on_event(
            self,
            event,
            |s, e| s.inner.on_event(e),
            |s, si| s.inner.important_area(si),
        );
        self.shown_area = match result {
            _ if !was_shown => None,
            EventResult::Ignored => self.shown_area,
            // The event may have moved it, and then we scrolled to show it.
            EventResult::Consumed(_) => Some(self.important_area_now()),
        };
        if matches!(result, EventResult::Consumed(_)) {
            // What the user sees changed since the row was noted.
            self.note = None;
        }
        match result {
            EventResult::Ignored => EventResult::Ignored,
            // If the event was consumed, then we may have scrolled.
            other => other.and(self.on_scroll_callback()),
        }
    }

    fn layout(&mut self, size: Vec2) {
        // Read once: the inner view may change while it's measured, and the next layout must
        // then measure it again.
        let inner_key = self.inner.layout_key();
        let inner_changed = self.inner_key != Some(inner_key);
        if self.scroll_anchor == ScrollAnchor::ImportantArea {
            self.check_note();
            self.note_row(inner_changed);
        }
        scroll::layout(
            self,
            size,
            inner_changed,
            |s, si| s.inner.layout(si),
            |s, c| s.inner.required_size(c),
        );
        match self.note.take() {
            // Nothing shows (a list that is empty for now): keep the row for when it does.
            Some(note) if !self.shows_content() => {
                self.note = Some(Note {
                    measured_area: Some(self.important_area_now()),
                    ..note
                });
            }
            Some(Note {
                row: NotedRow::At(screen_row),
                ..
            }) => {
                // Keep it on the same row of the screen, which the view may have lost.
                let last_row = self.core.last_available_size().y.saturating_sub(1);
                let top = self.important_area_now().top();
                self.core.show_row_at(top, screen_row.min(last_row));
            }
            Some(Note {
                row: NotedRow::OutOfView,
                ..
            })
            | None => (),
        }
        if self.scroll_anchor == ScrollAnchor::ImportantArea {
            self.shown_area = Some(self.important_area_now());
        }
        self.inner_key = Some(inner_key);
    }

    fn needs_relayout(&self) -> bool {
        self.core.needs_relayout() || self.inner.needs_relayout()
    }

    fn required_size(&mut self, constraint: Vec2) -> Vec2 {
        // eprintln!("Top constraint: {constraint:?}");
        let inner_changed = self.inner_changed();
        if self.scroll_anchor == ScrollAnchor::ImportantArea {
            self.check_note();
            self.note_row(inner_changed);
        }
        let size = scroll::required_size(self, constraint, inner_changed, |s, c| {
            s.inner.required_size(c)
        });
        if self.note.is_some() {
            let area = self.important_area_now();
            if let Some(note) = &mut self.note {
                note.measured_area = Some(area);
            }
        }
        size
    }

    fn call_on_any(&mut self, selector: &Selector, cb: AnyCb) {
        // TODO: should we scroll_to_important_area here?
        // The callback may change the focus or some other thing.
        self.inner.call_on_any(selector, cb)
    }

    fn focus_view(&mut self, selector: &Selector) -> Result<EventResult, ViewNotFound> {
        self.inner.focus_view(selector).inspect(|_res| {
            self.scroll_to_important_area();
        })
    }

    fn take_focus(&mut self, source: Direction) -> Result<EventResult, CannotFocus> {
        // If the inner view takes focus, re-align the important area.
        match self.inner.take_focus(source) {
            Ok(res) => {
                // Don't do anything if we come from `None`
                if source != Direction::none() {
                    self.scroll_to_important_area();

                    // Note: we can't really return an `EventResult` here :(
                    self.on_scroll_callback();
                }
                Ok(res)
            }
            Err(CannotFocus) => self
                .core
                .is_scrolling()
                .any()
                .then(EventResult::consumed)
                .ok_or(CannotFocus),
        }
    }

    fn important_area(&self, size: Vec2) -> Rect {
        scroll::important_area(self, size, |s, si| s.inner.important_area(si))
    }
}

#[crate::blueprint(ScrollView::new(view))]
struct Blueprint {
    view: crate::views::BoxedView,

    scroll_x: Option<bool>,
    scroll_y: Option<bool>,
    scroll_strategy: Option<ScrollStrategy>,
    scroll_anchor: Option<ScrollAnchor>,
    show_scrollbars: Option<bool>,

    on_scroll: Option<_>,
    on_scroll_inner: Option<_>,

    on_scroll_change: Option<_>,
    on_scroll_change_inner: Option<_>,
}

// ```yaml
// - TextView
//     content: $content
//     with:
//         - name: text
//         - scroll: true
// ```
crate::manual_blueprint!(with scroll, |config, context| {
    use crate::builder::{Config, Error};

    // Value could be:
    // - Null (y-scroll)
    // - Boolean (y-scroll?)
    // - Array of strings [x y]
    // - XY<bool>
    //      - Array of booleans
    //      - x: bool, y: bool
    // TODO: Simplify? Re-use Resolvable for XY<bool>?
    let (x, y) = match config {
        Config::Null => (false, true),
        Config::Bool(b) => (false, *b),
        Config::String(s) if s == "x" => (true, false),
        Config::String(s) if s == "y" => (false, true),
        Config::Array(array) if array.len() <= 2 => {
            let mut xy = [false, false];

            // Sooo right now we allow `- scroll: [x, true]` and it'll return (true, true)
            // Do we care enough to reject it?
            for (i, value) in array.iter().enumerate() {
                match value {
                    Config::String(v) if v == "x" => xy[0] = true,
                    Config::String(v) if v == "y" => xy[1] = true,
                    // Anything else we try to resolve as bool. Maybe variable?
                    other => xy[i] = context.resolve(other)?,
                }
            }

            (xy[0], xy[1])
        }
        Config::Object(_) => {
            let x = context.resolve_or(&config["x"], false)?;
            let y = context.resolve_or(&config["y"], false)?;
            (x, y)
        }
        _ => return Err(Error::invalid_config("Expected differently", config)),
    };

    Ok(move |view| ScrollView::new(view).scroll_x(x).scroll_y(y))
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Key, MouseEvent};
    use crate::utils::shared::Shared;
    use crate::view::{Finder, Nameable, Resizable, Scrollable};
    use crate::views::NamedView;
    use crate::views::{Button, LinearLayout, SelectView, TextContent, TextView};

    const SIZE: Vec2 = Vec2::new(20, 10);

    fn lines(count: usize) -> String {
        vec!["line"; count].join("\n")
    }

    // A text following `text`, then 30 buttons.
    fn form(text: &Shared<String>) -> LinearLayout {
        let mut layout = LinearLayout::vertical().child(TextView::live(text));
        for i in 0..30 {
            layout.add_child(Button::new(format!("b{i}"), |_| ()));
        }
        layout
    }

    fn anchored<V: View>(view: V) -> ScrollView<V> {
        view.scrollable().scroll_anchor(ScrollAnchor::ImportantArea)
    }

    // Rows 0 to 29, the 8th selected.
    fn select(list: &Shared<Vec<u32>>) -> SelectView<u32> {
        SelectView::new()
            .items_source(list, |id| *id, |id| format!("row {id}"))
            .selected(8)
    }

    #[test]
    fn by_default_the_offset_stays_when_the_content_changes() {
        let mut view = LinearLayout::vertical()
            .child(TextView::new(lines(5)).with_name("text"))
            .child(Button::new("Next", |_| ()))
            .scrollable();
        view.layout(SIZE);
        let _ = view.take_focus(Direction::none());
        view.layout(SIZE);

        view.call_on_name("text", |text: &mut TextView| text.set_content(lines(30)));
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), 0);
    }

    #[test]
    fn a_focused_child_keeps_its_row_when_the_text_above_it_grows() {
        let text = Shared::new(lines(5));
        let mut view = anchored(form(&text));
        view.layout(SIZE);
        let _ = view.get_inner_mut().set_focus_index(3);
        view.layout(SIZE);

        text.set(lines(8));
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), 3);
    }

    #[test]
    fn a_first_layout_starts_at_the_top() {
        let mut layout = form(&Shared::new(lines(5)));
        let _ = layout.set_focus_index(3);
        let mut view = anchored(layout);
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), 0);
    }

    #[test]
    fn an_event_before_the_first_layout_starts_at_the_top() {
        let mut layout = form(&Shared::new(lines(5)));
        let _ = layout.set_focus_index(3);
        let mut view = anchored(layout);
        let _ = view.on_event(Event::Refresh);
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), 0);
    }

    #[test]
    fn replaced_content_starts_where_the_view_was() {
        let mut view = anchored(form(&Shared::new(lines(5))));
        view.layout(SIZE);

        let mut layout = form(&Shared::new(lines(5)));
        let _ = layout.set_focus_index(3);
        *view.get_inner_mut() = layout;
        // Even after an event.
        let _ = view.on_event(Event::Refresh);
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), 0);
    }

    #[test]
    fn sticking_to_the_bottom_wins() {
        let text = Shared::new(lines(5));
        let mut view = anchored(form(&text)).scroll_strategy(ScrollStrategy::StickToBottom);
        view.layout(SIZE);
        let _ = view.get_inner_mut().set_focus_index(28);
        view.layout(SIZE);

        text.set(lines(8));
        view.layout(SIZE);
        assert!(view.is_at_bottom());
    }

    #[test]
    fn a_selection_that_the_application_moves_after_a_measure_keeps_the_offset() {
        let list = Shared::new((0..30).collect::<Vec<u32>>());
        let mut view = anchored(select(&list));
        view.layout(SIZE);

        // Measured first: the list catches up, and the row of the selected item is noted.
        list.set((0..30).rev().collect());
        view.required_size(SIZE);
        view.get_inner_mut().set_selection(25);
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), 0);
    }

    #[test]
    fn a_selection_moved_between_two_measures_keeps_the_offset() {
        let list = Shared::new((0..30).collect::<Vec<u32>>());
        let mut view = anchored(select(&list));
        view.layout(SIZE);

        list.set((0..30).rev().collect());
        view.required_size(SIZE);
        view.get_inner_mut().set_selection(25);
        // Measured again before the layout.
        view.required_size(SIZE);
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), 0);
    }

    #[test]
    fn content_replaced_between_two_measures_keeps_the_offset() {
        let list = Shared::new((0..30).collect::<Vec<u32>>());
        let mut view = anchored(select(&list));
        view.layout(SIZE);

        list.set((0..30).rev().collect());
        view.required_size(SIZE);
        let other = Shared::new((0..30).collect::<Vec<u32>>());
        *view.get_inner_mut() = select(&other).selected(25);
        view.required_size(SIZE);
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), 0);
    }

    #[test]
    fn a_selection_that_comes_back_after_an_empty_list_keeps_its_row() {
        let list = Shared::new((0..30).collect::<Vec<u32>>());
        let mut view = anchored(select(&list).selected(20));
        view.layout(SIZE);
        view.scroll_to_important_area();
        let before = view.content_viewport().top();

        // A search that briefly matches nothing, measured then laid out as parents do.
        list.set(vec![]);
        view.required_size(SIZE);
        view.layout(SIZE);
        list.set((0..30).collect());
        view.required_size(SIZE);
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), before);
        assert_eq!(view.get_inner().selected_id(), Some(20));
    }

    #[test]
    fn a_search_that_matches_nothing_then_everything_keeps_the_selected_row() {
        // As in the `contacts` example: a fixed-size list of the rows matching a query.
        let rows = Shared::new((0..30).collect::<Vec<u32>>());
        let query = Shared::new(String::new());
        let found = rows.map2(&query, |rows, query| {
            rows.iter()
                .copied()
                .filter(|id| id.to_string().contains(query.as_str()))
                .collect::<Vec<u32>>()
        });
        let list = SelectView::new()
            .items_source(found, |id| *id, |id| format!("row {id}"))
            .selected(20)
            .with_name("list");
        let mut view = LinearLayout::vertical()
            .child(TextView::new("Search"))
            .child(anchored(list).with_name("scroll").fixed_size((20, 10)));
        view.layout(Vec2::new(20, 11));
        view.call_on_name(
            "scroll",
            |scroll: &mut ScrollView<NamedView<SelectView<u32>>>| scroll.scroll_to_important_area(),
        );
        let top = |view: &mut LinearLayout| {
            view.call_on_name(
                "scroll",
                |scroll: &mut ScrollView<NamedView<SelectView<u32>>>| {
                    scroll.content_viewport().top()
                },
            )
        };
        let before = top(&mut view);

        query.set(String::from("x"));
        view.layout(Vec2::new(20, 11));
        query.set(String::new());
        view.layout(Vec2::new(20, 11));
        assert_eq!(top(&mut view), before);
    }

    #[test]
    fn a_view_without_visible_columns_keeps_the_offset() {
        let list = Shared::new((0..30).collect::<Vec<u32>>());
        let mut view = anchored(select(&list));
        view.layout(SIZE);
        // The scrollbar takes the whole width.
        let narrow = Vec2::new(2, SIZE.y);
        view.layout(narrow);
        assert_eq!(view.core.last_available_size().x, 0);

        list.set((0..30).rev().collect());
        view.layout(narrow);
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), 0);
    }

    #[test]
    fn a_view_without_rows_keeps_the_offset() {
        let list = Shared::new((0..30).collect::<Vec<u32>>());
        let mut view = anchored(select(&list).selected(0));
        view.layout(SIZE);
        let hidden = Vec2::new(SIZE.x, 0);
        view.layout(hidden);

        // The selected item was on no row.
        list.set((0..30).rev().collect());
        view.layout(hidden);
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), 0);
    }

    #[test]
    fn a_selected_item_keeps_its_row_when_its_list_changes() {
        let list = Shared::new((0..10).collect::<Vec<u32>>());
        let mut view = anchored(select(&list));
        let size = Vec2::new(10, 3);
        view.layout(size);
        view.scroll_to_important_area();
        // Rows 6 to 8 are in view: the selection is on the last one.
        assert_eq!(view.content_viewport().top(), 6);

        // Measured first, as parents do: the list catches up then.
        list.set((3..10).collect());
        view.required_size(size);
        view.layout(size);
        assert_eq!(view.get_inner().selected_id(), Some(5));
        assert_eq!(view.content_viewport().top(), 3);

        // Out of view, it stays out of view.
        view.scroll_to_top();
        list.set((0..10).collect());
        view.layout(size);
        assert_eq!(view.content_viewport().top(), 0);
    }

    #[test]
    fn a_selected_item_stays_in_a_view_that_shrinks() {
        let list = Shared::new((0..30).collect::<Vec<u32>>());
        let mut view = anchored(select(&list));
        view.layout(Vec2::new(10, 10));

        // On the 9th row of the screen, in a view that now has 5.
        list.set((5..30).rev().collect());
        view.layout(Vec2::new(10, 5));
        let selected = view.get_inner().selected_id().unwrap();
        assert_eq!(view.content_viewport().bottom(), selected);
    }

    #[test]
    fn a_selected_item_keeps_its_row_after_the_wheel_scrolled() {
        let list = Shared::new((0..30).collect::<Vec<u32>>());
        let mut view = anchored(select(&list));
        view.layout(SIZE);
        let _ = view.on_event(Event::Mouse {
            offset: Vec2::zero(),
            position: Vec2::new(1, 1),
            event: MouseEvent::WheelDown,
        });
        // The selection is on the 6th row of the screen.
        assert_eq!(view.content_viewport().top(), 3);

        list.set((0..30).rev().collect());
        view.layout(SIZE);
        // 8 is now at index 21.
        assert_eq!(view.content_viewport().top(), 16);
    }

    #[test]
    fn a_nested_scroll_view_keeps_its_row_when_its_parent_scrolls() {
        let list = Shared::new((0..30).collect::<Vec<u32>>());
        let inner = anchored(select(&list)).with_name("inner").fixed_height(5);
        let mut view = LinearLayout::vertical()
            .child(inner)
            .child(TextView::new(lines(20)))
            .scrollable();
        view.layout(SIZE);
        let _ = view.take_focus(Direction::none());
        // 9 is selected, on the last row of the inner view.
        let _ = view.on_event(Event::Key(Key::Down));
        view.layout(SIZE);

        // The parent lays out its content outside of a refresh.
        list.set((5..30).collect());
        view.scroll_to_top();
        let inner = view
            .call_on_name("inner", |inner: &mut ScrollView<SelectView<u32>>| {
                inner.content_viewport()
            })
            .unwrap();
        assert_eq!(inner.bottom(), 4);
    }

    #[cfg(feature = "builder")]
    #[test]
    fn the_blueprint_sets_the_scroll_anchor() {
        let build = |config: &str| {
            let config: crate::builder::Config = yaml_serde::from_str(config).unwrap();
            crate::builder::Context::new().build(&config)
        };
        let scroll_anchor = |config: &str| {
            let mut view = build(config).unwrap();
            view.downcast_mut::<ScrollView<crate::views::BoxedView>>()
                .unwrap()
                .scroll_anchor
        };
        let content = "view: {TextView: {content: hi}}";
        assert_eq!(
            scroll_anchor(&format!("ScrollView: {{{content}}}")),
            ScrollAnchor::Offset
        );
        assert_eq!(
            scroll_anchor(&format!(
                "ScrollView: {{{content}, scroll_anchor: important_area}}"
            )),
            ScrollAnchor::ImportantArea
        );
        assert!(build(&format!("ScrollView: {{{content}, scroll_anchor: nope}}")).is_err());
    }

    #[test]
    fn a_selected_item_keeps_its_row_when_measured_and_laid_out_in_separate_passes() {
        let list = Shared::new((0..30).collect::<Vec<u32>>());
        let mut view = LinearLayout::vertical().child(anchored(select(&list)).fixed_height(10));
        view.layout(Vec2::new(20, 10));

        // 8 moves from the 9th row of the screen to index 21.
        list.set((0..30).rev().collect());
        view.required_size(Vec2::new(20, 10));
        view.layout(Vec2::new(20, 10));
        let viewport = view
            .get_child_mut(0)
            .and_then(|child| {
                child.downcast_mut::<crate::views::ResizedView<ScrollView<SelectView<u32>>>>()
            })
            .map(|child| child.get_inner().content_viewport())
            .unwrap();
        assert_eq!(viewport.top(), 13);
    }

    // Shows `content`, which another thread changes once while this view is measured.
    struct ChangedWhileMeasured {
        view: TextView,
        content: TextContent,
        next: Option<String>,
    }

    impl View for ChangedWhileMeasured {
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
                self.content.set_content(next);
            }
            size
        }
    }

    #[test]
    fn a_change_while_the_content_is_measured_is_measured_next() {
        let size = Vec2::new(10, 3);
        let content = TextContent::new("one");
        let mut view = ScrollView::new(ChangedWhileMeasured {
            view: TextView::new_with_content(content.clone()),
            content,
            next: Some(String::from("1\n2\n3\n4\n5")),
        });
        view.layout(size);

        // The next refresh, which the change triggers.
        view.layout(size);
        assert_eq!(view.core.inner_size().y, 5);
    }

    #[test]
    fn a_popup_select_view_keeps_its_row_when_its_list_changes() {
        let list = Shared::new((0..5).collect::<Vec<u32>>());
        let popup = SelectView::new()
            .items_source(&list, |id| *id, |id| format!("row {id}"))
            .selected(2)
            .popup();
        let mut view = anchored(
            LinearLayout::vertical()
                .child(TextView::new(lines(20)))
                .child(popup)
                .child(TextView::new(lines(20))),
        );
        let _ = view.take_focus(Direction::none());
        view.layout(SIZE);
        view.set_offset((0, 15));

        // The selected item is now the first one: the popup, one row tall, didn't move.
        list.set(vec![2, 0, 1, 3, 4]);
        view.layout(SIZE);
        assert_eq!(view.content_viewport().top(), 15);
    }

    #[test]
    fn an_event_between_a_measure_and_a_layout_moves_the_selection_from_where_it_shows() {
        let list = Shared::new((0..30).collect::<Vec<u32>>());
        let mut view = anchored(select(&list));
        view.layout(SIZE);

        // 8 moves to index 21, and the user moves to 9, at index 20, before the next layout.
        list.set((0..30).rev().collect());
        view.required_size(SIZE);
        let _ = view.on_event(Event::Key(Key::Up));
        view.layout(SIZE);
        // Scrolled to show it on the last row, by the event.
        assert_eq!(view.content_viewport().top(), 11);
    }
}

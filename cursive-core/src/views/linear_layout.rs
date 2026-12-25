/// Event fired when the view is about to lose focus.
use crate::{
    Printer, Vec2, With, direction,
    event::{AnyCb, Event, EventResult, Key, WheelPosition},
    rect::Rect,
    view::{
        CannotFocus, IntoBoxedView, Selector, View, ViewNotFound, combine_layout_key,
        fresh_layout_key,
        layout_pass::{current_pass, in_layout_pass},
    },
};
use log::debug;
use parking_lot::Mutex;
use std::cmp::min;
use std::ops::Deref;

// What the child at the focus position knows about the focus.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChildFocus {
    // Nothing: `focus` is only a position. This is the first child of a new layout, or where the
    // focus went when the focused child was removed.
    Unset,
    // It lost the focus, or it used a key without taking the focus. `focus` follows it when
    // children move.
    Remembered,
    // It took the focus, and did not receive `FocusLost` since. `focus` follows it when children
    // move.
    Held,
}

/// Arranges its children linearly according to its orientation.
///
/// # Examples
///
/// ```
/// use cursive_core::traits::Resizable;
/// use cursive_core::views::{Button, LinearLayout, TextArea, TextView};
///
/// let linear_layout = LinearLayout::horizontal()
///     .child(TextView::new("Top of the page"))
///     .child(TextArea::new().fixed_size((20, 5)))
///     .child(Button::new("Ok", |s| s.quit()));
/// ```
pub struct LinearLayout {
    children: Vec<Child>,
    orientation: direction::Orientation,
    focus: usize,

    // Whether this view has the focus: it took the focus, or a child took it for a key or a
    // click, and it did not receive `FocusLost` since.
    //
    // A key alone is not enough: a parent can send keys to a view that refused the focus, and does
    // not tell it when the focus moves.
    has_focus: bool,

    child_focus: ChildFocus,

    // The result of giving the focus to the current child outside of an event, such as during
    // `layout`. It waits for a result that can carry it.
    pending: EventResult,

    // Recently computed sizes, valid while `layout_key()` is `memo_key`.
    //
    // A parent measures each child up to 3 times with different constraints,
    // so remembering only the last one, nested layouts would redo the work
    // of their whole subtree at every level: exponential in depth.
    //
    // Only exact requests are reused. A size that didn't use all the space
    // it had may still change with a different request: a child deep in the
    // tree may have been compressed (hidden by a `ResizedView` capping its
    // width, for instance), and some children react to the space they get
    // (a scroll view needs a scrollbar, so more width, with less height).
    memo: Vec<Memo>,
    // The key `memo` is valid for.
    memo_key: u64,
    // The last layout pass `memo_key` was checked during: nothing can change
    // during a pass, so it only needs checking once.
    memo_pass: Option<u64>,

    // Changes whenever children are added, removed or accessed mutably.
    structure: u64,

    // `layout_key()` for the layout pass it was computed during (pass, key):
    // nothing changes during a pass, and computing it walks the whole
    // subtree, which every ancestor would otherwise do again.
    key_cache: Mutex<Option<(u64, u64)>>,
}

// How many sizes `memo` remembers.
const MEMO_CAP: usize = 16;

// The result of a `required_size` computation, with what it left behind.
struct Memo {
    req: Vec2,
    size: Vec2,
    children: Vec<Vec2>,
}

struct Child {
    view: Box<dyn View>,

    // The last result from the child's required_size
    // Doesn't have to be what the child actually gets.
    required_size: Vec2,

    last_size: Vec2,

    _weight: usize,
}

impl Child {
    // Compute and caches the required size.
    fn required_size(&mut self, req: Vec2) -> Vec2 {
        self.required_size = self.view.required_size(req);
        self.required_size
    }

    fn layout(&mut self, size: Vec2) {
        self.last_size = size;
        self.view.layout(size);
    }

    fn as_view(&self) -> &dyn View {
        &*self.view
    }
}

struct ChildIterator<I> {
    // Actual iterator on the children
    inner: I,
    // Current offset
    offset: usize,
    // Available size
    available: usize,
    // Orientation for this layout
    orientation: direction::Orientation,
}

struct ChildItem<T> {
    child: T,
    offset: usize,
    length: usize,
}

/// The child found under a position.
struct ChildHit {
    index: usize,
    /// Offset of the child along the layout's orientation.
    offset: usize,
}

impl<T> ChildIterator<T> {
    fn new(inner: T, orientation: direction::Orientation, available: usize) -> Self {
        ChildIterator {
            inner,
            available,
            orientation,
            offset: 0,
        }
    }
}

impl<T: Deref<Target = Child>, I: Iterator<Item = T>> Iterator for ChildIterator<I> {
    type Item = ChildItem<T>;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|child| {
            // Save the current offset.
            let offset = self.offset;

            // debug!("Available: {}", self.available);

            let length = min(self.available, *child.required_size.get(self.orientation));

            // Allocated width
            self.available = self.available.saturating_sub(length);

            self.offset += length;

            ChildItem {
                child,
                offset,
                length,
            }
        })
    }
}

fn cap<'a, I: Iterator<Item = &'a mut usize>>(iter: I, max: usize) {
    let mut available = max;
    for item in iter {
        if *item > available {
            *item = available;
        }

        available -= *item;
    }
}

impl LinearLayout {
    /// Creates a new layout with the given orientation.
    pub fn new(orientation: direction::Orientation) -> Self {
        LinearLayout {
            children: Vec::new(),
            orientation,
            focus: 0,
            has_focus: false,
            child_focus: ChildFocus::Unset,
            pending: EventResult::Ignored,
            memo: Vec::new(),
            memo_key: 0,
            memo_pass: None,
            structure: fresh_layout_key(),
            key_cache: Mutex::new(None),
        }
    }

    /// Sets the weight of the given child. This weight is currently unused by the layout process.
    ///
    /// # Panics
    ///
    /// Panics if `i >= self.len()`.
    pub fn set_weight(&mut self, i: usize, weight: usize) {
        self.children[i]._weight = weight;
    }

    /// Modifies the weight of the last child added. This weight is currently unused by the layout process.
    ///
    /// It is an error to call this before adding a child (and it will panic).
    #[must_use]
    pub fn weight(mut self, weight: usize) -> Self {
        self.children.last_mut().unwrap()._weight = weight;

        self
    }

    /// Adds a child to the layout.
    ///
    /// Chainable variant.
    #[must_use]
    pub fn child<V: IntoBoxedView + 'static>(self, view: V) -> Self {
        self.with(|s| s.add_child(view))
    }

    /// Adds a child to the layout.
    pub fn add_child<V: IntoBoxedView + 'static>(&mut self, view: V) {
        self.children.push(Child {
            view: view.into_boxed_view(),
            required_size: Vec2::zero(),
            last_size: Vec2::zero(),
            _weight: 0,
        });
        self.invalidate();
    }

    /// Inserts a child at the given position.
    ///
    /// The focused child stays focused. If no child took the focus or used a key yet, or since the
    /// focused child was removed, the focus stays at the same position instead.
    ///
    /// # Panics
    ///
    /// Panics if `i > self.len()`.
    pub fn insert_child<V: IntoBoxedView + 'static>(&mut self, i: usize, view: V) {
        self.children.insert(
            i,
            Child {
                view: view.into_boxed_view(),
                required_size: Vec2::zero(),
                last_size: Vec2::zero(),
                _weight: 0,
            },
        );
        if i < self.focus || (i == self.focus && self.child_focus != ChildFocus::Unset) {
            self.focus += 1;
        }
        self.invalidate();
    }

    /// Swaps two children.
    ///
    /// The focused child stays focused. If no child took the focus or used a key yet, or since the
    /// focused child was removed, the focus stays at the same position instead.
    ///
    /// # Panics
    ///
    /// Panics if `i >= self.len()` or `j >= self.len()`.
    pub fn swap_children(&mut self, i: usize, j: usize) {
        self.children.swap(i, j);
        if self.child_focus != ChildFocus::Unset {
            if self.focus == i {
                self.focus = j;
            } else if self.focus == j {
                self.focus = i;
            }
        }
        // No need to invalidate, total size should be the same.
    }

    /// Returns the number of children.
    pub fn len(&self) -> usize {
        self.children.len()
    }

    /// Returns `true` if this view has no children.
    pub fn is_empty(&self) -> bool {
        self.children.is_empty()
    }

    /// Returns index of focused inner view
    pub fn get_focus_index(&self) -> usize {
        self.focus
    }

    /// Attempts to set the focus on the given child.
    ///
    /// Returns `Err(ViewNotFound)` if `index >= self.len()`, or if the view at the
    /// given index does not accept focus.
    ///
    /// The previous child receives [`Event::FocusLost`] if it had taken the focus.
    pub fn set_focus_index(&mut self, index: usize) -> Result<EventResult, ViewNotFound> {
        self.children
            .get_mut(index)
            .and_then(|child| child.view.take_focus(direction::Direction::none()).ok())
            .map(|res| self.set_focus_unchecked(index, res))
            .ok_or(ViewNotFound)
    }

    // Focuses a child that took the focus, and tells the previous one if it had taken it.
    //
    // `taken` is the result of taking the focus. The callbacks that are waiting are older, so they
    // run first.
    fn set_focus_unchecked(&mut self, index: usize, taken: EventResult) -> EventResult {
        let pending = self.take_pending();
        let lost = if index != self.focus {
            self.unfocus_child()
        } else {
            EventResult::Ignored
        };
        self.focus = index;
        self.child_focus = ChildFocus::Held;
        EventResult::consumed().and(pending).and(taken).and(lost)
    }

    // Tells the focused child that it loses the focus, if it had taken it.
    fn unfocus_child(&mut self) -> EventResult {
        if self.child_focus != ChildFocus::Held {
            return EventResult::Ignored;
        }
        self.child_focus = ChildFocus::Remembered;
        self.children[self.focus].view.on_event(Event::FocusLost)
    }

    // Forgets the focused child, which was removed. Its waiting callbacks are not relevant anymore.
    fn forget_child(&mut self) {
        self.child_focus = ChildFocus::Unset;
        self.pending = EventResult::Ignored;
    }

    fn take_pending(&mut self) -> EventResult {
        std::mem::replace(&mut self.pending, EventResult::Ignored)
    }

    // Gives the focus to the child at the focus position, if it did not take it yet. This happens
    // when it replaced the focused child.
    fn settle_focus(&mut self) -> EventResult {
        if self.child_focus == ChildFocus::Held {
            return EventResult::Ignored;
        }
        self.children
            .get_mut(self.focus)
            .and_then(|child| child.view.take_focus(direction::Direction::none()).ok())
            .map_or(EventResult::Ignored, |taken| {
                self.child_focus = ChildFocus::Held;
                taken
            })
    }

    // Invalidate the view, to request a layout next time
    fn invalidate(&mut self) {
        self.memo.clear();
        self.structure = fresh_layout_key();
    }

    // Drops cached sizes if anything changed since they were computed.
    fn validate_caches(&mut self) {
        let pass = current_pass();
        if pass.is_some() && pass == self.memo_pass {
            return;
        }
        self.memo_pass = pass;

        let key = self.layout_key();
        if key != self.memo_key {
            self.memo.clear();
            self.memo_key = key;
        }
    }

    /// Creates a new vertical layout.
    pub fn vertical() -> Self {
        LinearLayout::new(direction::Orientation::Vertical)
    }

    /// Creates a new horizontal layout.
    pub fn horizontal() -> Self {
        LinearLayout::new(direction::Orientation::Horizontal)
    }

    /// Returns a reference to a child.
    pub fn get_child(&self, i: usize) -> Option<&dyn View> {
        self.children.get(i).map(|child| &*child.view)
    }

    /// Returns a mutable reference to a child.
    pub fn get_child_mut(&mut self, i: usize) -> Option<&mut dyn View> {
        // Anything could happen to the child view, so bust the cache.
        self.invalidate();
        self.children.get_mut(i).map(|child| &mut *child.view)
    }

    /// Removes all children from this view.
    pub fn clear(&mut self) {
        self.invalidate();
        self.children.clear();
        self.focus = 0;
        self.forget_child();
    }

    /// Removes a child.
    ///
    /// If `i` is within bounds, the removed child will be returned.
    pub fn remove_child(&mut self, i: usize) -> Option<Box<dyn View>> {
        if i < self.children.len() {
            // Any alteration means we should invalidate the cache.
            self.invalidate();

            if i == self.focus {
                self.forget_child();
            }

            // Keep the same view focused.
            if self.focus > i || (self.focus != 0 && self.focus == self.children.len() - 1) {
                self.focus -= 1;
            }

            // Return the wrapped view
            Some(self.children.remove(i).view)
        } else {
            // This includes empty list
            None
        }
    }

    /// Looks for the child containing a view with the given name.
    ///
    /// Returns `Some(i)` if `self.get_child(i)` has the given name, or
    /// contains a view with the given name.
    ///
    /// Returns `None` if the given name was not found.
    pub fn find_child_from_name(&mut self, name: &str) -> Option<usize> {
        let selector = Selector::Name(name);
        for (i, c) in self.children.iter_mut().enumerate() {
            let mut found = false;
            c.view.call_on_any(&selector, &mut |_| found = true);
            if found {
                return Some(i);
            }
        }
        None
    }

    fn children_are_sleeping(&self) -> bool {
        !self
            .children
            .iter()
            .map(Child::as_view)
            .any(View::needs_relayout)
    }

    /// Returns a mutable iterator starting with the child in focus
    fn iter_mut<'a>(
        &'a mut self,
        from_focus: bool,
        source: direction::Relative,
    ) -> Box<dyn Iterator<Item = (usize, &'a mut Child)> + 'a> {
        match source {
            direction::Relative::Front => {
                let start = if from_focus { self.focus } else { 0 };

                Box::new(self.children.iter_mut().enumerate().skip(start))
            }
            direction::Relative::Back => {
                let end = if from_focus {
                    self.focus + 1
                } else {
                    self.children.len()
                };
                Box::new(self.children[..end].iter_mut().enumerate().rev())
            }
        }
    }

    // Attempt to move the focus, coming from the given direction.
    //
    // Consumes the event if the focus was moved, otherwise ignores it.
    fn move_focus(&mut self, source: direction::Direction) -> EventResult {
        source
            .relative(self.orientation)
            .and_then(|rel| {
                // The iterator starts at the focused element.
                // We don't want that one.
                self.iter_mut(true, rel)
                    .skip(1)
                    .find_map(|p| try_focus(p, source))
            })
            .map_or(EventResult::Ignored, |(i, res)| {
                self.set_focus_unchecked(i, res)
            })
    }

    /// Forwards a wheel event to the child under the cursor, without `take_focus`.
    ///
    /// `None` when `event` is not a wheel. Every wheel returns `Some`, so it is
    /// not also delivered to the focused child.
    fn on_wheel(&mut self, event: &Event) -> Option<EventResult> {
        let WheelPosition::At(position) = event.wheel_position()? else {
            return Some(EventResult::Ignored);
        };

        // `layout` has not run: there is no geometry to hit-test. Give the
        // event to the focused child, as other events do.
        if self
            .children
            .iter()
            .all(|child| child.last_size.get(self.orientation) == &0)
        {
            let child = &mut self.children[self.focus];
            return Some(child.view.on_event(event.relativized(Vec2::zero())));
        }

        let Some(hit) = self.child_at(position) else {
            return Some(EventResult::Ignored);
        };
        let child_offset = self.orientation.make_vec(hit.offset, 0);
        Some(
            self.children[hit.index]
                .view
                .on_event(event.relativized(child_offset)),
        )
    }

    /// Finds the child under `position`, relative to the layout.
    ///
    /// Only the coordinate along the layout's orientation is checked.
    fn child_at(&self, position: Vec2) -> Option<ChildHit> {
        let coord = *position.get(self.orientation);
        // With unlimited room, child offsets come from their required sizes.
        ChildIterator::new(self.children.iter(), self.orientation, usize::MAX)
            .enumerate()
            .find(|(_, item)| coord < item.offset + item.child.last_size.get(self.orientation))
            .map(|(index, item)| ChildHit {
                index,
                offset: item.offset,
            })
    }

    // Move the focus to the selected view if needed.
    //
    // Does nothing if the event is not a `MouseEvent`.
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
            let hit = self.child_at(position)?;
            let res = self.children[hit.index]
                .view
                .take_focus(direction::Direction::none())
                .ok()?;
            let res = self.set_focus_unchecked(hit.index, res);
            self.has_focus = true;
            return Some(res);
        }
        None
    }

    // Handles any event except `FocusLost`.
    //
    // `needs_focus` is whether a view must have the focus to use this event, such as a key or click.
    fn handle_event(&mut self, event: Event, needs_focus: bool) -> EventResult {
        if self.is_empty() {
            return EventResult::Ignored;
        }

        // Wheel events follow the pointer and do not change which child is focused.
        if let Some(result) = self.on_wheel(&event) {
            return result;
        }

        let res = self
            .check_focus_grab(&event)
            .unwrap_or(EventResult::Ignored);

        let result = {
            let mut iterator =
                ChildIterator::new(self.children.iter_mut(), self.orientation, usize::MAX);
            let item = iterator.nth(self.focus).unwrap();
            let offset = self.orientation.make_vec(item.offset, 0);
            item.child.view.on_event(event.relativized(offset))
        };
        // The child may have focused one of its own children to use the event. It must take the
        // focus to receive `FocusLost` later, even if the focus moves before the next layout.
        let result = if result.is_consumed() && (needs_focus || self.has_focus) {
            if self.child_focus == ChildFocus::Unset {
                self.child_focus = ChildFocus::Remembered;
            }
            result.and(self.settle_focus())
        } else {
            result
        };
        res.and(match result {
            EventResult::Ignored => match event {
                Event::Shift(Key::Tab) if self.focus > 0 => {
                    self.move_focus(direction::Direction::back())
                }
                Event::Key(Key::Tab) if self.focus + 1 < self.children.len() => {
                    self.move_focus(direction::Direction::front())
                }
                Event::Key(Key::Left)
                    if self.orientation == direction::Orientation::Horizontal && self.focus > 0 =>
                {
                    self.move_focus(direction::Direction::right())
                }
                Event::Key(Key::Up)
                    if self.orientation == direction::Orientation::Vertical && self.focus > 0 =>
                {
                    self.move_focus(direction::Direction::down())
                }
                Event::Key(Key::Right)
                    if self.orientation == direction::Orientation::Horizontal
                        && self.focus + 1 < self.children.len() =>
                {
                    self.move_focus(direction::Direction::left())
                }
                Event::Key(Key::Down)
                    if self.orientation == direction::Orientation::Vertical
                        && self.focus + 1 < self.children.len() =>
                {
                    self.move_focus(direction::Direction::up())
                }
                _ => EventResult::Ignored,
            },
            res => res,
        })
    }

    fn layout_in_pass(&mut self, size: Vec2) {
        // Make sure children sizes are the ones for `size`.
        self.required_size(size);

        // We'll use this guy a few times, but it's a mouthful...
        let o = self.orientation;

        for item in ChildIterator::new(self.children.iter_mut(), o, *size.get(o)) {
            // Every item has the same size orthogonal to the layout
            let size = size.with_axis(o, item.length);

            item.child.layout(size);
        }
    }

    // The actual size negotiation, without any caching.
    fn compute_required_size(&mut self, req: Vec2) -> Vec2 {
        debug!("Req: {:?}", req);

        // First, make a naive scenario: everything will work fine.
        let ideal_sizes: Vec<Vec2> = self
            .children
            .iter_mut()
            .map(|c| c.required_size(req))
            .collect();
        debug!("Ideal sizes: {:?}", ideal_sizes);
        let ideal = self.orientation.stack(ideal_sizes.iter().copied());
        debug!("Ideal result: {:?}", ideal);

        // Does it fit?
        if ideal.fits_in(req) {
            // Champagne!
            return ideal;
        }

        // Ok, so maybe it didn't. Budget cuts, everyone.
        // Let's pretend we have almost no space in this direction.
        // budget_req is the dummy requirements, in an extreme budget
        // situation.
        let budget_req = req.with_axis(self.orientation, 1);
        debug!("Budget req: {:?}", budget_req);

        // See how they like it that way.
        // This is, hopefully, the absolute minimum these views will accept.
        //
        // A child never needs more than its ideal size though: squeezed, some
        // ask for more (a scrollbar appearing), and reserving that would
        // leave space unused while other children are compressed.
        let orientation = self.orientation;
        let min_sizes: Vec<Vec2> = self
            .children
            .iter_mut()
            .zip(&ideal_sizes)
            .map(|(c, ideal)| {
                let min = c.required_size(budget_req);
                min.with_axis(
                    orientation,
                    *min.get(orientation).min(ideal.get(orientation)),
                )
            })
            .collect();
        let desperate = self.orientation.stack(min_sizes.iter().copied());
        debug!("Min sizes: {:?}", min_sizes);
        debug!("Desperate: {:?}", desperate);

        // This is the lowest we'll ever go. It better fit at least.
        if desperate.get(orientation) > req.get(orientation) {
            // Just give up...
            //
            // Report what we need to show everything at the minimum: each
            // child at its minimum length, measured with the real cross
            // constraint (the minimum sizes were measured with a length of 1,
            // which says little about their cross size at their minimum).
            let needed: Vec<Vec2> = self
                .children
                .iter_mut()
                .zip(&min_sizes)
                .map(|(c, min)| c.required_size(req.with_axis(orientation, *min.get(orientation))))
                .collect();
            let desperate = self.orientation.stack(needed.iter().copied());

            // TODO: hard-cut
            cap(
                self.children
                    .iter_mut()
                    .map(|c| c.required_size.get_mut(orientation)),
                *req.get(self.orientation),
            );

            // TODO: print some error message or something
            debug!("Seriously? {:?} > {:?}???", desperate, req);
            return desperate;
        }

        // So now that we know we _can_ make it all fit, we can redistribute
        // the extra space we have.

        // This here is how much we're generously offered
        // (We just checked that req >= desperate, so the subtraction is safe
        let mut available = self.orientation.get(&(req.saturating_sub(desperate)));
        debug!("Available: {:?}", available);

        // Here, we have to make a compromise between the ideal
        // and the desperate solutions.
        // This is the vector of (ideal - minimum) sizes for each view.
        // (which is how much they would like to grow)
        let mut overweight: Vec<(usize, usize)> = ideal_sizes
            .iter()
            .map(|v| self.orientation.get(v))
            .zip(min_sizes.iter().map(|v| self.orientation.get(v)))
            .map(|(a, b)| a.saturating_sub(b))
            .enumerate()
            .collect();
        debug!("Overweight: {:?}", overweight);

        // So... distribute `available` to reduce the overweight...
        // TODO: use child weight in the distribution...

        // We'll give everyone his share of what we have left,
        // starting with those who ask the least.
        overweight.sort_by_key(|&(_, weight)| weight);
        let mut allocations = vec![0; overweight.len()];

        for (i, &(j, weight)) in overweight.iter().enumerate() {
            // This is the number of people we still have to feed.
            let remaining = overweight.len() - i;
            // How much we can spare on each one
            let budget = available / remaining;
            // Maybe he doesn't even need that much?
            let spent = min(budget, weight);
            allocations[j] = spent;
            available -= spent;
        }
        debug!("Allocations: {:?}", allocations);

        // Final lengths are the minimum ones + generous allocations
        let final_lengths: Vec<Vec2> = min_sizes
            .iter()
            .map(|v| self.orientation.get(v))
            .zip(allocations.iter())
            .map(|(a, b)| a + b)
            .map(|l| req.with_axis(self.orientation, l))
            .collect();
        debug!("Final sizes: {:?}", final_lengths);

        // Let's ask everyone one last time. Everyone should be happy.
        // (But they may ask more on the other axis.)
        let final_sizes: Vec<Vec2> = self
            .children
            .iter_mut()
            .enumerate()
            .map(|(i, c)| c.required_size(final_lengths[i]))
            .collect();
        debug!("Final sizes2: {:?}", final_sizes);

        // Let's stack everything to see what it looks like.
        self.orientation.stack(final_sizes.iter().copied())
    }
}

fn try_focus(
    (i, child): (usize, &mut Child),
    source: direction::Direction,
) -> Option<(usize, EventResult)> {
    child.view.take_focus(source).ok().map(|res| (i, res))
}

impl View for LinearLayout {
    fn draw(&self, printer: &Printer) {
        // Only children at least partly visible need drawing (in a long
        // scrolled list, most aren't).
        let visible = printer.visible_range(self.orientation);

        // Use pre-computed sizes
        for (i, item) in ChildIterator::new(
            self.children.iter(),
            self.orientation,
            *printer.size.get(self.orientation),
        )
        .enumerate()
        {
            if item.offset >= visible.end {
                break;
            }
            if item.length == 0 || item.offset + item.length <= visible.start {
                continue;
            }
            let printer = &printer
                .offset(self.orientation.make_vec(item.offset, 0))
                .cropped(item.child.last_size)
                .focused(i == self.focus);
            item.child.view.draw(printer);
        }
    }

    fn needs_relayout(&self) -> bool {
        if self.memo.is_empty() {
            return true;
        }

        !self.children_are_sleeping()
    }

    fn layout(&mut self, size: Vec2) {
        // Children layouts will measure their own children again: keep the
        // pass open so they can reuse what was computed for them already.
        in_layout_pass(|| self.layout_in_pass(size));

        // Some views only know if they can take the focus after their own layout.
        if self.has_focus {
            let taken = self.settle_focus();
            self.pending = self.take_pending().and(taken);
        }
    }

    fn layout_key(&self) -> u64 {
        let pass = current_pass();
        if let (Some(pass), Some((cached_pass, key))) = (pass, *self.key_cache.lock())
            && cached_pass == pass
        {
            return key;
        }

        let key = self.children.iter().fold(
            combine_layout_key(self.structure, &self.orientation),
            |key, child| combine_layout_key(key, &child.view.layout_key()),
        );
        if let Some(pass) = pass {
            *self.key_cache.lock() = Some((pass, key));
        }
        key
    }

    fn required_size(&mut self, req: Vec2) -> Vec2 {
        in_layout_pass(|| {
            // Did anything change since last time?
            self.validate_caches();

            if let Some(memo) = self.memo.iter().find(|memo| memo.req == req) {
                // Restore what `layout()` will rely on.
                for (child, &size) in self.children.iter_mut().zip(&memo.children) {
                    child.required_size = size;
                }
                return memo.size;
            }

            let size = self.compute_required_size(req);
            if self.memo.len() == MEMO_CAP {
                self.memo.remove(0);
            }
            self.memo.push(Memo {
                req,
                size,
                children: self.children.iter().map(|c| c.required_size).collect(),
            });
            size
        })
    }

    fn take_focus(&mut self, source: direction::Direction) -> Result<EventResult, CannotFocus> {
        // In what order will we iterate on the children?
        let rel = source.relative(self.orientation);

        // We activate from_focus only if coming from the "sides".
        let focus_res = self
            .iter_mut(rel.is_none(), rel.unwrap_or(direction::Relative::Front))
            .find_map(|p| try_focus(p, source));

        if let Some((next_focus, res)) = focus_res {
            // We can already have the focus here, for example with `CircularFocus`.
            let res = self.set_focus_unchecked(next_focus, res);
            self.has_focus = true;
            Ok(res)
        } else {
            Err(CannotFocus)
        }
    }

    fn on_event(&mut self, event: Event) -> EventResult {
        if event == Event::FocusLost {
            self.has_focus = false;
            return self.take_pending().and(self.unfocus_child());
        }
        let needs_focus = match &event {
            Event::Mouse { event, .. } => event.grabs_focus(),
            Event::WindowResize | Event::Refresh => false,
            _ => true,
        };
        let result = self.handle_event(event, needs_focus);
        if !result.is_consumed() {
            // The callbacks keep waiting: with them, the event would be reported as consumed, and
            // the parent could not use it.
            return result;
        }
        if needs_focus && self.child_focus == ChildFocus::Held {
            self.has_focus = true;
        }
        self.take_pending().and(result)
    }

    fn call_on_any(&mut self, selector: &Selector, callback: AnyCb) {
        for child in &mut self.children {
            child.view.call_on_any(selector, callback);
        }
    }

    fn focus_view(&mut self, selector: &Selector) -> Result<EventResult, ViewNotFound> {
        for (i, child) in self.children.iter_mut().enumerate() {
            if let Ok(res) = child.view.focus_view(selector) {
                let res = self.set_focus_unchecked(i, res);
                self.has_focus = true;
                return Ok(res);
            }
        }

        Err(ViewNotFound)
    }

    fn important_area(&self, size: Vec2) -> Rect {
        if self.is_empty() {
            // Return dummy area if we are empty.
            return Rect::from_size(Vec2::zero(), size);
        }

        // Pick the focused item, with its offset
        let item = {
            let mut iterator =
                ChildIterator::new(self.children.iter(), self.orientation, usize::MAX);
            iterator.nth(self.focus).unwrap()
        };

        // Make a vector offset from the scalar value
        let offset = self.orientation.make_vec(item.offset, 0);

        // And ask the child its own area.
        let rect = item.child.view.important_area(item.child.last_size);

        // Add `offset` to the rect.
        rect + offset
    }
}

/*
#[crate::blueprint(LinearLayout::new(orientation))]
struct Blueprint {
    orientation: direction::Orientation,

    #[blueprint(foreach=add_child)]
    children: Vec<crate::views::BoxedView>,

    #[blueprint(
        set_focus_index,
        on_err="LinearLayout.focus cannot be larger than the number of views.",
    )]
    focus: Option<usize>,
}
*/

crate::manual_blueprint!(LinearLayout, |config, context| {
    let orientation = match config.get("orientation") {
        Some(orientation) => context.resolve(orientation)?,
        None => direction::Orientation::Vertical,
    };

    let mut layout = LinearLayout::new(orientation);

    let children: Option<Vec<crate::views::BoxedView>> =
        context.resolve_as_config(&config["children"])?;
    if let Some(children) = children {
        for child in children {
            layout.add_child(child);
        }
    }

    if let Some(focus) = config.get("focus") {
        let focus = context.resolve(focus)?;
        layout
            .set_focus_index(focus)
            .map_err(|_| crate::builder::Error::InvalidConfig {
                message: "LinearLayout.focus cannot be larger than the number of views.".into(),
                config: config.clone(),
            })?;
    }

    Ok(layout)
});

#[cfg(test)]
mod tests {
    use crate::{
        Printer, Vec2,
        direction::Direction,
        event::{Event, EventResult, Key, MouseButton, MouseEvent},
        view::{Nameable, Resizable, Selector, View},
        views::{
            Canvas, CircularFocus, DummyView, EditView, LinearLayout, Panel, TextContent, TextView,
        },
    };
    use parking_lot::Mutex;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Counts `required_size` calls, and always needs a relayout.
    struct CountingView {
        calls: Arc<AtomicUsize>,
    }

    impl View for CountingView {
        fn draw(&self, _: &Printer) {}

        fn needs_relayout(&self) -> bool {
            true
        }

        fn required_size(&mut self, req: Vec2) -> Vec2 {
            self.calls.fetch_add(1, Ordering::Relaxed);
            // Shrinkable, so enclosing layouts have something to compress.
            Vec2::new(req.x.min(4), 1)
        }
    }

    /// Nested horizontal layouts, each level wrapped by `wrap` and compressed.
    fn wrapped_chain(
        depth: usize,
        calls: &Arc<AtomicUsize>,
        wrap: fn(LinearLayout) -> Box<dyn View>,
    ) -> Box<dyn View> {
        if depth == 0 {
            return Box::new(CountingView {
                calls: calls.clone(),
            });
        }
        wrap(
            LinearLayout::horizontal()
                .child(DummyView.fixed_size((6usize, 1usize)))
                .child(wrapped_chain(depth - 1, calls, wrap)),
        )
    }

    type LostLog = Arc<Mutex<Vec<&'static str>>>;

    /// A view that takes the focus, and logs its name when it loses it.
    fn focusable(name: &'static str, lost: &LostLog) -> impl View + use<> {
        let lost = lost.clone();
        Canvas::new(())
            .with_take_focus(|_, _| Ok(EventResult::consumed()))
            .with_on_event(move |_, event| {
                if event == Event::FocusLost {
                    lost.lock().push(name);
                }
                EventResult::Ignored
            })
    }

    #[test]
    fn wrapping_focus_notifies_the_previous_child() {
        let lost = LostLog::default();
        let nested = LinearLayout::horizontal()
            .child(focusable("b", &lost))
            .child(focusable("c", &lost));
        let layout = LinearLayout::vertical()
            .child(focusable("a", &lost))
            .child(nested);
        let mut circular = CircularFocus::new(layout).wrap_tab();
        circular.take_focus(Direction::none()).unwrap();

        for (event, expected) in [
            (Event::Shift(Key::Tab), "a"),
            (Event::Key(Key::Tab), "c"),
            (Event::Key(Key::Tab), "a"),
            (Event::Key(Key::Tab), "b"),
            (Event::Key(Key::Tab), "c"),
        ] {
            circular.on_event(event);
            assert_eq!(std::mem::take(&mut *lost.lock()), [expected]);
        }
    }

    #[test]
    fn taking_focus_from_outside_does_not_notify_children() {
        let lost = LostLog::default();
        let mut layout = LinearLayout::vertical()
            .child(focusable("a", &lost))
            .child(focusable("b", &lost));

        // These do not mean that the layout has the focus.
        layout.on_event(Event::WindowResize);
        layout.on_event(Event::Refresh);
        layout.on_event(Event::Mouse {
            offset: Vec2::zero(),
            position: Vec2::zero(),
            event: MouseEvent::Release(MouseButton::Left),
        });
        layout.take_focus(Direction::back()).unwrap();
        assert!(lost.lock().is_empty());

        layout.on_event(Event::FocusLost);
        assert_eq!(std::mem::take(&mut *lost.lock()), ["b"]);
        layout.take_focus(Direction::front()).unwrap();
        assert!(lost.lock().is_empty());
    }

    #[test]
    fn moving_the_focus_after_a_removal_notifies_the_previous_child() {
        let lost = LostLog::default();
        let mut layout = LinearLayout::vertical()
            .child(focusable("a", &lost))
            .child(focusable("b", &lost))
            .child(focusable("c", &lost));
        layout.take_focus(Direction::none()).unwrap();
        layout.remove_child(0);
        layout.set_focus_index(0).unwrap();
        layout.set_focus_index(1).unwrap();
        assert_eq!(*lost.lock(), ["b"]);
    }

    #[test]
    fn a_child_inserted_in_place_of_the_focused_one_is_focused() {
        let lost = LostLog::default();
        // (Without the last child: when it is removed, the focus goes to the previous one.)
        for i in 0..3 {
            let mut layout = LinearLayout::vertical()
                .child(focusable("a", &lost))
                .child(focusable("b", &lost))
                .child(focusable("c", &lost))
                .child(focusable("d", &lost));
            layout.take_focus(Direction::none()).unwrap();
            layout.set_focus_index(i).unwrap();
            layout.remove_child(i);
            layout.insert_child(i, focusable("new", &lost));
            assert_eq!(layout.get_focus_index(), i);
        }
    }

    #[test]
    fn a_child_that_uses_keys_stays_focused() {
        // The layout never gives the focus to this child: it is added after `take_focus`.
        let mut layout = LinearLayout::vertical();
        layout.take_focus(Direction::none()).unwrap_err();
        layout.add_child(EditView::new());
        layout.on_event(Event::Char('x'));
        layout.insert_child(0, EditView::new());
        assert_eq!(layout.get_focus_index(), 1);
        layout.swap_children(0, 1);
        assert_eq!(layout.get_focus_index(), 0);
    }

    #[test]
    fn inserting_a_child_before_one_that_refuses_the_focus_focuses_it() {
        let lost = LostLog::default();
        let mut layout = LinearLayout::vertical().child(TextView::new("loading"));
        layout.take_focus(Direction::none()).unwrap_err();
        layout.on_event(Event::Char('x'));
        layout.insert_child(0, focusable("a", &lost));
        assert_eq!(layout.get_focus_index(), 0);
    }

    #[test]
    fn taking_focus_after_focus_view_notifies_the_previous_child() {
        let lost = LostLog::default();
        let mut layout = LinearLayout::vertical()
            .child(focusable("a", &lost))
            .child(focusable("b", &lost).with_name("b"));
        layout.focus_view(&Selector::Name("b")).unwrap();
        lost.lock().clear();
        layout.take_focus(Direction::front()).unwrap();
        assert_eq!(*lost.lock(), ["b"]);
    }

    #[test]
    fn moving_the_focus_without_having_it_does_not_notify_children() {
        let lost = LostLog::default();
        let moves: [fn(&mut LinearLayout); 2] = [
            |layout| {
                layout.set_focus_index(1).unwrap();
            },
            |layout| {
                layout.focus_view(&Selector::Name("b")).unwrap();
            },
        ];
        for move_focus in moves {
            let mut layout = LinearLayout::vertical()
                .child(focusable("a", &lost))
                .child(focusable("b", &lost).with_name("b"));
            layout.take_focus(Direction::none()).unwrap();
            layout.on_event(Event::FocusLost);
            assert_eq!(std::mem::take(&mut *lost.lock()), ["a"]);

            move_focus(&mut layout);
            assert_eq!(layout.get_focus_index(), 1);
            assert!(lost.lock().is_empty());
        }
    }

    type FocusLog = Arc<Mutex<Vec<String>>>;

    /// A view that logs `+name` when it takes the focus, and `-name` when it loses it. It uses `x`.
    fn logged(name: impl Into<String>, log: &FocusLog) -> Canvas<()> {
        let name = name.into();
        let taken = (format!("+{name}"), log.clone());
        let lost = (format!("-{name}"), log.clone());
        Canvas::new(())
            .with_required_size(|_, _| Vec2::new(1, 1))
            .with_take_focus(move |_, _| {
                taken.1.lock().push(taken.0.clone());
                Ok(EventResult::consumed())
            })
            .with_on_event(move |_, event| match event {
                Event::FocusLost => {
                    lost.1.lock().push(lost.0.clone());
                    EventResult::Ignored
                }
                Event::Char('x') => EventResult::consumed(),
                _ => EventResult::Ignored,
            })
    }

    #[test]
    fn a_child_that_replaces_the_focused_one_takes_the_focus() {
        let log = FocusLog::default();
        let mut layout = LinearLayout::vertical().child(logged("old", &log));
        layout.take_focus(Direction::none()).unwrap();
        layout.clear();
        layout.add_child(logged("new", &log));
        layout.layout(Vec2::new(1, 1));
        layout.layout(Vec2::new(1, 1));
        layout.on_event(Event::FocusLost);
        layout.layout(Vec2::new(1, 1));
        assert_eq!(*log.lock(), ["+old", "+new", "-new"]);
    }

    #[test]
    fn a_child_that_refuses_the_focus_does_not_lose_it() {
        let log = FocusLog::default();
        let refuses = logged("a", &log).with_take_focus(|_, _| Err(crate::view::CannotFocus));
        let mut layout = LinearLayout::vertical().child(refuses);
        layout.on_event(Event::Char('x'));
        layout.layout(Vec2::new(1, 1));
        layout.on_event(Event::FocusLost);
        assert!(log.lock().is_empty());
    }

    #[test]
    fn focus_events_match_for_any_sequence() {
        const OPS: [fn(&mut LinearLayout, Canvas<()>); 10] = [
            |layout, _| drop(layout.take_focus(Direction::front())),
            |layout, _| drop(layout.take_focus(Direction::back())),
            |layout, _| drop(layout.on_event(Event::FocusLost)),
            |layout, _| drop(layout.on_event(Event::Key(Key::Tab))),
            |layout, _| drop(layout.on_event(Event::Shift(Key::Tab))),
            |layout, _| drop(layout.set_focus_index(1)),
            |layout, _| drop(layout.remove_child(0)),
            |layout, view| layout.insert_child(0, view),
            |layout, _| {
                if layout.len() > 1 {
                    layout.swap_children(0, 1);
                }
            },
            |layout, _| layout.layout(Vec2::new(1, 5)),
        ];
        const REMOVE: usize = 6;
        const LEN: u32 = 4;

        for sequence in 0..OPS.len().pow(LEN) {
            let log = FocusLog::default();
            let mut layout = LinearLayout::vertical()
                .child(logged("a", &log))
                .child(logged("b", &log));
            let ops = (0..LEN).map(|i| sequence / OPS.len().pow(i) % OPS.len());
            for (step, op) in ops.enumerate() {
                OPS[op](&mut layout, logged(format!("new{step}"), &log));
            }
            layout.on_event(Event::FocusLost);

            let entries = std::mem::take(&mut *log.lock());
            let mut open = Vec::new();
            for entry in &entries {
                let (sign, name) = entry.split_at(1);
                let is_open = open.contains(&name);
                match sign {
                    "+" if !is_open => open.push(name),
                    "+" => (),
                    _ => {
                        assert!(is_open, "{name} was not focused: {entries:?}");
                        open.retain(|n| *n != name);
                    }
                }
            }
            // Only a removed view can miss its `FocusLost`.
            let removed = (0..LEN)
                .filter(|&i| sequence / OPS.len().pow(i) % OPS.len() == REMOVE)
                .count();
            assert!(open.len() <= removed, "{open:?} did not lose the focus");
        }
    }

    #[test]
    fn nested_focus_events_match_for_any_sequence() {
        fn send(outer: &mut LinearLayout, event: Event) {
            drop(outer.on_event(event));
        }
        fn replace(outer: &mut LinearLayout, view: Canvas<()>) {
            let inner = outer.get_child_mut(0).unwrap();
            let inner = inner.downcast_mut::<LinearLayout>().unwrap();
            inner.clear();
            inner.add_child(view);
        }
        const FOCUS_LOST: usize = 0;
        const LAYOUT: usize = 1;
        const REPLACE: usize = 2;
        const REFUSE: usize = 3;
        const OPS: [fn(&mut LinearLayout, Canvas<()>); 10] = [
            |outer, _| send(outer, Event::FocusLost),
            |outer, _| outer.layout(Vec2::new(1, 5)),
            replace,
            |outer, view| {
                replace(
                    outer,
                    view.with_take_focus(|_, _| Err(crate::view::CannotFocus)),
                )
            },
            |outer, _| send(outer, Event::Key(Key::Tab)),
            |outer, _| send(outer, Event::Shift(Key::Tab)),
            |outer, _| send(outer, Event::Char('q')),
            |outer, _| send(outer, Event::Char('x')),
            |outer, _| {
                let click = Event::Mouse {
                    offset: Vec2::zero(),
                    position: Vec2::zero(),
                    event: MouseEvent::Press(MouseButton::Left),
                };
                send(outer, click);
            },
            |outer, _| drop(outer.take_focus(Direction::front())),
        ];
        const LEN: u32 = 5;

        for sequence in 0..OPS.len().pow(LEN) {
            let ops: Vec<_> = (0..LEN)
                .map(|i| sequence / OPS.len().pow(i) % OPS.len())
                .collect();
            let log = FocusLog::default();
            let text = logged("text", &log).with_take_focus(|_, _| Err(crate::view::CannotFocus));
            let mut outer = LinearLayout::vertical()
                .child(LinearLayout::vertical().child(text))
                .child(logged("b", &log));
            // The views that have the focus, without the removed ones.
            let mut open: Vec<String> = Vec::new();
            let mut unfocused = true;
            for (step, &op) in ops.iter().enumerate() {
                let view = logged(format!("new{step}"), &log);
                OPS[op](&mut outer, view);
                match op {
                    FOCUS_LOST => unfocused = true,
                    LAYOUT => (),
                    REPLACE | REFUSE => open.retain(|name| name == "b"),
                    _ => unfocused = false,
                }
                for entry in std::mem::take(&mut *log.lock()) {
                    let (sign, name) = entry.split_at(1);
                    let was_open = open.iter().any(|n| n == name);
                    open.retain(|n| n != name);
                    if sign == "+" {
                        open.push(name.to_string());
                    } else {
                        assert!(was_open, "{ops:?}: {name} was not focused");
                    }
                }
                let max = if unfocused { 0 } else { 1 };
                assert!(open.len() <= max, "{ops:?}, step {step}: {open:?} focused");
            }
        }
    }

    #[test]
    fn a_nested_layout_that_refused_the_focus_does_not_take_it_later() {
        let log = FocusLog::default();
        let inner = LinearLayout::vertical().child(TextView::new("loading"));
        let mut outer = LinearLayout::vertical().child(inner);
        outer.take_focus(Direction::none()).unwrap_err();
        outer.on_event(Event::Char('q'));
        outer.add_child(logged("b", &log));
        outer.on_event(Event::Key(Key::Tab));

        let inner = outer.get_child_mut(0).unwrap();
        let inner = inner.downcast_mut::<LinearLayout>().unwrap();
        inner.clear();
        inner.add_child(logged("loaded", &log));
        outer.layout(Vec2::new(1, 2));
        assert_eq!(*log.lock(), ["+b"]);
    }

    #[test]
    fn clicking_in_a_nested_layout_that_refuses_the_focus_focuses_it() {
        let log = FocusLog::default();
        let text = logged("text", &log).with_take_focus(|_, _| Err(crate::view::CannotFocus));
        let inner = LinearLayout::vertical()
            .child(logged("a", &log))
            .child(text)
            .child(logged("c", &log));
        let mut outer = LinearLayout::vertical()
            .child(inner)
            .child(logged("b", &log));
        outer.layout(Vec2::new(1, 4));
        outer.take_focus(Direction::none()).unwrap();
        let inner = outer.get_child_mut(0).unwrap();
        let inner = inner.downcast_mut::<LinearLayout>().unwrap();
        inner.set_focus_index(2).unwrap();
        outer.on_event(Event::FocusLost);

        // The focus of the inner layout is now on the text, and nothing after it takes the focus.
        let inner = outer.get_child_mut(0).unwrap();
        let inner = inner.downcast_mut::<LinearLayout>().unwrap();
        inner.remove_child(2);
        log.lock().clear();
        outer.on_event(Event::Mouse {
            offset: Vec2::zero(),
            position: Vec2::zero(),
            event: MouseEvent::Press(MouseButton::Left),
        });
        outer.on_event(Event::Key(Key::Tab));
        assert_eq!(log.lock().last().unwrap(), "-a");
    }

    #[test]
    fn a_child_that_uses_a_resize_before_the_layout_takes_the_focus() {
        let log = FocusLog::default();
        let mut layout = LinearLayout::vertical().child(logged("old", &log));
        layout.take_focus(Direction::none()).unwrap();
        layout.clear();
        layout.add_child(crate::views::ListView::new().child("", logged("row", &log)));
        layout.add_child(logged("b", &log));
        log.lock().clear();
        layout.on_event(Event::WindowResize);
        layout.set_focus_index(1).unwrap();
        assert_eq!(*log.lock(), ["+row", "+row", "+b", "-row"]);
    }

    /// Like `logged`, but the callbacks do the logging. It uses `x`.
    fn with_callbacks(name: &str, log: &FocusLog) -> Canvas<()> {
        let push = |entry: String| {
            let log = log.clone();
            move || {
                let (entry, log) = (entry.clone(), log.clone());
                EventResult::with_cb(move |_| log.lock().push(entry.clone()))
            }
        };
        let (taken, lost) = (push(format!("+{name}")), push(format!("-{name}")));
        Canvas::new(())
            .with_required_size(|_, _| Vec2::new(1, 1))
            .with_take_focus(move |_, _| Ok(taken()))
            .with_on_event(move |_, event| match event {
                Event::FocusLost => lost(),
                Event::Char('x') => EventResult::consumed(),
                _ => EventResult::Ignored,
            })
    }

    /// A focused layout where `a` replaced the focused child, before a second child `b`.
    fn with_replaced_child(log: &FocusLog) -> LinearLayout {
        let mut layout = LinearLayout::vertical().child(with_callbacks("old", log));
        drop(layout.take_focus(Direction::none()));
        layout.clear();
        layout.add_child(with_callbacks("a", log));
        layout.add_child(with_callbacks("b", log));
        layout.layout(Vec2::new(1, 2));
        layout
    }

    #[test]
    fn unused_events_do_not_carry_the_callbacks_of_a_replaced_child() {
        let log = FocusLog::default();
        let mut siv = crate::Cursive::new();
        let mut layout = with_replaced_child(&log);
        for _ in 0..3 {
            assert!(!layout.on_event(Event::Refresh).is_consumed());
            assert!(!layout.on_event(Event::Char('q')).is_consumed());
        }
        layout.on_event(Event::Char('x')).process(&mut siv);
        layout.on_event(Event::Char('x')).process(&mut siv);
        assert_eq!(*log.lock(), ["+a"]);
    }

    #[test]
    fn the_callbacks_of_a_replaced_child_run_before_later_ones() {
        let moves: [fn(&mut LinearLayout) -> EventResult; 4] = [
            |layout| layout.on_event(Event::Key(Key::Tab)),
            |layout| layout.set_focus_index(1).unwrap(),
            |layout| layout.take_focus(Direction::back()).unwrap(),
            |layout| {
                layout.on_event(Event::Mouse {
                    offset: Vec2::zero(),
                    position: Vec2::new(0, 1),
                    event: MouseEvent::Press(MouseButton::Left),
                })
            },
        ];
        let mut siv = crate::Cursive::new();
        for move_focus in moves {
            let log = FocusLog::default();
            move_focus(&mut with_replaced_child(&log)).process(&mut siv);
            assert_eq!(*log.lock(), ["+a", "+b", "-a"]);
        }

        let log = FocusLog::default();
        with_replaced_child(&log)
            .on_event(Event::FocusLost)
            .process(&mut siv);
        assert_eq!(*log.lock(), ["+a", "-a"]);
    }

    #[test]
    fn removing_a_child_drops_its_waiting_callbacks() {
        let log = FocusLog::default();
        let mut layout = with_replaced_child(&log);
        layout.remove_child(0);
        layout.layout(Vec2::new(1, 1));
        layout
            .on_event(Event::Char('x'))
            .process(&mut crate::Cursive::new());
        assert_eq!(*log.lock(), ["+b"]);
    }

    #[test]
    fn a_child_that_uses_a_key_before_the_layout_takes_the_focus() {
        let log = FocusLog::default();
        let mut siv = crate::Cursive::new();
        let mut layout = LinearLayout::vertical().child(with_callbacks("old", &log));
        drop(layout.take_focus(Direction::none()));
        layout.clear();
        layout.add_child(crate::views::ListView::new().child("", with_callbacks("row", &log)));
        layout.add_child(with_callbacks("b", &log));
        for event in [Event::Char('x'), Event::Key(Key::Tab)] {
            layout.on_event(event).process(&mut siv);
        }
        // The list gives the focus to its row for the key, then again when it takes the focus.
        assert_eq!(*log.lock(), ["+row", "+row", "+b", "-row"]);
    }

    #[test]
    fn setting_the_focus_twice_without_having_it_notifies_the_first_child() {
        let log = FocusLog::default();
        let mut layout = LinearLayout::vertical()
            .child(logged("a", &log))
            .child(logged("b", &log));
        layout.set_focus_index(0).unwrap();
        layout.set_focus_index(1).unwrap();
        assert_eq!(*log.lock(), ["+a", "+b", "-a"]);
    }

    #[test]
    fn clicking_another_child_notifies_the_previous_one() {
        let lost = LostLog::default();
        let mut layout = LinearLayout::vertical()
            .child(focusable("a", &lost).fixed_size((1, 1)))
            .child(focusable("b", &lost).fixed_size((1, 1)));
        layout.layout(Vec2::new(1, 2));
        let click = |layout: &mut LinearLayout, y| {
            layout.on_event(Event::Mouse {
                offset: Vec2::zero(),
                position: Vec2::new(0, y),
                event: MouseEvent::Press(MouseButton::Left),
            });
            assert_eq!(layout.get_focus_index(), y);
            std::mem::take(&mut *lost.lock())
        };

        // The first click gives the focus to the layout: no child had it.
        assert!(click(&mut layout, 1).is_empty());
        assert_eq!(click(&mut layout, 0), ["b"]);
        assert_eq!(click(&mut layout, 1), ["a"]);
    }

    #[test]
    fn inserting_a_child_keeps_the_same_view_focused() {
        let lost = LostLog::default();
        let mut layout = LinearLayout::vertical().child(focusable("a", &lost));
        layout.take_focus(Direction::none()).unwrap();

        layout.insert_child(0, focusable("before", &lost));
        assert_eq!(layout.get_focus_index(), 1);
        layout.insert_child(2, focusable("after", &lost));
        assert_eq!(layout.get_focus_index(), 1);

        // The layout remembers the focused view when it loses the focus.
        layout.on_event(Event::FocusLost);
        assert_eq!(*lost.lock(), ["a"]);
        layout.insert_child(1, focusable("before", &lost));
        assert_eq!(layout.get_focus_index(), 2);
        layout.insert_child(0, focusable("before", &lost));
        assert_eq!(layout.get_focus_index(), 3);
    }

    #[test]
    fn swapping_children_keeps_the_same_view_focused() {
        let lost = LostLog::default();
        let mut layout = LinearLayout::vertical()
            .child(focusable("a", &lost))
            .child(focusable("b", &lost))
            .child(focusable("c", &lost));

        // No child took the focus yet: it is for the first one.
        layout.swap_children(0, 1);
        assert_eq!(layout.get_focus_index(), 0);

        layout.take_focus(Direction::none()).unwrap();
        for (i, j, focus) in [(0, 2, 2), (0, 1, 2), (1, 2, 1), (1, 1, 1)] {
            layout.swap_children(i, j);
            assert_eq!(layout.get_focus_index(), focus);
        }
        layout.on_event(Event::FocusLost);
        assert_eq!(*lost.lock(), ["b"]);
    }

    #[test]
    fn inserting_a_first_child_before_having_the_focus_focuses_it() {
        let lost = LostLog::default();
        let mut layout = LinearLayout::vertical();
        layout.on_event(Event::Key(Key::Tab));
        layout.insert_child(0, focusable("second", &lost));
        layout.insert_child(0, focusable("first", &lost));
        layout.take_focus(Direction::none()).unwrap();
        assert_eq!(layout.get_focus_index(), 0);
        assert!(lost.lock().is_empty());

        // A cleared layout starts again.
        layout.clear();
        layout.insert_child(0, focusable("second", &lost));
        layout.insert_child(0, focusable("first", &lost));
        assert_eq!(layout.get_focus_index(), 0);
    }

    #[test]
    fn nested_compressed_layouts_stay_linear() {
        // Each level measures its child 3 times with different constraints.
        // Without memoization that is ~4x more leaf calls per level, even
        // though the leaf only ever sees a handful of distinct constraints.
        // (name, wrapper, width each level adds besides the leaf)
        type Wrap = fn(LinearLayout) -> Box<dyn View>;
        let wraps: [(&str, Wrap, usize); 3] = [
            ("bare", |l| Box::new(l), 6),
            ("named", |l| Box::new(l.with_name("level")), 6),
            ("panel", |l| Box::new(Panel::new(l)), 8),
        ];
        let depth = 10;
        for (name, wrap, level_width) in wraps {
            let calls = Arc::new(AtomicUsize::new(0));
            let mut tree = wrapped_chain(depth, &calls, wrap);
            // 2 short of the ideal width, so every level compresses.
            let size = tree.required_size(Vec2::new(level_width * depth + 2, 100));
            assert_eq!(size.x, level_width * depth + 2, "{name}");
            let measure = calls.swap(0, Ordering::Relaxed);
            assert!(measure <= 4 * depth, "{name}: {measure} leaf calls");

            // Laying out measures every level again: still linear.
            tree.layout(size);
            let layout = calls.load(Ordering::Relaxed);
            assert!(layout <= 4 * depth, "{name}: {layout} leaf calls in layout");
        }
    }

    #[test]
    fn memo_stays_bounded() {
        // Resizing the terminal gives a new size every frame: the memo must
        // not keep them all.
        let mut layout = LinearLayout::vertical()
            .child(TextView::new("some text that wraps"))
            .child(
                LinearLayout::horizontal()
                    .child(TextView::new("a b"))
                    .child(TextView::new("c")),
            );
        for i in 0..5000 {
            let size = Vec2::new(1 + i % 97, 1 + i % 53);
            layout.layout(size);
            layout.required_size(size + (i % 3, i % 5));
            assert!(layout.memo.len() <= super::MEMO_CAP);
        }
    }

    #[test]
    fn memo_does_not_outlive_the_call() {
        // The leaf changes between two separate measurements: the second
        // one must not reuse sizes memoized by the first.
        let make = |content: TextContent| {
            LinearLayout::vertical()
                .child(TextView::new_with_content(content))
                .child(TextView::new("x"))
        };
        let req = Vec2::new(20, 10);

        let content = TextContent::new("abc");
        let mut layout = make(content.clone());
        let before = layout.required_size(req);

        content.set_content("abcdef ghijkl mnopqr stuvwx");
        let expected = make(TextContent::new("abcdef ghijkl mnopqr stuvwx")).required_size(req);
        assert_ne!(before, expected);
        assert_eq!(layout.required_size(req), expected);
    }

    // ── Cache invalidation ───────────────────────────────────────────────────

    /// Everything the test tree is built from.
    #[derive(Clone)]
    struct State {
        shared: String,
        rows: Vec<RowState>,
    }

    #[derive(Clone)]
    struct RowState {
        value: String,
        margins: (usize, usize),
        hidden: bool,
        wrap: bool,
        label_width: usize,
    }

    fn row_view(i: usize, row: &RowState) -> LinearLayout {
        use crate::view::{Margins, SizeConstraint};
        use crate::views::{HideableView, PaddedView, ResizedView};

        let mut value = TextView::new(row.value.clone());
        value.set_content_wrap(row.wrap);
        let mut extra = HideableView::new(TextView::new("extra words here"));
        extra.set_visible(!row.hidden);
        let mut label = ResizedView::with_full_width(TextView::new(format!("label {i}")));
        label.set_width(SizeConstraint::Fixed(row.label_width));
        let (h, v) = row.margins;
        LinearLayout::horizontal()
            .child(label.with_name(format!("r{i}")))
            .child(
                PaddedView::new(Margins::lrtb(h, h, v, v), value.with_name(format!("v{i}")))
                    .with_name(format!("p{i}")),
            )
            .child(extra.with_name(format!("h{i}")))
    }

    fn state_tree(state: &State, shared: &TextContent) -> LinearLayout {
        let mut rows = LinearLayout::vertical();
        for (i, row) in state.rows.iter().enumerate() {
            rows.add_child(row_view(i, row));
        }
        LinearLayout::horizontal()
            .child(Panel::new(
                LinearLayout::vertical()
                    .child(TextView::new_with_content(shared.clone()))
                    .child(TextView::new("a sidebar entry")),
            ))
            .child(Panel::new(
                LinearLayout::vertical()
                    // Same content, shown a second time at another width.
                    .child(TextView::new_with_content(shared.clone()))
                    .child(rows.with_name("rows")),
            ))
    }

    #[test]
    fn long_lived_tree_matches_fresh_tree() {
        for seed in [0x2545_f491_4f6c_dd1d, 7932, 15851, 63365] {
            check_long_lived_tree(seed, 1000);
        }
    }

    fn check_long_lived_tree(seed0: u64, frames: usize) {
        // Mutate a long-lived tree in every way the test views allow, and
        // check it always gives the same sizes as a tree built from scratch:
        // any cache that misses a change shows up as a mismatch.
        use crate::view::{Finder, Margins, SizeConstraint};
        use crate::views::{HideableView, NamedView, PaddedView, ResizedView};

        let mut seed = seed0;
        let mut rnd = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let words = [
            "a",
            "few",
            "words",
            "that wrap",
            "somewhat longer text here",
            "",
            "中文",
            "a中",
            "🦀 ",
            "trailing ",
        ];
        let random_row = |rnd: &mut dyn FnMut(usize) -> usize| RowState {
            value: (0..rnd(6))
                .map(|_| words[rnd(words.len())])
                .collect::<Vec<_>>()
                .join(" "),
            margins: (rnd(3), rnd(2)),
            hidden: rnd(2) == 0,
            wrap: rnd(4) != 0,
            label_width: 4 + rnd(8),
        };

        let mut state = State {
            shared: "shared content".into(),
            rows: (0..4).map(|_| random_row(&mut rnd)).collect(),
        };
        let shared = TextContent::new(state.shared.clone());
        let mut tree = state_tree(&state, &shared);

        for frame in 0..frames {
            for _ in 0..rnd(3) {
                let n = state.rows.len();
                let i = rnd(n.max(1));
                let row = random_row(&mut rnd);
                match rnd(7) {
                    0 => {
                        state.shared = row.value.clone();
                        shared.set_content(row.value);
                    }
                    1 if n > 0 => {
                        state.rows[i].value = row.value.clone();
                        tree.call_on_name(&format!("v{i}"), |v: &mut TextView| {
                            v.set_content(row.value)
                        });
                    }
                    2 if n > 0 => {
                        state.rows[i].margins = row.margins;
                        let (h, v) = row.margins;
                        tree.call_on_name(
                            &format!("p{i}"),
                            |p: &mut PaddedView<NamedView<TextView>>| {
                                p.set_margins(Margins::lrtb(h, h, v, v))
                            },
                        );
                    }
                    3 if n > 0 => {
                        state.rows[i].hidden = row.hidden;
                        tree.call_on_name(&format!("h{i}"), |h: &mut HideableView<TextView>| {
                            h.set_visible(!row.hidden)
                        });
                    }
                    4 if n > 0 => {
                        state.rows[i].wrap = row.wrap;
                        tree.call_on_name(&format!("v{i}"), |v: &mut TextView| {
                            v.set_content_wrap(row.wrap)
                        });
                    }
                    5 if n > 0 => {
                        state.rows[i].label_width = row.label_width;
                        tree.call_on_name(&format!("r{i}"), |r: &mut ResizedView<TextView>| {
                            r.set_width(SizeConstraint::Fixed(row.label_width))
                        });
                    }
                    6 => {
                        let add = n < 2 || (n < 8 && rnd(2) == 0);
                        tree.call_on_name("rows", |rows: &mut LinearLayout| {
                            if add {
                                rows.add_child(row_view(n, &row));
                            } else {
                                rows.remove_child(n - 1);
                            }
                        });
                        if add {
                            state.rows.push(row);
                        } else {
                            state.rows.pop();
                        }
                    }
                    _ => {}
                }
            }

            let size = Vec2::new(20 + rnd(80), 5 + rnd(30));
            if rnd(2) == 0 {
                tree.layout(size);
            }
            let fresh =
                state_tree(&state, &TextContent::new(state.shared.clone())).required_size(size);
            assert_eq!(
                tree.required_size(size),
                fresh,
                "seed {seed0}, frame {frame}, size {size:?}"
            );
        }
    }

    #[test]
    fn moving_focus_consumes_the_key() {
        let view = || Canvas::new(()).with_take_focus(|_, _| Ok(EventResult::Ignored));
        let inner = LinearLayout::vertical().child(view()).child(view());
        let mut outer = LinearLayout::vertical().child(view()).child(inner);
        outer.set_focus_index(1).unwrap();
        // The inner layout moves first. Only when it can't does the outer one move.
        for (key, focus) in [(Key::Down, 1), (Key::Up, 1), (Key::Up, 0)] {
            assert!(outer.on_event(Event::Key(key)).is_consumed());
            assert_eq!(outer.get_focus_index(), focus);
        }
        assert!(!outer.on_event(Event::Key(Key::Up)).is_consumed());
    }
}

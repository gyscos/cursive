use crate::direction::Direction;
use crate::event::{Event, EventResult};
use crate::view::View;

/// Tracks the focus of the current child of a container.
///
/// It keeps the focus events of the child in pairs: one or more `take_focus`, then exactly one
/// [`Event::FocusLost`].
///
/// The container decides which child is the current one, and passes it to these methods.
pub(crate) struct ChildFocus {
    state: State,

    // Whether the container has the focus: it took the focus, or a child took it for a key or a
    // click, and it did not receive `FocusLost` since.
    //
    // A key alone is not enough: a parent can send keys to a view that refused the focus, and does
    // not tell it when the focus moves.
    //
    // This does not depend on `state`: `LinearLayout::set_focus_index` can give the focus to a
    // child while the layout does not have it.
    has_focus: bool,

    // The result of giving the focus to the current child outside of an event, such as during
    // `layout`. It waits for a result that can carry it.
    pending: EventResult,
}

/// What the current child knows about the focus.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Nothing: it is the first child of a new container, or it replaced a removed one.
    Unset,
    /// It lost the focus, or it used a key without taking the focus.
    Remembered,
    /// It took the focus, and did not receive `FocusLost` since.
    Held,
}

impl ChildFocus {
    pub fn new() -> Self {
        ChildFocus {
            state: State::Unset,
            has_focus: false,
            pending: EventResult::Ignored,
        }
    }

    /// Whether the current child ever took the focus or used a key.
    ///
    /// If so, the focus must follow it when children move. If not, the focus is only a position.
    pub fn follows_child(&self) -> bool {
        self.state != State::Unset
    }

    /// Whether the container has the focus, as far as it knows.
    pub fn container_has_focus(&self) -> bool {
        self.has_focus
    }

    /// Records that the container took the focus.
    pub fn container_took(&mut self) {
        self.has_focus = true;
    }

    /// Records that a child took the focus and is now the current one.
    ///
    /// `taken` is the result of `take_focus`. The callbacks that are waiting are older, so they run
    /// first.
    pub fn child_took(&mut self, taken: EventResult) -> EventResult {
        self.state = State::Held;
        EventResult::consumed().and(self.take_pending()).and(taken)
    }

    /// Records that another child took the focus, and tells the previous one.
    ///
    /// The callbacks run in this order: waiting ones, `taken`, then the ones of `previous`.
    pub fn move_child(&mut self, previous: &mut dyn View, taken: EventResult) -> EventResult {
        let pending = self.take_pending();
        let lost = self.leave_child(previous);
        pending.and(self.child_took(taken)).and(lost)
    }

    /// Tells the current child that it loses the focus, if it had taken it.
    pub fn leave_child(&mut self, child: &mut dyn View) -> EventResult {
        let pending = self.take_pending();
        if self.state != State::Held {
            return pending;
        }
        self.state = State::Remembered;
        pending.and(child.on_event(Event::FocusLost))
    }

    /// Tells the current child that it loses the focus, before another one becomes the current one.
    ///
    /// Unlike in [`Self::move_child`], the new child did not take the focus yet. The callbacks wait.
    pub fn switch_child(&mut self, previous: &mut dyn View) {
        self.pending = self.leave_child(previous);
        self.state = State::Unset;
    }

    /// Forgets the current child, which was removed or replaced.
    ///
    /// Its waiting callbacks are not relevant anymore.
    pub fn forget_child(&mut self) {
        self.state = State::Unset;
        self.pending = EventResult::Ignored;
    }

    /// Handles [`Event::FocusLost`] for the container.
    pub fn container_lost(&mut self, child: Option<&mut dyn View>) -> EventResult {
        self.has_focus = false;
        child.map_or(EventResult::Ignored, |child| self.leave_child(child))
    }

    /// Gives the focus to the current child if the container has it but the child does not.
    ///
    /// This happens when the child replaced the focused one. Call it after the layout of the child:
    /// some views only know then if they can take the focus.
    pub fn after_layout(&mut self, child: &mut dyn View) {
        if self.has_focus {
            let taken = self.settle(child);
            self.pending = self.take_pending().and(taken);
        }
    }

    /// Completes the result of an event that was sent to the current child.
    ///
    /// The child may have focused one of its own children to use the event. It must take the focus
    /// to receive `FocusLost` later, even if the focus moves before the next layout.
    pub fn after_child_event(
        &mut self,
        child: &mut dyn View,
        result: EventResult,
        needs_focus: bool,
    ) -> EventResult {
        if !result.is_consumed() || !needs_focus {
            return result;
        }
        if self.state == State::Unset {
            self.state = State::Remembered;
        }
        result.and(self.settle(child))
    }

    /// Completes the result of an event that the container handled.
    pub fn after_event(&mut self, result: EventResult, needs_focus: bool) -> EventResult {
        if !result.is_consumed() {
            // The callbacks keep waiting: with them, the event would be reported as consumed, and
            // the parent could not use it.
            return result;
        }
        if needs_focus && self.state == State::Held {
            self.has_focus = true;
        }
        self.take_pending().and(result)
    }

    // Gives the focus to the child if it does not have it.
    fn settle(&mut self, child: &mut dyn View) -> EventResult {
        if self.state == State::Held {
            return EventResult::Ignored;
        }
        match child.take_focus(Direction::none()) {
            Ok(taken) => {
                self.state = State::Held;
                taken
            }
            Err(_) => EventResult::Ignored,
        }
    }

    /// Takes the callbacks that are waiting.
    pub fn take_pending(&mut self) -> EventResult {
        std::mem::replace(&mut self.pending, EventResult::Ignored)
    }
}

/// Whether a view must have the focus to use this event, such as a key or a click.
pub(crate) fn needs_focus(event: &Event) -> bool {
    match event {
        Event::Mouse { event, .. } => event.grabs_focus(),
        Event::WindowResize | Event::Refresh => false,
        _ => true,
    }
}

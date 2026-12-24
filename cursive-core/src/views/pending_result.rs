use crate::event::EventResult;

/// Callbacks from a focus change that happened outside of an event, such as during `layout`.
///
/// They wait here until the view can return them.
pub(crate) struct PendingResult {
    result: EventResult,
    // Set when `result` has already waited for an event that was consumed, and met one that was
    // not (see `deliver`).
    waited: bool,
}

impl PendingResult {
    pub fn new() -> Self {
        PendingResult {
            result: EventResult::Ignored,
            waited: false,
        }
    }

    /// Keeps the callbacks of a result until there is an event to return them with.
    pub fn keep(&mut self, result: EventResult) {
        if let EventResult::Consumed(Some(_)) = result {
            self.result = self.take().and(result);
        }
    }

    /// Removes and returns the callbacks that are waiting, or `Ignored` if there are none.
    pub fn take(&mut self) -> EventResult {
        self.waited = false;
        std::mem::replace(&mut self.result, EventResult::Ignored)
    }

    /// Combines the result of an event with the callbacks that are waiting.
    ///
    /// They go with an event that was consumed. An ignored event cannot carry them without being
    /// reported as consumed, which would stop the parent from using it: it lets them wait once.
    pub fn deliver(&mut self, result: EventResult) -> EventResult {
        if !self.result.is_consumed() {
            return result;
        }
        if !result.is_consumed() && !self.waited {
            self.waited = true;
            return result;
        }
        self.take().and(result)
    }
}

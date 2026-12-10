use crate::{Cursive, Vec2, backend, buffer, event};
use std::borrow::{Borrow, BorrowMut};
use std::cell::RefCell;
use std::time::{Duration, Instant};

// How long we wait between two empty input polls
const INPUT_POLL_DELAY_MS: u64 = 30;

/// Event loop runner for a cursive instance.
///
/// You can get one from `Cursive::runner`, then either call `.run()`, or
/// manually `.step()`.
///
/// The `C` type is usually either `Cursive` or `&mut Cursive`.
pub struct CursiveRunner<C> {
    siv: C,

    backend: Box<dyn backend::Backend>,
    buffer: RefCell<buffer::PrintBuffer>,

    // When the next frame of `set_fps` is due.
    next_frame: Instant,

    // Returns the current time: `Instant::now`, or a fake clock in tests.
    now: fn() -> Instant,

    // Last layer sizes of the stack view.
    // If it changed, clear the screen.
    last_sizes: Vec<Vec2>,
}

impl<C> std::ops::Deref for CursiveRunner<C>
where
    C: Borrow<Cursive>,
{
    type Target = Cursive;

    fn deref(&self) -> &Cursive {
        self.siv.borrow()
    }
}

impl<C> std::ops::DerefMut for CursiveRunner<C>
where
    C: BorrowMut<Cursive>,
{
    fn deref_mut(&mut self) -> &mut Cursive {
        self.siv.borrow_mut()
    }
}

impl<C> CursiveRunner<C> {
    /// Creates a new cursive runner wrapper.
    pub fn new(siv: C, backend: Box<dyn backend::Backend>) -> Self {
        CursiveRunner {
            siv,
            backend,
            buffer: RefCell::new(buffer::PrintBuffer::new()),
            next_frame: Instant::now(),
            now: Instant::now,
            last_sizes: Vec::new(),
        }
    }

    /// Returns the size of the screen, in characters.
    fn screen_size(&self) -> Vec2 {
        self.backend.screen_size()
    }

    /// Clean out the terminal and get back the wrapped object.
    pub fn into_inner(self) -> C {
        self.siv
    }
}

impl<C> CursiveRunner<C>
where
    C: BorrowMut<Cursive>,
{
    fn layout(&mut self, size: Vec2) {
        self.siv.borrow_mut().layout(size);
    }

    // Process any backend-requiring calls accumulated by the Cursive root.
    fn process_pending_backend_calls(&mut self) {
        let calls = std::mem::take(&mut self.backend_calls);
        for call in calls {
            (call)(&mut *self.backend);
        }
    }

    fn draw(&mut self, size: Vec2) {
        let sizes = self.screen().layer_sizes();
        if self.last_sizes != sizes {
            // TODO: Maybe we only need to clear if the _max_ size differs?
            // Or if the positions change?
            self.clear();
            self.last_sizes = sizes;
        }

        self.buffer.borrow_mut().resize(size);
        self.siv.borrow_mut().draw(&self.buffer);
        self.buffer.borrow_mut().flush(&*self.backend);
    }

    /// Performs the first half of `Self::step()`.
    ///
    /// This is an advanced method for fine-tuned manual stepping;
    /// you probably want [`run`][1] or [`step`][2].
    ///
    /// This processes any pending event or callback. After calling this,
    /// you will want to call [`post_events`][3] with the result from this
    /// function.
    ///
    /// Returns `true` if an event or callback was received,
    /// and `false` otherwise.
    ///
    /// [1]: CursiveRunner::run()
    /// [2]: CursiveRunner::step()
    /// [3]: CursiveRunner::post_events()
    pub fn process_events(&mut self) -> bool {
        // Things are boring if nothing significant happened.
        let mut boring = true;

        // First, handle all available input
        while let Some(event) = self.backend.poll_event() {
            boring = false;
            self.on_event(event);
            self.process_pending_backend_calls();

            if !self.is_running() {
                return true;
            }
        }

        // Then, handle any available callback
        while self.process_callback() {
            boring = false;

            if !self.is_running() {
                return true;
            }
        }

        !boring
    }

    /// Performs the second half of `Self::step()`.
    ///
    /// This is an advanced method for fine-tuned manual stepping;
    /// you probably want [`run`][1] or [`step`][2].
    ///
    /// You should call this after [`process_events`][3].
    ///
    /// It refreshes the screen if something was received, at the next frame
    /// of [`set_fps`](Cursive::set_fps), or if a
    /// [`Shared`](crate::utils::shared::Shared) value that the views read
    /// changed.
    ///
    /// [1]: CursiveRunner::run()
    /// [2]: CursiveRunner::step()
    /// [3]: CursiveRunner::process_events()
    pub fn post_events(&mut self, received_something: bool) {
        let boring = !received_something;
        // By elapsed time rather than by polls: redraws between frames, such as for shared
        // values, make polls longer.
        let now = (self.now)();
        // The duration of a frame of `set_fps`, if one is due.
        let due_frame = self
            .frame_duration()
            .filter(|_| boring && now >= self.next_frame);
        if due_frame.is_some() {
            self.on_event(event::Event::Refresh);
            self.process_pending_backend_calls();
        }

        // Taken after the `Refresh` event, so that the changes its callbacks make show in this
        // refresh, and taken even when refreshing for another reason. Since nothing else wakes
        // up the loop, values that change continuously refresh the screen at most once per poll.
        let shared_changed = self.take_shared_changes();

        if received_something {
            // We deserve to draw something!
            self.refresh();
        } else if let Some(frame) = due_frame {
            // One frame after this one was due, to keep the pace of `set_fps` with polls that
            // don't fall on its frames. A late frame is followed by one at the next poll, not by
            // a burst.
            self.next_frame = (self.next_frame + frame).max(now);
            self.redraw();
        } else if shared_changed {
            // Not a frame of `set_fps`: the next `Refresh` event stays on time.
            self.redraw();
        }

        if boring {
            std::thread::sleep(Duration::from_millis(INPUT_POLL_DELAY_MS));
        }
    }

    /// Refresh the screen with the current view tree state.
    ///
    /// This also restarts the wait until the next frame of
    /// [`set_fps`](Cursive::set_fps).
    pub fn refresh(&mut self) {
        self.next_frame = (self.now)() + self.frame_duration().unwrap_or_default();
        // Shown by this refresh: a change made while drawing asks for another one.
        self.take_shared_changes();
        self.redraw();
    }

    // The time between two frames of `set_fps`, if it is set.
    fn frame_duration(&self) -> Option<Duration> {
        self.fps().map(|fps| Duration::from_secs(1) / fps.get())
    }

    // Lays out and draws the views, without touching the `set_fps` timer.
    fn redraw(&mut self) {
        // Capture screen size once during a refresh to
        // ensure layout and draw receive the same screen
        // size, otherwise bad things can happen.
        let screen_size = self.screen_size();

        // Do we need to redraw every time?
        // Probably, actually.
        // TODO: Do we need to re-layout every time?
        self.layout(screen_size);

        // TODO: Do we need to redraw every view every time?
        // (Is this getting repetitive? :p)
        self.draw(screen_size);
        self.backend.refresh();
    }

    /// Return the name of the backend used.
    ///
    /// Mostly used for debugging.
    pub fn backend_name(&self) -> &str {
        self.backend.name()
    }

    /// Performs a single step from the event loop.
    ///
    /// Useful if you need tighter control on the event loop.
    /// Otherwise, [`run(&mut self)`] might be more convenient.
    ///
    /// Returns `true` if an input event or callback was received
    /// during this step, and `false` otherwise.
    ///
    /// [`run(&mut self)`]: #method.run
    pub fn step(&mut self) -> bool {
        let received_something = self.process_events();
        self.post_events(received_something);
        received_something
    }

    /// Runs the event loop.
    ///
    /// It will wait for user input (key presses)
    /// and trigger callbacks accordingly.
    ///
    /// Internally, it calls [`step(&mut self)`] until [`quit(&mut self)`] is
    /// called.
    ///
    /// After this function returns, you can call it again and it will start a
    /// new loop.
    ///
    /// [`step(&mut self)`]: #method.step
    /// [`quit(&mut self)`]: #method.quit
    pub fn run(&mut self) {
        self.refresh();

        // And the big event loop begins!
        while self.is_running() {
            self.step();
        }
    }
}

#[cfg(test)]
mod test_layout_draw_refresh {
    use super::*;
    use crate::backend::Backend;
    use crate::event::Event;
    use crate::views::{EditView, Panel};
    use crate::{Vec2, style};
    use std::sync::{Arc, Mutex};

    // WigglyBackend is a Mock backend that simulates a previous
    // race condition by returning different sizes on successive
    // calls to screen_size().
    pub(super) struct WigglyBackend {
        // call_count is a simple ounter for how many times
        // screen_size() has been called.
        call_count: Arc<Mutex<usize>>,
        // sizes are the sizes to return on successive calls
        // to screen_size(). We just pop a size off each time
        // it gets called.
        sizes: Vec<Vec2>,
    }

    impl WigglyBackend {
        pub(super) fn new(sizes: Vec<Vec2>) -> Self {
            WigglyBackend {
                call_count: Arc::new(Mutex::new(0)),
                sizes,
            }
        }

        // shinking creates a backend that simulates
        // shrinking: first call returns 100, second returns 98.
        fn shrinking() -> Self {
            Self::new(vec![Vec2::new(100, 30), Vec2::new(98, 30)])
        }

        // growing creates a backend that simulates
        // growing: first call returns 98, second returns 100.
        fn growing() -> Self {
            Self::new(vec![Vec2::new(98, 30), Vec2::new(100, 30)])
        }
    }

    // And now make WigglyBackend a Backend.
    impl Backend for WigglyBackend {
        fn name(&self) -> &str {
            "WigglyBackend"
        }

        fn screen_size(&self) -> Vec2 {
            let mut count = self.call_count.lock().unwrap();
            let idx = *count;
            *count += 1;

            // And here's where we return different sizes on
            // successive calls to simulate potential race
            // condition issues if the bug is re-introduced
            // and/or screen_size() starts being called twice
            // in the same refresh cycle again.
            self.sizes.get(idx).copied().unwrap_or_else(|| {
                // ..if we've returned all of the sizes,
                // just keep returning the last size.
                *self.sizes.last().unwrap()
            })
        }

        // poll_event is nused, but part of the trait.
        fn poll_event(&mut self) -> Option<Event> {
            None
        }

        // set_title is unused, but part of the trait.
        fn set_title(&mut self, _title: String) {}

        // refresh is unused, but part of the trait.
        fn refresh(&mut self) {}

        // has_colors is unused, but part of the trait.
        fn has_colors(&self) -> bool {
            false
        }

        // move_to is unused, but part of the trait.
        fn move_to(&self, _pos: Vec2) {}

        // print is unused, but part of the trait.
        fn print(&self, _text: &str) {}

        // clear is unused, but part of the trait.
        fn clear(&self, _color: style::Color) {}

        // set_color unused, but part of the trait.
        fn set_color(&self, colors: style::ColorPair) -> style::ColorPair {
            colors
        }

        // set_effect is unused, but part of the trait.
        fn set_effect(&self, _effect: style::Effect) {}

        // unset_effecct is unnused, but part of the trait.
        fn unset_effect(&self, _effect: style::Effect) {}
    }

    #[test]
    // Test to make sure the window can shrink and EditView won't panic.
    fn test_shrink_race_condition() {
        let mut siv = Cursive::new();

        // Add EditView in Panel, which would be where the panic
        // triggers if screen_size() is being called multiple times
        // in a refresh cycle.
        siv.add_layer(Panel::new(
            EditView::new().content("i exist to stay calm and not panic when shrinking"),
        ));

        // Create a backend that returns 100 on first call, 98 on second call.
        // If screen_size() gets called twice during a refresh, this would
        // trigger a panic in EditView.
        let backend = Box::new(WigglyBackend::shrinking());
        let mut runner = CursiveRunner::new(siv, backend);
        runner.refresh();
    }

    #[test]
    // Test to make sure the window can grow and EditView won't panic.
    fn test_grow_race_condition() {
        let mut siv = Cursive::new();

        siv.add_layer(Panel::new(
            EditView::new().content("i exist to stay calm and not panic when growing"),
        ));

        // Backend returns 98 on first call, 100 on second call.
        let backend = Box::new(WigglyBackend::growing());
        let mut runner = CursiveRunner::new(siv, backend);
        runner.refresh();
    }

    #[test]
    // Verifies that screen_size() is only called once for a given refresh cycle.
    fn test_screen_size_called_once() {
        let mut siv = Cursive::new();

        siv.add_layer(Panel::new(EditView::new().content("i exist to test")));

        let backend = Box::new(WigglyBackend::shrinking());
        let call_count = backend.call_count.clone();
        let mut runner = CursiveRunner::new(siv, backend);

        runner.refresh();

        let count = *call_count.lock().unwrap();
        assert_eq!(
            count, 1,
            "screen_size() should only be called once per refresh(), but was called {} times",
            count
        );
    }

    #[test]
    // Verifies that layout() and draw() receive the same size.
    fn test_layout_draw_size_consistency() {
        let mut siv = Cursive::new();

        let layout_size = Arc::new(Mutex::new(None));
        let draw_size = Arc::new(Mutex::new(None));

        struct SizeRecorder {
            layout_size: Arc<Mutex<Option<Vec2>>>,
            draw_size: Arc<Mutex<Option<Vec2>>>,
        }

        impl crate::view::View for SizeRecorder {
            fn layout(&mut self, size: Vec2) {
                *self.layout_size.lock().unwrap() = Some(size);
            }

            fn draw(&self, printer: &crate::Printer) {
                *self.draw_size.lock().unwrap() = Some(printer.size);
            }
        }

        siv.add_layer(Panel::new(SizeRecorder {
            layout_size: layout_size.clone(),
            draw_size: draw_size.clone(),
        }));

        // Use the wiggly backend that would return different sizes
        // if we asked for the screen size twice in the same
        // refresh cycle.
        let backend = Box::new(WigglyBackend::shrinking());
        let mut runner = CursiveRunner::new(siv, backend);

        runner.refresh();

        let layout = layout_size.lock().unwrap().unwrap();
        let draw = draw_size.lock().unwrap().unwrap();

        assert_eq!(
            layout, draw,
            "layout and draw must always get the same size. Got layout={:?}, draw={:?}.",
            layout, draw
        );
    }
}

#[cfg(test)]
mod test_shared_values {
    use super::test_layout_draw_refresh::WigglyBackend;
    use super::*;
    use crate::Printer;
    use crate::Vec2;
    use crate::utils::shared::Shared;
    use crate::view::View;
    use parking_lot::Mutex;
    use std::cell::Cell;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::task::{Context, Poll};
    use std::time::Instant;

    const POLL: Duration = Duration::from_millis(INPUT_POLL_DELAY_MS);

    thread_local! {
        // The time that `fake_now` returns, which only `advance` changes.
        static FAKE_NOW: Cell<Instant> = Cell::new(Instant::now());
    }

    fn fake_now() -> Instant {
        FAKE_NOW.with(Cell::get)
    }

    fn advance(duration: Duration) {
        FAKE_NOW.with(|now| now.set(now.get() + duration));
    }

    // Reads a shared value when drawn, and counts its draws.
    struct DrawCounter {
        value: Shared<usize>,
        draws: Arc<AtomicUsize>,
    }

    impl View for DrawCounter {
        fn draw(&self, _: &Printer) {
            self.value.get();
            self.draws.fetch_add(1, Ordering::Relaxed);
        }
    }

    // Where a view polls its future.
    #[derive(Clone, Copy, Debug)]
    enum PolledIn {
        Layout,
        Draw,
    }

    // Polls a future that wakes its waker at each poll, as a future yielding to its executor
    // does, and counts its polls.
    struct Poller {
        signal: Shared<()>,
        polled_in: PolledIn,
        polls: Arc<AtomicUsize>,
    }

    impl Poller {
        fn poll(&self) {
            struct Yields;

            impl Future for Yields {
                type Output = ();

                fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
            }

            // As a source does: reads the value that its waker changes, then polls.
            self.signal.get();
            let waker = self.signal.waker();
            let _ = Pin::new(&mut Yields).poll(&mut Context::from_waker(&waker));
            self.polls.fetch_add(1, Ordering::Relaxed);
        }
    }

    impl View for Poller {
        fn layout(&mut self, _: Vec2) {
            if let PolledIn::Layout = self.polled_in {
                self.poll();
            }
        }

        fn draw(&self, _: &Printer) {
            if let PolledIn::Draw = self.polled_in {
                self.poll();
            }
        }
    }

    #[test]
    fn a_future_waking_itself_while_polled_is_polled_again_at_the_next_steps() {
        const STEPS: usize = 3;

        for polled_in in [PolledIn::Layout, PolledIn::Draw] {
            let polls = Arc::new(AtomicUsize::new(0));
            let mut siv = Cursive::new();
            siv.add_layer(Poller {
                signal: Shared::new(()),
                polled_in,
                polls: Arc::clone(&polls),
            });
            let mut runner =
                CursiveRunner::new(siv, Box::new(WigglyBackend::new(vec![Vec2::new(20, 5)])));
            runner.refresh();
            let before = polls.load(Ordering::Relaxed);

            // No input: only the wakes refresh the screen.
            for _ in 0..STEPS {
                runner.step();
            }
            let polled = polls.load(Ordering::Relaxed) - before;
            assert!(polled >= STEPS, "{polled} polls in {polled_in:?}");
        }
    }

    #[test]
    fn a_change_refreshes_the_screen_at_the_next_step() {
        let value = Shared::new(0);
        let draws = Arc::new(AtomicUsize::new(0));
        let mut siv = Cursive::new();
        siv.add_layer(DrawCounter {
            value: value.clone(),
            draws: Arc::clone(&draws),
        });
        let mut runner =
            CursiveRunner::new(siv, Box::new(WigglyBackend::new(vec![Vec2::new(20, 5)])));
        runner.refresh();

        runner.step();
        assert_eq!(draws.load(Ordering::Relaxed), 1);

        std::thread::spawn(move || value.set(1)).join().unwrap();
        runner.step();
        assert_eq!(draws.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_refresh_shows_the_changes_made_before_it_once() {
        let value = Shared::new(0);
        let draws = Arc::new(AtomicUsize::new(0));
        let mut siv = Cursive::new();
        siv.add_layer(DrawCounter {
            value: value.clone(),
            draws: Arc::clone(&draws),
        });
        let mut runner =
            CursiveRunner::new(siv, Box::new(WigglyBackend::new(vec![Vec2::new(20, 5)])));
        runner.refresh();

        value.set(1);
        runner.refresh();
        draws.store(0, Ordering::Relaxed);
        runner.step();
        assert_eq!(draws.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_value_changing_continuously_lets_the_loop_wait() {
        const STEPS: u32 = 5;

        let value = Shared::new(0);
        let draws = Arc::new(AtomicUsize::new(0));
        let mut siv = Cursive::new();
        siv.add_layer(DrawCounter {
            value: value.clone(),
            draws: Arc::clone(&draws),
        });
        let mut runner =
            CursiveRunner::new(siv, Box::new(WigglyBackend::new(vec![Vec2::new(20, 5)])));
        runner.refresh();

        let stop = Arc::new(AtomicBool::new(false));
        let writer = std::thread::spawn({
            let stop = Arc::clone(&stop);
            move || {
                while !stop.load(Ordering::Relaxed) {
                    value.update(|v| *v += 1);
                }
            }
        });

        let start = Instant::now();
        for _ in 0..STEPS {
            runner.step();
        }
        let elapsed = start.elapsed();
        stop.store(true, Ordering::Relaxed);
        writer.join().unwrap();

        // Each step still waits for input, and refreshes once.
        assert!(elapsed >= Duration::from_millis(INPUT_POLL_DELAY_MS) * STEPS);
        assert!(draws.load(Ordering::Relaxed) <= 1 + STEPS as usize);
    }

    // A runner showing a `DrawCounter`, with `set_fps(10)` and a fake clock: an `Event::Refresh`
    // every 100 ms. Counts the `Refresh` events, and runs `on_refresh` on each.
    struct Ticking {
        runner: CursiveRunner<Cursive>,
        draws: Arc<AtomicUsize>,
        ticks: Arc<AtomicUsize>,
    }

    impl Ticking {
        // A step, and the poll that ends it.
        fn step(&mut self) {
            self.runner.step();
            advance(POLL);
        }
    }

    fn ticking(value: &Shared<usize>, on_refresh: impl Fn() + Send + Sync + 'static) -> Ticking {
        let draws = Arc::new(AtomicUsize::new(0));
        let ticks = Arc::new(AtomicUsize::new(0));
        let mut siv = Cursive::new();
        siv.set_fps(10);
        siv.add_layer(DrawCounter {
            value: value.clone(),
            draws: Arc::clone(&draws),
        });
        siv.add_global_callback(event::Event::Refresh, {
            let ticks = Arc::clone(&ticks);
            move |_| {
                ticks.fetch_add(1, Ordering::Relaxed);
                on_refresh();
            }
        });
        let mut runner =
            CursiveRunner::new(siv, Box::new(WigglyBackend::new(vec![Vec2::new(20, 5)])));
        runner.now = fake_now;
        runner.refresh();
        draws.store(0, Ordering::Relaxed);
        Ticking {
            runner,
            draws,
            ticks,
        }
    }

    #[test]
    fn refresh_events_keep_their_pace_while_a_value_changes() {
        let value = Shared::new(0);
        let mut ticking = ticking(&value, || ());
        for step in 0..12 {
            value.set(step);
            ticking.step();
        }
        assert_eq!(ticking.ticks.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn a_refresh_event_changing_a_value_draws_once() {
        let value = Shared::new(0);
        let mut ticking = ticking(&value, {
            let value = value.clone();
            move || value.update(|v| *v += 1)
        });
        for _ in 0..12 {
            ticking.step();
        }
        assert_eq!(ticking.ticks.load(Ordering::Relaxed), 3);
        assert_eq!(ticking.draws.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn refresh_events_stay_on_time_while_slow_draws_follow_a_value() {
        const FRAME: Duration = Duration::from_millis(100);
        const DRAW: Duration = Duration::from_millis(80);

        // Reads a shared value when drawn, which takes `DRAW` on the fake clock.
        struct Slow(Shared<usize>);

        impl View for Slow {
            fn draw(&self, _: &Printer) {
                self.0.get();
                advance(DRAW);
            }
        }

        let value = Shared::new(0);
        let first_tick = Arc::new(Mutex::new(None));
        let mut siv = Cursive::new();
        siv.set_fps(10);
        siv.add_layer(Slow(value.clone()));
        siv.add_global_callback(event::Event::Refresh, {
            let first_tick = Arc::clone(&first_tick);
            move |_| {
                first_tick.lock().get_or_insert_with(fake_now);
            }
        });
        let mut runner =
            CursiveRunner::new(siv, Box::new(WigglyBackend::new(vec![Vec2::new(20, 5)])));
        runner.now = fake_now;
        let start = fake_now();
        runner.refresh();

        // The value changes at every poll, and each change redraws the screen.
        while first_tick.lock().is_none() {
            value.update(|v| *v += 1);
            runner.step();
            advance(POLL);
        }
        let first_tick = first_tick.lock().expect("a refresh event ran");
        // At the first poll after the frame was due.
        assert!(first_tick - start <= FRAME + DRAW + POLL);
    }
}

use std::any::Any;
use std::cell::RefCell;
use std::num::NonZeroU32;
#[cfg(feature = "toml")]
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crossbeam_channel::{self, Receiver, Sender};

use crate::{
    Dump, Vec2, backend,
    cursive_run::CursiveRunner,
    direction,
    event::{Event, EventResult},
    observers::{self, ObserverId, Observers},
    printer::Printer,
    theme,
    utils::shared::{Derived, Notifier},
    view::{self, Finder, IntoBoxedView, Position, View, ViewNotFound},
    views::{self, LayerPosition},
};

static DEBUG_VIEW_NAME: &str = "_cursive_debug_view";

type RootView = views::OnEventView<views::ScreensView<views::StackView>>;
type BackendCallback = dyn FnOnce(&mut dyn backend::Backend);
type Callback = dyn FnOnce(&mut Cursive) + Send;

/// Central part of the cursive library.
///
/// It initializes ncurses on creation and cleans up on drop.
/// To use it, you should populate it with views, layouts, and callbacks,
/// then start the event loop with `run()`.
///
/// It uses a list of screen, with one screen active at a time.
pub struct Cursive {
    theme: theme::Theme,

    // The main view
    root: RootView,

    menubar: views::Menubar,

    needs_clear: bool,
    needs_complete_clear: bool,

    running: bool,

    // Handle asynchronous callbacks
    cb_source: Receiver<Box<Callback>>,
    cb_sink: Sender<Box<Callback>>,

    // Set when a shared value read by the views changed: the event loop then refreshes the
    // screen.
    shared_changed: Arc<AtomicBool>,

    // Sets `shared_changed`. Layout and drawing run in its scope.
    notifier: Arc<Notifier>,

    // How many layouts in a row asked for a refresh because their second pass was stale: see
    // `MAX_STALE_REFRESHES`.
    stale_refreshes: u32,

    // Added with `observe`.
    observers: Observers,

    last_size: Vec2,

    // User-provided data.
    user_data: Box<dyn Any>,

    // Handle auto-refresh when no event is received.
    fps: Option<NonZeroU32>,

    // List of callbacks to run on the backend.
    // The current assumption is that we only add calls here during event processing.
    pub(crate) backend_calls: Vec<Box<BackendCallback>>,
}

/// Identifies a screen in the cursive root.
pub type ScreenId = usize;

/// Convenient alias to the result of `Cursive::cb_sink`.
///
/// # Notes
///
/// Callbacks need to be `Send`, which can be limiting in some cases.
///
/// In some case [`send_wrapper`] may help you work around that.
///
/// [`send_wrapper`]: https://crates.io/crates/send_wrapper
pub type CbSink = Sender<Box<dyn FnOnce(&mut Cursive) + Send>>;

new_default!(Cursive);

/// How many refreshes in a row the screen asks for when its layout leaves it out of date, after
/// the second pass.
///
/// A chain of views writing values against the layout order (a bound layer writing a value that
/// a layer behind it reads) shows one more link with each layout pass, two per refresh. A value
/// that changes at every layout keeps the screen out of date: it costs this many refreshes, then
/// none until a layout ends up to date.
const MAX_STALE_REFRESHES: u32 = 3;

impl Cursive {
    /// Creates a new Cursive root, and initialize the back-end.
    ///
    /// You probably don't want to use this function directly, unless you're
    /// using a non-standard backend. Built-in backends have dedicated functions in the
    /// [`CursiveExt`] trait.
    ///
    /// [`CursiveExt`]: https://docs.rs/cursive/0/cursive/trait.CursiveExt.html
    pub fn new() -> Self {
        let theme = theme::load_default();

        let (cb_sink, cb_source) = crossbeam_channel::unbounded();
        let shared_changed = Arc::new(AtomicBool::new(false));
        let notifier = Notifier::new({
            let shared_changed = Arc::clone(&shared_changed);
            move || shared_changed.store(true, Ordering::Release)
        });

        let mut cursive = Cursive {
            theme,
            root: views::OnEventView::new(views::ScreensView::single_screen(
                views::StackView::new(),
            )),
            menubar: views::Menubar::new(),
            last_size: Vec2::zero(),
            needs_clear: true,
            needs_complete_clear: false,
            running: true,
            cb_source,
            cb_sink,
            shared_changed,
            notifier,
            stale_refreshes: 0,
            observers: Observers::default(),
            fps: None,
            user_data: Box::new(()),
            backend_calls: Vec::new(),
        };
        cursive.reset_default_callbacks();

        cursive
    }

    /// Returns the screen size given in the last layout phase.
    ///
    /// Note: this will return `(0, 0)` before the first layout phase.
    pub fn screen_size(&self) -> Vec2 {
        self.last_size
    }

    pub(crate) fn layout(&mut self, size: Vec2) {
        self.last_size = size;
        let offset = usize::from(!self.menubar.autohide);
        let size = size.saturating_sub((0, offset));
        // One pass for the whole tree, so containers can share memoized sizes.
        // Shared values read by the views mark the screen for a refresh when they change.
        let notifier = Arc::clone(&self.notifier);
        let mut lay_out = || {
            notifier.scope(|| crate::view::layout_pass::in_layout_pass(|| self.root.layout(size)))
        };
        notifier.take_stale();
        lay_out();
        // A view changed a value during layout, after another view had read it: once more, so
        // that the screen shows the value.
        let is_stale = notifier.take_stale() && {
            lay_out();
            notifier.take_stale()
        };
        if !is_stale {
            self.stale_refreshes = 0;
            return;
        }
        // Still out of date: views changing values in a chain, against the layout order, or a
        // value that changes at every layout. No third pass, but a refresh at the next poll, so
        // that a chain shows its end over a few frames.
        if self.stale_refreshes < MAX_STALE_REFRESHES {
            self.stale_refreshes += 1;
            self.shared_changed.store(true, Ordering::Release);
        }
    }

    /// Runs `f` on this thread, with the latest value of `source`, after it changes.
    ///
    /// `source` is a [`Shared`](crate::utils::shared::Shared) or [`Derived`] value, or a
    /// reference to one. Use it for side effects of a change that no view shows: saving a
    /// setting, moving the focus, or opening a dialog.
    ///
    /// `f` doesn't run when the value is set, but at the next poll of the event loop, and only
    /// once for all the changes made since: it sees the latest value, and may miss the ones in
    /// between. It doesn't run for the current value. A change that `f` makes to `source` runs
    /// it again at the next poll. Like a change of a value that the views show, a change runs
    /// the observers and refreshes the screen at most once per poll.
    ///
    /// `f` runs for each new [`Version`](crate::utils::shared::Version) of `source`, which may
    /// hold an equal value: a value derived from a larger one, or a part of one, gets a new
    /// version whenever the larger one changes. Compare with the previous value in `f` if only
    /// some changes matter.
    ///
    /// Each run of the observers is followed by a redraw. Observing a value that a view changes
    /// at every layout, such as the content of a view whose parent sets a new text in it at each
    /// layout, therefore redraws the screen at every poll.
    ///
    /// The observer belongs to this `Cursive`, not to a view: it runs, and keeps `source` and
    /// what `f` captures, until [`remove_observer`](Self::remove_observer) is called with the
    /// returned id, which `f` can do itself. An observer added for a dialog is removed where the
    /// dialog closes. To change a view when a value changes, a
    /// [`BoundView`](crate::views::BoundView) lives and goes with the view.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::Cursive;
    /// use cursive_core::utils::shared::Shared;
    ///
    /// let volume = Shared::new(0.5_f32);
    /// let mut siv = Cursive::new();
    /// siv.observe(&volume, |_, volume| {
    ///     // Save the setting, set the volume of the player...
    /// });
    /// ```
    pub fn observe<T, S, F>(&mut self, source: S, f: F) -> ObserverId
    where
        T: Send + Sync + 'static,
        S: Into<Derived<T>>,
        F: FnMut(&mut Cursive, &T) + 'static,
    {
        self.observers.add(source.into(), f)
    }

    /// Removes an observer added with [`observe`](Self::observe).
    ///
    /// Does nothing if it was removed already.
    pub fn remove_observer(&mut self, id: ObserverId) {
        self.observers.remove(id);
    }

    /// Returns whether a value that an observer follows changed since the last call.
    ///
    /// See [`observe`](Self::observe).
    pub(crate) fn take_observed_changes(&self) -> bool {
        self.observers.take_changes()
    }

    /// Runs the observers whose value changed since they last ran.
    pub(crate) fn run_observers(&mut self) {
        for id in self.observers.ids() {
            // Unless an observer that ran before removed it.
            let Some(observer) = self.observers.get(id) else {
                continue;
            };
            if observer.run(self) == observers::Run::Behind {
                self.observers.mark_changed();
            }
        }
    }

    /// Returns whether a shared value read by the views changed since the last call.
    ///
    /// See [`utils::shared`](crate::utils::shared).
    pub(crate) fn take_shared_changes(&self) -> bool {
        self.shared_changed.swap(false, Ordering::AcqRel)
    }

    pub(crate) fn draw(&mut self, buffer: &RefCell<crate::buffer::PrintBuffer>) {
        // Some views only read shared values when drawing.
        let notifier = Arc::clone(&self.notifier);
        notifier.scope(|| self.draw_views(buffer));
    }

    fn draw_views(&mut self, buffer: &RefCell<crate::buffer::PrintBuffer>) {
        let size = buffer.borrow().size();

        let printer = Printer::new(size, &self.theme, buffer);

        if self.needs_complete_clear {
            buffer.borrow_mut().clear();
            self.needs_complete_clear = false;
            self.needs_clear = false;
        } else if self.needs_clear {
            printer.clear();
            self.needs_clear = false;
        }

        let selected = self.menubar.receive_events();

        let offset = usize::from(!self.menubar.autohide);

        // The printer for the stackview
        let sv_printer = printer.offset((0, offset)).focused(!selected);

        // Print the stackview background (the blue background) before the menubar
        self.root.get_inner().draw_bg(&sv_printer);

        // Draw the currently active screen
        // If the menubar is active, nothing else can be.
        if self.menubar.visible() {
            let printer = printer.focused(self.menubar.receive_events());
            printer.with_color(crate::style::ColorStyle::primary(), |printer| {
                self.menubar.draw(printer)
            });
        }

        // Finally draw stackview layers
        self.root.get_inner().draw_fg(&sv_printer);
    }

    /// Sets some data to be stored in Cursive.
    ///
    /// It can later on be accessed with `Cursive::user_data()`
    pub fn set_user_data<T: Any>(&mut self, user_data: T) {
        self.user_data = Box::new(user_data);
    }

    /// Attempts to access the user-provided data.
    ///
    /// If some data was set previously with the same type, returns a
    /// reference to it.
    ///
    /// If nothing was set or if the type is different, returns `None`.
    pub fn user_data<T: Any>(&mut self) -> Option<&mut T> {
        self.user_data.downcast_mut()
    }

    /// Attempts to take by value the current user-data.
    ///
    /// If successful, this will replace the current user-data with the unit
    /// type `()`.
    ///
    /// If the current user data is not of the requested type, `None` will be
    /// returned.
    ///
    /// # Examples
    ///
    /// ```rust
    /// let mut siv = cursive_core::Cursive::new();
    ///
    /// // Start with a simple `Vec<i32>` as user data.
    /// siv.set_user_data(vec![1i32, 2, 3]);
    /// assert_eq!(siv.user_data::<Vec<i32>>(), Some(&mut vec![1i32, 2, 3]));
    ///
    /// // Let's mutate the data a bit.
    /// siv.with_user_data(|numbers: &mut Vec<i32>| numbers.push(4));
    ///
    /// // If mutable reference is not enough, we can take the data by value.
    /// let data: Vec<i32> = siv.take_user_data().unwrap();
    /// assert_eq!(data, vec![1i32, 2, 3, 4]);
    ///
    /// // At this point the user data was removed and is no longer available.
    /// assert_eq!(siv.user_data::<Vec<i32>>(), None);
    /// ```
    pub fn take_user_data<T: Any>(&mut self) -> Option<T> {
        // Start by taking the user data and replacing it with a dummy.
        let user_data = std::mem::replace(&mut self.user_data, Box::new(()));

        // Downcast the data to the requested type.
        // If it works, unbox it.
        // It if doesn't, take it back.
        user_data
            .downcast()
            .map_err(|user_data| {
                // If we asked for the wrong type, put it back.
                self.user_data = user_data;
            })
            .map(|boxed| *boxed)
            .ok()
    }

    /// Runs the given closure on the stored user data, if any.
    ///
    /// If no user data was supplied, or if the type is different, nothing
    /// will be run.
    ///
    /// Otherwise, the result will be returned.
    pub fn with_user_data<F, T, R>(&mut self, f: F) -> Option<R>
    where
        F: FnOnce(&mut T) -> R,
        T: Any,
    {
        self.user_data().map(f)
    }

    /// Sets the title for the terminal window.
    ///
    /// Note that not all backends support this.
    pub fn set_window_title<S: Into<String>>(&mut self, title: S) {
        let title = title.into();
        self.backend_calls
            .push(Box::new(move |backend| backend.set_title(title)));
    }

    /// Show the debug console.
    ///
    /// Currently, this will show logs if [`logger::init()`](crate::logger::init()) was called.
    pub fn show_debug_console(&mut self) {
        self.add_layer(
            views::Dialog::around(
                views::ScrollView::new(views::NamedView::new(
                    DEBUG_VIEW_NAME,
                    views::DebugView::new(),
                ))
                .scroll_x(true),
            )
            .title("Debug console"),
        );
    }

    /// Show the debug console, or hide it if it's already visible.
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use cursive_core::Cursive;
    /// # let mut siv = Cursive::new();
    /// siv.add_global_callback('~', Cursive::toggle_debug_console);
    /// ```
    pub fn toggle_debug_console(&mut self) {
        if let Some(pos) = self.screen_mut().find_layer_from_name(DEBUG_VIEW_NAME) {
            self.screen_mut().remove_layer(pos);
        } else {
            self.show_debug_console();
        }
    }

    /// Returns a sink for asynchronous callbacks.
    ///
    /// Returns the sender part of a channel, that allows to send
    /// callbacks to `self` from other threads.
    ///
    /// Callbacks will be executed in the order
    /// of arrival on the next event cycle.
    ///
    /// # Notes
    ///
    /// Callbacks need to be `Send`, which can be limiting in some cases.
    ///
    /// In some case [`send_wrapper`] may help you work around that.
    ///
    /// [`send_wrapper`]: https://crates.io/crates/send_wrapper
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use cursive_core::*;
    /// let mut siv = Cursive::new();
    ///
    /// // quit() will be called during the next event cycle
    /// siv.cb_sink().send(Box::new(|s| s.quit())).unwrap();
    /// ```
    pub fn cb_sink(&self) -> CbSink {
        self.cb_sink.clone()
    }

    /// Plays a scripted sequence of events, as if they were typed.
    ///
    /// Each event is sent after waiting for its delay, counted from the
    /// previous event (or from this call for the first one). This returns
    /// immediately: a background thread waits for each delay, then queues a
    /// callback (through [`cb_sink`](Cursive::cb_sink)) that calls
    /// [`on_event`](Cursive::on_event) on the UI thread. Scripted events
    /// follow the same path as real input: the menubar, the focused view,
    /// then the global callbacks.
    ///
    /// The thread ends after the last event, or as soon as the `Cursive`
    /// instance is gone (it notices when trying to send the next event,
    /// so it may first sleep for the remaining delay). It never keeps the
    /// process alive. The returned handle can be used to wait for the end
    /// of the script; it can be ignored.
    ///
    /// The application does not quit at the end of the script. End it with
    /// an event that quits (for example a key bound to `quit`), or send a
    /// callback yourself with [`cb_sink`](Cursive::cb_sink).
    ///
    /// The event loop processes queued callbacks within one polling period
    /// (a few tens of milliseconds) and redraws the screen right after, so
    /// there is no need for [`set_fps`](Cursive::set_fps) to see the effect
    /// of each event. This holds for [`CursiveRunner::run`] and
    /// [`CursiveRunner::step`] (so for the `run` methods of the `cursive`
    /// crate); a custom loop must process callbacks itself.
    ///
    /// # Examples
    ///
    /// ```rust,no_run
    /// use cursive_core::event::{Event, Key};
    /// use std::time::Duration;
    ///
    /// let mut siv = cursive_core::Cursive::new();
    /// siv.add_global_callback('q', |s| s.quit());
    ///
    /// // The script starts now; it plays while the event loop runs.
    /// siv.play_events([
    ///     (Duration::from_millis(500), Event::Key(Key::Down)),
    ///     (Duration::from_millis(200), Event::Char('d')),
    ///     (Duration::from_secs(1), Event::Char('q')),
    /// ]);
    ///
    /// // Then run the event loop with a backend of your choice,
    /// // for example `siv.run()` from the `cursive` crate.
    /// ```
    pub fn play_events<I>(&self, events: I) -> std::thread::JoinHandle<()>
    where
        I: IntoIterator<Item = (std::time::Duration, Event)>,
    {
        let events: Vec<_> = events.into_iter().collect();
        let cb_sink = self.cb_sink();
        std::thread::spawn(move || {
            for (delay, event) in events {
                std::thread::sleep(delay);
                if cb_sink.send(Box::new(move |s| s.on_event(event))).is_err() {
                    // The application is gone.
                    return;
                }
            }
        })
    }

    /// Selects the menubar.
    pub fn select_menubar(&mut self) {
        if let Ok(res) = self.menubar.take_focus(direction::Direction::none()) {
            res.process(self);
        }
    }

    /// Sets the menubar autohide feature.
    ///
    /// * When enabled (default), the menu is only visible when selected.
    /// * When disabled, the menu is always visible and reserves the top row.
    pub fn set_autohide_menu(&mut self, autohide: bool) {
        self.menubar.autohide = autohide;
    }

    /// Access the menu tree used by the menubar.
    ///
    /// This allows to add menu items to the menubar.
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use cursive_core::{Cursive, event};
    /// # use cursive_core::views::{Dialog};
    /// # use cursive_core::traits::*;
    /// # use cursive_core::menu;
    /// #
    /// let mut siv = Cursive::new();
    ///
    /// siv.menubar()
    ///     .add_subtree(
    ///         "File",
    ///         menu::Tree::new()
    ///             .leaf("New", |s| s.add_layer(Dialog::info("New file!")))
    ///             .subtree(
    ///                 "Recent",
    ///                 menu::Tree::new().with(|tree| {
    ///                     for i in 1..100 {
    ///                         tree.add_leaf(format!("Item {}", i), |_| ())
    ///                     }
    ///                 }),
    ///             )
    ///             .delimiter()
    ///             .with(|tree| {
    ///                 for i in 1..10 {
    ///                     tree.add_leaf(format!("Option {}", i), |_| ());
    ///                 }
    ///             })
    ///             .delimiter()
    ///             .leaf("Quit", |s| s.quit()),
    ///     )
    ///     .add_subtree(
    ///         "Help",
    ///         menu::Tree::new()
    ///             .subtree(
    ///                 "Help",
    ///                 menu::Tree::new()
    ///                     .leaf("General", |s| s.add_layer(Dialog::info("Help message!")))
    ///                     .leaf("Online", |s| s.add_layer(Dialog::info("Online help?"))),
    ///             )
    ///             .leaf("About", |s| s.add_layer(Dialog::info("Cursive v0.0.0"))),
    ///     );
    ///
    /// siv.add_global_callback(event::Key::Esc, |s| s.select_menubar());
    /// ```
    pub fn menubar(&mut self) -> &mut views::Menubar {
        &mut self.menubar
    }

    /// Returns the currently used theme.
    pub fn current_theme(&self) -> &theme::Theme {
        &self.theme
    }

    /// Modifies the current theme.
    ///
    /// Shortcut to get the [`Cursive::current_theme()`],
    /// then run [`Cursive::set_theme()`].
    pub fn with_theme<F: FnOnce(&mut theme::Theme)>(&mut self, f: F) {
        f(&mut self.theme);
        self.clear();
    }

    /// Sets the current theme.
    pub fn set_theme(&mut self, theme: theme::Theme) {
        self.theme = theme;
        self.clear();
    }

    /// Updates the current theme.
    pub fn update_theme(&mut self, f: impl FnOnce(&mut theme::Theme)) {
        // We don't just expose a `current_theme_mut` because we may want to
        // run some logic _after_ setting the theme.
        // Though right now, it's only clearing the screen, so...
        let mut theme = self.theme.clone();
        f(&mut theme);
        self.set_theme(theme);
    }

    /// Clears the screen.
    ///
    /// Users rarely have to call this directly.
    pub fn clear(&mut self) {
        self.needs_clear = true;
    }

    /// Force a full redraw on the next frame.
    ///
    /// [`clear`](Self::clear) clears only working area (that cursive writes to), while this method
    /// will do a complete clear. Use it after running external programs, i.e. editor.
    pub fn complete_clear(&mut self) {
        self.needs_complete_clear = true;
    }

    /// Loads a theme from the given file.
    ///
    /// `filename` must point to a valid toml file.
    ///
    /// Must have the `toml` feature enabled.
    #[cfg(feature = "toml")]
    pub fn load_theme_file<P: AsRef<Path>>(&mut self, filename: P) -> Result<(), theme::Error> {
        theme::load_theme_file(filename).map(|theme| self.set_theme(theme))
    }

    /// Loads a theme from the given string content.
    ///
    /// Content must be valid toml.
    ///
    /// Must have the `toml` feature enabled.
    #[cfg(feature = "toml")]
    pub fn load_toml(&mut self, content: &str) -> Result<(), theme::Error> {
        theme::load_toml(content).map(|theme| self.set_theme(theme))
    }

    /// Sets the refresh rate, in frames per second.
    ///
    /// Note that the actual frequency is not guaranteed.
    ///
    /// Between 0 and 30. Call with `fps = 0` to disable (default value).
    pub fn set_fps(&mut self, fps: u32) {
        self.fps = NonZeroU32::new(fps);
    }

    /// Enables or disables automatic refresh of the screen.
    ///
    /// This is a shortcut to call `set_fps` with `30` or `0` depending on
    /// `autorefresh`.
    pub fn set_autorefresh(&mut self, autorefresh: bool) {
        self.set_fps(if autorefresh { 30 } else { 0 });
    }

    /// Returns the current refresh rate, if any.
    ///
    /// Returns `None` if no auto-refresh is set. Otherwise, returns the rate
    /// in frames per second.
    pub fn fps(&self) -> Option<NonZeroU32> {
        self.fps
    }

    /// Returns a reference to the currently active screen.
    pub fn screen(&self) -> &views::StackView {
        self.root.get_inner().screen().unwrap()
    }

    /// Returns a mutable reference to the currently active screen.
    pub fn screen_mut(&mut self) -> &mut views::StackView {
        self.root.get_inner_mut().screen_mut().unwrap()
    }

    /// Returns the id of the currently active screen.
    pub fn active_screen(&self) -> ScreenId {
        self.root.get_inner().active_screen()
    }

    /// Adds a new screen, and returns its ID.
    pub fn add_screen(&mut self) -> ScreenId {
        self.root
            .get_inner_mut()
            .add_screen(views::StackView::new())
    }

    /// Convenient method to create a new screen, and set it as active.
    pub fn add_active_screen(&mut self) -> ScreenId {
        let res = self.add_screen();
        self.set_screen(res);
        res
    }

    /// Sets the active screen. Panics if no such screen exist.
    pub fn set_screen(&mut self, screen_id: ScreenId) {
        self.root.get_inner_mut().set_active_screen(screen_id);
    }

    /// Tries to find the view pointed to by the given selector.
    ///
    /// Runs a closure on the view once it's found, and return the
    /// result.
    ///
    /// If the view is not found, or if it is not of the asked type,
    /// returns None.
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use cursive_core::{Cursive, views, view};
    /// # use cursive_core::traits::*;
    /// let mut siv = Cursive::new();
    ///
    /// siv.add_layer(views::TextView::new("Text #1").with_name("text"));
    ///
    /// siv.add_global_callback('p', |s| {
    ///     s.call_on(
    ///         &view::Selector::Name("text"),
    ///         |view: &mut views::TextView| {
    ///             view.set_content("Text #2");
    ///         },
    ///     );
    /// });
    /// ```
    pub fn call_on<V, F, R>(&mut self, sel: &view::Selector, callback: F) -> Option<R>
    where
        V: View,
        F: FnOnce(&mut V) -> R,
    {
        self.root.call_on(sel, callback)
    }

    /// Tries to find the view identified by the given name.
    ///
    /// Convenient method to use `call_on` with a [`view::Selector::Name`].
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use cursive_core::{Cursive, views};
    /// # use cursive_core::traits::*;
    /// let mut siv = Cursive::new();
    ///
    /// siv.add_layer(views::TextView::new("Text #1").with_name("text"));
    ///
    /// siv.add_global_callback('p', |s| {
    ///     s.call_on_name("text", |view: &mut views::TextView| {
    ///         view.set_content("Text #2");
    ///     });
    /// });
    /// ```
    pub fn call_on_name<V, F, R>(&mut self, name: &str, callback: F) -> Option<R>
    where
        V: View,
        F: FnOnce(&mut V) -> R,
    {
        self.call_on(&view::Selector::Name(name), callback)
    }

    /// Call the given closure on all views with the given name and the correct type.
    pub fn call_on_all_named<V, F>(&mut self, name: &str, callback: F)
    where
        V: View,
        F: FnMut(&mut V),
    {
        self.root.call_on_all(&view::Selector::Name(name), callback);
    }

    /// Convenient method to find a view wrapped in [`NamedView`].
    ///
    /// This looks for a `NamedView<V>` with the given name, and return
    /// a [`ViewRef`] to the wrapped view. The `ViewRef` implements
    /// `DerefMut<Target=T>`, so you can treat it just like a `&mut T`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use cursive_core::Cursive;
    /// # use cursive_core::views::{TextView, ViewRef};
    /// # let mut siv = Cursive::new();
    /// use cursive_core::traits::Nameable;
    ///
    /// siv.add_layer(TextView::new("foo").with_name("id"));
    ///
    /// // Could be called in a callback
    /// let mut view: ViewRef<TextView> = siv.find_name("id").unwrap();
    /// view.set_content("bar");
    /// ```
    ///
    /// Note that you must specify the exact type for the view you're after; for example, using the
    /// wrong item type in a `SelectView` will not find anything:
    ///
    /// ```rust
    /// # use cursive_core::Cursive;
    /// # use cursive_core::views::{SelectView};
    /// # let mut siv = Cursive::new();
    /// use cursive_core::traits::Nameable;
    ///
    /// let select = SelectView::new().item("zero", 0u32).item("one", 1u32);
    /// siv.add_layer(select.with_name("select"));
    ///
    /// // Specifying a wrong type will not return anything.
    /// assert!(siv.find_name::<SelectView<String>>("select").is_none());
    ///
    /// // Omitting the type will use the default type, in this case `String`.
    /// assert!(siv.find_name::<SelectView>("select").is_none());
    ///
    /// // But with the correct type, it works fine.
    /// assert!(siv.find_name::<SelectView<u32>>("select").is_some());
    /// ```
    ///
    /// [`NamedView`]: views::NamedView
    /// [`ViewRef`]: views::ViewRef
    pub fn find_name<V>(&mut self, id: &str) -> Option<views::ViewRef<V>>
    where
        V: View,
    {
        self.call_on_name(id, views::NamedView::<V>::get_mut)
    }

    /// Moves the focus to the view identified by `name`.
    ///
    /// Convenient method to call `focus` with a [`view::Selector::Name`].
    pub fn focus_name(&mut self, name: &str) -> Result<EventResult, ViewNotFound> {
        self.focus(&view::Selector::Name(name))
    }

    /// Moves the focus to the view identified by `sel`.
    pub fn focus(&mut self, sel: &view::Selector) -> Result<EventResult, ViewNotFound> {
        self.root.focus_view(sel)
    }

    /// Adds a global callback.
    ///
    /// Will be triggered on the given key press when no view catches it.
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use cursive_core::*;
    /// let mut siv = Cursive::new();
    ///
    /// siv.add_global_callback('q', |s| s.quit());
    /// ```
    pub fn add_global_callback<F, E: Into<Event>>(&mut self, event: E, cb: F)
    where
        F: FnMut(&mut Cursive) + 'static + Send + Sync,
    {
        self.set_on_post_event(event.into(), cb);
    }

    /// Registers a callback for ignored events.
    ///
    /// This is the same as `add_global_callback`, but can register any `EventTrigger`.
    pub fn set_on_post_event<F, E>(&mut self, trigger: E, cb: F)
    where
        F: FnMut(&mut Cursive) + 'static + Send + Sync,
        E: Into<crate::event::EventTrigger>,
    {
        self.root.set_on_event(trigger, crate::immut1!(cb));
    }

    /// Registers a priority callback.
    ///
    /// If an event matches the given trigger, it will not be sent to the view
    /// tree and will go to the given callback instead.
    ///
    /// Note that regular "post-event" callbacks will also be skipped for
    /// these events.
    pub fn set_on_pre_event<F, E>(&mut self, trigger: E, cb: F)
    where
        F: FnMut(&mut Cursive) + 'static + Send + Sync,
        E: Into<crate::event::EventTrigger>,
    {
        self.root.set_on_pre_event(trigger, crate::immut1!(cb));
    }

    /// Registers an inner priority callback.
    ///
    /// See [`OnEventView`] for more information.
    ///
    /// [`OnEventView`]: crate::views::OnEventView::set_on_pre_event_inner()
    pub fn set_on_pre_event_inner<E, F>(&mut self, trigger: E, cb: F)
    where
        E: Into<crate::event::EventTrigger>,
        F: Fn(&Event) -> Option<EventResult> + 'static + Send + Sync,
    {
        self.root
            .set_on_pre_event_inner(trigger, move |_, event| cb(event));
    }

    /// Registers an inner callback.
    ///
    /// See [`OnEventView`] for more information.
    ///
    /// [`OnEventView`]: crate::views::OnEventView::set_on_event_inner()
    pub fn set_on_event_inner<E, F>(&mut self, trigger: E, cb: F)
    where
        E: Into<crate::event::EventTrigger>,
        F: Fn(&Event) -> Option<EventResult> + 'static + Send + Sync,
    {
        self.root
            .set_on_event_inner(trigger, move |_, event| cb(event));
    }

    /// Sets the only global callback for the given event.
    ///
    /// Any other callback for this event will be removed.
    ///
    /// See also [`Cursive::add_global_callback`].
    pub fn set_global_callback<F, E: Into<Event>>(&mut self, event: E, cb: F)
    where
        F: FnMut(&mut Cursive) + 'static + Send + Sync,
    {
        let event = event.into();
        self.clear_global_callbacks(event.clone());
        self.add_global_callback(event, cb);
    }

    /// Fetches the type name of a view in the tree.
    pub fn debug_name(&mut self, name: &str) -> Option<&'static str> {
        let mut result = None;

        self.root.call_on_any(
            &view::Selector::Name(name),
            &mut |v: &mut dyn crate::View| result = Some(v.type_name()),
        );
        result
    }

    /// Removes any callback tied to the given event.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::Cursive;
    /// let mut siv = Cursive::new();
    ///
    /// siv.add_global_callback('q', |s| s.quit());
    /// siv.clear_global_callbacks('q');
    /// ```
    pub fn clear_global_callbacks<E>(&mut self, event: E)
    where
        E: Into<Event>,
    {
        let event = event.into();
        self.root.clear_event(event);
    }

    /// Clear all currently-registered global callbacks.
    ///
    /// You may want to call `reset_default_callbacks()` afterwards.
    pub fn clear_all_global_callbacks(&mut self) {
        self.root.clear_callbacks();
    }

    /// This resets the default callbacks.
    ///
    /// Currently this mostly includes exiting on Ctrl-C, and handling window resize.
    pub fn reset_default_callbacks(&mut self) {
        self.set_on_pre_event(Event::CtrlChar('c'), |s| s.quit());
        self.set_on_pre_event(Event::Exit, |s| s.quit());

        self.set_on_pre_event(Event::WindowResize, |s| s.clear());
    }

    /// Add a layer to the current screen.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::{Cursive, views};
    /// let mut siv = Cursive::new();
    ///
    /// siv.add_layer(views::TextView::new("Hello world!"));
    /// ```
    pub fn add_layer<T>(&mut self, view: T)
    where
        T: IntoBoxedView,
    {
        self.screen_mut().add_layer(view);
    }

    /// Adds a new full-screen layer to the current screen.
    ///
    /// Fullscreen layers have no shadow.
    pub fn add_fullscreen_layer<T>(&mut self, view: T)
    where
        T: IntoBoxedView,
    {
        self.screen_mut().add_fullscreen_layer(view);
    }

    /// Convenient method to remove a layer from the current screen.
    pub fn pop_layer(&mut self) -> Option<Box<dyn View>> {
        self.screen_mut().pop_layer()
    }

    /// Convenient stub forwarding layer repositioning.
    pub fn reposition_layer(&mut self, layer: LayerPosition, position: Position) {
        self.screen_mut().reposition_layer(layer, position);
    }

    /// Processes an event.
    ///
    /// * If the menubar is active, it will be handled the event.
    /// * The view tree will be handled the event.
    /// * If ignored, global_callbacks will be checked for this event.
    pub fn on_event(&mut self, event: Event) {
        if let Event::Mouse {
            event, position, ..
        } = event
            && event.grabs_focus()
            && !self.menubar.autohide
            && !self.menubar.has_submenu()
            && position.y == 0
        {
            self.select_menubar();
        }

        if self.menubar.receive_events() {
            self.menubar.on_event(event).process(self);
        } else {
            let offset = usize::from(!self.menubar.autohide);

            let result = View::on_event(&mut self.root, event.relativized((0, offset)));

            if let EventResult::Consumed(Some(cb)) = result {
                cb(self);
            }
        }
    }

    /// Try to process a single callback.
    ///
    /// Returns `true` if a callback was processed, `false` if there was
    /// nothing to process.
    pub(crate) fn process_callback(&mut self) -> bool {
        match self.cb_source.try_recv() {
            Ok(cb) => {
                cb(self);
                true
            }
            _ => false,
        }
    }

    /// Returns `true` until [`quit(&mut self)`] is called.
    ///
    /// [`quit(&mut self)`]: #method.quit
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Runs a dummy event loop.
    ///
    /// Initializes a dummy backend for the event loop.
    pub fn run_dummy(&mut self) {
        self.run_with(backend::Dummy::init)
    }

    /// Returns a new runner on the given backend.
    ///
    /// Used to manually control the event loop. In most cases, running
    /// `Cursive::run_with` will be easier.
    ///
    /// The runner will borrow `self`; when dropped, it will clear out the
    /// terminal, and the cursive instance will be ready for another run if
    /// needed.
    pub fn runner(&mut self, backend: Box<dyn backend::Backend>) -> CursiveRunner<&mut Self> {
        self.running = true;
        CursiveRunner::new(self, backend)
    }

    /// Returns a new runner on the given backend.
    ///
    /// Used to manually control the event loop. In most cases, running
    /// `Cursive::run_with` will be easier.
    ///
    /// The runner will embed `self`; when dropped, it will clear out the
    /// terminal, and the cursive instance will be dropped as well.
    pub fn into_runner(self, backend: Box<dyn backend::Backend>) -> CursiveRunner<Self> {
        CursiveRunner::new(self, backend)
    }

    /// Initialize the backend and runs the event loop.
    ///
    /// Used for infallible backend initializers.
    pub fn run_with<F>(&mut self, backend_init: F)
    where
        F: FnOnce() -> Box<dyn backend::Backend>,
    {
        self.try_run_with::<(), _>(|| Ok(backend_init())).unwrap();
    }

    /// Initialize the backend and runs the event loop.
    ///
    /// Returns an error if initializing the backend fails.
    pub fn try_run_with<E, F>(&mut self, backend_init: F) -> Result<(), E>
    where
        F: FnOnce() -> Result<Box<dyn backend::Backend>, E>,
    {
        let mut runner = self.runner(backend_init()?);

        runner.run();

        Ok(())
    }

    /// Stops the event loop.
    pub fn quit(&mut self) {
        self.running = false;
    }

    /// Does not do anything.
    pub fn noop(&mut self) {
        // foo
    }

    /// Dump the current state of the Cursive root.
    ///
    /// *It will clear out this `Cursive` instance* and save everything, including:
    /// * The view tree
    /// * Callbacks
    /// * Menubar
    /// * User data
    /// * Callback sink
    /// * Observers
    ///
    /// After calling this, the cursive object will be as if newly created.
    pub fn dump(&mut self) -> crate::Dump {
        let (cb_sink, cb_source) = crossbeam_channel::unbounded();
        let root =
            views::OnEventView::new(views::ScreensView::single_screen(views::StackView::new()));
        Dump {
            cb_sink: std::mem::replace(&mut self.cb_sink, cb_sink),
            cb_source: std::mem::replace(&mut self.cb_source, cb_source),
            fps: self.fps.take(),
            menubar: std::mem::take(&mut self.menubar),
            root_view: std::mem::replace(&mut self.root, root),
            theme: std::mem::take(&mut self.theme),
            user_data: std::mem::replace(&mut self.user_data, Box::new(())),
            observers: {
                let observers = std::mem::take(&mut self.observers);
                // The observers that come after one calling `dump` are not run this time.
                observers.mark_changed();
                observers
            },
        }
    }

    /// Restores the state from a previous dump.
    ///
    /// This will discard everything from this `Cursive` instance.
    /// In particular:
    /// * All current views will be dropped, replaced by the dump.
    /// * All callbacks will be replaced.
    /// * Menubar will be replaced.
    /// * User Data will be replaced.
    /// * Observers will be replaced.
    /// * The callback channel will be replaced - any previous call to
    ///   `cb_sink` on this instance will be disconnected.
    pub fn restore(&mut self, dump: Dump) {
        self.cb_sink = dump.cb_sink;
        self.cb_source = dump.cb_source;
        self.fps = dump.fps;
        self.menubar = dump.menubar;
        self.root = dump.root_view;
        self.theme = dump.theme;
        self.user_data = dump.user_data;
        self.observers = dump.observers;
        self.clear();
    }
}

// Callback blueprint
crate::fn_blueprint!("Cursive.quit", |_config, _context| {
    let cb: std::sync::Arc<dyn Fn(&mut Cursive) + Send + Sync> = std::sync::Arc::new(|s| s.quit());
    Ok(cb)
});

#[cfg(test)]
mod test_play_events {
    use super::*;
    use crate::event::Key;
    use crate::view::Nameable;
    use crate::views::EditView;
    use crate::{Vec2, style};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    /// Backend with no input and no output.
    struct Idle;

    impl backend::Backend for Idle {
        fn poll_event(&mut self) -> Option<Event> {
            None
        }
        fn set_title(&mut self, _: String) {}
        fn refresh(&mut self) {}
        fn has_colors(&self) -> bool {
            false
        }
        fn screen_size(&self) -> Vec2 {
            Vec2::new(20, 5)
        }
        fn move_to(&self, _: Vec2) {}
        fn print(&self, _: &str) {}
        fn clear(&self, _: style::Color) {}
        fn set_color(&self, colors: style::ColorPair) -> style::ColorPair {
            colors
        }
        fn set_effect(&self, _: style::Effect) {}
        fn unset_effect(&self, _: style::Effect) {}
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn events_arrive_in_order_and_take_effect() {
        let mut siv = Cursive::new();
        siv.add_layer(EditView::new().with_name("edit"));

        let presses = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&presses);
        siv.add_global_callback(Key::F1, move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        siv.add_global_callback(Key::F2, |s| s.quit());

        let handle = siv.play_events([
            (ms(1), Event::Char('a')),
            (ms(1), Event::Key(Key::F1)),
            (ms(1), Event::Char('b')),
            (ms(1), Event::Key(Key::F1)),
            (ms(1), Event::Char('c')),
            (ms(1), Event::Key(Key::F2)),
        ]);

        // Generous deadline, so that a failure cannot hang the test.
        let deadline = Instant::now() + Duration::from_secs(20);
        {
            let mut runner = siv.runner(Box::new(Idle));
            while runner.is_running() && Instant::now() < deadline {
                runner.step();
            }
            assert!(!runner.is_running(), "script did not reach its quit event");
        }

        handle.join().unwrap();
        assert_eq!(presses.load(Ordering::SeqCst), 2);
        let content = siv
            .call_on_name("edit", |v: &mut EditView| v.get_content())
            .unwrap();
        assert_eq!(&*content, "abc");
    }

    #[test]
    fn empty_script_ends() {
        let siv = Cursive::new();
        siv.play_events(std::iter::empty()).join().unwrap();
    }

    #[test]
    fn dropping_the_application_ends_the_script() {
        let siv = Cursive::new();
        let handle = siv.play_events([
            (ms(50), Event::Char('a')),
            (Duration::from_secs(3600), Event::Char('b')),
        ]);
        drop(siv);

        // The first send fails after ~50ms, so the hour-long delay is never
        // waited. Poll `is_finished` so that a regression fails instead of
        // hanging.
        let deadline = Instant::now() + Duration::from_secs(20);
        while !handle.is_finished() && Instant::now() < deadline {
            std::thread::sleep(ms(5));
        }
        assert!(
            handle.is_finished(),
            "script thread outlived the application"
        );
        handle.join().unwrap();
    }
}

#[cfg(test)]
mod test_shared_values {
    use super::*;
    use crate::utils::shared::Shared;
    use crate::view::Nameable;
    use crate::views::{EditView, LinearLayout, TextContent, TextView};

    // A view showing nothing, that reads a shared value when laid out.
    struct Reader {
        value: Shared<usize>,
        seen: usize,
    }

    impl Reader {
        fn new(value: &Shared<usize>) -> Self {
            Reader {
                value: value.clone(),
                seen: 0,
            }
        }
    }

    impl View for Reader {
        fn draw(&self, _: &Printer) {}

        fn layout(&mut self, _: Vec2) {
            self.seen = *self.value.get();
        }
    }

    // A view showing nothing, that sets a shared value when laid out.
    struct Writer(Shared<usize>);

    impl View for Writer {
        fn draw(&self, _: &Printer) {}

        fn layout(&mut self, _: Vec2) {
            self.0.set(7);
        }
    }

    const SIZE: Vec2 = Vec2::new(10, 10);

    #[test]
    fn a_change_from_another_thread_asks_for_a_refresh() {
        let value = Shared::new(0);
        let mut siv = Cursive::new();
        siv.add_layer(Reader::new(&value));
        siv.layout(SIZE);
        assert!(!siv.take_shared_changes());

        let writer = value.clone();
        std::thread::spawn(move || {
            for i in 1..=1000 {
                writer.set(i);
            }
        })
        .join()
        .unwrap();
        assert!(siv.take_shared_changes());
        assert!(!siv.take_shared_changes());
    }

    #[test]
    fn a_value_no_view_reads_stops_asking_for_refreshes() {
        let value = Shared::new(0);
        let mut siv = Cursive::new();
        siv.add_layer(Reader::new(&value));
        siv.layout(SIZE);
        siv.pop_layer();

        // The refresh that follows the next change doesn't read it anymore.
        value.set(1);
        siv.take_shared_changes();
        siv.layout(SIZE);
        value.set(2);
        assert!(!siv.take_shared_changes());
    }

    #[test]
    fn a_value_changed_at_each_layout_asks_for_a_few_refreshes_in_a_row() {
        // A parent showing a new text in an edit view at each layout, after measuring it: each
        // layout ends out of date.
        struct Relabel {
            view: EditView,
            layouts: usize,
        }

        impl crate::view::ViewWrapper for Relabel {
            crate::wrap_impl!(self.view: EditView);

            fn wrap_layout(&mut self, size: Vec2) {
                self.layouts += 1;
                self.view.set_content(self.layouts.to_string());
                self.view.layout(size);
            }
        }

        let relabel = || Relabel {
            view: EditView::new(),
            layouts: 0,
        };
        let asks_for_refresh = |siv: &mut Cursive| {
            siv.layout(SIZE);
            siv.take_shared_changes()
        };
        let mut siv = Cursive::new();
        siv.add_layer(relabel());
        let asked: Vec<bool> = (0..6).map(|_| asks_for_refresh(&mut siv)).collect();
        assert_eq!(
            asked.iter().filter(|asked| **asked).count(),
            MAX_STALE_REFRESHES as usize
        );
        assert_eq!(asked[MAX_STALE_REFRESHES as usize..], [false; 3]);

        // A layout that ends up to date starts the count again.
        siv.pop_layer();
        asks_for_refresh(&mut siv);
        siv.add_layer(relabel());
        assert!(asks_for_refresh(&mut siv));
    }

    #[test]
    fn a_change_during_layout_asks_for_another_refresh() {
        // The reader is laid out before the value changes: it needs another refresh.
        let value = Shared::new(0);
        let mut siv = Cursive::new();
        siv.add_layer(
            LinearLayout::vertical()
                .child(Reader::new(&value).with_name("reader"))
                .child(Writer(value.clone())),
        );
        siv.layout(SIZE);
        assert!(siv.take_shared_changes());

        siv.layout(SIZE);
        let seen = siv.call_on_name("reader", |reader: &mut Reader| reader.seen);
        assert_eq!(seen, Some(7));
    }

    #[test]
    fn dump_and_restore_keep_the_refresh() {
        let value = Shared::new(0);
        let mut siv = Cursive::new();
        siv.add_layer(Reader::new(&value));
        let dump = siv.dump();
        siv.restore(dump);
        siv.layout(SIZE);

        value.set(1);
        assert!(siv.take_shared_changes());
    }

    #[test]
    fn editing_a_child_during_layout_asks_for_no_refresh() {
        // Edits its label each time it is laid out, before laying it out.
        struct Relabel {
            label: TextView,
            layouts: usize,
            edit: fn(&mut TextView, usize),
        }

        impl View for Relabel {
            fn draw(&self, printer: &Printer) {
                self.label.draw(printer);
            }

            fn layout(&mut self, size: Vec2) {
                self.layouts += 1;
                (self.edit)(&mut self.label, self.layouts);
                self.label.layout(size);
            }
        }

        let edits: [fn(&mut TextView, usize); 2] = [
            |label, layouts| label.set_content(format!("layout {layouts}")),
            |label, layouts| label.append(format!(" {layouts}")),
        ];
        for edit in edits {
            let mut siv = Cursive::new();
            siv.add_layer(Relabel {
                label: TextView::empty(),
                layouts: 0,
                edit,
            });
            siv.layout(SIZE);
            siv.layout(SIZE);
            assert!(!siv.take_shared_changes());
        }
    }

    #[test]
    fn a_live_view_refreshes_other_screens_sharing_its_content() {
        let name = Shared::new(String::from("one"));
        let content = TextContent::new("");
        let mut writer = Cursive::new();
        writer.add_layer(TextView::new_with_content(content.clone()).source({
            let name = name.clone();
            move || name.get().to_string()
        }));
        let mut reader = Cursive::new();
        reader.add_layer(TextView::new_with_content(content));
        writer.layout(SIZE);
        reader.layout(SIZE);
        reader.take_shared_changes();

        name.set(String::from("two"));
        writer.layout(SIZE);
        assert!(reader.take_shared_changes());
    }
}

//! Values shared between views and the rest of the application, that redraw the screen when
//! they change.
//!
//! # The simplest form: a live view reading a `Shared` value
//!
//! A [`Shared<T>`] is a value that can be read and changed from anywhere, including other
//! threads. A live view, such as [`TextView::live`](crate::views::TextView::live), calls its
//! closure on each refresh. If that closure reads a `Shared` value, changing the value refreshes
//! the screen: no names to look views up, no callback through
//! [`Cursive::cb_sink`](crate::Cursive::cb_sink), and no [`Cursive::set_fps`](crate::Cursive::set_fps).
//!
//! ```rust
//! use cursive_core::utils::shared::Shared;
//! use cursive_core::views::TextView;
//!
//! let downloaded = Shared::new(0);
//!
//! let view = TextView::live({
//!     let downloaded = downloaded.clone();
//!     move || format!("{} files", downloaded.get())
//! });
//!
//! // From anywhere, possibly another thread: the screen shows it shortly after.
//! std::thread::spawn(move || downloaded.set(1));
//! ```
//!
//! # Derived values
//!
//! A [`Derived<T>`] is a read-only value computed from others, with [`Shared::map`],
//! [`Derived::map`], [`map2`](Derived::map2) or [`zip`](Derived::zip). It is computed when read,
//! and only if a source changed since the last time. Use one when a value is computed once for
//! several views, or give one to a view that follows it, such as
//! [`TextView::live`](crate::views::TextView::live) or
//! [`ProgressBar::source`](crate::views::ProgressBar::source):
//!
//! ```rust
//! use cursive_core::utils::shared::Shared;
//! use cursive_core::views::{LinearLayout, ProgressBar, TextView};
//!
//! #[derive(Clone, Default)]
//! struct Stats {
//!     done: usize,
//!     current: String,
//! }
//!
//! let stats = Shared::new(Stats::default());
//! let dashboard = LinearLayout::vertical()
//!     .child(TextView::live(
//!         stats.map(|s| format!("Copying {}", s.current)),
//!     ))
//!     .child(ProgressBar::new().max(10).source(stats.map(|s| s.done)));
//!
//! // In a worker thread:
//! stats.update(|s| {
//!     s.done += 1;
//!     s.current = String::from("b.txt");
//! });
//! ```
//!
//! [`Derived::zip`] combines several values ([`zip_all`](Derived::zip_all) a list of them), and
//! [`switch`](Derived::switch) follows a value selected by another, such as the item selected in
//! a list. The function of a derived value must only use its arguments: a value that it would
//! read itself wouldn't be followed.
//!
//! ```rust
//! use cursive_core::utils::shared::{Derived, Shared};
//! use cursive_core::views::TextView;
//!
//! // Each changed by a sensor thread.
//! let temperatures = vec![Shared::new(20), Shared::new(15)];
//! let unit = Shared::new("°C");
//! // Changed when a sensor is selected in a list.
//! let selected = Shared::new(0);
//!
//! let reading = selected.switch({
//!     let temperatures = temperatures.clone();
//!     move |&i| temperatures[i].clone()
//! });
//! let label = TextView::live(
//!     Derived::zip((&reading, &unit)).map(|(temperature, unit)| format!("{temperature}{unit}")),
//! );
//! ```
//!
//! # Equal values
//!
//! Setting a value counts as a change even if the new value is equal to the previous one, and so
//! does computing a derived value again with an equal result: the screen refreshes, and the values
//! derived from it compute again. [`Shared::set_if_changed`] skips equal values, for example for a
//! status that a poller sets again and again, and [`Shared::update_if_changed`] lets the change
//! say whether it changed anything. [`Derived::dedupe`] keeps the version of a derived value when
//! it is computed again with an equal result, so that nothing derived from it computes again:
//!
//! ```rust
//! use cursive_core::utils::shared::Shared;
//! use cursive_core::views::TextView;
//!
//! #[derive(Clone, Default)]
//! struct Mail {
//!     unread: Vec<String>,
//!     selected: usize,
//! }
//!
//! let mail = Shared::new(Mail::default());
//! // Selecting another message doesn't format the count again.
//! let unread = mail.map(|mail| mail.unread.len()).dedupe();
//! let badge = TextView::live(unread.map(|n| format!("{n} unread")));
//! ```
//!
//! # Views that change a value
//!
//! An [`EditView`](crate::views::EditView) can share its content with a `Shared<String>` (see
//! [`EditView::shared_content`](crate::views::EditView::shared_content)): typing changes the
//! value, and views following it show the change. Changing the value elsewhere changes what the
//! `EditView` shows.
//!
//! ```rust
//! use cursive_core::utils::shared::Shared;
//! use cursive_core::views::{EditView, LinearLayout, TextView};
//!
//! let name = Shared::new(String::new());
//! let form = LinearLayout::vertical()
//!     .child(EditView::new().shared_content(name.clone()))
//!     .child(TextView::live(name.map(|name| format!("Hello, {name}!"))));
//!
//! // From a button, for example: the `EditView` shows it.
//! name.set(String::from("Ferris"));
//! ```
//!
//! # How it works
//!
//! Values are pulled rather than pushed: a change doesn't run any code in the views that show
//! it. Views read values when they are laid out or drawn, which `Cursive` does on every refresh.
//!
//! ## Versions
//!
//! Each value carries a [`Version`], which changes with every change of the value. A view that
//! remembers the version it showed knows when nothing changed, without comparing values, and
//! keeps its layout. [`Shared::set`] and [`Shared::update`] change the value and
//! its version together, under a lock: a reader never sees a new value with an old version.
//!
//! ## Waking up the event loop
//!
//! Without an event, the event loop only refreshes the screen when
//! [`Cursive::set_fps`](crate::Cursive::set_fps) asks for it, so a change made from another
//! thread would go unnoticed.
//!
//! When `Cursive` lays out or draws its views, any value they read subscribes that `Cursive`.
//! The next change of the value marks it as changed, and the event loop refreshes the screen at
//! its next poll (within a few tens of milliseconds), then goes back to waiting: however often
//! values change, it doesn't refresh more than once per poll.
//!
//! A subscription only lasts until the next change, and the refresh it triggers subscribes again
//! whatever is still read. A value that no view reads anymore stops refreshing the screen. Values
//! only keep a weak reference to the `Cursive` that read them.
//!
//! Only reads made while laying out or drawing subscribe: a value read in an event handler or a
//! callback doesn't refresh the screen when it changes. The refresh itself comes from
//! [`CursiveRunner::post_events`](crate::CursiveRunner::post_events), which
//! [`step`](crate::CursiveRunner::step) and [`run`](crate::CursiveRunner::run) call: a loop
//! written by hand must call it too.
//!
//! Without a `Cursive` (in tests, or before the event loop starts), values work the same, and
//! nothing is refreshed.
//!
//! ## Derived values
//!
//! A derived value is lazy: reading its [`version`](Derived::version) only reads the versions of
//! its sources, and its function runs when its value is read after a change. The result is kept
//! until then, and shared by all its clones. Sources hold no reference to the values derived
//! from them: dropping a derived value frees it, and since nothing runs when a value changes,
//! changes can't loop.
//!
//! Until a `Shared` value changes, a derived value that was checked already returns its version at
//! once, without reading its sources again. A value reached through several paths (such as
//! `a.map2(&a.map(f), g)`, nested again and again) is checked once per read, not once per path.
//! [`dedupe`](Derived::dedupe) and [`switch`](Derived::switch) compute the value they follow to
//! know their version: the value compared, or the value that selects another.
//!
//! ## Other sources
//!
//! A value that is neither a `Shared` nor derived from one, such as a channel that keeps its last
//! message, can be followed through a [`Source`], with [`Derived::from_source`]. A source signals
//! its changes by changing a `Shared` value that it reads, once the new value can be read, which
//! refreshes the screens that read it. Values derived from a source read it again at each read.
//!
//! ## Locks
//!
//! The function given to [`Shared::update`] runs while the value is locked, and the function of
//! a derived value while its result is locked. Using the same value from inside them (directly,
//! or through a value derived from it) panics, rather than deadlocking. In release builds, a
//! value derived from it that is known since the last change anywhere is returned without
//! reading it, and is the one from before the change. If another thread reads a value derived
//! from it at the same time, both threads can wait for each other instead.
//!
//! ## Large values
//!
//! A `Shared` is a value, not a queue. A view keeps the value it last read, so a change made with
//! [`Shared::update`] while it is shown starts with a copy of the whole value. For a long list or
//! log, that is a copy of every item at each change: prefer a type that is cheap to copy, such as
//! [`Arc<[T]>`](std::sync::Arc) or a persistent vector (the `imbl` crate's `Vector`), and apply
//! changes that come in bursts, such as the messages already waiting in a channel, in a single
//! `update`.

use parking_lot::{Mutex, MutexGuard};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::task::{Wake, Waker};

/// Identifies one state of one shared or derived value.
///
/// It changes with every change of the value: an unchanged version means an unchanged value. A
/// new version doesn't mean a different value: setting a value equal to the previous one, or
/// computing a derived value again with an equal result, gives a new version, unless
/// [`Shared::set_if_changed`] or [`Derived::dedupe`] compares them. Two values only share a
/// version when one follows the other as it is: a [`Derived`] made from a [`Shared`], or a
/// [`switch`](Derived::switch) and the value it selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Version(u64);

// Counts the changes of `Shared` values so far. A derived value checked since the last one
// can't have changed, unless it derives from a `Source`: see `Read`.
static WRITES: AtomicU64 = AtomicU64::new(0);

// The counter of changes: `WRITES`.
#[cfg(not(test))]
fn writes() -> &'static AtomicU64 {
    &WRITES
}

#[cfg(test)]
thread_local! {
    // The counter of changes for the test running on this thread: see `tests::OwnWrites`.
    static TEST_WRITES: Cell<&'static AtomicU64> = const { Cell::new(&WRITES) };
}

// The counter of changes: `WRITES`, unless the test running on this thread has its own.
#[cfg(test)]
fn writes() -> &'static AtomicU64 {
    TEST_WRITES.with(Cell::get)
}

impl Version {
    /// Returns a version that no value had before, for a new value of a [`Source`].
    // `Default` would suggest that the version is the same at each call.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Version(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// A read of derived values: when it started, and which notifier it subscribes.
///
/// Reading the version of a derived value reads the versions of its inputs, and of theirs, down
/// to the `Shared` values, which subscribes the notifier of the current scope to them. A value
/// reached through several paths would be checked once per path, which is exponential in the
/// depth of diamond-shaped graphs. Instead, a derived value remembers the read that last checked
/// its inputs. As long as no `Shared` value changes, its version can't have changed, and the
/// notifier that read subscribed is still subscribed: a following read can use it as is.
///
/// Values derived from a [`Source`] may change without any `Shared` value changing: they only
/// reuse a check during the read that made it.
#[derive(Clone, Copy)]
struct Read {
    // `WRITES` when the read started.
    writes: u64,
    // The id of the notifier of the current scope, if any.
    scope: Option<u64>,
    id: ReadId,
}

// Identifies a read among all those of the process.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ReadId {
    thread: u64,
    // Counts the reads of the thread.
    number: u64,
}

impl ReadId {
    fn next() -> Self {
        thread_local! {
            // The last read of the thread: 0 for none, as `thread_key` is never 0.
            static LAST: Cell<ReadId> = const { Cell::new(ReadId { thread: 0, number: 0 }) };
        }
        LAST.with(|last| {
            let mut id = last.get();
            if id.thread == 0 {
                id.thread = thread_key();
            }
            id.number += 1;
            last.set(id);
            id
        })
    }
}

impl Read {
    fn start() -> Self {
        Read {
            id: ReadId::next(),
            // Loaded before reading any value. A change that it doesn't count is counted by the
            // next read, which checks again. A change that it counts was made under the lock of
            // its value: reading that value waits for the change to end, and sees it.
            writes: writes().load(Ordering::SeqCst),
            // Fails only while the thread exits, outside of any scope.
            scope: CURRENT
                .try_with(|current| current.borrow().as_ref().map(|notifier| notifier.id))
                .ok()
                .flatten(),
        }
    }

    // Whether a value whose inputs were checked during `checked` can be used as is in this read:
    // no `Shared` value changed since this read started, and this read subscribes no other
    // notifier than `checked` did.
    fn is_covered_by(self, checked: Read) -> bool {
        checked.writes >= self.writes && (self.scope.is_none() || checked.scope == self.scope)
    }
}

/// A value as it was at one version.
#[derive(Debug)]
pub struct Snapshot<T> {
    value: Arc<T>,
    version: Version,
}

impl<T> Snapshot<T> {
    /// Creates a snapshot of a value at a version, for a [`Source`].
    pub fn new(value: Arc<T>, version: Version) -> Self {
        Snapshot { value, version }
    }

    /// The value. It stays the same even if the shared value changes later.
    pub fn value(&self) -> &Arc<T> {
        &self.value
    }

    /// The version of the shared value this was taken from.
    pub fn version(&self) -> Version {
        self.version
    }

    /// The value, without its version.
    pub fn into_value(self) -> Arc<T> {
        self.value
    }
}

impl<T> Clone for Snapshot<T> {
    fn clone(&self) -> Self {
        Snapshot {
            value: Arc::clone(&self.value),
            version: self.version,
        }
    }
}

/// Called when a value that was read in its scope changes.
///
/// `Cursive` uses one to know when to refresh the screen.
pub(crate) struct Notifier {
    // Unique: unlike the address of the notifier, never reused for another.
    id: u64,
    notify: Box<dyn Fn() + Send + Sync>,
}

thread_local! {
    // The notifier of the scope this thread is in, if any.
    static CURRENT: RefCell<Option<Arc<Notifier>>> = const { RefCell::new(None) };

    // How many functions of derived values this thread is running.
    static DERIVED_DEPTH: Cell<u32> = const { Cell::new(0) };

    // How many `Shared` values this thread is changing.
    static CHANGES: Cell<u32> = const { Cell::new(0) };

    // Whether the inputs that this thread is reading reached a `Source` (see `track_sources`).
    static REACHED_SOURCE: Cell<bool> = const { Cell::new(false) };
}

/// What the inputs of a derived value were read from, down to the values they derive from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sources {
    /// Only `Shared` values: the inputs can't change until one of those does.
    Shared,
    /// Some [`Source`] too, which may change at any time.
    External,
}

/// The result of reading the inputs of a derived value.
struct Tracked<R> {
    inputs: R,
    sources: Sources,
}

// Tells the enclosing `track_sources` which sources a reused check of inputs reached.
fn report_sources(sources: Sources) {
    if sources == Sources::External {
        REACHED_SOURCE.with(|reached| reached.set(true));
    }
}

// Runs `read_inputs`, which reads the inputs of a derived value, and tells which sources it
// reached.
fn track_sources<R>(read_inputs: impl FnOnce() -> R) -> Tracked<R> {
    // Restores what the enclosing reading reached, adding what this one reached, on panic.
    struct Restore {
        outer: bool,
    }

    impl Drop for Restore {
        fn drop(&mut self) {
            REACHED_SOURCE.with(|reached| reached.set(reached.get() || self.outer));
        }
    }

    let outer = REACHED_SOURCE.with(|reached| reached.replace(false));
    let restore = Restore { outer };
    let inputs = read_inputs();
    std::mem::forget(restore);
    let has_reached = REACHED_SOURCE.with(|reached| reached.replace(outer || reached.get()));
    let sources = if has_reached {
        Sources::External
    } else {
        Sources::Shared
    };
    Tracked { inputs, sources }
}

// Runs `f`, the function of a derived value.
fn in_derived_function<R>(f: impl FnOnce() -> R) -> R {
    // Leaves the function, even on panic.
    struct Leave;

    impl Drop for Leave {
        fn drop(&mut self) {
            let _ = DERIVED_DEPTH.try_with(|depth| depth.set(depth.get() - 1));
        }
    }

    DERIVED_DEPTH.with(|depth| depth.set(depth.get() + 1));
    let _leave = Leave;
    f()
}

// Panics in debug builds when called from the function of a derived value: what it reads there
// isn't followed, and what it changes there changes again at each computation.
fn check_outside_derived_function() {
    debug_assert!(
        DERIVED_DEPTH.try_with(Cell::get).unwrap_or(0) == 0,
        "a `Shared` or `Derived` value was used in the function of a derived value: such a \
         function must only use its arguments (use `map2` or `zip` to follow several values, \
         `switch` to follow a value selected by another, and \
         `Derived::zip((&selection, &items)).switch(..)` to select from a value)"
    );
}

impl Notifier {
    /// Creates a notifier that runs `notify` when a value read in its scope changes.
    pub(crate) fn new(notify: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        Arc::new(Notifier {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            notify: Box::new(notify),
        })
    }

    /// Runs `f` in the scope of this notifier.
    ///
    /// Values read on this thread during `f` call this notifier at their next change.
    pub(crate) fn scope<R>(self: &Arc<Self>, f: impl FnOnce() -> R) -> R {
        // Restores the previous scope, even on panic.
        struct Restore(Option<Arc<Notifier>>);

        impl Drop for Restore {
            fn drop(&mut self) {
                let previous = self.0.take();
                CURRENT.with_borrow_mut(|current| *current = previous);
            }
        }

        let previous = CURRENT.with_borrow_mut(|current| current.replace(Arc::clone(self)));
        let _restore = Restore(previous);
        f()
    }
}

// A number identifying the current thread, never 0.
fn thread_key() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    thread_local! {
        static KEY: Cell<u64> = const { Cell::new(0) };
    }
    KEY.with(|key| {
        if key.get() == 0 {
            key.set(NEXT.fetch_add(1, Ordering::Relaxed));
        }
        key.get()
    })
}

/// A mutex that panics, instead of deadlocking, when the thread holding it locks it again.
struct Lock<T> {
    mutex: Mutex<T>,
    // The `thread_key` of the thread holding the mutex, or 0. Only that thread can set its own
    // key, so it can tell whether it holds the mutex.
    holder: AtomicU64,
    // Explains the panic on re-entry.
    reentry_message: &'static str,
}

struct LockGuard<'a, T> {
    guard: MutexGuard<'a, T>,
    holder: &'a AtomicU64,
}

impl<T> Lock<T> {
    fn new(value: T, reentry_message: &'static str) -> Self {
        Lock {
            mutex: Mutex::new(value),
            holder: AtomicU64::new(0),
            reentry_message,
        }
    }

    fn lock(&self) -> LockGuard<'_, T> {
        let thread = thread_key();
        assert!(
            self.holder.load(Ordering::Relaxed) != thread,
            "{}",
            self.reentry_message
        );
        let guard = self.mutex.lock();
        self.holder.store(thread, Ordering::Relaxed);
        LockGuard {
            guard,
            holder: &self.holder,
        }
    }

    // Whether the current thread holds the mutex.
    fn is_held_here(&self) -> bool {
        self.holder.load(Ordering::Relaxed) == thread_key()
    }
}

impl<T> Drop for LockGuard<'_, T> {
    fn drop(&mut self) {
        // Before `guard` unlocks the mutex.
        self.holder.store(0, Ordering::Relaxed);
    }
}

impl<T> Deref for LockGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> DerefMut for LockGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

/// A value that a [`Derived`] can follow, for adapters to values that are neither [`Shared`] nor
/// derived from one, such as a channel that keeps its last message.
///
/// [`Derived::from_source`] turns one into a `Derived`.
///
/// Both methods return the version of the current value: a new version for each new value, kept
/// while the value stays the same. Values derived from a source read it again at each of their
/// reads: both methods should be cheap when the value didn't change.
///
/// To refresh the screens that read it, a source reads a [`Shared`] value, such as a
/// `Shared<()>`, at the start of both methods, and changes it after each change of its own value,
/// once the new value can be read. A screen refreshed before that would read the old value, and
/// keep showing it.
///
/// The simplest version to return is the one of that `Shared` value, read at the start. A change
/// made just after can then give the new value with the old version, but it changes the `Shared`
/// value next, so the following read sees a new version. A source that doesn't use it creates
/// a new version for each new value, with [`Version::new`].
///
/// For a source that learns about its changes through a [`Waker`], such as a future that it
/// polls, [`Shared::waker`] returns one that changes a `Shared<()>`.
///
/// # Examples
///
/// The last letter sent to a mailbox from other threads, which wakes the [`Waker`] that its
/// last reader left (a `tokio::sync::watch` channel works the same way):
///
/// ```rust
/// use cursive_core::utils::shared::{Derived, Shared, Snapshot, Source, Version};
/// use std::sync::{Arc, Mutex};
/// use std::task::Waker;
///
/// #[derive(Default)]
/// struct Mailbox {
///     letter: Arc<String>,
///     waker: Option<Waker>,
/// }
///
/// fn send(mailbox: &Mutex<Mailbox>, letter: &str) {
///     let waker = {
///         let mut mailbox = mailbox.lock().unwrap();
///         mailbox.letter = Arc::new(letter.to_owned());
///         mailbox.waker.take()
///     };
///     // Once the letter can be read.
///     if let Some(waker) = waker {
///         waker.wake();
///     }
/// }
///
/// struct LastLetter {
///     mailbox: Arc<Mutex<Mailbox>>,
///     // Changed when a letter arrives.
///     arrived: Shared<()>,
///     // Changes `arrived` when woken.
///     waker: Waker,
/// }
///
/// impl Source<String> for LastLetter {
///     fn version(&self) -> Version {
///         self.arrived.version()
///     }
///
///     fn snapshot(&self) -> Snapshot<String> {
///         // First: a letter arriving after this read changes `arrived` again.
///         let version = self.arrived.version();
///         let mut mailbox = self.mailbox.lock().unwrap();
///         mailbox.waker = Some(self.waker.clone());
///         Snapshot::new(Arc::clone(&mailbox.letter), version)
///     }
/// }
///
/// let mailbox = Arc::new(Mutex::new(Mailbox::default()));
/// let arrived = Shared::new(());
/// let letter = Derived::from_source(LastLetter {
///     mailbox: Arc::clone(&mailbox),
///     waker: arrived.waker(),
///     arrived,
/// });
/// let preview = letter.map(|letter| format!("Last letter: {letter}"));
/// assert_eq!(*preview.get(), "Last letter: ");
///
/// std::thread::spawn({
///     let mailbox = Arc::clone(&mailbox);
///     move || send(&mailbox, "Hello")
/// })
/// .join()
/// .unwrap();
/// assert_eq!(*preview.get(), "Last letter: Hello");
/// ```
pub trait Source<T>: Send + Sync {
    /// The current version, without computing the value if possible.
    fn version(&self) -> Version;

    /// The current value and its version.
    fn snapshot(&self) -> Snapshot<T>;
}

/// A source written outside this module.
struct External<S>(S);

impl<T, S: Source<T>> Node<T> for External<S> {
    fn version(&self, _read: Read) -> Version {
        REACHED_SOURCE.with(|reached| reached.set(true));
        self.0.version()
    }

    fn snapshot(&self, _read: Read) -> Snapshot<T> {
        REACHED_SOURCE.with(|reached| reached.set(true));
        self.0.snapshot()
    }
}

/// Something that can be read: a shared value, or a value derived from others.
trait Node<T>: Send + Sync {
    /// The current version, computing the value only if that is the only way to know it.
    fn version(&self, read: Read) -> Version;

    /// The current value and its version.
    fn snapshot(&self, read: Read) -> Snapshot<T>;
}

/// The value of a `Shared`, with everything that is locked with it.
struct Root<T> {
    state: Lock<RootState<T>>,
}

struct RootState<T> {
    value: Arc<T>,
    version: Version,
    // Notifiers to call at the next change. Weak, so that a value never keeps a `Cursive` alive.
    subscribers: Vec<Weak<Notifier>>,
}

impl<T> RootState<T> {
    // Subscribes the notifier of the current scope, if any.
    fn track(&mut self) {
        // `try_with` fails only while the thread exits, outside of any scope: nothing to track.
        let _ = CURRENT.try_with(|current| {
            let current = current.borrow();
            let Some(current) = current.as_ref() else {
                return;
            };
            // Drop the subscriptions of the `Cursive` instances that are gone.
            self.subscribers
                .retain(|subscriber| subscriber.strong_count() > 0);
            let subscribed = self
                .subscribers
                .iter()
                .any(|subscriber| std::ptr::eq(subscriber.as_ptr(), Arc::as_ptr(current)));
            if !subscribed {
                self.subscribers.push(Arc::downgrade(current));
            }
        });
    }

    // Moves to a new version, and returns the subscribers to notify: subscriptions end with the
    // change they wait for.
    fn bump(&mut self) -> Vec<Weak<Notifier>> {
        self.next_version();
        std::mem::take(&mut self.subscribers)
    }

    // Moves to a new version, and counts the change (see `Read`).
    fn next_version(&mut self) {
        self.version = Version::new();
        writes().fetch_add(1, Ordering::SeqCst);
    }

    // Moves to a new version, like `bump`, except for the notifier of the current scope: it is
    // not returned, and stays subscribed for the next change.
    fn bump_quietly(&mut self) -> Vec<Weak<Notifier>> {
        self.next_version();
        // Fails only while the thread exits, outside of any scope.
        let current = CURRENT
            .try_with(|current| current.borrow().as_ref().map(Arc::as_ptr))
            .ok()
            .flatten();
        let (kept, others) = std::mem::take(&mut self.subscribers)
            .into_iter()
            .partition(|subscriber| Some(subscriber.as_ptr()) == current);
        self.subscribers = kept;
        others
    }
}

// Calls the subscribers, once the lock is released.
fn notify(subscribers: Vec<Weak<Notifier>>) {
    for notifier in subscribers.iter().filter_map(Weak::upgrade) {
        (notifier.notify)();
    }
}

impl<T> Root<T> {
    fn lock(&self) -> LockGuard<'_, RootState<T>> {
        check_outside_derived_function();
        self.state.lock()
    }
}

/// Whether a change left a value as it was.
///
/// See [`Shared::set_if_changed`] and [`Shared::update_if_changed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    /// The value changed, and so did its version.
    Changed,
    /// The value stayed as it was, and so did its version.
    Unchanged,
}

/// A change in progress, under the lock of the value.
///
/// Dropping it without [`finish`](Self::finish) or [`cancel`](Self::cancel), when the function
/// changing the value panics, still counts as a change: the value may have changed already.
struct Change<'a, T>(Option<LockGuard<'a, RootState<T>>>);

impl<'a, T> Change<'a, T> {
    fn start(root: &'a Root<T>) -> Self {
        let state = root.lock();
        CHANGES.with(|changes| changes.set(changes.get() + 1));
        Change(Some(state))
    }

    fn value(&mut self) -> &mut Arc<T> {
        &mut self
            .0
            .as_mut()
            .expect("the lock is held until the change ends")
            .value
    }

    // Moves to a new version, unlocks the value and notifies its subscribers. Returns the new
    // version.
    fn finish(mut self) -> Version {
        let mut state = self
            .0
            .take()
            .expect("the lock is held until the change ends");
        let subscribers = state.bump();
        let version = state.version;
        drop(state);
        notify(subscribers);
        version
    }

    // Like `finish`, except for the notifier of the current scope (see `RootState::bump_quietly`).
    fn finish_quietly(mut self) -> Version {
        let mut state = self
            .0
            .take()
            .expect("the lock is held until the change ends");
        let subscribers = state.bump_quietly();
        let version = state.version;
        drop(state);
        notify(subscribers);
        version
    }

    // Unlocks the value, as if nothing happened. Returns its version.
    fn cancel(mut self) -> Version {
        let state = self
            .0
            .take()
            .expect("the lock is held until the change ends");
        state.version
    }
}

impl<T> Drop for Change<'_, T> {
    fn drop(&mut self) {
        let _ = CHANGES.try_with(|changes| changes.set(changes.get() - 1));
        if let Some(mut state) = self.0.take() {
            let subscribers = state.bump();
            drop(state);
            notify(subscribers);
        }
    }
}

/// A value that can be read and changed from anywhere, and that views can follow.
///
/// Cloning a `Shared` gives another handle to the same value, which can be sent to other
/// threads: `T` must be `Send + Sync`. A model that isn't, such as one holding `Rc` or `RefCell`
/// values, has to keep those out of what it shares.
///
/// To change the value based on its current value, use [`update`](Self::update):
/// `value.set(*value.get() + 1)` can lose a change made by another thread in between.
///
/// Reading the value is cheap: it is kept in an [`Arc`], and changes replace that `Arc` (or
/// clone its content first if someone still holds it). Reading only holds the lock to clone the
/// `Arc`, never while the caller looks at the value. [`update`](Self::update) holds it while its
/// function runs.
///
/// See the [module documentation](self) for how views follow it.
pub struct Shared<T> {
    root: Arc<Root<T>>,
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared {
            root: Arc::clone(&self.root),
        }
    }
}

impl<T: Send + Sync + 'static> Shared<T> {
    /// Creates a new shared value.
    pub fn new(value: T) -> Self {
        Shared {
            root: Arc::new(Root {
                state: Lock::new(
                    RootState {
                        value: Arc::new(value),
                        version: Version::new(),
                        subscribers: Vec::new(),
                    },
                    "a `Shared` value was used while it was being changed, directly or through \
                     a value derived from it",
                ),
            }),
        }
    }

    /// Returns the current value.
    ///
    /// The returned value doesn't change when the shared value does: read it again to see the
    /// change.
    pub fn get(&self) -> Arc<T> {
        self.snapshot().value
    }

    /// Returns the current value with its version.
    pub fn snapshot(&self) -> Snapshot<T> {
        let mut state = self.root.lock();
        state.track();
        Snapshot {
            value: Arc::clone(&state.value),
            version: state.version,
        }
    }

    /// Returns the current version.
    pub fn version(&self) -> Version {
        let mut state = self.root.lock();
        state.track();
        state.version
    }

    /// Replaces the value.
    ///
    /// Views following it show the new value at the next refresh, which this triggers (see the
    /// [module documentation](self)). This counts as a change even if the value is equal to the
    /// previous one: a view setting a value at each layout or draw, which a view reads, makes the
    /// screen refresh at every poll of the event loop. [`set_if_changed`](Self::set_if_changed)
    /// skips equal values.
    pub fn set(&self, value: T) {
        let mut state = self.root.lock();
        // Dropping the old value can wait until the lock is released.
        let _old = std::mem::replace(&mut state.value, Arc::new(value));
        let subscribers = state.bump();
        drop(state);
        notify(subscribers);
    }

    /// Changes the value in place, and returns what `f` returns.
    ///
    /// The value is locked while `f` runs: changes from other threads wait, and none is lost,
    /// and so do reads, including the views' when the screen refreshes. `f` must not use this
    /// value, or values derived from it: that panics, or deadlocks if another thread reads a
    /// value derived from it at the same time. In release builds, a derived value known since the
    /// last change anywhere is returned as it was before this change, without panicking.
    ///
    /// This always counts as a change, even if `f` leaves the value as it was, or panics after
    /// changing it (see [`set`](Self::set) about changes made at each layout).
    /// [`update_if_changed`](Self::update_if_changed) lets `f` say whether it changed the value.
    ///
    /// If a view or a [`Snapshot`] still holds the current value, `f` runs on a copy of it (see
    /// [large values](self#large-values)).
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R
    where
        T: Clone,
    {
        let mut change = Change::start(&self.root);
        let result = f(Arc::make_mut(change.value()));
        change.finish();
        result
    }

    /// Replaces the value, unless it is equal to the current one.
    ///
    /// An equal value doesn't count as a change: the version stays the same, and the screen
    /// doesn't refresh. The comparison and the change happen under the lock of the value, so a
    /// change made by another thread in between is never lost.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::utils::shared::{Edit, Shared};
    ///
    /// let status = Shared::new("connected");
    /// // A poller sets the status it found, again and again.
    /// assert_eq!(status.set_if_changed("connected"), Edit::Unchanged);
    /// assert_eq!(status.set_if_changed("offline"), Edit::Changed);
    /// ```
    pub fn set_if_changed(&self, value: T) -> Edit
    where
        T: PartialEq,
    {
        let mut change = Change::start(&self.root);
        if **change.value() == value {
            change.cancel();
            // Dropped once the lock is released.
            drop(value);
            return Edit::Unchanged;
        }
        // Dropped once the lock is released.
        let _old = std::mem::replace(change.value(), Arc::new(value));
        change.finish();
        Edit::Changed
    }

    /// Changes the value in place, counting it as a change only if `f` says so.
    ///
    /// Like [`update`](Self::update), except that `f` returns whether it changed the value. If it
    /// returns [`Edit::Unchanged`], the version stays the same, and the screen doesn't refresh. It
    /// must then leave the value as it was: views that already show it wouldn't show the change.
    ///
    /// As with `update`, `f` runs on a copy of the value if a view or a [`Snapshot`] still holds
    /// it, even if it changes nothing.
    ///
    /// Returns what `f` returned.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::utils::shared::{Edit, Shared};
    ///
    /// let tags = Shared::new(vec![String::from("urgent")]);
    /// let add = |tag: &str| {
    ///     tags.update_if_changed(|tags| {
    ///         if tags.iter().any(|t| t == tag) {
    ///             return Edit::Unchanged;
    ///         }
    ///         tags.push(tag.to_owned());
    ///         Edit::Changed
    ///     })
    /// };
    /// assert_eq!(add("urgent"), Edit::Unchanged);
    /// assert_eq!(add("later"), Edit::Changed);
    /// ```
    pub fn update_if_changed(&self, f: impl FnOnce(&mut T) -> Edit) -> Edit
    where
        T: Clone,
    {
        let mut change = Change::start(&self.root);
        let edit = f(Arc::make_mut(change.value()));
        match edit {
            Edit::Changed => change.finish(),
            Edit::Unchanged => change.cancel(),
        };
        edit
    }

    /// Changes the `Arc` holding the value in place, and returns the version after the change.
    ///
    /// Like [`update`](Self::update), except that `f` can keep or replace the `Arc` without
    /// copying the value, and that only [`Edit::Changed`] counts as a change.
    pub(crate) fn edit(&self, f: impl FnOnce(&mut Arc<T>) -> Edit) -> Version {
        let mut change = Change::start(&self.root);
        match f(change.value()) {
            Edit::Changed => change.finish(),
            Edit::Unchanged => change.cancel(),
        }
    }

    /// Like [`edit`](Self::edit), without refreshing the screen of the current scope.
    ///
    /// See [`replace_quietly`](Self::replace_quietly).
    pub(crate) fn edit_quietly(&self, f: impl FnOnce(&mut Arc<T>) -> Edit) -> Version {
        let mut change = Change::start(&self.root);
        match f(change.value()) {
            Edit::Changed => change.finish_quietly(),
            Edit::Unchanged => change.cancel(),
        }
    }

    /// Replaces the value without refreshing the screen of the current scope.
    ///
    /// For a view writing, during layout, the content it is about to show: refreshing that screen
    /// would only lay it out again, and again if the content changes at every refresh. Other
    /// views of that screen showing the value, laid out earlier in the same refresh, show it at
    /// the next one, whenever something else triggers it. Other screens refresh as usual.
    ///
    /// Returns the new version.
    pub(crate) fn replace_quietly(&self, value: Arc<T>) -> Version {
        let mut change = Change::start(&self.root);
        let old = std::mem::replace(change.value(), value);
        let version = change.finish_quietly();
        // Dropped once the lock is released.
        drop(old);
        version
    }

    /// Changes the value in place, without refreshing the screen of the current scope.
    ///
    /// See [`replace_quietly`](Self::replace_quietly).
    pub(crate) fn update_quietly(&self, f: impl FnOnce(&mut T))
    where
        T: Clone,
    {
        let mut change = Change::start(&self.root);
        f(Arc::make_mut(change.value()));
        change.finish_quietly();
    }

    /// Returns a value computed from this one by `f`.
    ///
    /// See [`Derived::map`].
    pub fn map<U, F>(&self, f: F) -> Derived<U>
    where
        U: Send + Sync + 'static,
        F: Fn(&T) -> U + Send + Sync + 'static,
    {
        Derived::from(self).map(f)
    }

    /// Returns a value computed by `f` from this one and `other`.
    ///
    /// See [`Derived::map2`].
    pub fn map2<U, V, F>(&self, other: impl Into<Derived<U>>, f: F) -> Derived<V>
    where
        U: Send + Sync + 'static,
        V: Send + Sync + 'static,
        F: Fn(&T, &U) -> V + Send + Sync + 'static,
    {
        Derived::from(self).map2(other, f)
    }

    /// Returns a value following the one that `f` selects from this one.
    ///
    /// See [`Derived::switch`].
    pub fn switch<U, D, F>(&self, f: F) -> Derived<U>
    where
        U: Send + Sync + 'static,
        D: Into<Derived<U>>,
        F: Fn(&T) -> D + Send + Sync + 'static,
    {
        Derived::from(self).switch(f)
    }
}

impl<T: Send + Sync + 'static> Node<T> for Shared<T> {
    fn version(&self, _read: Read) -> Version {
        Shared::version(self)
    }

    fn snapshot(&self, _read: Read) -> Snapshot<T> {
        Shared::snapshot(self)
    }
}

impl Shared<()> {
    /// Returns a [`Waker`] that changes this value when woken.
    ///
    /// For a [`Source`] that learns about its changes through a `Waker`, such as a future that it
    /// polls: reading this value in the source subscribes the screens reading the source, and
    /// waking the `Waker` refreshes them.
    ///
    /// Each call creates a new `Waker`: a source that hands one out at each read can create it
    /// once and clone it. A future that wakes its waker while it is polled, as some do to yield,
    /// changes this value at each poll: the screens reading it then refresh continuously.
    pub fn waker(&self) -> Waker {
        struct SetOnWake(Shared<()>);

        impl Wake for SetOnWake {
            fn wake(self: Arc<Self>) {
                self.0.set(());
            }

            fn wake_by_ref(self: &Arc<Self>) {
                self.0.set(());
            }
        }

        Waker::from(Arc::new(SetOnWake(self.clone())))
    }
}

impl<T: Default + Send + Sync + 'static> Default for Shared<T> {
    fn default() -> Self {
        Shared::new(T::default())
    }
}

impl<T: fmt::Debug> fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Inside `update`, the value is locked by this very thread.
        if self.root.state.is_held_here() {
            return f.debug_struct("Shared").finish_non_exhaustive();
        }
        let state = self.root.lock();
        f.debug_struct("Shared")
            .field("value", &state.value)
            .field("version", &state.version)
            .finish()
    }
}

/// What a computed value is computed from: one or several derived values.
trait Inputs: Send + Sync {
    /// The versions of the inputs, which the result is cached for.
    type Versions: PartialEq + Send;
    /// The values of the inputs, with their versions.
    type Snapshots;

    /// The current versions, without computing the values.
    fn versions(&self, read: Read) -> Self::Versions;

    /// The current values, computing them if needed.
    fn snapshots(&self, read: Read) -> Self::Snapshots;

    /// The versions of `snapshots`.
    fn versions_of(snapshots: &Self::Snapshots) -> Self::Versions;
}

impl<T: Send + Sync + 'static> Inputs for Derived<T> {
    type Versions = Version;
    type Snapshots = Snapshot<T>;

    fn versions(&self, read: Read) -> Version {
        self.node.version(read)
    }

    fn snapshots(&self, read: Read) -> Snapshot<T> {
        self.node.snapshot(read)
    }

    fn versions_of(snapshot: &Snapshot<T>) -> Version {
        snapshot.version
    }
}

impl<T: Send + Sync + 'static> Inputs for Vec<Derived<T>> {
    type Versions = Vec<Version>;
    type Snapshots = Vec<Snapshot<T>>;

    fn versions(&self, read: Read) -> Vec<Version> {
        self.iter().map(|input| input.node.version(read)).collect()
    }

    fn snapshots(&self, read: Read) -> Vec<Snapshot<T>> {
        self.iter().map(|input| input.node.snapshot(read)).collect()
    }

    fn versions_of(snapshots: &Vec<Snapshot<T>>) -> Vec<Version> {
        snapshots.iter().map(|snapshot| snapshot.version).collect()
    }
}

// Public, but not reachable from outside the crate: `Zip` can't be implemented elsewhere.
mod sealed {
    use super::Derived;

    // Something a derived value can follow: a `Shared` or `Derived` value, or a reference to one.
    pub trait IntoDerived {
        type Value: Send + Sync + 'static;

        fn into_derived(self) -> Derived<Self::Value>;
    }

    // Implemented by the tuples that `Zip` is implemented for.
    pub trait Sealed {
        fn zip(self) -> Derived<<Self as super::Zip>::Values>
        where
            Self: super::Zip;
    }
}

impl<T: Send + Sync + 'static> sealed::IntoDerived for Shared<T> {
    type Value = T;

    fn into_derived(self) -> Derived<T> {
        Derived::from(self)
    }
}

impl<T: Send + Sync + 'static> sealed::IntoDerived for &Shared<T> {
    type Value = T;

    fn into_derived(self) -> Derived<T> {
        Derived::from(self)
    }
}

impl<T: Send + Sync + 'static> sealed::IntoDerived for Derived<T> {
    type Value = T;

    fn into_derived(self) -> Derived<T> {
        self
    }
}

impl<T: Send + Sync + 'static> sealed::IntoDerived for &Derived<T> {
    type Value = T;

    fn into_derived(self) -> Derived<T> {
        self.clone()
    }
}

/// Values that [`Derived::zip`] combines: a tuple of 2 to 8 [`Shared`] or [`Derived`] values, or
/// references to them.
pub trait Zip: sealed::Sealed {
    /// A tuple of the values, as [`Arc`]s: `(Arc<A>, Arc<B>)` for a [`Shared<A>`] and a
    /// [`Derived<B>`].
    type Values: Send + Sync + 'static;
}

// For a tuple of `$n` values, implements `Inputs` (for derived values) and `Zip`.
macro_rules! tuples {
    ($n:literal; $($input:ident $value:ident $index:tt),+) => {
        impl<$($value: Send + Sync + 'static),+> Inputs for ($(Derived<$value>,)+) {
            type Versions = [Version; $n];
            type Snapshots = ($(Snapshot<$value>,)+);

            fn versions(&self, read: Read) -> Self::Versions {
                [$(self.$index.node.version(read)),+]
            }

            fn snapshots(&self, read: Read) -> Self::Snapshots {
                ($(self.$index.node.snapshot(read),)+)
            }

            fn versions_of(snapshots: &Self::Snapshots) -> Self::Versions {
                [$(snapshots.$index.version),+]
            }
        }

        impl<$($input: sealed::IntoDerived),+> Zip for ($($input,)+) {
            type Values = ($(Arc<$input::Value>,)+);
        }

        impl<$($input: sealed::IntoDerived),+> sealed::Sealed for ($($input,)+) {
            fn zip(self) -> Derived<<Self as Zip>::Values> {
                Derived::computed(
                    ($(self.$index.into_derived(),)+),
                    |snapshots: &($(Snapshot<$input::Value>,)+)| {
                        ($(Arc::clone(&snapshots.$index.value),)+)
                    },
                )
            }
        }
    };
}

tuples!(2; A0 V0 0, A1 V1 1);
tuples!(3; A0 V0 0, A1 V1 1, A2 V2 2);
tuples!(4; A0 V0 0, A1 V1 1, A2 V2 2, A3 V3 3);
tuples!(5; A0 V0 0, A1 V1 1, A2 V2 2, A3 V3 3, A4 V4 4);
tuples!(6; A0 V0 0, A1 V1 1, A2 V2 2, A3 V3 3, A4 V4 4, A5 V5 5);
tuples!(7; A0 V0 0, A1 V1 1, A2 V2 2, A3 V3 3, A4 V4 4, A5 V5 5, A6 V6 6);
tuples!(8; A0 V0 0, A1 V1 1, A2 V2 2, A3 V3 3, A4 V4 4, A5 V5 5, A6 V6 6, A7 V7 7);

/// A value computed by `f` from `inputs`, cached until they change.
struct Computed<I: Inputs, T, F> {
    inputs: I,
    f: F,
    cache: Lock<Cache<I::Versions, T>>,
}

// The value computed from inputs at some versions (`K`).
//
// Its users read their inputs while holding the lock on it: whoever locks it next reads the
// same or newer input versions, so it never goes back to older ones.
struct Cache<K, T> {
    // The input versions `version` stands for.
    inputs: Option<K>,
    version: Version,
    // Computed lazily, from the inputs at `inputs`.
    value: Option<Arc<T>>,
    // The last check of the inputs.
    checked: Option<Check>,
}

// A check of the inputs of a derived value.
#[derive(Clone, Copy)]
struct Check {
    read: Read,
    sources: Sources,
}

impl<K: PartialEq, T> Cache<K, T> {
    fn new() -> Lock<Self> {
        Lock::new(
            Cache {
                inputs: None,
                version: Version::new(),
                value: None,
                checked: None,
            },
            "a `Derived` value was read while it was being computed: its function uses itself",
        )
    }

    // The sources reached by the last check of the inputs, if `read` can reuse that check: the
    // inputs are then known to be the same as when `read` started (see `Read`).
    //
    // In debug builds, never while the thread is changing a `Shared` value: reading a value
    // derived from it then reaches it, and panics every time rather than only when another
    // change made the derived value check its inputs again. Such reads then check each value
    // once per path to it, which is exponential in the depth of diamond-shaped graphs.
    fn reusable_check(&self, read: Read) -> Option<Sources> {
        if cfg!(debug_assertions) && CHANGES.try_with(Cell::get).unwrap_or(0) > 0 {
            return None;
        }
        let checked = self.checked?;
        let is_reusable = match checked.sources {
            Sources::Shared => read.is_covered_by(checked.read),
            Sources::External => read.id == checked.read.id,
        };
        is_reusable.then_some(checked.sources)
    }

    // Records a check of the inputs, made during `read`.
    fn set_checked(&mut self, read: Read, sources: Sources) {
        self.checked = Some(Check { read, sources });
    }

    // Moves to new input versions, forgetting the value computed for the previous ones.
    //
    // Returns that value, for the caller to drop once the cache is unlocked: its destructor may
    // read this derived value.
    fn follow(&mut self, inputs: K) -> Option<Arc<T>> {
        if self.inputs.as_ref() == Some(&inputs) {
            return None;
        }
        self.inputs = Some(inputs);
        self.version = Version::new();
        self.value.take()
    }

    // The value at the current version, computed by `compute` if needed.
    fn snapshot(&mut self, compute: impl FnOnce() -> T) -> Snapshot<T> {
        let value = self.value.get_or_insert_with(|| Arc::new(compute()));
        Snapshot {
            value: Arc::clone(value),
            version: self.version,
        }
    }
}

impl<T: PartialEq> Cache<Version, T> {
    // Moves to the version of `input`, taking its value unless it is equal to the current one:
    // the version then stays the same.
    //
    // Returns the value replaced, for the caller to drop once the cache is unlocked: its
    // destructor may read this value. The caller does the same with `input`.
    fn follow_value(&mut self, input: &Snapshot<T>) -> Option<Arc<T>> {
        if self.inputs == Some(input.version) {
            return None;
        }
        // Before changing anything: the comparison may panic.
        let is_equal = self.value.as_ref().is_some_and(|value| {
            Arc::ptr_eq(value, &input.value) || in_derived_function(|| **value == *input.value)
        });
        self.inputs = Some(input.version);
        if is_equal {
            return None;
        }
        self.version = Version::new();
        self.value.replace(Arc::clone(&input.value))
    }
}

/// A value following the derived value that `selected` holds.
struct Switch<T> {
    selected: Derived<Derived<T>>,
}

impl<T: Send + Sync + 'static> Switch<T> {
    // Reads the selected value during `read`, with `read_selected`.
    fn read<R>(&self, read: Read, read_selected: &impl Fn(&Derived<T>, Read) -> R) -> R {
        let mut read = read;
        let mut selected = self.selected.node.snapshot(read).value;
        if SwitchRead::count(self.selection(&selected)) > 0 {
            // This thread is already reading this switch with this selection: the read may have
            // seen selections from before and after a change made by another thread. A new read
            // sees them all after.
            read = Read::start();
            selected = self.selected.node.snapshot(read).value;
        }
        let _reading = SwitchRead::start(self.selection(&selected));
        read_selected(&selected, read)
    }

    fn selection(&self, selected: &Derived<T>) -> SwitchSelection {
        SwitchSelection {
            switch: self as *const Self as usize,
            selected: Arc::as_ptr(&selected.node) as *const () as usize,
        }
    }
}

impl<T: Send + Sync + 'static> Node<T> for Switch<T> {
    fn version(&self, read: Read) -> Version {
        self.read(read, &|selected, read| selected.node.version(read))
    }

    fn snapshot(&self, read: Read) -> Snapshot<T> {
        self.read(read, &|selected, read| selected.node.snapshot(read))
    }
}

// A switch, and the value it selected, by the addresses of their nodes. Both stay alive while
// the switch reads the selected value.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SwitchSelection {
    switch: usize,
    selected: usize,
}

thread_local! {
    // The switches that this thread is reading.
    static SWITCHES_READ: RefCell<Vec<SwitchSelection>> = const { RefCell::new(Vec::new()) };
}

// How many times a thread can be reading one switch with one selection. More is a cycle: each
// time, the switch selected the value that leads back to it, even in a new read.
const MAX_SWITCH_READS: usize = 16;

// A switch that this thread is reading, with its selection, until dropped.
//
// Unlike a lock, it never makes another thread wait: as switches select each other dynamically,
// two threads could lock them in both orders.
struct SwitchRead;

impl SwitchRead {
    fn start(selection: SwitchSelection) -> Self {
        assert!(
            Self::count(selection) < MAX_SWITCH_READS,
            "a switched value was read while it was being read: it selects itself"
        );
        // Fails only while the thread exits: nothing is checked then, and `drop` fails too.
        let _ = SWITCHES_READ.try_with(|read| read.borrow_mut().push(selection));
        SwitchRead
    }

    // How many times this thread is reading this switch with this selection.
    fn count(selection: SwitchSelection) -> usize {
        SWITCHES_READ
            .try_with(|read| {
                read.borrow()
                    .iter()
                    .filter(|other| **other == selection)
                    .count()
            })
            .unwrap_or(0)
    }
}

impl Drop for SwitchRead {
    fn drop(&mut self) {
        let _ = SWITCHES_READ.try_with(|read| read.borrow_mut().pop());
    }
}

/// A value following another, that keeps its version while the other one changes to equal
/// values.
struct Dedupe<T> {
    source: Derived<T>,
    cache: Lock<Cache<Version, T>>,
}

impl<T: PartialEq + Send + Sync> Node<T> for Dedupe<T> {
    fn version(&self, read: Read) -> Version {
        self.snapshot(read).version
    }

    fn snapshot(&self, read: Read) -> Snapshot<T> {
        // Declared before the cache, to be dropped after it is unlocked, even on panic.
        let _stale;
        let source;
        let mut cache = self.cache.lock();
        if let Some(sources) = cache.reusable_check(read) {
            report_sources(sources);
        } else {
            source = track_sources(|| self.source.node.snapshot(read));
            _stale = cache.follow_value(&source.inputs);
            cache.set_checked(read, source.sources);
        }
        cache.snapshot(|| unreachable!("a checked value is known"))
    }
}

impl<I, T, F> Node<T> for Computed<I, T, F>
where
    I: Inputs,
    T: Send + Sync,
    F: Fn(&I::Snapshots) -> T + Send + Sync,
{
    fn version(&self, read: Read) -> Version {
        // Declared before the cache, to be dropped after it is unlocked, even on panic.
        let _stale;
        // Locks are always taken from derived values to their inputs: no deadlock.
        let mut cache = self.cache.lock();
        if let Some(sources) = cache.reusable_check(read) {
            report_sources(sources);
        } else {
            let versions = track_sources(|| self.inputs.versions(read));
            _stale = cache.follow(versions.inputs);
            cache.set_checked(read, versions.sources);
        }
        cache.version
    }

    fn snapshot(&self, read: Read) -> Snapshot<T> {
        let _stale;
        let mut cache = self.cache.lock();
        if let Some(sources) = cache.reusable_check(read)
            && let Some(value) = &cache.value
        {
            report_sources(sources);
            return Snapshot {
                value: Arc::clone(value),
                version: cache.version,
            };
        }
        let Tracked { inputs, sources } = track_sources(|| self.inputs.snapshots(read));
        _stale = cache.follow(I::versions_of(&inputs));
        cache.set_checked(read, sources);
        cache.snapshot(|| in_derived_function(|| (self.f)(&inputs)))
    }
}

/// A read-only value that views can follow: computed from other values, or a read-only handle
/// on a [`Shared`] one.
///
/// Cloning it gives another handle to the same value, sharing the computed result.
pub struct Derived<T> {
    node: Arc<dyn Node<T>>,
}

impl<T> Clone for Derived<T> {
    fn clone(&self) -> Self {
        Derived {
            node: Arc::clone(&self.node),
        }
    }
}

impl<T: Send + Sync + 'static> Derived<T> {
    /// Returns the current value, computing it if needed.
    pub fn get(&self) -> Arc<T> {
        self.snapshot().value
    }

    /// Returns the current value with its version, computing it if needed.
    pub fn snapshot(&self) -> Snapshot<T> {
        // The value may be known already, without reading any `Shared` value.
        check_outside_derived_function();
        self.node.snapshot(Read::start())
    }

    /// Returns the current version.
    ///
    /// This only reads the versions of its sources, and runs no function, except the one of the
    /// value that a [`dedupe`](Self::dedupe) follows, and the one selecting the value that a
    /// [`switch`](Self::switch) follows: their versions depend on those values.
    pub fn version(&self) -> Version {
        check_outside_derived_function();
        self.node.version(Read::start())
    }

    /// Returns a value computed from this one by `f`.
    ///
    /// `f` runs when the result is read, and only if this value changed since the last time.
    /// Each run gives a new version, even if its result is equal to the previous one (see
    /// [`dedupe`](Self::dedupe)).
    ///
    /// `f` must only use its argument: the result doesn't follow other values that it would
    /// read, and keeps showing what it computed from them. Using a `Shared` value in `f`,
    /// directly or through a derived one, panics in debug builds: use [`map2`](Self::map2) or
    /// [`zip`](Self::zip) to follow several values, or [`switch`](Self::switch) to follow a value
    /// selected by this one.
    pub fn map<U, F>(&self, f: F) -> Derived<U>
    where
        U: Send + Sync + 'static,
        F: Fn(&T) -> U + Send + Sync + 'static,
    {
        Derived::computed(self.clone(), move |source: &Snapshot<T>| f(&source.value))
    }

    /// Returns a value computed by `f` from this one and `other`.
    ///
    /// `f` runs when the result is read, and only if either value changed since the last time.
    /// Like for [`map`](Self::map), it must only use its arguments. To combine more values, use
    /// [`zip`](Self::zip), or keep the values that change together in a single [`Shared`].
    ///
    /// The two values are read one after the other: if a value reached through both paths
    /// changes in between, `f` sees its old version on one side and its new one on the other.
    /// The change itself triggers another refresh, which shows a consistent result.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::utils::shared::Shared;
    ///
    /// let password = Shared::new(String::from("hunter2"));
    /// let confirmation = Shared::new(String::new());
    /// let status = password.map2(
    ///     &confirmation,
    ///     |a, b| if a == b { "match" } else { "no match" },
    /// );
    ///
    /// assert_eq!(*status.get(), "no match");
    /// confirmation.set(String::from("hunter2"));
    /// assert_eq!(*status.get(), "match");
    /// ```
    pub fn map2<U, V, F>(&self, other: impl Into<Derived<U>>, f: F) -> Derived<V>
    where
        U: Send + Sync + 'static,
        V: Send + Sync + 'static,
        F: Fn(&T, &U) -> V + Send + Sync + 'static,
    {
        Derived::computed(
            (self.clone(), other.into()),
            move |(first, second): &(Snapshot<T>, Snapshot<U>)| f(&first.value, &second.value),
        )
    }

    /// Returns a value following this one, that keeps its version when this one changes to an
    /// equal value.
    ///
    /// When this value is computed again with an equal result, or comes from a [`Shared`] value
    /// set to an equal value, the values derived from the result don't compute again, and views
    /// showing it don't lay out again. The screen still refreshes, since the `Shared` value
    /// changed.
    ///
    /// To know whether it changed, reading the version of the result computes this value.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::utils::shared::Shared;
    ///
    /// let items = Shared::new(vec!["a", "b"]);
    /// let count = items.map(Vec::len).dedupe();
    /// let label = count.map(|n| format!("{n} items"));
    ///
    /// let before = label.version();
    /// items.set(vec!["c", "d"]);
    /// // Still 2 items: `label` doesn't compute again.
    /// assert_eq!(label.version(), before);
    /// ```
    pub fn dedupe(&self) -> Derived<T>
    where
        T: PartialEq,
    {
        Derived {
            node: Arc::new(Dedupe {
                source: self.clone(),
                cache: Cache::new(),
            }),
        }
    }

    /// Returns a value following the one that `f` selects from this one.
    ///
    /// For example, a panel showing the details of the item selected in a list follows the
    /// value of that item: `selection.switch(|&i| items[i].clone())`. When this value changes,
    /// `f` selects a value again, and the result follows it instead of the previous one. `f` runs
    /// when the result is read after this value changed.
    ///
    /// The result is the selected value as it is, with its versions. Like for
    /// [`map`](Self::map), `f` must only use its argument: it selects a value without reading
    /// it.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::utils::shared::Shared;
    ///
    /// let notes = [
    ///     Shared::new(String::from("Buy milk")),
    ///     Shared::new(String::from("Call Bob")),
    /// ];
    /// let selection = Shared::new(0);
    /// let detail = selection.switch({
    ///     let notes = notes.clone();
    ///     move |&i| notes[i].clone()
    /// });
    /// assert_eq!(*detail.get(), "Buy milk");
    ///
    /// selection.set(1);
    /// notes[1].set(String::from("Call Alice"));
    /// assert_eq!(*detail.get(), "Call Alice");
    /// ```
    ///
    /// # Panics
    ///
    /// Reading the result panics if the selected value leads back to it, by selecting it or a
    /// value derived from it: the read would never end. Through a computed value, such as a
    /// [`map`](Self::map) of the result, the panic is the one of that value reading itself.
    pub fn switch<U, D, F>(&self, f: F) -> Derived<U>
    where
        U: Send + Sync + 'static,
        D: Into<Derived<U>>,
        F: Fn(&T) -> D + Send + Sync + 'static,
    {
        Derived {
            node: Arc::new(Switch {
                selected: self.map(move |value| f(value).into()),
            }),
        }
    }

    /// Returns a value following `source`.
    ///
    /// See [`Source`] for what a source must do.
    pub fn from_source<S>(source: S) -> Self
    where
        S: Source<T> + 'static,
    {
        Derived {
            node: Arc::new(External(source)),
        }
    }

    /// Returns a value made of several others, to compute a value from all of them with
    /// [`map`](Self::map).
    ///
    /// `sources` is a tuple of 2 to 8 [`Shared`] or [`Derived`] values, or references to them.
    /// The result is a tuple of their values, as [`Arc`]s, and changes when any of them does.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::utils::shared::{Derived, Shared};
    ///
    /// let cpu = Shared::new(12);
    /// let memory = Shared::new(2048);
    /// let alerts = Shared::new(vec!["disk almost full"]);
    /// let status = Derived::zip((&cpu, &memory, &alerts))
    ///     .map(|(cpu, mem, alerts)| format!("{cpu}%, {mem} MiB, {} alerts", alerts.len()));
    ///
    /// cpu.set(50);
    /// assert_eq!(*status.get(), "50%, 2048 MiB, 1 alerts");
    /// ```
    pub fn zip<Z>(sources: Z) -> Self
    where
        Z: Zip<Values = T>,
    {
        sealed::Sealed::zip(sources)
    }

    // A value computed by `f` from `inputs`.
    fn computed<I, F>(inputs: I, f: F) -> Self
    where
        I: Inputs + 'static,
        F: Fn(&I::Snapshots) -> T + Send + Sync + 'static,
    {
        Derived {
            node: Arc::new(Computed {
                inputs,
                f,
                cache: Cache::new(),
            }),
        }
    }
}

impl<T: Send + Sync + 'static> Derived<Vec<Arc<T>>> {
    /// Returns a value made of all the values of `sources`, to compute a value from all of them
    /// with [`map`](Self::map).
    ///
    /// The result is a list of their values, as [`Arc`]s, in the same order, and changes when any
    /// of them does. For a few values of different types, see [`zip`](Self::zip).
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::utils::shared::{Derived, Shared};
    ///
    /// let fields = vec![
    ///     Shared::new(String::from("Ferris")),
    ///     Shared::new(String::new()),
    /// ];
    /// let complete = Derived::zip_all(fields.iter().map(Derived::from).collect())
    ///     .map(|fields| fields.iter().all(|field| !field.is_empty()));
    ///
    /// assert!(!*complete.get());
    /// fields[1].set(String::from("ferris@example.com"));
    /// assert!(*complete.get());
    /// ```
    pub fn zip_all(sources: Vec<Derived<T>>) -> Self {
        Derived::computed(sources, |snapshots: &Vec<Snapshot<T>>| {
            snapshots
                .iter()
                .map(|snapshot| Arc::clone(&snapshot.value))
                .collect()
        })
    }
}

impl<T: Send + Sync + 'static> From<Shared<T>> for Derived<T> {
    fn from(shared: Shared<T>) -> Self {
        Derived {
            node: Arc::new(shared),
        }
    }
}

impl<T: Send + Sync + 'static> From<&Shared<T>> for Derived<T> {
    fn from(shared: &Shared<T>) -> Self {
        Derived::from(shared.clone())
    }
}

impl<T> From<&Derived<T>> for Derived<T> {
    fn from(derived: &Derived<T>) -> Self {
        derived.clone()
    }
}

impl<T> fmt::Debug for Derived<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Reading it could compute it, or wait for a lock.
        f.debug_struct("Derived").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::mpsc;

    // Counts calls to a function.
    #[derive(Clone, Default)]
    struct Calls(Arc<AtomicUsize>);

    impl Calls {
        fn count(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn get(&self) -> usize {
            self.0.load(Ordering::SeqCst)
        }
    }

    // A notifier, and the count of its calls.
    struct Counted {
        notifier: Arc<Notifier>,
        calls: Calls,
    }

    fn counted_notifier() -> Counted {
        let calls = Calls::default();
        let notifier = Notifier::new({
            let calls = calls.clone();
            move || calls.count()
        });
        Counted { notifier, calls }
    }

    #[test]
    fn set_and_update_change_the_value_and_its_version() {
        let shared = Shared::new(String::from("a"));
        let first = shared.snapshot();
        assert_eq!(*first.value, "a");
        assert_eq!(shared.version(), first.version);

        shared.set(String::from("b"));
        assert_eq!(*shared.get(), "b");
        assert_ne!(shared.version(), first.version);

        let second = shared.version();
        let length = shared.update(|s| {
            s.push('c');
            s.len()
        });
        assert_eq!(length, 2);
        assert_eq!(*shared.get(), "bc");
        assert_ne!(shared.version(), second);

        // What was read before doesn't change.
        assert_eq!(*first.value, "a");
    }

    #[test]
    fn clones_share_the_value() {
        let shared = Shared::new(1);
        let other = shared.clone();
        other.set(2);
        assert_eq!(*shared.get(), 2);
        assert_eq!(shared.version(), other.version());
    }

    #[test]
    fn map_is_lazy_and_follows_the_source() {
        let calls = Calls::default();
        let source = Shared::new(2);
        let doubled = source.map({
            let calls = calls.clone();
            move |x| {
                calls.count();
                x * 2
            }
        });
        assert_eq!(calls.get(), 0);

        assert_eq!(*doubled.get(), 4);
        assert_eq!(*doubled.get(), 4);
        assert_eq!(calls.get(), 1);

        // Changing the source doesn't compute anything, and neither does asking for the version.
        let before = doubled.version();
        source.set(5);
        assert_ne!(doubled.version(), before);
        assert_eq!(calls.get(), 1);

        assert_eq!(*doubled.get(), 10);
        assert_eq!(calls.get(), 2);
        assert_eq!(doubled.snapshot().version, doubled.version());
    }

    #[test]
    fn map2_follows_both_sources_lazily() {
        let calls = Calls::default();
        let price = Shared::new(3);
        let quantity = Shared::new(2);
        let discount = quantity.map(|q| if *q >= 10 { 5 } else { 0 });
        let subtotal = price.map2(&quantity, |p, q| p * q);
        let total = subtotal.map2(&discount, {
            let calls = calls.clone();
            move |s, d| {
                calls.count();
                s - d
            }
        });
        assert_eq!(calls.get(), 0);
        assert_eq!(*total.get(), 6);

        price.set(4);
        assert_eq!(*total.get(), 8);
        quantity.set(10);
        assert_eq!(*total.get(), 35);
        assert_eq!(*total.get(), 35);
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn values_derived_from_one_source_have_their_own_versions() {
        let source = Shared::new(1);
        let same = source.map(|x| *x);
        let other = source.map(|x| x + 1);
        assert_ne!(same.version(), source.version());
        assert_ne!(same.version(), other.version());
    }

    #[test]
    fn dropping_a_derived_value_frees_it() {
        let source = Shared::new(1);
        let token = Arc::new(());
        let derived = {
            let token = Arc::clone(&token);
            source.map(move |x| {
                let _ = &token;
                *x
            })
        };
        assert_eq!(*derived.get(), 1);
        assert_eq!(Arc::strong_count(&token), 2);

        drop(derived);
        // The source doesn't keep it.
        assert_eq!(Arc::strong_count(&token), 1);
    }

    #[test]
    fn a_change_from_another_thread_calls_the_notifier() {
        let Counted { notifier, calls } = counted_notifier();
        let source = Shared::new(1);
        let derived = source.map(|x| x * 10);

        // Not read in the scope: no call.
        source.set(2);
        assert_eq!(calls.get(), 0);

        // Reading a derived value subscribes to its source.
        notifier.scope(|| derived.get());
        let writer = source.clone();
        std::thread::spawn(move || writer.set(3)).join().unwrap();
        assert_eq!(calls.get(), 1);
        assert_eq!(*derived.get(), 30);
    }

    #[test]
    fn a_subscription_lasts_until_the_next_change() {
        let Counted { notifier, calls } = counted_notifier();
        let shared = Shared::new(0);

        // However often it was read, one call for the next change.
        for _ in 0..3 {
            notifier.scope(|| shared.get());
        }
        shared.set(1);
        assert_eq!(calls.get(), 1);

        // Not read since: the value doesn't call it anymore.
        shared.update(|v| *v += 1);
        assert_eq!(calls.get(), 1);

        notifier.scope(|| shared.version());
        shared.set(4);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn a_change_in_the_scope_calls_its_notifier() {
        // A view laid out earlier may have shown the old value: it needs another refresh.
        let Counted { notifier, calls } = counted_notifier();
        let shared = Shared::new(1);
        notifier.scope(|| {
            shared.get();
            shared.set(2);
        });
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn concurrent_updates_are_not_lost() {
        let shared = Shared::new(0_usize);
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let shared = shared.clone();
                std::thread::spawn(move || {
                    for _ in 0..1000 {
                        shared.update(|x| *x += 1);
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(*shared.get(), 4000);
    }

    #[test]
    #[should_panic(expected = "used while it was being changed")]
    fn update_using_a_value_derived_from_itself_panics() {
        let shared = Shared::new(1);
        let doubled = shared.map(|v| v * 2);
        shared.update(|v| *v = *doubled.get());
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "used in the function of a derived value")]
    fn a_derived_function_reading_another_value_panics() {
        // The result would only follow `celsius`, and keep the unit it was computed with.
        let celsius = Shared::new(20);
        let unit = Shared::new("°C");
        let label = celsius.map(move |c| format!("{c}{}", unit.get()));
        label.get();
    }

    #[test]
    // In debug builds, reading any value from a derived function panics first.
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "used in the function of a derived value")
    )]
    #[cfg_attr(
        not(debug_assertions),
        should_panic(expected = "read while it was being computed")
    )]
    fn a_derived_value_reading_itself_panics() {
        let shared = Shared::new(1);
        let slot: Arc<Mutex<Option<Derived<i32>>>> = Arc::default();
        let derived = shared.map({
            let slot = Arc::clone(&slot);
            move |v| v + slot.lock().as_ref().map_or(0, |d| *d.get())
        });
        *slot.lock() = Some(derived.clone());
        derived.get();
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "used while it was being changed")]
    fn update_using_a_known_value_derived_from_itself_panics() {
        let _writes = OwnWrites::install();
        let shared = Shared::new(1);
        let doubled = shared.map(|v| v * 2);
        // Known already: reading it again needs no `Shared` value.
        doubled.get();
        shared.update(|v| *v = *doubled.get());
    }

    #[test]
    fn quiet_changes_show_at_the_next_read() {
        let _writes = OwnWrites::install();
        let shared = Shared::new(1);
        let doubled = shared.map(|v| v * 2);
        doubled.get();

        shared.update_quietly(|v| *v = 2);
        assert_eq!(*doubled.get(), 4);
        shared.replace_quietly(Arc::new(3));
        assert_eq!(*doubled.get(), 6);
        shared.edit_quietly(|v| {
            *v = Arc::new(4);
            Edit::Changed
        });
        assert_eq!(*doubled.get(), 8);
    }

    #[test]
    fn a_panicking_quiet_update_still_counts_as_a_change() {
        let _writes = OwnWrites::install();
        let shared = Shared::new(1);
        let doubled = shared.map(|v| v * 2);
        doubled.get();

        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            shared.update_quietly(|v| {
                *v = 10;
                panic!("after changing the value");
            })
        }));
        assert!(panicked.is_err());
        assert_eq!(*doubled.get(), 20);
    }

    #[test]
    fn update_can_use_other_values() {
        let price = Shared::new(10);
        let total = price.map(|price| price * 3);
        total.get();
        let budget = Shared::new(0);
        budget.update(|budget| *budget = *total.get());
        assert_eq!(*budget.get(), 30);
    }

    #[test]
    fn debug_works_inside_update() {
        let shared = Shared::new(vec![1]);
        let inside = shared.update(|v| {
            v.push(2);
            format!("{shared:?}")
        });
        assert_eq!(inside, "Shared { .. }");
        assert!(format!("{shared:?}").contains("[1, 2]"));
    }

    #[test]
    fn a_panicking_update_still_counts_as_a_change() {
        let Counted { notifier, calls } = counted_notifier();
        let shared = Shared::new(1);
        let doubled = shared.map(|v| v * 2);
        notifier.scope(|| doubled.get());

        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            shared.update(|v| {
                *v = 10;
                panic!("after changing the value");
            })
        }));
        assert!(panicked.is_err());
        assert_eq!(*doubled.get(), 20);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn reading_drops_the_subscriptions_of_dropped_notifiers() {
        let shared = Shared::new(0);
        for _ in 0..10 {
            let Counted { notifier, .. } = counted_notifier();
            notifier.scope(|| shared.get());
        }
        assert_eq!(shared.root.lock().subscribers.len(), 1);
    }

    #[test]
    fn values_can_be_read_while_the_thread_exits() {
        // Destroyed when the thread exits, possibly after the current scope.
        struct ReadOnDrop(Shared<i32>);

        impl Drop for ReadOnDrop {
            fn drop(&mut self) {
                self.0.get();
            }
        }

        thread_local! {
            static READER: RefCell<Option<ReadOnDrop>> = const { RefCell::new(None) };
        }

        let shared = Shared::new(1);
        std::thread::spawn(move || {
            // Registered before the current scope, so destroyed after it.
            READER.with_borrow_mut(|reader| *reader = Some(ReadOnDrop(shared.clone())));
            shared.get();
        })
        .join()
        .unwrap();
    }

    // Holds the derived value that computes a `T`, once it exists.
    type Slot<T> = Arc<Mutex<Option<Derived<T>>>>;

    // Reads the derived value that computed it, when dropped.
    struct ReadOnDrop(Slot<ReadOnDrop>);

    impl Drop for ReadOnDrop {
        fn drop(&mut self) {
            if let Some(derived) = self.0.lock().as_ref() {
                derived.version();
            }
        }
    }

    #[test]
    fn an_outdated_result_can_read_its_derived_value_when_dropped() {
        let slot: Slot<ReadOnDrop> = Arc::default();
        let source = Shared::new(0);
        let derived = source.map({
            let slot = Arc::clone(&slot);
            move |_| ReadOnDrop(Arc::clone(&slot))
        });
        *slot.lock() = Some(derived.clone());
        derived.get();

        source.set(1);
        derived.version();
        slot.lock().take();
    }

    #[test]
    fn a_panicking_function_drops_the_outdated_result_once_unlocked() {
        let slot: Slot<ReadOnDrop> = Arc::default();
        let source = Shared::new(0);
        let derived = source.map({
            let slot = Arc::clone(&slot);
            move |v| {
                assert!(*v == 0, "computing a new value");
                ReadOnDrop(Arc::clone(&slot))
            }
        });
        *slot.lock() = Some(derived.clone());
        derived.get();

        source.set(1);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| derived.get()));
        assert!(panicked.is_err());
        slot.lock().take();
    }

    // Gives the current thread a counter of changes of its own, until dropped. Changes made by
    // tests running in parallel then don't make derived values check their inputs again, which
    // would hide a bug in how they skip that check.
    //
    // Reads and changes must all count on the same counter: the other threads of the test use
    // `count_on` with its `counter`.
    struct OwnWrites {
        counter: &'static AtomicU64,
        previous: &'static AtomicU64,
    }

    impl OwnWrites {
        fn install() -> Self {
            Self::count_on(Box::leak(Box::new(AtomicU64::new(0))))
        }

        // Makes the current thread count on `counter`, until dropped.
        fn count_on(counter: &'static AtomicU64) -> Self {
            OwnWrites {
                counter,
                previous: TEST_WRITES.replace(counter),
            }
        }
    }

    impl Drop for OwnWrites {
        fn drop(&mut self) {
            TEST_WRITES.set(self.previous);
        }
    }

    // A `Shared` value, counting the reads of its version or value.
    struct CountedReads {
        shared: Shared<u64>,
        reads: Calls,
    }

    impl Source<u64> for CountedReads {
        fn version(&self) -> Version {
            self.reads.count();
            self.shared.version()
        }

        fn snapshot(&self) -> Snapshot<u64> {
            self.reads.count();
            self.shared.snapshot()
        }
    }

    #[test]
    fn reading_a_diamond_reads_its_source_once_per_read() {
        let reads = Calls::default();
        let source = Shared::new(1);
        let counted = Derived::from_source(CountedReads {
            shared: source.clone(),
            reads: reads.clone(),
        });
        // Each level reaches the previous one through two paths: following every path would
        // read the source 2^20 times.
        let mut value = counted.map(|v| *v);
        for _ in 0..20 {
            let doubled = value.map(|v| v * 2);
            value = value.map2(&doubled, |a, b| (a + b) % 1_000_003);
        }

        value.get();
        assert_eq!(reads.get(), 1);

        source.set(2);
        assert_eq!(*value.get(), 3_u64.pow(20) * 2 % 1_000_003);
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn a_value_read_before_a_scope_still_subscribes_it() {
        // For example, read once before the event loop starts.
        let _writes = OwnWrites::install();
        let Counted { notifier, calls } = counted_notifier();
        let source = Shared::new(1);
        let derived = source.map(|v| v + 1);
        derived.get();
        notifier.scope(|| derived.get());
        source.set(2);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn two_screens_reading_a_value_both_follow_it() {
        let _writes = OwnWrites::install();
        let first = counted_notifier();
        let second = counted_notifier();
        let source = Shared::new(1);
        let derived = source.map(|v| v + 1);
        first.notifier.scope(|| derived.get());
        second.notifier.scope(|| derived.get());
        source.set(2);
        assert_eq!(first.calls.get(), 1);
        assert_eq!(second.calls.get(), 1);
    }

    // Changes `target` to 2 when read, as another thread could while a derived value reads its
    // inputs.
    struct ChangesWhenRead {
        target: Shared<i32>,
        version: Version,
    }

    impl Source<()> for ChangesWhenRead {
        fn version(&self) -> Version {
            self.target.set_if_changed(2);
            self.version
        }

        fn snapshot(&self) -> Snapshot<()> {
            self.target.set_if_changed(2);
            Snapshot::new(Arc::new(()), self.version)
        }
    }

    #[test]
    fn a_change_made_during_a_read_shows_at_the_next_read() {
        let _writes = OwnWrites::install();
        let first = Shared::new(1);
        let second = Derived::from_source(ChangesWhenRead {
            target: first.clone(),
            version: Version::new(),
        });
        // Reads `first`, then `second`, which changes `first`.
        let sum = first.map2(&second, |first, ()| *first);
        assert_eq!(*sum.get(), 1);
        assert_eq!(*sum.get(), 2);
    }

    // A counter that changes without any `Shared` value changing, which `Source` allows,
    // although screens don't refresh then.
    struct Counter {
        count: Arc<AtomicU64>,
        last: Mutex<Snapshot<u64>>,
    }

    impl Source<u64> for Counter {
        fn version(&self) -> Version {
            self.snapshot().version()
        }

        fn snapshot(&self) -> Snapshot<u64> {
            let count = self.count.load(Ordering::SeqCst);
            let mut last = self.last.lock();
            if **last.value() != count {
                *last = Snapshot::new(Arc::new(count), Version::new());
            }
            last.clone()
        }
    }

    // A value following `count` through a `Counter`.
    fn counted(count: &Arc<AtomicU64>) -> Derived<u64> {
        Derived::from_source(Counter {
            count: Arc::clone(count),
            last: Mutex::new(Snapshot::new(
                Arc::new(count.load(Ordering::SeqCst)),
                Version::new(),
            )),
        })
    }

    #[test]
    fn a_value_derived_from_a_source_follows_it() {
        let _writes = OwnWrites::install();
        let count = Arc::new(AtomicU64::new(1));
        // Two levels: each must know that it derives from the source.
        let label = counted(&count)
            .map(|count| count * 10)
            .map(|count| format!("{count} items"));
        assert_eq!(*label.get(), "10 items");
        count.store(2, Ordering::SeqCst);
        assert_eq!(*label.get(), "20 items");
    }

    #[test]
    fn values_reaching_a_source_through_two_paths_follow_it() {
        let _writes = OwnWrites::install();
        let count = Arc::new(AtomicU64::new(1));
        let items = counted(&count).map(|count| *count);
        // Each reads `items` second during some read: it must still know that it derives from
        // the source.
        let left = items.map(|count| count * 10);
        let right = items.map(|count| count * 100);
        let both = left.map2(&right, |left, right| (*left, *right));
        assert_eq!(*both.get(), (10, 100));

        count.store(2, Ordering::SeqCst);
        assert_eq!(*both.get(), (20, 200));
        assert_eq!(*right.get(), 200);

        // Their versions alone, as views read them first.
        both.version();
        let before = right.version();
        count.store(3, Ordering::SeqCst);
        assert_ne!(right.version(), before);
    }

    #[test]
    fn diamonds_above_a_source_follow_it() {
        let _writes = OwnWrites::install();
        let count = Arc::new(AtomicU64::new(1));
        let mut value = counted(&count).map(|count| *count);
        for _ in 0..3 {
            let doubled = value.map(|v| v * 2);
            value = value.map2(&doubled, |a, b| a + b);
        }
        assert_eq!(*value.get(), 27);

        count.store(2, Ordering::SeqCst);
        assert_eq!(*value.get(), 54);
    }

    #[test]
    fn deduped_values_reaching_a_source_through_two_paths_follow_it() {
        let _writes = OwnWrites::install();
        let count = Arc::new(AtomicU64::new(1));
        let items = counted(&count).map(|count| *count);
        let deduped = items.dedupe();
        let both = deduped
            .map(|count| *count)
            .map2(deduped.map(|count| *count), |a, b| (*a, *b));
        assert_eq!(*both.get(), (1, 1));

        count.store(2, Ordering::SeqCst);
        // Its version first, as views read it.
        both.version();
        assert_eq!(*both.get(), (2, 2));
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "used in the function of a derived value")]
    fn a_derived_function_reading_a_known_derived_value_panics() {
        let _writes = OwnWrites::install();
        let celsius = Shared::new(20);
        let unit = Shared::new("°C").map(|unit| *unit);
        // Known already: reading it again reads no `Shared` value.
        unit.get();
        let label = celsius.map(move |c| format!("{c}{}", unit.get()));
        label.get();
    }

    #[test]
    fn a_deduped_value_keeps_its_version_on_an_equal_result() {
        let calls = Calls::default();
        let items = Shared::new(vec![1, 2, 3]);
        let count = items.map(Vec::len).dedupe();
        let text = count.map({
            let calls = calls.clone();
            move |n| {
                calls.count();
                format!("{n} items")
            }
        });
        let before = text.snapshot();

        items.set(vec![4, 5, 6]);
        assert_eq!(text.version(), before.version());
        assert_eq!(*text.get(), "3 items");
        assert_eq!(calls.get(), 1);

        items.update(|items| items.push(7));
        assert_eq!(*text.get(), "4 items");
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn a_deduped_shared_value_keeps_its_version_when_set_to_an_equal_value() {
        let shared = Shared::new(String::from("idle"));
        let deduped = Derived::from(&shared).dedupe();
        let before = deduped.snapshot();

        shared.set(String::from("idle"));
        assert_eq!(deduped.version(), before.version());
        shared.set(String::from("busy"));
        assert_eq!(*deduped.get(), "busy");
    }

    // Equal to every other, and panics when compared while `panics` is set.
    #[derive(Debug)]
    struct PanicsOnEq {
        value: u32,
        panics: Arc<AtomicBool>,
    }

    impl PartialEq for PanicsOnEq {
        fn eq(&self, other: &Self) -> bool {
            assert!(!self.panics.swap(false, Ordering::SeqCst), "comparing");
            self.value == other.value
        }
    }

    #[test]
    fn a_deduped_value_follows_its_source_after_a_comparison_panics() {
        let _writes = OwnWrites::install();
        let panics = Arc::new(AtomicBool::new(false));
        let source = Shared::new(1);
        let deduped = source
            .map({
                let panics = Arc::clone(&panics);
                move |&value| PanicsOnEq {
                    value,
                    panics: Arc::clone(&panics),
                }
            })
            .dedupe();
        deduped.get();
        source.set(2);
        panics.store(true, Ordering::SeqCst);
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| deduped.get()));
        assert!(read.is_err());
        assert_eq!(deduped.get().value, 2);
    }

    // Reads, once, the deduped value in `slot` when dropped.
    struct ReadsOnceOnDrop(Slot<ReadsOnceOnDrop>);

    impl PartialEq for ReadsOnceOnDrop {
        fn eq(&self, _other: &Self) -> bool {
            true
        }
    }

    impl Drop for ReadsOnceOnDrop {
        fn drop(&mut self) {
            let derived = self.0.lock().take();
            if let Some(derived) = derived {
                derived.version();
            }
        }
    }

    // A new `ReadsOnceOnDrop` at each read, with the version of `shared`.
    struct NewAtEachRead {
        shared: Shared<()>,
        slot: Slot<ReadsOnceOnDrop>,
    }

    impl Source<ReadsOnceOnDrop> for NewAtEachRead {
        fn version(&self) -> Version {
            self.shared.version()
        }

        fn snapshot(&self) -> Snapshot<ReadsOnceOnDrop> {
            let version = self.shared.version();
            Snapshot::new(Arc::new(ReadsOnceOnDrop(Arc::clone(&self.slot))), version)
        }
    }

    #[test]
    fn an_equal_value_can_read_its_deduped_value_when_dropped() {
        let slot: Slot<ReadsOnceOnDrop> = Arc::default();
        let shared = Shared::new(());
        let deduped = Derived::from_source(NewAtEachRead {
            shared: shared.clone(),
            slot: Arc::clone(&slot),
        })
        .dedupe();
        deduped.get();
        *slot.lock() = Some(deduped.clone());

        shared.set(());
        deduped.get();
        assert!(slot.lock().is_none(), "the equal value was dropped");
    }

    #[test]
    fn zip_follows_values_of_each_kind() {
        let name = Shared::new("disk");
        let used = Shared::new(10);
        let total = Shared::new(100).map(|total| *total);
        let status = Derived::zip((&name, used.clone(), &total))
            .map(|(name, used, total)| format!("{name}: {used}/{total}"));
        assert_eq!(*status.get(), "disk: 10/100");

        name.set("ssd");
        used.set(20);
        assert_eq!(*status.get(), "ssd: 20/100");
    }

    #[test]
    fn zip_all_follows_each_value() {
        let sizes: Vec<_> = (1..=3).map(Shared::new).collect();
        let total = Derived::zip_all(sizes.iter().map(Derived::from).collect())
            .map(|sizes| sizes.iter().map(|size| **size).sum::<i32>());
        assert_eq!(*total.get(), 6);

        sizes[2].set(10);
        assert_eq!(*total.get(), 13);
    }

    #[test]
    fn zip_all_of_no_values_is_an_empty_list() {
        let none = Derived::<Vec<Arc<i32>>>::zip_all(Vec::new());
        let before = none.snapshot();
        assert!(before.value().is_empty());
        Shared::new(1).set(2);
        assert_eq!(none.version(), before.version());
    }

    #[test]
    fn a_switched_value_follows_the_selected_value_only() {
        let Counted { notifier, calls } = counted_notifier();
        let temperatures = [Shared::new(20), Shared::new(15)];
        let selection = Shared::new(0);
        let shown = selection.switch({
            let temperatures = temperatures.clone();
            move |&i| temperatures[i].clone()
        });
        assert_eq!(*shown.get(), 20);

        selection.set(1);
        assert_eq!(*shown.get(), 15);
        let before = shown.version();
        temperatures[0].set(25);
        assert_eq!(shown.version(), before);

        // Reading it subscribes to the selected value.
        notifier.scope(|| shown.get());
        temperatures[1].set(16);
        assert_eq!(calls.get(), 1);
        assert_ne!(shown.version(), before);
        assert_eq!(*shown.get(), 16);
    }

    #[test]
    #[should_panic(expected = "it selects itself")]
    fn a_switched_value_selecting_itself_panics() {
        let _writes = OwnWrites::install();
        let fallback = Derived::from(Shared::new(0));
        let selected: Shared<Option<Derived<i32>>> = Shared::new(None);
        let shown =
            selected.switch(move |selected| selected.clone().unwrap_or_else(|| fallback.clone()));
        shown.get();
        selected.set(Some(shown.clone()));
        shown.get();
    }

    // How long a test waits for another thread, which may have panicked.
    const THREAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

    // The steps of a test that several threads go through in turn.
    struct Steps<S> {
        current: Mutex<S>,
        changed: parking_lot::Condvar,
    }

    impl<S: Copy + PartialEq + std::fmt::Debug> Steps<S> {
        fn new(first: S) -> Arc<Self> {
            Arc::new(Steps {
                current: Mutex::new(first),
                changed: parking_lot::Condvar::new(),
            })
        }

        // Waits for another thread to move to `step`, and panics if it doesn't in time.
        fn wait_for(&self, step: S) {
            let mut current = self.current.lock();
            while *current != step {
                let wait = self.changed.wait_for(&mut current, THREAD_TIMEOUT);
                assert!(!wait.timed_out(), "the test never moved to {step:?}");
            }
        }

        fn move_to(&self, step: S) {
            *self.current.lock() = step;
            self.changed.notify_all();
        }
    }

    // A value that selects the value in `selection`, or `fallback` if there is none.
    fn select_or(
        selection: &Shared<Option<Derived<i32>>>,
        fallback: &Derived<i32>,
    ) -> Derived<i32> {
        let fallback = fallback.clone();
        selection.switch(move |selected| selected.clone().unwrap_or_else(|| fallback.clone()))
    }

    #[test]
    fn threads_reading_switches_that_change_selections_dont_wait_for_each_other() {
        #[derive(Clone, Copy, PartialEq, Debug)]
        enum Step {
            Start,
            FirstSelecting,
            Rewired,
        }

        let writes = OwnWrites::install();
        let steps = Steps::new(Step::Start);
        let leaf = Derived::from(Shared::new(0));
        let first_selection: Shared<Option<Derived<i32>>> = Shared::new(None);
        let second_selection: Shared<Option<Derived<i32>>> = Shared::new(None);
        let second = select_or(&second_selection, &leaf);
        let first = first_selection.switch({
            let (leaf, steps) = (leaf.clone(), Arc::clone(&steps));
            move |selected| {
                if selected.is_some() {
                    // Lets the main thread change the selections while this thread reads.
                    steps.move_to(Step::FirstSelecting);
                    steps.wait_for(Step::Rewired);
                }
                selected.clone().unwrap_or_else(|| leaf.clone())
            }
        });
        // `first` selects `second`, which selects `leaf`.
        first_selection.set(Some(second.clone()));

        // Not joined: if they wait for each other, they never end.
        let (done, finished) = mpsc::channel();
        std::thread::spawn({
            let (first, done, counter) = (first.clone(), done.clone(), writes.counter);
            move || {
                let _writes = OwnWrites::count_on(counter);
                first.version();
                done.send(()).unwrap();
            }
        });
        steps.wait_for(Step::FirstSelecting);
        // `first` selects `leaf`, then `second` selects `first`: never a cycle.
        first_selection.set(None);
        second_selection.set(Some(first.clone()));
        std::thread::spawn({
            let counter = writes.counter;
            move || {
                let _writes = OwnWrites::count_on(counter);
                second.version();
                done.send(()).unwrap();
            }
        });
        // Lets the second reader start reading `first`.
        std::thread::sleep(std::time::Duration::from_millis(100));
        steps.move_to(Step::Rewired);
        for _ in 0..2 {
            assert!(
                finished.recv_timeout(THREAD_TIMEOUT).is_ok(),
                "a reader didn't finish its read"
            );
        }
    }

    #[test]
    fn a_selection_changed_and_changed_back_during_a_read_isnt_a_cycle() {
        #[derive(Clone, Copy, PartialEq, Debug)]
        enum Step {
            Start,
            FirstSelecting,
            FirstRewired,
            SecondSelecting,
            SecondRewired,
        }

        let writes = OwnWrites::install();
        let steps = Steps::new(Step::Start);
        let leaf = Derived::from(Shared::new(7));
        let first_selection: Shared<Option<Derived<i32>>> = Shared::new(None);
        let second_selection: Shared<Option<Derived<i32>>> = Shared::new(None);
        let second = second_selection.switch({
            let (leaf, steps) = (leaf.clone(), Arc::clone(&steps));
            move |selected| {
                if selected.is_some() {
                    steps.move_to(Step::SecondSelecting);
                    steps.wait_for(Step::SecondRewired);
                }
                selected.clone().unwrap_or_else(|| leaf.clone())
            }
        });
        let is_first_selection = AtomicBool::new(true);
        let first = first_selection.switch({
            let (leaf, steps) = (leaf.clone(), Arc::clone(&steps));
            move |selected| {
                if selected.is_some() && is_first_selection.swap(false, Ordering::SeqCst) {
                    steps.move_to(Step::FirstSelecting);
                    steps.wait_for(Step::FirstRewired);
                }
                selected.clone().unwrap_or_else(|| leaf.clone())
            }
        });
        // `first` selects `second`, which selects `leaf`.
        first_selection.set(Some(second.clone()));

        let reader = std::thread::spawn({
            let (first, counter) = (first.clone(), writes.counter);
            move || {
                let _writes = OwnWrites::count_on(counter);
                *first.get()
            }
        });
        steps.wait_for(Step::FirstSelecting);
        // `first` selects `leaf`, then `second` selects `first`.
        first_selection.set(None);
        second_selection.set(Some(first.clone()));
        steps.move_to(Step::FirstRewired);
        steps.wait_for(Step::SecondSelecting);
        // `second` selects `leaf`, then `first` selects `second`, as at the start.
        second_selection.set(None);
        first_selection.set(Some(second.clone()));
        steps.move_to(Step::SecondRewired);
        assert_eq!(reader.join().unwrap(), 7);
    }

    // Holds the switched value that selects the value computing a `ReadsSwitchOnDrop`.
    type SwitchSlot = Arc<Mutex<Option<Derived<ReadsSwitchOnDrop>>>>;

    // Reads the switched value in its slot when dropped.
    struct ReadsSwitchOnDrop(SwitchSlot);

    impl Drop for ReadsSwitchOnDrop {
        fn drop(&mut self) {
            let shown = self.0.lock().clone();
            if let Some(shown) = shown {
                shown.version();
            }
        }
    }

    #[test]
    fn an_outdated_result_can_read_the_switch_selecting_its_value_when_dropped() {
        let _writes = OwnWrites::install();
        let slot = SwitchSlot::default();
        let source = Shared::new(0);
        let computed = source.map({
            let slot = Arc::clone(&slot);
            move |_| ReadsSwitchOnDrop(Arc::clone(&slot))
        });
        let shown = Shared::new(()).switch(move |()| computed.clone());
        shown.get();
        *slot.lock() = Some(shown.clone());

        source.set(1);
        // `computed` drops its outdated result once unlocked, while `shown` reads it.
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(shown.get())));
        slot.lock().take();
        assert!(read.is_ok());
    }

    // Holds a selection, which `Selection` reads.
    type SelectionCell = Arc<Mutex<Option<Derived<i32>>>>;

    // A selection that changes without any `Shared` value changing: after each read, it runs
    // `then`, as another thread could.
    struct Selection {
        cell: SelectionCell,
        then: Box<dyn Fn() + Send + Sync>,
    }

    impl Source<Option<Derived<i32>>> for Selection {
        fn version(&self) -> Version {
            self.snapshot().version()
        }

        fn snapshot(&self) -> Snapshot<Option<Derived<i32>>> {
            let value = self.cell.lock().clone();
            (self.then)();
            Snapshot::new(Arc::new(value), Version::new())
        }
    }

    #[test]
    fn selections_from_sources_changing_during_a_read_arent_a_cycle() {
        let _writes = OwnWrites::install();
        let leaf = Derived::from(Shared::new(7));
        let first_cell = SelectionCell::default();
        let second_cell = SelectionCell::default();
        // Set once `first` exists.
        let first_slot = SelectionCell::default();
        let first = Derived::from_source(Selection {
            cell: Arc::clone(&first_cell),
            then: Box::new({
                let (first_cell, second_cell, first_slot) = (
                    Arc::clone(&first_cell),
                    Arc::clone(&second_cell),
                    Arc::clone(&first_slot),
                );
                move || {
                    // `first` selects `leaf`, then `second` selects `first`.
                    *first_cell.lock() = None;
                    let first = first_slot.lock().clone();
                    *second_cell.lock() = first;
                }
            }),
        })
        .switch({
            let leaf = leaf.clone();
            move |selected| selected.clone().unwrap_or_else(|| leaf.clone())
        });
        let second = Derived::from_source(Selection {
            cell: Arc::clone(&second_cell),
            then: Box::new(|| ()),
        })
        .switch({
            let leaf = leaf.clone();
            move |selected| selected.clone().unwrap_or_else(|| leaf.clone())
        });
        // `first` selects `second`, which selects `leaf`.
        *first_cell.lock() = Some(second);
        *first_slot.lock() = Some(first.clone());

        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| *first.get()));
        // Breaks the cycle of references.
        first_slot.lock().take();
        second_cell.lock().take();
        assert_eq!(read.ok(), Some(7));
    }

    #[test]
    fn a_cycle_of_switches_panics_while_another_thread_writes() {
        let writes = OwnWrites::install();
        let leaf = Derived::from(Shared::new(1));
        let first_selection: Shared<Option<Derived<i32>>> = Shared::new(None);
        let second_selection: Shared<Option<Derived<i32>>> = Shared::new(None);
        let first = select_or(&first_selection, &leaf);
        // A switch rather than a computed value: no lock stops the cycle.
        let second = select_or(&second_selection, &leaf);
        second_selection.set(Some(first.clone()));
        first_selection.set(Some(second));

        let is_done = Arc::new(AtomicBool::new(false));
        let writer = std::thread::spawn({
            let (is_done, counter) = (Arc::clone(&is_done), writes.counter);
            move || {
                let _writes = OwnWrites::count_on(counter);
                let unrelated = Shared::new(0);
                while !is_done.load(Ordering::Relaxed) {
                    unrelated.set(1);
                }
            }
        });
        const READS: usize = 2000;
        for _ in 0..READS {
            let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| first.version()));
            let panic = read.expect_err("a cycle can't be read");
            let message = panic
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| panic.downcast_ref::<String>().map(String::as_str));
            assert!(message.is_some_and(|message| message.contains("it selects itself")));
        }
        is_done.store(true, Ordering::Relaxed);
        writer.join().unwrap();
    }

    #[test]
    fn selecting_an_unchanged_value_again_gives_its_version_back() {
        let items = [Shared::new("a"), Shared::new("b")];
        let selection = Shared::new(0);
        let shown = selection.switch({
            let items = items.clone();
            move |&i| items[i].clone()
        });
        let first = shown.version();

        selection.set(1);
        assert_ne!(shown.version(), first);
        selection.set(0);
        assert_eq!(shown.version(), first);
    }

    // A source following the contract of `Source`: its value changes, then `signal` does.
    struct Signalled {
        value: Arc<Mutex<Snapshot<u64>>>,
        signal: Shared<()>,
    }

    impl Source<u64> for Signalled {
        fn version(&self) -> Version {
            self.signal.version();
            self.value.lock().version()
        }

        fn snapshot(&self) -> Snapshot<u64> {
            self.signal.version();
            self.value.lock().clone()
        }
    }

    // Deterministic pseudo-random numbers (xorshift).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    // The inputs of the graph in `concurrent_changes_end_on_the_last_value`.
    struct StressInputs {
        values: Vec<Shared<u64>>,
        selection: Shared<usize>,
        external: Arc<Mutex<Snapshot<u64>>>,
        signal: Shared<()>,
    }

    impl StressInputs {
        // Makes one random change, as a worker thread would.
        fn change(&self, rng: &mut Rng) {
            let r = rng.next();
            let i = (r >> 8) as usize % self.values.len();
            match r % 7 {
                0 => self.values[i].set(r >> 20),
                1 => self.values[i].update(|v| *v = v.wrapping_add(1)),
                2 => {
                    self.values[i].set_if_changed((r >> 20) % 3);
                }
                3 => self.selection.set(i),
                4 => {
                    self.selection.set_if_changed(i);
                }
                5 => {
                    *self.external.lock() = Snapshot::new(Arc::new(r >> 20), Version::new());
                    self.signal.set(());
                }
                _ => {
                    self.values[i].update_if_changed(|v| {
                        if *v % 2 == 0 {
                            return Edit::Unchanged;
                        }
                        *v += 1;
                        Edit::Changed
                    });
                }
            }
        }
    }

    // What the graph computes from `values`, `selected` and `external`.
    fn stress_result(values: &[u64], selected: usize, external: u64, levels: usize) -> u64 {
        let all = values
            .iter()
            .fold(0_u64, |a, b| a.wrapping_mul(31).wrapping_add(*b));
        let mut result = values[selected]
            .wrapping_mul(1_000_003)
            .wrapping_add(values[0] / 4)
            .wrapping_mul(17)
            .wrapping_add(external)
            .wrapping_mul(13)
            .wrapping_add(all);
        for _ in 0..levels {
            result = result.wrapping_add(result.wrapping_mul(2));
        }
        result
    }

    #[test]
    fn concurrent_changes_end_on_the_last_value() {
        // Each round: 3 threads change the inputs while 3 others read the result in the scopes
        // of their own notifiers, like `Cursive` instances. Once the changes end, each reader's
        // last read in its scope, and a read outside any scope, show the last value.
        const ROUNDS: u64 = 1000;
        const LEVELS: usize = 6;
        const CHANGES_PER_WRITER: usize = 200;
        let writes = OwnWrites::install();
        for round in 0..ROUNDS {
            let inputs = StressInputs {
                values: (0..4).map(Shared::new).collect(),
                selection: Shared::new(0),
                external: Arc::new(Mutex::new(Snapshot::new(Arc::new(7), Version::new()))),
                signal: Shared::new(()),
            };
            let external = Derived::from_source(Signalled {
                value: Arc::clone(&inputs.external),
                signal: inputs.signal.clone(),
            });
            let selected = inputs.selection.switch({
                let values = inputs.values.clone();
                move |&i| values[i].clone()
            });
            let quarter = inputs.values[0].map(|v| v / 4).dedupe();
            let all =
                Derived::zip_all(inputs.values.iter().map(Derived::from).collect()).map(|values| {
                    values
                        .iter()
                        .fold(0_u64, |a, b| a.wrapping_mul(31).wrapping_add(**b))
                });
            let base = Derived::zip((&selected, &quarter, &external, &all)).map(
                |(selected, quarter, external, all)| {
                    selected
                        .wrapping_mul(1_000_003)
                        .wrapping_add(**quarter)
                        .wrapping_mul(17)
                        .wrapping_add(**external)
                        .wrapping_mul(13)
                        .wrapping_add(**all)
                },
            );
            let mut result = base.clone();
            for _ in 0..LEVELS {
                let doubled = result.map(|v| v.wrapping_mul(2));
                result = result.map2(&doubled, |a, b| a.wrapping_add(*b)).dedupe();
            }

            // Wakes a reader: its notifier was called, or the changes ended.
            enum Wake {
                Notified,
                Done,
            }

            let (wakers, wakes): (Vec<_>, Vec<_>) = (0..3).map(|_| mpsc::channel()).unzip();
            let lasts: Vec<u64> = std::thread::scope(|scope| {
                let writers: Vec<_> = (0..3)
                    .map(|w| {
                        let (inputs, counter) = (&inputs, writes.counter);
                        scope.spawn(move || {
                            let _writes = OwnWrites::count_on(counter);
                            let mut rng = Rng(round * 977 + w * 31 + 1);
                            for _ in 0..CHANGES_PER_WRITER {
                                inputs.change(&mut rng);
                            }
                        })
                    })
                    .collect();
                let readers: Vec<_> = wakes
                    .into_iter()
                    .zip(&wakers)
                    .zip(0..)
                    .map(|((wakes, waker), k)| {
                        let (result, base, selected) = (&result, &base, &selected);
                        let (waker, counter) = (waker.clone(), writes.counter);
                        scope.spawn(move || {
                            let _writes = OwnWrites::count_on(counter);
                            let notifier = Notifier::new(move || {
                                // Fails if the reader panicked: joining it fails the test.
                                let _ = waker.send(Wake::Notified);
                            });
                            let mut rng = Rng(round * 131 + k * 7 + 3);
                            let mut last = notifier.scope(|| *result.get());
                            for wake in wakes {
                                if let Wake::Done = wake {
                                    return last;
                                }
                                // A read outside the scope, then one in it.
                                match rng.next() % 4 {
                                    0 => drop(result.version()),
                                    1 => drop(base.get()),
                                    2 => drop(selected.version()),
                                    _ => (),
                                }
                                last = notifier.scope(|| {
                                    result.version();
                                    *result.get()
                                });
                            }
                            unreachable!("the reader is told when the changes end")
                        })
                    })
                    .collect();
                // Joined before unwrapping anything: a reader waits for `Done` even if a writer
                // panicked.
                let writers: Vec<_> = writers.into_iter().map(|writer| writer.join()).collect();
                for waker in &wakers {
                    let _ = waker.send(Wake::Done);
                }
                let readers: Vec<_> = readers.into_iter().map(|reader| reader.join()).collect();
                for writer in writers {
                    writer.unwrap();
                }
                readers.into_iter().map(Result::unwrap).collect()
            });

            let values: Vec<u64> = inputs.values.iter().map(|v| *v.get()).collect();
            let external = **inputs.external.lock().value();
            let expected = stress_result(&values, *inputs.selection.get(), external, LEVELS);
            assert_eq!(*result.get(), expected, "round {round}");
            for (k, last) in lasts.iter().enumerate() {
                assert_eq!(*last, expected, "reader {k}, round {round}");
            }
        }
    }

    #[test]
    fn changes_only_refresh_when_they_change_the_value() {
        let Counted { notifier, calls } = counted_notifier();
        let shared = Shared::new(1);
        let before = notifier.scope(|| shared.version());

        assert_eq!(shared.set_if_changed(1), Edit::Unchanged);
        assert_eq!(
            shared.update_if_changed(|_| Edit::Unchanged),
            Edit::Unchanged
        );
        assert_eq!(shared.version(), before);
        assert_eq!(calls.get(), 0);

        assert_eq!(shared.set_if_changed(2), Edit::Changed);
        assert_ne!(shared.version(), before);
        assert_eq!(calls.get(), 1);

        let before = notifier.scope(|| shared.version());
        let edit = shared.update_if_changed(|value| {
            *value = 3;
            Edit::Changed
        });
        assert_eq!(edit, Edit::Changed);
        assert_ne!(shared.version(), before);
        assert_eq!(calls.get(), 2);
    }
}

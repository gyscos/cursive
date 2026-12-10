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
//! [`Derived::map`], [`map2`](Derived::map2) or [`zip`](Derived::zip), or given by a closure at
//! each read, with [`Derived::from_fn`]. A computed value is computed when read, and only if a
//! source changed since the last time. Use one when a value is computed once for several views,
//! or give one to a view that follows it, such as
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
//! say whether it changed anything. [`Derived::dedup`] keeps the version of a derived value when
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
//! let unread = mail.map(|mail| mail.unread.len()).dedup();
//! let badge = TextView::live(unread.map(|n| format!("{n} unread")));
//! ```
//!
//! # Threads producing a value
//!
//! A thread producing a value can hold a [`WeakShared`] (see [`Shared::downgrade`]), and stop
//! once no view shows the value anymore.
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
//! A change made while `Cursive` lays out or draws the screen, such as a view writing a value in
//! its `layout`, doesn't refresh that screen: the views laid out after the change show it. If a
//! view laid out before it read the value, `Cursive` lays the screen out once more before drawing
//! it, so that this view shows it too. There is no third pass: if views change values in a chain,
//! each writing a value that a view laid out before it reads, the end of the chain shows at the
//! next refresh, whatever triggers it. A change made while drawing also waits for the next
//! refresh: the screen isn't laid out again after it is drawn, so a view should change values in
//! its `layout`, not in its `draw`. Other screens refresh as usual. A wake of the
//! [`waker`](Shared::waker) of a `Shared<()>` is not a change to show but a request to read
//! again: it refreshes every screen that read the value, the one being laid out or drawn
//! included.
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
//! A derived value is lazy: its function runs when its value is read after a change of its
//! sources, not when they change. The result is kept until the next one, and shared by all its
//! clones. A [`from_fn`](Derived::from_fn) value is the exception: its function runs at each
//! read, and its result is only kept until the read ends. Sources hold no reference to the values derived from them: dropping a derived value
//! frees it, and since nothing runs when a value changes, changes can't loop.
//!
//! Each read checks the sources again, and a value reached through several paths (such as
//! `a.map2(&a.map(f), g)`, nested again and again) is checked once per read, not once per path,
//! unless another thread reads it at the same moment.
//! [`dedup`](Derived::dedup) and [`switch`](Derived::switch) compute the value they follow to
//! know their version: the value compared, or the value that selects another.
//!
//! ## Other sources
//!
//! A value that is neither a `Shared` nor derived from one, such as a channel that keeps its last
//! message, can be followed through a [`Source`], with [`Derived::from_source`]. A source signals
//! its changes by changing a `Shared` value that it reads, once the new value can be read, which
//! refreshes the screens that read it.
//!
//! ## Locks
//!
//! The function given to [`Shared::update`] runs while the value is locked, and the function of
//! a derived value while its result is locked. Using the same value from inside them (directly,
//! or through a value derived from it) panics, rather than deadlocking. If another thread reads
//! a value derived from it at the same time, both threads can wait for each other instead.
//!
//! Otherwise, a derived value is locked while it reads the values that it derives from, down to
//! the `Shared` values. Locks are only taken in that direction, so two threads don't wait for
//! each other, except through a [`switch`](Derived::switch), whose direction changes with its
//! selection. Say `a` and `b` are computed from two switches, and `a` selects `b`. While a
//! thread reads `a`, the selections change: `a` selects another value, then `b` selects `a`,
//! without any cycle at any time. A second thread reading `b` then waits for `a`, which the
//! first thread holds, and the first thread, still reading `b` through the previous selection,
//! waits for the second one. This takes two threads reading these values while the selections
//! change in this order.
//!
//! The function of a [`from_fn`](Derived::from_fn) value can read any value, so it changes the
//! direction too, and a value derived from it, such as its `map`, stays locked while the
//! function runs. If the functions of two such values read values derived from each other, two
//! threads reading them at the same time can wait for each other.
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
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::task::{Wake, Waker};

mod weak;

pub use weak::WeakShared;

/// Identifies one state of one shared or derived value.
///
/// It changes with every change of the value: an unchanged version means an unchanged value. A
/// new version doesn't mean a different value: setting a value equal to the previous one, or
/// computing a derived value again with an equal result, gives a new version, unless
/// [`Shared::set_if_changed`] or [`Derived::dedup`] compares them.
///
/// A version identifies a state of one value: compare it with other versions of the same value
/// only. Two values can have the same version: a [`Derived`] made from a [`Shared`] has the
/// versions of that value, and two [`Source`]s may return the version of the same `Shared`
/// value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Version(u64);

impl Version {
    /// Returns a version that no value had before, for a new value of a [`Source`].
    // `Default` would suggest that the version is the same at each call.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Version(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// A value as it was at one version, as a [`Source`] gives it.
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

    /// Returns the version of the value: see [`Version`].
    pub fn version(&self) -> Version {
        self.version
    }

    /// Returns the value.
    pub fn value(&self) -> &Arc<T> {
        &self.value
    }

    // The value, without its version.
    pub(crate) fn into_value(self) -> Arc<T> {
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
    notify: Box<dyn Fn() + Send + Sync>,
    // How many times a scope of this notifier was entered: tells reads made in the current scope
    // from older ones.
    scopes: AtomicU64,
    // Set when a value read in a scope is changed later in the same scope.
    stale: AtomicBool,
}

thread_local! {
    // The notifier of the scope this thread is in, if any.
    static CURRENT: RefCell<Option<Arc<Notifier>>> = const { RefCell::new(None) };

    // How many functions of derived values this thread is running.
    static DERIVED_DEPTH: Cell<u32> = const { Cell::new(0) };

    // How many reads of derived values this thread is in, nested from a derived value to its
    // sources, and the outdated results that they replaced (see `Read`).
    static READS: Cell<u32> = const { Cell::new(0) };
    static OUTDATED: RefCell<Vec<Box<dyn Any>>> = const { RefCell::new(Vec::new()) };
}

// Identifies a read of derived values, among all those of the process.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ReadId(u64);

// A read of a derived value, which reads its sources, and theirs, each under its own lock.
//
// A value reached through several paths would be checked once per path, which is exponential in
// the depth of diamond-shaped graphs. Instead, a derived value remembers the read that last
// checked its sources, and that read uses it as is. Another thread reading it meanwhile replaces
// that read: the next path then checks it again.
//
// A read drops the values that it no longer uses, outdated results and the snapshots of
// inputs, once the outermost read ends if it holds them last, after every lock is released:
// their destructors may read any of these values. The results that function values gave during
// it are dropped then too.
struct Read {
    id: ReadId,
}

impl Read {
    fn start() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let _ = READS.try_with(|reads| reads.set(reads.get() + 1));
        Read {
            id: ReadId(NEXT.fetch_add(1, Ordering::Relaxed)),
        }
    }

    // Drops `unused` now, unless it is the last holder of its value: that value is then dropped
    // once the outermost read ends.
    fn discard<T: 'static>(&self, unused: Option<Arc<T>>) {
        let Some(last) = unused.and_then(Arc::into_inner) else {
            return;
        };
        // Fails only while the thread exits: then it's dropped here.
        let _ = OUTDATED.try_with(|list| list.borrow_mut().push(Box::new(last)));
    }
}

impl Drop for Read {
    fn drop(&mut self) {
        let is_outermost = READS
            .try_with(|reads| {
                reads.set(reads.get() - 1);
                reads.get() == 0
            })
            .unwrap_or(true);
        if is_outermost {
            // Taken first: the destructors may start reads of their own.
            let outdated = OUTDATED.try_with(|list| std::mem::take(&mut *list.borrow_mut()));
            drop(outdated);
            Given::clear();
        }
    }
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

// Whether this thread is running the function of a derived value.
fn is_in_derived_function() -> bool {
    DERIVED_DEPTH.try_with(Cell::get).unwrap_or(0) > 0
}

// Panics in debug builds when a value is used from the function of a derived value: what it reads
// there isn't followed, and what it changes there changes again at each computation.
//
// Values created by such a function (`origin`) are part of its result, such as the content of a
// view that it builds: the function of a value derived from that result can use them.
fn check_outside_derived_function(origin: Origin) {
    debug_assert!(
        origin == Origin::DerivedFunction || !is_in_derived_function(),
        "a `Shared` or `Derived` value was used in the function of a derived value: such a \
         function must only use its arguments (use `map2` or `zip` to follow several values, \
         `switch` to follow a value selected by another, and \
         `Derived::zip((&selection, &items)).switch(..)` to select from a value)"
    );
}

impl Notifier {
    /// Creates a notifier that runs `notify` when a value read in its scope changes.
    pub(crate) fn new(notify: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Notifier {
            notify: Box::new(notify),
            scopes: AtomicU64::new(0),
            stale: AtomicBool::new(false),
        })
    }

    /// Returns whether, since the last call, a value read in a scope of this notifier was changed
    /// later in the same scope.
    ///
    /// What the scope computed from that value before the change is then out of date.
    pub(crate) fn take_stale(&self) -> bool {
        self.stale.swap(false, Ordering::AcqRel)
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

        self.scopes.fetch_add(1, Ordering::Relaxed);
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

    // Locks the mutex unless another thread or this one holds it.
    fn try_lock(&self) -> Option<LockGuard<'_, T>> {
        let guard = self.mutex.try_lock()?;
        self.holder.store(thread_key(), Ordering::Relaxed);
        Some(LockGuard {
            guard,
            holder: &self.holder,
        })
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
/// while the value stays the same. The version identifies the values of this source: it must
/// never come back for another value. Values derived from a source read it again at each of
/// their reads: once with each method at most, unless other threads read it at the same moment.
/// Both methods should be cheap when the value didn't change.
///
/// To refresh the screens that read it, a source reads a [`Shared`] value, such as a
/// `Shared<()>`, at the start of both methods, and changes it after each change of its own value,
/// once the new value can be read. A screen refreshed before that would read the old value, and
/// keep showing it.
///
/// The simplest version to return is the one of that `Shared` value, read at the start. A change
/// made just after can then give the new value with the old version, but it changes the `Shared`
/// value next, so the following read sees a new version. A source that doesn't use it creates
/// a new version for each new value, with [`Version::new`]. Likewise, a source that follows a
/// `Shared` or `Derived` value reads its `version()` before its value (`get()`): a change made
/// in between only makes the version stale.
///
/// Give each source a `Shared` value of its own. Several sources signalled by one value work,
/// but each of them then gets a new version at every change of any of them, and the values
/// derived from all of them compute again.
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
/// impl LastLetter {
///     // Reads the mailbox: the next letter wakes this source.
///     fn read(&self) -> Snapshot<String> {
///         // First: a letter arriving after this read changes `arrived` again.
///         let version = self.arrived.version();
///         let mut mailbox = self.mailbox.lock().unwrap();
///         mailbox.waker = Some(self.waker.clone());
///         Snapshot::new(Arc::clone(&mailbox.letter), version)
///     }
/// }
///
/// impl Source<String> for LastLetter {
///     fn version(&self) -> Version {
///         self.read().version()
///     }
///
///     fn snapshot(&self) -> Snapshot<String> {
///         self.read()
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
/// // Reading only the version, as a view does to know whether to read again.
/// let before = preview.version();
///
/// std::thread::spawn({
///     let mailbox = Arc::clone(&mailbox);
///     move || send(&mailbox, "Hello")
/// })
/// .join()
/// .unwrap();
/// assert_ne!(preview.version(), before);
/// assert_eq!(*preview.get(), "Last letter: Hello");
/// ```
pub trait Source<T>: Send + Sync {
    /// The current version, without computing the value if possible.
    fn version(&self) -> Version;

    /// The current value and its version.
    fn snapshot(&self) -> Snapshot<T>;
}

/// A source written outside this module.
struct External<T, S> {
    source: S,
    origin: Origin,
    memo: Memo<T>,
}

impl<T: Send + Sync + 'static, S: Source<T>> Node<T> for External<T, S> {
    fn version(&self, read: &Read) -> Version {
        // It may read no `Shared` value, which would check it.
        check_outside_derived_function(self.origin);
        self.memo.version(read, || self.source.version())
    }

    fn snapshot(&self, read: &Read) -> Snapshot<T> {
        check_outside_derived_function(self.origin);
        self.memo.snapshot(read, || self.source.snapshot())
    }
}

// What a node gave during its last read, so that the other paths of that read reach it once:
// once for its version, and once more for its value if the read asks for it after the version.
// A read from another thread meanwhile replaces it: the next path then reads the node again.
//
// Unlocked while the node is read: the node may be slow, and reading it on two paths at once,
// from two threads, only reads it twice.
struct Memo<T> {
    last: Mutex<Option<Memoized<T>>>,
}

struct Memoized<T> {
    read: ReadId,
    version: Version,
    // Unless the read only asked for the version.
    snapshot: Option<Snapshot<T>>,
}

impl<T: Send + Sync + 'static> Memo<T> {
    fn new() -> Self {
        Memo {
            last: Mutex::new(None),
        }
    }

    // The version during `read`, from `version` unless the read already knows it.
    fn version(&self, read: &Read, version: impl FnOnce() -> Version) -> Version {
        if let Some(last) = &*self.last.lock()
            && last.read == read.id
        {
            return last.version;
        }
        let version = version();
        self.remember(
            read,
            Memoized {
                read: read.id,
                version,
                snapshot: None,
            },
        );
        version
    }

    // The value during `read`, from `snapshot` unless the read already has it.
    fn snapshot(&self, read: &Read, snapshot: impl FnOnce() -> Snapshot<T>) -> Snapshot<T> {
        if let Some(last) = &*self.last.lock()
            && last.read == read.id
            && let Some(snapshot) = &last.snapshot
        {
            return snapshot.clone();
        }
        let snapshot = snapshot();
        self.remember(
            read,
            Memoized {
                read: read.id,
                version: snapshot.version,
                snapshot: Some(snapshot.clone()),
            },
        );
        snapshot
    }

    fn remember(&self, read: &Read, memoized: Memoized<T>) {
        let outdated = self.last.lock().replace(memoized);
        // Its destructor may read the node.
        read.discard(
            outdated
                .and_then(|outdated| outdated.snapshot)
                .map(|s| s.value),
        );
    }
}

/// A value that a function gives at each read: see [`Derived::from_fn`].
struct FromFn<F> {
    f: F,
    id: FromFnId,
    origin: Origin,
}

// Identifies a `FromFn` in `GIVEN`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct FromFnId(u64);

impl FromFnId {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        FromFnId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

thread_local! {
    // What the functions of `FromFn` values gave during the reads that this thread is in, kept
    // until the outermost one ends. A read in progress on another thread can't change them, and
    // no lock is held while a function runs.
    static GIVEN: RefCell<Given> = const {
        RefCell::new(Given {
            results: BTreeMap::new(),
            running: BTreeSet::new(),
            is_clearing: false,
        })
    };
}

// What the functions of `FromFn` values gave during the reads that a thread is in.
struct Given {
    // The `Snapshot<T>` that each value gave, by read.
    results: BTreeMap<(ReadId, FromFnId), Box<dyn Any>>,
    // The values whose function runs on this thread, or whose result is being dropped: reading
    // them then panics.
    running: BTreeSet<FromFnId>,
    // Whether `clear` is dropping the results: the reads that their destructors make leave the
    // results to it.
    is_clearing: bool,
}

impl Given {
    // The result that `value` gave during `read`, if any.
    //
    // Panics if its function is running on this thread, during any read.
    fn find<T: 'static>(value: FromFnId, read: ReadId) -> Option<Snapshot<T>> {
        GIVEN.with_borrow(|given| {
            assert!(
                !given.running.contains(&value),
                "a `Derived` value was read by its own function: see `Derived::from_fn`"
            );
            let result = given.results.get(&(read, value))?;
            result.downcast_ref().cloned()
        })
    }

    // Records that the function of `value` runs, until the result is given.
    fn start(value: FromFnId) -> Running {
        GIVEN.with_borrow_mut(|given| given.running.insert(value));
        Running { value }
    }

    // Drops the results given during the reads of this thread, one at a time. A destructor may
    // read other values, but reading the value that gave its result panics: otherwise, each
    // read would give a result that reads it again when dropped, forever.
    //
    // A read made by a destructor leaves the results to the `clear` that runs it, results of its
    // own included: dropping them there could drop a result that reads the value being dropped.
    fn clear() {
        // Stops clearing, even if a destructor panics: the other results are dropped at the end
        // of the next outermost read.
        struct Stop;

        impl Drop for Stop {
            fn drop(&mut self) {
                // Fails only while the thread exits.
                let _ = GIVEN.try_with(|given| given.borrow_mut().is_clearing = false);
            }
        }

        // Fails only while the thread exits.
        let is_clearing =
            GIVEN.try_with(|given| std::mem::replace(&mut given.borrow_mut().is_clearing, true));
        if is_clearing != Ok(false) {
            return;
        }
        let _stop = Stop;
        while let Some(((_, value), result)) =
            GIVEN.with_borrow_mut(|given| given.results.pop_last())
        {
            let _dropping = Given::start(value);
            drop(result);
        }
    }
}

// A function of a `FromFn` running: if it panics, the value can be read again.
struct Running {
    value: FromFnId,
}

impl Running {
    // Records `snapshot` as what the function gave during `read`.
    fn finish<T: 'static>(self, read: ReadId, snapshot: Snapshot<T>) {
        GIVEN.with_borrow_mut(|given| {
            given.results.insert((read, self.value), Box::new(snapshot));
        });
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Fails only while the thread exits.
        let _ = GIVEN.try_with(|given| given.borrow_mut().running.remove(&self.value));
    }
}

impl<T, F> Node<T> for FromFn<F>
where
    T: Send + Sync + 'static,
    F: Fn() -> T + Send + Sync,
{
    fn version(&self, read: &Read) -> Version {
        self.snapshot(read).version
    }

    fn snapshot(&self, read: &Read) -> Snapshot<T> {
        // Its function may read no `Shared` value, which would check it.
        check_outside_derived_function(self.origin);
        if let Some(snapshot) = Given::find(self.id, read.id) {
            return snapshot;
        }
        let running = Given::start(self.id);
        let snapshot = Snapshot {
            value: Arc::new((self.f)()),
            version: Version::new(),
        };
        running.finish(read.id, snapshot.clone());
        snapshot
    }
}

/// Something that can be read: a shared value, or a value derived from others.
trait Node<T>: Send + Sync {
    /// The current version, computing the value only if that is the only way to know it.
    fn version(&self, read: &Read) -> Version;

    /// The current value and its version.
    fn snapshot(&self, read: &Read) -> Snapshot<T>;

    /// The address of what it reads: two nodes with the same identity have the same values at
    /// the same versions. Each `Derived` made from a `Shared` value is a node of its own, with
    /// the identity of that value.
    fn identity(&self) -> *const () {
        (self as *const Self).cast()
    }

    /// Drops the value that it computed, if any: it computes it again at the next read.
    fn forget(&self) {}
}

/// The value of a `Shared`, with everything that is locked with it.
struct Root<T> {
    state: Lock<RootState<T>>,
    origin: Origin,
}

/// Where a `Shared` value, a source or a function value was created.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    /// In the function of a derived value, as a part of its result.
    DerivedFunction,
    /// Anywhere else.
    Outside,
}

impl Origin {
    /// Where a value created now is created.
    fn current() -> Self {
        if is_in_derived_function() {
            Origin::DerivedFunction
        } else {
            Origin::Outside
        }
    }
}

struct RootState<T> {
    value: Arc<T>,
    version: Version,
    // Notifiers to call at the next change.
    subscribers: Vec<Subscriber>,
}

struct Subscriber {
    // Weak, so that a value never keeps a `Cursive` alive.
    notifier: Weak<Notifier>,
    // The scope of `notifier` that last read the value (see `Notifier::scopes`).
    scope: u64,
}

impl Subscriber {
    fn is_for(&self, notifier: &Arc<Notifier>) -> bool {
        std::ptr::eq(self.notifier.as_ptr(), Arc::as_ptr(notifier))
    }
}

impl<T> RootState<T> {
    // Subscribes the notifier of the current scope, if any.
    fn track(&mut self) {
        // `try_with` fails only while the thread exits, outside of any scope: nothing to track.
        let _ = CURRENT.try_with(|current| {
            if let Some(current) = current.borrow().as_ref() {
                self.subscribe(current);
            }
        });
    }

    // Subscribes `notifier`, or records that its current scope read the value.
    fn subscribe(&mut self, notifier: &Arc<Notifier>) {
        // Drop the subscriptions of the `Cursive` instances that are gone.
        self.subscribers
            .retain(|subscriber| subscriber.notifier.strong_count() > 0);
        let scope = notifier.scopes.load(Ordering::Relaxed);
        match self.subscribers.iter_mut().find(|s| s.is_for(notifier)) {
            Some(subscriber) => subscriber.scope = scope,
            None => self.subscribers.push(Subscriber {
                notifier: Arc::downgrade(notifier),
                scope,
            }),
        }
    }

    // Moves to a new version, and returns the subscribers to notify: subscriptions end with the
    // change they wait for.
    //
    // The notifier of the current scope is not returned, and stays subscribed for the next
    // change: a change made while a screen is laid out or drawn doesn't refresh that screen. If
    // the value was read earlier in the current scope, that notifier is marked stale instead (see
    // `Notifier::take_stale`).
    fn bump(&mut self) -> Vec<Subscriber> {
        // Fails only while the thread exits, outside of any scope.
        let current = CURRENT
            .try_with(|current| current.borrow().clone())
            .ok()
            .flatten();
        let Some(current) = current else {
            return self.bump_all();
        };
        self.version = Version::new();
        let (kept, others): (Vec<_>, _) = std::mem::take(&mut self.subscribers)
            .into_iter()
            .partition(|subscriber| subscriber.is_for(&current));
        let scope = current.scopes.load(Ordering::Relaxed);
        if kept.iter().any(|subscriber| subscriber.scope == scope) {
            current.stale.store(true, Ordering::Release);
        }
        self.subscribers = kept;
        others
    }

    // Moves to a new version, and returns all the subscribers to notify, the notifier of the
    // current scope included.
    fn bump_all(&mut self) -> Vec<Subscriber> {
        self.version = Version::new();
        std::mem::take(&mut self.subscribers)
    }
}

// Calls the subscribers, once the lock is released.
fn notify(subscribers: Vec<Subscriber>) {
    for notifier in subscribers
        .iter()
        .filter_map(|subscriber| subscriber.notifier.upgrade())
    {
        (notifier.notify)();
    }
}

impl<T> Root<T> {
    fn lock(&self) -> LockGuard<'_, RootState<T>> {
        check_outside_derived_function(self.origin);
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
        Change(Some(root.lock()))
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
                origin: Origin::current(),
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
    pub(crate) fn snapshot(&self) -> Snapshot<T> {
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

    /// Returns the current version, without subscribing the current scope.
    ///
    /// For a view that checks whether to write the value: reading it would make the view a
    /// reader that its own write leaves out of date.
    pub(crate) fn untracked_version(&self) -> Version {
        self.root.lock().version
    }

    /// Replaces the value.
    ///
    /// Views following it show the new value at the next refresh, which this triggers (see the
    /// [module documentation](self)). This counts as a change even if the value is equal to the
    /// previous one: [`set_if_changed`](Self::set_if_changed) skips equal values.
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
    /// value derived from it at the same time.
    ///
    /// This always counts as a change, even if `f` leaves the value as it was, or panics after
    /// changing it: [`update_if_changed`](Self::update_if_changed) lets `f` say whether it changed
    /// the value.
    ///
    /// If a view still holds the current value, `f` runs on a copy of it (see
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
    /// As with `update`, `f` runs on a copy of the value if a view still holds it, even if it
    /// changes nothing.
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
    fn version(&self, _read: &Read) -> Version {
        Shared::version(self)
    }

    fn snapshot(&self, _read: &Read) -> Snapshot<T> {
        Shared::snapshot(self)
    }

    fn identity(&self) -> *const () {
        Arc::as_ptr(&self.root).cast()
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
    /// once and clone it. Unlike [`set`](Self::set), a wake refreshes the screen even while it is
    /// laid out or drawn: it asks for another read. A future that wakes its waker while it is
    /// polled, as some do to yield, then changes this value at each poll, and the screens
    /// reading it refresh continuously.
    ///
    /// The `Waker` doesn't keep this value alive: once nothing else uses it, a wake does nothing.
    pub fn waker(&self) -> Waker {
        struct Wakes(Weak<Root<()>>);

        impl Wakes {
            fn wake(&self) {
                // Once nothing uses the value, there is nothing to refresh.
                let Some(root) = self.0.upgrade() else {
                    return;
                };
                let mut state = root.lock();
                let subscribers = state.bump_all();
                drop(state);
                notify(subscribers);
            }
        }

        impl Wake for Wakes {
            fn wake(self: Arc<Self>) {
                Wakes::wake(&self);
            }

            fn wake_by_ref(self: &Arc<Self>) {
                Wakes::wake(self);
            }
        }

        Waker::from(Arc::new(Wakes(Arc::downgrade(&self.root))))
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
    type Snapshots: Discard;

    /// The current versions, without computing the values.
    fn versions(&self, read: &Read) -> Self::Versions;

    /// The current values, computing them if needed.
    fn snapshots(&self, read: &Read) -> Self::Snapshots;

    /// The versions of `snapshots`.
    fn versions_of(snapshots: &Self::Snapshots) -> Self::Versions;
}

impl<T: Send + Sync + 'static> Inputs for Derived<T> {
    type Versions = Version;
    type Snapshots = Snapshot<T>;

    fn versions(&self, read: &Read) -> Version {
        self.node.version(read)
    }

    fn snapshots(&self, read: &Read) -> Snapshot<T> {
        self.node.snapshot(read)
    }

    fn versions_of(snapshot: &Snapshot<T>) -> Version {
        snapshot.version
    }
}

// Values that a read no longer uses once it drops them: see `Read::discard`.
trait Discard {
    fn discard(self, read: &Read);
}

impl<T: 'static> Discard for Arc<T> {
    fn discard(self, read: &Read) {
        read.discard(Some(self));
    }
}

impl<T: 'static> Discard for Snapshot<T> {
    fn discard(self, read: &Read) {
        self.value.discard(read);
    }
}

impl<D: Discard> Discard for Vec<D> {
    fn discard(self, read: &Read) {
        for value in self {
            value.discard(read);
        }
    }
}

// Values that a read holds, handed to `Read::discard` when dropped, even on unwind.
struct Held<'r, V: Discard> {
    value: Option<V>,
    read: &'r Read,
}

impl<'r, V: Discard> Held<'r, V> {
    fn new(value: V, read: &'r Read) -> Self {
        Held {
            value: Some(value),
            read,
        }
    }

    // The values, for a holder that hands them to `Read::discard` itself.
    fn take(mut self) -> V {
        self.value.take().expect("taken once")
    }
}

impl<V: Discard> Deref for Held<'_, V> {
    type Target = V;

    fn deref(&self) -> &V {
        self.value.as_ref().expect("taken once")
    }
}

impl<V: Discard> Drop for Held<'_, V> {
    fn drop(&mut self) {
        if let Some(value) = self.value.take() {
            value.discard(self.read);
        }
    }
}

impl<T: Send + Sync + 'static> Inputs for Vec<Derived<T>> {
    type Versions = Vec<Version>;
    type Snapshots = Vec<Snapshot<T>>;

    fn versions(&self, read: &Read) -> Vec<Version> {
        self.iter().map(|input| input.node.version(read)).collect()
    }

    fn snapshots(&self, read: &Read) -> Vec<Snapshot<T>> {
        let held: Vec<_> = self
            .iter()
            .map(|input| Held::new(input.node.snapshot(read), read))
            .collect();
        held.into_iter().map(Held::take).collect()
    }

    fn versions_of(snapshots: &Vec<Snapshot<T>>) -> Vec<Version> {
        snapshots.iter().map(|snapshot| snapshot.version).collect()
    }
}

// Public, but not reachable from outside the crate: `Zip` can't be implemented elsewhere.
mod sealed {
    pub trait Sealed<Values> {
        fn zip(self) -> super::Derived<Values>;
    }
}

/// Values that [`Derived::zip`] combines into `Values`: a tuple of 2 to 8 values that convert
/// into [`Derived`] values, such as [`Shared`] or `Derived` values or references to them, into
/// the tuple of their values as [`Arc`]s.
pub trait Zip<Values>: sealed::Sealed<Values> {}

impl<Z: sealed::Sealed<Values>, Values> Zip<Values> for Z {}

// For a tuple of `$n` values, implements `Inputs` (for derived values), `Discard` (for their
// snapshots) and `Zip`.
macro_rules! tuples {
    ($n:literal; $($input:ident $value:ident $index:tt),+) => {
        impl<$($value: 'static),+> Discard for ($(Snapshot<$value>,)+) {
            fn discard(self, read: &Read) {
                $(self.$index.discard(read);)+
            }
        }

        impl<$($value: Send + Sync + 'static),+> Inputs for ($(Derived<$value>,)+) {
            type Versions = [Version; $n];
            type Snapshots = ($(Snapshot<$value>,)+);

            fn versions(&self, read: &Read) -> Self::Versions {
                [$(self.$index.node.version(read)),+]
            }

            fn snapshots(&self, read: &Read) -> Self::Snapshots {
                let held = ($(Held::new(self.$index.node.snapshot(read), read),)+);
                ($(held.$index.take(),)+)
            }

            fn versions_of(snapshots: &Self::Snapshots) -> Self::Versions {
                [$(snapshots.$index.version),+]
            }
        }

        impl<$($value, $input),+> sealed::Sealed<($(Arc<$value>,)+)> for ($($input,)+)
        where
            $($value: Send + Sync + 'static, $input: Into<Derived<$value>>,)+
        {
            fn zip(self) -> Derived<($(Arc<$value>,)+)> {
                Derived::computed(
                    ($(self.$index.into(),)+),
                    |snapshots: &($(Snapshot<$value>,)+)| {
                        ($(Arc::clone(&snapshots.$index.value),)+)
                    },
                )
            }
        }
    };
}

tuples!(2; Input0 Value0 0, Input1 Value1 1);
tuples!(3; Input0 Value0 0, Input1 Value1 1, Input2 Value2 2);
tuples!(4; Input0 Value0 0, Input1 Value1 1, Input2 Value2 2, Input3 Value3 3);
tuples!(5; Input0 Value0 0, Input1 Value1 1, Input2 Value2 2, Input3 Value3 3, Input4 Value4 4);
tuples!(6; Input0 Value0 0, Input1 Value1 1, Input2 Value2 2, Input3 Value3 3, Input4 Value4 4, Input5 Value5 5);
tuples!(7; Input0 Value0 0, Input1 Value1 1, Input2 Value2 2, Input3 Value3 3, Input4 Value4 4, Input5 Value5 5, Input6 Value6 6);
tuples!(8; Input0 Value0 0, Input1 Value1 1, Input2 Value2 2, Input3 Value3 3, Input4 Value4 4, Input5 Value5 5, Input6 Value6 6, Input7 Value7 7);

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
    // The read that last checked the inputs.
    checked: Option<ReadId>,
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

    // Moves to new input versions, forgetting the value computed for the previous ones.
    //
    // Returns that value, for the caller to drop once the cache is unlocked (see `Read`): its
    // destructor may read this derived value.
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
    // Returns the value replaced, for the caller to hand to `Read::discard`: its destructor may
    // read this value, or a value derived from it, which the caller may have locked.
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
    shown: Mutex<Option<Shown<T>>>,
    memo: Memo<T>,
}

// The version that a switch gave to the value that it selected, at one version of that value.
struct Shown<T> {
    // Keeps the address of the node from being reused, so that another node can't take its
    // identity. Weak: the switch may select itself. The identity of a `Shared` value is the
    // address of its root, which may be reused, but never with a version that it had before.
    _selected: Weak<dyn Node<T>>,
    // The address from `Node::identity`.
    identity: usize,
    selected_version: Version,
    version: Version,
}

impl<T: Send + Sync + 'static> Switch<T> {
    fn new(selected: Derived<Derived<T>>) -> Self {
        Switch {
            selected,
            shown: Mutex::new(None),
            memo: Memo::new(),
        }
    }

    // Runs `read_selected`, which reads the value that this switch selected.
    fn in_selected_value<R>(&self, read_selected: impl FnOnce() -> R) -> R {
        // Leaves the switch, even on panic.
        struct Leave<'s, T: Send + Sync + 'static> {
            switch: &'s Switch<T>,
            has_read: bool,
        }

        impl<T: Send + Sync + 'static> Drop for Leave<'_, T> {
            fn drop(&mut self) {
                SWITCH_DEPTH.with(|depth| depth.set(depth.get() - 1));
                if !self.has_read {
                    // The read panicked, as it does on a cycle: a switch that selected itself,
                    // or a value computed from itself, would keep itself alive through the value
                    // that selects it. The selection is selected again at the next read.
                    self.switch.selected.node.forget();
                }
            }
        }

        let depth = SWITCH_DEPTH.with(|depth| depth.replace(depth.get() + 1));
        let mut leave = Leave {
            switch: self,
            has_read: false,
        };
        if depth >= MAX_SWITCH_DEPTH {
            panic!(
                "a switched value was read while it was being read: it selects itself, or more \
                 than {MAX_SWITCH_DEPTH} switches select each other in a row"
            );
        }
        let value = read_selected();
        leave.has_read = true;
        value
    }

    // The version of this switch while it shows `selected` at `version`: a new one when either
    // changes. Passing the version of the selected value through would be the same version for
    // different values, when two values have the same versions, such as two sources signalled
    // by one `Shared` value.
    fn version_of(&self, selected: &Derived<T>, version: Version) -> Version {
        let mut shown = self.shown.lock();
        let identity = selected.node.identity().addr();
        if let Some(shown) = &*shown
            && shown.identity == identity
            && shown.selected_version == version
        {
            return shown.version;
        }
        let new = Version::new();
        *shown = Some(Shown {
            _selected: Arc::downgrade(&selected.node),
            identity,
            selected_version: version,
            version: new,
        });
        new
    }
}

impl<T: Send + Sync + 'static> Node<T> for Switch<T> {
    fn version(&self, read: &Read) -> Version {
        self.memo.version(read, || {
            let selected = Held::new(self.selected.node.snapshot(read).value, read);
            let version = self.in_selected_value(|| selected.node.version(read));
            self.version_of(&selected, version)
        })
    }

    fn snapshot(&self, read: &Read) -> Snapshot<T> {
        self.memo.snapshot(read, || {
            // If the selection changed since, this may be the last holder of the selected value.
            let selected = Held::new(self.selected.node.snapshot(read).value, read);
            let snapshot = self.in_selected_value(|| selected.node.snapshot(read));
            Snapshot {
                version: self.version_of(&selected, snapshot.version),
                value: snapshot.value,
            }
        })
    }
}

thread_local! {
    // How many switches this thread is reading, each selected by the previous one.
    static SWITCH_DEPTH: Cell<u32> = const { Cell::new(0) };
}

// How many switches can select each other in a row. More is taken for a switch that leads back
// to itself through switches only: unlike a computed value, a switch has no lock to stop it.
const MAX_SWITCH_DEPTH: u32 = 100;

/// A value following another, that keeps its version while the other one changes to equal
/// values.
struct Dedup<T> {
    source: Derived<T>,
    cache: Lock<Cache<Version, T>>,
}

impl<T: PartialEq + Send + Sync + 'static> Node<T> for Dedup<T> {
    fn version(&self, read: &Read) -> Version {
        self.snapshot(read).version
    }

    fn snapshot(&self, read: &Read) -> Snapshot<T> {
        let mut cache = self.cache.lock();
        if cache.checked != Some(read.id) {
            // Unused if the value is equal to the current one: it may then be the last holder of
            // that value, if the source changed since.
            let source = Held::new(self.source.node.snapshot(read), read);
            read.discard(cache.follow_value(&source));
            cache.checked = Some(read.id);
        }
        cache.snapshot(|| unreachable!("a checked value is known"))
    }
}

impl<I, T, F> Node<T> for Computed<I, T, F>
where
    I: Inputs,
    T: Send + Sync + 'static,
    F: Fn(&I::Snapshots) -> T + Send + Sync,
{
    fn version(&self, read: &Read) -> Version {
        let mut cache = self.cache.lock();
        if cache.checked != Some(read.id) {
            read.discard(cache.follow(self.inputs.versions(read)));
            cache.checked = Some(read.id);
        }
        cache.version
    }

    fn snapshot(&self, read: &Read) -> Snapshot<T> {
        let mut cache = self.cache.lock();
        if cache.checked == Some(read.id)
            && let Some(value) = &cache.value
        {
            return Snapshot {
                value: Arc::clone(value),
                version: cache.version,
            };
        }
        // If an input changed since, or comes from a `Source`, this may be the last holder of its
        // value, whose destructor may read this derived value, or a value computed from it.
        let inputs = Held::new(self.inputs.snapshots(read), read);
        read.discard(cache.follow(I::versions_of(&inputs)));
        cache.checked = Some(read.id);
        cache.snapshot(|| in_derived_function(|| (self.f)(&inputs)))
    }

    fn forget(&self) {
        // Declared before the cache, to be dropped after it is unlocked.
        let _forgotten;
        // Another thread reading it may wait for this one: rather than waiting for it, keep it.
        let Some(mut cache) = self.cache.try_lock() else {
            return;
        };
        cache.inputs = None;
        cache.checked = None;
        _forgotten = cache.value.take();
    }
}

/// A read-only value that views can follow: computed from other values, or a read-only handle
/// on a [`Shared`] one.
///
/// Cloning it gives another handle to the same value, sharing the computed result, except for a
/// [`from_fn`](Self::from_fn) value, whose function runs at each read.
///
/// # Conversions
///
/// Views that follow a value, such as [`TextView::live`](crate::views::TextView::live), take
/// anything that converts into a `Derived`:
///
/// * a `Derived` value, or a reference to one;
/// * a [`Shared`] value, or a reference to one: the result follows it, with the same versions;
/// * a closure returning the value, called at each read (see [`from_fn`](Self::from_fn)). It
///   only shows a change at the next refresh of the screen, unless the change is to a `Shared`
///   value that it reads.
///
/// A closure that returns another type than the one that the view shows doesn't convert: the
/// compiler expects the closure to return that type, as required for `Derived<T>` to implement
/// `From<{closure}>`. Convert the result in the closure instead.
///
/// ```rust,compile_fail,E0271
/// use cursive_core::utils::shared::Derived;
///
/// fn follow<S>(source: S) -> Derived<f64>
/// where
///     S: Into<Derived<f64>>,
/// {
///     source.into()
/// }
///
/// // Expected to return `f64`: `|| f64::from(1_u32)` would do.
/// follow(|| 1_u32);
/// ```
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
    pub(crate) fn snapshot(&self) -> Snapshot<T> {
        self.node.snapshot(&Read::start())
    }

    /// Returns the current version.
    ///
    /// This only reads the versions of its sources, and runs no function, except the one of the
    /// value that a [`dedup`](Self::dedup) follows, the one selecting the value that a
    /// [`switch`](Self::switch) follows, and the one of a [`from_fn`](Self::from_fn): their
    /// versions depend on those values.
    pub fn version(&self) -> Version {
        self.node.version(&Read::start())
    }

    /// Returns a value computed from this one by `f`.
    ///
    /// `f` runs when the result is read, and only if this value changed since the last time.
    /// Each run gives a new version, even if its result is equal to the previous one (see
    /// [`dedup`](Self::dedup)).
    ///
    /// `f` must only use its argument: the result doesn't follow other values that it would
    /// read, and keeps showing what it computed from them. Using a `Shared` value in `f`,
    /// directly or through a derived one, panics in debug builds: use [`map2`](Self::map2) or
    /// [`zip`](Self::zip) to follow several values, or [`switch`](Self::switch) to follow a value
    /// selected by this one. The check skips the values created by the function of a derived
    /// value, which are parts of its result, such as the content of a view that it builds: `f`
    /// can read them through its argument.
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
    /// let count = items.map(Vec::len).dedup();
    /// let label = count.map(|n| format!("{n} items"));
    ///
    /// let before = label.version();
    /// items.set(vec!["c", "d"]);
    /// // Still 2 items: `label` doesn't compute again.
    /// assert_eq!(label.version(), before);
    /// ```
    pub fn dedup(&self) -> Derived<T>
    where
        T: PartialEq,
    {
        Derived {
            node: Arc::new(Dedup {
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
    /// The result is the selected value as it is. It gets a new version when the selected value
    /// changes, or when `f` selects another value: selecting a value again after another one
    /// gives a new version, even if it didn't change. A new selection of the same value keeps
    /// the version. Like for [`map`](Self::map), `f` must only use its argument: it selects a
    /// value without reading it.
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
    /// Through switches only, the read panics once 100 switches selected each other in a row,
    /// which it also does without any cycle.
    ///
    /// # Deadlocks
    ///
    /// Two threads can wait for each other when values computed from two switches select each
    /// other in turn, while both threads read them: see [Locks](self#locks).
    pub fn switch<U, D, F>(&self, f: F) -> Derived<U>
    where
        U: Send + Sync + 'static,
        D: Into<Derived<U>>,
        F: Fn(&T) -> D + Send + Sync + 'static,
    {
        Derived {
            node: Arc::new(Switch::new(self.map(move |value| f(value).into()))),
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
            node: Arc::new(External {
                source,
                origin: Origin::current(),
                memo: Memo::new(),
            }),
        }
    }

    /// Returns a value that `f` gives at each read.
    ///
    /// `f` runs once per read of the result, or of a value derived from it, including for
    /// [`version`](Self::version): a read reaching it through several paths sees one result. A
    /// read made in `f`, or on another thread, is a read of its own. The result is dropped when
    /// the outermost read on its thread ends, unless what reads it keeps it: a result read in the
    /// function of another `from_fn` value lives until the read that runs that function ends,
    /// even if the function drops it. Each run gives a new version, even if the result is equal
    /// to the previous one: use [`dedup`](Self::dedup) to keep the version of an equal result.
    ///
    /// A closure converts into the same value: views that take an `Into<Derived<T>>`, such as
    /// [`TextView::live`](crate::views::TextView::live), take a closure as well.
    ///
    /// Unlike the function of [`map`](Self::map), `f` can read [`Shared`] and `Derived` values.
    /// A view following the result refreshes the screen when one of those changes. Other state
    /// that it reads, such as an atomic or a mutex, only shows at the next refresh: after an
    /// event, or at each frame with [`Cursive::set_fps`](crate::Cursive::set_fps).
    ///
    /// `f` must be fast: views read the result while laying out or drawing, on the UI thread.
    ///
    /// A value derived from the result, such as its [`map`](Self::map), stays locked while `f`
    /// runs. If the functions of two `from_fn` values read values derived from each other, two
    /// threads reading them at the same time can wait for each other: see [Locks](self#locks).
    ///
    /// # Panics
    ///
    /// Reading the result panics if `f` reads it. Its result must not read it when dropped
    /// either: that panics when the read that gave the result drops it, and otherwise makes each
    /// drop give another result to drop, forever.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cursive_core::utils::shared::{Derived, Shared};
    /// use std::sync::Arc;
    /// use std::sync::atomic::{AtomicUsize, Ordering};
    ///
    /// let done = Shared::new(3);
    /// let total = Arc::new(AtomicUsize::new(10));
    /// let status = Derived::from_fn({
    ///     let (done, total) = (done.clone(), Arc::clone(&total));
    ///     move || format!("{}/{}", done.get(), total.load(Ordering::Relaxed))
    /// });
    /// assert_eq!(*status.get(), "3/10");
    ///
    /// total.store(12, Ordering::Relaxed);
    /// assert_eq!(*status.get(), "3/12");
    /// ```
    pub fn from_fn<F>(f: F) -> Self
    where
        F: Fn() -> T + Send + Sync + 'static,
    {
        Derived {
            node: Arc::new(FromFn {
                f,
                id: FromFnId::new(),
                origin: Origin::current(),
            }),
        }
    }

    /// Returns a value made of several others, to compute a value from all of them with
    /// [`map`](Self::map).
    ///
    /// `sources` is a tuple of 2 to 8 values that convert into `Derived` values, such as
    /// [`Shared`] or `Derived` values or references to them. The result is a tuple of their
    /// values, as [`Arc`]s, and changes when any of them does.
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
        Z: Zip<T>,
    {
        sources.zip()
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

/// See [`Derived::from_fn`].
impl<T, F> From<F> for Derived<T>
where
    T: Send + Sync + 'static,
    F: Fn() -> T + Send + Sync + 'static,
{
    fn from(f: F) -> Self {
        Derived::from_fn(f)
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
    use std::sync::{Barrier, mpsc};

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
    fn a_change_after_a_read_in_the_same_scope_marks_it_stale() {
        let shared = Shared::new(0);
        let Counted { notifier, calls } = counted_notifier();
        notifier.scope(|| shared.get());

        // Read in an earlier scope only: what this scope reads comes after the change.
        notifier.scope(|| shared.set(1));
        assert!(!notifier.take_stale());

        notifier.scope(|| {
            shared.get();
            shared.set(2);
        });
        assert!(notifier.take_stale());
        assert!(!notifier.take_stale());
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn a_change_in_a_scope_calls_the_other_notifiers_only() {
        let current = counted_notifier();
        let other = counted_notifier();
        let shared = Shared::new(1);
        other.notifier.scope(|| shared.get());
        current.notifier.scope(|| {
            shared.get();
            shared.set(2);
        });
        assert_eq!(current.calls.get(), 0);
        assert_eq!(other.calls.get(), 1);

        // It stays subscribed.
        shared.set(3);
        assert_eq!(current.calls.get(), 1);
    }

    #[test]
    fn reading_deep_diamonds_checks_each_value_once() {
        // Each level reaches the previous one through two paths: following every path would take
        // 2^64 checks, and never end.
        const LEVELS: usize = 64;
        const MODULUS: u64 = 1_000_003;

        let shared = Shared::new(1_u64);
        let mut value = Derived::from(&shared);
        for _ in 0..LEVELS {
            let doubled = value.map(|v| v * 2);
            value = value.map2(&doubled, |a, b| (a + b) % MODULUS);
        }

        value.version();
        value.get();
        shared.set(2);
        value.version();
        let expected = (0..LEVELS).fold(2, |v, _| v * 3 % MODULUS);
        assert_eq!(*value.get(), expected);
    }

    #[test]
    fn a_change_after_a_derived_read_in_the_same_scope_marks_it_stale() {
        let shared = Shared::new(1);
        let doubled = shared.map(|v| v * 2);
        // Reaches `shared` through two paths: the read checks it once.
        let sum = doubled.map2(&doubled, |a, b| a + b);
        let Counted { notifier, calls } = counted_notifier();
        notifier.scope(|| sum.get());

        // The next refresh reads it again, with nothing changed since.
        notifier.scope(|| {
            sum.get();
            shared.set(2);
        });
        assert!(notifier.take_stale());
        assert_eq!(calls.get(), 0);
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
    fn a_derived_function_can_build_views_holding_their_own_values() {
        let names = Shared::new(vec![String::from("Ada"), String::from("Grace")]);
        let labels = names.map(|names| {
            names
                .iter()
                .map(|name| crate::views::TextView::new("").content(name.clone()))
                .map(|view| view.get_content().source().to_owned())
                .collect::<Vec<_>>()
        });
        assert_eq!(*labels.get(), ["Ada", "Grace"]);
    }

    #[test]
    fn a_derived_function_can_read_the_values_of_its_argument() {
        // A view built by a derived value keeps its text in a `Shared` value.
        let name = Shared::new(String::from("Ada"));
        let view = name.map(|name| crate::views::TextView::new(name.clone()));
        let length = view.map(|view| view.get_content().source().len());
        assert_eq!(*length.get(), 3);
    }

    #[test]
    fn an_input_replaced_while_its_derived_value_computes_can_read_it_when_dropped() {
        // Reads a derived value when dropped.
        struct Input(Arc<Mutex<Option<Derived<u8>>>>);

        impl Drop for Input {
            fn drop(&mut self) {
                if let Some(derived) = self.0.lock().as_ref() {
                    derived.version();
                }
            }
        }

        // The input is replaced while `f` computes from it: the computation holds it last.
        fn replaced_while_computing(
            derive: impl FnOnce(&Shared<Input>, Box<dyn Fn() + Send + Sync>) -> Derived<u8>,
        ) {
            let slot: Arc<Mutex<Option<Derived<u8>>>> = Arc::default();
            let input = Shared::new(Input(Arc::clone(&slot)));
            let computing = Arc::new(std::sync::Barrier::new(2));
            let replaced = Arc::new(std::sync::Barrier::new(2));
            let derived = derive(&input, {
                let (computing, replaced) = (Arc::clone(&computing), Arc::clone(&replaced));
                Box::new(move || {
                    computing.wait();
                    replaced.wait();
                })
            });
            *slot.lock() = Some(derived.clone());
            let writer = std::thread::spawn({
                let (input, slot) = (input.clone(), Arc::clone(&slot));
                move || {
                    computing.wait();
                    input.set(Input(slot));
                    replaced.wait();
                }
            });
            derived.get();
            writer.join().unwrap();
            slot.lock().take();
        }

        replaced_while_computing(|input, wait| {
            input.map(move |_| {
                wait();
                0
            })
        });
        let other = Shared::new(0);
        replaced_while_computing(|input, wait| {
            input.map2(&other, move |_, _| {
                wait();
                0
            })
        });
    }

    #[test]
    fn an_input_replaced_while_computed_can_read_a_value_computed_from_it_when_dropped() {
        // Reads a derived value when dropped.
        struct Input(Arc<Mutex<Option<Derived<u64>>>>);

        impl Drop for Input {
            fn drop(&mut self) {
                let derived = self.0.lock().clone();
                if let Some(derived) = derived {
                    derived.version();
                }
            }
        }

        let slot: Arc<Mutex<Option<Derived<u64>>>> = Arc::default();
        let input = Shared::new(Input(Arc::clone(&slot)));
        let computing = Arc::new(std::sync::Barrier::new(2));
        let replaced = Arc::new(std::sync::Barrier::new(2));
        let derived = input.map({
            let (computing, replaced) = (Arc::clone(&computing), Arc::clone(&replaced));
            move |_| {
                computing.wait();
                replaced.wait();
                0_u64
            }
        });
        // Locked while it reads `derived`, which holds the replaced input last.
        let outer = derived.map(|v| *v);
        *slot.lock() = Some(outer.clone());
        let writer = std::thread::spawn({
            let (input, slot) = (input.clone(), Arc::clone(&slot));
            move || {
                computing.wait();
                input.set(Input(slot));
                replaced.wait();
            }
        });
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| *outer.get()));
        writer.join().unwrap();
        slot.lock().take();
        assert_eq!(read.ok(), Some(0));
    }

    #[test]
    fn an_input_read_before_another_one_panics_can_read_its_derived_value_when_dropped() {
        // Reads a derived value when dropped.
        struct Input(Arc<Mutex<Option<Derived<u8>>>>);

        impl Drop for Input {
            fn drop(&mut self) {
                if let Some(derived) = self.0.lock().as_ref() {
                    derived.version();
                }
            }
        }

        let slot: Arc<Mutex<Option<Derived<u8>>>> = Arc::default();
        let input = Shared::new(Input(Arc::clone(&slot)));
        let reading = Arc::new(std::sync::Barrier::new(2));
        let replaced = Arc::new(std::sync::Barrier::new(2));
        // Panics at its first computation, once `input` is replaced: the read then holds the
        // replaced value last.
        let failing = Shared::new(0).map({
            let (reading, replaced) = (Arc::clone(&reading), Arc::clone(&replaced));
            let is_first = std::sync::atomic::AtomicBool::new(true);
            move |_| {
                if is_first.swap(false, Ordering::SeqCst) {
                    reading.wait();
                    replaced.wait();
                    panic!("computing the second input");
                }
                0
            }
        });
        let derived = input.map2(&failing, |_, _| 0);
        *slot.lock() = Some(derived.clone());
        let writer = std::thread::spawn({
            let (input, slot) = (input.clone(), Arc::clone(&slot));
            move || {
                reading.wait();
                input.set(Input(slot));
                replaced.wait();
            }
        });
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| derived.get()));
        writer.join().unwrap();
        assert!(read.is_err());
        slot.lock().take();
    }

    #[test]
    fn an_outdated_result_of_a_source_can_read_the_value_derived_from_it_when_dropped() {
        let slot: Slot<ReadOnDrop> = Arc::default();
        let source = Shared::new(0);
        let results = source.map({
            let slot = Arc::clone(&slot);
            move |_| ReadOnDrop(Arc::clone(&slot))
        });
        // Computed from `results`: the outdated results read it when dropped.
        let derived = results.map(|result| ReadOnDrop(Arc::clone(&result.0)));
        *slot.lock() = Some(derived.clone());
        derived.get();

        source.set(1);
        derived.version();
        slot.lock().take();
    }

    #[test]
    #[should_panic(expected = "read while it was being computed")]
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
    fn a_source_value_replaced_while_computed_can_read_a_value_computed_from_it_when_dropped() {
        // Reads a derived value when dropped.
        struct Input(Arc<Mutex<Option<Derived<u64>>>>);

        impl Drop for Input {
            fn drop(&mut self) {
                let derived = self.0.lock().clone();
                if let Some(derived) = derived {
                    derived.version();
                }
            }
        }

        struct Following(Shared<Input>);

        impl Source<Input> for Following {
            fn version(&self) -> Version {
                self.0.version()
            }

            fn snapshot(&self) -> Snapshot<Input> {
                self.0.snapshot()
            }
        }

        let slot: Arc<Mutex<Option<Derived<u64>>>> = Arc::default();
        let input = Shared::new(Input(Arc::clone(&slot)));
        let source = Derived::from_source(Following(input.clone()));
        let computing = Arc::new(std::sync::Barrier::new(2));
        let replaced = Arc::new(std::sync::Barrier::new(2));
        let derived = source.map({
            let (computing, replaced) = (Arc::clone(&computing), Arc::clone(&replaced));
            move |_| {
                computing.wait();
                replaced.wait();
                0_u64
            }
        });
        let outer = derived.map(|v| *v);
        *slot.lock() = Some(outer.clone());
        // Replaces the value, and the one that the source remembers: `derived` then holds the
        // first one last.
        let writer = std::thread::spawn({
            let (source, slot) = (source.clone(), Arc::clone(&slot));
            move || {
                computing.wait();
                input.set(Input(slot));
                source.get();
                replaced.wait();
            }
        });
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| *outer.get()));
        writer.join().unwrap();
        slot.lock().take();
        assert_eq!(read.ok(), Some(0));
    }

    #[test]
    fn a_source_read_by_two_values_is_read_once_per_read() {
        let reads = Calls::default();
        let source = Derived::from_source(CountedReads {
            shared: Shared::new(1),
            reads: reads.clone(),
        });
        let both = source
            .map(|v| v + 1)
            .map2(source.map(|v| v * 2), |a, b| a + b);
        both.get();
        assert_eq!(reads.get(), 1);
        both.version();
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn reading_a_diamond_reads_its_source_once_per_read() {
        let reads = Calls::default();
        let source = Shared::new(1);
        let counted = Derived::from_source(CountedReads {
            shared: source.clone(),
            reads: reads.clone(),
        });
        // Each level reaches the previous one through two paths, and every path leads to the
        // source.
        let mut value = counted.map(|v| *v);
        for _ in 0..20 {
            let doubled = value.map(|v| v * 2);
            value = value.map2(&doubled, |a, b| (a + b) % 1_000_003);
        }

        value.get();
        assert_eq!(reads.get(), 1);
        value.version();
        assert_eq!(reads.get(), 2);

        source.set(2);
        assert_eq!(*value.get(), 3_u64.pow(20) * 2 % 1_000_003);
        assert_eq!(reads.get(), 3);
    }

    #[test]
    fn reading_a_deduped_value_through_two_paths_reads_its_source_once() {
        let reads = Calls::default();
        let deduped = Derived::from_source(CountedReads {
            shared: Shared::new(1),
            reads: reads.clone(),
        })
        .dedup();
        let both = deduped.map2(deduped.map(|v| v * 2), |a, b| a + b);
        assert_eq!(*both.get(), 3);
        assert_eq!(reads.get(), 1);
        both.version();
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn a_version_read_through_a_map_and_a_dedup_reads_a_source_once_with_each_method() {
        let reads = Calls::default();
        let source = Derived::from_source(CountedReads {
            shared: Shared::new(1),
            reads: reads.clone(),
        });
        let both = source.map(|v| v + 1).map2(source.dedup(), |a, b| a + b);
        both.get();
        assert_eq!(reads.get(), 1);
        // The map asks for the version, and the dedup for the value.
        both.version();
        assert_eq!(reads.get(), 3);
    }

    #[test]
    fn one_read_sees_one_value_of_a_deduped_value() {
        let shared = Shared::new(1);
        let deduped = Derived::from(&shared).dedup();
        let reading = Arc::new(std::sync::Barrier::new(2));
        let changed = Arc::new(std::sync::Barrier::new(2));
        // Lets another thread change the value between the two reads of `deduped`.
        let first = deduped.map({
            let (reading, changed) = (Arc::clone(&reading), Arc::clone(&changed));
            move |v| {
                reading.wait();
                changed.wait();
                *v
            }
        });
        let both = first.map2(deduped.map(|v| *v), |a, b| (*a, *b));
        let writer = std::thread::spawn(move || {
            reading.wait();
            shared.set(2);
            changed.wait();
        });
        assert_eq!(*both.get(), (1, 1));
        writer.join().unwrap();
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
            if *last.value != count {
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
    #[cfg(debug_assertions)]
    #[should_panic(expected = "used in the function of a derived value")]
    fn a_derived_function_reading_a_value_from_a_source_panics() {
        // Reads no `Shared` value, which would check it.
        let count = counted(&Arc::new(AtomicU64::new(3)));
        let label = Shared::new("items").map(move |unit| format!("{} {unit}", count.get()));
        label.get();
    }

    #[test]
    fn a_deduped_value_keeps_its_version_on_an_equal_result() {
        let calls = Calls::default();
        let items = Shared::new(vec![1, 2, 3]);
        let count = items.map(Vec::len).dedup();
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
        let deduped = Derived::from(&shared).dedup();
        let before = deduped.snapshot();

        shared.set(String::from("idle"));
        assert_eq!(deduped.version(), before.version());
        shared.set(String::from("busy"));
        assert_eq!(*deduped.get(), "busy");
    }

    #[test]
    fn an_outdated_value_of_a_deduped_value_can_read_it_when_dropped() {
        // Reads the deduped value when dropped.
        struct Reader {
            id: u32,
            slot: Slot<Reader>,
        }

        impl PartialEq for Reader {
            fn eq(&self, other: &Self) -> bool {
                self.id == other.id
            }
        }

        impl Drop for Reader {
            fn drop(&mut self) {
                if let Some(deduped) = self.slot.lock().as_ref() {
                    deduped.version();
                }
            }
        }

        let slot: Slot<Reader> = Arc::default();
        let reader = |id| Reader {
            id,
            slot: Arc::clone(&slot),
        };
        let shared = Shared::new(reader(0));
        let deduped = Derived::from(&shared).dedup();
        *slot.lock() = Some(deduped.clone());
        deduped.get();

        // Then only `deduped` holds the value that it replaces.
        shared.set(reader(1));
        deduped.version();
        slot.lock().take();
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
            .dedup();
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
    fn an_equal_value_replaced_while_compared_can_read_a_derived_value_when_dropped() {
        // Equal to any other; reads `slot` when dropped, and runs `on_eq` at each comparison.
        struct Input {
            slot: Slot<u8>,
            on_eq: Arc<dyn Fn() + Send + Sync>,
        }

        impl PartialEq for Input {
            fn eq(&self, _: &Self) -> bool {
                (self.on_eq)();
                true
            }
        }

        impl Drop for Input {
            fn drop(&mut self) {
                if let Some(derived) = self.slot.lock().as_ref() {
                    derived.version();
                }
            }
        }

        let slot: Slot<u8> = Arc::default();
        let comparing = Arc::new(std::sync::Barrier::new(2));
        let replaced = Arc::new(std::sync::Barrier::new(2));
        let on_eq: Arc<dyn Fn() + Send + Sync> = Arc::new({
            let (comparing, replaced) = (Arc::clone(&comparing), Arc::clone(&replaced));
            let is_first = AtomicBool::new(true);
            move || {
                if is_first.swap(false, Ordering::SeqCst) {
                    comparing.wait();
                    replaced.wait();
                }
            }
        });
        let input = || Input {
            slot: Arc::clone(&slot),
            on_eq: Arc::clone(&on_eq),
        };
        let shared = Shared::new(input());
        let derived = Derived::from(&shared).dedup().map(|_| 0);
        derived.get();
        *slot.lock() = Some(derived.clone());
        // Compared with the first one, and replaced meanwhile: the comparison holds it last.
        shared.set(input());
        let writer = std::thread::spawn({
            let (shared, last) = (shared.clone(), input());
            move || {
                comparing.wait();
                shared.set(last);
                replaced.wait();
            }
        });
        derived.get();
        writer.join().unwrap();
        slot.lock().take();
    }

    #[test]
    fn an_equal_value_can_read_its_deduped_value_when_dropped() {
        let slot: Slot<ReadsOnceOnDrop> = Arc::default();
        let shared = Shared::new(());
        let deduped = Derived::from_source(NewAtEachRead {
            shared: shared.clone(),
            slot: Arc::clone(&slot),
        })
        .dedup();
        deduped.get();
        *slot.lock() = Some(deduped.clone());

        // The source keeps the value that it gave until its next read, which drops it.
        for _ in 0..2 {
            shared.set(());
            deduped.get();
        }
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
        assert!(before.value.is_empty());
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
        let fallback = Derived::from(Shared::new(0));
        let selected: Shared<Option<Derived<i32>>> = Shared::new(None);
        let shown =
            selected.switch(move |selected| selected.clone().unwrap_or_else(|| fallback.clone()));
        shown.get();
        selected.set(Some(shown.clone()));
        shown.get();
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

    #[test]
    fn a_switch_that_selected_itself_is_freed_once_dropped() {
        let token = Arc::new(());
        let selection: Shared<Option<Derived<i32>>> = Shared::new(None);
        let shown = selection.switch({
            let token = Arc::clone(&token);
            let leaf = Derived::from(Shared::new(1));
            move |selected| {
                let _ = &token;
                selected.clone().unwrap_or_else(|| leaf.clone())
            }
        });
        selection.set(Some(shown.clone()));
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| shown.version()));
        assert!(read.is_err());

        selection.set(None);
        drop(selection);
        drop(shown);
        assert_eq!(Arc::strong_count(&token), 1, "the switch leaked");
    }

    #[test]
    fn a_switch_that_selected_a_value_computed_from_itself_is_freed_once_dropped() {
        let token = Arc::new(());
        let selection: Shared<Option<Derived<i32>>> = Shared::new(None);
        let shown = selection.switch({
            let token = Arc::clone(&token);
            let leaf = Derived::from(Shared::new(1));
            move |selected| {
                let _ = &token;
                selected.clone().unwrap_or_else(|| leaf.clone())
            }
        });
        // Panics at the re-entry check of the map, before the depth limit of the switch.
        selection.set(Some(shown.map(|v| *v)));
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| shown.version()));
        assert!(read.is_err());

        selection.set(None);
        drop(selection);
        drop(shown);
        assert_eq!(Arc::strong_count(&token), 1, "the switch leaked");
    }

    #[test]
    fn a_selection_replaced_while_the_switch_reads_it_can_read_the_switch_when_dropped() {
        // Reads a derived value when dropped.
        struct ReadsOnDrop(Arc<Mutex<Option<Derived<u64>>>>);

        impl Drop for ReadsOnDrop {
            fn drop(&mut self) {
                let derived = self.0.lock().clone();
                if let Some(derived) = derived {
                    derived.version();
                }
            }
        }

        let slot: Arc<Mutex<Option<Derived<u64>>>> = Arc::default();
        let source = Shared::new(7_u64);
        let selection = Shared::new(0_u32);
        let computing = Arc::new(std::sync::Barrier::new(2));
        let replaced = Arc::new(std::sync::Barrier::new(2));
        // Each selection holds a value that reads `label` when dropped, and the first one waits
        // for the selection to be replaced while it computes.
        let shown = selection.switch({
            let (slot, source) = (Arc::clone(&slot), source.clone());
            let (computing, replaced) = (Arc::clone(&computing), Arc::clone(&replaced));
            move |&i| {
                let guard = ReadsOnDrop(Arc::clone(&slot));
                let (computing, replaced) = (Arc::clone(&computing), Arc::clone(&replaced));
                source.map(move |v| {
                    let _ = &guard;
                    if i == 0 {
                        computing.wait();
                        replaced.wait();
                    }
                    *v
                })
            }
        });
        let label = shown.map(|v| *v);
        *slot.lock() = Some(label.clone());
        let writer = std::thread::spawn({
            let (selection, shown) = (selection.clone(), shown.clone());
            move || {
                computing.wait();
                selection.set(1);
                shown.version();
                replaced.wait();
            }
        });
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| *label.get()));
        writer.join().unwrap();
        slot.lock().take();
        assert_eq!(read.ok(), Some(7));
    }

    #[test]
    fn a_source_shown_by_a_switch_on_two_paths_is_read_once_per_read() {
        let reads = Calls::default();
        let source = Derived::from_source(CountedReads {
            shared: Shared::new(1),
            reads: reads.clone(),
        });
        let shown = Shared::new(()).switch(move |()| source.clone());
        let both = shown
            .map(|v| v + 1)
            .map2(shown.map(|v| v * 2), |a, b| a + b);
        both.get();
        assert_eq!(reads.get(), 1);
    }

    #[test]
    fn one_read_sees_one_value_of_a_switched_value() {
        let shared = Shared::new(1);
        let shown = Shared::new(()).switch({
            let selected = Derived::from(&shared);
            move |()| selected.clone()
        });
        let reading = Arc::new(std::sync::Barrier::new(2));
        let changed = Arc::new(std::sync::Barrier::new(2));
        // Lets another thread change the selected value between the two reads of `shown`.
        let first = shown.map({
            let (reading, changed) = (Arc::clone(&reading), Arc::clone(&changed));
            move |v| {
                reading.wait();
                changed.wait();
                *v
            }
        });
        let both = first.map2(shown.map(|v| *v), |a, b| (*a, *b));
        let writer = std::thread::spawn(move || {
            reading.wait();
            shared.set(2);
            changed.wait();
        });
        assert_eq!(*both.get(), (1, 1));
        writer.join().unwrap();
    }

    #[test]
    fn switches_can_be_read_again_once_a_cycle_panicked() {
        let leaf = Derived::from(Shared::new(1));
        let selection: Shared<Option<Derived<i32>>> = Shared::new(None);
        let shown = selection.switch({
            let leaf = leaf.clone();
            move |selected| selected.clone().unwrap_or_else(|| leaf.clone())
        });
        selection.set(Some(shown.clone()));
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| shown.version()));
        assert!(read.is_err());

        selection.set(None);
        assert_eq!(*shown.get(), 1);
    }

    #[test]
    #[should_panic(expected = "it selects itself")]
    fn switched_values_selecting_each_other_panic() {
        let leaf = Derived::from(Shared::new(1));
        let selections: [Shared<Option<Derived<i32>>>; 2] = Default::default();
        let [first, second] = selections.clone().map(|selection| {
            let leaf = leaf.clone();
            selection.switch(move |selected| selected.clone().unwrap_or_else(|| leaf.clone()))
        });
        selections[1].set(Some(first.clone()));
        selections[0].set(Some(second));
        first.version();
    }

    #[test]
    fn a_new_selection_of_the_same_value_keeps_its_version() {
        let items = [Shared::new("a"), Shared::new("b")];
        let selection = Shared::new(0);
        // Two selections for each item.
        let shown = selection.switch({
            let items = items.clone();
            move |&i| items[i / 2].clone()
        });
        let first = shown.version();

        selection.set(1);
        assert_eq!(shown.version(), first);
        selection.set(2);
        assert_ne!(shown.version(), first);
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

    // One field of a device whose changes are signalled through a single `Shared<()>`, for all
    // the fields: the version is the one of that `Shared` value, read first.
    struct DeviceField {
        updated: Shared<()>,
        value: Arc<Mutex<Arc<i32>>>,
    }

    impl Source<i32> for DeviceField {
        fn version(&self) -> Version {
            self.updated.version()
        }

        fn snapshot(&self) -> Snapshot<i32> {
            let version = self.updated.version();
            Snapshot::new(Arc::clone(&self.value.lock()), version)
        }
    }

    #[test]
    fn a_switch_between_sources_with_the_same_versions_follows_the_selection() {
        let updated = Shared::new(());
        let temperature = Derived::from_source(DeviceField {
            updated: updated.clone(),
            value: Arc::new(Mutex::new(Arc::new(20))),
        });
        let humidity = Derived::from_source(DeviceField {
            updated: updated.clone(),
            value: Arc::new(Mutex::new(Arc::new(60))),
        });
        let selected = Shared::new(0);
        let shown = selected.switch(move |&i| {
            if i == 0 {
                temperature.clone()
            } else {
                humidity.clone()
            }
        });
        let label = shown.map(|v| format!("{v}"));
        assert_eq!(*label.get(), "20");
        let before = shown.version();

        selected.set(1);
        assert_ne!(shown.version(), before);
        assert_eq!(*label.get(), "60");
    }

    // Reads the value in its slot when dropped.
    struct ReadsOnDrop(Slot<i32>);
    impl Drop for ReadsOnDrop {
        fn drop(&mut self) {
            if let Some(derived) = self.0.lock().clone() {
                derived.version();
            }
        }
    }
    // A source giving a new value at each read, which only the reader owns.
    struct FreshValues(Slot<i32>);
    impl Source<ReadsOnDrop> for FreshValues {
        fn version(&self) -> Version {
            Version::new()
        }
        fn snapshot(&self) -> Snapshot<ReadsOnDrop> {
            Snapshot::new(Arc::new(ReadsOnDrop(Arc::clone(&self.0))), Version::new())
        }
    }

    #[test]
    fn an_input_reading_the_computed_value_when_dropped_is_dropped_once_unlocked() {
        let slot: Slot<i32> = Arc::default();
        let mapped = Derived::from_source(FreshValues(Arc::clone(&slot))).map(|_| 1);
        *slot.lock() = Some(mapped.clone());
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| *mapped.get()));
        slot.lock().take();
        assert_eq!(read.ok(), Some(1));
    }

    #[test]
    fn a_function_value_runs_once_per_read() {
        let calls = Calls::default();
        let value = Derived::from_fn({
            let calls = calls.clone();
            move || calls.count()
        });
        // Reaches `value` through two paths.
        let both = value.map2(value.map(|()| ()), |(), ()| ());

        both.get();
        assert_eq!(calls.get(), 1);
        both.version();
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn values_derived_from_a_function_follow_it_at_each_read() {
        let count = Arc::new(AtomicU64::new(1));
        let value = Derived::from_fn({
            let count = Arc::clone(&count);
            move || count.load(Ordering::SeqCst)
        });
        let doubled = value.map(|count| count * 2);
        assert_eq!(*doubled.get(), 2);
        let before = value.version();

        count.store(2, Ordering::SeqCst);
        assert_eq!(*doubled.get(), 4);
        assert_ne!(value.version(), before);
    }

    #[test]
    fn a_function_value_can_read_other_values() {
        let shared = Shared::new(1);
        let doubled = shared.map(|v| v * 2);
        let sum = Derived::from_fn({
            let (shared, doubled) = (shared.clone(), doubled.clone());
            move || *shared.get() + *doubled.get()
        });
        let label = sum.map(|sum| format!("{sum}"));
        assert_eq!(*label.get(), "3");

        shared.set(2);
        assert_eq!(*label.get(), "6");
    }

    #[test]
    fn a_function_value_subscribes_the_screen_to_what_it_reads() {
        let Counted { notifier, calls } = counted_notifier();
        let shared = Shared::new(1);
        let label = Derived::from_fn({
            let shared = shared.clone();
            move || format!("{}", shared.get())
        });
        // Read once outside of any scope first, as before the event loop starts.
        label.get();
        notifier.scope(|| label.get());

        shared.set(2);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "used in the function of a derived value")]
    fn a_derived_function_reading_a_function_value_panics() {
        // Reads no `Shared` value, which would check it.
        let count = Derived::from_fn(|| 3);
        let label = Shared::new("items").map(move |unit| format!("{} {unit}", count.get()));
        label.get();
    }

    #[test]
    #[should_panic(expected = "read by its own function")]
    fn a_function_value_reading_itself_panics() {
        let slot: Slot<i32> = Arc::default();
        let value = Derived::from_fn({
            let slot = Arc::clone(&slot);
            move || slot.lock().as_ref().map_or(0, |value| *value.get())
        });
        *slot.lock() = Some(value.clone());
        value.get();
    }

    #[test]
    fn a_function_value_gives_one_result_per_read_when_its_function_reads_it() {
        let calls = Calls::default();
        let value = Derived::from_fn({
            let calls = calls.clone();
            move || {
                calls.count();
                calls.get()
            }
        });
        // Another function value, reading the first one.
        let next = Derived::from_fn({
            let value = value.clone();
            move || *value.get() + 1
        });
        // Reaches `value` directly, then through `next`, then through a map.
        let all = value.map2(next.map2(value.map(|v| *v), |_, v| *v), |a, b| [*a, *b]);
        let [direct, mapped] = *all.get();
        assert_eq!(direct, mapped);
        // Once for this read, once for the read in `next`.
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn a_function_value_gives_one_result_per_read_when_another_thread_reads_it() {
        let calls = Calls::default();
        let value = Derived::from_fn({
            let calls = calls.clone();
            move || {
                calls.count();
                calls.get()
            }
        });
        let (paused, resume) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
        let is_first = AtomicBool::new(true);
        // Lets another thread read `value` in the middle of this read, once.
        let pause = Derived::from_fn({
            let (paused, resume) = (Arc::clone(&paused), Arc::clone(&resume));
            move || {
                if is_first.swap(false, Ordering::SeqCst) {
                    paused.wait();
                    resume.wait();
                }
            }
        });
        let other = std::thread::spawn({
            let value = value.clone();
            move || {
                paused.wait();
                value.get();
                resume.wait();
            }
        });
        // Reaches `value` directly, then through `pause`, then through a map.
        let both = value.map2(pause.map2(value.map(|v| *v), |(), v| *v), |a, b| [*a, *b]);
        let [direct, mapped] = *both.get();
        other.join().unwrap();
        assert_eq!(direct, mapped);
    }

    // How long a test waits for another thread, which may have panicked.
    const THREAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

    #[test]
    fn function_values_reading_each_other_on_two_threads_dont_wait_for_each_other() {
        // `first` reads `second` on one thread, and `second` reads `first` on the other: neither
        // read reads a value twice.
        let reading = Arc::new(Barrier::new(2));
        let reads_other = |name: &'static str, other: &Slot<u64>, own: u64| {
            let (reading, other) = (Arc::clone(&reading), Arc::clone(other));
            Derived::from_fn(move || {
                if std::thread::current().name() != Some(name) {
                    return own;
                }
                reading.wait();
                let other = other.lock().clone().unwrap();
                *other.get()
            })
        };
        let (first_slot, second_slot): (Slot<u64>, Slot<u64>) = Default::default();
        let first = reads_other("first", &second_slot, 1);
        let second = reads_other("second", &first_slot, 2);
        *first_slot.lock() = Some(first.clone());
        *second_slot.lock() = Some(second.clone());

        let (done, finished) = mpsc::channel();
        for (name, value) in [("first", first), ("second", second)] {
            let done = done.clone();
            std::thread::Builder::new()
                .name(name.into())
                .spawn(move || done.send(*value.get()).unwrap())
                .unwrap();
        }
        let mut read: Vec<u64> = (0..2)
            .map(|_| finished.recv_timeout(THREAD_TIMEOUT).expect("deadlock"))
            .collect();
        read.sort();
        assert_eq!(read, [1, 2]);
    }

    #[test]
    fn a_function_value_keeps_no_result_once_read() {
        let value = Derived::from_fn(|| String::from("text"));
        let text = value.get();
        assert_eq!(Arc::strong_count(&text), 1);
    }

    // A result of a function value that reads it when dropped.
    struct ReadsItsValue(Slot<ReadsItsValue>);

    impl Drop for ReadsItsValue {
        fn drop(&mut self) {
            if let Some(value) = self.0.lock().clone() {
                value.get();
            }
        }
    }

    #[test]
    fn a_function_value_whose_result_reads_it_when_dropped_panics() {
        let (done, finished) = mpsc::channel();
        // A thread of its own: the test fails rather than hangs if the read never ends.
        std::thread::spawn(move || {
            let slot: Slot<ReadsItsValue> = Arc::default();
            let value = Derived::from_fn({
                let slot = Arc::clone(&slot);
                move || ReadsItsValue(Arc::clone(&slot))
            });
            // Only the read keeps the result: it drops it when it ends.
            let mapped = value.map(|_| ());
            *slot.lock() = Some(value);
            let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mapped.get()));
            slot.lock().take();
            done.send(read.is_err()).unwrap();
        });
        assert_eq!(finished.recv_timeout(THREAD_TIMEOUT), Ok(true));
    }

    #[test]
    fn a_function_value_whose_result_reads_it_after_another_one_when_dropped_panics() {
        // When dropped, reads another function value, whose read ends first, then its own value.
        struct ReadsOtherFirst {
            other: Derived<()>,
            slot: Slot<ReadsOtherFirst>,
        }

        impl Drop for ReadsOtherFirst {
            fn drop(&mut self) {
                self.other.get();
                if let Some(value) = self.slot.lock().clone() {
                    value.get();
                }
            }
        }

        let (done, finished) = mpsc::channel();
        // A thread of its own: the test fails rather than hangs if the read never ends.
        std::thread::spawn(move || {
            let slot: Slot<ReadsOtherFirst> = Arc::default();
            let other = Derived::from_fn(|| ());
            let value = Derived::from_fn({
                let slot = Arc::clone(&slot);
                move || ReadsOtherFirst {
                    other: other.clone(),
                    slot: Arc::clone(&slot),
                }
            });
            let mapped = value.map(|_| ());
            *slot.lock() = Some(value);
            let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mapped.get()));
            slot.lock().take();
            done.send(read.is_err()).unwrap();
        });
        assert_eq!(finished.recv_timeout(THREAD_TIMEOUT), Ok(true));
    }

    #[test]
    fn a_result_can_read_a_function_value_whose_result_was_dropped_first() {
        // Runs its function when dropped.
        struct OnDrop(Box<dyn Fn() + Send + Sync>);

        impl Drop for OnDrop {
            fn drop(&mut self) {
                (self.0)();
            }
        }

        let slot: Slot<OnDrop> = Arc::default();
        let second = Derived::from_fn({
            let slot = Arc::clone(&slot);
            move || {
                let slot = Arc::clone(&slot);
                OnDrop(Box::new(move || {
                    if let Some(first) = slot.lock().clone() {
                        first.get();
                    }
                }))
            }
        });
        let other = Shared::new(0).map(|v| *v);
        // Made last, and read last: the read drops its result first, and its destructor's read
        // of `other` ends while it is being dropped.
        let first = Derived::from_fn(move || {
            let other = other.clone();
            OnDrop(Box::new(move || drop(other.get())))
        });
        *slot.lock() = Some(first.clone());
        let both = second.map2(&first, |_, _| ());
        both.get();
        slot.lock().take();
    }

    #[test]
    fn a_function_value_can_be_read_again_once_its_function_panicked() {
        let is_first = AtomicBool::new(true);
        let failing = Derived::from_fn(move || {
            assert!(!is_first.swap(false, Ordering::SeqCst), "first run");
        });
        // Catches the panic in a read of its own, and reads the value again during that read.
        let reader = Derived::from_fn(move || {
            let first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| failing.get()));
            assert!(first.is_err());
            failing.get();
        });
        reader.get();
    }
}

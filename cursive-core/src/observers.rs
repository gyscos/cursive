//! Code that runs on the UI thread when a value changes: see [`Cursive::observe`].

use crate::Cursive;
use crate::utils::shared::{Derived, Notifier};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Identifies an observer added with [`Cursive::observe`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObserverId(u64);

impl ObserverId {
    // Unique across `Cursive` instances, so that an id never removes another instance's
    // observer after a `dump` and `restore`.
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        ObserverId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Runs the observer's function if its value changed since the last time.
type Check = dyn FnMut(&mut Cursive);

/// An observer, shared with `Cursive::run_observers` while it runs, so that it can remove
/// itself, or `Cursive::dump` move it, meanwhile.
pub(crate) struct Observer {
    check: RefCell<Box<Check>>,
    // Set when the observers ran while this one was running, further up the stack (in a nested
    // event loop): its value may have changed meanwhile.
    is_behind: Cell<bool>,
}

/// How a run of an observer went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Run {
    /// It checked its value, and ran its function if the value changed.
    UpToDate,
    /// It checked its value, but the observers ran while it was running: its value may have
    /// changed since.
    Behind,
    /// It was running already, further up the stack: that run returns `Behind`.
    Busy,
}

impl Observer {
    /// Runs the function of the observer if its value changed since the last time.
    pub(crate) fn run(&self, siv: &mut Cursive) -> Run {
        let Ok(mut check) = self.check.try_borrow_mut() else {
            self.is_behind.set(true);
            return Run::Busy;
        };
        check(siv);
        if self.is_behind.take() {
            Run::Behind
        } else {
            Run::UpToDate
        }
    }
}

struct Entry {
    id: ObserverId,
    observer: Rc<Observer>,
}

/// The observers of a `Cursive` instance.
pub(crate) struct Observers {
    // Sorted by id: ids grow with each observer added.
    entries: Vec<Entry>,
    // Set when a value that an observer read changed: see `take_changes`.
    changed: Arc<AtomicBool>,
    // Sets `changed`. Observers read their values in its scope.
    notifier: Arc<Notifier>,
}

impl Default for Observers {
    fn default() -> Self {
        let changed = Arc::new(AtomicBool::new(false));
        let notifier = Notifier::new({
            let changed = Arc::clone(&changed);
            move || changed.store(true, Ordering::Release)
        });
        Observers {
            entries: Vec::new(),
            changed,
            notifier,
        }
    }
}

impl Observers {
    /// Adds an observer running `f` with the value of `source` after each change.
    ///
    /// A change only sets a flag: see `take_changes` and `Cursive::run_observers`.
    pub(crate) fn add<T, F>(&mut self, source: Derived<T>, mut f: F) -> ObserverId
    where
        T: Send + Sync + 'static,
        F: FnMut(&mut Cursive, &T) + 'static,
    {
        let id = ObserverId::next();
        let notifier = Arc::clone(&self.notifier);
        let mut seen = notifier.scope(|| source.version());
        let check = move |siv: &mut Cursive| {
            // Subscribes again for the next change.
            let version = notifier.scope(|| source.version());
            if version == seen {
                return;
            }
            let snapshot = source.snapshot();
            seen = snapshot.version();
            f(siv, snapshot.value());
        };
        self.entries.push(Entry {
            id,
            observer: Rc::new(Observer {
                check: RefCell::new(Box::new(check)),
                is_behind: Cell::new(false),
            }),
        });
        id
    }

    /// Removes an observer. Does nothing if it was removed already.
    pub(crate) fn remove(&mut self, id: ObserverId) {
        self.entries.retain(|entry| entry.id != id);
    }

    /// Returns whether a value that an observer follows changed since the last call.
    pub(crate) fn take_changes(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }

    /// Makes the next `take_changes` return `true`.
    pub(crate) fn mark_changed(&self) {
        self.changed.store(true, Ordering::Release);
    }

    /// Returns the ids of the observers, in the order they were added.
    pub(crate) fn ids(&self) -> Vec<ObserverId> {
        self.entries.iter().map(|entry| entry.id).collect()
    }

    /// Returns an observer, to run it with the `Cursive` that holds it.
    pub(crate) fn get(&self, id: ObserverId) -> Option<Rc<Observer>> {
        let index = self
            .entries
            .binary_search_by_key(&id, |entry| entry.id)
            .ok()?;
        Some(Rc::clone(&self.entries[index].observer))
    }
}

#[cfg(test)]
mod tests {
    use crate::Cursive;
    use crate::utils::shared::Shared;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    // What the event loop does once per poll. Returns whether it redraws.
    fn poll(siv: &mut Cursive) -> bool {
        let changed = siv.take_observed_changes();
        if changed {
            siv.run_observers();
        }
        changed
    }

    #[test]
    fn an_observer_runs_once_after_changes_with_the_latest_value() {
        let count = Shared::new(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut siv = Cursive::new();
        siv.observe(&count, {
            let seen = Rc::clone(&seen);
            move |_, count| seen.borrow_mut().push(*count)
        });
        poll(&mut siv);
        assert!(seen.borrow().is_empty());

        let writer = count.clone();
        std::thread::spawn(move || (1..=3).for_each(|i| writer.set(i)))
            .join()
            .unwrap();
        poll(&mut siv);
        assert_eq!(*seen.borrow(), [3]);

        count.set(4);
        poll(&mut siv);
        assert_eq!(*seen.borrow(), [3, 4]);
    }

    #[test]
    fn an_observer_can_remove_itself_or_another() {
        let count = Shared::new(0);
        let runs = Rc::new(Cell::new(0));
        let ids = Rc::new(RefCell::new(Vec::new()));
        let mut siv = Cursive::new();
        // Each removes both.
        for _ in 0..2 {
            let id = siv.observe(&count, {
                let (runs, ids) = (Rc::clone(&runs), Rc::clone(&ids));
                move |siv, _| {
                    runs.set(runs.get() + 1);
                    for id in ids.borrow().iter() {
                        siv.remove_observer(*id);
                    }
                }
            });
            ids.borrow_mut().push(id);
        }

        for i in 1..=2 {
            count.set(i);
            poll(&mut siv);
        }
        assert_eq!(runs.get(), 1);
    }

    #[test]
    fn an_observer_runs_after_a_change_made_while_it_runs_a_nested_poll() {
        let count = Shared::new(0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut siv = Cursive::new();
        siv.observe(&count, {
            let (seen, count) = (Rc::clone(&seen), count.clone());
            move |siv, value| {
                seen.borrow_mut().push(*value);
                if *value == 1 {
                    // A change, then a nested event loop (a modal dialog...).
                    count.set(2);
                    poll(siv);
                }
            }
        });

        count.set(1);
        poll(&mut siv);
        poll(&mut siv);
        assert_eq!(*seen.borrow(), [1, 2]);
    }

    #[test]
    fn a_nested_poll_in_an_observer_only_redraws_for_changes() {
        let value = Shared::new(0);
        let other = Shared::new(0);
        let redraws = Rc::new(Cell::new(0));
        let mut siv = Cursive::new();
        siv.observe(&value, {
            let (redraws, other) = (Rc::clone(&redraws), other.clone());
            move |siv, _| {
                // A modal loop, during which another observed value changes once.
                other.set(1);
                for _ in 0..10 {
                    if poll(siv) {
                        redraws.set(redraws.get() + 1);
                    }
                }
            }
        });
        siv.observe(&other, |_, _| ());

        value.set(1);
        poll(&mut siv);
        assert_eq!(redraws.get(), 1);
    }

    #[test]
    fn observers_after_one_that_dumps_run_after_the_restore() {
        let value = Shared::new(0);
        let seen = Rc::new(Cell::new(0));
        let dump = Rc::new(RefCell::new(None));
        let mut siv = Cursive::new();
        siv.observe(&value, {
            let dump = Rc::clone(&dump);
            move |siv, _| *dump.borrow_mut() = Some(siv.dump())
        });
        siv.observe(&value, {
            let seen = Rc::clone(&seen);
            move |_, value| seen.set(*value)
        });

        value.set(1);
        poll(&mut siv);
        let dump = dump.borrow_mut().take().unwrap();
        siv.restore(dump);
        poll(&mut siv);
        assert_eq!(seen.get(), 1);
    }

    #[test]
    fn observers_move_with_dump_and_restore() {
        let count = Shared::new(0);
        let seen = Rc::new(Cell::new(0));
        let mut siv = Cursive::new();
        siv.observe(&count, {
            let seen = Rc::clone(&seen);
            move |_, count| seen.set(*count)
        });
        let dump = siv.dump();

        count.set(1);
        poll(&mut siv);
        assert_eq!(seen.get(), 0);

        let mut restored = Cursive::new();
        restored.restore(dump);
        poll(&mut restored);
        assert_eq!(seen.get(), 1);
    }
}

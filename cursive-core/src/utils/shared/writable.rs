//! Values that views can change: a whole [`Shared`] value, or a part of one.

use super::{Derived, Edit, Map, MapCache, Read, Shared, Snapshot, Version, in_derived_function};
use std::fmt;
use std::sync::Arc;

/// Whether a change that leaves the value equal to what it was counts as a change.
pub(crate) enum Compare<'a, T> {
    /// It does: the value gets a new version. The change is made in place.
    Never,
    /// It doesn't when `same(new, old)` holds: the value stays as it was. Through a lens, the
    /// whole value is compared once it has the change, which costs a copy of it.
    By(&'a dyn Fn(&T, &T) -> bool),
}

/// Something that can be changed.
trait Target<T>: Send + Sync {
    /// Changes the value under its lock. `f` changes it in place, or replaces it, and tells
    /// whether it did. Returns the version after the change.
    fn edit(&self, compare: Compare<'_, T>, f: &mut dyn FnMut(&mut Arc<T>) -> Edit) -> Version;

    /// Whether it stores what `f` leaves in [`edit`](Self::edit), as it is.
    fn stores_as_given(&self) -> bool;
}

impl<T: Send + Sync + 'static> Target<T> for Shared<T> {
    fn edit(&self, compare: Compare<'_, T>, f: &mut dyn FnMut(&mut Arc<T>) -> Edit) -> Version {
        Shared::edit(self, |value| {
            let Compare::By(same) = compare else {
                return f(value);
            };
            // Keeping the old value makes a change in place work on a copy.
            let old = Arc::clone(value);
            if f(value) == Edit::Unchanged {
                return Edit::Unchanged;
            }
            if same(value, &old) {
                *value = old;
                return Edit::Unchanged;
            }
            Edit::Changed
        })
    }

    fn stores_as_given(&self) -> bool {
        true
    }
}

/// A value that views can read and change: a [`Shared`] value, or a part of one (see
/// [`Shared::lens`]).
///
/// Views that change a value, such as
/// [`EditView::shared_content`](crate::views::EditView::shared_content) or
/// [`Checkbox::shared_checked`](crate::views::Checkbox::shared_checked), take one. A `Shared`
/// converts into it, and it converts into a [`Derived`] value for views that only read.
///
/// Cloning it gives another handle to the same value.
pub struct Writable<T> {
    source: Derived<T>,
    target: Arc<dyn Target<T>>,
}

impl<T> Clone for Writable<T> {
    fn clone(&self) -> Self {
        Writable {
            source: self.source.clone(),
            target: Arc::clone(&self.target),
        }
    }
}

impl<T: Send + Sync + 'static> Writable<T> {
    /// Returns the current value.
    pub fn get(&self) -> Arc<T> {
        self.source.get()
    }

    /// Returns the current value with its version.
    pub(crate) fn snapshot(&self) -> Snapshot<T> {
        self.source.snapshot()
    }

    /// Returns the current version.
    pub fn version(&self) -> Version {
        self.source.version()
    }

    /// Replaces the value.
    ///
    /// See [`Shared::set`]. For a part of a value, this changes the whole value, which every
    /// value derived from it follows.
    pub fn set(&self, value: T) {
        // Swapped with the old value, which is dropped after the value is unlocked.
        let mut value = Arc::new(value);
        self.edit(Compare::Never, |current| {
            std::mem::swap(current, &mut value);
            Edit::Changed
        });
    }

    /// Changes the value in place, and returns what `f` returns.
    ///
    /// See [`Shared::update`], and [`set`](Self::set) for a part of a value. `f` runs while the
    /// whole value is locked: it must not use this value, the value it is a part of, or any
    /// value derived from them. That panics, or deadlocks if another thread reads a value derived
    /// from them at the same time.
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R
    where
        T: Clone,
    {
        let mut f = Some(f);
        let mut result = None;
        self.target.edit(Compare::Never, &mut |value| {
            let f = f.take().expect("a value is changed once per edit");
            result = Some(f(Arc::make_mut(value)));
            Edit::Changed
        });
        result.expect("a value is changed once per edit")
    }

    /// Whether it stores what an [`edit`](Self::edit) leaves, as it is: a part of a value can
    /// store something else.
    pub(crate) fn stores_as_given(&self) -> bool {
        self.target.stores_as_given()
    }

    /// Changes the `Arc` holding the value under its lock, and returns the version after the
    /// change.
    ///
    /// See [`Shared::edit`]. `compare` tells whether a change that leaves the value equal, such
    /// as a new part that the `set` of a lens turns back into the current one, counts.
    pub(crate) fn edit(
        &self,
        compare: Compare<'_, T>,
        f: impl FnOnce(&mut Arc<T>) -> Edit,
    ) -> Version {
        let mut f = Some(f);
        self.target.edit(compare, &mut |value| {
            (f.take().expect("a value is changed once per edit"))(value)
        })
    }

    /// Returns a value computed from this one by `f`.
    ///
    /// See [`Derived::map`].
    pub fn map<U, F>(&self, f: F) -> Derived<U>
    where
        U: Send + Sync + 'static,
        F: Fn(&T) -> U + Send + Sync + 'static,
    {
        self.source.map(f)
    }

    /// Returns a part of this value, or this value in another form, that views can also change.
    ///
    /// See [`Shared::lens`].
    pub fn lens<U, G, S>(&self, get: G, set: S) -> Writable<U>
    where
        T: Clone,
        U: Clone + Send + Sync + 'static,
        G: Fn(&T) -> U + Send + Sync + 'static,
        S: Fn(&mut T, U) + Send + Sync + 'static,
    {
        let part = Arc::new(Map {
            source: self.source.clone(),
            f: get,
            cache: MapCache::new(),
        });
        Writable {
            source: Derived {
                source: part.clone(),
            },
            target: Arc::new(Lens {
                parent: self.clone(),
                part,
                set,
            }),
        }
    }
}

impl<T: Send + Sync + 'static> Shared<T> {
    /// Returns a part of this value, or this value in another form, that views can also change.
    ///
    /// `get` computes the part from the value, and `set` writes a new part into the value. Like
    /// the function of [`map`](Self::map), `get` runs when the part is read after a change of
    /// the value, and must only use its argument. `set` runs while the value is locked, and must
    /// not use it.
    ///
    /// Changing the part changes the whole value: views following another part of it, or a
    /// value derived from it, refresh too.
    ///
    /// A view changes the part in place, except during layout (a setter that a parent calls
    /// from its `layout`): it then works on a copy of the whole value, to
    /// leave it as it was if the part that `get` reads back from it is equal to the current one.
    /// Otherwise a view following a value derived from the one it writes, through a `set` that
    /// changes what it is given, would write it again at every layout.
    ///
    /// # Examples
    ///
    /// A form kept in one value, with an `EditView` and a `Checkbox` each changing one field:
    ///
    /// ```rust
    /// use cursive_core::utils::shared::Shared;
    /// use cursive_core::views::{Checkbox, EditView};
    ///
    /// #[derive(Clone, Default)]
    /// struct Signup {
    ///     name: String,
    ///     newsletter: bool,
    /// }
    ///
    /// let signup = Shared::new(Signup::default());
    /// let name = signup.lens(|s| s.name.clone(), |s, name| s.name = name);
    /// let newsletter = signup.lens(|s| s.newsletter, |s, on| s.newsletter = on);
    /// let name_field = EditView::new().shared_content(name);
    /// let newsletter_box = Checkbox::new().shared_checked(newsletter);
    ///
    /// // A reset from code shows in both views.
    /// signup.set(Signup::default());
    /// ```
    ///
    /// A value in another unit: a `SliderView` with 11 steps following a volume from 0.0 to 1.0.
    ///
    /// ```rust
    /// use cursive_core::utils::shared::Shared;
    /// use cursive_core::views::SliderView;
    ///
    /// let volume = Shared::new(0.5_f32);
    /// let slider = SliderView::horizontal(11).shared_value(volume.lens(
    ///     |v| (v * 10.0).round() as usize,
    ///     |v, step| *v = step as f32 / 10.0,
    /// ));
    /// ```
    pub fn lens<U, G, S>(&self, get: G, set: S) -> Writable<U>
    where
        T: Clone,
        U: Clone + Send + Sync + 'static,
        G: Fn(&T) -> U + Send + Sync + 'static,
        S: Fn(&mut T, U) + Send + Sync + 'static,
    {
        Writable::from(self).lens(get, set)
    }
}

/// Writes a part of a value.
struct Lens<P, T, G, S> {
    parent: Writable<P>,
    // Reads the part: the value derived from the parent by `get`.
    part: Arc<Map<P, T, G>>,
    set: S,
}

impl<P, T, G, S> Target<T> for Lens<P, T, G, S>
where
    P: Clone + Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
    G: Fn(&P) -> T + Send + Sync,
    S: Fn(&mut P, T) + Send + Sync,
{
    fn edit(&self, compare: Compare<'_, T>, f: &mut dyn FnMut(&mut Arc<T>) -> Edit) -> Version {
        // Declared before the cache, to be dropped after it is unlocked, even on panic.
        let read = Read::start();
        // Like for derived values, locks are taken from the part to the whole.
        let mut cache = self.part.cache.lock();
        // The whole value is compared, once every lens of a chain has set its part: through
        // the parts that the lenses read back from it.
        let get = |parent: &P| in_derived_function(|| (self.part.f)(parent));
        let same_part;
        let compare = match compare {
            Compare::Never => Compare::Never,
            Compare::By(same) => {
                same_part = move |new: &P, old: &P| same(&get(new), &get(old));
                Compare::By(&same_part)
            }
        };
        let parent = self.parent.target.edit(compare, &mut |parent| {
            let mut part = Arc::new(get(parent));
            if f(&mut part) == Edit::Unchanged {
                return Edit::Unchanged;
            }
            (self.set)(Arc::make_mut(parent), Arc::unwrap_or_clone(part));
            Edit::Changed
        });
        // The version of the part that the change stored.
        read.discard(cache.follow(parent));
        cache.version
    }

    fn stores_as_given(&self) -> bool {
        // `set` can store something else.
        false
    }
}

impl<T: Send + Sync + 'static> From<Shared<T>> for Writable<T> {
    fn from(shared: Shared<T>) -> Self {
        Writable {
            source: Derived::from(&shared),
            target: Arc::new(shared),
        }
    }
}

impl<T: Send + Sync + 'static> From<&Shared<T>> for Writable<T> {
    fn from(shared: &Shared<T>) -> Self {
        Writable::from(shared.clone())
    }
}

impl<T> From<&Writable<T>> for Writable<T> {
    fn from(writable: &Writable<T>) -> Self {
        writable.clone()
    }
}

impl<T: Send + Sync + 'static> From<Writable<T>> for Derived<T> {
    fn from(writable: Writable<T>) -> Self {
        writable.source
    }
}

impl<T: Send + Sync + 'static> From<&Writable<T>> for Derived<T> {
    fn from(writable: &Writable<T>) -> Self {
        Derived::from(writable.clone())
    }
}

impl<T> fmt::Debug for Writable<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Reading it could compute it, or wait for a lock.
        f.debug_struct("Writable").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Form {
        name: String,
        age: u32,
    }

    fn name_of(form: &Shared<Form>) -> Writable<String> {
        form.lens(|f| f.name.clone(), |f, name| f.name = name)
    }

    #[test]
    fn a_lens_reads_and_writes_its_part() {
        let form = Shared::new(Form::default());
        let name = name_of(&form);

        name.set(String::from("Ada"));
        assert_eq!(
            *form.get(),
            Form {
                name: "Ada".into(),
                age: 0
            }
        );

        form.update(|f| f.name.push('!'));
        assert_eq!(*name.get(), "Ada!");

        name.update(|n| n.insert(0, '>'));
        assert_eq!(form.get().name, ">Ada!");
    }

    #[test]
    fn a_live_text_view_shows_a_lens() {
        use crate::view::View;
        let form = Shared::new(Form::default());
        let name = name_of(&form);
        let mut view = crate::views::TextView::live(&name);

        name.set(String::from("Ada"));
        view.layout(crate::Vec2::new(5, 1));
        assert_eq!(view.get_content().source(), "Ada");
    }

    #[test]
    fn a_lens_converts_units_and_nests() {
        let form = Shared::new(Form::default());
        let decades = form
            .lens(|f| f.age, |f, age| f.age = age)
            .lens(|age| age / 10, |age, decades| *age = decades * 10);

        decades.set(4);
        assert_eq!(form.get().age, 40);
        form.update(|f| f.age = 72);
        assert_eq!(*decades.get(), 7);
    }

    #[test]
    fn a_compared_change_that_nested_lenses_turn_back_leaves_the_value() {
        // The age is kept at 100 at most, and changed in decades.
        let form = Shared::new(Form {
            name: String::new(),
            age: 100,
        });
        let decades = form
            .lens(|f| f.age, |f, age| f.age = age.min(100))
            .lens(|age| age / 10, |age, decades| *age = decades * 10);
        let before = form.version();

        decades.edit(Compare::By(&u32::eq), |decades| {
            *decades = Arc::new(12);
            Edit::Changed
        });
        assert_eq!(form.version(), before);

        decades.edit(Compare::By(&u32::eq), |decades| {
            *decades = Arc::new(4);
            Edit::Changed
        });
        assert_eq!(form.get().age, 40);
    }

    #[test]
    fn lenses_have_their_own_versions() {
        // Two parts of one value: a view comparing versions must not mistake one for the other.
        let form = Shared::new(Form::default());
        let name = name_of(&form);
        let other = name_of(&form);
        assert_ne!(name.version(), form.version());
        assert_ne!(name.version(), other.version());

        let before = name.version();
        form.update(|f| f.age += 1);
        assert_ne!(name.version(), before);
    }

    #[test]
    fn a_value_replaced_through_a_writable_can_read_it_when_dropped() {
        type Slot = Arc<parking_lot::Mutex<Option<Shared<ReadOnDrop>>>>;

        // Reads the value that holds it, when dropped.
        struct ReadOnDrop(Slot);

        impl Drop for ReadOnDrop {
            fn drop(&mut self) {
                if let Some(shared) = self.0.lock().as_ref() {
                    shared.version();
                }
            }
        }

        let slot = Slot::default();
        let shared = Shared::new(ReadOnDrop(Arc::clone(&slot)));
        *slot.lock() = Some(shared.clone());
        Writable::from(shared.clone()).set(ReadOnDrop(Arc::clone(&slot)));
        slot.lock().take();
    }

    #[test]
    fn lens_writes_from_several_threads_are_not_lost() {
        let form = Shared::new(Form::default());
        let age = form.lens(|f| f.age, |f, age| f.age = age);
        let name = name_of(&form);
        let doubled = age.map(|age| age * 2);
        const WRITES: u32 = 1000;

        let threads: Vec<_> = (0..4)
            .map(|thread| {
                let (form, age, name, doubled) =
                    (form.clone(), age.clone(), name.clone(), doubled.clone());
                std::thread::spawn(move || {
                    for _ in 0..WRITES {
                        match thread {
                            0 | 1 => age.update(|age| *age += 1),
                            2 => form.update(|f| f.name.push('x')),
                            _ => {
                                doubled.get();
                                name.get();
                            }
                        }
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(*age.get(), 2 * WRITES);
        assert_eq!(name.get().len(), WRITES as usize);
        assert_eq!(*doubled.get(), 4 * WRITES);
    }
}

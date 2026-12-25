// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The evidence that one count of a value was taken and is owed back ([`Owed`]), and where a held
//! value's count lies ([`CountLayout`]).
//!
//! A holder of a counted value is a newtype over an `Owed` and has no `Drop` of its own: it gives
//! back exactly the count it was made from, and it is made only where a count was taken, since an
//! `Owed` is made by a take that succeeded ([`Owed::retain_live`], [`Clone`]) or handed over by a
//! caller that states it holds one ([`Owed::from_raw`], [`Owed::another_of`]). The shape that
//! makes a holder whether or not its take succeeded (`taken.then_some(Holder(..))`) has no
//! `Owed` to put in it:
//!
//! ```compile_fail,E0451
//! use core::marker::PhantomData;
//! use core::ptr::NonNull;
//! use wz_own::{DynCount, Owed};
//!
//! /// A holder of a count.
//! struct Holder(Owed<DynCount>);
//!
//! /// The eager shape: a holder made of no count taken.
//! fn reach(at: NonNull<DynCount>, taken: bool) -> Option<Holder> {
//!     taken.then_some(Holder(Owed { at, layout: PhantomData }))
//! }
//! ```

use core::marker::PhantomData;
use core::mem::ManuallyDrop;
use core::ptr::NonNull;

use crate::count::DynCount;

/// Where the count of a held value lies, read from the value's place: what lets a holder keep the
/// one pointer its value is read by, the count found from it.
///
/// # Safety
/// For the place `at` of every value an [`Owed`] of this layout is made for, `count(at)` is the
/// place of that value's [`DynCount`], which stands while a count of the value is held and whose
/// last run drops nothing a holder still reads.
pub unsafe trait CountLayout {
    /// What a holder points at: the held value.
    type Target;

    /// The place of the count of the value at `at`.
    fn count(at: NonNull<Self::Target>) -> NonNull<DynCount>;
}

// SAFETY: a holder that points at a count holds that count; nothing else lies at its place.
unsafe impl CountLayout for DynCount {
    type Target = DynCount;

    fn count(at: NonNull<DynCount>) -> NonNull<DynCount> {
        at
    }
}

/// One count of the value at its place, taken and owed back: given back when this is dropped, the
/// last running what the count was made with. Affine: not `Copy`, each one made by one take, so
/// the count of a value is the number of its live `Owed`.
#[must_use = "a count taken and not kept is given back at once"]
pub struct Owed<L: CountLayout> {
    at: NonNull<L::Target>,
    layout: PhantomData<fn() -> L>,
}

impl<L: CountLayout> Owed<L> {
    /// The count of the value at `at` that the caller holds, taken over: given back when this is
    /// dropped. Where a count re-enters from a pointer: the first count of a value just made
    /// ([`DynCount::new`]), or one a holder handed out with its pointer ([`Self::into_raw`]).
    ///
    /// # Safety
    /// One count of the value at `at` is the caller's, handed over here once and given back by
    /// nothing else; `at` is the place of a value of `L` ([`CountLayout`]); and what the value's
    /// last holder runs may be run on any thread this is sent to.
    pub const unsafe fn from_raw(at: NonNull<L::Target>) -> Self {
        Self {
            at,
            layout: PhantomData,
        }
    }

    /// Another count of the value at `at`, taken while a holder keeps one of it: what a place
    /// that names the value by its pointer, and holds no count itself, hands a new holder.
    ///
    /// # Safety
    /// A count of the value at `at` is held, by any holder, for the length of this call; `at` and
    /// the threads as [`Self::from_raw`]'s.
    pub unsafe fn another_of(at: NonNull<L::Target>) -> Self {
        // SAFETY: the caller's: a count is held, so the value's count stands; the count borrowed
        // here is never given back (`ManuallyDrop`), so the one taken is the only change.
        let held = ManuallyDrop::new(unsafe { Self::from_raw(at) });
        Self::clone(&held)
    }

    /// A count of the value at `at` while a holder of it is left; `None`, and nothing taken, once
    /// its last holder let go, though its place still stands.
    ///
    /// # Safety
    /// `at` is the place of a value of `L` whose count's place stands, whatever it counts: the
    /// memory it lies in was not given back; the threads as [`Self::from_raw`]'s.
    pub unsafe fn retain_live(at: NonNull<L::Target>) -> Option<Self> {
        // SAFETY: the caller's: the count's place stands.
        let taken = unsafe { L::count(at).as_ref() }.retain_live();
        // The one place a holder is made of a take that may be refused: of the take alone.
        if taken {
            // SAFETY: the count just taken is handed over, once.
            Some(unsafe { Self::from_raw(at) })
        } else {
            None
        }
    }

    /// The held value's place.
    pub const fn at(&self) -> NonNull<L::Target> {
        self.at
    }

    /// The place, the count handed over with it to a holder that keeps only the pointer:
    /// [`Self::from_raw`] takes it back, once.
    pub fn into_raw(self) -> NonNull<L::Target> {
        ManuallyDrop::new(self).at
    }

    /// How many holders the value has now, this one among them.
    pub fn holders(&self) -> usize {
        self.count().holders()
    }

    /// The count this holder holds one of.
    fn count(&self) -> &DynCount {
        // SAFETY: this holder's count keeps the count's place standing (`CountLayout`).
        unsafe { L::count(self.at).as_ref() }
    }
}

// A take and a give back are out of line, one small body per layout: what each place that clones
// or drops a holder keeps is the call, not the reach from the value to its count.
impl<L: CountLayout> Clone for Owed<L> {
    #[inline(never)]
    fn clone(&self) -> Self {
        self.count().retain();
        Self {
            at: self.at,
            layout: PhantomData,
        }
    }
}

impl<L: CountLayout> Drop for Owed<L> {
    #[inline(never)]
    fn drop(&mut self) {
        // SAFETY: this holder's count, given back once, here; nothing is read through it after.
        unsafe { DynCount::release(L::count(self.at)) }
    }
}

// SAFETY: the count is atomic, or taken and given back by one thread at a time (a build of one
// thread, whose library's calls alone reach it); a holder hands out the value shared, and the last
// holder runs what the count was made with on whichever thread lets go last (`Owed::from_raw`): as
// an `Arc<T>` is, sent and shared where the value may be both.
unsafe impl<L: CountLayout> Send for Owed<L> where L::Target: Send + Sync {}
// SAFETY: as `Send`.
unsafe impl<L: CountLayout> Sync for Owed<L> where L::Target: Send + Sync {}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// A value with its count first, which records how often its last holder let go.
    #[repr(C)]
    struct Place {
        count: DynCount,
        ends: Cell<usize>,
    }

    // SAFETY: a `Place` starts with its count (`repr(C)`), which stands as long as the place, and
    // its last run only counts.
    unsafe impl CountLayout for Place {
        type Target = Place;

        fn count(at: NonNull<Place>) -> NonNull<DynCount> {
            at.cast()
        }
    }

    /// What a place's last holder runs: the place records it.
    unsafe fn ended(count: NonNull<DynCount>) {
        // SAFETY: the count is the first field of a `Place` that stands.
        let place = unsafe { count.cast::<Place>().as_ref() };
        place.ends.set(place.ends.get() + 1);
    }

    fn place() -> Place {
        Place {
            count: DynCount::new(ended),
            ends: Cell::new(0),
        }
    }

    /// The first holder of a place, its one count taken over.
    fn first(place: &Place) -> Owed<Place> {
        // SAFETY: the place's count of one holder was made by `DynCount::new` and is handed over
        // once, here; the tests run on one thread.
        unsafe { Owed::from_raw(NonNull::from(place)) }
    }

    /// A clone takes a count and a drop gives one back; the last drop runs the place's last once.
    /// Turned red by a clone that takes no count, a drop that gives none back, or a last run at
    /// another count.
    #[test]
    fn a_clone_takes_a_count_and_the_last_drop_ends_the_value() {
        let place = place();
        let one = first(&place);
        let two = one.clone();
        assert_eq!(place.count.holders(), 2);
        assert_eq!(two.holders(), 2);
        drop(one);
        assert_eq!(place.count.holders(), 1);
        assert_eq!(place.ends.get(), 0, "a holder is left");
        drop(two);
        assert_eq!(place.count.holders(), 0);
        assert_eq!(place.ends.get(), 1, "ended once, by the last");
    }

    /// A reach refused once no holder is left takes nothing and gives nothing back, however often
    /// it is tried: the count stays at no holder and the value is not ended again. Turned red by a
    /// refused reach that makes a holder and lets go of it (the count wraps to its ceiling and the
    /// next reach is not refused).
    #[test]
    fn a_refused_reach_leaves_the_count_at_no_holder() {
        let place = place();
        let at = NonNull::from(&place);
        drop(first(&place));
        assert_eq!(place.ends.get(), 1, "CONTROL: the last holder ended it");
        for _ in 0..3 {
            // SAFETY: the place stands for the whole test.
            assert!(unsafe { Owed::<Place>::retain_live(at) }.is_none());
            assert_eq!(place.count.holders(), 0, "the refusal gave nothing back");
        }
        assert_eq!(place.ends.get(), 1, "ended once");
    }

    /// A reach while a holder is left takes a count, given back by the holder it made. Turned red by
    /// a reach that takes none (the count reads 1) or a holder made of it that gives none back.
    #[test]
    fn a_reach_while_a_holder_is_left_takes_a_count() {
        let place = place();
        let one = first(&place);
        // SAFETY: the place stands for the whole test.
        let reached = unsafe { Owed::<Place>::retain_live(one.at()) }.expect("a holder is left");
        assert_eq!(place.count.holders(), 2);
        drop(reached);
        assert_eq!(place.count.holders(), 1);
        drop(one);
        assert_eq!(place.ends.get(), 1);
    }

    /// A count handed out with its pointer and taken back is the same one count: the word does not
    /// move, and the holder made of it ends the value. A count taken of a place held elsewhere is
    /// one more. Turned red by an `into_raw` that gives its count back, a `from_raw` that takes
    /// one, or an `another_of` that takes none or gives back the borrowed one.
    #[test]
    fn a_count_through_its_pointer_is_the_same_count() {
        let place = place();
        let one = first(&place);
        let at = one.into_raw();
        assert_eq!(place.count.holders(), 1, "handed out, not given back");
        // SAFETY: the count `into_raw` handed out, taken back once.
        let back = unsafe { Owed::<Place>::from_raw(at) };
        assert_eq!(place.count.holders(), 1, "taken back, not taken again");
        // SAFETY: `back` holds a count for the length of the call.
        let other = unsafe { Owed::<Place>::another_of(at) };
        assert_eq!(place.count.holders(), 2, "another taken");
        drop(back);
        drop(other);
        assert_eq!(place.ends.get(), 1, "ended once, by the last");
    }

    /// The holder is the one pointer its value is read by. Turned red by a field added to `Owed`.
    #[test]
    fn a_holder_is_one_pointer() {
        assert_eq!(
            core::mem::size_of::<Owed<Place>>(),
            core::mem::size_of::<usize>()
        );
        assert_eq!(
            core::mem::size_of::<Option<Owed<Place>>>(),
            core::mem::size_of::<usize>()
        );
    }
}

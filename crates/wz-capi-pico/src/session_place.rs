// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The place a session's handle lies in: one of the ABI's places in the session
//! (`crate::session_places`), lent of its arena, which the open reserves with the rest of the
//! session, so the handle takes no memory of its own and an open with no room for it opens nothing.
//!
//! Beside the handle lies a word that says whether the place holds it. In a build whose sessions may
//! wait for their start (`open-declared`) an open leaves it saying the session is prepared: its
//! memory taken and its tables not made, so no door reads the handle until the tables are made
//! (`HeldPlace::hold`), once, by the open or by the first door that comes to the session
//! (`crate::session::session_handle`). In any other the open made the tables before the handle, and
//! the place holds it as it is filled. `z_session_drop`
//! clears the word and then lets the handle go, so a copy of the owned session kept past the drop
//! finds the place vacant and is refused rather than read. The place stands as long as the
//! session's memory does, which an entity declared on the session, or a closure the session
//! answers for, keeps standing; a copy kept past the session's last holder names memory the
//! program has let go, as a copy of zenoh-pico's own owned session does.

// A place of the cooperative engine's arena is asked for by its layout and handed as an address.
use core::alloc::Layout;
use core::mem::MaybeUninit;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU8, Ordering};

/// The place holds no value: the value was let go of.
const VACANT: u8 = 0;
/// The place holds its value.
const HELD: u8 = 1;
/// The value lies in the place, and what it names is not made ([`HeldPlace::hold`]).
#[cfg(feature = "open-declared")]
const PREPARED: u8 = 2;
/// What a place says once its value lies in it.
#[cfg(feature = "open-declared")]
const FILLED: u8 = PREPARED;
/// What a place says once its value lies in it: all the value names was made before it.
#[cfg(not(feature = "open-declared"))]
const FILLED: u8 = HELD;

/// A value of `T` in a place it does not own, and whether the place holds it. Each is read
/// through the place's pointer alone: a reference to the whole place would reach the value while
/// it is let go of.
#[repr(C)]
pub(crate) struct HeldPlace<T> {
    held: AtomicU8,
    value: MaybeUninit<T>,
}

impl<T> HeldPlace<T> {
    /// The layout the place is asked for, of the cooperative engine's arena.
    pub(crate) const LAYOUT: Layout = Layout::new::<Self>();

    /// Make the value in the place at `at` with `make`, which writes it where it lies, so a value
    /// however large is never on the stack of what makes it, and answer the place. It holds the
    /// value once `Self::hold` says so in a build with `open-declared`, and at once in any other,
    /// where the value names only what is made.
    ///
    /// # Safety
    /// `at` is valid for writes of [`Self::LAYOUT`], aligned to it, and holds no live value;
    /// `make` leaves a valid `T` where it is handed.
    // Inlined: each build fills a place from one caller, and an outlined body only adds the call
    // and the closure's environment to it.
    #[inline(always)]
    pub(crate) unsafe fn fill_in(at: NonNull<u8>, make: impl FnOnce(NonNull<T>)) -> *mut Self {
        // Every field named, so a field added to the place and not written here does not compile.
        let _every_field = |place: &Self| {
            let Self { held: _, value: _ } = place;
        };
        let place = at.cast::<Self>().as_ptr();
        // SAFETY: the caller's contract: each field is written once through a pointer to it, not
        // null as `at` is valid, and the word that says the value lies there only once it is made.
        unsafe {
            let value = core::ptr::addr_of_mut!((*place).value).cast::<T>();
            make(NonNull::new_unchecked(value));
            core::ptr::addr_of_mut!((*place).held).write(AtomicU8::new(FILLED));
        }
        place
    }

    /// Whether the value lies in the place and the place does not hold it yet.
    ///
    /// # Safety
    /// `place` is a place [`Self::fill_in`] made, whose memory stands for the call.
    #[cfg(feature = "open-declared")]
    pub(crate) unsafe fn prepared(place: *const Self) -> bool {
        // SAFETY: the caller's: the place was filled; the word is read by itself.
        unsafe { (*core::ptr::addr_of!((*place).held)).load(Ordering::Acquire) == PREPARED }
    }

    /// The place holds its value from here on, once `make` made what the value names, which every
    /// reader the word lets in then finds made.
    ///
    /// # Safety
    /// `place` is a place [`Self::fill_in`] made, whose memory stands for the call and which is
    /// prepared; no other thread is in this call, or lets the value go, meanwhile.
    #[cfg(feature = "open-declared")]
    pub(crate) unsafe fn hold(place: *mut Self, make: impl FnOnce(&T)) {
        // SAFETY: the caller's: the value lies in the place and nothing lets it go.
        unsafe {
            make(&*core::ptr::addr_of!((*place).value).cast::<T>());
            (*core::ptr::addr_of!((*place).held)).store(HELD, Ordering::Release);
        }
    }

    /// The value, while the place holds it.
    ///
    /// # Safety
    /// `place` is a place [`Self::fill_in`] made, whose memory stands as long as the answer is
    /// used, and the value is not let go of while the answer is used.
    pub(crate) unsafe fn held<'a>(place: *const Self) -> Option<&'a T> {
        // SAFETY: the caller's: the place was filled; the word is read by itself, and a place that
        // says it holds its value was filled and its value not let go of.
        unsafe {
            ((*core::ptr::addr_of!((*place).held)).load(Ordering::Acquire) == HELD)
                .then(|| &*core::ptr::addr_of!((*place).value).cast::<T>())
        }
    }

    /// Leave the place vacant and let the value go where it lies, and answer whether the place
    /// held it: a second call through a copy of the handle lets go of nothing, one made by what the
    /// value's drop runs among them. Two calls at once are the program's error, as two drops of one
    /// owned value are.
    ///
    /// # Safety
    /// `place` is a place [`Self::fill_in`] made whose memory stands until this returns, the
    /// value's drop included, and no reference to its value is held across this call.
    pub(crate) unsafe fn let_go(place: *mut Self) -> bool {
        // SAFETY: the caller's: the place's memory stands; the word is read by itself.
        let held = unsafe { &*core::ptr::addr_of!((*place).held) };
        if held.load(Ordering::Acquire) != HELD {
            return false;
        }
        held.store(VACANT, Ordering::Release);
        // SAFETY: the place held its value, and the word cleared above lets nothing reach it again.
        unsafe { core::ptr::drop_in_place(core::ptr::addr_of_mut!((*place).value).cast::<T>()) };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::HeldPlace;
    use core::cell::Cell;
    use core::mem::MaybeUninit;
    use core::ptr::NonNull;

    /// Counts its drops, to tell a value dropped once from one dropped twice or never.
    struct Counted<'a>(&'a Cell<usize>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// `value` made in the place at `at` and held there.
    ///
    /// # Safety
    /// As [`HeldPlace::fill_in`].
    unsafe fn filled<T>(at: NonNull<u8>, value: T) -> *mut HeldPlace<T> {
        // SAFETY: the caller's; the value is written whole where it is handed.
        unsafe {
            let place = HeldPlace::<T>::fill_in(at, |place| place.as_ptr().write(value));
            #[cfg(feature = "open-declared")]
            HeldPlace::hold(place, |_| {});
            place
        }
    }

    /// A value made in its place is read by nobody, and let go of by nobody, until the place holds
    /// it, and what holds it is handed the value first. Turned red by a filled place that says it
    /// holds its value, or by a `hold` that says so before what the value names is made.
    #[cfg(feature = "open-declared")]
    #[test]
    fn a_place_filled_holds_its_value_only_once_what_it_names_is_made() {
        let drops = Cell::new(0);
        let mut memory = MaybeUninit::<HeldPlace<Counted<'_>>>::uninit();
        let at = NonNull::from(&mut memory).cast::<u8>();
        // SAFETY: `memory` is a place of the layout, aligned, holding nothing, and stands for the
        // whole test; the value is written whole where it is handed.
        unsafe {
            let place = HeldPlace::<Counted<'_>>::fill_in(at, |to| {
                to.as_ptr().write(Counted(&drops));
            });
            let made = Cell::new(false);
            assert!(HeldPlace::prepared(place));
            assert!(HeldPlace::held(place).is_none(), "nothing it names is made");
            assert!(!HeldPlace::let_go(place), "nor is it let go of");
            HeldPlace::hold(place, |value| {
                assert!(core::ptr::eq(value.0, &drops), "handed the value");
                assert!(HeldPlace::held(place).is_none(), "made before it is held");
                made.set(true);
            });
            assert!(made.get());
            assert!(!HeldPlace::prepared(place));
            assert!(HeldPlace::held(place).is_some(), "CONTROL: held");
            assert!(HeldPlace::let_go(place));
            assert!(!HeldPlace::prepared(place), "vacant, not prepared again");
        }
        assert_eq!(drops.get(), 1);
    }

    /// Where the open made what the value names first, a place holds its value as it is filled.
    /// Turned red by a place filled as prepared, which no door of such a build would ever hold.
    #[cfg(not(feature = "open-declared"))]
    #[test]
    fn a_place_filled_with_a_made_value_holds_it_at_once() {
        let drops = Cell::new(0);
        let mut memory = MaybeUninit::<HeldPlace<Counted<'_>>>::uninit();
        let at = NonNull::from(&mut memory).cast::<u8>();
        // SAFETY: `memory` is a place of the layout, aligned, holding nothing, and stands for the
        // whole test; the value is written whole where it is handed.
        unsafe {
            let place = HeldPlace::<Counted<'_>>::fill_in(at, |to| {
                to.as_ptr().write(Counted(&drops));
            });
            assert!(HeldPlace::held(place).is_some());
            assert!(HeldPlace::let_go(place));
        }
        assert_eq!(drops.get(), 1);
    }

    /// A filled place holds its value; let go of, it is vacant, so a copy of the handle kept past
    /// that reads nothing and a second call lets go of nothing, and the value is dropped once.
    /// Turned red by a place that still says it holds the value it let go of.
    #[test]
    fn a_place_let_go_of_once_is_vacant_to_every_copy_of_its_handle() {
        let drops = Cell::new(0);
        let mut memory = MaybeUninit::<HeldPlace<Counted<'_>>>::uninit();
        let at = NonNull::from(&mut memory).cast::<u8>();
        // SAFETY: `memory` is a place of the layout, aligned, holding nothing.
        let place = unsafe { filled(at, Counted(&drops)) };
        let copy = place;
        // SAFETY: the place's memory is `memory`, which stands for the whole test.
        unsafe {
            assert!(
                HeldPlace::held(copy).is_some(),
                "a filled place holds its value"
            );
            assert!(HeldPlace::let_go(place), "the first call lets it go");
            assert!(
                HeldPlace::held(copy).is_none(),
                "the copy finds the place vacant"
            );
            assert!(
                !HeldPlace::let_go(copy),
                "a second call through the copy lets go of nothing"
            );
        }
        assert_eq!(drops.get(), 1, "the value is dropped once");
    }

    /// What a value's drop runs, as a program's callback the session's end calls, reaches the
    /// place through a copy of the handle and finds it vacant. Turned red by a place that says it
    /// holds its value while the value is let go of, and, under the interpreter, by one that reads
    /// its word through a reference to the whole place.
    #[test]
    fn a_place_is_vacant_to_what_its_values_drop_runs() {
        struct Reads(*mut HeldPlace<Reads>, Cell<usize>);

        impl Drop for Reads {
            fn drop(&mut self) {
                self.1.set(self.1.get() + 1);
                // SAFETY: the place's memory is the test's, which stands for the whole of it.
                unsafe {
                    assert!(HeldPlace::held(self.0).is_none());
                    assert!(!HeldPlace::let_go(self.0));
                }
                assert_eq!(self.1.get(), 1, "the value is dropped once");
            }
        }

        let mut memory = MaybeUninit::<HeldPlace<Reads>>::uninit();
        let at = memory.as_mut_ptr();
        // SAFETY: `memory` is a place of the layout, aligned, holding nothing, and stands for the
        // whole test.
        unsafe {
            let place = filled(
                NonNull::new_unchecked(at.cast::<u8>()),
                Reads(at, Cell::new(0)),
            );
            assert!(HeldPlace::let_go(place));
        }
    }

    /// The place's layout holds the value and the word beside it.
    #[test]
    fn a_places_layout_holds_its_value() {
        let layout = HeldPlace::<[u64; 3]>::LAYOUT;
        assert!(layout.size() > core::mem::size_of::<[u64; 3]>());
        assert!(layout.align() >= core::mem::align_of::<[u64; 3]>());
    }
}

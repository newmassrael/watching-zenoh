// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The place a session's handle lies in: one of the ABI's places in the session
//! (`crate::session_places`), lent of its arena, which the open reserves with the rest of the
//! session, or taken with the session where its tables take their memory on use, so the handle
//! takes no memory of its own and an open with no room for it opens nothing.
//!
//! Beside the handle lies what stays in the place after the handle is let go of (the count of the
//! closures the session answers for, which a closure let go of after the handle still tells), and
//! a word that says whether the place still holds the handle. `z_session_drop` clears the
//! word and then lets the handle go where it lies, so a copy of the owned session kept past the
//! drop finds the place vacant and is refused rather than read. The place stands as long as the
//! session's memory does, which an entity declared on the session keeps standing; a copy kept past
//! the session's last holder names memory the program has let go, as a copy of zenoh-pico's own
//! owned session does.

// A place of the cooperative engine's arena is asked for by its layout and handed as an address.
use core::alloc::Layout;
use core::mem::MaybeUninit;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, Ordering};

/// A value of `T` in a place it does not own, whether the place still holds it, and what stays in
/// the place, `S`, once the value is let go of. Each is read through the place's pointer alone: a
/// reference to the whole place would reach the value while it is let go of there.
#[repr(C)]
pub(crate) struct HeldPlace<T, S = ()> {
    held: AtomicBool,
    value: MaybeUninit<T>,
    beside: S,
}

impl<T, S> HeldPlace<T, S> {
    /// The layout the place is asked for, of the cooperative engine's arena.
    pub(crate) const LAYOUT: Layout = Layout::new::<Self>();

    /// Write `value` into the place at `at`, which holds it from then on, with what
    /// `write_beside` makes beside it, where it stays, and answer the place. What stays may hold a
    /// lock, which a kernel makes where it stays and never moves.
    ///
    /// # Safety
    /// `at` is valid for writes of [`Self::LAYOUT`], aligned to it, and holds no live value;
    /// `write_beside` leaves a valid `S` in the place it is handed.
    pub(crate) unsafe fn fill(
        at: NonNull<u8>,
        value: T,
        write_beside: impl FnOnce(NonNull<S>),
    ) -> *mut Self {
        let place = at.cast::<Self>().as_ptr();
        // SAFETY: the caller's contract: each field is written once through a pointer to it, not
        // null as `at` is valid.
        unsafe {
            core::ptr::addr_of_mut!((*place).held).write(AtomicBool::new(true));
            core::ptr::addr_of_mut!((*place).value).write(MaybeUninit::new(value));
            write_beside(NonNull::new_unchecked(core::ptr::addr_of_mut!(
                (*place).beside
            )));
        }
        place
    }

    /// What lies beside the value, whether the place still holds it or not.
    ///
    /// # Safety
    /// `place` is a place [`Self::fill`] made, whose memory stands as long as the answer is used.
    pub(crate) unsafe fn beside<'a>(place: *const Self) -> &'a S {
        // SAFETY: the caller's: the place was filled, so what lies beside its value is valid.
        unsafe { &*core::ptr::addr_of!((*place).beside) }
    }

    /// The value, while the place holds it.
    ///
    /// # Safety
    /// As [`Self::beside`], and the value is not let go of while the answer is used.
    pub(crate) unsafe fn held<'a>(place: *const Self) -> Option<&'a T> {
        // SAFETY: the caller's: the place was filled; the word is read by itself, and a place that
        // says it holds its value was filled and its value not let go of.
        unsafe {
            (*core::ptr::addr_of!((*place).held))
                .load(Ordering::Acquire)
                .then(|| &*core::ptr::addr_of!((*place).value).cast::<T>())
        }
    }

    /// Leave the place vacant and let the value go where it lies, and answer whether the place
    /// held it: a second call through a copy of the handle lets go of nothing, one made by what the
    /// value's drop runs among them. Two calls at once are the program's error, as two drops of one
    /// owned value are.
    ///
    /// # Safety
    /// `place` is a place [`Self::fill`] made whose memory still stands, its value's drop included,
    /// and no reference to its value is held across this call.
    pub(crate) unsafe fn let_go(place: *mut Self) -> bool {
        // SAFETY: the caller's: the place's memory stands; the word is read by itself.
        let held = unsafe { &*core::ptr::addr_of!((*place).held) };
        if !held.load(Ordering::Acquire) {
            return false;
        }
        held.store(false, Ordering::Release);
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

    /// A filled place holds its value; let go of, it is vacant, so a copy of the handle kept past
    /// that reads nothing and a second call lets go of nothing, and the value is dropped once.
    /// Turned red by a place that still says it holds the value it let go of.
    #[test]
    fn a_place_let_go_of_once_is_vacant_to_every_copy_of_its_handle() {
        let drops = Cell::new(0);
        let mut memory = MaybeUninit::<HeldPlace<Counted<'_>>>::uninit();
        let at = NonNull::from(&mut memory).cast::<u8>();
        // SAFETY: `memory` is a place of the layout, aligned, holding nothing.
        let place = unsafe {
            HeldPlace::fill(at, Counted(&drops), |beside: NonNull<()>| {
                beside.as_ptr().write(())
            })
        };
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
    /// place through a copy of the handle and finds it vacant, with what lies beside standing.
    /// Turned red by a place that says it holds its value while the value is let go of, and, under
    /// the interpreter, by one that reads its word through a reference to the whole place.
    #[test]
    fn a_place_is_vacant_to_what_its_values_drop_runs() {
        struct Reads(*mut HeldPlace<Reads, u32>, Cell<usize>);

        impl Drop for Reads {
            fn drop(&mut self) {
                self.1.set(self.1.get() + 1);
                // SAFETY: the place's memory is the test's, which stands for the whole of it.
                unsafe {
                    assert!(HeldPlace::held(self.0).is_none());
                    assert!(!HeldPlace::let_go(self.0));
                    assert_eq!(*HeldPlace::beside(self.0), 7);
                }
                assert_eq!(self.1.get(), 1, "the value is dropped once");
            }
        }

        let mut memory = MaybeUninit::<HeldPlace<Reads, u32>>::uninit();
        let at = memory.as_mut_ptr();
        // SAFETY: `memory` is a place of the layout, aligned, holding nothing, and stands for the
        // whole test.
        unsafe {
            let place = HeldPlace::fill(
                NonNull::new_unchecked(at.cast::<u8>()),
                Reads(at, Cell::new(0)),
                |beside: NonNull<u32>| beside.as_ptr().write(7),
            );
            assert!(HeldPlace::let_go(place));
        }
    }

    /// The place's layout holds the value, the word beside it and what stays.
    #[test]
    fn a_places_layout_holds_its_value() {
        let layout = HeldPlace::<[u64; 3]>::LAYOUT;
        assert!(layout.size() > core::mem::size_of::<[u64; 3]>());
        assert!(layout.align() >= core::mem::align_of::<[u64; 3]>());
        let with_beside = HeldPlace::<[u64; 3], u64>::LAYOUT;
        assert!(with_beside.size() >= layout.size() + core::mem::size_of::<u64>());
    }

    /// What lies beside the value stays in the place after the value is let go of.
    #[test]
    fn what_lies_beside_the_value_stays_after_it_is_let_go_of() {
        let drops = Cell::new(0);
        let mut memory = MaybeUninit::<HeldPlace<Counted<'_>, u32>>::uninit();
        let at = NonNull::from(&mut memory).cast::<u8>();
        // SAFETY: `memory` is a place of the layout, aligned, holding nothing, and stands for the
        // whole test.
        unsafe {
            let place = HeldPlace::fill(at, Counted(&drops), |beside: NonNull<u32>| {
                beside.as_ptr().write(7)
            });
            assert_eq!(*HeldPlace::beside(place), 7);
            assert!(HeldPlace::let_go(place));
            assert!(HeldPlace::held(place).is_none());
            assert_eq!(*HeldPlace::beside(place), 7, "what lies beside stays");
        }
        assert_eq!(drops.get(), 1);
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The seat of a session's one reader: whoever reads the session's links sits in it for as long as
//! it reads (the read task for its whole run, a program's read for one read, the open for its
//! handshake's turns), and holds while it sits what only the reader reaches: the buffer its waits
//! are gathered in, and what its last pass left. A read that finds the seat taken reads nothing:
//! the reader in it already reads those links, so no face is handed from one reader to another
//! and no read waits behind another's wait. It waits for the seat to come free for at most its own
//! bound, so a program that reads in a loop beside the read task does not spin.
//!
//! The seat is the first of the session's ranked locks ([`HoldRank::Seat`]), taken before any
//! face's read slot, and a reader takes each face's read slot under it.

use core::mem::ManuallyDrop;
use core::ops::{Deref, DerefMut};
use core::ptr::{addr_of_mut, NonNull};

use wz_capi_port::os::{self, Mutex};
use wz_runtime_coop::sync::{HoldRank, RankHeld};

/// The seat of a session's one reader, holding `T`, what the reader owns, while nobody sits in it.
pub(crate) struct ReaderSeat<T> {
    /// What the reader owns: here while the seat is free, the sitter's while it sits.
    own: Mutex<Option<T>>,
    /// Where a read that found the seat taken waits for it to come free. A build of one thread
    /// has no other reader to wait for.
    #[cfg(feature = "threads")]
    freed: os::Condvar,
    /// The longest a read waits for the seat: the session's bound of a read's wait
    /// (`CoopConfig::idle_wait_ms`), which a read of no bound of its own waits for.
    #[cfg(feature = "threads")]
    bound_ms: u32,
}

impl<T> ReaderSeat<T> {
    /// A free seat holding `own`, a read waiting for it at most `bound_ms` milliseconds, made in
    /// `at` with its lock and condition variable made where they stay: a kernel's objects are not
    /// moved once made.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The seat is not moved from `at` until it is dropped there.
    pub(crate) unsafe fn init_at(at: NonNull<Self>, own: T, bound_ms: u32) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).own)), |place| {
                place.write(Some(own))
            });
            #[cfg(feature = "threads")]
            os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).freed)));
            #[cfg(feature = "threads")]
            addr_of_mut!((*at).bound_ms).write(bound_ms);
        }
        #[cfg(not(feature = "threads"))]
        let _ = bound_ms;
    }

    /// Sit in the seat: at once where it is free, else once another reader stands up, waiting for
    /// at most `ms` milliseconds and the seat's bound; `None` where it is still taken, at once for
    /// `0`. A wake that
    /// comes early ends the wait too: the read reads nothing, as it would at its bound. A build
    /// of one thread waits for nothing, since the seat's sitter is then on the calling thread.
    // Out of line: the read, the read task, the open, the close and a step sit through this one
    // body, where a copy at each was measured larger.
    #[inline(never)]
    pub(crate) fn sit(&self, ms: u32) -> Option<Seated<'_, T>> {
        // Marked before a wait: a wait for the seat under a face's slot, a send place or the
        // session's lock would close a cycle with the sitter, and fails a debug build here. A try
        // waits for nothing and is made under any.
        let rank = if ms > 0 {
            crate::form::rank_waited(HoldRank::Seat)
        } else {
            crate::form::rank_tried(HoldRank::Seat)
        };
        let mut own = self.own.lock();
        #[cfg(feature = "threads")]
        if own.is_none() && ms > 0 {
            own = self
                .freed
                .wait_timeout_ms(own, u64::from(ms.min(self.bound_ms)))
                .0;
        }
        #[cfg(not(feature = "threads"))]
        let _ = ms;
        let taken = own.take()?;
        drop(own);
        Some(Seated {
            seat: self,
            own: ManuallyDrop::new(taken),
            _rank: rank,
        })
    }

    /// Sit in the seat, waiting for it as long as another reader sits in it: what a reader that
    /// must read before anything else does takes, the open, which no other read can come before.
    pub(crate) fn sit_when_free(&self) -> Seated<'_, T> {
        loop {
            if let Some(seated) = self.sit(u32::MAX) {
                return seated;
            }
        }
    }

    /// Whether a reader sits in the seat now.
    #[cfg(all(test, feature = "std", feature = "threads"))]
    pub(crate) fn taken(&self) -> bool {
        self.own.lock().is_none()
    }
}

/// A reader sitting in its seat, which owns what the seat holds until it stands up as it drops.
pub(crate) struct Seated<'s, T> {
    seat: &'s ReaderSeat<T>,
    /// Put back in the seat once, in the drop.
    own: ManuallyDrop<T>,
    /// Dropped after the seat is free again.
    _rank: RankHeld,
}

impl<T> Deref for Seated<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        &self.own
    }
}

impl<T> DerefMut for Seated<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        &mut self.own
    }
}

impl<T> Drop for Seated<'_, T> {
    fn drop(&mut self) {
        // SAFETY: taken once, here, and never read after.
        let own = unsafe { ManuallyDrop::take(&mut self.own) };
        *self.seat.own.lock() = Some(own);
        #[cfg(feature = "threads")]
        self.seat.freed.notify_all();
    }
}

#[cfg(all(test, feature = "std", feature = "threads"))]
mod tests {
    extern crate std;

    use std::boxed::Box;
    use std::time::{Duration, Instant};

    use super::ReaderSeat;

    /// A seat holding `own`, a read waiting for it at most `bound_ms`, made in a place of its own
    /// on the heap, where it stays.
    fn seat(own: u32, bound_ms: u32) -> Box<ReaderSeat<u32>> {
        let mut place = Box::<ReaderSeat<u32>>::new_uninit();
        // SAFETY: the box's place is aligned for a seat, holds none and does not move.
        unsafe { ReaderSeat::init_at(core::ptr::NonNull::from(&mut *place).cast(), own, bound_ms) };
        // SAFETY: written whole above.
        unsafe { place.assume_init() }
    }

    /// A free seat is sat in at once and hands its sitter what it holds; what the sitter leaves
    /// there is the next sitter's. Turned red by a seat that keeps what it holds from its sitter,
    /// or that loses what a sitter changed as it stands up.
    #[test]
    fn a_free_seat_is_sat_in_at_once_and_passes_on_what_it_holds() {
        let seat = seat(7, 60_000);
        let mut first = seat.sit(0).expect("a free seat is sat in at once");
        assert_eq!(*first, 7);
        *first = 8;
        assert!(seat.taken());
        drop(first);
        assert!(!seat.taken(), "standing up frees the seat");
        assert_eq!(*seat.sit(0).expect("free again"), 8, "the next sitter's");
    }

    /// A taken seat is not given: at once with no time to wait, and after the seat's bound to a
    /// read of no bound of its own. Turned red by a seat given twice, or a wait that outlives the
    /// seat's bound.
    #[test]
    fn a_taken_seat_is_refused_within_the_wait_bound() {
        let seat = seat(0, 50);
        let _held = seat.sit(0).expect("CONTROL: a free seat is sat in");
        std::thread::scope(|scope| {
            let tried = scope.spawn(|| seat.sit(0).is_none());
            assert!(
                tried.join().expect("the try"),
                "a taken seat is not given at once"
            );
            // A read of no bound of its own waits the seat's.
            let waited = scope.spawn(|| {
                let started = Instant::now();
                (seat.sit(u32::MAX).is_none(), started.elapsed())
            });
            let (refused, took) = waited.join().expect("the wait");
            assert!(refused, "a taken seat is not given after the wait");
            assert!(
                took < Duration::from_secs(5),
                "the wait kept its bound ({took:?})"
            );
        });
    }

    /// A read waiting for the seat sits in it as the sitter stands up, long before its bound.
    /// Turned red by a stand-up that wakes no waiting read, which then waits out its bound.
    #[test]
    fn a_read_waiting_for_the_seat_sits_once_it_is_freed() {
        let seat = seat(3, 60_000);
        let held = seat.sit(0).expect("CONTROL: a free seat is sat in");
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| {
                let started = Instant::now();
                let sat = seat.sit(60_000).map(|own| *own);
                (sat, started.elapsed())
            });
            std::thread::sleep(Duration::from_millis(50));
            drop(held);
            let (sat, took) = waiting.join().expect("the waiting read");
            assert_eq!(sat, Some(3), "the waiting read sits once the seat is freed");
            assert!(
                took < Duration::from_secs(30),
                "woken by the stand-up, not its bound ({took:?})"
            );
        });
    }
}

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
//!
//! What the reader owns stays where the seat holds it; sitting marks the seat taken and lends it
//! there, so no sit or stand-up moves it or drops what it held. A build of one thread marks the
//! seat with a flag, as its session's lock is one (`crate::form`): the sitter is then on the
//! calling thread, a read from inside a callback the only other, and it is refused at once.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::ptr::{addr_of_mut, NonNull};
#[cfg(not(feature = "threads"))]
use core::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "threads")]
use wz_platform::os::{self, Mutex};
use wz_runtime_coop::sync::{HoldRank, RankHeld};

/// The seat of a session's one reader, holding `T`, what the reader owns, in place.
pub(crate) struct ReaderSeat<T> {
    /// What the reader owns, reached through the one [`Seated`] that marked the seat taken.
    own: UnsafeCell<T>,
    /// Whether a reader sits in the seat.
    #[cfg(feature = "threads")]
    taken: Mutex<bool>,
    /// Whether a reader sits in the seat, read and written with loads and stores.
    #[cfg(not(feature = "threads"))]
    taken: AtomicBool,
    /// Where a read that found the seat taken waits for it to come free.
    #[cfg(feature = "threads")]
    freed: os::Condvar,
    /// The longest a read waits for the seat: the session's bound of a read's wait
    /// (`CoopConfig::idle_wait_ms`), which a read of no bound of its own waits for.
    #[cfg(feature = "threads")]
    bound_ms: u32,
}

// SAFETY: `own` is reached only through a `Seated`, and one is made only by a sit that found the
// seat free and marked it taken, under the seat's lock (`threads`) or on the one thread a build
// without it is called from; the stand-up clears the mark after the last reach, under the lock or
// with a release store a sit's acquire load reads, so each sitter's reach is ordered after the one
// before it, on whichever thread.
unsafe impl<T: Send> Sync for ReaderSeat<T> {}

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
            addr_of_mut!((*at).own).write(UnsafeCell::new(own));
            #[cfg(feature = "threads")]
            {
                os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).taken)), |place| {
                    place.write(false)
                });
                os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).freed)));
                addr_of_mut!((*at).bound_ms).write(bound_ms);
            }
            #[cfg(not(feature = "threads"))]
            addr_of_mut!((*at).taken).write(AtomicBool::new(false));
        }
        #[cfg(not(feature = "threads"))]
        let _ = bound_ms;
    }

    /// Sit in the seat: at once where it is free, else once another reader stands up, waiting for
    /// at most `ms` milliseconds and the seat's bound; `None` where it is still taken, at once for
    /// `0`. A wake that comes early ends the wait too: the read reads nothing, as it would at its
    /// bound. A build of one thread waits for nothing, since the seat's sitter is then on the
    /// calling thread.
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
        #[cfg(feature = "threads")]
        {
            let mut taken = self.taken.lock();
            if *taken && ms > 0 {
                taken = self
                    .freed
                    .wait_timeout_ms(taken, u64::from(ms.min(self.bound_ms)))
                    .0;
            }
            if *taken {
                return None;
            }
            *taken = true;
        }
        #[cfg(not(feature = "threads"))]
        {
            let _ = ms;
            if self.taken.load(Ordering::Acquire) {
                return None;
            }
            self.taken.store(true, Ordering::Relaxed);
        }
        Some(Seated {
            seat: self,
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
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn taken(&self) -> bool {
        #[cfg(feature = "threads")]
        return *self.taken.lock();
        #[cfg(not(feature = "threads"))]
        return self.taken.load(Ordering::Acquire);
    }
}

/// A reader sitting in its seat, which reaches what the seat holds until it stands up as it drops.
pub(crate) struct Seated<'s, T> {
    seat: &'s ReaderSeat<T>,
    /// Dropped after the seat is free again.
    _rank: RankHeld,
}

impl<T> Deref for Seated<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        // SAFETY: this sitter marked the seat taken and no other is made until it stands up.
        unsafe { &*self.seat.own.get() }
    }
}

impl<T> DerefMut for Seated<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as for `deref`, and the one sitter's reach is through `self` alone.
        unsafe { &mut *self.seat.own.get() }
    }
}

impl<T> Drop for Seated<'_, T> {
    fn drop(&mut self) {
        #[cfg(feature = "threads")]
        {
            *self.seat.taken.lock() = false;
            self.seat.freed.notify_all();
        }
        #[cfg(not(feature = "threads"))]
        self.seat.taken.store(false, Ordering::Release);
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    extern crate std;

    use std::boxed::Box;
    #[cfg(feature = "threads")]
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

    /// A seat of a build of one thread that is taken is refused at once, whatever the read's wait,
    /// as its sitter is on the calling thread; the stand-up frees it. Turned red by a seat given
    /// twice, or by a wait on a seat no other thread can free.
    #[cfg(not(feature = "threads"))]
    #[test]
    fn a_taken_seat_of_one_thread_is_refused_at_once() {
        let seat = seat(5, 60_000);
        let held = seat.sit(0).expect("CONTROL: a free seat is sat in");
        assert!(seat.sit(u32::MAX).is_none(), "a taken seat is not given");
        drop(held);
        assert_eq!(*seat.sit(u32::MAX).expect("freed by the stand-up"), 5);
    }

    /// A taken seat is not given: at once with no time to wait, and after the seat's bound to a
    /// read of no bound of its own. Turned red by a seat given twice, or a wait that outlives the
    /// seat's bound.
    #[cfg(feature = "threads")]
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
    #[cfg(feature = "threads")]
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

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The atomics of the engine's words that threads read and write with no lock held: the target's,
//! and in a build with `model` the model checker's (`wz_host_sync::atomic`), so a test that runs the
//! engine's code on threads under the checker has each access of them searched under the memory
//! model's orders and not only the schedules of the threads. Outside a model's run those are
//! `core`'s.

#[cfg(not(feature = "model"))]
pub(crate) use core::sync::atomic::*;

#[cfg(feature = "model")]
pub(crate) use wz_host_sync::atomic::*;

/// Word that something is left for another thread to do, left by any number of threads with no lock
/// held and taken by one. `SeqCst` throughout: a leaver's look after it leaves the word, and a
/// taker's look before it takes one, are ordered with it by a fence of their own where they have to
/// be (`Session::try_send_for_read`).
#[cfg(any(
    all(wz_send_lock, not(wz_in_place)),
    all(feature = "threads", feature = "udp-listen")
))]
pub(crate) struct Tell(portable::AtomicBool);

#[cfg(any(
    all(wz_send_lock, not(wz_in_place)),
    all(feature = "threads", feature = "udp-listen")
))]
impl Tell {
    /// No word left.
    pub(crate) const fn new() -> Self {
        Self(portable::AtomicBool::new(false))
    }

    /// Leave word. One already left is not written again, so its readers keep the line it lies in.
    pub(crate) fn leave(&self) {
        if !self.0.load(Ordering::SeqCst) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// Whether word is left, which stays.
    #[cfg(all(feature = "threads", feature = "udp-listen"))]
    #[inline(always)]
    pub(crate) fn told(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Take the word: whether this call did, as one alone does for each left. One load where none
    /// is.
    #[inline(always)]
    pub(crate) fn take(&self) -> bool {
        self.0.load(Ordering::SeqCst) && self.0.swap(false, Ordering::SeqCst)
    }
}

/// The words of a form a core without their compare-and-swap builds too: one critical section for
/// each access there, the target's own atomics elsewhere.
pub(crate) mod portable {
    #[cfg(not(feature = "model"))]
    pub(crate) use portable_atomic::*;
    // The 64-bit word is the session core's, one critical section an access on a core with no
    // 64-bit atomic, where portable-atomic's is a sequence lock of a static table of them.
    #[cfg(not(feature = "model"))]
    pub(crate) use wz_session_core::atomic64::AtomicU64;

    #[cfg(feature = "model")]
    pub(crate) use wz_host_sync::atomic::*;
}

#[cfg(all(
    test,
    any(
        all(wz_send_lock, not(wz_in_place)),
        all(feature = "threads", feature = "udp-listen")
    )
))]
mod tests {
    use super::Tell;

    /// Word left twice is taken once, and a new one after it is taken again. Turned red by a take
    /// that leaves the word (`Tell::take`), or a leave that does nothing.
    #[test]
    fn word_left_twice_is_taken_once() {
        let tell = Tell::new();
        assert!(!tell.take(), "CONTROL: none is left on a new one");
        tell.leave();
        tell.leave();
        #[cfg(all(feature = "threads", feature = "udp-listen"))]
        assert!(tell.told() && tell.told(), "a look keeps it");
        assert!(tell.take());
        assert!(!tell.take(), "taken once");
        #[cfg(all(feature = "threads", feature = "udp-listen"))]
        assert!(!tell.told());
        tell.leave();
        assert!(tell.take(), "and left anew");
    }
}

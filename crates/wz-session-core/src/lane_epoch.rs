// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a put's lane stands on (`docs/size/steps/s3-6-put-lane.md` 2.2): the counts of the writes
//! of the tables it reads ([`RisingCount`]), which the holder that lets the session go compares
//! with the ones the last publication read, and one version that holder moves where they moved
//! ([`LaneEpoch`]), which a reader that holds nothing compares with the one its lane was kept at.
//! Where they moved, the holder also forgets the plans made under the lock, so the lane is checked
//! once, where its inputs move, and not at each put.
//!
//! A count lies inside what the lock keeps, written by the holder and read under the lock alone. A
//! count only rises ([`RisingCount::wrote`]), so a count read equal is no write since. A count is
//! made at zero and moved only by [`RisingCount::wrote`]:
//!
//! ```compile_fail,E0451
//! use wz_session_core::lane_epoch::RisingCount;
//! let _ = RisingCount { count: core::cell::Cell::new(7) };
//! ```
//!
//! The version lies apart from what the lock keeps, where a put that holds nothing reads it while
//! another thread holds the session mutably: a word inside the state would be read through a shared
//! borrow of what its holder borrows mutably. A holder that moved a count moves the version once as
//! it lets the session go, with release, before the lock is let go of
//! ([`LaneEpoch::moved`]); a reader loads it with acquire ([`LaneEpoch::stands`]). A lane read
//! off a hold's state is kept at the version that hold read, which no other holder moves while it
//! holds the lock. So a reader that finds the version it was kept at reads it as of a let-go no
//! later than the last one that published it, and reads every write of the holds before that
//! let-go: the lane's linearization point is the release of the hold that built it, and a put that
//! stands on it is ordered before any hold that moved a count since.

use core::cell::Cell;
use core::sync::atomic::Ordering;

use crate::atomic64::AtomicU64;

/// The version a lane read with nothing held is kept at: moved by a holder of the session's lock
/// as it lets go of a hold that moved what a lane reads, and read by any thread.
#[derive(Debug, Default)]
pub struct LaneEpoch {
    word: AtomicU64,
}

impl LaneEpoch {
    /// The first version.
    pub const fn new() -> Self {
        Self {
            word: AtomicU64::new(0),
        }
    }

    /// The version now: what a lane built under the lock is kept at. The lock's holder reads the
    /// one no other thread moves while it holds it.
    #[inline]
    pub fn now(&self) -> u64 {
        self.word.load(Ordering::Acquire)
    }

    /// Whether a lane kept at `at` stands: the version has not moved since. The acquire load
    /// orders every read of what the lane was built from after the release of the let-go that
    /// published the version (`Self::moved`).
    #[inline]
    pub fn stands(&self, at: u64) -> bool {
        self.now() == at
    }

    /// A hold that moved what a lane reads lets go: the version moves on, with release, before the
    /// lock is let go of, so a reader that loads the version after reads none of the lanes kept
    /// before it.
    #[inline]
    pub fn moved(&self) {
        self.word.fetch_add(1, Ordering::Release);
    }
}

/// The count of the writes of a table a lane reads, read under the session's lock: made at zero,
/// it only rises, one at each write counted ([`Self::wrote`]), so an equal count is no write since.
/// A `u64` counted one write at a time does not come
/// back to zero in any session's life; a debug build says so where it would.
#[derive(Debug, Default, Clone)]
pub struct RisingCount {
    count: Cell<u64>,
}

impl RisingCount {
    /// The count of the table's writes.
    #[inline]
    pub fn get(&self) -> u64 {
        self.count.get()
    }

    /// Count one write of the table.
    #[inline]
    pub fn wrote(&self) {
        let next = self.count.get().wrapping_add(1);
        debug_assert_ne!(next, 0, "a count of a table's writes came back to zero");
        self.count.set(next);
    }
}

#[cfg(test)]
mod tests {
    use super::{LaneEpoch, RisingCount};

    /// A thread that holds nothing reads the version while another holds the state the counts lie
    /// in mutably, writes a count and moves the version before it lets go, as a put reads it
    /// beside the session's lock: the version lies apart from the state, so the read borrows
    /// nothing the writer holds, and a reader that finds the version moved finds the count the
    /// let-go published. Read by the interpreter too (`scripts/lib/verify_plan.py`, the unit
    /// `lane-word`). Turned red there by a version kept inside what the writer holds mutably.
    #[test]
    fn the_version_is_read_apart_while_the_state_that_moves_it_is_held() {
        struct State {
            links: RisingCount,
        }
        let epoch = LaneEpoch::new();
        let at = epoch.now();
        let held = std::sync::Mutex::new(State {
            links: RisingCount::default(),
        });
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| (0..16).filter(|_| epoch.stands(at)).count());
            {
                let state = held.lock().expect("no other holder");
                for _ in 0..4 {
                    state.links.wrote();
                }
                // The let-go: the version moves before the lock is let go of.
                epoch.moved();
            }
            reader.join().expect("the reader ends");
        });
        assert!(!epoch.stands(at), "the hold that wrote moved the version");
        let state = held.into_inner().expect("no other holder");
        assert_eq!(state.links.get(), 4);
        assert!(epoch.stands(epoch.now()), "CONTROL: the version now stands");
    }

    /// Each let-go that moves the version leaves a lane kept before it standing no more, and one
    /// kept after it standing. Turned red by a move that leaves the word as it was.
    #[test]
    fn each_move_leaves_the_lanes_kept_before_it() {
        let epoch = LaneEpoch::new();
        let first = epoch.now();
        assert!(epoch.stands(first), "CONTROL: a lane kept now stands");
        epoch.moved();
        assert!(!epoch.stands(first));
        let second = epoch.now();
        assert_ne!(first, second);
        assert!(epoch.stands(second));
    }

    /// A count starts at zero and rises by one at each write, and never back: a count read equal
    /// is no write since. Turned red by a write that moves a count down or not at all.
    #[test]
    fn a_count_rises_by_one_at_each_write() {
        let (links, written) = (RisingCount::default(), RisingCount::default());
        assert_eq!(links.get(), 0);
        let before = links.get() + written.get();
        links.wrote();
        written.wrote();
        assert_eq!((links.get(), written.get()), (1, 1));
        assert_eq!(
            links.get() + written.get(),
            before + 2,
            "each write counted once"
        );
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A count of the holders of a value ([`DynCount`]): its word, the take, the take while a holder
//! is left, and the release whose last runs what the count was made with. Only [`Owed`] takes and
//! gives back a count, so every count taken is one `Owed` and every release is the drop of one.
//!
//! [`Owed`]: crate::Owed

use core::ptr::NonNull;

use crate::sync::{AtomicUsize, Ordering};

/// A count past which a count taken is given straight back: no program holds that many at once, so
/// a count this high is one of holders that were forgotten, and what it keeps is kept for ever
/// rather than wrapped to no holder while one is still held.
pub const MOST_HOLDERS: usize = isize::MAX as usize;

/// A count of the holders of something and what the last of them does when it lets go: the word a
/// holder that keeps only a pointer reads. Made with the count of its first holder, which
/// [`Owed::from_raw`](crate::Owed::from_raw) takes over.
pub struct DynCount {
    count: AtomicUsize,
    last: unsafe fn(NonNull<DynCount>),
}

impl DynCount {
    /// A count of one holder, whose last release runs `last` on the count's own place.
    #[cfg(not(all(test, loom)))]
    pub const fn new(last: unsafe fn(NonNull<DynCount>)) -> Self {
        Self {
            count: AtomicUsize::new(1),
            last,
        }
    }

    /// A count of one holder, as above: loom's word is made at run time.
    #[cfg(all(test, loom))]
    pub fn new(last: unsafe fn(NonNull<DynCount>)) -> Self {
        Self {
            count: AtomicUsize::new(1),
            last,
        }
    }

    /// How many holders the value has now.
    pub fn holders(&self) -> usize {
        self.count.load(Ordering::Relaxed)
    }

    /// Take a count for another holder; past [`MOST_HOLDERS`] it is given straight back. Out of
    /// line, as [`Self::release`] is: a holder is taken at many places of many held types, none of
    /// them on the path a received message takes, so each place calls the one body rather than
    /// carry the exchange and its bound.
    #[inline(never)]
    pub(crate) fn retain(&self) {
        let before = self.count.fetch_add(1, Ordering::Relaxed);
        if before > MOST_HOLDERS {
            self.count.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Take a count for another holder while one is left, and say whether it was taken: a count
    /// that reached no holder stays there, so what its last holder dropped is not held again. Out
    /// of line, as [`Self::retain`] is: its exchange is a loop each place would carry whole.
    #[inline(never)]
    pub(crate) fn retain_live(&self) -> bool {
        let mut held = self.count.load(Ordering::Relaxed);
        loop {
            if held == 0 {
                return false;
            }
            let next = if held > MOST_HOLDERS {
                held
            } else {
                held.saturating_add(1)
            };
            // Acquire: what the holders wrote before their releases is read by this one.
            match self
                .count
                .compare_exchange_weak(held, next, Ordering::Acquire, Ordering::Relaxed)
            {
                Ok(_) => return true,
                Err(now) => held = now,
            }
        }
    }

    /// Give back a count; the last one runs what the count was made with. Out of line: every
    /// holder's drop, of every held type, gives its count back through this one body.
    ///
    /// A count at no holder is left there and not wrapped to the ceiling, where every reach would
    /// take a holder of what its last holder let go of. Such a release gives back a count no one
    /// took, which no `Owed` can (each is one count taken): a test build stops there, and a release
    /// build, total, does nothing for it.
    ///
    /// # Safety
    /// `this` is a live count the caller holds one of, given back here once; the caller reads
    /// nothing through it after.
    #[inline(never)]
    pub(crate) unsafe fn release(this: NonNull<Self>) {
        // SAFETY: the caller holds a count, so the place is live.
        let kept = unsafe { this.as_ref() };
        let mut held = kept.count.load(Ordering::Relaxed);
        loop {
            let Some(less) = held.checked_sub(1) else {
                debug_assert_ne!(held, 0, "a count given back where no holder was left");
                return;
            };
            // Release orders this holder's use before what the last runs; Acquire on the last
            // orders every other holder's.
            match kept
                .count
                .compare_exchange_weak(held, less, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => break,
                Err(now) => held = now,
            }
        }
        if held == 1 {
            let last = kept.last;
            // SAFETY: no holder is left, so `last` is the one user of the place.
            unsafe { last(this) }
        }
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;
    use core::cell::Cell;

    std::thread_local! {
        /// How many times a count of these tests ran its last.
        static LASTS: Cell<usize> = const { Cell::new(0) };
    }

    /// What a count of these tests runs last: it records that it ran.
    unsafe fn note_last(_count: NonNull<DynCount>) {
        LASTS.with(|lasts| lasts.set(lasts.get() + 1));
    }

    fn lasts() -> usize {
        LASTS.with(Cell::get)
    }

    /// A count of `held` holders, for a test that starts it where no holder made it.
    fn count_of(held: usize) -> DynCount {
        DynCount {
            count: AtomicUsize::new(held),
            last: note_last,
        }
    }

    /// A count taken past its bound is given straight back; one below it is kept, and a count
    /// given back while a holder is left leaves that holder's. Turned red by a `retain` that keeps
    /// a count past the bound (the count reads one more) or one that gives back a count below it
    /// (the control reads 1).
    #[test]
    fn a_count_past_its_bound_is_given_straight_back() {
        let count = count_of(1);
        count.retain();
        assert_eq!(
            count.holders(),
            2,
            "CONTROL: a count below the bound is taken"
        );
        // SAFETY: `count` is live and holds two counts; one is given back, not the last.
        unsafe { DynCount::release(NonNull::from(&count)) };
        assert_eq!(count.holders(), 1, "a holder is left");
        let past = count_of(MOST_HOLDERS + 1);
        past.retain();
        assert_eq!(
            past.holders(),
            MOST_HOLDERS + 1,
            "given back past the bound"
        );
    }

    /// A take while a holder is left past the bound keeps the word and says it took: the holder it
    /// makes is one of a count kept for ever. At no holder it is refused and leaves the word at 0.
    /// Turned red by a `retain_live` that takes from no holder (the word reads 1) or one that
    /// counts past the bound (the word reads one more).
    #[test]
    fn a_take_while_one_is_left_is_refused_at_no_holder_and_kept_past_the_bound() {
        let past = count_of(MOST_HOLDERS + 1);
        assert!(past.retain_live());
        assert_eq!(past.holders(), MOST_HOLDERS + 1);
        let none = count_of(0);
        assert!(!none.retain_live());
        assert!(!none.retain_live());
        assert_eq!(none.holders(), 0, "a refusal takes nothing");
        let one = count_of(1);
        assert!(one.retain_live());
        assert_eq!(
            one.holders(),
            2,
            "CONTROL: a holder is left, so one is taken"
        );
    }

    /// The last release runs `last` once, and a release that leaves a holder runs nothing.
    /// Turned red by a release that runs `last` at another count than the last, or twice.
    #[test]
    fn the_last_release_runs_last_once() {
        let before = lasts();
        let count = count_of(2);
        // SAFETY: two counts are held; one is given back.
        unsafe { DynCount::release(NonNull::from(&count)) };
        assert_eq!(lasts(), before, "a holder is left");
        // SAFETY: the last count, given back once.
        unsafe { DynCount::release(NonNull::from(&count)) };
        assert_eq!(lasts(), before + 1, "the last ran once");
        assert_eq!(count.holders(), 0);
    }

    /// A release on a count of no holder gives back a count no one took: a test build stops there
    /// and the word is not wrapped. Turned red by a release that wraps the word (the test build's
    /// stop is missing) or that runs `last` again.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "a count given back where no holder was left")]
    fn a_release_at_no_holder_stops_a_test_build() {
        let count = count_of(0);
        // SAFETY: deliberately breaks the contract this test reads the guard of; the place is live.
        unsafe { DynCount::release(NonNull::from(&count)) };
    }
}

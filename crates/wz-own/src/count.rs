// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A count of the holders of a value ([`DynCount`]): its word, the take, the take while a holder
//! is left, and the release whose last runs what the count was made with. Only [`Owed`] takes and
//! gives back a count, so every count taken is one `Owed` and every release is the drop of one.
//!
//! [`Owed`]: crate::Owed

use core::ptr::NonNull;

use crate::sync::{fence, AtomicUsize, Ordering};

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

/// Whether every take and give back of a count comes from one thread at a time, and is a read and a
/// write apart: a build of one thread (`one-thread`) in which no thread of the program's lets go of
/// a count beside the library's calls (`threads-let-go` off). A holder that thread reaches reads
/// this to leave its count for the library's next call.
pub const ONE_THREAD_LETS_GO: bool =
    cfg!(all(feature = "one-thread", not(feature = "threads-let-go")));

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

    /// Count no holder until [`Self::begin`], for a value whose first holder is handed out before
    /// the value is made: a take while a holder is left ([`Owed::retain_live`](crate::Owed)) is
    /// refused until then, as it is of a value that is gone.
    ///
    /// # Safety
    /// The count is as [`Self::new`] made it, of a first holder that is not cloned, dropped or read
    /// through before [`Self::begin`] is called.
    pub unsafe fn hold_back(&self) {
        self.count.store(0, Ordering::Relaxed);
    }

    /// Count the first holder of a count held back ([`Self::hold_back`]), its value made: whoever
    /// takes a holder from here on reads the value whole.
    ///
    /// # Safety
    /// The count was held back, and this is called once, after the value was made.
    pub unsafe fn begin(&self) {
        self.count.store(1, Ordering::Release);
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
        if ONE_THREAD_LETS_GO {
            let held = self.count.load(Ordering::Relaxed);
            if held <= MOST_HOLDERS {
                self.count.store(held.saturating_add(1), Ordering::Relaxed);
            }
            return;
        }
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
            if ONE_THREAD_LETS_GO {
                self.count.store(next, Ordering::Relaxed);
                return true;
            }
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
    /// A release where no holder was left gives back a count no one took, which no `Owed` can (each
    /// is one count taken): the kernel is broken there, and the program ends (`fatal::trap`). The
    /// wrapped word it leaves is read by nothing, since nothing runs after.
    ///
    /// # Safety
    /// `this` is a live count the caller holds one of, given back here once; the caller reads
    /// nothing through it after.
    #[inline(never)]
    pub(crate) unsafe fn release(this: NonNull<Self>) {
        // SAFETY: the caller holds a count, so the place is live.
        let kept = unsafe { this.as_ref() };
        // Release orders this holder's use before what the last runs; the last's Acquire fence
        // orders every other holder's. One thread at a time has no other holder's to order.
        let before = if ONE_THREAD_LETS_GO {
            let held = kept.count.load(Ordering::Relaxed);
            kept.count.store(held.wrapping_sub(1), Ordering::Relaxed);
            held
        } else {
            kept.count.fetch_sub(1, Ordering::Release)
        };
        match before {
            0 => crate::fatal::trap(),
            1 => {
                if !ONE_THREAD_LETS_GO {
                    fence(Ordering::Acquire);
                }
                let last = kept.last;
                // SAFETY: no holder is left, so `last` is the one user of the place.
                unsafe { last(this) }
            }
            _ => {}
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

    /// A count held back lets no holder be taken until it begins, and is then a count of one: its
    /// release is the last. Turned red by a `hold_back` that leaves the first holder counted (the
    /// take before the value is made succeeds), or a `begin` that counts none or two (the last does
    /// not run at the one release).
    #[test]
    fn a_count_held_back_lets_no_holder_be_taken_until_it_begins() {
        let before = lasts();
        let count = count_of(1);
        // SAFETY: the count is new, and its first holder is this test, which uses it below alone.
        unsafe { count.hold_back() };
        assert!(!count.retain_live(), "nothing to hold yet");
        assert_eq!(count.holders(), 0);
        // SAFETY: held back just above, and begun once.
        unsafe { count.begin() };
        assert!(count.retain_live(), "CONTROL: a holder is taken once begun");
        for _ in 0..2 {
            // SAFETY: the first holder's count and the one just taken, each given back once.
            unsafe { DynCount::release(NonNull::from(&count)) };
        }
        assert_eq!(lasts(), before + 1, "the last ran once");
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

    /// A release on a count of no holder gives back a count no one took: the program ends there by
    /// the kernel's trap, in a build with assertions and one without alike, and runs nothing after.
    /// Turned red by a release that leaves the word, wraps it and goes on, or panics (the child
    /// passes, or exits with the harness's failure code).
    #[cfg(any(unix, windows))]
    #[test]
    #[cfg_attr(miri, ignore)]
    fn a_release_at_no_holder_ends_the_program() {
        if crate::fatal::tests::in_child() {
            let count = count_of(0);
            // SAFETY: deliberately breaks the contract this test reads the end of; the place is
            // live.
            unsafe { DynCount::release(NonNull::from(&count)) };
            return;
        }
        crate::fatal::tests::ends_by_the_trap(
            "count::tests::a_release_at_no_holder_ends_the_program",
        );
    }
}

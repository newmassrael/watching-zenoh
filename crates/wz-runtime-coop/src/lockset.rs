// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lockset check of a debug build on `std`'s thread-locals: Eraser's (Savage, Burrows,
//! Nelson, Sobalvarro and Anderson, "Eraser: A Dynamic Data Race Detector for Multithreaded
//! Programs", ACM TOCS 15(4), 1997), over the values a runtime lends with no lock of their own
//! ([`crate::sync::OwnerHeld`]).
//!
//! Each take of a lock the session's order names marks the lock on its thread
//! ([`crate::sync::RankHeld::naming`]), and each take of a value narrows the value's set of
//! locks to those its thread holds now. The set starts at the first take made by a second thread,
//! from the locks the first thread held at its last take: a value the first thread last took under
//! no lock was made there and handed on, as a value is before it is shared, and the set starts
//! from the second thread's locks alone. A take that narrows the set to none fails at once: two
//! threads reached the value with no lock held at both takes, whatever order they ran in this
//! time.
//!
//! The check is a device of the debug tests and not the contract a value is kept by: that is what
//! its owner states (`crate::sync::ConfinedOwner`). A release build, and a build without `std`,
//! keeps no set and checks nothing.

extern crate std;

use core::cell::{Cell, UnsafeCell};
#[cfg(feature = "runtime")]
use core::sync::atomic::AtomicUsize;
use core::sync::atomic::{AtomicBool, Ordering};

/// The most locks a thread is inside at once, and so the most a value's set holds.
const MOST_HELD: usize = 8;

std::thread_local! {
    /// The locks this thread holds, by address, in the order it took them.
    static HELD: Cell<([usize; MOST_HELD], usize)> = const { Cell::new(([0; MOST_HELD], 0)) };
    /// This thread's name, given at its first take of a value; zero before it.
    #[cfg(feature = "runtime")]
    static THREAD: Cell<usize> = const { Cell::new(0) };
}

/// The name the next thread to take a value is given, less one. A thread is named by a count and
/// not by an address of its own: a thread started after another has ended is given the ended
/// one's thread-locals' place, and would be taken for it.
#[cfg(feature = "runtime")]
static NAMED: AtomicUsize = AtomicUsize::new(0);

/// Mark the lock at `at` held by the calling thread, until [`leave`].
pub(crate) fn enter(at: usize) {
    HELD.with(|held| {
        let (mut locks, len) = held.get();
        let slot = locks.get_mut(len);
        assert!(
            slot.is_some(),
            "a thread holds more locks than the lockset check counts ({MOST_HELD})"
        );
        if let Some(slot) = slot {
            *slot = at;
            held.set((locks, len.saturating_add(1)));
        }
    });
}

/// Let go of the calling thread's last mark of the lock at `at`.
pub(crate) fn leave(at: usize) {
    HELD.with(|held| {
        let (mut locks, len) = held.get();
        let marked = locks.get(..len).unwrap_or(&[]);
        if let Some(found) = marked.iter().rposition(|&lock| lock == at) {
            locks.copy_within(found.saturating_add(1)..len, found);
            held.set((locks, len.saturating_sub(1)));
        }
    });
}

/// The calling thread's name, which no other thread of the process is given.
#[cfg(feature = "runtime")]
fn this_thread() -> usize {
    THREAD.with(|name| {
        if name.get() == 0 {
            name.set(NAMED.fetch_add(1, Ordering::Relaxed).saturating_add(1));
        }
        name.get()
    })
}

/// A value's set of locks, and the thread that alone took it while no second one has.
#[cfg(feature = "runtime")]
pub(crate) struct Lockset {
    /// Whether a take is narrowing the set now: the set is the check's own, and a take made
    /// against the value's contract on a second thread at once must not tear it.
    busy: AtomicBool,
    state: UnsafeCell<State>,
}

#[cfg(feature = "runtime")]
#[derive(Clone, Copy)]
struct State {
    /// The thread of the takes so far, while one alone took the value; zero before any take.
    thread: usize,
    /// Whether a second thread took the value, from which take on the set is narrowed.
    shared: bool,
    /// The set, or while one thread alone took the value the locks of its last take.
    locks: [usize; MOST_HELD],
    len: usize,
}

// SAFETY: the state is read and written only between a take of `busy` and its release, one
// thread at a time.
#[cfg(feature = "runtime")]
unsafe impl Sync for Lockset {}

#[cfg(feature = "runtime")]
impl Lockset {
    /// The set of a value no thread has taken yet.
    pub(crate) const fn new() -> Self {
        Self {
            busy: AtomicBool::new(false),
            state: UnsafeCell::new(State {
                thread: 0,
                shared: false,
                locks: [0; MOST_HELD],
                len: 0,
            }),
        }
    }

    /// The calling thread takes the value: the set is narrowed to the locks it holds now, and a
    /// set narrowed to none fails.
    pub(crate) fn take(&self) {
        let me = this_thread();
        let (held, held_len) = HELD.with(Cell::get);
        let held = held.get(..held_len).unwrap_or(&[]);
        while self
            .busy
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        // SAFETY: `busy` is this thread's until the store below.
        let state = unsafe { &mut *self.state.get() };
        let before = *state;
        if state.thread == 0 || (!state.shared && state.thread == me) {
            // The one thread's last take, which a second thread's first is narrowed against.
            state.thread = me;
            for (slot, &lock) in state.locks.iter_mut().zip(held) {
                *slot = lock;
            }
            state.len = held.len().min(MOST_HELD);
        } else if !state.shared && state.len == 0 {
            // The one thread took it under no lock last: it was made there and handed on, as a
            // value is before it is shared, and the second thread's locks start the set.
            state.shared = true;
            for (slot, &lock) in state.locks.iter_mut().zip(held) {
                *slot = lock;
            }
            state.len = held.len().min(MOST_HELD);
        } else {
            state.shared = true;
            let mut kept = [0; MOST_HELD];
            let mut len = 0_usize;
            let still = state
                .locks
                .iter()
                .take(state.len)
                .filter(|lock| held.contains(lock));
            for (slot, &lock) in kept.iter_mut().zip(still) {
                *slot = lock;
                len = len.saturating_add(1);
            }
            state.locks = kept;
            state.len = len;
        }
        let empty = state.shared && state.len == 0;
        if empty {
            *state = before;
        }
        self.busy.store(false, Ordering::Release);
        assert!(
            !empty,
            "a session's value is taken by a second thread under no lock every take of it held"
        );
    }
}

#[cfg(all(test, feature = "runtime"))]
mod tests {
    extern crate std;

    use crate::sync::{Confined, ConfinedOwner, HoldRank, LockKind, RankHeld};

    /// The owner of the values the tests below take: each test's threads take a value one after
    /// another, each joined before the next starts.
    struct OneAfterAnother;

    // SAFETY: every take of a value of these tests is made by one thread at a time, the threads
    // run one after another and each is joined before the next is started.
    unsafe impl ConfinedOwner for OneAfterAnother {
        #[cfg(feature = "session-unicast")]
        type PlaceLock = wz_host_sync::Flag;
    }

    type Held = Confined<OneAfterAnother>;
    type Value = <Held as LockKind>::Mutex<u32>;

    /// Take `value` on a thread of its own holding `locks`, and answer whether the take passed.
    fn taken_holding(value: &Value, locks: &[&u8]) -> bool {
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _marks: std::vec::Vec<RankHeld> = locks
                        .iter()
                        .map(|lock| RankHeld::tried(HoldRank::Session).naming(*lock))
                        .collect();
                    Held::with(value, |count| *count += 1);
                })
                .join()
                .is_ok()
        })
    }

    /// A value two threads take, each under a lock the other did not hold, fails at the second
    /// thread's take. Turned red by a check that starts the set from the second thread's locks
    /// alone where the first took the value under a lock, or never narrows it, or names the
    /// second thread as the first, which ended before it started.
    #[test]
    fn a_value_taken_under_two_locks_with_none_in_common_fails() {
        let (a, b) = (0_u8, 0_u8);
        let value = Held::wrap(0);
        assert!(
            taken_holding(&value, &[&a]),
            "one thread alone needs no common lock"
        );
        assert!(
            !taken_holding(&value, &[&b]),
            "a second thread under another lock fails"
        );
    }

    /// A value one thread alone takes needs no lock, however often it is taken, under a lock or
    /// none. Turned red by a check that narrows a set before a second thread takes the value.
    #[test]
    fn a_value_of_one_thread_needs_no_lock() {
        let a = 0_u8;
        let value = Held::wrap(0);
        for _ in 0..3 {
            Held::with(&value, |count| *count += 1);
        }
        {
            let _held = RankHeld::tried(HoldRank::Session).naming(&a);
            Held::with(&value, |count| *count += 1);
        }
        Held::with(&value, |count| *count += 1);
        assert_eq!(Held::with(&value, |count| *count), 5);
    }

    /// A value a second thread takes with no lock fails there, however the first took it: two
    /// threads reached it and no lock was held at both. Turned red by a check that lets a value
    /// be shared under no lock.
    #[test]
    fn a_value_a_second_thread_takes_with_no_lock_fails() {
        let value = Held::wrap(0);
        Held::with(&value, |count| *count += 1);
        assert!(!taken_holding(&value, &[]));
    }

    /// A value every take of which held one lock in common passes, whatever else each held, and a
    /// take after it that holds that lock passes too. Turned red by a set narrowed to the locks of
    /// one take, or a check that fails a set that still holds a lock.
    #[test]
    fn a_value_always_taken_under_one_lock_passes() {
        let (a, b, c) = (0_u8, 0_u8, 0_u8);
        let value = Held::wrap(0);
        assert!(taken_holding(&value, &[&a, &b]));
        assert!(taken_holding(&value, &[&a]));
        assert!(taken_holding(&value, &[&c, &a]));
        assert!(taken_holding(&value, &[&a]));
        let _held = RankHeld::tried(HoldRank::Session).naming(&a);
        assert_eq!(Held::with(&value, |count| *count), 4, "every take ran");
    }

    /// A value made with no lock and shared under one keeps that lock, and a take with no lock
    /// after it fails. Turned red by a check that treats every take as the value's making, or one
    /// that starts the set empty from a making under no lock.
    #[test]
    fn a_value_made_with_no_lock_is_kept_by_the_lock_it_is_shared_under() {
        let a = 0_u8;
        let value = Held::wrap(0);
        Held::with(&value, |count| *count += 1);
        assert!(taken_holding(&value, &[&a]), "shared under its lock");
        assert!(taken_holding(&value, &[&a]));
        assert!(!taken_holding(&value, &[]), "a take with no lock after it");
    }
}

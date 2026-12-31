// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lockset check of a debug build on `std`'s thread-locals: Eraser's (Savage, Burrows,
//! Nelson, Sobalvarro and Anderson, "Eraser: A Dynamic Data Race Detector for Multithreaded
//! Programs", ACM TOCS 15(4), 1997), over the values a runtime lends with no lock of their own
//! ([`crate::sync::OwnerHeld`]).
//!
//! Each take of a lock the session's order names marks the lock on its thread
//! ([`crate::sync::RankHeld`]), and each take of a value narrows the value's set of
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

use core::cell::RefCell;
// What the values a runtime lends are checked with; a build without one keeps the set alone.
#[cfg(feature = "runtime")]
use core::cell::{Cell, UnsafeCell};
#[cfg(feature = "runtime")]
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The locks a list keeps beside each other before it puts the rest on the heap: more than a thread
/// holds in any take but that of a read leading a pass over many faces, so the check allocates in
/// no other take.
const NEAR_HELD: usize = 8;

std::thread_local! {
    /// The locks this thread holds and the cells it was lent, by address. Dropped as the thread
    /// ends, its list having a heap part, where other storage of the thread's may still take locks
    /// and values in its own drop (a session such storage keeps is closed there): those takes are
    /// left unchecked, with no list of the thread's locks to narrow a set by.
    static HELD: RefCell<Marks> = const { RefCell::new(Marks::new()) };
    /// This thread's name, given at its first take of a value; zero before it.
    #[cfg(feature = "runtime")]
    static THREAD: Cell<usize> = const { Cell::new(0) };
}

/// The name the next thread to take a value is given, less one. A thread is named by a count and
/// not by an address of its own: a thread started after another has ended is given the ended
/// one's thread-locals' place, and would be taken for it.
#[cfg(feature = "runtime")]
static NAMED: AtomicUsize = AtomicUsize::new(0);

/// Mark the lock at `at` held by the calling thread, until [`leave`]: nothing once the thread's
/// list is gone as it ends ([`HELD`]).
pub(crate) fn enter(at: usize) {
    let _ = HELD.try_with(|held| held.borrow_mut().locks.push(at));
}

/// Mark the cell at `at` lent to the calling thread, until [`leave_lent`]: whose it is can be told
/// ([`Marks::iter`]), and no set is narrowed by it, as the lend took no lock.
pub(crate) fn enter_lent(at: usize) {
    let _ = HELD.try_with(|held| held.borrow_mut().lent.push(at));
}

/// Let go of the calling thread's last mark of the cell lent at `at`, as [`leave`] does of a lock's.
pub(crate) fn leave_lent(at: usize) {
    let _ = HELD.try_with(|held| held.borrow_mut().lent.remove_last(at));
}

/// Let go of the calling thread's last mark of the lock at `at`: nothing once the thread's list
/// is gone as it ends ([`HELD`]).
pub(crate) fn leave(at: usize) {
    let _ = HELD.try_with(|held| held.borrow_mut().locks.remove_last(at));
}

/// Whether the calling thread's marks name the lock at `at`: never once the thread's list is gone
/// as it ends ([`HELD`]).
#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
pub(crate) fn holds(at: usize) -> bool {
    HELD.try_with(|held| {
        let held = &held.borrow().locks;
        let near = held.near.get(..held.near_len).unwrap_or(&[]);
        near.contains(&at) || held.far.contains(&at)
    })
    .unwrap_or(false)
}

/// What the calling thread's marks name.
#[cfg(feature = "runtime")]
pub(crate) fn held() -> Marks {
    HELD.try_with(|held| held.borrow().clone())
        .unwrap_or(const { Marks::new() })
}

/// Leave the calling thread with the marks `held` in place of the ones it has, which are answered.
#[cfg(feature = "runtime")]
pub(crate) fn exchange(held: Marks) -> Marks {
    HELD.try_with(|own| own.replace(held))
        .unwrap_or(const { Marks::new() })
}

/// What a thread's marks name: the locks it holds, which the sets are narrowed by, and the cells it
/// was lent under a guard of its own with their locks not taken, which no set is.
#[derive(Clone)]
pub(crate) struct Marks {
    locks: Locks,
    lent: Locks,
}

impl Marks {
    /// No mark.
    pub(crate) const fn new() -> Self {
        Self {
            locks: Locks::new(),
            lent: Locks::new(),
        }
    }

    /// Where each lies: the locks and then the lent cells, each in the order it was marked in.
    #[cfg(feature = "runtime")]
    pub(crate) fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.locks.iter().chain(self.lent.iter())
    }
}

/// Locks by address, in the order they were taken: the first [`NEAR_HELD`] beside each other, the
/// rest on the heap. No bound holds every lock a thread may be inside at once: a read that leads a
/// pass keeps the read slot of each face it claims until it gives them back, as many as the
/// session has faces, and a list that left one out would fail the values that lock keeps.
#[derive(Clone)]
struct Locks {
    near: [usize; NEAR_HELD],
    /// How many of `near` are held; `far` holds any only while all are.
    near_len: usize,
    far: std::vec::Vec<usize>,
}

impl Locks {
    /// No lock.
    const fn new() -> Self {
        Self {
            near: [0; NEAR_HELD],
            near_len: 0,
            far: std::vec::Vec::new(),
        }
    }

    /// Add the lock at `at`, last.
    fn push(&mut self, at: usize) {
        match self.near.get_mut(self.near_len) {
            Some(slot) => {
                *slot = at;
                self.near_len = self.near_len.saturating_add(1);
            }
            None => self.far.push(at),
        }
    }

    /// Take out the last mark of the lock at `at`; nothing where it holds none.
    fn remove_last(&mut self, at: usize) {
        if let Some(found) = self.far.iter().rposition(|&lock| lock == at) {
            self.far.remove(found);
            return;
        }
        let near = self.near.get(..self.near_len).unwrap_or(&[]);
        let Some(found) = near.iter().rposition(|&lock| lock == at) else {
            return;
        };
        self.near
            .copy_within(found.saturating_add(1)..self.near_len, found);
        if self.far.is_empty() {
            self.near_len = self.near_len.saturating_sub(1);
        } else if let Some(last) = self.near.get_mut(self.near_len.saturating_sub(1)) {
            *last = self.far.remove(0);
        }
    }

    /// Its locks, in the order they were taken.
    #[cfg(feature = "runtime")]
    fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.near
            .iter()
            .take(self.near_len)
            .chain(&self.far)
            .copied()
    }

    /// Whether it holds no lock.
    #[cfg(feature = "runtime")]
    fn is_empty(&self) -> bool {
        self.near_len == 0
    }

    /// Hold the locks of `other` and no others, keeping the room it has.
    #[cfg(feature = "runtime")]
    fn set_to(&mut self, other: &Self) {
        self.near = other.near;
        self.near_len = other.near_len;
        self.far.clear();
        self.far.extend_from_slice(&other.far);
    }

    /// Keep only the locks `held` holds too.
    #[cfg(feature = "runtime")]
    fn keep_held(&mut self, held: &Self) {
        let mut kept = Self::new();
        for lock in self.iter().filter(|&lock| held.iter().any(|at| at == lock)) {
            kept.push(lock);
        }
        *self = kept;
    }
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
    /// Whether a take holds the value now, where the check reports (`WZ_LOCKSET=report`): each
    /// take is then made one at a time, as a lock of the value's own would make it, so a value the
    /// check fails is reported and not raced on, and the suite runs on to the next.
    serial: AtomicUsize,
}

#[cfg(feature = "runtime")]
#[derive(Clone)]
struct State {
    /// The thread of the takes so far, while one alone took the value; zero before any take.
    thread: usize,
    /// Whether a second thread took the value, from which take on the set is narrowed.
    shared: bool,
    /// The set, or while one thread alone took the value the locks of its last take.
    locks: Locks,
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
            serial: AtomicUsize::new(0),
            state: UnsafeCell::new(State {
                thread: 0,
                shared: false,
                locks: Locks::new(),
            }),
        }
    }

    /// The set of a value its caller borrows alone, which no other thread reaches: it starts over as
    /// that of a value no thread has taken yet, since the borrow is what keeps every take of before
    /// apart from those after it.
    // A link's send half is the one such value, where it keeps no hold of its own.
    #[cfg(any(
        all(feature = "session-unicast", not(feature = "keeps-rest")),
        all(test, feature = "model")
    ))]
    pub(crate) fn start_over(&mut self) {
        *self = Self::new();
    }

    /// The calling thread takes the value, of type `what`, until the hold handed back drops: the
    /// set is narrowed to the locks it holds now, and a set narrowed to none fails, or where the
    /// environment asks for a report (`WZ_LOCKSET=report`) is written once for each type to the
    /// standard error, with the take's stack and the ranks it holds, and the take goes on.
    pub(crate) fn take(&self, what: &'static str) -> Serial<'_> {
        let serial = Serial::take(&self.serial);
        let me = this_thread();
        let Ok(empty) = HELD.try_with(|held| {
            let held = &held.borrow().locks;
            while self
                .busy
                .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_err()
            {
                wz_host_sync::spin_loop();
            }
            // SAFETY: `busy` is this thread's until the store below.
            let state = unsafe { &mut *self.state.get() };
            let before = state.clone();
            if state.thread == 0 || (!state.shared && state.thread == me) {
                // The one thread's last take, which a second thread's first is narrowed against.
                state.thread = me;
                state.locks.set_to(held);
            } else if !state.shared && state.locks.is_empty() {
                // The one thread took it under no lock last: it was made there and handed on, as a
                // value is before it is shared, and the second thread's locks start the set.
                state.shared = true;
                state.locks.set_to(held);
            } else {
                state.shared = true;
                state.locks.keep_held(held);
            }
            let empty = state.shared && state.locks.is_empty();
            if empty {
                *state = before;
            }
            self.busy.store(false, Ordering::Release);
            empty
        }) else {
            return serial;
        };
        if empty && reported(what) {
            return serial;
        }
        assert!(
            !empty,
            "a session's value ({what}) is taken by a second thread under no lock every take of it \
             held"
        );
        serial
    }
}

/// A take of a value made one at a time where the check reports ([`Lockset::take`]), from the
/// take to its drop; nothing otherwise.
#[cfg(feature = "runtime")]
pub(crate) struct Serial<'a>(Option<&'a AtomicUsize>);

#[cfg(feature = "runtime")]
impl<'a> Serial<'a> {
    /// The value taken by the calling thread once no other holds it. A take inside the calling
    /// thread's own takes nothing more, so the value's own check fails it as nested.
    fn take(serial: &'a AtomicUsize) -> Self {
        let me = this_thread();
        if !report() || serial.load(Ordering::Relaxed) == me {
            return Self(None);
        }
        while serial
            .compare_exchange_weak(0, me, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            #[cfg(any(unix, windows))]
            wz_host_sync::yield_now();
            #[cfg(not(any(unix, windows)))]
            std::thread::yield_now();
        }
        Self(Some(serial))
    }
}

#[cfg(feature = "runtime")]
impl Drop for Serial<'_> {
    fn drop(&mut self) {
        if let Some(serial) = self.0 {
            serial.store(0, Ordering::Release);
        }
    }
}

/// Whether the environment asks the check for a report (`WZ_LOCKSET=report`), read once.
#[cfg(feature = "runtime")]
fn report() -> bool {
    static REPORT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *REPORT.get_or_init(|| std::env::var("WZ_LOCKSET").is_ok_and(|word| word == "report"))
}

/// Whether a failed take of a value of type `what` is reported and not failed
/// (`WZ_LOCKSET=report`): written to the standard error with its stack the first time a value of
/// the type fails, so one run of a suite reads every type that would fail and not only the first.
#[cfg(feature = "runtime")]
fn reported(what: &'static str) -> bool {
    // The host's lock and not `std`'s: this file is in the graph of the C ABI, whose crates take
    // their locks from `wz-host-sync`.
    static SEEN: wz_host_sync::in_place::Mutex<std::vec::Vec<&'static str>> =
        wz_host_sync::in_place::Mutex::new(std::vec::Vec::new());
    if !report() {
        return false;
    }
    let first = {
        let mut seen = SEEN.lock();
        let first = !seen.contains(&what);
        if first {
            seen.push(what);
        }
        first
    };
    if first {
        let [seat, slot, send, place, session] = crate::sync::ranks_held();
        std::eprintln!(
            "lockset: a value of {what} is taken by a second thread under no lock every take of it \
             held, holding seat {seat}, read slot {slot}, send lock {send}, send place {place}, \
             session {session}, at:\n{}",
            std::backtrace::Backtrace::force_capture()
        );
    }
    true
}

#[cfg(all(test, feature = "runtime"))]
mod tests {
    extern crate std;

    use crate::sync::{Confined, ConfinedOwner, HoldRank, LockKind, RankHeld};

    /// The owner of the values the tests below take: each test's threads take a value one after
    /// another, each joined before the next starts.
    pub(super) struct OneAfterAnother;

    // SAFETY: every take of a value of these tests is made by one thread at a time, the threads
    // run one after another and each is joined before the next is started.
    unsafe impl ConfinedOwner for OneAfterAnother {
        #[cfg(feature = "session-unicast")]
        type PlaceLock = wz_host_sync::Flag;
        #[cfg(feature = "session-unicast")]
        type Holders = crate::sync::HeldByOneTask;
    }

    pub(super) type Held = Confined<OneAfterAnother>;
    #[cfg(feature = "model")]
    type Value = <Held as LockKind>::Mutex<u32>;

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
            let _held = RankHeld::tried(HoldRank::Session, &a);
            Held::with(&value, |count| *count += 1);
        }
        Held::with(&value, |count| *count += 1);
        assert_eq!(Held::with(&value, |count| *count), 5);
    }

    /// A cell lent under its caller's guard is counted at its rank and named to whoever asks whose
    /// the holds are, and set aside with the rest for a step of another thread's. That it keeps no
    /// value is `searches::a_value_two_threads_take_under_a_lend_alone_fails`. Turned red by a lend
    /// that names nothing, or one left on a step run as another thread's.
    #[test]
    fn a_lent_cell_is_named() {
        let (cell, lock) = (0_u8, 0_u16);
        let held = || {
            let mut at = std::vec::Vec::new();
            let named = RankHeld::each_lock_held(|one| at.push(one));
            (at, named)
        };
        let cell_at = core::ptr::from_ref(&cell) as usize;
        let lock_at = core::ptr::from_ref(&lock) as usize;
        {
            let _lent = RankHeld::lent(HoldRank::ReadSlot, &cell);
            assert_eq!(held(), (std::vec![cell_at], true));
            assert!(RankHeld::later_held(HoldRank::Seat), "counted at its rank");
            let _taken = RankHeld::waited(HoldRank::SendPlace, &lock);
            assert_eq!(held(), (std::vec![lock_at, cell_at], true));
            RankHeld::on_another_thread(|| {
                assert_eq!(held(), (std::vec::Vec::new(), true));
                assert!(!RankHeld::later_held(HoldRank::Seat));
            });
            assert_eq!(held(), (std::vec![lock_at, cell_at], true));
        }
        assert_eq!(held(), (std::vec::Vec::new(), true), "both let go of");
    }

    /// A thread may hold more locks than a list keeps beside each other: a read that leads a pass
    /// keeps the read slot of each face it claims. A take under all of them passes, and every mark
    /// is let go of with its hold. Turned red by a check that counts a bounded number of a thread's
    /// locks, which fails the take past the bound (and again in the unwind, an abort), or by a
    /// let-go that keeps a mark past the list's near part.
    #[test]
    fn a_thread_holds_more_locks_than_its_list_keeps_near() {
        let locks = [0_u8; 3 * super::NEAR_HELD];
        let value = Held::wrap(0);
        {
            let _marks: std::vec::Vec<RankHeld> = locks
                .iter()
                .map(|lock| RankHeld::tried(HoldRank::Session, lock))
                .collect();
            super::HELD.with_borrow(|held| assert_eq!(held.iter().count(), locks.len()));
            Held::with(&value, |count| *count += 1);
        }
        super::HELD.with_borrow(|held| assert!(held.locks.is_empty(), "every mark let go of"));
        assert_eq!(Held::with(&value, |count| *count), 1);
    }

    /// The check across threads that take a value one after another, each joined before the next
    /// starts, on the model checker's threads.
    #[cfg(feature = "model")]
    mod searches {
        use super::super::Lockset;
        use super::*;
        use std::panic::{catch_unwind, AssertUnwindSafe};
        use wz_host_sync::model::{check, scope};

        /// Take `value` on a thread of its own holding `locks`, and answer whether the take passed.
        fn taken_holding(value: &Value, locks: &[&u8]) -> bool {
            passes_holding(locks, || Held::with(value, |count| *count += 1))
        }

        /// Run `take` on a thread of its own holding `locks`, and answer whether it passed.
        fn passes_holding(locks: &[&u8], take: impl Fn() + Sync) -> bool {
            let take = || {
                let _marks: std::vec::Vec<RankHeld> = locks
                    .iter()
                    .map(|lock| RankHeld::tried(HoldRank::Session, *lock))
                    .collect();
                take();
            };
            scope(|threads| {
                threads
                    .spawn(|| catch_unwind(AssertUnwindSafe(take)).is_ok())
                    .join()
            })
        }

        /// A value two threads take, each under a lock the other did not hold, fails at the second
        /// thread's take. Turned red by a check that starts the set from the second thread's locks
        /// alone where the first took the value under a lock, or never narrows it, or names the
        /// second thread as the first, which ended before it started.
        #[test]
        fn a_value_taken_under_two_locks_with_none_in_common_fails() {
            check(|| {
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
            });
        }

        /// A value two threads take under a cell lent to each alone fails, as under no lock. The
        /// CONTROL is the same two takes under the lock taken. Turned red by a lend the lockset check
        /// counts as a lock.
        #[test]
        fn a_value_two_threads_take_under_a_lend_alone_fails() {
            check(|| {
                let (cell, lock) = (0_u8, 0_u16);
                for (lends, kept) in [(false, true), (true, false)] {
                    let value = Held::wrap(0);
                    let take = || {
                        let _mark = match lends {
                            true => RankHeld::lent(HoldRank::ReadSlot, &cell),
                            false => RankHeld::tried(HoldRank::ReadSlot, &cell),
                        };
                        Held::with(&value, |count| *count += 1);
                    };
                    // Under a lock of its own first, so the second thread's take narrows a set.
                    {
                        let _own = RankHeld::tried(HoldRank::Session, &lock);
                        take();
                    }
                    assert_eq!(passes_holding(&[], take), kept, "lent: {lends}");
                }
            });
        }

        /// A value a second thread takes with no lock fails there, however the first took it: two
        /// threads reached it and no lock was held at both. Turned red by a check that lets a value
        /// be shared under no lock.
        #[test]
        fn a_value_a_second_thread_takes_with_no_lock_fails() {
            check(|| {
                let value = Held::wrap(0);
                Held::with(&value, |count| *count += 1);
                assert!(!taken_holding(&value, &[]));
            });
        }

        /// A value every take of which held one lock in common passes, whatever else each held, and a
        /// take after it that holds that lock passes too. Turned red by a set narrowed to the locks of
        /// one take, or a check that fails a set that still holds a lock.
        #[test]
        fn a_value_always_taken_under_one_lock_passes() {
            check(|| {
                let (a, b, c) = (0_u8, 0_u8, 0_u8);
                let value = Held::wrap(0);
                assert!(taken_holding(&value, &[&a, &b]));
                assert!(taken_holding(&value, &[&a]));
                assert!(taken_holding(&value, &[&c, &a]));
                assert!(taken_holding(&value, &[&a]));
                let _held = RankHeld::tried(HoldRank::Session, &a);
                assert_eq!(Held::with(&value, |count| *count), 4, "every take ran");
            });
        }

        /// A value one thread took under more locks than a list keeps beside each other keeps the
        /// last of them in its set: a second thread that takes it under that lock alone passes, and
        /// a third that takes it under none fails. Turned red by a set that keeps a bounded number
        /// of the locks of a take, which leaves the last out.
        #[test]
        fn a_value_taken_under_the_last_of_many_locks_keeps_it() {
            check(|| {
                let locks = [0_u8; 3 * super::super::NEAR_HELD];
                let all: std::vec::Vec<&u8> = locks.iter().collect();
                let last = all.last().copied().expect("locks");
                let value = Held::wrap(0);
                assert!(taken_holding(&value, &all), "a thread under every lock");
                assert!(taken_holding(&value, &[last]), "a second under the last");
                assert!(!taken_holding(&value, &[]), "a third under none");
            });
        }

        /// A value two threads took under one lock, then borrowed alone, is taken under none: the
        /// borrow keeps it, as a link's drop keeps the link. Takes of two threads under no lock in
        /// common fail after it as before. Turned red by a start over that keeps the set, or one that
        /// leaves the value unchecked.
        #[test]
        fn a_value_borrowed_alone_starts_its_set_over() {
            check(|| {
                let (a, b) = (0_u8, 0_u8);
                let mut set = Lockset::new();
                let takes = |set: &Lockset, locks: &[&u8]| {
                    passes_holding(locks, || drop(set.take("a value of the test")))
                };
                assert!(takes(&set, &[&a]));
                assert!(takes(&set, &[&a]), "shared under its lock");
                assert!(!takes(&set, &[]), "CONTROL: a take with no lock fails");
                set.start_over();
                assert!(takes(&set, &[]), "the one that borrowed it alone");
                assert!(takes(&set, &[&a]), "shared again");
                assert!(!takes(&set, &[&b]), "and kept by that lock");
            });
        }

        /// A value made with no lock and shared under one keeps that lock, and a take with no lock
        /// after it fails. Turned red by a check that treats every take as the value's making, or one
        /// that starts the set empty from a making under no lock.
        #[test]
        fn a_value_made_with_no_lock_is_kept_by_the_lock_it_is_shared_under() {
            check(|| {
                let a = 0_u8;
                let value = Held::wrap(0);
                Held::with(&value, |count| *count += 1);
                assert!(taken_holding(&value, &[&a]), "shared under its lock");
                assert!(taken_holding(&value, &[&a]));
                assert!(!taken_holding(&value, &[]), "a take with no lock after it");
            });
        }
    }
}

// A host thread's end is the subject: the host lets go of the thread's storage in an order of its
// own, the check's list among it.
#[cfg(all(test, feature = "runtime"))]
mod thread_end_tests {
    extern crate std;

    use super::tests::Held;
    use crate::sync::{HoldRank, LockKind, RankHeld};

    /// A thread's storage with a drop of its own may take locks and a value as the thread ends: a
    /// session such storage keeps is closed there. The check's own storage of the thread may be
    /// gone by then, and those takes are left unchecked, as any of the thread's after it. CONTROL:
    /// one of the two drops, kept before and after the check's storage, ran once it was gone.
    /// Turned red by a mark, a let-go or a take that reads that storage where it is gone, which
    /// panics in the thread's end (in a session's close an abort, its unwind letting go again).
    #[test]
    fn takes_made_as_the_thread_ends_after_the_checks_storage_pass() {
        use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::panic::{catch_unwind, AssertUnwindSafe};

        static LOCK: u8 = 0;
        static GONE: AtomicUsize = AtomicUsize::new(0);
        static FAILED: AtomicBool = AtomicBool::new(false);

        struct TakesOnDrop;

        impl Drop for TakesOnDrop {
            fn drop(&mut self) {
                if super::HELD.try_with(|_| ()).is_err() {
                    GONE.fetch_add(1, Ordering::Relaxed);
                }
                let value = Held::wrap(0);
                let taken = catch_unwind(AssertUnwindSafe(|| {
                    let _held = RankHeld::tried(HoldRank::Session, &LOCK);
                    Held::with(&value, |count| *count += 1);
                }));
                if taken.is_err() {
                    FAILED.store(true, Ordering::Relaxed);
                }
            }
        }

        std::thread_local! {
            static BEFORE: TakesOnDrop = const { TakesOnDrop };
            static AFTER: TakesOnDrop = const { TakesOnDrop };
        }

        // The storage of a thread is let go of in the order it was first reached, or the reverse
        // of it: one of the two drops runs after the check's storage either way.
        std::thread::spawn(|| {
            BEFORE.with(|_| ());
            let _held = RankHeld::tried(HoldRank::Session, &LOCK);
            AFTER.with(|_| ());
        })
        .join()
        .expect("the thread ends");
        assert!(
            GONE.load(Ordering::Relaxed) >= 1,
            "CONTROL: a drop ran after the check's storage was gone"
        );
        assert!(
            !FAILED.load(Ordering::Relaxed),
            "a take as the thread ended reached the check's storage after it was gone"
        );
    }
}

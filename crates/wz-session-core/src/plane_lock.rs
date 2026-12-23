// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lock a plane of the session keeps its state under. A plane is reached from under the
//! session's lock and from the deliveries that run with no lock held, so it holds its state under a
//! lock of its own; which lock that is (an OS mutex on a host, a critical section on a target) is
//! the engine's port's, which this crate does not name, so the engine names it as a
//! [`LockFamily`]. A queue the deliveries look at on every pass sits behind such a lock with a
//! word of its own that says, without the lock, whether it holds anything ([`Queued`]).
//!
//! [`LockFamily`]: crate::plane_lock::LockFamily
//! [`Queued`]: crate::plane_lock::Queued

use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicBool, Ordering};

/// The locks an engine keeps a plane's state under.
pub trait LockFamily {
    /// A lock over a value of `T`.
    type Lock<T>;

    /// A lock made in `place` around the value `make` writes in the place it is handed and lends
    /// back: a kernel's lock may point at itself, so it is made where it stays, and the value is
    /// written there and not in a frame on its way. A family has no other way to make a lock.
    ///
    /// # Safety
    /// `place` is valid for writes of a [`Self::Lock`] and aligned for it, and what it held is
    /// overwritten without being dropped. The lock is not moved from `place` until it is dropped
    /// there (`drop_in_place`).
    unsafe fn init_at<T>(
        place: NonNull<Self::Lock<T>>,
        make: impl FnOnce(&mut MaybeUninit<T>) -> &mut T,
    );

    /// `f` on the value under `lock`, which is held for the length of the call.
    fn with<T, R>(lock: &Self::Lock<T>, f: impl FnOnce(&mut T) -> R) -> R;
}

/// The locks of a family that also keeps state many threads read at once: a reader-writer lock,
/// beside the family's mutex. A table the forwarding threads read on every message and write when
/// they add to it sits behind one, so that the reads do not wait for each other.
pub trait RwLockFamily: LockFamily {
    /// A reader-writer lock over a value of `T`.
    type RwLock<T>;

    /// A reader-writer lock made in `place` around the value `make` writes, as
    /// [`LockFamily::init_at`] makes a mutex.
    ///
    /// # Safety
    /// As for [`LockFamily::init_at`], of a [`Self::RwLock`].
    unsafe fn init_rw_at<T>(
        place: NonNull<Self::RwLock<T>>,
        make: impl FnOnce(&mut MaybeUninit<T>) -> &mut T,
    );

    /// `f` on the value under `lock`, read: any number of readers hold the lock at once, and a
    /// thread that holds it to read may take it to read again.
    fn read<T, R>(lock: &Self::RwLock<T>, f: impl FnOnce(&T) -> R) -> R;

    /// `f` on the value under `lock`, written: the lock is held by no one else for the length of
    /// the call.
    fn write<T, R>(lock: &Self::RwLock<T>, f: impl FnOnce(&mut T) -> R) -> R;
}

/// What a queue tells its word: whether it holds anything.
pub trait Pending {
    /// Whether the queue holds anything.
    fn is_pending(&self) -> bool;
}

/// A queue the deliveries drain, behind a lock of the family `L`, with whether it holds anything
/// read without the lock ([`Self::is_pending`]). Every delivery looks at each queue and almost
/// always finds it empty: the word answers that with no lock taken, and the lock is taken only for
/// what is there.
pub struct Queued<L: LockFamily, T> {
    queue: L::Lock<T>,
    /// Whether the queue holds anything, as its last holder left it.
    pending: AtomicBool,
}

impl<L: LockFamily, T: Pending> Queued<L, T> {
    /// The queue `make` writes, behind its lock, made in `place` as [`LockFamily::init_at`] makes
    /// a lock; its word says what the queue holds as made.
    ///
    /// # Safety
    /// As for [`LockFamily::init_at`], of a `Self`.
    pub unsafe fn init_at(place: NonNull<Self>, make: impl FnOnce(&mut MaybeUninit<T>) -> &mut T) {
        let at = place.as_ptr();
        let mut pending = false;
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            L::init_at(NonNull::new_unchecked(addr_of_mut!((*at).queue)), |queue| {
                let made = make(queue);
                pending = made.is_pending();
                made
            });
            addr_of_mut!((*at).pending).write(AtomicBool::new(pending));
        }
    }

    /// `f` on the queue, with its lock held; the word is left as the queue is when `f` returns,
    /// before the lock is let go.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        L::with(&self.queue, |queue| {
            let out = f(queue);
            self.pending.store(queue.is_pending(), Ordering::Release);
            out
        })
    }

    /// Whether the queue holds anything, read without its lock: what its last holder left. A
    /// reader that finds it clear just before another thread queues something misses it as one
    /// that took the lock just before would have; what a thread queues is read by that thread's
    /// own delivery after it.
    pub fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }
}

#[cfg(feature = "alloc")]
impl<T> Pending for alloc::collections::VecDeque<T> {
    fn is_pending(&self) -> bool {
        !self.is_empty()
    }
}

/// The value `make` writes, made beside the lock of a family whose lock moves freely, to be moved
/// into it: how such a family makes a lock in place.
pub fn made_value<T>(make: impl FnOnce(&mut MaybeUninit<T>) -> &mut T) -> T {
    let mut value = MaybeUninit::uninit();
    let field: *const T = value.as_ptr();
    let made: *const T = make(&mut value);
    assert!(
        core::ptr::eq(made, field),
        "the value is written in the place it was handed"
    );
    // SAFETY: `make` lent back the place it was handed, so it wrote the value there.
    unsafe { value.assume_init() }
}

/// A value `init` makes in a box of its own, where it stays: how a test holds a plane made in
/// place.
#[cfg(all(test, feature = "alloc"))]
pub(crate) fn boxed_at<T>(init: impl FnOnce(NonNull<T>)) -> alloc::boxed::Box<T> {
    let mut place = alloc::boxed::Box::<T>::new_uninit();
    init(NonNull::from(&mut *place).cast::<T>());
    // SAFETY: `init` wrote a whole `T` in the place it was handed, the box's.
    unsafe { place.assume_init() }
}

/// The mutex of the test families: the host's, or, in a build with the model checker, the
/// checker's own. A thread of a search that waits on a lock the checker does not see, whose holder
/// was stopped at a switch, keeps the turn the holder needs to let the lock go: the search stands
/// still until it is failed for the host's time it took.
#[cfg(all(test, feature = "alloc", not(feature = "model")))]
use std::sync::Mutex as TestMutex;
#[cfg(all(test, feature = "alloc", feature = "model"))]
use wz_host_sync::Mutex as TestMutex;

/// The host's mutex as a family of locks, for the tests of the planes that keep their state under
/// one ([`TestMutex`]). A take of a lock by the thread that holds it panics at once: the host's
/// mutex may hang there or panic, as it likes, and a plane that takes its lock again is a deadlock
/// a test names.
#[cfg(all(test, feature = "alloc"))]
pub(crate) enum StdLocks {}

#[cfg(all(test, feature = "alloc"))]
std::thread_local! {
    /// The locks of `StdLocks` the thread holds, by their address.
    static HELD: core::cell::RefCell<alloc::vec::Vec<usize>> =
        const { core::cell::RefCell::new(alloc::vec::Vec::new()) };
}

/// A lock of `StdLocks` the thread holds, let go of with the value.
#[cfg(all(test, feature = "alloc"))]
struct Held(usize);

#[cfg(all(test, feature = "alloc"))]
impl Held {
    /// The lock at `at` held by the thread from now; a panic where it holds it already.
    fn take(at: usize) -> Self {
        HELD.with_borrow_mut(|held| {
            assert!(
                !held.contains(&at),
                "a lock taken again by the thread that holds it"
            );
            held.push(at);
        });
        Self(at)
    }
}

#[cfg(all(test, feature = "alloc"))]
impl Drop for Held {
    fn drop(&mut self) {
        HELD.with_borrow_mut(|held| held.retain(|at| *at != self.0));
    }
}

#[cfg(all(test, feature = "alloc"))]
impl LockFamily for StdLocks {
    type Lock<T> = TestMutex<T>;

    unsafe fn init_at<T>(
        place: NonNull<TestMutex<T>>,
        make: impl FnOnce(&mut MaybeUninit<T>) -> &mut T,
    ) {
        // SAFETY: `place` is valid for writes of the lock (the caller's contract).
        unsafe { place.as_ptr().write(TestMutex::new(made_value(make))) }
    }

    fn with<T, R>(lock: &TestMutex<T>, f: impl FnOnce(&mut T) -> R) -> R {
        let _held = Held::take(core::ptr::from_ref(lock) as usize);
        #[cfg(not(feature = "model"))]
        let mut value = lock.lock().unwrap();
        #[cfg(feature = "model")]
        let mut value = lock.lock();
        f(&mut value)
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use alloc::collections::VecDeque;

    /// A lock of the family taken by the thread that holds it panics by name, where the host's
    /// mutex would hang or panic as it likes. Turned red by a take that does not look at what the
    /// thread holds (`Held::take`).
    #[test]
    #[should_panic(expected = "a lock taken again by the thread that holds it")]
    fn a_lock_taken_again_by_its_holder_panics_by_name() {
        // SAFETY: the box's place is valid for writes of the lock, which stays there.
        let lock = boxed_at(|at| unsafe { StdLocks::init_at(at, |value| value.write(0u8)) });
        StdLocks::with(&lock, |_| StdLocks::with(&lock, |_| ()));
    }

    /// CONTROL of the one above: two locks taken one inside the other, and one lock taken again
    /// once it was let go of, take nothing twice.
    #[test]
    fn two_locks_one_inside_the_other_and_a_lock_after_its_release_are_taken() {
        // SAFETY: as above.
        let first = boxed_at(|at| unsafe { StdLocks::init_at(at, |value| value.write(1u8)) });
        // SAFETY: as above.
        let second = boxed_at(|at| unsafe { StdLocks::init_at(at, |value| value.write(2u8)) });
        let both = StdLocks::with(&first, |one| StdLocks::with(&second, |two| *one + *two));
        assert_eq!(both, 3);
        assert_eq!(
            StdLocks::with(&first, |one| *one),
            1,
            "let go of, taken again"
        );
    }

    /// A lock of the family is one a search knows: a holder stopped at a switch with the lock held
    /// keeps the other thread asleep, and each adds its one. Turned red by the host's own mutex,
    /// which the model does not see its thread wait on.
    #[cfg(feature = "model")]
    #[test]
    fn a_search_switches_threads_with_a_lock_of_the_family_held() {
        use wz_host_sync::model::{check, scope, switch_point};
        check(|| {
            // SAFETY: the box's place is valid for writes of the lock, which stays there.
            let lock = boxed_at(|at| unsafe { StdLocks::init_at(at, |value| value.write(0u8)) });
            let add = || {
                StdLocks::with(&lock, |value| {
                    let read = *value;
                    switch_point();
                    *value = read + 1;
                });
            };
            scope(|threads| {
                threads.spawn(add);
                add();
            });
            assert_eq!(StdLocks::with(&lock, |value| *value), 2);
        });
    }

    /// The word follows the queue as each holder leaves it: set by what is queued, cleared once the
    /// last of it is taken, and read with no lock.
    #[test]
    fn the_word_says_what_the_last_holder_left() {
        // SAFETY: the box's place is valid for writes of the queue, which stays there.
        let queue = boxed_at(|at| unsafe {
            Queued::<StdLocks, _>::init_at(at, |queue| queue.write(VecDeque::<u8>::new()))
        });
        assert!(!queue.is_pending(), "a new queue holds nothing");
        queue.with(|queue| queue.push_back(1));
        queue.with(|queue| queue.push_back(2));
        assert!(queue.is_pending());
        assert_eq!(queue.with(VecDeque::pop_front), Some(1));
        assert!(queue.is_pending(), "one is left");
        assert_eq!(queue.with(VecDeque::pop_front), Some(2));
        assert!(!queue.is_pending(), "the last was taken");
        assert_eq!(queue.with(VecDeque::pop_front), None);
        assert!(!queue.is_pending());
    }

    /// A queue made with something in it says so before any holder took its lock.
    #[test]
    fn a_queue_made_full_says_so_at_once() {
        // SAFETY: as above.
        let queue = boxed_at(|at| unsafe {
            Queued::<StdLocks, _>::init_at(at, |queue| queue.write(VecDeque::from([7u8])))
        });
        assert!(queue.is_pending());
    }
}

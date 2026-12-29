// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The wait on a word of a POSIX host with no wait on an address: a word sleeps on one of a few
//! pthread mutex and condition variable pairs, the one its address picks, and a wake wakes every
//! thread asleep on that pair, each of which reads its own word again.
//!
//! No build of a host with a wait of its own has it, so the test of such a host takes this file by
//! its path (`tests/system/files/pairs.rs`), beside what it asks of its parent.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// How many pairs the words share: words that pick one pair wake each other's threads, which
/// read their words again and sleep again.
const PAIRS: usize = 64;

/// One mutex and condition variable, in a `static` that never moves, which a pthread object
/// needs.
struct Pair {
    lock: UnsafeCell<libc::pthread_mutex_t>,
    cond: UnsafeCell<libc::pthread_cond_t>,
    /// Whether `cond` was made again on the monotonic clock (`Self::cond`).
    monotonic: AtomicBool,
}

// SAFETY: a pthread mutex and condition variable are made to be shared between threads; they
// are reached only through the calls below, and `cond` with `lock` held.
unsafe impl Sync for Pair {}

static PAIRED: [Pair; PAIRS] = [const { Pair::new() }; PAIRS];

impl Pair {
    const fn new() -> Self {
        Self {
            lock: UnsafeCell::new(libc::PTHREAD_MUTEX_INITIALIZER),
            cond: UnsafeCell::new(libc::PTHREAD_COND_INITIALIZER),
            monotonic: AtomicBool::new(false),
        }
    }

    /// The pair `word` sleeps on. A word is four bytes aligned, so the bits below that are
    /// the same for every word and pick nothing.
    fn of(word: &AtomicU32) -> &'static Self {
        &PAIRED[((word.as_ptr() as usize) >> 2) % PAIRS]
    }

    /// The condition variable, its timed waits on the monotonic clock, which a static
    /// initialiser cannot ask for: made again with that clock on its first use, under the
    /// lock as every use is, so it is made once.
    ///
    /// # Safety
    /// The calling thread holds `lock`.
    unsafe fn cond(&self) -> *mut libc::pthread_cond_t {
        // The lock orders the first use before every other, so the flag needs no ordering of
        // its own.
        if !self.monotonic.load(Ordering::Relaxed) {
            on_the_monotonic_clock(self.cond.get());
            self.monotonic.store(true, Ordering::Relaxed);
        }
        self.cond.get()
    }
}

/// As Linux's (`futex::wait`): the word is read with its pair's lock held, and a waker
/// changes the word before it takes that lock to wake, so either this thread reads the
/// change and does not sleep, or it sleeps before the wake and the wake reaches it.
#[inline(never)]
pub(crate) fn wait(word: &AtomicU32, expected: u32, deadline_ns: Option<u64>) {
    let pair = Pair::of(word);
    // SAFETY: the pair's objects are initialised and never move; `cond` is reached with
    // `lock` held, which the waits let go and take back.
    unsafe {
        libc::pthread_mutex_lock(pair.lock.get());
        if word.load(Ordering::Relaxed) == expected {
            let cond = pair.cond();
            match deadline_ns {
                None => {
                    libc::pthread_cond_wait(cond, pair.lock.get());
                }
                Some(deadline) => wait_until(cond, pair.lock.get(), deadline),
            }
        }
        libc::pthread_mutex_unlock(pair.lock.get());
    }
}

/// [`wait`] for at most `within_ns` from now: whether that time ran out. Its deadline is made of a
/// reading of the clock here, as these waits take no interval on every host that has them.
#[inline(never)]
pub(crate) fn wait_for(word: &AtomicU32, expected: u32, within_ns: u64) -> bool {
    let deadline_ns = super::monotonic_ns().saturating_add(within_ns);
    wait(word, expected, Some(deadline_ns));
    super::monotonic_ns() >= deadline_ns
}

/// Wake the threads asleep on `word`'s pair: a pair is shared, so one thread asleep on it
/// may be another word's, and every one is woken.
pub(crate) fn wake_one(word: &AtomicU32) {
    wake_all(word);
}

/// Wake every thread asleep on `word`'s pair.
#[inline(never)]
pub(crate) fn wake_all(word: &AtomicU32) {
    let pair = Pair::of(word);
    // SAFETY: as in `wait`.
    unsafe {
        libc::pthread_mutex_lock(pair.lock.get());
        libc::pthread_cond_broadcast(pair.cond());
        libc::pthread_mutex_unlock(pair.lock.get());
    }
}

/// Wait on `cond` until notified or until the monotonic clock reads `deadline_ns`.
///
/// # Safety
/// The calling thread holds `lock`, and `cond` is on the monotonic clock.
#[cfg(not(target_vendor = "apple"))]
unsafe fn wait_until(
    cond: *mut libc::pthread_cond_t,
    lock: *mut libc::pthread_mutex_t,
    deadline_ns: u64,
) {
    libc::pthread_cond_timedwait(cond, lock, &super::timespec_of(deadline_ns));
}

/// Apple's systems time a wait by an interval, as they have no clock to set on a condition
/// variable.
///
/// # Safety
/// The calling thread holds `lock`.
#[cfg(target_vendor = "apple")]
unsafe fn wait_until(
    cond: *mut libc::pthread_cond_t,
    lock: *mut libc::pthread_mutex_t,
    deadline_ns: u64,
) {
    let left = deadline_ns.saturating_sub(super::monotonic_ns());
    libc::pthread_cond_timedwait_relative_np(cond, lock, &super::timespec_of(left));
}

/// Make `cond` again, its timed waits on `CLOCK_MONOTONIC`, the clock `monotonic_ns` reads.
#[cfg(not(target_vendor = "apple"))]
unsafe fn on_the_monotonic_clock(cond: *mut libc::pthread_cond_t) {
    let mut attr: libc::pthread_condattr_t = core::mem::zeroed();
    libc::pthread_condattr_init(&mut attr);
    libc::pthread_condattr_setclock(&mut attr, libc::CLOCK_MONOTONIC);
    libc::pthread_cond_init(cond, &attr);
    libc::pthread_condattr_destroy(&mut attr);
}

/// Apple's systems keep the statically made condition variable: their timed wait takes an
/// interval.
#[cfg(target_vendor = "apple")]
unsafe fn on_the_monotonic_clock(_cond: *mut libc::pthread_cond_t) {}

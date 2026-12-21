// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The POSIX host's calls: the wait on a word that the locks, the condition variables and the
//! parker sleep on, the clocks, the threads, and the sleep.

use core::ffi::c_void;

// The wait on a word: the futex on Linux and Android, libSystem's address wait on Apple's systems,
// and on a host with neither a few pthread pairs that a word's address picks.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) use futex::{wait, wake_all, wake_one};
#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
pub(crate) use pairs::{wait, wake_all, wake_one};
#[cfg(target_vendor = "apple")]
pub(crate) use ulock::{wait, wake_all, wake_one};

/// `ns` nanoseconds as the `timespec` the system's calls take, its seconds held to the largest
/// a `time_t` holds.
fn timespec_of(ns: u64) -> libc::timespec {
    libc::timespec {
        tv_sec: libc::time_t::try_from(ns / 1_000_000_000).unwrap_or(libc::time_t::MAX),
        tv_nsec: (ns % 1_000_000_000) as libc::c_long,
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod futex {
    use core::sync::atomic::AtomicU32;

    /// The bit set of a wait that any wake wakes: with it `FUTEX_WAIT_BITSET` is the plain wait,
    /// with a deadline on the absolute `CLOCK_MONOTONIC` in place of an interval.
    const ANY: u32 = u32::MAX;

    /// Sleep while `word` reads `expected`, until a wake on it or, with a deadline, until the
    /// monotonic clock reads `deadline_ns`. It may end sooner (a signal, or a wake meant for a
    /// value the word no longer holds): the caller reads the word again.
    #[inline(never)]
    pub(crate) fn wait(word: &AtomicU32, expected: u32, deadline_ns: Option<u64>) {
        match deadline_ns {
            None => {
                wait_on::<libc::timespec>(libc::SYS_futex, word, expected, None);
            }
            Some(deadline) => wait_until(word, expected, deadline),
        }
    }

    /// A wait with a deadline, on a host whose `timespec` has a 64-bit `time_t`.
    #[cfg(not(all(
        target_pointer_width = "32",
        any(target_arch = "x86", target_arch = "arm")
    )))]
    fn wait_until(word: &AtomicU32, expected: u32, deadline_ns: u64) {
        wait_on(
            libc::SYS_futex,
            word,
            expected,
            Some(&super::timespec_of(deadline_ns)),
        );
    }

    #[cfg(all(
        target_pointer_width = "32",
        any(target_arch = "x86", target_arch = "arm")
    ))]
    use time64::wait_until;

    /// A 32-bit x86 or Arm host, whose `timespec` has a 32-bit `time_t`: a deadline is handed
    /// to the call with 64-bit time (Linux 5.1 and later), and to the one with the 32-bit
    /// `timespec` on a kernel that has no such call.
    #[cfg(all(
        target_pointer_width = "32",
        any(target_arch = "x86", target_arch = "arm")
    ))]
    mod time64 {
        use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

        /// `futex_time64`, one number on every 32-bit x86 and Arm kernel; `libc` names none.
        const SYS_FUTEX_TIME64: libc::c_long = 422;

        /// The kernel answered the 64-bit time call as one it does not have.
        static WITHOUT: AtomicBool = AtomicBool::new(false);

        /// The kernel's `__kernel_timespec`: both fields 64 bits on every host.
        #[repr(C)]
        struct Timespec64 {
            tv_sec: i64,
            tv_nsec: i64,
        }

        pub(super) fn wait_until(word: &AtomicU32, expected: u32, deadline_ns: u64) {
            if !WITHOUT.load(Ordering::Relaxed) {
                let at = Timespec64 {
                    tv_sec: i64::try_from(deadline_ns / 1_000_000_000).unwrap_or(i64::MAX),
                    tv_nsec: (deadline_ns % 1_000_000_000) as i64,
                };
                if super::wait_on(SYS_FUTEX_TIME64, word, expected, Some(&at)) != -1
                    || errno() != libc::ENOSYS
                {
                    return;
                }
                WITHOUT.store(true, Ordering::Relaxed);
            }
            super::wait_on(
                libc::SYS_futex,
                word,
                expected,
                Some(&super::super::timespec_of(deadline_ns)),
            );
        }

        #[cfg(target_os = "linux")]
        fn errno() -> libc::c_int {
            // SAFETY: the calling thread's `errno`, which lives as long as the thread.
            unsafe { *libc::__errno_location() }
        }

        #[cfg(target_os = "android")]
        fn errno() -> libc::c_int {
            // SAFETY: as on Linux.
            unsafe { *libc::__errno() }
        }
    }

    /// The wait call `number` on `word`, with the time `at` of the call's own `timespec` or
    /// none: what the call answers, -1 with `errno` set when it failed.
    fn wait_on<T>(
        number: libc::c_long,
        word: &AtomicU32,
        expected: u32,
        at: Option<&T>,
    ) -> libc::c_long {
        let at = at.map_or(core::ptr::null(), core::ptr::from_ref);
        // SAFETY: the kernel reads the word as the 32-bit integer an `AtomicU32` is, and the time
        // is a live value of the layout the call takes, or null for none; the word is this
        // process's alone (`PRIVATE`).
        unsafe {
            libc::syscall(
                number,
                word.as_ptr(),
                libc::FUTEX_WAIT_BITSET | libc::FUTEX_PRIVATE_FLAG,
                expected,
                at,
                core::ptr::null::<u32>(),
                ANY,
            )
        }
    }

    /// Wake one thread asleep on `word`.
    pub(crate) fn wake_one(word: &AtomicU32) {
        wake(word, 1);
    }

    /// Wake every thread asleep on `word`.
    pub(crate) fn wake_all(word: &AtomicU32) {
        wake(word, i32::MAX);
    }

    #[inline(never)]
    fn wake(word: &AtomicU32, count: i32) {
        // SAFETY: a wake reads no memory; the address only names the threads asleep on it.
        unsafe {
            libc::syscall(
                libc::SYS_futex,
                word.as_ptr(),
                libc::FUTEX_WAKE | libc::FUTEX_PRIVATE_FLAG,
                count,
            );
        }
    }
}

#[cfg(target_vendor = "apple")]
mod ulock {
    use core::ffi::{c_int, c_void};
    use core::sync::atomic::AtomicU32;

    // libSystem's wait on an address, which the C++ library's `std::atomic::wait` is made of on
    // these systems.
    extern "C" {
        fn __ulock_wait(operation: u32, addr: *mut c_void, value: u64, timeout_us: u32) -> c_int;
        fn __ulock_wake(operation: u32, addr: *mut c_void, wake_value: u64) -> c_int;
    }

    /// Compare the 32-bit word at the address and sleep while it holds the value.
    const UL_COMPARE_AND_WAIT: u32 = 1;
    /// Wake every thread asleep on the address, not one.
    const ULF_WAKE_ALL: u32 = 0x0000_0100;
    /// Answer an error as the return value and leave `errno` alone.
    const ULF_NO_ERRNO: u32 = 0x0100_0000;

    /// As Linux's (`futex::wait`). The wait takes microseconds left, 0 for no timeout: the
    /// time left is rounded up and is at least 1, so a deadline never reads as none, and a
    /// longer one than the count holds is waited in parts by the caller's loop.
    #[inline(never)]
    pub(crate) fn wait(word: &AtomicU32, expected: u32, deadline_ns: Option<u64>) {
        let timeout_us = deadline_ns.map_or(0, |deadline| {
            let left = deadline
                .saturating_sub(crate::monotonic_ns())
                .div_ceil(1_000);
            u32::try_from(left).unwrap_or(u32::MAX).max(1)
        });
        // SAFETY: the system reads the word as the 32-bit integer an `AtomicU32` is.
        unsafe {
            __ulock_wait(
                UL_COMPARE_AND_WAIT | ULF_NO_ERRNO,
                word.as_ptr().cast(),
                u64::from(expected),
                timeout_us,
            );
        }
    }

    /// Wake one thread asleep on `word`.
    pub(crate) fn wake_one(word: &AtomicU32) {
        wake(word, 0);
    }

    /// Wake every thread asleep on `word`.
    pub(crate) fn wake_all(word: &AtomicU32) {
        wake(word, ULF_WAKE_ALL);
    }

    #[inline(never)]
    fn wake(word: &AtomicU32, flags: u32) {
        // SAFETY: a wake reads no memory; the address only names the threads asleep on it.
        unsafe {
            __ulock_wake(
                UL_COMPARE_AND_WAIT | ULF_NO_ERRNO | flags,
                word.as_ptr().cast(),
                0,
            );
        }
    }
}

/// A POSIX host with no wait on an address: a word sleeps on one of a few pthread mutex and
/// condition variable pairs, the one its address picks, and a wake wakes every thread asleep on
/// that pair, each of which reads its own word again. Built in a test of every host, so a host
/// that has a wait of its own still runs it.
#[cfg(any(
    test,
    not(any(target_os = "linux", target_os = "android", target_vendor = "apple"))
))]
mod pairs {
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
        let left = deadline_ns.saturating_sub(crate::monotonic_ns());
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

    #[cfg(test)]
    mod tests {
        extern crate std;

        use super::*;

        use std::sync::Arc;
        use std::time::{Duration, Instant};

        /// A word that no longer reads the value is not waited on, and a word another thread
        /// changes and wakes ends the wait; a word nothing changes is waited on until its
        /// deadline. Turned red by a wait that does not read the word under the pair's lock (the
        /// first wait sleeps to its deadline) or a wake that misses a thread asleep on the pair
        /// (the second wait runs to its five seconds).
        #[test]
        fn a_word_sleeps_on_its_pair_until_it_changes_and_is_woken() {
            let word = Arc::new(AtomicU32::new(1));
            let started = Instant::now();
            wait(&word, 0, Some(super::super::monotonic_ns() + 5_000_000_000));
            assert!(
                started.elapsed() < Duration::from_secs(1),
                "a word that moved is not waited on"
            );

            word.store(0, Ordering::SeqCst);
            let waker = {
                let word = word.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(20));
                    word.store(1, Ordering::SeqCst);
                    wake_one(&word);
                })
            };
            let deadline = super::super::monotonic_ns() + 5_000_000_000;
            let started = Instant::now();
            while word.load(Ordering::SeqCst) == 0 && super::super::monotonic_ns() < deadline {
                wait(&word, 0, Some(deadline));
            }
            waker.join().expect("the waker ran");
            assert!(
                started.elapsed() < Duration::from_secs(4),
                "the wake ended the wait"
            );

            let still = AtomicU32::new(0);
            let deadline = super::super::monotonic_ns() + 30_000_000;
            while super::super::monotonic_ns() < deadline {
                wait(&still, 0, Some(deadline));
            }
            assert!(super::super::monotonic_ns() >= deadline);
        }
    }
}

/// `CLOCK_REALTIME`: the seconds and nanoseconds since the Unix epoch, `None` before it.
#[cfg(not(miri))]
pub(crate) fn wall_clock() -> Option<(u64, u32)> {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a live local the call writes; the clock always exists.
    if unsafe { libc::clock_gettime(libc::CLOCK_REALTIME, &mut now) } != 0 {
        return None;
    }
    let secs = u64::try_from(now.tv_sec).ok()?;
    let nanos = u32::try_from(now.tv_nsec)
        .ok()
        .filter(|n| *n < 1_000_000_000)?;
    Some((secs, nanos))
}

/// The interpreter keeps the host's date from a run that isolates it, so there the date starts
/// at one fixed instant and moves with the monotonic clock: the same date in every run.
#[cfg(miri)]
pub(crate) fn wall_clock() -> Option<(u64, u32)> {
    /// 2026-01-01T00:00:00Z.
    const START_S: u64 = 1_767_225_600;
    let since = monotonic_ns();
    Some((
        START_S + since / 1_000_000_000,
        (since % 1_000_000_000) as u32,
    ))
}

/// `CLOCK_MONOTONIC` in nanoseconds.
pub(crate) fn monotonic_ns() -> u64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a live local the call writes; the clock always exists.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    // The clock starts near naught with the host, so centuries pass before the sum wraps.
    (now.tv_sec as u64)
        .wrapping_mul(1_000_000_000)
        .wrapping_add(now.tv_nsec as u64)
}

/// A thread of the system, by its pthread.
pub(crate) type Thread = libc::pthread_t;

extern "C" fn entry(arg: *mut c_void) -> *mut c_void {
    // SAFETY: `arg` is what `spawn` handed `pthread_create`.
    unsafe { crate::enter(arg) };
    core::ptr::null_mut()
}

/// Start a thread that calls `crate::enter` with `arg`.
///
/// # Safety
/// `arg` is what `crate::enter` is to be called with, valid until it has run.
pub(crate) unsafe fn spawn(arg: *mut c_void) -> Option<(Thread, usize)> {
    let mut thread: libc::pthread_t = core::mem::zeroed();
    if libc::pthread_create(&mut thread, core::ptr::null(), entry, arg) != 0 {
        return None;
    }
    // The number `pthread_self` answers on the new thread.
    Some((thread, thread as usize))
}

/// [`spawn`] on a stack of `stack_bytes`, the host's default for 0: `None` also where the C
/// library refuses the size.
///
/// # Safety
/// As [`spawn`].
#[cfg(feature = "thread-attributes")]
pub(crate) unsafe fn spawn_sized(arg: *mut c_void, stack_bytes: usize) -> Option<(Thread, usize)> {
    if stack_bytes == 0 {
        return spawn(arg);
    }
    let mut attr: libc::pthread_attr_t = core::mem::zeroed();
    if libc::pthread_attr_init(&mut attr) != 0 {
        return None;
    }
    let mut thread: libc::pthread_t = core::mem::zeroed();
    let made = libc::pthread_attr_setstacksize(&mut attr, stack_bytes) == 0
        && libc::pthread_create(&mut thread, &attr, entry, arg) == 0;
    libc::pthread_attr_destroy(&mut attr);
    made.then_some((thread, thread as usize))
}

pub(crate) fn current_thread() -> usize {
    // SAFETY: no argument; any thread.
    unsafe { libc::pthread_self() as usize }
}

/// Give the calling thread `name`, NUL-ended: the system's own call where it has one that names
/// the calling thread, and nothing on a host without one.
#[cfg(any(feature = "thread-names", feature = "thread-attributes"))]
pub(crate) fn name_this_thread(name: &[u8; 16]) {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        // SAFETY: a NUL-ended text of 16 bytes, which the call copies.
        unsafe { libc::prctl(libc::PR_SET_NAME, name.as_ptr()) };
    }
    #[cfg(target_vendor = "apple")]
    {
        // SAFETY: a NUL-ended text, which the call copies.
        unsafe { libc::pthread_setname_np(name.as_ptr().cast()) };
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    let _ = name;
}

pub(crate) fn env_var<R>(name: &core::ffi::CStr, read: impl FnOnce(Option<&[u8]>) -> R) -> R {
    // SAFETY: `name` ends with its NUL; a value the C library answers is a string of the
    // environment's, which ends with its NUL and is read before this returns.
    let value = unsafe { libc::getenv(name.as_ptr()) };
    if value.is_null() {
        read(None)
    } else {
        // SAFETY: as above.
        read(Some(unsafe { core::ffi::CStr::from_ptr(value) }.to_bytes()))
    }
}

/// # Safety
/// `thread` is a started thread that nothing has joined or detached.
pub(crate) unsafe fn join(thread: Thread) {
    libc::pthread_join(thread, core::ptr::null_mut());
}

/// # Safety
/// As [`join`].
pub(crate) unsafe fn detach(thread: Thread) {
    libc::pthread_detach(thread);
}

pub(crate) fn sleep_ms(ms: u64) {
    sleep_us(ms.saturating_mul(1_000));
}

/// `sched_yield`: another thread ready on the processor runs first, where there is one.
pub(crate) fn yield_now() {
    // SAFETY: no argument; it cannot fail on Linux, and a refusal elsewhere only means none ran.
    let _ = unsafe { libc::sched_yield() };
}

/// The CPUs of the calling thread's affinity mask on Linux and Android, those online elsewhere and
/// where the mask is not read; `None` where neither is told (`crate::cpus_allowed`).
pub(crate) fn cpus_allowed() -> Option<usize> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        // SAFETY: a zeroed set is an empty one, live for the call that writes the calling thread's
        // mask into it, and the count reads only that set.
        let count = unsafe {
            let mut set: libc::cpu_set_t = core::mem::zeroed();
            if libc::sched_getaffinity(0, core::mem::size_of::<libc::cpu_set_t>(), &mut set) == 0 {
                libc::CPU_COUNT(&set)
            } else {
                0
            }
        };
        if let Some(count) = usize::try_from(count).ok().filter(|&count| count > 0) {
            return Some(count);
        }
    }
    cpus_online()
}

/// The CPUs online, on a host whose C library names the query.
#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "illumos",
    target_os = "solaris"
))]
fn cpus_online() -> Option<usize> {
    // SAFETY: a query of the system's configuration; no memory is handed over.
    let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    usize::try_from(online).ok().filter(|&online| online > 0)
}

/// A host whose C library names no query of the CPUs online tells none.
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "illumos",
    target_os = "solaris"
)))]
fn cpus_online() -> Option<usize> {
    None
}

#[cfg(all(test, any(target_os = "linux", target_os = "android")))]
mod cpus_tests {
    /// A thread held to one CPU of those it may run on is told one CPU, and the count it was told
    /// before is the count of its mask. CONTROL: the thread may run on at least one CPU before it
    /// is held, and the mask the count is read against is the one the call reads. Turned red by a
    /// count read off the CPUs online (`_SC_NPROCESSORS_ONLN`), which a mask does not move.
    #[test]
    fn a_thread_held_to_one_cpu_is_told_one() {
        std::thread::spawn(|| {
            let size = core::mem::size_of::<libc::cpu_set_t>();
            // SAFETY: a zeroed set is an empty one, live for the call that writes the calling
            // thread's mask into it; the macros read only that set.
            let (mask, first) = unsafe {
                let mut set: libc::cpu_set_t = core::mem::zeroed();
                assert_eq!(
                    libc::sched_getaffinity(0, size, &mut set),
                    0,
                    "CONTROL: a mask"
                );
                let first = (0..usize::try_from(libc::CPU_SETSIZE).expect("a size"))
                    .find(|&cpu| libc::CPU_ISSET(cpu, &set))
                    .expect("CONTROL: a CPU the thread may run on");
                (
                    usize::try_from(libc::CPU_COUNT(&set)).expect("a count"),
                    first,
                )
            };
            assert_eq!(
                super::cpus_allowed(),
                Some(mask),
                "CONTROL: the mask's count"
            );
            // SAFETY: as above, a set of the one CPU the thread already may run on.
            let held = unsafe {
                let mut set: libc::cpu_set_t = core::mem::zeroed();
                libc::CPU_SET(first, &mut set);
                libc::sched_setaffinity(0, size, &set)
            };
            assert_eq!(held, 0, "the thread was held to one CPU");
            assert_eq!(
                super::cpus_allowed(),
                Some(1),
                "one CPU told once held to one"
            );
        })
        .join()
        .expect("the thread ran");
    }
}

/// `nanosleep`, slept again for what is left when a signal cuts it short, as the standard
/// library's sleep does. Out of line: the millisecond sleep is this body too.
#[inline(never)]
pub(crate) fn sleep_us(us: u64) {
    let mut ask = libc::timespec {
        tv_sec: libc::time_t::try_from(us / 1_000_000).unwrap_or(libc::time_t::MAX),
        tv_nsec: (us % 1_000_000 * 1_000) as libc::c_long,
    };
    let mut left = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: both are live locals the call reads and writes.
    while unsafe { libc::nanosleep(&ask, &mut left) } != 0 {
        ask = left;
    }
}

/// [`sleep_us`], which `nanosleep` takes to the microsecond.
pub(crate) fn sleep_fine_us(us: u32) {
    sleep_us(u64::from(us));
}

/// Fill `buf` from the kernel's generator: whether it did. Each call is asked for at most
/// [`RANDOM_CALL_MAX`] bytes, the most `getrandom(2)` and `getentropy(2)` fill whole and, once the
/// generator is seeded, without an interruption, so a call that gives none failed and the fill
/// fails with it rather than spinning on a generator that will not answer.
pub(crate) fn random_fill(buf: &mut [u8]) -> bool {
    let mut rest = buf;
    while !rest.is_empty() {
        let got = random_bytes(rest);
        if got == 0 {
            return false;
        }
        rest = core::mem::take(&mut rest)
            .get_mut(got..)
            .unwrap_or_default();
    }
    true
}

/// The most bytes one call of the generator is asked for (`random_fill`).
const RANDOM_CALL_MAX: usize = 256;

/// Fill the front of `rest`, at most [`RANDOM_CALL_MAX`] bytes: how many it gave, none when it
/// could not. `getrandom(2)` on Linux and Android.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn random_bytes(rest: &mut [u8]) -> usize {
    let take = rest.len().min(RANDOM_CALL_MAX);
    // SAFETY: the first `take` bytes of `rest` are live and writable.
    let got = unsafe { libc::getrandom(rest.as_mut_ptr().cast(), take, 0) };
    usize::try_from(got).unwrap_or(0).min(take)
}

/// [`random_bytes`] on Neutrino, whose C library has neither `getrandom` nor `getentropy`: a read
/// of `/dev/urandom`, the descriptor opened for the read and closed after it, so a random service
/// that is not running fails the fill.
#[cfg(target_os = "nto")]
fn random_bytes(rest: &mut [u8]) -> usize {
    let take = rest.len().min(RANDOM_CALL_MAX);
    // SAFETY: the path is a NUL-terminated literal; the descriptor is this call's own.
    let fd = unsafe { libc::open(c"/dev/urandom".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return 0;
    }
    // SAFETY: the first `take` bytes of `rest` are live and writable; `fd` is open.
    let got = unsafe { libc::read(fd, rest.as_mut_ptr().cast(), take) };
    // SAFETY: `fd` is this call's own descriptor, closed exactly once.
    unsafe { libc::close(fd) };
    usize::try_from(got).unwrap_or(0).min(take)
}

/// [`random_bytes`] on every other POSIX host: `getentropy(2)`, which fills all it is asked for
/// or fails.
#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "nto")))]
fn random_bytes(rest: &mut [u8]) -> usize {
    let take = rest.len().min(RANDOM_CALL_MAX);
    // SAFETY: the first `take` bytes of `rest` are live and writable.
    if unsafe { libc::getentropy(rest.as_mut_ptr().cast(), take) } == 0 {
        take
    } else {
        0
    }
}

/// `bytes` bytes of an anonymous private mapping, which the system hands zero and makes resident a
/// page at a time as each is first touched; `None` when it has none to map. On Linux and Android
/// the mapping is advised to take no transparent huge page (`MADV_NOHUGEPAGE`): where the
/// system's setting is `always`, a first write would otherwise make a whole huge page resident
/// around it, and a block whose rows are written sparsely would be resident by the huge pages
/// those writes fall in rather than by the pages written.
// One body for every table that reserves its pages.
#[inline(never)]
pub(crate) fn map_pages(bytes: usize) -> Option<core::ptr::NonNull<u8>> {
    // SAFETY: an anonymous mapping names no file and no address, so it overlays nothing this
    // process holds; the system picks where it lies.
    let at = unsafe {
        libc::mmap(
            core::ptr::null_mut(),
            bytes,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if at == libc::MAP_FAILED {
        return None;
    }
    // A kernel built without transparent huge pages refuses the advice, and then has none to give
    // the block: the answer changes nothing the block is. The interpreter has no `madvise`, so
    // under it the block is mapped unadvised, which it is on such a kernel too.
    #[cfg(all(any(target_os = "linux", target_os = "android"), not(miri)))]
    // SAFETY: the range is the mapping just made, this call's alone; the advice writes no byte.
    unsafe {
        libc::madvise(at, bytes, libc::MADV_NOHUGEPAGE)
    };
    core::ptr::NonNull::new(at.cast::<u8>())
}

/// The addresses of a block whose pages are committed part by part ([`commit_pages`]): mapped as
/// [`map_pages`] maps one, as a private mapping's page is taken where it is first written and what
/// the system charges for one is settled at the mapping.
#[cfg(feature = "commit-rows")]
pub(crate) fn map_addresses(bytes: usize) -> Option<core::ptr::NonNull<u8>> {
    map_pages(bytes)
}

/// Commit pages of a block [`map_addresses`] mapped: they were taken by the mapping.
///
/// # Safety
/// None this host needs; the other host's is `crate::pages::commit`'s.
#[cfg(feature = "commit-rows")]
pub(crate) unsafe fn commit_pages(_at: core::ptr::NonNull<u8>, _bytes: usize) -> bool {
    true
}

/// Unmap what [`map_pages`] mapped; its pages go back to the system at once.
///
/// # Safety
/// `base` and `bytes` are what one [`map_pages`] mapped, unmapped once, and nothing uses them
/// after.
pub(crate) unsafe fn unmap_pages(base: core::ptr::NonNull<u8>, bytes: usize) {
    // A whole mapping of this process is never refused, so the call's answer says nothing.
    unsafe { libc::munmap(base.as_ptr().cast::<c_void>(), bytes) };
}

/// The bytes of the host's page, as the system states it.
pub(crate) fn page_bytes() -> usize {
    // SAFETY: `sysconf` reads a value of the system and writes nothing.
    let bytes = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    usize::try_from(bytes)
        .ok()
        .filter(|bytes| *bytes > 0)
        .unwrap_or(4096)
}

/// The bytes of the `bytes` at `base` resident now, in whole pages, read with `mincore`, which a
/// process asks of its own mappings with no privilege, a batch of pages at a time into a table of
/// the caller's frame. `None` when the system refuses the range.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn resident_bytes(base: core::ptr::NonNull<u8>, bytes: usize) -> Option<usize> {
    const BATCH: usize = 256;
    let page = page_bytes();
    let pages = bytes.div_ceil(page);
    let mut states = [0_u8; BATCH];
    let (mut read, mut resident) = (0_usize, 0_usize);
    while read < pages {
        let now = (pages - read).min(BATCH);
        let at = base.as_ptr().wrapping_add(read.wrapping_mul(page));
        // SAFETY: the call reads which of `now` pages from `at` are resident and writes a byte
        // for each into `states`, which holds at least `now`; a range not mapped is refused,
        // not read.
        if unsafe { libc::mincore(at.cast::<c_void>(), now * page, states.as_mut_ptr()) } != 0 {
            return None;
        }
        resident += states[..now]
            .iter()
            .filter(|state| **state & 1 == 1)
            .count();
        read += now;
    }
    Some(resident.saturating_mul(page))
}

/// A POSIX host that states no residency of a page this crate reads.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(crate) fn resident_bytes(_base: core::ptr::NonNull<u8>, _bytes: usize) -> Option<usize> {
    None
}

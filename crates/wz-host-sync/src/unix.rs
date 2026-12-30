// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The POSIX host's calls: the wait on a word that the locks, the condition variables and the
//! parker sleep on, the clocks, the threads, and the sleep.

use core::ffi::c_void;

// The wait on a word: the futex on Linux and Android, libSystem's address wait on Apple's systems,
// and on a host with neither a few pthread pairs that a word's address picks.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) use futex::{wait, wait_for, wake_all, wake_one};
#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
pub(crate) use pairs::{wait, wait_for, wake_all, wake_one};
#[cfg(target_vendor = "apple")]
pub(crate) use ulock::{wait, wait_for, wake_all, wake_one};

// Apple's own wait takes microseconds, so there only the tests read it.
#[cfg(any(test, not(target_vendor = "apple")))]
mod timespec;
#[cfg(any(test, not(target_vendor = "apple")))]
use timespec::timespec_of;

/// The microseconds Apple's wait on an address is given for `left_ns` nanoseconds to its deadline:
/// rounded up and at least 1, as 0 is no deadline at all, and at most what the count holds, whose
/// caller waits a longer time in parts.
#[cfg(any(test, target_vendor = "apple"))]
fn timeout_us_of(left_ns: u64) -> u32 {
    u32::try_from(left_ns.div_ceil(1_000))
        .unwrap_or(u32::MAX)
        .max(1)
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
                wait_on::<libc::timespec>(libc::SYS_futex, UNTIL, word, expected, None);
            }
            Some(deadline) => {
                timed(UNTIL, word, expected, deadline);
            }
        }
    }

    /// [`wait`] for at most `within_ns` of the monotonic clock from now, which the kernel counts:
    /// no clock is read here. Whether that time ran out; it may end sooner, as [`wait`] may.
    #[inline(never)]
    pub(crate) fn wait_for(word: &AtomicU32, expected: u32, within_ns: u64) -> bool {
        timed(FOR, word, expected, within_ns)
    }

    /// The wait whose time is a reading of `CLOCK_MONOTONIC` (`ANY`).
    const UNTIL: libc::c_int = libc::FUTEX_WAIT_BITSET;
    /// The wait whose time is an interval from the call, on the same clock.
    const FOR: libc::c_int = libc::FUTEX_WAIT;

    /// The wait `operation` with its time `time_ns`, on a host whose `timespec` has a 64-bit
    /// `time_t`: whether the time ran out.
    #[cfg(not(all(
        target_pointer_width = "32",
        any(target_arch = "x86", target_arch = "arm")
    )))]
    fn timed(operation: libc::c_int, word: &AtomicU32, expected: u32, time_ns: u64) -> bool {
        let time = super::timespec_of(time_ns);
        wait_on(libc::SYS_futex, operation, word, expected, Some(&time)) == -1
            && errno() == libc::ETIMEDOUT
    }

    #[cfg(all(
        target_pointer_width = "32",
        any(target_arch = "x86", target_arch = "arm")
    ))]
    use time64::timed;

    /// A 32-bit x86 or Arm host, whose `timespec` has a 32-bit `time_t`: a wait's time is handed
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

        /// [`super::timed`] of a host with a 64-bit `time_t`.
        pub(super) fn timed(
            operation: libc::c_int,
            word: &AtomicU32,
            expected: u32,
            time_ns: u64,
        ) -> bool {
            if !WITHOUT.load(Ordering::Relaxed) {
                let time = Timespec64 {
                    tv_sec: i64::try_from(time_ns / 1_000_000_000).unwrap_or(i64::MAX),
                    tv_nsec: (time_ns % 1_000_000_000) as i64,
                };
                if super::wait_on(SYS_FUTEX_TIME64, operation, word, expected, Some(&time)) != -1 {
                    return false;
                }
                let error = super::errno();
                if error != libc::ENOSYS {
                    return error == libc::ETIMEDOUT;
                }
                WITHOUT.store(true, Ordering::Relaxed);
            }
            let time = super::super::timespec_of(time_ns);
            super::wait_on(libc::SYS_futex, operation, word, expected, Some(&time)) == -1
                && super::errno() == libc::ETIMEDOUT
        }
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

    /// The wait `operation` by the call `number` on `word`, with the time `at` of the call's own
    /// `timespec` or none: what the call answers, -1 with `errno` set when it failed.
    fn wait_on<T>(
        number: libc::c_long,
        operation: libc::c_int,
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
                operation | libc::FUTEX_PRIVATE_FLAG,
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

    /// As Linux's (`futex::wait`). The wait takes microseconds left, 0 for no timeout
    /// (`timeout_us_of`).
    #[inline(never)]
    pub(crate) fn wait(word: &AtomicU32, expected: u32, deadline_ns: Option<u64>) {
        let timeout_us = deadline_ns.map_or(0, |deadline| {
            super::timeout_us_of(deadline.saturating_sub(crate::monotonic_ns()))
        });
        wait_on(word, expected, timeout_us);
    }

    /// As Linux's (`futex::wait_for`). A time past what the count holds ends sooner.
    #[inline(never)]
    pub(crate) fn wait_for(word: &AtomicU32, expected: u32, within_ns: u64) -> bool {
        let timeout_us = super::timeout_us_of(within_ns);
        wait_on(word, expected, timeout_us) == -libc::ETIMEDOUT
            && u64::from(timeout_us) >= within_ns.div_ceil(1_000)
    }

    /// The system's wait on `word` while it reads `expected`, for `timeout_us` microseconds or, at
    /// 0, with no end of its own: what the call answers, an error as its number below zero.
    fn wait_on(word: &AtomicU32, expected: u32, timeout_us: u32) -> c_int {
        // SAFETY: the system reads the word as the 32-bit integer an `AtomicU32` is.
        unsafe {
            __ulock_wait(
                UL_COMPARE_AND_WAIT | ULF_NO_ERRNO,
                word.as_ptr().cast(),
                u64::from(expected),
                timeout_us,
            )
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

// Also a test's of every other host (`tests/system/files/pairs.rs`).
#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
mod pairs;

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

/// The bytes glibc takes of a new thread's stack for the thread-locals of the program and of the
/// libraries it loaded, in whole pages: it lays them in the stack the thread is given, and refuses
/// one they fill. The other C libraries and Windows lay them beside it. Every loaded segment of
/// thread-locals counts, also that of a library loaded late, which glibc may keep elsewhere, so this
/// is at least what is taken of them.
#[cfg(all(feature = "thread-stacks", target_os = "linux", target_env = "gnu"))]
fn thread_locals_bytes() -> usize {
    /// Add the thread-locals of the loaded object `info` to the count at `sum`.
    unsafe extern "C" fn add(
        info: *mut libc::dl_phdr_info,
        _size: libc::size_t,
        sum: *mut c_void,
    ) -> libc::c_int {
        let sum = sum.cast::<usize>();
        for at in 0..usize::from((*info).dlpi_phnum) {
            let segment = &*(*info).dlpi_phdr.add(at);
            if segment.p_type == libc::PT_TLS {
                *sum += (segment.p_memsz + segment.p_align) as usize;
            }
        }
        0
    }
    let mut sum = 0usize;
    // SAFETY: the loader hands `add` each loaded object, whose headers stand while it is called,
    // and the count, a live local only it writes.
    unsafe { libc::dl_iterate_phdr(Some(add), core::ptr::from_mut(&mut sum).cast()) };
    sum.next_multiple_of(4 << 10)
}

/// Nothing: the C library lays a thread's thread-locals beside the stack it is given.
#[cfg(all(
    feature = "thread-stacks",
    not(all(target_os = "linux", target_env = "gnu"))
))]
const fn thread_locals_bytes() -> usize {
    0
}

/// [`spawn`] on a stack of `stack_bytes` beside what the C library takes of it for thread-locals,
/// the host's default for 0: `None` also where the C library refuses the size.
///
/// # Safety
/// As [`spawn`].
#[cfg(feature = "thread-stacks")]
pub(crate) unsafe fn spawn_sized(arg: *mut c_void, stack_bytes: usize) -> Option<(Thread, usize)> {
    if stack_bytes == 0 {
        return spawn(arg);
    }
    let mut attr: libc::pthread_attr_t = core::mem::zeroed();
    if libc::pthread_attr_init(&mut attr) != 0 {
        return None;
    }
    let mut thread: libc::pthread_t = core::mem::zeroed();
    let stack_bytes = stack_bytes.saturating_add(thread_locals_bytes());
    let made = libc::pthread_attr_setstacksize(&mut attr, stack_bytes) == 0
        && libc::pthread_create(&mut thread, &attr, entry, arg) == 0;
    libc::pthread_attr_destroy(&mut attr);
    made.then_some((thread, thread as usize))
}

/// A thread-local place of the process, zero in every thread: its number, or `None` where the host
/// gives none.
#[cfg(not(feature = "one-thread"))]
pub(crate) fn make_thread_place() -> Option<usize> {
    let mut key: libc::pthread_key_t = 0;
    // SAFETY: `key` is valid for the write; no destructor is named.
    let made = unsafe { libc::pthread_key_create(&mut key, None) } == 0;
    made.then_some(key as usize)
}

/// Give a thread-local place back.
///
/// # Safety
/// `place` is a number [`make_thread_place`] answered, given back once and named by no thread after.
#[cfg(not(feature = "one-thread"))]
pub(crate) unsafe fn free_thread_place(place: usize) {
    // SAFETY: the caller's.
    unsafe { libc::pthread_key_delete(place as libc::pthread_key_t) };
}

/// The calling thread's word in `place`.
///
/// # Safety
/// `place` is a number [`make_thread_place`] answered, not given back.
#[cfg(not(feature = "one-thread"))]
pub(crate) unsafe fn thread_word(place: usize) -> usize {
    // SAFETY: the caller's.
    unsafe { libc::pthread_getspecific(place as libc::pthread_key_t) as usize }
}

/// Write the calling thread's word in `place`: `false` where the host has no memory for it.
///
/// # Safety
/// As [`thread_word`].
#[cfg(not(feature = "one-thread"))]
pub(crate) unsafe fn set_thread_word(place: usize, word: usize) -> bool {
    // SAFETY: the caller's. The host keeps the word as it is and reaches nothing through it.
    unsafe { libc::pthread_setspecific(place as libc::pthread_key_t, word as *const c_void) == 0 }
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
    /// The calling thread's mask of CPUs.
    fn mask() -> libc::cpu_set_t {
        // SAFETY: a zeroed set is an empty one, live for the call that writes the calling thread's
        // mask into it.
        unsafe {
            let mut set: libc::cpu_set_t = core::mem::zeroed();
            let read = libc::sched_getaffinity(0, core::mem::size_of_val(&set), &mut set);
            assert_eq!(read, 0, "CONTROL: a mask");
            set
        }
    }

    /// Hold the calling thread to `set`: whether it was.
    fn hold_to(set: &libc::cpu_set_t) -> bool {
        // SAFETY: a live set, which the call reads.
        unsafe { libc::sched_setaffinity(0, core::mem::size_of_val(set), set) == 0 }
    }

    /// Gives the calling thread its mask back: a run of the tests on one thread goes on in it.
    struct GivesBack(libc::cpu_set_t);

    impl Drop for GivesBack {
        fn drop(&mut self) {
            let _ = hold_to(&self.0);
        }
    }

    /// A thread held to one CPU of those it may run on is told one CPU, and the count it was told
    /// before is the count of its mask. CONTROL: the thread may run on at least one CPU before it
    /// is held, and the mask the count is read against is the one the call reads. Turned red by a
    /// count read off the CPUs online (`_SC_NPROCESSORS_ONLN`), which a mask does not move.
    #[test]
    fn a_thread_held_to_one_cpu_is_told_one() {
        let before = GivesBack(mask());
        // SAFETY: the macros read only the set, and write only the empty one made here.
        let (count, one) = unsafe {
            let first = (0..usize::try_from(libc::CPU_SETSIZE).expect("a size"))
                .find(|&cpu| libc::CPU_ISSET(cpu, &before.0))
                .expect("CONTROL: a CPU the thread may run on");
            let mut one: libc::cpu_set_t = core::mem::zeroed();
            libc::CPU_SET(first, &mut one);
            (libc::CPU_COUNT(&before.0), one)
        };
        assert_eq!(
            super::cpus_allowed(),
            usize::try_from(count).ok(),
            "CONTROL: the mask's count"
        );
        assert!(hold_to(&one), "the thread was held to one CPU");
        assert_eq!(
            super::cpus_allowed(),
            Some(1),
            "one CPU told once held to one"
        );
    }
}

/// `us` microseconds as the `timespec` a sleep is asked for with, its seconds held to the largest a
/// `time_t` holds.
fn timespec_of_us(us: u64) -> libc::timespec {
    libc::timespec {
        tv_sec: libc::time_t::try_from(us / 1_000_000).unwrap_or(libc::time_t::MAX),
        tv_nsec: (us % 1_000_000 * 1_000) as libc::c_long,
    }
}

/// `nanosleep`, slept again for what is left when a signal cuts it short, as the standard
/// library's sleep does. Out of line: the millisecond sleep is this body too.
#[inline(never)]
pub(crate) fn sleep_us(us: u64) {
    let mut ask = timespec_of_us(us);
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
#[cfg(not(wz_commit_faults))]
pub(crate) fn map_addresses(bytes: usize) -> Option<core::ptr::NonNull<u8>> {
    map_pages(bytes)
}

/// [`map_addresses`] of a test build whose pages fault until they are committed, as Windows' do: a
/// page used before its commit ends the test there.
#[cfg(wz_commit_faults)]
pub(crate) fn map_addresses(bytes: usize) -> Option<core::ptr::NonNull<u8>> {
    let base = map_pages(bytes)?;
    // SAFETY: the mapping just made, this call's alone.
    let closed = unsafe { libc::mprotect(base.as_ptr().cast(), bytes, libc::PROT_NONE) } == 0;
    if !closed {
        // SAFETY: mapped above, and handed to no one.
        unsafe { unmap_pages(base, bytes) };
    }
    closed.then_some(base)
}

/// Commit pages of a block [`map_addresses`] mapped: they were taken by the mapping.
///
/// # Safety
/// None this host needs; the other host's is `crate::pages::commit`'s.
#[cfg(not(wz_commit_faults))]
pub(crate) unsafe fn commit_pages(_at: core::ptr::NonNull<u8>, _bytes: usize) -> bool {
    true
}

/// [`commit_pages`] of a test build whose pages fault until then: the pages the bytes lie in, rounded
/// out to whole ones as Windows rounds them.
///
/// # Safety
/// `crate::pages::commit`'s.
#[cfg(wz_commit_faults)]
pub(crate) unsafe fn commit_pages(at: core::ptr::NonNull<u8>, bytes: usize) -> bool {
    let within = at.as_ptr() as usize % page_bytes();
    let from = at.as_ptr().wrapping_sub(within);
    // SAFETY: the caller's contract: whole pages of one mapping of this process's.
    unsafe {
        libc::mprotect(
            from.cast(),
            bytes + within,
            libc::PROT_READ | libc::PROT_WRITE,
        ) == 0
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The seconds and the nanoseconds of a time.
    fn parts(time: libc::timespec) -> (i128, i128) {
        (time.tv_sec.into(), time.tv_nsec.into())
    }

    /// A wait's deadline and a sleep's length are handed to the system to the nanosecond, below a
    /// second and past one. Turned red by a count read in a coarser unit, or one that drops the part
    /// below a second or the whole seconds.
    #[test]
    fn a_time_is_handed_to_the_system_whole() {
        for (ns, as_parts) in [
            (0, (0, 0)),
            (999, (0, 999)),
            (300_000, (0, 300_000)),
            (999_999_999, (0, 999_999_999)),
            (1_300_000_007, (1, 300_000_007)),
        ] {
            assert_eq!(parts(timespec_of(ns)), as_parts, "{ns} ns");
        }
        for (us, as_parts) in [
            (0, (0, 0)),
            (1, (0, 1_000)),
            (700, (0, 700_000)),
            (999_999, (0, 999_999_000)),
            (1_300_000, (1, 300_000_000)),
        ] {
            assert_eq!(parts(timespec_of_us(us)), as_parts, "{us} us");
        }
    }

    /// Apple's wait is given the first microsecond not before its deadline, never the zero that
    /// means no deadline, and a time past its count in parts. Turned red by a count rounded down or
    /// to a millisecond, or one that lets a deadline already here read as none.
    #[test]
    fn a_wait_in_microseconds_ends_at_the_first_not_before_its_deadline() {
        for (left_ns, us) in [
            (0, 1),
            (1, 1),
            (1_000, 1),
            (1_001, 2),
            (300_000, 300),
            (2_000_000, 2_000),
            (u64::MAX, u32::MAX),
        ] {
            assert_eq!(timeout_us_of(left_ns), us, "{left_ns} ns left");
        }
    }
}

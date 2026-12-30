// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host layer under the platform and sync exports.
//!
//! zenoh-pico ships one system backend per host (`system/unix/system.c`,
//! `system/windows/system.c`, ...). The exports a C program links are the same on
//! all of them, but the bytes behind them are not: the header the program compiled
//! against types a mutex as `pthread_mutex_t` on a Unix and as `SRWLOCK` on Windows,
//! its clock as a `timespec` and as a performance-counter reading, its task as a
//! `pthread_t` and as a thread `HANDLE`. The program stack-allocates those values
//! before wz sees them, so the layout is decided by the host and the only correct
//! implementation is the one pico's own backend for that host has.
//!
//! This module is that split. `platform` and `sync` keep the exports, with their
//! null checks and panic guards, and hand every operation whose bytes or semantics
//! differ by host to the one backend this build selects. A new host is one new file
//! here that provides the same names, and a host with none is a compile error that
//! says so, never a link error in a C program.
//!
//! Every backend provides: the types `Clock`, `WallTime`, `RawMutex`, `RawCondvar`,
//! `RawTask` and `TaskAttr`; the constant `TASK_NULL`; and the functions `malloc`, `free`,
//! `realloc`, `sleep` (here, for the Unix and Windows hosts alike), `clock_now`, `clock_elapsed_between`, `clock_advance`, `wall_now`,
//! `wall_elapsed`, `wall_render_utc`, `random_fill`, `mutex_init`, `mutex_destroy`,
//! `mutex_lock`, `mutex_try_lock`, `mutex_unlock`, `condvar_init`, `condvar_destroy`,
//! `condvar_signal`, `condvar_wait`, `condvar_wait_until`, `task_spawn`, `task_join`
//! and `task_detach` (the mutex, condvar and task ones, and their types, in the arm of many
//! threads only). The two image layers share
//! `wall_elapsed` and `wall_render_utc`, over their `wall_now`. The mutex, condvar and task
//! ones say what came of the call and no code: `answers` holds the code of each, one for every host.

/// The unit of a duration or an interval, shared by the clock and wall-time
/// operations so that one backend function serves the micro, milli and whole-second
/// exports without three copies of its arithmetic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Micro,
    Milli,
    Second,
}

/// Sleep at least `time` of `unit`, as pico's `z_sleep_*` do, by the host's one sleep that the
/// engine port's sleeps are too: `nanosleep` on a Unix, slept again for what a signal cuts short,
/// and `Sleep` on Windows in whole milliseconds, a part of one rounded up as pico's `z_sleep_us`
/// rounds.
#[cfg(all(feature = "os-host", any(unix, windows)))]
pub(crate) fn sleep(unit: Unit, time: usize) {
    wz_host_sync::sleep_us(micros_of(unit, time));
}

/// `count` of `unit` in microseconds; a count past the `u64` microseconds, some half a million
/// years, is read as the longest sleep there is. Only a 64-bit `usize` holds such a count: on a
/// 32-bit target every count's microseconds fit.
#[cfg(any(
    all(feature = "os-host", any(unix, windows)),
    all(
        feature = "os-lwip",
        not(any(feature = "os-host", feature = "os-zephyr"))
    ),
    test
))]
fn micros_of(unit: Unit, count: usize) -> u64 {
    let per_unit: u64 = match unit {
        Unit::Micro => 1,
        Unit::Milli => 1_000,
        Unit::Second => 1_000_000,
    };
    (count as u64).saturating_mul(per_unit)
}

/// What the calls on a mutex, a condvar and a task are answered.
#[cfg(feature = "multi-thread")]
pub(crate) mod answers;

// The pure arithmetic of the Windows backend. It is plain integer and floating-point
// work on numbers the Win32 calls return, so it compiles on every host and is tested
// where the tests run, which is how a Windows rule gets a unit test from a Linux
// build; a Windows build uses it, and a Unix build compiles it for those tests only.
#[cfg(any(windows, test))]
mod arith;

// The Unix and Windows layers are a host's, over its C library and its own calls (`os-host`, with
// `std` only beside `host-std`). Which targets `os-host` builds for is held in `src/lib.rs`.
#[cfg(all(feature = "os-host", unix))]
mod unix;
#[cfg(all(feature = "os-host", unix))]
pub(crate) use unix::*;

#[cfg(all(feature = "os-host", windows))]
mod windows;
#[cfg(all(feature = "os-host", windows))]
pub(crate) use windows::*;

// Zephyr is no target of the compiler's own (an image's Rust is built for the bare core), so the
// image names it: `os-zephyr`. A build that names a host as well is refused (`src/lib.rs`), and an
// `--all-features` build, which names the tokio engine too, keeps its host's layer.
#[cfg(all(feature = "os-zephyr", not(feature = "os-host")))]
mod zephyr;
// The clock arithmetic of the image layers, compiled where the tests run as `arith` is.
#[cfg(any(
    all(feature = "os-zephyr", not(feature = "os-host")),
    all(
        feature = "os-lwip",
        not(any(feature = "os-host", feature = "os-zephyr"))
    ),
    test
))]
mod zephyr_arith;
#[cfg(all(feature = "os-zephyr", not(feature = "os-host")))]
pub(crate) use zephyr::*;

// What the two image layers, Zephyr's and FreeRTOS's under lwIP, read of the wall clock alike: a
// `struct timeval` whose `time_t` is 64-bit and whose microseconds a `long`, its elapsed reading,
// and its UTC rendering by the C library's `gmtime` and `strftime`.
#[cfg(any(
    all(feature = "os-zephyr", not(feature = "os-host")),
    all(
        feature = "os-lwip",
        not(any(feature = "os-host", feature = "os-zephyr"))
    )
))]
mod image_wall {
    use core::ffi::{c_char, c_ulong, c_void};

    use super::zephyr_arith as arith;
    use super::{wall_now, Unit, WallTime};

    /// The microseconds of a second a `struct timeval` counts.
    const MICROS_PER_SECOND: i64 = 1_000_000;

    extern "C" {
        fn gmtime(time: *const i64) -> *mut c_void;
        fn strftime(s: *mut c_char, max: usize, format: *const c_char, tm: *const c_void) -> usize;
    }

    /// A `long` field of a `struct timespec` or `struct timeval` as `i64`. A `long` is 32 bits on
    /// an image's Cortex-M and 64 bits where the image's set is linted on a host, so the arithmetic
    /// is done in 64 bits whatever its width, and the widening names no width of its own.
    pub(crate) fn wide<T: Into<i64>>(field: T) -> i64 {
        field.into()
    }

    /// An `unsigned long` count as `u64`, whatever its width: `wide` for a count.
    pub(crate) fn wide_count<T: Into<u64>>(count: T) -> u64 {
        count.into()
    }

    /// Elapsed time in `unit` on the WALL clock since `time`, clamped as the monotonic family is: a
    /// `time` in the future reads 0, where pico's cast of the signed difference to `unsigned long`
    /// reads it as a huge interval.
    pub(crate) fn wall_elapsed(time: &WallTime, unit: Unit) -> c_ulong {
        let now = wall_now();
        let elapsed = arith::elapsed(
            (now.tv_sec, wide(now.tv_usec)),
            (time.tv_sec, wide(time.tv_usec)),
            MICROS_PER_SECOND,
            unit,
        );
        c_ulong::try_from(arith::clamped(elapsed)).unwrap_or(c_ulong::MAX)
    }

    /// Render `time` in `buf` as `%Y-%m-%dT%H:%M:%SZ`, in UTC, which its `Z` says, with the C
    /// library's `gmtime` and `strftime`, and say whether it fit.
    ///
    /// # Safety
    /// `buf` must point at `buflen` writable bytes.
    pub(crate) unsafe fn wall_render_utc(time: &WallTime, buf: *mut c_char, buflen: usize) -> bool {
        let secs = time.tv_sec;
        let tm = gmtime(&secs);
        if tm.is_null() {
            return false;
        }
        let fmt = c"%Y-%m-%dT%H:%M:%SZ";
        strftime(buf, buflen, fmt.as_ptr(), tm) != 0
    }
}
#[cfg(any(
    all(feature = "os-zephyr", not(feature = "os-host")),
    all(
        feature = "os-lwip",
        not(any(feature = "os-host", feature = "os-zephyr"))
    )
))]
pub(crate) use image_wall::*;

// FreeRTOS under lwIP is no target of the compiler's own either, so the image names it: `os-lwip`,
// refused beside another system (`src/lib.rs`).
#[cfg(all(
    feature = "os-lwip",
    not(any(feature = "os-host", feature = "os-zephyr"))
))]
mod freertos;
#[cfg(all(
    feature = "os-lwip",
    not(any(feature = "os-host", feature = "os-zephyr"))
))]
pub(crate) use freertos::*;

#[cfg(not(any(
    all(feature = "os-host", any(unix, windows)),
    all(feature = "os-zephyr", not(feature = "os-host")),
    all(
        feature = "os-lwip",
        not(any(feature = "os-host", feature = "os-zephyr"))
    )
)))]
compile_error!(
    "wz-capi-pico has no host layer for this build: a Unix or Windows host builds it with \
     `os-host`, a Zephyr image with `os-zephyr`, a FreeRTOS image over lwIP with `os-lwip`, and any other system needs src/os/<host>.rs \
     providing the names listed in src/os/mod.rs, modelled on zenoh-pico's \
     system/<host>/system.c"
);

#[cfg(test)]
mod tests {
    use super::*;

    /// Each unit of the sleep exports reads as its microseconds, and a count no sleep could last
    /// reads as the longest one. Turned red by a unit read at another's scale or a product that
    /// wraps.
    #[test]
    fn a_sleep_count_reads_as_its_microseconds() {
        assert_eq!(micros_of(Unit::Micro, 7), 7);
        assert_eq!(micros_of(Unit::Milli, 7), 7_000);
        assert_eq!(micros_of(Unit::Second, 7), 7_000_000);
        let widest = micros_of(Unit::Second, usize::MAX);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(widest, u64::MAX);
        #[cfg(target_pointer_width = "32")]
        assert_eq!(widest, 4_294_967_295_000_000);
    }

    /// The single-threaded arm stated (`single-thread`) builds the host's locks in their form of
    /// one thread: a thread the library would start is refused, its body dropped unrun, and the
    /// host's lock is the flag, still held and let go. Turned red by a `single-thread` that leaves
    /// `wz-host-sync` in its form of many threads (the spawn starts a thread, and the host's lock
    /// is the word, which fails the build here).
    #[cfg(all(feature = "single-thread", feature = "os-host"))]
    #[test]
    fn the_single_threaded_arm_starts_no_thread_of_the_host() {
        let witness = std::sync::Arc::new(());
        let held = witness.clone();
        assert_eq!(
            wz_host_sync::spawn_fn(move || drop(held)).err(),
            Some(wz_host_sync::ThreadRefused::NoThread),
            "a library of one thread starts no thread"
        );
        assert_eq!(
            std::sync::Arc::strong_count(&witness),
            1,
            "the refused body is dropped"
        );
        let lock: wz_host_sync::Flag = wz_host_sync::HostLock::new();
        lock.lock();
        assert!(!lock.try_lock(), "a held lock refuses a try");
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
        assert!(lock.try_lock(), "a released lock is taken");
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
    }
}

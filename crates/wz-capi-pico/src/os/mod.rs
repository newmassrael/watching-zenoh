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
//! `wall_elapsed`, `wall_render_local`, `random_fill`, `mutex_init`, `mutex_destroy`,
//! `mutex_lock`, `mutex_try_lock`, `mutex_unlock`, `condvar_init`, `condvar_destroy`,
//! `condvar_signal`, `condvar_wait`, `condvar_wait_until`, `task_spawn`, `task_join`
//! and `task_detach`. The ones that can fail return the code pico's own backend for
//! that host returns, because a C caller reads that code.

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
#[cfg(all(any(feature = "engine-tokio", feature = "os-host"), any(unix, windows)))]
pub(crate) fn sleep(unit: Unit, time: usize) {
    wz_host_sync::sleep_us(micros_of(unit, time));
}

/// `count` of `unit` in microseconds; a count past the `u64` microseconds, some half a million
/// years, is read as the longest sleep there is. Only a 64-bit `usize` holds such a count: on a
/// 32-bit target every count's microseconds fit.
#[cfg(any(
    all(any(feature = "engine-tokio", feature = "os-host"), any(unix, windows)),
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

// The pure arithmetic of the Windows backend. It is plain integer and floating-point
// work on numbers the Win32 calls return, so it compiles on every host and is tested
// where the tests run, which is how a Windows rule gets a unit test from a Linux
// build; a Windows build uses it, and a Unix build compiles it for those tests only.
#[cfg(any(windows, test))]
mod arith;

// The Unix and Windows layers are a host's, over its C library and its own calls: the library's
// (`os-host`, without `std`) and the tokio engine's (`engine-tokio`, with it). Which targets
// `os-host` builds for is held in `src/lib.rs`.
#[cfg(all(any(feature = "engine-tokio", feature = "os-host"), unix))]
mod unix;
#[cfg(all(any(feature = "engine-tokio", feature = "os-host"), unix))]
pub(crate) use unix::*;

#[cfg(all(any(feature = "engine-tokio", feature = "os-host"), windows))]
mod windows;
#[cfg(all(any(feature = "engine-tokio", feature = "os-host"), windows))]
pub(crate) use windows::*;

// The arena of a session on the cooperative engine, on a host: the system's fresh pages. An image's
// is its heap's (`wz_capi_coop::arena::AllocatorMemory`).
#[cfg(all(not(feature = "engine-tokio"), feature = "os-host", any(unix, windows)))]
mod pages;
#[cfg(all(not(feature = "engine-tokio"), feature = "os-host", any(unix, windows)))]
pub(crate) use pages::HostPages;

// What a host build without `std` links in its place: the host's heap as the global allocator,
// and a panic that writes its report and aborts. Compiled where the tests run, which take blocks of
// it and format reports.
#[cfg(any(feature = "os-host", all(test, any(unix, windows))))]
mod no_std_host;
#[cfg(feature = "os-host")]
pub use no_std_host::{abort, panicked, Heap};

// Zephyr is no target of the compiler's own (an image's Rust is built for the bare core), so the
// image names it: `os-zephyr`. A build that names a host as well is refused (`src/lib.rs`), and an
// `--all-features` build, which names the tokio engine too, keeps its host's layer.
#[cfg(all(
    feature = "os-zephyr",
    not(feature = "engine-tokio"),
    not(feature = "os-host")
))]
mod zephyr;
// The Zephyr layer's clock arithmetic, compiled where the tests run as `arith` is.
#[cfg(any(
    all(
        feature = "os-zephyr",
        not(feature = "engine-tokio"),
        not(feature = "os-host")
    ),
    test
))]
mod zephyr_arith;
#[cfg(all(
    feature = "os-zephyr",
    not(feature = "engine-tokio"),
    not(feature = "os-host")
))]
pub(crate) use zephyr::*;

#[cfg(not(any(
    all(any(feature = "engine-tokio", feature = "os-host"), any(unix, windows)),
    all(
        feature = "os-zephyr",
        not(feature = "engine-tokio"),
        not(feature = "os-host")
    )
)))]
compile_error!(
    "wz-capi-pico has no host layer for this build: a Unix or Windows host builds it with \
     `os-host` (or the tokio engine's `engine-tokio`), a Zephyr image with `os-zephyr`, and any other system needs src/os/<host>.rs \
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
        assert!(
            wz_host_sync::spawn_fn(move || drop(held)).is_none(),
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

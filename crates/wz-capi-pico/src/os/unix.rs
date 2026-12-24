// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Unix host layer: libc's pthread objects and POSIX clocks, as zenoh-pico's own
//! `system/unix/system.c` uses them.
//!
//! Every value here is the bytes the C program's header says it is.
//! `vendor/zenoh-pico/include/zenoh-pico/system/platform/unix.h` types the mutex as
//! `pthread_mutex_t`, the condvar as `pthread_cond_t`, the clock as `struct timespec`
//! and the wall time as `struct timeval`, and the C program stack-allocates them
//! before wz sees them. The only correct implementation is therefore libc's own
//! primitives acting on those bytes, which is what pico's backend does. A design that
//! kept a handle in the value's first word would compile and then corrupt, since the C
//! side may copy the struct by value (`z_mutex_take` copies `src->_this`).
//!
//! macOS differs from Linux in four places, and pico's own macOS arm differs in the
//! same four: no `getrandom` (it is `arc4random_buf`), no `pthread_condattr_setclock`
//! (the condvar waits on an interval instead), a 32-bit `suseconds_t`, and Darwin's
//! larger pthread layouts.

use core::ffi::{c_char, c_ulong, c_void};

use super::Unit;

/// pico `z_clock_t`: `struct timespec`, 16 B on a 64-bit host and 8 B on a 32-bit Linux, whose
/// `time_t` and `long` are 32 bits. Returned BY VALUE from `clock_now`; `libc::timespec` is
/// `#[repr(C)]` with the same two fields of the same host types, so the return follows the C ABI
/// of the target without a shim.
pub type Clock = libc::timespec;
/// pico `z_time_t`: `struct timeval`, the WALL clock, of the host's `time_t` and `suseconds_t`.
pub type WallTime = libc::timeval;

/// A field of the host's `timespec` or `timeval` as `i64`. Those fields are `time_t`, `long` and
/// `suseconds_t`: 64 bits on a 64-bit Linux, 32 bits on a 32-bit one, and `suseconds_t` is 32 bits
/// on macOS. The arithmetic below is done in 64 bits whatever their width, so a difference of two
/// readings cannot overflow where the C library's type would.
fn wide<T: Into<i64>>(field: T) -> i64 {
    field.into()
}

// ---------------------------------------------------------------------------
// Memory and sleep
// ---------------------------------------------------------------------------

/// pico `z_malloc`: plain `malloc` (`system.c:101`), so a program may free the result with its
/// own `free`.
pub unsafe fn malloc(size: usize) -> *mut c_void {
    libc::malloc(size)
}

/// pico `z_free`: plain `free`, null-tolerant as it is.
pub unsafe fn free(ptr: *mut c_void) {
    libc::free(ptr)
}

/// pico `z_realloc`: plain `realloc`.
pub unsafe fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void {
    libc::realloc(ptr, size)
}

const NANOS_PER_SECOND: c_ulong = 1_000_000_000;

/// How many of `unit` make a second.
fn units_per_second(unit: Unit) -> c_ulong {
    match unit {
        Unit::Micro => 1_000_000,
        Unit::Milli => 1_000,
        Unit::Second => 1,
    }
}

/// `count` of `unit` as whole seconds and the nanoseconds left over, which are below a second.
///
/// One reading of a table rather than an arm per unit, so the one body the three exports of a unit
/// family share does one division whatever the unit.
fn split_seconds(count: c_ulong, unit: Unit) -> (c_ulong, c_ulong) {
    let per_second = units_per_second(unit);
    // `units_per_second` is one or more, so no division refuses.
    let whole = count.checked_div(per_second).unwrap_or(0);
    let left = count.checked_rem(per_second).unwrap_or(0);
    let scale = NANOS_PER_SECOND.checked_div(per_second).unwrap_or(0);
    (whole, left.wrapping_mul(scale))
}

// ---------------------------------------------------------------------------
// Monotonic clock
// ---------------------------------------------------------------------------

/// Read the monotonic clock: `clock_gettime(CLOCK_MONOTONIC)`, as pico does. The
/// value is handed back to the elapsed functions, so it has to be monotonic, and
/// `std::time::Instant` cannot be used because the C side stack-allocates the result
/// as a `struct timespec` it may read. `libc` keeps `CLOCK_MONOTONIC` correct per
/// platform: it is 1 on Linux and 6 on macOS.
pub fn clock_now() -> Clock {
    // Under the model checker a run's time is the run's own, which moves only when every thread of
    // it waits, so a deadline read here and a timed wait of the run's agree on one clock.
    #[cfg(feature = "model")]
    {
        let ns = wz_host_sync::monotonic_ns();
        libc::timespec {
            tv_sec: (ns / 1_000_000_000) as libc::time_t,
            tv_nsec: (ns % 1_000_000_000) as libc::c_long,
        }
    }
    #[cfg(not(feature = "model"))]
    {
        let mut now = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `now` is a live local the call writes.
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
        now
    }
}

/// Elapsed time in `unit` between two readings.
///
/// The arithmetic is pico's, saturation included: the difference is a SIGNED `long`
/// and a negative result is clamped to 0 (`system.c:235-238`). Reproducing the clamp
/// rather than the obvious `Duration` subtraction matters because the C side may hand
/// back a clock it advanced past now, and a `Duration` subtraction would panic where
/// pico returns zero. The seconds unit counts the interval's whole seconds (`interval`).
///
/// An interval past what the host's `unsigned long` holds is that type's largest value. On a
/// 32-bit host that is about 71 minutes of microseconds, which pico computes in a 32-bit `long`
/// and overflows (undefined in C, a wrap in practice); a wrapped interval reads as a short one, so
/// a timeout that compares against it would never expire. The Windows layer saturates the same
/// way (`arith::ticks_elapsed`).
pub fn clock_elapsed_between(instant: &Clock, epoch: &Clock, unit: Unit) -> c_ulong {
    // Two readings of one clock differ by far less than an `i64` spans, as their nanoseconds,
    // each below a second, do.
    let elapsed = interval(
        wide(instant.tv_sec).wrapping_sub(wide(epoch.tv_sec)),
        wide(instant.tv_nsec).wrapping_sub(wide(epoch.tv_nsec)),
        NANOS_PER_SECOND as i64,
        unit,
    );
    clamped(elapsed)
}

/// `elapsed` as an `unsigned long` of this host: a negative interval is none and one past the
/// type's range its largest value, so no interval wraps to another.
fn clamped(elapsed: i64) -> c_ulong {
    if elapsed > 0 {
        c_ulong::try_from(elapsed).unwrap_or(c_ulong::MAX)
    } else {
        0
    }
}

/// `secs` whole seconds and `parts` more, of which `parts_per_second` make a second, as a count
/// of `unit`: the one arithmetic of the monotonic and the wall clock's intervals, which differ only
/// in the part a reading carries (nanoseconds and microseconds). The two are a difference of two
/// readings, each part below a second; where they have opposite signs the part borrows a second, so
/// the count is the interval's own truncated toward zero: 1.9 s to 2.1 s is no whole second, where
/// pico's difference of the seconds alone reads one. Saturating.
#[inline(never)]
fn interval(secs: i64, parts: i64, parts_per_second: i64, unit: Unit) -> i64 {
    // At most a million, which an `i64` holds.
    let per_second = units_per_second(unit) as i64;
    let (secs, parts) = if secs > 0 && parts < 0 {
        (
            secs.saturating_sub(1),
            parts.saturating_add(parts_per_second),
        )
    } else if secs < 0 && parts > 0 {
        (
            secs.saturating_add(1),
            parts.saturating_sub(parts_per_second),
        )
    } else {
        (secs, parts)
    };
    // Both are a power of ten and `per_second` the smaller, so the divisor is one or more.
    let scale = parts_per_second.checked_div(per_second).unwrap_or(1);
    let part = parts.checked_div(scale).unwrap_or(0);
    secs.saturating_mul(per_second).saturating_add(part)
}

/// Move a reading FORWARD by `duration` units.
///
/// The normalisation is upstream's and it is deliberately ONE carry, not a loop:
/// `tv_nsec` starts below 1e9 and gains at most 999_999_000 ns, so a single borrow
/// suffices. Reproduced rather than replaced by a `Duration` addition because a caller
/// may then hand the advanced clock to the elapsed functions, whose clamp is what
/// makes a FUTURE instant read as 0.
///
/// A reading moved past the largest `time_t` is the largest reading, its last nanosecond: pico
/// casts the seconds to `time_t` and adds them wrapping, so `ULONG_MAX` seconds read as -1 there
/// and move the reading a second back, and a deadline so far it means never is one already past.
/// The nanoseconds part is below 1e9, which a `long` holds on every host, so the sum with
/// `tv_nsec` stays below 2e9 on a 32-bit one too.
pub fn clock_advance(clock: &mut Clock, unit: Unit, duration: c_ulong) {
    let (secs, nsecs) = split_seconds(duration, unit);
    // Below 2e9, as said above, and back below 1e9 after the one carry.
    let mut nanos = clock.tv_nsec.wrapping_add(nsecs as libc::c_long);
    let mut carry = 0;
    if nanos >= 1_000_000_000 {
        carry = 1;
        nanos = nanos.wrapping_sub(1_000_000_000);
    }
    let advanced = libc::time_t::try_from(secs)
        .ok()
        .and_then(|secs| clock.tv_sec.checked_add(secs))
        .and_then(|secs| secs.checked_add(carry));
    (clock.tv_sec, clock.tv_nsec) = match advanced {
        Some(secs) => (secs, nanos),
        None => (libc::time_t::MAX, 999_999_999),
    };
}

// ---------------------------------------------------------------------------
// Wall clock
// ---------------------------------------------------------------------------

/// Read the wall clock: `gettimeofday`, not the monotonic clock `clock_now` reads.
/// The two are separate in pico because they answer different questions, and a
/// program that timestamps a log line wants this one.
pub fn wall_now() -> WallTime {
    let mut now = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    // SAFETY: `now` is a live local the call writes; a null timezone is allowed.
    unsafe { libc::gettimeofday(&mut now, core::ptr::null_mut()) };
    now
}

/// Elapsed time in `unit` on the WALL clock since `time`.
///
/// Clamped as the monotonic family is: a `time` in the future reads 0, and an interval past the
/// host's `unsigned long` its largest value. pico casts the signed difference to `unsigned long`
/// (`system.c:307-313`), so a wall clock set back by the host reads there as a huge interval, which a
/// timeout compares as long expired.
pub fn wall_elapsed(time: &WallTime, unit: Unit) -> c_ulong {
    let now = wall_now();
    // As in `clock_elapsed_between`: the differences of two readings fit an `i64`.
    let elapsed = interval(
        wide(now.tv_sec).wrapping_sub(wide(time.tv_sec)),
        wide(now.tv_usec).wrapping_sub(wide(time.tv_usec)),
        1_000_000,
        unit,
    );
    clamped(elapsed)
}

#[cfg(not(target_os = "nto"))]
use libc::strftime;

// QNX: `libc` declares `localtime` for it and not `strftime`; the SDP's `<time.h>` has
// `size_t strftime(char *, size_t, const char *, const struct tm *)`, which is this.
#[cfg(target_os = "nto")]
extern "C" {
    fn strftime(s: *mut c_char, max: usize, format: *const c_char, tm: *const libc::tm) -> usize;
}

/// Render `time` as LOCAL time in `buf` as `%Y-%m-%dT%H:%M:%SZ`, and say whether it
/// fit.
///
/// `localtime` + `strftime` are called through libc rather than reimplemented. The
/// format string is upstream's, but the VALUE depends on the process's timezone
/// database and `TZ`, so a Rust-side formatter would agree with upstream only until
/// the first non-UTC machine, and this is a log-line helper, where the mismatch would
/// be silent. (Upstream's trailing `Z` on a LOCAL time is upstream's; reproducing it
/// is fidelity, not endorsement.) `false` means the caller must NUL-terminate.
///
/// # Safety
/// `buf` must point at `buflen` writable bytes.
pub unsafe fn wall_render_local(time: &WallTime, buf: *mut c_char, buflen: usize) -> bool {
    let secs = time.tv_sec;
    let tm = libc::localtime(&secs);
    if tm.is_null() {
        return false;
    }
    let fmt = c"%Y-%m-%dT%H:%M:%SZ";
    // `strftime` returns 0 when the result did not fit and leaves the buffer's
    // contents unspecified.
    strftime(buf, buflen, fmt.as_ptr(), tm) != 0
}

// ---------------------------------------------------------------------------
// Randomness
// ---------------------------------------------------------------------------

/// Fill `len` bytes of `buf` with cryptographic-quality randomness.
///
/// `getrandom` in a retry loop, which is upstream's own body. The loop is not
/// decoration: `getrandom` short-reads for a request above 256 bytes and returns
/// `EINTR` on a signal, and pico's `while (getrandom(..) <= 0)` spins on both. wz
/// advances the cursor on a short read instead of restarting, which is the same
/// contract with the O(n^2) worst case removed.
///
/// # Safety
/// `buf` must point at `len` writable bytes.
#[cfg(not(any(target_os = "macos", target_os = "nto")))]
pub unsafe fn random_fill(buf: *mut c_void, len: usize) {
    let mut filled = 0usize;
    while filled < len {
        let got = libc::getrandom(
            buf.cast::<u8>().add(filled).cast::<c_void>(),
            // Below `len` by the loop's condition.
            len.wrapping_sub(filled),
            0,
        );
        if got > 0 {
            filled = filled.saturating_add(got as usize);
        }
        // A negative return is EINTR / EAGAIN; upstream spins, and so does this,
        // because there is no error channel on the export.
    }
}

/// QNX: the `/dev/urandom` device, read until `len` bytes are in.
///
/// The SDP's headers declare neither `getrandom` nor `getentropy`, and pico has no QNX arm to copy.
/// `/dev/urandom` is the source the `getrandom` crate uses for `*-nto-qnx*` (its table says so), and
/// it is a service the board runs, not something a header guarantees, so a board without it has no
/// entropy at all. The export has no error channel, and upstream's own loop would spin forever on a
/// failure; a source of cryptographic randomness that cannot be read is not something to spin on or
/// to continue past, so the process aborts. An interrupted read (`EINTR`) is retried and a short read
/// advances the cursor, which is the contract of the `getrandom` arm above.
///
/// # Safety
/// `buf` must point at `len` writable bytes.
#[cfg(target_os = "nto")]
pub unsafe fn random_fill(buf: *mut c_void, len: usize) {
    let fd = libc::open(c"/dev/urandom".as_ptr(), libc::O_RDONLY);
    if fd < 0 {
        libc::abort();
    }
    let mut filled = 0usize;
    while filled < len {
        let got = libc::read(
            fd,
            buf.cast::<u8>().add(filled).cast::<c_void>(),
            // Below `len` by the loop's condition.
            len.wrapping_sub(filled),
        );
        if got > 0 {
            filled = filled.saturating_add(got as usize);
        } else if got == 0 || *libc::__get_errno_ptr() != libc::EINTR {
            libc::close(fd);
            libc::abort();
        }
    }
    libc::close(fd);
}

/// macOS: `arc4random_buf`, as pico's own macOS arm is (`system.c:95-96`).
/// `getrandom` does not exist there, and `arc4random_buf` cannot fail or short-read,
/// so there is no loop to keep.
///
/// # Safety
/// `buf` must point at `len` writable bytes.
#[cfg(target_os = "macos")]
pub unsafe fn random_fill(buf: *mut c_void, len: usize) {
    libc::arc4random_buf(buf, len);
}

/// The host primitives of pico's multi-threaded arm: mutex, condvar and task. pico
/// compiles its own only under `Z_FEATURE_MULTI_THREAD == 1`
/// (`vendor/zenoh-pico/src/system/unix/system.c` @ `#if Z_FEATURE_MULTI_THREAD == 1`), and
/// so does this crate, under `multi-thread`.
#[cfg(feature = "multi-thread")]
mod threads {
    use core::ffi::{c_int, c_void};

    #[cfg(target_os = "macos")]
    use super::clock_now;
    use super::Clock;
    use crate::result::{ZResult, Z_OK};
    use crate::result::{Z_ERR_SYSTEM_GENERIC, Z_ETIMEDOUT};

    /// pico `_z_mutex_t`: `pthread_mutex_t`. 40 B on x86_64 Linux, measured; 24 B on 32-bit x86
    /// glibc; 64 B on macOS.
    pub type RawMutex = libc::pthread_mutex_t;
    /// pico `_z_condvar_t`: `pthread_cond_t`, 48 B.
    pub type RawCondvar = libc::pthread_cond_t;
    /// pico `_z_task_t`: `pthread_t`, a word (4 B on QNX, where it is an `int`).
    pub type RawTask = libc::pthread_t;
    /// pico `z_task_attr_t`: `pthread_attr_t`. 56 B on x86_64 glibc and on Android's C library; 64 B
    /// on aarch64 glibc (measured with a Yocto kirkstone SDK's glibc 2.35 headers) and on macOS,
    /// where Darwin's pthread types are a signature word plus an opaque block
    /// (`__sig` and `__opaque[56]`); 36 B on 32-bit x86 glibc.
    pub type TaskAttr = libc::pthread_attr_t;

    /// The value of a task that was never started or has been joined or detached.
    pub const TASK_NULL: RawTask = 0;

    /// What `sizeof(pthread_attr_t)` is on this host. The pin exists so that a target
    /// whose layout is not the one a size was measured on fails the build instead of
    /// writing past the caller's storage, which is exactly what it did on macOS the first
    /// time this crate was built there, and what the first aarch64 Linux build tripped on
    /// (the 56 below was measured on x86_64 only).
    ///
    /// One row per target a size was measured on; a target with no row takes the Linux default
    /// and the assertion below says so if that is wrong, rather than a row being guessed.
    #[cfg(target_os = "macos")]
    const TASK_ATTR_BYTES: usize = 64;
    #[cfg(all(target_os = "linux", target_env = "gnu", target_arch = "aarch64"))]
    const TASK_ATTR_BYTES: usize = 64;
    // QNX 7.1, aarch64le, measured with the SDP's compiler on both network stacks (the pthread
    // types do not depend on the stack): `pthread_t` 4 B (align 4), `pthread_attr_t` 104 B (align
    // 8), `pthread_mutex_t` 8 B (align 4), `pthread_cond_t` 8 B (align 4).
    #[cfg(target_os = "nto")]
    const TASK_ATTR_BYTES: usize = 104;
    // 32-bit x86 glibc: `__SIZEOF_PTHREAD_ATTR_T` of its `bits/pthreadtypes-arch.h`, which the test
    // `owned_sync_types_match_the_host_c_compilers_pthread_sizes` measures with the C compiler in
    // its 32-bit mode.
    #[cfg(all(target_os = "linux", target_env = "gnu", target_arch = "x86"))]
    const TASK_ATTR_BYTES: usize = 36;
    #[cfg(not(any(
        target_os = "macos",
        target_os = "nto",
        all(
            target_os = "linux",
            target_env = "gnu",
            any(target_arch = "aarch64", target_arch = "x86")
        )
    )))]
    const TASK_ATTR_BYTES: usize = 56;

    /// What `sizeof(pthread_t)` is on this host: a pointer-sized value everywhere measured but QNX
    /// (glibc's `unsigned long`, which is a word on a 32-bit Linux as on a 64-bit one, and Darwin's
    /// pointer).
    #[cfg(target_os = "nto")]
    const TASK_BYTES: usize = 4;
    #[cfg(not(target_os = "nto"))]
    const TASK_BYTES: usize = core::mem::size_of::<*const c_void>();

    const _: () = {
        assert!(core::mem::size_of::<RawTask>() == TASK_BYTES);
        assert!(core::mem::size_of::<TaskAttr>() == TASK_ATTR_BYTES);
    };

    // The mutex and the condvar are pinned at build time where a size was measured on the SDK's
    // own headers and not only on a host (the test below pins the others on the machine that runs
    // it): a QNX build whose `libc` layout drifts from the SDP's fails here, not in a C program
    // that stack-allocates a smaller object.
    #[cfg(target_os = "nto")]
    const _: () = {
        assert!(core::mem::size_of::<RawMutex>() == 8);
        assert!(core::mem::size_of::<RawCondvar>() == 8);
    };

    /// pico's `_Z_CHECK_SYS_ERR`: 0 is `Z_OK`, anything else is the system-error code.
    /// pico additionally logs the raw `errno`; the code handed to C is the same either
    /// way.
    #[inline]
    fn sys(rc: c_int) -> ZResult {
        if rc == 0 {
            Z_OK
        } else {
            Z_ERR_SYSTEM_GENERIC
        }
    }

    // ---------------------------------------------------------------------------
    // Mutex
    // ---------------------------------------------------------------------------

    /// Initialise a mutex in place.
    ///
    /// # Safety
    /// `m` must point at storage for a `RawMutex`.
    pub unsafe fn mutex_init(m: *mut RawMutex) -> ZResult {
        sys(libc::pthread_mutex_init(m, core::ptr::null()))
    }

    /// Destroy a mutex.
    ///
    /// # Safety
    /// `m` must point at an initialised, unlocked `RawMutex`.
    pub unsafe fn mutex_destroy(m: *mut RawMutex) -> ZResult {
        sys(libc::pthread_mutex_destroy(m))
    }

    /// Lock, blocking.
    ///
    /// # Safety
    /// `m` must point at an initialised `RawMutex`.
    pub unsafe fn mutex_lock(m: *mut RawMutex) -> ZResult {
        sys(libc::pthread_mutex_lock(m))
    }

    /// Try to lock without blocking.
    ///
    /// # Safety
    /// As `mutex_lock`.
    pub unsafe fn mutex_try_lock(m: *mut RawMutex) -> ZResult {
        sys(libc::pthread_mutex_trylock(m))
    }

    /// Unlock.
    ///
    /// # Safety
    /// As `mutex_lock`, and the caller holds the lock.
    pub unsafe fn mutex_unlock(m: *mut RawMutex) -> ZResult {
        sys(libc::pthread_mutex_unlock(m))
    }

    // ---------------------------------------------------------------------------
    // Condition variable
    // ---------------------------------------------------------------------------

    /// Initialise a condvar on `CLOCK_MONOTONIC`.
    ///
    /// The clock is set through a `pthread_condattr_t` exactly as pico does
    /// (`system.c:160-166`), and it is load-bearing rather than incidental. Skipping it
    /// leaves glibc's default `CLOCK_REALTIME`, and since `clock_now` is
    /// `CLOCK_MONOTONIC`, a deadline computed from it would be read against a different
    /// epoch: `condvar_wait_until` would return immediately or hang for the
    /// wall-clock/uptime skew. The two only agree because both name the same clock. The
    /// attr is destroyed on every path, including the failure one, because
    /// `pthread_condattr_init` may allocate.
    ///
    /// # Safety
    /// `cv` must point at storage for a `RawCondvar`.
    pub unsafe fn condvar_init(cv: *mut RawCondvar) -> ZResult {
        let mut attr: libc::pthread_condattr_t = core::mem::zeroed();
        let rc = libc::pthread_condattr_init(&mut attr);
        if rc != 0 {
            return sys(rc);
        }
        let rc = condattr_use_monotonic(&mut attr);
        let out = if rc != 0 {
            sys(rc)
        } else {
            sys(libc::pthread_cond_init(cv, &attr))
        };
        libc::pthread_condattr_destroy(&mut attr);
        out
    }

    /// Put `CLOCK_MONOTONIC` on the condattr, which is what makes an absolute deadline
    /// taken from `clock_now` mean the same instant to the wait. macOS has no
    /// `pthread_condattr_setclock`, and pico skips the call there (`system.c:162-165`);
    /// `cond_wait_until` is where that gap is closed.
    #[cfg(not(target_os = "macos"))]
    unsafe fn condattr_use_monotonic(attr: *mut libc::pthread_condattr_t) -> c_int {
        libc::pthread_condattr_setclock(attr, libc::CLOCK_MONOTONIC)
    }

    #[cfg(target_os = "macos")]
    unsafe fn condattr_use_monotonic(_attr: *mut libc::pthread_condattr_t) -> c_int {
        0
    }

    /// Destroy a condvar.
    ///
    /// # Safety
    /// `cv` must point at an initialised `RawCondvar` nobody waits on.
    pub unsafe fn condvar_destroy(cv: *mut RawCondvar) -> ZResult {
        sys(libc::pthread_cond_destroy(cv))
    }

    /// Wake one waiter.
    ///
    /// # Safety
    /// `cv` must point at an initialised `RawCondvar`.
    pub unsafe fn condvar_signal(cv: *mut RawCondvar) -> ZResult {
        sys(libc::pthread_cond_signal(cv))
    }

    /// Wait, releasing `m`.
    ///
    /// # Safety
    /// `cv` and `m` must be initialised, and the caller holds `m`.
    pub unsafe fn condvar_wait(cv: *mut RawCondvar, m: *mut RawMutex) -> ZResult {
        sys(libc::pthread_cond_wait(cv, m))
    }

    /// Wait until an ABSOLUTE monotonic deadline.
    ///
    /// A timeout is `Z_ETIMEDOUT` and NOT the generic system error, because that
    /// distinction is the whole point of the call: pico special-cases `ETIMEDOUT` ahead of
    /// `_Z_CHECK_SYS_ERR` (`system.c:199-203`), and a caller that cannot tell "deadline
    /// reached" from "the system refused" has no way to decide whether to retry.
    ///
    /// # Safety
    /// As `condvar_wait`.
    pub unsafe fn condvar_wait_until(
        cv: *mut RawCondvar,
        m: *mut RawMutex,
        abstime: &Clock,
    ) -> ZResult {
        let rc = cond_wait_until(cv, m, abstime);
        if rc == libc::ETIMEDOUT {
            return Z_ETIMEDOUT;
        }
        sys(rc)
    }

    #[cfg(not(target_os = "macos"))]
    unsafe fn cond_wait_until(cv: *mut RawCondvar, m: *mut RawMutex, abstime: &Clock) -> c_int {
        libc::pthread_cond_timedwait(cv, m, abstime)
    }

    /// macOS: `pthread_cond_timedwait` reads its deadline against the REALTIME clock,
    /// while a `Clock` is a MONOTONIC instant, so pico (`system.c:178-203`) turns the
    /// deadline into an interval from `clock_now` and waits on that with the Darwin-only
    /// `pthread_cond_timedwait_relative_np`. This is the same.
    #[cfg(target_os = "macos")]
    unsafe fn cond_wait_until(cv: *mut RawCondvar, m: *mut RawMutex, abstime: &Clock) -> c_int {
        let deadline = relative_deadline(clock_now(), *abstime);
        libc::pthread_cond_timedwait_relative_np(cv, m, &deadline)
    }

    /// The interval from `now` to the absolute instant `abs`, or zero when `abs` is not
    /// in the future. Pure arithmetic and compiled for every Unix's tests, so the one place
    /// the macOS wait differs from the others is tested where the tests run.
    #[cfg(any(test, target_os = "macos"))]
    pub(super) fn relative_deadline(now: Clock, abs: Clock) -> Clock {
        // Both readings' nanoseconds are below 1e9, so the borrow leaves them in range.
        let mut sec = abs.tv_sec.saturating_sub(now.tv_sec);
        let mut nsec = abs.tv_nsec.wrapping_sub(now.tv_nsec);
        if nsec < 0 {
            sec = sec.saturating_sub(1);
            nsec = nsec.wrapping_add(1_000_000_000);
        }
        if sec < 0 {
            return libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
        }
        libc::timespec {
            tv_sec: sec,
            tv_nsec: nsec,
        }
    }

    // ---------------------------------------------------------------------------
    // Task
    // ---------------------------------------------------------------------------

    /// Start a thread running `fun(arg)`.
    ///
    /// `pthread_create` directly, because upstream's is: the handle a caller gets back is
    /// a real `pthread_t` it may hand to `task_join`, and a Rust `JoinHandle` cannot be
    /// one. `attr` is passed through rather than ignored, because a program setting a
    /// stack size on a constrained target is the reason the parameter exists.
    ///
    /// # Safety
    /// `task` must be valid and writable; `attr` must be null or a valid `pthread_attr_t`.
    pub unsafe fn task_spawn(
        task: *mut RawTask,
        attr: *mut TaskAttr,
        fun: extern "C" fn(*mut c_void) -> *mut c_void,
        arg: *mut c_void,
    ) -> ZResult {
        sys(libc::pthread_create(task, attr, fun, arg))
    }

    /// Wait for a started task to finish. The handle is not null.
    ///
    /// # Safety
    /// `handle` must be a task `task_spawn` started and nothing has joined or detached.
    pub unsafe fn task_join(handle: RawTask) -> ZResult {
        sys(libc::pthread_join(handle, core::ptr::null_mut()))
    }

    /// Release a started task WITHOUT waiting. The handle is not null.
    ///
    /// # Safety
    /// As `task_join`.
    pub unsafe fn task_detach(handle: RawTask) -> ZResult {
        sys(libc::pthread_detach(handle))
    }
}
#[cfg(feature = "multi-thread")]
pub use threads::*;

// ---------------------------------------------------------------------------
// Reading a number
// ---------------------------------------------------------------------------

// The C library's number reader in the C locale, which only the advanced publisher's cache reads a
// time's number with.
#[cfg(feature = "advanced")]
mod c_number {
    use core::ffi::c_char;

    /// The C locale's numeric category, which the library's context makes where it is laid and
    /// frees as it goes (`crate::process_pool`), so that no number read after the open makes it.
    /// Linux's and Apple's C libraries read in it with `strtod_l`; bionic's only radix is the C
    /// locale's, so on Android its `strtod` is that reader. Another Unix reads with its `strtod`,
    /// under the program's locale.
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    pub(crate) struct CLocale(libc::locale_t);
    /// The C locale's numeric category, which this Unix's `strtod` reads without.
    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    pub(crate) struct CLocale;

    impl CLocale {
        /// The C locale's numeric category: `None` while the C library cannot make it (it has no
        /// memory).
        pub(crate) fn made() -> Option<Self> {
            // The interpreter has no C library to make one with.
            if cfg!(miri) {
                return None;
            }
            #[cfg(any(target_os = "linux", target_vendor = "apple"))]
            {
                // SAFETY: "C" names the locale every C library has, and a null base makes every
                // other category the C locale's too.
                let made = unsafe {
                    libc::newlocale(libc::LC_NUMERIC_MASK, c"C".as_ptr(), core::ptr::null_mut())
                };
                // Checked before it is held: a locale held is one its drop frees.
                if made.is_null() {
                    None
                } else {
                    Some(Self(made))
                }
            }
            #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
            {
                Some(Self)
            }
        }

        /// A reader of numbers in this locale, its handle copied so that a read holds no lock: it
        /// reads while this locale lives, which the context that made it keeps.
        pub(crate) fn reader(&self) -> CReader {
            #[cfg(any(target_os = "linux", target_vendor = "apple"))]
            {
                CReader(self.0)
            }
            #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
            {
                CReader
            }
        }
    }

    /// A reader of numbers in the C locale ([`CLocale::reader`]): a copy of its handle, which
    /// frees nothing.
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    #[derive(Clone, Copy)]
    pub(crate) struct CReader(libc::locale_t);
    /// A reader of numbers with this Unix's `strtod`.
    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    #[derive(Clone, Copy)]
    pub(crate) struct CReader;

    impl CReader {
        /// The C library's `strtod` in the C locale, whatever locale the program set: a radix
        /// character a program's `setlocale` chose (`,`) would cut a number short or read another.
        ///
        /// # Safety
        /// `text` is a NUL-terminated string, `end` null or a place the reader writes where it
        /// stopped, and the locale this reader was copied from not freed.
        pub(crate) unsafe fn strtod(self, text: *const c_char, end: *mut *mut c_char) -> f64 {
            #[cfg(any(target_os = "linux", target_vendor = "apple"))]
            {
                // SAFETY: the caller's.
                unsafe { strtod_l(text, end, self.0) }
            }
            #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
            {
                // SAFETY: the caller's.
                unsafe { libc::strtod(text, end) }
            }
        }
    }

    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    impl Drop for CLocale {
        fn drop(&mut self) {
            // SAFETY: the locale `made` made, which nothing reads after it goes.
            unsafe { libc::freelocale(self.0) }
        }
    }

    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    extern "C" {
        fn strtod_l(text: *const c_char, end: *mut *mut c_char, locale: libc::locale_t) -> f64;
    }

    /// Runs `read` with this thread's numeric locale one whose radix is `,`, for the test named
    /// `test` by its path in this library's unit tests: a test of a reader that must not follow
    /// the locale a program set. Where the host has no such locale installed, the test makes one
    /// (`comma_locale_made`) and runs itself again in a process that looks there, as the C
    /// library reads where its locales lie from the environment the process starts in.
    #[cfg(all(test, any(target_os = "linux", target_vendor = "apple")))]
    pub(crate) fn in_comma_locale(test: &str, read: impl FnOnce()) {
        let comma = [
            c"de_DE.UTF-8",
            c"de_DE.utf8",
            c"fr_FR.UTF-8",
            c"fr_FR.utf8",
            c"nl_NL.UTF-8",
            c"ru_RU.UTF-8",
        ]
        .into_iter()
        .map(|name| {
            // SAFETY: `name` is a NUL-terminated string and a null base takes the rest from C.
            unsafe { libc::newlocale(libc::LC_NUMERIC_MASK, name.as_ptr(), core::ptr::null_mut()) }
        })
        .find(|locale| !locale.is_null());
        let Some(comma) = comma else {
            again_in_a_made_locale(test);
            return;
        };
        // SAFETY: `comma` is a live locale; the thread's locale is set back before it is freed.
        let before = unsafe { libc::uselocale(comma) };
        // SAFETY: a NUL-terminated literal and no end.
        let plain = unsafe { libc::strtod(c"1.5".as_ptr(), core::ptr::null_mut()) };
        read();
        // SAFETY: `before` is the locale the thread had; `comma` is no longer in use.
        unsafe {
            libc::uselocale(before);
            libc::freelocale(comma);
        }
        assert_eq!(
            plain, 1.0,
            "the comma locale is this thread's while the reader runs"
        );
    }

    /// Runs the test named `test` in a process of its own whose C library looks for its locales
    /// in a directory this makes de_DE.UTF-8 in, whose radix is `,`, with the C library's own
    /// `localedef` and the sources the `locales` package holds. A run that finds none there
    /// either fails, since a test that reads nothing judges nothing.
    #[cfg(all(test, any(target_os = "linux", target_vendor = "apple")))]
    fn again_in_a_made_locale(test: &str) {
        use std::process::Command;
        const LOOKS_IN: &str = "LOCPATH";
        const MADE: &str = "WZ_COMMA_LOCALE_MADE";
        assert!(
            std::env::var_os(MADE).is_none(),
            "the locale made for this process is one it can read"
        );
        // Its name holds no `:`, which `LOOKS_IN` sets its directories apart by.
        let name = test.replace("::", "-");
        let dir =
            std::env::temp_dir().join(format!("wz-comma-locale-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a directory for the locale");
        let made = Command::new("localedef")
            .args(["-i", "de_DE", "-f", "UTF-8"])
            .arg(dir.join("de_DE.UTF-8"))
            .output()
            .expect("`localedef`, the C library's own, runs");
        let ran = made.status.success().then(|| {
            Command::new(std::env::current_exe().expect("this test's executable"))
                .args([test, "--exact"])
                .env(LOOKS_IN, &dir)
                .env(MADE, "1")
                .output()
                .expect("the test runs again")
        });
        let _ = std::fs::remove_dir_all(&dir);
        let ran = ran.unwrap_or_else(|| {
            panic!(
                "no locale whose radix is `,` is installed and `localedef` made none from the \
                 `locales` package's sources: {}",
                String::from_utf8_lossy(&made.stderr)
            )
        });
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(
            ran.status.success() && said.contains("1 passed"),
            "{test} under the locale made for it: {said}{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }
}
#[cfg(all(
    test,
    feature = "advanced",
    any(target_os = "linux", target_vendor = "apple")
))]
pub(crate) use c_number::in_comma_locale;
#[cfg(feature = "advanced")]
pub(crate) use c_number::{CLocale, CReader};

#[cfg(test)]
mod tests {
    use super::*;

    fn at(tv_sec: libc::time_t, tv_nsec: libc::c_long) -> Clock {
        libc::timespec { tv_sec, tv_nsec }
    }

    /// An `unsigned long` of this host as `u64`, whichever width it has.
    fn as_u64<T: Into<u64>>(value: T) -> u64 {
        value.into()
    }

    /// Each unit splits into the whole seconds and the nanoseconds of the rest, and a whole second
    /// has no rest.
    #[test]
    fn a_count_splits_into_whole_seconds_and_the_nanoseconds_left() {
        assert_eq!(split_seconds(2_500_001, Unit::Micro), (2, 500_001_000));
        assert_eq!(split_seconds(1_500, Unit::Milli), (1, 500_000_000));
        assert_eq!(split_seconds(999, Unit::Milli), (0, 999_000_000));
        assert_eq!(split_seconds(7, Unit::Second), (7, 0));
        assert_eq!(split_seconds(0, Unit::Micro), (0, 0));
    }

    /// The one interval body reads nanoseconds and microseconds at each unit, and a part of the
    /// other sign than the seconds borrows a second, in every unit. Turned red by a part divided at
    /// another unit's scale, or a seconds unit that reads the seconds alone.
    #[test]
    fn an_interval_reads_its_parts_at_each_unit() {
        let nanos = NANOS_PER_SECOND as i64;
        assert_eq!(interval(2, 500_001_000, nanos, Unit::Micro), 2_500_001);
        assert_eq!(interval(2, 500_001_000, nanos, Unit::Milli), 2_500);
        assert_eq!(interval(2, 999_999_999, nanos, Unit::Second), 2);
        assert_eq!(interval(1, -1_000, nanos, Unit::Micro), 999_999);
        assert_eq!(interval(3, 250_000, 1_000_000, Unit::Micro), 3_250_000);
        assert_eq!(interval(3, 250_000, 1_000_000, Unit::Milli), 3_250);
        assert_eq!(interval(3, -999_999, 1_000_000, Unit::Second), 2);
        assert_eq!(
            interval(1, -800_000_000, nanos, Unit::Second),
            0,
            "1.9 s to 2.1 s"
        );
        assert_eq!(interval(1, -1_500, nanos, Unit::Micro), 999_998);
        assert_eq!(interval(-1, 800_000_000, nanos, Unit::Second), 0);
        assert_eq!(interval(-2, 500_000_000, nanos, Unit::Milli), -1_500);
        assert_eq!(interval(i64::MAX, 0, nanos, Unit::Micro), i64::MAX);
    }

    /// The carry in `clock_advance` is ONE borrow, and it has to fire when the
    /// nanosecond field crosses 1e9, the single arithmetic step in this family that a
    /// plausible implementation gets wrong by omitting.
    #[test]
    fn advancing_a_clock_normalises_exactly_one_carry() {
        let mut c = at(100, 900_000_000);
        clock_advance(&mut c, Unit::Milli, 200);
        assert_eq!(c.tv_sec, 101, "the carry fired");
        assert_eq!(c.tv_nsec, 100_000_000);

        // No carry when the sum stays below 1e9.
        let mut d = at(5, 1_000);
        clock_advance(&mut d, Unit::Micro, 999);
        assert_eq!((d.tv_sec, d.tv_nsec), (5, 1_000_000));

        // The seconds arm touches only `tv_sec`.
        let mut e = at(7, 123);
        clock_advance(&mut e, Unit::Second, 3);
        assert_eq!((e.tv_sec, e.tv_nsec), (10, 123));
    }

    /// A reading moved past the largest `time_t`, by the seconds or by the carry, is the largest
    /// reading, never one moved back; up to it the move is exact. Turned red by a wrapping add of
    /// the seconds, which reads `ULONG_MAX` seconds as one second back.
    #[test]
    fn advancing_past_the_largest_time_saturates() {
        let mut far = at(100, 5);
        clock_advance(&mut far, Unit::Second, c_ulong::MAX);
        assert_eq!((far.tv_sec, far.tv_nsec), (libc::time_t::MAX, 999_999_999));
        let mut carried = at(libc::time_t::MAX, 900_000_000);
        clock_advance(&mut carried, Unit::Milli, 200);
        assert_eq!(
            (carried.tv_sec, carried.tv_nsec),
            (libc::time_t::MAX, 999_999_999)
        );
        let mut last = at(libc::time_t::MAX - 1, 7);
        clock_advance(&mut last, Unit::Second, 1);
        assert_eq!((last.tv_sec, last.tv_nsec), (libc::time_t::MAX, 7));
    }

    /// `clock_elapsed_between` CLAMPS a negative interval to zero and DROPS the
    /// sub-second part in the seconds arm. Both are upstream behaviours a `Duration`
    /// subtraction would get wrong in opposite directions (panic, and rounding up).
    #[test]
    fn elapsed_between_clamps_backwards_and_truncates_seconds() {
        let early = at(10, 0);
        let late = at(11, 500_000_000);
        assert_eq!(clock_elapsed_between(&late, &early, Unit::Milli), 1_500);
        assert_eq!(clock_elapsed_between(&late, &early, Unit::Micro), 1_500_000);
        assert_eq!(
            clock_elapsed_between(&late, &early, Unit::Second),
            1,
            "1.5 s truncates to 1, it does not round to 2"
        );
        // Backwards: clamped, not wrapped.
        assert_eq!(clock_elapsed_between(&early, &late, Unit::Milli), 0);
        assert_eq!(clock_elapsed_between(&early, &late, Unit::Second), 0);
        // 1.9 s to 2.1 s holds no whole second.
        let (before, after) = (at(1, 900_000_000), at(2, 100_000_000));
        assert_eq!(clock_elapsed_between(&after, &before, Unit::Second), 0);
        assert_eq!(clock_elapsed_between(&after, &before, Unit::Milli), 200);
    }

    /// An interval past what this host's `unsigned long` holds reads as that type's largest
    /// value, never as a short interval it wrapped to: 5,000 s in microseconds is past a 32-bit
    /// `unsigned long` and well inside a 64-bit one, and in milliseconds inside both.
    #[test]
    fn an_interval_past_the_hosts_unsigned_long_saturates() {
        let (epoch, instant) = (at(0, 0), at(5_000, 0));
        assert_eq!(
            as_u64(clock_elapsed_between(&instant, &epoch, Unit::Micro)),
            5_000_000_000_u64.min(as_u64(c_ulong::MAX)),
        );
        assert_eq!(
            clock_elapsed_between(&instant, &epoch, Unit::Milli),
            5_000_000
        );
    }

    /// A wall time in the future, as a clock the host set back leaves one, reads as no time
    /// elapsed in every unit, as a future monotonic reading does. Turned red by a wall interval
    /// cast to `unsigned long` unclamped, which reads it as a huge one.
    #[test]
    fn a_future_wall_time_reads_as_none_elapsed() {
        let now = wall_now();
        let future = libc::timeval {
            tv_sec: now.tv_sec + 3_600,
            tv_usec: now.tv_usec,
        };
        assert_eq!(wall_elapsed(&future, Unit::Second), 0);
        assert_eq!(wall_elapsed(&future, Unit::Milli), 0);
        assert_eq!(wall_elapsed(&future, Unit::Micro), 0);
    }

    /// The ABI claim this layer rests on, asserted rather than assumed: the owned
    /// structs a C program stack-allocates through pico's header are 40 (64 on macOS,
    /// 24 on 32-bit x86 glibc) and 48 bytes, and those are the sizes the pthread
    /// objects wz initialises in place occupy.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn owned_sync_types_match_picos_measured_sizes() {
        // Linux: measured. macOS: `__sig` plus `__opaque[56]` for the mutex and
        // `__opaque[40]` for the condvar, read off Darwin's layout.
        // QNX: measured with the SDP's compiler, 8 B each.
        // 32-bit x86 glibc: `__SIZEOF_PTHREAD_MUTEX_T` of its header, which the test below
        // measures with the C compiler in its 32-bit mode.
        let mutex_bytes = if cfg!(target_os = "macos") {
            64
        } else if cfg!(target_os = "nto") {
            8
        } else if cfg!(all(target_os = "linux", target_arch = "x86")) {
            24
        } else {
            40
        };
        let condvar_bytes = if cfg!(target_os = "nto") { 8 } else { 48 };
        assert_eq!(std::mem::size_of::<RawMutex>(), mutex_bytes);
        assert_eq!(std::mem::size_of::<RawCondvar>(), condvar_bytes);
    }

    // The constants above are a claim read off a header; this is the measurement.
    // pico's unix layer types its mutex, condvar and task attribute as the host's
    // `pthread_*_t` (system/platform/unix.h), so the host C compiler's own `sizeof` is
    // the layout pico programs see, and the Rust types must be exactly that large on
    // every host that builds them. A missing compiler fails the test; it is never a
    // skip. A 32-bit x86 build is tested on a 64-bit host whose compiler emits 64-bit
    // code unless told otherwise, and its 64-bit sizes are not this build's, so the
    // probe is compiled with `-m32` there, as the linker of the build itself is.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn owned_sync_types_match_the_host_c_compilers_pthread_sizes() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let source = "#include <pthread.h>\n#include <stdio.h>\n\
                      int main(void) { printf(\"%zu %zu %zu\\n\", sizeof(pthread_attr_t), \
                      sizeof(pthread_mutex_t), sizeof(pthread_cond_t)); return 0; }\n";
        let exe =
            std::env::temp_dir().join(format!("wz_capi_pico_pthread_sizes_{}", std::process::id()));
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
        let width: &[&str] = if cfg!(target_arch = "x86") {
            &["-m32"]
        } else {
            &[]
        };
        let mut compile = Command::new(&cc)
            .args(width)
            .args(["-x", "c", "-", "-o"])
            .arg(&exe)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("the host C compiler `{cc}` could not be started: {e}"));
        compile
            .stdin
            .take()
            .expect("the compiler's stdin is piped")
            .write_all(source.as_bytes())
            .expect("the probe source reaches the compiler");
        assert!(compile.wait().expect("the compiler finishes").success());
        let out = Command::new(&exe)
            .output()
            .expect("the compiled probe runs");
        std::fs::remove_file(&exe).expect("the probe binary is removed");
        assert!(out.status.success());
        let measured: Vec<usize> = String::from_utf8(out.stdout)
            .expect("the probe prints ASCII")
            .split_whitespace()
            .map(|n| n.parse().expect("the probe prints three integers"))
            .collect();
        assert_eq!(
            measured,
            [
                std::mem::size_of::<TaskAttr>(),
                std::mem::size_of::<RawMutex>(),
                std::mem::size_of::<RawCondvar>(),
            ],
            "pthread_attr_t, pthread_mutex_t, pthread_cond_t as the host C compiler sizes them"
        );
    }

    /// The one place the macOS condvar wait differs, tested where the tests run.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn a_relative_deadline_is_the_interval_to_the_instant_or_zero() {
        let same = |a: Clock, b: Clock| a.tv_sec == b.tv_sec && a.tv_nsec == b.tv_nsec;
        // Later in the same second, and across a second boundary with a borrow.
        assert!(same(
            relative_deadline(at(10, 100), at(10, 600)),
            at(0, 500)
        ));
        assert!(same(
            relative_deadline(at(10, 900_000_000), at(12, 100_000_000)),
            at(1, 200_000_000)
        ));
        assert!(same(relative_deadline(at(10, 0), at(12, 0)), at(2, 0)));
        // Now, and any instant already past, are zero, never a negative interval.
        assert!(same(relative_deadline(at(10, 500), at(10, 500)), at(0, 0)));
        assert!(same(relative_deadline(at(10, 600), at(10, 500)), at(0, 0)));
        assert!(same(
            relative_deadline(at(11, 0), at(10, 999_999_999)),
            at(0, 0)
        ));
    }
}

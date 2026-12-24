// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The platform helpers upstream's examples call to stay alive and to time
//! themselves.
//!
//! None of this is zenoh — it is the portability shim zenoh-c exports so an
//! example does not have to `#include <unistd.h>` or pick a clock per platform.
//! It is here because a drop-in that does not export it does not link `z_sub.c`
//! or `z_sub_thr.c`.
//!
//! ## `z_clock_t`'s CONTENTS are wz's to choose; its FOOTPRINT is not
//!
//! `z_clock_t` is `{ uint64_t t; const void *t_base; }`
//! (`zenoh_commons.h:466-469`) — 16 bytes, and the C side stack-allocates one and
//! passes it back. It never READS either field: the only producer is
//! [`z_clock_now`] and the only consumers are the three `z_clock_elapsed_*`, all
//! in this library. So the encoding below (nanoseconds since a process-global
//! monotonic base, with `t_base` unused) is an internal choice, while the size
//! and the by-value return are the ABI.
//!
//! The reading is the host's monotonic clock rather than its wall clock: upstream
//! calls this the "monotonic clock", and a wall clock stepping backwards would make
//! a throughput benchmark print a negative interval as a huge unsigned one.
//!
//! ## The host's own calls, not `std`'s
//!
//! The clocks and the sleeps are `wz-host-sync`'s, the host layer the pico ABI's
//! platform doors read too: a failed read of a clock answers `None` or a
//! saturated value there, where `std`'s `SystemTime`, `Instant` and
//! `thread::sleep` each end a failed system call in a panic, so a door over them
//! could panic though nothing the caller passed was wrong.

use std::ffi::c_char;

use crate::ffi::{guard_val, guarded};
use crate::result::{ZResult, Z_OK};

/// zenoh-c `z_clock_t` (`zenoh_commons.h:466-469`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct z_clock_t {
    /// Nanoseconds on the host's monotonic clock. See the module note for why the
    /// encoding is wz's to pick.
    pub t: u64,
    /// Upstream's platform slot. Unused here, and always null.
    pub t_base: *const std::ffi::c_void,
}

const _: () = {
    assert!(std::mem::size_of::<z_clock_t>() == 16);
    assert!(std::mem::align_of::<z_clock_t>() == 8);
};

/// Nanoseconds on the host's monotonic clock, which never steps back.
fn monotonic_nanos() -> u64 {
    wz_host_sync::monotonic_ns()
}

/// The current monotonic time point (zenoh-c `z_clock_now`).
///
/// Returned BY VALUE: 16 bytes of integer/pointer fields, which SysV x86-64
/// classifies into RAX:RDX rather than a hidden out-pointer. The const assertion
/// above is what keeps that true — a 17th byte would silently change the calling
/// convention on the wz side only.
#[no_mangle]
pub extern "C" fn z_clock_now() -> z_clock_t {
    guard_val(
        z_clock_t {
            t: 0,
            t_base: std::ptr::null(),
        },
        || z_clock_t {
            t: monotonic_nanos(),
            t_base: std::ptr::null(),
        },
    )
}

/// Nanoseconds elapsed since `time`, or 0 for a null pointer.
///
/// Saturating rather than wrapping: a caller who passes a clock from the FUTURE
/// (one this library never produces, but a zeroed struct is not) gets 0 instead
/// of an interval near `u64::MAX`.
///
/// # Safety
/// `time` must be null or a valid `z_clock_t`.
unsafe fn elapsed_nanos(time: *const z_clock_t) -> u64 {
    if time.is_null() {
        return 0;
    }
    // SAFETY: the caller's contract.
    monotonic_nanos().saturating_sub(unsafe { (*time).t })
}

/// Microseconds since `time` was taken (zenoh-c `z_clock_elapsed_us`).
///
/// # Safety
/// `time` must be null or a valid `z_clock_t`.
#[no_mangle]
pub unsafe extern "C" fn z_clock_elapsed_us(time: *const z_clock_t) -> u64 {
    guard_val(0, || unsafe { elapsed_nanos(time) } / 1_000)
}

/// Milliseconds since `time` was taken (zenoh-c `z_clock_elapsed_ms`).
///
/// # Safety
/// `time` must be null or a valid `z_clock_t`.
#[no_mangle]
pub unsafe extern "C" fn z_clock_elapsed_ms(time: *const z_clock_t) -> u64 {
    guard_val(0, || unsafe { elapsed_nanos(time) } / 1_000_000)
}

/// Seconds since `time` was taken (zenoh-c `z_clock_elapsed_s`).
///
/// # Safety
/// `time` must be null or a valid `z_clock_t`.
#[no_mangle]
pub unsafe extern "C" fn z_clock_elapsed_s(time: *const z_clock_t) -> u64 {
    guard_val(0, || unsafe { elapsed_nanos(time) } / 1_000_000_000)
}

/// Sleep for `time` seconds (zenoh-c `z_sleep_s`).
///
/// Upstream returns a `z_result_t`; the host's sleep sleeps again what an
/// interruption left, so it does not fail and this is always `Z_OK`.
///
/// # Safety
/// No pointers are dereferenced. `unsafe` for signature parity with the rest of
/// the exported surface would be noise, so this one is safe — the ABI is
/// unaffected either way.
#[no_mangle]
pub extern "C" fn z_sleep_s(time: usize) -> ZResult {
    guarded(|| {
        wz_host_sync::sleep_us((time as u64).saturating_mul(1_000_000));
        Z_OK
    })
}

// --- R311y564: the WALL-CLOCK, RANDOM and TASK surfaces ---------------------
//
// `z_clock_t` above is the MONOTONIC clock (`CLOCK_MONOTONIC`, for measuring
// intervals). `z_time_t` below is the WALL clock, and upstream keeps them
// separate because they answer different questions — a wall clock can jump
// backwards, a monotonic one cannot. Both are exported and they are not
// interchangeable.

/// zenoh-c's `z_time_t` (`zenoh_commons.h:1245-1247`) — a wall-clock instant as
/// one `uint64_t`.
///
/// The field is opaque to a C caller (upstream never documents its unit), so
/// this build stores MICROSECONDS since the Unix epoch: it is the finest unit
/// any `z_time_elapsed_*` reader needs, so every reader divides rather than
/// losing precision.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct z_time_t {
    /// Microseconds since the Unix epoch.
    pub t: u64,
}

const _: () = {
    assert!(std::mem::size_of::<z_time_t>() == 8);
    assert!(std::mem::align_of::<z_time_t>() == 8);
};

/// Microseconds since the Unix epoch on the host's wall clock, or 0 if the clock
/// is before it.
fn epoch_micros() -> u64 {
    wz_host_sync::wall_clock().map_or(0, |(secs, nanos)| {
        secs.saturating_mul(1_000_000)
            .saturating_add(u64::from(nanos / 1_000))
    })
}

/// The longest rendering of [`epoch_micros`]: the fourteen digits of the seconds
/// `u64::MAX` microseconds hold, the point and six digits of microseconds.
const EPOCH_TEXT_MAX: usize = 14 + 1 + 6;

/// `micros` as `<seconds>.<microseconds>`, the microseconds at six digits, in
/// the tail of the array from the index returned. Written from the last byte back
/// through the array's own iterator, so no index is checked and no memory is
/// taken: the rendering a door writes into its caller's buffer cannot fail.
fn render_epoch_micros(micros: u64) -> ([u8; EPOCH_TEXT_MAX], usize) {
    let mut text = [0u8; EPOCH_TEXT_MAX];
    let mut fraction = micros % 1_000_000;
    let mut seconds = micros / 1_000_000;
    let mut written = 0usize;
    let mut slots = text.iter_mut().rev();
    for slot in slots.by_ref().take(6) {
        *slot = b'0' + (fraction % 10) as u8;
        fraction /= 10;
        written += 1;
    }
    if let Some(slot) = slots.next() {
        *slot = b'.';
        written += 1;
    }
    for slot in slots {
        *slot = b'0' + (seconds % 10) as u8;
        seconds /= 10;
        written += 1;
        if seconds == 0 {
            break;
        }
    }
    (text, EPOCH_TEXT_MAX - written)
}

/// The current wall-clock instant (zenoh-c `z_time_now`).
#[no_mangle]
pub extern "C" fn z_time_now() -> z_time_t {
    z_time_t { t: epoch_micros() }
}

/// The elapsed microseconds since `time` (zenoh-c `z_time_elapsed_us`).
///
/// SATURATES at 0 rather than wrapping, for the same reason
/// [`z_clock_elapsed_us`] does: a wall clock can legitimately move backwards
/// (NTP), and a wrapped `u64` would read as ~584 000 years of uptime.
///
/// # Safety
/// `time` must be null or a valid `z_time_t`.
#[no_mangle]
pub unsafe extern "C" fn z_time_elapsed_us(time: *const z_time_t) -> u64 {
    guard_val(0, || {
        if time.is_null() {
            return 0;
        }
        // SAFETY: the caller's contract.
        epoch_micros().saturating_sub(unsafe { (*time).t })
    })
}

/// The elapsed milliseconds since `time` (zenoh-c `z_time_elapsed_ms`).
///
/// # Safety
/// `time` must be null or a valid `z_time_t`.
#[no_mangle]
pub unsafe extern "C" fn z_time_elapsed_ms(time: *const z_time_t) -> u64 {
    // SAFETY: the caller's contract, delegated — one clock read, so the three
    // readings cannot disagree about which instant "now" was.
    (unsafe { z_time_elapsed_us(time) }) / 1_000
}

/// The elapsed seconds since `time` (zenoh-c `z_time_elapsed_s`).
///
/// # Safety
/// `time` must be null or a valid `z_time_t`.
#[no_mangle]
pub unsafe extern "C" fn z_time_elapsed_s(time: *const z_time_t) -> u64 {
    // SAFETY: the caller's contract, delegated.
    (unsafe { z_time_elapsed_us(time) }) / 1_000_000
}

/// Render the current time into the caller's buffer (zenoh-c
/// `z_time_now_as_str`).
///
/// Returns `buf`, which is what upstream's signature promises and what a caller
/// passes straight to `printf`. The buffer is always NUL-terminated, including
/// when it is too short for the rendering — a truncated timestamp is a bad log
/// line, an unterminated one is a read past the end.
///
/// # Safety
/// `buf` must be null or point at `len` WRITABLE bytes.
#[no_mangle]
pub unsafe extern "C" fn z_time_now_as_str(buf: *const c_char, len: usize) -> *const c_char {
    guard_val(buf, || {
        if buf.is_null() || len == 0 {
            return buf;
        }
        let (text, start) = render_epoch_micros(epoch_micros());
        let bytes = text.get(start..).unwrap_or_default();
        // One byte of the caller's buffer is reserved for the terminator.
        let n = bytes.len().min(len - 1);
        // SAFETY: the caller's contract — `len` writable bytes, and `n < len`.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, n);
            *(buf as *mut u8).add(n) = 0;
        }
        buf
    })
}

/// Sleep for `time` microseconds (zenoh-c `z_sleep_us`).
#[no_mangle]
pub extern "C" fn z_sleep_us(time: usize) -> ZResult {
    guarded(|| {
        wz_host_sync::sleep_us(time as u64);
        Z_OK
    })
}

/// Fill `buf` with `len` random bytes (zenoh-c `z_random_fill`).
///
/// # Safety
/// `buf` must be null or point at `len` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_random_fill(buf: *mut std::ffi::c_void, len: usize) {
    guard_val((), || {
        if buf.is_null() || len == 0 {
            return;
        }
        // SAFETY: the caller's contract.
        let out = unsafe { std::slice::from_raw_parts_mut(buf.cast::<u8>(), len) };
        fill_random(out);
    });
}

/// The random source behind the whole family: the host's generator
/// (`wz_host_sync::random_fill`: `getrandom(2)` on Linux, `ProcessPrng` on
/// Windows), the one the session's own entropy draws from, with a counter-based
/// fallback if the host gives none. The fallback is NOT cryptographic and does not
/// claim to be: upstream's own `z_random_*` is documented as a convenience for
/// example programs (nonces, jittered sleeps), and this crate's security surface
/// (`extauth`, TLS) does not route through it.
fn fill_random(out: &mut [u8]) {
    if wz_host_sync::random_fill(out) {
        return;
    }
    // Fallback: splitmix64 seeded from both clocks, this thread and where `out` lies.
    let mut state = wz_host_sync::monotonic_ns()
        ^ epoch_micros().rotate_left(32)
        ^ (wz_host_sync::current_thread() as u64).rotate_left(16)
        ^ out.as_ptr() as usize as u64;
    for chunk in out.chunks_mut(8) {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        for (byte, source) in chunk.iter_mut().zip(z.to_le_bytes()) {
            *byte = source;
        }
    }
}

/// One random byte (zenoh-c `z_random_u8`).
#[no_mangle]
pub extern "C" fn z_random_u8() -> u8 {
    let mut buf = [0u8; 1];
    fill_random(&mut buf);
    buf[0]
}

/// A random `u16` (zenoh-c `z_random_u16`).
#[no_mangle]
pub extern "C" fn z_random_u16() -> u16 {
    let mut buf = [0u8; 2];
    fill_random(&mut buf);
    u16::from_le_bytes(buf)
}

/// A random `u32` (zenoh-c `z_random_u32`).
#[no_mangle]
pub extern "C" fn z_random_u32() -> u32 {
    let mut buf = [0u8; 4];
    fill_random(&mut buf);
    u32::from_le_bytes(buf)
}

/// A random `u64` (zenoh-c `z_random_u64`).
#[no_mangle]
pub extern "C" fn z_random_u64() -> u64 {
    let mut buf = [0u8; 8];
    fill_random(&mut buf);
    u64::from_le_bytes(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each elapsed reading is the interval in its own unit, truncated: it lies between the
    /// intervals two reads of the same monotonic clock around it give, however long the host takes
    /// between them. The interval is made by a start set back five seconds, so each unit's divisor
    /// shows, and nothing is waited for. A clock that ran backwards, or divisors transposed, fails
    /// here.
    #[test]
    fn each_elapsed_reading_is_the_interval_in_its_unit() {
        const BACK_NS: u64 = 5_000_000_000;
        // A host up for less than that starts at its clock's zero, and the bounds below follow.
        let start = z_clock_t {
            t: z_clock_now().t.saturating_sub(BACK_NS),
            t_base: std::ptr::null(),
        };
        let doors: [(unsafe extern "C" fn(*const z_clock_t) -> u64, u64); 3] = [
            (z_clock_elapsed_us, 1_000),
            (z_clock_elapsed_ms, 1_000_000),
            (z_clock_elapsed_s, 1_000_000_000),
        ];
        for (elapsed, unit_ns) in doors {
            let before = z_clock_now().t - start.t;
            // SAFETY: `start` is a live local.
            let read = unsafe { elapsed(&start) };
            let after = z_clock_now().t - start.t;
            assert!(
                (before / unit_ns..=after / unit_ns).contains(&read),
                "{read} units of {unit_ns} ns between {before} and {after} ns"
            );
        }
    }

    /// A null clock is 0, not a crash and not an enormous interval — the guard is
    /// what keeps a C caller's uninitialised pointer from reading as uptime.
    #[test]
    fn a_null_clock_elapses_zero() {
        // SAFETY: null is explicitly in the contract.
        unsafe {
            assert_eq!(z_clock_elapsed_us(std::ptr::null()), 0);
            assert_eq!(z_clock_elapsed_ms(std::ptr::null()), 0);
            assert_eq!(z_clock_elapsed_s(std::ptr::null()), 0);
        }
    }

    /// A clock from the FUTURE saturates to 0 rather than wrapping to ~u64::MAX.
    /// `z_clock_now` never produces one, but a zeroed-then-poked struct can.
    #[test]
    fn a_future_clock_saturates_rather_than_wrapping() {
        let future = z_clock_t {
            t: u64::MAX,
            t_base: std::ptr::null(),
        };
        // SAFETY: `future` is a live local.
        assert_eq!(unsafe { z_clock_elapsed_ms(&future) }, 0);
    }

    /// The rendering `z_time_now_as_str` writes: whole seconds, a point and the
    /// microseconds at six digits, the largest reading filling the array exactly.
    /// A rendering that dropped the fraction's leading zeros, or an array one byte
    /// short of `u64::MAX`'s rendering, fails here.
    #[test]
    fn an_epoch_reading_renders_as_seconds_and_six_digits_of_microseconds() {
        let rendered = |micros: u64| {
            let (text, start) = render_epoch_micros(micros);
            String::from_utf8(text[start..].to_vec()).expect("ASCII digits")
        };
        assert_eq!(rendered(1_234_567_890_123_456), "1234567890.123456");
        assert_eq!(rendered(0), "0.000000");
        assert_eq!(rendered(5), "0.000005");
        assert_eq!(rendered(7_000_000), "7.000000");
        assert_eq!(rendered(u64::MAX), "18446744073709.551615");
        assert_eq!(render_epoch_micros(u64::MAX).1, 0, "the largest fills it");
    }

    /// `z_time_now_as_str` writes the host's wall clock into the caller's buffer
    /// and terminates it, cut to the buffer when it is short.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's date (CLOCK_REALTIME), which the interpreter \
                  keeps from its run"
    )]
    fn time_now_as_str_writes_the_wall_clock_terminated() {
        let (before, _) = wz_host_sync::wall_clock().expect("a host clock after 1970");
        let mut buf = [0x7f as c_char; 64];
        // SAFETY: a live local of the length passed, written through its mutable pointer.
        let out = unsafe { z_time_now_as_str(buf.as_mut_ptr().cast_const(), buf.len()) };
        assert_eq!(out, buf.as_ptr(), "the caller's buffer is returned");
        // SAFETY: terminated by the door.
        let text = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }
            .to_str()
            .expect("ASCII");
        let (seconds, micros) = text.split_once('.').expect("a point");
        assert_eq!(micros.len(), 6, "six digits of microseconds in {text}");
        let seconds: u64 = seconds.parse().expect("whole seconds");
        let (after, _) = wz_host_sync::wall_clock().expect("a host clock after 1970");
        assert!(
            (before..=after).contains(&seconds),
            "{seconds} is read between {before} and {after} of the wall clock"
        );

        let mut short = [0x7f as c_char; 4];
        // SAFETY: a live local of the length passed, written through its mutable pointer.
        unsafe { z_time_now_as_str(short.as_mut_ptr().cast_const(), short.len()) };
        // SAFETY: terminated by the door.
        let cut = unsafe { std::ffi::CStr::from_ptr(short.as_ptr()) }.to_bytes();
        assert_eq!(
            cut.len(),
            3,
            "cut to the buffer and terminated in its last byte"
        );
        assert!(
            cut.iter().all(u8::is_ascii_digit),
            "the leading digits: {cut:?}"
        );
    }

    /// The random family fills what it is asked from the host's generator: a long
    /// fill to its last byte and no further, and two draws that differ. A fill that
    /// stopped at the generator's first call, or wrote past `len`, fails here.
    #[test]
    fn the_random_family_fills_exactly_what_it_is_asked() {
        let mut buf = [0u8; 1024];
        // SAFETY: a live local, 1000 of its bytes passed.
        unsafe { z_random_fill(buf.as_mut_ptr().cast(), 1000) };
        assert!(buf[992..1000].iter().any(|&b| b != 0), "the tail is filled");
        assert_eq!(buf[1000..], [0u8; 24], "nothing past the length is written");
        assert_ne!(z_random_u64(), z_random_u64(), "two draws differ");
    }

    /// The sleeps sleep at least what they are asked, on the clock the doors read.
    #[test]
    fn the_sleeps_last_at_least_what_they_ask() {
        let start = z_clock_now();
        assert_eq!(z_sleep_us(20_000), Z_OK);
        // SAFETY: `start` is a live local.
        assert!(unsafe { z_clock_elapsed_ms(&start) } >= 20);
        assert_eq!(z_sleep_s(0), Z_OK);
    }
}

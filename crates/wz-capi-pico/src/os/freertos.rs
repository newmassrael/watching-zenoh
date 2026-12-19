// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The FreeRTOS host layer of an lwIP image, in its arm of one thread: the kernel's heap, its tick
//! and its delay, and the board's random source and wall clock, as zenoh-pico's own FreeRTOS
//! backend uses them (`vendor/zenoh-pico/src/system/freertos/system.c` @
//! `z_clock_t z_clock_now(void) { return xTaskGetTickCount(); }`).
//!
//! zenoh-pico's header types the clock as `TickType_t` and the wall time as `struct timeval`
//! (`vendor/zenoh-pico/include/zenoh-pico/system/platform/freertos/lwip.h` @
//! `typedef TickType_t z_clock_t;`), whose `time_t` is 64-bit and whose microseconds a `long` in
//! the newlib of an Arm image. The arm of many threads, with pico's mutex, condvar and task, is
//! refused beside `os-lwip` (`src/lib.rs`), so none is here.
//!
//! The random source and the wall clock are the board's two hooks the engine reads as well
//! (`wz-runtime-freertos`'s `FreertosEntropy` and `FreertosEpoch`), so an image has one of each.

use core::ffi::{c_long, c_ulong, c_void};

use freertos_sys::{pvPortMalloc, vPortFree, vTaskDelay, xTaskGetTickCount, TickType_t};
use wz_session_core::entropy::EntropySource;
use wz_session_core::epoch::EpochSource;

use super::zephyr_arith as arith;
use super::{micros_of, wide_count, Unit};
use crate::coop_host::TICK_HZ;

/// pico `z_clock_t`: the kernel's `TickType_t`.
pub type Clock = TickType_t;

/// pico `z_time_t`: `struct timeval`, the WALL clock, a 64-bit `time_t` and a `long`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallTime {
    pub tv_sec: i64,
    pub tv_usec: c_long,
}

// ---------------------------------------------------------------------------
// Memory and sleep
// ---------------------------------------------------------------------------

/// pico `z_malloc`: NULL for no bytes, the kernel heap's `pvPortMalloc` for any other count, as
/// pico's FreeRTOS backend's is.
pub unsafe fn malloc(size: usize) -> *mut c_void {
    if size == 0 {
        return core::ptr::null_mut();
    }
    pvPortMalloc(size)
}

/// pico `z_free`: `vPortFree`, null-tolerant as it is.
pub unsafe fn free(ptr: *mut c_void) {
    vPortFree(ptr)
}

/// pico `z_realloc`: NULL, always. The kernel heap has no realloc, and pico's FreeRTOS backend
/// answers NULL for that reason.
pub unsafe fn realloc(_ptr: *mut c_void, _size: usize) -> *mut c_void {
    core::ptr::null_mut()
}

/// Sleep at least `time` of `unit`: `vTaskDelay` for its ticks, rounded up, where pico's
/// `pdMS_TO_TICKS` of the whole milliseconds sleeps none for less than one.
pub fn sleep(unit: Unit, time: usize) {
    let ticks = arith::ticks_of(micros_of(unit, time), Unit::Micro, TICK_HZ, true);
    // SAFETY: called from a task, as every export of the library is.
    unsafe { vTaskDelay(ticks) };
}

// ---------------------------------------------------------------------------
// Monotonic clock
// ---------------------------------------------------------------------------

/// Read the monotonic clock: `xTaskGetTickCount`, as pico does.
pub fn clock_now() -> Clock {
    // SAFETY: the kernel's tick count, read from a task.
    unsafe { xTaskGetTickCount() }
}

/// Elapsed time in `unit` between two readings, clamped to 0 when negative, as pico's
/// `zp_clock_elapsed_*_since` are, read across the count's wrap, and the largest `unsigned long`
/// past what one holds.
pub fn clock_elapsed_between(instant: &Clock, epoch: &Clock, unit: Unit) -> c_ulong {
    c_ulong::try_from(arith::ticks_elapsed(*instant, *epoch, TICK_HZ, unit)).unwrap_or(c_ulong::MAX)
}

/// Move a reading FORWARD by `duration` units, in whole ticks, wrapping as the count does.
pub fn clock_advance(clock: &mut Clock, unit: Unit, duration: c_ulong) {
    *clock = clock.wrapping_add(arith::ticks_of(wide_count(duration), unit, TICK_HZ, false));
}

// ---------------------------------------------------------------------------
// Wall clock and randomness
// ---------------------------------------------------------------------------

/// Read the wall clock: the board's `wzApplicationGetTimeSinceEpoch`, in microseconds; the epoch
/// itself where the board does not know the date, as `gettimeofday` of a board with no clock reads.
pub fn wall_now() -> WallTime {
    match wz_runtime_freertos::FreertosEpoch.try_since_epoch() {
        Ok(since) => WallTime {
            tv_sec: i64::try_from(since.secs).unwrap_or(i64::MAX),
            // Below a million, so a `long` of any width holds it.
            tv_usec: (since.nanos / 1_000) as c_long,
        },
        Err(_) => WallTime {
            tv_sec: 0,
            tv_usec: 0,
        },
    }
}

/// Fill `len` bytes of `buf` from the board's `xApplicationGetRandomNumber`; all zero where the
/// board's source refuses, so no byte of a refused draw is read as one.
///
/// # Safety
/// `buf` must point at `len` writable bytes.
pub unsafe fn random_fill(buf: *mut c_void, len: usize) {
    if len == 0 {
        return;
    }
    let bytes = core::slice::from_raw_parts_mut(buf.cast::<u8>(), len);
    if wz_runtime_freertos::FreertosEntropy
        .try_fill_bytes(bytes)
        .is_err()
    {
        bytes.fill(0);
    }
}

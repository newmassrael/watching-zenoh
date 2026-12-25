// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `freertos-sys` — hand-written FFI for the FreeRTOS-Kernel core task
//! API used by the watching-zenoh **cooperative single-task profile**
//! (`wz-runtime-freertos`, R311y24+). The vendored kernel C is statically
//! compiled by `build.rs` only on a bare-metal Cortex-M cross target
//! (`vendor/freertos-kernel`, ARM_CM3 port); host builds carry these decls but
//! link nothing.
//!
//! The surface is intentionally minimal: one task hosts the wz cooperative
//! async executor (`run_until_idle` from `wz-runtime-coop`), so the runtime
//! needs only task create / start-scheduler / delay / tick-count / delete plus
//! the heap_4 allocator. Software timers, queues-as-IPC, event groups, and
//! co-routines are disabled in the reference `FreeRTOSConfig.h`.
//!
//! Hand-written (not bindgen) because the FreeRTOS headers are heavily
//! config-macro-dependent; the ABI for these few functions is stable across
//! the ARMv7-M port and a curated surface avoids bindgen's config-coupling.

#![no_std]
#![allow(non_camel_case_types)]
#![allow(non_upper_case_globals)]

#[cfg(test)]
use wz_test_panics as _;

use core::ffi::{c_char, c_void};

/// FreeRTOS `BaseType_t` — `long` on the ARMv7-M port (32-bit).
pub type BaseType_t = i32;
/// FreeRTOS `UBaseType_t` — `unsigned long` on the ARMv7-M port (32-bit).
pub type UBaseType_t = u32;
/// FreeRTOS `TickType_t` — 32-bit per `configTICK_TYPE_WIDTH_IN_BITS = 32`.
///
/// A `WZ_FREERTOS_CONFIG` with another width does not build: `abi_check.c` holds these widths
/// against the kernel's headers.
pub type TickType_t = u32;

/// The kernel's tick count at 64 bits, as [`vTaskSetTimeOutState`] fills it. The two fields are
/// the vendored kernel's own (`include/task.h`), whose layout `abi_check.c` holds.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(non_snake_case)]
pub struct TimeOut_t {
    /// How many times the tick count overflowed since the kernel started.
    pub xOverflowCount: BaseType_t,
    /// The tick count.
    pub xTimeOnEntering: TickType_t,
}

/// The kernel's tick rate, `configTICK_RATE_HZ` of the `FreeRTOSConfig.h` this build was given
/// (`WZ_FREERTOS_CONFIG`), as the C compiler reads it there. `None` in a build given none, whose
/// kernel is not known. An image names its rate by [`tick_rate_hz!`], which refuses that build.
pub const TICK_RATE_HZ: Option<TickType_t> = include!(concat!(env!("OUT_DIR"), "/tick_rate.in"));

/// The tick rate of the kernel this image is built for, a constant ([`TICK_RATE_HZ`]). A build
/// given no kernel config does not compile: a clock at a guessed rate runs every timeout by the
/// ratio of the two, with nothing failing.
///
/// ```ignore
/// const TICK_HZ: u32 = freertos_sys::tick_rate_hz!();
/// ```
#[macro_export]
macro_rules! tick_rate_hz {
    // `cfg!(doc)` expands in the caller's crate: its documentation runs no board and needs the
    // type alone.
    () => {
        match $crate::TICK_RATE_HZ {
            Some(rate) => rate,
            None if cfg!(doc) => 1,
            None => panic!(
                "WZ_FREERTOS_CONFIG is not set: name the directory of the image's \
                 FreeRTOSConfig.h, whose configTICK_RATE_HZ is the clock's rate"
            ),
        }
    };
}

/// Opaque `TaskHandle_t` (pointer to the kernel's TCB).
pub type TaskHandle_t = *mut c_void;
/// Task entry point: `void (*)(void *)`.
pub type TaskFunction_t = Option<unsafe extern "C" fn(*mut c_void)>;

/// `xTaskCreate` success.
pub const pdPASS: BaseType_t = 1;
/// `xTaskCreate` failure (e.g. heap exhausted).
pub const pdFAIL: BaseType_t = 0;
pub const pdTRUE: BaseType_t = 1;
pub const pdFALSE: BaseType_t = 0;

extern "C" {
    /// Create a task. `us_stack_depth` is in WORDS (not bytes). ABI NOTE: the
    /// `u16` width is tied to `configSTACK_DEPTH_TYPE = uint16_t` in the
    /// reference `port/cross-test/FreeRTOSConfig.h`; a `WZ_FREERTOS_CONFIG`
    /// override MUST keep `configSTACK_DEPTH_TYPE = uint16_t` (the FreeRTOS
    /// default is `StackType_t` = `uint32_t`), or this signature's ABI silently
    /// diverges from the compiled kernel. Returns [`pdPASS`] or [`pdFAIL`].
    pub fn xTaskCreate(
        px_task_code: TaskFunction_t,
        pc_name: *const c_char,
        us_stack_depth: u16,
        pv_parameters: *mut c_void,
        ux_priority: UBaseType_t,
        px_created_task: *mut TaskHandle_t,
    ) -> BaseType_t;

    /// Start the scheduler. Does not return on success (the idle task + the
    /// created tasks run); only returns if there was insufficient heap for the
    /// idle/timer tasks.
    pub fn vTaskStartScheduler();

    /// Block the calling task for `xticks_to_delay` ticks.
    pub fn vTaskDelay(xticks_to_delay: TickType_t);

    /// Delete a task (`NULL` = the calling task).
    pub fn vTaskDelete(x_task_to_delete: TaskHandle_t);

    /// Ticks since `vTaskStartScheduler`, returning to 0 when they pass the width of
    /// [`TickType_t`]: a count to take differences of. A clock that never goes back reads
    /// [`vTaskSetTimeOutState`].
    pub fn xTaskGetTickCount() -> TickType_t;

    /// The tick count and the number of times it overflowed, read together in one critical
    /// section, so a tick between the two reads cannot pair one side's count with the other's.
    /// For a task, never an interrupt: the section is the task-level one.
    pub fn vTaskSetTimeOutState(px_time_out: *mut TimeOut_t);

    /// heap_4 allocator (the `#[global_allocator]` for the FreeRTOS profile
    /// bridges to these).
    pub fn pvPortMalloc(x_wanted_size: usize) -> *mut c_void;
    /// Free a block from [`pvPortMalloc`].
    pub fn vPortFree(pv: *mut c_void);
    /// heap_4's bytes free now. Zero until the first [`pvPortMalloc`]
    /// initialises the heap, so a board reads it after one allocation.
    pub fn xPortGetFreeHeapSize() -> usize;
    /// heap_4's low-water mark: the fewest bytes that were ever free since
    /// the heap was initialised (the heap's peak use, measured by the kernel).
    pub fn xPortGetMinimumEverFreeHeapSize() -> usize;

    /// The fewest WORDS of `x_task`'s stack that were ever unused (`NULL` =
    /// the calling task), read from the fill the kernel paints new stacks
    /// with. Needs `INCLUDE_uxTaskGetStackHighWaterMark = 1` in the deploy's
    /// `FreeRTOSConfig.h`, or the kernel does not compile it.
    pub fn uxTaskGetStackHighWaterMark(x_task: TaskHandle_t) -> UBaseType_t;

    /// ARMv7-M port exception handlers — the deploy crate's cortex-m-rt vector
    /// table routes `SVCall` / `PendSV` / `SysTick` to these (indirect routing;
    /// `configCHECK_HANDLER_INSTALLATION = 0`).
    pub fn vPortSVCHandler();
    pub fn xPortPendSVHandler();
    pub fn xPortSysTickHandler();
}

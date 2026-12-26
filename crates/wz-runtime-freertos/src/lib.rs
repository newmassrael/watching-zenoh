// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `wz-runtime-freertos` — the FreeRTOS **cooperative single-task profile**.
//!
//! This crate is deliberately THIN. It does not reimplement the async executor
//! or `impl Runtime` — that is the audited [`wz_runtime_coop::CoopRuntime`]
//! (task pool, custom waker, cancel, timer queue), generic over a
//! [`ClockSource`]. The FreeRTOS profile is exactly that executor running
//! inside ONE FreeRTOS task (the analogue of zenoh-pico's
//! `Z_FEATURE_MULTI_THREAD=0` single-thread mode), so this crate supplies only
//! the two FreeRTOS-specific SEAMS:
//!
//! 1. [`FreertosClock`] — a [`ClockSource`] over the kernel tick counter and its
//!    overflows (`vTaskSetTimeOutState`), const-generic over `configTICK_RATE_HZ`.
//! 2. [`FreertosAllocator`] — a [`GlobalAlloc`] over the FreeRTOS heap_4
//!    allocator (`pvPortMalloc`/`vPortFree`). The deploy binary declares it as
//!    its `#[global_allocator]`.
//! 3. R2913 — [`FreertosEntropy`], the session core's
//!    entropy port over the FreeRTOS application hook
//!    `xApplicationGetRandomNumber`, the one zenoh-pico's FreeRTOS port draws
//!    from (`vendor/zenoh-pico/src/system/freertos/system.c`, `z_random_u32`).
//! 4. R2914 — [`FreertosEpoch`], the session core's
//!    time-since-epoch port over the board hook
//!    `wzApplicationGetTimeSinceEpoch`, the read zenoh-pico's FreeRTOS port
//!    makes through `gettimeofday` (`_z_get_time_since_epoch`).
//!
//! [`FreertosRuntime`] is then just `CoopRuntime<FreertosClock<TICK_HZ>>`.
//!
//! The synchronisation seam needs nothing here: `CoopRuntime` already uses
//! `critical_section::Mutex`, and the deploy supplies the `critical-section`
//! impl (FreeRTOS has one, as does cortex-m). Networking reuses NO_SYS=1 lwIP
//! via `wz-link-lwip` (no FreeRTOS `sys_arch` needed — the executor polls lwIP
//! single-threaded), unchanged from the bare-metal profile.

#![no_std]

#[cfg(test)]
use wz_test_panics as _;

use core::alloc::{GlobalAlloc, Layout};
use core::ffi::c_void;
use core::mem::size_of;

use freertos_sys::{pvPortMalloc, vPortFree, vTaskSetTimeOutState, TimeOut_t};
use wz_runtime_coop::{ClockSource, CoopRuntime};

/// Monotonic [`ClockSource`] reading the FreeRTOS kernel tick counter.
///
/// Const-generic over `TICK_HZ` = the kernel's `configTICK_RATE_HZ`, which an image names by
/// `freertos_sys::tick_rate_hz!`; any other rate does not build. Mirrors the
/// bare-metal `wz_mcu_clock::SystickClock<CYCLES_PER_US>` const-generic shape:
/// the timebase parameter is a per-deploy compile-time constant, not a runtime
/// field. Zero-sized + `Copy` (the tick counter is global kernel state).
#[derive(Clone, Copy, Default)]
pub struct FreertosClock<const TICK_HZ: u32>;

impl<const TICK_HZ: u32> ClockSource for FreertosClock<TICK_HZ> {
    fn now_us(&self) -> u64 {
        const {
            assert!(
                may_be_the_kernels(TICK_HZ),
                "FreertosClock: TICK_HZ is not the kernel's configTICK_RATE_HZ; \
                 take it from freertos_sys::tick_rate_hz!()"
            )
        };
        // The tick count alone returns to 0 every 2^32 ticks, 49.7 days at 1 kHz, and every
        // deadline set before that would never come. The kernel counts those returns itself, so
        // no state is kept here and a clock left unread for longer than one still reads right.
        let mut now = TimeOut_t::default();
        // SAFETY: `now` is a live local the kernel fills in a critical section of its own; the
        // executor's one task calls this, never an interrupt.
        unsafe { vTaskSetTimeOutState(&mut now) };
        // The kernel counts overflows in a signed word; its bits are the count.
        let ticks = (u64::from(now.xOverflowCount as u32) << 32) | u64::from(now.xTimeOnEntering);
        ticks_to_us::<TICK_HZ>(ticks)
    }
}

/// Whether a kernel may tick at `hz`: the one this build knows does, and any may where it knows
/// none, a build that links no image.
const fn may_be_the_kernels(hz: u32) -> bool {
    match freertos_sys::TICK_RATE_HZ {
        Some(rate) => rate == hz,
        None => true,
    }
}

/// `ticks` at `TICK_HZ` in microseconds, exact but for the last one's fraction. A rate that
/// divides a million (100, 1000) is one multiplication by a constant; any other takes the whole
/// seconds apart from the rest, so no product passes 64 bits before the time itself does.
#[inline(always)]
const fn ticks_to_us<const TICK_HZ: u32>(ticks: u64) -> u64 {
    let hz = TICK_HZ as u64;
    if 1_000_000 % hz == 0 {
        ticks * (1_000_000 / hz)
    } else {
        ticks / hz * 1_000_000 + ticks % hz * 1_000_000 / hz
    }
}

/// The FreeRTOS profile's runtime: the wz-runtime-coop cooperative executor
/// (the SSOT) parameterised by [`FreertosClock`]. Construct with
/// `CoopRuntime::try_new(FreertosClock::<TICK_HZ>)`. NOT a reimplementation — the
/// task pool / waker / timer queue are wz-runtime-coop's, only the clock seam
/// is FreeRTOS-specific.
pub type FreertosRuntime<const TICK_HZ: u32> = CoopRuntime<FreertosClock<TICK_HZ>>;

extern "C" {
    /// The FreeRTOS application's random-number hook, supplied by the BOARD:
    /// `BaseType_t xApplicationGetRandomNumber(uint32_t *pulNumber)`, returning
    /// `pdTRUE` with `*pulNumber` filled, or `pdFALSE` when no number is
    /// available. FreeRTOS+TCP requires every application to define it, and
    /// zenoh-pico's FreeRTOS port calls it for every random draw, so a board
    /// that runs either already has it.
    fn xApplicationGetRandomNumber(pul_number: *mut u32) -> freertos_sys::BaseType_t;
}

/// `pdTRUE` — the hook's success value.
const PD_TRUE: freertos_sys::BaseType_t = 1;

/// R2913 — the session core's [`EntropySource`](wz_session_core::entropy::EntropySource)
/// on this profile: every byte comes from the board's
/// `xApplicationGetRandomNumber`, drawn 32 bits at a time, as zenoh-pico's
/// FreeRTOS port draws (`z_random_u32` then `z_random_fill`).
///
/// It makes no promise of its own about the bytes: they are exactly as
/// unpredictable as the board's hook, which is the plugin-tier contract §2.5
/// ratified -- the profile names the seam, the board owns the source. A hook
/// that reports failure fails the whole fill, so the session's fail-closed
/// slot stays empty rather than holding a partly-drawn value.
#[derive(Clone, Copy, Default)]
pub struct FreertosEntropy;

impl wz_session_core::entropy::EntropySource for FreertosEntropy {
    fn try_fill_bytes(
        &mut self,
        buf: &mut [u8],
    ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
        for chunk in buf.chunks_mut(4) {
            let mut word = 0u32;
            // SAFETY: the hook writes one u32 through a pointer to a live
            // local; the board's implementation is the application's own.
            if unsafe { xApplicationGetRandomNumber(&mut word) } != PD_TRUE {
                return Err(wz_session_core::entropy::EntropyUnavailable);
            }
            chunk.copy_from_slice(&word.to_le_bytes()[..chunk.len()]);
        }
        Ok(())
    }
}

/// The board's hook promises nothing about being called from two threads at once, so a session's
/// handles that draw beside each other hold it under a lock of its own.
impl wz_session_core::entropy::EntropyHolding for FreertosEntropy {}

extern "C" {
    /// R2914 — the board's wall clock: fill `*secs` / `*nanos` with the time
    /// since the Unix epoch (UTC, `nanos` below 1e9) and return `pdTRUE`, or
    /// return `pdFALSE` when the board does not know the date (no RTC, SNTP not
    /// yet synced). zenoh-pico's FreeRTOS port reads the same instant through
    /// `gettimeofday`; this hook names fixed-width types instead, because
    /// `struct timeval`'s `time_t` differs across newlib builds and the Rust
    /// side has to agree with it byte for byte.
    fn wzApplicationGetTimeSinceEpoch(secs: *mut u64, nanos: *mut u32) -> freertos_sys::BaseType_t;
}

/// R2914 — the session core's [`EpochSource`](wz_session_core::epoch::EpochSource)
/// on this profile: the board's `wzApplicationGetTimeSinceEpoch`, read once per
/// call. A board answer of `nanos >= 1e9` is refused rather than normalised,
/// since it means the hook and this seam disagree about the unit.
#[derive(Clone, Copy, Default)]
pub struct FreertosEpoch;

impl wz_session_core::epoch::EpochSource for FreertosEpoch {
    fn try_since_epoch(
        &self,
    ) -> Result<wz_session_core::epoch::SinceEpoch, wz_session_core::epoch::EpochUnavailable> {
        let mut secs = 0u64;
        let mut nanos = 0u32;
        // SAFETY: the hook writes one u64 and one u32 through pointers to live
        // locals; the board's implementation is the application's own.
        let rc = unsafe { wzApplicationGetTimeSinceEpoch(&mut secs, &mut nanos) };
        if rc != PD_TRUE || nanos >= 1_000_000_000 {
            return Err(wz_session_core::epoch::EpochUnavailable);
        }
        Ok(wz_session_core::epoch::SinceEpoch { secs, nanos })
    }
}

/// `portBYTE_ALIGNMENT` on the ARMv7-M (ARM_CM3) port — heap_4 returns blocks
/// aligned to this.
const HEAP_ALIGN: usize = 8;

/// A [`GlobalAlloc`] bridging Rust's allocator to the FreeRTOS heap_4 allocator
/// (`pvPortMalloc`/`vPortFree`, sized by `configTOTAL_HEAP_SIZE`).
///
/// The deploy binary declares it:
/// `#[global_allocator] static ALLOC: FreertosAllocator = FreertosAllocator;`.
/// It lives in this profile crate (not the deploy) because — unlike the
/// bare-metal profile, where the heap is the deploy's free choice
/// (`embedded_alloc`) — the FreeRTOS heap IS the kernel's, so every FreeRTOS
/// deploy must route Rust allocations through it. One audited bridge, shared.
pub struct FreertosAllocator;

unsafe impl GlobalAlloc for FreertosAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() <= HEAP_ALIGN {
            // heap_4 guarantees HEAP_ALIGN-aligned blocks — direct.
            // SAFETY: pvPortMalloc(size) returns a heap_4 block or null on OOM.
            unsafe { pvPortMalloc(layout.size()) as *mut u8 }
        } else {
            // Over-aligned request (rare on this profile): over-allocate, align
            // up, and stash the heap_4 base pointer in the usize slot just below
            // the returned address so `dealloc` can recover it.
            let align = layout.align();
            let total = layout.size() + align + size_of::<usize>();
            // SAFETY: as above; null is handled below.
            let base = unsafe { pvPortMalloc(total) } as usize;
            if base == 0 {
                return core::ptr::null_mut();
            }
            let aligned = (base + size_of::<usize>() + align - 1) & !(align - 1);
            // SAFETY: `aligned - size_of::<usize>() >= base`, inside the block.
            unsafe { *((aligned - size_of::<usize>()) as *mut usize) = base };
            aligned as *mut u8
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if layout.align() <= HEAP_ALIGN {
            // SAFETY: `ptr` came from `pvPortMalloc` in the matching `alloc`.
            unsafe { vPortFree(ptr as *mut c_void) };
        } else {
            // Recover the stashed heap_4 base pointer written by `alloc`.
            // SAFETY: the over-aligned `alloc` branch wrote the base just below.
            let base = unsafe { *((ptr as usize - size_of::<usize>()) as *mut usize) };
            unsafe { vPortFree(base as *mut c_void) };
        }
    }
}

/// R2914 — host witnesses for the profile's seams. On the host `freertos-sys`
/// builds no kernel, so each symbol a seam calls is DEFINED here, answering from
/// a static the test sets: the kernel's tick count for [`FreertosClock`], and the two
/// board hooks for [`FreertosEntropy`] and [`FreertosEpoch`]. What is under test
/// is the seam's own arithmetic and failure handling, which is the same code the
/// QEMU image runs against the real kernel and board.
#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use core::cell::Cell;
    use core::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};
    use wz_runtime_coop::link_cells::{CellOwner, CellRc};
    use wz_runtime_coop::session_drive::DynSink;
    use wz_runtime_coop::session_runtime::SessionEntropy;
    use wz_runtime_coop::sync::Shared;
    use wz_runtime_coop::CoopTime;
    use wz_session_core::drive::{
        check_keepalive_deadline, check_lease_deadline, keepalive_wake_deadline,
        lease_wake_deadline, new_session_engine, step_session,
    };
    use wz_session_core::driver_loop::Unread;
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
    use wz_session_core::epoch::{EpochSource, EpochUnavailable, SinceEpoch};
    use wz_session_core::lease::{KeepAliveCheckOutcome, LeaseCheckOutcome};
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::link::{BoxedLinkDriver, CloseWait, LinkSendOutcome};
    use wz_session_core::policy::{SessionPolicy, SnResolution};
    use wz_session_core::reliability::Reliability;
    use wz_session_core::session_fsm_unicast::{
        SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
    };
    use wz_session_core::session_init_params::{
        cookie_bytes, KeepAliveConf, LinkRxConf, SessionInitParams, TxQueueConf,
    };
    use wz_session_core::signing_key::SigningKey;

    std::thread_local! {
        /// The ticks the kernel counted since it started, of which it keeps the low 32 bits in
        /// its tick count and the rest in its overflow count. One kernel a test's thread.
        static KERNEL_TICKS: Cell<u64> = const { Cell::new(0) };
    }
    /// The tick the kernel's count returns to 0 at.
    const WRAP: u64 = 1 << 32;
    static NEXT_RANDOM: AtomicU32 = AtomicU32::new(0);
    static RANDOM_RC: AtomicI32 = AtomicI32::new(1);
    static EPOCH_SECS: AtomicU64 = AtomicU64::new(0);
    static EPOCH_NANOS: AtomicU32 = AtomicU32::new(0);
    static EPOCH_RC: AtomicI32 = AtomicI32::new(1);

    #[no_mangle]
    extern "C" fn vTaskSetTimeOutState(px_time_out: *mut freertos_sys::TimeOut_t) {
        let ticks = KERNEL_TICKS.get();
        // SAFETY: the clock passes a pointer to a live local.
        unsafe {
            *px_time_out = freertos_sys::TimeOut_t {
                xOverflowCount: (ticks >> 32) as freertos_sys::BaseType_t,
                xTimeOnEntering: ticks as freertos_sys::TickType_t,
            }
        }
    }

    #[no_mangle]
    extern "C" fn xApplicationGetRandomNumber(pul_number: *mut u32) -> freertos_sys::BaseType_t {
        // SAFETY: `FreertosEntropy` passes a pointer to a live u32.
        unsafe { *pul_number = NEXT_RANDOM.fetch_add(1, Ordering::SeqCst) };
        RANDOM_RC.load(Ordering::SeqCst)
    }

    #[no_mangle]
    extern "C" fn wzApplicationGetTimeSinceEpoch(
        secs: *mut u64,
        nanos: *mut u32,
    ) -> freertos_sys::BaseType_t {
        // SAFETY: `FreertosEpoch` passes pointers to live locals.
        unsafe {
            *secs = EPOCH_SECS.load(Ordering::SeqCst);
            *nanos = EPOCH_NANOS.load(Ordering::SeqCst);
        }
        EPOCH_RC.load(Ordering::SeqCst)
    }

    #[test]
    fn the_clock_converts_kernel_ticks_to_microseconds_at_the_tick_rate() {
        KERNEL_TICKS.set(1234);
        assert_eq!(FreertosClock::<1000>.now_us(), 1_234_000);
        assert_eq!(FreertosClock::<100>.now_us(), 12_340_000);
        // A rate a million does not divide by: the whole seconds are exact, the rest truncated.
        KERNEL_TICKS.set(3 * 1024 + 1);
        assert_eq!(FreertosClock::<1024>.now_us(), 3_000_976);
    }

    /// The kernel's tick count returns to 0 every 2^32 ticks, 49.7 days at 1 kHz, and the clock
    /// goes on across each return by one tick's time. Turned red by a clock that reads the tick
    /// count alone.
    #[test]
    fn the_clock_goes_on_where_the_kernels_tick_count_returns_to_zero() {
        fn at(ticks: u64) -> (u64, u64) {
            KERNEL_TICKS.set(ticks);
            (
                FreertosClock::<1000>.now_us(),
                FreertosClock::<1024>.now_us(),
            )
        }
        for overflows in 1..=3 {
            let wrap = overflows * WRAP;
            let before = at(wrap - 1);
            let after = at(wrap);
            assert_eq!(
                after.0 - before.0,
                1_000,
                "one tick of 1 kHz across overflow {overflows}"
            );
            assert_eq!(after.0, wrap * 1_000);
            assert_eq!(
                after.1 - before.1,
                977,
                "one tick of 1024 Hz, 976.56 us, across overflow {overflows}"
            );
        }
    }

    /// The time of a whole number of seconds is exact at every rate, however many ticks it took and
    /// across the overflow: each reading is worked out of the whole count, so no tick's rounding is
    /// added to the next one's. Turned red by a tick's length rounded and multiplied, which at
    /// 1024 Hz is out by 49 s a day.
    #[test]
    fn no_error_gathers_over_the_ticks_of_a_rate_a_million_is_not_divided_by() {
        fn whole_seconds<const HZ: u32>() {
            let wrap_s = WRAP / u64::from(HZ);
            for seconds in [1, 60, 86_400, wrap_s - 1, wrap_s, wrap_s + 1, 3 * wrap_s] {
                let ticks = seconds * u64::from(HZ);
                KERNEL_TICKS.set(ticks);
                let whole = FreertosClock::<HZ>.now_us();
                assert_eq!(whole, seconds * 1_000_000, "{seconds} s at {HZ} Hz");
                KERNEL_TICKS.set(ticks - 1);
                assert_eq!(
                    whole - FreertosClock::<HZ>.now_us(),
                    1_000_000_u64.div_ceil(u64::from(HZ)),
                    "the tick before {seconds} s at {HZ} Hz"
                );
            }
        }
        whole_seconds::<100>();
        whole_seconds::<300>();
        whole_seconds::<1000>();
        whole_seconds::<1024>();
    }

    /// A link that takes whatever is sent.
    struct Null;
    impl BoxedLinkDriver for Null {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: CloseWait) {}
    }

    /// The source of a dialling session, which draws nothing a test reads.
    struct Fixed;
    impl EntropySource for Fixed {
        fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            buf.fill(0x5A);
            Ok(())
        }
    }

    fn params() -> SessionInitParams {
        SessionInitParams {
            whatami: wz_session_core::WhatAmI::Peer,
            zid: [0x0A, 0x0B, 0x0C, 0x0D].into(),
            seq_num_res: SnResolution::Bits32,
            req_id_res: 2,
            batch_size: 1024,
            lease_ms: 10_000,
            keep_alive: KeepAliveConf::PICO,
            initial_sn: 0,
            cookie: cookie_bytes([0u8; 16]),
            tx_queue: TxQueueConf::of_snapshot(&SessionPolicy::defaults(), &SessionLimits::BUILD),
            link_rx: LinkRxConf::default(),
            policy: SessionPolicy::defaults(),
            limits: SessionLimits::BUILD,
            cookie_signing_key: SigningKey::new(std::vec![7u8; 32])
                .expect(">=32-byte key")
                .into(),
            region: None,
        }
    }

    /// A session established just before the kernel's tick count returns to 0 owes its keepalive
    /// and ends at its lease on the far side of it, each at its deadline and not a millisecond
    /// before. Turned red by a clock that goes back at the overflow, whose time never reaches a
    /// deadline set before it: the node falls silent and never sees its peer gone.
    #[test]
    fn a_sessions_keepalive_and_lease_come_due_across_the_tick_counts_return() {
        keepalive_and_lease_come_due_at::<1000>();
    }

    /// The same at a kernel's other rates, one whose tick is ten milliseconds and one whose tick is
    /// no whole number of microseconds: each deadline comes at the first tick that reaches it.
    /// Turned red by a clock that takes a tick for a millisecond.
    #[test]
    fn a_sessions_keepalive_and_lease_come_due_at_the_kernels_own_rate() {
        keepalive_and_lease_come_due_at::<100>();
        keepalive_and_lease_come_due_at::<1024>();
    }

    /// A session of a kernel at `HZ`, opened a second before its tick count returns to 0.
    fn keepalive_and_lease_come_due_at<const HZ: u32>() {
        /// The session's time at the overflow, in milliseconds.
        const BEFORE_WRAP: u64 = 1_000;
        let hz = u64::from(HZ);
        let at_tick = |ticks: u64| KERNEL_TICKS.set(WRAP - hz + ticks);
        // The first tick at which `session_ms` have passed.
        let tick_of = |session_ms: u64| (session_ms * hz).div_ceil(1_000);
        at_tick(0);
        let runtime = FreertosRuntime::<HZ>::try_new(FreertosClock).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let time = clock.clone();
        let now_ms = || time.ms_at(FreertosClock::<HZ>.now_us());
        let link = CellRc::try_boxed(Null).expect("the heap has room");
        let Ok(owner) = CellOwner::of_only(link) else {
            panic!("a cell made just now has one handle");
        };
        let (actions, _hold, _key) = wz_runtime_coop::owned_session::held_actions::<
            FreertosClock<HZ>,
            dyn BoxedLinkDriver,
            Shared,
        >(Null::owner_into_dyn_sink(owner), params(), clock)
        .expect("the heap has room");
        let entropy = SessionEntropy::try_new(Fixed).expect("the heap has room");
        let mut engine = new_session_engine::<
            CoopRuntime<FreertosClock<HZ>, dyn BoxedLinkDriver, Shared>,
            CoopTime<FreertosClock<HZ>>,
        >(&actions, entropy);
        engine.initialize().unwrap_or_else(|never| match never {});
        for event in [
            E::OutboundStart,
            E::LinkOpened,
            E::InitAckReceived,
            E::OpenAckReceived,
        ] {
            step_session(&mut engine, event, &mut Unread);
        }
        assert!(engine.get_current_state() == S::Established);
        // The worker's first tick ends at the establishment, before the overflow.
        let first = keepalive_wake_deadline(&actions).expect("the keepalive runs");
        assert_eq!(first, 0, "CONTROL: before the overflow");
        assert_ne!(
            check_keepalive_deadline(&actions, now_ms()),
            KeepAliveCheckOutcome::Inactive,
            "CONTROL: the transport is open"
        );

        let due = keepalive_wake_deadline(&actions).expect("the keepalive runs");
        assert!(
            due > BEFORE_WRAP,
            "CONTROL: the tick ends past the overflow, at {due}"
        );
        at_tick(tick_of(due) - 1);
        assert_eq!(
            check_keepalive_deadline(&actions, now_ms()),
            KeepAliveCheckOutcome::WithinInterval
        );
        at_tick(tick_of(due));
        assert_eq!(
            check_keepalive_deadline(&actions, now_ms()),
            KeepAliveCheckOutcome::Emitted,
            "a silent line speaks at the end of its tick"
        );

        let lost = lease_wake_deadline(&actions).expect("the lease monitor runs");
        assert!(
            lost > BEFORE_WRAP,
            "CONTROL: the lease ends past the overflow"
        );
        at_tick(tick_of(lost) - 1);
        assert_eq!(
            check_lease_deadline(&actions, &mut engine, now_ms()),
            LeaseCheckOutcome::WithinLease
        );
        at_tick(tick_of(lost));
        assert_eq!(
            check_lease_deadline(&actions, &mut engine, now_ms()),
            LeaseCheckOutcome::Expired,
            "a peer silent for its lease is gone"
        );
        assert!(engine.get_current_state() != S::Established);
    }

    /// The entropy seam draws 32 bits per hook call, little-endian, and a short
    /// last chunk takes the low bytes; a hook that reports failure fails the
    /// whole fill. One test, because the hook's statics are shared.
    #[test]
    fn entropy_fills_from_the_board_hook_and_fails_closed() {
        RANDOM_RC.store(1, Ordering::SeqCst);
        NEXT_RANDOM.store(0x0403_0201, Ordering::SeqCst);
        let mut buf = [0u8; 6];
        FreertosEntropy
            .try_fill_bytes(&mut buf)
            .expect("the hook answers pdTRUE");
        assert_eq!(buf, [0x01, 0x02, 0x03, 0x04, 0x02, 0x02]);

        RANDOM_RC.store(0, Ordering::SeqCst);
        assert_eq!(
            FreertosEntropy.try_fill_bytes(&mut buf),
            Err(EntropyUnavailable),
            "pdFALSE from the board fails the fill"
        );
        RANDOM_RC.store(1, Ordering::SeqCst);
    }

    /// The epoch seam returns the board's instant, refuses a failed read and a
    /// nanosecond count outside a second, and feeds the NTP64 a timestamp
    /// carries. One test, because the hook's statics are shared.
    #[test]
    fn epoch_reads_the_board_clock_and_refuses_what_it_cannot_trust() {
        EPOCH_RC.store(1, Ordering::SeqCst);
        EPOCH_SECS.store(1_700_000_000, Ordering::SeqCst);
        EPOCH_NANOS.store(250_000_000, Ordering::SeqCst);
        assert_eq!(
            FreertosEpoch.try_since_epoch(),
            Ok(SinceEpoch {
                secs: 1_700_000_000,
                nanos: 250_000_000
            })
        );
        assert_eq!(
            FreertosEpoch.try_now_ntp64().map(|t| t.to_millis()),
            Ok(1_700_000_000_250)
        );

        EPOCH_NANOS.store(1_000_000_000, Ordering::SeqCst);
        assert_eq!(
            FreertosEpoch.try_since_epoch(),
            Err(EpochUnavailable),
            "a nanosecond count of a whole second is refused"
        );

        EPOCH_NANOS.store(0, Ordering::SeqCst);
        EPOCH_RC.store(0, Ordering::SeqCst);
        assert_eq!(
            FreertosEpoch.try_since_epoch(),
            Err(EpochUnavailable),
            "a board that does not know the date says so"
        );
        EPOCH_RC.store(1, Ordering::SeqCst);
    }
}

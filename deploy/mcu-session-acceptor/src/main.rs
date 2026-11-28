// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Stage 5 — Layer Q.4 QEMU acceptor session e2e.
//!
//! Boots [`wz_mcu_session_acceptor::run_acceptor_e2e`] on a Cortex-M3/M4/M7
//! (and, on the slim buffer-pool profile, Cortex-M0 / microbit)
//! under QEMU with a real lwIP cross-build: the acceptor half of the zenoh
//! unicast handshake (InitSyn -> InitAck -> OpenSyn with the real
//! round-tripped cookie -> OpenAck -> Established) followed by an
//! application Frame dispatch, over a live lwIP loopback, driven by the
//! Stage 4b `wz_session_lwip::run_session` sync loop.
//!
//! The e2e LOGIC lives in the `wz-mcu-session-acceptor` lib, shared verbatim
//! with the host integration test (Layer C1n). This bin is only the SysTick
//! clock + heap + the PASS/FAIL verdict: it semihosts `Stage5 PASS` /
//! `Stage5 FAIL <report>` and calls `debug::exit`, whose SYS_EXIT code the
//! Layer Q.4 lane in scripts/run-ci.sh asserts on.
//!
//! ## SysTick IRQ-driven clock (shared SSOT: `wz_mcu_clock::SystickClock`)
//!
//! QEMU's Cortex-M emulation stubs the DWT cycle counter to 0, so monotonic
//! time comes from SysTick: `TICKINT` fires the `SysTick` exception every 1 ms
//! (RELOAD = CYCLES_PER_US * 1000 - 1: 24999 at the mps2 25 MHz, 15999 at the
//! microbit 16 MHz), the handler advances a reload counter, and `now_us` snaps
//! it either side of the CVR read (the ISR-vs-thread stable-snapshot
//! pattern) then applies a monotonic floor. The clock algorithm lives once in
//! `wz-mcu-clock` (R311y21); this bin only wires the `static`, the
//! `#[exception]` handler, the `sys_now()` symbol, and the `ClockSource` impl.
//! SysTick is ARMv6-M base spec onward, so the same impl boots on every
//! M-class machine the Layer Q.4 lane targets: the mps2 family (M3 / M4 / M7)
//! and — on the slim buffer-pool profile (buffer-pool-session-rx-slim) — the
//! microbit (Cortex-M0), whose ~3.15 KB slim peak heap fits nrf51's 16 KB SRAM.

#![no_std]
#![no_main]

// S9c -- the `fixed-memory` profile has no allocator and does not link `alloc`: a use
// of the heap that crept into this bin would not compile.
#[cfg(feature = "heap")]
extern crate alloc;

#[cfg(feature = "heap")]
use core::mem::MaybeUninit;

use cortex_m_rt::{entry, exception};
use cortex_m_semihosting::{debug, hprintln};
#[cfg(feature = "heap")]
use embedded_alloc::LlffHeap as Heap;
use panic_semihosting as _;
use wz_mcu_clock::SystickClock;

#[cfg(not(feature = "fixed-memory"))]
use wz_mcu_session_acceptor::run_acceptor_e2e_with_progress;
#[cfg(feature = "fixed-memory")]
use wz_mcu_session_acceptor::{acceptor_task_cell_bytes, run_acceptor_e2e_fixed, AcceptorStatics};
use wz_mcu_session_acceptor::{AcceptorE2eOutcome, ClockSource, DataMode, FixtureEntropy};

// Heap sizing fork per target SRAM budget. The mps2 family (M3/M4/M7) has
// 4 MB SRAM, so a generous 256 KB heap holds the alloc-backed session stack
// (SessionLinkActions handle + the engine + the codec byte buffers) with
// room to spare. The microbit (Cortex-M0, nrf51822) has 16 KB SRAM total;
// the thumbv6m build is the slim profile (buffer-pool-session-rx-slim), whose
// measured peak heap is ~3.15 KB (vs ~32 KB on the default pool), so a 4 KB
// heap held it while leaving lwIP's static MEM_SIZE + stack + .bss inside the
// remaining ~12 KB. Since the lwIP driver reserves its link's send slot (256
// bytes on the slim profile) in the driver rather than lending a pbuf per frame,
// the heap is 5 KB; memory-microbit.x gives it the KB from the stack's region.
#[cfg(all(feature = "heap", target_has_atomic = "32"))]
const HEAP_SIZE: usize = 1024 * 256;
#[cfg(all(feature = "heap", not(target_has_atomic = "32")))]
const HEAP_SIZE: usize = 1024 * 5;

#[cfg(feature = "heap")]
#[global_allocator]
static HEAP: Heap = Heap::empty();

/// The e2e's statics on the fixed-memory profile: the runtime, the session table, the
/// pump table, the listener and the two socket pools, in `.bss`, sized by the types.
#[cfg(feature = "fixed-memory")]
static E2E: AcceptorStatics<
    SystickClockRef,
    FixtureEntropy,
    { acceptor_task_cell_bytes::<SystickClockRef>() },
> = AcceptorStatics::new();

/// CPU clock per target (MHz) — QEMU clocks the mps2 family at 25 MHz and the
/// `microbit` (nrf51) at 16 MHz. SysTick counts processor cycles when
/// `CSR.CLKSOURCE = 1`; dividing by this yields microseconds. Fed to
/// `SystickClock<CYCLES_PER_US>` as the const-generic frequency.
#[cfg(target_has_atomic = "32")]
const CYCLES_PER_US: u64 = 25;
#[cfg(not(target_has_atomic = "32"))]
const CYCLES_PER_US: u64 = 16;

/// The single SysTick clock instance, shared by the `SysTick` exception
/// handler (via `on_tick`), the lwIP `sys_now()` symbol, and the `ClockSource`
/// handle (via `now_us`) so reload accounting stays consistent across all
/// three. The wrap-tear-safe read + monotonic floor + u64 reload counter live
/// once in `wz_mcu_clock::SystickClock` (R311y21 SSOT).
static GLOBAL_CLOCK: SystickClock<{ CYCLES_PER_US }> = SystickClock::new();

/// `SysTick` exception — fires every 1 ms once `GLOBAL_CLOCK.init()` enables
/// `TICKINT`; advances the reload counter and nothing else (short ISR).
#[exception]
fn SysTick() {
    GLOBAL_CLOCK.on_tick();
}

/// Zero-sized [`ClockSource`] forwarding every `now_us` to [`GLOBAL_CLOCK`].
#[derive(Clone, Copy, Default)]
struct SystickClockRef;

impl ClockSource for SystickClockRef {
    fn now_us(&self) -> u64 {
        GLOBAL_CLOCK.now_us()
    }
}

/// lwIP NO_SYS=1 deploy-provided clock — lwIP's `timeouts.c` calls
/// `sys_now()` (ms since boot) to expire its timer wheel; the deploy owns
/// this symbol on cross targets (`target_os = "none"`). Reads the same
/// [`GLOBAL_CLOCK`] the `ClockSource` impl does.
#[unsafe(no_mangle)]
pub extern "C" fn sys_now() -> u32 {
    (GLOBAL_CLOCK.now_us() / 1000) as u32
}

/// Post-handshake data plane the boot exercises. The default build proves
/// the whole-`T_MID_FRAME` dispatch (Stage 5); `--features reassembly`
/// switches it to a `T_MID_FRAGMENT` chain the acceptor reassembles +
/// dispatches (Tier B on-target proof). Compile-time selection because lwIP
/// NO_SYS is process-global single-init, so one QEMU boot runs one scenario.
#[cfg(not(feature = "reassembly"))]
const DATA_MODE: DataMode = DataMode::WholeFrame;
#[cfg(feature = "reassembly")]
const DATA_MODE: DataMode = DataMode::FragmentChain;

#[entry]
fn main() -> ! {
    // R2776 — paint the stack region FIRST, so the verdict below measures
    // everything the e2e does (open-debt item 805). On the microbit the region
    // is the one memory-microbit.x declares; on mps2 it is cortex-m-rt's
    // default, the RAM above .bss.
    let stack = wz_mcu_stack::linker_region();
    // SAFETY: first statement of `main`; nothing below the guard under the
    // current stack pointer is in use yet.
    unsafe { stack.paint(cortex_m::register::msp::read() as usize) };

    #[cfg(feature = "heap")]
    init_heap();
    GLOBAL_CLOCK.init();
    hprintln!("Stage5: MCU acceptor session e2e starting");

    // No-op fragment hook: the on-target clock is the real SysTick (never
    // artificially advanced); the advancing-clock seam is host-test-only.
    // R2913 — this bare-metal board (QEMU mps2 / microbit) has no TRNG wired
    // into the image, so it says so by passing the named fixture; a board with
    // one passes its own `EntropySource` here.
    //
    // R3189 (open-debt item 815) — each stage is printed as the e2e ENTERS it,
    // so a boot that stops making progress leaves the stage it stalled in as
    // its last console line, instead of only the `starting` line above.
    #[cfg(not(feature = "fixed-memory"))]
    let report = run_acceptor_e2e_with_progress(
        SystickClockRef,
        FixtureEntropy,
        DATA_MODE,
        || {},
        |stage| {
            hprintln!("Stage5: stage {}", stage.name());
        },
    );
    // S9c -- the same scenario over the statics above: the session is opened by the
    // listener's admission and run as a task of the static runtime.
    #[cfg(feature = "fixed-memory")]
    let report = run_acceptor_e2e_fixed(
        &E2E,
        SystickClockRef,
        FixtureEntropy,
        DATA_MODE,
        || {},
        |stage| {
            hprintln!("Stage5: stage {}", stage.name());
        },
    );
    // Read before anything else runs, so printing the verdict is not part of
    // what it measures.
    let verdict = stack.verdict();
    hprintln!("stack: peak {} of {} bytes", verdict.peak, verdict.budget);
    match report.outcome {
        AcceptorE2eOutcome::EstablishedAndDispatched if !verdict.fits() => {
            hprintln!(
                "Stage5 FAIL: stack peak {} leaves less than {} of its {}-byte budget",
                verdict.peak,
                wz_mcu_stack::MARGIN_BYTES,
                verdict.budget,
            );
            debug::exit(debug::EXIT_FAILURE);
        }
        AcceptorE2eOutcome::EstablishedAndDispatched => {
            hprintln!(
                "Stage5 PASS: Established + Frame dispatched (advanced_fsm={} cookie_len={})",
                report.advanced_fsm,
                report.peer_cookie_len,
            );
            debug::exit(debug::EXIT_SUCCESS);
        }
        other => {
            // Surface the full per-stage report so a stalled handshake is
            // locatable on target without a debugger.
            hprintln!(
                "Stage5 FAIL: {:?} (advanced_fsm={} side_effect={} parse_error={} \
                 frame_payload={} initack_seen={} cookie_len={} opensyn_sent={} \
                 openack_seen={} frame_sent={} peer_rx={} init_ack_fired={} open_ack_fired={})",
                other,
                report.advanced_fsm,
                report.side_effect,
                report.parse_error,
                report.frame_payload,
                report.peer_initack_seen,
                report.peer_cookie_len,
                report.peer_opensyn_sent,
                report.peer_openack_seen,
                report.peer_frame_sent,
                report.peer_rx_count,
                report.init_ack_action_fired,
                report.open_ack_action_fired,
            );
            debug::exit(debug::EXIT_FAILURE);
        }
    }

    // `debug::exit` terminates QEMU, so this is unreachable; the diverging
    // loop only satisfies the `-> !` entry signature.
    loop {}
}

/// Initialise the heap allocator backing `alloc::*` from a static BSS region.
#[cfg(feature = "heap")]
fn init_heap() {
    static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];
    // SAFETY: `HEAP_MEM` is a `static mut` accessed only here, before any
    // other code runs (entry point's first action); no aliasing borrow exists.
    unsafe {
        let ptr = core::ptr::addr_of_mut!(HEAP_MEM) as usize;
        HEAP.init(ptr, HEAP_SIZE);
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! wz-runtime-core — Phase W entry, R251.
//!
//! Trait-only crate that declares the §5.P runtime-services-tier
//! contract: [`Runtime`] (async-task + JoinHandle), [`TimeSource`]
//! (monotonic clock + async sleep), [`Allocator`] (no_std-friendly heap
//! provider). The crate has zero behaviour — every item is a trait + a
//! supporting error type. Concrete impls (TokioRuntime for AP, future
//! CoopRuntime / EmbassyRuntime for MCU) live in their respective
//! runtime crates and are wired in subsequent rounds (R252+ migration
//! plan, see the R230 §5.P "Site retire migration path" entry).
//!
//! ## Why a separate crate
//!
//! - **Dual-target compile**: AP build pulls in tokio + std; MCU build
//!   stays `no_std` + uses lwIP / embassy. wz upper layers
//!   (`Session`, `SubscriberRegistry`, etc.) generic over `R: Runtime`
//!   keep one source tree.
//! - **R63 anti-stub discipline**: keeping the trait skeleton in its
//!   own crate prevents the "Phase W deferred NOP impl" doc-around-a-
//!   hack pattern that R63 retired. No impl lives here — only the
//!   contract — so there is no temptation to ship a `todo!()`-shaped
//!   placeholder that would silently pass compile.
//! - **Layer separation from §5.I intrinsics**: the §5.P spec is
//!   explicit that the OS-runtime tier and the CPU-intrinsics tier
//!   (§5.I `intrinsics-runtime--symbol-surface`) must stay distinct in
//!   code. Putting Runtime in this crate and HAL intrinsics in a
//!   different crate enforces the boundary structurally.
//!
//! ## What is NOT here (Phase W carry)
//!
//! - **Mutex / RwLock** *(R311ar lands)*: §5.P R311w decision lock
//!   selected option (a) per-runtime type alias over (b) `MutexFamily`
//!   GAT and (c) AP/MCU source-tree fork. The [`Runtime`] trait now
//!   exposes `type Mutex<T>` + `type RwLock<T>` GAT associated types
//!   with `Send + Sync + 'static where T: Send + 'static` bounds.
//!   wz-runtime-tokio binds both through its `sync` module
//!   (`std::sync::Mutex<T>` / `std::sync::RwLock<T>`); future
//!   wz-runtime-coop / wz-runtime-embassy crates will bind their own
//!   per-profile aliases (`embassy_sync::Mutex<RawMutex, T>` /
//!   `critical_section::Mutex<T>` per ISR-interleave shape) when they
//!   land. The trait shape lands *before* MCU callers arrive so the
//!   R311au+ lwIP runtime can mechanically add its impl rather than
//!   re-litigate the trait surface.
//! - **TokioRuntime impl**: lives in `wz-runtime-tokio` from R252+.
//! - **CoopRuntime / EmbassyRuntime impl**: lives in `wz-runtime-coop`
//!   (re-introduced when Phase W gets to lwIP integration work, see
//!   `Cargo.toml` historical comment on the R63 removal).
//! - **wz upper-layer reparameterisation**: 111 std/tokio call sites
//!   (R230 §5.P inventory baseline) need to migrate to trait-mediated
//!   calls; this is the multi-round R252+ work, with `Session` last
//!   per "leaf crates first, Session struct last" §5.P guidance.
//! - **LinkBackend trait**: link kind (lwIP UDP send/recv/bind) is SCE
//!   B6 emitter territory, not §5.P. SCE generates the
//!   `sce_link_runtime_lwip` C11 header + glue; wz-runtime-core does
//!   not own the link-side trait surface. Crossing the §5.P/§5.B
//!   boundary into this crate would re-litigate the R63 lesson
//!   (concrete impls land alongside real callers, not as premature
//!   trait declarations).
//!
//!   Three link-side SEAMS live here regardless, and the sentence above is
//!   about the first thing and not about them: [`RxSlots`] (R2737, the
//!   receive-slot view over a buffer-pool emit), [`EthernetMac`] (the part
//!   of a NIC driver a network stack needs) and [`SpiTransfer`] (the SPI
//!   master a MAC-PHY chip's driver stands on). Each is a trait with a real
//!   caller and a real implementation on each side of it, placed here because
//!   the crates on its two sides must reach it without reaching each other;
//!   none is the SCE-generated link surface this paragraph keeps out.
//!
//! ## Mechanical MCU cross-compile gate (R311ak / R311am / R311ao)
//!
//! `scripts/run-ci.sh` Layer G is the opt-in (`--layer G` or
//! `WZ_RUN_LAYER_G=1`) lane that proves the no_std/MCU half stays
//! buildable as wz upper layers grow. Catalog = crate × target:
//!
//! Crates:
//! - **G.1 (R311ak)** — this crate (`wz-runtime-core`),
//!   `--no-default-features`. Deps=0 per the R311al `cargo tree`
//!   audit; the gate catches any future dep addition that drags std
//!   transitively into the trait skeleton.
//! - **G.2 (R311am)** — `wz` facade, `--no-default-features`;
//!   exercises the `#![cfg_attr(not(any(test, feature =
//!   "runtime-tokio")), no_std)]` toggle in `wz/src/lib.rs` so a
//!   future feature-gate insertion cannot silently break the MCU
//!   compile path.
//!
//! Targets (R311ao + R311ap portability widening):
//! - `thumbv7em-none-eabihf` (Cortex-M4F/M7, original R311ak)
//! - `thumbv6m-none-eabi` (Cortex-M0+)
//! - `thumbv7m-none-eabi` (Cortex-M3)
//! - `thumbv8m.base-none-eabi` (Cortex-M23, ARMv8-M Baseline)
//! - `thumbv8m.main-none-eabi` (Cortex-M33/M55 soft-float)
//! - `thumbv8m.main-none-eabihf` (Cortex-M33/M55 hard-float)
//! - `riscv32imac-unknown-none-elf` (RISC-V 32-bit IMAC)
//!
//! Each target SKIPs gracefully if the corresponding rustup target is
//! not installed (no auto-install — keeps a developer machine without
//! cross-compile interest free of the lane).
//!
//! Out of scope today: `wz-codecs` MCU build (R40 carry — `no_std +
//! alloc` variant lands with `wz-runtime-coop` per `wz-codecs/src/
//! lib.rs` line 22-25) and `zenoh-pico-sys` MCU build (`arm-none-
//! eabi-gcc` install carry, R311ao+). Layer G promotes to a default
//! lane at the point those carries close.

#![no_std]
#![deny(missing_docs)]

#[cfg(test)]
use wz_test_panics as _;

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod allocator;
pub mod error;
pub mod eth_mac;
pub mod runtime;
pub mod rx_slots;
pub mod spi;
pub mod time;

pub use allocator::Allocator;
pub use error::RuntimeError;
pub use eth_mac::{join_segments, EthernetMac, MacRxPool, RxLoan, TxGather, TxSegment};
pub use runtime::Runtime;
pub use rx_slots::RxSlots;
pub use spi::SpiTransfer;
pub use time::{TimeSource, TimeoutElapsed};

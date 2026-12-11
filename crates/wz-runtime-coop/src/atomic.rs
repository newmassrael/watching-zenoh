// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Atomic + Arc polyfill aliases for the lwIP / MCU profile (R311bb).
//!
//! ## Why this module exists
//!
//! Cortex-M0+ (`thumbv6m-none-eabi`, ARMv6-M architecture) lacks the
//! atomic pointer CAS instruction that backs `alloc::sync::Arc`; the
//! standard library exposes `alloc::sync::Arc` only when
//! `target_has_atomic = "ptr"`. On M0+ the type is *missing from
//! alloc entirely*, not just slow — code that names `alloc::sync::Arc`
//! fails to compile. The same gap applies to several `core::sync::
//! atomic::*` types: `AtomicU64` requires `target_has_atomic = "64"`,
//! and even `AtomicBool` requires `target_has_atomic = "8"` on
//! architectures without single-byte atomics.
//!
//! `portable-atomic` + `portable-atomic-util` close this gap by
//! providing software-emulated atomic primitives backed by
//! `critical_section::with(..)` (the same primitive the rest of the
//! crate uses for `sync::Mutex`). With `features = ["critical-
//! section"]` the polyfill calls into whatever critical-section impl
//! the deploy crate supplies, keeping the polyfill consistent with the
//! rest of the runtime's lock acquisition discipline (no extra
//! disable-IRQ mechanism layered on top).
//!
//! ## Conditional substitution shape
//!
//! Each alias picks the standard-library type when the target has the
//! required atomic operation natively, falling back to the polyfill
//! only where it is missing. The cfg predicates use `target_has_atomic
//! = "<width>"` which evaluates at compile time per-target:
//!
//! | alias       | native cfg                       | polyfill                     |
//! |-------------|----------------------------------|------------------------------|
//! | `Arc<T>`    | `target_has_atomic = "ptr"`      | `portable_atomic_util::Arc`  |
//! | `AtomicBool`| `target_has_atomic = "8"`        | `portable_atomic::AtomicBool`|
//! | `AtomicU64` | `target_has_atomic = "64"`       | `portable_atomic::AtomicU64` |
//!
//! M3 / M4F / M7 / M23 / M33 / M55 + RISC-V IMAC all have the required
//! atomics natively; only M0+ engages the polyfill. AP profiles
//! (x86_64-linux, etc.) are unaffected.
//!
//! ## Cost
//!
//! Native targets pay nothing: the cfg evaluates to the standard
//! `alloc::sync::Arc` / `core::sync::atomic::*` type at compile time,
//! and the polyfill crates ride along but their types are not
//! instantiated.
//!
//! M0+ pays the critical-section overhead per atomic operation (which
//! is the only correct lowering on that architecture — there is no
//! cheaper alternative). The Arc ref-count operations become
//! critical-section-bracketed reads/writes; on a single-core
//! interrupt-driven model this is the same cost as the rest of the
//! crate's Mutex acquisition path.
//!
//! ## Why `Ordering` is re-exported
//!
//! Both `core::sync::atomic::Ordering` and `portable_atomic::Ordering`
//! exist; they are not the same enum even though their variants
//! match. The polyfill's atomic methods take
//! `portable_atomic::Ordering`, the standard atomic methods take
//! `core::sync::atomic::Ordering`. To keep call sites unaware of which
//! variant is active, this module re-exports the matching `Ordering`
//! alongside each atomic alias. Native: `core::sync::atomic::Ordering`.
//! Polyfill: `portable_atomic::Ordering`. The two share the same
//! semantic vocabulary (`SeqCst`, `Relaxed`, `Acquire`, `Release`,
//! `AcqRel`) so call sites are textually identical either way.

// Nothing is shared by reference count under `session-slot` (the runtime's state
// is a `static` cell and its handles are references), so there is no `Arc` to
// alias there, but for the count of room a stream link promised, which the promise's
// permit holds (`room-promises`).
#[cfg(all(
    target_has_atomic = "ptr",
    any(not(feature = "session-slot"), feature = "room-promises")
))]
pub(crate) use alloc::sync::Arc;
#[cfg(all(
    not(target_has_atomic = "ptr"),
    any(not(feature = "session-slot"), feature = "room-promises")
))]
pub(crate) use portable_atomic_util::Arc;

#[cfg(target_has_atomic = "8")]
pub(crate) use core::sync::atomic::AtomicBool;
#[cfg(not(target_has_atomic = "8"))]
pub(crate) use portable_atomic::AtomicBool;

// A stream link's cause of loss and first failure, which its receive and its sends both reach.
#[cfg(all(target_has_atomic = "8", feature = "session-unicast"))]
pub(crate) use core::sync::atomic::AtomicU8;
#[cfg(all(not(target_has_atomic = "8"), feature = "session-unicast"))]
pub(crate) use portable_atomic::AtomicU8;

// The count of a value's holders (`crate::kept`), which only the heap forms share by count, and
// of the frames a stream link promised room for (`room-promises`).
#[cfg(all(
    target_has_atomic = "ptr",
    any(
        all(feature = "alloc", not(feature = "session-slot")),
        feature = "room-promises"
    )
))]
pub(crate) use core::sync::atomic::AtomicUsize;
#[cfg(all(
    not(target_has_atomic = "ptr"),
    any(
        all(feature = "alloc", not(feature = "session-slot")),
        feature = "room-promises"
    )
))]
pub(crate) use portable_atomic::AtomicUsize;
// The core's `try_update` (rust 1.95; `fetch_update`, its older name, is deprecated from 1.100)
// on the polyfill's count, which portable-atomic (1.15) gives only the older name: `kept` calls
// `try_update` on whichever word the alias above chose.
#[cfg(all(
    not(target_has_atomic = "ptr"),
    feature = "alloc",
    not(feature = "session-slot")
))]
pub(crate) use count_update::TryUpdate;
#[cfg(all(
    not(target_has_atomic = "ptr"),
    feature = "alloc",
    not(feature = "session-slot")
))]
mod count_update {
    use core::sync::atomic::Ordering;

    /// The standard library's `try_update`, on a word that has only the older name.
    pub(crate) trait TryUpdate {
        /// The value the word holds.
        type Value;

        /// As the core's `try_update`: `f` gives the next value from the one read, or `None` to
        /// leave the word as it is; `Ok` holds the value replaced and `Err` the value `f` declined.
        fn try_update(
            &self,
            set_order: Ordering,
            fetch_order: Ordering,
            f: impl FnMut(Self::Value) -> Option<Self::Value>,
        ) -> Result<Self::Value, Self::Value>;
    }

    macro_rules! try_update_by_fetch_update {
        ($($word:ty => $value:ty),* $(,)?) => {$(
            impl TryUpdate for $word {
                type Value = $value;

                #[inline]
                fn try_update(
                    &self,
                    set_order: Ordering,
                    fetch_order: Ordering,
                    f: impl FnMut($value) -> Option<$value>,
                ) -> Result<$value, $value> {
                    self.fetch_update(set_order, fetch_order, f)
                }
            }
        )*};
    }
    try_update_by_fetch_update!(portable_atomic::AtomicUsize => usize);
}

// Keyed as `Ordering` is, so its loads and stores take the `Ordering` re-exported below.
#[cfg(target_has_atomic = "8")]
pub(crate) use core::sync::atomic::AtomicPtr;
#[cfg(not(target_has_atomic = "8"))]
pub(crate) use portable_atomic::AtomicPtr;

// What the read of a face tells its other holders (`crate::faces`), and a counter of a session
// several threads drive (`crate::sync::HeldByThreads`): of some forms of the features alone.
#[allow(unused_imports)]
#[cfg(target_has_atomic = "32")]
pub(crate) use core::sync::atomic::{fence, AtomicU32};

// AtomicU64 is currently only referenced by the test ClockSource in
// runtime_impl.rs; flagging unused imports is a workspace lint
// (`-D warnings`), so the alias carries an allow attribute. Future
// production use (e.g. monotonic timer queue per R311bc) will drop
// the allow.
#[cfg_attr(any(not(test), feature = "session-slot"), allow(unused_imports))]
#[cfg(target_has_atomic = "64")]
pub(crate) use core::sync::atomic::AtomicU64;
#[cfg_attr(any(not(test), feature = "session-slot"), allow(unused_imports))]
#[cfg(not(target_has_atomic = "64"))]
pub(crate) use portable_atomic::AtomicU64;

// `Ordering` must come from the same crate as the atomic type that
// consumes it. The two `Ordering` enums (core's and portable-atomic's)
// are isomorphic but type-distinct — using the wrong one results in
// "expected portable_atomic::Ordering, found core::sync::atomic::
// Ordering" at the method call site.
#[cfg(target_has_atomic = "8")]
pub(crate) use core::sync::atomic::Ordering;
#[cfg(not(target_has_atomic = "8"))]
pub(crate) use portable_atomic::Ordering;

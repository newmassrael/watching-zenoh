// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The boundary helpers of the doors built apart from the core that tell why a call failed.
//!
//! The record of why a call failed is the core's, one a thread, and it counts a call as its export
//! ends. A door built apart is an export of this library, and what it calls of the core is an export
//! of the core: so each door's body, and each call a door makes of the core as a step of its own or
//! aside from it, runs inside `zext_interface_call`, by which the core counts it as it counts a door
//! of its own. What a refusal's code does not say is noted there too: storage of the program's too
//! short, by `zext_interface_short_storage`.
//!
//! The core's tests compile this file too (`crates/wz-capi-pico/src/additional_view_tests.rs`), over
//! the core's `zext_interface_call`.

use core::ffi::c_void;
use core::ptr::addr_of_mut;

use crate::ext_interface::{
    zext_interface_call, zext_interface_call_role_t, zext_interface_short_storage,
    ZEXT_INTERFACE_CALL_ASIDE, ZEXT_INTERFACE_CALL_PROGRAM, ZEXT_INTERFACE_CALL_STEP,
};
use crate::result::{ZResult, Z_EINVAL};

/// Run an export body that returns a status code, its failure told to the calling thread's
/// record of why a call failed.
#[inline(always)]
pub(crate) fn guarded(body: impl FnOnce() -> ZResult) -> ZResult {
    run_as(ZEXT_INTERFACE_CALL_PROGRAM, body)
}

/// Call an export as a step of another call, whose refusal is the thread's failure where the
/// step's ends it.
#[inline(always)]
pub(crate) fn step(call: impl FnOnce() -> ZResult) -> ZResult {
    run_as(ZEXT_INTERFACE_CALL_STEP, call)
}

/// Call an export whose answer is not the program's: its failure is not the thread's.
#[inline(always)]
pub(crate) fn aside(call: impl FnOnce() -> ZResult) -> ZResult {
    run_as(ZEXT_INTERFACE_CALL_ASIDE, call)
}

/// `Z_EINVAL`, the answer of a door over `len` bytes of the program's of which it takes `need`, the
/// two told to the core's record.
// An import here; in the core's tests the core's own function, which is safe to call.
#[allow(unused_unsafe)]
#[cold]
#[inline(never)]
pub(crate) fn short_storage(need: usize, len: usize) -> ZResult {
    // SAFETY: a function of the core that takes two numbers.
    unsafe { zext_interface_short_storage(need, len) }
}

/// Run `call` in the core as `role` and answer what it answered.
fn run_as<F: FnOnce() -> ZResult>(role: zext_interface_call_role_t, call: F) -> ZResult {
    /// Runs the closure in the `Option` its context points at.
    unsafe extern "C" fn run<F: FnOnce() -> ZResult>(context: *mut c_void) -> ZResult {
        // SAFETY: `run_as` hands the place of its own closure, which outlives the call.
        match unsafe { (*context.cast::<Option<F>>()).take() } {
            Some(call) => call(),
            // The core runs a body once.
            None => Z_EINVAL,
        }
    }
    let mut call = Some(call);
    // SAFETY: `run` is instantiated for the closure whose place it is handed.
    unsafe { zext_interface_call(role, Some(run::<F>), addr_of_mut!(call).cast()) }
}

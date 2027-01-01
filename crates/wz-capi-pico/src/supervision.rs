// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_supervision_*`: the node's supervisor, driven from C (the deadline the application
//! feeds, an instrument of the observation plane).
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers), and part of the unstable surface: a
//! build without `unstable-api` carries none of it.
//!
//! A program that must keep making progress starts a checkpoint with a timeout and feeds it on every
//! pass. It calls `zext_supervision_check` on its own cadence, which finds the checkpoints whose
//! deadline has passed and calls the program's callback once for each. The supervisor is healthy only
//! while every checkpoint that is supervised has been fed in time, so a node that feeds a hardware
//! watchdog feeds it from `zext_supervision_get_healthy` and from nowhere else.
//!
//! The library holds no thread and no timer: `check` is the program's to call, from its main loop
//! or from a task of its own. Time is milliseconds on the monotonic clock since the first call,
//! counted in 32 bits that wrap, which the comparison of the supervisor is written to survive.
//!
//! The callback is a closure the library owns once it is set. It runs on the thread that called
//! `check`, as one of the program's callbacks, with no lock of the library held, so it may call any of
//! these doors. `zext_supervision_stop` on the checkpoint whose callback is running is refused until
//! the callback returns.
//!
//! What the supervisor does is [`wz_node_time::observation::supervision`]'s, which the zenoh-c
//! ABI's doors act on too; this file is the pico ABI's names and result codes for it.

use core::ffi::c_void;

use wz_node_time::observation::supervision as supervisor;
use wz_node_time::observation::Refusal;

use crate::closures::{zext_moved_closure_supervision_t, zext_supervision_expiry_t as Lent};
use crate::ffi::InCallback;
use crate::result::{ZResult, ZEXT_ERR_NOT_FOUND, Z_EINVAL, Z_ERR_GENERIC, Z_OK};

/// The state of a checkpoint, one of the `ZEXT_SUPERVISION_*` below.
#[allow(non_camel_case_types)]
pub type zext_supervision_state_t = u8;

/// A checkpoint that is not supervised.
pub const ZEXT_SUPERVISION_DISARMED: zext_supervision_state_t = supervisor::STATE_DISARMED;
/// A checkpoint that is supervised and was fed in time.
pub const ZEXT_SUPERVISION_ARMED: zext_supervision_state_t = supervisor::STATE_ARMED;
/// A checkpoint whose expiry callback is running.
pub const ZEXT_SUPERVISION_EXPIRING: zext_supervision_state_t = supervisor::STATE_EXPIRING;
/// A checkpoint whose callback has run.
pub const ZEXT_SUPERVISION_EXPIRED: zext_supervision_state_t = supervisor::STATE_EXPIRED;

/// A checkpoint that missed its deadline, lent to the callback for the call only.
#[allow(non_camel_case_types)]
pub type zext_supervision_expiry_t = supervisor::Expiry;

/// The pico code of a refusal of the supervision doors.
fn code(refusal: Refusal) -> ZResult {
    match refusal {
        Refusal::Invalid => Z_EINVAL,
        Refusal::Full | Refusal::Unavailable => Z_ERR_GENERIC,
    }
}

/// Set the callback `zext_supervision_check` calls for a checkpoint that missed its deadline from a
/// moved closure, or clear it with a null `callback`. The closure is taken whatever stood before; one
/// with no call clears it too, and is dropped before this returns. With none set, an expired
/// checkpoint is still marked expired and makes the supervisor unhealthy.
///
/// The callback it replaces is dropped once, after its last call has returned: before this returns,
/// or by that call where one runs. This waits for no call, so a callback may replace or clear itself.
///
/// `Z_OK`.
///
/// # Safety
/// `callback` is null or a valid moved closure, whose call and drop are safe with its context from
/// every thread that calls `zext_supervision_check` or this, until the drop has run.
#[no_mangle]
pub unsafe extern "C" fn zext_supervision_set_callback(
    callback: *mut zext_moved_closure_supervision_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let (call, drop, context) = match unsafe { callback.as_mut() } {
            Some(moved) => {
                let owned = &mut moved._this;
                (
                    owned.call.take(),
                    owned.drop.take(),
                    core::mem::replace(&mut owned.context, core::ptr::null_mut()),
                )
            }
            None => (None, None, core::ptr::null_mut()),
        };
        // SAFETY: the two are one function type: its first argument is a pointer to the one struct,
        // which the closure's type names without its fields.
        let call = call.map(|call| unsafe {
            core::mem::transmute::<
                unsafe extern "C" fn(*const Lent, *mut c_void),
                supervisor::CallbackFn,
            >(call)
        });
        // SAFETY: the caller's contract is the closure's.
        unsafe { supervisor::set_callback(call, drop, context) };
        Z_OK
    })
}

/// Begin supervising `checkpoint`, with a deadline `timeout_ms` after now and after each feed.
/// `Z_EINVAL` for a checkpoint the process does not watch (`SUPERVISION_CHECKPOINTS`), or a
/// timeout of 0 or past 2147483647 ms. A checkpoint that is already supervised is left as it is.
#[no_mangle]
pub extern "C" fn zext_supervision_start(checkpoint: u8, timeout_ms: u32) -> ZResult {
    crate::ffi::guarded(|| match supervisor::start(checkpoint, timeout_ms) {
        Ok(()) => Z_OK,
        Err(refusal) => code(refusal),
    })
}

/// The program made progress: start `checkpoint`'s deadline again. A checkpoint that is not
/// armed ignores it. `Z_EINVAL` for a checkpoint the process does not watch.
#[no_mangle]
pub extern "C" fn zext_supervision_feed(checkpoint: u8) -> ZResult {
    crate::ffi::guarded(|| match supervisor::feed(checkpoint) {
        Ok(()) => Z_OK,
        Err(refusal) => code(refusal),
    })
}

/// Stop supervising `checkpoint`. `Z_ERR_GENERIC` when its expiry callback is running: it does not
/// stop until the callback returns. `Z_EINVAL` for a checkpoint the process does not watch.
#[no_mangle]
pub extern "C" fn zext_supervision_stop(checkpoint: u8) -> ZResult {
    crate::ffi::guarded(|| match supervisor::stop(checkpoint) {
        Ok(()) => Z_OK,
        Err(refusal) => code(refusal),
    })
}

/// Compare the time with every deadline and call the program's callback once for each checkpoint that
/// has missed it. The expiry is written to the node's event log first, in a build that has the
/// log, so it is in the log whatever the callback does.
#[no_mangle]
pub extern "C" fn zext_supervision_check() -> ZResult {
    crate::ffi::guarded(|| {
        supervisor::check(|call| {
            InCallback::run(|| {
                let _ = crate::ffi::catch(&mut *call);
            });
        });
        Z_OK
    })
}

/// Write to `out` whether the node is healthy: every supervised checkpoint is armed. A node that
/// feeds a hardware watchdog feeds it when this is true. `ZEXT_ERR_NOT_FOUND` with no checkpoint
/// supervised, `Z_ERR_NULL` for a null `out`; false on every error.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_supervision_get_healthy(out: *mut bool) -> ZResult {
    crate::ffi::guarded(|| {
        crate::ffi::value_into(out, supervisor::healthy().ok_or(ZEXT_ERR_NOT_FOUND))
    })
}

/// Write the state of `checkpoint` to `out`: `ZEXT_SUPERVISION_DISARMED`, `_ARMED`, `_EXPIRING` or
/// `_EXPIRED`. `Z_EINVAL` for a checkpoint the process does not watch, `Z_ERR_NULL` for a null
/// `out`; zeroed on every error.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_supervision_get_state(
    checkpoint: u8,
    out: *mut zext_supervision_state_t,
) -> ZResult {
    crate::ffi::guarded(|| crate::ffi::value_into(out, supervisor::state(checkpoint).map_err(code)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn the_expiry_has_the_layout_the_header_declares() {
        let word = size_of::<usize>();
        assert_eq!(offset_of!(zext_supervision_expiry_t, struct_size), 0);
        assert_eq!(offset_of!(zext_supervision_expiry_t, checkpoint), word);
        assert_eq!(offset_of!(zext_supervision_expiry_t, reserved), word + 1);
        assert_eq!(size_of::<zext_supervision_expiry_t>(), 2 * word);
    }
}

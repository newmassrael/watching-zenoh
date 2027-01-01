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
    use crate::closures::{
        zext_closure_supervision, zext_closure_supervision_move, zext_owned_closure_supervision_t,
    };
    use core::cell::Cell;
    use core::mem::{offset_of, size_of};
    use core::ptr::null_mut;
    use wz_platform::os::StaticMutex;

    /// The tests share the process's one supervisor.
    static SERIAL: StaticMutex<()> = StaticMutex::new(());

    #[derive(Default)]
    struct Tally {
        calls: Cell<usize>,
        last: Cell<Option<zext_supervision_expiry_t>>,
        drops: Cell<usize>,
        /// The drops there were as its last call returned.
        drops_in_the_call: Cell<usize>,
        /// The tallies of the closures its call sets in its place, in order.
        then: Cell<Option<[core::ptr::NonNull<Tally>; 2]>>,
        /// Whether its call clears the callback.
        clears: Cell<bool>,
    }

    unsafe extern "C" fn on_expiry(event: *const Lent, context: *mut c_void) {
        let tally = &*context.cast::<Tally>();
        tally.calls.set(tally.calls.get() + 1);
        tally
            .last
            .set(Some(*event.cast::<zext_supervision_expiry_t>()));
        for next in tally.then.get().into_iter().flatten() {
            assert_eq!(set(&mut closure(next.as_ref())), Z_OK);
        }
        if tally.clears.get() {
            assert_eq!(clear(), Z_OK);
        }
        tally.drops_in_the_call.set(tally.drops.get());
    }

    unsafe extern "C" fn on_drop(context: *mut c_void) {
        let tally = &*context.cast::<Tally>();
        tally.drops.set(tally.drops.get() + 1);
    }

    fn closure(tally: &Tally) -> zext_owned_closure_supervision_t {
        let mut owned = zext_owned_closure_supervision_t {
            context: null_mut(),
            call: None,
            drop: None,
        };
        let context = tally as *const Tally as *mut c_void;
        // SAFETY: a local closure the constructor fills.
        let rc = unsafe {
            zext_closure_supervision(&mut owned, Some(on_expiry), Some(on_drop), context)
        };
        assert_eq!(rc, Z_OK);
        owned
    }

    fn set(owned: &mut zext_owned_closure_supervision_t) -> ZResult {
        // SAFETY: a closure built above, moved once.
        unsafe { zext_supervision_set_callback(zext_closure_supervision_move(owned)) }
    }

    fn clear() -> ZResult {
        // SAFETY: a null callback clears.
        unsafe { zext_supervision_set_callback(null_mut()) }
    }

    /// Have `checkpoint` miss a deadline of a millisecond, looked at until it has.
    fn expire(checkpoint: u8) {
        assert_eq!(zext_supervision_start(checkpoint, 1), Z_OK);
        wz_host_test_support::stall::until("the checkpoint's expiry", || {
            assert_eq!(zext_supervision_check(), Z_OK);
            let mut state = ZEXT_SUPERVISION_DISARMED;
            // SAFETY: a writable state.
            let code = unsafe { zext_supervision_get_state(checkpoint, &mut state) };
            assert_eq!(code, Z_OK);
            state == ZEXT_SUPERVISION_EXPIRED
        });
        assert_eq!(zext_supervision_stop(checkpoint), Z_OK);
    }

    #[test]
    fn the_expiry_has_the_layout_the_header_declares() {
        let word = size_of::<usize>();
        assert_eq!(offset_of!(zext_supervision_expiry_t, struct_size), 0);
        assert_eq!(offset_of!(zext_supervision_expiry_t, checkpoint), word);
        assert_eq!(offset_of!(zext_supervision_expiry_t, reserved), word + 1);
        assert_eq!(size_of::<zext_supervision_expiry_t>(), 2 * word);
    }

    /// The callback set is called with the checkpoint and the bytes filled; the closure is taken, and
    /// a replacement while no call runs drops the old one at once, as a clear drops the last. Turned
    /// red by a closure left with its owner, or by a drop run twice or not at all.
    #[test]
    fn a_callback_replaced_while_idle_is_dropped_at_once_and_null_clears() {
        let _serial = SERIAL.get().lock();
        let (first, second) = (Tally::default(), Tally::default());
        let mut owned = closure(&first);
        assert_eq!(set(&mut owned), Z_OK);
        assert!(
            owned.context.is_null() && owned.call.is_none() && owned.drop.is_none(),
            "the closure is taken"
        );
        expire(1);
        assert_eq!(first.calls.get(), 1);
        assert_eq!(
            first.last.get(),
            Some(zext_supervision_expiry_t {
                struct_size: size_of::<zext_supervision_expiry_t>(),
                checkpoint: 1,
                reserved: Default::default(),
            })
        );
        assert_eq!(set(&mut closure(&second)), Z_OK);
        assert_eq!(first.drops.get(), 1, "the replaced one is dropped at once");
        expire(0);
        assert_eq!((first.calls.get(), second.calls.get()), (1, 1));
        assert_eq!(clear(), Z_OK);
        assert_eq!(second.drops.get(), 1, "a clear drops the callback");
        expire(0);
        assert_eq!(second.calls.get(), 1, "no callback runs once it is cleared");
        assert_eq!(clear(), Z_OK, "clearing none is not an error");
    }

    /// A closure with no call clears the callback, and its drop runs at once.
    #[test]
    fn a_closure_with_no_call_clears_the_callback_and_is_dropped() {
        let _serial = SERIAL.get().lock();
        let (set_first, empty) = (Tally::default(), Tally::default());
        assert_eq!(set(&mut closure(&set_first)), Z_OK);
        let mut owned = closure(&empty);
        owned.call = None;
        assert_eq!(set(&mut owned), Z_OK);
        assert_eq!((set_first.drops.get(), empty.drops.get()), (1, 1));
        expire(1);
        assert_eq!((set_first.calls.get(), empty.calls.get()), (0, 0));
    }

    /// From inside its own call a callback may be replaced as often as the program likes, and
    /// cleared: neither is refused, the one being called is dropped when its call has returned and
    /// not before, and one that never was called is dropped as it is replaced. Turned red by a
    /// replacement refused, waited for, or dropped inside the call it ends.
    #[test]
    fn a_callback_replaced_and_cleared_from_its_own_call_is_dropped_after_it() {
        let _serial = SERIAL.get().lock();
        let (outer, between, last) = (Tally::default(), Tally::default(), Tally::default());
        outer.then.set(Some(
            [&between, &last].map(core::ptr::NonNull::<Tally>::from),
        ));
        last.clears.set(true);
        assert_eq!(set(&mut closure(&outer)), Z_OK);
        expire(1);
        assert_eq!((outer.calls.get(), outer.drops.get()), (1, 1));
        assert_eq!(
            outer.drops_in_the_call.get(),
            0,
            "its call had not returned"
        );
        assert_eq!((between.calls.get(), between.drops.get()), (0, 1));
        assert_eq!((last.calls.get(), last.drops.get()), (0, 0));
        expire(0);
        assert_eq!((last.calls.get(), last.drops.get()), (1, 1));
        assert_eq!(last.drops_in_the_call.get(), 0);
        expire(0);
        assert_eq!(last.calls.get(), 1, "it cleared itself");
    }
}

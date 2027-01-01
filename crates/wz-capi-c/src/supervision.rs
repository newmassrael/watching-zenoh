// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_capi_c_supervision_*`: the node's supervisor, driven from C (the deadline the application
//! feeds, an instrument of the observation plane).
//!
//! A door wz has and zenoh-c has not, so each carries the `wz_capi_c_` prefix and is declared in
//! `wz_capi_c.h`. A program that must keep making progress starts a checkpoint with a timeout and
//! feeds it on every pass. It calls `wz_capi_c_supervision_check` on its own cadence, which finds
//! the checkpoints whose deadline has passed and runs the program's callback once for each. The
//! supervisor is healthy only while every checkpoint that is supervised has been fed in time, so
//! a node that feeds a hardware watchdog feeds it from `wz_capi_c_supervision_get_healthy` and from
//! nowhere else.
//!
//! The library holds no thread and no timer: `check` is the program's to call, from its main loop
//! or from a task of its own. Time is milliseconds on the monotonic clock since the first call,
//! counted in 32 bits that wrap, which the comparison of the supervisor is written to survive.
//!
//! The callback runs on the thread that called `check`, with no lock of the library held, so it may
//! call any of these doors. `wz_capi_c_supervision_stop` on the checkpoint whose callback is
//! running is refused until the callback returns.
//!
//! What the supervisor does is [`wz_node_time::observation::supervision`]'s, which the pico ABI's
//! `zext_supervision_*` doors act on too; this file is this ABI's names and result codes for it.

use std::ffi::c_void;

use wz_node_time::observation::supervision as supervisor;
use wz_node_time::observation::Refusal;

use crate::ffi::{guarded, value_into};
use crate::result::{ZResult, WZ_CAPI_C_E_NOT_FOUND, Z_EGENERIC, Z_EINVAL, Z_OK};

/// A checkpoint that missed its deadline, lent to the callback for the call only.
#[allow(non_camel_case_types)]
pub type wz_capi_c_supervision_expiry_t = supervisor::Expiry;

/// The program's callback: called once for each checkpoint that missed its deadline.
#[allow(non_camel_case_types)]
pub type wz_capi_c_supervision_callback_fn = supervisor::CallbackFn;

/// What a checkpoint is doing (`WZ_CAPI_C_SUPERVISION_DISARMED` and the four after it).
#[allow(non_camel_case_types)]
pub type wz_capi_c_supervision_state_t = u8;

/// A checkpoint that is not supervised.
pub const WZ_CAPI_C_SUPERVISION_DISARMED: wz_capi_c_supervision_state_t =
    supervisor::STATE_DISARMED;
/// A checkpoint that is supervised and was fed in time.
pub const WZ_CAPI_C_SUPERVISION_ARMED: wz_capi_c_supervision_state_t = supervisor::STATE_ARMED;
/// A checkpoint whose callback is running.
pub const WZ_CAPI_C_SUPERVISION_EXPIRING: wz_capi_c_supervision_state_t =
    supervisor::STATE_EXPIRING;
/// A checkpoint whose callback has run.
pub const WZ_CAPI_C_SUPERVISION_EXPIRED: wz_capi_c_supervision_state_t = supervisor::STATE_EXPIRED;

/// This ABI's code for a refusal of the supervision doors.
fn code(refusal: Refusal) -> ZResult {
    match refusal {
        Refusal::Invalid => Z_EINVAL,
        Refusal::Full | Refusal::Unavailable => Z_EGENERIC,
    }
}

/// Set the callback `wz_capi_c_supervision_check` calls for a checkpoint that missed its deadline,
/// or clear it with a null `call`. With none set, an expired checkpoint is still marked expired and
/// makes the supervisor unhealthy.
///
/// The library takes `call`, `drop` and `context` as one closure: a `drop` that is not null runs
/// once with `context`, after the last call has returned, when another callback takes its place or
/// it is cleared, and before this returns for a null `call`. This waits for no call, and a callback
/// may replace or clear itself.
///
/// # Safety
/// `call` and `drop` must be safe to call with `context` from every thread that calls
/// `wz_capi_c_supervision_check` or this, and `context` valid, until `drop` has run; without one,
/// until no call runs after the callback was let go of.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_supervision_set_callback(
    call: Option<wz_capi_c_supervision_callback_fn>,
    drop: Option<unsafe extern "C" fn(context: *mut c_void)>,
    context: *mut c_void,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract.
        unsafe { supervisor::set_callback(call, drop, context) };
        Z_OK
    })
}

/// Begin supervising `checkpoint`, with a deadline `timeout_ms` after now and after each feed.
/// `Z_EINVAL` for a checkpoint the process does not watch (`SUPERVISION_CHECKPOINTS`), or a timeout
/// of 0 or past 2147483647 ms. A checkpoint that is already supervised is left as it is.
#[no_mangle]
pub extern "C" fn wz_capi_c_supervision_start(checkpoint: u8, timeout_ms: u32) -> ZResult {
    guarded(|| match supervisor::start(checkpoint, timeout_ms) {
        Ok(()) => Z_OK,
        Err(refusal) => code(refusal),
    })
}

/// The program made progress: start `checkpoint`'s deadline again. A checkpoint that is not
/// armed ignores it. `Z_EINVAL` for a checkpoint the process does not watch.
#[no_mangle]
pub extern "C" fn wz_capi_c_supervision_feed(checkpoint: u8) -> ZResult {
    guarded(|| match supervisor::feed(checkpoint) {
        Ok(()) => Z_OK,
        Err(refusal) => code(refusal),
    })
}

/// Stop supervising `checkpoint`. `Z_EGENERIC` when its callback is running: it does not stop
/// until the callback returns. `Z_EINVAL` for a checkpoint the process does not watch.
#[no_mangle]
pub extern "C" fn wz_capi_c_supervision_stop(checkpoint: u8) -> ZResult {
    guarded(|| match supervisor::stop(checkpoint) {
        Ok(()) => Z_OK,
        Err(refusal) => code(refusal),
    })
}

/// Compare the time with every deadline and run the program's callback once for each checkpoint that
/// has missed it. The expiry is written to the node's event log first, in a build that has the
/// log, so it is in the log whatever the callback does.
#[no_mangle]
pub extern "C" fn wz_capi_c_supervision_check() -> ZResult {
    guarded(|| {
        supervisor::check(|call| call());
        Z_OK
    })
}

/// Write to `out` whether the node is healthy: every supervised checkpoint is armed. A node that
/// feeds a hardware watchdog feeds it when this is true. `WZ_CAPI_C_E_NOT_FOUND` with no checkpoint
/// supervised, `Z_ENULL` for a null `out`; false on every error.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_supervision_get_healthy(out: *mut bool) -> ZResult {
    // SAFETY: the caller's contract.
    guarded(|| unsafe { value_into(out, supervisor::healthy().ok_or(WZ_CAPI_C_E_NOT_FOUND)) })
}

/// Write the state of `checkpoint` to `out`: `WZ_CAPI_C_SUPERVISION_DISARMED`, `_ARMED`,
/// `_EXPIRING` or `_EXPIRED`. `Z_EINVAL` for a checkpoint the process does not watch, `Z_ENULL` for a
/// null `out`; zeroed on every error.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_supervision_get_state(
    checkpoint: u8,
    out: *mut wz_capi_c_supervision_state_t,
) -> ZResult {
    // SAFETY: the caller's contract.
    guarded(|| unsafe { value_into(out, supervisor::state(checkpoint).map_err(code)) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_ENULL;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// What the door says of `checkpoint`, read over a value no state has.
    fn state(checkpoint: u8) -> (ZResult, wz_capi_c_supervision_state_t) {
        let mut out = 9;
        // SAFETY: a writable state.
        let code = unsafe { wz_capi_c_supervision_get_state(checkpoint, &mut out) };
        (code, out)
    }

    /// What the door says of the node, read over `true`.
    fn healthy() -> (ZResult, bool) {
        let mut out = true;
        // SAFETY: a writable flag.
        let code = unsafe { wz_capi_c_supervision_get_healthy(&mut out) };
        (code, out)
    }

    /// How often a test's callback ran, how often its drop did, and the checkpoint it was told of.
    #[derive(Default)]
    struct Told {
        calls: AtomicU32,
        drops: AtomicU32,
        checkpoint: AtomicU32,
    }

    impl Told {
        fn context(&self) -> *mut c_void {
            (self as *const Self).cast_mut().cast()
        }

        /// The calls and the drops so far.
        fn counts(&self) -> (u32, u32) {
            (
                self.calls.load(Ordering::SeqCst),
                self.drops.load(Ordering::SeqCst),
            )
        }
    }

    unsafe extern "C" fn tells(
        expiry: *const wz_capi_c_supervision_expiry_t,
        context: *mut c_void,
    ) {
        let told = &*(context as *const Told);
        // The whole of what is lent: the size a program reads by, the number, and zeros.
        assert_eq!(*expiry, supervisor::Expiry::of((*expiry).checkpoint));
        assert_eq!(
            (*expiry).struct_size,
            size_of::<wz_capi_c_supervision_expiry_t>()
        );
        told.checkpoint
            .store(u32::from((*expiry).checkpoint), Ordering::SeqCst);
        told.calls.fetch_add(1, Ordering::SeqCst);
    }

    /// Tells, and clears itself from inside its call.
    unsafe extern "C" fn tells_and_clears(
        expiry: *const wz_capi_c_supervision_expiry_t,
        context: *mut c_void,
    ) {
        tells(expiry, context);
        assert_eq!(
            wz_capi_c_supervision_set_callback(None, None, std::ptr::null_mut()),
            Z_OK
        );
        let told = &*(context as *const Told);
        assert_eq!(told.counts(), (1, 0), "no drop while the call runs");
    }

    unsafe extern "C" fn tells_its_drop(context: *mut c_void) {
        let told = &*(context as *const Told);
        told.drops.fetch_add(1, Ordering::SeqCst);
    }

    /// Set `call` with `told` for its context, or clear the callback.
    fn set(call: Option<wz_capi_c_supervision_callback_fn>, told: &Told) {
        // SAFETY: the functions touch only the atomics of `told`, and every test clears its callback
        // before `told` goes.
        let rc = unsafe {
            wz_capi_c_supervision_set_callback(call, Some(tells_its_drop), told.context())
        };
        assert_eq!(rc, Z_OK);
    }

    fn clear() {
        // SAFETY: nothing is handed over.
        let rc = unsafe { wz_capi_c_supervision_set_callback(None, None, std::ptr::null_mut()) };
        assert_eq!(rc, Z_OK);
    }

    /// Drive the supervisor on the model's clock, which moves only where `doors` sleeps, one test
    /// after another, as a process runs one simulation at a time. Every test here does: the
    /// supervisor counts from the clock it was first read on.
    fn on_the_models_clock(doors: impl FnOnce() + Send + 'static) {
        wz_host_sync::model::simulate(doors);
    }

    #[test]
    fn a_checkpoint_the_build_does_not_have_is_invalid_and_a_missing_one_has_no_state() {
        on_the_models_clock(|| {
            assert_eq!(wz_capi_c_supervision_start(255, 1000), Z_EINVAL);
            assert_eq!(wz_capi_c_supervision_feed(255), Z_EINVAL);
            assert_eq!(wz_capi_c_supervision_stop(255), Z_EINVAL);
            assert_eq!(
                state(255),
                (Z_EINVAL, 0),
                "a refused read writes zero over what out held"
            );
            assert_eq!(healthy(), (WZ_CAPI_C_E_NOT_FOUND, false));
            // SAFETY: a null out, which both doors refuse.
            unsafe {
                assert_eq!(
                    wz_capi_c_supervision_get_state(0, std::ptr::null_mut()),
                    Z_ENULL
                );
                assert_eq!(
                    wz_capi_c_supervision_get_healthy(std::ptr::null_mut()),
                    Z_ENULL
                );
            }
        });
    }

    #[test]
    fn a_started_checkpoint_is_armed_and_stopped_by_the_program() {
        on_the_models_clock(|| {
            assert_eq!(wz_capi_c_supervision_start(0, 60_000), Z_OK);
            assert_eq!(state(0), (Z_OK, WZ_CAPI_C_SUPERVISION_ARMED));
            assert_eq!(healthy(), (Z_OK, true));
            assert_eq!(wz_capi_c_supervision_feed(0), Z_OK);
            assert_eq!(wz_capi_c_supervision_stop(0), Z_OK);
            assert_eq!(state(0), (Z_OK, WZ_CAPI_C_SUPERVISION_DISARMED));
        });
    }

    /// A checkpoint whose deadline has come and that was not fed expires at the next look and not
    /// before it, and the callback runs once however often the program looks. Turned red by a
    /// deadline that comes a millisecond early or late, or a callback run at every look.
    #[test]
    fn a_checkpoint_that_is_not_fed_expires_once_and_runs_the_callback_once() {
        on_the_models_clock(|| {
            let told = Told::default();
            set(Some(tells), &told);
            assert_eq!(wz_capi_c_supervision_start(1, 30), Z_OK);
            wz_host_sync::sleep_ms(29);
            assert_eq!(wz_capi_c_supervision_check(), Z_OK);
            assert_eq!(told.counts(), (0, 0), "a millisecond is left");
            wz_host_sync::sleep_ms(1);
            assert_eq!(wz_capi_c_supervision_check(), Z_OK);
            assert_eq!(wz_capi_c_supervision_check(), Z_OK);
            assert_eq!(
                told.counts(),
                (1, 0),
                "the callback runs once for an expiry, however often the program checks"
            );
            assert_eq!(told.checkpoint.load(Ordering::SeqCst), 1);
            assert_eq!(healthy(), (Z_OK, false));
            assert_eq!(wz_capi_c_supervision_stop(1), Z_OK);
            clear();
            assert_eq!(told.counts(), (1, 1));
        });
    }

    /// The drop of a callback runs once, whichever way the callback leaves. Turned red by a drop
    /// that is not handed on, or one run again when the next callback leaves.
    #[test]
    fn a_callback_is_dropped_once_however_it_leaves() {
        on_the_models_clock(|| {
            let (first, second, none) = (Told::default(), Told::default(), Told::default());
            set(Some(tells), &first);
            set(Some(tells), &second);
            assert_eq!(first.counts(), (0, 1), "another took its place");
            assert_eq!(second.counts(), (0, 0));
            clear();
            assert_eq!(second.counts(), (0, 1), "cleared");
            set(None, &none);
            assert_eq!(none.counts(), (0, 1), "a context with no call");
            clear();
            assert_eq!((first.counts(), second.counts()), ((0, 1), (0, 1)));
        });
    }

    /// A callback may clear itself from inside its call, and is dropped once that call returned.
    /// Turned red by a drop inside the call, or by a door that waits for the call.
    #[test]
    fn a_callback_that_clears_itself_is_dropped_after_its_call() {
        on_the_models_clock(|| {
            let told = Told::default();
            set(Some(tells_and_clears), &told);
            assert_eq!(wz_capi_c_supervision_start(1, 30), Z_OK);
            wz_host_sync::sleep_ms(30);
            assert_eq!(wz_capi_c_supervision_check(), Z_OK);
            assert_eq!(told.counts(), (1, 1));
            assert_eq!(wz_capi_c_supervision_stop(1), Z_OK);
        });
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The node's supervisor driven through the C doors (the deadline the application feeds, an
//! instrument of the observation plane).
//!
//! One test, in a process of its own, because the supervisor is the process's: the arms run in
//! order against it. They run in a simulation of the model checker (`wz_host_sync::model`), whose
//! clock is the one the supervisor reads and moves only where the test sleeps: a deadline of
//! 100 ms is missed by a sleep of 250 ms and by nothing else, however long the host keeps the
//! test's thread between two doors.
//!
//! The build keeps the default policy, `latch`; the `rearm` policy is the unit test of
//! `wz-session-core`, which names both values.

#![cfg(all(feature = "supervision", feature = "model"))]

use wz_test_panics as _;

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};

use wz_capi_pico::closures::{
    zext_closure_supervision, zext_closure_supervision_move, zext_owned_closure_supervision_t,
    zext_supervision_expiry_t as Lent,
};
use wz_capi_pico::result::{
    ZResult, ZEXT_ERR_NOT_FOUND, Z_EINVAL, Z_ERR_GENERIC, Z_ERR_NULL, Z_OK,
};
use wz_capi_pico::supervision::{
    zext_supervision_check, zext_supervision_expiry_t, zext_supervision_feed,
    zext_supervision_get_healthy, zext_supervision_get_state, zext_supervision_set_callback,
    zext_supervision_start, zext_supervision_state_t, zext_supervision_stop,
    ZEXT_SUPERVISION_ARMED, ZEXT_SUPERVISION_DISARMED, ZEXT_SUPERVISION_EXPIRED,
};
use wz_session_core::caps::SUPERVISION_CHECKPOINTS;
use wz_session_core::wrapping_ticks::MAX_TIMEOUT_TICKS;

/// What the hook saw: how many times it ran, for which checkpoint, what a stop of that checkpoint
/// from inside the hook answered, and how many times the closure was dropped.
#[derive(Default)]
struct Seen {
    calls: AtomicU32,
    checkpoint: AtomicU8,
    stop_inside_the_hook: AtomicU8,
    drops: AtomicU32,
}

unsafe extern "C" fn hook(expiry: *const Lent, context: *mut c_void) {
    let seen = &*(context as *const Seen);
    let expiry = &*expiry.cast::<zext_supervision_expiry_t>();
    assert_eq!(
        expiry.struct_size,
        std::mem::size_of::<zext_supervision_expiry_t>()
    );
    let checkpoint = expiry.checkpoint;
    seen.calls.fetch_add(1, Ordering::SeqCst);
    seen.checkpoint.store(checkpoint, Ordering::SeqCst);
    // The hook runs with no lock held, so it can call a door; and the checkpoint whose hook this
    // is does not stop until the hook returns.
    seen.stop_inside_the_hook
        .store(zext_supervision_stop(checkpoint) as u8, Ordering::SeqCst);
}

unsafe extern "C" fn dropped(context: *mut c_void) {
    let seen = &*(context as *const Seen);
    seen.drops.fetch_add(1, Ordering::SeqCst);
}

/// The hook over `seen`, as a closure the door takes.
/// What the door says of `checkpoint`, read over a value no state has.
fn state(checkpoint: u8) -> (ZResult, zext_supervision_state_t) {
    let mut out = 9;
    // SAFETY: a writable state.
    let code = unsafe { zext_supervision_get_state(checkpoint, &mut out) };
    (code, out)
}

/// What the door says of the node, read over `true`.
fn healthy() -> (ZResult, bool) {
    let mut out = true;
    // SAFETY: a writable flag.
    let code = unsafe { zext_supervision_get_healthy(&mut out) };
    (code, out)
}

fn closure(seen: &'static Seen) -> zext_owned_closure_supervision_t {
    let mut owned = zext_owned_closure_supervision_t {
        context: std::ptr::null_mut(),
        call: None,
        drop: None,
    };
    // SAFETY: a local closure the constructor fills, over a context that lives for the process.
    let rc = unsafe {
        zext_closure_supervision(
            &mut owned,
            Some(hook),
            Some(dropped),
            seen as *const Seen as *mut c_void,
        )
    };
    assert_eq!(rc, Z_OK);
    owned
}

#[test]
fn a_checkpoint_fed_in_time_stays_healthy_and_one_that_is_not_runs_the_hook_once() {
    wz_host_sync::model::simulate(arms);
}

/// The arms, in order, on the simulation's clock.
fn arms() {
    let seen: &'static Seen = Box::leak(Box::default());
    let mut owned = closure(seen);
    // SAFETY: a closure built above, moved once.
    unsafe {
        assert_eq!(
            zext_supervision_set_callback(zext_closure_supervision_move(&mut owned)),
            Z_OK
        );
    }

    // ARM 1: nothing supervised is not healthy.
    assert_eq!(healthy(), (ZEXT_ERR_NOT_FOUND, false));
    assert_eq!(state(0), (Z_OK, ZEXT_SUPERVISION_DISARMED));

    // ARM 2: a supervised checkpoint that is fed is healthy, and a check finds nothing.
    assert_eq!(zext_supervision_start(0, 100), Z_OK);
    assert_eq!(state(0), (Z_OK, ZEXT_SUPERVISION_ARMED));
    assert_eq!(healthy(), (Z_OK, true));
    assert_eq!(zext_supervision_feed(0), Z_OK);
    assert_eq!(zext_supervision_check(), Z_OK);
    assert_eq!(seen.calls.load(Ordering::SeqCst), 0);

    // ARM 3: not fed past the deadline, it expires, the hook runs once, and the node is no longer
    // healthy.
    wz_host_sync::sleep_ms(250);
    assert_eq!(zext_supervision_check(), Z_OK);
    assert_eq!(seen.calls.load(Ordering::SeqCst), 1);
    assert_eq!(seen.checkpoint.load(Ordering::SeqCst), 0);
    assert_eq!(state(0), (Z_OK, ZEXT_SUPERVISION_EXPIRED));
    assert_eq!(healthy(), (Z_OK, false));
    assert_eq!(zext_supervision_check(), Z_OK);
    assert_eq!(
        seen.calls.load(Ordering::SeqCst),
        1,
        "the hook runs once per expiry"
    );

    // ARM 4: a stop asked for from inside the hook was refused, and the door was callable there.
    assert_eq!(
        seen.stop_inside_the_hook.load(Ordering::SeqCst),
        Z_ERR_GENERIC as u8,
        "a checkpoint does not stop while its hook runs"
    );

    // ARM 5: under `latch` a late feed does not hide the missed deadline; stopping and starting
    // supervises it again.
    assert_eq!(zext_supervision_feed(0), Z_OK);
    assert_eq!(state(0), (Z_OK, ZEXT_SUPERVISION_EXPIRED));
    assert_eq!(zext_supervision_stop(0), Z_OK);
    assert_eq!(state(0), (Z_OK, ZEXT_SUPERVISION_DISARMED));
    assert_eq!(zext_supervision_start(0, 100), Z_OK);
    assert_eq!(healthy(), (Z_OK, true));

    // ARM 6: the doors refuse what they cannot use.
    assert_eq!(
        zext_supervision_start(SUPERVISION_CHECKPOINTS as u8, 100),
        Z_EINVAL
    );
    assert_eq!(
        zext_supervision_start(0, 100),
        Z_OK,
        "already supervised: left as it is"
    );
    assert_eq!(
        zext_supervision_feed(SUPERVISION_CHECKPOINTS as u8),
        Z_EINVAL
    );
    assert_eq!(
        zext_supervision_stop(SUPERVISION_CHECKPOINTS as u8),
        Z_EINVAL
    );
    assert_eq!(
        state(SUPERVISION_CHECKPOINTS as u8),
        (Z_EINVAL, 0),
        "a refused read writes zero"
    );
    // SAFETY: a null out, which both doors refuse.
    unsafe {
        assert_eq!(
            zext_supervision_get_state(0, std::ptr::null_mut()),
            Z_ERR_NULL
        );
        assert_eq!(
            zext_supervision_get_healthy(std::ptr::null_mut()),
            Z_ERR_NULL
        );
    }
    assert_eq!(zext_supervision_stop(0), Z_OK);
    assert_eq!(
        zext_supervision_start(0, 0),
        Z_EINVAL,
        "a timeout of 0 is refused"
    );

    // ARM 7: the longest timeout the wrapping 32-bit comparison tells from a wrap is taken, and
    // one past it is refused with nothing started.
    assert_eq!(
        zext_supervision_start(0, MAX_TIMEOUT_TICKS + 1),
        Z_EINVAL,
        "a timeout past half the counter is refused"
    );
    assert_eq!(state(0), (Z_OK, ZEXT_SUPERVISION_DISARMED));
    assert_eq!(zext_supervision_start(0, MAX_TIMEOUT_TICKS), Z_OK);
    assert_eq!(state(0), (Z_OK, ZEXT_SUPERVISION_ARMED));
    assert_eq!(zext_supervision_stop(0), Z_OK);

    // ARM 8: with the hook cleared, a missed deadline still expires the checkpoint and leaves the
    // node unhealthy, and the hook set before does not run; the clear dropped it, once.
    assert_eq!(seen.drops.load(Ordering::SeqCst), 0);
    // SAFETY: a null hook clears.
    unsafe {
        assert_eq!(zext_supervision_set_callback(std::ptr::null_mut()), Z_OK);
    }
    assert_eq!(seen.drops.load(Ordering::SeqCst), 1);
    assert_eq!(zext_supervision_start(0, 100), Z_OK);
    wz_host_sync::sleep_ms(250);
    assert_eq!(zext_supervision_check(), Z_OK);
    assert_eq!(state(0), (Z_OK, ZEXT_SUPERVISION_EXPIRED));
    assert_eq!(healthy(), (Z_OK, false));
    assert_eq!(
        seen.calls.load(Ordering::SeqCst),
        1,
        "a cleared hook does not run"
    );
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The node's supervisor driven through the C doors (the deadline the application feeds, an
//! instrument of the observation plane).
//!
//! In a process of their own, because the supervisor is the process's: the arms of the first test
//! run in order against it, and each other test leaves no checkpoint supervised and no callback set.
//! They run in a simulation of the model checker (`wz_host_sync::model`), whose
//! clock is the one the supervisor reads and moves only where the test sleeps: a deadline of
//! 100 ms is missed by a sleep of 250 ms and by nothing else, however long the host keeps the
//! test's thread between two doors.
//!
//! The build keeps the default policy, `latch`; the `rearm` policy is the unit test of
//! `wz-session-core`, which names both values.

#![cfg(all(feature = "supervision", feature = "model"))]

use wz_test_panics as _;

use std::cell::Cell;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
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
    // The next test starts with no checkpoint supervised.
    assert_eq!(zext_supervision_stop(0), Z_OK);
}

/// What a test's callback saw and does.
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
        assert_eq!(set(&mut tallied(next.as_ref())), Z_OK);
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

fn tallied(tally: &Tally) -> zext_owned_closure_supervision_t {
    let mut owned = zext_owned_closure_supervision_t {
        context: null_mut(),
        call: None,
        drop: None,
    };
    let context = tally as *const Tally as *mut c_void;
    // SAFETY: a local closure the constructor fills.
    let rc =
        unsafe { zext_closure_supervision(&mut owned, Some(on_expiry), Some(on_drop), context) };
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

/// Have `checkpoint` miss a deadline of a millisecond on the simulation's clock, and be looked at.
fn expire(checkpoint: u8) {
    assert_eq!(zext_supervision_start(checkpoint, 1), Z_OK);
    wz_host_sync::sleep_ms(1);
    assert_eq!(zext_supervision_check(), Z_OK);
    assert_eq!(state(checkpoint), (Z_OK, ZEXT_SUPERVISION_EXPIRED));
    assert_eq!(zext_supervision_stop(checkpoint), Z_OK);
}

/// The callback set is called with the checkpoint and the bytes filled; the closure is taken, and
/// a replacement while no call runs drops the old one at once, as a clear drops the last. Turned
/// red by a closure left with its owner, or by a drop run twice or not at all.
#[test]
fn a_callback_replaced_while_idle_is_dropped_at_once_and_null_clears() {
    wz_host_sync::model::simulate(|| {
        let (first, second) = (Tally::default(), Tally::default());
        let mut owned = tallied(&first);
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
        assert_eq!(set(&mut tallied(&second)), Z_OK);
        assert_eq!(first.drops.get(), 1, "the replaced one is dropped at once");
        expire(0);
        assert_eq!((first.calls.get(), second.calls.get()), (1, 1));
        assert_eq!(clear(), Z_OK);
        assert_eq!(second.drops.get(), 1, "a clear drops the callback");
        expire(0);
        assert_eq!(second.calls.get(), 1, "no callback runs once it is cleared");
        assert_eq!(clear(), Z_OK, "clearing none is not an error");
    });
}

/// A closure with no call clears the callback, and its drop runs at once.
#[test]
fn a_closure_with_no_call_clears_the_callback_and_is_dropped() {
    wz_host_sync::model::simulate(|| {
        let (set_first, empty) = (Tally::default(), Tally::default());
        assert_eq!(set(&mut tallied(&set_first)), Z_OK);
        let mut owned = tallied(&empty);
        owned.call = None;
        assert_eq!(set(&mut owned), Z_OK);
        assert_eq!((set_first.drops.get(), empty.drops.get()), (1, 1));
        expire(1);
        assert_eq!((set_first.calls.get(), empty.calls.get()), (0, 0));
    });
}

/// From inside its own call a callback may be replaced as often as the program likes, and
/// cleared: neither is refused, the one being called is dropped when its call has returned and
/// not before, and one that never was called is dropped as it is replaced. Turned red by a
/// replacement refused, waited for, or dropped inside the call it ends.
#[test]
fn a_callback_replaced_and_cleared_from_its_own_call_is_dropped_after_it() {
    wz_host_sync::model::simulate(|| {
        let (outer, between, last) = (Tally::default(), Tally::default(), Tally::default());
        outer.then.set(Some(
            [&between, &last].map(core::ptr::NonNull::<Tally>::from),
        ));
        last.clears.set(true);
        assert_eq!(set(&mut tallied(&outer)), Z_OK);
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
    });
}

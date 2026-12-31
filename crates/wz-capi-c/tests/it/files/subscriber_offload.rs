// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A subscriber whose callback runs off the receive path, through the `wz_capi_c_*offload*`
//! doors, driven as a C program would drive them.
//!
//! The session is a peer with no link, so every sample is one the session puts to itself: that
//! delivery runs inside `z_put`, on the calling thread (`local_delivery_thread`), which is what a
//! plain subscriber in the same session shows here as the control. An offloaded one must not run
//! there, and must not hold the put while its callback is busy.
//!
//! What a lane's thread did is waited for by its own word (`Ctx`), never by the clock, and a lane
//! held is let go by the test, so a run's verdict is the same however slow the machine.

// A session that delivers its own puts to its own subscribers: the engine's does under
// `local-subscriber`.
#![cfg(all(
    feature = "rx-callback-offload",
    feature = "peer",
    feature = "local-subscriber"
))]

use crate::opened::Opened;
use std::ffi::{c_void, CString};
use std::sync::{Condvar, Mutex};
use std::thread::ThreadId;

use wz_capi_c::abi::{
    z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_moved_config_t,
    z_moved_subscriber_t, z_owned_bytes_t, z_owned_closure_sample_t, z_owned_config_t,
    z_owned_session_t, z_owned_subscriber_t, z_view_keyexpr_t,
};
use wz_capi_c::bytes::{z_bytes_copy_from_buf, z_bytes_len};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::offload::{
    wz_capi_c_declare_subscriber_offloaded, wz_capi_c_offload_counts_t,
    wz_capi_c_offload_options_default, wz_capi_c_offload_options_t,
    wz_capi_c_subscriber_get_offload_counts, WZ_CAPI_C_OVERLOAD_BLOCK, WZ_CAPI_C_OVERLOAD_BUILD,
    WZ_CAPI_C_OVERLOAD_KEEP_LATEST, WZ_CAPI_C_OVERLOAD_REJECT,
};
use wz_capi_c::put::z_put;
use wz_capi_c::result::{ZResult, WZ_CAPI_C_E_UNSUPPORTED, Z_EINVAL, Z_EUNAVAILABLE, Z_OK};
use wz_capi_c::sample::z_sample_payload;
use wz_capi_c::session::{z_close, z_open, z_session_loan, z_session_loan_mut};
use wz_capi_c::sub::{
    z_closure_sample, z_declare_subscriber, z_internal_subscriber_check, z_subscriber_loan,
    z_undeclare_subscriber,
};

/// What a callback saw and how it was told to behave. Leaked for the test's life: the library
/// may call it until the C `drop(context)` has run, which the tests wait for.
struct Ctx {
    /// The first call waits until the lane is released, so a lane fills behind it. One made on
    /// the test's own thread does not: nobody would let it go.
    hold_first: bool,
    test: ThreadId,
    told: Mutex<Told>,
    changed: Condvar,
}

#[derive(Default)]
struct Told {
    /// The number each sample carries (its payload's length less one) and the thread it ran on.
    seen: Vec<(usize, ThreadId)>,
    released: bool,
    drops: usize,
}

impl Ctx {
    /// Waits until what was told is `enough`, for as long as that takes.
    fn wait_until(&self, enough: impl Fn(&Told) -> bool) {
        let told = self.told.lock().unwrap();
        drop(self.changed.wait_while(told, |told| !enough(told)).unwrap());
    }

    fn tell<R>(&self, change: impl FnOnce(&mut Told) -> R) -> R {
        let out = change(&mut self.told.lock().unwrap());
        self.changed.notify_all();
        out
    }

    fn seen(&self) -> Vec<(usize, ThreadId)> {
        self.told.lock().unwrap().seen.clone()
    }

    fn numbers(&self) -> Vec<usize> {
        self.seen().into_iter().map(|(n, _)| n).collect()
    }

    fn drops(&self) -> usize {
        self.told.lock().unwrap().drops
    }
}

/// Lets a held lane go when the test lets go of it, on a failed assertion too: a session that
/// closes waits for its lanes, and one still held would never end.
struct Held(&'static Ctx);

impl Held {
    fn release(self) {}
}

impl Drop for Held {
    fn drop(&mut self) {
        self.0.tell(|told| told.released = true);
    }
}

fn new_ctx(hold_first: bool) -> &'static Ctx {
    Box::leak(Box::new(Ctx {
        hold_first,
        test: std::thread::current().id(),
        told: Mutex::default(),
        changed: Condvar::new(),
    }))
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const Ctx);
    let n = z_bytes_len(z_sample_payload(sample)).saturating_sub(1);
    let first = ctx.tell(|told| {
        told.seen.push((n, std::thread::current().id()));
        told.seen.len() == 1
    });
    if first && ctx.hold_first && std::thread::current().id() != ctx.test {
        ctx.wait_until(|told| told.released);
    }
}

unsafe extern "C" fn on_drop(ctx: *mut c_void) {
    (*(ctx as *const Ctx)).tell(|told| told.drops += 1);
}

unsafe fn closure_of(ctx: &'static Ctx) -> z_owned_closure_sample_t {
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(
        &mut closure,
        Some(on_sample),
        Some(on_drop),
        ctx as *const Ctx as *mut c_void,
    );
    closure
}

unsafe fn open_peer() -> Opened {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in [
        ("scouting/multicast/enabled", "false"),
        ("mode", "\"peer\""),
    ] {
        let key = CString::new(key).unwrap();
        let value = CString::new(value).unwrap();
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(
            &mut session,
            (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            std::ptr::null(),
        ),
        Z_OK
    );
    Opened::new(session)
}

unsafe fn close_session(mut session: Opened) {
    let _ = z_close(z_session_loan_mut(&mut *session), std::ptr::null_mut());
    drop(session);
}

/// Declare an offloaded subscriber on `key`; `overload` `None` passes NULL for the statement.
unsafe fn declare_offloaded(
    session: &z_owned_session_t,
    key: &str,
    ctx: &'static Ctx,
    overload: Option<u8>,
) -> (ZResult, z_owned_subscriber_t) {
    let statement = overload.map(|overload| wz_capi_c_offload_options_t {
        overload,
        ..Default::default()
    });
    declare_stated(session, key, ctx, statement)
}

/// [`declare_offloaded`], with the statement as a struct; `None` passes NULL.
unsafe fn declare_stated(
    session: &z_owned_session_t,
    key: &str,
    ctx: &'static Ctx,
    statement: Option<wz_capi_c_offload_options_t>,
) -> (ZResult, z_owned_subscriber_t) {
    let mut sub: z_owned_subscriber_t = std::mem::zeroed();
    let mut closure = closure_of(ctx);
    let ke = CString::new(key).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    let rc = wz_capi_c_declare_subscriber_offloaded(
        z_session_loan(session),
        &mut sub,
        z_view_keyexpr_loan(&view),
        (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
        std::ptr::null_mut(),
        statement.as_ref().map_or(std::ptr::null(), |s| {
            s as *const wz_capi_c_offload_options_t
        }),
    );
    (rc, sub)
}

unsafe fn declare_plain(
    session: &z_owned_session_t,
    key: &str,
    ctx: &'static Ctx,
) -> z_owned_subscriber_t {
    let mut sub: z_owned_subscriber_t = std::mem::zeroed();
    let mut closure = closure_of(ctx);
    let ke = CString::new(key).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut sub,
            z_view_keyexpr_loan(&view),
            (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    sub
}

/// Put sample `n` on `key`: a payload of `n + 1` bytes, so the callback reads `n` off its length.
unsafe fn put_n(session: &z_owned_session_t, key: &str, n: usize) {
    let ke = CString::new(key).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    let body = vec![b'x'; n + 1];
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_buf(&mut payload, body.as_ptr(), body.len()),
        Z_OK
    );
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&view),
            (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
}

unsafe fn stats_of(sub: &z_owned_subscriber_t) -> wz_capi_c_offload_counts_t {
    let mut out = wz_capi_c_offload_counts_t::default();
    assert_eq!(
        wz_capi_c_subscriber_get_offload_counts(z_subscriber_loan(sub), &mut out),
        Z_OK
    );
    out
}

unsafe fn undeclare(mut sub: z_owned_subscriber_t) {
    assert_eq!(
        z_undeclare_subscriber(
            (&mut sub as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
        ),
        Z_OK
    );
}

/// The control runs inline: a plain subscriber's callback has run on this thread when `z_put`
/// returns. The offloaded one runs elsewhere, and while it is still busy with the sample the put
/// has already returned.
#[test]
fn an_offloaded_callback_runs_off_the_putting_thread_while_a_plain_one_runs_inline() {
    const KEY: &str = "wz/offload/thread";
    // SAFETY: a fresh session owned by this test until it is closed.
    let session = unsafe { open_peer() };
    let plain = new_ctx(false);
    let lane = new_ctx(true);
    let held = Held(lane);
    // SAFETY: the session is live.
    let (rc, offloaded) =
        unsafe { declare_offloaded(&session, KEY, lane, Some(WZ_CAPI_C_OVERLOAD_REJECT)) };
    assert_eq!(rc, Z_OK);
    let plain_sub = unsafe { declare_plain(&session, KEY, plain) };

    // SAFETY: the session is live.
    unsafe { put_n(&session, KEY, 0) };
    let here = std::thread::current().id();
    assert_eq!(
        plain.seen(),
        vec![(0, here)],
        "the control runs inside the put"
    );

    // Released only below, so the put returned while the callback was still busy.
    lane.wait_until(|told| !told.seen.is_empty());
    let lane_seen = lane.seen();
    assert_eq!(lane_seen.len(), 1);
    assert_ne!(
        lane_seen[0].1, here,
        "an offloaded callback ran on the putting thread"
    );
    held.release();

    // SAFETY: both subscribers and the session are live and owned here.
    unsafe {
        undeclare(offloaded);
        undeclare(plain_sub);
        close_session(session);
    }
}

/// Under `reject`, a lane whose callback is busy with the first sample holds what its event limit
/// allows, the busy one included, refuses the rest and counts each refusal as a loss; the samples
/// it held are then delivered in the order they were put.
#[test]
fn reject_refuses_what_the_lane_cannot_hold_and_counts_it() {
    const KEY: &str = "wz/offload/reject";
    // SAFETY: a fresh session owned by this test until it is closed.
    let session = unsafe { open_peer() };
    let ctx = new_ctx(true);
    let held = Held(ctx);
    // SAFETY: the session is live.
    let (rc, sub) =
        unsafe { declare_offloaded(&session, KEY, ctx, Some(WZ_CAPI_C_OVERLOAD_REJECT)) };
    assert_eq!(rc, Z_OK);
    // SAFETY: the session and the subscriber are live.
    unsafe { put_n(&session, KEY, 0) };
    ctx.wait_until(|told| !told.seen.is_empty());
    let events = unsafe { stats_of(&sub) }.event_capacity as usize;
    assert!(events >= 1);
    let extra = 3;
    for n in 1..events + extra {
        // SAFETY: as above.
        unsafe { put_n(&session, KEY, n) };
    }
    // SAFETY: as above.
    let full = unsafe { stats_of(&sub) };
    assert_eq!(full.refused_events_full, extra as u64);
    assert_eq!(full.queued_events, events as u64);
    assert_eq!(full.evicted, 0);
    assert_eq!(
        full.dropped_reliable + full.dropped_best_effort,
        extra as u64
    );
    assert_eq!(full.overload, WZ_CAPI_C_OVERLOAD_REJECT);

    held.release();
    ctx.wait_until(|told| told.seen.len() >= events);
    assert_eq!(ctx.numbers(), (0..events).collect::<Vec<_>>());

    // SAFETY: the subscriber and the session are live and owned here.
    unsafe {
        undeclare(sub);
        close_session(session);
    }
}

/// Under `keep-latest`, each sample past a full lane takes out the newest one waiting behind the
/// busy one, so the last sample put is delivered and the ones taken out are counted.
#[test]
fn keep_latest_takes_out_the_newest_waiting_and_delivers_the_last_put() {
    const KEY: &str = "wz/offload/keep-latest";
    // SAFETY: a fresh session owned by this test until it is closed.
    let session = unsafe { open_peer() };
    let ctx = new_ctx(true);
    let held = Held(ctx);
    // SAFETY: the session is live.
    let (rc, sub) =
        unsafe { declare_offloaded(&session, KEY, ctx, Some(WZ_CAPI_C_OVERLOAD_KEEP_LATEST)) };
    assert_eq!(rc, Z_OK);
    // SAFETY: the session and the subscriber are live.
    unsafe { put_n(&session, KEY, 0) };
    ctx.wait_until(|told| !told.seen.is_empty());
    let events = unsafe { stats_of(&sub) }.event_capacity as usize;
    let extra = 3;
    let last = events + extra - 1;
    for n in 1..=last {
        // SAFETY: as above.
        unsafe { put_n(&session, KEY, n) };
    }
    // SAFETY: as above.
    let full = unsafe { stats_of(&sub) };
    assert_eq!(full.evicted, extra as u64);
    assert_eq!(full.refused_events_full, 0);
    assert_eq!(full.queued_events, events as u64);
    assert_eq!(full.overload, WZ_CAPI_C_OVERLOAD_KEEP_LATEST);

    held.release();
    ctx.wait_until(|told| told.seen.len() >= events);
    let seen = ctx.numbers();
    assert_eq!(seen.len(), events);
    assert_eq!(seen.last(), Some(&last));
    assert_eq!(seen[..events - 1], (0..events - 1).collect::<Vec<_>>()[..]);

    // SAFETY: the subscriber and the session are live and owned here.
    unsafe {
        undeclare(sub);
        close_session(session);
    }
}

/// `block` is refused: nothing is declared, the subscriber is a gravestone and the C closure is
/// dropped once. Asking for the build's policy by name is refused the same way exactly when that
/// policy is `block`, and taken as that policy otherwise.
#[test]
fn block_is_refused_and_the_callback_is_dropped_once() {
    const KEY: &str = "wz/offload/block";
    // SAFETY: a fresh session owned by this test until it is closed.
    let session = unsafe { open_peer() };
    let stated = new_ctx(false);
    // SAFETY: the session is live.
    let (rc, sub) =
        unsafe { declare_offloaded(&session, KEY, stated, Some(WZ_CAPI_C_OVERLOAD_BLOCK)) };
    assert_eq!(rc, Z_EUNAVAILABLE);
    assert!(!unsafe { z_internal_subscriber_check(&sub) });
    assert_eq!(stated.drops(), 1);

    let asked = new_ctx(false);
    // SAFETY: as above.
    let (rc, sub) =
        unsafe { declare_offloaded(&session, KEY, asked, Some(WZ_CAPI_C_OVERLOAD_BUILD)) };
    let policy = wz_session_core::policy::SubscriberOverload::default();
    if policy == wz_session_core::policy::SubscriberOverload::Block {
        assert_eq!(rc, Z_EUNAVAILABLE);
        assert!(!unsafe { z_internal_subscriber_check(&sub) });
        assert_eq!(asked.drops(), 1);
    } else {
        assert_eq!(rc, Z_OK);
        // SAFETY: the subscriber is live.
        let overload = unsafe { stats_of(&sub) }.overload;
        assert_ne!(overload, WZ_CAPI_C_OVERLOAD_BLOCK);
        // SAFETY: the subscriber is live and owned here.
        unsafe { undeclare(sub) };
    }

    // SAFETY: the session is live and owned here.
    unsafe { close_session(session) };
}

/// A declaration that states nothing (NULL, or the `_default` statement) takes `reject` in every
/// build, the build whose policy is `block` among them, and is declared.
#[test]
fn a_declaration_that_states_nothing_takes_reject() {
    const KEY: &str = "wz/offload/unstated";
    // SAFETY: a fresh session owned by this test until it is closed.
    let session = unsafe { open_peer() };
    let mut defaults = wz_capi_c_offload_options_t {
        overload: 9,
        ..Default::default()
    };
    // SAFETY: a live local.
    unsafe { wz_capi_c_offload_options_default(&mut defaults) };
    for statement in [None, Some(defaults.overload)] {
        let ctx = new_ctx(false);
        // SAFETY: the session is live.
        let (rc, sub) = unsafe { declare_offloaded(&session, KEY, ctx, statement) };
        assert_eq!(rc, Z_OK, "statement {statement:?}");
        // SAFETY: the subscriber is live.
        assert_eq!(
            unsafe { stats_of(&sub) }.overload,
            WZ_CAPI_C_OVERLOAD_REJECT
        );
        // SAFETY: the session and the subscriber are live.
        unsafe { put_n(&session, KEY, 2) };
        ctx.wait_until(|told| !told.seen.is_empty());
        assert_eq!(ctx.numbers(), [2]);
        // SAFETY: the subscriber is live and owned here.
        unsafe { undeclare(sub) };
    }
    // SAFETY: the session is live and owned here.
    unsafe { close_session(session) };
}

/// A statement that names no answer is `Z_EINVAL`, with the closure consumed.
#[test]
fn a_value_that_names_no_answer_is_invalid() {
    // SAFETY: a fresh session owned by this test until it is closed.
    let session = unsafe { open_peer() };
    let ctx = new_ctx(false);
    // SAFETY: the session is live.
    let (rc, sub) = unsafe {
        declare_offloaded(
            &session,
            "wz/offload/invalid",
            ctx,
            Some(WZ_CAPI_C_OVERLOAD_KEEP_LATEST + 1),
        )
    };
    assert_eq!(rc, Z_EINVAL);
    assert!(!unsafe { z_internal_subscriber_check(&sub) });
    assert_eq!(ctx.drops(), 1);
    // SAFETY: the session is live and owned here.
    unsafe { close_session(session) };
}

/// A statement the program sized wrong, or with a byte set that names no field, is refused with the
/// closure consumed and nothing declared; the lane's snapshot is written no further than the
/// program's struct. Turned red by a refusal that leaves the closure the program's, or a snapshot
/// written as this build's struct whatever the program's size.
#[test]
fn the_statement_and_the_snapshot_are_the_programs_size() {
    const KEY: &str = "wz/offload/sized";
    // SAFETY: a fresh session owned by this test until it is closed.
    let session = unsafe { open_peer() };
    let whole = wz_capi_c_offload_options_t::default();
    let mut reserved = whole;
    reserved.reserved[0] = 1;
    let mut short = whole;
    short.struct_size -= 1;
    for (statement, refused) in [(reserved, WZ_CAPI_C_E_UNSUPPORTED), (short, Z_EINVAL)] {
        let ctx = new_ctx(false);
        // SAFETY: the session is live.
        let (rc, sub) = unsafe { declare_stated(&session, KEY, ctx, Some(statement)) };
        assert_eq!(rc, refused);
        // SAFETY: a local subscriber slot.
        assert!(!unsafe { z_internal_subscriber_check(&sub) });
        assert_eq!(ctx.drops(), 1, "the closure is consumed");
    }
    // SAFETY: the session is live.
    let (rc, sub) = unsafe { declare_stated(&session, KEY, new_ctx(false), Some(whole)) };
    assert_eq!(rc, Z_OK);
    let untouched = wz_capi_c_offload_counts_t {
        struct_size: whole.struct_size,
        queued_events: 77,
        ..Default::default()
    };
    let mut out = untouched;
    // SAFETY: the subscriber is live, and `out` holds more bytes than its `struct_size`.
    let rc = unsafe { wz_capi_c_subscriber_get_offload_counts(z_subscriber_loan(&sub), &mut out) };
    assert_eq!((rc, out), (Z_EINVAL, untouched), "short of the base");
    // The program's struct has a field after this build's.
    let mut longer = [wz_capi_c_offload_counts_t::default(), untouched];
    longer[0].struct_size += 8;
    let after = longer[1];
    // SAFETY: the subscriber is live, and the array holds the bytes its first struct declares.
    let rc = unsafe {
        wz_capi_c_subscriber_get_offload_counts(z_subscriber_loan(&sub), longer.as_mut_ptr())
    };
    assert_eq!(rc, Z_OK);
    assert_eq!(
        longer[0].struct_size,
        core::mem::size_of::<wz_capi_c_offload_counts_t>(),
        "the bytes written"
    );
    assert_eq!(longer[1], after, "the program's bytes are its own");
    // SAFETY: the subscriber and the session are live and owned here.
    unsafe {
        undeclare(sub);
        close_session(session);
    }
}

/// A subscriber declared by `z_declare_subscriber` has no lane, and its stats are refused
/// without writing the output.
#[test]
fn a_plain_subscriber_has_no_lane_to_read() {
    // SAFETY: a fresh session owned by this test until it is closed.
    let session = unsafe { open_peer() };
    let ctx = new_ctx(false);
    // SAFETY: the session is live.
    let sub = unsafe { declare_plain(&session, "wz/offload/plain", ctx) };
    let mut out = wz_capi_c_offload_counts_t {
        queued_events: 77,
        ..Default::default()
    };
    // SAFETY: the subscriber is live.
    let rc = unsafe { wz_capi_c_subscriber_get_offload_counts(z_subscriber_loan(&sub), &mut out) };
    assert_eq!(rc, Z_EINVAL);
    assert_eq!(out.queued_events, 77);
    // SAFETY: the subscriber and the session are live and owned here.
    unsafe {
        undeclare(sub);
        close_session(session);
    }
}

/// Undeclaring an offloaded subscriber stops its lane and runs the C `drop(context)` once, after
/// which a put reaches no callback.
#[test]
fn undeclaring_stops_the_lane_and_drops_the_callback_once() {
    const KEY: &str = "wz/offload/undeclare";
    // SAFETY: a fresh session owned by this test until it is closed.
    let session = unsafe { open_peer() };
    let ctx = new_ctx(false);
    // SAFETY: the session is live.
    let (rc, sub) =
        unsafe { declare_offloaded(&session, KEY, ctx, Some(WZ_CAPI_C_OVERLOAD_REJECT)) };
    assert_eq!(rc, Z_OK);
    // SAFETY: the session and the subscriber are live.
    unsafe { put_n(&session, KEY, 4) };
    ctx.wait_until(|told| !told.seen.is_empty());
    // SAFETY: the subscriber is live and owned here.
    unsafe { undeclare(sub) };
    ctx.wait_until(|told| told.drops > 0);
    // SAFETY: the session is live.
    unsafe { put_n(&session, KEY, 5) };
    // SAFETY: the session is live and owned here; its close ends every lane it ran.
    unsafe { close_session(session) };
    assert_eq!(ctx.numbers(), [4]);
    assert_eq!(ctx.drops(), 1);
}

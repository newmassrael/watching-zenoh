// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What ends a GET of the pico ABI, answered over the wire.
//!
//! Drives the exported `z_get` / `z_closure_reply` C ABI against a second
//! session of this library that declares a queryable, the mirror of
//! `queryable_roundtrip.rs`. It exercises the wire (`Request(Query)` -> the far
//! end's queryable -> `Response(Reply)` -> C callback). The far end holds a query
//! unanswered by keeping it (`z_query_clone`): a kept query holds its
//! `ResponseFinal` until it is let go, so a get to it is in flight with its face
//! up for as long as the test wants.
//!
//! ## What these tests are really guarding
//!
//! The get plane's hard part is not the happy path — it is COMPLETION. pico
//! signals a get's end by running the reply closure's `drop(context)` exactly
//! once, and there are five independent ways a get can end: a real
//! `ResponseFinal`, a timeout, the peer's face dying, `z_close`, and having no
//! peer at all. Each test below fixes one of those paths against the designs
//! that would break it:
//!
//! - [`c_get_completes_at_its_timeout_when_the_peer_never_finals`] — the get
//!   ends on its own deadline, in the turn the program's time passes it.
//! - [`c_dialed_get_completes_at_its_timeout_when_the_peer_never_finals`] — the
//!   same gate for the `connect` role.
//! - [`c_get_completes_once_when_the_face_dies_mid_flight`] — a face lost
//!   mid-flight: the get ends promptly where its legs are kept by face, and at
//!   its deadline where its Finals are counted, never twice and never not at all.
//! - [`c_close_completes_an_in_flight_get`] — the fifth way a get ends: the
//!   close, which no face of the session reaches by itself.
//! - [`c_get_with_no_peer_completes_immediately_without_a_reply`] — the
//!   zero-faces path, which must not wait for a deadline.
//! - [`c_get_fans_every_face_and_completes_once`] — the fan, which completes
//!   once however many faces answer.
//!
//! The times below are the program's: every bound is a count of turns, so it
//! separates the mechanisms exactly, a loaded machine notwithstanding. When a
//! session that a read task drives wakes for a get's deadline is a question of
//! that thread's wait, asked under the model checker in `model_sessions.rs`.
//!
//! `timeout_ms == 0` → `Z_GET_TIMEOUT_DEFAULT` is pinned by a unit test
//! (`get::tests::timeout_zero_means_picos_default_not_wzs_never_expires`) rather
//! than here: it is a pure mapping.
//!
//! A per-face `query()` erroring AT ISSUE is deliberately NOT given a test of
//! its own. Forcing one needs a face caught mid-teardown; it ends the get as face
//! death does, which `c_get_completes_once_when_the_face_dies_mid_flight`
//! pins.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_closure_query, z_closure_query_move,
    z_closure_reply, z_closure_reply_move, z_config_default, z_declare_queryable, z_get,
    z_get_options_default, z_get_options_t, z_loaned_bytes_t, z_loaned_query_t, z_loaned_reply_t,
    z_owned_closure_query_t, z_owned_closure_reply_t, z_owned_config_t, z_owned_query_t,
    z_owned_queryable_t, z_owned_slice_t, z_query_clone, z_query_consolidation_none, z_query_drop,
    z_query_keyexpr, z_query_move, z_query_reply, z_queryable_move, z_reply_is_ok, z_reply_ok,
    z_sample_kind, z_sample_payload, z_session_loan, z_slice_data, z_slice_drop, z_slice_len,
    z_slice_loan, z_slice_move, z_undeclare_queryable, Z_OK, Z_SAMPLE_KIND_PUT,
};

use crate::streams::Streams;
use crate::world::{Node, World};

const KEYEXPR: &str = "demo/g";

/// World time past a declaration by which the other session holds it: a few turns.
const DECLARED_MS: u64 = 100;

/// The deadline of the get a face dies under: far beyond the turn a link's close is seen in.
const GET_TIMEOUT_MS: u64 = 30_000;

// --- the C side ------------------------------------------------------------

/// Context the C reply callback writes into. `completions` is counted by the
/// closure's DROP — which is pico's get-completion signal, and the thing most of
/// this file is about.
struct RCtx {
    replies: Arc<Mutex<Vec<String>>>,
    completions: Arc<AtomicUsize>,
    /// Failures seen INSIDE the callback. Recorded, not asserted — see
    /// [`on_reply`].
    errors: Arc<Mutex<Vec<String>>>,
}

/// The C reply callback: read the reply exactly the pico way —
/// `z_reply_is_ok` → `z_reply_ok` → `z_sample_payload` → `z_bytes_to_slice` →
/// `z_slice_data`/`z_slice_len`, the chain a subscriber reads a sample with.
///
/// Failures are RECORDED rather than asserted. A panic here would unwind into
/// the library's `catch_unwind` around the callback (which exists because
/// unwinding across the `extern "C"` boundary is UB and would tear down the
/// session's step), so an assert would be SWALLOWED and the test would report the indistinguishable
/// "no reply arrived" instead of the real cause. The test body asserts on
/// `errors` after the fact, where a failure is actually visible.
unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const RCtx);
    let fail = |msg: &str| ctx.errors.lock().unwrap().push(msg.to_owned());

    if !z_reply_is_ok(reply) {
        fail("z_reply_is_ok was false: the far end's queryable answers with a data reply");
        return;
    }
    let sample = z_reply_ok(reply);
    if sample.is_null() {
        fail("z_reply_ok returned null for an ok reply");
        return;
    }
    if z_sample_kind(sample) != Z_SAMPLE_KIND_PUT {
        fail("z_sample_kind must report PUT for a keyed answer");
        return;
    }
    let payload: *const z_loaned_bytes_t = z_sample_payload(sample);
    if payload.is_null() {
        fail("z_sample_payload returned null for a Put reply");
        return;
    }
    // Copy the bytes out DURING the call — the borrow is callback-scoped.
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if z_bytes_to_slice(payload, &mut slice) != Z_OK {
        fail("z_bytes_to_slice failed on the reply payload");
        return;
    }
    let loaned = z_slice_loan(&slice);
    let data = z_slice_data(loaned);
    if data.is_null() {
        fail("z_slice_data returned null");
        z_slice_drop(z_slice_move(&mut slice));
        return;
    }
    let bytes = std::slice::from_raw_parts(data, z_slice_len(loaned)).to_vec();
    z_slice_drop(z_slice_move(&mut slice));
    ctx.replies
        .lock()
        .unwrap()
        .push(String::from_utf8_lossy(&bytes).into_owned());
}

/// The C drop callback — pico's GET COMPLETION signal. Counts the get's end
/// and frees the context.
unsafe extern "C" fn on_reply_drop(ctx: *mut c_void) {
    {
        let ctx = &*(ctx as *const RCtx);
        ctx.completions.fetch_add(1, Ordering::SeqCst);
    }
    drop(Box::from_raw(ctx as *const RCtx as *mut RCtx));
}

/// One observation of a C get: what it received and whether it completed.
#[derive(Clone)]
struct GetProbe {
    replies: Arc<Mutex<Vec<String>>>,
    completions: Arc<AtomicUsize>,
    errors: Arc<Mutex<Vec<String>>>,
}

impl GetProbe {
    fn new() -> Self {
        Self {
            replies: Arc::new(Mutex::new(Vec::new())),
            completions: Arc::new(AtomicUsize::new(0)),
            errors: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn is_complete(&self) -> bool {
        self.completions.load(Ordering::SeqCst) > 0
    }

    fn replies(&self) -> Vec<String> {
        self.replies.lock().unwrap().clone()
    }

    /// Panic if the reply callback recorded a failure. Called by every test
    /// before its own assertions, so a marshalling bug reports ITSELF instead
    /// of masquerading as "no reply arrived".
    fn assert_no_callback_errors(&self) {
        let errors = self.errors.lock().unwrap();
        assert!(errors.is_empty(), "the C reply callback failed: {errors:?}");
    }

    /// Turn `world` until the get completes, and give the program's time it took from
    /// `issued_at_ms`, read at the turn it was seen complete. A get that never completes is a
    /// stall of the world, so a regression FAILS rather than hangs.
    fn await_completion(&self, world: &World, issued_at_ms: u64) -> u64 {
        world.until("the get to complete", || self.is_complete());
        world.now_ms() - issued_at_ms
    }
}

/// Issue one C `z_get`, wired to a fresh [`GetProbe`].
///
/// # Safety
/// `zs` must be a live loaned session.
unsafe fn issue_get(zs: *const wz_capi_pico::z_loaned_session_t, timeout_ms: u64) -> GetProbe {
    let (rc, probe) = issue_get_returning(zs, timeout_ms);
    assert_eq!(rc, Z_OK);
    probe
}

/// [`issue_get`] that hands back the return code of `z_get` instead of asserting it, for the one
/// caller that asks a session that no longer takes queries.
///
/// # Safety
/// `zs` must be a live loaned session.
unsafe fn issue_get_returning(
    zs: *const wz_capi_pico::z_loaned_session_t,
    timeout_ms: u64,
) -> (i8, GetProbe) {
    let probe = GetProbe::new();
    let ctx = Box::into_raw(Box::new(RCtx {
        replies: probe.replies.clone(),
        completions: probe.completions.clone(),
        errors: probe.errors.clone(),
    })) as *mut c_void;

    let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(&mut closure, Some(on_reply), Some(on_reply_drop), ctx),
        Z_OK
    );

    let ke_str = std::ffi::CString::new(KEYEXPR).unwrap();
    let mut ke: wz_capi_pico::z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(
        wz_capi_pico::z_view_keyexpr_from_str(&mut ke, ke_str.as_ptr()),
        Z_OK
    );

    let mut opts: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut opts);
    // Every far end answers on the queried key, and pico's default consolidation keeps one reply
    // of each key: a get across two faces would be handed one reply of the two made for it.
    opts.consolidation = z_query_consolidation_none();
    opts.timeout_ms = timeout_ms;

    let rc = z_get(
        zs,
        wz_capi_pico::z_view_keyexpr_loan(&ke),
        std::ptr::null(),
        z_closure_reply_move(&mut closure),
        &mut opts,
    );
    (rc, probe)
}

/// pico `_Z_ERR_SESSION_CLOSED` (`utils/result.h`), what `z_get` answers on a closed session.
const Z_ERR_SESSION_CLOSED: i8 = -73;

// --- the far end ----------------------------------------------------------

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// The far end's queryable: it answers `answer` until it is told to go silent, and from then on
/// keeps every query it is asked without answering it. A kept query holds its `ResponseFinal`
/// until it is let go, so the get that asked it stays in flight with its face up: the only way to
/// test the TIMEOUT, since a closed link would end the get through face death instead, passing for
/// the wrong reason.
struct Responder {
    answer: std::ffi::CString,
    silent: AtomicBool,
    kept: Mutex<Vec<z_owned_query_t>>,
}

/// The far end's query callback. Runs in the far end's step.
unsafe extern "C" fn on_far_query(query: *const z_loaned_query_t, ctx: *mut c_void) {
    let responder = &*(ctx as *const Responder);
    if responder.silent.load(Ordering::SeqCst) {
        let mut copy: z_owned_query_t = std::mem::zeroed();
        if z_query_clone(&mut copy, query) == Z_OK {
            responder.kept.lock().unwrap().push(copy);
        }
        return;
    }
    let mut payload = std::mem::zeroed();
    if z_bytes_copy_from_str(&mut payload, responder.answer.as_ptr()) == Z_OK {
        let _ = z_query_reply(
            query,
            z_query_keyexpr(query),
            z_bytes_move(&mut payload),
            std::ptr::null(),
        );
    }
}

/// How the far end reaches the C session under test.
#[derive(Clone, Copy)]
enum Reach {
    /// It dials the C listener.
    Dial,
    /// It listens, and the C session dials it.
    Listen,
}

/// A session of this library at the far end of the C session under test, with a queryable over
/// its [`Responder`].
struct FarEnd {
    session: Node,
    queryable: z_owned_queryable_t,
    responder: Box<Responder>,
}

impl FarEnd {
    /// The far end, reaching the C session as `reach` says, its queryable declared. A dialling
    /// far end returns with its link up.
    ///
    /// # Safety
    /// For [`Reach::Dial`], a session of `world` listens on the streams.
    #[cfg(feature = "link-tcp")]
    unsafe fn open(world: &World, streams: &Arc<Streams>, reach: Reach, answer: &str) -> Self {
        let responder = Box::new(Responder {
            answer: std::ffi::CString::new(answer).unwrap(),
            silent: AtomicBool::new(false),
            kept: Mutex::new(Vec::new()),
        });
        let session = match reach {
            Reach::Dial => {
                let session = streams.open_dialling(world, &mut config());
                world.until("the far end's link to come up", || {
                    world.faces_up(&session) > 0
                });
                session
            }
            Reach::Listen => streams.open_listening(world, &mut config()),
        };
        let mut closure: z_owned_closure_query_t = std::mem::zeroed();
        assert_eq!(
            z_closure_query(
                &mut closure,
                Some(on_far_query),
                None,
                &*responder as *const Responder as *mut c_void
            ),
            Z_OK
        );
        let ke_str = std::ffi::CString::new(KEYEXPR).unwrap();
        let mut ke: wz_capi_pico::z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            wz_capi_pico::z_view_keyexpr_from_str(&mut ke, ke_str.as_ptr()),
            Z_OK
        );
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*session),
                &mut queryable,
                wz_capi_pico::z_view_keyexpr_loan(&ke),
                z_closure_query_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        Self {
            session,
            queryable,
            responder,
        }
    }

    /// Keep every query from now on, unanswered.
    fn go_silent(&self) {
        self.responder.silent.store(true, Ordering::SeqCst);
    }

    /// Close the far end's session, which closes its link and takes the C side's face down.
    /// Closed first, with the kept queries still held: their Finals have no session to leave on
    /// once it is closed, so the C side's gets end by the face going down, not by a Final.
    fn die(mut self, world: &World) {
        world.close_keeping(&mut self.session);
        // SAFETY: the queryable and the kept queries were made above and are let go of once,
        // before the responder their callback reads.
        unsafe {
            let _ = z_undeclare_queryable(z_queryable_move(&mut self.queryable));
            for mut kept in self.responder.kept.lock().unwrap().drain(..) {
                z_query_drop(z_query_move(&mut kept));
            }
        }
        World::release(self.session);
    }
}

/// Wait out the far ends' declarations reaching `zs`, then ask once: the get is answered with
/// `expect` by every far end, the precondition the tests below measure against.
///
/// # Safety
/// `zs` must be a live loaned session.
unsafe fn face_up_and_answering(
    world: &World,
    zs: *const wz_capi_pico::z_loaned_session_t,
    expect: &[&str],
) {
    // A get asked before the queryable's declaration has arrived ends with nothing.
    world.for_ms(DECLARED_MS);
    let probe = issue_get(zs, 300);
    probe.await_completion(world, world.now_ms());
    let mut replies = probe.replies();
    replies.sort();
    assert_eq!(
        replies, expect,
        "the C get reaches each far end's queryable once its face is up"
    );
}

// --- tests -----------------------------------------------------------------

/// The happy path: a C `z_get` reaches the far end's queryable and its reply lands in the C
/// reply callback, followed by exactly one completion.
#[test]
fn c_get_receives_a_far_queryables_reply() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    const ANSWER: &str = "answer-to-the-c-getter";

    unsafe {
        let mut zs = streams.open_listening(&world, &mut config());
        let far = FarEnd::open(&world, &streams, Reach::Dial, ANSWER);
        face_up_and_answering(&world, z_session_loan(&*zs), &[ANSWER]);

        // The precondition holds; THIS get is the assertion.
        let issued_at = world.now_ms();
        let probe = issue_get(z_session_loan(&*zs), 3_000);
        let elapsed = probe.await_completion(&world, issued_at);

        probe.assert_no_callback_errors();
        assert_eq!(
            probe.replies(),
            vec![ANSWER.to_owned()],
            "the C reply callback must receive the far end's answer"
        );
        assert_eq!(
            probe.completions.load(Ordering::SeqCst),
            1,
            "the reply closure's drop — pico's completion signal — fires exactly once"
        );
        // A real ResponseFinal ended it, so it did NOT wait for the 3 s timeout. This is what
        // separates "the final works" from "the timeout happens to clean up after it".
        assert!(
            elapsed < 1_000,
            "a get answered by a real Final completes on the Final, not on its \
             timeout (took {elapsed} ms)"
        );

        assert_eq!(world.close_keeping(&mut zs), Z_OK);
        World::release(zs);
        far.die(&world);
    }
}

/// The C get of `zs` to a far end that has gone silent, asked with `timeout_ms`: it ends at its
/// own deadline, in the turn the program's time passes it, exactly once and with no reply.
///
/// # Safety
/// `zs` must be a live loaned session whose one face is the silent far end's.
unsafe fn completes_at_its_timeout(world: &World, zs: *const wz_capi_pico::z_loaned_session_t) {
    const TIMEOUT_MS: u64 = 500;
    let issued_at = world.now_ms();
    let probe = issue_get(zs, TIMEOUT_MS);
    let elapsed = probe.await_completion(world, issued_at);

    probe.assert_no_callback_errors();
    assert!(
        probe.replies().is_empty(),
        "a silent peer sends no reply, so the reply callback must never fire"
    );
    assert_eq!(
        probe.completions.load(Ordering::SeqCst),
        1,
        "the timeout completes the get exactly once"
    );
    // Face death or a zero-face get would complete at once, a session that never ends an
    // expired get never: the deadline, and nothing else, ends it.
    assert!(
        (TIMEOUT_MS..TIMEOUT_MS + 50).contains(&elapsed),
        "the get ends in the turns its {TIMEOUT_MS} ms TIMEOUT passes (took {elapsed} ms)"
    );
}

/// THE TIMEOUT GATE. A peer whose face is up but which never answers must not hold the get open
/// forever: the C completion fires at `timeout_ms`. A session that never ends an expired get
/// leaves the C `drop(context)` never run — the get hangs for the life of the session.
#[test]
fn c_get_completes_at_its_timeout_when_the_peer_never_finals() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    const ANSWER: &str = "answer-before-going-silent";

    unsafe {
        let mut zs = streams.open_listening(&world, &mut config());
        // The far end stays SILENT-BUT-ALIVE for the whole test, so the face stays up and only
        // the timeout can end the get.
        let far = FarEnd::open(&world, &streams, Reach::Dial, ANSWER);
        // Answered FIRST, while the peer still answers: the face is up, so the timeout below
        // cannot be a zero-faces get in disguise.
        face_up_and_answering(&world, z_session_loan(&*zs), &[ANSWER]);
        far.go_silent();

        completes_at_its_timeout(&world, z_session_loan(&*zs));

        assert_eq!(world.close_keeping(&mut zs), Z_OK);
        World::release(zs);
        far.die(&world);
    }
}

/// THE DIAL-ROLE TIMEOUT GATE — the `connect` twin of
/// [`c_get_completes_at_its_timeout_when_the_peer_never_finals`]. `connect` is the ORDINARY
/// pico get client (a `z_get` to a router), so it is pinned on its own. The far end listens and
/// keeps every query from the start, so the C dialer's face is UP and permanently unanswered.
#[test]
#[cfg(feature = "link-tcp")]
fn c_dialed_get_completes_at_its_timeout_when_the_peer_never_finals() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    unsafe {
        let far = FarEnd::open(&world, &streams, Reach::Listen, "never-sent");
        far.go_silent();
        let mut zs = streams.open_dialling(&world, &mut config());
        world.until("the C dialer's link to come up", || world.faces_up(&zs) > 0);
        // The dialer asks once the far end's queryable has reached it, so the get has a face to
        // go to and is not a zero-faces get.
        world.for_ms(DECLARED_MS);

        completes_at_its_timeout(&world, z_session_loan(&*zs));

        assert_eq!(world.close_keeping(&mut zs), Z_OK);
        World::release(zs);
        far.die(&world);
    }
}

/// A get with NO peer completes immediately and never calls the reply callback.
///
/// pico does the same — `_z_query` runs the drop handler on the CALLING thread
/// when `remaining_finals == 0` (`src/net/primitives.c:560-562`).
///
/// The `timeout_ms` here is 30 s precisely so a completion can only come from
/// the zero-faces path.
#[test]
fn c_get_with_no_peer_completes_immediately_without_a_reply() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    unsafe {
        let mut zs = streams.open_listening(&world, &mut config());

        let probe = issue_get(z_session_loan(&*zs), 30_000);
        // The completion is synchronous, so it has already happened by the time `z_get`
        // returned, with no turn in between.
        assert!(
            probe.is_complete(),
            "a get with no connected peer completes in the call, before z_get returns"
        );
        probe.assert_no_callback_errors();
        assert!(
            probe.replies().is_empty(),
            "no peer means no reply callback"
        );
        assert_eq!(probe.completions.load(Ordering::SeqCst), 1);

        assert_eq!(world.close_keeping(&mut zs), Z_OK);
        World::release(zs);
    }
}

/// A face dying mid-flight still completes the get exactly once: PROMPTLY in a build that keeps
/// a get's legs by face (`get-legs-by-face`), where the dead face's leg goes with the face, and
/// at the get's deadline in a build that counts its Finals, as zenoh-pico does, where the lost
/// face's Final is still owed and only the deadline ends the get.
///
/// The face is killed by the PEER going away (it closes its session, and with it
/// the link) — the link-loss path. Closing the LOCAL session would be a
/// different mechanism and would not take one face down at all.
#[test]
fn c_get_completes_once_when_the_face_dies_mid_flight() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    const ANSWER: &str = "answer-before-dying";

    unsafe {
        let mut zs = streams.open_listening(&world, &mut config());
        let far = FarEnd::open(&world, &streams, Reach::Dial, ANSWER);
        face_up_and_answering(&world, z_session_loan(&*zs), &[ANSWER]);

        // Silent, so the get below is genuinely IN FLIGHT (unanswered) when the face dies —
        // otherwise the peer would just answer it and the test would prove nothing.
        far.go_silent();

        // A 30 s timeout: far beyond the bound below, so in a build that keeps the legs by face
        // the timeout cannot be what completes this get.
        #[cfg(not(feature = "get-legs-by-face"))]
        let issued_at = world.now_ms();
        let probe = issue_get(z_session_loan(&*zs), GET_TIMEOUT_MS);
        world.for_ms(DECLARED_MS);
        assert!(
            !probe.is_complete(),
            "the get is still in flight — the face is up and unanswered"
        );

        // Kill the PEER: its link closes, so the C side's face goes down and takes its pending
        // entry with it.
        let died_at = world.now_ms();
        far.die(&world);
        let elapsed = probe.await_completion(&world, died_at);
        // The fallback, were the link's close not seen, is the 10 s lease; the timeout is 30 s.
        #[cfg(feature = "get-legs-by-face")]
        assert!(
            elapsed < 1_000,
            "face death completes the get from the PEER's link closing, not from the \
             lease expiring and not from the timeout (took {elapsed} ms)"
        );
        #[cfg(not(feature = "get-legs-by-face"))]
        {
            let since_issued = elapsed + (died_at - issued_at);
            assert!(
                (GET_TIMEOUT_MS..GET_TIMEOUT_MS + 1_000).contains(&since_issued),
                "a get that counts its Finals still owes the lost face's, so its deadline ends \
                 it, not the link's close (took {since_issued} ms from its issue)"
            );
        }
        assert_eq!(
            probe.completions.load(Ordering::SeqCst),
            1,
            "exactly one completion, whatever ended the get"
        );
        assert!(
            probe.replies().is_empty(),
            "the peer went silent before the get, so no reply can have arrived"
        );

        assert_eq!(world.close_keeping(&mut zs), Z_OK);
        World::release(zs);
    }
}

/// `z_close` must END every in-flight get — pico's `_z_session_close` ->
/// `_z_flush_pending_queries` (`~/zenoh-pico/src/session/utils.c:194`).
///
/// A close that left the faces' pending gets behind would fire their completion
/// only at `z_session_drop`, and never at all for a program that keeps the
/// handle (`z_close` does not free it).
#[test]
fn c_close_completes_an_in_flight_get() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    const ANSWER: &str = "answer-before-close";

    unsafe {
        let mut zs = streams.open_listening(&world, &mut config());
        let far = FarEnd::open(&world, &streams, Reach::Dial, ANSWER);
        face_up_and_answering(&world, z_session_loan(&*zs), &[ANSWER]);

        // Silenced, so the get is genuinely in flight at close time.
        far.go_silent();

        let probe = issue_get(z_session_loan(&*zs), 30_000);
        world.for_ms(DECLARED_MS);
        assert!(!probe.is_complete(), "the get must still be in flight");

        assert_eq!(world.close_keeping(&mut zs), Z_OK);

        // `z_close` is synchronous, so the completion has already fired by the time it
        // returns, with no turn in between.
        assert!(
            probe.is_complete(),
            "z_close MUST end every in-flight get, as pico's \
             _z_flush_pending_queries does, not leave it until z_session_drop"
        );
        assert_eq!(probe.completions.load(Ordering::SeqCst), 1);

        // A get issued AFTER close sees an empty peer set: its closure is dropped at once and the
        // call answers `_Z_ERR_SESSION_CLOSED` (pico `_z_query`, `net/primitives.c`: no targets
        // runs the dropper, then `_z_session_is_closed ? _Z_ERR_SESSION_CLOSED : _Z_RES_OK`).
        let (rc, after) = issue_get_returning(z_session_loan(&*zs), 30_000);
        assert_eq!(
            rc, Z_ERR_SESSION_CLOSED,
            "a get on a closed session says so, as pico's _z_query does"
        );
        assert!(
            after.is_complete(),
            "a get after z_close must complete immediately (empty peer set), not hang"
        );
        assert!(after.replies().is_empty());

        World::release(zs);
        far.die(&world);
    }
}

/// A get fans across EVERY connected face: two peers, two replies, and still
/// exactly ONE completion.
///
/// The single completion is the assertion that matters: face 1 answering and
/// ending its part before face 2's query was issued must not complete the get
/// early — which would show up here as a completion with only one reply.
#[test]
fn c_get_fans_every_face_and_completes_once() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    const ANSWER_A: &str = "answer-from-peer-a";
    const ANSWER_B: &str = "answer-from-peer-b";

    unsafe {
        let mut zs = streams.open_listening(&world, &mut config());
        let peers =
            [ANSWER_A, ANSWER_B].map(|answer| FarEnd::open(&world, &streams, Reach::Dial, answer));
        // Both faces answer one get — the precondition for the assertion below (one peer
        // answering says nothing about the other).
        face_up_and_answering(&world, z_session_loan(&*zs), &[ANSWER_A, ANSWER_B]);

        let issued_at = world.now_ms();
        let probe = issue_get(z_session_loan(&*zs), 3_000);
        probe.await_completion(&world, issued_at);

        probe.assert_no_callback_errors();
        let mut replies = probe.replies();
        replies.sort();
        assert_eq!(
            replies,
            vec![ANSWER_A.to_owned(), ANSWER_B.to_owned()],
            "one C get must fan to EVERY face and thread both replies back"
        );
        assert_eq!(
            probe.completions.load(Ordering::SeqCst),
            1,
            "N faces still complete the get exactly ONCE — face A's early final \
             must not complete it mid-fan"
        );

        assert_eq!(world.close_keeping(&mut zs), Z_OK);
        World::release(zs);
        for far in peers {
            far.die(&world);
        }
    }
}

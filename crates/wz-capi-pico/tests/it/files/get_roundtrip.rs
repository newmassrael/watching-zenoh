// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The GET (querier) half of the pico ABI, answered over the wire.
//!
//! Drives the exported `z_get` / `z_closure_reply` C ABI against a second
//! session of this library that declares a queryable over loopback TCP, the
//! mirror of `queryable_roundtrip.rs`. It exercises the real wire
//! (`Request(Query)` -> the far end's queryable -> `Response(Reply)` -> C
//! callback). The far end holds a query unanswered by keeping it
//! (`z_query_clone`): a kept query holds its `ResponseFinal` until it is let go,
//! so a get to it is in flight with its face up for as long as the test wants.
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
//!   ends on its own deadline, not on the session's keepalive cadence.
//! - [`c_dialed_get_completes_at_its_timeout_when_the_peer_never_finals`] — the
//!   same gate for the `connect` role.
//! - [`c_get_completes_promptly_when_the_face_dies_mid_flight`] — the case an
//!   N-finals COUNTER hangs on forever (a dead face's pending entry is dropped,
//!   never swept, so it fires no final).
//! - [`c_close_completes_an_in_flight_get`] — the fifth way a get ends: the
//!   close, which no face of the session reaches by itself.
//! - [`c_get_with_no_peer_completes_immediately_without_a_reply`] — the
//!   zero-faces path, which must not wait for a deadline.
//! - [`c_get_fans_every_face_and_completes_once`] — the fan, which completes
//!   once however many faces answer.
//!
//! `timeout_ms == 0` → `Z_GET_TIMEOUT_DEFAULT` is pinned by a unit test
//! (`get::tests::timeout_zero_means_picos_default_not_wzs_never_expires`) rather
//! than here: it is a pure mapping, and an e2e version would have to burn the
//! full 10 s default to observe it.
//!
//! A per-face `query()` erroring AT ISSUE is deliberately NOT given a test of
//! its own. Forcing one needs a face caught mid-teardown, which is a race — and
//! a test that only sometimes reproduces its own precondition is the flaky kind
//! this repo forbids. It ends the get as face death does, which
//! `c_get_completes_promptly_when_the_face_dies_mid_flight` pins deterministically.

#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "multi-thread"
))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_close, z_closure_query,
    z_closure_query_move, z_closure_reply, z_closure_reply_move, z_config_default,
    z_config_loan_mut, z_config_move, z_declare_queryable, z_get, z_get_options_default,
    z_get_options_t, z_loaned_bytes_t, z_loaned_query_t, z_loaned_reply_t, z_open,
    z_owned_closure_query_t, z_owned_closure_reply_t, z_owned_config_t, z_owned_query_t,
    z_owned_queryable_t, z_owned_session_t, z_owned_slice_t, z_query_clone,
    z_query_consolidation_none, z_query_drop, z_query_keyexpr, z_query_move, z_query_reply,
    z_queryable_move, z_reply_is_ok, z_reply_ok, z_sample_kind, z_sample_payload, z_session_drop,
    z_session_loan, z_session_move, z_slice_data, z_slice_drop, z_slice_len, z_slice_loan,
    z_slice_move, z_undeclare_queryable, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_OK, Z_SAMPLE_KIND_PUT,
};

const KEYEXPR: &str = "demo/g";

// --- the C side ------------------------------------------------------------

/// Context the C reply callback writes into. `completed_at` is stamped by the
/// closure's DROP — which is pico's get-completion signal, and the thing most of
/// this file is about.
struct RCtx {
    replies: Arc<Mutex<Vec<String>>>,
    completions: Arc<AtomicUsize>,
    completed_at: Arc<Mutex<Option<Instant>>>,
    /// Failures seen INSIDE the callback. Recorded, not asserted — see
    /// [`on_reply`].
    errors: Arc<Mutex<Vec<String>>>,
}

/// The C reply callback: read the reply exactly the pico way —
/// `z_reply_is_ok` → `z_reply_ok` → `z_sample_payload` → `z_bytes_to_slice` →
/// `z_slice_data`/`z_slice_len`, the same chain `pubsub_roundtrip.rs` reads a
/// sample with.
///
/// Failures are RECORDED rather than asserted. A panic here would unwind into
/// the library's `catch_unwind` around the callback (which exists because
/// unwinding across the `extern "C"` boundary is UB and would tear down the read
/// task), so an assert would be SWALLOWED and the test would report the indistinguishable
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

/// The C drop callback — pico's GET COMPLETION signal. Stamps when the get
/// ended and frees the context.
unsafe extern "C" fn on_reply_drop(ctx: *mut c_void) {
    {
        let ctx = &*(ctx as *const RCtx);
        *ctx.completed_at.lock().unwrap() = Some(Instant::now());
        ctx.completions.fetch_add(1, Ordering::SeqCst);
    }
    drop(Box::from_raw(ctx as *const RCtx as *mut RCtx));
}

/// One observation of a C get: what it received and when it completed.
#[derive(Clone)]
struct GetProbe {
    replies: Arc<Mutex<Vec<String>>>,
    completions: Arc<AtomicUsize>,
    completed_at: Arc<Mutex<Option<Instant>>>,
    errors: Arc<Mutex<Vec<String>>>,
}

impl GetProbe {
    fn new() -> Self {
        Self {
            replies: Arc::new(Mutex::new(Vec::new())),
            completions: Arc::new(AtomicUsize::new(0)),
            completed_at: Arc::new(Mutex::new(None)),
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

    /// Wait (bounded) for the get's completion, returning how long it took from
    /// `issued_at`. `None` if it never completed — which every caller treats as
    /// a failure, so a regression FAILS rather than hangs.
    fn await_completion(&self, issued_at: Instant, bound: Duration) -> Option<Duration> {
        let deadline = Instant::now() + bound;
        while Instant::now() < deadline {
            if let Some(at) = *self.completed_at.lock().unwrap() {
                return Some(at.duration_since(issued_at));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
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
        completed_at: probe.completed_at.clone(),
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

use wz_runtime_tokio_test_support::free_port;

/// The far end's queryable: it answers `answer` until it is told to go silent, and from then on
/// keeps every query it is asked without answering it. A kept query holds its `ResponseFinal`
/// until it is let go, so the get that asked it stays in flight with its face up: the only way to
/// test the TIMEOUT, since a closed link would end the get through face death instead, passing for
/// the wrong reason.
struct Responder {
    answer: std::ffi::CString,
    silent: Arc<AtomicBool>,
    kept: Mutex<Vec<z_owned_query_t>>,
}

/// The far end's query callback. Runs on the far end's read task.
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

/// What a [`far_end`] is told while it runs.
#[derive(Clone)]
struct Control {
    /// Keep every query from now on, unanswered.
    go_silent: Arc<AtomicBool>,
    /// Close the far end's session, which closes its link and takes the C side's face down.
    die: Arc<AtomicBool>,
}

impl Control {
    fn new() -> Self {
        Self {
            go_silent: Arc::new(AtomicBool::new(false)),
            die: Arc::new(AtomicBool::new(false)),
        }
    }

    fn silenced() -> Self {
        let control = Self::new();
        control.go_silent.store(true, Ordering::SeqCst);
        control
    }
}

/// A session of this library at the far end of the C session under test: it declares a
/// queryable over [`Responder`] and runs until told to die (or 30 s pass), then closes.
///
/// `ready_tx` fires once the queryable is declared and, for [`Reach::Dial`], the session is open
/// (for [`Reach::Listen`], once it is bound, as `z_open(listen)` binds before it returns).
fn far_end(
    reach: Reach,
    endpoint: std::ffi::CString,
    answer: &str,
    control: Control,
    ready_tx: mpsc::Sender<()>,
) {
    let responder = Box::new(Responder {
        answer: std::ffi::CString::new(answer).unwrap(),
        silent: control.go_silent.clone(),
        kept: Mutex::new(Vec::new()),
    });
    let key = match reach {
        Reach::Dial => Z_CONFIG_CONNECT_KEY,
        Reach::Listen => Z_CONFIG_LISTEN_KEY,
    };
    // SAFETY: each call is handed what the C API asks of it. The responder outlives the
    // queryable, which is undeclared and its session dropped before the responder is.
    unsafe {
        let mut session: Option<z_owned_session_t> = None;
        for _ in 0..250 {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
                Z_OK
            );
            let mut opened: z_owned_session_t = std::mem::zeroed();
            if z_open(&mut opened, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
                session = Some(opened);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut session = session.expect("the far end never opened");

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
                z_session_loan(&session),
                &mut queryable,
                wz_capi_pico::z_view_keyexpr_loan(&ke),
                z_closure_query_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        let _ = ready_tx.send(());

        let deadline = Instant::now() + Duration::from_secs(30);
        while !control.die.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }

        // Close first, with the kept queries still held: their Finals have no session to leave
        // on once it is closed, so the C side's gets end by the face going down, not by a Final.
        let _ = z_close(z_session_loan_mut_of(&mut session), std::ptr::null());
        let _ = z_undeclare_queryable(z_queryable_move(&mut queryable));
        for mut kept in responder.kept.lock().unwrap().drain(..) {
            z_query_drop(z_query_move(&mut kept));
        }
        z_session_drop(z_session_move(&mut session));
    }
    drop(responder);
}

/// [`far_end`] on a thread of its own, dialing the C listener on `port`; returns once its
/// queryable is declared.
fn spawn_dialing_far_end(
    port: u16,
    answer: &'static str,
    control: Control,
) -> std::thread::JoinHandle<()> {
    let endpoint = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let (ready_tx, ready_rx) = mpsc::channel();
    let peer =
        std::thread::spawn(move || far_end(Reach::Dial, endpoint, answer, control, ready_tx));
    ready_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the far end must declare its queryable");
    peer
}

/// Open a C session listening on `port`.
///
/// # Safety
/// The returned session must be closed + dropped by the caller.
unsafe fn open_c_listener(port: u16) -> z_owned_session_t {
    let listen = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_LISTEN_KEY,
            listen.as_ptr()
        ),
        Z_OK
    );
    let mut zs: z_owned_session_t = std::mem::zeroed();
    // `z_open(listen)` binds and returns with zero peers, so the endpoint is
    // live before any peer dials: no bind race.
    assert_eq!(
        z_open(&mut zs, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK
    );
    zs
}

/// Converge on "the face is up and its queryable is declared" by retrying gets
/// until one gets a reply, then return.
///
/// This is NOT a retry-pass papering over flakiness. A get is idempotent, and
/// what is being waited for — the peer's face reaching the C session's registry
/// and its queryable declaration landing — is not observable from the C API. So
/// re-asking is how a getter converges on it, exactly as the sibling
/// `queryable_roundtrip.rs` converges from the other side. A single get after a
/// fixed sleep would instead bet on scheduler latency. The bound makes a genuine
/// failure fail fast rather than hang.
///
/// # Safety
/// `zs` must be a live loaned session.
unsafe fn converge_face_up(zs: *const wz_capi_pico::z_loaned_session_t, expect: &str) {
    for _ in 0..250 {
        let probe = issue_get(zs, 300);
        std::thread::sleep(Duration::from_millis(20));
        if probe.replies().iter().any(|r| r == expect) {
            return;
        }
    }
    panic!("the C get never reached the far end's queryable — face never converged");
}

// --- tests -----------------------------------------------------------------

/// The happy path: a C `z_get` reaches the far end's queryable over real TCP and
/// its reply lands in the C reply callback, followed by exactly one completion.
#[test]
fn c_get_receives_a_far_queryables_reply_over_loopback_tcp() {
    let _program = crate::programs::admit();
    let port = free_port();
    const ANSWER: &str = "answer-to-the-c-getter";

    unsafe {
        let mut zs = open_c_listener(port);
        let control = Control::new();
        let peer = spawn_dialing_far_end(port, ANSWER, control.clone());

        converge_face_up(z_session_loan(&zs), ANSWER);

        // The converged state is the precondition; THIS get is the assertion.
        let issued_at = Instant::now();
        let probe = issue_get(z_session_loan(&zs), 3_000);
        let elapsed = probe
            .await_completion(issued_at, Duration::from_secs(10))
            .expect("the get must complete");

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
        // A real ResponseFinal ended it, so it must NOT have waited for the
        // 3 s timeout. This is what separates "the final works" from "the
        // timeout happens to clean up after it".
        assert!(
            elapsed < Duration::from_millis(2_000),
            "a get answered by a real Final completes on the Final, not on its \
             timeout (took {elapsed:?})"
        );

        assert_eq!(
            z_close(z_session_loan_mut_of(&mut zs), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut zs));
        control.die.store(true, Ordering::SeqCst);
        let _ = peer.join();
    }
}

/// THE TIMEOUT GATE. A peer whose face is up but which never answers must not
/// hold the get open forever: the C completion has to fire at `timeout_ms`.
///
/// A session that never ends an expired get leaves the C `drop(context)` never
/// run — the get hangs for the life of the session.
///
/// The bounds are chosen so the test also binds on WHEN the session wakes for the
/// get's deadline, not just on the deadline existing:
/// - **lower** (>= 400 ms): proves the TIMEOUT ended the get. Face death or a
///   zero-face get would complete near-instantly, so this is what stops the test
///   passing for the wrong reason.
/// - **upper** (< 2500 ms): a session that woke for the get's deadline only on
///   its own Established cadence — the keepalive wake at a third of the 10 s
///   lease, ~3333 ms — because a silent peer generates no other event, lands
///   there and fails here.
#[test]
fn c_get_completes_at_its_timeout_when_the_peer_never_finals() {
    let _program = crate::programs::admit();
    let port = free_port();
    const ANSWER: &str = "answer-before-going-silent";

    unsafe {
        let mut zs = open_c_listener(port);
        // `die` is not set until the end: the far end must stay SILENT-BUT-ALIVE
        // for the whole test, so the face stays up and only the timeout can end
        // the get.
        let control = Control::new();
        let peer = spawn_dialing_far_end(port, ANSWER, control.clone());

        // Converge FIRST, while the peer still answers: this proves the face is
        // genuinely up, so the timeout below cannot be a zero-faces get in
        // disguise.
        converge_face_up(z_session_loan(&zs), ANSWER);

        // Now the far end keeps every query unanswered, with its link open, so
        // the face stays up and the query below is simply never answered.
        control.go_silent.store(true, Ordering::SeqCst);
        // Let the silence take effect before issuing the get under test.
        std::thread::sleep(Duration::from_millis(200));

        let issued_at = Instant::now();
        let probe = issue_get(z_session_loan(&zs), 500);
        let elapsed = probe
            .await_completion(issued_at, Duration::from_secs(8))
            .expect(
                "a get whose peer never Finals MUST still complete at its timeout — \
                 a session that never ends an expired get leaves it hanging forever",
            );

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
        assert!(
            elapsed >= Duration::from_millis(400),
            "the get must end on its 500 ms TIMEOUT, not instantly — completing \
             early would mean the face died or was never up, which would make \
             this test prove nothing about the timeout (took {elapsed:?})"
        );
        assert!(
            elapsed < Duration::from_millis(2_500),
            "the get must end on its OWN deadline. ~3333 ms would mean it only \
             ended on the session's keepalive wake (took {elapsed:?})"
        );

        assert_eq!(
            z_close(z_session_loan_mut_of(&mut zs), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut zs));
        control.die.store(true, Ordering::SeqCst);
        let _ = peer.join();
    }
}

/// A get with NO peer completes immediately and never calls the reply callback.
///
/// pico does the same — `_z_query` runs the drop handler on the CALLING thread
/// when `remaining_finals == 0` (`src/net/primitives.c:560-562`).
///
/// The `timeout_ms` here is 30 s precisely so a completion can only come from
/// the zero-faces path; if this ever waited for the deadline the bound would
/// catch it.
#[test]
fn c_get_with_no_peer_completes_immediately_without_a_reply() {
    let _program = crate::programs::admit();
    let port = free_port();

    unsafe {
        let mut zs = open_c_listener(port);

        let issued_at = Instant::now();
        let probe = issue_get(z_session_loan(&zs), 30_000);
        // The completion is synchronous on this thread, so it has already
        // happened by the time `z_get` returned.
        assert!(
            probe.is_complete(),
            "a get with no connected peer completes on the calling thread, before \
             z_get returns"
        );
        let elapsed = probe
            .await_completion(issued_at, Duration::from_secs(1))
            .expect("already complete");
        assert!(
            elapsed < Duration::from_millis(500),
            "a zero-peer get must not wait for its 30 s timeout (took {elapsed:?})"
        );
        probe.assert_no_callback_errors();
        assert!(
            probe.replies().is_empty(),
            "no peer means no reply callback"
        );
        assert_eq!(probe.completions.load(Ordering::SeqCst), 1);

        assert_eq!(
            z_close(z_session_loan_mut_of(&mut zs), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut zs));
    }
}

/// A face dying mid-flight must still complete the get, PROMPTLY — the case
/// that kills an N-finals counter design.
///
/// The dead face's pending entry goes with the face, not with a timeout, so it
/// fires no final: a counter waiting for one would hang until the session ended.
///
/// The face is killed by the PEER going away (it closes its session, and with it
/// the link) — the real link-loss path. Closing the LOCAL session would be a
/// different mechanism and would not take one face down at all.
///
/// The 30 s `timeout_ms` is the whole point of the bound below: a completion
/// inside a few seconds cannot have come from the timeout, so it must have come
/// from the face going down.
#[test]
fn c_get_completes_promptly_when_the_face_dies_mid_flight() {
    let _program = crate::programs::admit();
    let port = free_port();
    const ANSWER: &str = "answer-before-dying";

    unsafe {
        let mut zs = open_c_listener(port);
        let control = Control::new();
        let peer = spawn_dialing_far_end(port, ANSWER, control.clone());
        converge_face_up(z_session_loan(&zs), ANSWER);

        // Go silent so the get below is genuinely IN FLIGHT (unanswered) when
        // the face dies — otherwise the peer would just answer it and the test
        // would prove nothing about face death.
        control.go_silent.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(200));

        let issued_at = Instant::now();
        // A 30 s timeout: far beyond the bound below, so the timeout cannot be
        // what completes this get.
        let probe = issue_get(z_session_loan(&zs), 30_000);
        assert!(
            !probe.is_complete(),
            "the get must still be in flight — the face is up and unanswered"
        );

        // Kill the PEER: its link closes, so the C side's face goes down and
        // takes its pending entry with it.
        control.die.store(true, Ordering::SeqCst);

        let elapsed = probe
            .await_completion(issued_at, Duration::from_secs(15))
            .expect(
                "a get whose face dies MUST still complete — under an N-finals \
                 counter it would hang, because a dropped pending entry fires no \
                 final",
            );
        // 2 s, not 10 s. The bound has to discriminate the mechanism, not just
        // "faster than the timeout": if the link close ever regressed, the face
        // would STILL go down — via lease expiry, 10 s — and a 10 s bound would
        // pass. The intended close path lands in milliseconds; 2 s sits ~5x
        // clear of the fallback while leaving ample headroom for a loaded
        // machine.
        assert!(
            elapsed < Duration::from_secs(2),
            "face death must complete the get from the PEER's link closing \
             (milliseconds), not from the 10 s lease expiring and not from the \
             30 s timeout (took {elapsed:?})"
        );
        assert_eq!(
            probe.completions.load(Ordering::SeqCst),
            1,
            "exactly one completion, whatever ended the get"
        );
        assert!(
            probe.replies().is_empty(),
            "the peer went silent before the get, so no reply can have arrived"
        );

        assert_eq!(
            z_close(z_session_loan_mut_of(&mut zs), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut zs));
        let _ = peer.join();
    }
}

/// THE DIAL-ROLE TIMEOUT GATE — the `connect` twin of
/// [`c_get_completes_at_its_timeout_when_the_peer_never_finals`].
///
/// `connect` is the ORDINARY pico get client (a `z_get` to a router), i.e. the
/// path that matters most, and a late deadline there degrades SILENTLY to a
/// ~3333 ms-late get rather than failing, so it is pinned on its own.
///
/// The far end listens and keeps every query from the start, so the C dialer's
/// face is UP and permanently unanswered with no convergence step:
/// `z_open(connect)` returns once the handshake settled and the face is
/// registered.
#[test]
fn c_dialed_get_completes_at_its_timeout_when_the_peer_never_finals() {
    let _program = crate::programs::admit();
    let port = free_port();
    let endpoint = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let connect = endpoint.clone();

    let control = Control::silenced();
    let (bound_tx, bound_rx) = mpsc::channel();
    let peer = {
        let control = control.clone();
        std::thread::spawn(move || {
            far_end(Reach::Listen, endpoint, "never-sent", control, bound_tx)
        })
    };
    bound_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the far end must bind and declare its queryable");

    unsafe {
        // Retry the open to cover a transport establishment race, the same
        // retry `pubsub_roundtrip.rs` documents, not a flake.
        let mut zs: z_owned_session_t = std::mem::zeroed();
        let mut opened = false;
        for _ in 0..250 {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_CONNECT_KEY,
                    connect.as_ptr()
                ),
                Z_OK
            );
            if z_open(&mut zs, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(opened, "the C dialer's z_open never succeeded");
        // z_open(connect) returned Z_OK, so the handshake settled and the face
        // is registered — no convergence needed.

        let issued_at = Instant::now();
        let probe = issue_get(z_session_loan(&zs), 500);
        let elapsed = probe
            .await_completion(issued_at, Duration::from_secs(8))
            .expect(
                "a DIALED get whose peer never Finals MUST still complete at its \
                 timeout",
            );

        probe.assert_no_callback_errors();
        assert!(
            probe.replies().is_empty(),
            "a silent peer sends no reply, so the reply callback must never fire"
        );
        assert_eq!(probe.completions.load(Ordering::SeqCst), 1);
        assert!(
            elapsed >= Duration::from_millis(400),
            "the get must end on its 500 ms TIMEOUT, not instantly (took {elapsed:?})"
        );
        assert!(
            elapsed < Duration::from_millis(2_500),
            "the dial role's get must end on its OWN deadline; ~3333 ms means \
             it ended on the session's keepalive wake (took {elapsed:?})"
        );

        assert_eq!(
            z_close(z_session_loan_mut_of(&mut zs), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut zs));
    }
    control.die.store(true, Ordering::SeqCst);
    let _ = peer.join();
}

/// `z_close` must END every in-flight get — pico's `_z_session_close` ->
/// `_z_flush_pending_queries` (`~/zenoh-pico/src/session/utils.c:194`).
///
/// A close that left the faces' pending gets behind would fire their completion
/// only at `z_session_drop`, and never at all for a program that keeps the
/// handle (`z_close` does not free it).
///
/// The 30 s `timeout_ms` is what makes this test mean something: nothing but the
/// close can complete the get inside the bound.
#[test]
fn c_close_completes_an_in_flight_get() {
    let _program = crate::programs::admit();
    let port = free_port();
    const ANSWER: &str = "answer-before-close";

    unsafe {
        let mut zs = open_c_listener(port);
        let control = Control::new();
        let peer = spawn_dialing_far_end(port, ANSWER, control.clone());
        converge_face_up(z_session_loan(&zs), ANSWER);

        // Silence the peer so the get is genuinely in flight at close time.
        control.go_silent.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(200));

        let issued_at = Instant::now();
        let probe = issue_get(z_session_loan(&zs), 30_000);
        assert!(!probe.is_complete(), "the get must still be in flight");

        assert_eq!(
            z_close(z_session_loan_mut_of(&mut zs), std::ptr::null()),
            Z_OK
        );

        // `z_close` is synchronous, so the completion has already fired by the
        // time it returns.
        assert!(
            probe.is_complete(),
            "z_close MUST end every in-flight get, as pico's \
             _z_flush_pending_queries does, not leave it until z_session_drop"
        );
        let elapsed = probe
            .await_completion(issued_at, Duration::from_secs(1))
            .expect("already complete");
        assert!(
            elapsed < Duration::from_secs(5),
            "the close completes the get, not the 30 s timeout (took {elapsed:?})"
        );
        assert_eq!(probe.completions.load(Ordering::SeqCst), 1);

        // A get issued AFTER close sees an empty peer set: its closure is dropped at once and the
        // call answers `_Z_ERR_SESSION_CLOSED` (pico `_z_query`, `net/primitives.c`: no targets
        // runs the dropper, then `_z_session_is_closed ? _Z_ERR_SESSION_CLOSED : _Z_RES_OK`).
        let (rc, after) = issue_get_returning(z_session_loan(&zs), 30_000);
        assert_eq!(
            rc, Z_ERR_SESSION_CLOSED,
            "a get on a closed session says so, as pico's _z_query does"
        );
        assert!(
            after.is_complete(),
            "a get after z_close must complete immediately (empty peer set), not hang"
        );
        assert!(after.replies().is_empty());

        z_session_drop(z_session_move(&mut zs));
        control.die.store(true, Ordering::SeqCst);
        let _ = peer.join();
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
    let port = free_port();
    const ANSWER_A: &str = "answer-from-peer-a";
    const ANSWER_B: &str = "answer-from-peer-b";

    unsafe {
        let mut zs = open_c_listener(port);

        let control = Control::new();
        let mut peers = Vec::new();
        for answer in [ANSWER_A, ANSWER_B] {
            peers.push(spawn_dialing_far_end(port, answer, control.clone()));
        }

        // Converge until BOTH faces answer one get — the precondition for the
        // assertion below (one peer converging says nothing about the other).
        let mut converged = false;
        for _ in 0..250 {
            let probe = issue_get(z_session_loan(&zs), 500);
            std::thread::sleep(Duration::from_millis(40));
            let replies = probe.replies();
            if replies.iter().any(|r| r == ANSWER_A) && replies.iter().any(|r| r == ANSWER_B) {
                converged = true;
                break;
            }
        }
        assert!(converged, "both faces must come up and answer");

        let issued_at = Instant::now();
        let probe = issue_get(z_session_loan(&zs), 3_000);
        probe
            .await_completion(issued_at, Duration::from_secs(10))
            .expect("the two-face get must complete");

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

        assert_eq!(
            z_close(z_session_loan_mut_of(&mut zs), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut zs));
        control.die.store(true, Ordering::SeqCst);
        for peer in peers {
            let _ = peer.join();
        }
    }
}

/// `z_session_loan_mut` takes `*mut z_owned_session_t`; this keeps the call
/// sites readable.
///
/// # Safety
/// `zs` must be a live owned session.
unsafe fn z_session_loan_mut_of(
    zs: *mut z_owned_session_t,
) -> *mut wz_capi_pico::z_loaned_session_t {
    wz_capi_pico::z_session_loan_mut(zs)
}

/// The program's time in nanoseconds, which the test sets and the library reads through the
/// time base's door.
#[cfg(feature = "time-base")]
unsafe extern "C" fn program_now_ns(context: *mut c_void) -> u64 {
    (*(context as *const std::sync::atomic::AtomicU64)).load(Ordering::SeqCst)
}

/// [`c_get_completes_at_its_timeout_when_the_peer_never_finals`] on a session opened on a time
/// base the program supplies: the get's 500 ms timeout is of the program's time, so the get is
/// not ended while that time stands still, though the wall clock runs three times past it, and
/// it ends once the program's time passes it and the program says so.
#[cfg(feature = "time-base")]
#[test]
fn c_get_on_a_time_base_completes_only_when_the_programs_time_passes_its_timeout() {
    let _program = crate::programs::admit();
    use std::sync::atomic::AtomicU64;
    use wz_capi_pico::time_base::{
        zext_config_set_time_base, zext_owned_time_base_t, zext_time_base_advanced,
        zext_time_base_drop, zext_time_base_loan, zext_time_base_move, zext_time_base_new,
        zext_time_base_t,
    };

    let port = free_port();
    const ANSWER: &str = "answer-before-going-silent";
    let time = Box::new(AtomicU64::new(0));

    unsafe {
        let mut time_base: zext_owned_time_base_t = std::mem::zeroed();
        let calls = zext_time_base_t {
            struct_size: core::mem::size_of::<zext_time_base_t>(),
            context: &*time as *const AtomicU64 as *mut c_void,
            now_ns: Some(program_now_ns),
            drop: None,
        };
        assert_eq!(zext_time_base_new(&mut time_base, &calls), Z_OK);
        let listen = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_LISTEN_KEY,
                listen.as_ptr()
            ),
            Z_OK
        );
        assert_eq!(
            zext_config_set_time_base(z_config_loan_mut(&mut cfg), zext_time_base_loan(&time_base)),
            Z_OK
        );
        let mut zs: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut zs, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK
        );

        let control = Control::new();
        let peer = spawn_dialing_far_end(port, ANSWER, control.clone());
        // Answered gets end by their final, so the convergence needs no time to pass.
        converge_face_up(z_session_loan(&zs), ANSWER);
        control.go_silent.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(200));

        let issued_at = Instant::now();
        let probe = issue_get(z_session_loan(&zs), 500);
        assert!(
            probe
                .await_completion(issued_at, Duration::from_millis(1_500))
                .is_none(),
            "the wall clock ended a get whose timeout is of the program's time"
        );

        time.store(600_000_000, Ordering::SeqCst);
        assert_eq!(
            zext_time_base_advanced(zext_time_base_loan(&time_base)),
            Z_OK
        );
        let told_at = Instant::now();
        let after = probe
            .await_completion(told_at, Duration::from_secs(5))
            .expect("the get ends once the program's time passes its timeout");
        probe.assert_no_callback_errors();
        assert!(probe.replies().is_empty(), "a silent peer sends no reply");
        assert_eq!(probe.completions.load(Ordering::SeqCst), 1);
        assert!(
            after < Duration::from_millis(1_000),
            "the program's word ends the wait at once, not at the next keepalive wake \
             (took {after:?})"
        );

        assert_eq!(
            z_close(z_session_loan_mut_of(&mut zs), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut zs));
        control.die.store(true, Ordering::SeqCst);
        let _ = peer.join();
        zext_time_base_drop(zext_time_base_move(&mut time_base));
    }
    drop(time);
}

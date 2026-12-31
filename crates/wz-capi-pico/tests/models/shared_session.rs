// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Threads that share one session and call its doors at once, as zenoh-pico's multi-threaded build
//! lets a program: each puts, puts through a key expression it declares and undeclares around the
//! put, gets, and declares and undeclares a subscriber, on the one dialling session, while its read
//! task delivers beside them. Each worker's results are its own and so are asserted exactly, in
//! every schedule searched:
//!
//! - every put reaches the listening peer once, and each worker's in the order it made them, those
//!   through a key expression it declared a moment before among them;
//! - every get ends with one answer, the key it asked;
//! - every declaration returns, reads back the key it was asked for, and its callback is let go of
//!   once;
//! - no call stops for good, which the model reports as the run it happens in;
//! - the session's tables of declared key expressions and of subscribers take as many rows after the
//!   calls as the session was opened with, so a row the calls leaked, or let go of twice, is seen.

use std::ffi::CString;

use wz_capi_pico::abi::z_owned_keyexpr_t;
use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_to_slice, z_declare_keyexpr, z_keyexpr_as_view_string,
    z_keyexpr_loan, z_keyexpr_move, z_loaned_bytes_t, z_loaned_keyexpr_t, z_owned_slice_t,
    z_query_keyexpr, z_query_reply, z_reply_is_ok, z_reply_ok, z_slice_data, z_slice_drop,
    z_slice_len, z_slice_loan, z_slice_move, z_string_data, z_string_len, z_undeclare_keyexpr,
    z_view_string_loan, z_view_string_t,
};

use super::*;

/// The threads that share the dialling session.
const WORKERS: usize = 2;

/// The rows the dialling session holds of each table a worker takes one of at a time.
const ROWS: usize = WORKERS;
const LIMITS: &CStr = c"MAX_SUBSCRIPTIONS=2,MAX_DECLARED_KEYEXPRS=2,MAX_PENDING_QUERIES=2";

const EVERY_PUT: &CStr = c"shared/put/**";
const EVERY_ASK: &CStr = c"shared/ask/**";
const PROBE_PUT: &CStr = c"shared/put/probe";
const PROBE_ASK: &CStr = c"shared/ask/probe";
const PROBE: &CStr = c"probe";

/// The calls a worker makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    /// A put on the worker's own key.
    Put,
    /// A key expression declared, a put through it, and its undeclaration.
    DeclaredPut,
    /// A get, waited for until it ends.
    Get,
    /// A subscriber declared and undeclared.
    Subscribe,
}

const CALLS: [Call; 4] = [Call::Put, Call::DeclaredPut, Call::Get, Call::Subscribe];

/// A session of the test's, called from several threads at once.
struct Shared(z_owned_session_t);

// SAFETY: the ABI's session handle may be used from any thread at once in a multi-threaded build,
// as zenoh-pico's is; it is let go of once, after every worker has ended.
unsafe impl Sync for Shared {}

/// The bytes of `payload`; none for a payload that cannot be read. Asserts nothing, so a callback
/// may call it.
///
/// # Safety
/// `payload` is null or a loaned payload.
pub(super) unsafe fn bytes_of(payload: *const z_loaned_bytes_t) -> Vec<u8> {
    // SAFETY: the caller's; the slice is made and let go of here.
    unsafe {
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        if payload.is_null() || z_bytes_to_slice(payload, &mut slice) != Z_OK {
            return Vec::new();
        }
        let loaned = z_slice_loan(&slice);
        let bytes = std::slice::from_raw_parts(z_slice_data(loaned), z_slice_len(loaned)).to_vec();
        z_slice_drop(z_slice_move(&mut slice));
        bytes
    }
}

/// The text of `keyexpr`; none for a key that cannot be read. Asserts nothing, as [`bytes_of`].
///
/// # Safety
/// `keyexpr` is a loaned key expression.
unsafe fn text_of(keyexpr: *const z_loaned_keyexpr_t) -> Vec<u8> {
    // SAFETY: the caller's; the view lies in the key expression, which stands for the call.
    unsafe {
        let mut held: z_view_string_t = std::mem::zeroed();
        if z_keyexpr_as_view_string(keyexpr, &mut held) != Z_OK {
            return Vec::new();
        }
        let loaned = z_view_string_loan(&held);
        std::slice::from_raw_parts(z_string_data(loaned).cast::<u8>(), z_string_len(loaned))
            .to_vec()
    }
}

/// The payloads the listening peer's subscriber was handed, in order.
type Heard = Mutex<Vec<Vec<u8>>>;

unsafe extern "C" fn on_heard(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context the test made, leaked; the sample is the call's.
    unsafe {
        let payload = bytes_of(z_sample_payload(sample));
        (*context.cast::<Heard>()).lock().push(payload);
    }
}

/// Every get is answered with the key it asked, so a worker can tell its answer from another's.
unsafe extern "C" fn answer_with_the_key(query: *const z_loaned_query_t, _context: *mut c_void) {
    // SAFETY: the query is the call's, and the payload made here.
    unsafe {
        let key = z_query_keyexpr(query);
        let text = text_of(key);
        let mut payload = std::mem::zeroed();
        if z_bytes_copy_from_buf(&mut payload, text.as_ptr(), text.len()) == Z_OK {
            // A refused reply leaves the get with no answer, which its worker asserts.
            let _ = z_query_reply(query, key, z_bytes_move(&mut payload), std::ptr::null());
        }
    }
}

/// What one get was answered, and how many times it ended.
#[derive(Default)]
struct Replies {
    payloads: Mutex<Vec<Vec<u8>>>,
    ends: AtomicUsize,
}

unsafe extern "C" fn on_answered(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    // SAFETY: the context the test made, leaked; the reply is the call's.
    unsafe {
        let payload = if z_reply_is_ok(reply) {
            bytes_of(z_sample_payload(z_reply_ok(reply)))
        } else {
            b"an error reply".to_vec()
        };
        (*context.cast::<Replies>()).payloads.lock().push(payload);
    }
}

unsafe extern "C" fn on_end(context: *mut c_void) {
    // SAFETY: as above.
    let replies = unsafe { &*context.cast::<Replies>() };
    replies.ends.fetch_add(1, Ordering::SeqCst);
}

/// Get `at` from `session` and wait until the get has ended: its answers.
///
/// # Safety
/// `session` is an open session of the test's, on a thread of a model's run.
unsafe fn get(session: &z_owned_session_t, at: &CStr) -> Vec<Vec<u8>> {
    let replies: &'static Replies = Box::leak(Box::default());
    // SAFETY: the caller's; the context is leaked.
    unsafe {
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(
                &mut closure,
                Some(on_answered),
                Some(on_end),
                core::ptr::from_ref(replies).cast_mut().cast()
            ),
            Z_OK
        );
        let view = key(at);
        assert_eq!(
            z_get(
                z_session_loan(session),
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
                z_closure_reply_move(&mut closure),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "the get of {at:?} is sent"
        );
    }
    assert!(
        until(|| replies.ends.load(Ordering::SeqCst) != 0),
        "the get of {at:?} never ended"
    );
    let answers = replies.payloads.lock().clone();
    assert_eq!(replies.ends.load(Ordering::SeqCst), 1, "{at:?}: one end");
    answers
}

/// Put `payload` on `at`, waiting for room rather than being dropped.
///
/// # Safety
/// `session` is an open session of the test's and `at` a loaned key expression.
unsafe fn put_on(session: &z_owned_session_t, at: *const z_loaned_keyexpr_t, payload: &[u8]) {
    // SAFETY: the caller's; the payload is copied.
    unsafe {
        let mut bytes = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut bytes, payload.as_ptr(), payload.len()),
            Z_OK
        );
        let mut options: z_put_options_t = std::mem::zeroed();
        z_put_options_default(&mut options);
        options.congestion_control = CONGESTION_BLOCK;
        assert_eq!(
            z_put(
                z_session_loan(session),
                at,
                z_bytes_move(&mut bytes),
                &options
            ),
            Z_OK,
            "the put of {payload:?}"
        );
    }
}

/// Declare the key expression `at`: the declaration's code, and what it declared.
///
/// # Safety
/// `session` is an open session of the test's.
unsafe fn declare(session: &z_owned_session_t, at: &CStr) -> (ZResult, z_owned_keyexpr_t) {
    // SAFETY: the caller's.
    unsafe {
        let view = key(at);
        let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
        let code = z_declare_keyexpr(
            z_session_loan(session),
            &mut declared,
            z_view_keyexpr_loan(&view),
        );
        (code, declared)
    }
}

unsafe extern "C" fn ignore_sample(_sample: *const z_loaned_sample_t, _context: *mut c_void) {}

unsafe extern "C" fn count_drop(context: *mut c_void) {
    // SAFETY: the context the test made, leaked.
    let drops = unsafe { &*context.cast::<AtomicUsize>() };
    drops.fetch_add(1, Ordering::SeqCst);
}

/// Declare a subscriber on `at` whose callback's drop `drops` counts: the declaration's code, and
/// what it declared.
///
/// # Safety
/// `session` is an open session of the test's.
unsafe fn subscribe(
    session: &z_owned_session_t,
    at: &CStr,
    drops: &'static AtomicUsize,
) -> (ZResult, z_owned_subscriber_t) {
    // SAFETY: the caller's; the context is leaked.
    unsafe {
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(ignore_sample),
                Some(count_drop),
                core::ptr::from_ref(drops).cast_mut().cast()
            ),
            Z_OK
        );
        let view = key(at);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        let code = z_declare_subscriber(
            z_session_loan(session),
            &mut subscriber,
            z_view_keyexpr_loan(&view),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        );
        (code, subscriber)
    }
}

/// What worker `worker` puts as its put number `seq`.
fn payload(worker: usize, seq: usize) -> Vec<u8> {
    format!("{worker}:{seq}").into_bytes()
}

/// Worker `worker` makes `calls` on the shared session, each checked as it returns: how many puts
/// it made.
fn work(worker: usize, session: &Shared, calls: &[Call]) -> usize {
    let session = &session.0;
    let drops: &'static AtomicUsize = Box::leak(Box::default());
    let named = |what: &str, at: usize| {
        CString::new(format!("shared/{what}/t{worker}/c{at}")).expect("no NUL in the key")
    };
    let (mut puts, mut subscribers) = (0, 0);
    for (at, call) in calls.iter().enumerate() {
        // SAFETY: the session is open until every worker has ended, and every handle made here is
        // let go of here, once.
        unsafe {
            match call {
                Call::Put => {
                    let own = named("put", at);
                    let view = key(&own);
                    put_on(session, z_view_keyexpr_loan(&view), &payload(worker, puts));
                    puts += 1;
                }
                Call::DeclaredPut => {
                    let asked = named("put", at);
                    let (code, mut declared) = declare(session, &asked);
                    assert_eq!(code, Z_OK, "the declaration of {asked:?}");
                    let loaned = z_keyexpr_loan(&declared);
                    assert_eq!(text_of(loaned), asked.as_bytes(), "it reads back as asked");
                    put_on(session, loaned, &payload(worker, puts));
                    puts += 1;
                    assert_eq!(
                        z_undeclare_keyexpr(z_session_loan(session), z_keyexpr_move(&mut declared)),
                        Z_OK,
                        "the undeclaration of {asked:?}"
                    );
                }
                Call::Get => {
                    let asked = named("ask", at);
                    assert_eq!(
                        get(session, &asked),
                        [asked.as_bytes()],
                        "the get of {asked:?} ends with one answer, the key it asked"
                    );
                }
                Call::Subscribe => {
                    let asked = named("sub", at);
                    let (code, mut subscriber) = subscribe(session, &asked, drops);
                    assert_eq!(code, Z_OK, "the subscriber on {asked:?}");
                    assert_eq!(
                        z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
                        Z_OK,
                        "the undeclaration of the subscriber on {asked:?}"
                    );
                    subscribers += 1;
                    assert_eq!(
                        drops.load(Ordering::SeqCst),
                        subscribers,
                        "a subscriber's callback is let go of by its undeclaration, once"
                    );
                }
            }
        }
    }
    puts
}

/// How many key expressions and how many subscribers the session declares before it refuses one,
/// each let go of after.
///
/// # Safety
/// `session` is an open session of the test's that nothing else calls.
unsafe fn room(session: &z_owned_session_t) -> (usize, usize) {
    let drops: &'static AtomicUsize = Box::leak(Box::default());
    let named = |at: usize| CString::new(format!("shared/room/{at}")).expect("no NUL in the key");
    // SAFETY: the caller's; every handle made here is let go of here, once.
    unsafe {
        let mut keys = Vec::new();
        let mut subscribers = Vec::new();
        for at in 0..=ROWS {
            let (code, declared) = declare(session, &named(at));
            if code == Z_OK {
                keys.push(declared);
            }
            let (code, subscriber) = subscribe(session, &named(at), drops);
            if code == Z_OK {
                subscribers.push(subscriber);
            }
        }
        let room = (keys.len(), subscribers.len());
        for mut declared in keys {
            let undeclared =
                z_undeclare_keyexpr(z_session_loan(session), z_keyexpr_move(&mut declared));
            assert_eq!(undeclared, Z_OK);
        }
        for mut subscriber in subscribers {
            let undeclared = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            assert_eq!(undeclared, Z_OK);
        }
        room
    }
}

/// Each worker makes its calls of `calls` on one dialling session at once, and each call comes to
/// what it would have come to alone. The search is of the calls and of what they bring about, until
/// every put was heard: the sessions are opened, asked what room they have left and closed in one
/// order, as each schedule of those would be searched again beside every schedule of the calls.
fn share(calls: [&'static [Call]; WORKERS]) {
    let streams = Streams::new();
    // SAFETY: every object is the test's own, alive while it is used, and let go of once every
    // worker has ended; the contexts are leaked.
    unsafe {
        let (listener, mut subscriber, mut queryable, heard, dialler) = model::unsearched(|| {
            let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
            let heard: &'static Heard = Box::leak(Box::new(Mutex::new(Vec::new())));
            let subscriber = subscriber_on(
                &listener,
                EVERY_PUT,
                on_heard,
                core::ptr::from_ref(heard).cast_mut().cast(),
            );
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_query(
                    &mut closure,
                    Some(answer_with_the_key),
                    None,
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            let view = key(EVERY_ASK);
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&listener),
                    &mut queryable,
                    z_view_keyexpr_loan(&view),
                    z_closure_query_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            let dialler = Shared(open_with(&streams, Z_CONFIG_CONNECT_KEY, |config| {
                state_in(config, ZEXT_CONFIG_LIMITS_KEY, LIMITS);
            }));
            // The dialler then knows the listener's subscriber and queryable, and every call of the
            // workers reaches them.
            assert!(
                until(|| {
                    put(&dialler.0, PROBE_PUT, PROBE);
                    !heard.lock().is_empty()
                }),
                "CONTROL: no put reached the listener"
            );
            assert!(
                until(|| get(&dialler.0, PROBE_ASK) == [PROBE_ASK.to_bytes()]),
                "CONTROL: no get was answered"
            );
            (listener, subscriber, queryable, heard, dialler)
        });

        let shared = &dialler;
        let made: [usize; WORKERS] = model::scope(|scope| {
            let workers = core::array::from_fn::<_, WORKERS, _>(|worker| {
                scope.spawn(move || work(worker, shared, calls[worker]))
            });
            workers.map(|worker| worker.join())
        });

        let of_worker = |worker: usize| -> Vec<Vec<u8>> {
            let whose = format!("{worker}:").into_bytes();
            let heard = heard.lock();
            let own = heard.iter().filter(|payload| payload.starts_with(&whose));
            own.cloned().collect()
        };
        for (worker, made) in made.into_iter().enumerate() {
            let _ = until(|| of_worker(worker).len() >= made);
            let all: Vec<Vec<u8>> = (0..made).map(|seq| payload(worker, seq)).collect();
            assert_eq!(
                of_worker(worker),
                all,
                "worker {worker}'s puts reach the listener once each, in the order it made them"
            );
        }
        model::unsearched(|| {
            assert_eq!(
                room(&dialler.0),
                (ROWS, ROWS),
                "the calls left the tables of declared key expressions and of subscribers as they \
                 found them"
            );

            close(dialler.0);
            let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            let _ = z_undeclare_queryable(z_queryable_move(&mut queryable));
            close(listener);
        });
    }
}

/// Two threads each make one call on the session they share, every pair of the four calls, in
/// every schedule of one preemption and those drawn beside it.
#[test]
fn two_calls_at_once_on_a_shared_session_each_come_to_what_they_would_alone() {
    for (at, one) in CALLS.iter().enumerate() {
        for other in &CALLS[at..] {
            let calls = [core::slice::from_ref(one), core::slice::from_ref(other)];
            let runs = model::check_with(SEARCH, move || share(calls));
            println!("{one:?} beside {other:?}: {runs} runs");
        }
    }
}

/// Two threads each make all four calls on the session they share, the one half way round the
/// other's order.
#[test]
fn threads_sharing_a_session_get_every_answer_they_ask_for() {
    const TURNED: [Call; 4] = [Call::Get, Call::Subscribe, Call::Put, Call::DeclaredPut];
    model::check_with(LONG, || share([&CALLS, &TURNED]));
}

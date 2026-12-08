// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! pico's session-local delivery (`Z_FEATURE_LOCAL_SUBSCRIBER`, `Z_FEATURE_LOCAL_QUERYABLE`)
//! on the drop-in, with no peer at all.
//!
//! With the switches on, a session's own put reaches its own subscriber, and its own get its
//! own queryable, INSIDE the call and on the calling thread: pico's
//! `_z_session_deliver_push_locally` hands the message to `_z_handle_network_message` before
//! `z_put` returns (`vendor/zenoh-pico/src/session/loopback.c`). The localities filter both
//! ways (a subscriber's `allowed_origin`, a put's `allowed_destination`), and a publisher's
//! write filter, matching status and matching listener count the session's own subscriber
//! when its destination admits it (`vendor/zenoh-pico/src/net/filtering.c` @
//! `_z_write_filter_notify_subscriber`).
//!
//! Before this file the drop-in had neither the option fields nor the delivery: every entity
//! was `Locality::Remote` (open-debt item 914).
//!
//! The delivery (`local-subscriber`, `local-queryable`) runs only where the session's policy of
//! the same name is on, and a build may carry it with upstream's default layout, without the
//! option fields (`locality-options-sub`, `locality-options-query`): every entity then takes
//! every locality, so the policy alone decides. The tests that name a locality need the fields.

// A session's own put and get reach its own subscriber and queryable, inside the call.
#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "local-subscriber",
    feature = "local-queryable"
))]

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread::ThreadId;

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::get::{
    z_closure_reply, z_closure_reply_move, z_get, z_loaned_reply_t, z_owned_closure_reply_t,
};
#[cfg(feature = "locality-options-sub")]
use wz_capi_pico::locality::{Z_LOCALITY_ANY, Z_LOCALITY_REMOTE, Z_LOCALITY_SESSION_LOCAL};
#[cfg(feature = "locality-options-sub")]
use wz_capi_pico::matching::{
    z_closure_matching_status, z_closure_matching_status_move, z_matching_status_t,
    z_owned_closure_matching_status_t, z_publisher_declare_background_matching_listener,
    z_publisher_get_matching_status,
};
use wz_capi_pico::query::{
    z_closure_query, z_closure_query_move, z_declare_background_queryable, z_declare_queryable,
    z_loaned_query_t, z_owned_closure_query_t, z_owned_queryable_t, z_query_keyexpr, z_query_reply,
    z_queryable_drop, z_queryable_move,
};
use wz_capi_pico::session::z_subscriber_options_t;
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
    z_config_default, z_config_loan_mut, z_config_move, z_declare_subscriber, z_loaned_sample_t,
    z_open, z_owned_bytes_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_session_t,
    z_owned_subscriber_t, z_put, z_put_options_default, z_put_options_t, z_session_drop,
    z_session_loan, z_session_loan_mut, z_session_move, z_subscriber_drop, z_subscriber_move,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_LISTEN_KEY, Z_OK,
};
#[cfg(feature = "locality-options-sub")]
use wz_capi_pico::{
    z_declare_publisher, z_owned_publisher_t, z_publisher_drop, z_publisher_loan, z_publisher_move,
    z_publisher_options_default, z_publisher_options_t,
};
use wz_host_test_support::free_port;

/// A session that listens and has no peer: what it delivers, it delivers to itself.
unsafe fn open_alone() -> z_owned_session_t {
    open_listening(free_port())
}

/// [`open_alone`], its `local-subscriber` and `local-queryable` policies at `state`.
#[cfg(feature = "config-policy")]
unsafe fn open_alone_with(state: &std::ffi::CStr) -> z_owned_session_t {
    open_listening_with(free_port(), state)
}

/// A session that listens on `port`, under the policies of its own delivery.
unsafe fn open_listening(port: u16) -> z_owned_session_t {
    open_listening_with(port, c"on")
}

/// [`open_listening`], its `local-subscriber` and `local-queryable` policies at `state` where
/// the build has the policy doors.
unsafe fn open_listening_with(port: u16, state: &std::ffi::CStr) -> z_owned_session_t {
    #[cfg(not(feature = "config-policy"))]
    let _ = state;
    let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    // A session's own put reaches its own subscribers, and its own get its own queryables, only
    // under its `local-subscriber` and `local-queryable` policies, which upstream leaves off; a
    // build without the policy doors states them in its environment
    // (`WZ_POLICY_LOCAL_SUBSCRIBER=on`, `WZ_POLICY_LOCAL_QUERYABLE=on`).
    #[cfg(feature = "config-policy")]
    for policy in [c"local-subscriber", c"local-queryable"] {
        assert_eq!(
            wz_capi_pico::config_policy::zext_config_set_policy(
                z_config_loan_mut(&mut cfg),
                policy.as_ptr(),
                state.as_ptr()
            ),
            Z_OK
        );
    }
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_LISTEN_KEY,
            endpoint.as_ptr()
        ),
        Z_OK
    );
    // A test here holds two subscribers, or two publishers and a subscriber on their keys, past
    // what a session opens with.
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            ZEXT_CONFIG_LIMITS_KEY,
            c"MAX_SUBSCRIPTIONS=2,MAX_PUBLISHERS=2,MAX_DECLARED_KEYEXPRS=4".as_ptr()
        ),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK
    );
    session
}

/// A session that dials the listener on `port`: the peer whose declarations the listener counts.
#[cfg(all(feature = "multi-thread", feature = "locality-options-sub"))]
unsafe fn open_dialling(port: u16) -> z_owned_session_t {
    let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            wz_capi_pico::Z_CONFIG_CONNECT_KEY,
            endpoint.as_ptr()
        ),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK
    );
    session
}

unsafe fn key(text: &std::ffi::CStr) -> z_view_keyexpr_t {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, text.as_ptr()), Z_OK);
    ke
}

unsafe fn payload(text: &std::ffi::CStr) -> z_owned_bytes_t {
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut bytes, text.as_ptr()), Z_OK);
    bytes
}

/// What a callback saw: how many calls, and the thread of each.
#[derive(Default)]
struct Seen {
    calls: AtomicUsize,
    threads: Mutex<Vec<ThreadId>>,
}

impl Seen {
    fn record(&self) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.threads
            .lock()
            .unwrap()
            .push(std::thread::current().id());
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    (*(ctx as *const Seen)).record();
}

/// A subscriber on `keyexpr` whose callbacks `seen` records, with the default options.
unsafe fn subscribe(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    seen: &'static Seen,
) -> z_owned_subscriber_t {
    declare_subscriber(session, keyexpr, seen, std::ptr::null())
}

/// A subscriber on `keyexpr` whose callbacks `seen` records, admitting `origin`.
#[cfg(feature = "locality-options-sub")]
unsafe fn subscribe_from(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    seen: &'static Seen,
    origin: i32,
) -> z_owned_subscriber_t {
    let options = z_subscriber_options_t {
        allowed_origin: origin,
    };
    declare_subscriber(session, keyexpr, seen, &options)
}

unsafe fn declare_subscriber(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    seen: &'static Seen,
    options: *const z_subscriber_options_t,
) -> z_owned_subscriber_t {
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut closure,
            Some(on_sample),
            None,
            seen as *const Seen as *mut c_void
        ),
        Z_OK
    );
    let ke = key(keyexpr);
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut subscriber,
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            options,
        ),
        Z_OK
    );
    subscriber
}

/// `z_put` on `keyexpr` with the default options.
unsafe fn put(session: &z_owned_session_t, keyexpr: &std::ffi::CStr) {
    put_with(session, keyexpr, |_| {});
}

/// `z_put` on `keyexpr` to `destination`.
#[cfg(feature = "locality-options-sub")]
unsafe fn put_to(session: &z_owned_session_t, keyexpr: &std::ffi::CStr, destination: i32) {
    put_with(session, keyexpr, |options| {
        options.allowed_destination = destination
    });
}

/// `z_put` on `keyexpr` with the default options as `state` changes them.
unsafe fn put_with(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    state: impl FnOnce(&mut z_put_options_t),
) {
    let ke = key(keyexpr);
    let mut bytes = payload(c"local");
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    state(&mut options);
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut bytes),
            &options
        ),
        Z_OK
    );
}

#[test]
fn a_sessions_own_put_reaches_its_own_subscriber_inside_the_call() {
    let _program = crate::programs::admit();
    unsafe {
        let mut session = open_alone();
        let seen: &'static Seen = Box::leak(Box::default());
        let mut subscriber = subscribe(&session, c"demo/local/a", seen);

        put(&session, c"demo/local/a");
        assert_eq!(
            seen.calls(),
            1,
            "the put returned before its own subscriber ran, or ran it twice"
        );
        assert_eq!(
            seen.threads.lock().unwrap().as_slice(),
            &[std::thread::current().id()],
            "the subscriber ran on another thread than the put's"
        );

        z_subscriber_drop(z_subscriber_move(&mut subscriber));
        z_session_drop(z_session_move(&mut session));
    }
}

/// A session whose `local-subscriber` and `local-queryable` policies are off delivers none of its
/// own put and get to its own subscriber and queryable, as zenoh-pico's default build, whatever
/// the build carries. Turned red by a delivery that runs where the build carries it, whatever the
/// session's policy says.
#[cfg(feature = "config-policy")]
#[test]
fn a_session_whose_policies_are_off_delivers_nothing_to_itself() {
    let _program = crate::programs::admit();
    unsafe {
        let mut session = open_alone_with(c"off");
        let seen: &'static Seen = Box::leak(Box::default());
        let mut subscriber = subscribe(&session, c"demo/local/off", seen);
        put(&session, c"demo/local/off");
        assert_eq!(
            seen.calls(),
            0,
            "the session's own put reached its own subscriber"
        );

        let asked: &'static Seen = Box::leak(Box::default());
        let mut queryable = declare_answering(&session, c"demo/local/off", asked);
        let replied: &'static Seen = Box::leak(Box::default());
        get(&session, c"demo/local/off", replied);
        assert_eq!(
            asked.calls(),
            0,
            "the session's own get reached its own queryable"
        );

        z_queryable_drop(z_queryable_move(&mut queryable));
        z_subscriber_drop(z_subscriber_move(&mut subscriber));
        z_session_drop(z_session_move(&mut session));
    }
}

#[cfg(feature = "locality-options-sub")]
#[test]
fn the_localities_filter_both_ways() {
    let _program = crate::programs::admit();
    unsafe {
        let mut session = open_alone();
        let local_only: &'static Seen = Box::leak(Box::default());
        let remote_only: &'static Seen = Box::leak(Box::default());
        let mut a = subscribe_from(
            &session,
            c"demo/local/b",
            local_only,
            Z_LOCALITY_SESSION_LOCAL,
        );
        let mut b = subscribe_from(&session, c"demo/local/b", remote_only, Z_LOCALITY_REMOTE);

        put_to(&session, c"demo/local/b", Z_LOCALITY_ANY);
        assert_eq!(
            local_only.calls(),
            1,
            "a session-local subscriber takes its own put"
        );
        assert_eq!(remote_only.calls(), 0, "a remote-only subscriber does not");

        put_to(&session, c"demo/local/b", Z_LOCALITY_REMOTE);
        assert_eq!(
            local_only.calls(),
            1,
            "a put whose destination is remote only reaches no subscriber of its own session"
        );

        z_subscriber_drop(z_subscriber_move(&mut a));
        z_subscriber_drop(z_subscriber_move(&mut b));
        z_session_drop(z_session_move(&mut session));
    }
}

#[cfg(feature = "locality-options-sub")]
static MATCHING: Mutex<Vec<bool>> = Mutex::new(Vec::new());

#[cfg(feature = "locality-options-sub")]
unsafe extern "C" fn on_matching(status: *const z_matching_status_t, _ctx: *mut c_void) {
    MATCHING.lock().unwrap().push((*status).matching);
}

#[cfg(feature = "locality-options-sub")]
unsafe fn declare_publisher(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    destination: i32,
) -> z_owned_publisher_t {
    let ke = key(keyexpr);
    let mut options: z_publisher_options_t = std::mem::zeroed();
    z_publisher_options_default(&mut options);
    options.allowed_destination = destination;
    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    assert_eq!(
        z_declare_publisher(
            z_session_loan(session),
            &mut publisher,
            z_view_keyexpr_loan(&ke),
            &options
        ),
        Z_OK
    );
    publisher
}

#[cfg(feature = "locality-options-sub")]
unsafe fn matching(publisher: &z_owned_publisher_t) -> bool {
    let mut status = z_matching_status_t { matching: false };
    assert_eq!(
        z_publisher_get_matching_status(z_publisher_loan(publisher), &mut status),
        Z_OK
    );
    status.matching
}

#[cfg(feature = "locality-options-sub")]
#[test]
fn a_publishers_matching_counts_the_sessions_own_subscriber_where_its_destination_does() {
    let _program = crate::programs::admit();
    unsafe {
        let mut session = open_alone();
        let mut counting = declare_publisher(&session, c"demo/local/m", Z_LOCALITY_ANY);
        let mut remote = declare_publisher(&session, c"demo/local/m", Z_LOCALITY_REMOTE);
        let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
        assert_eq!(
            z_closure_matching_status(&mut closure, Some(on_matching), None, std::ptr::null_mut()),
            Z_OK
        );
        assert_eq!(
            z_publisher_declare_background_matching_listener(
                z_publisher_loan(&counting),
                z_closure_matching_status_move(&mut closure)
            ),
            Z_OK
        );
        assert!(!matching(&counting), "nothing subscribes yet");

        let seen: &'static Seen = Box::leak(Box::default());
        let mut subscriber = subscribe(&session, c"demo/local/**", seen);
        assert!(
            matching(&counting),
            "the session's own subscriber is a match"
        );
        assert!(
            !matching(&remote),
            "and not for a publisher whose destination is remote only"
        );
        assert_eq!(
            *MATCHING.lock().unwrap(),
            vec![true],
            "the listener hears the declaration inside it"
        );

        z_subscriber_drop(z_subscriber_move(&mut subscriber));
        assert!(!matching(&counting));
        assert_eq!(*MATCHING.lock().unwrap(), vec![true, false]);

        z_publisher_drop(z_publisher_move(&mut counting));
        z_publisher_drop(z_publisher_move(&mut remote));
        z_session_drop(z_session_move(&mut session));
    }
}

#[cfg(all(feature = "multi-thread", feature = "locality-options-sub"))]
unsafe extern "C" fn on_matching_into(status: *const z_matching_status_t, ctx: *mut c_void) {
    (*(ctx as *const Mutex<Vec<bool>>))
        .lock()
        .unwrap()
        .push((*status).matching);
}

/// A publisher whose destination is its own session alone counts no peer's subscriber, as
/// zenoh-pico's filter takes a target only from a peer its entity may send to
/// (`vendor/zenoh-pico/src/net/filtering.c` @
/// `return ((peer == NULL) && ctx->allow_local) || ((peer != NULL) && ctx->allow_remote);`):
/// its matching status and its listener answer for the session's own subscribers alone.
/// CONTROL: a publisher on the same key whose destination is any matches the peer's subscriber,
/// so its declaration reached the session. Turned red by a filter that counts the peers
/// whatever its entity's destination.
#[cfg(all(feature = "multi-thread", feature = "locality-options-sub"))]
#[test]
fn a_publisher_for_its_own_session_alone_counts_no_peers_subscriber() {
    let _program = crate::programs::admit();
    unsafe {
        let port = free_port();
        let mut session = open_listening(port);
        let mut peer = open_dialling(port);
        let mut any = declare_publisher(&session, c"demo/local/r", Z_LOCALITY_ANY);
        let mut own = declare_publisher(&session, c"demo/local/r", Z_LOCALITY_SESSION_LOCAL);
        let told: &'static Mutex<Vec<bool>> = Box::leak(Box::default());
        let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
        assert_eq!(
            z_closure_matching_status(
                &mut closure,
                Some(on_matching_into),
                None,
                told as *const Mutex<Vec<bool>> as *mut c_void
            ),
            Z_OK
        );
        assert_eq!(
            z_publisher_declare_background_matching_listener(
                z_publisher_loan(&own),
                z_closure_matching_status_move(&mut closure)
            ),
            Z_OK
        );

        let heard: &'static Seen = Box::leak(Box::default());
        let mut remote = subscribe(&peer, c"demo/local/r", heard);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !matching(&any) {
            assert!(
                std::time::Instant::now() < deadline,
                "CONTROL: the peer's subscriber never reached the session"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            !matching(&own),
            "a publisher for its own session alone counts no peer's subscriber"
        );
        assert!(
            told.lock().unwrap().is_empty(),
            "and its listener is told of none"
        );

        let seen: &'static Seen = Box::leak(Box::default());
        let mut local = subscribe(&session, c"demo/local/r", seen);
        assert!(matching(&own), "the session's own subscriber is its match");
        assert_eq!(*told.lock().unwrap(), vec![true]);

        z_subscriber_drop(z_subscriber_move(&mut local));
        z_subscriber_drop(z_subscriber_move(&mut remote));
        z_publisher_drop(z_publisher_move(&mut any));
        z_publisher_drop(z_publisher_move(&mut own));
        z_session_drop(z_session_move(&mut peer));
        z_session_drop(z_session_move(&mut session));
    }
}

unsafe extern "C" fn answer(query: *const z_loaned_query_t, ctx: *mut c_void) {
    (*(ctx as *const Seen)).record();
    let mut bytes = payload(c"answer");
    let _ = z_query_reply(
        query,
        z_query_keyexpr(query),
        z_bytes_move(&mut bytes),
        std::ptr::null(),
    );
}

unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
    (*(ctx as *const Seen)).record();
}

/// A queryable on `keyexpr` with the default options, which answers each query and records it
/// in `asked`.
unsafe fn declare_answering(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    asked: &'static Seen,
) -> z_owned_queryable_t {
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    assert_eq!(
        z_closure_query(
            &mut closure,
            Some(answer),
            None,
            asked as *const Seen as *mut c_void
        ),
        Z_OK
    );
    let ke = key(keyexpr);
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    assert_eq!(
        z_declare_queryable(
            z_session_loan(session),
            &mut queryable,
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut closure),
            std::ptr::null()
        ),
        Z_OK
    );
    queryable
}

/// `z_get` on `keyexpr` with the default options, each reply recorded in `replied`.
unsafe fn get(session: &z_owned_session_t, keyexpr: &std::ffi::CStr, replied: &'static Seen) {
    let ke = key(keyexpr);
    let mut reply: z_owned_closure_reply_t = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut reply,
            Some(on_reply),
            None,
            replied as *const Seen as *mut c_void
        ),
        Z_OK
    );
    assert_eq!(
        z_get(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            c"".as_ptr(),
            z_closure_reply_move(&mut reply),
            std::ptr::null_mut()
        ),
        Z_OK
    );
}

#[test]
fn a_sessions_own_get_reaches_its_own_queryable_inside_the_call() {
    let _program = crate::programs::admit();
    unsafe {
        let mut session = open_alone();
        let asked: &'static Seen = Box::leak(Box::default());
        let mut queryable = declare_answering(&session, c"demo/local/q", asked);
        let replied: &'static Seen = Box::leak(Box::default());
        get(&session, c"demo/local/q", replied);
        let me = std::thread::current().id();
        assert_eq!(
            asked.calls(),
            1,
            "the get returned before its own queryable ran"
        );
        assert_eq!(asked.threads.lock().unwrap().as_slice(), &[me]);
        assert_eq!(
            replied.calls(),
            1,
            "the get returned before its own reply arrived"
        );
        assert_eq!(replied.threads.lock().unwrap().as_slice(), &[me]);

        z_queryable_drop(z_queryable_move(&mut queryable));
        z_session_drop(z_session_move(&mut session));
    }
}

/// A background queryable's closure, and how many times its drop ran.
#[derive(Default)]
struct Held {
    asked: Seen,
    drops: AtomicUsize,
}

unsafe extern "C" fn answer_held(query: *const z_loaned_query_t, ctx: *mut c_void) {
    answer(
        query,
        std::ptr::addr_of!((*(ctx as *const Held)).asked) as *mut c_void,
    );
}

unsafe extern "C" fn held_dropped(ctx: *mut c_void) {
    (*(ctx as *const Held)).drops.fetch_add(1, Ordering::SeqCst);
}

/// A background queryable on `keyexpr` with the default options, which answers each query and
/// records it, and its drop, in `held`.
unsafe fn declare_background_answering(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    held: &'static Held,
) {
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    assert_eq!(
        z_closure_query(
            &mut closure,
            Some(answer_held),
            Some(held_dropped),
            held as *const Held as *mut c_void
        ),
        Z_OK
    );
    let ke = key(keyexpr);
    assert_eq!(
        z_declare_background_queryable(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut closure),
            std::ptr::null()
        ),
        Z_OK
    );
}

/// A session's own get reaches its own background queryable inside the call, as it reaches one
/// with a handle, and the session's close lets the queryable's closure go once. Turned red by a
/// background declaration the session's own delivery does not see.
#[test]
fn a_sessions_own_get_reaches_its_own_background_queryable_inside_the_call() {
    let _program = crate::programs::admit();
    unsafe {
        let mut session = open_alone();
        let held: &'static Held = Box::leak(Box::default());
        declare_background_answering(&session, c"demo/local/bq", held);
        let replied: &'static Seen = Box::leak(Box::default());
        get(&session, c"demo/local/bq", replied);
        assert_eq!(
            held.asked.calls(),
            1,
            "the get returned before its own background queryable ran"
        );
        assert_eq!(
            replied.calls(),
            1,
            "the get returned before its own reply arrived"
        );
        assert_eq!(
            held.drops.load(Ordering::SeqCst),
            0,
            "the queryable let go before the close"
        );

        assert_eq!(
            z_close(z_session_loan_mut(&mut session), std::ptr::null()),
            Z_OK
        );
        assert_eq!(
            held.drops.load(Ordering::SeqCst),
            1,
            "the close did not let the background queryable's closure go once"
        );
        z_session_drop(z_session_move(&mut session));
    }
}

/// What a slow queryable's call did: started, then finished after a pause.
#[cfg(feature = "multi-thread")]
#[derive(Default)]
struct Slow {
    started: AtomicUsize,
    finished: AtomicUsize,
    drops: AtomicUsize,
}

#[cfg(feature = "multi-thread")]
unsafe extern "C" fn answer_slowly(_query: *const z_loaned_query_t, ctx: *mut c_void) {
    let slow = &*(ctx as *const Slow);
    slow.started.fetch_add(1, Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(300));
    slow.finished.fetch_add(1, Ordering::SeqCst);
}

#[cfg(feature = "multi-thread")]
unsafe extern "C" fn slow_dropped(ctx: *mut c_void) {
    (*(ctx as *const Slow)).drops.fetch_add(1, Ordering::SeqCst);
}

/// Declare a queryable on `keyexpr` whose call is [`answer_slowly`] into `slow`: with a handle
/// written to `queryable`, or in the background when `queryable` is None.
#[cfg(feature = "multi-thread")]
unsafe fn declare_slow(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    slow: &'static Slow,
    queryable: Option<&mut z_owned_queryable_t>,
) {
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    assert_eq!(
        z_closure_query(
            &mut closure,
            Some(answer_slowly),
            Some(slow_dropped),
            slow as *const Slow as *mut c_void
        ),
        Z_OK
    );
    let ke = key(keyexpr);
    let code = match queryable {
        Some(queryable) => z_declare_queryable(
            z_session_loan(session),
            queryable,
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut closure),
            std::ptr::null(),
        ),
        None => z_declare_background_queryable(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut closure),
            std::ptr::null(),
        ),
    };
    assert_eq!(code, Z_OK);
}

/// Another thread gets on `keyexpr` of `session`, whose own queryable is then in its call on
/// that thread when this returns.
#[cfg(feature = "multi-thread")]
unsafe fn get_from_another_thread(
    session: &z_owned_session_t,
    keyexpr: &'static std::ffi::CStr,
    slow: &'static Slow,
) -> std::thread::JoinHandle<()> {
    let at = session as *const z_owned_session_t as usize;
    let from = std::thread::spawn(move || {
        let replied: &'static Seen = Box::leak(Box::default());
        get(&*(at as *const z_owned_session_t), keyexpr, replied);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while slow.started.load(Ordering::SeqCst) == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "a get from another thread never reached the session's own queryable"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    from
}

/// zenoh-pico's own test of a queryable's drop (`vendor/zenoh-pico/tests/
/// z_api_callback_drop_on_undeclare_test.c`, its local arm): another thread gets on the key of the
/// session's own queryable, and while the queryable's call runs on that thread its handle is
/// dropped. The drop returns once the call finished and the closure's drop ran. Turned red by a
/// retraction that lets the closure go under a call still running.
#[cfg(feature = "multi-thread")]
#[test]
fn a_queryable_dropped_under_a_local_call_waits_for_it() {
    let _program = crate::programs::admit();
    unsafe {
        let mut session = open_alone();
        let slow: &'static Slow = Box::leak(Box::default());
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        declare_slow(&session, c"demo/local/sq", slow, Some(&mut queryable));
        let from = get_from_another_thread(&session, c"demo/local/sq", slow);
        z_queryable_drop(z_queryable_move(&mut queryable));
        assert_eq!(
            slow.finished.load(Ordering::SeqCst),
            1,
            "the drop returned under the queryable's call"
        );
        assert_eq!(slow.drops.load(Ordering::SeqCst), 1);
        from.join().unwrap();
        z_session_drop(z_session_move(&mut session));
    }
}

/// The background arm of the test above: while the call of the session's own background
/// queryable runs on another thread, the session is closed. The close returns once the call
/// finished and the closure's drop ran, as it does for a queryable with a handle. Turned red by a
/// close that lets a background queryable's closure go under a call still running.
#[cfg(feature = "multi-thread")]
#[test]
fn a_session_closed_under_its_background_queryables_local_call_waits_for_it() {
    let _program = crate::programs::admit();
    unsafe {
        let mut session = open_alone();
        let slow: &'static Slow = Box::leak(Box::default());
        declare_slow(&session, c"demo/local/sb", slow, None);
        let from = get_from_another_thread(&session, c"demo/local/sb", slow);
        assert_eq!(
            z_close(z_session_loan_mut(&mut session), std::ptr::null()),
            Z_OK
        );
        assert_eq!(
            slow.finished.load(Ordering::SeqCst),
            1,
            "the close returned under the background queryable's call"
        );
        assert_eq!(slow.drops.load(Ordering::SeqCst), 1);
        from.join().unwrap();
        z_session_drop(z_session_move(&mut session));
    }
}

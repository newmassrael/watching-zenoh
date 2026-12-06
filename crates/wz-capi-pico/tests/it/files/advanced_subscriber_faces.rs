// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! An advanced subscriber is declared on a face however that face arrives, and
//! names itself the same on all of them.
//!
//! A C program declares an advanced subscriber and a peer is connected to the
//! session either BEFORE (the declaration goes out when the session declares it)
//! or AFTER (the registry replays it when the face comes up). The subscriber is
//! a sequence of entities — a subscription, a history query, late-publisher and
//! heartbeat subscriptions, a detection token — and the pico ABI declares a key
//! for each of them as it goes, which takes the very registry lock the replay
//! runs under. Both arrivals therefore have to declare OUTSIDE that lock, and
//! both have to name the detection token with the ONE identity the C handle
//! reports, which a replay (a different plain subscription id on every face)
//! has no reason to reproduce by itself.
//!
//! ## What is measured
//!
//! The far end is a second session that asks for the liveliness tokens under
//! one prefix, current ones included, and reports each token it is told about:
//!
//! - the subscriber declared BEFORE the peer dialled arrives, through the
//!   replay, as a token under `<key>/@adv/sub/<zid>/<eid>/_`;
//! - the one declared AFTER arrives the same way, through the live declaration;
//! - in both, `<eid>` is the id `ze_advanced_subscriber_id` reports, and the two
//!   subscribers' ids differ;
//! - undeclaring either retracts its token.
//!
//! A deadlock in either path shows as the peer never hearing the token, which is
//! why every wait below has a budget and a message naming what it waited for.
//!
//! ## What keeps the assertions non-vacuous
//!
//! Each token is asserted to ARRIVE before its identity is compared, and the
//! two subscribers are compared against each other as well as against their own
//! handles: a token that named the face's own plain subscription id would agree
//! with neither.

#![cfg(all(
    feature = "peer",
    feature = "advanced",
    feature = "liveliness",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CString};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token,
    z_liveliness_subscriber_options_default, z_liveliness_subscriber_options_t,
    z_owned_liveliness_token_t,
};

use wz_capi_pico::advanced::{
    ze_advanced_subscriber_loan, ze_advanced_subscriber_move,
    ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
    ze_declare_advanced_subscriber, ze_owned_advanced_subscriber_t,
    ze_undeclare_advanced_subscriber,
};
use wz_capi_pico::{
    z_close, z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_config_move, z_keyexpr_as_view_string, z_loaned_sample_t, z_open, z_owned_closure_sample_t,
    z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_sample_keyexpr, z_sample_kind,
    z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, z_string_data,
    z_string_len, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, z_view_string_loan, z_view_string_t,
    ze_advanced_subscriber_id, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
    Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};

use wz_runtime_tokio_test_support::free_port;

const PREFIX: &str = "demo/forms";
const PLAIN: &str = "demo/forms/plain";
const REPLAYED: &str = "demo/forms/replayed";
const LIVE: &str = "demo/forms/live";
const FILLER: &str = "demo/forms/filler";

/// What the peer was told about a liveliness token: its kind (`Z_SAMPLE_KIND_PUT` or
/// `Z_SAMPLE_KIND_DELETE`) and its key.
type Heard = (i32, String);

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, _ctx: *mut c_void) {}

/// The peer's liveliness callback: send what it is told to the test.
///
/// # Safety
/// `ctx` is the peer's `Mutex<Sender<Heard>>`, alive for as long as its subscribers are.
unsafe extern "C" fn on_heard(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let heard = &*(ctx as *const Mutex<mpsc::Sender<Heard>>);
    let mut text = String::new();
    let mut view: z_view_string_t = std::mem::zeroed();
    if z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view) == Z_OK {
        let loaned = z_view_string_loan(&view);
        let data = z_string_data(loaned);
        if !data.is_null() {
            text = String::from_utf8_lossy(std::slice::from_raw_parts(
                data as *const u8,
                z_string_len(loaned),
            ))
            .into_owned();
        }
    }
    let _ = heard.lock().unwrap().send((z_sample_kind(sample), text));
}

/// The peer: a session that dials the listener on `port`, asks for the tokens under [`PREFIX`] —
/// the plain ones and the detection ones (current ones too, so a token declared before it arrived
/// is told to it) — and reports what it hears to `heard`. Returned open, with its two liveliness
/// subscribers, for the caller to let go of.
///
/// # Safety
/// `heard` must outlive the returned subscribers.
unsafe fn open_peer(
    port: u16,
    heard: &Mutex<mpsc::Sender<Heard>>,
) -> (z_owned_session_t, [z_owned_subscriber_t; 2]) {
    let connect = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let mut session: Option<z_owned_session_t> = None;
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
        // Two liveliness subscribers, past the one a session opens with.
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                ZEXT_CONFIG_LIMITS_KEY,
                c"MAX_LIVELINESS_SUBSCRIPTIONS=2".as_ptr()
            ),
            Z_OK
        );
        let mut opened: z_owned_session_t = std::mem::zeroed();
        if z_open(&mut opened, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
            session = Some(opened);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let session = session.expect("the peer never opened");
    // Two subscriptions, because a `**` never matches a verbatim chunk (one that opens with
    // `@`): the detection tokens are under `@adv/sub`, and a pattern that does not spell it out
    // cannot see them.
    let subscribers = [format!("{PREFIX}/*"), format!("{PREFIX}/*/@adv/sub/**")].map(|pattern| {
        let pattern = CString::new(pattern).unwrap();
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, pattern.as_ptr()), Z_OK);
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        z_closure_sample(
            &mut closure,
            Some(on_heard),
            None,
            heard as *const Mutex<mpsc::Sender<Heard>> as *mut c_void,
        );
        let mut options: z_liveliness_subscriber_options_t = std::mem::zeroed();
        z_liveliness_subscriber_options_default(&mut options);
        options.history = true;
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_subscriber(
                z_session_loan(&session),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                &mut options,
            ),
            Z_OK,
            "the peer's liveliness subscriber on {pattern:?} was not declared"
        );
        subscriber
    });
    (session, subscribers)
}

/// # Safety
/// The returned session must be closed and dropped by the caller.
unsafe fn open_c_listener(port: u16) -> z_owned_session_t {
    let listen = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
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
    // The listener holds two liveliness tokens (the witness and the subscriber's detection
    // token) and up to three subscriptions (the filler's, and the subscriber's live and
    // heartbeat ones), past what a session opens with; its one application half refuses a row
    // past the limits the session was opened with.
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            ZEXT_CONFIG_LIMITS_KEY,
            c"MAX_LOCAL_TOKENS=2,MAX_SUBSCRIPTIONS=3".as_ptr()
        ),
        Z_OK
    );
    let mut zs: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut zs, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK
    );
    zs
}

/// Declare an advanced subscriber on `key` with every option that makes pico
/// declare an entity: history, late-publisher detection, heartbeat recovery and
/// detection. Returns the handle and the eid it reports.
///
/// # Safety
/// `zs` must be a live session.
unsafe fn declare_full(zs: &z_owned_session_t, key: &str) -> (ze_owned_advanced_subscriber_t, u32) {
    let key = CString::new(key).unwrap();
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);

    let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
    options.history.detect_late_publishers = true;
    options.history.max_samples = 2;
    options.recovery.is_enabled = true;
    options.recovery.last_sample_miss_detection.is_enabled = true;
    options
        .recovery
        .last_sample_miss_detection
        .periodic_queries_period_ms = 0;
    options.subscriber_detection = true;

    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(&mut closure, Some(on_sample), None, std::ptr::null_mut());
    let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
    assert_eq!(
        ze_declare_advanced_subscriber(
            z_session_loan(zs),
            &mut subscriber,
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            &mut options,
        ),
        Z_OK,
        "the advanced subscriber on {key:?} was not declared"
    );
    let eid = ze_advanced_subscriber_id(ze_advanced_subscriber_loan(&subscriber)).eid;
    (subscriber, eid)
}

/// Declare an advanced subscriber on `key` with default options: a live
/// subscription and nothing else, so it declares no token.
///
/// # Safety
/// `zs` must be a live session.
unsafe fn declare_quiet(zs: &z_owned_session_t, key: &str) -> ze_owned_advanced_subscriber_t {
    let key = CString::new(key).unwrap();
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = false;
    options.recovery.is_enabled = false;
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(&mut closure, Some(on_sample), None, std::ptr::null_mut());
    let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
    assert_eq!(
        ze_declare_advanced_subscriber(
            z_session_loan(zs),
            &mut subscriber,
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            &mut options,
        ),
        Z_OK,
        "the quiet advanced subscriber on {key:?} was not declared"
    );
    subscriber
}

/// Wait for the peer to hear something `matches`, keeping everything it hears
/// for the failure message. `None` when the budget runs out.
fn hear(
    rx: &mpsc::Receiver<Heard>,
    log: &mut Vec<Heard>,
    budget: Duration,
    matches: impl Fn(&Heard) -> bool,
) -> Option<Heard> {
    let deadline = Instant::now() + budget;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(heard) => {
                log.push(heard.clone());
                if matches(&heard) {
                    return Some(heard);
                }
            }
            Err(_) => return None,
        }
    }
    None
}

/// The `<eid>` of a detection token's key under `base`, when it is one:
/// `<base>/@adv/sub/<zid>/<eid>/_`.
fn detection_eid(base: &str, key: &str) -> Option<u32> {
    let tail = key.strip_prefix(base)?.strip_prefix("/@adv/sub/")?;
    let mut parts = tail.split('/');
    let _zid = parts.next()?;
    let eid = parts.next()?.parse().ok()?;
    (parts.next()? == "_" && parts.next().is_none()).then_some(eid)
}

/// One subscriber on a listening session and a peer that dials it, the
/// subscriber declared before the peer dials (`declare_before_dial`, arriving
/// through the replay) or after it is connected (arriving through the live
/// declaration).
fn scenario(declare_before_dial: bool) {
    let (key, arrival) = if declare_before_dial {
        (REPLAYED, "replay onto the new face")
    } else {
        (LIVE, "live declaration on a face that is already up")
    };
    let port = free_port();
    let mut session = unsafe { open_c_listener(port) };

    // THE HARNESS'S OWN WITNESS: an ordinary token, declared before the peer
    // arrives, is told to it. Without this the silence of a failing replay below
    // could be the harness's (a peer that is never told of current tokens)
    // rather than the subscriber's.
    let plain_key = CString::new(PLAIN).unwrap();
    let mut plain_ke: z_view_keyexpr_t = unsafe { std::mem::zeroed() };
    let mut plain_token: z_owned_liveliness_token_t = unsafe { std::mem::zeroed() };
    unsafe {
        assert_eq!(
            z_view_keyexpr_from_str(&mut plain_ke, plain_key.as_ptr()),
            Z_OK
        );
        assert_eq!(
            z_liveliness_declare_token(
                z_session_loan(&session),
                &mut plain_token,
                z_view_keyexpr_loan(&plain_ke),
                std::ptr::null(),
            ),
            Z_OK
        );
    }

    // A subscriber that declares nothing of its own, made first, so the one under
    // test is not the session's first and its registry id is not the small number
    // a face's own first ids happen to be.
    let filler = unsafe { declare_quiet(&session, FILLER) };

    // Declared with NO peer connected, the registry records the subscriber and
    // replays it when the face comes up.
    let before = declare_before_dial.then(|| unsafe { declare_full(&session, key) });

    let (heard_tx, heard_rx) = mpsc::channel::<Heard>();
    let heard_tx = Box::new(Mutex::new(heard_tx));
    // SAFETY: `heard_tx` outlives the peer's subscribers, undeclared below before it drops.
    let (mut peer, mut peer_subscribers) = unsafe { open_peer(port, &heard_tx) };

    let mut log: Vec<Heard> = Vec::new();
    let show = |log: &Vec<Heard>| format!("{log:?}");

    assert!(
        hear(
            &heard_rx,
            &mut log,
            Duration::from_secs(10),
            |(kind, key)| { *kind == Z_SAMPLE_KIND_PUT && key == PLAIN }
        )
        .is_some(),
        "the peer was never told of an ordinary token declared before it arrived, so \
         this harness cannot hear a current token and the replay below would be silent \
         whatever the subscriber did. heard: {}",
        show(&log)
    );

    let (mut subscriber, eid) = before.unwrap_or_else(|| unsafe { declare_full(&session, key) });

    // THE ARRIVAL. The detection token is told to the peer.
    let token = hear(
        &heard_rx,
        &mut log,
        Duration::from_secs(10),
        |(kind, heard)| *kind == Z_SAMPLE_KIND_PUT && detection_eid(key, heard).is_some(),
    )
    .unwrap_or_else(|| {
        panic!(
            "the subscriber was never announced to the peer by its {arrival}: no detection \
             token reached it. heard: {}",
            show(&log)
        )
    });
    assert_eq!(
        detection_eid(key, &token.1),
        Some(eid),
        "the token names an identity other than the one the subscriber's handle reports \
         ({arrival}), so one subscriber is two things to two observers: {}",
        show(&log)
    );

    // Its retraction reaches the peer.
    unsafe {
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
    }
    assert!(
        hear(
            &heard_rx,
            &mut log,
            Duration::from_secs(10),
            |(kind, heard)| { *kind == Z_SAMPLE_KIND_DELETE && *heard == token.1 }
        )
        .is_some(),
        "undeclaring the subscriber did not retract its token ({arrival}). heard: {}",
        show(&log)
    );

    let mut filler = filler;
    // SAFETY: each handle was made above and is let go of once; the peer's subscribers before
    // the sender their callback writes to.
    unsafe {
        for subscriber in &mut peer_subscribers {
            z_undeclare_subscriber(z_subscriber_move(subscriber));
        }
        z_close(z_session_loan_mut(&mut peer), std::ptr::null());
        z_session_drop(z_session_move(&mut peer));
        drop(heard_tx);
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut filler)),
            Z_OK
        );
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
}

/// A subscriber declared before its peer connects is announced to it, by the
/// replay, under the identity its handle reports.
#[test]
fn an_advanced_subscriber_declared_before_its_peer_connects_is_announced_by_its_identity() {
    let _program = crate::programs::admit();
    scenario(true);
}

/// The same for one declared after the peer is connected.
#[test]
fn an_advanced_subscriber_declared_after_its_peer_connects_is_announced_by_its_identity() {
    let _program = crate::programs::admit();
    scenario(false);
}

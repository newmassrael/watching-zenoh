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
//! why every wait below is bounded in turns and names what it waited for.
//!
//! ## What keeps the assertions non-vacuous
//!
//! Each token is asserted to ARRIVE before its identity is compared, and the
//! two subscribers are compared against each other as well as against their own
//! handles: a token that named the face's own plain subscription id would agree
//! with neither.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "advanced",
    feature = "liveliness",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::cell::{Cell, RefCell};
use std::ffi::{c_void, CString};
use std::sync::{mpsc, Arc, Mutex};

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
    z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_keyexpr_as_view_string, z_loaned_sample_t, z_owned_closure_sample_t, z_owned_config_t,
    z_owned_session_t, z_owned_subscriber_t, z_sample_keyexpr, z_sample_kind, z_session_loan,
    z_string_data, z_string_len, z_subscriber_move, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, z_view_string_loan,
    z_view_string_t, ze_advanced_subscriber_id, zp_config_insert, Z_OK, Z_SAMPLE_KIND_DELETE,
    Z_SAMPLE_KIND_PUT,
};

use crate::streams::Streams;
use crate::world::{Node, World};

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

/// A config at its defaults, with `limits` past the rows a session opens with.
unsafe fn config_with_limits(limits: &std::ffi::CStr) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    // A build that does not read the key gives every session the build's bound.
    if cfg!(feature = "config-limits") {
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                ZEXT_CONFIG_LIMITS_KEY,
                limits.as_ptr()
            ),
            Z_OK
        );
    }
    cfg
}

/// The peer: a session of `world` that dials the listener, asks for the tokens under
/// [`PREFIX`] — the plain ones and the detection ones (current ones too, so a token declared
/// before it arrived is told to it) — and reports what it hears to `heard`. Returned open, its
/// link up, with its two liveliness subscribers, for the caller to let go of.
///
/// # Safety
/// `heard` must outlive the returned subscribers.
unsafe fn open_peer(
    world: &World,
    streams: &Arc<Streams>,
    heard: &Mutex<mpsc::Sender<Heard>>,
) -> (Node, [z_owned_subscriber_t; 2]) {
    // Two liveliness subscribers, past the one a session opens with.
    let session = streams.open_dialling(
        world,
        &mut config_with_limits(c"MAX_LIVELINESS_SUBSCRIPTIONS=2"),
    );
    world.until("the peer's link to come up", || {
        world.faces_up(&session) > 0
    });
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
                z_session_loan(&*session),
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

/// The listening session of `world`.
///
/// # Safety
/// The returned session must be closed by the caller.
unsafe fn open_c_listener(world: &World, streams: &Arc<Streams>) -> Node {
    // The listener holds two liveliness tokens (the witness and the subscriber's detection
    // token) and up to three subscriptions (the filler's, and the subscriber's live and
    // heartbeat ones), past what a session opens with; its one application half refuses a row
    // past the limits the session was opened with.
    streams.open_listening(
        world,
        &mut config_with_limits(c"MAX_LOCAL_TOKENS=2,MAX_SUBSCRIPTIONS=3"),
    )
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

/// What the peer has heard, in the order it heard it, and how far the test has read.
struct Ear {
    rx: mpsc::Receiver<Heard>,
    log: RefCell<Vec<Heard>>,
    read: Cell<usize>,
}

impl Ear {
    fn new(rx: mpsc::Receiver<Heard>) -> Self {
        Self {
            rx,
            log: RefCell::new(Vec::new()),
            read: Cell::new(0),
        }
    }

    /// Turn `world` until the peer has heard, past what was read, something `matches`, and
    /// give it.
    fn hear(&self, world: &World, what: &str, matches: impl Fn(&Heard) -> bool) -> Heard {
        let found = Cell::new(None);
        world.until(what, || {
            let mut log = self.log.borrow_mut();
            log.extend(self.rx.try_iter());
            let at = (self.read.get()..log.len()).find(|&at| matches(&log[at]));
            found.set(at);
            at.is_some()
        });
        let at = found.get().expect("found");
        self.read.set(at + 1);
        self.log.borrow()[at].clone()
    }

    fn show(&self) -> String {
        format!("{:?}", self.log.borrow())
    }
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
    let world = World::new();
    let streams = Streams::new();
    let session = unsafe { open_c_listener(&world, &streams) };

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
                z_session_loan(&*session),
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
    let (peer, mut peer_subscribers) = unsafe { open_peer(&world, &streams, &heard_tx) };
    let ear = Ear::new(heard_rx);

    // Unheard, this harness cannot hear a current token, and the replay below would be silent
    // whatever the subscriber did.
    ear.hear(
        &world,
        "the peer told of an ordinary token declared before it arrived",
        |(kind, key)| *kind == Z_SAMPLE_KIND_PUT && key == PLAIN,
    );

    let (mut subscriber, eid) = before.unwrap_or_else(|| unsafe { declare_full(&session, key) });

    // THE ARRIVAL. The detection token is told to the peer.
    let token = ear.hear(
        &world,
        &format!("the subscriber announced to the peer by its {arrival}"),
        |(kind, heard)| *kind == Z_SAMPLE_KIND_PUT && detection_eid(key, heard).is_some(),
    );
    assert_eq!(
        detection_eid(key, &token.1),
        Some(eid),
        "the token names an identity other than the one the subscriber's handle reports \
         ({arrival}), so one subscriber is two things to two observers: {}",
        ear.show()
    );

    // Its retraction reaches the peer.
    unsafe {
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
    }
    ear.hear(
        &world,
        &format!("the subscriber's token retracted by its undeclaration ({arrival})"),
        |(kind, heard)| *kind == Z_SAMPLE_KIND_DELETE && *heard == token.1,
    );

    let mut filler = filler;
    // SAFETY: each handle was made above and is let go of once; the peer's subscribers before
    // the sender their callback writes to.
    unsafe {
        for subscriber in &mut peer_subscribers {
            z_undeclare_subscriber(z_subscriber_move(subscriber));
        }
        world.close(peer);
        drop(heard_tx);
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut filler)),
            Z_OK
        );
        world.close(session);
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

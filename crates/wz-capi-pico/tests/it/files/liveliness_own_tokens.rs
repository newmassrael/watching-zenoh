// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The liveliness tokens of a session as that session's own doors tell them: its liveliness
//! subscribers hear them come and go, its liveliness get finds them, and its advanced subscriber
//! detects the publishers declared beside it. The header states each of the three of a key, whichever
//! session holds the token.
//!
//! The sessions are of the simulated world (`crate::world`) over streams of the program's transport
//! (`crate::streams`), so every wait is a count of turns.

#![cfg(all(
    feature = "peer",
    feature = "liveliness",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr};
use std::sync::Mutex;

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token,
    z_liveliness_subscriber_options_default, z_liveliness_subscriber_options_t,
    z_liveliness_token_move, z_liveliness_undeclare_token, z_owned_liveliness_token_t,
};
use wz_capi_pico::{
    z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_keyexpr_as_view_string, z_loaned_sample_t, z_owned_closure_sample_t, z_owned_config_t,
    z_owned_session_t, z_owned_subscriber_t, z_sample_keyexpr, z_sample_kind, z_session_loan,
    z_string_data, z_string_len, z_subscriber_move, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, z_view_string_loan,
    z_view_string_t, zp_config_insert, Z_OK, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};

use crate::streams::Streams;
use crate::world::World;

/// Of each sample told, its kind and its key.
type Heard = Mutex<Vec<(i32, String)>>;

/// Records the kind and the key of `sample` in `heard`.
///
/// # Safety
/// `sample` is a live loan.
unsafe fn record(sample: *const z_loaned_sample_t, heard: &Heard) {
    let mut view: z_view_string_t = std::mem::zeroed();
    assert_eq!(
        z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view),
        Z_OK
    );
    let loaned = z_view_string_loan(&view);
    let text = std::slice::from_raw_parts(z_string_data(loaned).cast(), z_string_len(loaned));
    let text = String::from_utf8(text.to_vec()).expect("a key is text");
    heard.lock().unwrap().push((z_sample_kind(sample), text));
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, heard: *mut c_void) {
    record(sample, &*(heard as *const Heard));
}

/// The kinds `heard` holds, in the order they were told.
fn kinds(heard: &Heard) -> Vec<i32> {
    let heard = heard.lock().unwrap();
    heard.iter().map(|(kind, _)| *kind).collect()
}

/// A config whose session holds two tokens and two liveliness subscribers, past the one of each a
/// session opens with.
unsafe fn config() -> z_owned_config_t {
    let mut config = std::mem::zeroed();
    assert_eq!(z_config_default(&mut config), Z_OK);
    // A build that does not read the key gives every session the build's bound.
    if cfg!(feature = "config-limits") {
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut config),
                ZEXT_CONFIG_LIMITS_KEY,
                c"MAX_LOCAL_TOKENS=2,MAX_LIVELINESS_SUBSCRIPTIONS=2".as_ptr(),
            ),
            Z_OK
        );
    }
    config
}

/// [`config`] of a session that answers a peer's liveliness get with its tokens.
#[cfg(all(
    feature = "liveliness-get",
    feature = "interest-answer",
    feature = "config-policy"
))]
unsafe fn answering() -> z_owned_config_t {
    let mut answers = config();
    assert_eq!(
        wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(&mut answers),
            c"interest-answer".as_ptr(),
            c"on".as_ptr(),
        ),
        Z_OK
    );
    answers
}

/// Runs `with` on a view of `key`.
unsafe fn on_key<R>(key: &CStr, with: impl FnOnce(&z_view_keyexpr_t) -> R) -> R {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
    with(&view)
}

/// The closure that records in `heard`, which outlives what is declared with it.
unsafe fn recording(heard: &Heard) -> z_owned_closure_sample_t {
    let mut closure = std::mem::zeroed();
    let context = std::ptr::from_ref(heard).cast_mut().cast();
    assert_eq!(
        z_closure_sample(&mut closure, Some(on_sample), None, context),
        Z_OK
    );
    closure
}

unsafe fn token(session: &z_owned_session_t, key: &CStr) -> z_owned_liveliness_token_t {
    let mut token = std::mem::zeroed();
    let declared = on_key(key, |key| {
        let key = z_view_keyexpr_loan(key);
        z_liveliness_declare_token(z_session_loan(session), &mut token, key, std::ptr::null())
    });
    assert_eq!(declared, Z_OK, "the token on {key:?}");
    token
}

unsafe fn undeclare(mut token: z_owned_liveliness_token_t) {
    assert_eq!(
        z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
        Z_OK
    );
}

/// A liveliness subscriber of `session` on `key`, told of the tokens that stand where `history`.
unsafe fn subscriber(
    session: &z_owned_session_t,
    key: &CStr,
    history: bool,
    heard: &Heard,
) -> z_owned_subscriber_t {
    let mut options: z_liveliness_subscriber_options_t = std::mem::zeroed();
    assert_eq!(z_liveliness_subscriber_options_default(&mut options), Z_OK);
    options.history = history;
    let mut closure = recording(heard);
    let mut subscriber = std::mem::zeroed();
    let declared = on_key(key, |key| {
        z_liveliness_declare_subscriber(
            z_session_loan(session),
            &mut subscriber,
            z_view_keyexpr_loan(key),
            z_closure_sample_move(&mut closure),
            &mut options,
        )
    });
    assert_eq!(declared, Z_OK, "the subscriber on {key:?}");
    subscriber
}

unsafe fn undeclare_subscriber(mut subscriber: z_owned_subscriber_t) {
    assert_eq!(
        z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
        Z_OK
    );
}

/// A session's own token is told to its own liveliness subscriber within the calls that declare and
/// undeclare it, no other session being there, and one declared before the subscriber is told to it
/// where it asks for the tokens that stand. A token off the key is told to neither. Turned red by an
/// open that states the engine tells no session of its own tokens, or by a history of the peers'
/// tokens alone.
#[test]
fn a_sessions_liveliness_subscriber_hears_its_own_token_come_and_go() {
    let _program = crate::programs::admit();
    let (news, standing) = (Heard::default(), Heard::default());
    // SAFETY: every value is a live local of this frame, let go of once, at its end.
    unsafe {
        let world = World::new();
        let session = Streams::new().open_listening(&world, &mut config());
        let first = subscriber(&session, c"wz/own/*", false, &news);
        let on = token(&session, c"wz/own/a");
        let off = token(&session, c"wz/elsewhere/a");
        let on_a = |kind| (kind, "wz/own/a".to_owned());
        assert_eq!(*news.lock().unwrap(), [on_a(Z_SAMPLE_KIND_PUT)]);
        let second = subscriber(&session, c"wz/own/*", true, &standing);
        assert_eq!(*standing.lock().unwrap(), [on_a(Z_SAMPLE_KIND_PUT)]);
        undeclare(on);
        undeclare(off);
        for heard in [&news, &standing] {
            assert_eq!(
                *heard.lock().unwrap(),
                [on_a(Z_SAMPLE_KIND_PUT), on_a(Z_SAMPLE_KIND_DELETE)]
            );
        }
        undeclare_subscriber(second);
        undeclare_subscriber(first);
        world.close(session);
    }
}

/// A token a session holds on a key its peer holds one on is told beside the peer's, each token's
/// coming and going, in the news and in the history. Turned red by a session told of keys, which
/// passes the second token over.
#[test]
fn an_own_token_and_a_peers_on_one_key_are_each_told() {
    let _program = crate::programs::admit();
    let (news, standing) = (Heard::default(), Heard::default());
    // SAFETY: every value is a live local of this frame, let go of once, at its end.
    unsafe {
        let world = World::new();
        let streams = Streams::new();
        let peer = streams.open_listening(&world, &mut config());
        let session = streams.open_dialling(&world, &mut config());
        world.until("both links to come up", || {
            world.faces_up(&peer) > 0 && world.faces_up(&session) > 0
        });
        let first = subscriber(&session, c"wz/both", false, &news);
        world.for_ms(100);
        let far = token(&peer, c"wz/both");
        world.until("the peer's token", || kinds(&news).len() == 1);
        let own = token(&session, c"wz/both");
        assert_eq!(kinds(&news), [Z_SAMPLE_KIND_PUT; 2]);
        let second = subscriber(&session, c"wz/both", true, &standing);
        world.for_ms(100);
        assert_eq!(kinds(&standing), [Z_SAMPLE_KIND_PUT; 2]);
        undeclare(own);
        undeclare(far);
        for heard in [&news, &standing] {
            world.until("both tokens to go", || kinds(heard).len() == 4);
            assert_eq!(kinds(heard)[2..], [Z_SAMPLE_KIND_DELETE; 2]);
        }
        undeclare_subscriber(second);
        undeclare_subscriber(first);
        world.close(session);
        world.close(peer);
    }
}

/// What a liveliness get of `session` on `key` is answered with once it is over, in the order of the
/// keys.
///
/// # Safety
/// `session` is an open session of `world`.
#[cfg(feature = "liveliness-get")]
unsafe fn got(world: &World, session: &z_owned_session_t, key: &CStr) -> Vec<(i32, String)> {
    use std::sync::atomic::{AtomicBool, Ordering};

    use wz_capi_pico::liveliness::{
        z_liveliness_get, z_liveliness_get_options_default, z_liveliness_get_options_t,
    };
    use wz_capi_pico::{
        z_closure_reply, z_closure_reply_move, z_loaned_reply_t, z_owned_closure_reply_t,
        z_reply_is_ok, z_reply_ok,
    };

    /// What a get was answered with, and whether it is over.
    #[derive(Default)]
    struct Answers {
        heard: Heard,
        over: AtomicBool,
    }
    unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, answers: *mut c_void) {
        assert!(z_reply_is_ok(reply));
        record(z_reply_ok(reply), &(*(answers as *const Answers)).heard);
    }
    unsafe extern "C" fn on_over(answers: *mut c_void) {
        (*(answers as *const Answers))
            .over
            .store(true, Ordering::SeqCst);
    }

    let answers = Answers::default();
    let mut options: z_liveliness_get_options_t = std::mem::zeroed();
    assert_eq!(z_liveliness_get_options_default(&mut options), Z_OK);
    let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
    let context = std::ptr::from_ref(&answers).cast_mut().cast();
    assert_eq!(
        z_closure_reply(&mut closure, Some(on_reply), Some(on_over), context),
        Z_OK
    );
    let asked = on_key(key, |key| {
        z_liveliness_get(
            z_session_loan(session),
            z_view_keyexpr_loan(key),
            z_closure_reply_move(&mut closure),
            &mut options,
        )
    });
    assert_eq!(asked, Z_OK);
    world.until("the get to end", || answers.over.load(Ordering::SeqCst));
    let mut found = answers.heard.lock().unwrap().clone();
    found.sort();
    found
}

/// A liveliness get of a session with no peer finds the session's own token until it goes, the two
/// it holds on one key answered once. Turned red by a get that asks the peers alone, or by one that
/// hands a key for each token on it.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_liveliness_get_finds_the_key_of_its_sessions_own_tokens_once() {
    let _program = crate::programs::admit();
    // SAFETY: every value is a live local of this frame, let go of once, at its end.
    unsafe {
        let world = World::new();
        let session = Streams::new().open_listening(&world, &mut config());
        let tokens = [
            token(&session, c"wz/get/own"),
            token(&session, c"wz/get/own"),
        ];
        assert_eq!(
            got(&world, &session, c"wz/get/*"),
            [(Z_SAMPLE_KIND_PUT, "wz/get/own".to_owned())]
        );
        assert_eq!(got(&world, &session, c"wz/elsewhere/*"), []);
        for token in tokens {
            undeclare(token);
        }
        assert_eq!(got(&world, &session, c"wz/get/*"), []);
        world.close(session);
    }
}

/// A liveliness get finds the tokens of the session that asks beside those its peer answers with,
/// and a key both sessions hold a token on answers once. Turned red by a get that hands a peer's
/// answer on a key its own session answered, or by one that asks the peers alone.
#[cfg(all(
    feature = "liveliness-get",
    feature = "interest-answer",
    feature = "config-policy"
))]
#[test]
fn a_liveliness_get_finds_each_key_its_session_or_a_peer_holds_once() {
    let _program = crate::programs::admit();
    // SAFETY: every value is a live local of this frame, let go of once, at its end.
    unsafe {
        let world = World::new();
        let streams = Streams::new();
        let peer = streams.open_listening(&world, &mut answering());
        let asker = streams.open_dialling(&world, &mut config());
        world.until("both links to come up", || {
            world.faces_up(&peer) > 0 && world.faces_up(&asker) > 0
        });
        let tokens = [
            token(&peer, c"wz/get/both"),
            token(&peer, c"wz/get/peer"),
            token(&asker, c"wz/get/both"),
            token(&asker, c"wz/get/own"),
        ];
        world.for_ms(100);
        assert_eq!(
            got(&world, &asker, c"wz/get/*"),
            ["wz/get/both", "wz/get/own", "wz/get/peer"]
                .map(|key| (Z_SAMPLE_KIND_PUT, key.to_owned()))
        );
        for token in tokens {
            undeclare(token);
        }
        world.close(asker);
        world.close(peer);
    }
}

/// The own tokens a liveliness get finds are handed with nothing of the session held: the callback
/// declares and retracts a token of the same session, and the get goes on to its peers. Turned red
/// by a walk that calls under the session's lock (`Session::hand_known_tokens`), which the
/// declaration would wait on for good.
#[cfg(all(
    feature = "liveliness-get",
    feature = "interest-answer",
    feature = "config-policy"
))]
#[test]
fn a_callback_told_an_own_token_by_a_get_may_call_its_session() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use wz_capi_pico::liveliness::z_liveliness_get;
    use wz_capi_pico::{
        z_closure_reply, z_closure_reply_move, z_loaned_reply_t, z_owned_closure_reply_t,
        z_reply_is_ok,
    };

    let _program = crate::programs::admit();

    /// The session asked, and what its get was answered with.
    struct Asked {
        session: *const z_owned_session_t,
        replies: AtomicUsize,
        over: AtomicBool,
    }
    unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, asked: *mut c_void) {
        assert!(z_reply_is_ok(reply));
        let asked = &*(asked as *const Asked);
        asked.replies.fetch_add(1, Ordering::SeqCst);
        undeclare(token(&*asked.session, c"wz/elsewhere/within"));
    }
    unsafe extern "C" fn on_over(asked: *mut c_void) {
        (*(asked as *const Asked))
            .over
            .store(true, Ordering::SeqCst);
    }

    // SAFETY: every value is a live local of this frame, let go of once, at its end.
    unsafe {
        let world = World::new();
        let streams = Streams::new();
        let peer = streams.open_listening(&world, &mut answering());
        let asker = streams.open_dialling(&world, &mut config());
        world.until("both links to come up", || {
            world.faces_up(&peer) > 0 && world.faces_up(&asker) > 0
        });
        let tokens = [token(&peer, c"wz/get/peer"), token(&asker, c"wz/get/own")];
        world.for_ms(100);
        let asked = Asked {
            session: &raw const *asker,
            replies: AtomicUsize::new(0),
            over: AtomicBool::new(false),
        };
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        let context = std::ptr::from_ref(&asked).cast_mut().cast();
        assert_eq!(
            z_closure_reply(&mut closure, Some(on_reply), Some(on_over), context),
            Z_OK
        );
        let rc = on_key(c"wz/get/*", |key| {
            z_liveliness_get(
                z_session_loan(&*asker),
                z_view_keyexpr_loan(key),
                z_closure_reply_move(&mut closure),
                std::ptr::null_mut(),
            )
        });
        assert_eq!(rc, Z_OK);
        assert_eq!(
            asked.replies.load(Ordering::SeqCst),
            1,
            "its own, in the call"
        );
        world.until("the get to end", || asked.over.load(Ordering::SeqCst));
        assert_eq!(asked.replies.load(Ordering::SeqCst), 2, "and its peer's");
        for token in tokens {
            undeclare(token);
        }
        world.close(asker);
        world.close(peer);
    }
}

/// An advanced subscriber detects a publisher declared in its own session as it detects a peer's:
/// one token each, told as it comes and as it goes. Turned red by an open that states the engine
/// tells no session of its own tokens.
#[cfg(feature = "advanced")]
#[test]
fn an_advanced_subscriber_detects_a_publisher_of_its_own_session() {
    use wz_capi_pico::advanced::{
        ze_advanced_publisher_move, ze_advanced_publisher_options_default,
        ze_advanced_publisher_options_t, ze_advanced_subscriber_detect_publishers,
        ze_advanced_subscriber_loan, ze_advanced_subscriber_move,
        ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
        ze_declare_advanced_publisher, ze_declare_advanced_subscriber,
        ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t,
        ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
    };

    let _program = crate::programs::admit();

    unsafe extern "C" fn ignore(_: *const z_loaned_sample_t, _: *mut c_void) {}
    /// A detectable publisher of `session` on the key both sessions publish.
    unsafe fn publisher(session: &z_owned_session_t) -> ze_owned_advanced_publisher_t {
        let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.publisher_detection = true;
        let mut publisher = std::mem::zeroed();
        let declared = on_key(c"wz/detect", |key| {
            let key = z_view_keyexpr_loan(key);
            ze_declare_advanced_publisher(z_session_loan(session), &mut publisher, key, &options)
        });
        assert_eq!(declared, Z_OK);
        publisher
    }
    unsafe fn undeclare_publisher(mut publisher: ze_owned_advanced_publisher_t) {
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
            Z_OK
        );
    }

    let heard = Heard::default();
    // SAFETY: every value is a live local of this frame, let go of once, at its end.
    unsafe {
        let world = World::new();
        let streams = Streams::new();
        let peer = streams.open_listening(&world, &mut config());
        let session = streams.open_dialling(&world, &mut config());
        world.until("both links to come up", || {
            world.faces_up(&peer) > 0 && world.faces_up(&session) > 0
        });
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(ignore), None, std::ptr::null_mut()),
            Z_OK
        );
        let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut options);
        let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
        let declared = on_key(c"wz/detect", |key| {
            ze_declare_advanced_subscriber(
                z_session_loan(&*session),
                &mut subscriber,
                z_view_keyexpr_loan(key),
                z_closure_sample_move(&mut closure),
                &mut options,
            )
        });
        assert_eq!(declared, Z_OK);
        let mut closure = recording(&heard);
        let mut detector = std::mem::zeroed();
        assert_eq!(
            ze_advanced_subscriber_detect_publishers(
                ze_advanced_subscriber_loan(&subscriber),
                &mut detector,
                z_closure_sample_move(&mut closure),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        world.for_ms(100);

        const PUT: i32 = Z_SAMPLE_KIND_PUT;
        const DELETE: i32 = Z_SAMPLE_KIND_DELETE;
        let own = publisher(&session);
        world.for_ms(100);
        assert_eq!(kinds(&heard), [PUT], "the publisher beside it");
        let far = publisher(&peer);
        world.until("the peer's publisher", || kinds(&heard) == [PUT, PUT]);
        undeclare_publisher(own);
        assert_eq!(kinds(&heard), [PUT, PUT, DELETE], "the one beside it gone");
        undeclare_publisher(far);
        world.until("the peer's gone", || {
            kinds(&heard) == [PUT, PUT, DELETE, DELETE]
        });

        undeclare_subscriber(detector);
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        world.close(session);
        world.close(peer);
    }
}

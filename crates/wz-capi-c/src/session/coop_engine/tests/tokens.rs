// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Liveliness through the doors, on sessions of this library that meet in the simulated world
//! (`crate::sim_world`): what a token's coming and going tells a subscriber and answers a get, read
//! once the world rests or the get ended, with no wait on the host's clock.

#[cfg(feature = "interest-answer")]
use super::pair::across;
#[cfg(all(feature = "interest-answer", feature = "liveliness-get"))]
use super::pair::{across_where, Acts};
use super::pair::{on_key, undeclare_subscriber};
use super::*;
use crate::sim_world::World;

/// What a liveliness subscriber was told: how many tokens appeared and how many went away.
#[derive(Default)]
struct Tokens {
    alive: std::sync::atomic::AtomicUsize,
    gone: std::sync::atomic::AtomicUsize,
}

unsafe extern "C" fn count_tokens(
    sample: *const crate::abi::z_loaned_sample_t,
    context: *mut std::ffi::c_void,
) {
    use std::sync::atomic::Ordering::SeqCst;
    // SAFETY: the context is a leaked `Tokens` of the test's; the sample is live for the call.
    unsafe {
        let tokens = &*(context as *const Tokens);
        match crate::sample::z_sample_kind(sample) {
            crate::abi::Z_SAMPLE_KIND_PUT => tokens.alive.fetch_add(1, SeqCst),
            crate::abi::Z_SAMPLE_KIND_DELETE => tokens.gone.fetch_add(1, SeqCst),
            _ => 0,
        };
    }
}

/// A token of `key` on `session`.
fn token_of(session: &z_owned_session_t, key: &str) -> crate::abi::z_owned_liveliness_token_t {
    on_key(key, |ke| {
        // SAFETY: the token is a local handed on; the session and the key stand for the call.
        unsafe {
            let mut token: crate::abi::z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                crate::liveliness::z_liveliness_declare_token(
                    z_session_loan(session),
                    &mut token,
                    ke,
                    std::ptr::null()
                ),
                Z_OK
            );
            token
        }
    })
}

fn retract(mut token: crate::abi::z_owned_liveliness_token_t) {
    // SAFETY: a token the test declared, moved in.
    let undeclared = unsafe {
        crate::liveliness::z_liveliness_undeclare_token(
            (&mut token as *mut crate::abi::z_owned_liveliness_token_t)
                .cast::<crate::abi::z_moved_liveliness_token_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

/// A liveliness subscriber of `key` on `session`, told of the tokens that stand where `history`
/// asks for them, and what it was told.
fn watcher_of(
    session: &z_owned_session_t,
    key: &str,
    history: bool,
) -> (crate::abi::z_owned_subscriber_t, &'static Tokens) {
    let tokens: &'static Tokens = Box::leak(Box::default());
    let watcher = on_key(key, |ke| {
        // SAFETY: the closure, the options and the subscriber are locals handed on; the context is
        // 'static, and the session and the key stand for the call.
        unsafe {
            let mut closure: crate::abi::z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(count_tokens),
                None,
                (tokens as *const Tokens).cast_mut().cast(),
            );
            let mut options = crate::liveliness::z_liveliness_subscriber_options_t { history };
            let mut subscriber: crate::abi::z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::liveliness::z_liveliness_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut crate::abi::z_owned_closure_sample_t)
                        .cast::<crate::abi::z_moved_closure_sample_t>(),
                    &mut options,
                ),
                Z_OK
            );
            subscriber
        }
    });
    (watcher, tokens)
}

/// A liveliness get is answered once with the token the other of two sessions that meet holds.
/// Turned red by a session that answers no get of the other's.
///
/// A plain peer that asks for its client's token is left out. It asks a client nothing, as zenoh's
/// does, but zenoh's answers with the token its client declared to it
/// (`zenoh/src/net/routing/dispatcher/interests.rs` @ `hats[region].send_current_tokens(`) and this
/// engine's `issue_get` answers with its own alone: the fix of that takes the condition out.
#[cfg(all(feature = "interest-answer", feature = "liveliness-get"))]
#[test]
fn a_token_that_stands_answers_the_other_sessions_get() {
    use std::sync::atomic::Ordering::SeqCst;

    const ON: &str = "wz/coop/standing";
    across_where(
        |meeting, holds| {
            meeting.gateway.is_some() || meeting.dialler != "client" || holds != Acts::Dialler
        },
        |world, holding, asking| {
            let token = token_of(holding, ON);
            world.turns_to_rest();
            let asked: &'static Answered = Box::leak(Box::default());
            let taken = on_key(ON, |ke| {
                // SAFETY: the session and the key stand for the call; the context is 'static.
                unsafe { get_tokens(asking, ke, asked) }
            });
            assert_eq!(taken, Z_OK);
            world.turns_until("the get ends", || asked.ended.load(SeqCst) == 1);
            assert_eq!(asked.replies.load(SeqCst), 1);
            retract(token);
        },
    );
}

/// A subscriber that asks for the tokens that stand is told once of the one the other of two
/// sessions that meet holds, and once of its retraction; one that does not ask is told of no token
/// that stood before it. Turned red by a history that is not asked for, or one given unasked.
#[cfg(feature = "interest-answer")]
#[test]
fn a_token_that_stands_is_told_to_a_subscriber_that_asks_for_it() {
    use std::sync::atomic::Ordering::SeqCst;

    const ON: &str = "wz/coop/standing";
    across(|world, holding, asking| {
        let token = token_of(holding, ON);
        world.turns_to_rest();
        let (with_history, told) = watcher_of(asking, ON, true);
        let (without, told_without) = watcher_of(asking, ON, false);
        world.turns_to_rest();
        assert_eq!(told.alive.load(SeqCst), 1, "what stands");
        assert_eq!(told_without.alive.load(SeqCst), 0, "not asked for");
        retract(token);
        world.turns_to_rest();
        assert_eq!(told.gone.load(SeqCst), 1);
        for watcher in [with_history, without] {
            undeclare_subscriber(watcher);
        }
    });
}

/// A token the peer declares is told to the client's liveliness subscriber as a PUT, and its
/// retraction as a DELETE, whether the program undeclares the token or drops it; the doors
/// answer a session that is not there with `Z_ENULL`, the token left in its gravestone state
/// and the subscriber's closure let go of once. The subscriber asks for the tokens that stand
/// as well (`history`), so a token declared before its question arrives is told too. Turned
/// red by a token or a subscription declared beside the port, or a token whose undeclaration
/// or drop does not retract it.
#[test]
fn a_peers_token_is_told_to_a_clients_liveliness_subscriber_until_it_goes() {
    use std::sync::atomic::Ordering::SeqCst;

    use crate::abi::{
        z_moved_closure_sample_t, z_moved_liveliness_token_t, z_moved_subscriber_t,
        z_owned_closure_sample_t, z_owned_liveliness_token_t, z_owned_subscriber_t,
        z_view_keyexpr_t,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::liveliness::{
        z_internal_liveliness_token_check, z_liveliness_declare_subscriber,
        z_liveliness_declare_token, z_liveliness_subscriber_options_t, z_liveliness_token_drop,
        z_liveliness_undeclare_token,
    };

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let tokens: &'static Tokens = Box::leak(Box::default());
    let dropped = std::sync::atomic::AtomicUsize::new(0);
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
    // the subscriber's context is 'static.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ],
            "the peer listens",
        );
        let client = world.opened(
            &[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ],
            "the client reaches the peer",
        );
        world.turns_to_rest();

        let text = CString::new("wz/coop/alive").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);

        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        crate::sub::z_closure_sample(
            &mut closure,
            Some(count_tokens),
            None,
            (tokens as *const Tokens).cast_mut().cast(),
        );
        let mut options = z_liveliness_subscriber_options_t { history: true };
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_subscriber(
                z_session_loan(&*client),
                &mut subscriber,
                ke,
                (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
                &mut options,
            ),
            Z_OK
        );

        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_token(z_session_loan(&*peer), &mut token, ke, std::ptr::null()),
            Z_OK
        );
        world.turns_to_rest();
        assert_eq!(
            tokens.alive.load(SeqCst),
            1,
            "the token was told to the client"
        );
        assert_eq!(
            tokens.gone.load(SeqCst),
            0,
            "no retraction while the token stands"
        );
        assert_eq!(
            z_liveliness_undeclare_token(
                (&mut token as *mut z_owned_liveliness_token_t)
                    .cast::<z_moved_liveliness_token_t>()
            ),
            Z_OK
        );
        assert!(!z_internal_liveliness_token_check(&token), "a gravestone");
        world.turns_to_rest();
        assert_eq!(
            tokens.gone.load(SeqCst),
            1,
            "the undeclaration was told to the client"
        );

        let mut dropped_token: z_owned_liveliness_token_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_token(
                z_session_loan(&*peer),
                &mut dropped_token,
                ke,
                std::ptr::null()
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert_eq!(tokens.alive.load(SeqCst), 2, "the second token");
        z_liveliness_token_drop(
            (&mut dropped_token as *mut z_owned_liveliness_token_t)
                .cast::<z_moved_liveliness_token_t>(),
        );
        world.turns_to_rest();
        assert_eq!(tokens.gone.load(SeqCst), 2, "the drop retracted the token");

        let missing: z_owned_session_t = std::mem::zeroed();
        let mut refused: z_owned_liveliness_token_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_token(
                z_session_loan(&missing),
                &mut refused,
                ke,
                std::ptr::null()
            ),
            Z_ENULL
        );
        assert!(!z_internal_liveliness_token_check(&refused), "a gravestone");
        let mut refused_closure: z_owned_closure_sample_t = std::mem::zeroed();
        crate::sub::z_closure_sample(
            &mut refused_closure,
            Some(count_tokens),
            Some(count_drop),
            (&dropped as *const std::sync::atomic::AtomicUsize)
                .cast_mut()
                .cast(),
        );
        let mut refused_subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_subscriber(
                z_session_loan(&missing),
                &mut refused_subscriber,
                ke,
                (&mut refused_closure as *mut z_owned_closure_sample_t)
                    .cast::<z_moved_closure_sample_t>(),
                std::ptr::null_mut(),
            ),
            Z_ENULL
        );
        assert_eq!(
            dropped.load(SeqCst),
            1,
            "the refused closure was let go of once"
        );

        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
        world.end([client, peer]);
    }
}

/// A client's liveliness get through the doors is asked of the peer its link reaches and ends:
/// the call answers `Z_OK` and the get's closure is let go of once, within the get's deadline
/// and a bound that only names a stall. Whether the peer answers with its tokens is the
/// answering end's (`interest-answer`, the test after this one), so no count of replies is
/// read. Turned red by a get the engine refuses, or one whose end never comes.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_clients_liveliness_get_is_asked_of_its_peer_and_ends() {
    use crate::abi::z_view_keyexpr_t;
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use std::sync::atomic::Ordering::SeqCst;

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let asked: &'static Answered = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ],
            "the peer listens",
        );
        let client = world.opened(
            &[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ],
            "the client reaches the peer",
        );
        world.turns_to_rest();
        let key = CString::new("wz/coop/alive").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);

        assert_eq!(get_tokens(&client, z_view_keyexpr_loan(&view), asked), Z_OK);
        world.turns_until("the get ends", || asked.ended.load(SeqCst) != 0);
        assert_eq!(asked.ended.load(SeqCst), 1, "the get ended once");
        world.end([client, peer]);
    }
}

/// A client's liveliness get is answered with no token where its peer's open states the
/// `interest-answer` policy off, the CONTROL, as zenoh-pico's unicast session answers no
/// Interest, and with the one token the peer holds on the key where its open states nothing,
/// as zenoh-c's peer answers the Interest the get asks; the get ends once either way. Both in
/// this binary, the policy and not a build choosing. In a build whose peer routes for its clients
/// (`router-node`) the peer answers under the policy off as well: a node that answers no other
/// Interest answers a liveliness get, as nothing it tells unasked ends one. Turned red by an
/// engine that leaves a link's Interest unanswered under the policy on (no reply), by one that
/// answers it past the policy off (a reply), or by a node of that policy that leaves it unanswered.
#[cfg(all(feature = "interest-answer", feature = "liveliness-get"))]
#[test]
fn a_clients_liveliness_get_is_answered_by_its_peer_only_under_the_policy() {
    use crate::abi::{z_moved_liveliness_token_t, z_owned_liveliness_token_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::liveliness::{z_liveliness_declare_token, z_liveliness_undeclare_token};
    use std::sync::atomic::Ordering::SeqCst;

    let held = CString::new("wz/coop/answered/a").unwrap();
    let asked = CString::new("wz/coop/answered/**").unwrap();
    for (stated, replies) in [
        (
            Some(r#"{ policies: { "interest-answer": "off" } }"#),
            usize::from(cfg!(feature = "router-node")),
        ),
        (None, 1),
    ] {
        let world = World::new();
        let endpoint = format!("[\"{}\"]", World::locator(0));
        let mut entries = vec![
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", endpoint.clone()),
        ];
        if let Some(object) = stated {
            entries.push(("zext", object.to_owned()));
        }
        let answered: &'static Answered = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by
        // move; the get's context is 'static.
        unsafe {
            let peer = world.opened(&entries, &format!("{stated:?}: the peer listens"));
            let mut on: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut on, held.as_ptr()), Z_OK);
            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&*peer),
                    &mut token,
                    z_view_keyexpr_loan(&on),
                    std::ptr::null()
                ),
                Z_OK
            );
            let client = world.opened(
                &[
                    ("mode", "\"client\"".to_owned()),
                    ("connect/endpoints", endpoint),
                ],
                &format!("{stated:?}: the client reaches the peer"),
            );
            world.turns_to_rest();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, asked.as_ptr()), Z_OK);

            assert_eq!(
                get_tokens(&client, z_view_keyexpr_loan(&view), answered),
                Z_OK
            );
            world.turns_until(&format!("{stated:?}: the get ended"), || {
                answered.ended.load(SeqCst) == 1
            });
            assert_eq!(answered.replies.load(SeqCst), replies, "{stated:?}");

            assert_eq!(
                z_liveliness_undeclare_token(
                    (&mut token as *mut z_owned_liveliness_token_t)
                        .cast::<z_moved_liveliness_token_t>()
                ),
                Z_OK
            );
            world.end([client, peer]);
        }
    }
}

/// A session's liveliness get is answered with the session's own tokens on its key though no
/// peer is linked, as zenoh's session answers it: one reply for the token on the key and none
/// for the token off it, and none once that token was undeclared, the get ending once each
/// time. Turned red by an open that states the cooperative engine's `liveliness_to_self` off,
/// or a snapshot that asks the session's peers alone.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_sessions_liveliness_get_finds_its_own_token_until_it_goes() {
    use crate::abi::{z_moved_liveliness_token_t, z_owned_liveliness_token_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::liveliness::{z_liveliness_declare_token, z_liveliness_undeclare_token};
    use std::sync::atomic::Ordering::SeqCst;

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
    // each get's context is 'static.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ],
            "the peer listens",
        );
        world.turns_to_rest();
        let view_of = |text: &CString| {
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
            view
        };
        let (on, off, asked) = (
            CString::new("wz/coop/self/a").unwrap(),
            CString::new("wz/coop/elsewhere").unwrap(),
            CString::new("wz/coop/self/**").unwrap(),
        );
        let (on, off, asked) = (view_of(&on), view_of(&off), view_of(&asked));
        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_token(
                z_session_loan(&*peer),
                &mut token,
                z_view_keyexpr_loan(&on),
                std::ptr::null()
            ),
            Z_OK
        );
        let mut elsewhere: z_owned_liveliness_token_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_token(
                z_session_loan(&*peer),
                &mut elsewhere,
                z_view_keyexpr_loan(&off),
                std::ptr::null()
            ),
            Z_OK
        );

        let found: &'static Answered = Box::leak(Box::default());
        assert_eq!(get_tokens(&peer, z_view_keyexpr_loan(&asked), found), Z_OK);
        world.turns_until("the get ended", || found.ended.load(SeqCst) == 1);
        assert_eq!(found.replies.load(SeqCst), 1, "the token on the key alone");

        assert_eq!(
            z_liveliness_undeclare_token(
                (&mut token as *mut z_owned_liveliness_token_t)
                    .cast::<z_moved_liveliness_token_t>()
            ),
            Z_OK
        );
        let gone: &'static Answered = Box::leak(Box::default());
        assert_eq!(get_tokens(&peer, z_view_keyexpr_loan(&asked), gone), Z_OK);
        world.turns_until("the second get ended", || gone.ended.load(SeqCst) == 1);
        assert_eq!(gone.replies.load(SeqCst), 0, "CONTROL: the token went");
        assert_eq!(
            z_liveliness_undeclare_token(
                (&mut elsewhere as *mut z_owned_liveliness_token_t)
                    .cast::<z_moved_liveliness_token_t>()
            ),
            Z_OK
        );
        world.end([peer]);
    }
}

/// A session's own liveliness subscriber hears the session's own token on its key appear and
/// go, inside the calls that declare and retract it, as zenoh's session tells it, and nothing of
/// its token off the key. Turned red by an open that states the cooperative engine's
/// `liveliness_to_self` off, or an engine that tells its own subscribers nothing.
#[test]
fn a_sessions_liveliness_subscriber_hears_its_own_token_come_and_go() {
    use crate::abi::{
        z_moved_closure_sample_t, z_moved_liveliness_token_t, z_moved_subscriber_t,
        z_owned_closure_sample_t, z_owned_liveliness_token_t, z_owned_subscriber_t,
        z_view_keyexpr_t,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::liveliness::{
        z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_undeclare_token,
    };
    use std::sync::atomic::Ordering::SeqCst;

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let heard: &'static Heard = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
    // the closure's context is 'static.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ],
            "the peer listens",
        );
        world.turns_to_rest();
        let view_of = |text: &CString| {
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
            view
        };
        let (on, off, watched) = (
            CString::new("wz/coop/own/a").unwrap(),
            CString::new("wz/coop/elsewhere").unwrap(),
            CString::new("wz/coop/own/**").unwrap(),
        );
        let (on, off, watched) = (view_of(&on), view_of(&off), view_of(&watched));

        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        crate::sub::z_closure_sample(
            &mut closure,
            Some(hear),
            None,
            (heard as *const Heard).cast_mut().cast(),
        );
        let mut watcher: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_subscriber(
                z_session_loan(&*peer),
                &mut watcher,
                z_view_keyexpr_loan(&watched),
                (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        let declare = |view: &z_view_keyexpr_t| {
            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&*peer),
                    &mut token,
                    z_view_keyexpr_loan(view),
                    std::ptr::null()
                ),
                Z_OK
            );
            token
        };
        let undeclare = |mut token: z_owned_liveliness_token_t| {
            assert_eq!(
                z_liveliness_undeclare_token(
                    (&mut token as *mut z_owned_liveliness_token_t)
                        .cast::<z_moved_liveliness_token_t>()
                ),
                Z_OK
            );
        };
        let token = declare(&on);
        assert_eq!(heard.samples.load(SeqCst), 1, "the token on the key came");
        let elsewhere = declare(&off);
        undeclare(token);
        assert_eq!(heard.samples.load(SeqCst), 2, "and went");
        undeclare(elsewhere);
        assert_eq!(
            heard.samples.load(SeqCst),
            2,
            "CONTROL: the token off the key is heard neither coming nor going"
        );

        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut watcher as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
        world.end([peer]);
    }
}

/// A liveliness subscriber of a peer two peers dial, each holding a token on the same key, is told
/// the key once when the first token arrives, nothing while either token is held, and the key's
/// going when the last of them is retracted: the one upstream's router gives the session's own face
/// (`zenoh/src/net/routing/hat/peer/token.rs` @ `fn maybe_propagate_token(`,
/// `zenoh/src/net/routing/dispatcher/token.rs` @ `pub(crate) fn undeclare_token(`). Two sessions
/// opened alike number their first token alike, so the two tokens reach the listener under one id,
/// each over its own face; the CONTROL gives the second session's token another id by a token off
/// the key declared first. Turned red by a subscriber told of each token, which hears the key come
/// twice and go at the first retraction.
#[test]
fn a_key_two_peers_hold_goes_with_the_last_of_them() {
    use std::sync::atomic::Ordering::SeqCst;

    const KEY: &str = "wz/coop/two/holders";
    for two_ids in [false, true] {
        let world = World::new();
        let endpoint = format!("[\"{}\"]", World::locator(0));
        // No node is told of another by the one they dial, so the key's two holders have a link to
        // the listener alone.
        let peer = |listen: String, connect: String| {
            [
                ("mode", "\"peer\"".to_owned()),
                ("scouting/gossip/enabled", "false".to_owned()),
                ("listen/endpoints", listen),
                ("connect/endpoints", connect),
            ]
        };
        let nowhere = || "[]".to_owned();
        let listener = world.opened(&peer(endpoint.clone(), nowhere()), "the listener");
        let first = world.opened(&peer(nowhere(), endpoint.clone()), "the first holder");
        let second = world.opened(&peer(nowhere(), endpoint), "the second holder");
        world.turns_to_rest();
        let (watcher, tokens) = watcher_of(&listener, KEY, false);
        // How often the key was told to have come and to have gone, once the world rests.
        let told = || {
            world.turns_to_rest();
            (tokens.alive.load(SeqCst), tokens.gone.load(SeqCst))
        };
        assert_eq!(told(), (0, 0), "nobody holds the key yet");
        let first_token = token_of(&first, KEY);
        assert_eq!(told(), (1, 0), "two ids {two_ids}: the first holds the key");
        let elsewhere = two_ids.then(|| token_of(&second, "wz/coop/elsewhere"));
        let second_token = token_of(&second, KEY);
        assert_eq!(told(), (1, 0), "two ids {two_ids}: both hold the key");
        retract(first_token);
        assert_eq!(
            told(),
            (1, 0),
            "two ids {two_ids}: the second holds it still"
        );
        retract(second_token);
        assert_eq!(told(), (1, 1), "two ids {two_ids}: nobody holds it");
        elsewhere.into_iter().for_each(retract);
        undeclare_subscriber(watcher);
        world.end([second, first, listener]);
    }
}

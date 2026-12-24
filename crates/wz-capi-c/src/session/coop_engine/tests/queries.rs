// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Queries and queryables through the doors, on sessions of this library that meet in the simulated
//! world (`crate::sim_world`): each get is asked once the world rests, so the queryable it asks has
//! been heard of, and carried through to its end with no wait on the host's clock.

use super::*;
use crate::sim_world::World;

/// A queryable is declared on a session of the cooperative engine through the port: the
/// declaration answers `Z_OK` with a queryable that names its key, and its undeclaration
/// `Z_OK` with the handle left in its gravestone state; the key it names lies where the engine's
/// record keeps it, not in the caller's text. Turned red by a declaration that does not reach
/// the engine's rows (a refusal), a queryable that keeps no key, or one that names the
/// caller's text.
#[test]
fn a_queryable_is_declared_and_undeclared_on_a_session_of_the_engine() {
    use crate::abi::{
        z_moved_closure_query_t, z_moved_queryable_t, z_owned_queryable_t, z_view_keyexpr_t,
    };
    use crate::keyexpr::{keyexpr_str, z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::query::{
        z_declare_queryable, z_internal_queryable_check, z_queryable_keyexpr, z_queryable_loan,
        z_undeclare_queryable,
    };

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let dropped: &'static std::sync::atomic::AtomicUsize = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ],
            "the peer listens",
        );
        world.turns_to_rest();
        let key = CString::new("wz/coop/answers").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);

        let mut closure = query_closure(dropped);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*peer),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                    .cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        assert!(z_internal_queryable_check(&queryable));
        let named = keyexpr_str(z_queryable_keyexpr(z_queryable_loan(&queryable)));
        assert_eq!(named, Some("wz/coop/answers"));
        assert_ne!(
            named.map(str::as_ptr),
            Some(key.as_ptr().cast::<u8>()),
            "the record's text, not the caller's"
        );
        assert_eq!(
            z_undeclare_queryable(
                (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
            ),
            Z_OK
        );
        assert!(!z_internal_queryable_check(&queryable), "a gravestone");
        world.end([peer]);
    }
}

/// A queryable's closure is let go of at its session's close, and its key is lent past the
/// close where the close keeps its record (`closed-entity-key` = `keep`, zenoh-c's, which the
/// build's zenoh-session-rules carry), until its undeclaration lets the record go; where the
/// close takes the record the key is null past it.
///
/// Turned red by a close that keeps the closure ("at the close"), one that lets go of a record
/// it keeps ("where it lay"), or a closure let go of twice ("let go of once").
#[test]
fn a_queryables_key_past_the_close_is_lent_until_its_undeclaration() {
    use crate::abi::{
        z_moved_closure_query_t, z_moved_queryable_t, z_owned_queryable_t, z_view_keyexpr_t,
    };
    use crate::keyexpr::{keyexpr_str, z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::query::{
        z_declare_queryable, z_queryable_keyexpr, z_queryable_loan, z_undeclare_queryable,
    };
    use std::sync::atomic::Ordering;

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let dropped: &'static std::sync::atomic::AtomicUsize = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let mut peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ],
            "the peer listens",
        );
        world.turns_to_rest();
        let key = CString::new("wz/coop/kept").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut closure = query_closure(dropped);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*peer),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                    .cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        let lent =
            || keyexpr_str(z_queryable_keyexpr(z_queryable_loan(&queryable))).map(str::as_ptr);
        let before = lent();
        assert!(before.is_some(), "CONTROL: lent while the session is open");
        assert_eq!(world.close(&mut peer), Z_OK);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the closure goes at the close"
        );
        if cfg!(feature = "zenoh-session-rules") {
            assert_eq!(lent(), before, "the record's key, where it lay");
        } else {
            assert_eq!(lent(), None, "no key past the close");
        }
        assert_eq!(
            z_undeclare_queryable(
                (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
            ),
            Z_OK
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "let go of once");
        world.end([peer]);
    }
}

/// Two sessions of the cooperative engine, a peer that listens and a client that dials it,
/// carry a query each way through the doors: the client's `z_get` reaches the peer's
/// queryable, and a querier the peer declares reaches the client's, each answered with its
/// payload whole and each get ended by its closure's `drop`. Each way asks its own key, so a
/// session's own queryable answers none of its gets. Turned red by a door that asks or answers
/// beside the port (a get that reaches no face, a reply that is not sent back).
#[cfg(feature = "query")]
#[test]
fn a_query_crosses_two_sessions_of_the_engine_each_way() {
    use crate::abi::{
        z_moved_closure_reply_t, z_moved_querier_t, z_moved_queryable_t, z_owned_closure_reply_t,
        z_owned_querier_t, z_owned_queryable_t, z_view_keyexpr_t,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::querier::{
        z_declare_querier, z_querier_get, z_querier_loan, z_querier_options_default,
        z_querier_options_t, z_undeclare_querier,
    };
    use std::sync::atomic::Ordering::SeqCst;

    static PEER_ANSWERS: usize = 6;
    static CLIENT_ANSWERS: usize = 11;
    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let to_client: &'static Answered = Box::leak(Box::default());
    let to_peer: &'static Answered = Box::leak(Box::default());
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

        let peer_key = CString::new("wz/coop/asking/peer").unwrap();
        let mut peer_view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut peer_view, peer_key.as_ptr()),
            Z_OK
        );
        let client_key = CString::new("wz/coop/asking/client").unwrap();
        let mut client_view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut client_view, client_key.as_ptr()),
            Z_OK
        );

        let mut at_peer = answer_on(&peer, z_view_keyexpr_loan(&peer_view), &PEER_ANSWERS);
        world.turns_to_rest();
        assert_eq!(
            {
                let mut closure = reply_closure(to_client);
                let mut options: crate::get::z_get_options_t = std::mem::zeroed();
                crate::get::z_get_options_default(&mut options);
                options.timeout_ms = GET_TIMEOUT_MS;
                crate::get::z_get(
                    z_session_loan(&*client),
                    z_view_keyexpr_loan(&peer_view),
                    std::ptr::null(),
                    (&mut closure as *mut z_owned_closure_reply_t)
                        .cast::<z_moved_closure_reply_t>(),
                    &mut options,
                )
            },
            Z_OK
        );
        world.turns_until("the get ends", || to_client.ended.load(SeqCst) == 1);
        assert_eq!(
            to_client.replies.load(SeqCst),
            1,
            "the client's get reached the peer's queryable"
        );
        assert_eq!(to_client.bytes.load(SeqCst), PEER_ANSWERS);

        let mut at_client = answer_on(&client, z_view_keyexpr_loan(&client_view), &CLIENT_ANSWERS);
        let mut options: z_querier_options_t = std::mem::zeroed();
        z_querier_options_default(&mut options);
        options.timeout_ms = GET_TIMEOUT_MS;
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            z_declare_querier(
                z_session_loan(&*peer),
                &mut querier,
                z_view_keyexpr_loan(&client_view),
                &mut options,
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert_eq!(
            {
                let mut closure = reply_closure(to_peer);
                z_querier_get(
                    z_querier_loan(&querier),
                    std::ptr::null(),
                    (&mut closure as *mut z_owned_closure_reply_t)
                        .cast::<z_moved_closure_reply_t>(),
                    std::ptr::null_mut(),
                )
            },
            Z_OK
        );
        world.turns_until("the get ends", || to_peer.ended.load(SeqCst) == 1);
        assert_eq!(
            to_peer.replies.load(SeqCst),
            1,
            "the peer's querier reached the client's queryable"
        );
        assert_eq!(to_peer.bytes.load(SeqCst), CLIENT_ANSWERS);

        assert_eq!(
            z_undeclare_querier(
                (&mut querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()
            ),
            Z_OK
        );
        for queryable in [&mut at_client, &mut at_peer] {
            assert_eq!(
                crate::query::z_undeclare_queryable(
                    (queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                ),
                Z_OK
            );
        }
        world.end([client, peer]);
    }
}

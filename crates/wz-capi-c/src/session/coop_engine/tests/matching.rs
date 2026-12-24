// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a publisher's and a querier's matching reads through the doors, on sessions of this library
//! that meet in the simulated world (`crate::sim_world`): a status is read, and a listener's calls
//! counted, once the world rests, when every declaration made has arrived.

use super::*;
use crate::sim_world::World;

/// A matching listener's call that counts each time it is told the entity matches.
pub(super) unsafe extern "C" fn count_matched(
    status: *const crate::matching::z_matching_status_t,
    context: *mut std::ffi::c_void,
) {
    // SAFETY: the context is a leaked `Heard` of the test's; the status is the door's, live
    // for this call.
    unsafe {
        if (*status).matching {
            (*(context as *const Heard))
                .samples
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

/// A publisher's and a querier's matching on this engine follows what the client declares, as
/// zenoh's status reads it: false while the client declares nothing of the key, true by the
/// status and by the listener once the client's subscriber (queryable) arrives, and false again
/// once it goes; a publisher to the peers alone reads it off the write filter it asks them by,
/// one to both off the engine's answer by key. Turned red by a matching asked of this engine
/// by key that it does not answer, or a filter's answer that does not follow the peers.
#[test]
fn a_publishers_and_a_queriers_matching_follows_the_peers_declarations() {
    use crate::abi::{
        z_moved_publisher_t, z_moved_subscriber_t, z_owned_publisher_t, z_view_keyexpr_t,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::matching::{
        z_closure_matching_status, z_matching_status_t, z_moved_closure_matching_status_t,
        z_moved_matching_listener_t, z_owned_closure_matching_status_t,
        z_owned_matching_listener_t, z_publisher_declare_matching_listener,
        z_publisher_get_matching_status, z_undeclare_matching_listener,
    };
    use std::sync::atomic::Ordering::SeqCst;

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let heard: &'static Heard = Box::leak(Box::default());
    let matched: &'static Heard = Box::leak(Box::default());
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
        let key = CString::new("wz/coop/matching").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);

        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            crate::publisher::z_declare_publisher(
                z_session_loan(&*peer),
                &mut publisher,
                ke,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        let mut options: crate::publisher::z_publisher_options_t = std::mem::zeroed();
        crate::publisher::z_publisher_options_default(&mut options);
        options.allowed_destination = crate::publisher::ZC_LOCALITY_REMOTE;
        let mut to_peers: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            crate::publisher::z_declare_publisher(
                z_session_loan(&*peer),
                &mut to_peers,
                ke,
                &mut options
            ),
            Z_OK
        );
        let matches = |publisher: &z_owned_publisher_t| {
            let mut status = z_matching_status_t { matching: false };
            assert_eq!(
                z_publisher_get_matching_status(
                    crate::publisher::z_publisher_loan(publisher),
                    &mut status
                ),
                Z_OK
            );
            status.matching
        };
        let publisher_matches = || matches(&publisher) && matches(&to_peers);
        assert!(
            !matches(&publisher) && !matches(&to_peers),
            "nothing matches before the client subscribes"
        );
        let mut on_match: z_owned_closure_matching_status_t = std::mem::zeroed();
        z_closure_matching_status(
            &mut on_match,
            Some(count_matched),
            None,
            (matched as *const Heard).cast_mut().cast(),
        );
        let mut listener: z_owned_matching_listener_t = std::mem::zeroed();
        assert_eq!(
            z_publisher_declare_matching_listener(
                crate::publisher::z_publisher_loan(&publisher),
                &mut listener,
                (&mut on_match as *mut z_owned_closure_matching_status_t)
                    .cast::<z_moved_closure_matching_status_t>(),
            ),
            Z_OK,
            "the publisher's filter takes a listener"
        );
        assert_eq!(matched.samples.load(SeqCst), 0);

        let mut subscriber = subscribe(&client, ke, heard);
        world.turns_to_rest();
        assert!(
            publisher_matches(),
            "the publisher matches the client's subscriber"
        );
        world.turns_to_rest();
        assert_eq!(
            matched.samples.load(SeqCst),
            1,
            "the listener is told the publisher matches"
        );
        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                    .cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert!(
            !matches(&publisher) && !matches(&to_peers),
            "the publishers match nothing once the subscriber goes"
        );
        assert_eq!(
            z_undeclare_matching_listener(
                (&mut listener as *mut z_owned_matching_listener_t)
                    .cast::<z_moved_matching_listener_t>()
            ),
            Z_OK
        );
        for publisher in [&mut publisher, &mut to_peers] {
            assert_eq!(
                crate::publisher::z_undeclare_publisher(
                    (publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                ),
                Z_OK
            );
        }

        #[cfg(all(feature = "query", feature = "queryable"))]
        {
            use crate::abi::{z_moved_querier_t, z_moved_queryable_t, z_owned_querier_t};
            static LEN: usize = 3;
            let mut querier: z_owned_querier_t = std::mem::zeroed();
            assert_eq!(
                crate::querier::z_declare_querier(
                    z_session_loan(&*peer),
                    &mut querier,
                    ke,
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            let querier_matches = || {
                let mut status = z_matching_status_t { matching: false };
                assert_eq!(
                    crate::matching::z_querier_get_matching_status(
                        crate::querier::z_querier_loan(&querier),
                        &mut status
                    ),
                    Z_OK
                );
                status.matching
            };
            assert!(
                !querier_matches(),
                "nothing answers before the client's queryable"
            );
            let mut queryable = answer_on(&client, ke, &LEN);
            world.turns_to_rest();
            assert!(
                querier_matches(),
                "the querier matches the client's queryable"
            );
            assert_eq!(
                crate::query::z_undeclare_queryable(
                    (&mut queryable as *mut crate::abi::z_owned_queryable_t)
                        .cast::<z_moved_queryable_t>()
                ),
                Z_OK
            );
            world.turns_to_rest();
            assert!(
                !querier_matches(),
                "the querier matches nothing once the queryable goes"
            );
            assert_eq!(
                crate::querier::z_undeclare_querier(
                    (&mut querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()
                ),
                Z_OK
            );
        }
        world.end([client, peer]);
    }
}

/// A publisher and a querier that send to their own session alone are matched by what that
/// session declares, as zenoh's status of one reads that session's subscribers and queryables
/// (`zenoh/src/api/session.rs` @ `fn matching_status_local(`): false while only the client's
/// subscriber (queryable) stands, though a publisher (querier) to the peers on the same key
/// matches it, the CONTROL that the client's declaration arrived; true, by the status and the
/// listener, once the session declares its own, of whatever origin; false again once that one
/// goes. Turned red by an engine that answers no matching asked by key, one whose answer for
/// the session alone counts a peer's declaration, or one that leaves out a subscriber of its
/// own that hears the peers alone, which matches a publisher to both and not one to the peers
/// alone, as zenoh's status reads them (same file, `Locality::Any => {`).
#[cfg(feature = "local-subscriber")]
#[test]
fn an_entity_to_its_own_session_alone_is_matched_by_that_sessions_own_declarations() {
    use crate::abi::{
        z_moved_publisher_t, z_moved_subscriber_t, z_owned_publisher_t, z_view_keyexpr_t,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::matching::{
        z_closure_matching_status, z_matching_status_t, z_moved_closure_matching_status_t,
        z_moved_matching_listener_t, z_owned_closure_matching_status_t,
        z_owned_matching_listener_t, z_publisher_declare_matching_listener,
        z_publisher_get_matching_status, z_undeclare_matching_listener,
    };
    use crate::publisher::{
        z_publisher_loan, z_publisher_options_default, z_publisher_options_t, zc_locality_t,
        ZC_LOCALITY_REMOTE, ZC_LOCALITY_SESSION_LOCAL,
    };
    use std::sync::atomic::Ordering::SeqCst;

    /// A publisher of `ke` on `session` that sends to `destination`.
    unsafe fn publisher_to(
        session: &z_owned_session_t,
        ke: *const crate::abi::z_loaned_keyexpr_t,
        destination: zc_locality_t,
    ) -> z_owned_publisher_t {
        // SAFETY: the options and the publisher are locals handed on.
        unsafe {
            let mut options: z_publisher_options_t = std::mem::zeroed();
            z_publisher_options_default(&mut options);
            options.allowed_destination = destination;
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                crate::publisher::z_declare_publisher(
                    z_session_loan(session),
                    &mut publisher,
                    ke,
                    &mut options
                ),
                Z_OK
            );
            publisher
        }
    }

    /// Whether `publisher` matches now.
    unsafe fn publisher_matches(publisher: &z_owned_publisher_t) -> bool {
        let mut status = z_matching_status_t { matching: false };
        // SAFETY: the publisher is the test's, loaned for the call.
        unsafe {
            assert_eq!(
                z_publisher_get_matching_status(z_publisher_loan(publisher), &mut status),
                Z_OK
            );
        }
        status.matching
    }

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let heard: &'static Heard = Box::leak(Box::default());
    let own_heard: &'static Heard = Box::leak(Box::default());
    let matched: &'static Heard = Box::leak(Box::default());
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
        let key = CString::new("wz/coop/own-matching").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);

        let mut own = publisher_to(&peer, ke, ZC_LOCALITY_SESSION_LOCAL);
        let mut remote = publisher_to(&peer, ke, ZC_LOCALITY_REMOTE);
        let mut any = publisher_to(&peer, ke, crate::publisher::ZC_LOCALITY_ANY);
        let mut on_match: z_owned_closure_matching_status_t = std::mem::zeroed();
        z_closure_matching_status(
            &mut on_match,
            Some(count_matched),
            None,
            (matched as *const Heard).cast_mut().cast(),
        );
        let mut listener: z_owned_matching_listener_t = std::mem::zeroed();
        assert_eq!(
            z_publisher_declare_matching_listener(
                z_publisher_loan(&own),
                &mut listener,
                (&mut on_match as *mut z_owned_closure_matching_status_t)
                    .cast::<z_moved_closure_matching_status_t>(),
            ),
            Z_OK,
            "the session alone takes a listener on the key"
        );
        assert!(!publisher_matches(&own));

        let mut theirs = subscribe(&client, ke, heard);
        world.turns_to_rest();
        assert!(
            publisher_matches(&remote),
            "control: the client's subscriber reached the peer"
        );
        assert!(
            !publisher_matches(&own),
            "a peer's subscriber does not match a publisher to its own session alone"
        );
        assert_eq!(matched.samples.load(SeqCst), 0);

        let mut ours = subscribe(&peer, ke, own_heard);
        world.turns_to_rest();
        assert!(
            publisher_matches(&own),
            "the session's own subscriber matches it"
        );
        world.turns_to_rest();
        assert_eq!(
            matched.samples.load(SeqCst),
            1,
            "the listener is told it matches"
        );
        for subscriber in [&mut ours, &mut theirs] {
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (subscriber as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
        }
        world.turns_to_rest();
        assert!(
            !publisher_matches(&own) && !publisher_matches(&remote),
            "neither matches once both subscribers went"
        );

        // A subscriber of the session's own that hears only the peers matches it all the
        // same, as zenoh's status counts each of its own whatever its origin.
        let mut sub_options: crate::sub::z_subscriber_options_t = std::mem::zeroed();
        crate::sub::z_subscriber_options_default(&mut sub_options);
        sub_options.allowed_origin = ZC_LOCALITY_REMOTE;
        let mut closure: crate::abi::z_owned_closure_sample_t = std::mem::zeroed();
        crate::sub::z_closure_sample(
            &mut closure,
            Some(hear),
            None,
            (own_heard as *const Heard).cast_mut().cast(),
        );
        let mut remote_only: crate::abi::z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            crate::sub::z_declare_subscriber(
                z_session_loan(&*peer),
                &mut remote_only,
                ke,
                (&mut closure as *mut crate::abi::z_owned_closure_sample_t)
                    .cast::<crate::abi::z_moved_closure_sample_t>(),
                &mut sub_options,
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert!(
            publisher_matches(&own),
            "the session's own subscriber of the peers alone matches it"
        );
        assert!(
            publisher_matches(&any),
            "and a publisher to both, which counts its own session first"
        );
        assert!(
            !publisher_matches(&remote),
            "but not one to the peers alone"
        );
        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut remote_only as *mut crate::abi::z_owned_subscriber_t)
                    .cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert!(!publisher_matches(&own));
        assert_eq!(
            z_undeclare_matching_listener(
                (&mut listener as *mut z_owned_matching_listener_t)
                    .cast::<z_moved_matching_listener_t>()
            ),
            Z_OK
        );
        for publisher in [&mut own, &mut remote, &mut any] {
            assert_eq!(
                crate::publisher::z_undeclare_publisher(
                    (publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                ),
                Z_OK
            );
        }

        #[cfg(all(feature = "query", feature = "queryable", feature = "local-queryable"))]
        {
            use crate::abi::{z_moved_querier_t, z_moved_queryable_t, z_owned_querier_t};
            use crate::querier::{z_querier_loan, z_querier_options_default, z_querier_options_t};

            /// A querier of `ke` on `session` that asks `destination`.
            unsafe fn querier_to(
                session: &z_owned_session_t,
                ke: *const crate::abi::z_loaned_keyexpr_t,
                destination: zc_locality_t,
            ) -> z_owned_querier_t {
                // SAFETY: the options and the querier are locals handed on.
                unsafe {
                    let mut options: z_querier_options_t = std::mem::zeroed();
                    z_querier_options_default(&mut options);
                    options.allowed_destination = destination;
                    let mut querier: z_owned_querier_t = std::mem::zeroed();
                    assert_eq!(
                        crate::querier::z_declare_querier(
                            z_session_loan(session),
                            &mut querier,
                            ke,
                            &mut options
                        ),
                        Z_OK
                    );
                    querier
                }
            }

            /// Whether `querier` matches now.
            unsafe fn querier_matches(querier: &z_owned_querier_t) -> bool {
                let mut status = z_matching_status_t { matching: false };
                // SAFETY: the querier is the test's, loaned for the call.
                unsafe {
                    assert_eq!(
                        crate::matching::z_querier_get_matching_status(
                            z_querier_loan(querier),
                            &mut status
                        ),
                        Z_OK
                    );
                }
                status.matching
            }

            static LEN: usize = 3;
            let mut own = querier_to(&peer, ke, ZC_LOCALITY_SESSION_LOCAL);
            let mut remote = querier_to(&peer, ke, ZC_LOCALITY_REMOTE);
            let mut theirs = answer_on(&client, ke, &LEN);
            world.turns_to_rest();
            assert!(
                querier_matches(&remote),
                "control: the client's queryable reached the peer"
            );
            assert!(
                !querier_matches(&own),
                "a peer's queryable does not match a querier of its own session alone"
            );
            let mut ours = answer_on(&peer, ke, &LEN);
            world.turns_to_rest();
            assert!(
                querier_matches(&own),
                "the session's own queryable matches it"
            );
            for queryable in [&mut ours, &mut theirs] {
                assert_eq!(
                    crate::query::z_undeclare_queryable(
                        (queryable as *mut crate::abi::z_owned_queryable_t)
                            .cast::<z_moved_queryable_t>()
                    ),
                    Z_OK
                );
            }
            world.turns_to_rest();
            assert!(
                !querier_matches(&own),
                "it matches nothing once the session's own queryable goes"
            );
            for querier in [&mut own, &mut remote] {
                assert_eq!(
                    crate::querier::z_undeclare_querier(
                        (querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()
                    ),
                    Z_OK
                );
            }
        }
        world.end([client, peer]);
    }
}

/// A querier to the peers alone counts a peer's queryable as the session's
/// `querier-matching-includes` says: under zenoh-c's own value, on, a queryable narrower than
/// the querier's key does not match it, and under the policy stated off, the CONTROL, it does,
/// as the querier's own write filter counts every queryable whose key meets the querier's. A
/// querier on the narrower key itself matches under either value, which says the queryable
/// reached the peer. Zenoh-c's value is zenoh's session, whose remote matching asks of each
/// queryable that its key include the querier's
/// (`zenoh/src/net/routing/hat/broker/queries.rs` @ `ke.includes(key_expr)`), the broker hat
/// serving every mode's local region. Turned red by a querier to the peers alone that reads its
/// status off its write filter whatever the policy (`MatchSubject::answering_filter`).
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_remote_queriers_matching_counts_a_peers_queryable_as_the_policy_says() {
    use crate::abi::{
        z_moved_querier_t, z_moved_queryable_t, z_owned_querier_t, z_owned_queryable_t,
        z_view_keyexpr_t,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::matching::z_matching_status_t;
    use crate::querier::{z_querier_loan, z_querier_options_default, z_querier_options_t};

    /// A querier of `ke` on `session` that asks the peers alone.
    unsafe fn remote_querier(
        session: &z_owned_session_t,
        ke: *const crate::abi::z_loaned_keyexpr_t,
    ) -> z_owned_querier_t {
        // SAFETY: the options and the querier are locals handed on.
        unsafe {
            let mut options: z_querier_options_t = std::mem::zeroed();
            z_querier_options_default(&mut options);
            options.allowed_destination = crate::publisher::ZC_LOCALITY_REMOTE;
            let mut querier: z_owned_querier_t = std::mem::zeroed();
            assert_eq!(
                crate::querier::z_declare_querier(
                    z_session_loan(session),
                    &mut querier,
                    ke,
                    &mut options
                ),
                Z_OK
            );
            querier
        }
    }

    /// Whether `querier` matches now.
    unsafe fn matches(querier: &z_owned_querier_t) -> bool {
        let mut status = z_matching_status_t { matching: false };
        // SAFETY: the querier is the test's, loaned for the call.
        unsafe {
            assert_eq!(
                crate::matching::z_querier_get_matching_status(
                    z_querier_loan(querier),
                    &mut status
                ),
                Z_OK
            );
        }
        status.matching
    }

    static LEN: usize = 3;
    let wide = CString::new("wz/coop/includes/**").unwrap();
    let part = CString::new("wz/coop/includes/part").unwrap();
    for (stated, wide_matches) in [
        (None, false),
        (
            Some(r#"{ policies: { "querier-matching-includes": "off" } }"#),
            true,
        ),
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
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by
        // move.
        unsafe {
            let peer = world.opened(&entries, &format!("{stated:?}: the peer listens"));
            let client = world.opened(
                &[
                    ("mode", "\"client\"".to_owned()),
                    ("connect/endpoints", endpoint),
                ],
                &format!("{stated:?}: the client reaches the peer"),
            );
            world.turns_to_rest();
            let mut wide_view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut wide_view, wide.as_ptr()), Z_OK);
            let mut part_view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut part_view, part.as_ptr()), Z_OK);

            let mut on_wide = remote_querier(&peer, z_view_keyexpr_loan(&wide_view));
            let mut on_part = remote_querier(&peer, z_view_keyexpr_loan(&part_view));
            let mut queryable: z_owned_queryable_t =
                answer_on(&client, z_view_keyexpr_loan(&part_view), &LEN);
            world.turns_to_rest();
            assert!(
                matches(&on_part),
                "{stated:?}: control: the client's queryable reached the peer"
            );
            assert_eq!(matches(&on_wide), wide_matches, "{stated:?}");

            assert_eq!(
                crate::query::z_undeclare_queryable(
                    (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                ),
                Z_OK
            );
            for querier in [&mut on_wide, &mut on_part] {
                assert_eq!(
                    crate::querier::z_undeclare_querier(
                        (querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()
                    ),
                    Z_OK
                );
            }
            world.end([client, peer]);
        }
    }
}

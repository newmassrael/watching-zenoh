// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a publisher's and a querier's matching reads through the doors, on sessions of this library
//! that meet in the simulated world (`crate::sim_world`): a status is read, and a listener's calls
//! counted, once the world rests, when every declaration made has arrived.

#[cfg(any(
    feature = "local-subscriber",
    all(feature = "query", feature = "queryable")
))]
use super::pair::met;
#[cfg(feature = "router-node")]
use super::pair::two_clients_of;
use super::pair::{
    across, on_key, publisher_of, subscriber_of, undeclare_publisher, undeclare_subscriber,
};
#[cfg(all(feature = "query", feature = "queryable"))]
use super::pair::{querier_of, undeclare_querier, undeclare_queryable};
use super::*;
use crate::abi::z_owned_publisher_t;
use crate::matching::{
    z_matching_status_t, z_moved_closure_matching_status_t, z_moved_matching_listener_t,
    z_owned_closure_matching_status_t, z_owned_matching_listener_t,
};
use crate::publisher::{z_publisher_loan, zc_locality_t, ZC_LOCALITY_REMOTE};

/// The key whose matching is read.
const ON: &str = "wz/coop/matching";

/// A matching listener's call that counts each time it is told the entity matches.
unsafe extern "C" fn count_matched(
    status: *const z_matching_status_t,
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

/// A matching listener that `declare` declares on its entity, handed the listener's place and the
/// closure to move, and how often it has been told the entity matches.
pub(super) fn listening(
    declare: impl FnOnce(
        *mut z_owned_matching_listener_t,
        *mut z_moved_closure_matching_status_t,
    ) -> ZResult,
) -> (z_owned_matching_listener_t, Box<dyn Fn() -> usize>) {
    let matched: &'static Heard = Box::leak(Box::default());
    // SAFETY: the closure and the listener are locals the calls overwrite, handed on by move; the
    // context is 'static.
    let (mut listener, mut closure) = unsafe {
        let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
        crate::matching::z_closure_matching_status(
            &mut closure,
            Some(count_matched),
            None,
            (matched as *const Heard).cast_mut().cast(),
        );
        let listener: z_owned_matching_listener_t = std::mem::zeroed();
        (listener, closure)
    };
    let declared = declare(
        &mut listener,
        (&mut closure as *mut z_owned_closure_matching_status_t)
            .cast::<z_moved_closure_matching_status_t>(),
    );
    assert_eq!(declared, Z_OK);
    (
        listener,
        Box::new(|| matched.samples.load(std::sync::atomic::Ordering::SeqCst)),
    )
}

pub(super) fn undeclare_listener(mut listener: z_owned_matching_listener_t) {
    // SAFETY: a listener the test declared, moved in.
    let undeclared = unsafe {
        crate::matching::z_undeclare_matching_listener(
            (&mut listener as *mut z_owned_matching_listener_t)
                .cast::<z_moved_matching_listener_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

/// A publisher of [`ON`] on `session` that sends to `destination`.
fn publisher_to(session: &z_owned_session_t, destination: zc_locality_t) -> z_owned_publisher_t {
    on_key(ON, |ke| {
        // SAFETY: the options and the publisher are locals handed on; the session and the key
        // stand for the call.
        unsafe {
            let mut options: crate::publisher::z_publisher_options_t = std::mem::zeroed();
            crate::publisher::z_publisher_options_default(&mut options);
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
    })
}

/// A querier of `key` on `session` that asks `destination`.
#[cfg(all(feature = "query", feature = "queryable"))]
fn querier_to(
    session: &z_owned_session_t,
    key: &str,
    destination: zc_locality_t,
) -> crate::abi::z_owned_querier_t {
    on_key(key, |ke| {
        // SAFETY: as `publisher_to`.
        unsafe {
            let mut options: crate::querier::z_querier_options_t = std::mem::zeroed();
            crate::querier::z_querier_options_default(&mut options);
            options.allowed_destination = destination;
            let mut querier: crate::abi::z_owned_querier_t = std::mem::zeroed();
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
    })
}

/// A queryable of `key` on `session`, which answers what no test here asks.
#[cfg(all(feature = "query", feature = "queryable"))]
fn queryable_of(session: &z_owned_session_t, key: &str) -> crate::abi::z_owned_queryable_t {
    static LEN: usize = 3;
    on_key(key, |ke| {
        // SAFETY: the session and the key stand for the call, and the length is 'static.
        unsafe { answer_on(session, ke, &LEN) }
    })
}

/// Whether `publisher` matches now.
pub(super) fn publisher_matches(publisher: &z_owned_publisher_t) -> bool {
    let mut status = z_matching_status_t { matching: false };
    // SAFETY: the publisher is the test's, loaned for the call.
    let read = unsafe {
        crate::matching::z_publisher_get_matching_status(z_publisher_loan(publisher), &mut status)
    };
    assert_eq!(read, Z_OK);
    status.matching
}

/// Whether `querier` matches now.
#[cfg(all(feature = "query", feature = "queryable"))]
fn querier_matches(querier: &crate::abi::z_owned_querier_t) -> bool {
    let mut status = z_matching_status_t { matching: false };
    // SAFETY: the querier is the test's, loaned for the call.
    let read = unsafe {
        crate::matching::z_querier_get_matching_status(
            crate::querier::z_querier_loan(querier),
            &mut status,
        )
    };
    assert_eq!(read, Z_OK);
    status.matching
}

/// A publisher's matching follows what the session it met declares, as zenoh's status reads it:
/// false while that session subscribes to nothing of the key, true once its subscriber arrives, and
/// false again once it goes. A listener declared before is told once, one of the background with it,
/// and one declared after is told by its declaration. A publisher to the peers alone reads its
/// status off the write filter it asks them by, one to both off the engine's answer by key, and one
/// of another key matches nothing. Turned red by a matching asked of this engine by key that it does
/// not answer, a filter's answer that does not follow the peers, or a listener told nothing of what
/// stands.
#[test]
fn a_publishers_matching_follows_the_other_sessions_subscriber() {
    across(|world, publishing, other| {
        let heard: &'static Heard = Box::leak(Box::default());
        let to_all = publisher_of(publishing, ON);
        let to_peers = publisher_to(publishing, ZC_LOCALITY_REMOTE);
        let elsewhere = publisher_of(publishing, "wz/coop/elsewhere");
        let listen = || {
            listening(|listener, closure| {
                // SAFETY: the publisher is live, and the two are the helper's locals.
                unsafe {
                    crate::matching::z_publisher_declare_matching_listener(
                        z_publisher_loan(&to_all),
                        listener,
                        closure,
                    )
                }
            })
        };
        let (early, told) = listen();
        let (_, told_in_background) = listening(|_, closure| {
            // SAFETY: as above.
            unsafe {
                crate::matching::z_publisher_declare_background_matching_listener(
                    z_publisher_loan(&to_all),
                    closure,
                )
            }
        });
        assert!(
            !publisher_matches(&to_all) && !publisher_matches(&to_peers),
            "nobody subscribes yet"
        );
        assert_eq!((told(), told_in_background()), (0, 0));

        let subscriber = subscriber_of(other, ON, heard);
        world.turns_to_rest();
        assert!(publisher_matches(&to_all) && publisher_matches(&to_peers));
        assert!(
            !publisher_matches(&elsewhere),
            "nobody subscribes to its key"
        );
        assert_eq!((told(), told_in_background()), (1, 1));
        let (late, told_late) = listen();
        assert_eq!(told_late(), 1, "told by its declaration");

        undeclare_subscriber(subscriber);
        world.turns_to_rest();
        assert!(
            !publisher_matches(&to_all) && !publisher_matches(&to_peers),
            "the subscriber went"
        );
        for listener in [early, late] {
            undeclare_listener(listener);
        }
        for publisher in [to_all, to_peers, elsewhere] {
            undeclare_publisher(publisher);
        }
    });
}

/// As [`a_publishers_matching_follows_the_other_sessions_subscriber`], of a querier and the other
/// session's queryable.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_queriers_matching_follows_the_other_sessions_queryable() {
    across(|world, asking, other| {
        let querier = querier_of(asking, ON);
        let listen = || {
            listening(|listener, closure| {
                // SAFETY: the querier is live, and the two are the helper's locals.
                unsafe {
                    crate::matching::z_querier_declare_matching_listener(
                        crate::querier::z_querier_loan(&querier),
                        listener,
                        closure,
                    )
                }
            })
        };
        let (early, told) = listen();
        assert!(!querier_matches(&querier), "nothing answers yet");
        assert_eq!(told(), 0);

        let queryable = queryable_of(other, ON);
        world.turns_to_rest();
        assert!(querier_matches(&querier));
        assert_eq!(told(), 1);
        let (late, told_late) = listen();
        assert_eq!(told_late(), 1, "told by its declaration");

        undeclare_queryable(queryable);
        world.turns_to_rest();
        assert!(!querier_matches(&querier), "the queryable went");
        for listener in [early, late] {
            undeclare_listener(listener);
        }
        undeclare_querier(querier);
    });
}

/// A client's publisher matches what its router tells it of, by the interest the publisher sends at
/// its declaration (`zenoh/src/api/session.rs` @ `fn declare_publisher_inner`), and no listener has
/// to be declared for it: the subscriber of the router's other client, whichever of the two came
/// first, until it goes. Turned red by a publisher that asks nothing until a listener is declared,
/// or a router that tells a client nothing of another's subscriber.
#[cfg(feature = "router-node")]
#[test]
fn a_clients_publisher_matches_what_its_router_tells_it_of() {
    let (world, router, [publishing, other]) = two_clients_of(&[("mode", "\"router\"".to_owned())]);
    let heard: &'static Heard = Box::leak(Box::default());
    let before = publisher_of(&publishing, ON);
    world.turns_to_rest();
    assert!(!publisher_matches(&before), "nobody subscribes yet");
    let subscriber = subscriber_of(&other, ON, heard);
    world.turns_to_rest();
    assert!(publisher_matches(&before), "subscribed after it");
    undeclare_publisher(before);
    world.turns_to_rest();

    let after = publisher_of(&publishing, ON);
    world.turns_to_rest();
    assert!(publisher_matches(&after), "subscribed before it");
    undeclare_subscriber(subscriber);
    world.turns_to_rest();
    assert!(!publisher_matches(&after), "the subscriber went");
    undeclare_publisher(after);
    world.end([other, publishing, router]);
}

/// A subscriber that goes once the only publisher that asked for it has gone is retracted from the
/// publishing client all the same, so a publisher declared later on the key does not match it: the
/// client keeps what it was told past the end of its interest, as upstream's does, and so its router
/// keeps the record of what it told, as upstream's broker hat does. Turned red by a router that
/// drops that record with the interest, which has nothing to retract when the subscriber goes.
#[cfg(feature = "router-node")]
#[test]
fn a_subscriber_that_goes_after_the_publisher_that_asked_is_retracted_from_the_client() {
    let (world, router, [publishing, other]) = two_clients_of(&[("mode", "\"router\"".to_owned())]);
    let heard: &'static Heard = Box::leak(Box::default());
    let asked = publisher_of(&publishing, ON);
    let subscriber = subscriber_of(&other, ON, heard);
    world.turns_to_rest();
    assert!(
        publisher_matches(&asked),
        "CONTROL: the client was told of the subscriber"
    );
    undeclare_publisher(asked);
    world.turns_to_rest();
    undeclare_subscriber(subscriber);
    world.turns_to_rest();
    let later = publisher_of(&publishing, ON);
    assert!(!publisher_matches(&later), "as it is declared");
    world.turns_to_rest();
    assert!(!publisher_matches(&later));
    undeclare_publisher(later);
    world.end([other, publishing, router]);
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
    use crate::publisher::{ZC_LOCALITY_ANY, ZC_LOCALITY_SESSION_LOCAL};

    let (world, peer, client) = met(&[], &[]);
    let heard: &'static Heard = Box::leak(Box::default());
    let own = publisher_to(&peer, ZC_LOCALITY_SESSION_LOCAL);
    let remote = publisher_to(&peer, ZC_LOCALITY_REMOTE);
    let any = publisher_to(&peer, ZC_LOCALITY_ANY);
    let (listener, told) = listening(|listener, closure| {
        // SAFETY: the publisher is live, and the two are the helper's locals.
        unsafe {
            crate::matching::z_publisher_declare_matching_listener(
                z_publisher_loan(&own),
                listener,
                closure,
            )
        }
    });
    assert!(!publisher_matches(&own));

    let theirs = subscriber_of(&client, ON, heard);
    world.turns_to_rest();
    assert!(
        publisher_matches(&remote),
        "CONTROL: the client's subscriber reached the peer"
    );
    assert!(
        !publisher_matches(&own),
        "a peer's subscriber does not match a publisher to its own session alone"
    );
    assert_eq!(told(), 0);

    let ours = subscriber_of(&peer, ON, heard);
    world.turns_to_rest();
    assert!(
        publisher_matches(&own),
        "the session's own subscriber matches it"
    );
    assert_eq!(told(), 1, "the listener is told it matches");
    for subscriber in [ours, theirs] {
        undeclare_subscriber(subscriber);
    }
    world.turns_to_rest();
    assert!(
        !publisher_matches(&own) && !publisher_matches(&remote),
        "neither matches once both subscribers went"
    );

    // A subscriber of the session's own that hears only the peers matches it all the same, as
    // zenoh's status counts each of its own whatever its origin.
    let of_the_peers = on_key(ON, |ke| {
        // SAFETY: the options, the closure and the subscriber are locals handed on; the session
        // and the key stand for the call, and the closure's context is 'static.
        unsafe {
            let mut options: crate::sub::z_subscriber_options_t = std::mem::zeroed();
            crate::sub::z_subscriber_options_default(&mut options);
            options.allowed_origin = ZC_LOCALITY_REMOTE;
            let mut closure: crate::abi::z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear),
                None,
                (heard as *const Heard).cast_mut().cast(),
            );
            let mut subscriber: crate::abi::z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(&*peer),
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
    undeclare_subscriber(of_the_peers);
    world.turns_to_rest();
    assert!(!publisher_matches(&own));
    undeclare_listener(listener);
    for publisher in [own, remote, any] {
        undeclare_publisher(publisher);
    }

    #[cfg(all(feature = "query", feature = "queryable", feature = "local-queryable"))]
    {
        let own = querier_to(&peer, ON, ZC_LOCALITY_SESSION_LOCAL);
        let remote = querier_to(&peer, ON, ZC_LOCALITY_REMOTE);
        let theirs = queryable_of(&client, ON);
        world.turns_to_rest();
        assert!(
            querier_matches(&remote),
            "CONTROL: the client's queryable reached the peer"
        );
        assert!(
            !querier_matches(&own),
            "a peer's queryable does not match a querier of its own session alone"
        );
        let ours = queryable_of(&peer, ON);
        world.turns_to_rest();
        assert!(
            querier_matches(&own),
            "the session's own queryable matches it"
        );
        for queryable in [ours, theirs] {
            undeclare_queryable(queryable);
        }
        world.turns_to_rest();
        assert!(
            !querier_matches(&own),
            "it matches nothing once the session's own queryable goes"
        );
        for querier in [own, remote] {
            undeclare_querier(querier);
        }
    }
    world.end([client, peer]);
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
    const WIDE: &str = "wz/coop/includes/**";
    const PART: &str = "wz/coop/includes/part";
    for (stated, wide_matches) in [
        (None, false),
        (
            Some(r#"{ policies: { "querier-matching-includes": "off" } }"#),
            true,
        ),
    ] {
        let entries: Vec<_> = stated
            .iter()
            .map(|object| ("zext", object.to_string()))
            .collect();
        let (world, peer, client) = met(&entries, &[]);
        let on_wide = querier_to(&peer, WIDE, ZC_LOCALITY_REMOTE);
        let on_part = querier_to(&peer, PART, ZC_LOCALITY_REMOTE);
        let queryable = queryable_of(&client, PART);
        world.turns_to_rest();
        assert!(
            querier_matches(&on_part),
            "{stated:?}: CONTROL: the client's queryable reached the peer"
        );
        assert_eq!(querier_matches(&on_wide), wide_matches, "{stated:?}");
        undeclare_queryable(queryable);
        for querier in [on_wide, on_part] {
            undeclare_querier(querier);
        }
        world.end([client, peer]);
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A subscription and a token are declarations on the wire, and the policy governs them as it
//! governs the data: one the policy denies is not sent (egress) or not learned (ingress).
//!
//! What a subscription changes on a node that hears of it is its publishers' MATCHING STATUS, not
//! the routing of a put: a put is sent to every connected peer whether or not it declared a
//! subscription, and the receiver filters. The status is computed from the declarations the node
//! accepted, which is what the policy is asked about.

use super::super::pair::{on_key, publisher_of, undeclare_publisher};
use super::*;

use crate::abi::{
    z_moved_closure_sample_t, z_moved_liveliness_token_t, z_owned_closure_sample_t,
    z_owned_liveliness_token_t, z_owned_publisher_t, z_owned_subscriber_t,
};
use crate::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_undeclare_token,
};
use crate::matching::{z_matching_status_t, z_publisher_get_matching_status};

/// Whether `publisher` matches now.
fn matches(publisher: &z_owned_publisher_t) -> bool {
    let mut status = z_matching_status_t { matching: false };
    // SAFETY: the publisher is the test's, loaned for the call.
    let read = unsafe {
        z_publisher_get_matching_status(crate::publisher::z_publisher_loan(publisher), &mut status)
    };
    assert_eq!(read, Z_OK);
    status.matching
}

/// Whether a listener's publisher of the governed and one of the free key match, once a client
/// subscribed to both.
fn learned(at_listener: &Entries, at_client: &Entries) -> (bool, bool) {
    let (world, listener, client) = met(at_listener, at_client);
    let publishers = [GOVERNED, FREE].map(|key| publisher_of(&listener, key));
    world.turns_to_rest();
    assert_eq!(
        (matches(&publishers[0]), matches(&publishers[1])),
        (false, false),
        "nothing subscribes yet"
    );
    let heard: &'static Heard = Box::leak(Box::default());
    let subscribers = [ALL_GOVERNED, ALL_FREE].map(|key| subscriber_of(&client, key, heard));
    world.turns_to_rest();
    let learned = (matches(&publishers[0]), matches(&publishers[1]));
    for subscriber in subscribers {
        undeclare_subscriber(subscriber);
    }
    for publisher in publishers {
        undeclare_publisher(publisher);
    }
    world.end([client, listener]);
    learned
}

/// A subscription is learned by the node it is declared to, and one the rules deny at either end
/// is not. The CONTROL is the same two subscriptions with no policy. Turned red by a declaration
/// sent, or taken in, that no rule is asked about.
#[test]
fn a_subscription_denied_at_either_end_is_not_learned() {
    let message = "declare_subscriber";
    for (at_listener, at_client, governed, what) in [
        (Vec::new(), Vec::new(), true, "CONTROL: no policy"),
        (
            Vec::new(),
            denying(message, "egress", ""),
            false,
            "the client's egress rules",
        ),
        (
            denying(message, "ingress", ""),
            Vec::new(),
            false,
            "the listener's ingress rules",
        ),
    ] {
        assert_eq!(
            learned(&at_listener, &at_client),
            (governed, true),
            "{what}"
        );
    }
}

/// A liveliness subscriber of `key` on `session` whose samples `heard` counts.
fn token_subscriber_of(
    session: &z_owned_session_t,
    key: &str,
    heard: &'static Heard,
) -> z_owned_subscriber_t {
    on_key(key, |ke| {
        // SAFETY: the closure and the subscriber are locals handed on; the context is 'static,
        // and the session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear),
                None,
                (heard as *const Heard).cast_mut().cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            subscriber
        }
    })
}

/// A token of `key` on `session`.
fn token_of(session: &z_owned_session_t, key: &str) -> z_owned_liveliness_token_t {
    on_key(key, |ke| {
        // SAFETY: the token is a local handed on; the session and the key stand for the call.
        unsafe {
            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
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

/// How many tokens a listener's subscriber of the governed and one of the free keys were told of,
/// once a client declared one of each.
fn told(at_listener: &Entries, at_client: &Entries) -> (usize, usize) {
    let (world, listener, client) = met(at_listener, at_client);
    let at_governed: &'static Heard = Box::leak(Box::default());
    let at_free: &'static Heard = Box::leak(Box::default());
    let subscribers = [
        token_subscriber_of(&listener, ALL_GOVERNED, at_governed),
        token_subscriber_of(&listener, ALL_FREE, at_free),
    ];
    world.turns_to_rest();
    let tokens = [GOVERNED, FREE].map(|key| token_of(&client, key));
    world.turns_to_rest();
    let told = (
        at_governed.samples.load(SeqCst),
        at_free.samples.load(SeqCst),
    );
    for mut token in tokens {
        // SAFETY: a token the client declared, moved in.
        let undeclared = unsafe {
            z_liveliness_undeclare_token(
                (&mut token as *mut z_owned_liveliness_token_t)
                    .cast::<z_moved_liveliness_token_t>(),
            )
        };
        assert_eq!(undeclared, Z_OK);
    }
    for subscriber in subscribers {
        undeclare_subscriber(subscriber);
    }
    world.end([client, listener]);
    told
}

/// A token is told to the liveliness subscriber of the node it is declared to, and one the rules
/// deny at either end is not. The CONTROL is the same two tokens with no policy. Turned red by a
/// token sent, or taken in, that no rule is asked about.
#[test]
fn a_token_denied_at_either_end_is_not_told() {
    let message = "liveliness_token";
    for (at_listener, at_client, governed, what) in [
        (Vec::new(), Vec::new(), 1, "CONTROL: no policy"),
        (
            Vec::new(),
            denying(message, "egress", ""),
            0,
            "the client's egress rules",
        ),
        (
            denying(message, "ingress", ""),
            Vec::new(),
            0,
            "the listener's ingress rules",
        ),
    ] {
        assert_eq!(told(&at_listener, &at_client), (governed, 1), "{what}");
    }
}

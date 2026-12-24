// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Between two peers a put is written to a link only when the peer has declared a subscriber the
//! key reaches: the peer pushes its declarations and ends them, so what is absent is not wanted.
//! What the saving must never lose is a subscriber declared AFTER the publisher has been putting
//! for a while: a publisher that leaves a put unwritten writes the next one the moment the peer
//! wants it. Two peers of the simulated world, on both sending paths, each put sent once the world
//! rests, so every declaration made has arrived and each count is exact.

use super::pair::{met, subscriber_of, undeclare_subscriber, Entries, Sender, Via, BOTH_PATHS};
use super::*;
use std::sync::atomic::Ordering::SeqCst;

/// The dialler is a peer as the listener is, and listens nowhere.
fn peer() -> [(&'static str, String); 2] {
    [
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", "[]".to_owned()),
    ]
}

/// The key put on, and what a peer subscribes to that reaches it and that does not.
const KEY: &str = "mesh/data";
const WANTED: &str = "mesh/**";
const UNRELATED: &str = "unrelated/**";

/// Run `leg` for each sending path: handed the put to make, the path, and a peer of the publisher's
/// that wants something else from the start, so that a put on the key is one the peer has said it
/// does not want once it has ended its declarations.
fn on_both_paths(leg: impl Fn(&dyn Fn(), Via, &z_owned_session_t)) {
    let at_dialler: &Entries = &peer();
    for via in BOTH_PATHS {
        let (world, publisher, subscriber) = met(&[], at_dialler);
        let other: &'static Heard = Box::leak(Box::default());
        let unrelated = subscriber_of(&subscriber, UNRELATED, other);
        let sender = Sender::new(&publisher, via, KEY);
        let put = || {
            world.turns_to_rest();
            sender.put(1);
            world.turns_to_rest();
        };
        leg(&put, via, &subscriber);
        assert_eq!(other.samples.load(SeqCst), 0, "{via:?}: not its key");
        sender.end();
        undeclare_subscriber(unrelated);
        world.end([subscriber, publisher]);
    }
}

/// A subscriber declared after puts nobody wanted is handed every put from the first one made once
/// its declaration arrived. Turned red by a publisher that goes on leaving the put unwritten.
#[test]
fn a_subscriber_declared_after_the_publisher_has_been_putting_starts_to_receive() {
    on_both_paths(|put, via, subscriber| {
        for _ in 0..3 {
            put();
        }
        let heard: &'static Heard = Box::leak(Box::default());
        let wanted = subscriber_of(subscriber, WANTED, heard);
        for sent in 1..=3 {
            put();
            assert_eq!(heard.samples.load(SeqCst), sent, "{via:?}: put {sent}");
        }
        undeclare_subscriber(wanted);
    });
}

/// A subscriber is handed each put until it undeclares, and none after. Turned red by a put that is
/// still handed to a subscriber that has gone.
#[test]
fn a_subscriber_that_undeclared_receives_nothing_that_is_put_afterwards() {
    on_both_paths(|put, via, subscriber| {
        let heard: &'static Heard = Box::leak(Box::default());
        let wanted = subscriber_of(subscriber, WANTED, heard);
        put();
        assert_eq!(heard.samples.load(SeqCst), 1, "{via:?}: CONTROL");
        undeclare_subscriber(wanted);
        for _ in 0..3 {
            put();
        }
        assert_eq!(heard.samples.load(SeqCst), 1, "{via:?}: once undeclared");
    });
}

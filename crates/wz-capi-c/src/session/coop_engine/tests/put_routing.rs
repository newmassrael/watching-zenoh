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

/// Puts of a node whose one client reads nothing: one that waits for its room is told that no link
/// had any, unless the node's own subscriber heard it, and one that may be dropped is answered as
/// zenoh-c answers it, with success (`publish_refusal`), whoever drives the node. The CONTROL is the
/// first of each, which the client's link takes. Turned red by `Session::routed_answer` answering what
/// no link took as sent, by a drop told as a put that failed, and by a put its router's links refused
/// kept from the node's own subscribers (`Session::put_once`).
#[cfg(all(feature = "router-node", feature = "time-base"))]
#[test]
fn a_nodes_put_its_client_has_no_room_for_is_answered_as_it_rides() {
    use crate::publisher::{Z_CONGESTION_CONTROL_BLOCK, Z_CONGESTION_CONTROL_DROP};
    use crate::result::Z_EGENERIC;

    // More than a link holds of what its stream did not take, in every two puts.
    const BYTES: usize = 60_000;
    const PUTS: usize = 6;
    let message = vec![7_u8; BYTES];
    for (congestion, own_hears, told) in [
        (Z_CONGESTION_CONTROL_BLOCK, false, Z_EGENERIC),
        (Z_CONGESTION_CONTROL_BLOCK, true, Z_OK),
        (Z_CONGESTION_CONTROL_DROP, false, Z_OK),
    ] {
        let case = format!("congestion {congestion}, own subscriber {own_hears}");
        let world = crate::sim_world::World::timed_by_looks(1);
        let endpoint = format!("[\"{}\"]", crate::sim_world::World::locator(0));
        let node = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
                // Well within a lease, so that the wait ends before the client's link does.
                (
                    "transport/link/tx/queue/congestion_control/block/wait_before_close",
                    "20000".to_owned(),
                ),
                (
                    "zext",
                    r#"{ policies: { "tx-expiry-keeps-session": "on" } }"#.to_owned(),
                ),
            ],
            "the node opens",
        );
        let client = world.opened(
            &[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ],
            "its client opens",
        );
        world.turns_to_rest();
        let (at_client, own): (&'static Heard, &'static Heard) =
            (Box::leak(Box::default()), Box::leak(Box::default()));
        let subscribers = [
            subscriber_of(&client, WANTED, at_client),
            subscriber_of(&node, if own_hears { WANTED } else { UNRELATED }, own),
        ];
        // SAFETY: a local the default assigns whole.
        let mut options = unsafe {
            let mut options = std::mem::MaybeUninit::uninit();
            crate::publisher::z_publisher_options_default(options.as_mut_ptr());
            options.assume_init()
        };
        options.congestion_control = congestion;
        let publisher = super::pair::publisher_under(&node, KEY, &mut options);
        world.turns_to_rest();
        world.stop_reading(&client);
        let codes = [(); PUTS].map(|()| {
            let mut payload = crate::abi::z_owned_bytes_t::null_value();
            // SAFETY: every argument is a local of the test's, live for its call.
            unsafe {
                assert_eq!(
                    crate::bytes::z_bytes_copy_from_buf(
                        &mut payload,
                        message.as_ptr(),
                        message.len()
                    ),
                    Z_OK
                );
                let mut moved = crate::abi::z_moved_bytes_t { _this: payload };
                crate::publisher::z_publisher_put(
                    crate::publisher::z_publisher_loan(&publisher),
                    &mut moved,
                    std::ptr::null_mut(),
                )
            }
        });
        assert_eq!(codes[0], Z_OK, "CONTROL: {case}: {codes:?}");
        assert_eq!(codes[PUTS - 1], told, "{case}: {codes:?}");
        let heard = [own, at_client].map(|heard| heard.samples.load(SeqCst));
        assert_eq!(heard, [usize::from(own_hears) * PUTS, 0], "{case}");
        super::pair::undeclare_publisher(publisher);
        for subscriber in subscribers {
            undeclare_subscriber(subscriber);
        }
        world.end([client, node]);
    }
}

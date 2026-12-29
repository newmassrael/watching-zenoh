// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A listening session bounds what a link it accepted may take over its handshake by what its config
//! states for `transport/unicast/accept_timeout`, by zenoh's ten seconds where it states nothing,
//! and how many links may be in their handshake at once by `transport/unicast/accept_pending`. The
//! far end is a stream of the world no session has, which connects and says nothing, and the bounds
//! run on the world's time.

use std::sync::Arc;

use crate::sim_world::{Node, World};

/// A peer that listens on the world's first locator and states `more`, in a world of its own.
fn listening(more: &[(&'static str, &str)]) -> (Arc<World>, Node) {
    let world = World::new();
    let mut entries = vec![
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
    ];
    entries.extend(more.iter().map(|&(key, value)| (key, value.to_owned())));
    let session = world.opened(&entries, "the listener opens");
    (world, session)
}

/// A link that says nothing is closed when the time the config states has passed and not before; with
/// none stated, zenoh's ten seconds. Turned red by a bound that is a constant, whatever the config
/// states, or one the session machine's own second cuts short.
#[test]
fn a_silent_link_is_closed_when_its_accept_timeout_has_passed() {
    for (stated, bound) in [(Some("400"), 400), (None, 10_000)] {
        let more = stated.map(|stated| ("transport/unicast/accept_timeout", stated));
        let (world, session) = listening(more.as_slice());
        let silent = world.stranger_dials(0);
        world.turns_to_rest();
        world.run_ms(bound - 10);
        assert!(world.is_up(silent), "10 ms short of {bound} ms");
        world.run_ms(20);
        assert!(!world.is_up(silent), "10 ms past {bound} ms");
        world.end([session]);
    }
}

/// A link whose first batch is no opening is told so and closed soon after, though its peer never hangs
/// up, and leaves its place to the next: with one link allowed in its handshake at once, a second
/// is taken once the first went. CONTROL: the refused link stands while its peer has the time to
/// read the Close, and none of the ten seconds a silent one has is waited. Turned red by a refused
/// link that waits for its peer, or whose end no step is told of.
#[test]
fn a_refused_link_is_closed_without_its_peer_and_leaves_its_place() {
    const KEEP_ALIVE: u8 = 0x04;
    // A Close of the session for an invalid message, in a batch of its own.
    const REFUSED: [u8; 4] = [2, 0, 0x03, 0x02];
    for batch in [&[KEEP_ALIVE][..], &[]] {
        let (world, session) = listening(&[("transport/unicast/accept_pending", "1")]);
        let refused = world.stranger_dials(0);
        world.says(refused, batch);
        world.turns_to_rest();
        assert_eq!(world.heard(refused), REFUSED, "{batch:?}");
        assert!(
            world.is_up(refused),
            "its peer may read the Close: {batch:?}"
        );
        let at = world.now_ms();
        world.turns_until("the refused link closes", || !world.is_up(refused));
        let took = world.now_ms() - at;
        assert!(took <= 200, "closed after {took} ms: {batch:?}");
        // The step that closed the link leaves its place to the one after.
        world.turns_to_rest();
        let next = world.stranger_dials(0);
        world.turns_to_rest();
        assert!(world.is_up(next), "the place is the next link's: {batch:?}");
        world.end([session]);
    }
}

/// A link that arrives while as many as the config allows are in their handshake is closed at once,
/// and those before it go on. Turned red by a bound that is not read, or one that closes the link
/// already accepted.
#[test]
fn a_link_past_the_stated_pending_bound_is_closed_at_once() {
    let (world, session) = listening(&[("transport/unicast/accept_pending", "1")]);
    let first = world.stranger_dials(0);
    world.turns_to_rest();
    let second = world.stranger_dials(0);
    let at = world.now_ms();
    world.turns_until("the second link is judged", || !world.is_up(second));
    assert_eq!(world.now_ms(), at, "closed with no time passed");
    assert!(world.is_up(first), "the link inside the bound of one");
    world.end([session]);
}

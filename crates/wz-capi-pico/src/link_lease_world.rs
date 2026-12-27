// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session of the simulated world (`crate::sim_world`) whose own lease is shorter than the
//! keep-alive period of the peer it dialled: it holds the link for the lease the peer advertised.
//! zenoh-pico's session holds it for its own, and lets a link go that its peer speaks on in time
//! (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
//! `param->_lease = (oam._body._open._lease < Z_TRANSPORT_LEASE) ? oam._body._open._lease : Z_TRANSPORT_LEASE;`).

use crate::session::{engine_held, session_handle};
use crate::sim_world::{Node, World};
use crate::z_session_loan;

/// The lease the dialling session states for itself, well under the keep-alive period of a
/// listener of the build's lease.
const SHORT_LEASE_MS: u64 = 1_000;

/// How long the world's time moves once the link is up: eight of the dialler's own leases, and
/// more than two keep-alive periods of the listener's.
const WATCHED_MS: u64 = 8_000;

/// How many links of `node`'s session are up.
fn faces_up(node: &Node) -> usize {
    // SAFETY: a session of the world's, whose handle stands while the test holds the node.
    unsafe { session_handle(z_session_loan(node.place())) }
        .map_or(0, |handle| engine_held(handle).faces_up())
}

/// A session that states a lease of `SHORT_LEASE_MS` and dialled a listener of the build's lease
/// holds the link while the world's time moves `WATCHED_MS` with nothing put: the link is never
/// seen down after a step, nor dialled a second time. Turned red by a link let go by the dialler's
/// own lease (`SessionLinkActions::adopted_lease_ms`).
#[test]
fn a_link_held_for_its_peers_lease_outlives_a_shorter_own_lease() {
    assert!(
        wz_session_core::caps::PICO_LEASE_MS as u64 >= 4 * SHORT_LEASE_MS,
        "CONTROL: the listener's lease is told apart from the dialler's"
    );
    let world = World::new();
    let listening = world.listening();
    world.limit_next_open(&format!("PICO_LEASE_MS={SHORT_LEASE_MS}"));
    let dialling = world.dialling();
    world.turns_until("the link to come up", || {
        faces_up(&dialling) == 1 && faces_up(&listening) == 1
    });
    let from = world.now_ms();
    while world.now_ms() - from < WATCHED_MS {
        world.advance_ms(100);
        world.turn();
        assert!(
            faces_up(&dialling) == 1 && world.dials() == 1,
            "the link let go {} ms after it came up",
            world.now_ms() - from
        );
    }
    world.end([dialling, listening]);
}

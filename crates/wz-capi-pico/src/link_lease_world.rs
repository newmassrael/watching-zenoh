// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session of the simulated world (`crate::sim_world`) whose own lease is shorter than the
//! keep-alive period of the peer it dialled, in a build with `zenoh-session-rules`: under
//! `link-lease` = `peers` it holds the link for the lease the peer advertised, as zenoh does, and
//! under `dialler-adopts`, zenoh-pico's, it lets the link go by its own.

use core::ffi::CStr;

use crate::result::Z_OK;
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

/// Whether the link of a session that states a lease of `SHORT_LEASE_MS` and `link-lease` =
/// `lease`, dialled to a listener of the build's lease, is let go while the world's time moves
/// `WATCHED_MS` with nothing put: its link seen down after a step, or dialled a second time.
fn let_go_under(lease: &'static CStr) -> bool {
    let world = World::new();
    let listening = world.listening();
    world.limit_next_open(&format!("PICO_LEASE_MS={SHORT_LEASE_MS}"));
    world.configure_next_open(move |config| {
        // SAFETY: the config the open is about to consume, loaned, and C strings.
        let told = unsafe {
            crate::config_policy::zext_config_set_policy(
                config,
                c"link-lease".as_ptr(),
                lease.as_ptr(),
            )
        };
        assert_eq!(
            told, Z_OK,
            "a build with zenoh-session-rules holds {lease:?}"
        );
    });
    let dialling = world.dialling();
    world.turns_until("the link to come up", || {
        faces_up(&dialling) == 1 && faces_up(&listening) == 1
    });
    let from = world.now_ms();
    let mut let_go = false;
    while world.now_ms() - from < WATCHED_MS {
        world.advance_ms(100);
        world.turn();
        let_go |= faces_up(&dialling) == 0 || world.dials() > 1;
    }
    world.end([dialling, listening]);
    let_go
}

/// A session whose own lease is shorter than its peer's keep-alive period holds its link under
/// `link-lease` = `peers`, for the lease the peer advertised; the CONTROL is the same session
/// under zenoh-pico's `dialler-adopts`, which adopts its own shorter lease and lets the quiet link
/// go. Turned red by an open that runs the link under zenoh-pico's lease whatever the policy
/// states, as a build whose domain of `link-lease` holds zenoh-pico's value alone does.
#[test]
fn a_link_held_for_its_peers_lease_outlives_a_shorter_own_lease() {
    assert!(
        wz_session_core::caps::PICO_LEASE_MS as u64 >= 4 * SHORT_LEASE_MS,
        "CONTROL: the listener's lease is told apart from the dialler's"
    );
    assert!(
        let_go_under(c"dialler-adopts"),
        "CONTROL: under dialler-adopts the quiet link goes by the dialler's own lease"
    );
    assert!(
        !let_go_under(c"peers"),
        "under peers the link is held for the lease the listener advertised"
    );
}

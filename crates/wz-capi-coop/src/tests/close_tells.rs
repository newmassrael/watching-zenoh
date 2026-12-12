// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's close tells the peer of each of its links, which its wire dialect decides
//! (`WireDialect::tells_peers_of_a_close`). The test runs in the simulated world
//! (`tests::sim`) under each seed of its list: the router is the world's stand-in, over a datagram
//! link whose lease the test's clock never runs out, so its session ends by a Close alone.

use wz_capi_port::SessionDrive;
use wz_session_core::wire_dialect::WireDialect;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Sim};
use super::CatchAll;
use crate::CoopConfig;

/// A session's close tells the router of its link so with a Close in zenoh's dialect, as a client
/// and as a peer that dialled it, and tells it nothing in zenoh-pico's, whose close writes nothing
/// on its links; either way the close leaves no link held in the session's table of faces. The
/// CONTROL is the router's session before the close, which runs over the link the table holds.
/// Turned red by a close that tells the peers whatever the dialect (`end_links` in `engine.rs`),
/// one that tells none, or one that leaves the link held (`EndIo`).
#[test]
fn a_close_tells_the_peer_of_each_link_as_the_dialect_says() {
    let cases = [
        (WireDialect::Zenoh, WhatAmI::Client, true),
        (WireDialect::Zenoh, WhatAmI::Peer, true),
        (WireDialect::Pico, WhatAmI::Client, false),
        (WireDialect::Pico, WhatAmI::Peer, false),
    ];
    each_seed(|seed| {
        for (dialect, whatami, told) in cases {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(
                CoopConfig {
                    whatami,
                    ..sim.config()
                }
                .spoken_in(dialect),
            );
            assert!(
                !router.ended(),
                "CONTROL: the router's session runs while the session is open"
            );
            assert_eq!(engine.links_held(), 1, "CONTROL: the face holds its link");
            SessionDrive::close(&*engine);
            sim.turns_to_rest();
            assert_eq!(engine.links_held(), 0, "{dialect:?} as {whatami:?}");
            assert_eq!(
                router.ended(),
                told,
                "{dialect:?} as {whatami:?}: whether the router read a Close"
            );
        }
    });
}

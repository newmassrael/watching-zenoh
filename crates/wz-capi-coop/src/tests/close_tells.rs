// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's close tells the peer of each of its links: a Close on every link, in either
//! wire dialect. The tests run in the simulated world (`tests::sim`) under each seed of its list,
//! over datagram links whose lease the test's clock never runs out, so a peer's session ends by a
//! Close alone.

use wz_capi_port::SessionDrive;
use wz_session_core::wire_dialect::WireDialect;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Sim};
use super::CatchAll;
use crate::CoopConfig;

/// The host a node of the world dials the session's port from.
#[cfg(feature = "udp-listen")]
const DIALLER_HOST: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3));

/// A session's close tells the router of its link so with a Close, as a client and as a peer that
/// dialled it, in zenoh's dialect and in zenoh-pico's alike: zenoh's close tells each link
/// (`io/zenoh-transport/src/unicast/universal/transport.rs` @ `let msg: TransportMessage = Close {`),
/// and zenoh-pico's writes nothing on its transport
/// (`vendor/zenoh-pico/src/session/utils.c` @ `z_result_t _z_session_close(_z_session_t *zn) {`),
/// which the preset does not follow, as it leaves a peer over a datagram link to hold the session
/// until its lease runs out. The close leaves no link held in the session's table of faces. The
/// CONTROL is the router's session before the close, which runs over the link the table holds.
/// Turned red by a close that tells the peer nothing in either dialect (`end_links` in
/// `engine.rs`), or one that leaves the link held (`EndIo`).
#[test]
fn a_close_tells_the_peer_of_each_link_as_the_dialect_says() {
    let cases = [
        (WireDialect::Zenoh, WhatAmI::Client, true),
        (WireDialect::Zenoh, WhatAmI::Peer, true),
        (WireDialect::Pico, WhatAmI::Client, true),
        (WireDialect::Pico, WhatAmI::Peer, true),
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

/// A zenoh-pico peer's close tells the peer of every link it holds with a Close: the link it
/// dialled and the link a node dialled into its port, as zenoh's peer tells each link of each
/// transport (`io/zenoh-transport/src/unicast/manager.rs` @ `let _ = tu.close(close::reason::GENERIC).await;`).
/// The CONTROL is both peers' sessions running before the close. Turned red by a close that tells
/// a link nothing.
#[cfg(feature = "udp-listen")]
#[test]
fn a_pico_peers_close_tells_every_link_it_holds() {
    use super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::{client_config, config_zid, ROUTER_ZID};
    use std::net::SocketAddr;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let port = SocketAddr::new(SESSION_HOST, 7447);
        let dialled =
            sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
        let session = sim.open_handed(
            SESSION_HOST,
            CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa8),
                endpoints: vec![format!("udp/{STAND_IN_AT}")],
                listen: vec![format!("udp/{port}")],
                ..client_config()
            }
            .spoken_in(WireDialect::Pico),
        );
        let dialling = sim.udp_stand_in_dialling(DIALLER_HOST, port, 0xc5, WhatAmI::Peer);
        sim.turns_until("the session to hold both faces", || session.faces_up() == 2);
        assert!(
            !dialled.ended() && !dialling.ended(),
            "CONTROL: both peers' sessions run while the session is open"
        );
        drop(session);
        sim.turns_to_rest();
        assert!(dialled.ended(), "the peer the session dialled read a Close");
        assert!(
            dialling.ended(),
            "the peer that dialled the session's port read a Close"
        );
    });
}

/// A zenoh-pico peer told a Close by its peer ends that face at once, long before the lease would,
/// as zenoh-pico drops a peer whose Close it reads
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `ret = _Z_ERR_CONNECTION_CLOSED;`): two
/// sessions of zenoh-pico's dialect, one listening and one dialling it, over a datagram link whose
/// lease the clock never runs out. The CONTROL is each holding the other's face before the close.
/// Turned red by a close that tells the link nothing, or a Close read that leaves the face up.
#[cfg(feature = "udp-listen")]
#[test]
fn a_pico_peer_told_a_close_ends_its_face_before_its_lease() {
    use super::sim::SESSION_HOST;
    use super::{client_config, config_zid};
    use std::net::SocketAddr;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let port = SocketAddr::new(SESSION_HOST, 7447);
        let listener = sim.open_handed(
            SESSION_HOST,
            CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa8),
                listen: vec![format!("udp/{port}")],
                ..client_config()
            }
            .spoken_in(WireDialect::Pico),
        );
        let dialler = sim.open_handed(
            DIALLER_HOST,
            CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa9),
                endpoints: vec![format!("udp/{port}")],
                ..client_config()
            }
            .spoken_in(WireDialect::Pico),
        );
        sim.turns_until("each session to hold the other's face", || {
            listener.faces_up() == 1 && dialler.faces_up() == 1
        });
        drop(listener);
        sim.turns_to_rest();
        assert_eq!(
            dialler.faces_up(),
            0,
            "the dialler read the Close and ended its face, the clock standing still"
        );
    });
}

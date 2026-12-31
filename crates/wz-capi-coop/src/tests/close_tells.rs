// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's close tells the peer of each of its links, which its queue decides
//! (`TxQueueConf::tells_its_end`, the `close-tells-peers` policy). The tests run in the simulated world
//! (`tests::sim`) under each seed of its list, over datagram links, which have no end of a stream
//! to read: a peer's session ends by a Close, or by its lease once the test moves the clock.

use wz_capi_port::SessionDrive;
#[cfg(feature = "udp-listen")]
use wz_session_core::wire_dialect::WireDialect;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Sim};
use super::CatchAll;
use crate::CoopConfig;

/// The host a node of the world dials the session's port from.
#[cfg(feature = "udp-listen")]
const DIALLER_HOST: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3));

/// `config` in zenoh-pico's dialect, its queue telling a link's end where `tells`: the pico ABI's
/// open of a session that states `close-tells-peers` off and of one that states nothing.
#[cfg(feature = "udp-listen")]
fn pico_telling(config: crate::tests::Stated, tells: bool) -> crate::tests::Stated {
    config.spoken_in(WireDialect::Pico).telling(tells)
}

/// A session's close tells the router of its link so with a Close where its queue says so, as a
/// client and as a peer that dialled it, and tells it nothing where it does not; either way the
/// close leaves no link held in the session's table of faces. The CONTROL is the router's session
/// before the close, which runs over the link the table holds. Turned red by a close that tells the
/// peers whatever the queue (`end_links` in `engine.rs`), one that tells none, or one that leaves
/// the link held (`EndIo`).
#[test]
fn a_close_tells_the_peer_of_each_link_as_its_queue_says() {
    let cases = [
        (WhatAmI::Client, true),
        (WhatAmI::Peer, true),
        (WhatAmI::Client, false),
        (WhatAmI::Peer, false),
    ];
    each_seed(|seed| {
        for (whatami, told) in cases {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(
                sim.config()
                    .with(|config| CoopConfig { whatami, ..config })
                    .telling(told),
            );
            assert!(
                !router.ended(),
                "CONTROL: the router's session runs while the session is open"
            );
            assert_eq!(engine.links_held(), 1, "CONTROL: the face holds its link");
            SessionDrive::close(&*engine);
            sim.turns_to_rest();
            assert_eq!(engine.links_held(), 0, "told {told} as {whatami:?}");
            assert_eq!(
                router.ended(),
                told,
                "told {told} as {whatami:?}: whether the router read a Close"
            );
        }
    });
}
/// A peer of the pico ABI that states `close-tells-peers` off says nothing on its links, as
/// zenoh-pico's (`vendor/zenoh-pico/src/session/utils.c` @
/// `z_result_t _z_session_close(_z_session_t *zn) {`), and one that states nothing ends every link it holds with a Close, the link it dialled and the link
/// a node dialled into its port, as zenoh's peer does
/// (`io/zenoh-transport/src/unicast/manager.rs` @ `let _ = tu.close(close::reason::GENERIC).await;`).
/// The CONTROL is both peers' sessions running before the close. Turned red by a close that tells
/// whatever the queue says, or one that tells the dialled link alone.
#[cfg(feature = "udp-listen")]
#[test]
fn a_pico_peers_close_tells_every_link_it_holds_unless_stated_off() {
    use super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::{client_config, config_zid, ROUTER_ZID};
    use std::net::SocketAddr;

    each_seed(|seed| {
        for tells in [false, true] {
            let sim = Sim::new(seed);
            let port = SocketAddr::new(SESSION_HOST, 7447);
            let dialled =
                sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
            let session = sim.open_handed(
                SESSION_HOST,
                pico_telling(
                    client_config()
                        .with(|config| CoopConfig {
                            whatami: WhatAmI::Peer,
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xa8),
                            ..asks
                        })
                        .dial(vec![format!("udp/{STAND_IN_AT}")])
                        .listen(vec![format!("udp/{port}")]),
                    tells,
                ),
            );
            let dialling = sim.udp_stand_in_dialling(DIALLER_HOST, port, 0xc5, WhatAmI::Peer);
            sim.turns_until("the session to hold both faces", || session.faces_up() == 2);
            assert!(
                !dialled.ended() && !dialling.ended(),
                "CONTROL: both peers' sessions run while the session is open"
            );
            drop(session);
            sim.turns_to_rest();
            assert_eq!(
                (dialled.ended(), dialling.ended()),
                (tells, tells),
                "whether the peer dialled and the peer that dialled read a Close"
            );
        }
    });
}

/// A zenoh-pico peer over a datagram link holds the session of a peer that closed without a word
/// until its lease runs out, and ends it at once where the close told it, as zenoh-pico drops a
/// peer whose Close it reads (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
/// `ret = _Z_ERR_CONNECTION_CLOSED;`). The CONTROL is each session holding the other's face before
/// the close. Turned red by a close that tells whatever the queue says, a Close read that leaves
/// the face up, or a lease that does not end a silent peer's.
#[cfg(feature = "udp-listen")]
#[test]
fn a_pico_peer_holds_a_silent_peers_session_until_its_lease() {
    use super::sim::SESSION_HOST;
    use super::{client_config, config_zid};
    use std::net::SocketAddr;

    each_seed(|seed| {
        for tells in [false, true] {
            let sim = Sim::new(seed);
            let port = SocketAddr::new(SESSION_HOST, 7447);
            let listener = sim.open_handed(
                SESSION_HOST,
                pico_telling(
                    client_config()
                        .with(|config| CoopConfig {
                            whatami: WhatAmI::Peer,
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xa8),
                            ..asks
                        })
                        .listen(vec![format!("udp/{port}")]),
                    tells,
                ),
            );
            let dialling = client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa9),
                    ..asks
                })
                .dial(vec![format!("udp/{port}")]);
            let lease_ms = dialling.lease_ms;
            let dialler = sim.open_handed(DIALLER_HOST, pico_telling(dialling, tells));
            sim.turns_until("each session to hold the other's face", || {
                listener.faces_up() == 1 && dialler.faces_up() == 1
            });
            drop(listener);
            sim.turns_to_rest();
            assert_eq!(
                dialler.faces_up(),
                usize::from(!tells),
                "the clock standing still, a Close alone ends the face (told: {tells})"
            );
            for _ in 0..10 {
                sim.advance_ms(lease_ms / 5);
                sim.turns_to_rest();
            }
            assert_eq!(dialler.faces_up(), 0, "past the lease no face is held");
        }
    });
}

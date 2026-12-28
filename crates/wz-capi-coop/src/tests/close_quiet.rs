// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's close leaves a peer whose stack has every byte and whose program has not read
//! them, where that stack throws them away once the connection is reset, as Windows's does
//! (`Sim::reset_takes_unread`): the close listens to the peer until it ends its stream, or was
//! silent for longer than a live one is, by the session's clock. Beside a peer that dialled the
//! session, which may keep its stream open and say nothing once it read the Close, it listens only
//! where that silence is a short one.

use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::rc::Rc;

use wz_capi_port::{SessionDrive, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::WhatAmI;

use super::sim::{
    each_seed, speak_beside, turn_beside, IpEngine, Sim, StandIn, SESSION_HOST, STAND_IN_AT,
};
use super::{client_config, config_zid, CatchAll, ROUTER_LEASE_MS, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

const KEY: &str = "demo/close/quiet";

/// The puts the peer has not read as the session closes.
const PUTS: usize = 4;

/// Where a session that listens does, and the host its peer dials from.
const LISTENS_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);
const PEER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The one peer of the session.
#[derive(Clone, Copy, Debug)]
enum Peer {
    /// The router the session dialled, of the lease [`ROUTER_LEASE_MS`].
    Router,
    /// A node that calls itself a peer and dialled the session, of this lease.
    Dialled { lease_ms: u64 },
}

/// A session at rest over TCP with `peer`, a stand-in of the world, which then reads nothing and is
/// sent [`PUTS`] puts, and where the peer's end of the stream is.
fn behind(sim: &Sim, peer: Peer) -> (Rc<StandIn>, EngineHold<IpEngine>, SocketAddr) {
    sim.reset_takes_unread();
    let (stand_in, engine, at) = match peer {
        Peer::Router => {
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
            (router, engine, STAND_IN_AT)
        }
        Peer::Dialled { lease_ms } => {
            let engine = sim.open_ip(
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        zid: config_zid(0xa1),
                        ..config
                    })
                    .listen(vec![format!("tcp/{LISTENS_AT}")]),
            );
            let dialler = sim.dialler().leasing(lease_ms);
            let stand_in = dialler.tcp(PEER_HOST, LISTENS_AT, 0xc1, WhatAmI::Peer, CatchAll::Held);
            let at = sim
                .dialled_from(PEER_HOST, LISTENS_AT)
                .expect("the peer's stream");
            (stand_in, engine, at)
        }
    };
    let stand_in = Rc::new(stand_in);
    sim.rest(&engine);
    stand_in.freeze();
    let opts = PublishOptions::put().with_locality(Locality::Remote);
    for n in 0..PUTS {
        let value = [u8::try_from(n).expect("a few puts")];
        engine
            .publish_on_wire_all(KEY, &WireKey::literal(), &value, &opts)
            .expect("the session sends the put");
    }
    (stand_in, engine, at)
}

/// The puts of [`KEY`] the stand-in read.
fn heard(router: &StandIn) -> usize {
    router.seen(|s| s.samples.iter().filter(|(key, _)| key == KEY).count())
}

/// A peer that sends a KeepAlive after the close began, and reads only then, reads every put: the
/// close holds the stream while the peer speaks, and returns once the peer read the end. So for the
/// router the session dialled and for a peer that dialled it with a lease of a second. The CONTROL is
/// the peer before the close, which had read none.
/// Turned red by a close that lets go of its peer once the peer's stack has every byte
/// (`StreamFlow::read_out_by_us` in `wz-runtime-coop`): the KeepAlive is answered with a reset, and
/// the peer's stack throws the puts away.
#[test]
fn a_peer_that_speaks_before_it_reads_loses_no_put_to_the_close() {
    /// The waits of the close before the peer speaks, and before it reads.
    const SPEAKS_AT: usize = 3;
    const READS_AT: usize = 6;
    let each_peer = [Peer::Router, Peer::Dialled { lease_ms: 1_000 }];
    each_seed(|seed| {
        for who in each_peer {
            let sim = Sim::new(seed);
            let (router, engine, at) = behind(&sim, who);
            assert_eq!(heard(&router), 0, "CONTROL seed {seed:#x}: nothing is read");
            let (peer, waits) = (Rc::clone(&router), Cell::new(0));
            sim.beside_stream_waits(move || {
                waits.set(waits.get() + 1);
                if waits.get() == SPEAKS_AT {
                    speak_beside(at);
                }
                if waits.get() >= READS_AT {
                    peer.thaw();
                    turn_beside();
                }
            });
            SessionDrive::close(&*engine);
            // A close that did not wait let go of the stream by now.
            speak_beside(at);
            router.thaw();
            sim.turns_to_rest();
            assert_eq!(
                heard(&router),
                PUTS,
                "seed {seed:#x}, {who:?}: every put the session sent reached the peer"
            );
        }
    });
}

/// A peer that hangs with every byte in its stack holds the close for half the lease it said, by the
/// session's clock: a platform whose wait of a millisecond takes twelve makes a twelfth of the waits,
/// and no more. A peer that dialled the session holds it so where that is a second at most, and not
/// at all past it: one that read the Close and keeps its socket, as zenoh-pico's does, is alike.
/// Turned red by a close that counts each wait as what it asked for (`Session::let_go_links`), which
/// holds the program twelve times as long, or by one that listens to a peer that dialled for the
/// half of any lease (`SessionLinkActions::peer_may_stay_open`).
#[test]
fn a_close_over_waits_that_take_long_ends_by_the_sessions_clock() {
    const WAIT_MS: u64 = 12;
    for (who, held_ms) in [
        (Peer::Router, ROUTER_LEASE_MS / 2),
        (Peer::Dialled { lease_ms: 1_000 }, 500),
        (Peer::Dialled { lease_ms: 2_000 }, 1_000),
        (
            Peer::Dialled {
                lease_ms: ROUTER_LEASE_MS,
            },
            0,
        ),
    ] {
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (_peer, engine, _) = behind(&sim, who);
        let (clock, waits) = (sim.clock(), Rc::new(Cell::new(0u64)));
        let made = Rc::clone(&waits);
        sim.beside_stream_waits(move || {
            made.set(made.get() + 1);
            clock.advance_ms(WAIT_MS);
        });
        SessionDrive::close(&*engine);
        assert_eq!(waits.get(), held_ms.div_ceil(WAIT_MS), "{who:?}");
    }
}

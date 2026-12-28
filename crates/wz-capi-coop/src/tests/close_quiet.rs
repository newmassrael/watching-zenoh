// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's close leaves a peer whose stack has every byte and whose program has not read
//! them, where that stack throws them away once the connection is reset, as Windows's does
//! (`Sim::reset_takes_unread`): the close listens to the peer until it ends its stream, or was
//! silent for longer than a live one is, by the session's clock.

use std::cell::Cell;
use std::rc::Rc;

use wz_capi_port::{SessionDrive, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;

use super::sim::{each_seed, speak_beside, turn_beside, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::{CatchAll, ROUTER_LEASE_MS, ROUTER_ZID};
use crate::EngineHold;

const KEY: &str = "demo/close/quiet";

/// The puts the peer has not read as the session closes.
const PUTS: usize = 4;

/// A session at rest over TCP with the world's stand-in, which then reads nothing and is sent
/// [`PUTS`] puts.
fn behind(sim: &Sim) -> (Rc<StandIn>, EngineHold<IpEngine>) {
    sim.reset_takes_unread();
    let router = Rc::new(sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held));
    let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
    sim.rest(&engine);
    router.freeze();
    let opts = PublishOptions::put().with_locality(Locality::Remote);
    for n in 0..PUTS {
        let value = [u8::try_from(n).expect("a few puts")];
        engine
            .publish_on_wire_all(KEY, &WireKey::literal(), &value, &opts)
            .expect("the session sends the put");
    }
    (router, engine)
}

/// The puts of [`KEY`] the stand-in read.
fn heard(router: &StandIn) -> usize {
    router.seen(|s| s.samples.iter().filter(|(key, _)| key == KEY).count())
}

/// A peer that sends a KeepAlive after the close began, and reads only then, reads every put: the
/// close holds the stream while the peer speaks, and returns once the peer read the end. The CONTROL
/// is the peer before the close, which had read none.
/// Turned red by a close that lets go of its peer once the peer's stack has every byte
/// (`StreamFlow::read_out_by_us` in `wz-runtime-coop`): the KeepAlive is answered with a reset, and
/// the peer's stack throws the puts away.
#[test]
fn a_peer_that_speaks_before_it_reads_loses_no_put_to_the_close() {
    /// The waits of the close before the peer speaks, and before it reads.
    const SPEAKS_AT: usize = 3;
    const READS_AT: usize = 6;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = behind(&sim);
        assert_eq!(heard(&router), 0, "CONTROL seed {seed:#x}: nothing is read");
        let (peer, waits) = (Rc::clone(&router), Cell::new(0));
        sim.beside_stream_waits(move || {
            waits.set(waits.get() + 1);
            if waits.get() == SPEAKS_AT {
                speak_beside(STAND_IN_AT);
            }
            if waits.get() >= READS_AT {
                peer.thaw();
                turn_beside();
            }
        });
        SessionDrive::close(&*engine);
        // A close that did not wait let go of the stream by now.
        speak_beside(STAND_IN_AT);
        router.thaw();
        sim.turns_to_rest();
        assert_eq!(
            heard(&router),
            PUTS,
            "seed {seed:#x}: every put the session sent reached the peer"
        );
    });
}

/// A peer that hangs with every byte in its stack holds the close for half the lease it said, by the
/// session's clock: a platform whose wait of a millisecond takes twelve makes a twelfth of the waits,
/// and no more. Turned red by a close that counts each wait as what it asked for
/// (`Session::let_go_links`), which holds the program twelve times as long.
#[test]
fn a_close_over_waits_that_take_long_ends_by_the_sessions_clock() {
    const WAIT_MS: u64 = 12;
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (_router, engine) = behind(&sim);
    let (clock, waits) = (sim.clock(), Rc::new(Cell::new(0u64)));
    let made = Rc::clone(&waits);
    sim.beside_stream_waits(move || {
        made.set(made.get() + 1);
        clock.advance_ms(WAIT_MS);
    });
    SessionDrive::close(&*engine);
    assert_eq!(
        waits.get(),
        (ROUTER_LEASE_MS / 2).div_ceil(WAIT_MS),
        "the waits that take half the peer's lease"
    );
}

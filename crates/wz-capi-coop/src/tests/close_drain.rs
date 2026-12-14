// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's close does with the reliable puts it accepted and its link has not written:
//! each link writes what it holds before its stream ends, in either wire dialect, the dialect
//! deciding only whether a Close goes behind it (`WireDialect::tells_peers_of_a_close`). The
//! close waits for the stream's room within the link's close window, the keep-alive interval,
//! given again each turn the stream takes bytes, so a peer that reads slowly still has it all and
//! one that reads nothing holds the close no longer than that window. The tests run in the
//! simulated world (`tests::sim`) under each seed of its list, the session dialling the world's
//! stand-in over a stream whose room the test withholds and gives.

use wz_capi_port::{FanoutError, SessionDrive, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::reliability::Reliability;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::wire_dialect::WireDialect;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, room_again, room_for_one_write, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::{CatchAll, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// The puts a slow peer is sent before the close.
const PUTS: usize = 4;

const KEY: &str = "demo/close";

/// The cases of a close: each dialect, as a client and as a peer that dialled the stand-in.
const CASES: [(WireDialect, WhatAmI); 4] = [
    (WireDialect::Zenoh, WhatAmI::Client),
    (WireDialect::Zenoh, WhatAmI::Peer),
    (WireDialect::Pico, WhatAmI::Client),
    (WireDialect::Pico, WhatAmI::Peer),
];

/// The reliable, blocking put of the `n`th value to the session's remote faces.
fn put(engine: &IpEngine, n: usize) -> Result<usize, FanoutError> {
    let value = [u8::try_from(n).expect("a few puts")];
    let opts = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_reliability(Reliability::Reliable)
        .with_congestion_control(CongestionControl::Block);
    engine.publish_on_wire_all(KEY, &WireKey::literal(), &value, &opts)
}

/// A session of `dialect` as `whatami`, dialling the world's stand-in over TCP, at rest after
/// its open, and the stand-in, which keeps what it is sent. A lane of its links holds one batch, as
/// a link of the arena does whatever its queue says, so each put waits for the one before it where a
/// link has lanes of its own (`link-pipeline`) too.
fn opened(sim: &Sim, dialect: WireDialect, whatami: WhatAmI) -> (StandIn, EngineHold<IpEngine>) {
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let base = sim.config();
    let engine = sim.open_ip(
        CoopConfig {
            whatami,
            endpoints: vec![format!("tcp/{STAND_IN_AT}")],
            tx_queue: TxQueueConf {
                sizes: [1; wz_session_core::qos::Priority::NUM],
                ..base.tx_queue
            },
            ..base
        }
        .spoken_in(dialect),
    );
    sim.rest(&engine);
    (router, engine)
}

/// The puts of [`KEY`] the stand-in read.
fn heard(router: &StandIn) -> usize {
    router.seen(|s| s.samples.iter().filter(|(key, _)| key == KEY).count())
}

/// Reliable puts made to a peer that reads one message each time a sender waits for its room all
/// reach it, the last of them, which the stream still owes when the session closes, written by
/// the close once the peer reads again: in zenoh-pico's dialect, whose close writes no Close, as
/// in zenoh's. The CONTROL is the peer before the close, which read every put but the owed one.
/// Turned red by a close that lets a link go without writing what it holds where its peer is told
/// nothing (`LinkSupervisor::end_faces` in `wz-runtime-coop`), which loses the last put.
#[test]
fn a_close_writes_the_puts_it_accepted_in_either_dialect() {
    each_seed(|seed| {
        for (dialect, whatami) in CASES {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim, dialect, whatami);
            sim.withhold_room(STAND_IN_AT);
            for n in 0..PUTS {
                // The peer reads the message owed before this put once the put waits for room.
                sim.beside_withheld_room(|| room_for_one_write(STAND_IN_AT));
                assert!(
                    put(&engine, n).is_ok(),
                    "CONTROL {dialect:?} as {whatami:?}: put {n} accepted"
                );
            }
            assert!(
                engine.owes_write(),
                "CONTROL {dialect:?} as {whatami:?}: the stream owes the last put"
            );
            sim.turns_to_rest();
            assert_eq!(
                heard(&router),
                PUTS - 1,
                "CONTROL {dialect:?} as {whatami:?}: the peer read every put but the owed one"
            );
            // The peer reads again while the close waits for the stream's room.
            sim.beside_withheld_room(|| room_again(STAND_IN_AT));
            SessionDrive::close(&*engine);
            sim.turns_to_rest();
            assert_eq!(
                heard(&router),
                PUTS,
                "{dialect:?} as {whatami:?}: every put the session sent reached the peer"
            );
        }
    });
}

/// A close whose stream never has room again ends within the link's close window, which is below
/// the session's lease, in either dialect: the close waits for a slow peer and not for one that
/// reads nothing, and what the stream did not take is not written. The CONTROL is the put the
/// stream owes before the close. Turned red by a close that waits without bound on a stream that
/// takes nothing, or by one that does not wait at all where its peer is told nothing
/// (`LinkSupervisor::end_faces`).
#[test]
fn a_close_on_a_stream_that_takes_nothing_ends_within_its_window() {
    each_seed(|seed| {
        for (dialect, whatami) in CASES {
            let sim = Sim::new(seed);
            let lease_us = sim.config().lease_ms * 1000;
            let (router, engine) = opened(&sim, dialect, whatami);
            sim.withhold_room(STAND_IN_AT);
            assert!(put(&engine, 0).is_ok(), "CONTROL: the put accepted");
            assert!(
                engine.owes_write(),
                "CONTROL {dialect:?} as {whatami:?}: the stream owes the put"
            );
            let before_us = sim.clock().now_us();
            SessionDrive::close(&*engine);
            let waited_us = sim.clock().now_us() - before_us;
            assert!(
                waited_us > 0,
                "{dialect:?} as {whatami:?}: the close waited for the stream's room"
            );
            assert!(
                waited_us < lease_us,
                "{dialect:?} as {whatami:?}: within its window, {waited_us} us of a {lease_us} us lease"
            );
            assert!(
                SessionDrive::is_closed(&*engine),
                "{dialect:?} as {whatami:?}: closed"
            );
            sim.turns_to_rest();
            assert_eq!(
                heard(&router),
                0,
                "{dialect:?} as {whatami:?}: the peer read none"
            );
        }
    });
}

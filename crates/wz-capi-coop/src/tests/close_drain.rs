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

/// Whether a link keeps what its stream did not take of a put and writes it at a later step, or at
/// its close. Where none does a put is written whole in its own call, or refused there.
const KEEPS_REST: bool = cfg!(wz_runtime_link_owes);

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
        base.with(|config| CoopConfig {
            whatami,
            tx_queue: TxQueueConf {
                sizes: [1; wz_session_core::qos::Priority::NUM],
                ..config.tx_queue
            },
            ..config
        })
        .dial(vec![format!("tcp/{STAND_IN_AT}")])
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
/// reach it, the last of them, which a link that keeps a rest still owes when the session closes,
/// written by the close once the peer reads again: in zenoh-pico's dialect, whose close writes no
/// Close, as in zenoh's. The CONTROL is the peer before the close, which read every put but the
/// owed one.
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
            assert_eq!(
                engine.owes_write(),
                KEEPS_REST,
                "CONTROL {dialect:?} as {whatami:?}: whether the stream owes the last put"
            );
            sim.turns_to_rest();
            assert_eq!(
                heard(&router),
                PUTS - usize::from(KEEPS_REST),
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
/// reads nothing, and what the stream did not take is not written. A close with nothing to write, no
/// put owed and no Close of its dialect's, waits for no room. The CONTROL is the put the stream owes
/// before the close, where a link keeps a rest. Turned red by a close that waits without bound on a stream that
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
            if KEEPS_REST {
                assert!(put(&engine, 0).is_ok(), "CONTROL: the put accepted");
            }
            assert_eq!(
                engine.owes_write(),
                KEEPS_REST,
                "CONTROL {dialect:?} as {whatami:?}: whether the stream owes the put"
            );
            let before_us = sim.clock().now_us();
            SessionDrive::close(&*engine);
            let waited_us = sim.clock().now_us() - before_us;
            assert_eq!(
                waited_us > 0,
                KEEPS_REST || dialect.tells_peers_of_a_close(),
                "{dialect:?} as {whatami:?}: whether the close waited for the stream's room"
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

/// A put whose door read the session open, the program's close beginning only after that reading,
/// as it would on another thread, is taken as any put made before the close: the engine sends it
/// on the link the close has not ended yet, so its answer is the send's and nothing of the session
/// stalls. The door's one reading (`Session::life`) is where a write and a close are ordered, as
/// zenoh-pico's session check is read once at its door (`vendor/zenoh-pico/src/api/api.c` @
/// `_z_session_weak_upgrade_if_open(&pub->_zn);`). The CONTROL is the door's reading once the
/// close began, closed. Turned red by a put body that reads the close's mark again and refuses a
/// put its door took.
#[test]
fn a_put_its_door_took_before_the_close_began_is_sent() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, WireDialect::Pico, WhatAmI::Peer);
        assert!(
            !engine.life().is_closed(),
            "seed {seed:#x}: the door reads the session open"
        );
        engine.mark_closing();
        assert!(
            engine.life().is_closed(),
            "CONTROL: seed {seed:#x}: a door once the close began"
        );
        let sent = put(&engine, 0);
        assert!(
            sent.is_ok(),
            "seed {seed:#x}: the put its door took: {sent:?}"
        );
        sim.turns_to_rest();
        assert_eq!(
            heard(&router),
            1,
            "seed {seed:#x}: the peer read the put on the link the close has not ended"
        );
        SessionDrive::close(&*engine);
    });
}

/// A link whose lease ran out, its peer silent and reading nothing, is closed by the read that
/// finds the lease's end with one attempt at what it owes and its Close, waiting for nothing, in
/// either dialect: a peer that is gone holds no read of the session, and so none of the session's
/// other faces, for the close's window, which a live peer's close is given. The clock moves past
/// the lease at once, as on a host that slept, and the next read finds the end. The CONTROL is the
/// put the stream owes when the lease runs out, where a link keeps a rest; where none does the Close
/// alone finds the stream full. Turned red by a close of a link lost to its lease
/// that waits for its stream's room (`SessionLinkActions::lease_lost`).
#[test]
fn a_link_whose_lease_ran_out_is_closed_waiting_for_nothing() {
    /// What the read may spend on the lease's end: under the finest wait of the close's clock.
    const AT_ONCE_US: u64 = 1_000;
    /// The most steps of the read, none of which waits, until it tells the face lost.
    const STEPS: usize = 16;
    each_seed(|seed| {
        for (dialect, whatami) in CASES {
            let sim = Sim::new(seed);
            let lease_ms = sim.config().lease_ms;
            let (router, engine) = opened(&sim, dialect, whatami);
            sim.withhold_room(STAND_IN_AT);
            if KEEPS_REST {
                assert!(put(&engine, 0).is_ok(), "CONTROL: the put accepted");
            }
            assert_eq!(
                engine.owes_write(),
                KEEPS_REST,
                "CONTROL {dialect:?} as {whatami:?}: whether the stream owes the put"
            );
            router.freeze();
            sim.advance_ms(lease_ms + 1);
            let from = sim.clock().now_us();
            for _ in 0..STEPS {
                if engine.faces_up() == 0 {
                    break;
                }
                let _ = SessionDrive::step_once(&*engine, 0);
            }
            let spent = sim.clock().now_us() - from;
            assert_eq!(
                engine.faces_up(),
                0,
                "{dialect:?} as {whatami:?}: the read after the lease's end lost the face \
                 (seed {seed:#x})"
            );
            assert!(
                spent < AT_ONCE_US,
                "{dialect:?} as {whatami:?}: the read spent {spent} us closing a link whose peer \
                 is gone (seed {seed:#x})"
            );
        }
    });
}

/// A close that waits for its stream's room holds nothing of the session at the wait, so a peer
/// whose reader needs the session first is read: the hold is the thread's mark of a session's lock.
/// A read made meanwhile leaves the link to the close, which writes the put it owes.
/// A close beside it, on another thread, waits for it: it returns with the links let go of. CONTROL:
/// the close waited for the room, and the close beside it found it under way. Turned red by a drain
/// made under the session's lock (`Session::drain_links`), by a read that lets go of a link the close
/// still writes (`Session::close_row`), and by a second close that returns while
/// the first is under way (`Session::close_again`).
#[cfg(all(wz_runtime_link_owes, feature = "listen", feature = "threads"))]
#[test]
fn a_close_waits_for_room_with_nothing_held_and_a_close_beside_it_for_that_close() {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::mpsc;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, WireDialect::Zenoh, WhatAmI::Peer);
        sim.withhold_room(STAND_IN_AT);
        assert!(put(&engine, 0).is_ok(), "CONTROL: the put accepted");
        assert!(engine.owes_write(), "CONTROL: the stream owes the put");
        let held = Rc::new(Cell::new(None));
        let second = Rc::new(Cell::new(None));
        let beside_read = Rc::new(Cell::new((false, 0)));
        let left = beside_read.clone();
        let (finds, spawned, closes) = (held.clone(), second.clone(), engine.clone());
        sim.beside_withheld_room(move || {
            let any_held = wz_platform::sync::SessionHeld::any_here();
            finds.set(Some(any_held));
            if !any_held {
                // A read beside the wait finds the session closed, and one past that look, at its
                // rows as the close began, leaves the link to the close.
                let read = SessionDrive::step_once(&*closes, 0);
                let let_go = closes.let_go_links();
                left.set((read.is_err() && !let_go, closes.links_held()));
                // What the close beside this one says first: that it waits, or that it returned.
                let (says, said) = mpsc::channel::<&str>();
                let waits = says.clone();
                closes.takes.close_awaited.set(Box::new(move |_| {
                    let _ = waits.send("waits");
                }));
                let closing = std::thread::spawn(move || {
                    SessionDrive::close(&*closes);
                    let links = closes.links_held();
                    let _ = says.send("returned");
                    links
                });
                let first = said.recv().expect("the close beside this one says one");
                spawned.set(Some((first, closing)));
            }
            room_again(STAND_IN_AT);
        });
        SessionDrive::close(&*engine);
        assert_eq!(
            held.get(),
            Some(false),
            "seed {seed:#x}: whether the session is held at the close's wait"
        );
        assert_eq!(
            beside_read.get(),
            (true, 1),
            "seed {seed:#x}: a read beside the wait refused, and the links left to the close"
        );
        let (first, closing) = second.take().expect("CONTROL: a close beside it");
        assert_eq!(first, "waits", "seed {seed:#x}: the close beside it waits");
        assert_eq!(
            closing.join().expect("the close beside it returns"),
            0,
            "seed {seed:#x}: the links it returned with"
        );
        sim.turns_to_rest();
        assert_eq!(heard(&router), 1, "seed {seed:#x}: the put owed written");
    });
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The close's hand-over of the rows to a reader that stands up beside it: a reader hands the rows'
//! close over only on a session its close released (`Session::hand_over_close`), and leaves a
//! session closed and not yet released to the close's own try of the seat.
//!
//! The test runs in the simulated world (`tests::sim`) under each seed of its list. The close runs
//! on a thread of its own, held by the test's seams at its mark (`Takes::close_marked`), while the
//! test's thread sits as the reader and stands up; a reader that lets go of the rows there is held
//! in the seat (`Takes::seated_let_go`) until the close returned. Every order of the two threads
//! is the runtime's model search (`faces::searches`); here the one order is made by the test.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{mpsc, Arc};

use super::sim::{each_seed, Sim};
use super::CatchAll;

/// A reader that stands up between the close's mark of the session and its release reads the
/// session closed while no row of it can close whole yet, and the close may find it still in the
/// seat when it tries it: the reader leaves the rows to the close, so the links go with the close.
/// The close is held at its mark (`Takes::close_marked`) until the reader stood up, and a reader
/// that let go of the rows there is held in the seat (`Takes::seated_let_go`) until the close
/// returned. CONTROL: the session held its link before. Turned red, one link held past the close,
/// by a reader that lets go of the rows on a session closed and not yet released
/// (`Session::hand_over_close`).
#[test]
fn a_reader_up_between_the_close_mark_and_its_release_leaves_the_rows_to_the_close() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        assert_eq!(
            engine.links_held(),
            1,
            "CONTROL: seed {seed:#x}: the session's link"
        );
        let (stand, stand_up) = mpsc::channel::<()>();
        let (stood, stood_up) = mpsc::channel::<()>();
        let (returned, close_returned) = mpsc::channel::<()>();
        let held_in_the_seat = Arc::new(AtomicBool::new(false));
        let reader = std::thread::current().id();
        let held = held_in_the_seat.clone();
        let told = stood.clone();
        engine.takes.seated_let_go.set(Box::new(move |_| {
            if std::thread::current().id() == reader {
                held.store(true, SeqCst);
                told.send(()).expect("the close waits for the reader");
                let _ = close_returned.recv();
            }
        }));
        engine.takes.close_marked.set(Box::new(move |_| {
            stand.send(()).expect("the reader sits");
            stood_up.recv().expect("the reader stands up");
        }));
        std::thread::scope(|threads| {
            let closing = engine.sit_as_reader(|| {
                let closing = threads.spawn(|| {
                    wz_capi_port::SessionDrive::close(&*engine);
                    let _ = returned.send(());
                });
                stand_up
                    .recv()
                    .expect("the close marked the session closed");
                closing
            });
            if !held_in_the_seat.load(SeqCst) {
                stood.send(()).expect("the close waits for the reader");
            }
            closing.join().expect("the close returns");
        });
        assert_eq!(
            engine.links_held(),
            0,
            "seed {seed:#x}: the links went with the close"
        );
    });
}

/// A session of one link over a stream, whose end its peer tells: a datagram link has none.
#[cfg(all(feature = "query", feature = "queryable"))]
fn over_tcp() -> super::Stated {
    super::client_config().dial(vec![format!("tcp/{}", super::sim::STAND_IN_AT)])
}

/// A close whose link's peer has not ended its stream leaves the peer to the reader another thread
/// found in the seat, waits for that reader for the time it was given and no longer, and returns
/// with the link held still: a reader in a callback of the program's bounds nothing. The reader,
/// once it stands up, ends the link with no wait for the peer, whose time is spent. The close is
/// made on the reader's own thread, which waits for no reader, and its wait is made on another,
/// given 30 ms, where a close makes it: past the session's release and before the close's end
/// (`Takes::close_window`). CONTROL: the close left the link held. Turned red by a close that reads
/// the link beside the reader or waits past its time (`Session::let_go_link_by`), or by a reader
/// that waits for a peer whose time is spent (`Standing::EXPIRED`, `Session::let_go_links`).
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_reader_past_the_close_due_lets_its_link_go_with_no_wait_for_the_peer() {
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let _router = sim.tcp_stand_in(super::sim::STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
    let engine = sim.open_ip(over_tcp());
    sim.turns_to_rest();
    sim.break_every_stream();
    let waited = sim.waits_on_one_stream();
    let held = Arc::new(std::sync::OnceLock::new());
    let into = held.clone();
    engine
        .takes
        .close_window
        .set(Box::new(move |session: &dyn std::any::Any| {
            let session = session
                .downcast_ref::<super::sim::IpEngine>()
                .expect("the sim's session");
            let before = session.links_held();
            std::thread::scope(|threads| {
                threads.spawn(|| {
                    session.let_go_link_by(30_000, &mut crate::engine::HoldersWait::new());
                });
            });
            into.set((before, session.links_held())).expect("one close");
        }));
    engine.sit_as_reader(|| {
        wz_capi_port::SessionDrive::close(&*engine);
        assert_eq!(
            held.get(),
            Some(&(1, 1)),
            "CONTROL: the link was held as the wait began, and nothing was freed under the reader"
        );
        assert_eq!(engine.links_held(), 1, "the close left the link");
        assert_eq!(
            sim.waits_on_one_stream(),
            waited,
            "the close read nothing of the link"
        );
    });
    assert_eq!(engine.links_held(), 0, "the reader let the link go");
    assert_eq!(
        sim.waits_on_one_stream(),
        waited,
        "with no wait for a peer whose time is spent"
    );
}

/// A close that finds the seat free reads the peers out itself for as long as a peer is given: links
/// whose peers have not ended their streams are waited for there side by side, by the thread that
/// holds the rows' read slots, so two silent peers hold the close no longer than one. CONTROL: both
/// links were up. Turned red by a close that leaves each link's peer to that link's own end
/// (no read of them in `Session::let_go_links`), which waits for one after
/// the other.
#[cfg(all(feature = "push", feature = "query", feature = "queryable"))]
#[test]
fn a_close_that_sits_down_waits_for_its_peers_ends_side_by_side() {
    let second_at = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let _router = sim.tcp_stand_in(super::sim::STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
    let _second = sim.tcp_stand_in(second_at, 0xd9, CatchAll::None);
    let engine = sim.open_ip(over_tcp());
    engine
        .attach_face(&format!("tcp/{second_at}"))
        .expect("a free face is dialled");
    sim.reads_until(&engine, "the attached face to come up", || {
        engine.faces_up() == 2
    });
    sim.turns_to_rest();
    assert_eq!(engine.links_held(), 2, "CONTROL: a link to each peer");
    // A peer sent nothing of the program's is not waited for.
    engine
        .publish_on_wire_all(
            "demo/close/mark",
            &wz_capi_port::WireKey::literal(),
            &[0],
            &wz_session_core::publish_options::PublishOptions::put()
                .with_locality(wz_session_core::locality::Locality::Remote),
        )
        .expect("the session sends the put");
    sim.turns_to_rest();
    sim.break_every_stream();
    let waited = sim.waits_on_one_stream();
    wz_capi_port::SessionDrive::close(&*engine);
    assert_eq!(engine.links_held(), 0, "the close let the links go");
    assert_eq!(
        (sim.waits_on_one_stream() - waited) as u64,
        wz_session_core::caps::LINK_CLOSE_LINGER_US as u64
            / wz_runtime_coop::session_drive::READ_OUT_TICK_US,
        "a wait at each tick of the time the peer is given"
    );
}

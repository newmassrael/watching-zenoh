// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session the program steps itself (`SessionDrive::step_once`): opened without its read task,
//! it reads, keeps its lease, dials a lost link again and runs its callbacks only inside the
//! program's steps, each step waiting for input no longer than the bound it is given. A step is
//! refused while the read task runs.
//!
//! Each test runs in the simulated world (`tests::sim`): the router stand-in runs only when the
//! session waits or the test turns the world, and the clock moves only when the test moves it, so
//! what a step finds is the script's and not the host's timing. Two steps made at once on two
//! threads are the host's (`tests::step_host`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{FanoutError, PeerLists, SessionDrive, StepRefused, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, Sim, SimEngine, STAND_IN_AT};
#[cfg(feature = "threads")]
use super::Command;
use super::{CatchAll, ROUTER_ZID};
use crate::CoopConfig;

/// The seed every test here runs on: the session's and the stand-in's entropy.
const SEED: u64 = 0x5eed_5732;

/// A subscriber on `demo/**` that counts what it is handed.
fn counted(engine: &SimEngine) -> Arc<AtomicUsize> {
    let received = Arc::new(AtomicUsize::new(0));
    let count = received.clone();
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    received
}

/// A session with no read task knows its peer as the router it announced itself, by its zid, and
/// declares, receives and publishes through the program's steps alone, each bounded at nothing
/// (only what is ready is read), and none of those steps waits. The CONTROL is the push waiting at
/// the session's end before any step: nothing is handed to the subscriber between two steps.
/// Turned red by a read the open starts, by a delivery made outside a step, and by a step bounded
/// at nothing that waits.
#[test]
fn a_session_without_its_read_task_round_trips_by_its_steps_alone() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config());
    assert!(
        !SessionDrive::read_task_is_running(&*engine),
        "the open starts no read task"
    );
    assert!(
        engine.has_router_peer(),
        "the peer announced itself a router"
    );
    assert_eq!(
        engine.peer_identities(),
        vec![(vec![ROUTER_ZID; 4], 0)],
        "and its zid"
    );
    let _open = sim.take_waits();
    let declares_before = router.seen(|s| s.declares);
    let received = counted(&engine);
    sim.steps_until(&engine, 0, "the stand-in to see the subscriber", || {
        router.seen(|s| s.declares) > declares_before
    });

    router.push("demo/a", b"hello");
    sim.turn();
    assert!(
        sim.waiting_for_the_session() > 0,
        "the push waits at the session's end"
    );
    assert_eq!(
        received.load(Ordering::SeqCst),
        0,
        "CONTROL: nothing is handed out while the program makes no step"
    );
    sim.steps_until(&engine, 0, "the push", || {
        received.load(Ordering::SeqCst) == 1
    });

    engine
        .publish_on_wire_all(
            "demo/b",
            &WireKey::literal(),
            b"world",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
    sim.steps_until(&engine, 0, "the stand-in to receive the put", || {
        router.seen(|s| {
            s.samples
                .iter()
                .any(|(k, v)| k == "demo/b" && v == b"world")
        })
    });
    let waits = sim.take_waits();
    assert!(
        waits.iter().all(|&us| us == 0),
        "a step bounded at nothing waits for no input: {waits:?}"
    );
}

/// A put whose link has room asks the session's links for no wait and spends none of its time,
/// whether it may be dropped or must wait for room: what a program that steps the session itself
/// spends between two of its puts is its own steps' waits for input. The CONTROL is a blocking put
/// once the link's room is withheld, which waits on the session's clock. Turned red by a put with
/// room that waits for anything, asked of the links or spent on the clock.
#[test]
fn a_put_whose_link_has_room_waits_for_nothing() {
    const PUTS: usize = 16;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let client = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.rest(&client);
        let _settling = sim.take_asked_waits();
        let since = sim.clock().now_us();
        let put = |congestion| {
            client.publish_on_wire_all(
                "demo/put",
                &WireKey::literal(),
                b"no-wait",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(congestion),
            )
        };
        for congestion in [CongestionControl::Drop, CongestionControl::Block] {
            for _ in 0..PUTS {
                put(congestion).expect("a put the link carries");
            }
        }
        let asked = sim.take_asked_waits();
        assert!(
            asked.is_empty(),
            "a put with room asks no wait: {asked:?} (seed {seed:#x})"
        );
        assert_eq!(
            sim.clock().now_us(),
            since,
            "a put with room spends no time (seed {seed:#x})"
        );
        sim.rest(&client);
        assert_eq!(
            peer.seen(|s| s.samples.iter().filter(|(k, _)| k == "demo/put").count()),
            2 * PUTS,
            "every put reached the peer (seed {seed:#x})"
        );

        sim.withhold_room(STAND_IN_AT);
        let mut waited = false;
        for _ in 0..PUTS {
            let _ = put(CongestionControl::Block);
            if sim.clock().now_us() > since {
                waited = true;
                break;
            }
        }
        assert!(
            waited,
            "CONTROL: a blocking put with no room waits on the clock (seed {seed:#x})"
        );
    });
}

/// A step bounded at nothing reads what reached the session's link after earlier steps bounded
/// at nothing found the link empty and the links settled. The CONTROL is the push waiting at the
/// session's end before the steps. Turned red by a step that passes over a link its last read
/// found empty with no wait to say the link has input again.
#[test]
fn a_step_bounded_at_nothing_reads_what_came_after_a_step_found_nothing() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let received = counted(&engine);
    sim.steps_until(&engine, 0, "the stand-in to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });
    sim.rest(&engine);

    router.push("demo/a", b"late");
    sim.turn();
    assert!(
        sim.waiting_for_the_session() > 0,
        "CONTROL: the push waits at the session's end"
    );
    sim.rest(&engine);
    assert_eq!(
        received.load(Ordering::SeqCst),
        1,
        "a step bounded at nothing reads what its link holds"
    );
}

/// A peer that hangs (no Close, nothing more on its link) is expired by the lease the program's
/// steps keep on the session's clock, the session dials again, declares what it holds over the
/// new link, and receives as before, every turn of it made inside a step. The CONTROL is the
/// session still open once its link is gone. Turned red by a lease kept by anything but the
/// steps, and by a session that ends with its link instead of dialling again.
#[test]
fn a_lease_that_runs_out_between_steps_is_dialled_again_by_the_steps() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config().with(|config| CoopConfig {
        lease_ms: 600,
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    }));
    let received = counted(&engine);
    sim.steps_until(&engine, 10, "the stand-in to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });

    router.freeze();
    sim.steps_with_time(&engine, 10, "the lease to run out", || {
        engine.peer_identities().is_empty()
    });
    assert!(
        !SessionDrive::is_closed(&*engine),
        "CONTROL: the session outlives the link its lease ended"
    );
    drop(router);

    let router = sim.stand_in(CatchAll::None);
    sim.steps_with_time(&engine, 10, "the session to declare again", || {
        router.seen(|s| s.declares >= 1)
    });
    assert_eq!(engine.peer_identities(), vec![(vec![ROUTER_ZID; 4], 0)]);
    router.push("demo/a", b"again");
    sim.steps_until(&engine, 10, "the push over the new link", || {
        received.load(Ordering::SeqCst) == 1
    });
}

/// A step bounded at nothing asks its links for no wait. The CONTROL is the read with no bound of
/// its own, which waits on the quiet link for the config's 100 ms. Turned red by a step that
/// waits past its bound, and by a read that does not wait for the config's bound.
// The wait that a quiet read makes on its link is the one a build with a read task beside the
// program's calls makes.
#[cfg(feature = "threads")]
#[test]
fn a_step_bounded_at_nothing_waits_for_no_input() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    sim.rest(&engine);
    let _settling = sim.take_waits();

    SessionDrive::step_once(&*engine, 0).expect("the session steps");
    let stepped = sim.take_waits();
    assert!(
        stepped.iter().all(|&us| us == 0),
        "a step bounded at nothing does not wait for input: {stepped:?}"
    );
    SessionDrive::read(&*engine, false).expect("the session reads");
    let read = sim.take_waits();
    assert_eq!(
        read.iter().max(),
        Some(&100_000),
        "CONTROL: a read of no bound of its own waits up to 100 ms: {read:?}"
    );
}

/// A peer that lost the only link it held, and dials and listens on no port, waits on each read
/// for the config's bound with nothing to wait for on its links, as zenoh-pico's read task waits
/// 100 ms where its list of peers is empty (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `return _z_fut_fn_result_wake_up_after(100);`): a read that made no wait would be made again
/// at once by the read task, for as long as the session lives. The CONTROL is the same read while
/// the link is up, and the session going on past the loss. Turned red by a read whose links give
/// nothing to wait for that makes no wait with time left in its bound (`wait_bound`
/// answering `None`).
// The wait a read makes is recorded where the session's wake stands beside its links, as in a
// build with a read task beside the program's calls.
#[cfg(feature = "threads")]
#[test]
fn a_peer_with_no_link_left_waits_its_bound_on_each_read() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let peer = sim.open(sim.config().with(|config| CoopConfig {
        whatami: wz_session_core::WhatAmI::Peer,
        ..config
    }));
    sim.rest(&peer);
    let _settling = sim.take_waits();
    SessionDrive::read(&*peer, false).expect("the peer reads");
    let up = sim.take_waits();
    assert_eq!(
        up.iter().max(),
        Some(&100_000),
        "CONTROL: a read of the peer's link waits up to 100 ms: {up:?}"
    );

    router.send(Command::Close);
    drop(router);
    sim.reads_until(&peer, "the peer's link to go", || peer.faces_up() == 0);
    assert!(
        !SessionDrive::is_closed(&*peer),
        "CONTROL: the peer's session goes on past the loss"
    );
    let _going = sim.take_waits();
    for read in 0..3 {
        SessionDrive::read(&*peer, false).expect("the peer reads");
        let waits = sim.take_waits();
        assert!(
            waits.iter().any(|&us| us > 0),
            "read {read}: a peer with no link left waits for time on a read: {waits:?}"
        );
    }
    SessionDrive::close(&*peer);
}

/// An open taken only as far as its first dial returns with no link up, having waited for nothing,
/// and the program's steps complete the handshake: the stand-in answers only when the world turns,
/// which no call of the open does. The CONTROL is the link down at the open's return. Turned red by
/// an open that waits for the handshake (the world never turns inside it, so it would end with its
/// open deadline, not with the link up), and by steps that do not finish a dial the open began.
#[test]
fn an_open_that_only_begins_its_dial_leaves_the_handshake_to_the_steps() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::Held);
    let engine = sim.open_begun(sim.config());
    assert_eq!(
        engine.faces_up(),
        0,
        "CONTROL: the open returned before the link was up"
    );
    assert!(
        !SessionDrive::read_task_is_running(&*engine),
        "the open starts no read task"
    );
    sim.steps_until(&engine, 0, "the steps to bring the link up", || {
        engine.faces_up() == 1
    });
}

/// What a program does between an open that only began its dial and the link coming up: a
/// subscriber it declares is kept and declared to the peer once the link is up, once; a write it
/// makes is refused at once and counted, nothing of it sent then or later; once the link is up a
/// write is not refused. The CONTROL is the same session once its link is up, whose write is not.
/// Turned red by a declaration lost or told twice (once kept, once again at the link's replay), by
/// a write held and sent once the link is up, and by a refusal not counted.
#[test]
fn what_is_done_while_opening_is_declared_once_or_refused_and_counted() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::Held);
    let engine = sim.open_begun(sim.config());
    let received = counted(&engine);
    assert_eq!(engine.faces_up(), 0, "declared while opening");
    assert!(
        engine.write_unlinked(),
        "a write with no link up is refused"
    );
    assert_eq!(engine.take_writes_not_sent(), 1, "and counted");
    assert_eq!(engine.take_writes_not_sent(), 0, "the count is taken");
    sim.steps_until(&engine, 0, "the stand-in to see the subscriber", || {
        router.seen(|s| !s.subscribers.is_empty())
    });
    sim.rest(&engine);
    assert_eq!(
        router.seen(|s| s.subscribers.len()),
        1,
        "the subscriber declared while opening is declared once"
    );
    assert_eq!(
        router.seen(|s| s.pushes),
        0,
        "the refused write was never sent"
    );
    assert!(
        !engine.write_unlinked(),
        "CONTROL: a write with the link up is not refused"
    );
    assert_eq!(engine.take_writes_not_sent(), 0);
    router.push("demo/a", b"hello");
    sim.turn();
    sim.steps_until(&engine, 0, "the push to reach the subscriber", || {
        received.load(Ordering::SeqCst) == 1
    });
}

/// A put made while the session holds no transport answers the link lost, hands nothing to the
/// session's own subscriber and is counted, under the one take of the session its decision makes.
/// The CONTROL is the same put once the link is up, sent and handed on under as many takes as the
/// put after it. Turned red by a put answered as sent with no link to send it, by one that takes
/// the session again to ask for its transport, and by a delivery made before the refusal.
#[test]
fn a_put_with_no_transport_answers_the_link_lost_under_one_take() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::Held);
    let engine = sim.open_begun(sim.config());
    let received = counted(&engine);
    let takes = || engine.takes.core.load(Ordering::SeqCst);
    let put = |locality| {
        let before = takes();
        let answered = engine.publish_on_wire_all(
            "demo/a",
            &WireKey::literal(),
            b"v",
            &PublishOptions::put().with_locality(locality),
        );
        (answered, takes() - before)
    };
    assert_eq!(
        put(Locality::Remote),
        (Err(FanoutError::LinkLost), 1),
        "a put to the links alone"
    );
    assert_eq!(
        put(Locality::Any),
        (Err(FanoutError::LinkLost), 1),
        "a put to the links and the session"
    );
    assert_eq!(received.load(Ordering::SeqCst), 0, "handed to no one");
    assert_eq!(engine.take_writes_not_sent(), 2, "each is counted");
    assert!(
        put(Locality::SessionLocal).0.is_ok(),
        "a put that no link carries asks for no transport"
    );
    assert_eq!(engine.take_writes_not_sent(), 0);
    sim.steps_until(&engine, 0, "the link to come up", || engine.faces_up() == 1);
    sim.rest(&engine);
    let (first, _) = put(Locality::Remote);
    let (second, again) = put(Locality::Remote);
    assert!(first.is_ok() && second.is_ok(), "CONTROL: sent once up");
    assert_eq!(
        again, 1,
        "CONTROL: a put on a link that is up takes it once"
    );
    sim.steps_until(&engine, 0, "the stand-in to hear both", || {
        router.seen(|s| s.pushes) == 2
    });
    assert_eq!(engine.take_writes_not_sent(), 0, "and none is counted");
}

/// A step's report tells when the session is next due, how many links are up and the writes
/// refused since the last report: with the link up and at rest, the next due is a time the lease
/// bounds (its keep-alive or its lease check), never nothing; the writes refused while opening are
/// reported once. The CONTROL is the first report, taken before the link is up. Turned red by a due
/// read apart from the wait (none, or past the lease), and by a count that is not taken.
#[test]
fn a_step_report_tells_the_next_due_the_links_up_and_the_writes_refused() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::Held);
    let engine = sim.open_begun(sim.config());
    assert!(engine.write_unlinked(), "a write with no link up");
    let first = engine
        .step_reported(0)
        .expect("a session without its read task steps");
    assert_eq!(first.writes_not_sent, 1, "the refused write is reported");
    sim.steps_until(&engine, 0, "the link to come up", || engine.faces_up() == 1);
    sim.rest(&engine);
    let report = engine.step_reported(0).expect("steps");
    assert_eq!(report.faces_up, 1);
    assert_eq!(report.writes_not_sent, 0, "reported once");
    assert!(
        report.next_due_ms > 0 && report.next_due_ms <= 10_000,
        "the next due is the lease's, not nothing: {report:?}"
    );
}

/// A step's report of a session that joined no group takes the session's lock not once where each
/// hold leaves the session's due beside the lock (a build that takes faces), and once elsewhere;
/// it counts the links up the session counts, and once the session is closed it reads no links. The CONTROL is
/// the count of the links up read on its own. Turned red by a report that takes the lock for its
/// links or its due, or that reads links past a close (`Session::report_read`).
#[test]
fn a_step_report_reads_its_due_and_its_links_with_no_hold_of_their_own() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config());
    sim.steps_until(&engine, 0, "the link to come up", || engine.faces_up() == 1);
    sim.rest(&engine);
    assert_eq!(engine.links_up(), 1, "CONTROL: one link up");
    let takes = || engine.takes.core.load(Ordering::SeqCst);
    let before = takes();
    let (due_ms, links) = engine.report_read(Default::default());
    let holds = takes() - before;
    assert_eq!(links, Some(1), "the report counts the link up");
    assert!(due_ms > 0, "a session at rest is due later: {due_ms}");
    assert_eq!(
        holds,
        usize::from(!cfg!(any(feature = "listen", feature = "group"))),
        "the holds the report makes"
    );
    SessionDrive::close(&*engine);
    let (_, links) = engine.report_read(Default::default());
    assert_eq!(links, None, "a closed session reads no links");
}

/// A step's report of a session whose link holds input its read took is due at once, with no hold
/// of the session and the same links told. The CONTROL is the report before the link held any and
/// once it was read. Turned red by a report that reads the rows' dues alone, which a program
/// sleeps for with input unread (`Session::rows_due_us`).
#[cfg(feature = "listen")]
#[test]
fn a_step_report_is_due_at_once_while_a_link_holds_input() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config());
    sim.steps_until(&engine, 0, "the link to come up", || engine.faces_up() == 1);
    sim.rest(&engine);
    for holds_input in [false, true, false] {
        engine.tell_input_held(holds_input);
        let held = engine.takes.core.load(Ordering::SeqCst);
        let (due_ms, links) = engine.report_read(Default::default());
        assert_eq!(engine.takes.core.load(Ordering::SeqCst) - held, 0);
        assert_eq!(due_ms == 0, holds_input, "due in {due_ms} ms");
        assert_eq!(links, Some(1));
    }
}

/// A row turned with no look answers until when it rests on its link's input alone: the earlier of
/// its life's due and its link's, and an instant that came, 0, while its link holds input, so the
/// turn leaves the next step nothing to end by. The CONTROL is the rest told again once that input
/// was read. Turned red by an answer that leaves the link's due out, or its life's, and by one that
/// takes a row owing a step for one at rest (`Session::rests_until`), or one whose link's stack
/// keeps no timer for one that is asked at each step.
#[cfg(feature = "listen")]
#[test]
fn a_row_answers_until_when_it_rests_and_0_while_its_link_holds_input() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config());
    sim.steps_until(&engine, 0, "the link to come up", || engine.faces_up() == 1);
    sim.rest(&engine);
    let of_link = engine.up_row_rests_until(u64::MAX).expect("one link up");
    assert!(
        of_link > 1 && of_link != u64::MAX,
        "the link's own due: {of_link}"
    );
    assert_eq!(engine.up_row_rests_until(1), Some(1), "its life's, sooner");
    for (holds_input, until_us) in [(true, 0), (false, of_link)] {
        engine.tell_input_held(holds_input);
        assert_eq!(
            engine.up_row_rests_until(u64::MAX),
            Some(until_us),
            "holds input: {holds_input}"
        );
    }
}

/// The row of a link whose stack keeps a timer never rests, so each step asks that stack, and the
/// row rests again once a link whose stack keeps none is placed in it, whichever came first: what
/// the row tells is its present link's, over each end and each dial anew. Turned red by a placing
/// that tells no row of a stack with no timer, or tells it of every one
/// (`SiteFacts::tell_untimed`), and by a timer told past its link's end.
#[cfg(all(wz_runtime_link_steps, feature = "listen", feature = "push"))]
#[test]
fn a_row_dialled_anew_rests_as_its_present_link_s_stack_does() {
    let sim = Sim::new(SEED);
    let mut answers = Some(sim.stand_in(CatchAll::Held));
    let engine = sim.open(sim.config().with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    }));
    for timed in [false, true, true, false] {
        sim.links_keep_a_timer(timed);
        let router = answers
            .take()
            .unwrap_or_else(|| sim.stand_in(CatchAll::Held));
        sim.steps_with_time(&engine, 10, "the link to come up", || {
            engine.faces_up() == 1
        });
        sim.steps_with_time(&engine, 10, "the row to rest, or never", || {
            timed || engine.up_row_rests_until(u64::MAX) > Some(1)
        });
        assert_eq!(
            engine.up_row_rests_until(u64::MAX) == Some(0),
            timed,
            "keeps a timer: {timed}"
        );
        router.send(super::Command::Close);
        drop(router);
        sim.steps_until(&engine, 0, "the link to be lost", || engine.faces_up() == 0);
        assert_eq!(engine.up_row_rests_until(u64::MAX), None, "no link up");
    }
}

/// A step made inside a callback reads nothing and says that a read is under way, or reports
/// the session as a step does where a report is asked, while the step that ran the callback reads on and hands out every sample. The
/// CONTROL is that step's own answer. Turned red by a refused step that answers as one that
/// stepped (`Session::reads_nothing`), which a program waiting on its answer loops on.
#[test]
fn a_step_inside_a_callback_says_a_read_is_under_way() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config());
    let answers = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (told, session) = (answers.clone(), crate::EngineHold::downgrade(&engine));
    let declares_before = router.seen(|s| s.declares);
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    if let Some(engine) = session.upgrade() {
                        told.lock().unwrap().extend([
                            SessionDrive::step_once(&*engine, 5),
                            engine.step_reported(0).map(|_| ()),
                        ]);
                    }
                }),
            ),
        )
        .expect("the session declares the subscriber");
    sim.steps_until(&engine, 0, "the stand-in to see the subscriber", || {
        router.seen(|s| s.declares) > declares_before
    });
    for _ in 0..2 {
        router.push("demo/a", b"hello");
    }
    sim.steps_until(&engine, 0, "both samples", || {
        answers.lock().unwrap().len() == 4
    });
    assert_eq!(
        *answers.lock().unwrap(),
        [
            Err(StepRefused::ReadUnderWay),
            Ok(()),
            Err(StepRefused::ReadUnderWay),
            Ok(())
        ]
    );
    assert_eq!(
        SessionDrive::step_once(&*engine, 0),
        Ok(()),
        "CONTROL: a step beside no other steps"
    );
}

/// Each call of a program that reads its session hands out all that lies on the socket of the link it
/// dialled over UDP, however the datagrams before came: behind a long run of datagrams that came
/// alone, one a call, five that came at once are heard in one call, whole and in order, with the
/// world's clock standing. A program that calls by a timer would hear them a period apart otherwise.
/// CONTROL: each lone one heard in the call behind it, and five datagrams waiting as the last call
/// begins. Turned red by a link that leaves what lies behind a datagram that came alone to the next
/// call (`StreamFlow::unit_after`), whatever it learned from the ones before.
#[test]
fn a_call_hands_out_a_burst_whole_behind_datagrams_that_came_alone() {
    use std::sync::Mutex;

    const LONE: usize = 64;
    const BURST: usize = 5;
    static VALUES: [[u8; 1]; LONE + BURST] = {
        let mut values = [[0]; LONE + BURST];
        let mut at = 0;
        while at < values.len() {
            values[at] = [at as u8];
            at += 1;
        }
        values
    };
    type Call = fn(&dyn SessionDrive) -> bool;
    let calls: [(&str, Call); 4] = [
        ("spun", |engine| engine.spin_once()),
        ("read", |engine| engine.read(false).is_ok()),
        ("stepped", |engine| engine.step_once(100).is_ok()),
        ("stepped with no time", |engine| engine.step_once(0).is_ok()),
    ];
    for (by, call) in calls {
        each_seed(|seed| {
            let case = format!("{by}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let declares_before = router.seen(|s| s.declares);
            let heard = Arc::new(Mutex::new(Vec::new()));
            let into = heard.clone();
            engine
                .declare_entity_on_wire(
                    "demo/a",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock().unwrap().push(sample.payload[0]);
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            sim.steps_until(&engine, 0, "the stand-in to see the subscriber", || {
                router.seen(|s| s.declares) > declares_before
            });
            sim.rest(&engine);
            let began_us = sim.clock().now_us();
            let (lone, burst) = VALUES.split_at(LONE);
            for (n, value) in lone.iter().enumerate() {
                router.push("demo/a", value);
                sim.turn();
                assert!(call(&*engine), "{case}");
                assert_eq!(heard.lock().unwrap().len(), n + 1, "CONTROL: {case}");
            }
            for value in burst {
                router.push("demo/a", value);
            }
            sim.turn();
            assert!(
                sim.waiting_for_the_session() >= BURST,
                "CONTROL: each a datagram of its own: {case}"
            );
            assert!(call(&*engine), "{case}");
            assert_eq!(*heard.lock().unwrap(), VALUES.concat(), "{case}");
            assert_eq!(sim.clock().now_us(), began_us, "no wait spent: {case}");
        });
    }
}

/// A step with nothing to do, its report among it, takes the session not once and reads the clock
/// once; one that waits reads it once more, after its wait. The CONTROL is the link up, and the
/// waits each step made. Turned red by a step that takes the session for its report
/// (`Session::report_read`), and by a pass or a report that reads the clock again where the step
/// did not wait (`Session::pump_wait`).
#[cfg(feature = "listen")]
#[test]
fn a_step_with_nothing_to_do_takes_no_hold_and_reads_the_clock_once() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config());
    sim.steps_until(&engine, 0, "the link to come up", || engine.faces_up() == 1);
    sim.rest(&engine);
    // A reading of 0 is the report's word for none, where the world's clock begins.
    sim.advance_ms(1);
    // A step keeps the entries its wait put for the next.
    let _ = engine.step_reported(0);
    let takes = || engine.takes.core.load(Ordering::SeqCst);
    let held = takes();
    let _ = engine.faces_up();
    assert_eq!(takes() - held, 1, "CONTROL: a hold is counted");
    let (held, read) = (takes(), engine.clock_reads());
    let report = engine.step_reported(0).expect("steps");
    assert_eq!(takes() - held, 0, "the step takes the session");
    assert_eq!(report.faces_up, 1, "CONTROL: the link is up");
    assert!(report.next_due_ms > 0, "CONTROL: nothing is due");
    assert_eq!(engine.clock_reads() - read, 1, "a step that did not wait");
    let read = engine.clock_reads();
    let report = engine.step_reported(1).expect("steps");
    assert_eq!(report.faces_up, 1);
    assert_eq!(engine.clock_reads() - read, 2, "a step that waited");
}

/// A step that hands a sample out takes the session once at most, for the link's first record of
/// its key, and reads the clock twice where it did not wait: for the step, and for the report behind the
/// sample's callback, which may have run for any time. The CONTROL is the sample, handed out by that step.
/// Turned red by a wait that takes the session with its entries kept (`Session::seat_wait`), by a
/// pass that serves the session's own entry with nothing due of it (`Session::end_pass`), and by a
/// third reading of the clock.
#[test]
#[cfg(any(feature = "listen", feature = "group"))]
fn a_step_that_hands_a_sample_out_takes_the_session_once_at_most() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config());
    let declares_before = router.seen(|s| s.declares);
    let received = counted(&engine);
    sim.steps_until(&engine, 0, "the stand-in to see the subscriber", || {
        router.seen(|s| s.declares) > declares_before
    });
    sim.rest(&engine);
    // The clock reads past the session's epoch, which the report would read anew.
    sim.advance_ms(1);
    let takes = || engine.takes.core.load(Ordering::SeqCst);
    for sample in 1..=2 {
        router.push("demo/a", b"hello");
        sim.turn();
        let (held, read) = (takes(), engine.clock_reads());
        engine.step_reported(0).expect("steps");
        let (held, read) = (takes() - held, engine.clock_reads() - read);
        assert_eq!(
            received.load(Ordering::SeqCst),
            sample,
            "CONTROL: the step hands the sample out"
        );
        assert!(held <= 1, "the step takes the session {held} times");
        assert_eq!(read, 2, "a step that did not wait, and its report");
    }
}

/// A step's report counts the next due from when the program's callbacks returned, not from the clock
/// the step began by: four gets opened at once, each to wait a little longer than the one before, the
/// first's end lasting past the limits of the others, all end by the time that call returned, for a
/// program that sleeps for what each step reports. The CONTROL is the first get, ended at its own
/// limit. Turned red by a report counted from a clock read before the step's calls
/// (`StepRead::turned`), by which the last get ends late by as much as its limit lies past the
/// first's.
#[cfg(feature = "query")]
#[test]
fn a_step_reports_its_due_from_the_end_of_a_gets_callback() {
    use std::sync::Mutex;

    use super::get::{ask_running, remote_get, settle, Inside};

    const FIRST_MS: u32 = 300;
    const APART_MS: u32 = 8;
    const CALL_MS: u32 = 100;
    const GETS: u32 = 4;
    const STEPS: usize = 256;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        settle(&sim, &router, &engine, super::Command::Silence);
        // A reading of 0 is the report's word for none, where the world's clock begins.
        sim.advance_ms(1);
        let asked_us = sim.clock().now_us();
        let ends = Arc::new(Mutex::new(Vec::new()));
        let mut legs = Vec::new();
        for get in 0..GETS {
            let mut opts = remote_get();
            opts.timeout_ms = FIRST_MS + get * APART_MS;
            let (clock, ends) = (sim.clock(), ends.clone());
            let inside: Inside = Arc::new(move || {
                ends.lock().unwrap().push(clock.now_us() - asked_us);
                if get == 0 {
                    clock.advance_ms(u64::from(CALL_MS));
                }
            });
            let (issued, leg) = ask_running(&engine, "demo/g/silent", &opts, None, Some(inside));
            assert_eq!(issued, Ok(1));
            legs.push(leg);
        }
        for _ in 0..STEPS {
            let report = engine.step_reported(0).expect("the session steps");
            sim.turn();
            if ends.lock().unwrap().len() == legs.len() {
                break;
            }
            sim.advance_ms(u64::from(report.next_due_ms));
        }
        let first_us = u64::from(FIRST_MS) * 1_000;
        let returned_us = first_us + u64::from(CALL_MS) * 1_000;
        assert_eq!(
            *ends.lock().unwrap(),
            [first_us, returned_us, returned_us, returned_us],
            "seed {seed:#x}"
        );
    });
}

/// Gets asked at once whose ends come one after another, or together, end in time for a program that
/// makes one read after another, by whichever door it reads: each read waits for the next end and no
/// longer, though the callback of one end lasted past the next's limit. The CONTROL is the first
/// get, ended at its own limit.
#[cfg(all(feature = "query", not(feature = "threads")))]
#[test]
fn gets_asked_at_once_end_in_time_under_every_read_of_one_thread() {
    use std::sync::Mutex;

    use super::get::{ask_running, remote_get, settle, Inside};

    const FIRST_MS: u32 = 300;
    const GETS: u32 = 4;
    const READS: usize = 256;
    #[derive(Clone, Copy, Debug)]
    enum Door {
        Read,
        SingleRead,
        Spin,
    }
    for door in [Door::Read, Door::SingleRead, Door::Spin] {
        for (apart_ms, call_ms) in [(0, 0), (0, 40), (8, 0), (8, 40), (60, 40_u32)] {
            each_seed(|seed| {
                let case = format!("{door:?}, {apart_ms} apart, {call_ms} a call, seed {seed:#x}");
                let sim = Sim::new(seed);
                let router = sim.stand_in(CatchAll::None);
                let engine = sim.open(sim.config());
                settle(&sim, &router, &engine, super::Command::Silence);
                sim.advance_ms(1);
                let asked_us = sim.clock().now_us();
                let ends = Arc::new(Mutex::new(Vec::new()));
                let mut legs = Vec::new();
                for get in 0..GETS {
                    let mut opts = remote_get();
                    opts.timeout_ms = FIRST_MS + get * apart_ms;
                    let (clock, ends) = (sim.clock(), ends.clone());
                    let inside: Inside = Arc::new(move || {
                        ends.lock().unwrap().push(clock.now_us() - asked_us);
                        clock.advance_ms(u64::from(call_ms));
                    });
                    let (issued, leg) =
                        ask_running(&engine, "demo/g/silent", &opts, None, Some(inside));
                    assert_eq!(issued, Ok(1));
                    legs.push(leg);
                }
                sim.spend_idle_waits();
                for _ in 0..READS {
                    match door {
                        Door::Read => assert!(engine.read_took(false).is_ok(), "{case}"),
                        Door::SingleRead => assert!(engine.read_took(true).is_ok(), "{case}"),
                        Door::Spin => assert!(engine.spin_once(), "{case}"),
                    }
                    if ends.lock().unwrap().len() == legs.len() {
                        break;
                    }
                }
                // Each end is due at its limit, or as the call of the one before it returns.
                let mut due = Vec::new();
                let mut returned_us = 0;
                for get in 0..GETS {
                    let limit_us = u64::from(FIRST_MS + get * apart_ms) * 1_000;
                    let at_us = limit_us.max(returned_us);
                    due.push(at_us);
                    returned_us = at_us + u64::from(call_ms) * 1_000;
                }
                assert_eq!(*ends.lock().unwrap(), due, "{case}");
            });
        }
    }
}

/// As above of a sample's callback: a get whose limit passed while it ran is due at once. The CONTROL
/// is the sample, handed out by that step, and the get, not due before it. Turned red by a look that
/// is left standing over the step's turns and reported by the clock they began by.
#[cfg(feature = "query")]
#[test]
fn a_step_reports_its_due_from_the_end_of_a_samples_callback() {
    const LIMIT_MS: u32 = 50;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let declares_before = router.seen(|s| s.declares);
        let calls = Arc::new(AtomicUsize::new(0));
        let (called, clock) = (calls.clone(), sim.clock());
        engine
            .declare_entity_on_wire(
                "demo/a",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        called.fetch_add(1, Ordering::SeqCst);
                        clock.advance_ms(2 * u64::from(LIMIT_MS));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.steps_until(&engine, 0, "the stand-in to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        super::get::settle(&sim, &router, &engine, super::Command::Silence);
        sim.advance_ms(1);
        let mut opts = super::get::remote_get();
        opts.timeout_ms = LIMIT_MS;
        let (issued, _leg) = super::get::ask(&engine, "demo/g/silent", &opts, None);
        assert_eq!(issued, Ok(1));
        sim.rest(&engine);
        let before = engine.step_reported(0).expect("steps").next_due_ms;
        assert_eq!(before, LIMIT_MS, "CONTROL: the get is due at its limit");
        router.push("demo/a", b"hello");
        sim.turn();
        let after = engine.step_reported(0).expect("steps").next_due_ms;
        assert_eq!(calls.load(Ordering::SeqCst), 1, "CONTROL: handed out");
        assert_eq!(
            after, 0,
            "the get's limit passed in the call (seed {seed:#x})"
        );
    });
}

/// A read task armed for the program's thread reads as running until it is withdrawn, each time one
/// is armed, and no step is made beside it. Turned red by an arm that leaves the run's bit unset
/// (`Session::begin_run`), or a withdrawal that leaves it (`Session::run_ended`).
#[cfg(feature = "threads")]
#[test]
fn a_task_armed_reads_as_running_until_it_is_withdrawn_and_again_once_armed() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    for _ in 0..2 {
        assert!(!SessionDrive::read_task_is_running(&*engine));
        engine.arm_program_reader().expect("the task is armed");
        assert!(
            SessionDrive::read_task_is_running(&*engine),
            "an armed task serves the session"
        );
        assert_eq!(
            SessionDrive::step_once(&*engine, 0),
            Err(StepRefused::ReadTaskRuns)
        );
        engine
            .cancel_program_reader()
            .expect("the task is withdrawn");
    }
    assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
}

/// A step is refused while the read task runs, and steps again once it is stopped; a step of a
/// closed session is refused as closed. The CONTROL is the step before the task starts.
#[cfg(feature = "threads")]
#[test]
fn a_step_is_refused_while_the_read_task_runs() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    assert_eq!(
        SessionDrive::step_once(&*engine, 0),
        Ok(()),
        "CONTROL: a session without its read task steps"
    );
    SessionDrive::start_read_task(&*engine).expect("a read task");
    assert_eq!(
        SessionDrive::step_once(&*engine, 0),
        Err(StepRefused::ReadTaskRuns)
    );
    SessionDrive::stop_read_task(&*engine).expect("the task stops");
    assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
    SessionDrive::close(&*engine);
    assert_eq!(
        SessionDrive::step_once(&*engine, 0),
        Err(StepRefused::Closed)
    );
}

/// The read task runs from the first of its starts to the first of its stops, each made again
/// changing nothing, a stop with no task left to wait for among them; a session closed as its task
/// runs has none, whatever is started after. The CONTROL is the session opened, which runs none.
/// Turned red by a stop that waits for a task that went, a stop that ends no run
/// (`Session::end_run`), or a flag that does not read the close
/// (`Session::read_task_is_running`).
#[cfg(feature = "threads")]
#[test]
fn the_read_task_runs_from_its_first_start_to_its_first_stop_and_never_past_the_close() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let runs = || SessionDrive::read_task_is_running(&*engine);
    assert!(!runs(), "CONTROL: no task was started");
    SessionDrive::stop_read_task(&*engine).expect("a stop with no task to wait for");
    for _ in 0..2 {
        for _ in 0..2 {
            SessionDrive::start_read_task(&*engine).expect("a read task");
            assert!(runs(), "started");
        }
        for _ in 0..2 {
            SessionDrive::stop_read_task(&*engine).expect("the task stops");
            assert!(!runs(), "stopped");
        }
    }
    SessionDrive::start_read_task(&*engine).expect("a read task");
    SessionDrive::close(&*engine);
    assert!(!runs(), "the close takes the task with it");
    let _ = SessionDrive::start_read_task(&*engine);
    assert!(!runs(), "a closed session runs none");
}

/// A step of a closed session is refused as closed, in a build of one thread too.
#[test]
fn a_step_of_a_closed_session_is_refused_as_closed() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    SessionDrive::close(&*engine);
    assert_eq!(
        SessionDrive::step_once(&*engine, 0),
        Err(StepRefused::Closed)
    );
    assert_eq!(
        SessionDrive::step_once(&*engine, 50),
        Err(StepRefused::Closed)
    );
}

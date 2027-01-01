// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a thread that does not drive a session sends on its links over the program's transport: it
//! may not call the program, so the link holds the frame, as much as a batch takes of them, and the
//! drive thread's next step writes them, whether it read something of the link's or not.

#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
use std::cell::Cell;

#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
use wz_capi_port::{EntityRow, GetOf, GetOrder, ReplyCallback};
use wz_session_core::qos::CongestionControl;

use super::*;
use crate::tests::program_thread::elsewhere;

/// Where a peer's links are of streams and of datagrams.
const STREAM_AT: &str = AT;
#[cfg(feature = "udp-listen")]
const DATAGRAMS_AT: &str = "udp/192.0.2.9:7447";

/// Where the sessions meet, each way of this build.
const EACH: &[&str] = &[
    STREAM_AT,
    #[cfg(feature = "udp-listen")]
    DATAGRAMS_AT,
];

/// The bytes of a batch of the sessions' ([`client_config`]).
const BATCH: usize = 1_024;

const BOTH: [CongestionControl; 2] = [CongestionControl::Block, CongestionControl::Drop];

/// The session reported on at `at`, `peers` peers beside it, and what each of the sessions hears,
/// that one first.
fn world(at: &'static str, peers: usize) -> (World, Vec<Arc<Mutex<Vec<u8>>>>) {
    world_of(at, peers, client_config().limits)
}

/// [`world`] of sessions of `limits`.
fn world_of(
    at: &'static str,
    peers: usize,
    limits: wz_session_core::limits::SessionLimits,
) -> (World, Vec<Arc<Mutex<Vec<u8>>>>) {
    let mut world = World::listening(
        at,
        peers,
        limits,
        SessionPolicy::defaults(),
        true,
        None,
        READ_MS,
    );
    world.peer_limits = limits;
    // In a run of the model checker the faces go to the run's own owners, and to the process's
    // in any other test.
    #[cfg(all(wz_owners, feature = "threads", feature = "model"))]
    super::super::sim::owned_in_the_search(&world.subject.engine);
    for _ in 0..peers {
        world.joins(None);
    }
    let engines = core::iter::once(&world.subject).chain(&world.peers);
    let heard = engines.map(|session| hears(&session.engine)).collect();
    world.settles("the declarations to cross", |_| true);
    (world, heard)
}

/// Put `payload` under `congestion` from a thread that does not drive the session reported on:
/// whether a link took it.
fn puts(world: &World, congestion: CongestionControl, payload: &[u8]) -> bool {
    let options = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(congestion);
    let engine = &world.subject.engine;
    elsewhere(|| engine.publish_on_wire_all(KEY, &WireKey::literal(), payload, &options)).is_ok()
}

/// The program says the link of the session reported on to its one peer is gone.
#[cfg(feature = "model")]
fn link_goes(world: &World) {
    let mut far = world.net.far.lock().unwrap();
    let at = far.keys().find(|(of, _)| *of == SUBJECT).copied();
    let at = at.expect("the peer's link");
    let end = far.remove(&at).expect("its far end");
    far.remove(&end);
    drop(far);
    let _ = (world.net.transport(SUBJECT)).event(at.1, ProgramEvent::Closed);
}

fn lost(world: &World) -> usize {
    let counts = world.subject.engine.session_link_counts();
    usize::try_from(counts.messages_lost_this_life).expect("a count of these puts")
}

/// A put another thread makes leaves in the session's next step though the peer sent something
/// before every step, over a stream and over datagrams. CONTROL: nothing is written before that
/// step, and the step hands out what the peer sent. Turned red by a step that writes what its link
/// owes only where it read nothing (`Session::write_left` called from no such step).
#[test]
fn a_put_held_for_the_drive_thread_leaves_in_a_step_that_reads() {
    for at in EACH {
        for congestion in BOTH {
            let (world, heard) = world(at, 1);
            for round in 0..12_u8 {
                let case = format!("{at}, {congestion:?}, put {round}");
                world.peers[0].put(&[round]);
                let _ = world.peers[0].step();
                assert!(puts(&world, congestion, &[round]), "{case}");
                let _ = world.peers[0].step();
                assert_eq!(heard[1].lock().unwrap().len(), usize::from(round), "{case}");
                let _ = world.subject.step();
                assert_eq!(heard[0].lock().unwrap().last(), Some(&round), "{case}");
                let _ = world.peers[0].step();
                assert_eq!(heard[1].lock().unwrap().last(), Some(&round), "{case}");
            }
            assert_eq!(lost(&world), 0, "{at}, {congestion:?}");
        }
    }
}

/// Puts another thread makes between two steps are held one behind another while the link's ring has
/// room for them, a batch of it, and leave whole and in their order in the next step; those past it
/// are refused and counted, and none of them is heard. CONTROL: the ring does fill. Turned red by a
/// message that leaves its batch as it is written (`TxRoute::leaves_to_step`).
#[test]
fn puts_held_for_the_drive_thread_fill_a_batch_and_leave_in_their_order() {
    for (at, congestion) in EACH.iter().flat_map(|at| BOTH.map(|of| (at, of))) {
        let (world, heard) = world(at, 1);
        for round in 0..3 {
            let case = format!("{at}, {congestion:?}, round {round}");
            heard[1].lock().unwrap().clear();
            let before = lost(&world);
            let took: Vec<bool> = (0..100_u8)
                .map(|nth| puts(&world, congestion, &[nth; 100]))
                .collect();
            let held = took.iter().take_while(|took| **took).count();
            assert!(held >= BATCH / 128, "{case}: {held} held of a batch");
            assert!(held < took.len(), "CONTROL: {case}: the ring fills");
            assert!(!took[held..].contains(&true), "{case}: {took:?}");
            world.settles("what the link held", |_| true);
            let whole: Vec<u8> = (0..100).take(held).collect();
            assert_eq!(*heard[1].lock().unwrap(), whole, "{case}");
            let refused = if congestion == CongestionControl::Drop {
                took.len() - held
            } else {
                0
            };
            assert_eq!(lost(&world) - before, refused, "{case}");
        }
    }
}

/// Puts held for the drive thread whose link the program says is gone before its step are said in the
/// log to have never left, each, by the step that finds it, over a session that stands. CONTROL: the peer
/// hears none of them. Turned red by a batch dropped uncounted as the step's write of it fails
/// (`LinkTx::count_lost_batch`).
#[cfg(feature = "model")]
#[test]
fn puts_held_for_the_drive_thread_are_said_with_their_link() {
    use super::super::warnings;

    warnings::keep();
    for (at, congestion) in EACH.iter().flat_map(|at| BOTH.map(|of| (at, of))) {
        let (world, heard) = world(at, 1);
        let case = format!("{at}, {congestion:?}");
        for nth in 0..3_u8 {
            assert!(puts(&world, congestion, &[nth; 100]), "{case}: put {nth}");
        }
        link_goes(&world);
        for _ in 0..3 {
            let _ = world.subject.step();
        }
        assert_eq!(world.subject.engine.faces_up(), 0, "CONTROL: {case}");
        assert_eq!(warnings::never_left(100, true), 3, "{case}");
        let _ = world.peers[0].step();
        assert!(heard[1].lock().unwrap().is_empty(), "CONTROL: {case}");
    }
}

/// Puts held for the drive thread whose link's end its step finds as the session closes beside it, the
/// link's send place in the hands of a third thread, are said in the log to have never left: what is
/// staged for a link is reached under that place alone. CONTROL: the step looks at the end with the place
/// held and the session closing. Turned red by a look that lets go of the link with the place held
/// (`Session::look_input`).
#[cfg(all(
    debug_assertions,
    feature = "model",
    wz_close_hands_on,
    wz_face_places,
    wz_place_waits,
    // What `Session::holding_the_send_place_of` is built in.
    any(
        all(feature = "query", feature = "queryable"),
        all(wz_joins_apart, feature = "connectivity"),
        all(feature = "told-link-facts", feature = "session-extqos")
    )
))]
#[test]
fn puts_of_a_link_lost_under_a_held_place_as_its_session_closes_are_said() {
    use super::super::warnings;
    use wz_host_sync::Parker;

    for congestion in BOTH {
        wz_host_sync::model::simulate(move || {
            #[cfg(wz_owners)]
            super::super::sim::search_owners();
            wz_host_sync::model::in_one_order();
            let (world, _) = world(STREAM_AT, 1);
            for nth in 0..3_u8 {
                assert!(puts(&world, congestion, &[nth; 100]), "put {nth}");
            }
            let engine: &Engine = &world.subject.engine;
            let at = (0..4).find(|&at| engine.holding_the_send_place_of(at, || ()).is_some());
            let at = at.expect("the peer's link");
            link_goes(&world);
            let [looks, looked, closes] = [(); 3].map(|()| Arc::<Parker>::default());
            let met = Arc::new(Mutex::new(None));
            (engine.takes.before_ended_look).set(Box::new({
                let (looks, closes, met) =
                    (Arc::clone(&looks), Arc::clone(&closes), Arc::clone(&met));
                move || {
                    looks.unpark();
                    closes.park();
                    *met.lock().unwrap() = Some(());
                }
            }));
            warnings::keep();
            let said = wz_host_sync::model::scope(|threads| {
                let holds = threads.spawn(|| {
                    warnings::keep();
                    looks.park();
                    let held = engine.holding_the_send_place_of(at, || {
                        let closing = threads.spawn(|| {
                            warnings::keep();
                            wz_capi_port::SessionDrive::close(engine);
                            warnings::never_left(100, false)
                        });
                        while !engine.is_closing() {
                            Parker::new().park_timeout_ns(1);
                        }
                        closes.unpark();
                        looked.park();
                        closing
                    });
                    (
                        held.expect("the link's place"),
                        warnings::never_left(100, false),
                    )
                });
                let _ = world.subject.step();
                looked.unpark();
                let (closing, said) = holds.join();
                said + closing.join()
            });
            assert!(met.lock().unwrap().is_some(), "CONTROL: {congestion:?}");
            assert_eq!(said + warnings::never_left(100, false), 3, "{congestion:?}");
        });
    }
}

/// A put a millisecond from another thread, a thousand of them, with a step every five milliseconds
/// and something from the peer in each: every one is taken and heard, in order. Turned red as either
/// of the tests above is.
#[test]
fn a_thousand_puts_a_millisecond_apart_all_leave() {
    for (at, congestion) in EACH.iter().flat_map(|at| BOTH.map(|of| (at, of))) {
        let (world, heard) = world(at, 1);
        for nth in 0..1_000_u32 {
            world.clock.advance_ms(1);
            let mark = (nth % 251) as u8;
            assert!(
                puts(&world, congestion, &[mark; 40]),
                "{congestion:?} {nth}"
            );
            if nth % 5 == 4 {
                world.peers[0].put(&[mark]);
                let _ = world.peers[0].step();
                let _ = world.subject.step();
                let _ = world.peers[0].step();
            }
        }
        world.settles("the last of them", |_| true);
        let whole: Vec<u8> = (0..1_000_u32).map(|nth| (nth % 251) as u8).collect();
        assert_eq!(*heard[1].lock().unwrap(), whole, "{congestion:?}");
        assert_eq!(heard[0].lock().unwrap().len(), 200, "CONTROL: the peer's");
        assert_eq!(lost(&world), 0, "{congestion:?}");
    }
}

/// Beside another peer, each link holds the puts of another thread and both leave in the one step.
/// Turned red by a step that sends for the first link it reads alone.
#[test]
fn puts_held_for_the_drive_thread_leave_on_every_link() {
    for congestion in BOTH {
        let (world, heard) = world(STREAM_AT, 2);
        for round in 0..12_u8 {
            for peer in &world.peers {
                peer.put(&[round]);
                let _ = peer.step();
            }
            for nth in 0..3 {
                let case = format!("{congestion:?}, put {round}.{nth}");
                assert!(puts(&world, congestion, &[round; 100]), "{case}");
            }
            let _ = world.subject.step();
            for (peer, heard) in world.peers.iter().zip(&heard[1..]) {
                let _ = peer.step();
                let heard = heard.lock().unwrap();
                assert_eq!(heard.len(), 3 * usize::from(round + 1), "{congestion:?}");
                assert_eq!(heard.last(), Some(&round), "{congestion:?}");
            }
        }
        assert_eq!(lost(&world), 0, "{congestion:?}");
    }
}

/// A message another thread sends, named `what`, and how many of its kind the peer heard.
#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
struct Kind {
    what: &'static str,
    send: Box<dyn Fn(&Engine)>,
    heard: Box<dyn Fn() -> usize>,
}

/// A delete, a get and a declaration of a token made and let go of in turn, each as the peer hears
/// it, with `values` what the peer's subscriber on [`KEY`] was handed.
#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
fn kinds(world: &World, values: &Arc<Mutex<Vec<u8>>>) -> [Kind; 3] {
    let peer = &world.peers[0].engine;
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    super::super::queryable::declare(peer, "demo/asked", move |_, _, _| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let tokens = watches(peer);
    world.settles("the peer's declarations to cross", |_| true);
    let (values, row) = (Arc::clone(values), Cell::new(None::<EntityRow>));
    [
        Kind {
            what: "a delete",
            send: Box::new(|engine| {
                let options = PublishOptions::del().with_locality(Locality::Remote);
                engine
                    .publish_on_wire_all(KEY, &WireKey::literal(), &[], &options)
                    .expect("a delete the link holds");
            }),
            heard: Box::new(move || values.lock().unwrap().len()),
        },
        Kind {
            what: "a get",
            send: Box::new(|engine| {
                let options = super::super::get::remote_get();
                let issued = engine.issue_get(
                    &GetOrder::plain(
                        "demo/asked",
                        &WireKey::literal(),
                        GetOf::Query(options.ask()),
                    ),
                    None,
                    ReplyCallback::shared(|_| {}),
                );
                assert_eq!(issued, Ok(1), "a get the link holds");
            }),
            heard: Box::new(move || asked.load(Ordering::SeqCst)),
        },
        Kind {
            what: "a token",
            send: Box::new(move |engine| {
                row.set(match row.take() {
                    Some(told) => {
                        engine.undeclare_entity(told);
                        None
                    }
                    None => Some(lives(engine)),
                });
            }),
            heard: Box::new(move || tokens.lock().unwrap().len()),
        },
    ]
}

/// A delete, a get and a declaration another thread makes leave in the session's next step as a put
/// does, one of a kind between two steps or one of each, whether or not the peer sent something
/// before that step. CONTROL: none is heard before it. Turned red by a kind that is written on its
/// own thread past the batch the step sends (`TxRoute::leaves_to_step`).
#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
#[test]
fn whatever_another_thread_sends_leaves_in_the_next_step() {
    for speaks in [false, true] {
        let (world, heard) = world(STREAM_AT, 1);
        let kinds = kinds(&world, &heard[1]);
        let alone = kinds.iter().map(core::slice::from_ref);
        for sent in alone.chain([&kinds[..]]) {
            for round in 0..12_u8 {
                if speaks {
                    world.peers[0].put(&[round]);
                }
                let _ = world.peers[0].step();
                let before: Vec<usize> = sent.iter().map(|kind| (kind.heard)()).collect();
                for kind in sent {
                    elsewhere(|| (kind.send)(&world.subject.engine));
                }
                let _ = world.peers[0].step();
                for step in [0, 1] {
                    for (kind, before) in sent.iter().zip(&before) {
                        let case = format!(
                            "{} of {}, round {round}, the peer speaks: {speaks}, after {step} steps",
                            kind.what,
                            sent.len()
                        );
                        assert_eq!((kind.heard)(), before + step, "{case}");
                    }
                    let _ = world.subject.step();
                    let _ = world.peers[0].step();
                }
            }
        }
        assert_eq!(lost(&world), 0, "the peer speaks: {speaks}");
    }
}

/// A reply another thread makes, and the end of its query, leave in the session's next step whether
/// or not the peer sent something before it. CONTROL: the reply is not heard before that step.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_reply_another_thread_makes_leaves_in_the_next_step() {
    for speaks in [false, true] {
        let (world, row, replies) = asked(false);
        if speaks {
            world.peers[0].put(b"value");
        }
        let _ = world.peers[0].step();
        elsewhere(|| {
            assert_eq!(answers(&world.subject.engine, row, b"reply"), Ok(()));
            world.subject.engine.release_query(row);
        });
        let _ = world.peers[0].step();
        assert!(replies.lock().unwrap().is_empty(), "CONTROL: {speaks}");
        let _ = world.subject.step();
        let _ = world.peers[0].step();
        assert_eq!(*replies.lock().unwrap(), b"r", "the peer speaks: {speaks}");
        assert_eq!(Arc::strong_count(&replies), 1, "its get ended: {speaks}");
    }
}

/// What another thread put before the program closes the session is sent ahead of its Close, whether
/// or not the peer sent something the session never read. CONTROL: the peer hears none of it before.
#[test]
fn a_close_sends_what_another_thread_put_first() {
    for (at, congestion) in EACH.iter().flat_map(|at| BOTH.map(|of| (at, of))) {
        for speaks in [false, true] {
            let case = format!("{at}, {congestion:?}, the peer speaks: {speaks}");
            let (world, heard) = world(at, 1);
            if speaks {
                world.peers[0].put(b"value");
            }
            let _ = world.peers[0].step();
            for nth in 0..3 {
                assert!(puts(&world, congestion, &[nth]), "{case}: put {nth}");
            }
            let _ = world.peers[0].step();
            assert!(heard[1].lock().unwrap().is_empty(), "CONTROL: {case}");
            wz_capi_port::SessionDrive::close(&*world.subject.engine);
            for _ in 0..4 {
                let _ = world.peers[0].engine.step_reported(0);
            }
            assert_eq!(*heard[1].lock().unwrap(), [0, 1, 2], "{case}");
        }
    }
}

/// How many tokens another thread declares before a close: more than the batches of a link hold.
#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
const MANY: usize = 100;

/// [`world`] over a transport that takes all a test sends before a peer reads: the queue of a build
/// that states none holds a batch.
#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
fn world_that_takes(at: &'static str, peers: usize) -> World {
    let mut limits = client_config().limits;
    limits
        .select_app_link_queue_bytes(wz_session_core::limit_binding::Quota::at_most(64 * 1024))
        .expect("a queue of the test's own");
    world_of(at, peers, limits).0
}

/// The key of the message numbered `nth`, under [`EVERY`].
#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
fn key_of(nth: usize) -> String {
    format!("{KEY}/{}/{nth:04}", "k".repeat(60))
}

/// What the peers ask and watch of the session.
#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
const EVERY: &str = "demo/held/**";

/// End the calls of another thread by the session's close where `closes`, or by its steps, and have
/// the peers read what was sent.
#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
fn ends(world: &World, closes: bool) {
    if closes {
        wz_capi_port::SessionDrive::close(&*world.subject.engine);
        for _ in 0..MANY {
            for peer in &world.peers {
                let _ = peer.engine.step_reported(0);
            }
        }
    } else {
        world.settles("what the links were owed", |_| true);
    }
}

/// Each token another thread declared before the close, more than a batch of its links holds, is heard
/// by every peer, with no step between: the declaration was answered, and a session refuses none. A
/// stack that takes one write more has the close wait for nothing. CONTROL: a session stepped in place
/// of its close tells the same ones, and none is heard before. Turned red by a close that leaves a link
/// what it was owed of the declarations (`Session::write_rows_left`).
#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
#[test]
fn a_close_tells_each_link_every_token_another_thread_declared() {
    use wz_capi_port::{ListenerAsk, LivelinessSink};
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};

    for (at, closes) in EACH.iter().flat_map(|at| [false, true].map(|of| (at, of))) {
        for full in [false, true] {
            let case = format!("{at}, closes: {closes}, full: {full}");
            let world = world_that_takes(at, 2);
            let came: Vec<Arc<AtomicUsize>> = (0..2).map(|_| Arc::default()).collect();
            for (peer, came) in world.peers.iter().zip(&came) {
                let came = Arc::clone(came);
                let hears = move |sample: LivelinessSample<'_>| {
                    let put = sample.kind == LivelinessSampleKind::Put;
                    came.fetch_add(usize::from(put), Ordering::SeqCst);
                };
                let ask = ListenerAsk::liveliness_subscriber(false, LivelinessSink::shared(hears));
                peer.engine
                    .declare_entity_on_wire(EVERY, WireKey::literal(), None, ask)
                    .expect("the engine has liveliness");
            }
            world.settles("the peers' Interests to cross", |_| true);
            elsewhere(|| {
                for nth in 0..MANY {
                    let (key, ask) = (key_of(nth), ListenerAsk::token(()));
                    let engine = &world.subject.engine;
                    engine
                        .declare_entity_on_wire(&key, WireKey::literal(), None, ask)
                        .expect("a session refuses no token");
                }
            });
            let count = || [0, 1].map(|at: usize| came[at].load(Ordering::SeqCst));
            assert_eq!(count(), [0; 2], "CONTROL: {case}");
            if full {
                world.net.take_only(SUBJECT, 1);
                wz_capi_port::SessionDrive::close(&*world.subject.engine);
                let takes = &world.subject.engine.takes;
                assert_eq!(takes.drain_waits.load(Ordering::Relaxed), 0, "{case}");
                continue;
            }
            ends(&world, closes);
            assert_eq!(count(), [MANY; 2], "{case}");
        }
    }
}

/// Each reply another thread's call was told taken before the close, and the end of the answer, reach
/// the peer with no step between, whatever of them the link's batch holds: the peer hands its get the
/// replies as the answer ends. CONTROL: a session stepped in place of its close sends the same ones,
/// some are refused, and none is heard before. Turned red by a close that leaves its links the answers
/// they are owed (`Session::write_rows_left`).
#[cfg(all(feature = "liveliness", feature = "query", feature = "queryable"))]
#[test]
fn a_close_sends_each_link_every_reply_it_took_and_the_end_of_its_answer() {
    use wz_capi_port::QueryRow;
    use wz_session_core::query_sink::{AnswerParts, ReplyFrom};
    use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

    /// More than a link holds and the session keeps for it.
    const REPLIES: usize = 400;

    for (at, closes) in EACH.iter().flat_map(|at| [false, true].map(|of| (at, of))) {
        let case = format!("{at}, closes: {closes}");
        let world = world_that_takes(at, 1);
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = Arc::clone(&kept);
        super::super::queryable::declare(&world.subject.engine, EVERY, move |engine, _, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        world.settles("the queryable to cross", |_| true);
        let replies = Arc::new(AtomicUsize::new(0));
        let handed = Arc::clone(&replies);
        let options = super::super::get::remote_get();
        let issued = world.peers[0].engine.issue_get(
            &GetOrder::plain(EVERY, &WireKey::literal(), GetOf::Query(options.ask())),
            None,
            // The refused one ends the answer with an error of its own.
            ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                handed.fetch_add(usize::from(reply.kind == ReplyKind::Put), Ordering::SeqCst);
            }),
        );
        assert_eq!(issued, Ok(1), "{case}");
        world.settles("the query to be kept", |_| kept.lock().unwrap().is_some());
        let row = kept.lock().unwrap().take().expect("the kept query");
        let took = elsewhere(|| {
            let engine = &world.subject.engine;
            let answers = |nth: &usize| {
                let key = key_of(*nth);
                let answer = AnswerParts::keyed(&key, b"reply");
                let from = ReplyFrom::default();
                engine
                    .reply_query(row, &key, &(&answer).into(), from)
                    .is_ok()
            };
            let took = (0..REPLIES).take_while(answers).count();
            engine.release_query(row);
            took
        });
        assert!((1..REPLIES).contains(&took), "CONTROL: {case}: {took}");
        let _ = world.peers[0].step();
        assert_eq!(replies.load(Ordering::SeqCst), 0, "CONTROL: {case}");
        ends(&world, closes);
        assert_eq!(replies.load(Ordering::SeqCst), took, "{case}: were taken");
        assert_eq!(Arc::strong_count(&replies), 1, "{case}: its get ended");
    }
}

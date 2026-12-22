// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one session's work costs it, counted: its holds of the session, its readings of its
//! clock, its moves of its links and the samples it hands out, each over a session dialled to the
//! router stand-in.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list: the stand-in
//! runs only when the session waits or the test turns the world, and the clock moves only when the
//! test moves it, so what a count finds is the script's and not the host's scheduling, which a
//! count of work read on the host's threads and clock depends on
//! (`docs/deterministic-tests/counting-tests.md`).

use std::sync::atomic::Ordering;

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, Sim};
use super::CatchAll;

/// A read step on a session with nothing due reads the session's clock once, before its tasks ran,
/// and wakes their timers, moves every face, sweeps the gets and looks for a due job by that one
/// reading, none for its tasks apart from it. The read steps its one link itself and keeps that
/// link's deadlines (its keep-alive, its lease) with the session's: its wait has that deadline to
/// work out, and reads the clock once for it, a reading the step after the wait cannot use, as time
/// passes while the read waits. The session's lock is taken twice: for the wait and for the step. The counts are otherwise the same in every build,
/// one with groups among them, the session having joined none: the sweep of the gets, each face
/// and the look for a due job share the step's reading and its take. Where a read steps a face with
/// no look (a build that takes faces), the wait and the step each read the clock with nothing of the
/// session held (`SessionDue::now_us`), and the read keeps the wait's buffer for the next read and
/// takes the session once. The one-lock form (`wz_one_lock`) takes the
/// session as the face-lock form does: its links' due words and its own due are the target's
/// atomic word, which its wait reads with nothing held. Turned red by a step that
/// reads the clock again for its link, a wait that reads it with nothing to bound, an open that
/// wakes the reader for a scouting group the session does not answer on
/// (`Session::begin_answering`), whose wake the read serves the session's entry for, or a
/// read that takes the session for the groups of a session that joined none (a pass over them
/// beside the walk of `Session::pump`, whose groups' rows move their groups in their own
/// turns). Run under each seed of `SEEDS`: the stand-in, frozen once the declarations
/// came, sends nothing, so the read's wait is bounded by the link's deadlines alone and no input
/// cuts it short.
#[test]
fn a_read_step_reads_the_clock_once_and_takes_the_session_for_its_wait_and_its_step() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.reads_until(&engine, "the declarations to be told", || {
            engine.declarations_synced()
        });
        router.freeze();
        let (reads, takes) = (
            engine.clock_reads(),
            engine.takes.core.load(Ordering::SeqCst),
        );
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(
            engine.clock_reads() - reads,
            2,
            "one reading for the step, and one for a wait bounded by the link's own deadlines"
        );
        // A read whose pass stepped its face with no look keeps the buffer of waits for the next
        // read where the session has one reader, and takes the session for nothing else.
        let step_takes = usize::from(!cfg!(any(feature = "listen", feature = "group")));
        assert_eq!(
            engine.takes.core.load(Ordering::SeqCst) - takes,
            1 + step_takes,
            "one take for the wait, and one for the step's look where it makes one"
        );
    });
}

/// A subscriber's undeclaration holds the session once: the one hold looks for its row in the
/// liveliness subscribers' table, which the port's one id space numbers it in too, and then in the
/// subscribers'. The CONTROL is its declaration, which holds the session once as well. Turned red
/// by an undeclaration that looks for a liveliness subscriber under a hold of its own (a build
/// with `liveliness`). Run under each seed of `SEEDS`.
#[test]
fn a_subscriber_is_undeclared_in_one_hold_of_the_session() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let takes = || engine.takes.core.load(Ordering::SeqCst);
        let before = takes();
        let id = engine
            .declare_entity_on_wire(
                "demo/a",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("the session declares the subscriber")
            .id;
        let declared = takes();
        assert_eq!(
            declared - before,
            1,
            "CONTROL: one hold for the declaration"
        );
        engine.undeclare_entity(id);
        assert_eq!(takes() - declared, 1, "one hold for the undeclaration");
    });
}

/// A subscriber on `demo/**` of `engine` that keeps the payload of each sample it is handed.
#[cfg(feature = "push")]
fn kept(engine: &super::sim::SimEngine) -> std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>> {
    let got = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let into = got.clone();
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    got
}

/// A session whose links are all up and settled moves them on no more while nothing that moves
/// them comes: the reads that hand samples look at no face's value. Once the link's session ends,
/// a step moves them and finds the link lost, which ends a session that redials none. Turned red
/// by a read that looks at the link's life with nothing come and nothing due, or a settled session
/// that misses its link's end. Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn settled_links_are_moved_only_once_a_link_ends() {
    use super::Command;
    const SAMPLES: u8 = 4;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let declares_before = router.seen(|s| s.declares);
        let got = kept(&engine);
        sim.reads_until(&engine, "the stand-in to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        // A read more moves what the declaration changed, and leaves the links settled.
        let _ = SessionDrive::read(&*engine, false);
        let polls = engine.link_polls();
        router.send(Command::PushBatch("demo/settled", SAMPLES));
        sim.reads_until(&engine, "the samples", || {
            got.lock().unwrap().len() == usize::from(SAMPLES)
        });
        assert_eq!(
            engine.link_polls() - polls,
            0,
            "no move of settled links for the samples"
        );
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link's end to end the session", || {
            SessionDrive::is_closed(&*engine)
        });
        assert!(
            engine.link_polls() > polls,
            "CONTROL: the link's end moves the links"
        );
    });
}

/// The read that hands what the session's link took from its stack in one receive, eight samples
/// of one datagram, hands every one of them and moves the session's links once at most, after
/// the last (none while they are settled, `settled_links_are_moved_only_once_a_link_ends`), in a
/// build of one thread as in one of threads. The session's delivery lane is lowered below the
/// datagram's samples; the read hands each record out as it reads it, so the lane's bound does
/// not end the read while the link keeps the rest. Datagrams the stack still queues are not the
/// link's input and each is a receive of its own. Turned red by a read that moves the links each
/// time it hands a record, or one that ends while the link keeps the rest. Run under each seed of
/// `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn the_read_that_hands_what_one_receive_took_moves_the_links_once() {
    use super::entity_tables::lowered;
    use super::Command;
    use wz_session_core::limit_binding::Quota;
    const SAMPLES: u8 = 8;
    const RECORDS: usize = 4;
    // The premise: the datagram holds more samples than a step of either build reads.
    const _: () = assert!(SAMPLES as usize > RECORDS);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().under(lowered(|l| {
            l.select_delivery_lane_events(Quota::at_most(RECORDS))
        })));
        let declares_before = router.seen(|s| s.declares);
        let got = kept(&engine);
        sim.reads_until(&engine, "the stand-in to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        // What the stand-in sent ahead of the datagram is read first, so the datagram lies alone in
        // the session's socket.
        router.push("demo/first", b"first");
        sim.reads_until(&engine, "the push ahead of the datagram", || {
            got.lock().unwrap().len() == 1
        });
        got.lock().unwrap().clear();
        router.send(Command::PushBatch("demo/batch", SAMPLES));
        // A turn of the world with no step of the session: the datagram lies in its socket before
        // the read.
        sim.turn();
        let samples = engine.samples_handed();
        let polls = engine.link_polls();
        let _ = SessionDrive::read(&*engine, false);
        let sent: Vec<Vec<u8>> = (0..SAMPLES).map(|index| vec![index]).collect();
        assert_eq!(
            *got.lock().unwrap(),
            sent,
            "every sample, in order, by the one read"
        );
        assert_eq!(
            engine.samples_handed() - samples,
            usize::from(SAMPLES),
            "each sample of the datagram handed once"
        );
        assert!(
            engine.link_polls() - polls <= 1,
            "one move of the links at most for what the receive took"
        );
    });
}

/// The samples a read takes from a link that leaves its datagram where it lies are handed to the
/// subscriber's callback where they lie, each once, with the session free: their payloads are
/// read in the datagram, which is held back only until the last callback returns. A read that
/// finds nothing hands nothing out. One thread delivers, so the list of the threads delivering
/// beside it is never taken. The CONTROL is the count of the samples handed to the subscriber.
/// Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn a_received_sample_is_handed_where_it_lies_and_an_empty_read_hands_nothing() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Arc, Mutex};

    use crate::EngineHold;

    const SAMPLES: usize = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let received = Arc::new(AtomicUsize::new(0));
        let count = received.clone();
        let free: Arc<Mutex<Vec<bool>>> = Arc::default();
        let session = EngineHold::downgrade(&engine);
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let count = count.clone();
                    let free = free.clone();
                    SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                        if let Some(engine) = session.upgrade() {
                            free.lock().unwrap().push(engine.session_is_free());
                        }
                        count.fetch_add(1, Ordering::SeqCst);
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the stand-in to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        sim.reads_until(&engine, "the declarations to be told", || {
            engine.declarations_synced()
        });
        let (handed, lent, list) = (
            engine.samples_handed(),
            engine.samples_lent(),
            engine.delivery_list_takes(),
        );
        for _ in 0..4 {
            let _ = SessionDrive::read(&*engine, false);
        }
        assert_eq!(
            (engine.samples_handed(), engine.samples_lent()),
            (handed, lent),
            "a read with nothing to read handed something out"
        );
        for _ in 0..SAMPLES {
            router.push("demo/a", b"x");
        }
        sim.reads_until(&engine, "the pushes", || {
            received.load(Ordering::SeqCst) == SAMPLES
        });
        assert_eq!(
            engine.samples_handed() - handed,
            SAMPLES,
            "each sample handed once"
        );
        assert_eq!(
            engine.samples_lent() - lent,
            SAMPLES,
            "each sample handed where its datagram lies, none copied"
        );
        assert_eq!(
            *free.lock().unwrap(),
            [true; SAMPLES],
            "a callback found the session held"
        );
        assert_eq!(
            engine.delivery_list_takes(),
            list,
            "one thread delivered, and took the list of the others"
        );
    });
}

/// A session keeps its lease while the program steps it: over three of its own leases of the
/// world's clock with nothing published, the stand-in keeps it and still reaches its subscriber. A
/// session that sent no keep-alive would be expired by the stand-in after one lease. The stand-in
/// is quiet, so the session hears it by its keep-alives alone: a stand-in of the session's lease
/// paces them for it under either `link-lease` rule. Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn a_stepped_session_keeps_its_lease() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    use wz_capi_port::PeerLists;

    use super::ROUTER_ZID;
    use crate::CoopConfig;

    const LEASE_MS: u64 = 600;
    /// The clock's move after each read: a tenth of the lease.
    const READ_MS: u64 = LEASE_MS / 10;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in_leasing(LEASE_MS, CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            ..config
        }));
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
        for _ in 0..3 * LEASE_MS / READ_MS {
            SessionDrive::read(&*engine, false).expect("the session stays open");
            sim.advance_ms(READ_MS);
        }
        assert_eq!(engine.peer_identities(), vec![(vec![ROUTER_ZID; 4], 0)]);
        router.push("demo/a", b"still");
        sim.reads_until(&engine, "the push after three leases", || {
            received.load(Ordering::SeqCst) == 1
        });
    });
}

/// A Push the link lends is handed to the subscribers' plane alone, and what follows it (the
/// subscribers' tables reconciled, the drains, the Finals owed) is done under the one lookup of
/// its face its dispatch made: the fan over every plane is handed none of them. The CONTROL is
/// the subscriber's count of the samples it was handed. Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn a_received_push_is_handed_to_the_subscribers_alone_under_one_lookup() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    const SAMPLES: usize = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let received = Arc::new(AtomicUsize::new(0));
        let count = received.clone();
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                        count.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the stand-in to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        let (alone, lookups, fanned) = engine.push_dispatches();
        for _ in 0..SAMPLES {
            router.push("demo/a", b"x");
        }
        sim.reads_until(&engine, "the pushes", || {
            received.load(Ordering::SeqCst) == SAMPLES
        });
        let (alone_after, lookups_after, fanned_after) = engine.push_dispatches();
        assert_eq!(
            alone_after - alone,
            SAMPLES,
            "each Push to the subscribers' plane alone"
        );
        // A read that hands a link's Push with nothing of the session held looks the face up for
        // none of them but the first, which keeps what the others are read by.
        assert!(
            lookups_after - lookups <= SAMPLES,
            "more than one lookup of the face a Push, its drains included"
        );
        assert_eq!(
            fanned_after, fanned,
            "the fan over every plane was handed a Push"
        );
    });
}

/// A subscriber that undeclares itself from inside its callback is handed nothing more, though the
/// delivery kept its callback and the lane still holds samples for it: the removal from the table
/// ends what the delivery kept, as a look in the table for each sample would have found nothing.
/// Run under each seed of `SEEDS`: the eight Pushes reach the session's socket in one turn of
/// the world, before the read that hands the third.
#[test]
#[cfg(feature = "push")]
fn a_subscriber_undeclared_inside_its_callback_is_handed_nothing_more() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Arc, Mutex};

    use crate::EngineHold;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let received = Arc::new(AtomicUsize::new(0));
        let count = received.clone();
        let own: Arc<Mutex<Option<wz_capi_port::EntityRow>>> = Arc::new(Mutex::new(None));
        let own_id = own.clone();
        let session = EngineHold::downgrade(&engine);
        let declares_before = router.seen(|s| s.declares);
        let id = engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                        if count.fetch_add(1, Ordering::SeqCst) + 1 == 3 {
                            let id = own_id.lock().unwrap().take();
                            if let (Some(id), Some(engine)) = (id, session.upgrade()) {
                                engine.undeclare_entity(id);
                            }
                        }
                    }),
                ),
            )
            .expect("declared")
            .id;
        *own.lock().unwrap() = Some(id);
        sim.reads_until(&engine, "the stand-in to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        for _ in 0..8 {
            router.push("demo/a", b"x");
        }
        sim.turn();
        sim.reads_until(&engine, "the third push", || {
            received.load(Ordering::SeqCst) >= 3
        });
        // What is left of the pushes is read and passed over.
        for _ in 0..10 {
            let _ = SessionDrive::read(&*engine, false);
        }
        assert_eq!(
            received.load(Ordering::SeqCst),
            3,
            "nothing is handed to a subscriber after its undeclaration"
        );
    });
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declaration watch against the simulated world's router stand-in (`tests::sim`): what the router declares and retracts is
//! told to the watches of its kind, what it held before a watch came is told to that watch first,
//! and a watch undeclared or a session closed lets go of its sink. A build with neither
//! `remote-declaration-watch` nor `declarations-synced-event` refuses a watch by name rather than
//! taking it and never telling it anything.

use std::sync::Arc;

use wz_capi_port::{DeclWatchSink, EntityRow, Refusal, Retraction};
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use wz_session_core::decl_watch::DeclPhase;
use wz_session_core::decl_watch::{DeclPlane, DeclWatchEvent, DeclWatchKey};

use super::sim::{each_seed, Sim};
use super::CatchAll;

/// A Rust closure a watch's sink shares, so a test reads from its count whether the engine still
/// holds the sink.
type SharedCall = Arc<dyn Fn(DeclWatchEvent<'_>) + Send + Sync>;

#[cfg(not(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
)))]
#[test]
fn a_declaration_watch_is_refused_by_name_and_holds_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());
        let sink: SharedCall = Arc::new(|_: DeclWatchEvent<'_>| {});

        for plane in [
            DeclPlane::Subscribers,
            DeclPlane::Queryables,
            DeclPlane::Tokens,
        ] {
            assert_eq!(
                wz_capi_port::SessionApi::declare_decl_watch(
                    &*engine,
                    plane,
                    DeclWatchKey::default(),
                    DeclWatchSink::Shared(Arc::clone(&sink))
                ),
                Err(Refusal::NotBuilt),
                "{plane:?}"
            );
        }
        assert_eq!(
            Arc::strong_count(&sink),
            1,
            "the engine kept no sink of a watch it refused"
        );
        assert_eq!(
            engine.undeclare_entity(EntityRow::of_decl_watch(1)),
            Retraction::Unknown,
            "no watch is held to undeclare"
        );
    });
}

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
mod watched {

    use wz_capi_port::SessionDrive;
    // The checker's own where the searched tests run: it sees a thread wait for it.
    use wz_host_sync::Mutex;

    use super::super::sim::IpEngine;
    use super::super::{Command, ROUTER_ZID};
    use super::*;

    /// One event as a watch was told it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Seen {
        Declared(u64, String),
        Undeclared(u64),
        Synced,
        Lost(u64),
    }

    /// One event as a watch was told it, with the peer it named, its phase and the key it named.
    struct Told {
        what: Seen,
        peer: Option<Vec<u8>>,
        phase: Option<DeclPhase>,
        /// Read by the tests whose router retracts what it declared: its queryables.
        #[cfg(any(feature = "query", feature = "queryable"))]
        keyexpr: Option<String>,
    }

    /// Each event a watch was told.
    type Heard = Arc<Mutex<Vec<Told>>>;

    /// A watch's sink and what it was told, with the peer each event named.
    struct Log {
        sink: SharedCall,
        seen: Heard,
    }

    impl Log {
        fn new() -> Self {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let into = Arc::clone(&seen);
            let sink: SharedCall = Arc::new(move |event: DeclWatchEvent<'_>| {
                let what = match event {
                    DeclWatchEvent::Declared { id, keyexpr, .. } => {
                        Seen::Declared(id, keyexpr.to_owned())
                    }
                    DeclWatchEvent::Undeclared { id, .. } => Seen::Undeclared(id),
                    DeclWatchEvent::Synced { .. } => Seen::Synced,
                    DeclWatchEvent::Lost { count, .. } => Seen::Lost(count),
                };
                into.lock().push(Told {
                    what,
                    peer: event.peer().map(<[u8]>::to_vec),
                    phase: event.phase(),
                    #[cfg(any(feature = "query", feature = "queryable"))]
                    keyexpr: event.keyexpr().map(str::to_owned),
                });
            });
            Self { sink, seen }
        }

        fn events(&self) -> Vec<Seen> {
            self.seen
                .lock()
                .iter()
                .map(|told| told.what.clone())
                .collect()
        }

        fn peers(&self) -> Vec<Option<Vec<u8>>> {
            self.seen
                .lock()
                .iter()
                .map(|told| told.peer.clone())
                .collect()
        }

        /// The phase of each event, in the order told.
        fn phases(&self) -> Vec<Option<DeclPhase>> {
            self.seen.lock().iter().map(|told| told.phase).collect()
        }

        /// The key each retraction named, in the order told.
        #[cfg(any(feature = "query", feature = "queryable"))]
        fn retracted_keys(&self) -> Vec<Option<String>> {
            self.seen
                .lock()
                .iter()
                .filter(|told| matches!(told.what, Seen::Undeclared(_)))
                .map(|told| told.keyexpr.clone())
                .collect()
        }

        fn has(&self, what: &Seen) -> bool {
            self.events().contains(what)
        }
    }

    /// The peer every event names: the router's zid with `remote-declaration-watch`, no one
    /// without it.
    fn router_peer() -> Option<Vec<u8>> {
        cfg!(feature = "remote-declaration-watch").then(|| vec![ROUTER_ZID; 4])
    }

    fn watch(engine: &IpEngine, plane: DeclPlane, log: &Log) -> EntityRow {
        watch_on(engine, plane, None, log)
    }

    /// A watch of `plane` narrowed to `key`, every key with none.
    fn watch_on(engine: &IpEngine, plane: DeclPlane, key: Option<&str>, log: &Log) -> EntityRow {
        engine
            .declare_decl_watch(
                plane,
                DeclWatchKey { keyexpr: key },
                DeclWatchSink::Shared(Arc::clone(&log.sink)),
            )
            .expect("a watch of a kind this build hears")
    }

    /// A catch-up of several declarations is told whole, in the order of their ids,
    /// with nothing lost, and a sample its link brought before the watch came is handed after it:
    /// the read walks the catch-up a declaration at a time and reads the link no further while it
    /// is owed. Turned red by a catch-up told in part or as a loss, or one a sample overtakes.
    #[test]
    #[cfg(feature = "push")]
    fn a_catch_up_is_told_whole_and_in_order_before_what_follows() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            use wz_capi_port::{SubscriberSink, WireKey};
            use wz_session_core::locality::Locality;
            use wz_session_core::sink::SampleRef;

            const KEYS: [&str; 4] = ["demo/w/a", "demo/w/b", "demo/w/c", "demo/w/d"];
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let order: Arc<Mutex<Vec<String>>> = Arc::default();
            let into = Arc::clone(&order);
            engine
                .declare_entity_on_wire(
                    "demo/w/push",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            into.lock().push("sample".to_owned());
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            let early = Log::new();
            watch(&engine, DeclPlane::Subscribers, &early);
            for (id, key) in (1..).zip(KEYS) {
                router.send(Command::DeclareSubscriber(id, key));
            }
            let last = Seen::Declared(4, "demo/w/d".to_owned());
            sim.reads_until(&engine, "the router's declarations", || early.has(&last));

            // Read by nothing until the late watch is declared, the sample waits in the link.
            router.send(Command::Push("demo/w/push", b"p"));
            sim.turns_until("the sample to wait in the session's link", || {
                sim.waiting_for_the_session() > 0
            });
            let into = Arc::clone(&order);
            let late: SharedCall = Arc::new(move |event: DeclWatchEvent<'_>| {
                let what = match event {
                    DeclWatchEvent::Declared { id, keyexpr, .. } => {
                        format!("declared {id} {keyexpr}")
                    }
                    DeclWatchEvent::Lost { count, .. } => format!("lost {count}"),
                    _ => "other".to_owned(),
                };
                into.lock().push(what);
            });
            engine
                .declare_decl_watch(
                    DeclPlane::Subscribers,
                    DeclWatchKey::default(),
                    DeclWatchSink::Shared(late),
                )
                .expect("a watch of a kind this build hears");
            sim.reads_until(&engine, "the sample", || {
                order.lock().iter().any(|seen| seen == "sample")
            });
            let mut told: Vec<String> = (1..)
                .zip(KEYS)
                .map(|(id, key): (u64, &str)| format!("declared {id} {key}"))
                .collect();
            told.push("sample".to_owned());
            assert_eq!(
                *order.lock(),
                told,
                "every declaration once, in order, none lost, and the sample after them"
            );
        });
    }

    /// A catch-up told a declaration at a time tells what its key admits by their ids, whatever order
    /// the peer declared them in, and each once: the one its key does not admit is passed over, and
    /// the walk that tells the last ends the catch-up, so the next declaration is told as live. The
    /// CONTROL is a watch of every key, told each as it came. Turned red by a walk that goes on from
    /// anything but the id told last (`next_held`), or a catch-up left owed past its last.
    #[test]
    fn a_catch_up_goes_by_the_ids_of_what_its_key_admits() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            const CAME: [(wz_session_core::wire_id::EntityId, &str); 4] = [
                (7, "demo/w/g"),
                (3, "demo/w/c"),
                (5, "other/e"),
                (4, "demo/w/d"),
            ];
            let seen = |&(id, key): &(wz_session_core::wire_id::EntityId, &str)| {
                Seen::Declared(u64::from(id), key.to_owned())
            };
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let every = Log::new();
            watch(&engine, DeclPlane::Subscribers, &every);
            for (id, key) in CAME {
                router.send(Command::DeclareSubscriber(id, key));
            }
            sim.reads_until(&engine, "CONTROL: the router's declarations", || {
                every.has(&seen(&CAME[3]))
            });
            assert_eq!(every.events(), CAME.each_ref().map(seen));

            let keyed = Log::new();
            watch_on(&engine, DeclPlane::Subscribers, Some("demo/w/*"), &keyed);
            sim.reads_until(&engine, "the last of the catch-up", || {
                keyed.has(&seen(&CAME[0]))
            });
            let live = (2, "demo/w/b");
            router.send(Command::DeclareSubscriber(live.0, live.1));
            sim.reads_until(&engine, "the live declaration", || keyed.has(&seen(&live)));
            assert_eq!(
                keyed.events(),
                [CAME[1], CAME[3], CAME[0], live].each_ref().map(seen)
            );
            let (initial, live) = (Some(DeclPhase::Initial), Some(DeclPhase::Live));
            assert_eq!(keyed.phases(), [initial, initial, initial, live]);
        });
    }

    /// More declarations than the watches' room holds (the events of one message, two), carried by
    /// one frame, are each told once, in order, none lost: the read hands the room out after each
    /// lent record. Turned red by a frame
    /// whose Declares are all dispatched before the room is handed out, which tells the third as a
    /// loss.
    #[test]
    fn a_frame_of_more_declarations_than_the_room_is_told_whole() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            const DECLARED: [(wz_session_core::wire_id::EntityId, &str); 3] =
                [(1, "demo/w/a"), (2, "demo/w/b"), (3, "demo/w/c")];
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let log = Log::new();
            watch(&engine, DeclPlane::Subscribers, &log);
            router.send(Command::DeclareSubscriberBatch(&DECLARED));
            let last = Seen::Declared(3, "demo/w/c".to_owned());
            sim.reads_until(&engine, "the router's declarations", || log.has(&last));
            sim.rest(&engine);
            let events = log.events();
            assert!(
                !events.iter().any(|seen| matches!(seen, Seen::Lost(_))),
                "none lost: {events:?}"
            );
            assert!(
                log.phases()
                    .iter()
                    .all(|phase| *phase == Some(DeclPhase::Live)),
                "each declared after the watch: {:?}",
                log.phases()
            );
            let told: Vec<Seen> = events
                .into_iter()
                .filter(|seen| matches!(seen, Seen::Declared(..)))
                .collect();
            let declared: Vec<Seen> = DECLARED
                .iter()
                .map(|&(id, key)| Seen::Declared(u64::from(id), key.to_owned()))
                .collect();
            assert_eq!(told, declared, "each declaration once, in order");
        });
    }

    /// What a peer declares while a call of a watch runs on another thread is told once, in order, and
    /// none lost, every schedule of the two: the call is the watch's own of what the peer held, made
    /// where it was declared, and the read of the link leaves the Declare the room has no place for
    /// where the link holds it till that call ended. CONTROL: one was left in some schedule. Turned red
    /// by a read that asks for no place (`DirectSink::leaves_declare`), whose third is told as a loss,
    /// and by a call whose end reads no link on (`Session::read_left_declares`).
    #[cfg(all(wz_leaves_declares, feature = "model"))]
    #[test]
    fn declarations_read_beside_a_call_are_each_told_once_and_none_lost() {
        use super::super::sim::every_schedule;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use wz_host_sync::model::{scope, switch_point};

        const HELD: (wz_session_core::wire_id::EntityId, &str) = (1, "demo/w/a");
        const LIVE: [(wz_session_core::wire_id::EntityId, &str); 4] = [
            (2, "demo/w/b"),
            (3, "demo/w/c"),
            (4, "demo/w/d"),
            (5, "demo/w/e"),
        ];
        let left = Arc::new(AtomicUsize::new(0));
        let ever = Arc::clone(&left);
        every_schedule(move |sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            router.send(Command::DeclareSubscriber(HELD.0, HELD.1));
            sim.rest(&engine);
            router.send(Command::DeclareSubscriberBatch(&LIVE));
            sim.turns_until("the declarations to wait in the link", || {
                sim.waiting_for_the_session() > 0
            });
            let told = Log::new();
            let into = Arc::clone(&told.sink);
            let slow: SharedCall = Arc::new(move |event: DeclWatchEvent<'_>| {
                switch_point();
                into(event);
            });
            let session: &IpEngine = &engine;
            scope(|threads| {
                let watching = threads.spawn(move || {
                    session
                        .declare_decl_watch(
                            DeclPlane::Subscribers,
                            DeclWatchKey::default(),
                            DeclWatchSink::Shared(slow),
                        )
                        .expect("a watch of a kind this build hears");
                });
                let mut reads = 0;
                sim.reads_until(session, "a few reads beside the declaration", || {
                    reads += 1;
                    reads > 4
                });
                watching.join();
            });
            sim.reads_until(&engine, "every declaration", || {
                told.events().len() > LIVE.len()
            });
            sim.rest(&engine);
            let sent: Vec<Seen> = core::iter::once(&HELD)
                .chain(&LIVE)
                .map(|&(id, key)| Seen::Declared(u64::from(id), key.to_owned()))
                .collect();
            assert_eq!(told.events(), sent);
            ever.fetch_add(
                engine.takes.declares_left.load(Ordering::SeqCst),
                Ordering::SeqCst,
            );
        });
        assert!(left.load(Ordering::SeqCst) > 0, "CONTROL: one was left");
    }

    /// Whatever two peers change while a watch is told what they held, every schedule of the two: the
    /// watch is told each declaration once, the retraction of one it was told and of no other, and
    /// none is lost, so what it was told is what the peers hold at the end. The older link's peer
    /// takes back what it held and declares another as the catch-up walks both links. CONTROL: some
    /// schedule tells the retraction, the declaration told before it. Turned red by a watch that
    /// hears nothing till it is caught up, or everything (`Watch::hears`).
    #[cfg(all(wz_leaves_declares, feature = "model", feature = "listen"))]
    #[test]
    fn what_peers_change_beside_a_catch_up_is_told_once_in_every_schedule() {
        use super::super::sim::every_schedule;
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use wz_host_sync::model::{scope, switch_point};

        const NEWER_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);
        const NEWER_ZID: u8 = 0xc4;
        const HOLDS: [u64; 3] = [6, 7, 8];
        let retracted = Arc::new(AtomicUsize::new(0));
        let ever = Arc::clone(&retracted);
        every_schedule(move |sim| {
            let older = sim.stand_in(CatchAll::None);
            let newer = sim.stand_in_as(NEWER_AT, NEWER_ZID, CatchAll::None);
            let engine = sim.open_ip(sim.config());
            engine
                .attach_face(&format!("udp/{NEWER_AT}"))
                .expect("the newer link's peer is dialled");
            sim.reads_until(&engine, "both links", || engine.faces_up() == 2);
            older.send(Command::DeclareQueryable(5, "demo/w/gone", false));
            newer.send(Command::DeclareQueryable(6, "demo/w/a", false));
            newer.send(Command::DeclareQueryable(7, "demo/w/b", false));
            sim.rest(&engine);
            older.send(Command::UndeclareQueryable(5));
            older.send(Command::DeclareQueryable(8, "demo/w/late", false));
            sim.turns_until("the changes to wait in the link", || {
                sim.waiting_for_the_session() > 0
            });
            let told = Log::new();
            let into = Arc::clone(&told.sink);
            let slow: SharedCall = Arc::new(move |event: DeclWatchEvent<'_>| {
                switch_point();
                into(event);
            });
            let session: &IpEngine = &engine;
            scope(|threads| {
                let watching = threads.spawn(move || {
                    session
                        .declare_decl_watch(
                            DeclPlane::Queryables,
                            DeclWatchKey::default(),
                            DeclWatchSink::Shared(slow),
                        )
                        .expect("a watch of a kind this build hears");
                });
                let mut reads = 0;
                sim.reads_until(session, "a few reads beside the declaration", || {
                    reads += 1;
                    reads > 4
                });
                watching.join();
            });
            sim.rest(&engine);
            let events = told.events();
            let mut holds = Vec::new();
            for event in &events {
                match event {
                    Seen::Declared(id, _) => {
                        assert!(!holds.contains(id), "told once: {events:?}");
                        holds.push(*id);
                    }
                    Seen::Undeclared(id) => {
                        assert!(holds.contains(id), "told before: {events:?}");
                        holds.retain(|held| held != id);
                        ever.fetch_add(1, Ordering::SeqCst);
                    }
                    Seen::Synced => {}
                    Seen::Lost(_) => panic!("lost: {events:?}"),
                }
            }
            holds.sort_unstable();
            assert_eq!(holds, HOLDS, "{events:?}");
        });
        assert!(
            retracted.load(Ordering::SeqCst) > 0,
            "CONTROL: a retraction was told"
        );
    }

    /// One stream holds what two rules leave there, each read on by its own end: a query with no room
    /// among those kept, as its link owes an answer and other reads hold the room, and behind it a
    /// Declare the watches' room has no place for, read beside the call of the watch of what the peer
    /// held. The query is handed once its link has room, each declaration told once, in order and none
    /// lost, once the call ended, and the query behind them all is answered too. CONTROL: the read
    /// stopped before the query, and a Declare was left. Turned red by a query left that hides the Declare left after
    /// it, or by one's end that reads on past the other.
    #[cfg(all(
        wz_leaves_declares,
        wz_owes_answers,
        feature = "queryable",
        feature = "model"
    ))]
    #[test]
    fn a_query_and_a_declaration_left_in_one_stream_are_each_read_on() {
        use super::super::config_zid;
        use super::super::queryable::{declare, reply_own};
        use super::super::sim::{every_schedule, STAND_IN_AT};
        use crate::EngineHold;
        use core::sync::atomic::Ordering;

        const HELD: (wz_session_core::wire_id::EntityId, &str) = (1, "demo/w/a");
        const LIVE: [(wz_session_core::wire_id::EntityId, &str); 4] = [
            (2, "demo/w/b"),
            (3, "demo/w/c"),
            (4, "demo/w/d"),
            (5, "demo/w/e"),
        ];
        every_schedule(|sim| {
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let engine = sim.open_ip(
                sim.config()
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xf6),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            );
            let asked = Arc::new(Mutex::new(0_u32));
            let count = Arc::clone(&asked);
            declare(&engine, "demo/both/**", move |engine, query, row| {
                *count.lock() += 1;
                let _ = reply_own(engine, query, row, b"one");
            });
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|seen| seen.declares) >= 1
            });
            router.send(Command::DeclareSubscriber(HELD.0, HELD.1));
            sim.rest(&engine);
            sim.withhold_room(STAND_IN_AT);
            router.send(Command::Query(1, "demo/both/a"));
            sim.steps_until(&engine, 0, "the first query to be answered", || {
                *asked.lock() == 1
            });
            let beside = engine.rooms_of_other_reads();
            router.send(Command::Query(2, "demo/both/a"));
            router.send(Command::DeclareSubscriberBatch(&LIVE));
            router.send(Command::Query(3, "demo/both/a"));
            sim.turn();
            sim.steps_until(&engine, 0, "the read to stop at the query", || {
                engine.reads_stopped_for_room()
            });
            assert_eq!(*asked.lock(), 1, "CONTROL: the query is left");
            drop(beside);
            sim.give_room(STAND_IN_AT);
            sim.turn();
            let told = Log::new();
            let (into, session) = (Arc::clone(&told.sink), EngineHold::downgrade(&engine));
            let slow: SharedCall = Arc::new(move |event: DeclWatchEvent<'_>| {
                into(event);
                let engine = session.upgrade().expect("the session telling its watch");
                // Beside the call, on a thread that is not in it: a step inside one is refused.
                wz_host_sync::model::scope(|threads| {
                    threads.spawn(|| {
                        for _ in 0..8 {
                            if engine.takes.declares_left.load(Ordering::SeqCst) == 0 {
                                SessionDrive::step_once(&*engine, 0).expect("a read beside a call");
                            }
                        }
                    });
                });
            });
            engine
                .declare_decl_watch(
                    DeclPlane::Subscribers,
                    DeclWatchKey::default(),
                    DeclWatchSink::Shared(slow),
                )
                .expect("a watch of a kind this build hears");
            assert!(
                engine.takes.declares_left.load(Ordering::SeqCst) > 0,
                "CONTROL: a Declare was left"
            );
            sim.rest(&engine);
            let sent: Vec<Seen> = core::iter::once(&HELD)
                .chain(&LIVE)
                .map(|&(id, key)| Seen::Declared(u64::from(id), key.to_owned()))
                .collect();
            assert_eq!(told.events(), sent);
            assert_eq!(*asked.lock(), 3, "every query is handed");
            assert_eq!(engine.queries_refused(), 0, "none refused");
            assert_eq!(
                router.seen(|seen| seen.answer_ids.clone()),
                [1, 1, 2, 2, 3, 3],
                "each with its reply and its Final, in order"
            );
        });
    }

    /// A watch of queryables is told the router's queryable live, with the router as its peer; a
    /// second watch declared after is told it first, from what the router holds; both are told the
    /// next one and its retraction; a watch of subscribers is told none of it.
    #[cfg(any(feature = "query", feature = "queryable"))]
    #[test]
    fn a_watch_is_told_what_the_peer_held_then_declares_and_retracts_of_its_kind() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let early = Log::new();
            let subscribers = Log::new();
            watch(&engine, DeclPlane::Queryables, &early);
            watch(&engine, DeclPlane::Subscribers, &subscribers);

            router.send(Command::DeclareQueryable(5, "demo/w/held", false));
            let held = Seen::Declared(5, "demo/w/held".to_owned());
            sim.reads_until(&engine, "the live declaration", || early.has(&held));

            let late = Log::new();
            watch(&engine, DeclPlane::Queryables, &late);
            sim.reads_until(&engine, "the held declaration", || late.has(&held));

            router.send(Command::DeclareQueryable(6, "demo/w/live", false));
            let live = Seen::Declared(6, "demo/w/live".to_owned());
            sim.reads_until(&engine, "the second declaration", || {
                early.has(&live) && late.has(&live)
            });
            router.send(Command::UndeclareQueryable(5));
            sim.reads_until(&engine, "the retraction", || {
                early.has(&Seen::Undeclared(5)) && late.has(&Seen::Undeclared(5))
            });

            assert_eq!(
                early.events(),
                [held.clone(), live.clone(), Seen::Undeclared(5)],
                "each declaration is told once, in the order the router made them"
            );
            assert_eq!(late.events(), [held, live, Seen::Undeclared(5)]);
            let (initial, live) = (Some(DeclPhase::Initial), Some(DeclPhase::Live));
            assert_eq!(early.phases(), [live, live, live], "all told as they came");
            assert_eq!(
                late.phases(),
                [initial, live, live],
                "the held one is told as held when the watch came"
            );
            let retracted = vec![Some("demo/w/held".to_owned())];
            assert_eq!(
                early.retracted_keys(),
                retracted,
                "the key it was declared on"
            );
            assert_eq!(late.retracted_keys(), retracted);
            assert!(
                early.peers().iter().all(|peer| *peer == router_peer()),
                "{:?}",
                early.peers()
            );
            assert!(late.peers().iter().all(|peer| *peer == router_peer()));
            assert!(
                subscribers.events().is_empty(),
                "a watch of subscribers hears no queryable"
            );
        });
    }

    /// A watch narrowed to a key is told, of what the peer held when it came and of what the peer
    /// declares after, only the declarations on a key that intersects its own, and the retraction
    /// of each of them, judged by the key it was declared on. The CONTROL is a watch of every key
    /// beside it, told all of it. Turned red by a catch-up or a live event not narrowed to the key,
    /// or a retraction judged by no key.
    #[cfg(any(feature = "query", feature = "queryable"))]
    #[test]
    fn a_keyed_watch_is_told_only_what_intersects_its_key_and_its_retractions() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let every = Log::new();
            watch(&engine, DeclPlane::Queryables, &every);
            router.send(Command::DeclareQueryable(5, "demo/k/held", false));
            router.send(Command::DeclareQueryable(6, "demo/w/held", false));
            let held = Seen::Declared(5, "demo/k/held".to_owned());
            let other_held = Seen::Declared(6, "demo/w/held".to_owned());
            sim.reads_until(&engine, "CONTROL: what the router holds", || {
                every.has(&other_held)
            });

            let keyed = Log::new();
            watch_on(&engine, DeclPlane::Queryables, Some("demo/k/*"), &keyed);
            sim.reads_until(&engine, "the held declaration on the key", || {
                keyed.has(&held)
            });
            router.send(Command::DeclareQueryable(7, "demo/k/live", false));
            router.send(Command::DeclareQueryable(8, "demo/w/live", false));
            router.send(Command::UndeclareQueryable(6));
            router.send(Command::UndeclareQueryable(5));
            sim.reads_until(&engine, "CONTROL: both retractions", || {
                every.has(&Seen::Undeclared(6)) && every.has(&Seen::Undeclared(5))
            });
            sim.reads_until(&engine, "the retraction on the key", || {
                keyed.has(&Seen::Undeclared(5))
            });
            sim.rest(&engine);

            assert_eq!(
                keyed.events(),
                [
                    held,
                    Seen::Declared(7, "demo/k/live".to_owned()),
                    Seen::Undeclared(5)
                ]
            );
            assert_eq!(
                keyed.phases(),
                [
                    Some(DeclPhase::Initial),
                    Some(DeclPhase::Live),
                    Some(DeclPhase::Live)
                ]
            );
            assert_eq!(keyed.retracted_keys(), [Some("demo/k/held".to_owned())]);
            assert_eq!(
                every.retracted_keys(),
                [
                    Some("demo/w/held".to_owned()),
                    Some("demo/k/held".to_owned())
                ]
            );
        });
    }

    /// Limits that keep one declaration of a kind for each peer. Every build of these tests takes the
    /// quota a session states, and two watches: one that did not would have nothing of them to run,
    /// and says so here.
    fn one_row_each() -> wz_session_core::limits::SessionLimits {
        use wz_session_core::limit_binding::Quota;
        const _: () = assert!(
            wz_session_core::caps::MAX_DECL_WATCHES > 1,
            "two watches stand at once"
        );
        let mut limits = wz_session_core::limits::SessionLimits::defaults();
        limits
            .select_max_remote_decls(Quota::at_most(1))
            .expect("a session states a lower quota than its build's");
        limits
    }

    /// A declaration the session keeps no row of is told as the loss of one to each watch it would
    /// have been told to, in its place among the events: after what the peer declared before it and
    /// ahead of what it declares after. A watch on another key hears nothing of it. The CONTROL is what
    /// that watch is told once the peer declares on its key. Turned red by a refusal told to the log
    /// alone (`DeclSink::on_refused`), one told to every watch whatever its key, or one told past the
    /// room, behind what came after.
    #[test]
    fn a_declaration_no_row_was_kept_of_is_told_as_a_loss() {
        let limits = one_row_each();
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config().under(limits));
            let (every, elsewhere) = (Log::new(), Log::new());
            watch(&engine, DeclPlane::Subscribers, &every);
            watch_on(&engine, DeclPlane::Subscribers, Some("other/a"), &elsewhere);
            // The one row, a declaration past it, and the row's own declared anew on another key.
            for (id, key) in [(1, "demo/w/a"), (2, "demo/w/b"), (1, "other/a")] {
                router.send(Command::DeclareSubscriber(id, key));
            }
            let last = Seen::Declared(1, "other/a".to_owned());
            sim.reads_until(&engine, "the last declaration", || {
                every.has(&last) && elsewhere.has(&last)
            });
            sim.rest(&engine);
            assert_eq!(
                every.events(),
                [
                    Seen::Declared(1, "demo/w/a".to_owned()),
                    Seen::Lost(1),
                    last.clone()
                ]
            );
            let live = Some(DeclPhase::Live);
            assert_eq!(every.phases(), [live, None, live], "lost as it came");
            assert_eq!(elsewhere.events(), [last], "none on its key was refused");
        });
    }

    /// A watch declared once a peer's rows miss what it declared is told what they hold, then once
    /// that they miss some, and nothing more until the peer declares again: its count is the one peer
    /// and its phase that of the catch-up. It is so whatever the watch's key, as nobody kept the key
    /// missed. The CONTROL is a watch declared before the refusal, whose catch-up ends in silence.
    /// Turned red by a catch-up that ends as whole over rows that are not (`missed_by`).
    #[test]
    fn a_watch_declared_late_is_told_the_rows_miss_some() {
        let limits = one_row_each();
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config().under(limits));
            router.send(Command::DeclareSubscriber(1, "demo/w/a"));
            sim.rest(&engine);
            let early = Log::new();
            let first = watch(&engine, DeclPlane::Subscribers, &early);
            sim.rest(&engine);
            let held = Seen::Declared(1, "demo/w/a".to_owned());
            assert_eq!(
                early.events(),
                core::slice::from_ref(&held),
                "CONTROL: none is missed"
            );
            router.send(Command::DeclareSubscriber(2, "demo/w/b"));
            sim.reads_until(&engine, "the refusal", || early.has(&Seen::Lost(1)));
            assert_ne!(engine.undeclare_entity(first), Retraction::Unknown);

            for (key, told) in [
                (None, vec![held, Seen::Lost(1)]),
                (Some("other/a"), vec![Seen::Lost(1)]),
            ] {
                let late = Log::new();
                let row = watch_on(&engine, DeclPlane::Subscribers, key, &late);
                sim.rest(&engine);
                assert_eq!(late.events(), told, "{key:?}");
                assert!(
                    late.phases()
                        .iter()
                        .all(|phase| *phase == Some(DeclPhase::Initial)),
                    "{:?}",
                    late.phases()
                );
                assert_ne!(engine.undeclare_entity(row), Retraction::Unknown);
            }
        });
    }

    /// A keyed watch of tokens is refused by name, its sink let go of: the liveliness plane keeps
    /// no table of a peer's tokens, so a retraction names no key to judge it by. A key longer than
    /// any the session holds is refused as one. Turned red by a keyed token watch taken, which
    /// would never be told a retraction.
    #[test]
    fn a_keyed_watch_is_refused_where_its_retractions_cannot_be_keyed() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let log = Log::new();
            let too_long = "a".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES + 1);
            assert_eq!(
                engine.declare_decl_watch(
                    DeclPlane::Subscribers,
                    DeclWatchKey {
                        keyexpr: Some(&too_long)
                    },
                    DeclWatchSink::Shared(Arc::clone(&log.sink))
                ),
                Err(Refusal::KeyTooLong)
            );
            assert_eq!(
                engine.declare_decl_watch(
                    DeclPlane::Tokens,
                    DeclWatchKey {
                        keyexpr: Some("demo/**")
                    },
                    DeclWatchSink::Shared(Arc::clone(&log.sink))
                ),
                Err(Refusal::NotBuilt)
            );
            assert_eq!(Arc::strong_count(&log.sink), 1, "no refused sink is kept");
        });
    }

    /// A watch undeclared once its link's end ended the session, which dials none again, is let go
    /// of at once, as on a session that goes on: the ended session keeps what it holds until the
    /// program's close, but not a watch the program undeclared, whose owner waits for its sink to be
    /// let go of. The CONTROL is the sink the ended session still holds before the undeclare.
    /// Turned red by an undeclare that reaches only a live session (`Session::live` in place of
    /// `Session::unreleased`), which leaves the sink to the close.
    #[test]
    fn a_watch_undeclared_after_a_step_ended_the_session_is_let_go_of_at_once() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let log = Log::new();
            let id = watch(&engine, DeclPlane::Subscribers, &log);
            router.send(Command::Close);
            drop(router);
            sim.reads_until(&engine, "the link's end to end the session", || {
                SessionDrive::is_closed(&*engine)
            });
            assert_eq!(
                Arc::strong_count(&log.sink),
                2,
                "CONTROL: the ended session still holds the sink"
            );
            assert_eq!(engine.undeclare_entity(id), Retraction::Retracted);
            assert_eq!(Arc::strong_count(&log.sink), 1, "the engine let go of it");
            assert_ne!(
                engine.undeclare_entity(id),
                Retraction::Retracted,
                "undeclared once only"
            );
            SessionDrive::close(&*engine);
        });
    }

    /// An undeclared watch is told nothing more and the engine lets go of its sink; a second
    /// undeclare finds none. The CONTROL is a watch kept beside it, which is told the declaration
    /// the undeclared one is not.
    #[test]
    fn an_undeclared_watch_is_told_nothing_more_and_its_sink_is_let_go_of() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let gone = Log::new();
            let kept = Log::new();
            let id = watch(&engine, DeclPlane::Subscribers, &gone);
            watch(&engine, DeclPlane::Subscribers, &kept);
            assert_eq!(engine.undeclare_entity(id), Retraction::Retracted);
            assert_eq!(Arc::strong_count(&gone.sink), 1, "the engine let go of it");
            assert_eq!(
                engine.undeclare_entity(id),
                Retraction::Unknown,
                "undeclared once only"
            );

            router.send(Command::DeclareSubscriber(3, "demo/w/sub"));
            let declared = Seen::Declared(3, "demo/w/sub".to_owned());
            sim.reads_until(&engine, "CONTROL: the kept watch's event", || {
                kept.has(&declared)
            });
            sim.rest(&engine);
            assert!(gone.events().is_empty());
            assert!(
                kept.peers().iter().all(|peer| *peer == router_peer()),
                "{:?}",
                kept.peers()
            );
        });
    }

    /// A close lets go of every watch's sink, and a closed session refuses a watch by name.
    #[test]
    fn a_close_lets_go_of_every_watch_and_refuses_the_next() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let log = Log::new();
            watch(&engine, DeclPlane::Subscribers, &log);
            SessionDrive::close(&*engine);
            assert_eq!(Arc::strong_count(&log.sink), 1);
            assert_eq!(
                engine.declare_decl_watch(
                    DeclPlane::Subscribers,
                    DeclWatchKey::default(),
                    DeclWatchSink::Shared(Arc::clone(&log.sink))
                ),
                Err(Refusal::Closed)
            );
            assert_eq!(
                Arc::strong_count(&log.sink),
                1,
                "a refused sink is not kept"
            );
        });
    }

    /// A watch of tokens is told the router's token and its retraction, and a watch of subscribers
    /// is told neither. A build without the liveliness plane refuses a watch of tokens by name.
    #[cfg(feature = "liveliness")]
    #[test]
    fn a_watch_of_tokens_is_told_the_peers_tokens_alone() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let tokens = Log::new();
            let subscribers = Log::new();
            watch(&engine, DeclPlane::Tokens, &tokens);
            watch(&engine, DeclPlane::Subscribers, &subscribers);
            router.send(Command::DeclareToken(11, "demo/w/alive"));
            sim.reads_until(&engine, "the token", || {
                tokens.has(&Seen::Declared(11, "demo/w/alive".to_owned()))
            });
            router.send(Command::UndeclareToken(11));
            sim.reads_until(&engine, "the token's retraction", || {
                tokens.has(&Seen::Undeclared(11))
            });
            assert!(subscribers.events().is_empty());
        });
    }

    /// A build without a querier or a queryable holds no table of the queryables a peer declares,
    /// so it refuses a watch of them by name and keeps no sink of it.
    #[cfg(not(any(feature = "query", feature = "queryable")))]
    #[test]
    fn a_build_without_the_queryables_plane_refuses_a_watch_of_queryables() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let log = Log::new();
            assert_eq!(
                engine.declare_decl_watch(
                    DeclPlane::Queryables,
                    DeclWatchKey::default(),
                    DeclWatchSink::Shared(Arc::clone(&log.sink))
                ),
                Err(Refusal::NotBuilt)
            );
            assert_eq!(Arc::strong_count(&log.sink), 1);
        });
    }

    #[cfg(not(feature = "liveliness"))]
    #[test]
    fn a_build_without_liveliness_refuses_a_watch_of_tokens() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let log = Log::new();
            assert_eq!(
                engine.declare_decl_watch(
                    DeclPlane::Tokens,
                    DeclWatchKey::default(),
                    DeclWatchSink::Shared(Arc::clone(&log.sink))
                ),
                Err(Refusal::NotBuilt)
            );
            assert_eq!(Arc::strong_count(&log.sink), 1);
        });
    }

    /// The router's final of the initial declarations is told once to every watch, whatever its
    /// kind; a second final is not told again, and without `declarations-synced-event` none is.
    #[test]
    fn the_end_of_the_initial_declarations_is_told_once_to_every_watch() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let subscribers = Log::new();
            let other = Log::new();
            watch(&engine, DeclPlane::Subscribers, &subscribers);
            // A watch of another kind where the build hears one, of the same kind where it does not.
            let other_plane = if cfg!(any(feature = "query", feature = "queryable")) {
                DeclPlane::Queryables
            } else {
                DeclPlane::Subscribers
            };
            watch(&engine, other_plane, &other);
            router.send(Command::FinishInitial);
            router.send(Command::FinishInitial);
            // A declaration after both finals marks where the router's sends have arrived.
            router.send(Command::DeclareSubscriber(4, "demo/w/after"));
            let after = Seen::Declared(4, "demo/w/after".to_owned());
            sim.reads_until(&engine, "the declaration after the finals", || {
                subscribers.has(&after)
            });
            sim.rest(&engine);
            let synced = usize::from(cfg!(feature = "declarations-synced-event"));
            for log in [&subscribers, &other] {
                assert_eq!(
                    log.events()
                        .iter()
                        .filter(|seen| **seen == Seen::Synced)
                        .count(),
                    synced,
                    "{:?}",
                    log.events()
                );
            }
        });
    }

    /// A watch still told what the peer held as the peer ends its initial declarations is told that end
    /// once, after all of what it held, every schedule of the two: another thread reads the final while
    /// the watch's call of the first declaration is out, its catch-up standing before the second.
    /// CONTROL: a watch caught up before is told it as it is heard. Turned red by a catch-up that reads
    /// the peers' declarations alone (`next_held`), as the final is ahead of it when it is heard.
    #[cfg(all(
        wz_leaves_declares,
        feature = "declarations-synced-event",
        feature = "model"
    ))]
    #[test]
    fn the_end_of_the_initial_declarations_read_beside_a_catch_up_is_told_after_it() {
        use super::super::sim::every_schedule;
        use crate::EngineHold;

        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let early = Log::new();
            watch(&engine, DeclPlane::Subscribers, &early);
            router.send(Command::DeclareSubscriber(1, "demo/w/a"));
            router.send(Command::DeclareSubscriber(2, "demo/w/b"));
            sim.rest(&engine);
            router.send(Command::FinishInitial);
            sim.turns_until("the final to wait in the link", || {
                sim.waiting_for_the_session() > 0
            });
            let late = Log::new();
            let (into, session) = (Arc::clone(&late.sink), EngineHold::downgrade(&engine));
            let slow: SharedCall = Arc::new(move |event: DeclWatchEvent<'_>| {
                into(event);
                let engine = session.upgrade().expect("the session telling its watch");
                // Beside the call, on a thread that is not in it: a step inside one is refused.
                wz_host_sync::model::scope(|threads| {
                    threads.spawn(|| {
                        SessionDrive::step_once(&*engine, 0).expect("a read beside a call");
                    });
                });
            });
            engine
                .declare_decl_watch(
                    DeclPlane::Subscribers,
                    DeclWatchKey::default(),
                    DeclWatchSink::Shared(slow),
                )
                .expect("a watch of a kind this build hears");
            sim.rest(&engine);
            let told = [
                Seen::Declared(1, "demo/w/a".to_owned()),
                Seen::Declared(2, "demo/w/b".to_owned()),
                Seen::Synced,
            ];
            assert_eq!(early.events(), told, "CONTROL: told as it is heard");
            assert_eq!(late.events(), told);
        });
    }

    /// A watch declared after the peer ended its initial declarations is told what the peer holds and
    /// not that it ended them, though a watch declared before the end was told so. Turned red by a
    /// catch-up that tells the end of every peer whose initial declarations are over.
    #[cfg(feature = "declarations-synced-event")]
    #[test]
    fn a_watch_declared_after_the_end_of_the_initial_declarations_is_not_told_it() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let early = Log::new();
            watch(&engine, DeclPlane::Subscribers, &early);
            router.send(Command::DeclareSubscriber(1, "demo/w/a"));
            router.send(Command::DeclareSubscriber(2, "demo/w/b"));
            router.send(Command::FinishInitial);
            sim.reads_until(&engine, "CONTROL: the end told", || {
                early.has(&Seen::Synced)
            });
            let late = Log::new();
            watch(&engine, DeclPlane::Subscribers, &late);
            sim.rest(&engine);
            assert_eq!(
                late.events(),
                [
                    Seen::Declared(1, "demo/w/a".to_owned()),
                    Seen::Declared(2, "demo/w/b".to_owned()),
                ]
            );
        });
    }

    /// A watch declared from inside another watch's call, while the watches' calls are handed out,
    /// is declared, not refused, and told what the peer held by a later hand-out.
    #[cfg(any(feature = "query", feature = "queryable"))]
    #[test]
    fn a_watch_declared_inside_a_call_is_told_what_the_peer_held_by_a_later_hand_out() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            use crate::EngineHold;

            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let first = Log::new();
            watch(&engine, DeclPlane::Queryables, &first);
            router.send(Command::DeclareQueryable(5, "demo/w/held", false));
            let held = Seen::Declared(5, "demo/w/held".to_owned());
            sim.reads_until(&engine, "CONTROL: the live declaration", || {
                first.has(&held)
            });

            let late = Arc::new(Log::new());
            let declared_inside: Arc<Mutex<Option<Result<EntityRow, Refusal>>>> = Arc::default();
            let trigger: SharedCall = {
                let session = EngineHold::downgrade(&engine);
                let late = Arc::clone(&late);
                let into = Arc::clone(&declared_inside);
                Arc::new(move |event: DeclWatchEvent<'_>| {
                    if !matches!(event, DeclWatchEvent::Declared { .. }) {
                        return;
                    }
                    let Some(engine) = session.upgrade() else {
                        return;
                    };
                    let mut slot = into.lock();
                    if slot.is_none() {
                        *slot = Some(engine.declare_decl_watch(
                            DeclPlane::Queryables,
                            DeclWatchKey::default(),
                            DeclWatchSink::Shared(Arc::clone(&late.sink)),
                        ));
                    }
                })
            };
            engine
                .declare_decl_watch(
                    DeclPlane::Subscribers,
                    DeclWatchKey::default(),
                    DeclWatchSink::Shared(trigger),
                )
                .expect("a watch of subscribers");
            router.send(Command::DeclareSubscriber(3, "demo/w/trigger"));
            sim.reads_until(
                &engine,
                "the held declaration, told to the inner watch",
                || late.has(&held),
            );
            assert!(
                matches!(*declared_inside.lock(), Some(Ok(_))),
                "declared from inside the call, not refused"
            );
            assert_eq!(late.events(), [held]);
        });
    }

    /// What a peer declares is told in the order it arrived among the session's other deliveries:
    /// a declaration ahead of the sample the peer sent after it, each handed as it is read.
    #[test]
    #[cfg(feature = "push")]
    fn a_declaration_is_told_ahead_of_the_sample_sent_after_it() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            use wz_capi_port::{SubscriberSink, WireKey};
            use wz_session_core::locality::Locality;
            use wz_session_core::sink::SampleRef;

            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let order: Arc<Mutex<Vec<&'static str>>> = Arc::default();
            let watched: SharedCall = {
                let order = Arc::clone(&order);
                Arc::new(move |event: DeclWatchEvent<'_>| {
                    if matches!(event, DeclWatchEvent::Declared { .. }) {
                        order.lock().push("declared");
                    }
                })
            };
            engine
                .declare_decl_watch(
                    DeclPlane::Subscribers,
                    DeclWatchKey::default(),
                    DeclWatchSink::Shared(watched),
                )
                .expect("a watch of subscribers");
            engine
                .declare_entity_on_wire(
                    "demo/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                        let order = Arc::clone(&order);
                        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                            order.lock().push("sample");
                        })
                    }),
                )
                .expect("declared");
            router.send(Command::DeclareSubscriber(3, "demo/w/order"));
            router.send(Command::Push("demo/w/order", b"x"));
            sim.reads_until(&engine, "the declaration and the sample", || {
                order.lock().len() >= 2
            });
            assert_eq!(*order.lock(), ["declared", "sample"]);
        });
    }

    /// A watch's sink is called with the session let go of: it undeclares its own watch from inside
    /// its call, is told nothing more, and its sink is let go of as the call returns. The CONTROL
    /// is a watch kept beside it, which is told the declaration the undeclared one is not. Turned
    /// red by a call made with the session held, which the undeclare inside it waits on.
    #[test]
    fn a_watch_undeclared_from_inside_its_call_is_told_nothing_more() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            use crate::EngineHold;

            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let kept = Log::new();
            watch(&engine, DeclPlane::Subscribers, &kept);
            let own: Arc<Mutex<Option<EntityRow>>> = Arc::default();
            let undeclared: Arc<Mutex<Vec<bool>>> = Arc::default();
            let told: Arc<Mutex<Vec<Seen>>> = Arc::default();
            let sink: SharedCall = {
                let session = EngineHold::downgrade(&engine);
                let own = Arc::clone(&own);
                let undeclared = Arc::clone(&undeclared);
                let told = Arc::clone(&told);
                Arc::new(move |event: DeclWatchEvent<'_>| {
                    let DeclWatchEvent::Declared { id, keyexpr, .. } = event else {
                        return;
                    };
                    told.lock().push(Seen::Declared(id, keyexpr.to_owned()));
                    let Some(engine) = session.upgrade() else {
                        return;
                    };
                    if let Some(own) = own.lock().take() {
                        undeclared
                            .lock()
                            .push(engine.undeclare_entity(own) == Retraction::Retracted);
                    }
                })
            };
            let id = engine
                .declare_decl_watch(
                    DeclPlane::Subscribers,
                    DeclWatchKey::default(),
                    DeclWatchSink::Shared(Arc::clone(&sink)),
                )
                .expect("a watch of subscribers");
            *own.lock() = Some(id);

            router.send(Command::DeclareSubscriber(3, "demo/w/first"));
            sim.reads_until(&engine, "the undeclare from inside the call", || {
                !undeclared.lock().is_empty()
            });
            router.send(Command::DeclareSubscriber(4, "demo/w/second"));
            let second = Seen::Declared(4, "demo/w/second".to_owned());
            sim.reads_until(&engine, "CONTROL: the kept watch's second event", || {
                kept.has(&second)
            });
            sim.rest(&engine);
            assert_eq!(*undeclared.lock(), [true]);
            assert_eq!(
                *told.lock(),
                [Seen::Declared(3, "demo/w/first".to_owned())],
                "told nothing after its undeclare"
            );
            assert_eq!(Arc::strong_count(&sink), 1, "the engine let go of the sink");
        });
    }
}

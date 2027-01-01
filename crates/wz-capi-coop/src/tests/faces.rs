// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces of the session, as a connectivity plane reads them: a snapshot of the face the
//! session stands on, and the events a watcher is told when that face is lost and when the link
//! dialled again brings one up.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list: the router is
//! the world's stand-in, whose close ends the face, and the link is dialled again to a stand-in made
//! at the same address once the redial wait has passed on the session's clock, which the steps move.

use std::sync::{Arc, Mutex};

use wz_session_core::face::{FaceEventKind, FaceSnapshot};
use wz_session_core::link::LinkKind;
use wz_session_core::link_life::LinkPhase;

use super::sim::{each_seed, Sim, SESSION_HOST, STAND_IN_AT};
use super::{CatchAll, Command, CoopConfig};
use crate::EngineHold;

/// What a watcher was told, in order: the event, the face's first zid byte and link count, and
/// how many faces stood when the sink reached back into the session.
type Told = Arc<Mutex<Vec<(FaceEventKind, u8, usize, usize)>>>;

/// The face is the router's: its zid, its role, one UDP link whose far end is the router's port,
/// and an outbound frame budget. A session with no link up stands on no face.
#[test]
fn a_session_reports_the_face_it_stands_on() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());

        let faces = engine.face_snapshots();
        assert_eq!(faces.len(), 1, "one link, one face");
        let face = &faces[0];
        assert_eq!(face.zid[..4], [0xc3; 4], "the router's zid");
        assert_eq!(face.zid[4..], [0; 12], "padded with zeros to sixteen");
        assert_eq!(face.whatami, 0, "a router, in its wire form");
        assert!(!face.is_multicast);
        assert_eq!(face.links.len(), 1);
        let link = &face.links[0];
        assert_eq!(link.kind, Some(LinkKind::Udp), "the stand-in speaks UDP");
        assert_eq!(link.dst.as_str(), format!("udp/{STAND_IN_AT}"));
        assert!(
            link.src.starts_with(&format!("udp/{SESSION_HOST}:")),
            "{}",
            link.src
        );
        assert!(link.mtu > 0, "a negotiated outbound budget");
        assert_eq!(
            link.interfaces, None,
            "the NICs are not resolved, which reads as undetermined and not as none"
        );
        assert!(link.group.is_none(), "a unicast link");
    });
}

/// A watch asked of a closed session is refused as closed and its sink let go of: no face comes up
/// on it to tell.
#[test]
fn a_closed_session_refuses_a_face_watch() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        wz_capi_port::SessionDrive::close(&*engine);
        let watcher = Arc::new(|_: FaceEventKind, _: &FaceSnapshot| {});
        let held = Arc::downgrade(&watcher);
        let sink = wz_session_core::face::FaceEventSink::of_arc(watcher);
        assert_eq!(engine.watch_faces(sink), Err(wz_capi_port::Refusal::Closed));
        assert!(held.upgrade().is_none(), "the refused sink is let go of");
    });
}

/// The kinds of the changes a watcher of `engine` is told from now on, its history first where
/// `history` asks for it.
#[cfg(all(feature = "push", feature = "listen"))]
fn kinds_told(
    engine: &super::sim::IpEngine,
    history: bool,
) -> Arc<wz_host_sync::Mutex<Vec<FaceEventKind>>> {
    let told = Arc::new(wz_host_sync::Mutex::new(Vec::new()));
    let into = told.clone();
    let sink =
        wz_session_core::face::FaceEventSink::of_arc(Arc::new(move |kind, _: &FaceSnapshot| {
            into.lock().push(kind);
        }));
    engine
        .watch_faces_with(sink, history)
        .expect("an open session watches its faces");
    told
}

/// A face that stands while its arrival is still owed to the watchers is told once to a watcher
/// that asks for the history, by the history and before the watch returns, and never to one that
/// does not; both are told its departure. CONTROL: a watcher from before the face is told its
/// arrival after them, as the hand-out goes on. Turned red by a watch owed the changes not yet told
/// (told the arrival twice, or without a history), and by a history read apart from the watch.
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn a_face_whose_arrival_is_owed_is_told_by_the_history_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = super::transport_mode::listener(&sim, super::client_config());
        let before = kinds_told(&listener, false);
        let _ = listener.begin_face_history();
        let client =
            super::transport_mode::dialler(&sim, &listener, &endpoint, super::client_config());
        let quiet = kinds_told(&listener, false);
        let asking = kinds_told(&listener, true);
        let told = || [&before, &quiet, &asking].map(|told| told.lock().clone());
        let (up, down) = (FaceEventKind::Up, FaceEventKind::Down);
        assert_eq!(told(), [vec![], vec![], vec![up]], "seed {seed:#x}");
        listener.end_face_history();
        assert_eq!(told(), [vec![up], vec![], vec![up]], "seed {seed:#x}");
        drop(client);
        sim.turns_until("the face to go", || listener.faces_up() == 0);
        sim.turns_to_rest();
        assert_eq!(
            told(),
            [vec![up, down], vec![down], vec![up, down]],
            "seed {seed:#x}"
        );
    });
}

/// An address that states one link holds the first peer's and refuses the next, whose open fails: no
/// watcher is told of it and it counts among no faces, though the session holds room for more. Once
/// the first goes, a peer is taken in its place. The CONTROL is an address that states no count,
/// where both come up. The listener's log says which peer it refused and for which count. Turned red
/// by a link past the count that comes up before it is refused, by a count kept for a link that went
/// (`LinkBook::port_is_full`), and by a refusal told as the end of an endpoint dialled.
#[cfg(all(feature = "push", feature = "listen", feature = "link-capacity"))]
#[test]
fn an_address_holds_the_links_it_states_and_takes_another_once_one_goes() {
    use super::transport_mode::{dialler, listener};
    each_seed(|seed| {
        for most in [Some(1), None] {
            let sim = Sim::new(seed);
            super::warnings::keep();
            let mut config = super::client_config().with(|config| CoopConfig {
                max_faces: 3,
                ..config
            });
            config.hold_at_most(most);
            let (listener, endpoint) = listener(&sim, config);
            let told = kinds_told(&listener, false);
            let first = dialler(&sim, &listener, &endpoint, super::client_config());
            let config = super::client_config()
                .with(|config| CoopConfig {
                    persistence: crate::OpenPersistence {
                        connect_required: true,
                        ..crate::OpenPersistence::default()
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xc2),
                    ..asks
                })
                .dial(vec![endpoint.clone()]);
            let policy = crate::engine::resolve_policy(&config);
            let second = sim.open_ip_keyed(
                std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 4)),
                config,
                policy,
                crate::OpenKeyIds::none(),
            );
            sim.turns_to_rest();
            if most.is_none() {
                assert!(second.is_ok(), "CONTROL: seed {seed:#x}: the second opens");
                assert_eq!(listener.faces_up(), 2, "CONTROL: seed {seed:#x}");
                assert_eq!(*told.lock(), [FaceEventKind::Up; 2]);
                continue;
            }
            assert!(second.is_err(), "seed {seed:#x}: the address is full");
            #[cfg(feature = "query")]
            {
                let mut told = super::warnings::take();
                told.retain(|line| line.starts_with("link from tcp/10.0.0.4:"));
                assert!(
                    told.first().is_some_and(|line| line.contains(
                        ": the session does not take it: none of the max_links 1 of tcp/"
                    ) && line.ends_with("; 1 so far")),
                    "seed {seed:#x}: the listener's log: {told:?}"
                );
            }
            assert_eq!(listener.faces_up(), 1, "seed {seed:#x}: the first stands");
            assert_eq!(*told.lock(), [FaceEventKind::Up], "seed {seed:#x}");
            drop(first);
            sim.turns_until("the first link to go", || listener.faces_up() == 0);
            let _next = dialler(&sim, &listener, &endpoint, super::client_config());
        }
    });
}

/// A watcher whose sink unwinds in its history leaves the hand-out running: the face's departure
/// is told to the watcher from before it. Turned red by a history no unwinding ends.
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn a_history_whose_sink_unwinds_holds_no_change_back() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = super::transport_mode::listener(&sim, super::client_config());
        let client =
            super::transport_mode::dialler(&sim, &listener, &endpoint, super::client_config());
        sim.turns_to_rest();
        let before = kinds_told(&listener, false);
        let engine: &super::sim::IpEngine = &listener;
        let sink = wz_session_core::face::FaceEventSink::of_arc(Arc::new(
            |kind: FaceEventKind, _: &FaceSnapshot| {
                if kind.is_arrival() {
                    std::panic::resume_unwind(Box::new(()));
                }
            },
        ));
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                || engine.watch_faces_with(sink, true)
            ))
            .is_err(),
            "CONTROL: the history was told"
        );
        drop(client);
        sim.turns_until("the face to go", || listener.faces_up() == 0);
        sim.turns_to_rest();
        assert_eq!(*before.lock(), [FaceEventKind::Down], "seed {seed:#x}");
    });
}

/// A watcher is told when the face goes and when the link dialled again brings one up, in that
/// order and with what the face was. The face the open brought up is no event to a watcher that
/// came after it. The sink runs with the session free: it lists the faces from inside the event.
/// The lost link is not dialled again before its departure is told, so the face's one place never
/// holds the next arrival beside it: red where the loss dials at once. A watcher that stopped
/// hears no more.
#[test]
fn a_watcher_is_told_of_the_face_lost_and_the_one_dialled_again() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        let told: Told = Arc::default();
        let into = told.clone();
        let reach = EngineHold::downgrade(&engine);
        let phases = Arc::new(Mutex::new(Vec::new()));
        let phases_into = phases.clone();
        let id = engine
            .watch_faces(wz_session_core::face::FaceEventSink::of_arc(Arc::new(
                move |kind: FaceEventKind, face: &FaceSnapshot| {
                    let engine = reach.upgrade();
                    into.lock().unwrap().push((
                        kind,
                        face.zid[0],
                        face.links.len(),
                        engine
                            .as_ref()
                            .map_or(0, |engine| engine.face_snapshots().len()),
                    ));
                    phases_into
                        .lock()
                        .unwrap()
                        .push(engine.and_then(|engine| engine.dial_phase()));
                },
            )))
            .expect("an open session watches its faces");
        assert!(
            told.lock().unwrap().is_empty(),
            "CONTROL: the face the open brought up is no event to a later watcher"
        );
        assert_eq!(engine.face_snapshots().len(), 1, "it is a face that stands");

        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the face to be lost", || {
            !told.lock().unwrap().is_empty()
        });
        assert_eq!(
            *told.lock().unwrap(),
            [(FaceEventKind::Down, 0xc3, 1, 0)],
            "the face as it was, told with no face standing and the session free"
        );
        assert_eq!(
            phases.lock().unwrap().first().copied(),
            Some(Some(LinkPhase::Departing)),
            "the lost link waits for its departure to be told before it dials again"
        );
        assert!(
            !matches!(engine.dial_phase(), Some(LinkPhase::Up | LinkPhase::Closed)),
            "the life of the face lost walks its endpoints again: {:?}",
            engine.dial_phase()
        );

        let router = sim.stand_in(CatchAll::None);
        sim.steps_with_time(&engine, 10, "the link to be dialled again", || {
            told.lock().unwrap().len() >= 2
        });
        assert_eq!(
            told.lock().unwrap()[1],
            (FaceEventKind::Up, 0xc3, 1, 1),
            "the face that came up stands by the time it is told"
        );
        assert_eq!(
            engine.dial_phase(),
            Some(LinkPhase::Up),
            "the face told up stands on a life that is up"
        );

        assert!(engine.unwatch_faces(id));
        assert!(!engine.unwatch_faces(id), "a second stop finds nothing");
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the face to be lost again", || {
            engine.face_snapshots().is_empty()
        });
        assert_eq!(
            told.lock().unwrap().len(),
            2,
            "a watcher that stopped hears no more"
        );
    });
}

/// What a lost link and the one dialled again bring the program comes in one order: the lost
/// link's tokens go, then the gets it carried end, then its face is told down; and the new link's
/// face is told up before the session's declarations are replayed to it. CONTROL: the get is open
/// and the token alive as the link goes, and the replay comes after. Turned red by a look that
/// carries any two of them out the other way round (`Session::look`). Run under each seed of
/// `SEEDS`.
#[cfg(all(feature = "liveliness", feature = "query"))]
#[test]
fn a_lost_link_takes_its_tokens_then_its_gets_then_its_face_and_a_new_face_is_told_before_its_replay(
) {
    use std::sync::atomic::Ordering;
    use wz_capi_port::{ListenerAsk, LivelinessSink, WireKey};
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};

    use super::get::{ask, remote_get};

    /// What the program was told, in order.
    #[derive(Debug, PartialEq)]
    enum Heard {
        TokenGone { get_open: bool },
        Down { get_open: bool },
        Up { replays: usize },
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        let heard: Arc<Mutex<Vec<Heard>>> = Arc::default();
        let alive = Arc::new(Mutex::new(false));
        router.send(Command::Silence);
        let before = router.seen(|s| s.queries);
        let mut opts = remote_get();
        opts.timeout_ms = 60_000;
        let (issued, leg) = ask(&engine, "demo/g/a", &opts, None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the query to reach the router", || {
            router.seen(|s| s.queries) == before + 1
        });

        let (into, lives, held) = (heard.clone(), alive.clone(), leg.clone());
        engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                ListenerAsk::liveliness_subscriber(
                    false,
                    LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        if sample.kind == LivelinessSampleKind::Put {
                            *lives.lock().unwrap() = true;
                            return;
                        }
                        let get_open = !held.lock().unwrap().ended;
                        into.lock().unwrap().push(Heard::TokenGone { get_open });
                    }),
                ),
            )
            .expect("the engine has liveliness");
        router.send(Command::DeclareToken(6, "demo/theirs"));
        sim.reads_until(&engine, "the router's token to be heard", || {
            *alive.lock().unwrap()
        });
        let (into, held) = (heard.clone(), leg.clone());
        let reach = EngineHold::downgrade(&engine);
        engine
            .watch_faces(wz_session_core::face::FaceEventSink::of_arc(Arc::new(
                move |kind: FaceEventKind, _: &FaceSnapshot| {
                    let told = match kind {
                        FaceEventKind::Down => Heard::Down {
                            get_open: !held.lock().unwrap().ended,
                        },
                        _ => Heard::Up {
                            replays: reach.upgrade().map_or(usize::MAX, |engine| {
                                engine.takes.replay_holds.load(Ordering::SeqCst)
                            }),
                        },
                    };
                    into.lock().unwrap().push(told);
                },
            )))
            .expect("an open session watches its faces");
        assert!(!leg.lock().unwrap().ended, "CONTROL: the get is open");
        let replays = engine.takes.replay_holds.load(Ordering::SeqCst);

        router.send(Command::Close);
        drop(router);
        sim.steps_with_time(&engine, 10, "the face to be lost", || {
            heard.lock().unwrap().len() >= 2
        });
        let _router = sim.stand_in(CatchAll::None);
        sim.steps_with_time(&engine, 10, "the link to be dialled again", || {
            heard.lock().unwrap().len() >= 3
        });
        assert_eq!(
            *heard.lock().unwrap(),
            [
                Heard::TokenGone { get_open: true },
                Heard::Down { get_open: false },
                Heard::Up { replays },
            ]
        );
        sim.reads_until(&engine, "CONTROL: the replay after the face", || {
            engine.takes.replay_holds.load(Ordering::SeqCst) > replays
        });
        wz_capi_port::SessionDrive::close(&*engine);
    });
}

/// A watcher is told of a face that comes up, and of the same face as it goes, with what its link
/// said beyond its row, as the snapshot of the standing face says it: the band and the class the
/// dialled endpoint stated. CONTROL: the standing face's snapshot says them. Turned red by a
/// snapshot gathered of the rows alone, or a place that lets go of them before the loss is told.
#[cfg(all(
    feature = "told-link-facts",
    feature = "session-extqos",
    feature = "push",
    feature = "listen"
))]
#[test]
fn a_watcher_is_told_what_the_link_of_the_face_said() {
    use super::transport_mode::{dialler, listener};
    fn qos() -> crate::tests::Stated {
        super::client_config().with(|config| CoopConfig {
            transport_mode: Some(crate::SessionTransport::Qos),
            ..config
        })
    }
    type Said = (FaceEventKind, Option<(u8, u8)>, Option<bool>);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listening, endpoint) = listener(&sim, qos());
        let told: Arc<Mutex<Vec<Said>>> = Arc::default();
        let into = told.clone();
        listening
            .watch_faces(wz_session_core::face::FaceEventSink::of_arc(Arc::new(
                move |kind: FaceEventKind, face: &FaceSnapshot| {
                    let link = &face.links[0];
                    into.lock()
                        .unwrap()
                        .push((kind, link.priorities, link.reliable));
                },
            )))
            .expect("an open session watches its faces");
        let client = dialler(
            &sim,
            &listening,
            &format!("{endpoint}?prio=1-7;rel=1"),
            qos(),
        );
        sim.turns_until("the face to be told", || !told.lock().unwrap().is_empty());
        let said = (Some((1, 7)), Some(true));
        let standing = listening.face_snapshots();
        let link = &standing[0].links[0];
        assert_eq!((link.priorities, link.reliable), said, "CONTROL");
        wz_capi_port::SessionDrive::close(&*client);
        sim.turns_until("the loss to be told", || told.lock().unwrap().len() >= 2);
        assert_eq!(
            *told.lock().unwrap(),
            [
                (FaceEventKind::Up, said.0, said.1),
                (FaceEventKind::Down, said.0, said.1)
            ]
        );
    });
}

/// The listing of the faces says what a link said beyond its row while a send holds the link's place,
/// as it says it with the place free: the band and the class the dialled endpoint stated. CONTROL: the
/// listing made with the place free. Turned red by a listing that asks the link itself, which its
/// place's holder keeps from answering, so neither the band nor the class is told.
#[cfg(all(
    feature = "threads",
    feature = "told-link-facts",
    feature = "session-extqos",
    feature = "push",
    feature = "listen",
    debug_assertions,
    any(wz_face_places, all(feature = "interest-answer", wz_place_waits))
))]
#[test]
fn the_faces_are_listed_whole_beside_a_send_on_a_link() {
    use super::transport_mode::{dialler, listener};
    fn qos() -> crate::tests::Stated {
        super::client_config().with(|config| CoopConfig {
            transport_mode: Some(crate::SessionTransport::Qos),
            ..config
        })
    }
    let listed = |faces: Vec<FaceSnapshot>| {
        let [face] = faces.as_slice() else {
            panic!("one client, one face: {faces:?}");
        };
        (face.links[0].priorities, face.links[0].reliable)
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listening, endpoint) = listener(&sim, qos());
        let _client = dialler(
            &sim,
            &listening,
            &format!("{endpoint}?prio=1-7;rel=1"),
            qos(),
        );
        let said = (Some((1, 7)), Some(true));
        assert_eq!(listed(listening.face_snapshots()), said, "CONTROL");
        let beside = (0..crate::arena::MAX_FACE_SETS)
            .find_map(|at| listening.holding_the_send_place_of(at, || listening.face_snapshots()))
            .expect("the client's face holds a link");
        assert_eq!(listed(beside), said);
    });
}

/// Walking the faces a row at a time allocates nothing: a row and the texts it names are copied
/// out in place under the session's lock, and handed out whole. Turned red by a walk that
/// builds the face's snapshot or a list of them, which the control below shows allocates.
#[test]
fn walking_the_faces_a_row_at_a_time_allocates_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        assert!(
            engine.face_link_at(0).is_some(),
            "the session stands on a face"
        );
        let mut rows = 0;
        let allocations = super::redial_heap::counted(|| {
            while let Some(row) = engine.face_link_at(rows) {
                core::hint::black_box(&row);
                rows += 1;
            }
        });
        assert_eq!(rows, 1, "one link, one row");
        assert_eq!(allocations, 0, "the walk allocates nothing");
        let snapshots = super::redial_heap::counted(|| {
            core::hint::black_box(engine.face_snapshots());
        });
        assert!(snapshots > 0, "a snapshot of the same face allocates");
    });
}

/// A face's change is told by the look that made it, before the read hands out any record it reads
/// after the change: a listener holding two clients' faces is told the first's departure before the
/// sample the second pushed, which the same read reads after it, the first face's row lying ahead
/// of the second's: the Close and the sample both wait at the listener's ends before it reads
/// again, and one turn of the world, a read of the listener's, tells both. The CONTROL is each
/// face's arrival, told as it came. Turned red by a change left to a hand-out at the end of the
/// read's pass, which tells it after the sample, by a departure left to the read after the one
/// that read the Close, or by a read with no read task that claims one face a pass as a team's
/// does (`Session::team_follows`), which reads the second face first.
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn a_face_change_is_told_before_the_records_that_follow_it() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_capi_port::{SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::WhatAmI;
    const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);
    const FIRST_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
    const SECOND_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = sim.open_handed(
            SESSION_HOST,
            super::client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{LISTENER_AT}")]),
        );
        let told: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let into = told.clone();
        listener
            .watch_faces(wz_session_core::face::FaceEventSink::of_arc(Arc::new(
                move |kind: FaceEventKind, face: &FaceSnapshot| {
                    into.lock().unwrap().push(if !kind.of_face() {
                        "a link of a face"
                    } else if kind.is_arrival() {
                        "up"
                    } else if face.zid[0] == 0xc1 {
                        "down"
                    } else {
                        "down of another face"
                    });
                },
            )))
            .expect("an open session watches its faces");
        let into = told.clone();
        listener
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        into.lock().unwrap().push("sample");
                    }),
                ),
            )
            .expect("the listener declares its subscriber");
        let first = sim.tcp_stand_in_dialling(FIRST_HOST, LISTENER_AT, 0xc1, WhatAmI::Client);
        sim.turns_until("the first client's face", || listener.faces_up() == 1);
        let second = sim.tcp_stand_in_dialling(SECOND_HOST, LISTENER_AT, 0xc2, WhatAmI::Client);
        sim.turns_until("the second client's face", || listener.faces_up() == 2);
        sim.turns_to_rest();
        assert_eq!(
            core::mem::take(&mut *told.lock().unwrap()),
            ["up", "up"],
            "CONTROL: each face's arrival, told as it came"
        );
        // The Close is written as it is sent, and the sample as its client is turned alone, so
        // the listener's next read finds both.
        first.send(Command::Close);
        second.push("demo/after", b"x");
        second.turn_alone();
        assert!(
            told.lock().unwrap().is_empty(),
            "CONTROL: the listener read nothing before both waited for it"
        );
        sim.turn();
        assert_eq!(
            *told.lock().unwrap(),
            ["down", "sample"],
            "the read that read both told the departure before the record read after it"
        );
        // A read with no read task has no thread of a team to leave a face to.
        #[cfg(all(wz_leaders, feature = "read-team"))]
        assert_eq!(
            listener
                .takes
                .faces_left_to_followers
                .load(std::sync::atomic::Ordering::SeqCst),
            0,
            "a read with no team left no face to a follower"
        );
    });
}

/// Whether each departure of a face the session was told said its transport was closed whole.
fn departures(engine: &EngineHold<super::sim::SimEngine>) -> Arc<Mutex<Vec<bool>>> {
    let told: Arc<Mutex<Vec<bool>>> = Arc::default();
    let into = told.clone();
    engine
        .watch_faces(wz_session_core::face::FaceEventSink::of_arc(Arc::new(
            move |kind: FaceEventKind, face: &FaceSnapshot| {
                if kind.of_face() && !kind.is_arrival() {
                    into.lock().unwrap().push(face.closed_whole);
                }
            },
        )))
        .expect("an open session watches its faces");
    told
}

/// A face the peer closes with a Close of the session departs closed whole, as upstream's
/// session closes a transport on such a Close and deletes none of its links
/// (`io/zenoh-transport/src/unicast/universal/rx.rs` @
/// `fn handle_close(&self, link: &Link, _reason: u8, session: bool) -> ZResult<()> {`). Turned red
/// by a session that takes the peer's Close of the session as a link it lost. Only a build that
/// tells the two ends apart (`transport-closed-whole`) keeps the fact. The stand-in of a build
/// whose every Close names its link alone (`close-scope-link`) closes no session whole, so that
/// build holds the link-scoped close instead (the test below).
#[cfg(all(feature = "transport-closed-whole", not(feature = "close-scope-link")))]
#[test]
fn a_face_the_peer_closes_whole_departs_closed_whole() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        let told = departures(&engine);
        router.send(Command::Close);
        sim.reads_until(&engine, "the face to go", || {
            !told.lock().unwrap().is_empty()
        });
        assert_eq!(*told.lock().unwrap(), [true]);
    });
}

/// A peer that closes its session closes its link to this one with a Close of that link alone, as
/// zenoh's transport writes each Close (`io/zenoh-transport/src/unicast/universal/transport.rs` @
/// `async fn close(&self, reason: u8) -> ZResult<()> {`), so the face departs lost with its link
/// here, which zenoh-c's link doors tell as the link's going. Turned red by a Close that names the
/// session where the link is the session's last.
#[cfg(all(
    feature = "close-scope-link",
    feature = "transport-closed-whole",
    feature = "listen"
))]
#[cfg(feature = "push")]
#[test]
fn a_face_whose_peer_closes_its_session_departs_lost_with_its_link() {
    use super::transport_mode::{dialler, listener};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, super::client_config());
        let client = dialler(&sim, &listener, &endpoint, super::client_config());
        let told: Arc<Mutex<Vec<bool>>> = Arc::default();
        let into = told.clone();
        wz_capi_port::SessionApi::watch_faces(
            &*listener,
            wz_session_core::face::FaceEventSink::of_arc(Arc::new(
                move |kind: FaceEventKind, face: &FaceSnapshot| {
                    if kind.of_face() && !kind.is_arrival() {
                        into.lock().unwrap().push(face.closed_whole);
                    }
                },
            )),
        )
        .expect("an open session watches its faces");
        drop(client);
        sim.turns_until("the listener to lose the face", || {
            !told.lock().unwrap().is_empty()
        });
        assert_eq!(*told.lock().unwrap(), [false]);
    });
}

/// In a build that does not tell the two ends apart, a face the peer closes with a Close of the
/// session departs as every face there does, lost with its link. Turned red by a build that keeps
/// the fact where its ABI does not read it.
#[cfg(not(feature = "transport-closed-whole"))]
#[test]
fn a_face_closed_whole_departs_lost_where_the_build_tells_no_close_whole() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        let told = departures(&engine);
        router.send(Command::Close);
        sim.reads_until(&engine, "the face to go", || {
            !told.lock().unwrap().is_empty()
        });
        assert_eq!(*told.lock().unwrap(), [false]);
    });
}

/// A face whose lease runs out departs lost with its link, not closed whole, as upstream deletes
/// the link whose read failed and then the transport it was the last of
/// (`io/zenoh-transport/src/unicast/universal/link.rs` @
/// `zenoh_runtime::ZRuntime::RX.spawn(async move {`). The CONTROL of the test above:
/// turned red by a session that tells every departure as closed whole.
#[test]
fn a_face_whose_lease_runs_out_departs_lost_with_its_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            lease_ms: 600,
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        let told = departures(&engine);
        router.freeze();
        sim.steps_with_time(&engine, 10, "the lease to run out", || {
            !told.lock().unwrap().is_empty()
        });
        assert_eq!(*told.lock().unwrap(), [false]);
    });
}

/// The session's own close of two faces up tells a watcher of the faces nothing, as upstream's
/// closes do: zenoh's takes its listeners of transports and links out before it closes a
/// transport (`zenoh/src/api/session.rs` @
/// `std::mem::take(&mut state.transport_events_listeners)`), and zenoh-pico's clears them before
/// its transport goes (`vendor/zenoh-pico/src/session/utils.c` @
/// `_z_connectivity_transport_listener_intmap_clear(&zn->_connectivity_transport_event_listeners);`).
/// Each face is lost and let go of after its link's close is drained, so the end writes nothing
/// on any link past what the close told, and no place of the table holds a link after. CONTROL:
/// each face stood with its link, and the watcher was told of none before the close. Turned red
/// by a close that tells a departure of a face it let go of (`FacePlane::close` after the
/// links), that writes on a link as it loses its face, or that leaves a link held.
#[cfg(feature = "listen")]
#[test]
fn the_close_of_two_faces_tells_no_watcher_writes_nothing_after_and_holds_no_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = open_to_both(&sim);
        assert_eq!(
            engine.faces_up(),
            2,
            "CONTROL: seed {seed:#x}: a face up to each"
        );
        assert_eq!(
            engine.links_held(),
            2,
            "CONTROL: seed {seed:#x}: each face holds its link"
        );
        let told: Arc<Mutex<Vec<(FaceEventKind, u8)>>> = Arc::default();
        let into = told.clone();
        engine
            .watch_faces(wz_session_core::face::FaceEventSink::of_arc(Arc::new(
                move |kind: FaceEventKind, face: &FaceSnapshot| {
                    into.lock().unwrap().push((kind, face.zid[0]));
                },
            )))
            .expect("an open session watches its faces");
        assert!(
            told.lock().unwrap().is_empty(),
            "CONTROL: seed {seed:#x}: no event before the close"
        );
        sim.turns_to_rest();
        let before = (sent(&first), sent(&second));
        wz_capi_port::SessionDrive::close(&*engine);
        sim.turns_to_rest();
        assert_eq!(*told.lock().unwrap(), Vec::new(), "seed {seed:#x}");
        assert_eq!(
            (sent(&first), sent(&second)),
            before,
            "seed {seed:#x}: nothing written past the close"
        );
        assert_eq!(engine.links_held(), 0, "seed {seed:#x}");
    });
}

/// Where the second stand-in accepts, and the node it answers as.
#[cfg(feature = "listen")]
const SECOND_AT: std::net::SocketAddr = std::net::SocketAddr::new(
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
    7447,
);
#[cfg(feature = "listen")]
const SECOND_ZID: u8 = 0xc5;

/// What a stand-in was sent that the session's close could add to: every count it keeps.
#[cfg(feature = "listen")]
fn sent(stand_in: &super::sim::StandIn) -> [usize; 6] {
    stand_in.seen(|seen| {
        [
            seen.declares,
            seen.interests,
            seen.pushes,
            seen.undeclared_subscribers.len(),
            seen.undeclared_keyexprs.len(),
            seen.subscriber_changes.len(),
        ]
    })
}

/// A peer's session of `sim` that dials both stand-ins, the first's and the second's
/// (`SECOND_AT`), each to a face of its own.
#[cfg(feature = "listen")]
fn open_to_both(sim: &Sim) -> EngineHold<super::sim::SimEngine> {
    sim.open(
        sim.config()
            .with(|config| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                dial_set: crate::DialSet::Every,
                ..asks
            })
            .dial(vec![
                format!("udp/{STAND_IN_AT}"),
                format!("udp/{SECOND_AT}"),
            ]),
    )
}

/// A read made in the window the close leaves between its drain of the links and its close of
/// the rows, the session's lock let go of, as another thread's read may be: it reads the session
/// closed, each link ended by the drain, and closes the rows itself, as the close does. The session was closed before the close took its lock, and the drain was told under it
/// (`EngineHalf::released`), so the read finds both: no loss is counted, nothing is written on
/// any link, and the close's own pass after it ends no life again. CONTROL: the read ran in the
/// window and found the session closed with both links held. Turned red by a close that tells its
/// drain only after it lets the lock go (the read leaves the links held), by a loss counted where
/// the close ended the link, by a read that writes on a link as it closes it, and by a pass of
/// the close that loses a link the read lost already.
#[cfg(feature = "listen")]
#[test]
fn a_read_between_the_drain_and_the_rows_close_ends_each_link_once_and_counts_no_loss() {
    use std::sync::atomic::Ordering::SeqCst;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = open_to_both(&sim);
        assert_eq!(
            engine.faces_up(),
            2,
            "CONTROL: seed {seed:#x}: a face up to each"
        );
        sim.turns_to_rest();
        let lost = engine.takes.links_lost_by_lives.load(SeqCst);
        let noted = engine.takes.losses_noted.load(SeqCst);
        // Whether the read failed for a closed session, and the links held before and after it.
        let window: Arc<Mutex<Option<(bool, usize, usize)>>> = Arc::default();
        let into = window.clone();
        engine
            .takes
            .close_window
            .set(Box::new(move |session: &dyn std::any::Any| {
                let session = session
                    .downcast_ref::<super::sim::SimEngine>()
                    .expect("the sim's session");
                let held = session.links_held();
                let read = wz_capi_port::SessionDrive::step_once(session, 0);
                *into.lock().unwrap() = Some((read.is_err(), held, session.links_held()));
            }));
        let before = (sent(&first), sent(&second));
        wz_capi_port::SessionDrive::close(&*engine);
        sim.turns_to_rest();
        assert_eq!(
            *window.lock().unwrap(),
            Some((true, 2, 0)),
            "seed {seed:#x}: the read found the session closed and closed both rows"
        );
        assert_eq!(
            engine.takes.links_lost_by_lives.load(SeqCst) - lost,
            2,
            "seed {seed:#x}: each face's link ended once"
        );
        assert_eq!(
            engine.takes.losses_noted.load(SeqCst),
            noted,
            "seed {seed:#x}: no loss counted"
        );
        assert_eq!(
            (sent(&first), sent(&second)),
            before,
            "seed {seed:#x}: nothing written past the close"
        );
        assert_eq!(engine.links_held(), 0, "seed {seed:#x}");
    });
}

/// A read that ended the session closes the rows before any close drained the links: it lets go of
/// what each row holds and tells no other life anything, and the close after it ends the life of
/// the link that did not bring the end, a loss of no peer's. The client ends at the loss of the
/// link it dialled, with the link of an attached face still up beside it. CONTROL: both faces
/// were up, and the read's own loss is noted. Turned red by a row closed ahead of the drain that
/// tells its life of the close (`Session::close_row` without its reading of `EngineHalf::released`),
/// which ends the attached face's link in the read and notes it as lost.
#[cfg(feature = "listen")]
#[test]
fn a_read_that_ends_the_session_leaves_the_other_links_life_to_the_close() {
    use std::sync::atomic::Ordering::SeqCst;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open(sim.config());
        engine
            .attach_face(&format!("udp/{SECOND_AT}"))
            .expect("a free face is dialled");
        sim.reads_until(&engine, "the attached face to come up", || {
            engine.faces_up() == 2
        });
        let lost = engine.takes.links_lost_by_lives.load(SeqCst);
        let noted = engine.takes.losses_noted.load(SeqCst);
        first.send(Command::Close);
        sim.reads_until(&engine, "the dialled link's end to end the session", || {
            wz_capi_port::SessionDrive::is_closed(&*engine)
        });
        let counts = || {
            (
                engine.takes.links_lost_by_lives.load(SeqCst) - lost,
                engine.takes.losses_noted.load(SeqCst) - noted,
            )
        };
        assert_eq!(counts(), (1, 1), "seed {seed:#x}: the read's own loss");
        wz_capi_port::SessionDrive::close(&*engine);
        assert_eq!(
            counts(),
            (2, 1),
            "seed {seed:#x}: the close ended the other, no loss"
        );
        assert_eq!(engine.links_held(), 0, "seed {seed:#x}: no link is held");
    });
}

/// A close made while a reader sits in the reader's seat cannot close the rows there: the reader
/// closes them as it stands up (`Session::hand_over_close`), before anything drops the session,
/// by the one body the close's own pass runs. The reader's sitting is one turn of the test's own
/// thread: the seat is taken, the close made, and the seat stood up from, in that order, as a
/// reader of another thread would. CONTROL: the close found the seat taken and left both links
/// held. Turned red by a stand-up that reads nothing of the close
/// (the rows wait for the engine's drop), and by a hand-over that counts a loss or ends a link
/// twice.
#[cfg(all(feature = "listen", feature = "threads"))]
#[test]
fn a_close_that_finds_the_seat_taken_leaves_the_rows_to_the_reader_as_it_stands_up() {
    use std::sync::atomic::Ordering::SeqCst;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = open_to_both(&sim);
        assert_eq!(
            engine.faces_up(),
            2,
            "CONTROL: seed {seed:#x}: a face up to each"
        );
        sim.turns_to_rest();
        let lost = engine.takes.links_lost_by_lives.load(SeqCst);
        let noted = engine.takes.losses_noted.load(SeqCst);
        let before = (sent(&first), sent(&second));
        let held_after_the_close = engine.sit_as_reader(|| {
            wz_capi_port::SessionDrive::close(&*engine);
            engine.links_held()
        });
        assert_eq!(
            held_after_the_close, 2,
            "CONTROL: seed {seed:#x}: the close found the seat taken and left the rows"
        );
        assert_eq!(
            engine.links_held(),
            0,
            "seed {seed:#x}: the reader closed the rows as it stood up"
        );
        assert_eq!(
            engine.takes.links_lost_by_lives.load(SeqCst) - lost,
            2,
            "seed {seed:#x}: each face's link ended once"
        );
        assert_eq!(
            engine.takes.losses_noted.load(SeqCst),
            noted,
            "seed {seed:#x}: no loss counted"
        );
        sim.turns_to_rest();
        assert_eq!(
            (sent(&first), sent(&second)),
            before,
            "seed {seed:#x}: nothing written past the close"
        );
    });
}

/// What the checker searches of a close (`wz_host_sync::model`), every schedule of its threads.
#[cfg(all(feature = "listen", feature = "threads", feature = "model"))]
mod searches {
    use super::super::sim::every_schedule;
    use super::{Arc, CatchAll};
    use wz_host_sync::{model::scope, Parker};

    /// A close beside the stand-up of the reader in the seat lets the links go by one of the two,
    /// whatever their order: the close finds the seat free, or the reader finds the session closed
    /// (`Session::hand_over_close`). The reader is let go on by a thread the close does not order, so
    /// every stale read the memory model allows it is searched. CONTROL: the session held its link
    /// before. Turned red by either fence of the two left out (`Session::let_go_link`,
    /// `seat::Seated`'s stand-up).
    #[test]
    fn a_close_beside_a_stand_up_lets_the_links_go_by_one_of_them() {
        every_schedule(|sim| {
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config());
            assert_eq!(engine.links_held(), 1, "CONTROL: the session's link");
            let let_on = Parker::new();
            scope(|threads| {
                let closing = engine.sit_as_reader(|| {
                    let closing = threads.spawn(|| wz_capi_port::SessionDrive::close(&*engine));
                    let letting = threads.spawn(|| let_on.unpark());
                    let_on.park();
                    letting.join();
                    closing
                });
                closing.join();
            });
            assert_eq!(engine.links_held(), 0, "the links went with the close");
        });
    }

    /// A read out of the seat that finds the session closed beside its close lets the links go, or
    /// the close does, whatever their order: the read may hold the row's slot as the close, which
    /// released the session since, tries it. The read starts as the close marked the session
    /// (`Takes::close_marked`). CONTROL: the session held its link before. Turned red by a read that
    /// looks at a row it left to the close no second time (`Session::let_go_links_released`).
    #[test]
    fn a_read_that_left_a_row_to_the_close_beside_it_looks_again() {
        every_schedule(|sim| {
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config());
            assert_eq!(engine.links_held(), 1, "CONTROL: the session's link");
            let marked = std::sync::Arc::new(Parker::new());
            let marks = marked.clone();
            engine
                .takes
                .close_marked
                .set(Box::new(move |_| marks.unpark()));
            scope(|threads| {
                let closing = threads.spawn(|| wz_capi_port::SessionDrive::close(&*engine));
                marked.park();
                engine.let_go_links_released();
                closing.join();
            });
            assert_eq!(engine.links_held(), 0, "the links went with one of the two");
        });
    }

    /// Each of two closes of one session, made on two threads, returns with the session released, its
    /// links' closes written, whichever began first: the other waits for the one under way
    /// (`Session::close_again`). The links are let go of once both returned, by the one that found
    /// the seat free, and a close after them finds nothing left. CONTROL: the session held its link
    /// before. Turned red by a second close that returns while the first is under way, or by a pair
    /// that leaves the session short of its end (`Standing::OVER`).
    #[test]
    fn a_close_beside_a_close_returns_with_the_session_released() {
        every_schedule(|sim| {
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config());
            assert_eq!(engine.links_held(), 1, "CONTROL: the session's link");
            let closes = || {
                wz_capi_port::SessionDrive::close(&*engine);
                engine.is_released()
            };
            let released = scope(|threads| {
                let beside = threads.spawn(closes);
                let here = closes();
                (here, beside.join())
            });
            assert_eq!(released, (true, true), "the session as each close returned");
            assert_eq!(engine.links_held(), 0, "the links went with one of the two");
            let ran = || (engine.takes.closes_run).load(std::sync::atomic::Ordering::SeqCst);
            let before = ran();
            wz_capi_port::SessionDrive::close(&*engine);
            assert_eq!(ran(), before, "a close of a session that is over");
        });
    }

    /// A reader that stands up while the close, on another thread, is between its mark and its drain
    /// of the links leaves no link behind, whatever the schedule from there: the close holds in that
    /// window until the reader is let go on, so one switch of threads reaches a close that tries the
    /// seat at any step of the reader's stand-up, within the search's bound and not by its samples.
    /// Turned red by a hand-over that asks the session closed alone (`Session::hand_over_close`).
    #[test]
    fn a_reader_that_stands_up_before_the_drain_hides_no_link_from_the_close() {
        every_schedule(|sim| {
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config());
            assert_eq!(engine.links_held(), 1, "CONTROL: the session's link");
            let (marked, stands) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
            let (at_mark, at_stand) = (Arc::clone(&marked), Arc::clone(&stands));
            engine.takes.close_marked.set(Box::new(move |_| {
                at_mark.unpark();
                at_stand.park();
            }));
            scope(|threads| {
                let closing = engine.sit_as_reader(|| {
                    let closing = threads.spawn(|| wz_capi_port::SessionDrive::close(&*engine));
                    marked.park();
                    stands.unpark();
                    closing
                });
                closing.join();
            });
            assert_eq!(engine.links_held(), 0, "the links went with the close");
        });
    }
}

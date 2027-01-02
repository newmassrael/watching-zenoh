// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session says of each of its links beside its row (`wz_capi_port::SessionApi::face_link_facts_at`):
//! the end that opened it, as its establishment said, and whether both ends told each other their
//! declarations. The two ends are the engine itself over a stream of the simulated world
//! (`tests::sim`), a listener and a session that dials it, each handed to the world, under each
//! seed of its list. The frames a link did not write, read while a read task steps the link on a
//! thread of its own, are `tests::link_facts_host`'s.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{LinkFacts, LinkRole};
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, IpEngine, Sim, SESSION_HOST};
use super::{client_config, config_zid};
#[cfg(feature = "declare")]
use crate::engine::BetweenLetGoes;
use crate::CoopConfig;

/// Where the listener takes its peers.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host the dialling session opens its link from.
const DIALLER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The config of a peer of the world that listens at [`LISTENER_AT`] and dials nothing. `tune`
/// states what a test changes.
fn listener_config(tune: impl FnOnce(&mut crate::tests::Stated)) -> crate::tests::Stated {
    let mut config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa1),
            ..asks
        })
        .listen(vec![format!("tcp/{LISTENER_AT}")]);
    tune(&mut config);
    config
}

/// A peer of the world that listens at [`LISTENER_AT`] and dials nothing, handed to the world.
fn listening(sim: &Sim, tune: impl FnOnce(&mut crate::tests::Stated)) -> HandedSession {
    sim.open_handed(SESSION_HOST, listener_config(tune))
}

/// A session of the world that dials the listener as zid `id`, a client unless `tune` says
/// otherwise.
fn dialling(sim: &Sim, id: u8, tune: impl FnOnce(&mut crate::tests::Stated)) -> HandedSession {
    let mut config = client_config()
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(id),
            ..asks
        })
        .dial(vec![format!("tcp/{LISTENER_AT}")]);
    tune(&mut config);
    sim.open_handed(DIALLER_HOST, config)
}

/// What `side` says of its one link.
fn facts(side: &IpEngine) -> Option<LinkFacts> {
    side.face_link_facts_at(0).map(|(_, _, facts)| facts)
}

fn synced(side: &IpEngine) -> bool {
    facts(side).is_some_and(|facts| facts.declarations_synced)
}

/// The listener reads the link it took as accepted and the client its own as dialled, each beside
/// the row the connectivity walk reads at the same cursor, and both read synced once each told the
/// other what it held: a peer and a client end their declarations with no Final. Turned red by a
/// role read from the face's place rather than the establishment, or by a sync that waits for a
/// Final the client is never sent, or by a link whose messages lost are not read.
#[test]
fn each_end_of_a_link_says_which_side_opened_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = listening(&sim, |_| {});
        let client = dialling(&sim, 0xc1, |_| {});
        sim.turns_until("both ends to read their link synced", || {
            synced(&listener) && synced(&client)
        });
        assert_eq!(
            facts(&listener).map(|facts| facts.role),
            Some(LinkRole::Accepted),
            "seed {seed:#x}"
        );
        assert_eq!(
            facts(&client).map(|facts| facts.role),
            Some(LinkRole::Dialled),
            "seed {seed:#x}"
        );
        assert_eq!(
            listener.face_link_facts_at(0).map(|(row, _, _)| row),
            listener.face_link_at(0).map(|(row, _)| row),
            "seed {seed:#x}: the facts ride beside the row the walk reads"
        );
        assert_eq!(
            [&listener, &client].map(|side| facts(side).and_then(|f| f.messages_lost_this_life)),
            [Some(0), Some(0)],
            "seed {seed:#x}: each link's messages lost counted, none lost"
        );
        assert_eq!(
            [&listener, &client].map(|side| facts(side).and_then(|f| f.messages_lost_every_life)),
            [Some(0), Some(0)],
            "seed {seed:#x}: and over each face's lives, none lost"
        );
        assert!(
            listener.face_link_facts_at(1).is_none(),
            "seed {seed:#x}: one link"
        );
    });
}

/// A count of the session's links is let go of as the read it is: the session is free after it, its
/// key arena marked let go, and what the last writing let-go left stands. Turned red by a
/// `CoreGuard::let_go_read` that keeps the lock or the arena's mark (the second count waits, or the
/// hold after it fails its take).
#[test]
fn a_count_of_the_links_lets_the_session_go_and_writes_nothing() {
    use wz_capi_port::SessionApi;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = listening(&sim, |_| {});
        let client = dialling(&sim, 0xc1, |_| {});
        sim.turns_until("both ends to read their link synced", || {
            synced(&listener) && synced(&client)
        });
        for (side, up) in [(&listener, (0, 1)), (&client, (1, 0))] {
            let first = SessionApi::session_link_counts(&**side);
            assert_eq!((first.dialled, first.accepted), up, "seed {seed:#x}");
            assert_eq!(SessionApi::session_link_counts(&**side), first);
            #[cfg(feature = "declare")]
            assert_eq!(side.let_goes_written(BetweenLetGoes::Nothing), 0);
        }
    });
}

/// A hold let go of as a read that asked the next let-go to publish is caught. Turned red by the
/// check of what such a hold moved missing (`CoreGuard::let_go_read`).
#[test]
#[should_panic(expected = "let go of as a read moved")]
fn a_read_that_asks_for_a_publish_is_caught() {
    let sim = Sim::new(0x5eed_1e71);
    let listener = listening(&sim, |_| {});
    listener.republish_in_a_read();
}

/// The listener counts each link that came up and went, once a client's link goes and again when
/// another comes and goes, with no watcher of its faces set, and of them those whose peer it was
/// telling its declarations where the build tells the detail of a loss, which a build without it
/// says it does not keep. The CONTROL is the count with the first link up, which no link's going moved
/// yet. Turned red by a count kept only where a watcher is told, or one a link's life resets.
#[cfg(feature = "session-counts")]
#[test]
fn links_lost_count_each_link_that_came_up_and_went() {
    use wz_capi_port::{SessionApi, SessionDrive};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = listening(&sim, |_| {});
        let counts = || SessionApi::session_counts(&*listener).expect("an open session");
        let lost = || counts().links_lost;
        let declared = || counts().declared_links_lost;
        for (life, id) in [(1, 0xc1), (2, 0xc3)] {
            let client = dialling(&sim, id, |_| {});
            sim.turns_until("the client's link to come up", || {
                synced(&listener) && synced(&client)
            });
            assert_eq!(
                lost(),
                life - 1,
                "CONTROL, seed {seed:#x}: the link up counts no loss"
            );
            SessionDrive::close(&*client);
            sim.turns_until("the listener to lose the link", || {
                facts(&listener).is_none()
            });
            assert_eq!(lost(), life, "seed {seed:#x}: life {life}");
            assert_eq!(
                declared(),
                if cfg!(feature = "link-loss-detail") {
                    life
                } else {
                    wz_capi_port::SessionCounts::UNREAD
                },
                "seed {seed:#x}: life {life}, whose peer was told the declarations"
            );
        }
    });
}

/// A link is counted lost by the read that has it gone from the session's links, whatever is left
/// of it to end: at no turn of the world does the listener, reading its counts, its links and its
/// counts again as the header tells a program to, read neither the link nor its loss. Its
/// peer hangs, its stream full, behind a batch no message begins, which has the listener close the
/// session of the link: its Close finds no room, and the stream is let go of later. The CONTROL is
/// that the stream was held past the link's going. Turned red by a loss counted as the link's
/// stream is let go of (`FaceLinks::note_link_lost`) and not as its session is seen to end
/// (`Ending::end_closed_facts`).
#[cfg(all(feature = "push", feature = "session-counts"))]
#[test]
fn a_link_gone_from_the_counts_is_counted_lost_by_the_same_read() {
    use core::sync::atomic::Ordering;

    use wz_capi_port::SessionApi;

    /// How far the clock goes on after each turn: a part of the wait for the stream's end.
    const STEP_MS: u64 = 50;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = listening(&sim, |_| {});
        let accepted = || SessionApi::session_link_counts(&*listener).accepted;
        let lost = || {
            SessionApi::session_counts(&*listener)
                .expect("an open session")
                .links_lost
        };
        let peer = sim.tcp_stand_in_dialling(DIALLER_HOST, LISTENER_AT, 0xc1, WhatAmI::Client);
        sim.turns_until("the peer's link to come up", || accepted() == 1);
        assert_eq!(lost(), 0, "CONTROL, seed {seed:#x}");
        let at = sim
            .dialled_from(DIALLER_HOST, LISTENER_AT)
            .expect("the peer dialled the listener");
        peer.freeze();
        sim.withhold_room(at);
        // A batch no message of the wire begins.
        sim.write_into(LISTENER_AT, &[1, 0, 0xff]);
        let let_go = || listener.takes.losses_noted.load(Ordering::SeqCst) == 1;
        let mut held = 0;
        sim.turns_with_time(STEP_MS, "the listener to let the link go", || {
            let (before, up, after) = (lost(), accepted(), lost());
            assert_eq!(before, after, "seed {seed:#x}: nothing moved between");
            assert_eq!(
                up as u64 + after,
                1,
                "seed {seed:#x}: {up} up, {after} lost"
            );
            held += usize::from(up == 0 && !let_go());
            let_go()
        });
        assert_ne!(
            held, 0,
            "CONTROL, seed {seed:#x}: the stream outlived the link"
        );
        assert_eq!(lost(), 1, "seed {seed:#x}: counted once");
    });
}

/// A link lost before a turn of the session's declarations was made over it is counted among the
/// links lost and not among those whose peer was being told: the mark is off as the link comes up
/// and on once its first turn was made, the session holding no declaration at all, and the loss
/// reads it. The CONTROL is the first link, marked, which both counts take. No turn of the world
/// leaves a moment between the two for a loss, so the second link is put back to it. Turned red by
/// a mark set as the handshake ends, or only where a declaration was sent, or a loss that counts
/// every link.
#[cfg(all(feature = "session-counts", feature = "link-loss-detail"))]
#[test]
fn declared_links_lost_are_those_whose_peer_was_being_told() {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{SessionApi, SessionDrive};

    use crate::EngineHold;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = sim.open_ip_on(SESSION_HOST, listener_config(|_| {}));
        let session = EngineHold::downgrade(&engine);
        let listener = sim.hand(engine);
        let lost = || {
            let counts = SessionApi::session_counts(&*listener).expect("an open session");
            (counts.links_lost, counts.declared_links_lost)
        };
        assert_eq!(lost(), (0, 0), "seed {seed:#x}");
        let first = dialling(&sim, 0xc1, |_| {});
        sim.turns_until("the first link to come up", || {
            synced(&listener) && synced(&first)
        });
        SessionDrive::close(&*first);
        sim.turns_until("the listener to lose the first link", || {
            facts(&listener).is_none()
        });
        assert_eq!(
            lost(),
            (1, 1),
            "CONTROL, seed {seed:#x}: a link told the session's declarations"
        );
        let at_once = Arc::new(Mutex::new(None));
        listener.takes.after_bring_up.set(Box::new({
            let at_once = at_once.clone();
            move || {
                let read = session.upgrade().and_then(|it| it.declared_to_peer());
                *at_once.lock().expect("no reader panicked") = read;
            }
        }));
        let second = dialling(&sim, 0xc3, |_| {});
        sim.turns_until("a turn over the second link", || {
            listener.declared_to_peer() == Some(true)
        });
        assert_eq!(
            *at_once.lock().expect("no reader panicked"),
            Some(false),
            "seed {seed:#x}: up, and no turn made over it yet"
        );
        listener.forget_declared_to();
        SessionDrive::close(&*second);
        sim.turns_until("the listener to lose the second link", || {
            facts(&listener).is_none()
        });
        assert_eq!(lost(), (2, 1), "seed {seed:#x}");
    });
}

/// A client knows that one queryable alone of its peer answers a get where the peer ended its initial
/// declarations and one of them meets the key: one declared after that end counts as one before it, two on
/// one key are two, and one alone is left as the other is undeclared. The CONTROLS know it of no peer that
/// sent no end, nor of another node, and a peer, which a node may tell two as one, knows it of none. Turned
/// red by a peer taken at its word before it ended, or by queryables counted by their keys
/// (`Session::one_answers`).
#[cfg(all(
    feature = "advanced",
    feature = "query",
    feature = "queryable",
    feature = "declare"
))]
#[test]
fn a_client_knows_the_one_queryable_that_answers_of_a_peer_that_ended_its_declarations() {
    use wz_capi_port::{ListenerAsk, SessionApi, WireKey};
    use wz_session_core::locality::Locality;
    const CACHE: &str = "demo/a/@adv/pub/a1a1a1a1/uhlc/_";
    const HISTORY: &str = "demo/a/@adv/**";

    let caches = |listener: &HandedSession, key| {
        let sink = crate::tests::answering(listener.holder(), |_query, _out| {});
        listener
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                ListenerAsk::queryable(Locality::Any, false, false, sink),
            )
            .expect("a row is free")
            .id
    };
    for (whatami, ends) in [
        (WhatAmI::Client, true),
        (WhatAmI::Client, false),
        (WhatAmI::Peer, true),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let listener = listening(&sim, |config| {
                config.initial_final = match ends {
                    true => crate::InitialFinal::BESIDE_THE_FIRST_TRANSPORT,
                    false => crate::InitialFinal::NO_LINK,
                };
            });
            caches(&listener, "demo/other/@adv/pub/a1a1a1a1/uhlc/_");
            let dialler = dialling(&sim, 0xc1, |config| config.whatami = whatami);
            let says = |node: u8, expected: bool, when: &str| {
                sim.turns_to_rest();
                let node = config_zid(node).expect("a zid of the world");
                assert_eq!(
                    SessionApi::one_answers(&*dialler, node.as_slice(), HISTORY),
                    expected && ends && whatami == WhatAmI::Client,
                    "seed {seed:#x}, {whatami:?}, ends {ends}: {when}"
                );
            };
            says(0xa1, false, "none on the key");
            let first = caches(&listener, CACHE);
            says(0xa1, true, "one, declared after the end");
            says(0xa2, false, "of another node");
            caches(&listener, CACHE);
            says(0xa1, false, "two on one key");
            listener.undeclare_entity(first);
            says(0xa1, true, "one of them gone");
        });
    }
}

/// Word of what a node declared may still be on its way where the node's own link has not ended it, whatever
/// the link of another has: a peer's until its end, and to a client, whom no end may be sent, where the link
/// came up since the asker looked. A router's word is never waited for. Turned red by a node held for
/// another's link, or by a client that waits for none (`Session::may_declare`).
#[cfg(all(feature = "advanced", feature = "query"))]
#[test]
fn a_node_may_declare_until_its_own_link_ended_it() {
    use wz_capi_port::SessionApi;
    use WhatAmI::{Client, Peer, Router};
    for (whatami, of, ends, may) in [
        (Peer, Peer, false, true),
        (Peer, Peer, true, false),
        (Client, Peer, false, true),
        (Client, Peer, true, false),
        (Client, Router, false, false),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let listener = listening(&sim, |config| {
                config.whatami = of;
                config.initial_final = match ends {
                    true => crate::InitialFinal::BESIDE_THE_FIRST_TRANSPORT,
                    false => crate::InitialFinal::NO_LINK,
                };
            });
            let dialler = dialling(&sim, 0xc1, |config| config.whatami = whatami);
            sim.turns_to_rest();
            let declares = |node: u8, since: u64| {
                let node = config_zid(node).expect("a zid of the world");
                SessionApi::may_declare(&*dialler, node.as_slice(), since)
            };
            let now = SessionApi::links_moved(&*dialler);
            let case = format!("seed {seed:#x}, {whatami:?} of {of:?}, ends {ends}");
            assert_eq!(declares(0xa1, 0), may, "{case}: its link came since");
            let still = may && whatami == Peer;
            assert_eq!(declares(0xa1, now), still, "{case}: none came since");
            assert_eq!(declares(0xa2, now), still, "{case}: a node no link reaches");
            drop(listener);
        });
    }
    a_node_may_declare_until_its_link_to_a_listener_ended_it(|_| ());
}

/// As above, of a session that routes its links, whose router hears the end. Turned red by an end read off
/// the session's own record of a face its router holds.
#[cfg(all(feature = "router", feature = "advanced", feature = "query"))]
#[test]
fn a_routing_listener_knows_a_node_may_declare_until_its_own_link_ended_it() {
    a_node_may_declare_until_its_link_to_a_listener_ended_it(|listener| {
        listener.route_faces();
    });
}

/// What a listener made ready by `readies` says of two peers that dialled it, one of which told all.
#[cfg(all(feature = "advanced", feature = "query"))]
fn a_node_may_declare_until_its_link_to_a_listener_ended_it(readies: fn(&HandedSession)) {
    use wz_capi_port::SessionApi;
    use WhatAmI::Peer;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = listening(&sim, |config| config.max_faces = 2);
        readies(&listener);
        let _dialled = [(0xc1, true), (0xc2, false)].map(|(id, ends)| {
            dialling(&sim, id, |config| {
                config.whatami = Peer;
                config.initial_final = match ends {
                    true => crate::InitialFinal::EVERY_PEER_LINK,
                    false => crate::InitialFinal::NO_LINK,
                };
            })
        });
        sim.turns_to_rest();
        for (node, may) in [(0xc1, false), (0xc2, true), (0xc3, true)] {
            let node = config_zid(node).expect("a zid of the world");
            let declares = SessionApi::may_declare(&*listener, node.as_slice(), 0);
            assert_eq!(declares, may, "seed {seed:#x}: {node:?}");
        }
    });
}

/// A token another node told stands until it is taken back or the link it was told over is lost, and is
/// found by every key that meets its own. Turned red by a token read where the session does not hold it, or
/// by one of a link that is gone (`Session::token_stands`).
#[cfg(all(
    feature = "advanced",
    feature = "query",
    feature = "liveliness",
    feature = "declare"
))]
#[test]
fn a_token_stands_until_it_is_taken_back_or_its_link_is_lost() {
    a_token_stands_while_it_is_told(|_| {});
}

/// As above, of a session that routes its links, whose router holds what they tell.
#[cfg(all(
    feature = "router",
    feature = "advanced",
    feature = "query",
    feature = "liveliness",
    feature = "declare"
))]
#[test]
fn a_routing_listener_holds_a_token_until_it_is_taken_back_or_its_link_is_lost() {
    a_token_stands_while_it_is_told(|listener| {
        listener.route_faces();
    });
}

/// What a listener made ready by `readies` says of a token one client tells it and takes back.
#[cfg(all(
    feature = "advanced",
    feature = "query",
    feature = "liveliness",
    feature = "declare"
))]
fn a_token_stands_while_it_is_told(readies: fn(&HandedSession)) {
    use super::Command;
    use wz_capi_port::SessionApi;

    each_seed(|seed| {
        let case = format!("seed {seed:#x}");
        let sim = Sim::new(seed);
        let listener = listening(&sim, |_| {});
        readies(&listener);
        let node = sim.tcp_stand_in_dialling(DIALLER_HOST, LISTENER_AT, 0x03, WhatAmI::Client);
        sim.turns_to_rest();
        let stands = |keyexpr| SessionApi::token_stands(&*listener, keyexpr);
        let of_node = || stands("demo/**/@adv/*/3030303/**");
        assert!(!of_node(), "CONTROL, {case}");
        node.send(Command::DeclareToken(
            1,
            "demo/data/@adv/pub/3030303/uhlc/_",
        ));
        node.send(Command::DeclareToken(2, "demo/other"));
        sim.turns_to_rest();
        assert!(of_node() && stands("demo/other"), "{case}");
        assert!(!stands("demo/data/@adv/*/2/**"), "{case}: another node's");
        node.send(Command::UndeclareToken(1));
        sim.turns_to_rest();
        assert!(!of_node() && stands("demo/other"), "{case}: taken back");
        node.send(Command::Close);
        sim.turns_to_rest();
        assert!(!stands("demo/other"), "{case}: its link lost");
    });
}

/// A subscriber of late publishers on `demo/data` of `listener`, and the first byte of each value it is
/// handed.
#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness",
    feature = "push",
    feature = "declare"
))]
fn detects(
    listener: &HandedSession,
) -> (
    wz_ext_pubsub::advanced_subscriber::EngineSubscriber<crate::EngineHold<IpEngine>>,
    std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
) {
    use wz_ext_pubsub::advanced_subscriber::{
        AdvancedSubscriberOptions, EngineSubscriber, HistoryConfig,
    };
    let handed = std::sync::Arc::<std::sync::Mutex<Vec<u8>>>::default();
    let into = handed.clone();
    let subscriber = EngineSubscriber::declare(
        listener.holder(),
        "demo/data",
        AdvancedSubscriberOptions::default()
            .with_history(HistoryConfig::new().detect_late_publishers()),
        move |sample| {
            let value = sample.with_view(|view| view.payload[0]);
            into.lock().unwrap().push(value);
        },
    )
    .expect("the subscriber declares");
    (subscriber, handed)
}

/// The first value of a peer still telling what it declares waits for the peer's cache where the session
/// that stamped it is known by what came over another's link. Turned red by a wait for the history of a
/// session that is new alone, past which the older one is late.
#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness",
    feature = "push",
    feature = "declare"
))]
#[test]
fn a_value_stamped_by_a_session_heard_over_another_link_waits_for_its_own_peers_cache() {
    a_stamped_value_waits_for_its_own_peers_cache(|_| ());
}

/// As above, of a session that routes its links. Turned red by a router that states no link its peer
/// may still tell over.
#[cfg(all(
    feature = "router",
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness",
    feature = "push",
    feature = "declare"
))]
#[test]
fn a_routing_listener_holds_a_stamped_value_for_its_own_peers_cache() {
    a_stamped_value_waits_for_its_own_peers_cache(|listener| {
        listener.route_faces();
    });
}

#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness",
    feature = "push",
    feature = "declare"
))]
fn a_stamped_value_waits_for_its_own_peers_cache(readies: fn(&HandedSession)) {
    use super::Command;

    const TOKEN: &str = "demo/data/@adv/pub/3030303/uhlc/_";

    each_seed(|seed| {
        for whatami in [WhatAmI::Peer, WhatAmI::Client] {
            let case = format!("seed {seed:#x}, {whatami:?}");
            let sim = Sim::new(seed);
            let listener = listening(&sim, |config| config.max_faces = 2);
            readies(&listener);
            let dials = |host: u8, zid, whatami| {
                let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, host));
                let node = sim.tcp_stand_in_dialling(host, LISTENER_AT, zid, whatami);
                sim.turns_to_rest();
                node
            };
            let told = dials(3, 0x04, WhatAmI::Peer);
            told.send(Command::FinishInitial);
            let (_subscriber, handed) = detects(&listener);
            sim.turns_to_rest();
            told.send(Command::PushStampedBy("demo/data", &[1], 101, 0x02));
            sim.turns_to_rest();
            assert_eq!(*handed.lock().unwrap(), [1], "CONTROL, {case}");
            let telling = dials(4, 0x03, whatami);
            telling.send(Command::HoldUnnumberedCache(TOKEN, &[2]));
            telling.send(Command::PushStampedBy("demo/data", &[3], 103, 0x02));
            telling.send(Command::DeclareToken(1, TOKEN));
            sim.turns_to_rest();
            assert_eq!(*handed.lock().unwrap(), [1, 2, 3], "{case}");
            assert_eq!(telling.seen(|s| s.queries), 1, "{case}: asked once");
        }
    });
}

/// The first value over each link of a node that told no publisher on the link before waits for its cache: it
/// may have declared one while it was away, whose token comes behind the value. Each link has it asked once,
/// however many values come over it and though a client never says that it told all. Turned red by a node
/// asked only where nothing was heard of it before, whose cached value is then late behind the live one.
#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness",
    feature = "push",
    feature = "declare",
    feature = "link-peer"
))]
#[test]
fn a_value_over_a_link_that_came_again_waits_for_the_cache_declared_while_it_was_away() {
    a_value_over_a_link_that_came_again_waits(|_| ());
}

/// As above, of a session that routes its links. Turned red by a router that states no link its peer
/// may still tell over, and by one whose sample names a link that came before.
#[cfg(all(
    feature = "router",
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness",
    feature = "push",
    feature = "declare",
    feature = "link-peer"
))]
#[test]
fn a_routing_listener_holds_a_value_over_a_link_that_came_again() {
    a_value_over_a_link_that_came_again_waits(|listener| {
        listener.route_faces();
    });
}

#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness",
    feature = "push",
    feature = "declare",
    feature = "link-peer"
))]
fn a_value_over_a_link_that_came_again_waits(readies: fn(&HandedSession)) {
    use super::Command;

    const TOKEN: &str = "demo/data/@adv/pub/3030303/uhlc/_";

    each_seed(|seed| {
        for whatami in [WhatAmI::Peer, WhatAmI::Client] {
            let case = format!("seed {seed:#x}, {whatami:?}");
            let sim = Sim::new(seed);
            let listener = listening(&sim, |_| {});
            readies(&listener);
            let (_subscriber, handed) = detects(&listener);
            sim.turns_to_rest();
            let dials = || {
                let node = sim.tcp_stand_in_dialling(DIALLER_HOST, LISTENER_AT, 0x03, whatami);
                sim.turns_to_rest();
                node
            };
            let first = dials();
            first.send(Command::PushStampedBy("demo/data", &[1], 101, 0x02));
            sim.turns_to_rest();
            assert_eq!(*handed.lock().unwrap(), [1], "CONTROL, {case}");
            first.send(Command::Close);
            sim.turns_to_rest();
            let again = dials();
            again.send(Command::HoldUnnumberedCache(TOKEN, &[2]));
            again.send(Command::PushStampedBy("demo/data", &[3], 103, 0x02));
            again.send(Command::DeclareToken(1, TOKEN));
            sim.turns_to_rest();
            assert_eq!(*handed.lock().unwrap(), [1, 2, 3], "{case}");
            let asked = again.seen(|s| s.queries);
            again.send(Command::PushStampedBy("demo/data", &[4], 104, 0x02));
            sim.turns_to_rest();
            assert_eq!(*handed.lock().unwrap(), [1, 2, 3, 4], "{case}");
            assert_eq!((asked, again.seen(|s| s.queries)), (1, 1), "{case}");
        }
    });
}

/// A value a peer sends ahead of its token, while it still tells what it declares, waits for the peer's
/// cache and no older one is lost. One of a peer that keeps no cache waits for the one answer that says so
/// and for no time, which the clock that stands still tells, and the next goes on at once. So does one whose
/// token and end are read right behind it. The CONTROL is a
/// peer that told all, whose value asks nothing. Turned red by a value that goes on past the cached one, or
/// one that waits out the get.
#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness",
    feature = "push",
    feature = "declare"
))]
#[test]
fn a_value_ahead_of_its_token_waits_for_the_cache_of_a_peer_still_telling() {
    a_value_ahead_of_its_token_waits(|_| ());
}

/// As above, of a session that routes its links. Turned red by an end of the declarations read
/// off the session's own record of a face its router holds, and by a value let go on while the router waits
/// for the answer.
#[cfg(all(
    feature = "router",
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness",
    feature = "push",
    feature = "declare"
))]
#[test]
fn a_routing_listener_holds_a_value_ahead_of_its_token() {
    a_value_ahead_of_its_token_waits(|listener| {
        listener.route_faces();
    });
}

#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness",
    feature = "push",
    feature = "declare"
))]
fn a_value_ahead_of_its_token_waits(readies: fn(&HandedSession)) {
    use super::Command;

    each_seed(|seed| {
        for (told, kept, ends, expected, asked) in [
            (false, true, false, &[2, 3, 4][..], 2),
            (false, true, true, &[2, 3, 4], 2),
            (false, false, false, &[3, 4], 2),
            (true, false, false, &[3, 4], 1),
        ] {
            let case = format!("seed {seed:#x}, told {told}, kept {kept}, ends {ends}");
            let sim = Sim::new(seed);
            let listener = listening(&sim, |_| {});
            readies(&listener);
            let peer = sim.tcp_stand_in_dialling(DIALLER_HOST, LISTENER_AT, 0x02, WhatAmI::Peer);
            sim.turns_until("the peer's link to come up", || facts(&listener).is_some());
            let (_subscriber, handed) = detects(&listener);
            sim.turns_to_rest();
            assert_eq!(peer.seen(|s| s.queries), 1, "{case}: the startup get");
            if told {
                peer.send(Command::FinishInitial);
            }
            if kept {
                peer.send(Command::HoldCache(&[2]));
            }
            let stood = sim.clock_moved_us();
            peer.send(Command::PushSequenced("demo/data", &[3], 3));
            if kept {
                peer.send(Command::DeclareToken(1, "demo/data/@adv/pub/2/7/_"));
            }
            if ends {
                // By its end, a peer has declared the cache it is asked at.
                peer.send(Command::DeclareQueryable(
                    2,
                    "demo/data/@adv/pub/2/7/_",
                    false,
                ));
                peer.send(Command::FinishInitial);
            }
            sim.turns_to_rest();
            peer.send(Command::PushSequenced("demo/data", &[4], 4));
            sim.turns_to_rest();
            assert_eq!(*handed.lock().unwrap(), expected, "{case}");
            assert_eq!(peer.seen(|s| s.queries), asked, "{case}");
            assert_eq!(sim.clock_moved_us(), stood, "{case}: no time waited out");
        }
    });
}

/// Two peers end their declarations with the `DeclareFinal` of the initial interest, so each reads
/// its link synced only once the other's arrived: a listener whose config sends none leaves the
/// dialling peer unsynced once the world rests, while the listener, which the dialler sent its
/// Final, reads synced. The CONTROL is the dialler's link standing, dialled, its own replay told.
/// Turned red by a sync that reads the session's side alone between two peers.
#[test]
fn two_peers_read_their_link_synced_only_once_the_remotes_final_arrived() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = listening(&sim, |config| {
            config.initial_final = crate::InitialFinal::NO_LINK;
        });
        let peer = dialling(&sim, 0xc2, |config| {
            config.whatami = WhatAmI::Peer;
            config.initial_final = crate::InitialFinal::EVERY_PEER_LINK;
        });
        sim.turns_until("the listener to read the dialler's Final", || {
            synced(&listener)
        });
        sim.turns_to_rest();
        let facts = facts(&peer).expect("CONTROL: the dialler's link stands");
        assert_eq!(facts.role, LinkRole::Dialled, "CONTROL, seed {seed:#x}");
        assert!(
            !facts.declarations_synced,
            "seed {seed:#x}: the listener sent no Final, so the dialler's link is not synced"
        );
    });
}

/// A listener whose router holds the dialling peer's link from its coming up reads that link
/// synced once the peer's Final arrived, which the router read: the end of the peer's initial
/// declarations is read where it is held. CONTROL: the router is made before any link, and holds
/// the one that comes. Turned red by a sync read off the session's record of a face the router
/// holds (`Session::face_link_facts_at`, `Session::count_routed`).
#[cfg(feature = "router")]
#[test]
fn a_routing_listener_reads_its_link_synced_by_the_final_its_router_read() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = listening(&sim, |_| {});
        assert_eq!(
            listener.route_faces(),
            0,
            "CONTROL: the router is made before any link"
        );
        let _peer = dialling(&sim, 0xc2, |config| {
            config.whatami = WhatAmI::Peer;
            config.initial_final = crate::InitialFinal::EVERY_PEER_LINK;
        });
        sim.turns_until("the listener to hold the link", || listener.faces_up() == 1);
        sim.turns_until(
            &format!("seed {seed:#x}: the listener to read the link synced"),
            || synced(&listener),
        );
        let counts = wz_capi_port::SessionApi::session_link_counts(&*listener);
        assert_eq!(
            (counts.accepted, counts.accepted_synced, counts.dialled),
            (1, 1, 0),
            "seed {seed:#x}: the session counts it so too"
        );
        #[cfg(feature = "link-loss-detail")]
        assert_eq!(
            listener.declared_to_peer(),
            Some(true),
            "seed {seed:#x}: handed to the router, which tells the peer for the session"
        );
    });
}

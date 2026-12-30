//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of a router of the
// cooperative engine between the nodes about it; upstream has no file of them, and none of them is
// upstream's.

//! A router of the cooperative engine and the nodes about it, whatever their roles and whichever of
//! them starts first: what they put and ask of one another through it, what its own session declares
//! and asks, which nodes its peers learn of, and the admin spaces read about it. The sessions meet in
//! the simulated world (`crate::api::sim_world`), each test under each seed of the run.

use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;

use super::heard;
use super::queries::{answering, answers};
use super::two_peers::told;
use crate::api::sim_world::{Node, World};
use crate::handlers::FifoChannelHandler;
use crate::matching::MatchingStatus;
use crate::query::{Query, QueryTarget, Queryable, Reply};
use crate::sample::Locality;

/// A node of `mode` listening on the world's locator `listens`, or nowhere, and dialling each of
/// `dials`, which states `stated` beside them, JSON5 members of a configuration or `""`.
fn node(world: &Arc<World>, mode: &str, listens: Option<u16>, dials: &[u16], stated: &str) -> Node {
    let of = |locators: &[u16]| {
        let quoted: Vec<String> = locators
            .iter()
            .map(|n| format!("{:?}", World::locator(*n)))
            .collect();
        quoted.join(",")
    };
    world.opened(
        &format!(
            r#"{{ mode: "{mode}", listen: {{ endpoints: [{}] }},
                  connect: {{ endpoints: [{}] }}, {stated} }}"#,
            of(listens.as_slice()),
            of(dials)
        ),
        mode,
    )
}

/// How many routers `session` holds a transport to.
fn routers_of(session: &crate::Session) -> usize {
    session.info().routers_zid().wait().count()
}

/// What a matching listener tells, in a channel: its callback, and the statuses it is told.
fn statuses() -> (impl Fn(MatchingStatus) + Send + Sync, Receiver<bool>) {
    let (teller, statuses) = channel();
    let teller = Mutex::new(teller);
    let tells = move |status: MatchingStatus| {
        let _ = teller.lock().unwrap().send(status.matching());
    };
    (tells, statuses)
}

/// A queryable of `session` on `key` that keeps each query it is asked and answers none.
fn keeping(session: &crate::Session, key: &str) -> (Queryable<()>, Receiver<Query>) {
    let (keeper, kept) = channel();
    let keeper = Mutex::new(keeper);
    let queryable = session
        .declare_queryable(key.to_owned())
        .callback(move |query| {
            let _ = keeper.lock().unwrap().send(query);
        })
        .wait()
        .expect("declares");
    (queryable, kept)
}

/// Whether the get `replies` belongs to is over with no reply.
fn ended_empty(replies: &FifoChannelHandler<Reply>) -> bool {
    replies.try_iter().count() == 0 && replies.is_disconnected()
}

/// Two peers that dial one router reach each other whichever of the three opens first, the world at
/// rest between the opens: a peer whose router is not there dials it again until it is, each learns
/// of the other from the router's gossip and one dials the other, and what was declared meanwhile is
/// known from then on. Each put of the one is heard once by the other, though the router holds both,
/// and each get answered once. The CONTROL is the same two listening nowhere, which hold the router
/// alone and reach each other not at all, as upstream's router passes nothing between two peers of
/// one region (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `self.region() != *src_region`).
/// Turned red by a peer that dials a router it did not find no more, by one whose declarations made
/// before its links are not told over them, or by a router that passes a put between the two.
#[test]
fn two_peers_of_a_router_reach_each_other_whichever_of_the_three_opens_first() {
    const ROUTER: usize = 0;
    const SERVES: usize = 1;
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    // The peers of the control and those that meet, in each order.
    let met_in = |seed: u64, order: [usize; 3], meets: bool| {
        let world = World::seeded(seed);
        let mut nodes = [None, None, None];
        let mut declared = None;
        for opens in order {
            let opened = if opens == ROUTER {
                node(&world, "router", Some(0), &[], "")
            } else {
                let at = u16::try_from(opens).expect("one of three");
                node(&world, "peer", meets.then_some(at), &[0], "")
            };
            if opens == SERVES {
                let (hears, received) = heard();
                let subscriber = opened
                    .declare_subscriber("lab/order/put")
                    .callback(hears)
                    .wait()
                    .expect("declares");
                let queryable = answering(&opened, "lab/order/ask", "answer");
                declared = Some((received, subscriber, queryable));
            }
            nodes[opens] = Some(opened);
            world.turns_to_rest();
        }
        let [_router, serving, asking] = nodes.map(|node| node.expect("each opened"));
        let (received, _subscriber, _queryable) = declared.expect("the serving peer opened");
        world.turns_until("the peers hold their router, and each other", || {
            [&serving, &asking].iter().all(|peer| {
                routers_of(peer) == 1
                    && peer.info().peers_zid().wait().count() == usize::from(meets)
            })
        });
        world.turns_to_rest();
        let mut asked = Vec::new();
        for put in ["one", "two"] {
            asking.put("lab/order/put", put).wait().expect("puts");
            asked.extend(answers(&world, &asking, "lab/order/ask"));
        }
        (told(&received), asked)
    };
    each_seed(|seed| {
        for order in orders {
            let (put, asked) = met_in(seed, order, true);
            assert_eq!(
                put,
                ["lab/order/put Put one", "lab/order/put Put two"],
                "{order:?}"
            );
            assert_eq!(asked, ["answer", "answer"], "{order:?}");
        }
        let apart = met_in(seed, orders[0], false);
        assert_eq!(apart, (vec![], vec![]), "CONTROL: the router alone");
    });
}

/// A router's own get is answered by the queryable of a peer that dialled it, once, and is over; one
/// on a key nobody answers is over with no answer. Turned red by a router whose session's get is
/// asked of its own entities alone, or one that waits for its timeout where nobody answers.
#[test]
fn a_routers_own_get_is_answered_by_a_peers_queryable_and_is_over() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let router = node(&world, "router", Some(0), &[], "");
        let peer = node(&world, "peer", None, &[0], "");
        let _queryable = answering(&peer, "lab/up/ask", "answer");
        world.turns_to_rest();
        assert_eq!(answers(&world, &router, "lab/up/ask"), ["answer"]);
        assert_eq!(answers(&world, &router, "lab/up/nobody"), [""; 0]);
    });
}

/// The undeclaration of a router's querier ends the get made with it and leaves the get of its
/// session under way. CONTROL: a peer's queryable keeps both queries, so both gets are under way
/// before. Turned red by an undeclaration that leaves the router's query, or one that ends every get
/// of the session.
#[test]
fn a_get_of_a_routers_querier_ends_with_the_querier_and_the_sessions_does_not() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let router = node(&world, "router", Some(0), &[], "");
        let peer = node(&world, "peer", None, &[0], "");
        let (_queryable, kept) = keeping(&peer, "lab/querier/**");
        world.turns_to_rest();
        let querier = router
            .declare_querier("lab/querier/a")
            .wait()
            .expect("declares");
        let of_querier = querier.get().wait().expect("asks");
        let of_session = router.get("lab/querier/a").wait().expect("asks");
        world.turns_to_rest();
        let queries = told(&kept);
        assert_eq!(queries.len(), 2, "CONTROL: the peer is asked twice");
        for replies in [&of_querier, &of_session] {
            assert!(matches!(replies.try_recv(), Ok(None)), "CONTROL: under way");
        }
        querier.undeclare().wait().expect("undeclares");
        world.turns_to_rest();
        assert!(ended_empty(&of_querier), "the querier's is over");
        assert!(matches!(of_session.try_recv(), Ok(None)), "still under way");
    });
}

/// A querier of one client of a router matches the queryables of another as its target says: one
/// that wants every complete answerer is told of a complete queryable that covers its key and of no
/// incomplete one, nor of a complete one of a key within its own; one that wants the best is told of
/// any that intersects its key, once, and that they are gone with the last. Turned red by a router
/// that tells a client of a queryable without its completeness, or of the first to come alone.
#[test]
fn a_querier_behind_a_router_follows_the_completeness_of_the_queryables() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let _router = node(&world, "router", Some(0), &[], "");
        let asking = node(&world, "client", None, &[0], "");
        let hosting = node(&world, "client", None, &[0], "");
        world.turns_to_rest();
        let watched = |key: &'static str, target: QueryTarget| {
            let querier = asking
                .declare_querier(key)
                .target(target)
                .wait()
                .expect("declares");
            let (tells, told) = statuses();
            let listener = querier
                .matching_listener()
                .callback(tells)
                .wait()
                .expect("a matching listener");
            (querier, listener, told)
        };
        let (_all, _all_listener, all_told) = watched("lab/cover/*", QueryTarget::AllComplete);
        let (_best, _best_listener, best_told) = watched("lab/cover/a", QueryTarget::BestMatching);
        let queryable = |key: &'static str, complete: bool| {
            let queryable = hosting
                .declare_queryable(key)
                .complete(complete)
                .callback(|_| {})
                .wait()
                .expect("declares");
            world.turns_to_rest();
            queryable
        };
        let one_key = queryable("lab/cover/a", false);
        let incomplete = queryable("lab/cover/*", false);
        let _within = queryable("lab/cover/b", true);
        assert_eq!(told(&best_told), [true], "told once of the three");
        assert_eq!(told(&all_told), [false; 0], "none is complete and covers");
        let complete = queryable("lab/cover/*", true);
        assert_eq!(told(&all_told), [true]);
        complete.undeclare().wait().expect("undeclares");
        world.turns_to_rest();
        assert_eq!(told(&all_told), [false], "the incomplete one stayed");
        incomplete.undeclare().wait().expect("undeclares");
        world.turns_to_rest();
        assert_eq!(told(&best_told), [false; 0], "the one of its key stayed");
        one_key.undeclare().wait().expect("undeclares");
        world.turns_to_rest();
        assert_eq!(told(&best_told), [false], "the last went");
    });
}

/// A router's publisher and its querier match what a peer that dialled it declares, and are told
/// once as it comes and once as it goes; its queryables are its session's own, which a querier to
/// the session counts and one to the other nodes does not. Turned red by a router whose matching
/// reads only its session's entities, or counts them for a querier to the others.
#[test]
fn a_routers_publisher_and_querier_match_what_a_peer_declares() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let router = node(&world, "router", Some(0), &[], "");
        let peer = node(&world, "peer", None, &[0], "");
        let publisher = router
            .declare_publisher("lab/match/put")
            .wait()
            .expect("declares");
        let querier = router
            .declare_querier("lab/match/ask")
            .wait()
            .expect("declares");
        let (tells, of_publisher) = statuses();
        let _publisher_told = publisher
            .matching_listener()
            .callback(tells)
            .wait()
            .expect("a matching listener");
        let (tells, of_querier) = statuses();
        let _querier_told = querier
            .matching_listener()
            .callback(tells)
            .wait()
            .expect("a matching listener");
        world.turns_to_rest();
        let matched = || {
            [
                publisher.matching_status().wait().expect("a status"),
                querier.matching_status().wait().expect("a status"),
            ]
            .map(|status| status.matching())
        };
        assert_eq!(matched(), [false, false]);
        let subscriber = peer
            .declare_subscriber("lab/match/*")
            .callback(|_| {})
            .wait()
            .expect("declares");
        world.turns_to_rest();
        assert_eq!(matched(), [true, false]);
        let queryable = answering(&peer, "lab/match/ask", "answer");
        world.turns_to_rest();
        assert_eq!(matched(), [true, true]);
        subscriber.undeclare().wait().expect("undeclares");
        queryable.undeclare().wait().expect("undeclares");
        world.turns_to_rest();
        assert_eq!(matched(), [false, false]);
        assert_eq!(told(&of_publisher), [true, false]);
        assert_eq!(told(&of_querier), [true, false]);

        let _own = answering(&router, "lab/match/own", "own");
        for (reaches, matches) in [(Locality::SessionLocal, true), (Locality::Remote, false)] {
            let querier = router
                .declare_querier("lab/match/own")
                .allowed_destination(reaches)
                .wait()
                .expect("declares");
            let status = querier.matching_status().wait().expect("a status");
            assert_eq!(status.matching(), matches, "a querier to {reaches:?}");
        }
    });
}

/// A router's subscribers and queryables tell its own puts and gets from those of a peer that
/// dialled it, by the origin each admits. Turned red by a router that hands its session's own put to
/// a subscriber of the others' or asks the session's own queryable for a peer.
#[test]
fn a_router_tells_its_own_puts_and_gets_from_a_peers() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let router = node(&world, "router", Some(0), &[], "");
        let peer = node(&world, "peer", None, &[0], "");
        let subscribed = |origin: Locality| {
            let (hears, received) = heard();
            let subscriber = router
                .declare_subscriber("lab/origin/put/*")
                .allowed_origin(origin)
                .callback(hears)
                .wait()
                .expect("declares");
            (subscriber, received)
        };
        let (_others, of_others) = subscribed(Locality::Remote);
        let (_own, of_own) = subscribed(Locality::SessionLocal);
        let _queryable = router
            .declare_queryable("lab/origin/ask")
            .allowed_origin(Locality::SessionLocal)
            .callback(|query| {
                let key = query.key_expr().clone();
                query.reply(key, "own").wait().expect("replies");
            })
            .wait()
            .expect("declares");
        world.turns_to_rest();
        router.put("lab/origin/put/own", "o").wait().expect("puts");
        peer.put("lab/origin/put/peer", "p").wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(told(&of_own), ["lab/origin/put/own Put o"]);
        assert_eq!(told(&of_others), ["lab/origin/put/peer Put p"]);
        assert_eq!(answers(&world, &router, "lab/origin/ask"), ["own"]);
        assert_eq!(answers(&world, &peer, "lab/origin/ask"), [""; 0]);
    });
}

/// A reply of a router's own queryable names it by the id its declaration was given, to the router
/// and to a peer that dialled it, and its undeclaration leaves neither answered. Turned red by a
/// router whose answer names another responder (`Session::answer_routed`).
#[test]
fn a_routers_queryable_answers_under_its_own_id_until_it_is_undeclared() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let router = node(&world, "router", Some(0), &[], "");
        let peer = node(&world, "peer", None, &[0], "");
        let queryable = answering(&router, "lab/named/ask", "answer");
        world.turns_to_rest();
        for asker in [&router, &peer] {
            let replies = asker.get("lab/named/ask").wait().expect("asks");
            world.turns_to_rest();
            let named: Vec<_> = replies.try_iter().map(|reply| reply.replier_id()).collect();
            assert_eq!(named, [Some(queryable.id())]);
        }
        queryable.undeclare().wait().expect("undeclares");
        world.turns_to_rest();
        for asker in [&router, &peer] {
            assert_eq!(answers(&world, asker, "lab/named/ask"), [""; 0]);
        }
    });
}

/// A peer and a client of one router reach each other through it, a put of each heard once by the
/// other, as the two are of two regions of the router's south. Turned red by a router that passes a
/// put between its clients alone.
#[test]
fn a_put_crosses_a_router_between_a_peer_and_a_client_each_way() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let _router = node(&world, "router", Some(0), &[], "");
        let peer = node(&world, "peer", None, &[0], "");
        let client = node(&world, "client", None, &[0], "");
        let [of_peer, of_client] = [&peer, &client].map(|session| {
            let (hears, received) = heard();
            let subscriber = session
                .declare_subscriber("lab/across/*")
                .allowed_origin(Locality::Remote)
                .callback(hears)
                .wait()
                .expect("declares");
            (subscriber, received)
        });
        world.turns_to_rest();
        peer.put("lab/across/peer", "p").wait().expect("puts");
        client.put("lab/across/client", "c").wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(told(&of_peer.1), ["lab/across/client Put c"]);
        assert_eq!(told(&of_client.1), ["lab/across/peer Put p"]);
    });
}

/// A router reports for each of its links the band and the class its dialling side stated for it,
/// and every priority for a link that stated none. Turned red by a handshake that does not carry the
/// band the endpoint states, or a report that tells every priority of each link.
#[test]
fn a_router_reports_the_band_and_the_class_a_dialling_side_stated() {
    let world = World::new();
    let router = node(&world, "router", Some(0), &[], "");
    let at = World::locator(0);
    let [named, unnamed] = ["?prio=2-5;rel=1", ""].map(|stated| {
        let dials = format!("{at}{stated}");
        world.opened(
            &format!(r#"{{ mode: "peer", connect: {{ endpoints: [{dials:?}] }} }}"#),
            "peer",
        )
    });
    world.turns_to_rest();
    let links: Vec<_> = router.info().links().wait().collect();
    let band_of = |peer: &crate::Session| {
        let of_peer: Vec<_> = links
            .iter()
            .filter(|link| link.zid() == &peer.zid())
            .map(|link| (link.priorities(), link.reliability()))
            .collect();
        of_peer
    };
    let reliable = Some(crate::qos::Reliability::Reliable);
    assert_eq!(band_of(&named), [(Some((2, 5)), reliable)]);
    assert_eq!(band_of(&unnamed), [(Some((0, 7)), reliable)]);
}

/// The band of the endpoint a node listens on is no band of a link it takes: a dialler that states a
/// wider one is taken, and its band is the link's at both ends. CONTROL: a dialler that states none
/// is taken with every priority. Turned red by a link taken that offers its listener's band, which
/// refuses the first and narrows the second.
#[test]
fn a_listeners_band_is_no_band_of_the_links_it_takes() {
    for (stated, band) in [("?prio=1-6", (1, 6)), ("", (0, 7))] {
        let world = World::new();
        let at = World::locator(0);
        let peer = |list: &str, endpoint: String| {
            let config = format!(r#"{{ mode: "peer", {list}: {{ endpoints: [{endpoint:?}] }} }}"#);
            world.opened(&config, "peer")
        };
        let listening = peer("listen", format!("{at}?prio=3-4"));
        let dialling = peer("connect", format!("{at}{stated}"));
        world.turns_to_rest();
        for end in [&listening, &dialling] {
            let bands: Vec<_> = end.info().links().wait().map(|l| l.priorities()).collect();
            assert_eq!(bands, [Some(band)], "{stated}");
        }
    }
}

/// A router that dialled another before it listened holds it once it does, and what a client of the
/// one puts reaches a client of the other over the two. Turned red by a router that dials one it did
/// not find no more.
#[test]
fn a_router_that_dialled_before_the_other_listened_joins_it_when_it_does() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let early = node(&world, "router", Some(0), &[1], "");
        let subscribing = node(&world, "client", None, &[0], "");
        let (hears, received) = heard();
        let _subscriber = subscribing
            .declare_subscriber("lab/late/router")
            .callback(hears)
            .wait()
            .expect("declares");
        world.turns_to_rest();
        assert_eq!(routers_of(&early), 0, "CONTROL: the other is not there");
        let late = node(&world, "router", Some(1), &[], "");
        let putting = node(&world, "client", None, &[1], "");
        world.turns_until("the two routers hold each other", || {
            routers_of(&early) == 1 && routers_of(&late) == 1
        });
        world.turns_to_rest();
        putting.put("lab/late/router", "over").wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(told(&received), ["lab/late/router Put over"]);
    });
}

/// A peer that keeps one peer south of it apart from the other by its zid, and listens nowhere, is a
/// gateway between the two it dials: the one's put reaches the other over it. CONTROL: a peer that
/// dials both and partitions nothing passes none. Turned red by a peer that partitions its south and
/// is no node (`CoopConfig::node`), or a node of every peer that dials two.
#[test]
fn a_peer_that_partitions_its_south_passes_a_put_between_the_two_it_dials() {
    let apart = r#"gateway: { south: [ { filters: [{ zids: ["a1b2c1"] }] },
                                       { filters: [{ modes: ["peer"] }] } ] },"#;
    each_seed(|seed| {
        for (gateway, passed) in [(apart, &["lab/passed Put over"][..]), ("", &[])] {
            let world = World::seeded(seed);
            let alone = "scouting: { gossip: { enabled: false } }";
            let putting = node(
                &world,
                "peer",
                Some(0),
                &[],
                &format!(r#"id: "a1b2c1", {alone}"#),
            );
            let taking = node(&world, "peer", Some(1), &[], alone);
            let _between = node(&world, "peer", None, &[0, 1], &format!("{gateway} {alone}"));
            let (hears, received) = heard();
            let _subscriber = taking
                .declare_subscriber("lab/passed")
                .callback(hears)
                .wait()
                .expect("declares");
            world.turns_to_rest();
            putting.put("lab/passed", "over").wait().expect("puts");
            world.turns_to_rest();
            assert_eq!(told(&received), passed, "gateway {gateway:?}");
        }
    });
}

/// The graph a peer two links from another reads of itself, whether it names the other, and whether
/// it still does once the other is gone: a router, the first peer that dials it, the second that
/// dials it too and listens, and the third that dials the second, each gossiping as `gossip` states.
/// The graph names the second peer, the CONTROL that it is read.
fn names_the_peer_two_links_away(world: &Arc<World>, gossip: &str) -> [bool; 2] {
    let stated = format!("scouting: {{ gossip: {{ {gossip} }} }}, adminspace: {{ enabled: true }}");
    let _router = node(world, "router", Some(0), &[], &stated);
    let first = node(world, "peer", None, &[0], &stated);
    let second = node(world, "peer", Some(1), &[0], &stated);
    let third = node(world, "peer", None, &[1], &stated);
    world.turns_to_rest();
    let first_zid = first.zid().to_string();
    let named = || {
        let graph = answers(
            world,
            &third,
            &format!("@/{}/peer/linkstate/north", third.zid()),
        )
        .concat();
        assert!(
            graph.contains(&second.zid().to_string()),
            "CONTROL: the peer it dialled, in {graph}"
        );
        graph.contains(&first_zid)
    };
    let while_there = named();
    drop(first);
    world.turns_to_rest();
    [while_there, named()]
}

/// Under `scouting/gossip/multihop` on every node a peer hears of the peer two links away, and that
/// it is gone; without it a peer knows none past the one it dialled. Turned red by an engine that
/// gossips no node past its neighbours whatever the document says, that keeps one that left, or that
/// passes nodes on unasked.
#[test]
fn a_peer_knows_the_peer_two_links_away_under_multihop_alone() {
    each_seed(|seed| {
        for (multihop, named) in [(true, [true, false]), (false, [false, false])] {
            let world = World::seeded(seed);
            let gossip = format!(r#"multihop: {multihop}, autoconnect: ["router"]"#);
            assert_eq!(
                names_the_peer_two_links_away(&world, &gossip),
                named,
                "multihop {multihop}"
            );
        }
    });
}

/// The JSON document `asker` is answered with at `key`, the only answer.
fn document(world: &World, asker: &crate::Session, key: &str) -> serde_json::Value {
    let answered = answers(world, asker, key);
    let [text] = answered.as_slice() else {
        panic!("one answer at {key}: {answered:?}");
    };
    serde_json::from_str(text).expect("a JSON document")
}

/// A client whose document enables the admin space answers its root to another client through their
/// router, and to itself, with its zid, its metadata, no locator, and the router as its one session;
/// it answers under no other role, and a client whose document leaves the space off answers nothing.
/// Turned red by a client that hosts no space, one that keeps it to its own session, or one that
/// answers under a role it does not have.
#[test]
fn a_client_answers_its_admin_space_through_its_router() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let router = node(&world, "router", Some(0), &[], "");
        let enabled = r#"metadata: { name: "asked" }, adminspace: { enabled: true }"#;
        let admin = node(&world, "client", None, &[0], enabled);
        let plain = node(&world, "client", None, &[0], "");
        world.turns_to_rest();
        for asker in [&plain, &admin] {
            let root = document(&world, asker, &format!("@/{}/client", admin.zid()));
            assert_eq!(root["zid"], serde_json::json!(admin.zid().to_string()));
            assert_eq!(root["metadata"], serde_json::json!({ "name": "asked" }));
            assert_eq!(root["locators"], serde_json::json!([]));
            let sessions = root["sessions"].as_array().expect("a list of sessions");
            assert_eq!(sessions.len(), 1, "the router alone: {root}");
            assert_eq!(
                sessions[0]["peer"],
                serde_json::json!(router.zid().to_string())
            );
            assert_eq!(sessions[0]["whatami"], serde_json::json!("router"));
        }
        for (asker, unanswered) in [
            (&plain, format!("@/{}/router/**", admin.zid())),
            (&admin, format!("@/{}/client/**", plain.zid())),
        ] {
            assert_eq!(answers(&world, asker, &unanswered), [""; 0], "{unanswered}");
        }
    });
}

/// A router whose document enables the admin space answers its root, its metrics, the graph of the
/// routers and the route to the router that dialled it, which it reads of its own session and of the
/// other router alike. Turned red by a space that leaves one of the legs out, or a route to a router
/// it does not hold.
#[test]
fn a_router_answers_the_legs_of_its_admin_space() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let router = node(
            &world,
            "router",
            Some(0),
            &[],
            "adminspace: { enabled: true }",
        );
        let other = node(&world, "router", None, &[0], "");
        world.turns_to_rest();
        let (zid, other_zid) = (router.zid(), other.zid());
        for asker in [&router, &other] {
            for leg in [
                "".to_owned(),
                "/metrics".to_owned(),
                "/linkstate/north".to_owned(),
                format!("/route/successor/src/{zid}/dst/{other_zid}"),
            ] {
                let answered = answers(&world, asker, &format!("@/{zid}/router{leg}"));
                assert_eq!(answered.len(), 1, "the leg {leg:?}: {answered:?}");
                assert!(!answered[0].is_empty(), "the leg {leg:?}");
            }
        }
    });
}

/// A router lists each subscriber, queryable and token its own session declared under its admin space
/// while it is declared, and none of them before or after. The publishers and the queriers are
/// `node_admin`'s. Turned red by a router that is not told one of the session's declarations, or
/// keeps it once it is undeclared.
#[test]
fn a_router_lists_what_its_session_declares_while_it_is_declared() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let router = node(
            &world,
            "router",
            Some(0),
            &[],
            "adminspace: { enabled: true }",
        );
        world.turns_to_rest();
        let listed = || {
            ["subscriber", "queryable", "token"].map(|kind| {
                let asked = format!("@/{}/router/{kind}/lab/listed", router.zid());
                answers(&world, &router, &asked).len()
            })
        };
        assert_eq!(listed(), [0, 0, 0]);
        let subscriber = router
            .declare_subscriber("lab/listed")
            .callback(|_| {})
            .wait()
            .expect("declares");
        assert_eq!(listed(), [1, 0, 0]);
        let queryable = answering(&router, "lab/listed", "answer");
        assert_eq!(listed(), [1, 1, 0]);
        let token = router
            .liveliness()
            .declare_token("lab/listed")
            .wait()
            .expect("declares");
        assert_eq!(listed(), [1, 1, 1]);
        subscriber.undeclare().wait().expect("undeclares");
        queryable.undeclare().wait().expect("undeclares");
        token.undeclare().wait().expect("undeclares");
        assert_eq!(listed(), [0, 0, 0]);
    });
}

/// Two nodes that open while a client declares and ends a token at every pass of the world hold the
/// client's router and are served by it: a peer that dials it, and a router that does. Turned red by
/// a router that serves the other faces only once one that keeps sending falls quiet.
#[test]
fn a_router_takes_a_peer_and_a_router_while_a_client_churns_tokens() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let router = node(&world, "router", Some(0), &[], "");
        let churning = node(&world, "client", None, &[0], "");
        world.turns_to_rest();
        let (hears, received) = heard();
        let _subscriber = router
            .declare_subscriber("lab/churned/**")
            .callback(hears)
            .wait()
            .expect("declares");
        for mode in ["peer", "router"] {
            let late = node(&world, mode, None, &[0], "");
            let key = format!("lab/churned/{mode}");
            let mut churned = Vec::new();
            let churn = Mutex::new(&mut churned);
            world.turns_until("the late node is linked and heard", || {
                let token = churning
                    .liveliness()
                    .declare_token("lab/token")
                    .wait()
                    .expect("declares");
                token.undeclare().wait().expect("undeclares");
                churn.lock().unwrap().push(());
                late.put(&key, "late").wait().expect("puts");
                received.try_iter().any(|heard| heard.starts_with(&key))
            });
            assert_eq!(routers_of(&late), 1);
            assert!(churned.len() > 1, "CONTROL: the client churned throughout");
        }
    });
}

/// A put longer than the bound a receiver states (`transport/link/rx/max_message_size`) leaves the
/// session that makes it, by itself or by a publisher, and only the receiver drops it: the puts
/// before and after it arrive whole, and the link stands. Turned red by a session that refuses a put
/// for the other's bound, a receiver that hands up part of one, or one that ends the link for it.
#[test]
fn a_put_past_a_receivers_bound_is_dropped_by_the_receiver_alone() {
    const BATCH: usize = 1_024;
    const BOUND: usize = 4_096;
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [sending, receiving] = world.two_peers([
            &format!("transport: {{ link: {{ tx: {{ batch_size: {BATCH} }} }} }}"),
            &format!("transport: {{ link: {{ rx: {{ max_message_size: {BOUND} }} }} }}"),
        ]);
        let (teller, received) = channel();
        let teller = Mutex::new(teller);
        let _subscriber = receiving
            .declare_subscriber("lab/bound")
            .callback(move |sample| {
                let bytes = sample.payload().to_bytes().into_owned();
                let _ = teller.lock().unwrap().send(bytes);
            })
            .wait()
            .expect("declares");
        world.turns_to_rest();
        let publisher = sending
            .declare_publisher("lab/bound")
            .wait()
            .expect("declares");
        let (before, past) = (vec![0x3C_u8; 2 * BATCH], vec![0x5A_u8; 4 * BOUND]);
        let after = vec![0xC3_u8; 2 * BATCH];
        for payload in [&before, &past] {
            sending
                .put("lab/bound", payload.clone())
                .wait()
                .expect("puts");
        }
        publisher.put(past.clone()).wait().expect("puts");
        sending
            .put("lab/bound", after.clone())
            .wait()
            .expect("puts");
        world.turns_to_rest();
        let lengths: Vec<usize> = {
            let received = told(&received);
            assert!(
                received
                    .iter()
                    .all(|bytes| *bytes == before || *bytes == after),
                "each arrives whole"
            );
            received.iter().map(Vec::len).collect()
        };
        assert_eq!(lengths, [2 * BATCH, 2 * BATCH], "the two within the bound");
        assert_eq!(world.streams(), (1, 1), "the link stands");
    });
}

/// The encoding, its schema of bytes that are no UTF-8, the timestamp and the attachment a put
/// states, a reply states and, but the timestamp and the attachment, an error states each reach the
/// other session as they were stated. Turned red by a sample, a reply or an error that crosses the
/// engine without one of them, or a schema read as text on its way.
#[test]
fn what_a_put_a_reply_and_an_error_state_reaches_the_other_session() {
    let schema = vec![0xFF_u8, 0xFE, b'x'];
    let encoding = crate::bytes::Encoding::from(zenoh_protocol::core::Encoding {
        id: 4,
        schema: Some(zenoh_buffers::ZSlice::from(schema)),
    });
    let other = uhlc::ID::try_from([7_u8; 16].as_slice()).expect("an id");
    let at = uhlc::Timestamp::new(uhlc::NTP64(0x1234), other);
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [asking, serving] = world.two_peers(["", ""]);
        let read = |sample: &crate::sample::Sample| {
            (
                sample.payload().to_bytes().into_owned(),
                sample.encoding().clone(),
                sample.timestamp().copied(),
                sample.attachment().map(|held| held.to_bytes().into_owned()),
            )
        };
        let stated = |payload: &str| {
            let attached = Some(b"attached".to_vec());
            (
                payload.as_bytes().to_vec(),
                encoding.clone(),
                Some(at),
                attached,
            )
        };
        let (teller, received) = channel();
        let teller = Mutex::new(teller);
        let _subscriber = serving
            .declare_subscriber("lab/stated")
            .callback(move |sample| {
                let _ = teller.lock().unwrap().send(read(&sample));
            })
            .wait()
            .expect("declares");
        let replied = encoding.clone();
        let _queryable = serving
            .declare_queryable("lab/stated/*")
            .callback(move |query| {
                let key = query.key_expr().clone();
                if key.as_str() == "lab/stated/error" {
                    query
                        .reply_err("refused")
                        .encoding(replied.clone())
                        .wait()
                        .expect("replies");
                } else {
                    query
                        .reply(key, "replied")
                        .encoding(replied.clone())
                        .timestamp(at)
                        .attachment("attached")
                        .wait()
                        .expect("replies");
                }
            })
            .wait()
            .expect("declares");
        world.turns_to_rest();
        asking
            .put("lab/stated", "put")
            .encoding(encoding.clone())
            .timestamp(at)
            .attachment("attached")
            .wait()
            .expect("puts");
        let replies = ["lab/stated/sample", "lab/stated/error"]
            .map(|key| asking.get(key).wait().expect("asks"));
        world.turns_to_rest();
        assert_eq!(told(&received), [stated("put")]);
        let [sample, error] = replies.map(|replies| {
            let reply = replies.try_recv().expect("answered").expect("a reply");
            assert!(ended_empty(&replies), "once");
            reply.into_result()
        });
        assert_eq!(read(&sample.expect("a sample")), stated("replied"));
        let error = error.expect_err("an error");
        assert_eq!(error.payload().to_bytes().as_ref(), b"refused");
        assert_eq!(*error.encoding(), encoding);
    });
}

/// A router stamps by default and lends the clock it stamps with, whose times come between the
/// session's own, under its id; one told not to stamp lends none. Turned red by a router whose
/// session reads the clock of another role, or a clock lent beside the one it stamps with.
#[cfg(feature = "internal")]
#[test]
fn a_router_lends_the_clock_it_stamps_with_unless_told_not_to_stamp() {
    let world = World::new();
    let router = node(&world, "router", Some(0), &[], "");
    let lent = router.hlc().expect("a router stamps by default");
    let (before, between, after) = (
        router.new_timestamp(),
        lent.new_timestamp(),
        router.new_timestamp(),
    );
    assert!(before < between && between < after);
    let id: uhlc::ID = router.zid().into();
    for stamp in [before, between, after] {
        assert_eq!(*stamp.get_id(), id);
    }
    let plain = node(
        &world,
        "router",
        Some(1),
        &[],
        "timestamping: { enabled: false }",
    );
    assert!(plain.hlc().is_none());
}

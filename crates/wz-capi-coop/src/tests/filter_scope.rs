// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A filtered write and a querier's get under each value of `write-filter-scope`: `session`, one
//! verdict for the session and every face and group sent the write; `link`, a face sent it only
//! where its peer declared a match, and every group; `off`, no Interest asked and nothing held
//! back; `peer-told`, any put sent to every face but one whose peer ended its initial declarations and wants none of it.
//!
//! Each test runs in the simulated world (`tests::sim`). The faces' tests open a session to one
//! router stand-in, which dials a second beside it; each router counts every Push, Interest and
//! query it is sent, whatever it declared. The groups' tests run members of an in-memory group,
//! stepped by the test's turns.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{FilterPlane, FilteredPut, SessionDrive, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{SessionPolicy, WriteFilterScope};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, IpEngine as Engine, Sim, StandIn};
use super::DoorPut;
use super::{CatchAll, Command};
use crate::EngineHold;

/// The key every write of these tests is on.
const KEY: &str = "demo/scope/put";

/// The second router is another node: a session holds one face for each zid.
const SECOND_ROUTER_ZID: u8 = 0xc4;

/// Where the second router accepts.
const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);

/// The policies of the build's defaults with `write-filter-scope` at `scope`. The test build keeps
/// every value of a policy in its domain (`policy-selection` among the crate's dev-dependencies),
/// so a value it leaves out is a broken test build and fails here rather than passing unrun.
fn under(scope: WriteFilterScope) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_write_filter_scope(scope)
        .expect("the test build keeps every value of write-filter-scope in its domain");
    policy
}

/// The two routers of `sim`, each a node of its own, and a session under `policy` opened to the
/// first, which then dials the second as a face of its own, both links' handshakes complete.
fn on_two_faces(sim: &Sim, policy: SessionPolicy) -> (StandIn, StandIn, EngineHold<Engine>) {
    let first = sim.stream_stand_in();
    let second = sim.tcp_stand_in(SECOND_AT, SECOND_ROUTER_ZID, CatchAll::None);
    let engine = sim.open_ip_under(sim.stream_config(), policy);
    engine
        .attach_face(&format!("tcp/{SECOND_AT}"))
        .expect("the second router is dialled");
    sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);
    (first, second, engine)
}

/// A publisher's write filter on [`KEY`] that asks its peers.
fn publisher_filter(engine: &Engine) -> wz_capi_port::FilterId {
    publisher_filter_on(engine, KEY)
}

/// A publisher's write filter on `key` that asks its peers.
fn publisher_filter_on(engine: &Engine, key: &str) -> wz_capi_port::FilterId {
    engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            key,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(key),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id
}

/// A put on a key no filter names, to every face: sent after a filtered write, it reaches a
/// router after that write would have.
fn barrier(engine: &Engine) {
    engine
        .publish_on_wire_all(
            HEARD_BY_BOTH,
            &WireKey::literal(),
            b"barrier",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the links carry");
}

/// Under `scope`, a session on two faces whose first router subscribed to [`KEY`] and whose
/// second declared nothing: `write` sends the filtered writes, of which the first router is to
/// receive `to_first`, and what each router was sent of them is answered, (first, second), read
/// once the first received the barrier after them and nothing is left to read.
fn filtered_write_reaches(
    sim: &Sim,
    scope: WriteFilterScope,
    to_first: usize,
    write: impl FnOnce(&Engine, wz_capi_port::FilterId) -> FilteredPut,
) -> (usize, usize) {
    let policy = under(scope);
    let (first, second, engine) = on_two_faces(sim, policy);
    let filter = publisher_filter(&engine);
    first.send(Command::DeclareSubscriber(1, KEY));
    sim.reads_until(
        &engine,
        "the first router's subscriber to open the filter",
        || !engine.write_filter_active(filter),
    );
    // Both ended their answers to the filter's Interest: the second told of nobody.
    sim.rest(&engine);
    assert!(
        matches!(write(&engine, filter), FilteredPut::Sent(Ok(_))),
        "{scope:?}: the filter lets the write through"
    );
    barrier(&engine);
    sim.reads_until(&engine, "the first router to receive the barrier", || {
        first.seen(|s| s.pushes) > to_first
    });
    sim.rest(&engine);
    let reached = (first.seen(|s| s.pushes) - 1, second.seen(|s| s.pushes) - 1);
    SessionDrive::close(&*engine);
    reached
}

/// Under `link` a put through its filter is sent to the one of two faces whose peer subscribed
/// to its key and not to the other, whose peer declared nothing; under `session`, the CONTROL, the
/// filter's one answer for the session sends it to both. Turned red by a fan-out that reads no
/// filter's match (`Reach::face`, `PutKey::matching`).
#[test]
fn under_link_a_put_reaches_only_the_face_whose_peer_subscribed() {
    each_seed(|seed| {
        for (scope, expected) in [
            (WriteFilterScope::Link, (1, 0)),
            (WriteFilterScope::Session, (1, 1)),
        ] {
            let sim = Sim::new(seed);
            let reached = filtered_write_reaches(&sim, scope, expected.0, |engine, filter| {
                engine.publish_filtered(
                    filter,
                    b"x",
                    wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
                )
            });
            assert_eq!(reached, expected, "{scope:?}: (first, second) puts");
        }
    });
}

/// Under `link` a put is sent to a face whose peer has not ended its answer to the filter's
/// Interest too, and to it no more from the first put after it ended with nothing declared: the put
/// kept for both faces is forgotten as the end arrives. The face whose peer subscribed is sent each.
/// Turned red by a face asked its declarations alone (`FilterMatch::takes`), or an end that moves
/// no version a kept put stands on (`SessionTables::filter_answered`).
#[test]
fn under_link_a_put_reaches_a_face_until_its_peer_ended_its_answer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (first, second, engine) = on_two_faces(&sim, under(WriteFilterScope::Link));
        second.send(Command::MuteInterests);
        sim.rest(&engine);
        let filter = publisher_filter(&engine);
        first.send(Command::DeclareSubscriber(1, KEY));
        sim.rest(&engine);
        assert!(!engine.write_filter_active(filter), "the first subscribed");
        let puts = || {
            let before = [&first, &second].map(|router| router.seen(|s| s.pushes));
            for _ in 0..2 {
                let put = engine.put_as_door(
                    filter,
                    b"x",
                    wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
                );
                assert!(matches!(put, FilteredPut::Sent(Ok(_))), "{put:?}");
            }
            sim.rest(&engine);
            [
                first.seen(|s| s.pushes) - before[0],
                second.seen(|s| s.pushes) - before[1],
            ]
        };
        assert_eq!(puts(), [2, 2], "the second has not told");
        let asked = second.seen(|s| s.interest_ids.last().copied());
        second.send(Command::EndAnswer(asked.expect("it was asked")));
        sim.rest(&engine);
        assert_eq!(puts(), [2, 0], "the second told of nobody");
        SessionDrive::close(&*engine);
    });
}

/// The key of a put both stand-ins subscribe to, so each hears it under every scope.
const HEARD_BY_BOTH: &str = "demo/scope/barrier";

/// A session of role `own` under `scope` on two faces, the stand-ins at their far ends of role
/// `far` and subscribed to [`HEARD_BY_BOTH`], the first to [`KEY`] too, and the publisher's
/// filter on [`KEY`], open and keeping its entity's bare way. `second_ends` where the second ends
/// its initial declarations, as the first does. The second is met over a stream, as nothing is held
/// back from a peer over a link that may lose its declarations (`FaceRow::loses_unseen`).
fn on_two_nodes(
    sim: &Sim,
    (own, far): (WhatAmI, WhatAmI),
    scope: WriteFilterScope,
    second_ends: bool,
) -> ([StandIn; 2], EngineHold<Engine>, wz_capi_port::FilterId) {
    let first = sim.stand_in_announcing(
        super::sim::STAND_IN_AT,
        super::ROUTER_ZID,
        far,
        CatchAll::None,
    );
    let second = sim.tcp_stand_in_announcing(SECOND_AT, SECOND_ROUTER_ZID, far, CatchAll::None);
    let config = sim.config().with(|config| crate::CoopConfig {
        whatami: own,
        ..config
    });
    let engine = sim.open_ip_under(config, under(scope));
    engine
        .attach_face(&format!("tcp/{SECOND_AT}"))
        .expect("the second node is dialled");
    sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);
    let levels = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    let (_hold, filter) = super::plain_put::way_with(&*engine, KEY, levels, |_| {});
    first.send(Command::DeclareSubscriber(1, KEY));
    for node in [&first, &second] {
        node.send(Command::DeclareSubscriber(2, HEARD_BY_BOTH));
    }
    first.send(Command::FinishInitial);
    if second_ends {
        second.send(Command::FinishInitial);
    }
    sim.rest(&engine);
    assert!(!engine.write_filter_active(filter), "the filter is open");
    ([first, second], engine, filter)
}

/// Whether the last Push of `keys` is the barrier's.
fn heard_barrier(keys: &[(wz_session_core::wire_id::ExprId, Option<String>)]) -> bool {
    keys.last()
        .is_some_and(|(_, suffix)| suffix.as_deref() == Some(HEARD_BY_BOTH))
}

/// How many Pushes each of `nodes` was sent since `before`, read once each received the barrier
/// put after them, which is not counted.
fn sent_since(sim: &Sim, engine: &Engine, nodes: &[StandIn; 2], before: [usize; 2]) -> [usize; 2] {
    barrier(engine);
    sim.reads_until(engine, "both nodes to receive the barrier", || {
        nodes
            .iter()
            .all(|node| node.seen(|s| heard_barrier(&s.push_keys)))
    });
    sim.rest(engine);
    let now = pushes_of(nodes);
    [0, 1].map(|at| now[at] - before[at] - 1)
}

/// What each node was sent before the next put.
fn pushes_of(nodes: &[StandIn; 2]) -> [usize; 2] {
    [0, 1].map(|at: usize| nodes[at].seen(|s| s.pushes))
}

/// One put on [`KEY`] in each way a program makes one: with options and bare through its
/// publisher's filter, the bare one twice, so the second is sent as the first was kept, and with
/// options named by no filter. How many puts it made.
fn put_each_way(engine: &Engine, filter: wz_capi_port::FilterId, scope: WriteFilterScope) -> usize {
    let options = PublishOptions::put();
    let put = engine.publish_filtered(filter, b"x", wz_capi_port::FilteredWrite::Options(&options));
    assert!(
        matches!(put, FilteredPut::Sent(Ok(_))),
        "{scope:?}: {put:?}"
    );
    for at in 0..2 {
        let put = engine.put_bare(filter, b"x");
        assert!(
            matches!(put, FilteredPut::Sent(Ok(_))),
            "{scope:?}: bare put {at}: {put:?}"
        );
    }
    engine
        .publish_on_wire_all(KEY, &WireKey::literal(), b"x", &options)
        .expect("a put the links carry");
    4
}

/// Of two peers that ended their initial declarations, one of them subscribed, each put is
/// written to one link under `peer-told`: the one whose peer subscribed, whether its publisher's
/// filter names it or none does, and whether it is decided or sent as it was kept. Under
/// `session`, the CONTROL, to both. Turned red by a `FilterMatch::under` that asks nothing under
/// `peer-told`, or a put no filter names left out of it (`Session::key_of`).
#[test]
fn under_peer_told_a_put_is_written_to_the_one_peer_that_subscribed() {
    each_seed(|seed| {
        for (scope, links) in [
            (WriteFilterScope::PeerTold, 1),
            (WriteFilterScope::Session, 2),
        ] {
            let sim = Sim::new(seed);
            let peers = (WhatAmI::Peer, WhatAmI::Peer);
            let (nodes, engine, filter) = on_two_nodes(&sim, peers, scope, true);
            let before = pushes_of(&nodes);
            let puts = put_each_way(&engine, filter, scope);
            let sent = sent_since(&sim, &engine, &nodes, before);
            assert_eq!(sent, [puts, puts * (links - 1)], "{scope:?}");
            SessionDrive::close(&*engine);
        }
    });
}

/// Under `peer-told` a peer that has not ended its initial declarations is sent every put, as a
/// subscriber of its may be on its way, and none from the first put after it ended them: the put
/// kept for both faces is forgotten as the end arrives. Turned red by a test of the peer that
/// asks no end (`FilterMatch::takes`), or an end that moves no version a kept put stands on
/// (`RemoteDeclPeer::final_arrived`).
#[test]
fn under_peer_told_a_peer_is_sent_every_put_until_it_ends_its_first_declarations() {
    each_seed(|seed| {
        let scope = WriteFilterScope::PeerTold;
        let sim = Sim::new(seed);
        let peers = (WhatAmI::Peer, WhatAmI::Peer);
        let (nodes, engine, filter) = on_two_nodes(&sim, peers, scope, false);
        let before = pushes_of(&nodes);
        let puts = put_each_way(&engine, filter, scope);
        assert_eq!(sent_since(&sim, &engine, &nodes, before), [puts; 2]);
        kept_for(&engine, filter, true);
        nodes[1].send(Command::FinishInitial);
        sim.rest(&engine);
        kept_for(&engine, filter, false);
        let before = pushes_of(&nodes);
        let puts = put_each_way(&engine, filter, scope);
        assert_eq!(sent_since(&sim, &engine, &nodes, before), [puts, 0]);
        SessionDrive::close(&*engine);
    });
}

/// Whether a bare put of `filter`'s entity is sent as an earlier one was kept, which it is asked
/// by one more such put: `stands` in a build that keeps one, never in another.
fn kept_for(engine: &Engine, filter: wz_capi_port::FilterId, stands: bool) {
    let wz_capi_port::FilteredWrite::Bare(facts, _) = super::bare() else {
        unreachable!("a bare write is bare");
    };
    let kept = engine.publish_kept(filter, b"x", facts);
    assert_eq!(
        kept.is_some(),
        stands && cfg!(wz_prepared_puts),
        "whether a put is kept for the filter"
    );
}

/// Under `peer-told` a peer that subscribes after a put was kept for the faces before it is sent
/// the next put, and none again once it retracts the subscriber. Turned red by a kept put a
/// peer's declaration leaves standing (`MatchingRead::written`).
#[test]
fn under_peer_told_a_peer_that_subscribes_later_is_sent_the_next_put() {
    each_seed(|seed| {
        let scope = WriteFilterScope::PeerTold;
        let sim = Sim::new(seed);
        let peers = (WhatAmI::Peer, WhatAmI::Peer);
        let (nodes, engine, filter) = on_two_nodes(&sim, peers, scope, true);
        let before = pushes_of(&nodes);
        let puts = put_each_way(&engine, filter, scope);
        assert_eq!(sent_since(&sim, &engine, &nodes, before), [puts, 0]);
        kept_for(&engine, filter, true);
        nodes[1].send(Command::DeclareSubscriber(3, "demo/scope/*"));
        sim.rest(&engine);
        kept_for(&engine, filter, false);
        let before = pushes_of(&nodes);
        let puts = put_each_way(&engine, filter, scope);
        assert_eq!(sent_since(&sim, &engine, &nodes, before), [puts; 2]);
        SessionDrive::close(&*engine);
    });
}

/// Under `link` a bare put is kept for the faces whose peers declared a match, as under any other
/// scope, and decided again once that moved: the peer that subscribes later is sent the next put,
/// the one that retracted its subscriber none after, and a filter its entity lifted lets every
/// face have it. Turned red by a decision that keeps no put its filter sends to some faces alone
/// (`Session::decide_put`), or a kept put a peer's declaration or the lift leaves standing.
#[test]
fn under_link_a_put_is_kept_until_what_its_faces_declared_moves() {
    each_seed(|seed| {
        let scope = WriteFilterScope::Link;
        let sim = Sim::new(seed);
        let peers = (WhatAmI::Peer, WhatAmI::Peer);
        let (nodes, engine, filter) = on_two_nodes(&sim, peers, scope, true);
        // The put no filter names goes to every face under `link`, the others to `second`'s where
        // it is to have them.
        let sent = |second: bool| {
            // The put `kept_for` made is read before the next are counted.
            sim.rest(&engine);
            let before = pushes_of(&nodes);
            let puts = put_each_way(&engine, filter, scope);
            let to_second = if second { puts } else { 1 };
            assert_eq!(
                sent_since(&sim, &engine, &nodes, before),
                [puts, to_second],
                "the second is sent the filtered puts: {second}"
            );
        };
        sent(false);
        kept_for(&engine, filter, true);
        nodes[1].send(Command::DeclareSubscriber(3, "demo/scope/*"));
        sim.rest(&engine);
        kept_for(&engine, filter, false);
        sent(true);
        kept_for(&engine, filter, true);
        nodes[1].send(Command::PushThenUndeclareSubscriber(3, "demo/other", b"v"));
        sim.rest(&engine);
        kept_for(&engine, filter, false);
        sent(false);
        kept_for(&engine, filter, true);
        assert!(engine.lift_write_filter(filter), "the filter is held");
        kept_for(&engine, filter, false);
        sent(true);
        SessionDrive::close(&*engine);
    });
}

/// A bare put of a publisher declared for one node goes to that node's face alone and is kept for
/// it, whatever the other node subscribes to, under a scope that asks the peers for each write and
/// one that does not; the CONTROL is the publisher of [`on_two_nodes`], for every node. A put
/// kept before the node retracts its subscriber is not sent after. Turned red by a plain way that an
/// addressed row does not keep (`SessionTables::declare`), or a put kept for more faces than its
/// node's (`Reach::of_row`).
#[cfg(feature = "publish-target")]
#[test]
fn a_put_of_a_publisher_for_one_node_is_kept_for_that_nodes_face() {
    use wz_session_core::link_restriction::EntityLinks;
    use wz_session_core::session_tables::own_key::RowAsk;
    use wz_session_core::session_zid::SessionZid;
    each_seed(|seed| {
        for scope in [WriteFilterScope::Session, WriteFilterScope::Link] {
            let sim = Sim::new(seed);
            let peers = (WhatAmI::Peer, WhatAmI::Peer);
            let (nodes, engine, every) = on_two_nodes(&sim, peers, scope, true);
            nodes[1].send(Command::DeclareSubscriber(3, KEY));
            sim.rest(&engine);
            let mut ask = super::publisher_ask(super::levels_to(Locality::Remote), true);
            ask.node = Some(SessionZid::new(&[SECOND_ROUTER_ZID; 4]).expect("a zid"));
            ask.aggregate = false;
            let ask = RowAsk::WriteFilter(&mut ask);
            let one = engine
                .declare_row(KEY, super::filter_key(None), EntityLinks::ANY, ask)
                .expect("a session with ids left declares")
                .0
                .row_id();
            sim.rest(&engine);
            assert!(!engine.write_filter_active(one), "its node subscribed");
            let bare = |filter| {
                let put = engine.put_bare(filter, b"x");
                assert!(
                    matches!(put, FilteredPut::Sent(Ok(_))),
                    "{scope:?}: {put:?}"
                );
            };
            for (filter, reached) in [(one, [0, 2]), (every, [2, 2])] {
                sim.rest(&engine);
                let before = pushes_of(&nodes);
                bare(filter);
                bare(filter);
                assert_eq!(
                    sent_since(&sim, &engine, &nodes, before),
                    reached,
                    "{scope:?}: (first, second) puts"
                );
                kept_for(&engine, filter, true);
            }
            nodes[1].send(Command::PushThenUndeclareSubscriber(3, "demo/other", b"v"));
            sim.rest(&engine);
            kept_for(&engine, one, false);
            assert!(engine.write_filter_active(one), "its node wants nothing");
            SessionDrive::close(&*engine);
        }
    });
}

/// Under `link` which faces a put is sent to follows the key a peer's subscriber was declared on,
/// not the id that named it: an id alone subscribes to nothing, a subscriber declared by it opens
/// the peer's face to the next put, the id bound to another key, or to the put's, moves nothing,
/// and the retraction closes the face, with a put kept for the faces before at each step. Turned
/// red by a match that reads a subscriber's key by its id when the put is made, or a kept put the
/// subscriber or its retraction leaves standing (`MatchingRead::written`).
#[test]
fn under_link_a_put_follows_the_key_a_subscriber_named_and_not_its_id() {
    each_seed(|seed| {
        let scope = WriteFilterScope::Link;
        let sim = Sim::new(seed);
        let peers = (WhatAmI::Peer, WhatAmI::Peer);
        let (nodes, engine, filter) = on_two_nodes(&sim, peers, scope, true);
        // What the second is sent of a put decided or kept before, and of the puts after `told`.
        let after = |told: Option<Command>, second: bool, what: &str| {
            if let Some(told) = told {
                nodes[1].send(told);
            }
            sim.rest(&engine);
            let before = pushes_of(&nodes);
            let puts = put_each_way(&engine, filter, scope);
            let to_second = if second { puts } else { 1 };
            assert_eq!(
                sent_since(&sim, &engine, &nodes, before),
                [puts, to_second],
                "{what}"
            );
            kept_for(&engine, filter, true);
        };
        after(None, false, "the second declared nothing on the key");
        let id = Command::DeclareKeyexpr(9, "demo/scope/*");
        after(Some(id), false, "an id is no subscriber");
        let by_id = Command::DeclareSubscriberById(9, 3);
        after(Some(by_id), true, "subscribed by the id");
        let away = Command::RebindKeyexpr(9, "demo/other");
        after(Some(away), true, "the id names another key");
        let gone = Command::PushThenUndeclareSubscriber(3, "demo/other", b"v");
        after(Some(gone), false, "the subscriber is retracted");
        let back = Command::RebindKeyexpr(9, KEY);
        after(Some(back), false, "the id names the put's key");
        SessionDrive::close(&*engine);
    });
}

/// Only two peers tell each other all they hold: under `peer-told` a peer sends every put to a
/// router, and a client to either, whatever they declared or ended, as under `session`. Turned
/// red by a rule that asks the end alone (`UpFacts::meets_as_peers`, `Session::match_on`).
#[test]
fn under_peer_told_a_node_that_is_no_peer_is_sent_every_put() {
    each_seed(|seed| {
        let scope = WriteFilterScope::PeerTold;
        for ends in [
            (WhatAmI::Peer, WhatAmI::Router),
            (WhatAmI::Client, WhatAmI::Router),
            (WhatAmI::Client, WhatAmI::Peer),
        ] {
            let sim = Sim::new(seed);
            let (nodes, engine, filter) = on_two_nodes(&sim, ends, scope, true);
            let before = pushes_of(&nodes);
            let puts = put_each_way(&engine, filter, scope);
            let sent = sent_since(&sim, &engine, &nodes, before);
            assert_eq!(sent, [puts; 2], "{ends:?}");
            SessionDrive::close(&*engine);
        }
    });
}

/// The pattern `$*` in a filter's key, which lies within one chunk of it, and a key it takes in.
const WITHIN_A_CHUNK: &str = "demo/scope/$*b";
const TAKEN_IN: &str = "demo/scope/xb";

/// Under `link` a put through a filter whose key holds a `$*` is sent to the one of two faces
/// whose peer subscribed to a key that pattern takes in; under `session`, the CONTROL, to both.
/// Turned red by a match of a face that compares the keys' texts, or takes `$*` for a chunk's
/// own text (`FilterMatch::under`).
#[test]
fn under_link_a_put_on_a_pattern_within_a_chunk_reaches_the_face_it_takes_in() {
    each_seed(|seed| {
        for (scope, expected) in [
            (WriteFilterScope::Link, (1, 0)),
            (WriteFilterScope::Session, (1, 1)),
        ] {
            let sim = Sim::new(seed);
            let (first, second, engine) = on_two_faces(&sim, under(scope));
            let filter = publisher_filter_on(&engine, WITHIN_A_CHUNK);
            first.send(Command::DeclareSubscriber(1, TAKEN_IN));
            sim.reads_until(
                &engine,
                "the first router's subscriber to open the filter",
                || !engine.write_filter_active(filter),
            );
            sim.rest(&engine);
            let put = engine.publish_filtered(
                filter,
                b"x",
                wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
            );
            assert!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                "{scope:?}: {put:?}"
            );
            barrier(&engine);
            sim.reads_until(&engine, "both routers to receive the barrier", || {
                first.seen(|s| s.pushes) > expected.0 && second.seen(|s| s.pushes) > expected.1
            });
            sim.rest(&engine);
            assert_eq!(
                (first.seen(|s| s.pushes) - 1, second.seen(|s| s.pushes) - 1),
                expected,
                "{scope:?}: (first, second) puts"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// Under `link` a `$*` beside a `*` and a `**` picks the face as it does alone: of two peers that
/// both subscribed, the put goes to the one whose key meets the filter's and not to the one whose
/// key fails it in the `$*` chunk alone. The pattern is the filter's, the subscribers', or both;
/// under `session`, the CONTROL, both peers are sent the put. Turned red by a match that takes `$*`
/// for a whole chunk's `*`, or that leaves the `$*` chunk unread beside a `**`
/// (`FilterMatch::declared_on`).
#[test]
fn under_link_a_key_of_every_wildcard_reaches_the_face_it_meets_and_no_other() {
    // The filter's key, a key that meets it, and one that does not.
    let cases = [
        ("demo/*/$*b/**", "demo/x/ab/c/d", "demo/x/ba/c/d"),
        ("demo/x/ab/c/d", "demo/*/$*b/**", "demo/*/$*c/**"),
        ("demo/**/$*a/*", "demo/x/b$*/y", "demo/x/$*b/y"),
    ];
    each_seed(|seed| {
        for (key, met, missed) in cases {
            for (scope, expected) in [
                (WriteFilterScope::Link, (1, 0)),
                (WriteFilterScope::Session, (1, 1)),
            ] {
                let sim = Sim::new(seed);
                let (first, second, engine) = on_two_faces(&sim, under(scope));
                let filter = publisher_filter_on(&engine, key);
                second.send(Command::DeclareSubscriber(1, missed));
                sim.rest(&engine);
                assert!(
                    engine.write_filter_active(filter),
                    "{key}: a subscriber on {missed} opens the filter"
                );
                first.send(Command::DeclareSubscriber(1, met));
                sim.reads_until(
                    &engine,
                    "the first router's subscriber to open the filter",
                    || !engine.write_filter_active(filter),
                );
                sim.rest(&engine);
                let put = engine.publish_filtered(
                    filter,
                    b"x",
                    wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
                );
                assert!(
                    matches!(put, FilteredPut::Sent(Ok(_))),
                    "{key} under {scope:?}: {put:?}"
                );
                barrier(&engine);
                sim.reads_until(&engine, "both routers to receive the barrier", || {
                    first.seen(|s| s.pushes) > expected.0 && second.seen(|s| s.pushes) > expected.1
                });
                sim.rest(&engine);
                assert_eq!(
                    (first.seen(|s| s.pushes) - 1, second.seen(|s| s.pushes) - 1),
                    expected,
                    "{key} under {scope:?}: puts to the subscribers on {met} and on {missed}"
                );
                SessionDrive::close(&*engine);
            }
        }
    });
}

/// The plain lane of a write through its filter leaves out the same face under `link` as the
/// general publish does, and under `session`, the CONTROL, sends to both. Turned red by a plain
/// put sent from a plan, which reaches every face (`Session::decide_put` planning under
/// `link`).
#[test]
fn under_link_a_plain_put_reaches_only_the_face_whose_peer_subscribed() {
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    each_seed(|seed| {
        for (scope, expected) in [
            (WriteFilterScope::Link, (1, 0)),
            (WriteFilterScope::Session, (1, 1)),
        ] {
            let sim = Sim::new(seed);
            // Two plain puts: the first may plan the filter's way, the second is sent from the plan.
            let reached = filtered_write_reaches(&sim, scope, expected.0 * 2, |engine, filter| {
                let first = engine.put_plain_filtered(filter, b"x", &params);
                assert!(matches!(first, FilteredPut::Sent(Ok(_))), "{scope:?}");
                engine.put_plain_filtered(filter, b"x", &params)
            });
            assert_eq!(
                reached,
                (expected.0 * 2, expected.1 * 2),
                "{scope:?}: (first, second) puts"
            );
        }
    });
}

/// A filter its entity lifted holds no write back and sends each to every face, under `link` as
/// under `session`: with neither router subscribed, bare writes and one with options reach both,
/// while the filter still answers that nothing matches. CONTROL: before it is lifted it holds the
/// write back. Turned red by a verdict that holds a lifted filter's writes
/// (`Declarations::publish_verdicts`), or by one sent only to the faces that declared a match
/// (`Session::row_match`).
#[test]
fn a_lifted_filter_sends_every_write_to_every_face() {
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    each_seed(|seed| {
        for scope in [WriteFilterScope::Link, WriteFilterScope::Session] {
            let sim = Sim::new(seed);
            let (first, second, engine) = on_two_faces(&sim, under(scope));
            let filter = publisher_filter(&engine);
            engine.keep_write_filter_plain(
                filter,
                Some((
                    wz_session_core::publish_options::QosLevels::of_plain(&params),
                    WireKey::literal().declared(),
                )),
            );
            let bare = wz_capi_port::FilteredWrite::Bare(
                crate::tests::facts_of(wz_session_core::publish_options::QosLevels::of_plain(
                    &params,
                )),
                wz_session_core::publish_options::WriteOwn::NONE,
            );
            // Both ended their answers to its Interest.
            sim.rest(&engine);
            assert_eq!(
                engine.put_as_door(filter, b"x", bare),
                FilteredPut::Suppressed,
                "CONTROL: {scope:?}: a filter not lifted holds it back"
            );
            assert!(engine.lift_write_filter(filter), "{scope:?}: lifted");
            for _ in 0..3 {
                assert_eq!(
                    engine.put_as_door(filter, b"x", bare),
                    FilteredPut::Sent(Ok(0)),
                    "{scope:?}"
                );
            }
            let put = engine.publish_filtered(
                filter,
                b"x",
                wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
            );
            assert!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                "{scope:?}: {put:?}"
            );
            assert!(
                engine.write_filter_active(filter),
                "{scope:?}: its answer is as it was"
            );
            barrier(&engine);
            sim.reads_until(&engine, "both routers to receive every put", || {
                first.seen(|s| s.pushes) == 5 && second.seen(|s| s.pushes) == 5
            });
            SessionDrive::close(&*engine);
        }
    });
}

/// A filter the session does not hold is not lifted. Turned red by `Session::lift_write_filter`
/// answering for a row that went.
#[test]
fn a_filter_that_went_is_not_lifted() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let filter = publisher_filter(&engine);
        engine.undeclare_write_filter(filter);
        assert!(!engine.lift_write_filter(filter));
        SessionDrive::close(&*engine);
    });
}

/// Under `off` a write filter asks its face's peer nothing and holds no put back: a peer that
/// declares nothing is sent the put, and the filter's own answer, which a matching status reports,
/// still says nothing matches. Under `session`, the CONTROL, the face is asked an Interest and
/// the put is held back. Turned red by an `off` that still asks (`Session::declare_row`) or
/// still holds back (`Session::holds_back_in`, `Session::decide_put`).
#[test]
fn under_off_nothing_is_asked_and_a_peer_that_declares_nothing_gets_the_put() {
    each_seed(|seed| {
        for (scope, sent, interests) in [
            (WriteFilterScope::Off, 1, 0),
            (WriteFilterScope::Session, 0, 1),
        ] {
            let sim = Sim::new(seed);
            let policy = under(scope);
            let router = sim.stream_stand_in();
            let engine = sim.open_ip_under(sim.stream_config(), policy);
            let filter = publisher_filter(&engine);
            assert!(
                engine.write_filter_active(filter),
                "{scope:?}: no peer declared anything, whatever the scope"
            );
            // The router ends its answer to the filter that asked, which holds back from then on.
            sim.rest(&engine);
            let put = engine.publish_filtered(
                filter,
                b"x",
                wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
            );
            assert_eq!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                sent == 1,
                "{scope:?}: the put is sent only where nothing holds it back"
            );
            barrier(&engine);
            sim.reads_until(&engine, "the router to receive the barrier", || {
                router.seen(|s| s.pushes) > sent
            });
            sim.rest(&engine);
            assert_eq!(
                (router.seen(|s| s.pushes) - 1, router.seen(|s| s.interests)),
                (sent, interests),
                "{scope:?}: (puts, interests) on the face"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// Under `write-filter-scope = off`, with the values of a deployment whose other nodes declare
/// nothing (`super::shared_dictionary_policy`), a write filter asks its face's peer no Interest
/// and a peer that declares nothing is sent the put. The session holds the dictionary the
/// `shared` key wire needs; the filter's key is not in it, so the put goes by its whole key. The
/// CONTROL is the same values with `write-filter-scope` stated back to `session`, which asks the
/// Interest and holds the put back. Turned red by a write filter that asks under `off`.
#[cfg(feature = "shared-key-ids")]
#[test]
fn with_the_filter_off_nothing_is_asked_and_a_peer_that_declares_nothing_gets_the_put() {
    use wz_session_core::shared_key_ids::KeyIds;
    let fixed = super::shared_dictionary_policy();
    assert_eq!(fixed.write_filter_scope(), WriteFilterScope::Off);
    let mut control = fixed;
    control
        .select_write_filter_scope(WriteFilterScope::Session)
        .expect("policy-selection keeps every value in the test build's domain");
    each_seed(|seed| {
        for (policy, sent, interests) in [(fixed, 1, 0), (control, 0, 1)] {
            let sim = Sim::new(seed);
            let scope = policy.write_filter_scope();
            let router = sim.stream_stand_in();
            let dictionary = KeyIds::new([(40, "demo/fixed")]).expect("a valid dictionary");
            let engine = sim
                .open_ip_keyed(
                    super::sim::SESSION_HOST,
                    sim.stream_config(),
                    policy,
                    crate::OpenKeyIds::shared(dictionary),
                )
                .expect("the session opens");
            let filter = publisher_filter(&engine);
            assert!(
                engine.write_filter_active(filter),
                "{scope:?}: no peer declared anything"
            );
            // The router ended its answer where it was asked.
            sim.rest(&engine);
            let put = engine.publish_filtered(
                filter,
                b"x",
                wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
            );
            assert_eq!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                sent == 1,
                "{scope:?}: the put is sent only where nothing holds it back"
            );
            barrier(&engine);
            sim.reads_until(&engine, "the router to receive the barrier", || {
                router.seen(|s| s.pushes) > sent
            });
            sim.rest(&engine);
            assert_eq!(
                (router.seen(|s| s.pushes) - 1, router.seen(|s| s.interests)),
                (sent, interests),
                "{scope:?}: (puts, interests) on the face"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// A querier's get under `link` is asked of the one of two faces whose peer declared a queryable
/// on its key, or on one the `$*` of its key takes in; under `session`, the CONTROL, of both.
/// Turned red by a walk of the get's faces that reads no filter (`Session::issue_order`,
/// `FaceWires::up_wires_on`). The stand-in declares a queryable in the builds whose tests match a
/// peer's queryables (`key-matching-listener`).
#[cfg(all(feature = "query", feature = "key-matching-listener"))]
#[test]
fn under_link_a_queriers_get_is_asked_only_of_the_face_whose_peer_answers() {
    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::ReplyRef;

    let cases = [(KEY, KEY), (WITHIN_A_CHUNK, TAKEN_IN)].map(|keys| {
        [(WriteFilterScope::Link, 1), (WriteFilterScope::Session, 2)]
            .map(|(scope, legs)| (keys, scope, legs))
    });
    each_seed(|seed| {
        for ((key, declared), scope, legs) in cases.into_iter().flatten() {
            let sim = Sim::new(seed);
            let policy = under(scope);
            let (first, _second, engine) = on_two_faces(&sim, policy);
            let filter = engine
                .declare_write_filter(
                    FilterPlane::Queryables {
                        complete_required: false,
                    },
                    key,
                    &WireKey::literal(),
                    Some(InterestAsk {
                        mapping_id: 0,
                        suffix: Some(key),
                        aggregate: false,
                    }),
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            first.send(Command::DeclareQueryable(2, declared, false));
            sim.reads_until(
                &engine,
                "the first router's queryable to open the filter",
                || !engine.write_filter_active(filter),
            );
            // Both ended their answers: the second told of nobody.
            sim.rest(&engine);
            let issued = engine.issue_get(
                &wz_capi_port::GetOrder {
                    filter: Some(filter),
                    ..wz_capi_port::GetOrder::plain(
                        key,
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(super::get::remote_get().ask()),
                    )
                },
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            );
            assert_eq!(issued, Ok(legs), "{scope:?}: the legs of a get on {key}");
            sim.reads_until(&engine, "the first router to be asked", || {
                first.seen(|s| s.queries) == 1
            });
            SessionDrive::close(&*engine);
        }
    });
}

/// Beside a link whose peer declared nothing, a group no filter asks is sent a filtered put under
/// `link`, and the link is not: the group's place says nothing of a face. Under `session`, the
/// CONTROL, the filter's one answer sends it to both. The link brings each message once, so its
/// peer's silence is an answer. Turned red by a face let in by the group no
/// filter asks, or a group held back by what the link's peer did not declare
/// (`Reach::group`, `FilterMatch::takes`).
#[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
#[test]
fn under_link_a_group_the_filters_do_not_ask_opens_no_face_beside_it() {
    use super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::world_group::{open_member_under, GROUP_AT};

    each_seed(|seed| {
        for (scope, on_the_link) in [(WriteFilterScope::Link, 0), (WriteFilterScope::Session, 1)] {
            let sim = Sim::new(seed);
            let router = sim.stream_stand_in();
            let engine = open_member_under(
                &sim,
                SESSION_HOST,
                0xa1,
                |config| config.set_dial([format!("tcp/{STAND_IN_AT}")]),
                |policy| {
                    policy
                        .select_write_filter_scope(scope)
                        .expect("the test build keeps every value of write-filter-scope");
                },
            );
            let filter = engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    KEY,
                    &WireKey::literal(),
                    Some(InterestAsk {
                        mapping_id: 0,
                        suffix: Some(KEY),
                        aggregate: false,
                    }),
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            // The router ended its answer to the filter's Interest.
            sim.rest(&engine);
            let before = (router.seen(|s| s.pushes), sim.sent_to_group(GROUP_AT));
            let put = engine.publish_filtered(
                filter,
                b"x",
                wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
            );
            assert!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                "{scope:?}: {put:?}"
            );
            sim.rest(&engine);
            assert_eq!(
                (
                    router.seen(|s| s.pushes) - before.0,
                    sim.sent_to_group(GROUP_AT) - before.1
                ),
                (on_the_link, 1),
                "{scope:?}: (link, group) puts"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// A session a link of which states a rule of its own for the write filters
/// (`wz_session_core::link_settings::LinkWriteFilter`).
#[cfg(feature = "link-write-filter")]
mod by_link {
    use wz_capi_port::{FilteredPut, SessionDrive};
    use wz_session_core::link_settings::{LinkSettings, LinkStatements, LinkWriteFilter};
    use wz_session_core::policy::WriteFilterScope;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::WhatAmI;

    use super::super::sim::{each_seed, IpEngine as Engine, Sim, StandIn, STAND_IN_AT};
    use super::super::{CatchAll, Command, ROUTER_ZID};
    use super::{
        barrier, publisher_filter, pushes_of, put_each_way, sent_since, under, HEARD_BY_BOTH, KEY,
        SECOND_AT, SECOND_ROUTER_ZID,
    };
    use crate::EngineHold;

    /// A statement of `rule` alone.
    fn ruling(rule: LinkWriteFilter) -> LinkSettings {
        LinkSettings::default().with_write_filter(Some(rule))
    }

    /// What a session states of its two links: `first` for the endpoint the first is dialled at,
    /// `second` for the node at the second's end.
    fn statements([first, second]: [Option<LinkWriteFilter>; 2]) -> LinkStatements {
        let mut statements = LinkStatements::new();
        if let Some(rule) = first {
            statements
                .state(&format!("tcp/{STAND_IN_AT}"), ruling(rule))
                .expect("a link's statement");
        }
        if let Some(rule) = second {
            statements
                .state_node(&[SECOND_ROUTER_ZID; 4], ruling(rule))
                .expect("a node's statement");
        }
        statements
    }

    /// A peer under `scope` on two faces whose links state `rules`, the peers at their ends
    /// subscribed to [`HEARD_BY_BOTH`], the first to [`KEY`] too where `wanted`, each having ended
    /// its initial declarations and its answer to the publisher's filter on [`KEY`].
    fn on_two_links(
        sim: &Sim,
        scope: WriteFilterScope,
        rules: [Option<LinkWriteFilter>; 2],
        wanted: bool,
    ) -> ([StandIn; 2], EngineHold<Engine>, wz_capi_port::FilterId) {
        let far = WhatAmI::Peer;
        let first = sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, far, CatchAll::None);
        let second = sim.tcp_stand_in_announcing(SECOND_AT, SECOND_ROUTER_ZID, far, CatchAll::None);
        let config = sim
            .stream_config()
            .with(|config| crate::CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .stating(statements(rules));
        let engine = sim.open_ip_under(config, under(scope));
        engine
            .attach_face(&format!("tcp/{SECOND_AT}"))
            .expect("the second node is dialled");
        sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);
        let levels = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let (_hold, filter) = super::super::plain_put::way_with(&*engine, KEY, levels, |_| {});
        if wanted {
            first.send(Command::DeclareSubscriber(1, KEY));
        }
        for node in [&first, &second] {
            node.send(Command::DeclareSubscriber(2, HEARD_BY_BOTH));
            node.send(Command::FinishInitial);
        }
        sim.rest(&engine);
        ([first, second], engine, filter)
    }

    /// Each link is sent a publisher's put as it states, and as the session's scope says where it
    /// states nothing: `On` holds it back from a link whose own peer wants none of it, under
    /// `session` and `off` too, and `Off` sends it there under `link` and `peer-told`. A put no filter
    /// names is held back by none of them, as the scope alone says. The CONTROL of each scope is
    /// the pair of links that state nothing. Each put is made with options and bare, decided and
    /// as it was kept. Turned red by a face asked by the session's scope whatever its link states
    /// (`FilterMatch::link_takes`), a rule never said to the face's row (`say_facts`), or a scope
    /// of `off` whose filter asks the peers nothing (`DeclareRules::filters_ask_none`).
    #[test]
    fn a_put_goes_to_each_link_as_the_link_states() {
        use WriteFilterScope::{Link, Off, PeerTold, Session};
        let (on, off) = (Some(LinkWriteFilter::On), Some(LinkWriteFilter::Off));
        // Of four puts, one named by no filter.
        for (scope, rules, to_second) in [
            (Session, [None, None], 4),
            (Session, [None, on], 1),
            (Session, [on, None], 4),
            (Session, [None, off], 4),
            (Link, [None, None], 1),
            (Link, [None, off], 4),
            (Link, [on, None], 1),
            (Off, [None, None], 4),
            (Off, [None, on], 1),
            (Off, [on, None], 4),
            (PeerTold, [None, None], 0),
            (PeerTold, [None, off], 4),
            (PeerTold, [None, on], 1),
            (PeerTold, [on, None], 0),
        ] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let (nodes, engine, filter) = on_two_links(&sim, scope, rules, true);
                let before = pushes_of(&nodes);
                assert_eq!(put_each_way(&engine, filter, scope), 4);
                let sent = sent_since(&sim, &engine, &nodes, before);
                assert_eq!(sent, [4, to_second], "{scope:?} {rules:?}");
                SessionDrive::close(&*engine);
            });
        }
    }

    /// Where no peer wants a put, a link that states `Off` is sent it and the other is not, under
    /// `session` and `link` alike, and the entity's matching status says nothing matches; where no
    /// link states it, the CONTROL, the put is held back and goes nowhere. Turned red by a
    /// verdict that reads no link's rule (`Peers::unfiltered`), a status that reads one, or a link
    /// sent the put because the other's rule opened the filter (`EachLink::open`).
    #[test]
    fn a_link_that_states_no_filter_is_sent_a_put_nobody_wants_alone() {
        for scope in [WriteFilterScope::Session, WriteFilterScope::Link] {
            for (rules, to_second) in [
                ([None, None], 0),
                ([None, Some(LinkWriteFilter::On)], 0),
                ([None, Some(LinkWriteFilter::Off)], 1),
            ] {
                each_seed(|seed| {
                    let sim = Sim::new(seed);
                    let (nodes, engine, filter) = on_two_links(&sim, scope, rules, false);
                    let before = pushes_of(&nodes);
                    let put = engine.publish_filtered(
                        filter,
                        b"x",
                        wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
                    );
                    match to_second {
                        0 => assert!(
                            matches!(put, FilteredPut::Suppressed),
                            "{scope:?} {rules:?}: {put:?}"
                        ),
                        _ => assert!(
                            matches!(put, FilteredPut::Sent(Ok(_))),
                            "{scope:?} {rules:?}: {put:?}"
                        ),
                    }
                    assert!(
                        engine.write_filter_active(filter),
                        "{scope:?} {rules:?}: nothing matches"
                    );
                    let sent = sent_since(&sim, &engine, &nodes, before);
                    assert_eq!(sent, [0, to_second], "{scope:?} {rules:?}");
                    SessionDrive::close(&*engine);
                });
            }
        }
    }

    /// A link that states `On` is sent every put until its peer ends its answer to the filter's
    /// Interest, and none from the first put after it ended with nothing declared: the put kept for
    /// both is forgotten as the end arrives. Turned red by a peer asked its declarations before it
    /// told all it holds (`FilterMatch::link_takes`).
    #[test]
    fn a_link_that_states_a_filter_is_sent_every_put_until_its_peer_told_all() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let first = sim.stream_stand_in();
            let second = sim.tcp_stand_in(SECOND_AT, SECOND_ROUTER_ZID, CatchAll::None);
            let config = sim
                .stream_config()
                .stating(statements([None, Some(LinkWriteFilter::On)]));
            let engine = sim.open_ip_under(config, under(WriteFilterScope::Session));
            engine
                .attach_face(&format!("tcp/{SECOND_AT}"))
                .expect("the second router is dialled");
            sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);
            second.send(Command::MuteInterests);
            sim.rest(&engine);
            let filter = publisher_filter(&engine);
            first.send(Command::DeclareSubscriber(1, KEY));
            sim.rest(&engine);
            let nodes = [first, second];
            let puts = || {
                let before = pushes_of(&nodes);
                for _ in 0..2 {
                    let put = engine.publish_filtered(
                        filter,
                        b"x",
                        wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
                    );
                    assert!(matches!(put, FilteredPut::Sent(Ok(_))), "{put:?}");
                }
                sim.rest(&engine);
                let now = pushes_of(&nodes);
                [0, 1].map(|at| now[at] - before[at])
            };
            assert_eq!(puts(), [2, 2], "the second has not told");
            let asked = nodes[1].seen(|s| s.interest_ids.last().copied());
            nodes[1].send(Command::EndAnswer(asked.expect("it was asked")));
            sim.rest(&engine);
            assert_eq!(puts(), [2, 0], "the second told of nobody");
            barrier(&engine);
            SessionDrive::close(&*engine);
        });
    }

    /// A querier's get is asked on each link as the link states: under `session` of the link whose
    /// peer answers alone where the other states `On`, and under `link` of both where the other
    /// states `Off`. The CONTROLS are the links that state nothing. Turned red by a get that reads
    /// the session's scope alone (`Session::issue_order`). A build that asks no peer known to answer
    /// nothing (`get-asks-answerers`) leaves the other link out whatever it states: a link's
    /// statement is of the filter, and widens no get to a peer that has nothing to answer it.
    #[cfg(all(feature = "query", feature = "key-matching-listener"))]
    #[test]
    fn a_queriers_get_is_asked_on_each_link_as_the_link_states() {
        use wz_capi_port::{FilterPlane, ReplyCallback, WireKey};
        use wz_session_core::declare_form::InterestAsk;
        use wz_session_core::locality::Locality;
        use wz_session_core::reply_sink::ReplyRef;

        // The legs of a get no filter holds back: the second peer declared no queryable.
        let unheld = if cfg!(feature = "get-asks-answerers") {
            1
        } else {
            2
        };
        for (scope, rule, legs) in [
            (WriteFilterScope::Session, None, unheld),
            (WriteFilterScope::Session, Some(LinkWriteFilter::On), 1),
            (WriteFilterScope::Link, None, 1),
            (WriteFilterScope::Link, Some(LinkWriteFilter::Off), unheld),
        ] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let (nodes, engine, _) = on_two_links(&sim, scope, [None, rule], false);
                let filter = engine
                    .declare_write_filter(
                        FilterPlane::Queryables {
                            complete_required: false,
                        },
                        KEY,
                        &WireKey::literal(),
                        Some(InterestAsk {
                            mapping_id: 0,
                            suffix: Some(KEY),
                            aggregate: false,
                        }),
                        Locality::Remote,
                        None,
                    )
                    .expect("a session with ids left declares")
                    .id;
                nodes[0].send(Command::DeclareQueryable(3, KEY, false));
                sim.rest(&engine);
                let issued = engine.issue_get(
                    &wz_capi_port::GetOrder {
                        filter: Some(filter),
                        ..wz_capi_port::GetOrder::plain(
                            KEY,
                            &WireKey::literal(),
                            wz_capi_port::GetOf::Query(super::super::get::remote_get().ask()),
                        )
                    },
                    None,
                    ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
                );
                assert_eq!(issued, Ok(legs), "{scope:?} {rule:?}: the legs of the get");
                SessionDrive::close(&*engine);
            });
        }
    }

    /// The links a filter's writes go to are answered as the writes go: under `session` the link
    /// that states `On` and whose peer wants none is left out of them. Turned red by an answer that
    /// reads the session's scope alone (`Session::row_match`).
    #[cfg(feature = "filter-links")]
    #[test]
    fn the_links_a_filter_answers_are_those_its_puts_go_to() {
        each_seed(|seed| {
            for (rule, unnamed) in [(None, true), (Some(LinkWriteFilter::On), false)] {
                let sim = Sim::new(seed);
                let scope = WriteFilterScope::Session;
                let (_nodes, engine, filter) = on_two_links(&sim, scope, [None, rule], true);
                let links = engine
                    .write_filter_links(filter)
                    .expect("the filter stands");
                assert_eq!(links.routed_unnamed, unnamed, "{rule:?}: {links:?}");
                SessionDrive::close(&*engine);
            }
        });
    }

    /// A session that routes for other nodes sends its writes by its routing tables, so its open
    /// refuses a rule stated for a link or a node; one that states none, the CONTROL, is not
    /// refused for it. Turned red by an open that admits a rule no router reads (`admit_config`).
    #[cfg(feature = "router")]
    #[test]
    fn a_session_that_routes_is_refused_a_links_rule() {
        use wz_session_core::link_settings::LinkSettingsRefused;
        let refused = |rules| {
            let sim = Sim::new(1);
            let _node = sim.stream_stand_in();
            let config = sim
                .stream_config()
                .with(|config| crate::CoopConfig {
                    whatami: WhatAmI::Router,
                    ..config
                })
                .stating(statements(rules));
            let opened = sim.open_ip_keyed(
                super::super::sim::SESSION_HOST,
                config,
                under(WriteFilterScope::Session),
                crate::OpenKeyIds::none(),
            );
            matches!(
                opened.map(|engine| SessionDrive::close(&*engine)),
                Err(crate::OpenError::LinkSettings(
                    LinkSettingsRefused::RoutedWriteFilter
                ))
            )
        };
        assert!(!refused([None, None]), "CONTROL: nothing stated");
        for rules in [
            [Some(LinkWriteFilter::Off), None],
            [None, Some(LinkWriteFilter::On)],
        ] {
            assert!(refused(rules), "{rules:?}");
        }
    }
}

/// The groups: members of one in-memory group, stepped by the turns of [`Turns`].
#[cfg(all(feature = "group", feature = "app-transport"))]
mod groups {
    use std::sync::Arc;

    use wz_capi_port::group::GroupDeclarations;
    use wz_capi_port::{FilterPlane, FilteredPut, SessionDrive, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::policy::WriteFilterScope;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;

    use super::super::group_stack::{member_config, Network, Turns, WorldMember, GROUP};
    use super::super::sim::each_seed;
    use super::{under, KEY};
    use crate::EngineHold;

    /// A member of the group under `scope`, told as `declarations` says, stepped by `turns`.
    fn member(
        turns: &Turns,
        network: &Arc<Network>,
        id: u8,
        scope: WriteFilterScope,
        declarations: GroupDeclarations,
    ) -> EngineHold<WorldMember> {
        let mut config = member_config(id, GROUP);
        config.groups[0].declarations = declarations;
        turns
            .open_under(network, id, config, under(scope))
            .expect("it joins")
    }

    /// Whether a datagram `member` sent carries `bytes`.
    fn carried(network: &Network, member: u8, bytes: &[u8]) -> bool {
        network
            .datagrams
            .lock()
            .unwrap()
            .iter()
            .any(|(from, datagram)| {
                *from == member && datagram.windows(bytes.len()).any(|at| at == bytes)
            })
    }

    /// A publisher's write filter on [`KEY`].
    fn filter_of(engine: &WorldMember) -> wz_capi_port::FilterId {
        engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id
    }

    /// Under `link` a group the filters do not ask, whose members declare nothing to the session,
    /// is sent a filtered put no member declared a match for, as under `session`, the CONTROL:
    /// the filter's answer, which says nothing matches, holds nothing back there. Turned red by a
    /// match that leaves out a group no filter asks (`Reach::group`).
    #[test]
    fn under_link_a_group_the_filters_do_not_ask_gets_every_put() {
        each_seed(|seed| {
            for scope in [WriteFilterScope::Link, WriteFilterScope::Session] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let publisher = member(&turns, &network, 1, scope, GroupDeclarations::Entities);
                let filter = filter_of(&publisher);
                assert!(
                    publisher.write_filter_active(filter),
                    "{scope:?}: no member declared anything"
                );
                let put = publisher.publish_filtered(
                    filter,
                    b"scope-unasked-put",
                    wz_capi_port::FilteredWrite::Options(
                        &PublishOptions::put().with_locality(Locality::Remote),
                    ),
                );
                assert!(matches!(put, FilteredPut::Sent(_)), "{scope:?}: {put:?}");
                turns.until("the put to leave on the group", || {
                    carried(&network, 1, b"scope-unasked-put")
                });
                SessionDrive::close(&*publisher);
            }
        });
    }

    /// A group whose endpoint states a rule for the write filters is sent every filtered put under
    /// each, as one that states none: no member of it speaks for the others. Turned red by a match
    /// that asks a group by its row's rule (`Reach::group`), or an open that refuses the statement.
    #[cfg(feature = "link-write-filter")]
    #[test]
    fn a_group_that_states_a_rule_gets_every_put() {
        use wz_session_core::link_settings::{LinkSettings, LinkStatements, LinkWriteFilter};
        each_seed(|seed| {
            for rule in [LinkWriteFilter::On, LinkWriteFilter::Off] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let mut statements = LinkStatements::new();
                statements
                    .state(GROUP, LinkSettings::default().with_write_filter(Some(rule)))
                    .expect("a group's statement");
                let config = member_config(1, GROUP).stating(statements);
                let publisher = turns
                    .open_under(&network, 1, config, under(WriteFilterScope::Session))
                    .expect("it joins");
                let filter = filter_of(&publisher);
                let put = publisher.publish_filtered(
                    filter,
                    b"scope-ruled-put",
                    wz_capi_port::FilteredWrite::Options(
                        &PublishOptions::put().with_locality(Locality::Remote),
                    ),
                );
                assert!(matches!(put, FilteredPut::Sent(_)), "{rule:?}: {put:?}");
                turns.until("the put to leave on the group", || {
                    carried(&network, 1, b"scope-ruled-put")
                });
                SessionDrive::close(&*publisher);
            }
        });
    }

    /// A group the filters ask (`Mapped`) is sent every filtered put, before a member of it declared
    /// a match and after, under each scope that judges by declarations: what a member declared may
    /// be lost unseen, so nothing declared is no proof that no member wants it. The CONTROL is the
    /// matching status, which counts what was declared alone and says so at both puts. Turned red by a
    /// filter that holds a put back from a group for want of a member's declaration
    /// (`FilterJudging::grouped`, `Reach::group`).
    #[test]
    fn a_group_the_filters_ask_gets_every_put_whatever_its_members_declared() {
        each_seed(|seed| {
            for scope in [
                WriteFilterScope::Session,
                WriteFilterScope::Link,
                WriteFilterScope::PeerTold,
            ] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let [publisher, subscriber] =
                    [1, 2].map(|id| member(&turns, &network, id, scope, GroupDeclarations::Mapped));
                let filter = filter_of(&publisher);
                let sent = |payload: &'static [u8]| {
                    let put = publisher.publish_filtered(
                        filter,
                        payload,
                        wz_capi_port::FilteredWrite::Options(
                            &PublishOptions::put().with_locality(Locality::Remote),
                        ),
                    );
                    assert!(matches!(put, FilteredPut::Sent(_)), "{scope:?}: {put:?}");
                    turns.until("the put to leave on the group", || {
                        carried(&network, 1, payload)
                    });
                };
                assert!(
                    publisher.write_filter_active(filter),
                    "CONTROL: {scope:?}: no member declared a match yet"
                );
                sent(b"scope-undeclared-put");
                subscriber
                    .declare_entity_on_wire(
                        KEY,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::subscriber(
                            Locality::Any,
                            wz_capi_port::SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                        ),
                    )
                    .expect("a session with ids left declares");
                turns.until("the member's subscriber to be counted", || {
                    !publisher.write_filter_active(filter)
                });
                sent(b"scope-declared-put");
                SessionDrive::close(&*subscriber);
                SessionDrive::close(&*publisher);
            }
        });
    }

    /// A querier's get is asked on a group none of whose members declared a queryable, under each
    /// scope that judges by declarations, as a publisher's put is sent there: the declaration may be
    /// lost unseen. The CONTROL is the matching status, which says no member answers. Turned red by a
    /// filter that holds a get back from a group for want of a member's declaration
    /// (`FilterJudging::grouped`), or by a get whose legs leave the group out
    /// (`Session::issue_order`).
    #[cfg(feature = "query")]
    #[test]
    fn a_queriers_get_is_asked_on_a_group_whose_members_declared_no_queryable() {
        use wz_capi_port::ReplyCallback;
        use wz_session_core::reply_sink::ReplyRef;
        // What the get alone says: the filter's Interest names the key too.
        const ASKED: &[u8] = b"undeclared=asked";
        each_seed(|seed| {
            for scope in [
                WriteFilterScope::Session,
                WriteFilterScope::Link,
                WriteFilterScope::PeerTold,
            ] {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let [querier, silent] =
                    [1, 2].map(|id| member(&turns, &network, id, scope, GroupDeclarations::Mapped));
                let filter = querier
                    .declare_write_filter(
                        FilterPlane::Queryables {
                            complete_required: false,
                        },
                        KEY,
                        &WireKey::literal(),
                        None,
                        Locality::Remote,
                        None,
                    )
                    .expect("a session with ids left declares")
                    .id;
                turns.for_ms(200);
                assert!(
                    querier.write_filter_active(filter),
                    "CONTROL: {scope:?}: no member declared a queryable"
                );
                assert!(!querier.write_filter_holds_back(filter), "{scope:?}");
                let opts = super::super::get::remote_get().with_parameters_lent(ASKED);
                let issued = querier.issue_get(
                    &wz_capi_port::GetOrder {
                        filter: Some(filter),
                        ..wz_capi_port::GetOrder::plain(
                            KEY,
                            &WireKey::literal(),
                            wz_capi_port::GetOf::Query(opts.ask()),
                        )
                    },
                    None,
                    ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
                );
                assert_eq!(issued, Ok(1), "{scope:?}: one leg, the group");
                turns.until("the get to leave on the group", || {
                    carried(&network, 1, ASKED)
                });
                SessionDrive::close(&*silent);
                SessionDrive::close(&*querier);
            }
        });
    }
}

/// A peer lets its only subscriber of a publisher's key go and declares it again, another peer's
/// subscriber of the key standing beside it.
#[cfg(all(
    wz_filter_matches,
    wz_initial_final,
    feature = "connectivity",
    feature = "interest-answer"
))]
mod declared_again {
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{EntityRow, FilteredWrite, ListenerAsk, SubscriberSink};
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::qos::Priority;
    use wz_session_core::session_init_params::TxQueueConf;
    use wz_session_core::sink::SampleRef;

    use super::super::sim::HandedSession;
    use super::super::transport_mode::hear;
    use super::*;
    use crate::{CoopConfig, InitialFinal, OpenAsks};

    /// What the peer puts behind its declaration, on the link that carried it.
    const BEHIND_IT: &str = "demo/scope/behind";

    /// Put as the new declaration returned to its program, before the link carried it.
    const AS_IT_RETURNED: u8 = 2;

    /// Put once the publisher heard what the peer put behind the new declaration.
    const ONCE_TOLD: u8 = 3;

    /// How many times the world is turned where it does not rest.
    const TURNS: usize = 64;

    /// The other subscriptions declared on a full link, whose declarations come to more than the
    /// link's buffer holds, and the length of each one's key.
    const FILLERS: usize = 4;
    const FILLER_LEN: usize = 200;

    /// The writes the full link is given one at a time.
    const WRITES: usize = 8;

    /// Which of the two calls the program makes first.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum First {
        /// The retraction, which reaches the publisher before the declaration is made.
        Retracts,
        /// The declaration, the retraction right behind it.
        Declares,
        /// The declaration, then the retraction once the link took one more write.
        DeclaresThenRoom,
    }

    fn host(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
    }

    /// The peer at `host(last)` under `policy`, which ends its initial declarations to every peer
    /// where `ends` says so.
    fn peer(
        sim: &Sim,
        last: u8,
        stated: super::super::Stated,
        policy: SessionPolicy,
        ends: bool,
    ) -> HandedSession {
        sim.open_handed_under(
            host(last),
            stated
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    initial_final: if ends {
                        InitialFinal::EVERY_PEER_LINK
                    } else {
                        config.initial_final
                    },
                    ..config
                })
                .asking(|asks| OpenAsks {
                    zid: super::super::config_zid(0xa0 | last),
                    ..asks
                }),
            policy,
        )
    }

    /// A subscriber of `session` on [`KEY`], and the values it hears.
    fn subscribes(session: &HandedSession) -> (EntityRow, Arc<Mutex<Vec<u8>>>) {
        let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
        let into = heard.clone();
        let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            into.lock().unwrap().extend_from_slice(sample.payload);
        });
        let row = session
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(Locality::Any, sink),
            )
            .expect("the subscriber is declared")
            .id;
        (row, heard)
    }

    /// What the subscriber declared again hears of [`AS_IT_RETURNED`] and [`ONCE_TOLD`], the
    /// publisher's session under `scope` and the peers ending their initial declarations where
    /// `ends` says so. The other peer's subscriber hears both under each.
    fn heard_again(seed: u64, scope: WriteFilterScope, ends: bool, first: First) -> Vec<u8> {
        let sim = Sim::new(seed);
        let policy = under(scope);
        let client = super::super::client_config;
        let publisher = peer(
            &sim,
            2,
            client().listen(vec![format!("tcp/{}:0", host(2))]),
            policy,
            ends,
        );
        let to = crate::tests::listened(&publisher)
            .pop()
            .expect("one port is bound");
        let one = peer(&sim, 3, client().dial(vec![to.clone()]), policy, ends);
        let other = peer(&sim, 4, client().dial(vec![to]), policy, ends);
        sim.turns_until("both peers to be up", || publisher.faces_up() == 2);
        let (row, _) = subscribes(&one);
        let (_, beside) = subscribes(&other);
        let behind = hear(&publisher, BEHIND_IT);
        let filter = publisher_filter(&publisher);
        sim.turns_to_rest();
        let put = |value: u8| {
            let sent = publisher.publish_filtered(
                filter,
                &[value],
                FilteredWrite::Options(&PublishOptions::put()),
            );
            assert!(matches!(sent, FilteredPut::Sent(Ok(_))), "{sent:?}");
        };
        let again = match first {
            First::Retracts => {
                let _ = one.undeclare_entity(row);
                sim.turns_to_rest();
                subscribes(&one).1
            }
            // No link is full here, so the room changes nothing.
            First::Declares | First::DeclaresThenRoom => {
                let again = subscribes(&one).1;
                let _ = one.undeclare_entity(row);
                again
            }
        };
        put(AS_IT_RETURNED);
        one.publish_on_wire_all(
            BEHIND_IT,
            &WireKey::literal(),
            b"behind",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("the link carries the put");
        sim.turns_until(
            "the publisher to hear the put behind the declaration",
            || !behind.lock().unwrap().is_empty(),
        );
        put(ONCE_TOLD);
        sim.turns_to_rest();
        assert_eq!(
            *beside.lock().unwrap(),
            [AS_IT_RETURNED, ONCE_TOLD],
            "{scope:?}: the other peer's subscriber"
        );
        let heard = again.lock().unwrap().clone();
        heard
    }

    /// Once the publisher heard anything the peer sent behind its new declaration, every put
    /// reaches the subscriber, under each scope. A put made before the declaration arrived goes to
    /// a peer that said it holds nothing more where the scope sends to it all the same: under
    /// `session`, open for the other peer's subscriber, and under `link` to a peer that did not say
    /// it told all it holds. `link` and `peer-told` pass over a peer that said so.
    #[test]
    fn a_put_reaches_a_subscriber_declared_again_from_its_declaration_on() {
        each_seed(|seed| {
            for (scope, ends, heard) in [
                (WriteFilterScope::Link, true, &[ONCE_TOLD][..]),
                (WriteFilterScope::PeerTold, true, &[ONCE_TOLD]),
                (WriteFilterScope::Link, false, &[AS_IT_RETURNED, ONCE_TOLD]),
                (
                    WriteFilterScope::Session,
                    true,
                    &[AS_IT_RETURNED, ONCE_TOLD],
                ),
            ] {
                assert_eq!(
                    heard_again(seed, scope, ends, First::Retracts),
                    heard,
                    "{scope:?}, the initial declarations ended: {ends}"
                );
            }
        });
    }

    /// What the only subscriber of the key, or the one declared in its place, hears of the puts
    /// made while its link takes what the program said one write at a time, and how many puts
    /// were made, its two calls in the order `first` says. The link is full as the program
    /// declares other keys and then replaces the subscriber, so its queue of one refuses what the
    /// two calls say, which is owed. The publisher holds `quota` declarations of a peer where one
    /// is stated.
    fn heard_across_a_full_link(
        seed: u64,
        scope: WriteFilterScope,
        ends: bool,
        first: First,
        quota: Option<usize>,
    ) -> (Vec<u8>, u8) {
        let sim = Sim::new(seed);
        let policy = under(scope);
        let client = super::super::client_config;
        let listens = client().listen(vec![format!("tcp/{}:0", host(2))]);
        let listens = match quota {
            Some(quota) => listens.under(super::super::entity_tables::lowered(|limits| {
                limits.select_max_remote_decls(Quota::at_most(quota))
            })),
            None => listens,
        };
        let publisher = peer(&sim, 2, listens, policy, ends);
        let to = crate::tests::listened(&publisher)
            .pop()
            .expect("one port is bound");
        let at: SocketAddr = to
            .strip_prefix("tcp/")
            .and_then(|at| at.parse().ok())
            .expect("a tcp address");
        // The subscriber's link queues one message and no more, and a message its link has no
        // room for is given up on at once, the session kept.
        let narrow = client().dial(vec![to]).with(|config| CoopConfig {
            tx_queue: TxQueueConf {
                sizes: [1; Priority::NUM],
                batching: false,
                wait_before_close_us: 1_000,
                expiry_keeps_session: true,
                ..config.tx_queue
            },
            ..config
        });
        let one = peer(&sim, 3, narrow, policy, ends);
        sim.turns_until("the peer to be up", || publisher.faces_up() == 1);
        let (row, old) = subscribes(&one);
        let filter = publisher_filter(&publisher);
        sim.turns_to_rest();
        let mut puts = 0;
        let mut put = || {
            puts += 1;
            let sent = publisher.publish_filtered(
                filter,
                &[puts],
                FilteredWrite::Options(&PublishOptions::put()),
            );
            assert!(
                matches!(sent, FilteredPut::Sent(Ok(_)) | FilteredPut::Suppressed),
                "{sent:?}"
            );
            // The world does not rest while a link is full, so it is turned a fixed many times,
            // more than carry everything the link has room for.
            for _ in 0..TURNS {
                sim.turn();
            }
        };
        sim.withhold_room(at);
        for filler in 0..FILLERS {
            let key = format!("demo/filler/{filler}/{}", "f".repeat(FILLER_LEN));
            let _ = one
                .declare_entity_on_wire(
                    &key,
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                    ),
                )
                .expect("the subscriber is declared");
        }
        let again = match first {
            First::Declares => {
                let again = subscribes(&one).1;
                let _ = one.undeclare_entity(row);
                again
            }
            First::DeclaresThenRoom => {
                let again = subscribes(&one).1;
                super::super::sim::room_for_one_write(at);
                for _ in 0..TURNS {
                    sim.turn();
                }
                let _ = one.undeclare_entity(row);
                again
            }
            First::Retracts => {
                let _ = one.undeclare_entity(row);
                subscribes(&one).1
            }
        };
        put();
        for _ in 0..WRITES {
            super::super::sim::room_for_one_write(at);
            put();
        }
        sim.give_room(at);
        sim.turns_to_rest();
        put();
        let mut heard = old.lock().unwrap().clone();
        heard.extend_from_slice(&again.lock().unwrap());
        heard.sort_unstable();
        heard.dedup();
        (heard, puts)
    }

    /// A program that replaces its only subscriber while its link is full misses nothing made once
    /// both calls returned, whichever it made first: the retraction does not reach the peer ahead
    /// of the declaration that stands in its place. Nor at a peer that has room for no more
    /// declarations than it holds, which misses the one told ahead and holds nothing back.
    #[test]
    fn a_retraction_does_not_overtake_the_declaration_that_replaces_it() {
        // A build whose domain is one value states no lower quota.
        let full = FILLERS + 1;
        let lowers = wz_session_core::limits::SessionLimits::defaults()
            .select_max_remote_decls(Quota::at_most(full))
            .is_ok();
        each_seed(|seed| {
            for scope in [
                WriteFilterScope::Link,
                WriteFilterScope::PeerTold,
                WriteFilterScope::Session,
            ] {
                for (ends, first, quota) in [true, false].into_iter().flat_map(|ends| {
                    [First::Retracts, First::Declares, First::DeclaresThenRoom]
                        .into_iter()
                        .flat_map(move |first| {
                            [None, lowers.then_some(full)].map(|quota| (ends, first, quota))
                        })
                }) {
                    let (heard, puts) = heard_across_a_full_link(seed, scope, ends, first, quota);
                    assert_eq!(
                        heard,
                        (1..=puts).collect::<Vec<u8>>(),
                        "{scope:?}, ends {ends}, {first:?}, quota {quota:?}"
                    );
                }
            }
        });
    }

    /// A program that declares the new subscriber before it lets the old one go misses nothing,
    /// under each scope: the peer has a subscriber of the key declared all along.
    #[test]
    fn a_subscriber_declared_before_the_old_one_goes_misses_no_put() {
        each_seed(|seed| {
            for scope in [
                WriteFilterScope::Link,
                WriteFilterScope::PeerTold,
                WriteFilterScope::Session,
            ] {
                assert_eq!(
                    heard_again(seed, scope, true, First::Declares),
                    [AS_IT_RETURNED, ONCE_TOLD],
                    "{scope:?}"
                );
            }
        });
    }
}

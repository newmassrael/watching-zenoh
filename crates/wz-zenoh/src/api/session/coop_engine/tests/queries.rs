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
// derivative and a modified one: what is here are this crate's own tests of the queries two
// peers of the cooperative engine ask each other; upstream has no file of them, and none of them
// is upstream's.

//! The queries of two sessions of the cooperative engine: a get and a querier's get answered across
//! the link, a get that ends with its querier, and what a querier's matching counts. The sessions
//! meet in the simulated world (`crate::api::sim_world`), each test under each seed of the run, so a
//! get is asked once, when the other session's queryable is known to have reached it.

use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wz_capi_coop::EngineHold;
use wz_capi_port::{EngineHolder, ListenerAsk, QueryableSink, SessionApi, WireKey};
use wz_host_test_support::seeds::each_seed;
use wz_session_core::locality::Locality;
use wz_session_core::query_sink::QueryRef;
use zenoh_core::Wait;

use super::two_peers::told;
use crate::api::{session::Engine, sim_world::World};

/// A queryable of `session` on `key` that answers each query with `answer`, on the query's key.
pub(super) fn answering(
    session: &crate::Session,
    key: &str,
    answer: &'static str,
) -> crate::query::Queryable<()> {
    session
        .declare_queryable(key)
        .callback(move |query| {
            let key = query.key_expr().clone();
            query.reply(key, answer).wait().expect("replies");
        })
        .wait()
        .expect("declares")
}

/// The payload of each reply `replies` holds, which are over.
fn ended(replies: &crate::handlers::FifoChannelHandler<crate::query::Reply>) -> Vec<String> {
    let answers = replies
        .try_iter()
        .map(|reply| {
            let sample = reply.result().expect("a sample");
            String::from_utf8_lossy(&sample.payload().to_bytes()).into_owned()
        })
        .collect();
    assert!(replies.is_disconnected(), "the get is over");
    answers
}

/// The payloads a get of `selector` from `from` is answered with, asked once and over by the time
/// the world rests.
pub(super) fn answers(world: &World, from: &crate::Session, selector: &str) -> Vec<String> {
    let replies = from.get(selector).wait().expect("asks");
    world.turns_to_rest();
    ended(&replies)
}

/// What `querier`'s matching status says now.
fn matching(querier: &crate::query::Querier<'_>) -> bool {
    querier
        .matching_status()
        .wait()
        .expect("a matching status")
        .matching()
}

/// A matching listener of `querier`, and what it is told.
fn listening(
    querier: &crate::query::Querier<'_>,
) -> (crate::matching::MatchingListener<()>, Receiver<bool>) {
    let (teller, statuses) = channel();
    let teller = Mutex::new(teller);
    let listener = querier
        .matching_listener()
        .callback(move |status: crate::matching::MatchingStatus| {
            let _ = teller.lock().unwrap().send(status.matching());
        })
        .wait()
        .expect("a matching listener");
    (listener, statuses)
}

/// A get of either session is answered by the other's queryable, and by its own; once the
/// queryable is undeclared, a get of it from either ends with no reply. Turned red by a query the
/// engine is not handed, a reply the queryable's sink cannot send through its hold of the engine,
/// or an undeclaration that leaves the queryable asked.
#[test]
fn a_get_is_answered_by_the_queryables_of_both_sessions() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        for (from, to, key) in [
            (&dialler, &listener, "lab/coop/ask-in"),
            (&listener, &dialler, "lab/coop/ask-out"),
        ] {
            let queryable = answering(to, key, "answer");
            world.turns_to_rest();
            assert_eq!(answers(&world, from, key), ["answer"], "across the link");
            assert_eq!(answers(&world, to, key), ["answer"], "by its own session");
            queryable.undeclare().wait().expect("undeclares");
            world.turns_to_rest();
            for asker in [from, to] {
                assert_eq!(answers(&world, asker, key), [""; 0], "undeclared");
            }
        }
    });
}

/// A query whose row counts no more keeps is answered in its callback, and once nothing holds it a
/// reply through the callback's copy of it is an error to its maker, who would take it as sent.
/// CONTROL: while the row's own keeps hold the query, that copy still answers. Turned red by a
/// refused keep that answers nothing and says it did.
#[test]
fn a_query_past_the_keeps_its_row_counts_is_answered_or_its_reply_refused() {
    /// The keeps the row of one query counts.
    const COUNTED: usize = u8::MAX as usize;
    let key = "lab/coop/counted";
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let Engine::Coop(coop) = &*listener.0.engine;
        let engine = coop.drive.engine_hold();
        // A queryable of the engine's own, asked first, takes every keep the row counts.
        let kept = Arc::new(Mutex::new(Vec::new()));
        let keeping = {
            let kept = Arc::clone(&kept);
            let handle = EngineHolder::downgrade(engine);
            let sink = QueryableSink::shared(move |_: &QueryRef<'_>, row, _| {
                let engine = <EngineHold<_> as EngineHolder>::upgrade(&handle).expect("open");
                let rows = (0..COUNTED).map(|_| SessionApi::keep_query(&*engine, row));
                kept.lock().unwrap().extend(rows);
            });
            let order = ListenerAsk::queryable(Locality::Any, false, false, sink);
            SessionApi::declare_entity_on_wire(&**engine, key, WireKey::literal(), None, order)
                .expect("declares")
        };
        let held = Arc::new(Mutex::new(None));
        let _queryable = listener
            .declare_queryable(key)
            .callback({
                let held = Arc::clone(&held);
                move |query| {
                    let answered = query.reply(key, "now").wait();
                    answered.expect("a reply made in the callback goes out");
                    *held.lock().unwrap() = Some(query);
                }
            })
            .wait()
            .expect("declares");
        world.turns_to_rest();
        let replies = dialler
            .get(key)
            .target(crate::query::QueryTarget::All)
            .consolidation(crate::query::ConsolidationMode::None)
            .wait()
            .expect("asks");
        world.turns_to_rest();
        let kept: Vec<_> = core::mem::take(&mut *kept.lock().unwrap());
        let kept: Vec<_> = kept.into_iter().map(|row| row.expect("counted")).collect();
        assert_eq!(kept.iter().flatten().count(), COUNTED, "CONTROL: all kept");
        let query = held.lock().unwrap().take().expect("the query came");
        query.reply(key, "held").wait().expect("CONTROL: held yet");
        for row in kept.into_iter().flatten() {
            SessionApi::release_query(&**engine, row);
        }
        query
            .reply(key, "lost")
            .wait()
            .expect_err("a reply to a query nothing holds is refused");
        world.turns_to_rest();
        assert_eq!(ended(&replies), ["now", "held"]);
        SessionApi::undeclare_entity(&**engine, keeping.id);
    });
}

/// The value and the attachment a get states reach the other session's queryable whole. CONTROL: a
/// get that states neither is handed on with neither. Turned red by a query written without one of
/// them, or by a queryable's sink that hands on another's bytes.
#[test]
fn a_gets_value_and_attachment_reach_the_other_sessions_queryable() {
    let (value, attachment) = (vec![0x5Cu8; 4096], vec![0xA7u8; 2048]);
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let (teller, asked) = channel();
        let teller = Mutex::new(teller);
        let _queryable = listener
            .declare_queryable("lab/coop/valued")
            .callback(move |query| {
                let read = |bytes: &crate::bytes::ZBytes| bytes.to_bytes().into_owned();
                let _ = teller
                    .lock()
                    .unwrap()
                    .send((query.payload().map(read), query.attachment().map(read)));
            })
            .wait()
            .expect("declares");
        world.turns_to_rest();
        let _valued = dialler
            .get("lab/coop/valued")
            .payload(value.clone())
            .attachment(attachment.clone())
            .wait()
            .expect("asks");
        world.turns_to_rest();
        // Not `assert_eq!`, which would write the bytes out.
        assert!(
            told(&asked) == [(Some(value.clone()), Some(attachment.clone()))],
            "both, whole"
        );
        let _bare = dialler.get("lab/coop/valued").wait().expect("asks");
        world.turns_to_rest();
        assert!(told(&asked) == [(None, None)], "CONTROL: stated neither");
    });
}

/// A querier of one session is answered by the other's queryable, as a get of the session is, and
/// its undeclaration ends a get of it that is still under way, the world's time standing still, so
/// long before the get's own timeout. Turned red by a querier the engine refuses, or an
/// undeclaration that does not end the gets the querier owns.
#[test]
fn a_querier_asks_as_a_get_does_and_its_undeclaration_ends_its_gets() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let _queryable = answering(&listener, "lab/coop/querier", "answer");
        // It keeps each query and answers none, so a get of it stays under way until its timeout
        // or its end.
        let (keep, held) = channel();
        let keep = Mutex::new(keep);
        let _holding = listener
            .declare_queryable("lab/coop/held")
            .callback(move |query| {
                let _ = keep.lock().unwrap().send(query);
            })
            .wait()
            .expect("declares");
        world.turns_to_rest();
        let querier = dialler
            .declare_querier("lab/coop/querier")
            .wait()
            .expect("declares a querier");
        let replies = querier.get().wait().expect("asks");
        world.turns_to_rest();
        assert_eq!(ended(&replies), ["answer"], "the querier's get");

        let querier = dialler
            .declare_querier("lab/coop/held")
            .timeout(Duration::from_secs(30))
            .wait()
            .expect("declares a querier");
        let replies = querier.get().wait().expect("asks");
        world.turns_to_rest();
        let _query = held.try_recv().expect("the get reached the queryable");
        assert!(
            matches!(replies.try_recv(), Ok(None)),
            "CONTROL: the get is under way before the undeclaration"
        );
        querier.undeclare().wait().expect("undeclares");
        assert_eq!(ended(&replies), [""; 0], "the get of an undeclared querier");
    });
}

/// A querier's matching listener is told when a peer's queryable on its key comes and when it goes,
/// once each, and its matching status reads the same, as a publisher's follow a peer's subscriber.
/// Turned red by a querier the engine refuses, or a matching of queryables that does not count what
/// the peers declared.
#[test]
fn a_queriers_matching_follows_a_peers_queryable() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, dialler] = world.two_peers(["", ""]);
        let key = "lab/coop/querier-matched";
        let querier = dialler.declare_querier(key).wait().expect("declares");
        let (_listening, statuses) = listening(&querier);
        world.turns_to_rest();
        assert!(!matching(&querier), "nothing answers yet");
        assert_eq!(told(&statuses), [false; 0]);
        let queryable = answering(&listener, key, "answer");
        world.turns_to_rest();
        assert_eq!(told(&statuses), [true]);
        assert!(matching(&querier), "a peer's queryable matches");
        queryable.undeclare().wait().expect("undeclares");
        world.turns_to_rest();
        assert_eq!(told(&statuses), [false]);
        assert!(!matching(&querier), "the peer's queryable is gone");
    });
}

/// A querier's matching status and its listener count a peer's queryable as the session's
/// `querier-matching-includes` says: under zenoh's preset, which turns it on, only one whose
/// key includes the querier's, and under a document that turns it off every one the querier's
/// get reaches, which is sent alike under both. Turned red by an engine that counts the
/// peers' queryables one way whatever the policy (`Peers::matching_declares`), or by a preset
/// of zenoh's that leaves the policy off.
#[cfg(feature = "open-policies")]
#[test]
fn a_queriers_matching_counts_a_peers_queryable_as_the_policy_says() {
    use crate::api::config::Config;

    each_seed(|seed| {
        let world = World::seeded(seed);
        let [listener, including] = world.two_peers(["", ""]);
        assert!(
            including
                .resolved_policies()
                .policy
                .querier_matching_includes(),
            "zenoh's preset counts by inclusion"
        );
        let mut document = Config::from_json5(&format!(
            r#"{{ mode: "peer", connect: {{ endpoints: ["{}"] }} }}"#,
            World::locator(0)
        ))
        .expect("a configuration zenoh reads");
        document
            .state_policy("querier-matching-includes", "off")
            .expect("a hosted build holds both values");
        let meeting = world
            .open(document)
            .expect("the peer of the other rule opens");
        let (wide, part) = ("lab/coop/included/**", "lab/coop/included/part");
        let querier = including.declare_querier(wide).wait().expect("declares");
        let exact = including.declare_querier(part).wait().expect("declares");
        let control = meeting.declare_querier(wide).wait().expect("declares");
        let (_listening, statuses) = listening(&querier);
        let _narrow = answering(&listener, part, "part");
        world.turns_to_rest();
        assert!(
            matching(&exact),
            "CONTROL: the queryable reached the session"
        );
        assert!(
            !matching(&querier),
            "a queryable on a part of the querier's key is counted"
        );
        assert!(
            matching(&control),
            "CONTROL: with the policy off the same queryable is counted"
        );
        assert_eq!(
            answers(&world, &including, wide),
            ["part"],
            "the get reaches the queryable its status does not count"
        );
        assert_eq!(told(&statuses), [false; 0], "nor does its listener");
        let whole = answering(&listener, wide, "whole");
        world.turns_to_rest();
        assert_eq!(told(&statuses), [true]);
        assert!(matching(&querier), "a queryable on the whole key matches");
        whole.undeclare().wait().expect("undeclares");
        world.turns_to_rest();
        assert_eq!(
            told(&statuses),
            [false],
            "the narrower queryable that stands is not counted"
        );
        assert!(!matching(&querier));
    });
}

/// A get no peer can answer is over as it is asked, with no turn of the session made: its one peer
/// told all it declares, and none of it meets the key. CONTROL: a get whose key a queryable of that
/// peer meets is pending until the peer's answer is read. Turned red by a get asked of every peer
/// (`leave_out_the_silent` not asked), which waits for the end of an answer the peer has none of: in a
/// callback of that peer's link, until the get's timeout.
#[test]
fn a_get_no_peer_can_answer_is_over_as_it_is_asked() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [asker, peer] = world.two_peers(["", ""]);
        let _queryable = answering(&peer, "lab/some/a", "answer");
        world.turns_to_rest();
        let unanswered = asker.get("lab/none/*").wait().expect("asks");
        assert_eq!(ended(&unanswered), Vec::<String>::new());
        let pending = asker.get("lab/some/*").wait().expect("asks");
        assert!(!pending.is_disconnected(), "CONTROL: the peer is asked");
        world.turns_to_rest();
        assert_eq!(ended(&pending), ["answer"]);
    });
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a face is told in turns (`replay_turns`), read off its link at each instant of a clock the
//! test moves.

use std::sync::atomic::{AtomicU64, Ordering};

use super::taken_over::{HeldByPeer, ToldBefore};
use super::test_session::TestFace;
use super::test_session::TestRouter as RouterForwarder;
use super::test_session::{recording_actions, RecordingLinkDriver};
use super::*;
use crate::gateway_handover::Handover;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::limits::SessionLimits;
use wz_session_core::network_message::parse_frame_payload;
use wz_session_core::policy::{DeclarationSyncFinalInBurst, DeclarationSyncPacing, SessionPolicy};
use wz_session_core::replay_pacing::ReplayPacing;

const WIRE_PEER: u8 = 0b01;
const FACE: FaceId = FaceId(1);
/// The interval between two turns, in microseconds of the router's clock.
const TURN_US: u64 = 10_000;

/// A peer node whose session paces what it tells, `burst` a turn, with its clock at 0; none in a
/// build that reaches no pace.
fn paced_node(
    burst: usize,
    state: impl FnOnce(&mut SessionPolicy),
) -> Option<(RouterForwarder, Arc<AtomicU64>)> {
    if !ReplayPacing::REACHABLE {
        return None;
    }
    let mut policy = SessionPolicy::defaults();
    policy
        .select_declaration_sync_pacing(DeclarationSyncPacing::On)
        .expect("a build that reaches a pace");
    state(&mut policy);
    let mut limits = SessionLimits::defaults();
    limits
        .select_declaration_sync_burst_messages(burst)
        .expect("a test build takes a burst");
    limits
        .select_declaration_sync_interval_ms(TURN_US as usize / 1_000)
        .expect("a test build takes an interval");
    let (clock, now_us) = super::test_engine::scripted_clock();
    let node = RouterForwarder::for_node_with_clock_keyed(
        WhatAmI::Peer,
        Zid::from_slice(&[0x05]),
        clock,
        wz_node_time::node_clock::TimestampingEnabled::default(),
        &policy,
        &wz_session_core::limits::RuntimeLimits::BUILD,
        TEST_KEYS,
    )
    .with_limits(&limits);
    Some((node, now_us))
}

/// A session whose remote is a peer, and what its link was given.
fn peer() -> (TestFace, Arc<RecordingLinkDriver>) {
    let (actions, sink) = recording_actions();
    let zid = wz_session_core::session_zid::SessionZid::new(&[0xAA]).expect("a zid");
    actions.fact_remote_peer_zid(|held| *held = Some(zid));
    actions.fact_peer_whatami(|held| *held = Some(WIRE_PEER));
    (TestFace::new(actions), sink)
}

/// What the link was told since the last look, in order: a declaration by its key, an end of one by
/// its id and the end of an interest by the interest's.
fn said(sink: &RecordingLinkDriver) -> Vec<String> {
    let messages: Vec<NetworkMessage> = (0..sink.frame_count())
        .filter_map(|at| match parse_inbound(&sink.frame_bytes(at)) {
            Ok(InboundFrame::Frame { payload, .. }) => parse_frame_payload(&payload).ok(),
            _ => None,
        })
        .flatten()
        .collect();
    sink.reset();
    let one = |message: &NetworkMessage| {
        let NetworkMessage::Declare(declare) = message else {
            return None;
        };
        let facts = JudgedFacts::of_message(message, true);
        let key = resolve_governed_keyexpr(&facts, &Default::default()).unwrap_or_default();
        Some(match &declare.body {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(_) => format!("sub {key}"),
            DeclareOwnedVariant::CodecZenohDeclQueryable(_) => format!("qabl {key}"),
            DeclareOwnedVariant::CodecZenohUndeclSubscriber(u) => format!("unsub {}", u.id),
            DeclareOwnedVariant::CodecZenohUndeclQueryable(u) => format!("unqabl {}", u.id),
            DeclareOwnedVariant::CodecZenohDeclFinal(_) => {
                let of = declare.interest_id.as_option().copied();
                format!("end {}", of.expect("an end names its interest"))
            }
            _ => "other".to_owned(),
        })
    };
    messages.iter().filter_map(one).collect()
}

/// What the link is told by the tick at `at_us`.
fn told_at(
    node: &RouterForwarder,
    now_us: &AtomicU64,
    at_us: u64,
    sink: &RecordingLinkDriver,
) -> Vec<String> {
    now_us.store(at_us, Ordering::SeqCst);
    node.tick_due();
    said(sink)
}

fn host(node: &RouterForwarder, id: EntityId, key: &str) {
    node.host_subscriber(id, key, Box::new(|_| {}));
}

/// A face that comes up is told a burst at once and the next an interval later, and the end of the
/// initial declarations in the last one's turn, or in one of its own where a full burst has no room
/// for it; what is declared after all of it is told at once. Turned red by a face told everything as
/// it comes up (`OnTables::begin_replay`), by a turn before its time (`ReplayTurns::due`), by an end
/// in an early turn, or by a replay that never ends (`OnTables::take_replay_turns`).
#[test]
fn a_face_that_comes_up_is_told_a_burst_an_interval() {
    use DeclarationSyncFinalInBurst::{Off, On};
    for place in [Off, On] {
        let Some((node, now_us)) = paced_node(2, |policy| {
            policy
                .select_declaration_sync_final_in_burst(place)
                .expect("a test build takes both places of the end");
        }) else {
            return;
        };
        for id in 1..=4 {
            host(&node, id, &format!("demo/{id}"));
        }
        let (face, sink) = peer();
        crate::router_inbound::RouterInbound::register(&node, FACE, &face);
        let mut told = said(&sink);
        assert_eq!(told.len(), 2, "{place:?}: a burst as it comes up: {told:?}");
        assert_eq!(node.replay_due_us(), Some(TURN_US), "{place:?}");

        let early = told_at(&node, &now_us, TURN_US - 1, &sink);
        assert_eq!(early, Vec::<String>::new(), "{place:?}: before its time");
        let mut second = told_at(&node, &now_us, TURN_US, &sink);
        let third = told_at(&node, &now_us, 2 * TURN_US, &sink);
        let (with_the_last, alone) = match place {
            Off => (second.pop(), third),
            On => (Some("end 0".to_owned()), third),
        };
        assert_eq!(with_the_last.as_deref(), Some("end 0"), "{place:?}");
        let alone_is: &[&str] = if place == On { &["end 0"] } else { &[] };
        assert_eq!(alone, alone_is, "{place:?}");
        assert_eq!(second.len(), 2, "{place:?}: the second burst: {second:?}");
        told.extend(second);
        told.sort();
        let all = ["sub demo/1", "sub demo/2", "sub demo/3", "sub demo/4"];
        assert_eq!(told, all, "{place:?}: each once");

        assert_eq!(node.replay_due_us(), None, "{place:?}: none waits");
        host(&node, 5, "demo/5");
        assert_eq!(said(&sink), ["sub demo/5"], "{place:?}: at once");
    }
}

/// What the node says while a face waits for its turns is said behind them, and an entity that goes
/// before the face was told of it is said nothing of. Turned red by an end that goes at once, by one
/// sent of what the face was never told (`Replay::take_back`), or by an entity the face holds let go
/// of with no word (`Replay::told`).
#[test]
fn what_is_said_between_the_turns_goes_behind_them() {
    let Some((node, now_us)) = paced_node(1, |_| {}) else {
        return;
    };
    let keys: [(EntityId, &str); 3] = [(1, "demo/1"), (2, "demo/2"), (3, "demo/3")];
    for (id, key) in keys {
        host(&node, id, key);
    }
    let (face, sink) = peer();
    crate::router_inbound::RouterInbound::register(&node, FACE, &face);
    let first = said(&sink);
    assert_eq!(first.len(), 1, "one a turn: {first:?}");
    let is_told = |key: &str| first[0] == format!("sub {key}");
    let told: Vec<EntityId> = keys
        .into_iter()
        .filter(|(_, key)| is_told(key))
        .map(|(id, _)| id)
        .collect();
    let wait: Vec<(EntityId, &str)> = keys.into_iter().filter(|(_, key)| !is_told(key)).collect();
    assert_eq!((told.len(), wait.len()), (1, 2), "{first:?}");
    let (gone, stays) = (wait[0].0, wait[1].1);
    assert!(node.unhost_subscriber(gone));
    assert!(node.unhost_subscriber(told[0]));
    host(&node, 4, "demo/4");
    assert_eq!(
        said(&sink),
        Vec::<String>::new(),
        "nothing between the turns"
    );

    let turn = |at| told_at(&node, &now_us, at * TURN_US, &sink);
    assert_eq!(turn(1), [format!("sub {stays}"), "end 0".to_owned()]);
    assert_eq!(turn(2), ["unsub 1"]);
    assert_eq!(turn(3), ["sub demo/4"]);
    assert_eq!(node.replay_due_us(), None);
}

/// A face taken over from the session goes on in turns from what the session told it: what it holds
/// is ended by its id though a change of it waits. Turned red by a face taken over told everything at
/// once, by one whose turns never come (`OnTables::settle`), or by what it holds taken for what it
/// was never told (`OnTables::replay_after`: no `unqabl 4`).
#[test]
fn a_face_taken_over_goes_on_in_turns() {
    let Some((node, now_us)) = paced_node(1, |_| {}) else {
        return;
    };
    let before = HeldByPeer {
        declared: vec![ToldBefore {
            kind: EntityKind::Queryable,
            complete: false,
            id: 4,
            keyexpr: Some("demo/q".to_owned()),
        }],
        ..HeldByPeer::default()
    };
    let (face, sink) = peer();
    node.take_over(FACE, &face, Handover::default());
    node.go_on_from(FACE, &before);
    host(&node, 11, "demo/first");
    node.host_queryable(12, "demo/q", true, Box::new(|_, _, _| {}));
    node.settle(FACE, &before);
    assert_eq!(said(&sink), ["sub demo/first"], "one a turn");
    assert!(node.unhost_queryable(12));

    let turn = |at| told_at(&node, &now_us, at * TURN_US, &sink);
    assert_eq!(turn(1), ["qabl demo/q", "end 0"]);
    assert_eq!(turn(2), ["unqabl 4"]);
    assert_eq!(node.replay_due_us(), None);
}

/// A face that leaves while it waits for its turns is told nothing more and holds none up. Turned red
/// by a turn that asks for the face it was given to (`OnTables::take_replay_turns`).
#[test]
fn a_face_that_left_has_no_turn() {
    let Some((node, now_us)) = paced_node(1, |_| {}) else {
        return;
    };
    for id in 1..=2 {
        host(&node, id, &format!("demo/{id}"));
    }
    let (face, sink) = peer();
    crate::router_inbound::RouterInbound::register(&node, FACE, &face);
    assert_eq!(said(&sink).len(), 1);
    crate::router_inbound::RouterInbound::deregister(&node, FACE);
    let after = told_at(&node, &now_us, TURN_US, &sink);
    assert_eq!(after, Vec::<String>::new());
    assert_eq!(node.replay_due_us(), None);
}

/// A client told unasked what its node holds is told it in turns, and the end of a liveliness get it
/// asks meanwhile comes behind them: it speaks of what was declared before it. Turned red by an answer
/// that overtakes the declarations that wait (`OnTables::egress_in_turn`).
#[cfg(feature = "routing-token-tables")]
#[test]
fn an_answer_goes_behind_the_declarations_that_wait() {
    use wz_session_core::interest_build::{build_interest_propagated_as, InterestKinds};
    use wz_session_core::policy::InterestAnswer;
    const ASKED: u64 = 9;
    let Some((node, now_us)) = paced_node(1, |policy| {
        policy
            .select_interest_answer(InterestAnswer::Off)
            .expect("the router's tests carry the answer");
    }) else {
        return;
    };
    for id in 1..=2 {
        host(&node, id, &format!("demo/{id}"));
    }
    let sink = super::policy_tests::client_of(&node, FACE, 0xC2);
    let first = said(&sink);
    assert_eq!(first.len(), 1, "one a turn: {first:?}");
    let (kinds, asked) = (InterestKinds::TOKENS, (0, Some("live/**")));
    let ask = build_interest_propagated_as(ASKED, kinds, false, true, false, Some(asked));
    let ask = NetworkMessage::Interest(ask.expect("an interest"));
    route_frame_lent(&node, FACE, &[ask], true, Priority::DEFAULT);
    assert_eq!(said(&sink), Vec::<String>::new(), "no end before them");
    let turn = told_at(&node, &now_us, TURN_US, &sink);
    assert_eq!(turn.len(), 3, "{turn:?}");
    assert_eq!(turn[1..], ["end 0", "end 9"]);
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When the router of a peer node tells a new gateway what the node declares
//! (`behind_gateways`): each test registers two gateways and reads what the second's link was
//! given.

use super::test_engine::scripted_clock;
use super::test_session::TestRouter as RouterForwarder;
use super::test_session::{recording_actions, RecordingLinkDriver, SessionLinkActions, TestFace};
use super::*;
use core::sync::atomic::{AtomicU64, Ordering};
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::network_message::parse_frame_payload;

const ONE: FaceId = FaceId(0);
const TWO: FaceId = FaceId(1);
const KEY: &str = "demo/sub";

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// The face of a router, a gateway of a peer node, and what its link was given.
fn router(n: u8) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    remote(n, wz_session_core::WhatAmI::Router)
}

fn remote(
    n: u8,
    role: wz_session_core::WhatAmI,
) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let (actions, sink) = recording_actions();
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(zid(n).as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(role.to_wire()));
    (actions, sink)
}

/// The messages `sink` was given, in order.
fn messages(sink: &RecordingLinkDriver) -> Vec<NetworkMessage> {
    (0..sink.frame_count())
        .filter_map(|i| match parse_inbound(&sink.frame_bytes(i)) {
            Ok(InboundFrame::Frame { payload, .. }) => parse_frame_payload(&payload).ok(),
            _ => None,
        })
        .flatten()
        .collect()
}

/// How many subscribers `sink` was told, less those it was told the end of.
fn subscribers(sink: &RecordingLinkDriver) -> isize {
    let told = |message: &NetworkMessage| match message {
        NetworkMessage::Declare(declare) => match declare.body {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(_) => 1,
            DeclareOwnedVariant::CodecZenohUndeclSubscriber(_) => -1,
            _ => 0,
        },
        _ => 0,
    };
    messages(sink).iter().map(told).sum()
}

/// The ids of the interests `sink` was asked, each behind a list.
fn questions(sink: &RecordingLinkDriver) -> Vec<u64> {
    let mut listed = false;
    let mut asked = Vec::new();
    for message in messages(sink) {
        match message {
            NetworkMessage::Oam(_) => listed = true,
            NetworkMessage::Interest(interest) => {
                assert!(listed, "the question goes behind the list");
                asked.push(interest.interest_id);
            }
            _ => {}
        }
    }
    asked
}

/// The Final of the interest `id`, from `face`.
fn answer(node: &RouterForwarder, face: FaceId, id: u64) {
    let end = LentDeclaration::FinalReply { interest_id: id };
    let declare = end
        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
        .in_interest(Some(id))
        .read_back()
        .expect("build the end");
    let message = NetworkMessage::Declare(Box::new(declare));
    super::route_frame_lent(node, face, &[message], true, Priority::DEFAULT);
}

/// A peer node with a subscriber on [`KEY`], one gateway that holds it and a second just up, what
/// each one's link was given, and the hand of its clock.
struct Pair {
    node: RouterForwarder,
    one: Arc<RecordingLinkDriver>,
    two: Arc<RecordingLinkDriver>,
    hand: Arc<AtomicU64>,
}

fn pair() -> Pair {
    let (clock, hand) = scripted_clock();
    let node = RouterForwarder::peer_with_clock(zid(0x05), clock);
    node.host_subscriber(1, KEY, Box::new(|_| {}));
    let (first, one) = router(0xA1);
    node.register(ONE, &first);
    assert_eq!(subscribers(&one), 1, "CONTROL: the first waits for none");
    one.reset();
    let (second, two) = router(0xA2);
    node.register(TWO, &second);
    Pair {
        node,
        one,
        two,
        hand,
    }
}

/// The second is told the subscriber once the first answers the question behind its list, and by no
/// other end; what the node declares and withdraws by then it is told as it stands. The CONTROL is
/// that the first is told each at once. Turned red by a declaration that leaves for a face that
/// waits (`OnTables::held_from`), or by a face that goes on told nothing.
#[test]
fn a_new_gateway_is_told_once_the_older_answers_behind_its_list() {
    let Pair { node, one, two, .. } = pair();
    let asked = questions(&one);
    let [question] = asked[..] else {
        panic!("one question: {asked:?}");
    };
    assert_eq!(questions(&two), [], "the new one is asked nothing");
    node.host_subscriber(2, "demo/late", Box::new(|_| {}));
    node.host_subscriber(3, "demo/gone", Box::new(|_| {}));
    assert!(node.unhost_subscriber(3));
    assert_eq!(subscribers(&one), 1, "CONTROL");
    assert_eq!(subscribers(&two), 0);
    answer(&node, ONE, question + 1);
    assert_eq!(subscribers(&two), 0, "the end of another interest");
    answer(&node, ONE, question);
    assert_eq!(
        subscribers(&two),
        2,
        "what stands, and nothing of what went"
    );
    assert_eq!(messages(&two).iter().filter(|m| is_entity(m)).count(), 2);
    node.host_subscriber(4, "demo/after", Box::new(|_| {}));
    assert_eq!(subscribers(&two), 3, "and it is told as any from then on");
}

fn is_entity(message: &NetworkMessage) -> bool {
    matches!(message, NetworkMessage::Declare(declare) if matches!(
        declare.body,
        DeclareOwnedVariant::CodecZenohDeclSubscriber(_)
            | DeclareOwnedVariant::CodecZenohUndeclSubscriber(_)
    ))
}

/// The second is told a second after it came up where the first answers nothing. Turned red by a
/// tick that passes the time over (`OnTables::gateways_overdue`).
#[test]
fn a_new_gateway_is_told_after_a_second_where_the_older_answers_nothing() {
    let Pair {
        node, two, hand, ..
    } = pair();
    hand.store(999_999, Ordering::SeqCst);
    node.tick();
    assert_eq!(subscribers(&two), 0);
    hand.store(1_000_000, Ordering::SeqCst);
    node.tick();
    assert_eq!(subscribers(&two), 1);
}

/// The second is told as the first goes. Turned red by a departure that lets no face go on.
#[test]
fn a_new_gateway_is_told_as_the_older_goes() {
    let Pair { node, two, .. } = pair();
    assert_eq!(subscribers(&two), 0, "CONTROL");
    node.deregister(ONE);
    assert_eq!(subscribers(&two), 1);
}

/// A second link to the same gateway waits for none, and a peer neither waits nor is waited for.
/// Turned red by a wait asked of every face.
#[test]
fn a_peer_and_a_second_link_to_one_gateway_wait_for_none() {
    let node = RouterForwarder::peer(zid(0x05));
    node.host_subscriber(1, KEY, Box::new(|_| {}));
    let (beside, peer) = remote(0xB1, wz_session_core::WhatAmI::Peer);
    node.register(FaceId(0), &beside);
    let links = [(FaceId(1), 0xA1), (FaceId(2), 0xA1)].map(|(id, n)| {
        let (face, sink) = router(n);
        node.register(id, &face);
        sink
    });
    for sink in links.iter().chain([&peer]) {
        assert_eq!(subscribers(sink), 1);
        assert_eq!(questions(sink), []);
    }
}

/// A gateway taken over that its session had wait is told nothing until the older one answers the
/// router, whose question takes no id the session asked under. The CONTROL is one taken over that
/// did not wait. Turned red by a router that hosts the node's entities to it at once
/// (`FaceRouter::wait_for_gateways`), or by an id minted again (`FaceRouter::go_on_from`).
#[test]
fn a_gateway_taken_over_waits_as_its_session_had_it_wait() {
    for waits in [false, true] {
        let node = RouterForwarder::peer(zid(0x05));
        let (first, one) = router(0xA1);
        let (second, two) = router(0xA2);
        let held = |waits, question| HeldByPeer {
            ended: true,
            waits,
            question,
            ..HeldByPeer::default()
        };
        // The new one is taken over first: the older is asked whichever comes first.
        node.take_over(TWO, &TestFace::new(second));
        node.go_on_from(TWO, &held(waits, 0));
        node.take_over(ONE, &TestFace::new(first));
        node.go_on_from(ONE, &held(false, 40));
        if waits {
            node.wait_for_gateways(TWO);
        }
        node.host_subscriber(1, KEY, Box::new(|_| {}));
        assert_eq!(subscribers(&one), 1, "CONTROL: the older is told at once");
        assert_eq!(subscribers(&two), isize::from(!waits));
        if waits {
            assert_eq!(questions(&one), [41]);
            answer(&node, ONE, 41);
            assert_eq!(subscribers(&two), 1);
        }
    }
}

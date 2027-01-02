// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How the router of a peer node hands what crosses its region over to a new gateway
//! (`handing_over`): each test registers gateways and reads what their links were given.

use super::egress_tests::RoomLink;
use super::test_session::TestRouter as RouterForwarder;
use super::test_session::{
    established_actions, fixture_session_init_params, recording_actions, RecordingLinkDriver,
    SessionLinkActions, TestFace,
};
use super::*;
use crate::gateway_handover::Handover;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::linkstate_oam::{try_parse_linkstate_oam, LinkstateOam};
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
    names(&actions, n, role);
    (actions, sink)
}

/// `actions` as the session with the node `n` of the mode `role`.
fn names(actions: &SessionLinkActions, n: u8, role: wz_session_core::WhatAmI) {
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(zid(n).as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(role.to_wire()));
}

/// The messages the frame `bytes` carries.
fn read(bytes: &[u8]) -> Vec<NetworkMessage> {
    match parse_inbound(bytes) {
        Ok(InboundFrame::Frame { payload, .. }) => {
            parse_frame_payload(&payload).unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// What a gateway read, one word a message: `sub` and `unsub` for a subscriber and its end, `end`
/// for a Final, `links` for a list that names the node's links and `list` for one that does not,
/// `ask N` for the Interest N, `put` and `query`.
fn words(messages: impl IntoIterator<Item = NetworkMessage>) -> Vec<String> {
    let word = |message: NetworkMessage| match message {
        NetworkMessage::Declare(declare) => match declare.body {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(_) => "sub".to_owned(),
            DeclareOwnedVariant::CodecZenohUndeclSubscriber(_) => "unsub".to_owned(),
            DeclareOwnedVariant::CodecZenohDeclFinal(_) => "end".to_owned(),
            _ => "declare".to_owned(),
        },
        NetworkMessage::Oam(oam) => match try_parse_linkstate_oam(&oam) {
            LinkstateOam::Decoded(list) => {
                let named = list.link_states.iter().any(|state| state.links_len != 0);
                if named { "links" } else { "list" }.to_owned()
            }
            other => panic!("not a link-state list: {other:?}"),
        },
        NetworkMessage::Interest(interest) => format!("ask {}", interest.interest_id),
        NetworkMessage::Push(_) => "put".to_owned(),
        NetworkMessage::Request(_) => "query".to_owned(),
        _ => "other".to_owned(),
    };
    messages.into_iter().map(word).collect()
}

/// What `sink` was given since it was last asked.
fn said(sink: &RecordingLinkDriver) -> Vec<String> {
    let said = (0..sink.frame_count()).flat_map(|i| read(&sink.frame_bytes(i)));
    let said = words(said);
    sink.reset();
    said
}

/// The id of the one question among `said`, which goes behind the declarations.
fn question(said: &[String]) -> u64 {
    let asks = |word: &String| word.strip_prefix("ask ").map(|id| id.parse());
    let mut asked = said.iter().filter_map(asks);
    let id = asked.next().expect("asked").expect("an id");
    assert!(asked.next().is_none(), "asked once: {said:?}");
    let behind = said.iter().skip_while(|word| asks(word).is_none()).skip(1);
    assert_eq!(behind.count(), 0, "behind all of it: {said:?}");
    id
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

fn get(node: &RouterForwarder, rid: wz_session_core::wire_id::RequestId) {
    let key = wz_session_core::wire_key::WireKey::literal("demo/q").expect("a literal key");
    node.local_get(
        &wz_session_core::request_build::build_request_query(rid, key).expect("build request"),
    );
}

/// A peer node with a subscriber on [`KEY`], one gateway, what its link was given since, a second
/// just up, and what that was told as it came up.
struct Pair {
    node: RouterForwarder,
    one: Arc<RecordingLinkDriver>,
    two: Arc<RecordingLinkDriver>,
    told: Vec<String>,
}

fn pair() -> Pair {
    let node = RouterForwarder::peer(zid(0x05));
    node.host_subscriber(1, KEY, Box::new(|_| {}));
    let (first, one) = router(0xA1);
    node.register(ONE, &first);
    assert_eq!(said(&one), ["links", "sub"], "CONTROL: the first");
    let (second, two) = router(0xA2);
    node.register(TWO, &second);
    let told = said(&two);
    Pair {
        node,
        one,
        two,
        told,
    }
}

/// The new gateway is declared to at once and asked behind the declarations, and the older one is
/// told the node's links once the new one answers, by no other end. Turned red by a question before
/// the declarations, or by a list that names the link before the answer.
#[test]
fn an_older_gateway_is_told_of_a_new_one_that_answered_behind_the_declarations() {
    let Pair {
        node,
        one,
        two,
        told,
    } = pair();
    let asked = question(&told);
    assert_eq!(told[..2], ["links", "sub"]);
    assert_eq!(said(&one), ["list"], "who came up, and no link to it");
    answer(&node, TWO, asked + 1);
    answer(&node, ONE, asked);
    assert_eq!(said(&one), Vec::<String>::new(), "the end of another");
    answer(&node, TWO, asked);
    assert_eq!(said(&one), ["links"]);
    assert_eq!(said(&two), Vec::<String>::new());
    answer(&node, TWO, asked);
    assert_eq!(said(&one), Vec::<String>::new(), "told once");
}

/// An answer that misses an entity declared behind the question is asked for again, and one that
/// misses a withdrawal is not. Turned red by an older gateway told of a new one that may not hold
/// the entity (`OnTables::declares_behind_question`).
#[test]
fn an_answer_that_misses_a_later_declaration_is_asked_for_again() {
    let Pair {
        node,
        one,
        two,
        told,
    } = pair();
    said(&one);
    node.host_subscriber(2, "demo/late", Box::new(|_| {}));
    assert_eq!(said(&two), ["sub"], "told at once");
    answer(&node, TWO, question(&told));
    let again = question(&said(&two));
    assert_eq!(said(&one), ["sub"]);
    assert!(node.unhost_subscriber(2));
    answer(&node, TWO, again);
    assert_eq!(said(&one), ["unsub", "links"]);
}

/// What the node itself sends goes to the older gateway alone until that was told of the new one,
/// and to both from then on. Turned red by a put or a query sent to a gateway the older one does not
/// know (`OnTables::left_out`): the older one, which reads itself the node's only gateway, carries
/// it too.
#[test]
fn what_the_node_sends_goes_to_a_new_gateway_once_the_older_was_told() {
    let Pair {
        node,
        one,
        two,
        told,
    } = pair();
    said(&one);
    node.publish("demo/put", b"x").expect("publish");
    get(&node, 6);
    assert_eq!(said(&one), ["put", "query"]);
    assert_eq!(said(&two), Vec::<String>::new());
    answer(&node, TWO, question(&told));
    node.publish("demo/put", b"x").expect("publish");
    get(&node, 7);
    assert_eq!(said(&one), ["links", "put", "query"]);
    assert_eq!(said(&two), ["put", "query"]);
}

/// A query whose request to the older gateway waits for room is looked at for the new one once that
/// send was made: asked of it too where the older was told of it meanwhile, and of the older alone,
/// ending with it, where it was not. Turned red by a look made as the query is routed, which the
/// send that waits comes after, and by a branch to the new one left open past the look
/// (`OnTables::look_at_left_out`).
#[test]
fn a_query_that_waited_for_room_is_looked_at_for_the_new_gateway_after_its_send() {
    for told_meanwhile in [true, false] {
        let node = RouterForwarder::peer(zid(0x05));
        let link = RoomLink::new(false);
        let first = established_actions(link.clone(), fixture_session_init_params());
        names(&first, 0xA1, wz_session_core::WhatAmI::Router);
        node.register(ONE, &first);
        let (second, two) = router(0xA2);
        node.register(TWO, &second);
        let asked = question(&said(&two));
        let ended = Arc::new(std::sync::Mutex::new(0));
        let counted = ended.clone();
        node.attach_local_face(Arc::new(move |event| {
            if matches!(event, LocalFaceEvent::ReplyFinal { request_id: 6 }) {
                *counted.lock().unwrap() += 1;
            }
        }));
        let before = link.frames().len();
        link.set_full(true);
        let make = |owed: Vec<OwedMessage<TestFace>>, _: &mut PublishSends| {
            link.set_full(false);
            for send in owed {
                send.send(&|| 0).expect("the link has room");
            }
            if told_meanwhile {
                answer(&node, TWO, asked);
            }
        };
        let own = OwnSends {
            to: None,
            #[cfg(feature = "own-put-faces")]
            goes: None,
            make: Some(&make),
            apart: false,
            unsaid: false,
        };
        let key = wz_session_core::wire_key::WireKey::literal("demo/q").expect("a literal key");
        let query = wz_session_core::request_build::build_request_query(6, key).expect("request");
        node.get_own(&query, &own);

        let given = link.frames().split_off(before);
        let requests = given.iter().flat_map(|frame| read(frame));
        let mut requests = requests.filter_map(|message| match message {
            NetworkMessage::Request(request) => Some(request.rid),
            _ => None,
        });
        let rid = requests.next().expect("the older gateway is asked");
        assert!(requests.next().is_none(), "once");
        let to_new = said(&two).iter().filter(|word| *word == "query").count();
        assert_eq!(to_new, usize::from(told_meanwhile));
        let end = wz_session_core::response_final_build::build_response_final(
            rid,
            wz_session_core::sample::QosLevel::DEFAULT,
        );
        let end = NetworkMessage::ResponseFinal(end);
        super::route_frame_lent(&node, ONE, &[end], true, Priority::DEFAULT);
        assert_eq!(*ended.lock().unwrap(), usize::from(!told_meanwhile));
        assert_eq!(node.pending_len(), usize::from(told_meanwhile));
    }
}

/// A new gateway that never answers costs the older one nothing: it carries on alone however often
/// the node's clock ticks, and where it goes the new one carries. The CONTROL is the new one going.
/// Turned red by a gateway left out though no other is there.
#[test]
fn the_gateway_that_stays_carries_alone() {
    for goes in [ONE, TWO] {
        let Pair { node, one, two, .. } = pair();
        said(&one);
        node.tick();
        node.publish("demo/put", b"x").expect("publish");
        assert_eq!((said(&one).len(), said(&two).len()), (1, 0));
        node.deregister(goes);
        let stays = if goes == ONE { &two } else { &one };
        said(stays);
        node.publish("demo/put", b"x").expect("publish");
        assert_eq!(said(stays), ["put"]);
    }
}

/// A put that waits for room on the older gateway's link leaves before the list that names the new
/// one, which waits behind it, and the put goes to the new one no more: the older carries it. Turned
/// red by a list that goes past the data held (`OnTables::send_links_behind_data`).
#[test]
fn a_list_goes_behind_the_data_held_for_the_older_gateway() {
    let node = RouterForwarder::peer(zid(0x05));
    let link = RoomLink::new(false);
    let first = established_actions(link.clone(), fixture_session_init_params());
    names(&first, 0xA1, wz_session_core::WhatAmI::Router);
    node.register(ONE, &first);
    let (second, two) = router(0xA2);
    node.register(TWO, &second);
    let asked = question(&said(&two));
    let before = link.bytes().len();
    link.set_full(true);
    // A client's put is held, where the node's own waits on its caller's thread.
    let (beside, _) = remote(0xC1, wz_session_core::WhatAmI::Client);
    node.register(FaceId(2), &beside);
    let block = wz_session_core::metadata::PushMetadata {
        qos: Some(
            wz_session_core::sample::QosLevel::DEFAULT
                .with_congestion(wz_session_core::qos::CongestionControl::Block),
        ),
        ..Default::default()
    };
    let put = wz_session_core::push_build::build_push_literal_with_meta("demo/put", b"x", &block)
        .expect("build push");
    let put = NetworkMessage::Push(Box::new(put));
    super::route_frame_lent(&node, FaceId(2), &[put], true, Priority::DEFAULT);
    assert_eq!(node.egress_held(), 1, "CONTROL: held for the older");
    said(&two);
    answer(&node, TWO, asked);
    assert_eq!(link.bytes().len(), before, "nothing went past it");
    link.set_full(false);
    node.on_tables().drain_egress();
    let went = link.frames().into_iter().flat_map(|frame| read(&frame));
    let went = words(went);
    let last: Vec<&str> = went
        .iter()
        .rev()
        .take(2)
        .rev()
        .map(String::as_str)
        .collect();
    assert_eq!(last, ["put", "links"], "{went:?}");
    assert_eq!(said(&two), Vec::<String>::new());
}

/// A second link to the same gateway is handed nothing over to, and a peer neither waits nor is
/// waited for. Turned red by a question to every face.
#[test]
fn a_peer_and_a_second_link_to_one_gateway_are_asked_nothing() {
    let node = RouterForwarder::peer(zid(0x05));
    node.host_subscriber(1, KEY, Box::new(|_| {}));
    let (beside, peer) = remote(0xB1, wz_session_core::WhatAmI::Peer);
    node.register(FaceId(0), &beside);
    let links = [(FaceId(1), 0xA1), (FaceId(2), 0xA1)].map(|(id, n)| {
        let (face, sink) = router(n);
        node.register(id, &face);
        sink
    });
    node.publish("demo/put", b"x").expect("publish");
    for sink in links.iter().chain([&peer]) {
        let said = said(sink);
        assert_eq!(said.iter().filter(|word| *word == "sub").count(), 1);
        assert!(!said.iter().any(|word| word.starts_with("ask")), "{said:?}");
    }
}

/// A new gateway taken over goes on where its session had it: one not asked yet is asked once every
/// face is told the node's entities, under no id the session asked under, and one asked is waited for
/// under the session's question. The CONTROL is one that holds what the session declared. Turned red
/// by a router that begins the handing over again, or tells the older one before the answer.
#[test]
fn a_gateway_taken_over_goes_on_where_its_session_had_it() {
    let mut first = Handover::of_new(1);
    first.hold();
    let new = Handover::of_new(2);
    let (mut asked, mut holds) = (new, new);
    asked.ask(40);
    holds.hold();
    let mut told = first;
    told.tell(2);
    for (second, first) in [(new, first), (asked, first), (holds, told)] {
        let node = RouterForwarder::peer(zid(0x05));
        let (one_face, one) = router(0xA1);
        let (two_face, two) = router(0xA2);
        let held = |handover| HeldByPeer {
            ended: true,
            handover,
            ..HeldByPeer::default()
        };
        // The new one is taken over first: neither waits on the order.
        node.take_over(TWO, &TestFace::new(two_face), second);
        node.go_on_from(TWO, &held(second));
        node.take_over(ONE, &TestFace::new(one_face), first);
        node.go_on_from(ONE, &held(first));
        node.host_subscriber(1, KEY, Box::new(|_| {}));
        node.ask_gateways();
        let (to_one, to_two) = (said(&one), said(&two));
        let links = to_one.iter().any(|word| word == "links");
        assert!(second == holds || !links, "{to_one:?}");
        if second == holds {
            assert!(!to_two.iter().any(|word| word.starts_with("ask")));
            continue;
        }
        let id = if second == asked {
            40
        } else {
            question(&to_two)
        };
        assert!(id >= 40 || second == new, "{to_two:?}");
        node.publish("demo/put", b"x").expect("publish");
        assert_eq!((said(&one).len(), said(&two).len()), (1, 0));
        answer(&node, TWO, id);
        // What was declared behind the session's question is asked for again.
        let id = if second == asked {
            question(&said(&two))
        } else {
            0
        };
        if id != 0 {
            assert!(id > 40, "no id the session asked under");
            answer(&node, TWO, id);
        }
        assert_eq!(said(&one), ["links"]);
    }
}

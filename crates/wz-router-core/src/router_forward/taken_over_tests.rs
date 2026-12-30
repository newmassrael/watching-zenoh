// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the peer of a face the router took over from the node's session is told from then on
//! (`taken_over`): each test hands a peer node a face whose peer holds something of the node, hosts
//! the node's entities as they stand, settles the face, and reads what its link was given.

use super::test_session::TestFace;
use super::test_session::TestRouter as RouterForwarder;
use super::test_session::{recording_actions, RecordingLinkDriver};
use super::*;
use crate::gateway_handover::Handover;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::network_message::parse_frame_payload;

const WIRE_ROUTER: u8 = 0b00;
const WIRE_PEER: u8 = 0b01;
const WIRE_CLIENT: u8 = 0b10;
const PEER: FaceId = FaceId(0);

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// A face whose remote is `peer`, announced with the 2-bit wire mode `wire_whatami`, and what
/// its link was given.
fn face(peer: Zid, wire_whatami: u8) -> (TestFace, Arc<RecordingLinkDriver>) {
    let (actions, sink) = recording_actions();
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(peer.as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(wire_whatami));
    (TestFace::new(actions), sink)
}

/// The declarations, their ends and the ends of interests `sink` was given, in order, each by
/// its kind and its id.
fn said(sink: &RecordingLinkDriver) -> Vec<String> {
    let messages = (0..sink.frame_count())
        .filter_map(|i| match parse_inbound(&sink.frame_bytes(i)) {
            Ok(InboundFrame::Frame { payload, .. }) => parse_frame_payload(&payload).ok(),
            _ => None,
        })
        .flatten();
    messages
        .filter_map(|message| match message {
            NetworkMessage::Declare(declare) => Some(match &declare.body {
                DeclareOwnedVariant::CodecZenohDeclSubscriber(s) => format!("sub {}", s.id),
                DeclareOwnedVariant::CodecZenohUndeclSubscriber(s) => format!("unsub {}", s.id),
                DeclareOwnedVariant::CodecZenohDeclQueryable(q) => {
                    let info = read_queryable_info(wz_session_core::held_list::HeldList::entries(
                        &q.extensions,
                    ));
                    format!("qabl {} {}", q.id, info.complete)
                }
                DeclareOwnedVariant::CodecZenohUndeclQueryable(q) => format!("unqabl {}", q.id),
                DeclareOwnedVariant::CodecZenohDeclToken(t) => format!("token {}", t.id),
                DeclareOwnedVariant::CodecZenohUndeclToken(t) => format!("untoken {}", t.id),
                DeclareOwnedVariant::CodecZenohUndeclKexpr(k) => format!("unkey {}", k.id),
                DeclareOwnedVariant::CodecZenohDeclFinal(_) => "end".to_owned(),
                _ => "other".to_owned(),
            }),
            NetworkMessage::Interest(interest) => {
                Some(format!("interest {}", interest.interest_id))
            }
            _ => None,
        })
        .collect()
}

fn held(kind: EntityKind, id: u64, keyexpr: &str) -> ToldBefore {
    ToldBefore {
        kind,
        complete: false,
        id,
        keyexpr: Some(keyexpr.to_owned()),
    }
}

/// A peer node with one peer taken over, whose peer holds `before`, and what its link was given.
fn node_over(before: &HeldByPeer) -> (RouterForwarder, Arc<RecordingLinkDriver>) {
    let node = RouterForwarder::peer(zid(0x05));
    let (peer, sink) = face(zid(0xAA), WIRE_PEER);
    node.take_over(PEER, &peer, Handover::default());
    node.go_on_from(PEER, before);
    (node, sink)
}

/// What the peer holds is not told to it again, whatever its kind, and is withdrawn by the id the
/// session told it under. What the node declares beside it is told, under an id that is none of
/// the session's. The CONTROL is the same node and a face it registers, which is told all of it.
/// Turned red by a declaration that asks nothing of what was told before
/// (`DeclarationIds::holds_already`), or by ids given from 1 again (`DeclarationIds::told_before`).
#[test]
fn what_the_peer_holds_is_not_told_to_it_again_and_is_withdrawn_by_its_id() {
    let before = HeldByPeer {
        declared: vec![
            held(EntityKind::Subscriber, 11, "demo/sub"),
            ToldBefore {
                complete: true,
                ..held(EntityKind::Queryable, 12, "demo/qabl")
            },
        ],
        ended: true,
        ..HeldByPeer::default()
    };
    let host = |node: &RouterForwarder| {
        node.host_subscriber(11, "demo/sub", Box::new(|_| {}));
        node.host_queryable(12, "demo/qabl", true, Box::new(|_, _, _| {}));
    };
    let (node, sink) = node_over(&before);
    host(&node);
    node.settle(PEER, &before);
    assert_eq!(said(&sink), Vec::<String>::new(), "the peer holds it all");

    node.host_subscriber(21, "demo/new", Box::new(|_| {}));
    assert_eq!(said(&sink), ["sub 13"], "what it does not hold is told");
    sink.reset();
    assert!(node.unhost_subscriber(11));
    assert!(node.unhost_queryable(12));
    assert_eq!(said(&sink), ["unsub 11", "unqabl 12"]);

    // Declared again, each is news.
    sink.reset();
    node.host_subscriber(31, "demo/sub", Box::new(|_| {}));
    assert_eq!(said(&sink), ["sub 14"]);

    let control = RouterForwarder::peer(zid(0x05));
    let (peer, sink) = face(zid(0xAA), WIRE_PEER);
    crate::router_inbound::RouterInbound::register(&control, PEER, &peer);
    host(&control);
    assert_eq!(
        said(&sink),
        ["end", "sub 1", "qabl 2 true"],
        "CONTROL: a face that comes up is told"
    );
}

/// A liveliness token the peer holds is not told to it again either, and goes by the id it was
/// told under. Turned red as the subscriber's is.
#[cfg(feature = "routing-token-tables")]
#[test]
fn a_token_the_peer_holds_is_not_told_to_it_again_and_is_withdrawn_by_its_id() {
    let before = HeldByPeer {
        declared: vec![held(EntityKind::Token, 13, "live/token")],
        ended: true,
        ..HeldByPeer::default()
    };
    let (node, sink) = node_over(&before);
    node.host_token(13, "live/token");
    node.settle(PEER, &before);
    assert_eq!(said(&sink), Vec::<String>::new(), "the peer holds it");
    node.host_token(20, "live/new");
    assert_eq!(said(&sink), ["token 14"]);
    sink.reset();
    assert!(node.unhost_token(13));
    assert_eq!(said(&sink), ["untoken 13"]);
}

/// A key the peer holds two of the session's entities on is withdrawn under both ids, once none
/// of them stands: the router declares a key once however many entities are on it. Turned red by a
/// withdrawal that names the first alone (`DeclarationIds::withdraw_before`).
#[test]
fn two_entities_told_on_one_key_are_both_withdrawn_with_it() {
    let before = HeldByPeer {
        declared: vec![
            held(EntityKind::Subscriber, 7, "demo/two"),
            held(EntityKind::Subscriber, 9, "demo/two"),
        ],
        ended: true,
        ..HeldByPeer::default()
    };
    let (node, sink) = node_over(&before);
    node.host_subscriber(7, "demo/two", Box::new(|_| {}));
    node.host_subscriber(9, "demo/two", Box::new(|_| {}));
    node.settle(PEER, &before);
    assert!(node.unhost_subscriber(7));
    assert_eq!(said(&sink), Vec::<String>::new(), "one holds the key still");
    assert!(node.unhost_subscriber(9));
    assert_eq!(said(&sink), ["unsub 9", "unsub 7"]);
}

/// A queryable the peer holds as one that does not answer for the whole of its key is told to it
/// again where the node has a complete one on the key: it is no longer what the peer holds.
/// Turned red by a key held taken for a declaration held (`DeclarationIds::holds_already`).
#[test]
fn a_queryable_that_became_complete_is_told_again_under_its_id() {
    let before = HeldByPeer {
        declared: vec![held(EntityKind::Queryable, 4, "demo/q")],
        ended: true,
        ..HeldByPeer::default()
    };
    let (node, sink) = node_over(&before);
    node.host_queryable(4, "demo/q", true, Box::new(|_, _, _| {}));
    node.settle(PEER, &before);
    assert_eq!(said(&sink), ["qabl 4 true"]);
}

/// What the peer holds of an entity that went before the node hosted it is withdrawn as the face
/// is settled, and the end of the initial declarations follows where the session had not told it.
/// Turned red by a settle that withdraws nothing (`DeclarationIds::unclaimed`), or a takeover
/// that tells the end before the node's entities.
#[test]
fn what_went_before_it_was_hosted_is_withdrawn_and_the_end_owed_is_told_last() {
    let before = HeldByPeer {
        declared: vec![
            held(EntityKind::Subscriber, 3, "demo/gone"),
            held(EntityKind::Token, 5, "live/gone"),
        ],
        ended: false,
        ..HeldByPeer::default()
    };
    let (node, sink) = node_over(&before);
    node.host_subscriber(8, "demo/late", Box::new(|_| {}));
    node.settle(PEER, &before);
    assert_eq!(said(&sink), ["sub 6", "unsub 3", "untoken 5", "end"]);
}

/// What the node declared no more before the router was made, and the peer is owed the end of
/// still, is withdrawn by the id the session told it under, which no declaration of the router
/// takes, one of the same key among them. Turned red by a settle that passes over one with no key
/// (`OnTables::settle`), or by an id of one given again (`DeclarationIds::told_before`).
#[test]
fn what_went_and_is_owed_its_end_is_withdrawn_by_the_id_it_had() {
    let before = HeldByPeer {
        declared: vec![ToldBefore {
            kind: EntityKind::Subscriber,
            complete: false,
            id: 4,
            keyexpr: None,
        }],
        ended: true,
        ..HeldByPeer::default()
    };
    let (node, sink) = node_over(&before);
    node.host_subscriber(9, "demo/again", Box::new(|_| {}));
    node.settle(PEER, &before);
    assert_eq!(said(&sink), ["sub 5", "unsub 4"]);
}

/// A client's face goes on the same way: what the session told it stands under the session's id
/// where the router keeps what that client asked for and was told, so its Interest, asked before,
/// tells it nothing again and the withdrawal names that id. What it asks for beside it is told
/// under an id that is none of the session's; two entities told on one key leave it one, and one
/// nothing backs is withdrawn. Turned red by a client's rows kept anywhere else
/// (`OnTables::told_by_store`): the router then tells its own id 1 and withdraws it with the
/// session's.
#[test]
fn a_client_goes_on_from_the_ids_the_session_told_it() {
    let before = HeldByPeer {
        declared: vec![
            held(EntityKind::Subscriber, 1, "demo/sub"),
            held(EntityKind::Subscriber, 2, "demo/sub"),
            held(EntityKind::Subscriber, 3, "demo/gone"),
            ToldBefore {
                complete: true,
                ..held(EntityKind::Queryable, 4, "demo/qabl")
            },
        ],
        ended: true,
        ..HeldByPeer::default()
    };
    let node = RouterForwarder::peer(zid(0x05));
    let (client, sink) = face(zid(0xCC), WIRE_CLIENT);
    node.take_over(PEER, &client, Handover::default());
    node.go_on_from(PEER, &before);
    let asks = wz_session_core::interest_build::build_interest_propagated_as(
        7,
        wz_session_core::interest_build::InterestKinds::SUBSCRIBERS,
        false,
        false,
        true,
        Some((0, Some("demo/*"))),
    )
    .expect("build interest");
    let asks = [NetworkMessage::Interest(asks)];
    super::route_frame_lent(&node, PEER, &asks, true, Priority::DEFAULT);
    node.host_subscriber(1, "demo/sub", Box::new(|_| {}));
    node.host_subscriber(2, "demo/sub", Box::new(|_| {}));
    node.host_queryable(4, "demo/qabl", true, Box::new(|_, _, _| {}));
    assert_eq!(said(&sink), Vec::<String>::new(), "the client holds it all");
    node.settle(PEER, &before);
    assert_eq!(said(&sink), ["unsub 2", "unsub 3"]);

    sink.reset();
    node.host_subscriber(9, "demo/new", Box::new(|_| {}));
    assert_eq!(said(&sink), ["sub 4"], "past every id it was told");
    sink.reset();
    assert!(node.unhost_subscriber(1));
    assert_eq!(said(&sink), Vec::<String>::new(), "one holds the key still");
    assert!(node.unhost_subscriber(2));
    assert!(node.unhost_queryable(4));
    assert_eq!(said(&sink), ["unsub 1", "unqabl 4"]);
}

/// A Put of the peer's that names id 1 of its own space, or of the node's as `ours` says.
fn put_on_id_one(ours: bool) -> NetworkMessage {
    use wz_session_core::wire::parts::{WireexprNonlocalOwned, WireexprOwnedVariant};
    let mut push = wz_session_core::push_build::build_push_aliased(1, None, b"x")
        .expect("a Push naming an id");
    if ours {
        push.keyexpr.body = WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
            id: 1,
            suffix_len: Default::default(),
            suffix: Default::default(),
        });
    }
    NetworkMessage::Push(Box::new(push))
}

/// A key the session declared to the peer stays the peer's name for it: a Put that names it by the
/// session's id is routed on that key, whatever the peer's own id of the same number names. The
/// CONTROL is a Put by the peer's id, which no subscriber is on. Turned red by a face given none of
/// the session's names (`Face::key_spaces`: the client hears neither), or by a route kept for the
/// peer's id served to the session's (`OnTables::resolve_inbound_keyexpr`).
#[test]
fn a_key_the_session_declared_is_named_by_its_id_still() {
    let before = HeldByPeer {
        named: vec![(1, "demo/ours".to_owned())],
        ended: true,
        ..HeldByPeer::default()
    };
    let (node, _) = node_over(&before);
    node.settle(PEER, &before);
    let bring = |face: FaceId, said: LentDeclaration<'_>| {
        let declare = said
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back()
            .expect("build declare");
        let message = NetworkMessage::Declare(Box::new(declare));
        super::route_frame_lent(&node, face, &[message], true, Priority::DEFAULT);
    };
    let (client, sink) = face(zid(0xCC), WIRE_CLIENT);
    let of_client = FaceId(1);
    crate::router_inbound::RouterInbound::register(&node, of_client, &client);
    bring(
        of_client,
        LentDeclaration::Subscriber {
            id: 1,
            mapping_id: 0,
            suffix: Some("demo/ours"),
        },
    );
    bring(
        PEER,
        LentDeclaration::Keyexpr {
            mapping_id: core::num::NonZero::new(1).expect("a keyexpr id"),
            suffix: "demo/theirs",
        },
    );
    let puts = |ours: bool| {
        sink.reset();
        let put = put_on_id_one(ours);
        super::route_frame_lent(&node, PEER, &[put], true, Priority::DEFAULT);
        sink.frame_count()
    };
    assert_eq!(
        puts(false),
        0,
        "CONTROL: no subscriber is on the peer's key"
    );
    assert_eq!(puts(true), 1, "the session's id names the session's key");
    assert_eq!(puts(false), 0, "and the peer's its own still");
}

/// A key the session declared no more, whose end the peer is owed, is withdrawn as the face is
/// settled. Turned red by a settle that passes the keys over (`OnTables::settle`).
#[test]
fn a_key_declared_no_more_is_withdrawn() {
    let before = HeldByPeer {
        unnamed: vec![3],
        ended: true,
        ..HeldByPeer::default()
    };
    let (node, sink) = node_over(&before);
    node.settle(PEER, &before);
    assert_eq!(said(&sink), ["unkey 3"]);
}

/// The interests the session asked a router end as the face is settled, and the node's own is
/// asked under an id that is none of theirs. Turned red by a settle that ends none, or by ids
/// minted from 1 again (`FaceRouter::go_on_from`).
#[test]
fn the_interests_the_session_asked_end_and_the_nodes_own_take_no_id_of_theirs() {
    let node = RouterForwarder::peer(zid(0x05));
    let (router, sink) = face(zid(0xAA), WIRE_ROUTER);
    let before = HeldByPeer {
        asked: vec![40, 41],
        ended: true,
        ..HeldByPeer::default()
    };
    node.take_over(PEER, &router, Handover::default());
    node.go_on_from(PEER, &before);
    node.declare_local_interest(1, "demo/asked", false);
    node.settle(PEER, &before);
    assert_eq!(said(&sink), ["interest 42", "interest 40", "interest 41"]);
}

/// A query the session has out on two faces is answered to its local face under its own number,
/// ends once both ended it, and shares its number with no query sent after it. Turned red by a
/// router that knows nothing of it (`FaceRouter::take_over_query`), or whose next query on the
/// face takes the numbers from 1 (`PendingQueries::take_over`).
#[test]
fn a_query_the_session_has_out_is_answered_to_it_and_keeps_its_number() {
    let node = RouterForwarder::peer(zid(0x05));
    let before = HeldByPeer {
        ended: true,
        ..HeldByPeer::default()
    };
    let (a, _) = face(zid(0xAA), WIRE_PEER);
    let (b, sink_b) = face(zid(0xBB), WIRE_PEER);
    for (id, face) in [(FaceId(0), &a), (FaceId(1), &b)] {
        node.take_over(id, face, Handover::default());
        node.go_on_from(id, &before);
    }
    let told = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = told.clone();
    node.attach_local_face(Arc::new(move |event| kept.lock().unwrap().push(event)));
    node.take_over_query(&AskedBefore {
        rid: 6,
        left: Duration::from_secs(1),
        faces: vec![FaceId(0), FaceId(1)],
    });
    let bring = |face: FaceId, message: NetworkMessage| {
        super::route_frame_lent(&node, face, &[message], true, Priority::DEFAULT);
    };
    let end = || {
        NetworkMessage::ResponseFinal(wz_session_core::response_final_build::build_response_final(
            6,
            wz_session_core::sample::QosLevel::DEFAULT,
        ))
    };
    bring(
        FaceId(1),
        NetworkMessage::Response(Box::new(
            wz_session_core::response_build::build_response_err_empty(6, b"no")
                .expect("build response"),
        )),
    );
    assert!(
        matches!(told.lock().unwrap()[..], [LocalFaceEvent::Reply { .. }]),
        "the reply reaches the session"
    );
    bring(FaceId(0), end());
    assert_eq!(told.lock().unwrap().len(), 1, "one face owes the end still");
    bring(FaceId(1), end());
    assert_eq!(
        told.lock().unwrap().last(),
        Some(&LocalFaceEvent::ReplyFinal { request_id: 6 })
    );

    bring(
        FaceId(1),
        NetworkMessage::Declare(Box::new(
            LentDeclaration::Queryable {
                id: 1,
                mapping_id: 0,
                suffix: Some("demo/q"),
                info: QueryableInfo::local(true),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back()
            .expect("build declare"),
        )),
    );
    sink_b.reset();
    node.local_get(
        &wz_session_core::request_build::build_request_query(
            6,
            wz_session_core::wire_key::WireKey::literal("demo/q").expect("a literal key"),
        )
        .expect("build request"),
    );
    let asked: Vec<_> = (0..sink_b.frame_count())
        .filter_map(|i| match parse_inbound(&sink_b.frame_bytes(i)) {
            Ok(InboundFrame::Frame { payload, .. }) => parse_frame_payload(&payload).ok(),
            _ => None,
        })
        .flatten()
        .filter_map(|message| match message {
            NetworkMessage::Request(request) => Some(request.rid),
            _ => None,
        })
        .collect();
    assert_eq!(asked, [7], "numbered after the session's last");
}

/// A liveliness get the session has out on a peer and on a client is answered to its local face
/// under its own id, and ends once both ended it. The CONTROL is a token no interest asked, which
/// answers none. Turned red by a router that knows nothing of it
/// (`FaceRouter::take_over_interest`), or that takes no answer of a client's
/// (`OnTables::absorb_brokered_declare`).
#[cfg(all(
    feature = "routing-token-tables",
    feature = "routing-interest-pending-gc"
))]
#[test]
fn a_liveliness_get_the_session_has_out_is_answered_to_it() {
    let node = RouterForwarder::peer(zid(0x05));
    let (peer, _) = face(zid(0xAA), WIRE_PEER);
    let (client, _) = face(zid(0xCC), WIRE_CLIENT);
    let faces = [FaceId(0), FaceId(1)];
    node.take_over(faces[0], &peer, Handover::default());
    node.take_over(faces[1], &client, Handover::default());
    let told = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = told.clone();
    node.attach_local_face(Arc::new(move |event| {
        kept.lock().unwrap().push(match event {
            LocalFaceEvent::TokenUp {
                keyexpr, interest, ..
            } => format!("up {keyexpr} {interest:?}"),
            LocalFaceEvent::InterestFinal { interest } => format!("end {interest}"),
            _ => "other".to_owned(),
        })
    }));
    node.take_over_interest(9, Duration::from_secs(1), &faces);
    let bring = |face: FaceId, said: LentDeclaration<'_>, interest: Option<u64>| {
        let declare = said
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .in_interest(interest)
            .read_back()
            .expect("build declare");
        let message = NetworkMessage::Declare(Box::new(declare));
        super::route_frame_lent(&node, face, &[message], true, Priority::DEFAULT);
    };
    let token = |id: u64, key: &'static str| LentDeclaration::Token {
        id,
        mapping_id: 0,
        suffix: Some(key),
    };
    let end = || LentDeclaration::FinalReply { interest_id: 9 };
    let answers = || -> Vec<String> {
        let told = told.lock().unwrap();
        told.iter()
            .filter(|said| *said != "other" && !said.ends_with("None"))
            .cloned()
            .collect()
    };
    bring(faces[1], token(3, "demo/t/c"), Some(9));
    bring(faces[0], token(4, "demo/t/p"), Some(9));
    bring(faces[0], token(5, "demo/t/unasked"), None);
    assert_eq!(answers(), ["up demo/t/c Some(9)", "up demo/t/p Some(9)"]);
    bring(faces[0], end(), None);
    assert_eq!(answers().len(), 2, "the client owes its end still");
    bring(faces[1], end(), None);
    assert_eq!(answers().last().map(String::as_str), Some("end 9"));
}

/// A client taken over by a node that answers no Interest is told what it does not hold and no
/// more of what it does, whatever it asked the session for, and hears each later declaration and
/// the end of what it held by the id it was told under. The end of what the node holds is told it
/// once, by the session or by the router. Turned red by a client told everything again
/// (`OnTables::leave_told_out`), one told nothing until it asks (`OnTables::tell_unasked`), or
/// one ended again (`OnTables::settle`).
#[test]
fn a_client_whose_node_answers_no_interest_is_told_only_what_it_does_not_hold() {
    let mut policy = RouterForwarder::resolve_policy();
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::Off)
        .expect("every build has a session that answers none");
    for (ended, settled) in [(false, vec!["sub 12", "end"]), (true, vec!["sub 12"])] {
        let node = RouterForwarder::for_node(
            WhatAmI::Peer,
            zid(0x05),
            wz_node_time::node_clock::TimestampingEnabled::default(),
            &policy,
            &wz_session_core::limits::RuntimeLimits::BUILD,
        );
        let before = HeldByPeer {
            declared: vec![held(EntityKind::Subscriber, 11, "demo/held")],
            ended,
            ..HeldByPeer::default()
        };
        let (client, sink) = face(zid(0xCC), WIRE_CLIENT);
        node.take_over(PEER, &client, Handover::default());
        node.go_on_from(PEER, &before);
        node.host_subscriber(11, "demo/held", Box::new(|_| {}));
        node.host_subscriber(12, "demo/untold", Box::new(|_| {}));
        node.settle(PEER, &before);
        assert_eq!(said(&sink), settled);
        sink.reset();
        node.host_subscriber(13, "demo/later", Box::new(|_| {}));
        assert_eq!(said(&sink), ["sub 13"]);
        sink.reset();
        assert!(node.unhost_subscriber(11));
        assert_eq!(said(&sink), ["unsub 11"]);
    }
}

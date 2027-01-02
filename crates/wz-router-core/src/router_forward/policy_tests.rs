// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A forwarder's machines read the snapshot its creator handed
//! [`FaceRouter::for_node_with_clock`], not the build: each test selects every value the build's
//! domain allows and observes it.

use super::test_session::TestRouter as RouterForwarder;
use super::*;
use wz_session_core::link_admission::judge_second_link_by;
use wz_session_core::policy::{LinkTieOrder, SessionPolicy};
use wz_session_core::policy_binding::PolicyValue;

/// Two zids whose order is not the one their first bytes stand in: read as a number the first is
/// the higher.
const LOCAL: &[u8] = &[0x01, 0x02];
const REMOTE: &[u8] = &[0x02];

fn router(self_zid: &[u8], policy: &SessionPolicy) -> RouterForwarder {
    RouterForwarder::for_node(
        WhatAmI::Router,
        Zid::from_slice(self_zid),
        wz_node_time::node_clock::TimestampingEnabled::default(),
        policy,
        &wz_session_core::limits::RuntimeLimits::BUILD,
    )
}

#[test]
fn a_forwarder_shares_its_tables_as_its_snapshot_says() {
    for value in [RoutingTableSharing::Rwlock, RoutingTableSharing::Snapshot] {
        let mut policy = SessionPolicy::defaults();
        if policy.select_routing_table_sharing(value).is_err() {
            continue;
        }
        let fwd = router(&[0x05], &policy);
        assert_eq!(fwd.table_sharing(), value);
        assert_eq!(fwd.policy().routing_table_sharing(), value);
    }
}

#[test]
fn a_second_link_is_judged_by_the_tie_order_of_the_snapshot() {
    use wz_session_core::link_admission::SecondLink;
    // By number this node is the higher, so the link the other dialled takes the place of its own.
    assert_eq!(
        judge_second_link_by(LinkTieOrder::ZidNumber, true, false, LOCAL, REMOTE),
        SecondLink::Replace
    );
    // The domain holds `package` in a build that links one alone.
    for &order in LinkTieOrder::ALL {
        let mut policy = SessionPolicy::defaults();
        if policy.select_link_tie_order(order).is_err() {
            continue;
        }
        let fwd = router(LOCAL, &policy);
        assert_eq!(
            SessionFaces::judge_second_link(&fwd, true, false, REMOTE),
            Some(judge_second_link_by(order, true, false, LOCAL, REMOTE)),
            "{order:?}"
        );
    }
}

/// The node's clock stamps by the `clock-quality-stamping` value of the snapshot: no reference is
/// reported for its clock, so it withholds the stamp of the data it relays exactly when the value
/// is `trusted-only`.
#[cfg(feature = "time-hlc")]
#[test]
fn a_forwarder_stamps_by_the_clock_quality_of_the_snapshot() {
    use wz_node_time::node_clock::DataStamp;
    use wz_session_core::policy::ClockQualityStamping;
    let mut built = 0;
    for value in [
        ClockQualityStamping::Always,
        ClockQualityStamping::TrustedOnly,
    ] {
        let mut policy = SessionPolicy::defaults();
        if policy.select_clock_quality_stamping(value).is_err() {
            continue;
        }
        let fwd = router(&[0x05], &policy);
        assert_eq!(
            fwd.node_hlc().data_stamp() == DataStamp::Withheld,
            value == ClockQualityStamping::TrustedOnly,
            "{}",
            value.id()
        );
        built += 1;
    }
    assert!(built >= 1, "the build's domain holds at least its default");
}

/// The forwarder's clock runs with the `CLOCK_MAX_FORWARD_STEP_MS` of the runtime limits its
/// creator handed it: the build's bound with nothing stated, and the stated one otherwise.
#[cfg(feature = "time-hlc")]
#[test]
fn a_forwarders_clock_is_bounded_by_the_runtime_limits_it_is_handed() {
    use wz_session_core::limits::RuntimeLimits;
    if std::env::var_os("UHLC_MAX_DELTA_MS").is_some() {
        // The variable is selected over the snapshot, which the node clock's own tests hold.
        return;
    }
    let bound = |limits: &RuntimeLimits| {
        RouterForwarder::for_node(
            WhatAmI::Router,
            Zid::from_slice(LOCAL),
            wz_node_time::node_clock::TimestampingEnabled::default(),
            &SessionPolicy::defaults(),
            limits,
        )
        .node_hlc()
        .max_delta_word()
    };
    let word = |ms: usize| {
        wz_session_core::ntp64::Ntp64::from_duration(core::time::Duration::from_millis(ms as u64))
            .as_word()
    };
    let build = wz_session_core::caps::CLOCK_MAX_FORWARD_STEP_MS;
    assert_eq!(bound(&RuntimeLimits::defaults()), Some(word(build)));
    let value = if build == 20 { 30 } else { 20 };
    let mut limits = RuntimeLimits::defaults();
    if limits.select_clock_max_forward_step_ms(value).is_err() {
        // A build that keeps the build's value alone refuses the statement itself.
        return;
    }
    assert_eq!(bound(&limits), Some(word(value)));
}

/// A forwarder's hosted queryables stage their replies under the session limits its creator
/// handed it ([`FaceRouter::with_limits`]), and under the build's when it was handed none.
#[test]
fn a_forwarder_stages_hosted_replies_under_the_limits_it_was_handed() {
    use wz_session_core::limit_binding::{LimitSpec, Quota};
    use wz_session_core::limits::{MaxReplyPayloadBytes, SessionLimits};
    use wz_session_core::reply_stage::ReplyBounds;

    let policy = SessionPolicy::defaults();
    assert_eq!(router(&[0x05], &policy).reply_bounds(), ReplyBounds::BUILD);
    let mut limits = SessionLimits::defaults();
    let stated = limits.select_max_reply_payload_bytes(Quota::at_most(2));
    if MaxReplyPayloadBytes::DOMAIN.is_singleton() {
        assert!(stated.is_err(), "a build of one value refuses two");
        return;
    }
    stated.expect("two is inside the domain");
    let fwd = router(&[0x05], &policy).with_limits(&limits);
    assert_eq!(fwd.reply_bounds(), ReplyBounds::of(&limits));
}

/// The node's own session reaches its own subscribers and queryables, and the matching status of
/// its own face counts them, as its `local-subscriber` and `local-queryable` policies say: on, as
/// zenoh's and zenoh-c's session, a publication and a query of the session are handed to its own
/// entities and the watch counts them; off, as zenoh-pico's default build, neither is handed them
/// and the watch counts none. Red on `RouterForwarder::counts_own` not being read by the node's
/// own publication, its own query or its matching.
#[test]
fn a_nodes_own_session_reaches_its_own_entities_as_its_snapshot_says() {
    use std::sync::Mutex;
    use wz_session_core::locality::Locality;
    use wz_session_core::policy::{LocalQueryable, LocalSubscriber};
    let queryables = MatchPlane::Queryables {
        complete_required: false,
    };
    for own in [false, true] {
        let mut policy = SessionPolicy::defaults();
        if policy
            .select_local_subscriber(LocalSubscriber::from(own))
            .is_err()
            || policy
                .select_local_queryable(LocalQueryable::from(own))
                .is_err()
        {
            // A build without the capabilities has only off.
            continue;
        }
        let fwd = router(LOCAL, &policy);

        let heard = Arc::new(Mutex::new(0usize));
        let counted = Arc::clone(&heard);
        fwd.host_subscriber_from(
            test_entity_id(),
            "demo/own",
            Locality::Any,
            Box::new(move |_: &wz_session_core::sink::SampleRef<'_>| *counted.lock().unwrap() += 1),
        );
        fwd.publish_with("demo/own", b"x", &PublishOptions::put())
            .expect("a short publication is routed");
        assert_eq!(
            *heard.lock().unwrap(),
            usize::from(own),
            "local-subscriber {own}"
        );
        assert_eq!(
            fwd.matching(MatchPlane::Subscribers, "demo/own", Locality::Any),
            own,
            "the watch counts what the publication reaches"
        );

        let asked = Arc::new(Mutex::new(0usize));
        let counted = Arc::clone(&asked);
        fwd.host_queryable_from(
            test_entity_id(),
            "demo/q",
            true,
            Locality::Any,
            Box::new(
                move |_: &QueryRef<'_>, _: &mut dyn ReplyOut, _queryable: EntityId| {
                    *counted.lock().unwrap() += 1;
                },
            ),
        );
        let request = wz_session_core::request_build::build_request_query(
            7,
            wz_session_core::wire_key::WireKey::literal("demo/q").expect("a literal key"),
        )
        .expect("request");
        fwd.local_get(&request);
        assert_eq!(
            *asked.lock().unwrap(),
            usize::from(own),
            "local-queryable {own}"
        );
        assert_eq!(
            fwd.matching(queryables, "demo/q", Locality::Any),
            own,
            "the watch counts what the query asks"
        );
    }
}

/// Under `write-filter-scope = off` what the node's own session writes goes to every node a face
/// reaches, a peer and a client that declared nothing: a put, a put addressed to one, and a get,
/// which ends once each it was asked of has answered. What a client puts goes on to nobody, as
/// nobody declared it. Under `session`, the CONTROL, nothing goes. Turned red by a router that
/// routes its own writes by the declarations alone (`OnTables::writes_to_every_node`), or one
/// that floods what others send.
#[test]
fn a_nodes_own_writes_reach_nodes_that_declared_nothing_as_its_policy_says() {
    use super::test_session::recording_actions;
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    use wz_session_core::policy::WriteFilterScope;
    const PEER: [u8; 2] = [0xB1, 0x01];
    for (scope, reached) in [(WriteFilterScope::Off, 1), (WriteFilterScope::Session, 0)] {
        let mut policy = SessionPolicy::defaults();
        if policy.select_write_filter_scope(scope).is_err() {
            continue;
        }
        let fwd = RouterForwarder::for_node(
            WhatAmI::Peer,
            Zid::from_slice(&[0x05]),
            wz_node_time::node_clock::TimestampingEnabled::default(),
            &policy,
            &wz_session_core::limits::RuntimeLimits::BUILD,
        );
        let node = |id: u64, zid: &[u8], whatami: u8| {
            let (actions, sink) = recording_actions();
            let zid = wz_session_core::session_zid::SessionZid::new(zid).expect("a zid");
            actions.fact_remote_peer_zid(|held| *held = Some(zid));
            actions.fact_peer_whatami(|held| *held = Some(whatami));
            fwd.register(FaceId(id), &actions);
            (actions, sink)
        };
        let (_peer, to_peer) = node(1, &PEER, 0b01);
        let (_client, to_client) = node(2, &[0xC2, 0x02], 0b10);
        // The peer has told all it declares: one that has not is sent what the node writes meanwhile.
        let end = wz_session_core::lent_control::LentDeclaration::FinalReply {
            interest_id: wz_session_core::extbound::INITIAL_INTEREST_ID,
        };
        let end = end
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back()
            .expect("the end of its declarations");
        let end = [NetworkMessage::Declare(Box::new(end))];
        route_frame_lent(&fwd, FaceId(1), &end, true, Priority::DEFAULT);
        fwd.tick();
        // The puts and the ids of the queries each was sent since the last look.
        let sent = || {
            [&to_peer, &to_client].map(|sink| {
                let frames = (0..sink.frame_count()).map(|at| sink.frame_bytes(at));
                let messages: Vec<NetworkMessage> = frames
                    .filter_map(|frame| match parse_inbound(&frame) {
                        Ok(InboundFrame::Frame { payload, .. }) => {
                            wz_session_core::network_message::parse_frame_payload(&payload).ok()
                        }
                        _ => None,
                    })
                    .flatten()
                    .collect();
                sink.reset();
                let puts = messages
                    .iter()
                    .filter(|m| matches!(m, NetworkMessage::Push(_)));
                let puts = puts.count();
                let asked = messages.iter().filter_map(|m| match m {
                    NetworkMessage::Request(request) => Some(request.rid),
                    _ => None,
                });
                (puts, asked.collect::<Vec<_>>())
            })
        };
        sent();

        fwd.publish("demo/none", b"own").expect("a put");
        let puts = sent().map(|(puts, _)| puts);
        assert_eq!(puts, [reached, reached], "{scope:?}: the node's put");
        let to_peer = OwnSends {
            to: Some(&PEER),
            #[cfg(feature = "own-put-faces")]
            goes: None,
            make: None,
            apart: false,
            unsaid: false,
        };
        fwd.publish_own("demo/none", b"own", &PublishOptions::put(), &to_peer)
            .expect("a put to one node");
        let puts = sent().map(|(puts, _)| puts);
        assert_eq!(puts, [reached, 0], "{scope:?}: the put to the peer");

        let ended = Arc::new(std::sync::Mutex::new(0));
        let counted = ended.clone();
        fwd.attach_local_face(Arc::new(move |event| {
            if matches!(event, LocalFaceEvent::ReplyFinal { request_id: 7 }) {
                *counted.lock().unwrap() += 1;
            }
        }));
        let request = wz_session_core::request_build::build_request_query(
            7,
            wz_session_core::wire_key::WireKey::literal("demo/none").expect("a literal key"),
        )
        .expect("request");
        fwd.local_get(&request);
        let asked = sent().map(|(_, asked)| asked);
        let counts = asked.each_ref().map(Vec::len);
        assert_eq!(counts, [reached, reached], "{scope:?}: the node's get");
        for (face, asked) in [FaceId(1), FaceId(2)].into_iter().zip(asked) {
            for rid in asked {
                assert_eq!(*ended.lock().unwrap(), 0, "{scope:?}: one is still asked");
                let end = wz_session_core::response_final_build::build_response_final(
                    rid,
                    wz_session_core::sample::QosLevel::DEFAULT,
                );
                let end = NetworkMessage::ResponseFinal(end);
                route_frame_lent(&fwd, face, &[end], true, Priority::DEFAULT);
            }
        }
        assert_eq!(*ended.lock().unwrap(), 1, "{scope:?}: the get ends once");

        let theirs = NetworkMessage::Push(Box::new(
            wz_session_core::push_build::build_push_literal("demo/none", b"theirs").expect("put"),
        ));
        route_frame_lent(&fwd, FaceId(2), &[theirs], true, Priority::DEFAULT);
        let puts = sent().map(|(puts, _)| puts);
        assert_eq!(puts, [0, 0], "{scope:?}: a client's put");
    }
}

/// A node of `mode` whose `interest-answer` is `answer`.
fn node_answering(
    mode: WhatAmI,
    answer: wz_session_core::policy::InterestAnswer,
) -> RouterForwarder {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_interest_answer(answer)
        .expect("the router's tests carry the answer");
    RouterForwarder::for_node(
        mode,
        Zid::from_slice(&[0x05]),
        wz_node_time::node_clock::TimestampingEnabled::default(),
        &policy,
        &wz_session_core::limits::RuntimeLimits::BUILD,
    )
}

/// The client `zid` come to `node` as the face `id`: what its link was given.
pub(super) fn client_of(
    node: &RouterForwarder,
    id: FaceId,
    zid: u8,
) -> Arc<super::test_session::RecordingLinkDriver> {
    let (actions, sink) = super::test_session::recording_actions();
    let zid = wz_session_core::session_zid::SessionZid::new(&[zid, 1]).expect("a zid");
    actions.fact_remote_peer_zid(|held| *held = Some(zid));
    actions.fact_peer_whatami(|held| *held = Some(0b10));
    node.register(id, &actions);
    sink
}

/// `declaration` brought to `node` by its face `from`.
pub(super) fn bring(node: &RouterForwarder, from: FaceId, declaration: LentDeclaration<'_>) {
    let declare = declaration.written_as(DeclareQosExt::Stamped).read_back();
    let declare = NetworkMessage::Declare(Box::new(declare.expect("a declaration")));
    route_frame_lent(node, from, &[declare], true, Priority::DEFAULT);
}

/// What a link was given since the last look: the subscribers and tokens declared, by the interest
/// each answers, how many of them were ended, and the interests ended.
pub(super) fn declared_to(
    sink: &super::test_session::RecordingLinkDriver,
) -> (Vec<Option<u64>>, usize, Vec<u64>) {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    let frames = (0..sink.frame_count()).map(|at| sink.frame_bytes(at));
    let messages: Vec<NetworkMessage> = frames
        .filter_map(|frame| match parse_inbound(&frame) {
            Ok(InboundFrame::Frame { payload, .. }) => {
                wz_session_core::network_message::parse_frame_payload(&payload).ok()
            }
            _ => None,
        })
        .flatten()
        .collect();
    sink.reset();
    let mut told = (Vec::new(), 0, Vec::new());
    for message in &messages {
        let NetworkMessage::Declare(declare) = message else {
            continue;
        };
        let interest = declare.interest_id.as_option().copied();
        match &declare.body {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(_)
            | DeclareOwnedVariant::CodecZenohDeclToken(_) => told.0.push(interest),
            DeclareOwnedVariant::CodecZenohUndeclSubscriber(_)
            | DeclareOwnedVariant::CodecZenohUndeclToken(_) => told.1 += 1,
            DeclareOwnedVariant::CodecZenohDeclFinal(_) => told.2.extend(interest),
            _ => {}
        }
    }
    told
}

/// A peer that routes tells its client what it holds as the policy says: under `off` everything as
/// the client comes up, ended by the end of the initial interest, and each later declaration and
/// its end, answering no Interest in what is declared; under `on` nothing before the client asks,
/// and then what it asked for. The CONTROL is a router, which answers under either. Turned red by a
/// node that answers whatever the policy says (`OnTables::reads_interest`), one that tells a client
/// nothing it did not ask for (`OnTables::tell_unasked`), or one that forgets the client on the way
/// (`FaceTable::told_unasked`).
#[test]
fn a_node_that_answers_no_interest_tells_its_client_everything() {
    use wz_session_core::interest_build::{build_interest_propagated_as, InterestKinds};
    use wz_session_core::policy::InterestAnswer;
    const ASKED: u64 = 7;
    const HOLDER: FaceId = FaceId(1);
    const CLIENT: FaceId = FaceId(2);
    let router = (WhatAmI::Router, InterestAnswer::Off);
    let peers = [InterestAnswer::Off, InterestAnswer::On].map(|answer| (WhatAmI::Peer, answer));
    for (mode, answer) in peers.into_iter().chain([router]) {
        let answers = mode == WhatAmI::Router || answer == InterestAnswer::On;
        let which = format!("{mode:?} {answer:?}");
        let fwd = node_answering(mode, answer);
        let subscriber = |id: u64, key: &'static str| LentDeclaration::Subscriber {
            id,
            mapping_id: 0,
            suffix: Some(key),
        };
        client_of(&fwd, HOLDER, 0xA1);
        bring(&fwd, HOLDER, subscriber(1, "demo/first"));
        let sink = client_of(&fwd, CLIENT, 0xC2);
        let nothing = || (Vec::new(), 0, Vec::new());
        let as_it_came = if answers {
            nothing()
        } else {
            (vec![None], 0, vec![INITIAL_INTEREST_ID])
        };
        assert_eq!(declared_to(&sink), as_it_came, "{which}: as it came");

        let kinds = InterestKinds::SUBSCRIBERS;
        let asked = (0, Some("demo/first"));
        let ask = build_interest_propagated_as(ASKED, kinds, false, true, true, Some(asked));
        let ask = NetworkMessage::Interest(ask.expect("an interest"));
        route_frame_lent(&fwd, CLIENT, &[ask], true, Priority::DEFAULT);
        let as_it_asked = if answers {
            (vec![Some(ASKED)], 0, vec![ASKED])
        } else {
            nothing()
        };
        assert_eq!(declared_to(&sink), as_it_asked, "{which}: as it asked");

        bring(&fwd, HOLDER, subscriber(2, "demo/later"));
        bring(&fwd, HOLDER, subscriber(3, "demo/first"));
        let later = if answers {
            nothing()
        } else {
            (vec![None], 0, Vec::new())
        };
        assert_eq!(declared_to(&sink), later, "{which}: a key declared later");

        for (id, key) in [(1, "demo/first"), (3, "demo/first"), (2, "demo/later")] {
            let key = Some(KeyexprExt::literal(key));
            bring(
                &fwd,
                HOLDER,
                LentDeclaration::UndeclareSubscriber { id, key },
            );
        }
        let ends = if answers { 1 } else { 2 };
        let ended = (Vec::new(), ends, Vec::new());
        assert_eq!(declared_to(&sink), ended, "{which}: the ends");
    }
}

/// A client's liveliness get is answered with every token alive and ended, whether or not the node
/// answers its other Interests: told every token as it came, the client is told them again under
/// the interest it asked. Turned red by a node of `off` that reads no Interest at all
/// (`OnTables::reads_interest`), or that answers with what it did not tell yet
/// (`OnTables::leave_told_out`).
#[cfg(feature = "routing-token-tables")]
#[test]
fn a_node_that_answers_no_interest_answers_a_liveliness_get() {
    use wz_session_core::interest_build::{build_interest_propagated_as, InterestKinds};
    use wz_session_core::policy::InterestAnswer;
    const ASKED: u64 = 9;
    const HOLDER: FaceId = FaceId(1);
    const CLIENT: FaceId = FaceId(2);
    for answer in [InterestAnswer::Off, InterestAnswer::On] {
        let fwd = node_answering(WhatAmI::Peer, answer);
        client_of(&fwd, HOLDER, 0xA1);
        let token = LentDeclaration::Token {
            id: 1,
            mapping_id: 0,
            suffix: Some("live/one"),
        };
        bring(&fwd, HOLDER, token);
        let sink = client_of(&fwd, CLIENT, 0xC2);
        let unasked = usize::from(answer == InterestAnswer::Off);
        assert_eq!(declared_to(&sink).0.len(), unasked, "{answer:?}");
        let (kinds, asked) = (InterestKinds::TOKENS, (0, Some("live/**")));
        let ask = build_interest_propagated_as(ASKED, kinds, false, true, false, Some(asked));
        let ask = NetworkMessage::Interest(ask.expect("an interest"));
        route_frame_lent(&fwd, CLIENT, &[ask], true, Priority::DEFAULT);
        let answered = (vec![Some(ASKED)], 0, vec![ASKED]);
        assert_eq!(declared_to(&sink), answered, "{answer:?}");
    }
}

/// A node's own session asks the node's tables itself, and is answered whether or not the node
/// answers its faces' Interests: each liveliness subscriber is told the tokens that stand under the
/// interest it asked, so one without history hears of none as news, and a second on keys the first
/// was told is told them too; a token declared later is told once, under none. Turned red by a node
/// of `off` that tells its own session a standing token as one that came alive
/// (`OnTables::in_answer_to`), or that leaves out what the session was told for another interest
/// (`OnTables::leave_told_out`).
#[cfg(feature = "routing-token-tables")]
#[test]
fn a_nodes_own_session_is_answered_whatever_its_faces_are() {
    use wz_session_core::policy::InterestAnswer;
    const HOLDER: FaceId = FaceId(1);
    for answer in [InterestAnswer::Off, InterestAnswer::On] {
        let fwd = node_answering(WhatAmI::Peer, answer);
        client_of(&fwd, HOLDER, 0xA1);
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = told.clone();
        fwd.attach_local_face(Arc::new(move |event| {
            if let LocalFaceEvent::TokenUp {
                keyexpr, interest, ..
            } = event
            {
                kept.lock().unwrap().push((keyexpr, interest));
            }
        }));
        let token = |id: u64, key: &'static str| LentDeclaration::Token {
            id,
            mapping_id: 0,
            suffix: Some(key),
        };
        bring(&fwd, HOLDER, token(1, "live/one"));
        fwd.ask_local_tokens(1, "live/*", true, false);
        fwd.ask_local_tokens(2, "live/**", true, true);
        bring(&fwd, HOLDER, token(2, "live/two"));
        let up = |key: &str, interest| (key.to_owned(), interest);
        assert_eq!(
            *told.lock().unwrap(),
            [
                up("live/one", Some(1)),
                up("live/one", Some(2)),
                up("live/two", None)
            ],
            "{answer:?}"
        );
    }
}

/// A node that answers no Interest tells its faces every token unasked, and its own session those
/// the session asked for alone: a token outside what it asked is told to the client and not to it,
/// and none once it ends its interest. The CONTROL is a node that answers. Turned red by a store
/// that takes every face it holds for one that is told all (`FutureInterestStore::replies_for`).
#[cfg(feature = "routing-token-tables")]
#[test]
fn a_nodes_own_session_hears_no_token_it_did_not_ask_for() {
    use wz_session_core::policy::InterestAnswer;
    const HOLDER: FaceId = FaceId(1);
    const CLIENT: FaceId = FaceId(2);
    for answer in [InterestAnswer::Off, InterestAnswer::On] {
        let fwd = node_answering(WhatAmI::Peer, answer);
        client_of(&fwd, HOLDER, 0xA1);
        let sink = client_of(&fwd, CLIENT, 0xC2);
        sink.reset();
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = told.clone();
        fwd.attach_local_face(Arc::new(move |event| {
            if let LocalFaceEvent::TokenUp { keyexpr, .. } = event {
                kept.lock().unwrap().push(keyexpr);
            }
        }));
        let token = |id: u64, key: &'static str| LentDeclaration::Token {
            id,
            mapping_id: 0,
            suffix: Some(key),
        };
        fwd.ask_local_tokens(1, "live/*", true, true);
        bring(&fwd, HOLDER, token(1, "live/one"));
        bring(&fwd, HOLDER, token(2, "other/one"));
        assert!(fwd.forget_local_tokens(1), "{answer:?}: the interest ended");
        bring(&fwd, HOLDER, token(3, "live/two"));
        assert_eq!(*told.lock().unwrap(), ["live/one"], "{answer:?}");
        let unasked = if answer == InterestAnswer::Off { 3 } else { 0 };
        assert_eq!(declared_to(&sink).0.len(), unasked, "{answer:?}");
    }
}

/// A gateway that comes up after a client of a node that answers no Interest is asked for all the
/// client is told unasked, in one interest, and told the end of it once the client goes. The
/// CONTROL is a node that answers, whose client asked nothing. Turned red by a client told unasked
/// that is held by no one as asking (`OnTables::brokered_future_interests`).
#[cfg(feature = "routing-interest-pending-gc")]
#[test]
fn a_gateway_is_asked_for_what_a_client_is_told_unasked() {
    use wz_session_core::policy::InterestAnswer;
    const CLIENT: FaceId = FaceId(1);
    const GATEWAY: FaceId = FaceId(2);
    let asked_of = |sink: &super::test_session::RecordingLinkDriver| {
        use wz_session_core::inbound::{parse_inbound, InboundFrame};
        let mut asked = Vec::new();
        for at in 0..sink.frame_count() {
            let Ok(InboundFrame::Frame { payload, .. }) = parse_inbound(&sink.frame_bytes(at))
            else {
                continue;
            };
            let read = wz_session_core::network_message::parse_frame_payload(&payload);
            for message in read.expect("the node's own frame") {
                if let NetworkMessage::Interest(interest) = message {
                    let body =
                        wz_session_core::interest_build::interest_body(&interest.header_c_or_f);
                    let kinds = body.map(|body| (body.su(), body.qu(), body.to(), body.r()));
                    asked.push((interest.c(), interest.f(), kinds));
                }
            }
        }
        sink.reset();
        asked
    };
    for answer in [InterestAnswer::Off, InterestAnswer::On] {
        let fwd = node_answering(WhatAmI::Peer, answer);
        client_of(&fwd, CLIENT, 0xC2);
        let (actions, sink) = super::test_session::recording_actions();
        let zid = wz_session_core::session_zid::SessionZid::new(&[0xAA]).expect("a zid");
        actions.fact_remote_peer_zid(|held| *held = Some(zid));
        actions.fact_peer_whatami(|held| *held = Some(0b00));
        fwd.register(GATEWAY, &actions);
        let off = answer == InterestAnswer::Off;
        let everything = (true, true, Some((true, true, true, false)));
        let asks = if off { vec![everything] } else { Vec::new() };
        assert_eq!(asked_of(&sink), asks, "{answer:?}: as the gateway came");
        fwd.deregister(CLIENT);
        let end = if off {
            vec![(false, false, None)]
        } else {
            Vec::new()
        };
        assert_eq!(asked_of(&sink), end, "{answer:?}: as the client went");
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's id of the dictionary of key ids every node shares, read by the router on each kind
//! that names a key (`docs/design/router-face-key-form.md`, section 4). Each test gives the face
//! that sends by an id the dictionary through its link, as an engine installs it before the face
//! registers, and its control is the same face without it.

use std::sync::Arc;

use super::test_session::TestRouter as RouterForwarder;
use super::test_session::{recording_actions, RecordingLinkDriver, SessionLinkActions};
use super::*;
use wz_session_core::declare_build::{build_declare_queryable, build_declare_subscriber};
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::network_message::parse_frame_payload;
use wz_session_core::policy::KeyWireForm;
use wz_session_core::push_build::{build_push_aliased, build_push_literal};
use wz_session_core::shared_key_ids::{KeyIds, LinkKeys};
use wz_session_core::wire_key::WireKey;

const WIRE_CLIENT: u8 = 0b10;

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// A client face whose remote is `peer`, whose link holds the dictionary when `keyed`, as the
/// engine that made the link installs it, and what its link was given.
fn face(peer: u8, keyed: bool) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let (actions, sink) = recording_actions();
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(zid(peer).as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(WIRE_CLIENT));
    if keyed {
        let ids =
            KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("a valid dictionary");
        actions.install_link_keys(LinkKeys::new(Some(Arc::new(ids)), KeyWireForm::Declared, 8));
    }
    (actions, sink)
}

/// A router holding the client faces `a` (face 0) and `b` (face 1).
fn router(a: &Arc<SessionLinkActions>, b: &Arc<SessionLinkActions>) -> RouterForwarder {
    let fwd = RouterForwarder::new(zid(0x01));
    fwd.register(FaceId(0), a);
    fwd.register(FaceId(1), b);
    fwd.tick();
    fwd
}

/// `message` brought by `face`, as the face's drive hands a frame to the node.
fn bring(fwd: &RouterForwarder, face: FaceId, message: NetworkMessage) {
    super::route_frame_lent(fwd, face, &[message], true, Priority::DEFAULT);
}

/// Every message of every frame `sink` was given, in order.
fn messages(sink: &RecordingLinkDriver) -> Vec<NetworkMessage> {
    (0..sink.frame_count())
        .filter_map(|i| match parse_inbound(&sink.frame_bytes(i)) {
            Ok(InboundFrame::Frame { payload, .. }) => parse_frame_payload(&payload).ok(),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The key `message` names whole, `None` for one that names none or names it by an id.
fn literal_key(message: &NetworkMessage) -> Option<String> {
    let empty: hashbrown::HashMap<u64, String> = hashbrown::HashMap::new();
    crate::interceptor::keyexpr::resolve_governed_keyexpr(
        &crate::interceptor::JudgedFacts::of_message(message, true),
        &empty,
    )
}

/// The keys of the Pushes `sink` was given, in order.
fn pushed(sink: &RecordingLinkDriver) -> Vec<String> {
    messages(sink)
        .iter()
        .filter(|m| matches!(m, NetworkMessage::Push(_)))
        .filter_map(literal_key)
        .collect()
}

fn declare(declare: Result<DeclareOwned, CodecError>) -> NetworkMessage {
    NetworkMessage::Declare(Box::new(declare.expect("a declaration")))
}

fn push(push: Result<PushOwned, CodecError>) -> NetworkMessage {
    NetworkMessage::Push(Box::new(push.expect("a push")))
}

/// What B, subscribed to `lab/**`, is sent of A's puts by the dictionary's id, by an id of it
/// and the rest, and whole, when A's link holds the dictionary as `keyed` says.
fn pushed_by_ids(keyed: bool) -> Vec<String> {
    let (a, _) = face(0xAA, keyed);
    let (b, sink_b) = face(0xBB, false);
    let fwd = router(&a, &b);
    bring(
        &fwd,
        FaceId(1),
        declare(build_declare_subscriber(1, 0, Some("lab/**"))),
    );
    sink_b.reset();
    bring(
        &fwd,
        FaceId(0),
        push(build_push_aliased(41, None, b"alpha")),
    );
    bring(
        &fwd,
        FaceId(0),
        push(build_push_aliased(40, Some("/gamma"), b"gamma")),
    );
    bring(
        &fwd,
        FaceId(0),
        push(build_push_literal("lab/mark", b"mark")),
    );
    pushed(&sink_b)
}

/// Turned red by a Push resolved in the face's declarations alone (`lent_keyexpr` handed
/// `MappingSpaces::peer_only` in `resolve_inbound_keyexpr`), or a face that reads no key ids
/// from its link as it registers (`FaceRuntime::new`).
#[test]
fn a_push_by_a_dictionary_id_is_routed_as_its_key() {
    assert_eq!(
        pushed_by_ids(true),
        ["lab/rig/alpha", "lab/rig/gamma", "lab/mark"],
        "each put reaches B, named whole"
    );
}

/// The CONTROL of the test above: a face whose link holds no dictionary is read as before, and
/// an id it never declared names nothing.
#[test]
fn a_push_by_a_dictionary_id_on_a_face_without_it_names_nothing() {
    assert_eq!(
        pushed_by_ids(false),
        ["lab/mark"],
        "the literal alone reaches B"
    );
}

/// A peer's own declaration of an id is read before the dictionary: A declares id 40 as
/// `other/key`, and a put by 40 is routed as `other/key`. Turned red by a resolution that reads
/// the dictionary first.
#[test]
fn a_peers_declaration_of_an_id_reads_before_the_dictionary() {
    let (a, _) = face(0xAA, true);
    let (b, sink_b) = face(0xBB, false);
    let fwd = router(&a, &b);
    bring(
        &fwd,
        FaceId(1),
        declare(build_declare_subscriber(1, 0, Some("lab/**"))),
    );
    bring(
        &fwd,
        FaceId(1),
        declare(build_declare_subscriber(2, 0, Some("other/**"))),
    );
    bring(
        &fwd,
        FaceId(0),
        declare(wz_session_core::declare_build::build_declare_kexpr(
            40,
            "other/key",
        )),
    );
    sink_b.reset();
    bring(
        &fwd,
        FaceId(0),
        push(build_push_aliased(40, None, b"declared")),
    );
    bring(
        &fwd,
        FaceId(0),
        push(build_push_aliased(41, None, b"shared")),
    );
    assert_eq!(
        pushed(&sink_b),
        ["other/key", "lab/rig/alpha"],
        "the declared id names the peer's key; an id it did not declare, the dictionary's"
    );
}

/// What A is sent of its put on `lab/rig` once B declared a subscriber by the dictionary's id,
/// when B's link holds the dictionary as `keyed` says.
fn pushed_to_a_subscriber_by_id(keyed: bool) -> Vec<String> {
    let (a, _) = face(0xAA, false);
    let (b, sink_b) = face(0xBB, keyed);
    let fwd = router(&a, &b);
    bring(
        &fwd,
        FaceId(1),
        declare(build_declare_subscriber(1, 40, None)),
    );
    bring(
        &fwd,
        FaceId(1),
        declare(build_declare_subscriber(2, 0, Some("lab/mark"))),
    );
    sink_b.reset();
    bring(&fwd, FaceId(0), push(build_push_literal("lab/rig", b"rig")));
    bring(
        &fwd,
        FaceId(0),
        push(build_push_literal("lab/mark", b"mark")),
    );
    pushed(&sink_b)
}

/// Turned red by a declaration resolved in the face's declarations alone (`resolve_declared`
/// handed `MappingSpaces::peer_only`).
#[test]
fn a_subscriber_declared_by_a_dictionary_id_is_held_on_its_key() {
    assert_eq!(pushed_to_a_subscriber_by_id(true), ["lab/rig", "lab/mark"]);
}

/// The CONTROL of the test above: without the dictionary the declaration by id holds nothing.
#[test]
fn a_subscriber_declared_by_a_dictionary_id_on_a_face_without_it_holds_nothing() {
    assert_eq!(pushed_to_a_subscriber_by_id(false), ["lab/mark"]);
}

/// What B, which declared a queryable on `lab/rig`, and A are sent of A's query by the
/// dictionary's id, when A's link holds the dictionary as `keyed` says: the keys of the Requests
/// B is sent, and whether A is sent a Final.
fn asked_by_id(keyed: bool) -> (Vec<String>, bool) {
    let (a, sink_a) = face(0xAA, keyed);
    let (b, sink_b) = face(0xBB, false);
    let fwd = router(&a, &b);
    bring(
        &fwd,
        FaceId(1),
        declare(build_declare_queryable(1, 0, Some("lab/rig"))),
    );
    sink_a.reset();
    sink_b.reset();
    let request = wz_session_core::request_build::build_request_query(
        7,
        WireKey::from_parts(40, None).expect("an id"),
    )
    .expect("a request");
    bring(&fwd, FaceId(0), NetworkMessage::Request(Box::new(request)));
    let asked = messages(&sink_b)
        .iter()
        .filter(|m| matches!(m, NetworkMessage::Request(_)))
        .filter_map(literal_key)
        .collect();
    let ended = messages(&sink_a)
        .iter()
        .any(|m| matches!(m, NetworkMessage::ResponseFinal(_)));
    (asked, ended)
}

/// Turned red by a Request resolved in the face's declarations alone (`route_request_held`).
#[test]
fn a_query_by_a_dictionary_id_reaches_the_queryable_of_its_key() {
    assert_eq!(asked_by_id(true), (vec!["lab/rig".to_owned()], false));
}

/// The CONTROL of the test above: without the dictionary the query names nothing, and A is told
/// it ended.
#[test]
fn a_query_by_a_dictionary_id_on_a_face_without_it_is_ended() {
    assert_eq!(asked_by_id(false), (Vec::new(), true));
}

/// The keys of the replies A is sent when B, whose link holds the dictionary as `keyed` says,
/// answers A's query on `lab/rig` by the dictionary's id in A's space (`M=0`), as a reply that
/// mirrors its query does.
fn replied_by_id(keyed: bool) -> Vec<String> {
    let (a, sink_a) = face(0xAA, false);
    let (b, sink_b) = face(0xBB, keyed);
    let fwd = router(&a, &b);
    bring(
        &fwd,
        FaceId(1),
        declare(build_declare_queryable(1, 0, Some("lab/rig"))),
    );
    sink_b.reset();
    let request = wz_session_core::request_build::build_request_query(
        7,
        WireKey::literal("lab/rig").expect("a literal key"),
    )
    .expect("a request");
    bring(&fwd, FaceId(0), NetworkMessage::Request(Box::new(request)));
    let rid = messages(&sink_b)
        .into_iter()
        .find_map(|m| match m {
            NetworkMessage::Request(request) => Some(request.rid),
            _ => None,
        })
        .expect("B is asked");
    let mut reply = wz_session_core::response_build::build_response_reply(
        rid,
        WireKey::literal("lab/rig").expect("a literal key"),
        b"reply",
    )
    .expect("a reply");
    wz_session_core::response_build::set_response_keyexpr_aliased(&mut reply, 40, None, false)
        .expect("an id the reply's key holds");
    sink_a.reset();
    bring(&fwd, FaceId(1), NetworkMessage::Response(Box::new(reply)));
    messages(&sink_a)
        .iter()
        .filter(|m| matches!(m, NetworkMessage::Response(_)))
        .filter_map(literal_key)
        .collect()
}

/// Turned red by a Response resolved in the face's declarations alone (`forward_response`), or
/// an `M=0` id not read in the dictionary.
#[test]
fn a_reply_by_a_dictionary_id_is_relayed_as_its_key() {
    assert_eq!(replied_by_id(true), ["lab/rig"]);
}

/// The CONTROL of the test above: without the dictionary the reply names nothing and is not
/// relayed.
#[test]
fn a_reply_by_a_dictionary_id_on_a_face_without_it_is_not_relayed() {
    assert!(replied_by_id(false).is_empty());
}

/// The keys of the subscribers A is told of when it asks by the dictionary's id for those on
/// `lab/rig`, B having declared one, when A's link holds the dictionary as `keyed` says.
fn answered_by_id(keyed: bool) -> Vec<String> {
    let (a, sink_a) = face(0xAA, keyed);
    let (b, _) = face(0xBB, false);
    let fwd = router(&a, &b);
    bring(
        &fwd,
        FaceId(1),
        declare(build_declare_subscriber(1, 0, Some("lab/rig"))),
    );
    sink_a.reset();
    let interest =
        wz_session_core::interest_build::build_interest_subscribers(3, true, false, 40, None)
            .expect("an interest");
    bring(&fwd, FaceId(0), NetworkMessage::Interest(interest));
    messages(&sink_a)
        .iter()
        .filter(|m| matches!(m, NetworkMessage::Declare(_)))
        .filter_map(literal_key)
        .collect()
}

/// Turned red by an Interest resolved in the face's declarations alone (`respond_to_interest`).
#[test]
fn an_interest_by_a_dictionary_id_is_answered_for_its_key() {
    assert_eq!(answered_by_id(true), ["lab/rig"]);
}

/// The CONTROL of the test above: without the dictionary the interest names nothing and is
/// answered with no subscriber.
#[test]
fn an_interest_by_a_dictionary_id_on_a_face_without_it_is_answered_with_none() {
    assert!(answered_by_id(false).is_empty());
}

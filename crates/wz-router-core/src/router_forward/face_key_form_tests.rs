// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's id of the dictionary of key ids every node shares, read by the router on each kind
//! that names a key, and each key the router sends a face named as that face's link names keys
//! (`docs/design/router-face-key-form.md`, sections 4 and 5). Each test gives a face its key ids
//! through its link, as an engine installs them before the face registers, and its control is the
//! same face without them or under another form.

use std::sync::Arc;

use super::test_session::TestRouter as RouterForwarder;
use super::test_session::{
    established_actions, fixture_session_init_params, RecordingLinkDriver, SessionLinkActions,
};
use super::*;
use wz_session_core::driver_loop::DictionaryRead;
use wz_session_core::inbound::{parse_inbound, InboundFrame};
use wz_session_core::link::LinkKind;
use wz_session_core::network_message::parse_frame_payload;
use wz_session_core::policy::KeyWireForm;
use wz_session_core::push_build::{build_push_aliased, build_push_literal};
use wz_session_core::shared_key_ids::{KeyIds, LinkKeys};
use wz_session_core::wire_key::WireKey;

const WIRE_CLIENT: u8 = 0b10;

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// A client face whose remote is `peer` over `driver`, and what its link was given.
fn client_over(
    driver: RecordingLinkDriver,
    peer: u8,
) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let sink = Arc::new(driver);
    let actions = established_actions(sink.clone(), fixture_session_init_params());
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(zid(peer).as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(WIRE_CLIENT));
    (actions, sink)
}

/// A client face whose remote is `peer`, whose link holds the dictionary when `keyed`, as the
/// engine that made the link installs it, and whose handshake announced the same one, and what its
/// link was given.
fn face(peer: u8, keyed: bool) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let (actions, sink) = client_over(RecordingLinkDriver::default(), peer);
    if keyed {
        let ids =
            KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("a valid dictionary");
        let announced = ids.digest();
        actions.install_link_keys(LinkKeys::new(Some(ids), KeyWireForm::Declared, 8));
        actions.admit_peer_dictionary(announced);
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
        declare(
            wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 0,
                suffix: Some("lab/**"),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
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
        declare(
            wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 0,
                suffix: Some("lab/**"),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
    );
    bring(
        &fwd,
        FaceId(1),
        declare(
            wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 2,
                mapping_id: 0,
                suffix: Some("other/**"),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
    );
    bring(
        &fwd,
        FaceId(0),
        declare(
            wz_session_core::lent_control::LentDeclaration::Keyexpr {
                mapping_id: core::num::NonZero::new(40).expect("a keyexpr id"),
                suffix: "other/key",
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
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
        declare(
            wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 40,
                suffix: None,
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
    );
    bring(
        &fwd,
        FaceId(1),
        declare(
            wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 2,
                mapping_id: 0,
                suffix: Some("lab/mark"),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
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
        declare(
            wz_session_core::lent_control::LentDeclaration::Queryable {
                id: 1,
                mapping_id: 0,
                suffix: Some("lab/rig"),
                info: wz_session_core::queryable_info::QueryableInfo::DEFAULT,
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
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
        declare(
            wz_session_core::lent_control::LentDeclaration::Queryable {
                id: 1,
                mapping_id: 0,
                suffix: Some("lab/rig"),
                info: wz_session_core::queryable_info::QueryableInfo::DEFAULT,
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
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
        declare(
            wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 0,
                suffix: Some("lab/rig"),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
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

/// The dictionary of these tests, one value every face that holds it shares, as the faces of one
/// session do.
fn dictionary() -> KeyIds {
    KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("a valid dictionary")
}

/// A client face whose remote is `peer`, whose link holds `ids` under `form`.
fn keyed_face(
    peer: u8,
    ids: &KeyIds,
    form: KeyWireForm,
) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let (actions, sink) = face(peer, false);
    actions.install_link_keys(LinkKeys::new(Some(ids.clone()), form, 8));
    actions.admit_peer_dictionary(ids.digest());
    (actions, sink)
}

/// A router holding `faces`, the first as face 0 and so on.
fn router_of(faces: &[&Arc<SessionLinkActions>]) -> RouterForwarder {
    let fwd = RouterForwarder::new(zid(0x01));
    for (at, actions) in faces.iter().enumerate() {
        fwd.register(FaceId(at as u64), actions);
    }
    fwd.tick();
    fwd
}

/// A key as the wire carries it: its id, the rest after the id, and whether the id is the
/// sender's (`M=1`).
type Wire = (wz_session_core::wire_id::ExprId, Option<String>, bool);

/// The key `key` sent whole.
fn whole(key: &str) -> Wire {
    (0, Some(key.to_owned()), true)
}

/// The keys, as the wire carries them, of the messages `sink` was given that `kind` takes.
fn wire_keys(sink: &RecordingLinkDriver, kind: fn(&NetworkMessage) -> bool) -> Vec<Wire> {
    messages(sink)
        .iter()
        .filter(|m| kind(m))
        .filter_map(super::face_key_form::wire_key_of)
        .collect()
}

fn is_push(m: &NetworkMessage) -> bool {
    matches!(m, NetworkMessage::Push(_))
}

fn is_request(m: &NetworkMessage) -> bool {
    matches!(m, NetworkMessage::Request(_))
}

fn is_response(m: &NetworkMessage) -> bool {
    matches!(m, NetworkMessage::Response(_))
}

fn is_declare(m: &NetworkMessage) -> bool {
    matches!(m, NetworkMessage::Declare(_))
}

/// One fan-out of A's puts on `lab/rig/alpha`, `lab/rig/gamma` and `lab/mark` to B under
/// `shared`, C under the literal form and D under `declared`, each holding the dictionary and
/// subscribed to `lab/**`: the keys each was sent, as the wire carries them.
fn fanned_to_three() -> [Vec<Wire>; 3] {
    let ids = dictionary();
    let (a, _) = face(0xAA, false);
    let (b, sink_b) = keyed_face(0xBB, &ids, KeyWireForm::Shared);
    let (c, sink_c) = keyed_face(0xCC, &ids, KeyWireForm::Literal);
    let (d, sink_d) = keyed_face(0xDD, &ids, KeyWireForm::Declared);
    let fwd = router_of(&[&a, &b, &c, &d]);
    for at in 1..=3 {
        bring(
            &fwd,
            FaceId(at),
            declare(
                wz_session_core::lent_control::LentDeclaration::Subscriber {
                    id: 1,
                    mapping_id: 0,
                    suffix: Some("lab/**"),
                }
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back(),
            ),
        );
    }
    for sink in [&sink_b, &sink_c, &sink_d] {
        sink.reset();
    }
    for (key, payload) in [
        ("lab/rig/alpha", b"alpha"),
        ("lab/rig/gamma", b"gamma"),
        ("lab/mark", b"mark1"),
    ] {
        bring(&fwd, FaceId(0), push(build_push_literal(key, payload)));
    }
    [
        wire_keys(&sink_b, is_push),
        wire_keys(&sink_c, is_push),
        wire_keys(&sink_d, is_push),
    ]
}

/// Each face of one fan-out is sent the Put in its own form: B, under `shared`, by the
/// dictionary's id, by an id and the rest, and whole where no entry is cheaper; C and D whole.
/// Turned red by a fan-out that sends every face the one encoded head
/// (`SharedCarrier::spliced_to`), a head of the wrong id or flags (`NamedHead::of`), or a form
/// that names keys under `literal` or `declared` (`FaceKeyForm::of`).
#[test]
fn each_face_of_a_fan_out_is_sent_the_put_in_its_own_form() {
    let [b, c, d] = fanned_to_three();
    assert_eq!(
        b,
        [
            (41, None, true),
            (40, Some("/gamma".to_owned()), true),
            whole("lab/mark"),
        ],
        "B under `shared`"
    );
    let all_whole = [
        whole("lab/rig/alpha"),
        whole("lab/rig/gamma"),
        whole("lab/mark"),
    ];
    assert_eq!(c, all_whole, "CONTROL: C under the literal form");
    assert_eq!(d, all_whole, "CONTROL: D under `declared`");
}

/// The heads made for one fan-out of A's put on `lab/rig/alpha` to B and C, both under `shared`
/// and subscribed to `lab/**`, C holding B's dictionary when `same` and another value of the same
/// entries otherwise, and the keys each was sent.
fn fanned_to_two_under_shared(same: bool) -> (usize, Vec<Wire>, Vec<Wire>) {
    let ids = dictionary();
    let other = if same { ids.clone() } else { dictionary() };
    let (a, _) = face(0xAA, false);
    let (b, sink_b) = keyed_face(0xBB, &ids, KeyWireForm::Shared);
    let (c, sink_c) = keyed_face(0xCC, &other, KeyWireForm::Shared);
    let fwd = router_of(&[&a, &b, &c]);
    for at in 1..=2 {
        bring(
            &fwd,
            FaceId(at),
            declare(
                wz_session_core::lent_control::LentDeclaration::Subscriber {
                    id: 1,
                    mapping_id: 0,
                    suffix: Some("lab/**"),
                }
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back(),
            ),
        );
    }
    sink_b.reset();
    sink_c.reset();
    bring(
        &fwd,
        FaceId(0),
        push(build_push_literal("lab/rig/alpha", b"alpha")),
    );
    let heads = fwd.on_tables().named_heads();
    (
        heads,
        wire_keys(&sink_b, is_push),
        wire_keys(&sink_c, is_push),
    )
}

/// One head serves every face of a fan-out that names keys by one dictionary: B and C, which hold
/// the same, are sent the shared bytes under the one head made for the first of them. Turned red
/// by a head made for each face (`SharedCarrier::spliced_to` not keeping it), or a fan-out that
/// sends such faces a message of their own and makes no head.
///
/// With `pubsub-ts-stack` a router records its routing on the message once for each destination
/// (`sends_shared`), so no fan-out is shared and none makes a head: B and C are each sent a
/// message of their own, still named by the id. Turned red there by a head made for a fan-out.
#[test]
fn faces_of_one_dictionary_share_the_one_head_their_fan_out_made() {
    assert_eq!(
        fanned_to_two_under_shared(true),
        (HEADS, vec![(41, None, true)], vec![(41, None, true)])
    );
}

/// The CONTROL of the test above: a face whose link holds another dictionary than the one the
/// head was made for, one of the same entries but not the same value, is served no head and is
/// sent a message of its own named by its own dictionary, so B and C are still both sent the put
/// by the id and one head is made. Turned red by a head served to a face of another dictionary
/// unchecked (`NamedHead::for_ids`), a head made for it, or the face sent the literal. With
/// `pubsub-ts-stack` no head is made, as the test above says.
#[test]
fn a_face_of_another_dictionary_is_sent_its_own_message_named_by_it() {
    assert_eq!(
        fanned_to_two_under_shared(false),
        (HEADS, vec![(41, None, true)], vec![(41, None, true)])
    );
}

/// The heads one fan-out to faces under `shared` makes: one where the fan-out is shared, none with
/// `pubsub-ts-stack`, whose fan-out is not.
const HEADS: usize = if cfg!(feature = "pubsub-ts-stack") {
    0
} else {
    1
};

/// The keys B, under `shared`, and C, under the literal form, both holding the dictionary and
/// subscribed to `lab/**`, are sent of A's puts on `lab/rig/alpha` and `lab/mark` under an egress
/// rule that denies a put on `denied`. B has declared the id the router names `lab/rig/alpha` by
/// as a key of its own, `lab/elsewhere`: a rule that judged the key as named, in B's spaces, would
/// read that key and not the router's.
#[cfg(feature = "access-acl")]
fn sent_under_egress_denying(denied: &str) -> [Vec<Wire>; 2] {
    use crate::interceptor::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, InterceptorConfig, Permission,
        SubjectSelector,
    };
    let ids = dictionary();
    let (a, _) = face(0xAA, false);
    let (b, sink_b) = keyed_face(0xBB, &ids, KeyWireForm::Shared);
    let (c, sink_c) = keyed_face(0xCC, &ids, KeyWireForm::Literal);
    let fwd = router_of(&[&a, &b, &c]);
    fwd.set_interceptors(
        InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject: SubjectSelector::Any,
                key_exprs: vec![denied.to_owned()],
                messages: vec![AclMessage::Put],
                flow: AclFlow::Egress,
                permission: Permission::Deny,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        })),
    );
    for at in 1..=2 {
        bring(
            &fwd,
            FaceId(at),
            declare(
                wz_session_core::lent_control::LentDeclaration::Subscriber {
                    id: 1,
                    mapping_id: 0,
                    suffix: Some("lab/**"),
                }
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back(),
            ),
        );
    }
    bring(
        &fwd,
        FaceId(1),
        declare(
            wz_session_core::lent_control::LentDeclaration::Keyexpr {
                mapping_id: core::num::NonZero::new(41).expect("a keyexpr id"),
                suffix: "lab/elsewhere",
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
    );
    sink_b.reset();
    sink_c.reset();
    for (key, payload) in [("lab/rig/alpha", b"alpha"), ("lab/mark", b"mark1")] {
        bring(&fwd, FaceId(0), push(build_push_literal(key, payload)));
    }
    [wire_keys(&sink_b, is_push), wire_keys(&sink_c, is_push)]
}

/// The egress rules judge the key the router routed, before it is named for the face: a rule
/// denying `lab/rig/alpha` keeps the put from B, which would be sent it by the dictionary's id, as
/// from C, which would be sent it whole. Turned red by naming moved before `admit_outbound` in
/// `FaceRouter::egress_through`: the rule then reads B's own key for the id and lets the put by.
#[cfg(feature = "access-acl")]
#[test]
fn the_egress_rules_judge_the_key_before_it_is_named_for_the_face() {
    assert_eq!(
        sent_under_egress_denying("lab/rig/alpha"),
        [vec![whole("lab/mark")], vec![whole("lab/mark")]]
    );
}

/// The CONTROL of the test above: a rule on another key lets both puts by, to B by the id and to
/// C whole. Turned red as the test above is, where a named put is judged with no key the rule can
/// read and dropped.
#[cfg(feature = "access-acl")]
#[test]
fn the_egress_rules_on_another_key_let_the_named_put_by() {
    assert_eq!(
        sent_under_egress_denying("lab/other"),
        [
            vec![(41, None, true), whole("lab/mark")],
            vec![whole("lab/rig/alpha"), whole("lab/mark")],
        ]
    );
}

/// A peer that announced itself a router is sent every key whole under `shared`, as a session
/// sends one, and a face under `literal` or `declared`, or with no dictionary, names no key by
/// one, nor does one whose peer announced another dictionary, or none: the router declares no key
/// expression, so nothing tells such a peer what an id names. Turned red by `FaceKeyForm::of` leaving
/// the peer's role or what it announced out, or naming keys under a form other than `shared`.
#[test]
fn only_a_face_under_shared_to_a_peer_no_router_names_keys_by_the_dictionary() {
    use super::face_key_form::FaceKeyForm;
    let keys = |form| Some(keyed_face(0xAA, &dictionary(), form).0.link_keys());
    assert!(FaceKeyForm::of(keys(KeyWireForm::Shared), false).names_by_ids());
    assert!(
        !FaceKeyForm::of(keys(KeyWireForm::Shared), true).names_by_ids(),
        "a router peer"
    );
    assert!(!FaceKeyForm::of(keys(KeyWireForm::Literal), false).names_by_ids());
    assert!(!FaceKeyForm::of(keys(KeyWireForm::Declared), false).names_by_ids());
    assert!(
        !FaceKeyForm::of(Some(LinkKeys::new(None, KeyWireForm::Shared, 8)), false).names_by_ids(),
        "a link with no dictionary"
    );
    assert!(!FaceKeyForm::of(None, false).names_by_ids(), "no link");
    let (apart, _) = keyed_face(0xAA, &dictionary(), KeyWireForm::Shared);
    let another = KeyIds::new([(40, "lab/rig")]).expect("a valid dictionary");
    for announced in [another.digest(), None] {
        apart.admit_peer_dictionary(announced);
        assert!(
            !FaceKeyForm::of(Some(apart.link_keys()), false).names_by_ids(),
            "a peer that announced {announced:?}"
        );
    }
}

/// A face of any form whose peer announced no dictionary is read by it until the peer declares
/// another key under an id of it: from there on its undeclared ids name no key, but for those of the
/// router's own space. Over a link that may lose a declaration it is read so for what the peer
/// declares alone, and only under `shared`, by which the deployment vouches for it. It is sent every
/// key whole throughout. The CONTROLs are the dictionary's own key
/// declared under its id, a key declared under an id outside it, and a peer that announced the same
/// dictionary. Turned red by a face that does not tell its link of its peer's declarations
/// (`FaceRuntime::hear_key_declared`), or by one that reads by the dictionary past them
/// (`FaceRuntime::key_table_reading`).
#[test]
fn a_vouched_face_is_read_by_the_dictionary_until_it_declares_another_key() {
    let ids = dictionary();
    let held = DictionaryRead::Every;
    let (shared, declared) = (KeyWireForm::Shared, KeyWireForm::Declared);
    let scenes = [
        (LinkKind::Tcp, shared, DictionaryRead::Vouched),
        (LinkKind::Udp, shared, DictionaryRead::Said),
        (LinkKind::Tcp, declared, DictionaryRead::Vouched),
        (LinkKind::Udp, declared, DictionaryRead::Ours),
    ]
    .into_iter()
    .flat_map(|(kind, form, vouched)| {
        [
            (None, None, vouched),
            (None, Some((40, "lab/rig")), vouched),
            (None, Some((7, "lab/own")), vouched),
            (None, Some((40, "lab/own")), DictionaryRead::Ours),
            (ids.digest(), Some((40, "lab/own")), held),
        ]
        .map(|(announced, declared, read)| (kind, form, announced, declared, read))
    });
    for (kind, form, announced, declared, read) in scenes {
        let what = format!("{kind:?}, {form:?}, announced {announced:?}, declared {declared:?}");
        let (peer, _sink) = client_over(RecordingLinkDriver::of_kind(kind), 0xAA);
        peer.install_link_keys(LinkKeys::new(Some(ids.clone()), form, 8));
        peer.admit_peer_dictionary(announced);
        let fwd = router_of(&[&peer]);
        if let Some((id, key)) = declared {
            let declaration = wz_session_core::lent_control::LentDeclaration::Keyexpr {
                mapping_id: core::num::NonZero::new(id).expect("a keyexpr id"),
                suffix: key,
            };
            bring(
                &fwd,
                FaceId(0),
                declare(
                    declaration
                        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                        .read_back(),
                ),
            );
        }
        let on = fwd.on_tables();
        let face = &on.tables.faces.held(FaceId(0)).runtime;
        let names = announced.is_some() && form == shared;
        assert_eq!(face.key_form.names_by_ids(), names, "{what}");
        assert_eq!(face.key_table_reading().dictionary(), read, "{what}");
    }
}

/// A message of a silent peer's that its link lost ends what is read on that silence, whether the face's
/// own link lost it or one joined to it, and leaves the peer read where a number it declared no key by
/// showed before that it holds the dictionary. The CONTROLs are the same with nothing lost, a number
/// outside the dictionary, and one the peer declared a key by, which show nothing. Turned red by a router
/// that takes no loss (`FaceRead::event`), that looks the joined link up as a face of its own
/// (`OnTables::take_loss`), that hears no number or one that was declared (`OnTables::hear_number`), or
/// that lets a loss undo what was shown (`FaceKeyForm::take`).
#[test]
fn a_loss_ends_what_is_read_of_a_silent_peer_unless_a_number_showed_first() {
    const OWN: FaceId = FaceId(0);
    const JOINED: FaceId = FaceId(7);
    let (every, vouched, ours) = (
        DictionaryRead::Every,
        DictionaryRead::Vouched,
        DictionaryRead::Ours,
    );
    for (declared, number, lost_on, read) in [
        (None, None, None, vouched),
        (None, None, Some(OWN), ours),
        (None, None, Some(JOINED), ours),
        (None, Some(41), None, every),
        (None, Some(41), Some(OWN), every),
        (None, Some(41), Some(JOINED), every),
        (None, Some(7), Some(OWN), ours),
        (Some((41, "lab/rig/alpha")), Some(41), Some(OWN), ours),
    ] {
        let what = format!("declared {declared:?}, named {number:?}, lost on {lost_on:?}");
        let silent = || {
            let (peer, _) = client_over(RecordingLinkDriver::of_kind(LinkKind::Tcp), 0xAA);
            peer.install_link_keys(LinkKeys::new(Some(dictionary()), KeyWireForm::Declared, 8));
            peer.admit_peer_dictionary(None);
            peer
        };
        let (peer, joined) = (silent(), silent());
        let fwd = router_of(&[&peer]);
        fwd.register_joined(JOINED, OWN, &joined);
        if let Some((id, key)) = declared {
            let declaration = wz_session_core::lent_control::LentDeclaration::Keyexpr {
                mapping_id: core::num::NonZero::new(id).expect("a keyexpr id"),
                suffix: key,
            };
            let written = declaration
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back();
            bring(&fwd, OWN, declare(written));
        }
        if let Some(number) = number {
            bring(&fwd, OWN, push(build_push_aliased(number, None, b"shows")));
        }
        if let Some(lost_on) = lost_on {
            let reading = joined.key_table_reading().with_dictionary(ours);
            let mut host = |_: IterationEvent<'_, '_>| {};
            fwd.read_unit(lost_on, &mut host, &mut |hand| {
                hand.event(IterationEvent::KeyTable(reading));
            });
        }
        let on = fwd.on_tables();
        let face = &on.tables.faces.held(OWN).runtime;
        assert_eq!(face.key_table_reading().dictionary(), read, "{what}");
    }
}

/// What settled how a peer is read stands against what comes behind it from another link of the face: a
/// loss takes nothing back of what a number showed, nor a number of what a loss or a declaration ended.
/// A declaration against the dictionary alone ends what a number showed. Turned red by a face that takes
/// each answer as it comes (`FaceKeyForm::take`), or a declaration as a number (`FaceKeyForm::take_against`).
#[test]
fn what_settled_a_face_stands_against_an_answer_that_comes_late() {
    use super::face_key_form::FaceKeyForm;
    use wz_session_core::driver_loop::KeyTableReading;
    type Take = fn(&FaceKeyForm);
    let number: Take =
        |form| form.take(KeyTableReading::UNAGREED.with_dictionary(DictionaryRead::Every));
    let loss: Take =
        |form| form.take_loss(KeyTableReading::UNAGREED.with_dictionary(DictionaryRead::Ours));
    let against: Take =
        |form| form.take_against(KeyTableReading::UNAGREED.with_dictionary(DictionaryRead::Ours));
    for (what, takes, read) in [
        (
            "a loss behind a number",
            [number, loss],
            DictionaryRead::Every,
        ),
        (
            "a number behind a loss",
            [loss, number],
            DictionaryRead::Ours,
        ),
        (
            "a number behind a declaration",
            [against, number],
            DictionaryRead::Ours,
        ),
        (
            "a declaration behind a number",
            [number, against],
            DictionaryRead::Ours,
        ),
    ] {
        let (peer, _) = client_over(RecordingLinkDriver::of_kind(LinkKind::Tcp), 0xAA);
        peer.install_link_keys(LinkKeys::new(Some(dictionary()), KeyWireForm::Declared, 8));
        peer.admit_peer_dictionary(None);
        let form = FaceKeyForm::of(Some(peer.link_keys()), false);
        assert_eq!(form.read(), DictionaryRead::Vouched, "CONTROL: {what}");
        takes.iter().for_each(|take| take(&form));
        assert_eq!(form.read(), read, "{what}");
    }
}

/// The key of the Request B, which declared a queryable on `lab/**` and whose link names keys
/// under `form` with the dictionary, is sent for A's query on `lab/rig/alpha`.
fn asked_of_b_under(form: KeyWireForm) -> Vec<Wire> {
    let ids = dictionary();
    let (a, _) = face(0xAA, false);
    let (b, sink_b) = keyed_face(0xBB, &ids, form);
    let fwd = router_of(&[&a, &b]);
    bring(
        &fwd,
        FaceId(1),
        declare(
            wz_session_core::lent_control::LentDeclaration::Queryable {
                id: 1,
                mapping_id: 0,
                suffix: Some("lab/**"),
                info: wz_session_core::queryable_info::QueryableInfo::DEFAULT,
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
    );
    sink_b.reset();
    let request = wz_session_core::request_build::build_request_query(
        7,
        WireKey::literal("lab/rig/alpha").expect("a literal key"),
    )
    .expect("a request");
    bring(&fwd, FaceId(0), NetworkMessage::Request(Box::new(request)));
    wire_keys(&sink_b, is_request)
}

/// A Request to a face under `shared` names its key by the dictionary. Turned red by a Request
/// sent with no naming in `FaceRouter::egress_through`, or `FaceKeyForm::name` leaving
/// Requests out.
#[test]
fn a_request_to_a_face_under_shared_names_its_key_by_the_dictionary() {
    assert_eq!(asked_of_b_under(KeyWireForm::Shared), [(41, None, true)]);
}

/// The CONTROL of the test above: under `declared` the Request names its key whole.
#[test]
fn a_request_to_a_face_under_declared_names_its_key_whole() {
    assert_eq!(
        asked_of_b_under(KeyWireForm::Declared),
        [whole("lab/rig/alpha")]
    );
}

/// The keys of the replies A, under `shared` with the dictionary, is sent for its query on
/// `lab/rig/alpha` asked as `asked` names it, B answering on that key and on `lab/rig/beta`.
fn replied_to_a_asking(asked: WireKey<'_>) -> Vec<Wire> {
    let ids = dictionary();
    let (a, sink_a) = keyed_face(0xAA, &ids, KeyWireForm::Shared);
    let (b, sink_b) = face(0xBB, false);
    let fwd = router_of(&[&a, &b]);
    bring(
        &fwd,
        FaceId(1),
        declare(
            wz_session_core::lent_control::LentDeclaration::Queryable {
                id: 1,
                mapping_id: 0,
                suffix: Some("lab/**"),
                info: wz_session_core::queryable_info::QueryableInfo::DEFAULT,
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
    );
    sink_b.reset();
    let request = wz_session_core::request_build::build_request_query(7, asked).expect("a request");
    bring(&fwd, FaceId(0), NetworkMessage::Request(Box::new(request)));
    let rid = messages(&sink_b)
        .into_iter()
        .find_map(|m| match m {
            NetworkMessage::Request(request) => Some(request.rid),
            _ => None,
        })
        .expect("B is asked");
    sink_a.reset();
    for key in ["lab/rig/alpha", "lab/rig/beta"] {
        let reply = wz_session_core::response_build::build_response_reply(
            rid,
            WireKey::literal(key).expect("a literal key"),
            b"reply",
        )
        .expect("a reply");
        bring(&fwd, FaceId(1), NetworkMessage::Response(Box::new(reply)));
    }
    wire_keys(&sink_a, is_response)
}

/// A reply on the key of a query that came by the dictionary's id is relayed under the same id
/// with the `M` bit turned, the id being in the querier's space; a reply on another key goes
/// whole. Turned red by a fan that keeps no key (`FaceKeyForm::asked_key`, `PendingQueries::keep_asked`),
/// a relay that skips the mirror (`FaceRouter::mirror_reply`), or a Response named as a Put is.
#[test]
fn a_reply_mirrors_a_query_that_came_by_a_dictionary_id() {
    assert_eq!(
        replied_to_a_asking(WireKey::from_parts(41, None).expect("an id")),
        [(41, None, false), whole("lab/rig/beta")]
    );
}

/// The CONTROL of the test above: a query asked whole is answered whole, on either key.
#[test]
fn a_reply_to_a_query_asked_whole_goes_whole() {
    assert_eq!(
        replied_to_a_asking(WireKey::literal("lab/rig/alpha").expect("a literal key")),
        [whole("lab/rig/alpha"), whole("lab/rig/beta")]
    );
}

/// The keys of the subscribers A, whose link names keys under `form` with the dictionary, is
/// told of when it asks for those on `lab/**`, B having declared one on `lab/rig/alpha`.
fn told_to_a_under(form: KeyWireForm) -> Vec<Wire> {
    let ids = dictionary();
    let (a, sink_a) = keyed_face(0xAA, &ids, form);
    let (b, _) = face(0xBB, false);
    let fwd = router_of(&[&a, &b]);
    bring(
        &fwd,
        FaceId(1),
        declare(
            wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 0,
                suffix: Some("lab/rig/alpha"),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
    );
    sink_a.reset();
    let interest = wz_session_core::interest_build::build_interest_subscribers(
        3,
        true,
        false,
        0,
        Some("lab/**"),
    )
    .expect("an interest");
    bring(&fwd, FaceId(0), NetworkMessage::Interest(interest));
    wire_keys(&sink_a, is_declare)
}

/// The declarations that answer an Interest of a face under `shared` name their keys by the
/// dictionary. Turned red by `FaceKeyForm::name` leaving declarations out.
#[test]
fn an_interests_answer_to_a_face_under_shared_names_its_keys_by_the_dictionary() {
    assert_eq!(told_to_a_under(KeyWireForm::Shared), [(41, None, true)]);
}

/// The CONTROL of the test above: under `declared` the answer names its keys whole.
#[test]
fn an_interests_answer_to_a_face_under_declared_names_its_keys_whole() {
    assert_eq!(
        told_to_a_under(KeyWireForm::Declared),
        [whole("lab/rig/alpha")]
    );
}

/// The keys of the declarations a peer face whose link names keys under `form` with the
/// dictionary is replayed as it comes up late to a peer node that already holds A's subscriber on
/// `lab/rig/alpha`, queryable on `lab/rig` and, with the token tables, token on
/// `lab/rig/gamma`: what the node tells a new peer face unasked
/// (`FaceRouter::replay_declarations_to_new_face`).
fn replayed_to_a_late_peer_under(form: KeyWireForm) -> Vec<Wire> {
    const WIRE_PEER: u8 = 0b01;
    let ids = dictionary();
    let (a, _) = face(0xAA, false);
    let fwd = RouterForwarder::peer(zid(0x01));
    fwd.register(FaceId(0), &a);
    fwd.tick();
    bring(
        &fwd,
        FaceId(0),
        declare(
            wz_session_core::lent_control::LentDeclaration::Subscriber {
                id: 1,
                mapping_id: 0,
                suffix: Some("lab/rig/alpha"),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
    );
    bring(
        &fwd,
        FaceId(0),
        declare(
            wz_session_core::lent_control::LentDeclaration::Queryable {
                id: 2,
                mapping_id: 0,
                suffix: Some("lab/rig"),
                info: wz_session_core::queryable_info::QueryableInfo::DEFAULT,
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
    );
    #[cfg(feature = "routing-token-tables")]
    bring(
        &fwd,
        FaceId(0),
        declare(
            wz_session_core::lent_control::LentDeclaration::Token {
                id: 3,
                mapping_id: 0,
                suffix: Some("lab/rig/gamma"),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back(),
        ),
    );
    let (late, sink_late) = keyed_face(0xBB, &ids, form);
    late.fact_peer_whatami(|s| *s = Some(WIRE_PEER));
    sink_late.reset();
    fwd.register(FaceId(1), &late);
    wire_keys(&sink_late, is_declare)
}

/// A new peer face under `shared` is replayed the declarations the node held in its own form:
/// each key by the dictionary's id, or by an id and the rest. The face's form is read as it
/// registers, before the replay. Turned red by a replay sent with no naming (a declaration
/// building that leaves `FaceRouter::egress_through`), or a face whose form is set after the
/// replay runs (`FaceRuntime::new`).
#[test]
fn a_late_peer_face_under_shared_is_replayed_the_declarations_by_the_dictionary() {
    let expected = [
        vec![(41, None, true), (40, None, true)],
        #[cfg(feature = "routing-token-tables")]
        vec![(40, Some("/gamma".to_owned()), true)],
    ]
    .concat();
    assert_eq!(replayed_to_a_late_peer_under(KeyWireForm::Shared), expected);
}

/// The CONTROL of the test above: a new peer face under the literal form is replayed every key
/// whole.
#[test]
fn a_late_peer_face_under_literal_is_replayed_the_declarations_whole() {
    let expected = [
        vec![whole("lab/rig/alpha"), whole("lab/rig")],
        #[cfg(feature = "routing-token-tables")]
        vec![whole("lab/rig/gamma")],
    ]
    .concat();
    assert_eq!(
        replayed_to_a_late_peer_under(KeyWireForm::Literal),
        expected
    );
}

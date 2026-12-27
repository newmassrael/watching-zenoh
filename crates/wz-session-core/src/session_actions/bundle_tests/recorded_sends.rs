// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session hands its link, read off a link that keeps every frame with the channel and the
//! priority it came at, and each raising of the fence: the bytes of a send, the order of a
//! declaration and the data around it, the keys a link holds, and the sends a build has no codec
//! for.

use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::Mutex;

use super::{params, PlainRuntime, SessionLinkActions, StillClock};
use crate::link::{BoxedLinkDriver, CloseWait, LinkSendOutcome};
use crate::qos::Priority;
use crate::reliability::Reliability;
use crate::session_init_params::SessionInitParams;

/// A link that takes every frame and keeps it.
#[derive(Default)]
pub(super) struct RecordingLink {
    frames: Mutex<Vec<(Vec<u8>, Reliability, Priority)>>,
    /// The number of frames handed over at each raising of the fence.
    fences: Mutex<Vec<usize>>,
    /// Whether it writes each batch behind its length, as a stream does.
    streamed: bool,
    /// The bound of the datagrams it carries best-effort frames on beside its stream, if it does.
    companion: Option<usize>,
}

impl RecordingLink {
    /// One that writes lengths, beside datagrams of `companion` bytes if it carries any: what
    /// `recorded_batches` sends over, where the build has it.
    #[cfg(all(
        feature = "codec-init-body",
        feature = "codec-push",
        feature = "transport-batching",
        feature = "transport-fragmentation"
    ))]
    pub(super) fn streamed(companion: Option<usize>) -> Self {
        Self {
            streamed: true,
            companion,
            ..Self::default()
        }
    }

    pub(super) fn frames(&self) -> Vec<(Vec<u8>, Reliability, Priority)> {
        self.frames.lock().expect("no send panicked").clone()
    }

    pub(super) fn count(&self) -> usize {
        self.frames().len()
    }
}

impl BoxedLinkDriver for RecordingLink {
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.send_prioritized(bytes, reliability, Priority::DEFAULT)
    }

    fn send_prioritized(
        &self,
        bytes: &[u8],
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        self.frames
            .lock()
            .expect("no send panicked")
            .push((bytes.to_vec(), reliability, priority));
        LinkSendOutcome::Sent
    }

    fn tx_fence(&self) {
        let handed = self.count();
        self.fences.lock().expect("no fence panicked").push(handed);
    }

    fn open_blocking(&self) {}

    fn close(&self, _: CloseWait) {}

    fn batch_length_prefixed(&self) -> bool {
        self.streamed
    }

    fn link_mtu_for(&self, class: Reliability) -> usize {
        match (class, self.companion) {
            (Reliability::BestEffort, Some(bound)) => bound,
            _ => self.link_mtu(),
        }
    }

    fn batch_length_prefixed_for(&self, class: Reliability) -> bool {
        self.streamed && (class == Reliability::Reliable || self.companion.is_none())
    }
}

pub(super) type Recorded = (
    Arc<SessionLinkActions<PlainRuntime, StillClock>>,
    Arc<RecordingLink>,
);

/// A session of `params` mid-handshake over a [`RecordingLink`], and the link.
fn handshaking(params: SessionInitParams) -> Recorded {
    handshaking_over(RecordingLink::default(), params)
}

/// [`handshaking`] over `link`.
pub(super) fn handshaking_over(link: RecordingLink, params: SessionInitParams) -> Recorded {
    let link = Arc::new(link);
    let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
        link.clone(),
        params,
        StillClock,
    )
    .expect("the heap has room");
    (actions, link)
}

/// [`handshaking`] established, as a session that sends data stands.
pub(super) fn established(params: SessionInitParams) -> Recorded {
    let (actions, link) = handshaking(params);
    actions.enter_established();
    (actions, link)
}

/// Whether `frame` holds `bytes` in a row.
#[cfg(any(
    feature = "codec-push",
    all(feature = "codec-request", feature = "request-query")
))]
pub(super) fn holds(frame: &[u8], bytes: &[u8]) -> bool {
    frame.windows(bytes.len()).any(|window| window == bytes)
}

/// A reply and its final leave on the reliable channel, the reply as its frame's encoder writes it,
/// and take the link's numbers in a row from the first it was made with. Turned red by a send that
/// writes the reply another way, or a final that takes a number of its own.
#[cfg(all(feature = "codec-response", feature = "codec-response-final"))]
#[test]
fn a_reply_and_its_final_leave_as_encoded_and_take_the_links_numbers_in_a_row() {
    let reply = || {
        crate::response_build::ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("home/temp").expect("a key"),
            b"21.0",
        )
        .build()
        .expect("a reply")
    };
    let mut params = params();
    params.initial_sn = 7;
    let (actions, link) = established(params);
    actions.send_response(reply());
    actions.send_response_final(42, crate::sample::QosLevel::DEFAULT);
    let frames = link.frames();
    assert_eq!(frames.len(), 2);
    assert_eq!(
        frames[0].0,
        crate::frame_encode::encode_frame_with_response(7, reply(), true)
    );
    assert_eq!(frames[1].0[1], 8, "the final's number follows the reply's");
    for (_, reliability, _) in &frames {
        assert_eq!(*reliability, Reliability::Reliable);
    }
}

/// Each reason a session closes for leaves in one Close of two bytes on the reliable channel, its
/// reason the byte upstream names it by
/// (`commons/zenoh-protocol/src/transport/close.rs` @ `pub const UNRESPONSIVE`), written here as
/// a number so that no change of the enum passes. The Close of a session that never established
/// names its link alone. Turned red by a reason that leaves as another, or by a Close not counted.
#[cfg(all(feature = "codec-close", feature = "action-trace"))]
#[test]
fn each_close_reason_leaves_as_upstreams_byte() {
    use crate::close_reason::CloseReason;
    for (reason, byte) in [
        (CloseReason::Generic, 0u8),
        (CloseReason::Unsupported, 1),
        (CloseReason::Invalid, 2),
        (CloseReason::MaxSessions, 3),
        (CloseReason::MaxLinks, 4),
        (CloseReason::Expired, 5),
        (CloseReason::Unresponsive, 6),
        (CloseReason::ConnectionToSelf, 7),
    ] {
        let (actions, link) = handshaking(params());
        actions.send_close_with_reason(reason);
        let frames = link.frames();
        assert_eq!(frames.len(), 1, "{reason:?}");
        assert_eq!(
            (frames[0].0.as_slice(), frames[0].1),
            (
                &[wz_codecs::wire_const::T_MID_CLOSE, byte][..],
                Reliability::Reliable
            ),
            "{reason:?}"
        );
        assert_eq!(
            actions.trace_snapshot().send_close_frame_with_reason,
            1,
            "{reason:?}"
        );
    }
}

/// A session is QoS only where both sides offer it, and QoS and lowlatency exclude each other:
/// whichever is offered first stands and the other's offer is refused. Turned red by a peer's
/// refusal that leaves the offer standing, or by an offer that reads only the other's order.
#[cfg(feature = "transport-qos")]
#[test]
fn qos_is_what_both_sides_offer_and_excludes_lowlatency() {
    let (actions, _link) = handshaking(params());
    assert!(!actions.is_qos(), "not offered");
    assert!(actions.set_qos_offer(true));
    actions.negotiate_qos_against_peer(true);
    assert!(actions.is_qos());
    actions.negotiate_qos_against_peer(false);
    assert!(!actions.is_qos(), "the peer has none");

    #[cfg(feature = "transport-lowlatency")]
    {
        let (low, _link) = handshaking(params());
        assert!(low.set_lowlatency_offer(true));
        assert!(!low.set_qos_offer(true) && !low.is_qos());
        let (qos, _link) = handshaking(params());
        assert!(qos.set_qos_offer(true));
        assert!(!qos.set_lowlatency_offer(true) && !qos.is_lowlatency());
        assert!(qos.is_qos());
    }
}

/// A session opened again negotiates from what this node offers and not from what its last link
/// came to: each capability is merged into the slot it is offered in, and every merge moves one
/// way. Each arm first moves its slot away from the offer, or it would pass with nothing reset.
/// Turned red by a slot the reopen leaves standing.
#[cfg(feature = "session-reconnect")]
#[test]
fn a_session_opened_again_negotiates_from_its_offer() {
    use crate::extpatch::{CURRENT_PATCH, NO_PATCH};
    const { assert!(CURRENT_PATCH > NO_PATCH, "a level to fall from") };

    let (actions, _link) = handshaking(params());
    actions.negotiate_patch_against_peer(NO_PATCH);
    assert_eq!(actions.negotiated_patch(), NO_PATCH);
    #[cfg(feature = "transport-qos")]
    {
        assert!(actions.set_qos_offer(true));
        actions.negotiate_qos_against_peer(false);
        assert!(!actions.is_qos());
    }
    #[cfg(feature = "session-extcompression")]
    {
        actions.set_compression_offer(true);
        actions.negotiate_compression_against_peer(false);
        assert!(!actions.is_compression());
    }
    #[cfg(feature = "session-extshm")]
    {
        actions.set_shm_offer(true);
        actions.negotiate_shm_against_peer(false);
        assert!(!actions.is_shm());
    }

    actions.reset_for_reopen(actions.kernel_peer());

    assert!(!actions.patch_was_negotiated(), "no level agreed yet");
    actions.negotiate_patch_against_peer(CURRENT_PATCH);
    assert_eq!(actions.negotiated_patch(), CURRENT_PATCH);
    #[cfg(feature = "transport-qos")]
    assert!(actions.is_qos());
    #[cfg(feature = "session-extcompression")]
    assert!(actions.is_compression());
    #[cfg(feature = "session-extshm")]
    assert!(actions.is_shm());

    // QoS excludes lowlatency, so it is asked of a session of its own.
    #[cfg(feature = "transport-lowlatency")]
    {
        let (low, _link) = handshaking(params());
        assert!(low.set_lowlatency_offer(true));
        low.negotiate_lowlatency_against_peer(false);
        assert!(!low.is_lowlatency());
        low.reset_for_reopen(low.kernel_peer());
        assert!(low.is_lowlatency());
    }

    // A band left standing refuses the next acceptor instead of narrowing to it.
    #[cfg(all(feature = "session-extqos", feature = "codec-init-body"))]
    {
        use crate::extqos::{encode_qos_ext_for, QosLinkState};
        use crate::session_actions::LinkPriorityRange;
        let band = |from, to| QosLinkState {
            priorities: Some(LinkPriorityRange::new(from, to)),
            reliability: None,
        };
        let first = band(Priority::InteractiveHigh, Priority::InteractiveLow);
        let second = band(Priority::DataHigh, Priority::Data);
        let (qos, _link) = handshaking(params());
        assert!(qos.set_qos_offer(true));
        qos.negotiate_qos_link_against_peer(true, &[encode_qos_ext_for(&first)])
            .expect("a dialler that states no band takes the acceptor's");
        assert_eq!(qos.qos_link_metadata(), first);
        qos.reset_for_reopen(qos.kernel_peer());
        qos.negotiate_qos_link_against_peer(true, &[encode_qos_ext_for(&second)])
            .expect("and the next acceptor's");
        assert_eq!(qos.qos_link_metadata(), second);
    }
}

/// The peer's region is the one its last Init named: an Init that names none leaves none, and a
/// session opened again has heard of none. Turned red by a region that outlives its Init or its
/// link.
#[test]
fn a_peers_region_is_the_one_its_last_init_named() {
    use crate::extregion::{encode_region_name_ext, RegionName};
    let (actions, _link) = handshaking(params());
    let south = RegionName::new("south-1").expect("a region's name");
    let named = [encode_region_name_ext(&south).expect("encodes")];
    assert!(actions.admit_peer_region(&named));
    assert_eq!(actions.peer_region(), Some(south.clone()));
    assert!(actions.admit_peer_region(&[]), "none named is no offence");
    assert_eq!(actions.peer_region(), None);
    #[cfg(feature = "session-reconnect")]
    {
        assert!(actions.admit_peer_region(&named));
        assert_eq!(actions.peer_region(), Some(south));
        actions.reset_for_reopen(actions.kernel_peer());
        assert_eq!(actions.peer_region(), None);
    }
}

/// A send whose codec the build leaves out is refused by that name and hands the link nothing: the
/// method stands in every build, so a caller learns of it from the answer. Turned red by a send
/// that answers `Ok` with nothing written.
#[cfg(any(
    not(feature = "codec-push"),
    not(feature = "codec-request"),
    not(feature = "declare-keyexpr"),
    not(feature = "declare-subscriber"),
    not(feature = "declare-queryable"),
    not(feature = "declare-token"),
    not(feature = "declare-interest"),
    not(feature = "transport-batching")
))]
#[test]
fn a_send_the_build_has_no_codec_for_is_refused_with_nothing_written() {
    let (actions, link) = established(params());
    #[cfg(not(all(
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    )))]
    {
        use crate::send_declare_error::SendDeclareError;
        #[cfg(not(all(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        )))]
        let key = || crate::named_key::NamedKey::literal("home/temp").expect("a key");
        let refused = Err::<(), _>(SendDeclareError::FeatureDisabled);
        #[cfg(not(feature = "declare-keyexpr"))]
        assert_eq!(actions.send_declare_keyexpr(1, "home/temp"), refused);
        #[cfg(not(feature = "declare-subscriber"))]
        assert_eq!(actions.send_declare_subscriber(1, key()), refused);
        #[cfg(not(feature = "declare-queryable"))]
        assert_eq!(actions.send_declare_queryable(1, key(), false), refused);
        #[cfg(not(feature = "declare-token"))]
        assert_eq!(actions.send_declare_token(1, key()), refused);
    }
    #[cfg(not(all(
        feature = "codec-push",
        feature = "codec-request",
        feature = "declare-interest",
        feature = "transport-batching"
    )))]
    {
        let refused = Err(crate::send_wire_error::SendWireError::FeatureDisabled);
        #[cfg(not(feature = "codec-push"))]
        assert_eq!(
            actions.send_push_literal("home/temp", b"data", true),
            refused
        );
        #[cfg(not(feature = "codec-request"))]
        assert_eq!(actions.send_request_query(7, 0, Some("home/temp")), refused);
        #[cfg(not(feature = "declare-interest"))]
        assert_eq!(
            actions.send_interest_liveliness_subscriber(1, false, 0, Some("home/temp")),
            refused
        );
        #[cfg(not(feature = "transport-batching"))]
        assert_eq!(
            [
                actions.batch_start(),
                actions.batch_flush(),
                actions.batch_stop()
            ],
            [refused, refused, refused]
        );
    }
    assert_eq!(link.count(), 0);
}

/// A put with metadata leaves as the builder writes it with that metadata. Turned red by a send
/// that drops the source or the QoS it was given.
#[cfg(feature = "codec-push")]
#[test]
fn a_put_leaves_with_the_metadata_it_was_given() {
    use crate::sample::{QosLevel, SourceInfo};
    use wz_codecs_test_support::TestWire;
    let (actions, link) = established(params());
    let source = SourceInfo::new(&[0xCA, 0xFE], 5, 7);
    let meta = crate::metadata::PushMetadata {
        source_info: Some(&source),
        qos: Some(QosLevel::from_raw(0x10)),
        ..Default::default()
    };
    actions
        .send_push_with_meta_literal("home/temp", b"data", true, &meta)
        .expect("sent");
    let built = crate::push_build::build_push_literal_with_meta("home/temp", b"data", &meta)
        .expect("built")
        .wire();
    assert_eq!(link.count(), 1);
    assert!(holds(&link.frames()[0].0, &built));
}

/// What a query is asked with leaves in its Request as the builder writes it, and a query that
/// states nothing, or an attachment of no bytes, leaves as the bare one. Turned red by a stated
/// value that does not reach the Request, or an empty one that does.
#[cfg(all(feature = "codec-request", feature = "request-query"))]
#[test]
fn a_query_leaves_with_what_it_was_asked_with() {
    use crate::metadata::QueryMetadata;
    use crate::query_mode::{ConsolidationMode, QueryTarget};
    use crate::request_build::RequestQueryBuilder;
    use wz_codecs_test_support::TestWire;
    let built = |with: fn(RequestQueryBuilder) -> RequestQueryBuilder| {
        let key = crate::wire_key::WireKey::literal("home/temp").expect("a key");
        with(RequestQueryBuilder::new(42, key))
            .build()
            .expect("built")
            .wire()
    };
    let bare = built(|query| query);
    let mut asked = alloc::vec![
        ("nothing", QueryMetadata::default(), bare.clone()),
        (
            "a target",
            QueryMetadata {
                target: Some(QueryTarget::All),
                ..Default::default()
            },
            built(|query| query.request_target(QueryTarget::All)),
        ),
        (
            "a consolidation",
            QueryMetadata {
                consolidation: Some(ConsolidationMode::Latest),
                ..Default::default()
            },
            built(|query| query.consolidation(ConsolidationMode::Latest)),
        ),
        (
            "a timeout",
            QueryMetadata {
                timeout_ms: 5_000,
                ..Default::default()
            },
            built(|query| query.request_timeout_ms(5_000)),
        ),
    ];
    #[cfg(feature = "query-attachment")]
    asked.extend([
        (
            "an attachment",
            QueryMetadata {
                attachment: Some(b"q-att".to_vec()),
                ..Default::default()
            },
            built(|query| query.query_attachment(b"q-att")),
        ),
        (
            "an attachment of no bytes",
            QueryMetadata {
                attachment: Some(Vec::new()),
                ..Default::default()
            },
            bare.clone(),
        ),
    ]);
    #[cfg(feature = "query-source-info")]
    asked.push((
        "a source",
        QueryMetadata {
            source_info: Some(crate::sample::SourceInfo::new(&[0xAA, 0xBB], 7, 42)),
            ..Default::default()
        },
        built(|query| {
            query.query_source_info(crate::sample::SourceInfo::new(&[0xAA, 0xBB], 7, 42))
        }),
    ));
    for (what, meta, request) in asked.drain(..) {
        if what != "nothing" && !what.ends_with("no bytes") {
            assert_ne!(request, bare, "CONTROL: {what} is written");
        }
        let (actions, link) = established(params());
        actions
            .send_request_query_with_meta(42, 0, Some("home/temp"), &meta)
            .expect("sent");
        assert!(holds(&link.frames()[0].0, &request), "{what}");
        if request == bare {
            let (plain, plain_link) = established(params());
            plain
                .send_request_query(42, 0, Some("home/temp"))
                .expect("sent");
            assert_eq!(link.frames()[0].0, plain_link.frames()[0].0, "{what}");
        }
    }
}

/// Each message of the handshake leaves on the Control lane, which nothing outranks: a link's
/// writer drains its lanes by priority, and the session's first Declare leaves on that lane, so an
/// OpenAck on another is overtaken by it and upstream's opener ends the transport on the Frame it
/// reads (`io/zenoh-transport/src/unicast/establishment/open.rs` @
/// `Received an invalid message in response to an OpenSyn on`). Turned red by a message of the
/// handshake sent at the default priority.
#[cfg(all(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "session-unicast-open",
    feature = "session-unicast-accept"
))]
#[test]
fn every_message_of_the_handshake_leaves_on_the_control_lane() {
    use crate::session_fsm_unicast::SessionFsmUnicastActions;
    use wz_codecs::wire_const::{T_MID_INIT, T_MID_OPEN};

    let mut params = params();
    // An InitAck of a build that holds no `fixed` waits for bytes the test's source never draws.
    if params
        .policy
        .select_handshake_cookie(crate::policy::HandshakeCookie::Fixed)
        .is_err()
    {
        return;
    }
    let (actions, link) = handshaking(params);
    let mut binding = super::super::SessionActionsBinding::<PlainRuntime, StillClock>::new(
        actions,
        super::NoEntropy,
    );
    binding.send_init_syn();
    binding.send_open_syn();
    binding.send_init_ack_with_cookie();
    binding.send_open_ack();
    let sent: Vec<_> = link
        .frames()
        .iter()
        .map(|(bytes, _, priority)| (bytes[0] & 0x1f, *priority))
        .collect();
    let on_control = [T_MID_INIT, T_MID_OPEN, T_MID_INIT, T_MID_OPEN];
    assert_eq!(sent, on_control.map(|id| (id, Priority::Control)));
}

/// A put is handed to the link at its own priority where the handshake settled QoS and at the
/// default one, the one lane of such a session, where it did not. Turned red by a send that hands
/// over the priority its caller named whatever was settled, or the default always.
#[cfg(all(feature = "transport-qos", feature = "codec-push"))]
#[test]
fn a_put_is_handed_over_at_its_priority_where_the_session_runs_qos() {
    for qos in [true, false] {
        let (actions, link) = established(params());
        if qos {
            assert!(actions.set_qos_offer(true));
        }
        let urgencies = [Priority::RealTime, Priority::Background];
        for priority in urgencies {
            actions
                .send_push_literal_qos("home/temp", b"21", true, priority)
                .expect("a put");
        }
        let lanes: Vec<_> = link.frames().iter().map(|frame| frame.2).collect();
        let named = if qos {
            urgencies
        } else {
            [Priority::DEFAULT; 2]
        };
        assert_eq!(lanes, named);
    }
}

/// What a declaration does to the order of a session's sends.
#[cfg(all(feature = "declare-keyexpr", feature = "codec-push"))]
mod declared_order {
    use super::*;

    /// A session of priorities whose link's writer pulls what it stages, as a stream's does:
    /// nothing leaves until a barrier drains a conduit or the writer falls idle
    /// (`flush_staged`).
    #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
    fn pulled() -> Recorded {
        let (actions, link) = established(params());
        assert!(actions.set_qos_offer(true));
        actions.set_auto_batching(true);
        (actions, link)
    }

    /// A declaration is a barrier of the link as of the session: the put before it is handed over,
    /// then the fence is raised, then the declaration leaves; a put raises none. A session that
    /// negotiated no QoS writes one lane, which keeps its own order. Turned red by a fence raised
    /// ahead of the put, or behind the declaration.
    #[test]
    fn a_declaration_raises_the_fence_behind_the_put_before_it() {
        let (actions, link) = established(params());
        #[cfg(feature = "transport-qos")]
        assert!(actions.set_qos_offer(true));
        actions
            .send_push_literal("home/temp", b"21", true)
            .expect("a put");
        assert_eq!(link.count(), 1);
        assert_eq!(*link.fences.lock().expect("no fence panicked"), [0; 0]);
        actions
            .send_declare_keyexpr(7, "home/temp")
            .expect("declared");
        assert_eq!(*link.fences.lock().expect("no fence panicked"), [1]);
        assert_eq!(link.count(), 2);
    }

    /// Declarations made in a row share the Control conduit's open frame, which leaves ahead of
    /// the put staged after them, whose peer then knows every key the put may name. Turned red by
    /// a frame a declaration, or by a put that leaves first.
    #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
    #[test]
    fn declarations_in_a_row_leave_in_one_frame_ahead_of_the_put_behind_them() {
        let (actions, link) = pulled();
        actions.send_declare_keyexpr(7, "home/a").expect("declared");
        actions.send_declare_keyexpr(8, "home/b").expect("declared");
        assert_eq!(link.count(), 0, "both wait in their conduit's frame");
        actions
            .send_push_literal("home/a", b"21", true)
            .expect("a put");
        let frames = link.frames();
        assert_eq!(frames.len(), 1, "the put waits in its own");
        assert_eq!(frames[0].2, Priority::Control);
        assert!(holds(&frames[0].0, b"home/a") && holds(&frames[0].0, b"home/b"));
        actions.flush_staged();
        let frames = link.frames();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[1].2, Priority::DEFAULT);
    }

    /// A put between two declarations leaves between them, each in a frame of its own, the fence
    /// raised with the put handed over. Turned red by the second declaration joining the first's
    /// frame, or leaving ahead of the put.
    #[cfg(all(feature = "transport-batching", feature = "transport-qos"))]
    #[test]
    fn a_put_between_two_declarations_leaves_between_them() {
        let (actions, link) = pulled();
        actions.send_declare_keyexpr(7, "home/a").expect("declared");
        actions
            .send_push_literal("home/x", b"21", true)
            .expect("a put");
        actions.send_declare_keyexpr(8, "home/b").expect("declared");
        assert_eq!(link.count(), 2, "the put left as the declaration was made");
        assert_eq!(
            link.fences.lock().expect("no fence panicked").last(),
            Some(&2)
        );
        actions.flush_staged();
        let frames = link.frames();
        assert_eq!(
            frames.iter().map(|frame| frame.2).collect::<Vec<_>>(),
            [Priority::Control, Priority::DEFAULT, Priority::Control]
        );
        assert!(holds(&frames[0].0, b"home/a") && !holds(&frames[0].0, b"home/b"));
        assert!(holds(&frames[1].0, b"home/x"));
        assert!(holds(&frames[2].0, b"home/b"));
    }

    /// A session of one conduit keeps the order its messages were staged in, so a declaration
    /// drains nothing and what is around it leaves in the one frame. Turned red by a drain made
    /// whatever the conduits.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn on_one_conduit_a_declaration_and_the_puts_around_it_share_a_frame() {
        let (actions, link) = established(params());
        actions.set_auto_batching(true);
        actions.send_declare_keyexpr(7, "home/a").expect("declared");
        actions
            .send_push_literal("home/x", b"21", true)
            .expect("a put");
        actions.send_declare_keyexpr(8, "home/b").expect("declared");
        assert_eq!(link.count(), 0);
        actions.flush_staged();
        let frames = link.frames();
        assert_eq!(frames.len(), 1);
        let at = |key: &[u8]| {
            frames[0]
                .0
                .windows(key.len())
                .position(|window| window == key)
                .expect("the frame holds the key")
        };
        assert!(at(b"home/a") < at(b"home/x") && at(b"home/x") < at(b"home/b"));
    }
}

/// The keys a link holds by the declarations made on it.
#[cfg(feature = "declare-keyexpr")]
mod declared_keys {
    use super::*;
    use crate::send_declare_error::SendDeclareError;
    use crate::wire_id::ExprId;

    /// An id names the key it was last declared for until it is retracted, the widest id of the
    /// wire as any other, and a key read out of the table stays the reader's. A retraction of an
    /// id never declared changes no key. Turned red by a table that keeps the first key of an id,
    /// or one a retraction leaves.
    #[test]
    fn an_id_names_the_key_it_was_last_declared_for_until_it_is_retracted() {
        let (actions, _link) = established(params());
        let key = |id: ExprId| actions.resolve_outbound_mapping(id);
        assert_eq!(key(7), None);
        for (id, declared) in [
            (7, "home/v1"),
            (8, "home/humidity"),
            (7, "home/v2"),
            (ExprId::MAX, "home/widest"),
        ] {
            actions
                .send_declare_keyexpr(id, declared)
                .expect("declared");
            assert_eq!(key(id).as_deref(), Some(declared));
        }
        assert_eq!(
            key(8).as_deref(),
            Some("home/humidity"),
            "beside the others"
        );
        let _ = actions.send_undeclare_kexpr(42);
        assert_eq!(key(42), None);
        #[cfg(feature = "declare-undeclare")]
        {
            let kept = key(7);
            let _ = actions.send_undeclare_kexpr(7);
            assert_eq!(key(7), None);
            assert_eq!(kept.as_deref(), Some("home/v2"));
            assert_eq!(key(8).as_deref(), Some("home/humidity"));
        }
    }

    /// The widest id of the wire is retracted on it as any other. Turned red by a retraction that
    /// refuses an id the wire holds.
    #[cfg(feature = "declare-undeclare")]
    #[test]
    fn the_widest_id_is_retracted_on_the_wire() {
        let (actions, link) = established(params());
        actions
            .send_declare_keyexpr(ExprId::MAX, "home/temp")
            .expect("declared");
        let _ = actions.send_undeclare_kexpr(ExprId::MAX);
        assert_eq!(link.count(), 2);
    }

    /// The id 0 names no declaration, so a key declared at it is refused before anything is sent
    /// or kept. Turned red by a refusal that comes after either.
    #[test]
    fn a_key_declared_at_the_reserved_id_is_refused_with_nothing_sent_or_kept() {
        let (actions, link) = established(params());
        assert_eq!(
            actions.send_declare_keyexpr(0, "home/temp"),
            Err(SendDeclareError::ReservedMappingIdZero)
        );
        assert_eq!(link.count(), 0);
        assert_eq!(actions.resolve_outbound_mapping(0), None);
    }

    /// A key given as an id and the rest of it is read by the declaration the id names, joined with
    /// nothing between; no id and no text is no key, and an id never declared is refused by its
    /// number. Turned red by a join that adds a separator, or a refusal of another name.
    #[test]
    fn a_key_given_by_an_id_is_read_by_the_declaration_the_id_names() {
        let (actions, _link) = established(params());
        actions.send_declare_keyexpr(7, "home").expect("declared");
        for (id, rest, key) in [
            (0, None, Err(SendDeclareError::MissingKeyexpr)),
            (0, Some("a/b"), Ok("a/b")),
            (7, None, Ok("home")),
            (7, Some("/sensor"), Ok("home/sensor")),
            (99, None, Err(SendDeclareError::UnknownMappingId(99))),
            (
                99,
                Some("/tail"),
                Err(SendDeclareError::UnknownMappingId(99)),
            ),
        ] {
            assert_eq!(
                actions.reconstruct_outbound_keyexpr(id, rest).as_deref(),
                key.as_ref().copied(),
                "{id} and {rest:?}"
            );
        }
    }

    /// A key is named on the wire by the declaration it is asked to go by while that declaration
    /// begins it: the id and what follows, or the id alone for the whole of the declared key. A
    /// key it does not begin, an id never declared and the id 0 name it whole, and an empty key is
    /// no key. Turned red by a whole key sent with an empty rest, or a key named by a declaration
    /// that does not begin it.
    #[test]
    fn a_key_goes_by_the_declaration_that_begins_it_and_whole_otherwise() {
        let (actions, _link) = established(params());
        actions.send_declare_keyexpr(7, "home").expect("declared");
        for (key, asked, id, rest) in [
            ("home/temp", 7, 7, Some("/temp")),
            ("home", 7, 7, None),
            ("away/temp", 7, 0, Some("away/temp")),
            ("home/temp", 99, 0, Some("home/temp")),
            ("home/temp", 0, 0, Some("home/temp")),
        ] {
            let named = actions.named_by(key, asked).expect("a key");
            assert_eq!(
                (named.text(), named.wire().id(), named.wire().suffix()),
                (key, id, rest),
                "{key} by {asked}"
            );
        }
        assert_eq!(actions.named_by("", 7), None);
    }

    /// A subscriber declared on such a key is sent, and one whose key is refused sends nothing.
    /// Turned red by a refusal that comes after the declaration left.
    #[cfg(feature = "declare-subscriber")]
    #[test]
    fn a_subscriber_whose_key_is_refused_is_not_declared() {
        let (actions, link) = established(params());
        let declare = |id, rest| {
            actions.with_outbound_key(id, rest, |key| actions.send_declare_subscriber(1, key))
        };
        assert_eq!(declare(0, None), Err(SendDeclareError::MissingKeyexpr));
        assert_eq!(
            declare(99, Some("/tail")),
            Err(SendDeclareError::UnknownMappingId(99))
        );
        assert_eq!(link.count(), 0);
        actions.send_declare_keyexpr(7, "home").expect("declared");
        for (id, rest) in [(7, None), (7, Some("/sensor")), (0, Some("home/temp"))] {
            assert_eq!(declare(id, rest), Ok(()), "{id} and {rest:?}");
        }
        assert_eq!(link.count(), 4, "the key and a declaration of each");
    }
}

/// A put longer than the batch leaves in fragments of the batch's length at most, numbered in a
/// row on the put's channel, the first marked first and every one but the last more, and what a
/// receiver puts together of them is the body the put has in one frame. Turned red by a fragment
/// past the batch, a marker off its fragment, or a byte lost at a cut.
#[cfg(all(feature = "transport-fragmentation", feature = "codec-push"))]
#[test]
fn a_put_past_the_batch_leaves_in_fragments_that_make_its_frame_again() {
    use crate::inbound::{parse_inbound, InboundFrame};
    use crate::reassembly_dispatch::{Fragment, ReassemblyConfig, ReassemblyDispatcher};
    const MTU: u16 = 64;
    let value: Vec<u8> = (0..200u8).map(|at| at.wrapping_mul(3)).collect();
    let sent_in = |batch_size: u16| {
        let mut params = params();
        params.batch_size = batch_size;
        let (actions, link) = established(params);
        actions
            .send_push_literal("home/bulk", &value, true)
            .expect("sent");
        link.frames()
    };
    let whole = sent_in(1024);
    assert_eq!(whole.len(), 1, "CONTROL: a batch that holds the put");
    let fragments = sent_in(MTU);
    assert!(fragments.len() > 1);
    let mut held: ReassemblyDispatcher<4, 4096> =
        ReassemblyDispatcher::new(ReassemblyConfig::new(2, 5_000).with_fragmentation_markers(true));
    let mut made = None;
    let mut first_sn = None;
    for (at, (frame, _, _)) in fragments.iter().enumerate() {
        assert!(frame.len() <= usize::from(MTU), "fragment {at}");
        let InboundFrame::Fragment {
            reliable,
            sn,
            more,
            payload,
            markers,
            ..
        } = parse_inbound(frame).expect("a fragment reads")
        else {
            panic!("frame {at} is no fragment");
        };
        let first = *first_sn.get_or_insert(sn);
        assert_eq!(
            (reliable, sn - first, more, markers.first, markers.dropped),
            (true, at as u64, at + 1 != fragments.len(), at == 0, false),
            "fragment {at}"
        );
        held.ingest(
            Fragment {
                peer_key: &[0x09; 16],
                reliable,
                sn,
                more: u8::from(more),
                payload: &payload,
                priority: Priority::DEFAULT,
                markers,
            },
            crate::sn::mask_from_res(0x02),
            0,
            |message| made = Some(message.to_vec()),
        );
    }
    // The body behind the frame's header and its number, 0 and so one byte.
    assert_eq!(whole[0].0[1], 0);
    assert_eq!(made.as_deref(), Some(&whole[0].0[2..]));
}

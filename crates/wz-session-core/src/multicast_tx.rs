// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311lx — the shared multicast TX emit SSOT.
//!
//! The §3.1 TxData decision — "given a queued outbound [`MulticastTxItem`],
//! which channel SN does it mint and which `T_MID_FRAME` (or `T_MID_FRAGMENT`
//! chain) does it become?" — lives here ONCE, consumed by BOTH the AP drive
//! loop (`wz_runtime_tokio::multicast_glue::drive_multicast_session`) and the
//! MCU drive loop (`wz_session_lwip::multicast_drive::run_multicast_session`).
//! It is the TX twin of [`crate::multicast_rx::dispatch_multicast_inbound`]:
//! the engine-free contract those loops state — every decision PRIMITIVE is the
//! shared `wz_session_core` SSOT — applied to the egress half, so the
//! item-variant -> `encode_frame_with_*` mapping is not copied per loop. The
//! loops own only the IO around it: how the next item is OBTAINED (the AP's
//! `tokio::sync::mpsc` receiver vs the MCU's per-iteration pull) and how each
//! returned datagram is physically SENT (the AP's async `LinkDriver::send` vs
//! the MCU's `send_to_group`).
//!
//! The per-variant `mint -> encode_frame_with_* -> multicast_frame_or_fragments`
//! orchestration is behaviour-identical to the inline arm the AP loop carried
//! before R311lx; only its home moved.
//!
//! A group whose sends are paced by a queue sends through its transmit state
//! (`transport_tx::GroupTx`), which frames with the walk a unicast session
//! writes with; what this module keeps for it is how an item is framed
//! (`MulticastTxMeta`), written (`multicast_tx_item_body`) and handed on as a message lent for the
//! call (`multicast_tx_item_encoded`).

// Only the boxed variants (Push / Response / DeclareReply) name Box; a build
// with only the unboxed ResponseFinal (or no data codec) must not import it.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
use alloc::boxed::Box;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

// R311y227 — the per-priority multicast conduit send-side band type, named by what a group
// frames and counts: a build that frames no message names no band.
#[cfg(any(
    all(
        feature = "alloc",
        any(
            feature = "codec-push",
            feature = "codec-response",
            feature = "codec-response-final",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        )
    ),
    all(feature = "codec-push", feature = "transport-tx-lend")
))]
use crate::qos::Priority;

/// One queued outbound data emission for a multicast drive loop's TX half
/// (A1c). The application enqueues items (the AP via a
/// `tokio::sync::mpsc::UnboundedSender`, the MCU via its per-iteration pull
/// seam); the loop hands each to [`multicast_tx_emit`], which mints the channel
/// SN, wraps the network message in a `T_MID_FRAME` — re-framed as a
/// `T_MID_FRAGMENT` chain when it exceeds the group batch budget (R311ko,
/// [`multicast_frame_or_fragments`](crate::frame_encode::multicast_frame_or_fragments))
/// — for the loop to multicast to the group: the multicast mirror of the
/// unicast writer-channel seam (zenoh-pico `_z_send_n_msg` over the multicast
/// transport). The enum is unconditional (signature stability); the variants
/// are gated by the codec that encodes them, so a build without any data codec
/// carries an uninhabited type and a dead arm-free match.
///
/// R311mb — the large owned-message variants (`Push` / `Response` /
/// `DeclareReply`) box their payload, mirroring [`NetworkMessage`'s][nm] own
/// `Box<PushOwned>` / `Box<ResponseOwned>` / `Box<DeclareOwned>` (the small
/// `ResponseFinal`, a bare rid, stays inline). This bounds the enum to a pointer
/// rather than its 700+ byte largest variant, so a `VecDeque<MulticastTxItem>`
/// reply queue (the MCU `MulticastReplyQueue`) holds pointer-sized slots — the
/// owned payloads already heap-allocate, so the extra `Box` is marginal — and it
/// keeps clippy's `large_enum_variant` quiet across every codec subset.
///
/// [nm]: crate::network_message::NetworkMessage
#[derive(Debug)]
pub enum MulticastTxItem {
    /// A pub/sub Push (`z_put` / `z_del` over multicast). Framed via the
    /// [`encode_frame_with_push`](crate::frame_encode::encode_frame_with_push)
    /// SSOT with a freshly minted channel SN.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    Push {
        /// The built Push network message
        /// ([`build_push_literal`](crate::push_build::build_push_literal) and
        /// friends). Boxed (R311mb) to bound the enum size.
        push: Box<crate::wire::PushOwned>,
        /// Channel selection: reliable mints on the reliable ring,
        /// best-effort on the other (multicast UDP delivery is
        /// best-effort either way; the flag governs the SN channel +
        /// the frame's R flag).
        reliable: bool,
        /// R311y227 — the app / routing QoS band. Under `transport-qos` on a
        /// group that negotiated `is_qos` it selects the per-priority TX conduit
        /// and rides the frame `ext_qos`; otherwise the emit clamps it to
        /// [`Priority::DEFAULT`] (no non-DEFAULT frame reaches a non-qos / pico
        /// receiver). A local produce with no chosen priority passes
        /// `Priority::DEFAULT` (the [`multicast_put_literal`] default).
        priority: Priority,
    },
    /// A query over multicast (`z_get` / `z_querier_get` on a group): the `Request(Query)` a
    /// multicast session sends to every peer of the group, which each answers with its replies and
    /// one `ResponseFinal` (zenoh-pico's `_z_query` sends it through `_z_send_n_msg`, whose
    /// multicast branch writes it to the group, `vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_z_transport_tx_send_n_msg(&zn->_tp._transport._multicast._common, z_msg, reliability, cong_ctrl, NULL);`).
    /// Reliable, as the unicast query is: a dropped query leaves the querier waiting for finals no
    /// peer owes.
    ///
    /// Gated on `codec-push` beside `codec-request` because a multicast session sends only
    /// through the producer `codec-push` provides; a build with the query codec and no push codec
    /// has no group to send it on.
    #[cfg(all(feature = "alloc", feature = "codec-push", feature = "codec-request"))]
    Request {
        /// The built `Request(Query)`, boxed to bound the enum size.
        request: Box<crate::wire::RequestOwned>,
    },
    /// R311lq — a queryable `Response(Reply|Err)` over multicast: the
    /// reply a queryable's handler produced for a Query that arrived on
    /// the group. Staged by the observer during `dispatch_event` and
    /// drained through the AP loop's `MulticastReplySink` onto its outbound
    /// channel; the loop frames it via the
    /// [`encode_frame_with_response`](crate::frame_encode::encode_frame_with_response)
    /// SSOT and multicasts it (reliable — zenoh-pico replies on the multicast
    /// transport through the same `_z_send_n_msg` path with
    /// `Z_RELIABILITY_RELIABLE`). The querier on the group matches it to
    /// its pending Query by request id.
    #[cfg(all(feature = "alloc", feature = "codec-response"))]
    Response {
        /// The built `Response` network message (drained from the
        /// observer's `pending_replies` via `QueryReply::into_response`).
        /// Boxed (R311mb) to bound the enum size.
        response: Box<crate::wire::ResponseOwned>,
    },
    /// R311lq — the `ResponseFinal` terminating a multicast reply chain
    /// for `request_id`. Unconditionally reliable: dropping it would leave
    /// the querier's `z_get` waiting for a terminal that never re-emits.
    /// Built from the rid via
    /// [`build_response_final`](crate::response_final_build::build_response_final)
    /// and framed via
    /// [`encode_frame_with_response_final`](crate::frame_encode::encode_frame_with_response_final).
    #[cfg(all(feature = "alloc", feature = "codec-response-final"))]
    ResponseFinal {
        /// The request id whose reply chain this frame terminates (drained
        /// from the observer's `pending_final_rids`).
        request_id: crate::wire_id::RequestId,
        /// R2595 — the QUERY's QoS, which the terminator carries as its
        /// replies do, and which also picks the conduit this frame rides.
        qos: crate::sample::QosLevel,
    },
    /// R311lr — a declarer-side liveliness interest-response
    /// `Declare(DeclToken|DeclFinal)` over multicast: the reply a held
    /// liveliness token produced for an `Interest` (CURRENT) that arrived on
    /// the group. Staged by the observer during `dispatch_event` and drained
    /// through the AP loop's `MulticastReplySink`
    /// [`DeclareReplySink`](crate::response_sink::DeclareReplySink) impl onto
    /// its outbound channel; the loop frames it via the
    /// [`encode_frame_with_declare`](crate::frame_encode::encode_frame_with_declare)
    /// SSOT and multicasts it (reliable — zenoh-pico's `_z_send_declare` rides
    /// `_z_send_n_msg` with `Z_RELIABILITY_RELIABLE`, src/net/primitives.c:52,
    /// which dispatches to the multicast transport when the session is
    /// multicast). The querier on the group matches it to its pending
    /// liveliness Interest by `interest_id`. Carries the owned `DeclareOwned`
    /// because the borrowed-arg sink seam resolves the keyexpr at drain (mirror
    /// of the unicast `SessionLinkActions: DeclareReplySink`, which routes the
    /// same owned form through its inherent `send_declare`).
    #[cfg(all(
        feature = "alloc",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    DeclareReply {
        /// The built `Declare` reply (a `DeclToken` for a held token, or the
        /// terminating `DeclFinal`), already owned via `Declare::try_into_owned`.
        /// Boxed (R311mb) to bound the enum size.
        declare: Box<crate::transport_profile::owned::DeclareOwned>,
    },
    /// Open-debt item 913 — a declaration the session ANNOUNCES on the group, answering no
    /// interest: zenoh announces a session's subscriber on each group it holds
    /// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
    /// `if we have a multicast group, we use it to propagate subscribers to upstream gateways.`).
    /// Framed, sent and counted as a
    /// `MulticastTxItem::DeclareReply` is (`MulticastTxFraming::of_item`); the two
    /// differ in what produced them, an interest or the session.
    // A group session sends through its producer only under `codec-push`, so the variant is
    // built where both are.
    #[cfg(all(feature = "alloc", feature = "codec-declare", feature = "codec-push"))]
    Declare {
        /// The built `Declare`, boxed to bound the enum size.
        declare: Box<crate::transport_profile::owned::DeclareOwned>,
    },
    /// Open-debt item 913 — an `Interest` the session asks the group: zenoh-pico at
    /// `Z_FEATURE_MULTICAST_DECLARATIONS=1` asks its group for the members' keyexprs when it
    /// opens and for their subscribers or queryables when an entity's write filter is made, over
    /// the multicast transport it holds (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `|| (zn->_tp._type == _Z_TRANSPORT_MULTICAST_TYPE)`). Framed as a `Declare` is
    /// (`MulticastTxFraming::of_item`): reliable and DEFAULT-band, as pico sends it with
    /// `Z_RELIABILITY_RELIABLE` and no QoS of its own.
    #[cfg(all(feature = "alloc", feature = "codec-push"))]
    Interest {
        /// The built `Interest`, boxed to bound the enum size.
        interest: Box<crate::transport_profile::owned::InterestOwned>,
    },
}

/// The wire datagrams one [`MulticastTxItem`] becomes, plus the channel
/// reliability the loop sends them on. `datagrams` is a single `T_MID_FRAME`
/// for a sub-budget emission, or the `T_MID_FRAGMENT` chain an oversize one
/// re-frames into (R311ko); they are sent in order. `reliable` selects the link
/// send mode — the MCU `send_to_group` ignores it (multicast UDP is best-effort
/// either way), while the AP `LinkDriver::send` maps it to
/// `Reliability::{Reliable, BestEffort}`.
#[cfg(feature = "alloc")]
#[derive(Debug)]
pub struct MulticastTxFrames {
    /// The wire datagrams to multicast, in send order (one frame, or a
    /// ring-consecutive fragment chain).
    pub datagrams: Vec<Vec<u8>>,
    /// The channel the frame rode (the reliable SN ring + the R flag).
    pub reliable: bool,
}

/// R311y227 — the multicast send-side band clamp: the app / routing priority
/// when the group negotiated `is_qos` under `transport-qos`, else
/// [`Priority::DEFAULT`]. A build WITHOUT `transport-qos` has no per-priority
/// conduit, so the band is always elided to DEFAULT — no non-DEFAULT frame can
/// ride (the pico-faithful 2-channel default), and a non-qos / pico receiver
/// never decodes an "Unknown priority" frame.
#[cfg(any(
    all(
        feature = "alloc",
        any(
            feature = "codec-push",
            feature = "codec-response",
            feature = "codec-response-final",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        )
    ),
    all(feature = "codec-push", feature = "transport-tx-lend")
))]
fn effective_mcast_priority(priority: Priority, is_qos: bool) -> Priority {
    #[cfg(feature = "transport-qos")]
    {
        if is_qos {
            priority
        } else {
            Priority::DEFAULT
        }
    }
    #[cfg(not(feature = "transport-qos"))]
    {
        let _ = (priority, is_qos);
        Priority::DEFAULT
    }
}

/// R311y227 — the Frame `ext_qos` for a clamped conduit priority: `Some` only for
/// a non-DEFAULT priority (zenoh OMITS the QoS ext on a DEFAULT / Data frame; the
/// receiver decodes its ABSENCE as DEFAULT). `None` ⇒ byte-identical to the
/// pre-qos wire — the anchor the layer3 byte-equiv tests pin.
#[cfg(any(
    all(
        feature = "alloc",
        any(
            feature = "codec-push",
            feature = "codec-response",
            feature = "codec-response-final",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        )
    ),
    all(feature = "codec-push", feature = "transport-tx-lend")
))]
fn frame_ext_qos(priority: Priority) -> Option<Priority> {
    (priority != Priority::DEFAULT).then_some(priority)
}

/// Mint the channel SN for `item`, encode its network message into a
/// `T_MID_FRAME`, and re-frame it into a `T_MID_FRAGMENT` chain when the frame exceeds
/// the group's frame budget ([`frame_budget`](crate::multicast_params::MulticastParams::frame_budget)),
/// with no queue in the way; each datagram is a batch when the group compresses. The TX twin
/// of [`dispatch_multicast_inbound`](crate::multicast_rx::dispatch_multicast_inbound);
/// the caller multicasts the returned [`MulticastTxFrames::datagrams`] in order on its own
/// driver, as zenoh-pico's multicast TX writes straight to the socket.
///
/// The frame is written by the item's one writer ([`multicast_tx_item_body`]) and cut by
/// [`multicast_frame_or_fragments`](crate::frame_encode::multicast_frame_or_fragments), so an
/// item of any kind instantiates one frame writer. A message its encoder refuses is not sent,
/// and the number minted for it is skipped.
///
/// Gated on the union of the body codecs that inhabit [`MulticastTxItem`]: with
/// none, the item is uninhabited and can never be enqueued, so the emit SSOT
/// does not exist (the loops consume the uninhabited item with an empty match).
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
pub fn multicast_tx_emit(
    item: MulticastTxItem,
    tx_sn: &mut crate::sn::MulticastTxConduits,
    params: &crate::multicast_params::MulticastParams,
) -> MulticastTxFrames {
    let FrameMeta {
        priority,
        ext_qos,
        reliable,
        ..
    } = MulticastTxFraming::of_item(&item).meta(params);
    let worst_case = multicast_tx_bytes(&item);
    let sn = tx_sn.mint(priority, reliable);
    let frame = multicast_tx_item_body(&item, |body| {
        crate::frame_encode::encode_frame_envelope(
            crate::sn::to_wire(sn),
            crate::frame_encode::frame_flags(reliable),
            worst_case,
            ext_qos,
            crate::tx_buf::wire_body(body),
        )
    });
    let Ok(frame) = frame else {
        return MulticastTxFrames {
            datagrams: Vec::new(),
            reliable,
        };
    };
    let datagrams = crate::frame_encode::multicast_frame_or_fragments(
        frame,
        sn,
        reliable,
        params.frame_budget(),
        tx_sn,
        ext_qos,
    );
    // Each datagram of a compressing group, a frame or a fragment, is a batch on the wire: the
    // `BatchHeader` in front, the payload lz4-compressed when that is smaller, as upstream's
    // batch is written for a link whose config says `is_compression`.
    #[cfg(feature = "transport-compression")]
    let datagrams = if params.compression {
        datagrams
            .into_iter()
            .map(|datagram| crate::compression::compress_batch(&datagram))
            .collect()
    } else {
        datagrams
    };
    MulticastTxFrames {
        datagrams,
        reliable,
    }
}

/// A message a group's producer pushes for the call without owning it: the network message's
/// own QoS, the channel it rides, the most its body encodes to, and the encoder that writes the
/// body where the frame is built. A message a writer writes from borrowed parts (a query's
/// `lent_request::RequestWriter`) is pushed as this and is never an owned message, so it costs
/// no allocation of its own.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
#[derive(Clone, Copy)]
pub struct MulticastTxEncoded<'a> {
    /// How the message is framed: its band, channel, congestion control and express flag.
    pub framing: MulticastTxFraming,
    /// The most the body encodes to.
    pub size: usize,
    /// The encoder of the network message the frame carries.
    pub body: &'a crate::frame_encode::BodyEncoder<'a>,
    /// What the network counters take of the message once it is pushed: its own band and its
    /// class, read off the parts it is written from as the owned message of the same bytes is read
    /// (`multicast_tx_stats_class`).
    pub tally: MulticastTxTally,
}

/// How a message is framed onto a group, an owned item ([`Self::of_item`]) or one lent for the
/// call: the three ways a group's messages take their band.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MulticastTxFraming {
    /// A message whose own `ext_qos` names its band: a query, a reply.
    OwnBand {
        /// The message's `ext_qos`.
        qos: crate::sample::QosLevel,
        /// The channel: the reliable ring, or the best-effort one.
        reliable: bool,
    },
    /// A publication: the band its publisher chose, and its congestion control and express flag
    /// those of its own `ext_qos`.
    Publication {
        /// The publication's `ext_qos`.
        qos: crate::sample::QosLevel,
        /// The channel.
        reliable: bool,
        /// The band its publisher chose.
        priority: Priority,
    },
    /// A declaration or an interest: the Control band, reliable, its congestion control and
    /// express flag its own `ext_qos`'s, as a link sends it. The group's conduits map the band
    /// as they map every message's: a group without QoS has one conduit, DEFAULT, and its frame no
    /// `ext_qos`, as zenoh's one pipeline maps a message by the stages its transport was built
    /// with (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `// If the queue is not QoS, it means that we only have one priority with index 0.`).
    Control {
        /// The message's `ext_qos`.
        qos: crate::sample::QosLevel,
    },
}

#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
impl MulticastTxFraming {
    /// How `item` is framed: the one reading of an owned item's QoS on the transmit side, which
    /// its emit ([`multicast_tx_emit`]) and its push through a group's transmit state
    /// ([`MulticastTxMeta::of_item`]) frame by, as a message written from its parts is framed by
    /// the framing its writer names.
    pub fn of_item(item: &MulticastTxItem) -> Self {
        match item {
            // The congestion control comes off the Push's own ext_qos, as upstream's
            // `congestion_control()` reads it
            // (`commons/zenoh-protocol/src/network/mod.rs` @ `NetworkBodyRef::Push(msg) => msg.ext_qos.get_congestion_control(),`).
            #[cfg(feature = "codec-push")]
            MulticastTxItem::Push {
                push,
                reliable,
                priority,
            } => Self::Publication {
                qos: crate::declare_ext_qos::read_push_qos(push),
                reliable: *reliable,
                priority: *priority,
            },
            // A query's band comes off its own `ext_qos`, clamped as a Response's is; it rides the
            // reliable ring, as the unicast query does.
            #[cfg(all(feature = "codec-push", feature = "codec-request"))]
            MulticastTxItem::Request { request } => Self::OwnBand {
                qos: crate::declare_ext_qos::read_request_qos(request),
                reliable: true,
            },
            // A reply's band comes off its own `ext_qos`, where upstream's transport reads it:
            // `commons/zenoh-protocol/src/network/mod.rs` @ `NetworkBodyRef::Response(msg) => msg.ext_qos.get_priority(),`
            #[cfg(feature = "codec-response")]
            MulticastTxItem::Response { response } => Self::OwnBand {
                qos: crate::declare_ext_qos::read_response_qos(response),
                reliable: true,
            },
            // The terminator rides its query's band, as the replies do.
            #[cfg(feature = "codec-response-final")]
            MulticastTxItem::ResponseFinal { qos, .. } => Self::OwnBand {
                qos: *qos,
                reliable: true,
            },
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            MulticastTxItem::DeclareReply { declare } => Self::of_declare(declare),
            #[cfg(all(feature = "codec-declare", feature = "codec-push"))]
            MulticastTxItem::Declare { declare } => Self::of_declare(declare),
            #[cfg(feature = "codec-push")]
            MulticastTxItem::Interest { interest } => Self::Control {
                qos: crate::declare_ext_qos::read_interest_qos(interest),
            },
        }
    }

    /// How a `Declare` the group carries is framed, an answer to an interest or the session's
    /// own: as a control message, by its own `ext_qos`.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        any(
            feature = "codec-push",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        )
    ))]
    fn of_declare(declare: &crate::transport_profile::owned::DeclareOwned) -> Self {
        Self::Control {
            qos: crate::declare_ext_qos::read_declare_qos(declare),
        }
    }

    fn meta(self, params: &crate::multicast_params::MulticastParams) -> FrameMeta {
        match self {
            Self::OwnBand { qos, reliable } => qos_frame_meta(qos, reliable, params),
            Self::Publication {
                qos,
                reliable,
                priority,
            } => publication_frame_meta(qos, reliable, priority, params),
            Self::Control { qos } => publication_frame_meta(qos, true, Priority::Control, params),
        }
    }
}

/// How a publication is framed: the band its publisher chose, clamped as every message's is, and
/// its congestion control and express flag those of its own `ext_qos`.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
fn publication_frame_meta(
    qos: crate::sample::QosLevel,
    reliable: bool,
    priority: Priority,
    params: &crate::multicast_params::MulticastParams,
) -> FrameMeta {
    // R311y227 — clamp the app / routing band to DEFAULT unless the group negotiated `is_qos`
    // (else a non-qos / pico receiver bails "Unknown priority"). Under `transport-qos` on a qos
    // group the clamped band selects the per-priority TX conduit AND rides the frame `ext_qos`.
    let eff = effective_mcast_priority(priority, params.is_qos);
    FrameMeta {
        priority: eff,
        ext_qos: frame_ext_qos(eff),
        reliable,
        droppable: is_droppable(reliable, qos.congestion()),
        express: qos.is_express(),
    }
}

/// What a push of a message with `qos` on the channel `reliable` onto a group of `params` must
/// know besides its bytes: the band its own `ext_qos` names clamped as every message's is, the
/// frame's `ext_qos`, and whether it may be dropped. The one reading of such a message, owned or
/// lent.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
fn qos_frame_meta(
    qos: crate::sample::QosLevel,
    reliable: bool,
    params: &crate::multicast_params::MulticastParams,
) -> FrameMeta {
    let eff = effective_mcast_priority(qos.priority(), params.is_qos);
    FrameMeta {
        priority: eff,
        ext_qos: frame_ext_qos(eff),
        reliable,
        droppable: is_droppable(reliable, qos.congestion()),
        express: qos.is_express(),
    }
}

/// How a message is framed onto a group, read off it once: the conduit it mints on, the frame's
/// `ext_qos`, its channel, whether it may be dropped and whether it is express. A group that keeps
/// a message's encoded body until a sequence number can be minted for it keeps this beside the
/// bytes, so the frame it is put in later is the one it would have been put in at once.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
#[derive(Clone, Copy)]
pub struct MulticastTxMeta(FrameMeta);

#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
impl MulticastTxMeta {
    /// How the lent `message` is framed onto a group of `params`.
    #[cfg(feature = "codec-push")]
    pub fn of_encoded(
        message: &MulticastTxEncoded<'_>,
        params: &crate::multicast_params::MulticastParams,
    ) -> Self {
        Self(message.framing.meta(params))
    }

    /// How `item` is framed onto a group of `params`.
    pub fn of_item(
        item: &MulticastTxItem,
        params: &crate::multicast_params::MulticastParams,
    ) -> Self {
        Self(MulticastTxFraming::of_item(item).meta(params))
    }

    /// The conduit the message mints on: the lane its datagrams take.
    pub fn conduit(self) -> Priority {
        self.0.priority
    }

    /// The message a group's transmit state sends for one framed so, whose body encodes to at
    /// most `size` bytes (`GroupTx::send`): its conduit and channel as
    /// this framing reads them, and a QoS whose congestion control and express flag give the
    /// framing's droppable and express (`Outbound::droppable`), so a group that sends through the
    /// walk frames a message as its stage did.
    pub fn outbound(self, size: usize) -> crate::transport_tx::Outbound {
        let congestion = if self.0.droppable {
            crate::qos::CongestionControl::Drop
        } else {
            crate::qos::CongestionControl::Block
        };
        crate::transport_tx::Outbound {
            conduit: crate::transport_tx::Conduit::new(self.0.priority, self.0.reliable),
            qos: crate::sample::QosLevel::from_parts(self.0.priority, congestion, self.0.express),
            size: crate::transport_tx::size_hint(|| size),
        }
    }
}

/// A reply built as its owned record, lent for the call: a queryable's `Response` a handler built,
/// or a `Declare` that answers a member's interest
/// ([`MulticastReply::Response`](crate::multicast_reply_sink::MulticastReply::Response)). A
/// backing that keeps its replies owned copies it ([`Self::to_item`]); one that keeps them encoded
/// writes it from where it lies ([`Self::encoded`]).
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-response",
        feature = "liveliness-token",
        feature = "declare-subscriber"
    )
))]
#[derive(Clone, Copy)]
pub enum MulticastTxReply<'a> {
    /// A queryable's `Response` to a member's query.
    #[cfg(feature = "codec-response")]
    Response(&'a crate::wire::ResponseOwned),
    /// A `Declare` that answers a member's interest.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    DeclareReply(&'a crate::transport_profile::owned::DeclareOwned),
}

#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-response",
        feature = "liveliness-token",
        feature = "declare-subscriber"
    )
))]
impl MulticastTxReply<'_> {
    /// What the network counters take of the reply once it is pushed, as [`MulticastTxTally::of`]
    /// reads its owned item: its own band and its class.
    pub fn tally(self) -> MulticastTxTally {
        #[cfg(feature = "transport-stats")]
        {
            match self {
                #[cfg(feature = "codec-response")]
                Self::Response(response) => MulticastTxTally::new(
                    crate::declare_ext_qos::read_response_qos(response).priority(),
                    crate::network_message::response_stats_class(response, |_| None),
                ),
                #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
                Self::DeclareReply(declare) => MulticastTxTally::new(
                    crate::declare_ext_qos::read_declare_qos(declare).priority(),
                    crate::stats::NetworkStatsClass::control(crate::stats::MessageLabel::Declare),
                ),
            }
        }
        #[cfg(not(feature = "transport-stats"))]
        {
            let _ = self;
            MulticastTxTally::new(Priority::DEFAULT, crate::stats::NetworkStatsClass::unread())
        }
    }

    /// The reply as the owned item a backing that keeps owned replies queues, copied.
    pub fn to_item(self) -> MulticastTxItem {
        match self {
            #[cfg(feature = "codec-response")]
            Self::Response(response) => MulticastTxItem::Response {
                response: Box::new(response.clone()),
            },
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            Self::DeclareReply(declare) => MulticastTxItem::DeclareReply {
                declare: Box::new(declare.clone()),
            },
        }
    }

    /// The most bytes the reply's network message encodes to, as [`multicast_tx_bytes`] counts
    /// the owned item: in a lend-only build its one writer run into a count, as the item's is.
    pub fn bytes(self) -> usize {
        #[cfg(all(feature = "tx-lend-only", feature = "codec-push"))]
        {
            crate::tx_buf::encoded_len(&ReplyBody(self))
        }
        #[cfg(not(all(feature = "tx-lend-only", feature = "codec-push")))]
        {
            match self {
                #[cfg(feature = "codec-response")]
                Self::Response(response) => {
                    wz_codecs::response::ResponseWire::measure(response).len()
                }
                #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
                Self::DeclareReply(declare) => {
                    wz_codecs::declare::DeclareWire::measure(declare).len()
                }
            }
        }
    }

    /// `f` handed the reply as a message lent for the call: framed as its owned item is
    /// ([`MulticastTxFraming::of_item`]), bounded by [`Self::bytes`], written by `ReplyBody`, this
    /// crate's one writer of a reply, and tallied by [`Self::tally`].
    #[cfg(feature = "codec-push")]
    pub fn encoded<R>(self, f: impl FnOnce(&MulticastTxEncoded<'_>) -> R) -> R {
        let framing = match self {
            // A reply rides the reliable channel on the band its own `ext_qos` names, as its owned
            // item does.
            #[cfg(feature = "codec-response")]
            Self::Response(response) => MulticastTxFraming::OwnBand {
                qos: crate::declare_ext_qos::read_response_qos(response),
                reliable: true,
            },
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            Self::DeclareReply(declare) => MulticastTxFraming::of_declare(declare),
        };
        f(&MulticastTxEncoded {
            framing,
            size: self.bytes(),
            body: &ReplyBody(self),
            tally: self.tally(),
        })
    }
}

/// The writer of a reply's network message, whatever its kind: one body, not generic, compiled
/// here, for the reason [`ItemBody`] is.
#[cfg(all(
    feature = "alloc",
    feature = "codec-push",
    any(
        feature = "codec-response",
        feature = "liveliness-token",
        feature = "declare-subscriber"
    )
))]
struct ReplyBody<'a>(MulticastTxReply<'a>);

#[cfg(all(
    feature = "alloc",
    feature = "codec-push",
    any(
        feature = "codec-response",
        feature = "liveliness-token",
        feature = "declare-subscriber"
    )
))]
impl crate::tx_buf::WireWrite for ReplyBody<'_> {
    fn write_wire(
        &self,
        sink: &mut crate::tx_buf::TxSink<'_>,
    ) -> Result<(), sce_forge_runtime::codec::CodecError> {
        match self.0 {
            #[cfg(feature = "codec-response")]
            MulticastTxReply::Response(response) => response.encode(sink),
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            MulticastTxReply::DeclareReply(declare) => declare.encode(sink),
        }
    }
}

/// `f` handed the encoder of `item`'s network message: what a group that keeps the message's
/// body until its sequence number can be minted encodes it with. The encoder is `ItemBody`, so a
/// crate that instantiates this function for its own `f` hands on this crate's one writer and
/// compiles no encoder of its own.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
pub fn multicast_tx_item_body<R>(
    item: &MulticastTxItem,
    f: impl FnOnce(&crate::frame_encode::BodyEncoder<'_>) -> R,
) -> R {
    f(&ItemBody(item))
}

/// The writer of a group's item's network message, whatever its kind: one body, not generic, so
/// it is compiled once, here. A closure per kind made inside [`multicast_tx_item_body`] would be
/// generic with it and compiled again, with every encoder it reaches, in each crate that
/// instantiates it for its own `f` (the group's stage does, in its own crate).
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
struct ItemBody<'a>(&'a MulticastTxItem);

#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
impl crate::tx_buf::WireWrite for ItemBody<'_> {
    fn write_wire(
        &self,
        sink: &mut crate::tx_buf::TxSink<'_>,
    ) -> Result<(), sce_forge_runtime::codec::CodecError> {
        match self.0 {
            #[cfg(feature = "codec-push")]
            MulticastTxItem::Push { push, .. } => push.encode(sink),
            #[cfg(all(feature = "codec-push", feature = "codec-request"))]
            MulticastTxItem::Request { request } => request.encode(sink),
            #[cfg(feature = "codec-response")]
            MulticastTxItem::Response { response } => response.encode(sink),
            #[cfg(feature = "codec-response-final")]
            MulticastTxItem::ResponseFinal { request_id, qos } => {
                crate::response_final_build::build_response_final(*request_id, *qos).encode(sink)
            }
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            MulticastTxItem::DeclareReply { declare } => declare.encode(sink),
            #[cfg(all(feature = "codec-declare", feature = "codec-push"))]
            MulticastTxItem::Declare { declare } => declare.encode(sink),
            #[cfg(feature = "codec-push")]
            MulticastTxItem::Interest { interest } => interest.encode(sink),
        }
    }
}

/// `f` handed `item` as a message lent for the call: framed as the item reads
/// ([`MulticastTxFraming::of_item`]), bounded by what the item counts for ([`multicast_tx_bytes`]),
/// written by its one writer and tallied by its own band and class. A holder that is handed only
/// lent messages, behind one body for every type of its group's stage, takes an owned item as
/// this, so the item's encoders are compiled where an owned item is pulled, with that caller, and
/// not with the holder's methods.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn multicast_tx_item_encoded<R>(
    item: &MulticastTxItem,
    f: impl FnOnce(&MulticastTxEncoded<'_>) -> R,
) -> R {
    f(&MulticastTxEncoded {
        framing: MulticastTxFraming::of_item(item),
        size: multicast_tx_bytes(item),
        body: &ItemBody(item),
        tally: MulticastTxTally::of(item),
    })
}

/// The bytes `body` encodes to, or `None` when its encoder refuses the message.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
fn encoded_size(body: &crate::frame_encode::BodyEncoder<'_>) -> Option<usize> {
    #[cfg(feature = "transport-tx-lend")]
    let size = crate::tx_buf::encoded_len(body);
    // A build whose encoders write a vector counts by writing one.
    #[cfg(not(feature = "transport-tx-lend"))]
    let size = {
        let mut bytes = Vec::new();
        match body.write_body(&mut crate::tx_buf::TxSink::new(&mut bytes)) {
            Ok(()) => bytes.len(),
            Err(_) => 0,
        }
    };
    (size > 0).then_some(size)
}

/// `f` handed `interest`, an interest written from its parts ([`crate::lent_control`]), as a
/// message lent for the call: framed as the owned `Interest` is. `None` when its encoder refuses
/// it, with `f` not called.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn multicast_tx_interest<R>(
    interest: &wz_codecs::lent::Interest<'_>,
    f: impl FnOnce(&MulticastTxEncoded<'_>) -> R,
) -> Option<R> {
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| interest.encode(sink);
    let size = encoded_size(&body)?;
    Some(f(&MulticastTxEncoded {
        // An interest written from its parts carries no `ext_qos` (`lent_control::interest_exact`).
        framing: MulticastTxFraming::Control {
            qos: crate::sample::QosLevel::DEFAULT,
        },
        size,
        body: &body,
        tally: MulticastTxTally::new(
            Priority::DEFAULT,
            crate::stats::NetworkStatsClass::control(crate::stats::MessageLabel::Interest),
        ),
    }))
}

/// `f` handed the answer to a member's interest in liveliness tokens for one held token, written
/// from its parts by the group's one writer of its declarations ([`GroupDeclare::TokenReply`]) as
/// a message lent for the call: framed as the owned reply is, which carries no `ext_qos`. `None`
/// when its writer refuses it (a keyexpr past the protocol's bound), with `f` not called.
#[cfg(all(
    feature = "alloc",
    feature = "codec-push",
    feature = "liveliness-token"
))]
pub fn multicast_tx_token_reply<R>(
    token_id: u64,
    keyexpr: &str,
    interest_id: u64,
    f: impl FnOnce(&MulticastTxEncoded<'_>) -> R,
) -> Option<R> {
    multicast_tx_declaration(
        GroupDeclare::TokenReply {
            token_id,
            keyexpr,
            interest_id,
        },
        f,
    )
}

/// A declaration that answers a member's interest, as the arguments of the writer that makes it
/// ([`crate::lent_control`]): what a group's dispatch hands its reply backing
/// ([`MulticastReply::Declaration`](crate::multicast_reply_sink::MulticastReply::Declaration)).
/// A backing that keeps its replies encoded where they wait writes it from these
/// ([`multicast_tx_declaration_reply`]); one that queues owned items builds the owned `Declare`
/// ([`Self::owned`]). The two are the same bytes, which the `lent_control` tests hold writer by
/// writer.
#[cfg(all(
    feature = "alloc",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclarationReply<'a> {
    /// The final of an interest's answer.
    Final {
        /// The interest it ends.
        interest_id: u64,
    },
    /// A subscriber of the session whose key meets the interest's.
    #[cfg(feature = "declare-subscriber")]
    Subscriber {
        /// The interest it answers.
        interest_id: u64,
        /// The subscriber's id.
        subscriber_id: u64,
        /// The subscriber's key, literal.
        keyexpr: &'a str,
    },
    /// A queryable of the session whose key meets the interest's.
    #[cfg(feature = "declare-queryable")]
    Queryable {
        /// The interest it answers.
        interest_id: u64,
        /// The queryable's id.
        queryable_id: u64,
        /// The queryable's key, literal.
        keyexpr: &'a str,
        /// Whether the queryable is complete.
        complete: bool,
    },
    /// The retraction of an aggregate subscriber the interest was told of, by its id alone.
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    UndeclareSubscriber {
        /// The id the subscriber was declared by.
        subscriber_id: u64,
    },
    /// A keyexpr the session declared to the group, sent to a member that asked for the keyexprs
    /// held now.
    Keyexpr {
        /// The interest it answers.
        interest_id: u64,
        /// The id the keyexpr was declared as.
        mapping_id: core::num::NonZero<crate::wire_id::ExprId>,
        /// The keyexpr, literal.
        keyexpr: &'a str,
    },
}

#[cfg(all(
    feature = "alloc",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
impl DeclarationReply<'_> {
    /// The owned `Declare` of the reply, as a backing that queues owned items keeps it: `None` for
    /// a keyexpr past the protocol's bound, which the wire cannot carry.
    pub fn owned(self) -> Option<crate::transport_profile::owned::DeclareOwned> {
        use crate::declare_build as build;
        match self {
            Self::Final { interest_id } => Some(build::build_declare_final_reply(interest_id)),
            #[cfg(feature = "declare-subscriber")]
            Self::Subscriber {
                interest_id,
                subscriber_id,
                keyexpr,
            } => build::build_declare_subscriber_reply_with_id(interest_id, subscriber_id, keyexpr)
                .ok(),
            #[cfg(feature = "declare-queryable")]
            Self::Queryable {
                interest_id,
                queryable_id,
                keyexpr,
                complete,
            } => build::build_declare_queryable_reply_with_id(
                interest_id,
                queryable_id,
                keyexpr,
                crate::queryable_info::QueryableInfo::local(complete),
            )
            .ok(),
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            Self::UndeclareSubscriber { subscriber_id } => {
                Some(build::build_undeclare_subscriber(subscriber_id))
            }
            Self::Keyexpr {
                interest_id,
                mapping_id,
                keyexpr,
            } => build::build_declare_kexpr_reply(interest_id, mapping_id.get(), keyexpr).ok(),
        }
    }
}

/// A declaration a group sends, as the arguments of the writer that makes it
/// ([`crate::lent_control`]): an answer to a member's interest, the answer to a member's interest
/// in tokens, an entity of the session told to the group or retracted from it, and a keyexpr the
/// session declares to the group or undeclares. Every one is written by the one writer of the
/// declarations a link and a group send ([`crate::lent_control::LentDeclaration`]), so the encoder
/// of each kind is compiled once into it whoever sends it, and a send is one call of
/// [`multicast_tx_declaration`] with this value.
#[cfg(all(feature = "alloc", feature = "codec-declare"))]
#[derive(Clone, Copy)]
pub enum GroupDeclare<'a> {
    /// An answer to a member's interest.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    Reply(DeclarationReply<'a>),
    /// The answer to a member's interest in liveliness tokens for one held token, as the token
    /// responder's borrowed reply is written (`declare::local_token::build_token_reply`): its
    /// envelope carries no `ext_qos`, so it is framed on the default band.
    #[cfg(feature = "liveliness-token")]
    TokenReply {
        /// The held token's id.
        token_id: u64,
        /// The held token's key, literal.
        keyexpr: &'a str,
        /// The interest it answers.
        interest_id: u64,
    },
    /// An entity of the session told to the group, its key named as the group names keys
    /// ([`crate::declare_build::build_group_announcement`]).
    Announcement {
        /// The kind of entity.
        what: crate::declare_form::GroupDeclaration,
        /// The id the group is told it by.
        id: u64,
        /// Its key, as the group names it.
        key: crate::declare_form::GroupKey<'a>,
    },
    /// The retraction of an entity the group was told of, its key named in its `ext_keyexpr`
    /// ([`crate::declare_build::build_group_retraction`]).
    Retraction {
        /// The kind of entity.
        what: crate::declare_form::GroupDeclaration,
        /// The id the group was told it by.
        id: u64,
        /// The `ext_keyexpr` body of the key it was told it on.
        key: &'a crate::lent_control::NamedKeyexpr,
    },
    /// A keyexpr the session declares to the group.
    Keyexpr {
        /// The id the keyexpr is declared as.
        mapping_id: core::num::NonZero<crate::wire_id::ExprId>,
        /// The keyexpr, literal.
        keyexpr: &'a str,
    },
    /// The undeclaration of a keyexpr the session declared to the group.
    UndeclareKeyexpr {
        /// The id the keyexpr was declared as.
        mapping_id: crate::wire_id::ExprId,
    },
}

#[cfg(all(feature = "alloc", feature = "codec-push", feature = "codec-declare"))]
impl<'a> GroupDeclare<'a> {
    /// The declaration as the arguments of the one writer a link writes its declarations with
    /// too ([`crate::lent_control::LentDeclaration`]), so the encoder of each kind is compiled
    /// once into that writer whoever sends it. `None` for a kind this build has no declaration
    /// plane of, which the senders refuse before they get here
    /// (`multicast_tx_group_announcement`, `multicast_tx_group_retraction`).
    fn parts(self) -> Option<crate::lent_control::LentDeclaration<'a>> {
        // Named by the arms of the kinds this build declares, which may be none.
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token"
        ))]
        use crate::declare_form::GroupDeclaration;
        use crate::lent_control::LentDeclaration as Lent;
        Some(match self {
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            Self::Reply(DeclarationReply::Final { interest_id }) => {
                Lent::FinalReply { interest_id }
            }
            #[cfg(feature = "declare-subscriber")]
            Self::Reply(DeclarationReply::Subscriber {
                interest_id,
                subscriber_id,
                keyexpr,
            }) => Lent::SubscriberReply {
                interest_id,
                subscriber_id,
                keyexpr,
            },
            #[cfg(all(
                feature = "declare-queryable",
                any(feature = "liveliness-token", feature = "declare-subscriber")
            ))]
            Self::Reply(DeclarationReply::Queryable {
                interest_id,
                queryable_id,
                keyexpr,
                complete,
            }) => Lent::QueryableReply {
                interest_id,
                queryable_id,
                keyexpr,
                complete,
            },
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            Self::Reply(DeclarationReply::UndeclareSubscriber { subscriber_id }) => {
                Lent::UndeclareSubscriber {
                    id: subscriber_id,
                    key: None,
                }
            }
            #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
            Self::Reply(DeclarationReply::Keyexpr {
                interest_id,
                mapping_id,
                keyexpr,
            }) => Lent::KeyexprReply {
                interest_id,
                mapping_id,
                keyexpr,
            },
            #[cfg(feature = "liveliness-token")]
            Self::TokenReply {
                token_id,
                keyexpr,
                interest_id,
            } => Lent::TokenReply {
                token_id,
                keyexpr,
                interest_id,
            },
            #[cfg(feature = "declare-subscriber")]
            Self::Announcement {
                what: GroupDeclaration::Subscriber,
                id,
                key,
            } => Lent::Subscriber {
                id,
                mapping_id: key.mapping_id,
                suffix: key.suffix,
            },
            #[cfg(feature = "declare-queryable")]
            Self::Announcement {
                what: GroupDeclaration::Queryable { complete },
                id,
                key,
            } => Lent::Queryable {
                id,
                mapping_id: key.mapping_id,
                suffix: key.suffix,
                complete,
            },
            #[cfg(feature = "liveliness-token")]
            Self::Announcement {
                what: GroupDeclaration::Token,
                id,
                key,
            } => Lent::Token {
                id,
                mapping_id: key.mapping_id,
                suffix: key.suffix,
            },
            #[cfg(feature = "declare-subscriber")]
            Self::Retraction {
                what: GroupDeclaration::Subscriber,
                id,
                key,
            } => Lent::UndeclareSubscriber { id, key: Some(key) },
            #[cfg(feature = "declare-queryable")]
            Self::Retraction {
                what: GroupDeclaration::Queryable { .. },
                id,
                key,
            } => Lent::UndeclareQueryable { id, key: Some(key) },
            #[cfg(feature = "liveliness-token")]
            Self::Retraction {
                what: GroupDeclaration::Token,
                id,
                key,
            } => Lent::UndeclareToken { id, key: Some(key) },
            #[cfg(not(all(
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "liveliness-token"
            )))]
            Self::Announcement { .. } | Self::Retraction { .. } => return None,
            Self::Keyexpr {
                mapping_id,
                keyexpr,
            } => Lent::Keyexpr {
                mapping_id,
                suffix: keyexpr,
            },
            Self::UndeclareKeyexpr { mapping_id } => Lent::UndeclareKeyexpr { mapping_id },
        })
    }
}

/// `f` handed `declaration`, written from its parts by the one writer of the declarations a link
/// and a group send ([`crate::lent_control::LentDeclaration`]), as a message lent for the call:
/// framed and counted as its owned `Declare` is, on the band its own `ext_qos` names. `None`
/// when its writer refuses it (a keyexpr past the protocol's bound) or this build has no plane of
/// its kind, with `f` not called.
#[cfg(all(feature = "alloc", feature = "codec-push", feature = "codec-declare"))]
pub fn multicast_tx_declaration<R>(
    declaration: GroupDeclare<'_>,
    f: impl FnOnce(&MulticastTxEncoded<'_>) -> R,
) -> Option<R> {
    let declaration = declaration.parts()?;
    let size = encoded_size(&declaration)?;
    let qos = declaration.qos();
    Some(f(&MulticastTxEncoded {
        framing: MulticastTxFraming::Control { qos },
        size,
        body: &declaration,
        tally: MulticastTxTally::new(
            qos.priority(),
            crate::stats::NetworkStatsClass::control(crate::stats::MessageLabel::Declare),
        ),
    }))
}

/// `f` handed `reply`, written from its parts by the writer of its kind, as a message lent for
/// the call: framed and counted as its owned `Declare` ([`DeclarationReply::owned`]) is. `None`
/// when its writer refuses it (a keyexpr past the protocol's bound), with `f` not called.
#[cfg(all(
    feature = "alloc",
    feature = "codec-push",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
pub fn multicast_tx_declaration_reply<R>(
    reply: DeclarationReply<'_>,
    f: impl FnOnce(&MulticastTxEncoded<'_>) -> R,
) -> Option<R> {
    multicast_tx_declaration(GroupDeclare::Reply(reply), f)
}

/// `f` handed the final of the replies to `request_id`, written from its two numbers as a link's
/// writer writes it ([`crate::lent_control::response_final`]), as a message lent for the call:
/// framed and counted as the owned [`MulticastTxItem::ResponseFinal`] is, on the band `qos` names
/// and the reliable channel. `None` when its writer refuses it, with `f` not called.
#[cfg(all(
    feature = "alloc",
    feature = "codec-push",
    feature = "codec-response-final"
))]
pub fn multicast_tx_response_final<R>(
    request_id: crate::wire_id::RequestId,
    qos: crate::sample::QosLevel,
    f: impl FnOnce(&MulticastTxEncoded<'_>) -> R,
) -> Option<R> {
    let body = crate::lent_control::ResponseFinalOf { request_id, qos };
    let size = encoded_size(&body)?;
    Some(f(&MulticastTxEncoded {
        framing: MulticastTxFraming::OwnBand {
            qos,
            reliable: true,
        },
        size,
        body: &body,
        tally: MulticastTxTally::new(
            qos.priority(),
            crate::stats::NetworkStatsClass::control(crate::stats::MessageLabel::ResponseFinal),
        ),
    }))
}

/// `f` handed a queryable's reply written from the parts its stage lends
/// ([`crate::lent_response::ResponseWriter`]), as a message lent for the call: framed and counted
/// as the owned `Response` the same parts build is, on the band their `qos` names and the reliable
/// channel. `None` when its writer refuses it, with `f` not called.
#[cfg(all(feature = "alloc", feature = "codec-push", feature = "codec-response"))]
pub fn multicast_tx_reply_parts<R>(
    parts: crate::reply_stage::ReplyParts<'_>,
    f: impl FnOnce(&MulticastTxEncoded<'_>) -> R,
) -> Option<R> {
    let writer = crate::lent_response::ResponseWriter::new(parts).ok()?;
    let size = writer.encoded_len().ok()?;
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| writer.encode_tx(sink);
    Some(f(&MulticastTxEncoded {
        framing: MulticastTxFraming::OwnBand {
            qos: parts.qos,
            reliable: true,
        },
        size,
        body: &body,
        tally: MulticastTxTally::of_reply_parts(&parts),
    }))
}

/// `f` handed the get `writer` writes from its borrowed parts
/// ([`crate::lent_request::RequestWriter`]), as a message lent for the call: framed as the owned
/// `Request` is, on the band its own `ext_qos` (`qos`) names, reliable. `None` when its writer
/// refuses it, with `f` not called.
#[cfg(all(feature = "alloc", feature = "codec-push", feature = "codec-request"))]
pub fn multicast_tx_request<R>(
    writer: &crate::lent_request::RequestWriter<'_>,
    qos: crate::sample::QosLevel,
    f: impl FnOnce(&MulticastTxEncoded<'_>) -> R,
) -> Option<R> {
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| writer.encode_tx(sink);
    // Counted by the writer's one layout laid out into nothing, as a link's get is.
    let size = writer.encoded_len().ok().filter(|&size| size > 0)?;
    #[cfg(feature = "transport-stats")]
    let class = crate::network_message::get_stats_class(writer, |_| None);
    #[cfg(not(feature = "transport-stats"))]
    let class = crate::stats::NetworkStatsClass::unread();
    Some(f(&MulticastTxEncoded {
        framing: MulticastTxFraming::OwnBand {
            qos,
            reliable: true,
        },
        size,
        body: &body,
        tally: MulticastTxTally::new(qos.priority(), class),
    }))
}

/// [`crate::declare_build::build_group_announcement`] written from its parts
/// ([`GroupDeclare::Announcement`]) and handed to `f` as a message lent for the call
/// ([`multicast_tx_declaration`]); refused with `LengthOutOfRange` for a key past the protocol's
/// bound, as the builder refuses it, and `FeatureDisabled` for a kind this build has no
/// declaration plane of.
#[cfg(all(feature = "alloc", feature = "codec-push", feature = "codec-declare"))]
pub fn multicast_tx_group_announcement<R>(
    what: crate::declare_form::GroupDeclaration,
    id: u64,
    key: crate::declare_form::GroupKey<'_>,
    f: impl FnOnce(&MulticastTxEncoded<'_>) -> R,
) -> Result<R, crate::send_wire_error::SendWireError> {
    use crate::send_wire_error::SendWireError;
    if !has_plane_of(what) {
        return Err(SendWireError::FeatureDisabled);
    }
    multicast_tx_declaration(GroupDeclare::Announcement { what, id, key }, f).ok_or(
        SendWireError::Codec(sce_forge_runtime::codec::CodecError::LengthOutOfRange),
    )
}

/// [`crate::declare_build::build_group_retraction`] written from its parts
/// ([`GroupDeclare::Retraction`]), its key's `ext_keyexpr` body on the stack, and handed to `f`
/// as a message lent for the call; refused with `LengthOutOfRange` for a key past the build's
/// longest, and `FeatureDisabled` for a kind this build has no declaration plane of.
#[cfg(all(feature = "alloc", feature = "codec-push", feature = "codec-declare"))]
pub fn multicast_tx_group_retraction<R>(
    what: crate::declare_form::GroupDeclaration,
    id: u64,
    key: crate::declare_form::GroupKey<'_>,
    f: impl FnOnce(&MulticastTxEncoded<'_>) -> R,
) -> Result<R, crate::send_wire_error::SendWireError> {
    use crate::send_wire_error::SendWireError;
    let refused = SendWireError::Codec(sce_forge_runtime::codec::CodecError::LengthOutOfRange);
    // A group holds no limits snapshot of its own: its key is bounded by the build's longest. The
    // key is read before the kind, so a key past it is refused whatever its kind.
    let named = crate::lent_control::NamedKeyexpr::new(
        key.mapping_id,
        key.suffix.unwrap_or(""),
        crate::limits::MaxKeyexprBytesHeld::default(),
    )
    .map_err(|_| refused)?;
    if !has_plane_of(what) {
        return Err(SendWireError::FeatureDisabled);
    }
    multicast_tx_declaration(
        GroupDeclare::Retraction {
            what,
            id,
            key: &named,
        },
        f,
    )
    .ok_or(refused)
}

/// Whether this build has the declaration plane of `what`: the kinds a group is told of and has
/// retracted, which the group's writer has an arm for.
#[cfg(all(feature = "alloc", feature = "codec-push", feature = "codec-declare"))]
fn has_plane_of(what: crate::declare_form::GroupDeclaration) -> bool {
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token"
    ))]
    use crate::declare_form::GroupDeclaration;
    #[cfg(feature = "declare-subscriber")]
    if what == GroupDeclaration::Subscriber {
        return true;
    }
    #[cfg(feature = "declare-queryable")]
    if matches!(what, GroupDeclaration::Queryable { .. }) {
        return true;
    }
    #[cfg(feature = "liveliness-token")]
    if what == GroupDeclaration::Token {
        return true;
    }
    #[cfg(not(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token"
    )))]
    let _ = what;
    false
}

/// A Put or a Del a group session publishes, written from its parts
/// ([`crate::lent_push::write_publication`]) and handed to `f` as a message lent for the call:
/// framed as the owned Push of the same publication is, on `priority` and the channel
/// `reliable`. The writer's refusal, `LengthOutOfRange` (a key, a payload or a field past its
/// bound, which the owned builders refuse alike), with `f` not called.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn multicast_tx_publication<R>(
    key: crate::declare_form::GroupKey<'_>,
    kind: crate::sample::SampleKind,
    value: &[u8],
    meta: &crate::metadata::PushMetadata,
    reliable: bool,
    priority: Priority,
    f: impl FnOnce(&MulticastTxEncoded<'_>) -> R,
) -> Result<R, sce_forge_runtime::codec::CodecError> {
    #[cfg(feature = "pubsub-qos")]
    let qos = meta.qos.unwrap_or(crate::sample::QosLevel::DEFAULT);
    #[cfg(not(feature = "pubsub-qos"))]
    let qos = crate::sample::QosLevel::DEFAULT;
    let crate::declare_form::GroupKey { mapping_id, suffix } = key;
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| {
        crate::lent_push::write_publication(sink, mapping_id, suffix, kind, value, meta)
    };
    // A publication with no body field has its length worked out from its parts, so its writer
    // runs once, into the frame; one a field rides is counted by a run of the writer.
    let size = match crate::lent_push::publication_len(mapping_id, suffix, kind, value, meta) {
        Some(len) => (len > 0).then_some(len),
        None => encoded_size(&body),
    }
    .ok_or(sce_forge_runtime::codec::CodecError::LengthOutOfRange)?;
    // The attachment is counted as far as the build writes it.
    #[cfg(all(feature = "transport-stats", feature = "pubsub-attachment"))]
    let attachment = meta.attachment.map_or(0, <[u8]>::len);
    #[cfg(all(feature = "transport-stats", not(feature = "pubsub-attachment")))]
    let attachment = 0;
    #[cfg(feature = "transport-stats")]
    let class = crate::network_message::publication_stats_class(
        mapping_id,
        suffix,
        kind,
        value.len(),
        attachment,
        |_| None,
    );
    #[cfg(not(feature = "transport-stats"))]
    let class = crate::stats::NetworkStatsClass::unread();
    Ok(f(&MulticastTxEncoded {
        framing: MulticastTxFraming::Publication {
            qos,
            reliable,
            priority,
        },
        size,
        body: &body,
        tally: MulticastTxTally::new(priority, class),
    }))
}

/// zenoh's `is_droppable`: a best-effort message, or one whose congestion
/// control is `Drop`
/// (`commons/zenoh-protocol/src/network/mod.rs` @ `!self.is_reliable() || self.congestion_control() == CongestionControl::Drop`).
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
fn is_droppable(reliable: bool, congestion: crate::qos::CongestionControl) -> bool {
    !reliable || congestion == crate::qos::CongestionControl::Drop
}

/// The most bytes `item`'s network message encodes to: what its frame is reserved by when it is
/// sent, the bound a group's transmit state is handed with it.
///
/// In a lend-only build every kind but a Push is counted by its one writer (`ItemBody`) run into a
/// count, as a link counts what it sends: each encoder is then compiled once, over the sink the
/// frame is written through, where the codec's `measure` would compile the same walk again over a
/// sink of its own. A Push is counted as every send counts it (`push_capacity_hint`).
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
pub fn multicast_tx_bytes(item: &MulticastTxItem) -> usize {
    match item {
        #[cfg(feature = "codec-push")]
        MulticastTxItem::Push { push, .. } => crate::frame_encode::push_capacity_hint(push),
        #[cfg(all(feature = "tx-lend-only", feature = "codec-push"))]
        _ => crate::tx_buf::encoded_len(&ItemBody(item)),
        #[cfg(all(
            not(feature = "tx-lend-only"),
            feature = "codec-push",
            feature = "codec-request"
        ))]
        MulticastTxItem::Request { request } => {
            wz_codecs::request::RequestWire::measure(&**request).len()
        }
        #[cfg(all(
            feature = "codec-response",
            not(all(feature = "tx-lend-only", feature = "codec-push"))
        ))]
        MulticastTxItem::Response { response } => {
            wz_codecs::response::ResponseWire::measure(&**response).len()
        }
        #[cfg(all(
            feature = "codec-response-final",
            not(all(feature = "tx-lend-only", feature = "codec-push"))
        ))]
        MulticastTxItem::ResponseFinal { request_id, qos } => {
            let response_final =
                crate::response_final_build::build_response_final(*request_id, *qos);
            wz_codecs::response_final::ResponseFinalWire::measure(&response_final).len()
        }
        #[cfg(all(
            any(feature = "liveliness-token", feature = "declare-subscriber"),
            not(all(feature = "tx-lend-only", feature = "codec-push"))
        ))]
        MulticastTxItem::DeclareReply { declare } => {
            wz_codecs::declare::DeclareWire::measure(&**declare).len()
        }
        #[cfg(all(
            feature = "codec-declare",
            feature = "codec-push",
            not(feature = "tx-lend-only")
        ))]
        MulticastTxItem::Declare { declare } => {
            wz_codecs::declare::DeclareWire::measure(&**declare).len()
        }
        #[cfg(all(feature = "codec-push", not(feature = "tx-lend-only")))]
        MulticastTxItem::Interest { interest } => {
            wz_codecs::interest::InterestWire::measure(&**interest).len()
        }
    }
}

/// How many datagrams a push of `item` can take on a group of `params`, never fewer than it
/// takes: one for a message that fits one frame, its fragment count for one that does not,
/// measured over the body the push encodes and the frame budget it cuts by
/// ([`chain_frames`](crate::frame_encode::chain_frames)). Without `transport-fragmentation` no
/// message is cut, so every message counts one. What a sender that reserves the room of a whole
/// chain on a group's lanes before it pushes asks for, as the unicast send asks its link for the
/// room of every frame of a chain.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn multicast_tx_frames(
    item: &MulticastTxItem,
    params: &crate::multicast_params::MulticastParams,
) -> usize {
    #[cfg(feature = "transport-fragmentation")]
    {
        multicast_tx_item_body(item, |encode| {
            #[cfg(feature = "transport-tx-lend")]
            let body_len = crate::tx_buf::try_encoded_len(encode);
            #[cfg(not(feature = "transport-tx-lend"))]
            let body_len = {
                let mut buf = Vec::new();
                let written = {
                    let mut sink = crate::tx_buf::TxSink::new(&mut buf);
                    encode.write_body(&mut sink)
                };
                written.map(|()| buf.len())
            };
            // A body the codec cannot write is refused by the push itself; one frame is asked.
            body_len.map_or(1, |len| {
                crate::frame_encode::chain_frames(len, params.frame_budget())
            })
        })
    }
    #[cfg(not(feature = "transport-fragmentation"))]
    {
        let _ = (item, params);
        1
    }
}

/// How a message is framed onto a group, besides its bytes.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
#[derive(Clone, Copy)]
struct FrameMeta {
    /// The effective (clamped) band: the conduit the SN mints on and the lane
    /// the datagrams take.
    priority: Priority,
    /// The frame's `ext_qos` — `Some` iff `priority` is not DEFAULT.
    ext_qos: Option<Priority>,
    reliable: bool,
    droppable: bool,
    /// Whether the message leaves at once even inside a batch window, as its own `ext_qos`
    /// says.
    express: bool,
}

/// Convenience builder: a literal-keyexpr Put as a queued [`MulticastTxItem`]
/// on the RELIABLE channel — zenoh's put default (zenoh-pico
/// `Z_RELIABILITY_DEFAULT = Z_RELIABILITY_RELIABLE`, api/constants.h:203,
/// multicast included; the reliable channel has no retransmit on either
/// implementation — pico rx.c "only monotonic SNs are ensured" — so the flag
/// selects the SN ring + frame R flag, not a delivery guarantee). Composes
/// [`build_push_literal`](crate::push_build::build_push_literal); richer pushes
/// (Del / best-effort / aliased keyexpr / metadata) construct the item
/// directly.
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn multicast_put_literal(
    keyexpr_suffix: &str,
    payload: &[u8],
) -> Result<MulticastTxItem, sce_forge_runtime::codec::CodecError> {
    Ok(MulticastTxItem::Push {
        push: Box::new(crate::push_build::build_push_literal(
            keyexpr_suffix,
            payload,
        )?),
        reliable: true,
        // The convenience builder produces a DEFAULT-band Put (the pico-faithful
        // put default); a prioritized multicast produce constructs the item
        // directly with its chosen `priority` (mirrors the unicast publish_qos).
        priority: Priority::DEFAULT,
    })
}

/// R2848 (`transport-stats`) — what a queued item counts as when it enters the
/// transport: its registry class and the band it carries.
///
/// Upstream counts a sent network message by the message's OWN band
/// (`io/zenoh-transport/src/multicast/tx.rs` @ `self.link_stats.inc_network_message(zenoh_stats::Tx, msg);`),
/// which is the band BEFORE a non-QoS group clamps the frame to DEFAULT, just
/// as the unicast send seam records the caller's band before its own clamp.
/// A Push's band rides beside it on the item; every other variant carries its
/// band in its own `ext_qos`.
///
/// The alias resolver answers `None`: the multicast egress keeps no id space
/// of its own, and every producer re-literalizes a Push before queueing it
/// (the router's group leg says why — a group leaf never saw the inbound
/// face's declarations), so an item's key expression is already the literal
/// its space is read from.
#[cfg(all(
    feature = "transport-stats",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
pub fn multicast_tx_stats_class(
    item: &MulticastTxItem,
) -> (crate::qos::Priority, crate::stats::NetworkStatsClass) {
    use crate::stats::{MessageLabel, NetworkStatsClass};
    match item {
        #[cfg(feature = "codec-push")]
        MulticastTxItem::Push { push, priority, .. } => (
            *priority,
            crate::network_message::push_stats_class(push, |_| None),
        ),
        #[cfg(all(feature = "codec-push", feature = "codec-request"))]
        MulticastTxItem::Request { request } => (
            crate::declare_ext_qos::read_request_qos(request).priority(),
            crate::network_message::request_stats_class(request, |_| None),
        ),
        #[cfg(feature = "codec-response")]
        MulticastTxItem::Response { response } => (
            crate::declare_ext_qos::read_response_qos(response).priority(),
            crate::network_message::response_stats_class(response, |_| None),
        ),
        #[cfg(feature = "codec-response-final")]
        MulticastTxItem::ResponseFinal { qos, .. } => (
            qos.priority(),
            NetworkStatsClass::control(MessageLabel::ResponseFinal),
        ),
        #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
        MulticastTxItem::DeclareReply { declare } => (
            crate::declare_ext_qos::read_declare_qos(declare).priority(),
            NetworkStatsClass::control(MessageLabel::Declare),
        ),
        // Counted as the interest's reply above is: at its own band, as a control message.
        #[cfg(all(feature = "codec-declare", feature = "codec-push"))]
        MulticastTxItem::Declare { declare } => (
            crate::declare_ext_qos::read_declare_qos(declare).priority(),
            NetworkStatsClass::control(MessageLabel::Declare),
        ),
        #[cfg(feature = "codec-push")]
        MulticastTxItem::Interest { interest } => (
            crate::declare_ext_qos::read_interest_qos(interest).priority(),
            NetworkStatsClass::control(MessageLabel::Interest),
        ),
    }
}

/// R2929 — what a multicast transport's counts need of a message, taken before
/// the push consumes it: whether the message is then counted as sent or as a
/// congestion drop is known only after, and by then the item is on the wire or
/// gone. Without `transport-stats` there is nothing to count and the tally is
/// empty.
#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
#[derive(Clone, Copy)]
pub struct MulticastTxTally {
    #[cfg(feature = "transport-stats")]
    priority: Priority,
    #[cfg(feature = "transport-stats")]
    class: crate::stats::NetworkStatsClass,
}

#[cfg(all(
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    )
))]
impl MulticastTxTally {
    /// The tally of `item`, by its own band and class
    /// (`multicast_tx_stats_class`).
    pub fn of(item: &MulticastTxItem) -> Self {
        #[cfg(feature = "transport-stats")]
        {
            let (priority, class) = multicast_tx_stats_class(item);
            Self { priority, class }
        }
        #[cfg(not(feature = "transport-stats"))]
        {
            let _ = item;
            Self {}
        }
    }

    /// The tally of a message a group's producer writes from its parts, with no owned message to
    /// read: of `class` on its own band `priority`. A build without `transport-stats` keeps
    /// neither, and its senders hand `NetworkStatsClass::unread`.
    pub fn new(priority: Priority, class: crate::stats::NetworkStatsClass) -> Self {
        #[cfg(feature = "transport-stats")]
        {
            Self { priority, class }
        }
        #[cfg(not(feature = "transport-stats"))]
        {
            let _ = (priority, class);
            Self {}
        }
    }

    /// The tally of the reply `parts` describes, written from them with no owned `Response`, as
    /// [`Self::of`] reads the owned one the same parts build: on the reply's own band, by its
    /// class.
    #[cfg(feature = "codec-response")]
    pub fn of_reply_parts(parts: &crate::reply_stage::ReplyParts<'_>) -> Self {
        #[cfg(feature = "transport-stats")]
        {
            Self::new(
                parts.qos.priority(),
                crate::network_message::reply_parts_stats_class(parts),
            )
        }
        #[cfg(not(feature = "transport-stats"))]
        {
            let _ = parts;
            Self {}
        }
    }

    /// The message's own band.
    #[cfg(feature = "transport-stats")]
    pub fn priority(&self) -> Priority {
        self.priority
    }

    /// The message's class.
    #[cfg(feature = "transport-stats")]
    pub fn class(&self) -> &crate::stats::NetworkStatsClass {
        &self.class
    }
}

// ─────────── the TX of a build with no allocator ───────────
//
// Fixed-memory step S9e. The emit above frames a queued item into a `Vec<Vec<u8>>`
// of datagrams: a boxed owned message, a vector for the frame, a vector for each
// fragment. A node with no allocator frames the same message into ONE buffer the
// caller lends, a datagram at a time, from the borrowed `Push` over the text and the
// bytes the caller holds ([`crate::lent_push::literal_put`]), and sends each datagram
// before the buffer is written again. The wire is the same: the frame is
// [`crate::frame_encode::encode_frame_envelope_into`] and a fragment is
// [`crate::frame_encode::write_fragment`], the writers the heap emit uses, over the
// same [`FragmentPlan`](crate::frame_encode::FragmentPlan), and the SN walk is the
// emit's (`multicast_frame_or_fragments`), so the two cannot differ in a byte.

/// A `Put` the multicast TX seam of a build with no allocator is offered: the
/// literal keyexpr and the payload as the caller holds them, borrowed for the call
/// that frames them. What `MulticastTxItem::Push` is on the heap profile, with no
/// owned message and no box: nothing here outlives the emit.
#[cfg(all(feature = "codec-push", feature = "transport-tx-lend"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MulticastTxPut<'a> {
    /// The keyexpr, literal (the `id == 0` form, its suffix carried inline).
    pub keyexpr: &'a str,
    /// The payload.
    pub payload: &'a [u8],
    /// Channel selection, as for `MulticastTxItem::Push`: reliable mints on the
    /// reliable ring, best-effort on the other.
    pub reliable: bool,
    /// The QoS band, clamped as the heap emit clamps it (to DEFAULT unless the group
    /// negotiated `is_qos` under `transport-qos`).
    pub priority: Priority,
}

#[cfg(all(feature = "codec-push", feature = "transport-tx-lend"))]
impl<'a> MulticastTxPut<'a> {
    /// A reliable, DEFAULT-band Put: `multicast_put_literal`'s item, borrowed.
    pub const fn literal(keyexpr: &'a str, payload: &'a [u8]) -> Self {
        Self {
            keyexpr,
            payload,
            reliable: true,
            priority: Priority::DEFAULT,
        }
    }
}

/// What the pull seam of a multicast drive loop yields, in the form of the build's
/// profile: the owned, boxed [`MulticastTxItem`] of the heap profile, or a borrowed
/// `MulticastTxPut` on a build with no allocator. The lifetime is the borrow the
/// slot profile's form holds and the heap profile's does not need, so one signature
/// serves both.
#[cfg(any(
    feature = "alloc",
    not(feature = "codec-push"),
    not(feature = "transport-tx-lend")
))]
pub type MulticastTxOffer<'a> = MulticastTxItem;
/// See the heap form of this alias.
#[cfg(all(
    not(feature = "alloc"),
    feature = "codec-push",
    feature = "transport-tx-lend"
))]
pub type MulticastTxOffer<'a> = MulticastTxPut<'a>;

/// A reliable, DEFAULT-band literal Put as the build's [`MulticastTxOffer`]: the owned
/// item `multicast_put_literal` builds on the heap profile, or the borrowed
/// `MulticastTxPut` over `keyexpr` and `payload` on a build with no allocator. One
/// call for both, so a caller that queues a Put names no profile. `None` when the
/// owned message cannot be built (a keyexpr longer than the codec's text bound); the
/// borrowed form reports that where it is framed (`MulticastTxRefused::Unencodable`).
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn multicast_tx_offer_put_literal<'a>(
    keyexpr: &'a str,
    payload: &'a [u8],
) -> Option<MulticastTxOffer<'a>> {
    multicast_put_literal(keyexpr, payload).ok()
}
/// See the heap form of this function.
#[cfg(all(
    not(feature = "alloc"),
    feature = "codec-push",
    feature = "transport-tx-lend"
))]
pub fn multicast_tx_offer_put_literal<'a>(
    keyexpr: &'a str,
    payload: &'a [u8],
) -> Option<MulticastTxOffer<'a>> {
    Some(MulticastTxPut::literal(keyexpr, payload))
}

/// Why `multicast_tx_emit_lent` sent nothing.
#[cfg(all(feature = "codec-push", feature = "transport-tx-lend"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MulticastTxRefused {
    /// The frame does not fit the group's batch (or the buffer lent) and this build
    /// cuts no fragment chain: zenoh-pico's "Sending the message required
    /// fragmentation feature that is deactivated". The heap emit passes such a frame
    /// through whatever its size, which a buffer of fixed size cannot.
    NeedsFragmentation,
    /// A datagram of the message does not fit the buffer lent: a fragment's head and
    /// chunk are at most the batch, so the buffer is smaller than the group's batch
    /// budget allows for. Nothing is truncated.
    DatagramTooSmall,
    /// The message does not encode (a keyexpr past the protocol's `u16` length, or a
    /// payload past its `u32` length).
    Unencodable,
}

/// Frame `put` into the datagram buffer `datagram` and hand each datagram it becomes
/// to `send`, in order: a single `T_MID_FRAME` when it fits the group's batch
/// ([`MulticastParams::batch_size`](crate::multicast_params::MulticastParams::batch_size),
/// held to the buffer's own length), else the `T_MID_FRAGMENT` chain it re-frames
/// into. Answers how many datagrams were sent.
///
/// The no-allocator twin of the heap profile's `multicast_tx_emit`, with the same
/// minting: the frame takes its conduit's next SN, and a chain takes one more for
/// each further fragment, on the SAME conduit, so the ring stays consecutive and the
/// next JOIN beacon advertises the post-chain `next_*`. `send` may borrow the
/// buffer's bytes for the call only: the buffer is written again for the next
/// datagram.
#[cfg(all(feature = "codec-push", feature = "transport-tx-lend"))]
pub fn multicast_tx_emit_lent(
    put: &MulticastTxPut<'_>,
    tx_sn: &mut crate::sn::MulticastTxConduits,
    params: &crate::multicast_params::MulticastParams,
    datagram: &mut [u8],
    send: &mut dyn FnMut(&[u8]),
) -> Result<usize, MulticastTxRefused> {
    use crate::tx_buf::{SliceTxBuf, TxBuf};

    // Composed before the SN is minted, so a Put past its protocol bounds leaves the
    // conduit's ring as it was.
    let push = crate::lent_push::literal_put(put.keyexpr, put.payload)
        .map_err(|_| MulticastTxRefused::Unencodable)?;
    let priority = effective_mcast_priority(put.priority, params.is_qos);
    let ext_qos = frame_ext_qos(priority);
    let reliable = put.reliable;
    let sn = tx_sn.mint(priority, reliable);
    let mtu = core::cmp::min(params.batch_size as usize, datagram.len());
    let flags = crate::frame_encode::frame_flags(reliable);
    let body = |sink: &mut crate::tx_buf::TxSink<'_>| push.encode(sink);

    // The frame whole, when it fits the batch: the hold makes a refusal mean "past it".
    let whole = {
        let mut buf = SliceTxBuf::new(&mut *datagram);
        buf.hold_to(mtu);
        crate::frame_encode::encode_frame_envelope_into(
            &mut buf,
            crate::sn::to_wire(sn),
            flags,
            ext_qos,
            body,
        )
        .ok()
        .map(|()| TxBuf::len(&buf))
    };
    // The length is what the buffer over `datagram` holds.
    if let Some(frame) = whole.and_then(|len| datagram.get(..len)) {
        send(frame);
        return Ok(1);
    }

    #[cfg(feature = "transport-fragmentation")]
    {
        use crate::frame_encode::{write_fragment, FragmentBody, FragmentPlan};
        let encode: &crate::frame_encode::BodyEncoder<'_> = &body;
        // Measured by its first fragment's write, which runs the encoder over the whole
        // message: nothing counts it first.
        let mut plan = FragmentPlan::measured_by_first(mtu, sn, tx_sn.mask(), ext_qos);
        let mut sent = 0usize;
        while let Some(span) = plan.next_span() {
            // The first fragment rides the frame's SN, each further one mints the
            // conduit's next, as `multicast_frame_or_fragments` does.
            if sent > 0 {
                tx_sn.mint(priority, reliable);
            }
            let (len, reached) = {
                let mut buf = SliceTxBuf::new(&mut *datagram);
                // A refusal that is not for room is the encoder's.
                let reached = write_fragment(
                    &mut buf,
                    &span,
                    FragmentBody::Encoded(encode),
                    reliable,
                    ext_qos,
                )
                .map_err(|why| match why {
                    sce_forge_runtime::codec::CodecError::BufferOverflow => {
                        MulticastTxRefused::DatagramTooSmall
                    }
                    _ => MulticastTxRefused::Unencodable,
                })?;
                (TxBuf::len(&buf), reached)
            };
            if span.first {
                plan.measure(reached);
            }
            send(
                datagram
                    .get(..len)
                    .ok_or(MulticastTxRefused::DatagramTooSmall)?,
            );
            sent = sent.saturating_add(1);
        }
        Ok(sent)
    }
    #[cfg(not(feature = "transport-fragmentation"))]
    {
        Err(MulticastTxRefused::NeedsFragmentation)
    }
}

/// Emit one offer of a pull seam: the heap profile's `multicast_tx_emit` over the
/// owned item, or `multicast_tx_emit_lent` over a lent `Put`, whichever the
/// build's [`MulticastTxOffer`] is, handing each datagram to `send`. Answers how many
/// datagrams went out (none for a refused offer, which a best-effort multicast TX
/// has no one to tell). `scratch` is the datagram buffer of the lent form and is not
/// touched by the heap one.
///
/// One call for both profiles, so a drive loop carries no `cfg` at its TX drain, and
/// a build with no TX body codec, whose offer cannot be made, matches on an empty
/// type.
pub fn multicast_tx_emit_offer(
    offer: MulticastTxOffer<'_>,
    tx_sn: &mut crate::sn::MulticastTxConduits,
    params: &crate::multicast_params::MulticastParams,
    scratch: &mut [u8],
    send: &mut dyn FnMut(&[u8]),
) -> usize {
    #[cfg(all(
        feature = "alloc",
        any(
            feature = "codec-push",
            feature = "codec-response",
            feature = "codec-response-final",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        )
    ))]
    {
        let _ = scratch;
        let frames = multicast_tx_emit(offer, tx_sn, params);
        for datagram in &frames.datagrams {
            send(datagram);
        }
        frames.datagrams.len()
    }
    #[cfg(all(
        not(feature = "alloc"),
        feature = "codec-push",
        feature = "transport-tx-lend"
    ))]
    {
        multicast_tx_emit_lent(&offer, tx_sn, params, scratch, send).unwrap_or(0)
    }
    #[cfg(not(any(
        all(
            feature = "alloc",
            any(
                feature = "codec-push",
                feature = "codec-response",
                feature = "codec-response-final",
                any(feature = "liveliness-token", feature = "declare-subscriber")
            )
        ),
        all(
            not(feature = "alloc"),
            feature = "codec-push",
            feature = "transport-tx-lend"
        )
    )))]
    {
        let _ = (tx_sn, params, scratch, send);
        match offer {}
    }
}

// R311y227 — the emit-level witness: `multicast_tx_emit` clamps the band by the
// group's `is_qos`, selects the per-priority TX conduit, and writes the frame
// `ext_qos` — the composition the sn.rs (conduit) + frame_encode (wire) unit
// tests exercise separately. Gated on `transport-qos` (the per-priority conduit)
// + `codec-push` (the Push item) — `transport-qos` pulls `codec-frame`, so the
// real `parse_inbound` decoder is in scope.
#[cfg(all(test, feature = "transport-qos", feature = "codec-push"))]
mod qos_emit_tests {
    use super::*;
    use crate::inbound::{parse_inbound, InboundFrame};
    use crate::multicast_params::MulticastParams;
    use crate::qos::Priority;
    use crate::session_init_params::TxQueueConf;
    use crate::sn::{mask_from_res, MulticastTxConduits};
    use crate::WhatAmI;

    fn params(is_qos: bool) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::from_array([1, 2, 3, 4]),
            lease_ms: 5_000,
            join_interval_ms: 50,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos,
            compression: false,
            tx_queue: TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            join_rule: crate::multicast_params::GroupJoinRule::Pico,
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    /// On a qos group a non-DEFAULT-priority Push emits a Frame that carries the
    /// on-wire `ext_qos` (the priority `parse_inbound` recovers) AND mints on that
    /// priority's own conduit — the DEFAULT ring stays untouched.
    #[test]
    fn qos_group_emits_frame_ext_qos_and_mints_on_the_priority_conduit() {
        let params = params(true);
        let mut tx = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
        let item = MulticastTxItem::Push {
            push: Box::new(crate::push_build::build_push_literal("k", b"v").unwrap()),
            reliable: true,
            priority: Priority::RealTime,
        };
        let frames = multicast_tx_emit(item, &mut tx, &params);
        assert_eq!(frames.datagrams.len(), 1);
        let InboundFrame::Frame { priority, sn, .. } = parse_inbound(&frames.datagrams[0]).unwrap()
        else {
            panic!("expected a Frame");
        };
        assert_eq!(
            priority,
            Priority::RealTime,
            "the emitted frame carries its ext_qos band"
        );
        assert_eq!(sn, 0, "first mint on the RealTime conduit is SN 0");
        // The DEFAULT conduit is untouched — proof the mint went to RealTime's ring.
        assert_eq!(tx.advertise_default().next_reliable, 0);
        assert_eq!(
            tx.advertise_per_priority()[Priority::RealTime as usize].next_reliable,
            1
        );
    }

    /// A NON-qos group clamps the same Push to DEFAULT: no frame ext_qos
    /// (byte-identical to the pre-qos wire), minted on the DEFAULT ring — a pico /
    /// non-qos receiver never sees an "Unknown priority" frame.
    #[test]
    fn non_qos_group_clamps_to_default_no_ext_qos() {
        let params = params(false);
        let mut tx = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
        let item = MulticastTxItem::Push {
            push: Box::new(crate::push_build::build_push_literal("k", b"v").unwrap()),
            reliable: true,
            priority: Priority::RealTime, // requested high, but the group is non-qos
        };
        let frames = multicast_tx_emit(item, &mut tx, &params);
        let InboundFrame::Frame {
            priority, has_ext, ..
        } = parse_inbound(&frames.datagrams[0]).unwrap()
        else {
            panic!("expected a Frame");
        };
        assert_eq!(
            priority,
            Priority::DEFAULT,
            "clamped to DEFAULT: an absent ext decodes as DEFAULT"
        );
        assert!(
            !has_ext,
            "no frame transport ext on a non-qos clamp (byte-identical to pre-qos)"
        );
        assert_eq!(
            tx.advertise_default().next_reliable,
            1,
            "minted on the DEFAULT conduit"
        );
    }

    /// A declaration rides the Control band as a link sends it, mapped by the group's conduits: a
    /// group that runs QoS frames it on its Control conduit with the frame's `ext_qos` naming it,
    /// one without frames it on its one DEFAULT conduit with none, as zenoh's pipeline maps every
    /// message. Turned red by a framing that puts a declaration on DEFAULT whatever the group runs,
    /// or one that names Control on a group without QoS.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn a_declaration_rides_the_control_band_the_groups_conduits_map() {
        let item = MulticastTxItem::Declare {
            declare: Box::new(crate::declare_build::build_declare_kexpr(7, "demo/test").unwrap()),
        };
        let with_qos = MulticastTxMeta::of_item(&item, &params(true)).0;
        assert_eq!(with_qos.priority, Priority::Control);
        assert_eq!(with_qos.ext_qos, Some(Priority::Control));
        assert!(with_qos.reliable);
        let without = MulticastTxMeta::of_item(&item, &params(false)).0;
        assert_eq!(without.priority, Priority::DEFAULT);
        assert_eq!(without.ext_qos, None);
    }
}

// R2928 — the multicast push against a scripted queue: room before the mint,
// the deadline each ask carries, and a chain that runs out part-way.
#[cfg(all(test, feature = "codec-push"))]
mod push_tests {
    use super::*;
    use crate::multicast_params::MulticastParams;
    use crate::session_init_params::TxQueueConf;
    use crate::sn::{mask_from_res, MulticastTxConduits};
    use crate::WhatAmI;

    fn params(batch_size: u16) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::from_array([1, 2, 3, 4]),
            lease_ms: 5_000,
            join_interval_ms: 50,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size,
            is_qos: false,
            compression: false,
            tx_queue: TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            join_rule: crate::multicast_params::GroupJoinRule::Pico,
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    /// A framing's message for a group's transmit state carries the framing's conduit, channel,
    /// congestion control and express flag, and the size it is given. Turned red by a field taken
    /// from another, or a size that is not the one given.
    #[cfg(feature = "codec-response-final")]
    #[test]
    fn a_framing_is_the_outbound_message_it_reads_as() {
        use crate::qos::CongestionControl;
        use crate::sample::QosLevel;
        let mut params = params(512);
        params.is_qos = true;
        for qos in [
            QosLevel::DEFAULT,
            QosLevel::from_parts(Priority::DataHigh, CongestionControl::Drop, true),
        ] {
            let meta = MulticastTxMeta::of_item(
                &MulticastTxItem::ResponseFinal { request_id: 7, qos },
                &params,
            );
            let message = meta.outbound(9);
            assert_eq!(message.conduit.priority, meta.0.priority);
            assert_eq!(message.conduit.reliable, meta.0.reliable);
            assert_eq!(message.droppable(), meta.0.droppable);
            assert_eq!(message.express(), meta.0.express);
            #[cfg(not(feature = "tx-lend-only"))]
            assert_eq!(message.size, 9);
        }
        let express = MulticastTxMeta::of_item(
            &MulticastTxItem::ResponseFinal {
                request_id: 7,
                qos: QosLevel::from_parts(Priority::DataHigh, CongestionControl::Drop, true),
            },
            &params,
        )
        .outbound(9);
        assert!(express.express(), "an express reply leaves at once");
        assert!(
            express.conduit.reliable,
            "a reply rides the reliable channel"
        );
    }

    /// Each kind of item is framed by what its kind reads its band off: a publication by its
    /// publisher's band and channel, a terminator by its query's `ext_qos` on the reliable
    /// channel, a declaration as a control message by its own `ext_qos`. Turned red by an arm of
    /// `MulticastTxFraming::of_item` that reads another framing, as a Push read by its own
    /// `ext_qos` on the reliable channel.
    #[test]
    fn an_item_is_framed_as_its_kind_reads_its_band() {
        let push = crate::push_build::build_push_literal("k", b"v").unwrap();
        let qos = crate::declare_ext_qos::read_push_qos(&push);
        let item = MulticastTxItem::Push {
            push: Box::new(push),
            reliable: false,
            priority: Priority::DataHigh,
        };
        assert_eq!(
            MulticastTxFraming::of_item(&item),
            MulticastTxFraming::Publication {
                qos,
                reliable: false,
                priority: Priority::DataHigh,
            }
        );
        #[cfg(feature = "codec-response-final")]
        {
            use crate::qos::CongestionControl;
            use crate::sample::QosLevel;
            let qos = QosLevel::from_parts(Priority::DataHigh, CongestionControl::Drop, true);
            assert_eq!(
                MulticastTxFraming::of_item(&MulticastTxItem::ResponseFinal { request_id: 7, qos }),
                MulticastTxFraming::OwnBand {
                    qos,
                    reliable: true,
                }
            );
        }
        #[cfg(feature = "codec-declare")]
        {
            let declare = crate::declare_build::build_declare_kexpr(7, "demo/test").unwrap();
            let qos = crate::declare_ext_qos::read_declare_qos(&declare);
            let item = MulticastTxItem::Declare {
                declare: Box::new(declare),
            };
            assert_eq!(
                MulticastTxFraming::of_item(&item),
                MulticastTxFraming::Control { qos }
            );
        }
    }

    fn put(reliable: bool, payload: &[u8]) -> MulticastTxItem {
        MulticastTxItem::Push {
            push: Box::new(crate::push_build::build_push_literal("k", payload).unwrap()),
            reliable,
            priority: Priority::DEFAULT,
        }
    }

    /// The encoder a group is handed for an item writes the bytes the item's own message encodes
    /// to: a Put, and a terminator where the build has one. Turned red by a writer whose arm for
    /// the item's kind writes anything but that message.
    #[test]
    fn an_items_encoder_writes_its_own_messages_bytes() {
        let written = |item: &MulticastTxItem| {
            let mut out: Vec<u8> = Vec::new();
            multicast_tx_item_body(item, |encode| {
                let mut sink = crate::tx_buf::TxSink::new(&mut out);
                encode.write_body(&mut sink)
            })
            .expect("the message encodes");
            out
        };
        let item = put(true, b"value");
        let MulticastTxItem::Push { push, .. } = &item else {
            unreachable!("a put is a Push");
        };
        let mut own: Vec<u8> = Vec::new();
        push.encode(&mut crate::tx_buf::TxSink::new(&mut own))
            .expect("the message encodes");
        assert!(!own.is_empty(), "CONTROL: the Put has bytes");
        assert_eq!(written(&item), own);
        #[cfg(feature = "codec-response-final")]
        {
            let qos = crate::sample::QosLevel::DEFAULT;
            let terminal = MulticastTxItem::ResponseFinal { request_id: 7, qos };
            let mut own: Vec<u8> = Vec::new();
            crate::response_final_build::build_response_final(7, qos)
                .encode(&mut crate::tx_buf::TxSink::new(&mut own))
                .expect("the message encodes");
            assert_eq!(written(&terminal), own);
        }
    }

    /// A group's item and reply count for the bytes the codec measures their own message to: in a
    /// lend-only build that count is the item's one writer run into a count, so a frame is
    /// reserved by what it writes. Turned red by a count of another message than the item's (an
    /// arm of `ItemBody` or `ReplyBody` that writes another kind), or by `multicast_tx_bytes`
    /// counting a body its writer does not write.
    #[test]
    fn an_item_and_a_reply_count_for_what_the_codec_measures() {
        #[cfg(feature = "codec-declare")]
        {
            let declare = crate::declare_build::build_declare_kexpr(7, "demo/test").unwrap();
            let measured = wz_codecs::declare::DeclareWire::measure(&declare).len();
            assert!(measured > 0, "CONTROL: the Declare has bytes");
            let item = MulticastTxItem::Declare {
                declare: Box::new(declare),
            };
            assert_eq!(multicast_tx_bytes(&item), measured);
            #[cfg(feature = "transport-tx-lend")]
            assert_eq!(crate::tx_buf::encoded_len(&ItemBody(&item)), measured);
        }
        #[cfg(feature = "codec-response")]
        {
            let response = crate::response_build::build_response_reply(
                42,
                crate::wire_key::WireKey::literal("k").expect("a literal key"),
                b"v",
            )
            .unwrap();
            let measured = wz_codecs::response::ResponseWire::measure(&response).len();
            assert!(measured > 0, "CONTROL: the Response has bytes");
            assert_eq!(MulticastTxReply::Response(&response).bytes(), measured);
            #[cfg(feature = "transport-tx-lend")]
            assert_eq!(
                crate::tx_buf::encoded_len(&ReplyBody(MulticastTxReply::Response(&response))),
                measured
            );
            let item = MulticastTxItem::Response {
                response: Box::new(response),
            };
            assert_eq!(multicast_tx_bytes(&item), measured);
            #[cfg(feature = "transport-tx-lend")]
            assert_eq!(crate::tx_buf::encoded_len(&ItemBody(&item)), measured);
        }
        #[cfg(feature = "codec-response-final")]
        {
            let qos = crate::sample::QosLevel::DEFAULT;
            let measured = wz_codecs::response_final::ResponseFinalWire::measure(
                &crate::response_final_build::build_response_final(7, qos),
            )
            .len();
            assert_eq!(
                multicast_tx_bytes(&MulticastTxItem::ResponseFinal { request_id: 7, qos }),
                measured
            );
        }
    }

    /// What a sender that reserves the room of a whole chain on a group asks for: one datagram
    /// for a message that fits a frame, and for one past the group's batch no fewer datagrams
    /// than the message is sent as. Turned red by a count of one for every message, which
    /// leaves each fragment after the first to ask for room no reservation holds.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_message_is_counted_no_fewer_datagrams_than_it_is_sent_as() {
        assert_eq!(multicast_tx_frames(&put(true, b"x"), &params(2_048)), 1);

        let narrow = params(64);
        let counted = multicast_tx_frames(&put(true, &[0x5a; 400]), &narrow);
        let mut tx_sn = MulticastTxConduits::new(mask_from_res(narrow.seq_num_res));
        let sent = multicast_tx_emit(put(true, &[0x5a; 400]), &mut tx_sn, &narrow)
            .datagrams
            .len();
        assert!(sent >= 2, "400 bytes at a batch of 64 is a chain: {sent}");
        assert!(counted >= sent, "counted {counted}, sent {sent}");
    }

    /// A build that cuts no chain sends every message as one frame, so one datagram is all a
    /// reservation of it holds, however long the message.
    #[cfg(not(feature = "transport-fragmentation"))]
    #[test]
    fn without_fragmentation_every_push_is_counted_one_datagram() {
        assert_eq!(multicast_tx_frames(&put(true, b"x"), &params(2_048)), 1);
        assert_eq!(
            multicast_tx_frames(&put(true, &[0x5a; 400]), &params(64)),
            1
        );
    }

    /// How a group's transmit state is handed a message framed by `meta`, of at most `size`
    /// bytes, written by `body`: the message's framing and bound, and the bytes its body writes.
    fn handed(
        meta: MulticastTxMeta,
        size: usize,
        body: &crate::frame_encode::BodyEncoder<'_>,
    ) -> ((Priority, bool, bool, bool, usize), Vec<u8>) {
        let message = meta.outbound(size);
        let mut bytes: Vec<u8> = Vec::new();
        body.write_body(&mut crate::tx_buf::TxSink::new(&mut bytes))
            .expect("the message encodes");
        // A lend-only build measures nothing, so the bound is the size the framing was given.
        #[cfg(not(feature = "tx-lend-only"))]
        let bound = message.size;
        #[cfg(feature = "tx-lend-only")]
        let bound = size;
        (
            (
                message.conduit.priority,
                message.conduit.reliable,
                message.droppable(),
                message.express(),
                bound,
            ),
            bytes,
        )
    }

    /// A message lent for the call is handed to a group's transmit state as the owned one is:
    /// the same framing, the same bound and the same body bytes, so the walk sends the same
    /// datagrams under the same numbers. Turned red by a lent framing that reads another band,
    /// channel or congestion control than the owned item's (`MulticastTxFraming::meta`).
    #[test]
    fn a_lent_message_is_framed_as_the_owned_one_is() {
        let params = params(512);
        let owned = put(true, b"lent");
        let push = crate::push_build::build_push_literal("k", b"lent").unwrap();
        let body = crate::frame_encode::push_body(&push);
        let lent = MulticastTxEncoded {
            framing: MulticastTxFraming::OwnBand {
                qos: crate::declare_ext_qos::read_push_qos(&push),
                reliable: true,
            },
            size: multicast_tx_bytes(&owned),
            body: &body,
            tally: MulticastTxTally::of(&owned),
        };
        let by_owned = multicast_tx_item_body(&owned, |encode| {
            handed(
                MulticastTxMeta::of_item(&owned, &params),
                multicast_tx_bytes(&owned),
                encode,
            )
        });
        assert!(!by_owned.1.is_empty(), "CONTROL: the Put has bytes");
        assert_eq!(
            handed(
                MulticastTxMeta::of_encoded(&lent, &params),
                lent.size,
                lent.body
            ),
            by_owned
        );
    }

    /// An owned item handed as a message lent for the call is handed as the item: the same
    /// framing, bound and body bytes, and the same tally, a publication on either channel, a
    /// declaration and a terminator where the build has them. Turned red by a lent message of
    /// another size, framing or tally than the item's own (`multicast_tx_item_encoded`).
    #[test]
    fn an_item_handed_as_a_lent_message_is_handed_as_the_item() {
        let params = params(512);
        let check = |item: &MulticastTxItem| {
            let by_owned = multicast_tx_item_body(item, |encode| {
                handed(
                    MulticastTxMeta::of_item(item, &params),
                    multicast_tx_bytes(item),
                    encode,
                )
            });
            assert!(!by_owned.1.is_empty(), "CONTROL: the item has bytes");
            #[cfg(feature = "transport-stats")]
            let of_item = MulticastTxTally::of(item);
            let by_lent = multicast_tx_item_encoded(item, |lent| {
                #[cfg(feature = "transport-stats")]
                assert_eq!(
                    (lent.tally.priority(), *lent.tally.class()),
                    (of_item.priority(), *of_item.class())
                );
                handed(
                    MulticastTxMeta::of_encoded(lent, &params),
                    lent.size,
                    lent.body,
                )
            });
            assert_eq!(by_lent, by_owned);
        };
        check(&put(true, b"lent"));
        check(&put(false, b"best effort"));
        #[cfg(feature = "codec-declare")]
        check(&MulticastTxItem::Declare {
            declare: Box::new(crate::declare_build::build_declare_kexpr(7, "demo/test").unwrap()),
        });
        #[cfg(feature = "codec-response-final")]
        check(&MulticastTxItem::ResponseFinal {
            request_id: 7,
            qos: crate::sample::QosLevel::DEFAULT,
        });
    }

    /// The final of a query's replies written from its two numbers is handed to a group's
    /// transmit state as its owned item is: the same framing and bound, the same body bytes, with
    /// the default QoS and with one that names a band of a group that runs QoS; it is tallied as
    /// the owned item is. Turned red by a final that carries another id or QoS than
    /// `build_response_final` (`multicast_tx_response_final`), one counted for another length,
    /// or one framed on another band or channel than the owned item.
    #[cfg(feature = "codec-response-final")]
    #[test]
    fn a_response_final_written_from_its_numbers_is_framed_as_the_owned_one_is() {
        use crate::qos::CongestionControl;
        use crate::sample::QosLevel;
        let mut params = params(512);
        params.is_qos = true;
        let qualities = [
            QosLevel::DEFAULT,
            QosLevel::from_parts(Priority::DataHigh, CongestionControl::Drop, true),
        ];
        for qos in qualities {
            let owned = MulticastTxItem::ResponseFinal { request_id: 7, qos };
            let by_owned = multicast_tx_item_body(&owned, |encode| {
                handed(
                    MulticastTxMeta::of_item(&owned, &params),
                    multicast_tx_bytes(&owned),
                    encode,
                )
            });
            #[cfg(feature = "transport-stats")]
            let of_item = MulticastTxTally::of(&owned);
            let by_lent = multicast_tx_response_final(7, qos, |lent| {
                #[cfg(feature = "transport-stats")]
                assert_eq!(
                    (lent.tally.priority(), *lent.tally.class()),
                    (of_item.priority(), *of_item.class())
                );
                handed(
                    MulticastTxMeta::of_encoded(lent, &params),
                    lent.size,
                    lent.body,
                )
            })
            .expect("a final written from its numbers");
            assert_eq!(by_lent, by_owned, "{qos:?}");
        }
    }

    /// A message counts on a lane for what its frame is reserved by when it is pushed, so a
    /// larger payload counts for at least its length more.
    #[test]
    fn a_message_counts_for_the_bytes_it_encodes_to() {
        let small = multicast_tx_bytes(&put(true, b"v"));
        let large = multicast_tx_bytes(&put(true, &[7u8; 300]));
        assert!(small > 1, "{small}");
        assert!(large >= small + 299, "{small} then {large}");
    }

    /// A message rides the channel its item names and mints on that channel's ring alone, one
    /// frame for one that fits the batch. Turned red by an emit that reads the channel off
    /// anything but the item's framing, or mints on the other ring.
    #[test]
    fn a_message_mints_on_the_ring_of_its_channel() {
        let params = params(2_048);
        let mut tx = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
        let sent = multicast_tx_emit(put(false, b"v"), &mut tx, &params);
        assert!(!sent.reliable);
        assert_eq!(sent.datagrams.len(), 1);
        assert_eq!(tx.advertise_default().next_best_effort, 1);
        assert_eq!(tx.advertise_default().next_reliable, 0);
    }

    /// A message past the group's batch is sent as the chain its frame fragments into, with one
    /// number for each datagram: the frame of the owned Push cut as every group frame is cut
    /// (`multicast_frame_or_fragments`). Turned red by an emit that mints otherwise or writes
    /// the item's frame with another body.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_chain_is_the_frame_its_message_fragments_into() {
        let params = params(128);
        let payload = [0x5a; 1_000];
        let mut tx = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
        let emitted = multicast_tx_emit(put(true, &payload), &mut tx, &params);
        assert!(emitted.datagrams.len() > 2, "the message fragments");
        assert_eq!(
            crate::sn::to_wire(tx.advertise_default().next_reliable),
            emitted.datagrams.len() as u64
        );
        let mut whole_tx = MulticastTxConduits::new(mask_from_res(params.seq_num_res));
        let sn = whole_tx.mint(Priority::DEFAULT, true);
        let frame = crate::frame_encode::encode_frame_with_push_qos(
            crate::sn::to_wire(sn),
            crate::push_build::build_push_literal("k", &payload).unwrap(),
            true,
            None,
        );
        let whole = crate::frame_encode::multicast_frame_or_fragments(
            frame,
            sn,
            true,
            params.batch_size as usize,
            &mut whole_tx,
            None,
        );
        assert_eq!(emitted.datagrams, whole);
        assert_eq!(
            whole_tx.advertise_default().next_reliable,
            tx.advertise_default().next_reliable
        );
    }

    /// A compressing group frames one byte under its batch, for the `BatchHeader` that is
    /// counted inside it; a plain group frames to the whole batch.
    #[test]
    fn a_compressing_group_frames_one_byte_under_its_batch() {
        assert_eq!(params(2_048).frame_budget(), 2_048);
        let squeezing = |batch_size| MulticastParams {
            compression: true,
            ..params(batch_size)
        };
        assert_eq!(squeezing(2_048).frame_budget(), 2_047);
        assert_eq!(squeezing(0).frame_budget(), 0);
        #[cfg(feature = "transport-compression")]
        assert_eq!(
            MulticastParams::BATCH_HEADER_BYTES,
            crate::compression::BATCH_HEADER_BYTES
        );
    }

    /// A link that carries less than the group's batch has the group framed to it, and one that
    /// carries the whole batch, or names no budget, leaves the parameters as they are. Turned red
    /// by a budget taken when it is the larger.
    #[test]
    fn a_group_is_framed_to_the_budget_of_a_link_that_carries_less() {
        let group = params(2_048);
        assert_eq!(
            group.framed_to(Some(1_498)).map(|framed| framed.batch_size),
            Some(1_498)
        );
        assert_eq!(
            group.framed_to(Some(1_498)).map(|framed| framed.lease_ms),
            Some(group.lease_ms),
            "the rest of the group's parameters stay"
        );
        assert_eq!(group.framed_to(Some(2_048)), None);
        assert_eq!(group.framed_to(Some(9_000)), None);
        assert_eq!(group.framed_to(None), None);
    }

    /// A compressing group's frame is a batch: the `BatchHeader` in front, the payload lz4-compressed
    /// when that is smaller. What the header and the payload give back is the frame the plain group
    /// sends, on the same sequence number; a frame that does not shrink is sent raw behind a clear
    /// header, one byte longer.
    #[cfg(feature = "transport-compression")]
    #[test]
    fn a_compressing_group_sends_its_frame_as_a_batch() {
        let plain = params(2_048);
        let squeezing = MulticastParams {
            compression: true,
            ..params(2_048)
        };
        for (payload, shrinks) in [(&[0x5a; 600][..], true), (&b"v"[..], false)] {
            let mut plain_tx = MulticastTxConduits::new(mask_from_res(plain.seq_num_res));
            let plain_sent = multicast_tx_emit(put(true, payload), &mut plain_tx, &plain);
            let mut tx = MulticastTxConduits::new(mask_from_res(squeezing.seq_num_res));
            let sent = multicast_tx_emit(put(true, payload), &mut tx, &squeezing);
            assert_eq!(sent.datagrams.len(), 1);
            let wire = &sent.datagrams[0];
            let frame = &plain_sent.datagrams[0];
            assert_eq!(
                crate::compression::decompress_batch(wire, 2_048).as_deref(),
                Some(&frame[..])
            );
            let compressed = wire[0] & crate::compression::BATCH_HEADER_COMPRESSION != 0;
            assert_eq!(compressed, shrinks, "payload of {} bytes", payload.len());
            if shrinks {
                assert!(wire.len() < frame.len());
            } else {
                assert_eq!(wire.len(), frame.len() + 1);
            }
            assert_eq!(
                tx.advertise_default().next_reliable,
                plain_tx.advertise_default().next_reliable
            );
        }
    }

    /// A message that fragments does so against the budget a compressing group's header leaves,
    /// so no datagram is past the batch size, header included: the chain is the one a plain group
    /// at that budget sends, each fragment in its batch. A frame that would fit the whole batch
    /// exactly is past the budget and is fragmented too.
    #[cfg(all(feature = "transport-compression", feature = "transport-fragmentation"))]
    #[test]
    fn a_compressing_groups_fragments_fit_the_batch_with_their_header() {
        let squeezing = MulticastParams {
            compression: true,
            ..params(128)
        };
        // Bytes lz4 cannot shrink, so that a datagram is its header and its fragment.
        let noise = |len: usize| -> Vec<u8> {
            (0..len as u32)
                .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
                .collect()
        };
        let plain_at_budget = params(127);
        let mut payload = noise(1_000);
        let mut plain_tx = MulticastTxConduits::new(mask_from_res(plain_at_budget.seq_num_res));
        let chain = multicast_tx_emit(put(true, &payload), &mut plain_tx, &plain_at_budget);
        assert!(chain.datagrams.len() > 2, "the message fragments");

        let mut tx = MulticastTxConduits::new(mask_from_res(squeezing.seq_num_res));
        let sent = multicast_tx_emit(put(true, &payload), &mut tx, &squeezing);
        assert_eq!(sent.datagrams.len(), chain.datagrams.len());
        for (wire, fragment) in sent.datagrams.iter().zip(&chain.datagrams) {
            assert!(wire.len() <= 128, "a datagram of {} bytes", wire.len());
            assert_eq!(
                crate::compression::decompress_batch(wire, 128).as_deref(),
                Some(&fragment[..])
            );
        }

        // The payload whose frame is exactly the batch: sent whole by a plain group, and
        // fragmented by a compressing one, which leaves a byte for the header.
        let plain = params(128);
        let exact = (1..127)
            .find(|&len| {
                payload = noise(len);
                let mut tx = MulticastTxConduits::new(mask_from_res(plain.seq_num_res));
                let sent = multicast_tx_emit(put(true, &payload), &mut tx, &plain);
                sent.datagrams.len() == 1 && sent.datagrams[0].len() == 128
            })
            .expect("a payload whose frame is exactly the batch");
        assert_eq!(payload.len(), exact);
        let mut tx = MulticastTxConduits::new(mask_from_res(squeezing.seq_num_res));
        let sent = multicast_tx_emit(put(true, &payload), &mut tx, &squeezing);
        assert!(
            sent.datagrams.len() > 1,
            "the whole frame is past the budget"
        );
        assert!(sent.datagrams.iter().all(|wire| wire.len() <= 128));
    }
}

/// The TX of a build with no allocator, held against the heap emit it replaces: the
/// same bytes on the wire and the same walk of the SN ring, in one build that has both.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-push",
    feature = "transport-tx-lend"
))]
mod lent_emit_tests {
    use super::*;
    use crate::multicast_params::MulticastParams;
    use crate::session_init_params::TxQueueConf;
    use crate::sn::{mask_from_res, MulticastTxConduits};
    use crate::WhatAmI;

    fn params(batch_size: u16, is_qos: bool) -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::from_array([1, 2, 3, 4]),
            lease_ms: 5_000,
            join_interval_ms: 50,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size,
            is_qos,
            compression: false,
            tx_queue: TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            join_rule: crate::multicast_params::GroupJoinRule::Pico,
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        }
    }

    fn conduits(params: &MulticastParams) -> MulticastTxConduits {
        MulticastTxConduits::new(mask_from_res(params.seq_num_res))
    }

    /// The datagrams the lent emit sends for `put`, in order, and what it answered.
    fn lent(
        put: &MulticastTxPut<'_>,
        tx: &mut MulticastTxConduits,
        params: &MulticastParams,
        scratch: &mut [u8],
    ) -> (Vec<Vec<u8>>, Result<usize, MulticastTxRefused>) {
        let mut sent = Vec::new();
        let answer = multicast_tx_emit_lent(put, tx, params, scratch, &mut |datagram| {
            sent.push(datagram.to_vec());
        });
        (sent, answer)
    }

    /// For a Put that fits the batch, and (where the build fragments) for one that does
    /// not, on both channels and with and without a QoS band: the datagrams are the heap
    /// emit's byte for byte, and the ring stands where the heap emit leaves it, so the
    /// next beacon advertises the same `next_*`.
    #[test]
    fn the_lent_emit_is_the_heap_emit_byte_for_byte() {
        let mut compared = 0usize;
        for batch_size in [64u16, 2_048] {
            for payload_len in [0usize, 1, 20, 200] {
                // Past the batch a build without fragmentation sends the frame whole
                // from the heap and refuses it lent: not a pair to compare.
                let fragments = payload_len + 16 > usize::from(batch_size);
                if fragments && !cfg!(feature = "transport-fragmentation") {
                    continue;
                }
                for reliable in [true, false] {
                    for (is_qos, priority) in
                        [(false, Priority::DEFAULT), (true, Priority::RealTime)]
                    {
                        let params = params(batch_size, is_qos);
                        let payload: Vec<u8> = (0..payload_len)
                            .map(|i| (i as u8).wrapping_mul(7))
                            .collect();
                        let put = MulticastTxPut {
                            keyexpr: "demo/mc",
                            payload: &payload,
                            reliable,
                            priority,
                        };
                        let mut heap_tx = conduits(&params);
                        let item = MulticastTxItem::Push {
                            push: Box::new(
                                crate::push_build::build_push_literal("demo/mc", &payload)
                                    .expect("a literal Put builds"),
                            ),
                            reliable,
                            priority,
                        };
                        let heap = multicast_tx_emit(item, &mut heap_tx, &params).datagrams;

                        let mut lent_tx = conduits(&params);
                        let mut scratch = [0u8; 1_472];
                        let (sent, answer) = lent(&put, &mut lent_tx, &params, &mut scratch);

                        let what = alloc::format!(
                            "batch {batch_size}, {payload_len} bytes, reliable {reliable}, \
                             qos {is_qos}"
                        );
                        assert_eq!(answer, Ok(heap.len()), "{what}");
                        assert_eq!(sent, heap, "{what}");
                        assert_eq!(
                            lent_tx.mint(priority, reliable),
                            heap_tx.mint(priority, reliable),
                            "the ring stands where the heap emit leaves it: {what}"
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert!(compared >= 16, "the sweep compared {compared} cases");
    }

    /// A buffer too small to hold even a fragment's head refuses the Put and sends
    /// nothing: no truncated datagram ever reaches the wire.
    #[test]
    fn a_buffer_too_small_for_a_datagram_sends_nothing() {
        let params = params(64, false);
        let payload = [0x55u8; 200];
        let put = MulticastTxPut::literal("demo/mc", &payload);
        let mut tx = conduits(&params);
        let mut scratch = [0u8; 1];
        let (sent, answer) = lent(&put, &mut tx, &params, &mut scratch);
        assert!(answer.is_err(), "refused, got {answer:?}");
        assert!(sent.is_empty(), "nothing was sent: {sent:?}");
    }

    /// The offer seam of the heap profile is the heap emit: one call, the same datagrams.
    #[test]
    fn the_offer_seam_of_a_heap_build_is_the_heap_emit() {
        let params = params(64, false);
        let payload = [0xA5u8; 120];
        let offer = multicast_tx_offer_put_literal("demo/mc", &payload).expect("builds");
        let mut via_offer = conduits(&params);
        let mut sent = Vec::new();
        let count = multicast_tx_emit_offer(offer, &mut via_offer, &params, &mut [], &mut |d| {
            sent.push(d.to_vec())
        });
        let mut direct = conduits(&params);
        let heap = multicast_tx_emit(
            multicast_put_literal("demo/mc", &payload).expect("builds"),
            &mut direct,
            &params,
        )
        .datagrams;
        assert_eq!(count, heap.len());
        assert_eq!(sent, heap);
    }
}

/// A group's declaration written from its parts is the bytes its owned builder builds, framed as the
/// owned one is.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-push",
    feature = "codec-declare"
))]
mod group_declarations_written_from_parts {
    use super::*;
    use crate::declare_form::{GroupDeclaration, GroupKey};

    /// The bytes `body` writes.
    fn written(body: &crate::frame_encode::BodyEncoder<'_>) -> Vec<u8> {
        let mut bytes = Vec::new();
        body.write_body(&mut crate::tx_buf::TxSink::new(&mut bytes))
            .expect("written");
        bytes
    }

    /// Every kind this build has a declaration plane of.
    fn kinds() -> Vec<GroupDeclaration> {
        Vec::from([
            #[cfg(feature = "declare-subscriber")]
            GroupDeclaration::Subscriber,
            #[cfg(feature = "declare-queryable")]
            GroupDeclaration::Queryable { complete: true },
            #[cfg(feature = "declare-queryable")]
            GroupDeclaration::Queryable { complete: false },
            #[cfg(feature = "liveliness-token")]
            GroupDeclaration::Token,
        ])
    }

    /// The keys a group names: a literal, an alias with a suffix, an alias alone, and a multi-byte
    /// id.
    fn keys() -> [GroupKey<'static>; 4] {
        [
            GroupKey {
                mapping_id: 0,
                suffix: Some("demo/group/a"),
            },
            GroupKey {
                mapping_id: 7,
                suffix: Some("/**"),
            },
            GroupKey {
                mapping_id: 7,
                suffix: None,
            },
            GroupKey {
                mapping_id: 300,
                suffix: Some("/x"),
            },
        ]
    }

    /// A retraction written from its parts is `build_group_retraction`'s bytes (the
    /// `build_undeclare_*_on_wire` form, the key in its `ext_keyexpr`), counted as long as it is,
    /// and framed as a declaration. Turned red by a retraction that names its key apart from the
    /// owned one, or by one that drops the key.
    #[test]
    fn a_group_retraction_written_from_its_parts_is_its_builders_bytes() {
        let mut compared = 0usize;
        for what in kinds() {
            for key in keys() {
                let owned = crate::declare_build::build_group_retraction(what, 5, key)
                    .expect("an owned retraction");
                let expected = written(&|sink: &mut crate::tx_buf::TxSink<'_>| owned.encode(sink));
                let (bytes, size, framing) = multicast_tx_group_retraction(what, 5, key, |m| {
                    (written(m.body), m.size, m.framing)
                })
                .expect("a retraction written from its parts");
                assert_eq!(bytes, expected, "{what:?} on {key:?}");
                assert_eq!(size, expected.len());
                assert_eq!(
                    framing,
                    MulticastTxFraming::Control {
                        qos: crate::declare_ext_qos::read_declare_qos(&owned),
                    }
                );
                compared += 1;
            }
        }
        assert_eq!(compared, kinds().len() * keys().len());
    }

    /// An announcement written from its parts is `build_group_announcement`'s bytes. Turned red by a
    /// writer that announces another id, key or queryable info than the owned builder.
    #[test]
    fn a_group_announcement_written_from_its_parts_is_its_builders_bytes() {
        let mut compared = 0usize;
        for what in kinds() {
            for key in keys() {
                let owned = crate::declare_build::build_group_announcement(what, 5, key)
                    .expect("an owned announcement");
                let expected = written(&|sink: &mut crate::tx_buf::TxSink<'_>| owned.encode(sink));
                let bytes = multicast_tx_group_announcement(what, 5, key, |m| written(m.body))
                    .expect("an announcement written from its parts");
                assert_eq!(bytes, expected, "{what:?} on {key:?}");
                compared += 1;
            }
        }
        assert_eq!(compared, kinds().len() * keys().len());
    }

    /// A keyexpr the session declares to the group and its undeclaration, written from their parts
    /// by the group's one writer, are the bytes of the owned builders a heap session sends (one
    /// with a multi-byte id and key among them), counted as long as they are and framed as a
    /// declaration; a keyexpr past the protocol's bound is refused with `f` not called. Turned red
    /// by a writer arm that declares another id or key, or carries another envelope, than the
    /// owned builder.
    #[test]
    fn a_keyexpr_declared_to_the_group_is_its_builders_bytes() {
        let long = "k".repeat(300);
        let mut compared = 0usize;
        for (id, keyexpr) in [(1, "demo/k"), (300, long.as_str())] {
            let mapping_id = core::num::NonZero::new(id).expect("a declared id");
            let cases = [
                (
                    GroupDeclare::Keyexpr {
                        mapping_id,
                        keyexpr,
                    },
                    crate::declare_build::build_declare_kexpr(id, keyexpr).expect("an owned one"),
                ),
                (
                    GroupDeclare::UndeclareKeyexpr { mapping_id: id },
                    crate::declare_build::build_undeclare_kexpr(id),
                ),
            ];
            for (declaration, owned) in cases {
                let expected = written(&|sink: &mut crate::tx_buf::TxSink<'_>| owned.encode(sink));
                let (bytes, size, framing) =
                    multicast_tx_declaration(declaration, |m| (written(m.body), m.size, m.framing))
                        .expect("a declaration written from its parts");
                assert_eq!(bytes, expected, "{id} {keyexpr:?}");
                assert_eq!(size, expected.len(), "{id} {keyexpr:?}");
                assert_eq!(
                    framing,
                    MulticastTxFraming::Control {
                        qos: crate::declare_ext_qos::read_declare_qos(&owned),
                    }
                );
                compared += 1;
            }
        }
        assert_eq!(compared, 4);

        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let refused = GroupDeclare::Keyexpr {
            mapping_id: core::num::NonZero::new(5).expect("a declared id"),
            keyexpr: &past,
        };
        let mut called = false;
        assert!(multicast_tx_declaration(refused, |_| called = true).is_none());
        assert!(!called, "a refused declaration is handed to nobody");
    }

    /// A kind this build has no declaration plane of is refused as `FeatureDisabled` by the
    /// announcement and the retraction, with `f` not called, and the one send of a declaration
    /// refuses it if it is handed one all the same. Turned red by a sender that writes a kind it
    /// has no plane of, or reports its refusal as another error.
    #[cfg(not(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token"
    )))]
    #[test]
    fn a_kind_without_its_plane_is_refused_before_it_is_written() {
        use crate::send_wire_error::SendWireError;
        let missing = Vec::from([
            #[cfg(not(feature = "declare-subscriber"))]
            GroupDeclaration::Subscriber,
            #[cfg(not(feature = "declare-queryable"))]
            GroupDeclaration::Queryable { complete: true },
            #[cfg(not(feature = "liveliness-token"))]
            GroupDeclaration::Token,
        ]);
        assert!(!missing.is_empty(), "this build lacks one plane at least");
        let named = crate::lent_control::NamedKeyexpr::new(
            0,
            "demo/k",
            crate::limits::MaxKeyexprBytesHeld::default(),
        )
        .expect("a named key");
        for what in missing {
            for key in keys() {
                let mut called = false;
                assert_eq!(
                    multicast_tx_group_announcement(what, 5, key, |_| called = true).err(),
                    Some(SendWireError::FeatureDisabled),
                    "{what:?} on {key:?}"
                );
                assert_eq!(
                    multicast_tx_group_retraction(what, 5, key, |_| called = true).err(),
                    Some(SendWireError::FeatureDisabled),
                    "{what:?} on {key:?}"
                );
                assert!(!called, "a refused kind is handed to nobody");
            }
            let mut called = false;
            assert!(multicast_tx_declaration(
                GroupDeclare::Announcement {
                    what,
                    id: 5,
                    key: keys()[0],
                },
                |_| called = true
            )
            .is_none());
            assert!(multicast_tx_declaration(
                GroupDeclare::Retraction {
                    what,
                    id: 5,
                    key: &named,
                },
                |_| called = true
            )
            .is_none());
            assert!(!called, "the send refuses a kind it has no writer arm for");
        }
    }

    /// The answer to a member's interest in tokens, written from the borrowed reply, is the bytes
    /// of the owned reply a backing that queues owned items builds, counted as long as it is and
    /// framed as that one is; a keyexpr past the protocol's bound is refused with `f` not called.
    /// Turned red by a writer that answers with another header, id or key than the owned reply, a
    /// size that is not its length, or a framing that reads another QoS than the owned reply's.
    #[cfg(feature = "liveliness-token")]
    #[test]
    fn a_token_reply_written_from_the_borrowed_reply_is_the_owned_replys_bytes() {
        let long = "k".repeat(300);
        let cases: [(u64, &str, u64); 3] = [
            (0, "demo/token", 0),
            (9, "demo/**", 42),
            (300, long.as_str(), 70_000),
        ];
        for (token_id, keyexpr, interest_id) in cases {
            let owned =
                crate::declare::local_token::build_token_reply(token_id, keyexpr, interest_id)
                    .and_then(|reply| {
                        reply.try_into_owned_in::<crate::transport_profile::TransportStorage>()
                    })
                    .expect("an owned reply");
            let expected = written(&|sink: &mut crate::tx_buf::TxSink<'_>| owned.encode(sink));
            let (bytes, size, framing) =
                multicast_tx_token_reply(token_id, keyexpr, interest_id, |m| {
                    (written(m.body), m.size, m.framing)
                })
                .expect("a reply written from the borrowed one");
            assert_eq!(bytes, expected, "token {token_id} on {keyexpr}");
            assert_eq!(size, expected.len());
            assert_eq!(
                framing,
                MulticastTxFraming::Control {
                    qos: crate::declare_ext_qos::read_declare_qos(&owned),
                }
            );
        }
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let mut called = false;
        assert!(multicast_tx_token_reply(1, &past, 2, |_| called = true).is_none());
        assert!(!called, "a refused reply is handed to nobody");
    }

    /// Every answer to an interest this build writes from its parts: a final, a keyexpr (one with
    /// a multi-byte id and key), and with their planes a subscriber, a queryable of each
    /// completeness and an aggregate subscriber's retraction.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn answers(long: &str) -> Vec<DeclarationReply<'_>> {
        let key = core::num::NonZero::new(300).expect("a declared id");
        Vec::from([
            DeclarationReply::Final { interest_id: 42 },
            DeclarationReply::Keyexpr {
                interest_id: 42,
                mapping_id: key,
                keyexpr: "demo/k",
            },
            DeclarationReply::Keyexpr {
                interest_id: 70_000,
                mapping_id: key,
                keyexpr: long,
            },
            #[cfg(feature = "declare-subscriber")]
            DeclarationReply::Subscriber {
                interest_id: 42,
                subscriber_id: 9,
                keyexpr: "demo/s",
            },
            #[cfg(feature = "declare-queryable")]
            DeclarationReply::Queryable {
                interest_id: 42,
                queryable_id: 9,
                keyexpr: "demo/q",
                complete: true,
            },
            #[cfg(feature = "declare-queryable")]
            DeclarationReply::Queryable {
                interest_id: 42,
                queryable_id: 9,
                keyexpr: "demo/q",
                complete: false,
            },
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            DeclarationReply::UndeclareSubscriber { subscriber_id: 9 },
        ])
    }

    /// An answer to an interest written from its parts is the bytes of the owned `Declare` a
    /// backing that queues owned items builds, counted as long as it is, and framed and tallied as
    /// that one is; a keyexpr past the protocol's bound is refused with `f` not called, as its owned
    /// form is never built. Turned red by a writer of a kind that answers with another header, id,
    /// key or info than its owned builder (`LentDeclaration`'s writer), a size that is not its
    /// length, or a framing or a tally that reads another QoS than the owned reply's.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    #[test]
    fn an_answer_written_from_its_parts_is_the_owned_replys_bytes() {
        let long = "k".repeat(300);
        let mut compared = 0usize;
        for reply in answers(&long) {
            let owned = reply.owned().expect("an owned reply");
            let expected = written(&|sink: &mut crate::tx_buf::TxSink<'_>| owned.encode(sink));
            let (bytes, size, framing) =
                multicast_tx_declaration_reply(reply, |m| (written(m.body), m.size, m.framing))
                    .expect("an answer written from its parts");
            assert_eq!(bytes, expected, "{reply:?}");
            assert_eq!(size, expected.len(), "{reply:?}");
            assert_eq!(
                framing,
                MulticastTxFraming::Control {
                    qos: crate::declare_ext_qos::read_declare_qos(&owned),
                },
                "{reply:?}"
            );
            #[cfg(feature = "transport-stats")]
            {
                let tally = multicast_tx_declaration_reply(reply, |m| m.tally).expect("an answer");
                let of_item = MulticastTxTally::of(&MulticastTxItem::DeclareReply {
                    declare: alloc::boxed::Box::new(owned.clone()),
                });
                assert_eq!(
                    (tally.priority(), *tally.class()),
                    (of_item.priority(), *of_item.class()),
                    "{reply:?}"
                );
            }
            compared += 1;
        }
        assert_eq!(compared, answers(&long).len());

        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let refused = DeclarationReply::Keyexpr {
            interest_id: 42,
            mapping_id: core::num::NonZero::new(5).expect("a declared id"),
            keyexpr: &past,
        };
        assert!(refused.owned().is_none(), "the owned form refuses it too");
        let mut called = false;
        assert!(multicast_tx_declaration_reply(refused, |_| called = true).is_none());
        assert!(!called, "a refused answer is handed to nobody");
    }

    /// A declaration written from its parts is counted as the owned one is, a control message of
    /// the declare kind on the band of its own QoS with no payload; so is the answer to a member's
    /// interest in tokens, and an interest is one of the interest kind on the default band. Turned
    /// red by a lent control message counted as another kind or on another band.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn a_control_message_written_from_its_parts_is_counted_by_its_kind() {
        use crate::stats::{MessageLabel, NetworkStatsClass};
        let declare = NetworkStatsClass::control(MessageLabel::Declare);
        let mut compared = 0usize;
        for what in kinds() {
            for key in keys() {
                let owned = crate::declare_build::build_group_announcement(what, 5, key)
                    .expect("an owned announcement");
                let tally = multicast_tx_group_announcement(what, 5, key, |m| m.tally)
                    .expect("an announcement written from its parts");
                assert_eq!(
                    (tally.priority(), *tally.class()),
                    (
                        crate::declare_ext_qos::read_declare_qos(&owned).priority(),
                        declare
                    ),
                    "{what:?} on {key:?}"
                );
                compared += 1;
            }
        }
        assert_eq!(compared, kinds().len() * keys().len());

        let interest = crate::lent_control::interest_final(9);
        let tally = multicast_tx_interest(&interest, |m| m.tally).expect("an interest");
        assert_eq!(
            (tally.priority(), *tally.class()),
            (
                Priority::DEFAULT,
                NetworkStatsClass::control(MessageLabel::Interest)
            )
        );

        #[cfg(feature = "liveliness-token")]
        {
            let tally =
                multicast_tx_token_reply(9, "demo/token", 42, |m| m.tally).expect("a reply");
            assert_eq!(
                (tally.priority(), *tally.class()),
                (Priority::DEFAULT, declare)
            );
        }
    }
}

/// A group's publication written from its parts is the bytes of the owned Push the group would
/// have built for it, named as the group's publish names its key.
#[cfg(all(test, feature = "alloc", feature = "codec-push"))]
mod group_publications_written_from_parts {
    use super::*;
    use crate::metadata::PushMetadata;
    use crate::push_build;
    use crate::sample::SampleKind;

    /// The bytes `body` writes.
    fn written(body: &crate::frame_encode::BodyEncoder<'_>) -> Vec<u8> {
        let mut bytes = Vec::new();
        body.write_body(&mut crate::tx_buf::TxSink::new(&mut bytes))
            .expect("written");
        bytes
    }

    /// The publication written from `(mapping_id, suffix)`, as the group's publish writes it.
    fn lent(
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        kind: SampleKind,
        meta: &PushMetadata,
    ) -> Vec<u8> {
        multicast_tx_publication(
            crate::declare_form::GroupKey { mapping_id, suffix },
            kind,
            b"value",
            meta,
            true,
            Priority::DEFAULT,
            |message| {
                let bytes = written(message.body);
                // Worked out from the parts where no body field rides, counted by the writer
                // where one does: either way the bytes the frame carries.
                assert_eq!(message.size, bytes.len(), "the size the push is asked with");
                bytes
            },
        )
        .expect("written from its parts")
    }

    /// A literal key, named `(0, Some(keyexpr))` as the group's publish names it, and an aliased
    /// one, each a Put and a Del, plain and with metadata, are the owned builders' bytes, and the
    /// size each is pushed with is its length. Turned red by a literal named another way than the
    /// owned literal Push names it, or by a size worked out from the parts that is not the bytes
    /// written (`lent_push::publication_len`).
    #[test]
    fn a_group_publication_written_from_its_parts_is_its_builders_bytes() {
        #[cfg_attr(not(feature = "pubsub-qos"), allow(unused_mut))]
        let mut metas = alloc::vec![
            PushMetadata::default(),
            PushMetadata {
                attachment: Some(&[1, 2, 3]),
                ..PushMetadata::default()
            },
        ];
        #[cfg(feature = "pubsub-qos")]
        metas.push(PushMetadata {
            qos: Some(
                crate::sample::QosLevel::DEFAULT
                    .with_congestion(crate::qos::CongestionControl::Drop),
            ),
            ..PushMetadata::default()
        });
        let mut compared = 0usize;
        for meta in &metas {
            let literal_put =
                push_build::build_push_literal_with_meta("demo/group", b"value", meta)
                    .expect("put");
            let literal_del =
                push_build::build_push_del_literal_with_meta("demo/group", meta).expect("del");
            let aliased_put =
                push_build::build_push_aliased_with_meta(7, Some("/x"), b"value", meta)
                    .expect("aliased put");
            let aliased_del = push_build::build_push_del_aliased_with_meta(7, Some("/x"), meta)
                .expect("aliased del");
            let owned =
                |push: &crate::wire::PushOwned| written(&crate::frame_encode::push_body(push));
            assert_eq!(
                lent(0, Some("demo/group"), SampleKind::Put, meta),
                owned(&literal_put)
            );
            assert_eq!(
                lent(0, Some("demo/group"), SampleKind::Del, meta),
                owned(&literal_del)
            );
            assert_eq!(
                lent(7, Some("/x"), SampleKind::Put, meta),
                owned(&aliased_put)
            );
            assert_eq!(
                lent(7, Some("/x"), SampleKind::Del, meta),
                owned(&aliased_del)
            );
            compared += 4;
        }
        assert_eq!(compared, metas.len() * 4);
    }

    /// The band and the class a tally holds.
    #[cfg(feature = "transport-stats")]
    fn read(tally: &MulticastTxTally) -> (Priority, crate::stats::NetworkStatsClass) {
        (tally.priority(), *tally.class())
    }

    /// What the publication written from `(mapping_id, suffix)` on the band `DataHigh` is counted
    /// as.
    #[cfg(feature = "transport-stats")]
    fn lent_tally(
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        kind: SampleKind,
        meta: &PushMetadata<'_>,
    ) -> (Priority, crate::stats::NetworkStatsClass) {
        multicast_tx_publication(
            crate::declare_form::GroupKey { mapping_id, suffix },
            kind,
            b"value",
            meta,
            true,
            Priority::DataHigh,
            |message| read(&message.tally),
        )
        .expect("written from its parts")
    }

    /// What the owned `push` queued on the band `DataHigh` is counted as.
    #[cfg(feature = "transport-stats")]
    fn owned_tally(push: crate::wire::PushOwned) -> (Priority, crate::stats::NetworkStatsClass) {
        read(&MulticastTxTally::of(&MulticastTxItem::Push {
            push: Box::new(push),
            reliable: true,
            priority: Priority::DataHigh,
        }))
    }

    /// A publication written from its parts is counted as the owned Push of the same parts is: on
    /// the band its publisher chose, by its kind, the space of its key, and its payload with its
    /// attachment, a Del by its attachment alone. Turned red by a lent class read off other parts
    /// than the owned one's: a Del sized by its value, an attachment left out, an admin key read
    /// as a user one.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn a_group_publication_written_from_its_parts_is_counted_as_its_owned_push() {
        use crate::stats::{MessageLabel, NetworkStatsClass, StatMessage, StatSpace};
        let attached = PushMetadata {
            attachment: Some(&[1, 2, 3]),
            ..PushMetadata::default()
        };
        let plain = PushMetadata::default();
        let mut compared = 0usize;
        for meta in [&plain, &attached] {
            for keyexpr in ["demo/group", "@/group"] {
                let put =
                    push_build::build_push_literal_with_meta(keyexpr, b"value", meta).expect("put");
                let del = push_build::build_push_del_literal_with_meta(keyexpr, meta).expect("del");
                assert_eq!(
                    lent_tally(0, Some(keyexpr), SampleKind::Put, meta),
                    owned_tally(put)
                );
                assert_eq!(
                    lent_tally(0, Some(keyexpr), SampleKind::Del, meta),
                    owned_tally(del)
                );
                compared += 2;
            }
            let put = push_build::build_push_aliased_with_meta(7, Some("/x"), b"value", meta)
                .expect("aliased put");
            let del = push_build::build_push_del_aliased_with_meta(7, Some("/x"), meta)
                .expect("aliased del");
            assert_eq!(
                lent_tally(7, Some("/x"), SampleKind::Put, meta),
                owned_tally(put)
            );
            assert_eq!(
                lent_tally(7, Some("/x"), SampleKind::Del, meta),
                owned_tally(del)
            );
            compared += 2;
        }
        assert_eq!(compared, 12);
        // The cells themselves, so that a rule both readings got wrong alike is caught too: the
        // attachment counts where the build writes it.
        let attachment = if cfg!(feature = "pubsub-attachment") {
            3
        } else {
            0
        };
        assert_eq!(
            lent_tally(0, Some("@/group"), SampleKind::Put, &attached),
            (
                Priority::DataHigh,
                NetworkStatsClass::net(
                    MessageLabel::Put,
                    StatMessage::Put,
                    StatSpace::Admin,
                    "value".len() + attachment
                )
            )
        );
        assert_eq!(
            lent_tally(7, Some("/x"), SampleKind::Del, &attached),
            (
                Priority::DataHigh,
                NetworkStatsClass::net(
                    MessageLabel::Del,
                    StatMessage::Del,
                    StatSpace::User,
                    attachment
                )
            )
        );
    }
}

/// A get written from its parts is counted as the owned `Request` of the same parts is.
#[cfg(all(
    test,
    feature = "transport-stats",
    feature = "codec-push",
    feature = "codec-request"
))]
mod lent_get_tallies {
    use super::*;
    use crate::query_parts::{GetParts, QueryParts};
    use crate::reply_stage::EncodingParts;
    use crate::wire_key::WireKey;

    /// Every key form, a get with no value, with a value under the zero encoding and under one
    /// with a schema, with and without an attachment, on two bands: the lent tally is the owned
    /// `Request`'s, a query counted by its value's payload and its attachment. Turned red by a
    /// value counted with its encoding, an attachment left out, a key read into another space, or
    /// a band other than the query's own.
    #[test]
    fn a_get_written_from_its_parts_is_counted_as_its_owned_request() {
        use crate::stats::{MessageLabel, NetworkStatsClass, StatMessage, StatSpace};
        let keys = [
            WireKey::literal("demo/**").expect("a literal"),
            WireKey::literal("@/demo").expect("a literal"),
            WireKey::from_parts(300, Some("/tail")).expect("an id and a suffix"),
        ];
        let values: [Option<(EncodingParts<'_>, &[u8])>; 3] = [
            None,
            Some((
                EncodingParts {
                    packed_id: 0,
                    schema: None,
                },
                b"payload",
            )),
            Some((
                EncodingParts {
                    packed_id: 0x0B,
                    schema: Some(b"json"),
                },
                b"{}",
            )),
        ];
        let attachments: [&[u8]; 2] = [b"", b"attached"];
        let bands = [
            crate::sample::QosLevel::DEFAULT,
            crate::declare_ext_qos::QOS_DECLARE,
        ];
        let tally_of = |parts: GetParts<'_>| {
            let writer = crate::lent_request::RequestWriter::new(parts);
            multicast_tx_request(&writer, parts.query.qos, |m| {
                (m.tally.priority(), *m.tally.class())
            })
            .expect("written from its parts")
        };
        let mut compared = 0usize;
        for key in keys {
            for value in values {
                for attachment in attachments {
                    for qos in bands {
                        let parts = GetParts {
                            rid: 7,
                            key,
                            query: QueryParts {
                                value,
                                attachment,
                                qos,
                                ..QueryParts::PLAIN
                            },
                        };
                        let owned = MulticastTxTally::of(&MulticastTxItem::Request {
                            request: Box::new(parts.owned_request().expect("built")),
                        });
                        assert_eq!(
                            tally_of(parts),
                            (owned.priority(), *owned.class()),
                            "{parts:?}"
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 3 * 3 * 2 * 2);
        // The cell itself, so that a rule both readings got wrong alike is caught too: the value
        // and the attachment count where the build writes them.
        let value = if cfg!(feature = "query-value") {
            "payload".len()
        } else {
            0
        };
        let attachment = if cfg!(feature = "query-attachment") {
            "attached".len()
        } else {
            0
        };
        let admin = GetParts {
            rid: 7,
            key: WireKey::literal("@/demo").expect("a literal"),
            query: QueryParts {
                value: values[1],
                attachment: b"attached",
                ..QueryParts::PLAIN
            },
        };
        assert_eq!(
            tally_of(admin),
            (
                crate::sample::QosLevel::DEFAULT.priority(),
                NetworkStatsClass::net(
                    MessageLabel::Query,
                    StatMessage::Query,
                    StatSpace::Admin,
                    value + attachment
                )
            )
        );
    }
}

/// A reply a group's dispatch stages is counted as its owned record is, whichever form it is
/// handed in.
#[cfg(all(test, feature = "transport-stats", feature = "codec-response"))]
mod reply_tallies {
    use super::*;
    use crate::qos::CongestionControl;
    use crate::reply_stage::{PartsBody, PartsKind, ReplyParts};
    use crate::sample::QosLevel;
    use crate::stats::{MessageLabel, NetworkStatsClass, StatMessage, StatSpace};

    /// The band and the class a tally holds.
    fn read(tally: &MulticastTxTally) -> (Priority, NetworkStatsClass) {
        (tally.priority(), *tally.class())
    }

    /// What the owned `Response` the parts build is counted as, queued as the item a backing
    /// that keeps owned replies queues.
    fn owned(parts: &ReplyParts<'_>) -> (Priority, NetworkStatsClass) {
        let response = crate::query::QueryReply::from_parts(parts)
            .into_response()
            .expect("the owned reply");
        read(&MulticastTxTally::of(&MulticastTxItem::Response {
            response: Box::new(response),
        }))
    }

    /// A reply's parts: of `body` with `attachment`, stamped with `keyexpr`, on the band
    /// `DataHigh`.
    fn parts<'a>(
        keyexpr: &'a str,
        body: PartsBody<'a>,
        attachment: Option<&'a [u8]>,
    ) -> ReplyParts<'a> {
        ReplyParts::new(
            9,
            keyexpr,
            Some((&[1, 2, 3, 4], 5)),
            QosLevel::from_parts(Priority::DataHigh, CongestionControl::Block, false),
            PartsKind::Reply {
                body,
                encoding: None,
                timestamp: None,
                attachment,
                source_info: None,
            },
        )
    }

    /// A reply written from its parts is counted as the owned `Response` the same parts build: a
    /// Put by its payload and attachment, a Del by its attachment, each in its key's space and on
    /// its own band; and a reply handed as its owned record is counted as the item it copies to.
    /// Turned red by a lent reply counted by other bytes, in another space or on another band than
    /// the owned one, or a lent record whose tally is not its item's.
    #[test]
    fn a_reply_written_from_its_parts_is_counted_as_its_owned_response() {
        let mut compared = 0usize;
        for keyexpr in ["demo/a", "@/a"] {
            for body in [PartsBody::Put(b"answer"), PartsBody::Del] {
                for attachment in [None, Some(&b"att"[..])] {
                    let parts = parts(keyexpr, body, attachment);
                    let expected = owned(&parts);
                    assert_eq!(
                        read(&MulticastTxTally::of_reply_parts(&parts)),
                        expected,
                        "{keyexpr}"
                    );
                    let response = crate::query::QueryReply::from_parts(&parts)
                        .into_response()
                        .expect("the owned reply");
                    let lent = MulticastTxReply::Response(&response);
                    assert_eq!(
                        read(&lent.tally()),
                        read(&MulticastTxTally::of(&lent.to_item()))
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 2 * 2 * 2);
        // The cell itself, so that a rule both readings got wrong alike is caught too.
        let attachment = if cfg!(feature = "pubsub-attachment") {
            3
        } else {
            0
        };
        assert_eq!(
            read(&MulticastTxTally::of_reply_parts(&parts(
                "@/a",
                PartsBody::Put(b"answer"),
                Some(&b"att"[..])
            ))),
            (
                Priority::DataHigh,
                NetworkStatsClass::net(
                    MessageLabel::Reply,
                    StatMessage::Reply,
                    StatSpace::Admin,
                    "answer".len() + attachment
                )
            )
        );
    }

    /// The answer to a member's interest, handed as its owned record, is counted as the item it
    /// copies to: a control message of the declare kind. Turned red by a lent record whose tally
    /// is not its item's.
    #[cfg(feature = "liveliness-token")]
    #[test]
    fn a_declare_reply_handed_as_its_record_is_counted_as_its_item() {
        let declare = crate::declare_build::build_declare_final_reply(7);
        let lent = MulticastTxReply::DeclareReply(&declare);
        assert_eq!(
            read(&lent.tally()),
            read(&MulticastTxTally::of(&lent.to_item()))
        );
        assert_eq!(
            *lent.tally().class(),
            NetworkStatsClass::control(MessageLabel::Declare)
        );
    }
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Application-layer reply registry — routes decoded
//! `NetworkMessage::Response(Reply|Err)` and
//! `NetworkMessage::ResponseFinal` records to per-rid callbacks
//! registered by `z_get`-side callers.
//!
//! Z_get-side mirror of the [`QueryableRegistry`](crate::query::QueryableRegistry)
//! on the responder side. The producer/consumer split:
//!
//! | Side    | Outbound                    | Inbound dispatch         |
//! |---------|-----------------------------|--------------------------|
//! | z_get   | `Request(Query)`            | [`ReplyRegistry`]        |
//! | qable   | `Response(Reply\|Err)` + Final | `QueryableRegistry`   |
//!
//! Both registries follow the same scoping rule (literal keyexpr
//! match in zenoh-pico's "many Reply + exactly one Final per Query"
//! semantics) and reuse the shared peer-alias resolution against the
//! [`SubscriberRegistry`](crate::pubsub::SubscriberRegistry)'s
//! `peer_keyexpr_table` so a `DeclKexpr` absorbed by the subscriber
//! path informs reply-keyexpr resolution too — no dual-write
//! bookkeeping, no Arc-shared state.
//!
//! ## Scope (R121j-6)
//!
//! - `register(rid, on_reply, on_final)` records a pending z_get.
//!   The `on_reply` callback fires once per inbound
//!   `Response(Reply|Err)` whose `request_id == rid`; the `on_final`
//!   callback fires once when the matching `ResponseFinal` arrives,
//!   at which point the pending entry is auto-unregistered (mirrors
//!   zenoh-pico's `_z_reply_handler` lifetime: terminal Final closes
//!   the channel and drops the slot).
//! - Reply-arm dispatch is body-agnostic: a `Response.body` of
//!   `CodecZenohReply` with inner `MsgPut` surfaces as
//!   `InboundReplyBody::Put` carrying the payload bytes; inner
//!   `MsgDel` surfaces as `InboundReplyBody::Del`. The
//!   `CodecZenohErr` arm surfaces as `InboundReplyBody::Err` with
//!   the optional encoding tuple + payload bytes.
//! - Unknown rids are dropped silently — application code must
//!   register a pending entry BEFORE issuing the outbound
//!   `Request(Query)`, otherwise the inbound reply chain is
//!   indistinguishable from a stray reply for a cancelled z_get.
//! - Manual `unregister(rid)` is supported for the application-
//!   cancel case (e.g. the z_get caller drops out of scope before
//!   the Final arrives). Idempotent — calling on a rid not present
//!   returns `false` without panicking.
//!
//! ## Why a separate registry and not a method on `QueryableRegistry`
//!
//! - **Direction asymmetry**: the queryable side is "I serve; here
//!   are replies" — produces outbound records into a buffer the
//!   runtime drains. The z_get side is "I request; tell me when a
//!   reply / final arrives" — consumes inbound records and routes to
//!   a registered callback. The shape of the registered callback is
//!   different in each direction (Responder borrow on serve, simple
//!   `&InboundReply` on consume), so combining them would force a
//!   placeholder borrow on the consume path.
//! - **State asymmetry**: queryable lives forever (registered at
//!   session open, fires on every matching inbound Query). Pending
//!   z_get is rid-scoped (registered before the outbound Query,
//!   auto-removed on Final). Mixing the two state machines invites
//!   accidental cross-cancellation bugs.
//! - **Future evolution**: timeout / cancellation / consolidation
//!   knobs land naturally on a dedicated pending table; bolting them
//!   onto QueryableRegistry would force every queryable to carry
//!   z_get-specific state.
//!
//! ## Threading
//!
//! `!Sync` by construction (mirror of `QueryableRegistry`). Cross-
//! task sharing wraps in `Arc<Mutex<…>>` /
//! `Arc<tokio::sync::Mutex<…>>` — the integration site (wz-ap-demo)
//! drives the registry from a single observer closure so no Mutex is
//! needed there.

// no_std module-body alloc prelude (mirrors wz-session-core::pubsub):
// `String` / `Vec` back the always-compiled InboundReply + Pending
// surface. R311gb-3c — `Box` is no longer imported at module level: the
// per-pending `(on_reply, on_final)` closures migrated from
// `Box<dyn FnMut>` (`ReplyCallback` / `FinalCallback`) to the generic
// `Pending<C: ReplySink>` sink seam, so production code no longer
// heap-boxes a callback here (`BoxedReplySink` owns that, in
// `reply_sink`). The test module imports `Box` itself.
// R311gb (Track 2) — `String` / `Vec` / `ToString` back the `alloc`-gated
// owned retention form (`InboundReply` / `InboundReplyBody` +
// `from_record`); the no-alloc control plane stores only `Pending` rows in a
// `BoundedVec` and fires through the borrowed `ReplyRef` record, so the
// owned-collection imports are `alloc`-gated.
// Not every build reads a held chain here: the arms that do are gated on the body codecs.
#[cfg(feature = "storage-profile")]
#[allow(unused_imports)]
use crate::held_list::HeldList;
#[cfg(feature = "alloc")]
use alloc::string::String;
#[cfg(feature = "alloc")]
use alloc::string::ToString;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

// R311y739 — the wire-dispatch methods now take `impl Into<MappingSpaces>`
// rather than a bare peer table, so this file's own code no longer names
// `HashMap`. The suites below still build one to stand in for the peer's space
// and import it themselves: each test module carries its own feature gate, so a
// file-level import would go unused in every subset that compiles the lib but
// not that suite.

// R311gb (Track 2) — bounded backing + the capacity SSOT for the no-alloc
// pending table.
use crate::bounded::{BoundedVec, Profile, SeqsGrow, Storage};
use crate::caps;
use crate::key_gate::KeyGate;
use crate::registry_error::RegisterError;
use crate::reply_acceptance::{ReplyAcceptance, ReplyAcceptanceStored};

// R311dy — `wz_codecs::{reply, response}` live in the `codec-response`
// codec_group, so the wire-dispatch imports + the local
// `resolve_wireexpr` helper that consume them gate on `codec-response`
// (`response_final` on `codec-response-final`). Unlike the queryable
// registry, `ReplyRegistry` stays always-compiled: its loopback
// delivery (`deliver_local_reply` / `deliver_local_final`) + timeout
// sweep (`sweep_timed_out`) are codec-agnostic and keep the `Pending`
// fields alive, mirroring `SubscriberRegistry` (whose `local_publish`
// loopback is likewise codec-free).
// `ReplyOwnedVariant` is named only by the `pubsub-put` / `pubsub-delete`
// Put / Del body arms inside `dispatch_response`; with neither arm the
// inner match collapses to the `_ => return` default, so the import gate
// requires `codec-response` AND at least one body-arm feature.
// R311fm — `query-reply` joins the gate: the z_get consumer's reply-body
// decode plane needs `ReplyOwnedVariant` to project a `Response(Reply)`
// Put / Del body into `InboundReplyBody`, independent of the pub/sub
// publisher markers. `query-reply` implies `codec-response`, so the
// outer `codec-response` requirement holds in every arm of the `any`.
#[cfg(all(feature = "codec-response", feature = "alloc"))]
use crate::wireexpr_resolve::resolve_wireexpr_in;
// R311y739 — the two-space PAIR: the `dispatch_messages` and record dispatch signatures name it,
// while only the `Response` arm inside them resolves and so carries `codec-response`.
#[cfg(all(feature = "codec-response-final", feature = "alloc"))]
use crate::transport_profile::owned::ResponseFinalOwned;
#[cfg(all(feature = "codec-response", feature = "alloc"))]
use crate::wire::{ResponseOwned, ResponseOwnedVariant};
// Named by the heap profile's dispatches and by the record dispatch of a build that reads a reply.
#[cfg(any(
    feature = "alloc",
    all(
        feature = "storage-profile",
        any(
            feature = "codec-response",
            all(feature = "codec-frame", feature = "codec-response-final")
        )
    )
))]
use crate::wireexpr_resolve::MappingSpaces;
#[cfg(all(
    feature = "codec-response",
    feature = "alloc",
    any(
        feature = "pubsub-put",
        feature = "pubsub-delete",
        feature = "query-reply"
    )
))]
use wz_codecs::reply::ReplyOwnedVariant;

// R307 — `query-queryable` gates the producer-side `QueryReply` enum
// because it lives in `crate::query`, which is gated on the same
// feature. The wire-receive path inside this module does not need
// these types — only the loopback bridge (`impl From<QueryReply> for
// InboundReply`) and the `deliver_local_*` helpers below do. A
// `query-reply` consumer that wires no in-process queryable still
// gets the wire-side `Response` dispatch path with the loopback
// bridge elided.
#[cfg(feature = "alloc")]
use crate::network_message::NetworkMessage;
#[cfg(all(feature = "query-queryable", feature = "alloc"))]
use crate::query::{QueryReply, ReplyBody};
// R311gb (Track 2) — the model-B reply seam. `ReplySink` (the bound on
// the generic `ReplyRegistry<C>` pending store) + `ReplyRef` (the
// record the no-heap `dispatch_borrowed` / `fire_replies_for`
// pass) are unconditional (no_std-safe in
// `reply_sink`). `ReplyKind` is read only by the `alloc` owned-retention
// `InboundReply` impl, and `BoxedReplySink` is the AP closure adapter, so
// those two carry the `alloc` gate.
#[cfg(feature = "alloc")]
use crate::reply_sink::{BoxedReplySink, ConsolidatingSink, ReplyKind};
use crate::reply_sink::{ReplyRef, ReplySink};

/// Body arm of an inbound reply record. Mirrors the producer-side
/// `QueryReply` enum but inverted for
/// the consumer perspective: the application registered an
/// `on_reply` callback and now reads the decoded body, instead of
/// pushing one into an outbound buffer.
///
/// `Put.payload` clones the decoded `MsgPut.payload` so the
/// application can outlive the inbound dispatch borrow. Future
/// rounds may add a zero-copy `Borrowed` variant when the runtime
/// guarantees a per-iteration arena lifetime; for the AP MVP the
/// owned form keeps the call-site straightforward.
// R311gb (Track 2) — owned reply body (`Vec<u8>` / `String`), the AP
// retention form; `alloc`-gated.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboundReplyBody {
    /// Successful data reply — `MsgPut` inner body. Payload bytes
    /// flow through verbatim. The `attachment` + `encoding` side-bands on
    /// the MsgPut envelope are surfaced (A8b — the receive twin of the A8a
    /// emit seam).
    ///
    /// R311y321 — the `timestamp` side-band is surfaced too. The prior text
    /// here read "still not surfaced (the aligner orders by the metadata in
    /// the attachment, not a reply ts)": true of the aligner, but it was a
    /// statement about ONE consumer standing in for the field's whole
    /// contract. wz already EMITS a reply timestamp (`gated_reply_timestamp`,
    /// response_build.rs), so dropping it on receive made `pubsub-timestamp`
    /// send-only on the reply leg while the push leg carried both directions.
    Put {
        /// The reply value bytes. A reply off the wire holds a range of the frame
        /// it arrived in (see [`RxBytes`](crate::link::RxBytes)), as a received
        /// [`Sample`](crate::sample::Sample) does, so keeping the reply keeps that
        /// storage; reads go through `Deref` to `[u8]`.
        payload: crate::link::RxBytes,
        /// The inner-`MsgPut` body attachment (push-body ext id 0x03) the
        /// reply carried, if any — the side-band a storage aligner reads
        /// its `AlignmentReply` off. `None` when the reply had no
        /// attachment or `pubsub-attachment` is off (the decode is gated,
        /// mirroring the wire policy so a loopback reply matches a wire one).
        /// Held as [`payload`](Self::Put::payload) is: a reply off the wire holds
        /// a range of the frame it arrived in.
        attachment: Option<crate::link::RxBytes>,
        /// The inner-`MsgPut` value encoding (E-flag), mirroring the Err
        /// encoding shape (`packed_id`, `schema`). `None` when the reply
        /// carried no encoding or `pubsub-encoding` is off. What a querier
        /// reconstructs the aligner's `RetrievedValue.encoding` from.
        encoding: Option<(u32, Option<Vec<u8>>)>,
        /// R311y78 — the source identity `(zid, eid, sn)` the Put reply carried
        /// on its inner-body source_info ext (id 0x01), or `None` when the
        /// reply had no source_info or `reply-source-info` is off (the decode
        /// is gated, mirroring the producer emit seam). What an
        /// advanced-recovery subscriber re-keys / reorders a recovered
        /// (retransmitted) sample by.
        source_info: Option<crate::sample::SourceInfo>,
        /// R311y321 — the inline `MsgPut` timestamp (T-flag `_Z_FLAG_Z_P_T`),
        /// or `None` when the reply carried none or `pubsub-timestamp` is off
        /// (the decode is gated, mirroring the reply emit seam). What a
        /// `Latest` / `Monotonic` consolidating querier orders versions by, and
        /// what a `History::All` storage stamps each replied version with.
        timestamp: Option<crate::sample::TimestampHint>,
    },
    /// Delete-keyexpr reply — `MsgDel` inner body. Carries no payload bytes
    /// (the wire-form `MsgDel` body has only a header + optional timestamp +
    /// ext chain). R311y81 — `source_info` mirrors the Put arm: source_info
    /// lives in the shared push-body `_commons` and is emitted on a Del body
    /// too (zenoh-pico `_z_push_body_encode`), so a recovered Del sample
    /// re-keys identically.
    Del {
        /// R311y769 — the inner-`MsgDel` body attachment the reply carried, or
        /// `None` when it had none or `pubsub-attachment` is off (the decode is
        /// gated, mirroring the emit seam). Read from ext id **`0x02`**, the
        /// Del body's own id, NOT the Put arm's `0x03`
        /// (zenoh `zenoh-protocol/src/zenoh/del.rs:60` vs `put.rs:78`).
        ///
        /// Before this the arm had no slot at all, so `attachment()` answered
        /// `None` for every Del reply whatever the wire carried — the receive
        /// half of the same gap the emit side had.
        attachment: Option<crate::link::RxBytes>,
        /// The source identity `(zid, eid, sn)` the Del reply carried on its
        /// inner-body source_info ext (id 0x01), or `None` when the reply had
        /// no source_info or `reply-source-info` is off.
        source_info: Option<crate::sample::SourceInfo>,
        /// R311y321 — the inline `MsgDel` timestamp (T-flag `_Z_FLAG_Z_D_T`).
        /// Mirrors the Put arm: the wire-form `MsgDel` body carries an optional
        /// timestamp of its own, and a consolidating querier must order a
        /// tombstone against the Put versions it competes with.
        timestamp: Option<crate::sample::TimestampHint>,
    },
    /// Error reply — `Response.Err` arm. `encoding` mirrors the wire
    /// `Encoding { packed_id, schema_len, schema }` minus the
    /// `schema_len` (which is just the byte-length of `schema` and
    /// would be a layering leak at the application surface). `payload`
    /// is the application-level error blob.
    Err {
        encoding: Option<(u32, Option<Vec<u8>>)>,
        payload: Vec<u8>,
    },
}

/// One inbound reply record handed to the application's `on_reply`
/// callback. The `rid` echoes the rid the z_get caller used when
/// registering; the `keyexpr_literal` is the resolved keyexpr
/// string (mapping-id resolved against the peer table the same way
/// [`SubscriberRegistry`](crate::pubsub::SubscriberRegistry) does
/// for Push, or peer-aliased prefix + suffix concatenation).
// R311gb (Track 2) — owned reply record (the AP retention form);
// `alloc`-gated. The no-alloc fire path delivers `&ReplyRef<'_>`.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundReply {
    /// Echo of the inbound `Response.request_id` — matches the rid
    /// the z_get caller used when registering.
    pub rid: crate::wire_id::RequestId,
    /// Resolved keyexpr literal. For an `Err` response with no
    /// keyexpr arm in the wire form (mapping_id=0, suffix=None) the
    /// dispatch drops silently rather than firing on an empty
    /// literal; the callback never sees a blank `keyexpr_literal`.
    pub keyexpr_literal: String,
    /// Inbound reply body arm (Put / Del / Err).
    pub body: InboundReplyBody,
    /// The node and the entity that answered: the Response's responder extension
    /// ([`crate::ext_header::network_eid::RESPONDER`]), the zid with its own length and the
    /// entity id, or `None` for a Response that names none. What upstream's
    /// `Reply::replier_id` is made of (`zenoh/src/api/session.rs` @
    /// `replier_id: mem::take(&mut msg.ext_respid).map(|rid| {`).
    pub responder: Option<(Vec<u8>, u32)>,
    /// The quality of service the Response was sent at, from its QoS extension, or `None`
    /// for a Response that carries none. What the sample of a reply has for its priority,
    /// congestion control and express (`zenoh/src/api/session.rs` @ `Sample::from_push(`,
    /// which is given the `ext_qos` of the Response).
    pub qos: Option<crate::sample::QosLevel>,
    /// What the timestamp stack adds to the reply, which is nothing in a build without
    /// `pubsub-ts-stack`: see [`ReplyStamp`].
    pub stamp: ReplyStamp,
}

/// What the timestamp stack adds to a delivered reply: the stack the Response carried and whether
/// it came in over a link. One value, and not two fields of [`InboundReply`], so that a record of
/// the reply is written the same in a build with the feature and in one without (`..` or
/// `Default::default()`), and is zero-sized in the second.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplyStamp {
    /// The timestamp stack the Response carried (extension `0x7`), or `None` for a Response that
    /// was not instrumented: the stack of the query it answers, and what the nodes it crossed
    /// recorded on it.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<crate::ts_stack::TsStack>,
    /// Whether the Response came in over a link, and so was routed to this node, as against a
    /// reply of this session's own queryable: the node that delivers a routed reply records its
    /// own routing on the stack, one that did not route it does not.
    #[cfg(feature = "pubsub-ts-stack")]
    pub routed: bool,
}

#[cfg(feature = "alloc")]
impl ReplyStamp {
    /// What the record of a reply holds, to be kept past its borrow.
    fn of(record: &ReplyRef<'_>) -> Self {
        #[cfg(feature = "pubsub-ts-stack")]
        {
            Self {
                ts_stack: record.ts_stack.cloned(),
                routed: record.routed,
            }
        }
        #[cfg(not(feature = "pubsub-ts-stack"))]
        {
            let _ = record;
            Self::default()
        }
    }

    /// What a Response read off a link carries in its extension chain.
    #[cfg(feature = "codec-response")]
    fn received(extensions: &[crate::wire::parts::ExtEntryOwned]) -> Self {
        #[cfg(feature = "pubsub-ts-stack")]
        {
            Self {
                ts_stack: crate::ts_stack::read_ts_stack(extensions.iter()),
                routed: true,
            }
        }
        #[cfg(not(feature = "pubsub-ts-stack"))]
        {
            let _ = extensions;
            Self::default()
        }
    }
}

/// The owned [`InboundReply`] (the AP retention form) hands the record a get's sink reads, every
/// field borrowed from it: the body's arm is the record's kind, its bytes the payload (empty for a
/// Del), and its encoding the record's for a Put and an Err.
#[cfg(feature = "alloc")]
impl InboundReply {
    /// The reply as the record a get's sink is handed.
    pub fn record(&self) -> ReplyRef<'_> {
        let (kind, payload, encoding, attachment, source_info, timestamp, payload_shared) =
            match &self.body {
                InboundReplyBody::Put {
                    payload,
                    attachment,
                    encoding,
                    source_info,
                    timestamp,
                } => (
                    ReplyKind::Put,
                    payload.as_slice(),
                    encoding.as_ref(),
                    attachment.as_ref(),
                    source_info.as_ref().map(crate::sample::SourceInfo::view),
                    timestamp.as_ref(),
                    Some(payload),
                ),
                // R311y769 — BOTH data arms carry an attachment; only `Err` has no slot for
                // one (zenoh's `_z_err_encode` emits none).
                InboundReplyBody::Del {
                    attachment,
                    source_info,
                    timestamp,
                } => (
                    ReplyKind::Del,
                    &[][..],
                    None,
                    attachment.as_ref(),
                    source_info.as_ref().map(crate::sample::SourceInfo::view),
                    timestamp.as_ref(),
                    None,
                ),
                // An Err reply has no inline push body, so no slot for a stamp or a source.
                InboundReplyBody::Err { encoding, payload } => (
                    ReplyKind::Err,
                    payload.as_slice(),
                    encoding.as_ref(),
                    None,
                    None,
                    None,
                    None,
                ),
            };
        ReplyRef {
            encoding: encoding
                .map(|(id, schema)| (*id, schema.as_deref().map(crate::byte_run::ReplyRun::of))),
            attachment: attachment.map(|bytes| crate::byte_run::ReplyRun::of(bytes.as_slice())),
            source_info,
            timestamp: timestamp.map(crate::reply_stage::TimestampParts::of),
            qos: self.qos,
            responder: self
                .responder
                .as_ref()
                .map(|(zid, eid)| (zid.as_slice(), *eid)),
            payload_shared,
            attachment_shared: attachment,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.stamp.ts_stack.as_ref(),
            #[cfg(feature = "pubsub-ts-stack")]
            routed: self.stamp.routed,
            ..ReplyRef::new(self.rid, &self.keyexpr_literal, kind, payload)
        }
    }
}

#[cfg(feature = "alloc")]
impl InboundReply {
    /// Keep the reply `record` is past the call it was lent for: every part copied, or a second
    /// reference taken to the storage a part lies in where the record names it (`payload_shared`,
    /// `attachment_shared`), as a received reply's record does. The owned timestamp hint is made
    /// from the record's parts. AP-only (it allocates the owned keyexpr and what it copies); an
    /// MCU sink retains nothing or uses a pool slot instead.
    pub fn from_record(record: &ReplyRef<'_>) -> Self {
        let attachment = record.attachment_shared.cloned().or_else(|| {
            record
                .attachment
                .map(|bytes| crate::link::RxBytes::from(bytes.to_vec()))
        });
        let timestamp = record.timestamp_hint();
        let encoding = record
            .encoding
            .map(|(id, schema)| (id, schema.map(|schema| schema.to_vec())));
        let body = match record.kind {
            ReplyKind::Put => InboundReplyBody::Put {
                payload: record
                    .payload_shared
                    .cloned()
                    .unwrap_or_else(|| crate::link::RxBytes::from(record.payload.to_vec())),
                attachment,
                encoding,
                source_info: record.source_info.map(crate::sample::SourceRef::to_info),
                timestamp,
            },
            ReplyKind::Del => InboundReplyBody::Del {
                attachment,
                source_info: record.source_info.map(crate::sample::SourceRef::to_info),
                timestamp,
            },
            ReplyKind::Err => InboundReplyBody::Err {
                encoding,
                payload: record.payload.to_vec(),
            },
        };
        Self {
            rid: record.rid,
            keyexpr_literal: record.keyexpr.to_string(),
            body,
            responder: record.responder.map(|(zid, eid)| (zid.to_vec(), eid)),
            qos: record.qos,
            stamp: ReplyStamp::of(record),
        }
    }
}

/// The responder a `Response` names: the read twin of `response_build::encode_responder_ext_body`,
/// over the bytes the ZBuf extension carries (`network_eid::RESPONDER`), as upstream reads them
/// (`commons/zenoh-codec/src/network/mod.rs` @ `RCodec<(ext::EntityGlobalIdType<{ ID }>, bool), &mut R>`).
///
/// `None` for a body that is cut short or whose entity id does not fit the 32 bits an entity
/// id has: a Response whose responder cannot be read is read as one that names none, as
/// upstream's codec drops an extension it cannot read and goes on. The id of the node is a
/// range of `body`, so the read allocates nothing, and a build with no allocator reads it.
#[cfg(all(feature = "codec-response", feature = "storage-profile"))]
pub fn decode_responder_ext_body(body: &[u8]) -> Option<(&[u8], u32)> {
    let (&flags, rest) = body.split_first()?;
    // The high nibble is the zid's length less one: one to sixteen bytes.
    let zid_len = usize::from(flags >> 4).saturating_add(1);
    let (zid, after) = rest.split_at_checked(zid_len)?;
    let (eid, _) = crate::vle::read_vle_u64(after)?;
    Some((zid, u32::try_from(eid).ok()?))
}

/// The responder of the extension a Response's view kept as its read judged it (`ext`): what
/// `response_responder` answers of the chain it was kept out of, with nothing read again.
#[cfg(all(feature = "codec-response", feature = "storage-profile"))]
#[cfg_attr(not(feature = "rx-response"), allow(dead_code))]
pub(crate) fn kept_responder<'c>(
    ext: Option<&wz_codecs::responder_ext::ResponderExtView<'c>>,
) -> Option<(&'c [u8], u32)> {
    let said = &ext?.responder;
    Some((
        said.zid.into_inner().as_slice(),
        u32::try_from(said.eid).ok()?,
    ))
}

/// The responder an owned `Response` names in its own extension chain, as a range of that chain:
/// the zid with its own length and the entity id, or `None` when the chain holds no responder
/// extension, or one that cannot be read. The last of its identity, as a view keeps it.
#[cfg(all(
    feature = "codec-response",
    feature = "storage-profile",
    feature = "alloc"
))]
pub(crate) fn response_responder<'c, T: crate::ext_view::ExtEntryBytes<'c>>(
    extensions: impl IntoIterator<Item = T>,
) -> Option<(&'c [u8], u32)> {
    let ext =
        crate::ext_view::last_by_eid_in(extensions, crate::ext_header::network_eid::RESPONDER)?;
    decode_responder_ext_body(ext.plain_zbuf_in()?)
}

/// A8b — gate a loopback Put reply's staged attachment on the SAME inner
/// `pubsub-attachment` feature the wire decode uses, so when both reply paths
/// are present a SessionLocal reply surfaces the same attachment a wire
/// (Remote) reply would (and with the gate off neither carries one). NB the
/// OUTER arms differ — a build with `query-queryable` but no `pubsub-put` /
/// `query-reply` has this loopback arm yet drops the wire Put reply entirely
/// (the pre-existing R311fm gating); the parity claim is about the side-band
/// CONTENT when both arms exist, not about which arms a subset compiles.
#[cfg(all(feature = "query-queryable", feature = "alloc"))]
fn loopback_put_attachment(attachment: Option<Vec<u8>>) -> Option<crate::link::RxBytes> {
    #[cfg(feature = "pubsub-attachment")]
    {
        // The responder's own vector moves in as it is: a loopback reply has no
        // frame to share, as its payload has none.
        attachment.map(crate::link::RxBytes::from)
    }
    #[cfg(not(feature = "pubsub-attachment"))]
    {
        let _ = attachment;
        None
    }
}

/// A8b — gate + convert a loopback Put reply's staged encoding to the
/// [`InboundReplyBody::Put`] shape (`packed_id`, `schema`), mirroring the wire
/// path's `pubsub-encoding` gate.
#[cfg(all(feature = "query-queryable", feature = "alloc"))]
fn loopback_put_encoding(
    encoding: Option<crate::sample::EncodingHint>,
) -> Option<(u32, Option<Vec<u8>>)> {
    #[cfg(feature = "pubsub-encoding")]
    {
        encoding.map(|e| (e.packed_id, e.schema))
    }
    #[cfg(not(feature = "pubsub-encoding"))]
    {
        let _ = encoding;
        None
    }
}

/// R311y78 — gate a loopback Put reply's staged source_info on the SAME
/// `reply-source-info` feature the wire decode uses, so a SessionLocal recovery
/// reply surfaces the same source identity a wire (Remote) reply would (and with
/// the gate off neither carries one). The source_info twin of
/// [`loopback_put_attachment`].
#[cfg(all(feature = "query-queryable", feature = "alloc"))]
fn loopback_put_source_info(
    source_info: Option<crate::sample::SourceInfo>,
) -> Option<crate::sample::SourceInfo> {
    #[cfg(feature = "reply-source-info")]
    {
        source_info
    }
    #[cfg(not(feature = "reply-source-info"))]
    {
        let _ = source_info;
        None
    }
}

/// R311y321 — gate a loopback reply's staged timestamp on the SAME
/// `pubsub-timestamp` feature the wire decode uses, so a SessionLocal reply
/// surfaces the same version stamp a wire (Remote) reply would (and with the
/// gate off neither carries one). The timestamp twin of
/// [`loopback_put_source_info`]. Serves the Put AND Del arms — the staged
/// [`QueryReply::Reply`] holds one `timestamp` slot regardless of body arm,
/// exactly as it holds one `source_info` slot.
#[cfg(all(feature = "query-queryable", feature = "alloc"))]
fn loopback_reply_timestamp(
    timestamp: Option<crate::sample::TimestampHint>,
) -> Option<crate::sample::TimestampHint> {
    #[cfg(feature = "pubsub-timestamp")]
    {
        timestamp
    }
    #[cfg(not(feature = "pubsub-timestamp"))]
    {
        let _ = timestamp;
        None
    }
}

/// A8b — extract an inbound Put reply's body attachment (push-body ext id
/// 0x03) for the [`InboundReplyBody::Put`] slot, gated on `pubsub-attachment`
/// (the wire policy: with the gate off the reply carries no attachment,
/// mirroring the A8a emit side). Reuses the shared
/// [`crate::attachment::decode_attachment_ext`] SSOT — the receive twin of
/// the emit's `encode_attachment_ext`.
#[cfg(all(
    feature = "codec-response",
    feature = "alloc",
    any(feature = "pubsub-put", feature = "query-reply")
))]
fn put_reply_attachment(put: &crate::wire::parts::MsgPutOwned) -> Option<crate::link::RxBytes> {
    #[cfg(feature = "pubsub-attachment")]
    {
        crate::attachment::decode_attachment_ext_shared(
            crate::put_payload::chain(put),
            crate::attachment::ATTACHMENT_EXT_ID_PUSH,
        )
    }
    #[cfg(not(feature = "pubsub-attachment"))]
    {
        let _ = put;
        None
    }
}

/// R311y769 — the DEL-arm twin of [`put_reply_attachment`], reading the Del
/// body's OWN attachment ext id
/// ([`ATTACHMENT_EXT_ID_DEL`](crate::attachment::ATTACHMENT_EXT_ID_DEL), `0x02`)
/// rather than the Put's `0x03`. Same gate, same
/// [`decode_attachment_ext`](crate::attachment::decode_attachment_ext) SSOT —
/// only the id differs, and it is the one thing that cannot be shared: zenoh
/// declares the two ids separately (`zenoh-protocol/src/zenoh/del.rs:60` vs
/// `put.rs:78`), so a reader that looked for `0x03` here would answer `None`
/// for every attachment a zenoh peer actually sent.
#[cfg(all(
    feature = "codec-response",
    feature = "alloc",
    any(feature = "pubsub-delete", feature = "query-reply")
))]
fn del_reply_attachment(del: &crate::wire::parts::MsgDelOwned) -> Option<crate::link::RxBytes> {
    #[cfg(feature = "pubsub-attachment")]
    {
        del.extensions.as_option().and_then(|exts| {
            crate::attachment::decode_attachment_ext_shared(
                exts,
                crate::attachment::ATTACHMENT_EXT_ID_DEL,
            )
        })
    }
    #[cfg(not(feature = "pubsub-attachment"))]
    {
        let _ = del;
        None
    }
}

/// R311y78 / R311y81 — extract an inbound reply BODY's source_info (ext id 0x01)
/// from its push-body extension chain, for the [`InboundReplyBody::Put`] /
/// [`InboundReplyBody::Del`] slot. source_info lives in the shared push-body
/// `_commons`, so a Put OR a Del body can carry it (the receive twin of the emit
/// side, where `ResponseReplyBuilder` stamps it on either arm) -- hence ONE
/// helper over the extensions slice serves both arms. Gated on
/// `reply-source-info` (the wire policy: with the gate off the decode drops it,
/// mirroring the producer emit seam). Reuses the shared
/// [`crate::sample::extract_source_info`] decode SSOT -- the receive twin of the
/// emit's `encode_source_info_ext_entry`.
#[cfg(all(
    feature = "codec-response",
    feature = "alloc",
    any(
        feature = "pubsub-put",
        feature = "pubsub-delete",
        feature = "query-reply"
    )
))]
fn reply_body_source_info(
    exts: Option<&[crate::wire::parts::ExtEntryOwned]>,
) -> Option<crate::sample::SourceInfo> {
    #[cfg(feature = "reply-source-info")]
    {
        exts.and_then(crate::sample::extract_source_info)
    }
    #[cfg(not(feature = "reply-source-info"))]
    {
        let _ = exts;
        None
    }
}

/// R311y321 — extract an inbound reply BODY's inline timestamp (the `MsgPut` /
/// `MsgDel` T-flag field `_Z_FLAG_Z_*_T` 0x20) for the
/// [`InboundReplyBody::Put`] / [`InboundReplyBody::Del`] slot. The timestamp is
/// an inline body field on BOTH arms (not an ext), so — like
/// [`reply_body_source_info`] — ONE helper serves both; it takes the decoded
/// field rather than the ext chain.
///
/// Gated on `pubsub-timestamp`, the same knob that gates every other leg of the
/// field: WIRE send (`gated_timestamp_field`, push_build.rs), WIRE push receive
/// (`dispatch_push`'s Put / Del arms, pubsub.rs), LOOPBACK (`gated_timestamp`,
/// publish_common.rs) and REPLY send (`gated_reply_timestamp`,
/// response_build.rs). Reply RECEIVE was the one leg that did not exist: the
/// atom could EMIT a reply timestamp and never observe one, so a `History::All`
/// storage's per-version stamps (zenoh `q.reply(..).timestamp(entry.timestamp)`)
/// were dropped on arrival. Reuses the [`crate::sample::TimestampHint::from_codec`]
/// projection SSOT — the same one `dispatch_push` uses on the push receive leg.
#[cfg(all(
    feature = "codec-response",
    feature = "alloc",
    any(
        feature = "pubsub-put",
        feature = "pubsub-delete",
        feature = "query-reply"
    )
))]
fn reply_body_timestamp(
    ts: Option<&crate::wire::parts::TimestampOwned>,
) -> Option<crate::sample::TimestampHint> {
    #[cfg(feature = "pubsub-timestamp")]
    {
        ts.map(crate::sample::TimestampHint::from_codec)
    }
    #[cfg(not(feature = "pubsub-timestamp"))]
    {
        let _ = ts;
        None
    }
}

/// A8b — extract an inbound Put reply's value encoding (E-flag) in the
/// `(packed_id, schema)` shape the [`InboundReplyBody::Put`] slot mirrors
/// from the Err arm, gated on `pubsub-encoding`.
#[cfg(all(
    feature = "codec-response",
    feature = "alloc",
    any(feature = "pubsub-put", feature = "query-reply")
))]
fn put_reply_encoding(put: &crate::wire::parts::MsgPutOwned) -> Option<(u32, Option<Vec<u8>>)> {
    #[cfg(feature = "pubsub-encoding")]
    {
        put.encoding.as_option().map(|e| {
            (
                e.packed_id,
                e.schema
                    .as_option()
                    .map(|s| s.as_bytes().into_inner().as_slice().to_vec()),
            )
        })
    }
    #[cfg(not(feature = "pubsub-encoding"))]
    {
        let _ = put;
        None
    }
}

/// R239 — in-process loopback adapter: project a producer-side
/// [`QueryReply`] (emitted by a queryable callback into the
/// [`crate::query::QueryableRegistry`] reply buffer) into the
/// consumer-side [`InboundReply`] shape the z_get caller's
/// `on_reply` callback expects.
///
/// This is the loopback counterpart of `Self::dispatch_response`:
/// the wire path decodes a peer-sent `Response` into `InboundReply`;
/// the loopback path projects a locally-fired `QueryReply` into the
/// same shape so the same callback runs against both origins. The
/// producer's `responder` tuple (envelope-level identity) and the QoS it
/// staged the reply at are carried over, as the wire decode reads them off
/// the Response's own extensions, so loopback matches the wire branch.
///
/// Consumes `self` so producer-allocated payload bytes flow directly
/// into the consumer body without an intermediate clone. Mirrors the
/// existing producer-side [`QueryReply::into_response`] adapter on
/// the wire-emit side — every `QueryReply` carries enough state to
/// be projected to *either* a wire `Response` (outbound) *or* an
/// in-process `InboundReply` (loopback).
#[cfg(all(feature = "query-queryable", feature = "alloc"))]
impl From<QueryReply> for InboundReply {
    fn from(reply: QueryReply) -> Self {
        match reply {
            QueryReply::Reply {
                rid,
                keyexpr_literal,
                body,
                encoding,
                // R311y321 — the timestamp side-band IS surfaced now, through
                // `loopback_reply_timestamp`, matching the wire decode's
                // `reply_body_timestamp`. The prior text here read "out of
                // scope — the aligner orders by the metadata in the
                // attachment, not a reply T-flag": that was one consumer's
                // needs standing in for the field's contract, and it left the
                // loopback path unable to represent what the wire path emits.
                timestamp,
                // The responder is the envelope's identity, and a requester of this
                // session is shown it as one of another session is, in its record.
                responder,
                attachment,
                // R311y78 — surface the recovery source_info (id 0x01) onto the
                // loopback InboundReply (gated reply-source-info via
                // loopback_put_source_info, matching the wire decode) so an
                // advanced-recovery subscriber re-keys / reorders a recovered
                // sample identically whether it arrived loopback or over the
                // wire. Put-only (a Del reply carries no source_info slot).
                source_info,
                // R2594 — the QoS the responder staged the reply at, which the wire
                // decode surfaces from the Response's `ext_qos` and this projection
                // from the staged reply, so the two origins show the same.
                qos,
                // The stack the reply was staged with: the stack of the query it answers and the
                // interception of the node that replies.
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack,
            } => {
                // R3062 -- the payload of a Put reply, whichever way it was staged: the
                // responder's own vector, moved in, or a buffer of shared memory, which the
                // requester of THIS session is handed as the chunk (a range of the shared page
                // with a reference of its own) and not as a copy of its bytes. The side-bands
                // below are one mapping for both, so a shared reply and a plain one cannot
                // disagree about what a timestamp or an encoding is.
                let put_payload: Option<crate::link::RxBytes> = match body {
                    ReplyBody::Put(payload) => Some(payload.into()),
                    #[cfg(feature = "transport-shm")]
                    ReplyBody::PutShared(handle) => Some(
                        handle
                            .receiver_view()
                            .unwrap_or_else(|| handle.bytes().to_vec().into()),
                    ),
                    ReplyBody::Del => None,
                };
                let body = match put_payload {
                    Some(payload) => InboundReplyBody::Put {
                        // A loopback reply's bytes are the responder's own vector,
                        // so there is no frame to share; they move in as they are.
                        payload,
                        // Gate the side-bands on the same `pubsub-attachment` /
                        // `pubsub-encoding` / `reply-source-info` the wire decode
                        // uses (see loopback_put_attachment), so the CONTENT
                        // matches a wire reply when both paths are present.
                        attachment: loopback_put_attachment(attachment),
                        encoding: loopback_put_encoding(encoding),
                        source_info: loopback_put_source_info(source_info),
                        timestamp: loopback_reply_timestamp(timestamp),
                    },
                    // R311y81 — a Del recovery reply re-keys via the same
                    // source_info the Put arm carries (the staged QueryReply
                    // holds it regardless of body arm), gated reply-source-info.
                    None => InboundReplyBody::Del {
                        // R311y769 — the loopback arm carries it too, under the
                        // same gate as the Put arm. A loopback reply that
                        // dropped what the wire path now delivers would make
                        // the in-process queryable a different oracle from the
                        // remote one.
                        attachment: loopback_put_attachment(attachment),
                        source_info: loopback_put_source_info(source_info),
                        timestamp: loopback_reply_timestamp(timestamp),
                    },
                };
                Self {
                    rid,
                    keyexpr_literal,
                    body,
                    responder,
                    qos: Some(qos),
                    stamp: local_stamp(
                        #[cfg(feature = "pubsub-ts-stack")]
                        ts_stack,
                    ),
                }
            }
            // R311y315 — the staged `QueryReply::Err` variant is gated on
            // `query-reply-err`, so this projection arm carries the same
            // gate. The target `InboundReplyBody::Err` stays unconditional:
            // it is the RECEIVE surface, and a foreign peer's Err must
            // decode regardless of whether this build can emit one.
            #[cfg(feature = "query-reply-err")]
            QueryReply::Err {
                rid,
                keyexpr_literal,
                encoding,
                payload,
                responder,
                qos,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack,
            } => Self {
                rid,
                keyexpr_literal,
                // The staged reply names the id and the schema as the responder gave them; a reply
                // that came over the wire says them as the codec does, the id shifted over the
                // bit that tells whether a schema follows. A querier reads both the same way.
                body: InboundReplyBody::Err {
                    encoding: encoding
                        .map(|(id, schema)| ((id << 1) | u32::from(schema.is_some()), schema)),
                    payload,
                },
                responder,
                qos: Some(qos),
                stamp: local_stamp(
                    #[cfg(feature = "pubsub-ts-stack")]
                    ts_stack,
                ),
            },
        }
    }
}

/// The stamp of a reply of this session's own queryable: the stack it was staged with, and not
/// routed to this node.
#[cfg(all(feature = "query-queryable", feature = "alloc"))]
fn local_stamp(
    #[cfg(feature = "pubsub-ts-stack")] ts_stack: Option<crate::ts_stack::TsStack>,
) -> ReplyStamp {
    #[cfg(feature = "pubsub-ts-stack")]
    {
        ReplyStamp {
            ts_stack,
            routed: false,
        }
    }
    #[cfg(not(feature = "pubsub-ts-stack"))]
    {
        ReplyStamp::default()
    }
}

/// A reply of this session's own queryable, read where its responder described it
/// ([`ReplyParts`](crate::reply_stage::ReplyParts)), as a requester of this session is handed it:
/// what the owned projection (`From<QueryReply> for InboundReply`) reads, the side-bands under the
/// same features, with no copy of the keyexpr, the payload or a side-band made to hand it.
///
/// A buffer of shared memory is held as the page it lends a receiver of this session, as the
/// projection holds it, so a requester that keeps the reply ([`InboundReply::from_record`]) takes a
/// second reference to the page. Any other payload and attachment are lent and not shareable
/// (the record's `payload_shared` is `None`), so a requester that keeps the reply copies
/// them, as the projection copied them before handing them over: either way what is kept is the
/// requester's own and outlives the responder's buffer.
#[cfg(all(feature = "query-queryable", feature = "alloc"))]
pub struct LocalReplyView<'a> {
    parts: crate::reply_stage::ReplyParts<'a>,
    /// The page a buffer of shared memory lends a receiver of this session, when it lends one.
    #[cfg(feature = "transport-shm")]
    shared: Option<crate::link::RxBytes>,
    /// The buffer the reply's maker gave, where it lends no page: its bytes are the reply's.
    #[cfg(feature = "transport-shm")]
    given: Option<crate::extshm::ShmSendHandle>,
    /// The value's timestamp as the projection keeps it: none for a clock identity longer than a
    /// timestamp carries.
    #[cfg(feature = "pubsub-timestamp")]
    timestamp: Option<crate::sample::TimestampHint>,
}

#[cfg(all(feature = "query-queryable", feature = "alloc"))]
impl<'a> LocalReplyView<'a> {
    /// The view of the reply `parts` describes.
    pub fn new(parts: crate::reply_stage::ReplyParts<'a>) -> Self {
        #[cfg(feature = "transport-shm")]
        let shared = match &parts.kind {
            crate::reply_stage::PartsKind::Reply {
                answer:
                    crate::reply_stage::AnswerParts {
                        body: crate::reply_stage::PartsBody::Shared(handle),
                        ..
                    },
                ..
            } => handle.receiver_view(),
            _ => None,
        };
        Self::of(
            parts,
            #[cfg(feature = "transport-shm")]
            shared,
        )
    }

    /// The view of the reply `parts` describes, whose payload is `buffer`, which its maker gave
    /// ([`ReplyOut::send_buffer`](crate::query_sink::ReplyOut::send_buffer)): the payload the parts name
    /// is not read, and of the buffer the view holds the page it lends and nothing beside it, so
    /// that the requester handed the page in the last call that reads it holds the buffer alone.
    #[cfg(feature = "transport-shm")]
    pub fn given(
        parts: crate::reply_stage::ReplyParts<'a>,
        buffer: crate::extshm::ShmSendHandle,
    ) -> Self {
        if matches!(
            parts.kind,
            crate::reply_stage::PartsKind::Reply {
                answer: crate::reply_stage::AnswerParts {
                    body: crate::reply_stage::PartsBody::Del,
                    ..
                },
                ..
            }
        ) {
            return Self::of(parts, None);
        }
        let shared = buffer.receiver_view();
        let given = shared.is_none().then_some(buffer);
        Self {
            given,
            ..Self::of(parts, shared)
        }
    }

    /// The bytes of a buffer of shared memory the view holds of its own: those of the page it lends, or
    /// those of one that lends none and was given.
    #[cfg(feature = "transport-shm")]
    fn held(&self) -> Option<&[u8]> {
        let page = self.shared.as_ref().map(crate::link::RxBytes::as_slice);
        page.or_else(|| self.given.as_ref().map(crate::extshm::ShmSendHandle::bytes))
    }

    /// The view of the reply `parts` describes, its payload the page `shared` where there is one.
    // In the frame of whoever makes a view, as when there was one maker.
    #[inline(always)]
    fn of(
        parts: crate::reply_stage::ReplyParts<'a>,
        #[cfg(feature = "transport-shm")] shared: Option<crate::link::RxBytes>,
    ) -> Self {
        #[cfg(feature = "pubsub-timestamp")]
        let timestamp = parts
            .kind
            .timestamp()
            .and_then(|stamp| crate::sample::TimestampHint::new(stamp.time, stamp.zid));
        Self {
            parts,
            #[cfg(feature = "transport-shm")]
            shared,
            #[cfg(feature = "transport-shm")]
            given: None,
            #[cfg(feature = "pubsub-timestamp")]
            timestamp,
        }
    }
}

// A side-band a build does not carry is left out, as the projection leaves it out under the same
// feature.
#[cfg(all(feature = "query-queryable", feature = "alloc"))]
impl LocalReplyView<'_> {
    /// The reply as the record a get's sink is handed, every field borrowed from the parts.
    pub fn record(&self) -> ReplyRef<'_> {
        use crate::byte_run::ReplyRun;
        #[cfg(feature = "query-reply-err")]
        use crate::reply_stage::ErrParts;
        use crate::reply_stage::{AnswerParts, PartsBody, PartsKind};
        let (kind, payload): (ReplyKind, ReplyRun<'_>) = match &self.parts.kind {
            PartsKind::Reply {
                answer: AnswerParts { body, .. },
                ..
            } => match body {
                // A payload its responder walks is handed on as walked: a get of this session
                // reads a cached sample out of the cache's chunks, as a peer is sent it.
                PartsBody::Put(payload) => (ReplyKind::Put, *payload),
                PartsBody::Del => (ReplyKind::Del, ReplyRun::EMPTY),
                #[cfg(feature = "transport-shm")]
                PartsBody::Shared(handle) => (ReplyKind::Put, ReplyRun::of(handle.bytes())),
            },
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err {
                error: ErrParts { payload, .. },
            } => (ReplyKind::Err, ReplyRun::of(payload)),
        };
        #[cfg(feature = "transport-shm")]
        let payload = self.held().map_or(payload, ReplyRun::of);
        let encoding = match &self.parts.kind {
            // The responder names the id and the schema apart; a reply read off the wire says
            // them as the codec does, the id shifted over the bit that tells whether a schema
            // follows.
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err {
                error: ErrParts { encoding, .. },
            } => encoding.map(|(id, schema)| {
                (
                    (id << 1) | u32::from(schema.is_some()),
                    schema.map(ReplyRun::of),
                )
            }),
            #[cfg(feature = "pubsub-encoding")]
            PartsKind::Reply {
                answer: AnswerParts { encoding, .. },
                ..
            } if kind == ReplyKind::Put => {
                encoding.map(|encoding| (encoding.packed_id, encoding.schema))
            }
            PartsKind::Reply { .. } => None,
        };
        #[cfg(feature = "pubsub-attachment")]
        let attachment = match &self.parts.kind {
            PartsKind::Reply {
                answer: AnswerParts { attachment, .. },
                ..
            } => *attachment,
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err { .. } => None,
        };
        #[cfg(not(feature = "pubsub-attachment"))]
        let attachment = None;
        #[cfg(feature = "reply-source-info")]
        let source_info = match &self.parts.kind {
            PartsKind::Reply {
                answer: AnswerParts { source_info, .. },
                ..
            } => source_info.map(crate::sample::SourceInfo::view),
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err { .. } => None,
        };
        #[cfg(not(feature = "reply-source-info"))]
        let source_info = None;
        #[cfg(feature = "pubsub-timestamp")]
        let timestamp = self
            .timestamp
            .as_ref()
            .map(crate::reply_stage::TimestampParts::of);
        #[cfg(not(feature = "pubsub-timestamp"))]
        let timestamp = None;
        ReplyRef {
            payload,
            encoding,
            attachment,
            source_info,
            timestamp,
            qos: Some(self.parts.qos),
            responder: self.parts.responder,
            #[cfg(feature = "transport-shm")]
            payload_shared: self.shared.as_ref(),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.parts.ts_stack,
            ..ReplyRef::new(self.parts.rid, self.parts.keyexpr, kind, &[])
        }
    }
}

/// Stable handle returned by `ReplyRegistry::register`. Carries
/// the rid the registration was bound to so the caller can later
/// [`ReplyRegistry::unregister`] before the Final arrives. The
/// numeric value is exposed for diagnostic surfaces; callers should
/// not depend on the exact value across runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReplyHandle(crate::wire_id::RequestId);

impl ReplyHandle {
    /// The rid the registration was bound to.
    pub fn rid(self) -> crate::wire_id::RequestId {
        self.0
    }

    /// The handle of query `rid` that ended before anything was registered for it: one that
    /// reached no peer and no local queryable, whose final has already run.
    pub fn ended(rid: crate::wire_id::RequestId) -> Self {
        Self(rid)
    }
}

struct Pending<C: ReplySink, P: Storage = Profile> {
    rid: crate::wire_id::RequestId,
    /// R239 — number of `Final` records this pending entry expects
    /// before it fires `on_final` and drops from the table. Mirrors
    /// zenoh-pico's `_z_pending_query_t._remaining_finals`
    /// (`vendor/zenoh-pico/include/zenoh-pico/session/query.h`;
    /// `_z_trigger_query_reply_final` in
    /// `vendor/zenoh-pico/src/session/query.c:222-256` decrements
    /// and fires on zero).
    ///
    /// For a wire-only `Locality::Remote` z_get the value is `1` (the
    /// peer emits exactly one `ResponseFinal`). For a SessionLocal
    /// z_get the value is `1` (the loopback emits one final after the
    /// queryable callbacks drain). For a `Locality::Any` z_get with
    /// at least one local queryable AND a wire branch the value is
    /// `2` (one loopback final + one peer final). Future mesh
    /// integration may expect N > 2 when multiple peers can each
    /// emit a final per query (zenoh-cpp router-fanout topology).
    ///
    /// `u32` matches zenoh-pico's `_remaining_finals` width and is
    /// wide enough for every plausible mesh fan-out.
    remaining_finals: u32,
    /// R261 — absolute monotonic-ms deadline (clock baseline-agnostic
    /// snapshot taken at register time as `clock.now_monotonic_ms() +
    /// timeout_ms`). `None` means the pending entry never expires
    /// (matches the pre-R261 contract). R311y326 — the `None` producers are the
    /// `query-timeout`-OFF build (where `effective_timeout_ms` reads 0), the
    /// demo's register-level `--query-timeout-ms 0`, and relay-forwarded meta
    /// with no timeout ext; a DEFAULT `Session::query` on a `query-timeout` build
    /// no longer produces `None` — it resolves the 0 to the platform default and
    /// passes `Some`. A `Some(d)` entry is swept by
    /// [`ReplyRegistry::sweep_timed_out`] when the caller-supplied
    /// `now_ms >= d`. The deadline uses absolute ms so the sweep call
    /// only needs to compare without re-reading the clock per entry.
    deadline_ms: Option<u64>,
    /// R311gb-3c — the reply-delivery sink (DIP seam). `C = BoxedReplySink`
    /// on AP (heap `on_reply` + `on_final` closures), a consumer-supplied
    /// closed `enum` on MCU. The per-pending `(on_reply, on_final)` pair
    /// the registration carried is now the sink's two methods.
    sink: C,
    /// R311y833 — which replies this pending z_get may deliver to its caller:
    /// zenoh-pico's `_z_pending_query_t::{_key, _anyke}` pair in one value
    /// (`vendor/zenoh-pico/include/zenoh-pico/session/query.h`), read at the
    /// fan by [`ReplyAcceptanceStored::admits`].
    ///
    /// It lives on the PENDING ENTRY rather than in the sink decorator stack
    /// because that is where both upstreams keep it, and because the order
    /// matters: pico runs this gate at `vendor/zenoh-pico/src/session/query.c:121`
    /// and only then consolidates at `:130`. A reply the caller may never see
    /// must not be able to displace one it may, which is exactly what a gate
    /// installed INSIDE [`ConsolidatingSink`] would allow.
    accept: ReplyAcceptanceStored<P>,
}

/// Reply table backing the inbound `Response(Reply|Err)` and
/// `ResponseFinal` → callback dispatch. `!Sync` by construction;
/// cross-task sharing goes through `Arc<Mutex<…>>`. See module-level
/// docs for scope.
///
/// R311gb (Track 2) — the pending table + register + rid correlation +
/// the no-heap fire (`dispatch_borrowed` / `deliver_local_final` /
/// `fire_final_for` / `sweep_timed_out`) form the no-alloc control plane.
/// The owned-retention `deliver_local_reply` + the wire-dispatch methods
/// carry `alloc` / `codec-*` gates per-method below.
///
/// The storage policy `P` is the build's [`Profile`] unless a caller names another:
/// the pending table is a [`BoundedVec`] of the policy, so one body serves the
/// hard-capped table and the growable one.
pub struct ReplyRegistry<C: ReplySink, P: Storage = Profile> {
    pending: BoundedVec<Pending<C, P>, { caps::MAX_PENDING_QUERIES }, P>,
    /// The earliest deadline of a pending entry ([`Self::due_ms`]), `u64::MAX` with none: lowered
    /// as an entry with a deadline is registered, and worked out again only when the entry that
    /// leaves the table held it, so a holder reads it without a walk of the entries.
    due_ms: u64,
    /// The most queries the registry holds pending (`MAX_PENDING_QUERIES`): what the creator of
    /// the registry resolved ([`Self::limit_to`]), the build's value until it does. A growable
    /// table refuses nothing by its storage, so this is what bounds it; where the build fixes the
    /// bound to the storage's capacity it is held in no byte and the storage refuses alone.
    quota: crate::limits::MaxPendingQueriesHeld,
    /// The longest keyexpr a pending query is gated on (`MAX_KEYEXPR_BYTES`): what the creator
    /// of the registry resolved ([`Self::limit_keys_to`]), the build's value until it does.
    /// Where the build fixes the bound to the rows' capacity it is held in no byte and the rows
    /// refuse alone.
    key_quota: crate::limits::MaxKeyexprBytesHeld,
    /// Where the pending queries keep the keyexpr they were asked under ([`Storage::Keys`]): the
    /// session's key arena on the lent policy ([`Self::lent`]). A keyexpr with no room there is
    /// refused as a full table refuses the query ([`RegisterError::TableFull`]).
    keys: P::Keys,
    /// Which keys a reply from a peer may be on: open takes every key, closed takes the keys of the
    /// image's key set. Starts as the build's `key-set` policy; see [`Self::set_key_gate`].
    key_gate: KeyGate<'static>,
    /// How a Response from a peer is read: the receive side of shared memory.
    receive: ReplyReceive,
}

impl<C: ReplySink, P: Storage> Default for ReplyRegistry<C, P> {
    fn default() -> Self {
        Self {
            pending: BoundedVec::default(),
            due_ms: u64::MAX,
            quota: Default::default(),
            key_quota: Default::default(),
            keys: Default::default(),
            key_gate: KeyGate::of_build(),
            receive: ReplyReceive::default(),
        }
    }
}

/// How a Response from a peer is read into the reply its gets are handed: the receive side of
/// shared memory for a reply's value, and nothing in a build with none. Whatever holds a face's
/// pending gets holds one, so a reply is read the same whichever table finds its get; which keys a
/// reply may be on is the gate's of the table its get lies in ([`ReplyRef::admitted_by`]).
#[derive(Default)]
pub struct ReplyReceive {
    /// transport-shm -- the receive side of shared memory for a reply: the same
    /// state a push has (the negotiated capability, the resolver, the means of
    /// acknowledging the peer's slices, the drop counters, the un-swap). Upstream
    /// un-swaps the payload of a reply as it does a push's, before routing it; a
    /// reply whose slice named a segment and was dropped unread and unacknowledged
    /// left its sender holding the buffer, confirmed, until the transport ended
    /// (MEASURED against `z_queryable_shm`: a getter that asked past the size of the
    /// queryable's pool stopped being answered). The session keeps it in step with
    /// the subscriber registry's.
    #[cfg(feature = "transport-shm")]
    shm: crate::extshm::ShmReceiveState,
}

impl ReplyReceive {
    /// transport-shm -- install the resolver a reply's shared-memory slices are read
    /// through. Shared with the subscriber registry by the session, so a reply is
    /// read by the same resolver a push is. Without one a reply whose slice names a
    /// segment drops, counted.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_resolver_shared(
        &mut self,
        resolver: alloc::sync::Arc<dyn crate::extshm::ShmResolver + Send + Sync>,
    ) {
        self.shm.set_resolver(resolver);
    }

    /// transport-shm -- restamp the LIVE negotiated capability of the session
    /// feeding this registry, per dispatch iteration, as the subscriber registry's
    /// is: see [`crate::extshm::ShmReceiveState::set_negotiated`] for why it is
    /// restamped and never snapshotted.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_negotiated(&mut self, negotiated: bool) {
        self.shm.set_negotiated(negotiated);
    }

    /// transport-shm -- install or withdraw the means of acknowledging the peer's
    /// shared-memory slices. Shared with the subscriber registry: the counters the
    /// peer named are the peer's, and a reply's slice is acknowledged through the
    /// same ones a push's is.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_handoff_shared(
        &mut self,
        handoff: Option<alloc::sync::Arc<dyn crate::extshm::ShmHandoff>>,
    ) {
        self.shm.set_handoff(handoff);
    }

    /// transport-shm -- let go of the resolver and the handoff the session installed, with the
    /// face whose tables are released where they lie (`ShmReceiveState::let_go`).
    #[cfg(feature = "transport-shm")]
    pub fn let_go_shm(&mut self) {
        self.shm.let_go();
    }

    /// transport-shm -- replies dropped because a slice did not resolve.
    #[cfg(feature = "transport-shm")]
    pub fn shm_unresolved_drops(&self) -> u64 {
        self.shm.unresolved_drops()
    }

    /// transport-shm -- replies dropped because a descriptor arrived on a session
    /// that never negotiated shared memory.
    #[cfg(feature = "transport-shm")]
    pub fn shm_unnegotiated_drops(&self) -> u64 {
        self.shm.unnegotiated_drops()
    }

    /// The reply `response`, a record of a frame the copying receive decoded, is delivered as, for
    /// a caller that hands it to the pending gets itself: what they are then handed is what
    /// [`ReplyRegistry::dispatch_response`] hands them. `None` for one it drops.
    #[cfg(all(feature = "codec-response", feature = "alloc"))]
    pub fn take_response<'a, PS: Storage, OS: Storage>(
        &mut self,
        response: &ResponseOwned,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) -> Option<InboundReply> {
        self.inbound_reply(response, peer_keyexpr_table.into(), None)
    }

    /// [`Self::take_response`] for a reply whose Put value the caller has read already into
    /// `payload`, as [`ReplyRegistry::dispatch_response_read`] reads one: a router node reads the
    /// chunk of shared memory a reply to its own session names as it routes the reply.
    #[cfg(all(feature = "codec-response", feature = "alloc"))]
    pub fn take_response_read<'a, PS: Storage, OS: Storage>(
        &mut self,
        response: &ResponseOwned,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        payload: crate::link::RxBytes,
    ) -> Option<InboundReply> {
        self.inbound_reply(response, peer_keyexpr_table.into(), Some(payload))
    }

    /// The reply a `Response` is delivered as, its Put value being `read` when the caller read it
    /// and the response's own otherwise; `None` for one that is dropped.
    #[cfg(all(feature = "codec-response", feature = "alloc"))]
    fn inbound_reply<PS: Storage, OS: Storage>(
        &mut self,
        response: &ResponseOwned,
        peer_keyexpr_table: MappingSpaces<'_, PS, OS>,
        read: Option<crate::link::RxBytes>,
    ) -> Option<InboundReply> {
        // A build that reads no Put reply has nothing to put a read value in.
        #[cfg(not(any(feature = "pubsub-put", feature = "query-reply")))]
        let _ = &read;
        let resolved = match resolve_wireexpr_in(&response.keyexpr.body, peer_keyexpr_table) {
            Some(s) => s,
            // An error reply is not about a key: a node that expires a query it forwarded
            // (upstream's routing does) sends its `Timeout` with no key expression at all, and
            // the error is what the asker is waiting on. It is delivered with none.
            None if matches!(response.body, ResponseOwnedVariant::CodecZenohErr(_)) => {
                String::new()
            }
            None => {
                // R3042 -- a reply routing cannot place has still ARRIVED, and the
                // shared-memory slice it carries is owed its release and its
                // acknowledgement, as a push's is: upstream un-swaps a message
                // before it routes it
                // (`io/zenoh-transport/src/unicast/universal/rx.rs` @
                // `map_zmsg_to_shmbuf(`). A value the caller read owes nothing: its
                // reference goes with it.
                #[cfg(all(
                    feature = "transport-shm",
                    any(feature = "pubsub-put", feature = "query-reply")
                ))]
                if read.is_none() {
                    self.settle_unrouted_reply(response);
                }
                return None;
            }
        };
        // R311cc — pubsub-put / pubsub-delete gate the inbound Reply
        // body variants. cfg-off drops the corresponding Reply (the
        // query-side dispatcher mirror of pubsub.rs PushVariant arms).
        let body = match &response.body {
            ResponseOwnedVariant::CodecZenohReply(reply) => match &reply.body {
                // R311fm — `query-reply` joins `pubsub-put` / `pubsub-delete`
                // on the reply-body decode arms: a z_get consumer that pins
                // the getter plane (no pub/sub data plane) must still project
                // an inbound `Response(Reply)` Put / Del body into
                // `InboundReplyBody`. Before R311fm these arms gated ONLY on
                // the publisher markers, so the named `zget-reply-only` subset
                // type-checked but dropped every reply (`_ => return`). The
                // pub-bearing presets keep the `pubsub-*` arm; a pure getter
                // composes on `query-reply` alone.
                #[cfg(any(feature = "pubsub-put", feature = "query-reply"))]
                ReplyOwnedVariant::CodecZenohMsgPut(put) => InboundReplyBody::Put {
                    // A Reply's Put has the same two layouts as a Push's, and is
                    // read the same way: a slice that names a segment goes through
                    // the shared un-swap, which reads it, acknowledges it and
                    // counts a refusal. A reply that cannot be read is dropped
                    // here, as an undecodable one is, instead of handing the
                    // application the descriptor in place of its data. A value the
                    // caller read already is delivered as it was read.
                    payload: match read {
                        Some(bytes) => bytes,
                        None => self.reply_put_payload(put, response)?,
                    },
                    attachment: put_reply_attachment(put),
                    encoding: put_reply_encoding(put),
                    source_info: reply_body_source_info(Some(crate::put_payload::chain(put))),
                    // R311y321 — the reply RECEIVE leg of `pubsub-timestamp`.
                    // The codec already decodes `MsgPutOwned.timestamp`; this
                    // arm simply never read it, so every inbound reply stamp
                    // was dropped on the floor.
                    timestamp: reply_body_timestamp(put.timestamp.as_option()),
                },
                #[cfg(any(feature = "pubsub-delete", feature = "query-reply"))]
                ReplyOwnedVariant::CodecZenohMsgDel(del) => InboundReplyBody::Del {
                    attachment: del_reply_attachment(del),
                    source_info: reply_body_source_info(
                        del.extensions.as_option().map(|chain| chain.as_slice()),
                    ),
                    timestamp: reply_body_timestamp(del.timestamp.as_option()),
                },
                // Default arm carries a runtime tag whose MID falls
                // outside {MsgPut, MsgDel}. zenoh-pico's inner-body
                // dispatch treats this as a wire-spec violation; the
                // AP MVP path mirrors that by dropping silently. cfg-off
                // pubsub-put / -delete arms also fall through here.
                _ => return None,
            },
            ResponseOwnedVariant::CodecZenohErr(err) => {
                let encoding = err.encoding.as_option().map(|e| {
                    (
                        e.packed_id,
                        e.schema
                            .as_option()
                            .map(|s| s.as_bytes().into_inner().as_slice().to_vec()),
                    )
                });
                InboundReplyBody::Err {
                    encoding,
                    payload: err.payload.as_slice().to_vec(),
                }
            }
            // See ResponseVariant::Default rationale on Reply arm.
            ResponseOwnedVariant::Default { .. } => return None,
        };
        let extensions = response.extensions.entries().unwrap_or(&[]);
        Some(InboundReply {
            rid: response.request_id,
            keyexpr_literal: resolved,
            body,
            responder: response_responder(extensions).map(|(zid, eid)| (zid.to_vec(), eid)),
            qos: crate::sample::extract_qos(extensions),
            // The timestamp stack the Response carries, and that it came in over a link.
            stamp: ReplyStamp::received(extensions),
        })
    }

    /// The bytes a Reply's Put delivers. A Put in the inline layout is read as it
    /// is; one whose slices name shared memory goes through the shared un-swap
    /// ([`crate::extshm::ShmReceiveState::unswap_put`]) at the priority the
    /// RESPONSE was sent at, which is read from the response's own extension chain.
    /// `None` is a reply that could not be read and is dropped by the caller.
    #[cfg(all(
        feature = "codec-response",
        feature = "alloc",
        any(feature = "pubsub-put", feature = "query-reply")
    ))]
    fn reply_put_payload(
        &mut self,
        put: &wz_codecs::msg_put::MsgPutOwned<crate::wire::WireStorage>,
        response: &ResponseOwned,
    ) -> Option<crate::link::RxBytes> {
        #[cfg(feature = "transport-shm")]
        if crate::put_payload::is_sliced(put) {
            let band =
                crate::put_payload::priority_band(response.extensions.entries().unwrap_or(&[]));
            return self.shm.unswap_put(put, band);
        }
        #[cfg(not(feature = "transport-shm"))]
        let _ = (&self, response);
        // The inline layout never touches shared memory. Without the shared-memory
        // transport a slice that names a segment cannot be read, and drops here.
        crate::put_payload::collect_wire_payload(put, |_| None).ok()
    }

    /// Settle the shared-memory slices of a Reply that routing cannot place (its
    /// keyexpr names an id the peer never declared): read each, which releases the
    /// reference its sender took for this receiver, and acknowledge each, then let
    /// the bytes go. A Reply with no slice has nothing to settle and costs nothing.
    #[cfg(all(
        feature = "codec-response",
        feature = "alloc",
        feature = "transport-shm",
        any(feature = "pubsub-put", feature = "query-reply")
    ))]
    fn settle_unrouted_reply(&mut self, response: &ResponseOwned) {
        if let ResponseOwnedVariant::CodecZenohReply(reply) = &response.body {
            if let ReplyOwnedVariant::CodecZenohMsgPut(put) = &reply.body {
                if crate::put_payload::is_sliced(put) {
                    let _ = self.reply_put_payload(put, response);
                }
            }
        }
    }
}

// ARCHITECTURE section 9.2 -- the delivery of a Response the in-place receive
// path lends ([`IterationEvent::InPlace`]).
#[cfg(all(feature = "storage-profile", feature = "codec-response"))]
mod in_place;
#[cfg(wz_asked_replies)]
pub(crate) use in_place::ReplyAsk;
#[cfg(all(feature = "storage-profile", feature = "codec-response"))]
pub use in_place::{lend_response, LentReply, LentResponse, ReplyRoom};

impl<C: ReplySink> ReplyRegistry<C, Profile> {
    /// New empty registry over an explicit sink backing `C`. Pending
    /// entries are stored in a `Vec` so duplicate-rid registrations (an
    /// application registering two independent z_gets that happen to
    /// share the same rid via a careless rid allocator) fire in
    /// registration order; the registry imposes no uniqueness on rid.
    ///
    /// R311gb-3c — the generic constructor (the no-`alloc` / MCU entry
    /// point, paired with [`register_sink`](Self::register_sink)). AP
    /// callers use the inferring `new` shorthand,
    /// which fixes `C = BoxedReplySink`; mirrors
    /// [`crate::pubsub::SubscriberRegistry::with_sink_backing`].
    pub fn with_sink_backing() -> Self {
        Self::default()
    }
}

/// The lines a description holds for one [`ReplyRegistry`]: its pending queries' rows (and its
/// handle to the key arena, a line of the other kind).
pub const REPLY_REGISTRY_LINES: usize = 1;

impl<C: ReplySink, P: crate::bounded::LaidOut> ReplyRegistry<C, P> {
    /// The description of a registry at `at`: the line of its pending queries' rows, lent a face's
    /// `MAX_PENDING_QUERIES`, and its handle to the key arena. The registry is written as
    /// [`Default`] makes one before it is placed or lent, since a deadline of none and the build's
    /// key gate are not zero bytes.
    pub const fn places(at: usize) -> crate::bounded::RegionLines<REPLY_REGISTRY_LINES> {
        crate::bounded::RegionLines::EMPTY
            .seq(
                crate::bounded::SeqPlace::of_room::<Pending<C, P>, { caps::MAX_PENDING_QUERIES }>(
                    at.wrapping_add(core::mem::offset_of!(Self, pending)),
                )
                .counted(crate::bounded::RowCount::Queries),
            )
            .keys_at(at.wrapping_add(core::mem::offset_of!(Self, keys)))
    }
}

impl<C: ReplySink, P: Storage> ReplyRegistry<C, P> {
    /// Hold the registry to the `MAX_PENDING_QUERIES` its creator resolved: a registration that
    /// would leave more queries pending than `quota` admits is refused
    /// ([`RegisterError::TableFull`]), and the queries already pending are kept, as a lowered
    /// soft limit keeps what it holds.
    pub fn limit_to(&mut self, quota: crate::limits::MaxPendingQueriesHeld) {
        self.quota = quota;
    }

    /// Hold the registry to the `MAX_KEYEXPR_BYTES` its creator resolved: a query asked under a
    /// keyexpr longer than `quota` admits, whose replies are gated on it, is refused
    /// ([`RegisterError::KeyexprTooLong`]), as a fixed row that cannot hold it refuses it.
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.key_quota = quota;
    }

    /// How the registry reads a Response from a peer: the receive side of shared memory.
    pub fn receive_mut(&mut self) -> &mut ReplyReceive {
        &mut self.receive
    }

    /// Replace the gate that decides which keys a reply from a peer may be on; it starts as what the
    /// build's `key-set` policy states. A closed image gives the gate over its own table, the one its
    /// subscriber table holds. The counts of the gate it replaces are not carried over.
    pub fn set_key_gate(&mut self, gate: KeyGate<'static>) {
        self.key_gate = gate;
    }

    /// How many replies from a peer the key gate dropped, by reason.
    pub const fn key_gate_refused(&self) -> crate::key_gate::Refused {
        self.key_gate.refused()
    }

    /// transport-shm -- install the resolver a reply's shared-memory slices are read
    /// through ([`ReplyReceive::set_shm_resolver_shared`]).
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_resolver_shared(
        &mut self,
        resolver: alloc::sync::Arc<dyn crate::extshm::ShmResolver + Send + Sync>,
    ) {
        self.receive.set_shm_resolver_shared(resolver);
    }

    /// transport-shm -- restamp the live negotiated capability
    /// ([`ReplyReceive::set_shm_negotiated`]).
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_negotiated(&mut self, negotiated: bool) {
        self.receive.set_shm_negotiated(negotiated);
    }

    /// transport-shm -- install or withdraw the means of acknowledging the peer's
    /// shared-memory slices ([`ReplyReceive::set_shm_handoff_shared`]).
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_handoff_shared(
        &mut self,
        handoff: Option<alloc::sync::Arc<dyn crate::extshm::ShmHandoff>>,
    ) {
        self.receive.set_shm_handoff_shared(handoff);
    }

    /// transport-shm -- replies dropped because a slice did not resolve.
    #[cfg(feature = "transport-shm")]
    pub fn shm_unresolved_drops(&self) -> u64 {
        self.receive.shm_unresolved_drops()
    }

    /// transport-shm -- replies dropped because a descriptor arrived on a session
    /// that never negotiated shared memory.
    #[cfg(feature = "transport-shm")]
    pub fn shm_unnegotiated_drops(&self) -> u64 {
        self.receive.shm_unnegotiated_drops()
    }

    /// R311gb-3c — register a pending z_get with an explicit
    /// [`ReplySink`]. The seam-native registration entry point: works on
    /// every profile (`C = BoxedReplySink` heap closures on AP, a
    /// consumer-supplied closed `enum` on MCU). The `alloc`-only
    /// `register` convenience wrapper funnels
    /// through here after wrapping the `on_reply` + `on_final` closures in
    /// a `BoxedReplySink`.
    ///
    /// `expected_finals` mirrors zenoh-pico's
    /// `_z_pending_query_t._remaining_finals` slot
    /// (`vendor/zenoh-pico/src/session/query.c:222-256`): one for a
    /// pure-wire (`Locality::Remote`) z_get expecting one peer
    /// `ResponseFinal`; one for a pure-loopback
    /// (`Locality::SessionLocal`) z_get expecting one synthetic
    /// final from [`Self::deliver_local_final`]; two for a
    /// `Locality::Any` z_get with at least one local queryable AND a
    /// wire branch.
    ///
    /// The returned [`ReplyHandle`] is the rid wrapped — exposed so
    /// callers that allocate rids opaquely (e.g. a future
    /// `z_get_builder` adapter) can carry the rid without leaking
    /// the integer all the way back to user code.
    ///
    /// R311gb (Track 2) — fallible on the no-alloc backing: a pending
    /// registration past [`caps::MAX_PENDING_QUERIES`] is rejected with
    /// [`RegisterError::TableFull`] (fail-fast, no silent drop). On
    /// every backing a registration past the quota the creator stated
    /// ([`Self::limit_to`]) is refused as a full table.
    /// R311y833 — `accept` is REQUIRED, and there is deliberately no shorter
    /// overload that omits it. zenoh states the matching-keyexpr guarantee as
    /// part of `get()`'s own contract (`zenoh/src/api/session.rs:1181`), so a
    /// registration that cannot say which keyexpr it was asked under cannot
    /// keep it. A caller that genuinely accepts anything passes
    /// [`ReplyAcceptance::Any`], which reads as the decision it is; before
    /// y833 that was the silent default and every wz `Session::query`
    /// delivered replies both upstreams drop.
    ///
    /// Fails with [`RegisterError::KeyexprTooLong`] when a
    /// [`ReplyAcceptance::Matching`] keyexpr is longer than the quota the creator
    /// stated ([`Self::limit_keys_to`]), or than [`caps::MAX_KEYEXPR_BYTES`] on the
    /// no-alloc backing — see
    /// `ReplyAcceptance::store` (private) for why refusing beats truncating.
    pub fn register_sink(
        &mut self,
        rid: crate::wire_id::RequestId,
        expected_finals: u32,
        deadline_ms: Option<u64>,
        accept: ReplyAcceptance<'_>,
        sink: C,
    ) -> Result<ReplyHandle, RegisterError>
    where
        P: SeqsGrow,
    {
        let accept = accept.store(&self.keys, self.key_quota)?;
        if !self.has_room() {
            return Err(RegisterError::TableFull);
        }
        if let Some(deadline_ms) = deadline_ms {
            self.due_ms = self.due_ms.min(deadline_ms);
        }
        self.pending
            .push(Pending {
                rid,
                remaining_finals: expected_finals,
                deadline_ms,
                sink,
                accept,
            })
            .map_err(|_| RegisterError::TableFull)?;
        Ok(ReplyHandle(rid))
    }

    /// Whether a query asked under `rid` is pending.
    pub fn awaits(&self, rid: crate::wire_id::RequestId) -> bool {
        self.row_of(rid).is_some()
    }

    /// Drop every pending query without firing its final: what the loss of the face the queries
    /// were asked of does to them, each sink's drop being its end. The rows stay the table's.
    pub fn clear(&mut self) {
        self.pending.clear();
        self.due_ms = u64::MAX;
    }

    /// Whether one more query may be held pending: inside the quota its creator stated and in a
    /// row its storage has free. A table lent no rows has none, so a get it cannot hold is refused
    /// before anything is put in it.
    pub fn has_room(&self) -> bool {
        self.pending.free_slots() > 0
            && self
                .quota
                .admits_in::<P>(self.pending.len().saturating_add(1))
    }

    /// Remove a previously-registered pending entry by rid. Returns
    /// `true` if at least one entry was removed. Removes every entry
    /// matching the rid (the duplicate-rid registration shape is
    /// supported on `register`; symmetric on `unregister`). Idempotent
    /// — calling on a rid that was never registered or already
    /// fired-and-removed returns `false` without panicking.
    pub fn unregister(&mut self, rid: crate::wire_id::RequestId) -> bool {
        let before = self.pending.len();
        let due_ms = self.due_ms;
        let mut held_due = false;
        self.pending.retain(|p| {
            let keep = p.rid != rid;
            held_due |= !keep && p.deadline_ms == Some(due_ms);
            keep
        });
        if held_due {
            self.rearm_due();
        }
        before != self.pending.len()
    }

    /// Drop the first pending entry whose sink `pick` names, without firing its final: what the
    /// cancellation of the get the sink is a leg of does to it, the sink's drop being the leg's end.
    /// Whether one was dropped.
    pub fn unregister_first(&mut self, mut pick: impl FnMut(&C) -> bool) -> bool {
        let Some(at) = self.pending.iter().position(|entry| pick(&entry.sink)) else {
            return false;
        };
        let Some(entry) = self.pending.take(at) else {
            return false;
        };
        let held_due = entry.deadline_ms == Some(self.due_ms);
        drop(entry);
        if held_due {
            self.rearm_due();
        }
        true
    }

    /// Number of currently-pending registrations.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether the registry holds any pending registration.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// The row the next entry is held in: what a table whose request ids each name one entry puts
    /// in the id of the entry it is about to hold ([`crate::wire_id::request_id_at`]).
    pub fn next_row(&self) -> usize {
        self.pending.len()
    }

    /// The row of the entry `rid` names, in a table whose ids each name one entry: the row the
    /// id carries when the entry is still in it, else the first entry of the id. An entry moves
    /// only toward the front, when one before it ends, so the carried row is read first and the
    /// walk is the case of an earlier end. The id is compared whole, so a row held again under a
    /// later serial is not named by the id of the entry it held before.
    fn row_of(&self, rid: crate::wire_id::RequestId) -> Option<usize> {
        let carried = crate::wire_id::request_row(rid);
        if self
            .pending
            .get(carried)
            .is_some_and(|entry| entry.rid == rid)
        {
            return Some(carried);
        }
        self.pending.iter().position(|entry| entry.rid == rid)
    }

    /// Hand a reply from a peer to the one entry its id names (`Self::row_of`), through the key
    /// gate and the entry's accepted keys as `Self::fire_replies_for` hands it: whether the
    /// entry was handed it. For a table whose ids each name one entry; a table whose ids its
    /// callers chose, two of which may share one, hands a reply to each ([`Self::dispatch_borrowed`]).
    pub fn reply_to_one(&mut self, reply: &ReplyRef<'_>) -> bool {
        if !reply.admitted_by(&mut self.key_gate) {
            return false;
        }
        let Some(at) = self.row_of(reply.rid) else {
            return false;
        };
        let Some(entry) = self.pending.get_mut(at) else {
            return false;
        };
        if !entry.accept.admits(reply) {
            return false;
        }
        entry.sink.on_reply(reply);
        true
    }

    /// A Final for the one entry `rid` names (`Self::row_of`): it owes one fewer, and the last
    /// ends it, as `Self::fire_final_for` ends an entry. An entry that owes none is left alone.
    pub fn final_to_one(&mut self, rid: crate::wire_id::RequestId) {
        let Some(at) = self.row_of(rid) else {
            return;
        };
        let Some(entry) = self.pending.get_mut(at) else {
            return;
        };
        match entry.remaining_finals.checked_sub(1) {
            Some(0) => {}
            Some(left) => {
                entry.remaining_finals = left;
                return;
            }
            None => return,
        }
        let Some(mut entry) = self.pending.take(at) else {
            return;
        };
        let held_due = entry.deadline_ms == Some(self.due_ms);
        entry.sink.on_final(rid);
        if held_due {
            self.rearm_due();
        }
    }

    /// Route an inbound `Response` through the pending table.
    ///
    /// - The Response's keyexpr is resolved through
    ///   `peer_keyexpr_table` (the shared mapping populated by the
    ///   subscriber side's `absorb_declare` from inbound
    ///   `Declare(DeclKexpr)`). The composition rule mirrors
    ///   `crate::query::QueryPeer::dispatch_request`:
    ///   `id == 0` → suffix verbatim; `id != 0` → `table[id]` +
    ///   optional suffix. Un-resolvable mapping ids drop the
    ///   dispatch silently rather than firing on a partial keyexpr.
    /// - Each pending entry whose `rid == response.request_id`
    ///   fires once, in registration order. The pending entry stays
    ///   in the table — `Response(Reply|Err)` does NOT terminate the
    ///   chain; only `ResponseFinal` does (via
    ///   [`Self::dispatch_response_final`]).
    /// - `ResponseVariant::Default { tag, .. }` arms — which the
    ///   codec surfaces when the inner-body MID falls outside
    ///   `{Reply, Err}` — are dropped silently. This matches
    ///   zenoh-pico's `_z_handle_response` dispatch which only
    ///   recognises the Reply / Err inner MIDs and treats other tags
    ///   as wire-spec violations to be ignored at the application
    ///   layer (the transport FSM's framing path is responsible for
    ///   surfacing them as `FramingError` if needed).
    ///
    /// R311dy — `codec-response`-gated: the `&ResponseOwned` parameter
    /// type lives in the `codec-response` codec_group, so the wire
    /// dispatch entry point elides in a `codec-response`-OFF subset
    /// (the loopback `deliver_local_reply` keeps the registry useful).
    #[cfg(all(feature = "codec-response", feature = "alloc"))]
    pub fn dispatch_response<'a, PS: Storage, OS: Storage>(
        &mut self,
        response: &ResponseOwned,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        self.dispatch_response_with(response, peer_keyexpr_table.into(), None);
    }

    /// [`Self::dispatch_response`] for a reply whose Put value the caller has read already into
    /// `payload`. A router node reads the chunk of shared memory a reply to its own session names
    /// while the pass that routes the reply holds it, with a reference of its own, as it reads a
    /// publication for its own subscribers; that pass took the reference the sender made for the
    /// node, so the chunk is not to be read a second time here. `payload` is delivered as the
    /// value of a Put reply and let go for any other, and a reply that routing cannot place
    /// settles nothing, since nothing of it is owed any more.
    #[cfg(all(feature = "codec-response", feature = "alloc"))]
    pub fn dispatch_response_read<'a, PS: Storage, OS: Storage>(
        &mut self,
        response: &ResponseOwned,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        payload: crate::link::RxBytes,
    ) {
        self.dispatch_response_with(response, peer_keyexpr_table.into(), Some(payload));
    }

    /// The dispatch of a `Response`, its Put value being `read` when the caller read it and the
    /// response's own otherwise.
    #[cfg(all(feature = "codec-response", feature = "alloc"))]
    fn dispatch_response_with<PS: Storage, OS: Storage>(
        &mut self,
        response: &ResponseOwned,
        peer_keyexpr_table: MappingSpaces<'_, PS, OS>,
        read: Option<crate::link::RxBytes>,
    ) {
        if let Some(inbound) = self
            .receive
            .inbound_reply(response, peer_keyexpr_table, read)
        {
            self.fire_replies_for(&inbound.record(), true);
        }
    }

    /// Route an inbound `ResponseFinal` through the pending table.
    /// Every pending entry whose `rid == response_final.request_id`
    /// fires its `on_final` callback exactly once and is then removed
    /// from the table. Duplicate-rid registrations all fire (in
    /// registration order) and all are removed in the same dispatch.
    /// Unknown rids drop silently.
    #[cfg(all(feature = "codec-response-final", feature = "alloc"))]
    pub fn dispatch_response_final(&mut self, response_final: &ResponseFinalOwned) {
        self.fire_final_for(response_final.request_id);
    }

    /// R239 — loopback delivery of an in-process reply: an owned [`InboundReply`], or a
    /// reply read where its responder described it (`LocalReplyView`).
    /// Used by `crate::session::Session::query`'s loopback branch to
    /// fan a `QueryReply` (produced by a local queryable through
    /// `crate::query::QueryableRegistry::local_query`) into every
    /// pending registration whose `rid` matches, mirroring exactly
    /// the wire-arrival fan in `Self::dispatch_response` without the
    /// wire-decode + keyexpr-resolution prefix (the loopback caller
    /// already knows the literal). Single dispatch path — wire and
    /// loopback origins fire through the same
    /// `Self::fire_replies_for` helper so the per-entry behaviour
    /// (multiple registrations on the same rid, entry retained until
    /// Final) is identical across origins.
    #[cfg(feature = "alloc")]
    pub fn deliver_local_reply(&mut self, reply: &ReplyRef<'_>) {
        self.fire_replies_for(reply, false);
    }

    /// R311gb (Track 2) — no-heap fire entry for the reply plane: deliver
    /// a borrowed [`ReplyRef`] to every pending entry whose `rid`
    /// matches, firing each sink's `on_reply` once. Borrow-driven (no
    /// owned `InboundReply` materialization), so it is the MCU no-heap
    /// reply path; the `alloc` loopback (`deliver_local_reply`)
    /// and the wire path (`dispatch_response`)
    /// funnel their replies, each a `ReplyRef`, through
    /// the same `fire_replies_for` matcher (one
    /// SSOT). The terminal `on_final` no-heap entry is
    /// [`deliver_local_final`](Self::deliver_local_final) (a `Copy` rid
    /// scalar). Returns the count of sinks fired.
    pub fn dispatch_borrowed(&mut self, reply: &ReplyRef<'_>) -> usize {
        self.fire_replies_for(reply, true)
    }

    /// R239 — loopback delivery of an in-process `ResponseFinal`-
    /// equivalent. Used by `crate::session::Session::query`'s
    /// loopback branch after the queryable callbacks have emitted all
    /// their replies through `Self::deliver_local_reply`; this call
    /// fires the matching `on_final` callbacks and removes the pending
    /// entries from the table, matching the wire-arrival behaviour in
    /// `Self::dispatch_response_final` exactly (single dispatch path
    /// via `Self::fire_final_for`).
    pub fn deliver_local_final(&mut self, rid: crate::wire_id::RequestId) {
        self.fire_final_for(rid);
    }

    /// The link these entries were asked over is gone: end every pending entry as a final that
    /// came over the wire would, whatever its deadline, and return how many it ended.
    ///
    /// Nothing else ends them. The remote cannot send the final over a link that is down, and
    /// the deadline sweep belongs to the drive loop of the link, which has stopped; an entry
    /// left in the table keeps the callback of its get, and that callback is what the asker waits
    /// for the drop of, so the get would wait for ever. Upstream ends them when it closes the
    /// face (`zenoh/src/net/routing/dispatcher/face.rs` @ `finalize_pending_queries(&self.tables, &mut state);`),
    /// and the replies the get already had stand.
    pub fn finish_all(&mut self) -> usize {
        let mut ended = 0usize;
        let mut at = 0;
        while let Some(mut entry) = self.pending.take_next_where(&mut at, |_| true) {
            let rid = entry.rid;
            entry.sink.on_final(rid);
            // At most the table's rows.
            ended = ended.saturating_add(1);
        }
        self.due_ms = u64::MAX;
        ended
    }

    /// R261 — fire [`crate::reply_sink::ReplySink::on_timeout`] + drop every
    /// pending entry whose caller-supplied `deadline_ms` is at or before
    /// `now_ms`. Returns the number of pending entries swept (zero if no entry
    /// has timed out, which is the common case when the production sweep runs on
    /// every drive_session iteration).
    ///
    /// R311y323 — R261's OPAQUE-CAUSE PICK IS REVERSED AND ITS CARRY IS
    /// DISCHARGED. This doc read: "the callback cannot distinguish 'timed out'
    /// from a normal Final via the rid argument ... Future rounds may extend
    /// `FinalCallback` to carry an explicit `FinalCause` enum if a concrete user
    /// need arises (R261 carry)." The concrete need was parity: zenoh does not
    /// close a timed-out query quietly — it synthesizes `Err(ReplyError::new(
    /// "Timeout", ..))` to the caller (api/session.rs), and so does its
    /// liveliness twin, and so does a wz ROUTER on a reaped branch
    /// (`synthesize_expired_query_returns`). The local leg was the last one
    /// staying silent.
    ///
    /// The reversal deliberately did NOT take R261's proposed shape. A
    /// `FinalCause` enum on the final would have been a wz invention; zenoh
    /// models the cause as a synthetic Err REPLY that PRECEDES the terminator.
    /// So the sweep fires `on_timeout`, whose default synthesizes exactly that
    /// ([`crate::reply_sink::timeout_reply`]) and then the final. A caller no
    /// longer has to infer the cause from its own outstanding-rid map; one that
    /// ignores replies still sees the final, so the stream-terminated reading
    /// stays valid.
    ///
    /// Entries with `deadline_ms == None` (the never-expire path — see the
    /// `deadline_ms` field doc for its R311y326 producer set, which no longer
    /// includes a default `Session::query` on a `query-timeout` build) are
    /// skipped — they remain pending across an arbitrary number of sweep passes
    /// until a wire or loopback Final actually arrives. Idempotent: a second
    /// `sweep_timed_out` call with the same `now_ms` returns 0
    /// (everything that could have expired already did).
    ///
    /// `now_ms` is supplied by the caller (typically
    /// `clock.now_monotonic_ms()`) so the registry test surface
    /// remains deterministic — a unit test can drive the sweep with a
    /// hand-picked `now_ms` value without needing to advance a real
    /// clock or mock TimeSource.
    pub fn sweep_timed_out(&mut self, now_ms: u64) -> usize {
        // Same take-then-fire pattern as fire_final_for: the
        // borrow-checker forbids calling the captured on_final while a
        // &mut self.pending iteration is active, so we take one expired
        // entry out and fire it after the take releases the borrow. This also
        // ensures a panicking on_final does NOT leave a half-swept entry
        // in the registry — the entry has already been removed
        // from self.pending by the time its callback runs.
        // R311ig — no-alloc take-then-fire via the shared
        // `BoundedVec::take_next_where` seam: one expired entry at a time
        // (removed from self.pending), then fire it, so a panicking on_final
        // cannot leave a half-swept entry behind and the frame holds one
        // entry and not the table of them.
        let mut swept = 0usize;
        let mut at = 0;
        while let Some(mut entry) = self.pending.take_next_where(
            &mut at,
            |entry| matches!(entry.deadline_ms, Some(d) if d <= now_ms),
        ) {
            swept = swept.saturating_add(1);
            let rid = entry.rid;
            // R311y323 — `on_timeout`, NOT a bare `on_final`: an expired query
            // synthesizes `Err("Timeout")` before its final, so a caller can tell
            // a timeout from a peer's normal completion. zenoh does the same
            // (its timeout task calls back `Err(ReplyError::new("Timeout", ..))`
            // rather than closing quietly); before y323 wz fired the bare final
            // and the two were indistinguishable.
            //
            // NO cfg GATE HERE, and none is possible: this crate does not declare
            // `query-timeout` (it is a wz-runtime-tokio TERMINAL feature — ask
            // cargo, not memory), so the last hop that KNOWS is the runtime. The
            // gate is the arming, not the sweep.
            //
            // R311y325 — this used to add that `deadline_ms` "is armed only from
            // `effective_timeout_ms()` ... so no entry here can ever carry a
            // deadline and this loop stays empty by construction". RETRACTED: the
            // "only" is false. `register` / `register_sink` are pub and ungated
            // (this crate cannot gate them), so ANY consumer can arm a deadline
            // without passing the accessor — and one does: wz-ap-demo computes
            // `deadline_ms` straight off its `--query-timeout-ms` flag and calls
            // `replies.register(..)` directly (`wz-ap-demo/src/runner.rs:278-281`;
            // that crate has ZERO `query-timeout` cfg sites). What IS true is the
            // narrower claim: the deadline `Session::query` / the aliased get path
            // arm is gated, because THOSE two sites read `effective_timeout_ms()`
            // (`session/mod.rs:1930`, `:2209`). The registry itself makes no such
            // guarantee. The generalisation was the R311y323 shape this round
            // names: true of the path the author was looking at, false of its
            // siblings.
            entry.sink.on_timeout(rid);
        }
        self.rearm_due();
        swept
    }

    /// The earliest deadline of a pending entry, `u64::MAX` when none has one: a sweep before it
    /// ends nothing, and its holder may pass it over ([`Self::sweep_timed_out`]). Kept as the
    /// entries come and go, so it is [`Self::next_deadline_ms`] read without a walk.
    pub fn due_ms(&self) -> u64 {
        self.due_ms
    }

    /// Work [`Self::due_ms`] out again from the entries left, after one that held it left.
    fn rearm_due(&mut self) {
        self.due_ms = self.next_deadline_ms().unwrap_or(u64::MAX);
    }

    /// R311y296 — the EARLIEST absolute deadline among the pending
    /// entries, or `None` when nothing is pending with a deadline.
    ///
    /// The read-side companion to [`Self::sweep_timed_out`]: the sweep
    /// answers "what has expired by `now_ms`", this answers "when is
    /// the next thing due". A driver that owns a wake `select!` folds
    /// this into its deadline `min` so it wakes exactly when a pending
    /// query is due, rather than discovering the expiry on whatever
    /// unrelated cadence its other deadlines happen to impose.
    ///
    /// That difference is the reason this exists rather than the
    /// callers polling: `wz-capi-pico`'s C-ABI binding may only run its
    /// C callbacks on the drive thread (its closure contexts are not
    /// `Sync` across an arbitrary thread), so it cannot sweep from a
    /// peer task; and the drive loop's own Established cadence is the
    /// keepalive wake — `keepalive_interval_ms`, i.e. ~3333 ms for a
    /// 10 s lease. Without this the loop would honour a caller's
    /// `timeout_ms = 100` up to 33x late. `deadline_ms` is private to
    /// `Pending`, so no accessor could be composed from outside.
    ///
    /// Entries with `deadline_ms == None` (the never-expire path; see the
    /// `deadline_ms` field doc for its R311y326 producer set) are skipped,
    /// exactly as the sweep skips them: they impose no wake. `O(n)` over a table
    /// bounded by
    /// [`caps::MAX_PENDING_QUERIES`], and read once per wake-arm.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.pending
            .iter()
            .filter_map(|entry| entry.deadline_ms)
            .min()
    }

    /// R239 — shared reply fan body for wire ([`Self::dispatch_response`])
    /// and loopback ([`Self::deliver_local_reply`]) origins. Each
    /// pending entry whose `rid == inbound.rid` fires its `on_reply`
    /// callback once; the entry stays in the table (only `Final`
    /// removes it). Mirrors the R238 `fire_matching_queryables` split
    /// on the queryable side.
    /// R311gb (Track 2) — takes the borrowed [`ReplyRef`] (the no-heap
    /// delivery currency) so both the owned-`InboundReply` callers (wire +
    /// `alloc` loopback, which lend its `record()`)
    /// and the no-heap [`dispatch_borrowed`](Self::dispatch_borrowed)
    /// share one matcher. Returns the count of sinks fired.
    /// R311y833 — the reply-keyexpr acceptance gate runs HERE, at the shared
    /// fan, which is what makes it origin-blind: a reply keyed outside the
    /// query is refused identically whether it arrived off the wire
    /// ([`Self::dispatch_response`]), through the in-process loopback
    /// ([`Self::deliver_local_reply`]) or through the no-heap borrowed path
    /// ([`Self::dispatch_borrowed`]). Upstream places it at the same seam —
    /// zenoh in its `ResponseBody::Reply` dispatcher
    /// (`zenoh/src/api/session.rs:2845-2854`), pico in
    /// `_z_trigger_query_reply_partial`
    /// (`vendor/zenoh-pico/src/session/query.c:121`) — and pico places it
    /// AHEAD of consolidation, which is why it is here rather than in a sink
    /// decorator. A refused reply is not counted as fired: the return value is
    /// the number of callers that actually saw it.
    ///
    /// A closed key set also drops a reply a PEER sent on a key outside the set, at the same seam,
    /// so no path skips it: an error reply names no key and a reply of the application's own
    /// (loopback) is not a peer's, so neither is gated.
    fn fire_replies_for(&mut self, reply: &ReplyRef<'_>, from_peer: bool) -> usize {
        if from_peer && !reply.admitted_by(&mut self.key_gate) {
            return 0;
        }
        let rid = reply.rid;
        let mut fired: usize = 0;
        for pending in self.pending.iter_mut() {
            if pending.rid == rid && pending.accept.admits(reply) {
                pending.sink.on_reply(reply);
                fired = fired.saturating_add(1);
            }
        }
        fired
    }

    /// R239 — shared final fan body for wire
    /// ([`Self::dispatch_response_final`]) and loopback
    /// ([`Self::deliver_local_final`]) origins. Decrements each
    /// matching entry's `remaining_finals` counter; entries that
    /// reach zero fire their `on_final` callback in registration
    /// order and are dropped from the table. Entries whose counter
    /// is still positive remain pending — this is the
    /// `Locality::Any` two-final case (one loopback final + one peer
    /// final must both arrive before the application sees the user
    /// `on_final`). Duplicate-rid registrations are processed
    /// independently (each entry decrements its own counter).
    /// Unknown rids drop silently — the partition fires zero entries
    /// and the keep vec equals the pre-call pending vec.
    ///
    /// Mirrors zenoh-pico's `_z_trigger_query_reply_final`
    /// (`vendor/zenoh-pico/src/session/query.c:222-256`): `if
    /// (pen_qry->_remaining_finals > 0) { pen_qry->_remaining_finals--;
    /// } bool do_finalize = (pen_qry->_remaining_finals == 0);`.
    fn fire_final_for(&mut self, rid: crate::wire_id::RequestId) {
        // Take ownership of each matching entry that reaches zero, one
        // at a time, and leave the rest (decremented but non-zero, or
        // non-matching) in place. Vec::retain would force us to mutate
        // the callback in-place which the borrow checker rejects (we
        // need to call `(on_final)(rid)` which requires `&mut Pending`);
        // we instead take an entry out and fire it after the take
        // releases the &mut self.pending borrow.
        // R311ig — no-alloc take-then-fire via the shared
        // `BoundedVec::take_next_where` seam (see `sweep_timed_out`); the
        // extract predicate mutates the entry (decrement remaining_finals)
        // and extracts only when it reaches zero. Order-preserving (matters
        // for the documented duplicate-rid registration-order final firing).
        // One entry in the frame and not the table of them: this is the
        // function the final of every get passes through.
        let due_ms = self.due_ms;
        let mut held_due = false;
        let mut at = 0;
        while let Some(mut entry) = self.pending.take_next_where(&mut at, |entry| {
            // An entry of this rid that still owes a Final owes one fewer; the last one ends it.
            match entry.remaining_finals.checked_sub(1) {
                Some(left) if entry.rid == rid => {
                    entry.remaining_finals = left;
                    left == 0
                }
                _ => false,
            }
        }) {
            held_due |= entry.deadline_ms == Some(due_ms);
            entry.sink.on_final(rid);
        }
        if held_due {
            self.rearm_due();
        }
    }

    /// Drain a `Vec<NetworkMessage>` (typically the
    /// `FramePayload.messages` field surfaced by
    /// `crate::session_glue::drive_session_until_terminal`) through
    /// the pending table. Each `NetworkMessage::Response` routes via
    /// `Self::dispatch_response`; each `NetworkMessage::ResponseFinal`
    /// routes via `Self::dispatch_response_final`. Other variants
    /// (Push / Request / Declare / Interest / Oam / Unknown) are
    /// no-ops here.
    #[cfg(feature = "alloc")]
    pub fn dispatch_messages<'a, PS: Storage, OS: Storage>(
        &mut self,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        // R311s / R311dy — `NetworkMessage::{Response,ResponseFinal}` are
        // cfg-gated on `codec-response` / `codec-response-final`; the
        // dispatch arms match. `peer_keyexpr_table` is consumed only by
        // the `codec-response` (Response) arm, so it is silenced whenever
        // `codec-response` is OFF. The whole dispatch loop gates on
        // `any(codec-response, codec-response-final)` so a build with
        // neither does not leave a single-pattern `match` (clippy) — it
        // is a clean no-op while the signature stays stable (R311g1).
        #[cfg(not(feature = "codec-response"))]
        let _ = peer_keyexpr_table;
        #[cfg(not(any(feature = "codec-response", feature = "codec-response-final")))]
        let _ = messages;
        #[cfg(any(feature = "codec-response", feature = "codec-response-final"))]
        for message in messages {
            match message {
                #[cfg(feature = "codec-response")]
                NetworkMessage::Response(resp) => {
                    self.dispatch_response(resp, peer_keyexpr_table);
                }
                #[cfg(feature = "codec-response-final")]
                NetworkMessage::ResponseFinal(rf) => {
                    self.dispatch_response_final(rf);
                }
                _ => {}
            }
        }
    }

    /// One record lent where its frame lies: a Response delivered as a view over the frame, a
    /// ResponseFinal by the owned form's rule (`dispatch_response_final`), which reads the request
    /// id and nothing else of it; a record of any other kind is another plane's. What a dispatch
    /// that tells the record's kind hands a reply to.
    // Out of line, for the stack: the observer's fan (`SlotObserverOf::dispatch_event_among`)
    // calls each plane in turn, and each plane's temporaries stay in a frame of its own.
    #[inline(never)]
    #[cfg(all(
        feature = "storage-profile",
        any(
            feature = "codec-response",
            all(feature = "codec-frame", feature = "codec-response-final")
        )
    ))]
    pub fn dispatch_record<'a, PS: Storage, OS: Storage>(
        &mut self,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
    ) {
        #[cfg(feature = "codec-response")]
        if let Some(response) = record.response_read() {
            self.dispatch_response_in_place(
                response,
                MappingSpaces::from_sender(peer_keyexpr_table.into(), record.sender()),
                Reach::Every,
            );
        }
        // Read only by a Response, which a build that reads none off the wire has not.
        #[cfg(not(feature = "codec-response"))]
        let _ = peer_keyexpr_table;
        #[cfg(all(feature = "codec-frame", feature = "codec-response-final"))]
        if let Some(response_final) = record.response_final() {
            self.fire_final_for(response_final.request_id);
        }
    }

    /// A Response or a ResponseFinal the in-place receive path lent, for a table whose request
    /// ids each name one entry ([`crate::wire_id::request_id_at`]): read off the view its decode
    /// made and handed to the entry its id names, read in the row the id carries before any walk
    /// ([`Self::reply_to_one`], [`Self::final_to_one`]). A dispatch that tells a record's kind
    /// hands a reply here and to no other plane; a record of another kind is not this table's.
    #[cfg(all(
        feature = "storage-profile",
        any(
            feature = "codec-response",
            all(feature = "codec-frame", feature = "codec-response-final")
        )
    ))]
    pub fn dispatch_lent_reply<PS: Storage, OS: Storage>(
        &mut self,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        spaces: MappingSpaces<'_, PS, OS>,
    ) {
        #[cfg(feature = "codec-response")]
        if let Some(response) = record.response_read() {
            self.dispatch_response_in_place(
                response,
                MappingSpaces::from_sender(spaces, record.sender()),
                Reach::One,
            );
        }
        #[cfg(not(feature = "codec-response"))]
        let _ = spaces;
        #[cfg(all(feature = "codec-frame", feature = "codec-response-final"))]
        if let Some(response_final) = record.response_final() {
            self.final_to_one(response_final.request_id);
        }
    }
}

/// Which entries of a table a reply from a peer is handed to.
#[cfg(all(feature = "storage-profile", feature = "codec-response"))]
#[derive(Clone, Copy)]
enum Reach {
    /// Every entry of its id, in their order: a table whose ids its callers chose, two of which
    /// may share one.
    Every,
    /// The one entry its id names: a table whose ids each name one
    /// ([`ReplyRegistry::reply_to_one`]).
    One,
}

#[cfg(all(feature = "storage-profile", feature = "codec-response"))]
impl<C: ReplySink, P: Storage> ReplyRegistry<C, P> {
    /// Hand `reply`, from a peer, to the entries `reach` names: how many were handed it.
    fn fire_to(&mut self, reply: &ReplyRef<'_>, reach: Reach) -> usize {
        match reach {
            Reach::Every => self.fire_replies_for(reply, true),
            Reach::One => usize::from(self.reply_to_one(reply)),
        }
    }
}

/// R311gb-3c — AP / `alloc`-profile convenience constructors. The
/// closure-taking `register` wrapper lives here (on the `BoxedReplySink`
/// instantiation only) because it heap-boxes the `on_reply` + `on_final`
/// closures via [`BoxedReplySink`]; the no-`alloc` profile registers a
/// consumer-supplied sink through the generic
/// [`register_sink`](ReplyRegistry::register_sink) instead. Mirror of
/// [`crate::pubsub::SubscriberRegistry`]'s `BoxedSink` convenience block.
///
/// R311gb (Track 2) — gated on `alloc` only: the convenience wrapper
/// funnels through the un-gated `register_sink`, so the AP register
/// surface composes in any `alloc` subset (`BoxedReplySink` is itself
/// `alloc`-gated).
/// R311y321 — the AP registry's sink type is now
/// `ConsolidatingSink<BoxedReplySink>` rather than a bare `BoxedReplySink`.
///
/// WHY THE WRAPPER IS UNIVERSAL rather than installed only on consolidating
/// z_gets: `ReplyRegistry<C>` stores ONE `C` for every pending, so "some
/// pendings consolidate" is not representable by mixing types — the wrapper goes
/// on all of them and `ConsolidationMode::None` makes it a passthrough. That
/// keeps the registry generic-over-one-sink (the R311gb-3c DIP seam) instead of
/// growing a per-entry `dyn` or an `Option<Cache>` field on `Pending`, which is
/// exactly the shape the apply-half plan ruled out: `Pending` stays
/// byte-identical and the no-alloc profile, which composes its own closed-`enum`
/// sink, never instantiates this impl at all.
#[cfg(feature = "alloc")]
impl ReplyRegistry<ConsolidatingSink<BoxedReplySink>> {
    /// New empty AP registry backed by heap-boxed closures
    /// ([`BoxedReplySink`]), each wrapped in a [`ConsolidatingSink`]. The
    /// inferring shorthand for
    /// [`with_sink_backing`](ReplyRegistry::with_sink_backing):
    /// `ReplyRegistry::new()` fixes `C` so the closure-taking
    /// [`register`](Self::register) wrapper is in reach without a turbofish.
    pub fn new() -> Self {
        Self::with_sink_backing()
    }

    /// Register a pending z_get with `on_reply` + `on_final` closures.
    /// The `on_reply` closure receives `&ReplyRef<'_>` (resolved
    /// keyexpr / kind / payload / err-encoding) — the R311gb-3c seam
    /// contract replaces the prior owned `&InboundReply`; this is the
    /// `feedback_signature_stability` wire-data principled exemption,
    /// taken so one registry backs both heap and no-heap profiles. The
    /// `on_final` closure receives the bare `rid`. Both are heap-boxed
    /// via [`BoxedReplySink`].
    ///
    /// `on_reply` fires once per inbound `Response(Reply|Err)` whose
    /// `request_id == rid`; `on_final` fires exactly once — when the
    /// entry's `expected_finals` counter reaches zero, after which the
    /// entry is auto-unregistered. See
    /// [`register_sink`](Self::register_sink) for the `expected_finals`
    /// semantics.
    ///
    /// R311y833 — `accept` threads through unchanged to
    /// [`register_sink`](Self::register_sink); see it for why the parameter is
    /// required rather than defaulted.
    ///
    /// Admission is a partial operation, so this returns what
    /// [`register_sink`](Self::register_sink) returns on every backing, for
    /// the reason [`crate::pubsub::SubscriberRegistry::register`] gives: a
    /// fixed backing fills, and a growable one is held to the quota its
    /// creator stated ([`Self::limit_to`]).
    pub fn register(
        &mut self,
        rid: crate::wire_id::RequestId,
        expected_finals: u32,
        deadline_ms: Option<u64>,
        accept: ReplyAcceptance<'_>,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(crate::wire_id::RequestId) + Send + 'static,
    ) -> Result<ReplyHandle, RegisterError> {
        // R311y321 — every caller of THIS method (liveliness_get, the aligner's
        // query plumbing, the tests) registers a non-consolidating pending and
        // gets byte-identical behaviour, because `passthrough` pins
        // `ConsolidationMode::None`.
        //
        // A z_get that carries a mode does NOT come through here: it builds its
        // own `ConsolidatingSink::new(mode, ..)` and calls `register_sink`
        // directly (`wz-runtime-tokio` session/mod.rs), because by that point it
        // holds a built sink (`deferred_reply_sink` wraps the closures with the
        // deferred-staging cell), not the raw closures this method takes.
        //
        // R311y321 review — the first cut added a `register_consolidating(..,
        // mode, on_reply, on_final)` beside this one and two comments claiming
        // the z_get path used it. Grep refuted both: nothing called it with a
        // non-`None` mode, and nothing could — the closure-taking shape does not
        // fit the one caller that has an opinion about the mode. It was public
        // API invented for a caller that does not exist, so it is gone rather
        // than documented.
        self.register_sink(
            rid,
            expected_finals,
            deadline_ms,
            accept,
            ConsolidatingSink::passthrough(BoxedReplySink::new(on_reply, on_final)),
        )
    }
}

// R311gn-follow — the reply/zget wire path now resolves keyexprs through
// the shared `crate::wireexpr_resolve::resolve_wireexpr` SSOT (imported
// above, codec-response-gated). The prior private copy was deleted; the
// `dispatch_response` caller already matches the free fn's signature.

// R311dy — the behavioural reply tests build Response / ResponseFinal
// fixtures (codec-response + codec-response-final) and exercise the
// Put / Del body arms (pubsub-put / pubsub-delete). The module-level
// gate enumerates that union so a plain `cargo test -p wz-session-core`
// (default = alloc only) elides them; the C1f lane enables the set
// explicitly (C1c/C1d/C1e precedent). The three `From<QueryReply>`
// loopback-projection tests carry an additional inner
// `#[cfg(feature = "query-queryable")]` gate.
// R311fn — the test-module gate is the reply-DECODE-capability predicate,
// not the pub/sub publisher markers. The fixtures + dispatch tests exercise
// the inbound `Response(Reply)` Put / Del body arms, which (post-R311fm)
// gate on `any(pubsub-put, query-reply)` / `any(pubsub-delete, query-reply)`.
// Gating the test module on the same `any(...)` predicate means the suite
// compiles — and the put/del decode tests RUN — under the pure getter
// subset (`query-reply`, pub/sub OFF), the exact path R311fm fixed. Before
// R311fn the module required `pubsub-put` + `pubsub-delete`, so the getter
// arm had ZERO unit coverage (only the wz-e2e-zget e2e guarded it); a
// revert of the `query-reply` arm to `_ => return` would have kept this
// unit suite green. The pub-bearing lanes (C1d/C1f) still satisfy both
// `any(...)` clauses via the publisher markers, so they are unchanged; the
// new query-reply-only lane in C1f exercises the getter arm.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-response",
    feature = "codec-response-final",
    any(feature = "pubsub-put", feature = "query-reply"),
    any(feature = "pubsub-delete", feature = "query-reply")
))]
mod tests {
    use super::*;
    use hashbrown::HashMap;

    /// A responder extension reads its zid by the length its first byte's high nibble gives, one
    /// to sixteen bytes, and a body that holds fewer, or no entity id after them, names no
    /// responder.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_responder_extension_reads_its_zid_by_the_nibble_and_refuses_a_short_body() {
        assert_eq!(
            decode_responder_ext_body(&[0x10, 0xAA, 0xBB, 0x07]),
            Some((&[0xAA, 0xBB][..], 7))
        );
        let mut widest = alloc::vec![0xF0];
        widest.extend_from_slice(&[0x5A; 16]);
        widest.push(0x01);
        assert_eq!(
            decode_responder_ext_body(&widest),
            Some((&[0x5A; 16][..], 1))
        );
        assert_eq!(decode_responder_ext_body(&[0xF0, 0x01, 0x02]), None);
        assert_eq!(decode_responder_ext_body(&[0x10, 0xAA, 0xBB]), None);
        assert_eq!(decode_responder_ext_body(&[]), None);
    }
    // no_std test prelude: the std prelude (Box / String / Vec / vec!)
    // is absent under `#![no_std]`, so the alloc forms are imported
    // explicitly; the host-run callback-capture cells use `std::sync`.
    use alloc::boxed::Box;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::sync::Mutex;
    // Fixtures build the borrowed codec views then `.into_owned()` at
    // the dispatch boundary (which now takes the `*Owned` mirrors).
    use wz_codecs::lent::{
        Encoding, Err as ErrBody, MsgDel, MsgPut, Reply, ReplyVariant, Response, ResponseFinal,
        ResponseVariant, Wireexpr, WireexprLocal, WireexprNonlocal, WireexprVariant,
    };

    /// A fixture's borrowed bytes at the bounds of the field they fill.
    fn bytes<const MAX: usize, const MIN: usize>(
        value: &[u8],
    ) -> sce_forge_runtime::codec::Bytes<'_, MAX, MIN> {
        sce_forge_runtime::codec::Bytes::try_from(value).expect("a fixture is within its bound")
    }

    /// A fixture's borrowed text at the bounds of the field it fills.
    fn text<const MAX: usize, const MIN: usize>(
        value: &str,
    ) -> sce_forge_runtime::codec::Text<'_, MAX, MIN> {
        sce_forge_runtime::codec::Text::try_from(value).expect("a fixture is within its bound")
    }

    /// The inline-layout Put that carries `payload`.
    fn inline_put(payload: &[u8]) -> MsgPut<'_> {
        MsgPut {
            payload_len: Some(payload.len() as u64).into(),
            extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                extensions: None,
                payload: bytes(payload),
            },
            ..MsgPut::default()
        }
    }

    fn response_reply_put(
        rid: crate::wire_id::RequestId,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        payload: &[u8],
    ) -> ResponseOwned {
        let suffix_len = suffix.map(|s| s.len() as u64);
        let keyexpr = Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id: mapping_id,
                suffix_len: suffix_len.into(),
                suffix: suffix.map(text).into(),
            }),
        };
        let reply = Reply {
            body: ReplyVariant::CodecZenohMsgPut(inline_put(payload)),
            ..Reply::default()
        };
        Response {
            request_id: rid,
            keyexpr,
            body: ResponseVariant::CodecZenohReply(reply),
            ..Response::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    fn response_reply_del(rid: crate::wire_id::RequestId, suffix: &str) -> ResponseOwned {
        let keyexpr = Wireexpr {
            body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                id: 0,
                suffix_len: Some(suffix.len() as u64).into(),
                suffix: Some(text(suffix)).into(),
            }),
        };
        let reply = Reply {
            body: ReplyVariant::CodecZenohMsgDel(MsgDel::default()),
            ..Reply::default()
        };
        Response {
            request_id: rid,
            keyexpr,
            body: ResponseVariant::CodecZenohReply(reply),
            ..Response::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    fn response_err(
        rid: crate::wire_id::RequestId,
        suffix: &str,
        packed_id: u32,
        schema: Option<&[u8]>,
        payload: &[u8],
    ) -> ResponseOwned {
        let keyexpr = Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: Some(suffix.len() as u64).into(),
                suffix: Some(text(suffix)).into(),
            }),
        };
        let schema_len = schema.map(|s| s.len() as u64);
        let encoding = Encoding {
            packed_id,
            schema_len: schema_len.into(),
            schema: schema.map(bytes).into(),
        };
        let err_body = ErrBody {
            encoding: Some(encoding).into(),
            payload_len: payload.len() as u64,
            payload: bytes(payload),
            ..ErrBody::default()
        };
        Response {
            request_id: rid,
            keyexpr,
            body: ResponseVariant::CodecZenohErr(err_body),
            ..Response::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    fn response_final_for(rid: crate::wire_id::RequestId) -> ResponseFinalOwned {
        ResponseFinal {
            request_id: rid,
            ..ResponseFinal::default()
        }
        .try_into_owned_in::<crate::transport_profile::TransportStorage>()
        .unwrap()
    }

    /// R311y740 (N37) — the `M=0` (`Mapping::Receiver`) twin of
    /// [`response_reply_put`]: the mapping id names OUR space, not the peer's.
    fn response_reply_put_nonlocal(
        rid: crate::wire_id::RequestId,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        payload: &[u8],
    ) -> ResponseOwned {
        let suffix_len = suffix.map(|s| s.len() as u64);
        let keyexpr = Wireexpr {
            body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                id: mapping_id,
                suffix_len: suffix_len.into(),
                suffix: suffix.map(text).into(),
            }),
        };
        let reply = Reply {
            body: ReplyVariant::CodecZenohMsgPut(inline_put(payload)),
            ..Reply::default()
        };
        Response {
            request_id: rid,
            keyexpr,
            body: ResponseVariant::CodecZenohReply(reply),
            ..Response::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// R311y740 (N37) — the own-space WITNESS for the inbound REPLY plane.
    ///
    /// The reply plane is correlated by `rid`, so a wrong-space read does not
    /// misroute the callback: it hands the getter a WRONG keyexpr for a reply
    /// it does receive. That is the more dangerous shape (the caller believes
    /// it), so the assertion is on the literal itself.
    ///
    /// THE DISCRIMINATOR is the collision: id 7 is in BOTH spaces under
    /// different literals.
    #[test]
    fn an_own_space_alias_resolves_in_our_space_on_the_reply_plane() {
        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_cb = captured.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| {
                captured_cb
                    .lock()
                    .unwrap()
                    .push(InboundReply::from_record(reply))
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/temp".to_string());
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, "ours/temp".to_string());

        let resp = response_reply_put_nonlocal(42, 7, None, b"21.0");
        reg.dispatch_response(&resp, MappingSpaces::with_own(&peer, &own));

        let snapshot = captured.lock().unwrap();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(
            snapshot[0].keyexpr_literal, "ours/temp",
            "an M=0 alias names OUR space; reading the peer's would have \
             handed the getter `theirs/temp` for a reply it did receive",
        );
    }

    /// ANTI-VACUITY twin: with only the peer's space the same Response
    /// resolves nothing and the reply is dropped rather than mislabelled.
    #[test]
    fn without_an_own_space_the_reply_plane_refuses_the_same_alias() {
        let mut reg = ReplyRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_cb = fired.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_reply| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/temp".to_string());

        let resp = response_reply_put_nonlocal(42, 7, None, b"21.0");
        reg.dispatch_response(&resp, &peer);

        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "with no own space an M=0 alias must refuse -- never fall back to \
             the peer's table",
        );
    }

    #[test]
    fn empty_registry_dispatch_is_noop() {
        let mut reg = ReplyRegistry::new();
        let resp = response_reply_put(42, 0, Some("home/temp"), b"21.0");
        reg.dispatch_response(&resp, &HashMap::new());
        reg.dispatch_response_final(&response_final_for(42));
        assert!(reg.is_empty());
        assert_eq!(reg.len(), 0);
    }

    #[test]
    fn register_assigns_handle_and_grows_table() {
        let mut reg = ReplyRegistry::new();
        let h1 = reg
            .register(
                7,
                1,
                None,
                crate::reply_acceptance::ReplyAcceptance::Any,
                |_| {},
                |_| {},
            )
            .expect("no quota is stated on this table");
        let h2 = reg
            .register(
                8,
                1,
                None,
                crate::reply_acceptance::ReplyAcceptance::Any,
                |_| {},
                |_| {},
            )
            .expect("no quota is stated on this table");
        assert_eq!(h1.rid(), 7);
        assert_eq!(h2.rid(), 8);
        assert_eq!(reg.len(), 2);
    }

    #[test]
    fn unregister_is_idempotent_and_removes_only_matching_rid() {
        let mut reg = ReplyRegistry::new();
        reg.register(
            7,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");
        reg.register(
            8,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");
        assert!(reg.unregister(7));
        assert!(
            !reg.unregister(7),
            "second unregister of same rid is a no-op"
        );
        assert_eq!(reg.len(), 1);
        assert!(reg.unregister(8));
        assert!(reg.is_empty());
    }

    /// A sink that names itself, for a test that finds an entry by its sink.
    struct Tagged(u8);

    impl ReplySink for Tagged {
        fn on_reply(&mut self, _reply: &crate::reply_sink::ReplyRef<'_>) {}

        fn on_final(&mut self, _rid: crate::wire_id::RequestId) {
            panic!("an entry dropped by its sink fires no final");
        }
    }

    /// The first entry whose sink the pick names is dropped, its final not fired, and the
    /// earliest deadline is worked out again from the entries left; a pick that names none drops
    /// nothing. Turned red by a drop that keeps the deadline of the entry gone, or one that takes
    /// every entry the pick names.
    #[test]
    fn the_first_entry_its_sink_names_is_dropped_and_the_deadline_moves_on() {
        let mut reg = ReplyRegistry::<Tagged>::with_sink_backing();
        for (rid, tag, due) in [(1, 1, 100), (2, 2, 300), (3, 1, 500)] {
            reg.register_sink(
                rid,
                1,
                Some(due),
                crate::reply_acceptance::ReplyAcceptance::Any,
                Tagged(tag),
            )
            .expect("a row is free");
        }
        assert_eq!(reg.due_ms(), 100);
        assert!(reg.unregister_first(|sink| sink.0 == 1));
        assert_eq!(reg.len(), 2, "the first the pick names, and no other");
        assert_eq!(
            reg.due_ms(),
            300,
            "the deadline of the entry gone is not kept"
        );
        assert!(!reg.unregister_first(|sink| sink.0 == 9));
        assert_eq!(reg.len(), 2);
        assert!(reg.unregister_first(|sink| sink.0 == 1));
        assert!(reg.unregister_first(|sink| sink.0 == 2));
        assert!(reg.is_empty());
    }

    /// The reply plane's twin of the unicast sample witness: a querier that KEEPS a
    /// Put reply (`InboundReply::from_record`, which is what the session does for
    /// every `on_reply` callback) holds a second reference to the storage the
    /// response arrived in, not a copy of its bytes.
    ///
    /// The response is decoded OUT of a lent frame, walked and dispatched through
    /// the registry exactly as the receive path does, and the address is read off
    /// the reply the querier keeps. The count of holders of the lent storage says
    /// when it goes home: the test's own handle and the kept reply while the reply
    /// lives, the test's alone once it is dropped. The control is the same bytes
    /// through the copying walk, whose reply owns its payload.
    #[cfg(all(
        feature = "rx-shared-bytes",
        feature = "codec-response",
        feature = "query-reply"
    ))]
    #[test]
    fn a_reply_the_querier_keeps_holds_the_lent_storage_until_it_is_dropped() {
        use crate::link::RxBytes;
        use crate::network_message::{parse_frame_payload, parse_frame_payload_in, NetworkMessage};
        use wz_codecs_test_support::TestWire;

        const BODY: &[u8] = b"a reply the querier keeps";
        let wire = crate::response_build::build_response_reply(
            42,
            crate::wire_key::WireKey::literal("home/temp").expect("a literal key"),
            BODY,
        )
        .expect("build a literal reply")
        .wire();

        /// Dispatch the decoded batch through a registry whose callback keeps the
        /// reply, and return what it kept.
        fn kept(messages: &[NetworkMessage]) -> InboundReply {
            let NetworkMessage::Response(response) = &messages[0] else {
                panic!("the batch is one Response, got {:?}", messages[0]);
            };
            let mut reg = ReplyRegistry::new();
            let slot: Arc<Mutex<Option<InboundReply>>> = Arc::new(Mutex::new(None));
            let sink = slot.clone();
            reg.register(
                42,
                1,
                None,
                crate::reply_acceptance::ReplyAcceptance::Any,
                move |view| *sink.lock().unwrap() = Some(InboundReply::from_record(view)),
                |_| {},
            )
            .expect("no quota is stated on this table");
            reg.dispatch_response(response, &HashMap::new());
            let reply = slot.lock().unwrap().take().expect("the reply fired");
            reply
        }

        let storage: Arc<Vec<u8>> = Arc::new(wire.clone());
        let span = storage.as_slice().as_ptr_range();
        let lent: Arc<dyn crate::link::RxStorage> = storage.clone();
        let frame = RxBytes::shared(lent, 0..storage.len()).expect("the whole storage is a range");
        let messages = parse_frame_payload_in(&frame).expect("the batch parses");
        let reply = kept(&messages);
        let InboundReplyBody::Put { payload, .. } = &reply.body else {
            panic!("expected a Put reply, got {:?}", reply.body);
        };
        assert_eq!(&payload[..], BODY);
        assert!(
            span.contains(&payload.as_ptr()),
            "the kept reply's payload must be a range of the lent storage, not a copy"
        );

        // The frame handle and the messages go; the kept reply alone holds it.
        drop(messages);
        drop(frame);
        assert_eq!(
            Arc::strong_count(&storage),
            2,
            "the test's handle and the kept reply hold the lent storage"
        );
        drop(reply);
        assert_eq!(
            Arc::strong_count(&storage),
            1,
            "dropping the reply sends the storage home"
        );

        // The control: the copying walk's reply owns its bytes, outside the wire.
        let messages = parse_frame_payload(&wire).expect("the batch parses");
        let reply = kept(&messages);
        let InboundReplyBody::Put { payload, .. } = &reply.body else {
            panic!("expected a Put reply, got {:?}", reply.body);
        };
        assert!(
            !wire.as_ptr_range().contains(&payload.as_ptr()),
            "the copying walk's reply owns its payload"
        );
    }

    // ---- R3042: a reply whose payload is in shared memory ----

    /// The bands a recording handoff was told about.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    type Bands = Arc<Mutex<Vec<usize>>>;

    /// The replies a pending query's callback captured.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    type Captured = Arc<Mutex<Vec<InboundReply>>>;

    /// A negotiated reply registry with the things a test reads through it.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    type ShmReplyFixture = (
        ReplyRegistry<ConsolidatingSink<BoxedReplySink>>,
        Bands,
        Arc<AtomicUsize>,
        Captured,
    );

    /// A negotiated reply registry with a recording handoff, a resolver that counts
    /// what it is asked, and one pending query (rid 42) whose replies are captured.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    fn shm_reply_registry() -> ShmReplyFixture {
        use crate::extshm::test_support::{CountingResolver, RecordingHandoff};
        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = captured.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| sink.lock().unwrap().push(InboundReply::from_record(reply)),
            |_| {},
        )
        .expect("no quota is stated on this table");
        let resolved = Arc::new(AtomicUsize::new(0));
        reg.set_shm_resolver_shared(Arc::new(CountingResolver(resolved.clone())));
        reg.set_shm_negotiated(true);
        let bands = Arc::new(Mutex::new(Vec::new()));
        reg.set_shm_handoff_shared(Some(Arc::new(RecordingHandoff(bands.clone()))));
        (reg, bands, resolved, captured)
    }

    /// A Reply to rid 42 whose Put carries one shared-memory slice, at the QoS byte
    /// `qos` (`None` for a response that carries none). `mapping_id` 0 with a
    /// suffix is a literal keyexpr; any other id is one the peer never declared in
    /// these tests.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    fn response_reply_shm(
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
        qos: Option<u8>,
    ) -> ResponseOwned {
        let mut response = response_reply_put(42, mapping_id, suffix, b"");
        let descriptor = crate::extshm::ShmDescriptor {
            data_len: 7,
            metadata_id: 0x12,
            metadata_index: 0x34,
            generation: 0,
        };
        let put =
            crate::push_build::build_msg_put_shm(&descriptor, None, None, None, None).unwrap();
        if let ResponseOwnedVariant::CodecZenohReply(reply) = &mut response.body {
            reply.body = ReplyOwnedVariant::CodecZenohMsgPut(put);
        }
        // The QoS extension is put on by hand: what an acknowledgement is owed at is
        // read from the wire whether or not any feature projects it.
        if let Some(raw) = qos {
            let mut ext = wz_codecs::lent::ExtEntry::new();
            ext.set_ext_id(0x01); // QOS_EXT_ID
            ext.set_enc(0x01); // ENC_ZINT
            ext.body =
                wz_codecs::lent::ExtEntryVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
                    value: u64::from(raw),
                });
            response.extensions = Some(crate::held_list::one_entry(
                ext.try_into_owned_in::<crate::wire::WireStorage>().unwrap(),
            ))
            .into();
            response.header |= 0x80;
        }
        response
    }

    /// R3042 -- A REPLY IN SHARED MEMORY IS READ AND ACKNOWLEDGED. Upstream un-swaps
    /// the payload of a reply as it does a push's; wz held no resolver here, so a
    /// getter was handed nothing and the replier's buffer stayed pinned until the
    /// transport ended (MEASURED against `z_queryable_shm`: eight answered and then
    /// the queryable parked in its allocator). The reply is delivered with the bytes
    /// the resolver returned, read once, and acknowledged once at the priority the
    /// RESPONSE was sent at.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn a_shm_reply_is_read_and_acknowledged_once_at_its_responses_priority() {
        let (mut reg, bands, resolved, captured) = shm_reply_registry();
        reg.dispatch_response(
            &response_reply_shm(0, Some("home/temp"), Some(0x02)),
            &HashMap::new(),
        );
        let snapshot = captured.lock().unwrap();
        assert_eq!(snapshot.len(), 1, "the reply is delivered");
        match &snapshot[0].body {
            InboundReplyBody::Put { payload, .. } => assert_eq!(payload, b"payload"),
            other => panic!("expected Put, got {other:?}"),
        }
        assert_eq!(
            resolved.load(Ordering::SeqCst),
            1,
            "its slice was read once"
        );
        assert_eq!(
            *bands.lock().unwrap(),
            [2],
            "and acknowledged at priority 2"
        );
    }

    /// R3042 -- the response with no QoS extension acknowledges the default band, as a
    /// push does, because the sender's counter for it is where the sender put it.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn a_shm_reply_with_no_qos_acknowledges_the_default_band() {
        let (mut reg, bands, _resolved, _captured) = shm_reply_registry();
        reg.dispatch_response(
            &response_reply_shm(0, Some("home/temp"), None),
            &HashMap::new(),
        );
        assert_eq!(*bands.lock().unwrap(), [5]);
    }

    /// R3042 -- A REPLY THAT ROUTING REFUSES HAS STILL ARRIVED. Its keyexpr names an
    /// id the peer never declared, so nothing is delivered, and its slice is read
    /// and acknowledged all the same: upstream un-swaps a message before it routes
    /// it. The twin to a literal key reads the same counts and also delivers, so the
    /// counter is read to count and not to be always zero.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn an_unroutable_shm_reply_is_still_read_and_acknowledged() {
        let (mut reg, bands, resolved, captured) = shm_reply_registry();
        reg.dispatch_response(&response_reply_shm(9, None, Some(0x03)), &HashMap::new());
        assert!(captured.lock().unwrap().is_empty(), "routing refused it");
        assert_eq!(
            resolved.load(Ordering::SeqCst),
            1,
            "yet its slice was read, which releases the sender's reference"
        );
        assert_eq!(*bands.lock().unwrap(), [3], "and acknowledged");

        reg.dispatch_response(
            &response_reply_shm(0, Some("home/temp"), Some(0x03)),
            &HashMap::new(),
        );
        assert_eq!(captured.lock().unwrap().len(), 1, "the twin is delivered");
        assert_eq!(resolved.load(Ordering::SeqCst), 2, "and read once");
        assert_eq!(*bands.lock().unwrap(), [3, 3], "and acknowledged once");
    }

    /// R3042 -- the settlement is for SLICES: an inline reply that routing refuses
    /// touches no resolver and no counter.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn an_unroutable_inline_reply_settles_nothing() {
        let (mut reg, bands, resolved, captured) = shm_reply_registry();
        reg.dispatch_response(&response_reply_put(42, 9, None, b"21.0"), &HashMap::new());
        assert!(captured.lock().unwrap().is_empty());
        assert_eq!(resolved.load(Ordering::SeqCst), 0, "no slice, nothing read");
        assert!(bands.lock().unwrap().is_empty(), "nothing acknowledged");
        assert_eq!(reg.shm_unresolved_drops(), 0);
        assert_eq!(reg.shm_unnegotiated_drops(), 0);
    }

    /// R3042 -- a session that never negotiated shared memory refuses a reply that
    /// names a segment: counted, nothing read, nothing acknowledged, nothing
    /// delivered.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn a_shm_reply_on_an_unnegotiated_session_is_counted_and_not_read() {
        let (mut reg, bands, resolved, captured) = shm_reply_registry();
        reg.set_shm_negotiated(false);
        reg.dispatch_response(
            &response_reply_shm(0, Some("home/temp"), None),
            &HashMap::new(),
        );
        assert!(captured.lock().unwrap().is_empty());
        assert_eq!(reg.shm_unnegotiated_drops(), 1);
        assert_eq!(resolved.load(Ordering::SeqCst), 0, "no segment was opened");
        assert!(bands.lock().unwrap().is_empty());
    }

    /// A REPLY WHOSE VALUE THE CALLER READ IS DELIVERED AS READ. A router node reads the chunk a
    /// reply to its own session names while it routes the reply, so its face is handed the value
    /// with the reply: the registry delivers that value, reads no slice and acknowledges none
    /// (the node's pass did both), and does so on a registry that negotiated nothing, as the
    /// node's own face has not.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn a_reply_whose_value_the_caller_read_is_delivered_as_read() {
        let (mut reg, bands, resolved, captured) = shm_reply_registry();
        reg.set_shm_negotiated(false);
        reg.dispatch_response_read(
            &response_reply_shm(0, Some("home/temp"), Some(0x02)),
            &HashMap::new(),
            crate::link::RxBytes::from(b"read by the node".to_vec()),
        );
        let snapshot = captured.lock().unwrap();
        assert_eq!(snapshot.len(), 1, "the reply is delivered");
        match &snapshot[0].body {
            InboundReplyBody::Put { payload, .. } => assert_eq!(payload, b"read by the node"),
            other => panic!("expected Put, got {other:?}"),
        }
        assert_eq!(resolved.load(Ordering::SeqCst), 0, "no slice was read");
        assert!(bands.lock().unwrap().is_empty(), "none was acknowledged");
        assert_eq!(reg.shm_unnegotiated_drops(), 0, "nor refused");
    }

    /// A reply whose value the caller read and that routing refuses settles nothing: the value's
    /// reference goes with the value, so no slice is read or acknowledged, where the same reply
    /// told by its slices is settled (`an_unroutable_shm_reply_is_still_read_and_acknowledged`).
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn an_unroutable_reply_whose_value_the_caller_read_settles_nothing() {
        let (mut reg, bands, resolved, captured) = shm_reply_registry();
        reg.dispatch_response_read(
            &response_reply_shm(9, None, Some(0x03)),
            &HashMap::new(),
            crate::link::RxBytes::from(b"read by the node".to_vec()),
        );
        assert!(captured.lock().unwrap().is_empty(), "routing refused it");
        assert_eq!(resolved.load(Ordering::SeqCst), 0, "no slice was read");
        assert!(bands.lock().unwrap().is_empty(), "none was acknowledged");
    }

    /// R3048 -- AN ERROR REPLY IS NOT A SLICE LIST, AND THAT IS UPSTREAM'S WIRE. The
    /// error reply's payload was listed as not un-swapped, as though upstream swapped
    /// it. It does not: the Err codec writes and reads its payload as a flat
    /// length-prefixed buffer whatever the marker says
    /// (`commons/zenoh-codec/src/zenoh/err.rs` @ `let bodec = Zenoh080Bounded::<u32>::new();`),
    /// and what a shared-memory buffer contributes to that buffer is its DATA, not
    /// its descriptor (`commons/zenoh-shm/src/lib.rs` @ `impl ZSliceBuffer for ShmBufInner`
    /// `fn as_slice(&self) -> &[u8]`). The reader's slice is a raw one, which
    /// `map_to_shmbuf` leaves alone (`io/zenoh-transport/src/common/shm/interop.rs` @
    /// `if zs.kind == ZSliceKind::ShmPtr {`). So an Err that carries the marker arrives
    /// with its bytes in line, and the right thing is to hand them over: nothing is
    /// read through the resolver, nothing is acknowledged (no slice was counted sent),
    /// and no segment is opened.
    ///
    /// The bytes go through the generated codec both ways, so the chain that holds the
    /// marker followed by an inline payload is what the codec reads and writes, not
    /// only what the registry is handed.
    #[cfg(all(
        feature = "transport-shm",
        feature = "pubsub-put",
        feature = "query-reply"
    ))]
    #[test]
    fn an_err_that_carries_the_shm_marker_delivers_its_inline_payload_unswapped() {
        use crate::network_message::{parse_frame_payload, NetworkMessage};
        use wz_codecs_test_support::TestWire;

        let mut response = crate::response_build::build_response_err(
            42,
            crate::wire_key::WireKey::literal("home/temp").expect("a literal key"),
            b"boom",
        )
        .expect("build a literal err");
        let ResponseOwnedVariant::CodecZenohErr(err) = &mut response.body else {
            panic!("an err builder builds an Err body");
        };
        err.extensions = Some(crate::held_list::one_entry(
            crate::extshm::encode_shm_marker_ext(),
        ))
        .into();
        err.header |= 0x80; // the Z chain bit, as the generated chain requires
        let wire = response.wire();

        // The marker is on the wire, the payload follows it in line: the length and
        // the four bytes, and no slice count or kind between.
        assert!(
            wire.windows(6)
                .any(|w| w == [0x12, 0x04, b'b', b'o', b'o', b'm']),
            "the marker, then the payload's length and bytes: {wire:02x?}"
        );

        let mut messages = parse_frame_payload(&wire).expect("the codec reads its own Err");
        let NetworkMessage::Response(parsed) = messages.pop().expect("one message") else {
            panic!("a Response");
        };
        let (mut reg, bands, resolved, captured) = shm_reply_registry();
        reg.dispatch_response(&parsed, &HashMap::new());

        let snapshot = captured.lock().unwrap();
        assert_eq!(snapshot.len(), 1, "the error reply is delivered");
        match &snapshot[0].body {
            InboundReplyBody::Err { payload, .. } => assert_eq!(payload, b"boom"),
            other => panic!("expected Err, got {other:?}"),
        }
        assert_eq!(resolved.load(Ordering::SeqCst), 0, "no slice, nothing read");
        assert!(bands.lock().unwrap().is_empty(), "nothing acknowledged");
        assert_eq!(reg.shm_unresolved_drops(), 0);
        assert_eq!(reg.shm_unnegotiated_drops(), 0);
    }

    /// R3042 -- a negotiated registry with NO resolver installed counts the reply
    /// unresolved and delivers nothing, and still acknowledges the slice, as the push
    /// path does: the sender counted that slice sent.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-put"))]
    #[test]
    fn a_shm_reply_with_no_resolver_is_counted_unresolved_and_acknowledged() {
        use crate::extshm::test_support::RecordingHandoff;
        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = captured.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| sink.lock().unwrap().push(InboundReply::from_record(reply)),
            |_| {},
        )
        .expect("no quota is stated on this table");
        reg.set_shm_negotiated(true);
        let bands = Arc::new(Mutex::new(Vec::new()));
        reg.set_shm_handoff_shared(Some(Arc::new(RecordingHandoff(bands.clone()))));

        reg.dispatch_response(
            &response_reply_shm(0, Some("home/temp"), None),
            &HashMap::new(),
        );
        assert!(captured.lock().unwrap().is_empty());
        assert_eq!(reg.shm_unresolved_drops(), 1);
        assert_eq!(*bands.lock().unwrap(), [5]);
    }

    #[test]
    fn dispatch_response_fires_on_reply_for_matching_rid_with_put_body() {
        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_cb = captured.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| {
                captured_cb
                    .lock()
                    .unwrap()
                    .push(InboundReply::from_record(reply))
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        let resp = response_reply_put(42, 0, Some("home/temp"), b"21.0");
        reg.dispatch_response(&resp, &HashMap::new());

        let snapshot = captured.lock().unwrap();
        assert_eq!(snapshot.len(), 1);
        let reply = &snapshot[0];
        assert_eq!(reply.rid, 42);
        assert_eq!(reply.keyexpr_literal, "home/temp");
        match &reply.body {
            InboundReplyBody::Put { payload, .. } => assert_eq!(payload, b"21.0"),
            other => panic!("expected Put, got {other:?}"),
        }
    }

    /// A8b — the EMIT->RECEIVE closure: a reply built with the A8a
    /// `ResponseReplyBuilder.attachment()` / `.encoding()` decodes back
    /// through `dispatch_response`, so the `InboundReply` surfaces the
    /// attachment (the storage aligner's `AlignmentReply` carrier) AND the
    /// value encoding. Proves emit and receive agree on the wire shape.
    /// R311y321 — the reply RECEIVE leg of `pubsub-timestamp`. A reply built
    /// with `ResponseReplyBuilder::timestamp` decodes back through
    /// `dispatch_response`, so the `InboundReply` surfaces the stamp the peer
    /// sent. Before y321 the emit leg existed (`gated_reply_timestamp`) and the
    /// receive leg did NOT — wz could stamp a reply and never observe one, so a
    /// `History::All` storage's per-version stamps were dropped on arrival and
    /// `Latest` consolidation had nothing to order by. The timestamp twin of
    /// [`dispatch_response_surfaces_put_attachment_and_encoding`]: it proves
    /// emit and receive agree on the wire shape.
    #[cfg(all(
        feature = "codec-response",
        feature = "pubsub-timestamp",
        feature = "query-reply"
    ))]
    #[test]
    fn dispatch_response_surfaces_put_timestamp() {
        use crate::response_build::ResponseReplyBuilder;
        use crate::sample::TimestampHint;

        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_cb = captured.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| {
                captured_cb
                    .lock()
                    .unwrap()
                    .push(InboundReply::from_record(reply))
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        let ts = TimestampHint::new(0x0102_0304_0506_0708, &[0xaa, 0xbb, 0xcc, 0xdd]).unwrap();
        let resp = ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
            b"stored-value",
        )
        .timestamp(&ts)
        .build()
        .unwrap();
        reg.dispatch_response(&resp, &HashMap::new());

        let snapshot = captured.lock().unwrap();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(
            snapshot[0].record().timestamp_hint(),
            Some(ts),
            "the peer's reply stamp must survive the wire decode"
        );
    }

    #[cfg(all(
        feature = "codec-response",
        feature = "pubsub-attachment",
        feature = "pubsub-encoding",
        feature = "query-reply"
    ))]
    #[test]
    fn dispatch_response_surfaces_put_attachment_and_encoding() {
        use crate::response_build::ResponseReplyBuilder;
        use crate::sample::EncodingHint;

        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_cb = captured.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| {
                captured_cb
                    .lock()
                    .unwrap()
                    .push(InboundReply::from_record(reply))
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        let enc = EncodingHint {
            packed_id: 13,
            schema: None,
        };
        let resp = ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
            b"stored-value",
        )
        .attachment(b"align-reply")
        .encoding(&enc)
        .build()
        .unwrap();
        reg.dispatch_response(&resp, &HashMap::new());

        let snapshot = captured.lock().unwrap();
        assert_eq!(snapshot.len(), 1);
        let reply = &snapshot[0];
        match &reply.body {
            InboundReplyBody::Put {
                payload,
                attachment,
                encoding,
                source_info: _,
                timestamp: _,
            } => {
                assert_eq!(payload, b"stored-value");
                assert_eq!(attachment.as_deref(), Some(&b"align-reply"[..]));
                assert_eq!(*encoding, Some((13, None)));
            }
            other => panic!("expected Put, got {other:?}"),
        }
        // The same metadata in the reply's record (A8b contract).
        assert_eq!(
            reply.record().attachment,
            Some(crate::byte_run::ReplyRun::from(b"align-reply"))
        );
        assert_eq!(reply.record().encoding, Some((13, None)));
    }

    /// R311y769 — the DEL arm's emit -> receive closure, the twin of the Put
    /// test above. A `.reply_del()` reply built with `.attachment()` decodes
    /// back through `dispatch_response` and surfaces on both the
    /// `InboundReplyBody::Del` slot and the record's `attachment`.
    ///
    /// It closes a LOOP, which is what makes it more than a mirror of the emit
    /// test: emit writes ext id `0x02` and decode reads ext id `0x02`, so a
    /// version of this change that moved only ONE of the two would still pass
    /// its own side's assertions and fail here. The bytes in between are real
    /// wire bytes — `dispatch_response` consumes the built `ResponseOwned`.
    #[cfg(all(
        feature = "codec-response",
        feature = "pubsub-attachment",
        feature = "query-reply"
    ))]
    #[test]
    fn dispatch_response_surfaces_a_del_reply_attachment() {
        use crate::response_build::ResponseReplyBuilder;

        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_cb = captured.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| {
                captured_cb
                    .lock()
                    .unwrap()
                    .push(InboundReply::from_record(reply))
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        let resp = ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
            b"",
        )
        .reply_del()
        .attachment(b"tombstone-meta")
        .build()
        .unwrap();
        reg.dispatch_response(&resp, &HashMap::new());

        let snapshot = captured.lock().unwrap();
        assert_eq!(snapshot.len(), 1);
        let reply = &snapshot[0];
        match &reply.body {
            InboundReplyBody::Del {
                attachment,
                source_info: _,
                timestamp: _,
            } => {
                assert_eq!(
                    attachment.as_deref(),
                    Some(&b"tombstone-meta"[..]),
                    "the Del arm's attachment survives the wire round trip",
                );
            }
            other => panic!("expected Del, got {other:?}"),
        }
        assert_eq!(
            reply.record().attachment,
            Some(crate::byte_run::ReplyRun::from(b"tombstone-meta")),
            "and it is reachable through the reply record, not only the enum",
        );
    }

    /// The ANTI-VACUITY twin: an attachment-less Del reply surfaces `None`, so
    /// the test above measures the attachment rather than a slot that is always
    /// populated.
    #[cfg(all(
        feature = "codec-response",
        feature = "pubsub-attachment",
        feature = "query-reply"
    ))]
    #[test]
    fn a_del_reply_without_an_attachment_surfaces_none() {
        use crate::response_build::ResponseReplyBuilder;

        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_cb = captured.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| {
                captured_cb
                    .lock()
                    .unwrap()
                    .push(InboundReply::from_record(reply))
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        let resp = ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
            b"",
        )
        .reply_del()
        .build()
        .unwrap();
        reg.dispatch_response(&resp, &HashMap::new());

        let snapshot = captured.lock().unwrap();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].record().attachment, None);
    }

    /// R311y78 — the source_info emit->receive closure: a reply built with the
    /// producer `ResponseReplyBuilder.source_info()` (R311y74) decodes back
    /// through `dispatch_response`, so the `InboundReply` surfaces the
    /// `(zid, eid, sn)` in its record's `source_info` — what an
    /// advanced-recovery subscriber re-keys / reorders a recovered sample by.
    #[cfg(all(
        feature = "codec-response",
        feature = "reply-source-info",
        feature = "query-reply"
    ))]
    #[test]
    fn dispatch_response_surfaces_put_source_info() {
        use crate::response_build::ResponseReplyBuilder;
        use crate::sample::SourceInfo;

        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let cb = captured.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |r| cb.lock().unwrap().push(InboundReply::from_record(r)),
            |_| {},
        )
        .expect("no quota is stated on this table");

        let si = SourceInfo::new(&[0xAA; 4], 11, 17);
        let resp = ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
            b"v",
        )
        .source_info(&si)
        .build()
        .unwrap();
        reg.dispatch_response(&resp, &HashMap::new());

        let snap = captured.lock().unwrap();
        assert_eq!(snap.len(), 1);
        let got = snap[0]
            .record()
            .source_info
            .expect("recovered reply surfaces source_info in its record");
        assert_eq!(got.zid(), &[0xAA; 4]);
        assert_eq!(got.eid(), 11);
        assert_eq!(got.sn(), 17);
    }

    /// R311y78 — the loopback receive twin: a `QueryReply` staged with
    /// source_info (the advanced cache's recovery reply) projects through
    /// `From<QueryReply>` so a SessionLocal reply surfaces the same source
    /// identity a wire (Remote) reply would (gated reply-source-info, matching
    /// the wire decode path).
    #[cfg(all(feature = "query-queryable", feature = "reply-source-info"))]
    #[test]
    fn from_query_reply_put_surfaces_source_info() {
        use crate::query::{QueryReply, ReplyBody};
        use crate::sample::SourceInfo;

        let si = SourceInfo::new(&[0x09; 1], 3, 5);
        let qr = QueryReply::Reply {
            rid: 11,
            keyexpr_literal: "sensors/a".to_string(),
            body: ReplyBody::Put(b"value".to_vec()),
            encoding: None,
            timestamp: None,
            responder: None,
            attachment: None,
            source_info: Some(si.clone()),
            qos: crate::sample::QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let inbound: InboundReply = qr.into();
        let got = inbound
            .record()
            .source_info
            .expect("loopback reply surfaces source_info");
        assert_eq!(got.zid(), &[0x09][..]);
        assert_eq!((got.eid(), got.sn()), (3, 5));
    }

    /// R311y81 — the Del-arm mirror of `dispatch_response_surfaces_put_source_info`:
    /// a Del recovery reply built with source_info (`.reply_del().source_info()`)
    /// decodes back so the `InboundReply` (Del) surfaces the `(zid, eid, sn)` via
    /// its record's `source_info` — closing the emit/decode asymmetry (source_info
    /// lives in the shared push-body `_commons`, present on Put AND Del bodies).
    #[cfg(all(
        feature = "codec-response",
        feature = "reply-source-info",
        feature = "query-reply"
    ))]
    #[test]
    fn dispatch_response_surfaces_del_source_info() {
        use crate::response_build::ResponseReplyBuilder;
        use crate::sample::SourceInfo;

        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let cb = captured.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |r| cb.lock().unwrap().push(InboundReply::from_record(r)),
            |_| {},
        )
        .expect("no quota is stated on this table");

        let si = SourceInfo::new(&[0xBB; 2], 7, 9);
        let resp = ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
            &[],
        )
        .reply_del()
        .source_info(&si)
        .build()
        .unwrap();
        reg.dispatch_response(&resp, &HashMap::new());

        let snap = captured.lock().unwrap();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].record().kind, ReplyKind::Del);
        let got = snap[0]
            .record()
            .source_info
            .expect("Del recovery reply surfaces source_info");
        assert_eq!(got.zid(), &[0xBB; 2]);
        assert_eq!((got.eid(), got.sn()), (7, 9));
    }

    /// R311y81 — the loopback twin: a Del-body `QueryReply` staged with
    /// source_info projects through `From<QueryReply>` so a SessionLocal Del
    /// reply surfaces the same identity a wire Del reply would.
    #[cfg(all(feature = "query-queryable", feature = "reply-source-info"))]
    #[test]
    fn from_query_reply_del_surfaces_source_info() {
        use crate::query::{QueryReply, ReplyBody};
        use crate::sample::SourceInfo;

        let si = SourceInfo::new(&[0x0C; 1], 2, 4);
        let qr = QueryReply::Reply {
            rid: 13,
            keyexpr_literal: "sensors/b".to_string(),
            body: ReplyBody::Del,
            encoding: None,
            timestamp: None,
            responder: None,
            attachment: None,
            source_info: Some(si.clone()),
            qos: crate::sample::QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let inbound: InboundReply = qr.into();
        assert_eq!(inbound.record().kind, ReplyKind::Del);
        let got = inbound
            .record()
            .source_info
            .expect("loopback Del reply surfaces source_info");
        assert_eq!(got.zid(), &[0x0C][..]);
        assert_eq!((got.eid(), got.sn()), (2, 4));
    }

    /// A8c session-review — the aligner's HEADLINE reply shape: an
    /// EMPTY-payload Put carrying a LARGE (> the 32-byte no_std ExtZbuf bound)
    /// attachment — a serialized AlignmentReply metadata blob with no stored
    /// value. Proves the empty payload survives AND the over-32 attachment
    /// round-trips through the FULL wire decode (`dispatch_response`), not just
    /// the builder struct — the two gaps the review found untested.
    #[cfg(feature = "pubsub-attachment")]
    #[test]
    fn dispatch_response_surfaces_empty_payload_metadata_reply() {
        use crate::response_build::ResponseReplyBuilder;

        let big: Vec<u8> = (0..200u32).map(|i| (i % 251) as u8).collect();
        assert!(big.len() > 32, "exceeds the no_std ExtZbuf bound");

        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let cb = captured.clone();
        reg.register(
            7,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |r| cb.lock().unwrap().push(InboundReply::from_record(r)),
            |_| {},
        )
        .expect("no quota is stated on this table");

        // Metadata-only reply: empty payload + the big attachment (Put arm —
        // the attachment is Put-only, so even a value-less reply is a Put).
        let resp = ResponseReplyBuilder::new(
            7,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
            b"",
        )
        .attachment(&big)
        .build()
        .unwrap();
        reg.dispatch_response(&resp, &HashMap::new());

        let snap = captured.lock().unwrap();
        assert_eq!(snap.len(), 1);
        let reply = &snap[0];
        assert_eq!(reply.record().kind, ReplyKind::Put);
        match &reply.body {
            InboundReplyBody::Put {
                payload,
                attachment,
                encoding,
                source_info: _,
                timestamp: _,
            } => {
                assert!(payload.is_empty(), "metadata-only reply: empty payload");
                assert_eq!(
                    attachment.as_deref(),
                    Some(big.as_slice()),
                    "the full >32B attachment survived the wire decode"
                );
                assert_eq!(*encoding, None);
            }
            other => panic!("expected Put, got {other:?}"),
        }
        assert_eq!(
            reply.record().attachment,
            Some(crate::byte_run::ReplyRun::from(big.as_slice()))
        );
    }

    /// A8c session-review — `InboundReply::from_record` is lossless for a
    /// record a program builds, not only the wire `InboundReply`'s: a record
    /// carrying an attachment and an encoding keeps both. Turned red by a
    /// `from_record` that drops a side-band of a record it did not read off a
    /// wire reply.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn from_record_is_lossless_for_a_built_reply_attachment() {
        use crate::reply_sink::ReplyRef;
        let view = ReplyRef {
            encoding: Some((9, Some(crate::byte_run::ReplyRun::from(b"text/plain")))),
            attachment: Some(crate::byte_run::ReplyRun::from(b"align")),
            ..ReplyRef::new(5, "a/b", ReplyKind::Put, b"v")
        };
        let owned = InboundReply::from_record(&view);
        assert_eq!(
            owned.record().attachment,
            Some(crate::byte_run::ReplyRun::from(b"align"))
        );
        assert_eq!(
            owned.record().encoding,
            Some((9, Some(crate::byte_run::ReplyRun::from(b"text/plain"))))
        );
        match owned.body {
            InboundReplyBody::Put {
                attachment,
                encoding,
                ..
            } => {
                assert_eq!(attachment.as_deref(), Some(&b"align"[..]));
                assert_eq!(encoding, Some((9, Some(b"text/plain".to_vec()))));
            }
            other => panic!("expected Put, got {other:?}"),
        }
    }

    /// Retaining a reply whose attachment is a range of a frame takes a second
    /// reference to that frame, for the Put arm and for the Del arm alike; it
    /// does not copy the bytes out.
    #[cfg(all(feature = "storage-profile", feature = "rx-shared-bytes"))]
    #[test]
    fn a_kept_reply_shares_the_attachment_its_view_holds_shared() {
        use crate::link::RxBytes;
        let frame = RxBytes::lend(b"xxALIGNyy".to_vec());
        let attachment = frame.subslice(2..7).expect("a range of the frame");
        for body in [
            InboundReplyBody::Put {
                payload: RxBytes::from(b"v".to_vec()),
                attachment: Some(attachment.clone()),
                encoding: None,
                source_info: None,
                timestamp: None,
            },
            InboundReplyBody::Del {
                attachment: Some(attachment.clone()),
                source_info: None,
                timestamp: None,
            },
        ] {
            let live = InboundReply {
                rid: 5,
                keyexpr_literal: "a/b".into(),
                body,
                responder: None,
                qos: None,
                stamp: Default::default(),
            };

            let kept = InboundReply::from_record(&live.record());

            let (InboundReplyBody::Put {
                attachment: got, ..
            }
            | InboundReplyBody::Del {
                attachment: got, ..
            }) = &kept.body
            else {
                panic!("expected a data reply, got {:?}", kept.body);
            };
            let got = got.as_ref().expect("the attachment is kept");
            assert_eq!(got.as_slice(), b"ALIGN");
            assert_eq!(
                got.as_ptr(),
                attachment.as_ptr(),
                "the kept reply holds the very bytes the live one does, not a copy"
            );
        }
    }

    /// The stack a reply was delivered with, and whether it came in over a link.
    #[cfg(feature = "pubsub-ts-stack")]
    type Delivered = (Option<crate::ts_stack::TsStack>, bool);

    /// A table whose pending query records each reply it is handed, and that record.
    #[cfg(feature = "pubsub-ts-stack")]
    type RecordingTable = (
        ReplyRegistry<ConsolidatingSink<BoxedReplySink>>,
        Arc<Mutex<Vec<Delivered>>>,
    );

    /// A stack with one point recorded, and a table whose one pending query, rid 9, records the
    /// stack and the routing of each reply it is handed.
    #[cfg(feature = "pubsub-ts-stack")]
    fn stack_and_recording_table() -> (crate::ts_stack::TsStack, RecordingTable) {
        use crate::ts_stack::{point, TsStack};

        let mut stack = TsStack::new(point::SEND | point::RECEIVE);
        stack.record(point::SEND, vec![3, 1, 4], false);
        let seen: Arc<Mutex<Vec<Delivered>>> = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let mut reg = ReplyRegistry::new();
        reg.register(
            9,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| {
                log.lock()
                    .unwrap()
                    .push((reply.ts_stack.cloned(), reply.routed));
            },
            |_| {},
        )
        .expect("no quota is stated on this table");
        (stack, (reg, seen))
    }

    /// The stack a Response carries reaches the application as a reply's, with the fact that it
    /// came in over a link, and a Response with none delivers none.
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn a_reply_is_delivered_with_the_timestamp_stack_of_its_response() {
        let (stack, (mut reg, seen)) = stack_and_recording_table();
        let response = crate::response_build::ResponseReplyBuilder::new(
            9,
            crate::wire_key::WireKey::literal("a/b").expect("a literal key"),
            b"v",
        )
        .ts_stack(&stack)
        .build()
        .unwrap();
        reg.dispatch_response(&response, &HashMap::new());
        let plain = response_reply_del(9, "clear/me");
        reg.dispatch_response(&plain, &HashMap::new());

        assert_eq!(
            *seen.lock().unwrap(),
            vec![(Some(stack), true), (None, true)]
        );
    }

    /// A reply of the session's own queryable has the stack it was staged with and was not
    /// routed, and the copy a consolidating sink keeps has both. Only a build with a queryable
    /// stages one.
    #[cfg(all(feature = "pubsub-ts-stack", feature = "query-queryable"))]
    #[test]
    fn a_local_reply_is_delivered_with_the_timestamp_stack_it_was_staged_with() {
        let (stack, (mut reg, seen)) = stack_and_recording_table();
        let staged = QueryReply::Reply {
            rid: 9,
            keyexpr_literal: "a/b".to_string(),
            body: ReplyBody::Put(b"v".to_vec()),
            encoding: None,
            timestamp: None,
            responder: None,
            attachment: None,
            source_info: None,
            qos: crate::sample::QosLevel::DEFAULT,
            ts_stack: Some(stack.clone()),
        };
        let local: InboundReply = staged.into();
        reg.deliver_local_reply(&local.record());
        // What a consolidating sink retains is a copy of the view, with both.
        let kept = InboundReply::from_record(&local.record());
        assert_eq!(kept.stamp, local.stamp);

        assert_eq!(*seen.lock().unwrap(), vec![(Some(stack), false)]);
    }

    #[test]
    fn dispatch_response_fires_on_reply_for_del_body() {
        let mut reg = ReplyRegistry::new();
        let count = Arc::new(AtomicUsize::new(0));
        let count_cb = count.clone();
        reg.register(
            9,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| {
                count_cb.fetch_add(1, Ordering::SeqCst);
                assert_eq!(reply.kind, ReplyKind::Del, "expected Del kind");
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        let resp = response_reply_del(9, "clear/me");
        reg.dispatch_response(&resp, &HashMap::new());
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn dispatch_response_fires_on_reply_for_err_arm_with_encoding_tuple() {
        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Option<InboundReply>>> = Arc::new(Mutex::new(None));
        let captured_cb = captured.clone();
        reg.register(
            5,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| *captured_cb.lock().unwrap() = Some(InboundReply::from_record(reply)),
            |_| {},
        )
        .expect("no quota is stated on this table");

        let resp = response_err(5, "error/path", 4, Some(&b"schema_v1"[..]), b"oops");
        reg.dispatch_response(&resp, &HashMap::new());

        let captured = captured
            .lock()
            .unwrap()
            .clone()
            .expect("on_reply must fire");
        assert_eq!(captured.rid, 5);
        assert_eq!(captured.keyexpr_literal, "error/path");
        match &captured.body {
            InboundReplyBody::Err { encoding, payload } => {
                assert_eq!(*encoding, Some((4, Some(b"schema_v1".to_vec()))));
                assert_eq!(payload, b"oops");
            }
            other => panic!("expected Err body, got {other:?}"),
        }
    }

    #[test]
    fn dispatch_response_drops_on_unknown_rid() {
        let mut reg = ReplyRegistry::new();
        let count = Arc::new(AtomicUsize::new(0));
        let count_cb = count.clone();
        reg.register(
            7,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| {
                count_cb.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        let resp = response_reply_put(99, 0, Some("home/temp"), b"x");
        reg.dispatch_response(&resp, &HashMap::new());
        assert_eq!(
            count.load(Ordering::SeqCst),
            0,
            "unknown rid must not fire on_reply"
        );
        assert_eq!(reg.len(), 1, "pending entry preserved for unmatched rid");
    }

    #[test]
    fn dispatch_response_final_fires_and_auto_unregisters() {
        let mut reg = ReplyRegistry::new();
        let final_count = Arc::new(AtomicUsize::new(0));
        let final_count_cb = final_count.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |rid| {
                assert_eq!(rid, 42, "on_final must receive the registered rid");
                final_count_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        reg.dispatch_response_final(&response_final_for(42));
        assert_eq!(final_count.load(Ordering::SeqCst), 1);
        assert!(
            reg.is_empty(),
            "Final must auto-unregister the pending entry"
        );

        // Subsequent Reply for the now-removed rid must drop silently.
        reg.dispatch_response(
            &response_reply_put(42, 0, Some("home/temp"), b"x"),
            &HashMap::new(),
        );
    }

    #[test]
    fn dispatch_response_final_with_unknown_rid_is_silent_noop() {
        let mut reg = ReplyRegistry::new();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| panic!("on_final must not fire on unknown rid"),
        )
        .expect("no quota is stated on this table");

        reg.dispatch_response_final(&response_final_for(99));
        assert_eq!(
            reg.len(),
            1,
            "unknown-rid Final preserves all pending entries"
        );
    }

    #[test]
    fn dispatch_resolves_mapping_id_against_peer_table() {
        let mut reg = ReplyRegistry::new();
        let captured_literal: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let captured_cb = captured_literal.clone();
        reg.register(
            1,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| *captured_cb.lock().unwrap() = Some(reply.keyexpr.to_string()),
            |_| {},
        )
        .expect("no quota is stated on this table");

        let mut peer_table = HashMap::new();
        peer_table.insert(11u64, "sensors/temp".to_string());

        let resp = response_reply_put(1, 11, None, b"21.0");
        reg.dispatch_response(&resp, &peer_table);
        assert_eq!(
            captured_literal.lock().unwrap().clone(),
            Some("sensors/temp".to_string())
        );
    }

    #[test]
    fn dispatch_drops_unresolvable_mapping_id_silently() {
        let mut reg = ReplyRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_cb = fired.clone();
        reg.register(
            1,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        // mapping_id=99 not in peer table — dispatch must drop silently
        // before reaching the callback.
        let resp = response_reply_put(1, 99, None, b"x");
        reg.dispatch_response(&resp, &HashMap::new());
        assert_eq!(fired.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn multiple_replies_per_pending_z_get_all_fire() {
        let mut reg = ReplyRegistry::new();
        let count = Arc::new(AtomicUsize::new(0));
        let count_cb = count.clone();
        reg.register(
            7,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| {
                count_cb.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        for payload in [
            b"sample-1".as_ref(),
            b"sample-2".as_ref(),
            b"sample-3".as_ref(),
        ] {
            reg.dispatch_response(
                &response_reply_put(7, 0, Some("series/data"), payload),
                &HashMap::new(),
            );
        }
        assert_eq!(count.load(Ordering::SeqCst), 3, "many Reply semantics");
        assert_eq!(
            reg.len(),
            1,
            "Reply chain does NOT auto-unregister; only Final does"
        );
    }

    #[test]
    fn duplicate_rid_registrations_both_fire_in_registration_order() {
        let mut reg = ReplyRegistry::new();
        let order: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let order_a = order.clone();
        reg.register(
            7,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| order_a.lock().unwrap().push(1),
            |_| {},
        )
        .expect("no quota is stated on this table");
        let order_b = order.clone();
        reg.register(
            7,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| order_b.lock().unwrap().push(2),
            |_| {},
        )
        .expect("no quota is stated on this table");

        reg.dispatch_response(
            &response_reply_put(7, 0, Some("home/temp"), b"21.0"),
            &HashMap::new(),
        );
        assert_eq!(
            *order.lock().unwrap(),
            vec![1, 2],
            "duplicate-rid pending entries fire in registration order"
        );

        // Final removes both entries.
        reg.dispatch_response_final(&response_final_for(7));
        assert!(reg.is_empty());
    }

    #[test]
    fn dispatch_messages_routes_response_and_response_final() {
        let mut reg = ReplyRegistry::new();
        let reply_count = Arc::new(AtomicUsize::new(0));
        let final_count = Arc::new(AtomicUsize::new(0));
        let r = reply_count.clone();
        let f = final_count.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        let messages = vec![
            NetworkMessage::Response(Box::new(response_reply_put(
                42,
                0,
                Some("home/temp"),
                b"21.0",
            ))),
            NetworkMessage::Response(Box::new(response_reply_put(
                42,
                0,
                Some("home/temp"),
                b"21.5",
            ))),
            NetworkMessage::ResponseFinal(response_final_for(42)),
        ];
        reg.dispatch_messages(&messages, &HashMap::new());

        assert_eq!(reply_count.load(Ordering::SeqCst), 2);
        assert_eq!(final_count.load(Ordering::SeqCst), 1);
        assert!(
            reg.is_empty(),
            "Final at end of batch removed the pending entry"
        );
    }

    /// Responses a caller took itself, one at a time, each reach their get once, and the
    /// `ResponseFinal` handed after them ends the get. Turned red by a take that hands a reply
    /// twice, or a Final that leaves its get pending.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_frame_whose_responses_were_taken_ends_its_get_after_them() {
        let mut reg = ReplyRegistry::new();
        let reply_count = Arc::new(AtomicUsize::new(0));
        let final_count = Arc::new(AtomicUsize::new(0));
        let r = reply_count.clone();
        let f = final_count.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");
        let messages = vec![
            NetworkMessage::Response(Box::new(response_reply_put(
                42,
                0,
                Some("home/temp"),
                b"21.0",
            ))),
            NetworkMessage::Response(Box::new(response_reply_put(
                42,
                0,
                Some("home/temp"),
                b"21.5",
            ))),
        ];
        for message in &messages {
            if let NetworkMessage::Response(response) = message {
                let reply = reg
                    .receive_mut()
                    .take_response(response, &HashMap::new())
                    .expect("a reply the dispatch delivers");
                assert_eq!(
                    reg.dispatch_borrowed(&reply.record()),
                    1,
                    "one get is pending"
                );
            }
        }
        assert_eq!(reply_count.load(Ordering::SeqCst), 2);
        assert_eq!(
            final_count.load(Ordering::SeqCst),
            0,
            "CONTROL: no Final before the frame's"
        );
        reg.dispatch_messages(
            &[NetworkMessage::ResponseFinal(response_final_for(42))],
            &HashMap::new(),
        );
        assert_eq!(
            reply_count.load(Ordering::SeqCst),
            2,
            "the frame's replies were handed again"
        );
        assert_eq!(
            final_count.load(Ordering::SeqCst),
            1,
            "the Final was dropped"
        );
        assert!(reg.is_empty(), "the Final left its get pending");
    }

    #[test]
    fn dispatch_messages_ignores_unrelated_variants() {
        let mut reg = ReplyRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_cb = fired.clone();
        reg.register(
            7,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        // Unknown variant must NOT touch the registry.
        let messages = vec![NetworkMessage::Unknown {
            mid: 0x10,
            body: vec![],
        }];
        reg.dispatch_messages(&messages, &HashMap::new());
        assert_eq!(fired.load(Ordering::SeqCst), 0);
        assert_eq!(
            reg.len(),
            1,
            "pending entry preserved across non-Response messages"
        );
    }

    // ── R239 Self-query loopback + expected_finals semantics ──

    #[test]
    fn deliver_local_reply_fires_on_reply_for_matching_rid() {
        // Loopback delivery routes the InboundReply through the same
        // pending entry as a wire-arrived Response. Single dispatch
        // path: deliver_local_reply -> fire_replies_for; the entry
        // stays in the table (only Final removes it).
        let mut reg = ReplyRegistry::new();
        let captured: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_cb = captured.clone();
        reg.register(
            7,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| {
                captured_cb
                    .lock()
                    .unwrap()
                    .push(InboundReply::from_record(reply))
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        let inbound = InboundReply {
            rid: 7,
            keyexpr_literal: "home/temp".to_string(),
            body: InboundReplyBody::Put {
                payload: b"21.0".to_vec().into(),
                attachment: None,
                encoding: None,
                source_info: None,
                timestamp: None,
            },
            responder: None,
            qos: None,
            stamp: Default::default(),
        };
        reg.deliver_local_reply(&inbound.record());

        let snapshot = captured.lock().unwrap();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0], inbound);
        assert_eq!(reg.len(), 1, "loopback reply does NOT auto-unregister");
    }

    #[test]
    fn deliver_local_reply_drops_on_unknown_rid() {
        let mut reg = ReplyRegistry::new();
        let count = Arc::new(AtomicUsize::new(0));
        let count_cb = count.clone();
        reg.register(
            7,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| {
                count_cb.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        let inbound = InboundReply {
            rid: 99,
            keyexpr_literal: "home/temp".to_string(),
            body: InboundReplyBody::Del {
                attachment: None,
                source_info: None,
                timestamp: None,
            },
            responder: None,
            qos: None,
            stamp: Default::default(),
        };
        reg.deliver_local_reply(&inbound.record());
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    // ── R311y833 reply-keyexpr acceptance ──────────────────────────────
    //
    // The gate lives on the pending entry and runs in `fire_replies_for`,
    // the ONE matcher all three origins funnel through. These tests drive
    // each origin separately, because "wired at the shared seam" is a claim
    // about all three and a green wire test says nothing about the loopback.

    /// The keyexprs here are LITERAL on purpose. This gate judges a reply by the
    /// build's own matching rules, and a subset without `keyexpr-wildcard-double`
    /// has no `**` arm at all — a pattern-shaped fixture would make these tests
    /// assert the wildcard atoms rather than the acceptance policy, and Layer
    /// C1f (which runs this module with `--no-default-features`) measured
    /// exactly that. The pattern case is pinned where it belongs, in
    /// [`crate::reply_acceptance`]'s own gated tests.
    #[test]
    fn a_wire_reply_keyed_outside_the_query_never_reaches_the_sink() {
        let mut reg = ReplyRegistry::new();
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = seen.clone();
        reg.register(
            7,
            1,
            None,
            ReplyAcceptance::Matching("demo/inside"),
            move |reply| seen_cb.lock().unwrap().push(reply.keyexpr.to_string()),
            |_| {},
        )
        .expect("no quota is stated on this table");

        // CONTROL first, so a test that stopped delivering everything cannot
        // pass: the reply on the queried key must arrive.
        reg.dispatch_response(
            &response_reply_put(7, 0, Some("demo/inside"), b"in"),
            &HashMap::new(),
        );
        reg.dispatch_response(
            &response_reply_put(7, 0, Some("other/outside"), b"out"),
            &HashMap::new(),
        );

        assert_eq!(
            *seen.lock().unwrap(),
            vec!["demo/inside".to_string()],
            "zenoh drops the non-intersecting reply at session.rs:2847; so must this"
        );
        assert_eq!(
            reg.len(),
            1,
            "a refused reply is not a Final: the entry stays pending"
        );
    }

    #[test]
    fn the_loopback_origin_is_gated_by_the_same_policy() {
        let mut reg = ReplyRegistry::new();
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = seen.clone();
        reg.register(
            7,
            1,
            None,
            ReplyAcceptance::Matching("demo/a"),
            move |reply| seen_cb.lock().unwrap().push(reply.keyexpr.to_string()),
            |_| {},
        )
        .expect("no quota is stated on this table");

        for keyexpr in ["demo/a", "other/outside"] {
            let reply = InboundReply {
                rid: 7,
                keyexpr_literal: keyexpr.to_string(),
                body: InboundReplyBody::Put {
                    payload: b"x".to_vec().into(),
                    attachment: None,
                    encoding: None,
                    source_info: None,
                    timestamp: None,
                },
                responder: None,
                qos: None,
                stamp: Default::default(),
            };
            reg.deliver_local_reply(&reply.record());
        }

        assert_eq!(*seen.lock().unwrap(), vec!["demo/a".to_string()]);
    }

    #[test]
    fn a_refused_reply_is_not_counted_as_fired_on_the_borrowed_origin() {
        // The no-heap third origin, and the count is the discriminator: a
        // `dispatch_borrowed` that returned 1 for a refused reply would report
        // a delivery that never happened to whatever drives the MCU loop.
        let mut reg = ReplyRegistry::new();
        reg.register(
            7,
            1,
            None,
            ReplyAcceptance::Matching("demo/a"),
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");

        let admitted = InboundReply {
            rid: 7,
            keyexpr_literal: "demo/a".to_string(),
            body: InboundReplyBody::Del {
                attachment: None,
                source_info: None,
                timestamp: None,
            },
            responder: None,
            qos: None,
            stamp: Default::default(),
        };
        let refused = InboundReply {
            rid: 7,
            keyexpr_literal: "other/outside".to_string(),
            body: InboundReplyBody::Del {
                attachment: None,
                source_info: None,
                timestamp: None,
            },
            responder: None,
            qos: None,
            stamp: Default::default(),
        };
        assert_eq!(reg.dispatch_borrowed(&admitted.record()), 1);
        assert_eq!(reg.dispatch_borrowed(&refused.record()), 0);
    }

    #[test]
    fn an_err_reply_is_admitted_whatever_it_is_keyed_on() {
        // zenoh's `ResponseBody::Err` arm calls the callback directly and never
        // reaches the intersection test (`zenoh/src/api/session.rs:2790-2825`),
        // and an Err result carries no keyexpr of its own. Gating it would
        // swallow the failure a caller is blocked on.
        let mut reg = ReplyRegistry::new();
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = seen.clone();
        reg.register(
            7,
            1,
            None,
            ReplyAcceptance::Matching("demo/a"),
            move |reply| seen_cb.lock().unwrap().push(reply.keyexpr.to_string()),
            |_| {},
        )
        .expect("no quota is stated on this table");

        reg.dispatch_response(
            &response_err(7, "other/outside", 4, None, b"boom"),
            &HashMap::new(),
        );

        assert_eq!(
            *seen.lock().unwrap(),
            vec!["other/outside".to_string()],
            "an Err reply is never gated on either upstream"
        );
    }

    #[test]
    fn accept_any_delivers_what_matching_would_refuse() {
        // The policy half: the SAME reply, the SAME registration shape, the
        // only difference being what the caller asked for. Without this the
        // suite could not tell an implemented gate from a broken dispatcher.
        let mut reg = ReplyRegistry::new();
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = seen.clone();
        reg.register(
            7,
            1,
            None,
            ReplyAcceptance::Any,
            move |reply| seen_cb.lock().unwrap().push(reply.keyexpr.to_string()),
            |_| {},
        )
        .expect("no quota is stated on this table");

        reg.dispatch_response(
            &response_reply_put(7, 0, Some("other/outside"), b"out"),
            &HashMap::new(),
        );

        assert_eq!(*seen.lock().unwrap(), vec!["other/outside".to_string()]);
    }

    #[test]
    fn a_refused_reply_is_not_flushed_by_a_consolidating_final() {
        // The gate sits AHEAD of `ConsolidatingSink`, where pico puts it
        // (`vendor/zenoh-pico/src/session/query.c:121`, ahead of its
        // consolidation at `:130`). The observable consequence is this: a
        // Latest cache drains into the caller when the final arrives, so a
        // refused reply that had been allowed to ENTER that cache would be
        // delivered later by the flush — after the point any downstream filter
        // runs. Nothing must arrive.
        let mut reg = ReplyRegistry::new();
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = seen.clone();
        let finals = Arc::new(AtomicUsize::new(0));
        let finals_cb = finals.clone();
        reg.register_sink(
            7,
            1,
            None,
            ReplyAcceptance::Matching("demo/a"),
            ConsolidatingSink::new(
                crate::query_mode::ConsolidationMode::Latest,
                BoxedReplySink::new(
                    move |reply: &ReplyRef<'_>| {
                        seen_cb.lock().unwrap().push(reply.keyexpr.to_string())
                    },
                    move |_| {
                        finals_cb.fetch_add(1, Ordering::SeqCst);
                    },
                ),
                <crate::policy::ConsolidationTie as crate::policy_binding::PolicyValue>::DEFAULT,
            ),
        )
        .expect("the alloc backing never rejects");

        reg.dispatch_response(
            &response_reply_put(7, 0, Some("other/outside"), b"out"),
            &HashMap::new(),
        );
        reg.deliver_local_final(7);

        assert!(
            seen.lock().unwrap().is_empty(),
            "a refused reply must never be cached, so the final has nothing to flush"
        );
        assert_eq!(finals.load(Ordering::SeqCst), 1, "the final still fires");
    }

    #[test]
    fn deliver_local_final_decrements_and_fires_when_expected_finals_was_one() {
        // expected_finals = 1 means one Final closes the chain. After
        // deliver_local_final the entry must be removed and on_final
        // must have fired exactly once.
        let mut reg = ReplyRegistry::new();
        let final_count = Arc::new(AtomicUsize::new(0));
        let final_count_cb = final_count.clone();
        reg.register(
            1,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |rid| {
                assert_eq!(rid, 1);
                final_count_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        reg.deliver_local_final(1);
        assert_eq!(final_count.load(Ordering::SeqCst), 1);
        assert!(
            reg.is_empty(),
            "expected_finals=1 closes on the loopback final"
        );
    }

    #[test]
    fn deliver_local_final_with_expected_finals_two_keeps_entry_until_second_final() {
        // expected_finals = 2 (Locality::Any path) — one loopback
        // final + one wire final must BOTH arrive before on_final
        // fires and the entry drops. Mirrors zenoh-pico's
        // _z_pending_query_t._remaining_finals counter semantic.
        let mut reg = ReplyRegistry::new();
        let final_count = Arc::new(AtomicUsize::new(0));
        let final_count_cb = final_count.clone();
        reg.register(
            5,
            2,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |_| {
                final_count_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        reg.deliver_local_final(5);
        assert_eq!(
            final_count.load(Ordering::SeqCst),
            0,
            "first Final must NOT fire on_final when expected_finals = 2"
        );
        assert_eq!(reg.len(), 1, "entry preserved after first of two Finals");

        reg.dispatch_response_final(&response_final_for(5));
        assert_eq!(
            final_count.load(Ordering::SeqCst),
            1,
            "second Final closes the chain"
        );
        assert!(reg.is_empty(), "entry dropped after the closing Final");
    }

    #[test]
    fn deliver_local_final_on_unknown_rid_is_silent_noop() {
        let mut reg = ReplyRegistry::new();
        reg.register(
            7,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| panic!("on_final must not fire on unknown rid"),
        )
        .expect("no quota is stated on this table");

        reg.deliver_local_final(99);
        assert_eq!(
            reg.len(),
            1,
            "unknown-rid loopback final preserves the entry"
        );
    }

    #[test]
    fn dispatch_response_final_decrements_with_expected_finals_two() {
        // Symmetric to deliver_local_final_with_expected_finals_two_*:
        // wire Final decrements but does not fire when a second
        // Final is still expected; the loopback final closes it.
        let mut reg = ReplyRegistry::new();
        let final_count = Arc::new(AtomicUsize::new(0));
        let final_count_cb = final_count.clone();
        reg.register(
            9,
            2,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |_| {
                final_count_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        reg.dispatch_response_final(&response_final_for(9));
        assert_eq!(
            final_count.load(Ordering::SeqCst),
            0,
            "first Final must NOT fire"
        );
        assert_eq!(reg.len(), 1, "entry preserved after first Final");

        reg.deliver_local_final(9);
        assert_eq!(final_count.load(Ordering::SeqCst), 1, "second Final closes");
        assert!(reg.is_empty());
    }

    #[cfg(feature = "query-queryable")]
    #[test]
    fn from_query_reply_put_projects_to_inbound_put() {
        use crate::query::{QueryReply, ReplyBody};
        let qr = QueryReply::Reply {
            rid: 11,
            keyexpr_literal: "sensors/a".to_string(),
            body: ReplyBody::Put(b"value".to_vec()),
            encoding: None,
            timestamp: None,
            responder: None,
            attachment: None,
            source_info: None,
            qos: crate::sample::QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let inbound: InboundReply = qr.into();
        assert_eq!(inbound.rid, 11);
        assert_eq!(inbound.keyexpr_literal, "sensors/a");
        match inbound.body {
            InboundReplyBody::Put { payload, .. } => assert_eq!(payload, b"value"),
            other => panic!("expected Put, got {other:?}"),
        }
    }

    /// R3062 -- a reply staged with a buffer of shared memory projects, for a requester of the
    /// SAME session, as that buffer and not as a copy of its bytes: the payload is the range of
    /// the page the buffer lends a receiver, which the address of its bytes tells from a copy.
    /// The plain reply beside it is the control that the address comparison can fail.
    #[cfg(all(
        feature = "query-queryable",
        feature = "transport-shm",
        feature = "rx-shared-bytes"
    ))]
    #[test]
    fn from_query_reply_put_shared_surfaces_the_buffer_not_a_copy() {
        use crate::extshm::send_test_support::FakeSendBuffer;
        use crate::extshm::ShmSendHandle;
        use crate::query::{QueryReply, ReplyBody};
        let (buffer, reservations) = FakeSendBuffer::new(b"hello shm!!");
        let storage_address = buffer.storage.as_ptr() as usize;
        let staged = |body| QueryReply::Reply {
            rid: 11,
            keyexpr_literal: "sensors/a".to_string(),
            body,
            encoding: None,
            timestamp: None,
            responder: None,
            attachment: None,
            source_info: None,
            qos: crate::sample::QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let address_of = |reply: QueryReply| match InboundReply::from(reply).body {
            InboundReplyBody::Put { payload, .. } => payload.as_slice().as_ptr() as usize,
            other => panic!("expected Put, got {other:?}"),
        };

        assert_eq!(
            address_of(staged(ReplyBody::PutShared(ShmSendHandle::new(buffer)))),
            storage_address,
            "the requester is handed the range of the page the buffer lent"
        );
        assert_ne!(
            address_of(staged(ReplyBody::Put(b"hello shm!!".to_vec()))),
            storage_address,
            "control: a plain reply is its own bytes, so the comparison above can fail"
        );
        assert_eq!(
            reservations.counts(),
            (0, 0, 0),
            "a requester of this very session is handed the view, and no reference is taken \
             for a remote receiver that does not exist"
        );
    }

    /// What a requester of this session keeps of `reply`, handed through the registry as an
    /// engine hands a reply of the session's own queryable (`deliver_local_reply`): the retained
    /// form a requester makes of the view it is handed.
    #[cfg(feature = "query-queryable")]
    fn kept_through_the_registry(reply: &ReplyRef<'_>) -> InboundReply {
        let mut reg = ReplyRegistry::new();
        let kept: Arc<Mutex<Vec<InboundReply>>> = Arc::new(Mutex::new(Vec::new()));
        let keep = kept.clone();
        reg.register(
            reply.rid,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |view| keep.lock().unwrap().push(InboundReply::from_record(view)),
            |_| {},
        )
        .expect("no quota is stated on this table");
        reg.deliver_local_reply(reply);
        let mut kept = kept.lock().unwrap();
        assert_eq!(kept.len(), 1, "the reply reaches its get once");
        kept.remove(0)
    }

    /// What a requester of this session keeps of the reply `parts` describes, in the form an
    /// engine hands a reply of the session's own queryable to the registry.
    #[cfg(feature = "query-queryable")]
    fn kept_local(parts: &crate::reply_stage::ReplyParts<'_>) -> InboundReply {
        kept_through_the_registry(&LocalReplyView::new(*parts).record())
    }

    /// The owned projection of the reply `parts` describes: what an engine handed the registry
    /// before it handed the view, and what the view is held to.
    #[cfg(feature = "query-queryable")]
    fn owned_local(parts: &crate::reply_stage::ReplyParts<'_>) -> InboundReply {
        InboundReply::from(crate::query::QueryReply::from_parts(parts))
    }

    /// A Put or a Del of this session's own queryable carrying every side-band, its timestamp
    /// stamped by the clock `stamp`.
    #[cfg(feature = "query-queryable")]
    fn local_data<'a>(
        body: crate::reply_stage::PartsBody<'a>,
        stamp: &'a [u8],
        source: &'a crate::sample::SourceInfo,
    ) -> crate::reply_stage::AnswerParts<'a> {
        crate::reply_stage::AnswerParts::stated(
            body,
            Some(crate::reply_stage::ReplyEncoding {
                packed_id: 7,
                schema: Some(crate::byte_run::ReplyRun::from(b"schema")),
            }),
            Some(crate::reply_stage::TimestampParts {
                time: 42,
                zid: stamp,
            }),
            Some(crate::byte_run::ReplyRun::from(b"align")),
            Some(source),
        )
    }

    /// A reply of this session's own queryable reads, and is kept, from the view an engine hands
    /// the registry as from the owned projection of the same parts, whatever it carries: a Put and
    /// a Del with every side-band, a timestamp whose clock identity no timestamp carries, a bare
    /// Put, and an Err with and without a schema. Turned red by a view that reads a side-band the
    /// build does not carry, reads one apart from the projection, names an Err's encoding as the
    /// responder gave it, or keeps another QoS, responder or stamp.
    #[cfg(feature = "query-queryable")]
    #[test]
    fn a_local_reply_reads_from_its_view_as_from_its_owned_projection() {
        #[cfg(feature = "query-reply-err")]
        use crate::reply_stage::ErrParts;
        use crate::reply_stage::{AnswerParts, PartsBody, PartsKind, ReplyParts};
        let source = crate::sample::SourceInfo::new(&[1, 2, 3], 4, 5);
        let clock = [7u8; 3];
        let unstampable = [7u8; 17];
        let responder = [9u8; 4];
        let qos = crate::sample::QosLevel::from_parts(
            crate::qos::Priority::DataHigh,
            crate::qos::CongestionControl::Block,
            false,
        );
        let value = PartsBody::Put(crate::byte_run::ReplyRun::of(b"value"));
        let answers = [
            local_data(value, &clock, &source),
            local_data(PartsBody::Del, &clock, &source),
            local_data(value, &unstampable, &source),
            AnswerParts::put(b"bare"),
        ];
        let sample = |answer| PartsKind::Reply {
            answer,
            stamp: None,
        };
        let kinds = [
            sample(&answers[0]),
            sample(&answers[1]),
            sample(&answers[2]),
            sample(&answers[3]),
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err {
                error: &ErrParts {
                    encoding: Some((5, Some(&b"schema"[..]))),
                    payload: b"failed",
                },
            },
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err {
                error: &ErrParts {
                    encoding: Some((5, None)),
                    payload: b"failed",
                },
            },
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err {
                error: &ErrParts {
                    encoding: None,
                    payload: b"",
                },
            },
        ];
        let mut compared = 0usize;
        for kind in kinds {
            let parts = ReplyParts {
                rid: 11,
                keyexpr: "sensors/a",
                responder: Some((&responder[..], 3)),
                qos,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: None,
                kind,
            };
            let view = LocalReplyView::new(parts);
            let owned = owned_local(&parts);
            let (lent, kept) = (view.record(), owned.record());
            assert_eq!(
                (lent.rid, lent.keyexpr, lent.kind, lent.payload),
                (kept.rid, kept.keyexpr, kept.kind, kept.payload)
            );
            assert_eq!(lent.encoding, kept.encoding);
            assert_eq!(lent.attachment, kept.attachment);
            assert_eq!(lent.source_info, kept.source_info);
            assert_eq!(lent.timestamp, kept.timestamp);
            assert_eq!(lent.responder, kept.responder);
            assert_eq!(lent.qos, kept.qos);
            assert_eq!(
                kept_local(&parts),
                kept_through_the_registry(&owned.record())
            );
            compared += 1;
        }
        assert_eq!(compared, kinds.len());
    }

    /// A Put reply of this session's own queryable, described by its parts.
    #[cfg(feature = "query-queryable")]
    fn local_put<'a>(
        answer: &'a crate::reply_stage::AnswerParts<'a>,
    ) -> crate::reply_stage::ReplyParts<'a> {
        crate::reply_stage::ReplyParts {
            rid: 11,
            keyexpr: "sensors/a",
            responder: None,
            qos: crate::sample::QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            kind: crate::reply_stage::PartsKind::Reply {
                answer,
                stamp: None,
            },
        }
    }

    /// The address of a kept Put reply's payload.
    #[cfg(feature = "query-queryable")]
    fn kept_payload_address(kept: &InboundReply) -> usize {
        match &kept.body {
            InboundReplyBody::Put { payload, .. } => payload.as_slice().as_ptr() as usize,
            other => panic!("expected Put, got {other:?}"),
        }
    }

    /// A requester of this session keeps a plain payload of its own queryable's reply as bytes of
    /// its own: what it keeps outlives the responder's buffer. Turned red by a delivery that hands
    /// the requester the responder's bytes to keep as they lie.
    #[cfg(feature = "query-queryable")]
    #[test]
    fn a_local_reply_is_kept_as_a_copy_of_a_plain_payload() {
        let responders = b"value".to_vec();
        let kept = kept_local(&local_put(&crate::reply_stage::AnswerParts::put(
            &responders,
        )));
        assert_ne!(kept_payload_address(&kept), responders.as_ptr() as usize);
        drop(responders);
        assert_eq!(kept.rid, 11);
        assert_eq!(kept.keyexpr_literal, "sensors/a");
        match kept.body {
            InboundReplyBody::Put { payload, .. } => assert_eq!(payload, b"value"),
            other => panic!("expected Put, got {other:?}"),
        }
    }

    /// A requester of this session keeps a buffer of shared memory its own queryable answered with
    /// as the page the buffer lends a receiver, a second reference and not a copy, and no reference
    /// is taken for a remote receiver. The plain reply beside it is the control that the address
    /// comparison can fail. Turned red by a delivery that copies the buffer's bytes for the
    /// requester to keep.
    #[cfg(all(
        feature = "query-queryable",
        feature = "transport-shm",
        feature = "rx-shared-bytes"
    ))]
    #[test]
    fn a_local_reply_is_kept_sharing_its_buffer_of_shared_memory() {
        use crate::extshm::send_test_support::FakeSendBuffer;
        use crate::extshm::ShmSendHandle;
        let (buffer, reservations) = FakeSendBuffer::new(b"hello shm!!");
        let storage_address = buffer.storage.as_ptr() as usize;
        let handle = ShmSendHandle::new(buffer);
        let kept = kept_local(&local_put(&crate::reply_stage::AnswerParts::stated(
            crate::reply_stage::PartsBody::Shared(&handle),
            None,
            None,
            None,
            None,
        )));
        assert_eq!(kept_payload_address(&kept), storage_address);
        let plain = kept_local(&local_put(&crate::reply_stage::AnswerParts::put(
            b"hello shm!!",
        )));
        assert_ne!(
            kept_payload_address(&plain),
            storage_address,
            "control: a plain reply is its own bytes"
        );
        assert_eq!(reservations.counts(), (0, 0, 0));
    }

    /// A buffer of shared memory with no page to lend a receiver of the session.
    #[cfg(all(
        feature = "query-queryable",
        feature = "query-reply-err",
        feature = "transport-shm",
        feature = "rx-shared-bytes"
    ))]
    struct NoPage(&'static [u8]);

    #[cfg(all(
        feature = "query-queryable",
        feature = "query-reply-err",
        feature = "transport-shm",
        feature = "rx-shared-bytes"
    ))]
    impl crate::extshm::ShmSendBuffer for NoPage {
        fn bytes(&self) -> &[u8] {
            self.0
        }

        fn protocol(&self) -> u32 {
            0
        }

        fn receiver_view(&self) -> Option<crate::link::RxBytes> {
            None
        }

        fn reserve_for_receiver(
            self: Arc<Self>,
        ) -> std::boxed::Box<dyn crate::extshm::ShmReservation> {
            unreachable!("no link is sent the reply")
        }
    }

    /// The view of a reply whose maker gave its buffer holds the page the buffer lends and nothing
    /// beside it, of a sample and of an Err alike, reads the buffer's bytes and not what the parts
    /// name, and names the page to keep; one of a buffer that lends no page reads the buffer it was
    /// given; and a Del reads none. What reads the reply before it is given is lent the buffer. The
    /// CONTROL is the view of a buffer lent, which its maker holds beside. Turned red by a view that
    /// keeps the handle beside the page, or reads the payload the parts name.
    #[cfg(all(
        feature = "query-queryable",
        feature = "query-reply-err",
        feature = "transport-shm",
        feature = "rx-shared-bytes"
    ))]
    #[test]
    fn the_view_of_a_given_buffer_holds_its_page_alone() {
        use crate::extshm::send_test_support::FakeSendBuffer;
        use crate::extshm::ShmSendHandle;
        use crate::reply_stage::{AnswerParts, ErrParts, PartsKind, ReplyParts};
        const BODY: &[u8] = b"hello shm!!";
        let answer = AnswerParts::put(b"not read");
        let put = local_put(&answer);
        let error = ErrParts::new(None, None, b"not read");
        let kind = PartsKind::Err { error: &error };
        let err = ReplyParts { kind, ..put };
        for (kind, parts) in [(ReplyKind::Put, put), (ReplyKind::Err, err)] {
            let (buffer, _) = FakeSendBuffer::new(BODY);
            let storage = buffer.storage.clone();
            let handle = ShmSendHandle::new(buffer);
            let lent = |parts: &ReplyParts<'_>| {
                let view = LocalReplyView::new(*parts);
                (view.record().payload.to_vec(), Arc::strong_count(&storage))
            };
            // The page of an Err lent is none: its parts name its bytes.
            let beside = if kind == ReplyKind::Put { 3 } else { 2 };
            assert_eq!(
                parts.over(Some(&handle), lent),
                (BODY.to_vec(), beside),
                "CONTROL: lent, {kind:?}"
            );
            assert_eq!(parts.over(None, lent).0, b"not read", "none given");
            let view = LocalReplyView::given(parts, handle);
            assert_eq!(Arc::strong_count(&storage), 2, "the page's, {kind:?}");
            let record = view.record();
            assert_eq!(
                (record.kind, record.payload.to_vec()),
                (kind, BODY.to_vec())
            );
            let page = record.payload_shared.expect("the page to keep");
            assert_eq!(page.as_slice().as_ptr(), storage.as_ptr());

            let view = LocalReplyView::given(parts, ShmSendHandle::new(Arc::new(NoPage(BODY))));
            let record = view.record();
            assert_eq!(record.payload.to_vec(), BODY, "lends no page, {kind:?}");
            assert!(record.payload_shared.is_none());
        }
        let del = AnswerParts::keyed_del("sensors/a");
        let given = ShmSendHandle::new(Arc::new(NoPage(BODY)));
        let del = LocalReplyView::given(local_put(&del), given);
        assert_eq!(del.record().kind, ReplyKind::Del);
        assert!(del.record().payload.to_vec().is_empty());
    }

    /// A8b — the loopback receive twin: a `QueryReply` staged with an
    /// attachment + encoding (the A8a emit) projects through
    /// `From<QueryReply>` so a SessionLocal reply surfaces the same metadata
    /// a wire (Remote) reply would. The side-bands are gated on the same
    /// `pubsub-attachment` / `pubsub-encoding` as the wire decode, so the two
    /// paths carry the same CONTENT when both are present.
    #[cfg(all(
        feature = "query-queryable",
        feature = "pubsub-attachment",
        feature = "pubsub-encoding"
    ))]
    #[test]
    fn from_query_reply_put_surfaces_attachment_and_encoding() {
        use crate::query::{QueryReply, ReplyBody};
        use crate::sample::EncodingHint;
        let qr = QueryReply::Reply {
            rid: 11,
            keyexpr_literal: "sensors/a".to_string(),
            body: ReplyBody::Put(b"value".to_vec()),
            encoding: Some(EncodingHint {
                packed_id: 7,
                schema: None,
            }),
            timestamp: None,
            responder: None,
            attachment: Some(b"align".to_vec()),
            source_info: None,
            qos: crate::sample::QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let inbound: InboundReply = qr.into();
        match inbound.body {
            InboundReplyBody::Put {
                payload,
                attachment,
                encoding,
                source_info: _,
                timestamp: _,
            } => {
                assert_eq!(payload, b"value");
                assert_eq!(attachment.as_deref(), Some(&b"align"[..]));
                assert_eq!(encoding, Some((7, None)));
            }
            other => panic!("expected Put, got {other:?}"),
        }
    }

    #[cfg(feature = "query-queryable")]
    #[test]
    fn from_query_reply_del_projects_to_inbound_del() {
        use crate::query::{QueryReply, ReplyBody};
        let qr = QueryReply::Reply {
            rid: 12,
            keyexpr_literal: "sensors/b".to_string(),
            body: ReplyBody::Del,
            encoding: None,
            timestamp: None,
            responder: Some((vec![0xaa, 0xbb], 5)),
            attachment: None,
            source_info: None,
            qos: crate::sample::QosLevel::from_raw(0b0001_0011),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let inbound: InboundReply = qr.into();
        assert_eq!(inbound.rid, 12);
        assert_eq!(inbound.keyexpr_literal, "sensors/b");
        assert_eq!(
            inbound.body,
            InboundReplyBody::Del {
                attachment: None,
                source_info: None,
                timestamp: None,
            }
        );
        // The responder and the QoS cross the projection as the wire decode reads them off the
        // Response, so a requester of this session is shown what a remote one is.
        assert_eq!(inbound.responder, Some((vec![0xaa, 0xbb], 5)));
        assert_eq!(
            inbound.qos,
            Some(crate::sample::QosLevel::from_raw(0b0001_0011))
        );
    }

    // R311y315 — `query-reply-err` joined the gate: the fixture stages a
    // `QueryReply::Err`, which that feature now gates.
    #[cfg(all(feature = "query-queryable", feature = "query-reply-err"))]
    #[test]
    fn from_query_reply_err_projects_to_inbound_err() {
        use crate::query::QueryReply;
        let qr = QueryReply::Err {
            rid: 13,
            keyexpr_literal: "sensors/c".to_string(),
            encoding: Some((4, Some(b"schema_v1".to_vec()))),
            payload: b"err-payload".to_vec(),
            responder: Some((vec![0x01], 9)),
            qos: crate::sample::QosLevel::from_raw(0b0000_0110),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let inbound: InboundReply = qr.into();
        assert_eq!(inbound.rid, 13);
        assert_eq!(inbound.keyexpr_literal, "sensors/c");
        assert_eq!(inbound.responder, Some((vec![0x01], 9)));
        assert_eq!(
            inbound.qos,
            Some(crate::sample::QosLevel::from_raw(0b0000_0110))
        );
        match inbound.body {
            InboundReplyBody::Err { encoding, payload } => {
                // The id 4 and a schema, packed as the wire packs them: (4 << 1) | 1.
                assert_eq!(encoding, Some((9, Some(b"schema_v1".to_vec()))));
                assert_eq!(payload, b"err-payload");
            }
            other => panic!("expected Err, got {other:?}"),
        }
    }

    // ── R311y296 next_deadline_ms unit tests ──

    /// The wake-arm read: earliest deadline wins, `None` entries impose no
    /// wake, and an empty table arms nothing.
    #[test]
    fn next_deadline_ms_reports_the_earliest_pending_deadline() {
        let mut reg = ReplyRegistry::new();
        assert_eq!(reg.next_deadline_ms(), None, "an empty table arms no wake");

        reg.register(
            1,
            1,
            Some(3000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");
        assert_eq!(reg.next_deadline_ms(), Some(3000));

        // A LATER registration with an EARLIER deadline must win — the table
        // is registration-ordered, so this is the case a "first entry" read
        // would get wrong.
        reg.register(
            2,
            1,
            Some(1500),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");
        assert_eq!(
            reg.next_deadline_ms(),
            Some(1500),
            "the earliest deadline arms the wake regardless of insertion order"
        );

        // `deadline_ms == None` is the never-expire path (R311y326: reached on a
        // query-timeout-off build / register-level 0, not a default query): it
        // imposes no wake, exactly as `sweep_timed_out` never sweeps it.
        reg.register(
            3,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");
        assert_eq!(
            reg.next_deadline_ms(),
            Some(1500),
            "a never-expiring entry must not arm a wake"
        );
    }

    /// The watermark a holder passes the sweep over by is lowered as a deadline is registered,
    /// stays where it is through an entry that never expires, and is worked out again by a
    /// sweep: from the next deadline left, and to none once none is left. Turned red by a
    /// register that leaves it high (a sweep passed over past its deadline) or a sweep that
    /// leaves it low.
    #[test]
    fn due_ms_falls_with_a_registered_deadline_and_rises_with_a_sweep() {
        let mut reg = ReplyRegistry::new();
        assert_eq!(reg.due_ms(), u64::MAX, "an empty table is due never");
        for (rid, deadline_ms) in [(1, Some(2000)), (2, None), (3, Some(1000))] {
            reg.register(
                rid,
                1,
                deadline_ms,
                crate::reply_acceptance::ReplyAcceptance::Any,
                |_| {},
                |_| {},
            )
            .expect("no quota is stated on this table");
        }
        assert_eq!(reg.due_ms(), 1000, "the earliest deadline registered");
        assert_eq!(reg.sweep_timed_out(999), 0);
        assert_eq!(reg.due_ms(), 1000, "a sweep before it ends nothing");
        assert_eq!(reg.sweep_timed_out(1000), 1);
        assert_eq!(reg.due_ms(), 2000, "the next deadline left");
        assert_eq!(reg.sweep_timed_out(2000), 1);
        assert_eq!(
            reg.due_ms(),
            u64::MAX,
            "only an entry that never expires is left"
        );
    }

    /// The earliest deadline is kept as entries end by every road besides the sweep: a Final
    /// (the last of two an entry owes), an unregistration, the loss of the face and the drop of
    /// the table. Each leaves the earliest of the entries left, as a walk of them reads it, and
    /// none once none is left. Turned red by a road that leaves the deadline of an entry gone, or
    /// that moves it when an entry that is not the earliest ends.
    #[test]
    fn due_ms_is_the_earliest_left_after_every_end_of_an_entry() {
        let mut reg = ReplyRegistry::new();
        for (rid, finals, deadline_ms) in [
            (1, 1, Some(300)),
            (2, 1, Some(100)),
            (3, 1, None),
            (4, 1, Some(200)),
            (5, 2, Some(100)),
        ] {
            reg.register(
                rid,
                finals,
                deadline_ms,
                crate::reply_acceptance::ReplyAcceptance::Any,
                |_| {},
                |_| {},
            )
            .expect("no quota is stated on this table");
        }
        assert_eq!(reg.due_ms(), 100);
        reg.deliver_local_final(2);
        assert_eq!(reg.due_ms(), 100, "the other entry at 100 is left");
        reg.deliver_local_final(5);
        assert_eq!(
            reg.due_ms(),
            100,
            "an entry that owes one more Final is left"
        );
        reg.deliver_local_final(5);
        assert_eq!(reg.due_ms(), 200, "the earliest left after the Finals");
        assert_eq!(Some(reg.due_ms()), reg.next_deadline_ms());
        assert!(reg.unregister(1));
        assert_eq!(reg.due_ms(), 200, "a later entry's end moved it");
        assert!(reg.unregister(4));
        assert_eq!(
            reg.due_ms(),
            u64::MAX,
            "only an entry that never expires is left"
        );
        assert_eq!(reg.next_deadline_ms(), None);
        reg.register(
            6,
            1,
            Some(50),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");
        assert_eq!(reg.due_ms(), 50);
        assert_eq!(reg.finish_all(), 2, "the entries at 50 and with none");
        assert_eq!(reg.due_ms(), u64::MAX, "the face's loss left a deadline");
        reg.register(
            7,
            1,
            Some(60),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");
        reg.clear();
        assert_eq!(reg.due_ms(), u64::MAX, "the table's drop left a deadline");
    }

    /// Sweeping the earliest entry re-arms on the next one, and a table
    /// holding only never-expiring entries arms nothing — the two transitions
    /// a drive loop's wake `min` depends on.
    #[test]
    fn next_deadline_ms_re_arms_after_a_sweep() {
        let mut reg = ReplyRegistry::new();
        reg.register(
            1,
            1,
            Some(1000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");
        reg.register(
            2,
            1,
            Some(2000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");
        reg.register(
            3,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");
        assert_eq!(reg.next_deadline_ms(), Some(1000));

        assert_eq!(reg.sweep_timed_out(1000), 1, "the boundary entry expires");
        assert_eq!(
            reg.next_deadline_ms(),
            Some(2000),
            "the wake re-arms on the next-earliest deadline"
        );

        assert_eq!(reg.sweep_timed_out(2000), 1);
        assert_eq!(
            reg.next_deadline_ms(),
            None,
            "only the never-expiring entry remains, so nothing arms a wake"
        );
        assert!(!reg.is_empty(), "...but it is still pending");
    }

    /// The link the entries were asked over is gone: every pending entry ends with its final,
    /// whatever its deadline (a far one, none), the replies it had stand, and a final that
    /// comes late finds nothing.
    #[test]
    fn finish_all_ends_every_pending_entry_with_its_final() {
        let mut reg = ReplyRegistry::new();
        let ended = Arc::new(Mutex::new(Vec::<crate::wire_id::RequestId>::new()));
        for (rid, deadline) in [(21u32, Some(u64::MAX)), (22, None), (23, Some(1))] {
            let ended = ended.clone();
            reg.register(
                rid,
                1,
                deadline,
                crate::reply_acceptance::ReplyAcceptance::Any,
                |_| {},
                move |rid| ended.lock().unwrap().push(rid),
            )
            .expect("no quota is stated on this table");
        }

        assert_eq!(reg.finish_all(), 3, "all three entries are ended");
        let mut got = ended.lock().unwrap().clone();
        got.sort_unstable();
        assert_eq!(got, [21, 22, 23], "each gets the final of its own id");
        assert!(reg.is_empty(), "and none is left pending");

        reg.deliver_local_final(21);
        assert_eq!(
            ended.lock().unwrap().len(),
            3,
            "a late final ends nothing again"
        );
        assert_eq!(reg.finish_all(), 0, "an empty table has nothing to end");
    }

    // ── R261 sweep_timed_out unit tests ──

    #[test]
    fn sweep_timed_out_drops_expired_pending_and_fires_on_final() {
        let mut reg = ReplyRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_cb = fired.clone();
        // deadline = 1000ms; on_final asserts rid + counts firing.
        reg.register(
            7,
            1,
            Some(1000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |rid| {
                assert_eq!(rid, 7, "on_final must carry the registered rid");
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        // now_ms = 1500 > deadline 1000 → expired.
        let swept = reg.sweep_timed_out(1500);
        assert_eq!(swept, 1, "one expired entry must be swept");
        assert_eq!(fired.load(Ordering::SeqCst), 1, "on_final fires once");
        assert!(reg.is_empty(), "expired entry must be removed from table");
    }

    /// R311y323 — the SWEEP delivers the timeout error, proven at the registry
    /// (not the sink seam): `sweep_timed_out` must route through `on_timeout`,
    /// not a bare `on_final`. This is the wiring half — the reply_sink unit
    /// tests prove the sink's contract and say nothing about which method the
    /// registry calls.
    ///
    /// The gate is deliberately absent from this crate and cannot be here: it
    /// does not declare `query-timeout` (a wz-runtime-tokio terminal feature).
    ///
    /// R311y339 — this used to add that "the runtime gates by ARMING —
    /// `effective_timeout_ms()` reads 0 with the feature off, so `deadline_ms`
    /// stays None and this sweep sees nothing". RETRACTED — and WHERE the
    /// retraction came from is the point. y325 already killed this exact
    /// generalisation inside [`ReplyRegistry::sweep_timed_out`], the very
    /// method under test here, and its retraction landed only on the code it
    /// was reading; this copy, in the test's own doc, outlived it.
    /// [`ReplyRegistry::register`] AND [`ReplyRegistry::register_sink`] are
    /// both pub and ungated (y325 named the pair; dropping one understates the
    /// hole), so a consumer arms a deadline without the accessor. One does:
    /// wz-ap-demo reads `--query-timeout-ms` straight into `register`, and
    /// carries zero `feature = "query-timeout"` sites — so on a build with the
    /// atom OFF it arms anyway and this sweep sees it. The narrower claim is
    /// the true one: `Session::query` and `query_aliased` resolve their
    /// deadline through `effective_timeout_ms()` before calling
    /// `register_sink`, so THOSE two are gated. The sweep itself promises
    /// nothing.
    ///
    /// (y325's copy cites `session/mod.rs:1930` / `:2209` for those two arming
    /// sites; both line numbers have since rotted to unrelated code. Cite the
    /// symbols — a line number is a position, and positions move.)
    #[test]
    fn sweep_timed_out_synthesizes_the_timeout_error_before_the_final() {
        let mut reg = ReplyRegistry::new();
        // `type` alias per clippy::type_complexity — the same factoring
        // `BoxedReplyFn` uses in reply_sink.rs.
        type SeenReplies = Arc<Mutex<Vec<(String, Vec<u8>)>>>;
        let seen: SeenReplies = Arc::new(Mutex::new(Vec::new()));
        let order: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = seen.clone();
        let order_reply = order.clone();
        let order_final = order.clone();
        reg.register(
            7,
            1,
            Some(1000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| {
                order_reply.lock().unwrap().push("reply");
                seen_cb
                    .lock()
                    .unwrap()
                    .push((reply.keyexpr.to_string(), reply.payload.to_vec()));
            },
            move |_| order_final.lock().unwrap().push("final"),
        )
        .expect("no quota is stated on this table");

        let swept = reg.sweep_timed_out(1500);
        assert_eq!(swept, 1);
        assert_eq!(
            *seen.lock().unwrap(),
            vec![(String::new(), b"Timeout".to_vec())],
            "the sweep must synthesize Err(Timeout) -- a caller cannot otherwise \
             tell a timeout from a peer's normal Final"
        );
        assert_eq!(
            *order.lock().unwrap(),
            vec!["reply", "final"],
            "Reply-before-Final holds on the timeout path too"
        );
        assert!(reg.is_empty());
    }

    #[test]
    fn sweep_timed_out_keeps_unexpired_pending_and_fires_nothing() {
        let mut reg = ReplyRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_cb = fired.clone();
        reg.register(
            9,
            1,
            Some(2000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |_| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        // now_ms = 500 < deadline 2000 → not expired.
        let swept = reg.sweep_timed_out(500);
        assert_eq!(swept, 0, "no entry must be swept");
        assert_eq!(fired.load(Ordering::SeqCst), 0, "on_final must not fire");
        assert_eq!(reg.len(), 1, "unexpired entry must remain pending");
    }

    #[test]
    fn sweep_timed_out_skips_none_deadline_entries() {
        // deadline_ms = None ("never expire") entries must survive any
        // sweep_timed_out call, regardless of now_ms. This pins the registry
        // contract for the None-deadline path. R311y326 — that path is reached by
        // a query-timeout-OFF build, the demo's register-level 0, and relay
        // meta with no timeout ext; a default Session::query on a query-timeout
        // build does NOT exercise it (it resolves 0 to the platform default).
        let mut reg = ReplyRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_cb = fired.clone();
        reg.register(
            13,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |_| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        let swept = reg.sweep_timed_out(u64::MAX);
        assert_eq!(swept, 0, "None-deadline entry must not be swept");
        assert_eq!(fired.load(Ordering::SeqCst), 0, "on_final must not fire");
        assert_eq!(reg.len(), 1, "None-deadline entry must remain pending");
    }

    #[test]
    fn sweep_timed_out_partitions_mixed_batch_correctly() {
        // Three entries: one expired, one unexpired, one None-deadline.
        // After sweep at now_ms = 1500: only the expired entry is
        // dropped + fires on_final. The other two stay.
        let mut reg = ReplyRegistry::new();
        let fired_a = Arc::new(AtomicUsize::new(0));
        let fired_b = Arc::new(AtomicUsize::new(0));
        let fired_c = Arc::new(AtomicUsize::new(0));
        let fa = fired_a.clone();
        let fb = fired_b.clone();
        let fc = fired_c.clone();
        reg.register(
            1,
            1,
            Some(1000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |_| {
                fa.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");
        reg.register(
            2,
            1,
            Some(2000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |_| {
                fb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");
        reg.register(
            3,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |_| {
                fc.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        let swept = reg.sweep_timed_out(1500);
        assert_eq!(swept, 1, "only entry 1 (deadline=1000) must be swept");
        assert_eq!(fired_a.load(Ordering::SeqCst), 1, "rid=1 on_final fires");
        assert_eq!(
            fired_b.load(Ordering::SeqCst),
            0,
            "rid=2 on_final does NOT fire"
        );
        assert_eq!(
            fired_c.load(Ordering::SeqCst),
            0,
            "rid=3 on_final does NOT fire"
        );
        assert_eq!(reg.len(), 2, "rid=2 + rid=3 remain pending");
    }

    #[test]
    fn sweep_timed_out_boundary_now_ms_equals_deadline_is_expired() {
        // The contract uses `deadline <= now_ms` (inclusive). At the
        // exact deadline tick the entry is considered expired so a
        // sweep call running at the same ms as the deadline does not
        // miss the entry on a one-tick granularity.
        let mut reg = ReplyRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_cb = fired.clone();
        reg.register(
            5,
            1,
            Some(1000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |_| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        let swept = reg.sweep_timed_out(1000);
        assert_eq!(swept, 1, "entry at deadline==now must be swept (inclusive)");
        assert_eq!(fired.load(Ordering::SeqCst), 1);
        assert!(reg.is_empty());
    }

    #[test]
    fn sweep_timed_out_is_idempotent_second_call_returns_zero() {
        // After the first sweep removes the expired entry, a second
        // sweep at the same (or any later) now_ms must return 0 and
        // leave the registry untouched. No double-fire of on_final.
        let mut reg = ReplyRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_cb = fired.clone();
        reg.register(
            7,
            1,
            Some(1000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |_| {
                fired_cb.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        assert_eq!(
            reg.sweep_timed_out(1500),
            1,
            "first sweep finds the expired entry"
        );
        assert_eq!(reg.sweep_timed_out(1500), 0, "second sweep is a no-op");
        assert_eq!(
            reg.sweep_timed_out(u64::MAX),
            0,
            "later sweep is also a no-op"
        );
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "on_final fires exactly once total"
        );
    }

    #[test]
    fn sweep_timed_out_drops_duplicate_rid_entries_independently() {
        // Duplicate-rid registrations with the same deadline_ms must
        // both be swept on a single sweep call. on_final fires once
        // per entry (registration order). Mirrors the duplicate-rid
        // contract on the wire/loopback Final path.
        let mut reg = ReplyRegistry::new();
        let order: Arc<Mutex<Vec<crate::wire_id::RequestId>>> = Arc::new(Mutex::new(Vec::new()));
        let order_a = order.clone();
        let order_b = order.clone();
        reg.register(
            7,
            1,
            Some(1000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |rid| order_a.lock().unwrap().push(rid),
        )
        .expect("no quota is stated on this table");
        reg.register(
            7,
            1,
            Some(1000),
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            move |rid| order_b.lock().unwrap().push(rid),
        )
        .expect("no quota is stated on this table");

        let swept = reg.sweep_timed_out(1500);
        assert_eq!(swept, 2, "both duplicate-rid entries must be swept");
        assert_eq!(
            *order.lock().unwrap(),
            vec![7, 7],
            "on_final fires once per entry (registration order preserved)",
        );
        assert!(reg.is_empty());
    }

    /// R311gb (Track 2) — direct exercise of the no-heap fire entry
    /// `dispatch_borrowed`: delivers a borrowed `ReplyRef` to the
    /// pending entry whose rid matches (and filters non-matching rids),
    /// the MCU on_reply path that does not materialize an owned
    /// `InboundReply`.
    #[test]
    fn dispatch_borrowed_delivers_borrowed_reply_to_matching_pending() {
        use crate::reply_sink::ReplyRef;
        let mut reg = ReplyRegistry::new();
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |v: &ReplyRef<'_>| {
                assert_eq!(v.rid, 42);
                assert_eq!(v.payload, b"v");
                h.fetch_add(1, Ordering::SeqCst);
            },
            |_rid| {},
        )
        .expect("no quota is stated on this table");
        let fired = reg.dispatch_borrowed(&ReplyRef::new(42, "q/k", ReplyKind::Put, b"v"));
        assert_eq!(fired, 1);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let none = reg.dispatch_borrowed(&ReplyRef::new(99, "q/k", ReplyKind::Put, b""));
        assert_eq!(none, 0, "non-matching rid does not fire");
    }

    /// A reply from a peer of the given id, for the tests of a table whose ids each name one entry.
    fn put_reply(rid: crate::wire_id::RequestId) -> crate::reply_sink::ReplyRef<'static> {
        crate::reply_sink::ReplyRef::new(rid, "q/k", ReplyKind::Put, b"v")
    }

    /// An id names its entry by the row it carries and the serial above it: once the row is held
    /// again under a later serial, a reply or a Final of the earlier id reaches no entry, and the
    /// later id reaches its own. Turned red by the carried row taken for the entry without the
    /// whole id compared (`row_of`), which hands the earlier id's reply to the later entry.
    #[test]
    fn a_row_held_again_is_not_named_by_the_id_of_its_earlier_entry() {
        use crate::wire_id::{request_id_at, request_row};
        let mut reg = ReplyRegistry::new();
        let seen: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
        let earlier = request_id_at(1, reg.next_row());
        let seen_earlier = seen.clone();
        reg.register(
            earlier,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| seen_earlier.lock().unwrap().push("earlier"),
            |_| {},
        )
        .expect("no quota is stated on this table");
        reg.final_to_one(earlier);
        assert!(reg.is_empty(), "the earlier entry ended at its Final");
        assert!(!reg.awaits(earlier));
        let later = request_id_at(2, reg.next_row());
        assert_eq!(request_row(earlier), request_row(later), "the same row");
        assert_ne!(earlier, later);
        assert!(!reg.awaits(later), "before it is registered");
        let seen_later = seen.clone();
        let ended = Arc::new(AtomicUsize::new(0));
        let ended_later = ended.clone();
        reg.register(
            later,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| seen_later.lock().unwrap().push("later"),
            move |_| {
                ended_later.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");
        assert!(
            !reg.reply_to_one(&put_reply(earlier)),
            "no entry of that id"
        );
        reg.final_to_one(earlier);
        assert_eq!(
            reg.len(),
            1,
            "the later entry is not ended by the earlier id"
        );
        assert!(reg.reply_to_one(&put_reply(later)));
        assert_eq!(*seen.lock().unwrap(), vec!["later"]);
        reg.final_to_one(later);
        assert_eq!(ended.load(Ordering::SeqCst), 1);
        assert!(reg.is_empty());
    }

    /// An entry that an earlier one's end moved to the front is still named by its id, though the
    /// row it carries no longer holds it, and an entry owed two Finals ends at the second, its
    /// deadline leaving the table's with it. Turned red by the walk left out of `row_of` (the
    /// moved entry is then never answered), or by an entry ended at its first Final of two.
    #[test]
    fn an_entry_moved_by_an_earlier_end_is_found_and_ends_at_its_last_final() {
        use crate::wire_id::request_id_at;
        let mut reg = ReplyRegistry::new();
        let replies = Arc::new(AtomicUsize::new(0));
        let ends = Arc::new(AtomicUsize::new(0));
        let first = request_id_at(1, reg.next_row());
        reg.register(
            first,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            |_| {},
            |_| {},
        )
        .expect("no quota is stated on this table");
        let second = request_id_at(2, reg.next_row());
        let replies_second = replies.clone();
        let ends_second = ends.clone();
        reg.register(
            second,
            2,
            Some(100),
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| {
                replies_second.fetch_add(1, Ordering::SeqCst);
            },
            move |_| {
                ends_second.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");
        reg.final_to_one(first);
        assert_eq!(reg.len(), 1);
        assert!(reg.reply_to_one(&put_reply(second)), "found past its row");
        assert_eq!(replies.load(Ordering::SeqCst), 1);
        reg.final_to_one(second);
        assert_eq!(
            ends.load(Ordering::SeqCst),
            0,
            "one Final of two is owed still"
        );
        assert_eq!(reg.due_ms(), 100);
        reg.final_to_one(second);
        assert_eq!(ends.load(Ordering::SeqCst), 1);
        assert!(reg.is_empty());
        assert_eq!(reg.due_ms(), u64::MAX, "its deadline left with it");
    }

    /// The read a face keeps of its peer's Responses holds no byte in a build with no shared memory:
    /// what every face would hold alike (the key gate) is its session's. Turned red by a field of
    /// the read that is no part of shared memory's receive side.
    #[cfg(not(feature = "transport-shm"))]
    #[test]
    fn a_faces_read_of_responses_holds_nothing_the_session_holds_once() {
        assert_eq!(core::mem::size_of::<ReplyReceive>(), 0);
    }

    /// A closed key set drops a reply a peer sent on a key outside the set, on every path that
    /// reaches the shared seam, and leaves an error reply and the application's own loopback reply
    /// alone. The pending query stays, since only its final removes it.
    #[cfg(feature = "key-set-closed")]
    #[test]
    fn a_closed_key_set_drops_a_peers_reply_outside_it() {
        use crate::key_catalogue::tests::TABLE;
        use crate::key_gate::KeyGate;
        use crate::reply_sink::ReplyRef;
        let mut reg = ReplyRegistry::new();
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        reg.register(
            5,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_: &ReplyRef<'_>| {
                h.fetch_add(1, Ordering::SeqCst);
            },
            |_rid| {},
        )
        .expect("no quota is stated on this table");
        reg.set_key_gate(KeyGate::closed(&TABLE));
        let reply = |keyexpr, kind| ReplyRef::new(5, keyexpr, kind, b"v");
        // `a/b` is a key of the set; `a/c` is not.
        assert_eq!(reg.dispatch_borrowed(&reply("a/b", ReplyKind::Put)), 1);
        assert_eq!(reg.dispatch_borrowed(&reply("a/c", ReplyKind::Put)), 0);
        assert_eq!(reg.dispatch_borrowed(&reply("a/c", ReplyKind::Del)), 0);
        assert_eq!(reg.key_gate_refused().outside_set, 2);
        // An error reply names no key the set could hold.
        assert_eq!(reg.dispatch_borrowed(&reply("", ReplyKind::Err)), 1);
        // The application's own loopback reply is not a peer's.
        let own = InboundReply {
            rid: 5,
            keyexpr_literal: "a/c".to_string(),
            body: InboundReplyBody::Put {
                payload: b"v".to_vec().into(),
                attachment: None,
                encoding: None,
                source_info: None,
                timestamp: None,
            },
            responder: None,
            qos: None,
            stamp: Default::default(),
        };
        reg.deliver_local_reply(&own.record());
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        assert_eq!(reg.len(), 1, "a dropped reply does not retire the query");
        // An open registry takes every key.
        reg.set_key_gate(KeyGate::open());
        assert_eq!(reg.dispatch_borrowed(&reply("a/c", ReplyKind::Put)), 1);
    }
}

// ── decode-side feature-isolation NEG (reply-body consumer OFF) ──
//
// The main `mod tests` above gates on
// `any(pubsub-put, query-reply)` AND `any(pubsub-delete, query-reply)`
// (R311fn — the reply-DECODE-capability predicate), so it is entirely
// cfg'd out under a subset that turns `codec-response` ON but leaves
// every reply-body consumer marker OFF — the `queryable-only` plane
// (`query-queryable` pulls in `codec-response` for the reply *emit*
// side, while the getter consumer features `query-reply` / `pubsub-put`
// / `pubsub-delete` stay OFF). There the inbound reply-body arms of
// `dispatch_response` (Put = `cfg(any(pubsub-put, query-reply))`,
// Del = `cfg(any(pubsub-delete, query-reply))`) are both cfg'd out, so
// an inbound `Response(Reply)` of either body falls through to the
// `_ => return` silent drop (the query-side mirror of the pubsub
// `dispatch` Push arms guarded by `mod decode_isolation_tests` in
// `pubsub.rs`). Layer C1h proves this subset BUILDS; Layer F proves the
// off consumer SHRINKS the binary — only these pin the receive
// BEHAVIOUR: an inbound `Response(Reply)` Put / Del fires NO pending
// `on_reply`, while a `Response(Err)` (whose arm is unconditional)
// still fires through the same entry, proving the drop is body-variant-
// selective and the pending table itself is live (not a dead registry).
// The module gate selects exactly the codec-response-on / reply-
// consumer-off builds; the run-ci C1h queryable-only profile is
// promoted to a `cargo test` so these RUN, which no other lane does
// (C1c-g each pin a reply-consumer marker ON, cfg'ing the module out).
#[cfg(test)]
#[cfg(all(
    feature = "alloc",
    feature = "codec-response",
    not(feature = "pubsub-put"),
    not(feature = "pubsub-delete"),
    not(feature = "query-reply"),
))]
mod decode_isolation_tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use hashbrown::HashMap;
    use std::sync::Arc;
    use wz_codecs::lent::{
        Encoding, Err as ErrBody, MsgDel, MsgPut, Reply, ReplyVariant, Response, ResponseVariant,
        Wireexpr, WireexprLocal, WireexprVariant,
    };

    /// A fixture's borrowed bytes at the bounds of the field they fill.
    fn bytes<const MAX: usize, const MIN: usize>(
        value: &[u8],
    ) -> sce_forge_runtime::codec::Bytes<'_, MAX, MIN> {
        sce_forge_runtime::codec::Bytes::try_from(value).expect("a fixture is within its bound")
    }

    /// A fixture's borrowed text at the bounds of the field it fills.
    fn text<const MAX: usize, const MIN: usize>(
        value: &str,
    ) -> sce_forge_runtime::codec::Text<'_, MAX, MIN> {
        sce_forge_runtime::codec::Text::try_from(value).expect("a fixture is within its bound")
    }

    /// A Put-bodied `Response(Reply)` for `suffix` (literal local
    /// wireexpr, id=0 → suffix resolves verbatim, no peer table).
    /// Constructible regardless of `pubsub-put` / `query-reply` — those
    /// features gate the dispatch consumer arm, not the `codec-response`
    /// wire variant.
    fn response_reply_put(
        rid: crate::wire_id::RequestId,
        suffix: &str,
        payload: &[u8],
    ) -> ResponseOwned {
        let keyexpr = Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: Some(suffix.len() as u64).into(),
                suffix: Some(text(suffix)).into(),
            }),
        };
        let reply = Reply {
            body: ReplyVariant::CodecZenohMsgPut(MsgPut {
                payload_len: Some(payload.len() as u64).into(),
                extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                    extensions: None,
                    payload: bytes(payload),
                },
                ..MsgPut::default()
            }),
            ..Reply::default()
        };
        Response {
            request_id: rid,
            keyexpr,
            body: ResponseVariant::CodecZenohReply(reply),
            ..Response::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// A Del-bodied `Response(Reply)` for `suffix`. Constructible
    /// regardless of `pubsub-delete` / `query-reply` (same reason as
    /// [`response_reply_put`]).
    fn response_reply_del(rid: crate::wire_id::RequestId, suffix: &str) -> ResponseOwned {
        let keyexpr = Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: Some(suffix.len() as u64).into(),
                suffix: Some(text(suffix)).into(),
            }),
        };
        let reply = Reply {
            body: ReplyVariant::CodecZenohMsgDel(MsgDel::default()),
            ..Reply::default()
        };
        Response {
            request_id: rid,
            keyexpr,
            body: ResponseVariant::CodecZenohReply(reply),
            ..Response::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// An Err-bodied `Response` for `suffix`. The Err arm of
    /// `dispatch_response` is unconditional, so this is the live
    /// contrast that proves the pending entry is not dead.
    fn response_err(rid: crate::wire_id::RequestId, suffix: &str, payload: &[u8]) -> ResponseOwned {
        let keyexpr = Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: Some(suffix.len() as u64).into(),
                suffix: Some(text(suffix)).into(),
            }),
        };
        let err_body = ErrBody {
            encoding: Some(Encoding {
                packed_id: 0,
                schema_len: None.into(),
                schema: None.into(),
            })
            .into(),
            payload_len: payload.len() as u64,
            payload: bytes(payload),
            ..ErrBody::default()
        };
        Response {
            request_id: rid,
            keyexpr,
            body: ResponseVariant::CodecZenohErr(err_body),
            ..Response::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    #[test]
    fn inbound_reply_put_body_is_dropped_when_reply_consumer_off() {
        let mut reg = ReplyRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        reg.register(
            42,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        // Put body → `pubsub-put` / `query-reply` arm cfg'd out →
        // `_ => return` silent drop.
        reg.dispatch_response(
            &response_reply_put(42, "home/temp", b"21.0"),
            &HashMap::new(),
        );
        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "inbound Reply(Put) must not fire on_reply when the reply consumer is off"
        );

        // Err body still fires through the same pending entry — proves
        // the drop is body-variant-selective, not a dead registry.
        reg.dispatch_response(&response_err(42, "home/temp", b"oops"), &HashMap::new());
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "inbound Reply(Err) still fires (Err arm is unconditional)"
        );
    }

    #[test]
    fn inbound_reply_del_body_is_dropped_when_reply_consumer_off() {
        let mut reg = ReplyRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        reg.register(
            9,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |_| {
                f.fetch_add(1, Ordering::SeqCst);
            },
            |_| {},
        )
        .expect("no quota is stated on this table");

        // Del body → `pubsub-delete` / `query-reply` arm cfg'd out →
        // `_ => return` silent drop.
        reg.dispatch_response(&response_reply_del(9, "clear/me"), &HashMap::new());
        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "inbound Reply(Del) must not fire on_reply when the reply consumer is off"
        );

        // Err body still fires — variant-selective drop, live entry.
        reg.dispatch_response(&response_err(9, "clear/me", b"oops"), &HashMap::new());
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "inbound Reply(Err) still fires (Err arm is unconditional)"
        );
    }
}

/// R311y321 — the reply-plane twin of `pubsub.rs`'s
/// `metadata_decode_isolation_tests`. With `query-reply` ON but
/// `pubsub-timestamp` OFF, `dispatch_response`'s Put / Del arms must yield
/// `None` for the stamp EVEN THOUGH the wire body carries one: the codec
/// `MsgPut.timestamp` / `MsgDel.timestamp` fields are ungated (struct
/// stability), so a foreign peer — zenoh and pico both stamp a `History::All`
/// reply — can hand this build a stamp it never opted into. An un-gating
/// regression would leak the field into the `InboundReply`.
///
/// The emit-side `gated_reply_timestamp` guard cannot catch that: it only
/// proves what THIS build SENDS. Receive is the other half, and until y321 it
/// did not exist at all — the arm never read the field, so there was nothing to
/// gate and nothing to leak. Adding the receive leg is what makes this NEG
/// load-bearing.
///
/// LANE: the run-ci C1d `--features codec-response,query-reply` arm builds
/// exactly this profile (the reply plane with every metadata feature OFF) and
/// was added with this module. The pre-y321 C1d arms are pubsub-plane only
/// (`codec-push,pubsub-put` / `codec-push,pubsub-delete`), and NEITHER compiles
/// `codec-response`, so without the new arm these tests would never run —
/// a proof that never runs is not a proof.
#[cfg(test)]
#[cfg(all(
    feature = "storage-profile",
    feature = "codec-response",
    feature = "query-reply",
    not(feature = "pubsub-timestamp"),
))]
mod reply_timestamp_decode_isolation_tests {
    use super::*;
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    /// A fixture's borrowed bytes at the bounds of the field they fill.
    fn bytes<const MAX: usize, const MIN: usize>(
        value: &[u8],
    ) -> sce_forge_runtime::codec::Bytes<'_, MAX, MIN> {
        sce_forge_runtime::codec::Bytes::try_from(value).expect("a fixture is within its bound")
    }

    /// A wire `Response(Reply(Put))` carrying an inline timestamp (time +
    /// 4-byte zid), hand-built because `ResponseReplyBuilder::timestamp` routes
    /// through `gated_reply_timestamp` and would elide it in this profile. The
    /// codec field is ungated, so this is constructible with the feature off —
    /// which is precisely the foreign-peer shape being guarded.
    fn stamped_put_response(
        rid: crate::wire_id::RequestId,
        keyexpr: &str,
    ) -> crate::wire::ResponseOwned {
        let zid = [0x01u8, 0x02, 0x03, 0x04];
        let put = wz_codecs::lent::MsgPut {
            timestamp: Some(wz_codecs::lent::Timestamp {
                time: 0x0102_0304_0506_0708,
                zid_len: zid.len() as u64,
                zid: bytes(&zid[..]),
            })
            .into(),
            ..wz_codecs::lent::MsgPut::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        let mut resp = crate::response_build::ResponseReplyBuilder::new(
            rid,
            crate::wire_key::WireKey::literal(keyexpr).expect("a literal key"),
            b"v",
        )
        .build()
        .unwrap();
        if let wz_codecs::response::ResponseOwnedVariant::CodecZenohReply(reply) = &mut resp.body {
            reply.body = wz_codecs::reply::ReplyOwnedVariant::CodecZenohMsgPut(put);
        }
        resp
    }

    #[test]
    fn inbound_reply_timestamp_is_dropped_when_pubsub_timestamp_off() {
        let mut reg = ReplyRegistry::new();
        let seen: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = seen.clone();
        reg.register(
            7,
            1,
            None,
            crate::reply_acceptance::ReplyAcceptance::Any,
            move |reply| seen_cb.lock().unwrap().push(reply.timestamp.is_some()),
            |_| {},
        )
        .expect("no quota is stated on this table");

        reg.dispatch_response(&stamped_put_response(7, "home/temp"), &HashMap::new());

        let got = seen.lock().unwrap();
        assert_eq!(got.len(), 1, "the reply itself must still be delivered");
        assert!(
            !got[0],
            "pubsub-timestamp is OFF: the peer's stamp must not reach the InboundReply"
        );
    }
}

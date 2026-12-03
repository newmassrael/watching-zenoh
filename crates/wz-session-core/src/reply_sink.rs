// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Reply-delivery seam (`ReplyView` accessor contract + `ReplySink`
//! trait + the `alloc`-only `BoxedReplySink` closure adapter) for the
//! application-layer reply registry (the z_get requester side).
//!
//! Model B (statechart-event) callback architecture, the response-plane
//! sibling of the data-plane [`crate::sink`] seam: the reply registry
//! routes each inbound `Response(Reply|Err)` (and the terminal
//! `ResponseFinal`) for a pending z_get through a Dependency-Inversion
//! seam rather than a hard-coded `Box<dyn FnMut(&InboundReply)>` +
//! `Box<dyn FnMut(RequestId)>` pair, so one registry implementation backs both
//! profiles (ARCHITECTURE.md §2.4 static-first, dynamic-opt-in):
//!
//! - **AP / `alloc` on** — `BoxedReplySink` wraps the `on_reply` +
//!   `on_final` heap closures; the registry stores a homogeneous
//!   `BoxedReplySink` per pending, type-erasing arbitrary capturing
//!   closures via the heap (the dynamic-opt-in side).
//! - **MCU / `alloc` off** — the consumer (a hand-written app, or the
//!   SCE-Mesh / wz-standalone switchboard generator) supplies a closed
//!   `enum` whose variants route to codegen'd Worker producers /
//!   statechart ingress; each variant impls [`ReplySink`] with no heap.
//!   wz ships only the trait + the AP adapter; the no-heap sink is the
//!   consumer's (generated or hand-written) type.
//!
//! **Delivery currency = [`ReplyView`], an accessor *contract*, not a
//! data type** — the same shape as [`crate::sink::SampleView`]. The owned
//! `crate::reply::InboundReply` (AP retention form) `impl`s `ReplyView`,
//! so the registry trait depends on one read contract (DIP + ISP) rather
//! than re-projecting into a third reply struct. `on_reply` takes
//! `&dyn ReplyView` — a borrowed fat pointer, no heap and no copy — so
//! the dispatch site passes its native reply directly. The reply seam
//! carries no output contract (unlike the queryable [`crate::query_sink`]
//! seam's `ReplyOut`): `on_reply` only consumes, it emits nothing.
//!
//! `on_final` carries the bare `rid` (a `RequestId`, `Copy`) — a scalar tag, no
//! view needed; it fires once when the matching `ResponseFinal` arrives
//! and the registry auto-removes the pending entry.

#[cfg(feature = "alloc")]
use alloc::boxed::Box;

/// Put / Del / Err discriminant of an inbound reply body. The response-
/// plane analogue of [`crate::sample_kind::SampleKind`], extended with
/// the `Err` arm the `Response.Err` reply carries. `Copy`; the
/// payload-bearing owned form is `crate::reply::InboundReplyBody`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReplyKind {
    /// Successful data reply (`MsgPut` inner body) — payload bytes valid.
    #[default]
    Put,
    /// Delete-keyexpr reply (`MsgDel` inner body) — no payload bytes.
    Del,
    /// Error reply (`Response.Err` arm) — payload is the error blob, and
    /// [`ReplyView::err_encoding`] may carry the encoding hint.
    Err,
}

/// Read-only accessor contract for an inbound reply handed to a
/// [`ReplySink`] via [`ReplySink::on_reply`]. This is the delivery
/// currency (passed as `&dyn ReplyView`); a contract rather than a new
/// data representation (see the [module docs](self)), so the owned
/// `crate::reply::InboundReply` and the loose [`BorrowedReply`] each
/// `impl` it instead of being re-projected into a third struct. Object-
/// safe; the impls return borrows tied to the source, so delivery stays
/// heap-free and copy-free.
///
/// `rid` / `keyexpr` / `kind` / `payload` are unconditional plain types.
/// `payload` is empty for a [`ReplyKind::Del`]. `err_encoding` is
/// meaningful only for [`ReplyKind::Err`] (it mirrors the wire
/// `Encoding { packed_id, schema }` minus the redundant `schema_len`) and
/// returns `None` for Put / Del.
pub trait ReplyView {
    /// Echo of the inbound `Response.request_id` — the rid the z_get
    /// caller used when registering.
    fn rid(&self) -> crate::wire_id::RequestId;
    /// Resolved keyexpr literal the reply is bound to.
    fn keyexpr(&self) -> &str;
    /// The key of the session's key arena whose whole text [`Self::keyexpr`] is, when the view
    /// read it out of a row that keeps it there: as [`SampleView::keyexpr_held`]. Defaults to
    /// `None`.
    ///
    /// [`SampleView::keyexpr_held`]: crate::sink::SampleView::keyexpr_held
    fn keyexpr_held(&self) -> Option<&crate::key_arena::KeyRef> {
        None
    }
    /// Put / Del / Err discriminant.
    fn kind(&self) -> ReplyKind;
    /// Payload bytes. Empty for a Del reply; the error blob for an Err.
    fn payload(&self) -> &[u8];
    /// Encoding hint carried by an Err reply (`packed_id` + optional
    /// `schema`), or `None` for Put / Del.
    fn err_encoding(&self) -> Option<(u32, Option<&[u8]>)>;
    /// A8b — opaque attachment carried by a Put reply on its inner
    /// `MsgPut` body extension (push-body ext id 0x03 — the receive twin
    /// of the A8a emit seam), or `None` for Del / Err or a Put with no
    /// attachment. What a storage aligner reads its serialized
    /// `AlignmentReply` off an inbound reply. Default `None` so impls
    /// predating the attachment seam stay valid.
    fn attachment(&self) -> Option<&[u8]> {
        None
    }
    /// A8b — value encoding carried by a Put reply (`packed_id` + optional
    /// `schema`), or `None` for Del / Err or a Put with no encoding. The
    /// Put-arm twin of [`Self::err_encoding`]; what a querier reconstructs
    /// a stored value's encoding from (the aligner's
    /// `RetrievedValue.encoding`). Default `None`.
    fn put_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
        None
    }
    /// R311y78 — the source identity `(zid, eid, sn)` a Put reply carried on
    /// its inner-body source_info ext (id 0x01), or `None` for Del / Err or a
    /// Put with no source_info. The receive twin of the producer emit seam
    /// (R311y74-y76): what an `ext-pubsub-advanced-subscriber` re-keys /
    /// reorders a recovered (retransmitted) sample by — a recovery GET reply
    /// carries the original sample's identity so it lands in the right
    /// per-source stream. Default `None` so impls predating the seam stay
    /// valid. [`crate::sample::SourceInfo`] is a plain fixed-size record, so this is
    /// there with no allocator too, mirroring [`crate::query_sink::QueryView::source_info`].
    #[cfg(feature = "storage-profile")]
    fn source_info(&self) -> Option<&crate::sample::SourceInfo> {
        None
    }
    /// `Self::timestamp` as borrowed parts: the time and the identity bytes, read where
    /// the view holds them, so a sink with no allocator orders versions by the stamp too.
    /// Default `None`, as the owned form's.
    #[cfg(feature = "storage-profile")]
    fn timestamp_parts(&self) -> Option<crate::reply_stage::TimestampParts<'_>> {
        None
    }
    /// R311y321 — the inline body timestamp (`MsgPut` / `MsgDel` T-flag
    /// `_Z_FLAG_Z_*_T`) a Put or Del reply carried, or `None` for Err, for a
    /// reply that carried none, or when `pubsub-timestamp` is off (the decode
    /// is gated on both the wire and loopback legs).
    ///
    /// What a `Latest` / `Monotonic` consolidating querier orders versions by.
    /// Without it consolidation is not undefined but SILENTLY LOSSY: an absent
    /// stamp reads as 0 and pico's `0 <= 0` comparison drops the sample.
    ///
    /// Default `None` so impls predating the seam stay valid. `alloc`-gated —
    /// [`crate::sample::TimestampHint`] lives in the `alloc`-gated `sample`
    /// module — exactly like [`Self::source_info`].
    #[cfg(feature = "alloc")]
    fn timestamp(&self) -> Option<&crate::sample::TimestampHint> {
        None
    }
    /// The Put reply's payload as the shareable value the view holds it in, when
    /// it holds one: the view of a received reply answers with the range of the
    /// frame it arrived in, so a querier that keeps the reply
    /// ([`InboundReply::from_view`](crate::reply::InboundReply::from_view)) takes a
    /// second reference to that storage instead of copying the bytes out. The
    /// reply-plane twin of [`SampleView::payload_shared`](crate::sink::SampleView::payload_shared).
    /// Default `None`: a view over loose borrowed bytes has nothing to share.
    #[cfg(feature = "alloc")]
    fn payload_shared(&self) -> Option<&crate::link::RxBytes> {
        None
    }
    /// The reply's attachment as the shareable value the view holds it in, the
    /// twin of [`payload_shared`](Self::payload_shared) for the side-band: a
    /// received reply answers with the range of the frame the attachment arrived
    /// in. Default `None`, and a view that answers `None` here while
    /// [`attachment`](Self::attachment) answers `Some` is retained by copying.
    #[cfg(feature = "alloc")]
    fn attachment_shared(&self) -> Option<&crate::link::RxBytes> {
        None
    }
    /// The node and the entity that answered: the zid with its own length, and the entity id,
    /// as the Response's responder extension names them, or `None` for a Response that names
    /// none. What upstream hands an application as `Reply::replier_id`. Default `None`, so a
    /// view that predates the accessor stays valid.
    fn responder(&self) -> Option<(&[u8], u32)> {
        None
    }
    /// The quality of service the reply was sent at, or `None` for a Response that carries
    /// none, which upstream reads as the default one. What the sample of a reply has for its
    /// priority, congestion control and express. Default `None`.
    #[cfg(feature = "storage-profile")]
    fn qos(&self) -> Option<crate::sample::QosLevel> {
        None
    }
    /// The timestamp stack the Response carried (extension `0x7`), when it was instrumented: the
    /// stack of the query it answers and what the nodes it crossed recorded on it. Default
    /// `None`.
    #[cfg(feature = "pubsub-ts-stack")]
    fn ts_stack(&self) -> Option<&crate::ts_stack::TsStack> {
        None
    }
    /// Whether the Response came in over a link, and so was routed to this node, as against a
    /// reply of this session's own queryable. Default `false`.
    #[cfg(feature = "pubsub-ts-stack")]
    fn routed(&self) -> bool {
        false
    }
    /// The node at the far end of the link the Response came over, as the link's handshake
    /// named it, when the view carries it: none for a reply of this session's own queryable and
    /// one whose engine states no link. Not the node that answered ([`Self::responder`]): a
    /// routed reply's link peer is the node that forwarded it. Default `None`.
    #[cfg(feature = "link-peer")]
    fn link_peer(&self) -> Option<crate::session_zid::SessionZid> {
        None
    }
}

/// A [`ReplyView`] over loose borrowed fields — the canonical impl for a
/// reply not backed by an owned `crate::reply::InboundReply` (a local /
/// loopback synthesised reply, and the seam's own tests). One `ReplyView`
/// impl among several; not the delivery currency itself (that is
/// `&dyn ReplyView`).
pub struct BorrowedReply<'a> {
    /// Echo of the inbound request id.
    pub rid: crate::wire_id::RequestId,
    /// Resolved keyexpr literal.
    pub keyexpr: &'a str,
    /// Put / Del / Err discriminant.
    pub kind: ReplyKind,
    /// Payload bytes. Empty for a Del reply.
    pub payload: &'a [u8],
    /// Encoding hint for an Err reply, if any.
    pub err_encoding: Option<(u32, Option<&'a [u8]>)>,
    /// A8b — attachment carried by a Put reply (the inner-MsgPut push-body ext
    /// id 0x03), or `None`. Carried so `InboundReply::from_view` preserves the
    /// attachment for a `BorrowedReply` source too, not only for the wire
    /// `InboundReply` (the A8c session-review gap).
    ///
    /// R311y321 — SCOPE CORRECTION. This used to claim the attachment field made
    /// a synthesised `BorrowedReply` "a FULL `ReplyView`", i.e. `from_view`
    /// lossless. It never was: `BorrowedReply` has no `source_info` field
    /// either, so it rides `ReplyView`'s `None` default and `from_view` has
    /// silently dropped source_info from this source since R311y78. y321 widened
    /// the same hole with `timestamp`. The honest statement is per-field, and
    /// the two missing ones are named here rather than left for the next round
    /// to trip over: **`from_view` is lossless for `rid` / `keyexpr` / `kind` /
    /// `payload` / `err_encoding` / `attachment` / `put_encoding`, and LOSSY for
    /// `source_info` and `timestamp`.**
    ///
    /// Both absentees are `alloc`-gated types (`sample::SourceInfo`,
    /// `sample::TimestampHint`) while this struct is ungated, so adding them
    /// means `#[cfg]`-gated fields and a cfg at every construction site — which
    /// is why neither was added. Nothing consolidates a `BorrowedReply` today
    /// (its two production sites are `declare::liveliness_get`, which carries no
    /// side-bands and owns its own pending table, and the aligner's test
    /// module), so this is latent. It stops being latent the moment a
    /// `BorrowedReply` reaches a `ConsolidatingSink`: consolidation ORDERS BY
    /// timestamp, and every such reply would read as unstamped.
    pub attachment: Option<&'a [u8]>,
    /// A8b — value encoding carried by a Put reply (`packed_id` + schema), or
    /// `None`. The Put-arm twin of [`Self::err_encoding`].
    pub put_encoding: Option<(u32, Option<&'a [u8]>)>,
}

impl ReplyView for BorrowedReply<'_> {
    fn rid(&self) -> crate::wire_id::RequestId {
        self.rid
    }
    fn keyexpr(&self) -> &str {
        self.keyexpr
    }
    fn kind(&self) -> ReplyKind {
        self.kind
    }
    fn payload(&self) -> &[u8] {
        self.payload
    }
    fn err_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
        self.err_encoding
            .as_ref()
            .map(|(id, schema)| (*id, schema.as_deref()))
    }
    fn attachment(&self) -> Option<&[u8]> {
        self.attachment
    }
    fn put_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
        self.put_encoding
            .as_ref()
            .map(|(id, schema)| (*id, schema.as_deref()))
    }
}

/// What a node records on the timestamp stack of a reply as the reply ARRIVES: its routing, when
/// the reply came in over a link, and its receive. The host supplies it, for it owns the clock and
/// the user's timestamp callback, and a consolidating sink calls it on every reply that carries a
/// stack, before consolidation can hold the reply back.
///
/// It runs on the thread that dispatches the reply, under whatever lock the dispatcher holds, so
/// it must not re-enter the session.
#[cfg(feature = "pubsub-ts-stack")]
#[derive(Clone)]
pub struct ReplyArrival(alloc::sync::Arc<ArrivalRecorder>);

/// The function a [`ReplyArrival`] holds: the stack to complete, and whether the reply was routed.
#[cfg(feature = "pubsub-ts-stack")]
type ArrivalRecorder = dyn Fn(&mut crate::ts_stack::TsStack, bool) + Send + Sync;

#[cfg(feature = "pubsub-ts-stack")]
impl ReplyArrival {
    /// A hook that completes the stack it is given; the flag says whether the reply was routed to
    /// this node over a link.
    pub fn new(
        record: impl Fn(&mut crate::ts_stack::TsStack, bool) + Send + Sync + 'static,
    ) -> Self {
        Self(alloc::sync::Arc::new(record))
    }

    fn record(&self, stack: &mut crate::ts_stack::TsStack, routed: bool) {
        (self.0)(stack, routed);
    }

    /// Complete the stack of a `Response` that is being handed to the node's own session: the
    /// arrival of a reply is recorded as it is handed over, on the thread that hands it, and
    /// not when the session's thread gets to it. A response that carries no stack is left as it is.
    #[cfg(feature = "codec-response")]
    pub fn arrive_on_response(&self, response: &mut crate::wire::ResponseOwned, routed: bool) {
        let Some(mut stack) = crate::ts_stack::read_ts_stack(
            crate::held_list::HeldList::entries(&response.extensions)
                .unwrap_or(&[])
                .iter(),
        ) else {
            return;
        };
        self.record(&mut stack, routed);
        // The stack replaces the entry that held it, so the chain stays within its bound.
        let _ = crate::held_list::edit_chain(&mut response.extensions, |chain| {
            crate::ts_stack::set_ts_stack(chain, Some(&stack));
        });
    }

    /// Hand `deliver` the reply as it is once its arrival is recorded: a reply that carries a
    /// timestamp stack, with the stack completed, and any other as it is.
    pub fn arrive(&self, reply: &dyn ReplyView, deliver: &mut dyn FnMut(&dyn ReplyView)) {
        match reply.ts_stack() {
            Some(stack) => {
                let mut stack = stack.clone();
                self.record(&mut stack, reply.routed());
                deliver(&ArrivedReply {
                    inner: reply,
                    ts_stack: stack,
                });
            }
            None => deliver(reply),
        }
    }
}

#[cfg(feature = "pubsub-ts-stack")]
impl core::fmt::Debug for ReplyArrival {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ReplyArrival")
    }
}

/// A reply as it is once the node has recorded its arrival: the view it arrived as, with the
/// timestamp stack completed. Everything else is the view's own.
#[cfg(feature = "pubsub-ts-stack")]
struct ArrivedReply<'a> {
    inner: &'a dyn ReplyView,
    ts_stack: crate::ts_stack::TsStack,
}

#[cfg(feature = "pubsub-ts-stack")]
impl ReplyView for ArrivedReply<'_> {
    fn rid(&self) -> crate::wire_id::RequestId {
        self.inner.rid()
    }
    fn keyexpr(&self) -> &str {
        self.inner.keyexpr()
    }
    fn kind(&self) -> ReplyKind {
        self.inner.kind()
    }
    fn payload(&self) -> &[u8] {
        self.inner.payload()
    }
    fn err_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
        self.inner.err_encoding()
    }
    fn attachment(&self) -> Option<&[u8]> {
        self.inner.attachment()
    }
    fn put_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
        self.inner.put_encoding()
    }
    #[cfg(feature = "storage-profile")]
    fn source_info(&self) -> Option<&crate::sample::SourceInfo> {
        self.inner.source_info()
    }
    #[cfg(feature = "storage-profile")]
    fn timestamp_parts(&self) -> Option<crate::reply_stage::TimestampParts<'_>> {
        self.inner.timestamp_parts()
    }
    fn timestamp(&self) -> Option<&crate::sample::TimestampHint> {
        self.inner.timestamp()
    }
    fn payload_shared(&self) -> Option<&crate::link::RxBytes> {
        self.inner.payload_shared()
    }
    fn attachment_shared(&self) -> Option<&crate::link::RxBytes> {
        self.inner.attachment_shared()
    }
    fn responder(&self) -> Option<(&[u8], u32)> {
        self.inner.responder()
    }
    #[cfg(feature = "storage-profile")]
    fn qos(&self) -> Option<crate::sample::QosLevel> {
        self.inner.qos()
    }
    fn ts_stack(&self) -> Option<&crate::ts_stack::TsStack> {
        Some(&self.ts_stack)
    }
    fn routed(&self) -> bool {
        self.inner.routed()
    }
    #[cfg(feature = "link-peer")]
    fn link_peer(&self) -> Option<crate::session_zid::SessionZid> {
        self.inner.link_peer()
    }
}

/// Reply-delivery sink: the Dependency-Inversion seam a pending z_get
/// dispatches its inbound replies + terminal final through. See the
/// [module docs](self) for the AP (`BoxedReplySink`) vs MCU (consumer-
/// supplied closed `enum`) backing contract.
///
/// The two methods mirror the per-rid `(on_reply, on_final)` pairing the
/// registry stores: [`on_reply`](Self::on_reply) fires once per inbound
/// `Response(Reply|Err)` (many per pending, zenoh-pico "many Reply"
/// semantics); [`on_final`](Self::on_final) fires exactly once when the
/// matching `ResponseFinal` arrives, after which the registry auto-
/// removes the pending entry.
pub trait ReplySink {
    /// Deliver one inbound reply. The [`ReplyView`] is borrowed for the
    /// duration of the call only.
    fn on_reply(&mut self, reply: &dyn ReplyView);
    /// Signal the terminal `ResponseFinal` for `rid`. Fires once; the
    /// pending entry is removed by the registry afterwards.
    fn on_final(&mut self, rid: crate::wire_id::RequestId);
    /// R311y323 — the pending for `rid` EXPIRED: its deadline passed before a
    /// terminal `ResponseFinal` arrived. Fires instead of a bare
    /// [`on_final`](Self::on_final), exactly once, and the registry removes the
    /// entry afterwards.
    ///
    /// Why the seam needs a THIRD event rather than the sweep just calling
    /// `on_final`: zenoh does not close a timed-out query silently — it
    /// synthesizes an error reply so the caller can TELL a timeout from a peer's
    /// normal completion (`api/session.rs`, the z_get timeout task and its
    /// liveliness twin both call back `Err(ReplyError::new("Timeout",
    /// Encoding::ZENOH_STRING))`). Before y323 wz fired a bare `on_final` and a
    /// caller could not distinguish the two.
    ///
    /// The DEFAULT is the whole contract for a sink that holds no state:
    /// synthesize the error, then the final. It is correct as-written for every
    /// existing impl — the AP closure adapter, an MCU closed `enum`, the
    /// liveliness get registry's sinks — which is why this is a defaulted method
    /// and not a breaking addition.
    ///
    /// `ConsolidatingSink` overrides it because ORDER is observable: zenoh
    /// flushes a `Latest` cache BEFORE the timeout error (data first, then the
    /// reason the stream stopped). The default's `on_reply` -> `on_final`
    /// sequence would emit the error FIRST and the cached data after it, and a
    /// caller that treats an error as terminal would lose the data.
    fn on_timeout(&mut self, rid: crate::wire_id::RequestId) {
        self.on_reply(&timeout_reply(rid));
        self.on_final(rid);
    }

    /// [`Self::on_reply`] for a reply its caller owns and gives up: a sink that keeps a reply
    /// past the call takes this one whole instead of copying it. [`ConsolidatingSink`] hands its
    /// held replies so when it flushes them. The default lends it to [`Self::on_reply`].
    #[cfg(feature = "alloc")]
    fn on_reply_owned(&mut self, reply: crate::reply::InboundReply) {
        self.on_reply(&reply);
    }
}

/// R311y323 — the synthetic `Err("Timeout")` reply a sweep delivers for an
/// expired pending. The wz form of zenoh's `Reply { result:
/// Err(ReplyError::new("Timeout", Encoding::ZENOH_STRING)) }`.
///
/// - `payload` = `Timeout`, the same ASCII bytes zenoh passes as the
///   `ReplyError` payload.
/// - `err_encoding` = `Some((2, None))`. zenoh's `Encoding::ZENOH_STRING` is
///   `{ id: 1, schema: None }` (api/encoding.rs) and pico agrees (`id 1`); wz's
///   wire form packs that as `id << 1 | schema_bit`, so no-schema `zenoh/string`
///   is `packed_id == 2`. The low bit is the schema flag per
///   `crate::sample::EncodingHint::packed_id`.
/// - `keyexpr` = `""`. There is no key: zenoh's `ReplyError` carries NO keyexpr
///   field at all, and the registry could not supply one anyway — a `Pending`
///   holds `rid` / `remaining_finals` / `deadline_ms` / `sink` and never saw the
///   query's keyexpr. The empty literal is the honest encoding of "absent", not
///   a placeholder to be filled in later.
///
/// Ungated and no-alloc-safe (a `BorrowedReply` over `'static` literals), so the
/// MCU profile gets the same timeout signal as AP.
pub fn timeout_reply(rid: crate::wire_id::RequestId) -> BorrowedReply<'static> {
    BorrowedReply {
        rid,
        keyexpr: "",
        kind: ReplyKind::Err,
        payload: b"Timeout",
        err_encoding: Some((2, None)),
        attachment: None,
        put_encoding: None,
    }
}

/// How a get tells its caller that its deadline passed before its answer did: a property of the
/// get, chosen by the door that asks it and kept with the get until its end. Read where the
/// deadline ends the get, in place of handing [`timeout_reply`] unconditionally.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeadlineTold {
    /// [`timeout_reply`], then the end, as zenoh and zenoh-c tell it: the get's timeout task
    /// calls back an error reply (`zenoh/src/api/session.rs` @
    /// `Err(ReplyError::new("Timeout", Encoding::ZENOH_STRING))`).
    #[default]
    Reply,
    /// The end alone, with no reply, as zenoh-pico ends a get at its deadline: the pending query
    /// is dropped and its dropper is the one call (`vendor/zenoh-pico/src/session/query.c` @
    /// `_Z_INFO("Dropping query because of timeout");`).
    Silent,
}

impl DeadlineTold {
    /// The reply a get told this way is handed for the deadline of its request `rid`, before its
    /// end: [`timeout_reply`], or none for a get that ends silently.
    pub fn reply(self, rid: crate::wire_id::RequestId) -> Option<BorrowedReply<'static>> {
        match self {
            Self::Reply => Some(timeout_reply(rid)),
            Self::Silent => None,
        }
    }
}

/// Heap reply-closure type backing [`BoxedReplySink`]. Factored to a
/// `type` per `clippy::type_complexity` — the nested `&dyn ReplyView`
/// trait object pushes the inline `Box<dyn FnMut(...)>` over the
/// complexity threshold.
#[cfg(feature = "alloc")]
type BoxedReplyFn = Box<dyn FnMut(&dyn ReplyView) + Send + 'static>;

/// Heap final-closure type backing [`BoxedReplySink`].
#[cfg(feature = "alloc")]
type BoxedFinalFn = Box<dyn FnMut(crate::wire_id::RequestId) + Send + 'static>;

/// AP / `alloc`-profile adapter: wraps the `on_reply` + `on_final`
/// capturing closures in heap `Box`es, type-erasing them so a registry
/// stores a homogeneous `BoxedReplySink` per pending (the dynamic-opt-in
/// side, ARCHITECTURE.md §2.4). No MCU counterpart — the no-heap profile
/// uses a consumer-supplied closed `enum` instead.
#[cfg(feature = "alloc")]
pub struct BoxedReplySink {
    reply_fn: BoxedReplyFn,
    final_fn: BoxedFinalFn,
    /// How the get these closures are the caller's of is told that its deadline ended it.
    told: DeadlineTold,
}

#[cfg(feature = "alloc")]
impl BoxedReplySink {
    /// Wrap the `on_reply` + `on_final` capturing closures as a heap-
    /// stored sink. Mirrors the registry's `register(rid, on_reply,
    /// on_final)` pairing. Its get's deadline is told by reply, as upstream zenoh tells it.
    pub fn new(
        on_reply: impl FnMut(&dyn ReplyView) + Send + 'static,
        on_final: impl FnMut(crate::wire_id::RequestId) + Send + 'static,
    ) -> Self {
        Self {
            reply_fn: Box::new(on_reply),
            final_fn: Box::new(on_final),
            told: DeadlineTold::Reply,
        }
    }

    /// This sink, its get's deadline told as `told` says: the get's caller chose it, and the sink
    /// is what the registry keeps of the get past the call.
    pub fn with_deadline_told(mut self, told: DeadlineTold) -> Self {
        self.told = told;
        self
    }
}

#[cfg(feature = "alloc")]
impl ReplySink for BoxedReplySink {
    fn on_reply(&mut self, reply: &dyn ReplyView) {
        (self.reply_fn)(reply)
    }
    fn on_final(&mut self, rid: crate::wire_id::RequestId) {
        (self.final_fn)(rid)
    }
    // The trait's default tells every deadline by reply; this sink tells it as its get said.
    fn on_timeout(&mut self, rid: crate::wire_id::RequestId) {
        if let Some(reply) = self.told.reply(rid) {
            self.on_reply(&reply);
        }
        self.on_final(rid);
    }
}

/// The sink of a build that asks no query: no value of it exists, so a table of pending gets
/// over it holds no row the build can make, and what would deliver to, drop or sweep such a row
/// is code the compiler knows is never reached. A build that asks chooses a sink that can be made
/// (`BoxedReplySink`, or an MCU's own `enum`) in its place.
pub enum NoReplies {}

impl ReplySink for NoReplies {
    fn on_reply(&mut self, _reply: &dyn ReplyView) {
        match *self {}
    }
    fn on_final(&mut self, _rid: crate::wire_id::RequestId) {
        match *self {}
    }
    fn on_timeout(&mut self, _rid: crate::wire_id::RequestId) {
        match *self {}
    }
    #[cfg(feature = "alloc")]
    fn on_reply_owned(&mut self, _reply: crate::reply::InboundReply) {
        match *self {}
    }
}

/// R311y321 — reception-side reply consolidation as a DECORATOR over any
/// [`ReplySink`], the apply-half of the `query-consolidation` atom.
///
/// Before y321 wz emitted the `Q_C` wire ext and applied NOTHING on receive, so
/// `with_consolidation(Latest)` was a no-op. That was a live break on the
/// zenoh-pico C API's DEFAULT path, not a corner case: `z_get_options_default`
/// sets `Z_CONSOLIDATION_MODE_AUTO` (`vendor/zenoh-pico/src/api/api.c:1725` ->
/// `:462` -> `:446`), and `wz-capi-pico`'s `get_options` resolves AUTO to LATEST
/// exactly as pico does and calls `with_consolidation(Latest)`. Every default
/// `z_get()` through wz therefore delivered every reply where pico delivers one
/// per keyexpr.
///
/// A DECORATOR rather than a `Pending` cache field: the registry's pending entry
/// stays byte-identical, so the no-alloc profile pays zero for a feature it
/// cannot compose (`ConsolidatingSink` is `alloc`-gated; an MCU build supplies
/// its own closed-`enum` sink and never sees this type). It rides the existing
/// DIP seam — the registry is generic over `C: ReplySink`, so wrapping is a type
/// substitution, not a new code path in the registry.
///
/// Mode semantics, each anchored by direct read of BOTH upstreams:
///
/// - **None** — forward every reply immediately; no cache. zenoh and pico agree
///   (`api/session.rs` `ConsolidationMode::None`; `query.c:179` fires whenever
///   the mode is not LATEST).
/// - **Monotonic** — forward a reply only when it is at least as recent as the
///   last one forwarded for its keyexpr; drop stale/out-of-order arrivals.
///   **This is zenoh's semantic and it DIVERGES from pico**, which computes the
///   same staleness check but then fires the callback regardless (`query.c:179`
///   gates on `!= LATEST`, so `drop` suppresses only pico's cache, never its
///   callback — pico's Monotonic is observably identical to None). wz honours
///   the mode: a Monotonic that cannot suppress anything is a mode in name only.
///   `wz-capi-pico` keeps the pico-faithful behaviour on the C ABI so a relinked
///   pico app does not change behaviour; that mapping names the gap at its own
///   seam.
/// - **Latest** — forward NOTHING during the query; keep the most recent reply
///   per keyexpr and flush the whole cache on the terminal final. zenoh and pico
///   agree on the shape (`api/session.rs:3025-3029` flushes at `nb_final == 0`;
///   `query.c:239-246` flushes at finalize); they differ only in the tie-break,
///   see `reply_hold::stamp_at_least`.
///
/// The cache holds owned [`crate::reply::InboundReply`] values for BOTH caching
/// modes, matching zenoh (`query.replies` is allocated for every mode but None,
/// `api/session.rs:2295`, and its Monotonic arm inserts the full reply). pico
/// stores only the keyexpr + stamp under Monotonic — an MCU memory economy, not
/// a semantic difference, and moot here because this type is AP-only.
#[cfg(feature = "alloc")]
use crate::reply_hold::ReplyHold;

#[cfg(feature = "alloc")]
pub struct ConsolidatingSink<S: ReplySink, H: ReplyHold = HeapHold> {
    inner: S,
    mode: crate::query_mode::ConsolidationMode,
    /// What the mode keeps of each key ([`crate::reply_hold`]). Empty for `None`, which holds
    /// nothing.
    cache: H,
    /// What the node records on the timestamp stack of a reply as it arrives, for a query that is
    /// instrumented: see [`Self::with_arrival`].
    #[cfg(feature = "pubsub-ts-stack")]
    arrival: Option<ReplyArrival>,
}

#[cfg(feature = "alloc")]
impl<S: ReplySink> ConsolidatingSink<S> {
    /// Wrap `inner` with `mode`, holding on the heap. `ConsolidationMode::None` is a pure
    /// passthrough — the wrapper is installed on EVERY pending so the registry's
    /// `C` stays one type, and a non-consolidating z_get must therefore behave
    /// exactly as it did before this type existed.
    pub fn new(mode: crate::query_mode::ConsolidationMode, inner: S) -> Self {
        Self::with_hold(mode, inner, HeapHold::default())
    }

    /// Wrap `inner` in passthrough mode — the constructor every non-z_get
    /// registration path uses (liveliness, the aligner's own plumbing), so their
    /// call sites keep their signatures and their behaviour.
    pub fn passthrough(inner: S) -> Self {
        Self::new(crate::query_mode::ConsolidationMode::None, inner)
    }
}

#[cfg(feature = "alloc")]
impl<S: ReplySink, H: ReplyHold> ConsolidatingSink<S, H> {
    /// Wrap `inner` with `mode`, holding in `hold`.
    pub fn with_hold(mode: crate::query_mode::ConsolidationMode, inner: S, hold: H) -> Self {
        Self {
            inner,
            mode,
            cache: hold,
            #[cfg(feature = "pubsub-ts-stack")]
            arrival: None,
        }
    }

    /// The sink it hands what it lets through to: what a caller that finds a pending entry by its
    /// sink reads.
    pub fn inner(&self) -> &S {
        &self.inner
    }

    /// Have the node complete the timestamp stack of each reply that carries one as the reply
    /// ARRIVES, before the mode of the sink holds it back, with `arrival` when there is one.
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn with_arrival(mut self, arrival: Option<ReplyArrival>) -> Self {
        self.arrival = arrival;
        self
    }

    /// R311y323 — deliver and clear the `Latest` cache. The ONE place that
    /// decides a flush is due, shared by the normal-final path
    /// ([`ReplySink::on_final`]) and the timeout path
    /// ([`ReplySink::on_timeout`]) so they cannot drift apart on the `Latest`
    /// condition. A no-op in every other mode — `Monotonic` and `None` forward
    /// as they arrive and the cache (if any) is only a staleness record, never a
    /// delivery backlog.
    fn flush_latest(&mut self) {
        let inner = &mut self.inner;
        crate::reply_hold::flush_latest(self.mode, &mut self.cache, &mut |reply| {
            inner.on_reply(reply)
        });
    }
}

#[cfg(feature = "alloc")]
impl<S: ReplySink, H: ReplyHold> ReplySink for ConsolidatingSink<S, H> {
    fn on_reply(&mut self, reply: &dyn ReplyView) {
        // A reply that carries a timestamp stack is completed as it ARRIVES, before consolidation
        // can hold it back: the node that receives a reply records its routing and its receive at
        // that moment (upstream's `send_response` does), and not at the call of the callback that
        // a `Latest` cache defers to the final.
        #[cfg(feature = "pubsub-ts-stack")]
        if let Some(arrival) = self.arrival.clone() {
            arrival.arrive(reply, &mut |arrived| self.consolidate(arrived));
            return;
        }
        self.consolidate(reply);
    }

    /// R311y323 — zenoh's timeout ORDER, which the default `on_timeout` cannot
    /// produce: flush the `Latest` cache FIRST, then the synthetic
    /// `Err("Timeout")`, then the final.
    ///
    /// zenoh's timeout task does exactly this — remove the query, `if
    /// reception_mode == Latest` replay the cached replies, then call back the
    /// error (`api/session.rs`). Reaching it through the default would invert
    /// the first two: `on_reply(err)` forwards immediately (the Err guard), and
    /// only the following `on_final` drains — so the caller would see the
    /// timeout error and THEN the data it had already earned.
    ///
    /// The `Latest` check is not duplicated here; `flush_latest` owns it, so the
    /// normal-final path and this one cannot disagree about when a flush is due. The error and
    /// the final are the inner sink's own timeout: its default is that pair, and a sink that
    /// delivers after its caller lets go of the session knows the leg timed out.
    fn on_timeout(&mut self, rid: crate::wire_id::RequestId) {
        self.flush_latest();
        self.inner.on_timeout(rid);
    }

    fn on_final(&mut self, rid: crate::wire_id::RequestId) {
        // Drain BEFORE the inner final so the consumer sees every reply ahead of
        // the terminal signal — the ordering zenoh produces (it flushes, then
        // closes the query) and the one the Reply-before-Final contract already
        // requires everywhere else in this crate.
        self.flush_latest();
        self.inner.on_final(rid);
    }
}

#[cfg(feature = "alloc")]
impl<S: ReplySink, H: ReplyHold> ConsolidatingSink<S, H> {
    /// What the sink does with a reply, by the mode it was made with: forwards it, holds it, or
    /// drops it as stale, by the one rule every consolidating get applies
    /// ([`crate::reply_hold::consolidate`]; [`ReplySink::on_reply`] hands it here, completed on
    /// arrival if it carries a timestamp stack).
    fn consolidate(&mut self, reply: &dyn ReplyView) {
        let inner = &mut self.inner;
        let _ = crate::reply_hold::consolidate(self.mode, &mut self.cache, reply, &mut |reply| {
            inner.on_reply(reply)
        });
    }
}

/// The replies one get holds on the heap: its owned replies, one per key. Under `Monotonic` the
/// whole reply is kept too, as zenoh keeps it (`query.replies`), though only its stamp is read.
#[cfg(feature = "alloc")]
#[derive(Default)]
pub struct HeapHold(hashbrown::HashMap<alloc::string::String, crate::reply::InboundReply>);

#[cfg(feature = "alloc")]
impl ReplyHold for HeapHold {
    fn displaces(&self, reply: &dyn ReplyView) -> bool {
        match self.0.get(reply.keyexpr()) {
            None => true,
            Some(held) => {
                crate::reply_hold::stamp_at_least(reply.timestamp_parts(), held.timestamp_parts())
            }
        }
    }

    fn hold(
        &mut self,
        reply: &dyn ReplyView,
        _whole: bool,
    ) -> Result<(), crate::reply_hold::HoldRefused> {
        self.0.insert(
            alloc::string::String::from(reply.keyexpr()),
            crate::reply::InboundReply::from_view(reply),
        );
        Ok(())
    }

    fn drain(&mut self, each: &mut dyn FnMut(&dyn ReplyView)) {
        for (_, reply) in self.0.drain() {
            each(&reply);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A get told by reply is handed zenoh's timeout reply for its request, one told silently is
    /// handed none, and a get that says nothing is told by reply. Turned red by
    /// `DeadlineTold::reply` answering the same for both, or by the default turning silent.
    #[test]
    fn a_deadline_is_told_by_the_timeout_reply_or_by_nothing() {
        let told = DeadlineTold::Reply.reply(5).expect("a get told by reply");
        assert_eq!(told.rid(), 5);
        assert_eq!(told.kind(), ReplyKind::Err);
        assert_eq!(told.payload(), b"Timeout");
        assert_eq!(told.err_encoding(), timeout_reply(5).err_encoding());
        assert!(DeadlineTold::Silent.reply(5).is_none());
        assert_eq!(DeadlineTold::default(), DeadlineTold::Reply);
    }

    /// The sink of a build that asks no query takes no byte, and neither does a value that might
    /// hold one: `None` is the only value `Option<NoReplies>` has. The CONTROL is a sink that can
    /// be made, whose `Option` holds a value as well as `None`.
    #[test]
    fn the_sink_of_a_build_that_asks_nothing_has_no_value() {
        assert_eq!(core::mem::size_of::<NoReplies>(), 0);
        assert_eq!(core::mem::size_of::<Option<NoReplies>>(), 0);
        assert!(core::mem::size_of::<Option<CountingReplySink>>() > 0);
    }

    // A no-heap concrete reply sink: the shape an MCU consumer `enum`
    // variant takes. Reads the inbound reply through `ReplyView` and
    // counts terminal finals with no `Box`, so it compiles + runs on
    // both the `alloc` and no-`alloc` profiles.
    #[derive(Default)]
    struct CountingReplySink {
        replies: u32,
        finals: u32,
        last_rid: crate::wire_id::RequestId,
        last_kind: ReplyKind,
        last_len: usize,
        last_final_rid: crate::wire_id::RequestId,
    }

    impl ReplySink for CountingReplySink {
        fn on_reply(&mut self, reply: &dyn ReplyView) {
            self.replies += 1;
            self.last_rid = reply.rid();
            self.last_kind = reply.kind();
            self.last_len = reply.payload().len();
        }
        fn on_final(&mut self, rid: crate::wire_id::RequestId) {
            self.finals += 1;
            self.last_final_rid = rid;
        }
    }

    /// R311y323 review — the DEFAULT `on_timeout` on the NO-ALLOC profile.
    ///
    /// `timeout_reply`'s doc justifies its design as "ungated and no-alloc-safe
    /// ... so the MCU profile gets the same timeout signal as AP", but y323's
    /// only default-`on_timeout` test lived in `consolidating_sink_tests`, which
    /// is `#[cfg(feature = "alloc")]` — so the profile the design claim is ABOUT
    /// had zero coverage of it. This module is the ungated one (its
    /// `CountingReplySink` exists precisely to run on both profiles), so the
    /// claim is tested where it is made.
    #[test]
    fn default_on_timeout_synthesizes_the_error_on_the_no_alloc_profile() {
        let mut sink = CountingReplySink::default();
        sink.on_timeout(11);
        assert_eq!(sink.replies, 1, "the default must synthesize one reply");
        assert_eq!(sink.last_kind, ReplyKind::Err);
        assert_eq!(sink.last_len, b"Timeout".len());
        assert_eq!(sink.last_rid, 11);
        assert_eq!(sink.finals, 1, "and then the final");
        assert_eq!(sink.last_final_rid, 11);
    }

    #[test]
    fn concrete_reply_sink_reads_through_view_and_counts_final() {
        let mut sink = CountingReplySink::default();
        sink.on_reply(&BorrowedReply {
            rid: 7,
            keyexpr: "robot/state",
            kind: ReplyKind::Put,
            payload: b"21.5",
            err_encoding: None,
            attachment: None,
            put_encoding: None,
        });
        sink.on_reply(&BorrowedReply {
            rid: 7,
            keyexpr: "robot/state",
            kind: ReplyKind::Del,
            payload: b"",
            err_encoding: None,
            attachment: None,
            put_encoding: None,
        });
        sink.on_final(7);

        assert_eq!(sink.replies, 2);
        assert_eq!(sink.finals, 1);
        assert_eq!(sink.last_rid, 7);
        assert_eq!(sink.last_kind, ReplyKind::Del);
        assert_eq!(sink.last_len, 0);
        assert_eq!(sink.last_final_rid, 7);
    }

    #[test]
    fn err_reply_view_surfaces_encoding_through_contract() {
        let view = BorrowedReply {
            rid: 3,
            keyexpr: "svc/q",
            kind: ReplyKind::Err,
            payload: b"boom",
            err_encoding: Some((4, Some(&b"text/plain"[..]))),
            attachment: None,
            put_encoding: None,
        };
        assert_eq!(view.kind(), ReplyKind::Err);
        assert_eq!(view.payload(), b"boom");
        assert_eq!(view.err_encoding(), Some((4, Some(&b"text/plain"[..]))));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn boxed_reply_sink_dispatches_to_captured_closures() {
        use std::string::{String, ToString};
        use std::sync::{Arc, Mutex};
        use std::vec::Vec;

        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let finals: Arc<Mutex<Vec<crate::wire_id::RequestId>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = Arc::clone(&seen);
        let finals_cb = Arc::clone(&finals);

        let mut sink = BoxedReplySink::new(
            move |reply: &dyn ReplyView| {
                seen_cb.lock().unwrap().push(reply.keyexpr().to_string());
            },
            move |rid: crate::wire_id::RequestId| {
                finals_cb.lock().unwrap().push(rid);
            },
        );

        sink.on_reply(&BorrowedReply {
            rid: 1,
            keyexpr: "a/b",
            kind: ReplyKind::Put,
            payload: b"x",
            err_encoding: None,
            attachment: None,
            put_encoding: None,
        });
        sink.on_reply(&BorrowedReply {
            rid: 1,
            keyexpr: "c/d",
            kind: ReplyKind::Put,
            payload: b"y",
            err_encoding: None,
            attachment: None,
            put_encoding: None,
        });
        sink.on_final(1);

        let got = seen.lock().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], "a/b");
        assert_eq!(got[1], "c/d");
        assert_eq!(*finals.lock().unwrap(), std::vec![1]);
    }

    /// A boxed sink tells its get's deadline as the get said: zenoh's timeout reply and then the
    /// end, or the end alone; a sink made with nothing said tells it by reply. Behind a `Latest`
    /// consolidation, what a silent get held is still handed before its end. Turned red by
    /// `BoxedReplySink::on_timeout` not reading how it is told, or by `with_deadline_told` not
    /// writing it.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_boxed_sink_tells_its_deadline_as_its_get_said() {
        use std::string::String;
        use std::sync::{Arc, Mutex};
        use std::vec::Vec;

        type Seen = Arc<Mutex<Vec<String>>>;
        fn recording(seen: &Seen) -> BoxedReplySink {
            let replies = Arc::clone(seen);
            let ended = Arc::clone(seen);
            BoxedReplySink::new(
                move |reply: &dyn ReplyView| {
                    let payload = String::from_utf8_lossy(reply.payload()).into_owned();
                    replies.lock().unwrap().push(payload);
                },
                move |_rid: crate::wire_id::RequestId| {
                    ended.lock().unwrap().push(String::from("end"));
                },
            )
        }

        let replied: Seen = Arc::default();
        recording(&replied).on_timeout(3);
        assert_eq!(*replied.lock().unwrap(), ["Timeout", "end"]);

        let silent: Seen = Arc::default();
        recording(&silent)
            .with_deadline_told(DeadlineTold::Silent)
            .on_timeout(3);
        assert_eq!(*silent.lock().unwrap(), ["end"]);

        let held: Seen = Arc::default();
        {
            let mut sink = ConsolidatingSink::new(
                crate::query_mode::ConsolidationMode::Latest,
                recording(&held).with_deadline_told(DeadlineTold::Silent),
            );
            sink.on_reply(&BorrowedReply {
                rid: 3,
                keyexpr: "a/b",
                kind: ReplyKind::Put,
                payload: b"held",
                err_encoding: None,
                attachment: None,
                put_encoding: None,
            });
            sink.on_timeout(3);
        }
        assert_eq!(*held.lock().unwrap(), ["held", "end"]);
    }
}

/// R311y321 — the `ConsolidatingSink` contract, mode by mode.
///
/// These build `InboundReply` values rather than `BorrowedReply` ones because
/// consolidation orders by TIMESTAMP and `BorrowedReply` has no timestamp field
/// (it rides the trait default `None`, as it already does for `source_info`), so
/// it cannot express the input this seam keys on. `InboundReply` is the owned
/// retention form the wire path produces, which is what a real pending sees.
#[cfg(test)]
#[cfg(feature = "alloc")]
mod consolidating_sink_tests {
    use super::*;
    use crate::query_mode::ConsolidationMode;
    use crate::reply::{InboundReply, InboundReplyBody};
    use crate::sample::TimestampHint;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;

    /// Records what actually reached the consumer, in order.
    #[derive(Default)]
    struct Recorder {
        delivered: Vec<(String, Vec<u8>)>,
        finals: Vec<crate::wire_id::RequestId>,
    }

    impl ReplySink for &mut Recorder {
        fn on_reply(&mut self, reply: &dyn ReplyView) {
            self.delivered
                .push((reply.keyexpr().to_string(), reply.payload().to_vec()));
        }
        fn on_final(&mut self, rid: crate::wire_id::RequestId) {
            self.finals.push(rid);
        }
    }

    fn err(keyexpr: &str, payload: &[u8]) -> InboundReply {
        InboundReply {
            rid: 1,
            keyexpr_literal: keyexpr.to_string(),
            body: InboundReplyBody::Err {
                encoding: None,
                payload: payload.to_vec(),
            },
            responder: None,
            qos: None,
            stamp: Default::default(),
        }
    }

    /// R311y321 review — an Err reply must NEVER be consolidated. zenoh handles
    /// Err in a DISJOINT arm of `send_response` that calls the callback directly;
    /// its consolidation match is unreachable for an Err by construction (an
    /// `Err` result has no keyexpr to key the cache on). wz gives every arm a
    /// keyexpr, so nothing stops an Err from entering the cache but an explicit
    /// guard.
    ///
    /// Without the guard this loses data in BOTH directions, on the DEFAULT pico
    /// path (AUTO -> LATEST): against a stamped Put the Err fails
    /// `displaces_cached` and vanishes; against an unstamped Put it wins the tie
    /// and evicts the good reply. The first cut of `on_reply` had no guard and no
    /// Err test — the absent test is why it shipped.
    #[test]
    fn err_is_never_consolidated_in_any_mode() {
        for mode in [
            ConsolidationMode::None,
            ConsolidationMode::Monotonic,
            ConsolidationMode::Latest,
        ] {
            // (a) a STAMPED Put already cached must not swallow the Err.
            let mut rec = Recorder::default();
            {
                let mut sink = ConsolidatingSink::new(mode, &mut rec);
                sink.on_reply(&put("a/b", b"data", Some(ts(10))));
                sink.on_reply(&err("a/b", b"boom"));
                sink.on_final(1);
            }
            let payloads: Vec<Vec<u8>> = rec.delivered.iter().map(|(_, p)| p.clone()).collect();
            assert!(
                payloads.contains(&b"boom".to_vec()),
                "{mode:?}: the Err was swallowed by a stamped cached Put"
            );
            assert!(
                payloads.contains(&b"data".to_vec()),
                "{mode:?}: the Put was lost"
            );

            // (b) an UNSTAMPED Put must not be evicted by the Err's tie.
            let mut rec = Recorder::default();
            {
                let mut sink = ConsolidatingSink::new(mode, &mut rec);
                sink.on_reply(&put("a/b", b"data", None));
                sink.on_reply(&err("a/b", b"boom"));
                sink.on_final(1);
            }
            let payloads: Vec<Vec<u8>> = rec.delivered.iter().map(|(_, p)| p.clone()).collect();
            assert!(
                payloads.contains(&b"boom".to_vec()),
                "{mode:?}: the Err was lost"
            );
            assert!(
                payloads.contains(&b"data".to_vec()),
                "{mode:?}: the Err EVICTED an unstamped Put"
            );
        }
    }

    /// The Err guard must not become a consolidation bypass for its keyexpr: two
    /// Errs on one key are BOTH forwarded (zenoh forwards each as it lands), and
    /// an Err must not poison the cache slot a later Put needs.
    #[test]
    fn err_neither_caches_nor_blocks_a_later_put() {
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::Latest, &mut rec);
            sink.on_reply(&err("a/b", b"e1"));
            sink.on_reply(&err("a/b", b"e2"));
            sink.on_reply(&put("a/b", b"data", Some(ts(10))));
            sink.on_final(1);
        }
        let payloads: Vec<Vec<u8>> = rec.delivered.iter().map(|(_, p)| p.clone()).collect();
        assert_eq!(
            payloads,
            alloc::vec![b"e1".to_vec(), b"e2".to_vec(), b"data".to_vec()],
            "both Errs forward immediately; the Put still consolidates and flushes"
        );
    }

    fn ts(time: u64) -> TimestampHint {
        TimestampHint::new(time, &[0x01]).unwrap()
    }

    fn put(keyexpr: &str, payload: &[u8], timestamp: Option<TimestampHint>) -> InboundReply {
        InboundReply {
            rid: 1,
            keyexpr_literal: keyexpr.to_string(),
            body: InboundReplyBody::Put {
                payload: payload.to_vec().into(),
                attachment: None,
                encoding: None,
                source_info: None,
                timestamp,
            },
            responder: None,
            qos: None,
            stamp: Default::default(),
        }
    }

    /// `None` is the pre-y321 behaviour and the wrapper is installed on EVERY
    /// pending, so this is the regression guard for every non-consolidating
    /// z_get in the tree: forward each reply immediately, in arrival order.
    #[test]
    fn none_forwards_every_reply_immediately() {
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::None, &mut rec);
            sink.on_reply(&put("a/b", b"v1", Some(ts(10))));
            sink.on_reply(&put("a/b", b"v2", Some(ts(20))));
            sink.on_final(1);
        }
        assert_eq!(
            rec.delivered,
            alloc::vec![
                ("a/b".to_string(), b"v1".to_vec()),
                ("a/b".to_string(), b"v2".to_vec())
            ],
            "None must not consolidate: both replies, in arrival order"
        );
        assert_eq!(rec.finals, alloc::vec![1]);
    }

    /// THE pico-AP break this whole increment exists to close. pico's
    /// `z_get_options_default` is AUTO, `wz-capi-pico` resolves that to LATEST,
    /// and before y321 wz delivered BOTH replies where pico delivers one.
    #[test]
    fn latest_delivers_one_per_keyexpr_and_only_at_final() {
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::Latest, &mut rec);
            sink.on_reply(&put("a/b", b"old", Some(ts(10))));
            sink.on_reply(&put("a/b", b"new", Some(ts(20))));
            assert!(
                sink.inner.delivered.is_empty(),
                "Latest delivers NOTHING before the final — it cannot know which is last"
            );
            sink.on_final(1);
        }
        assert_eq!(
            rec.delivered,
            alloc::vec![("a/b".to_string(), b"new".to_vec())],
            "one reply per keyexpr, the newest by timestamp"
        );
        assert_eq!(rec.finals, alloc::vec![1], "the final still fires, after");
    }

    /// Distinct keyexprs are distinct versions — consolidation is per-keyexpr,
    /// not per-query. A wildcard GET over N keys must still see N replies.
    #[test]
    fn latest_keeps_one_per_distinct_keyexpr() {
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::Latest, &mut rec);
            sink.on_reply(&put("a/1", b"x", Some(ts(10))));
            sink.on_reply(&put("a/2", b"y", Some(ts(10))));
            sink.on_final(1);
        }
        let mut got: Vec<String> = rec.delivered.iter().map(|(k, _)| k.clone()).collect();
        got.sort();
        assert_eq!(got, alloc::vec!["a/1".to_string(), "a/2".to_string()]);
    }

    /// An out-of-order arrival must not displace a newer cached version.
    #[test]
    fn latest_ignores_a_stale_out_of_order_arrival() {
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::Latest, &mut rec);
            sink.on_reply(&put("a/b", b"new", Some(ts(20))));
            sink.on_reply(&put("a/b", b"old", Some(ts(10))));
            sink.on_final(1);
        }
        assert_eq!(
            rec.delivered,
            alloc::vec![("a/b".to_string(), b"new".to_vec())],
            "the ts=10 arrival is stale and must not overwrite ts=20"
        );
    }

    /// Monotonic = zenoh's semantic (R311y321 owner decision): forward as they
    /// arrive, but SUPPRESS a stale one. NAMED DIVERGENCE from pico, whose
    /// Monotonic fires every reply (`query.c:179`) and is thus identical to
    /// None; `wz-capi-pico` keeps pico's behaviour on the C ABI.
    #[test]
    fn monotonic_forwards_immediately_and_suppresses_only_the_stale() {
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::Monotonic, &mut rec);
            sink.on_reply(&put("a/b", b"v1", Some(ts(10))));
            assert_eq!(
                sink.inner.delivered.len(),
                1,
                "Monotonic forwards immediately — it does not wait for the final"
            );
            sink.on_reply(&put("a/b", b"stale", Some(ts(5))));
            sink.on_reply(&put("a/b", b"v2", Some(ts(20))));
            sink.on_final(1);
        }
        assert_eq!(
            rec.delivered,
            alloc::vec![
                ("a/b".to_string(), b"v1".to_vec()),
                ("a/b".to_string(), b"v2".to_vec())
            ],
            "the ts=5 arrival is stale and must be dropped; v1 and v2 pass"
        );
    }

    /// R311y323 — the timeout ORDER, and it is the whole reason `on_timeout`
    /// exists as a seam method instead of the sweep calling `on_reply` then
    /// `on_final`. zenoh flushes the `Latest` cache and THEN synthesizes the
    /// error (data first, then the reason the stream stopped). The default
    /// `on_timeout` would invert it — the Err guard forwards immediately, and
    /// only the following `on_final` drains — so a caller that treats an error
    /// as terminal would lose data it had already earned.
    #[test]
    fn timeout_flushes_latest_before_the_error_then_finals() {
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::Latest, &mut rec);
            sink.on_reply(&put("a/b", b"old", Some(ts(10))));
            sink.on_reply(&put("a/b", b"new", Some(ts(20))));
            assert!(
                sink.inner.delivered.is_empty(),
                "Latest holds until the end"
            );
            sink.on_timeout(1);
        }
        assert_eq!(
            rec.delivered,
            alloc::vec![
                ("a/b".to_string(), b"new".to_vec()),
                (String::new(), b"Timeout".to_vec()),
            ],
            "the cached data must arrive BEFORE the Timeout error, not after"
        );
        assert_eq!(rec.finals, alloc::vec![1], "the final still fires, last");
    }

    /// A timed-out query must be DISTINGUISHABLE from a peer's normal
    /// completion. Before y323 both fired a bare `on_final` and a caller could
    /// not tell them apart — that was `query-timeout`'s booked residual.
    #[test]
    fn timeout_is_distinguishable_from_a_normal_final() {
        // normal completion: no synthetic reply, just the final
        let mut normal = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::None, &mut normal);
            sink.on_final(7);
        }
        assert!(
            normal.delivered.is_empty(),
            "a normal final synthesizes nothing"
        );
        assert_eq!(normal.finals, alloc::vec![7]);

        // timeout: an Err("Timeout") precedes the final
        let mut timed = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::None, &mut timed);
            sink.on_timeout(7);
        }
        assert_eq!(
            timed.delivered,
            alloc::vec![(String::new(), b"Timeout".to_vec())],
            "a timeout must announce itself"
        );
        assert_eq!(timed.finals, alloc::vec![7]);
    }

    /// What an inner sink that keeps what it is handed records: the replies it took whole, the
    /// ones it was lent, and the timeouts it was told of, in order.
    #[derive(Default)]
    struct Keeper {
        events: Vec<(&'static str, Vec<u8>)>,
    }

    impl ReplySink for &mut Keeper {
        fn on_reply(&mut self, reply: &dyn ReplyView) {
            self.events.push(("lent", reply.payload().to_vec()));
        }
        fn on_final(&mut self, _rid: crate::wire_id::RequestId) {
            self.events.push(("final", Vec::new()));
        }
        fn on_timeout(&mut self, _rid: crate::wire_id::RequestId) {
            self.events.push(("timeout", Vec::new()));
        }
        fn on_reply_owned(&mut self, reply: InboundReply) {
            self.events.push(("owned", reply.payload().to_vec()));
        }
    }

    /// A `Latest` flush hands each held reply on from the hold that keeps it, at the final and at a
    /// timeout alike, and a timeout reaches the inner sink as its own timeout, after the flush; a
    /// reply forwarded as it arrives is lent as it came.
    #[test]
    fn a_flush_hands_its_replies_on_and_a_timeout_reaches_the_inner_sink() {
        let mut kept = Keeper::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::Latest, &mut kept);
            sink.on_reply(&put("a/b", b"held", Some(ts(10))));
            sink.on_reply(&err("a/b", b"boom"));
            sink.on_final(1);
        }
        assert_eq!(
            kept.events,
            alloc::vec![
                ("lent", b"boom".to_vec()),
                ("lent", b"held".to_vec()),
                ("final", Vec::new())
            ]
        );
        let mut timed = Keeper::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::Latest, &mut timed);
            sink.on_reply(&put("a/b", b"held", Some(ts(10))));
            sink.on_timeout(1);
        }
        assert_eq!(
            timed.events,
            alloc::vec![("lent", b"held".to_vec()), ("timeout", Vec::new())],
            "the flush first, then the inner sink's own timeout"
        );
        let mut passed = Keeper::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::None, &mut passed);
            sink.on_reply(&put("a/b", b"now", None));
            sink.on_final(1);
        }
        assert_eq!(
            passed.events,
            alloc::vec![("lent", b"now".to_vec()), ("final", Vec::new())],
            "CONTROL: what is forwarded as it arrives is lent"
        );
    }

    /// R311y323 — the DEFAULT `on_timeout`, which is what the LIVELINESS get
    /// registry's sinks and every MCU closed-`enum` sink take.
    /// [`ConsolidatingSink`] OVERRIDES `on_timeout`, so every other test in this
    /// module exercises the override and proves NOTHING about the default.
    ///
    /// This test exists because falsification caught its absence: neutering the
    /// trait default to a bare `on_final` left all 12 other tests GREEN. The
    /// liveliness leg would have shipped with no timeout signal and no test
    /// would have said so — the same shape as the y321 Err bug, whose fixture
    /// set (`fn put`) never built the arm that broke.
    #[test]
    fn default_on_timeout_synthesizes_the_error_then_finals() {
        let mut rec = Recorder::default();
        {
            // A plain sink: no ConsolidatingSink wrapper, so this is the trait's
            // own default body.
            let mut plain = &mut rec;
            plain.on_timeout(9);
        }
        assert_eq!(
            rec.delivered,
            alloc::vec![(String::new(), b"Timeout".to_vec())],
            "the default must synthesize Err(Timeout) before the final"
        );
        assert_eq!(rec.finals, alloc::vec![9]);
    }

    /// The synthetic reply's SHAPE, pinned against zenoh's
    /// `ReplyError::new("Timeout", Encoding::ZENOH_STRING)`. The encoding is the
    /// half most likely to rot: zenoh's ZENOH_STRING is `{id: 1, schema: None}`
    /// and wz packs `id << 1 | schema_bit`, so no-schema is `packed_id == 2` —
    /// a bare `1` here would silently mean "id 0, schema follows".
    #[test]
    fn timeout_reply_matches_zenoh_replyerror_shape() {
        let r = timeout_reply(42);
        assert_eq!(r.rid(), 42);
        assert_eq!(r.kind(), ReplyKind::Err);
        assert_eq!(r.payload(), b"Timeout");
        assert_eq!(r.err_encoding(), Some((2, None)), "zenoh/string, no schema");
        assert_eq!(r.keyexpr(), "", "zenoh's ReplyError carries no keyexpr");
        assert_eq!(r.timestamp(), None);
    }

    /// The tie rule, which is where "no timestamps at all" lands: zenoh's `>=`
    /// keeps the LAST arrival, pico's `<=`-drop keeps the FIRST. wz follows
    /// zenoh — this test pins that divergence so it cannot drift silently.
    #[test]
    fn latest_unstamped_replies_tie_and_the_last_arrival_wins() {
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::Latest, &mut rec);
            sink.on_reply(&put("a/b", b"first", None));
            sink.on_reply(&put("a/b", b"second", None));
            sink.on_final(1);
        }
        assert_eq!(
            rec.delivered,
            alloc::vec![("a/b".to_string(), b"second".to_vec())],
            "zenoh's >= keeps the last arrival on a tie; pico would keep `first`"
        );
    }

    /// A view that states its stamp as parts alone, as a reply read where it lies does, is
    /// consolidated by that stamp and kept with it.
    #[test]
    fn a_view_that_states_its_stamp_as_parts_is_ordered_and_kept_by_it() {
        struct PartsOnly {
            payload: &'static [u8],
            time: u64,
        }
        impl ReplyView for PartsOnly {
            fn rid(&self) -> crate::wire_id::RequestId {
                1
            }
            fn keyexpr(&self) -> &str {
                "a/b"
            }
            fn kind(&self) -> ReplyKind {
                ReplyKind::Put
            }
            fn payload(&self) -> &[u8] {
                self.payload
            }
            fn err_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
                None
            }
            fn timestamp_parts(&self) -> Option<crate::reply_stage::TimestampParts<'_>> {
                Some(crate::reply_stage::TimestampParts {
                    time: self.time,
                    zid: &[7],
                })
            }
        }
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(ConsolidationMode::Latest, &mut rec);
            sink.on_reply(&PartsOnly {
                payload: b"new",
                time: 20,
            });
            sink.on_reply(&PartsOnly {
                payload: b"old",
                time: 10,
            });
            sink.on_final(1);
        }
        assert_eq!(
            rec.delivered,
            alloc::vec![("a/b".to_string(), b"new".to_vec())],
            "the ts=10 arrival is stale by its parts"
        );
        let kept = InboundReply::from_view(&PartsOnly {
            payload: b"x",
            time: 5,
        });
        assert_eq!(
            kept.timestamp_parts(),
            Some(crate::reply_stage::TimestampParts { time: 5, zid: &[7] }),
            "a retained reply keeps the stamp its view stated"
        );
    }

    /// A stamped reply always beats an unstamped one, in both directions —
    /// `Option`'s `None < Some` ordering, which zenoh gets for free by comparing
    /// `Option<Timestamp>` and wz reproduces in `reply_hold::stamp_at_least`.
    #[test]
    fn stamped_beats_unstamped_regardless_of_arrival_order() {
        for (first, second, want) in [
            (
                (b"un".as_slice(), None),
                (b"st".as_slice(), Some(ts(1))),
                "st",
            ),
            (
                (b"st".as_slice(), Some(ts(1))),
                (b"un".as_slice(), None),
                "st",
            ),
        ] {
            let mut rec = Recorder::default();
            {
                let mut sink = ConsolidatingSink::new(ConsolidationMode::Latest, &mut rec);
                sink.on_reply(&put("a/b", first.0, first.1));
                sink.on_reply(&put("a/b", second.0, second.1));
                sink.on_final(1);
            }
            assert_eq!(
                rec.delivered,
                alloc::vec![("a/b".to_string(), want.as_bytes().to_vec())],
                "the stamped reply must win"
            );
        }
    }

    /// The timestamp stack of a reply is completed as the reply ARRIVES: the node that receives it
    /// records its routing and its receive then, as upstream's `send_response` does ahead of any
    /// consolidation, and the `Latest` cache that holds the reply back until the final does not
    /// move that moment.
    #[cfg(feature = "pubsub-ts-stack")]
    mod arrival {
        use super::*;
        use crate::ts_stack::{point, Interception, TsStack};
        use alloc::sync::Arc;
        use core::sync::atomic::{AtomicUsize, Ordering};

        /// What reached the consumer: each reply's payload, its stack, and how many arrivals the
        /// node had recorded when it was delivered.
        #[derive(Default)]
        struct Delivered {
            replies: Vec<(Vec<u8>, Option<TsStack>, usize)>,
        }

        struct StackRecorder<'a> {
            delivered: &'a mut Delivered,
            arrivals: Arc<AtomicUsize>,
        }

        impl ReplySink for StackRecorder<'_> {
            fn on_reply(&mut self, reply: &dyn ReplyView) {
                self.delivered.replies.push((
                    reply.payload().to_vec(),
                    reply.ts_stack().cloned(),
                    self.arrivals.load(Ordering::SeqCst),
                ));
            }
            fn on_final(&mut self, _rid: crate::wire_id::RequestId) {}
        }

        /// A node that records its routing (when the reply was routed to it) and its receive,
        /// numbering its arrivals in the bytes of the receive.
        fn node(arrivals: &Arc<AtomicUsize>) -> ReplyArrival {
            let arrivals = Arc::clone(arrivals);
            ReplyArrival::new(move |stack, routed| {
                let number = arrivals.fetch_add(1, Ordering::SeqCst) + 1;
                if routed {
                    stack.stack.push(Interception {
                        flags: point::ROUTE,
                        timestamp: alloc::vec![0xAA],
                    });
                }
                stack.stack.push(Interception {
                    flags: point::RECEIVE,
                    timestamp: alloc::vec![number as u8],
                });
            })
        }

        /// `reply` as the Response of an instrumented query, with the one interception the
        /// answering node recorded.
        fn stamped(mut reply: InboundReply, routed: bool) -> InboundReply {
            let mut stack = TsStack::new(point::SEND | point::ROUTE | point::RECEIVE);
            stack.stack.push(Interception {
                flags: point::SEND,
                timestamp: alloc::vec![0x01],
            });
            reply.stamp.ts_stack = Some(stack);
            reply.stamp.routed = routed;
            reply
        }

        fn flags(stack: &TsStack) -> Vec<u8> {
            stack.stack.iter().map(|record| record.flags).collect()
        }

        #[test]
        fn latest_records_each_arrival_before_the_final_releases_the_replies() {
            let arrivals = Arc::new(AtomicUsize::new(0));
            let mut delivered = Delivered::default();
            {
                let mut sink = ConsolidatingSink::new(
                    ConsolidationMode::Latest,
                    StackRecorder {
                        delivered: &mut delivered,
                        arrivals: Arc::clone(&arrivals),
                    },
                )
                .with_arrival(Some(node(&arrivals)));
                sink.on_reply(&stamped(put("a", b"one", Some(ts(1))), true));
                sink.on_reply(&stamped(put("b", b"two", Some(ts(2))), true));
                // Nothing is delivered yet, and both arrivals are already recorded.
                assert_eq!(arrivals.load(Ordering::SeqCst), 2);
                sink.on_final(1);
            }
            assert_eq!(delivered.replies.len(), 2);
            for (payload, stack, at_delivery) in &delivered.replies {
                let stack = stack
                    .as_ref()
                    .expect("an instrumented reply keeps its stack");
                assert_eq!(
                    flags(stack),
                    alloc::vec![point::SEND, point::ROUTE, point::RECEIVE],
                    "{payload:?}: the node recorded its routing and its receive"
                );
                assert_eq!(
                    *at_delivery, 2,
                    "{payload:?}: both arrivals were recorded first"
                );
            }
            // Each reply carries the number of ITS arrival, whatever the order the cache lets
            // them go in (it is a hash map, so that order is not the arrival's).
            for (payload, stack, _) in &delivered.replies {
                let receive = stack.as_ref().unwrap().stack[2].timestamp[0];
                let arrived = match payload.as_slice() {
                    b"one" => 1,
                    b"two" => 2,
                    other => panic!("a reply nobody sent: {other:?}"),
                };
                assert_eq!(receive, arrived, "{payload:?}: the number of its arrival");
            }
        }

        #[test]
        fn a_reply_that_was_not_routed_records_no_routing() {
            let arrivals = Arc::new(AtomicUsize::new(0));
            let mut delivered = Delivered::default();
            {
                let mut sink = ConsolidatingSink::new(
                    ConsolidationMode::None,
                    StackRecorder {
                        delivered: &mut delivered,
                        arrivals: Arc::clone(&arrivals),
                    },
                )
                .with_arrival(Some(node(&arrivals)));
                sink.on_reply(&stamped(put("a", b"local", None), false));
            }
            let stack = delivered.replies[0].1.as_ref().unwrap();
            assert_eq!(flags(stack), alloc::vec![point::SEND, point::RECEIVE]);
        }

        #[test]
        fn a_stale_reply_the_consolidation_drops_still_records_its_arrival() {
            let arrivals = Arc::new(AtomicUsize::new(0));
            let mut delivered = Delivered::default();
            {
                let mut sink = ConsolidatingSink::new(
                    ConsolidationMode::Monotonic,
                    StackRecorder {
                        delivered: &mut delivered,
                        arrivals: Arc::clone(&arrivals),
                    },
                )
                .with_arrival(Some(node(&arrivals)));
                sink.on_reply(&stamped(put("a", b"new", Some(ts(9))), true));
                sink.on_reply(&stamped(put("a", b"old", Some(ts(1))), true));
            }
            assert_eq!(delivered.replies.len(), 1, "the stale reply is dropped");
            assert_eq!(
                arrivals.load(Ordering::SeqCst),
                2,
                "it arrived all the same"
            );
        }

        #[test]
        fn an_err_reply_records_its_arrival() {
            let arrivals = Arc::new(AtomicUsize::new(0));
            let mut delivered = Delivered::default();
            {
                let mut sink = ConsolidatingSink::new(
                    ConsolidationMode::Latest,
                    StackRecorder {
                        delivered: &mut delivered,
                        arrivals: Arc::clone(&arrivals),
                    },
                )
                .with_arrival(Some(node(&arrivals)));
                sink.on_reply(&stamped(err("a", b"boom"), true));
            }
            let stack = delivered.replies[0].1.as_ref().unwrap();
            assert_eq!(
                flags(stack),
                alloc::vec![point::SEND, point::ROUTE, point::RECEIVE]
            );
        }

        #[test]
        fn a_reply_with_no_stack_is_left_as_it_is() {
            let arrivals = Arc::new(AtomicUsize::new(0));
            let mut delivered = Delivered::default();
            {
                let mut sink = ConsolidatingSink::new(
                    ConsolidationMode::Latest,
                    StackRecorder {
                        delivered: &mut delivered,
                        arrivals: Arc::clone(&arrivals),
                    },
                )
                .with_arrival(Some(node(&arrivals)));
                sink.on_reply(&put("a", b"plain", Some(ts(1))));
                sink.on_final(1);
            }
            assert_eq!(arrivals.load(Ordering::SeqCst), 0);
            assert!(delivered.replies[0].1.is_none());
        }

        #[test]
        fn a_sink_with_no_arrival_hands_the_stack_on_as_it_came() {
            let arrivals = Arc::new(AtomicUsize::new(0));
            let mut delivered = Delivered::default();
            {
                let mut sink = ConsolidatingSink::new(
                    ConsolidationMode::Latest,
                    StackRecorder {
                        delivered: &mut delivered,
                        arrivals: Arc::clone(&arrivals),
                    },
                );
                sink.on_reply(&stamped(put("a", b"one", Some(ts(1))), true));
                sink.on_final(1);
            }
            let stack = delivered.replies[0].1.as_ref().unwrap();
            assert_eq!(flags(stack), alloc::vec![point::SEND]);
        }
    }
}

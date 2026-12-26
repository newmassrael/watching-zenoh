// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Reply-delivery seam (the [`ReplyRef`] record + `ReplySink`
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
//!   wz provides only the trait + the AP adapter; the no-heap sink is the
//!   consumer's (generated or hand-written) type.
//!
//! **A record in.** A get's sink reads each reply as a [`ReplyRef`], one `Copy` record of
//! borrowed fields as zenoh-pico hands `_z_reply_data_t`, lent for the call (`&ReplyRef<'_>`), so
//! delivery stays heap-free and copy-free. Every producer of a reply (the wire dispatch, a reply
//! read where its frame lies, a session's own queryable, a held or an owned reply) builds the
//! record. The reply seam carries no output contract (unlike the queryable [`crate::query_sink`]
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
    /// [`ReplyRef::encoding`] may carry the encoding hint.
    Err,
}

/// A reply to a get, as one value: zenoh-pico's `_z_reply_data_t`
/// (`vendor/zenoh-pico/include/zenoh-pico/net/reply.h` @ `typedef struct _z_reply_data_t {`), the
/// sample or the error with the id of the node that answered.
///
/// Every field borrows from the producer for the call; a sink that keeps the reply past the call
/// copies it (`crate::reply::InboundReply::from_record`), or takes a reference to the storage
/// `payload_shared` and `attachment_shared` name.
#[derive(Clone, Copy)]
pub struct ReplyRef<'a> {
    /// Echo of the inbound `Response.request_id`: the rid the get's caller registered.
    pub rid: crate::wire_id::RequestId,
    /// The key the reply is bound to, resolved. Empty for the reply a deadline synthesises
    /// ([`timeout_reply`]), which no key names.
    pub keyexpr: &'a str,
    /// The key of the session's key arena `keyexpr` is the whole text of, when the producer read
    /// it out of a row that keeps it there.
    pub held: Option<&'a crate::key_arena::KeyRef>,
    /// Put, Del or Err.
    pub kind: ReplyKind,
    /// The payload: the value of a Put, the error's bytes of an Err, empty for a Del. A reply of
    /// this session's own cache hands it as its chunks hold it, in several slices.
    pub payload: crate::byte_run::ReplyRun<'a>,
    /// The encoding of `payload` as its packed id and its schema's bytes: the value's for a Put,
    /// the error's for an Err, none for a Del, whose body carries none on the wire.
    pub encoding: Option<(u32, Option<crate::byte_run::ReplyRun<'a>>)>,
    /// The attachment a Put or a Del carried (an Err has no slot for one).
    pub attachment: Option<crate::byte_run::ReplyRun<'a>>,
    /// The source a Put or a Del carried, `(zid, eid, sn)`: what an advanced subscriber re-keys a
    /// recovered sample by.
    #[cfg(feature = "storage-profile")]
    pub source_info: Option<crate::sample::SourceRef<'a>>,
    /// The value's timestamp (the body's T flag), as its parts: what a `Latest` or `Monotonic`
    /// get orders versions by. None for an Err and for a reply that carried none, which a
    /// consolidating get reads as older than any stamped one.
    #[cfg(feature = "storage-profile")]
    pub timestamp: Option<crate::reply_stage::TimestampParts<'a>>,
    /// The quality of service the reply was sent at, or `None` for a Response that carries none,
    /// which upstream reads as the default one.
    #[cfg(feature = "storage-profile")]
    pub qos: Option<crate::sample::QosLevel>,
    /// The node and the entity that answered, as the Response's responder extension names them:
    /// the zid's bytes and the entity id, what upstream hands an application as
    /// `Reply::replier_id`.
    pub responder: Option<(&'a [u8], u32)>,
    /// The storage a Put's `payload` lies in, when a keeper may take a second reference to it
    /// instead of a copy: the range of the frame a received reply arrived in.
    #[cfg(feature = "alloc")]
    pub payload_shared: Option<&'a crate::link::RxBytes>,
    /// The storage `attachment` lies in, as `payload_shared`.
    #[cfg(feature = "alloc")]
    pub attachment_shared: Option<&'a crate::link::RxBytes>,
    /// The timestamp stack the Response carried (extension `0x7`), when it was instrumented.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<&'a crate::ts_stack::TsStack>,
    /// Whether the Response came in over a link, and so was routed to this node, as against a
    /// reply of this session's own queryable.
    #[cfg(feature = "pubsub-ts-stack")]
    pub routed: bool,
    /// The node at the far end of the link the reply came over, as the link's handshake named it,
    /// when the engine that read the reply states it. Not the responder: a routed reply's link
    /// peer is the node that forwarded it.
    #[cfg(feature = "link-peer")]
    pub link_peer: Option<crate::session_zid::SessionZid>,
}

impl<'a> ReplyRef<'a> {
    /// Whether `gate` admits this reply, come from a peer: one on a key the gate takes, its refusal
    /// counted there. An Err names no key and is always admitted.
    pub fn admitted_by(&self, gate: &mut crate::key_gate::KeyGate<'_>) -> bool {
        self.kind == ReplyKind::Err || gate.admit_key(self.keyexpr).is_ok()
    }

    /// A reply of `kind` to the request `rid` under `keyexpr` with `payload`, carrying nothing
    /// else: no encoding, side-band, stamp or responder.
    pub const fn new(
        rid: crate::wire_id::RequestId,
        keyexpr: &'a str,
        kind: ReplyKind,
        payload: &'a [u8],
    ) -> Self {
        Self {
            rid,
            keyexpr,
            held: None,
            kind,
            payload: crate::byte_run::ReplyRun::of(payload),
            encoding: None,
            attachment: None,
            #[cfg(feature = "storage-profile")]
            source_info: None,
            #[cfg(feature = "storage-profile")]
            timestamp: None,
            #[cfg(feature = "storage-profile")]
            qos: None,
            responder: None,
            #[cfg(feature = "alloc")]
            payload_shared: None,
            #[cfg(feature = "alloc")]
            attachment_shared: None,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "pubsub-ts-stack")]
            routed: false,
            #[cfg(feature = "link-peer")]
            link_peer: None,
        }
    }

    /// The reply with no timestamp and every other field its own: what a querier that did not opt
    /// in to timestamps is handed (`timestamp_visibility`).
    #[cfg(feature = "storage-profile")]
    pub const fn without_timestamp(self) -> Self {
        Self {
            timestamp: None,
            ..self
        }
    }

    /// The owned timestamp a keeper of the reply holds: the record's parts as a hint, or none for
    /// a reply that carried none.
    #[cfg(feature = "alloc")]
    pub fn timestamp_hint(&self) -> Option<crate::sample::TimestampHint> {
        self.timestamp
            .and_then(|stamp| crate::sample::TimestampHint::new(stamp.time, stamp.zid))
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
    pub fn arrive(&self, reply: &ReplyRef<'_>, deliver: &mut dyn FnMut(&ReplyRef<'_>)) {
        match self.arrived(reply) {
            Some(stack) => deliver(&ReplyRef {
                ts_stack: Some(&stack),
                ..*reply
            }),
            None => deliver(reply),
        }
    }

    /// The stack `reply` is handed on with once its arrival is recorded, for an engine that admits
    /// the reply to its get itself and hands it on after: its own stack, completed. `None`, with
    /// nothing recorded, for a reply that carries none.
    pub fn arrived(&self, reply: &ReplyRef<'_>) -> Option<crate::ts_stack::TsStack> {
        let mut stack = reply.ts_stack?.clone();
        self.record(&mut stack, reply.routed);
        Some(stack)
    }
}

#[cfg(feature = "pubsub-ts-stack")]
impl core::fmt::Debug for ReplyArrival {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ReplyArrival")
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
    /// Deliver one inbound reply. The record is lent for the duration of the call only.
    fn on_reply(&mut self, reply: &ReplyRef<'_>);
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
        self.on_reply(&reply.record());
    }
}

/// R311y323 — the synthetic `Err("Timeout")` reply a sweep delivers for an
/// expired pending. The wz form of zenoh's `Reply { result:
/// Err(ReplyError::new("Timeout", Encoding::ZENOH_STRING)) }`.
///
/// - `payload` = `Timeout`, the same ASCII bytes zenoh passes as the
///   `ReplyError` payload.
/// - `encoding` = `Some((2, None))`. zenoh's `Encoding::ZENOH_STRING` is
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
/// Ungated and no-alloc-safe (a record over `'static` literals), so the
/// MCU profile gets the same timeout signal as AP.
pub const fn timeout_reply(rid: crate::wire_id::RequestId) -> ReplyRef<'static> {
    ReplyRef {
        encoding: Some((2, None)),
        ..ReplyRef::new(rid, "", ReplyKind::Err, b"Timeout")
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
    pub fn reply(self, rid: crate::wire_id::RequestId) -> Option<ReplyRef<'static>> {
        match self {
            Self::Reply => Some(timeout_reply(rid)),
            Self::Silent => None,
        }
    }
}

/// Heap reply-closure type backing [`BoxedReplySink`].
#[cfg(feature = "alloc")]
type BoxedReplyFn = Box<dyn FnMut(&ReplyRef<'_>) + Send + 'static>;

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
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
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
    fn on_reply(&mut self, reply: &ReplyRef<'_>) {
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
    fn on_reply(&mut self, _reply: &ReplyRef<'_>) {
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
/// `:462` -> `:446`), and `wz-capi-pico`'s `GetMoved::request` resolves AUTO to LATEST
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
///   last one forwarded for its keyexpr, or carries no timestamp where the tie rule
///   is `first` (`reply_hold::consolidate`); drop stale/out-of-order arrivals, as zenoh
///   does (`zenoh/src/api/session.rs` @ `ConsolidationMode::Monotonic => {`), under
///   every API wz has. zenoh-pico hands them on: the cell
///   `Z_CONSOLIDATION_MODE_MONOTONIC 0 scene`.
/// - **Latest** — forward NOTHING during the query; keep the most recent reply
///   per keyexpr and flush the whole cache on the terminal final. zenoh and pico
///   agree on the shape (`api/session.rs:3025-3029` flushes at `nb_final == 0`;
///   `query.c:239-246` flushes at finalize); they differ only in the tie-break,
///   see `reply_hold::displaces_held`.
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
    /// What a `Latest` get hands of what it held when its deadline ends it, and which reply of a
    /// key a tie keeps, as its creator's policy says ([`Self::new`]).
    rules: crate::reply_hold::HoldRules,
}

#[cfg(feature = "alloc")]
impl<S: ReplySink> ConsolidatingSink<S> {
    /// Wrap `inner` with `mode`, holding on the heap. `ConsolidationMode::None` is a pure
    /// passthrough — the wrapper is installed on EVERY pending so the registry's
    /// `C` stays one type, and a non-consolidating z_get must therefore behave
    /// exactly as it did before this type existed. What a `Latest` get held when its deadline
    /// ends it goes as `rules`, the creator's `held-replies-at-deadline`, says, and a tie of a
    /// key keeps the reply the creator's `consolidation-tie` keeps.
    pub fn new(
        mode: crate::query_mode::ConsolidationMode,
        inner: S,
        rules: crate::reply_hold::HoldRules,
    ) -> Self {
        Self::with_hold(mode, inner, HeapHold::default(), rules)
    }

    /// Wrap `inner` in passthrough mode — the constructor every non-z_get
    /// registration path uses (liveliness, the aligner's own plumbing), so their
    /// call sites keep their signatures and their behaviour.
    pub fn passthrough(inner: S) -> Self {
        // A sink of mode `None` holds nothing back, so its deadline has nothing held to hand and
        // no tie is read.
        Self::new(
            crate::query_mode::ConsolidationMode::None,
            inner,
            crate::reply_hold::HoldRules {
                at_deadline: crate::policy::HeldRepliesAtDeadline::Discard,
                tie:
                    <crate::policy::ConsolidationTie as crate::policy_binding::PolicyValue>::DEFAULT,
            },
        )
    }
}

#[cfg(feature = "alloc")]
impl<S: ReplySink, H: ReplyHold> ConsolidatingSink<S, H> {
    /// Wrap `inner` with `mode`, holding in `hold` by `rules` ([`Self::new`]).
    pub fn with_hold(
        mode: crate::query_mode::ConsolidationMode,
        inner: S,
        hold: H,
        rules: crate::reply_hold::HoldRules,
    ) -> Self {
        Self {
            inner,
            mode,
            cache: hold,
            #[cfg(feature = "pubsub-ts-stack")]
            arrival: None,
            rules,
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
    fn flush_latest(&mut self, rid: crate::wire_id::RequestId) {
        let inner = &mut self.inner;
        crate::reply_hold::flush_latest(self.mode, &mut self.cache, rid, &mut |reply| {
            inner.on_reply(reply)
        });
    }
}

#[cfg(feature = "alloc")]
impl<S: ReplySink, H: ReplyHold> ReplySink for ConsolidatingSink<S, H> {
    fn on_reply(&mut self, reply: &ReplyRef<'_>) {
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
    /// delivers after its caller lets go of the session knows the leg timed out. A session that
    /// discards what a get held at its deadline, as zenoh-pico does, lets the cache go unread.
    fn on_timeout(&mut self, rid: crate::wire_id::RequestId) {
        match crate::policy_binding::in_build(self.rules.at_deadline) {
            crate::policy::HeldRepliesAtDeadline::Deliver => self.flush_latest(rid),
            crate::policy::HeldRepliesAtDeadline::Discard => {
                crate::reply_hold::flush_latest(self.mode, &mut self.cache, rid, &mut |_| {})
            }
        }
        self.inner.on_timeout(rid);
    }

    fn on_final(&mut self, rid: crate::wire_id::RequestId) {
        // Drain BEFORE the inner final so the consumer sees every reply ahead of
        // the terminal signal — the ordering zenoh produces (it flushes, then
        // closes the query) and the one the Reply-before-Final contract already
        // requires everywhere else in this crate.
        self.flush_latest(rid);
        self.inner.on_final(rid);
    }
}

#[cfg(feature = "alloc")]
impl<S: ReplySink, H: ReplyHold> ConsolidatingSink<S, H> {
    /// What the sink does with a reply, by the mode it was made with: forwards it, holds it, or
    /// drops it as stale, by the one rule every consolidating get applies
    /// ([`crate::reply_hold::consolidate`]; [`ReplySink::on_reply`] hands it here, completed on
    /// arrival if it carries a timestamp stack).
    fn consolidate(&mut self, reply: &ReplyRef<'_>) {
        let inner = &mut self.inner;
        let _ = crate::reply_hold::consolidate(
            self.mode,
            self.rules.tie,
            &mut self.cache,
            reply,
            &mut |reply| inner.on_reply(reply),
        );
    }
}

/// The replies one get holds on the heap: its owned replies, one per key. Under `Monotonic` the
/// whole reply is kept too, as zenoh keeps it (`query.replies`), though only its stamp is read.
#[cfg(feature = "alloc")]
#[derive(Default)]
pub struct HeapHold(hashbrown::HashMap<alloc::string::String, crate::reply::InboundReply>);

#[cfg(feature = "alloc")]
impl ReplyHold for HeapHold {
    fn offer(
        &mut self,
        reply: &ReplyRef<'_>,
        _whole: bool,
        tie: crate::policy::ConsolidationTie,
    ) -> Result<crate::reply_hold::Offered, crate::reply_hold::HoldRefused> {
        let stale = self.0.get(reply.keyexpr).is_some_and(|held| {
            !crate::reply_hold::displaces_held(tie, reply.timestamp, held.record().timestamp)
        });
        if stale {
            return Ok(crate::reply_hold::Offered::Stale);
        }
        self.0.insert(
            alloc::string::String::from(reply.keyexpr),
            crate::reply::InboundReply::from_record(reply),
        );
        Ok(crate::reply_hold::Offered::Held)
    }

    // Each owned reply keeps the id it came with, the get's.
    fn drain(&mut self, _rid: crate::wire_id::RequestId, each: &mut dyn FnMut(&ReplyRef<'_>)) {
        for (_, reply) in self.0.drain() {
            each(&reply.record());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reply from a peer on a key of a closed set and an error reply, which names no key, are
    /// admitted; one on a key outside the set is refused and counted. Turned red by a reply
    /// admitted with no look at its key, or an error asked for the key it does not name
    /// (`ReplyRef::admitted_by`).
    #[cfg(feature = "key-set-closed")]
    #[test]
    fn a_reply_is_admitted_by_its_key_and_an_error_always() {
        use crate::key_catalogue::tests::TABLE;
        let mut gate = crate::key_gate::KeyGate::closed(&TABLE);
        let reply = |keyexpr, kind| ReplyRef::new(5, keyexpr, kind, b"v");
        assert!(reply("a/b", ReplyKind::Put).admitted_by(&mut gate));
        assert!(!reply("a/c", ReplyKind::Put).admitted_by(&mut gate));
        assert!(!reply("a/c", ReplyKind::Del).admitted_by(&mut gate));
        assert!(reply("", ReplyKind::Err).admitted_by(&mut gate));
        assert_eq!(gate.refused().outside_set, 2);
    }

    /// A get told by reply is handed zenoh's timeout reply for its request, one told silently is
    /// handed none, and a get that says nothing is told by reply. Turned red by
    /// `DeadlineTold::reply` answering the same for both, or by the default turning silent.
    #[test]
    fn a_deadline_is_told_by_the_timeout_reply_or_by_nothing() {
        let told = DeadlineTold::Reply.reply(5).expect("a get told by reply");
        assert_eq!(told.rid, 5);
        assert_eq!(told.kind, ReplyKind::Err);
        assert_eq!(told.payload, b"Timeout");
        assert_eq!(told.encoding, Some((2, None)));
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
    // variant takes. Reads the inbound reply's record and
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
        fn on_reply(&mut self, reply: &ReplyRef<'_>) {
            self.replies += 1;
            self.last_rid = reply.rid;
            self.last_kind = reply.kind;
            self.last_len = reply.payload.len();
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
        sink.on_reply(&ReplyRef::new(7, "robot/state", ReplyKind::Put, b"21.5"));
        sink.on_reply(&ReplyRef::new(7, "robot/state", ReplyKind::Del, b""));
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
        let view = ReplyRef {
            encoding: Some((4, Some(crate::byte_run::ReplyRun::from(b"text/plain")))),
            ..ReplyRef::new(3, "svc/q", ReplyKind::Err, b"boom")
        };
        assert_eq!(view.kind, ReplyKind::Err);
        assert_eq!(view.payload, b"boom");
        assert_eq!(
            view.encoding,
            Some((4, Some(crate::byte_run::ReplyRun::from(b"text/plain"))))
        );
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
            move |reply: &ReplyRef<'_>| {
                seen_cb.lock().unwrap().push(reply.keyexpr.to_string());
            },
            move |rid: crate::wire_id::RequestId| {
                finals_cb.lock().unwrap().push(rid);
            },
        );

        sink.on_reply(&ReplyRef::new(1, "a/b", ReplyKind::Put, b"x"));
        sink.on_reply(&ReplyRef::new(1, "c/d", ReplyKind::Put, b"y"));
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
                move |reply: &ReplyRef<'_>| {
                    let payload = String::from_utf8_lossy(&reply.payload.to_vec()).into_owned();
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
                crate::reply_hold::HoldRules {
                    at_deadline: crate::policy::HeldRepliesAtDeadline::Deliver,
                    tie: <crate::policy::ConsolidationTie as crate::policy_binding::PolicyValue>::DEFAULT,
                },
            );
            sink.on_reply(&ReplyRef::new(3, "a/b", ReplyKind::Put, b"held"));
            sink.on_timeout(3);
        }
        // A build whose domain leaves `deliver` out discards what was held at the deadline.
        let handed: &[&str] =
            if crate::policy_binding::in_build(crate::policy::HeldRepliesAtDeadline::Deliver)
                == crate::policy::HeldRepliesAtDeadline::Deliver
            {
                &["held", "end"]
            } else {
                &["end"]
            };
        assert_eq!(*held.lock().unwrap(), handed);
    }
}

/// R311y321 — the `ConsolidatingSink` contract, mode by mode.
///
/// These build `InboundReply` values, the owned retention form the wire path
/// produces, and hand their records: what a real pending sees.
#[cfg(test)]
#[cfg(feature = "alloc")]
mod consolidating_sink_tests {
    use super::*;
    use crate::query_mode::ConsolidationMode;
    use crate::reply::{InboundReply, InboundReplyBody};
    use crate::sample::TimestampHint;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;

    /// The rules a test's sink is made with: `at_deadline`, and the build's own tie.
    fn held(at_deadline: crate::policy::HeldRepliesAtDeadline) -> crate::reply_hold::HoldRules {
        crate::reply_hold::HoldRules {
            at_deadline,
            tie: <crate::policy::ConsolidationTie as crate::policy_binding::PolicyValue>::DEFAULT,
        }
    }

    /// Records what actually reached the consumer, in order.
    #[derive(Default)]
    struct Recorder {
        delivered: Vec<(String, Vec<u8>)>,
        finals: Vec<crate::wire_id::RequestId>,
    }

    impl ReplySink for &mut Recorder {
        fn on_reply(&mut self, reply: &ReplyRef<'_>) {
            self.delivered
                .push((reply.keyexpr.to_string(), reply.payload.to_vec()));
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
    /// `displaces_cached` and vanishes; against an unstamped Put it ties, and where
    /// the later of a tie is kept (`consolidation-tie` at `last`) evicts the good
    /// reply. The first cut of `on_reply` had no guard and no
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
                let mut sink = ConsolidatingSink::new(
                    mode,
                    &mut rec,
                    held(crate::policy::HeldRepliesAtDeadline::Deliver),
                );
                sink.on_reply(&put("a/b", b"data", Some(ts(10))).record());
                sink.on_reply(&err("a/b", b"boom").record());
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
                let mut sink = ConsolidatingSink::new(
                    mode,
                    &mut rec,
                    held(crate::policy::HeldRepliesAtDeadline::Deliver),
                );
                sink.on_reply(&put("a/b", b"data", None).record());
                sink.on_reply(&err("a/b", b"boom").record());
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
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::Latest,
                &mut rec,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
            sink.on_reply(&err("a/b", b"e1").record());
            sink.on_reply(&err("a/b", b"e2").record());
            sink.on_reply(&put("a/b", b"data", Some(ts(10))).record());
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
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::None,
                &mut rec,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
            sink.on_reply(&put("a/b", b"v1", Some(ts(10))).record());
            sink.on_reply(&put("a/b", b"v2", Some(ts(20))).record());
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
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::Latest,
                &mut rec,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
            sink.on_reply(&put("a/b", b"old", Some(ts(10))).record());
            sink.on_reply(&put("a/b", b"new", Some(ts(20))).record());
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
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::Latest,
                &mut rec,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
            sink.on_reply(&put("a/1", b"x", Some(ts(10))).record());
            sink.on_reply(&put("a/2", b"y", Some(ts(10))).record());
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
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::Latest,
                &mut rec,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
            sink.on_reply(&put("a/b", b"new", Some(ts(20))).record());
            sink.on_reply(&put("a/b", b"old", Some(ts(10))).record());
            sink.on_final(1);
        }
        assert_eq!(
            rec.delivered,
            alloc::vec![("a/b".to_string(), b"new".to_vec())],
            "the ts=10 arrival is stale and must not overwrite ts=20"
        );
    }

    /// Monotonic forwards a reply as it arrives and drops one older than the last of its key
    /// (cell `Z_CONSOLIDATION_MODE_MONOTONIC 0 scene`). Turned red by a sink that forwards the
    /// `ts=5` arrival, as it does under None.
    #[test]
    fn monotonic_forwards_immediately_and_suppresses_only_the_stale() {
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::Monotonic,
                &mut rec,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
            sink.on_reply(&put("a/b", b"v1", Some(ts(10))).record());
            assert_eq!(
                sink.inner.delivered.len(),
                1,
                "Monotonic forwards immediately — it does not wait for the final"
            );
            sink.on_reply(&put("a/b", b"stale", Some(ts(5))).record());
            sink.on_reply(&put("a/b", b"v2", Some(ts(20))).record());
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
    /// as terminal would lose data it had already earned. This is `held-replies-at-deadline` at
    /// `deliver`, zenoh's value.
    #[test]
    fn timeout_flushes_latest_before_the_error_then_finals() {
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::Latest,
                &mut rec,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
            sink.on_reply(&put("a/b", b"old", Some(ts(10))).record());
            sink.on_reply(&put("a/b", b"new", Some(ts(20))).record());
            assert!(
                sink.inner.delivered.is_empty(),
                "Latest holds until the end"
            );
            sink.on_timeout(1);
        }
        // A build whose domain leaves `deliver` out discards what was held at the deadline.
        let mut delivered = alloc::vec![("a/b".to_string(), b"new".to_vec())];
        if !(crate::policy_binding::in_build(crate::policy::HeldRepliesAtDeadline::Deliver)
            == crate::policy::HeldRepliesAtDeadline::Deliver)
        {
            delivered.clear();
        }
        delivered.push((String::new(), b"Timeout".to_vec()));
        assert_eq!(
            rec.delivered, delivered,
            "the cached data must arrive BEFORE the Timeout error, not after"
        );
        assert_eq!(rec.finals, alloc::vec![1], "the final still fires, last");
    }

    /// `held-replies-at-deadline` at `discard`, zenoh-pico's value: a `Latest` get its deadline
    /// ends lets go of what it held unread and hands the timeout alone, and one its final ends
    /// still hands what it held. Turned red by an `on_timeout` that flushes whatever the policy
    /// says, or an `on_final` that reads it.
    #[test]
    fn a_timeout_under_discard_hands_the_timeout_alone() {
        let discard = crate::policy::HeldRepliesAtDeadline::Discard;
        let mut timed = Recorder::default();
        {
            let mut sink =
                ConsolidatingSink::new(ConsolidationMode::Latest, &mut timed, held(discard));
            sink.on_reply(&put("a/b", b"new", Some(ts(20))).record());
            sink.on_timeout(1);
        }
        assert_eq!(
            timed.delivered,
            alloc::vec![(String::new(), b"Timeout".to_vec())],
            "what the get held is let go of unread; the timeout alone is handed"
        );
        assert_eq!(timed.finals, alloc::vec![1], "the final still fires");
        let mut answered = Recorder::default();
        {
            let mut sink =
                ConsolidatingSink::new(ConsolidationMode::Latest, &mut answered, held(discard));
            sink.on_reply(&put("a/b", b"new", Some(ts(20))).record());
            sink.on_final(1);
        }
        assert_eq!(
            answered.delivered,
            alloc::vec![("a/b".to_string(), b"new".to_vec())],
            "a get its final ends hands what it held under either value"
        );
    }

    /// A timed-out query must be DISTINGUISHABLE from a peer's normal
    /// completion. Before y323 both fired a bare `on_final` and a caller could
    /// not tell them apart — that was `query-timeout`'s booked residual.
    #[test]
    fn timeout_is_distinguishable_from_a_normal_final() {
        // normal completion: no synthetic reply, just the final
        let mut normal = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::None,
                &mut normal,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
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
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::None,
                &mut timed,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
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
        fn on_reply(&mut self, reply: &ReplyRef<'_>) {
            self.events.push(("lent", reply.payload.to_vec()));
        }
        fn on_final(&mut self, _rid: crate::wire_id::RequestId) {
            self.events.push(("final", Vec::new()));
        }
        fn on_timeout(&mut self, _rid: crate::wire_id::RequestId) {
            self.events.push(("timeout", Vec::new()));
        }
        fn on_reply_owned(&mut self, reply: InboundReply) {
            self.events.push(("owned", reply.record().payload.to_vec()));
        }
    }

    /// A `Latest` flush hands each held reply on from the hold that keeps it, at the final and at a
    /// timeout alike, and a timeout reaches the inner sink as its own timeout, after the flush; a
    /// reply forwarded as it arrives is lent as it came.
    #[test]
    fn a_flush_hands_its_replies_on_and_a_timeout_reaches_the_inner_sink() {
        let mut kept = Keeper::default();
        {
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::Latest,
                &mut kept,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
            sink.on_reply(&put("a/b", b"held", Some(ts(10))).record());
            sink.on_reply(&err("a/b", b"boom").record());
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
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::Latest,
                &mut timed,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
            sink.on_reply(&put("a/b", b"held", Some(ts(10))).record());
            sink.on_timeout(1);
        }
        // A build whose domain leaves `deliver` out discards what was held at the deadline.
        let mut flushed = alloc::vec![("lent", b"held".to_vec())];
        if !(crate::policy_binding::in_build(crate::policy::HeldRepliesAtDeadline::Deliver)
            == crate::policy::HeldRepliesAtDeadline::Deliver)
        {
            flushed.clear();
        }
        flushed.push(("timeout", Vec::new()));
        assert_eq!(
            timed.events, flushed,
            "the flush first, then the inner sink's own timeout"
        );
        let mut passed = Keeper::default();
        {
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::None,
                &mut passed,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
            sink.on_reply(&put("a/b", b"now", None).record());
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
        assert_eq!(r.rid, 42);
        assert_eq!(r.kind, ReplyKind::Err);
        assert_eq!(r.payload, b"Timeout");
        assert_eq!(r.encoding, Some((2, None)), "zenoh/string, no schema");
        assert_eq!(r.keyexpr, "", "zenoh's ReplyError carries no keyexpr");
        assert_eq!(r.timestamp, None);
    }

    /// The tie rule, which is where "no timestamps at all" lands: zenoh's `>=` keeps the LAST
    /// arrival, zenoh-pico's `<=`-drop keeps the FIRST, and the sink keeps the one its session's
    /// `consolidation-tie` names under `Latest` at the final; `Monotonic` hands both on, as neither
    /// is late. Which values a session may select is the build's domain: a value outside it is
    /// refused and the session keeps the build's; the default build holds its own alone, and the
    /// leg that allows `last` runs both, where a session that selects `last` keeps the later.
    /// Turned red by a sink that reads the build's value in place of its session's.
    #[test]
    fn unstamped_replies_tie_and_the_sessions_rule_names_the_one_kept() {
        use crate::policy::{ConsolidationTie, SessionPolicy};
        use crate::policy_binding::PolicyValue;
        for value in [ConsolidationTie::First, ConsolidationTie::Last] {
            let mut policy = SessionPolicy::defaults();
            let before = policy.consolidation_tie();
            let selected = policy.select_consolidation_tie(value);
            if <ConsolidationTie as PolicyValue>::DOMAIN.contains(value) {
                assert!(selected.is_ok(), "{value:?} is in the build's domain");
                assert_eq!(
                    policy.consolidation_tie(),
                    value,
                    "and the session holds it"
                );
            } else {
                assert!(selected.is_err(), "{value:?} is outside the build's domain");
                assert_eq!(
                    policy.consolidation_tie(),
                    before,
                    "the session keeps its own"
                );
            }
            let first = policy.consolidation_tie() == ConsolidationTie::First;
            let rules = crate::reply_hold::HoldRules::of(&policy);
            let mut rec = Recorder::default();
            {
                let mut sink = ConsolidatingSink::new(ConsolidationMode::Latest, &mut rec, rules);
                sink.on_reply(&put("a/b", b"first", None).record());
                sink.on_reply(&put("a/b", b"second", None).record());
                sink.on_final(1);
            }
            let kept: &[u8] = if first { b"first" } else { b"second" };
            assert_eq!(
                rec.delivered,
                alloc::vec![("a/b".to_string(), kept.to_vec())],
                "{value:?}: the session's rule names the reply a tie keeps"
            );
            let mut rec = Recorder::default();
            {
                let mut sink =
                    ConsolidatingSink::new(ConsolidationMode::Monotonic, &mut rec, rules);
                sink.on_reply(&put("a/b", b"first", None).record());
                sink.on_reply(&put("a/b", b"second", None).record());
                sink.on_final(1);
            }
            assert_eq!(
                rec.delivered,
                alloc::vec![
                    ("a/b".to_string(), b"first".to_vec()),
                    ("a/b".to_string(), b"second".to_vec())
                ],
                "{value:?}: a monotonic get hands on both of two replies with no timestamp"
            );
        }
    }

    /// A record that states its stamp as parts alone, as a reply read where it lies does, is
    /// consolidated by that stamp and kept with it.
    #[test]
    fn a_record_that_states_its_stamp_as_parts_is_ordered_and_kept_by_it() {
        fn parts(payload: &'static [u8], time: u64) -> ReplyRef<'static> {
            ReplyRef {
                timestamp: Some(crate::reply_stage::TimestampParts { time, zid: &[7] }),
                ..ReplyRef::new(1, "a/b", ReplyKind::Put, payload)
            }
        }
        let mut rec = Recorder::default();
        {
            let mut sink = ConsolidatingSink::new(
                ConsolidationMode::Latest,
                &mut rec,
                held(crate::policy::HeldRepliesAtDeadline::Deliver),
            );
            sink.on_reply(&parts(b"new", 20));
            sink.on_reply(&parts(b"old", 10));
            sink.on_final(1);
        }
        assert_eq!(
            rec.delivered,
            alloc::vec![("a/b".to_string(), b"new".to_vec())],
            "the ts=10 arrival is stale by its parts"
        );
        let kept = InboundReply::from_record(&parts(b"x", 5));
        assert_eq!(
            kept.record().timestamp,
            Some(crate::reply_stage::TimestampParts { time: 5, zid: &[7] }),
            "a retained reply keeps the stamp its record stated"
        );
    }

    /// A stamped reply always beats an unstamped one, in both directions, under
    /// either `consolidation-tie`: zenoh's `Option` ordering puts `None` below every
    /// `Some`, and zenoh-pico reads an unstamped reply's time as zero
    /// (`reply_hold::displaces_held`).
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
                let mut sink = ConsolidatingSink::new(
                    ConsolidationMode::Latest,
                    &mut rec,
                    held(crate::policy::HeldRepliesAtDeadline::Deliver),
                );
                sink.on_reply(&put("a/b", first.0, first.1).record());
                sink.on_reply(&put("a/b", second.0, second.1).record());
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
            fn on_reply(&mut self, reply: &ReplyRef<'_>) {
                self.delivered.replies.push((
                    reply.payload.to_vec(),
                    reply.ts_stack.cloned(),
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
                    held(crate::policy::HeldRepliesAtDeadline::Deliver),
                )
                .with_arrival(Some(node(&arrivals)));
                sink.on_reply(&stamped(put("a", b"one", Some(ts(1))), true).record());
                sink.on_reply(&stamped(put("b", b"two", Some(ts(2))), true).record());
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
                    held(crate::policy::HeldRepliesAtDeadline::Deliver),
                )
                .with_arrival(Some(node(&arrivals)));
                sink.on_reply(&stamped(put("a", b"local", None), false).record());
            }
            let stack = delivered.replies[0].1.as_ref().unwrap();
            assert_eq!(flags(stack), alloc::vec![point::SEND, point::RECEIVE]);
        }

        /// The stack an engine hands a reply on with is the reply's own, completed by the node
        /// (routed or not), and a reply that carries none is given none and records no arrival.
        #[test]
        fn the_stack_a_reply_arrives_with_is_its_own_completed() {
            let arrivals = Arc::new(AtomicUsize::new(0));
            let node = node(&arrivals);
            let routed = stamped(put("a", b"one", None), true);
            let stack = node
                .arrived(&routed.record())
                .expect("the reply carries a stack");
            assert_eq!(
                flags(&stack),
                alloc::vec![point::SEND, point::ROUTE, point::RECEIVE]
            );
            let local = stamped(put("a", b"two", None), false);
            let stack = node
                .arrived(&local.record())
                .expect("the reply carries a stack");
            assert_eq!(flags(&stack), alloc::vec![point::SEND, point::RECEIVE]);
            assert_eq!(arrivals.load(Ordering::SeqCst), 2);
            assert_eq!(node.arrived(&put("a", b"three", None).record()), None);
            assert_eq!(
                arrivals.load(Ordering::SeqCst),
                2,
                "a reply with no stack records no arrival"
            );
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
                    held(crate::policy::HeldRepliesAtDeadline::Deliver),
                )
                .with_arrival(Some(node(&arrivals)));
                sink.on_reply(&stamped(put("a", b"new", Some(ts(9))), true).record());
                sink.on_reply(&stamped(put("a", b"old", Some(ts(1))), true).record());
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
                    held(crate::policy::HeldRepliesAtDeadline::Deliver),
                )
                .with_arrival(Some(node(&arrivals)));
                sink.on_reply(&stamped(err("a", b"boom"), true).record());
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
                    held(crate::policy::HeldRepliesAtDeadline::Deliver),
                )
                .with_arrival(Some(node(&arrivals)));
                sink.on_reply(&put("a", b"plain", Some(ts(1))).record());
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
                    held(crate::policy::HeldRepliesAtDeadline::Deliver),
                );
                sink.on_reply(&stamped(put("a", b"one", Some(ts(1))), true).record());
                sink.on_final(1);
            }
            let stack = delivered.replies[0].1.as_ref().unwrap();
            assert_eq!(flags(stack), alloc::vec![point::SEND]);
        }
    }
}

#[cfg(all(test, feature = "link-peer"))]
mod link_peer_tests {
    use super::*;
    use crate::session_zid::SessionZid;

    fn node(last: u8) -> SessionZid {
        SessionZid::new(&[0xc7, last]).expect("a zid")
    }

    /// A reply's record carries the link's peer its engine states and is the record it was
    /// otherwise; a record its producer built names none. Turned red by `ReplyRef::new` naming a
    /// peer, or by a field the struct update does not carry over.
    #[test]
    fn a_reply_record_carries_the_link_peer_its_engine_states() {
        let base = ReplyRef {
            encoding: Some((3, None)),
            attachment: Some(crate::byte_run::ReplyRun::from(b"att")),
            ..ReplyRef::new(7, "a/b", ReplyKind::Put, b"answer")
        };
        assert_eq!(base.link_peer, None, "the tables name no link's peer");
        let linked = ReplyRef {
            link_peer: Some(node(3)),
            ..base
        };
        assert_eq!(linked.link_peer, Some(node(3)));
        assert_eq!(
            (linked.rid, linked.keyexpr, linked.kind, linked.payload),
            (
                7,
                "a/b",
                ReplyKind::Put,
                crate::byte_run::ReplyRun::from(b"answer")
            )
        );
        assert_eq!(
            linked.attachment,
            Some(crate::byte_run::ReplyRun::from(b"att"))
        );
        assert_eq!(linked.encoding, Some((3, None)));
    }

    /// A reply that hides its timestamp keeps its link's peer, as it keeps every part that is not
    /// the timestamp.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_reply_with_its_timestamp_hidden_keeps_its_link_peer() {
        let linked = ReplyRef {
            link_peer: Some(node(4)),
            ..ReplyRef::new(7, "a/b", ReplyKind::Put, b"answer")
        };
        assert_eq!(linked.without_timestamp().link_peer, Some(node(4)));
    }
}

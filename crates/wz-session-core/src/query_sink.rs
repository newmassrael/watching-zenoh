// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Query-dispatch seam (`QueryView` inbound accessor contract +
//! `ReplyOut` outbound emit contract + `QuerySink` trait + the
//! `alloc`-only `BoxedQuerySink` closure adapter) for the
//! application-layer queryable registry.
//!
//! Model B (statechart-event) callback architecture, the
//! request/response sibling of the one-way data-plane [`crate::sink`]
//! seam: a queryable registry dispatches a matched inbound query
//! through a Dependency-Inversion seam rather than a hard-coded
//! `Box<dyn FnMut(..)>` over the wire-codec query types, so one registry
//! implementation backs both profiles (ARCHITECTURE.md §2.4 static-first,
//! dynamic-opt-in):
//!
//! - **AP / `alloc` on** — `BoxedQuerySink` wraps a heap closure; the
//!   registry stores a homogeneous `BoxedQuerySink`, type-erasing
//!   arbitrary capturing handlers via the heap (the dynamic-opt-in side).
//! - **MCU / `alloc` off** — the consumer (a hand-written app, or the
//!   SCE-Mesh / wz-standalone switchboard generator) supplies a closed
//!   `enum` whose variants route to codegen'd Worker producers /
//!   statechart `on_query` ingress; each variant impls [`QuerySink`] with
//!   no heap. wz ships only the traits + the AP adapter; the no-heap sink
//!   is the consumer's (generated or hand-written) type.
//!
//! **Two narrow contracts (DIP + ISP), not the wire-codec types.**
//! Unlike the data-plane sink, a queryable handler also *emits*: it reads
//! the inbound query through [`QueryView`] and writes zero or more
//! replies back through the injected [`ReplyOut`] output contract (the
//! §3-a "hard case" — the HAL-injection output side, §4.10 trampoline
//! precedent). Both are passed by borrowed trait object
//! (`&dyn QueryView`, `&mut dyn ReplyOut`) so dispatch stays heap-free
//! and copy-free and the handler depends on the two contracts rather
//! than on `wz_codecs::query::Query` / the alloc-bound
//! `crate::query::QueryResponder`. On the wire-dispatch path the reply
//! accumulator `crate::query::QueryResponder` `impl`s [`ReplyOut`]
//! directly and the dispatch builds a [`BorrowedQuery`] for the inbound
//! [`QueryView`], so no intermediate wrapper sits on the seam.
//!
//! **The typed form.** The queryable registry calls its sinks through
//! [`QuerySinkOf`], which names the view and the output as the types the
//! dispatch holds them in. A registry of one closed sink type (the
//! fixed-memory profile's) then calls it with no vtable between them, and an
//! image links only the output methods its sink calls. Every [`QuerySink`] is
//! a [`QuerySinkOf`] for any view and output, handed them as the two trait
//! objects above, so a boxed closure is dispatched by the same registry and
//! sees the same contract.

#[cfg(feature = "alloc")]
use alloc::boxed::Box;

/// Read-only accessor contract for an inbound query handed to a
/// [`QuerySink`]. The query side of the delivery currency (passed as
/// `&dyn QueryView`); a contract rather than a new data representation,
/// so the dispatch's [`BorrowedQuery`] and any borrowed link-runtime
/// query each `impl` it instead of being re-projected into a third
/// struct (DIP + ISP).
///
/// Six of the eight accessors are unconditional plain types; `source_info`
/// and `encoding` are `alloc`-only because their return types live in the
/// `alloc`-gated `sample` module. The returns borrow from the dispatcher's
/// per-callback stack frame; a handler that retains the data past the call
/// must copy it explicitly. (R311y316: this paragraph read "All four
/// accessors are unconditional plain types" — written when the trait had
/// four, and left stale through the four that followed.)
///
/// **Feature relationship, stated once for all five projection-gated
/// accessors** ([`Self::parameters`], [`Self::attachment`],
/// [`Self::source_info`], [`Self::payload`], `Self::encoding`): each
/// atom's feature gates the DISPATCHER's projection — `extract_query_`
/// `{attachment, source_info, value}` for the four ext-chain values, and the
/// `parameters_view` slice for [`Self::parameters`], which is a top-level
/// `Query` codec field beside `extensions` rather than an ext. No atom
/// feature gates the accessor itself (`source_info` / `encoding` are gated,
/// but on `alloc` — type availability, not the atom). So on the
/// wire-dispatch path a build without the feature never surfaces that ext or
/// field to a handler, while an impl handed a value by its own caller (a
/// literal [`BorrowedQuery`], a link-runtime query) returns what it was
/// handed. The feature gates the projection, not what the contract can
/// express — the emit-side mirror of the hedge [`ReplyOut`]'s notes carry
/// ("or a sink that does not carry it"). Per-accessor docs below therefore
/// describe the VALUE and leave the gate to this paragraph.
pub trait QueryView {
    /// Resolved keyexpr literal (peer DECLARE table lookup already
    /// applied). Always non-empty — an un-resolvable keyexpr drops the
    /// dispatch before the handler is reached.
    fn keyexpr(&self) -> &str;
    /// Raw parameters bytes (URL-style query string). `None` when the
    /// inbound query carries no parameters segment.
    fn parameters(&self) -> Option<&[u8]>;
    /// Attachment payload extracted from the Query ext-chain. `None` when
    /// no attachment ext is present.
    fn attachment(&self) -> Option<&[u8]>;
    /// Source-info record extracted from the Query ext-chain (querier
    /// identity: zid / eid / sn). `None` when no source-info ext is
    /// present. Default impl returns `None`
    /// so `QueryView` impls that predate this accessor stay valid.
    /// Present with the session machinery (`storage-profile`: the `SourceInfo`
    /// type lives in the `sample` module that machinery brings, and it is a plain
    /// record with no heap); mirrors `SampleView`'s metadata accessors.
    #[cfg(feature = "storage-profile")]
    fn source_info(&self) -> Option<&crate::sample::SourceInfo> {
        None
    }
    /// Value payload extracted from the Query body VALUE ext (id 0x03 — the
    /// querier's attached value, zenoh-pico `z_query_payload`). `None` when no
    /// value ext is present. Default impl returns
    /// `None` so `QueryView` impls that predate this accessor stay valid.
    /// Pairs with `Self::encoding` (the value's content type).
    fn payload(&self) -> Option<&[u8]> {
        None
    }
    /// The value as the shareable type the view holds it in, when it holds one (R3061): a
    /// query whose value arrived as a chunk of shared memory, or that this session sent
    /// itself as one, answers with the page the chunk lies on, so a queryable that keeps
    /// the query takes a second reference to it and one that asks whether the value is
    /// shared memory gets an answer. [`Self::payload`] reads the same bytes.
    ///
    /// Defaults to `None`: a view over loose borrowed bytes has nothing to share, and the
    /// value is copied wherever it is kept, as it always was. Mirrors
    /// [`SampleView::payload_shared`](crate::sink::SampleView::payload_shared).
    ///
    /// A value that arrived in a frame the link lent is answered too: it is the range of
    /// that frame, not a chunk of shared memory, so a caller that needs to know whether it
    /// is shared MEMORY asks the bytes (`RxBytes::is_shared_memory`).
    #[cfg(feature = "alloc")]
    fn payload_shared(&self) -> Option<&crate::link::RxBytes> {
        None
    }
    /// The attachment as the shareable type the view holds it in, when it holds one: a query
    /// that arrived in a frame the link lent answers with the range of that frame, so a
    /// queryable that keeps the query takes a second reference to the storage instead of
    /// copying the bytes out. [`Self::attachment`] reads the same bytes. The twin of
    /// [`Self::payload_shared`] and of
    /// [`SampleView::attachment_shared`](crate::sink::SampleView::attachment_shared);
    /// defaults to `None` for a view over loose borrowed bytes.
    #[cfg(feature = "alloc")]
    fn attachment_shared(&self) -> Option<&crate::link::RxBytes> {
        None
    }
    /// Value encoding extracted from the Query body VALUE ext (id 0x03),
    /// describing [`Self::payload`]'s content type (zenoh-pico
    /// `z_query_encoding`). `None` when no value ext is present.
    /// Default `None`. `alloc`-only (the `EncodingHint`
    /// type lives in the `alloc`-gated `sample` module); mirrors
    /// [`Self::source_info`].
    #[cfg(feature = "alloc")]
    fn encoding(&self) -> Option<&crate::sample::EncodingHint> {
        None
    }
    /// `Self::encoding` as its parts, the packed id and the schema's bytes, read where they lie
    /// when the view read them in the frame the query came in: a holder that keeps the query
    /// past the call may read the schema there rather than copy it. The provided answer reads
    /// them off `Self::encoding`'s hint, which a holder copies.
    fn encoding_parts(&self) -> Option<(u32, Option<&[u8]>)> {
        #[cfg(feature = "alloc")]
        {
            self.encoding()
                .map(|hint| (hint.packed_id, hint.schema.as_deref()))
        }
        #[cfg(not(feature = "alloc"))]
        {
            None
        }
    }
    /// Request id from the outer `Request.rid` envelope (correlation key
    /// for the matching reply chain).
    fn rid(&self) -> crate::wire_id::RequestId;
    /// R311li — `true` when the query originated in-process (the
    /// requester is this same session's `query` loopback branch), so a
    /// reply must route back into the local reply registry rather than
    /// onto the wire. Mirrors zenoh-pico's `_z_query_t._is_local`.
    /// Default `false` (wire origin) so `QueryView` impls that predate
    /// this accessor stay valid.
    fn is_local(&self) -> bool {
        false
    }
    /// The timestamp stack the query carried (extension `0x7` of its Request, or the stack of a
    /// session-local query), if it was instrumented: what the nodes it crossed recorded on it.
    /// Defaults to `None`.
    #[cfg(feature = "pubsub-ts-stack")]
    fn ts_stack(&self) -> Option<&crate::ts_stack::TsStack> {
        None
    }
    /// R2594 — the QoS the query arrived with: the `ext_qos` of its Request,
    /// or the requester's options for a local query. `QosLevel::DEFAULT` when
    /// the Request carried none.
    ///
    /// It is what every reply to this query starts from. Upstream's reply
    /// builders read `query.inner.qos`
    /// (`zenoh/src/api/builders/reply.rs` @ `qos: query.inner.qos.into(),`),
    /// so a runtime that rebuilds a responder away from the dispatcher reads it
    /// back here.
    ///
    /// NO default body, unlike the optional accessors above. Those return
    /// `None` meaning "absent", which is a true answer for an impl that never
    /// sees the ext. A default QoS is not "absent": it is a specific value
    /// that marks a reply droppable, so an impl that inherited it would give
    /// a wrong answer silently. Present with the session machinery
    /// (`storage-profile`), where `QosLevel` lives.
    #[cfg(feature = "storage-profile")]
    fn qos(&self) -> crate::sample::QosLevel;
    /// The zid the key of the link this query arrived on PROVED, when the link proved one
    /// (decision D12 of `docs/session-lifecycle-intent.md`): the commander a lifecycle verb
    /// asked in band is judged by. `None` when the link proved no zid (a link nothing protects, a
    /// one-way channel, a query from this very node), and that is the whole of what `None`
    /// says: the zid the sender CLAIMS is [`Self::source_info`]'s and proves nothing.
    ///
    /// Defaults to `None`, the safe direction: a view that does not say who is asking has not
    /// shown that anybody is.
    fn requester(&self) -> Option<[u8; 16]> {
        None
    }
}

/// A query as the link it arrived on stands (decision D12): every accessor is `inner`'s, and
/// [`QueryView::requester`] answers `peer` when the link's key proved a zid, `inner`'s own answer
/// when it proved none. It is the one view the queryable registry hands its sinks, whatever the
/// dispatcher built, so a sink typed by its view ([`QuerySinkOf`]) is typed by this. A separate
/// type and not a field of [`BorrowedQuery`] for the reason `SharedQuery` is one: that struct is
/// built as a literal in a dozen places that have no link to ask.
pub struct ProvenQuery<'a> {
    /// The query as the dispatcher built it.
    pub inner: &'a dyn QueryView,
    /// The zid the link's key proved, or `None` when it proved none.
    pub peer: Option<[u8; 16]>,
    /// The value's encoding as its parts, where the dispatcher read them in the frame the query
    /// came in ([`QueryView::encoding_parts`]); `None` hands the inner view's.
    pub encoding: Option<(u32, Option<&'a [u8]>)>,
}

impl QueryView for ProvenQuery<'_> {
    fn keyexpr(&self) -> &str {
        self.inner.keyexpr()
    }
    fn parameters(&self) -> Option<&[u8]> {
        self.inner.parameters()
    }
    fn attachment(&self) -> Option<&[u8]> {
        self.inner.attachment()
    }
    #[cfg(feature = "storage-profile")]
    fn source_info(&self) -> Option<&crate::sample::SourceInfo> {
        self.inner.source_info()
    }
    fn payload(&self) -> Option<&[u8]> {
        self.inner.payload()
    }
    #[cfg(feature = "alloc")]
    fn payload_shared(&self) -> Option<&crate::link::RxBytes> {
        self.inner.payload_shared()
    }
    #[cfg(feature = "alloc")]
    fn attachment_shared(&self) -> Option<&crate::link::RxBytes> {
        self.inner.attachment_shared()
    }
    #[cfg(feature = "alloc")]
    fn encoding(&self) -> Option<&crate::sample::EncodingHint> {
        self.inner.encoding()
    }
    fn encoding_parts(&self) -> Option<(u32, Option<&[u8]>)> {
        self.encoding.or_else(|| self.inner.encoding_parts())
    }
    fn rid(&self) -> crate::wire_id::RequestId {
        self.inner.rid()
    }
    fn is_local(&self) -> bool {
        self.inner.is_local()
    }
    #[cfg(feature = "pubsub-ts-stack")]
    fn ts_stack(&self) -> Option<&crate::ts_stack::TsStack> {
        self.inner.ts_stack()
    }
    #[cfg(feature = "storage-profile")]
    fn qos(&self) -> crate::sample::QosLevel {
        self.inner.qos()
    }
    fn requester(&self) -> Option<[u8; 16]> {
        self.peer.or_else(|| self.inner.requester())
    }
}

/// R311y562 — every optional piece of per-reply metadata, in ONE value.
///
/// The reply arms below grew one method per metadata COMBINATION
/// (`_stamped` = encoding+timestamp, `_encoded` = encoding, `_attached` =
/// encoding+attachment, `_sourced` = encoding+timestamp+source_info,
/// `_del_sourced` = timestamp+source_info). That surface is combinatorial, and
/// it had already run out: the two callers that need ALL of it at once — the
/// pico ABI's `z_query_reply`, whose options struct carries `encoding`,
/// `timestamp`, `attachment` AND `source_info` together
/// (`vendor/zenoh-pico/include/zenoh-pico/api/types.h:327-337`), and the
/// advanced cache's recovery reply, which must replay the whole cached sample —
/// had no arm to call and silently dropped whatever the nearest arm lacked.
///
/// Carrying the metadata as a value rather than as a parameter list makes the
/// next field a STRUCT field instead of a 2^n-th trait method, which is the
/// whole point: `#[non_exhaustive]` so adding one is not a breaking change, and
/// [`Default`] so a caller names only what it has.
///
/// `None` on a field means "omit that wire arm", exactly as the per-combination
/// arms' `None` arguments did.
#[cfg(feature = "alloc")]
#[derive(Default, Clone, Copy)]
#[non_exhaustive]
pub struct ReplyMeta<'a> {
    /// The value encoding — the inner `MsgPut` E-flag. Put-only on the wire
    /// (zenoh-pico `_z_push_body_encode` reads `_encoding` only under
    /// `_is_put`, `vendor/zenoh-pico/src/protocol/codec/message.c:269-276`).
    /// Read where the replier keeps it, so a reply copies no encoding on its way.
    pub encoding: Option<crate::sample::EncodingRef<'a>>,
    /// The value timestamp — the inner T-flag. Carried on BOTH arms: the Put
    /// body sets `_Z_FLAG_Z_P_T` and the Del body `_Z_FLAG_Z_D_T`
    /// (`message.c:269-281`).
    pub timestamp: Option<&'a crate::sample::TimestampHint>,
    /// The sample's `(zid, eid, sn)` — the inner-body source_info ext id 0x01.
    /// Carried on BOTH arms: `has_source_info` is computed off the shared
    /// push-body `_commons`, before the `_is_put` split (`message.c:259-261`).
    pub source_info: Option<&'a crate::sample::SourceInfo>,
    /// An opaque side-band — the inner body attachment ext id 0x03.
    /// **Put-only on the wire**: `has_attachment` is gated on `_is_put`
    /// (`message.c:263`), so a Del reply never emits one even though
    /// `z_query_reply_del_options_t` accepts the field. The Del arm below
    /// therefore ignores it rather than pretending to carry it.
    pub attachment: Option<&'a [u8]>,
    /// R2596 — a PER-REPLY QoS, which OVERRIDES the query's own
    /// ([`QueryView::qos`], what R2594 made every reply inherit). `None` keeps
    /// the inheritance, so a caller that names nothing is byte-unchanged.
    ///
    /// It exists because inheriting is not always right: an advanced cache
    /// answers out of a bounded ring on ITS OWN terms, and all three
    /// references say so by construction — zenoh-ext stamps its
    /// `RepliesConfig` on every cache reply through a `SampleBuilder`, and
    /// both C ABIs carry `congestion_control` / `priority` / `is_express` on
    /// the cache options and set `z_query_reply_options_t` from them per
    /// reply. A knob on the cache alone could not express that: the value has
    /// to reach the staged reply, and this is the seam every other per-reply
    /// value already travels through.
    pub qos: Option<crate::sample::QosLevel>,
    /// R3062 -- the reply's payload as a buffer of shared memory, when it is one. The `payload`
    /// argument of the call that carries this is still the buffer's BYTES (an implementation that
    /// cannot send a descriptor reads those and loses nothing); this is the same payload as the
    /// thing a peer that negotiated shared memory is sent the descriptor of, and a receiver of the
    /// SAME session is handed as the chunk. Put-only: a Del reply has no payload.
    ///
    /// An implementation that stages the reply and keeps this is the one the descriptor is
    /// emitted from; the default of [`ReplyOut::reply_keyed_meta`] drops it, like every field it
    /// has no parameter for.
    #[cfg(feature = "transport-shm")]
    pub shared: Option<&'a crate::extshm::ShmSendHandle>,
}

#[cfg(feature = "alloc")]
impl<'a> ReplyMeta<'a> {
    /// R3062 -- set the reply's payload as a buffer of shared memory (see [`Self::shared`]).
    #[cfg(feature = "transport-shm")]
    pub fn with_shared(mut self, shared: Option<&'a crate::extshm::ShmSendHandle>) -> Self {
        self.shared = shared;
        self
    }
    /// The all-absent metadata — a reply that carries none of the four arms.
    pub fn new() -> Self {
        Self::default()
    }
    /// Set the value encoding (the `MsgPut` E-flag).
    pub fn with_encoding(mut self, encoding: Option<crate::sample::EncodingRef<'a>>) -> Self {
        self.encoding = encoding;
        self
    }
    /// Set the value timestamp (the inner T-flag, both arms).
    pub fn with_timestamp(mut self, timestamp: Option<&'a crate::sample::TimestampHint>) -> Self {
        self.timestamp = timestamp;
        self
    }
    /// Set the sample's source identity (the body ext id 0x01, both arms).
    pub fn with_source_info(mut self, source_info: Option<&'a crate::sample::SourceInfo>) -> Self {
        self.source_info = source_info;
        self
    }
    /// Set the opaque attachment side-band (the body ext id 0x03, Put-only).
    pub fn with_attachment(mut self, attachment: Option<&'a [u8]>) -> Self {
        self.attachment = attachment;
        self
    }
    /// R2596 — override this reply's QoS (see [`Self::qos`]). `None` inherits
    /// the query's.
    pub fn with_qos(mut self, qos: Option<crate::sample::QosLevel>) -> Self {
        self.qos = qos;
        self
    }
}

/// One reply a queryable makes to a query, as plain data: what the engine answering the query is
/// handed, inside the query's callback and after a program kept it alike, so no responder object
/// crosses to the program and every ABI's reply is written by one body ([`Self::write_to`]).
#[cfg(feature = "alloc")]
#[derive(Clone, Copy)]
pub struct QueryAnswer<'a> {
    kind: crate::reply_sink::ReplyKind,
    /// The sample's key, for a Put or a Del; an Err is sent under the query's own.
    key: &'a str,
    /// A Put's value or an Err's blob; empty for a Del.
    payload: &'a [u8],
    /// The sample's metadata; for an Err, its encoding alone is read.
    meta: ReplyMeta<'a>,
    /// The identity (`zid`, entity id) the reply is sent as, when the replier states one.
    responder: Option<(&'a [u8], u32)>,
    /// The timestamp stack the reply carries (extension `0x7` of its Response).
    #[cfg(feature = "pubsub-ts-stack")]
    ts_stack: Option<&'a crate::ts_stack::TsStack>,
}

#[cfg(feature = "alloc")]
impl<'a> QueryAnswer<'a> {
    fn of(
        kind: crate::reply_sink::ReplyKind,
        key: &'a str,
        payload: &'a [u8],
        meta: ReplyMeta<'a>,
    ) -> Self {
        Self {
            kind,
            key,
            payload,
            meta,
            responder: None,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        }
    }

    /// A data reply of `payload` under `key`.
    pub fn put(key: &'a str, payload: &'a [u8], meta: ReplyMeta<'a>) -> Self {
        Self::of(crate::reply_sink::ReplyKind::Put, key, payload, meta)
    }

    /// A deletion reply under `key`.
    pub fn del(key: &'a str, meta: ReplyMeta<'a>) -> Self {
        Self::of(crate::reply_sink::ReplyKind::Del, key, &[], meta)
    }

    /// An error reply of `payload`, with the encoding `meta` states.
    pub fn err(payload: &'a [u8], meta: ReplyMeta<'a>) -> Self {
        Self::of(crate::reply_sink::ReplyKind::Err, "", payload, meta)
    }

    /// The reply sent as the entity `eid` of the node `zid`.
    pub fn with_responder(mut self, zid: &'a [u8], eid: u32) -> Self {
        self.responder = Some((zid, eid));
        self
    }

    /// The reply carrying the timestamp stack `stack`.
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn with_ts_stack(mut self, stack: Option<&'a crate::ts_stack::TsStack>) -> Self {
        self.ts_stack = stack;
        self
    }

    /// What kind of reply this is.
    pub fn kind(&self) -> crate::reply_sink::ReplyKind {
        self.kind
    }

    /// Write the reply into `out`, a responder of its query: the one body every engine answers a
    /// query's reply through. An Err's encoding goes as the content type and schema
    /// `ReplyOut::reply_err` packs itself, so the packed word is unpacked here.
    pub fn write_to(&self, out: &mut dyn ReplyOut) -> Result<(), ReplyError> {
        if let Some((zid, eid)) = self.responder {
            out.with_responder(zid, eid);
        }
        #[cfg(feature = "pubsub-ts-stack")]
        if let Some(stack) = self.ts_stack {
            out.with_ts_stack(stack);
        }
        match self.kind {
            crate::reply_sink::ReplyKind::Put => {
                out.reply_keyed_meta(self.key, self.payload, self.meta)
            }
            crate::reply_sink::ReplyKind::Del => out.reply_keyed_del_meta(self.key, self.meta),
            crate::reply_sink::ReplyKind::Err => {
                let (id, schema) = self.meta.encoding.map_or((None, None), |encoding| {
                    (Some(encoding.packed_id >> 1), encoding.schema)
                });
                out.reply_err(id, schema, self.payload);
                Ok(())
            }
        }
    }
}

/// Why a reply staged through [`ReplyOut`] was REFUSED rather than staged.
///
/// Returned by every `ReplyOut` method that takes an explicit reply keyexpr,
/// because those are the only ones that can answer outside the query. Both
/// references tell the CALLER synchronously: zenoh's `Query::_reply_sample`
/// `bail!`s, so `reply(..).wait()` is an `Err`
/// (`zenoh/src/api/queryable.rs` @ `which does not intersect with query`);
/// pico's `_z_send_reply` returns
/// `_Z_ERR_KEYEXPR_NOT_MATCH` (`vendor/zenoh-pico/src/net/primitives.c`
/// @ `_Z_ERR_KEYEXPR_NOT_MATCH`), which `z_query_reply` hands back as its
/// result. A void seam could only count the refusal on the responder, where
/// the handler that made the mistake never looked.
///
/// The bound-keyexpr methods ([`ReplyOut::reply`], [`ReplyOut::reply_del`],
/// `ReplyOut::reply_del_sourced`) and [`ReplyOut::reply_err`] stay `()`:
/// they stage under the query's own keyexpr, or under none, so no refusal is
/// representable there and a `Result` would claim a failure mode they do not
/// have.
///
/// Carries no strings, so it is the same type on the no-`alloc` MCU profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyError {
    /// The reply keyexpr does not intersect the query's, and the query did
    /// not opt out with the `_anyke` selector parameter.
    KeyExprNotMatch,
    /// The reply's payload (or its attachment) is longer than the session's
    /// bounded reply buffer ([`crate::caps::MAX_REPLY_PAYLOAD_BYTES`]). Never
    /// truncated and never staged. Answered only on the fixed backing
    /// (`bounded-heapless`); the growable one holds any length.
    PayloadTooLarge,
    /// The session's table of staged replies is full until the next drain: it holds as
    /// many as the quota its creator stated admits (`MAX_PENDING_REPLIES`), or as many as
    /// the fixed backing's capacity ([`crate::caps::MAX_PENDING_REPLIES`]). Counted.
    /// Never answered on the growable backing with no quota stated.
    StagingFull,
    /// The query the reply names has no route to answer on: no callback of it runs on the calling
    /// thread and no program keeps it, or its row was let go of already.
    NoQuery,
}

impl core::fmt::Display for ReplyError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::KeyExprNotMatch => f.write_str(
                "reply keyexpr does not intersect the query's, \
                 and the query only accepts replies on matching key expressions",
            ),
            Self::PayloadTooLarge => {
                f.write_str("reply payload is longer than the session's bounded reply buffer")
            }
            Self::StagingFull => {
                f.write_str("the session's table of staged replies is full until the next drain")
            }
            Self::NoQuery => f.write_str("no callback answers the query and no program keeps it"),
        }
    }
}

/// Outbound emit contract a [`QuerySink`] writes replies through. The
/// output half of the §3-a queryable seam, injected as `&mut dyn
/// ReplyOut` so the no-`alloc` MCU handler stays decoupled from the
/// alloc-bound `crate::query::QueryResponder`. Object-safe; the
/// concrete `crate::query::QueryResponder` (the reply accumulator)
/// `impl`s it on the wire-dispatch path.
///
/// The emit surface mirrors `QueryResponder`'s reply-staging methods.
/// `reply` / `reply_del` / `reply_err` accumulate per-call reply records;
/// `with_responder` / `clear_responder` set the responder identity
/// stamped onto every subsequent emit, and [`Self::responder`] reads it
/// back. [`Self::reply_err`] stays in the contract unconditionally
/// (signature stability); a build without the Err-reply feature lowers
/// the concrete impl to a no-op rather than dropping the method.
pub trait ReplyOut {
    /// Emit a Put-form data reply with the given payload bytes.
    ///
    /// Infallible in signature, and on the growable backing with no quota stated in
    /// fact. A reply the session cannot hold, on the fixed backing or past the quota
    /// its creator stated, is refused and COUNTED (see [`ReplyError::PayloadTooLarge`]
    /// and [`ReplyError::StagingFull`]); a handler that has to know calls
    /// [`Self::try_reply`], which hands the refusal back.
    fn reply(&mut self, payload: &[u8]);
    /// [`Self::reply`] that says whether the reply was staged. The default stages
    /// through [`Self::reply`] and answers `Ok`, which is the truth for a sink that
    /// refuses nothing.
    fn try_reply(&mut self, payload: &[u8]) -> Result<(), ReplyError> {
        self.reply(payload);
        Ok(())
    }
    /// [`Self::reply_del`] that says whether the reply was staged; see
    /// [`Self::try_reply`].
    fn try_reply_del(&mut self) -> Result<(), ReplyError> {
        self.reply_del();
        Ok(())
    }
    /// Emit a Put-form data reply stamped with an explicit, concrete reply
    /// keyexpr instead of the query keyexpr the responder is bound to. The
    /// faithful shape for a queryable that answers a WILDCARD query with
    /// several concrete stored keys (a storage's wildcard get): each reply
    /// must carry its OWN key, not the wildcard the querier asked under.
    /// The reply keyexpr must intersect the query's unless the query opted
    /// out with `_anyke` — the `reply ⊆ query` contract both references
    /// enforce at the responder. An impl that enforces it returns
    /// [`ReplyError::KeyExprNotMatch`] and stages nothing, and every keyed
    /// method below carries the same `Result` for the same reason.
    ///
    /// Default impl falls back to [`Self::reply`] (the responder's bound
    /// keyexpr), so impls that predate per-key replies stay valid and a
    /// single-key (exact) reply is unaffected — the override matters only
    /// when the reply keyexpr differs from the query keyexpr. It refuses
    /// nothing, because it never stages under `keyexpr`.
    fn reply_keyed(&mut self, keyexpr: &str, payload: &[u8]) -> Result<(), ReplyError> {
        let _ = keyexpr;
        self.reply(payload);
        Ok(())
    }
    /// Emit a Put-form reply carrying the FULL stored-value metadata: an
    /// explicit concrete `keyexpr`, the value `payload`, its `encoding` (the
    /// inner `MsgPut` E-flag), and its `timestamp` (the T-flag). The
    /// faithful per-version reply shape a storage needs — zenoh's
    /// `q.reply(key, payload).encoding(entry.encoding).timestamp(entry.timestamp)`
    /// (`storages_mgt/service.rs:575-577`): each version replies under its
    /// own key carrying the encoding to render it AND the timestamp to order
    /// it, so a querier gets back the value exactly as stored.
    ///
    /// Default impl falls back to [`Self::reply_keyed`] (dropping the
    /// encoding + timestamp), so impls that predate per-version metadata
    /// stay valid — a build without `pubsub-encoding` / `pubsub-timestamp`
    /// (or a sink that does not carry them) simply omits those flags.
    /// `alloc`-gated: the [`crate::sample::EncodingHint`] /
    /// [`crate::sample::TimestampHint`] types live in the `alloc`-gated
    /// `sample` module (mirrors `QueryView::source_info`).
    #[cfg(feature = "alloc")]
    fn reply_keyed_stamped(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        encoding: Option<&crate::sample::EncodingHint>,
        timestamp: &crate::sample::TimestampHint,
    ) -> Result<(), ReplyError> {
        let _ = (encoding, timestamp);
        self.reply_keyed(keyexpr, payload)
    }
    /// Emit a Put-form reply under an explicit concrete `keyexpr` carrying a
    /// value `encoding` (the inner `MsgPut` E-flag) but NO timestamp and NO
    /// attachment — the faithful shape a content-typed introspection reply
    /// needs: the admin space replies `local_data` under `@/<zid>/<whatami>`
    /// as `application/json` with no version stamp (zenoh
    /// `q.reply(key, payload).encoding(APPLICATION_JSON)`,
    /// `net/runtime/adminspace.rs:697-700`). The querier learns the content
    /// type without a timestamp the value does not carry.
    ///
    /// Default impl falls back to [`Self::reply_keyed`] (dropping the
    /// encoding), so impls that predate this seam stay valid. `alloc`-gated
    /// (the [`crate::sample::EncodingHint`] lives in the `alloc`-gated
    /// `sample` module), mirroring [`Self::reply_keyed_stamped`].
    #[cfg(feature = "alloc")]
    fn reply_keyed_encoded(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        encoding: Option<&crate::sample::EncodingHint>,
    ) -> Result<(), ReplyError> {
        let _ = encoding;
        self.reply_keyed(keyexpr, payload)
    }
    /// [`Self::reply_keyed_encoded`] with the encoding given as borrowed PARTS, the
    /// wire `packed_id` and the optional schema, instead of an owned
    /// [`crate::sample::EncodingHint`] (whose schema is a `String`).
    ///
    /// The seam a replier uses when it has an encoding and no hint to lend, and
    /// must not allocate to make one: the admin space replies in three media types,
    /// one of which carries a schema, and builds none of them as an owned hint. The
    /// default builds the hint (allocating only when there is a schema) and calls
    /// [`Self::reply_keyed_encoded`], so every sink that implements that arm takes
    /// this one with its meaning; a sink that can stage the parts without an owned
    /// hint overrides it.
    ///
    /// Without `alloc` there is no owned hint to build, so the default falls back to
    /// [`Self::reply_keyed`] and drops the encoding, as every arm of this family does
    /// for a sink that does not carry the metadata; the one sink a build without a heap
    /// has, the query responder over the stage, overrides it.
    #[cfg(feature = "alloc")]
    fn reply_keyed_encoded_parts(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        packed_id: u32,
        schema: Option<&str>,
    ) -> Result<(), ReplyError> {
        let hint = crate::sample::EncodingHint {
            packed_id,
            schema: schema.map(|s| s.as_bytes().to_vec()),
        };
        self.reply_keyed_encoded(keyexpr, payload, Some(&hint))
    }
    #[cfg(not(feature = "alloc"))]
    fn reply_keyed_encoded_parts(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        packed_id: u32,
        schema: Option<&str>,
    ) -> Result<(), ReplyError> {
        let _ = (packed_id, schema);
        self.reply_keyed(keyexpr, payload)
    }
    /// Emit a Put-form reply carrying an opaque `attachment` side-band (and
    /// an optional value `encoding`) under an explicit concrete `keyexpr`.
    /// The faithful shape a storage **aligner** answers a query with: the
    /// serialized `AlignmentReply` rides the reply attachment (the inner
    /// `MsgPut` body ext id 0x03 — the same Put-body attachment mechanism a
    /// pubsub Put uses, since a Reply body IS a Put push-body) while the
    /// stored value, if any, rides the `payload` (+ its `encoding`). A
    /// metadata-only reply passes an empty `payload` (an empty-payload Put),
    /// as the attachment is Put-only. zenoh
    /// `q.reply(key, value).encoding(enc).attachment(bincode(reply))`
    /// (`replication/core/aligner_query.rs:340-358`).
    ///
    /// Default impl falls back to [`Self::reply_keyed`] (dropping the
    /// encoding + attachment), so impls that predate the attachment seam stay
    /// valid — a build without `pubsub-attachment` (or a sink that does not
    /// carry it) simply omits the body ext. `alloc`-gated (the
    /// [`crate::sample::EncodingHint`] type lives in the `alloc`-gated
    /// `sample` module), mirroring [`Self::reply_keyed_stamped`].
    #[cfg(feature = "alloc")]
    fn reply_keyed_attached(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        encoding: Option<&crate::sample::EncodingHint>,
        attachment: &[u8],
    ) -> Result<(), ReplyError> {
        let _ = (encoding, attachment);
        self.reply_keyed(keyexpr, payload)
    }
    /// Emit a Put-form reply carrying the full recovery metadata: an
    /// explicit concrete `keyexpr`, the value `payload`, an optional value
    /// `encoding` (the inner `MsgPut` E-flag), the value `timestamp` (the
    /// T-flag), AND the sample's `source_info` (the inner-body source_info
    /// ext id 0x01). The faithful shape an `ext-pubsub-advanced-cache`
    /// recovery reply needs: each retransmitted sample replies under its
    /// own key carrying the `(zid, eid, sn)` the subscriber re-keys /
    /// reorders it by — zenoh replies the cached `Sample` whole, so its
    /// `SourceInfo` rides back (zenoh-ext advanced_cache.rs:209-346).
    ///
    /// Default impl falls back to [`Self::reply_keyed_stamped`] (dropping
    /// the source_info), so impls that predate the recovery seam stay valid
    /// — a build without `reply-source-info` (or a sink that does not carry
    /// it) simply omits the body source_info ext. `alloc`-gated (the
    /// [`crate::sample::SourceInfo`] type lives in the `alloc`-gated
    /// `sample` module), mirroring [`Self::reply_keyed_stamped`].
    #[cfg(feature = "alloc")]
    fn reply_keyed_sourced(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        encoding: Option<&crate::sample::EncodingHint>,
        timestamp: &crate::sample::TimestampHint,
        source_info: Option<&crate::sample::SourceInfo>,
    ) -> Result<(), ReplyError> {
        let _ = source_info;
        self.reply_keyed_stamped(keyexpr, payload, encoding, timestamp)
    }
    /// Emit a Del-form reply carrying the sample's `source_info` (the
    /// inner-body source_info ext id 0x01) — the Del-arm mirror of
    /// [`Self::reply_keyed_sourced`]. A Del body shares the push-body
    /// `_commons` with a Put, so source_info rides a Del reply exactly as it
    /// rides a Put reply (the codec emits the same `ENC_ZBUF | 0x01` ext on
    /// whichever inner arm survives). Replies under the responder's bound
    /// keyexpr (like [`Self::reply_del`]) — the faithful shape an
    /// `ext-pubsub-advanced-cache` recovery reply needs when the retransmitted
    /// sample is a Delete: the Del reply carries the `(zid, eid, sn)` the
    /// subscriber re-keys / reorders it by.
    ///
    /// Default impl falls back to [`Self::reply_del`] (dropping the
    /// source_info), so impls that predate this seam stay valid — a build
    /// without `reply-source-info` (or a sink that does not carry it) simply
    /// omits the body source_info ext. `alloc`-gated (the
    /// [`crate::sample::SourceInfo`] type lives in the `alloc`-gated `sample`
    /// module), mirroring [`Self::reply_keyed_sourced`].
    #[cfg(feature = "alloc")]
    fn reply_del_sourced(&mut self, source_info: Option<&crate::sample::SourceInfo>) {
        let _ = source_info;
        self.reply_del();
    }
    /// Emit a Del-form reply under an explicit concrete `keyexpr` carrying the
    /// sample's `timestamp` (the inner `MsgDel` T-flag) AND its `source_info`
    /// (the inner-body source_info ext id 0x01) — the Del-arm mirror of
    /// [`Self::reply_keyed_sourced`], and the full-metadata form
    /// [`Self::reply_del_sourced`] could not express because it can only ever
    /// reply under the responder's BOUND keyexpr and stamps no timestamp.
    ///
    /// This is what an `ext-pubsub-advanced-cache` recovery reply needs when the
    /// retransmitted sample is a DELETE: zenoh replies the cached `Sample`
    /// whole, so a cached Del comes back as a Del under its own concrete key,
    /// carrying the `(zid, eid, sn)` the subscriber re-keys / reorders it by and
    /// the timestamp it versions it by. Without this seam the cache can only
    /// replay a Del as a Put, which RESURRECTS a deleted key on the recovering
    /// subscriber — which is why deletes were left out of the ring entirely
    /// before it existed.
    ///
    /// Default impl falls back to [`Self::reply_keyed_del`] (dropping the
    /// timestamp + source_info), so impls that predate this seam stay valid — a
    /// build without `reply-source-info` / `pubsub-timestamp` (or a sink that
    /// does not carry them) simply omits those wire arms. `alloc`-gated (the
    /// [`crate::sample::TimestampHint`] / [`crate::sample::SourceInfo`] types
    /// live in the `alloc`-gated `sample` module), mirroring
    /// [`Self::reply_keyed_sourced`].
    #[cfg(feature = "alloc")]
    fn reply_keyed_del_sourced(
        &mut self,
        keyexpr: &str,
        timestamp: &crate::sample::TimestampHint,
        source_info: Option<&crate::sample::SourceInfo>,
    ) -> Result<(), ReplyError> {
        let _ = (timestamp, source_info);
        self.reply_keyed_del(keyexpr)
    }
    /// R311y562 — emit a Put-form reply under an explicit concrete `keyexpr`
    /// carrying WHATEVER metadata [`ReplyMeta`] holds: encoding, timestamp,
    /// source_info and attachment, in any combination. The arm the
    /// per-combination family above could not express, and the one a caller
    /// that receives its metadata as an options STRUCT needs — the pico ABI's
    /// `z_query_reply` and the advanced cache's recovery replay both hold all
    /// four at once.
    ///
    /// The default impl chains to the richest per-combination arm that can
    /// carry what `meta` actually holds, so impls predating this seam stay
    /// valid. Each fallback drops only what the older arm has no slot for:
    /// with a timestamp present the chain routes through
    /// [`Self::reply_keyed_sourced`] (dropping the attachment, which no arm
    /// below carries alongside a timestamp), without one through
    /// [`Self::reply_keyed_attached`] / [`Self::reply_keyed_encoded`] (dropping
    /// the source_info, which no timestamp-less arm carries). An impl that
    /// wants all four — `crate::query::QueryResponder` does — overrides this.
    ///
    /// R2596 — the same is now true of [`ReplyMeta::qos`], and for the same
    /// structural reason: every arm this default can chain to stages the
    /// QUERY's QoS, so an override reaching this fallback is DROPPED rather
    /// than applied. `QueryResponder` overrides this method and honours it;
    /// an impl that does not must not advertise the override to its callers.
    #[cfg(feature = "alloc")]
    fn reply_keyed_meta(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        meta: ReplyMeta<'_>,
    ) -> Result<(), ReplyError> {
        // The older arms take an owned hint; a sink that stages the encoding where it lies
        // overrides this, as `QueryResponder` does.
        let hint = meta.encoding.map(crate::sample::EncodingRef::to_hint);
        let encoding = hint.as_ref();
        match (meta.timestamp, meta.attachment) {
            (Some(ts), _) => {
                self.reply_keyed_sourced(keyexpr, payload, encoding, ts, meta.source_info)
            }
            (None, Some(att)) => self.reply_keyed_attached(keyexpr, payload, encoding, att),
            (None, None) => self.reply_keyed_encoded(keyexpr, payload, encoding),
        }
    }
    /// R311y562 — the Del-arm mirror of [`Self::reply_keyed_meta`]: emit a
    /// Del-form reply under an explicit concrete `keyexpr` carrying the
    /// metadata a DEL body can actually hold.
    ///
    /// [`ReplyMeta::encoding`] is ignored here, and that is wire-faithful
    /// rather than a gap: `_z_push_body_encode` reads the encoding only inside
    /// the `_is_put` branch
    /// (`vendor/zenoh-pico/src/protocol/codec/message.c:269-276`) and zenoh's
    /// `Del` declares no encoding field, so a Del body emits none even when the
    /// caller's `z_query_reply_del_options_t` supplied one. The timestamp and
    /// source_info DO ride a Del (`_Z_FLAG_Z_D_T`; `has_source_info` precedes
    /// the `_is_put` split).
    ///
    /// R311y769 — [`ReplyMeta::attachment`] is NO LONGER ignored by the
    /// implementation this seam exists for. The prose here used to justify
    /// dropping it with pico's `has_attachment = _is_put && ..`
    /// (`message.c:263`), which is pico's EMIT rule and not the protocol:
    /// zenoh's `Del` declares `ext_attachment` at its own ext id
    /// (`zenoh-protocol/src/zenoh/del.rs:47,60`), and
    /// `QueryResponder::send_reply_keyed_del_meta` — the impl every
    /// production path routes through — now stages it.
    ///
    /// R311y771 — that name is a CODE SPAN and not a link on purpose:
    /// `QueryResponder` lives behind `query-queryable`, which this trait does
    /// not require, so an intra-doc link to it is unresolved in every subset
    /// without that feature (Layer C1bz measured it as the one broken link
    /// R311y769 added). A link that resolves in some feature subsets and not
    /// others is a gate that fires on a build nobody ran.
    ///
    /// THE DEFAULT BELOW STILL DROPS IT, and cannot do otherwise: it chains to
    /// [`Self::reply_keyed_del_sourced`] / [`Self::reply_keyed_del`], neither of
    /// which has a parameter to carry an attachment. An impl that wants the
    /// attachment must override this method rather than inherit the fallback —
    /// which is what `QueryResponder` does.
    ///
    /// R2596 — [`ReplyMeta::qos`] is dropped by this fallback too, and for the
    /// same reason: neither arm it chains to carries a QoS, so they stage the
    /// QUERY's. `QueryResponder` overrides this method and honours the
    /// override; the Del arm of an advanced cache's reply depends on it.
    #[cfg(feature = "alloc")]
    fn reply_keyed_del_meta(
        &mut self,
        keyexpr: &str,
        meta: ReplyMeta<'_>,
    ) -> Result<(), ReplyError> {
        match meta.timestamp {
            Some(ts) => self.reply_keyed_del_sourced(keyexpr, ts, meta.source_info),
            None => self.reply_keyed_del(keyexpr),
        }
    }
    /// Emit a Del-form reply (the queryable signals deletion at the
    /// keyexpr).
    fn reply_del(&mut self);
    /// R311y294 — emit a Del-form reply under an explicit, concrete reply
    /// keyexpr instead of the responder's bound one. The Del-arm mirror of
    /// [`Self::reply_keyed`], and needed for the same reason: a queryable
    /// answering a WILDCARD query must retract each CONCRETE key, not the
    /// pattern it was asked under.
    ///
    /// Default impl falls back to [`Self::reply_del`] (the bound keyexpr), so
    /// impls that predate this seam stay valid and a single-key (exact) Del is
    /// unaffected — the override matters only when the reply keyexpr differs
    /// from the query keyexpr. Ungated, mirroring [`Self::reply_keyed`]: it adds
    /// no wire arm the Del path did not already have.
    fn reply_keyed_del(&mut self, keyexpr: &str) -> Result<(), ReplyError> {
        let _ = keyexpr;
        self.reply_del();
        Ok(())
    }
    /// Emit an Err-form reply carrying an optional encoding id + schema, the schema as
    /// the bytes the wire carries.
    fn reply_err(&mut self, encoding_id: Option<u32>, schema: Option<&[u8]>, payload: &[u8]);
    /// Attach a responder identity (`zid` + entity id) to every
    /// subsequent [`Self::reply`] / [`Self::reply_del`] /
    /// [`Self::reply_err`] call.
    fn with_responder(&mut self, zid: &[u8], eid: u32);
    /// Give every subsequent [`Self::reply`] / [`Self::reply_del`] / [`Self::reply_err`] the
    /// timestamp stack `stack` (extension `0x7` of its Response): the stack of the query this
    /// answers and the interception of the node that replies. A sink that carries none ignores
    /// it, which is the default.
    #[cfg(feature = "pubsub-ts-stack")]
    fn with_ts_stack(&mut self, _stack: &crate::ts_stack::TsStack) {}
    /// Clear the responder identity set via [`Self::with_responder`].
    fn clear_responder(&mut self);
    /// Current responder identity (read-only view), or `None` when no
    /// identity is attached.
    fn responder(&self) -> Option<(&[u8], u32)>;
}

/// Query-dispatch sink: the Dependency-Inversion seam a queryable
/// registry dispatches matched inbound queries through. See the [module
/// docs](self) for the AP (`BoxedQuerySink`) vs MCU (consumer-supplied
/// closed `enum`) backing contract.
pub trait QuerySink {
    /// Handle one matched inbound query. Read the query through `query`
    /// and emit any replies through `out`; both are borrowed for the
    /// duration of the call only.
    fn handle(&mut self, query: &dyn QueryView, out: &mut dyn ReplyOut);
}

/// [`QuerySink`] with the view and the output named as the types the dispatch holds them in,
/// `V` and `O`, instead of as trait objects (see the module docs, "The typed form"). The
/// queryable registry dispatches through this; a sink that implements it for its registry's view
/// and responder is called with no vtable, and nothing of `O` it does not call is linked.
pub trait QuerySinkOf<V: QueryView + ?Sized, O: ReplyOut + ?Sized> {
    /// Handle one matched inbound query, as [`QuerySink::handle`] does.
    fn handle_typed(&mut self, query: &V, out: &mut O);
}

/// Every [`QuerySink`] takes any view and output, as the trait objects its contract names: the
/// one bridge between the typed dispatch and a sink of the heap profile.
impl<V: QueryView, O: ReplyOut, S: QuerySink + ?Sized> QuerySinkOf<V, O> for S {
    fn handle_typed(&mut self, query: &V, out: &mut O) {
        self.handle(query, out);
    }
}

/// A [`QueryView`] over loose borrowed fields — the canonical impl for a
/// query not backed by an owned projection (a local / loopback
/// synthesised query, and the seam's own tests). One `QueryView` impl
/// among several; not the delivery currency itself (that is
/// `&dyn QueryView`).
pub struct BorrowedQuery<'a> {
    /// Resolved keyexpr literal.
    pub keyexpr: &'a str,
    /// Raw parameters bytes (URL-style query string), if any.
    pub parameters: Option<&'a [u8]>,
    /// Attachment payload, if any.
    pub attachment: Option<&'a [u8]>,
    /// Source-info record (querier identity), if any. Borrowed — the
    /// dispatcher decodes the ext once into a local that outlives the
    /// per-queryable fan and lends it, matching the other fields' borrow
    /// shape (no per-match clone). Present with the session machinery
    /// (`storage-profile`), where the `SourceInfo` type lives.
    #[cfg(feature = "storage-profile")]
    pub source_info: Option<&'a crate::sample::SourceInfo>,
    /// Value payload (Query body VALUE ext id 0x03 — the querier's attached
    /// value), if any. Borrowed — the dispatcher decodes the ext once into a
    /// local that outlives the per-queryable fan and lends the payload slice,
    /// matching the attachment / source_info borrow shape.
    pub payload: Option<&'a [u8]>,
    /// Value encoding (the VALUE ext's content type, describing
    /// [`Self::payload`]). Owned by the same dispatcher local, lent here.
    /// `alloc`-only — the `EncodingHint` type lives in the `alloc`-gated
    /// `sample` module (mirrors `source_info`).
    #[cfg(feature = "alloc")]
    pub encoding: Option<&'a crate::sample::EncodingHint>,
    /// Request id (correlation key).
    pub rid: crate::wire_id::RequestId,
    /// R311li — in-process loopback origin marker (see
    /// [`QueryView::is_local`]). `false` for wire dispatch.
    pub is_local: bool,
    /// R2594 — the query's QoS (see [`QueryView::qos`]). The dispatcher reads
    /// it off the Request envelope once per query and hands every matched
    /// queryable the same value.
    #[cfg(feature = "storage-profile")]
    pub qos: crate::sample::QosLevel,
}

impl QueryView for BorrowedQuery<'_> {
    fn keyexpr(&self) -> &str {
        self.keyexpr
    }
    fn parameters(&self) -> Option<&[u8]> {
        self.parameters
    }
    fn attachment(&self) -> Option<&[u8]> {
        self.attachment
    }
    #[cfg(feature = "storage-profile")]
    fn source_info(&self) -> Option<&crate::sample::SourceInfo> {
        self.source_info
    }
    fn payload(&self) -> Option<&[u8]> {
        self.payload
    }
    #[cfg(feature = "alloc")]
    fn encoding(&self) -> Option<&crate::sample::EncodingHint> {
        self.encoding
    }
    fn rid(&self) -> crate::wire_id::RequestId {
        self.rid
    }
    fn is_local(&self) -> bool {
        self.is_local
    }
    #[cfg(feature = "storage-profile")]
    fn qos(&self) -> crate::sample::QosLevel {
        self.qos
    }
}

/// A [`BorrowedQuery`] whose value and attachment are held as shareable
/// [`RxBytes`](crate::link::RxBytes) (R3061; the attachment joined the value when the
/// receive path stopped copying it): every accessor is `base`'s, and
/// [`QueryView::payload_shared`] and [`QueryView::attachment_shared`] answer with the two.
/// Either may be absent: a query can arrive with a value and no attachment, or the reverse.
///
/// A separate type and not fields on [`BorrowedQuery`] because that struct is built as a
/// literal in a dozen places that have nothing to share, and a field would make each of
/// them say so. `base.payload` must read the SAME bytes as `value`, and `base.attachment`
/// the same as `attachment`; the dispatcher that builds this lends `as_slice()` of each.
#[cfg(feature = "alloc")]
pub struct SharedQuery<'a> {
    /// The query, whose `payload` is `value`'s bytes and `attachment` is `attachment`'s.
    pub base: BorrowedQuery<'a>,
    /// The value, shareable, when the view holds it so.
    pub value: Option<&'a crate::link::RxBytes>,
    /// The attachment, shareable, when the view holds it so.
    pub attachment: Option<&'a crate::link::RxBytes>,
    /// The timestamp stack the query carried, when it is instrumented.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<&'a crate::ts_stack::TsStack>,
}

#[cfg(feature = "alloc")]
impl QueryView for SharedQuery<'_> {
    fn keyexpr(&self) -> &str {
        self.base.keyexpr()
    }
    fn parameters(&self) -> Option<&[u8]> {
        self.base.parameters()
    }
    fn attachment(&self) -> Option<&[u8]> {
        self.base.attachment()
    }
    fn source_info(&self) -> Option<&crate::sample::SourceInfo> {
        self.base.source_info()
    }
    fn payload(&self) -> Option<&[u8]> {
        self.base.payload()
    }
    fn payload_shared(&self) -> Option<&crate::link::RxBytes> {
        self.value
    }
    fn attachment_shared(&self) -> Option<&crate::link::RxBytes> {
        self.attachment
    }
    fn encoding(&self) -> Option<&crate::sample::EncodingHint> {
        self.base.encoding()
    }
    fn encoding_parts(&self) -> Option<(u32, Option<&[u8]>)> {
        self.base.encoding_parts()
    }
    fn rid(&self) -> crate::wire_id::RequestId {
        self.base.rid()
    }
    fn is_local(&self) -> bool {
        self.base.is_local()
    }
    #[cfg(feature = "pubsub-ts-stack")]
    fn ts_stack(&self) -> Option<&crate::ts_stack::TsStack> {
        self.ts_stack
    }
    fn qos(&self) -> crate::sample::QosLevel {
        self.base.qos()
    }
}

/// Heap handler type backing [`BoxedQuerySink`]. Factored to a `type` per
/// `clippy::type_complexity` — the two nested trait-object arguments push
/// the inline `Box<dyn FnMut(...)>` over the complexity threshold.
#[cfg(feature = "alloc")]
type BoxedQueryFn = Box<dyn FnMut(&dyn QueryView, &mut dyn ReplyOut) + Send + 'static>;

/// The closed query sink of a node with no allocator: a function and the state it
/// works on, stored inline, the twin of [`crate::sink::FnSink`] for a queryable. The
/// registry that holds it is typed by `S`, and the registration stores nothing on the
/// heap.
pub struct FnQuerySink<S> {
    state: S,
    call: fn(&mut S, &dyn QueryView, &mut dyn ReplyOut),
}

impl<S> FnQuerySink<S> {
    /// A sink that calls `call` with `state` and each matched query.
    pub const fn new(state: S, call: fn(&mut S, &dyn QueryView, &mut dyn ReplyOut)) -> Self {
        Self { state, call }
    }
}

impl<S> QuerySink for FnQuerySink<S> {
    fn handle(&mut self, query: &dyn QueryView, out: &mut dyn ReplyOut) {
        (self.call)(&mut self.state, query, out);
    }
}

/// AP / `alloc`-profile adapter: wraps an arbitrary capturing handler in
/// a heap `Box`, type-erasing it so a registry stores a homogeneous
/// `BoxedQuerySink` list of differently-captured handlers (the
/// dynamic-opt-in side, ARCHITECTURE.md §2.4). No MCU counterpart — the
/// no-heap profile uses a consumer-supplied closed `enum` instead.
#[cfg(feature = "alloc")]
pub struct BoxedQuerySink {
    inner: BoxedQueryFn,
}

#[cfg(feature = "alloc")]
impl BoxedQuerySink {
    /// Wrap a capturing handler as a heap-stored query sink.
    pub fn new(handler: impl FnMut(&dyn QueryView, &mut dyn ReplyOut) + Send + 'static) -> Self {
        Self {
            inner: Box::new(handler),
        }
    }
}

#[cfg(feature = "alloc")]
impl QuerySink for BoxedQuerySink {
    fn handle(&mut self, query: &dyn QueryView, out: &mut dyn ReplyOut) {
        (self.inner)(query, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A no-heap concrete reply sink: the shape an MCU consumer takes for
    // the output side. Stores a fixed responder buffer so it impls the
    // full `ReplyOut` contract (including `responder()`) without a heap.
    #[derive(Default)]
    struct CountingReplyOut {
        replies: u32,
        dels: u32,
        errs: u32,
        last_len: usize,
        zid_buf: [u8; 16],
        zid_len: usize,
        eid: u32,
        responder_set: bool,
    }

    impl ReplyOut for CountingReplyOut {
        fn reply(&mut self, payload: &[u8]) {
            self.replies += 1;
            self.last_len = payload.len();
        }
        fn reply_del(&mut self) {
            self.dels += 1;
        }
        fn reply_err(&mut self, _encoding_id: Option<u32>, _schema: Option<&[u8]>, payload: &[u8]) {
            self.errs += 1;
            self.last_len = payload.len();
        }
        fn with_responder(&mut self, zid: &[u8], eid: u32) {
            let n = zid.len().min(self.zid_buf.len());
            self.zid_buf[..n].copy_from_slice(&zid[..n]);
            self.zid_len = n;
            self.eid = eid;
            self.responder_set = true;
        }
        fn clear_responder(&mut self) {
            self.responder_set = false;
            self.zid_len = 0;
        }
        fn responder(&self) -> Option<(&[u8], u32)> {
            if self.responder_set {
                Some((&self.zid_buf[..self.zid_len], self.eid))
            } else {
                None
            }
        }
    }

    // A no-heap concrete query sink: the shape an MCU consumer `enum`
    // variant takes. Reads the inbound query through `QueryView` and
    // emits through `ReplyOut` with no `Box`, so it compiles + runs on
    // both the `alloc` and no-`alloc` profiles.
    #[derive(Default)]
    struct EchoQuerySink {
        calls: u32,
        last_key_len: usize,
        last_rid: crate::wire_id::RequestId,
        last_param_len: Option<usize>,
    }

    impl QuerySink for EchoQuerySink {
        fn handle(&mut self, query: &dyn QueryView, out: &mut dyn ReplyOut) {
            self.calls += 1;
            self.last_key_len = query.keyexpr().len();
            self.last_rid = query.rid();
            self.last_param_len = query.parameters().map(|p| p.len());
            out.reply(b"ok");
        }
    }

    #[test]
    fn concrete_query_sink_reads_view_and_emits_through_reply_out() {
        let mut sink = EchoQuerySink::default();
        let mut out = CountingReplyOut::default();
        sink.handle(
            &BorrowedQuery {
                keyexpr: "robot/**",
                parameters: Some(b"p=1"),
                attachment: None,
                #[cfg(feature = "storage-profile")]
                source_info: None,
                payload: None,
                #[cfg(feature = "alloc")]
                encoding: None,
                rid: 42,
                is_local: false,
                #[cfg(feature = "storage-profile")]
                qos: crate::sample::QosLevel::DEFAULT,
            },
            &mut out,
        );
        assert_eq!(sink.calls, 1);
        assert_eq!(sink.last_key_len, 8);
        assert_eq!(sink.last_rid, 42);
        assert_eq!(sink.last_param_len, Some(3));
        assert_eq!(out.replies, 1);
        assert_eq!(out.last_len, 2);
    }

    /// Decision D12: a view says nobody asks unless it was handed over as asked by a zid the
    /// link proved, and the proof changes nothing else the sink reads of the query.
    #[test]
    fn a_query_is_asked_by_nobody_unless_the_links_key_proved_a_zid() {
        type Seen = Option<(Option<[u8; 16]>, crate::wire_id::RequestId, usize)>;
        struct Who([Seen; 2], usize);
        impl QuerySink for Who {
            fn handle(&mut self, query: &dyn QueryView, _out: &mut dyn ReplyOut) {
                self.0[self.1] = Some((query.requester(), query.rid(), query.keyexpr().len()));
                self.1 += 1;
            }
        }
        let view = BorrowedQuery {
            keyexpr: "robot/**",
            parameters: None,
            attachment: None,
            #[cfg(feature = "storage-profile")]
            source_info: None,
            payload: None,
            #[cfg(feature = "alloc")]
            encoding: None,
            rid: 7,
            is_local: false,
            #[cfg(feature = "storage-profile")]
            qos: crate::sample::QosLevel::DEFAULT,
        };
        let mut sink = Who([None; 2], 0);
        let mut out = CountingReplyOut::default();
        sink.handle(
            &ProvenQuery {
                inner: &view,
                peer: None,
                encoding: None,
            },
            &mut out,
        );
        sink.handle(
            &ProvenQuery {
                inner: &view,
                peer: Some([0x2f; 16]),
                encoding: None,
            },
            &mut out,
        );
        assert_eq!(
            sink.0,
            [Some((None, 7, 8)), Some((Some([0x2f; 16]), 7, 8))],
            "the proof is the one thing the view gains"
        );
        assert_eq!(
            view.requester(),
            None,
            "a view that says nothing shows nobody"
        );
        let proven = ProvenQuery {
            inner: &view,
            peer: Some([0x3c; 16]),
            encoding: None,
        };
        assert_eq!(
            ProvenQuery {
                inner: &proven,
                peer: None,
                encoding: None,
            }
            .requester(),
            Some([0x3c; 16]),
            "a link that proved nothing leaves the view's own answer standing"
        );
    }

    /// The typed call reaches a sink typed by the view and the output with them as they are, and
    /// a sink of the two trait objects through the same call: the one shape the registry calls
    /// both profiles' sinks by.
    #[test]
    fn a_typed_call_reaches_a_typed_sink_and_a_trait_object_sink_alike() {
        struct Typed {
            key_len: usize,
            rid: crate::wire_id::RequestId,
        }
        impl<'q> QuerySinkOf<BorrowedQuery<'q>, CountingReplyOut> for Typed {
            fn handle_typed(&mut self, query: &BorrowedQuery<'q>, out: &mut CountingReplyOut) {
                // The fields themselves, which only a sink handed the concrete view can read.
                self.key_len = query.keyexpr.len();
                self.rid = query.rid;
                out.reply(b"typed");
            }
        }
        let view = BorrowedQuery {
            keyexpr: "robot/arm",
            parameters: None,
            attachment: None,
            #[cfg(feature = "storage-profile")]
            source_info: None,
            payload: None,
            #[cfg(feature = "alloc")]
            encoding: None,
            rid: 9,
            is_local: false,
            #[cfg(feature = "storage-profile")]
            qos: crate::sample::QosLevel::DEFAULT,
        };
        let mut out = CountingReplyOut::default();

        let mut typed = Typed { key_len: 0, rid: 0 };
        typed.handle_typed(&view, &mut out);
        assert_eq!((typed.key_len, typed.rid), (9, 9));
        assert_eq!((out.replies, out.last_len), (1, 5), "`typed` went out");

        let mut echo = EchoQuerySink::default();
        echo.handle_typed(&view, &mut out);
        assert_eq!(echo.calls, 1, "the trait-object sink ran once");
        assert_eq!((echo.last_key_len, echo.last_rid), (9, 9));
        assert_eq!((out.replies, out.last_len), (2, 2), "`ok` went out");
    }

    #[test]
    fn default_reply_keyed_falls_back_to_reply() {
        // CountingReplyOut does NOT override reply_keyed, so the trait
        // default must route it to reply() (the responder's bound keyexpr).
        // An impl that predates per-key replies keeps working unchanged.
        // The fallback stages under the bound keyexpr, so it has nothing to
        // refuse: it answers Ok.
        let mut out = CountingReplyOut::default();
        assert_eq!(out.reply_keyed("demo/a", b"value"), Ok(()));
        assert_eq!(out.replies, 1, "default reply_keyed routes to reply()");
        assert_eq!(out.last_len, 5);
    }

    #[test]
    fn reply_out_contract_covers_del_err_and_responder_roundtrip() {
        let mut out = CountingReplyOut::default();
        assert_eq!(out.responder(), None);

        out.with_responder(b"node-7", 3);
        assert_eq!(out.responder(), Some((&b"node-7"[..], 3)));

        out.reply_del();
        out.reply_err(Some(1), Some(&b"text/plain"[..]), b"boom");
        assert_eq!(out.dels, 1);
        assert_eq!(out.errs, 1);
        assert_eq!(out.last_len, 4);

        out.clear_responder();
        assert_eq!(out.responder(), None);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn boxed_query_sink_dispatches_to_captured_handler() {
        use std::string::{String, ToString};
        use std::sync::{Arc, Mutex};
        use std::vec::Vec;

        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = Arc::clone(&seen);
        let mut sink = BoxedQuerySink::new(move |q: &dyn QueryView, out: &mut dyn ReplyOut| {
            seen_cb.lock().unwrap().push(q.keyexpr().to_string());
            out.reply(b"r");
        });

        let mut out = CountingReplyOut::default();
        sink.handle(
            &BorrowedQuery {
                keyexpr: "a/b",
                parameters: None,
                attachment: None,
                source_info: None,
                payload: None,
                encoding: None,
                rid: 1,
                is_local: false,
                qos: crate::sample::QosLevel::DEFAULT,
            },
            &mut out,
        );
        sink.handle(
            &BorrowedQuery {
                keyexpr: "c/d",
                parameters: Some(b"x=2"),
                attachment: Some(b"att"),
                source_info: None,
                payload: None,
                encoding: None,
                rid: 2,
                is_local: false,
                qos: crate::sample::QosLevel::DEFAULT,
            },
            &mut out,
        );

        let got = seen.lock().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], "a/b");
        assert_eq!(got[1], "c/d");
        assert_eq!(out.replies, 2);
    }

    // R3061 -- a view over loose borrowed bytes has nothing to share, and the view that
    // carries a shareable value and attachment answers with them while every other
    // accessor stays the base's. The pair is one test because each half is the other's
    // control: a default that answered `Some`, or a wrapper that dropped a field, fails
    // here. The two buffers are different ones, so an accessor that answered with the
    // other's cannot pass.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_shared_view_adds_the_buffers_and_changes_nothing_else() {
        let value = crate::link::RxBytes::from(b"abc".to_vec());
        let attachment = crate::link::RxBytes::from(b"att".to_vec());
        let base = BorrowedQuery {
            keyexpr: "a/b",
            parameters: Some(b"x=1"),
            attachment: Some(attachment.as_slice()),
            source_info: None,
            payload: Some(value.as_slice()),
            encoding: None,
            rid: 7,
            is_local: true,
            qos: crate::sample::QosLevel::DEFAULT,
        };
        assert!(
            base.payload_shared().is_none() && base.attachment_shared().is_none(),
            "loose borrowed bytes hold nothing shareable"
        );

        let view = SharedQuery {
            base: BorrowedQuery { ..base },
            value: Some(&value),
            attachment: Some(&attachment),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let shared = view.payload_shared().expect("the view carries the buffer");
        assert_eq!(shared.as_slice().as_ptr(), value.as_slice().as_ptr());
        let shared = view
            .attachment_shared()
            .expect("the view carries the attachment");
        assert_eq!(shared.as_slice().as_ptr(), attachment.as_slice().as_ptr());
        assert_eq!(view.payload(), Some(&b"abc"[..]));
        assert_eq!(view.keyexpr(), "a/b");
        assert_eq!(view.parameters(), Some(&b"x=1"[..]));
        assert_eq!(view.attachment(), Some(&b"att"[..]));
        assert_eq!(view.rid(), 7);
        assert!(view.is_local());
        assert_eq!(view.qos(), crate::sample::QosLevel::DEFAULT);
    }
    #[cfg(feature = "alloc")]
    use alloc::{borrow::ToOwned, string::String, vec::Vec};

    /// What a responder was asked to write, by one answer.
    #[cfg(feature = "alloc")]
    #[derive(Default, Debug, PartialEq)]
    struct Written {
        put: Option<(String, Vec<u8>, Option<Vec<u8>>)>,
        del: Option<(String, Option<Vec<u8>>)>,
        err: Option<WrittenErr>,
        responder: Option<(Vec<u8>, u32)>,
    }

    /// An Err a responder was asked to write: its content type, its schema and its payload.
    #[cfg(feature = "alloc")]
    #[derive(Debug, PartialEq)]
    struct WrittenErr {
        encoding_id: Option<u32>,
        schema: Option<Vec<u8>>,
        payload: Vec<u8>,
    }

    #[cfg(feature = "alloc")]
    impl ReplyOut for Written {
        fn reply(&mut self, _payload: &[u8]) {}
        fn reply_del(&mut self) {}
        fn reply_err(&mut self, encoding_id: Option<u32>, schema: Option<&[u8]>, payload: &[u8]) {
            self.err = Some(WrittenErr {
                encoding_id,
                schema: schema.map(<[u8]>::to_vec),
                payload: payload.to_vec(),
            });
        }
        fn with_responder(&mut self, zid: &[u8], eid: u32) {
            self.responder = Some((zid.to_vec(), eid));
        }
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
        fn reply_keyed_meta(
            &mut self,
            keyexpr: &str,
            payload: &[u8],
            meta: ReplyMeta<'_>,
        ) -> Result<(), ReplyError> {
            self.put = Some((
                keyexpr.to_owned(),
                payload.to_vec(),
                meta.attachment.map(<[u8]>::to_vec),
            ));
            Ok(())
        }
        fn reply_keyed_del_meta(
            &mut self,
            keyexpr: &str,
            meta: ReplyMeta<'_>,
        ) -> Result<(), ReplyError> {
            self.del = Some((keyexpr.to_owned(), meta.attachment.map(<[u8]>::to_vec)));
            Ok(())
        }
    }

    /// Each kind of answer reaches the responder's method of its kind and no other: a Put with its
    /// key, payload and attachment, a Del with its key and no payload, an Err with its encoding's
    /// content type unpacked from the packed word and its schema; the stated responder is set
    /// before the reply. Turned red by an Err written with the packed word (`packed_id` not
    /// shifted in `QueryAnswer::write_to`), a kind sent to another's method, or a responder
    /// identity dropped.
    #[cfg(feature = "alloc")]
    #[test]
    fn one_body_writes_each_kind_of_answer() {
        let meta = ReplyMeta::new().with_attachment(Some(b"att"));
        let mut put = Written::default();
        QueryAnswer::put("demo/a", b"v", meta)
            .with_responder(b"zid", 7)
            .write_to(&mut put)
            .expect("staged");
        assert_eq!(
            put,
            Written {
                put: Some(("demo/a".to_owned(), b"v".to_vec(), Some(b"att".to_vec()))),
                responder: Some((b"zid".to_vec(), 7)),
                ..Written::default()
            }
        );

        let mut del = Written::default();
        QueryAnswer::del("demo/b", ReplyMeta::new())
            .write_to(&mut del)
            .expect("staged");
        assert_eq!(
            del,
            Written {
                del: Some(("demo/b".to_owned(), None)),
                ..Written::default()
            }
        );

        // Content type 5 with a schema: the packed word is `(5 << 1) | 1`.
        let encoding = crate::sample::EncodingRef {
            packed_id: (5 << 1) | 1,
            schema: Some(b"s"),
        };
        let mut err = Written::default();
        QueryAnswer::err(b"broken", ReplyMeta::new().with_encoding(Some(encoding)))
            .write_to(&mut err)
            .expect("an Err is always written");
        assert_eq!(
            err,
            Written {
                err: Some(WrittenErr {
                    encoding_id: Some(5),
                    schema: Some(b"s".to_vec()),
                    payload: b"broken".to_vec(),
                }),
                ..Written::default()
            }
        );
        assert_eq!(
            QueryAnswer::err(b"x", ReplyMeta::new()).kind(),
            crate::reply_sink::ReplyKind::Err
        );
    }
}

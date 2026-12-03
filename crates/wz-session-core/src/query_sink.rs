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
        }
    }
}

/// The body of an answer, borrowed: what [`AnswerParts::body`] carries and what a staged reply
/// holds ([`crate::reply_stage::PartsKind`]). `#[non_exhaustive]`: whether a buffer of shared
/// memory is a body is a feature of the build, so a match outside this crate names a wildcard.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub enum PartsBody<'a> {
    /// A Put with these payload bytes.
    Put(&'a [u8]),
    /// A Del: no payload.
    Del,
    /// A Put whose payload is a buffer of shared memory, staged as the handle and
    /// not as a copy of its bytes.
    #[cfg(feature = "transport-shm")]
    Shared(&'a crate::extshm::ShmSendHandle),
}

impl<'a> PartsBody<'a> {
    /// The payload's bytes: a Put's, or those of its buffer of shared memory; `None` for a Del.
    pub fn bytes(&self) -> Option<&'a [u8]> {
        match *self {
            Self::Put(payload) => Some(payload),
            Self::Del => None,
            #[cfg(feature = "transport-shm")]
            Self::Shared(shared) => Some(shared.bytes()),
        }
    }
}

/// One answer to a query, every field borrowed: what [`ReplyOut::send`] stages, as zenoh-pico's
/// `_z_send_reply` takes one reply whole.
///
/// A field that is `None` omits its wire arm. Each kind of answer a queryable gives has a
/// constructor, named by what it carries; the metadata fields are those of the session machinery
/// (`storage-profile`), so a build without it carries the key, the body and the attachment.
/// `#[non_exhaustive]`: a caller builds one through a constructor, so a field added later breaks
/// no caller.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct AnswerParts<'a> {
    /// The key the answer is stamped with. `None` is the query's own, which needs no admission;
    /// a key of the answerer's must intersect the query's unless the query carried `_anyke`
    /// (the `reply ⊆ query` contract both references enforce), or it is refused with
    /// [`ReplyError::KeyExprNotMatch`] and nothing is staged.
    pub key: Option<&'a str>,
    /// The Put payload, the Del, or a buffer of shared memory.
    pub body: PartsBody<'a>,
    /// Whether the responder's clock stamps the answer when it carries no timestamp of its own
    /// (the `reply-auto-timestamp` policy). True for the plain answers; an answer that names its
    /// metadata (an introspection reply, a reply a recovering subscriber orders by its own
    /// metadata) is sent as named.
    pub auto_stamp: bool,
    /// An opaque side-band, the inner body's attachment ext.
    pub attachment: Option<&'a [u8]>,
    /// The value's encoding, the inner `MsgPut` E-flag. Put-only on the wire: a Del body
    /// declares no encoding.
    #[cfg(feature = "storage-profile")]
    pub encoding: Option<crate::reply_stage::EncodingParts<'a>>,
    /// The value's timestamp, the inner T-flag, on either arm.
    #[cfg(feature = "storage-profile")]
    pub timestamp: Option<crate::reply_stage::TimestampParts<'a>>,
    /// The sample's `(zid, eid, sn)`, the inner body's source info ext, on either arm.
    #[cfg(feature = "storage-profile")]
    pub source_info: Option<&'a crate::sample::SourceInfo>,
    /// A QoS of this answer's own, which overrides the query's; `None` inherits it.
    #[cfg(feature = "storage-profile")]
    pub qos: Option<crate::sample::QosLevel>,
}

impl<'a> AnswerParts<'a> {
    /// The answer with `body` under `key` and no metadata.
    const fn bare(key: Option<&'a str>, body: PartsBody<'a>, auto_stamp: bool) -> Self {
        Self {
            key,
            body,
            auto_stamp,
            attachment: None,
            #[cfg(feature = "storage-profile")]
            encoding: None,
            #[cfg(feature = "storage-profile")]
            timestamp: None,
            #[cfg(feature = "storage-profile")]
            source_info: None,
            #[cfg(feature = "storage-profile")]
            qos: None,
        }
    }

    /// A Put of `payload` under the query's own key.
    pub const fn put(payload: &'a [u8]) -> Self {
        Self::bare(None, PartsBody::Put(payload), true)
    }

    /// A Del under the query's own key.
    pub const fn del() -> Self {
        Self::bare(None, PartsBody::Del, true)
    }

    /// A Put of `payload` under the concrete `key`: what a queryable answering a wildcard query
    /// gives for each key it holds, as zenoh's storage does per matching key.
    pub const fn keyed(key: &'a str, payload: &'a [u8]) -> Self {
        Self::bare(Some(key), PartsBody::Put(payload), true)
    }

    /// A Del under the concrete `key`: the retraction of one key in answer to a wildcard query.
    pub const fn keyed_del(key: &'a str) -> Self {
        Self::bare(Some(key), PartsBody::Del, true)
    }

    /// A Put under `key` typed by the encoding `packed_id` and `schema`, given as the parts a
    /// replier holds without an owned hint. A build without the session machinery carries no
    /// encoding and sends the Put alone.
    pub fn keyed_encoded_parts(
        key: &'a str,
        payload: &'a [u8],
        packed_id: u32,
        schema: Option<&'a str>,
    ) -> Self {
        #[cfg(feature = "storage-profile")]
        {
            Self::keyed_encoded(
                key,
                payload,
                Some(crate::reply_stage::EncodingParts {
                    packed_id,
                    schema: schema.map(str::as_bytes),
                }),
            )
        }
        #[cfg(not(feature = "storage-profile"))]
        {
            let _ = (packed_id, schema);
            Self::bare(Some(key), PartsBody::Put(payload), false)
        }
    }

    /// A Put under `key` typed by `encoding` and carrying no timestamp: a content-typed
    /// introspection reply, as zenoh's admin space answers `application/json` unversioned.
    #[cfg(feature = "storage-profile")]
    pub const fn keyed_encoded(
        key: &'a str,
        payload: &'a [u8],
        encoding: Option<crate::reply_stage::EncodingParts<'a>>,
    ) -> Self {
        Self {
            encoding,
            ..Self::bare(Some(key), PartsBody::Put(payload), false)
        }
    }

    /// A Put under `key` carrying the value's `encoding` and `timestamp`: a stored version
    /// answered as it was stored, as zenoh's storage replies
    /// `q.reply(key, payload).encoding(..).timestamp(..)`.
    #[cfg(feature = "storage-profile")]
    pub const fn keyed_stamped(
        key: &'a str,
        payload: &'a [u8],
        encoding: Option<crate::reply_stage::EncodingParts<'a>>,
        timestamp: crate::reply_stage::TimestampParts<'a>,
    ) -> Self {
        Self {
            encoding,
            timestamp: Some(timestamp),
            ..Self::bare(Some(key), PartsBody::Put(payload), false)
        }
    }

    /// A Put under `key` carrying `attachment` and the value's `encoding`: a storage aligner's
    /// answer, whose own record rides the attachment. A metadata-only answer has an empty
    /// `payload`.
    #[cfg(feature = "storage-profile")]
    pub const fn keyed_attached(
        key: &'a str,
        payload: &'a [u8],
        encoding: Option<crate::reply_stage::EncodingParts<'a>>,
        attachment: &'a [u8],
    ) -> Self {
        Self {
            encoding,
            attachment: Some(attachment),
            ..Self::bare(Some(key), PartsBody::Put(payload), false)
        }
    }

    /// A Put under `key` carrying the value's `encoding`, `timestamp` and the sample's
    /// `source_info`: a recovery reply, which the subscriber re-keys and reorders by the source.
    #[cfg(feature = "storage-profile")]
    pub const fn keyed_sourced(
        key: &'a str,
        payload: &'a [u8],
        encoding: Option<crate::reply_stage::EncodingParts<'a>>,
        timestamp: crate::reply_stage::TimestampParts<'a>,
        source_info: Option<&'a crate::sample::SourceInfo>,
    ) -> Self {
        Self {
            encoding,
            timestamp: Some(timestamp),
            source_info,
            ..Self::bare(Some(key), PartsBody::Put(payload), false)
        }
    }

    /// A Del under the query's own key carrying the sample's `source_info` and no timestamp.
    #[cfg(feature = "storage-profile")]
    pub const fn del_sourced(source_info: Option<&'a crate::sample::SourceInfo>) -> Self {
        Self {
            source_info,
            ..Self::bare(None, PartsBody::Del, false)
        }
    }

    /// A Del under `key` carrying the sample's `timestamp` and `source_info`: a recovery reply
    /// of a cached delete, which replayed as a Put would bring the key back.
    #[cfg(feature = "storage-profile")]
    pub const fn keyed_del_sourced(
        key: &'a str,
        timestamp: crate::reply_stage::TimestampParts<'a>,
        source_info: Option<&'a crate::sample::SourceInfo>,
    ) -> Self {
        Self {
            timestamp: Some(timestamp),
            source_info,
            ..Self::bare(Some(key), PartsBody::Del, false)
        }
    }

    /// A Put under `key` carrying whatever `meta` holds: its encoding, timestamp, source info,
    /// attachment and QoS, and the payload as the buffer of shared memory `meta` names, when it
    /// names one.
    #[cfg(feature = "alloc")]
    pub fn keyed_meta(key: &'a str, payload: &'a [u8], meta: ReplyMeta<'a>) -> Self {
        // A payload that is a buffer of shared memory is staged as the buffer: the copy of its
        // bytes is what the descriptor exists to avoid.
        #[cfg(feature = "transport-shm")]
        let body = match meta.shared {
            Some(shared) => PartsBody::Shared(shared),
            None => PartsBody::Put(payload),
        };
        #[cfg(not(feature = "transport-shm"))]
        let body = PartsBody::Put(payload);
        Self {
            encoding: meta.encoding,
            timestamp: meta.timestamp.map(crate::reply_stage::TimestampParts::of),
            source_info: meta.source_info,
            attachment: meta.attachment,
            qos: meta.qos,
            ..Self::bare(Some(key), body, false)
        }
    }

    /// A Del under `key` carrying what of `meta` a Del body holds: its timestamp, source info,
    /// attachment and QoS. The encoding is not staged, as a Del body declares none (zenoh-pico's
    /// `_z_push_body_encode` reads it only for a Put); zenoh's `Del` declares the attachment.
    #[cfg(feature = "alloc")]
    pub fn keyed_del_meta(key: &'a str, meta: ReplyMeta<'a>) -> Self {
        Self {
            timestamp: meta.timestamp.map(crate::reply_stage::TimestampParts::of),
            source_info: meta.source_info,
            attachment: meta.attachment,
            qos: meta.qos,
            ..Self::bare(Some(key), PartsBody::Del, false)
        }
    }
}

/// One Err answer to a query, borrowed: what [`ReplyOut::send_err`] stages, as zenoh-pico's
/// `_z_send_reply_err` takes one. It is staged under the query's own key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrParts<'a> {
    /// The error body's encoding id and schema, if it names one.
    pub encoding: Option<(u32, Option<&'a [u8]>)>,
    /// The error payload.
    pub payload: &'a [u8],
}

impl<'a> ErrParts<'a> {
    /// An error of `payload`, typed by `encoding_id` and `schema` when it names an id; a schema
    /// without an id names nothing.
    pub fn new(encoding_id: Option<u32>, schema: Option<&'a [u8]>, payload: &'a [u8]) -> Self {
        Self {
            encoding: encoding_id.map(|id| (id, schema)),
            payload,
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
/// An answer is staged by [`Self::send`] and an Err answer by [`Self::send_err`], each taking
/// the answer whole as zenoh-pico's `_z_send_reply` and `_z_send_reply_err` do;
/// `with_responder` / `clear_responder` set the responder identity stamped onto every
/// subsequent answer, and [`Self::responder`] reads it back. [`Self::send_err`] stays in the
/// contract unconditionally; a build without the Err-reply feature stages nothing for it.
///
/// The `reply*` methods are the answers' former shapes, each `send` of its constructor of
/// [`AnswerParts`]; an implementation writes `send` and `send_err` and none of them.
pub trait ReplyOut {
    /// Stage the answer `parts` describe. Refused, with nothing staged, when its key is outside
    /// the query's ([`ReplyError::KeyExprNotMatch`]), when the session cannot hold it
    /// ([`ReplyError::PayloadTooLarge`], [`ReplyError::StagingFull`], counted where the
    /// session counts them).
    fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError>;
    /// Stage the Err answer `parts` describe, under the query's own key. Refused as
    /// [`Self::send`] is for room.
    fn send_err(&mut self, parts: ErrParts<'_>) -> Result<(), ReplyError>;
    /// [`Self::send`] of [`AnswerParts::put`], a refusal dropped (the session counts it).
    fn reply(&mut self, payload: &[u8]) {
        let _ = self.send(AnswerParts::put(payload));
    }
    /// [`Self::send`] of [`AnswerParts::put`].
    fn try_reply(&mut self, payload: &[u8]) -> Result<(), ReplyError> {
        self.send(AnswerParts::put(payload))
    }
    /// [`Self::send`] of [`AnswerParts::del`].
    fn try_reply_del(&mut self) -> Result<(), ReplyError> {
        self.send(AnswerParts::del())
    }
    /// [`Self::send`] of [`AnswerParts::keyed`].
    fn reply_keyed(&mut self, keyexpr: &str, payload: &[u8]) -> Result<(), ReplyError> {
        self.send(AnswerParts::keyed(keyexpr, payload))
    }
    /// [`Self::send`] of [`AnswerParts::keyed_stamped`], the encoding and the timestamp read off
    /// their owned hints.
    #[cfg(feature = "alloc")]
    fn reply_keyed_stamped(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        encoding: Option<&crate::sample::EncodingHint>,
        timestamp: &crate::sample::TimestampHint,
    ) -> Result<(), ReplyError> {
        self.send(AnswerParts::keyed_stamped(
            keyexpr,
            payload,
            encoding.map(crate::reply_stage::EncodingParts::of),
            crate::reply_stage::TimestampParts::of(timestamp),
        ))
    }
    /// [`Self::send`] of [`AnswerParts::keyed_encoded`], the encoding read off its owned hint.
    #[cfg(feature = "alloc")]
    fn reply_keyed_encoded(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        encoding: Option<&crate::sample::EncodingHint>,
    ) -> Result<(), ReplyError> {
        self.send(AnswerParts::keyed_encoded(
            keyexpr,
            payload,
            encoding.map(crate::reply_stage::EncodingParts::of),
        ))
    }
    /// [`Self::send`] of [`AnswerParts::keyed_encoded_parts`].
    fn reply_keyed_encoded_parts(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        packed_id: u32,
        schema: Option<&str>,
    ) -> Result<(), ReplyError> {
        self.send(AnswerParts::keyed_encoded_parts(
            keyexpr, payload, packed_id, schema,
        ))
    }
    /// [`Self::send`] of [`AnswerParts::keyed_attached`], the encoding read off its owned hint.
    #[cfg(feature = "alloc")]
    fn reply_keyed_attached(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        encoding: Option<&crate::sample::EncodingHint>,
        attachment: &[u8],
    ) -> Result<(), ReplyError> {
        self.send(AnswerParts::keyed_attached(
            keyexpr,
            payload,
            encoding.map(crate::reply_stage::EncodingParts::of),
            attachment,
        ))
    }
    /// [`Self::send`] of [`AnswerParts::keyed_sourced`], the encoding and the timestamp read off
    /// their owned hints.
    #[cfg(feature = "alloc")]
    fn reply_keyed_sourced(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        encoding: Option<&crate::sample::EncodingHint>,
        timestamp: &crate::sample::TimestampHint,
        source_info: Option<&crate::sample::SourceInfo>,
    ) -> Result<(), ReplyError> {
        self.send(AnswerParts::keyed_sourced(
            keyexpr,
            payload,
            encoding.map(crate::reply_stage::EncodingParts::of),
            crate::reply_stage::TimestampParts::of(timestamp),
            source_info,
        ))
    }
    /// [`Self::send`] of [`AnswerParts::del_sourced`], a refusal dropped.
    #[cfg(feature = "alloc")]
    fn reply_del_sourced(&mut self, source_info: Option<&crate::sample::SourceInfo>) {
        let _ = self.send(AnswerParts::del_sourced(source_info));
    }
    /// [`Self::send`] of [`AnswerParts::keyed_del_sourced`], the timestamp read off its owned
    /// hint.
    #[cfg(feature = "alloc")]
    fn reply_keyed_del_sourced(
        &mut self,
        keyexpr: &str,
        timestamp: &crate::sample::TimestampHint,
        source_info: Option<&crate::sample::SourceInfo>,
    ) -> Result<(), ReplyError> {
        self.send(AnswerParts::keyed_del_sourced(
            keyexpr,
            crate::reply_stage::TimestampParts::of(timestamp),
            source_info,
        ))
    }
    /// [`Self::send`] of [`AnswerParts::keyed_meta`].
    #[cfg(feature = "alloc")]
    fn reply_keyed_meta(
        &mut self,
        keyexpr: &str,
        payload: &[u8],
        meta: ReplyMeta<'_>,
    ) -> Result<(), ReplyError> {
        self.send(AnswerParts::keyed_meta(keyexpr, payload, meta))
    }
    /// [`Self::send`] of [`AnswerParts::keyed_del_meta`].
    #[cfg(feature = "alloc")]
    fn reply_keyed_del_meta(
        &mut self,
        keyexpr: &str,
        meta: ReplyMeta<'_>,
    ) -> Result<(), ReplyError> {
        self.send(AnswerParts::keyed_del_meta(keyexpr, meta))
    }
    /// [`Self::send`] of [`AnswerParts::del`], a refusal dropped.
    fn reply_del(&mut self) {
        let _ = self.send(AnswerParts::del());
    }
    /// [`Self::send`] of [`AnswerParts::keyed_del`].
    fn reply_keyed_del(&mut self, keyexpr: &str) -> Result<(), ReplyError> {
        self.send(AnswerParts::keyed_del(keyexpr))
    }
    /// [`Self::send_err`] of [`ErrParts::new`], a refusal dropped.
    fn reply_err(&mut self, encoding_id: Option<u32>, schema: Option<&[u8]>, payload: &[u8]) {
        let _ = self.send_err(ErrParts::new(encoding_id, schema, payload));
    }
    /// Attach a responder identity (`zid` + entity id) to every
    /// subsequent answer.
    fn with_responder(&mut self, zid: &[u8], eid: u32);
    /// Give every subsequent answer the timestamp stack `stack` (extension `0x7` of its
    /// Response): the stack of the query this answers and the interception of the node that
    /// replies. A sink that carries none ignores it, which is the default.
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
        last_key_len: Option<usize>,
        zid_buf: [u8; 16],
        zid_len: usize,
        eid: u32,
        responder_set: bool,
    }

    impl ReplyOut for CountingReplyOut {
        fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
            match parts.body.bytes() {
                Some(payload) => {
                    self.replies += 1;
                    self.last_len = payload.len();
                }
                None => self.dels += 1,
            }
            self.last_key_len = parts.key.map(str::len);
            Ok(())
        }
        fn send_err(&mut self, parts: ErrParts<'_>) -> Result<(), ReplyError> {
            self.errs += 1;
            self.last_len = parts.payload.len();
            Ok(())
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

    /// A former shape reaches an implementation that writes only `send` as the answer it named,
    /// key included.
    #[test]
    fn a_keyed_answer_reaches_a_sink_that_writes_only_send_with_its_key() {
        let mut out = CountingReplyOut::default();
        assert_eq!(out.reply_keyed("demo/a", b"value"), Ok(()));
        assert_eq!(
            (out.replies, out.last_len, out.last_key_len),
            (1, 5, Some(6))
        );
        out.reply(b"ab");
        assert_eq!(
            (out.replies, out.last_len, out.last_key_len),
            (2, 2, None),
            "a plain answer is under the query's own key"
        );
        assert_eq!(out.reply_keyed_del("demo/b"), Ok(()));
        assert_eq!((out.dels, out.last_key_len), (1, Some(6)));
    }

    /// Each plain answer is its constructor's key and body, and asks the responder's clock for a
    /// stamp; an answer that names its encoding does not.
    #[test]
    fn each_plain_answer_is_its_key_and_body_and_asks_for_a_stamp() {
        fn seen<'a>(parts: AnswerParts<'a>) -> (Option<&'a str>, Option<&'a [u8]>, bool) {
            (parts.key, parts.body.bytes(), parts.auto_stamp)
        }
        assert_eq!(seen(AnswerParts::put(b"v")), (None, Some(&b"v"[..]), true));
        assert_eq!(seen(AnswerParts::del()), (None, None, true));
        assert_eq!(
            seen(AnswerParts::keyed("k/a", b"v")),
            (Some("k/a"), Some(&b"v"[..]), true)
        );
        assert_eq!(
            seen(AnswerParts::keyed_del("k/a")),
            (Some("k/a"), None, true)
        );
        assert_eq!(
            seen(AnswerParts::keyed_encoded_parts("k/a", b"v", 7, None)),
            (Some("k/a"), Some(&b"v"[..]), false)
        );
    }

    /// Each answer that names metadata carries what its constructor names and nothing else, and
    /// none asks for a stamp or overrides the query's QoS.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn an_answer_carries_the_metadata_its_constructor_names_and_no_other() {
        use crate::reply_stage::{EncodingParts, TimestampParts};
        type Meta<'a> = (
            Option<EncodingParts<'a>>,
            Option<TimestampParts<'a>>,
            Option<(u32, u32)>,
            Option<&'a [u8]>,
        );
        fn meta<'a>(parts: &AnswerParts<'a>) -> Meta<'a> {
            assert!(
                !parts.auto_stamp,
                "an answer that names metadata is sent as named"
            );
            assert_eq!(parts.qos, None, "only a meta answer overrides the QoS");
            (
                parts.encoding,
                parts.timestamp,
                parts.source_info.map(|si| (si.eid, si.sn)),
                parts.attachment,
            )
        }
        let enc = EncodingParts {
            packed_id: 9,
            schema: Some(b"s"),
        };
        let ts = TimestampParts {
            time: 5,
            zid: &[1, 2],
        };
        let si = crate::sample::SourceInfo::of_padded([3; 16], 4, 6);
        assert_eq!(
            meta(&AnswerParts::keyed_encoded_parts("k", b"v", 9, Some("s"))),
            (Some(enc), None, None, None)
        );
        assert_eq!(
            meta(&AnswerParts::keyed_encoded("k", b"v", Some(enc))),
            (Some(enc), None, None, None)
        );
        assert_eq!(
            meta(&AnswerParts::keyed_stamped("k", b"v", Some(enc), ts)),
            (Some(enc), Some(ts), None, None)
        );
        assert_eq!(
            meta(&AnswerParts::keyed_attached("k", b"v", None, b"a")),
            (None, None, None, Some(&b"a"[..]))
        );
        assert_eq!(
            meta(&AnswerParts::keyed_sourced("k", b"v", None, ts, Some(&si))),
            (None, Some(ts), Some((4, 6)), None)
        );
        assert_eq!(
            meta(&AnswerParts::del_sourced(Some(&si))),
            (None, None, Some((4, 6)), None)
        );
        assert_eq!(
            meta(&AnswerParts::keyed_del_sourced("k", ts, Some(&si))),
            (None, Some(ts), Some((4, 6)), None)
        );
        assert!(matches!(
            AnswerParts::keyed_del_sourced("k", ts, None).body,
            PartsBody::Del
        ));
    }

    /// A meta answer carries every field its metadata holds, its QoS included; the Del of the same
    /// metadata drops only the encoding, which a Del body declares none of.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_meta_answer_carries_its_metadata_and_its_del_drops_only_the_encoding() {
        use crate::reply_stage::TimestampParts;
        let enc = crate::sample::EncodingRef {
            packed_id: 9,
            schema: None,
        };
        let ts = crate::sample::TimestampHint::new(5, &[1, 2]).expect("a short id");
        let qos = crate::sample::QosLevel::DEFAULT.with_express(true);
        let meta = ReplyMeta::new()
            .with_encoding(Some(enc))
            .with_timestamp(Some(&ts))
            .with_attachment(Some(b"a"))
            .with_qos(Some(qos));
        let stamp = Some(TimestampParts {
            time: 5,
            zid: &[1, 2],
        });
        let put = AnswerParts::keyed_meta("k", b"v", meta);
        assert!(matches!(put.body, PartsBody::Put(b"v")));
        assert_eq!(
            (
                put.key,
                put.encoding,
                put.timestamp,
                put.attachment,
                put.qos
            ),
            (Some("k"), Some(enc), stamp, Some(&b"a"[..]), Some(qos))
        );
        let del = AnswerParts::keyed_del_meta("k", meta);
        assert!(matches!(del.body, PartsBody::Del));
        assert_eq!(
            (
                del.key,
                del.encoding,
                del.timestamp,
                del.attachment,
                del.qos
            ),
            (Some("k"), None, stamp, Some(&b"a"[..]), Some(qos))
        );
        assert!(!put.auto_stamp && !del.auto_stamp);
    }

    /// An Err names an encoding only with its id, and reaches a sink that writes `send_err`.
    #[test]
    fn an_err_names_an_encoding_only_with_its_id() {
        assert_eq!(
            ErrParts::new(Some(3), Some(b"s"), b"e").encoding,
            Some((3, Some(&b"s"[..])))
        );
        assert_eq!(ErrParts::new(None, Some(b"s"), b"e").encoding, None);
        let mut out = CountingReplyOut::default();
        assert_eq!(out.send_err(ErrParts::new(None, None, b"boom")), Ok(()));
        assert_eq!((out.errs, out.last_len), (1, 4));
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
}

// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Query-dispatch seam: the inbound query as one record ([`QueryRef`]), the answer out
//! ([`ReplyOut`]), the [`QuerySink`] trait a queryable registry dispatches through and the
//! `alloc`-only `BoxedQuerySink` closure adapter.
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
//!   no heap. wz provides only the traits + the AP adapter; the no-heap sink
//!   is the consumer's (generated or hand-written) type.
//!
//! **A record in, a contract out.** A queryable handler reads the inbound query as a
//! [`QueryRef`], one `Copy` record of borrowed fields as zenoh-pico hands `_z_query_t`, and
//! writes zero or more replies through the injected [`ReplyOut`]. The record is lent for the
//! call (`&QueryRef<'_>`), so dispatch stays heap-free and copy-free; every producer of a query
//! (the wire dispatch, a session's own get, a held query, a C door) builds the record, and no
//! handler depends on `wz_codecs::query::Query` or on how its replies are written.
//!
//! **The typed form.** The queryable registry calls its sinks through
//! [`QuerySinkOf`], which names the output as the type the dispatch holds it in. A registry of
//! one closed sink type (the fixed-memory profile's) then calls it with no vtable between them,
//! and an image links only the output methods its sink calls. Every [`QuerySink`] is a
//! [`QuerySinkOf`] for any output, handed it as the trait object above, so a boxed closure is
//! dispatched by the same registry and sees the same contract.

#[cfg(feature = "alloc")]
use alloc::boxed::Box;

/// A query a session answers, named as its engine names the query's row: plain values, copied
/// freely and dropped with nothing to let go of. A queryable's callback is handed the row of the
/// query it answers beside the query ([`crate::callbacks::QueryableCallback`]); a reply names it,
/// and so does a program that keeps the query past the callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryRow {
    /// What the engine knows the query by beside its request id: the cooperative engine's
    /// generation of the link the query came in on.
    pub generation: u64,
    /// The query's request id.
    pub rid: crate::wire_id::RequestId,
}

/// The generations no kept query's row has: an engine names the queries its callbacks answer with
/// them, so a row a callback was handed is never read as a keep's (`held_slab`).
pub const CALL_ROWS: u64 = 1 << 63;

/// A query a queryable is handed, as one value: zenoh-pico's `_z_query_t`
/// (`vendor/zenoh-pico/include/zenoh-pico/net/query.h` @ `typedef struct _z_query_t {`).
///
/// Every field borrows from the producer's frame for the call; a handler that keeps a piece past
/// the call copies it, or takes a reference to the storage `payload_shared` and
/// `attachment_shared` name. The value, the attachment, the parameters and the source info are
/// what the dispatcher projected under their atoms' features: a build without one never fills
/// that field on the wire path, while a producer that holds a value by its own caller's hand
/// fills what it holds.
#[derive(Clone, Copy)]
pub struct QueryRef<'a> {
    /// The id of the request, what every reply to the query echoes.
    pub rid: crate::wire_id::RequestId,
    /// The key the query asks, resolved (never empty: a key that cannot be resolved drops the
    /// dispatch before a handler is reached).
    pub keyexpr: &'a str,
    /// The parameters, the query string after the key.
    pub parameters: Option<&'a [u8]>,
    /// The value the querier attached (the Request's value extension, zenoh-pico
    /// `z_query_payload`).
    pub payload: Option<&'a [u8]>,
    /// The encoding of `payload`, as its packed id and its schema's bytes, read where they lie.
    pub encoding: Option<(u32, Option<&'a [u8]>)>,
    /// The attachment.
    pub attachment: Option<&'a [u8]>,
    /// The source the querier claims, `(zid, eid, sn)`; it proves nothing (see `requester`).
    #[cfg(feature = "storage-profile")]
    pub source_info: Option<crate::sample::SourceRef<'a>>,
    /// The quality of service the query arrived with (its Request's `ext_qos`, or the
    /// requester's options for a local query): what every reply to it starts from, as
    /// upstream's reply builders read `query.inner.qos`
    /// (`zenoh/src/api/builders/reply.rs` @ `qos: query.inner.qos.into(),`).
    #[cfg(feature = "storage-profile")]
    pub qos: crate::sample::QosLevel,
    /// Whether this session asked the query, so a reply goes back to it and not onto a link:
    /// zenoh-pico's `_is_local`.
    pub is_local: bool,
    /// The zid the key of the link the query arrived on proved, when it proved one (decision
    /// D12 of `docs/session-lifecycle-intent.md`): the commander a lifecycle verb asked in band
    /// is judged by. `None` says only that no link key proved a zid.
    pub requester: Option<[u8; 16]>,
    /// The storage `payload` lies in, when a keeper may take a second reference to it instead of
    /// a copy: a chunk of shared memory, or the range of a frame the link lent (a caller that
    /// needs to know which asks `RxBytes::is_shared_memory`).
    #[cfg(feature = "alloc")]
    pub payload_shared: Option<&'a crate::link::RxBytes>,
    /// The storage `attachment` lies in, as `payload_shared`.
    #[cfg(feature = "alloc")]
    pub attachment_shared: Option<&'a crate::link::RxBytes>,
    /// The timestamp stack the query carried (its Request's extension `0x7`, or the stack of a
    /// session-local query), when it was instrumented.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<&'a crate::ts_stack::TsStack>,
    /// The node at the far end of the link the query came over, as the link's handshake named it,
    /// when the engine that read the query states it: none for a query of this session's own.
    /// Neither the querier the query names (`source_info`) nor the zid a link's key proved
    /// (`requester`).
    #[cfg(feature = "link-peer")]
    pub link_peer: Option<crate::session_zid::SessionZid>,
}

/// A query a queryable's callback is handed before its record is made: the callback makes the
/// record where it reads it, so a callback that builds a value of its own for its program holds no
/// record of the query under the program's call.
pub trait ShownQuery {
    /// The query as one record.
    fn shown(&self) -> QueryRef<'_>;
}

impl ShownQuery for QueryRef<'_> {
    #[inline(always)]
    fn shown(&self) -> QueryRef<'_> {
        *self
    }
}

impl QueryRef<'_> {
    /// The node at the far end of the link the query came over, as its engine states it: none
    /// where it states none, and in a build whose queries carry none (`link-peer`). For a keeper
    /// of queries, which is built whether they carry one or not.
    pub const fn stated_link_peer(&self) -> Option<crate::session_zid::SessionZid> {
        #[cfg(feature = "link-peer")]
        {
            self.link_peer
        }
        #[cfg(not(feature = "link-peer"))]
        {
            None
        }
    }

    /// The same query as one that came over the link of `peer`, as [`Self::stated_link_peer`]
    /// answered it: unchanged in a build whose queries carry none.
    pub const fn stating_link_peer(self, peer: Option<crate::session_zid::SessionZid>) -> Self {
        #[cfg(feature = "link-peer")]
        {
            Self {
                link_peer: peer,
                ..self
            }
        }
        #[cfg(not(feature = "link-peer"))]
        {
            let _ = peer;
            self
        }
    }
}

#[cfg(feature = "storage-profile")]
impl<'a> QueryRef<'a> {
    /// The query `rid` under `keyexpr`, arrived at `qos`, carrying nothing else: no value,
    /// parameters, attachment or source, asked over a link that proved nobody. The QoS is named
    /// because none is a safe default: `QosLevel::DEFAULT` marks a reply droppable.
    pub const fn new(
        rid: crate::wire_id::RequestId,
        keyexpr: &'a str,
        qos: crate::sample::QosLevel,
    ) -> Self {
        Self {
            rid,
            keyexpr,
            parameters: None,
            payload: None,
            encoding: None,
            attachment: None,
            source_info: None,
            qos,
            is_local: false,
            requester: None,
            #[cfg(feature = "alloc")]
            payload_shared: None,
            #[cfg(feature = "alloc")]
            attachment_shared: None,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "link-peer")]
            link_peer: None,
        }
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
    pub encoding: Option<crate::reply_stage::ReplyEncoding<'a>>,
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
    pub attachment: Option<crate::byte_run::ReplyRun<'a>>,
    /// R2596 — a PER-REPLY QoS, which OVERRIDES the query's own
    /// ([`QueryRef::qos`], what R2594 made every reply inherit). `None` keeps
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
    /// emitted from; [`AnswerParts::keyed_meta`] stages it as the answer's body.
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
        self.encoding = crate::reply_stage::ReplyEncoding::of_some(encoding);
        self
    }
    /// Set the value encoding whose schema may lie in several slices its holder walks.
    pub fn with_encoding_run(
        mut self,
        encoding: Option<crate::reply_stage::ReplyEncoding<'a>>,
    ) -> Self {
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
        self.attachment = attachment.map(crate::byte_run::ReplyRun::of);
        self
    }
    /// Set the attachment as a run that may lie in several slices its holder walks.
    pub fn with_attachment_run(
        mut self,
        attachment: Option<crate::byte_run::ReplyRun<'a>>,
    ) -> Self {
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
/// An answer under the query's own key, or an Err answer, is never refused for its key, as
/// it always intersects the query's; it is refused only for room.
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
    /// The writer the reply is handed to has no room for it now (a node's one buffer of
    /// admin replies, while another reply is in it). Counted where the writer counts.
    StagingFull,
    /// The query's link did not take the reply: asked for room by a send that may not wait for it (a
    /// reply made by the thread that reads the session's links, which a wait would keep from reading
    /// the very peer whose reads make room), still with none once the reply's wait was spent, or
    /// lost. Nothing was sent, and the query's Final still leaves
    /// where the link stands.
    NoRoom,
    /// The reply's session was closed before a link took it: it is sent to nobody, now or later.
    SessionClosed,
    /// The query the reply names has no route to answer on: no callback of it runs on the calling
    /// thread and no program keeps it, or its row was let go of already.
    NoQuery,
    /// The reply's own bytes cannot be written: a field past what the codec writes, a key that is
    /// none, or a timestamp whose id names no clock, which zenoh-pico cannot write and a zenoh peer
    /// cannot read. Nothing was sent, no Err in its place either (`unwritable-reply`), and the
    /// query's Final still leaves. The same reply made again is refused the same.
    Unwritable,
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
            Self::StagingFull => f.write_str("the writer of the reply has no room for it now"),
            Self::NoRoom => f.write_str("the query's link had no room for the reply"),
            Self::SessionClosed => f.write_str("the reply's session is closed"),
            Self::NoQuery => f.write_str("no callback answers the query and no program keeps it"),
            Self::Unwritable => f.write_str("the reply could not be written"),
        }
    }
}

// An error, so a session that reports a refused reply as an error of its own carries the refusal as
// that error's source, where a program hosted on the session reads it back by its type.
impl core::error::Error for ReplyError {}

/// The body of an answer, borrowed: what [`AnswerParts::body`] carries and what a staged reply
/// is read by (`crate::reply_stage::PartsKind`). `#[non_exhaustive]`: whether a buffer of shared
/// memory is a body is a feature of the build, so a match outside this crate names a wildcard.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub enum PartsBody<'a> {
    /// A Put with this payload, in one slice or walked where its responder keeps it: a sample
    /// kept as a chain of fixed chunks is answered out of its chunks.
    Put(crate::byte_run::ReplyRun<'a>),
    /// A Del: no payload.
    Del,
    /// A Put whose payload is a buffer of shared memory, staged as the handle and
    /// not as a copy of its bytes.
    #[cfg(feature = "transport-shm")]
    Shared(&'a crate::extshm::ShmSendHandle),
}

impl<'a> PartsBody<'a> {
    /// The payload's bytes where they lie in one slice: a Put's, or those of its buffer of shared
    /// memory; `None` for a Del and for a walked payload, which [`Self::payload`] reads.
    pub fn bytes(&self) -> Option<&'a [u8]> {
        self.payload().and_then(|payload| payload.flat())
    }

    /// The payload of a Put in whichever form it lies; `None` for a Del.
    pub fn payload(&self) -> Option<crate::byte_run::ReplyRun<'a>> {
        match *self {
            Self::Put(payload) => Some(payload),
            Self::Del => None,
            #[cfg(feature = "transport-shm")]
            Self::Shared(shared) => Some(crate::byte_run::ReplyRun::of(shared.bytes())),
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
    pub attachment: Option<crate::byte_run::ReplyRun<'a>>,
    /// The value's encoding, the inner `MsgPut` E-flag. Put-only on the wire: a Del body
    /// declares no encoding.
    #[cfg(feature = "storage-profile")]
    pub encoding: Option<crate::reply_stage::ReplyEncoding<'a>>,
    /// The value's timestamp, the inner T-flag, on either arm.
    #[cfg(feature = "storage-profile")]
    pub timestamp: Option<crate::reply_stage::TimestampParts<'a>>,
    /// The sample's source, the inner body's source info ext, on either arm.
    #[cfg(feature = "storage-profile")]
    pub source_info: Option<&'a crate::sample::SourceInfo>,
    /// A QoS of this answer's own, which overrides the query's; `None` inherits it.
    #[cfg(feature = "storage-profile")]
    pub qos: Option<crate::sample::QosLevel>,
    /// The answers its maker sends after it, which a place that sends several in one message may send
    /// with it; `None` for one whose maker names none.
    #[cfg(feature = "replay-cache")]
    pub after: Option<&'a dyn AnswersAfter>,
}

/// The answers the maker of one sends after it, in their order ([`AnswerParts::after`]): what a group,
/// whose every message is a datagram each member's socket is charged for whole, fills a datagram with.
#[cfg(feature = "replay-cache")]
pub trait AnswersAfter {
    /// Call `each` with them, the next first, until it answers `false`.
    fn each(&self, each: &mut dyn FnMut(&AnswerParts<'_>) -> bool);

    /// The first `count` of them left with the answer they come after, so their maker sends them no
    /// more.
    fn went(&self, count: usize);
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
            #[cfg(feature = "replay-cache")]
            after: None,
        }
    }

    /// These parts, after which their maker sends the answers of `after`.
    #[cfg(feature = "replay-cache")]
    pub const fn before(mut self, after: &'a dyn AnswersAfter) -> Self {
        self.after = Some(after);
        self
    }

    /// The answer of these parts under the query's own key, sent as named: what a test states of a
    /// staged reply.
    #[cfg(all(test, feature = "storage-profile"))]
    pub(crate) const fn stated(
        body: PartsBody<'a>,
        encoding: Option<crate::reply_stage::ReplyEncoding<'a>>,
        timestamp: Option<crate::reply_stage::TimestampParts<'a>>,
        attachment: Option<crate::byte_run::ReplyRun<'a>>,
        source_info: Option<&'a crate::sample::SourceInfo>,
    ) -> Self {
        Self {
            encoding,
            timestamp,
            attachment,
            source_info,
            ..Self::bare(None, body, false)
        }
    }

    /// These parts, stamped by the node's clock where they state no timestamp and the
    /// `reply-auto-timestamp` policy asks it: an answer a program made, whose metadata is the
    /// program's to state. An answer the engine makes of its own is sent as named.
    pub const fn of_program(mut self) -> Self {
        self.auto_stamp = true;
        self
    }

    /// These parts with `buffer` the payload, read where it lies in place of the one they name. A Del
    /// has none.
    #[cfg(feature = "transport-shm")]
    pub(crate) fn over(self, buffer: &'a crate::extshm::ShmSendHandle) -> Self {
        let body = match self.body {
            PartsBody::Del => PartsBody::Del,
            _ => PartsBody::Shared(buffer),
        };
        Self { body, ..self }
    }

    /// Whether the node's clock is asked for this answer's timestamp: it asks to be stamped and
    /// states none.
    #[cfg(feature = "storage-profile")]
    pub const fn wants_stamp(&self) -> bool {
        self.auto_stamp && self.timestamp.is_none()
    }

    /// A Put of `payload` under the query's own key.
    pub const fn put(payload: &'a [u8]) -> Self {
        Self::bare(
            None,
            PartsBody::Put(crate::byte_run::ReplyRun::of(payload)),
            true,
        )
    }

    /// A Del under the query's own key.
    pub const fn del() -> Self {
        Self::bare(None, PartsBody::Del, true)
    }

    /// A Put of `payload` under the concrete `key`: what a queryable answering a wildcard query
    /// gives for each key it holds, as zenoh's storage does per matching key.
    pub const fn keyed(key: &'a str, payload: &'a [u8]) -> Self {
        Self::bare(
            Some(key),
            PartsBody::Put(crate::byte_run::ReplyRun::of(payload)),
            true,
        )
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
            Self::bare(
                Some(key),
                PartsBody::Put(crate::byte_run::ReplyRun::of(payload)),
                false,
            )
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
            encoding: crate::reply_stage::ReplyEncoding::of_some(encoding),
            ..Self::bare(
                Some(key),
                PartsBody::Put(crate::byte_run::ReplyRun::of(payload)),
                false,
            )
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
            encoding: crate::reply_stage::ReplyEncoding::of_some(encoding),
            timestamp: Some(timestamp),
            ..Self::bare(
                Some(key),
                PartsBody::Put(crate::byte_run::ReplyRun::of(payload)),
                false,
            )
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
            encoding: crate::reply_stage::ReplyEncoding::of_some(encoding),
            attachment: Some(crate::byte_run::ReplyRun::of(attachment)),
            ..Self::bare(
                Some(key),
                PartsBody::Put(crate::byte_run::ReplyRun::of(payload)),
                false,
            )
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
            encoding: crate::reply_stage::ReplyEncoding::of_some(encoding),
            timestamp: Some(timestamp),
            source_info,
            ..Self::bare(
                Some(key),
                PartsBody::Put(crate::byte_run::ReplyRun::of(payload)),
                false,
            )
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
        Self::keyed_meta_run(key, crate::byte_run::ReplyRun::of(payload), meta)
    }

    /// [`Self::keyed_meta`] of a payload in whichever form it lies: one slice, or a run its
    /// holder walks, staged as it lies so nothing copies it together.
    #[cfg(feature = "alloc")]
    // Out of line: a cache's answer and a query's reply lay their parts through this one body.
    #[inline(never)]
    pub fn keyed_meta_run(
        key: &'a str,
        payload: crate::byte_run::ReplyRun<'a>,
        meta: ReplyMeta<'a>,
    ) -> Self {
        let body = PartsBody::Put(payload);
        // A payload that is a buffer of shared memory is staged as the buffer: the copy of its
        // bytes is what the descriptor exists to avoid.
        #[cfg(feature = "transport-shm")]
        let body = match meta.shared {
            Some(shared) => PartsBody::Shared(shared),
            None => body,
        };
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

    /// These parts with the bytes of `buffer` the payload, in place of the one they name.
    #[cfg(feature = "transport-shm")]
    pub(crate) fn over(self, buffer: &'a crate::extshm::ShmSendHandle) -> Self {
        Self {
            payload: buffer.bytes(),
            ..self
        }
    }
}

/// One answer to a query as plain data, of either kind a responder stages, read where its maker laid
/// it: what an engine is handed to answer a query by its row, inside the query's callback and after a program kept it
/// alike, so no responder object crosses to the program and every ABI's answer is written by one
/// body ([`Self::write_to`]).
#[derive(Clone, Copy)]
pub enum QueryAnswer<'a> {
    /// A Put or a Del ([`ReplyOut::send`]).
    Sample(&'a AnswerParts<'a>),
    /// An Err, under the query's own key ([`ReplyOut::send_err`]).
    Err(&'a ErrParts<'a>),
}

impl QueryAnswer<'_> {
    /// Stage the answer into `out`, a responder of its query: the one body every engine answers a
    /// query by its row through.
    pub fn write_to(&self, out: &mut dyn ReplyOut) -> Result<(), ReplyError> {
        match *self {
            Self::Sample(parts) => out.send(*parts),
            Self::Err(parts) => out.send_err(*parts),
        }
    }

    /// Stage the answer into `out` as `from` names it: its responder and its timestamp stack set
    /// on `out` first, where `from` names them, as a responder object's caller sets them, and the
    /// buffer `from` gives, handed on with the answer.
    pub fn write_as(&self, from: ReplyFrom<'_>, out: &mut dyn ReplyOut) -> Result<(), ReplyError> {
        if let Some((zid, eid)) = from.responder {
            out.with_responder(zid, eid);
        }
        #[cfg(feature = "pubsub-ts-stack")]
        if let Some(stack) = from.ts_stack {
            out.with_ts_stack(stack);
        }
        #[cfg(feature = "transport-shm")]
        if let Some(buffer) = from.buffer {
            return out.send_buffer(*self, buffer);
        }
        self.write_to(out)
    }
}

/// What an answer handed by value carries beside its parts ([`QueryAnswer`]): the responder it
/// names and the timestamp stack it goes out with, which a responder object holds from its
/// `with_responder` and `with_ts_stack` on, and the buffer of shared memory its maker gives with it.
/// None of any by default. Not `Clone`: a buffer is given once.
#[derive(Default)]
pub struct ReplyFrom<'a> {
    /// The node and the entity that answer, `(zid, eid)`, as the Response's responder extension
    /// names them.
    pub responder: Option<(&'a [u8], u32)>,
    /// The timestamp stack the Response carries (extension `0x7`).
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<&'a crate::ts_stack::TsStack>,
    /// Whether the maker goes on with the answer from a reply refused for want of room, and gives the
    /// answer up itself where it does not ([`ReplyOut::goes_on`]).
    #[cfg(feature = "replay-cache")]
    pub goes_on: bool,
    /// The answer's payload as a buffer of shared memory its maker gives up
    /// ([`ReplyOut::send_buffer`]).
    #[cfg(feature = "transport-shm")]
    pub buffer: Option<crate::extshm::ShmSendHandle>,
}

impl<'a> ReplyFrom<'a> {
    /// An answer that names `zid` and `eid` its responder, and carries nothing else.
    pub fn named(zid: &'a [u8], eid: u32) -> Self {
        Self {
            responder: Some((zid, eid)),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "replay-cache")]
            goes_on: false,
            #[cfg(feature = "transport-shm")]
            buffer: None,
        }
    }
}

/// The responder identity a responder stamps on each reply it stages from now on
/// ([`ReplyOut::with_responder`]): a zid of one to sixteen bytes, held inline (a `zid` is at most
/// 16 bytes on the wire) so naming one allocates nothing, and an entity id; none until one is
/// named.
#[derive(Clone, Debug, Default)]
pub struct HeldResponder(Option<(heapless::Vec<u8, 16>, u32)>);

impl HeldResponder {
    /// Name `zid` and `eid` the responder from now on, in place of any named before.
    ///
    /// Panics on a `zid` whose length is outside `1..=16` (the zenoh-pico ZenohId wire
    /// constraint at `core.h::_Z_ID_LENGTH = 16`).
    pub fn set(&mut self, zid: &[u8], eid: u32) {
        assert!(
            (1..=16).contains(&zid.len()),
            "a responder's zid is 1..=16 bytes (zenoh-pico ZenohId wire constraint)"
        );
        let mut inline = heapless::Vec::new();
        // The length was asserted above: at most 16 bytes.
        let _ = inline.extend_from_slice(zid);
        self.0 = Some((inline, eid));
    }

    /// Name no responder from now on.
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// The responder named, as the borrowed `(zid, eid)` a staged reply carries.
    pub fn parts(&self) -> Option<(&[u8], u32)> {
        self.0.as_ref().map(|(zid, eid)| (zid.as_slice(), *eid))
    }
}

/// A responder that hands each answer written into it, with what names it ([`ReplyFrom`]), to
/// `reply`: how a handler that writes into a responder answers a query an engine answers by value,
/// one answer at a time. It holds the responder and the timestamp stack set on it, as a responder
/// object does, and the first refusal that says no query answers by this row.
pub struct ByValue<F: FnMut(&QueryAnswer<'_>, ReplyFrom<'_>) -> Result<(), ReplyError>> {
    reply: F,
    responder: HeldResponder,
    #[cfg(feature = "pubsub-ts-stack")]
    ts_stack: Option<crate::ts_stack::TsStack>,
    #[cfg(feature = "replay-cache")]
    goes_on: bool,
    no_query: bool,
}

impl<F: FnMut(&QueryAnswer<'_>, ReplyFrom<'_>) -> Result<(), ReplyError>> ByValue<F> {
    /// A responder that hands each answer to `reply`, naming no responder until one is set.
    pub fn new(reply: F) -> Self {
        Self {
            reply,
            responder: HeldResponder::default(),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "replay-cache")]
            goes_on: false,
            no_query: false,
        }
    }

    /// `Err(ReplyError::NoQuery)` when an answer was refused because no query answers by the row,
    /// and `Ok(())` otherwise: each other refusal was the answer's own, handed to its writer.
    pub fn answered(&self) -> Result<(), ReplyError> {
        if self.no_query {
            Err(ReplyError::NoQuery)
        } else {
            Ok(())
        }
    }

    fn hand(
        &mut self,
        answer: QueryAnswer<'_>,
        #[cfg(feature = "transport-shm")] buffer: Option<crate::extshm::ShmSendHandle>,
    ) -> Result<(), ReplyError> {
        let from = ReplyFrom {
            responder: self.responder.parts(),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack.as_ref(),
            #[cfg(feature = "replay-cache")]
            goes_on: self.goes_on,
            #[cfg(feature = "transport-shm")]
            buffer,
        };
        let handed = (self.reply)(&answer, from);
        self.no_query |= handed == Err(ReplyError::NoQuery);
        handed
    }
}

impl<F: FnMut(&QueryAnswer<'_>, ReplyFrom<'_>) -> Result<(), ReplyError>> ReplyOut for ByValue<F> {
    fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
        self.hand(
            (&parts).into(),
            #[cfg(feature = "transport-shm")]
            None,
        )
    }

    fn send_err(&mut self, parts: ErrParts<'_>) -> Result<(), ReplyError> {
        self.hand(
            (&parts).into(),
            #[cfg(feature = "transport-shm")]
            None,
        )
    }

    #[cfg(feature = "transport-shm")]
    fn send_buffer(
        &mut self,
        answer: QueryAnswer<'_>,
        buffer: crate::extshm::ShmSendHandle,
    ) -> Result<(), ReplyError> {
        self.hand(answer, Some(buffer))
    }

    fn with_responder(&mut self, zid: &[u8], eid: u32) {
        self.responder.set(zid, eid);
    }

    #[cfg(feature = "pubsub-ts-stack")]
    fn with_ts_stack(&mut self, stack: &crate::ts_stack::TsStack) {
        self.ts_stack = Some(stack.clone());
    }

    #[cfg(feature = "replay-cache")]
    fn goes_on(&mut self, on: bool) {
        self.goes_on = on;
    }

    fn clear_responder(&mut self) {
        self.responder.clear();
    }

    fn responder(&self) -> Option<(&[u8], u32)> {
        self.responder.parts()
    }
}

impl<'a> From<&'a AnswerParts<'a>> for QueryAnswer<'a> {
    fn from(parts: &'a AnswerParts<'a>) -> Self {
        Self::Sample(parts)
    }
}

impl<'a> From<&'a ErrParts<'a>> for QueryAnswer<'a> {
    fn from(parts: &'a ErrParts<'a>) -> Self {
        Self::Err(parts)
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
/// Each kind of answer is a constructor of [`AnswerParts`] (`AnswerParts::keyed`,
/// `AnswerParts::keyed_stamped`, ...), so the contract grows by a field and not by a method when an
/// answer carries something new.
pub trait ReplyOut {
    /// Write the answer `parts` describe. Refused, with nothing written, when its key is outside
    /// the query's ([`ReplyError::KeyExprNotMatch`]), when the session cannot write it
    /// ([`ReplyError::PayloadTooLarge`], [`ReplyError::StagingFull`], counted where the
    /// session counts them).
    fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError>;
    /// Stage the Err answer `parts` describe, under the query's own key. Refused as
    /// [`Self::send`] is for room.
    fn send_err(&mut self, parts: ErrParts<'_>) -> Result<(), ReplyError>;
    /// Send `answer`, a Put or an Err, whose payload is `buffer`, a buffer of shared memory its maker
    /// gives up: the payload the answer's parts name is not read. The session's own get holds the
    /// buffer alone while it is handed the reply, where the maker kept no other reference, as upstream
    /// moves a reply's payload there; a link is sent what it is sent of a buffer lent
    /// ([`PartsBody::Shared`]), and an Err's bytes. A responder that reads an answer before it returns
    /// is lent the buffer, which is the default.
    #[cfg(feature = "transport-shm")]
    fn send_buffer(
        &mut self,
        answer: QueryAnswer<'_>,
        buffer: crate::extshm::ShmSendHandle,
    ) -> Result<(), ReplyError> {
        match answer {
            QueryAnswer::Sample(parts) => self.send(parts.over(&buffer)),
            QueryAnswer::Err(parts) => self.send_err(parts.over(&buffer)),
        }
    }
    /// Attach a responder identity (`zid` + entity id) to every
    /// subsequent answer.
    fn with_responder(&mut self, zid: &[u8], eid: u32);
    /// Give every subsequent answer the timestamp stack `stack` (extension `0x7` of its
    /// Response): the stack of the query this answers and the interception of the node that
    /// replies. A sink that carries none ignores it, which is the default.
    #[cfg(feature = "pubsub-ts-stack")]
    fn with_ts_stack(&mut self, _stack: &crate::ts_stack::TsStack) {}
    /// Say of every subsequent answer that its maker, refused one for want of room, goes on from that
    /// one once there is room, and gives the answer up itself where it does not
    /// (`SessionApi::give_up_answer`): such a refusal leaves the answer short of nothing by itself. A
    /// sink that keeps no account of what it refused ignores it, which is the default.
    #[cfg(feature = "replay-cache")]
    fn goes_on(&mut self, _on: bool) {}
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
    /// Handle one matched inbound query. Read the query's fields and emit any replies through
    /// `out`; both are borrowed for the duration of the call only.
    fn handle(&mut self, query: &QueryRef<'_>, out: &mut dyn ReplyOut);

    /// Whether `query` may be handed to this sink again when its link had no room for the rest of
    /// its answers, which the sink then makes again, all of them and in the same order: those that
    /// left are passed over. Asked on a session of the slot profile, which keeps no answer. No by
    /// default, since a query handed twice runs what its handler does twice, and the program's
    /// queryables are each called once for a query; such a sink is told of the answer its link did
    /// not take ([`ReplyError::NoRoom`]).
    fn answers_again(&self, query: &QueryRef<'_>) -> bool {
        let _ = query;
        false
    }
}

/// [`QuerySink`] with the output named as the type the dispatch holds it in, `O`, instead of as
/// a trait object (see the module docs, "The typed form"). The queryable registry dispatches
/// through this; a sink that implements it for its registry's responder is called with no
/// vtable, and nothing of `O` it does not call is linked.
pub trait QuerySinkOf<O: ReplyOut + ?Sized> {
    /// Handle one matched inbound query, as [`QuerySink::handle`] does.
    fn handle_typed(&mut self, query: &QueryRef<'_>, out: &mut O);

    /// Whether `query` may be handed to this sink again, as [`QuerySink::answers_again`] says.
    fn answers_again(&self, query: &QueryRef<'_>) -> bool {
        let _ = query;
        false
    }
}

/// Every [`QuerySink`] takes any output, as the trait object its contract names: the one bridge
/// between the typed dispatch and a sink of the heap profile.
impl<O: ReplyOut, S: QuerySink + ?Sized> QuerySinkOf<O> for S {
    fn handle_typed(&mut self, query: &QueryRef<'_>, out: &mut O) {
        self.handle(query, out);
    }

    fn answers_again(&self, query: &QueryRef<'_>) -> bool {
        QuerySink::answers_again(self, query)
    }
}

/// Heap handler type backing [`BoxedQuerySink`]. Factored to a `type` per
/// `clippy::type_complexity`.
#[cfg(feature = "alloc")]
type BoxedQueryFn = Box<dyn FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static>;

/// The closed query sink of a node with no allocator: a function and the state it
/// works on, stored inline, the twin of [`crate::sink::FnSink`] for a queryable. The
/// registry that holds it is typed by `S`, and the registration stores nothing on the
/// heap.
pub struct FnQuerySink<S> {
    state: S,
    call: fn(&mut S, &QueryRef<'_>, &mut dyn ReplyOut),
}

impl<S> FnQuerySink<S> {
    /// A sink that calls `call` with `state` and each matched query.
    pub const fn new(state: S, call: fn(&mut S, &QueryRef<'_>, &mut dyn ReplyOut)) -> Self {
        Self { state, call }
    }
}

impl<S> QuerySink for FnQuerySink<S> {
    fn handle(&mut self, query: &QueryRef<'_>, out: &mut dyn ReplyOut) {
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
    pub fn new(handler: impl FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static) -> Self {
        Self {
            inner: Box::new(handler),
        }
    }
}

#[cfg(feature = "alloc")]
impl QuerySink for BoxedQuerySink {
    fn handle(&mut self, query: &QueryRef<'_>, out: &mut dyn ReplyOut) {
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
    // variant takes. Reads the inbound query's fields and emits through
    // `ReplyOut` with no `Box`, so it compiles + runs on both the
    // `alloc` and no-`alloc` profiles.
    #[derive(Default)]
    struct EchoQuerySink {
        calls: u32,
        last_key_len: usize,
        last_rid: crate::wire_id::RequestId,
        last_param_len: Option<usize>,
    }

    impl QuerySink for EchoQuerySink {
        fn handle(&mut self, query: &QueryRef<'_>, out: &mut dyn ReplyOut) {
            self.calls += 1;
            self.last_key_len = query.keyexpr.len();
            self.last_rid = query.rid;
            self.last_param_len = query.parameters.map(|p| p.len());
            let _ = out.send(AnswerParts::put(b"ok"));
        }
    }

    /// The record of a query `rid` under `keyexpr` with `parameters`, written field by field so
    /// that every profile builds it, the one without the session machinery too.
    fn asked<'a>(
        rid: crate::wire_id::RequestId,
        keyexpr: &'a str,
        parameters: Option<&'a [u8]>,
    ) -> QueryRef<'a> {
        QueryRef {
            rid,
            keyexpr,
            parameters,
            payload: None,
            encoding: None,
            attachment: None,
            #[cfg(feature = "storage-profile")]
            source_info: None,
            #[cfg(feature = "storage-profile")]
            qos: crate::sample::QosLevel::DEFAULT,
            is_local: false,
            requester: None,
            #[cfg(feature = "alloc")]
            payload_shared: None,
            #[cfg(feature = "alloc")]
            attachment_shared: None,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "link-peer")]
            link_peer: None,
        }
    }

    #[test]
    fn concrete_query_sink_reads_view_and_emits_through_reply_out() {
        let mut sink = EchoQuerySink::default();
        let mut out = CountingReplyOut::default();
        sink.handle(&asked(42, "robot/**", Some(b"p=1")), &mut out);
        assert_eq!(sink.calls, 1);
        assert_eq!(sink.last_key_len, 8);
        assert_eq!(sink.last_rid, 42);
        assert_eq!(sink.last_param_len, Some(3));
        assert_eq!(out.replies, 1);
        assert_eq!(out.last_len, 2);
    }

    /// The typed call reaches a sink typed by the output with it as it is, and a sink of the trait
    /// object through the same call: the one shape the registry calls both profiles' sinks by.
    #[test]
    fn a_typed_call_reaches_a_typed_sink_and_a_trait_object_sink_alike() {
        struct Typed {
            key_len: usize,
            rid: crate::wire_id::RequestId,
        }
        impl QuerySinkOf<CountingReplyOut> for Typed {
            fn handle_typed(&mut self, query: &QueryRef<'_>, out: &mut CountingReplyOut) {
                self.key_len = query.keyexpr.len();
                self.rid = query.rid;
                let _ = out.send(AnswerParts::put(b"typed"));
            }
        }
        let view = asked(9, "robot/arm", None);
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
        assert_eq!(out.send(AnswerParts::keyed("demo/a", b"value")), Ok(()));
        assert_eq!(
            (out.replies, out.last_len, out.last_key_len),
            (1, 5, Some(6))
        );
        let _ = out.send(AnswerParts::put(b"ab"));
        assert_eq!(
            (out.replies, out.last_len, out.last_key_len),
            (2, 2, None),
            "a plain answer is under the query's own key"
        );
        assert_eq!(out.send(AnswerParts::keyed_del("demo/b")), Ok(()));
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
        use crate::byte_run::ReplyRun;
        use crate::reply_stage::{EncodingParts, ReplyEncoding, TimestampParts};
        type Meta<'a> = (
            Option<ReplyEncoding<'a>>,
            Option<TimestampParts<'a>>,
            Option<(u32, u32)>,
            Option<ReplyRun<'a>>,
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
                parts.source_info.map(|si| (si.eid(), si.sn())),
                parts.attachment,
            )
        }
        let enc = EncodingParts {
            packed_id: 9,
            schema: Some(b"s"),
        };
        let enc = ReplyEncoding::of(enc);
        let ts = TimestampParts {
            time: 5,
            zid: &[1, 2],
        };
        let si = crate::sample::SourceInfo::of_padded(&[3; 16], 4, 6);
        assert_eq!(
            meta(&AnswerParts::keyed_encoded_parts("k", b"v", 9, Some("s"))),
            (Some(enc), None, None, None)
        );
        assert_eq!(
            meta(&AnswerParts::keyed_encoded(
                "k",
                b"v",
                Some(EncodingParts {
                    packed_id: 9,
                    schema: Some(b"s"),
                })
            )),
            (Some(enc), None, None, None)
        );
        assert_eq!(
            meta(&AnswerParts::keyed_stamped(
                "k",
                b"v",
                Some(EncodingParts {
                    packed_id: 9,
                    schema: Some(b"s"),
                }),
                ts
            )),
            (Some(enc), Some(ts), None, None)
        );
        assert_eq!(
            meta(&AnswerParts::keyed_attached("k", b"v", None, b"a")),
            (None, None, None, Some(ReplyRun::from(&b"a"[..])))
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
        let stamp = TimestampParts {
            time: 5,
            zid: &[1, 2],
        };
        let put = AnswerParts::keyed_meta("k", b"v", meta);
        let (enc, attached) = (
            crate::reply_stage::ReplyEncoding::of(enc),
            crate::byte_run::ReplyRun::from(&b"a"[..]),
        );
        assert_eq!(put.body.bytes(), Some(&b"v"[..]));
        assert_eq!(
            (
                put.key,
                put.encoding,
                put.timestamp,
                put.attachment,
                put.qos
            ),
            (Some("k"), Some(enc), Some(stamp), Some(attached), Some(qos))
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
            (Some("k"), None, Some(stamp), Some(attached), Some(qos))
        );
        assert!(!put.auto_stamp && !del.auto_stamp);
        // A program's answer asks the node for the time it does not state, and only for that.
        let bare = AnswerParts::keyed_meta("k", b"v", ReplyMeta::new());
        assert!(!bare.wants_stamp() && bare.of_program().wants_stamp());
        assert!(!put.of_program().wants_stamp(), "it states a time");
        // An owned hint reads as the same parts an answer carries.
        let hint = crate::sample::EncodingRef {
            packed_id: 9,
            schema: None,
        }
        .to_hint();
        assert_eq!(
            crate::reply_stage::ReplyEncoding::of(crate::sample::EncodingRef::from(&hint)),
            enc
        );
        assert_eq!(TimestampParts::from(&ts), stamp);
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

        let _ = out.send(AnswerParts::del());
        let _ = out.send_err(ErrParts::new(Some(1), Some(&b"text/plain"[..]), b"boom"));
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
        let mut sink = BoxedQuerySink::new(move |q: &QueryRef<'_>, out: &mut dyn ReplyOut| {
            seen_cb.lock().unwrap().push(q.keyexpr.to_string());
            let _ = out.send(AnswerParts::put(b"r"));
        });

        let mut out = CountingReplyOut::default();
        sink.handle(&asked(1, "a/b", None), &mut out);
        sink.handle(
            &QueryRef {
                attachment: Some(b"att"),
                ..asked(2, "c/d", Some(b"x=2"))
            },
            &mut out,
        );

        let got = seen.lock().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], "a/b");
        assert_eq!(got[1], "c/d");
        assert_eq!(out.replies, 2);
    }

    /// What a responder was asked to stage, by one answer: the method reached and what it read.
    #[derive(Default)]
    struct Staged {
        sent: Option<(Option<usize>, Option<usize>)>,
        errs: Option<(Option<u32>, usize)>,
    }

    impl ReplyOut for Staged {
        fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
            self.sent = Some((parts.key.map(str::len), parts.body.bytes().map(<[u8]>::len)));
            Ok(())
        }
        fn send_err(&mut self, parts: ErrParts<'_>) -> Result<(), ReplyError> {
            self.errs = Some((parts.encoding.map(|(id, _)| id), parts.payload.len()));
            Ok(())
        }
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    /// Each kind of answer reaches the responder's method of its kind and no other: a Put and a
    /// Del through `send` with their key and body, an Err through `send_err` with its encoding.
    /// Turned red by `QueryAnswer::write_to` sending one kind through the other's method.
    #[test]
    fn one_body_writes_each_kind_of_answer() {
        let mut put = Staged::default();
        QueryAnswer::from(&AnswerParts::keyed("demo/a", b"v"))
            .write_to(&mut put)
            .expect("staged");
        assert_eq!(put.sent, Some((Some(6), Some(1))));
        assert!(put.errs.is_none());

        let mut del = Staged::default();
        QueryAnswer::from(&AnswerParts::keyed_del("demo/bb"))
            .write_to(&mut del)
            .expect("staged");
        assert_eq!(del.sent, Some((Some(7), None)));

        let mut err = Staged::default();
        QueryAnswer::from(&ErrParts::new(Some(5), None, b"broken"))
            .write_to(&mut err)
            .expect("staged");
        assert_eq!(err.errs, Some((Some(5), 6)));
        assert!(err.sent.is_none());
    }

    /// An answer handed by value names its responder on the responder it is written into, and an
    /// answer that names none leaves the responder named before; its kind reaches its own method.
    /// Turned red by `QueryAnswer::write_as` dropping or clearing the responder.
    #[test]
    fn an_answer_written_as_its_responder_names_it_first() {
        let mut out = CountingReplyOut::default();
        QueryAnswer::from(&AnswerParts::put(b"v"))
            .write_as(ReplyFrom::named(&[0x5a, 0x01], 7), &mut out)
            .expect("staged");
        assert_eq!(out.responder(), Some((&[0x5a, 0x01][..], 7)));
        assert_eq!(out.replies, 1);
        QueryAnswer::from(&ErrParts::new(None, None, b"e"))
            .write_as(ReplyFrom::default(), &mut out)
            .expect("staged");
        assert_eq!(out.responder(), Some((&[0x5a, 0x01][..], 7)));
        assert_eq!(out.errs, 1);
    }

    /// A responder that hands each answer by value hands it with the responder set on it at that
    /// time, a Put, a Del and an Err alike; it answers each refusal to its writer and states the
    /// row unanswered once one answer was refused for it, and not for another refusal. Turned red
    /// by `ByValue` handing a stale responder, swallowing a refusal or reading a key refusal as no
    /// query.
    #[test]
    fn a_responder_by_value_hands_each_answer_with_its_responder() {
        // Whether the answer was an Err, and the first byte of its responder's zid and its eid.
        type Handed = Option<(bool, Option<(u8, u32)>)>;
        let mut handed: [Handed; 4] = [None; 4];
        let mut at = 0;
        let mut out = ByValue::new(|answer: &QueryAnswer<'_>, from: ReplyFrom<'_>| {
            handed[at] = Some((
                matches!(answer, QueryAnswer::Err(_)),
                from.responder.map(|(zid, eid)| (zid[0], eid)),
            ));
            at += 1;
            match at {
                3 => Err(ReplyError::KeyExprNotMatch),
                _ => Ok(()),
            }
        });
        assert_eq!(out.send(AnswerParts::put(b"v")), Ok(()));
        out.with_responder(&[0x11], 3);
        assert_eq!(out.responder(), Some((&[0x11][..], 3)));
        assert_eq!(out.send(AnswerParts::keyed_del("demo/a")), Ok(()));
        assert_eq!(
            out.send_err(ErrParts::new(None, None, b"e")),
            Err(ReplyError::KeyExprNotMatch)
        );
        assert_eq!(
            out.answered(),
            Ok(()),
            "a key's refusal is the answer's own"
        );
        out.clear_responder();
        assert_eq!(out.send(AnswerParts::put(b"w")), Ok(()));
        drop(out);
        assert_eq!(
            handed,
            [
                Some((false, None)),
                Some((false, Some((0x11, 3)))),
                Some((true, Some((0x11, 3)))),
                Some((false, None)),
            ]
        );

        let mut out =
            ByValue::new(|_: &QueryAnswer<'_>, _: ReplyFrom<'_>| Err(ReplyError::NoQuery));
        assert_eq!(out.send(AnswerParts::put(b"v")), Err(ReplyError::NoQuery));
        assert_eq!(out.answered(), Err(ReplyError::NoQuery));
    }

    /// A buffer given with an answer reaches a responder told of no gift as the payload of the
    /// answer, of a Put and of an Err, and of a Del none; so does one an answer handed by value
    /// carries; and a responder that hands each answer by value hands the buffer on with it, and none
    /// with an answer sent with none. Turned red by a responder that stages the payload the parts name,
    /// or a buffer dropped on the way.
    #[cfg(feature = "transport-shm")]
    #[test]
    fn a_given_buffer_is_the_payload_of_its_answer() {
        use crate::extshm::{ShmReservation, ShmSendBuffer, ShmSendHandle};
        use alloc::boxed::Box;
        use alloc::sync::Arc;

        struct Three;
        impl ShmSendBuffer for Three {
            fn bytes(&self) -> &[u8] {
                b"shm"
            }
            fn protocol(&self) -> u32 {
                0
            }
            fn receiver_view(&self) -> Option<crate::link::RxBytes> {
                None
            }
            fn reserve_for_receiver(self: Arc<Self>) -> Box<dyn ShmReservation> {
                unreachable!("no link is sent the answer")
            }
        }
        let given = || ShmSendHandle::new(Arc::new(Three));
        let put = AnswerParts::keyed("demo/a", b"");
        let del = AnswerParts::keyed_del("demo/bb");
        let err = ErrParts::new(Some(5), None, b"");
        type Told = (
            Option<(Option<usize>, Option<usize>)>,
            Option<(Option<u32>, usize)>,
        );
        let cases: [(QueryAnswer<'_>, Told); 3] = [
            ((&put).into(), (Some((Some(6), Some(3))), None)),
            ((&del).into(), (Some((Some(7), None)), None)),
            ((&err).into(), (None, Some((Some(5), 3)))),
        ];
        for (answer, told) in cases {
            let mut out = Staged::default();
            assert_eq!(out.send_buffer(answer, given()), Ok(()));
            assert_eq!((out.sent, out.errs), told, "the default");
            let mut out = Staged::default();
            let from = ReplyFrom {
                buffer: Some(given()),
                ..ReplyFrom::default()
            };
            assert_eq!(answer.write_as(from, &mut out), Ok(()));
            assert_eq!((out.sent, out.errs), told, "carried by value");
        }

        let handed = core::cell::Cell::new(None);
        let mut out = ByValue::new(|_: &QueryAnswer<'_>, from: ReplyFrom<'_>| {
            handed.set(Some(from.buffer.map(|buffer| buffer.bytes().len())));
            Ok(())
        });
        assert_eq!(out.send_buffer((&put).into(), given()), Ok(()));
        assert_eq!(handed.take(), Some(Some(3)));
        assert_eq!(out.send(put), Ok(()));
        assert_eq!(handed.take(), Some(None), "CONTROL: none given");
    }
}

#[cfg(all(test, feature = "link-peer", feature = "storage-profile"))]
mod link_peer_tests {
    use super::*;
    use crate::sample::QosLevel;
    use crate::session_zid::SessionZid;

    fn node(last: u8) -> SessionZid {
        SessionZid::new(&[0xc7, last]).expect("a zid")
    }

    /// A query's record carries the link's peer its engine states and is the record it was
    /// otherwise; a record the tables built names none, and the zid a link's key proved stays apart
    /// from it. Turned red by `QueryRef::new` naming a peer or the field taking `requester`'s.
    #[test]
    fn a_query_record_carries_the_link_peer_its_engine_states() {
        let base = QueryRef {
            parameters: Some(b"x=1"),
            requester: Some([9; 16]),
            ..QueryRef::new(42, "a/b", QosLevel::DEFAULT)
        };
        assert_eq!(base.link_peer, None, "the tables name no link's peer");
        let linked = QueryRef {
            link_peer: Some(node(1)),
            ..base
        };
        assert_eq!(linked.link_peer, Some(node(1)));
        assert_eq!(linked.stated_link_peer(), Some(node(1)));
        assert_eq!(
            base.stating_link_peer(Some(node(1))).link_peer,
            Some(node(1))
        );
        assert_eq!(linked.stating_link_peer(None).link_peer, None);
        assert_eq!(linked.keyexpr, "a/b");
        assert_eq!(linked.parameters, Some(&b"x=1"[..]));
        assert_eq!(linked.rid, 42);
        assert_eq!(linked.requester, Some([9; 16]));
    }
}

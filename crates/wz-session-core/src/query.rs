// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Application-layer queryable registry — routes decoded
//! `NetworkMessage::Request(Query)` records to user-registered
//! on_query callbacks filtered by keyexpr literal.
//!
//! Q-side mirror of [`SubscriberRegistry`](crate::pubsub::SubscriberRegistry):
//!
//! | Inbound message            | Routes via                |
//! |----------------------------|---------------------------|
//! | `NetworkMessage::Push`     | `SubscriberRegistry`      |
//! | `NetworkMessage::Request`  | [`QueryableRegistry`]     |
//!
//! Both follow the same keyexpr-wildcard matching contract
//! (`*` single chunk, `**` zero-or-more chunks; matcher reused from
//! [`pubsub::keyexpr_intersects`](crate::pubsub::keyexpr_intersects))
//! and the same peer-alias resolution rule (mapping_id != 0 → look up
//! a literal in the peer keyexpr table populated by inbound
//! `Declare(DeclKexpr)`; mapping_id == 0 → use suffix verbatim).
//!
//! ## Scope (R121j-5b)
//!
//! - Only the Request(Query) arm reaches the queryables. A `MsgPut` or
//!   `MsgDel` body is a publication its sender asks be answered: the
//!   subscribers are handed it (`crate::network_message::request_publication`)
//!   and this side owes its Final, as zenoh-pico's `_z_handle_request`
//!   answers it. A `Default` body (an unknown tag) is a no-op.
//! - Callbacks accumulate Replies / Errs via a `QueryResponder`
//!   into a caller-owned `Vec<QueryReply>`. Actual outbound frame
//!   encode + send is the caller's concern (R121j-5c wires the
//!   accumulated Vec through `encode_frame_with_response` +
//!   `encode_frame_with_response_final` so a
//!   queryable response round-trip closes on the wire).
//! - Peer-alias resolution is delegated to a `&HashMap<u64, String>`
//!   parameter on `dispatch_request` rather than owning a private
//!   copy. The integration site (R121j-5c) holds the
//!   `SubscriberRegistry`'s table and lends it on every dispatch,
//!   so DeclKexpr / UndeclKexpr absorbed by the subscriber path
//!   automatically informs queryable resolution too — no dual-write
//!   bookkeeping, no Arc-shared state.
//!
//! ## Why a separate Responder rather than direct frame emit
//!
//! - **Testability**: callbacks run without a tokio runtime or a
//!   `LinkDriver` — the Responder is just a `&mut Vec<QueryReply>`
//!   borrow; tests inspect the accumulated replies directly.
//! - **MCU runtime compatibility**: `FnMut` callbacks, no `async fn`,
//!   no `Future` in the trait surface; the dispatch path stays
//!   suitable for the `(c11, bare_metal)` runtime crate target.
//! - **Separation of concerns**: "what to reply" lives in user code
//!   (`QueryResponder::send` / `send_err`); "how to
//!   reply" (frame envelope, sn assignment, link write) lives in
//!   the runtime (R121j-5c).
//!
//! ## QueryResponder lifetime and ownership
//!
//! `QueryResponder` is a short-lived borrow constructed by
//! `dispatch_request` for each matched queryable. It holds the
//! request id (echoed back into Response.request_id so the
//! requester correlates the reply) and the resolved keyexpr literal
//! (echoed as the Reply's keyexpr with `mapping_id == 0` per zenoh's
//! literal-form composition). The borrow is dropped before
//! `dispatch_request` advances to the next queryable so user
//! closures cannot hold the Responder past the callback boundary.
//!
//! ## Threading
//!
//! `!Sync` by construction (mirror of `SubscriberRegistry`).
//! Callers that need cross-task sharing wrap in `Arc<Mutex<…>>` or
//! `Arc<tokio::sync::Mutex<…>>`.

// no_std module-body alloc prelude: the core prelude lacks String / Vec
// / ToString, so the alloc-provided forms are imported explicitly
// (mirrors the wz-session-core::pubsub convention). The production
// artifact stays `#![no_std]`; alloc is the gate for the String keyexpr
// / Vec<QueryReply> store in this module.
//
// R311gb-3b — `Box` is no longer imported at module level: the queryable
// callback store migrated from `Box<dyn FnMut>` (`QueryableCallback`) to
// the generic `Queryable<C>` sink seam, so production code no
// longer heap-boxes a handler here (`BoxedQuerySink` owns that on the AP
// convenience path, in `query_sink`). The only remaining `Box::new(..)`
// uses are the test module's `NetworkMessage::Request` fixtures, so the
// import lives inside `mod tests` (under that module's full-query-feature
// gate) rather than here.
// R311gb (Track 2) — `String` / `Vec` back the `alloc`-gated reply
// accumulator (`QueryReply` / `QueryResponder`); the no-alloc control
// plane stores each pattern in a `BoundedString` and the table in a
// `BoundedVec`, so the owned-collection imports are `alloc`-gated.
// `ToString` (`.to_string()`) is reached only from the
// `codec-request` + `alloc` dispatch / responder path.
// Not every build reads a held chain here: the arms that do are gated on the body codecs.
#[cfg(feature = "storage-profile")]
#[allow(unused_imports)]
use crate::held_list::HeldList;
#[cfg(feature = "alloc")]
use alloc::string::String;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

// R311gb (Track 2) — bounded backing + the capacity SSOT for the
// no-alloc control plane (queryable table + per-row keyexpr pattern).
use crate::bounded::{BoundedString, BoundedVec, KeyMaker, KeyUnkept, Profile, SeqsGrow, Storage};
use crate::caps;
use crate::entity_ids::{EntityIdSource, OwnEntityIds};
use crate::link_restriction::{FaceLink, RowLinks};
use crate::pubsub::HeardFrom;
use crate::query_mode::QueryTarget;
use crate::registry_error::RegisterError;
#[cfg(all(
    feature = "alloc",
    feature = "declare-queryable",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
use crate::response_sink::DeclareReplySink;
// R311y834 — the only consumers are `QueryResponder` and the dispatcher, both
// of which carry `all(codec-request, alloc)`; without them the name is unused,
// which is the cfg-gated-import shape Layer C1cf exists to catch.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
use crate::reply_acceptance::ReplyKeyExpr;
// S9a — the replies a queryable stages and the Finals owed after them: a `Vec`
// on the growable backing and tables that refuse and count on the fixed one.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
use crate::reply_stage::{PartsKind, ReplyParts, RequestFinals, StagesReplies};
// The owned dispatch, the heap profile's, takes each request as an arrival of its own.
#[cfg(all(feature = "codec-request", feature = "alloc"))]
use crate::reply_stage::Arrival;
// `CodecError` is referenced only by `into_response`, which lives in the
// `all(codec-response, alloc)` impl block (ResponseOwned is alloc-backed),
// so the import must carry the same gate — otherwise a
// `codec-response`-without-`alloc` subset compiles the import but not its
// sole user (Layer C1h regression).
#[cfg(all(feature = "codec-response", feature = "alloc"))]
use sce_forge_runtime::codec::CodecError;

// R311gb (Track 2) — HashMap (peer-keyexpr table) + the driver-loop /
// network-message envelope types + the owned codec mirrors are consumed
// only by the `all(codec-request, alloc)` wire-dispatch impl (owned
// records staged into the `alloc` reply accumulator), so their imports
// carry that exact gate (deny-warnings clean in a `codec-request`-OFF or
// no-`alloc` subset).
// R311y739 -- the wire-dispatch params take `impl Into<MappingSpaces>` now,
// so this file's own code no longer names `HashMap`; the suites below import
// it themselves to stand in for the peer's id space.

// R311dx — SCE owned-view absorb: decoded inbound Query / Request bodies
// are held / dispatched as the lifetime-free `*Owned` mirrors; the reply
// builders return `ResponseOwned`. The borrowed views are pulled in
// test-locally for fixture construction (`..Foo::default().into_owned()`).
//
// `wz_codecs::{query, request}` live in the `codec-request` codec_group
// (wz-codecs/src/lib.rs); R311gb (Track 2) un-gated the control plane, so
// every import + method that consumes a `QueryOwned` / `RequestOwned`
// into the `alloc` accumulator gates on `all(codec-request, alloc)`. The
// no-alloc control plane (table + register + matching +
// `dispatch_borrowed`) carries none of these — the same wire-data-helper
// split as `SubscriberRegistry::dispatch_push` (R311g1 signature
// stability), now also alloc-aware.
#[cfg(all(feature = "request-query", feature = "storage-profile"))]
use crate::wire::parts::QueryOwned;
#[cfg(all(feature = "codec-request", feature = "alloc"))]
use crate::wire::{RequestOwned, RequestOwnedVariant};
// R311r — `Response` + the `ResponseReplyBuilder` / `ResponseErrBuilder`
// pair (now in wz-session-core::response_build) back `into_response`,
// gated on `all(codec-response, alloc)` (the `QueryReply` owned record is
// `alloc`-gated). The dispatch / loopback / registration paths only stage
// entries into `Vec<QueryReply>` and do not need codec-response.
#[cfg(all(feature = "codec-response", feature = "alloc"))]
use crate::wire::ResponseOwned;
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
use crate::wireexpr_resolve::MappingSpaces;
#[cfg(all(
    feature = "alloc",
    feature = "codec-request",
    any(feature = "request-query", feature = "request-put-del")
))]
use crate::wireexpr_resolve::{
    resolve_wireexpr_in, resolve_wireexpr_into, KeyexprBuf, KeyexprPastBound,
};

#[cfg(all(feature = "codec-response-final", feature = "alloc"))]
use crate::transport_profile::owned::ResponseFinalOwned;

#[cfg(all(feature = "codec-request", feature = "alloc"))]
use crate::network_message::NetworkMessage;
// R311gb (Track 2) — the seam (`QuerySink` bounds the table, `QueryRef` and
// `ReplyOut` are what the no-heap `dispatch_borrowed` fire hands it) is
// unconditional (no_std-safe in `query_sink`). `BoxedQuerySink` is the AP
// closure adapter, so it carries the narrower gate.
#[cfg(feature = "alloc")]
use crate::query_sink::BoxedQuerySink;
// `ReplyError` is what `QueryResponder`'s keyed staging methods return, so it
// carries their gate for the same reason `ReplyMeta` does.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
use crate::query_sink::{AnswerParts, ErrParts, QueryAnswer, ReplyError};
use crate::query_sink::{QueryRef, QuerySink, ReplyOut};
#[cfg(all(feature = "codec-response", feature = "alloc"))]
// R311y315 — `ResponseErrBuilder` is deliberately NOT imported here.
// Its only two code sites (the `into_response` Err arm and the Err
// round-trip test) are both gated on `query-reply-err`, so an import
// would have to carry that gate — and a cfg'd import encodes "which arm
// names the type", which is the drift class that has bitten this file
// before. Both sites fully qualify instead, which cannot drift.
use crate::response_build::ResponseReplyBuilder;
#[cfg(any(
    feature = "alloc",
    all(feature = "codec-request", feature = "storage-profile")
))]
use crate::sample::QosLevel;
#[cfg(feature = "alloc")]
use crate::sample::SourceInfo;
#[cfg(feature = "alloc")]
use crate::sample::{EncodingHint, TimestampHint};

/// R311v — extract the attachment payload view from an inbound
/// [`Query`]'s extensions chain.
///
/// Wire shape (mirrors zenoh-pico
/// `vendor/zenoh-pico/src/protocol/codec/message.c:447` /
/// `_z_query_encode_ext`): the attachment ext header is
/// `_Z_MSG_EXT_ENC_ZBUF | 0x05`, i.e. lower-4-bit ext_id `0x05` with
/// encoding `ExtEntryVariant::CodecZenohExtZbuf` (bits 5..6 = `0b10`).
/// The mandatory-bit (`_Z_MSG_EXT_FLAG_M` = `0x10`) is NOT set for
/// query-attachment — the peer drops it silently when unknown rather
/// than rejecting the frame (`_z_query_decode_extensions` falls into
/// the `default` arm and proceeds without `_z_msg_ext_unknown_error`
/// only when the M bit is clear). Returns the first matching ext's
/// body slice; `None` when the chain is absent or carries no
/// attachment ext.
// R311cj — query-attachment gates the inbound Query.attachment ext
// extraction. cfg-off: callback always observes attachment=None.
// Signature stable (returns Option), behavior change is the early
// short-circuit at the function entry.
#[cfg(all(feature = "request-query", feature = "alloc"))]
fn extract_query_attachment(query: &QueryOwned) -> Option<&[u8]> {
    #[cfg(not(feature = "query-attachment"))]
    {
        let _ = query;
        None
    }
    #[cfg(feature = "query-attachment")]
    {
        let exts = query.extensions.as_option().map(core::ops::Deref::deref)?;
        crate::attachment::decode_attachment_ext(exts, crate::attachment::ATTACHMENT_EXT_ID_QUERY)
    }
}

/// R2844 — the selector parameters of an inbound Query, as a queryable is
/// allowed to see them: the wire slice under `query-selector-parameters`, and
/// `None` without it (R311cj's gate).
///
/// ONE projection for every place a Query is answered. The Session dispatch
/// used this gate inline, and the forwarder's own local-queryable view did
/// not project parameters at all — so a node-hosted admin leg that honours
/// `descriptors` or the four stats partitions answered every GET as if none
/// had been given. Upstream's admin handler reads `query.parameters()` on the
/// query it was routed (`zenoh/src/net/runtime/adminspace.rs` @ `query.parameters().get("per_transport") != Some("false"),`).
#[cfg(all(feature = "request-query", feature = "storage-profile"))]
pub fn query_parameters(query: &QueryOwned) -> Option<&[u8]> {
    #[cfg(feature = "query-selector-parameters")]
    {
        query
            .parameters
            .as_option()
            .map(|parameters| parameters.as_bytes().into_inner().as_slice())
    }
    #[cfg(not(feature = "query-selector-parameters"))]
    {
        let _ = query;
        None
    }
}

/// [`query_parameters`] of a routed Request: `None` for a body that is not a
/// Query (a Put or a Del carries no selector).
#[cfg(all(feature = "request-query", feature = "alloc"))]
pub fn request_query_parameters(request: &RequestOwned) -> Option<&[u8]> {
    match &request.body {
        RequestOwnedVariant::CodecZenohQuery(query) => query_parameters(query),
        _ => None,
    }
}

/// A query as a Request says it, held by value: what a queryable of a node that holds no table of
/// queryables is shown of it. The key is the one the reader names; every other piece is what the
/// Request carries, under the feature gate that decides whether a queryable may see it, so that
/// the view is the one the table of queryables hands its own, for a reader that routes by itself.
#[cfg(all(
    feature = "request-query",
    feature = "storage-profile",
    feature = "alloc"
))]
#[derive(Debug, Clone)]
pub struct RequestQueryView {
    keyexpr: String,
    rid: crate::wire_id::RequestId,
    qos: crate::sample::QosLevel,
    parameters: Option<Vec<u8>>,
    attachment: Option<Vec<u8>>,
    source_info: Option<crate::sample::SourceInfo>,
    value: Option<(crate::sample::EncodingHint, crate::link::RxBytes)>,
    /// Whether `value` is the chunk its holder lent ([`RequestQueryView::with_lent_value`]) and
    /// not a copy of the bytes the Request carried, which is what the record's
    /// [`QueryRef::payload_shared`] names.
    value_is_lent: bool,
    #[cfg(feature = "pubsub-ts-stack")]
    ts_stack: Option<crate::ts_stack::TsStack>,
}

#[cfg(all(
    feature = "request-query",
    feature = "storage-profile",
    feature = "alloc"
))]
impl RequestQueryView {
    /// The view of a routed Request that is a Query, under the key `keyexpr`; `None` for a body
    /// that is not a Query.
    pub fn of_request(request: &RequestOwned, keyexpr: &str) -> Option<Self> {
        let RequestOwnedVariant::CodecZenohQuery(query) = &request.body else {
            return None;
        };
        Some(Self {
            keyexpr: alloc::string::String::from(keyexpr),
            rid: request.rid,
            qos: crate::declare_ext_qos::read_request_qos(request),
            parameters: query_parameters(query).map(<[u8]>::to_vec),
            attachment: extract_query_attachment(query).map(<[u8]>::to_vec),
            source_info: extract_query_source_info(query),
            value: extract_query_value(query)
                .map(|(encoding, bytes)| (encoding, crate::link::RxBytes::from(bytes.to_vec()))),
            value_is_lent: false,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: crate::ts_stack::read_ts_stack(
                request.extensions.entries().unwrap_or(&[]).iter(),
            ),
        })
    }

    /// The same query under another key, which is how the queryables of a node's own session
    /// are shown it when the session has a namespace.
    pub fn under(&self, keyexpr: &str) -> Self {
        Self {
            keyexpr: alloc::string::String::from(keyexpr),
            ..self.clone()
        }
    }

    /// The same query with its value read as `bytes`, under `encoding`. A Request whose value
    /// went through shared memory carries the chunk's descriptor and not the value, so whoever
    /// holds the chunk lends what it reads (`request_build::query_value_shm_parts`, a function of
    /// a build with shared memory, says which chunk and under which encoding), and the record's
    /// [`QueryRef::payload_shared`] names it.
    pub fn with_lent_value(
        self,
        encoding: crate::sample::EncodingHint,
        bytes: crate::link::RxBytes,
    ) -> Self {
        Self {
            value: Some((encoding, bytes)),
            value_is_lent: true,
            ..self
        }
    }

    /// The query as the record a queryable is handed, every field borrowed from this one. It
    /// was asked over no link a key proved, so it names no requester.
    pub fn record(&self) -> QueryRef<'_> {
        QueryRef {
            parameters: self.parameters.as_deref(),
            payload: self.value.as_ref().map(|(_, bytes)| bytes.as_slice()),
            encoding: self
                .value
                .as_ref()
                .map(|(encoding, _)| (encoding.packed_id, encoding.schema.as_deref())),
            attachment: self.attachment.as_deref(),
            source_info: self.source_info.as_ref(),
            payload_shared: self
                .value
                .as_ref()
                .filter(|_| self.value_is_lent)
                .map(|(_, bytes)| bytes),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack.as_ref(),
            ..QueryRef::new(self.rid, &self.keyexpr, self.qos)
        }
    }
}

// R311 — project the querier's source-info ext into a typed
// `SourceInfo`. The Query body source-info ext is `ENC_ZBUF | 0x01`
// (zenoh-pico message.c:438-444 `_z_query_encode`) — the SAME ext id +
// encoding as the Push body source-info, so the wz `crate::sample`
// SSOT decoder is reused verbatim rather than re-deriving the layout.
// Signature stable (returns Option); `query-source-info` off
// short-circuits to None so a `codec-request` subset that does not
// compose querier provenance carries no source-info decode path.
#[cfg(all(feature = "request-query", feature = "alloc"))]
fn extract_query_source_info(query: &QueryOwned) -> Option<crate::sample::SourceInfo> {
    #[cfg(not(feature = "query-source-info"))]
    {
        let _ = query;
        None
    }
    #[cfg(feature = "query-source-info")]
    {
        let exts = query.extensions.as_option().map(core::ops::Deref::deref)?;
        crate::sample::extract_source_info(exts)
    }
}

// R311y248 — project the querier's VALUE ext (id 0x03 ENC_ZBUF, the attached
// payload + encoding, the "Q_B / Q_E" wire slots) into `(encoding, payload)`.
// The value ext body is a `_z_value_t` = encoding || payload; the shared
// `crate::query_value_ext` SSOT decodes it (the same module the querier-side
// stamping uses). Signature stable (returns Option); `query-value` off
// short-circuits to None so a `codec-request` subset that does not compose
// querier values carries no value decode path.
#[cfg(all(feature = "request-query", feature = "alloc"))]
fn extract_query_value_parts(query: &QueryOwned) -> Option<crate::encoding::ValueParts<'_>> {
    #[cfg(not(feature = "query-value"))]
    {
        let _ = query;
        None
    }
    #[cfg(feature = "query-value")]
    {
        let exts = query.extensions.as_option().map(core::ops::Deref::deref)?;
        crate::query_value_ext::decode_query_value_ext_parts(exts)
    }
}

/// [`extract_query_value_parts`] with the encoding as an owned hint.
#[cfg(all(feature = "request-query", feature = "alloc"))]
fn extract_query_value(query: &QueryOwned) -> Option<(crate::sample::EncodingHint, &[u8])> {
    #[cfg(not(feature = "query-value"))]
    {
        let _ = query;
        None
    }
    #[cfg(feature = "query-value")]
    {
        let exts = query.extensions.as_option().map(core::ops::Deref::deref)?;
        crate::query_value_ext::decode_query_value_ext(exts)
    }
}

/// [`extract_query_attachment`] as the shareable value it is held in: the range of
/// the frame the query arrived in, a second reference to its storage and not a copy.
///
/// `None` when there is no attachment, and also when the bytes are not a range of
/// lent storage (a query built in this process, or decoded with no frame to share),
/// because there is then nothing to share and the borrowed form reads the same bytes.
/// Without `rx-shared-bytes` there is no storage to share, and this is always `None`.
#[cfg(all(feature = "request-query", feature = "alloc"))]
fn extract_query_attachment_shared(query: &QueryOwned) -> Option<crate::link::RxBytes> {
    #[cfg(all(feature = "query-attachment", feature = "rx-shared-bytes"))]
    {
        use crate::wire::parts::QueryExtEntryOwnedVariant;
        use wz_codecs::query_ext_body::QueryExtBodyVariantIn;
        // The entry `decode_attachment_ext` reads: the one of the attachment's
        // identity, with a plain ZBuf body.
        let ext = crate::ext_view::last_by_eid(
            query.extensions.as_option().map(core::ops::Deref::deref)?,
            crate::ext_header::body_eid::QUERY_ATTACHMENT,
        )?;
        if let QueryExtEntryOwnedVariant::Default(arm) = &ext.body {
            if let QueryExtBodyVariantIn::CodecZenohExtZbuf(z) = &arm.body().body {
                let bytes = z.value.as_rx_bytes();
                return bytes.is_shared().then(|| bytes.clone());
            }
        }
        None
    }
    #[cfg(not(all(feature = "query-attachment", feature = "rx-shared-bytes")))]
    {
        let _ = query;
        None
    }
}

/// [`extract_query_value`] as the shareable value it is held in: the payload is the
/// range of the frame the query arrived in that follows the value's encoding, a
/// second reference to the frame's storage and not a copy.
///
/// `None` in the cases [`extract_query_attachment_shared`] is, and also when the
/// value is not the plain shape (a list of slices after a shared-memory marker is
/// read through the resolver by the dispatcher, not here).
#[cfg(all(feature = "request-query", feature = "alloc"))]
fn extract_query_value_shared(
    query: &QueryOwned,
) -> Option<(crate::sample::EncodingHint, crate::link::RxBytes)> {
    #[cfg(all(feature = "query-value", feature = "rx-shared-bytes"))]
    {
        use crate::wire::parts::QueryExtEntryOwnedVariant;
        use wz_codecs::query_value_zbuf::QueryValueZbufAfterShm;
        // The entry `decode_query_value_ext` reads: the one of the value's identity.
        let ext = crate::ext_view::last_by_eid(
            query.extensions.as_option().map(core::ops::Deref::deref)?,
            crate::ext_header::body_eid::QUERY_VALUE,
        )?;
        if let QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(z) = &ext.body {
            if let QueryValueZbufAfterShm::NotAfterShm { value } = &z.after_shm {
                // The payload the value's codec read after its encoding, held as the range of
                // the frame it lies in: the bytes `decode_query_value_ext` lends.
                let payload = value.payload.as_rx_bytes();
                if !payload.is_shared() {
                    return None;
                }
                let encoding = crate::sample::EncodingHint::from_codec(&value.encoding);
                return Some((encoding, payload.clone()));
            }
        }
        None
    }
    #[cfg(not(all(feature = "query-value", feature = "rx-shared-bytes")))]
    {
        let _ = query;
        None
    }
}

/// Stable handle returned by `QueryableRegistry::register` so the
/// caller can later unregister the queryable without re-keying on
/// the keyexpr pattern (duplicate-pattern queryables are explicitly
/// allowed: e.g. a metrics responder and a domain responder on the
/// same keyexpr).
///
/// The id is also the `DeclQueryable.id` the session announces the
/// queryable under, so it is a `u32`, the width of upstream's `EntityId`
/// (`commons/zenoh-protocol/src/network/declare.rs` @
/// `pub type QueryableId = EntityId;`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueryableId(u32);

impl QueryableId {
    /// The declaration id the queryable is announced under on the wire.
    /// The registry assigns ids in order from one session-local counter, so
    /// the value is not stable across runs.
    pub fn entity_id(self) -> u32 {
        self.0
    }

    /// [`entity_id`](Self::entity_id), widened for the callers that carry a
    /// declaration id as the wire's z64.
    pub fn as_u64(self) -> u64 {
        u64::from(self.0)
    }
}

// R311gb (Track 2) — the queryable table is the no-alloc control plane
// (un-gated from `codec-request` / `alloc`): the table + per-row
// pattern + matching + the borrowed no-heap fire (`dispatch_borrowed`)
// compile on the MCU profile. Only the wire-dispatch entry points that
// consume an owned `wz_codecs::query::Query` (`dispatch_request` /
// `local_query`) and the owned reply accumulator (`QueryReply` /
// `QueryResponder`) stay `all(codec-request, alloc)` / `alloc`-gated.
// This brings the queryable side in line with `SubscriberRegistry`,
// whose control plane is likewise always-compiled.
struct Queryable<C, P: Storage = Profile> {
    id: QueryableId,
    /// R311gb (Track 2) — the canonical keyexpr pattern, kept as the policy keeps a row's key
    /// ([`Storage::Key`]): inline in the row on the static policy, a block of the session's key
    /// arena on the lent one. Matching reads it as text at dispatch time rather than keeping a
    /// pre-split owned `Vec<String>`. A pattern with an empty chunk (`a//b`) is stored as
    /// written and matches nothing; `*` (single-chunk wildcard), `**` (zero-or-more-chunk
    /// wildcard), and `$*` intra-chunk substring wildcards (R220) match via the shared
    /// [`crate::keyexpr_match`] matchers.
    pattern: P::Key,
    /// What is true of [`Self::pattern`] (a wildcard, a key the matchers accept), read once when
    /// the queryable is declared: the pattern does not change, so a match does not scan it.
    pattern_facts: crate::keyexpr_match::KeyFacts,
    /// R223 — locality filter applied before the callback fires.
    /// Identical semantics to
    /// [`crate::pubsub::SubscriberRegistry`] —
    /// `dispatch_request` consults `allows_remote()` since every
    /// Request reaching it has been parsed off the wire.
    allowed_origin: crate::locality::Locality,
    /// The links the queryable answers, read beside its locality where the faces share the table.
    links: RowLinks,
    /// Whether this queryable declared itself COMPLETE (it can fully answer
    /// its keyexpr on its own) — zenoh's `Queryable.complete` /
    /// [`crate::queryable_info::QueryableInfo::complete`]. The responder-side
    /// operand of zenoh's local `handle_query` filter
    /// `(queryable.complete || target != AllComplete)`
    /// (`zenoh/src/api/session.rs:2430`): an `AllComplete`-targeted query
    /// reaches ONLY complete queryables; every other target reaches all
    /// matching queryables regardless of this flag. Set at register time from
    /// the same declaration that stamps the wire `QueryableInfo` ext — the
    /// local dispatch table and the wire declaration agree by construction.
    complete: bool,
    /// R311gb-3b — the query-dispatch sink (DIP seam). `C = BoxedQuerySink`
    /// on AP (heap closure), a consumer-supplied closed `enum` on MCU.
    sink: C,
}

/// A queryable's row as the matcher reads it: its id, its pattern and what [`KeyFacts`] read of
/// the pattern when it was declared, the origins it answers and whether it declared itself
/// complete.
///
/// [`KeyFacts`]: crate::keyexpr_match::KeyFacts
#[derive(Clone, Copy)]
pub(crate) struct QueryableRef<'a> {
    /// Read only by the answer to an Interest, which only a heap build that can send a
    /// queryable's declaration and its `Final` sends.
    #[cfg(all(
        feature = "alloc",
        feature = "declare-queryable",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    pub(crate) id: u64,
    pub(crate) pattern: &'a str,
    pub(crate) facts: crate::keyexpr_match::KeyFacts,
    pub(crate) origin: crate::locality::Locality,
    /// The faces a peer's query reaches the row through, and its declaration is told to.
    pub(crate) links: RowLinks,
    pub(crate) complete: bool,
}

impl QueryableRef<'_> {
    /// R311gb (Track 2) — the shared match SSOT for every fire of a queryable table (the wire
    /// fan-out, the no-heap borrowed fire): does this queryable's pattern match `keyexpr` under
    /// the locality predicate of `heard` (and, of a peer's query, the links of its face) AND the
    /// query `target`? A pattern and a keyexpr with no
    /// wildcard are compared as text; otherwise the bounded pattern is split into a stack chunk
    /// view (no heap), and a pattern whose canonical form exceeds
    /// [`MAX_KEYEXPR_CHUNKS`](crate::keyexpr_match::MAX_KEYEXPR_CHUNKS) chunks (cannot happen for
    /// a pattern admitted at register time) is treated as a non-match rather than a truncated
    /// match.
    ///
    /// The three conjuncts mirror zenoh's local `handle_query` filter
    /// (`zenoh/src/api/session.rs:2427-2431`): locality
    /// (`origin == Any || local == (origin == SessionLocal)`), completeness /
    /// target (`self.complete || target != AllComplete`), and keyexpr
    /// intersection. `target` is `None` for the never-transmitted BestMatching
    /// default (and for `All`); only a `Some(AllComplete)` query is filtered
    /// down to the complete queryables — matching zenoh, where BestMatching /
    /// All reach every locally-matching queryable regardless of completeness.
    fn reaches(
        &self,
        keyexpr: &str,
        keyexpr_facts: crate::keyexpr_match::KeyFacts,
        heard: HeardFrom,
        target: Option<QueryTarget>,
    ) -> bool {
        let allowed = match heard {
            HeardFrom::Peer(face) => self.origin.allows_remote() && self.links.admits(face),
            HeardFrom::Session => self.origin.allows_local(),
        };
        if !allowed {
            return false;
        }
        // zenoh session.rs:2430 — `queryable.complete || target != AllComplete`.
        if !self.complete && target == Some(QueryTarget::AllComplete) {
            return false;
        }
        // A query reaches a queryable iff their keyexprs INTERSECT (zenoh query routing): the
        // query selector may carry wildcards itself, so it cannot be read as a literal key.
        crate::keyexpr_match::keyexpr_intersects_text_with(
            self.pattern,
            self.facts,
            keyexpr,
            keyexpr_facts,
        )
    }
}

/// The rows of a table of the session's queryables, as a query is matched against them: the
/// registry's list and the table set's slot map both implement it, so both deliver through the
/// same functions, each compiled for its own rows (`docs/c-abi-l3-tables.md`).
pub(crate) trait QueryableRows {
    /// What a matched queryable is asked through.
    type Sink;
    /// The id the table gives a queryable's row, which a delivery names it by.
    type RowId: Copy;

    /// Hand `f` each row with its id and its sink, in the table's order: the sink shared where
    /// calls of the row read it where it lies, exclusively where only the table's holder reaches
    /// it ([`RowAccess`](crate::sink::RowAccess)).
    fn each_row_mut<
        F: FnMut(QueryableRef<'_>, Self::RowId, crate::sink::RowAccess<'_, Self::Sink>),
    >(
        &mut self,
        f: F,
    );

    /// Whether `f` holds for any row, asked in the table's order until it does.
    #[cfg(feature = "storage-profile")]
    fn any_row<F: FnMut(QueryableRef<'_>) -> bool>(&self, f: F) -> bool;
}

impl<C, P: Storage> QueryableRows for BoundedVec<Queryable<C, P>, { caps::MAX_QUERYABLES }, P> {
    type Sink = C;
    type RowId = QueryableId;

    fn each_row_mut<F: FnMut(QueryableRef<'_>, QueryableId, crate::sink::RowAccess<'_, C>)>(
        &mut self,
        mut f: F,
    ) {
        for queryable in self.iter_mut() {
            let row = QueryableRef {
                #[cfg(all(
                    feature = "alloc",
                    feature = "declare-queryable",
                    any(feature = "liveliness-token", feature = "declare-subscriber")
                ))]
                id: queryable.id.as_u64(),
                pattern: &queryable.pattern,
                facts: queryable.pattern_facts,
                origin: queryable.allowed_origin,
                links: queryable.links,
                complete: queryable.complete,
            };
            f(
                row,
                queryable.id,
                crate::sink::RowAccess::Held(&mut queryable.sink),
            );
        }
    }

    #[cfg(feature = "storage-profile")]
    fn any_row<F: FnMut(QueryableRef<'_>) -> bool>(&self, mut f: F) -> bool {
        self.iter().any(|queryable| {
            f(QueryableRef {
                #[cfg(all(
                    feature = "alloc",
                    feature = "declare-queryable",
                    any(feature = "liveliness-token", feature = "declare-subscriber")
                ))]
                id: queryable.id.as_u64(),
                pattern: &queryable.pattern,
                facts: queryable.pattern_facts,
                origin: queryable.allowed_origin,
                links: queryable.links,
                complete: queryable.complete,
            })
        })
    }
}

/// Hand `deliver` the id and the sink of each row of `rows` a query on `keyexpr` reaches
/// ([`QueryableRef::reaches`]), in the table's order: how many.
pub(crate) fn fire_queryables<
    R: QueryableRows,
    D: FnMut(R::RowId, crate::sink::RowAccess<'_, R::Sink>),
>(
    rows: &mut R,
    keyexpr: &str,
    keyexpr_facts: crate::keyexpr_match::KeyFacts,
    heard: HeardFrom,
    target: Option<QueryTarget>,
    mut deliver: D,
) -> usize {
    let mut fired: usize = 0;
    rows.each_row_mut(|row, id, sink| {
        if row.reaches(keyexpr, keyexpr_facts, heard, target) {
            deliver(id, sink);
            fired = fired.saturating_add(1);
        }
    });
    fired
}

/// Whether a row of `rows` a query of the session itself on `query_keyexpr` would reach: the
/// session-local half of a querier's matching verdict ([`QueryableRegistry::has_local_matching`]
/// says which rows count).
#[cfg(feature = "storage-profile")]
pub(crate) fn any_local_queryable<R: QueryableRows>(
    rows: &R,
    query_keyexpr: &str,
    require_complete: bool,
) -> bool {
    // On the fixed backing a keyexpr or a pattern deeper than the chunk
    // bound matches nothing — the same conservative answer the sibling
    // registries give an over-deep target; the matcher applies it.
    rows.any_row(|queryable| {
        if !queryable.origin.allows_local() {
            return false;
        }
        if require_complete && !queryable.complete {
            return false;
        }
        if require_complete {
            #[cfg(feature = "keyexpr-includes")]
            {
                crate::keyexpr_canon::keyexpr_includes_as_canon(queryable.pattern, query_keyexpr)
            }
            // Unreachable in any build that can ask: `session-matching`
            // forwards `keyexpr-includes`, and only a matching poll
            // passes `require_complete`. See the sibling note in
            // `declare::remote::reach_of`.
            #[cfg(not(feature = "keyexpr-includes"))]
            {
                false
            }
        } else {
            crate::keyexpr_match::keyexpr_intersects(queryable.pattern, query_keyexpr)
        }
    })
}

/// [`any_local_queryable`] over every row, whatever origin it accepts.
#[cfg(all(feature = "storage-profile", feature = "shared-application-half"))]
pub(crate) fn any_local_queryable_any_origin<R: QueryableRows>(
    rows: &R,
    query_keyexpr: &str,
    require_complete: bool,
) -> bool {
    rows.any_row(|queryable| {
        if require_complete {
            // `shared-application-half` holds no watch without `session-matching`, which
            // forwards `keyexpr-includes`; see `any_local_queryable`.
            #[cfg(feature = "keyexpr-includes")]
            {
                queryable.complete
                    && crate::keyexpr_canon::keyexpr_includes_as_canon(
                        queryable.pattern,
                        query_keyexpr,
                    )
            }
            #[cfg(not(feature = "keyexpr-includes"))]
            {
                false
            }
        } else {
            crate::keyexpr_match::keyexpr_intersects(queryable.pattern, query_keyexpr)
        }
    })
}

/// Send through `sink` the interest-response chain a peer through the face of `to` is owed for
/// its QUERYABLE `Interest` `interest_id` on `pattern` (`None` asks every key), out of `rows`:
/// one declaration stamped with the interest's id for each queryable whose links admit `to` and
/// whose key meets the Interest's, or for an AGGREGATE Interest one under the Interest's own key
/// (the id of the first match, complete where any match is), then the `Final`, sent even when
/// nothing matched so the peer's CURRENT Interest ends. A chain whose link refuses a declaration
/// ends there with no `Final`, which would tell the peer it was told every queryable. Nothing is
/// staged: the chain is read off the table as it stands when the face's drain sends it. How many
/// declarations.
///
/// This is the queryable twin of the subscriber chain
/// (`crate::pubsub::SubscriberRegistry::respond_to_subscriber_interest_borrowed`)
/// and exists for the same reason. A zenoh-pico QUERIER arms a write filter
/// per `z_declare_querier` (`net/filtering.c` @ `_z_write_filter_create`) and
/// silently drops every query it is handed until the filter observes a
/// matching `DeclQueryable` CARRYING THE ID OF ITS INTEREST: a declaration
/// that reached it unsolicited, earlier, opens the filter only if it was
/// processed before the filter was created, and the two are processed on
/// different threads. A session that never answers the interest therefore
/// serves a querier only when it happens to win that race, and the querier
/// then waits for a reply to a query that was never sent.
///
/// Only the CURRENT half is answered here: a peer that asks for the
/// queryables to come (FUTURE) is told of the ones declared later by the
/// unsolicited push every declaration already makes.
///
/// `pattern` is the interest's keyexpr (`None` = match-all). An AGGREGATE
/// interest (pico client queriers always are) gets ONE reply, carrying the
/// INTEREST's keyexpr, when any queryable reaches it: the peer associates an
/// aggregate interest's replies by key equality
/// (`session/interest.c:274-276`), so a wildcard queryable's own key would
/// match nothing. Its `complete` is the merge of the matching queryables'. A
/// non-aggregate interest gets one reply per matching queryable, with its own
/// key. Only queryables that accept a REMOTE origin are visible to a peer.
#[cfg(all(
    feature = "alloc",
    feature = "declare-queryable",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
pub(crate) fn answer_queryable_interest<R: QueryableRows, S: DeclareReplySink + ?Sized>(
    rows: &R,
    interest_id: u64,
    pattern: Option<&str>,
    aggregate: bool,
    to: FaceLink,
    sink: &S,
) -> usize {
    let interest_key = pattern.unwrap_or("**");
    let mut declared = 0usize;
    let mut merged: Option<(u64, bool)> = None;
    let mut refused = false;
    rows.any_row(|queryable| {
        if !queryable.origin.allows_remote()
            || !queryable.links.admits(to)
            || !crate::keyexpr_match::keyexpr_intersects(queryable.pattern, interest_key)
        {
            return false;
        }
        if aggregate {
            merged = Some(match merged {
                Some((id, complete)) => (id, complete || queryable.complete),
                None => (queryable.id, queryable.complete),
            });
        } else {
            refused = sink
                .send_declare_queryable_reply(
                    queryable.id,
                    queryable.pattern,
                    queryable.complete,
                    interest_id,
                )
                .is_err();
            declared = declared.saturating_add(usize::from(!refused));
        }
        refused
    });
    if let Some((queryable_id, complete)) = merged {
        refused = sink
            .send_declare_queryable_reply(queryable_id, interest_key, complete, interest_id)
            .is_err();
        declared = declared.saturating_add(usize::from(!refused));
    }
    if !refused {
        let _ = sink.send_declare_final_reply(interest_id);
    }
    declared
}

/// The session's own queryables, as the paths that ask them and answer for them read them: the
/// session-local half of a querier's matching verdict, the answer to a peer's queryable Interest,
/// and the sinks a query on a key reaches. Implemented by the queryable registry
/// ([`QueryableRegistry`]) and by the session's one table set
/// ([`crate::session_tables::SessionTables`]), over the same functions, so the fan-out a query
/// is delivered by serves either.
pub trait LocalQueryables {
    /// What a matched queryable is asked through, with the context the dispatch is handed
    /// (`QueryDelivered`): the row's own record of its queryable.
    type Sink;
    /// The id the table gives a queryable's row, which a delivery names it by.
    type RowId: Copy;

    /// Whether a queryable a query of the session itself on `query_keyexpr` would reach is held,
    /// under the querier's `require_complete`
    /// ([`QueryableRegistry::has_local_matching`] says which count).
    #[cfg(feature = "storage-profile")]
    fn has_local_queryable(&self, query_keyexpr: &str, require_complete: bool) -> bool;

    /// [`Self::has_local_queryable`] counting every queryable whatever origin it accepts: the
    /// local half of a matching criterion that counts as zenoh's session does.
    #[cfg(all(feature = "storage-profile", feature = "shared-application-half"))]
    fn has_local_queryable_any_origin(&self, query_keyexpr: &str, require_complete: bool) -> bool;

    /// Send through `sink` the interest-response chain a peer's QUERYABLE `Interest` is owed
    /// (this module's `answer_queryable_interest` says what it is): how many declarations.
    #[cfg(all(
        feature = "alloc",
        feature = "declare-queryable",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    fn answer_queryable_interest<S: DeclareReplySink + ?Sized>(
        &self,
        interest_id: u64,
        pattern: Option<&str>,
        aggregate: bool,
        to: FaceLink,
        sink: &S,
    ) -> usize
    where
        Self: Sized;

    /// Hand `deliver` the id and the sink of each queryable a query on `keyexpr` (whose
    /// [`KeyFacts`] are `keyexpr_facts`) reaches from `heard`, a peer through a face or the
    /// session itself, under the query's `target`, in the table's order: how many.
    ///
    /// [`KeyFacts`]: crate::keyexpr_match::KeyFacts
    fn fire_matching_queryables<D: FnMut(Self::RowId, crate::sink::RowAccess<'_, Self::Sink>)>(
        &mut self,
        keyexpr: &str,
        keyexpr_facts: crate::keyexpr_match::KeyFacts,
        heard: HeardFrom,
        target: Option<QueryTarget>,
        deliver: D,
    ) -> usize
    where
        Self: Sized;
}

impl<C, P: Storage, I> LocalQueryables for QueryableRegistry<C, P, I> {
    type Sink = C;
    type RowId = QueryableId;

    #[cfg(feature = "storage-profile")]
    fn has_local_queryable(&self, query_keyexpr: &str, require_complete: bool) -> bool {
        any_local_queryable(&self.queryables, query_keyexpr, require_complete)
    }

    #[cfg(all(feature = "storage-profile", feature = "shared-application-half"))]
    fn has_local_queryable_any_origin(&self, query_keyexpr: &str, require_complete: bool) -> bool {
        any_local_queryable_any_origin(&self.queryables, query_keyexpr, require_complete)
    }

    #[cfg(all(
        feature = "alloc",
        feature = "declare-queryable",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    fn answer_queryable_interest<S: DeclareReplySink + ?Sized>(
        &self,
        interest_id: u64,
        pattern: Option<&str>,
        aggregate: bool,
        to: FaceLink,
        sink: &S,
    ) -> usize {
        answer_queryable_interest(&self.queryables, interest_id, pattern, aggregate, to, sink)
    }

    fn fire_matching_queryables<D: FnMut(QueryableId, crate::sink::RowAccess<'_, C>)>(
        &mut self,
        keyexpr: &str,
        keyexpr_facts: crate::keyexpr_match::KeyFacts,
        heard: HeardFrom,
        target: Option<QueryTarget>,
        deliver: D,
    ) -> usize {
        fire_queryables(
            &mut self.queryables,
            keyexpr,
            keyexpr_facts,
            heard,
            target,
            deliver,
        )
    }
}

/// A table lent exclusively is asked as the table: what a set of tables that hands its own
/// queryables out as a reference (`QueryTables::queries_mut`) lends.
impl<L: LocalQueryables> LocalQueryables for &mut L {
    type Sink = L::Sink;
    type RowId = L::RowId;

    #[cfg(feature = "storage-profile")]
    fn has_local_queryable(&self, query_keyexpr: &str, require_complete: bool) -> bool {
        (**self).has_local_queryable(query_keyexpr, require_complete)
    }

    #[cfg(all(feature = "storage-profile", feature = "shared-application-half"))]
    fn has_local_queryable_any_origin(&self, query_keyexpr: &str, require_complete: bool) -> bool {
        (**self).has_local_queryable_any_origin(query_keyexpr, require_complete)
    }

    #[cfg(all(
        feature = "alloc",
        feature = "declare-queryable",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    fn answer_queryable_interest<S: DeclareReplySink + ?Sized>(
        &self,
        interest_id: u64,
        pattern: Option<&str>,
        aggregate: bool,
        to: FaceLink,
        sink: &S,
    ) -> usize {
        (**self).answer_queryable_interest(interest_id, pattern, aggregate, to, sink)
    }

    fn fire_matching_queryables<D: FnMut(Self::RowId, crate::sink::RowAccess<'_, Self::Sink>)>(
        &mut self,
        keyexpr: &str,
        keyexpr_facts: crate::keyexpr_match::KeyFacts,
        heard: HeardFrom,
        target: Option<QueryTarget>,
        deliver: D,
    ) -> usize {
        (**self).fire_matching_queryables(keyexpr, keyexpr_facts, heard, target, deliver)
    }
}

/// Body arm for a `QueryReply::Reply` — mirrors zenoh-pico's
/// `_z_reply` inner `_z_push_body_t` dispatch on `_z_is_put` (Put
/// path = data Reply; Del path = delete-keyexpr Reply).
// R311gb (Track 2) — owned reply body (`Vec<u8>` payload), `alloc`-gated.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyBody {
    /// Standard data reply. Payload bytes are the application
    /// payload the queryable wants to return; encoded as the inner
    /// `MsgPut` body of the Reply.
    Put(Vec<u8>),
    /// R3062 -- a data reply whose payload is a buffer of shared memory. On the wire it is the
    /// same inner `MsgPut` with its payload a descriptor and the marker in the body chain, when
    /// the face negotiated shared memory ([`QueryReply::into_response_shm`]), and the buffer's
    /// bytes when it did not ([`QueryReply::into_response`], which cannot know). A requester of
    /// the same session is handed the chunk.
    #[cfg(feature = "transport-shm")]
    PutShared(crate::extshm::ShmSendHandle),
    /// Delete-keyexpr reply. No payload bytes (the inner `MsgDel`
    /// body carries only a header + optional timestamp + ext chain).
    /// Used by queryables whose semantic is "the value at this
    /// keyexpr no longer exists / has been cleared".
    Del,
}

/// One outbound Reply or Err record produced by a queryable callback.
/// The registry accumulates these into a caller-owned `Vec` so the
/// runtime (R121j-5c) can wire each entry through the corresponding
/// `ResponseReplyBuilder` / `crate::response_build::ResponseErrBuilder` + the
/// `encode_frame_with_response` envelope helper.
///
/// The optional `responder` tuple — set via
/// `QueryResponder::with_responder` before any send_*/send_err call —
/// propagates onto the wire as the Response-envelope-level responder
/// extension (zenoh-pico ext_id 0x03 ZBUF; see
/// `crate::session_glue::ResponseReplyBuilder::responder`). Same shape
/// for Reply and Err paths since the ext lives on the outer Response,
/// not the inner Reply / Err body.
// R311gb (Track 2) — owned reply accumulator record (`String` keyexpr +
// `Vec<u8>` payload + `responder` bytes), `alloc`-gated; one specific
// `ReplyOut` sink (`QueryResponder`) stages these for the AP wire path.
#[cfg(feature = "alloc")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryReply {
    /// Successful reply — typed as Put or Del per [`ReplyBody`].
    Reply {
        /// Echo of the inbound Request.rid so the requester
        /// correlates this reply with their pending `z_get`.
        rid: crate::wire_id::RequestId,
        /// Resolved keyexpr literal the inbound Request matched
        /// against. Echoed back as the Reply's keyexpr in literal
        /// form (`mapping_id = 0`, `suffix = Some(literal)`).
        keyexpr_literal: String,
        /// Reply body arm (Put or Del).
        body: ReplyBody,
        /// Optional value encoding carried on the inner `MsgPut` (the
        /// `_Z_FLAG_Z_P_E` E-flag). `None` emits no encoding; `Some` serves
        /// the stored value's encoding back so a querier renders it exactly
        /// as published — zenoh `q.reply(..).encoding(entry.encoding)`
        /// (`storages_mgt/service.rs:575-577`). Threaded into
        /// `crate::response_build::ResponseReplyBuilder::encoding`.
        encoding: Option<EncodingHint>,
        /// Optional value timestamp carried on the inner `MsgPut` (the
        /// `_Z_FLAG_Z_P_T` T-flag). `None` emits no timestamp; `Some`
        /// stamps the version the reply carries — what a `History::All`
        /// storage uses so a querier can order the versions it replies
        /// (zenoh `q.reply(..).timestamp(entry.timestamp)`,
        /// `storages_mgt/service.rs:575-577 (wildcard) / :609-611 (non-wild)`). Threaded into
        /// `crate::response_build::ResponseReplyBuilder::timestamp`.
        timestamp: Option<TimestampHint>,
        /// Optional `(zid bytes, eid)` carried as the envelope-level
        /// responder ext on the emitted Response. `None` skips the ext;
        /// `Some` packs the bytes via
        /// `crate::session_glue::ResponseReplyBuilder::responder`.
        responder: Option<(Vec<u8>, u32)>,
        /// Optional opaque attachment carried on the inner `MsgPut` body
        /// extension chain (the push-body attachment ext, id 0x03 — the
        /// SAME wire mechanism a pubsub Put attachment rides, because a
        /// Reply's body IS a Put push-body; zenoh-pico `_z_push_body_encode`
        /// emits it at `message.c:295-298`, reached from `_z_reply_encode`
        /// at `message.c:517`). `None` emits no attachment ext; `Some` serves
        /// a side-band the querier reads back — what the storage **aligner**
        /// carries its serialized `AlignmentReply` on (zenoh
        /// `q.reply(..).attachment(bincode(reply))`,
        /// `replication/core/aligner_query.rs:340-358`). Put-only (zenoh-pico
        /// gates `has_attachment` on `_is_put`), so it rides the Put arm even
        /// for a value-less metadata reply (an empty-payload Put). Threaded
        /// into `crate::response_build::ResponseReplyBuilder::attachment`.
        attachment: Option<Vec<u8>>,
        /// Optional inner-body `source_info` ext (id 0x01: `(zid, eid, sn)`)
        /// carried on the inner Put/Del body. `None` emits no source_info
        /// ext; `Some` stamps the sample's source identity so a recovery
        /// querier (an `ext-pubsub-advanced-subscriber`) can re-key /
        /// reorder a retransmitted sample — what an
        /// [`ext-pubsub-advanced-cache`](crate) recovery reply carries
        /// (zenoh replies the cached `Sample` whole, so its `SourceInfo`
        /// rides back). Emitted iff `reply-source-info` is on (the
        /// advanced-recovery gate); threaded into
        /// `crate::response_build::ResponseReplyBuilder::source_info`.
        source_info: Option<SourceInfo>,
        /// R2594 — the Response-envelope `ext_qos` this reply goes out with.
        /// Staged from the responder, which holds its QUERY's QoS: upstream's
        /// reply builders start from `query.inner.qos`
        /// (`zenoh/src/api/builders/reply.rs` @ `qos: query.inner.qos.into(),`).
        /// `QosLevel::DEFAULT` emits no extension. Threaded into
        /// `ResponseReplyBuilder::qos` (a code span: that builder needs
        /// `codec-response`, which this staging type does not).
        qos: QosLevel,
        /// The timestamp stack the Response goes out with (extension `0x7`): the stack of the
        /// query it answers, and the interception of the node that replies. `None` is a reply
        /// that is not instrumented.
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack: Option<crate::ts_stack::TsStack>,
    },
    /// Error reply — `MID = _Z_MID_Z_ERR(0x05)`. The `encoding` tuple
    /// (id, optional schema) maps onto
    /// [`crate::response_build::ResponseErrBuilder::encoding`] at frame-emit time. `payload`
    /// is the application-level error blob (often a UTF-8 message
    /// but no wire-level encoding is mandated).
    ///
    /// R311y315 — gated on `query-reply-err`, the atom whose contract is
    /// "no Err-form reply is emitted in a build without it". `QueryReply`
    /// is the SEND staging type, so gating the variant makes that
    /// contract hold by construction rather than by convention: with the
    /// feature off there is no value to stage, so neither the wire drain
    /// ([`Self::into_response`]) nor the loopback projection
    /// (`From<QueryReply> for InboundReply`) can reach an Err. The
    /// RECEIVE side is a different type and stays unconditional — a
    /// foreign peer may send us an Err regardless of our own build, and
    /// [`crate::reply::InboundReplyBody::Err`] must always decode it.
    #[cfg(feature = "query-reply-err")]
    Err {
        rid: crate::wire_id::RequestId,
        keyexpr_literal: String,
        encoding: Option<(u32, Option<Vec<u8>>)>,
        payload: Vec<u8>,
        /// Optional `(zid bytes, eid)` carried as the envelope-level
        /// responder ext on the emitted Response. Mirror of
        /// [`Self::Reply::responder`] — same shape, same wire slot.
        responder: Option<(Vec<u8>, u32)>,
        /// R2594 — mirror of [`Self::Reply::qos`]: upstream's Err reply is
        /// seeded from the query's QoS the same way.
        qos: QosLevel,
        /// Mirror of [`Self::Reply::ts_stack`].
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack: Option<crate::ts_stack::TsStack>,
    },
}

/// The descriptor a reply is to go out as, when it is to go out as one (R3062). Without
/// `transport-shm` there is none to name and the option is the uninhabited one, so the same
/// signature serves both builds and no site has to spell the difference.
#[cfg(all(
    feature = "alloc",
    feature = "codec-response",
    feature = "transport-shm"
))]
type ShmDescriptorArg = Option<crate::extshm::ShmDescriptor>;
#[cfg(all(
    feature = "alloc",
    feature = "codec-response",
    not(feature = "transport-shm")
))]
type ShmDescriptorArg = Option<core::convert::Infallible>;

#[cfg(feature = "alloc")]
impl QueryReply {
    /// The owned record of a reply described by borrowed parts
    /// ([`crate::reply_stage::ReplyParts`]): the one place a described reply becomes
    /// a [`QueryReply`], for a caller that keeps it past the call that wrote it.
    pub fn from_parts(parts: &crate::reply_stage::ReplyParts<'_>) -> Self {
        use crate::reply_stage::{PartsBody, PartsKind};
        let keyexpr_literal = String::from(parts.keyexpr);
        let responder = parts.responder.map(|(zid, eid)| (zid.to_vec(), eid));
        match &parts.kind {
            PartsKind::Reply {
                body,
                encoding,
                timestamp,
                attachment,
                source_info,
            } => QueryReply::Reply {
                rid: parts.rid,
                keyexpr_literal,
                body: match body {
                    PartsBody::Put(payload) => ReplyBody::Put(payload.to_vec()),
                    PartsBody::Del => ReplyBody::Del,
                    #[cfg(feature = "transport-shm")]
                    PartsBody::Shared(handle) => ReplyBody::PutShared((*handle).clone()),
                },
                encoding: encoding.map(|e| EncodingHint {
                    packed_id: e.packed_id,
                    schema: e.schema.map(|schema| schema.to_vec()),
                }),
                timestamp: timestamp.and_then(|ts| TimestampHint::new(ts.time, ts.zid)),
                responder,
                attachment: attachment.map(|attachment| attachment.to_vec()),
                source_info: source_info.cloned(),
                qos: parts.qos,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: parts.ts_stack.cloned(),
            },
            #[cfg(feature = "query-reply-err")]
            PartsKind::Err { encoding, payload } => QueryReply::Err {
                rid: parts.rid,
                keyexpr_literal,
                encoding: encoding.map(|(id, schema)| (id, schema.map(<[u8]>::to_vec))),
                payload: payload.to_vec(),
                responder,
                qos: parts.qos,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: parts.ts_stack.cloned(),
            },
        }
    }

    /// Compose the wire-form `Response` for this Reply / Err using
    /// the existing layered builders. Consumes `self` so the
    /// allocated payload bytes flow directly into the builder
    /// (callers can `take_pending_replies()` and `.into_iter().map(
    /// QueryReply::into_response)` without intermediate clones).
    ///
    /// The Reply keyexpr is emitted in literal form
    /// (`mapping_id = 0` + `suffix = Some(literal)`); this is the
    /// zenoh-pico parity choice for queryables that have not yet
    /// declared a peer-side alias (which is the AP MVP shape — alias
    /// declaration on the responder side is a Phase D+ optimisation).
    ///
    /// R311r — gated on `codec-response`. The Reply staging side
    /// (callback emit + Vec accumulation) compiles unconditionally so
    /// `QueryableRegistry` stays type-ungated; only the wire-emit
    /// terminal step lives behind the codec gate. Callers that hold a
    /// `Vec<QueryReply>` without codec-response cannot convert to
    /// `Response`, which is the textbook honest shape: no codec ⇒ no
    /// wire frame to compose.
    #[cfg(feature = "codec-response")]
    pub fn into_response(self) -> Result<ResponseOwned, CodecError> {
        self.response_with(None)
    }

    /// R3062 -- [`Self::into_response`] for a face that MAY have negotiated shared memory:
    /// `admits` says whether the face takes a buffer of a given protocol as its descriptor (R3065:
    /// a face that negotiated shared memory still admits only the protocols its peer's reader can
    /// resolve, so a buffer of another is sent as its bytes). A reply whose payload is a buffer of
    /// shared memory goes out as the buffer's descriptor when the face admits its protocol, and
    /// the reservation of the reference its receiver will release comes back beside the response;
    /// the caller commits it once the frame has been handed to the link and lets it drop if the
    /// send refused, which returns the reference. Every other reply, and every reply on a face
    /// that does not admit the buffer, is exactly what [`Self::into_response`] builds and comes
    /// back with no reservation.
    ///
    /// The reference is taken BEFORE the response is built, so the chunk cannot be reclaimed
    /// between the two, and given back if the build fails: the reservation is dropped on the
    /// error path like on any other.
    #[cfg(all(feature = "codec-response", feature = "transport-shm"))]
    pub fn into_response_shm(
        self,
        admits: impl Fn(u32) -> bool,
    ) -> Result<
        (
            ResponseOwned,
            Option<alloc::boxed::Box<dyn crate::extshm::ShmReservation>>,
        ),
        CodecError,
    > {
        let reservation = match &self {
            QueryReply::Reply {
                body: ReplyBody::PutShared(handle),
                ..
            } if admits(handle.protocol()) => Some(handle.reserve_for_receiver()),
            _ => None,
        };
        let descriptor = reservation
            .as_ref()
            .map(|reservation| reservation.descriptor());
        let response = self.response_with(descriptor)?;
        Ok((response, reservation))
    }

    /// The buffer of shared memory this reply's payload is, when it is a Put reply of one.
    #[cfg(feature = "transport-shm")]
    pub fn shared_payload(&self) -> Option<&crate::extshm::ShmSendHandle> {
        match self {
            QueryReply::Reply {
                body: ReplyBody::PutShared(handle),
                ..
            } => Some(handle),
            _ => None,
        }
    }

    /// [`Self::into_response`] for a reply that a forwarder sends as the buffer its payload is,
    /// holding the buffer for the faces it sends to: a Put reply of a buffer of shared memory
    /// names `descriptor`, and the forwarder gives each face a reference of its own or the bytes
    /// as it sends. No reference is taken here. Any other reply is what
    /// [`Self::into_response`] builds.
    #[cfg(all(feature = "codec-response", feature = "transport-shm"))]
    pub fn into_response_naming(
        self,
        descriptor: crate::extshm::ShmDescriptor,
    ) -> Result<ResponseOwned, CodecError> {
        self.response_with(Some(descriptor))
    }

    /// The one body of [`Self::into_response`] and [`Self::into_response_shm`]: `descriptor` is
    /// the descriptor of the reply's buffer when it is to go out as one, `None` for the bytes.
    #[cfg(feature = "codec-response")]
    fn response_with(self, descriptor: ShmDescriptorArg) -> Result<ResponseOwned, CodecError> {
        // Without `transport-shm` there is no descriptor to carry and the argument is the
        // uninhabited option, which is never `Some`.
        #[cfg(not(feature = "transport-shm"))]
        let _ = descriptor;
        match self {
            QueryReply::Reply {
                rid,
                keyexpr_literal,
                body,
                encoding,
                timestamp,
                responder,
                attachment,
                source_info,
                qos,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack,
            } => {
                // A reply names its key by its text. An empty text names no key: the bound the
                // wire puts on a key's length refuses it, as it refuses one past the bound.
                let key = crate::wire_key::WireKeyBuf::literal(keyexpr_literal)
                    .ok_or(CodecError::LengthOutOfRange)?;
                let mut builder = match body {
                    ReplyBody::Put(payload) => ResponseReplyBuilder::from_owned(rid, key, payload),
                    // R3062 -- as the descriptor when one was reserved, so the bytes are not
                    // copied into a builder that will not send them; as the buffer's bytes
                    // otherwise, which is what a face that cannot map the segment is owed.
                    #[cfg(feature = "transport-shm")]
                    ReplyBody::PutShared(handle) => match descriptor {
                        Some(descriptor) => ResponseReplyBuilder::from_owned(rid, key, Vec::new())
                            .shm_descriptor(descriptor),
                        None => ResponseReplyBuilder::new(rid, key.as_key(), handle.bytes()),
                    },
                    ReplyBody::Del => {
                        // The payload slot is unused on the Del path
                        // (the builder drops it when reply_del() flips
                        // the inner arm to MsgDel — see
                        // session_glue.rs:3519-3523). Passing an empty
                        // slice here is the natural shape.
                        //
                        // R311y769: the payload is still the only thing the
                        // Del arm drops. The attachment threaded below now
                        // survives, under the Del body's own ext id.
                        ResponseReplyBuilder::from_owned(rid, key, Vec::new()).reply_del()
                    }
                };
                // Thread the per-version value encoding (E-flag) + timestamp
                // (T-flag) onto the inner MsgPut — each emitted iff its
                // policy gate (`pubsub-encoding` / `pubsub-timestamp`) is on
                // (the builder gates the fields). `None` leaves that flag
                // clear, exactly as before.
                if let Some(enc) = encoding {
                    builder = builder.encoding(&enc);
                }
                if let Some(ts) = timestamp {
                    builder = builder.timestamp(&ts);
                }
                // Thread the inner body attachment ext, emitted iff
                // `pubsub-attachment` is on (the builder gates it, and picks
                // the arm's own ext id — Put 0x03, Del 0x02 since R311y769).
                // `None` leaves the body ext chain empty / Z bit clear.
                if let Some(att) = attachment {
                    builder = builder.attachment(&att);
                }
                // Thread the inner-body source_info ext (id 0x01), emitted
                // iff `reply-source-info` is on (the builder gates it). `None`
                // leaves the body source_info-free. What an advanced-recovery
                // cache reply carries so the subscriber re-keys / reorders.
                if let Some(si) = source_info {
                    builder = builder.source_info(&si);
                }
                if let Some((zid, eid)) = responder {
                    builder = builder.responder(&zid, eid);
                }
                #[cfg(feature = "pubsub-ts-stack")]
                if let Some(stack) = &ts_stack {
                    builder = builder.ts_stack(stack);
                }
                builder.qos(qos).build()
            }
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
            } => {
                // An empty text is an Err that names no key (`ReplyParts::with_err_form`).
                let mut builder = if keyexpr_literal.is_empty() {
                    crate::response_build::ResponseErrBuilder::keyless(rid, &payload)
                } else {
                    let key = crate::wire_key::WireKey::literal(&keyexpr_literal)
                        .ok_or(CodecError::LengthOutOfRange)?;
                    crate::response_build::ResponseErrBuilder::new(rid, key, &payload)
                };
                if let Some((id, schema)) = encoding {
                    builder = builder.encoding(id, schema.as_deref());
                }
                if let Some((zid, eid)) = responder {
                    builder = builder.responder(&zid, eid);
                }
                #[cfg(feature = "pubsub-ts-stack")]
                if let Some(stack) = &ts_stack {
                    builder = builder.ts_stack(stack);
                }
                builder.qos(qos).build()
            }
        }
    }
}

/// Short-lived borrow handed to a user `on_query` callback. The
/// callback uses [`Self::send`] / [`Self::send_err`] to push outbound records into the registry-
/// owned `QueryReply` queue. The Responder is dropped before the
/// dispatch loop advances to the next matched queryable, so user
/// closures cannot retain the borrow.
///
/// R311dx — `codec-request`-gated: only `fire_query`
/// constructs a `QueryResponder`, so it shares the registry's gate.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
pub struct QueryResponder<'a> {
    rid: crate::wire_id::RequestId,
    /// The query's keyexpr. Borrowed when the responder is built over the
    /// keyexpr the dispatch already holds (`QueryPeer::fire_projection`),
    /// so a matched queryable that stages nothing costs the heap nothing for it;
    /// owned when a caller hands one in ([`Self::new`]). A staged reply owns its
    /// copy either way.
    keyexpr_literal: LiteralKey<'a>,
    replies: &'a mut dyn StagesReplies,
    /// R121j-3c — optional responder identity attached to every
    /// subsequent send / send_err. `None`
    /// emits no envelope-level responder ext; `Some` stamps the
    /// tuple onto every pushed [`QueryReply`] so
    /// [`QueryReply::into_response`] threads it into
    /// [`ResponseReplyBuilder::responder`] /
    /// [`crate::response_build::ResponseErrBuilder::responder`].
    /// Set via [`Self::with_responder`]; clears via [`Self::clear_responder`].
    ///
    /// Held inline (a `zid` is at most 16 bytes on the wire), so attaching an
    /// identity allocates nothing.
    responder: crate::query_sink::HeldResponder,
    /// R311y834 — which replies THIS query accepts, read off its own selector
    /// parameters exactly as the requester side reads them
    /// ([`crate::reply_acceptance::ReplyKeyExpr::from_parameters`]).
    ///
    /// Only the MODE is stored, not a second keyexpr: the expression to gate
    /// against is `keyexpr_literal`, which this responder already holds because
    /// it is the query's own. That is also why the check is free for the
    /// answers under the query's own key ([`AnswerParts::put`] and kin) — they stage under
    /// `keyexpr_literal` itself, which always intersects itself, so they are
    /// deliberately not routed through the gate.
    accept: ReplyKeyExpr,
    /// What is true of [`Self::keyexpr_literal`], read once where the query's key is made: a reply
    /// keyed as its query (every reply of a node that answers under the key it was asked) is
    /// admitted by these and not by a scan of the same text.
    keyexpr_facts: crate::keyexpr_match::KeyFacts,
    /// R2594 — the QUERY's QoS, stamped onto every reply this responder
    /// stages. Upstream seeds `reply`, `reply_del` and `reply_err` alike from
    /// it (`zenoh/src/api/builders/reply.rs` @ `qos: query.inner.qos.into(),`),
    /// and a remote query's QoS is the `ext_qos` its Request arrived with
    /// ([`crate::declare_ext_qos::read_request_qos`]).
    qos: QosLevel,
    /// The timestamp stack every reply this responder stages goes out with: the stack of the
    /// query, and the interception of the node that replies. Set by [`Self::with_ts_stack`].
    #[cfg(feature = "pubsub-ts-stack")]
    ts_stack: Option<crate::ts_stack::TsStack>,
    /// The clock that stamps a reply the handler gave no timestamp, under the
    /// `reply-auto-timestamp` policy. Set by [`Self::with_reply_clock`]; `None` stamps nothing.
    reply_clock: Option<&'a dyn crate::reply_stage::ReplyClock>,
}

/// The query's keyexpr as a responder holds it: a `Cow`, so a caller that hands one
/// in as a `String` is kept as that, where the build has a heap; the borrow alone where
/// it has none, which is the only form the dispatch builds anyway.
#[cfg(all(feature = "codec-request", feature = "alloc"))]
type LiteralKey<'a> = alloc::borrow::Cow<'a, str>;
#[cfg(all(
    feature = "codec-request",
    feature = "storage-profile",
    not(feature = "alloc")
))]
type LiteralKey<'a> = &'a str;

/// The text of a responder's keyexpr, whichever form the build holds it in (`Cow` or the borrow
/// itself): both reach `&str` by deref coercion, so a call site names neither and has no borrow
/// that is needed in one form and redundant in the other.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
fn key_str<'k>(key: &'k LiteralKey<'_>) -> &'k str {
    key
}

/// A borrowed keyexpr as a responder holds it: the `Cow`'s borrow where the build has a heap, the
/// borrow itself where it has none.
#[cfg(all(
    feature = "codec-request",
    feature = "storage-profile",
    feature = "alloc"
))]
fn literal_key(keyexpr: &str) -> LiteralKey<'_> {
    alloc::borrow::Cow::Borrowed(keyexpr)
}
#[cfg(all(
    feature = "codec-request",
    feature = "storage-profile",
    not(feature = "alloc")
))]
fn literal_key(keyexpr: &str) -> LiteralKey<'_> {
    keyexpr
}

/// A reply as the one staging body reads an answer ([`stage_answer`]): the key it is staged
/// under (`None`: the query's own, which needs no admission), the QoS that overrides the query's,
/// whether the responder's clock stamps it when it states no timestamp, and what it is.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
struct Asked<'r> {
    key: Option<&'r str>,
    qos: Option<QosLevel>,
    stamped: bool,
    kind: PartsKind<'r>,
}

/// What a responder stages each answer of its query from, beside the answer itself
/// ([`stage_answer`]): the query's request id, its key and what is true of it, the replies it
/// accepts and its QoS, and what every reply of the responder carries.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
pub struct AnswerOf<'q> {
    /// The request id each reply names.
    pub rid: crate::wire_id::RequestId,
    /// The query's key, which a reply that names no key of its own is staged under.
    pub keyexpr: &'q str,
    /// What is true of `keyexpr`, read once where the query's key is made.
    pub keyexpr_facts: crate::keyexpr_match::KeyFacts,
    /// Which replies the query accepts.
    pub accept: ReplyKeyExpr,
    /// The query's QoS, which a reply takes unless it overrides it.
    pub qos: QosLevel,
    /// The responder each reply carries, if any ([`crate::query_sink::HeldResponder::parts`]).
    pub responder: Option<(&'q [u8], u32)>,
    /// The timestamp stack each reply goes out with.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<&'q crate::ts_stack::TsStack>,
    /// The clock that stamps a reply that asks to be stamped and states no timestamp of its own.
    pub reply_clock: Option<&'q dyn crate::reply_stage::ReplyClock>,
}

#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
impl<'q> AnswerOf<'q> {
    /// The query of `rid` keyed `keyexpr`, of which `keyexpr_facts` are true, accepting
    /// `accept` at `qos`: its replies carry no responder and no timestamp stack, and none is
    /// stamped. A caller names what its replies carry beyond that over this, so a build that
    /// carries more fields than the caller knows of leaves them as here.
    pub const fn new(
        rid: crate::wire_id::RequestId,
        keyexpr: &'q str,
        keyexpr_facts: crate::keyexpr_match::KeyFacts,
        accept: ReplyKeyExpr,
        qos: QosLevel,
    ) -> Self {
        Self {
            rid,
            keyexpr,
            keyexpr_facts,
            accept,
            qos,
            responder: None,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            reply_clock: None,
        }
    }
}

/// Whether a reply keyed `keyexpr` may be staged for the query `of` describes.
///
/// The rule and its source are the requester side's
/// ([`crate::reply_acceptance`]), which is the whole reason this gate needed
/// no new mechanism: `_anyke` is one token read by both ends, and the
/// intersection is one SSOT.
///
/// The refusal goes back to the CALLER, as both references return it:
/// zenoh's `Query::_reply_sample` `bail!`s (`zenoh/src/api/queryable.rs`
/// @ `which does not intersect with query`) and pico's `_z_send_reply`
/// returns `_Z_ERR_KEYEXPR_NOT_MATCH` (`vendor/zenoh-pico/src/net/primitives.c`
/// @ `_Z_ERR_KEYEXPR_NOT_MATCH`). R311y834 kept a count on the responder
/// instead, because the `ReplyOut` seam was `()`-returning; nothing read
/// that count, and the handler that made the mistake could not.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
fn admit_reply(of: &AnswerOf<'_>, keyexpr: &str) -> Result<(), ReplyError> {
    let query = of.keyexpr;
    // A reply keyed exactly as its query is the usual one: it intersects when the query's own key
    // does, which the facts already say.
    let admitted = of.accept == ReplyKeyExpr::Any
        || if keyexpr == query {
            of.keyexpr_facts.intersects_itself(query)
        } else {
            crate::reply_acceptance::reply_keyexpr_intersects(query, keyexpr)
        };
    if admitted {
        return Ok(());
    }
    Err(ReplyError::KeyExprNotMatch)
}

/// The stamp for a plain reply: the next one of `clock`, or `None` when there is none or it
/// stamps nothing.
#[cfg(all(
    feature = "codec-request",
    feature = "storage-profile",
    feature = "pubsub-timestamp"
))]
fn auto_stamp(
    clock: Option<&dyn crate::reply_stage::ReplyClock>,
) -> Option<crate::reply_stage::ReplyStamp> {
    clock.and_then(|clock| clock.next_stamp())
}

/// A build without `pubsub-timestamp` puts no timestamp on a reply's wire
/// ([`crate::response_build`] drops it), so a stamp minted for one would be discarded: it mints
/// none, and a build that cannot carry one pays nothing for the policy.
#[cfg(all(
    feature = "codec-request",
    feature = "storage-profile",
    not(feature = "pubsub-timestamp")
))]
fn auto_stamp(
    clock: Option<&dyn crate::reply_stage::ReplyClock>,
) -> Option<crate::reply_stage::ReplyStamp> {
    let _ = clock;
    None
}

/// Stage `answer` to the query `of` describes into `replies`: under the query's own key, or
/// under one the query admits; stamped by the clock of `of` where it asks to be and states no
/// timestamp of its own; at the QoS it overrides, or the query's. An Err answer goes under the
/// query's own key, unstamped, at the query's QoS, and a build without Err replies stages none.
/// The one body every responder stages an answer through, whichever writer `replies` is.
///
/// Inlined into the one staging function of each responder: `of` is made there of the
/// responder's own fields, so it is read as those fields and never laid out, and the writer's
/// `stage_reply` is called directly.
///
/// Fallible: a key the query does not admit is refused with [`ReplyError::KeyExprNotMatch`],
/// and a reply `replies` refuses with what it refuses it by. Nothing is written for a refused
/// answer.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
#[inline(always)]
pub fn stage_answer<W: StagesReplies + ?Sized>(
    of: &AnswerOf<'_>,
    answer: QueryAnswer<'_>,
    replies: &mut W,
) -> Result<(), ReplyError> {
    let asked = match answer {
        QueryAnswer::Sample(parts) => Asked {
            key: parts.key,
            qos: parts.qos,
            stamped: parts.auto_stamp,
            kind: PartsKind::Reply {
                body: parts.body,
                encoding: parts.encoding,
                timestamp: parts.timestamp,
                attachment: parts.attachment,
                source_info: parts.source_info,
            },
        },
        #[cfg(feature = "query-reply-err")]
        QueryAnswer::Err(parts) => Asked {
            key: None,
            qos: None,
            stamped: false,
            kind: PartsKind::Err {
                encoding: parts.encoding,
                payload: parts.payload,
            },
        },
        // A build without Err replies stages none: there is no staged Err to hold one.
        #[cfg(not(feature = "query-reply-err"))]
        QueryAnswer::Err(_) => return Ok(()),
    };
    let keyexpr = match asked.key {
        Some(keyexpr) => {
            admit_reply(of, keyexpr)?;
            keyexpr
        }
        None => of.keyexpr,
    };
    // Minted after the admission, so a refused reply takes no time of the clock.
    let stamp = if asked.stamped {
        auto_stamp(of.reply_clock)
    } else {
        None
    };
    let kind = match asked.kind {
        PartsKind::Reply {
            body,
            encoding,
            timestamp,
            attachment,
            source_info,
        } => PartsKind::Reply {
            body,
            encoding,
            timestamp: timestamp
                .or_else(|| stamp.as_ref().map(crate::reply_stage::ReplyStamp::parts)),
            attachment,
            source_info,
        },
        #[cfg(feature = "query-reply-err")]
        err @ PartsKind::Err { .. } => err,
    };
    replies.stage_reply(ReplyParts {
        rid: of.rid,
        keyexpr,
        responder: of.responder,
        qos: asked.qos.unwrap_or(of.qos),
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack: of.ts_stack,
        kind,
    })
}

#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
impl<'a> QueryResponder<'a> {
    /// R311li — public constructor: the Session-tier deferred queryable
    /// job (wz-runtime-tokio) builds a responder over a
    /// [`crate::reply_pass::ReplyPass`] when it runs the user handler OUTSIDE
    /// the observer lock, which routes each [`QueryReply`] per query origin as
    /// the handler makes it (wire -> the link or the group, local ->
    /// `ReplyRegistry::deliver_local_reply`). In-module dispatch keeps
    /// building the struct literally.
    /// R311y834 — `accept` is REQUIRED, for the reason the requester-side
    /// registration takes one (R311y833): a responder that cannot say what its
    /// query accepts cannot keep the contract, and the silent default is what
    /// shipped the gap. Derive it with
    /// [`crate::reply_acceptance::ReplyKeyExpr::from_parameters`] over the
    /// query's OWN parameters — never from a local opinion — so the two ends of
    /// the exchange read the same `_anyke` token.
    ///
    /// R2594 — `qos` is REQUIRED for the same reason `accept` is. It is the
    /// query's own QoS ([`QueryRef::qos`]), and a constructor that defaulted
    /// it would stamp DEFAULT on every reply whose caller forgot. That silent
    /// default is exactly the shape this seam shipped with: every wz reply
    /// read as droppable while both references mark a default query's reply
    /// `Block`.
    #[cfg(feature = "alloc")]
    pub fn new(
        rid: crate::wire_id::RequestId,
        keyexpr_literal: String,
        accept: ReplyKeyExpr,
        qos: QosLevel,
        replies: &'a mut dyn StagesReplies,
    ) -> Self {
        Self {
            rid,
            keyexpr_facts: crate::keyexpr_match::KeyFacts::of(&keyexpr_literal),
            keyexpr_literal: alloc::borrow::Cow::Owned(keyexpr_literal),
            replies,
            responder: crate::query_sink::HeldResponder::default(),
            accept,
            qos,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            reply_clock: None,
        }
    }

    /// `Self::new` over a keyexpr borrowed for as long as the responder is: what a runtime that
    /// hands a query its table holds to a callback after the dispatch builds, with nothing of the
    /// key copied. `accept` and `qos` are required for the reasons `Self::new` gives.
    pub fn borrowing(
        rid: crate::wire_id::RequestId,
        keyexpr: &'a str,
        accept: ReplyKeyExpr,
        qos: QosLevel,
        replies: &'a mut dyn StagesReplies,
    ) -> Self {
        Self::over(
            rid,
            keyexpr,
            crate::keyexpr_match::KeyFacts::of(keyexpr),
            accept,
            qos,
            replies,
        )
    }

    /// [`Self::borrowing`] over facts of `keyexpr` its caller found already
    /// ([`crate::keyexpr_match::KeyFacts::of`]): what an engine builds for each reply a
    /// callback makes, the facts found once for the call.
    pub fn of_facts(
        rid: crate::wire_id::RequestId,
        keyexpr: &'a str,
        keyexpr_facts: crate::keyexpr_match::KeyFacts,
        accept: ReplyKeyExpr,
        qos: QosLevel,
        replies: &'a mut dyn StagesReplies,
    ) -> Self {
        Self::over(rid, keyexpr, keyexpr_facts, accept, qos, replies)
    }

    /// [`Self::new`] over a keyexpr borrowed for as long as the responder is:
    /// what the registry's own fan-out builds, once per matched queryable.
    fn over(
        rid: crate::wire_id::RequestId,
        keyexpr: &'a str,
        keyexpr_facts: crate::keyexpr_match::KeyFacts,
        accept: ReplyKeyExpr,
        qos: QosLevel,
        replies: &'a mut dyn StagesReplies,
    ) -> Self {
        Self {
            rid,
            keyexpr_facts,
            keyexpr_literal: literal_key(keyexpr),
            replies,
            responder: crate::query_sink::HeldResponder::default(),
            accept,
            qos,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            reply_clock: None,
        }
    }

    /// Stage `answer` as every answer of this responder is staged ([`stage_answer`]), from the
    /// query's facts this responder holds: the one body of its replies, which `send` and
    /// `send_err` call.
    #[inline(never)]
    fn stage(&mut self, answer: QueryAnswer<'_>) -> Result<(), ReplyError> {
        let of = AnswerOf {
            rid: self.rid,
            keyexpr: key_str(&self.keyexpr_literal),
            keyexpr_facts: self.keyexpr_facts,
            accept: self.accept,
            qos: self.qos,
            responder: self.responder.parts(),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack.as_ref(),
            reply_clock: self.reply_clock,
        };
        stage_answer(&of, answer, &mut *self.replies)
    }

    /// Stage the answer `parts` describe ([`ReplyOut::send`]): under the query's own key, or under
    /// one the query admits; stamped by the responder's clock where the parts ask for it and carry
    /// no timestamp of their own; at the QoS they override, or the query's.
    ///
    /// Fallible: a key the query does not admit is refused with [`ReplyError::KeyExprNotMatch`],
    /// a payload longer than the session's bound ([`caps::MAX_REPLY_PAYLOAD_BYTES`] on the fixed
    /// backing) with [`ReplyError::PayloadTooLarge`], counted, and a reply written where none may
    /// leave with what its writer refuses it by. Nothing is written for a refused answer.
    pub fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
        self.stage(parts.into())
    }

    /// Stage the Err answer `parts` describe ([`ReplyOut::send_err`]) under the query's own key.
    /// Its encoding id (with the optional schema) maps onto
    /// `crate::response_build::ResponseErrBuilder::encoding` at frame-emit time; `None` skips the
    /// encoding ext and leaves `payload` to the peer's default interpretation.
    ///
    /// Gated on `query-reply-err` alongside the `QueryReply::Err` variant it stages: an ungated
    /// one would be a public way past the gate the trait's `send_err` keeps.
    #[cfg(feature = "query-reply-err")]
    pub fn send_err(&mut self, parts: ErrParts<'_>) -> Result<(), ReplyError> {
        self.stage(parts.into())
    }

    /// R121j-3c — attach a responder identity that every subsequent
    /// `send` / `send_err` call stamps onto
    /// the pushed `QueryReply`. The stamp propagates through
    /// `QueryReply::into_response` into
    /// `crate::session_glue::ResponseReplyBuilder::responder` /
    /// `crate::response_build::ResponseErrBuilder::responder`, which
    /// emits the envelope-level responder ext (zenoh-pico ext_id 0x03
    /// ZBUF) per `_z_response_encode` at
    /// `vendor/zenoh-pico/src/protocol/codec/network.c:281-291`.
    ///
    /// The setter is idempotent within a single callback invocation —
    /// calling it twice replaces the previous identity (last-wins,
    /// matching the standard builder idiom). Replies emitted before
    /// this call carry no responder ext; replies after carry the
    /// stamp. Callers wishing to mix responder-stamped and unstamped
    /// replies within one callback must order send_* calls accordingly
    /// (or call [`Self::clear_responder`] mid-stream).
    ///
    /// Panics on `zid` length outside `1..=16` (the zenoh-pico
    /// ZenohId wire constraint at `core.h::_Z_ID_LENGTH = 16`).
    pub fn with_responder(&mut self, zid: &[u8], eid: u32) -> &mut Self {
        self.responder.set(zid, eid);
        self
    }

    /// Clear any responder identity previously attached via
    /// [`Self::with_responder`]. Subsequent send_* calls emit no
    /// envelope-level responder ext until [`Self::with_responder`] is
    /// invoked again.
    pub fn clear_responder(&mut self) -> &mut Self {
        self.responder.clear();
        self
    }

    /// Give every reply this responder stages from now on the timestamp stack `stack`
    /// (extension `0x7` of its Response): the stack of the query it answers and the
    /// interception of the node that replies, which the host composes. Calling it again
    /// replaces the stack (last-wins).
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn with_ts_stack(&mut self, stack: &crate::ts_stack::TsStack) -> &mut Self {
        self.ts_stack = Some(stack.clone());
        self
    }

    /// Let this responder stamp a reply its handler gave no timestamp, with the next stamp of
    /// `clock` (the `reply-auto-timestamp` policy: the host hands the node's clock to a queryable
    /// that stamps, and nothing otherwise). It reaches the answers whose parts ask for it
    /// ([`AnswerParts::auto_stamp`]: `put`, `keyed`, `del` and `keyed_del`). A form that carries its
    /// own timestamp keeps it, and a
    /// form that is deliberately unstamped (an introspection reply, a reply a recovering
    /// subscriber orders by its own metadata, an error) stays without one. Calling it again
    /// replaces the clock (last-wins).
    pub fn with_reply_clock(&mut self, clock: &'a dyn crate::reply_stage::ReplyClock) -> &mut Self {
        self.reply_clock = Some(clock);
        self
    }

    /// Inbound Request id this Responder is replying to. Exposed for
    /// diagnostic surfaces; user closures normally don't need it
    /// (the registry pre-fills it into every push).
    pub fn rid(&self) -> crate::wire_id::RequestId {
        self.rid
    }

    /// Resolved keyexpr literal this Responder is bound to. Exposed
    /// so user closures can use the same literal in other side-
    /// effects (e.g. log lines, metrics labels) without having to
    /// re-resolve the inbound Request keyexpr themselves.
    pub fn keyexpr_literal(&self) -> &str {
        key_str(&self.keyexpr_literal)
    }

    /// Current responder identity (read-only view). `None` until
    /// [`Self::with_responder`] is called; reset by
    /// [`Self::clear_responder`]. Exposed for diagnostic surfaces and
    /// tests; user closures typically only set and forget.
    pub fn responder(&self) -> Option<(&[u8], u32)> {
        self.responder.parts()
    }
}

/// R311gb-3b-cleanup — `QueryResponder` is the reply accumulator the
/// queryable dispatch hands the handler as `&mut dyn ReplyOut`; it impls
/// the seam's outbound emit contract directly. The R311r `ReplyEmitter`
/// wrapper that previously bridged the closure to `QueryResponder` was
/// retired with its whole `query_event` module — the unconditional
/// `ReplyOut` trait now provides the feature-subset-stable surface the
/// wrapper's `PhantomData` scaffolding used to, so the indirection (and
/// its scaffolding) is gone.
///
/// The trait's `send_err` keeps the `query-reply-err` gate. R311y315 — it is no
/// longer that feature's SOLE enforcement point, and the claim that it
/// was is what made the old wording wrong: `into_response` carries no
/// gate of its own, so while `QueryReply::Err`, `send_err` and this
/// forwarding were each independently reachable through `pub mod query`,
/// a build with the feature OFF could still emit an Err reply by calling
/// `QueryResponder::send_err` directly or by staging the variant by
/// hand. The gate now sits on the staged `QueryReply::Err` variant
/// itself, so THIS path closes by construction: no value to stage ⇒
/// nothing for the `codec-response` drain to encode.
///
/// SCOPE, and it is narrower than "no Err bytes reach the wire" — an
/// adversarial review of R311y315 caught that overclaim before it froze.
/// `query-reply-err` gates the QUERYABLE's application-level Err reply,
/// i.e. this seam. It does NOT gate the Response(Err) codec:
/// `response_build::{ResponseErrBuilder, build_response_err,
/// build_response_err_empty}` are
/// `codec-response`-gated `pub` items, and
/// `cargo test -p wz-session-core --no-default-features
/// --features alloc,codec-response --lib response_build::tests::build_response_err`
/// composes pico-parity Err bytes with `query-reply-err` OFF. That is
/// CORRECT, not a hole to plug: the router's query-timeout path emits an
/// Err through the same primitive (`RouterForwarder`, an ungated
/// production caller of `build_response_err_empty` with a `b"Timeout"`
/// payload), and it must keep doing so in a build that carries no
/// queryable Err reply at all. Gating those primitives on this atom would
/// break router timeouts. The Put / Del /
/// responder-identity methods stay unconditional under `codec-request`:
/// a constructed `QueryResponder` only accumulates into a
/// `Vec<QueryReply>` that the `codec-response`-gated `into_response`
/// drains, so any further feature gate there would be wire-invisible (the
/// prior `query-queryable` no-op on the `ReplyEmitter` wrapper was
/// PhantomData scaffolding, not a semantic gate, mirroring how
/// `SubscriberRegistry` leaves `SampleSink::deliver` ungated and gates
/// only the `codec-push` wire arms).
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
impl ReplyOut for QueryResponder<'_> {
    fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
        QueryResponder::send(self, parts)
    }
    fn send_err(&mut self, parts: ErrParts<'_>) -> Result<(), ReplyError> {
        #[cfg(feature = "query-reply-err")]
        {
            QueryResponder::send_err(self, parts)
        }
        // A build without Err replies stages none: there is no staged Err to hold one.
        #[cfg(not(feature = "query-reply-err"))]
        {
            let _ = parts;
            Ok(())
        }
    }
    fn with_responder(&mut self, zid: &[u8], eid: u32) {
        QueryResponder::with_responder(self, zid, eid);
    }
    fn clear_responder(&mut self) {
        QueryResponder::clear_responder(self);
    }
    fn responder(&self) -> Option<(&[u8], u32)> {
        QueryResponder::responder(self)
    }
    #[cfg(feature = "pubsub-ts-stack")]
    fn with_ts_stack(&mut self, stack: &crate::ts_stack::TsStack) {
        QueryResponder::with_ts_stack(self, stack);
    }
}

/// What the wire dispatch of a [`QueryableRegistry`] hands a matched query to: a sink called with
/// the query's record ([`QueryRef`]) and the responder over the session's stage
/// ([`QueryResponder`]) as its own type, through [`crate::query_sink::QuerySinkOf`]. A sink of
/// one closed type that implements that for it is called with no vtable, and of the responder's
/// methods only those it calls are linked; every [`QuerySink`] is one too, handed the responder
/// as a trait object, so the heap profile's boxed closures are dispatched as they always were.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
pub trait ResponderSink: for<'r> crate::query_sink::QuerySinkOf<QueryResponder<'r>> {}

#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
impl<S> ResponderSink for S where
    S: ?Sized + for<'r> crate::query_sink::QuerySinkOf<QueryResponder<'r>>
{
}

/// How a queryable's row is asked a query through the context `X` the dispatch is handed:
/// implemented by the row's type, so a row holds its own facts and no reference to the state its
/// queries go to, as [`crate::sink::SampleDelivery`] is for a subscriber's row. Each call names
/// the row by the id its table gives it (`Id`) and hands it as its table holds it
/// ([`RowAccess`](crate::sink::RowAccess)). An associated function and not a method, so no value
/// gains a method by an impl of it.
///
/// A row that answers itself (`ResponderSink`) is asked through the unit context `()`; a row of no
/// queryable's callback (`()`) is asked nothing, through any context.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
pub trait QueryDelivered<X, Id>: Sized {
    /// Ask `row`, the row `id`, the query `query` through `cx`, its replies staged through
    /// `responder`. Both are borrowed for the call.
    fn ask(
        cx: &mut X,
        id: Id,
        row: crate::sink::RowAccess<'_, Self>,
        query: &QueryRef<'_>,
        responder: &mut QueryResponder<'_>,
    );
}

#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
impl<Row: ResponderSink, Id> QueryDelivered<(), Id> for Row {
    fn ask(
        _cx: &mut (),
        _id: Id,
        row: crate::sink::RowAccess<'_, Row>,
        query: &QueryRef<'_>,
        responder: &mut QueryResponder<'_>,
    ) {
        if let Some(row) = row.held() {
            crate::query_sink::QuerySinkOf::handle_typed(row, query, responder);
        }
    }
}

/// `()` is no [`ResponderSink`], so this and the answering rows' own never name the same pair.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
impl<X, Id> QueryDelivered<X, Id> for () {
    fn ask(
        _cx: &mut X,
        _id: Id,
        _row: crate::sink::RowAccess<'_, ()>,
        _query: &QueryRef<'_>,
        _responder: &mut QueryResponder<'_>,
    ) {
    }
}

/// The queryable's callback of a build that keeps none, a type of no value: no row holds one, so
/// none is asked. Neither is it a [`ResponderSink`], so this names no pair the answering rows'
/// own do.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
impl<X, Id> QueryDelivered<X, Id> for core::convert::Infallible {
    fn ask(
        _cx: &mut X,
        _id: Id,
        row: crate::sink::RowAccess<'_, core::convert::Infallible>,
        _query: &QueryRef<'_>,
        _responder: &mut QueryResponder<'_>,
    ) {
        match *row.row() {}
    }
}

/// Queryable table backing the inbound `Request(Query)` → callback
/// dispatch. `!Sync` by construction; cross-task sharing goes
/// through `Arc<Mutex<…>>`. See module-level docs for scope.
///
/// R311gb (Track 2) — the table + register + matching + the borrowed
/// no-heap fire ([`Self::dispatch_borrowed`]) form the no-alloc control
/// plane (un-gated). The owned-reply wire-dispatch methods
/// (`dispatch_request` / `local_query` / `dispatch_messages`) live in a
/// separate `all(codec-request, alloc)` impl block below.
pub struct QueryableRegistry<C, P: Storage = Profile, I = OwnEntityIds> {
    queryables: BoundedVec<Queryable<C, P>, { caps::MAX_QUERYABLES }, P>,
    /// The most queryables the registry admits (`MAX_QUERYABLES`): what the creator of the
    /// registry resolved ([`Self::limit_to`]), the build's value until it does. A growable table
    /// refuses nothing by its storage, so this is what bounds it; where the build fixes the
    /// bound to the storage's capacity it is held in no byte and the storage refuses alone.
    quota: crate::limits::MaxQueryablesHeld,
    /// The longest pattern the registry stores (`MAX_KEYEXPR_BYTES`): what the creator of the
    /// registry resolved ([`Self::limit_keys_to`]), the build's value until it does. Where the
    /// build fixes the bound to the rows' capacity it is held in no byte and the rows refuse
    /// alone.
    key_quota: crate::limits::MaxKeyexprBytesHeld,
    /// Where the queryables keep their patterns ([`Storage::Keys`]): the session's key arena on
    /// the lent policy ([`Self::lent`]). A pattern with no room there is refused as a full table
    /// refuses the queryable ([`RegisterError::TableFull`]).
    keys: P::Keys,
    /// Where a queryable takes the id it is declared under ([`EntityIdSource`]): the registry's
    /// own count, from 1, or a count it shares with the other tables of its session or its node,
    /// so that none of them declares under an id another holds.
    ids: I,
}

impl<C, P: Storage, I: Default> Default for QueryableRegistry<C, P, I> {
    fn default() -> Self {
        Self::numbered_by(I::default())
    }
}

impl<C, P: Storage, I> QueryableRegistry<C, P, I> {
    /// New empty registry that declares its queryables under the ids `ids` hands out
    /// ([`EntityIdSource`]): a count the registry shares with the other tables of its session or
    /// its node, so that none of them declares under an id another holds.
    pub fn numbered_by(ids: I) -> Self {
        Self {
            queryables: BoundedVec::default(),
            quota: Default::default(),
            key_quota: Default::default(),
            keys: Default::default(),
            ids,
        }
    }
}

/// How a [`QueryableRegistry`] holds the `query-unanswerable-final` value of the session it
/// dispatches for: as a snapshot holds it, in no byte where the build allows one value.
type UnanswerableFinalHeld = crate::policy_binding::Bound<
    crate::policy::QueryUnanswerableFinal,
    { <crate::policy::QueryUnanswerableFinal as crate::policy_binding::PolicyValue>::HELD },
>;

/// The requester of a face whose link proved no zid.
const NO_REQUESTER: [u8; 16] = [0; 16];

/// The side of the query plane the asking peer owns: who its link proved it to be, the answer its
/// session gives a query it cannot resolve, the bounds its queries are held to and how many they
/// refused, and the shared-memory receive state of their values. One per face
/// (`PeerTables::queries`), so each is stated once for its link and never restated around a
/// dispatch; the queryables a query reaches are the session's ([`LocalQueryables`]), handed to
/// each dispatch.
pub struct QueryPeer {
    /// The zid the key of this face's link proved, when it proved one
    /// (decision D12): handed to every matched queryable as [`QueryRef::requester`]. All zero
    /// bytes, which no zid is, when none was proved, so a face of zero bytes has proved none.
    requester: [u8; 16],
    /// The link of this face, which the queryables of an application half that several faces
    /// share answer a query from or not (`RowLinks::admits`). Zero-sized without that half.
    face: FaceLink,
    /// The most bytes of selector parameters (`QUERY_PARAMETERS_MAX_BYTES`) a query from a peer
    /// may carry for a queryable to run it: what the creator of the session resolved
    /// ([`Self::limit_query_sizes_to`]), the build's value until it does.
    max_parameters: crate::limits::QueryParametersMaxBytesHeld,
    /// The most bytes of attachment (`QUERY_ATTACHMENT_MAX_BYTES`) a query from a peer may
    /// carry for a queryable to run it, held as `max_parameters` is.
    max_attachment: crate::limits::QueryAttachmentMaxBytesHeld,
    /// How many queries from a peer were not run because their parameters or their attachment
    /// were longer than the bound the face is held to ([`Self::query_size_bounds`]).
    /// Saturating: a counter that wrapped would hide the refusals it exists to show.
    oversize_refused: u32,
    /// The session's `query-unanswerable-final` value, which the session states for the face
    /// ([`Self::set_unanswerable_final`]): with `empty-final` a query whose key does not
    /// resolve is owed a Final. Held in no byte where the build's domain is one value, which is
    /// then the value; a face no session stated one to answers by the build's default, and so
    /// does one of zero bytes. Held in a `ZeroOption` because the generated value's zero is not
    /// promised to be a valid value until the generator gives its enums a stated representation.
    unanswerable_final: crate::bounded::ZeroOption<UnanswerableFinalHeld>,
    /// How the face's session reads which reply keys a query of its peer accepts
    /// ([`Self::set_reply_keys`]): zenoh's reading until the session states another.
    reply_keys: crate::reply_acceptance::ReplyKeyDialect,
    /// transport-shm -- the receive side of shared memory for the VALUE of a
    /// query: the same state a push and a reply have (the negotiated capability,
    /// the resolver, the means of acknowledging the peer's slices, the drop
    /// counters, the un-swap). Upstream un-swaps the value of a query as it does
    /// a push's, before routing it. The session keeps it in step with the other
    /// registries'.
    #[cfg(feature = "transport-shm")]
    shm: crate::extshm::ShmReceiveState,
}

// SAFETY: no requester is all zero bytes; the face's link is unnamed (`FaceLink`'s zero byte); the size bounds are `Limited` (`ZeroEmpty`, a bound of
// nothing until the session states them); no refusal is a zero count; the policy value is a
// `ZeroOption` of none, read as the build's default; the reply-key dialect's zero is `Zenoh`
// (`ReplyKeyDialect` is `repr(u8)` with `Zenoh = 0`); the shared-memory state is `ZeroEmpty`; no
// queryables Interest is owed (`owed` false, the key an empty bounded string).
unsafe impl crate::bounded::ZeroEmpty for QueryPeer {}

impl Default for QueryPeer {
    fn default() -> Self {
        Self::new()
    }
}

impl QueryPeer {
    /// A face that has stated nothing: no requester proved, the build's bounds and its answer to
    /// an unresolved key. `const`, so a session slot that holds one can be a `static`.
    pub const fn new() -> Self {
        Self::held_to(
            crate::limit_binding::Limited::build_default(),
            crate::limit_binding::Limited::build_default(),
        )
    }

    /// [`Self::new`] held to no size bound until the session states its own
    /// ([`Self::limit_query_sizes_to`]): all zero bytes, so a session slot in a `static` that
    /// holds one is `.bss` and not `.data`.
    pub const fn unstated() -> Self {
        Self::held_to(
            crate::limit_binding::Limited::UNSTATED,
            crate::limit_binding::Limited::UNSTATED,
        )
    }

    /// A face that has stated nothing, its queries held to `max_parameters` and `max_attachment`.
    const fn held_to(
        max_parameters: crate::limits::QueryParametersMaxBytesHeld,
        max_attachment: crate::limits::QueryAttachmentMaxBytesHeld,
    ) -> Self {
        Self {
            requester: NO_REQUESTER,
            face: FaceLink::UNNAMED,
            max_parameters,
            max_attachment,
            oversize_refused: 0,
            unanswerable_final: crate::bounded::ZeroOption::NONE,
            reply_keys: crate::reply_acceptance::ReplyKeyDialect::Zenoh,
            #[cfg(feature = "transport-shm")]
            shm: crate::extshm::ShmReceiveState::new(),
        }
    }

    /// Hold the queries from a peer to the sizes the session's creator resolved: a query whose
    /// selector parameters are longer than `parameters` admits (`QUERY_PARAMETERS_MAX_BYTES`),
    /// or whose attachment is longer than `attachment` admits (`QUERY_ATTACHMENT_MAX_BYTES`),
    /// reaches no queryable, is counted ([`Self::oversize_refusals`]) and is still owed its
    /// final. A query of the face's own session is not held to them.
    pub fn limit_query_sizes_to(
        &mut self,
        parameters: crate::limits::QueryParametersMaxBytesHeld,
        attachment: crate::limits::QueryAttachmentMaxBytesHeld,
    ) {
        self.max_parameters = parameters;
        self.max_attachment = attachment;
    }

    /// The most bytes of selector parameters and of attachment a query from a peer may carry
    /// for a queryable of this face to run it ([`Self::limit_query_sizes_to`]), in that
    /// order.
    pub const fn query_size_bounds(
        &self,
    ) -> (crate::limit_binding::Quota, crate::limit_binding::Quota) {
        (self.max_parameters.get(), self.max_attachment.get())
    }

    /// How many queries from a peer were refused for their size: not run by any queryable, and
    /// owed their final as a query that matched nobody is.
    pub fn oversize_refusals(&self) -> u32 {
        self.oversize_refused
    }

    /// Say which zid the key of the session's link proved, or `None` when it proved none
    /// (decision D12). The queries dispatched from now on carry it as [`QueryRef::requester`].
    /// A zid of all zero bytes is no zid, and is read back as none.
    pub fn set_requester(&mut self, requester: Option<[u8; 16]>) {
        self.requester = requester.unwrap_or(NO_REQUESTER);
    }

    /// The zid the key of this face's link proved, `None` when it proved none.
    pub fn requester(&self) -> Option<[u8; 16]> {
        if self.requester == NO_REQUESTER {
            None
        } else {
            Some(self.requester)
        }
    }

    /// Say which link this face came in on, which the queryables of an application half that
    /// several faces share answer its queries by.
    #[cfg(feature = "link-sets")]
    pub fn set_face_link(&mut self, face: FaceLink) {
        self.face = face;
    }

    /// The link this face came in on, [`FaceLink::UNNAMED`] until it is said.
    pub const fn face_link(&self) -> FaceLink {
        self.face
    }

    /// Answer `interest`, an `Interest` lent where its frame lies, into `answers` from
    /// `queryables`, the session's own, when it is a CURRENT one for the queryables (the `Q` bit):
    /// its key resolved through `spaces`, the peer's and our own, and the answer written where the
    /// Interest is read ([`answer_queryable_interest`] says what it is). A FUTURE-only Interest
    /// asks for no dump, and the queryables declared later reach the peer by the declaration each
    /// makes. A key past the bound reaches no queryable, whose key holds to it, so it is answered
    /// with its `Final` alone; a key naming a mapping the peer never declared is not answered, as
    /// every sibling plane drops one.
    #[cfg(all(
        feature = "alloc",
        feature = "query-queryable",
        feature = "declare-queryable",
        feature = "interest-answer",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    pub(crate) fn answer_queryables_interest<L: LocalQueryables, PS: Storage, OS: Storage>(
        &self,
        interest: &wz_codecs::interest::InterestView<'_>,
        spaces: crate::wireexpr_resolve::MappingSpaces<'_, PS, OS>,
        queryables: &L,
        answers: &dyn DeclareReplySink,
    ) {
        if !interest.c() {
            return;
        }
        let Some(body) = crate::interest_build::interest_body(&interest.header_c_or_f) else {
            return;
        };
        if !body.qu() {
            return;
        }
        let mut composed = crate::wireexpr_resolve::KeyexprRow::new_static();
        let pattern = match body.keyexpr.as_option() {
            Some(w) => {
                match crate::wireexpr_resolve::resolve_wireexpr_viewed(
                    &w.body,
                    spaces,
                    &mut composed,
                ) {
                    Ok(Some(key)) => Some(key),
                    Ok(None) => return,
                    Err(crate::wireexpr_resolve::KeyexprPastBound) => {
                        let _ = answers.send_declare_final_reply(interest.interest_id);
                        return;
                    }
                }
            }
            None => None,
        };
        queryables.answer_queryable_interest(
            interest.interest_id,
            pattern,
            body.ag(),
            self.face,
            answers,
        );
    }

    /// State the `query-unanswerable-final` value of the session about to be dispatched, from
    /// the snapshot the session was handed: with `empty-final`, a query from a peer whose key
    /// does not resolve is owed an empty Final, as one that matched nobody is.
    ///
    /// A snapshot holds only values its build's domain allows, so a value stated from one is
    /// always taken. A value outside the domain is one no session of this build runs by, and the
    /// registry keeps the value it holds; where the domain is one value there is nothing to state.
    pub fn set_unanswerable_final(&mut self, value: crate::policy::QueryUnanswerableFinal) {
        if let Ok(held) = UnanswerableFinalHeld::select(value) {
            self.unanswerable_final.set(Some(held));
        }
    }

    /// State how the face's session reads which reply keys a query of its peer accepts: the
    /// dialect of the API the session was opened through.
    pub fn set_reply_keys(&mut self, dialect: crate::reply_acceptance::ReplyKeyDialect) {
        self.reply_keys = dialect;
    }

    /// How the face's session reads which reply keys a query of its peer accepts
    /// ([`Self::set_reply_keys`]).
    pub const fn reply_keys(&self) -> crate::reply_acceptance::ReplyKeyDialect {
        self.reply_keys
    }

    /// Whether a query whose key does not resolve is owed a Final
    /// ([`Self::set_unanswerable_final`]): a constant of the build where its domain is one value.
    pub fn answers_unresolved_queries(&self) -> bool {
        let held = self
            .unanswerable_final
            .as_ref()
            .copied()
            .unwrap_or_else(UnanswerableFinalHeld::build_default);
        matches!(
            held.get(),
            crate::policy::QueryUnanswerableFinal::EmptyFinal
        )
    }

    /// transport-shm -- install the resolver the shared-memory slices of a query's
    /// value are read through. Shared with the other registries by the session,
    /// so a query's value is read by the same resolver a push is. Without one a
    /// query whose value names a segment is dropped, counted.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_resolver_shared(
        &mut self,
        resolver: alloc::sync::Arc<dyn crate::extshm::ShmResolver + Send + Sync>,
    ) {
        self.shm.set_resolver(resolver);
    }

    /// transport-shm -- restamp the LIVE negotiated capability of the session
    /// feeding this face, per dispatch iteration, as the other registries' is:
    /// see [`crate::extshm::ShmReceiveState::set_negotiated`] for why it is
    /// restamped and never snapshotted.
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_negotiated(&mut self, negotiated: bool) {
        self.shm.set_negotiated(negotiated);
    }

    /// transport-shm -- install or withdraw the means of acknowledging the peer's
    /// shared-memory slices. Shared with the other registries: the counters the
    /// peer named are the peer's, whichever message a slice arrives in.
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

    /// transport-shm -- queries dropped because a slice of their value did not
    /// resolve.
    #[cfg(feature = "transport-shm")]
    pub fn shm_unresolved_drops(&self) -> u64 {
        self.shm.unresolved_drops()
    }

    /// transport-shm -- queries dropped because a value naming a segment arrived
    /// on a session that never negotiated shared memory.
    #[cfg(feature = "transport-shm")]
    pub fn shm_unnegotiated_drops(&self) -> u64 {
        self.shm.unnegotiated_drops()
    }
}

impl<C, P: Storage, I> QueryableRegistry<C, P, I> {
    /// Hold the registry to the `MAX_QUERYABLES` its creator resolved: a registration that would
    /// leave more queryables than `quota` admits is refused ([`RegisterError::TableFull`]), and
    /// the queryables already in are kept, as a lowered soft limit keeps what it holds.
    pub fn limit_to(&mut self, quota: crate::limits::MaxQueryablesHeld) {
        self.quota = quota;
    }

    /// Hold the registry to the `MAX_KEYEXPR_BYTES` its creator resolved: a queryable whose
    /// pattern is longer than `quota` admits is refused ([`RegisterError::KeyexprTooLong`]), as
    /// a fixed row that cannot hold it refuses it, and the queryables already in are kept.
    pub fn limit_keys_to(&mut self, quota: crate::limits::MaxKeyexprBytesHeld) {
        self.key_quota = quota;
    }
}

// ARCHITECTURE section 9.2 -- the dispatch of a Request the in-place receive
// path lends ([`IterationEvent::InPlace`]).
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
mod in_place;
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
pub use in_place::request_final;

// A peer's query handed to the queryables it reaches one at a time, each with no lock held.
#[cfg(all(feature = "request-query", feature = "storage-profile"))]
pub mod pinned;

impl<C> QueryableRegistry<C, Profile> {
    /// New empty registry over an explicit sink backing `C`, of this build's
    /// storage profile. Queryable ids start at 1 so 0 stays available as a
    /// sentinel "no queryable" value for any caller-side wrapper that needs one.
    ///
    /// R311gb-3b — the generic constructor (the no-`alloc` / MCU entry
    /// point, paired with [`register_sink`](Self::register_sink)). AP
    /// callers use the inferring `new`
    /// shorthand, which fixes `C = BoxedQuerySink`; this mirrors the std
    /// `HashMap::new` / `with_hasher` split (and
    /// [`crate::pubsub::SubscriberRegistry::with_sink_backing`]), so a
    /// bare `QueryableRegistry::new()` resolves its type parameter
    /// without a turbofish. Defined for the profile alone, so it names its storage
    /// policy by itself; code generic over a policy builds a registry with
    /// `Default`.
    pub fn with_sink_backing() -> Self {
        Self::default()
    }
}

impl<C, P: Storage, I: EntityIdSource> QueryableRegistry<C, P, I> {
    /// Number every queryable from here on from `ids`: what a holder whose tables share one
    /// count gives each of them. A registry numbered from a count it took none of its earlier ids
    /// from may declare under an id it declared under already, so the holder gives the registry
    /// its count before the registry declares anything.
    pub fn number_from(&mut self, ids: I) {
        debug_assert_eq!(
            self.queryables.len(),
            0,
            "a registry is given its count before it declares anything"
        );
        self.ids = ids;
    }

    /// R311gb-3b — register an explicit [`QuerySink`] for a keyexpr
    /// pattern. The seam-native registration entry point: works on
    /// every profile (`C = BoxedQuerySink` heap closure on AP, a
    /// consumer-supplied closed `enum` on MCU). The `alloc`-only
    /// `register` /
    /// `register_with_locality`
    /// convenience wrappers funnel through here after wrapping a closure
    /// in a `BoxedQuerySink`.
    ///
    /// Pattern syntax matches zenoh chunk wildcards (same as
    /// [`crate::pubsub::SubscriberTable::register_sink`]): `/`-
    /// separated chunks where each chunk is a literal, `*` (single
    /// chunk), `**` (zero or more chunks), or contains the `$*` intra-
    /// chunk substring wildcard (R220). The returned [`QueryableId`] is
    /// stable until [`Self::unregister`] is called. Duplicate patterns
    /// produce distinct queryables — `dispatch_request` fires every
    /// matching sink in registration order.
    ///
    /// `complete` is zenoh's `Queryable.complete` (the local operand of the
    /// `handle_query` completeness filter): a `complete = true` queryable is
    /// reached by an `AllComplete`-targeted query, an incomplete one is not.
    /// The full-fidelity entry point — the `alloc` convenience wrappers
    /// `register` /
    /// `register_with_locality`
    /// default it to `false` (incomplete), matching zenoh's builder default;
    /// a caller that knows the declared completeness (the runtime's
    /// `declare_queryable`) passes it here directly.
    ///
    /// R221 — the pattern is canonicalized via
    /// [`canonize_keyexpr`](crate::keyexpr_canon::canonize_keyexpr)
    /// into the bounded pattern buffer, so the stored form agrees
    /// byte-for-byte with the canonical wire form. Structurally
    /// invalid patterns fall back to the raw form (non-breaking)
    /// with a warning (`diag_warn!`).
    ///
    /// R311gb (Track 2) — fallible on the no-alloc backing: an over-
    /// capacity canonical form is rejected with
    /// [`RegisterError::KeyexprTooLong`] and a full table with
    /// [`RegisterError::TableFull`] (fail-fast, no silent
    /// truncation). On every backing a registration past the quota the
    /// creator stated ([`Self::limit_to`]) is refused as a full table.
    ///
    /// Once the registry has handed out every `u32` declaration id it refuses
    /// with [`RegisterError::IdsExhausted`] on every backing, rather than wrap
    /// onto an id a live queryable may still hold, where upstream's counter
    /// wraps (`zenoh/src/net/runtime/mod.rs` @
    /// `self.next_id.fetch_add(1, Ordering::SeqCst)`).
    #[inline]
    pub fn register_sink(
        &mut self,
        keyexpr_pattern: &str,
        allowed_origin: crate::locality::Locality,
        complete: bool,
        sink: C,
    ) -> Result<QueryableId, RegisterError>
    where
        P: SeqsGrow,
    {
        self.register_sink_linked(
            keyexpr_pattern,
            allowed_origin,
            RowLinks::ANY,
            complete,
            sink,
        )
    }

    /// [`Self::register_sink`] of a queryable that answers only the faces whose links `links`
    /// admits ([`RowLinks::admits`]): what a registry that several faces share registers a
    /// restricted entity with. It refuses as `register_sink` does.
    pub fn register_sink_linked(
        &mut self,
        keyexpr_pattern: &str,
        allowed_origin: crate::locality::Locality,
        links: RowLinks,
        complete: bool,
        sink: C,
    ) -> Result<QueryableId, RegisterError>
    where
        P: SeqsGrow,
    {
        self.register_numbered(keyexpr_pattern, allowed_origin, links, complete, |_| {
            (sink, ())
        })
        .map(|(id, ())| id)
    }

    /// [`Self::register_sink_linked`] of a sink made once the queryable's id is known: `make` is
    /// handed the id the registry declares the queryable under before its row is written, and
    /// makes the row's sink and what its caller keeps of it, handed back with the id. A sink that
    /// names its queryable in what it does (its replies name it) so names it by the one id its
    /// declaration carries. It refuses as `register_sink` does; a registration refused before its
    /// id is taken makes nothing, and one the table has no room for drops what it made and gives
    /// its id back.
    pub fn register_numbered<T>(
        &mut self,
        keyexpr_pattern: &str,
        allowed_origin: crate::locality::Locality,
        links: RowLinks,
        complete: bool,
        make: impl FnOnce(QueryableId) -> (C, T),
    ) -> Result<(QueryableId, T), RegisterError>
    where
        P: SeqsGrow,
    {
        // R221/R311gb — canonicalize into the bounded pattern buffer. A
        // grammar-invalid pattern falls back to the raw form (non-
        // breaking; the matcher still operates). An over-capacity
        // canonical form is a hard no-alloc failure. On the `alloc`
        // backing neither capacity branch is ever taken.
        let pattern: BoundedString<{ caps::MAX_KEYEXPR_BYTES }, P> =
            match crate::keyexpr_canon::canonize_keyexpr_as::<P>(
                keyexpr_pattern,
                crate::keyexpr_canon::KeyexprDialect::Pico,
            ) {
                Ok(canon) => canon,
                Err(crate::keyexpr_canon::KeyexprCanonError::ExceedsCapacity) => {
                    return Err(RegisterError::KeyexprTooLong);
                }
                Err(err) => {
                    crate::diag_warn!(
                        "QueryableRegistry::register: keyexpr `{keyexpr_pattern}` is not \
                         canonical ({err}); storing raw form. The matcher still operates \
                         but the stored chunks may drift from the canonical form a peer emits."
                    );
                    let mut raw = BoundedString::default();
                    raw.push_str(keyexpr_pattern)
                        .map_err(|_| RegisterError::KeyexprTooLong)?;
                    raw
                }
            };
        // A pattern past the session's key bound is refused as one the row cannot hold.
        if !self.key_quota.admits_in::<P>(pattern.len()) {
            return Err(RegisterError::KeyexprTooLong);
        }
        // The quota before an id is taken: a refused registration changes nothing.
        if !self
            .quota
            .admits_in::<P>(self.queryables.len().saturating_add(1))
        {
            return Err(RegisterError::TableFull);
        }
        // The row's key before an id is taken too: a pattern with no room where the registry keeps
        // its keys is refused as a full table refuses it.
        let key = self.keys.key(&pattern).map_err(|unkept| match unkept {
            KeyUnkept::TooLong => RegisterError::KeyexprTooLong,
            KeyUnkept::NoRoom => RegisterError::TableFull,
        })?;
        let id = QueryableId(self.ids.take().ok_or(RegisterError::IdsExhausted)?);
        let pattern_facts = crate::keyexpr_match::KeyFacts::of(&pattern);
        let (sink, kept) = make(id);
        // A row the table has no room for gives its id back, so a refused registration spends
        // none.
        let stored = self.queryables.push(Queryable {
            id,
            pattern: key,
            pattern_facts,
            allowed_origin,
            links,
            complete,
            sink,
        });
        if stored.is_err() {
            self.ids.give_back(id.0);
            return Err(RegisterError::TableFull);
        }
        Ok((id, kept))
    }

    /// Remove a previously-registered queryable. Returns `true` if
    /// the id was found and removed. Idempotent — calling on an id
    /// that was never registered or already removed returns `false`
    /// without panicking.
    pub fn unregister(&mut self, id: QueryableId) -> bool {
        let before = self.queryables.len();
        self.queryables.retain(|q| q.id != id);
        before != self.queryables.len()
    }

    /// Number of currently-registered queryables.
    pub fn len(&self) -> usize {
        self.queryables.len()
    }

    /// Whether the registry holds any queryable.
    pub fn is_empty(&self) -> bool {
        self.queryables.is_empty()
    }

    /// R311y797 — the SESSION-LOCAL half of a querier's matching status:
    /// `true` iff at least one queryable registered on THIS session would
    /// be reached by a local query on `query_keyexpr` under the querier's
    /// target. The queryable-plane twin of
    /// [`crate::pubsub::SubscriberTable::has_local_matching`] (R311y788),
    /// and the fact `Querier::get_matching_status` was missing: the poll
    /// consulted the REMOTE registry alone while this session's own
    /// `query` already dispatched into this table.
    ///
    /// The filters are pico's, in pico's order
    /// (`vendor/zenoh-pico/src/net/filtering.c:146-152`):
    ///
    /// 1. the queryable's own `allowed_origin` must permit a LOCAL origin
    ///    — a `Locality::Remote` queryable is not a target for its own
    ///    session's querier, and would not be fired by the private
    ///    `Queryable::matches` on the loopback leg either;
    /// 2. then EITHER the `AllComplete` arm — the queryable declared
    ///    itself `complete` AND its pattern INCLUDES the querier's keyexpr
    ///    — OR, for every other target, plain pattern INTERSECTION.
    ///
    /// zenoh computes the same two arms
    /// (`matching_status_local`, `zenoh/src/api/session.rs:1887-1894`) but
    /// omits filter 1, reading only the keyexpr; `P=` for the
    /// `session-matching` atom is pico, and pico's stricter answer is also
    /// the one that agrees with this registry's own dispatch rule — so a
    /// `true` here predicts a real delivery rather than a table entry.
    ///
    /// NOTE the deliberate asymmetry with the DISPATCH filter, which is
    /// upstream's and not wz's: dispatch admits an `AllComplete` query on
    /// `complete && INTERSECTS` (`Queryable::matches`, zenoh
    /// `session.rs:2430`) where matching status demands
    /// `complete && INCLUDES`. Inclusion is strictly stronger, so the
    /// verdict stays sound in the direction that matters — every pair this
    /// reports `true` for the dispatch would also fire.
    #[cfg(feature = "storage-profile")]
    pub fn has_local_matching(&self, query_keyexpr: &str, require_complete: bool) -> bool {
        any_local_queryable(&self.queryables, query_keyexpr, require_complete)
    }
}

// The borrowed fire takes its output as a trait object, so it is the table's one entry that asks
// its sinks to be `QuerySink`s; the wire dispatch asks a `ResponderSink`.
impl<C: QuerySink, P: Storage, I> QueryableRegistry<C, P, I> {
    /// R311gb (Track 2) — no-heap fire entry: match `query`'s keyexpr
    /// against every queryable and hand each matching sink the record
    /// and the caller-supplied [`ReplyOut`], applying the
    /// locality + target-completeness filter (`target = None` for the
    /// BestMatching / All default; `Some(AllComplete)` restricts to complete
    /// queryables). Borrow-driven (no owned `Query` materialization,
    /// no per-match `QueryResponder` accumulator), so it is the MCU
    /// no-heap dispatch path; the AP wire path
    /// (`fire_query`)
    /// shares the same per-queryable match SSOT
    /// (`Queryable::matches`) but builds a fresh `QueryResponder`
    /// per match to stage owned `QueryReply` records for the wire.
    /// Returns the count of sinks fired.
    ///
    /// Unlike the wire path, the single `reply_out` is shared across all
    /// matched queryables — the consumer owns its lifecycle (an MCU
    /// `ReplyOut` typically injects into a statechart rather than
    /// accumulating), so any per-queryable reset is the consumer's
    /// responsibility.
    pub fn dispatch_borrowed(
        &mut self,
        query: &QueryRef<'_>,
        reply_out: &mut dyn ReplyOut,
        is_remote: bool,
        target: Option<QueryTarget>,
    ) -> usize {
        let keyexpr = query.keyexpr;
        let keyexpr_facts = crate::keyexpr_match::KeyFacts::of(keyexpr);
        fire_queryables(
            &mut self.queryables,
            keyexpr,
            keyexpr_facts,
            HeardFrom::remote_through(is_remote, FaceLink::UNNAMED),
            target,
            |_, sink| {
                if let Some(sink) = sink.held() {
                    sink.handle(query, reply_out);
                }
            },
        )
    }
}

/// R311y337 — what `QueryPeer::dispatch_request` did with one inbound
/// Request. Two facts, deliberately separate, because the caller's Final
/// obligation keys on the FIRST and not the second.
///
/// zenoh decides the same way, structurally: its wire entry
/// (`Primitives::send_request`, `zenoh/src/api/session.rs:2769-2792`) reaches
/// `handle_query` ONLY for a `RequestBody::Query` whose wire_expr resolves —
/// a non-Query body never enters the match arm, and an unresolvable keyexpr
/// takes the `Err(err) => error!("Received Query for unknown key_expr")` leg
/// and returns. Once inside `handle_query`, the `QueryInner` is built WITHOUT
/// EVER CONSULTING THE QUERYABLE SET (`:2440-2450`) and `impl Drop for
/// QueryInner` (`api/queryable.rs:75-83`) sends the ResponseFinal — only the
/// callback loop is gated on `!queryables.is_empty()`, so a zero-match query
/// simply never moves the inner into a `Query` and drops it at scope end. So
/// "entered handle_query" is the debt, and the match count is not. (Precisely:
/// one guard does sit between entry and the inner — `let Ok(primitives) =
/// state.primitives() else { return }` at `:2421-2423`, a closed/closing
/// session. wz has no counterpart arm: an inbound Request implies a live
/// transport, and a closed session emits nothing at all rather than owing a
/// Final. It is orthogonal to the match count, which is the axis at issue.) zenoh-pico states it outright on the same
/// boundary: `if (qle_nb == 0) { ...; _z_session_send_reply_final(zn, qid,
/// is_local); return _Z_RES_OK; }` (`vendor/zenoh-pico/src/session/queryable.c:246-252`).
/// R2594 — what a query's REQUEST ENVELOPE says about it, beside its body: the
/// correlation id, the completeness target and the QoS every reply inherits.
/// For a local query the requester's options stand in for the envelope.
///
/// Grouped because the fan-out reads all three once per query and never per
/// queryable, and the positional list had outgrown clippy's argument budget
/// the moment the QoS joined it.
///
/// R3061 -- public, because `QueryableRegistry::local_query_with_value` takes it: that entry
/// point carries a value beside these three and has no argument left to spend on them
/// singly.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
#[derive(Debug, Clone, Copy)]
pub struct QueryEnvelope {
    /// The request id (correlation key).
    pub rid: crate::wire_id::RequestId,
    /// The requester's completeness target.
    pub target: Option<QueryTarget>,
    /// The requester's QoS, which every reply inherits.
    pub qos: QosLevel,
    /// How the session that answers reads which reply keys the query accepts: the dialect of
    /// the API the session was opened through.
    pub reply_keys: crate::reply_acceptance::ReplyKeyDialect,
}

/// What a queryable is shown of one inbound query beside its keyexpr: each
/// field already under the feature gate that decides whether a queryable may
/// see it. Built from the owned query
/// (`fire_query`) or from a Request read where
/// its frame lies (`dispatch_request_in_place`), and fired by one body
/// (`QueryPeer::fire_projection`).
#[cfg(all(feature = "request-query", feature = "storage-profile"))]
struct QueryProjection<'q> {
    /// The selector parameters.
    parameters: Option<&'q [u8]>,
    /// The attachment's bytes.
    attachment: Option<&'q [u8]>,
    /// The querier's source info.
    source_info: Option<crate::sample::SourceInfo>,
    /// The value in its plain shape, read off the chain where it lies: its encoding's packed id
    /// and schema, and its payload. A build with no heap does not project a query's value: its
    /// encoding is an owned hint, and the queryables of such a build (the admin space) read none.
    #[cfg(feature = "alloc")]
    plain_value: Option<crate::encoding::ValueParts<'q>>,
    /// The value held as shareable bytes: un-swapped out of shared memory, or a
    /// range of a frame the link lent. Preferred over `plain_value` when present.
    #[cfg(feature = "alloc")]
    shared_value: Option<(crate::sample::EncodingHint, crate::link::RxBytes)>,
    /// The attachment held as shareable bytes, beside `attachment`.
    #[cfg(feature = "alloc")]
    attachment_shared: Option<crate::link::RxBytes>,
    /// The timestamp stack the query carried, when it is instrumented.
    #[cfg(feature = "pubsub-ts-stack")]
    ts_stack: Option<&'q crate::ts_stack::TsStack>,
}

/// Whether a query's parameters or its attachment are longer than the bound for each admits.
/// Taking the bounds as arguments keeps the rule testable at every value, where a build or a
/// snapshot fixes only one.
#[cfg(all(feature = "request-query", feature = "storage-profile"))]
const fn request_past_bounds(
    parameters: Option<&[u8]>,
    attachment: Option<&[u8]>,
    max_parameters: crate::limit_binding::Quota,
    max_attachment: crate::limit_binding::Quota,
) -> bool {
    const fn past(field: Option<&[u8]>, bound: crate::limit_binding::Quota) -> bool {
        match field {
            Some(bytes) => !bound.admits(bytes.len()),
            None => false,
        }
    }
    past(parameters, max_parameters) || past(attachment, max_attachment)
}

#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispatchOutcome {
    /// Whether the Request carried a RESOLVABLE Query body and was therefore
    /// routed through the queryable table — wz's boundary equivalent of zenoh
    /// entering `handle_query` — or a publication (a Put or a Del) whose key
    /// resolves, routed to no queryable.
    ///
    /// `true` means the requester is owed EXACTLY ONE ResponseFinal, whatever
    /// [`matched`](Self::matched) is: a query that reached the table and found
    /// nobody still gets its stream terminated, or the requester waits out its
    /// own timeout for an answer that was never coming.
    ///
    /// `false` is the two arms that are not application-visible at all — a
    /// body of an unknown tag, or a keyexpr the peer table cannot resolve. Neither owes
    /// anything, matching zenoh's two pre-`handle_query` exits above.
    pub dispatched: bool,
    /// How many queryables the query matched and fired, in registration order.
    /// `0` is a legal outcome of a real dispatch and does NOT discharge the
    /// Final — read [`dispatched`](Self::dispatched) for that.
    pub matched: usize,
    /// Whether the Request carried a Query body whose keyexpr this node could not
    /// resolve (an id the peer never declared to it, or no key at all). Such a query is not
    /// dispatched, and the node owes it a Final only when its
    /// `query-unanswerable-final` policy is `empty-final`
    /// ([`QueryPeer::set_unanswerable_final`]).
    pub unresolved: bool,
}

#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
impl DispatchOutcome {
    /// The Request never reached the queryable table and its key was not the
    /// reason (a body of an unknown tag, or a value that could not be read):
    /// nothing fired and nothing is owed.
    pub const NOT_DISPATCHED: Self = Self {
        dispatched: false,
        matched: 0,
        unresolved: false,
    };

    /// A Query body whose keyexpr does not resolve: nothing fired, and the Final
    /// is owed only by a node that answers such a query.
    pub const UNRESOLVED: Self = Self {
        dispatched: false,
        matched: 0,
        unresolved: true,
    };

    /// A query routed through the table, matching `matched` queryables.
    pub const fn routed(matched: usize) -> Self {
        Self {
            dispatched: true,
            matched,
            unresolved: false,
        }
    }

    /// Whether this outcome owes the requester a Final, under the session's
    /// `query-unanswerable-final` value: every routed query does, and an unresolved
    /// one does when the node answers such queries.
    pub const fn owes_final(&self, answers_unresolved: bool) -> bool {
        self.dispatched || (self.unresolved && answers_unresolved)
    }
}

// R311gb (Track 2) — owned wire-dispatch surface: these entry points
// consume an owned `wz_codecs::query::Query` / `Request` / a
// `Vec<QueryReply>` accumulator, so they gate on `all(codec-request,
// alloc)` (the `codec-request` codec_group + the `alloc` reply
// accumulator). The control plane above (table + register + matching +
// `dispatch_borrowed`) stays un-gated.
/// Whether a Request whose body is `body` may owe a Final as it arrives, and so is refused before
/// anything runs for it where no Final could be held: a Query, and a publication, a Put or a Del
/// (`crate::network_message::request_publication`). Any other body owes nothing.
#[cfg(all(
    feature = "codec-request",
    feature = "storage-profile",
    feature = "alloc"
))]
fn arrives_owing(body: &RequestOwnedVariant) -> bool {
    #[cfg(feature = "request-put-del")]
    if matches!(
        body,
        RequestOwnedVariant::CodecZenohMsgPut(_) | RequestOwnedVariant::CodecZenohMsgDel(_)
    ) {
        return true;
    }
    // A body read past by its framing owes nothing, as a Query no queryable of this build
    // answers owes nothing.
    #[cfg(feature = "request-query")]
    if matches!(body, RequestOwnedVariant::CodecZenohQuery(_)) {
        return true;
    }
    let _ = body;
    false
}

/// A Request whose body a build without `request-query` reads past owes no Final as it arrives,
/// held owned as where it lies.
#[cfg(all(
    test,
    feature = "codec-request",
    feature = "storage-profile",
    feature = "alloc",
    not(feature = "request-query")
))]
mod crossed_body {
    use super::{arrives_owing, RequestOwned, RequestOwnedVariant};
    use sce_forge_runtime::codec::SceCursor;

    /// Turned red by a crossed body counted among the Requests that owe a Final.
    #[test]
    fn a_crossed_body_owes_no_final_held_owned() {
        let bytes = [0x5C, 0x07, 0x05, 0x03];
        let request = RequestOwned::decode(&mut SceCursor::new(&bytes)).expect("the Request reads");
        assert!(matches!(request.body, RequestOwnedVariant::Crossed(_)));
        assert!(!arrives_owing(&request.body));
    }
}

/// What a publication's Request, a Put or a Del, is owed once its key is read: where the key
/// resolves, its Final, whoever subscribes to the key, as a query routed to no queryable is owed
/// one; where it does not, what a query whose key does not resolve is owed. zenoh-pico answers a
/// publication once its key reads, and drops it with no answer where it does not
/// (`vendor/zenoh-pico/src/session/subscription.c` @
/// `_Z_RETURN_IF_ERR(_z_get_keyexpr_from_wireexpr(zn, &out->ke, wireexpr, peer, true));`).
/// Asked by the owned path alone (`owned_publication_outcome`); the in-place one reads the same
/// rule off its own match.
#[cfg(all(
    feature = "codec-request",
    feature = "storage-profile",
    feature = "request-put-del",
    feature = "alloc"
))]
const fn publication_outcome(resolves: bool) -> DispatchOutcome {
    if resolves {
        DispatchOutcome::routed(0)
    } else {
        DispatchOutcome::UNRESOLVED
    }
}

/// `publication_outcome` of the owned `request`, its key read through `spaces` as a query's is:
/// a key past the bounded buffer is composed as a string of its own.
#[cfg(all(
    feature = "codec-request",
    feature = "storage-profile",
    feature = "request-put-del",
    feature = "alloc"
))]
fn owned_publication_outcome<PS: Storage, OS: Storage>(
    request: &RequestOwned,
    spaces: MappingSpaces<'_, PS, OS>,
) -> DispatchOutcome {
    let resolves =
        match resolve_wireexpr_into(&request.keyexpr.body, spaces, &mut KeyexprBuf::new()) {
            Ok(key) => key.is_some(),
            Err(KeyexprPastBound) => resolve_wireexpr_in(&request.keyexpr.body, spaces).is_some(),
        };
    publication_outcome(resolves)
}

#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
impl<C: ResponderSink, P: Storage, I> QueryableRegistry<C, P, I> {
    /// R238 — in-process query loopback mirror of
    /// `crate::pubsub::SubscriberTable::local_publish`. Fans the
    /// `(rid, keyexpr, query)` triple into every matching queryable
    /// that allows `Locality::SessionLocal` (or `Locality::Any`),
    /// pushing each callback's emitted [`QueryReply`] records into
    /// `replies`. The caller drains `replies` after the call —
    /// typically into an in-process [`crate::reply::ReplyRegistry`]
    /// pending entry so the self-`z_get` requester observes its own
    /// queryables' replies without a wire round-trip.
    ///
    /// Caller precondition: `keyexpr` is the already-resolved literal
    /// form. Unlike [`QueryPeer::dispatch_request`], this method does NOT
    /// consult the peer keyexpr table — the loopback path bypasses
    /// the peer's DECLARE alias table because the caller is local.
    /// If the application uses outbound aliasing
    /// (`SessionLinkActions::send_declare_keyexpr` +
    /// `Session::publish_aliased_auto`), the caller should resolve
    /// the alias through `SessionLinkActions::resolve_outbound_mapping`
    /// or pre-known literal before invoking `local_query`. Typical
    /// caller: a future `Session::query` API (carry) routes the
    /// requester's literal keyexpr into both the outbound
    /// `send_request_query` (wire branch) and `local_query` (loopback
    /// branch) per the same `Locality` predicate that
    /// `Session::publish` uses on the publish side.
    ///
    /// Returns nothing; the count of fired callbacks can be inferred
    /// from `replies.len()` delta when at least one Reply is emitted
    /// per callback (typical AP pattern). Mirrors zenoh-pico's
    /// `_z_trigger_queryables` invoked with `_z_query_t.zn_session ==
    /// self` (the in-process variant); the wire path's
    /// `_z_trigger_queryables_impl` is the `dispatch_request`
    /// equivalent here.
    ///
    /// `target` is the requester's `QueryTarget` (the loopback caller lifts it
    /// from the GET options — it is NOT carried in the `QueryOwned` body, which
    /// holds only queryable-visible slots). `None` = the BestMatching / All
    /// default (every matching SessionLocal queryable fires);
    /// `Some(AllComplete)` restricts to complete queryables, mirroring the wire
    /// path's `dispatch_request` completeness filter on one host.
    ///
    /// `qos` is the requester's QoS, lifted from the GET options for the same
    /// reason `target` is: the body does not carry it. R2594 — upstream hands a
    /// local query the get's own QoS exactly as it hands a remote one its
    /// Request's, so a session-local queryable's replies inherit it the same
    /// way.
    ///
    /// R311dx — gate carried by the enclosing
    /// `#[cfg(all(codec-request, alloc))] impl` (the `&QueryOwned` param).
    #[cfg(all(feature = "alloc", feature = "request-query"))]
    pub fn local_query(
        &mut self,
        rid: crate::wire_id::RequestId,
        keyexpr: &str,
        query: &QueryOwned,
        target: Option<QueryTarget>,
        qos: QosLevel,
        replies: &mut dyn StagesReplies,
    ) -> usize {
        // A loopback query is built in this process, so its value is never a list
        // of slices after a marker: there is nothing to un-swap.
        self.local_query_with_value(
            QueryEnvelope {
                rid,
                target,
                qos,
                reply_keys: crate::reply_acceptance::ReplyKeyDialect::Zenoh,
            },
            keyexpr,
            query,
            None,
            replies,
        )
    }

    /// [`Self::local_query`] for a query whose VALUE this session may hold as a shareable
    /// buffer, a chunk of shared memory it allocated (R3061): with `Some(value)` every
    /// matched queryable is handed `value` as the value, through
    /// [`QueryRef::payload_shared`], in place of whatever bytes the loopback body
    /// carries. `None` is [`Self::local_query`] exactly.
    ///
    /// The loopback body is a codec-shaped message and has no slot for a buffer, which is
    /// why the value rides beside it and not in it. `value.0` is the encoding the body's
    /// own value ext would have carried, and `value.1` is the same bytes the body carries
    /// for a build that reads only the plain shape, so the two readings agree.
    #[cfg(all(feature = "alloc", feature = "request-query"))]
    pub fn local_query_with_value(
        &mut self,
        envelope: QueryEnvelope,
        keyexpr: &str,
        query: &QueryOwned,
        value: Option<(crate::sample::EncodingHint, crate::link::RxBytes)>,
        replies: &mut dyn StagesReplies,
    ) -> usize {
        ask_local_queryables(self, &mut (), envelope, keyexpr, query, value, replies)
    }

    /// [`Self::local_query_with_value`] for a query that is instrumented: every matched queryable
    /// is shown `ts_stack` as the timestamp stack of the query, which for a query of the
    /// session's own is the one of its loopback leg (the interceptions of the node that asked,
    /// and the one of the node that answers).
    #[cfg(all(
        feature = "alloc",
        feature = "request-query",
        feature = "pubsub-ts-stack"
    ))]
    pub fn local_query_with_stack(
        &mut self,
        envelope: QueryEnvelope,
        keyexpr: &str,
        query: &QueryOwned,
        value: Option<(crate::sample::EncodingHint, crate::link::RxBytes)>,
        ts_stack: Option<&crate::ts_stack::TsStack>,
        replies: &mut dyn StagesReplies,
    ) -> usize {
        let projection = project_owned_query(query, value, ts_stack);
        fire_query(
            self,
            &mut (),
            Asker {
                heard: HeardFrom::Session,
                requester: None,
            },
            envelope,
            keyexpr,
            projection,
            replies,
        )
    }
}

/// The session's own query on `keyexpr` asked of `queryables`, each matched row through `cx`
/// ([`QueryDelivered`]): [`QueryableRegistry::local_query_with_value`] for a table of either kind and
/// a context of the caller's, so a table whose rows are asked by a context of their own answers
/// the session's own gets by the rule its peers' queries are answered by. How many rows were asked.
#[cfg(all(
    feature = "request-query",
    feature = "storage-profile",
    feature = "alloc"
))]
pub fn ask_local_queryables<L: LocalQueryables, X>(
    queryables: &mut L,
    cx: &mut X,
    envelope: QueryEnvelope,
    keyexpr: &str,
    query: &QueryOwned,
    value: Option<(crate::sample::EncodingHint, crate::link::RxBytes)>,
    replies: &mut dyn StagesReplies,
) -> usize
where
    L::Sink: QueryDelivered<X, L::RowId>,
{
    let projection = project_owned_query(
        query,
        value,
        #[cfg(feature = "pubsub-ts-stack")]
        None,
    );
    fire_query(
        queryables,
        cx,
        Asker {
            heard: HeardFrom::Session,
            requester: None,
        },
        envelope,
        keyexpr,
        projection,
        replies,
    )
}

/// `ask_local_queryables` for the session's own query read where its parts lie, as the record
/// each matched row is handed (`query`, which `QueryOptionsOf::own_query` reads off the
/// options): no Query is built for it and none read back. The record is the
/// session's own, whatever it says of its origin. How many rows were asked.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
pub fn ask_local_queryables_lent<L: LocalQueryables, X>(
    queryables: &mut L,
    cx: &mut X,
    target: Option<QueryTarget>,
    reply_keys: crate::reply_acceptance::ReplyKeyDialect,
    query: &crate::query_sink::QueryRef<'_>,
    replies: &mut dyn StagesReplies,
) -> usize
where
    L::Sink: QueryDelivered<X, L::RowId>,
{
    let query = crate::query_sink::QueryRef {
        is_local: true,
        requester: None,
        ..*query
    };
    fire_record(
        queryables,
        cx,
        HeardFrom::Session,
        target,
        reply_keys,
        &query,
        replies,
    )
}

/// The dispatch of what this face's peer asks: a Request routed through the session's queryables,
/// its replies staged and the Final it owes recorded beside them.
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
impl QueryPeer {
    /// Whether a query whose key does not resolve through `spaces` is owed a Final: when the
    /// session answers such queries ([`Self::answers_unresolved_queries`]), and under either
    /// value once the peer's table has refused an id the peer declared for want of room. The key
    /// may then be one the peer did declare and only this node's bound lost, as a query past the
    /// face's size bounds is lost to it, so the asker is told at once that nothing will come
    /// rather than left to its own timeout. The table keeps no refused id, only their count, so a
    /// face that has refused one answers every query whose key it cannot resolve.
    pub fn owes_unresolved_final<PS: Storage, OS: Storage>(
        &self,
        spaces: &MappingSpaces<'_, PS, OS>,
    ) -> bool {
        self.answers_unresolved_queries() || spaces.peer().refusals() != 0
    }

    /// Route an inbound `Request` through the queryable table.
    ///
    /// - Only a Query body reaches the queryables. A publication's body, a
    ///   Put or a Del, reaches none and is routed to no queryable where its
    ///   key resolves, so it owes its Final as such a query does, after its
    ///   subscribers were handed it by the subscribers' side
    ///   (`crate::network_message::request_publication`). A body of an
    ///   unknown tag is not dispatched.
    /// - The Request keyexpr is resolved through `peer_keyexpr_table`
    ///   (the shared mapping populated by the subscriber side's
    ///   `absorb_declare` from inbound `Declare(DeclKexpr)`). The
    ///   composition rule mirrors `dispatch_push`:
    ///   * `id == 0`                    → keyexpr = suffix or empty
    ///   * `id != 0`, suffix = None     → keyexpr = `table[id]`
    ///   * `id != 0`, suffix = Some(s)  → keyexpr = `table[id]` + s
    ///
    ///   Un-resolvable mapping ids (peer hasn't declared the id yet,
    ///   or the declaration arrived through a path the table has not
    ///   yet absorbed) drop the dispatch silently rather than firing
    ///   on a partial keyexpr.
    /// - Each matched queryable fires once, in registration order.
    ///   The callback's `&mut QueryResponder` pushes outbound
    ///   replies into `replies`; the caller drains `replies` after
    ///   `dispatch_request` returns and encodes each into a
    ///   Response frame on the wire (R121j-5c).
    ///
    /// R311dx — `codec-request`-gated: the `&RequestOwned` parameter
    /// type lives in the `codec-request` codec_group, so a
    /// `codec-request`-OFF subset elides this entry point entirely
    /// (wire-data-helper exemption to R311g1 signature stability,
    /// mirror of `SubscriberRegistry::dispatch_push`). Gate carried by
    /// the enclosing `#[cfg(all(codec-request, alloc))] impl`.
    #[cfg(feature = "alloc")]
    pub fn dispatch_request<'a, L: LocalQueryables, PS: Storage, OS: Storage>(
        &mut self,
        queryables: &mut L,
        request: &RequestOwned,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        replies: &mut dyn StagesReplies,
    ) -> DispatchOutcome
    where
        L::Sink: ResponderSink,
    {
        self.dispatch_request_with(queryables, &mut (), request, peer_keyexpr_table, replies)
    }

    /// [`Self::dispatch_request`], each matched row asked through `cx` ([`QueryDelivered`]).
    #[cfg(feature = "alloc")]
    pub fn dispatch_request_with<'a, L: LocalQueryables, X, PS: Storage, OS: Storage>(
        &mut self,
        queryables: &mut L,
        cx: &mut X,
        request: &RequestOwned,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        replies: &mut dyn StagesReplies,
    ) -> DispatchOutcome
    where
        L::Sink: QueryDelivered<X, L::RowId>,
    {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        // A Query reaches the queryables; a publication reaches none and is owed its Final
        // as its key reads (`owned_publication_outcome`); any other body, one read past by its
        // framing included, owes nothing.
        match &request.body {
            #[cfg(feature = "request-query")]
            RequestOwnedVariant::CodecZenohQuery(query) => self.dispatch_query_with(
                queryables,
                cx,
                request,
                query,
                peer_keyexpr_table,
                replies,
            ),
            #[cfg(feature = "request-put-del")]
            RequestOwnedVariant::CodecZenohMsgPut(_) | RequestOwnedVariant::CodecZenohMsgDel(_) => {
                owned_publication_outcome(request, peer_keyexpr_table)
            }
            _ => {
                #[cfg(not(feature = "request-query"))]
                let _ = (queryables, cx, replies, peer_keyexpr_table);
                DispatchOutcome::NOT_DISPATCHED
            }
        }
    }

    /// The Query `query` that `request` carries, routed to the queryables that match its key:
    /// the rest of [`Self::dispatch_request_with`] for that body.
    #[cfg(all(feature = "alloc", feature = "request-query"))]
    fn dispatch_query_with<'a, L: LocalQueryables, X, PS: Storage, OS: Storage>(
        &mut self,
        queryables: &mut L,
        cx: &mut X,
        request: &RequestOwned,
        query: &QueryOwned,
        peer_keyexpr_table: MappingSpaces<'a, PS, OS>,
        replies: &mut dyn StagesReplies,
    ) -> DispatchOutcome
    where
        L::Sink: QueryDelivered<X, L::RowId>,
    {
        // R3044 -- the value of a query that arrived as a list of slices after a
        // shared-memory marker is read and acknowledged FIRST, before the query is
        // routed, as upstream's transport does for every message that carries a
        // payload (`io/zenoh-transport/src/unicast/universal/rx.rs` @
        // `map_zmsg_to_shmbuf(`). Two things follow from the order. A query that
        // routing then refuses has still arrived, so its slices are already given
        // back and acknowledged when the keyexpr below fails to resolve. And a
        // value that cannot be read drops the WHOLE query, with no Final, which is
        // what upstream does when mapping fails: the requester is not told
        // anything it could act on, and no queryable sees a query whose value is
        // a descriptor.
        #[cfg(feature = "transport-shm")]
        let unswapped_value = {
            let band = crate::declare_ext_qos::read_request_qos(request)
                .priority()
                .wire_byte() as usize;
            match self.unswap_query_value(query, band) {
                Ok(value) => value,
                Err(()) => return DispatchOutcome::NOT_DISPATCHED,
            }
        };
        #[cfg(not(feature = "transport-shm"))]
        let unswapped_value: Option<(crate::sample::EncodingHint, crate::link::RxBytes)> = None;

        // R311gn-follow — resolve via the shared resolve_wireexpr SSOT
        // (id==0 -> suffix verbatim; id!=0 -> table[id] + optional suffix;
        // None -> drop, covering the empty form + an undeclared id).
        // zenoh's twin exit: `Err(err) => error!("Received Query for unknown
        // key_expr")` returns before `handle_query`, so no Final is owed.
        //
        // S9b — resolved into a buffer on this frame ([`KeyexprBuf`]) and not into a
        // `String`: the keyexpr is lent from the request when one string IS it (an
        // `id == 0` reference, or the peer's literal for an id with no suffix), which
        // costs nothing, and composed in the buffer otherwise. On the fixed backing
        // the buffer is [`caps::MAX_KEYEXPR_BYTES`]; a keyexpr composed past it is
        // still ROUTED, resolved into a `String` as this path always did (the lent
        // path's documented fallback: such a query is delivered, not dropped), and
        // that one case is the only one that allocates.
        let mut composed = KeyexprBuf::new();
        let long;
        let resolved: &str =
            match resolve_wireexpr_into(&request.keyexpr.body, peer_keyexpr_table, &mut composed) {
                Ok(Some(r)) => r,
                Ok(None) => return DispatchOutcome::UNRESOLVED,
                Err(KeyexprPastBound) => {
                    long = match resolve_wireexpr_in(&request.keyexpr.body, peer_keyexpr_table) {
                        Some(r) => r,
                        None => return DispatchOutcome::UNRESOLVED,
                    };
                    &long
                }
            };

        // zenoh session.rs:2430 — the completeness filter reads the query's
        // `ext_target`. Absent / BestMatching / All -> None or All (every
        // matching queryable fires); `AllComplete` -> only complete queryables.
        // Read off the SAME wire Request the dispatch already holds, so no
        // signature change: the target rides the Request envelope, not the
        // Query body.
        let target = crate::request_routing_context::read_request_target(request);

        // R223 — every Request reaching dispatch_request has been
        // parsed off the wire, so the inner fan-out treats this as a
        // remote-origin dispatch. R238 — the same fan-out logic is
        // shared with [`QueryableRegistry::local_query`] (is_remote=false) so the
        // pattern-match / responder-build / callback-fire body lives
        // in `fire_query` once. The "deferred
        // self-publish loopback" carry note prior to R238 lands here:
        // the helper switch is the textbook resolution.
        //
        // R311y337 — past this point the query HAS been routed (wz's equivalent
        // of zenoh entering `handle_query`), so the requester is owed a Final
        // even if `matched` comes back 0.
        // R2594 — the query's QoS, off the same envelope as its target. Every
        // reply a matched queryable stages inherits it (upstream: `msg.ext_qos`
        // into `QueryInner::qos`, then into each reply builder).
        let qos = crate::declare_ext_qos::read_request_qos(request);
        let envelope = QueryEnvelope {
            rid: request.rid,
            target,
            qos,
            reply_keys: self.reply_keys,
        };
        // The timestamp stack the Request carries: the nodes it crossed recorded on it.
        #[cfg(feature = "pubsub-ts-stack")]
        let ts_stack =
            crate::ts_stack::read_ts_stack(request.extensions.entries().unwrap_or(&[]).iter());
        let projection = project_owned_query(
            query,
            unswapped_value,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack.as_ref(),
        );
        let matched = self.fire_projection(queryables, cx, envelope, resolved, projection, replies);
        DispatchOutcome::routed(matched)
    }

    /// The value of `query` when it arrived as a list of slices after a
    /// shared-memory marker: every slice read through the resolver and
    /// acknowledged at `band`, and the bytes returned with the value's encoding.
    ///
    /// `Ok(None)` is a query whose value is not that shape (no value, or the
    /// plain one, which the fan-out reads off the chain borrowed). `Err(())` is a
    /// value that could not be read, counted by the receive state, and the caller
    /// drops the whole query.
    #[cfg(feature = "transport-shm")]
    #[cfg(all(feature = "alloc", feature = "request-query"))]
    fn unswap_query_value(
        &mut self,
        query: &QueryOwned,
        band: usize,
    ) -> Result<Option<(crate::sample::EncodingHint, crate::link::RxBytes)>, ()> {
        use sce_forge_runtime::codec::SceList;
        use wz_codecs::query_ext_entry::QueryExtEntryOwnedVariant;
        // The value is the last entry of its identity, the one every reader of the chain reads
        // (`crate::ext_view::last_by_eid`); an earlier value it supersedes is not unswapped.
        let Some(ext) = crate::held_list::HeldList::entries(&query.extensions).and_then(|exts| {
            crate::ext_view::last_by_eid(exts, crate::ext_header::body_eid::QUERY_VALUE)
        }) else {
            return Ok(None);
        };
        let QueryExtEntryOwnedVariant::CodecZenohQueryValueZbuf(value) = &ext.body else {
            return Ok(None);
        };
        let wz_codecs::query_value_zbuf::QueryValueZbufAfterShm::AfterShm {
            encoding, slices, ..
        } = &value.after_shm
        else {
            return Ok(None);
        };
        // The encoding precedes the slices on the wire, in the same codec the
        // plain shape's leading bytes are read with.
        let encoding = crate::sample::EncodingHint::from_codec(encoding);
        match self
            .shm
            .unswap_slices(SceList::as_slice(slices.inner()), band)
        {
            Some(bytes) => Ok(Some((encoding, bytes))),
            None => Err(()),
        }
    }

    /// [`fire_query`] for a query this face's peer asks: one longer than the session allows reaches
    /// no queryable, and is counted ([`Self::oversize_refusals`]). It is still a query that was
    /// routed (the caller owes its final, as for one that matched nobody), so the asker's query
    /// ends with no reply and does not wait out its timeout. The one body both receive paths fire
    /// through is the one place the bound is read.
    #[cfg(feature = "request-query")]
    fn fire_projection<L: LocalQueryables, X>(
        &mut self,
        queryables: &mut L,
        cx: &mut X,
        envelope: QueryEnvelope,
        keyexpr: &str,
        projection: QueryProjection<'_>,
        replies: &mut dyn StagesReplies,
    ) -> usize
    where
        L::Sink: QueryDelivered<X, L::RowId>,
    {
        let (max_parameters, max_attachment) = self.query_size_bounds();
        if request_past_bounds(
            projection.parameters,
            projection.attachment,
            max_parameters,
            max_attachment,
        ) {
            self.oversize_refused = self.oversize_refused.saturating_add(1);
            return 0;
        }
        fire_query(
            queryables,
            cx,
            Asker {
                heard: HeardFrom::Peer(self.face),
                requester: self.requester(),
            },
            envelope,
            keyexpr,
            projection,
            replies,
        )
    }

    /// R121j-5c — drain a `Vec<NetworkMessage>` (typically the
    /// `FramePayload.messages` field surfaced by
    /// `crate::session_glue::drive_session_until_terminal`) through
    /// the queryable table. Each `NetworkMessage::Request` triggers
    /// at most one `dispatch_request` and, when that Request carried a
    /// RESOLVABLE Query body, also enqueues a `pending_final_rids`
    /// entry so the caller emits exactly one matching `ResponseFinal`
    /// after all per-rid replies have been sent (zenoh-pico semantics:
    /// "many Reply + exactly one Final" per Query).
    ///
    /// R311y337 — the trigger is [`DispatchOutcome::dispatched`], NOT the
    /// match count: a query that reached the table and matched ZERO
    /// queryables still owes its requester the terminator, exactly as
    /// zenoh (Drop of the unconditionally-built `QueryInner`) and pico
    /// (`if (qle_nb == 0) { ... send_reply_final }`) do. Keying on the
    /// match count starved such a requester until its own timeout.
    ///
    /// `pending_replies` accumulates outbound replies in arrival
    /// order. `pending_final_rids` accumulates the rids for which
    /// the caller still owes a Final. Both vecs are caller-owned so
    /// the caller may batch multiple poll cycles before draining,
    /// e.g. for backpressure or coalesced send.
    ///
    /// A `Request(Query)` whose keyexpr is un-resolvable (mapping_id
    /// references an entry the peer never declared) does NOT enqueue
    /// a Final — the query never reached the table, so the wire-level
    /// contract is "no Reply, no Final". zenoh's twin: an unresolvable
    /// wire_expr takes the `Err(err) => error!(..)` leg and never enters
    /// `handle_query`, so no `QueryInner` is built and none is dropped
    /// (session.rs:2769-2792). This is NOT the zero-match case, which
    /// DOES owe a Final — see the note above.
    ///
    /// A publication's Request, a Put or a Del body, reaches no queryable and
    /// enqueues its Final on the rule a query routed to no queryable owes one by:
    /// its subscribers are handed it by the subscribers' side
    /// (`crate::network_message::request_publication`). A body of an unknown
    /// tag enqueues nothing.
    #[cfg(feature = "alloc")]
    pub fn dispatch_messages<'a, L: LocalQueryables, F: RequestFinals, PS: Storage, OS: Storage>(
        &mut self,
        queryables: &mut L,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        pending_replies: &mut dyn StagesReplies,
        pending_final_rids: &mut F,
    ) where
        L::Sink: ResponderSink,
    {
        self.dispatch_messages_with(
            queryables,
            &mut (),
            messages,
            peer_keyexpr_table,
            pending_replies,
            pending_final_rids,
        );
    }

    /// [`Self::dispatch_messages`], each matched row asked through `cx` ([`QueryDelivered`]).
    #[cfg(feature = "alloc")]
    pub fn dispatch_messages_with<
        'a,
        L: LocalQueryables,
        X,
        F: RequestFinals,
        PS: Storage,
        OS: Storage,
    >(
        &mut self,
        queryables: &mut L,
        cx: &mut X,
        messages: &[NetworkMessage],
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        pending_replies: &mut dyn StagesReplies,
        pending_final_rids: &mut F,
    ) where
        L::Sink: QueryDelivered<X, L::RowId>,
    {
        let peer_keyexpr_table = peer_keyexpr_table.into();
        // R311dx — the whole registry impl is `codec-request`-gated, so
        // `NetworkMessage::Request` (itself a `codec-request` variant) is
        // always present here; the prior R311r `#[cfg(not(codec-request))]`
        // no-op fall-through is subsumed by the enclosing impl gate. The
        // other (Push / Response / …) NetworkMessage variants this
        // registry does not handle simply fall through the `if let`.
        for message in messages {
            if let NetworkMessage::Request(req) = message {
                // R311y337 — the Final is owed iff the Request carried a
                // RESOLVABLE Query body, i.e. iff it actually reached the
                // queryable table. NOT iff a queryable matched.
                //
                // R311li got the direction right and stopped one arm short. It
                // moved the trigger off the staged-reply delta and onto the
                // match count, because a deferred sink stages zero replies at
                // dispatch time and a matched-but-silent handler still owes a
                // terminator. Its closing sentence — "Non-Query bodies and
                // un-resolvable keyexprs still owe nothing (matched == 0)" —
                // named two of the three ways `matched == 0` arises. The third,
                // a resolvable query that simply matched NOBODY, silently
                // inherited "owe nothing", and that was WRONG: both upstreams
                // terminate the stream there (zenoh builds `QueryInner` without
                // consulting the queryable set and its Drop sends the Final,
                // session.rs:2440-2450 + queryable.rs:75-83; pico says it
                // outright, `if (qle_nb == 0) { ...; _z_session_send_reply_final
                // (...); }`, queryable.c:246-252), and wz's OWN loopback leg
                // already emitted `deliver_local_final` unconditionally. The two
                // legs disagreed and the wire leg was the wrong one, so a query
                // matching nobody starved its requester until timeout — the very
                // harm R311li set out to kill, left alive on the arm it did not
                // name. R311y334 then widened the arm: an `AllComplete` query
                // now filters incomplete queryables out, manufacturing
                // `matched == 0` on a live, ordinary path.
                //
                // The two arms that DO legitimately owe nothing are exactly the
                // two `DispatchOutcome::NOT_DISPATCHED` returns, which mirror
                // zenoh's two pre-`handle_query` exits (session.rs:2769-2792).
                //
                // S9a — a Query that would owe a Final the table cannot hold is
                // refused BEFORE any queryable runs, and counted: a reply that no
                // Final can follow leaves the requester's `get` open until its own
                // timeout, and the handler's work would answer nobody. Only a
                // Query or a publication can owe one, so only they are refused.
                let arrival = if arrives_owing(&req.body) {
                    match Arrival::of(&mut *pending_final_rids, req.rid) {
                        Some(arrival) => arrival,
                        None => continue,
                    }
                } else {
                    Arrival::untaken(&mut *pending_final_rids, req.rid)
                };
                let outcome = self.dispatch_request_with(
                    queryables,
                    cx,
                    req,
                    peer_keyexpr_table,
                    pending_replies,
                );
                // R2595 — the terminator carries the QUERY's QoS, as every
                // reply before it does: upstream stamps it on the final from
                // the same `QueryInner::qos` the replies came from.
                let owes = outcome
                    .owes_final(self.owes_unresolved_final(&peer_keyexpr_table))
                    .then(|| crate::declare_ext_qos::read_request_qos(req));
                match owes {
                    Some(qos) => arrival.owe_final(qos),
                    None => arrival.close(),
                }
            }
        }
    }

    /// One record of the peer lent where its frame lies: a Request dispatched as a view over the
    /// frame, owing its Final on the owned form's rule; a record of any other kind is another
    /// plane's. What a dispatch that tells the record's kind hands a Request to.
    // Out of line, for the stack: the observer's fan (`SlotObserverOf::dispatch_event_among`)
    // calls each plane in turn, and each plane's temporaries stay in a frame of its own.
    #[inline(never)]
    pub fn dispatch_record<'a, L: LocalQueryables, X, F: RequestFinals, PS: Storage, OS: Storage>(
        &mut self,
        queryables: &mut L,
        cx: &mut X,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_keyexpr_table: impl Into<MappingSpaces<'a, PS, OS>>,
        pending_replies: &mut dyn StagesReplies,
        pending_final_rids: &mut F,
    ) where
        L::Sink: QueryDelivered<X, L::RowId>,
    {
        if let Some(request) = record.request_read() {
            self.dispatch_request_in_place(
                queryables,
                cx,
                in_place::LentRequest {
                    read: request,
                    #[cfg(feature = "alloc")]
                    effective_qos: record.effective_qos(),
                    #[cfg(all(feature = "rx-shared-bytes", feature = "request-query"))]
                    frame: record.frame(),
                },
                MappingSpaces::from_sender(peer_keyexpr_table.into(), record.sender()),
                pending_replies,
                pending_final_rids,
            );
        }
    }
}

/// What a queryable is shown of the owned query `query`, read off it ONCE for every queryable it
/// is matched against; the fan-out is [`fire_query`].
#[cfg(all(feature = "request-query", feature = "alloc"))]
fn project_owned_query<'q>(
    query: &'q QueryOwned,
    unswapped_value: Option<(crate::sample::EncodingHint, crate::link::RxBytes)>,
    #[cfg(feature = "pubsub-ts-stack")] ts_stack: Option<&'q crate::ts_stack::TsStack>,
) -> QueryProjection<'q> {
    // The projection inputs, extracted ONCE; the fan-out is
    // `fire_projection`.
    //
    // R311gb-3b-cleanup — extract the projection inputs ONCE per
    // matched queryable (the parameters byte slice and attachment
    // view are stable across all matched handlers for a single
    // inbound query); the fan-out builds one `QueryRef` from them.
    // The keyexpr field re-borrows the
    // dispatcher's `keyexpr` argument; the parameters field
    // borrows directly from `Query.parameters`; the attachment
    // view is extracted from the inbound extensions chain at R311v
    // (`extract_query_attachment`).
    // R311cj — query-selector-parameters gates the parameters
    // slice projection. cfg-off: callback always observes None.
    // R2844 — through the one projection the forwarder uses too.
    let parameters_view = query_parameters(query);
    let attachment_view = extract_query_attachment(query);
    // R311 — querier source-info, decoded once per inbound query into
    // this local; the fan-out's `QueryRef` lends it
    // (`.as_ref()`), matching the attachment/parameters borrow shape.
    let source_info_view = extract_query_source_info(query);
    // R311y248 — querier VALUE ext, decoded once per inbound query into
    // this local (owned encoding + borrowed payload); each matched
    // queryable's `QueryRef` lends both, matching the source_info
    // borrow shape.
    //
    // R3044 -- a value that arrived as a list of slices after a
    // shared-memory marker was read and acknowledged BEFORE this query was
    // routed (`dispatch_request`), and its bytes come in as `unswapped_value`
    // and are lent as they are; the plain shape is still read off the
    // chain here, borrowed.
    let plain_value = extract_query_value_parts(query);
    // R3061 -- the un-swapped value is held as the shareable type and LENT as it is,
    // so a value that is one shared-memory slice reaches each matched queryable as
    // the page it lies on (`QueryRef::payload_shared`) as well as the bytes of it.
    // Without `query-value` the application sees no value at all: the slices were
    // still read and acknowledged, which is owed whatever is delivered.
    #[cfg(not(feature = "query-value"))]
    let unswapped_value = {
        let _ = unswapped_value;
        None::<(crate::sample::EncodingHint, crate::link::RxBytes)>
    };
    // A plain value that arrived in a frame the link lent is LENT too, as the range of
    // that frame that follows its encoding, so a queryable that keeps the query takes a
    // second reference to the storage and not a copy of the bytes. It is the same run
    // of bytes `plain_value` borrows, so the two readings cannot disagree.
    let unswapped_value = unswapped_value.or_else(|| extract_query_value_shared(query));
    // The attachment likewise: the range of the frame, lent beside the value.
    let attachment_shared = extract_query_attachment_shared(query);
    QueryProjection {
        parameters: parameters_view,
        attachment: attachment_view,
        source_info: source_info_view,
        plain_value,
        shared_value: unswapped_value,
        attachment_shared,
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack,
    }
}

/// Who asks a query a fan-out delivers ([`fire_query`]).
#[cfg(all(feature = "request-query", feature = "storage-profile"))]
#[derive(Clone, Copy)]
struct Asker {
    /// This face's peer through its link, or the session itself: a queryable that answers only
    /// the session's own queries is not reached by a peer, nor one whose links do not admit it.
    heard: HeardFrom,
    /// Who the link proved the peer to be (decision D12): `None` when it proved no one, and for
    /// the session's own query.
    requester: Option<[u8; 16]>,
}

/// The fan-out itself, over a query already projected into what a queryable is shown
/// ([`QueryProjection`]): the owned query's projection and the one a Request read where its frame
/// lies makes are fired through this one body, over the queryables of either table, so the match,
/// the responder and the view a handler gets cannot differ between them. `cx` is what each
/// matched row is asked through ([`QueryDelivered`]).
#[cfg(all(feature = "request-query", feature = "storage-profile"))]
fn fire_query<L: LocalQueryables, X>(
    queryables: &mut L,
    cx: &mut X,
    asker: Asker,
    envelope: QueryEnvelope,
    keyexpr: &str,
    projection: QueryProjection<'_>,
    replies: &mut dyn StagesReplies,
) -> usize
where
    L::Sink: QueryDelivered<X, L::RowId>,
{
    let Asker { heard, requester } = asker;
    let QueryEnvelope {
        rid,
        target,
        qos,
        reply_keys,
    } = envelope;
    let QueryProjection {
        parameters: parameters_view,
        attachment: attachment_view,
        source_info: source_info_view,
        #[cfg(feature = "alloc")]
        plain_value,
        #[cfg(feature = "alloc")]
            shared_value: unswapped_value,
        #[cfg(feature = "alloc")]
        attachment_shared,
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack,
    } = projection;
    // The value as its parts, read where they lie: a shared value's off its hint, a plain one's in
    // the frame the query came in, so a holder that keeps the query past its call reads them
    // there. Without `query-value` no value reaches a queryable.
    #[cfg(all(feature = "alloc", feature = "query-value"))]
    let (payload, encoding) = match &unswapped_value {
        Some((encoding, bytes)) => (
            Some(bytes.as_slice()),
            Some((encoding.packed_id, encoding.schema.as_deref())),
        ),
        None => match plain_value {
            Some(parts) => (Some(parts.payload), Some((parts.packed_id, parts.schema))),
            None => (None, None),
        },
    };
    #[cfg(all(feature = "alloc", not(feature = "query-value")))]
    let (payload, encoding) = {
        let _ = plain_value;
        (None, None)
    };
    #[cfg(not(feature = "alloc"))]
    let (payload, encoding) = (None, None);
    let query = crate::query_sink::QueryRef {
        parameters: parameters_view,
        payload,
        encoding,
        attachment: attachment_view,
        source_info: source_info_view.as_ref(),
        // R311li — loopback origin marker (pico _is_local parity); the deferred Session-tier
        // sink routes its replies by this.
        is_local: heard == HeardFrom::Session,
        requester,
        // R3061 -- a value held as a shareable buffer is lent as one, and so is an attachment.
        // A build with no heap holds neither.
        #[cfg(feature = "alloc")]
        payload_shared: unswapped_value.as_ref().map(|(_, shared)| shared),
        #[cfg(feature = "alloc")]
        attachment_shared: attachment_shared.as_ref(),
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack,
        ..crate::query_sink::QueryRef::new(rid, keyexpr, qos)
    };
    fire_record(queryables, cx, heard, target, reply_keys, &query, replies)
}

/// The fan-out of a query already read into the record each matched queryable is handed
/// (`query`): the one body every origin's query is fired through, whether its record was
/// projected out of a Query ([`fire_query`]) or read off the session's own options
/// ([`ask_local_queryables_lent`]).
#[cfg(all(feature = "codec-request", feature = "storage-profile"))]
fn fire_record<L: LocalQueryables, X>(
    queryables: &mut L,
    cx: &mut X,
    heard: HeardFrom,
    target: Option<QueryTarget>,
    reply_keys: crate::reply_acceptance::ReplyKeyDialect,
    query: &crate::query_sink::QueryRef<'_>,
    replies: &mut dyn StagesReplies,
) -> usize
where
    L::Sink: QueryDelivered<X, L::RowId>,
{
    let crate::query_sink::QueryRef {
        rid, keyexpr, qos, ..
    } = *query;
    // R311y834 — resolved ONCE per inbound query beside the other
    // projections, because it is a property of the query rather than of any
    // matched queryable.
    let accept_mode = ReplyKeyExpr::from_parameter_bytes_in(reply_keys, query.parameters);
    // The query's key is read once for every queryable it is matched against.
    let keyexpr_facts = crate::keyexpr_match::KeyFacts::of(keyexpr);
    queryables.fire_matching_queryables(keyexpr, keyexpr_facts, heard, target, |id, row| {
        // R311y834 — the acceptance mode comes from the QUERY's own
        // selector parameters, the same token the requester's gate
        // reads (R311y833). `query.parameters` is already the
        // `query-selector-parameters`-gated projection, so a build that
        // cannot see parameters reads `MatchingQuery` — the guarantee,
        // never the opt-out — which is the safe direction.
        let mut responder =
            QueryResponder::over(rid, keyexpr, keyexpr_facts, accept_mode, qos, replies);
        // The record and the responder are handed over as their own types: a sink of one closed
        // type is called without a vtable (`ResponderSink`). The borrow of `replies` lives in
        // `responder` and ends when it drops at the end of this block, so the loop can borrow it
        // again for the next match.
        L::Sink::ask(cx, id, row, query, &mut responder)
    })
}

/// R311gb-3b — AP / `alloc`-profile convenience constructors. The
/// closure-taking `register` / `register_with_locality` wrappers live
/// here (on the `BoxedQuerySink` instantiation only) because they heap-
/// box the closure via [`BoxedQuerySink`]; the no-`alloc` profile
/// registers a consumer-supplied sink through the generic
/// [`register_sink`](QueryableRegistry::register_sink) instead. Mirror of
/// [`crate::pubsub::SubscriberRegistry`]'s `BoxedSink` convenience block.
///
/// R311gb (Track 2) — gated on `alloc` only (not `codec-request`): the
/// convenience wrappers funnel through the un-gated `register_sink`, so
/// the AP register surface composes in any `alloc` subset.
#[cfg(feature = "alloc")]
impl QueryableRegistry<BoxedQuerySink> {
    /// New empty AP registry backed by heap-boxed closures
    /// ([`BoxedQuerySink`]). The inferring shorthand for
    /// [`with_sink_backing`](QueryableRegistry::with_sink_backing):
    /// `QueryableRegistry::new()` fixes `C = BoxedQuerySink` so the
    /// closure-taking [`register`](Self::register) /
    /// [`register_with_locality`](Self::register_with_locality) wrappers
    /// are in reach without a turbofish.
    pub fn new() -> Self {
        Self::with_sink_backing()
    }
}

/// The closure-taking registrations of a registry of heap-boxed closures, whatever count it
/// numbers its queryables from.
#[cfg(feature = "alloc")]
impl<I: EntityIdSource> QueryableRegistry<BoxedQuerySink, Profile, I> {
    /// Register a queryable closure for a keyexpr pattern. The closure
    /// receives the query's record (`&QueryRef`: resolved keyexpr,
    /// parameters, attachment, rid, ...) and `&mut dyn ReplyOut` (the
    /// reply-emit surface), so one registry backs both heap and no-heap
    /// profiles. The closure is heap-boxed via [`BoxedQuerySink`].
    ///
    /// R223 — defaults [`Locality::Any`](crate::locality::Locality);
    /// use [`register_with_locality`](Self::register_with_locality)
    /// to restrict to one origin class.
    ///
    /// Admission is a partial operation, so this returns what
    /// [`register_sink`](QueryableRegistry::register_sink) returns on every
    /// backing, for the reason [`crate::pubsub::SubscriberRegistry::register`]
    /// gives: a fixed backing fills, and a growable one is held to the quota
    /// its creator stated ([`QueryableRegistry::limit_to`]).
    pub fn register(
        &mut self,
        keyexpr_pattern: &str,
        handler: impl FnMut(&QueryRef<'_>, &mut dyn crate::query_sink::ReplyOut) + Send + 'static,
    ) -> Result<QueryableId, RegisterError> {
        self.register_with_locality(keyexpr_pattern, crate::locality::Locality::Any, handler)
    }

    /// R223 — variant of [`register`](Self::register) that pins the
    /// locality filter explicitly. See
    /// [`crate::pubsub::SubscriberRegistry::register_with_locality`]
    /// for the dispatch-invariant rationale (every inbound Request
    /// is remote until self-publish loopback lands).
    ///
    /// It refuses as [`register`](Self::register) does.
    pub fn register_with_locality(
        &mut self,
        keyexpr_pattern: &str,
        allowed_origin: crate::locality::Locality,
        handler: impl FnMut(&QueryRef<'_>, &mut dyn crate::query_sink::ReplyOut) + Send + 'static,
    ) -> Result<QueryableId, RegisterError> {
        self.register_sink(
            keyexpr_pattern,
            allowed_origin,
            /*complete=*/ false,
            BoxedQuerySink::new(handler),
        )
    }
}

/// R121j-5c — build the wire-form `ResponseFinal` envelope that
/// terminates a Reply chain for `rid`. zenoh-pico semantics require
/// exactly one Final per inbound Query whose dispatch produced at
/// least one Reply (or Err); the caller passes each rid recorded in
/// `pending_final_rids` through this helper before the next outbound
/// frame.
///
/// The construction is shape-frozen by the SCE codegen for
/// `ResponseFinal`: `header = _Z_MID_N_RESPONSE_FINAL(0x1A)` + the
/// per-rid VLE. Future qos / responder envelope exts on ResponseFinal
/// will land via a separate setter (none exist on the wire today —
/// zenoh-pico's `_z_response_final_encode` emits only header + rid).
#[cfg(all(feature = "codec-response-final", feature = "alloc"))]
pub fn response_final_for(rid: crate::wire_id::RequestId) -> ResponseFinalOwned {
    // The header (0x1a, _Z_MID_N_RESPONSE_FINAL) and the absent extension chain are the codec's
    // default, made in the owned form itself, so there is no copy that could refuse.
    ResponseFinalOwned {
        request_id: rid,
        ..ResponseFinalOwned::default()
    }
}

// R311dx — the behavioural query tests exercise the full
// `codec-request` dispatch path (RequestOwned / QueryOwned fixtures),
// `into_response` (codec-response), the attachment / parameters / err
// emit arms, and the queryable callback fan-out. The module-level gate
// enumerates the union so a plain `cargo test -p wz-session-core`
// (default = alloc only) elides them, while the C1e lane enables the
// set explicitly (R311ds-c1c / C1d precedent). `query-queryable`
// implies `codec-request` + `codec-response`, so those two are covered
// transitively. The two `response_final_for` tests carry an additional
// inner `#[cfg(feature = "codec-response-final")]` gate.
#[cfg(all(
    test,
    feature = "query-queryable",
    feature = "query-attachment",
    feature = "query-selector-parameters",
    feature = "query-reply-err"
))]
mod tests {
    use super::*;
    use crate::query_sink::ReplyMeta;
    use crate::reply_pass::KeptReplies;
    use crate::reply_stage::TimestampParts;

    /// A routed Request's record is what the Request carries, under the key the reader names:
    /// its id and parameters, no value, no lent storage and no requester, since a routed view
    /// was asked over no link a key proved. `under` moves the key alone, and `with_lent_value`
    /// lends the value it is given as the record's shared payload.
    #[cfg(all(feature = "storage-profile", feature = "alloc"))]
    #[test]
    fn a_routed_querys_record_is_what_its_request_carries() {
        let request = crate::request_build::build_request_query_with_parameters(
            9,
            crate::wire_key::WireKey::literal("demo/q").expect("a literal key"),
            b"a=1",
        )
        .expect("a query");
        let view = RequestQueryView::of_request(&request, "demo/q").expect("a query body");

        let record = view.record();
        assert_eq!(record.rid, 9);
        assert_eq!(record.keyexpr, "demo/q");
        assert_eq!(record.parameters, Some(&b"a=1"[..]));
        assert_eq!(record.payload, None);
        assert_eq!(record.encoding, None);
        assert!(record.payload_shared.is_none());
        assert!(!record.is_local);
        assert_eq!(record.requester, None);

        let moved = view.under("q");
        assert_eq!(moved.record().keyexpr, "q");
        assert_eq!(moved.record().parameters, Some(&b"a=1"[..]));

        let value = crate::link::RxBytes::lend(b"v".to_vec());
        let at = value.as_slice().as_ptr();
        let lent = view.with_lent_value(
            crate::sample::EncodingHint {
                packed_id: 2,
                schema: None,
            },
            value,
        );
        let record = lent.record();
        assert_eq!(record.payload, Some(&b"v"[..]));
        assert_eq!(record.encoding, Some((2, None)));
        assert_eq!(
            record
                .payload_shared
                .map(|shared| shared.as_slice().as_ptr()),
            Some(at),
            "the lent value, not a copy"
        );
        assert_eq!(record.payload.map(<[u8]>::as_ptr), Some(at));
    }

    /// The Finals a test's dispatch left owed to its rows (link 1), each let go of in the order the
    /// rows lie, as a caller does once the replies are sent.
    #[cfg(feature = "storage-profile")]
    fn owed<P: crate::bounded::Storage>(
        rows: &mut crate::query_rows::FinalHolds<P>,
    ) -> Vec<(crate::wire_id::RequestId, QosLevel)> {
        let mut owed = Vec::new();
        rows.take_owed(1, |rid, qos| owed.push((rid, qos)));
        owed
    }

    /// A face that proved no requester reads none, also at all zero bytes of its requester; one
    /// proved reads it back, and a zid of zero bytes is none. Turned red by `QueryPeer::requester`
    /// reading the zero zid as one.
    #[test]
    fn a_requester_of_zero_bytes_is_none() {
        let mut peer = QueryPeer::new();
        assert_eq!(peer.requester(), None);
        peer.set_requester(Some([7; 16]));
        assert_eq!(peer.requester(), Some([7; 16]));
        peer.set_requester(Some([0; 16]));
        assert_eq!(peer.requester(), None);
        peer.set_requester(Some([7; 16]));
        peer.set_requester(None);
        assert_eq!(peer.requester(), None);
    }

    /// A face of all zero bytes has proved no requester, answers an unresolved key by the build's
    /// default, and holds its queries to a bound of nothing where the build lets a session state
    /// one, until the session states the build's: a region's face refuses before its open binds
    /// it. `QueryPeer::unstated`, the face a `static` slot holds, is bound as that face is. Turned
    /// red by a zero policy value read as other than the build's default, or by a zero bound read
    /// as other than none.
    #[test]
    fn a_face_of_zero_bytes_answers_by_the_build_and_bounds_nothing_until_stated() {
        use crate::limit_binding::Quota;
        let built = QueryPeer::new();
        // SAFETY: `QueryPeer` is `ZeroEmpty`.
        let mut zero: QueryPeer = unsafe { core::mem::zeroed() };
        assert_eq!(zero.requester(), None);
        assert_eq!(zero.oversize_refusals(), 0);
        assert_eq!(
            zero.answers_unresolved_queries(),
            built.answers_unresolved_queries()
        );
        let (parameters, attachment) = zero.query_size_bounds();
        if core::mem::size_of::<crate::limits::QueryParametersMaxBytesHeld>() == 0 {
            assert_eq!(parameters, built.query_size_bounds().0);
        } else {
            assert_eq!(parameters, Quota::at_most(0));
        }
        if core::mem::size_of::<crate::limits::QueryAttachmentMaxBytesHeld>() == 0 {
            assert_eq!(attachment, built.query_size_bounds().1);
        } else {
            assert_eq!(attachment, Quota::at_most(0));
        }
        assert_eq!(
            QueryPeer::unstated().query_size_bounds(),
            (parameters, attachment)
        );
        zero.limit_query_sizes_to(
            crate::limit_binding::Limited::build_default(),
            crate::limit_binding::Limited::build_default(),
        );
        assert_eq!(zero.query_size_bounds(), built.query_size_bounds());
    }

    // The responder writes through `StagesReplies`; the tests read what it wrote back from the
    // keeper they lend it (`KeptReplies`).
    use hashbrown::HashMap;
    /// The Final of a request is the codec's default ResponseFinal, its header and its absent
    /// extension chain, made in the owned form with the request's id.
    #[cfg(feature = "codec-response-final")]
    #[test]
    fn a_response_final_is_the_codecs_default_with_its_rid() {
        let built = response_final_for(42);
        assert_eq!(built.header, 0x1a);
        assert_eq!(built.request_id, 42);
        assert!(built.extensions.is_none());
    }

    // R311gb-3b — `Box` lives here (not at module level): its only uses
    // are the `NetworkMessage::Request(Box::new(..))` fixtures below, and
    // this module's gate is exactly the full query feature set, so the
    // import never goes unused in a partial-feature subset build.
    use alloc::boxed::Box;
    // no_std test prelude: the std prelude (String / Vec / vec!) is
    // absent under `#![no_std]`, so the alloc forms are imported
    // explicitly; the host-run callback-capture cells use `std::sync`
    // (Arc + Mutex) per the wz-session-core test convention.
    use alloc::format;
    use alloc::string::ToString;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::sync::Mutex;
    // R311fu — owned->wire projection SSOT (the eight `into_response()`
    // / builder byte-compares below read `.wire()` uniformly). In scope
    // because the test-module cfg requires `query-queryable`, which
    // implies `codec-response` and forwards
    // `wz-codecs-test-support/codec-response`.
    use wz_codecs_test_support::TestWire;
    // Fixtures build the borrowed codec views (`..::default()` lives on
    // the borrowed type) then `.into_owned()` at the dispatch boundary,
    // which now takes the lifetime-free `*Owned` mirrors.
    use wz_codecs::lent::{
        ExtEntry, ExtEntryVariant, ExtZbuf, Query, Request, RequestVariant, Wireexpr, WireexprLocal,
    };
    #[cfg(feature = "request-put-del")]
    use wz_codecs::lent::{MsgPut, WireexprNonlocal};

    fn request_query(
        rid: crate::wire_id::RequestId,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> RequestOwned {
        // Construct a minimal Request whose body is a default Query.
        // The Local arm (zero-init mapping = LOCAL on the zenoh-pico
        // side, mirrored by push_with_keyexpr at pubsub.rs:398-415) is
        // the canonical default, and it is the `M=1` / PEER-space arm.
        //
        // R311y740 — the two arms are NOT interchangeable any more, and this
        // comment used to say they were. Since R311y739 the variant tag IS
        // the mapping bit: `WireexprLocal` reads the peer's space,
        // `WireexprNonlocal` reads OURS. A test that wants the other space
        // uses `request_query_nonlocal` below; one that only cares about
        // (id, suffix) plumbing keeps using this.
        let suffix_len = suffix.map(|s| s.len() as u64);
        let keyexpr = Wireexpr {
            body: wz_codecs::lent::WireexprVariant::WireexprLocal(WireexprLocal {
                id: mapping_id,
                suffix_len: suffix_len.into(),
                suffix: suffix
                    .map(|s| sce_forge_runtime::codec::Text::try_from(s).unwrap())
                    .into(),
            }),
        };
        Request {
            header: 0x1c, // _Z_MID_N_REQUEST default
            rid,
            keyexpr,
            extensions: Default::default(),
            body: RequestVariant::CodecZenohQuery(Query::default()),
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// R311v test helper — construct an inbound Query whose
    /// extensions chain carries a single attachment ext
    /// (`_Z_MSG_EXT_ENC_ZBUF | 0x05` wire shape per zenoh-pico
    /// `vendor/zenoh-pico/src/protocol/codec/message.c:447`). The
    /// `Query.header` `0x80` bit is set so a hypothetical round-trip
    /// through `Query::decode` would surface the extensions vec; the
    /// dispatch path only reads `query.extensions` directly so the
    /// flag is purely for authoring fidelity.
    fn request_query_with_attachment(
        rid: crate::wire_id::RequestId,
        suffix: Option<&str>,
        attachment: &[u8],
    ) -> RequestOwned {
        let suffix_len = suffix.map(|s| s.len() as u64);
        let keyexpr = Wireexpr {
            body: wz_codecs::lent::WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: suffix_len.into(),
                suffix: suffix
                    .map(|s| sce_forge_runtime::codec::Text::try_from(s).unwrap())
                    .into(),
            }),
        };
        // Build the attachment ext on the borrowed view (the `set_*`
        // helpers + the borrowed `&[u8]` value) then deep-copy into the
        // owned mirror; the owned `Query` carries an alloc `Vec` of
        // `ExtEntryOwned` (vs the borrowed heapless `Vec<_, 8>`).
        let mut ext = ExtEntry::default();
        ext.set_ext_id(0x05);
        ext.set_enc(2);
        ext.body = ExtEntryVariant::CodecZenohExtZbuf(ExtZbuf {
            value_len: attachment.len() as u64,
            value: sce_forge_runtime::codec::Bytes::try_from(attachment).unwrap(),
        });
        let mut query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        query.header |= 0x80;
        query.extensions = Some(
            crate::held_list::lawful(crate::held_list::one_entry(
                crate::ext_view::query_ext_from_generic(
                    ext.try_into_owned_in::<crate::wire::WireStorage>().unwrap(),
                )
                .expect("a test's entry is an entry of the Query's chain"),
            ))
            .expect("a chain of one entry follows its law"),
        )
        .into();
        let mut request = Request {
            header: 0x1c,
            rid,
            keyexpr,
            extensions: Default::default(),
            body: RequestVariant::CodecZenohQuery(Query::default()),
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        request.body = RequestOwnedVariant::CodecZenohQuery(query);
        request
    }

    #[cfg(feature = "request-put-del")]
    fn request_put(rid: crate::wire_id::RequestId, suffix: &str) -> RequestOwned {
        request_publication(
            rid,
            literal_key(suffix),
            RequestVariant::CodecZenohMsgPut(MsgPut::default()),
        )
    }

    #[cfg(feature = "request-put-del")]
    fn request_del(rid: crate::wire_id::RequestId, suffix: &str) -> RequestOwned {
        request_publication(
            rid,
            literal_key(suffix),
            RequestVariant::CodecZenohMsgDel(wz_codecs::lent::MsgDel::default()),
        )
    }

    /// A Request whose body is a Put on the key the peer declared as `id`, with no suffix.
    #[cfg(feature = "request-put-del")]
    fn request_put_aliased(
        rid: crate::wire_id::RequestId,
        id: crate::wire_id::ExprId,
    ) -> RequestOwned {
        let keyexpr = Wireexpr {
            body: wz_codecs::lent::WireexprVariant::WireexprLocal(WireexprLocal {
                id,
                suffix_len: None.into(),
                suffix: None.into(),
            }),
        };
        request_publication(
            rid,
            keyexpr,
            RequestVariant::CodecZenohMsgPut(MsgPut::default()),
        )
    }

    #[cfg(feature = "request-put-del")]
    fn literal_key(suffix: &str) -> Wireexpr<'_> {
        Wireexpr {
            body: wz_codecs::lent::WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                id: 0,
                suffix_len: Some(suffix.len() as u64).into(),
                suffix: Some(sce_forge_runtime::codec::Text::try_from(suffix).unwrap()).into(),
            }),
        }
    }

    #[cfg(feature = "request-put-del")]
    fn request_publication<'a>(
        rid: crate::wire_id::RequestId,
        keyexpr: Wireexpr<'a>,
        body: RequestVariant<'a>,
    ) -> RequestOwned {
        Request {
            header: 0x1c,
            rid,
            keyexpr,
            extensions: Default::default(),
            body,
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// R311y740 (N37) — the `M=0` (`Mapping::Receiver`) twin of
    /// [`request_query`]: the mapping id names OUR space, not the peer's.
    fn request_query_nonlocal(
        rid: crate::wire_id::RequestId,
        mapping_id: crate::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> RequestOwned {
        let suffix_len = suffix.map(|s| s.len() as u64);
        let keyexpr = Wireexpr {
            body: wz_codecs::lent::WireexprVariant::WireexprNonlocal(
                wz_codecs::lent::WireexprNonlocal {
                    id: mapping_id,
                    suffix_len: suffix_len.into(),
                    suffix: suffix
                        .map(|s| sce_forge_runtime::codec::Text::try_from(s).unwrap())
                        .into(),
                },
            ),
        };
        Request {
            header: 0x1c,
            rid,
            keyexpr,
            extensions: Default::default(),
            body: RequestVariant::CodecZenohQuery(Query::default()),
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// R311y740 (N37) — the own-space WITNESS for the inbound QUERY plane.
    ///
    /// THE DISCRIMINATOR is the collision plus two disjoint queryables: id 7
    /// resolves `ours/temp` in our space and `theirs/temp` in the peer's, and
    /// a queryable is registered for each. A wrong-space read runs the OTHER
    /// handler and answers a query that was never asked of it.
    #[test]
    fn an_own_space_alias_resolves_in_our_space_on_the_query_plane() {
        let mut reg = QueryableRegistry::new();
        let ours = Arc::new(AtomicUsize::new(0));
        let theirs = Arc::new(AtomicUsize::new(0));
        let o = ours.clone();
        reg.register("ours/temp", move |_query, responder| {
            o.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"42.0"));
        })
        .expect("no quota is stated on this table");
        let t = theirs.clone();
        reg.register("theirs/temp", move |_query, responder| {
            t.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"0.0"));
        })
        .expect("no quota is stated on this table");

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/temp".to_string());
        let mut own: HashMap<crate::wire_id::ExprId, String> = HashMap::new();
        own.insert(7, "ours/temp".to_string());

        let req = request_query_nonlocal(7, 7, None);
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &req,
            MappingSpaces::with_own(&peer, &own),
            &mut replies,
        );

        assert_eq!(
            ours.load(Ordering::SeqCst),
            1,
            "an M=0 alias names OUR space; id 7 is `ours/temp` there",
        );
        assert_eq!(
            theirs.load(Ordering::SeqCst),
            0,
            "reading the peer's space for an M=0 alias would have run this \
             queryable instead",
        );
    }

    /// ANTI-VACUITY twin: with only the peer's space the same Request
    /// resolves nothing and NEITHER queryable runs.
    #[test]
    fn without_an_own_space_the_query_plane_refuses_the_same_alias() {
        let mut reg = QueryableRegistry::new();
        let ours = Arc::new(AtomicUsize::new(0));
        let theirs = Arc::new(AtomicUsize::new(0));
        let o = ours.clone();
        reg.register("ours/temp", move |_q, r| {
            o.fetch_add(1, Ordering::SeqCst);
            let _ = r.send(AnswerParts::put(b"42.0"));
        })
        .expect("no quota is stated on this table");
        let t = theirs.clone();
        reg.register("theirs/temp", move |_q, r| {
            t.fetch_add(1, Ordering::SeqCst);
            let _ = r.send(AnswerParts::put(b"0.0"));
        })
        .expect("no quota is stated on this table");

        let mut peer = HashMap::new();
        peer.insert(7u64, "theirs/temp".to_string());

        let req = request_query_nonlocal(7, 7, None);
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &peer, &mut replies);

        assert_eq!(ours.load(Ordering::SeqCst), 0);
        assert_eq!(
            theirs.load(Ordering::SeqCst),
            0,
            "with no own space an M=0 alias must refuse -- never fall back to \
             the peer's table",
        );
        assert!(replies.is_empty());
    }

    #[test]
    fn empty_registry_dispatch_is_noop_and_no_replies_emitted() {
        let mut reg = QueryableRegistry::new();
        let req = request_query(42, 0, Some("home/temp"));
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);
        assert!(reg.is_empty());
        assert_eq!(reg.len(), 0);
        assert!(replies.is_empty(), "no queryables → no replies");
    }

    #[test]
    fn register_assigns_monotonic_ids_starting_from_one() {
        let mut reg = QueryableRegistry::new();
        let id1 = reg
            .register("home/temp", |_q, _r| {})
            .expect("no quota is stated on this table");
        let id2 = reg
            .register("home/temp", |_q, _r| {})
            .expect("no quota is stated on this table");
        let id3 = reg
            .register("home/humid", |_q, _r| {})
            .expect("no quota is stated on this table");
        assert_eq!(id1.as_u64(), 1);
        assert_eq!(id2.as_u64(), 2);
        assert_eq!(id3.as_u64(), 3);
        assert_eq!(reg.len(), 3);
        // Duplicate patterns are explicitly allowed.
        assert_ne!(id1, id2);
    }

    #[test]
    fn unregister_is_idempotent_and_removes_only_matching_id() {
        let mut reg = QueryableRegistry::new();
        let id1 = reg
            .register("home/temp", |_q, _r| {})
            .expect("no quota is stated on this table");
        let id2 = reg
            .register("home/humid", |_q, _r| {})
            .expect("no quota is stated on this table");
        assert!(reg.unregister(id1));
        assert!(
            !reg.unregister(id1),
            "second unregister of same id is a no-op"
        );
        assert_eq!(reg.len(), 1);
        assert!(reg.unregister(id2));
        assert!(reg.is_empty());
    }

    #[test]
    fn dispatch_fires_callback_on_literal_match_and_accumulates_reply() {
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register("home/temp", move |_query, responder| {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"42.0"));
        })
        .expect("no quota is stated on this table");

        let req = request_query(7, 0, Some("home/temp"));
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        assert_eq!(invocations.load(Ordering::SeqCst), 1);
        assert_eq!(replies.len(), 1);
        match &replies.nth(0).expect("a staged reply") {
            QueryReply::Reply {
                rid,
                keyexpr_literal,
                body,
                ..
            } => {
                assert_eq!(*rid, 7, "rid echoed from inbound Request");
                assert_eq!(keyexpr_literal, "home/temp", "resolved literal echoed back");
                assert_eq!(*body, ReplyBody::Put(b"42.0".to_vec()));
            }
            other => panic!("expected Reply::Put, got {other:?}"),
        }
    }

    /// The plane writes each reply into whatever writer its dispatch is lent, as the queryable
    /// makes it: here a pass that hands it on at the call and keeps nothing, so the reply is seen
    /// inside the callback's own run, before the dispatch returns. Turned red by a plane that
    /// writes into a stage of its own.
    #[test]
    fn a_dispatch_writes_each_reply_into_the_writer_it_is_lent_as_it_is_made() {
        use crate::reply_pass::ReplyPass;
        use crate::reply_stage::{ReplyBounds, ReplyParts};
        let mut reg = QueryableRegistry::new();
        let handed = Arc::new(AtomicUsize::new(0));
        let seen_in_callback = Arc::new(AtomicUsize::new(0));
        let (in_cb, count) = (seen_in_callback.clone(), handed.clone());
        reg.register("home/temp", move |_query, responder| {
            let _ = responder.send(AnswerParts::put(b"1"));
            in_cb.store(count.load(Ordering::SeqCst), Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"2"));
        })
        .expect("no quota is stated on this table");

        let req = request_query(7, 0, Some("home/temp"));
        let mut pass = ReplyPass::new(ReplyBounds::BUILD, |parts: ReplyParts<'_>| {
            assert_eq!(parts.rid, 7, "rid echoed from inbound Request");
            handed.fetch_add(1, Ordering::SeqCst);
        });
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut pass);

        assert_eq!(
            seen_in_callback.load(Ordering::SeqCst),
            1,
            "the first reply was written before the callback made the second"
        );
        assert_eq!(
            handed.load(Ordering::SeqCst),
            2,
            "and each was written once"
        );
    }

    #[test]
    fn dispatch_with_wildcard_pattern_matches_multiple_chunks() {
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register("home/**", move |_q, responder| {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"ok"));
        })
        .expect("no quota is stated on this table");

        // Three different keyexpr literals should all match `home/**`.
        let mut replies = KeptReplies::new();
        for suffix in ["home", "home/temp", "home/zone/1/temp"] {
            QueryPeer::default().dispatch_request(
                &mut reg,
                &request_query(1, 0, Some(suffix)),
                &HashMap::new(),
                &mut replies,
            );
        }
        assert_eq!(invocations.load(Ordering::SeqCst), 3);
        assert_eq!(replies.len(), 3);
    }

    #[test]
    fn concrete_queryable_answers_wildcard_query_selector() {
        // The mirror of the wildcard-PATTERN test above: a CONCRETE queryable
        // must answer a query whose SELECTOR carries a wildcard. Query routing is
        // keyexpr INTERSECTION, not "the queryable pattern matches the query as a
        // literal". This is the gap the storage-aligner initial-alignment
        // `Discovery` surfaced cross-impl — a real zenohd GETs the wildcard
        // `@zid/*/<fp>/aligner`, which must reach a queryable declared on the
        // concrete `@zid/<zid>/<fp>/aligner`; before the `Queryable::matches`
        // intersection fix the `*` was matched character-literally and missed it.
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register("@zid/100a0c/3912/aligner", move |_q, responder| {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"ok"));
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        // A wildcard selector that INTERSECTS the concrete queryable → fires.
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(1, 0, Some("@zid/*/3912/aligner")),
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(
            invocations.load(Ordering::SeqCst),
            1,
            "a concrete queryable must answer a wildcard query selector (intersection)"
        );
        assert_eq!(replies.len(), 1);

        // A wildcard selector that does NOT intersect (the fingerprint chunk
        // differs) must NOT fire — the match is intersection, not match-all.
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(2, 0, Some("@zid/*/9999/aligner")),
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(
            invocations.load(Ordering::SeqCst),
            1,
            "a non-intersecting wildcard selector must not fire the queryable"
        );
    }

    #[test]
    fn dispatch_resolves_mapping_id_against_peer_table() {
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register("sensors/temp", move |_q, _r| {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        let mut peer_table = HashMap::new();
        peer_table.insert(11u64, "sensors/temp".to_string());

        // mapping_id=11, no suffix → table lookup yields "sensors/temp"
        let req = request_query(1, 11, None);
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &peer_table, &mut replies);
        assert_eq!(invocations.load(Ordering::SeqCst), 1);

        // mapping_id=11, suffix=Some(""/extra") → concat
        let req2 = request_query(2, 11, Some(""));
        QueryPeer::default().dispatch_request(&mut reg, &req2, &peer_table, &mut replies);
        assert_eq!(invocations.load(Ordering::SeqCst), 2);

        // mapping_id=99 not in table → silent drop, no callback
        let req3 = request_query(3, 99, None);
        QueryPeer::default().dispatch_request(&mut reg, &req3, &peer_table, &mut replies);
        assert_eq!(
            invocations.load(Ordering::SeqCst),
            2,
            "unresolvable mapping id must drop silently without firing the callback"
        );
    }

    #[test]
    fn dispatch_threads_attachment_into_query_event_callback() {
        // R311v — attachment-bearing Query must surface its payload
        // through the handler's `QueryRef::attachment` field.
        // Pins the extract_query_attachment helper against
        // the zenoh-pico wire shape (ext_id=0x05, enc=ExtZbuf).
        let mut reg = QueryableRegistry::new();
        let captured: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let cap_cb = captured.clone();
        reg.register("home/temp", move |event, _responder| {
            *cap_cb.lock().unwrap() = event.attachment.map(<[u8]>::to_vec);
        })
        .expect("no quota is stated on this table");

        let req = request_query_with_attachment(11, Some("home/temp"), b"hello-att");
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        let got = captured.lock().unwrap().clone();
        assert_eq!(
            got.as_deref(),
            Some(&b"hello-att"[..]),
            "attachment ext payload must reach the callback verbatim"
        );
    }

    #[test]
    fn dispatch_query_without_extensions_threads_none_attachment() {
        // R311v regression guard — the pre-R311v default (always None)
        // must survive for Queries that carry no extensions chain at
        // all. Initialise the capture slot non-None so an accidental
        // skipped-write would surface as a false positive.
        let mut reg = QueryableRegistry::new();
        let captured: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(Some(b"dirty".to_vec())));
        let cap_cb = captured.clone();
        reg.register("home/temp", move |event, _responder| {
            *cap_cb.lock().unwrap() = event.attachment.map(<[u8]>::to_vec);
        })
        .expect("no quota is stated on this table");

        let req = request_query(7, 0, Some("home/temp"));
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        assert_eq!(
            *captured.lock().unwrap(),
            None,
            "no-attachment Query must yield QueryRef::attachment = None"
        );
    }

    /// A `Request(Query)` carrying a selector `parameters` slice (header
    /// flag 0x40 + parameters_len + parameters). The POS contrast for the
    /// `query-selector-parameters`-OFF NEG in
    /// `request_decode_isolation_tests`.
    fn request_query_with_parameters(
        rid: crate::wire_id::RequestId,
        suffix: &str,
        params: &[u8],
    ) -> RequestOwned {
        let keyexpr = Wireexpr {
            body: wz_codecs::lent::WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: Some(suffix.len() as u64).into(),
                suffix: Some(sce_forge_runtime::codec::Text::try_from(suffix).unwrap()).into(),
            }),
        };
        let query = Query {
            header: 0x40,
            parameters_len: Some(params.len() as u64).into(),
            parameters: Some(sce_forge_runtime::codec::Bytes::try_from(params).unwrap()).into(),
            ..Query::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        let mut request = Request {
            header: 0x1c,
            rid,
            keyexpr,
            extensions: Default::default(),
            body: RequestVariant::CodecZenohQuery(Query::default()),
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        request.body = RequestOwnedVariant::CodecZenohQuery(query);
        request
    }

    #[test]
    fn dispatch_threads_parameters_into_query_event_callback() {
        // query-selector-parameters ON (module gate) → the wire
        // parameters slice reaches the handler's QueryRef::parameters.
        let mut reg = QueryableRegistry::new();
        let captured: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let cap_cb = captured.clone();
        reg.register("home/temp", move |event, _responder| {
            *cap_cb.lock().unwrap() = event.parameters.map(<[u8]>::to_vec);
        })
        .expect("no quota is stated on this table");

        let req = request_query_with_parameters(13, "home/temp", b"key=value");
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        assert_eq!(
            captured.lock().unwrap().as_deref(),
            Some(&b"key=value"[..]),
            "wire parameters slice must reach QueryRef when query-selector-parameters is on"
        );
    }

    /// The rule at every value of the two bounds, which a build or a snapshot fixes only one of:
    /// no bound admits any length, a bound is a length that may be filled and not passed, and
    /// each field has its own.
    #[test]
    fn a_query_is_past_a_bound_only_when_a_field_is_longer_than_its_own() {
        use crate::limit_binding::Quota;
        let (p, a) = (Some(&b"12345678"[..]), Some(&b"abc"[..]));
        let none = Quota::UNBOUNDED;
        let at = Quota::at_most;
        // No bound for either: whatever the length.
        assert!(!request_past_bounds(p, a, none, none));
        // A bound that the field fills exactly is not passed; one byte past it is.
        assert!(!request_past_bounds(p, None, at(8), none));
        assert!(request_past_bounds(p, None, at(7), none));
        assert!(!request_past_bounds(None, a, none, at(3)));
        assert!(request_past_bounds(None, a, none, at(2)));
        // The bounds are separate: one field under its own does not excuse the other.
        assert!(request_past_bounds(p, a, at(8), at(2)));
        assert!(request_past_bounds(p, a, at(7), at(3)));
        assert!(!request_past_bounds(p, a, at(8), at(3)));
        // A field that is absent is never past a bound.
        assert!(!request_past_bounds(None, None, at(1), at(1)));
        // A bound of one field does not read the other.
        assert!(!request_past_bounds(p, a, none, at(3)));
        assert!(!request_past_bounds(p, a, at(8), none));
        // A bound of zero admits an empty field and nothing longer.
        assert!(!request_past_bounds(Some(&b""[..]), None, at(0), none));
        assert!(request_past_bounds(Some(&b"x"[..]), None, at(0), none));
    }

    /// A node of this build refuses, or does not, a query of a peer past the build's bound, and
    /// says so through the counter; the build fixes the bound, so each build runs the arm that
    /// is its own, and the default build (no bound) runs the other. Either way the query is
    /// routed, so its final is owed, and a query of the node's own session is never refused.
    #[test]
    fn a_query_past_the_builds_bound_runs_nowhere_and_is_counted() {
        let bound = caps::QUERY_PARAMETERS_MAX_BYTES;
        let params = std::vec![b'x'; if bound == 0 { 4096 } else { bound + 1 }];
        let mut reg = QueryableRegistry::new();
        let runs = Arc::new(Mutex::new(0usize));
        let seen = runs.clone();
        reg.register("home/temp", move |_event, _responder| {
            *seen.lock().unwrap() += 1;
        })
        .expect("no quota is stated on this table");

        let req = request_query_with_parameters(21, "home/temp", &params);
        let mut replies = KeptReplies::new();
        let mut peer = QueryPeer::default();
        let outcome = peer.dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        assert!(outcome.dispatched, "routed either way: its final is owed");
        if bound == 0 {
            assert_eq!(outcome.matched, 1);
            assert_eq!(*runs.lock().unwrap(), 1);
            assert_eq!(peer.oversize_refusals(), 0);
        } else {
            assert_eq!(outcome.matched, 0);
            assert_eq!(*runs.lock().unwrap(), 0);
            assert_eq!(peer.oversize_refusals(), 1);
            // A query at the bound is run.
            let at_bound = std::vec![b'x'; bound];
            let req = request_query_with_parameters(22, "home/temp", &at_bound);
            let outcome = peer.dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);
            assert_eq!(outcome.matched, 1);
            assert_eq!(
                peer.oversize_refusals(),
                1,
                "a query at the bound is not counted"
            );
        }
    }

    /// A `Request(Query)` carrying a source-info ext (id 0x01 ENC_ZBUF,
    /// the same wire shape as the Push body source-info). Built by hand
    /// so the fixture composes regardless of `query-source-info` — that
    /// feature gates only the queryable-side projection.
    #[cfg(feature = "query-source-info")]
    fn request_query_with_source_info(
        rid: crate::wire_id::RequestId,
        suffix: &str,
        zid: &[u8],
    ) -> RequestOwned {
        let payload = crate::source_info_ext::encode_source_info_ext_body(zid, 7, 42)
            .expect("a zid of 1 to 16 bytes");
        let mut ext = ExtEntry::default();
        ext.set_ext_id(0x01); // SOURCE_INFO_EXT_ID
        ext.set_enc(2); // ENC_ZBUF
        ext.body = ExtEntryVariant::CodecZenohExtZbuf(ExtZbuf {
            value_len: payload.len() as u64,
            value: sce_forge_runtime::codec::Bytes::try_from(&payload[..]).unwrap(),
        });
        let mut query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        query.header |= 0x80;
        query.extensions = Some(
            crate::held_list::lawful(crate::held_list::one_entry(
                crate::ext_view::query_ext_from_generic(
                    ext.try_into_owned_in::<crate::wire::WireStorage>().unwrap(),
                )
                .expect("a test's entry is an entry of the Query's chain"),
            ))
            .expect("a chain of one entry follows its law"),
        )
        .into();
        let keyexpr = Wireexpr {
            body: wz_codecs::lent::WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: Some(suffix.len() as u64).into(),
                suffix: Some(sce_forge_runtime::codec::Text::try_from(suffix).unwrap()).into(),
            }),
        };
        let mut request = Request {
            header: 0x1c,
            rid,
            keyexpr,
            extensions: Default::default(),
            body: RequestVariant::CodecZenohQuery(Query::default()),
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        request.body = RequestOwnedVariant::CodecZenohQuery(query);
        request
    }

    #[cfg(feature = "query-source-info")]
    #[test]
    fn dispatch_threads_source_info_into_query_event_callback() {
        // query-source-info ON → the wire querier source-info reaches the
        // handler's QueryRef::source_info (id 0x01 ENC_ZBUF, shared
        // decoder with the Push path).
        let mut reg = QueryableRegistry::new();
        let captured: Arc<Mutex<Option<crate::sample::SourceInfo>>> = Arc::new(Mutex::new(None));
        let cap_cb = captured.clone();
        reg.register("home/temp", move |event, _responder| {
            *cap_cb.lock().unwrap() = event.source_info.cloned();
        })
        .expect("no quota is stated on this table");

        let req = request_query_with_source_info(21, "home/temp", &[0xAA, 0xBB, 0xCC, 0xDD]);
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        let si = captured
            .lock()
            .unwrap()
            .clone()
            .expect("wire source-info must reach QueryRef when query-source-info is on");
        assert_eq!(si.zid_prefix(), &[0xAA, 0xBB, 0xCC, 0xDD]);
        assert_eq!(si.eid, 7);
        assert_eq!(si.sn, 42);
    }

    /// A publication's Request, a Put or a Del body, reaches no queryable however its key matches,
    /// and is routed to none, so it owes its Final as a query that matched nothing does. Turned
    /// red by a publication dispatched as no Request (`DispatchOutcome::NOT_DISPATCHED`), which
    /// leaves its sender waiting, or one handed to a queryable.
    #[cfg(feature = "request-put-del")]
    #[test]
    fn a_publications_request_reaches_no_queryable_and_is_routed_to_none() {
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register("home/temp", move |_q, _r| {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        for request in [request_put(1, "home/temp"), request_del(2, "home/temp")] {
            let mut replies = KeptReplies::new();
            let outcome = QueryPeer::default().dispatch_request(
                &mut reg,
                &request,
                &HashMap::new(),
                &mut replies,
            );
            assert_eq!(outcome, DispatchOutcome::routed(0), "rid {}", request.rid);
            assert!(replies.is_empty());
        }
        // A key the peer never declared: unresolved, as a query on it is.
        let mut replies = KeptReplies::new();
        let unresolved = QueryPeer::default().dispatch_request(
            &mut reg,
            &request_put_aliased(3, 99),
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(unresolved, DispatchOutcome::UNRESOLVED);
        assert_eq!(
            invocations.load(Ordering::SeqCst),
            0,
            "a publication invokes no queryable callback"
        );
    }

    // ── R223 Locality filter on QueryableRegistry ──

    #[test]
    fn query_register_with_locality_remote_fires_on_inbound_query() {
        use crate::locality::Locality;
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register_with_locality("home/temp", Locality::Remote, move |_q, _r| {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        let req = request_query(1, 0, Some("home/temp"));
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);
        assert_eq!(
            invocations.load(Ordering::SeqCst),
            1,
            "Locality::Remote fires on wire-arrived (remote) Query"
        );
    }

    #[test]
    fn query_register_with_locality_session_local_suppresses_inbound() {
        // Mirror of pubsub's
        // register_with_locality_session_local_does_not_fire_on_inbound.
        // R238 — self-query loopback landed via
        // [`QueryableRegistry::local_query`]; on the inbound
        // (wire-arrived) path the SessionLocal suppression still
        // holds (this test). The new loopback path is verified by
        // `local_query_fires_session_local_queryable` below.
        use crate::locality::Locality;
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register_with_locality("home/temp", Locality::SessionLocal, move |_q, _r| {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        let req = request_query(1, 0, Some("home/temp"));
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);
        assert_eq!(
            invocations.load(Ordering::SeqCst),
            0,
            "Locality::SessionLocal suppresses inbound (remote) Query pre-loopback"
        );
    }

    #[test]
    fn responder_reply_keyed_stamps_per_key_keyexpr_over_the_query_keyexpr() {
        // A wildcard query answered with two concrete stored keys: each
        // reply must carry its OWN keyexpr (demo/a, demo/b), NOT the query
        // wildcard the responder is bound to (demo/**). This is the storage
        // wildcard-get reply shape.
        let mut reg = QueryableRegistry::new();
        reg.register("demo/**", |_q, responder| {
            responder.send(AnswerParts::keyed("demo/a", b"v1")).unwrap();
            responder.send(AnswerParts::keyed("demo/b", b"v2")).unwrap();
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(7, 0, Some("demo/**")),
            &HashMap::new(),
            &mut replies,
        );

        assert_eq!(replies.len(), 2);
        let keys: Vec<String> = replies
            .iter()
            .map(|r| match r {
                QueryReply::Reply {
                    keyexpr_literal,
                    body: ReplyBody::Put(_),
                    ..
                } => keyexpr_literal.clone(),
                other => panic!("expected Put Reply, got {other:?}"),
            })
            .collect();
        assert_eq!(
            keys,
            vec!["demo/a", "demo/b"],
            "each reply carries its own concrete keyexpr, not the query wildcard"
        );
    }

    /// A clock that stamps the zid `[0x2a]` and counts up from `next`, or stamps nothing.
    struct CountingClock {
        next: core::cell::Cell<u64>,
        stamps: bool,
    }

    impl crate::reply_stage::ReplyClock for CountingClock {
        fn next_stamp(&self) -> Option<crate::reply_stage::ReplyStamp> {
            if !self.stamps {
                return None;
            }
            let time = self.next.get();
            self.next.set(time + 1);
            crate::reply_stage::ReplyStamp::new(time, &[0x2a])
        }
    }

    /// What each staged reply of `stage` carries as its value timestamp, in staging order.
    fn staged_timestamps(stage: &KeptReplies) -> Vec<Option<(u64, Vec<u8>)>> {
        (0..stage.len())
            .map(|index| match stage.nth(index).expect("a staged reply") {
                QueryReply::Reply { timestamp, .. } => {
                    timestamp.map(|stamp| (stamp.time, stamp.zid.as_slice().to_vec()))
                }
                other => panic!("a reply was expected, found {other:?}"),
            })
            .collect()
    }

    fn responder_over<'a>(stage: &'a mut KeptReplies) -> QueryResponder<'a> {
        QueryResponder::new(
            7,
            "demo/a".into(),
            ReplyKeyExpr::MatchingQuery,
            crate::sample::QosLevel::DEFAULT,
            stage,
        )
    }

    #[cfg(feature = "pubsub-timestamp")]
    #[test]
    fn a_responder_with_a_reply_clock_stamps_each_plain_reply_with_a_later_time() {
        let clock = CountingClock {
            next: core::cell::Cell::new(100),
            stamps: true,
        };
        let mut stage = KeptReplies::new();
        {
            let mut responder = responder_over(&mut stage);
            responder.with_reply_clock(&clock);
            responder.send(AnswerParts::put(b"v")).unwrap();
            responder.send(AnswerParts::keyed("demo/a", b"w")).unwrap();
            responder.send(AnswerParts::del()).unwrap();
            responder.send(AnswerParts::keyed_del("demo/a")).unwrap();
        }
        assert_eq!(
            staged_timestamps(&stage),
            [
                Some((100, vec![0x2a])),
                Some((101, vec![0x2a])),
                Some((102, vec![0x2a])),
                Some((103, vec![0x2a])),
            ],
            "the four plain forms, put and delete, keyed and bound, each take the next stamp"
        );
    }

    #[test]
    fn a_responder_without_a_reply_clock_or_with_a_clock_that_stamps_nothing_stamps_nothing() {
        let silent = CountingClock {
            next: core::cell::Cell::new(100),
            stamps: false,
        };
        let mut stage = KeptReplies::new();
        {
            let mut responder = responder_over(&mut stage);
            responder.send(AnswerParts::put(b"v")).unwrap();
            responder.with_reply_clock(&silent);
            responder.send(AnswerParts::put(b"w")).unwrap();
            responder.send(AnswerParts::del()).unwrap();
        }
        assert_eq!(staged_timestamps(&stage), [None, None, None]);
        assert_eq!(
            silent.next.get(),
            100,
            "a clock that stamps nothing mints no time"
        );
    }

    #[cfg(feature = "pubsub-timestamp")]
    #[test]
    fn a_reply_that_carries_its_own_timestamp_keeps_it_under_a_reply_clock() {
        let clock = CountingClock {
            next: core::cell::Cell::new(100),
            stamps: true,
        };
        let own = TimestampHint::new(0x1234, &[0x07]).unwrap();
        let mut stage = KeptReplies::new();
        {
            let mut responder = responder_over(&mut stage);
            responder.with_reply_clock(&clock);
            responder
                .send(AnswerParts::keyed_stamped(
                    "demo/a",
                    b"v",
                    None,
                    (&own).into(),
                ))
                .unwrap();
            responder.send(AnswerParts::put(b"w")).unwrap();
        }
        assert_eq!(
            staged_timestamps(&stage),
            [Some((0x1234, vec![0x07])), Some((100, vec![0x2a]))],
            "the stamped reply is the handler's, and only the unstamped one takes the clock"
        );
        assert_eq!(
            clock.next.get(),
            101,
            "the clock was asked once, for the unstamped reply"
        );
    }

    #[test]
    fn a_reply_form_that_is_deliberately_unstamped_stays_unstamped_under_a_reply_clock() {
        let clock = CountingClock {
            next: core::cell::Cell::new(100),
            stamps: true,
        };
        let mut stage = KeptReplies::new();
        {
            let mut responder = responder_over(&mut stage);
            responder.with_reply_clock(&clock);
            responder
                .send(AnswerParts::keyed_attached("demo/a", b"v", None, b"meta"))
                .unwrap();
        }
        assert_eq!(staged_timestamps(&stage), [None]);
        assert_eq!(clock.next.get(), 100);
    }

    /// A keyed reply the query does not admit is refused before the clock is asked: it stages
    /// nothing and takes no time of the clock, so the next plain reply takes its first stamp.
    /// Turned red by a staging body (`stage_answer`) that mints the stamp before it
    /// admits the key.
    #[cfg(feature = "pubsub-timestamp")]
    #[test]
    fn a_keyed_reply_the_query_refuses_takes_no_time_of_the_clock() {
        let clock = CountingClock {
            next: core::cell::Cell::new(100),
            stamps: true,
        };
        let mut stage = KeptReplies::new();
        {
            let mut responder = responder_over(&mut stage);
            responder.with_reply_clock(&clock);
            assert_eq!(
                responder.send(AnswerParts::keyed("other/x", b"v")),
                Err(crate::query_sink::ReplyError::KeyExprNotMatch)
            );
            assert_eq!(
                responder.send(AnswerParts::keyed_del("other/x")),
                Err(crate::query_sink::ReplyError::KeyExprNotMatch)
            );
            responder.send(AnswerParts::put(b"w")).unwrap();
        }
        assert_eq!(staged_timestamps(&stage), [Some((100, vec![0x2a]))]);
        assert_eq!(
            clock.next.get(),
            101,
            "the clock was asked once, for the admitted reply"
        );
    }

    #[test]
    fn responder_reply_keyed_stamped_carries_the_value_timestamp() {
        // A History::All version reply: the per-key keyexpr AND the value
        // timestamp ride the pushed QueryReply (timestamp Some).
        let mut reg = QueryableRegistry::new();
        reg.register("demo/**", |_q, responder| {
            let ts = TimestampHint::new(0x1234, &[0x07]).unwrap();
            let enc = EncodingHint {
                packed_id: 13,
                schema: None,
            };
            responder
                .send(AnswerParts::keyed_stamped(
                    "demo/a",
                    b"v1",
                    Some((&enc).into()),
                    (&ts).into(),
                ))
                .unwrap();
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(7, 0, Some("demo/**")),
            &HashMap::new(),
            &mut replies,
        );

        assert_eq!(replies.len(), 1);
        match &replies.nth(0).expect("a staged reply") {
            QueryReply::Reply {
                keyexpr_literal,
                encoding,
                timestamp,
                body: ReplyBody::Put(payload),
                ..
            } => {
                assert_eq!(keyexpr_literal, "demo/a");
                assert_eq!(payload, b"v1");
                // The reply carries what its queryable made in every build: whether the
                // timestamp goes on the wire is the writer's gate, not the reply's.
                let ts = timestamp
                    .as_ref()
                    .expect("the reply carries the value timestamp");
                assert_eq!(ts.time, 0x1234);
                assert_eq!(ts.zid.as_slice(), &[0x07]);
                let enc = encoding
                    .as_ref()
                    .expect("the reply carries the value encoding");
                assert_eq!(enc.packed_id, 13);
            }
            other => panic!("expected stamped Put Reply, got {other:?}"),
        }
    }

    /// A8a — the aligner reply seam end-to-end: `AnswerParts::keyed_attached` stages
    /// a QueryReply carrying the attachment (the serialized AlignmentReply)
    /// alongside the value + encoding, and `into_response` threads it onto the
    /// inner MsgPut's body attachment ext (id 0x03) on the wire. Proves the
    /// whole chain (ReplyOut -> QueryResponder -> QueryReply -> wire), not just
    /// the builder.
    #[cfg(all(feature = "codec-response", feature = "pubsub-attachment"))]
    #[test]
    fn responder_reply_keyed_attached_threads_attachment_to_the_wire() {
        let mut reg = QueryableRegistry::new();
        reg.register("@zid/aligner", |_q, responder| {
            // A value-bearing Retrieval reply: payload + encoding ride the
            // body, the serialized AlignmentReply rides the attachment.
            let enc = EncodingHint {
                packed_id: 13,
                schema: None,
            };
            // R311y834 — keyed on the QUERY's own expression, which is what the
            // real aligner does on BOTH arms
            // (`storage_aligner_service.rs:253,262` pass `view.keyexpr()`) and
            // what zenoh's does (`.reply(query.key_expr(), ..)`,
            // `plugins/zenoh-plugin-storage-manager/src/replication/core/aligner_query.rs:351,356`).
            // This fixture used to say `"demo/a"` — a key that does not
            // intersect `@zid/aligner` — and so asserted a staging neither
            // upstream nor wz's own aligner performs. The responder gate is what
            // surfaced it; the fixture was what was wrong.
            responder
                .send(AnswerParts::keyed_attached(
                    "@zid/aligner",
                    b"stored-value",
                    Some((&enc).into()),
                    b"align-reply",
                ))
                .unwrap();
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(7, 0, Some("@zid/aligner")),
            &HashMap::new(),
            &mut replies,
        );

        assert_eq!(replies.len(), 1);
        // Staging: the QueryReply carries the attachment + value + encoding.
        match &replies.nth(0).expect("a staged reply") {
            QueryReply::Reply {
                keyexpr_literal,
                body: ReplyBody::Put(payload),
                encoding,
                attachment,
                timestamp,
                ..
            } => {
                assert_eq!(keyexpr_literal, "@zid/aligner");
                assert_eq!(payload, b"stored-value");
                assert_eq!(attachment.as_deref(), Some(&b"align-reply"[..]));
                assert!(encoding.is_some(), "value encoding present");
                assert!(timestamp.is_none(), "aligner replies carry no T-flag");
            }
            other => panic!("expected attached Put Reply, got {other:?}"),
        }

        // Wire: into_response emits the body attachment ext (id 0x03).
        let response = replies
            .into_iter()
            .next()
            .unwrap()
            .into_response()
            .expect("the attached reply encodes");
        match &response.body {
            wz_codecs::response::ResponseOwnedVariant::CodecZenohReply(reply) => {
                match &reply.body {
                    wz_codecs::reply::ReplyOwnedVariant::CodecZenohMsgPut(put) => {
                        assert_eq!(put.header & 0x80, 0x80, "MsgPut Z bit set");
                        let exts = crate::put_payload::chain(put);
                        assert_eq!(
                            crate::attachment::decode_attachment_ext(
                                exts,
                                crate::attachment::ATTACHMENT_EXT_ID_PUSH
                            ),
                            Some(&b"align-reply"[..]),
                        );
                    }
                    _ => panic!("expected MsgPut inner body"),
                }
            }
            _ => panic!("expected Reply body"),
        }
    }

    #[test]
    fn responder_send_reply_del_emits_del_arm() {
        let mut reg = QueryableRegistry::new();
        reg.register("clear/me", |_q, responder| {
            let _ = responder.send(AnswerParts::del());
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(99, 0, Some("clear/me")),
            &HashMap::new(),
            &mut replies,
        );

        assert_eq!(replies.len(), 1);
        match &replies.nth(0).expect("a staged reply") {
            QueryReply::Reply {
                rid,
                keyexpr_literal,
                body,
                ..
            } => {
                assert_eq!(*rid, 99);
                assert_eq!(keyexpr_literal, "clear/me");
                assert_eq!(*body, ReplyBody::Del);
            }
            other => panic!("expected Reply::Del, got {other:?}"),
        }
    }

    #[test]
    fn responder_send_err_emits_err_with_encoding_tuple() {
        let mut reg = QueryableRegistry::new();
        reg.register("error/path", |_q, responder| {
            let _ = responder.send_err(ErrParts::new(Some(4), Some(&b"schema_v1"[..]), b"oops"));
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(5, 0, Some("error/path")),
            &HashMap::new(),
            &mut replies,
        );

        assert_eq!(replies.len(), 1);
        match &replies.nth(0).expect("a staged reply") {
            QueryReply::Err {
                rid,
                keyexpr_literal,
                encoding,
                payload,
                ..
            } => {
                assert_eq!(*rid, 5);
                assert_eq!(keyexpr_literal, "error/path");
                assert_eq!(*encoding, Some((4, Some(b"schema_v1".to_vec()))));
                assert_eq!(payload, b"oops");
            }
            other => panic!("expected Err, got {other:?}"),
        }
    }

    #[test]
    fn responder_supports_multiple_replies_per_query() {
        let mut reg = QueryableRegistry::new();
        reg.register("series/data", |_q, responder| {
            let _ = responder.send(AnswerParts::put(b"sample-1"));
            let _ = responder.send(AnswerParts::put(b"sample-2"));
            let _ = responder.send(AnswerParts::put(b"sample-3"));
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(123, 0, Some("series/data")),
            &HashMap::new(),
            &mut replies,
        );

        assert_eq!(
            replies.len(),
            3,
            "queryable may emit many replies per query"
        );
        for i in 0..replies.len() {
            let reply = replies.nth(i).expect("a staged reply");
            match &reply {
                QueryReply::Reply { rid, body, .. } => {
                    assert_eq!(*rid, 123, "every reply echoes the same rid");
                    let expected = format!("sample-{}", i + 1);
                    assert_eq!(*body, ReplyBody::Put(expected.into_bytes()));
                }
                other => panic!("expected Reply::Put, got {other:?}"),
            }
        }
    }

    /// R121j-3c — `QueryResponder::with_responder` stamps the
    /// (zid, eid) tuple onto every subsequent `send` push, Put or
    /// Del alike. Pushes emitted before the call carry
    /// `responder = None`; pushes after carry `Some` with the same
    /// tuple. `clear_responder` reverts to `None` for later pushes.
    #[test]
    fn query_responder_with_responder_stamps_subsequent_replies() {
        let mut reg = QueryableRegistry::new();
        reg.register("home/temp", |_q, responder| {
            let _ = responder.send(AnswerParts::put(b"before"));
            responder.with_responder(&[0xAA; 4], 11);
            let _ = responder.send(AnswerParts::put(b"stamped-put"));
            let _ = responder.send(AnswerParts::del());
            responder.clear_responder();
            let _ = responder.send(AnswerParts::put(b"after-clear"));
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(7, 0, Some("home/temp")),
            &HashMap::new(),
            &mut replies,
        );

        assert_eq!(replies.len(), 4, "all four pushes recorded");
        let unstamped_expected: Option<(Vec<u8>, u32)> = None;
        let stamped_expected: Option<(Vec<u8>, u32)> = Some((vec![0xAA; 4], 11));
        match &replies.nth(0).expect("a staged reply") {
            QueryReply::Reply {
                body, responder, ..
            } => {
                assert_eq!(*body, ReplyBody::Put(b"before".to_vec()));
                assert_eq!(
                    *responder, unstamped_expected,
                    "pre-with_responder push has None"
                );
            }
            other => panic!("expected Reply::Put, got {other:?}"),
        }
        match &replies.nth(1).expect("a staged reply") {
            QueryReply::Reply {
                body, responder, ..
            } => {
                assert_eq!(*body, ReplyBody::Put(b"stamped-put".to_vec()));
                assert_eq!(
                    *responder, stamped_expected,
                    "post-with_responder send stamped"
                );
            }
            other => panic!("expected Reply::Put, got {other:?}"),
        }
        match &replies.nth(2).expect("a staged reply") {
            QueryReply::Reply {
                body, responder, ..
            } => {
                assert_eq!(*body, ReplyBody::Del, "a Del answer flows the same stamp");
                assert_eq!(
                    *responder, stamped_expected,
                    "a Del answer is stamped identically"
                );
            }
            other => panic!("expected Reply::Del, got {other:?}"),
        }
        match &replies.nth(3).expect("a staged reply") {
            QueryReply::Reply {
                body, responder, ..
            } => {
                assert_eq!(*body, ReplyBody::Put(b"after-clear".to_vec()));
                assert_eq!(
                    *responder, unstamped_expected,
                    "clear_responder reverts to None"
                );
            }
            other => panic!("expected Reply::Put, got {other:?}"),
        }
    }

    /// R121j-3c — `send_err` propagates the stamp identically to
    /// `send`; the responder ext lives on the outer Response
    /// envelope so the Reply / Err inner-body discriminant is
    /// irrelevant to the stamp.
    #[test]
    fn query_responder_with_responder_stamps_err_payload() {
        let mut reg = QueryableRegistry::new();
        reg.register("error/path", |_q, responder| {
            responder.with_responder(&[0xCC; 2], 5);
            let _ = responder.send_err(ErrParts::new(Some(4), Some(&b"schema_v1"[..]), b"oops"));
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(9, 0, Some("error/path")),
            &HashMap::new(),
            &mut replies,
        );

        assert_eq!(replies.len(), 1);
        match &replies.nth(0).expect("a staged reply") {
            QueryReply::Err {
                encoding,
                payload,
                responder,
                ..
            } => {
                assert_eq!(*encoding, Some((4, Some(b"schema_v1".to_vec()))));
                assert_eq!(payload, b"oops");
                assert_eq!(*responder, Some((vec![0xCC; 2], 5_u32)));
            }
            other => panic!("expected Err, got {other:?}"),
        }
    }

    /// R121j-3c — full end-to-end: `QueryResponder::with_responder` →
    /// `send` → `QueryReply::into_response` emits Response wire
    /// bytes identical to the direct `ResponseReplyBuilder.responder`
    /// path. This locks the propagation chain against future drift
    /// between the user-facing handle and the wire-build layer.
    #[test]
    fn query_reply_into_response_with_responder_matches_builder() {
        let mut reg = QueryableRegistry::new();
        reg.register("home/temp", |_q, responder| {
            responder.with_responder(&[0xBB; 1], 1);
            let _ = responder.send(AnswerParts::put(b"hello"));
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(42, 0, Some("home/temp")),
            &HashMap::new(),
            &mut replies,
        );

        assert_eq!(replies.len(), 1);
        let via_chain = replies.pop().unwrap().into_response().unwrap().wire();
        let via_builder = ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("home/temp").expect("a literal key"),
            b"hello",
        )
        .responder(&[0xBB; 1], 1)
        .build()
        .unwrap()
        .wire();
        assert_eq!(
            via_chain, via_builder,
            "QueryResponder.with_responder → send → into_response must equal the direct \
             ResponseReplyBuilder.responder path byte-for-byte"
        );
    }

    /// A queryable that gives its responder a timestamp stack sends it with every reply from then
    /// on, a reply and an error alike, as the last extension of the Response: the bytes are the
    /// builder's own.
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn a_responder_with_a_timestamp_stack_sends_it_with_each_reply_after() {
        use crate::ts_stack::{point, read_ts_stack, TsStack, TS_STACK_EXT_HEADER};

        let mut stack = TsStack::new(point::SEND | point::RECEIVE);
        stack.record(point::SEND, vec![4, 5], false);
        let given = stack.clone();
        let mut reg = QueryableRegistry::new();
        reg.register("home/temp", move |_q, responder| {
            responder.with_responder(&[0xBB; 1], 1);
            // The reply before the stack is given carries none.
            {
                let _ = responder.send(AnswerParts::put(b"before"));
            };
            responder.with_ts_stack(&given);
            let _ = responder.send(AnswerParts::put(b"after"));
            let _ = responder.send_err(ErrParts::new(None, None, b"oops"));
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(42, 0, Some("home/temp")),
            &HashMap::new(),
            &mut replies,
        );
        let responses: Vec<_> = replies
            .drain()
            .map(|reply| reply.into_response().unwrap())
            .collect();
        assert_eq!(responses.len(), 3);

        let exts = |response: &ResponseOwned| {
            response
                .extensions
                .clone()
                .into_option()
                .unwrap_or_default()
        };
        assert_eq!(read_ts_stack(exts(&responses[0]).iter()), None);
        for response in &responses[1..] {
            let chain = exts(response);
            assert_eq!(read_ts_stack(chain.iter()), Some(stack.clone()));
            assert_eq!(
                chain.last().map(|ext| ext.header & 0x7f),
                Some(TS_STACK_EXT_HEADER),
                "the stack is the last extension, after the responder"
            );
            assert_eq!(response.header & 0x80, 0x80);
        }
        let expected = ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("home/temp").expect("a literal key"),
            b"after",
        )
        .responder(&[0xBB; 1], 1)
        .ts_stack(&stack)
        .build()
        .unwrap()
        .wire();
        assert_eq!(responses[1].clone().wire(), expected);
    }

    /// A Request that carries a timestamp stack hands it to the queryables it reaches, as does a
    /// local query given one, and a query that carries none hands them none.
    #[cfg(all(feature = "pubsub-ts-stack", feature = "query-get"))]
    #[test]
    fn a_queryable_is_shown_the_timestamp_stack_of_its_query() {
        use crate::request_build::RequestQueryBuilder;
        use crate::ts_stack::{point, TsStack};

        let mut stack = TsStack::new(point::SEND | point::RECEIVE);
        stack.record(point::SEND, vec![7, 7], false);

        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        let mut reg = QueryableRegistry::new();
        reg.register("home/temp", move |view, _out| {
            log.lock()
                .unwrap()
                .push((view.ts_stack.cloned(), view.is_local));
        })
        .expect("no quota is stated on this table");

        // Over a link.
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::literal("home/temp").expect("a literal key"),
        )
        .request_ts_stack(&stack)
        .build()
        .unwrap();
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &request, &HashMap::new(), &mut replies);
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(43, 0, Some("home/temp")),
            &HashMap::new(),
            &mut replies,
        );
        // Of the session's own, given the stack of its loopback leg.
        let query = crate::query_options::QueryOptions::get()
            .loopback_query()
            .expect("a query with nothing set has a body");
        reg.local_query_with_stack(
            QueryEnvelope {
                rid: 44,
                target: None,
                qos: QosLevel::DEFAULT,
                reply_keys: crate::reply_acceptance::ReplyKeyDialect::Zenoh,
            },
            "home/temp",
            &query,
            None,
            Some(&stack),
            &mut replies,
        );
        reg.local_query(
            45,
            "home/temp",
            &query,
            None,
            QosLevel::DEFAULT,
            &mut replies,
        );
        assert_eq!(
            *seen.lock().unwrap(),
            vec![
                (Some(stack.clone()), false),
                (None, false),
                (Some(stack), true),
                (None, true),
            ]
        );
    }

    #[test]
    fn query_reply_into_response_put_path_round_trips_via_builder() {
        let reply = QueryReply::Reply {
            rid: 42,
            keyexpr_literal: "home/temp".to_string(),
            body: ReplyBody::Put(b"hello".to_vec()),
            encoding: None,
            timestamp: None,
            responder: None,
            attachment: None,
            source_info: None,
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let response = reply.into_response().unwrap();
        // The Response should encode to the same bytes as the
        // ResponseReplyBuilder direct path with the same args.
        let via_builder = ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("home/temp").expect("a literal key"),
            b"hello",
        )
        .build()
        .unwrap()
        .wire();
        assert_eq!(
            response.wire(),
            via_builder,
            "QueryReply::into_response (Put) must match the direct builder path byte-for-byte"
        );
    }

    /// R311y75 — a `QueryReply::Reply` carrying `source_info` threads it into
    /// [`ResponseReplyBuilder::source_info`], so a recovery reply's wire bytes
    /// carry the inner-body source_info ext (id 0x01). The composition proof
    /// for the advanced-recovery reply seam (R311y75) over the R311y74 codec:
    /// `into_response` output == the direct builder path, byte-for-byte.
    #[cfg(feature = "reply-source-info")]
    #[test]
    fn query_reply_into_response_threads_source_info_to_builder() {
        let si = crate::sample::SourceInfo::new(&[0xAA; 4], 11, 17);
        let reply = QueryReply::Reply {
            rid: 42,
            keyexpr_literal: "demo/data".to_string(),
            body: ReplyBody::Put(b"v".to_vec()),
            encoding: None,
            timestamp: None,
            responder: None,
            attachment: None,
            source_info: Some(si.clone()),
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let via_chain = reply.into_response().unwrap().wire();
        let via_builder = ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
            b"v",
        )
        .source_info(&si)
        .build()
        .unwrap()
        .wire();
        assert_eq!(
            via_chain, via_builder,
            "QueryReply::into_response must thread source_info into \
             ResponseReplyBuilder.source_info byte-for-byte",
        );
        // The wire actually carries the source_info ext: header 0x41
        // (ENC_ZBUF|0x01, sole entry) + value_len 0x07.
        assert!(
            via_chain.windows(2).any(|w| w == [0x41, 0x07]),
            "recovery reply wire carries the source_info ext (0x41, value_len 7)",
        );
    }

    /// R311y75 — the full ReplyOut → QueryResponder path: a queryable that
    /// sends `AnswerParts::keyed_sourced(..)` (the advanced-recovery cache) stages
    /// a `QueryReply` carrying the source_info, so `into_response` emits the
    /// source_info ext on the wire. Locks the trait-method → staging → wire
    /// chain byte-for-byte against the direct builder.
    #[cfg(feature = "reply-source-info")]
    #[test]
    fn reply_keyed_sourced_emits_source_info_ext_through_responder() {
        let si = crate::sample::SourceInfo::new(&[0x09; 1], 3, 5);
        let si_cb = si.clone();
        let ts = TimestampHint::new(1, &[0x09]).unwrap();
        let ts_cb = ts.clone();
        let mut reg = QueryableRegistry::new();
        reg.register("demo/data", move |_q, responder| {
            responder
                .send(AnswerParts::keyed_sourced(
                    "demo/data",
                    b"v",
                    None,
                    (&ts_cb).into(),
                    Some(&si_cb),
                ))
                .unwrap();
        })
        .expect("no quota is stated on this table");
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(7, 0, Some("demo/data")),
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(replies.len(), 1);
        let via_chain = replies.pop().unwrap().into_response().unwrap().wire();
        // Match the direct builder with the SAME timestamp so the comparison
        // holds regardless of the `pubsub-timestamp` gate state.
        let via_builder = ResponseReplyBuilder::new(
            7,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
            b"v",
        )
        .timestamp(&ts)
        .source_info(&si)
        .build()
        .unwrap()
        .wire();
        assert_eq!(
            via_chain, via_builder,
            "AnswerParts::keyed_sourced → QueryResponder → into_response must emit the \
             source_info ext byte-for-byte",
        );
    }

    /// R311y247 — the Del-arm mirror of
    /// `reply_keyed_sourced_emits_source_info_ext_through_responder`: a
    /// queryable that sends `AnswerParts::del_sourced(..)` stages a Del-body
    /// `QueryReply` carrying the source_info, so `into_response` emits the
    /// source_info ext on a MsgDel reply. Locks the trait-method → staging →
    /// wire chain byte-for-byte against the direct `reply_del().source_info()`
    /// builder — proving the reply-Del carrier is reachable through the
    /// handler-level `ReplyOut` seam (not only the low-level builder).
    #[cfg(feature = "reply-source-info")]
    #[test]
    fn reply_del_sourced_emits_source_info_ext_through_responder() {
        let si = crate::sample::SourceInfo::new(&[0x09; 1], 3, 5);
        let si_cb = si.clone();
        let mut reg = QueryableRegistry::new();
        reg.register("demo/data", move |_q, responder| {
            let _ = responder.send(AnswerParts::del_sourced(Some(&si_cb)));
        })
        .expect("no quota is stated on this table");
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(7, 0, Some("demo/data")),
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(replies.len(), 1);
        let staged = replies.pop().unwrap();
        match &staged {
            QueryReply::Reply {
                body, source_info, ..
            } => {
                assert_eq!(
                    *body,
                    ReplyBody::Del,
                    "AnswerParts::del_sourced stages a Del body"
                );
                assert!(
                    source_info.is_some(),
                    "AnswerParts::del_sourced stages the source_info onto the Del reply",
                );
            }
            _ => panic!("AnswerParts::del_sourced must stage a QueryReply::Reply"),
        }
        let via_chain = staged.into_response().unwrap().wire();
        let via_builder = ResponseReplyBuilder::new(
            7,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
            &[],
        )
        .reply_del()
        .source_info(&si)
        .build()
        .unwrap()
        .wire();
        assert_eq!(
            via_chain, via_builder,
            "AnswerParts::del_sourced → QueryResponder → into_response must emit the \
             source_info ext on the MsgDel reply byte-for-byte",
        );
    }

    /// R311y769 — a Del reply's ATTACHMENT survives the whole responder chain,
    /// `ReplyMeta` -> staged `QueryReply` -> wire `ResponseOwned`.
    ///
    /// This is the seam a C caller reaches: `wz-capi-c`'s
    /// `z_query_reply_del_options_t.attachment` is taken, carried through
    /// `flush_one` into exactly this `ReplyMeta`, and everything downstream of
    /// it already threaded the value — so the single hardcoded `attachment:
    /// None` in the keyed Del reply with metadata was where a C program's attachment
    /// died, three layers below where it was accepted.
    ///
    /// DISCRIMINATING at BOTH ends: the staged record must hold the bytes (or
    /// the drop is merely moved downstream), and the emitted wire must equal
    /// what the builder produces directly for the same inputs (or the chain and
    /// the builder have drifted into two encoders). The encoding stays dropped
    /// in the same test, so this does not read as "the Del arm now keeps
    /// everything".
    #[cfg(feature = "pubsub-attachment")]
    #[test]
    fn a_del_reply_attachment_survives_the_responder_chain() {
        use crate::query_sink::ReplyMeta;

        let mut reg = QueryableRegistry::new();
        reg.register("demo/**", move |_q, responder| {
            responder
                .send(AnswerParts::keyed_del_meta(
                    "demo/data",
                    ReplyMeta::new().with_attachment(Some(&b"tombstone-meta"[..])),
                ))
                .unwrap();
        })
        .expect("no quota is stated on this table");
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(7, 0, Some("demo/**")),
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(replies.len(), 1);
        let staged = replies.pop().unwrap();
        match &staged {
            QueryReply::Reply {
                body,
                attachment,
                encoding,
                ..
            } => {
                assert_eq!(*body, ReplyBody::Del, "precondition: a Del body");
                assert_eq!(
                    attachment.as_deref(),
                    Some(&b"tombstone-meta"[..]),
                    "the staged Del record holds the attachment",
                );
                assert!(
                    encoding.is_none(),
                    "and the ENCODING is still dropped on a Del — zenoh's Del \
                     declares no encoding field, so that drop was never the \
                     same claim as the attachment one",
                );
            }
            _ => panic!("AnswerParts::keyed_del_meta must stage a QueryReply::Reply"),
        }
        let via_chain = staged.into_response().unwrap().wire();
        let via_builder = ResponseReplyBuilder::new(
            7,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
            &[],
        )
        .reply_del()
        .attachment(b"tombstone-meta")
        .build()
        .unwrap()
        .wire();
        assert_eq!(
            via_chain, via_builder,
            "the responder chain and the builder must emit the same bytes",
        );
    }

    /// R311y561 — `AnswerParts::keyed_del_sourced` carries all three at once: an
    /// explicit concrete keyexpr, the sample TIMESTAMP, and the source_info.
    ///
    /// Each half already existed and neither sufficed. `AnswerParts::keyed_del` carries
    /// the key and no metadata; `AnswerParts::del_sourced` carries the source_info but
    /// can only ever reply under the responder's BOUND keyexpr and stamps no
    /// timestamp. An `ext-pubsub-advanced-cache` replaying a cached DELETE needs
    /// the union — the concrete key it was published under, the timestamp that
    /// versions it, and the `(zid, eid, sn)` the recovering subscriber re-keys
    /// it by. The keyexpr assertion is the discriminating one: the responder is
    /// bound to `demo/**` here and the reply must come back under `demo/data`,
    /// which `AnswerParts::del_sourced` structurally cannot do.
    #[cfg(feature = "reply-source-info")]
    #[test]
    fn reply_keyed_del_sourced_emits_key_timestamp_and_source_info() {
        let si = crate::sample::SourceInfo::new(&[0x09; 1], 3, 5);
        let si_cb = si.clone();
        let ts = TimestampHint::new(0x1234, &[0x09]).unwrap();
        let ts_cb = ts.clone();
        // Bound to the WILDCARD; the reply must carry the concrete key.
        let mut reg = QueryableRegistry::new();
        reg.register("demo/**", move |_q, responder| {
            responder
                .send(AnswerParts::keyed_del_sourced(
                    "demo/data",
                    (&ts_cb).into(),
                    Some(&si_cb),
                ))
                .unwrap();
        })
        .expect("no quota is stated on this table");
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(7, 0, Some("demo/**")),
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(replies.len(), 1);
        let staged = replies.pop().unwrap();
        match &staged {
            QueryReply::Reply {
                body,
                keyexpr_literal,
                timestamp,
                source_info,
                ..
            } => {
                assert_eq!(*body, ReplyBody::Del, "stages a Del body");
                assert_eq!(
                    keyexpr_literal, "demo/data",
                    "the CONCRETE key, not the `demo/**` the responder is bound to",
                );
                assert_eq!(
                    timestamp.as_ref().map(|t| t.time),
                    Some(0x1234),
                    "the Del reply is timestamped",
                );
                assert!(source_info.is_some(), "the Del reply carries source_info");
            }
            _ => panic!("AnswerParts::keyed_del_sourced must stage a QueryReply::Reply"),
        }
        let via_chain = staged.into_response().unwrap().wire();
        let via_builder = ResponseReplyBuilder::new(
            7,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
            &[],
        )
        .reply_del()
        .timestamp(&ts)
        .source_info(&si)
        .build()
        .unwrap()
        .wire();
        assert_eq!(
            via_chain, via_builder,
            "AnswerParts::keyed_del_sourced → QueryResponder → into_response must emit \
             the keyed, timestamped, source_info-bearing MsgDel byte-for-byte",
        );
    }

    /// R311y248 — the full builder → dispatch → QueryRef surface path for the
    /// Query VALUE ext (Q_B/Q_E): a `Request(Query)` built with
    /// `RequestQueryBuilder::query_value(payload, encoding)` carries the value
    /// ext (0x03), and the dispatched queryable's handler reads it back through
    /// `QueryRef::payload` / `QueryRef::encoding`. Proves the value rides
    /// the whole encode-chain → decode (`extract_query_value`) → surface path,
    /// including the schema-bearing encoding (packed_id 0x0B).
    #[cfg(feature = "query-value")]
    #[test]
    fn query_value_surfaces_on_the_query_record_through_dispatch() {
        use crate::request_build::RequestQueryBuilder;
        use crate::sample::EncodingHint;
        use std::sync::{Arc, Mutex};

        // The handler asserts the surface directly (a panic propagates out of
        // the synchronous dispatch); the flag confirms the handler ran.
        let observed: Arc<Mutex<bool>> = Arc::new(Mutex::new(false));
        let observed_cb = observed.clone();
        let mut reg = QueryableRegistry::new();
        reg.register("demo/data", move |q, _responder| {
            assert_eq!(
                q.payload,
                Some(&b"the-query-value"[..]),
                "the query VALUE payload surfaced on QueryRef"
            );
            assert_eq!(
                q.encoding.map(|(packed_id, _)| packed_id),
                Some(0x0B),
                "the schema-flagged encoding surfaced intact"
            );
            *observed_cb.lock().unwrap() = true;
        })
        .expect("no quota is stated on this table");

        // packed_id 0x0B = id 5 with the schema flag set; the schema string
        // sits between the id and the payload, so a correct surface requires
        // the decode to consume the whole encoding before the payload.
        let encoding = EncodingHint {
            packed_id: 0x0B,
            schema: Some(b"json".to_vec()),
        };
        let request = RequestQueryBuilder::new(
            9,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
        )
        .query_value(b"the-query-value", encoding)
        .build()
        .unwrap();
        let mut replies = KeptReplies::new();
        let matched = QueryPeer::default().dispatch_request(
            &mut reg,
            &request,
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(
            matched.matched, 1,
            "the demo/data queryable matched the query"
        );
        assert!(
            *observed.lock().unwrap(),
            "the queryable handler ran and observed the value"
        );
    }

    /// One accessor pair of a query as a queryable's handler saw it: the bytes and
    /// the address of the borrowed reading, and the bytes and address of the
    /// shareable one, `None` where an accessor answered nothing.
    #[cfg(all(
        feature = "rx-shared-bytes",
        feature = "query-value",
        feature = "query-attachment"
    ))]
    #[derive(Debug, Default)]
    struct Reading {
        borrowed: Option<(usize, Vec<u8>)>,
        shared: Option<(usize, Vec<u8>)>,
    }

    /// What a queryable's handler saw of one dispatched query.
    #[cfg(all(
        feature = "rx-shared-bytes",
        feature = "query-value",
        feature = "query-attachment"
    ))]
    #[derive(Debug, Default)]
    struct Seen {
        value: Reading,
        attachment: Reading,
    }

    /// Dispatch the one Request in `messages` to a queryable that records [`Seen`].
    #[cfg(all(
        feature = "rx-shared-bytes",
        feature = "query-value",
        feature = "query-attachment"
    ))]
    fn seen_by_a_queryable(messages: &[crate::network_message::NetworkMessage]) -> Seen {
        let crate::network_message::NetworkMessage::Request(request) = &messages[0] else {
            panic!("the batch is one Request, got {:?}", messages[0]);
        };
        let seen: Arc<Mutex<Option<Seen>>> = Arc::default();
        let sink = seen.clone();
        let mut reg = QueryableRegistry::new();
        reg.register("demo/data", move |q, _responder| {
            let read = |bytes: Option<&[u8]>| bytes.map(|b| (b.as_ptr() as usize, b.to_vec()));
            *sink.lock().unwrap() = Some(Seen {
                value: Reading {
                    borrowed: read(q.payload),
                    shared: read(q.payload_shared.map(|s| s.as_slice())),
                },
                attachment: Reading {
                    borrowed: read(q.attachment),
                    shared: read(q.attachment_shared.map(|s| s.as_slice())),
                },
            });
        })
        .expect("no quota is stated on this table");
        let mut replies = KeptReplies::new();
        let outcome =
            QueryPeer::default().dispatch_request(&mut reg, request, &HashMap::new(), &mut replies);
        assert_eq!(outcome.matched, 1, "the demo/data queryable matched");
        let seen = seen.lock().unwrap().take().expect("the handler ran");
        seen
    }

    /// A query decoded out of a lent frame reaches its queryable with the value
    /// and the attachment as RANGES OF THAT FRAME, on the shareable accessors and
    /// on the borrowed ones alike (one run of bytes, two readings), so a queryable
    /// that keeps the query takes a second reference to the frame instead of
    /// copying them out. Read by address: a copy has the same bytes and another
    /// address. The control is the same bytes decoded with no frame to share,
    /// whose shareable accessors answer nothing, so the test cannot pass for a
    /// reason that has nothing to do with sharing.
    #[cfg(all(
        feature = "rx-shared-bytes",
        feature = "query-value",
        feature = "query-attachment"
    ))]
    #[test]
    fn a_query_in_a_lent_frame_hands_its_queryable_ranges_of_that_frame() {
        use crate::link::RxBytes;
        use crate::network_message::{parse_frame_payload, parse_frame_payload_in};
        use crate::request_build::RequestQueryBuilder;
        use crate::sample::EncodingHint;

        let encoding = EncodingHint {
            packed_id: 0x0B,
            schema: Some(b"json".to_vec()),
        };
        let wire = RequestQueryBuilder::new(
            9,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
        )
        .query_attachment(b"the-query-attachment")
        .query_value(b"the-query-value", encoding)
        .build()
        .unwrap()
        .wire();

        let frame = RxBytes::lend(wire.clone());
        let span = frame.as_slice().as_ptr_range();
        let messages = parse_frame_payload_in(&frame).expect("the batch parses");
        let seen = seen_by_a_queryable(&messages);
        for (what, reading, expected) in [
            ("value", &seen.value, &b"the-query-value"[..]),
            ("attachment", &seen.attachment, &b"the-query-attachment"[..]),
        ] {
            for (how, got) in [
                ("borrowed", &reading.borrowed),
                ("shareable", &reading.shared),
            ] {
                let (address, bytes) = got
                    .as_ref()
                    .unwrap_or_else(|| panic!("the {how} {what} was delivered"));
                assert_eq!(bytes, expected, "the {how} {what} reads the bytes sent");
                assert!(
                    span.contains(&(*address as *const u8)),
                    "the {how} {what} must be a range of the frame the link lent, not a copy of it"
                );
            }
            assert_eq!(
                reading.borrowed.as_ref().map(|r| r.0),
                reading.shared.as_ref().map(|r| r.0),
                "the {what}: one run of bytes, two readings"
            );
        }

        // The control: no frame to share, so nothing is lent and the borrowed
        // readings are what a queryable has, as before.
        let copied = parse_frame_payload(&wire).expect("the batch parses");
        let seen = seen_by_a_queryable(&copied);
        assert!(
            seen.value.borrowed.is_some() && seen.attachment.borrowed.is_some(),
            "still delivered borrowed"
        );
        assert!(
            seen.value.shared.is_none() && seen.attachment.shared.is_none(),
            "bytes with no frame behind them are not lent"
        );
    }

    /// The two are independent: a query with an attachment and no value lends the
    /// attachment alone, and one with a value and no attachment lends the value
    /// alone. Without this a view that lent both whenever it lent either would pass.
    #[cfg(all(
        feature = "rx-shared-bytes",
        feature = "query-value",
        feature = "query-attachment"
    ))]
    #[test]
    fn a_query_lends_the_value_and_the_attachment_independently() {
        use crate::link::RxBytes;
        use crate::network_message::parse_frame_payload_in;
        use crate::request_build::RequestQueryBuilder;
        use crate::sample::EncodingHint;

        let only_attachment = RequestQueryBuilder::new(
            9,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
        )
        .query_attachment(b"alone")
        .build()
        .unwrap()
        .wire();
        let messages = parse_frame_payload_in(&RxBytes::lend(only_attachment)).unwrap();
        let seen = seen_by_a_queryable(&messages);
        assert!(seen.value.borrowed.is_none() && seen.value.shared.is_none());
        assert_eq!(
            seen.attachment.shared.as_ref().map(|r| &r.1[..]),
            Some(&b"alone"[..])
        );

        let only_value = RequestQueryBuilder::new(
            9,
            crate::wire_key::WireKey::literal("demo/data").expect("a literal key"),
        )
        .query_value(
            b"alone",
            EncodingHint {
                packed_id: 0,
                schema: None,
            },
        )
        .build()
        .unwrap()
        .wire();
        let messages = parse_frame_payload_in(&RxBytes::lend(only_value)).unwrap();
        let seen = seen_by_a_queryable(&messages);
        assert_eq!(
            seen.value.shared.as_ref().map(|r| &r.1[..]),
            Some(&b"alone"[..])
        );
        assert!(seen.attachment.borrowed.is_none() && seen.attachment.shared.is_none());
    }

    #[test]
    fn query_reply_into_response_del_path_flips_inner_arm() {
        let reply = QueryReply::Reply {
            rid: 42,
            keyexpr_literal: "clear/me".to_string(),
            body: ReplyBody::Del,
            encoding: None,
            timestamp: None,
            responder: None,
            attachment: None,
            source_info: None,
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let response = reply.into_response().unwrap();
        let via_builder = ResponseReplyBuilder::new(
            42,
            crate::wire_key::WireKey::literal("clear/me").expect("a literal key"),
            &[],
        )
        .reply_del()
        .build()
        .unwrap()
        .wire();
        assert_eq!(
            response.wire(),
            via_builder,
            "QueryReply::into_response (Del) must match builder.reply_del path"
        );
    }

    #[test]
    fn query_reply_into_response_err_path_threads_encoding_tuple() {
        let reply = QueryReply::Err {
            rid: 42,
            keyexpr_literal: "error/path".to_string(),
            encoding: Some((4, Some(b"schema_v1".to_vec()))),
            payload: b"oops".to_vec(),
            responder: None,
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let response = reply.into_response().unwrap();
        let via_builder = crate::response_build::ResponseErrBuilder::new(
            42,
            crate::wire_key::WireKey::literal("error/path").expect("a literal key"),
            b"oops",
        )
        .encoding(4, Some(&b"schema_v1"[..]))
        .build()
        .unwrap()
        .wire();
        assert_eq!(
            response
                .wire(),
            via_builder,
            "QueryReply::into_response (Err) must match the builder path with the same encoding tuple"
        );
    }

    #[test]
    fn dispatch_messages_emits_final_for_each_dispatched_request() {
        // R311y337 — was `..._for_each_matched_request`, and it pinned the same
        // defect as its sibling below from a second angle: rid 12 RESOLVES
        // ("garden/temp", literal, id 0) and simply matches no pattern, yet the
        // old assertion dropped its Final and called that correct. One Final per
        // DISPATCHED rid is the contract — zenoh terminates the zero-match query
        // via Drop<QueryInner>, pico via its `qle_nb == 0` branch.
        let mut reg = QueryableRegistry::new();
        reg.register("home/temp", |_q, responder| {
            let _ = responder.send(AnswerParts::put(b"21.0"));
        })
        .expect("no quota is stated on this table");

        // Two Query requests on the matched keyexpr + one that matches nobody.
        let messages = vec![
            NetworkMessage::Request(Box::new(request_query(10, 0, Some("home/temp")))),
            NetworkMessage::Request(Box::new(request_query(11, 0, Some("home/temp")))),
            NetworkMessage::Request(Box::new(request_query(12, 0, Some("garden/temp")))),
        ];
        let mut replies = KeptReplies::new();
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        QueryPeer::default().dispatch_messages(
            &mut reg,
            &messages,
            &HashMap::new(),
            &mut replies,
            &mut finals.of_link(1, 0),
        );

        assert_eq!(replies.len(), 2, "two matched Queries produce two Replies");
        assert_eq!(
            owed(&mut finals)
                .iter()
                .map(|(rid, _)| *rid)
                .collect::<Vec<crate::wire_id::RequestId>>(),
            vec![10, 11, 12],
            "one Final per DISPATCHED rid, in arrival order -- rid 12 resolved \
             but matched nobody, and a query that reached the table still owes \
             its requester the terminator"
        );
    }

    /// A queryable's callback that panics while its request's arrival is open unwinds out of the
    /// dispatch with its own panic: the arrival dropped as the panic unwinds does not panic a
    /// second time, which would abort the process, and the request is still owed a Final, so its
    /// requester is answered. The CONTROL is the payload caught, the callback's own. Turned red by
    /// an arrival whose drop asserts while a panic unwinds (the test process aborts), or one that
    /// leaves the request unanswered.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_callback_that_panics_with_an_arrival_open_unwinds_and_its_request_is_answered() {
        let mut reg = QueryableRegistry::new();
        reg.register("home/temp", |_q, _responder| {
            panic!("the callback's own panic");
        })
        .expect("no quota is stated on this table");
        let messages = vec![NetworkMessage::Request(Box::new(request_query(
            9,
            0,
            Some("home/temp"),
        )))];
        let mut replies = KeptReplies::new();
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        let caught = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
            QueryPeer::default().dispatch_messages(
                &mut reg,
                &messages,
                &HashMap::new(),
                &mut replies,
                &mut finals.of_link(1, 0),
            );
        }));
        let payload = caught.expect_err("the callback's panic unwinds out of the dispatch");
        assert_eq!(
            payload.downcast_ref::<&str>(),
            Some(&"the callback's own panic"),
            "CONTROL: the panic caught is the callback's"
        );
        assert_eq!(finals.forgotten(), 1, "the arrival dropped as it unwound");
        assert_eq!(owed(&mut finals), [(9, QosLevel::DEFAULT)]);
    }

    #[test]
    fn dispatch_messages_emits_final_when_query_matches_zero_queryables() {
        // R311y337 — INVERTED. This assertion used to read `finals.is_empty()`
        // under the name `..._skips_final_when_no_queryable_matched`, and it
        // PINNED the defect: a resolvable query that matched nobody got no
        // stream terminator, so its requester waited out its own timeout for an
        // answer that was never coming. Both upstreams terminate it — zenoh
        // builds `QueryInner` unconditionally and its Drop sends the Final
        // (session.rs:2440-2450 + queryable.rs:75-83); pico sends it on the
        // explicit `qle_nb == 0` branch (queryable.c:246-252) — and wz's own
        // loopback leg already emitted it unconditionally.
        //
        // The keyexpr RESOLVES here ("garden/humid" is a literal, id 0); it just
        // matches no registered pattern. That is the whole point: resolvable-
        // but-unmatched is a REAL dispatch, and a real dispatch owes exactly one
        // Final. Contrast `..._skips_final_when_keyexpr_unresolvable` below,
        // which owes nothing and stays as it was.
        let mut reg = QueryableRegistry::new();
        reg.register("home/temp", |_q, responder| {
            let _ = responder.send(AnswerParts::put(b"21.0"));
        })
        .expect("no quota is stated on this table");

        let messages = vec![NetworkMessage::Request(Box::new(request_query(
            7,
            0,
            Some("garden/humid"),
        )))];
        let mut replies = KeptReplies::new();
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        QueryPeer::default().dispatch_messages(
            &mut reg,
            &messages,
            &HashMap::new(),
            &mut replies,
            &mut finals.of_link(1, 0),
        );
        assert!(replies.is_empty(), "nothing matched, so nothing replied");
        assert_eq!(
            &owed(&mut finals)[..],
            &[(7, QosLevel::DEFAULT)][..],
            "a resolvable query that matched NOBODY still owes exactly one \
             Final -- zenoh's Drop<QueryInner> and pico's qle_nb==0 branch both \
             send it, and wz's own loopback leg already did"
        );
    }

    #[test]
    fn dispatch_messages_emits_final_when_allcomplete_filters_every_queryable_out() {
        // R311y337 — the arm R311y334 WIDENED, and the reason this defect stopped
        // being a rare corner. The completeness filter (`complete || target !=
        // AllComplete`) manufactures `matched == 0` on an ordinary path: ask for
        // AllComplete while only an INCOMPLETE queryable is registered, and the
        // query reaches the table, is filtered down to nobody, and must still be
        // terminated. Pre-y337 this went silent and starved the requester — a
        // hole y334 opened while closing another.
        use crate::request_build::build_request_query_with_target;
        let mut reg = QueryableRegistry::new();
        // The plain `register` wrapper declares complete = false.
        reg.register("metrics/cpu", |_q, responder| {
            let _ = responder.send(AnswerParts::put(b"incomplete"));
        })
        .expect("no quota is stated on this table");

        let messages = vec![NetworkMessage::Request(Box::new(
            build_request_query_with_target(
                9,
                crate::wire_key::WireKey::literal("metrics/cpu").expect("a literal key"),
                QueryTarget::AllComplete,
            )
            .expect("build AllComplete request"),
        ))];
        let mut replies = KeptReplies::new();
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        QueryPeer::default().dispatch_messages(
            &mut reg,
            &messages,
            &HashMap::new(),
            &mut replies,
            &mut finals.of_link(1, 0),
        );
        assert!(
            replies.is_empty(),
            "AllComplete filtered the incomplete queryable out, so it never fired"
        );
        assert_eq!(
            &owed(&mut finals)[..],
            &[(9, QosLevel::DEFAULT)][..],
            "the query DID reach the table, so it owes a Final even though the \
             completeness filter left nothing to fire"
        );
    }

    #[test]
    fn dispatch_messages_skips_final_when_keyexpr_unresolvable() {
        let mut reg = QueryableRegistry::new();
        reg.register("sensors/temp", |_q, responder| {
            let _ = responder.send(AnswerParts::put(b"21.0"));
        })
        .expect("no quota is stated on this table");

        // mapping_id=99 not in peer table -> dispatch drops silently.
        let messages = vec![NetworkMessage::Request(Box::new(request_query(
            99, 99, None,
        )))];
        let mut replies = KeptReplies::new();
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        QueryPeer::default().dispatch_messages(
            &mut reg,
            &messages,
            &HashMap::new(),
            &mut replies,
            &mut finals.of_link(1, 0),
        );
        assert!(replies.is_empty());
        assert!(
            finals.is_empty(),
            "un-resolvable mapping id must not enqueue a Final"
        );
    }

    /// `query-unanswerable-final = empty-final`: the same query whose mapping id the peer never
    /// declared is answered with an empty Final, and still runs no queryable. Stating `none`
    /// again returns the registry to upstream's silence. A value the build's domain leaves out is
    /// one no snapshot of the build holds, and stating it leaves the registry as it was, so each
    /// answer below is the domain's, whichever `WZ_POLICY_*_ALLOWS_*` the test build states.
    #[test]
    fn an_unresolvable_query_is_owed_an_empty_final_only_when_the_session_answers_it() {
        use crate::policy::QueryUnanswerableFinal;
        use crate::policy_binding::PolicyValue;
        let mut reg = QueryableRegistry::new();
        reg.register("sensors/temp", |_q, responder| {
            let _ = responder.send(AnswerParts::put(b"21.0"));
        })
        .expect("no quota is stated on this table");
        let mut peer = QueryPeer::default();
        assert_eq!(
            peer.answers_unresolved_queries(),
            QueryUnanswerableFinal::DEFAULT == QueryUnanswerableFinal::EmptyFinal,
            "a face no session stated a value to answers by the build's default"
        );
        let messages = vec![NetworkMessage::Request(Box::new(request_query(
            77, 99, None,
        )))];

        for value in [
            QueryUnanswerableFinal::EmptyFinal,
            QueryUnanswerableFinal::None,
            QueryUnanswerableFinal::EmptyFinal,
        ] {
            let before = peer.answers_unresolved_queries();
            peer.set_unanswerable_final(value);
            let answers = if QueryUnanswerableFinal::DOMAIN.contains(value) {
                value == QueryUnanswerableFinal::EmptyFinal
            } else {
                before
            };
            assert_eq!(peer.answers_unresolved_queries(), answers, "{}", value.id());
            let mut replies = KeptReplies::new();
            let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
            peer.dispatch_messages(
                &mut reg,
                &messages,
                &HashMap::new(),
                &mut replies,
                &mut finals.of_link(1, 0),
            );
            assert!(
                replies.is_empty(),
                "no queryable runs on a key it cannot read"
            );
            if answers {
                assert_eq!(
                    &owed(&mut finals)[..],
                    &[(77, QosLevel::DEFAULT)][..],
                    "empty-final: the asker is told at once that nothing will come"
                );
            } else {
                assert!(finals.is_empty(), "none: upstream's silence");
            }
        }
    }

    /// A query whose key names an id the peer's table has no row for is answered with an empty
    /// Final under either `query-unanswerable-final` value once the table has refused an id the
    /// peer declared for want of room, and runs no queryable; before any refusal it is answered as
    /// the session's value says. Turned red by an unresolved query that reads the session's value
    /// alone (`owes_unresolved_final` without the table's refusals), or by a table whose refusals
    /// the peer's half does not report (`PeerSpaceView::refusals` answering 0 for the aliases).
    #[test]
    fn a_query_whose_key_the_table_may_have_refused_is_owed_an_empty_final() {
        use crate::bounded::Static;
        use crate::id_map::{FixedIdMap, IdMap, PeerAliases};
        use crate::policy::QueryUnanswerableFinal;
        use crate::wireexpr_resolve::MappingSpaces;
        let mut reg = QueryableRegistry::new();
        reg.register("sensors/temp", |_q, responder| {
            let _ = responder.send(AnswerParts::put(b"21.0"));
        })
        .expect("no quota is stated on this table");
        let mut peer = QueryPeer::default();
        peer.set_unanswerable_final(QueryUnanswerableFinal::None);
        // A build whose domain holds `empty-final` alone answers every unresolved query.
        let answers = peer.answers_unresolved_queries();
        let messages = vec![NetworkMessage::Request(Box::new(request_query(
            77, 99, None,
        )))];
        let mut aliases: PeerAliases<Static> = FixedIdMap::new();
        for refused in [false, true] {
            if refused {
                aliases.count_refused();
            }
            let spaces = MappingSpaces::<Static, Static>::for_aliases(&aliases, None);
            let answered = answers || refused;
            assert_eq!(
                peer.owes_unresolved_final(&spaces),
                answered,
                "refused: {refused}"
            );
            let mut replies = KeptReplies::new();
            let mut finals = crate::query_rows::FinalHolds::<Static>::new_static();
            peer.dispatch_messages(
                &mut reg,
                &messages,
                spaces,
                &mut replies,
                &mut finals.of_link(1, 0),
            );
            assert!(
                replies.is_empty(),
                "no queryable runs on a key it cannot read"
            );
            if answered {
                assert_eq!(
                    &owed(&mut finals)[..],
                    &[(77, QosLevel::DEFAULT)][..],
                    "refused: {refused}: the asker is told at once that nothing will come"
                );
            } else {
                assert!(
                    finals.is_empty(),
                    "none, nothing refused: upstream's silence"
                );
            }
        }
    }

    /// The registry holds the session's `query-unanswerable-final` value as a snapshot holds it:
    /// in no byte where the build allows one value, and in one where it allows both.
    #[test]
    fn the_unanswerable_final_value_takes_a_byte_only_where_the_build_allows_a_choice() {
        use crate::policy::QueryUnanswerableFinal;
        use crate::policy_binding::PolicyValue;
        assert_eq!(
            core::mem::size_of::<UnanswerableFinalHeld>(),
            usize::from(!QueryUnanswerableFinal::DOMAIN.is_singleton()),
        );
    }

    /// The outcome's own rule, for every pair: a routed query always owes its Final, an
    /// unresolved one only when the session answers such queries, and a Request that is no
    /// query never does.
    #[test]
    fn the_final_an_outcome_owes_follows_the_unanswerable_rule() {
        for answers in [false, true] {
            assert!(DispatchOutcome::routed(0).owes_final(answers));
            assert!(DispatchOutcome::routed(2).owes_final(answers));
            assert!(!DispatchOutcome::NOT_DISPATCHED.owes_final(answers));
            assert_eq!(DispatchOutcome::UNRESOLVED.owes_final(answers), answers);
        }
    }

    /// A publication's Request, a Put or a Del body, on a key the peer can read is owed its Final
    /// whoever subscribes to the key, as zenoh-pico answers one
    /// (`vendor/zenoh-pico/src/session/rx.c` @ `case _Z_REQUEST_PUT: {`), and fires no queryable
    /// even where one matches; on a key it cannot read it is owed none, as pico drops it before it
    /// answers. Turned red by a publication that owes no Final (its sender then waits for one
    /// forever), or by one handed to the queryables.
    #[cfg(feature = "request-put-del")]
    #[test]
    fn dispatch_messages_owes_a_publications_request_its_final() {
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register("**", move |_q, responder| {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"21.0"));
        })
        .expect("no quota is stated on this table");

        let messages = vec![
            NetworkMessage::Request(Box::new(request_put(5, "home/temp"))),
            NetworkMessage::Request(Box::new(request_del(6, "home/temp"))),
            // Read by no subscriber: answered all the same.
            NetworkMessage::Request(Box::new(request_put(7, "nobody/here"))),
            // A key the peer never declared.
            NetworkMessage::Request(Box::new(request_put_aliased(8, 99))),
        ];
        let mut replies = KeptReplies::new();
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        let mut peer = QueryPeer::default();
        peer.set_unanswerable_final(crate::policy::QueryUnanswerableFinal::None);
        let unresolved_answered = peer.answers_unresolved_queries();
        peer.dispatch_messages(
            &mut reg,
            &messages,
            &HashMap::new(),
            &mut replies,
            &mut finals.of_link(1, 0),
        );
        assert_eq!(invocations.load(Ordering::SeqCst), 0);
        assert!(replies.is_empty(), "a publication fires no queryable");
        let mut expected = alloc::vec![
            (5, QosLevel::DEFAULT),
            (6, QosLevel::DEFAULT),
            (7, QosLevel::DEFAULT),
        ];
        // A build whose domain holds `empty-final` alone answers an unresolved key too.
        if unresolved_answered {
            expected.push((8, QosLevel::DEFAULT));
        }
        assert_eq!(
            owed(&mut finals),
            expected,
            "one Final per publication's request id"
        );
    }

    #[cfg(feature = "codec-response-final")]
    #[test]
    fn response_final_for_uses_default_header_and_explicit_rid() {
        let final_msg = response_final_for(123);
        assert_eq!(final_msg.header, 0x1a, "header = _Z_MID_N_RESPONSE_FINAL");
        assert_eq!(final_msg.request_id, 123);
        assert!(final_msg.extensions.is_none(), "no envelope ext today");
    }

    #[test]
    fn multiple_queryables_match_same_keyexpr_fire_in_registration_order() {
        let mut reg = QueryableRegistry::new();
        let order = Arc::new(std::sync::Mutex::new(Vec::<u64>::new()));
        let order_a = order.clone();
        let id_a = reg
            .register("metrics/cpu", move |_q, responder| {
                order_a.lock().unwrap().push(1);
                let _ = responder.send(AnswerParts::put(b"first"));
            })
            .expect("no quota is stated on this table");
        let order_b = order.clone();
        let id_b = reg
            .register("metrics/cpu", move |_q, responder| {
                order_b.lock().unwrap().push(2);
                let _ = responder.send(AnswerParts::put(b"second"));
            })
            .expect("no quota is stated on this table");
        assert_ne!(id_a, id_b);

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(1, 0, Some("metrics/cpu")),
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(
            *order.lock().unwrap(),
            vec![1, 2],
            "callbacks fire in registration order"
        );
        assert_eq!(replies.len(), 2);
    }

    // ── R311y834 responder-side reply-keyexpr gate ──────────────────────
    //
    // The other half of R311y833's contract, and upstream has BOTH: zenoh
    // refuses in `Query::_reply_sample` (`zenoh/src/api/queryable.rs:284-286`,
    // an `Err` to the caller) and zenoh-pico in `_z_send_reply`
    // (`vendor/zenoh-pico/src/net/primitives.c:438`,
    // `_Z_ERR_KEYEXPR_NOT_MATCH`). wz had it only inside the C ABI shim, and
    // `send_reply_keyed`'s own doc admitted the hole in as many words: "The
    // caller must pass a keyexpr the inbound query covers (`reply ⊆ query`);
    // not re-checked here."

    /// MEASURED BEFORE THE FIX, by this exact body with a `panic!` reporting
    /// what got staged: `["demo/inside", "other/outside"]`. A queryable
    /// answering a `demo/**` query staged a reply keyed `other/outside`, and wz
    /// put it on the wire.
    ///
    /// The CONTROL is in the same test: `demo/inside` intersects the query and
    /// must still be staged, so an implementation that simply stopped staging
    /// cannot pass. And the refusal reaches the HANDLER as an `Err`, as
    /// upstream's `reply(..).wait()` does — read here through the dispatcher,
    /// which is the only way a registered queryable ever sees the seam.
    /// A context that records the id of each queryable it is asked through and calls no row.
    struct AskedIds(Vec<QueryableId>);

    impl QueryDelivered<AskedIds, QueryableId> for crate::query_sink::BoxedQuerySink {
        fn ask(
            cx: &mut AskedIds,
            id: QueryableId,
            _row: crate::sink::RowAccess<'_, crate::query_sink::BoxedQuerySink>,
            _query: &QueryRef<'_>,
            _responder: &mut QueryResponder<'_>,
        ) {
            cx.0.push(id);
        }
    }

    /// The session's own query is asked through the context it is handed: the queryable that
    /// answers the session is named by its id, the one that answers only peers is not asked, and
    /// no row's own callback runs.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn the_sessions_own_query_asks_through_the_context_it_is_handed() {
        let called = Arc::new(AtomicUsize::new(0));
        let counting = |called: &Arc<AtomicUsize>| {
            let called = called.clone();
            move |_q: &QueryRef<'_>, _r: &mut dyn crate::query_sink::ReplyOut| {
                called.fetch_add(1, Ordering::SeqCst);
            }
        };
        let mut reg = QueryableRegistry::new();
        let answers_the_session = reg
            .register_with_locality("demo/a", crate::locality::Locality::Any, counting(&called))
            .expect("no quota is stated on this table");
        reg.register_with_locality(
            "demo/a",
            crate::locality::Locality::Remote,
            counting(&called),
        )
        .expect("no quota is stated on this table");
        let query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        let mut replies = KeptReplies::new();
        let mut cx = AskedIds(Vec::new());
        let asked = ask_local_queryables(
            &mut reg,
            &mut cx,
            QueryEnvelope {
                rid: 7,
                target: None,
                qos: QosLevel::DEFAULT,
                reply_keys: crate::reply_acceptance::ReplyKeyDialect::Zenoh,
            },
            "demo/a",
            &query,
            None,
            &mut replies,
        );
        assert_eq!(asked, 1);
        assert_eq!(cx.0, vec![answers_the_session]);
        assert_eq!(
            called.load(Ordering::SeqCst),
            0,
            "the context called no row"
        );
    }

    /// What a queryable of the session is shown of a query, each slot owned.
    #[cfg(all(
        feature = "storage-profile",
        feature = "query-get",
        feature = "query-source-info",
        feature = "query-value",
        feature = "alloc"
    ))]
    #[derive(Debug, PartialEq)]
    struct Shown {
        rid: crate::wire_id::RequestId,
        keyexpr: alloc::string::String,
        parameters: Option<Vec<u8>>,
        payload: Option<Vec<u8>>,
        encoding: Option<(u32, Option<Vec<u8>>)>,
        attachment: Option<Vec<u8>>,
        source: Option<(Vec<u8>, u32, u32)>,
        qos: QosLevel,
        is_local: bool,
        requester: Option<[u8; 16]>,
    }

    #[cfg(all(
        feature = "storage-profile",
        feature = "query-get",
        feature = "query-source-info",
        feature = "query-value",
        feature = "alloc"
    ))]
    impl Shown {
        fn of(view: &QueryRef<'_>) -> Self {
            Self {
                rid: view.rid,
                keyexpr: view.keyexpr.to_string(),
                parameters: view.parameters.map(<[u8]>::to_vec),
                payload: view.payload.map(<[u8]>::to_vec),
                encoding: view
                    .encoding
                    .map(|(packed_id, schema)| (packed_id, schema.map(<[u8]>::to_vec))),
                attachment: view.attachment.map(<[u8]>::to_vec),
                source: view
                    .source_info
                    .map(|info| (info.zid_prefix().to_vec(), info.eid, info.sn)),
                qos: view.qos,
                is_local: view.is_local,
                requester: view.requester,
            }
        }
    }

    /// The session's own get read off its options (`QueryOptionsOf::own_query`) shows each of
    /// its queryables what the loopback body the wire builder makes of the same options shows it,
    /// slot for slot, and is refused where that body is: each slot alone, each empty slot, the
    /// flag after parameters and alone, a value of an encoding alone, a value of no bytes under the
    /// zero encoding, and all of them at once. Turned red by a slot `OwnQuery::record` reads off
    /// the options other than as `QueryParts::carried` reads it, or by `carried` refusing other
    /// than the builder.
    #[cfg(all(
        feature = "storage-profile",
        feature = "query-get",
        feature = "query-source-info",
        feature = "query-value",
        feature = "alloc"
    ))]
    #[test]
    fn the_own_query_read_off_the_options_shows_what_its_loopback_body_shows() {
        use crate::query_options::QueryOptions;
        use crate::reply_acceptance::ReplyKeyDialect;
        use crate::sample::{EncodingHint, SourceInfo};
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let mut reg = QueryableRegistry::new();
        reg.register("demo/**", move |view, _out| {
            log.lock().unwrap().push(Shown::of(view));
        })
        .expect("no quota is stated on this table");
        let json = || EncodingHint {
            packed_id: 0x0B,
            schema: Some(b"json".to_vec()),
        };
        let source = || SourceInfo::new(&[7; 4], 9, 11);
        let carried = [
            QueryOptions::get(),
            QueryOptions::get().with_parameters(b"a=1".to_vec()),
            QueryOptions::get().with_parameters(Vec::new()),
            QueryOptions::get().with_parameters_lent_anyke(b"a=1", true),
            QueryOptions::get().with_parameters_lent_anyke(b"", true),
            QueryOptions::get().with_payload(b"v".to_vec()),
            QueryOptions::get().with_encoding(json()),
            QueryOptions::get()
                .with_payload(Vec::new())
                .with_encoding(EncodingHint::default()),
            QueryOptions::get().with_attachment(b"att".to_vec()),
            QueryOptions::get().with_attachment(Vec::new()),
            QueryOptions::get().with_source_info(source()),
            QueryOptions::get()
                .with_parameters_lent_anyke(b"a=1", true)
                .with_payload(b"v".to_vec())
                .with_encoding(json())
                .with_attachment(b"att".to_vec())
                .with_source_info(source()),
        ];
        for (at, opts) in carried.iter().enumerate() {
            let body = opts.loopback_query().expect("the builder carries it");
            let ask = opts.ask();
            let own = ask.own_query(7, "demo/a").expect("the options carry it");
            let mut replies = KeptReplies::new();
            reg.local_query_with_value(
                QueryEnvelope {
                    rid: 7,
                    target: opts.effective_target(),
                    qos: opts.effective_qos(),
                    reply_keys: ReplyKeyDialect::Zenoh,
                },
                "demo/a",
                &body,
                None,
                &mut replies,
            );
            let asked = ask_local_queryables_lent(
                &mut reg,
                &mut (),
                opts.effective_target(),
                ReplyKeyDialect::Zenoh,
                &own.record(),
                &mut replies,
            );
            assert_eq!(asked, 1, "case {at}");
            let mut seen = seen.lock().unwrap();
            let lent = seen.pop().expect("the lent record was shown");
            let owned = seen.pop().expect("the body was shown");
            assert_eq!(lent, owned, "case {at}");
            assert!(lent.is_local, "case {at}");
        }
        let long_schema = EncodingHint {
            packed_id: 1,
            schema: Some(alloc::vec![b's'; 256]),
        };
        let refused = [
            QueryOptions::get().with_source_info(SourceInfo::default()),
            QueryOptions::get().with_encoding(long_schema),
        ];
        for (at, opts) in refused.iter().enumerate() {
            assert!(opts.loopback_query().is_err(), "case {at}");
            assert!(opts.ask().own_query(7, "demo/a").is_err(), "case {at}");
        }
    }

    #[test]
    fn a_reply_staged_outside_the_query_is_refused() {
        let outcomes = Arc::new(Mutex::new(Vec::new()));
        let seen = outcomes.clone();
        let mut reg = QueryableRegistry::new();
        reg.register("demo/**", move |_q, responder| {
            let mut seen = seen.lock().unwrap();
            seen.push(responder.send(AnswerParts::keyed("demo/inside", b"in")));
            seen.push(responder.send(AnswerParts::keyed("other/outside", b"out")));
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        let query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        reg.local_query(7, "demo/**", &query, None, QosLevel::DEFAULT, &mut replies);
        assert_eq!(
            *outcomes.lock().unwrap(),
            vec![Ok(()), Err(ReplyError::KeyExprNotMatch)],
            "the handler is told which reply was refused"
        );

        let staged: Vec<String> = replies
            .iter()
            .filter_map(|r| match r {
                QueryReply::Reply {
                    keyexpr_literal, ..
                } => Some(keyexpr_literal.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            staged,
            vec!["demo/inside"],
            "zenoh refuses the non-intersecting reply at queryable.rs:285; so must this"
        );
    }

    /// How many keyed staging methods the `ReplyOut` seam has.
    const KEYED_ARMS: usize = 9;

    /// Keyed staging method `arm` of the `ReplyOut` seam, driven once with the
    /// key given — together the population the refusal has to cover, since
    /// each of them can name a key outside the query and each one reaches the
    /// wire.
    fn stage_keyed_arm(out: &mut dyn ReplyOut, key: &str, arm: usize) -> Result<(), ReplyError> {
        let ts = TimestampHint::new(1, &[0x0a]).unwrap();
        match arm {
            0 => out.send(AnswerParts::keyed(key, b"p")),
            1 => out.send(AnswerParts::keyed_stamped(key, b"p", None, (&ts).into())),
            2 => out.send(AnswerParts::keyed_encoded(key, b"p", None)),
            3 => out.send(AnswerParts::keyed_attached(key, b"p", None, b"a")),
            4 => out.send(AnswerParts::keyed_sourced(
                key,
                b"p",
                None,
                (&ts).into(),
                None,
            )),
            5 => out.send(AnswerParts::keyed_meta(key, b"p", ReplyMeta::new())),
            6 => out.send(AnswerParts::keyed_del(key)),
            7 => out.send(AnswerParts::keyed_del_sourced(key, (&ts).into(), None)),
            8 => out.send(AnswerParts::keyed_del_meta(key, ReplyMeta::new())),
            _ => unreachable!("there are {KEYED_ARMS} keyed arms"),
        }
    }

    /// Arm `arm` written with `key` into a keeper of its own, and how many replies
    /// that keeper then holds. One keeper per arm, so the count is the arm's alone.
    fn keyed_arm_alone(key: &str, arm: usize) -> (Result<(), ReplyError>, usize) {
        let mut replies = KeptReplies::new();
        let result = {
            let mut responder = QueryResponder::new(
                7,
                "demo/**".to_string(),
                ReplyKeyExpr::MatchingQuery,
                QosLevel::DEFAULT,
                &mut replies,
            );
            stage_keyed_arm(&mut responder, key, arm)
        };
        (result, replies.len())
    }

    /// R311y834 kept a COUNT of refusals on the responder, because the seam
    /// was `()`-returning and could not tell the handler. Upstream tells the
    /// handler: every keyed arm, Put and Del alike, reaches `_reply_sample`
    /// (`zenoh/src/api/queryable.rs` @ `which does not intersect with query`),
    /// so every one returns the `Err` there. This drives all nine through the
    /// trait object a handler holds, outside the query and inside it.
    #[test]
    fn every_keyed_reply_arm_returns_its_refusal_to_the_caller() {
        for arm in 0..KEYED_ARMS {
            assert_eq!(
                keyed_arm_alone("other/outside", arm),
                (Err(ReplyError::KeyExprNotMatch), 0),
                "arm {arm} refuses a key outside the query and stages nothing"
            );
            assert_eq!(
                keyed_arm_alone("demo/inside", arm),
                (Ok(()), 1),
                "arm {arm} admits a key inside the query and stages it"
            );
        }
    }

    /// Answer `arm` of the ten keyed answers, under `key`, as the parts `ReplyOut::send` takes.
    fn keyed_answer(key: &str, arm: usize) -> AnswerParts<'_> {
        let ts = TimestampParts {
            time: 1,
            zid: &[0x0a],
        };
        match arm {
            0 => AnswerParts::keyed(key, b"p"),
            1 => AnswerParts::keyed_stamped(key, b"p", None, ts),
            2 => AnswerParts::keyed_encoded(key, b"p", None),
            3 => AnswerParts::keyed_encoded_parts(key, b"p", 13, None),
            4 => AnswerParts::keyed_attached(key, b"p", None, b"a"),
            5 => AnswerParts::keyed_sourced(key, b"p", None, ts, None),
            6 => AnswerParts::keyed_meta(key, b"p", ReplyMeta::new()),
            7 => AnswerParts::keyed_del(key),
            8 => AnswerParts::keyed_del_sourced(key, ts, None),
            9 => AnswerParts::keyed_del_meta(key, ReplyMeta::new()),
            _ => unreachable!("there are ten keyed answers"),
        }
    }

    /// Every keyed answer sent whole, through the one call a handler holds: a key past the query's
    /// is refused and stages nothing, whatever the answer carries, and the same answer under a key
    /// inside the query is staged. Turned red by a `QueryResponder::send` that drops the parts'
    /// key (it would stage under the query's own) or stages before `stage_answer` admits it.
    #[test]
    fn a_reply_past_the_querys_key_is_refused() {
        for arm in 0..10 {
            for (key, verdict, rows) in [
                ("other/outside", Err(ReplyError::KeyExprNotMatch), 0),
                ("demo/inside", Ok(()), 1),
            ] {
                let mut replies = KeptReplies::new();
                let result = {
                    let mut responder = QueryResponder::new(
                        7,
                        "demo/**".to_string(),
                        ReplyKeyExpr::MatchingQuery,
                        QosLevel::DEFAULT,
                        &mut replies,
                    );
                    let out: &mut dyn ReplyOut = &mut responder;
                    out.send(keyed_answer(key, arm))
                };
                assert_eq!(
                    (result, replies.len()),
                    (verdict, rows),
                    "answer {arm} under {key}"
                );
            }
        }
    }

    /// The opt-out, on the responder side, and it is the SAME `_anyke` token the
    /// requester reads — which is the whole reason this gate needed no new
    /// mechanism. pico derives the responder's flag from the received
    /// parameters (`dst->_anyke = implicit_anyke || _z_parameters_has_anyke`,
    /// `vendor/zenoh-pico/include/zenoh-pico/net/query.h:104`), never from a
    /// local opinion.
    #[test]
    fn an_anyke_query_lets_a_queryable_reply_anywhere() {
        let mut reg = QueryableRegistry::new();
        reg.register("demo/**", move |_q, responder| {
            responder
                .send(AnswerParts::keyed("demo/inside", b"in"))
                .unwrap();
            responder
                .send(AnswerParts::keyed("other/outside", b"out"))
                .expect("`_anyke` waives the gate, so nothing is refused");
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        let query = Query {
            parameters_len: Some(b"_anyke".len() as u64).into(),
            parameters: Some(sce_forge_runtime::codec::Bytes::try_from(&b"_anyke"[..]).unwrap())
                .into(),
            ..Query::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        reg.local_query(7, "demo/**", &query, None, QosLevel::DEFAULT, &mut replies);

        let staged: Vec<String> = replies
            .iter()
            .filter_map(|r| match r {
                QueryReply::Reply {
                    keyexpr_literal, ..
                } => Some(keyexpr_literal.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(staged, vec!["demo/inside", "other/outside"]);
    }

    /// A query whose `_anyke` carries a value is any key to the responder of a session that
    /// reads zenoh's dialect and the matching keys to one that reads zenoh-pico's, the dialect the
    /// envelope states. Turned red by `fire_query` reading the parameters in one dialect alone.
    #[test]
    fn a_valued_anyke_is_read_in_the_dialect_the_envelope_states() {
        use crate::reply_acceptance::ReplyKeyDialect;
        let outcomes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = outcomes.clone();
        let mut reg = QueryableRegistry::new();
        reg.register("demo/**", move |_q, responder| {
            seen.lock()
                .unwrap()
                .push(responder.send(AnswerParts::keyed("other/outside", b"out")));
        })
        .expect("no quota is stated on this table");
        let query = Query {
            parameters_len: Some(b"_anyke=1".len() as u64).into(),
            parameters: Some(sce_forge_runtime::codec::Bytes::try_from(&b"_anyke=1"[..]).unwrap())
                .into(),
            ..Query::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        for reply_keys in [ReplyKeyDialect::Zenoh, ReplyKeyDialect::Pico] {
            let mut replies = KeptReplies::new();
            reg.local_query_with_value(
                QueryEnvelope {
                    rid: 7,
                    target: None,
                    qos: QosLevel::DEFAULT,
                    reply_keys,
                },
                "demo/**",
                &query,
                None,
                &mut replies,
            );
        }
        assert_eq!(
            *outcomes.lock().unwrap(),
            vec![Ok(()), Err(ReplyError::KeyExprNotMatch)]
        );
    }

    // ── R238 Self-query loopback (local_query) ──

    #[test]
    fn local_query_fires_any_locality_queryable() {
        // Locality::Any queryables fire on both wire-arrived and
        // loopback paths. The loopback path runs through
        // fire_matching_queryables(is_remote=false) which selects
        // allows_local() — true for Any. Mirrors pubsub's
        // local_publish_fires_any_locality_subscriber.
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register("home/temp", move |_q, responder| {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"22.5"));
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        let query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        reg.local_query(
            /*rid=*/ 7,
            "home/temp",
            &query,
            /*target=*/ None,
            QosLevel::DEFAULT,
            &mut replies,
        );

        assert_eq!(invocations.load(Ordering::SeqCst), 1);
        assert_eq!(replies.len(), 1);
        match &replies.nth(0).expect("a staged reply") {
            QueryReply::Reply {
                rid,
                keyexpr_literal,
                body,
                ..
            } => {
                assert_eq!(*rid, 7, "rid echoed from local_query call");
                assert_eq!(
                    keyexpr_literal, "home/temp",
                    "caller-supplied literal echoed"
                );
                assert_eq!(*body, ReplyBody::Put(b"22.5".to_vec()));
            }
            other => panic!("expected Reply::Put, got {other:?}"),
        }
    }

    #[test]
    fn local_query_fires_session_local_queryable() {
        // Locality::SessionLocal is the canonical loopback-only
        // setting: allows_local() true, allows_remote() false. A
        // SessionLocal queryable was dormant pre-R238; R238 activates
        // it through local_query. Mirrors pubsub's
        // local_publish_fires_session_local_subscriber.
        use crate::locality::Locality;
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register_with_locality("home/temp", Locality::SessionLocal, move |_q, responder| {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"22.5"));
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        let query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        reg.local_query(
            1,
            "home/temp",
            &query,
            /*target=*/ None,
            QosLevel::DEFAULT,
            &mut replies,
        );

        assert_eq!(
            invocations.load(Ordering::SeqCst),
            1,
            "Locality::SessionLocal fires on R238 loopback (is_remote=false)"
        );
        assert_eq!(replies.len(), 1);
    }

    #[test]
    fn local_query_suppresses_remote_only_queryable() {
        // Locality::Remote is the wire-only setting: allows_remote()
        // true, allows_local() false. A Remote queryable must never
        // see a self-query loopback — mirrors zenoh-pico's
        // _z_locality_allows_local(Z_LOCALITY_REMOTE) returning
        // false. Mirrors pubsub's
        // local_publish_suppresses_remote_only_subscriber.
        use crate::locality::Locality;
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register_with_locality("home/temp", Locality::Remote, move |_q, _responder| {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        let query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        reg.local_query(
            1,
            "home/temp",
            &query,
            /*target=*/ None,
            QosLevel::DEFAULT,
            &mut replies,
        );

        assert_eq!(
            invocations.load(Ordering::SeqCst),
            0,
            "Locality::Remote suppresses R238 loopback"
        );
        assert!(replies.is_empty());
    }

    #[test]
    fn local_query_returns_no_replies_when_pattern_mismatches() {
        // A loopback whose literal does not match any registered
        // queryable pattern is a silent no-op — the registry yields
        // nothing rather than failing. Mirrors pubsub's
        // local_publish_returns_zero_when_pattern_mismatches.
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register("home/temp", move |_q, _responder| {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        let query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        reg.local_query(
            1,
            "home/humid",
            &query,
            /*target=*/ None,
            QosLevel::DEFAULT,
            &mut replies,
        );

        assert_eq!(invocations.load(Ordering::SeqCst), 0);
        assert!(replies.is_empty());
    }

    // ── queryable.complete / QueryTarget completeness filter ──
    // zenoh session.rs:2430 `(queryable.complete || target != AllComplete)`.

    #[test]
    fn local_query_allcomplete_target_fires_only_complete_queryable() {
        // Two queryables on the SAME keyexpr — one COMPLETE, one not. An
        // `AllComplete`-targeted loopback query reaches ONLY the complete one;
        // `All` / BestMatching(None) reach BOTH. The `All`/`None` arms are the
        // anti-vacuity twin: they prove the `AllComplete` skip was CONDITIONAL
        // on the target, not an unconditional drop of the incomplete queryable.
        use crate::locality::Locality;
        let mut reg = QueryableRegistry::new();
        let complete_hits = Arc::new(AtomicUsize::new(0));
        let incomplete_hits = Arc::new(AtomicUsize::new(0));

        let c = complete_hits.clone();
        reg.register_sink(
            "home/temp",
            Locality::Any,
            /*complete=*/ true,
            BoxedQuerySink::new(move |_q, responder| {
                c.fetch_add(1, Ordering::SeqCst);
                let _ = responder.send(AnswerParts::put(b"complete"));
            }),
        )
        .unwrap();
        let ic = incomplete_hits.clone();
        reg.register("home/temp", move |_q, responder| {
            ic.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"incomplete"));
        })
        .expect("no quota is stated on this table");

        let query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();

        // AllComplete: only the complete queryable fires.
        let mut replies = KeptReplies::new();
        reg.local_query(
            1,
            "home/temp",
            &query,
            Some(QueryTarget::AllComplete),
            QosLevel::DEFAULT,
            &mut replies,
        );
        assert_eq!(
            complete_hits.load(Ordering::SeqCst),
            1,
            "AllComplete fires the complete queryable"
        );
        assert_eq!(
            incomplete_hits.load(Ordering::SeqCst),
            0,
            "AllComplete SKIPS the incomplete queryable"
        );
        assert_eq!(replies.len(), 1, "one reply, from the complete queryable");

        // All: both fire (proves the AllComplete skip was target-conditional).
        let mut replies_all = KeptReplies::new();
        reg.local_query(
            2,
            "home/temp",
            &query,
            Some(QueryTarget::All),
            QosLevel::DEFAULT,
            &mut replies_all,
        );
        assert_eq!(complete_hits.load(Ordering::SeqCst), 2);
        assert_eq!(
            incomplete_hits.load(Ordering::SeqCst),
            1,
            "All reaches BOTH — the incomplete queryable is not unconditionally dropped"
        );
        assert_eq!(replies_all.len(), 2);

        // BestMatching (absent target = None): both fire on the local path,
        // matching zenoh (only AllComplete filters by completeness locally).
        let mut replies_bm = KeptReplies::new();
        reg.local_query(
            3,
            "home/temp",
            &query,
            None,
            QosLevel::DEFAULT,
            &mut replies_bm,
        );
        assert_eq!(complete_hits.load(Ordering::SeqCst), 3);
        assert_eq!(
            incomplete_hits.load(Ordering::SeqCst),
            2,
            "None/BestMatching reaches both locally"
        );
        assert_eq!(replies_bm.len(), 2);
    }

    /// A peer's queryable interest is answered with the queryables its face may be told of: one
    /// restricted to another link is left out of the answer.
    #[cfg(all(
        feature = "shared-application-half",
        feature = "alloc",
        feature = "declare-queryable",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    #[test]
    fn a_queryable_interest_is_answered_with_the_queryables_its_face_may_be_told_of() {
        use crate::link_restriction::{LinkRestriction, LinkSlot};
        use crate::locality::Locality;
        let mut reg = QueryableRegistry::new();
        reg.register("q/a", |_q, _responder| {})
            .expect("no quota is stated on this table");
        reg.register_sink_linked(
            "q/b",
            Locality::Any,
            RowLinks::of(LinkRestriction::only([2]).expect("one slot")),
            /*complete=*/ false,
            BoxedQuerySink::new(|_q, _responder| {}),
        )
        .unwrap();
        // The count the answer returns is what is read; what it sends is the observer's tests'.
        struct Unread;
        impl crate::response_sink::DeclareReplySink for Unread {
            #[cfg(feature = "liveliness-token")]
            fn send_declare_token_reply(
                &self,
                _token_id: u64,
                _keyexpr: &str,
                _interest_id: u64,
            ) -> crate::response_sink::ReplySent {
                Ok(())
            }
            fn send_declare_final_reply(
                &self,
                _interest_id: u64,
            ) -> crate::response_sink::ReplySent {
                Ok(())
            }
            #[cfg(feature = "declare-subscriber")]
            fn send_declare_subscriber_reply(
                &self,
                _id: u64,
                _keyexpr: &str,
                _interest_id: u64,
            ) -> crate::response_sink::ReplySent {
                Ok(())
            }
            #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
            fn send_undeclare_subscriber_reply(
                &self,
                _subscriber_id: u64,
            ) -> crate::response_sink::ReplySent {
                Ok(())
            }
        }
        let near = FaceLink::of(LinkSlot::new(1));
        let far = FaceLink::of(LinkSlot::new(2));
        assert_eq!(
            reg.answer_queryable_interest(1, None, false, near, &Unread),
            1
        );
        assert_eq!(
            reg.answer_queryable_interest(1, None, false, far, &Unread),
            2
        );
    }

    /// A peer's query reaches a queryable restricted to some links only through a face whose link
    /// the restriction names, and the session's own query reaches it whatever its links.
    #[cfg(feature = "shared-application-half")]
    #[test]
    fn a_peers_query_reaches_a_restricted_queryable_only_through_a_named_face() {
        use crate::link_restriction::{LinkRestriction, LinkSlot};
        use crate::locality::Locality;
        use crate::request_build::build_request_query_with_target;
        let mut reg = QueryableRegistry::new();
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        reg.register_sink_linked(
            "metrics/cpu",
            Locality::Any,
            RowLinks::of(LinkRestriction::only([2]).expect("one slot")),
            /*complete=*/ true,
            BoxedQuerySink::new(move |_q, responder| {
                h.fetch_add(1, Ordering::SeqCst);
                let _ = responder.send(AnswerParts::put(b"far"));
            }),
        )
        .unwrap();
        let mut ask = |peer: &mut QueryPeer| {
            let mut replies = KeptReplies::new();
            peer.dispatch_request(
                &mut reg,
                &build_request_query_with_target(
                    1,
                    crate::wire_key::WireKey::literal("metrics/cpu").expect("a literal key"),
                    QueryTarget::AllComplete,
                )
                .unwrap(),
                &HashMap::new(),
                &mut replies,
            )
            .matched
        };
        let mut peer = QueryPeer::default();
        assert_eq!(ask(&mut peer), 0, "a face with no link named");
        peer.set_face_link(FaceLink::of(LinkSlot::new(1)));
        assert_eq!(ask(&mut peer), 0, "a link the set does not name");
        peer.set_face_link(FaceLink::of(LinkSlot::new(2)));
        assert_eq!(ask(&mut peer), 1, "the link the set names");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(peer.face_link(), FaceLink::of(LinkSlot::new(2)));
        let own = reg.fire_matching_queryables(
            "metrics/cpu",
            crate::keyexpr_match::KeyFacts::of("metrics/cpu"),
            HeardFrom::Session,
            None,
            |_, _| {},
        );
        assert_eq!(own, 1, "the session's own query comes through no link");
    }

    #[test]
    fn dispatch_request_reads_allcomplete_target_from_the_wire() {
        // The wire path: `dispatch_request` lifts the target off the Request's
        // `ext_target` via `read_request_target`. A Request built with
        // `AllComplete` reaches only the complete queryable; a plain Request
        // (no target ext = BestMatching) reaches both — the anti-vacuity twin
        // proving the extension is actually read, not ignored.
        use crate::locality::Locality;
        use crate::request_build::build_request_query_with_target;
        let mut reg = QueryableRegistry::new();
        let complete_hits = Arc::new(AtomicUsize::new(0));
        let incomplete_hits = Arc::new(AtomicUsize::new(0));

        let c = complete_hits.clone();
        reg.register_sink(
            "metrics/cpu",
            Locality::Any,
            /*complete=*/ true,
            BoxedQuerySink::new(move |_q, responder| {
                c.fetch_add(1, Ordering::SeqCst);
                let _ = responder.send(AnswerParts::put(b"complete"));
            }),
        )
        .unwrap();
        let ic = incomplete_hits.clone();
        reg.register("metrics/cpu", move |_q, responder| {
            ic.fetch_add(1, Ordering::SeqCst);
            let _ = responder.send(AnswerParts::put(b"incomplete"));
        })
        .expect("no quota is stated on this table");

        // AllComplete ext on the wire -> only the complete queryable matches.
        let mut replies = KeptReplies::new();
        let matched = QueryPeer::default().dispatch_request(
            &mut reg,
            &build_request_query_with_target(
                1,
                crate::wire_key::WireKey::literal("metrics/cpu").expect("a literal key"),
                QueryTarget::AllComplete,
            )
            .unwrap(),
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(
            matched.matched, 1,
            "an AllComplete wire query matches only the complete queryable"
        );
        assert!(
            matched.dispatched,
            "a resolvable Query body reached the table, so a Final is owed"
        );
        assert_eq!(complete_hits.load(Ordering::SeqCst), 1);
        assert_eq!(incomplete_hits.load(Ordering::SeqCst), 0);
        assert_eq!(replies.len(), 1);

        // Plain Request (no target ext = BestMatching) -> both match.
        let mut replies_plain = KeptReplies::new();
        let matched_plain = QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(2, 0, Some("metrics/cpu")),
            &HashMap::new(),
            &mut replies_plain,
        );
        assert_eq!(
            matched_plain.matched, 2,
            "an absent target reaches both — the ext_target read is load-bearing"
        );
        assert_eq!(incomplete_hits.load(Ordering::SeqCst), 1);
        assert_eq!(replies_plain.len(), 2);
    }

    /// Decision D12: the zid the session says its link's key proved reaches every matched
    /// queryable as [`QueryRef::requester`], and a session that says none is asked by nobody
    /// shown; the registry carries it for the next dispatch and holds nothing else of it.
    #[test]
    fn a_queryable_is_told_who_the_links_key_proved_asks() {
        let seen: Arc<Mutex<Vec<Option<[u8; 16]>>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = Arc::clone(&seen);
        let mut reg = QueryableRegistry::new();
        reg.register("metrics/cpu", move |q, responder| {
            seen_cb.lock().unwrap().push(q.requester);
            let _ = responder.send(AnswerParts::put(b"put"));
        })
        .expect("no quota is stated on this table");
        let ask = |peer: &mut QueryPeer,
                   reg: &mut QueryableRegistry<_>,
                   rid: crate::wire_id::RequestId| {
            let mut replies = KeptReplies::new();
            peer.dispatch_request(
                reg,
                &request_query(rid, 0, Some("metrics/cpu")),
                &HashMap::new(),
                &mut replies,
            );
        };

        let mut peer = QueryPeer::default();
        ask(&mut peer, &mut reg, 1);
        peer.set_requester(Some([0x1f; 16]));
        ask(&mut peer, &mut reg, 2);
        peer.set_requester(None);
        ask(&mut peer, &mut reg, 3);
        assert_eq!(
            *seen.lock().unwrap(),
            [None, Some([0x1f; 16]), None],
            "a query is asked by whom the link proved when it proved one, and by nobody shown else"
        );
    }

    /// A sink typed by the responder, and no `QuerySink`, is dispatched by the wire
    /// path as a boxed closure is: shown the query and who the link proved, and answering through
    /// the session's responder.
    #[test]
    fn a_sink_typed_by_the_responder_is_dispatched_by_the_wire_path() {
        type Seen = Arc<Mutex<Vec<(Option<[u8; 16]>, alloc::string::String)>>>;
        struct Typed(Seen);
        impl<O: ReplyOut> crate::query_sink::QuerySinkOf<O> for Typed {
            fn handle_typed(&mut self, query: &QueryRef<'_>, out: &mut O) {
                self.0
                    .lock()
                    .unwrap()
                    .push((query.requester, query.keyexpr.to_string()));
                let _ = out.send(AnswerParts::put(b"typed"));
            }
        }
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let mut reg: QueryableRegistry<Typed> = QueryableRegistry::with_sink_backing();
        reg.register_sink(
            "metrics/cpu",
            crate::locality::Locality::Any,
            false,
            Typed(Arc::clone(&seen)),
        )
        .expect("the table has room");
        let mut peer = QueryPeer::default();
        peer.set_requester(Some([0x2e; 16]));
        let mut replies = KeptReplies::new();
        let outcome = peer.dispatch_request(
            &mut reg,
            &request_query(4, 0, Some("metrics/cpu")),
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(outcome.matched, 1);
        assert_eq!(replies.len(), 1, "the reply went out through the responder");
        assert_eq!(
            *seen.lock().unwrap(),
            [(Some([0x2e; 16]), "metrics/cpu".to_string())]
        );
    }

    /// R2594 — every reply INHERITS the QoS its query arrived with, on every
    /// reply arm, and not a constant.
    ///
    /// This is the half the foreign differential
    /// (`reply_qos_zenohd_differential.rs`) cannot supply: a stock `z_get` has
    /// no flag to vary its QoS, so that file only proves a default query gets
    /// a stock queryable's answer, which a wz stamping `Block` on every reply
    /// would also pass. Here two queries differ in EVERY field of the byte —
    /// band, congestion and express — so a constant satisfies at most one, and
    /// an implementation that dropped any one field fails the other. The plain
    /// Request is the anti-vacuity leg: no ext in, no ext out, byte-identical
    /// to the envelope before this change.
    #[test]
    fn every_reply_inherits_the_qos_its_request_arrived_with() {
        use crate::declare_ext_qos::read_response_qos;
        use crate::qos::{CongestionControl, Priority};
        use crate::request_build::RequestQueryBuilder;

        let seen: Arc<Mutex<Vec<QosLevel>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = Arc::clone(&seen);
        let mut reg = QueryableRegistry::new();
        reg.register("metrics/cpu", move |q, responder| {
            seen_cb.lock().unwrap().push(q.qos);
            let _ = responder.send(AnswerParts::put(b"put"));
            let _ = responder.send(AnswerParts::del());
            let _ = responder.send_err(ErrParts::new(None, None, b"err"));
        })
        .expect("no quota is stated on this table");
        let arms = 2 + usize::from(cfg!(feature = "query-reply-err"));

        let block_data = QosLevel::from_parts(Priority::Data, CongestionControl::Block, false);
        let express_rt = QosLevel::from_parts(Priority::RealTime, CongestionControl::Drop, true);
        assert_ne!(block_data.raw, express_rt.raw);
        for (rid, qos) in [(1, block_data), (2, express_rt)] {
            let request = RequestQueryBuilder::new(
                rid,
                crate::wire_key::WireKey::literal("metrics/cpu").expect("a literal key"),
            )
            .request_qos(qos.raw)
            .build()
            .unwrap();
            let mut replies = KeptReplies::new();
            QueryPeer::default().dispatch_request(
                &mut reg,
                &request,
                &HashMap::new(),
                &mut replies,
            );
            assert_eq!(replies.len(), arms, "every reply arm staged one reply");
            for reply in replies {
                let response = reply.into_response().unwrap();
                assert_eq!(
                    read_response_qos(&response),
                    qos,
                    "the Response envelope carries the QoS its query arrived with"
                );
            }
        }
        assert_eq!(
            *seen.lock().unwrap(),
            vec![block_data, express_rt],
            "the handler's view reports the query's QoS"
        );

        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(
            &mut reg,
            &request_query(3, 0, Some("metrics/cpu")),
            &HashMap::new(),
            &mut replies,
        );
        assert_eq!(replies.len(), arms);
        for reply in replies {
            let response = reply.into_response().unwrap();
            assert!(
                response.extensions.is_none(),
                "a Request without ext_qos is DEFAULT, and DEFAULT is omitted"
            );
            assert_eq!(response.header & 0x80, 0, "no envelope Z bit");
        }

        // The loopback leg inherits the requester's QoS the same way.
        let mut replies = KeptReplies::new();
        let query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        reg.local_query(4, "metrics/cpu", &query, None, express_rt, &mut replies);
        assert_eq!(replies.len(), arms);
        for reply in replies {
            assert_eq!(
                read_response_qos(&reply.into_response().unwrap()),
                express_rt
            );
        }
    }

    #[test]
    fn dispatch_request_still_treats_inbound_as_remote_after_r238_split() {
        // R238 invariance check: extracting the fan-out body into
        // fire_matching_queryables MUST NOT change dispatch_request's
        // wire-arrived semantics. A Locality::SessionLocal queryable
        // continues to be suppressed when the Request arrives via the
        // wire path (the pre-R238 surface contract every existing
        // integration test depends on). The new local_query API is
        // the only entry point that flips the is_remote flag.
        use crate::locality::Locality;
        let mut reg = QueryableRegistry::new();
        let invocations = Arc::new(AtomicUsize::new(0));
        let counter = invocations.clone();
        reg.register_with_locality(
            "home/temp",
            Locality::SessionLocal,
            move |_q, _responder| {
                counter.fetch_add(1, Ordering::SeqCst);
            },
        )
        .expect("no quota is stated on this table");

        let req = request_query(1, 0, Some("home/temp"));
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        assert_eq!(
            invocations.load(Ordering::SeqCst),
            0,
            "dispatch_request preserves the remote-origin filter \
             (Locality::SessionLocal stays suppressed on wire arrival)"
        );
    }

    /// R311gb (Track 2) — the no-heap fire entry `dispatch_borrowed` has
    /// behaviour the wire path does NOT exercise: the wire
    /// `fire_matching_queryables` builds a fresh `QueryResponder` per
    /// matched queryable, whereas `dispatch_borrowed` shares ONE
    /// caller-supplied `&mut dyn ReplyOut` across every match (the MCU
    /// consumer owns its reply sink's lifecycle). This proves both
    /// matched queryables fire through the single shared reply_out.
    #[test]
    fn dispatch_borrowed_shares_one_reply_out_across_matched_queryables() {
        let mut reg = QueryableRegistry::new();
        reg.register("a/**", |_q, r: &mut dyn ReplyOut| {
            let _ = r.send(AnswerParts::put(b"from-wild"));
        })
        .expect("no quota is stated on this table");
        reg.register("a/b", |_q, r: &mut dyn ReplyOut| {
            let _ = r.send(AnswerParts::put(b"from-exact"));
        })
        .expect("no quota is stated on this table");

        let mut replies = KeptReplies::new();
        let mut responder = QueryResponder {
            rid: 7,
            keyexpr_literal: "a/b".into(),
            keyexpr_facts: crate::keyexpr_match::KeyFacts::of("a/b"),
            replies: &mut replies,
            responder: crate::query_sink::HeldResponder::default(),
            accept: ReplyKeyExpr::MatchingQuery,
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            reply_clock: None,
        };
        let fired = reg.dispatch_borrowed(
            &QueryRef::new(7, "a/b", QosLevel::DEFAULT),
            &mut responder,
            /* is_remote = */ true,
            /*target=*/ None,
        );
        assert_eq!(
            fired, 2,
            "both matching queryables fire via the no-heap entry"
        );
        assert_eq!(
            replies.len(),
            2,
            "the single shared reply_out accumulates both replies"
        );
    }

    /// A `Request(Query)` carrying a VALUE ext (id 0x03 ENC_ZBUF) whose body is
    /// pico `_z_value_encode`'s inner content (`encoding || payload`), per the
    /// `crate::query_value_ext` module docs.
    ///
    /// Hand-composed rather than routed through the SSOT encoder: both
    /// `query_value_ext` (lib.rs, gated `all(alloc, query-value)`) and
    /// `RequestQueryBuilder::query_value` sit behind the atom's own gate, so the
    /// feature-off build cannot name either. `request_query_with_source_info` in
    /// `mod request_decode_isolation_tests` needs no such mirror: its
    /// `source_info_ext` encoder is shared with pubsub-source-info and stays
    /// reachable with the query atom off. Mirrors the ext-composition shape of
    /// the sibling `request_query_with_attachment` above.
    ///
    /// The twin below pins this fixture against vacuity: with `query-value` off
    /// `extract_query_value` returns `None` WITHOUT inspecting the chain, so a
    /// malformed ext would satisfy the feature-off assertion just as well as a
    /// real one — and would keep satisfying it if the gate were later deleted.
    fn request_query_with_value(
        rid: crate::wire_id::RequestId,
        suffix: Option<&str>,
        payload: &[u8],
        encoding: &crate::sample::EncodingHint,
    ) -> RequestOwned {
        let suffix_len = suffix.map(|s| s.len() as u64);
        let keyexpr = Wireexpr {
            body: wz_codecs::lent::WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: suffix_len.into(),
                suffix: suffix
                    .map(|s| sce_forge_runtime::codec::Text::try_from(s).unwrap())
                    .into(),
            }),
        };
        // Per `crate::query_value_ext`: the ext body is pico `_z_value_encode`'s
        // inner content — `encoding_encode || payload` — with the surrounding
        // `ExtZbuf` `value_len` supplying pico's leading `zsize(total_len)`.
        let mut body = encoding
            .to_codec()
            .expect("a fixture's schema is within its bound")
            .encode_to_vec();
        body.extend_from_slice(payload);
        let mut ext = ExtEntry::default();
        ext.set_ext_id(0x03); // QUERY_VALUE_EXT_ID
        ext.set_enc(2); // ENC_ZBUF
        ext.body = ExtEntryVariant::CodecZenohExtZbuf(ExtZbuf {
            value_len: body.len() as u64,
            value: sce_forge_runtime::codec::Bytes::try_from(&body[..]).unwrap(),
        });
        let mut query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        query.header |= 0x80;
        query.extensions = Some(
            crate::held_list::lawful(crate::held_list::one_entry(
                crate::ext_view::query_ext_from_generic(
                    ext.try_into_owned_in::<crate::wire::WireStorage>().unwrap(),
                )
                .expect("a test's entry is an entry of the Query's chain"),
            ))
            .expect("a chain of one entry follows its law"),
        )
        .into();
        let mut request = Request {
            header: 0x1c,
            rid,
            keyexpr,
            extensions: Default::default(),
            body: RequestVariant::CodecZenohQuery(Query::default()),
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        request.body = RequestOwnedVariant::CodecZenohQuery(query);
        request
    }

    /// Anti-vacuity twin of `inbound_query_value_is_dropped_when_query_value_off`:
    /// proves `request_query_with_value` composes a REAL, decodable VALUE ext by
    /// showing the ON build surfaces it. Without this, the feature-off assertion
    /// would pass on a malformed fixture and gate nothing.
    ///
    /// Distinct from `query_value_surfaces_on_the_query_record_through_dispatch`, which
    /// drives the TX builder: that one cannot pin this fixture, because the
    /// builder is exactly what the feature-off build cannot call.
    ///
    /// SCOPE, because the first draft of this comment overstated it: the twin
    /// pins the ext ID and the body layout (`encoding || payload`) — mutating
    /// either makes it fail. It does NOT pin the header `enc` bits or
    /// `value_len`: `decode_query_value_ext` matches the in-memory
    /// `ExtEntryOwnedVariant::CodecZenohExtZbuf` and reads `value.as_slice()`,
    /// so a fixture built as an owned struct is never serialized and no wire
    /// header is exercised. Those two properties are pinned instead by
    /// `query_value_ext::tests::encode_query_value_ext_wraps_in_enc_zbuf_envelope`,
    /// against the SSOT rather than against this fixture.
    ///
    /// Hosted: Layer C1's `cargo test --workspace` unifies `query-value` ON
    /// (wz-runtime-tokio's default forward + wz-integration-tests' dev-dep,
    /// resolver = "2"), so this twin runs there — verified by listing C1's
    /// tests, not by reading the lane. R311y316's first draft claimed the
    /// opposite ("LOCAL-ONLY … only Layer C1be"), inventing a coverage hole
    /// that does not exist; review caught it.
    #[cfg(feature = "query-value")]
    #[test]
    fn hand_composed_value_ext_fixture_surfaces_when_query_value_on() {
        let mut reg = QueryableRegistry::new();
        let seen = Arc::new(AtomicUsize::new(0));
        let s = seen.clone();
        reg.register("home/temp", move |event, _responder| {
            if event.payload == Some(&b"fixture-value"[..]) {
                s.fetch_add(1, Ordering::SeqCst);
            }
        })
        .expect("no quota is stated on this table");

        let encoding = crate::sample::EncodingHint {
            packed_id: 0x0B,
            schema: Some(b"json".to_vec()),
        };
        let req = request_query_with_value(15, Some("home/temp"), b"fixture-value", &encoding);
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        assert_eq!(
            seen.load(Ordering::SeqCst),
            1,
            "the fixture IS a decodable VALUE ext — so the feature-off twin is not vacuous"
        );
    }

    /// R311y329 — the anti-vacuity twin `query-attachment`'s drop proof lacked,
    /// found by review while grading that atom (its sibling `query-value` has
    /// carried one since R311y316; `query-source-info`'s reason names the rule).
    ///
    /// THE EXPOSURE: `request_decode_isolation_tests::request_query_with_attachment`
    /// hand-writes `set_ext_id(0x05)` with `// ATTACHMENT_EXT_ID_QUERY` as a
    /// COMMENT, because that module's own `not(query-attachment)` gate cfg's
    /// `crate::attachment` out — `pub mod attachment` is
    /// `#[cfg(all(alloc, attachment-bytes))]` (lib.rs:737) and
    /// `query-attachment = ["attachment-bytes"]`, so the SSOT is unreachable
    /// from the very build that must not decode. Nothing binds that literal to
    /// the constant it names. Move the constant and the fixture stops composing
    /// a decodable attachment ext, while its drop proof keeps PASSING:
    /// `extract_query_attachment`'s OFF arm returns `None` WITHOUT inspecting
    /// the chain (`:201-205`), so a malformed ext satisfies it exactly as well
    /// as a real one — and would keep satisfying it if the gate were deleted.
    /// That is verbatim the vacuity `query-value`'s twin exists to kill.
    ///
    /// SCOPE, stated because this file's precedent is a comment that overstated
    /// its own twin: this pins the two literals the fixture hardcodes (ext id +
    /// the ENC_ZBUF/ExtZbuf envelope) against the SSOT encoder. It does NOT
    /// re-verify the fixture's Request/Query framing, and it cannot follow an
    /// edit to the fixture itself — the two modules' gates are mutually
    /// exclusive on `query-attachment`, so no shared fixture is possible and a
    /// replica is the only available shape. The drift it does kill is the one
    /// that is silent; a fixture edit is visible in review.
    #[cfg(feature = "query-attachment")]
    #[test]
    fn hand_composed_attachment_ext_fixture_matches_the_ssot_encoder() {
        let payload = b"fixture-attachment";
        // The isolation fixture's literals, verbatim (query.rs:3408-3414).
        let mut ext = ExtEntry::default();
        ext.set_ext_id(0x05); // ATTACHMENT_EXT_ID_QUERY
        ext.set_enc(2); // ENC_ZBUF
        ext.body = ExtEntryVariant::CodecZenohExtZbuf(ExtZbuf {
            value_len: payload.len() as u64,
            value: sce_forge_runtime::codec::Bytes::try_from(&payload[..]).unwrap(),
        });
        let replica = ext.try_into_owned().expect("fixture literals own");
        let ssot = crate::attachment::encode_attachment_ext(
            crate::attachment::ATTACHMENT_EXT_ID_QUERY,
            payload,
        )
        .expect("SSOT encodes the attachment ext");
        assert_eq!(
            replica, ssot,
            "the isolation module hand-writes ext id 0x05 + the ENC_ZBUF envelope \
             because it cannot reach `crate::attachment`; if the SSOT moves, its \
             attachment drop proof goes SILENTLY vacuous rather than red",
        );
    }

    /// R311y316 — the feature-off drop proof `query-value` lacked. Its three
    /// projection-gated siblings each had one, all three in
    /// `mod request_decode_isolation_tests` BELOW (not in this module):
    /// `inbound_query_source_info_is_dropped_when_query_source_info_off`,
    /// `inbound_query_attachment_is_dropped_when_query_attachment_off`,
    /// `inbound_query_parameters_are_dropped_when_query_selector_parameters_off`.
    /// This atom was tagged COMPLETE on a code read alone, with
    /// `extract_query_value`'s `not(query-value)` arm the only feature-off site
    /// in the tree.
    ///
    /// Home is `mod tests`, NOT the isolation module, and deliberately: neither
    /// gate mentions `query-value`, so either would run this — but this module's
    /// gate keeps `query-attachment` / `query-selector-parameters` /
    /// `query-source-info` ON, so the value ext is proven dropped while the ext
    /// chain is genuinely walked for sibling exts. The isolation module's
    /// `not(query-attachment), not(query-selector-parameters)` profile is the
    /// narrower build.
    ///
    /// Verified by running each lane's exact feature set: hosted Layer C1e's
    /// first invocation and local Layer C1as both compose this module's gate
    /// with `query-value` absent.
    ///
    /// Falsified, not merely observed green: deleting `extract_query_value`'s
    /// `not(query-value)` short-circuit (and ungating `query_value_ext`, which
    /// the deletion requires) makes this assertion fail.
    #[cfg(not(feature = "query-value"))]
    #[test]
    fn inbound_query_value_is_dropped_when_query_value_off() {
        let mut reg = QueryableRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let present = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let p = present.clone();
        reg.register("home/temp", move |event, _responder| {
            f.fetch_add(1, Ordering::SeqCst);
            if event.payload.is_some() || event.encoding.is_some() {
                p.fetch_add(1, Ordering::SeqCst);
            }
        })
        .expect("no quota is stated on this table");

        let encoding = crate::sample::EncodingHint {
            packed_id: 0x0B,
            schema: Some(b"json".to_vec()),
        };
        let req = request_query_with_value(15, Some("home/temp"), b"fixture-value", &encoding);
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "queryable still fires — only the value fields are dropped"
        );
        assert_eq!(
            present.load(Ordering::SeqCst),
            0,
            "wire VALUE must NOT reach QueryRef when query-value is off"
        );
    }
}

// ── receive-side query metadata field-drop NEG ──
//
// The main `mod tests` gate requires query-attachment + query-selector-
// parameters ON, so it can only host the POS arm of those two receive-
// side projection gates (`dispatch_request` → `extract_query_attachment`
// for the attachment ext, and the `parameters_view` cfg-pair for the
// selector parameters). This module pins the OFF arm: in a build with
// `query-queryable` ON (so the registry + `dispatch_request` compile,
// codec-request implied) but query-attachment / query-selector-
// parameters OFF, an inbound `Request(Query)` that carries the
// attachment ext / a parameters slice must surface `None` through the
// `QueryRef` fields — the codec `Query.extensions` / `Query.parameters`
// fields are ungated (struct stability), so an un-gating regression
// would leak them into the handler on a build that never opted in.
// Companion of the reply (`reply::decode_isolation_tests`) and pubsub
// (`pubsub::*decode_isolation_tests`) receive-side guards. The run-ci
// C1e lane gains a second invocation (`--features query-queryable`,
// metadata OFF) that builds exactly this profile, so these RUN there;
// the maximal C1e/C1h queryable lanes keep the markers ON (cfg'ing the
// module out).
#[cfg(test)]
#[cfg(all(
    feature = "storage-profile",
    feature = "query-queryable",
    not(feature = "query-attachment"),
    not(feature = "query-selector-parameters"),
))]
mod request_decode_isolation_tests {
    use super::*;
    use crate::reply_pass::KeptReplies;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use hashbrown::HashMap;
    use sce_forge_runtime::codec::{Bounded, FrameSlice, FrameText, Maybe};
    use std::sync::Arc;
    use std::sync::Mutex;
    use wz_codecs::lent::{
        ExtEntry, ExtEntryVariant, ExtZbuf, Query, Request, RequestVariant, Wireexpr,
        WireexprLocal, WireexprVariant,
    };

    fn literal_keyexpr(suffix: &str) -> Wireexpr<'_> {
        Wireexpr {
            body: WireexprVariant::WireexprLocal(WireexprLocal {
                id: 0,
                suffix_len: Maybe::some(suffix.len() as u64),
                suffix: Maybe::some(Bounded::new(FrameText::new(suffix)).unwrap()),
            }),
        }
    }

    /// A `Request(Query)` carrying an attachment ext (ext_id 0x05,
    /// ENC_ZBUF). The codec `Query.extensions` field is ungated, so this
    /// is constructible with `query-attachment` off — that feature gates
    /// only `extract_query_attachment`'s projection.
    fn request_query_with_attachment(
        rid: crate::wire_id::RequestId,
        suffix: &str,
        attachment: &[u8],
    ) -> RequestOwned {
        let mut ext = ExtEntry::default();
        ext.set_ext_id(0x05); // ATTACHMENT_EXT_ID_QUERY
        ext.set_enc(2); // ENC_ZBUF
        ext.body = ExtEntryVariant::CodecZenohExtZbuf(ExtZbuf {
            value_len: attachment.len() as u64,
            value: Bounded::new(FrameSlice::new(attachment)).unwrap(),
        });
        let mut query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        query.header |= 0x80;
        query.extensions = Maybe::some(
            crate::held_list::lawful(crate::held_list::one_entry(
                crate::ext_view::query_ext_from_generic(
                    ext.try_into_owned_in::<crate::wire::WireStorage>().unwrap(),
                )
                .expect("a test's entry is an entry of the Query's chain"),
            ))
            .expect("a chain of one entry follows its law"),
        );
        let mut request = Request {
            header: 0x1c,
            rid,
            keyexpr: literal_keyexpr(suffix),
            extensions: Maybe::none(),
            body: RequestVariant::CodecZenohQuery(Query::default()),
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        request.body = RequestOwnedVariant::CodecZenohQuery(query);
        request
    }

    /// A `Request(Query)` carrying a selector `parameters` slice
    /// (header flag 0x40 + parameters_len + parameters). Ungated codec
    /// field; `query-selector-parameters` gates only the `parameters_view`
    /// projection in `fire_matching_queryables`.
    fn request_query_with_parameters(
        rid: crate::wire_id::RequestId,
        suffix: &str,
        params: &[u8],
    ) -> RequestOwned {
        let query = Query {
            header: 0x40,
            parameters_len: Maybe::some(params.len() as u64),
            parameters: Maybe::some(Bounded::new(FrameSlice::new(params)).unwrap()),
            ..Query::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        let mut request = Request {
            header: 0x1c,
            rid,
            keyexpr: literal_keyexpr(suffix),
            extensions: Maybe::none(),
            body: RequestVariant::CodecZenohQuery(Query::default()),
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        request.body = RequestOwnedVariant::CodecZenohQuery(query);
        request
    }

    #[test]
    fn inbound_query_attachment_is_dropped_when_query_attachment_off() {
        let mut reg = QueryableRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let attachment = Arc::new(Mutex::new(Some(b"dirty".to_vec())));
        let f = fired.clone();
        let a = attachment.clone();
        reg.register("home/temp", move |event, _responder| {
            f.fetch_add(1, Ordering::SeqCst);
            *a.lock().unwrap() = event.attachment.map(<[u8]>::to_vec);
        })
        .expect("no quota is stated on this table");

        let req = request_query_with_attachment(11, "home/temp", b"hello-att");
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "queryable still fires — only the metadata field is dropped"
        );
        assert_eq!(
            *attachment.lock().unwrap(),
            None,
            "wire attachment must NOT reach QueryRef when query-attachment is off"
        );
    }

    #[test]
    fn inbound_query_parameters_are_dropped_when_query_selector_parameters_off() {
        let mut reg = QueryableRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let parameters = Arc::new(Mutex::new(Some(b"dirty".to_vec())));
        let f = fired.clone();
        let p = parameters.clone();
        reg.register("home/temp", move |event, _responder| {
            f.fetch_add(1, Ordering::SeqCst);
            *p.lock().unwrap() = event.parameters.map(<[u8]>::to_vec);
        })
        .expect("no quota is stated on this table");

        let req = request_query_with_parameters(12, "home/temp", b"key=value");
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "queryable still fires — only the metadata field is dropped"
        );
        assert_eq!(
            *parameters.lock().unwrap(),
            None,
            "wire parameters must NOT reach QueryRef when query-selector-parameters is off"
        );
    }

    /// A `Request(Query)` carrying a source-info ext (id 0x01 ENC_ZBUF).
    /// Constructible with `query-source-info` off — the feature gates
    /// only `extract_query_source_info`'s projection.
    #[cfg(not(feature = "query-source-info"))]
    fn request_query_with_source_info(
        rid: crate::wire_id::RequestId,
        suffix: &str,
        zid: &[u8],
    ) -> RequestOwned {
        let payload = crate::source_info_ext::encode_source_info_ext_body(zid, 7, 42)
            .expect("a zid of 1 to 16 bytes");
        let mut ext = ExtEntry::default();
        ext.set_ext_id(0x01); // SOURCE_INFO_EXT_ID
        ext.set_enc(2); // ENC_ZBUF
        ext.body = ExtEntryVariant::CodecZenohExtZbuf(ExtZbuf {
            value_len: payload.len() as u64,
            value: Bounded::new(FrameSlice::new(&payload[..])).unwrap(),
        });
        let mut query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        query.header |= 0x80;
        query.extensions = Maybe::some(
            crate::held_list::lawful(crate::held_list::one_entry(
                crate::ext_view::query_ext_from_generic(
                    ext.try_into_owned_in::<crate::wire::WireStorage>().unwrap(),
                )
                .expect("a test's entry is an entry of the Query's chain"),
            ))
            .expect("a chain of one entry follows its law"),
        );
        let mut request = Request {
            header: 0x1c,
            rid,
            keyexpr: literal_keyexpr(suffix),
            extensions: Maybe::none(),
            body: RequestVariant::CodecZenohQuery(Query::default()),
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        request.body = RequestOwnedVariant::CodecZenohQuery(query);
        request
    }

    #[cfg(not(feature = "query-source-info"))]
    #[test]
    fn inbound_query_source_info_is_dropped_when_query_source_info_off() {
        let mut reg = QueryableRegistry::new();
        let fired = Arc::new(AtomicUsize::new(0));
        let present = Arc::new(AtomicUsize::new(0));
        let f = fired.clone();
        let p = present.clone();
        reg.register("home/temp", move |event, _responder| {
            f.fetch_add(1, Ordering::SeqCst);
            if event.source_info.is_some() {
                p.fetch_add(1, Ordering::SeqCst);
            }
        })
        .expect("no quota is stated on this table");

        let req = request_query_with_source_info(14, "home/temp", &[0xAA, 0xBB, 0xCC, 0xDD]);
        let mut replies = KeptReplies::new();
        QueryPeer::default().dispatch_request(&mut reg, &req, &HashMap::new(), &mut replies);

        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "queryable still fires — only the metadata field is dropped"
        );
        assert_eq!(
            present.load(Ordering::SeqCst),
            0,
            "wire source-info must NOT reach QueryRef when query-source-info is off"
        );
    }
}

// ── R311y797 — QueryableRegistry::has_local_matching ──────────────────
//
// A module of its own rather than a section of the main `mod tests`, and
// the gate is the reason: that module's gate is the FULL query union
// (query-attachment + query-selector-parameters + query-reply-err), which
// is Layer C1e's row. `has_local_matching` needs none of those — it needs
// the registry and a keyexpr matcher — so hosting these there would
// silently confine them to one lane and leave every other
// `query-queryable` build measuring nothing. Same reasoning the
// receive-side decode-isolation module above already applies in the other
// direction.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "query-queryable",
    feature = "storage-profile"
))]
mod local_matching_tests {
    use super::*;
    use crate::locality::Locality;

    /// A queryable Interest's answer whose link refuses a declaration ends there, with no `Final`,
    /// which would tell the peer that it was told every queryable that matches: one by queryable
    /// at the refused one, an AGGREGATE one at its declaration. The CONTROL is each answer on a
    /// link that takes it. Turned red by `answer_queryable_interest` writing past a refusal.
    #[cfg(all(
        feature = "declare-queryable",
        any(feature = "liveliness-token", feature = "declare-subscriber")
    ))]
    #[test]
    fn a_queryable_answer_refused_a_declaration_ends_without_its_final() {
        use crate::declare_reply_sink::Recorder;
        let mut reg = QueryableRegistry::new();
        for key in ["q/a", "q/b"] {
            reg.register(key, |_q, _responder| {})
                .expect("no quota is stated on this table");
        }
        let ask = |aggregate, link: &Recorder| {
            let declared =
                reg.answer_queryable_interest(1, None, aggregate, FaceLink::UNNAMED, link);
            (declared, link.take())
        };
        let (declared, whole) = ask(false, &Recorder::default());
        assert_eq!((declared, whole.len()), (2, 3), "CONTROL: {whole:?}");
        let (declared, gathered) = ask(true, &Recorder::default());
        assert_eq!((declared, gathered.len()), (1, 2), "CONTROL: {gathered:?}");

        let why = crate::send_wire_error::SendWireError::Expired;
        let (declared, told) = ask(false, &Recorder::refusing(&whole[1], why));
        assert_eq!((declared, &told[..]), (1, &whole[..1]));
        let (declared, told) = ask(true, &Recorder::refusing("queryable ", why));
        assert_eq!((declared, told.len()), (0, 0), "{told:?}");
    }

    /// The session-local half sees a queryable declared on THIS session.
    /// This is the fact `Querier::get_matching_status` was missing: the
    /// poll consulted the peer registry alone while `Session::query`
    /// already dispatched into this table on the loopback leg.
    #[test]
    fn has_local_matching_sees_a_session_local_queryable() {
        let mut reg = QueryableRegistry::new();
        reg.register("home/temp", |_q, _r| {})
            .expect("no quota is stated on this table");
        assert!(
            reg.has_local_matching("home/temp", /*require_complete=*/ false),
            "a queryable on this session answers this session's querier",
        );
        assert!(
            !reg.has_local_matching("garden/temp", false),
            "a non-intersecting keyexpr is not a match",
        );
    }

    /// A `Locality::Remote` queryable is NOT a local match — it declines
    /// the loopback origin, so `Queryable::matches` would not fire it
    /// either and a `true` here would predict a delivery that never
    /// happens. pico applies the same filter before counting
    /// (`_z_locality_allows_local(queryable->_allowed_origin)`,
    /// `vendor/zenoh-pico/src/net/filtering.c:146`); zenoh reads only the
    /// keyexpr, and this atom's `P=` is pico.
    /// A criterion that counts as zenoh's session does sees a queryable that answers peers
    /// alone, and still asks a complete one of a complete target. Red on
    /// `QuerierCriterion::matches_local` asking `has_local_queryable` whatever
    /// `local_any_origin` says, or on `any_local_queryable_any_origin` dropping the
    /// completeness gate.
    #[cfg(all(feature = "shared-application-half", feature = "storage-profile"))]
    #[test]
    fn a_criterion_of_any_origin_counts_a_queryable_that_answers_peers_alone() {
        use crate::declare::queryable::QuerierCriterion;
        let mut reg = QueryableRegistry::new();
        reg.register_with_locality("home/temp", Locality::Remote, |_q, _r| {})
            .expect("no quota is stated on this table");
        let pico = QuerierCriterion::new("home/temp", Locality::Any, false).expect("a short key");
        assert!(
            !pico.matches_local(&reg),
            "the pico rule counts only queryables that answer the session"
        );
        assert!(pico.clone().with_local_any_origin(true).matches_local(&reg));
        let complete = QuerierCriterion::new("home/temp", Locality::Any, true)
            .expect("a short key")
            .with_local_any_origin(true);
        assert!(
            !complete.matches_local(&reg),
            "an incomplete queryable answers no complete target"
        );
    }

    /// A criterion of a session that counts none of its own queryables (its `local-queryable`
    /// policy off) sees none of them, whatever the querier's destination admits, and one that
    /// counts them, as a criterion does unless told otherwise, sees the queryable that answers
    /// the session. Red on `QuerierCriterion::matches_local` not reading `counts_own`.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_criterion_that_counts_no_own_queryable_sees_none() {
        use crate::declare::queryable::QuerierCriterion;
        let mut reg = QueryableRegistry::new();
        reg.register_with_locality("home/temp", Locality::Any, |_q, _r| {})
            .expect("no quota is stated on this table");
        for destination in [Locality::Any, Locality::SessionLocal] {
            let criterion =
                QuerierCriterion::new("home/temp", destination, false).expect("a short key");
            assert!(criterion.counts_own, "{destination:?}");
            assert!(criterion.matches_local(&reg), "{destination:?}");
            assert!(
                !criterion.counting_own(false).matches_local(&reg),
                "{destination:?}: a session that counts none of its own sees none"
            );
        }
    }

    #[test]
    fn has_local_matching_ignores_a_remote_only_queryable() {
        let mut reg = QueryableRegistry::new();
        reg.register_with_locality("home/temp", Locality::Remote, |_q, _r| {})
            .expect("no quota is stated on this table");
        assert!(
            !reg.has_local_matching("home/temp", false),
            "a Remote-only queryable declines the loopback origin",
        );

        let mut any = QueryableRegistry::new();
        any.register_with_locality("home/temp", Locality::Any, |_q, _r| {})
            .expect("no quota is stated on this table");
        assert!(
            any.has_local_matching("home/temp", false),
            "the same declaration at Locality::Any DOES match — so the \
             refusal above is the origin filter and not a broken matcher",
        );
    }

    /// Both sides may be wildcards, so the ordinary arm is a two-pattern
    /// INTERSECTION and not a pattern-vs-literal match: `home/*/temp` and
    /// `home/kitchen/**` share `home/kitchen/temp`.
    #[cfg(all(
        feature = "keyexpr-wildcard-single",
        feature = "keyexpr-wildcard-double"
    ))]
    #[test]
    fn has_local_matching_is_a_two_pattern_intersection() {
        let mut reg = QueryableRegistry::new();
        reg.register("home/*/temp", |_q, _r| {})
            .expect("no quota is stated on this table");
        assert!(reg.has_local_matching("home/kitchen/**", false));
        assert!(
            !reg.has_local_matching("garden/kitchen/temp", false),
            "a disjoint first chunk shares no literal key",
        );
    }

    /// Under `AllComplete` an INCOMPLETE local queryable is not a match.
    /// The `require_complete = false` arm over the same registry is the
    /// discriminator, so this cannot pass by the keyexprs failing.
    #[test]
    fn has_local_matching_under_all_complete_refuses_an_incomplete_queryable() {
        let mut reg = QueryableRegistry::new();
        // The convenience wrapper defaults `complete = false`, matching
        // zenoh's builder default.
        reg.register("home/temp", |_q, _r| {})
            .expect("no quota is stated on this table");
        assert!(reg.has_local_matching("home/temp", false));
        assert!(
            !reg.has_local_matching("home/temp", /*require_complete=*/ true),
            "an AllComplete querier needs a COMPLETE responder",
        );
    }

    /// Under `AllComplete` the keyexpr test is INCLUSION: the responder
    /// must cover the querier's whole keyexpr alone. `home/*/temp`
    /// intersects `home/**` without including it, so a registry that used
    /// intersection here would answer `true`.
    #[cfg(feature = "keyexpr-includes")]
    #[test]
    fn has_local_matching_under_all_complete_demands_inclusion() {
        let mut narrow = QueryableRegistry::new();
        narrow
            .register_sink(
                "home/*/temp",
                Locality::Any,
                /*complete=*/ true,
                crate::query_sink::BoxedQuerySink::new(
                    |_q: &QueryRef<'_>, _r: &mut dyn ReplyOut| {},
                ),
            )
            .expect("register on the alloc backing never exceeds capacity");
        assert!(
            narrow.has_local_matching("home/**", false),
            "the two patterns intersect at `home/a/temp`",
        );
        assert!(
            !narrow.has_local_matching("home/**", true),
            "`home/*/temp` does not INCLUDE `home/**`",
        );

        let mut wide = QueryableRegistry::new();
        wide.register_sink(
            "home/**",
            Locality::Any,
            /*complete=*/ true,
            crate::query_sink::BoxedQuerySink::new(|_q: &QueryRef<'_>, _r: &mut dyn ReplyOut| {}),
        )
        .expect("register on the alloc backing never exceeds capacity");
        assert!(
            wide.has_local_matching("home/kitchen/temp", true),
            "`home/**` includes `home/kitchen/temp`, so the complete arm \
             is not simply refusing everything",
        );
    }

    /// A complete queryable declared on a key not in canon form, as a session holds the text its
    /// program gave, covers a querier's key as its canon form does: the three keys whose inclusion
    /// the matcher reads apart from their form's. Turned red by `any_local_queryable` reading
    /// inclusion on the text as held.
    #[cfg(all(
        feature = "keyexpr-wildcard-single",
        feature = "keyexpr-wildcard-double",
        feature = "keyexpr-dollar-star",
        feature = "keyexpr-includes"
    ))]
    #[test]
    fn a_complete_queryable_held_as_given_covers_what_its_canon_form_covers() {
        for (held, asked) in [("**/*", "a/**"), ("a/$*", "a/*"), ("a/$*/b", "a/*/b")] {
            let mut reg = QueryableRegistry::new();
            reg.register_sink(
                held,
                Locality::Any,
                /*complete=*/ true,
                crate::query_sink::BoxedQuerySink::new(
                    |_q: &QueryRef<'_>, _r: &mut dyn ReplyOut| {},
                ),
            )
            .expect("register on the alloc backing never exceeds capacity");
            assert!(reg.has_local_matching(asked, true), "{held} covers {asked}");
        }
    }
}

// ── R3045 — a query whose VALUE is a list of slices after a shared-memory marker ──
//
// A module of its own, with its own gate, because the main `mod tests` gate is the
// full query union and this needs `transport-shm` and a frame parser besides. The
// frame is not composed here: it is what a router linked against upstream's own
// `zenoh` sent the wz queryable when `z_get_shm` asked it for
// `demo/example/**`, kept byte for byte (see `message` for which bytes are which),
// so these tests read what upstream writes and not what this tree believes it
// writes. The same exchange is run live by `wz_shm_query_reply_zenohd_interop`.
#[cfg(all(
    test,
    feature = "transport-shm",
    feature = "pubsub-put",
    feature = "query-queryable",
    feature = "query-value",
    feature = "codec-frame"
))]
mod shm_value_tests {
    use super::*;
    use crate::extshm::test_support::{CountingResolver, RecordingHandoff};
    use crate::extshm::{ShmDescriptor, ShmResolver};
    use crate::reply_pass::KeptReplies;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use hashbrown::HashMap;
    use std::sync::{Arc, Mutex};

    /// The shared-memory marker: a unit extension, identifier 4, with another
    /// extension after it.
    const MARKER: [u8; 1] = [0x84];

    /// The value extension as upstream wrote it after the marker, with `header`
    /// as its first byte (`0x43`: ZBuf, identifier 3, the last of the chain).
    ///
    /// The length it declares is `0x82 0x08`, 1026: the length of the encoding
    /// (1) plus one byte for each slice and the LOGICAL length of the buffer
    /// (1024), and the bytes that follow are eleven, not 1026: an encoding of
    /// `0x00`, a count of one slice (`0x01`), its kind `SHM_PTR` (`0x01`), the
    /// length of its descriptor (`0x07`) and the descriptor, which names a
    /// buffer of 1024 bytes (`0x80 0x08`) in a segment.
    fn shm_value(header: u8) -> Vec<u8> {
        let mut bytes = alloc::vec![header, 0x82, 0x08, 0x00, 0x01, 0x01, 0x07];
        bytes.extend_from_slice(&[0x80, 0x08, 0xf2, 0x9e, 0x01, 0x00, 0x00]);
        bytes
    }

    /// The network message around a query whose extension chain is `chain`: the
    /// bytes of the router's frame after the transport frame's header and
    /// sequence number.
    fn message(chain: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        // A Request (identifier 0x1c, with its extensions to follow) for request
        // id 1, whose key expression has no alias and a suffix of fifteen bytes.
        bytes.extend_from_slice(&[0xfc, 0x01, 0x00, 0x0f]);
        bytes.extend_from_slice(b"demo/example/**");
        // Its QoS extension, `0x0d`: priority 5 (data), which is the band an
        // acknowledgement of the value's slice is owed at.
        bytes.extend_from_slice(&[0xa1, 0x0d]);
        // A timeout extension of 10000 ms.
        bytes.extend_from_slice(&[0x26, 0x90, 0x4e]);
        // The Query: its header with a consolidation and a chain to follow, and
        // the consolidation.
        bytes.extend_from_slice(&[0xa3, 0x03]);
        bytes.extend_from_slice(chain);
        bytes
    }

    /// The query the router sent, with the value in shared memory.
    fn upstream_shm_get() -> Vec<u8> {
        let mut chain = MARKER.to_vec();
        chain.extend_from_slice(&shm_value(0x43));
        message(&chain)
    }

    fn parse_request(bytes: &[u8]) -> RequestOwned {
        let mut messages =
            crate::network_message::parse_frame_payload(bytes).expect("the frame parses");
        match (messages.pop(), messages.is_empty()) {
            (Some(crate::network_message::NetworkMessage::Request(request)), true) => *request,
            (other, _) => panic!("expected exactly one Request, got {other:?}"),
        }
    }

    /// A resolver that refuses every descriptor, as one does for a segment it
    /// cannot attach.
    struct Refuses;

    impl ShmResolver for Refuses {
        fn resolve(&self, _descriptor: &ShmDescriptor) -> Option<Vec<u8>> {
            None
        }
    }

    /// What a queryable was shown: its value, its encoding id and its attachment.
    type Seen = (Option<Vec<u8>>, Option<u32>, Option<Vec<u8>>);

    /// A registry with one queryable on `demo/example/**` and the receive side of
    /// shared memory installed with `resolver`, and the things a test reads.
    struct Rig {
        registry: QueryableRegistry<crate::query_sink::BoxedQuerySink>,
        peer: QueryPeer,
        seen: Arc<Mutex<Vec<Seen>>>,
        bands: Arc<Mutex<Vec<usize>>>,
    }

    fn rig(negotiated: bool, resolver: Arc<dyn ShmResolver + Send + Sync>) -> Rig {
        let mut registry = QueryableRegistry::new();
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let sink = seen.clone();
        registry
            .register("demo/example/**", move |event, _responder| {
                sink.lock().expect("seen").push((
                    event.payload.map(<[u8]>::to_vec),
                    event.encoding.map(|(packed_id, _)| packed_id),
                    event.attachment.map(<[u8]>::to_vec),
                ));
            })
            .expect("no quota is stated on this table");
        let bands: Arc<Mutex<Vec<usize>>> = Arc::default();
        let mut peer = QueryPeer::default();
        peer.set_shm_resolver_shared(resolver);
        peer.set_shm_negotiated(negotiated);
        peer.set_shm_handoff_shared(Some(Arc::new(RecordingHandoff(bands.clone()))));
        Rig {
            registry,
            peer,
            seen,
            bands,
        }
    }

    fn counting(resolved: &Arc<AtomicUsize>) -> Arc<dyn ShmResolver + Send + Sync> {
        Arc::new(CountingResolver(resolved.clone()))
    }

    /// THE POINT: the query upstream sends, with its value in shared memory,
    /// reaches the queryable carrying the bytes the resolver read, and the one
    /// slice is read once and acknowledged once at the priority the query was
    /// sent at.
    #[test]
    fn an_upstream_shm_query_reaches_its_queryable_with_the_value_read_through_the_resolver() {
        let resolved = Arc::new(AtomicUsize::new(0));
        let mut rig = rig(true, counting(&resolved));
        let request = parse_request(&upstream_shm_get());
        let mut replies = KeptReplies::new();
        let outcome =
            rig.peer
                .dispatch_request(&mut rig.registry, &request, &HashMap::new(), &mut replies);
        assert!(outcome.dispatched, "the query was routed");
        assert_eq!(outcome.matched, 1, "the one queryable fired");
        assert_eq!(
            *rig.seen.lock().expect("seen"),
            [(Some(b"payload".to_vec()), Some(0), None)],
            "the queryable is handed what the resolver read, not the descriptor, and the \
             default encoding"
        );
        assert_eq!(resolved.load(Ordering::SeqCst), 1, "the slice is read once");
        assert_eq!(
            *rig.bands.lock().expect("bands"),
            [5],
            "and acknowledged once, at the priority in the query's QoS"
        );
    }

    /// The CONTROL that says what the marker changes: the same extension with the
    /// same declared length and no marker before it is a plain ZBuf whose length
    /// is to be believed, so a frame that does not hold 1026 bytes is refused.
    /// Without this a chain that never looked at the marker would pass the test
    /// above on a frame it happened to read right.
    #[test]
    fn the_same_value_without_the_marker_is_read_by_its_length_and_refused() {
        let frame = message(&shm_value(0x43));
        assert!(
            crate::network_message::parse_frame_payload(&frame).is_err(),
            "a plain ZBuf that declares 1026 bytes and holds eleven is a truncated frame"
        );
    }

    /// MEASUREMENT of a question R3045 left open: a frame that holds two queries
    /// is two messages, with the plain value and with the one in shared memory.
    /// Upstream ends a Query's extensions at the entry whose continuation flag is
    /// clear, and a chain that read every byte left would swallow the second
    /// query as entries of the first.
    #[test]
    fn two_queries_in_one_frame_are_two_messages_with_and_without_the_marker() {
        let attachment = [0x45, 0x02, b'h', b'i'];
        let mut shm = MARKER.to_vec();
        shm.extend_from_slice(&shm_value(0x43));
        for (name, chain) in [("plain", attachment.to_vec()), ("shared memory", shm)] {
            let mut frame = message(&chain);
            frame.extend_from_slice(&message(&chain));
            let messages = crate::network_message::parse_frame_payload(&frame)
                .unwrap_or_else(|e| panic!("{name}: two queries in one frame do not parse: {e:?}"));
            assert_eq!(
                messages.len(),
                2,
                "{name}: the second query was read as entries of the first"
            );
        }
    }

    /// An entry after the value is read as itself. The value is the middle of the
    /// chain here, so the walk has to end the value where its slices end and not
    /// where its declared length would have, or the attachment is lost or the
    /// frame is refused.
    #[cfg(feature = "query-attachment")]
    #[test]
    fn the_entry_after_a_shm_value_is_read_as_its_own_entry() {
        let mut chain = MARKER.to_vec();
        chain.extend_from_slice(&shm_value(0x43 | 0x80));
        // An attachment: ZBuf, identifier 5, the last of the chain, two bytes.
        chain.extend_from_slice(&[0x45, 0x02, b'h', b'i']);
        let resolved = Arc::new(AtomicUsize::new(0));
        let mut rig = rig(true, counting(&resolved));
        let request = parse_request(&message(&chain));
        let mut replies = KeptReplies::new();
        let outcome =
            rig.peer
                .dispatch_request(&mut rig.registry, &request, &HashMap::new(), &mut replies);
        assert!(outcome.dispatched);
        assert_eq!(
            *rig.seen.lock().expect("seen"),
            [(Some(b"payload".to_vec()), Some(0), Some(b"hi".to_vec()))],
            "the value from shared memory and the attachment that follows it"
        );
    }

    /// R3061 -- the value is handed on as the buffer, not read out of it. A resolver that
    /// keeps its segment mapped and lends a range of it gives the queryable that range:
    /// both accessors of the view read the address of the resolver's own storage, which a
    /// copy cannot be made to do, where comparing bytes with the ones sent passes a copy
    /// too. Before this the value was joined into a `Vec` on the way in, and a queryable
    /// asked whether its value was shared memory could only be told no.
    #[cfg(feature = "rx-shared-bytes")]
    #[test]
    fn a_shm_query_value_is_delivered_as_the_storage_the_resolver_lent() {
        let storage = Arc::new(b"payload".to_vec());
        let mut registry: QueryableRegistry<crate::query_sink::BoxedQuerySink> =
            QueryableRegistry::new();
        /// The address of the value as the plain accessor reads it, and as the shareable one does.
        type Addresses = (Option<usize>, Option<usize>);
        let seen: Arc<Mutex<Vec<Addresses>>> = Arc::default();
        let sink = seen.clone();
        registry
            .register("demo/example/**", move |event, _responder| {
                sink.lock().expect("seen").push((
                    event.payload.map(|p| p.as_ptr() as usize),
                    event
                        .payload_shared
                        .map(|shared| shared.as_slice().as_ptr() as usize),
                ));
            })
            .expect("no quota is stated on this table");
        let mut peer = QueryPeer::default();
        peer.set_shm_resolver_shared(Arc::new(crate::extshm::test_support::LendsStorage(
            storage.clone(),
        )));
        peer.set_shm_negotiated(true);

        let request = parse_request(&upstream_shm_get());
        let mut replies = KeptReplies::new();
        let outcome = peer.dispatch_request(&mut registry, &request, &HashMap::new(), &mut replies);
        assert_eq!(outcome.matched, 1);

        let address = storage.as_ptr() as usize;
        assert_eq!(
            *seen.lock().expect("seen"),
            [(Some(address), Some(address))],
            "the plain accessor and the shareable one both read the storage the resolver lent, \
             not a copy of it"
        );
    }

    /// The CONTROL for the one above: a resolver that returns bytes it owns and cannot
    /// lend still reaches the queryable as a shareable value, because the receive state
    /// owes the application the same type whatever the resolver is; the view just holds
    /// a buffer of its own. Without this the test above could pass on a view that only
    /// answered `Some` when the resolver lent.
    #[test]
    fn a_shm_query_value_from_a_resolver_that_cannot_lend_is_still_one_shareable_value() {
        let resolved = Arc::new(AtomicUsize::new(0));
        let mut registry: QueryableRegistry<crate::query_sink::BoxedQuerySink> =
            QueryableRegistry::new();
        let seen: Arc<Mutex<Vec<Option<Vec<u8>>>>> = Arc::default();
        let sink = seen.clone();
        registry
            .register("demo/example/**", move |event, _responder| {
                sink.lock().expect("seen").push(
                    event
                        .payload_shared
                        .map(|shared| shared.as_slice().to_vec()),
                );
            })
            .expect("no quota is stated on this table");
        let mut peer = QueryPeer::default();
        peer.set_shm_resolver_shared(counting(&resolved));
        peer.set_shm_negotiated(true);

        let request = parse_request(&upstream_shm_get());
        let mut replies = KeptReplies::new();
        peer.dispatch_request(&mut registry, &request, &HashMap::new(), &mut replies);

        assert_eq!(
            *seen.lock().expect("seen"),
            [Some(b"payload".to_vec())],
            "the value is a shareable buffer holding the bytes the resolver read"
        );
        assert_eq!(resolved.load(Ordering::SeqCst), 1, "read once");
    }

    /// A value that names a segment on a session that never negotiated shared
    /// memory is not read: the peer had no right to name it. The query is dropped
    /// whole and counted, the resolver is not asked, and nothing is acknowledged.
    #[test]
    fn a_shm_query_on_a_session_that_never_negotiated_shared_memory_is_dropped_unread() {
        let resolved = Arc::new(AtomicUsize::new(0));
        let mut rig = rig(false, counting(&resolved));
        let request = parse_request(&upstream_shm_get());
        let mut replies = KeptReplies::new();
        let outcome =
            rig.peer
                .dispatch_request(&mut rig.registry, &request, &HashMap::new(), &mut replies);
        assert!(!outcome.dispatched, "no queryable sees the query");
        assert!(rig.seen.lock().expect("seen").is_empty());
        assert_eq!(resolved.load(Ordering::SeqCst), 0, "no segment is opened");
        assert!(rig.bands.lock().expect("bands").is_empty());
        assert_eq!(rig.peer.shm_unnegotiated_drops(), 1);
        assert!(
            replies.is_empty(),
            "and no Final is owed for a dropped query"
        );
    }

    /// A slice that does not resolve drops the whole query, counted, and the
    /// slice is still acknowledged: its sender holds the buffer until it is told
    /// the receiver is done with it, and a receiver that could not read it is.
    #[test]
    fn a_shm_query_whose_slice_does_not_resolve_is_dropped_whole_and_still_acknowledged() {
        let mut rig = rig(true, Arc::new(Refuses));
        let request = parse_request(&upstream_shm_get());
        let mut replies = KeptReplies::new();
        let outcome =
            rig.peer
                .dispatch_request(&mut rig.registry, &request, &HashMap::new(), &mut replies);
        assert!(
            !outcome.dispatched,
            "no queryable sees a descriptor as a value"
        );
        assert!(rig.seen.lock().expect("seen").is_empty());
        assert_eq!(rig.peer.shm_unresolved_drops(), 1);
        assert_eq!(
            *rig.bands.lock().expect("bands"),
            [5],
            "acknowledged even though it did not resolve"
        );
    }

    /// The statistics of the same query are upstream's: the medium is `shm`, and
    /// the size is the buffer's, the 1024 bytes the descriptor names, and not
    /// the eleven bytes the value occupies on the wire or the 1026 it declares.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn the_stats_of_a_shm_query_count_the_buffer_it_names() {
        let request = parse_request(&upstream_shm_get());
        let class = crate::network_message::request_stats_class(&request, |_| None);
        assert_eq!(class.medium, crate::stats::StatMedium::Shm);
        assert_eq!(
            class.payload.map(|p| p.pl_bytes),
            Some(1024),
            "the size is the logical length of the buffer"
        );
    }
}

// ── R3062 -- a reply whose payload is a buffer of shared memory ──
//
// The sending end of the plane R3044 and R3061 built the receiving end of. A queryable that
// answers with a chunk stages the CHUNK; whether the reply leaves as its descriptor or as its
// bytes is decided where the face's negotiation is known, and a requester of the same session is
// handed the chunk. These read each of those against the same buffer, with the receive path's own
// slice walk as the judge of the wire form.
#[cfg(all(
    test,
    feature = "transport-shm",
    feature = "query-queryable",
    feature = "codec-response",
    feature = "codec-frame"
))]
mod shm_reply_tests {
    use super::*;
    use crate::extshm::send_test_support::{FakeSendBuffer, Reservations};
    use crate::extshm::{decode_shm_descriptor, ShmSendHandle};
    use crate::query_sink::AnswerParts;
    use crate::query_sink::ReplyMeta;
    use crate::reply_pass::KeptReplies;
    use alloc::vec::Vec;
    use std::sync::Arc;
    use wz_codecs::lent::Query;
    use wz_codecs_test_support::TestWire;

    /// Eleven bytes, the length the fake's descriptor names.
    const BYTES: &[u8] = b"hello shm!!";

    fn handle() -> (ShmSendHandle, Arc<Reservations>) {
        let (buffer, reservations) = FakeSendBuffer::new(BYTES);
        (ShmSendHandle::new(buffer), reservations)
    }

    /// The reply a queryable stages when it answers `demo/x` with `shared` as its payload,
    /// read off the registry the way the runtime drains it.
    fn staged(shared: &ShmSendHandle) -> QueryReply {
        let shared = shared.clone();
        let mut reg: QueryableRegistry<crate::query_sink::BoxedQuerySink> =
            QueryableRegistry::new();
        reg.register("demo/**", move |_q, responder| {
            responder
                .send(AnswerParts::keyed_meta(
                    "demo/x",
                    shared.bytes(),
                    ReplyMeta::new().with_shared(Some(&shared)),
                ))
                .expect("the reply is admitted");
        })
        .expect("no quota is stated on this table");
        let query = Query::default()
            .try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap();
        let mut replies = KeptReplies::new();
        reg.local_query(7, "demo/x", &query, None, QosLevel::DEFAULT, &mut replies);
        assert_eq!(replies.len(), 1, "the queryable answered once");
        replies.pop().unwrap()
    }

    /// The same reply with its payload as plain bytes, built from the staged one so every
    /// other field is the same.
    fn as_plain_bytes(reply: &QueryReply) -> QueryReply {
        let mut plain = reply.clone();
        match &mut plain {
            QueryReply::Reply { body, .. } => *body = ReplyBody::Put(BYTES.to_vec()),
            // An Err has no payload to make plain.
            #[cfg(feature = "query-reply-err")]
            _ => {}
        }
        plain
    }

    /// The Put a built Response carries, re-read from its wire bytes.
    fn put_of(
        response: ResponseOwned,
    ) -> wz_codecs::msg_put::MsgPutOwned<crate::wire::WireStorage> {
        let messages = crate::network_message::parse_frame_payload(&response.wire())
            .expect("the response parses");
        let crate::network_message::NetworkMessage::Response(response) = &messages[0] else {
            panic!("expected a Response, got {:?}", messages[0]);
        };
        let crate::wire::ResponseOwnedVariant::CodecZenohReply(reply) = &response.body else {
            panic!("a reply carries a Reply body");
        };
        let crate::wire::parts::ReplyOwnedVariant::CodecZenohMsgPut(put) = &reply.body else {
            panic!("a data reply carries a Put");
        };
        put.clone()
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn a_reply_answered_with_a_buffer_is_staged_as_the_buffer_not_as_a_copy() {
        let (shared, _) = handle();
        let body = match staged(&shared) {
            QueryReply::Reply { body, .. } => body,
            // The Err variant is compiled with `query-reply-err` alone.
            #[cfg(feature = "query-reply-err")]
            _ => panic!("a data reply"),
        };
        assert_eq!(
            body,
            ReplyBody::PutShared(shared),
            "the staged body is the buffer itself, which is what the descriptor is made from"
        );
    }

    #[test]
    fn without_an_offer_the_reply_is_the_bytes_and_no_reference_is_taken() {
        let (shared, reservations) = handle();
        let reply = staged(&shared);
        let plain = as_plain_bytes(&reply);

        let (response, reservation) = reply.into_response_shm(|_| false).expect("builds");

        assert!(reservation.is_none(), "no descriptor, so nothing reserved");
        assert_eq!(reservations.counts(), (0, 0, 0));
        assert_eq!(
            response.wire(),
            plain.into_response().unwrap().wire(),
            "a face that did not negotiate is sent exactly the reply it would have been sent \
             had the payload been bytes all along"
        );
    }

    #[test]
    fn into_response_cannot_know_the_face_and_sends_the_bytes() {
        let (shared, reservations) = handle();
        let reply = staged(&shared);
        let plain = as_plain_bytes(&reply);
        assert_eq!(
            reply.into_response().unwrap().wire(),
            plain.into_response().unwrap().wire()
        );
        assert_eq!(reservations.counts(), (0, 0, 0));
    }

    #[test]
    fn with_an_offer_the_reply_is_the_descriptor_and_the_reference_is_the_callers_to_commit() {
        let (shared, reservations) = handle();
        let (response, reservation) = staged(&shared).into_response_shm(|_| true).expect("builds");
        let reservation = reservation.expect("a buffer on a face that offered: reserved");
        assert_eq!(
            reservations.counts(),
            (1, 0, 0),
            "one reference taken for the receiver, not yet given or returned"
        );

        let wire = response.clone().wire();
        assert!(
            !contains(&wire, BYTES),
            "the bytes are not on the wire: the descriptor is what the buffer was reserved for"
        );

        // The receive path's own walk is the judge: the marker must be what makes the payload
        // sliced, and the slice must be the descriptor the reservation named.
        let put = put_of(response);
        let mut asked = Vec::new();
        let read = crate::put_payload::collect_wire_payload(&put, |descriptor| {
            asked.push(decode_shm_descriptor(descriptor));
            Some(crate::link::RxBytes::from(BYTES.to_vec()))
        })
        .expect("the sliced Put reads back");
        assert_eq!(
            asked,
            [Some(FakeSendBuffer::descriptor())],
            "exactly one slice, and it is the descriptor the reservation named"
        );
        assert_eq!(read.as_slice(), BYTES);

        reservation.commit();
        assert_eq!(reservations.counts(), (1, 1, 0));
    }

    #[test]
    fn a_reservation_dropped_without_a_commit_returns_the_reference() {
        let (shared, reservations) = handle();
        let (_, reservation) = staged(&shared).into_response_shm(|_| true).expect("builds");
        drop(reservation);
        assert_eq!(
            reservations.counts(),
            (1, 0, 1),
            "a frame that did not leave gives the receiver's reference back"
        );
    }

    #[test]
    fn a_plain_reply_reserves_nothing_even_for_a_face_that_offered() {
        let (shared, reservations) = handle();
        let plain = as_plain_bytes(&staged(&shared));
        let (_, reservation) = plain.into_response_shm(|_| true).expect("builds");
        assert!(reservation.is_none());
        assert_eq!(reservations.counts(), (0, 0, 0));
    }

    /// R3065 -- A FACE THAT NEGOTIATED SHARED MEMORY STILL ADMITS ONLY THE PROTOCOLS ITS PEER'S
    /// READER CAN RESOLVE. A reply whose buffer is of a protocol the face does not admit is the
    /// bytes, with nothing reserved, exactly as for a face that did not negotiate at all; the same
    /// reply of a protocol it admits is the descriptor. The closure receives the BUFFER's own
    /// protocol, which is what makes the two cases different at all.
    #[test]
    fn a_buffer_of_a_protocol_the_face_does_not_admit_is_sent_as_its_bytes() {
        let (shared, reservations) = {
            let (buffer, reservations) = FakeSendBuffer::with_protocol(BYTES, 100500);
            (ShmSendHandle::new(buffer), reservations)
        };
        let admitted = [0u32];
        let reply = staged(&shared);
        let plain = as_plain_bytes(&reply);
        let (response, reservation) = reply
            .into_response_shm(|protocol| admitted.contains(&protocol))
            .expect("builds");
        assert!(
            reservation.is_none(),
            "an unadmitted protocol reserves nothing"
        );
        assert_eq!(reservations.counts(), (0, 0, 0));
        assert_eq!(
            response.wire(),
            plain.into_response().unwrap().wire(),
            "the peer that cannot resolve the protocol is sent the bytes"
        );

        let (_, reservation) = staged(&shared)
            .into_response_shm(|protocol| [0u32, 100500].contains(&protocol))
            .expect("builds");
        assert!(
            reservation.is_some(),
            "the same buffer on a face that lists its protocol is the descriptor"
        );
    }

    /// A forwarder that sends a reply as the buffer reads the buffer off the staged reply; a reply
    /// of bytes has none.
    #[test]
    fn the_buffer_of_a_reply_is_read_off_it_and_a_reply_of_bytes_has_none() {
        let (shared, reservations) = handle();
        let reply = staged(&shared);
        assert_eq!(reply.shared_payload(), Some(&shared));
        assert_eq!(as_plain_bytes(&reply).shared_payload(), None);
        assert_eq!(
            reservations.counts(),
            (0, 0, 0),
            "reading the buffer takes nothing"
        );
    }

    /// A reply a forwarder sends as the buffer names the descriptor it is given, and takes no
    /// reference: the forwarder's pass gives each face its own. A reply of bytes is what
    /// `into_response` builds whatever descriptor is named.
    #[test]
    fn a_reply_built_naming_a_descriptor_carries_it_and_takes_no_reference() {
        let (shared, reservations) = handle();
        let response = staged(&shared)
            .into_response_naming(FakeSendBuffer::descriptor())
            .expect("builds");
        assert_eq!(
            reservations.counts(),
            (0, 0, 0),
            "naming a descriptor reserves nothing"
        );
        let wire = response.clone().wire();
        assert!(!contains(&wire, BYTES), "the bytes are not on the wire");
        let mut asked = Vec::new();
        crate::put_payload::collect_wire_payload(&put_of(response), |descriptor| {
            asked.push(decode_shm_descriptor(descriptor));
            Some(crate::link::RxBytes::from(BYTES.to_vec()))
        })
        .expect("the sliced Put reads back");
        assert_eq!(asked, [Some(FakeSendBuffer::descriptor())]);

        let plain = as_plain_bytes(&staged(&shared));
        assert_eq!(
            plain
                .clone()
                .into_response_naming(FakeSendBuffer::descriptor())
                .unwrap()
                .wire(),
            plain.into_response().unwrap().wire(),
            "a reply of bytes names no descriptor"
        );
    }
}

/// The queryable table, written once and run on every storage policy: the same bodies
/// on `Static` and on `Heap`, in one build, with the policy's own contract read from
/// `P::ENFORCES_CAPACITY` and never from a feature gate.
#[cfg(all(
    test,
    feature = "storage-profile",
    feature = "alloc",
    feature = "codec-request"
))]
mod storage_policy_tests {
    use super::*;
    use crate::bounded::{Heap, Static};
    use crate::keyexpr_canon::{canonize_keyexpr_as, KeyexprCanonError, KeyexprDialect};
    use crate::locality::Locality;
    use crate::reply_acceptance::ReplyKeyExpr;
    use crate::reply_pass::KeptReplies;
    use core::cell::Cell;

    /// A sink that does nothing: the table tests only count entries.
    struct Noop;

    impl QuerySink for Noop {
        fn handle(&mut self, _query: &QueryRef<'_>, _out: &mut dyn ReplyOut) {}
    }

    /// The order the sinks of a table were fired in.
    struct Log {
        next: Cell<usize>,
        seen: [Cell<u8>; 8],
    }

    impl Log {
        fn new() -> Self {
            Self {
                next: Cell::new(0),
                seen: core::array::from_fn(|_| Cell::new(0)),
            }
        }

        fn fired(&self) -> alloc::vec::Vec<u8> {
            self.seen[..self.next.get()].iter().map(Cell::get).collect()
        }
    }

    struct Tag<'a> {
        id: u8,
        log: &'a Log,
    }

    impl QuerySink for Tag<'_> {
        fn handle(&mut self, _query: &QueryRef<'_>, _out: &mut dyn ReplyOut) {
            let at = self.log.next.get();
            self.log.seen[at].set(self.id);
            self.log.next.set(at + 1);
        }
    }

    /// Fill to `MAX_QUERYABLES`, then register one more: refused with the table as it
    /// was where the capacity is hard or the build's quota is the capacity, taken where
    /// neither refuses. A fixed build states the capacity as every table's quota, so a
    /// table it builds on the heap policy is held to it too: the bound is the session's,
    /// and the storage is only how a table holds it.
    fn fill_to_n_then_refuse_at_n_plus_one<P: crate::bounded::SeqsGrow>() {
        let mut reg: QueryableRegistry<Noop, P> = QueryableRegistry::default();
        for _ in 0..caps::MAX_QUERYABLES {
            assert!(reg.register_sink("a/b", Locality::Any, false, Noop).is_ok());
        }
        assert_eq!(reg.len(), caps::MAX_QUERYABLES);

        let held_to_n = P::ENFORCES_CAPACITY
            || !crate::limits::MaxQueryablesHeld::default().admits(caps::MAX_QUERYABLES + 1);
        let beyond = reg.register_sink("a/b", Locality::Any, false, Noop);
        if held_to_n {
            assert_eq!(beyond.err(), Some(RegisterError::TableFull));
            assert_eq!(reg.len(), caps::MAX_QUERYABLES);
        } else {
            assert!(beyond.is_ok());
            assert_eq!(reg.len(), caps::MAX_QUERYABLES + 1);
        }
    }

    /// A refused registration leaves no gap in the ids, and an unregistered slot can
    /// be taken again.
    fn unregister_frees_a_slot_and_ids_do_not_gap<P: crate::bounded::SeqsGrow>() {
        let mut reg: QueryableRegistry<Noop, P> = QueryableRegistry::default();
        let mut first = None;
        for _ in 0..caps::MAX_QUERYABLES {
            let id = reg
                .register_sink("a/b", Locality::Any, false, Noop)
                .expect("within the capacity");
            first.get_or_insert(id);
        }
        let first = first.expect("the table holds at least one");
        assert!(reg.unregister(first));
        assert!(!reg.unregister(first), "a second unregister finds nothing");
        assert_eq!(reg.len(), caps::MAX_QUERYABLES - 1);
        let again = reg.register_sink("a/b", Locality::Any, false, Noop);
        assert!(again.is_ok(), "the freed slot is taken again");
        assert_eq!(reg.len(), caps::MAX_QUERYABLES);
    }

    /// A pattern past `MAX_KEYEXPR_BYTES` is refused, never truncated, on every policy: by the
    /// row where the capacity is hard, and by the quota the registry holds where it grows.
    fn pattern_past_the_bound<P: crate::bounded::SeqsGrow>() {
        let long = "k".repeat(caps::MAX_KEYEXPR_BYTES + 1);
        let mut reg: QueryableRegistry<Noop, P> = QueryableRegistry::default();
        let outcome = reg.register_sink(&long, Locality::Any, false, Noop);
        assert_eq!(outcome.err(), Some(RegisterError::KeyexprTooLong));
        assert_eq!(reg.len(), 0, "a refused pattern leaves the table empty");
        let at_bound = "k".repeat(caps::MAX_KEYEXPR_BYTES);
        assert!(reg
            .register_sink(&at_bound, Locality::Any, false, Noop)
            .is_ok());
    }

    /// The canonizer's output is held by the policy asked for, and says the same
    /// thing in every one for what both can hold.
    fn canonizer_answers_in_the_policy<P: Storage>() {
        let short: BoundedString<{ caps::MAX_KEYEXPR_BYTES }, P> =
            canonize_keyexpr_as::<P>("home/$*/temp", KeyexprDialect::Pico).unwrap();
        assert_eq!(short.as_str(), "home/*/temp");

        let long = "k".repeat(caps::MAX_KEYEXPR_BYTES + 1);
        let refused = canonize_keyexpr_as::<P>(&long, KeyexprDialect::Pico);
        if P::ENFORCES_CAPACITY {
            assert_eq!(refused.err(), Some(KeyexprCanonError::ExceedsCapacity));
        } else {
            assert_eq!(refused.unwrap().len(), long.len());
        }
    }

    /// Every matching queryable fires, in registration order, once; one that does
    /// not match, or whose locality does not admit the query's origin, does not. The
    /// matching is the table's one rule and does not depend on how it is stored.
    fn dispatch_fires_matching_in_registration_order<P: crate::bounded::SeqsGrow>() {
        let log = Log::new();
        let mut reg: QueryableRegistry<Tag<'_>, P> = QueryableRegistry::default();
        let table = [
            ("a/b", Locality::Any, 1u8),
            ("a/b", Locality::Any, 2),
            ("c/d", Locality::Any, 3),
            ("a/b", Locality::Any, 4),
            ("a/b", Locality::SessionLocal, 5),
            ("a/b", Locality::Remote, 6),
        ];
        for (pattern, locality, id) in table {
            reg.register_sink(pattern, locality, false, Tag { id, log: &log })
                .expect("within the capacity");
        }
        let view = QueryRef::new(7, "a/b", crate::sample::QosLevel::DEFAULT);
        let mut stage = KeptReplies::new();
        let mut responder = QueryResponder::new(
            7,
            "a/b".into(),
            ReplyKeyExpr::MatchingQuery,
            crate::sample::QosLevel::DEFAULT,
            &mut stage,
        );

        let remote = reg.dispatch_borrowed(&view, &mut responder, true, None);
        assert_eq!(remote, 4);
        assert_eq!(
            log.fired(),
            [1, 2, 4, 6],
            "a remote query: not the local-only one"
        );

        let before = log.next.get();
        let local = reg.dispatch_borrowed(&view, &mut responder, false, None);
        assert_eq!(local, 4);
        assert_eq!(
            &log.fired()[before..],
            [1, 2, 4, 5],
            "a local query: not the remote-only one"
        );
    }

    macro_rules! on_every_policy {
        ($($case:ident),* $(,)?) => {
            mod on_static {
                use super::*;
                $(#[test] fn $case() { super::$case::<Static>(); })*
            }
            mod on_heap {
                use super::*;
                $(#[test] fn $case() { super::$case::<Heap>(); })*
            }
        };
    }

    on_every_policy!(
        fill_to_n_then_refuse_at_n_plus_one,
        unregister_frees_a_slot_and_ids_do_not_gap,
        pattern_past_the_bound,
        canonizer_answers_in_the_policy,
        dispatch_fires_matching_in_registration_order,
    );
}

/// A queryable's id is the `DeclQueryable.id` it is announced under, a `u32`
/// upstream's decoder refuses to read wider, so the registry hands out ids up
/// to `u32::MAX` and refuses past it.
#[cfg(all(test, feature = "alloc"))]
mod entity_id_space_tests {
    use super::*;
    use crate::locality::Locality;

    fn sink() -> BoxedQuerySink {
        BoxedQuerySink::new(|_query, _reply| {})
    }

    #[test]
    fn the_last_u32_id_is_handed_out_and_the_next_queryable_is_refused() {
        let mut reg = QueryableRegistry::new();
        reg.ids = OwnEntityIds::from_next(Some(u32::MAX));

        let last = reg
            .register_sink("home/a", Locality::Any, false, sink())
            .expect("the last id is free");
        assert_eq!(last.entity_id(), u32::MAX);
        assert_eq!(last.as_u64(), u64::from(u32::MAX));

        assert_eq!(
            reg.register_sink("home/b", Locality::Any, false, sink()),
            Err(RegisterError::IdsExhausted)
        );
        assert_eq!(reg.len(), 1, "the refused queryable is not stored");

        // Retiring a queryable frees its row, not its id.
        assert!(reg.unregister(last));
        assert_eq!(
            reg.register_sink("home/c", Locality::Any, false, sink()),
            Err(RegisterError::IdsExhausted)
        );
    }

    /// A queryable's sink is made with the id the registry declares it under, and what its maker
    /// keeps comes back with that id; a registry with no id left makes nothing. Red on a
    /// `register_numbered` that hands the maker another id than the one it returns, or that makes
    /// the sink before it has an id.
    #[test]
    fn a_queryables_sink_is_made_with_the_id_it_is_declared_under() {
        let mut reg = QueryableRegistry::new();
        reg.register_sink("home/a", Locality::Any, false, sink())
            .expect("registers");
        let (id, handed) = reg
            .register_numbered("home/b", Locality::Any, RowLinks::ANY, false, |id| {
                (sink(), id)
            })
            .expect("registers");
        assert_eq!(
            handed, id,
            "the maker is handed the id the queryable is declared under"
        );
        assert_eq!(id.entity_id(), 2);

        let mut spent = QueryableRegistry::new();
        spent.ids = OwnEntityIds::from_next(None);
        let mut made = false;
        assert_eq!(
            spent
                .register_numbered("home/c", Locality::Any, RowLinks::ANY, false, |_| {
                    made = true;
                    (sink(), ())
                })
                .map(|(id, ())| id),
            Err(RegisterError::IdsExhausted)
        );
        assert!(!made, "a refused registration makes no sink");
    }
}

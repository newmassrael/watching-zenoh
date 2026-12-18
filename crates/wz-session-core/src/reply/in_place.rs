// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! ARCHITECTURE section 9.2 -- a Response delivered where its frame lies.
//!
//! The fixed-memory MCU profile's receive path (`drive::dispatch_datagram`,
//! `wz-runtime-coop`'s `rx-in-place`) decodes a Response record over the
//! datagram the link lends and hands it over as
//! [`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace)
//! instead of projecting it into a boxed owned message. This module is the
//! pending-get side of that: the keyexpr is resolved without a `String`
//! ([`resolve_wireexpr_viewed_held`]), the payload, the encodings and the attachment
//! are read where they lie (the Response is read as its view, a few words and the
//! bytes its chains occupy, so the walk holds no kilobyte-sized record on the
//! stack), and every pending get on the reply's rid, or the one entry the rid names in a
//! table whose ids each name one ([`ReplyRegistry::reply_to_one`]), is handed
//! the record of those bytes ([`LentReply`]) through the same matcher
//! the owned path fires through (`ReplyRegistry::fire_replies_for`). A reply
//! sink's contract is a record lent for the call, so no sink changes; one that
//! keeps the reply copies it
//! ([`InboundReply::from_record`](super::InboundReply::from_record)).
//!
//! What it delivers is what [`ReplyRegistry::dispatch_response`] delivers for
//! the owned projection of the same record, field for field: the keyexpr by the
//! same resolution rule, the kind, the payload, the two encodings, and under the
//! same features the attachment, the source info and the timestamp, the last
//! as its parts.
//!
//! Two replies are not represented lent and take the owned projection instead:
//! a Put whose payload is a list of slices (read through the shared-memory
//! un-swap, or dropped without it, on the owned path), and a reply whose resolved
//! keyexpr is longer than [`KeyexprBuf`], which only the fixed bounded backing
//! refuses. Each is still delivered, as the copying path delivers it.

#[cfg(any(
    feature = "pubsub-put",
    feature = "pubsub-delete",
    feature = "query-reply"
))]
use wz_codecs::reply::ReplyViewVariant;
// The view itself is read only by the owned projection, a heap build's (`project_response`).
#[cfg(feature = "alloc")]
use wz_codecs::response::ResponseView;
use wz_codecs::response::ResponseViewVariant;
// The view's own timestamp and encoding: they hold their lists inline, where the lent record's
// (`wz_codecs::lent`) are sized for the deployment's node.
use wz_codecs::timestamp::Timestamp;

use super::{Reach, ReplyRegistry};
use crate::bounded::Storage;
use crate::driver_loop::OwedToProjection;
use crate::network_message::ResponseRead;
use crate::reply_sink::{ReplyKind, ReplyRef, ReplySink};
use crate::sample::SourceInfo;
use crate::wireexpr_resolve::{
    resolve_wireexpr_viewed_held, KeyexprBuf, KeyexprPastBound, MappingSpaces,
};

/// The reply a Response read in place is delivered as: every field a range of
/// the frame, of the caller's room, or a value read off them, valid for the delivery call.
///
/// `'r` is the delivery's borrow of the decoded record and of the room. The record a get's
/// sink is handed is made as the reply is read, and kept as it is: the reply is laid out once.
pub struct LentReply<'r>(ReplyRef<'r>);

impl LentReply<'_> {
    /// The reply as the record a get's sink is handed.
    pub fn record(&self) -> ReplyRef<'_> {
        self.0
    }
}

/// The body-level fields of a reply read in place, before the keyexpr is known:
/// what `dispatch_response`'s body match projects, on the lent form. The
/// lifetimes are [`LentReply`]'s.
struct LentBody<'r, 'f> {
    kind: ReplyKind,
    payload: &'r [u8],
    /// The value's encoding for a Put, the error's for an Err, none for a Del.
    encoding: Option<(u32, Option<&'r [u8]>)>,
    attachment: Option<&'r [u8]>,
    source_info: Option<SourceInfo>,
    timestamp: Option<&'r Timestamp<'f>>,
}

/// Why a Response read in place is delivered through its owned projection
/// instead.
enum Fallback {
    /// A Put reply whose payload is a list of slices.
    #[cfg(any(feature = "pubsub-put", feature = "query-reply"))]
    Sliced,
    /// Its keyexpr does not fit the bounded buffer.
    KeyexprPastBound,
    /// It carries a timestamp stack, which the delivering node adds to: the stack is an owned
    /// value the lent form has none of.
    #[cfg(feature = "pubsub-ts-stack")]
    Instrumented,
}

/// The inline timestamp of a reply body, under the gate the owned path reads it
/// under (`pubsub-timestamp`).
#[cfg(any(
    feature = "pubsub-put",
    feature = "pubsub-delete",
    feature = "query-reply"
))]
fn lent_timestamp<'r, 'f>(ts: Option<&'r Timestamp<'f>>) -> Option<&'r Timestamp<'f>> {
    #[cfg(feature = "pubsub-timestamp")]
    {
        ts
    }
    #[cfg(not(feature = "pubsub-timestamp"))]
    {
        let _ = ts;
        None
    }
}

/// An encoding read where its frame lies, as the id word and the schema bytes a lent reply
/// carries.
fn encoding_parts<'r>(encoding: &wz_codecs::encoding::Encoding<'r>) -> (u32, Option<&'r [u8]>) {
    (
        encoding.packed_id,
        encoding
            .schema
            .as_option()
            .map(|schema| schema.into_inner().as_slice()),
    )
}

/// The body of `response` as a lent reply delivers it, `Ok(None)` for a body
/// the owned path drops too (an unknown body tag, or a kind this build does not
/// deliver), and the fallback for a Put whose payload is sliced.
///
/// The Response is read as its view, and the attachment and the source info of its body's chain
/// are the entries the body's view kept as its read decoded the chain: no chain is walked again,
/// and the bytes they hand out stay in the frame.
fn lent_body<'r, 'f>(response: &'r ResponseRead<'f>) -> Result<Option<LentBody<'r, 'f>>, Fallback> {
    match &response.view.body {
        #[cfg(any(
            feature = "pubsub-put",
            feature = "pubsub-delete",
            feature = "query-reply"
        ))]
        ResponseViewVariant::CodecZenohReply(reply) => lent_reply_body(&reply.body),
        // A build that delivers no kind of reply drops each, as the owned path drops it.
        #[cfg(not(any(
            feature = "pubsub-put",
            feature = "pubsub-delete",
            feature = "query-reply"
        )))]
        ResponseViewVariant::CodecZenohReply(_) => Ok(None),
        ResponseViewVariant::CodecZenohErr(err) => Ok(Some(LentBody {
            kind: ReplyKind::Err,
            payload: err.payload.into_inner().as_slice(),
            encoding: err.encoding.as_option().map(encoding_parts),
            attachment: None,
            source_info: None,
            timestamp: None,
        })),
        ResponseViewVariant::Default { .. } => Ok(None),
    }
}

/// The body of a Reply as a lent reply delivers it: a Put's payload and encoding, or a Del's
/// none, by its arm, and what the two arms share (the attachment, the source info, the timestamp)
/// read once after it, so the receive holds one reading of a reply's chain whichever its kind.
/// `Ok(None)` for an unknown inner body tag or a kind this build does not deliver, which the
/// owned path drops too, and the fallback for a Put whose payload is sliced.
#[cfg(any(
    feature = "pubsub-put",
    feature = "pubsub-delete",
    feature = "query-reply"
))]
fn lent_reply_body<'r, 'f>(
    body: &'r ReplyViewVariant<'f>,
) -> Result<Option<LentBody<'r, 'f>>, Fallback> {
    let (kind, payload, encoding, timestamp, attachment, source_info) = match body {
        #[cfg(any(feature = "pubsub-put", feature = "query-reply"))]
        ReplyViewVariant::CodecZenohMsgPut(put) => {
            let wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 { payload, .. } =
                &put.extensions_has_0x12
            else {
                return Err(Fallback::Sliced);
            };
            #[cfg(feature = "pubsub-encoding")]
            let encoding = put.encoding.as_option().map(encoding_parts);
            #[cfg(not(feature = "pubsub-encoding"))]
            let encoding = None;
            (
                ReplyKind::Put,
                payload.into_inner().as_slice(),
                encoding,
                put.timestamp.as_option(),
                put.attachment.as_option(),
                put.source_info.as_option(),
            )
        }
        #[cfg(any(feature = "pubsub-delete", feature = "query-reply"))]
        ReplyViewVariant::CodecZenohMsgDel(del) => (
            ReplyKind::Del,
            &[][..],
            None,
            del.timestamp.as_option(),
            del.attachment.as_option(),
            del.source_info.as_option(),
        ),
        // An unknown inner body tag, or a kind this build does not deliver: dropped, as the owned
        // path drops it.
        _ => return Ok(None),
    };
    Ok(Some(LentBody {
        kind,
        payload,
        encoding,
        attachment: kept_attachment(attachment, kind == ReplyKind::Del),
        source_info: kept_source_info(source_info),
        timestamp: lent_timestamp(timestamp),
    }))
}

/// The attachment of a reply body's chain, under the gate the owned path reads it under
/// (`pubsub-attachment`), off the entry the body's view kept (`entry`): of a Del's identity
/// where `del`, else of a Put's.
#[cfg(any(
    feature = "pubsub-put",
    feature = "pubsub-delete",
    feature = "query-reply"
))]
fn kept_attachment<'r>(
    entry: Option<&'r wz_codecs::ext_entry::ExtEntryView<'_>>,
    del: bool,
) -> Option<&'r [u8]> {
    #[cfg(feature = "pubsub-attachment")]
    {
        let ext_id = if del {
            crate::attachment::ATTACHMENT_EXT_ID_DEL
        } else {
            crate::attachment::ATTACHMENT_EXT_ID_PUSH
        };
        crate::attachment::decode_attachment_ext_in(entry, ext_id)
    }
    #[cfg(not(feature = "pubsub-attachment"))]
    {
        let _ = (entry, del);
        None
    }
}

/// The source info of a reply body's chain, under the gate the owned path reads it under
/// (`reply-source-info`), off the entry the body's view kept (`entry`).
#[cfg(any(
    feature = "pubsub-put",
    feature = "pubsub-delete",
    feature = "query-reply"
))]
fn kept_source_info(entry: Option<&wz_codecs::ext_entry::ExtEntryView<'_>>) -> Option<SourceInfo> {
    #[cfg(feature = "reply-source-info")]
    {
        crate::sample::extract_source_info_in(entry)
    }
    #[cfg(not(feature = "reply-source-info"))]
    {
        let _ = entry;
        None
    }
}

impl<C: ReplySink, P: Storage> ReplyRegistry<C, P> {
    /// Deliver a Response the in-place receive path lent: the pending-get side
    /// of [`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace).
    /// See the module docs for what it delivers and what it hands to the owned
    /// projection.
    pub(super) fn dispatch_response_in_place<PS: Storage, OS: Storage>(
        &mut self,
        response: &ResponseRead<'_>,
        spaces: MappingSpaces<'_, PS, OS>,
        reach: Reach,
    ) {
        match self.deliver_lent(response, spaces, reach) {
            Ok(()) => {}
            #[cfg(all(
                feature = "alloc",
                not(feature = "rx-lent-only"),
                any(feature = "pubsub-put", feature = "query-reply")
            ))]
            Err(Fallback::Sliced) => self.dispatch_owned_projection(response, spaces, reach),
            #[cfg(all(feature = "alloc", not(feature = "rx-lent-only")))]
            Err(Fallback::KeyexprPastBound) => {
                self.dispatch_owned_projection(response, spaces, reach)
            }
            #[cfg(all(feature = "pubsub-ts-stack", not(feature = "rx-lent-only")))]
            Err(Fallback::Instrumented) => self.dispatch_owned_projection(response, spaces, reach),
            // With no allocator, or in a build that lends only (`rx-lent-only`), there is no
            // owned projection to fall back on: a reply the lent form cannot represent is
            // dropped, and the pending get it answers ends by its own timeout, as it does for a
            // reply that never came.
            #[cfg(any(not(feature = "alloc"), feature = "rx-lent-only"))]
            Err(_) => {
                let _ = (spaces, reach);
            }
        }
    }

    /// The lent delivery itself: nothing on the heap for a reply whose keyexpr
    /// fits, short of a timestamp hint a sink asks for.
    fn deliver_lent<PS: Storage, OS: Storage>(
        &mut self,
        response: &ResponseRead<'_>,
        spaces: MappingSpaces<'_, PS, OS>,
        reach: Reach,
    ) -> Result<(), Fallback> {
        let mut room = ReplyRoom::default();
        if let Some(reply) = lent_reply(response, spaces, &mut room)? {
            self.fire_to(&reply.record(), reach);
        }
        Ok(())
    }

    /// The fallback: the owned projection of `response`, delivered by the path
    /// the copying receive takes ([`Self::dispatch_response`]), so a reply the
    /// lent form cannot represent is delivered exactly as it always was. Heap
    /// profile only.
    #[cfg(all(feature = "alloc", not(feature = "rx-lent-only")))]
    fn dispatch_owned_projection<PS: Storage, OS: Storage>(
        &mut self,
        response: &ResponseRead<'_>,
        spaces: MappingSpaces<'_, PS, OS>,
        reach: Reach,
    ) {
        if let Some(inbound) = self.receive.project_response(&response.view, spaces) {
            self.fire_to(&inbound.record(), reach);
        }
    }
}

impl super::ReplyReceive {
    /// The owned projection of `response`, which the lent form does not represent
    /// ([`OwedToProjection`]): the reply the copying receive delivers for it, owned, for a
    /// caller that hands it to the pending gets itself. `None` for one the projection drops, and
    /// for every one in a build that lends only (`rx-lent-only`).
    #[cfg(feature = "alloc")]
    pub fn project_response<PS: Storage, OS: Storage>(
        &mut self,
        response: &ResponseView<'_>,
        spaces: MappingSpaces<'_, PS, OS>,
    ) -> Option<super::InboundReply> {
        #[cfg(not(feature = "rx-lent-only"))]
        {
            // The wire profile is unbounded (`Heap`, or the AP's shared frame
            // ranges), so this projection cannot refuse a decoded Response. The
            // view is first filled into the codec's own record (the heap profile has the stack
            // for its kilobyte, and this is the path of a Response the lent form cannot hold), and
            // that record consumes itself into the owned one.
            let mut record = wz_codecs::lent::Response::default();
            response.into_builder(&mut record).ok()?;
            let owned = record
                .try_into_owned_in::<crate::wire::WireStorage>()
                .ok()?;
            self.inbound_reply(&owned, spaces, None)
        }
        #[cfg(feature = "rx-lent-only")]
        {
            let _ = (response, spaces);
            None
        }
    }
}

/// Where a lent reply's key is composed when it is not one text of the peer's tables: the
/// caller's, held for as long as it holds the reply ([`lend_response`]).
/// The reply's source info is kept here too, decoded off its chain, for the reply to borrow.
pub struct ReplyRoom {
    composed: KeyexprBuf,
    source_info: Option<SourceInfo>,
}

impl Default for ReplyRoom {
    fn default() -> Self {
        Self {
            composed: KeyexprBuf::new(),
            source_info: None,
        }
    }
}

/// A Response the in-place receive path lent, read for a caller that hands its reply to the
/// pending gets itself ([`lend_response`]): the reply, over the frame, the peer's tables and the
/// caller's room; `None` for a Response the owned path drops too (an unknown body, a kind this
/// build does not deliver, a key no space holds) and, in a build with no owned projection to fall
/// back on, for one the lent form does not represent; [`OwedToProjection`] for one the lent form
/// does not represent, which its owned projection delivers (`ReplyReceive::project_response`).
pub type LentResponse<'r> = Result<Option<LentReply<'r>>, OwedToProjection>;

/// Read `response` into the reply its pending gets are handed, over its frame, the peer's tables
/// `spaces` names and `room`, for a caller that hands it to them itself: what
/// [`ReplyRegistry::dispatch_borrowed`] is then handed is what the registry's own dispatch of the
/// same record hands its sinks, field for field.
pub fn lend_response<'r, 'f, PS: Storage, OS: Storage>(
    response: &'r ResponseRead<'f>,
    spaces: MappingSpaces<'r, PS, OS>,
    room: &'r mut ReplyRoom,
) -> LentResponse<'r> {
    match lent_reply(response, spaces, room) {
        Ok(reply) => Ok(reply),
        #[cfg(all(feature = "alloc", not(feature = "rx-lent-only")))]
        Err(_) => Err(OwedToProjection),
        // No owned projection to fall back on: dropped, as the registry's own dispatch drops it.
        #[cfg(any(not(feature = "alloc"), feature = "rx-lent-only"))]
        Err(_) => Ok(None),
    }
}

/// `response` read into the reply its pending gets are handed, over its frame, the peer's tables
/// `spaces` names and `room`, where its key is composed when it is not one text of those
/// tables; `Ok(None)` for one the owned path drops too, and the fallback for one the lent form
/// does not represent.
fn lent_reply<'r, 'f, PS: Storage, OS: Storage>(
    response: &'r ResponseRead<'f>,
    spaces: MappingSpaces<'r, PS, OS>,
    room: &'r mut ReplyRoom,
) -> Result<Option<LentReply<'r>>, Fallback> {
    let Some(body) = lent_body(response)? else {
        return Ok(None);
    };
    // The Response's own chain is read off the entries its view kept as its read decoded it.
    let view = &response.view;
    // A Response the nodes record on is delivered with a stack of its own to add to.
    #[cfg(feature = "pubsub-ts-stack")]
    if view.ts_stack.is_some() {
        return Err(Fallback::Instrumented);
    }
    let ReplyRoom {
        composed,
        source_info,
    } = room;
    let (keyexpr, held) = match resolve_wireexpr_viewed_held(&view.keyexpr.body, spaces, composed) {
        Ok(Some(resolved)) => resolved,
        // An error reply is not about a key: a node that expires a query it forwarded
        // (upstream's routing does) sends its `Timeout` with no key expression at all, and
        // the error is what the asker is waiting on. It is delivered with none, as the owned
        // path delivers it.
        Ok(None) if body.kind == crate::reply_sink::ReplyKind::Err => ("", None),
        // An id the space does not hold: dropped, as the owned path drops
        // it. A sliced Put never reaches here, so there are no shared-memory
        // slices to settle.
        Ok(None) => return Ok(None),
        Err(KeyexprPastBound) => return Err(Fallback::KeyexprPastBound),
    };
    *source_info = body.source_info;
    let source_info: &'r Option<SourceInfo> = source_info;
    // A Response is read in place only off a link, so it was routed to this node; its bytes are
    // the link's, lent for the call, so the record names no storage to share and a sink that
    // keeps them copies them.
    Ok(Some(LentReply(ReplyRef {
        held,
        encoding: body
            .encoding
            .map(|(id, schema)| (id, schema.map(crate::byte_run::ReplyRun::of))),
        attachment: body.attachment.map(crate::byte_run::ReplyRun::of),
        source_info: source_info.as_ref(),
        timestamp: body.timestamp.map(|ts| crate::reply_stage::TimestampParts {
            time: ts.time,
            zid: ts.zid.into_inner().as_slice(),
        }),
        responder: super::response_responder(view.responder.as_option()),
        qos: crate::sample::extract_qos_in(view.qos.as_option()),
        #[cfg(feature = "pubsub-ts-stack")]
        routed: true,
        ..ReplyRef::new(view.request_id, keyexpr, body.kind, body.payload)
    })))
}

// The lent delivery against the owned one on the same wire record: every field
// a sink can read off the record must be the same, for every body kind, a
// keyexpr through either id space, one routing cannot place, and one past the
// bounded buffer (the fallback). The allocation count of the path is the lwIP
// harness's (`wz-session-lwip/tests/rx_frame_allocations.rs`). The lent record is read off
// the wire only where Responses are (`rx-response`), so the tests are built there.
#[cfg(all(test, feature = "query-reply", feature = "rx-response"))]
mod tests {
    use super::*;
    use crate::driver_loop::InPlaceRecord;
    use crate::network_message::{parse_frame_payload, NetworkMessage};
    use crate::response_build::{ResponseErrBuilder, ResponseReplyBuilder};
    use crate::sample::{EncodingHint, TimestampHint};
    use alloc::string::String;
    use alloc::vec::Vec;
    use hashbrown::HashMap;
    use sce_forge_runtime::codec::SceCursor;
    use std::sync::{Arc, Mutex};
    use wz_codecs::response::ResponseView;

    const RID: crate::wire_id::RequestId = 9;

    /// The Response `wire` holds, decoded by the codec, whose view keeps the entries its delivery
    /// reads as the reader's does (held to walks of the chains by the reader's own tests).
    fn read_of(wire: &[u8]) -> ResponseRead<'_> {
        let view = ResponseView::decode(&mut SceCursor::new(wire)).expect("the record decodes");
        ResponseRead { view }
    }

    /// Everything a sink can read off the record, as owned values.
    #[derive(Debug, Clone, PartialEq)]
    struct Seen {
        rid: crate::wire_id::RequestId,
        keyexpr: String,
        kind: ReplyKind,
        payload: Vec<u8>,
        encoding: Option<(u32, Option<Vec<u8>>)>,
        attachment: Option<Vec<u8>>,
        source_info: Option<SourceInfo>,
        timestamp: Option<TimestampHint>,
        responder: Option<(Vec<u8>, u32)>,
        qos: Option<crate::sample::QosLevel>,
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack: Option<crate::ts_stack::TsStack>,
        #[cfg(feature = "pubsub-ts-stack")]
        routed: bool,
    }

    fn seen(reply: &ReplyRef<'_>) -> Seen {
        Seen {
            rid: reply.rid,
            keyexpr: String::from(reply.keyexpr),
            kind: reply.kind,
            payload: reply.payload.to_vec(),
            encoding: reply
                .encoding
                .map(|(id, s)| (id, s.map(|schema| schema.to_vec()))),
            attachment: reply.attachment.map(|attachment| attachment.to_vec()),
            source_info: reply.source_info.cloned(),
            timestamp: reply
                .timestamp
                .map(|stamp| TimestampHint::new(stamp.time, stamp.zid).unwrap()),
            responder: reply.responder.map(|(zid, eid)| (zid.to_vec(), eid)),
            qos: reply.qos,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: reply.ts_stack.cloned(),
            #[cfg(feature = "pubsub-ts-stack")]
            routed: reply.routed,
        }
    }

    type Registry = super::ReplyRegistry<
        crate::reply_sink::ConsolidatingSink<crate::reply_sink::BoxedReplySink>,
    >;

    fn recording() -> (Registry, Arc<Mutex<Vec<Seen>>>) {
        let mut registry = Registry::new();
        let log = Arc::new(Mutex::new(Vec::new()));
        let into = log.clone();
        registry
            .register(
                RID,
                1,
                None,
                crate::reply_acceptance::ReplyAcceptance::Any,
                move |view| into.lock().expect("not poisoned").push(seen(view)),
                |_| {},
            )
            .expect("no quota is stated on this table");
        (registry, log)
    }

    /// The peer's id space: one alias, and one whose expansion together with a
    /// suffix is past the bounded keyexpr buffer.
    fn peer() -> HashMap<u64, String> {
        let mut peer = HashMap::new();
        peer.insert(5, String::from("demo/mapped"));
        peer.insert(6, "x".repeat(crate::caps::MAX_KEYEXPR_BYTES));
        peer
    }

    /// What the owned path and the lent path deliver for the same wire record.
    fn both(response: &crate::wire::ResponseOwned) -> (Vec<Seen>, Vec<Seen>) {
        let wire = response
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let peer = peer();
        let (mut owned, owned_log) = recording();
        let messages = parse_frame_payload(&wire).expect("the record decodes");
        assert!(matches!(messages.as_slice(), [NetworkMessage::Response(_)]));
        owned.dispatch_messages(&messages, &peer);
        let (mut lent, lent_log) = recording();
        let decoded = read_of(&wire);
        lent.dispatch_record(
            &InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Response(&decoded),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            ),
            &peer,
        );
        let owned_seen = owned_log.lock().expect("not poisoned").clone();
        let lent_seen = lent_log.lock().expect("not poisoned").clone();
        (owned_seen, lent_seen)
    }

    /// A reply read for a caller that hands it to the pending gets itself is what the registry's
    /// own dispatch hands them, field for field, through the same matcher; its key composed in the
    /// caller's room when it is a peer's id with a suffix; and a key no space holds reads nothing.
    #[test]
    fn a_reply_lent_to_its_caller_is_what_the_registry_hands_its_sinks() {
        let peer = peer();
        let mapped = ResponseReplyBuilder::new(
            RID,
            crate::wire_key::WireKey::from_parts(5, Some("/deeper")).expect("a key"),
            b"composed",
        )
        .build()
        .expect("build");
        let unknown = ResponseReplyBuilder::new(
            RID,
            crate::wire_key::WireKey::from_parts(77, None).expect("a key"),
            b"nowhere",
        )
        .build()
        .expect("build");
        let (owned, _) = both(&mapped);
        assert_eq!(owned.len(), 1, "CONTROL: the owned path delivers it");
        let wire = mapped
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let decoded = read_of(&wire);
        let mut room = ReplyRoom::default();
        let Ok(Some(reply)) = lend_response(&decoded, MappingSpaces::from(&peer), &mut room) else {
            panic!("a reply lent where it lies");
        };
        let (mut registry, log) = recording();
        assert_eq!(registry.dispatch_borrowed(&reply.record()), 1);
        assert_eq!(*log.lock().expect("not poisoned"), owned);
        let wire = unknown
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let decoded = read_of(&wire);
        let mut room = ReplyRoom::default();
        assert!(matches!(
            lend_response(&decoded, MappingSpaces::from(&peer), &mut room),
            Ok(None)
        ));
    }

    /// A Response that carries a timestamp stack is delivered with it, as one routed to this node:
    /// the lent form has no stack of its own for the nodes to add to, so it takes the owned path,
    /// for a reply and for an error alike.
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn an_instrumented_response_is_delivered_with_its_stack_on_both_paths() {
        use crate::ts_stack::{point, TsStack};

        let mut stack = TsStack::new(point::SEND | point::RECEIVE);
        stack.record(point::SEND, alloc::vec![5, 6], false);
        for response in [
            ResponseReplyBuilder::new(
                RID,
                crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
                b"v",
            )
            .ts_stack(&stack)
            .build()
            .expect("build"),
            ResponseErrBuilder::new(
                RID,
                crate::wire_key::WireKey::literal("demo/b").expect("a literal key"),
                b"oops",
            )
            .ts_stack(&stack)
            .qos(crate::sample::QosLevel::from_raw(0b0001_1010))
            .responder(&[0xCA, 0xFE], 3)
            .build()
            .expect("build"),
        ] {
            let (owned, lent) = both(&response);
            #[cfg(not(feature = "rx-lent-only"))]
            assert_eq!(lent, owned, "the lent path is the owned one");
            // A build that lends only refuses it where it lies.
            #[cfg(feature = "rx-lent-only")]
            assert!(lent.is_empty(), "refused where it lies: {lent:?}");
            assert_eq!(owned.len(), 1);
            assert_eq!(owned[0].ts_stack.as_ref(), Some(&stack));
            assert!(owned[0].routed, "it came in over a link");
        }
        // One that carries none is delivered with none, and as routed all the same.
        let plain = ResponseReplyBuilder::new(
            RID,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
            b"v",
        )
        .build()
        .expect("build");
        let (owned, lent) = both(&plain);
        assert_eq!(lent, owned);
        assert_eq!(owned[0].ts_stack, None);
        assert!(owned[0].routed);
    }

    #[test]
    fn every_reply_kind_is_delivered_lent_as_the_owned_path_delivers_it() {
        let info = SourceInfo::new(&[1, 2, 3, 4], 7, 11);
        let stamp = TimestampHint::new(0x1234_5678, &[9, 8, 7]).unwrap();
        let schema = EncodingHint {
            packed_id: 0x0B,
            schema: Some(b"text".to_vec()),
        };
        let cases = [
            ResponseReplyBuilder::new(
                RID,
                crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
                b"plain",
            )
            .build()
            .expect("build"),
            ResponseReplyBuilder::new(
                RID,
                crate::wire_key::WireKey::literal("demo/b").expect("a literal key"),
                b"full",
            )
            .encoding(&schema)
            .timestamp(&stamp)
            .attachment(b"att")
            .source_info(&info)
            .build()
            .expect("build"),
            ResponseReplyBuilder::new(
                RID,
                crate::wire_key::WireKey::literal("demo/c").expect("a literal key"),
                b"",
            )
            .reply_del()
            .attachment(b"del-att")
            .timestamp(&stamp)
            .source_info(&info)
            .build()
            .expect("build"),
            ResponseErrBuilder::new(
                RID,
                crate::wire_key::WireKey::literal("demo/d").expect("a literal key"),
                b"oops",
            )
            .encoding(0x0D, Some(&b"why"[..]))
            .build()
            .expect("build"),
            // Through the peer's alias, with and without a suffix.
            ResponseReplyBuilder::new(
                RID,
                crate::wire_key::WireKey::from_parts(5, None).expect("a key"),
                b"mapped",
            )
            .build()
            .expect("build"),
            ResponseReplyBuilder::new(
                RID,
                crate::wire_key::WireKey::from_parts(5, Some("/more")).expect("a key"),
                b"composed",
            )
            .build()
            .expect("build"),
            // The envelope's own fields: who answered, and the QoS it was sent at, on a
            // reply, a delete and an error alike.
            ResponseReplyBuilder::new(
                RID,
                crate::wire_key::WireKey::literal("demo/e").expect("a literal key"),
                b"named",
            )
            .responder(&[0xCA, 0xFE, 0xBA, 0xBE], 300)
            .qos(crate::sample::QosLevel::from_raw(0b0001_1010))
            .build()
            .expect("build"),
            ResponseReplyBuilder::new(
                RID,
                crate::wire_key::WireKey::literal("demo/f").expect("a literal key"),
                b"",
            )
            .reply_del()
            .responder(&[0x11; 16], 1)
            .build()
            .expect("build"),
            ResponseErrBuilder::new(
                RID,
                crate::wire_key::WireKey::literal("demo/g").expect("a literal key"),
                b"nope",
            )
            .responder(&[0x22], u32::MAX)
            .qos(crate::sample::QosLevel::from_raw(0b0000_0011))
            .build()
            .expect("build"),
            // An error is not about a key, so it is delivered whether it names none (the
            // `Timeout` that upstream's routing sends for a query it forwarded) or one the peer
            // never declared.
            crate::response_build::build_response_err_empty(RID, b"Timeout").expect("build"),
            ResponseErrBuilder::new(
                RID,
                crate::wire_key::WireKey::from_parts(77, None).expect("a key"),
                b"unplaced",
            )
            .build()
            .expect("build"),
            // An id the peer never declared: nothing is delivered.
            ResponseReplyBuilder::new(
                RID,
                crate::wire_key::WireKey::from_parts(77, None).expect("a key"),
                b"lost",
            )
            .build()
            .expect("build"),
            // Past the bounded buffer: the fixed backing falls back to the
            // owned projection, which delivers it.
            ResponseReplyBuilder::new(
                RID,
                crate::wire_key::WireKey::from_parts(6, Some("/tail")).expect("a key"),
                b"long",
            )
            .build()
            .expect("build"),
        ];
        let mut delivered = 0;
        for (i, response) in cases.iter().enumerate() {
            let (owned, lent) = both(response);
            // A build that lends only refuses, where it lies, the last case where the buffer a key
            // is composed in is fixed and cannot hold its key; it delivers every other case lent.
            let refused = cfg!(feature = "rx-lent-only")
                && crate::wireexpr_resolve::KEYEXPR_BUF_IS_FIXED
                && i == cases.len() - 1;
            if refused {
                assert!(lent.is_empty(), "case {i}: {lent:?}");
            } else {
                assert_eq!(lent, owned, "case {i}");
            }
            delivered += owned.len();
        }
        assert_eq!(delivered, cases.len() - 1, "every case but the lost one");
    }

    #[test]
    fn an_error_that_names_no_key_is_delivered_with_none_on_either_path() {
        let timeout =
            crate::response_build::build_response_err_empty(RID, b"Timeout").expect("build");
        let (owned, lent) = both(&timeout);
        for seen in [&owned, &lent] {
            assert_eq!(seen.len(), 1);
            assert_eq!(
                (
                    seen[0].kind,
                    seen[0].keyexpr.as_str(),
                    seen[0].payload.as_slice()
                ),
                (ReplyKind::Err, "", b"Timeout".as_slice())
            );
        }
    }

    #[test]
    fn a_reply_shows_who_answered_and_the_qos_it_was_sent_at_on_either_path() {
        let named = ResponseReplyBuilder::new(
            RID,
            crate::wire_key::WireKey::literal("demo/e").expect("a literal key"),
            b"named",
        )
        .responder(&[0xCA, 0xFE, 0xBA, 0xBE], 300)
        .qos(crate::sample::QosLevel::from_raw(0b0001_1010))
        .build()
        .expect("build");
        let (owned, lent) = both(&named);
        for seen in [&owned, &lent] {
            assert_eq!(
                seen[0].responder,
                Some((alloc::vec![0xCA, 0xFE, 0xBA, 0xBE], 300))
            );
            assert_eq!(
                seen[0].qos,
                Some(crate::sample::QosLevel::from_raw(0b0001_1010))
            );
        }
        // A Response that names neither shows neither.
        let bare = ResponseReplyBuilder::new(
            RID,
            crate::wire_key::WireKey::literal("demo/h").expect("a literal key"),
            b"bare",
        )
        .build()
        .expect("build");
        let (owned, lent) = both(&bare);
        for seen in [&owned, &lent] {
            assert_eq!((seen[0].responder.clone(), seen[0].qos), (None, None));
        }
    }

    /// A reply whose body's chain carries its attachment and its source info twice each, in a
    /// Response whose own chain carries the responder and the QoS twice each, is delivered lent
    /// with the last entry of each, as the owned path delivers it, each chain walked once. Turned
    /// red by a walk that keeps the first entry of an identity, or by an identity the one walk
    /// asks for that names another extension.
    #[cfg(all(feature = "pubsub-attachment", feature = "reply-source-info"))]
    #[test]
    fn a_replys_repeated_extensions_are_delivered_lent_by_their_last_entries() {
        use crate::ext_header::network_eid::{QOS, RESPONDER};
        use crate::wire::WireStorage;
        use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
        use wz_codecs::ext_zbuf::{ExtZbufOwned, ExtZbufValueField};
        use wz_codecs::ext_zint::ExtZint;

        let zbuf = |header: u8, bytes: &[u8]| {
            let value = sce_forge_runtime::codec::Bytes::try_from(bytes)
                .expect("a test value is within the protocol's bound")
                .store::<WireStorage, ExtZbufValueField>()
                .expect("the heap holds a test value");
            ExtEntryOwned::<WireStorage> {
                header,
                body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                    value_len: bytes.len() as u64,
                    value,
                }),
            }
        };
        let z64 = |header: u8, value: u64| ExtEntryOwned::<WireStorage> {
            header,
            body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint { value }),
        };
        let source_info = |n: u8| {
            crate::source_info_ext::encode_source_info_ext_entry::<WireStorage>(
                &[0xA0, n],
                u32::from(n),
                u32::from(n),
            )
            .expect("a two-byte zid is a zid")
        };
        let attachment = |bytes: &[u8]| {
            crate::attachment::encode_attachment_ext::<WireStorage>(
                crate::attachment::ATTACHMENT_EXT_ID_PUSH,
                bytes,
            )
            .expect("the heap holds it")
        };
        let mut response = ResponseReplyBuilder::new(
            RID,
            crate::wire_key::WireKey::literal("demo/repeated").expect("a literal key"),
            b"v",
        )
        .build()
        .expect("build");
        // The responder: the zid's length less one in the high nibble, the zid, the entity id.
        response.extensions = Some(
            crate::held_list::held(alloc::vec![
                zbuf(RESPONDER, &[0x10, 0xCA, 0xFE, 0x03]),
                z64(QOS, 5),
                zbuf(RESPONDER, &[0x00, 0xAB, 0x07]),
                z64(QOS, 2),
            ])
            .expect("a chain of four entries is within its bound"),
        )
        .into();
        crate::ext_nodeid::sync_header_z(&mut response.header, true);
        match &mut response.body {
            crate::wire::ResponseOwnedVariant::CodecZenohReply(reply) => match &mut reply.body {
                wz_codecs::reply::ReplyOwnedVariant::CodecZenohMsgPut(put) => {
                    crate::put_payload::set_chain(
                        put,
                        [
                            source_info(1),
                            attachment(b"first"),
                            source_info(2),
                            attachment(b"last"),
                        ],
                    )
                    .expect("an inline Put holds a chain of four entries");
                }
                _ => panic!("a reply built with a payload carries a Put"),
            },
            _ => panic!("a reply response carries a Reply"),
        }
        let (owned, lent) = both(&response);
        assert_eq!(lent, owned, "the lent delivery is the owned one");
        let [seen] = lent.as_slice() else {
            panic!("one reply delivered: {lent:?}");
        };
        assert_eq!(seen.attachment.as_deref(), Some(&b"last"[..]));
        assert_eq!(seen.source_info, Some(SourceInfo::new(&[0xA0, 2], 2, 2)));
        assert_eq!(seen.responder, Some((alloc::vec![0xAB], 7)));
        assert_eq!(seen.qos, Some(crate::sample::QosLevel::from_raw(2)));
    }

    /// A Put's and a Del's body is delivered the same whichever message carries it: a Push to a
    /// subscriber and a Reply to the get that asked hand the kind, the payload, the encoding, the
    /// timestamp, and the last attachment and source info of a chain that repeats each. Both are
    /// read off the wire by the frame's own walk. Turned red by a reader of either that takes a
    /// chain's first entry, or asks a Del's chain for a Put's attachment identity.
    #[cfg(all(
        feature = "rx-push",
        feature = "pubsub-put",
        feature = "pubsub-delete",
        feature = "pubsub-timestamp",
        feature = "pubsub-encoding",
        feature = "pubsub-attachment",
        feature = "pubsub-source-info",
        feature = "reply-source-info"
    ))]
    #[test]
    fn a_reply_and_a_push_of_one_body_hand_the_same_fields() {
        use crate::attachment::{ATTACHMENT_EXT_ID_DEL, ATTACHMENT_EXT_ID_PUSH};
        use crate::network_message::{try_for_each_record, WalkedRecord};
        use crate::sample_kind::SampleKind;
        use crate::sink::{BoxedSink, SampleRef};
        use crate::wire::{PushOwnedVariant, ResponseOwnedVariant, WireStorage};
        use wz_codecs::reply::ReplyOwnedVariant;

        /// What a Push and a Reply both say of the body they carry.
        #[derive(Debug, Clone, PartialEq)]
        struct Said {
            del: bool,
            payload: Vec<u8>,
            encoding: Option<(u32, Option<Vec<u8>>)>,
            timestamp: Option<TimestampHint>,
            attachment: Option<Vec<u8>>,
            source_info: Option<SourceInfo>,
        }

        /// Hand each record the walk of `wire` lends to `take`.
        fn walked(wire: &[u8], mut take: impl FnMut(&InPlaceRecord<'_, '_>)) {
            let mut records = 0;
            try_for_each_record(crate::ext_admit::ChainRules::BUILD, wire, |one| {
                let WalkedRecord::Lent(view) = one else {
                    panic!("a record the build reads is lent");
                };
                records += 1;
                take(&InPlaceRecord::of_frame(
                    view,
                    true,
                    0,
                    crate::qos::Priority::DEFAULT,
                ));
                Ok(())
            })
            .expect("the walk reads it");
            assert_eq!(records, 1, "one record");
        }

        let chain = |attachment_id: u8| {
            let source_info = |n: u8| {
                crate::source_info_ext::encode_source_info_ext_entry::<WireStorage>(
                    &[0xA0, n],
                    u32::from(n),
                    u32::from(n),
                )
                .expect("a two-byte zid is a zid")
            };
            let attachment = |bytes: &[u8]| {
                crate::attachment::encode_attachment_ext::<WireStorage>(attachment_id, bytes)
                    .expect("the heap holds it")
            };
            alloc::vec![
                source_info(1),
                attachment(b"first"),
                source_info(2),
                attachment(b"last"),
            ]
        };
        let stamp = TimestampHint::new(0x0102_0304, &[0xA1, 0xA2]).expect("a zid");
        let encoding = EncodingHint {
            packed_id: 0x0b,
            schema: Some(b"schema/x".to_vec()),
        };
        let meta = crate::metadata::PushMetadata {
            timestamp: Some(&stamp),
            encoding: Some(encoding.view()),
            ..Default::default()
        };
        let mut put =
            crate::push_build::build_push_literal_with_meta("demo/a", b"v", &meta).expect("build");
        let PushOwnedVariant::CodecZenohMsgPut(body) = &mut put.body else {
            panic!("a Put carries a Put");
        };
        crate::put_payload::set_chain(body, chain(ATTACHMENT_EXT_ID_PUSH))
            .expect("an inline Put holds a chain of four entries");
        let put_body = ReplyOwnedVariant::CodecZenohMsgPut(body.clone());
        let mut del =
            crate::push_build::build_push_del_literal_with_meta("demo/a", &meta).expect("build");
        let PushOwnedVariant::CodecZenohMsgDel(body) = &mut del.body else {
            panic!("a Del carries a Del");
        };
        body.extensions = Some(
            crate::held_list::held(chain(ATTACHMENT_EXT_ID_DEL))
                .expect("a chain of four entries is within its bound"),
        )
        .into();
        crate::ext_nodeid::sync_header_z(&mut body.header, true);
        let del_body = ReplyOwnedVariant::CodecZenohMsgDel(body.clone());

        for (push, body, is_del) in [(put, put_body, false), (del, del_body, true)] {
            let pushed = Arc::new(Mutex::new(Vec::new()));
            let into = pushed.clone();
            let mut subscribers = crate::pubsub::SubscriberRegistry::<BoxedSink>::new();
            subscribers
                .register_sink(
                    "demo/a",
                    crate::locality::Locality::Any,
                    BoxedSink::new(move |s: &SampleRef<'_>| {
                        into.lock().expect("not poisoned").push(Said {
                            del: s.kind == SampleKind::Del,
                            payload: s.payload.to_vec(),
                            encoding: s
                                .encoding
                                .map(|(id, schema)| (id, schema.map(<[u8]>::to_vec))),
                            timestamp: s.timestamp_hint(),
                            attachment: s.attachment.map(<[u8]>::to_vec),
                            source_info: s.source_info.cloned(),
                        });
                    }),
                )
                .expect("register");
            let wire = push.try_as_borrowed().expect("a view").encode_to_vec();
            walked(&wire, |record| subscribers.dispatch_record(record));

            let mut response = ResponseReplyBuilder::new(
                RID,
                crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
                b"",
            )
            .build()
            .expect("build");
            let ResponseOwnedVariant::CodecZenohReply(reply) = &mut response.body else {
                panic!("a reply response carries a Reply");
            };
            reply.body = body;
            let wire = response.try_as_borrowed().expect("a view").encode_to_vec();
            let (mut gets, replied) = recording();
            let peer = peer();
            walked(&wire, |record| gets.dispatch_record(record, &peer));

            let expected = Said {
                del: is_del,
                payload: if is_del { Vec::new() } else { b"v".to_vec() },
                encoding: (!is_del).then(|| (0x0b, Some(b"schema/x".to_vec()))),
                timestamp: Some(stamp.clone()),
                attachment: Some(b"last".to_vec()),
                source_info: Some(SourceInfo::new(&[0xA0, 2], 2, 2)),
            };
            let pushed = pushed.lock().expect("not poisoned").clone();
            assert_eq!(pushed, [expected], "the Push, del {is_del}");
            let replied: Vec<Said> = replied
                .lock()
                .expect("not poisoned")
                .iter()
                .map(|seen| Said {
                    del: seen.kind == ReplyKind::Del,
                    payload: seen.payload.clone(),
                    encoding: seen.encoding.clone(),
                    timestamp: seen.timestamp.clone(),
                    attachment: seen.attachment.clone(),
                    source_info: seen.source_info.clone(),
                })
                .collect();
            assert_eq!(replied, pushed, "the Reply, del {is_del}");
        }
    }
}

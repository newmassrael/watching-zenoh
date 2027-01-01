// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! ARCHITECTURE section 9.2 -- a Request dispatched where its frame lies.
//!
//! The fixed-memory MCU profile's receive path (`drive::dispatch_datagram`,
//! `wz-runtime-coop`'s `rx-in-place`) decodes a Request record over the
//! datagram the link lends and hands it over as
//! [`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace)
//! instead of projecting it into a boxed owned message. This module is the
//! queryable side of that: the keyexpr is resolved without a `String`
//! ([`resolve_wireexpr_view`]), the selector parameters, the attachment, the
//! source info and the value are read where they lie, and the matching
//! queryables are fired through the SAME fan-out the owned path takes
//! ([`QueryPeer::fire_projection`]), over a projection of the lent query
//! instead of the owned one. A queryable's contract was already a view borrowed
//! for the call (`QuerySinkOf::handle_typed`), so no queryable changes; its replies are
//! staged as they always are.
//!
//! What it dispatches is what [`QueryPeer::dispatch_request`] dispatches
//! for the owned projection of the same record, field for field: only a Query
//! body reaches the table; the keyexpr by the same resolution rule; the target
//! and the QoS off the same extension chain by the same readers
//! (`read_target_in`, `read_qos_in`); the parameters, attachment, source info
//! and value under the same features. And it owes the requester its Final on
//! the same rule: iff the query reached the table, whatever it matched.
//!
//! Two Requests are not represented lent and take the owned projection
//! instead: a Query whose value is a list of slices (read through the
//! shared-memory un-swap BEFORE routing, on the owned path, which must still
//! happen when routing then refuses it), and a Request whose resolved keyexpr is
//! longer than [`KeyexprBuf`], which only the fixed bounded backing refuses. Each
//! is still dispatched, as the copying path dispatches it, except in a build that lends only
//! (`rx-lent-only`), which links no owned projection: there each reaches no queryable and is
//! owed its Final, as a query that matched nobody is.

#[cfg(all(feature = "alloc", not(feature = "rx-lent-only")))]
use alloc::boxed::Box;

#[cfg(feature = "request-query")]
use wz_codecs::query::QueryView;
#[cfg(feature = "request-query")]
use wz_codecs::query_ext_entry::QueryExtEntryViewVariant;
use wz_codecs::request::{RequestView, RequestViewVariant};

#[cfg(feature = "request-query")]
use super::pinned::{AskedQuery, PinnedQuery};
use super::RequestEnvelope;
use super::{DispatchOutcome, LocalQueryables, QueryDelivered, QueryPeer};
#[cfg(feature = "request-query")]
use super::{QueryEnvelope, QueryProjection};
use crate::driver_loop::InPlaceRecord;
use crate::driver_loop::OwedToProjection;
use crate::network_message::RequestRead;
use crate::reply_stage::{Arrival, RequestFinals, StagesReplies};
#[cfg(feature = "request-query")]
use crate::wireexpr_resolve::KeyexprOut;
use crate::wireexpr_resolve::{KeyexprBuf, KeyexprPastBound, MappingSpaces, ViewedParts};

/// The target and the QoS a Request's extension chain carries, each by the rule the owned path
/// reads it by (`read_target_of`, `read_qos_of`), off the entries its view kept as its read
/// decoded the chain: no chain is walked again for the target, the QoS of the replies or that of
/// the Final.
fn read_envelope_extensions(
    request: &RequestView<'_>,
) -> (
    Option<crate::query_mode::QueryTarget>,
    crate::sample::QosLevel,
) {
    use crate::ext_view::ExtEntryView;
    let target = request.target.as_option().and_then(|ext| ext.zint());
    let qos = request.qos.as_option().and_then(|ext| ext.zint());
    (
        crate::request_routing_context::target_of_raw(target),
        crate::declare_ext_qos::qos_of_raw(qos),
    )
}

/// The id of the Request `record` lends and the QoS its Final carries, read as its dispatch reads
/// them (`QueryPeer::pin_request_in_place`): what a reader that refuses the Request before any
/// dispatch of it answers it with. `None` for a record that is no Request.
pub fn request_final(
    record: &InPlaceRecord<'_, '_>,
) -> Option<(crate::wire_id::RequestId, crate::sample::QosLevel)> {
    #[cfg(wz_asked_requests)]
    if let Some(ask) = record.asked() {
        return Some((ask.envelope.rid, ask.envelope.qos));
    }
    let read = record.request_read()?;
    let (_, carried) = read_envelope_extensions(&read.view);
    Some((read.view.rid, record.effective_qos().unwrap_or(carried)))
}

/// Whether `query` carries its value as a list of slices, read off the value entry its view keeps:
/// the shape the owned path un-swaps before routing (`QueryPeer::unswap_query_value` reads the
/// value, the last entry of its identity, when it has slices).
#[cfg(feature = "request-query")]
fn has_sliced_value(query: &QueryView<'_>) -> bool {
    query.value.as_option().is_some_and(|ext| {
        matches!(
            &ext.body,
            QueryExtEntryViewVariant::CodecZenohQueryValueZbuf(z)
                if wz_codecs::query_value_zbuf::QueryValueZbufWire::input_after_shm(z)
        )
    })
}

/// Whether a Request whose body is `body` may owe a Final as it arrives, as the owned path reads
/// it (`super::arrives_owing`): a Query, and a publication, a Put or a Del.
fn arrives_owing(body: &RequestViewVariant<'_>) -> bool {
    #[cfg(feature = "request-put-del")]
    if matches!(
        body,
        RequestViewVariant::CodecZenohMsgPut(_) | RequestViewVariant::CodecZenohMsgDel(_)
    ) {
        return true;
    }
    // As on the owned path: a body read past by its framing owes nothing.
    #[cfg(feature = "request-query")]
    if matches!(body, RequestViewVariant::CodecZenohQuery(_)) {
        return true;
    }
    let _ = body;
    false
}

/// The parameters of the selector of `query`, where it lies: none where the build reads none.
#[cfg(feature = "request-query")]
fn view_parameters<'f>(query: &QueryView<'f>) -> Option<&'f [u8]> {
    #[cfg(feature = "query-selector-parameters")]
    {
        query
            .parameters
            .as_option()
            .map(|parameters| parameters.into_inner().as_slice())
    }
    #[cfg(not(feature = "query-selector-parameters"))]
    {
        let _ = query;
        None
    }
}

/// What a Request read in place asks, each part a value of its own or a range of the frame: the
/// view it was read by may go once this is read, so what a queryable is handed under holds this and
/// not the view. The key is held as the parts its wireexpr carries, an id and a suffix, and read
/// through the peer's and our own spaces where the Request is dispatched, so nothing here borrows a
/// table that a declaration may write in between.
#[derive(Clone)]
pub(crate) struct RequestAsk<'f> {
    /// The bytes the Request occupies in its frame, which it is read from again for its owned
    /// projection ([`Self::read_again`]) and kept from.
    #[cfg(any(
        wz_asked_requests,
        all(feature = "alloc", not(feature = "rx-lent-only"))
    ))]
    wire: &'f [u8],
    /// What its envelope says, the QoS the one the host's ingress gave the record, or else the one
    /// the Request's chain carries.
    envelope: RequestEnvelope,
    key: core::cell::Cell<ViewedParts<'f>>,
    /// Whether the Request arrives owing a Final ([`arrives_owing`]).
    owes: bool,
    /// The Query the Request carries: `None` for a publication and for a body that is neither.
    #[cfg(feature = "request-query")]
    query: Option<AskedQuery<'f>>,
}

impl core::fmt::Debug for RequestAsk<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RequestAsk")
            .field("rid", &self.envelope.rid)
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

#[cfg(feature = "request-query")]
impl<'f> AskedQuery<'f> {
    /// The Query `query` of `request`, read where it lies.
    fn of(query: &QueryView<'f>, request: &RequestView<'f>) -> Self {
        #[cfg(any(
            feature = "query-attachment",
            all(feature = "alloc", feature = "query-value")
        ))]
        use crate::ext_view::ExtEntryBytes;
        #[cfg(not(feature = "pubsub-ts-stack"))]
        let _ = request;
        Self {
            parameters: view_parameters(query),
            // The view keeps this entry by its whole identity, so it is asked for its bytes alone.
            #[cfg(feature = "query-attachment")]
            attachment: query
                .attachment
                .as_option()
                .and_then(ExtEntryBytes::plain_zbuf_in),
            #[cfg(not(feature = "query-attachment"))]
            attachment: None,
            #[cfg(feature = "query-source-info")]
            source_info: crate::sample::kept_source_info(query.source_info.as_option()),
            #[cfg(not(feature = "query-source-info"))]
            source_info: None,
            #[cfg(all(feature = "alloc", feature = "query-value"))]
            plain_value: query
                .value
                .as_option()
                .and_then(ExtEntryBytes::value_parts_in),
            #[cfg(all(feature = "alloc", not(feature = "query-value")))]
            plain_value: None,
            sliced: has_sliced_value(query),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: crate::ts_stack::read_ts_stack(request.ts_stack.as_option()),
        }
    }

    /// What a queryable is shown of the Query, for one dispatch.
    fn shown(&self) -> QueryProjection<'_> {
        QueryProjection {
            asked: self,
            #[cfg(feature = "alloc")]
            shared_value: None,
            #[cfg(feature = "alloc")]
            attachment_shared: None,
        }
    }
}

impl<'f> RequestAsk<'f> {
    /// Whether the Request carries a Query whose value the lent form does not represent.
    #[cfg(feature = "request-query")]
    fn is_sliced(&self) -> bool {
        self.query.as_ref().is_some_and(|query| query.sliced)
    }

    /// Whether the Request's body is a Query.
    #[cfg(wz_asked_requests)]
    pub(crate) fn carries_query(&self) -> bool {
        self.query.is_some()
    }

    /// The Request's id and its key, as the parts it carries.
    #[cfg(wz_asked_requests)]
    pub(crate) fn key(&self) -> (crate::wire_id::RequestId, ViewedParts<'f>) {
        (self.envelope.rid, self.key.get())
    }

    /// Where it keeps the parts of its key, which are other ones while its reader hands it under the
    /// key they name ([`InPlaceRecord::under_key`]).
    #[cfg(wz_asked_requests)]
    pub(crate) fn named_by(&self) -> &core::cell::Cell<ViewedParts<'f>> {
        &self.key
    }

    /// Whether its key lies whole where the frame or the peer's table keeps it
    /// ([`ViewedParts::lies_whole`]).
    #[cfg(wz_asked_requests)]
    pub(crate) fn key_lies_whole(&self) -> bool {
        self.key.get().lies_whole()
    }

    /// The bytes it was read from.
    #[cfg(wz_asked_requests)]
    pub(crate) fn wire(&self) -> &'f [u8] {
        self.wire
    }

    /// The Request read again from its bytes, named by the key it was handed with: for the owned
    /// projection of one the lent form does not represent, which is rare enough to read it twice.
    /// `None` for bytes the codec no longer reads, which no bytes it read once are.
    #[cfg(feature = "alloc")]
    #[cfg(any(wz_asked_requests, not(feature = "rx-lent-only")))]
    #[cold]
    #[inline(never)]
    pub(crate) fn read_again(&self) -> Option<alloc::boxed::Box<RequestRead<'f>>> {
        let mut cursor = sce_forge_runtime::codec::SceCursor::new(self.wire);
        let view = RequestView::decode(&mut cursor).ok()?;
        #[cfg_attr(not(wz_asked_requests), allow(unused_mut))]
        let mut read = alloc::boxed::Box::new(RequestRead {
            view,
            wire: self.wire,
        });
        #[cfg(wz_asked_requests)]
        let key = self.key.get();
        #[cfg(wz_asked_requests)]
        if !read.set_key(key.id, key.suffix) {
            return None;
        }
        Some(read)
    }

    /// What `read` asks, under `effective_qos` where the host's ingress gave the record one.
    pub(crate) fn of(
        read: &RequestRead<'f>,
        effective_qos: Option<crate::sample::QosLevel>,
    ) -> Self {
        let mut ask = Self::envelope(read, effective_qos);
        ask.read_query(read);
        ask
    }

    /// What the envelope of `read` asks ([`Self::of`]), its body's Query not read yet
    /// ([`Self::read_query`]).
    pub(crate) fn envelope(
        read: &RequestRead<'f>,
        effective_qos: Option<crate::sample::QosLevel>,
    ) -> Self {
        let request = &read.view;
        let (target, carried) = read_envelope_extensions(request);
        Self {
            #[cfg(any(
                wz_asked_requests,
                all(feature = "alloc", not(feature = "rx-lent-only"))
            ))]
            wire: read.wire,
            envelope: RequestEnvelope {
                rid: request.rid,
                target,
                qos: effective_qos.unwrap_or(carried),
            },
            key: ViewedParts::of(&request.keyexpr.body).into(),
            owes: arrives_owing(&request.body),
            #[cfg(feature = "request-query")]
            query: None,
        }
    }

    /// Read what the Query of `read` asks beside its envelope, where its body is one: written where
    /// the envelope lies, so a reader that keeps the ask somewhere holds no second one of it.
    #[inline(always)]
    pub(crate) fn read_query(&mut self, read: &RequestRead<'f>) {
        #[cfg(feature = "request-query")]
        if let RequestViewVariant::CodecZenohQuery(query) = &read.view.body {
            self.query = Some(AskedQuery::of(query, &read.view));
        }
        #[cfg(not(feature = "request-query"))]
        let _ = read;
    }
}

/// `projection`'s value and attachment, read where `frame` holds them, held as the ranges of the
/// frame they are, beside their borrowed readings; as it is where the Request lies in no frame.
#[cfg(all(feature = "request-query", feature = "rx-shared-bytes"))]
fn in_frame<'q>(
    mut projection: QueryProjection<'q>,
    frame: Option<&crate::link::RxBytes>,
) -> QueryProjection<'q> {
    let Some(frame) = frame else {
        return projection;
    };
    projection.attachment_shared = projection
        .asked
        .attachment
        .and_then(|bytes| range_of_frame(frame, bytes));
    #[cfg(feature = "query-value")]
    {
        projection.shared_value = projection.asked.plain_value.as_ref().and_then(|parts| {
            let payload = range_of_frame(frame, parts.payload)?;
            let hint = crate::sample::EncodingHint {
                packed_id: parts.packed_id,
                schema: parts.schema.map(<[u8]>::to_vec),
            };
            Some((hint, payload))
        });
    }
    projection
}

/// `bytes` as the range of `frame` they are: a second reference to the frame's storage, not a
/// copy. `None` where the frame is not shareable storage or `bytes` do not lie in it.
#[cfg(all(feature = "request-query", feature = "rx-shared-bytes"))]
fn range_of_frame(frame: &crate::link::RxBytes, bytes: &[u8]) -> Option<crate::link::RxBytes> {
    if !frame.is_shared() {
        return None;
    }
    let range = sce_forge_runtime::codec::subrange_of(frame.as_slice(), bytes)?;
    frame.subslice(range)
}

/// A Request the in-place receive lent, as its dispatch reads it: the record as its reader read it
/// and, on a heap engine, the QoS the host's ingress gave it, delivered in place of the one its
/// chain carries.
#[derive(Clone, Copy)]
pub(super) struct LentRequest<'r, 'f> {
    pub(super) read: &'r RequestRead<'f>,
    #[cfg(feature = "alloc")]
    pub(super) effective_qos: Option<crate::sample::QosLevel>,
    /// The frame the Request lies in, where the link lent one as shareable storage
    /// ([`InPlaceRecord::frame`]): what its Query's value and attachment are handed on as ranges
    /// of. A build that reads no Query body has nothing to hand on.
    #[cfg(all(feature = "rx-shared-bytes", feature = "request-query"))]
    pub(super) frame: Option<&'r crate::link::RxBytes>,
}

impl QueryPeer {
    /// Dispatch a Request the in-place receive path lent: the queryable side of
    /// [`IterationEvent::InPlace`](crate::driver_loop::IterationEvent::InPlace),
    /// staging replies into `pending_replies` and the Final it owes into
    /// `pending_final_rids`, as [`Self::dispatch_messages`] does for an owned
    /// one. See the module docs for what it hands to the owned projection.
    pub(super) fn dispatch_request_in_place<
        L: LocalQueryables,
        X,
        F: RequestFinals,
        PS: crate::bounded::Storage,
        OS: crate::bounded::Storage,
    >(
        &mut self,
        queryables: &mut L,
        cx: &mut X,
        lent: LentRequest<'_, '_>,
        spaces: MappingSpaces<'_, PS, OS>,
        pending_replies: &mut dyn StagesReplies,
        pending_final_rids: &mut F,
    ) where
        L::Sink: QueryDelivered<X, L::RowId>,
    {
        #[cfg(feature = "alloc")]
        let effective_qos = lent.effective_qos;
        #[cfg(not(feature = "alloc"))]
        let effective_qos = None;
        self.dispatch_asked(
            queryables,
            cx,
            &RequestAsk::of(lent.read, effective_qos),
            #[cfg(all(feature = "rx-shared-bytes", feature = "request-query"))]
            lent.frame,
            spaces,
            pending_replies,
            pending_final_rids,
        );
    }

    /// Dispatch what a Request read in place asks (`Self::dispatch_ask`), or its owned projection
    /// where the lent form does not represent it.
    // Inlined: each caller holds the ask or a reference to it, and nothing else, under the hand.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(super) fn dispatch_asked<
        L: LocalQueryables,
        X,
        F: RequestFinals,
        PS: crate::bounded::Storage,
        OS: crate::bounded::Storage,
    >(
        &mut self,
        queryables: &mut L,
        cx: &mut X,
        ask: &RequestAsk<'_>,
        #[cfg(all(feature = "rx-shared-bytes", feature = "request-query"))] frame: Option<
            &crate::link::RxBytes,
        >,
        spaces: MappingSpaces<'_, PS, OS>,
        pending_replies: &mut dyn StagesReplies,
        pending_final_rids: &mut F,
    ) where
        L::Sink: QueryDelivered<X, L::RowId>,
    {
        let dispatched = self.dispatch_ask(
            queryables,
            cx,
            ask,
            #[cfg(all(feature = "rx-shared-bytes", feature = "request-query"))]
            frame,
            spaces,
            pending_replies,
            pending_final_rids,
        );
        // With no allocator there is no owned projection to fall back on, and a build that lends
        // only (`rx-lent-only`) links none: there every Request is dispatched above.
        #[cfg(any(not(feature = "alloc"), feature = "rx-lent-only"))]
        let _ = dispatched;
        #[cfg(all(feature = "alloc", not(feature = "rx-lent-only")))]
        if dispatched == Err(OwedToProjection) {
            // The owned projection arrives again and owes the Final there.
            self.dispatch_owned_projection(
                queryables,
                cx,
                ask,
                spaces,
                pending_replies,
                pending_final_rids,
            );
        }
    }

    /// Dispatch what a Request read in place asks: its Query handed to each queryable it reaches,
    /// its replies staged into `replies`, and the Final it owes into `finals`. Reads nothing of the
    /// view the Request was read by. Refused with [`OwedToProjection`], nothing owed, where the lent
    /// form does not represent the Request and the build dispatches its owned projection instead.
    #[allow(clippy::too_many_arguments)]
    fn dispatch_ask<
        L: LocalQueryables,
        X,
        F: RequestFinals,
        PS: crate::bounded::Storage,
        OS: crate::bounded::Storage,
    >(
        &mut self,
        queryables: &mut L,
        cx: &mut X,
        ask: &RequestAsk<'_>,
        #[cfg(all(feature = "rx-shared-bytes", feature = "request-query"))] frame: Option<
            &crate::link::RxBytes,
        >,
        spaces: MappingSpaces<'_, PS, OS>,
        replies: &mut dyn StagesReplies,
        finals: &mut F,
    ) -> Result<(), OwedToProjection>
    where
        L::Sink: QueryDelivered<X, L::RowId>,
    {
        // A body read past by its framing included: it is routed nowhere and owes nothing.
        if !ask.owes {
            Arrival::untaken(finals, ask.envelope.rid).close();
            return Ok(());
        }
        // As the owned path: a Query or a publication that would owe a Final the table cannot
        // hold is refused before any queryable runs, and counted.
        let Some(arrival) = Arrival::of(finals, ask.envelope.rid) else {
            return Ok(());
        };
        let mut composed = KeyexprBuf::new();
        // A sliced value is refused before the key is read: the owned path un-swaps it even where
        // routing then refuses the query.
        #[cfg(feature = "request-query")]
        if ask.is_sliced() {
            return lent_form_refused(ask.envelope.qos, arrival);
        }
        let keyexpr = match ask.key.get().resolve(spaces, (&mut composed).into()) {
            Ok(Some(keyexpr)) => Some(keyexpr),
            // The empty keyexpr, or an id the space does not hold: the query never reaches the
            // table, as on the owned path.
            Ok(None) => {
                if DispatchOutcome::UNRESOLVED.owes_final(self.owes_unresolved_final(&spaces)) {
                    arrival.owe_final(ask.envelope.qos);
                } else {
                    arrival.close();
                }
                return Ok(());
            }
            Err(KeyexprPastBound) => None,
        };
        #[cfg(feature = "request-query")]
        if let Some(query) = &ask.query {
            let Some(keyexpr) = keyexpr else {
                return lent_form_refused(ask.envelope.qos, arrival);
            };
            // In a frame the link lent, the value and the attachment are handed on as the ranges of
            // it they are, as the owned projection of the same Request hands them
            // (`project_owned_query`).
            #[cfg(feature = "rx-shared-bytes")]
            let shown = in_frame(query.shown(), frame);
            #[cfg(not(feature = "rx-shared-bytes"))]
            let shown = query.shown();
            let envelope = QueryEnvelope {
                request: ask.envelope,
                reply_keys: self.reply_keys,
            };
            self.fire_projection(queryables, cx, envelope, keyexpr, shown, replies);
        }
        #[cfg(not(feature = "request-query"))]
        let _ = (queryables, cx, replies, keyexpr);
        // Routed, whoever it matched: a query, and a publication, which reaches no queryable and
        // whose key, one past the bounded buffer too, names what the spaces hold
        // (`super::publication_outcome`). The terminator carries the query's QoS.
        arrival.owe_final(ask.envelope.qos);
        Ok(())
    }

    /// Read what the Request of `record` asks, handed so
    /// ([`EventSink::takes_asks`](crate::driver_loop::EventSink::takes_asks)), for a walk that
    /// hands its query to each queryable it reaches with no lock held ([`PinnedQuery`]), by the
    /// rules of `Self::dispatch_request_in_place`:
    /// the key resolved through `peer_keyexpr_table` and borrowed where it lies, the frame or the
    /// peer's literal, and composed into `room`, an empty buffer, only where an alias and a suffix
    /// join or the alias is ours; a caller that asked first whether the key lies whole
    /// ([`InPlaceRecord::asks_by_whole_key`]) lends none. Every other part is read where the frame
    /// lies. The query borrows the frame and what `record` asks, and nothing of its view. It so
    /// borrows the peer's space: a caller that walks with the session's lock let go of keeps the
    /// peer's tables unwritten while it holds the query. `None`, with what the Request owes staged in `pending_final_rids` as its
    /// dispatch stages it, for a record that is no Query (a publication's Final staged where its
    /// key resolves), one the table has no room to owe a Final for, one whose key does not resolve and one past the bounds the face holds queries to. The
    /// query handed back owes its Final once the walk is over, which stages nothing here. Refused
    /// with [`OwedToProjection`] for a Request the lent form does not represent where the build
    /// dispatches its owned projection instead, which the caller then does.
    #[cfg(feature = "request-query")]
    pub fn pin_request_in_place<'q, 'f: 'q, PS, OS, S>(
        &mut self,
        record: &InPlaceRecord<'q, 'f>,
        peer_keyexpr_table: impl Into<MappingSpaces<'q, PS, OS>>,
        room: Option<KeyexprOut<'q>>,
        pending_final_rids: &mut S,
    ) -> Result<Option<PinnedQuery<'q>>, OwedToProjection>
    where
        PS: crate::bounded::Storage,
        OS: crate::bounded::Storage,
        S: RequestFinals,
    {
        #[cfg(wz_asked_requests)]
        let asked = record.asked();
        #[cfg(not(wz_asked_requests))]
        let asked: Option<&RequestAsk<'f>> = None;
        let Some(ask) = asked else {
            debug_assert!(
                record.request_read().is_none(),
                "a host that pins its queries takes a Request as what it asks"
            );
            return Ok(None);
        };
        // A Query and a publication arrive owing a Final, by one arrival and one reading of the
        // key; any other body owes nothing and is pinned to none.
        if !ask.owes {
            return Ok(None);
        }
        let qos = ask.envelope.qos;
        // A query is taken with the replies it accepts, which its row keeps in the hold that takes
        // it; a publication is taken alone.
        let accept = ask.query.as_ref().map(|query| {
            crate::reply_acceptance::ReplyKeyExpr::from_parameter_bytes_in(
                self.reply_keys,
                query.parameters,
            )
        });
        let Some(arrival) = Arrival::asked(&mut *pending_final_rids, ask.envelope.rid, accept, qos)
        else {
            return Ok(None);
        };
        if ask.is_sliced() {
            return lent_form_refused(qos, arrival).map(|()| None);
        }
        let spaces = MappingSpaces::from_sender(peer_keyexpr_table.into(), record.sender());
        let resolved = match room {
            Some(room) => ask.key.get().resolve(spaces, room),
            None => ask.key.get().resolve_whole(&spaces),
        };
        let (query, keyexpr) = match (&ask.query, resolved) {
            (query, Ok(None)) => {
                if !DispatchOutcome::UNRESOLVED.owes_final(self.owes_unresolved_final(&spaces)) {
                    arrival.close();
                } else if query.is_some() {
                    arrival.unread(qos, spaces.peer().may_miss_an_id());
                } else {
                    arrival.owe_final(qos);
                }
                return Ok(None);
            }
            (Some(query), Ok(Some(keyexpr))) => (query, keyexpr),
            (Some(_), Err(KeyexprPastBound)) => {
                return lent_form_refused(qos, arrival).map(|()| None);
            }
            // A publication reaches no queryable: its key reads (one past the bounded buffer names
            // what the spaces hold), so it is owed its Final whoever subscribes to it, as the owned
            // path owes it (`super::publication_outcome`).
            (None, _) => {
                arrival.owe_final(qos);
                return Ok(None);
            }
        };
        let (max_parameters, max_attachment) = self.query_size_bounds();
        if super::request_past_bounds(
            query.parameters,
            query.attachment,
            max_parameters,
            max_attachment,
        ) {
            self.oversize_refused = self.oversize_refused.saturating_add(1);
            arrival.owe_final(qos);
            return Ok(None);
        }
        // The walk of the query owes its Final once it is over.
        arrival.hand_on();
        Ok(Some(PinnedQuery {
            rid: ask.envelope.rid,
            target: ask.envelope.target,
            qos,
            requester: self.requester(),
            key: crate::keyexpr_match::AskedKey::new(keyexpr),
            asked: query,
            // Handed its value and attachment borrowed, never as ranges.
            #[cfg(feature = "alloc")]
            value: None,
            #[cfg(feature = "alloc")]
            attachment_shared: None,
            face: self.face,
            #[cfg(feature = "carries-local-queryable")]
            own: false,
            place: crate::session_tables::PinPlace::START,
        }))
    }

    /// The fallback: the owned projection of `request`, dispatched by the path
    /// the copying receive takes ([`Self::dispatch_messages`]), so a Request the
    /// lent form cannot represent is dispatched, and owes its Final, exactly as
    /// it always did. Heap profile only, and not a build that lends only (`rx-lent-only`).
    #[cfg(all(feature = "alloc", not(feature = "rx-lent-only")))]
    fn dispatch_owned_projection<
        L: LocalQueryables,
        X,
        F: RequestFinals,
        PS: crate::bounded::Storage,
        OS: crate::bounded::Storage,
    >(
        &mut self,
        queryables: &mut L,
        cx: &mut X,
        ask: &RequestAsk<'_>,
        spaces: MappingSpaces<'_, PS, OS>,
        pending_replies: &mut dyn StagesReplies,
        pending_final_rids: &mut F,
    ) where
        L::Sink: QueryDelivered<X, L::RowId>,
    {
        // The wire profile is unbounded (`Heap`, or the AP's shared frame
        // ranges), so this projection cannot refuse a decoded Request.
        // A projection refused, or one whose QoS cannot be set, drops the Request whole: it owes
        // no Final, as one whose value cannot be read owes none.
        let rid = ask.envelope.rid;
        let read = ask.read_again();
        let owned = read.as_ref().and_then(|read| project_request(&read.view));
        let (Some(read), Some(mut owned)) = (read, owned) else {
            pending_final_rids.close(rid);
            return;
        };
        // The projection is dispatched with the QoS the host's ingress gave the record.
        if read_envelope_extensions(&read.view).1 != ask.envelope.qos
            && crate::declare_ext_qos::set_request_qos(&mut owned, ask.envelope.qos).is_err()
        {
            pending_final_rids.close(rid);
            return;
        }
        self.dispatch_messages_with(
            queryables,
            cx,
            &[crate::network_message::NetworkMessage::Request(Box::new(
                owned,
            ))],
            spaces,
            pending_replies,
            pending_final_rids,
        );
    }
}

/// The owned record of `request`, a Request the lent form does not represent, as the copying
/// receive decodes it. The view is first filled into the codec's own record (the heap profile has
/// the stack for its 1.8 KB, and this is the path of a Request the lent form cannot hold), and
/// that record consumes itself into the owned one. `None` for a view the codec refuses.
#[cfg(all(feature = "alloc", not(feature = "rx-lent-only")))]
pub(super) fn project_request(
    request: &wz_codecs::request::RequestView<'_>,
) -> Option<crate::wire::RequestOwned> {
    let mut record = wz_codecs::lent::Request::default();
    request.into_builder(&mut record).ok()?;
    record.try_into_owned_in::<crate::wire::WireStorage>().ok()
}

/// A Request the lent form does not represent: refused, for the caller to dispatch its owned
/// projection, where the build has one; otherwise owed its Final as a query that matched nobody is.
#[cfg(feature = "request-query")]
fn lent_form_refused<S: RequestFinals>(
    qos: crate::sample::QosLevel,
    arrival: Arrival<'_, S>,
) -> Result<(), OwedToProjection> {
    #[cfg(all(feature = "alloc", not(feature = "rx-lent-only")))]
    {
        // The caller dispatches the owned projection, which arrives again and owes it there.
        let _ = qos;
        arrival.hand_on();
        Err(OwedToProjection)
    }
    #[cfg(any(not(feature = "alloc"), feature = "rx-lent-only"))]
    {
        // The requester's query ends with no reply, where a refused one would be left to time out.
        arrival.owe_final(qos);
        Ok(())
    }
}

// The lent dispatch against the owned one on the same wire record: every field
// a queryable can read off its `QueryRef` must be the same, the replies it
// stages and the Final the query is owed must be the same, for a query that
// matches, one that matches nobody (still owed its Final), one whose keyexpr
// routing cannot place (owed nothing), a keyexpr through the peer's space, and
// one past the bounded buffer (the fallback). The allocation count of the path
// is the lwIP harness's (`wz-session-lwip/tests/rx_frame_allocations.rs`).
#[cfg(all(test, feature = "alloc", feature = "query-queryable"))]
mod tests {
    use super::*;
    use crate::driver_loop::InPlaceRecord;
    use crate::network_message::{parse_frame_payload, NetworkMessage};
    use crate::query::QueryReply;
    use crate::query_mode::QueryTarget;
    use crate::reply_pass::KeptReplies;
    use crate::request_build::RequestQueryBuilder;
    use crate::sample::{EncodingHint, QosLevel, SourceInfo};
    use alloc::string::String;
    use alloc::vec::Vec;
    use hashbrown::HashMap;
    use sce_forge_runtime::codec::SceCursor;
    use std::sync::{Arc, Mutex};
    use wz_codecs::request::RequestView;

    /// The Finals a test's dispatch left owed to its rows (link 1), each let go of in the order the
    /// rows lie, as a caller does once the replies are sent.
    fn owed<P: crate::bounded::Storage>(
        rows: &mut crate::query_rows::FinalHolds<P>,
    ) -> Vec<(crate::wire_id::RequestId, crate::sample::QosLevel)> {
        let mut owed = Vec::new();
        rows.take_owed(1, |rid, qos| owed.push((rid, qos)));
        owed
    }

    /// Everything a queryable can read through the view, as owned values.
    #[derive(Debug, Clone, PartialEq)]
    struct Seen {
        keyexpr: String,
        parameters: Option<Vec<u8>>,
        attachment: Option<Vec<u8>>,
        payload: Option<Vec<u8>>,
        encoding: Option<EncodingHint>,
        source_info: Option<SourceInfo>,
        rid: crate::wire_id::RequestId,
        is_local: bool,
        qos: QosLevel,
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack: Option<crate::ts_stack::TsStack>,
    }

    /// What one dispatch left behind: what the queryables saw, the replies they
    /// staged, and the Finals owed.
    type Left = (
        Vec<Seen>,
        Vec<QueryReply>,
        Vec<(crate::wire_id::RequestId, QosLevel)>,
    );

    type Registry = crate::query::QueryableRegistry<crate::query_sink::BoxedQuerySink>;

    /// The Request `wire` holds, decoded by the codec, whose view keeps the entries its dispatch
    /// reads of the Request's own chain and of its Query's.
    fn read_of(wire: &[u8]) -> RequestRead<'_> {
        let view = RequestView::decode(&mut SceCursor::new(wire)).expect("the record decodes");
        RequestRead { view, wire }
    }

    /// A registry with a recording queryable for each key the cases resolve to, and the log they
    /// write. Each ordinary key is answered by a literal of its own, so a build without wildcards
    /// dispatches the cases too; the key past the bounded buffer is reached by a pattern shorter
    /// than it where the build matches a one-chunk wildcard, and by none elsewhere.
    fn recording() -> (Registry, Arc<Mutex<Vec<Seen>>>) {
        let mut registry = Registry::new();
        let log = Arc::new(Mutex::new(Vec::new()));
        for key in [
            "demo/a",
            "demo/full",
            "demo/mapped",
            "demo/mapped/more",
            "demo/repeated",
        ] {
            let into = log.clone();
            registry
                .register(key, move |view, out| record_query(&into, view, out))
                .expect("no quota is stated on this table");
        }
        // Only a wildcard reaches the key past the bounded buffer: a literal that long is past
        // what a pattern may hold, on every backing.
        #[cfg(feature = "keyexpr-wildcard-single")]
        {
            let into = log.clone();
            registry
                .register("demo/*/tail", move |view, out| {
                    record_query(&into, view, out)
                })
                .expect("no quota is stated on this table");
        }
        (registry, log)
    }

    /// What a recording queryable writes of `view` to `log`, and its one reply.
    fn record_query(
        log: &Mutex<Vec<Seen>>,
        view: &crate::query_sink::QueryRef<'_>,
        out: &mut dyn crate::query_sink::ReplyOut,
    ) {
        log.lock().expect("not poisoned").push(seen_of(view));
        let _ = out.send(crate::query_sink::AnswerParts::put(b"answer"));
    }

    /// The peer's id space: one alias, and one whose expansion together with a
    /// suffix is past the bounded keyexpr buffer.
    fn peer() -> HashMap<u64, String> {
        let mut peer = HashMap::new();
        peer.insert(5, String::from("demo/mapped"));
        peer.insert(
            6,
            alloc::format!("demo/{}", "x".repeat(crate::caps::MAX_KEYEXPR_BYTES)),
        );
        peer
    }

    /// What the Request of `wire` leaves behind handed as what it asks, the view it was read by let
    /// go of.
    #[cfg(wz_asked_requests)]
    fn asked_alone(wire: &[u8], peer: &HashMap<u64, String>) -> Left {
        let ask = RequestAsk::of(&read_of(wire), None);
        let (mut registry, log) = recording();
        let (mut replies, mut finals) = (
            KeptReplies::new(),
            crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static(),
        );
        QueryPeer::default().dispatch_record(
            &mut registry,
            &mut (),
            &InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Asked(&ask, None),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            ),
            peer,
            &mut replies,
            &mut finals.of_link(1, 0),
        );
        let seen = log.lock().expect("not poisoned").clone();
        (seen, replies.drain().collect(), owed(&mut finals))
    }

    /// What the owned path and the lent path leave behind for the same wire
    /// record, a Query of it left the same handed as what it asks alone.
    fn both(request: &crate::wire::RequestOwned) -> (Left, Left) {
        let wire = request
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let peer = peer();
        let (mut owned, owned_log) = recording();
        let messages = parse_frame_payload(&wire).expect("the record decodes");
        assert!(matches!(messages.as_slice(), [NetworkMessage::Request(_)]));
        let (mut owned_replies, mut owned_finals) = (
            KeptReplies::new(),
            crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static(),
        );
        QueryPeer::default().dispatch_messages(
            &mut owned,
            &messages,
            &peer,
            &mut owned_replies,
            &mut owned_finals.of_link(1, 0),
        );
        let (mut lent, lent_log) = recording();
        let decoded = read_of(&wire);
        let (mut lent_replies, mut lent_finals) = (
            KeptReplies::new(),
            crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static(),
        );
        QueryPeer::default().dispatch_record(
            &mut lent,
            &mut (),
            &InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Request(&decoded),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            ),
            &peer,
            &mut lent_replies,
            &mut lent_finals.of_link(1, 0),
        );
        let owned_seen = owned_log.lock().expect("not poisoned").clone();
        let lent_seen = lent_log.lock().expect("not poisoned").clone();
        let lent: Left = (
            lent_seen,
            lent_replies.drain().collect(),
            owed(&mut lent_finals),
        );
        #[cfg(wz_asked_requests)]
        assert_eq!(
            asked_alone(&wire, &peer),
            lent,
            "handed as what it asks, it leaves the same"
        );
        (
            (
                owned_seen,
                owned_replies.drain().collect(),
                owed(&mut owned_finals),
            ),
            lent,
        )
    }

    #[test]
    fn a_query_is_dispatched_lent_as_the_owned_path_dispatches_it() {
        let full = {
            let builder = RequestQueryBuilder::new(
                12,
                crate::wire_key::WireKey::literal("demo/full").expect("a literal key"),
            )
            .parameters(b"a=1;b=2")
            .request_qos(0x0D);
            #[cfg(feature = "query-attachment")]
            let builder = builder.query_attachment(b"att");
            #[cfg(feature = "query-value")]
            let builder = builder.query_value(
                b"value",
                EncodingHint {
                    packed_id: 0x0B,
                    schema: Some(b"text".to_vec()),
                },
            );
            #[cfg(feature = "query-source-info")]
            let builder = builder.query_source_info(SourceInfo::new(&[1, 2, 3, 4], 7, 11));
            builder.build().expect("build")
        };
        let cases = [
            RequestQueryBuilder::new(
                11,
                crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
            )
            .build()
            .expect("build"),
            full,
            // Matches nobody: still dispatched, still owed its Final.
            RequestQueryBuilder::new(
                13,
                crate::wire_key::WireKey::literal("other/a").expect("a literal key"),
            )
            .build()
            .expect("build"),
            // A target only complete queryables answer: matches nobody here.
            RequestQueryBuilder::new(
                14,
                crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
            )
            .request_target(QueryTarget::AllComplete)
            .build()
            .expect("build"),
            // Through the peer's alias, with and without a suffix.
            RequestQueryBuilder::new(
                15,
                crate::wire_key::WireKey::from_parts(5, None).expect("a key"),
            )
            .build()
            .expect("build"),
            RequestQueryBuilder::new(
                16,
                crate::wire_key::WireKey::from_parts(5, Some("/more")).expect("a key"),
            )
            .build()
            .expect("build"),
            // An id the peer never declared: never routed, owed its Final alone.
            RequestQueryBuilder::new(
                17,
                crate::wire_key::WireKey::from_parts(77, None).expect("a key"),
            )
            .build()
            .expect("build"),
            // Past the bounded buffer: the fixed backing falls back to the
            // owned projection, which dispatches it.
            RequestQueryBuilder::new(
                18,
                crate::wire_key::WireKey::from_parts(6, Some("/tail")).expect("a key"),
            )
            .build()
            .expect("build"),
        ];
        let mut finals = 0;
        for (i, request) in cases.iter().enumerate() {
            let (owned, lent) = both(request);
            // A build that lends only refuses, where it lies, the last case on the fixed backing,
            // which cannot compose its key: no queryable runs and nothing is staged, and the
            // query is owed its Final, as one that matched nobody is.
            let refused = cfg!(feature = "rx-lent-only")
                && crate::wireexpr_resolve::KEYEXPR_BUF_IS_FIXED
                && i == cases.len() - 1;
            if refused {
                assert!(lent.0.is_empty() && lent.1.is_empty(), "case {i}: {lent:?}");
                assert_eq!(lent.2, owned.2, "case {i}: owed its Final either way");
            } else {
                assert_eq!(lent, owned, "case {i}");
            }
            finals += owned.2.len();
        }
        assert_eq!(finals, cases.len(), "every case, the unroutable one too");
    }

    /// What a dispatch tells a keeper of Finals of each Request, in order.
    #[cfg(not(feature = "rx-lent-only"))]
    #[derive(Default)]
    struct Told {
        arrived: Vec<crate::wire_id::RequestId>,
        owed: Vec<crate::wire_id::RequestId>,
        closed: Vec<crate::wire_id::RequestId>,
    }

    #[cfg(not(feature = "rx-lent-only"))]
    impl crate::reply_stage::RequestFinals for Told {
        fn arrive(&mut self, rid: crate::wire_id::RequestId) -> bool {
            self.arrived.push(rid);
            true
        }

        fn owe_final(&mut self, rid: crate::wire_id::RequestId, _qos: crate::sample::QosLevel) {
            self.owed.push(rid);
        }

        fn close(&mut self, rid: crate::wire_id::RequestId) {
            self.closed.push(rid);
        }

        fn forget(&mut self, rid: crate::wire_id::RequestId) {
            self.owed.push(rid);
        }
    }

    /// A Request whose key is past the bounded buffer is dispatched by its owned projection where
    /// the fixed backing's lent form refuses it: it arrives twice, once each form, and leaves
    /// owing its Final once, so a keeper that holds a row for each query (the session's queries'
    /// rows, which take nothing more for a second arrival) holds it once. The growable backing
    /// composes the key and arrives once. Turned red by a projection that owes the Final twice, or
    /// closes the request it owes.
    #[cfg(not(feature = "rx-lent-only"))]
    #[test]
    fn a_request_its_lent_form_refuses_arrives_again_and_owes_its_final_once() {
        let request = RequestQueryBuilder::new(
            18,
            crate::wire_key::WireKey::from_parts(6, Some("/tail")).expect("a key"),
        )
        .build()
        .expect("build");
        let wire = request
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let peer = peer();
        let (mut lent, _) = recording();
        let decoded = read_of(&wire);
        let mut replies = KeptReplies::new();
        let mut told = Told::default();
        QueryPeer::default().dispatch_record(
            &mut lent,
            &mut (),
            &InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Request(&decoded),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            ),
            &peer,
            &mut replies,
            &mut told,
        );
        let arrivals = if crate::wireexpr_resolve::KEYEXPR_BUF_IS_FIXED {
            2
        } else {
            1
        };
        assert_eq!(told.arrived, alloc::vec![18; arrivals], "once each form");
        assert_eq!(told.owed, [18], "owed its Final once");
        assert!(told.closed.is_empty(), "the request is not closed");
    }

    /// A Request lent with the shareable storage its unit lies in shows a queryable its value and
    /// its attachment as ranges of that storage, as the owned form a frame decodes to shows them:
    /// a queryable that keeps the query takes a second reference to the frame, not a copy.
    /// CONTROLS: the same record lent with no frame, with a frame of owned bytes, and with a
    /// shareable frame it does not lie in shows neither. Turned red by a lent dispatch that leaves
    /// the shareable forms `None` (`in_frame` not reached, or not reading the frame).
    #[cfg(all(
        feature = "rx-shared-bytes",
        feature = "query-value",
        feature = "query-attachment"
    ))]
    #[test]
    fn a_lent_querys_value_and_attachment_are_ranges_of_its_shared_frame() {
        use crate::link::RxBytes;
        type Held = Option<(bool, Vec<u8>)>;
        fn held(bytes: Option<&RxBytes>) -> Held {
            bytes.map(|bytes| (bytes.is_shared(), bytes.as_slice().to_vec()))
        }
        // What the queryable is shown as shareable of the Request `frame` holds, the record lent
        // with `lent_with`.
        fn lent(frame: &RxBytes, lent_with: Option<&RxBytes>) -> (Held, Held) {
            let mut registry = Registry::new();
            let seen = Arc::new(Mutex::new(None));
            let into = seen.clone();
            registry
                .register("demo/kept", move |view, _out| {
                    *into.lock().expect("not poisoned") =
                        Some((held(view.payload_shared), held(view.attachment_shared)));
                })
                .expect("no quota is stated on this table");
            let decoded = read_of(frame.as_slice());
            let record = InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Request(&decoded),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            );
            let record = record.lying_in(lent_with);
            let peer = peer();
            let (mut replies, mut finals) = (
                KeptReplies::new(),
                crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static(),
            );
            QueryPeer::default().dispatch_record(
                &mut registry,
                &mut (),
                &record,
                &peer,
                &mut replies,
                &mut finals.of_link(1, 0),
            );
            let shown = seen.lock().expect("not poisoned").take();
            shown.expect("the queryable ran")
        }
        let wire = RequestQueryBuilder::new(
            21,
            crate::wire_key::WireKey::literal("demo/kept").expect("a literal key"),
        )
        .query_attachment(b"att")
        .query_value(
            b"value",
            EncodingHint {
                packed_id: 0x0B,
                schema: None,
            },
        )
        .build()
        .expect("build")
        .try_as_borrowed()
        .expect("a borrowed view")
        .encode_to_vec();
        let frame = RxBytes::lend(wire.clone());
        assert_eq!(
            lent(&frame, Some(&frame)),
            (
                Some((true, b"value".to_vec())),
                Some((true, b"att".to_vec()))
            ),
            "the value and the attachment are ranges of the frame"
        );
        assert_eq!(
            lent(&frame, None),
            (None, None),
            "CONTROL: no frame was lent with the record"
        );
        let owned = RxBytes::from(wire.clone());
        assert!(!owned.is_shared());
        assert_eq!(
            lent(&owned, Some(&owned)),
            (None, None),
            "owned bytes have no storage to share"
        );
        let elsewhere = RxBytes::lend(wire);
        assert_eq!(
            lent(&frame, Some(&elsewhere)),
            (None, None),
            "a frame the record does not lie in lends none of it"
        );
    }

    /// A Query whose chain carries its source info, its value and its attachment twice each is
    /// shown each by its LAST entry, as the owned path shows it, from the one walk of the chain the
    /// lent dispatch makes. Turned red by a walk that keeps the first entry of an identity, or by
    /// an identity the Query's document keeps that names another extension.
    #[cfg(all(
        feature = "query-attachment",
        feature = "query-source-info",
        feature = "query-value"
    ))]
    #[test]
    fn a_querys_repeated_extensions_are_shown_lent_by_their_last_entries() {
        use crate::ext_header::body_eid::{QUERY_ATTACHMENT, QUERY_VALUE, SOURCE_INFO};
        use crate::wire::WireStorage;
        use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant};
        use wz_codecs::ext_zbuf::{ExtZbufOwned, ExtZbufValueField};

        // A ZBuf entry of `header` holding `bytes`, as a Query's chain holds it.
        let entry = |header: u8, bytes: &[u8]| {
            let value = sce_forge_runtime::codec::Bytes::try_from(bytes)
                .expect("a test value is within the protocol's bound")
                .store::<WireStorage, ExtZbufValueField>()
                .expect("the heap holds a test value");
            crate::ext_view::query_ext_from_generic(ExtEntryOwned::<WireStorage> {
                header,
                body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
                    value_len: bytes.len() as u64,
                    value,
                }),
            })
            .expect("a test's entry is an entry of the Query's chain")
        };
        let source_info = |n: u8| {
            crate::source_info_ext::encode_source_info_ext_body(
                &[0xA0, n],
                u32::from(n),
                u32::from(n),
            )
            .expect("a two-byte zid is a zid")
        };
        // A value is its encoding (0: none, no schema) and its payload.
        let (value_first, value_last) = ([0x00, b'a'], [0x00, b'b', b'b']);
        let mut request = crate::request_build::build_request_query(
            19,
            crate::wire_key::WireKey::literal("demo/repeated").expect("a literal key"),
        )
        .expect("a query request");
        match &mut request.body {
            crate::wire::RequestOwnedVariant::CodecZenohQuery(query) => {
                query.extensions = Some(
                    crate::held_list::lawful(
                        crate::held_list::held(alloc::vec![
                            entry(SOURCE_INFO, &source_info(1)),
                            entry(QUERY_VALUE, &value_first),
                            entry(QUERY_ATTACHMENT, b"first"),
                            entry(SOURCE_INFO, &source_info(2)),
                            entry(QUERY_VALUE, &value_last),
                            entry(QUERY_ATTACHMENT, b"last"),
                        ])
                        .expect("a chain of six entries is within its bound"),
                    )
                    .expect("a chain with no shared-memory marker follows its law"),
                )
                .into();
                crate::ext_nodeid::sync_header_z(&mut query.header, true);
            }
            _ => panic!("a query request carries a Query"),
        }
        let (owned, lent) = both(&request);
        assert_eq!(lent, owned, "the lent dispatch is the owned one");
        let [seen] = lent.0.as_slice() else {
            panic!("one queryable shown the query: {:?}", lent.0);
        };
        assert_eq!(seen.attachment.as_deref(), Some(&b"last"[..]));
        assert_eq!(seen.payload.as_deref(), Some(&b"bb"[..]));
        assert_eq!(seen.source_info, Some(SourceInfo::new(&[0xA0, 2], 2, 2)));
    }

    /// What a queryable is shown of `view`, as owned values: what `recording` notes.
    fn seen_of(view: &crate::query_sink::QueryRef<'_>) -> Seen {
        Seen {
            keyexpr: String::from(view.keyexpr),
            parameters: view.parameters.map(<[u8]>::to_vec),
            attachment: view.attachment.map(<[u8]>::to_vec),
            payload: view.payload.map(<[u8]>::to_vec),
            encoding: view.encoding.map(crate::sample::EncodingHint::of),
            source_info: view.source_info.map(crate::sample::SourceRef::to_info),
            rid: view.rid,
            is_local: view.is_local,
            qos: view.qos,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: view.ts_stack.cloned(),
        }
    }

    /// A query pinned where its frame lies for a walk of the queryables shows each what the lent
    /// dispatch of the same record shows its queryable, under the key that dispatch resolves through
    /// the peer's space, and stages what that dispatch stages but the Final of the query it pins,
    /// which the walk owes once its last queryable was handed it. A record that reaches no
    /// queryable stages what the dispatch stages, and a key past the bounded buffer is left to the
    /// owned projection. Turned red by a view that drops or moves a part, a key not read through
    /// the peer's space, or a Final staged for a pinned query.
    #[cfg(wz_asked_requests)]
    #[test]
    fn a_pinned_query_shows_what_the_lent_dispatch_shows() {
        let full = {
            let builder = RequestQueryBuilder::new(
                31,
                crate::wire_key::WireKey::literal("demo/full").expect("a literal key"),
            )
            .parameters(b"a=1")
            .request_qos(0x0D);
            #[cfg(feature = "query-attachment")]
            let builder = builder.query_attachment(b"att");
            #[cfg(feature = "query-value")]
            let builder = builder.query_value(
                b"value",
                EncodingHint {
                    packed_id: 0x0B,
                    schema: Some(b"text".to_vec()),
                },
            );
            #[cfg(feature = "query-source-info")]
            let builder = builder.query_source_info(SourceInfo::new(&[1, 2, 3, 4], 7, 11));
            builder.build().expect("build")
        };
        let cases = [
            full,
            // Through the peer's alias, with a suffix.
            RequestQueryBuilder::new(
                32,
                crate::wire_key::WireKey::from_parts(5, Some("/more")).expect("a key"),
            )
            .build()
            .expect("build"),
            // An id the peer never declared: never routed, owed its Final alone.
            RequestQueryBuilder::new(
                33,
                crate::wire_key::WireKey::from_parts(77, None).expect("a key"),
            )
            .build()
            .expect("build"),
            // Past the bounded buffer, last.
            RequestQueryBuilder::new(
                34,
                crate::wire_key::WireKey::from_parts(6, Some("/tail")).expect("a key"),
            )
            .build()
            .expect("build"),
        ];
        let peer = peer();
        let mut shown = 0;
        for (i, request) in cases.iter().enumerate() {
            let (_, lent) = both(request);
            let wire = request
                .try_as_borrowed()
                .expect("a borrowed view")
                .encode_to_vec();
            let ask = RequestAsk::of(&read_of(&wire), None);
            let record = InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Asked(&ask, None),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            );
            let mut room = KeyexprBuf::new();
            let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
            let pinned = QueryPeer::default().pin_request_in_place(
                &record,
                &peer,
                Some((&mut room).into()),
                &mut finals.of_link(1, 0),
            );
            let staged: Vec<_> = owed(&mut finals);
            match pinned {
                Ok(Some(query)) => {
                    assert!(staged.is_empty(), "case {i}: the walk owes the Final");
                    assert_eq!(lent.2.len(), 1, "case {i}: one Final owed by the dispatch");
                    assert_eq!(
                        (query.rid(), query.qos()),
                        lent.2[0],
                        "case {i}: the Final the walk owes is the dispatch's"
                    );
                    // Without a one-chunk wildcard no queryable reaches the key past the buffer;
                    // its query is pinned all the same.
                    match lent.0.first() {
                        Some(first) => assert_eq!(&seen_of(&query.record()), first, "case {i}"),
                        None => assert!(
                            !cfg!(feature = "keyexpr-wildcard-single") && i == cases.len() - 1,
                            "case {i}: the dispatch reached its queryable"
                        ),
                    }
                    shown += 1;
                }
                Ok(None) => assert_eq!(staged, lent.2, "case {i}"),
                Err(OwedToProjection) => assert!(
                    crate::wireexpr_resolve::KEYEXPR_BUF_IS_FIXED && i == cases.len() - 1,
                    "case {i}: only a key past the buffer is left to the owned projection"
                ),
            }
        }
        // The growable backing composes the long key too, and pins its query.
        let routed = if crate::wireexpr_resolve::KEYEXPR_BUF_IS_FIXED {
            2
        } else {
            3
        };
        assert_eq!(
            shown, routed,
            "every routed query the lent form holds is pinned"
        );
    }

    /// A Request handed as what it asks is handed under a key said whole for the length of that hand
    /// alone, by no view, which would name it as it was sent: its record names the key it was sent with
    /// again behind it, as the text the hand was lent may be gone by then. Turned red by
    /// `InPlaceRecord::under_key` leaving the ask named by it.
    #[cfg(wz_asked_requests)]
    #[test]
    fn a_request_is_named_by_what_it_was_sent_with_behind_a_hand_under_a_whole_key() {
        let request = RequestQueryBuilder::new(
            42,
            crate::wire_key::WireKey::from_parts(5, Some("/more")).expect("a key"),
        )
        .build()
        .expect("build");
        let wire = request
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let decoded = read_of(&wire);
        let ask = RequestAsk::of(&decoded, None);
        for view in [None, Some(&decoded)] {
            let record = InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Asked(&ask, view),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            );
            let sent_with = record.request_key();
            assert_eq!(sent_with.map(|(rid, key)| (rid, key.id)), Some((42, 5)));
            for whole in ["demo/first/more", "demo/second/more"] {
                let mut keys = Vec::new();
                assert!(record.under_key(whole, &mut |named| {
                    assert!(named.request_read().is_none(), "by no view");
                    keys.push(named.request_key());
                }));
                assert_eq!(keys, [Some((42, ViewedParts::whole(whole)))]);
                assert_eq!(record.request_key(), sent_with, "behind the hand");
            }
        }
    }

    /// What a Request asks is dispatched, and its query is pinned, once the view it was read by and
    /// the record that lent it are gone: only the frame is still there, and a queryable is shown
    /// what the dispatch under the view shows it, the source it names read in the frame itself. Turned
    /// red by a part of either held off the view, which does not compile here, or a source copied.
    #[test]
    fn what_a_request_asks_outlives_the_view_it_was_read_by() {
        let builder = RequestQueryBuilder::new(
            41,
            crate::wire_key::WireKey::from_parts(5, Some("/more")).expect("a key"),
        )
        .parameters(b"a=1")
        .request_qos(0x0D);
        #[cfg(feature = "query-attachment")]
        let builder = builder.query_attachment(b"att");
        #[cfg(feature = "query-value")]
        let builder = builder.query_value(
            b"value",
            EncodingHint {
                packed_id: 0x0B,
                schema: Some(b"text".to_vec()),
            },
        );
        #[cfg(feature = "query-source-info")]
        let builder = builder.query_source_info(SourceInfo::new(&[0xA1, 2, 3], 4, 5));
        let request = builder.build().expect("build");
        let (_, (seen, replies, finals)) = both(&request);
        assert_eq!(seen.len(), 1, "CONTROL: one queryable is reached");
        let wire = request
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let peer = peer();

        let ask = {
            let decoded = read_of(&wire);
            RequestAsk::of(&decoded, None)
        };
        let (mut registry, log) = recording();
        let (mut asked_replies, mut asked_finals) = (
            KeptReplies::new(),
            crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static(),
        );
        let dispatched = QueryPeer::default().dispatch_ask(
            &mut registry,
            &mut (),
            &ask,
            #[cfg(feature = "rx-shared-bytes")]
            None,
            MappingSpaces::from(&peer),
            &mut asked_replies,
            &mut asked_finals.of_link(1, 0),
        );
        assert_eq!(dispatched, Ok(()));
        assert_eq!(*log.lock().expect("not poisoned"), seen);
        assert_eq!(asked_replies.drain().collect::<Vec<_>>(), replies);
        assert_eq!(owed(&mut asked_finals), finals);

        #[cfg(wz_asked_requests)]
        {
            let mut room = KeyexprBuf::new();
            let mut pinned_finals =
                crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
            let pinned = {
                let record = InPlaceRecord::of_frame(
                    crate::driver_loop::RecordView::Asked(&ask, None),
                    true,
                    0,
                    crate::qos::Priority::DEFAULT,
                );
                QueryPeer::default().pin_request_in_place(
                    &record,
                    &peer,
                    Some((&mut room).into()),
                    &mut pinned_finals.of_link(1, 0),
                )
            };
            let query = pinned
                .expect("the lent form holds it")
                .expect("its key resolves through the peer's alias");
            assert_eq!([seen_of(&query.record())], *seen);
            #[cfg(feature = "query-source-info")]
            {
                let source = query.record().source_info.expect("the source it says");
                assert!(
                    wire.as_ptr_range().contains(&source.zid().as_ptr()),
                    "read where the frame holds it"
                );
            }
        }
    }

    /// A query pinned off its owned Request, as the copying receive decodes it, shows each queryable
    /// what the owned dispatch of the same record shows its queryable, and stages what that
    /// dispatch stages but the Final of the query it pins, which the walk owes. A key past the
    /// bounded buffer is pinned too, composed as a string of its own, so every routed query is.
    /// Turned red by a view that drops or moves a part, a Final staged for a pinned query, a
    /// Final lost for one not pinned, or a long key left unrouted.
    #[test]
    fn an_owned_pinned_query_shows_what_the_owned_dispatch_shows() {
        let full = {
            let builder = RequestQueryBuilder::new(
                41,
                crate::wire_key::WireKey::literal("demo/full").expect("a literal key"),
            )
            .parameters(b"a=1")
            .request_qos(0x0D);
            #[cfg(feature = "query-attachment")]
            let builder = builder.query_attachment(b"att");
            #[cfg(feature = "query-value")]
            let builder = builder.query_value(
                b"value",
                EncodingHint {
                    packed_id: 0x0B,
                    schema: Some(b"text".to_vec()),
                },
            );
            #[cfg(feature = "query-source-info")]
            let builder = builder.query_source_info(SourceInfo::new(&[1, 2, 3, 4], 7, 11));
            builder.build().expect("build")
        };
        let cases = [
            full,
            // Through the peer's alias, with a suffix.
            RequestQueryBuilder::new(
                42,
                crate::wire_key::WireKey::from_parts(5, Some("/more")).expect("a key"),
            )
            .build()
            .expect("build"),
            // Matches nobody: still routed, so pinned, and its Final is the walk's to owe.
            RequestQueryBuilder::new(
                43,
                crate::wire_key::WireKey::literal("other/a").expect("a literal key"),
            )
            .build()
            .expect("build"),
            // An id the peer never declared: never routed.
            RequestQueryBuilder::new(
                44,
                crate::wire_key::WireKey::from_parts(77, None).expect("a key"),
            )
            .build()
            .expect("build"),
            // Past the bounded buffer on the fixed backing.
            RequestQueryBuilder::new(
                45,
                crate::wire_key::WireKey::from_parts(6, Some("/tail")).expect("a key"),
            )
            .build()
            .expect("build"),
        ];
        let peer = peer();
        let mut pinned = 0;
        for (i, request) in cases.iter().enumerate() {
            let (owned, _) = both(request);
            let (mut room, mut asked) = (crate::query::pinned::QueryRoom::default(), None);
            let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
            let query = QueryPeer::default().pin_request(
                request,
                &peer,
                &mut room,
                &mut asked,
                &mut finals.of_link(1, 0),
            );
            let staged: Vec<_> = owed(&mut finals);
            match query {
                Some(query) => {
                    assert!(staged.is_empty(), "case {i}: the walk owes the Final");
                    assert_eq!(
                        owned.2,
                        alloc::vec![(query.rid(), query.qos())],
                        "case {i}: the Final the walk owes is the dispatch's"
                    );
                    if let Some(first) = owned.0.first() {
                        assert_eq!(&seen_of(&query.record()), first, "case {i}");
                    }
                    pinned += 1;
                }
                None => assert_eq!(staged, owned.2, "case {i}"),
            }
        }
        assert_eq!(pinned, cases.len() - 1, "every case but the unroutable one");
    }

    /// A publication's Request, a Put or a Del body, read where its frame lies is dispatched and
    /// pinned as its owned decode is: no queryable is shown it, and its request id is owed a Final
    /// where its key reads, whoever subscribes to it, none where it does not. Turned red by the
    /// lent path and the owned one parting on a publication, by a pin that pins one or stages no
    /// Final for it, and by either dispatch owing it none.
    #[cfg(feature = "request-put-del")]
    #[test]
    fn a_publications_request_owes_the_same_final_on_either_path() {
        use wz_codecs::lent::{
            MsgDel, MsgPut, Request, RequestVariant, Wireexpr, WireexprLocal, WireexprNonlocal,
            WireexprVariant,
        };
        let literal = |suffix: &'static str| {
            WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                id: 0,
                suffix_len: Some(suffix.len() as u64).into(),
                suffix: Some(sce_forge_runtime::codec::Text::try_from(suffix).unwrap()).into(),
            })
        };
        let aliased = |id, suffix: Option<&'static str>| {
            WireexprVariant::WireexprLocal(WireexprLocal {
                id,
                suffix_len: suffix.map(|s| s.len() as u64).into(),
                suffix: suffix
                    .map(|s| sce_forge_runtime::codec::Text::try_from(s).unwrap())
                    .into(),
            })
        };
        let put = || RequestVariant::CodecZenohMsgPut(MsgPut::default());
        let answers_unresolved = QueryPeer::default().answers_unresolved_queries();
        // (rid, key, body, whether its key reads)
        let cases = [
            (51, literal("demo/a"), put(), true),
            (
                52,
                literal("demo/a"),
                RequestVariant::CodecZenohMsgDel(MsgDel::default()),
                true,
            ),
            // No subscriber, no queryable: answered all the same.
            (53, literal("nobody/x"), put(), true),
            (54, aliased(5, None), put(), true),
            // Past the bounded buffer: the key reads, composed apart.
            (55, aliased(6, Some("/tail")), put(), true),
            // An id the peer never declared.
            (56, aliased(77, None), put(), false),
        ];
        let peer = peer();
        for (rid, key, body, reads) in cases {
            let request = Request {
                header: 0x1c,
                rid,
                keyexpr: Wireexpr { body: key },
                extensions: Default::default(),
                body,
            }
            .try_into_owned_in::<crate::wire::WireStorage>()
            .expect("an owned Request");
            let (owned, lent) = both(&request);
            assert_eq!(owned, lent, "rid {rid}: the two paths part");
            assert!(
                owned.0.is_empty(),
                "rid {rid}: no queryable is shown a publication"
            );
            assert!(owned.1.is_empty(), "rid {rid}: nor replies for it");
            let expected = if reads || answers_unresolved {
                alloc::vec![(rid, QosLevel::DEFAULT)]
            } else {
                Vec::new()
            };
            assert_eq!(owned.2, expected, "rid {rid}: the Final owed");
            // Pinned, lent and owned: nothing pinned, the same Final staged.
            #[cfg(wz_asked_requests)]
            {
                let wire = request
                    .try_as_borrowed()
                    .expect("a borrowed view")
                    .encode_to_vec();
                let ask = RequestAsk::of(&read_of(&wire), None);
                let record = InPlaceRecord::of_frame(
                    crate::driver_loop::RecordView::Asked(&ask, None),
                    true,
                    0,
                    crate::qos::Priority::DEFAULT,
                );
                let mut room = KeyexprBuf::new();
                let mut finals =
                    crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
                let pinned = QueryPeer::default().pin_request_in_place(
                    &record,
                    &peer,
                    Some((&mut room).into()),
                    &mut finals.of_link(1, 0),
                );
                assert!(
                    matches!(pinned, Ok(None)),
                    "rid {rid}: a publication is pinned to none"
                );
                assert_eq!(
                    owed(&mut finals),
                    expected,
                    "rid {rid}: the lent pin stages its Final"
                );
            }
            let (mut room, mut asked) = (crate::query::pinned::QueryRoom::default(), None);
            let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
            let pinned = QueryPeer::default().pin_request(
                &request,
                &peer,
                &mut room,
                &mut asked,
                &mut finals.of_link(1, 0),
            );
            assert!(pinned.is_none(), "rid {rid}: nor by the owned pin");
            assert_eq!(
                owed(&mut finals),
                expected,
                "rid {rid}: the owned pin stages its Final"
            );
        }
    }

    /// A Request read where its frame lies names its key by the id, the suffix and the space the
    /// owned decode of the same record names it by, in either space: what the in-place receive
    /// keeps a query's key form by (`SessionLinkActions::note_request`).
    #[test]
    fn a_lent_request_names_its_key_as_the_owned_decode_does() {
        use crate::wire::parts::{WireexprLocalOwned, WireexprNonlocalOwned, WireexprOwnedVariant};

        let mut senders = RequestQueryBuilder::new(
            23,
            crate::wire_key::WireKey::from_parts(5, None).expect("a key"),
        )
        .build()
        .expect("build");
        senders.keyexpr.body = WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
            id: 5,
            suffix_len: Default::default(),
            suffix: Default::default(),
        });
        let mut receivers = RequestQueryBuilder::new(
            24,
            crate::wire_key::WireKey::from_parts(5, None).expect("a key"),
        )
        .build()
        .expect("build");
        receivers.keyexpr.body = WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
            id: 5,
            suffix_len: Default::default(),
            suffix: Default::default(),
        });
        let cases = [
            RequestQueryBuilder::new(
                21,
                crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
            )
            .build()
            .expect("build"),
            RequestQueryBuilder::new(
                22,
                crate::wire_key::WireKey::from_parts(5, Some("/more")).expect("a key"),
            )
            .build()
            .expect("build"),
            senders,
            receivers,
        ];
        for (i, request) in cases.iter().enumerate() {
            let owned = &request.keyexpr.body;
            let (id, suffix) = crate::wireexpr_resolve::id_and_suffix(owned);
            let sender = matches!(owned, WireexprOwnedVariant::WireexprLocal(_));
            let wire = request
                .try_as_borrowed()
                .expect("a borrowed view")
                .encode_to_vec();
            let decoded = read_of(&wire);
            assert_eq!(
                crate::wireexpr_resolve::id_suffix_and_space_viewed(&decoded.view.keyexpr.body),
                (id, suffix, sender),
                "case {i}"
            );
        }
    }

    /// A query whose parameters are past the build's bound is refused alike on both receive
    /// paths: no queryable runs, nothing is staged, and its final is owed, as for a query that
    /// matched nobody. The build fixes the bound, so the build with none sees the query run.
    #[test]
    fn a_query_past_the_builds_bound_is_refused_alike_on_both_paths() {
        // The request builder cannot write more parameters than its own bound, so the query is
        // the longest it can be made, or one byte past the build's bound when that is shorter.
        let bound = crate::caps::QUERY_PARAMETERS_MAX_BYTES;
        let most = crate::request_build::REQUEST_QUERY_PARAMETERS_MAX_LEN;
        let length = if bound == 0 {
            most
        } else {
            (bound + 1).min(most)
        };
        let long = alloc::vec![b'x'; length];
        let request = RequestQueryBuilder::new(
            19,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
        )
        .parameters(&long)
        .build()
        .expect("build");
        let (owned, lent) = both(&request);
        assert_eq!(lent, owned);
        let (seen, replies, finals) = owned;
        assert_eq!(finals.len(), 1, "owed its final either way");
        let refused = bound != 0 && length > bound;
        assert_eq!(
            (seen.len(), replies.len()),
            if refused { (0, 0) } else { (1, 1) }
        );
    }

    /// A Request that carries a timestamp stack is dispatched with it where it lies, in a build
    /// that lends only too, and a queryable is shown the same stack on both paths. A Request that
    /// carries none is shown none.
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn an_instrumented_query_is_dispatched_with_its_stack_on_both_paths() {
        use crate::ts_stack::{point, TsStack};

        let mut stack = TsStack::new(point::SEND | point::RECEIVE);
        stack.record(point::SEND, alloc::vec![9, 8, 7], false);
        let instrumented = RequestQueryBuilder::new(
            21,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
        )
        .request_qos(0x0D)
        .request_ts_stack(&stack)
        .build()
        .expect("build");
        let (owned, lent) = both(&instrumented);
        assert_eq!(lent, owned, "the lent path is the owned one");
        assert_eq!(owned.0.len(), 1);
        assert_eq!(owned.0[0].ts_stack.as_ref(), Some(&stack));
        assert!(!owned.0[0].is_local, "it came in over a link");
        assert_eq!(owned.2.len(), 1, "the query is owed its Final");

        let plain = RequestQueryBuilder::new(
            22,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
        )
        .build()
        .expect("build");
        let (owned, lent) = both(&plain);
        assert_eq!(lent, owned);
        assert_eq!(owned.0[0].ts_stack, None);
    }

    /// The fixed backing's refusal holds on the lent path too: a Query that would
    /// owe a Final the table has no room for is refused before a queryable runs,
    /// and counted.
    #[cfg(feature = "bounded-heapless")]
    #[test]
    fn a_lent_query_past_pending_finals_is_refused_before_a_queryable_runs() {
        let request = RequestQueryBuilder::new(
            21,
            crate::wire_key::WireKey::literal("demo/a").expect("a literal key"),
        )
        .build()
        .expect("build");
        let wire = request
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let decoded = read_of(&wire);
        let (mut reg, log) = recording();
        let (mut replies, mut finals) = (
            KeptReplies::new(),
            crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static(),
        );
        for rid in 0..crate::caps::MAX_PENDING_FINALS as u32 {
            assert!(finals.arrive(1, rid, 0));
            finals.owe(1, rid, QosLevel::DEFAULT);
        }
        QueryPeer::default().dispatch_record(
            &mut reg,
            &mut (),
            &InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Request(&decoded),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            ),
            &peer(),
            &mut replies,
            &mut finals.of_link(1, 0),
        );
        let ran = log.lock().expect("not poisoned").len();
        assert_eq!(
            (ran, replies.len(), finals.len(), finals.refused()),
            (0, 0, crate::caps::MAX_PENDING_FINALS, 1),
            "(handler runs, replies staged, finals owed, requests refused)"
        );
    }

    /// A Request whose key is id 7 in the receiver's space (`M=0`), as its frame lies, and the two
    /// spaces that collide on that id: `demo/ours` in ours, `demo/theirs` in the peer's.
    #[cfg(wz_asked_requests)]
    fn own_space_fixture() -> (
        Vec<u8>,
        HashMap<u64, String>,
        HashMap<crate::wire_id::ExprId, String>,
    ) {
        use wz_codecs::lent::{
            Query, Request, RequestVariant, Wireexpr, WireexprNonlocal, WireexprVariant,
        };
        let request = Request {
            header: 0x1c,
            rid: 7,
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                    id: 7,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            extensions: Default::default(),
            body: RequestVariant::CodecZenohQuery(Query::default()),
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .expect("an owned Request");
        let wire = request
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let mut peer = HashMap::new();
        peer.insert(7, String::from("demo/theirs"));
        let mut own = HashMap::new();
        own.insert(7, String::from("demo/ours"));
        (wire, peer, own)
    }

    /// A Request on a key that lies whole says so, and its query is pinned with no buffer lent,
    /// showing what one pinned with the buffer shows. One whose key has to be composed says it
    /// does not, and with none lent its query is refused, to the owned projection where the build
    /// makes one and ended with its Final elsewhere. Turned
    /// red by `asks_by_whole_key` answering for a composed key, or by a pin that resolves a whole
    /// key otherwise.
    #[cfg(wz_asked_requests)]
    #[test]
    fn a_query_on_a_whole_key_is_pinned_with_no_room_lent() {
        let mut peer: HashMap<u64, String> = HashMap::new();
        peer.insert(5, String::from("demo/base"));
        for (id, suffix, key) in [
            (0, Some("demo/literal"), Ok("demo/literal")),
            (5, None, Ok("demo/base")),
            (5, Some("/more"), Err("demo/base/more")),
        ] {
            let wire = RequestQueryBuilder::new(
                41,
                crate::wire_key::WireKey::from_parts(id, suffix).expect("a key"),
            )
            .build()
            .expect("build")
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
            let ask = RequestAsk::of(&read_of(&wire), None);
            let record = InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Asked(&ask, None),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            );
            assert_eq!(record.asks_by_whole_key(), key.is_ok(), "{key:?}");
            let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
            let pinned = QueryPeer::default().pin_request_in_place(
                &record,
                &peer,
                None,
                &mut finals.of_link(1, 0),
            );
            match key {
                Ok(key) => {
                    let query = pinned
                        .expect("the lent form holds it")
                        .expect("its key resolves");
                    assert_eq!(seen_of(&query.record()).keyexpr, key);
                }
                Err(key) => {
                    // A build that makes no owned projection ends the query here, with its Final.
                    if OwedToProjection::BUILT {
                        assert!(matches!(pinned, Err(OwedToProjection)), "{key}: composed");
                    } else {
                        assert!(matches!(pinned, Ok(None)), "{key}: composed");
                        assert_eq!(owed(&mut finals).len(), 1, "{key}: its Final is owed");
                    }
                    let mut room = KeyexprBuf::new();
                    let mut finals =
                        crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
                    let query = QueryPeer::default()
                        .pin_request_in_place(
                            &record,
                            &peer,
                            Some((&mut room).into()),
                            &mut finals.of_link(1, 0),
                        )
                        .expect("CONTROL: the lent form holds it with a room")
                        .expect("its key resolves");
                    assert_eq!(seen_of(&query.record()).keyexpr, key);
                }
            }
        }
    }

    /// R311y740 (N37) -- the own-space witness of the lent query plane: a query pinned where its
    /// frame lies reads an `M=0` alias in OUR space, so it is shown under `demo/ours`. Turned red
    /// by a pin that reads an `M=0` alias in the peer's space, which shows `demo/theirs`.
    #[cfg(wz_asked_requests)]
    #[test]
    fn an_own_space_alias_pins_the_lent_query_under_our_key() {
        let (wire, peer, own) = own_space_fixture();
        let ask = RequestAsk::of(&read_of(&wire), None);
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Asked(&ask, None),
            true,
            0,
            crate::qos::Priority::DEFAULT,
        );
        let mut room = KeyexprBuf::new();
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        let query = QueryPeer::default()
            .pin_request_in_place(
                &record,
                MappingSpaces::with_own(&peer, &own),
                Some((&mut room).into()),
                &mut finals.of_link(1, 0),
            )
            .expect("the lent form holds it")
            .expect("an M=0 alias resolves in our space");
        assert_eq!(seen_of(&query.record()).keyexpr, "demo/ours");
    }

    /// ANTI-VACUITY twin: with the peer's space alone the same record pins no query, so the
    /// witness above reads the space the M bit named and not whichever space holds the id.
    #[cfg(wz_asked_requests)]
    #[test]
    fn without_an_own_space_the_lent_query_pins_nothing() {
        let (wire, peer, _) = own_space_fixture();
        let ask = RequestAsk::of(&read_of(&wire), None);
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Asked(&ask, None),
            true,
            0,
            crate::qos::Priority::DEFAULT,
        );
        let mut room = KeyexprBuf::new();
        let mut finals = crate::query_rows::FinalHolds::<crate::bounded::Static>::new_static();
        let pinned = QueryPeer::default().pin_request_in_place(
            &record,
            MappingSpaces::peer_only(&peer),
            Some((&mut room).into()),
            &mut finals.of_link(1, 0),
        );
        assert!(matches!(pinned, Ok(None)));
    }
}

/// A Request whose body a build without `request-query` reads past owes no Final as it arrives.
#[cfg(all(test, not(feature = "request-query")))]
mod crossed_body {
    use super::arrives_owing;
    use sce_forge_runtime::codec::SceCursor;
    use wz_codecs::request::{RequestView, RequestViewVariant};

    /// Turned red by a crossed body counted among the Requests that owe a Final.
    #[test]
    fn a_crossed_body_owes_no_final_where_it_lies() {
        let bytes = [0x5C, 0x07, 0x05, 0x03];
        let view = RequestView::decode(&mut SceCursor::new(&bytes)).expect("the Request reads");
        assert!(matches!(view.body, RequestViewVariant::Crossed(_)));
        assert!(!arrives_owing(&view.body));
    }
}

#[cfg(all(test, feature = "request-query", feature = "rx-shared-bytes"))]
mod frame_ranges {
    use super::range_of_frame;
    use crate::link::RxBytes;

    /// What a Request's value and attachment are handed on as where the link lent its frame:
    /// bytes that lie in a lent frame are a range of it (its storage, the same address), and the
    /// same bytes copied, or lying in an owned frame, are no range of one. Turned red by a
    /// projection that copies (`range_of_frame` answering a fresh buffer) or that takes a range of
    /// a frame the bytes do not lie in.
    #[test]
    fn bytes_in_a_lent_frame_are_handed_on_as_a_range_of_it() {
        const WIRE: &[u8] = b"head:the-attachment:tail";
        let frame = RxBytes::lend(WIRE.to_vec());
        let inside = frame
            .as_slice()
            .get(5..19)
            .expect("the run lies in the frame");
        let range = range_of_frame(&frame, inside).expect("a run of a lent frame is a range of it");
        assert_eq!(range.as_slice(), b"the-attachment");
        assert_eq!(
            range.as_slice().as_ptr(),
            inside.as_ptr(),
            "the frame's storage, not a copy"
        );
        let copy = inside.to_vec();
        assert!(
            range_of_frame(&frame, &copy).is_none(),
            "a copy of the bytes is no range of the frame"
        );
        let owned = RxBytes::from(WIRE.to_vec());
        let in_owned = owned
            .as_slice()
            .get(5..19)
            .expect("the run lies in the frame");
        assert!(
            range_of_frame(&owned, in_owned).is_none(),
            "an owned frame has no storage to share"
        );
    }
}
